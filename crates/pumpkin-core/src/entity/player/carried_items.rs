//! Runs the code of mods for the items that a player holds or wears.
use super::Player;
use crate::mods::hooks::{ItemHook, change_item};
use pumpkin_data::mod_items;

impl Player {
    /// Only items that asked for it cost more than a look.
    pub(super) fn tick_carried_items(&self) {
        if mod_items::all().is_empty() {
            return;
        }
        let held = usize::from(self.inventory.get_selected_slot());
        let worn = self.inventory.equipment_slots.keys().copied();
        for slot in std::iter::once(held).chain(worn.filter(|slot| *slot != held)) {
            let before = self.inventory.get_slot(slot);
            let rules = mod_items::rules(before.item);
            if rules.is_none_or(|rules| rules.hooks & ItemHook::Carried.bit() == 0) {
                continue;
            }
            let mut now = before.clone();
            change_item(ItemHook::Carried, self, &mut now);
            // The code can have moved the item itself.
            if !now.are_equal(&before) && self.inventory.get_slot(slot).are_equal(&before) {
                self.inventory.set_slot(slot, now);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::entity::ai::test_support::{java_sound_recipient, server_with_mods};
    use crate::mods::fields::Value;
    use crate::mods::hooks::tests::HookMods;
    use crate::stores::moves::tests::add_test_items;
    use pumpkin_data::dimension::Dimension;
    use pumpkin_data::item::Item;
    use pumpkin_data::item_stack::ItemStack;
    use pumpkin_inventory::player::player_inventory::PlayerInventory;
    use std::sync::Arc;

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn only_held_and_worn_items_of_mods_tick() -> Result<(), Box<dyn std::error::Error>> {
        add_test_items();
        let mods = HookMods(Box::new(|name, _| {
            let mut reply = Vec::new();
            assert_eq!(name, "test:compass");
            Value::write(&ItemStack::new(2, &Item::STICK), &mut reply);
            reply
        }));
        let folder = tempfile::tempdir()?;
        let server = server_with_mods(&folder, Arc::new(mods)).await?;
        let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
        let (player, _peer) = java_sound_recipient(&server, &world, "carrier")?;
        let compass = Item::from_registry_key("test:compass").ok_or("no compass")?;
        let ice = Item::from_registry_key("test:ice").ok_or("no ice")?;
        let inventory = &player.inventory;
        let held = usize::from(inventory.get_selected_slot());
        for slot in [held, held + 1, PlayerInventory::OFF_HAND_SLOT] {
            inventory.set_slot(slot, ItemStack::new(1, compass));
        }
        player.tick_carried_items();
        let item = |slot| inventory.get_slot(slot).item;
        assert_eq!(item(held), &Item::STICK);
        assert_eq!(item(PlayerInventory::OFF_HAND_SLOT), &Item::STICK);
        assert_eq!(item(held + 1), compass);
        // This one has code, but not for this.
        inventory.set_slot(held, ItemStack::new(1, ice));
        player.tick_carried_items();
        assert_eq!(item(held), ice);
        server.shutdown().await;
        Ok(())
    }
}
