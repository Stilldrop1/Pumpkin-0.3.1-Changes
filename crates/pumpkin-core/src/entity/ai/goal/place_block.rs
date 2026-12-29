use crate::plugin::api::events::entity::entity_place::EntityPlaceEvent;
use std::sync::Weak;

use super::{Goal, to_goal_ticks};
use crate::entity::EntityBase;
use crate::entity::mob::Mob;
use crate::entity::mob::enderman::EndermanEntity;
use crate::entity::predicate::EntityPredicate;
use crate::world::World;
use crate::world::game_event::GameEventContext;
use pumpkin_data::block_properties::is_air;
use pumpkin_data::game_event::GameEvent;
use pumpkin_data::{Block, BlockState, BlockStateId};
use pumpkin_util::math::boundingbox::BoundingBox;
use pumpkin_util::math::position::BlockPos;
use pumpkin_util::resource_location::ToResourceLocation;
use pumpkin_world::world::BlockFlags;
use rand::RngExt;

pub struct PlaceBlockGoal {
    enderman: Weak<EndermanEntity>,
}

impl PlaceBlockGoal {
    #[must_use]
    pub const fn new(enderman: Weak<EndermanEntity>) -> Self {
        Self { enderman }
    }
}

impl Goal for PlaceBlockGoal {
    fn can_start(&mut self, mob: &dyn Mob) -> bool {
        let Some(enderman) = self.enderman.upgrade() else {
            return false;
        };
        if enderman.get_carried_block().is_none() {
            return false;
        }

        let entity = &mob.get_mob_entity().living_entity.entity;
        let world = entity.world.load();
        if !world.may_grief(entity) {
            return false;
        }

        if mob.get_random().random_range(0..to_goal_ticks(2000)) != 0 {
            return false;
        }

        true
    }

    fn tick(&mut self, mob: &dyn Mob) {
        let Some(enderman) = self.enderman.upgrade() else {
            return;
        };
        let entity = &mob.get_mob_entity().living_entity.entity;
        let pos = entity.pos.load();

        let (bx, by, bz) = {
            let mut rng = mob.get_random();
            (
                (pos.x - 1.0 + rng.random::<f64>() * 2.0).floor() as i32,
                (pos.y + rng.random::<f64>() * 2.0).floor() as i32,
                (pos.z - 1.0 + rng.random::<f64>() * 2.0).floor() as i32,
            )
        };

        let world = entity.world.load_full();
        let target_pos = BlockPos::new(bx, by, bz);
        let target_state_id = world.get_block_state_id(&target_pos);
        let below_pos = target_pos.down();
        let (below_block, below_state) = world.get_block_and_state(&below_pos);
        let Some(carried) = enderman.get_carried_block() else {
            return;
        };
        let carried = world.update_from_neighbor_shapes(carried, &target_pos);
        if !self.can_place_block(
            &world,
            &target_pos,
            carried,
            target_state_id,
            below_block,
            below_state,
        ) {
            return;
        }

        let event = || {
            let block = Block::from_state_id(carried).to_resource_location();
            EntityPlaceEvent::new(entity.entity_id, target_pos, block)
        };
        if world.cancelled_by_plugin(event) {
            return;
        }
        world.set_block_state(&target_pos, carried, BlockFlags::NOTIFY_ALL);
        let source: &dyn EntityBase = enderman.as_ref();
        world.emit_game_event_with_context(
            GameEvent::BlockPlace.name(),
            target_pos.to_f64(),
            &GameEventContext::new(Some(source), None),
        );
        enderman.set_carried_block(None);
    }
}

impl PlaceBlockGoal {
    fn can_place_block(
        &self,
        world: &World,
        pos: &BlockPos,
        carried: BlockStateId,
        target_state_id: BlockStateId,
        below_block: &Block,
        below_state: &BlockState,
    ) -> bool {
        if !is_air(target_state_id)
            || !below_state.is_solid()
            || !below_state.is_full_cube()
            || below_block == &Block::BEDROCK
            || world.has_live_tag(below_block, "#pumpkin:enderman_place_on_blacklist")
        {
            return false;
        }
        let (block, state) = BlockState::from_id_with_block(carried);
        if !world.block_registry.can_place_at(
            None,
            Some(world),
            world,
            None,
            block,
            state,
            pos,
            None,
            None,
        ) {
            return false;
        }
        let Some(enderman) = self.enderman.upgrade() else {
            return false;
        };
        let enderman_id = enderman.mob_entity.living_entity.entity.entity_id;
        !world
            .get_all_at_box(&BoundingBox::from_block(pos))
            .iter()
            .any(|other| {
                other.get_entity().entity_id != enderman_id
                    && EntityPredicate::ExceptSpectator.test(other.get_entity())
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entity::Entity;
    use crate::entity::ai::test_support::{load_pack, server};
    use pumpkin_data::{dimension::Dimension, entity::EntityType};
    use pumpkin_world::chunk::ChunkData;
    use std::sync::Arc;

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn packs_say_where_an_enderman_puts_nothing() -> Result<(), Box<dyn std::error::Error>> {
        let folder = tempfile::tempdir()?;
        let server = server(&folder).await?;
        let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
        let pos = BlockPos::new(8, 64, 8);
        let chunk = ChunkData::empty_sync(0, 0);
        world
            .level
            .loaded_chunks
            .insert(pos.chunk_position(), chunk);
        let place = pos.to_centered_f64();
        let body = Entity::new(world.clone(), place, &EntityType::ENDERMAN);
        let enderman = EndermanEntity::new(body);
        let goal = PlaceBlockGoal::new(Arc::downgrade(&enderman));
        let fits = |below: &Block| {
            let (carried, air) = (Block::DIRT.default_state.id, Block::AIR.default_state.id);
            goal.can_place_block(&world, &pos, carried, air, below, below.default_state)
        };
        assert!(fits(&Block::TUFF) && fits(&Block::STONE) && !fits(&Block::BEDROCK));
        let list = "pumpkin/tags/block/enderman_place_on_blacklist.json";
        load_pack(&server, &[(list, serde_json::json!({"values": ["tuff"]}))])?;
        assert!(!fits(&Block::TUFF) && fits(&Block::STONE) && !fits(&Block::BEDROCK));
        load_pack(&server, &[])?;
        assert!(fits(&Block::TUFF));
        server.shutdown().await;
        Ok(())
    }
}
