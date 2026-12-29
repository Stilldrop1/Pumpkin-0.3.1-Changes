//! What a mob of a mod carries.
use super::Contents;
use pumpkin_data::item_stack::ItemStack;
use pumpkin_inventory::{Clearable, Inventory, split_stack_slice, update_locked_stack};
use std::any::Any;
use std::sync::{Arc, PoisonError};

/// The slots of all item stores of a mob.
pub struct Carried(pub Arc<Contents>);

impl Carried {
    fn change<T>(&self, change: impl FnOnce(&mut Vec<ItemStack>) -> T) -> T {
        let items = self.0.items.write();
        change(&mut items.unwrap_or_else(PoisonError::into_inner))
    }
}

impl Inventory for Carried {
    fn size(&self) -> usize {
        self.0.stores.slots()
    }

    fn is_empty(&self) -> bool {
        (0..self.size()).all(|slot| self.get_stack(slot).is_empty())
    }

    fn get_stack(&self, slot: usize) -> ItemStack {
        self.change(|items| items[slot].clone())
    }

    fn remove_stack(&self, slot: usize) -> ItemStack {
        self.change(|items| std::mem::replace(&mut items[slot], ItemStack::EMPTY.clone()))
    }

    fn remove_stack_specific(&self, slot: usize, amount: u8) -> ItemStack {
        self.change(|items| split_stack_slice(items, slot, amount))
    }

    fn set_stack(&self, slot: usize, stack: ItemStack) {
        self.change(|items| items[slot] = stack);
    }

    fn update_stack(&self, slot: usize, update: &mut dyn FnMut(&mut ItemStack) -> bool) -> bool {
        update_locked_stack(&self.0.items, slot, update)
    }

    fn is_valid_slot_for(&self, slot: usize, stack: &ItemStack) -> bool {
        let store = self.0.stores.of_slot(slot);
        store.is_some_and(|store| store.takes_item(stack.item))
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}

impl Clearable for Carried {
    fn clear(&self) {
        self.change(|items| items.fill_with(|| ItemStack::EMPTY.clone()));
    }
}
