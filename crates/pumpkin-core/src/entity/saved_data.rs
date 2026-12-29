//! Reads and changes the saved data of an entity, like `/data`.

use std::sync::Arc;

use pumpkin_data::entity::EntityType;
use pumpkin_nbt::{compound::NbtCompound, tag::NbtTag};
use pumpkin_util::{
    difficulty::Difficulty,
    math::{position::BlockPos, vector3::Vector3},
};
use uuid::Uuid;

use super::{
    EntityBase,
    mob::spawn::{EntitySpawnReason, finalize_spawn},
    r#type::{from_type, load_entity, self_and_passengers},
};
use crate::world::World;

/// Everything that is saved of the entity.
#[must_use]
pub fn read(entity: &dyn EntityBase) -> NbtCompound {
    let mut nbt = NbtCompound::new();
    entity.write_nbt(&mut nbt);
    nbt
}

/// Like `/data merge entity`. Returns `false` for players, which vanilla refuses too.
#[must_use]
pub fn merge(entity: &dyn EntityBase, changes: &NbtCompound) -> bool {
    if entity.get_player().is_some() {
        return false;
    }
    let mut data = read(entity);
    data.merge(changes);
    entity.read_nbt_non_mut(&data);
    true
}

/// Where the kind of an entity is saved, for those that come in several.
fn variant_path(entity_type: &EntityType) -> Option<&'static [&'static str]> {
    Some(match entity_type.resource_name {
        "cat" | "chicken" | "cow" | "frog" | "painting" | "pig" | "wolf" | "zombie_nautilus" => {
            &["variant"]
        }
        "axolotl" | "horse" | "llama" | "parrot" | "trader_llama" | "tropical_fish" => &["Variant"],
        "fox" | "mooshroom" => &["Type"],
        "panda" => &["MainGene"],
        "rabbit" => &["RabbitType"],
        "salmon" => &["type"],
        "villager" | "zombie_villager" => &["VillagerData", "type"],
        _ => return None,
    })
}

fn variant_tag<'a>(entity_type: &EntityType, data: &'a mut NbtCompound) -> Option<&'a mut NbtTag> {
    let (last, parents) = variant_path(entity_type)?.split_last()?;
    let mut data = data;
    for parent in parents {
        let Some(NbtTag::Compound(inner)) = data.child_tags.get_mut(*parent) else {
            return None;
        };
        data = inner;
    }
    data.child_tags.get_mut(*last)
}

/// The kind of cat, horse, villager and so on, as vanilla saves it.
#[must_use]
pub fn variant(entity: &dyn EntityBase) -> Option<String> {
    let mut data = read(entity);
    match variant_tag(entity.get_entity().entity_type, &mut data)? {
        NbtTag::String(name) => Some(name.to_string()),
        NbtTag::Int(id) => Some(id.to_string()),
        _ => None,
    }
}

/// Returns `false` when the entity has no such variant.
#[must_use]
pub fn set_variant(entity: &dyn EntityBase, wanted: &str) -> bool {
    let mut data = read(entity);
    let new = match variant_tag(entity.get_entity().entity_type, &mut data) {
        Some(NbtTag::String(name)) => {
            let new = if name.contains(':') && !wanted.contains(':') {
                format!("minecraft:{wanted}")
            } else {
                wanted.to_string()
            };
            *name = new.clone().into();
            new
        }
        Some(NbtTag::Int(id)) => {
            let Ok(new) = wanted.parse() else {
                return false;
            };
            *id = new;
            new.to_string()
        }
        _ => return false,
    };
    if variant(entity).is_some_and(|current| current == new) {
        return true;
    }
    let before = read(entity);
    entity.read_nbt_non_mut(&data);
    if variant(entity).is_some_and(|current| current == new) {
        return true;
    }
    // Unknown names load as some default.
    entity.read_nbt_non_mut(&before);
    false
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum SummonError {
    #[error("The position is outside of the world")]
    InvalidPosition,
    #[error("Monsters cannot be summoned in Peaceful difficulty")]
    Peaceful,
    #[error("There is already an entity with this UUID")]
    DuplicateUuid,
    #[error("A plugin cancelled the spawn")]
    Cancelled,
}

/// What `/summon` does. The data is loaded, with its passengers, before anybody sees the entity.
/// Equipment and variants are only rolled when no data is given.
pub fn summon(
    world: &Arc<World>,
    entity_type: &'static EntityType,
    pos: Vector3<f64>,
    data: Option<&NbtCompound>,
) -> Result<Arc<dyn EntityBase>, SummonError> {
    if !World::is_valid(BlockPos::floored_v(pos)) {
        return Err(SummonError::InvalidPosition);
    }
    if world.level_info.load().difficulty == Difficulty::Peaceful
        && !entity_type.category.is_friendly
    {
        return Err(SummonError::Peaceful);
    }

    let entity = data.map_or_else(
        || from_type(entity_type, pos, world, Uuid::new_v4()),
        |data| {
            let entity = load_entity(entity_type, pos, data, world);
            entity.get_entity().set_pos(pos);
            entity
        },
    );
    let entities = self_and_passengers(&entity);
    if world.entities.load().iter().any(|existing| {
        entities
            .iter()
            .any(|e| e.get_entity().entity_uuid == existing.get_entity().entity_uuid)
    }) {
        return Err(SummonError::DuplicateUuid);
    }

    if data.is_none() {
        finalize_spawn(&entity, world, EntitySpawnReason::Command, None);
    }
    let mut entities = entities.into_iter();
    if let Some(root) = entities.next()
        && !world.spawn_entity(root)
    {
        return Err(SummonError::Cancelled);
    }
    for passenger in entities {
        world.spawn_entity(passenger);
    }
    Ok(entity)
}

#[cfg(test)]
mod tests {
    use pumpkin_data::dimension::Dimension;

    use super::*;
    use crate::entity::ai::test_support::{java_sound_recipient, server, world};

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn merged_data_is_saved_and_players_are_refused() -> Result<(), Box<dyn std::error::Error>>
    {
        let folder = tempfile::tempdir()?;
        let server = server(&folder).await?;
        let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
        let pos = Vector3::new(0.5, 64.0, 0.5);
        let pig = from_type(&EntityType::PIG, pos, &world, Uuid::new_v4());
        let mut changes = NbtCompound::new();
        changes.put_bool("NoGravity", true);

        assert!(merge(pig.as_ref(), &changes));
        assert_eq!(read(pig.as_ref()).get_bool("NoGravity"), Some(true));
        assert_eq!(pig.get_entity().pos.load(), pos);

        let (player, _peer) = java_sound_recipient(&server, &world, "Steve")?;
        assert!(!merge(player.as_ref(), &changes));
        server.shutdown().await;
        Ok(())
    }

    #[tokio::test]
    async fn animals_change_their_look_and_unknown_names_are_refused()
    -> Result<(), Box<dyn std::error::Error>> {
        let folder = tempfile::tempdir()?;
        let world = world(&folder);
        let animal = |kind| from_type(kind, Vector3::default(), &world, Uuid::new_v4());
        for (kind, new, saved) in [
            (&EntityType::WOLF, "ashen", "minecraft:ashen"),
            (&EntityType::CAT, "siamese", "minecraft:siamese"),
            (&EntityType::PARROT, "3", "3"),
        ] {
            let animal = animal(kind);
            assert!(set_variant(animal.as_ref(), new), "{new}");
            assert_eq!(variant(animal.as_ref()).as_deref(), Some(saved));
            assert!(!set_variant(animal.as_ref(), "nothing_like_it"));
            assert_eq!(variant(animal.as_ref()).as_deref(), Some(saved));
        }
        assert!(!set_variant(animal(&EntityType::ZOMBIE).as_ref(), "ashen"));
        world.level.shutdown().await;
        Ok(())
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn summoned_entities_have_their_data_and_a_new_uuid()
    -> Result<(), Box<dyn std::error::Error>> {
        let folder = tempfile::tempdir()?;
        let server = server(&folder).await?;
        let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
        let pos = Vector3::new(0.5, 64.0, 0.5);
        let mut data = NbtCompound::new();
        data.put_string("variant", "minecraft:ashen".to_string());
        data.put_uuid("UUID", Uuid::from_u128(7));

        let wolf = summon(&world, &EntityType::WOLF, pos, Some(&data))?;
        assert_eq!(variant(wolf.as_ref()).as_deref(), Some("minecraft:ashen"));
        assert_eq!(wolf.get_entity().pos.load(), pos);
        assert_eq!(
            summon(&world, &EntityType::WOLF, pos, Some(&data)).err(),
            Some(SummonError::DuplicateUuid)
        );
        server.shutdown().await;
        Ok(())
    }

    /// Everything about an entity and its passengers but who and where they are.
    fn look(entity: &dyn EntityBase) -> NbtCompound {
        fn strip(nbt: &mut NbtCompound) {
            for name in ["UUID", "Pos", "Rotation"] {
                nbt.child_tags.remove(name);
            }
            if let Some(NbtTag::List(passengers)) = nbt.child_tags.get_mut("Passengers") {
                for passenger in passengers {
                    if let NbtTag::Compound(passenger) = passenger {
                        strip(passenger);
                    }
                }
            }
        }
        let mut nbt = read(entity);
        strip(&mut nbt);
        nbt
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_mob_with_passengers_is_the_same_from_each_source()
    -> Result<(), Box<dyn std::error::Error>> {
        use crate::block::entities::BlockEntity;
        use crate::block::entities::mob_spawner::MobSpawnerBlockEntity;
        use crate::block::entities::spawn_data::SpawnData;
        use crate::block::entities::trial_spawner::{
            PlayerDetector, TrialSpawner, TrialSpawnerFullConfig, WeightedSpawnData,
        };
        use crate::entity::mob::conversion::{ConversionParams, convert_to};
        use pumpkin_data::trial_spawner::TrialSpawnerKey;
        use pumpkin_util::GameMode;
        use pumpkin_world::chunk::ChunkData;

        let folder = tempfile::tempdir()?;
        let server = server(&folder).await?;
        let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
        let block = BlockPos::new(8, 64, 8);
        let chunks = &world.level.loaded_chunks;
        chunks.insert(block.chunk_position(), ChunkData::empty_sync(0, 0));
        let place = Vector3::new(10.5, 64.0, 8.5);
        let _player = server
            .spawn_simulated_player(
                &world,
                "Watcher",
                Vector3::new(3.5, 64.0, 8.5),
                GameMode::Survival,
            )
            .await?;

        let mob = |id: &str, health: f32, tag: &str| {
            let mut mob = NbtCompound::new();
            mob.put_string("id", id.to_owned());
            mob.put_float("Health", health);
            mob.put_bool("PersistenceRequired", true);
            mob.put_list("Tags", vec![NbtTag::String(tag.into())]);
            mob
        };
        let mut data = mob("minecraft:zombie", 7.0, "carrier");
        let mut rider = mob("minecraft:skeleton", 5.0, "rider");
        let top = mob("minecraft:silverfish", 2.0, "top");
        rider.put_list("Passengers", vec![top.into()]);
        data.put_list("Passengers", vec![rider.into()]);
        let position = vec![place.x.into(), place.y.into(), place.z.into()];
        data.put_list("Pos", position);

        let summoned =
            summon(&world, &EntityType::ZOMBIE, place, Some(&data)).map_err(|_| "not summoned")?;
        let expected = look(summoned.as_ref());
        let passengers = expected.get_list("Passengers").ok_or("no passengers")?;
        let passenger = passengers[0].extract_compound().ok_or("no rider")?;
        assert_eq!(passenger.get_float("Health"), Some(5.0));
        assert!(passenger.get_list("Passengers").is_some());
        let clear = || {
            for entity in world.entities.load().iter() {
                entity.get_entity().remove();
            }
        };
        clear();

        let mut spawn = NbtCompound::new();
        let mut rules = NbtCompound::new();
        rules.put_int("block_light_limit", 0);
        spawn.put_compound("entity", data);
        spawn.put_compound("custom_spawn_rules", rules);
        let mut tag = NbtCompound::new();
        tag.put_short("Delay", 0);
        tag.put_short("SpawnCount", 1);
        tag.put_compound("SpawnData", spawn.clone());
        MobSpawnerBlockEntity::from_nbt(&tag, block).tick(&world);
        let entities = world.entities.load_full();
        let spawned = entities.iter().find(|entity| {
            let entity = entity.get_entity();
            entity.entity_type == &EntityType::ZOMBIE && !entity.is_removed()
        });
        assert_eq!(look(spawned.ok_or("not spawned")?.as_ref()), expected);
        clear();

        let mut config = TrialSpawnerFullConfig::from_key(&TrialSpawnerKey::Breeze);
        config.normal.spawn_potentials = vec![WeightedSpawnData {
            data: SpawnData::from_nbt(&spawn).ok_or("spawn data")?,
            weight: 1,
        }];
        let mut trial = TrialSpawner::new(config, PlayerDetector::default());
        let spawned = trial.spawn_mob(&world, block).ok_or("no trial")?.entity;
        assert_eq!(look(spawned.as_ref()), expected);

        // A mob that becomes another one keeps its rider and stays on what carries it.
        let boat = from_type(&EntityType::OAK_BOAT, place, &world, Uuid::new_v4());
        assert!(world.spawn_entity(boat.clone()));
        let on = boat.get_entity();
        assert!(on.add_passenger_forced(boat.clone(), spawned.clone()));
        let params = ConversionParams::single(true, true);
        let zombie = spawned.get_mob().ok_or("no mob")?;
        let drowned = convert_to(zombie, &EntityType::DROWNED, params, |_| ());
        let drowned = look(drowned.ok_or("not converted")?.as_ref());
        assert_eq!(drowned.get("Passengers"), expected.get("Passengers"));
        assert_eq!(drowned.get("Tags"), expected.get("Tags"));
        let boat = look(boat.as_ref());
        let carried = boat.get_list("Passengers").ok_or("an empty boat")?;
        let carried: Vec<_> = carried
            .iter()
            .filter_map(|tag| tag.extract_compound()?.get_string("id"))
            .collect();
        assert_eq!(carried, ["minecraft:drowned"]);
        server.shutdown().await;
        Ok(())
    }
}
