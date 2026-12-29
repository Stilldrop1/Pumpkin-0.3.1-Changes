//! Feature flags that mods made up. Blocks, items and mobs can depend on one.
//!
//! A data pack turns flags on, like the experiments of vanilla. They stay as they are until the
//! world is opened again.
use crate::Block;
use crate::entity::EntityType;
use crate::item::Item;
use crate::{mod_blocks, mod_entities, mod_items};
use std::collections::BTreeSet;
use std::sync::{PoisonError, RwLock};

static ON: RwLock<Vec<String>> = RwLock::new(Vec::new());

/// The flags that something of a mod depends on, without those of vanilla.
#[must_use]
pub fn all() -> Vec<&'static str> {
    let items = mod_items::all().iter().filter_map(mod_items::rules);
    let items = items.filter_map(|rules| rules.flag);
    let blocks = mod_blocks::all().iter();
    let blocks = blocks.filter_map(|block| mod_blocks::rules(block.id)?.flag);
    let mobs = mod_entities::all().filter_map(EntityType::flag);
    let all: BTreeSet<_> = items.chain(blocks).chain(mobs).collect();
    let own = all.into_iter();
    own.filter(|flag| !flag.starts_with("minecraft:")).collect()
}

/// Says which flags the world has. All others are off.
pub fn turn_on(flags: &[String]) {
    *ON.write().unwrap_or_else(PoisonError::into_inner) = flags.to_vec();
}

fn is_on(flag: Option<&str>) -> bool {
    flag.is_none_or(|flag| {
        let on = ON.read().unwrap_or_else(PoisonError::into_inner);
        on.iter().any(|other| other == flag)
    })
}

impl Item {
    /// Whether the world has the flag that this depends on. Without one it is always there.
    #[must_use]
    pub fn is_enabled(&self) -> bool {
        is_on(mod_items::rules(self).and_then(|rules| rules.flag))
    }
}

impl Block {
    /// Whether the world has the flag that this depends on. Without one it is always there.
    #[must_use]
    pub fn is_enabled(&self) -> bool {
        is_on(mod_blocks::rules(self.id).and_then(|rules| rules.flag))
    }
}

impl EntityType {
    /// Whether the world has the flag that this depends on. Without one it is always there.
    #[must_use]
    pub fn is_enabled(&self) -> bool {
        is_on(self.flag())
    }
}

#[cfg(test)]
mod tests {
    use super::{is_on, turn_on};

    #[test]
    fn a_flag_is_off_until_the_world_has_it() {
        assert!(is_on(None) && !is_on(Some("caves:deep")));
        turn_on(&["minecraft:vanilla".to_owned(), "caves:deep".to_owned()]);
        assert!(is_on(Some("caves:deep")) && !is_on(Some("caves:other")));
        turn_on(&[]);
        assert!(!is_on(Some("caves:deep")));
    }
}
