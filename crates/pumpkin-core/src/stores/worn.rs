//! What a mob wears and holds, as slots.
use crate::entity::EntityBase;
use pumpkin_data::data_component_impl::EquipmentSlot;
use pumpkin_data::item_stack::ItemStack;
use pumpkin_inventory::{Clearable, Inventory};
use std::any::Any;
use std::sync::{Arc, PoisonError};

const SLOTS: [EquipmentSlot; 6] = [
    EquipmentSlot::MAIN_HAND,
    EquipmentSlot::OFF_HAND,
    EquipmentSlot::FEET,
    EquipmentSlot::LEGS,
    EquipmentSlot::CHEST,
    EquipmentSlot::HEAD,
];

pub struct Worn(pub Arc<dyn EntityBase>);

impl Worn {
    fn change<T>(&self, slot: usize, change: impl FnOnce(&mut ItemStack) -> T) -> Option<T> {
        let living = self.0.get_living_entity()?;
        let slot = SLOTS.get(slot)?;
        let gear = living.entity_equipment.lock();
        let mut gear = gear.unwrap_or_else(PoisonError::into_inner);
        let mut stack = gear.get(slot);
        let old = stack.clone();
        let changed = change(&mut stack);
        if !stack.are_equal(&old) {
            gear.put(slot, stack.clone());
            drop(gear);
            living.send_equipment_changes(&[(slot.clone(), stack)]);
        }
        Some(changed)
    }
}

impl Inventory for Worn {
    fn size(&self) -> usize {
        SLOTS.len()
    }

    fn is_empty(&self) -> bool {
        (0..SLOTS.len()).all(|slot| self.get_stack(slot).is_empty())
    }

    fn get_stack(&self, slot: usize) -> ItemStack {
        let stack = self.change(slot, |stack| stack.clone());
        stack.unwrap_or_else(|| ItemStack::EMPTY.clone())
    }

    fn remove_stack(&self, slot: usize) -> ItemStack {
        let empty = || ItemStack::EMPTY.clone();
        let stack = self.change(slot, |stack| std::mem::replace(stack, empty()));
        stack.unwrap_or_else(empty)
    }

    fn remove_stack_specific(&self, slot: usize, amount: u8) -> ItemStack {
        let stack = self.change(slot, |stack| stack.split(amount));
        stack.unwrap_or_else(|| ItemStack::EMPTY.clone())
    }

    fn set_stack(&self, slot: usize, stack: ItemStack) {
        self.change(slot, |own| *own = stack);
    }

    fn update_stack(&self, slot: usize, update: &mut dyn FnMut(&mut ItemStack) -> bool) -> bool {
        self.change(slot, update).unwrap_or(false)
    }

    /// Armor only goes where it is worn.
    fn is_valid_slot_for(&self, slot: usize, stack: &ItemStack) -> bool {
        let Some(mob) = self.0.get_mob() else {
            return slot < 2;
        };
        let wears = |slot| mob.is_equippable_in_slot(stack, slot);
        slot < 2 || SLOTS.get(slot).is_some_and(wears)
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}

impl Clearable for Worn {
    fn clear(&self) {
        for slot in 0..SLOTS.len() {
            self.remove_stack(slot);
        }
    }
}
