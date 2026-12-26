//! The messages that the server, the client and mods share, with their limits.
#![cfg_attr(test, allow(clippy::unwrap_used))]
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use thiserror::Error;
const MAGIC: &[u8; 8] = b"PUMPMOD1";
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Snapshot {
    pub minecraft_protocol: i32,
    pub base_fingerprint: [u8; 32],
    pub registry_fingerprint: [u8; 32],
    pub pack_fingerprint: [u8; 32],
    pub blocks: Vec<Block>,
    pub items: Vec<Item>,
    pub assets: Vec<AssetReference>,
    /// Mod registries of class Synchronized, frozen on the server. Empty for
    /// packs without them; such snapshots keep the version-1 encoding.
    pub registries: Vec<SyncedRegistry>,
    /// Item components clients receive. Empty for packs without them; only
    /// snapshots that have some use the version-3 encoding.
    pub components: Vec<components::Component>,
    pub component_defaults: Vec<components::Default>,
    /// Attachments some clients may see (version 3).
    pub attachments: Vec<attachments::Attachment>,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SyncedRegistry {
    pub id: String,
    /// Sorted by id; the index is the numeric id.
    pub entries: Vec<SyncedEntry>,
    pub aliases: Vec<(String, u32)>,
    pub tags: Vec<(String, Vec<u32>)>,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SyncedEntry {
    pub id: String,
    pub value: Vec<u8>,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Block {
    pub id: u32,
    pub key: String,
    pub properties: Vec<Property>,
    pub states: Vec<BlockState>,
    pub default_state: u32,
    pub texture: String,
    /// Drops nothing unless mined with a correct tool; clients use the vanilla
    /// not-correct-tool mining divisor. Only version-5 snapshots carry it.
    pub requires_tool: bool,
    /// Destroy time as `f32::to_bits` (vanilla: -1 is unbreakable), for client
    /// mining speed. `None` in snapshots before version 5.
    pub hardness: Option<u32>,
    /// Vanilla `SoundType` name (`stone`, `wood`, `metal`, ...) for break, step,
    /// place, hit and fall sounds. `None` (clients play stone) in snapshots before
    /// version 6; a snapshot with no sounds keeps its older encoding.
    pub sound: Option<String>,
}
impl Block {
    #[must_use]
    pub fn hardness_value(&self) -> Option<f32> {
        self.hardness.map(f32::from_bits)
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BlockState {
    pub id: u32,
    pub values: BTreeMap<String, String>,
    pub emission: u8,
    pub opacity: u8,
    /// Declared shapes; `None` is a full cube.
    pub shape: Option<StateShape>,
}
/// Boxes in sixteenths of a block: `[min_x, min_y, min_z, max_x, max_y, max_z]`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StateShape {
    pub collision: Vec<[u8; 6]>,
    pub selection: Vec<[u8; 6]>,
    pub occlusion: Vec<[u8; 6]>,
    pub support: Vec<[u8; 6]>,
}
impl StateShape {
    pub const MAX_BOXES: usize = 16;
    const fn lists(&self) -> [&Vec<[u8; 6]>; 4] {
        [
            &self.collision,
            &self.selection,
            &self.occlusion,
            &self.support,
        ]
    }
    fn valid(&self) -> bool {
        self.lists().iter().all(|boxes| {
            boxes.len() <= Self::MAX_BOXES
                && boxes
                    .iter()
                    .all(|b| (0..3).all(|i| b[i] < b[i + 3] && b[i + 3] <= 16))
        })
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    pub id: u32,
    pub key: String,
    pub stack_limit: u32,
    pub placed_block: Option<u32>,
    pub texture: String,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Property {
    pub name: String,
    pub domain: Domain,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Domain {
    Boolean,
    Integer { min: i32, max: i32 },
    Choices(Vec<String>),
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AssetReference {
    pub key: String,
    pub path: String,
    pub digest: [u8; 32],
}
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    pub payload_bytes: usize,
    pub decoded_bytes: usize,
    pub blocks: usize,
    pub items: usize,
    pub states: usize,
    pub assets: usize,
    pub registries: usize,
    pub registry_entries: usize,
    pub vanilla_block_count: u32,
    pub vanilla_state_count: u32,
    pub vanilla_item_count: u32,
}
impl Default for Limits {
    fn default() -> Self {
        Self {
            payload_bytes: 8 << 20,
            decoded_bytes: 64 << 20,
            blocks: 4096,
            items: 4096,
            states: 262144,
            assets: 4096,
            registries: 256,
            registry_entries: 65_536,
            vanilla_block_count: 0,
            vanilla_state_count: 0,
            vanilla_item_count: 0,
        }
    }
}

impl Limits {
    fn effective(self) -> Self {
        let ceiling = Self::default();
        Self {
            payload_bytes: self.payload_bytes.min(ceiling.payload_bytes),
            decoded_bytes: self.decoded_bytes.min(ceiling.decoded_bytes),
            blocks: self.blocks.min(ceiling.blocks),
            items: self.items.min(ceiling.items),
            states: self.states.min(ceiling.states),
            assets: self.assets.min(ceiling.assets),
            registries: self.registries.min(ceiling.registries),
            registry_entries: self.registry_entries.min(ceiling.registry_entries),
            ..self
        }
    }
}
#[derive(Debug, Error, PartialEq, Eq)]
pub enum WireError {
    #[error("wire snapshot exceeds its quota")]
    Limit,
    #[error("malformed wire snapshot")]
    Malformed,
    #[error("snapshot digest mismatch")]
    Digest,
    #[error("invalid snapshot definition: {0}")]
    Definition(&'static str),
}
pub struct EncodedSnapshot {
    payload: Vec<u8>,
    digest: [u8; 32],
}
impl EncodedSnapshot {
    #[must_use]
    pub fn payload(&self) -> &[u8] {
        &self.payload
    }
    #[must_use]
    pub const fn digest(&self) -> [u8; 32] {
        self.digest
    }
}

fn token(s: &str) -> bool {
    !s.is_empty()
        && s.as_bytes()[0].is_ascii_lowercase()
        && s.len() <= 64
        && s.bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-')
}
fn key(s: &str) -> bool {
    let Some((namespace, path)) = s.split_once(':') else {
        return false;
    };
    token(namespace)
        && path.len() <= 192
        && path.split('/').all(|part| {
            !matches!(part, "" | "." | "..")
                && part
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"_.-".contains(&b))
        })
}
fn valid_value(domain: &Domain, value: &str) -> bool {
    match domain {
        Domain::Boolean => matches!(value, "false" | "true"),
        Domain::Integer { min, max } => value
            .parse::<i32>()
            .is_ok_and(|n| n >= *min && n <= *max && n.to_string() == value),
        Domain::Choices(values) => values.iter().any(|candidate| candidate == value),
    }
}
impl Snapshot {
    #[expect(
        clippy::too_many_lines,
        reason = "one check after another, in the order of the message"
    )]
    pub fn validate(&self, limits: &Limits) -> Result<(), WireError> {
        let limits = limits.effective();
        if self.minecraft_protocol <= 0 {
            return Err(WireError::Definition("Minecraft protocol"));
        }
        if self.blocks.len() > limits.blocks
            || self.items.len() > limits.items
            || self.assets.len() > limits.assets
        {
            return Err(WireError::Limit);
        }
        let mut block_ids = BTreeSet::new();
        let mut block_keys = BTreeSet::new();
        let mut state_ids = BTreeSet::new();
        for block in &self.blocks {
            if !key(&block.key)
                || !key(&block.texture)
                || block.id < limits.vanilla_block_count
                || !block_ids.insert(block.id)
                || !block_keys.insert(&block.key)
            {
                return Err(WireError::Definition("block key or ID"));
            }
            if block
                .sound
                .as_ref()
                .is_some_and(|sound| !token(sound) || sound.len() > 32)
            {
                return Err(WireError::Definition("block sound type"));
            }
            if block.properties.len() > 16 {
                return Err(WireError::Limit);
            }
            let mut properties = BTreeMap::new();
            let mut count = 1usize;
            for property in &block.properties {
                if !token(&property.name)
                    || properties
                        .insert(&property.name, &property.domain)
                        .is_some()
                {
                    return Err(WireError::Definition("property name"));
                }
                let size = match &property.domain {
                    Domain::Boolean => 2,
                    Domain::Integer { min, max } => {
                        usize::try_from(i64::from(*max) - i64::from(*min) + 1)
                            .map_err(|_| WireError::Definition("integer domain"))?
                    }
                    Domain::Choices(values) => {
                        let unique: BTreeSet<_> = values.iter().collect();
                        if unique.len() != values.len() || values.iter().any(|v| !token(v)) {
                            return Err(WireError::Definition("choice domain"));
                        }
                        values.len()
                    }
                };
                if size == 0 || size > 256 {
                    return Err(WireError::Definition("property domain size"));
                }
                count = count
                    .checked_mul(size)
                    .filter(|n| *n <= 4096)
                    .ok_or(WireError::Limit)?;
            }
            if block.states.len() != count
                || !block
                    .states
                    .iter()
                    .any(|state| state.id == block.default_state)
            {
                return Err(WireError::Definition("state set or default"));
            }
            let mut assignments = BTreeSet::new();
            for state in &block.states {
                if state.id < limits.vanilla_state_count
                    || !state_ids.insert(state.id)
                    || state.emission > 15
                    || state.opacity > 15
                {
                    return Err(WireError::Definition("state ID or light"));
                }
                if state.shape.as_ref().is_some_and(|shape| !shape.valid()) {
                    return Err(WireError::Definition("state shape"));
                }
                if state_ids.len() > limits.states {
                    return Err(WireError::Limit);
                }
                if state.values.len() != properties.len()
                    || !state.values.iter().all(|(name, value)| {
                        properties
                            .get(name)
                            .is_some_and(|domain| valid_value(domain, value))
                    })
                    || !assignments.insert(&state.values)
                {
                    return Err(WireError::Definition("state assignment"));
                }
            }
        }
        let mut item_ids = BTreeSet::new();
        let mut item_keys = BTreeSet::new();
        for item in &self.items {
            if !key(&item.key)
                || !key(&item.texture)
                || item.id < limits.vanilla_item_count
                || !item_ids.insert(item.id)
                || !item_keys.insert(&item.key)
                || !(1..=64).contains(&item.stack_limit)
            {
                return Err(WireError::Definition("item"));
            }
            if item
                .placed_block
                .is_some_and(|id| id >= limits.vanilla_block_count && !block_ids.contains(&id))
            {
                return Err(WireError::Definition("placement reference"));
            }
        }
        attachments::validate(&self.attachments)?;
        components::validate(&self.components, &self.component_defaults, &item_keys)?;
        let mut assets = BTreeSet::new();
        for asset in &self.assets {
            if !key(&asset.key)
                || !assets.insert(&asset.key)
                || asset.path.len() > 240
                || asset.path.split('/').any(|part| {
                    matches!(part, "" | "." | "..")
                        || !part
                            .bytes()
                            .all(|b| b.is_ascii_alphanumeric() || b"_.-".contains(&b))
                })
            {
                return Err(WireError::Definition("asset reference"));
            }
        }
        if self.registries.len() > limits.registries {
            return Err(WireError::Limit);
        }
        let mut registry_ids = BTreeSet::new();
        let mut total = 0usize;
        for registry in &self.registries {
            if !key(&registry.id) || !registry_ids.insert(&registry.id) {
                return Err(WireError::Definition("registry id"));
            }
            total = total
                .checked_add(registry.entries.len())
                .filter(|n| *n <= limits.registry_entries)
                .ok_or(WireError::Limit)?;
            let count = u32::try_from(registry.entries.len()).map_err(|_| WireError::Limit)?;
            if !registry.entries.iter().all(|entry| key(&entry.id))
                || !registry
                    .entries
                    .windows(2)
                    .all(|pair| pair[0].id < pair[1].id)
            {
                return Err(WireError::Definition(
                    "registry entries must be sorted keys",
                ));
            }
            let mut aliases = BTreeSet::new();
            for (from, to) in &registry.aliases {
                if !key(from)
                    || *to >= count
                    || !aliases.insert(from)
                    || registry
                        .entries
                        .binary_search_by(|entry| entry.id.as_str().cmp(from))
                        .is_ok()
                {
                    return Err(WireError::Definition("registry alias"));
                }
            }
            let mut tags = BTreeSet::new();
            for (id, members) in &registry.tags {
                if !key(id)
                    || !tags.insert(id)
                    || !members.windows(2).all(|pair| pair[0] < pair[1])
                    || members.iter().any(|member| *member >= count)
                {
                    return Err(WireError::Definition("registry tag"));
                }
            }
        }
        Ok(())
    }
}

#[expect(
    clippy::too_many_lines,
    reason = "one field after another, in the order of the message"
)]
pub fn encode_snapshot(snapshot: &Snapshot, limits: &Limits) -> Result<EncodedSnapshot, WireError> {
    let limits = limits.effective();
    snapshot.validate(&limits)?;
    let mut writer = Writer {
        bytes: Vec::new(),
        limit: limits.payload_bytes,
    };
    let shaped = snapshot
        .blocks
        .iter()
        .flat_map(|block| &block.states)
        .any(|state| state.shape.is_some());
    let flagged = snapshot
        .blocks
        .iter()
        .any(|block| block.requires_tool || block.hardness.is_some());
    let sounded = snapshot.blocks.iter().any(|block| block.sound.is_some());
    let version = match (
        shaped,
        snapshot.components.is_empty() && snapshot.attachments.is_empty(),
        snapshot.registries.is_empty(),
    ) {
        _ if sounded => 6,
        _ if flagged => 5,
        (true, _, _) => 4,
        (false, false, _) => 3,
        (false, true, false) => 2,
        (false, true, true) => 1,
    };
    writer.u32(version)?;
    writer.u32(snapshot.minecraft_protocol as u32)?;
    for hash in [
        &snapshot.base_fingerprint,
        &snapshot.registry_fingerprint,
        &snapshot.pack_fingerprint,
    ] {
        writer.raw(hash)?;
    }
    let mut blocks: Vec<_> = snapshot.blocks.iter().collect();
    blocks.sort_by(|a, b| a.key.cmp(&b.key));
    writer.count(blocks.len())?;
    for block in blocks {
        writer.u32(block.id)?;
        writer.text(&block.key)?;
        let mut properties: Vec<_> = block.properties.iter().collect();
        properties.sort_by(|a, b| a.name.cmp(&b.name));
        writer.count(properties.len())?;
        for property in properties {
            writer.text(&property.name)?;
            match &property.domain {
                Domain::Boolean => writer.u32(0)?,
                Domain::Integer { min, max } => {
                    writer.u32(1)?;
                    writer.u32(*min as u32)?;
                    writer.u32(*max as u32)?;
                }
                Domain::Choices(values) => {
                    writer.u32(2)?;
                    let mut values: Vec<_> = values.iter().collect();
                    values.sort();
                    writer.count(values.len())?;
                    for value in values {
                        writer.text(value)?;
                    }
                }
            }
        }
        let mut states: Vec<_> = block.states.iter().collect();
        states.sort_by_key(|state| state.id);
        writer.count(states.len())?;
        for state in states {
            writer.u32(state.id)?;
            writer.count(state.values.len())?;
            for (name, value) in &state.values {
                writer.text(name)?;
                writer.text(value)?;
            }
            writer.raw(&[state.emission, state.opacity])?;
            if version >= 4 {
                writer.shape(state.shape.as_ref())?;
            }
        }
        writer.u32(block.default_state)?;
        writer.text(&block.texture)?;
        if version >= 5 {
            writer.raw(&[u8::from(block.requires_tool)])?;
            writer.raw(&[u8::from(block.hardness.is_some())])?;
            if let Some(bits) = block.hardness {
                writer.u32(bits)?;
            }
        }
        if version >= 6 {
            writer.raw(&[u8::from(block.sound.is_some())])?;
            if let Some(sound) = &block.sound {
                writer.text(sound)?;
            }
        }
    }
    let mut items: Vec<_> = snapshot.items.iter().collect();
    items.sort_by(|a, b| a.key.cmp(&b.key));
    writer.count(items.len())?;
    for item in items {
        writer.u32(item.id)?;
        writer.text(&item.key)?;
        writer.u32(item.stack_limit)?;
        writer.raw(&[u8::from(item.placed_block.is_some())])?;
        if let Some(id) = item.placed_block {
            writer.u32(id)?;
        }
        writer.text(&item.texture)?;
    }
    let mut assets: Vec<_> = snapshot.assets.iter().collect();
    assets.sort_by(|a, b| a.key.cmp(&b.key));
    writer.count(assets.len())?;
    for asset in assets {
        writer.text(&asset.key)?;
        writer.text(&asset.path)?;
        writer.raw(&asset.digest)?;
    }
    if version >= 2 {
        let mut registries: Vec<_> = snapshot.registries.iter().collect();
        registries.sort_by(|a, b| a.id.cmp(&b.id));
        writer.count(registries.len())?;
        for registry in registries {
            writer.text(&registry.id)?;
            writer.count(registry.entries.len())?;
            for entry in &registry.entries {
                writer.text(&entry.id)?;
                writer.count(entry.value.len())?;
                writer.raw(&entry.value)?;
            }
            let mut aliases: Vec<_> = registry.aliases.iter().collect();
            aliases.sort();
            writer.count(aliases.len())?;
            for (from, to) in aliases {
                writer.text(from)?;
                writer.u32(*to)?;
            }
            let mut tags: Vec<_> = registry.tags.iter().collect();
            tags.sort();
            writer.count(tags.len())?;
            for (id, members) in tags {
                writer.text(id)?;
                writer.count(members.len())?;
                for member in members {
                    writer.u32(*member)?;
                }
            }
        }
    }
    if version >= 3 {
        writer.components(&snapshot.components, &snapshot.component_defaults)?;
        writer.attachments(&snapshot.attachments)?;
    }
    let digest = Sha256::digest(&writer.bytes).into();
    let mut payload = Vec::with_capacity(writer.bytes.len() + 44);
    payload.extend(MAGIC);
    payload.extend((writer.bytes.len() as u32).to_be_bytes());
    payload.extend(digest);
    payload.extend(writer.bytes);
    Ok(EncodedSnapshot { payload, digest })
}
struct Writer {
    bytes: Vec<u8>,
    limit: usize,
}
impl Writer {
    fn raw(&mut self, bytes: &[u8]) -> Result<(), WireError> {
        if bytes.len() > self.limit.saturating_sub(self.bytes.len()) {
            return Err(WireError::Limit);
        }
        self.bytes
            .try_reserve(bytes.len())
            .map_err(|_| WireError::Limit)?;
        self.bytes.extend(bytes);
        Ok(())
    }
    fn u32(&mut self, n: u32) -> Result<(), WireError> {
        self.raw(&n.to_be_bytes())
    }
    fn count(&mut self, n: usize) -> Result<(), WireError> {
        self.u32(n.try_into().map_err(|_| WireError::Limit)?)
    }
    fn text(&mut self, s: &str) -> Result<(), WireError> {
        self.count(s.len())?;
        self.raw(s.as_bytes())
    }
    fn shape(&mut self, shape: Option<&StateShape>) -> Result<(), WireError> {
        let Some(shape) = shape else {
            return self.raw(&[0]);
        };
        self.raw(&[1])?;
        for boxes in shape.lists() {
            self.count(boxes.len())?;
            for b in boxes {
                self.raw(b)?;
            }
        }
        Ok(())
    }
}
struct Reader<'a> {
    bytes: &'a [u8],
    budget: usize,
    states: usize,
}
impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8], WireError> {
        let (head, tail) = self.bytes.split_at_checked(n).ok_or(WireError::Malformed)?;
        self.bytes = tail;
        Ok(head)
    }
    fn u32(&mut self) -> Result<u32, WireError> {
        Ok(u32::from_be_bytes(
            self.take(4)?.try_into().map_err(|_| WireError::Malformed)?,
        ))
    }
    fn byte(&mut self) -> Result<u8, WireError> {
        Ok(self.take(1)?[0])
    }
    fn digest(&mut self) -> Result<[u8; 32], WireError> {
        self.take(32)?.try_into().map_err(|_| WireError::Malformed)
    }
    fn charge(&mut self, n: usize) -> Result<(), WireError> {
        self.budget = self.budget.checked_sub(n).ok_or(WireError::Limit)?;
        Ok(())
    }
    fn text(&mut self) -> Result<String, WireError> {
        let len = self.u32()? as usize;
        if len > 257 {
            return Err(WireError::Limit);
        }
        self.charge(len)?;
        let bytes = self.take(len)?;
        Ok(std::str::from_utf8(bytes)
            .map_err(|_| WireError::Malformed)?
            .to_owned())
    }
    fn list<T>(
        &mut self,
        max: usize,
        min: usize,
        mut read: impl FnMut(&mut Self) -> Result<T, WireError>,
    ) -> Result<Vec<T>, WireError> {
        let n = self.u32()? as usize;
        if n > max {
            return Err(WireError::Limit);
        }
        if n > self.bytes.len() / min {
            return Err(WireError::Malformed);
        }
        self.charge(n.checked_mul(size_of::<T>()).ok_or(WireError::Limit)?)?;
        let mut values = Vec::new();
        values.try_reserve_exact(n).map_err(|_| WireError::Limit)?;
        for _ in 0..n {
            values.push(read(self)?);
        }
        Ok(values)
    }
    fn property(&mut self) -> Result<Property, WireError> {
        let name = self.text()?;
        let domain = match self.u32()? {
            0 => Domain::Boolean,
            1 => Domain::Integer {
                min: self.u32()? as i32,
                max: self.u32()? as i32,
            },
            2 => Domain::Choices(self.list(256, 4, Self::text)?),
            _ => return Err(WireError::Malformed),
        };
        Ok(Property { name, domain })
    }
    fn state(&mut self, shaped: bool) -> Result<BlockState, WireError> {
        let id = self.u32()?;
        let pairs = self.list(16, 8, |reader| Ok((reader.text()?, reader.text()?)))?;
        self.charge(pairs.len() * size_of::<(String, String)>() * 2)?;
        let mut values = BTreeMap::new();
        for (key, value) in pairs {
            if values.insert(key, value).is_some() {
                return Err(WireError::Definition("duplicate assignment"));
            }
        }
        Ok(BlockState {
            id,
            values,
            emission: self.byte()?,
            opacity: self.byte()?,
            shape: if shaped { self.shape()? } else { None },
        })
    }
    fn shape(&mut self) -> Result<Option<StateShape>, WireError> {
        if self.byte()? == 0 {
            return Ok(None);
        }
        let mut boxes = || {
            self.list(StateShape::MAX_BOXES, 6, |reader| {
                reader.take(6)?.try_into().map_err(|_| WireError::Malformed)
            })
        };
        Ok(Some(StateShape {
            collision: boxes()?,
            selection: boxes()?,
            occlusion: boxes()?,
            support: boxes()?,
        }))
    }
    fn block(&mut self, version: u32) -> Result<Block, WireError> {
        Ok(Block {
            id: self.u32()?,
            key: self.text()?,
            properties: self.list(16, 8, Self::property)?,
            states: self.state_list(version >= 4)?,
            default_state: self.u32()?,
            texture: self.text()?,
            requires_tool: version >= 5 && self.flag()?,
            hardness: if version >= 5 && self.flag()? {
                let bits = self.u32()?;
                if !f32::from_bits(bits).is_finite() {
                    return Err(WireError::Malformed);
                }
                Some(bits)
            } else {
                None
            },
            sound: if version >= 6 && self.flag()? {
                Some(self.text()?)
            } else {
                None
            },
        })
    }

    fn state_list(&mut self, shaped: bool) -> Result<Vec<BlockState>, WireError> {
        let states = self.list(self.states.min(4096), 10, |reader| reader.state(shaped))?;
        self.states -= states.len();
        Ok(states)
    }
    fn registry(&mut self) -> Result<SyncedRegistry, WireError> {
        let id = self.text()?;
        let entries = self.list(65_536, 8, |reader| {
            let id = reader.text()?;
            let len = reader.u32()? as usize;
            if len > 1 << 20 {
                return Err(WireError::Limit);
            }
            reader.charge(len)?;
            Ok(SyncedEntry {
                id,
                value: reader.take(len)?.to_vec(),
            })
        })?;
        let aliases = self.list(4096, 8, |reader| Ok((reader.text()?, reader.u32()?)))?;
        let tags = self.list(16_384, 8, |reader| {
            let id = reader.text()?;
            Ok((id, reader.list(65_536, 4, Reader::u32)?))
        })?;
        Ok(SyncedRegistry {
            id,
            entries,
            aliases,
            tags,
        })
    }
    fn item(&mut self) -> Result<Item, WireError> {
        let id = self.u32()?;
        let key = self.text()?;
        let stack_limit = self.u32()?;
        let placed_block = match self.byte()? {
            0 => None,
            1 => Some(self.u32()?),
            _ => return Err(WireError::Malformed),
        };
        Ok(Item {
            id,
            key,
            stack_limit,
            placed_block,
            texture: self.text()?,
        })
    }
}
pub fn decode_snapshot(payload: &[u8], limits: &Limits) -> Result<(Snapshot, [u8; 32]), WireError> {
    let limits = limits.effective();
    if payload.len() < 44 || payload.len() - 44 > limits.payload_bytes {
        return Err(WireError::Limit);
    }
    let mut header = Reader {
        bytes: payload,
        budget: limits.decoded_bytes,
        states: limits.states,
    };
    if header.take(8)? != MAGIC {
        return Err(WireError::Malformed);
    }
    let length = header.u32()? as usize;
    let expected = header.digest()?;
    if length != header.bytes.len() {
        return Err(WireError::Malformed);
    }
    let digest: [u8; 32] = Sha256::digest(header.bytes).into();
    if digest != expected {
        return Err(WireError::Digest);
    }
    let mut reader = Reader {
        bytes: header.bytes,
        budget: limits.decoded_bytes,
        states: limits.states,
    };
    let version = reader.u32()?;
    if !matches!(version, 1..=6) {
        return Err(WireError::Malformed);
    }
    let mut snapshot = Snapshot {
        minecraft_protocol: reader.u32()? as i32,
        base_fingerprint: reader.digest()?,
        registry_fingerprint: reader.digest()?,
        pack_fingerprint: reader.digest()?,
        blocks: reader.list(limits.blocks, 28, |reader| reader.block(version))?,
        items: reader.list(limits.items, 17, Reader::item)?,
        assets: reader.list(limits.assets, 40, |reader| {
            Ok(AssetReference {
                key: reader.text()?,
                path: reader.text()?,
                digest: reader.digest()?,
            })
        })?,
        registries: Vec::new(),
        components: Vec::new(),
        component_defaults: Vec::new(),
        attachments: Vec::new(),
    };
    if version >= 2 {
        snapshot.registries = reader.list(limits.registries, 12, Reader::registry)?;
        if version == 2 && snapshot.registries.is_empty() {
            // Version 2 exists only to carry registries.
            return Err(WireError::Malformed);
        }
    }
    if version >= 3 {
        (snapshot.components, snapshot.component_defaults) = reader.components()?;
        snapshot.attachments = reader.attachments()?;
        if version == 3 && snapshot.components.is_empty() && snapshot.attachments.is_empty() {
            return Err(WireError::Malformed);
        }
    }
    // Version 5 exists only to carry tool requirements, version 4 only shapes.
    if version == 5
        && !snapshot
            .blocks
            .iter()
            .any(|block| block.requires_tool || block.hardness.is_some())
    {
        return Err(WireError::Malformed);
    }
    // Version 6 exists only to carry block sound types.
    if version == 6 && !snapshot.blocks.iter().any(|block| block.sound.is_some()) {
        return Err(WireError::Malformed);
    }
    if version == 4
        && !snapshot
            .blocks
            .iter()
            .flat_map(|block| &block.states)
            .any(|state| state.shape.is_some())
    {
        return Err(WireError::Malformed);
    }
    if !reader.bytes.is_empty() {
        return Err(WireError::Malformed);
    }
    snapshot.validate(&limits)?;
    Ok((snapshot, digest))
}
pub mod attachments;
pub mod attributes;
pub mod calm_damage;
pub mod components;
pub mod innate_enchantments;
pub mod item_hooks;
pub mod item_modifiers;
pub mod mining;
pub mod negotiation;
pub mod particles;

/// Versioned custom-payload channels shared by the server and the client.
pub mod channels {
    pub const OFFER: &str = "pumpkin:mod_offer_v1";
    pub const SELECT: &str = "pumpkin:mod_select_v1";
    pub const SNAPSHOT: &str = "pumpkin:mod_snapshot_v1";
    pub const READY: &str = "pumpkin:mod_ready_v1";
}
pub mod readiness;
pub mod registry_sync;

pub mod machine;

pub mod configuration;
pub mod payload;
pub mod settings;
pub mod transaction;
