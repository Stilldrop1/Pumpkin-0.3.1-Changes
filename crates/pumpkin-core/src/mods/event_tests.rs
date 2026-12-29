//! What happens in the game is told to a mod once, its answer counts, and without mods nothing
//! changes.
use std::net::{Ipv4Addr, SocketAddr};
use std::sync::{Arc, Mutex, PoisonError, Weak, atomic::Ordering::Relaxed};

use pumpkin_data::data_component_impl::DeathProtectionImpl;
use pumpkin_data::item_stack::ItemStack;
use pumpkin_data::packet::CURRENT_MC_VERSION;
use pumpkin_data::statistic::StatisticCategory;
use pumpkin_data::{
    Block, damage::DamageType, dimension::Dimension, entity::EntityType, item::Item,
};
use pumpkin_inventory::inventory::{Inventory, SimpleInventory};
use pumpkin_inventory::merchant::merchant_screen_handler::MerchantScreenHandler;
use pumpkin_inventory::screen_handler::ScreenHandler;
use pumpkin_protocol::RawPacket;
use pumpkin_protocol::codec::var_int::VarInt;
use pumpkin_protocol::java::client::play::{CDisguisedChatMessage, CKeepAlive, MerchantOffer};
use pumpkin_protocol::java::packet_decoder::TCPNetworkDecoder;
use pumpkin_protocol::java::server::play::{
    SChatMessage, SClientInformationPlay, SCustomClickAction, SInteract, SlotActionType,
};
use pumpkin_protocol::packet::MultiVersionJavaPacket;
use pumpkin_util::GameMode;
use pumpkin_util::math::{position::BlockPos, vector3::Vector3};
use pumpkin_world::chunk::ChunkData;
use pumpkin_world::world::BlockFlags;
use tokio::io::{BufReader, DuplexStream};

use super::tests::NO_NEEDS;
use super::{Answer, ModPack, Mods, clients::ClientNeeds, commands::ModCommand};
use crate::block::blocks::ender_chest::EnderChestScreenFactory;
use crate::entity::ai::test_support::{
    java_sound_recipient, read_java_packets_through_marker, server, server_with_mods,
    server_with_nether,
};
use crate::entity::combat::sweep_attack;
use crate::entity::lightning::LightningBoltEntity;
use crate::entity::mob::conversion::{ConversionParams, convert_to};
use crate::entity::mob::creeper::CreeperEntity;
use crate::entity::mob::cube_mob::split_on_removal;
use crate::entity::player::Player;
use crate::entity::r#type::from_type;
use crate::entity::{Entity, EntityBase};
use crate::item::ItemBehaviour;
use crate::item::items::fishing_rod::FishingRodItem;
use crate::net::verify_login;
use crate::plugin::api::events::entity::entity_target::TargetReason;
use crate::server::Server;
use crate::stores::moves::tests::add_test_items;
use crate::world::World;
use crate::world::chunks::chunker::update_position;

type TestResult = Result<(), Box<dyn std::error::Error>>;

/// Listens to one thing and always gives the same answer.
struct Listener {
    event: &'static str,
    answer: Answer,
    heard: Mutex<u32>,
}

impl Listener {
    fn hear(&self) {
        *self.heard.lock().unwrap_or_else(PoisonError::into_inner) += 1;
    }
}

impl Mods for Listener {
    fn data_packs(&self) -> Vec<ModPack> {
        Vec::new()
    }
    fn client_needs(&self) -> &ClientNeeds {
        &NO_NEEDS
    }
    fn connect(&self, _server: Weak<Server>) {}
    fn tick(&self, _time: i64) {}
    fn commands(&self) -> Vec<ModCommand> {
        Vec::new()
    }
    fn run_command(&self, _name: &str, _data: &[u8]) -> Option<Vec<u8>> {
        None
    }
    fn run_hook(&self, _name: &str, _data: &[u8]) -> Option<Vec<u8>> {
        None
    }
    fn listens(&self, event: &str) -> bool {
        event == self.event
    }
    fn notify(&self, event: &str, _data: &[u8]) {
        assert_eq!(event, self.event);
        self.hear();
    }
    fn ask(&self, event: &str, data: Vec<u8>, _valid: &dyn Fn(&[u8]) -> bool) -> (Answer, Vec<u8>) {
        assert_eq!(event, self.event);
        self.hear();
        (self.answer, data)
    }
}

const PLACE: Vector3<f64> = Vector3::new(8.5, 64.0, 8.5);

struct Stage {
    server: Arc<Server>,
    world: Arc<World>,
    player: Arc<Player>,
    /// What the client gets.
    packets: tokio::sync::Mutex<TCPNetworkDecoder<BufReader<DuplexStream>>>,
}

impl Stage {
    fn make(&self, kind: &'static EntityType) -> Arc<dyn EntityBase> {
        let entity = from_type(kind, PLACE, &self.world, uuid::Uuid::new_v4());
        assert!(self.world.add_entity_silent(entity.clone()));
        entity
    }

    fn count(&self, kind: &EntityType) -> usize {
        let entities = self.world.entities.load();
        let kinds = entities.iter().map(|entity| entity.get_entity());
        kinds
            .filter(|entity| entity.entity_type == kind && !entity.is_removed())
            .count()
    }
}

/// Runs `action` without mods, with a mod that lets it happen and with one that does not.
/// `action` returns whether it happened.
async fn check(event: &'static str, action: impl Fn(&Stage) -> bool) -> TestResult {
    check_async(event, async |stage: &Stage| action(stage)).await
}

/// [`check`] for what takes a while.
async fn check_async(event: &'static str, action: impl AsyncFn(&Stage) -> bool) -> TestResult {
    for answer in [None, Some(Answer::Usual), Some(Answer::No)] {
        let folder = tempfile::tempdir()?;
        let listener = answer.map(|answer| {
            Arc::new(Listener {
                event,
                answer,
                heard: Mutex::new(0),
            })
        });
        let server = match &listener {
            _ if event == "pumpkin:player_change_world" => {
                let mods = listener.clone().map(|listener| listener as Arc<dyn Mods>);
                server_with_nether(&folder, mods).await?
            }
            Some(listener) => server_with_mods(&folder, listener.clone()).await?,
            None => server(&folder).await?,
        };
        let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
        let chunk = BlockPos::floored_v(PLACE).chunk_position();
        world
            .level
            .loaded_chunks
            .insert(chunk, ChunkData::empty_sync(chunk.x, chunk.y));
        let (player, peer) = java_sound_recipient(&server, &world, "Acting")?;
        player.set_client_loaded(true);
        player.living_entity.entity.pos.store(PLACE);
        let stage = Stage {
            server: server.clone(),
            world,
            player,
            packets: tokio::sync::Mutex::new(TCPNetworkDecoder::new(BufReader::new(peer))),
        };
        let heard = || {
            let listener = listener.as_ref();
            listener.map(|own| *own.heard.lock().unwrap_or_else(PoisonError::into_inner))
        };
        let before = heard();
        let happened = action(&stage).await;
        assert_eq!(happened, answer != Some(Answer::No), "{event} {answer:?}");
        let new = heard().zip(before).map(|(now, before)| now - before);
        assert_eq!(new, answer.map(|_| 1), "{event}");
        stage.player.remove().await;
        server.shutdown().await;
    }
    Ok(())
}

/// The Nether with a chunk to stand in.
fn other_world(server: &Arc<Server>) -> Arc<World> {
    let worlds = server.worlds.load();
    let nether = worlds
        .iter()
        .find(|world| world.dimension == Dimension::THE_NETHER);
    let nether = nether.cloned().expect("a Nether");
    let chunk = BlockPos::floored_v(PLACE).chunk_position();
    let chunks = &nether.level.loaded_chunks;
    chunks.insert(chunk, ChunkData::empty_sync(chunk.x, chunk.y));
    nether
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn mods_decide_who_gets_in_and_goes_away() -> TestResult {
    check_async("pumpkin:async_player_pre_login", async |stage: &Stage| {
        let address = SocketAddr::from((Ipv4Addr::LOCALHOST, 0));
        verify_login(&stage.player.gameprofile, &address, &stage.server, 20)
            .await
            .is_ok()
    })
    .await?;
    check_async("pumpkin:player_change_world", async |stage: &Stage| {
        let (nether, id) = (other_world(&stage.server), stage.player.gameprofile.id);
        let place = PLACE.add_raw(0.0, 20.0, 0.0);
        let player = stage.player.clone();
        player
            .teleport_world(nether.clone(), place, None, None)
            .await;
        let gone = nether.get_player_by_uuid(id).is_some();
        assert_eq!(gone, stage.world.get_player_by_uuid(id).is_none());
        gone
    })
    .await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn mods_decide_whom_mobs_attack() -> TestResult {
    for kind in [
        &EntityType::ZOMBIE,
        &EntityType::PIGLIN,
        &EntityType::PIGLIN_BRUTE,
        &EntityType::WARDEN,
        &EntityType::BREEZE,
        &EntityType::CREAKING,
    ] {
        check("pumpkin:entity_target", |stage| {
            let mob = stage.make(kind);
            let mob = mob.get_mob().expect("a mob");
            // Some only get their brain when they tick. They must not find the player by themselves.
            let place = &stage.player.living_entity.entity.pos;
            place.store(PLACE.add_raw(500.0, 0.0, 0.0));
            mob.get_mob_entity().tick_brain(mob);
            place.store(PLACE);
            let target: Arc<dyn EntityBase> = stage.player.clone();
            mob.set_mob_target(Some(target), TargetReason::ClosestPlayer);
            mob.get_mob_entity().get_target().is_some()
        })
        .await
        .map_err(|error| format!("{}: {error}", kind.resource_name))?;
    }
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn mods_decide_who_gets_a_second_life() -> TestResult {
    add_test_items();
    check("pumpkin:entity_resurrect", |stage| {
        let item = Item::from_registry_key("test:bound").expect("an item");
        let mut charm = ItemStack::new(1, item);
        charm.set_data_component(DeathProtectionImpl::EMPTY);
        let player = &stage.player;
        player.inventory().set_held_item(charm);
        player.damage(player.as_ref(), 1000.0, DamageType::MOB_ATTACK);
        let lives = player.living_entity.health.load() > 0.0;
        // Who dies drops it.
        assert!(player.inventory().held_item().is_empty());
        lives
    })
    .await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn mods_decide_what_is_said_and_heard() -> TestResult {
    check_async("pumpkin:player_chat", async |stage: &Stage| {
        let java = stage.player.client.java().expect("a Java client");
        let packet = SChatMessage {
            message: "hello",
            timestamp: 0,
            salt: 0,
            signature: None,
            message_count: VarInt(0),
            acknowledged: &[],
            checksum: 0,
        };
        java.handle_chat_message(&stage.server, &stage.player, packet)
            .await;
        stage.player.try_send_client_packet(&CKeepAlive::new(1));
        let mut packets = stage.packets.lock().await;
        let read = read_java_packets_through_marker(&mut packets, CURRENT_MC_VERSION, 1).await;
        let id = CDisguisedChatMessage::to_id(CURRENT_MC_VERSION);
        read.expect("packets").iter().any(|packet| packet.id == id)
    })
    .await?;
    check("pumpkin:generic_game", |stage| {
        let sensor = BlockPos::floored_v(PLACE);
        let state = Block::SCULK_SENSOR.default_state.id;
        let world = &stage.world;
        world.set_block_state(&sensor, state, BlockFlags::NOTIFY_ALL);
        world.emit_game_event("block_place", PLACE.add_raw(2.0, 0.0, 0.0));
        let saved = world.get_block_entity_nbt(&sensor);
        let heard = saved.and_then(|saved| {
            let selector = saved.get_compound("listener")?.get_compound("selector")?;
            selector.get_compound("event").cloned()
        });
        heard.is_some()
    })
    .await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn mods_hear_once_of_a_trade() -> TestResult {
    let folder = tempfile::tempdir()?;
    let listener = Arc::new(Listener {
        event: "pumpkin:result_taken",
        answer: Answer::Usual,
        heard: Mutex::new(0),
    });
    let server = server_with_mods(&folder, listener.clone()).await?;
    let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
    let (player, _peer) = java_sound_recipient(&server, &world, "Buyer")?;
    let table = Arc::new(SimpleInventory::new(3));
    let offer = MerchantOffer {
        base_cost_a: ItemStack::new(9, &Item::EMERALD).into(),
        output: ItemStack::new(1, &Item::BOOKSHELF).into(),
        cost_b: None,
        reward_exp: true,
        uses: 0,
        max_uses: 12,
        xp: 1,
        special_price: 0,
        price_multiplier: 0.05,
        demand: 0,
    };
    let mut menu = MerchantScreenHandler::new(1, player.inventory(), table.clone(), vec![offer]);
    let heard = || {
        *listener
            .heard
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    };
    player
        .inventory()
        .set_stack(0, ItemStack::new(9, &Item::EMERALD));
    // Choosing it is not yet a trade.
    menu.set_selected_offer(0);
    assert_eq!(
        (heard(), table.get_stack(2).item.id),
        (0, Item::BOOKSHELF.id)
    );
    menu.on_slot_click(2, 0, SlotActionType::Pickup, player.as_ref());
    assert_eq!((heard(), menu.offers[0].uses), (1, 1));
    server.shutdown().await;
    Ok(())
}

/// Whether the cow sits on the boat.
fn mount(stage: &Stage) -> (bool, Arc<dyn EntityBase>, i32) {
    let (boat, cow) = (
        stage.make(&EntityType::OAK_BOAT),
        stage.make(&EntityType::COW),
    );
    let done = boat.get_entity().add_passenger(boat.clone(), cow.clone());
    let id = cow.get_entity().entity_id;
    assert_eq!(done, boat.get_entity().has_passenger(id));
    (done, boat, id)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn mods_decide_who_rides() -> TestResult {
    check("pumpkin:entity_mount", |stage| mount(stage).0).await?;
    check("pumpkin:entity_dismount", |stage| {
        let (mounted, boat, id) = mount(stage);
        assert!(mounted);
        let left = boat.get_entity().remove_passenger(id);
        assert_eq!(left, !boat.get_entity().has_passenger(id));
        left
    })
    .await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn mods_decide_what_happens_to_mobs() -> TestResult {
    check("pumpkin:entity_transform", |stage| {
        let hoglin = stage.make(&EntityType::HOGLIN);
        let params = ConversionParams::single(true, true);
        if let Some(mob) = hoglin.get_mob() {
            convert_to(mob, &EntityType::ZOGLIN, params, |_| {});
        }
        let turned = hoglin.get_entity().is_removed();
        assert_eq!(stage.count(&EntityType::ZOGLIN), usize::from(turned));
        turned
    })
    .await?;
    check("pumpkin:entity_explode", |stage| {
        let next = BlockPos::floored_v(PLACE.add_raw(1.0, 0.0, 0.0));
        let dirt = Block::DIRT.default_state.id;
        stage
            .world
            .set_block_state(&next, dirt, BlockFlags::FORCE_STATE);
        let creeper = stage.make(&EntityType::CREEPER);
        if let Some(creeper) = creeper.cast_any().downcast_ref::<CreeperEntity>() {
            creeper.explode();
        }
        stage.world.get_block_state(&next).is_air()
    })
    .await?;
    check("pumpkin:entity_tame", |stage| {
        let wolf = stage.make(&EntityType::WOLF);
        wolf.get_mob()
            .is_some_and(|wolf| wolf.approve_taming(&stage.player))
    })
    .await?;
    check("pumpkin:entity_breed", |stage| {
        let cow = stage.make(&EntityType::COW);
        let experience = cow.get_mob().and_then(|cow| cow.approve_breeding(1, 2, 3));
        assert!(experience.is_none_or(|experience| experience == 3));
        experience.is_some()
    })
    .await?;
    check("pumpkin:slime_split", |stage| {
        let slime = stage.make(&EntityType::SLIME);
        let cube = slime.get_mob().and_then(|slime| slime.as_cube_mob());
        let Some(cube) = cube else {
            return false;
        };
        cube.set_size(4, true);
        cube.get_mob_entity().living_entity.health.store(0.0);
        let before = stage.count(&EntityType::SLIME);
        split_on_removal(cube);
        stage.count(&EntityType::SLIME) > before
    })
    .await?;
    check("pumpkin:lightning_striking", |stage| {
        let cow = stage.make(&EntityType::COW);
        let entity = Entity::new(stage.world.clone(), PLACE, &EntityType::LIGHTNING_BOLT);
        // The player next to it would be asked about too.
        let player = &stage.player.living_entity.entity;
        player.pos.store(Vector3::new(200.0, 64.0, 200.0));
        player.set_pos(Vector3::new(200.0, 64.0, 200.0));
        let bolt: Arc<dyn EntityBase> = Arc::new(LightningBoltEntity::new(entity));
        bolt.tick(bolt.as_ref(), &stage.server);
        cow.get_entity().fire_ticks.load(Relaxed) > 0
    })
    .await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn mods_decide_about_the_world() -> TestResult {
    check("pumpkin:entity_teleport", |stage| {
        let cow = stage.make(&EntityType::COW);
        let place = Vector3::new(9.5, 65.0, 9.5);
        cow.get_entity().fire_teleport_event(place) == Some(place)
    })
    .await?;
    check("pumpkin:time_skip", |stage| stage.world.may_skip_time(500)).await?;
    check("pumpkin:spawner_running", |stage| {
        let village = BlockPos::floored_v(PLACE);
        crate::world::spawner::may_run(&stage.world, "village_siege", village)
    })
    .await?;
    check("pumpkin:block_form", |stage| {
        let (world, pos) = (&stage.world, BlockPos::floored_v(PLACE));
        let lava = Block::LAVA.default_state.id;
        world.set_block_state(&pos, lava, BlockFlags::empty());
        let formed = &Block::OBSIDIAN;
        let left = crate::block::fluid::form_from_fluid(world, &pos, &Block::LAVA, formed);
        assert_eq!(left.is_none(), world.get_block(&pos) == formed);
        left.is_none()
    })
    .await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn mods_decide_what_players_do() -> TestResult {
    check("pumpkin:player_swap_hand_items", |stage| {
        let inventory = stage.player.inventory();
        inventory.set_stack(0, ItemStack::new(1, &Item::STICK));
        stage.player.swap_item();
        inventory.off_hand_item().item == &Item::STICK
    })
    .await?;
    check("pumpkin:player_gamemode_change", |stage| {
        let changed = stage.player.set_gamemode(GameMode::Creative);
        assert_eq!(changed, stage.player.gamemode.load() == GameMode::Creative);
        changed
    })
    .await?;
    check("pumpkin:player_item_held", |stage| {
        stage.player.change_selected_slot(&stage.server, 3);
        stage.player.inventory().get_selected_slot() == 3
    })
    .await?;
    check("pumpkin:player_fish", |stage| {
        let rod = ItemStack::new(1, &Item::FISHING_ROD);
        stage.player.inventory().set_stack(0, rod);
        FishingRodItem.normal_use(&Item::FISHING_ROD, &stage.player);
        stage.count(&EntityType::FISHING_BOBBER) == 1
    })
    .await?;
    check("pumpkin:player_statistic_increment", |stage| {
        let kind = StatisticCategory::Used;
        let stick = i32::from(Item::STICK.id);
        stage.player.increment_stat(kind, stick, 2);
        stage.player.get_stat(kind, stick) == 2
    })
    .await?;
    check("pumpkin:sweeping", |stage| {
        let (hit, near) = (stage.make(&EntityType::COW), stage.make(&EntityType::COW));
        let health = || near.get_living_entity().map(|own| own.health.load());
        let before = health();
        let sword = ItemStack::new(1, &Item::IRON_SWORD);
        let kind = DamageType::PLAYER_ATTACK;
        sweep_attack(&stage.player, hit.as_ref(), 6.0, &sword, kind, 1.0, false);
        health() < before
    })
    .await?;
    check("pumpkin:inventory_open", |stage| {
        let inventory = stage.player.ender_chest_inventory().clone();
        let menu = EnderChestScreenFactory {
            inventory,
            tracker: None,
        };
        stage.player.open_handled_screen(&menu, None).is_some()
    })
    .await?;
    check("pumpkin:player_interact_entity", |stage| {
        let cow = stage.make(&EntityType::COW);
        let inventory = stage.player.inventory();
        inventory.set_stack(0, ItemStack::new(1, &Item::BUCKET));
        stage.player.set_client_loaded(true);
        let packet = SInteract {
            entity_id: VarInt(cow.get_entity().entity_id),
            r#type: VarInt(0),
            target_position: Some(Vector3::new(0.0, 0.5, 0.0)),
            hand: Some(VarInt(0)),
            sneaking: false,
        };
        if let Some(client) = stage.player.client.java() {
            client.handle_interact(&stage.player, &packet, &stage.server);
        }
        inventory.held_item().item == &Item::MILK_BUCKET
    })
    .await
}

/// Only the client that got a chunk drops it, and a mod hears of both once.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn mods_hear_which_chunks_a_client_has() -> TestResult {
    for event in ["pumpkin:chunk_shown", "pumpkin:chunk_hidden"] {
        let folder = tempfile::tempdir()?;
        let listener = Arc::new(Listener {
            event,
            answer: Answer::Usual,
            heard: Mutex::new(0),
        });
        let server = server_with_mods(&folder, listener.clone()).await?;
        let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
        let (player, _peer) = java_sound_recipient(&server, &world, "Looking")?;
        let heard = || {
            *listener
                .heard
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
        };
        update_position(&player);
        let place = player.living_entity.entity.chunk_pos.load();
        let sender = player.chunk_sender.lock();
        sender.map_err(|_| "lock")?.mark_sent_out_of_band(place);
        assert_eq!(heard(), 0, "{event}");
        if event == "pumpkin:chunk_shown" {
            player.pair_entities_in_chunks(&world, &[place]);
        } else {
            let far = Vector3::new(16.0 * 500.0, 64.0, 0.0);
            player.living_entity.entity.set_pos(far);
            update_position(&player);
        }
        assert_eq!(heard(), 1, "{event}");
        server.shutdown().await;
    }
    Ok(())
}

/// These only tell what happened.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn mods_hear_of_players_that_come_change_and_leave() -> TestResult {
    for event in [
        "pumpkin:player_join",
        "pumpkin:player_leave",
        "pumpkin:player_respawn",
        "pumpkin:client_settings",
        "pumpkin:inventory_close",
        "pumpkin:player_changed_world",
        "pumpkin:dialog_click_action",
    ] {
        let folder = tempfile::tempdir()?;
        let listener = Arc::new(Listener {
            event,
            answer: Answer::Usual,
            heard: Mutex::new(0),
        });
        let server = if event == "pumpkin:player_changed_world" {
            server_with_nether(&folder, Some(listener.clone())).await?
        } else {
            server_with_mods(&folder, listener.clone()).await?
        };
        let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
        let (player, _peer) = java_sound_recipient(&server, &world, "Coming")?;
        let heard = || {
            *listener
                .heard
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
        };
        assert_eq!(heard(), 0, "{event}");
        match event {
            "pumpkin:player_join" => world.announce_player_join(&player, &server).await,
            "pumpkin:player_leave" => {
                world.remove_player(&player, true).await;
            }
            "pumpkin:inventory_close" => player.close_handled_screen(),
            "pumpkin:player_respawn" => world.respawn_player(&player, false).await,
            "pumpkin:player_changed_world" => {
                let nether = other_world(&server);
                let place = PLACE.add_raw(0.0, 20.0, 0.0);
                player.teleport_world(nether, place, None, None).await;
            }
            "pumpkin:dialog_click_action" => {
                let mut payload = vec![8];
                payload.extend(b"kit:sell");
                payload.extend([1, 0]);
                let packet = RawPacket {
                    id: SCustomClickAction::to_id(CURRENT_MC_VERSION),
                    payload: payload.into(),
                };
                let client = player.client.java().ok_or("a Java client")?;
                client
                    .handle_play_packet(&player, &server, &packet)
                    .map_err(|_| "a bad packet")?;
            }
            _ => {
                let settings = SClientInformationPlay {
                    locale: "de_de",
                    view_distance: 5,
                    chat_mode: VarInt(0),
                    chat_colors: true,
                    skin_parts: 1,
                    main_hand: VarInt(0),
                    text_filtering: false,
                    server_listing: true,
                };
                let client = player.client.java().ok_or("a Java client")?;
                client.handle_client_information(&server, &player, &settings);
                assert_eq!(player.config.load().locale, "de_de");
            }
        }
        assert_eq!(heard(), 1, "{event}");
        server.shutdown().await;
    }
    Ok(())
}
