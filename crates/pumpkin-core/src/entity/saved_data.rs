//! Reads and changes the saved data of an entity, like `/data`.

use pumpkin_nbt::compound::NbtCompound;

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

#[cfg(test)]
mod tests {
    use pumpkin_data::{dimension::Dimension, entity::EntityType};
    use pumpkin_util::math::vector3::Vector3;

    use super::*;
    use crate::entity::{
        ai::test_support::{java_sound_recipient, server},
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
}
