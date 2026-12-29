//! The block entity of mod blocks that hold something.
use super::BlockEntity;
use crate::block::calculate_comparator_output;
use crate::stores::{Amount, Contents};
use pumpkin_data::item_stack::ItemStack;
use pumpkin_data::mod_stores::{Access, Holds, Store, Stores};
use pumpkin_data::{Block, BlockDirection, mod_blocks};
use pumpkin_inventory::{Clearable, Inventory};
use pumpkin_nbt::{compound::NbtCompound, tag::NbtTag};
use pumpkin_util::math::position::BlockPos;
use std::any::Any;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, LazyLock, PoisonError};

pub struct StoresBlockEntity {
    position: BlockPos,
    /// The name of the block.
    block: String,
    pub contents: Contents,
    dirty: AtomicBool,
    comparator_dirty: AtomicBool,
}

impl StoresBlockEntity {
    pub const ID: &'static str = "pumpkin:stores";

    fn read(block: &str, position: BlockPos, saved: &NbtCompound) -> Self {
        static NONE: LazyLock<Stores> = LazyLock::new(Stores::default);
        let stores = Block::from_name(block).and_then(|block| mod_blocks::stores(block.id));
        Self {
            position,
            block: block.to_owned(),
            contents: Contents::read(stores.unwrap_or(&NONE), saved),
            dirty: AtomicBool::new(false),
            comparator_dirty: AtomicBool::new(false),
        }
    }

    #[must_use]
    pub fn new(block: &Block, position: BlockPos) -> Self {
        Self::read(block.name, position, &NbtCompound::new())
    }

    /// What is saved for it. It is empty afterwards, so who still has it open gets nothing twice.
    pub fn take_out(&self) -> NbtCompound {
        let mut saved = NbtCompound::new();
        self.write_internal(&mut saved);
        self.clear();
        self.contents.amounts().fill(Amount::default());
        saved
    }

    /// How full the slots are, or without slots how full the fullest of the others is.
    #[must_use]
    pub fn comparator_output(&self) -> u8 {
        if self.size() > 0 {
            return calculate_comparator_output(self);
        }
        let amounts = self.contents.amounts();
        let stores = self.contents.stores.list().iter().zip(amounts.iter());
        let levels = stores.map(|(store, now)| match &store.holds {
            Holds::Amount { capacity, .. } if now.amount > 0 => {
                1 + (u128::from(now.amount) * 14 / u128::from(*capacity)).min(14) as u8
            }
            _ => 0,
        });
        levels.max().unwrap_or(0)
    }

    fn items<T>(&self, get: impl FnOnce(&[ItemStack]) -> T) -> T {
        let items = self.contents.items.read();
        get(&items.unwrap_or_else(PoisonError::into_inner))
    }

    fn change<T>(&self, change: impl FnOnce(&mut Vec<ItemStack>) -> T) -> T {
        let items = self.contents.items.write();
        let changed = change(&mut items.unwrap_or_else(PoisonError::into_inner));
        self.mark_dirty();
        changed
    }

    fn at_face(
        &self,
        slot: usize,
        side: Option<BlockDirection>,
        allows: impl Fn(Access) -> bool,
    ) -> bool {
        self.contents.stores.of_slot(slot).is_some_and(|store| {
            side.map_or_else(
                || store.sides.iter().any(|access| allows(*access)),
                |side| allows(store.sides[side.to_index() as usize]),
            )
        })
    }
}

impl BlockEntity for StoresBlockEntity {
    fn resource_location(&self) -> &'static str {
        Self::ID
    }

    fn get_position(&self) -> BlockPos {
        self.position
    }

    fn from_nbt(nbt: &NbtCompound, position: BlockPos) -> Self {
        let block = nbt.get_string("block").unwrap_or_default();
        let saved = nbt.get_compound("stores").cloned().unwrap_or_default();
        Self::read(block, position, &saved)
    }

    fn write_nbt(&self, nbt: &mut NbtCompound) {
        nbt.put_string("block", self.block.clone());
        nbt.put("stores", NbtTag::Compound(self.contents.write()));
    }

    fn get_inventory(self: Arc<Self>) -> Option<Arc<dyn Inventory>> {
        (self.contents.stores.slots() > 0).then_some(self as Arc<dyn Inventory>)
    }

    fn is_dirty(&self) -> bool {
        self.dirty.load(Ordering::Relaxed)
    }

    fn clear_dirty(&self) {
        self.dirty.store(false, Ordering::Relaxed);
    }

    fn is_comparator_dirty(&self) -> bool {
        self.comparator_dirty.load(Ordering::Relaxed)
    }

    fn clear_comparator_dirty(&self) {
        self.comparator_dirty.store(false, Ordering::Relaxed);
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}

impl Inventory for StoresBlockEntity {
    fn size(&self) -> usize {
        self.contents.stores.slots()
    }

    fn is_empty(&self) -> bool {
        self.items(|items| items.iter().all(ItemStack::is_empty))
    }

    fn get_stack(&self, slot: usize) -> ItemStack {
        self.items(|items| items[slot].clone())
    }

    fn remove_stack(&self, slot: usize) -> ItemStack {
        self.change(|items| std::mem::replace(&mut items[slot], ItemStack::EMPTY.clone()))
    }

    fn remove_stack_specific(&self, slot: usize, amount: u8) -> ItemStack {
        self.change(|items| pumpkin_inventory::split_stack_slice(items, slot, amount))
    }

    fn set_stack(&self, slot: usize, stack: ItemStack) {
        self.change(|items| items[slot] = stack);
    }

    fn update_stack(&self, slot: usize, update: &mut dyn FnMut(&mut ItemStack) -> bool) -> bool {
        pumpkin_inventory::update_locked_stack(&self.contents.items, slot, update)
    }

    fn mark_dirty(&self) {
        self.dirty.store(true, Ordering::Relaxed);
        self.comparator_dirty.store(true, Ordering::Relaxed);
    }

    fn is_valid_slot_for(&self, slot: usize, stack: &ItemStack) -> bool {
        let takes = |store: &Store| store.takes_item(stack.item);
        self.contents.stores.of_slot(slot).is_some_and(takes)
    }

    fn is_sided(&self) -> bool {
        true
    }

    fn get_slots_for_face(&self, direction: BlockDirection) -> &'static [usize] {
        self.contents.stores.of_face(direction)
    }

    fn can_place_item_through_face(
        &self,
        slot: usize,
        stack: &ItemStack,
        direction: Option<BlockDirection>,
    ) -> bool {
        self.is_valid_slot_for(slot, stack) && self.at_face(slot, direction, |side| side.puts)
    }

    fn can_take_item_through_face(
        &self,
        slot: usize,
        _stack: &ItemStack,
        direction: BlockDirection,
    ) -> bool {
        self.at_face(slot, Some(direction), |side| side.takes)
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}

impl Clearable for StoresBlockEntity {
    fn clear(&self) {
        self.change(|items| items.fill_with(|| ItemStack::EMPTY.clone()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::block::entities::{block_entity_from_nbt, hopper::HopperBlockEntity};
    use crate::block::mod_block::tests::add_test_blocks;
    use pumpkin_data::item::Item;

    #[test]
    fn stores_are_saved_and_hoppers_use_their_sides() {
        add_test_blocks();
        let press = Block::from_name("test:press").unwrap();
        let place = BlockPos::new(1, 64, 1);
        let entity = StoresBlockEntity::new(press, place);
        assert_eq!(entity.size(), 3);
        let coal = ItemStack::new(9, &Item::COAL);
        assert!(!entity.is_valid_slot_for(0, &coal) && entity.is_valid_slot_for(1, &coal));
        // Things go into `in` from above, and out of `out` below.
        assert!(entity.can_place_item_through_face(1, &coal, Some(BlockDirection::Up)));
        assert!(!entity.can_place_item_through_face(1, &coal, Some(BlockDirection::Down)));
        entity.set_stack(1, coal);
        let hopper = HopperBlockEntity::new(place.down());
        assert!(matches!(
            HopperBlockEntity::try_take_from_source(&hopper, &entity),
            Ok(false)
        ));
        // `in` comes before `out`.
        entity.set_stack(2, ItemStack::new(2, &Item::STICK));
        let taken = HopperBlockEntity::try_take_from_source(&hopper, &entity);
        assert!(matches!(taken, Ok(true)));
        assert_eq!(hopper.get_stack(0).item, &Item::STICK);

        let tank = entity.contents.stores.find("tank").unwrap();
        entity.contents.amounts()[tank] = crate::stores::Amount {
            content: "minecraft:water".to_owned(),
            amount: 1500,
        };
        let mut saved = NbtCompound::new();
        entity.write_internal(&mut saved);
        let lost = NbtTag::Compound(NbtCompound::new());
        let NbtTag::Compound(stores) = saved.child_tags.get_mut("stores").unwrap() else {
            panic!("no stores")
        };
        stores.put("lost", lost);
        let entity = block_entity_from_nbt(&saved).unwrap();
        let mut again = NbtCompound::new();
        entity.write_internal(&mut again);
        let stores = again.get_compound("stores").unwrap();
        assert_eq!(stores.child_tags.len(), 4);
        let tank = stores.get_compound("tank").unwrap();
        assert_eq!(tank.get_long("amount"), Some(1500));
        let inventory = entity.get_inventory().unwrap();
        assert_eq!(inventory.get_stack(1).item_count, 9);
        assert_eq!(inventory.get_stack(2).item_count, 1);
    }
}
