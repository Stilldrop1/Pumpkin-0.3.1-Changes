use crate::block::GetStateForNeighborUpdateArgs;
use crate::block::{BlockBehaviour, BlockMetadata, BonemealArgs, CanPlaceAtArgs};
use crate::plugin::api::events::world::structure_grow::{StructureGrowEvent, TreeType};
use crate::world::World;
use crate::world::generation_cache::WorldGenerationCache;
use pumpkin_data::BlockStateId;
use pumpkin_data::configured_feature::ConfiguredFeature as FeatureKey;
use pumpkin_data::tag::Taggable;
use pumpkin_data::{Block, BlockId, tag};
use pumpkin_util::math::position::BlockPos;
use pumpkin_util::random::{RandomGenerator, xoroshiro128::Xoroshiro};
use pumpkin_world::generation::feature::configured_features::{
    CONFIGURED_FEATURES, ConfiguredFeature,
};
use std::sync::Arc;

pub struct FungusBlock;

/// Turns the fungus into a huge one, unless a plugin is against it.
fn grow(world: &Arc<World>, position: &BlockPos, block: &Block) {
    let event = StructureGrowEvent::new(*position, TreeType::Custom, true);
    if world.fire_block_event(position, block, event).is_none() {
        return;
    }
    let key = if block == &Block::WARPED_FUNGUS {
        FeatureKey::WarpedFungusPlanted
    } else {
        FeatureKey::CrimsonFungusPlanted
    };
    let Some(ConfiguredFeature::HugeFungus(fungus)) = CONFIGURED_FEATURES.get(&key) else {
        return;
    };
    let portal = world.level.world_portal.load_full();
    let Some(portal) = portal.as_ref() else {
        return;
    };
    let mut random = RandomGenerator::Xoroshiro(Xoroshiro::from_seed(rand::random()));
    let mut cache = WorldGenerationCache::new(world.clone(), position);
    if fungus.generate(&mut cache, &**portal, &mut random, *position) {
        cache.apply();
    }
}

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
