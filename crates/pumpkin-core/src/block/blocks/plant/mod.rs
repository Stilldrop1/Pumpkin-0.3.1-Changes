use pumpkin_data::{Block, BlockStateId, tag, tag::Taggable};
use pumpkin_util::math::position::BlockPos;
use pumpkin_world::world::{BlockAccessor, BlockFlags};
use std::sync::Arc;

use crate::plugin::api::events::block::block_grow::BlockGrowEvent;
use crate::world::World;

pub mod azalea;
pub mod bamboo;
pub mod bamboo_sapling;
pub mod big_dripleaf;
pub mod big_dripleaf_stem;
pub mod bush;
pub mod cactus;
pub mod cactus_flower;
pub mod cave_vines;
pub mod chorus_flower;
pub mod chorus_plant;
pub mod cocoa;
pub mod crop;
pub mod dry_vegetation;
pub mod eyeblossom;
pub mod flower;
pub mod flowerbed;
pub mod fungus;
pub mod hanging_roots;
pub mod kelp;
pub mod leaf_litter;
pub mod lily_pad;
pub mod mangrove_propagule;
pub mod mushroom_plant;
pub mod nether_sprouts;
pub mod pale_hanging_moss;
pub mod roots;
pub mod sapling;
pub mod sea_pickles;
pub mod seagrass;
pub mod segmented;
pub mod shelf_mushroom;
pub mod short_plant;
pub mod small_dripleaf;
pub mod spore_blossom;
pub mod sugar_cane;
pub mod tall_plant;
pub mod tall_seagrass;
pub mod tree_grower;
pub mod twisting_vines;
pub mod weeping_vines;
pub mod wither_rose;

/// Puts the next state of a growing plant at `pos`, unless a plugin is against it. Returns whether
/// it grew.
fn grow_to(world: &Arc<World>, pos: &BlockPos, state: BlockStateId, flags: BlockFlags) -> bool {
    let grown = ask_to_grow(world, pos, state);
    if let Some(state) = grown {
        world.set_block_state(pos, state, flags);
    }
    grown.is_some()
}

/// What plugins make of the next state of a growing plant. Nothing if it may not grow.
fn ask_to_grow(world: &Arc<World>, pos: &BlockPos, state: BlockStateId) -> Option<BlockStateId> {
    let (block, old_state) = world.get_block_and_state_id(pos);
    let new_block = Block::from_state_id(state);
    let event = BlockGrowEvent::new(world.clone(), block, old_state, new_block, state, *pos);
    let event = world.fire_block_event(pos, block, event)?;
    Some(event.new_state_id)
}

trait PlantBlockBase {
    fn can_plant_on_top(&self, block_accessor: &dyn BlockAccessor, pos: &BlockPos) -> bool {
        let block = block_accessor.get_block(pos);
        block.has_tag(&tag::Block::MINECRAFT_SUPPORTS_VEGETATION)
    }

    fn get_state_for_neighbor_update(
        &self,
        block_accessor: &dyn BlockAccessor,
        block_pos: &BlockPos,
        block_state: BlockStateId,
    ) -> BlockStateId {
        if !self.can_place_at(block_accessor, block_pos) {
            return Block::AIR.default_state.id;
        }
        block_state
    }

    fn can_place_at(&self, block_accessor: &dyn BlockAccessor, block_pos: &BlockPos) -> bool {
        self.can_plant_on_top(block_accessor, &block_pos.down())
    }
}

#[cfg(test)]
mod tests {
    use super::grow_to;
    use crate::block::{BlockBehaviour, RandomTickArgs};
    use crate::entity::ai::test_support;
    use crate::plugin::api::events::block::block_grow::BlockGrowEvent;
    use crate::plugin::{EventPriority, EventRwHandler};
    use crate::server::Server;
    use futures::future::BoxFuture;
    use pumpkin_data::{Block, dimension::Dimension};
    use pumpkin_util::math::position::BlockPos;
    use pumpkin_world::{chunk::ChunkData, world::BlockFlags};
    use std::sync::Arc;

    /// Refuses sugar cane and turns kelp into sea grass.
    struct Gardener;

    impl EventRwHandler<BlockGrowEvent> for Gardener {
        fn handle<'a>(
            &'a self,
            _server: &'a Arc<Server>,
            event: &'a mut BlockGrowEvent,
        ) -> BoxFuture<'a, ()> {
            Box::pin(async move {
                let refused = [&Block::SUGAR_CANE, &Block::BAMBOO, &Block::CHORUS_FLOWER];
                event.cancelled = refused.contains(&event.new_block);
                if event.new_block == &Block::KELP {
                    event.new_state_id = Block::SEAGRASS.default_state.id;
                }
            })
        }
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn plugins_decide_what_grows() -> Result<(), Box<dyn std::error::Error>> {
        let folder = tempfile::tempdir()?;
        let server = test_support::server(&folder).await?;
        let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
        let pos = BlockPos::new(8, 70, 8);
        let chunk = ChunkData::empty_sync(0, 0);
        world
            .level
            .loaded_chunks
            .insert(pos.chunk_position(), chunk);
        server
            .plugin_manager
            .register_blocking::<BlockGrowEvent, _>(
                Arc::new(Gardener),
                EventPriority::Normal,
                None,
            );
        let grow = |block: &Block| {
            let state = block.default_state.id;
            grow_to(&world, &pos, state, BlockFlags::FORCE_STATE)
        };
        assert!(!grow(&Block::SUGAR_CANE));
        assert!(world.get_block_state(&pos).is_air());
        assert!(grow(&Block::KELP));
        assert_eq!(world.get_block(&pos), &Block::SEAGRASS);
        assert!(grow(&Block::COCOA));
        assert_eq!(world.get_block(&pos), &Block::COCOA);

        // Nothing else changes if they do not grow.
        for (place, block) in [
            (pos.down(), &Block::END_STONE),
            (pos, &Block::CHORUS_FLOWER),
        ] {
            let state = block.default_state.id;
            world.set_block_state(&place, state, BlockFlags::FORCE_STATE);
        }
        let flower = world.get_block_state_id(&pos);
        super::chorus_flower::ChorusFlowerBlock.random_tick(RandomTickArgs {
            world: &world,
            block: &Block::CHORUS_FLOWER,
            state_id: flower,
            position: &pos,
        });
        assert_eq!(world.get_block_state_id(&pos), flower);
        let stalk = [pos.down(), pos];
        for place in &stalk {
            let state = Block::BAMBOO.default_state.id;
            world.set_block_state(place, state, BlockFlags::FORCE_STATE);
        }
        super::bamboo::update_leaves_and_grow(&world, &pos);
        for place in &stalk {
            let state = world.get_block_state_id(place);
            assert_eq!(state, Block::BAMBOO.default_state.id);
        }
        assert!(world.get_block_state(&pos.up()).is_air());
        server.shutdown().await;
        Ok(())
    }
}
