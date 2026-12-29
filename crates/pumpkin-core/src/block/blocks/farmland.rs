use pumpkin_data::entity::EntityType;
use std::sync::Arc;

use crate::block::{
    BlockBehaviour, CanPlaceAtArgs, GetStateForNeighborUpdateArgs, OnLandedUponArgs, OnPlaceArgs,
    OnScheduledTickArgs, PathComputationType, RandomTickArgs,
};
use crate::plugin::api::events::entity::entity_change_block::EntityChangeBlockEvent;
use crate::world::World;
use pumpkin_data::block_properties::FarmlandLikeProperties;
use pumpkin_data::tag;
use pumpkin_data::tag::Taggable;
use pumpkin_data::{Block, BlockDirection, BlockState, BlockStateId};
use pumpkin_macros::pumpkin_block;
use pumpkin_util::math::position::BlockPos;
use pumpkin_util::math::vector3::Vector3;
use pumpkin_world::tick::TickPriority;
use pumpkin_world::world::BlockAccessor;
use pumpkin_world::world::BlockFlags;
use rand::RngExt;

type FarmlandProperties = FarmlandLikeProperties;

#[pumpkin_block("minecraft:farmland")]
pub struct FarmlandBlock;

impl BlockBehaviour for FarmlandBlock {
    fn on_scheduled_tick(&self, args: OnScheduledTickArgs<'_>) {
        // TODO: push up entities
        if !can_place_at(args.world.as_ref(), args.position) {
            args.world.set_block_state(
                args.position,
                Block::DIRT.default_state.id,
                BlockFlags::NOTIFY_ALL,
            );
        }
    }

    fn on_place(&self, args: OnPlaceArgs<'_>) -> BlockStateId {
        if !can_place_at(args.world, args.position) {
            return Block::DIRT.default_state.id;
        }
        args.block.default_state.id
    }

    fn get_state_for_neighbor_update(
        &self,
        args: GetStateForNeighborUpdateArgs<'_>,
    ) -> BlockStateId {
        if args.direction == BlockDirection::Up && !can_place_at(args.world, args.position) {
            args.world
                .schedule_block_tick(args.block, *args.position, 1, TickPriority::Normal);
        }
        args.state_id
    }

    fn can_place_at(&self, args: CanPlaceAtArgs<'_>) -> bool {
        can_place_at(args.block_accessor, args.position)
    }

    fn on_landed_upon(&self, args: OnLandedUponArgs<'_>) {
        if args.entity.get_living_entity().is_some() {
            let entity = args.entity.get_entity();
            let pos = entity.get_supporting_block_pos().unwrap_or_else(|| {
                let entity_pos = entity.pos.load();
                BlockPos(Vector3::new(
                    entity_pos.x.floor() as i32,
                    (entity_pos.y - 0.2).floor() as i32,
                    entity_pos.z.floor() as i32,
                ))
            });
            if args.world.get_block(&pos) == &Block::FARMLAND
                && f64::from(rand::rng().random::<f32>()) < args.fall_distance - 0.5
            {
                let can_trample = args.entity.get_player().map_or_else(
                    || mob_tramples(args.world, entity.entity_type),
                    |player| !args.world.is_in_spawn_protection(player, &pos),
                );
                let dim = entity.entity_dimension.load();
                if can_trample
                    && dim.width * dim.width * dim.height > 0.512
                    && !args.world.cancelled_by_plugin(|| {
                        EntityChangeBlockEvent::new(
                            entity.entity_id,
                            pos,
                            "minecraft:dirt".to_string(),
                        )
                    })
                {
                    args.world.set_block_state(
                        &pos,
                        Block::DIRT.default_state.id,
                        BlockFlags::NOTIFY_ALL,
                    );
                }
            }
        }
        args.entity
            .cause_fall_damage(args.entity, args.fall_distance, 1.0);
    }

    fn random_tick(&self, args: RandomTickArgs<'_>) {
        let mut props = FarmlandProperties::from_state_id(args.state_id);
        if args.world.is_raining_at(&args.position.up())
            || is_water_nearby(args.world, args.position)
        {
            if props.moisture < 7 {
                let event =
                    crate::plugin::api::events::block::moisture_change::MoistureChangeEvent::new(
                        *args.position,
                        args.world.clone(),
                        7,
                    );
                let Some(event) = args
                    .world
                    .fire_block_event(args.position, args.block, event)
                else {
                    return;
                };
                props.moisture = event.new_moisture.clamp(0, 7) as u8;
                args.world.set_block_state(
                    args.position,
                    props.to_state_id(args.block),
                    BlockFlags::NOTIFY_LISTENERS,
                );
            }
        } else if props.moisture == 0 {
            if !args
                .world
                .get_block(&args.position.up())
                .has_tag(&tag::Block::MINECRAFT_MAINTAINS_FARMLAND)
                && args.world.may_block_fade(args.position)
            {
                //TODO push entities up
                args.world.set_block_state(
                    args.position,
                    Block::DIRT.default_state.id,
                    BlockFlags::NOTIFY_ALL,
                );
            }
        } else {
            let event =
                crate::plugin::api::events::block::moisture_change::MoistureChangeEvent::new(
                    *args.position,
                    args.world.clone(),
                    (props.moisture as i32 - 1).clamp(0, 7),
                );
            let Some(event) = args
                .world
                .fire_block_event(args.position, args.block, event)
            else {
                return;
            };
            props.moisture = event.new_moisture.clamp(0, 7) as u8;
            args.world.set_block_state(
                args.position,
                props.to_state_id(args.block),
                BlockFlags::NOTIFY_LISTENERS,
            );
        }
    }

    fn is_pathfindable(&self, _state: &BlockState, _computation_type: PathComputationType) -> bool {
        false
    }
}

fn can_place_at(world: &dyn BlockAccessor, block_pos: &BlockPos) -> bool {
    let above_pos = block_pos.up();
    let state = world.get_block_state(&above_pos);
    !state.is_solid()
        || world
            .get_block(&above_pos)
            .has_tag(&tag::Block::MINECRAFT_MAINTAINS_FARMLAND)
}

/// Whether mobs of this kind turn farmland into dirt.
fn mob_tramples(world: &World, kind: &EntityType) -> bool {
    world.level_info.load().game_rules.mob_griefing
        && !world.has_live_tag(kind, "#pumpkin:spares_farmland")
}

fn is_water_nearby(world: &Arc<World>, block_pos: &BlockPos) -> bool {
    for dx in -4..=4 {
        for dy in 0..=1 {
            for dz in -4..=4 {
                let check_pos = block_pos.offset(Vector3 {
                    x: dx,
                    y: dy,
                    z: dz,
                });
                if world.get_fluid(&check_pos).hydrates() {
                    return true;
                }
            }
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        entity::ai::test_support::java_sound_recipient,
        plugin::{BoxFuture, EventPriority, EventRwHandler},
        server::Server,
        test_support::TestServer,
    };
    use pumpkin_data::dimension::Dimension;
    use pumpkin_world::chunk::ChunkData;

    struct KeepFarmland;

    impl EventRwHandler<EntityChangeBlockEvent> for KeepFarmland {
        fn handle<'a>(
            &'a self,
            _: &'a Arc<Server>,
            event: &'a mut EntityChangeBlockEvent,
        ) -> BoxFuture<'a, ()> {
            Box::pin(async move { event.cancelled = event.new_block == "minecraft:dirt" })
        }
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_plugin_can_stop_trampling() {
        let server = TestServer::new();
        let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
        let pos = BlockPos::new(8, 64, 8);
        world
            .level
            .loaded_chunks
            .insert(pos.chunk_position(), ChunkData::empty_sync(0, 0));
        let (player, _peer) = java_sound_recipient(&server, &world, "Jumper").unwrap();
        // Operators may build in the spawn protection.
        player
            .permission_lvl
            .store(pumpkin_util::permission::PermissionLvl::Four);
        player
            .living_entity
            .entity
            .set_pos(Vector3::new(8.5, 65.0, 8.5));
        let farmland = Block::FARMLAND.default_state.id;
        let land = || {
            world.set_block_state(&pos, farmland, BlockFlags::empty());
            FarmlandBlock.on_landed_upon(OnLandedUponArgs {
                world: &world,
                block: &Block::FARMLAND,
                fall_distance: 2.0,
                entity: player.as_ref(),
            });
            world.get_block(&pos)
        };

        assert_eq!(land(), &Block::DIRT);
        server.plugin_manager.register_blocking(
            Arc::new(KeepFarmland),
            EventPriority::Normal,
            None,
        );
        assert_eq!(land(), &Block::FARMLAND);
        server.shutdown().await;
    }
}

#[cfg(test)]
mod more_tests {
    use super::*;

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn packs_choose_mobs_that_spare_farmland() -> Result<(), Box<dyn std::error::Error>> {
        use crate::entity::ai::test_support::{load_pack, server};
        use pumpkin_data::dimension::Dimension;
        let folder = tempfile::tempdir()?;
        let server = server(&folder).await?;
        let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
        let values = serde_json::json!({ "values": ["cow"] });
        load_pack(
            &server,
            &[("pumpkin/tags/entity_type/spares_farmland.json", values)],
        )?;
        assert!(mob_tramples(&world, &EntityType::PIG));
        assert!(!mob_tramples(&world, &EntityType::COW));
        server.shutdown().await;
        Ok(())
    }
}
