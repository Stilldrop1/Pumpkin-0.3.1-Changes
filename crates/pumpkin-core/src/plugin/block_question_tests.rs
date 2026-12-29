//! Plugins are asked once about each of these blocks. They can let it be, stop it or change it.
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};

use pumpkin_data::{Block, dimension::Dimension};
use pumpkin_util::math::{position::BlockPos, vector2::Vector2};
use pumpkin_world::{chunk::ChunkData, world::BlockFlags};

use super::api::events::block::block_explode::BlockExplodeEvent;
use super::api::events::block::block_piston::{BlockPistonExtendEvent, BlockPistonRetractEvent};
use super::api::events::block::note_play::NotePlayEvent;
use super::api::events::block::tnt_prime::TNTPrimeEvent;
use super::api::events::entity::explosion_prime::ExplosionPrimeEvent;
use super::api::events::world::portal_create::{PortalCreateEvent, PortalType};
use super::api::events::{Cancellable, Payload};
use super::event_change_tests::change;
use crate::block::blocks::tnt::TNTBlock;
use crate::entity::{EntityBase, ai::test_support};
use crate::server::Server;
use crate::world::{World, explosion::ExplosionInteraction};

use crate::mods::fields::Input;

type TestResult = Result<(), Box<dyn std::error::Error>>;

const PLACE: BlockPos = BlockPos::new(8, 70, 8);

#[derive(Clone, Copy, Debug, PartialEq)]
enum Say {
    Yes,
    No,
    Else,
}

struct Stage {
    _folder: tempfile::TempDir,
    server: Arc<Server>,
    world: Arc<World>,
    asked: Arc<AtomicU32>,
}

impl Stage {
    /// A world with a plugin that gives this answer, and `other` for something else.
    async fn new<E: Payload + Cancellable + 'static>(
        say: Say,
        other: impl Fn(&mut E) + Send + Sync + 'static,
    ) -> Result<Self, Box<dyn std::error::Error>> {
        let folder = tempfile::tempdir()?;
        let server = test_support::server(&folder).await?;
        let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
        let mut active = rustc_hash::FxHashSet::default();
        for x in -1..=1 {
            for z in -1..=1 {
                let chunks = &world.level.loaded_chunks;
                chunks.insert(Vector2::new(x, z), ChunkData::empty_sync(x, z));
                active.insert(Vector2::new(x, z));
            }
        }
        *world.active_chunks.write().map_err(|_| "lock")? = Arc::new(active);
        let asked = Arc::new(AtomicU32::new(0));
        let count = asked.clone();
        change(&server, move |event: &mut E| {
            count.fetch_add(1, Relaxed);
            match say {
                Say::Yes => {}
                Say::No => event.set_cancelled(true),
                Say::Else => other(event),
            }
        });
        Ok(Self {
            _folder: folder,
            server,
            world,
            asked,
        })
    }

    fn set(&self, place: BlockPos, block: &Block) {
        let state = block.default_state.id;
        self.world
            .set_block_state(&place, state, BlockFlags::NOTIFY_ALL);
    }

    fn asked(&self) -> u32 {
        self.asked.swap(0, Relaxed)
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn plugins_decide_about_a_note() -> TestResult {
    use pumpkin_data::packet::CURRENT_MC_VERSION;
    use pumpkin_protocol::java::client::play::{CBlockEvent, CKeepAlive};
    use pumpkin_protocol::java::packet_decoder::TCPNetworkDecoder;
    use pumpkin_protocol::packet::MultiVersionJavaPacket;

    for (say, expected) in [
        (Say::Yes, Some([0, 0])),
        (Say::No, None),
        // The bell is the seventh of the instruments.
        (Say::Else, Some([7, 5])),
    ] {
        let stage = Stage::new(say, |event: &mut NotePlayEvent| {
            event.instrument = "Bell".to_owned();
            event.note = 5;
        })
        .await?;
        let world = &stage.world;
        let (player, peer) = test_support::java_sound_recipient(&stage.server, world, "Hears")?;
        player.get_entity().set_pos(PLACE.up().to_centered_f64());
        stage.set(PLACE, &Block::NOTE_BLOCK);
        stage.set(PLACE.east(), &Block::REDSTONE_BLOCK);
        assert_eq!(stage.asked(), 1, "{say:?}");
        world.flush_synced_block_events();

        let java = player.client.java().ok_or("a Java client")?;
        assert!(java.try_send_packet(&CKeepAlive::new(3)));
        let mut decoder = TCPNetworkDecoder::new(tokio::io::BufReader::new(peer));
        let packets =
            test_support::read_java_packets_through_marker(&mut decoder, CURRENT_MC_VERSION, 3);
        let packets = packets.await?;
        let id = CBlockEvent::to_id(CURRENT_MC_VERSION);
        let told = packets.iter().find(|packet| packet.id == id);
        // After the place come the two numbers.
        let numbers = told.and_then(|packet| packet.payload.get(8..10));
        assert_eq!(
            numbers,
            expected.as_ref().map(|numbers| &numbers[..]),
            "{say:?}"
        );
        stage.server.shutdown().await;
    }
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn plugins_decide_about_pistons() -> TestResult {
    use pumpkin_data::block_properties::{
        Facing, PistonHeadLikeProperties, PistonType, StickyPistonLikeProperties,
    };
    let facing_east = |sticky: &Block| {
        let mut props = StickyPistonLikeProperties::default(sticky);
        props.facing = Facing::East;
        props.to_state_id(sticky)
    };
    let sticky = &Block::STICKY_PISTON;
    // The game works out what moves, so an answer with other blocks changes nothing.
    for say in [Say::Yes, Say::No, Say::Else] {
        let stage = Stage::new(say, |event: &mut BlockPistonExtendEvent| {
            assert_eq!(event.blocks, [PLACE.east()]);
            event.blocks.clear();
            event.direction = "Up".to_owned();
        })
        .await?;
        let world = &stage.world;
        world.set_block_state(&PLACE, facing_east(sticky), BlockFlags::NOTIFY_ALL);
        stage.set(PLACE.east(), &Block::STONE);
        stage.set(PLACE.down(), &Block::REDSTONE_BLOCK);
        world.flush_synced_block_events();
        assert_eq!(stage.asked(), 1, "{say:?}");
        let stays = world.get_block(&PLACE.east()) == &Block::STONE;
        assert_eq!(stays, say == Say::No);
        stage.server.shutdown().await;
    }

    for say in [Say::Yes, Say::No, Say::Else] {
        let stage = Stage::new(say, |event: &mut BlockPistonRetractEvent| {
            event.direction = "Up".to_owned();
        })
        .await?;
        let world = &stage.world;
        stage.set(PLACE.down(), &Block::REDSTONE_BLOCK);
        let mut out = StickyPistonLikeProperties::from_state_id(facing_east(sticky));
        out.extended = true;
        let mut head = PistonHeadLikeProperties::default(&Block::PISTON_HEAD);
        head.facing = Facing::East;
        head.r#type = PistonType::Sticky;
        for (place, state) in [
            (PLACE, out.to_state_id(sticky)),
            (PLACE.east(), head.to_state_id(&Block::PISTON_HEAD)),
        ] {
            world.set_block_state(&place, state, BlockFlags::FORCE_STATE);
        }
        stage.set(PLACE.down(), &Block::AIR);
        world.flush_synced_block_events();
        assert_eq!(stage.asked(), 1, "{say:?}");
        let stays = world.get_block(&PLACE.east()) == &Block::PISTON_HEAD;
        assert_eq!(stays, say == Say::No);
        stage.server.shutdown().await;
    }
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn plugins_decide_about_tnt_and_explosions() -> TestResult {
    for say in [Say::Yes, Say::No] {
        let stage = Stage::new(say, |_: &mut TNTPrimeEvent| {}).await?;
        stage.set(PLACE, &Block::TNT);
        assert_eq!(TNTBlock::prime(&stage.world, &PLACE), say == Say::Yes);
        assert_eq!(stage.asked(), 1);
        stage.server.shutdown().await;
    }
    for (say, power) in [
        (Say::Yes, Some(4.0)),
        (Say::No, None),
        (Say::Else, Some(1.0)),
    ] {
        let stage = Stage::new(say, |event: &mut ExplosionPrimeEvent| event.radius = 1.0).await?;
        stage.set(PLACE, &Block::TNT);
        TNTBlock::prime(&stage.world, &PLACE);
        assert_eq!(stage.asked(), 1);
        let entities = stage.world.entities.load();
        let lit = entities.first().map(|entity| {
            let mut saved = pumpkin_nbt::compound::NbtCompound::new();
            entity.write_nbt(&mut saved);
            saved.get_float("explosion_power").unwrap_or(4.0)
        });
        assert_eq!(lit, power, "{say:?}");
        stage.server.shutdown().await;
    }

    // Two blocks next to the blast. The plugin that changes it saves the one in the east.
    for (say, left) in [
        (Say::Yes, [false, false]),
        (Say::No, [true, true]),
        (Say::Else, [true, false]),
    ] {
        let stage = Stage::new(say, |event: &mut BlockExplodeEvent| {
            event.affected_blocks.retain(|place| *place != PLACE.east());
        })
        .await?;
        let sides = [PLACE.east(), PLACE.west()];
        for side in sides {
            stage.set(side, &Block::DIRT);
        }
        let middle = PLACE.to_centered_f64();
        stage.world.explode(middle, 4.0, ExplosionInteraction::Tnt);
        assert_eq!(stage.asked(), 1);
        let there = sides.map(|side| stage.world.get_block(&side) == &Block::DIRT);
        assert_eq!(there, left, "{say:?}");
        stage.server.shutdown().await;
    }
    Ok(())
}

/// The fire can come from anything, so no item is needed here.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn plugins_decide_about_a_portal_when_it_is_lit() -> TestResult {
    for (say, block) in [
        (Say::Yes, &Block::NETHER_PORTAL),
        (Say::No, &Block::FIRE),
        // The frame decides where the portal is.
        (Say::Else, &Block::NETHER_PORTAL),
    ] {
        let stage = Stage::new(say, |event: &mut PortalCreateEvent| {
            event.block_pos = PLACE.up_height(20);
        })
        .await?;
        for x in 0..4 {
            for y in 0..5 {
                if x == 0 || x == 3 || y == 0 || y == 4 {
                    stage.set(PLACE.add(x, y, 0), &Block::OBSIDIAN);
                }
            }
        }
        // A fire outside of a frame is no portal.
        stage.set(PLACE.add(-1, -1, 0), &Block::NETHERRACK);
        stage.set(PLACE.add(-1, 0, 0), &Block::FIRE);
        assert_eq!(stage.asked(), 0);
        let inside = PLACE.add(1, 1, 0);
        stage.set(inside, &Block::FIRE);
        assert_eq!(stage.asked(), 1, "{say:?}");
        assert_eq!(stage.world.get_block(&inside), block);
        stage.server.shutdown().await;
    }
    Ok(())
}

/// A mod is told that it can only stop these, and the event stays as it was.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn mods_can_not_change_what_a_piston_or_portal_does() -> TestResult {
    fn refuses<E: Payload + Cancellable>(mut event: E, other: &E) -> bool {
        let (mut before, mut wanted, mut after) = (Vec::new(), Vec::new(), Vec::new());
        event.write_fields(&mut before);
        other.write_fields(&mut wanted);
        assert!(event.accepts_fields(&mut Input(&before)).is_some());
        let refused = event.accepts_fields(&mut Input(&wanted)).is_none()
            && event.change_fields(&mut Input(&wanted)).is_none();
        event.write_fields(&mut after);
        event.set_answer(false);
        refused && before == after && event.cancelled()
    }
    let folder = tempfile::tempdir()?;
    let server = test_support::server(&folder).await?;
    let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
    let blocks = [vec![PLACE.east()], Vec::new()];
    let [usual, other] = blocks
        .clone()
        .map(|blocks| BlockPistonExtendEvent::new(world.clone(), PLACE, "East".to_owned(), blocks));
    assert!(refuses(usual, &other));
    let [usual, other] = blocks.map(|blocks| {
        BlockPistonRetractEvent::new(world.clone(), PLACE, "East".to_owned(), blocks)
    });
    assert!(refuses(usual, &other));
    let [usual, other] =
        [PLACE, PLACE.up()].map(|place| PortalCreateEvent::new(place, PortalType::Nether));
    assert!(refuses(usual, &other));
    server.shutdown().await;
    Ok(())
}
