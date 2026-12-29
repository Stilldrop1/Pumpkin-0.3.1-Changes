//! Moves things between everything that holds something: blocks and entities of mods, vanilla
//! containers, players, and what mobs wear.
//!
//! All moves of a request are tried on copies first. What can not be done leaves everything as it
//! was, and nothing gets lost or doubled if a hopper or a player is faster.
use super::carried::Carried;
use super::worn::Worn;
use super::{Amount, Contents};
use crate::block::blocks::cauldron;
use crate::block::entities::{
    BlockEntity, hopper::HopperBlockEntity, mod_stores::StoresBlockEntity,
};
use crate::entity::EntityBase;
use crate::world::World;
use pumpkin_data::item_stack::ItemStack;
use pumpkin_data::mod_stores::{Access, Holds, Stores, bucket};
use pumpkin_data::{BlockDirection, BlockStateId, mod_items};
use pumpkin_inventory::Inventory;
use pumpkin_util::math::position::BlockPos;
use pumpkin_util::math::vector3::Vector3;
use pumpkin_world::world::BlockFlags;
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, PoisonError};
use uuid::Uuid;

/// The one store of things that have no stores of a mod.
pub const ITEMS: &str = "items";

/// How often a request is tried when others change the same things.
const TRIES: usize = 3;

pub enum Goods {
    /// Items like this one. The count does not matter.
    Item(ItemStack),
    Content {
        unit: String,
        content: String,
    },
}

/// Where something comes from or goes to.
pub struct Spot {
    /// The place in the list of holders.
    pub holder: usize,
    /// Every store that fits is used without this.
    pub store: Option<String>,
    /// Counted from the start of the store.
    pub slot: Option<usize>,
}

pub struct Step {
    /// The mod makes the things if there is nothing here.
    pub from: Option<Spot>,
    /// The things are used up if there is nothing here.
    pub to: Option<Spot>,
    pub goods: Goods,
    pub amount: u64,
    /// Nothing at all happens if less can be moved.
    pub exact: bool,
}

enum Kind {
    Nothing,
    /// A block of a mod.
    Block(Arc<dyn BlockEntity>),
    Plain(Arc<dyn Inventory>),
    /// A mob of a mod.
    Mob(Arc<Contents>),
    /// Its place and state.
    Cauldron(BlockPos, BlockStateId),
    /// The item in a slot of another space. Its changes are changes of that slot.
    Item {
        space: usize,
        slot: usize,
    },
}

/// Two holders can be the same thing seen from two sides.
#[derive(Clone, PartialEq, Eq)]
enum Key {
    Block(&'static str, BlockPos),
    Entity(Uuid),
    Slot(usize, usize),
    /// Nothing else is the same.
    Loose(usize),
}

/// Something that can hold things, with the changes that are planned.
struct Space {
    key: Key,
    kind: Kind,
    world: Arc<World>,
    position: Vector3<f64>,
    /// The old and the new stack.
    slots: BTreeMap<usize, (ItemStack, ItemStack)>,
    amounts: Option<Vec<Amount>>,
}

impl Space {
    fn contents(&self) -> Option<&Contents> {
        match &self.kind {
            Kind::Block(entity) => {
                let entity = entity.as_any().downcast_ref::<StoresBlockEntity>();
                entity.map(|entity| &entity.contents)
            }
            Kind::Mob(contents) => Some(contents),
            _ => None,
        }
    }

    fn inventory(&self) -> Option<Arc<dyn Inventory>> {
        match &self.kind {
            Kind::Block(entity) => entity.clone().get_inventory(),
            Kind::Plain(inventory) => Some(inventory.clone()),
            Kind::Mob(contents) => Some(Arc::new(Carried(contents.clone()))),
            _ => None,
        }
    }

    fn amounts(&self) -> Option<Vec<Amount>> {
        if let Kind::Cauldron(_, state) = self.kind {
            let (content, amount) = cauldron::fluid_in(state)?;
            return Some(vec![Amount {
                content: content.to_owned(),
                amount,
            }]);
        }
        self.contents().map(|contents| contents.amounts().clone())
    }

    fn mark(&self) {
        if let Kind::Block(entity) = &self.kind
            && let Some(entity) = entity.as_any().downcast_ref::<StoresBlockEntity>()
        {
            Inventory::mark_dirty(entity);
        } else if let Some(inventory) = self.inventory() {
            inventory.mark_dirty();
        }
    }
}

/// What a store has in it. The list of [`Holders::read`] has one of these for each store.
pub enum Found {
    Items(Vec<ItemStack>),
    Amount {
        unit: String,
        capacity: u64,
        now: Amount,
    },
}

impl Found {
    #[must_use]
    pub const fn amount(&self) -> Option<&Amount> {
        match self {
            Self::Items(_) => None,
            Self::Amount { now, .. } => Some(now),
        }
    }
}

/// The things that a request is about.
#[derive(Default)]
pub struct Holders {
    spaces: Vec<Space>,
    /// The space and the side of each holder.
    list: Vec<(usize, Option<BlockDirection>)>,
}

impl Holders {
    fn add(&mut self, side: Option<BlockDirection>, space: Space) {
        let known = self.spaces.iter().position(|own| own.key == space.key);
        let place = known.unwrap_or(self.spaces.len());
        if known.is_none() {
            self.spaces.push(space);
        }
        self.list.push((place, side));
    }

    /// The chunk of the block has to be loaded.
    pub fn add_block(
        &mut self,
        world: &Arc<World>,
        position: BlockPos,
        side: Option<BlockDirection>,
    ) {
        let entity = world.get_block_entity(&position);
        let own = entity.filter(|entity| entity.as_any().is::<StoresBlockEntity>());
        let state = world.get_block_state_id(&position);
        let is_cauldron = cauldron::fluid_in(state).is_some();
        let cauldron = || is_cauldron.then_some(Kind::Cauldron(position, state));
        let plain = || HopperBlockEntity::get_block_container(world, &position).map(Kind::Plain);
        let kind = own.map(Kind::Block).or_else(cauldron).or_else(plain);
        let space = Space {
            key: Key::Block(world.dimension.minecraft_name, position),
            kind: kind.unwrap_or(Kind::Nothing),
            world: world.clone(),
            position: position.to_centered_f64(),
            slots: BTreeMap::new(),
            amounts: None,
        };
        self.add(side, space);
    }

    pub fn add_entity(
        &mut self,
        world: &Arc<World>,
        entity: &Arc<dyn EntityBase>,
        side: Option<BlockDirection>,
    ) {
        let base = entity.get_entity();
        let space = Space {
            key: Key::Entity(base.entity_uuid),
            kind: kind_of(entity),
            world: world.clone(),
            position: base.pos.load(),
            slots: BTreeMap::new(),
            amounts: None,
        };
        self.add(side, space);
    }

    /// Items that are nowhere in the world. The position is where they are dropped if need be.
    pub fn add_loose(
        &mut self,
        world: &Arc<World>,
        inventory: Arc<dyn Inventory>,
        position: Vector3<f64>,
    ) {
        let space = Space {
            key: Key::Loose(self.spaces.len()),
            kind: Kind::Plain(inventory),
            world: world.clone(),
            position,
            slots: BTreeMap::new(),
            amounts: None,
        };
        self.add(None, space);
    }

    /// The item in a slot of an earlier holder. It holds nothing if there are more than one.
    pub fn add_item(&mut self, holder: usize, store: Option<&str>, slot: usize) -> Option<()> {
        let &(space, _) = self.list.get(holder)?;
        let slots = match (store, self.stores(space)) {
            (Some(name), Some(stores)) => stores.slots_of(stores.find(name)?),
            (None, Some(stores)) => 0..stores.slots(),
            (_, None) => 0..self.spaces[space].inventory()?.size(),
        };
        let slot = slots.start + slot;
        if !slots.contains(&slot) {
            return None;
        }
        let own = &self.spaces[space];
        let item = Space {
            key: Key::Slot(space, slot),
            kind: Kind::Item { space, slot },
            world: own.world.clone(),
            position: own.position,
            slots: BTreeMap::new(),
            amounts: None,
        };
        self.add(None, item);
        Some(())
    }

    fn stores(&self, space: usize) -> Option<&'static Stores> {
        if let Kind::Item { space, slot } = self.spaces[space].kind {
            let stack = self.stack(space, slot);
            return mod_items::stores(stack.item).filter(|_| stack.item_count == 1);
        }
        if let Kind::Cauldron(..) = self.spaces[space].kind {
            return Some(bucket());
        }
        let contents = self.spaces[space].contents();
        contents.map(|contents| contents.stores)
    }

    /// What the item in a slot holds, if this is one.
    fn inside(&self, space: usize) -> Option<Contents> {
        let Kind::Item { space, slot } = self.spaces[space].kind else {
            return None;
        };
        Contents::of_item(&self.stack(space, slot))
    }

    fn change_inside(&mut self, space: usize, change: impl FnOnce(&mut Contents)) {
        if let Kind::Item { space: outer, slot } = self.spaces[space].kind
            && let Some(mut contents) = self.inside(space)
        {
            let mut stack = self.stack(outer, slot);
            change(&mut contents);
            contents.put_into(&mut stack);
            self.set_stack(outer, slot, stack);
        }
    }

    #[must_use]
    pub const fn len(&self) -> usize {
        self.list.len()
    }

    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.list.is_empty()
    }

    /// The name of each store that the holder shows at its side, and what is in it.
    #[must_use]
    pub fn read(&self, holder: usize) -> Vec<(String, Found)> {
        let Some(&(space, side)) = self.list.get(holder) else {
            return Vec::new();
        };
        let stack = |slot| self.stack(space, slot);
        let Some(stores) = self.stores(space) else {
            let size = self.spaces[space]
                .inventory()
                .map(|inventory| inventory.size());
            let items = |size| Found::Items((0..size).map(stack).collect());
            let found = size.map(|size| (ITEMS.to_owned(), items(size)));
            return found.into_iter().collect();
        };
        let list = stores.list().iter().enumerate();
        let shown = list.filter(|(_, store)| {
            side.is_none_or(|side| {
                if !matches!(self.spaces[space].kind, Kind::Block(_)) {
                    return true;
                }
                let access = store.sides[side.to_index() as usize];
                access.puts || access.takes
            })
        });
        let found = shown.map(|(place, store)| {
            let found = match &store.holds {
                Holds::Items(_) => Found::Items(stores.slots_of(place).map(stack).collect()),
                Holds::Amount { unit, capacity } => Found::Amount {
                    unit: unit.clone(),
                    capacity: *capacity,
                    now: self.amount(space, place),
                },
            };
            (store.name.clone(), found)
        });
        found.collect()
    }

    /// Moves everything, or nothing. The answer is how much each step moved. `really` is false to
    /// find out what would happen.
    pub fn run(&mut self, steps: &[Step], really: bool) -> Option<Vec<u64>> {
        /// Amounts are only changed while this is held.
        static MOVING: Mutex<()> = Mutex::new(());
        let _moving = MOVING.lock().unwrap_or_else(PoisonError::into_inner);
        for _ in 0..TRIES {
            for space in &mut self.spaces {
                if let Kind::Cauldron(position, state) = &mut space.kind {
                    *state = space.world.get_block_state_id(position);
                }
                space.slots.clear();
                space.amounts = None;
            }
            let moved = steps.iter().map(|step| {
                let moved = self.plan(step)?;
                (moved == step.amount || !step.exact).then_some(moved)
            });
            let moved = moved.collect::<Option<Vec<_>>>()?;
            if !really || self.commit() {
                return Some(moved);
            }
        }
        None
    }

    /// Nothing comes back if taking the things changes what was put, such as a bag into itself.
    fn plan(&mut self, step: &Step) -> Option<u64> {
        let there = step.from.as_ref().map_or(step.amount, |from| {
            self.change(from, &step.goods, step.amount, Way::Look)
        });
        let moved = step
            .to
            .as_ref()
            .map_or(there, |to| self.change(to, &step.goods, there, Way::Put));
        // How much fits is only known now.
        let taken = step.from.as_ref().map_or(moved, |from| {
            self.change(from, &step.goods, moved, Way::Take)
        });
        (taken == moved).then_some(moved)
    }

    /// Changes the copies as far as possible, and returns how much that is.
    fn change(&mut self, spot: &Spot, goods: &Goods, amount: u64, way: Way) -> u64 {
        let Some(&(space, side)) = self.list.get(spot.holder) else {
            return 0;
        };
        match goods {
            Goods::Item(item) => {
                let mut left = amount;
                let slots = self.slots(space, side, spot, item, way);
                // Stacks that are there come first.
                for empty in [false, true] {
                    for &slot in &slots {
                        let stack = self.stack(space, slot);
                        if stack.is_empty() == empty {
                            left -= self.change_stack(space, slot, stack, item, left, way);
                        }
                    }
                }
                amount - left
            }
            Goods::Content { unit, content } => {
                self.change_amounts(space, side, spot, (unit, content), amount, way)
            }
        }
    }

    fn change_stack(
        &mut self,
        space: usize,
        slot: usize,
        mut stack: ItemStack,
        item: &ItemStack,
        amount: u64,
        way: Way,
    ) -> u64 {
        if !stack.is_empty() && !stack.are_items_and_components_equal(item) {
            return 0;
        }
        let count = stack.item_count;
        let room = if way == Way::Put {
            let inventory = self.spaces[space].inventory();
            let most = inventory.map_or(99, |inventory| inventory.get_max_count_per_stack());
            most.min(item.get_max_stack_size()).saturating_sub(count)
        } else {
            count
        };
        let moved = u8::try_from(amount).unwrap_or(u8::MAX).min(room);
        if moved > 0 && way != Way::Look {
            if way == Way::Take {
                stack.decrement(moved);
            } else {
                stack = item.copy_with_count(count + moved);
            }
            self.set_stack(space, slot, stack);
        }
        u64::from(moved)
    }

    fn change_amounts(
        &mut self,
        space: usize,
        side: Option<BlockDirection>,
        spot: &Spot,
        (unit, content): (&str, &str),
        amount: u64,
        way: Way,
    ) -> u64 {
        let Some(stores) = self.stores(space) else {
            return 0;
        };
        // A bucket is full or empty.
        let is_bucket = std::ptr::eq(stores, bucket());
        let whole = |fits| if is_bucket && fits < 1000 { 0 } else { fits };
        let mut left = amount;
        for (place, store) in stores.list().iter().enumerate() {
            let Holds::Amount {
                unit: own,
                capacity,
            } = &store.holds
            else {
                continue;
            };
            let named = spot.store.as_ref().is_none_or(|name| *name == store.name);
            // Only blocks of mods have sides.
            let open = is_bucket || !matches!(self.spaces[space].kind, Kind::Block(_));
            let access = side
                .filter(|_| !open)
                .map(|side| store.sides[side.to_index() as usize]);
            if own != unit || !named || !access.is_none_or(|access| way.fits(access)) {
                continue;
            }
            let mut now = self.amount(space, place);
            let moved = if way == Way::Put {
                let fits = now.amount == 0 || now.content == content;
                if fits && store.takes_content(content) {
                    whole(left.min(capacity.saturating_sub(now.amount)))
                } else {
                    0
                }
            } else if now.content == content {
                whole(left.min(now.amount))
            } else {
                0
            };
            if moved == 0 {
                continue;
            }
            left -= moved;
            if way == Way::Put {
                content.clone_into(&mut now.content);
                now.amount += moved;
            } else {
                now.amount -= moved;
            }
            if now.amount == 0 {
                now.content.clear();
            }
            if way != Way::Look {
                self.set_amount(space, place, now);
            }
        }
        amount - left
    }

    /// The slots that can be used for an item.
    fn slots(
        &self,
        space: usize,
        side: Option<BlockDirection>,
        spot: &Spot,
        item: &ItemStack,
        way: Way,
    ) -> Vec<usize> {
        let stores = self.stores(space);
        let inventory = self.spaces[space].inventory();
        let size = inventory.as_ref().map(|inventory| inventory.size());
        let size = size.or_else(|| Some(stores?.slots())).unwrap_or(0);
        let named = match (&spot.store, stores) {
            (None, _) => 0..size,
            (Some(name), Some(stores)) => stores
                .find(name)
                .map_or(0..0, |store| stores.slots_of(store)),
            (Some(name), None) if name == ITEMS => 0..size,
            (Some(_), None) => 0..0,
        };
        let mut slots: Vec<_> = named.collect();
        if let Some(slot) = spot.slot {
            slots = slots.get(slot).copied().into_iter().collect();
        }
        let Some(inventory) = inventory else {
            if way == Way::Put {
                // Nothing that holds items goes into an item.
                let nested = super::is_container(item);
                let store = |slot: &usize| stores?.of_slot(*slot);
                slots.retain(|slot| {
                    !nested && store(slot).is_some_and(|store| store.takes_item(item.item))
                });
            }
            return slots;
        };
        slots.retain(|slot| {
            let slot = *slot;
            if way == Way::Put && !inventory.is_valid_slot_for(slot, item) {
                return false;
            }
            let Some(side) = side.filter(|_| inventory.is_sided()) else {
                return true;
            };
            inventory.get_slots_for_face(side).contains(&slot)
                && if way == Way::Put {
                    inventory.can_place_item_through_face(slot, item, Some(side))
                } else {
                    inventory.can_take_item_through_face(slot, item, side)
                }
        });
        slots
    }

    fn stack(&self, space: usize, slot: usize) -> ItemStack {
        if let Some(contents) = self.inside(space) {
            let items = contents.items.into_inner();
            return items
                .unwrap_or_else(PoisonError::into_inner)
                .swap_remove(slot);
        }
        let space = &self.spaces[space];
        let planned = space.slots.get(&slot).map(|(_, new)| new.clone());
        planned.unwrap_or_else(|| {
            let inventory = space.inventory();
            inventory.map_or_else(|| ItemStack::EMPTY.clone(), |own| own.get_stack(slot))
        })
    }

    fn set_stack(&mut self, space: usize, slot: usize, stack: ItemStack) {
        if let Kind::Item { .. } = self.spaces[space].kind {
            return self.change_inside(space, |contents| {
                let items = contents.items.get_mut();
                items.unwrap_or_else(PoisonError::into_inner)[slot] = stack;
            });
        }
        let old = self.stack(space, slot);
        let planned = self.spaces[space].slots.entry(slot);
        planned.or_insert_with(|| (old, ItemStack::EMPTY.clone())).1 = stack;
    }

    fn amount(&self, space: usize, place: usize) -> Amount {
        if let Some(contents) = self.inside(space) {
            return contents.amounts().swap_remove(place);
        }
        let space = &self.spaces[space];
        let planned = space.amounts.as_ref().map(|amounts| amounts[place].clone());
        let now = || Some(space.amounts()?.swap_remove(place));
        planned.or_else(now).unwrap_or_default()
    }

    fn set_amount(&mut self, space: usize, place: usize, amount: Amount) {
        if let Kind::Item { .. } = self.spaces[space].kind {
            return self.change_inside(space, |contents| contents.amounts()[place] = amount);
        }
        let space = &mut self.spaces[space];
        if space.amounts.is_none() {
            space.amounts = space.amounts();
        }
        if let Some(amounts) = &mut space.amounts {
            amounts[place] = amount;
        }
    }

    /// Makes the plan real. Nothing changes if something that has to go away is gone already.
    fn commit(&self) -> bool {
        let mut filled = Vec::new();
        for space in &self.spaces {
            let Kind::Cauldron(position, state) = space.kind else {
                continue;
            };
            let Some(new) = space.amounts.as_ref().and_then(|amounts| amounts.first()) else {
                continue;
            };
            if !cauldron::set_fluid(&space.world, position, state, &new.content) {
                empty_again(&filled);
                return false;
            }
            filled.push((space, position, state));
        }
        if self.commit_rest() {
            self.write_down();
            return true;
        }
        empty_again(&filled);
        false
    }

    /// Tells the journal what was changed together.
    fn write_down(&self) {
        for space in &self.spaces {
            let Some(server) = space.world.server.upgrade() else {
                continue;
            };
            if space.slots.is_empty() && space.amounts.is_none() {
                continue;
            }
            match space.key {
                Key::Block(_, position) => {
                    server.journal.block(&space.world, position);
                    // It could be in the other half of a chest.
                    let block = space.world.get_block(&position);
                    for side in BlockDirection::horizontal() {
                        let next = position.offset(side.to_offset());
                        if matches!(space.kind, Kind::Plain(_))
                            && space.world.get_block(&next) == block
                        {
                            server.journal.block(&space.world, next);
                        }
                    }
                }
                Key::Entity(id) => {
                    if let Some(player) = space.world.get_player_by_uuid(id) {
                        server.journal.player(&player);
                    } else if let Some(entity) = space.world.get_entity_by_uuid(id) {
                        server.journal.entity(&space.world, &entity);
                    }
                }
                Key::Slot(..) | Key::Loose(_) => {}
            }
        }
    }

    fn commit_rest(&self) -> bool {
        let changes = || {
            let all = self.spaces.iter();
            let all = all.filter_map(|space| Some((space, space.inventory()?)));
            all.flat_map(|(space, inventory)| {
                let slots = space.slots.iter();
                slots.map(move |(slot, (old, new))| (space, inventory.clone(), *slot, old, new))
            })
        };
        let grows = |old: &ItemStack, new: &ItemStack| {
            let same = old.is_empty() || old.are_items_and_components_equal(new);
            same && new.item_count > old.item_count
        };
        let mut done = Vec::new();
        for (space, inventory, slot, old, new) in changes() {
            if grows(old, new) {
                continue;
            }
            if replace(inventory.as_ref(), slot, old, new) {
                done.push((space, inventory, slot, old, new));
                continue;
            }
            for (space, inventory, slot, old, new) in done {
                if !replace(inventory.as_ref(), slot, new, old) {
                    space.give_back(inventory.as_ref(), slot, taken(old, new));
                }
            }
            return false;
        }
        for space in &self.spaces {
            if let Some((contents, amounts)) = space.contents().zip(space.amounts.as_ref()) {
                contents.amounts().clone_from(amounts);
            }
        }
        for (space, inventory, slot, old, new) in changes() {
            if grows(old, new) && !replace(inventory.as_ref(), slot, old, new) {
                let more = new.copy_with_count(new.item_count - old.item_count);
                space.give_back(inventory.as_ref(), slot, more);
            }
        }
        for space in &self.spaces {
            if !space.slots.is_empty() || space.amounts.is_some() {
                space.mark();
            }
        }
        true
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Way {
    /// How much could be taken.
    Look,
    Take,
    Put,
}

impl Way {
    const fn fits(self, access: Access) -> bool {
        match self {
            Self::Put => access.puts,
            Self::Look | Self::Take => access.takes,
        }
    }
}

impl Space {
    /// Something else was faster. What does not fit into the slot falls to the ground.
    fn give_back(&self, inventory: &dyn Inventory, slot: usize, mut stack: ItemStack) {
        let most = inventory
            .get_max_count_per_stack()
            .min(stack.get_max_stack_size());
        inventory.update_stack(slot, &mut |now| {
            let fits = now.is_empty() || now.are_items_and_components_equal(&stack);
            let count = if now.is_empty() { 0 } else { now.item_count };
            let more = most.saturating_sub(count).min(stack.item_count);
            if !fits || more == 0 {
                return false;
            }
            *now = stack.copy_with_count(count + more);
            stack.decrement(more);
            true
        });
        self.world.spawn_item_at(self.position, stack);
    }
}

fn kind_of(entity: &Arc<dyn EntityBase>) -> Kind {
    if let Some(player) = entity.get_player() {
        return Kind::Plain(player.inventory().clone());
    }
    if let Some(carried) = &entity.get_entity().carried {
        return Kind::Mob(carried.load_full());
    }
    if let Some(inventory) = entity.get_container_inventory() {
        return Kind::Plain(inventory);
    }
    if entity.get_living_entity().is_some() {
        return Kind::Plain(Arc::new(Worn(entity.clone())));
    }
    Kind::Nothing
}

/// Puts cauldrons back to how they were.
fn empty_again(filled: &[(&Space, BlockPos, BlockStateId)]) {
    for (space, position, state) in filled {
        let flags = BlockFlags::NOTIFY_ALL;
        space.world.set_block_state(position, *state, flags);
    }
}

/// What went away when a stack became another one.
fn taken(old: &ItemStack, new: &ItemStack) -> ItemStack {
    let kept = if old.are_items_and_components_equal(new) {
        new.item_count
    } else {
        0
    };
    old.copy_with_count(old.item_count.saturating_sub(kept))
}

fn replace(inventory: &dyn Inventory, slot: usize, old: &ItemStack, new: &ItemStack) -> bool {
    inventory.update_stack(slot, &mut |now| {
        let same = now.are_equal(old) || (now.is_empty() && old.is_empty());
        if same {
            *now = new.clone();
        }
        same
    })
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::block::entities::chest::ChestBlockEntity;
    use crate::block::mod_block::tests::add_test_blocks;
    use crate::mods::hooks::ItemHook;
    use crate::test_support::TestWorld;
    use pumpkin_data::Block;
    use pumpkin_data::abilities::Ability;
    use pumpkin_data::entity::EntityType;
    use pumpkin_data::item::Item;
    use pumpkin_data::mod_stores::{FLUID, POWER, Store};
    use pumpkin_nbt::compound::NbtCompound;
    use pumpkin_world::chunk::ChunkData;

    /// Things to hold and one that melts. The items can only be added once.
    /// The answer is the number of the bucket of `test:oil`.
    #[expect(clippy::too_many_lines, reason = "It is a list")]
    pub fn add_test_items() -> u16 {
        static ONCE: std::sync::Once = std::sync::Once::new();
        ONCE.call_once(|| {
            let item = |name: &str, hooks, stores| mod_items::Declaration {
                name: name.to_owned(),
                like: &Item::STICK,
                components: NbtCompound::new(),
                rules: mod_items::Rules {
                    hooks,
                    abilities: (name == "test:bag").then_some(Ability::LeadTie.bit()),
                    ..mod_items::Rules::default()
                },
                stores: Stores::new(stores).unwrap(),
                retired: false,
            };
            let store = |name: &str, holds| Store {
                name: name.to_owned(),
                holds,
                only: Vec::new(),
                sides: [Access::default(); 6],
                by_hand: false,
            };
            let power = Holds::Amount {
                unit: POWER.to_owned(),
                capacity: 500,
            };
            let hooks = [ItemHook::Ground, ItemHook::Wear, ItemHook::Destroyed];
            let hooks = hooks.iter().map(|hook| hook.bit()).sum();
            let ice = item("test:ice", hooks, Vec::new());
            let bag = store("pocket", Holds::Items(2));
            let hooks = ItemHook::Landed.bit() | ItemHook::Worn.bit();
            let mut bag = item("test:bag", hooks, vec![bag, store("power", power)]);
            bag.rules.bonuses.push(mod_items::Bonus {
                attribute: pumpkin_data::attributes::Attributes::MAX_HEALTH,
                operation: pumpkin_data::data_component_impl::Operation::AddValue,
                slot: &pumpkin_data::data_component_impl::EquipmentSlot::CHEST,
                per: "power".to_owned(),
                amount: 0.1,
                most: None,
            });
            bag.rules.durability = Some(mod_items::Durability {
                per: "power".to_owned(),
                most: 500,
            });
            bag.rules.throw = Some(mod_items::Throw {
                speed: 1.5,
                gravity: 0.03,
                drag: 0.99,
                damage: 4.0,
                explosion: None,
                sound: pumpkin_data::sound::Sound::EntitySnowballThrow,
            });
            let mut bucket = item("test:oil_bucket", 0, Vec::new());
            bucket.like = &Item::WATER_BUCKET;
            let compass = item("test:compass", ItemHook::Carried.bit(), Vec::new());
            let mut slingshot = item("test:slingshot", 0, Vec::new());
            slingshot.like = &Item::BOW;
            slingshot.rules.launcher = Some(mod_items::Launcher {
                ammunition: vec!["minecraft:flint".to_owned()],
                held_ammunition: vec!["minecraft:clay_ball".to_owned()],
                draw_time: 5.0,
                velocity: 2.0,
                spread: 0.0,
                projectile: Some(&EntityType::SNOWBALL),
                creative_ammunition: &Item::FLINT,
            });
            let mut egg = item("test:egg", 0, Vec::new());
            egg.like = &Item::COW_SPAWN_EGG;
            let placing = |name: &str, like, kind: &str| {
                let mut item = item(name, 0, Vec::new());
                item.like = like;
                item.rules.places = Some(kind.to_owned());
                item
            };
            let raft = placing("test:raft", &Item::OAK_BOAT, "caves:raft");
            let cart = placing("test:cart", &Item::CHEST_MINECART, "caves:cart");
            let brute = placing("test:brute_egg", &Item::PIG_SPAWN_EGG, "caves:brute");
            let mut hidden = item("test:hidden", 0, Vec::new());
            hidden.rules.flag = Some("test:off");
            let pail = placing("test:pail", &Item::COD_BUCKET, "salmon");
            let mut items = vec![ice, bag, bucket, compass, slingshot];
            items.extend([egg, raft, cart, brute, pail, hidden]);
            let mut bound = item("test:bound", 0, Vec::new());
            bound.rules.no_throwing = true;
            bound.rules.lifetime = Some(200);
            items.push(bound);
            let mut clipper = item("test:clipper", 0, Vec::new());
            clipper.rules.abilities = Some(Ability::ShearsHarvest.bit());
            items.push(clipper);
            for (name, like) in [
                ("test:longbow", &Item::BOW),
                ("test:repeater", &Item::CROSSBOW),
                ("test:harpoon", &Item::TRIDENT),
            ] {
                let mut weapon = item(name, 0, Vec::new());
                weapon.like = like;
                items.push(weapon);
            }
            items.push(item("test:wrench", ItemHook::UseFirst.bit(), Vec::new()));
            // The block `test:rye` knows this one by its number.
            assert_eq!(items.len(), 17);
            let mut seeds = item("test:rye_seeds", 0, Vec::new());
            seeds.like = &Item::WHEAT_SEEDS;
            items.push(seeds);
            mod_items::publish(items).unwrap();
        });
        Item::COUNT + 2
    }

    #[test]
    fn a_hidden_item_is_not_in_commands() {
        use pumpkin_command::argument_types::{
            argument_type::ArgumentType, item::ItemStackArgumentType,
        };
        use pumpkin_command::string_reader::StringReader;

        add_test_items();
        let reads = |name: &str| {
            let argument = ItemStackArgumentType;
            let read =
                ArgumentType::<crate::command::context::command_source::CommandSource>::parse;
            read(&argument, &mut StringReader::new(name)).is_ok()
        };
        assert!(reads("test:bag") && !reads("test:hidden"));
        assert!(mod_items::names().all(|name| name != "test:hidden"));
    }

    #[expect(clippy::unnecessary_wraps, reason = "steps can also have none")]
    fn spot(holder: usize, store: Option<&str>) -> Option<Spot> {
        let store = store.map(str::to_owned);
        Some(Spot {
            holder,
            store,
            slot: None,
        })
    }

    fn step(from: Option<Spot>, to: Option<Spot>, goods: Goods, amount: u64, exact: bool) -> Step {
        Step {
            from,
            to,
            goods,
            amount,
            exact,
        }
    }

    #[tokio::test]
    async fn everything_moves_or_nothing() {
        add_test_blocks();
        let world = TestWorld::new();
        let place = BlockPos::new(3, 70, 3);
        let chunk = ChunkData::empty_sync(0, 0);
        world
            .level
            .loaded_chunks
            .insert(place.chunk_position(), chunk);
        let press = Block::from_name("test:press").unwrap();
        for (position, block) in [(place, press), (place.up(), &Block::CHEST)] {
            world.set_block_state(&position, block.default_state.id, BlockFlags::FORCE_STATE);
        }
        world.add_block_entity(Arc::new(ChestBlockEntity::new(place.up())));
        let chest = world.get_block_entity(&place.up()).unwrap();
        let chest = chest.get_inventory().unwrap();
        chest.set_stack(4, ItemStack::new(40, &Item::COAL));

        let mut holders = Holders::default();
        holders.add_block(&world, place.up(), None);
        holders.add_block(&world, place, Some(BlockDirection::Up));
        holders.add_block(&world, place, None);
        let coal = || Goods::Item(ItemStack::new(1, &Item::COAL));
        let content = |unit: &str, content: &str| Goods::Content {
            unit: unit.to_owned(),
            content: content.to_owned(),
        };
        let water = || content(FLUID, "minecraft:water");
        let fill = |amount| step(None, spot(2, Some("tank")), water(), amount, true);
        // The tank is too small, so the coal stays too.
        let steps = [
            step(spot(0, None), spot(1, None), coal(), 9, true),
            fill(5000),
        ];
        assert_eq!(holders.run(&steps, true), None);
        assert_eq!(chest.get_stack(4).item_count, 40);
        let steps = [
            step(spot(0, None), spot(1, None), coal(), 9, true),
            fill(1500),
        ];
        assert_eq!(holders.run(&steps, false), Some(vec![9, 1500]));
        assert_eq!(chest.get_stack(4).item_count, 40);
        assert_eq!(holders.run(&steps, true), Some(vec![9, 1500]));
        assert_eq!(chest.get_stack(4).item_count, 31);
        // What a mod wrote down about the chest stays with it, and stops nothing.
        let read = || world.get_block_entity_custom_data(&place.up(), "kit", "note");
        world.set_block_entity_custom_data(
            &place.up(),
            "kit",
            "note",
            pumpkin_nbt::tag::NbtTag::Int(7),
        );
        let one = [step(spot(0, None), spot(1, None), coal(), 1, true)];
        assert_eq!(holders.run(&one, true), Some(vec![1]));
        assert_eq!(chest.get_stack(4).item_count, 30);
        assert_eq!(read(), Some(pumpkin_nbt::tag::NbtTag::Int(7)));
        let one = [step(spot(2, Some("in")), None, coal(), 1, true)];
        assert_eq!(holders.run(&one, true), Some(vec![1]));

        // Only `out` gives something here, and there is no lava with the water.
        let back = step(spot(1, None), spot(0, None), coal(), 64, false);
        let lava = step(
            None,
            spot(2, None),
            content(FLUID, "minecraft:lava"),
            1,
            false,
        );
        let power = step(None, spot(2, None), content(POWER, POWER), 170, false);
        assert_eq!(
            holders.run(&[back, lava, power], true),
            Some(vec![0, 0, 100])
        );
        // The machine makes a stick of the coal.
        let stick = Goods::Item(ItemStack::new(1, &Item::STICK));
        let work = [
            step(spot(2, Some("in")), None, coal(), 9, true),
            step(None, spot(2, Some("out")), stick, 1, true),
            step(spot(2, Some("tank")), None, water(), 1500, true),
        ];
        assert_eq!(holders.run(&work, true), Some(vec![9, 1, 1500]));
        let found = holders.read(2);
        let names: Vec<_> = found.iter().map(|(name, _)| name.as_str()).collect();
        assert_eq!(names, ["a_mold", "in", "out", "tank", "power"]);
        assert!(matches!(&found[1].1, Found::Items(items) if items[0].is_empty()));
        assert!(matches!(&found[2].1, Found::Items(items) if items[0].item == &Item::STICK));
        assert!(matches!(&found[3].1, Found::Amount { now, .. } if *now == Amount::default()));
        assert_eq!(holders.read(1).len(), 4);
    }

    #[tokio::test]
    async fn items_can_hold_things_too() {
        add_test_items();
        let world = TestWorld::new();
        let place = BlockPos::new(3, 70, 3);
        let chunk = ChunkData::empty_sync(0, 0);
        world
            .level
            .loaded_chunks
            .insert(place.chunk_position(), chunk);
        let state = Block::BARREL.default_state.id;
        world.set_block_state(&place, state, BlockFlags::NOTIFY_ALL);
        let barrel = world
            .get_block_entity(&place)
            .unwrap()
            .get_inventory()
            .unwrap();
        let bag = Item::from_registry_key("test:bag").unwrap();
        barrel.set_stack(0, ItemStack::new(1, bag));
        barrel.set_stack(1, ItemStack::new(70, &Item::COAL));
        barrel.set_stack(2, ItemStack::new(1, &Item::BUCKET));
        let mut holders = Holders::default();
        holders.add_block(&world, place, None);
        for slot in [0, 2] {
            holders.add_item(0, None, slot).unwrap();
        }
        let fluid = |name: &str| Goods::Content {
            unit: FLUID.to_owned(),
            content: format!("minecraft:{name}"),
        };
        let power = || Goods::Content {
            unit: POWER.to_owned(),
            content: POWER.to_owned(),
        };
        let coal = || Goods::Item(ItemStack::new(1, &Item::COAL));
        let steps = [
            step(spot(0, None), spot(1, None), coal(), 66, true),
            step(None, spot(1, None), power(), 600, false),
            step(None, spot(2, None), fluid("water"), 999, false),
            step(None, spot(2, None), fluid("lava"), 1000, true),
        ];
        assert_eq!(holders.run(&steps, true), Some(vec![66, 500, 0, 1000]));
        assert_eq!(barrel.get_stack(1).item_count, 4);
        assert_eq!(barrel.get_stack(2).item, &Item::LAVA_BUCKET);
        let found = holders.read(1);
        assert!(matches!(&found[0].1, Found::Items(items) if items[0].item_count == 64));

        // The bag does not go into itself, and is like new without its things.
        let goods = Goods::Item(barrel.get_stack(0));
        let nested = step(spot(0, None), spot(1, None), goods, 1, false);
        assert_eq!(holders.run(&[nested], true), Some(vec![0]));
        let empty = [
            step(spot(1, None), spot(0, None), coal(), 66, true),
            step(spot(1, None), None, power(), 500, true),
            step(spot(2, None), None, fluid("lava"), 1000, true),
        ];
        assert_eq!(holders.run(&empty, true), Some(vec![66, 500, 1000]));
        assert!(barrel.get_stack(0).are_equal(&ItemStack::new(1, bag)));
        assert_eq!(barrel.get_stack(2).item, &Item::BUCKET);
    }

    #[tokio::test]
    async fn a_cauldron_is_filled_and_emptied() {
        let world = TestWorld::new();
        let place = BlockPos::new(3, 70, 3);
        let chunk = ChunkData::empty_sync(0, 0);
        world
            .level
            .loaded_chunks
            .insert(place.chunk_position(), chunk);
        let state = Block::CAULDRON.default_state.id;
        world.set_block_state(&place, state, BlockFlags::NOTIFY_ALL);
        let mut holders = Holders::default();
        holders.add_block(&world, place, Some(BlockDirection::Up));
        let water = |amount, fills: bool| {
            let goods = Goods::Content {
                unit: FLUID.to_owned(),
                content: "minecraft:water".to_owned(),
            };
            let there = spot(0, None);
            let (from, to) = if fills { (None, there) } else { (there, None) };
            [step(from, to, goods, amount, false)]
        };
        assert_eq!(holders.run(&water(700, true), true), Some(vec![0]));
        assert_eq!(holders.run(&water(1500, true), true), Some(vec![1000]));
        assert_eq!(world.get_block(&place), &Block::WATER_CAULDRON);
        assert_eq!(holders.run(&water(400, false), true), Some(vec![0]));
        assert_eq!(holders.run(&water(1000, false), true), Some(vec![1000]));
        assert_eq!(world.get_block_state_id(&place), state);
    }

    /// A hopper takes an item between the plan and the change.
    #[tokio::test]
    async fn nothing_is_doubled_when_others_are_faster() {
        let world = TestWorld::new();
        let place = BlockPos::new(3, 70, 3);
        let chunk = ChunkData::empty_sync(0, 0);
        world
            .level
            .loaded_chunks
            .insert(place.chunk_position(), chunk);
        for position in [place, place.up()] {
            let state = Block::BARREL.default_state.id;
            world.set_block_state(&position, state, BlockFlags::NOTIFY_ALL);
        }
        let mut holders = Holders::default();
        holders.add_block(&world, place, None);
        holders.add_block(&world, place.up(), None);
        let barrel = |place| {
            world
                .get_block_entity(&place)
                .unwrap()
                .get_inventory()
                .unwrap()
        };
        let (from, to) = (barrel(place), barrel(place.up()));
        from.set_stack(0, ItemStack::new(8, &Item::COAL));
        from.set_stack(1, ItemStack::new(8, &Item::STICK));
        for item in [&Item::COAL, &Item::STICK] {
            let goods = Goods::Item(ItemStack::new(1, item));
            assert_eq!(
                holders.plan(&step(spot(0, None), spot(1, None), goods, 8, true)),
                Some(8)
            );
        }
        from.remove_stack_specific(1, 1);
        assert!(!holders.commit());
        assert_eq!(
            (from.get_stack(0).item_count, from.get_stack(1).item_count),
            (8, 7)
        );
        assert!(to.is_empty());
    }

    #[test]
    fn the_wear_of_an_item_follows_its_power() {
        use pumpkin_data::data_component_impl::CustomDataImpl;
        use pumpkin_data::item_stack::DamageResult;

        add_test_items();
        let bag = Item::from_registry_key("test:bag").unwrap();
        let mut stack = ItemStack::new(1, bag);
        let empty = stack.clone();
        assert_eq!(
            (stack.get_damage(), stack.get_max_damage()),
            (499, Some(500))
        );

        let mut data = NbtCompound::new();
        let (mut all, mut power) = (NbtCompound::new(), NbtCompound::new());
        power.put_string("content", POWER.to_owned());
        power.put_long("amount", 400);
        all.put_compound("power", power);
        data.put_compound("pumpkin:stores", all);
        stack.set_data_component(CustomDataImpl::new(data));
        // This is also what happens when it is loaded or something puts power into it.
        let mut stack = ItemStack::read_item_stack(&stack.to_nbt().unwrap()).unwrap();
        assert_eq!(stack.get_damage(), 100);

        // Wear takes power, and without power it stays.
        assert_eq!(stack.damage_item(150), DamageResult::Damaged);
        assert_eq!(stack.get_damage(), 250);
        assert!((mod_items::value(&stack, "power") - 250.0).abs() < f64::EPSILON);
        let _ = stack.damage_item(1000);
        assert!(stack.are_equal(&empty));
    }
}
