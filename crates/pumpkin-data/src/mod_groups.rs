//! Groups that mods add for their mobs. Each has a limit of its own for mobs that appear by themselves.
use crate::entity::MobCategory;
use std::sync::{PoisonError, RwLock};

const VANILLA: usize = MobCategory::SPAWNING_CATEGORIES.len();
/// The most groups that there can be, with those of vanilla.
pub const MAX: usize = 32;

struct Group {
    name: String,
    category: &'static MobCategory,
}

static PUBLISHED: RwLock<Vec<Group>> = RwLock::new(Vec::new());

/// Replaces the groups of mods. The numbers in them do not matter. If there are too many, nothing
/// changes and the answer is false.
#[must_use]
pub fn publish(groups: Vec<(String, MobCategory)>) -> bool {
    if groups.len() > MAX - VANILLA {
        return false;
    }
    let numbered = (VANILLA..).zip(groups);
    let groups = numbered.map(|(id, (name, category))| Group {
        name,
        // Types of mobs keep these, and this only runs when mods are loaded.
        category: Box::leak(Box::new(MobCategory { id, ..category })),
    });
    *PUBLISHED.write().unwrap_or_else(PoisonError::into_inner) = groups.collect();
    true
}

/// The groups of vanilla and of mods.
#[must_use]
pub fn all() -> Vec<&'static MobCategory> {
    let own = PUBLISHED.read().unwrap_or_else(PoisonError::into_inner);
    let own = own.iter().map(|group| group.category);
    let vanilla = MobCategory::SPAWNING_CATEGORIES.into_iter();
    vanilla.chain(own).collect()
}

/// Such as `creature` or `mod:path`.
#[must_use]
pub fn by_name(name: &str) -> Option<&'static MobCategory> {
    Some(match name.strip_prefix("minecraft:").unwrap_or(name) {
        "monster" => &MobCategory::MONSTER,
        "creature" => &MobCategory::CREATURE,
        "ambient" => &MobCategory::AMBIENT,
        "axolotls" => &MobCategory::AXOLOTLS,
        "underground_water_creature" => &MobCategory::UNDERGROUND_WATER_CREATURE,
        "water_creature" => &MobCategory::WATER_CREATURE,
        "water_ambient" => &MobCategory::WATER_AMBIENT,
        "misc" => &MobCategory::MISC,
        name => {
            let own = PUBLISHED.read().unwrap_or_else(PoisonError::into_inner);
            own.iter().find(|group| group.name == name)?.category
        }
    })
}
