#[allow(clippy::wildcard_imports)]
use super::*;
use pumpkin_data::{data_maps, tag::RegistryKey};

impl JavaClient {
    pub fn handle_pick_item_from_block(
        &self,
        player: &Arc<Player>,
        pick_item: &SPickItemFromBlock,
    ) {
        if !player.can_interact_with_block_at(&pick_item.pos, 1.0) {
            return;
        }

        let world = player.world();
        let (block, state_id) = world.get_block_and_state_id(&pick_item.pos);

        // Blocks such as tall seagrass have none.
        let own = (block.item_id != 0).then(|| Item::from_id(block.item_id));
        let Some(item) = picked_by_packs(block).or_else(|| own.flatten()) else {
            return;
        };
        let mut stack = ItemStack::new(1, item);
        if player.gamemode.load() == GameMode::Creative && pick_item.include_data {
            if let Some(pumpkin_block) = world.block_registry.get_pumpkin_block(block.id) {
                pumpkin_block.collect_pick_item_components(state_id, &mut stack);
            }
            if let Some(block_entity) = world.get_block_entity(&pick_item.pos) {
                let mut nbt = pumpkin_nbt::compound::NbtCompound::new();
                block_entity.write_nbt(&mut nbt);
                block_entity.remove_components_from_tag(&mut nbt);
                if !nbt.is_empty() {
                    nbt.put_string("id", block_entity.resource_location().to_string());
                    stack.set_data_component(
                        pumpkin_data::data_component_impl::BlockEntityDataImpl { nbt },
                    );
                }
                block_entity.collect_pick_item_components(&mut stack);
            }
        } else if block.has_block_entity()
            && let Some(entity) = world.get_block_entity(&pick_item.pos)
        {
            entity.collect_clone_item_components(&mut stack);
        }

        pick_stack(player, stack);
    }

    pub fn handle_pick_item_from_entity(
        &self,
        player: &Arc<Player>,
        pick_item: &SPickItemFromEntity,
    ) {
        let world = player.world();
        let Some(target) = world.get_entity_or_part(pick_item.id.0) else {
            return;
        };

        if !player.can_interact_with_entity(target.as_ref(), 3.0) {
            return;
        }

        if let Some(stack) = target.get_pick_result() {
            pick_stack(player, stack);
        }
    }
}

/// Puts the stack in the hand of the player if they have it or are in creative mode.
/// What the data map `pumpkin:pick_items` of blocks says that picking a block gives, by name.
fn picked_by_packs(block: &Block) -> Option<&'static Item> {
    let own = data_maps::value(RegistryKey::Block, "pumpkin:pick_items", block.id.as_u16())?;
    Item::from_registry_key(own.as_str()?)
}

fn pick_stack(player: &Arc<Player>, stack: ItemStack) {
    let inventory = player.inventory();
    let found = usize::try_from(inventory.get_slot_with_stack(&stack)).ok();
    if found.is_some() || player.gamemode.load() == GameMode::Creative {
        let in_hotbar = found.filter(|slot| PlayerInventory::is_valid_hotbar_index(*slot));
        let slot = in_hotbar.unwrap_or_else(|| inventory.get_swappable_hotbar_slot());
        let Some(server) = player.world().server.upgrade() else {
            return;
        };
        if player.change_selected_slot(&server, slot as u8) {
            match found {
                Some(_) if in_hotbar.is_some() => {}
                Some(found) => inventory.swap_slot_with_hotbar(found),
                None => inventory.swap_stack_with_hotbar(stack),
            }
            let held = (EquipmentSlot::MAIN_HAND, inventory.held_item());
            player.living_entity.send_equipment_changes(&[held]);
        }
    }

    player.show_selected_slot();
    player
        .player_screen_handler
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .send_content_updates();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packs_choose_what_picking_a_block_gives() {
        assert_eq!(picked_by_packs(&Block::TUFF), None);
        let own = data_maps::DataMap {
            registry: RegistryKey::Block,
            name: "pumpkin:pick_items".to_owned(),
            for_clients: false,
            values: [(
                Block::TUFF.id.as_u16(),
                ("minecraft:tuff".to_owned(), "minecraft:stick".into()),
            )]
            .into(),
        };
        data_maps::add(vec![own.clone()]);
        assert_eq!(picked_by_packs(&Block::TUFF), Some(&Item::STICK));
        assert_eq!(picked_by_packs(&Block::STONE), None);
        // A reload without the entry.
        data_maps::add(vec![data_maps::DataMap {
            values: std::collections::BTreeMap::new(),
            ..own
        }]);
        assert_eq!(picked_by_packs(&Block::TUFF), None);
    }
}
