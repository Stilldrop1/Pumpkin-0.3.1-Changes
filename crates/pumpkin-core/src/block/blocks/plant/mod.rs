use pumpkin_data::{Block, BlockStateId, tag, tag::Taggable};
use pumpkin_util::math::position::BlockPos;
use pumpkin_world::world::{BlockAccessor, BlockFlags};
use std::sync::Arc;

use crate::mods::hooks::Call;
use crate::mods::questions::{self, PLANT_GROWING};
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

/// Whether a plant grows now. `chance` says what it does without mods.
fn may_grow(world: &World, pos: &BlockPos, chance: bool) -> bool {
    let data = |data: Call| data.with(pos).with(&world.get_block_state_id(pos));
    questions::decide(world, PLANT_GROWING, data, chance)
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

    /// Wheat becomes carrots when it grows.
    struct Carrots;

    impl EventRwHandler<BlockGrowEvent> for Carrots {
        fn handle<'a>(
            &'a self,
            _server: &'a Arc<Server>,
            event: &'a mut BlockGrowEvent,
        ) -> BoxFuture<'a, ()> {
            Box::pin(async move { event.new_state_id = Block::CARROTS.default_state.id })
        }
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn mods_stop_force_and_replace_growth() -> Result<(), Box<dyn std::error::Error>> {
        use crate::mods::Answer::{No, Usual, Yes};
        use crate::mods::questions::{PLANT_GROWING, TREE_GROWING, tests::Answers, tests::bytes};
        use pumpkin_data::block_properties::OakSaplingLikeProperties;

        let crop = BlockPos::new(8, 70, 8);
        let tree = BlockPos::new(8, 80, 8);
        let birch = bytes(&Some("minecraft:birch".to_owned()));
        let own = (TREE_GROWING, Usual, birch);
        for (answers, wheat, sapling) in [
            (
                vec![(PLANT_GROWING, No, Vec::new())],
                &Block::WHEAT,
                &Block::OAK_SAPLING,
            ),
            (
                vec![(PLANT_GROWING, Yes, Vec::new())],
                &Block::WHEAT,
                &Block::OAK_LOG,
            ),
            (
                vec![
                    (PLANT_GROWING, Yes, Vec::new()),
                    (TREE_GROWING, No, Vec::new()),
                ],
                &Block::WHEAT,
                &Block::OAK_SAPLING,
            ),
            (
                vec![(PLANT_GROWING, Yes, Vec::new()), own],
                &Block::CARROTS,
                &Block::BIRCH_LOG,
            ),
        ] {
            let stops = answers[0].1 == No;
            let folder = tempfile::tempdir()?;
            let mods = Arc::new(Answers {
                answers,
                news: std::sync::Mutex::default(),
            });
            let server = test_support::server_with_mods(&folder, mods).await?;
            let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
            crate::test_support::load_around(&world, crop.chunk_position());
            if wheat == &Block::CARROTS {
                server
                    .plugin_manager
                    .register_blocking::<BlockGrowEvent, _>(
                        Arc::new(Carrots),
                        EventPriority::Normal,
                        None,
                    );
            }
            let mut ready = OakSaplingLikeProperties::default(&Block::OAK_SAPLING);
            ready.stage = 1;
            let first = Block::WHEAT.default_state.id;
            for (place, state) in [
                (crop.down(), Block::FARMLAND.default_state.id),
                (crop, first),
                (tree.down(), Block::DIRT.default_state.id),
                (tree, ready.to_state_id(&Block::OAK_SAPLING)),
            ] {
                world.set_block_state(&place, state, BlockFlags::FORCE_STATE);
                world.set_sky_light_level(&place, 15);
                world.set_sky_light_level(&place.up(), 15);
            }
            let tick = |place: &BlockPos| {
                let state_id = world.get_block_state_id(place);
                let block = Block::from_state_id(state_id);
                if let Some(behavior) = world.block_registry.get_pumpkin_block(block.id) {
                    behavior.random_tick(RandomTickArgs {
                        world: &world,
                        block,
                        state_id,
                        position: place,
                    });
                }
            };
            // One tick is enough if it is forced. Otherwise it would grow in one of 300.
            for _ in 0..if stops { 300 } else { 1 } {
                tick(&crop);
                tick(&tree);
            }
            assert_eq!(world.get_block(&crop), wheat);
            assert_eq!(world.get_block_state_id(&crop) == first, stops);
            assert_eq!(world.get_block(&tree), sapling);
            server.shutdown().await;
        }
        Ok(())
    }
}
