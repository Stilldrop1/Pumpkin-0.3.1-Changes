use crate::test_support::TestWorld;
use pumpkin_data::Block;
use pumpkin_util::math::{position::BlockPos, vector2::Vector2};
use pumpkin_world::chunk::ChunkData;
use pumpkin_world::world::BlockFlags;

#[test]
fn blocks_at_the_edge_wait_for_the_missing_chunk() {
    let world = TestWorld::new();
    let load = |x: i32, z: i32| {
        let chunk = ChunkData::empty_sync(x, z);
        world.level.loaded_chunks.insert(Vector2::new(x, z), chunk);
    };
    load(0, 0);
    let place = |position: &BlockPos, block: &Block| {
        world.set_block_state(position, block.default_state.id, BlockFlags::NOTIFY_ALL)
    };
    let (edge, beyond) = (BlockPos::new(15, 64, 8), BlockPos::new(16, 64, 8));
    place(&edge.down(), &Block::STONE);
    place(&edge, &Block::TORCH);

    // The torch does not react, as it cannot see everything around it.
    place(&edge.down(), &Block::AIR);
    assert_eq!(world.get_block(&edge), &Block::TORCH);
    // Nothing is written there, so nothing happens.
    place(&beyond, &Block::STONE);
    assert!(!world.is_loaded(&beyond));

    for (x, z) in [(1, 0), (0, 1), (0, -1), (-1, 0)] {
        load(x, z);
    }
    place(&edge.down(), &Block::STONE);
    place(&edge.down(), &Block::AIR);
    assert_eq!(world.get_block(&edge), &Block::AIR);
}
