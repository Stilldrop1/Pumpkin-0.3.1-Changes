//! A block of a mod in a circuit of vanilla blocks, with the ticks in their right order.
use std::sync::{Arc, Mutex, PoisonError, Weak};

use pumpkin_data::block_properties::{HorizontalFacing, Property, RepeaterLikeProperties};
use pumpkin_data::{Block, dimension::Dimension};
use pumpkin_util::math::position::BlockPos;
use pumpkin_world::chunk::{ChunkData, format::anvil::SingleChunkDataSerializer};
use pumpkin_world::world::BlockFlags;

use crate::block::mod_block::tests::add_test_blocks;
use crate::entity::ai::test_support::{load_entities, server_with_mods};
use crate::mods::hooks::{BlockHook, Call, tests::HookMods};
use crate::server::Server;
use crate::test_support::load_around;
use crate::world::World;
use crate::world::mod_requests::ModRequest;

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

/// The block of the mod in the clock, and the repeater that it listens to.
const RELAY: BlockPos = BlockPos::new(8, 64, 8);
const INPUT: BlockPos = BlockPos::new(8, 64, 9);
/// Two that only say when they get their tick, and a repeater beside them.
const WITNESSES: [BlockPos; 2] = [BlockPos::new(3, 64, 3), BlockPos::new(5, 64, 3)];
const REPEATER: BlockPos = BlockPos::new(3, 64, 12);

/// What the mod does. It has no world of its own when the server starts.
#[derive(Default)]
struct Circuit {
    world: Mutex<Weak<World>>,
    /// Which witness had its tick, and if the repeater was already on.
    seen: Mutex<Vec<(usize, bool)>>,
}

fn is_on(world: &World, repeater: &BlockPos) -> bool {
    RepeaterLikeProperties::from_state_id(world.get_block_state_id(repeater)).powered
}

impl Circuit {
    fn run(&self, data: &[u8]) -> Option<()> {
        let world = self.world.lock().ok()?.upgrade()?;
        let is = |hook: BlockHook, place: &BlockPos| {
            let call = Call::new(hook.name()).with(&*world).with(place);
            data.starts_with(call.data())
        };
        let requests = if is(BlockHook::Neighbor, &RELAY) {
            vec![ModRequest::BlockTick {
                position: RELAY,
                delay: 1,
            }]
        } else if is(BlockHook::ScheduledTick, &RELAY) {
            // It turns the signal around, which makes the ring of repeaters a clock.
            vec![ModRequest::SetBlock {
                position: RELAY,
                state: relay(!is_on(&world, &INPUT))?,
            }]
        } else {
            let ticks = |place: &BlockPos| is(BlockHook::ScheduledTick, place);
            let witness = WITNESSES.iter().position(ticks)?;
            let on = is_on(&world, &REPEATER);
            self.seen.lock().ok()?.push((witness, on));
            return Some(());
        };
        world.queue_mod_requests("test".to_owned(), requests, |_| ());
        Some(())
    }
}

/// The state of the block, on or off.
fn relay(lit: bool) -> Option<pumpkin_data::BlockStateId> {
    let block = Block::from_name("test:relay")?;
    block.with_property(block.default_state.id, Property::Lit(lit))
}

fn repeater(facing: HorizontalFacing) -> pumpkin_data::BlockStateId {
    let mut props = RepeaterLikeProperties::default(&Block::REPEATER);
    props.facing = facing;
    props.to_state_id(&Block::REPEATER)
}

struct Running {
    server: Arc<Server>,
    world: Arc<World>,
    chunk: Arc<ChunkData>,
    circuit: Arc<Circuit>,
    _folder: tempfile::TempDir,
}

impl Running {
    async fn start(chunk: Arc<ChunkData>) -> TestResult<Self> {
        let folder = tempfile::tempdir()?;
        let circuit = Arc::new(Circuit::default());
        let mods = {
            let circuit = circuit.clone();
            HookMods(Box::new(move |_, data| {
                circuit.run(data);
                Vec::new()
            }))
        };
        let server = server_with_mods(&folder, Arc::new(mods)).await?;
        let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
        *circuit.world.lock().map_err(|_| "world")? = Arc::downgrade(&world);
        let position = RELAY.chunk_position();
        world.level.insert_loaded_chunk(position, chunk.clone());
        load_around(&world, position);
        let forced = world.forced_chunks.lock();
        forced
            .unwrap_or_else(PoisonError::into_inner)
            .insert(position);
        world.update_active_chunks();
        load_entities(&world, position);
        Ok(Self {
            server,
            world,
            chunk,
            circuit,
            _folder: folder,
        })
    }

    fn tick(&self) -> bool {
        self.world.tick_chunks();
        self.world.run_mod_requests();
        Some(self.world.get_block_state_id(&RELAY)) == relay(true)
    }

    fn set(&self, place: BlockPos, state: pumpkin_data::BlockStateId) {
        self.world
            .set_block_state(&place, state, BlockFlags::NOTIFY_ALL);
    }

    fn ask(&self, requests: Vec<ModRequest>) {
        let world = &self.world;
        world.queue_mod_requests("test".to_owned(), requests, |_| ());
    }

    /// What a new server makes of the saved chunk.
    async fn restart(self) -> TestResult<Self> {
        self.server.shutdown().await;
        let saved = self.chunk.to_pump_bytes()?;
        let chunk = ChunkData::from_bytes(&saved, RELAY.chunk_position())?;
        Self::start(Arc::new(chunk)).await
    }
}

/// Four repeaters in a ring, with stones in the corners and the block of the mod.
async fn clock() -> TestResult<Running> {
    let running = Running::start(ChunkData::empty_sync(0, 0)).await?;
    let stone = Block::STONE.default_state.id;
    for (x, z) in (0..16).flat_map(|x| (0..16).map(move |z| (x, z))) {
        running.set(BlockPos::new(x, 63, z), stone);
    }
    for (x, z) in [(10, 8), (10, 10), (8, 10)] {
        running.set(BlockPos::new(x, 64, z), stone);
    }
    running.set(RELAY, relay(false).ok_or("no relay")?);
    for (x, z, facing) in [
        (9, 8, HorizontalFacing::West),
        (10, 9, HorizontalFacing::North),
        (9, 10, HorizontalFacing::East),
        (8, 9, HorizontalFacing::South),
    ] {
        running.set(BlockPos::new(x, 64, z), repeater(facing));
    }
    Ok(running)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_clock_with_the_block_of_a_mod_keeps_its_beat_after_a_restart() -> TestResult {
    const TICKS: usize = 80;
    add_test_blocks();
    let running = clock().await?;
    let usual: Vec<bool> = (0..TICKS).map(|_| running.tick()).collect();
    running.server.shutdown().await;
    let changes: Vec<usize> = (1..TICKS)
        .filter(|&at| usual[at] != usual[at - 1])
        .collect();
    let beats: Vec<usize> = changes.windows(2).map(|pair| pair[1] - pair[0]).collect();
    // Four repeaters of two ticks and one tick of the block.
    assert!(beats.len() > 4, "{changes:?}");
    assert!(beats.iter().all(|beat| *beat == beats[0]), "{beats:?}");
    assert_eq!(beats[0], 9);

    // At every moment of one beat.
    for stop in changes[1]..changes[2] {
        let mut running = clock().await?;
        let mut trace: Vec<bool> = (0..stop).map(|_| running.tick()).collect();
        running = running.restart().await?;
        trace.extend((stop..TICKS).map(|_| running.tick()));
        running.server.shutdown().await;
        assert_eq!(trace, usual, "stopped after {stop} ticks");
    }
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn ticks_of_mods_keep_their_order_among_those_of_vanilla() -> TestResult {
    add_test_blocks();
    for restart in [false, true] {
        for order in [[0, 1], [1, 0]] {
            let mut running = Running::start(ChunkData::empty_sync(0, 0)).await?;
            let below = REPEATER.down();
            running.set(below, Block::STONE.default_state.id);
            running.set(REPEATER, repeater(HorizontalFacing::West));
            for place in WITNESSES {
                running.set(place, relay(false).ok_or("no relay")?);
            }
            running.ask(
                order
                    .iter()
                    .map(|&witness| ModRequest::BlockTick {
                        position: WITNESSES[witness],
                        delay: 2,
                    })
                    .collect(),
            );
            running.world.run_mod_requests();
            // The repeater is asked last, but its tick is more urgent.
            let power = Block::REDSTONE_BLOCK.default_state.id;
            running.set(REPEATER.west(), power);
            running.tick();
            assert!(!is_on(&running.world, &REPEATER));
            if restart {
                running = running.restart().await?;
            }
            running.tick();
            let seen = running.circuit.seen.lock().map_err(|_| "seen")?.clone();
            running.server.shutdown().await;
            let expected = order.map(|witness| (witness, true));
            assert_eq!(seen, expected, "restart {restart}");
        }
    }
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_tick_that_a_mod_asks_for_at_the_very_end_is_not_lost() -> TestResult {
    add_test_blocks();
    let mut running = Running::start(ChunkData::empty_sync(0, 0)).await?;
    running.set(WITNESSES[0], relay(false).ok_or("no relay")?);
    running.ask(vec![ModRequest::BlockTick {
        position: WITNESSES[0],
        delay: 1,
    }]);
    running = running.restart().await?;
    running.tick();
    let seen = running.circuit.seen.lock().map_err(|_| "seen")?.clone();
    running.server.shutdown().await;
    assert_eq!(seen.iter().map(|seen| seen.0).collect::<Vec<_>>(), [0]);
    Ok(())
}
