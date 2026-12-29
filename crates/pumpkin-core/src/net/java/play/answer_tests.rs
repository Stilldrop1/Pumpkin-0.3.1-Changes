//! What the server sends when a player asks, or when something changes for them.
use std::io::Cursor;
use std::sync::Arc;

use pumpkin_data::dimension::Dimension;
use pumpkin_data::enchantment::Enchantment;
use pumpkin_data::entity::EntityType;
use pumpkin_data::item::Item;
use pumpkin_data::item_stack::ItemStack;
use pumpkin_data::packet::CURRENT_MC_VERSION;
use pumpkin_data::{Block, data_component_impl::EquipmentSlot};
use pumpkin_nbt::{END_ID, Nbt, deserializer::NbtReadHelperJava};
use pumpkin_protocol::codec::var_int::VarInt;
use pumpkin_protocol::java::client::play::{
    CBlockUpdate, CCommandSuggestions, CKeepAlive, CParticle, CRemoveEntities, CSetContainerSlot,
    CSetPlayerInventory, CSoundEffect, CTagQueryResponse,
};
use pumpkin_protocol::java::packet_decoder::TCPNetworkDecoder;
use pumpkin_protocol::java::server::play::{
    SBlockEntityTagQuery, SCommandSuggestion, SEntityTagQuery,
};
use pumpkin_protocol::packet::MultiVersionJavaPacket;
use pumpkin_protocol::{RawPacket, ser::NetworkReadExt};
use pumpkin_util::math::position::BlockPos;
use pumpkin_util::{Hand, PermissionLvl};
use pumpkin_world::chunk::{ChunkData, format::LightContainer};
use pumpkin_world::world::BlockFlags;
use tokio::io::{BufReader, DuplexStream};
use uuid::Uuid;

use crate::block::entities::chest::ChestBlockEntity;
use crate::command::CommandSender;
use crate::entity::ai::test_support::{java_sound_recipient, read_java_packets_through_marker};
use crate::entity::falling::FallingEntity;
use crate::entity::mob::MobEntity;
use crate::entity::player::Player;
use crate::entity::r#type::from_type;
use crate::entity::{Entity, EntityBase};
use crate::item::ItemBehaviour;
use crate::item::items::spear::SpearItem;
use crate::server::Server;
use crate::test_support::TestServer;
use crate::world::World;

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

const PLACE: BlockPos = BlockPos::new(8, 80, 8);

struct Watcher {
    player: Arc<Player>,
    packets: TCPNetworkDecoder<BufReader<DuplexStream>>,
}

impl Watcher {
    fn new(server: &Arc<Server>, world: &Arc<World>, name: &str) -> TestResult<Self> {
        let (player, peer) = java_sound_recipient(server, world, name)?;
        player.permission_lvl.store(PermissionLvl::Four);
        player.get_entity().set_pos(PLACE.to_centered_f64());
        let packets = TCPNetworkDecoder::new(BufReader::new(peer));
        Ok(Self { player, packets })
    }

    /// What it was sent since the last call.
    async fn received(&mut self) -> TestResult<Vec<RawPacket>> {
        let java = self.player.client.java().ok_or("a Java client")?;
        assert!(java.try_send_packet(&CKeepAlive::new(3)));
        read_java_packets_through_marker(&mut self.packets, CURRENT_MC_VERSION, 3).await
    }

    async fn count(&mut self, id: i32) -> TestResult<usize> {
        let packets = self.received().await?;
        Ok(packets.iter().filter(|packet| packet.id == id).count())
    }
}

fn stage() -> (TestServer, Arc<World>) {
    let server = TestServer::new();
    let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
    let chunk = ChunkData::empty_sync(0, 0);
    let chunks = &world.level.loaded_chunks;
    chunks.insert(PLACE.chunk_position(), chunk);
    (server, world)
}

fn run(server: &Arc<Server>, world: &Arc<World>, command: &str) -> bool {
    let source = CommandSender::Console
        .into_source(server)
        .with_world(world.clone());
    let dispatcher = server.command_dispatcher.load();
    dispatcher.run_command(&source, command).is_some()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn tag_queries_are_answered_like_in_vanilla() -> TestResult {
    let (server, world) = stage();
    let mut asker = Watcher::new(&server, &world, "Asker")?;
    let cow = from_type(
        &EntityType::COW,
        PLACE.to_centered_f64(),
        &world,
        Uuid::new_v4(),
    );
    assert!(world.add_entity_silent(cow.clone()));
    let chest = Block::CHEST.default_state.id;
    world.set_block_state(&PLACE, chest, BlockFlags::FORCE_STATE);
    world.add_block_entity(Arc::new(ChestBlockEntity::new(PLACE)));
    asker.received().await?;

    let id = CTagQueryResponse::to_id(CURRENT_MC_VERSION);
    let player = asker.player.clone();
    let java = player.client.java().ok_or("a Java client")?;
    let entity = |entity_id: i32| SEntityTagQuery {
        transaction_id: VarInt(1),
        entity_id: VarInt(entity_id),
    };
    java.handle_entity_tag_query(&player, &entity(i32::MAX));
    assert_eq!(asker.count(id).await?, 0, "an entity that is gone");

    java.handle_entity_tag_query(&player, &entity(cow.get_entity().entity_id));
    let packets = asker.received().await?;
    let answer = packets.iter().find(|packet| packet.id == id);
    let payload = &answer.ok_or("no answer")?.payload[1..];
    let data = Nbt::read_unnamed(&mut NbtReadHelperJava::new(Cursor::new(payload)))?.root_tag;
    assert!(data.get("Health").is_some() && data.get("id").is_none());

    for (location, empty) in [(PLACE.up(), true), (PLACE, false)] {
        let query = SBlockEntityTagQuery {
            transaction_id: VarInt(1),
            location,
        };
        java.handle_block_entity_tag_query(&player, &query);
        let packets = asker.received().await?;
        let answer = packets.iter().find(|packet| packet.id == id);
        let payload = &answer.ok_or("no answer")?.payload[1..];
        assert_eq!(payload == [END_ID], empty);
    }
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn commands_show_items_in_the_right_slot() -> TestResult {
    let (server, world) = stage();
    let mut owner = Watcher::new(&server, &world, "Owner")?;
    owner.received().await?;
    for command in [
        "item replace entity Owner hotbar.1 with stick",
        "loot replace entity Owner hotbar.1 loot blocks/dirt",
    ] {
        assert!(run(&server, &world, command), "{command}");
        let packets = owner.received().await?;
        let menu = CSetContainerSlot::to_id(CURRENT_MC_VERSION);
        assert!(packets.iter().all(|packet| packet.id != menu), "{command}");
        let own = CSetPlayerInventory::to_id(CURRENT_MC_VERSION);
        let shown = packets.iter().find(|packet| packet.id == own);
        let slot = (&shown.ok_or("nothing shown")?.payload[..]).get_var_int()?;
        assert_eq!(slot.0, 1, "{command}");
    }
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn loot_tables_of_vanilla_are_suggested() -> TestResult {
    let (server, world) = stage();
    let mut typist = Watcher::new(&server, &world, "Typist")?;
    typist.received().await?;
    let player = typist.player.clone();
    let java = player.client.java().ok_or("a Java client")?;
    let command = "/loot give Typist loot minecraft:chests/simple_d";
    let id = VarInt(7);
    java.handle_command_suggestion(&player, &SCommandSuggestion { id, command }, &server);
    let packets = typist.received().await?;
    let id = CCommandSuggestions::to_id(CURRENT_MC_VERSION);
    let answer = packets.iter().find(|packet| packet.id == id);
    let text = String::from_utf8_lossy(&answer.ok_or("no answer")?.payload).into_owned();
    assert!(text.contains("minecraft:chests/simple_dungeon"), "{text}");
    assert!(!text.contains("minecraft:chests/igloo_chest"), "{text}");
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_landed_block_is_shown_before_the_falling_one_goes() -> TestResult {
    let (server, world) = stage();
    let stone = Block::STONE.default_state.id;
    world.set_block_state(&PLACE.down(), stone, BlockFlags::FORCE_STATE);
    let sand = Block::SAND.default_state.id;
    let entity = Entity::new(
        world.clone(),
        PLACE.0.to_f64().add_raw(0.5, 0.1, 0.5),
        &EntityType::FALLING_BLOCK,
    );
    let falling: Arc<dyn EntityBase> = Arc::new(FallingEntity::new(entity, sand));
    assert!(world.spawn_entity(falling.clone()));
    let mut watcher = Watcher::new(&server, &world, "Watcher")?;
    let id = falling.get_entity().entity_id;
    let tracked = world.entity_tracker.get_tracked_entity(id);
    tracked.ok_or("no tracker")?.add_pairing(&watcher.player);
    watcher.received().await?;
    for _ in 0..10 {
        falling.tick(falling.as_ref(), &server);
        if falling.get_entity().is_removed() {
            break;
        }
    }
    assert_eq!(world.get_block_state_id(&PLACE), sand);
    let packets = watcher.received().await?;
    let place = |id| packets.iter().position(|packet| packet.id == id);
    let shown = place(CBlockUpdate::to_id(CURRENT_MC_VERSION));
    let gone = place(CRemoveEntities::to_id(CURRENT_MC_VERSION));
    let shown = shown.ok_or("the block was not shown")?;
    assert!(gone.is_none_or(|gone| shown < gone));
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_weapon_with_sharpness_makes_a_mob_hit_harder() -> TestResult {
    let (_server, world) = stage();
    let place = PLACE.to_centered_f64();
    let hit = |sharp: bool| {
        let zombie = from_type(&EntityType::ZOMBIE, place, &world, Uuid::new_v4());
        let cow = from_type(&EntityType::IRON_GOLEM, place, &world, Uuid::new_v4());
        let mut sword = ItemStack::new(1, &Item::IRON_SWORD);
        if sharp {
            sword.add_enchantment(&Enchantment::SHARPNESS, 5);
        }
        let living = zombie.get_living_entity()?;
        let mut gear = living.entity_equipment.lock().ok()?;
        gear.put(&EquipmentSlot::MAIN_HAND, sword);
        drop(gear);
        let health = || cow.get_living_entity().map(|cow| cow.health.load());
        let before = health()?;
        zombie.get_mob()?.do_hurt_target(cow.as_ref());
        Some(before - health()?)
    };
    let (plain, sharp) = (hit(false).ok_or("no hit")?, hit(true).ok_or("no hit")?);
    // Sharpness V adds 3.
    assert!(
        plain > 0.0 && (sharp - plain - 3.0).abs() < 1e-4,
        "{plain} {sharp}"
    );
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn others_hear_a_raised_spear() -> TestResult {
    let (server, world) = stage();
    let holder = Watcher::new(&server, &world, "Holder")?;
    let mut listener = Watcher::new(&server, &world, "Listener")?;
    listener.received().await?;
    let spear = ItemStack::new(1, &Item::IRON_SPEAR);
    holder.player.inventory().set_held_item(spear);
    SpearItem.normal_use_with_hand(&Item::IRON_SPEAR, &holder.player, 0.0, 0.0, Hand::Right);
    let id = CSoundEffect::to_id(CURRENT_MC_VERSION);
    assert_eq!(listener.count(id).await?, 1);
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn particles_with_options_reach_only_players_nearby() -> TestResult {
    let (server, world) = stage();
    let mut near = Watcher::new(&server, &world, "Near")?;
    let mut far = Watcher::new(&server, &world, "Far")?;
    let place = |x: f64| PLACE.to_centered_f64().add_raw(x, 0.0, 0.0);
    far.player.get_entity().set_pos(place(100.0));
    near.received().await?;
    far.received().await?;
    let id = CParticle::to_id(CURRENT_MC_VERSION);
    for particle in [
        "dust{color:[1.0,0.0,0.0],scale:1.0}",
        "block{block_state:\"stone\"}",
        "item{item:\"stick\"}",
        "flame",
    ] {
        // Usually 32 blocks, and 512 with `force`.
        for (mode, reaches) in [("normal", 0), ("force", 1)] {
            let command = format!("particle {particle} 8.5 80.5 8.5 0 0 0 0 1 {mode}");
            assert!(run(&server, &world, &command), "{command}");
            assert_eq!(near.count(id).await?, 1, "{command}");
            assert_eq!(far.count(id).await?, reaches, "{command}");
        }
    }
    far.player.get_entity().set_pos(place(600.0));
    assert!(run(
        &server,
        &world,
        "particle flame 8.5 80.5 8.5 0 0 0 0 1 force"
    ));
    assert_eq!(far.count(id).await?, 0);
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_broken_packet_ends_only_that_connection() -> TestResult {
    use tokio::io::AsyncWriteExt;

    let (server, world) = stage();
    let (healthy, _healthy_peer) = java_sound_recipient(&server, &world, "Healthy")?;
    // A length that is too big, and one that never ends.
    let broken: [&[u8]; 2] = [&[0xff, 0xff, 0xff, 0x7f], &[0xff, 0xff, 0xff, 0xff, 0xff]];
    for (number, bytes) in broken.into_iter().enumerate() {
        let (player, mut peer) = java_sound_recipient(&server, &world, &format!("Bad{number}"))?;
        let client = player.client.java().ok_or("a Java client")?;
        peer.write_all(bytes).await?;
        let reading = client.progress_player_packets(&player, &server);
        tokio::time::timeout(std::time::Duration::from_secs(10), reading).await?;
        assert!(client.is_closed(), "{bytes:?}");
        let other = healthy.client.java().ok_or("a Java client")?;
        assert!(!other.is_closed(), "{bytes:?}");
    }

    // Whatever is in a packet, reading it may fail but not bring the server down.
    let client = healthy.client.java().ok_or("a Java client")?;
    for id in 0..90 {
        for payload in [Vec::new(), vec![0xff; 3], vec![0xff; 40], vec![0x7f; 40]] {
            let payload = payload.into();
            let _ = client.handle_play_packet(&healthy, &server, &RawPacket { id, payload });
        }
    }
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn mobs_know_a_cave_from_the_surface() -> TestResult {
    let (_server, world) = stage();
    let chunk = ChunkData::empty_sync(0, 0);
    let dark = || (0..chunk.section.count).map(|_| LightContainer::new_empty(0));
    let mut light = chunk.light_engine.lock().map_err(|_| "lock")?;
    light.sky_light = dark().collect();
    light.block_light = dark().collect();
    drop(light);
    world
        .level
        .loaded_chunks
        .insert(PLACE.chunk_position(), chunk);
    let (surface, cave) = (PLACE.up(), PLACE.down());
    world.set_sky_light_level(&surface, 15);
    world.set_sky_light_level(&cave, 0);
    let dark = |place| {
        let tries = 0..200;
        let dark = tries.filter(|_| MobEntity::is_dark_enough_to_spawn(&*world, place, false));
        dark.count()
    };
    assert_eq!((dark(&surface), dark(&cave)), (0, 200));
    // A torch in the cave keeps them away.
    world.set_block_light_level(&cave, 14);
    assert_eq!(dark(&cave), 0);
    Ok(())
}
