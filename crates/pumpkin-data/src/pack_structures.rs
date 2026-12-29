//! What data packs and mods change about the spawns in structures.
use crate::biome::Spawner;
use crate::entity::MobCategory;
use crate::structures::{SpawnOverride, Structure, StructureKeys};
use arc_swap::ArcSwap;
use std::collections::HashMap;
use std::sync::{Arc, LazyLock};

type Changed = HashMap<StructureKeys, &'static [SpawnOverride]>;

static CHANGED: LazyLock<ArcSwap<Changed>> = LazyLock::new(ArcSwap::default);

/// Sets the spawns of the structures that are changed. The others have those of vanilla.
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
