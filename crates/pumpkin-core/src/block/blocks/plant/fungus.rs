use crate::block::GetStateForNeighborUpdateArgs;
use crate::block::blocks::bonemealable_feature_placer::place_feature;
use crate::block::{BlockBehaviour, BlockMetadata, BonemealArgs, CanPlaceAtArgs};
use crate::plugin::api::events::world::structure_grow::{StructureGrowEvent, TreeType};
use pumpkin_data::BlockStateId;
use pumpkin_data::configured_feature::ConfiguredFeature as FeatureKey;
use pumpkin_data::placed_feature::PlacedFeature;
use pumpkin_data::tag::Taggable;
use pumpkin_data::{Block, BlockId, tag};
use pumpkin_util::math::position::BlockPos;
use pumpkin_util::random::{RandomGenerator, xoroshiro128::Xoroshiro};
use pumpkin_world::generation::feature::configured_features::{
    CONFIGURED_FEATURES, ConfiguredFeature,
};
use std::sync::Arc;

pub struct FungusBlock;

impl BlockMetadata for FungusBlock {
    fn ids() -> Box<[BlockId]> {
        [BlockId::CRIMSON_FUNGUS, BlockId::WARPED_FUNGUS].into()
    }
}

impl BlockBehaviour for FungusBlock {
    fn can_place_at(&self, args: CanPlaceAtArgs<'_>) -> bool {
        let block_below = args.block_accessor.get_block(&args.position.down());
        if args.block == &Block::WARPED_FUNGUS {
            block_below.has_tag(&tag::Block::MINECRAFT_SUPPORTS_WARPED_FUNGUS)
        } else {
            block_below.has_tag(&tag::Block::MINECRAFT_SUPPORTS_CRIMSON_FUNGUS)
        }
    }

    fn get_state_for_neighbor_update(
        &self,
        args: GetStateForNeighborUpdateArgs<'_>,
    ) -> BlockStateId {
        let block_below = args.world.get_block(&args.position.down());
        let can_survive = if args.block == &Block::WARPED_FUNGUS {
            block_below.has_tag(&tag::Block::MINECRAFT_SUPPORTS_WARPED_FUNGUS)
        } else {
            block_below.has_tag(&tag::Block::MINECRAFT_SUPPORTS_CRIMSON_FUNGUS)
        };
        if !can_survive {
            return Block::AIR.default_state.id;
        }
        args.state_id
    }

    fn is_valid_bonemeal_target(&self, args: BonemealArgs<'_>) -> bool {
        let nylium = if args.block == &Block::WARPED_FUNGUS {
            &Block::WARPED_NYLIUM
        } else {
            &Block::CRIMSON_NYLIUM
        };
        args.world.get_block(&args.position.down()) == nylium
            && args.world.is_in_height_limit(args.position.up().0.y)
    }

    fn is_bonemeal_success(&self, _args: BonemealArgs<'_>) -> bool {
        rand::random::<f32>() < 0.4
    }

    fn perform_bonemeal(&self, args: BonemealArgs<'_>) {
        let event = StructureGrowEvent::new(*args.position, TreeType::Custom, true);
        if args
            .world
            .fire_block_event(args.position, args.block, event)
            .is_none()
        {
            return;
        }
        let (key, placed) = if args.block == &Block::WARPED_FUNGUS {
            (FeatureKey::WarpedFungusPlanted, PlacedFeature::WarpedFungi)
        } else {
            (
                FeatureKey::CrimsonFungusPlanted,
                PlacedFeature::CrimsonFungi,
            )
        };
        place_feature(args.world, *args.position, key, placed);
    }
}

#[cfg(test)]
mod tests {
    use pumpkin_data::dimension::Dimension;
    use pumpkin_util::math::position::BlockPos;
    use pumpkin_world::{chunk::ChunkData, world::BlockFlags};

    use super::*;
    use crate::test_support::TestServer;

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn bone_meal_grows_a_huge_fungus_only_on_its_own_nylium() {
        let server = TestServer::new();
        let world = server.get_world_from_dimension(&Dimension::THE_NETHER);
        for x in -1..=1 {
            for z in -1..=1 {
                world
                    .level
                    .loaded_chunks
                    .insert((x, z).into(), ChunkData::empty_sync(x, z));
            }
        }
        for (y, block, own, other, stem) in [
            (
                40,
                &Block::CRIMSON_FUNGUS,
                &Block::CRIMSON_NYLIUM,
                &Block::WARPED_NYLIUM,
                &Block::CRIMSON_STEM,
            ),
            (
                90,
                &Block::WARPED_FUNGUS,
                &Block::WARPED_NYLIUM,
                &Block::CRIMSON_NYLIUM,
                &Block::WARPED_STEM,
            ),
        ] {
            let pos = BlockPos::new(8, y, 8);
            let args = || BonemealArgs {
                world: &world,
                block,
                state_id: block.default_state.id,
                position: &pos,
            };
            let flags = BlockFlags::NOTIFY_LISTENERS;
            world.set_block_state(&pos, block.default_state.id, flags);
            world.set_block_state(&pos.down(), other.default_state.id, flags);
            assert!(!FungusBlock.is_valid_bonemeal_target(args()));
            world.set_block_state(&pos.down(), own.default_state.id, flags);
            assert!(FungusBlock.is_valid_bonemeal_target(args()));

            FungusBlock.perform_bonemeal(args());
            for dy in 0..4 {
                assert_eq!(world.get_block(&pos.up_height(dy)), stem, "{}", block.name);
            }

            // Without room below the build limit the bone meal is refused.
            let mut top = pos;
            while world.is_in_build_limit(top) {
                top = top.up();
            }
            let top = top.down();
            world.set_block_state(&top.down(), own.default_state.id, flags);
            world.set_block_state(&top, block.default_state.id, flags);
            assert!(!FungusBlock.is_valid_bonemeal_target(BonemealArgs {
                position: &top,
                ..args()
            }));
        }
    }

    fn is_valid_bonemeal_target(&self, args: BonemealArgs<'_>) -> bool {
        // Other than for placing it, only its own nylium counts.
        let nylium = if args.block == &Block::WARPED_FUNGUS {
            &Block::WARPED_NYLIUM
        } else {
            &Block::CRIMSON_NYLIUM
        };
        args.world.get_block(&args.position.down()) == nylium
            && args.world.is_in_height_limit(args.position.up().0.y)
    }

    fn is_bonemeal_success(&self, _args: BonemealArgs<'_>) -> bool {
        rand::random::<f32>() < 0.4
    }

    fn perform_bonemeal(&self, args: BonemealArgs<'_>) {
        grow(args.world, args.position, args.block);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entity::ai::test_support;
    use crate::plugin::{EventPriority, EventRwHandler};
    use crate::server::Server;
    use futures::future::BoxFuture;
    use pumpkin_data::dimension::Dimension;
    use pumpkin_world::chunk::ChunkData;
    use pumpkin_world::world::BlockFlags;

    /// Refuses everything below this height.
    struct Gardener(i32);

    impl EventRwHandler<StructureGrowEvent> for Gardener {
        fn handle<'a>(
            &'a self,
            _server: &'a Arc<Server>,
            event: &'a mut StructureGrowEvent,
        ) -> BoxFuture<'a, ()> {
            event.cancelled = event.block_pos.0.y < self.0;
            Box::pin(std::future::ready(()))
        }
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_fungus_becomes_huge() -> Result<(), Box<dyn std::error::Error>> {
        let folder = tempfile::tempdir()?;
        let server = test_support::server(&folder).await?;
        let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
        for (x, z) in (-1..=1).flat_map(|x| (-1..=1).map(move |z| (x, z))) {
            let chunk = ChunkData::empty_sync(x, z);
            let place = pumpkin_util::math::vector2::Vector2::new(x, z);
            world.level.loaded_chunks.insert(place, chunk);
        }
        let manager = &server.plugin_manager;
        manager.register_blocking(Arc::new(Gardener(80)), EventPriority::Normal, None);
        for (fungus, nylium, stem) in [
            (
                &Block::CRIMSON_FUNGUS,
                &Block::CRIMSON_NYLIUM,
                &Block::CRIMSON_STEM,
            ),
            (
                &Block::WARPED_FUNGUS,
                &Block::WARPED_NYLIUM,
                &Block::WARPED_STEM,
            ),
        ] {
            for (y, grown) in [(70, fungus), (90, stem)] {
                let position = BlockPos::new(8, y, 8);
                for (place, block) in [(position.down(), nylium), (position, fungus)] {
                    let state = block.default_state.id;
                    world.set_block_state(&place, state, BlockFlags::FORCE_STATE);
                }
                let args = || BonemealArgs {
                    world: &world,
                    block: fungus,
                    position: &position,
                    state_id: fungus.default_state.id,
                };
                assert!(FungusBlock.is_valid_bonemeal_target(args()));
                FungusBlock.perform_bonemeal(args());
                assert_eq!(world.get_block(&position), grown);
            }
            let soil = BlockPos::new(8, 69, 8);
            let state = Block::SOUL_SOIL.default_state.id;
            world.set_block_state(&soil, state, BlockFlags::FORCE_STATE);
            assert!(!FungusBlock.is_valid_bonemeal_target(BonemealArgs {
                world: &world,
                block: fungus,
                position: &soil.up(),
                state_id: fungus.default_state.id,
            }));
            // Room for the next one.
            for y in 69..130 {
                let place = BlockPos::new(8, y, 8);
                world.set_block_state(&place, BlockStateId::AIR, BlockFlags::FORCE_STATE);
            }
        }
        server.shutdown().await;
        Ok(())
    }
}
