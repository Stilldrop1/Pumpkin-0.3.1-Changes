//! One call of a mod: the request, what the mod asks of the server meanwhile, and the answer.
//!
//! The data goes in and out in 64-bit words, so the server never reads the memory of a mod.
use std::ops::RangeInclusive;
use std::sync::Arc;
use thiserror::Error;

/// How a step of a call went. Mods see the number.
#[derive(Clone, Copy, Debug, Error, PartialEq, Eq)]
#[repr(u32)]
pub enum Status {
    #[error("accepted")]
    Accepted = 0,
    #[error("not possible in this call")]
    WrongScope = 1,
    #[error("malformed data")]
    Malformed = 2,
    #[error("a limit was exceeded")]
    Limit = 3,
    #[error("the call failed")]
    Fatal = 4,
    #[error("denied")]
    Denied = 5,
    #[error("the target is gone")]
    InvalidTarget = 6,
    #[error("something else changed the target")]
    Conflict = 7,
    #[error("not supported")]
    Unsupported = 8,
    #[error("there is no response")]
    NoResponse = 9,
    #[error("a read behind the end of the data")]
    ReadIndex = 10,
    #[error("the target is not loaded")]
    Unloaded = 11,
}

/// A kind of call.
#[derive(Clone, Copy, Debug)]
pub struct Phase {
    /// The function of the mod that runs.
    pub export: &'static str,
    /// What the mod can ask of the server in it.
    pub operations: &'static [RangeInclusive<u32>],
    /// Whether the mod has to answer.
    pub replies: bool,
}

/// The sizes and counts that one call can reach.
#[derive(Clone, Copy, Debug)]
pub struct CallLimits {
    pub request_bytes: usize,
    pub reply_bytes: usize,
    pub call_bytes: usize,
    pub response_bytes: usize,
    pub transfer_bytes: usize,
    pub calls: usize,
}

impl Default for CallLimits {
    fn default() -> Self {
        Self {
            request_bytes: 128 << 10,
            reply_bytes: 128 << 10,
            call_bytes: 128 << 10,
            response_bytes: 128 << 10,
            transfer_bytes: 1 << 20,
            calls: 65_536,
        }
    }
}

/// What the server does for a mod during a call. It must not call another mod from here.
pub trait HostOperations: Send + Sync {
    /// A limit that belongs to this kind of call.
    fn limit(&self, _id: u32) -> Option<u32> {
        None
    }

    fn call(
        &self,
        operation: u32,
        request: &[u8],
        max_response_bytes: usize,
    ) -> Result<Vec<u8>, Status>;

    /// The same with the id of the mod that asks.
    fn call_from(
        &self,
        _id: &str,
        operation: u32,
        request: &[u8],
        max_response_bytes: usize,
    ) -> Result<Vec<u8>, Status> {
        self.call(operation, request, max_response_bytes)
    }

    /// The mod `id` is about to run. The request starts with the name of its listener or other
    /// thing. The number comes back when it is done.
    fn begin(&self, _id: &str, _export: &str, _request: &[u8]) -> u64 {
        0
    }

    fn end(&self, _number: u64, _failed: bool) {}
}

impl HostOperations for () {
    fn call(&self, _: u32, _: &[u8], _: usize) -> Result<Vec<u8>, Status> {
        Err(Status::Unsupported)
    }
}

/// Data that the mod is sending. Without an operation, it is the answer.
struct Stream {
    operation: Option<u32>,
    length: usize,
    bytes: Vec<u8>,
}

pub struct Call {
    phase: Phase,
    request: Vec<u8>,
    limits: CallLimits,
    calls_left: usize,
    transfer_left: usize,
    host: Arc<dyn HostOperations>,
    stream: Option<Stream>,
    response: Option<Vec<u8>>,
    reply: Option<Vec<u8>>,
    /// The first thing that went wrong. The call can't succeed after it.
    failure: Option<Status>,
}

impl Call {
    pub(super) fn new(
        phase: Phase,
        request: Vec<u8>,
        limits: CallLimits,
        host: Arc<dyn HostOperations>,
    ) -> Result<Self, Status> {
        if request.len() > limits.request_bytes {
            return Err(Status::Limit);
        }
        Ok(Self {
            phase,
            request,
            limits,
            calls_left: limits.calls,
            transfer_left: limits.transfer_bytes,
            host,
            stream: None,
            response: None,
            reply: None,
            failure: None,
        })
    }

    pub(super) const fn calls_left(&self) -> usize {
        self.calls_left
    }

    fn fail(&mut self, status: Status) -> Status {
        self.failure.get_or_insert(status);
        status
    }

    fn admit(&mut self) -> Result<(), Status> {
        self.calls_left = self.calls_left.saturating_sub(1);
        self.failure.map_or(Ok(()), |_| Err(Status::Fatal))
    }

    fn transfer(&mut self, amount: usize) -> Result<(), Status> {
        let Some(left) = self.transfer_left.checked_sub(amount) else {
            return Err(self.fail(Status::Limit));
        };
        self.transfer_left = left;
        Ok(())
    }

    pub(super) fn limit(&mut self, id: u32) -> Result<u32, Status> {
        self.admit()?;
        let limit = match id {
            0 => self.limits.request_bytes,
            1 => self.limits.reply_bytes,
            2 => self.limits.call_bytes,
            3 => self.limits.response_bytes,
            4 => self.limits.transfer_bytes,
            5 => self.limits.calls,
            _ => {
                let limit = self.host.limit(id);
                return limit.ok_or_else(|| self.fail(Status::Malformed));
            }
        };
        Ok(limit as u32)
    }

    pub(super) fn request_length(&mut self) -> Result<u32, Status> {
        self.admit()?;
        Ok(self.request.len() as u32)
    }

    pub(super) fn request_word(&mut self, index: u32) -> Result<u64, Status> {
        self.admit()?;
        self.transfer(8)?;
        word(&self.request, index).ok_or_else(|| self.fail(Status::ReadIndex))
    }

    pub(super) fn response_length(&mut self) -> Result<u32, Status> {
        self.admit()?;
        let length = self.response.as_ref().map(|bytes| bytes.len() as u32);
        length.ok_or_else(|| self.fail(Status::NoResponse))
    }

    pub(super) fn response_word(&mut self, index: u32) -> Result<u64, Status> {
        self.admit()?;
        self.transfer(8)?;
        let read = self
            .response
            .as_ref()
            .ok_or(Status::NoResponse)
            .and_then(|bytes| word(bytes, index).ok_or(Status::ReadIndex));
        read.map_err(|status| self.fail(status))
    }

    pub(super) fn begin_call(&mut self, operation: u32, length: u32) -> Status {
        self.response = None;
        if let Err(status) = self.admit() {
            return status;
        }
        if !self
            .phase
            .operations
            .iter()
            .any(|range| range.contains(&operation))
        {
            return Status::WrongScope;
        }
        self.begin(Some(operation), length, self.limits.call_bytes)
    }

    pub(super) fn begin_reply(&mut self, length: u32) -> Status {
        if let Err(status) = self.admit() {
            return status;
        }
        if !self.phase.replies {
            return self.fail(Status::Malformed);
        }
        self.begin(None, length, self.limits.reply_bytes)
    }

    fn begin(&mut self, operation: Option<u32>, length: u32, limit: usize) -> Status {
        let length = length as usize;
        if self.stream.is_some() || self.reply.is_some() {
            return self.fail(Status::Malformed);
        }
        if length > limit {
            return self.fail(Status::Limit);
        }
        self.stream = Some(Stream {
            operation,
            length,
            bytes: Vec::with_capacity(length),
        });
        Status::Accepted
    }

    pub(super) fn push_call(&mut self, words: [u64; 4]) -> Status {
        self.push(words, true)
    }

    pub(super) fn push_reply(&mut self, words: [u64; 4]) -> Status {
        self.push(words, false)
    }

    fn push(&mut self, words: [u64; 4], call: bool) -> Status {
        if let Err(status) = self.admit().and_then(|()| self.transfer(32)) {
            return status;
        }
        let mut chunk = [0; 32];
        for (target, word) in chunk.as_chunks_mut::<8>().0.iter_mut().zip(words) {
            *target = word.to_be_bytes();
        }
        if let Some(stream) = &mut self.stream
            && stream.operation.is_some() == call
            && stream.bytes.len() < stream.length
        {
            let (data, rest) = chunk.split_at((stream.length - stream.bytes.len()).min(32));
            if rest.iter().all(|byte| *byte == 0) {
                stream.bytes.extend_from_slice(data);
                return Status::Accepted;
            }
        }
        self.fail(Status::Malformed)
    }

    /// The complete data of a stream, or nothing if it is not there or too short.
    fn end(&mut self, call: bool) -> Result<Stream, Status> {
        self.admit()?;
        self.stream
            .take()
            .filter(|stream| {
                stream.operation.is_some() == call && stream.length == stream.bytes.len()
            })
            .ok_or_else(|| self.fail(Status::Malformed))
    }

    pub(super) fn end_call(&mut self) -> Status {
        let stream = match self.end(true) {
            Ok(stream) => stream,
            Err(status) => return status,
        };
        let limit = self.limits.response_bytes;
        let operation = stream.operation.unwrap_or_default();
        match self.host.call(operation, &stream.bytes, limit) {
            Ok(response) if response.len() <= limit => {
                self.response = Some(response);
                Status::Accepted
            }
            Ok(_) => self.fail(Status::Limit),
            Err(Status::Accepted) => self.fail(Status::Malformed),
            Err(status @ (Status::Malformed | Status::Limit | Status::Fatal)) => self.fail(status),
            Err(status) => status,
        }
    }

    pub(super) fn end_reply(&mut self) -> Status {
        match self.end(false) {
            Ok(stream) => {
                self.reply = Some(stream.bytes);
                Status::Accepted
            }
            Err(status) => status,
        }
    }

    /// The answer, after the function of the mod returned `result`. Nothing that the mod asked
    /// for may be carried out unless this succeeds.
    pub(super) fn finish(self, result: u32) -> Result<Option<Vec<u8>>, Status> {
        if let Some(status) = self.failure {
            return Err(status);
        }
        match result {
            _ if self.stream.is_some() => Err(Status::Malformed),
            0 if self.reply.is_some() == self.phase.replies => Ok(self.reply),
            1 if self.reply.is_none() => Err(Status::Denied),
            2 if self.reply.is_none() => Err(Status::Fatal),
            _ => Err(Status::Malformed),
        }
    }
}

/// Eight bytes from place `index * 8`. The end is filled with zeros.
fn word(bytes: &[u8], index: u32) -> Option<u64> {
    let rest = bytes
        .get(index as usize * 8..)
        .filter(|rest| !rest.is_empty())?;
    let mut word = [0; 8];
    for (target, byte) in word.iter_mut().zip(rest) {
        *target = *byte;
    }
    Some(u64::from_be_bytes(word))
}

#[cfg(test)]
mod tests {
    use super::{Call, CallLimits, Phase, Status};
    use std::sync::Arc;

    const PHASE: Phase = Phase {
        export: "dispatch",
        operations: &[0..=0, 4..=5],
        replies: true,
    };

    fn call(limits: CallLimits) -> Call {
        Call::new(PHASE, b"0123456789".to_vec(), limits, Arc::new(())).unwrap()
    }

    #[test]
    fn data_goes_through_in_words_and_broken_limits_fail_the_call() {
        let mut good = call(CallLimits::default());
        assert_eq!(good.request_word(0), Ok(u64::from_be_bytes(*b"01234567")));
        assert_eq!(
            good.request_word(1),
            Ok(u64::from_be_bytes(*b"89\0\0\0\0\0\0"))
        );
        assert_eq!(good.begin_reply(2), Status::Accepted);
        let words = [u64::from_be_bytes(*b"ok\0\0\0\0\0\0"), 0, 0, 0];
        assert_eq!(good.push_reply(words), Status::Accepted);
        assert_eq!(good.end_reply(), Status::Accepted);
        assert_eq!(good.finish(0), Ok(Some(b"ok".to_vec())));

        let mut far = call(CallLimits::default());
        assert_eq!(far.request_word(2), Err(Status::ReadIndex));
        assert_eq!(far.finish(0), Err(Status::ReadIndex));

        let mut long = call(CallLimits {
            reply_bytes: 4,
            ..CallLimits::default()
        });
        assert_eq!(long.begin_reply(5), Status::Limit);
        assert_eq!(long.finish(0), Err(Status::Limit));

        let mut open = call(CallLimits::default());
        assert_eq!(open.begin_call(7, 1), Status::WrongScope);
        assert_eq!(open.begin_reply(2), Status::Accepted);
        assert_eq!(open.finish(0), Err(Status::Malformed));
        assert_eq!(call(CallLimits::default()).finish(1), Err(Status::Denied));

        // An empty answer is one. No answer is not.
        let mut empty = call(CallLimits::default());
        assert_eq!(empty.begin_reply(0), Status::Accepted);
        assert_eq!(empty.end_reply(), Status::Accepted);
        assert_eq!(empty.finish(0), Ok(Some(Vec::new())));
        let none = call(CallLimits::default());
        assert_eq!(none.finish(0), Err(Status::Malformed));
    }
}
