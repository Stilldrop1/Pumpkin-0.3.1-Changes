//! Biomes from data packs and mods, and vanilla ones that a pack changes.
//!
//! Chunks keep biomes by number, so they are set once, before a world is opened.
use crate::biome::{Biome, SpawnCosts};
use std::sync::OnceLock;

/// Where a biome generates in place of others.
#[derive(Clone, Debug)]
pub struct Placement {
    pub biome: &'static Biome,
    /// The numbers of the biomes it replaces.
    pub over: Vec<u8>,
    /// The part of them that it takes, from 0 to 1.
    pub chance: f32,
}

struct Table {
    by_id: [Option<&'static Biome>; 256],
    placements: Vec<Placement>,
}

static TABLE: OnceLock<Table> = OnceLock::new();

/// Sets the biomes, each with the numbers it generates over and how often. This works once.
pub fn publish(biomes: Vec<(Biome, Vec<u8>, f32)>) -> bool {
    let mut table = Table {
        by_id: [None; 256],
        placements: Vec::new(),
    };
    for (biome, over, chance) in biomes {
        let biome: &'static Biome = Box::leak(Box::new(biome));
        table.by_id[usize::from(biome.id)] = Some(biome);
        if !over.is_empty() && chance > 0.0 {
            table.placements.push(Placement {
                biome,
                over,
                chance,
            });
        }
    }
    TABLE.set(table).is_ok()
}

/// The biomes whose spawns also have those of mods already, by number.
static WHOLE_SPAWNS: OnceLock<Vec<u8>> = OnceLock::new();

/// Says which of the biomes also have the spawns of mods already. This works once.
pub fn publish_whole_spawns(biomes: Vec<u8>) -> bool {
    WHOLE_SPAWNS.set(biomes).is_ok()
}

pub(crate) fn has_whole_spawns(id: u8) -> bool {
    let biomes = WHOLE_SPAWNS.get();
    biomes.is_some_and(|biomes| biomes.contains(&id))
}

pub(crate) fn by_id(id: u8) -> Option<&'static Biome> {
    TABLE.get()?.by_id[usize::from(id)]
}

pub(crate) fn by_name(name: &str) -> Option<&'static Biome> {
    let mut all = TABLE.get()?.by_id.iter().flatten();
    all.find(|biome| biome.registry_id == name).copied()
}

/// The biomes that generate in place of others.
#[must_use]
pub fn placements() -> &'static [Placement] {
    TABLE.get().map_or(&[], |table| &table.placements)
}

/// The biomes that vanilla does not have.
pub fn added() -> impl Iterator<Item = &'static Biome> {
    let all = TABLE.get().into_iter().flat_map(|table| &table.by_id);
    all.skip(Biome::ALL.len()).flatten().copied()
}

/// The names of all biomes, with their namespace.
pub fn names() -> impl Iterator<Item = String> {
    let all = Biome::ALL.iter().copied().chain(added());
    all.map(Biome::full_name)
}

impl Biome {
    /// The biome with this name. Without a namespace it is one of vanilla.
    #[must_use]
    pub fn from_full_name(name: &str) -> Option<&'static Self> {
        Self::from_name(name.strip_prefix("minecraft:").unwrap_or(name))
    }

    /// The name with its namespace.
    #[must_use]
    pub fn full_name(&self) -> String {
        if self.registry_id.contains(':') {
            self.registry_id.to_owned()
        } else {
            format!("minecraft:{}", self.registry_id)
        }
    }

    #[must_use]
    pub fn spawn_cost(&self, entity: &str) -> Option<&'static SpawnCosts> {
        let mut costs = self.spawn_costs.iter();
        costs
            .find(|(name, _)| *name == entity)
            .map(|(_, cost)| cost)
    }
}
