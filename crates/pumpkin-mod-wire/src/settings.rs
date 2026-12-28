//! Native read-only settings transfer. ACKs report installation, never authority.
use crate::configuration::{Ack, Outcome, Task};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;
pub const FEATURE: &str = "pumpkin:settings-sync";
pub const TASK: &str = FEATURE;
pub const CHANNEL: &str = "pumpkin:settings_sync_v1";
pub const MAX_MODEL: usize = 65536;
pub const MAX_MODELS: usize = 512;
pub const MAX_BYTES: usize = 2 * 1024 * 1024;
pub const CHUNK: usize = 4096;
pub const DEADLINE_MS: u64 = 30000;
pub const PARTIAL_MS: u64 = 5000;
pub const LIVE_HEADER: usize = 80;
/// A single complete live update, authenticated by the native connection binding.
pub fn encode_live(
    session: [u8; 32],
    sequence: u64,
    key: [u8; 32],
    model: &[u8],
) -> Result<Vec<u8>, Error> {
    if session == [0; 32]
        || key == [0; 32]
        || sequence == 0
        || model.is_empty()
        || model.len() > MAX_MODEL
    {
        return Err(Error::Bounds);
    }
    let mut bytes = Vec::with_capacity(LIVE_HEADER + model.len());
    bytes.extend_from_slice(b"PSM1");
    bytes.extend_from_slice(&session);
    bytes.extend_from_slice(&sequence.to_le_bytes());
    bytes.extend_from_slice(&key);
    bytes.extend_from_slice(&(model.len() as u32).to_le_bytes());
    bytes.extend_from_slice(model);
    Ok(bytes)
}
pub struct Live<'a> {
    pub session: [u8; 32],
    pub sequence: u64,
    pub key: [u8; 32],
    pub model: &'a [u8],
}
pub fn decode_live(bytes: &[u8]) -> Result<Live<'_>, Error> {
    if !(LIVE_HEADER + 1..=LIVE_HEADER + MAX_MODEL).contains(&bytes.len()) || &bytes[..4] != b"PSM1"
    {
        return Err(Error::Bounds);
    }
    let session = bytes[4..36].try_into().map_err(|_| Error::Bounds)?;
    let sequence = u64::from_le_bytes(bytes[36..44].try_into().map_err(|_| Error::Bounds)?);
    let key = bytes[44..76].try_into().map_err(|_| Error::Bounds)?;
    let size = u32::from_le_bytes(bytes[76..80].try_into().map_err(|_| Error::Bounds)?) as usize;
    if session == [0; 32] || key == [0; 32] || sequence == 0 || bytes.len() != LIVE_HEADER + size {
        return Err(Error::Identity);
    }
    Ok(Live {
        session,
        sequence,
        key,
        model: &bytes[LIVE_HEADER..],
    })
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
        let value = Self {
            session: ack.session,
            plan: ack.plan,
            invocation: ack.invocation,
        };
        value.validate()?;
        Ok(value)
    }
    fn validate(self) -> Result<(), Error> {
        if self.session == [0; 32] || self.plan == [0; 32] || self.invocation == 0 {
            Err(Error::Identity)
        } else {
            Ok(())
        }
    }
}
#[must_use]
pub fn task(dependencies: BTreeSet<String>) -> Task {
    Task {
        key: TASK.into(),
        codec: TASK.into(),
        version: 1,
        required: true,
        dependencies,
        timeout_ms: DEADLINE_MS,
    }
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case", deny_unknown_fields)]
pub enum Control {
    Start {
        context: Context,
        models: u32,
        bytes: u32,
    },
    Begin {
        context: Context,
        index: u32,
        key: [u8; 32],
        size: u32,
        digest: [u8; 32],
    },
    Chunk {
        context: Context,
        index: u32,
        offset: u32,
        bytes: Vec<u8>,
    },
    Ack {
        context: Context,
        index: u32,
        key: [u8; 32],
        digest: [u8; 32],
    },
    Done {
        context: Context,
        digest: [u8; 32],
    },
    Complete {
        context: Context,
        digest: [u8; 32],
    },
}
impl Control {
    #[must_use]
    pub const fn context(&self) -> Context {
        match self {
            Self::Start { context, .. }
            | Self::Begin { context, .. }
            | Self::Chunk { context, .. }
            | Self::Ack { context, .. }
            | Self::Done { context, .. }
            | Self::Complete { context, .. } => *context,
        }
    }
    pub fn validate(&self) -> Result<(), Error> {
        self.context().validate()?;
        let valid = match self {
            Self::Start { models, bytes, .. } => {
                *models as usize <= MAX_MODELS
                    && *bytes as usize <= MAX_BYTES
                    && (*models == 0) == (*bytes == 0)
                    && *bytes >= *models
            }
            Self::Begin {
                index,
                size,
                key,
                digest,
                ..
            } => {
                (*index as usize) < MAX_MODELS
                    && (1..=MAX_MODEL).contains(&(*size as usize))
                    && *key != [0; 32]
                    && *digest != [0; 32]
            }
            Self::Chunk {
                index,
                offset,
                bytes,
                ..
            } => {
                (*index as usize) < MAX_MODELS
                    && !bytes.is_empty()
                    && bytes.len() <= CHUNK
                    && (*offset as usize)
                        .checked_add(bytes.len())
                        .is_some_and(|n| n <= MAX_MODEL)
            }
            Self::Ack {
                index, key, digest, ..
            } => (*index as usize) < MAX_MODELS && *key != [0; 32] && *digest != [0; 32],
            Self::Done { .. } | Self::Complete { .. } => true,
        };
        if valid { Ok(()) } else { Err(Error::Bounds) }
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum Error {
    #[error("settings transfer identity/order rejected")]
    Identity,
    #[error("settings transfer bound exceeded")]
    Bounds,
    #[error("settings transfer integrity rejected")]
    Integrity,
    #[error("settings transfer deadline expired")]
    Timeout,
    #[error("settings transfer closed")]
    Closed,
}
fn transcript() -> Sha256 {
    let mut h = Sha256::new();
    h.update(b"pumpkin-settings-transfer-v1\0");
    h
}
fn append(h: &mut Sha256, key: &[u8; 32], bytes: &[u8]) {
    h.update(key);
    h.update((bytes.len() as u32).to_le_bytes());
    h.update(Sha256::digest(bytes));
}
pub struct Sender {
    context: Context,
    models: Vec<([u8; 32], Vec<u8>)>,
    next: usize,
    deadline: u64,
    digest: [u8; 32],
    closed: bool,
    done: bool,
}
impl Sender {
    pub fn new(
        context: Context,
        models: Vec<([u8; 32], Vec<u8>)>,
        now: u64,
    ) -> Result<Self, Error> {
        context.validate()?;
        let mut total = 0usize;
        let mut keys = BTreeSet::new();
        let mut hash = transcript();
        for (key, bytes) in &models {
            if *key == [0; 32] || !keys.insert(*key) || bytes.is_empty() || bytes.len() > MAX_MODEL
            {
                return Err(Error::Bounds);
            }
            total = total.checked_add(bytes.len()).ok_or(Error::Bounds)?;
            append(&mut hash, key, bytes);
        }
        if models.len() > MAX_MODELS || total > MAX_BYTES {
            return Err(Error::Bounds);
        }
        Ok(Self {
            context,
            models,
            next: 0,
            deadline: now.checked_add(DEADLINE_MS).ok_or(Error::Bounds)?,
            digest: hash.finalize().into(),
            closed: false,
            done: false,
        })
    }
    #[must_use]
    pub fn start(&self) -> Vec<Control> {
        let mut output = vec![Control::Start {
            context: self.context,
            models: self.models.len() as u32,
            bytes: self.models.iter().map(|(_, b)| b.len() as u32).sum(),
        }];
        output.extend(self.current());
        output
    }
    fn current(&self) -> Vec<Control> {
        let context = self.context;
        let Some((key, bytes)) = self.models.get(self.next) else {
            return vec![Control::Done {
                context,
                digest: self.digest,
            }];
        };
        let index = self.next as u32;
        let mut output = vec![Control::Begin {
            context,
            index,
            key: *key,
            size: bytes.len() as u32,
            digest: Sha256::digest(bytes).into(),
        }];
        for (i, chunk) in bytes.chunks(CHUNK).enumerate() {
            output.push(Control::Chunk {
                context,
                index,
                offset: (i * CHUNK) as u32,
                bytes: chunk.to_vec(),
            });
        }
        output
    }
    pub fn receive(&mut self, control: &Control, now: u64) -> Result<Vec<Control>, Error> {
        let result = self.receive_inner(control, now);
        if result.is_err() {
            self.closed = true;
        }
        result
    }
    fn receive_inner(&mut self, control: &Control, now: u64) -> Result<Vec<Control>, Error> {
        if self.closed || self.done {
            return Err(Error::Closed);
        }
        if now >= self.deadline {
            return Err(Error::Timeout);
        }
        control.validate()?;
        if control.context() != self.context {
            return Err(Error::Identity);
        }
        match control {
            Control::Ack {
                index, key, digest, ..
            } => {
                let (expected, bytes) = self.models.get(self.next).ok_or(Error::Identity)?;
                if *index as usize != self.next
                    || key != expected
                    || *digest != <[u8; 32]>::from(Sha256::digest(bytes))
                {
                    return Err(Error::Identity);
                }
                self.next += 1;
                Ok(self.current())
            }
            Control::Complete { digest, .. }
                if self.next == self.models.len() && *digest == self.digest =>
            {
                self.done = true;
                Ok(vec![])
            }
            _ => Err(Error::Identity),
        }
    }
    #[must_use]
    pub const fn is_done(&self) -> bool {
        self.done && !self.closed
    }
}
struct Pending {
    key: [u8; 32],
    size: usize,
    digest: [u8; 32],
    bytes: Vec<u8>,
    deadline: u64,
}
pub struct Receiver {
    context: Context,
    deadline: u64,
    totals: Option<(usize, usize)>,
    next: usize,
    received: usize,
    pending: Option<Pending>,
    installed: bool,
    keys: BTreeSet<[u8; 32]>,
    hash: Sha256,
    closed: bool,
    done: bool,
}
/// The digest of the settings, and the settings.
pub type Received = ([u8; 32], Vec<u8>);
impl Receiver {
    pub fn new(context: Context, now: u64) -> Result<Self, Error> {
        context.validate()?;
        Ok(Self {
            context,
            deadline: now.checked_add(DEADLINE_MS).ok_or(Error::Bounds)?,
            totals: None,
            next: 0,
            received: 0,
            pending: None,
            installed: false,
            keys: BTreeSet::new(),
            hash: transcript(),
            closed: false,
            done: false,
        })
    }
    #[must_use]
    pub fn deadline(&self) -> u64 {
        self.pending
            .as_ref()
            .map_or(self.deadline, |p| p.deadline.min(self.deadline))
    }
    pub fn receive(&mut self, control: &Control, now: u64) -> Result<Option<Received>, Error> {
        let result = self.receive_inner(control, now);
        if result.is_err() {
            self.closed = true;
        }
        result
    }
    fn receive_inner(&mut self, control: &Control, now: u64) -> Result<Option<Received>, Error> {
        if self.closed || self.done {
            return Err(Error::Closed);
        }
        if now >= self.deadline() {
            return Err(Error::Timeout);
        }
        control.validate()?;
        if control.context() != self.context {
            return Err(Error::Identity);
        }
        match control {
            Control::Start { models, bytes, .. } if self.totals.is_none() => {
                self.totals = Some((*models as usize, *bytes as usize));
            }
            Control::Begin {
                index,
                key,
                size,
                digest,
                ..
            } => {
                let (count, total) = self.totals.ok_or(Error::Identity)?;
                if self.pending.is_some()
                    || *index as usize != self.next
                    || self.next >= count
                    || !self.keys.insert(*key)
                    || self.received + *size as usize > total
                {
                    return Err(Error::Identity);
                }
                self.pending = Some(Pending {
                    key: *key,
                    size: *size as usize,
                    digest: *digest,
                    bytes: Vec::with_capacity(*size as usize),
                    deadline: now.checked_add(PARTIAL_MS).ok_or(Error::Bounds)?,
                });
            }
            Control::Chunk {
                index,
                offset,
                bytes,
                ..
            } => {
                let pending = self.pending.as_mut().ok_or(Error::Identity)?;
                if self.installed
                    || *index as usize != self.next
                    || *offset as usize != pending.bytes.len()
                    || pending.bytes.len() + bytes.len() > pending.size
                {
                    return Err(Error::Identity);
                }
                pending.bytes.extend_from_slice(bytes);
                if pending.bytes.len() == pending.size {
                    if <[u8; 32]>::from(Sha256::digest(&pending.bytes)) != pending.digest {
                        return Err(Error::Integrity);
                    }
                    self.installed = true;
                    return Ok(Some((pending.key, pending.bytes.clone())));
                }
            }
            Control::Done { digest, .. } => {
                if self.pending.is_some()
                    || self.totals != Some((self.next, self.received))
                    || *digest != <[u8; 32]>::from(self.hash.clone().finalize())
                {
                    return Err(Error::Integrity);
                }
                self.done = true;
            }
            _ => return Err(Error::Identity),
        }
        Ok(None)
    }
    /// Call only after validating and installing the model on the owning UI thread.
    pub fn acknowledge(&mut self, now: u64) -> Result<Control, Error> {
        if self.closed || self.done || !self.installed {
            return Err(Error::Closed);
        }
        if now >= self.deadline() {
            self.closed = true;
            return Err(Error::Timeout);
        }
        let pending = self.pending.take().ok_or(Error::Identity)?;
        append(&mut self.hash, &pending.key, &pending.bytes);
        self.received += pending.size;
        let result = Control::Ack {
            context: self.context,
            index: self.next as u32,
            key: pending.key,
            digest: pending.digest,
        };
        self.next += 1;
        self.installed = false;
        Ok(result)
    }
    pub fn completion(&self) -> Result<Control, Error> {
        if !self.done || self.closed {
            return Err(Error::Closed);
        }
        Ok(Control::Complete {
            context: self.context,
            digest: self.hash.clone().finalize().into(),
        })
    }
}
