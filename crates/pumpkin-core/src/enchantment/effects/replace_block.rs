use std::sync::Arc;

use pumpkin_data::BlockState;
use pumpkin_data::enchantment::ReplaceDiskPredicate;
use pumpkin_data::game_event::GameEvent;
use pumpkin_util::math::position::BlockPos;
use pumpkin_util::math::vector3::Vector3;
use pumpkin_world::world::BlockFlags;

use super::EnchantmentEntityEffectExt;
use super::replace_disk::ReplaceDiskPredicateExt;
use crate::entity::Entity;
use crate::entity::player::Player;
use crate::world::World;
use crate::world::game_event::GameEventContext;

/// Enchantment entity effect that replaces a block at an offset position.
pub struct ReplaceBlock {
    pub offset: Vector3<i32>,
    pub predicate: Option<ReplaceDiskPredicate>,
    pub block_state: &'static BlockState,
    pub trigger_game_event: Option<GameEvent>,
}

impl ReplaceBlock {
    #[must_use]
    pub const fn target_position(&self, origin: Vector3<f64>) -> BlockPos {
        let base_x = origin.x.floor() as i32;
        let base_y = origin.y.floor() as i32;
        let base_z = origin.z.floor() as i32;
        BlockPos::new(
            base_x + self.offset.x,
            base_y + self.offset.y,
            base_z + self.offset.z,
        )
    }
}

/// Sets one block and tells listeners when it changed.
pub(super) fn change_block(
    world: &Arc<World>,
    pos: &BlockPos,
    state: &BlockState,
    entity: Option<&Entity>,
    event: Option<GameEvent>,
) {
    let old = world.set_block_state(pos, state.id, BlockFlags::NOTIFY_ALL);
    if old == state.id {
        return;
    }
    if let Some(event) = event {
        let source = entity.and_then(|entity| world.get_entity_by_id(entity.entity_id));
        world.emit_game_event_with_context(
            event.name(),
            pos.to_centered_f64(),
            &GameEventContext::new(source.as_deref(), None),
        );
    }
}

impl EnchantmentEntityEffectExt for ReplaceBlock {
    fn apply(
        &self,
        world: &Arc<World>,
        _enchantment_level: i32,
        _owner: Option<&Arc<Player>>,
        entity: Option<&Entity>,
        position: Vector3<f64>,
    ) {
        let pos = self.target_position(position);
        let mut predicate = self.predicate.iter();
        if predicate.all(|predicate| predicate.test_world(world, &pos)) {
            change_block(
                world,
                &pos,
                self.block_state,
                entity,
                self.trigger_game_event,
            );
        }
    }
}
