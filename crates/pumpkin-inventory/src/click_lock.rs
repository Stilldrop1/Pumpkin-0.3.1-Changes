//! Vanilla handles all clicks on one thread. Players tick in parallel here, so a click holds a
//! lock for every inventory its screen shows; two viewers of a chest cannot take an item twice.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use crate::{double::DoubleInventory, inventory::Inventory, slot::Slot};

const LOCKS: usize = 64;

static CLICK_LOCKS: [Mutex<()>; LOCKS] = [const { Mutex::new(()) }; LOCKS];

fn add_lock_index(inventory: &Arc<dyn Inventory>, indices: &mut Vec<usize>) {
    if let Some(double) = inventory.as_any().downcast_ref::<DoubleInventory>() {
        for half in double.halves() {
            add_lock_index(half, indices);
        }
        return;
    }
    // The low bits of an address are always zero.
    let index = (Arc::as_ptr(inventory).cast::<()>().addr() >> 6) % LOCKS;
    if !indices.contains(&index) {
        indices.push(index);
    }
}

/// Locks the inventories behind the slots, always in the same order.
#[must_use]
pub fn lock_inventories(slots: &[Arc<dyn Slot>]) -> Vec<MutexGuard<'static, ()>> {
    let mut indices = Vec::new();
    for slot in slots {
        add_lock_index(&slot.get_inventory(), &mut indices);
    }
    indices.sort_unstable();
    indices
        .into_iter()
        .map(|index| {
            CLICK_LOCKS[index]
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::inventory::SimpleInventory;

    #[test]
    fn double_chest_shares_the_locks_of_its_halves() {
        let first: Arc<dyn Inventory> = Arc::new(SimpleInventory::new(27));
        let second: Arc<dyn Inventory> = Arc::new(SimpleInventory::new(27));
        let double: Arc<dyn Inventory> = DoubleInventory::new(first.clone(), second.clone());

        let (mut halves, mut whole) = (Vec::new(), Vec::new());
        add_lock_index(&first, &mut halves);
        add_lock_index(&second, &mut halves);
        add_lock_index(&double, &mut whole);
        assert_eq!(whole, halves);
    }
}
