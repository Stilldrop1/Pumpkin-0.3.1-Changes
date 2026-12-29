use std::sync::Arc;

use pumpkin_data::entity::EntityType;

use crate::entity::EntityBase;
use crate::entity::ai::brain::BrainState;
use crate::entity::ai::brain::memory::types;
use crate::entity::ai::brain::sensing::golem::golem_detected;
use crate::entity::passive::iron_golem::IronGolemEntity;
use crate::entity::spawn_util::{SpawnStrategy, try_spawn_mob};
use crate::world::World;

use super::VillagerEntity;

const GOLEM_SPAWN_ATTEMPTS: i32 = 10;
const GOLEM_SPAWN_RANGE_XZ: i32 = 8;
const GOLEM_SPAWN_RANGE_Y: i32 = 6;
const VILLAGER_SEARCH_INFLATE: f64 = 10.0;
const VILLAGER_AGREEMENT_LIMIT: usize = 5;
const LAST_SLEPT_SPAWN_WINDOW: i64 = 24_000;

impl VillagerEntity {
    #[must_use]
    pub fn wants_to_spawn_golem(&self, state: &BrainState, game_time: i64) -> bool {
        let slept_recently = state
            .get(types::LAST_SLEPT)
            .is_some_and(|last_slept| game_time - *last_slept < LAST_SLEPT_SPAWN_WINDOW);
        slept_recently && !state.has_memory_value(types::GOLEM_DETECTED_RECENTLY.id())
    }

    pub fn spawn_golem_if_needed(
        &self,
        state: &mut BrainState,
        world: &Arc<World>,
        timestamp: i64,
        villagers_needed_to_agree: i32,
    ) {
        if !self.wants_to_spawn_golem(state, timestamp) {
            return;
        }
        let search_box = self.get_entity().bounding_box.load().expand(
            VILLAGER_SEARCH_INFLATE,
            VILLAGER_SEARCH_INFLATE,
            VILLAGER_SEARCH_INFLATE,
        );
        let nearby_villagers: Vec<_> = world
            .get_entities_at_box(&search_box)
            .into_iter()
            .filter(|entity| entity.get_entity().entity_type == &EntityType::VILLAGER)
            .collect();
        let self_id = self.get_entity().entity_id;
        let mut agreeing = 0;
        for entity in &nearby_villagers {
            if agreeing >= VILLAGER_AGREEMENT_LIMIT {
                break;
            }
            let wants_golem = if entity.get_entity().entity_id == self_id {
                self.wants_to_spawn_golem(state, timestamp)
            } else if let Some(villager) = entity.cast_any().downcast_ref::<Self>() {
                villager.mob_entity.with_brain(villager, |brain| {
                    villager.wants_to_spawn_golem(brain, timestamp)
                })
            } else {
                false
            };
            if wants_golem {
                agreeing += 1;
            }
        }
        if agreeing < villagers_needed_to_agree as usize {
            return;
        }
        let block_position = self.get_entity().block_pos.load();
        if try_spawn_mob(
            &EntityType::IRON_GOLEM,
            IronGolemEntity::new,
            world,
            &block_position,
            GOLEM_SPAWN_ATTEMPTS,
            GOLEM_SPAWN_RANGE_XZ,
            GOLEM_SPAWN_RANGE_Y,
            SpawnStrategy::LegacyIronGolem,
            false,
        )
        .is_none()
        {
            return;
        }
        for entity in &nearby_villagers {
            if entity.get_entity().entity_id == self_id {
                golem_detected(state);
            } else if let Some(villager) = entity.cast_any().downcast_ref::<Self>() {
                villager
                    .mob_entity
                    .with_brain(villager, |brain| golem_detected(brain));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entity::ai::test_support;
    use crate::entity::r#type::from_type;
    use pumpkin_data::{Block, dimension::Dimension};
    use pumpkin_util::math::{position::BlockPos, vector2::Vector2, vector3::Vector3};
    use pumpkin_world::{chunk::ChunkData, world::BlockFlags};

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    /// Villagers over a stone floor that is under water, or under slabs.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn an_iron_farm_in_water_makes_golems() -> TestResult {
        for (fluid, works) in [(&Block::WATER, true), (&Block::STONE_SLAB, false)] {
            let folder = tempfile::tempdir()?;
            let server = test_support::server(&folder).await?;
            let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
            for x in -1..=1 {
                for z in -1..=1 {
                    let chunks = &world.level.loaded_chunks;
                    chunks.insert(Vector2::new(x, z), ChunkData::empty_sync(x, z));
                }
            }
            for x in 0..16 {
                for z in 0..16 {
                    for (y, block) in [(69, &Block::STONE), (70, fluid)] {
                        let state = block.default_state.id;
                        let place = BlockPos::new(x, y, z);
                        world.set_block_state(&place, state, BlockFlags::FORCE_STATE);
                    }
                }
            }
            let mut villagers = Vec::new();
            for x in [6.5, 8.5, 10.5] {
                let place = Vector3::new(x, 73.0, 8.5);
                let id = uuid::Uuid::new_v4();
                let villager = from_type(&EntityType::VILLAGER, place, &world, id);
                assert!(world.spawn_entity(villager.clone()));
                villagers.push(villager);
            }
            for villager in &villagers {
                let villager = villager.cast_any().downcast_ref::<VillagerEntity>();
                let villager = villager.ok_or("a villager")?;
                villager.mob_entity.with_brain(villager, |brain| {
                    brain.set(types::LAST_SLEPT, 0);
                });
            }
            let first = villagers[0].cast_any().downcast_ref::<VillagerEntity>();
            let first = first.ok_or("a villager")?;
            // Each try looks at ten random places.
            for _ in 0..20 {
                first.mob_entity.with_brain(first, |brain| {
                    first.spawn_golem_if_needed(brain, &world, 100, 3);
                });
            }
            let entities = world.entities.load();
            let golems: Vec<_> = entities
                .iter()
                .filter(|entity| entity.get_entity().entity_type == &EntityType::IRON_GOLEM)
                .collect();
            // After the first one they all know that there is a golem.
            assert_eq!(golems.len(), usize::from(works), "{}", fluid.name);
            if let Some(golem) = golems.first() {
                let place = golem.get_entity().block_pos.load();
                assert_eq!(world.get_block(&place), &Block::WATER);
            }
            server.shutdown().await;
        }
        Ok(())
    }
}
