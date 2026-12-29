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

/// A player of each kind, and what they click a block with.
type Clicker = (Arc<Player>, Box<dyn Fn(BlockPos) -> Result<(), String>>);

fn both_kinds(
    server: &Arc<Server>,
    world: &Arc<World>,
    client: &Arc<BedrockClient>,
) -> Result<([Clicker; 2], tokio::io::DuplexStream), Box<dyn std::error::Error>> {
    use pumpkin_protocol::java::server::play::SUseItemOn;

    let (java, peer) =
        crate::entity::ai::test_support::java_sound_recipient(server, world, "Java")?;
    let bedrock = bedrock_player(client, world);
    for player in [&java, &bedrock] {
        player.set_client_loaded(true);
        player.permission_lvl.store(PermissionLvl::Four);
        player.gamemode.store(GameMode::Survival);
    }
    let (player, server) = (java.clone(), server.clone());
    let java_click = move |position| {
        let usage = SUseItemOn {
            hand: VarInt(0),
            position,
            face: VarInt(1),
            cursor_pos: Vector3::new(0.5, 1.0, 0.5),
            inside_block: false,
            is_against_world_border: false,
            sequence: VarInt(1),
        };
        let client = player.client.java().ok_or("no Java client")?;
        let done = client.handle_use_item_on(&player, &usage, &server);
        done.map_err(|_| "the click was refused".to_owned())
    };
    let (player, client) = (bedrock.clone(), client.clone());
    let bedrock_click = move |position| {
        client.handle_inventory_action(&player, click(position));
        Ok(())
    };
    let clickers: [Clicker; 2] = [
        (java, Box::new(java_click)),
        (bedrock, Box::new(bedrock_click)),
    ];
    Ok((clickers, peer))
}

/// The wrench acts before the block does, and the seed plants the crop of its mod.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_wrench_and_a_seed_of_mods_work_for_both_kinds_of_players()
-> Result<(), Box<dyn std::error::Error>> {
    use crate::block::mod_block::tests::add_test_blocks;
    use crate::entity::ai::test_support::server_with_mods;
    use crate::mods::{fields::Value, hooks::tests::HookMods};
    use std::sync::atomic::AtomicU8;

    add_test_blocks();
    let answer = Arc::new(AtomicU8::new(0));
    let asked = Arc::new(AtomicUsize::new(0));
    let (says, counts) = (answer.clone(), asked.clone());
    let mods = HookMods(Box::new(move |name, data| {
        if name != "test:wrench" || !data.windows(9).any(|part| part == b"use_first") {
            return Vec::new();
        }
        counts.fetch_add(1, Relaxed);
        let mut reply = vec![says.load(Relaxed)];
        // Each use of the wrench takes one of them.
        if reply == [1] {
            let left = Item::from_registry_key("test:wrench").map(|item| ItemStack::new(2, item));
            left.unwrap_or_else(|| ItemStack::EMPTY.clone())
                .write(&mut reply);
        }
        reply
    }));
    let folder = tempfile::tempdir()?;
    let server = server_with_mods(&folder, Arc::new(mods)).await?;
    let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
    let place = BlockPos::new(8, 80, 8);
    let chunks = &world.level.loaded_chunks;
    chunks.insert(place.chunk_position(), ChunkData::empty_sync(0, 0));
    let client = test_client(&server).await?;
    let (clickers, _peer) = both_kinds(&server, &world, &client)?;
    let set = |place: &BlockPos, block: &Block| {
        world.set_block_state(place, block.default_state.id, BlockFlags::FORCE_STATE);
    };
    let wrench = Item::from_registry_key("test:wrench").ok_or("no wrench")?;
    let seeds = Item::from_registry_key("test:rye_seeds").ok_or("no seeds")?;
    let rye = Block::from_name("test:rye").ok_or("no rye")?;
    for (player, click) in &clickers {
        let near = place.to_centered_f64().add_raw(1.5, 0.0, 0.0);
        player.get_entity().set_pos(near);
        let count = || player.inventory().held_item().item_count;
        // Done, refused, and nothing to say.
        for (says, left, flips) in [(1, 2, false), (2, 3, false), (0, 3, true)] {
            set(&place.down(), &Block::STONE);
            set(&place, &Block::LEVER);
            player.inventory().set_held_item(ItemStack::new(3, wrench));
            answer.store(says, Relaxed);
            click(place)?;
            let lever = Block::LEVER.default_state.id;
            assert_eq!(world.get_block_state_id(&place) != lever, flips, "{says}");
            assert_eq!(count(), left, "{says}");
            assert_eq!(asked.swap(0, Relaxed), 1, "{says}");
        }

        set(&place.down(), &Block::FARMLAND);
        set(&place, &Block::AIR);
        world.set_sky_light_level(&place, 15);
        player.inventory().set_held_item(ItemStack::new(3, seeds));
        click(place.down())?;
        assert_eq!(world.get_block_state_id(&place), rye.default_state.id);
        assert_eq!(count(), 2);

        // A lever is switched, and only sneaking with an item goes past it.
        set(&place.down(), &Block::STONE);
        for (sneaks, stack, flips) in [
            (false, ItemStack::new(3, &Item::DIRT), true),
            (true, ItemStack::new(3, &Item::DIRT), false),
            (true, ItemStack::EMPTY.clone(), true),
        ] {
            set(&place.up(), &Block::AIR);
            set(&place, &Block::LEVER);
            player.inventory().set_held_item(stack.clone());
            player.get_entity().sneaking.store(sneaks, Relaxed);
            click(place)?;
            let now = world.get_block_state_id(&place);
            assert_eq!(now != Block::LEVER.default_state.id, flips, "{sneaks}");
            let placed = !world.get_block_state(&place.up()).is_air();
            assert_eq!(placed, sneaks && !stack.is_empty());
        }
        player.get_entity().sneaking.store(false, Relaxed);
        set(&place, &Block::AIR);
        set(&place.up(), &Block::AIR);
    }
    server.shutdown().await;
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn bedrock_players_place_boats_on_grass_and_water() -> Result<(), Box<dyn std::error::Error>>
{
    use pumpkin_data::entity::EntityType;

    crate::entity::missing::tests::add_test_mobs();
    crate::stores::moves::tests::add_test_items();
    let raft = Item::from_registry_key("test:raft").ok_or("no raft")?;
    let raft_kind = EntityType::from_name("caves:raft").ok_or("no raft")?;
    let server = TestServer::new();
    let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
    let chunks = &world.level.loaded_chunks;
    chunks.insert(BlockPos::ZERO.chunk_position(), ChunkData::empty_sync(0, 0));
    let client = test_client(&server).await?;
    let player = bedrock_player(&client, &world);
    player.set_client_loaded(true);
    player.get_entity().set_pos(Vector3::new(8.5, 81.0, 5.5));
    // It looks at the floor about two blocks ahead.
    player.get_entity().set_rotation(0.0, 40.0);
    let target = BlockPos::new(8, 80, 7);
    for (floor, height) in [
        (&Block::GRASS_BLOCK, 81.0),
        (&Block::WATER, 80.0 + 8.0 / 9.0),
    ] {
        for x in 3..14 {
            for z in 3..14 {
                let place = BlockPos::new(x, 80, z);
                let stone = Block::STONE.default_state.id;
                world.set_block_state(&place.down(), stone, BlockFlags::FORCE_STATE);
                // The player stands on something hard.
                let block = if z < 6 { &Block::STONE } else { floor };
                world.set_block_state(&place, block.default_state.id, BlockFlags::FORCE_STATE);
            }
        }
        // Clients click the block or, as water has nothing to click, the block below it or the air.
        let clicks = || {
            if floor != &Block::WATER {
                return vec![click(target)];
            }
            let mut air = click(target);
            if let TransactionData::UseItem(data) = &mut air.transaction_data {
                data.action_type = VarInt(1);
            }
            vec![click(target.down()), air]
        };
        let kinds = [(&Item::OAK_BOAT, &EntityType::OAK_BOAT), (raft, raft_kind)];
        for (item, kind) in kinds {
            for transaction in clicks() {
                player.inventory().set_held_item(ItemStack::new(1, item));
                client.handle_inventory_action(&player, transaction);
                let entities = world.entities.load();
                let mut boats = entities
                    .iter()
                    .filter(|entity| entity.get_entity().entity_type == kind);
                let boat = boats.next().ok_or("no boat")?.clone();
                assert!(boats.next().is_none());
                let at = boat.get_entity().pos.load();
                assert!((at.y - height).abs() < 1e-6 && at.z > 6.0, "{at:?}");
                assert!(player.inventory().held_item().is_empty());
                boat.get_entity().remove();
            }
        }
    }
    Ok(())
}

/// Bedrock clients do not know the keys of Java advancements, or those of mods.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn bedrock_players_read_the_names_of_advancements() -> Result<(), Box<dyn std::error::Error>>
{
    use pumpkin_data::Advancement;
    use pumpkin_data::advancement_data::AdvancementDisplay;
    use pumpkin_util::identifier::Identifier;
    use pumpkin_util::text::TextComponent;
    use pumpkin_util::translation::{Locale, add_translation};

    let server = TestServer::new();
    let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
    let client = test_client(&server).await?;
    let player = bedrock_player(&client, &world);
    player.set_client_loaded(true);
    world.add_player(&player)?;
    let lock = || player.advancements.lock().map_err(|_| "lock");
    lock()?.set_player(&player);

    // This is what the server does with the language file of a mod.
    let title = "advancements.clicks.first.title";
    let text = "A First Click".to_owned();
    add_translation("minecraft".to_owned(), title.to_owned(), text, Locale::EnUs);
    let example = Advancement::STORY_MINE_STONE;
    let display = example.display.ok_or("no display")?;
    let own = |name, title: TextComponent| {
        let display = AdvancementDisplay {
            own_texts: Some((title, TextComponent::text(""))),
            ..display.clone()
        };
        let own = Advancement {
            id: Identifier::from_static("clicks", name),
            parent: None,
            display: Some(Box::leak(Box::new(display))),
            ..*example
        };
        &*Box::leak(Box::new(own))
    };
    let of_mod = [
        own("first", TextComponent::translate(title, [])),
        own("plain", TextComponent::text("In Plain Text")),
    ];
    let vanilla = Advancement::get_advancements_list();
    let mut told = 0;
    for advancement in vanilla.into_iter().chain(of_mod) {
        let Some(display) = advancement.display else {
            continue;
        };
        test_packets(&client).await;
        for criterion in advancement.criteria {
            player.trigger_advancement_criterion(advancement, criterion);
        }
        // The answer of `/advancement grant` names it too.
        player.send_system_message(&TextComponent::translate(
            pumpkin_data::translation::java::COMMANDS_ADVANCEMENT_GRANT_ONE_TO_ONE_SUCCESS,
            [advancement.name(), TextComponent::text("Clicker")],
        ));
        let sent = test_packets(&client).await.concat();
        let sent = String::from_utf8_lossy(&sent);
        for raw in ["advancements.", "commands.advancement"] {
            assert!(!sent.contains(raw), "{}: {sent}", advancement.id);
        }
        let name = advancement.name().0.to_bedrock_legacy(Locale::EnUs);
        assert!(name.len() > 2 && sent.contains(&name), "{}", advancement.id);
        let announced = sent.contains("chat.type.achievement");
        assert_eq!(announced, display.announce_to_chat, "{}", advancement.id);
        told += u32::from(announced);
    }
    assert!(told > 100, "{told}");
    Ok(())
}
