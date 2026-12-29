//! Native pre-play selection. Controls never enter a guest task callback.
use super::{Direction, Phase, Registration, selection::Offer};
use crate::configuration::{Ack, Outcome, Task};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;

pub const FEATURE: &str = "pumpkin:preplay-payload-selection";
pub const TASK: &str = "pumpkin:payload-selection";
pub const CODEC: &str = "pumpkin:payload-selection";
pub const CHUNK: usize = 4096;
pub const OFFER_BYTES: usize = super::selection::MAX_BYTES;
pub const ASSEMBLY_MS: u64 = 5000;
pub const MAX_OUTPUT_FRAMES: usize = crate::configuration::MAX_TASKS + OFFER_BYTES / CHUNK + 8;
pub const MAX_OUTPUT_BYTES: usize = crate::configuration::MAX_BYTES * 12;

#[must_use]
pub fn task() -> Task {
    Task {
        key: TASK.into(),
        codec: CODEC.into(),
        version: 1,
        required: true,
        dependencies: BTreeSet::new(),
        timeout_ms: crate::configuration::MAX_TASK_MS,
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Context {
    pub session: [u8; 32],
    pub plan: [u8; 32],
    pub invocation: u64,
}
impl Context {
    pub fn from_ack(ack: &Ack) -> Result<Self, Error> {
        if ack.task != TASK
            || ack.codec != CODEC
            || ack.version != 1
            || ack.outcome != Outcome::Complete
        {
            return Err(Error::Identity);
        }
        let context = Self {
            session: ack.session,
            plan: ack.plan,
            invocation: ack.invocation,
        };
        context.validate()?;
        Ok(context)
    }
    fn validate(self) -> Result<(), Error> {
        if self.session == [0; 32] || self.plan == [0; 32] || self.invocation == 0 {
            Err(Error::Identity)
        } else {
            Ok(())
        }
    }
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case", deny_unknown_fields)]
pub enum Control {
    Begin {
        context: Context,
        total: u32,
        digest: [u8; 32],
    },
    Chunk {
        context: Context,
        offset: u32,
        data: Vec<u8>,
    },
    Confirm {
        context: Context,
        digest: [u8; 32],
    },
    Confirmed {
        context: Context,
        digest: [u8; 32],
    },
}
impl Control {
    #[must_use]
    pub const fn context(&self) -> Context {
        match self {
            Self::Begin { context, .. }
            | Self::Chunk { context, .. }
            | Self::Confirm { context, .. }
            | Self::Confirmed { context, .. } => *context,
        }
    }
    pub fn validate(&self) -> Result<(), Error> {
        self.context().validate()?;
        match self {
            Self::Begin { total, digest, .. } => {
                if *total == 0 || *total as usize > OFFER_BYTES || *digest == [0; 32] {
                    return Err(Error::Malformed);
                }
            }
            Self::Chunk { offset, data, .. } => {
                if data.is_empty()
                    || data.len() > CHUNK
                    || *offset as usize >= OFFER_BYTES
                    || (*offset as usize)
                        .checked_add(data.len())
                        .is_none_or(|end| end > OFFER_BYTES)
                {
                    return Err(Error::Malformed);
                }
            }
            Self::Confirm { digest, .. } | Self::Confirmed { digest, .. } => {
                if *digest == [0; 32] {
                    return Err(Error::Malformed);
                }
            }
        }
        Ok(())
    }
}
#[derive(Debug, thiserror::Error, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    #[error("pre-play selection identity rejected")]
    Identity,
    #[error("pre-play selection framing rejected")]
    Malformed,
    #[error("pre-play selection deadline exceeded")]
    Timeout,
    #[error("pre-play selection closed")]
    Closed,
    #[error("pre-play selection capabilities incompatible")]
    Capabilities,
}
pub fn offer_frames(context: Context, offer: &Offer) -> Result<Vec<Control>, Error> {
    context.validate()?;
    if offer.session != context.session {
        return Err(Error::Identity);
    }
    let bytes = offer.encode().map_err(|_| Error::Capabilities)?;
    let mut frames = vec![Control::Begin {
        context,
        total: bytes.len() as u32,
        digest: Sha256::digest(&bytes).into(),
    }];
    for (index, data) in bytes.chunks(CHUNK).enumerate() {
        frames.push(Control::Chunk {
            context,
            offset: (index * CHUNK) as u32,
            data: data.to_vec(),
        });
    }
    Ok(frames)
}
pub struct Assembly {
    context: Context,
    total: usize,
    digest: [u8; 32],
    deadline: u64,
    last_now: u64,
    bytes: Vec<u8>,
    closed: bool,
}
impl Assembly {
    pub fn begin(expected: Context, frame: &Control, now: u64) -> Result<Self, Error> {
        frame.validate()?;
        let Control::Begin {
            context,
            total,
            digest,
        } = frame
        else {
            return Err(Error::Malformed);
        };
        if *context != expected {
            return Err(Error::Identity);
        }
        Ok(Self {
            context: expected,
            total: *total as usize,
            digest: *digest,
            deadline: now.checked_add(ASSEMBLY_MS).ok_or(Error::Timeout)?,
            last_now: now,
            bytes: Vec::with_capacity(*total as usize),
            closed: false,
        })
    }
    #[must_use]
    pub const fn deadline(&self) -> u64 {
        self.deadline
    }
    pub fn poll(&mut self, now: u64) -> Result<(), Error> {
        if self.closed {
            return Err(Error::Closed);
        }
        if now < self.last_now || now >= self.deadline {
            self.closed = true;
            self.bytes.clear();
            return Err(Error::Timeout);
        }
        self.last_now = now;
        Ok(())
    }
    pub fn push(&mut self, frame: &Control, now: u64) -> Result<Option<Offer>, Error> {
        self.poll(now)?;
        let result = self.push_inner(frame);
        if result.is_err() {
            self.closed = true;
            self.bytes.clear();
        }
        result
    }
    fn push_inner(&mut self, frame: &Control) -> Result<Option<Offer>, Error> {
        frame.validate()?;
        let Control::Chunk {
            context,
            offset,
            data,
        } = frame
        else {
            return Err(Error::Malformed);
        };
        if *context != self.context {
            return Err(Error::Identity);
        }
        if *offset as usize != self.bytes.len() || self.bytes.len() + data.len() > self.total {
            return Err(Error::Malformed);
        }
        self.bytes.extend(data);
        if self.bytes.len() != self.total {
            return Ok(None);
        }
        self.closed = true;
        if <[u8; 32]>::from(Sha256::digest(&self.bytes)) != self.digest {
            return Err(Error::Malformed);
        }
        let offer = Offer::decode(&self.bytes).map_err(|_| Error::Capabilities)?;
        self.bytes.clear();
        if offer.session != self.context.session {
            return Err(Error::Identity);
        }
        Ok(Some(offer))
    }
}
/// Constructed only by local approved intersection, never deserialized from peer claims.
#[derive(Clone, Debug)]
pub struct Selection {
    context: Context,
    to_server: Vec<Registration>,
    to_client: Vec<Registration>,
    configuration_to_server: Vec<Registration>,
    configuration_to_client: Vec<Registration>,
    digest: [u8; 32],
}
impl Selection {
    pub fn select(context: Context, local: &Offer, peer: &Offer) -> Result<Self, Error> {
        Self::select_phases(context, local, peer, false)
    }
    /// Configuration routes require a separately negotiated native feature.
    pub fn select_phases(
        context: Context,
        local: &Offer,
        peer: &Offer,
        configuration: bool,
    ) -> Result<Self, Error> {
        context.validate()?;
        if local.session != context.session || peer.session != context.session {
            return Err(Error::Identity);
        }
        let to_server = local
            .select(peer, Phase::Play, Direction::ToServer)
            .map_err(|_| Error::Capabilities)?;
        let to_client = local
            .select(peer, Phase::Play, Direction::ToClient)
            .map_err(|_| Error::Capabilities)?;
        let configuration_to_server = if configuration {
            local
                .select(peer, Phase::Configuration, Direction::ToServer)
                .map_err(|_| Error::Capabilities)?
        } else {
            Vec::new()
        };
        let configuration_to_client = if configuration {
            local
                .select(peer, Phase::Configuration, Direction::ToClient)
                .map_err(|_| Error::Capabilities)?
        } else {
            Vec::new()
        };
        if !configuration
            && local
                .channels
                .iter()
                .chain(&peer.channels)
                .any(|c| c.required && c.registration.phase == Phase::Configuration)
        {
            return Err(Error::Capabilities);
        }
        let mut hash = Sha256::new();
        hash.update(b"pumpkin-preplay-selection-v1\0");
        hash.update(context.session);
        hash.update(context.plan);
        hash.update(context.invocation.to_be_bytes());
        hash.update(serde_json::to_vec(&(&to_server, &to_client)).map_err(|_| Error::Malformed)?);
        // Preserve the accepted v1 digest for profiles with no configuration routes.
        if !configuration_to_server.is_empty() || !configuration_to_client.is_empty() {
            hash.update(b"pumpkin-configuration-selection-v1\0");
            hash.update(
                serde_json::to_vec(&(&configuration_to_server, &configuration_to_client))
                    .map_err(|_| Error::Malformed)?,
            );
        }
        Ok(Self {
            context,
            to_server,
            to_client,
            configuration_to_server,
            configuration_to_client,
            digest: hash.finalize().into(),
        })
    }
    #[must_use]
    pub const fn context(&self) -> Context {
        self.context
    }
    #[must_use]
    pub fn to_server(&self) -> &[Registration] {
        &self.to_server
    }
    #[must_use]
    pub fn to_client(&self) -> &[Registration] {
        &self.to_client
    }
    #[must_use]
    pub fn configuration_to_server(&self) -> &[Registration] {
        &self.configuration_to_server
    }
    #[must_use]
    pub fn configuration_to_client(&self) -> &[Registration] {
        &self.configuration_to_client
    }
    #[must_use]
    pub const fn digest(&self) -> [u8; 32] {
        self.digest
    }
    pub fn confirm(&self, context: Context, digest: [u8; 32]) -> Result<(), Error> {
        if context != self.context || digest != self.digest {
            Err(Error::Identity)
        } else {
            Ok(())
        }
    }
}
