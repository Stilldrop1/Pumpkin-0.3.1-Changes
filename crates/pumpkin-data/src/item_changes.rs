//! Other default values for items that already exist, from mods.
//!
//! They count for every stack that does not say something else itself, and are set once, before a
//! world is opened. Worlds only save what is different in a stack, so nothing is left of this when
//! the mod is gone.
use crate::data_component::DataComponent;
use crate::data_component_impl::DataComponentImpl;
use crate::item::Item;
use crate::mod_items::{Refusal, change_components};
use pumpkin_nbt::compound::NbtCompound;
use std::collections::BTreeMap;
use std::sync::OnceLock;

type Components = &'static [(DataComponent, &'static dyn DataComponentImpl)];

static CHANGES: OnceLock<BTreeMap<u16, Components>> = OnceLock::new();

/// Changes the values. Later changes of the same item come on top. This works once.
pub fn publish(changes: &[(&'static Item, NbtCompound)]) -> Result<(), Refusal> {
    let mut all: BTreeMap<u16, Vec<_>> = BTreeMap::new();
    for (item, change) in changes {
        let components = all
            .entry(item.id)
            .or_insert_with(|| item.components.to_vec());
        change_components(&item.key(), components, change)?;
    }
    let all = all.into_iter().map(|(id, components)| {
        // These stay for as long as the server runs, like the vanilla ones.
        (id, &*Box::leak(components.into_boxed_slice()))
    });
    CHANGES.set(all.collect()).map_err(|_| Refusal::TooLate)
}

impl Item {
    /// What a stack of it has if it does not say something else.
    #[must_use]
    pub fn defaults(&self) -> Components {
        let changed = CHANGES.get().and_then(|changes| changes.get(&self.id));
        changed.copied().unwrap_or(self.components)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data_component_impl::MaxStackSizeImpl;
    use crate::item_stack::ItemStack;

    #[test]
    fn a_vanilla_item_gets_other_values() {
        let change = |name: &str| {
            let mut change = NbtCompound::new();
            change.put_int(name, 7);
            change
        };
        let item = &Item::MUSIC_DISC_5;
        let bad = publish(&[(item, change("minecraft:nothing"))]);
        assert!(matches!(bad, Err(Refusal::BadComponent(name, _)) if name == item.key()));

        let mut old = ItemStack::new(1, item);
        assert_eq!(old.get_max_stack_size(), 1);
        old.set_data_component(MaxStackSizeImpl { size: 3 });
        publish(&[
            (item, change("minecraft:max_stack_size")),
            (item, change("!minecraft:jukebox_playable")),
        ])
        .unwrap();
        let stack = ItemStack::new(1, item);
        assert_eq!(stack.get_max_stack_size(), 7);
        assert!(!stack.has_data_component(DataComponent::JukeboxPlayable));
        assert!(stack.has_data_component(DataComponent::Rarity));
        // What a stack says itself still counts.
        assert_eq!(old.get_max_stack_size(), 3);
        let other = ItemStack::new(1, &Item::MUSIC_DISC_11);
        assert_eq!(other.get_max_stack_size(), 1);
        assert_eq!(publish(&[]), Err(Refusal::TooLate));
    }
}
