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
}
