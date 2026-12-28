//! Block reads that say when a chunk is missing.
//!
//! `get_block` and the functions like it give air for a missing chunk, which is fine for code
//! that only looks. Code that changes the world because of what it read should use these.
use super::World;
use pumpkin_data::{Block, BlockState, BlockStateId};
use pumpkin_util::math::{position::BlockPos, vector2::Vector2};
use thiserror::Error;

#[derive(Clone, Copy, Debug, Error, PartialEq, Eq)]
#[error("the chunk {}, {} is not loaded", .0.x, .0.y)]
pub struct ChunkNotLoaded(pub Vector2<i32>);

impl World {
    /// Void air above and below the world.
    pub fn read_block_state_id(&self, position: &BlockPos) -> Result<BlockStateId, ChunkNotLoaded> {
        if !self.is_in_build_limit(*position) {
            return Ok(Block::VOID_AIR.default_state.id);
        }
        let (chunk, relative) = position.chunk_and_chunk_relative_position();
        self.level
            .read_chunk_sync(&chunk, |data| {
                data.section
                    .get_block_absolute_y(relative.x as usize, relative.y, relative.z as usize)
                    .unwrap_or(Block::AIR.default_state.id)
            })
            .ok_or(ChunkNotLoaded(chunk))
    }

    pub fn read_block_state(
        &self,
        position: &BlockPos,
    ) -> Result<&'static BlockState, ChunkNotLoaded> {
        self.read_block_state_id(position).map(BlockState::from_id)
    }

    pub fn read_block(&self, position: &BlockPos) -> Result<&'static Block, ChunkNotLoaded> {
        self.read_block_state_id(position).map(Block::from_state_id)
    }
}

#[cfg(test)]
mod tests {
    use super::ChunkNotLoaded;
    use crate::test_support::TestWorld;
    use pumpkin_data::Block;
    use pumpkin_util::math::{position::BlockPos, vector2::Vector2};
    use pumpkin_world::chunk::ChunkData;

    #[test]
    fn a_missing_chunk_is_not_air() {
        let world = TestWorld::new();
        let position = BlockPos::new(20, 64, -3);
        let missing = ChunkNotLoaded(Vector2::new(1, -1));
        assert_eq!(world.read_block(&position), Err(missing));
        assert_eq!(world.get_block(&position), &Block::AIR);

        let chunk = ChunkData::empty_sync(1, -1);
        world.level.loaded_chunks.insert(missing.0, chunk);
        assert_eq!(world.read_block(&position), Ok(&Block::AIR));
        assert_eq!(
            world.read_block(&BlockPos::new(0, 5000, 0)),
            Ok(&Block::VOID_AIR)
        );
    }
}
