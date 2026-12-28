//! How much an explosion damages blocks and entities (vanilla `ExplosionDamageCalculator`, `SimpleExplosionDamageCalculator`).

use pumpkin_data::{
    Block,
    tag::{Tag, Taggable},
};
use pumpkin_data::{data_maps, tag::RegistryKey};
use pumpkin_util::math::position::BlockPos;

use crate::entity::EntityBase;

use crate::world::World;
use crate::world::explosion::Explosion;

/// How well the block withstands explosions.
///
/// The data map `pumpkin:blast_resistance` of blocks can give a number for it or some of its
/// states.
fn resistance(world: &World, pos: &BlockPos, block: &Block) -> f32 {
    const MAP: &str = "pumpkin:blast_resistance";
    let id = block.id.as_u16();
    let is_there = data_maps::value(RegistryKey::Block, MAP, id).is_some();
    let own = is_there.then(|| data_maps::state_value(MAP, world.get_block_state_id(pos)));
    let own = own.flatten().and_then(|own| own.as_f64());
    own.map_or(block.blast_resistance, |own| own.max(0.0) as f32)
}

/// Defines how damage and block destruction are calculated for an explosion.
pub trait ExplosionDamageCalculator: Send + Sync {
    /// Returns the block's explosion resistance. If None, the block is treated as air/empty.
    fn get_block_explosion_resistance(
        &self,
        _explosion: &Explosion,
        world: &World,
        pos: &BlockPos,
        block: &Block,
        fluid: &pumpkin_data::fluid::FluidState,
    ) -> Option<f32> {
        if block.default_state.is_air() && fluid.is_empty {
            None
        } else {
            Some(fluid.blast_resistance.max(resistance(world, pos, block)))
        }
    }

    /// Returns whether this block should be destroyed / affected by the explosion.
    fn should_block_explode(
        &self,
        _explosion: &Explosion,
        _world: &World,
        _pos: &BlockPos,
        _block: &Block,
        _power: f32,
    ) -> bool {
        true
    }

    /// Returns whether the entity should take damage from the explosion.
    fn should_damage_entity(&self, _explosion: &Explosion, _entity: &dyn EntityBase) -> bool {
        true
    }

    /// Returns knockback multiplier for the given entity (default 1.0).
    fn get_knockback_multiplier(&self, _entity: &dyn EntityBase) -> f32 {
        1.0
    }

    /// Calculates the damage amount to deal to the entity given the exposure.
    fn get_entity_damage_amount(
        &self,
        explosion: &Explosion,
        entity: &dyn EntityBase,
        exposure: f32,
    ) -> f32 {
        let radius = explosion.power as f64 * 2.0;
        let distance = (entity
            .get_entity()
            .pos
            .load()
            .squared_distance_to_vec(&explosion.pos))
        .sqrt()
            / radius;
        let damage_multiplier = (1.0 - distance) * exposure as f64;
        // Vanilla scales by the doubled radius, not the power.
        (f64::midpoint(damage_multiplier * damage_multiplier, damage_multiplier) * 7.0 * radius
            + 1.0) as f32
    }
}

/// Default explosion damage calculator implementing vanilla standard explosion rules.
pub struct DefaultExplosionDamageCalculator;

impl ExplosionDamageCalculator for DefaultExplosionDamageCalculator {}

/// A configurable explosion damage calculator (e.g. for wind charges, mace wind bursts).
pub struct SimpleExplosionDamageCalculator {
    pub explodes_blocks: bool,
    pub damages_entities: bool,
    pub knockback_multiplier: Option<f32>,
    pub immune_blocks: Option<&'static Tag>,
}

impl SimpleExplosionDamageCalculator {
    #[must_use]
    pub const fn new(
        explodes_blocks: bool,
        damages_entities: bool,
        knockback_multiplier: Option<f32>,
        immune_blocks: Option<&'static Tag>,
    ) -> Self {
        Self {
            explodes_blocks,
            damages_entities,
            knockback_multiplier,
            immune_blocks,
        }
    }
}

impl ExplosionDamageCalculator for SimpleExplosionDamageCalculator {
    fn get_block_explosion_resistance(
        &self,
        _explosion: &Explosion,
        world: &World,
        pos: &BlockPos,
        block: &Block,
        fluid: &pumpkin_data::fluid::FluidState,
    ) -> Option<f32> {
        if let Some(immune_tag) = self.immune_blocks {
            return block.has_tag(immune_tag).then_some(3_600_000.0);
        }
        if block.default_state.is_air() && fluid.is_empty {
            None
        } else {
            Some(fluid.blast_resistance.max(resistance(world, pos, block)))
        }
    }

    fn should_block_explode(
        &self,
        _explosion: &Explosion,
        _world: &World,
        _pos: &BlockPos,
        _block: &Block,
        _power: f32,
    ) -> bool {
        self.explodes_blocks
    }

    fn should_damage_entity(&self, _explosion: &Explosion, _entity: &dyn EntityBase) -> bool {
        self.damages_entities
    }

    fn get_knockback_multiplier(&self, _entity: &dyn EntityBase) -> f32 {
        self.knockback_multiplier.unwrap_or(1.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn packs_let_states_withstand_explosions() -> Result<(), Box<dyn std::error::Error>> {
        use crate::entity::ai::test_support::{load_pack, server};
        use pumpkin_data::block_properties::FurnaceLikeProperties;
        use pumpkin_data::dimension::Dimension;
        let folder = tempfile::tempdir()?;
        let server = server(&folder).await?;
        let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
        let values = serde_json::json!({ "values": { "blast_furnace": {
            "states": [{ "when": { "lit": true }, "value": 900 }],
        }, "end_stone_bricks": 7 } });
        load_pack(
            &server,
            &[("pumpkin/data_maps/block/blast_resistance.json", values)],
        )?;
        let chunk = pumpkin_world::chunk::ChunkData::empty_sync(0, 0);
        let pos = BlockPos::new(4, 70, 4);
        world
            .level
            .loaded_chunks
            .insert(pos.chunk_position(), chunk);
        let of = |block: &Block, state| {
            let flags = pumpkin_world::world::BlockFlags::NOTIFY_LISTENERS;
            world.set_block_state(&pos, state, flags);
            resistance(&world, &pos, block)
        };
        let furnace = &Block::BLAST_FURNACE;
        let mut lit = FurnaceLikeProperties::default(furnace);
        assert_eq!(
            of(furnace, lit.to_state_id(furnace)),
            furnace.blast_resistance
        );
        lit.lit = true;
        assert_eq!(of(furnace, lit.to_state_id(furnace)), 900.0);
        assert_eq!(
            of(
                &Block::END_STONE_BRICKS,
                Block::END_STONE_BRICKS.default_state.id
            ),
            7.0
        );
        server.shutdown().await;
        Ok(())
    }
}
