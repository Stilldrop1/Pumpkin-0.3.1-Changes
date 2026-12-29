#[allow(clippy::wildcard_imports)]
use super::*;
use crate::item::registry::{ItemRegistry, should_try_block_placement};
use pumpkin_data::item::Item;
use pumpkin_data::tag::{self, Taggable};
use pumpkin_protocol::bedrock::server::inventory_transaction::{
    HandSlot, InventoryAction, InventoryActionSource,
};

/// How many items a client that says `before` became `after` takes from the slot's real stack.
fn taken_from(stack: &ItemStack, before: &ItemStack, after: &ItemStack) -> u8 {
    let same_item = !stack.is_empty()
        && before.item == stack.item
        && (after.is_empty() || after.item == stack.item);
    if !same_item {
        return 0;
    }
    let left = if after.is_empty() {
        0
    } else {
        after.item_count
    };
    before.item_count.saturating_sub(left).min(stack.item_count)
}

/// Whether an item places a boat, also when it is of a mod.
fn is_boat(item: &'static Item) -> bool {
    let example = pumpkin_data::mod_items::example(item.id).unwrap_or(item);
    [item, example]
        .iter()
        .any(|item| item.has_tag(&tag::Item::MINECRAFT_BOATS))
}

impl BedrockClient {
    /// Asks plugins and mods about a click on a block. The player sees the real block again when
    /// one of them says no.
    pub(super) fn click_is_stopped(
        player: &Arc<Player>,
        server: &Arc<Server>,
        action: InteractAction,
        position: BlockPos,
        face: BlockDirection,
    ) -> bool {
        let world = player.world();
        let block = world.get_block(&position);
        let event = PlayerInteractEvent::new(
            player,
            action,
            block,
            Some(position),
            Some(face),
            Hand::Right,
        );
        let stopped = server.plugin_manager.fire_blocking(server, event).cancelled;
        if stopped {
            player.sync_block_state(&world, position);
        }
        stopped
    }

    fn correct_rejected_food_use(&self, player: &Player) {
        // Holding use can repeat rejected transactions. Limit prediction corrections
        // to every 20 ticks, without indefinitely trusting a previously sent snapshot.
        const CORRECTION_INTERVAL_TICKS: i32 = 20;
        let tick = player.tick_counter.load(Ordering::Relaxed);
        let recently_corrected = self.last_food_rejection_tick.load().is_some_and(|last| {
            tick >= last && tick.saturating_sub(last) < CORRECTION_INTERVAL_TICKS
        });
        let has_active_use = player
            .living_entity
            .item_in_use
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .is_some();
        if recently_corrected && !has_active_use {
            return;
        }
        if player.has_client_loaded() {
            self.last_food_rejection_tick.store(Some(tick));
        }
        player.living_entity.clear_active_hand();
        player.send_health();
    }

    /// Drops what the actions take out of the player's slots into the world.
    fn drop_from_slots(player: &Player, actions: &[InventoryAction]) {
        let into_world = |action: &InventoryAction| {
            InventoryActionSource::from(action.source_type) == InventoryActionSource::World
        };
        if !actions.iter().any(into_world) {
            return;
        }
        for action in actions.iter().filter(|action| !into_world(action)) {
            let Some(screen_slot) = action.window_id.and_then(|window_id| {
                map_bedrock_slot_to_screen_handler(window_id, action.inventory_slot)
            }) else {
                continue;
            };
            let mut handler = player
                .player_screen_handler
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let mut stack = handler.get_slot(screen_slot).get_cloned_stack();
            let taken = taken_from(
                &stack,
                &descriptor_to_stack(&action.old_item),
                &descriptor_to_stack(&action.new_item),
            );
            if taken == 0 {
                continue;
            }
            let dropped = stack.split(taken);
            player.sync_screen_slot_equipment(screen_slot, &stack);
            handler.get_slot(screen_slot).set_stack(stack.clone());
            handler.set_received_stack(screen_slot, stack);
            handler.send_content_updates();
            drop(handler);
            player.drop_item(dropped);
        }
    }

    #[allow(clippy::too_many_lines, clippy::collapsible_if, clippy::unreachable)]
    pub fn handle_inventory_action(&self, player: &Arc<Player>, packet: SInventoryTransaction) {
        tracing::debug!("handle_inventory_action: packet={:?}", packet);
        let mut inventory_updated = false;
        let mut updates = Vec::new();
        let result = 0u8;

        if packet.actions.is_empty() && packet.legacy_request_id.0 != 0 {
            let mut player_screen_handler = player
                .player_screen_handler
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            for legacy_slot in &packet.legacy_set_item_slots {
                // Legacy slots may name the container instead of its id
                let mapped_window_id = match i32::from(legacy_slot.container_id) {
                    28 | 29 => WINDOW_ID_INVENTORY, // HotBar or Inventory
                    6 | WINDOW_ID_ARMOUR => WINDOW_ID_ARMOUR,
                    34 | WINDOW_ID_OFF_HAND => WINDOW_ID_OFF_HAND,
                    other => other,
                };
                for &slot_id in &legacy_slot.slots {
                    if let Some(screen_slot) =
                        map_bedrock_slot_to_screen_handler(mapped_window_id, slot_id as u32)
                    {
                        let current_stack = player_screen_handler
                            .get_slot(screen_slot)
                            .get_cloned_stack();
                        if !current_stack.is_empty() {
                            player.drop_item(current_stack);

                            player_screen_handler
                                .get_slot(screen_slot)
                                .set_stack(ItemStack::EMPTY.clone());
                            player_screen_handler
                                .set_received_stack(screen_slot, ItemStack::EMPTY.clone());

                            record_update(
                                &mut updates,
                                FullContainerName {
                                    container_name: match legacy_slot.container_id {
                                        28 => ContainerName::HotBar,
                                        _ => ContainerName::Inventory,
                                    },
                                    dynamic_id: None,
                                },
                                slot_id,
                                ItemStack::EMPTY,
                            );
                            inventory_updated = true;
                        }
                    }
                }
            }
            player_screen_handler.send_content_updates();
            drop(player_screen_handler);
        }

        // Items in legacy actions are client claims, in creative mode too: items are only taken
        // through the validated `ItemStackRequest` path. A creative player can still drop what is
        // in a slot.
        if player.gamemode.load() == GameMode::Creative {
            inventory_updated |= !packet.actions.is_empty();
            Self::drop_from_slots(player, &packet.actions);
        }

        if inventory_updated {
            let slots = player
                .inventory()
                .main_inventory
                .read()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .iter()
                .map(NetworkItemStackDescriptor::from)
                .collect();
            self.try_enqueue_client_packet(&CInventoryContent {
                container_id: VarUInt(0),
                slots,
                full_container_name: FullContainerName {
                    container_name: ContainerName::Inventory,
                    dynamic_id: None,
                },
                storage_item: NetworkItemStackDescriptor::default(),
            });
        }

        match packet.transaction_data {
            TransactionData::Normal(_data) => {
                // Actions are already applied to the inventory screen handler above.
            }
            TransactionData::Mismatch(_data) => {
                // Actions are already applied to the inventory screen handler above.
            }
            TransactionData::UseItem(data) => {
                let face = match data.block_face {
                    0 => BlockDirection::Down,
                    2 => BlockDirection::North,
                    3 => BlockDirection::South,
                    4 => BlockDirection::West,
                    5 => BlockDirection::East,
                    _ => BlockDirection::Up,
                };
                let world = player.world();
                let Some(server) = world.server.upgrade() else {
                    return;
                };

                let clicks_block = data.action_type.0 == 0;
                if clicks_block
                    && Self::click_is_stopped(
                        player,
                        &server,
                        InteractAction::RightClickBlock,
                        data.block_position,
                        face,
                    )
                {
                    let next = data.block_position.offset(face.to_offset());
                    player.sync_block_state(&world, next);
                    player.sync_inventory_to_client();
                    return;
                }
                // The event can move the player or change the block.
                if clicks_block && !Arc::ptr_eq(&player.world(), &world) {
                    return;
                }
                let block = world.get_block(&data.block_position);

                if player.gamemode.load() == GameMode::Spectator {
                    if let Some(factory) = server.block_registry.get_screen_handler_factory(
                        block,
                        player,
                        &data.block_position,
                        &server,
                        &world,
                    ) {
                        player.open_handled_screen(factory.as_ref(), Some(data.block_position));
                    }
                    return;
                }

                if data.action_type.0 == 0 {
                    // Click block
                    let mut held_item = player.inventory().held_item();

                    let before_use = held_item.clone();
                    let hit = BlockHitResult {
                        face: &face,
                        cursor_pos: &data.click_position,
                    };
                    let position = &data.block_position;
                    if ItemRegistry::use_first(&mut held_item, player, position, &hit, Hand::Right)
                        .is_some()
                    {
                        let inventory = player.inventory();
                        let selected = inventory.get_selected_slot() as usize;
                        let now = inventory.get_stack(selected);
                        if let Some(used) = Player::used_hand_stack(&now, &before_use, &held_item) {
                            inventory.set_stack(selected, used);
                        }
                        // The client shows what the click does without the mod.
                        player.sync_block_state(&world, *position);
                        player.sync_block_state(&world, position.offset(face.to_offset()));
                        player.sync_inventory_to_client();
                        return;
                    }
                    if !Arc::ptr_eq(&player.world(), &world) {
                        return;
                    }

                    // With these the block is used even when sneaking.
                    let passes = |stack: &ItemStack| {
                        stack.is_empty()
                            || world.has_live_tag(stack.item, "#pumpkin:sneak_uses_block")
                    };
                    let uses_block = !player.get_entity().is_sneaking()
                        || (passes(&held_item) && passes(&player.inventory().off_hand_item()));
                    // The code of the item can have changed the block.
                    let block = world.get_block(position);
                    let result = if uses_block {
                        server.block_registry.use_with_item(
                            block,
                            player,
                            position,
                            &hit,
                            &mut held_item,
                            &EquipmentSlot::MAIN_HAND,
                            &server,
                            &world,
                        )
                    } else {
                        BlockActionResult::Pass
                    };

                    if result.consumes_action() {
                        let inventory = player.inventory();
                        let selected = inventory.get_selected_slot() as usize;
                        let used = || {
                            Player::used_hand_stack(
                                &inventory.get_stack(selected),
                                &before_use,
                                &held_item,
                            )
                        };
                        if let Some(used_stack) = used() {
                            if before_use.is_damageable()
                                && used_stack.is_empty()
                                && held_item.item == &Item::AIR
                            {
                                player.increment_stat(
                                    pumpkin_data::statistic::StatisticCategory::Broken,
                                    i32::from(before_use.item.id),
                                    1,
                                );
                                player.world().send_entity_status(
                                    player.get_entity(),
                                    crate::entity::equipment_break_status(
                                        &EquipmentSlot::MAIN_HAND,
                                    ),
                                    ActorEventID::None,
                                );
                            }
                            // the Broken statistic event may change the slot
                            if let Some(used_stack) = used() {
                                inventory.set_stack(selected, used_stack.clone());
                                player.sync_hand_slot(selected, used_stack);
                            }
                        }
                        return;
                    }

                    if matches!(result, BlockActionResult::PassToDefaultBlockAction) {
                        if !Arc::ptr_eq(&player.world(), &world) {
                            return;
                        }
                        let result = server.block_registry.on_use(
                            block,
                            player,
                            &data.block_position,
                            &BlockHitResult {
                                face: &face,
                                cursor_pos: &data.click_position,
                            },
                            &server,
                            &world,
                        );

                        if result.consumes_action() {
                            return;
                        }
                    }

                    let server_held = player.inventory().held_item();
                    if !server_held.is_empty() && is_boat(server_held.item) {
                        // Bedrock sends ClickBlock (not ClickAir) when placing a boat on a block.
                        if Arc::ptr_eq(&world, &player.world()) {
                            server
                                .item_registry
                                .on_use(&server_held, player, Hand::Right);
                        }
                    } else {
                        let mut stack = held_item;
                        // TODO: vanilla ItemStack.useOn awards ITEM_USED after Item.useOn, only on a successful item interaction
                        if !stack.is_empty()
                            && server
                                .item_registry
                                .should_record_use_on(stack.item, || block)
                        {
                            crate::item::record_item_use(player, stack.item);
                            stack = player.inventory().held_item();
                        }
                        // A statistic handler may have moved the player to another world.
                        if !stack.is_empty() && Arc::ptr_eq(&world, &player.world()) {
                            let item_id = stack.item.id;
                            let before = stack.clone();
                            let slot_index = player.inventory().get_selected_slot() as usize;
                            // TODO: reject unloaded target (get_block_state_id_if_loaded), teleport may unload it
                            // block handlers may change it
                            let block = world.get_block(&data.block_position);
                            let item_result = server.item_registry.use_on_block(
                                &mut stack,
                                player,
                                data.block_position,
                                face,
                                data.click_position,
                                block,
                                &server,
                            );

                            if should_try_block_placement(&item_result)
                                && Arc::ptr_eq(&world, &player.world())
                            {
                                let item_id = stack.item.id;
                                if let Some(placed_block) =
                                    pumpkin_data::Block::from_item_id(item_id)
                                {
                                    let place_context = crate::block::BlockPlaceContext {
                                        clicked_pos: data.block_position,
                                        clicked_face: face,
                                        cursor_pos: data.click_position,
                                    };

                                    let placed = server.block_registry.place_block(
                                        player,
                                        placed_block,
                                        &server,
                                        &place_context,
                                        &stack,
                                    );
                                    if !matches!(placed, Ok(Some(_))) {
                                        // The client already shows the block and one item less.
                                        let next = data.block_position.offset(face.to_offset());
                                        player.sync_block_state(&world, data.block_position);
                                        player.sync_block_state(&world, next);
                                        player.sync_inventory_to_client();
                                    } else if player.gamemode.load() != GameMode::Creative {
                                        stack.decrement(1);
                                    }
                                }
                            }
                            let inventory = player.inventory();
                            let used = || {
                                Player::used_hand_stack(
                                    &inventory.get_stack(slot_index),
                                    &before,
                                    &stack,
                                )
                            };
                            if let Some(used_stack) = used() {
                                if before.is_damageable() && used_stack.is_empty() {
                                    player.increment_stat(
                                        pumpkin_data::statistic::StatisticCategory::Broken,
                                        item_id as i32,
                                        1,
                                    );
                                    player.world().send_entity_status(
                                        player.get_entity(),
                                        crate::entity::equipment_break_status(
                                            &EquipmentSlot::MAIN_HAND,
                                        ),
                                        ActorEventID::None,
                                    );
                                }
                                // the Broken statistic event may change the slot
                                if let Some(used_stack) = used() {
                                    inventory.set_stack(slot_index, used_stack);
                                }
                            }
                        }
                    }
                } else if data.action_type.0 == 1 {
                    // Click air / Use item
                    let hand = match data.hand {
                        HandSlot::Mainhand => Hand::Right,
                        HandSlot::Offhand => Hand::Left,
                    };
                    let mut held = player.inventory().get_stack_in_hand(hand);
                    if !held.is_empty() {
                        crate::item::record_item_use(player, held.item);
                    }

                    let event = PlayerInteractEvent::new(
                        player,
                        InteractAction::RightClickAir,
                        &pumpkin_data::Block::AIR,
                        None,
                        None,
                        hand,
                    );

                    let stack_for_use = held.clone();

                    {
                        let mut cooldown_active = false;
                        if let Some(cooldown) = held.get_use_cooldown() {
                            let group = cooldown
                                .cooldown_group
                                .clone()
                                .unwrap_or_else(|| held.item.registry_key.to_string());
                            if player.is_on_cooldown(&group) {
                                cooldown_active = true;
                            }
                        }

                        if !cooldown_active {
                            // Bedrock can repeat click-air while using an item. Do not
                            // restart its server-side use timer on these timed inputs.
                            let already_using =
                                player.living_entity.item_use_time.load(Ordering::Relaxed) > 0
                                    && player
                                        .living_entity
                                        .item_in_use
                                        .lock()
                                        .unwrap_or_else(std::sync::PoisonError::into_inner)
                                        .as_ref()
                                        .is_some_and(|item| {
                                            item.are_items_and_components_equal(&held)
                                        });
                            if !already_using
                                && held.get_data_component::<ConsumableImpl>().is_some()
                            {
                                if held
                                    .get_data_component::<FoodImpl>()
                                    .is_none_or(|food| player.can_eat(food.can_always_eat))
                                {
                                    player.living_entity.set_active_hand(
                                        hand,
                                        held.clone(),
                                        held.get_max_use_time(),
                                    );
                                } else {
                                    // Correct predicted eating when the server's food
                                    // level is already full, even if it has not changed.
                                    self.correct_rejected_food_use(player);
                                }
                            }
                            if let Some(equippable) = held.get_data_component::<EquippableImpl>() {
                                let should_change = {
                                    let inventory = player.inventory();
                                    let equipment_guard = inventory
                                        .entity_equipment
                                        .lock()
                                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                                    let current_equipped = equipment_guard.get(equippable.slot);
                                    !current_equipped.are_items_and_components_equal(&held)
                                };
                                if should_change {
                                    player.enqueue_equipment_change(equippable.slot, &held);

                                    let inventory = player.inventory();
                                    let mut equipment_guard = inventory
                                        .entity_equipment
                                        .lock()
                                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                                    let equip_item = equipment_guard
                                        .equipment
                                        .entry(equippable.slot.clone())
                                        .or_insert_with(|| ItemStack::EMPTY.clone());
                                    if equip_item.is_empty() {
                                        *equip_item = held.clone();
                                        held.decrement_unless_creative(player.gamemode.load(), 1);
                                    } else {
                                        let old_held = held.clone();
                                        held = equip_item.clone();
                                        *equip_item = old_held;
                                    }
                                    drop(equipment_guard);
                                    player.inventory().set_stack_in_hand(hand, held.clone());
                                }
                            }
                        }
                    }

                    send_cancellable_blocking! {{
                        &server;
                        event;
                        'after: {
                            server.item_registry.on_use(&stack_for_use, player, hand);
                        }
                    }}
                }
            }
            TransactionData::UseItemOnEntity(data) => {
                let action = match data.action_type.0 {
                    // Bedrock does not distinguish an entity hit position here. ItemInteract is
                    // therefore exposed as the general Interact action rather than InteractAt.
                    0 | 2 => ActionType::Interact,
                    1 => ActionType::Attack,
                    action => {
                        tracing::warn!("invalid UseItemOnEntity action type {action}");
                        return;
                    }
                };
                let Ok(target_runtime_id) = i32::try_from(data.target_entity_runtime_id.0) else {
                    tracing::warn!(
                        "invalid UseItemOnEntity target runtime ID {}",
                        data.target_entity_runtime_id.0
                    );
                    return;
                };

                let world = player.world();
                let Some(target) = world.get_entity_by_id(target_runtime_id) else {
                    return;
                };
                if !player.can_interact_with_entity(target.as_ref(), 1.0) {
                    return;
                }
                let Some(server) = world.server.upgrade() else {
                    return;
                };

                let mut event = PlayerInteractEntityEvent::new(
                    player,
                    target.clone(),
                    action,
                    None,
                    player.get_entity().is_sneaking(),
                );
                event = server.plugin_manager.fire_blocking(&server, event);
                if event.cancelled || event.target.get_entity().is_removed() {
                    return;
                }

                match event.action {
                    ActionType::Interact | ActionType::InteractAt => {
                        let mut stack = player.inventory().held_item();
                        let item_id = stack.item.id;
                        let before = stack.clone();
                        let native_interaction = event.target.interact_at(
                            player,
                            &mut stack,
                            pumpkin_util::Hand::Right,
                            Some(data.click_position.to_f64()),
                        );
                        if !native_interaction
                            .unwrap_or_else(|| event.target.interact(player, &mut stack))
                        {
                            server
                                .item_registry
                                .use_on_entity(&mut stack, player, event.target);
                        }
                        if native_interaction.is_none() && !stack.are_equal(&before) {
                            player.increment_stat(
                                pumpkin_data::statistic::StatisticCategory::Used,
                                item_id as i32,
                                1,
                            );
                            if before.is_damageable() && stack.is_empty() {
                                player.increment_stat(
                                    pumpkin_data::statistic::StatisticCategory::Broken,
                                    item_id as i32,
                                    1,
                                );
                                player.world().send_entity_status(
                                    player.get_entity(),
                                    crate::entity::equipment_break_status(
                                        &EquipmentSlot::MAIN_HAND,
                                    ),
                                    ActorEventID::None,
                                );
                            }
                        }
                        let current = player.inventory().held_item();
                        if let Some(stack) = Player::used_hand_stack(&current, &before, &stack) {
                            player.inventory().set_held_item(stack);
                        }
                    }
                    ActionType::Attack => player.attack(&event.target),
                }
            }
            TransactionData::ReleaseItem(_data) => {
                let item_in_use = player
                    .living_entity
                    .item_in_use
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .clone();
                if let Some(stack) = item_in_use {
                    let Some(server) = player.world().server.upgrade() else {
                        return;
                    };
                    server.item_registry.on_stopped_using(&stack, player);
                }
                player.living_entity.clear_active_hand();
            }
        }

        if packet.legacy_request_id.0 != 0 {
            use pumpkin_protocol::bedrock::client::item_stack_response::{
                CItemStackResponse, ItemStackResponseContainerInfo, ItemStackResponseInfo,
                ItemStackResponseSlotInfo,
            };

            let mut container_infos = Vec::new();
            if result == 0 {
                for update in updates {
                    let container_info = container_infos.iter_mut().find(
                        |info: &&mut ItemStackResponseContainerInfo| {
                            info.full_container_name == update.container_name
                        },
                    );

                    let slot_info = ItemStackResponseSlotInfo {
                        requested_slot: update.slot_id,
                        slot: update.slot_id,
                        amount: update.count,
                        item_stack_net_id: update.stack_id,
                        custom_name: String::new(),
                        filtered_custom_name: String::new(),
                        durability_correction: VarInt(0),
                    };

                    if let Some(info) = container_info {
                        info.slots.push(slot_info);
                    } else {
                        container_infos.push(ItemStackResponseContainerInfo {
                            full_container_name: update.container_name.clone(),
                            slots: vec![slot_info],
                        });
                    }
                }
            }

            self.try_enqueue_client_packet(&CItemStackResponse {
                responses: vec![ItemStackResponseInfo {
                    result,
                    client_request_id: packet.legacy_request_id,
                    containers: container_infos,
                }],
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::taken_from;
    use pumpkin_data::item::Item;
    use pumpkin_data::item_stack::ItemStack;

    #[test]
    fn only_items_that_are_in_the_slot_can_be_dropped() {
        let stone = |count| ItemStack::new(count, &Item::STONE);
        let diamonds = ItemStack::new(64, &Item::DIAMOND);

        assert_eq!(taken_from(&stone(5), &stone(5), &stone(4)), 1);
        assert_eq!(taken_from(&stone(5), &stone(5), ItemStack::EMPTY), 5);
        // More than there is
        assert_eq!(taken_from(&stone(5), &stone(64), ItemStack::EMPTY), 5);
        // An item the slot doesn't hold
        assert_eq!(taken_from(&stone(5), &diamonds, ItemStack::EMPTY), 0);
        assert_eq!(taken_from(ItemStack::EMPTY, &diamonds, ItemStack::EMPTY), 0);
    }
}
