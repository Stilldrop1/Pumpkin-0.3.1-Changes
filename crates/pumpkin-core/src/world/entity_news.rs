//! What mods hear of an entity after its tick, when no lock is held.
use super::World;
use crate::entity::EntityBase;
use crate::mods::questions::{self, EQUIPMENT_CHANGED, SECTION_CHANGED};
use pumpkin_data::tag::Taggable;
use pumpkin_util::math::get_section_cord;
use pumpkin_util::math::vector3::Vector3;

pub(super) fn tell(entity: &dyn EntityBase) {
    let world = entity.get_entity().world.load();
    tell_section(&world, entity);
    tell_equipment(&world, entity);
}

fn tell_equipment(world: &World, entity: &dyn EntityBase) {
    let Some(living) = entity.get_living_entity() else {
        return;
    };
    if !questions::has_listeners(world, EQUIPMENT_CHANGED) {
        return;
    }
    for (slot, old, new) in living.take_equipment_news() {
        questions::tell(world, EQUIPMENT_CHANGED, |data| {
            let data = data.with(entity).with(&slot.to_name().to_string());
            data.with(&old).with(&new)
        });
    }
}

fn tell_section(world: &World, entity: &dyn EntityBase) {
    if !questions::has_listeners(world, SECTION_CHANGED) {
        return;
    }
    let base = entity.get_entity();
    let is_named = || base.entity_type.is_tagged_with("#pumpkin:tells_sections") == Some(true);
    if entity.get_player().is_none() && !is_named() {
        return;
    }
    let place = base.block_pos.load().0;
    let new = Vector3::new(
        get_section_cord(place.x),
        get_section_cord(place.y),
        get_section_cord(place.z),
    );
    let old = base.told_section.swap(Some(new));
    if let Some(old) = old.filter(|old| *old != new) {
        questions::tell(world, SECTION_CHANGED, |data| {
            data.with(entity).with(&old).with(&new)
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entity::ai::test_support::{java_sound_recipient, server_with_mods};
    use crate::mods::questions::tests::Answers;
    use pumpkin_data::dimension::Dimension;
    use std::sync::{Arc, Mutex};

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn mods_hear_of_new_sections() -> Result<(), Box<dyn std::error::Error>> {
        let mods = Arc::new(Answers {
            answers: Vec::new(),
            news: Mutex::default(),
        });
        let folder = tempfile::tempdir()?;
        let server = server_with_mods(&folder, mods.clone()).await?;
        let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
        let (player, _peer) = java_sound_recipient(&server, &world, "walker")?;
        let told = |x| {
            player.get_entity().set_pos(Vector3::new(x, 64.0, 1.0));
            tell(player.as_ref());
            let news = mods.news.lock().map_err(|_| "lock")?;
            let news = news.iter().filter(|news| *news == SECTION_CHANGED);
            Ok::<_, &str>(news.count())
        };
        assert_eq!((told(1.0)?, told(9.0)?, told(17.0)?), (0, 0, 1));
        server.shutdown().await;
        Ok(())
    }
}

#[cfg(test)]
mod equipment_tests {
    use super::*;
    use crate::entity::ai::test_support::server_with_mods;
    use crate::entity::r#type::from_type;
    use crate::mods::questions::tests::Answers;
    use pumpkin_data::data_component_impl::EquipmentSlot;
    use pumpkin_data::dimension::Dimension;
    use pumpkin_data::entity::EntityType;
    use pumpkin_data::item::Item;
    use pumpkin_data::item_stack::ItemStack;
    use std::sync::{Arc, Mutex};

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn mods_hear_of_new_equipment() -> Result<(), Box<dyn std::error::Error>> {
        let mods = Arc::new(Answers {
            answers: Vec::new(),
            news: Mutex::default(),
        });
        let folder = tempfile::tempdir()?;
        let server = server_with_mods(&folder, mods.clone()).await?;
        let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
        let position = Vector3::new(1.0, 64.0, 1.0);
        let zombie = from_type(&EntityType::ZOMBIE, position, &world, uuid::Uuid::new_v4());
        let living = zombie.get_living_entity().ok_or("not living")?;
        let wear = |item| {
            living.send_equipment_changes(&[(EquipmentSlot::HEAD, ItemStack::new(1, item))]);
            tell(zombie.as_ref());
            let news = mods.news.lock().map_err(|_| "lock")?;
            let news = news.iter().filter(|news| *news == EQUIPMENT_CHANGED);
            Ok::<_, &str>(news.count())
        };
        let helmets = [&Item::IRON_HELMET, &Item::IRON_HELMET, &Item::GOLDEN_HELMET];
        assert_eq!(helmets.map(wear), [Ok(1), Ok(1), Ok(2)]);
        server.shutdown().await;
        Ok(())
    }
}
