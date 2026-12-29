//! Every kind of block is placed, saved and loaded.
use std::io::Write;
use std::sync::Arc;
use std::time::Instant;

use pumpkin_data::BlockDirection;
use pumpkin_data::dimension::Dimension;
use pumpkin_data::item::Item;
use pumpkin_data::item_stack::ItemStack;
use pumpkin_data::{Block, BlockId, BlockStateId, mod_blocks};
use pumpkin_util::math::position::BlockPos;
use pumpkin_util::math::vector2::Vector2;
use pumpkin_util::math::vector3::Vector3;
use pumpkin_util::{GameMode, Hand, PermissionLvl};
use pumpkin_world::chunk::ChunkData;
use pumpkin_world::world::BlockFlags;

use super::BlockPlaceContext;
use super::mod_block::tests::add_test_blocks;
use crate::entity::EntityBase;
use crate::entity::ai::test_support::{java_sound_recipient, server};
use crate::world::World;

type TestResult = Result<(), Box<dyn std::error::Error>>;

fn all_blocks() -> impl Iterator<Item = &'static Block> {
    let vanilla = (0..BlockId::COUNT).filter_map(BlockId::new);
    let own = mod_blocks::all().iter();
    vanilla.map(BlockId::to_block).chain(own)
}

/// The place of a state in the chunks from 0 0 to 0 `z`.
fn place_of(index: usize) -> BlockPos {
    let (x, z, y) = (index % 16, index / 16 % 16, index / 256 % 256);
    let chunk = index / 65_536;
    BlockPos::new(x as i32, y as i32, (z + chunk * 16) as i32)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn every_state_of_every_block_is_saved_and_loaded() -> TestResult {
    add_test_blocks();
    let states: Vec<BlockStateId> = all_blocks()
        .flat_map(|block| block.states.iter().map(|state| state.id))
        .collect();
    let chunks = states.len().div_ceil(65_536) as i32;
    let folder = tempfile::tempdir()?;
    let first = server(&folder).await?;
    let world = first.get_world_from_dimension(&Dimension::OVERWORLD);
    for z in 0..chunks {
        let position = Vector2::new(0, z);
        crate::world::tests::set_test_ticket(&world, position, true);
        world.level.get_or_fetch_chunk(position, |_| ()).await;
    }
    for (index, state) in states.iter().enumerate() {
        // Nothing falls off because it has no support here.
        let flags = BlockFlags::FORCE_STATE
            | BlockFlags::SKIP_DROPS
            | BlockFlags::UPDATE_KNOWN_SHAPE
            | BlockFlags::SKIP_BLOCK_ADDED_CALLBACK;
        world.set_block_state(&place_of(index), *state, flags);
    }
    // What is there right before the save has to come back.
    let kinds = |world: &Arc<World>| -> Vec<_> {
        let places = (0..states.len()).map(place_of);
        let kind = |place: BlockPos| {
            let entity = world.get_block_entity(&place);
            let entity = entity.map(|entity| entity.resource_location());
            (world.get_block_state_id(&place), entity)
        };
        places.map(kind).collect()
    };
    let before = kinds(&world);
    for (index, (state, now)) in states.iter().zip(&before).enumerate() {
        assert_eq!(*state, now.0, "{} at {index}", state.to_block().name);
        let needs = state.to_block().has_block_entity();
        assert_eq!(needs, now.1.is_some(), "{}", state.to_block().name);
    }
    world.save().await?;
    first.shutdown().await;
    drop(world);

    let second = server(&folder).await?;
    let world = second.get_world_from_dimension(&Dimension::OVERWORLD);
    for z in 0..chunks {
        let position = Vector2::new(0, z);
        crate::world::tests::set_test_ticket(&world, position, true);
        world.level.get_or_fetch_chunk(position, |_| ()).await;
    }
    let after = kinds(&world);
    let lost: Vec<_> = before.iter().zip(&after).filter(|(a, b)| a != b).collect();
    assert!(lost.is_empty(), "{} differ: {:?}", lost.len(), lost.first());
    second.shutdown().await;
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_player_places_every_block_that_has_an_item() -> TestResult {
    add_test_blocks();
    let folder = tempfile::tempdir()?;
    let server = server(&folder).await?;
    let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
    let middle = BlockPos::new(8, 80, 8);
    crate::test_support::load_around(&world, middle.chunk_position());
    let (player, _peer) = java_sound_recipient(&server, &world, "Builder")?;
    player.set_client_loaded(true);
    player.gamemode.store(GameMode::Creative);
    // Only operators have command blocks.
    player.permission_lvl.store(PermissionLvl::Four);
    player.get_entity().set_pos(Vector3::new(12.5, 80.0, 8.5));
    let floors = [
        &Block::STONE,
        &Block::GRASS_BLOCK,
        &Block::FARMLAND,
        &Block::SAND,
        &Block::SOUL_SAND,
        &Block::END_STONE,
        &Block::JUNGLE_LOG,
        &Block::WATER,
    ];
    let sides = [
        BlockDirection::Up,
        BlockDirection::Down,
        BlockDirection::North,
    ];
    let (mut left, mut other) = (Vec::new(), Vec::new());
    let mut placed = 0;
    for id in 0..=u16::MAX {
        let Some(item) = Item::from_id(id) else {
            continue;
        };
        let Some(block) = Block::from_item_id(id).filter(|block| **block != Block::AIR) else {
            continue;
        };
        let stack = ItemStack::new(1, item);
        let tries = floors
            .iter()
            .flat_map(|floor| sides.map(|side| (floor, side)));
        let tries = tries.flat_map(|(floor, side)| [false, true].map(|wet| (floor, side, wet)));
        let done = tries.into_iter().any(|(floor, side, wet)| {
            let set = |at: &BlockPos, block: &Block| {
                world.set_block_state(at, block.default_state.id, BlockFlags::FORCE_STATE);
            };
            for x in -1..=1 {
                for y in -2..=2 {
                    for z in -1..=1 {
                        let at = middle.offset(Vector3::new(x, y, z));
                        set(&at, if wet { &Block::WATER } else { &Block::AIR });
                        world.set_sky_light_level(&at, 15);
                    }
                }
            }
            set(&middle, floor);
            let context = BlockPlaceContext {
                clicked_pos: middle,
                clicked_face: side,
                cursor_pos: Vector3::new(0.5, 0.5, 0.5),
            };
            let registry = &server.block_registry;
            let result = registry.place_block(&player, block, &server, &context, &stack);
            let Ok(Some((at, _))) = result else {
                return false;
            };
            let now = world.get_block(&at);
            // Such as the kind that hangs on a wall.
            if now != block && now.item_id != block.item_id {
                other.push((block.name, now.name));
            }
            true
        });
        if done {
            placed += 1;
        } else {
            left.push(block.name);
        }
    }
    assert!(placed > 1000, "only {placed}");
    assert_eq!(left, ["lily_pad", "frogspawn"]);
    // These go on the water that the player looks at.
    let above = Vector3::new(8.5, 82.0, 8.5);
    player.get_entity().set_pos(above);
    player.get_entity().set_rotation(0.0, 90.0);
    for item in [&Item::LILY_PAD, &Item::FROGSPAWN] {
        for (at, block) in [(middle, &Block::WATER), (middle.up(), &Block::AIR)] {
            world.set_block_state(&at, block.default_state.id, BlockFlags::FORCE_STATE);
        }
        let stack = ItemStack::new(1, item);
        player.inventory().set_held_item(stack.clone());
        server.item_registry.on_use(&stack, &player, Hand::Right);
        let there = world.get_block(&middle.up());
        assert_eq!(Some(there), Block::from_item_id(item.id));
    }
    assert_eq!(other, [("bamboo", "bamboo_sapling")]);
    server.shutdown().await;
    Ok(())
}

/// Chests only cost something when they are used.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn many_chests_do_not_slow_the_world() -> TestResult {
    const CHESTS: usize = 40_000;
    let folder = tempfile::tempdir()?;
    let server = server(&folder).await?;
    let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
    let position = Vector2::new(0, 0);
    let chunks = &world.level.loaded_chunks;
    chunks.insert(position, ChunkData::empty_sync(0, 0));
    let tick = || {
        // The first ones have more to do.
        let mut times: Vec<_> = (0..60)
            .map(|_| {
                let started = Instant::now();
                world.tick(&server);
                started.elapsed()
            })
            .collect();
        times.sort_unstable();
        times[times.len() / 2]
    };
    let empty = tick();
    let started = Instant::now();
    for index in 0..CHESTS {
        let chest = Block::CHEST.default_state.id;
        world.set_block_state(&place_of(index), chest, BlockFlags::FORCE_STATE);
    }
    let placing = started.elapsed();
    let full = tick();
    let there = (0..CHESTS).filter(|index| world.get_block_entity(&place_of(*index)).is_some());
    assert_eq!(there.count(), CHESTS);
    let started = Instant::now();
    world.save().await?;
    let saving = started.elapsed();
    writeln!(
        std::io::stderr(),
        "{CHESTS} chests: placed in {placing:?}, saved in {saving:?}, a tick {empty:?} -> {full:?}"
    )?;
    // A thousandth of a tick for each thousand of them would already be too much.
    assert!(full < empty + std::time::Duration::from_millis(2));
    server.shutdown().await;
    Ok(())
}
