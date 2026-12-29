use pumpkin_data::data_maps;
use pumpkin_data::entity::EntityType;
use pumpkin_data::tag::RegistryKey;

use super::super::BrainTick;
use super::super::memory::{MemoryModuleId, types};
use super::Sensor;

const REQUIRES: [MemoryModuleId; 2] = [
    types::NEAREST_HOSTILE.id(),
    types::NEAREST_VISIBLE_LIVING_ENTITIES.id(),
];

const ACCEPTABLE_DISTANCE_FROM_HOSTILES: &[(&EntityType, f32)] = &[
    (&EntityType::DROWNED, 8.0),
    (&EntityType::EVOKER, 12.0),
    (&EntityType::FROSTBITE, 8.0),
    (&EntityType::HUSK, 8.0),
    (&EntityType::ILLUSIONER, 12.0),
    (&EntityType::PILLAGER, 15.0),
    (&EntityType::RAVAGER, 12.0),
    (&EntityType::VEX, 8.0),
    (&EntityType::VINDICATOR, 10.0),
    (&EntityType::ZOGLIN, 10.0),
    (&EntityType::ZOMBIE, 8.0),
    (&EntityType::ZOMBIE_VILLAGER, 8.0),
];

pub struct VillagerHostilesSensor;

/// Packs can change it with the data map `pumpkin:acceptable_villager_distances` of mobs. `null`
/// is a mob that villagers do not fear. Other mobs of mods are like the vanilla mob they follow.
pub(crate) fn hostile_distance(entity_type: &'static EntityType) -> Option<f32> {
    let map = "pumpkin:acceptable_villager_distances";
    if let Some(own) = data_maps::value(RegistryKey::EntityType, map, entity_type.id) {
        return own.as_f64().map(|distance| distance as f32);
    }
    let entity_type = entity_type.example();
    ACCEPTABLE_DISTANCE_FROM_HOSTILES
        .iter()
        .find_map(|(hostile, distance)| (*hostile == entity_type).then_some(*distance))
}

fn is_matching_entity(entity_type: &'static EntityType, squared_distance: f64) -> bool {
    hostile_distance(entity_type)
        .is_some_and(|distance| squared_distance <= f64::from(distance * distance))
}

impl Sensor for VillagerHostilesSensor {
    fn requires(&self) -> &'static [MemoryModuleId] {
        &REQUIRES
    }

    fn do_tick(&mut self, tick: &mut BrainTick<'_>) {
        let position = tick.mob.get_entity().pos.load();
        let hostile = tick
            .state
            .get(types::NEAREST_VISIBLE_LIVING_ENTITIES)
            .and_then(|visible| {
                visible.find_closest(&tick.visibility(), |entity| {
                    let entity = entity.get_entity();
                    is_matching_entity(
                        entity.entity_type,
                        position.squared_distance_to_vec(&entity.pos.load()),
                    )
                })
            });
        tick.state.set_optional(types::NEAREST_HOSTILE, hostile);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entity::ai::test_support::{load_pack, server};

    #[test]
    fn hostile_distance_is_inclusive_and_ignores_other_types() {
        assert!(is_matching_entity(&EntityType::ZOMBIE, 64.0));
        assert!(!is_matching_entity(&EntityType::ZOMBIE, 64.000_001));
        assert!(!is_matching_entity(&EntityType::COW, 0.0));
    }

    #[tokio::test]
    async fn packs_change_what_villagers_fear() -> Result<(), Box<dyn std::error::Error>> {
        let folder = tempfile::tempdir()?;
        let server = server(&folder).await?;
        let load = |distance: serde_json::Value| {
            let map = "pumpkin/data_maps/entity_type/acceptable_villager_distances.json";
            let values = serde_json::json!({"polar_bear": distance, "vex": null});
            load_pack(&server, &[(map, serde_json::json!({ "values": values }))])
        };
        load(6.into())?;
        assert!(is_matching_entity(&EntityType::POLAR_BEAR, 36.0));
        assert!(!is_matching_entity(&EntityType::POLAR_BEAR, 36.1));
        assert!(!is_matching_entity(&EntityType::VEX, 1.0));
        load(3.into())?;
        assert!(!is_matching_entity(&EntityType::POLAR_BEAR, 36.0));
        server.shutdown().await;
        Ok(())
    }
}
