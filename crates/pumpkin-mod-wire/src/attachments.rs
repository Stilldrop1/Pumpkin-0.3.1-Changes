//! Attachment values a client may see, sent while it may see them.
//!
//! The server sends one ordered stream per connection. Each message carries
//! changed values; a change without a value removes what the client held,
//! either because the mod removed it or because the client may no longer see
//! its holder. Types come from the content snapshot, so a client refuses
//! values the pack never declared as visible.
use crate::components::{Codec, Value};
use crate::{Reader, Snapshot, WireError, Writer, key};
use std::collections::{BTreeMap, BTreeSet};

pub const FEATURE: &str = "pumpkin:attachment-sync";
pub const CHANNEL: &str = "pumpkin:attachment_sync_v1";
pub const MAX_TYPES: usize = 4096;
/// Largest text or byte value a visible attachment may declare.
pub const MAX_VALUE: u32 = 4096;
pub const MAX_MESSAGE: usize = 32 * 1024;
pub const MAX_CHANGES: usize = 1024;
/// Most values one client holds.
pub const MAX_VALUES: usize = 65_536;
const MAGIC: &[u8; 4] = b"PAT1";

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    World,
    Chunk,
    Entity,
    Player,
    BlockEntity,
}

impl Kind {
    pub(crate) const fn tag(self) -> u32 {
        self as u32
    }
    pub(crate) fn from_tag(tag: u32) -> Option<Self> {
        [
            Self::World,
            Self::Chunk,
            Self::Entity,
            Self::Player,
            Self::BlockEntity,
        ]
        .get(tag as usize)
        .copied()
    }
}

/// One visible attachment type in the content snapshot.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Attachment {
    pub id: String,
    pub holder: Kind,
    pub codec: Codec,
}

/// Where a value hangs. Players are addressed by entity id, like vanilla.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Holder {
    World {
        dimension: String,
    },
    Chunk {
        dimension: String,
        x: i32,
        z: i32,
    },
    Entity {
        id: i32,
    },
    Player {
        id: i32,
    },
    BlockEntity {
        dimension: String,
        x: i32,
        y: i32,
        z: i32,
    },
}

impl Holder {
    #[must_use]
    pub const fn kind(&self) -> Kind {
        match self {
            Self::World { .. } => Kind::World,
            Self::Chunk { .. } => Kind::Chunk,
            Self::Entity { .. } => Kind::Entity,
            Self::Player { .. } => Kind::Player,
            Self::BlockEntity { .. } => Kind::BlockEntity,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Change {
    pub holder: Holder,
    pub id: String,
    pub value: Option<Value>,
}

impl Change {
    /// An upper bound on this change's encoded size.
    #[must_use]
    pub const fn size(&self) -> usize {
        let value = match &self.value {
            Some(Value::Text(text)) => text.len(),
            Some(Value::Bytes(bytes)) => bytes.len(),
            _ => 8,
        };
        let dimension = match &self.holder {
            Holder::World { dimension }
            | Holder::Chunk { dimension, .. }
            | Holder::BlockEntity { dimension, .. } => dimension.len(),
            _ => 0,
        };
        40 + dimension + self.id.len() + value
    }
}

pub(crate) fn validate(attachments: &[Attachment]) -> Result<(), WireError> {
    if attachments.len() > MAX_TYPES {
        return Err(WireError::Limit);
    }
    let mut seen = BTreeSet::new();
    for attachment in attachments {
        let fits = match attachment.codec {
            Codec::Text { max_bytes } | Codec::Bytes { max_bytes } => max_bytes <= MAX_VALUE,
            _ => true,
        };
        if !key(&attachment.id)
            || !attachment.codec.valid()
            || !fits
            || !seen.insert(&attachment.id)
        {
            return Err(WireError::Definition("attachment"));
        }
    }
    Ok(())
}

pub fn encode(session: [u8; 32], sequence: u64, changes: &[Change]) -> Result<Vec<u8>, WireError> {
    if session == [0; 32] || sequence == 0 || changes.is_empty() || changes.len() > MAX_CHANGES {
        return Err(WireError::Limit);
    }
    let mut writer = Writer {
        bytes: Vec::new(),
        limit: MAX_MESSAGE,
    };
    writer.raw(MAGIC)?;
    writer.raw(&session)?;
    writer.raw(&sequence.to_be_bytes())?;
    writer.count(changes.len())?;
    for change in changes {
        writer.u32(change.holder.kind().tag())?;
        match &change.holder {
            Holder::World { dimension } => writer.text(dimension)?,
            Holder::Chunk { dimension, x, z } => {
                writer.text(dimension)?;
                writer.u32(*x as u32)?;
                writer.u32(*z as u32)?;
            }
            Holder::Entity { id } | Holder::Player { id } => writer.u32(*id as u32)?,
            Holder::BlockEntity { dimension, x, y, z } => {
                writer.text(dimension)?;
                for value in [x, y, z] {
                    writer.u32(*value as u32)?;
                }
            }
        }
        writer.text(&change.id)?;
        writer.raw(&[u8::from(change.value.is_some())])?;
        if let Some(value) = &change.value {
            writer.value(value)?;
        }
    }
    Ok(writer.bytes)
}

fn decode(bytes: &[u8]) -> Result<([u8; 32], u64, Vec<Change>), WireError> {
    if bytes.len() > MAX_MESSAGE {
        return Err(WireError::Limit);
    }
    let mut reader = Reader {
        bytes,
        budget: 1 << 20,
        states: 0,
    };
    if reader.take(4)? != MAGIC {
        return Err(WireError::Malformed);
    }
    let session = reader.digest()?;
    let sequence = u64::from_be_bytes(
        reader
            .take(8)?
            .try_into()
            .map_err(|_| WireError::Malformed)?,
    );
    let changes = reader.list(MAX_CHANGES, 13, |reader| {
        let kind = Kind::from_tag(reader.u32()?).ok_or(WireError::Malformed)?;
        let holder = match kind {
            Kind::World => Holder::World {
                dimension: reader.text()?,
            },
            Kind::Chunk => Holder::Chunk {
                dimension: reader.text()?,
                x: reader.u32()? as i32,
                z: reader.u32()? as i32,
            },
            Kind::Entity => Holder::Entity {
                id: reader.u32()? as i32,
            },
            Kind::Player => Holder::Player {
                id: reader.u32()? as i32,
            },
            Kind::BlockEntity => Holder::BlockEntity {
                dimension: reader.text()?,
                x: reader.u32()? as i32,
                y: reader.u32()? as i32,
                z: reader.u32()? as i32,
            },
        };
        let id = reader.text()?;
        let value = if reader.flag()? {
            Some(reader.value()?)
        } else {
            None
        };
        Ok(Change { holder, id, value })
    })?;
    if !reader.bytes.is_empty() || changes.is_empty() {
        return Err(WireError::Malformed);
    }
    Ok((session, sequence, changes))
}

/// The values one connection may currently see.
#[derive(Clone, Debug)]
pub struct Replica {
    session: [u8; 32],
    sequence: u64,
    values: BTreeMap<(Holder, String), Value>,
}

impl Replica {
    #[must_use]
    pub const fn new(session: [u8; 32]) -> Self {
        Self {
            session,
            sequence: 0,
            values: BTreeMap::new(),
        }
    }

    /// Apply one message completely, or refuse it and change nothing.
    pub fn apply(&mut self, bytes: &[u8], snapshot: &Snapshot) -> Result<Vec<Change>, WireError> {
        let (session, sequence, changes) = decode(bytes)?;
        if session != self.session || self.sequence.checked_add(1) != Some(sequence) {
            return Err(WireError::Definition("attachment session or sequence"));
        }
        let mut seen = BTreeSet::new();
        for change in &changes {
            let declared = snapshot
                .attachments
                .iter()
                .find(|attachment| attachment.id == change.id)
                .ok_or(WireError::Definition("undeclared attachment"))?;
            let place = (change.holder.clone(), change.id.clone());
            if declared.holder != change.holder.kind()
                || change
                    .value
                    .as_ref()
                    .is_some_and(|value| !declared.codec.accepts(value))
                || (change.value.is_none() && !self.values.contains_key(&place))
                || !seen.insert(place)
            {
                return Err(WireError::Definition("attachment value"));
            }
        }
        if self.values.len()
            + changes
                .iter()
                .filter(|change| change.value.is_some())
                .count()
            > MAX_VALUES + MAX_CHANGES
        {
            return Err(WireError::Limit);
        }
        for change in &changes {
            let place = (change.holder.clone(), change.id.clone());
            match &change.value {
                Some(value) => {
                    self.values.insert(place, value.clone());
                }
                None => {
                    self.values.remove(&place);
                }
            }
        }
        self.sequence = sequence;
        Ok(changes)
    }

    #[must_use]
    pub fn get(&self, holder: &Holder, id: &str) -> Option<&Value> {
        self.values.get(&(holder.clone(), id.to_owned()))
    }
    pub fn values(&self) -> impl Iterator<Item = (&Holder, &str, &Value)> {
        self.values
            .iter()
            .map(|((holder, id), value)| (holder, id.as_str(), value))
    }
    #[must_use]
    pub fn len(&self) -> usize {
        self.values.len()
    }
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.values.is_empty()
    }
}
