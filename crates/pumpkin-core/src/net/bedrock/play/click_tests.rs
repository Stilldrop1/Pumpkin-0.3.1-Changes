//! Plugins and mods can stop the clicks of Bedrock players.
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed};

use pumpkin_data::{Block, BlockState, dimension::Dimension, item::Item, item_stack::ItemStack};
use pumpkin_protocol::BClientPacket;
use pumpkin_protocol::bedrock::client::CUpdateBlock;
use pumpkin_protocol::bedrock::network_item::NetworkItemDescriptor;
use pumpkin_protocol::bedrock::server::inventory_transaction::{
    HandSlot, SInventoryTransaction, TransactionData, UseItemTransactionData,
};
use pumpkin_protocol::bedrock::server::player_action::{PlayerActionType, SPlayerAction};
use pumpkin_protocol::codec::{var_int::VarInt, var_uint::VarUInt, var_ulong::VarULong};
use pumpkin_util::GameMode;
use pumpkin_util::math::{position::BlockPos, vector3::Vector3};
use pumpkin_util::permission::PermissionLvl;
use pumpkin_world::{chunk::ChunkData, world::BlockFlags};

use crate::entity::{EntityBase, player::Player};
use crate::net::bedrock::BedrockClient;
use crate::net::bedrock::nethernet::{test_client, test_packets};
use crate::net::{ClientPlatform, GameProfile, PlayerConfig};
use crate::plugin::api::events::EventPriority;
use crate::plugin::block::block_place::BlockPlaceEvent;
use crate::plugin::player::player_interact_event::PlayerInteractEvent;
use crate::plugin::{BoxFuture, EventRwHandler};
use crate::server::Server;
use crate::test_support::TestServer;
use crate::world::World;

#[derive(Default)]
struct Guard {
    stops: AtomicBool,
    asked: AtomicUsize,
}

impl EventRwHandler<PlayerInteractEvent> for Guard {
    fn handle<'a>(
        &'a self,
        _: &'a Arc<Server>,
        event: &'a mut PlayerInteractEvent,
    ) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            self.asked.fetch_add(1, Relaxed);
            event.cancelled = self.stops.load(Relaxed);
        })
    }
}

fn click(position: BlockPos) -> SInventoryTransaction {
    SInventoryTransaction {
        legacy_request_id: VarInt(0),
        legacy_set_item_slots: Vec::new(),
        has_value: false,
        actions: Vec::new(),
        transaction_type: VarUInt(2),
        transaction_data: TransactionData::UseItem(UseItemTransactionData {
            action_type: VarInt(0),
            trigger_type: 1,
            block_position: position,
            block_face: 1,
            hot_bar_slot: VarInt(0),
            hand: HandSlot::Mainhand,
            item_in_hand: NetworkItemDescriptor::default(),
            player_position: Vector3::default(),
            click_position: Vector3::new(0.5, 0.5, 0.5),
            block_runtime_id: VarUInt(0),
            client_prediction: 0,
            client_cooldown_state: 0,
        }),
    }
}

fn bedrock_player(client: &Arc<BedrockClient>, world: &Arc<World>) -> Arc<Player> {
    let profile = GameProfile {
        id: uuid::Uuid::new_v4(),
        name: "Clicker".to_owned(),
        properties: arc_swap::ArcSwap::default(),
        profile_actions: None,
    };
    Arc::new(Player::new(
        Arc::new(ClientPlatform::Bedrock(client.clone())),
        profile,
        PlayerConfig::default(),
        world,
        GameMode::Survival,
    ))
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn clicks_of_bedrock_players_can_be_stopped() -> Result<(), Box<dyn std::error::Error>> {
    let server = TestServer::new();
    let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
    let place = BlockPos::new(8, 80, 8);
    let chunk = ChunkData::empty_sync(0, 0);
    let chunks = &world.level.loaded_chunks;
    chunks.insert(place.chunk_position(), chunk);
    let stone = Block::STONE.default_state.id;
    let lever = Block::LEVER.default_state.id;
    world.set_block_state(&place.down(), stone, BlockFlags::FORCE_STATE);
    world.set_block_state(&place, lever, BlockFlags::FORCE_STATE);

    let guard = Arc::new(Guard::default());
    server
        .plugin_manager
        .register_blocking(guard.clone(), EventPriority::Normal, None);
    let client = test_client(&server).await?;
    let player = bedrock_player(&client, &world);
    player.set_client_loaded(true);
    let near = place.to_centered_f64().add_raw(1.0, 0.0, 0.0);
    player.get_entity().set_pos(near);

    for (stops, asked) in [(true, 1), (false, 2)] {
        guard.stops.store(stops, Relaxed);
        client.handle_inventory_action(&player, click(place));
        assert_eq!(guard.asked.load(Relaxed), asked);
        assert_eq!(world.get_block_state_id(&place) == lever, stops);
    }

    let dig = |action| SPlayerAction {
        player_runtime_id: VarULong(0),
        action,
        block_position: place.down(),
        result_pos: BlockPos::ZERO,
        face: VarInt(1),
    };
    for (stops, asked) in [(true, 3), (false, 4)] {
        guard.stops.store(stops, Relaxed);
        client.handle_player_action(&player, &server, &dig(PlayerActionType::StartDestroyBlock));
        assert_eq!(guard.asked.load(Relaxed), asked);
        assert_eq!(player.mining.load(Relaxed), !stops);
    }
    // The button is still held, which is not another click.
    client.handle_player_action(
        &player,
        &server,
        &dig(PlayerActionType::ContinueDestroyBlock),
    );
    assert_eq!(guard.asked.load(Relaxed), 4);
    Ok(())
}

struct NoBlocks;

impl EventRwHandler<BlockPlaceEvent> for NoBlocks {
    fn handle<'a>(
        &'a self,
        _: &'a Arc<Server>,
        event: &'a mut BlockPlaceEvent,
    ) -> BoxFuture<'a, ()> {
        Box::pin(async move { event.cancelled = true })
    }
}

/// Bedrock clients pick a slot with their own packet, and it ends what they use.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn another_slot_ends_the_use_for_bedrock_players() -> Result<(), Box<dyn std::error::Error>> {
    use crate::plugin::api::events::player::item_held::PlayerItemHeldEvent;
    use crate::plugin::event_change_tests::change;
    use pumpkin_protocol::bedrock::client::CPlayerHotbar;
    use pumpkin_util::Hand;

    let server = TestServer::new();
    let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
    let client = test_client(&server).await?;
    let player = bedrock_player(&client, &world);
    let living = &player.living_entity;
    let uses = || living.active_hand.lock().is_ok_and(|hand| hand.is_some());
    let slot = || player.inventory().get_selected_slot();

    // A shield is only up while the player sneaks.
    player.get_entity().sneaking.store(true, Relaxed);
    // Equal stacks are still two stacks.
    let bread = ItemStack::new(2, &Item::BREAD);
    player.inventory().set_slot(1, bread.clone());
    let shield = ItemStack::new(1, &Item::SHIELD);
    for (hand, stack, ends) in [
        (Hand::Right, &bread, true),
        (Hand::Right, &shield, true),
        (Hand::Left, &shield, false),
    ] {
        player.inventory().set_slot(0, bread.clone());
        client.select_hotbar_slot(&server, &player, 0, 0);
        player.inventory().set_stack_in_hand(hand, stack.clone());
        living.set_active_hand(hand, stack.clone(), 1000);
        // The same slot again changes nothing.
        client.select_hotbar_slot(&server, &player, 0, 0);
        assert!(uses());
        client.select_hotbar_slot(&server, &player, 1, 0);
        assert_eq!((slot(), uses()), (1, !ends));
        living.clear_active_hand();
    }

    client.select_hotbar_slot(&server, &player, 0, 0);
    change(&server, |event: &mut PlayerItemHeldEvent| {
        event.cancelled = true;
    });
    living.set_active_hand(Hand::Right, bread, 1000);
    test_packets(&client).await;
    client.select_hotbar_slot(&server, &player, 1, 0);
    assert_eq!((slot(), uses()), (0, true));
    let back = CPlayerHotbar {
        selected_slot: VarUInt(0),
        container_id: 0,
        should_select_slot: true,
    };
    let mut expected = Vec::new();
    back.write_packet(&mut expected)?;
    let packets = test_packets(&client).await;
    assert!(packets.iter().any(|packet| packet.ends_with(&expected)));
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_refused_block_goes_away_for_bedrock_players() -> Result<(), Box<dyn std::error::Error>> {
    let server = TestServer::new();
    let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
    let place = BlockPos::new(8, 80, 8);
    let chunk = ChunkData::empty_sync(0, 0);
    let chunks = &world.level.loaded_chunks;
    chunks.insert(place.chunk_position(), chunk);
    let stone = Block::STONE.default_state.id;
    world.set_block_state(&place, stone, BlockFlags::FORCE_STATE);
    server
        .plugin_manager
        .register_blocking(Arc::new(NoBlocks), EventPriority::Normal, None);
    let client = test_client(&server).await?;
    let player = bedrock_player(&client, &world);
    player.set_client_loaded(true);
    player.permission_lvl.store(PermissionLvl::Four);
    let near = place.to_centered_f64().add_raw(2.0, 0.0, 0.0);
    player.get_entity().set_pos(near);
    player
        .inventory()
        .set_held_item(ItemStack::new(5, &Item::DIRT));
    test_packets(&client).await;

    client.handle_inventory_action(&player, click(place));
    assert!(world.get_block_state(&place.up()).is_air());
    assert_eq!(player.inventory().held_item().item_count, 5);
    let air = Block::AIR.default_state.id;
    let update = CUpdateBlock::new(place.up(), BlockState::to_be_network_id(air));
    let mut expected = Vec::new();
    update.write_packet(&mut expected)?;
    let packets = test_packets(&client).await;
    let told = packets.iter().any(|packet| packet.ends_with(&expected));
    assert!(told, "the client still shows the block");
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn mods_combine_the_stacks_of_bedrock_players() -> Result<(), Box<dyn std::error::Error>> {
    use crate::entity::ai::test_support::server_with_mods;
    use crate::mods::Answer;
    use crate::mods::questions::{
        STACKING,
        tests::{Answers, bytes},
    };
    use pumpkin_inventory::{Inventory, screen_handler::ScreenHandler};
    use pumpkin_protocol::bedrock::network_item::{ContainerName, FullContainerName};
    use pumpkin_protocol::bedrock::server::item_stack_request::{
        ItemStackRequest, ItemStackRequestAction, ItemStackRequestSlotInfo, SItemStackRequest,
    };

    let combined = (ItemStack::new(1, &Item::TORCH), ItemStack::EMPTY.clone());
    let mods = Arc::new(Answers {
        answers: vec![(STACKING, Answer::Usual, bytes(&combined))],
        news: std::sync::Mutex::default(),
    });
    let folder = tempfile::tempdir()?;
    let server = server_with_mods(&folder, mods).await?;
    let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
    let client = test_client(&server).await?;
    let player = bedrock_player(&client, &world);
    let place = |container_name, slot_id| ItemStackRequestSlotInfo {
        container_name: FullContainerName {
            container_name,
            dynamic_id: None,
        },
        slot_id,
        stack_id: 0,
    };
    let cursor = || place(ContainerName::Cursor, 0);
    let slot = |id| place(ContainerName::HotBar, id);
    let put = |count| ItemStackRequestAction::Place {
        count,
        source: cursor(),
        destination: slot(1),
    };
    for (name, held, from, action) in [
        ("left", 3, 0, put(3)),
        ("right", 3, 0, put(1)),
        (
            "take",
            3,
            0,
            ItemStackRequestAction::Take {
                count: 1,
                source: slot(1),
                destination: cursor(),
            },
        ),
        (
            "swap",
            3,
            0,
            ItemStackRequestAction::Swap {
                slot1: cursor(),
                slot2: slot(1),
            },
        ),
        (
            "slot to slot",
            0,
            3,
            ItemStackRequestAction::Place {
                count: 3,
                source: slot(0),
                destination: slot(1),
            },
        ),
    ] {
        let stick = |count| ItemStack::new(count, &Item::STICK);
        let or_none = |count| match count {
            0 => ItemStack::EMPTY.clone(),
            count => stick(count),
        };
        player.inventory().set_stack(0, or_none(from));
        player
            .inventory()
            .set_stack(1, ItemStack::new(1, &Item::COAL));
        let menu = player.player_screen_handler.clone();
        let hand = menu
            .lock()
            .map_err(|_| "lock")?
            .get_behaviour()
            .cursor_stack
            .clone();
        *hand.lock().map_err(|_| "lock")? = or_none(held);
        let request = ItemStackRequest {
            request_id: VarInt(-1),
            actions: vec![action],
            filter_strings: Vec::new(),
            filter_cause: 0,
        };
        let requests = vec![request];
        client.handle_item_stack_request(&player, SItemStackRequest { requests });
        assert_eq!(player.inventory().get_stack(1).item, &Item::TORCH, "{name}");
        assert!(player.inventory().get_stack(0).is_empty(), "{name}");
        assert!(hand.lock().map_err(|_| "lock")?.is_empty(), "{name}");
    }
    server.shutdown().await;
    Ok(())
}
