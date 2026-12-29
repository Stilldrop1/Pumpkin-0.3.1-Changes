//! The structures and structure sets of data packs and mods, and what these change about the
//! spawns in structures.
//!
//! The structures are set once, before a world is opened.
use crate::biome::Spawner;
use crate::entity::MobCategory;
use crate::structures::{SpawnOverride, Structure, StructureKeys, StructureSet};
use arc_swap::ArcSwap;
use std::collections::HashMap;
use std::sync::{Arc, LazyLock, OnceLock};

type Changed = HashMap<StructureKeys, &'static [SpawnOverride]>;

static CHANGED: LazyLock<ArcSwap<Changed>> = LazyLock::new(ArcSwap::default);

/// A structure of a pack, or one that takes the place of one of vanilla.
pub struct PackStructure {
    pub structure: Structure,
    /// The numbers of the biomes that it starts in.
    pub biomes: Vec<u16>,
}

/// Structures and sets by name. Names of vanilla have no namespace.
#[derive(Default)]
pub struct PackStructures {
    /// The new names. A structure has the number of its place here.
    pub names: Vec<String>,
    pub structures: HashMap<StructureKeys, PackStructure>,
    pub sets: Vec<(String, StructureSet)>,
}

struct Sets {
    names: Vec<&'static str>,
    sets: Vec<&'static StructureSet>,
}

struct Published {
    names: Vec<&'static str>,
    structures: HashMap<StructureKeys, PackStructure>,
    sets: Sets,
}

static PUBLISHED: OnceLock<Published> = OnceLock::new();
static VANILLA: LazyLock<Sets> = LazyLock::new(Sets::vanilla);

impl Sets {
    fn vanilla() -> Self {
        Self {
            names: StructureSet::NAMES.to_vec(),
            sets: StructureSet::ALL.iter().collect(),
        }
    }
}

fn keep(name: String) -> &'static str {
    Box::leak(name.into_boxed_str())
}

/// Sets the structures. This works once.
pub fn publish(new: PackStructures) -> bool {
    let mut sets = Sets::vanilla();
    for (name, set) in new.sets {
        let set = Box::leak(Box::new(set));
        if let Some(index) = sets.names.iter().position(|known| *known == name) {
            sets.sets[index] = set;
        } else {
            sets.names.push(keep(name));
            sets.sets.push(set);
        }
    }
    let published = Published {
        names: new.names.into_iter().map(keep).collect(),
        structures: new.structures,
        sets,
    };
    PUBLISHED.set(published).is_ok()
}

/// What packs say about this structure.
#[must_use]
pub fn get(key: &StructureKeys) -> Option<&'static PackStructure> {
    PUBLISHED.get()?.structures.get(key)
}

/// The names of the structures that vanilla does not have.
#[must_use]
pub fn names() -> &'static [&'static str] {
    PUBLISHED.get().map_or(&[], |own| own.names.as_slice())
}

/// The names of all structures, each `namespace:path`.
pub fn all_names() -> impl Iterator<Item = &'static str> {
    let all = StructureKeys::all_names().iter().chain(names());
    all.copied()
}

pub(crate) fn by_name(name: &str) -> Option<StructureKeys> {
    let index = names().iter().position(|known| *known == name)?;
    u16::try_from(index).ok().map(StructureKeys::Pack)
}

pub(crate) fn name(index: u16) -> &'static str {
    names().get(usize::from(index)).copied().unwrap_or_default()
}

fn all() -> &'static Sets {
    PUBLISHED.get().map_or_else(|| &*VANILLA, |own| &own.sets)
}

/// All structure sets. Those of vanilla come first and have the same places as in
/// [`StructureSet::ALL`].
#[must_use]
pub fn sets() -> &'static [&'static StructureSet] {
    &all().sets
}

/// The names of [`sets`], in the same order.
#[must_use]
pub fn set_names() -> &'static [&'static str] {
    &all().names
}

/// A set by its name, which has no namespace if it is one of vanilla.
#[must_use]
pub fn set(name: &str) -> Option<&'static StructureSet> {
    let index = set_names().iter().position(|known| *known == name)?;
    sets().get(index).copied()
}

/// Sets the spawns of the structures that are changed. The others have those of their file.
pub fn replace(changed: Changed) {
    CHANGED.store(Arc::new(changed));
}

/// The spawns that a structure has in place of those of the biome.
#[must_use]
pub fn spawn_overrides(key: &StructureKeys) -> &'static [SpawnOverride] {
    let changed = CHANGED.load().get(key).copied();
    changed.unwrap_or_else(|| Structure::get(key).spawn_overrides)
}

/// The spawns of one kind of mob, wherever in the structure they are.
#[must_use]
pub fn spawners(key: &StructureKeys, category: &MobCategory) -> Option<&'static [Spawner]> {
    let mut overrides = spawn_overrides(key).iter();
    let found = overrides.find(|own| own.category == category);
    found.map(|own| own.spawns)
}
