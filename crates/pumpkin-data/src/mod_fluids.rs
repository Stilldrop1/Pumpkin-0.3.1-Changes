//! Fluids declared by mods, next to the generated vanilla list.
//!
//! Each belongs to a mod block that has the states of water or lava. They get the numbers after
//! vanilla's in the order of their blocks, and worlds save names.
use crate::fluid::{Fluid, FluidFlow, FluidState};
use crate::item::Item;
use crate::mod_blocks;
use crate::sound::Sound;
use crate::tag::{self, Taggable};
use crate::{Block, BlockId, BlockStateId};

/// The number of the first one.
pub(crate) const FIRST: u16 = Fluid::LAVA.id + 1;

/// What the game asks about a mod fluid. Without an answer it is like its example.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rules {
    pub flow: Option<FluidFlow>,
    /// Whether two sources next to each other make a new one.
    pub infinite: Option<bool>,
    /// Whether it puts out burning things.
    pub extinguishes: Option<bool>,
    /// Whether those whose eyes are in it run out of air.
    pub drowns: Option<bool>,
    /// How strongly a current pushes. Water has 0.014.
    pub push: Option<f64>,
    /// The part of the speed that is left after each tick.
    pub friction: Option<f64>,
    /// How fast one gets forward in it.
    pub swim_speed: Option<f64>,
    /// The part of gravity that pulls down in it. Things rise if it is below 0.
    pub sink: Option<f64>,
    /// The part of the speed that is left to items after each tick.
    pub item_friction: Option<f64>,
    /// Whether mining under it is slow.
    pub slows_mining: Option<bool>,
    /// Whether it keeps farmland, coral and animals of the sea wet.
    pub hydrates: Option<bool>,
    pub fill_sound: Option<Sound>,
    pub empty_sound: Option<Sound>,
    pub vaporize_sound: Option<Sound>,
    /// Whether it turns to steam where water does.
    pub vaporizes: Option<bool>,
    /// Whether boats float on it.
    pub boats: Option<bool>,
    /// What it turns to when it touches others. The first that fits counts.
    pub meets: &'static [Meeting],
    /// The name of the cauldron block that holds it. Its `level` is how full it is.
    pub cauldron: Option<&'static str>,
    /// How likely dripstone below it gives a level to a cauldron in one random tick.
    pub drip_chance: Option<f32>,
    /// The number of the item that holds a source of it, or 0.
    pub bucket: u16,
}

/// Something that a fluid can not touch, at any side but below.
#[derive(Debug, PartialEq, Eq)]
pub struct Meeting {
    /// The name of a fluid or a block. A vanilla fluid also stands for those like it.
    pub with: String,
    /// What a source turns to.
    pub source: String,
    pub flowing: String,
}

impl Meeting {
    /// Whether this is about a block and the fluid in it.
    #[must_use]
    pub fn is_with(&self, block: &Block, fluid: &Fluid) -> bool {
        let is = |name: &str| self.with.strip_prefix("minecraft:").unwrap_or(&self.with) == name;
        is(block.name) || is(fluid.name) || is(fluid.example().name)
    }
}

pub(crate) struct Entry {
    fluid: Fluid,
    like: &'static Fluid,
    rules: Rules,
}

impl Entry {
    /// `first` is the source state of the block. Only water and lava can be examples.
    pub(crate) fn new(
        id: u16,
        name: &'static str,
        like: &Block,
        first: BlockStateId,
        rules: Rules,
    ) -> Option<Self> {
        let like = match like.id {
            BlockId::WATER => &Fluid::WATER,
            BlockId::LAVA => &Fluid::LAVA,
            _ => return None,
        };
        let source = like.liquid_block_source?.as_u16();
        let states = like.states.iter().map(|state| {
            let level = state.block_state_id.as_u16() - source;
            // SAFETY: the block has as many states as its example, and it is added with this.
            let id = unsafe { BlockStateId::new_unchecked(first.as_u16() + level) };
            FluidState {
                block_state_id: id,
                ..state.clone()
            }
        });
        let fluid = Fluid {
            id,
            name,
            // These stay for as long as the server runs, like the vanilla fluids.
            states: Box::leak(states.collect::<Box<_>>()),
            default_state_index: like.default_state_index,
            flow: rules.flow.unwrap_or(like.flow),
            fast_lava_flow: rules.flow.unwrap_or(like.fast_lava_flow),
            liquid_block_source: Some(first),
        };
        Some(Self { fluid, like, rules })
    }

    /// The state of the block of a source.
    fn source(&self) -> Option<BlockStateId> {
        self.fluid.liquid_block_source
    }
}

/// The number of the fluid with this name, before the fluids are there for all.
pub(crate) fn number(fluids: &[Entry], name: &str) -> Option<u16> {
    let place = fluids.iter().position(|entry| entry.fluid.name == name)?;
    Some(FIRST + u16::try_from(place).ok()?)
}

fn entry(fluid: &Fluid) -> Option<&'static Entry> {
    let index = fluid.id.checked_sub(FIRST)?;
    mod_blocks::fluids().get(usize::from(index))
}

/// The fluids of all mods.
pub fn all() -> impl Iterator<Item = &'static Fluid> {
    mod_blocks::fluids().iter().map(|entry| &entry.fluid)
}

/// Nothing if this is not a mod fluid.
#[must_use]
pub fn rules(fluid: &Fluid) -> Option<&'static Rules> {
    entry(fluid).map(|entry| &entry.rules)
}

pub(crate) fn by_id(id: u16) -> Option<&'static Fluid> {
    let index = usize::from(id.checked_sub(FIRST)?);
    mod_blocks::fluids().get(index).map(|entry| &entry.fluid)
}

pub(crate) fn by_name(name: &str) -> Option<&'static Fluid> {
    // Vanilla names are never looked for here.
    name.contains(':')
        .then(|| all().find(|fluid| fluid.name == name))?
}

#[cold]
pub(crate) fn by_state(id: BlockStateId) -> Option<&'static Fluid> {
    all().find(|fluid| {
        let first = fluid.liquid_block_source.map(BlockStateId::as_u16);
        first.is_some_and(|first| (first..first + 16).contains(&id.as_u16()))
    })
}

/// The fluid that is in a cauldron of a mod.
#[must_use]
pub fn in_cauldron(block: &Block) -> Option<&'static Fluid> {
    let mut all = mod_blocks::fluids().iter();
    let found = all.find(|entry| entry.rules.cauldron == Some(block.name));
    found.map(|entry| &entry.fluid)
}

/// The fluid in a bucket of a mod.
#[must_use]
pub fn in_bucket(item: &Item) -> Option<&'static Fluid> {
    if item.id < Item::COUNT {
        return None;
    }
    let mut all = mod_blocks::fluids().iter();
    let found = all.find(|entry| entry.rules.bucket == item.id);
    found.map(|entry| &entry.fluid)
}

/// The bucket for a source of a mod fluid.
#[must_use]
pub fn bucket_of(source: BlockStateId) -> Option<&'static Item> {
    let mut all = mod_blocks::fluids().iter();
    let found = all.find(|entry| entry.source() == Some(source))?;
    Item::from_id(found.rules.bucket).filter(|item| item.id != 0)
}

impl Fluid {
    /// The vanilla fluid that this one is like, which is itself for vanilla fluids.
    #[must_use]
    pub fn example(&self) -> &Self {
        entry(self).map_or(self, |entry| entry.like)
    }

    /// Whether boats float on it.
    #[must_use]
    pub fn carries_boats(&self) -> bool {
        let own = entry(self).and_then(|entry| entry.rules.boats);
        own.unwrap_or_else(|| self.has_tag(&tag::Fluid::MINECRAFT_WATER))
    }

    /// Whether it keeps farmland and coral wet.
    #[must_use]
    pub fn hydrates(&self) -> bool {
        let own = entry(self).and_then(|entry| entry.rules.hydrates);
        own.unwrap_or_else(|| self.has_tag(&tag::Fluid::MINECRAFT_WATER))
    }

    /// Whether those whose eyes are in it run out of air.
    #[must_use]
    pub fn drowns(&self) -> bool {
        let own = entry(self).and_then(|entry| entry.rules.drowns);
        own.unwrap_or_else(|| *self.example() == Self::WATER)
    }
}
