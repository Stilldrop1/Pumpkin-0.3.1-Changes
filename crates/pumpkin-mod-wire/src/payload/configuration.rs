//! Deferred configuration payload exchange, bound to one native readiness task.
use super::{Direction, Message, Phase, Receiver, Registration, preplay::Selection};
use crate::configuration::{Ack, Outcome, Task};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};

pub const FEATURE: &str = "pumpkin:configuration-payloads";
pub const TASK: &str = "pumpkin:configuration-payloads";
pub const MAX_MESSAGES: usize = 32;
pub const MAX_BYTES: usize = 2 * 1024 * 1024;

#[must_use]
pub fn task() -> Task {
    Task {
        key: TASK.into(),
        codec: TASK.into(),
        version: 1,
        required: true,
        dependencies: BTreeSet::from([super::preplay::TASK.into()]),
        timeout_ms: crate::configuration::MAX_TASK_MS,
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Context {
    pub session: [u8; 32],
    pub plan: [u8; 32],
    pub invocation: u64,
}
impl Context {
    pub fn from_ack(ack: &Ack) -> Result<Self, Error> {
        if ack.task != TASK
            || ack.codec != TASK
            || ack.version != 1
            || ack.outcome != Outcome::Complete
        {
            return Err(Error::Identity);
        }
        let result = Self {
            session: ack.session,
            plan: ack.plan,
            invocation: ack.invocation,
        };
        result.validate()?;
        Ok(result)
    }
    fn validate(self) -> Result<(), Error> {
        if self.session == [0; 32] || self.plan == [0; 32] || self.invocation == 0 {
            Err(Error::Identity)
        } else {
            Ok(())
        }
    }
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case", deny_unknown_fields)]
pub enum Control {
    Data {
        context: Context,
        bytes: Vec<u8>,
    },
    Ack {
        context: Context,
        sequence: u64,
        key: String,
        digest: [u8; 32],
    },
    Seeded {
        context: Context,
    },
    Done {
        context: Context,
    },
}
impl Control {
    #[must_use]
    pub const fn context(&self) -> Context {
        match self {
            Self::Data { context, .. }
            | Self::Ack { context, .. }
            | Self::Seeded { context }
            | Self::Done { context } => *context,
        }
    }
    pub fn validate(&self) -> Result<(), Error> {
        let context = self.context();
        context.validate()?;
        match self {
            Self::Data { bytes, .. } => {
                let f = super::decode(bytes)?;
                if f.session != context.session || f.phase != Phase::Configuration {
                    return Err(Error::Identity);
                }
            }
            Self::Ack {
                key,
                sequence,
                digest,
                ..
            } => {
                Registration {
                    key: key.clone(),
                    version: 1,
                    phase: Phase::Configuration,
                    direction: Direction::ToServer,
                    max_bytes: 1,
                }
                .validate()?;
                if *sequence == 0 || *sequence == u64::MAX || *digest == [0; 32] {
                    return Err(Error::Identity);
                }
            }
            Self::Seeded { .. } | Self::Done { .. } => {}
        }
        Ok(())
    }
    pub fn encode(&self) -> Result<Vec<u8>, Error> {
        self.validate()?;
        let bytes = serde_json::to_vec(self).map_err(|_| Error::Frame)?;
        if bytes.len() > crate::configuration::MAX_BYTES {
            return Err(Error::Frame);
        }
        Ok(bytes)
    }
    pub fn decode(bytes: &[u8]) -> Result<Self, Error> {
        if bytes.len() > crate::configuration::MAX_BYTES {
            return Err(Error::Frame);
        }
        let value: Self = serde_json::from_slice(bytes).map_err(|_| Error::Frame)?;
        value.validate()?;
        Ok(value)
    }
}
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum Error {
    #[error("configuration payload identity or order rejected")]
    Identity,
    #[error("configuration payload framing rejected")]
    Frame,
    #[error("configuration payload quota exceeded")]
    Quota,
    #[error("configuration payload deadline exceeded")]
    Timeout,
    #[error("configuration payload exchange closed")]
    Closed,
    #[error(transparent)]
    Payload(#[from] super::Error),
}
pub struct Outbound {
    pub key: String,
    pub version: u32,
    pub bytes: Vec<u8>,
}
/// No VM calls occur here. Callers dispatch a returned message, then complete it.
pub struct Exchange {
    context: Context,
    receiver: Receiver,
    outgoing: BTreeMap<String, Registration>,
    pending: BTreeMap<(String, u64), [u8; 32]>,
    executing: BTreeMap<(String, u64), [u8; 32]>,
    sequence: u64,
    sent: usize,
    received: usize,
    sent_bytes: usize,
    received_bytes: usize,
    deadline: u64,
    now: u64,
    seeded: bool,
    peer_seeded: bool,
    done: bool,
    peer_done: bool,
    closed: bool,
}
impl Exchange {
    #[must_use]
    pub fn deadline(&self) -> u64 {
        self.receiver
            .pending_deadline()
            .map_or(self.deadline, |d| d.min(self.deadline))
    }
    pub fn new(
        context: Context,
        selection: &Selection,
        server: bool,
        now: u64,
    ) -> Result<Self, Error> {
        context.validate()?;
        if context.session != selection.context().session
            || context.plan != selection.context().plan
            || context.invocation <= selection.context().invocation
        {
            return Err(Error::Identity);
        }
        let (incoming, outgoing, direction) = if server {
            (
                selection.configuration_to_server(),
                selection.configuration_to_client(),
                Direction::ToServer,
            )
        } else {
            (
                selection.configuration_to_client(),
                selection.configuration_to_server(),
                Direction::ToClient,
            )
        };
        Ok(Self {
            context,
            receiver: Receiver::new(
                context.session,
                Phase::Configuration,
                direction,
                incoming.to_vec(),
            )?,
            outgoing: outgoing
                .iter()
                .map(|r| (r.key.clone(), r.clone()))
                .collect(),
            pending: BTreeMap::new(),
            executing: BTreeMap::new(),
            sequence: 1,
            sent: 0,
            received: 0,
            sent_bytes: 0,
            received_bytes: 0,
            deadline: now
                .checked_add(crate::configuration::MAX_TASK_MS)
                .ok_or(Error::Timeout)?,
            now,
            seeded: false,
            peer_seeded: false,
            done: false,
            peer_done: false,
            closed: false,
        })
    }
    pub fn close(&mut self) {
        self.closed = true;
        self.pending.clear();
        self.executing.clear();
        self.outgoing.clear();
        self.receiver.close();
    }
    pub fn poll(&mut self, now: u64) -> Result<(), Error> {
        if self.closed {
            return Err(Error::Closed);
        }
        if now < self.now || now >= self.deadline {
            self.close();
            return Err(Error::Timeout);
        }
        self.now = now;
        if let Err(e) = self.receiver.check_deadlines(now) {
            self.close();
            return Err(e.into());
        }
        Ok(())
    }
    fn stage(&mut self, values: &[Outbound]) -> Result<Vec<Control>, Error> {
        if self.done || self.sent + values.len() > MAX_MESSAGES {
            return Err(Error::Quota);
        }
        let mut bytes = self.sent_bytes;
        let mut frames = Vec::new();
        let mut receipts = Vec::new();
        for (index, value) in values.iter().enumerate() {
            bytes = bytes.checked_add(value.bytes.len()).ok_or(Error::Quota)?;
            if bytes > MAX_BYTES {
                return Err(Error::Quota);
            }
            let r = self.outgoing.get(&value.key).ok_or(Error::Identity)?;
            if value.version != r.version {
                return Err(Error::Identity);
            }
            let sequence = self
                .sequence
                .checked_add(index as u64)
                .filter(|s| *s < u64::MAX)
                .ok_or(Error::Quota)?;
            for fragment in super::split(self.context.session, sequence, r, &value.bytes)? {
                frames.push(Control::Data {
                    context: self.context,
                    bytes: fragment.encode()?,
                });
            }
            receipts.push((
                (value.key.clone(), sequence),
                Sha256::digest(&value.bytes).into(),
            ));
        }
        self.sent += values.len();
        self.sent_bytes = bytes;
        self.sequence += values.len() as u64;
        self.pending.extend(receipts);
        Ok(frames)
    }
    pub fn seed(&mut self, values: &[Outbound], now: u64) -> Result<Vec<Control>, Error> {
        self.poll(now)?;
        let result = (|| {
            if self.seeded {
                return Err(Error::Identity);
            }
            let mut frames = self.stage(values)?;
            self.seeded = true;
            frames.push(Control::Seeded {
                context: self.context,
            });
            Ok(frames)
        })();
        if result.is_err() {
            self.close();
        }
        result
    }
    pub fn receive(&mut self, control: &Control, now: u64) -> Result<Option<Message>, Error> {
        self.poll(now)?;
        let result = self.receive_inner(control, now);
        if result.is_err() {
            self.close();
        }
        result
    }
    fn receive_inner(&mut self, control: &Control, now: u64) -> Result<Option<Message>, Error> {
        control.validate()?;
        if control.context() != self.context || self.peer_done {
            return Err(Error::Identity);
        }
        match control {
            Control::Data { bytes, .. } => {
                if self.done {
                    return Err(Error::Identity);
                }
                self.receiver.receive(bytes, now)?;
                if let Some(message) = self.receiver.poll(now)? {
                    self.received += 1;
                    self.received_bytes += message.bytes.len();
                    if self.received > MAX_MESSAGES || self.received_bytes > MAX_BYTES {
                        return Err(Error::Quota);
                    }
                    self.executing.insert(
                        (message.key.clone(), message.sequence),
                        Sha256::digest(&message.bytes).into(),
                    );
                    return Ok(Some(message));
                }
            }
            Control::Ack {
                key,
                sequence,
                digest,
                ..
            } => {
                if self.pending.remove(&(key.clone(), *sequence)) != Some(*digest) {
                    return Err(Error::Identity);
                }
            }
            Control::Seeded { .. } => {
                if self.peer_seeded || !self.receiver.is_idle() {
                    return Err(Error::Identity);
                }
                self.peer_seeded = true;
            }
            Control::Done { .. } => {
                if !self.peer_seeded
                    || !self.receiver.is_idle()
                    || !self.executing.is_empty()
                    || !self.pending.is_empty()
                {
                    return Err(Error::Identity);
                }
                self.peer_done = true;
            }
        }
        Ok(None)
    }
    /// Data precedes its ACK on the ordered native connection, preventing early Done.
    pub fn complete(
        &mut self,
        message: &Message,
        replies: &[Outbound],
        now: u64,
    ) -> Result<Vec<Control>, Error> {
        self.poll(now)?;
        let result = (|| {
            let key = (message.key.clone(), message.sequence);
            let digest = Sha256::digest(&message.bytes).into();
            if !self.seeded || self.executing.get(&key) != Some(&digest) {
                return Err(Error::Identity);
            }
            let mut frames = self.stage(replies)?;
            self.executing.remove(&key);
            frames.push(Control::Ack {
                context: self.context,
                sequence: message.sequence,
                key: message.key.clone(),
                digest,
            });
            Ok(frames)
        })();
        if result.is_err() {
            self.close();
        }
        result
    }
    pub fn finish(&mut self, now: u64) -> Result<Option<Control>, Error> {
        self.poll(now)?;
        if self.done
            || !self.seeded
            || !self.peer_seeded
            || !self.pending.is_empty()
            || !self.executing.is_empty()
            || !self.receiver.is_idle()
        {
            return Ok(None);
        }
        self.done = true;
        Ok(Some(Control::Done {
            context: self.context,
        }))
    }
    #[must_use]
    pub const fn finished(&self) -> bool {
        !self.closed && self.done && self.peer_done
    }
}
