//! Opt-in session-bound payload framing. Routing metadata never grants player authority.
use crate::readiness::Identity;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, VecDeque};
use thiserror::Error;

pub const CHANNEL: &str = "pumpkin:payload_v1";
pub const MAX_FRAGMENT: usize = 4096;
pub const MAX_MESSAGE: usize = 65536;
pub const MAX_CHANNELS: usize = 128;
pub const MAX_QUEUED: usize = 32;
pub const MAX_BUFFERED: usize = 256 * 1024;
pub const ASSEMBLY_TIMEOUT_MS: u64 = 5000;
const HEADER: usize = 64;
pub mod configuration;
pub mod preplay;
pub mod selection;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Phase {
    Configuration,
    Play,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Direction {
    ToServer,
    ToClient,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Registration {
    pub key: String,
    pub version: u32,
    pub phase: Phase,
    pub direction: Direction,
    pub max_bytes: usize,
}
impl Registration {
    pub fn validate(&self) -> Result<(), Error> {
        let Some((owner, path)) = self.key.split_once(':') else {
            return Err(Error::Registration);
        };
        if !(2..=64).contains(&owner.len())
            || !owner.as_bytes()[0].is_ascii_lowercase()
            || !owner
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
            || path.is_empty()
            || path.len() > 192
            || !path.split('/').all(|s| {
                !matches!(s, "" | "." | "..")
                    && s.bytes().all(|b| {
                        b.is_ascii_lowercase() || b.is_ascii_digit() || b"_.-".contains(&b)
                    })
            })
            || self.version == 0
            || !(1..=MAX_MESSAGE).contains(&self.max_bytes)
        {
            return Err(Error::Registration);
        }
        Ok(())
    }
}

/// Both endpoints use the already checked readiness identity and Minecraft protocol.
#[must_use]
pub fn session_binding(identity: &Identity, minecraft_protocol: i32) -> [u8; 32] {
    let mut hash = Sha256::new();
    hash.update(b"pumpkin-payload-session-v1\0");
    hash.update(minecraft_protocol.to_be_bytes());
    hash.update(identity.encode());
    hash.finalize().into()
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum Error {
    #[error("invalid payload registration or selection")]
    Registration,
    #[error("malformed or oversized payload fragment")]
    Malformed,
    #[error("payload belongs to another connection")]
    Session,
    #[error("payload channel, version, phase or direction was not selected")]
    Unsolicited,
    #[error("payload sequence or fragment order is stale")]
    Replay,
    #[error("payload assembly deadline expired")]
    Timeout,
    #[error("payload queue or rate quota exhausted")]
    Backpressure,
    #[error("payload connection is closed")]
    Closed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Fragment<'a> {
    pub session: [u8; 32],
    pub sequence: u64,
    pub version: u32,
    pub phase: Phase,
    pub direction: Direction,
    pub total: u32,
    pub offset: u32,
    pub key: &'a str,
    pub bytes: &'a [u8],
}
impl Fragment<'_> {
    fn validate(&self) -> Result<(), Error> {
        Registration {
            key: self.key.into(),
            version: self.version,
            phase: self.phase,
            direction: self.direction,
            max_bytes: self.total as usize,
        }
        .validate()
        .map_err(|_| Error::Malformed)?;
        if self.session == [0; 32]
            || self.sequence == 0
            || self.sequence == u64::MAX
            || self.bytes.is_empty()
            || self.bytes.len() > MAX_FRAGMENT
            || (self.offset as usize)
                .checked_add(self.bytes.len())
                .is_none_or(|end| end > self.total as usize)
        {
            return Err(Error::Malformed);
        }
        Ok(())
    }
    pub fn encode(&self) -> Result<Vec<u8>, Error> {
        self.validate()?;
        let mut bytes = Vec::with_capacity(HEADER + self.key.len() + self.bytes.len());
        bytes.extend(b"PMP1");
        bytes.extend(self.session);
        bytes.extend(self.sequence.to_be_bytes());
        bytes.extend(self.version.to_be_bytes());
        bytes.push(match self.phase {
            Phase::Configuration => 0,
            Phase::Play => 1,
        });
        bytes.push(match self.direction {
            Direction::ToServer => 0,
            Direction::ToClient => 1,
        });
        bytes.extend((self.key.len() as u16).to_be_bytes());
        bytes.extend(self.total.to_be_bytes());
        bytes.extend(self.offset.to_be_bytes());
        bytes.extend((self.bytes.len() as u32).to_be_bytes());
        bytes.extend(self.key.as_bytes());
        bytes.extend(self.bytes);
        Ok(bytes)
    }
}
fn array<const N: usize>(bytes: &[u8], at: usize) -> Result<[u8; N], Error> {
    bytes
        .get(at..)
        .and_then(<[u8]>::first_chunk)
        .copied()
        .ok_or(Error::Malformed)
}
pub fn decode(bytes: &[u8]) -> Result<Fragment<'_>, Error> {
    if bytes.len() < HEADER || bytes.len() > HEADER + 257 + MAX_FRAGMENT || &bytes[..4] != b"PMP1" {
        return Err(Error::Malformed);
    }
    let u32_at = |n: usize| array(bytes, n).map(u32::from_be_bytes);
    let key_len = usize::from(u16::from_be_bytes(array(bytes, 50)?));
    let len = u32_at(60)? as usize;
    if key_len > 257 || len > MAX_FRAGMENT || HEADER + key_len + len != bytes.len() {
        return Err(Error::Malformed);
    }
    let fragment = Fragment {
        session: array(bytes, 4)?,
        sequence: u64::from_be_bytes(array(bytes, 36)?),
        version: u32_at(44)?,
        phase: match bytes[48] {
            0 => Phase::Configuration,
            1 => Phase::Play,
            _ => return Err(Error::Malformed),
        },
        direction: match bytes[49] {
            0 => Direction::ToServer,
            1 => Direction::ToClient,
            _ => return Err(Error::Malformed),
        },
        total: u32_at(52)?,
        offset: u32_at(56)?,
        key: std::str::from_utf8(&bytes[HEADER..HEADER + key_len]).map_err(|_| Error::Malformed)?,
        bytes: &bytes[HEADER + key_len..],
    };
    fragment.validate()?;
    Ok(fragment)
}

pub fn split<'a>(
    session: [u8; 32],
    sequence: u64,
    registration: &'a Registration,
    bytes: &'a [u8],
) -> Result<Vec<Fragment<'a>>, Error> {
    registration.validate()?;
    if bytes.is_empty() || bytes.len() > registration.max_bytes {
        return Err(Error::Malformed);
    }
    let mut fragments = Vec::new();
    for (index, part) in bytes.chunks(MAX_FRAGMENT).enumerate() {
        let fragment = Fragment {
            session,
            sequence,
            version: registration.version,
            phase: registration.phase,
            direction: registration.direction,
            total: bytes.len() as u32,
            offset: (index * MAX_FRAGMENT) as u32,
            key: &registration.key,
            bytes: part,
        };
        fragment.validate()?;
        fragments.push(fragment);
    }
    Ok(fragments)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Message {
    pub key: String,
    pub version: u32,
    pub sequence: u64,
    pub bytes: Vec<u8>,
}
struct Assembly {
    sequence: u64,
    deadline: u64,
    total: usize,
    bytes: Vec<u8>,
}
struct Selected {
    registration: Registration,
    last: u64,
    assembly: Option<Assembly>,
}

/// Construct only from the intersection of approved local declarations and peer selections.
/// Any receive error retires the connection; queued partial effects are discarded.
pub struct Receiver {
    session: [u8; 32],
    phase: Phase,
    direction: Direction,
    selected: BTreeMap<String, Selected>,
    queue: VecDeque<Message>,
    buffered: usize,
    last_now: u64,
    window: u64,
    fragments: usize,
    wire_bytes: usize,
    closed: bool,
}
impl Receiver {
    #[must_use]
    pub fn is_idle(&self) -> bool {
        !self.closed
            && self.queue.is_empty()
            && self.selected.values().all(|s| s.assembly.is_none())
    }
    #[must_use]
    pub fn pending_deadline(&self) -> Option<u64> {
        self.selected
            .values()
            .filter_map(|s| s.assembly.as_ref().map(|a| a.deadline))
            .min()
    }
    pub fn new(
        session: [u8; 32],
        phase: Phase,
        direction: Direction,
        registrations: Vec<Registration>,
    ) -> Result<Self, Error> {
        if session == [0; 32] || registrations.len() > MAX_CHANNELS {
            return Err(Error::Registration);
        }
        let mut selected = BTreeMap::new();
        for registration in registrations {
            registration.validate()?;
            if registration.phase != phase || registration.direction != direction {
                return Err(Error::Registration);
            }
            if selected
                .insert(
                    registration.key.clone(),
                    Selected {
                        registration,
                        last: 0,
                        assembly: None,
                    },
                )
                .is_some()
            {
                return Err(Error::Registration);
            }
        }
        Ok(Self {
            session,
            phase,
            direction,
            selected,
            queue: VecDeque::new(),
            buffered: 0,
            last_now: 0,
            window: 0,
            fragments: 0,
            wire_bytes: 0,
            closed: false,
        })
    }
    pub fn receive(&mut self, bytes: &[u8], now_ms: u64) -> Result<(), Error> {
        if self.closed {
            return Err(Error::Closed);
        }
        let result = self.receive_inner(bytes, now_ms);
        if result.is_err() {
            self.close();
        }
        result
    }
    fn receive_inner(&mut self, bytes: &[u8], now_ms: u64) -> Result<(), Error> {
        self.check_time(now_ms)?;
        if now_ms / 1000 != self.window {
            self.window = now_ms / 1000;
            self.fragments = 0;
            self.wire_bytes = 0;
        }
        self.fragments += 1;
        self.wire_bytes = self.wire_bytes.saturating_add(bytes.len());
        if self.fragments > 256 || self.wire_bytes > 512 * 1024 {
            return Err(Error::Backpressure);
        }
        let f = decode(bytes)?;
        if f.session != self.session {
            return Err(Error::Session);
        }
        if f.phase != self.phase || f.direction != self.direction {
            return Err(Error::Unsolicited);
        }
        let slot = self.selected.get_mut(f.key).ok_or(Error::Unsolicited)?;
        if f.version != slot.registration.version || f.total as usize > slot.registration.max_bytes
        {
            return Err(Error::Unsolicited);
        }
        if slot.assembly.is_none() {
            if f.offset != 0 || f.sequence <= slot.last {
                return Err(Error::Replay);
            }
            if self.buffered + f.total as usize > MAX_BUFFERED || self.queue.len() >= MAX_QUEUED {
                return Err(Error::Backpressure);
            }
            self.buffered += f.total as usize;
            slot.last = f.sequence;
            slot.assembly = Some(Assembly {
                sequence: f.sequence,
                deadline: now_ms.saturating_add(ASSEMBLY_TIMEOUT_MS),
                total: f.total as usize,
                bytes: Vec::with_capacity(f.total as usize),
            });
        }
        let assembly = slot.assembly.as_mut().ok_or(Error::Replay)?;
        if f.sequence != assembly.sequence
            || f.total as usize != assembly.total
            || f.offset as usize != assembly.bytes.len()
        {
            return Err(Error::Replay);
        }
        assembly.bytes.extend(f.bytes);
        if assembly.bytes.len() == assembly.total {
            if self.queue.len() >= MAX_QUEUED {
                return Err(Error::Backpressure);
            }
            let assembly = slot.assembly.take().ok_or(Error::Replay)?;
            self.queue.push_back(Message {
                key: f.key.into(),
                version: f.version,
                sequence: f.sequence,
                bytes: assembly.bytes,
            });
        }
        Ok(())
    }
    fn check_time(&mut self, now_ms: u64) -> Result<(), Error> {
        if now_ms < self.last_now {
            return Err(Error::Timeout);
        }
        self.last_now = now_ms;
        if self
            .selected
            .values()
            .any(|s| s.assembly.as_ref().is_some_and(|a| now_ms >= a.deadline))
        {
            return Err(Error::Timeout);
        }
        Ok(())
    }
    pub fn poll(&mut self, now_ms: u64) -> Result<Option<Message>, Error> {
        self.check_deadlines(now_ms)?;
        let message = self.queue.pop_front();
        if let Some(message) = &message {
            self.buffered -= message.bytes.len();
        }
        Ok(message)
    }
    pub fn check_deadlines(&mut self, now_ms: u64) -> Result<(), Error> {
        if self.closed {
            return Err(Error::Closed);
        }
        if let Err(error) = self.check_time(now_ms) {
            self.close();
            return Err(error);
        }
        Ok(())
    }
    pub fn close(&mut self) {
        self.closed = true;
        self.queue.clear();
        self.selected.clear();
        self.buffered = 0;
    }
}
