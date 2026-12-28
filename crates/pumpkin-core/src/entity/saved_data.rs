//! Reads and changes the saved data of an entity, like `/data`.

use pumpkin_data::entity::EntityType;
use pumpkin_nbt::{compound::NbtCompound, tag::NbtTag};

use super::EntityBase;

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

#[cfg(test)]
mod tests {
    use pumpkin_data::dimension::Dimension;
    use pumpkin_util::math::vector3::Vector3;

    use super::*;
    use crate::entity::{
        ai::test_support::{java_sound_recipient, server, world},
        r#type::from_type,
    };

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn merged_data_is_saved_and_players_are_refused() -> Result<(), Box<dyn std::error::Error>>
    {
        let folder = tempfile::tempdir()?;
        let server = server(&folder).await?;
        let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
        let pos = Vector3::new(0.5, 64.0, 0.5);
        let pig = from_type(&EntityType::PIG, pos, &world, uuid::Uuid::new_v4());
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
        let animal = |kind| from_type(kind, Vector3::default(), &world, uuid::Uuid::new_v4());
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
}
