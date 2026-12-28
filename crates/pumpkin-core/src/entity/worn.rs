//! What worn items of mods do.
use super::{EntityBase, living::LivingEntity};
use crate::mods::hooks::{self, ItemHook};
use pumpkin_data::data_component_impl::EquipmentSlot;
use pumpkin_data::item_stack::ItemStack;

impl LivingEntity {
    /// The worn items of mods that have code for it.
    fn worn_with_code(&self) -> Vec<(EquipmentSlot, ItemStack)> {
        let equipment = self
            .entity_equipment
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let has_code = |stack: &ItemStack| {
            let rules = pumpkin_data::mod_items::rules(stack.item);
            rules.is_some_and(|rules| rules.hooks & ItemHook::Worn.bit() != 0)
        };
        let worn = equipment.equipment.iter().filter(|(slot, stack)| {
            let in_hand = matches!(slot, EquipmentSlot::MainHand(_) | EquipmentSlot::OffHand(_));
            !in_hand && !stack.is_empty() && has_code(stack)
        });
        worn.map(|(slot, stack)| (slot.clone(), stack.clone()))
            .collect()
    }

    /// Runs the code of worn items of mods.
    pub(crate) fn tick_worn(&self, holder: &dyn EntityBase) {
        for (slot, old) in self.worn_with_code() {
            let new = hooks::tick_worn(holder, slot.to_name(), &old);
            if new.are_equal(&old) {
                continue;
            }
            let mut equipment = self
                .entity_equipment
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            // The code can have taken it off.
            if equipment.get(&slot).are_equal(&old) {
                equipment.put(&slot, new);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::entity::EntityBase;
    use crate::entity::ai::test_support::server_with_mods;
    use crate::entity::r#type::from_type;
    use crate::mods::hooks::tests::HookMods;
    use crate::stores::moves::tests::add_test_items;
    use pumpkin_data::data_component_impl::{DataComponentImpl, EquipmentSlot, EquippableImpl};
    use pumpkin_data::dimension::Dimension;
    use pumpkin_data::entity::EntityType;
    use pumpkin_data::item::Item;
    use pumpkin_data::item_stack::ItemStack;
    use pumpkin_util::math::vector3::Vector3;
    use std::sync::Arc;

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_worn_item_of_a_horse_has_code() -> Result<(), Box<dyn std::error::Error>> {
        add_test_items();
        let mods = HookMods(Box::new(|_, data| {
            let mut reply = Vec::new();
            if data.windows(4).any(|part| part == b"worn") {
                crate::mods::fields::Value::write(&ItemStack::new(1, &Item::BONE), &mut reply);
            }
            reply
        }));
        let folder = tempfile::tempdir()?;
        let server = server_with_mods(&folder, Arc::new(mods)).await?;
        let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
        let bag = Item::from_registry_key("test:bag").ok_or("no bag")?;
        let mut bag = ItemStack::new(1, bag);
        let armor = ItemStack::new(1, &Item::IRON_HORSE_ARMOR);
        let armor = armor.get_data_component::<EquippableImpl>();
        let armor = armor.ok_or("horse armor can not be worn")?;
        bag.patch
            .push((EquippableImpl::get_enum(), Some(armor.clone().to_dyn())));

        let new = |kind| from_type(kind, Vector3::default(), &world, uuid::Uuid::new_v4());
        let (horse, cow) = (new(&EntityType::HORSE), new(&EntityType::COW));
        let fits = |animal: &dyn EntityBase| {
            let mob = animal.get_mob();
            mob.is_some_and(|mob| mob.is_equippable_in_slot(&bag, &EquipmentSlot::BODY))
        };
        assert!(fits(horse.as_ref()) && !fits(cow.as_ref()));

        let living = horse.get_living_entity().ok_or("not living")?;
        let equipment = || living.entity_equipment.lock().map_err(|_| "lock");
        equipment()?.put(&EquipmentSlot::BODY, bag.clone());
        equipment()?.put(&EquipmentSlot::MAIN_HAND, bag.clone());
        living.tick_worn(horse.as_ref());
        let now = |slot| equipment().map(|equipment| equipment.get(slot).item);
        assert_eq!(now(&EquipmentSlot::BODY)?, &Item::BONE);
        assert_eq!(now(&EquipmentSlot::MAIN_HAND)?, bag.item);
        server.shutdown().await;
        Ok(())
    }
}
