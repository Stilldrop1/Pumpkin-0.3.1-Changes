use std::sync::Arc;

use pumpkin_data::game_event::GameEvent;
use pumpkin_util::math::position::BlockPos;
use pumpkin_util::math::vector3::Vector3;

use super::EnchantmentEntityEffectExt;
use super::replace_block::change_block;
use crate::entity::Entity;
use crate::entity::player::Player;
use crate::world::World;

/// Enchantment entity effect that sets block properties at an offset position.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SetBlockProperties {
    pub properties: Vec<(String, String)>,
    pub offset: Vector3<i32>,
    pub trigger_game_event: Option<GameEvent>,
}

impl SetBlockProperties {
    #[must_use]
    pub const fn new(
        properties: Vec<(String, String)>,
        offset: Vector3<i32>,
        trigger_game_event: Option<GameEvent>,
    ) -> Self {
        Self {
            properties,
            offset,
            trigger_game_event,
        }
    }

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

    pub fn apply(
        &self,
        world: &Arc<World>,
        _enchantment_level: i32,
        _owner: Option<&Arc<Player>>,
        entity: Option<&Entity>,
        position: Vector3<f64>,
    ) {
        let target = self.target_position(position);
        let block = world.get_block(&target);
        let mut values: Vec<_> = block
            .property_values(world.get_block_state_id(&target))
            .collect();
        for (key, value) in &self.properties {
            // Blocks without the property keep their state.
            let Ok(property) = block.parse_property(key, value) else {
                continue;
            };
            for slot in &mut values {
                if slot.key_str() == property.key_str() {
                    *slot = property;
                }
            }
        }
        if let Some(state) = block.state_from_properties(&values) {
            change_block(world, &target, state, entity, self.trigger_game_event);
        }
    }
}

impl EnchantmentEntityEffectExt for SetBlockProperties {
    fn apply(
        &self,
        world: &Arc<World>,
        enchantment_level: i32,
        owner: Option<&Arc<Player>>,
        entity: Option<&Entity>,
        position: Vector3<f64>,
    ) {
        self.apply(world, enchantment_level, owner, entity, position);
    }
}
