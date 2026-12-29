//! Blocks declared by mods, next to the generated vanilla list.
//!
//! They get the numbers after vanilla's, once, before a world is opened. Worlds save names, so
//! the numbers may be different after a restart.
use crate::block_properties::{
    BLOCK_ENTITY_TYPES, BlockProperties, COLLISION_SHAPES, Property, SOUND_TYPES,
};
use crate::block_state::PistonBehavior;
use crate::block_state::SoundType;
use crate::block_state::{
    CAN_OCCLUDE, DOWN_CENTER_SOLID, HAS_ANALOG_OUTPUT_SIGNAL, HAS_RANDOM_TICKS, IS_FULL_CUBE,
    IS_LIQUID, IS_SOLID_BLOCK, IS_SOLID_RENDER, IS_WATERLOGGED, UP_CENTER_SOLID,
    USE_SHAPE_FOR_LIGHT_OCCLUSION,
};
use crate::blocks::{Flammable, PropertySlot};
use crate::fluid::Fluid;
use crate::mod_fluids;
use crate::mod_stores::Stores;
use crate::tag::Taggable;
use crate::{Block, BlockDirection, BlockId, BlockState, BlockStateId};
use pumpkin_util::math::boundingbox::BoundingBox;
use std::collections::HashSet;
use std::sync::OnceLock;

/// The type of the block entity of blocks with stores. Clients do not know it.
pub const STORES_BLOCK_ENTITY: u16 = BLOCK_ENTITY_TYPES.len() as u16;

/// More than any vanilla block has.
const MAX_STATES: usize = 4096;

pub struct Declaration {
    /// `mod:path`.
    pub name: String,
    /// The vanilla block that decides everything which is not said here.
    pub like: &'static Block,
    /// It also has the properties and states of that block, and does what that block does. There
    /// are no other properties then.
    pub inherits: bool,
    /// The values of each property. The first one is the default.
    pub properties: Vec<Vec<Property>>,
    pub hardness: Option<f32>,
    pub blast_resistance: Option<f32>,
    pub slipperiness: Option<f32>,
    pub flammable: Option<Flammable>,
    pub piston_behavior: Option<PistonBehavior>,
    pub rules: Rules,
    /// What it holds. Those that inherit can not have any.
    pub stores: Stores,
    /// It is the liquid block of a fluid. It has to inherit from water or lava.
    pub fluid: Option<mod_fluids::Rules>,
    pub random_ticks: bool,
    /// The number of the item that places it, or 0.
    pub item_id: u16,
    /// Its mod is gone. It only keeps its place in the world, and clients see the example.
    pub retired: bool,
    pub states: Vec<StateChange>,
}

/// What the game asks about a mod block.
#[derive(Clone, Copy, Debug, Default)]
pub struct Rules {
    /// It breaks without a solid block below.
    pub needs_support: bool,
    /// Which code of the mod runs for it. The game gives the bits their meaning.
    pub hooks: u32,
    /// How many bookshelves it counts as for an enchanting table.
    pub enchanting_power: Option<f32>,
    /// Fire, redstone, dispensers and players light it like TNT. It has to inherit from it.
    pub blast: Option<Blast>,
    /// What mobs think of it when they plan a way. The game gives the numbers their meaning.
    pub path_type: Option<u8>,
    /// What they think of the places next to it.
    pub adjacent_path_type: Option<u8>,
    /// One climbs it, falls softly and sinks when sneaking, like in scaffolding.
    pub scaffolding: bool,
    /// Pistons move it although it holds something, and that moves along.
    pub moves_with_stores: bool,
    /// Pistons move its neighbours along, like those of slime.
    pub sticky: Option<Sticky>,
    /// The feature flag that the world has to have for this. Without one it is always there.
    pub flag: Option<&'static str>,
}

/// What a block sticks to when a piston moves it. The names are of blocks or of tags with `#`.
#[derive(Clone, Copy, Debug)]
pub struct Sticky {
    /// Without any it sticks to all.
    pub only: &'static [String],
    pub never: &'static [String],
}

impl Sticky {
    #[must_use]
    pub fn takes(&self, other: &Block) -> bool {
        let fits = |name: &String| {
            name.strip_prefix('#').map_or_else(
                || name.strip_prefix("minecraft:").unwrap_or(name) == other.name,
                |tag| other.is_tagged_with(tag).unwrap_or(false),
            )
        };
        (self.only.is_empty() || self.only.iter().any(fits)) && !self.never.iter().any(fits)
    }
}

/// How a block explodes that is like TNT.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Blast {
    pub power: f32,
    /// The ticks until then.
    pub fuse: u16,
}

/// What a state gives to redstone.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Signal {
    pub power: u8,
    /// What a comparator reads.
    pub comparator: Option<u8>,
}

/// How the states with all of these values look.
pub struct StateChange {
    pub when: Vec<Property>,
    pub light: Option<u8>,
    pub power: Option<u8>,
    pub comparator: Option<u8>,
    pub shape: Option<Vec<BoundingBox>>,
    /// The name of the fluid that is in it, such as `minecraft:lava`.
    pub fluid: Option<String>,
    pub sounds: Option<SoundType>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// The blocks are already there.
    TooLate,
    TooMany,
    BadName(String),
    NameTwice(String),
    BadProperties(String),
    /// A state holds a fluid that is not known.
    NoFluid(String),
    /// Fluids are no good example for a block, and air only for one without properties and stores.
    /// One with stores can not inherit.
    BadExample(String),
}

struct Table {
    blocks: Vec<Block>,
    states: Vec<&'static BlockState>,
    /// The block of each state.
    owners: Vec<BlockId>,
    /// What each block is like, for clients that can not have mods.
    examples: Vec<&'static Block>,
    retired: Vec<bool>,
    inherits: Vec<bool>,
    rules: Vec<Rules>,
    stores: Vec<Stores>,
    fluids: Vec<mod_fluids::Entry>,
    /// Of each state.
    signals: Vec<Signal>,
    /// The number of the fluid in each state, or 0.
    contents: Vec<u16>,
    shapes: Vec<BoundingBox>,
    /// The numbers go on after those of vanilla.
    sounds: Vec<SoundType>,
}

static TABLE: OnceLock<Table> = OnceLock::new();

const fn index(id: u16, vanilla: u16) -> usize {
    id.wrapping_sub(vanilla) as usize
}

/// Adds the blocks. This works once.
pub fn publish(blocks: Vec<Declaration>) -> Result<(), Refusal> {
    if TABLE.get().is_some() {
        return Err(Refusal::TooLate);
    }
    let table = build(blocks)?;
    TABLE.set(table).map_err(|_| Refusal::TooLate)
}

fn build(declarations: Vec<Declaration>) -> Result<Table, Refusal> {
    let mut table = Table {
        blocks: Vec::new(),
        states: Vec::new(),
        owners: Vec::new(),
        examples: Vec::new(),
        retired: Vec::new(),
        inherits: Vec::new(),
        rules: Vec::new(),
        stores: Vec::new(),
        fluids: Vec::new(),
        signals: Vec::new(),
        contents: Vec::new(),
        shapes: Vec::new(),
        sounds: Vec::new(),
    };
    let mut holders = Vec::new();
    let mut names = HashSet::new();
    for declared in declarations {
        let name = declared.name.clone();
        let split = name.split_once(':');
        if !split.is_some_and(|(owner, path)| owner != "minecraft" && !path.is_empty()) {
            return Err(Refusal::BadName(name));
        }
        if !names.insert(name.clone()) {
            return Err(Refusal::NameTwice(name));
        }
        let holds = !declared.stores.list().is_empty();
        if (holds && declared.inherits)
            || (declared.like.is_air() && (holds || !declared.properties.is_empty()))
            || declared.like.default_state.is_liquid() != declared.fluid.is_some()
            || (declared.fluid.is_some() && !declared.inherits)
        {
            return Err(Refusal::BadExample(name));
        }
        for change in &declared.states {
            if let Some(fluid) = &change.fluid {
                holders.push((table.blocks.len(), change.when.clone(), fluid.clone()));
            }
        }
        table.add(declared)?;
    }
    table.fill(holders)?;
    Ok(table)
}

impl Table {
    /// Works out what the states hold. The fluid of a mod can come after the block that holds it.
    fn fill(&mut self, holders: Vec<(usize, Vec<Property>, String)>) -> Result<(), Refusal> {
        self.contents = vec![0; self.states.len()];
        for (block, when, name) in holders {
            let number = match name.strip_prefix("minecraft:").unwrap_or(&name) {
                "water" => Some(Fluid::WATER.id),
                "lava" => Some(Fluid::LAVA.id),
                _ => mod_fluids::number(&self.fluids, &name),
            };
            let number = number.ok_or(Refusal::NoFluid(name))?;
            let block = &self.blocks[block];
            for state in block.states {
                let values: Vec<_> = block.property_values(state.id).collect();
                if when.iter().all(|value| values.contains(value)) {
                    self.contents[index(state.id.as_u16(), BlockStateId::COUNT)] = number;
                }
            }
        }
        Ok(())
    }

    fn add(&mut self, declared: Declaration) -> Result<(), Refusal> {
        let slots = slots(&declared)?;
        let count = slots
            .iter()
            .map(|slot| slot.values.len())
            .product::<usize>();
        let first = BlockStateId::COUNT as usize + self.states.len();
        let block = BlockId::COUNT as usize + self.blocks.len();
        // The last number is `u16::MAX`, which says that there is none.
        if first + count >= usize::from(u16::MAX) || block >= usize::from(u16::MAX) {
            return Err(Refusal::TooMany);
        }
        // SAFETY: the block is added below, and the table is not read before that.
        let id = unsafe { BlockId::new_unchecked(block as u16) };
        let mut shapes = Vec::new();
        let mut sounds = Vec::new();
        for change in &declared.states {
            sounds.push(match &change.sounds {
                Some(set) => Some(self.add_sounds(set).ok_or(Refusal::TooMany)?),
                None => None,
            });
            shapes.push(match &change.shape {
                Some(boxes) => Some(self.add_shape(boxes).ok_or(Refusal::TooMany)?),
                None => None,
            });
        }
        let mut signals = Vec::with_capacity(count);
        let states = (0..count).map(|offset| {
            let values: Vec<_> = slots
                .iter()
                .map(|slot| slot.value_at(offset as u16))
                .collect();
            let mut state = if declared.inherits {
                inherited_state(&declared, offset)
            } else {
                plain_state(&declared, &values)
            };
            let mut signal = Signal::default();
            // SAFETY: the state is added below, and the table is not read before that.
            state.id = unsafe { BlockStateId::new_unchecked((first + offset) as u16) };
            for ((change, shape), sounds) in declared.states.iter().zip(&shapes).zip(&sounds) {
                if change.when.iter().all(|value| values.contains(value)) {
                    state.sound_type = sounds.unwrap_or(state.sound_type);
                    if let Some(light) = change.light {
                        state.luminance = light.min(15);
                    }
                    if change.fluid.is_some() {
                        state.state_flags |= IS_LIQUID;
                    }
                    signal.power = change.power.unwrap_or(signal.power).min(15);
                    signal.comparator = change
                        .comparator
                        .map(|now| now.min(15))
                        .or(signal.comparator);
                    if let (Some(shape), Some(boxes)) = (*shape, &change.shape) {
                        set_shape(&mut state, shape, boxes);
                    }
                }
            }
            if signal.comparator.is_some() || !declared.stores.list().is_empty() {
                state.state_flags |= HAS_ANALOG_OUTPUT_SIGNAL;
            }
            signals.push(signal);
            state
        });
        // These stay for as long as the server runs, like the vanilla blocks.
        let states: &'static [BlockState] = Box::leak(states.collect::<Box<_>>());
        self.states.extend(states);
        self.signals.extend(signals);
        self.owners.resize(self.states.len(), id);
        let (owner, path) = declared.name.split_once(':').unwrap_or_default();
        let loot_table: &str = Box::leak(format!("{owner}:blocks/{path}").into_boxed_str());
        let like = declared.like;
        let (default, block_entity_type) = if declared.inherits {
            let first = like.states[0].id.as_u16();
            let default = like.default_state.id.as_u16() - first;
            (usize::from(default), like.block_entity_type)
        } else if declared.stores.list().is_empty() {
            (0, u16::MAX)
        } else {
            (0, STORES_BLOCK_ENTITY)
        };
        let name: &'static str = Box::leak(declared.name.into_boxed_str());
        if let Some(rules) = declared.fluid {
            let number = mod_fluids::FIRST as usize + self.fluids.len();
            let number = u16::try_from(number).map_err(|_| Refusal::TooMany)?;
            let fluid = mod_fluids::Entry::new(number, name, like, states[0].id, rules);
            let fluid = fluid.ok_or_else(|| Refusal::BadExample(name.to_owned()))?;
            self.fluids.push(fluid);
        }
        self.blocks.push(Block {
            id,
            name,
            hardness: declared.hardness.unwrap_or(like.hardness),
            blast_resistance: declared.blast_resistance.unwrap_or(like.blast_resistance),
            slipperiness: declared.slipperiness.unwrap_or(like.slipperiness),
            item_id: declared.item_id,
            default_state: &states[default],
            states,
            loot_table: (!declared.retired).then_some(loot_table),
            block_entity_type,
            flammable: declared.flammable.or_else(|| like.flammable.clone()),
            piston_behavior: declared.piston_behavior.unwrap_or(like.piston_behavior),
            property_slots: Box::leak(slots.into_boxed_slice()),
            ..like.clone()
        });
        self.examples.push(like);
        self.retired.push(declared.retired);
        self.inherits.push(declared.inherits);
        self.rules.push(declared.rules);
        self.stores.push(declared.stores);
        Ok(())
    }

    fn add_sounds(&mut self, set: &SoundType) -> Option<u8> {
        let known = self.sounds.iter().position(|known| known == set);
        let place = known.unwrap_or(self.sounds.len());
        // The last number says that there are none.
        let number = u8::try_from(SOUND_TYPES.len() + place).ok();
        let number = number.filter(|number| *number != u8::MAX)?;
        if known.is_none() {
            self.sounds.push(set.clone());
        }
        Some(number)
    }

    fn add_shape(&mut self, boxes: &[BoundingBox]) -> Option<&'static [u16]> {
        let first = COLLISION_SHAPES.len() + self.shapes.len();
        self.shapes.extend_from_slice(boxes);
        let numbers = (first..first + boxes.len()).map(|number| u16::try_from(number).ok());
        Some(Box::leak(numbers.collect::<Option<Box<_>>>()?))
    }
}

fn slots(declared: &Declaration) -> Result<Vec<PropertySlot>, Refusal> {
    let bad = || Refusal::BadProperties(declared.name.clone());
    if declared.inherits {
        let slots = declared.like.property_slots.to_vec();
        return declared
            .properties
            .is_empty()
            .then_some(slots)
            .ok_or_else(bad);
    }
    let mut slots: Vec<PropertySlot> = Vec::new();
    let mut count = 1;
    // The last property changes with every state, like vanilla's.
    for values in declared.properties.iter().rev() {
        let key = values.first().ok_or_else(bad)?.key();
        let different: HashSet<_> = values.iter().map(|value| value.value_str()).collect();
        let good = values.iter().all(|value| value.key() == key)
            && different.len() == values.len()
            && slots.iter().all(|slot| slot.key != key);
        if !good {
            return Err(bad());
        }
        slots.push(PropertySlot {
            key,
            stride: count as u16,
            values: Box::leak(values.clone().into_boxed_slice()),
        });
        count *= values.len();
        if count > MAX_STATES {
            return Err(bad());
        }
    }
    slots.reverse();
    Ok(slots)
}

impl PropertySlot {
    const fn value_at(&self, offset: u16) -> Property {
        self.values[(offset / self.stride % self.count()) as usize]
    }
}

fn inherited_state(declared: &Declaration, offset: usize) -> BlockState {
    let like = &declared.like.states[offset];
    let ticks = if declared.random_ticks {
        HAS_RANDOM_TICKS
    } else {
        0
    };
    BlockState {
        state_flags: like.state_flags | ticks,
        ..*like
    }
}

fn plain_state(declared: &Declaration, values: &[Property]) -> BlockState {
    let like = declared.like.default_state;
    let mut flags = like.state_flags & !(IS_LIQUID | IS_WATERLOGGED | HAS_RANDOM_TICKS);
    if values.contains(&Property::Waterlogged(true)) {
        flags |= IS_LIQUID | IS_WATERLOGGED;
    }
    if declared.random_ticks {
        flags |= HAS_RANDOM_TICKS;
    }
    BlockState {
        state_flags: flags,
        ..*like
    }
}

fn set_shape(state: &mut BlockState, shape: &'static [u16], boxes: &[BoundingBox]) {
    state.collision_shapes = shape;
    state.outline_shapes = shape;
    let full = [
        BlockDirection::Down,
        BlockDirection::Up,
        BlockDirection::North,
        BlockDirection::South,
        BlockDirection::West,
        BlockDirection::East,
    ]
    .map(|face| BlockState::collision_shape_is_face_full(boxes.iter().copied(), face));
    state.side_flags = 0;
    for (bit, full) in full.iter().enumerate() {
        state.side_flags |= u8::from(*full) << bit;
    }
    let holds = |face: fn(&BoundingBox) -> bool| {
        boxes.iter().any(|part| {
            let middle = part.min.x <= 0.4375
                && part.max.x >= 0.5625
                && part.min.z <= 0.4375
                && part.max.z >= 0.5625;
            middle && face(part)
        })
    };
    if holds(|part| part.min.y <= 0.0) {
        state.side_flags |= DOWN_CENTER_SOLID;
    }
    if holds(|part| part.max.y >= 1.0) {
        state.side_flags |= UP_CENTER_SOLID;
    }
    let whole = |part: &BoundingBox| {
        let (min, max) = (&part.min, &part.max);
        min.x <= 0.0 && min.y <= 0.0 && min.z <= 0.0 && max.x >= 1.0 && max.y >= 1.0 && max.z >= 1.0
    };
    if boxes.iter().any(whole) {
        state.state_flags |= IS_FULL_CUBE;
    } else {
        state.state_flags &= !(IS_FULL_CUBE | IS_SOLID_BLOCK | IS_SOLID_RENDER);
        if state.state_flags & CAN_OCCLUDE != 0 {
            state.state_flags |= USE_SHAPE_FOR_LIGHT_OCCLUSION;
        }
        state.opacity = 0;
    }
}

#[cold]
pub(crate) fn block(id: BlockId) -> &'static Block {
    TABLE
        .get()
        .and_then(|table| table.blocks.get(index(id.as_u16(), BlockId::COUNT)))
        .unwrap_or(&Block::AIR)
}

#[cold]
pub(crate) fn state(id: BlockStateId) -> &'static BlockState {
    let found = TABLE.get().and_then(|table| {
        let state = table.states.get(index(id.as_u16(), BlockStateId::COUNT));
        state.copied()
    });
    found.unwrap_or(Block::AIR.default_state)
}

#[cold]
pub(crate) fn owner(id: BlockStateId) -> BlockId {
    let found = TABLE.get().and_then(|table| {
        let owner = table.owners.get(index(id.as_u16(), BlockStateId::COUNT));
        owner.copied()
    });
    found.unwrap_or(BlockId::AIR)
}

/// The sounds of a mod. The number is not one of vanilla.
pub(crate) fn sounds(number: u8) -> Option<&'static SoundType> {
    let index = usize::from(number).checked_sub(SOUND_TYPES.len())?;
    TABLE.get()?.sounds.get(index)
}

#[cold]
pub(crate) fn shape(id: u16) -> BoundingBox {
    let index = usize::from(id) - COLLISION_SHAPES.len();
    TABLE
        .get()
        .map_or(COLLISION_SHAPES[0], |table| table.shapes[index])
}

/// The vanilla block that a mod block is like.
#[must_use]
pub fn example(id: BlockId) -> Option<&'static Block> {
    let table = TABLE.get()?;
    let example = table.examples.get(index(id.as_u16(), BlockId::COUNT));
    example.copied()
}

/// The vanilla block that a block behaves like. Vanilla blocks behave like themselves.
#[cold]
pub(crate) fn kind(id: BlockId) -> BlockId {
    let index = index(id.as_u16(), BlockId::COUNT);
    match TABLE.get() {
        Some(table) if table.inherits.get(index) == Some(&true) => table.examples[index].id,
        _ => id,
    }
}

/// What a mod block holds.
#[must_use]
pub fn stores(id: BlockId) -> Option<&'static Stores> {
    let place = index(id.as_u16(), BlockId::COUNT);
    TABLE
        .get()?
        .stores
        .get(place)
        .filter(|stores| !stores.list().is_empty())
}

/// Nothing if this is not a mod block.
#[must_use]
pub fn rules(id: BlockId) -> Option<Rules> {
    let table = TABLE.get()?;
    let rules = table.rules.get(index(id.as_u16(), BlockId::COUNT));
    rules.copied()
}

#[must_use]
pub fn signal(id: BlockStateId) -> Signal {
    let found = TABLE.get().and_then(|table| {
        let signal = table.signals.get(index(id.as_u16(), BlockStateId::COUNT));
        signal.copied()
    });
    found.unwrap_or_default()
}

/// The fluid that a mod put into this state of its block. Those with the property `waterlogged` are
/// not meant.
#[must_use]
pub fn content(id: BlockStateId) -> Option<&'static Fluid> {
    let number = *TABLE
        .get()?
        .contents
        .get(index(id.as_u16(), BlockStateId::COUNT))?;
    Fluid::from_id(number).filter(|_| number != 0)
}

/// The state of the same block with this fluid in it, or emptied. What else it looks like stays as
/// far as possible. A fluid only goes into an empty state.
#[must_use]
pub fn with_content(id: BlockStateId, fluid: Option<&Fluid>) -> Option<BlockStateId> {
    let table = TABLE.get()?;
    let held = |id: BlockStateId| {
        let number = table.contents.get(index(id.as_u16(), BlockStateId::COUNT));
        number.copied()
    };
    let wanted = fluid.map_or(0, |fluid| fluid.id);
    if (held(id)? == 0) == (wanted == 0) {
        return None;
    }
    let block = id.to_block();
    let now: Vec<_> = block.property_values(id).collect();
    let changed = |other: &BlockStateId| {
        let values = block.property_values(*other).zip(&now);
        values.filter(|(new, old)| new != *old).count()
    };
    let states = block.states.iter().map(|state| state.id);
    states
        .filter(|state| held(*state) == Some(wanted))
        .min_by_key(changed)
}

/// The state that clients are told about.
#[cold]
pub(crate) fn sent_state(id: BlockStateId) -> BlockStateId {
    let index = index(id.to_block_id().as_u16(), BlockId::COUNT);
    match TABLE.get() {
        Some(table) if table.retired.get(index) == Some(&true) => {
            table.examples[index].default_state.id
        }
        _ => id,
    }
}

pub(crate) fn fluids() -> &'static [mod_fluids::Entry] {
    TABLE.get().map_or(&[], |table| &table.fluids)
}

/// The blocks of all mods.
#[must_use]
pub fn all() -> &'static [Block] {
    TABLE.get().map_or(&[], |table| &table.blocks)
}

pub(crate) fn state_count() -> u16 {
    TABLE.get().map_or(0, |table| table.states.len() as u16)
}

/// The names of those whose mod is still there and whose flag is on.
pub fn names() -> impl Iterator<Item = &'static str> {
    let table = TABLE.get().into_iter();
    let all = table.flat_map(|table| table.blocks.iter().zip(&table.retired));
    all.filter_map(|(entry, retired)| (!retired && entry.is_enabled()).then_some(entry.name))
}

pub(crate) fn by_name(name: &str) -> Option<&'static Block> {
    // Vanilla names are never looked for here.
    name.contains(':')
        .then(|| all().iter().find(|block| block.name == name))?
}

pub(crate) fn by_item(id: u16) -> Option<&'static Block> {
    all().iter().find(|block| block.item_id == id && id != 0)
}

impl Block {
    /// Whether one moves in it like in scaffolding.
    #[must_use]
    pub fn moves_like_scaffolding(&self) -> bool {
        self.id == BlockId::SCAFFOLDING || rules(self.id).is_some_and(|rules| rules.scaffolding)
    }
}

/// The properties of a state of a mod block.
pub(crate) struct Values(pub Vec<Property>);

impl Values {
    pub(crate) fn of(block: &Block, id: BlockStateId) -> Option<Box<dyn BlockProperties>> {
        (!block.property_slots.is_empty())
            .then(|| Box::new(Self(block.property_values(id).collect())) as _)
    }
}

impl BlockProperties for Values {
    fn to_index(&self) -> u16 {
        0
    }

    fn from_index(_: u16) -> Self {
        Self(Vec::new())
    }

    fn handles_block_id(id: BlockId) -> bool {
        id.as_u16() >= BlockId::COUNT
    }

    fn to_state_id(&self, block: &Block) -> BlockStateId {
        block.apply_properties(block.default_state.id, &self.0)
    }

    fn from_state_id(id: BlockStateId, block: &Block) -> Self {
        Self(block.property_values(id).collect())
    }

    fn default(block: &Block) -> Self {
        Self(block.property_values(block.default_state.id).collect())
    }

    fn to_props(&self) -> Vec<Property> {
        self.0.clone()
    }

    fn from_props(props: &[Property], _: &Block) -> Self {
        Self(props.to_vec())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::block_properties::{OakDoorLikeProperties, has_random_ticks};

    fn lamp(name: &str) -> Declaration {
        let half = BoundingBox::new_array([0.0, 0.0, 0.0], [1.0, 0.5, 1.0]);
        Declaration {
            name: name.into(),
            like: &Block::STONE,
            properties: vec![
                vec![Property::Lit(false), Property::Lit(true)],
                vec![Property::Waterlogged(false), Property::Waterlogged(true)],
            ],
            hardness: Some(0.3),
            blast_resistance: None,
            slipperiness: None,
            inherits: false,
            flammable: None,
            piston_behavior: Some(PistonBehavior::Destroy),
            rules: Rules::default(),
            stores: Stores::default(),
            fluid: None,
            random_ticks: true,
            item_id: 0,
            retired: name == "lamps:gone",
            states: vec![
                StateChange {
                    when: Vec::new(),
                    light: None,
                    power: None,
                    comparator: Some(3),
                    shape: Some(vec![half]),
                    fluid: None,
                    sounds: None,
                },
                StateChange {
                    when: vec![Property::Lit(true)],
                    light: Some(12),
                    power: Some(20),
                    comparator: None,
                    shape: None,
                    fluid: None,
                    sounds: Some(SoundType {
                        volume: 0.5,
                        ..SoundType::EMPTY
                    }),
                },
            ],
        }
    }

    #[test]
    fn a_mod_block_is_found_like_a_vanilla_one() {
        let refusal = |changed: &dyn Fn(&mut Declaration)| {
            let mut declared = lamp("lamps:lamp");
            changed(&mut declared);
            build(vec![lamp("lamps:lamp"), declared]).err().unwrap()
        };
        let name = || "lamps:lamp".to_owned();
        assert_eq!(refusal(&|_| {}), Refusal::NameTwice(name()));
        assert_eq!(
            refusal(&|lamp| lamp.name = "minecraft:lamp".into()),
            Refusal::BadName("minecraft:lamp".into())
        );
        let other = || "lamps:other".to_owned();
        let bad = refusal(&|lamp| {
            lamp.name = other();
            lamp.properties[1] = vec![Property::Lit(true)];
        });
        assert_eq!(bad, Refusal::BadProperties(other()));
        let bad = refusal(&|lamp| {
            lamp.name = other();
            lamp.like = &Block::WATER;
        });
        assert_eq!(bad, Refusal::BadExample(other()));
        let bad = refusal(&|lamp| {
            lamp.name = other();
            lamp.like = &Block::AIR;
        });
        assert_eq!(bad, Refusal::BadExample(other()));

        let free = BlockStateId::COUNT;
        assert!(BlockStateId::from_number(free).is_none());
        let mut door = lamp("lamps:door");
        door.like = &Block::OAK_DOOR;
        door.inherits = true;
        door.random_ticks = false;
        door.states.clear();
        assert_eq!(
            refusal(&|lamp| lamp.inherits = true),
            Refusal::NameTwice(name())
        );
        door.properties.clear();
        publish(vec![
            lamp("lamps:lamp"),
            lamp("lamps:other"),
            lamp("lamps:gone"),
            door,
        ])
        .unwrap();
        assert_eq!(publish(Vec::new()), Err(Refusal::TooLate));

        let block = Block::from_name("lamps:other").unwrap();
        assert!(Block::from_name("lamps:none").is_none());
        assert_eq!(block.id.as_u16(), BlockId::COUNT + 1);
        assert_eq!(block.states.len(), 4);
        assert_eq!(
            (block.hardness, block.blast_resistance),
            (0.3, Block::STONE.blast_resistance)
        );
        let first = block.default_state;
        assert_eq!(first.id.as_u16(), free + 4);
        assert!(
            BlockStateId::from_number(free + 75).is_some()
                && BlockStateId::from_number(free + 76).is_none()
        );
        assert_eq!(Block::from_state_id(first.id).id, block.id);
        assert_eq!(BlockState::from_id(first.id).id, first.id);

        let gone = Block::from_name("lamps:gone").unwrap().default_state.id;
        assert_eq!(gone.network_id(), Block::STONE.default_state.id.as_u16());
        assert_eq!(first.id.network_id(), first.id.as_u16());

        let lit = block.with_property(first.id, Property::Lit(true)).unwrap();
        assert_eq!((first.luminance, lit.to_state().luminance), (0, 12));
        assert_eq!(
            block.get_property(lit, crate::PropertyKey::Lit),
            Some(Property::Lit(true))
        );
        let wet = block.set_waterlogged(lit, true).unwrap();
        assert!(wet.is_waterlogged() && !lit.is_waterlogged());
        assert_eq!(
            crate::fluid::Fluid::of_block_state(wet).id,
            crate::fluid::Fluid::WATER.id
        );
        let values = block.properties(wet).unwrap().to_props();
        assert_eq!(block.from_properties(&values).to_state_id(block), wet);

        assert!(
            first.is_side_solid(BlockDirection::Down) && !first.is_side_solid(BlockDirection::Up)
        );
        assert!(!first.is_full_cube() && first.opacity == 0);
        let shapes: Vec<_> = first.get_block_collision_shapes().collect();
        assert_eq!((shapes.len(), shapes[0].max.y), (1, 0.5));
        assert!(has_random_ticks(lit) && !has_random_ticks(Block::STONE.default_state.id));
        assert_eq!(
            BlockState::to_be_network_id(lit),
            BlockState::to_be_network_id(Block::STONE.default_state.id)
        );

        let unlit = Signal {
            power: 0,
            comparator: Some(3),
        };
        assert_eq!(signal(first.id), unlit);
        assert_eq!(signal(lit), Signal { power: 15, ..unlit });
        assert!(first.has_analog_output_signal());
        assert_eq!(block.piston_behavior, PistonBehavior::Destroy);
        assert_eq!(block.id.kind(), block.id);

        let door = Block::from_name("lamps:door").unwrap();
        assert_eq!(door.id.kind(), BlockId::OAK_DOOR);
        let offset = |block: &Block| {
            let first = block.states[0].id.as_u16();
            block.default_state.id.as_u16() - first
        };
        assert_eq!(offset(door), offset(&Block::OAK_DOOR));
        let mut open = OakDoorLikeProperties::default(door);
        open.open = true;
        let id = open.to_state_id(door);
        assert_eq!(Block::from_state_id(id), door);
        assert!(OakDoorLikeProperties::from_state_id(id).open);
    }
}
