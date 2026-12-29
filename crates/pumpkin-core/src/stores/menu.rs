//! Screens for the stores of a block, a mob or an item in the inventory of a player. Everyone who
//! opens the same block sees and changes the same things.
use super::Contents;
use super::carried::Carried;
use crate::block::entities::{BlockEntity, mod_stores::StoresBlockEntity};
use crate::entity::{EntityBase, player::Player};
use crate::plugin::api::gui::PluginGui;
use pumpkin_data::item_stack::ItemStack;
use pumpkin_data::mod_items;
use pumpkin_data::mod_stores::{Holds, Stores};
use pumpkin_data::screen::WindowType;
use pumpkin_inventory::player::player_inventory::PlayerInventory;
use pumpkin_inventory::screen_handler::{
    InventoryPlayer, ScreenHandler, ScreenHandlerBehaviour, ScreenProperty,
};
use pumpkin_inventory::slot::{NormalSlot, Slot};
use pumpkin_inventory::{Clearable, Inventory, PropertyDelegate, SimpleInventory};
use std::any::Any;
use std::sync::{Arc, PoisonError};

/// The names of all kinds of windows that have slots.
const WINDOWS: &[(&str, WindowType)] = &[
    ("generic_9x1", WindowType::Generic9x1),
    ("generic_9x2", WindowType::Generic9x2),
    ("generic_9x3", WindowType::Generic9x3),
    ("generic_9x4", WindowType::Generic9x4),
    ("generic_9x5", WindowType::Generic9x5),
    ("generic_9x6", WindowType::Generic9x6),
    ("generic_3x3", WindowType::Generic3x3),
    ("anvil", WindowType::Anvil),
    ("beacon", WindowType::Beacon),
    ("blast_furnace", WindowType::BlastFurnace),
    ("brewing_stand", WindowType::BrewingStand),
    ("crafting", WindowType::Crafting),
    ("enchantment", WindowType::Enchantment),
    ("furnace", WindowType::Furnace),
    ("grindstone", WindowType::Grindstone),
    ("hopper", WindowType::Hopper),
    ("loom", WindowType::Loom),
    ("shulker_box", WindowType::ShulkerBox),
    ("smithing", WindowType::Smithing),
    ("smoker", WindowType::Smoker),
    ("cartography_table", WindowType::CartographyTable),
    ("stonecutter", WindowType::Stonecutter),
];

const MAX_BARS: usize = 64;

/// How a screen shows stores.
#[derive(Clone)]
pub struct Layout {
    /// The vanilla window that clients open, such as `generic_9x3`.
    pub window: String,
    /// The store, the slot in it, and whether players can put things there.
    pub slots: Vec<(String, (u32, bool))>,
    /// The store and the number that means full. These are the properties of the window.
    pub bars: Vec<(String, u16)>,
}

/// The layout with numbers for the names.
pub struct Plan {
    window: WindowType,
    slots: Vec<(usize, bool)>,
    /// The place of the store, its capacity and the number that means full.
    bars: Vec<(usize, u64, u16)>,
}

impl Layout {
    /// Nothing if a name is wrong or if the window has less slots.
    #[must_use]
    pub fn plan(&self, stores: &Stores) -> Option<Plan> {
        let mut windows = WINDOWS.iter();
        let (_, window) = *windows.find(|(name, _)| *name == self.window)?;
        let slots = self.slots.iter().map(|(name, (slot, puts))| {
            let slots = stores.slots_of(stores.find(name)?);
            let slot = slots.start.checked_add(*slot as usize)?;
            slots.contains(&slot).then_some((slot, *puts))
        });
        let slots = slots.collect::<Option<Vec<_>>>()?;
        let bars = self.bars.iter().map(|(name, full)| {
            let place = stores.find(name)?;
            match stores.list()[place].holds {
                Holds::Amount { capacity, .. } if *full <= i16::MAX.cast_unsigned() => {
                    Some((place, capacity, *full))
                }
                _ => None,
            }
        });
        let bars = bars.collect::<Option<Vec<_>>>()?;
        let fits = slots.len() <= PluginGui::inventory_size(window) && bars.len() <= MAX_BARS;
        fits.then_some(Plan {
            window,
            slots,
            bars,
        })
    }
}

/// Whose stores a screen shows.
#[derive(Clone)]
pub enum Shown {
    Block(Arc<dyn BlockEntity>),
    /// A mob of a mod.
    Mob(Arc<dyn EntityBase>),
    Held(Arc<Held>),
}

impl Shown {
    pub fn contents<T>(&self, get: impl FnOnce(&Contents) -> T) -> Option<T> {
        match self {
            Self::Block(entity) => {
                let entity = entity.as_any().downcast_ref::<StoresBlockEntity>()?;
                Some(get(&entity.contents))
            }
            Self::Mob(mob) => {
                let carried = mob.get_entity().carried.as_ref()?;
                Some(get(&carried.load()))
            }
            Self::Held(held) => held.contents().map(|contents| get(&contents)),
        }
    }

    #[must_use]
    pub fn stores(&self) -> Option<&'static Stores> {
        self.contents(|contents| contents.stores)
    }

    #[must_use]
    pub fn inventory(&self) -> Arc<dyn Inventory> {
        match self {
            Self::Block(entity) => {
                let inventory = entity.clone().get_inventory();
                inventory.unwrap_or_else(|| Arc::new(SimpleInventory::new(0)))
            }
            Self::Mob(mob) => match &mob.get_entity().carried {
                Some(carried) => Arc::new(Carried(carried.load_full())),
                None => Arc::new(SimpleInventory::new(0)),
            },
            Self::Held(held) => held.clone(),
        }
    }

    fn is_near(&self, player: &dyn InventoryPlayer) -> bool {
        match self {
            Self::Block(entity) => {
                let player = player.as_any().downcast_ref::<Player>();
                player.is_some_and(|player| entity.still_valid_for(player))
            }
            Self::Mob(mob) => {
                let player = player.as_any().downcast_ref::<Player>();
                mob.get_entity().is_alive()
                    && player.is_some_and(|player| player.can_interact_with_entity(&**mob, 4.0))
            }
            Self::Held(held) => held.contents().is_some(),
        }
    }
}

/// What an item in the inventory of a player holds.
pub struct Held {
    pub player: Arc<PlayerInventory>,
    pub slot: usize,
    /// The number of the item. Another one is not opened.
    pub item: u16,
}

impl Held {
    fn open(&self, stack: &ItemStack) -> Option<Contents> {
        (stack.item.id == self.item).then(|| Contents::of_item(stack))?
    }

    fn contents(&self) -> Option<Contents> {
        self.open(&self.player.get_stack(self.slot))
    }

    fn change<T>(&self, slot: usize, change: impl FnOnce(&mut ItemStack) -> T) -> Option<T> {
        let mut change = Some(change);
        let mut changed = None;
        self.player.update_stack(self.slot, &mut |stack| {
            let Some(mut contents) = self.open(stack) else {
                return false;
            };
            let items = contents.items.get_mut();
            let items = items.unwrap_or_else(PoisonError::into_inner);
            let (Some(own), Some(change)) = (items.get_mut(slot), change.take()) else {
                return false;
            };
            changed = Some(change(own));
            contents.put_into(stack);
            true
        });
        changed
    }
}

impl Inventory for Held {
    fn size(&self) -> usize {
        self.contents()
            .map_or(0, |contents| contents.stores.slots())
    }

    fn is_empty(&self) -> bool {
        (0..self.size()).all(|slot| self.get_stack(slot).is_empty())
    }

    fn get_stack(&self, slot: usize) -> ItemStack {
        let items = self.contents().map(|contents| contents.items.into_inner());
        let items = items.map(|items| items.unwrap_or_else(PoisonError::into_inner));
        let stack = items.and_then(|items| items.into_iter().nth(slot));
        stack.unwrap_or_else(|| ItemStack::EMPTY.clone())
    }

    fn remove_stack(&self, slot: usize) -> ItemStack {
        self.remove_stack_specific(slot, u8::MAX)
    }

    fn remove_stack_specific(&self, slot: usize, amount: u8) -> ItemStack {
        let taken = self.change(slot, |stack| {
            if stack.is_empty() {
                ItemStack::EMPTY.clone()
            } else {
                stack.split(amount)
            }
        });
        taken.unwrap_or_else(|| ItemStack::EMPTY.clone())
    }

    fn set_stack(&self, slot: usize, stack: ItemStack) {
        self.change(slot, |own| *own = stack);
    }

    fn update_stack(&self, slot: usize, update: &mut dyn FnMut(&mut ItemStack) -> bool) -> bool {
        self.change(slot, update).unwrap_or(false)
    }

    fn is_valid_slot_for(&self, slot: usize, stack: &ItemStack) -> bool {
        let stores = self.contents().map(|contents| contents.stores);
        let store = stores.and_then(|stores| stores.of_slot(slot));
        store.is_some_and(|store| store.takes_item(stack.item)) && !super::is_container(stack)
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}

impl Clearable for Held {
    fn clear(&self) {
        for slot in 0..self.size() {
            self.remove_stack(slot);
        }
    }
}

struct Bars(Shown, Vec<(usize, u64, u16)>);

impl PropertyDelegate for Bars {
    fn get_property(&self, index: i32) -> i32 {
        let bar = usize::try_from(index).ok().and_then(|bar| self.1.get(bar));
        let Some(&(place, capacity, full)) = bar else {
            return 0;
        };
        let amount = self.0.contents(|contents| contents.amounts()[place].amount);
        let part = u128::from(amount.unwrap_or(0)) * u128::from(full) / u128::from(capacity.max(1));
        i32::try_from(part).unwrap_or(0)
    }

    fn set_property(&self, _index: i32, _value: i32) {}

    fn get_properties_size(&self) -> i32 {
        self.1.len() as i32
    }
}

struct StoreSlot {
    slot: NormalSlot,
    puts: bool,
}

impl Slot for StoreSlot {
    fn get_inventory(&self) -> Arc<dyn Inventory> {
        self.slot.get_inventory()
    }

    fn get_index(&self) -> usize {
        self.slot.get_index()
    }

    fn set_id(&self, index: usize) {
        self.slot.set_id(index);
    }

    fn mark_dirty(&self) {
        self.slot.mark_dirty();
    }

    fn can_insert(&self, stack: &ItemStack) -> bool {
        self.puts
            && self
                .get_inventory()
                .is_valid_slot_for(self.get_index(), stack)
    }
}

pub struct StoreScreenHandler {
    shown: Shown,
    behaviour: ScreenHandlerBehaviour,
}

impl StoreScreenHandler {
    #[must_use]
    pub fn new(sync_id: u8, player: &Arc<PlayerInventory>, shown: &Shown, plan: Plan) -> Self {
        let mut behaviour = ScreenHandlerBehaviour::new(sync_id, Some(plan.window));
        let size = PluginGui::inventory_size(plan.window);
        behaviour.container_slots = size;
        let mut handler = Self {
            shown: shown.clone(),
            behaviour,
        };
        let inventory = shown.inventory();
        for &(slot, puts) in &plan.slots {
            let slot = NormalSlot::new(inventory.clone(), slot);
            handler.add_slot(Arc::new(StoreSlot { slot, puts }));
        }
        // The window has more slots than the stores.
        let unused: Arc<dyn Inventory> = Arc::new(SimpleInventory::new(size));
        for slot in plan.slots.len()..size {
            let slot = NormalSlot::new(unused.clone(), slot);
            handler.add_slot(Arc::new(StoreSlot { slot, puts: false }));
        }
        let player: Arc<dyn Inventory> = player.clone();
        handler.add_player_slots(&player);
        let count = plan.bars.len() as u8;
        let bars: Arc<dyn PropertyDelegate> = Arc::new(Bars(shown.clone(), plan.bars));
        for bar in 0..count {
            handler.add_property(ScreenProperty::new(bars.clone(), bar));
        }
        handler
    }
}

impl ScreenHandler for StoreScreenHandler {
    /// This is asked before every click, so nothing is put into something that is gone.
    fn can_use(&self, player: &dyn InventoryPlayer) -> bool {
        self.shown.is_near(player)
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }

    fn get_behaviour(&self) -> &ScreenHandlerBehaviour {
        &self.behaviour
    }

    fn get_behaviour_mut(&mut self) -> &mut ScreenHandlerBehaviour {
        &mut self.behaviour
    }

    fn quick_move(&mut self, player: &dyn InventoryPlayer, slot_index: i32) -> ItemStack {
        let slot = self.behaviour.slots[slot_index as usize].clone();
        let mut stack = slot.get_stack();
        if stack.is_empty() || !slot.can_take_items(player) {
            return ItemStack::EMPTY.clone();
        }
        let before = stack.clone();
        let own = self.behaviour.container_slots as i32;
        let all = self.behaviour.slots.len() as i32;
        let moved = if slot_index < own {
            self.insert_item(&mut stack, own, all, true)
        } else {
            self.insert_item(&mut stack, 0, own, false)
        };
        if !moved {
            return ItemStack::EMPTY.clone();
        }
        if stack.is_empty() {
            stack = ItemStack::EMPTY.clone();
        }
        slot.set_stack(stack);
        before
    }
}

/// The item in a slot of a player, if it holds something.
#[must_use]
pub fn held(player: &Player, slot: usize) -> Option<Shown> {
    if slot >= PlayerInventory::MAIN_SIZE {
        return None;
    }
    let inventory = player.inventory();
    let item = inventory.get_stack(slot).item;
    mod_items::stores(item)?;
    let held = Held {
        player: inventory.clone(),
        slot,
        item: item.id,
    };
    Some(Shown::Held(Arc::new(held)))
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::block::mod_block::tests::add_test_blocks;
    use crate::entity::ai::test_support::{java_sound_recipient, server};
    use crate::stores::moves::tests::add_test_items;
    use pumpkin_data::dimension::Dimension;
    use pumpkin_data::{Block, item::Item};
    use pumpkin_util::math::position::BlockPos;
    use pumpkin_world::chunk::ChunkData;
    use pumpkin_world::world::BlockFlags;

    /// The mobs of the tests must be there already.
    pub fn look_into_a_bag(
        server: &std::sync::Arc<crate::server::Server>,
        world: &std::sync::Arc<crate::world::World>,
    ) -> Result<(), Box<dyn std::error::Error>> {
        use crate::entity::EntityBase;
        use crate::entity::r#type::from_type;
        use pumpkin_data::entity::EntityType;
        let (player, _peer) = java_sound_recipient(server, world, "Rider")?;
        let kind = EntityType::from_name("caves:brute").ok_or("no brute")?;
        let place = player.get_entity().pos.load();
        let brute = from_type(kind, place, world, uuid::Uuid::new_v4());
        let shown = Shown::Mob(brute.clone());
        let layout = Layout {
            window: "generic_9x1".to_owned(),
            slots: vec![("sack".to_owned(), (0, true))],
            bars: Vec::new(),
        };
        let plan = layout.plan(shown.stores().ok_or("no stores")?);
        let plan = plan.ok_or("no plan")?;
        let mut screen = StoreScreenHandler::new(1, player.inventory(), &shown, plan);
        let sticks = ItemStack::new(20, &Item::STICK);
        player.inventory().set_stack(9, sticks);
        // The first slot of the player comes after the nine of the window.
        screen.quick_move(player.as_ref(), 9);
        assert_eq!(shown.inventory().get_stack(0).item_count, 20);
        assert!(screen.can_use(player.as_ref()));
        brute.get_entity().remove();
        assert!(!screen.can_use(player.as_ref()));
        Ok(())
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn two_players_see_the_same_and_a_bag_stays_closed()
    -> Result<(), Box<dyn std::error::Error>> {
        add_test_blocks();
        add_test_items();
        let folder = tempfile::tempdir()?;
        let server = server(&folder).await?;
        let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
        let (alex, _alex) = java_sound_recipient(&server, &world, "Alex")?;
        let (steve, _steve) = java_sound_recipient(&server, &world, "Steve")?;
        let place = BlockPos::new(3, 70, 3);
        let chunk = ChunkData::empty_sync(0, 0);
        world
            .level
            .loaded_chunks
            .insert(place.chunk_position(), chunk);
        let press = Block::from_name("test:press").ok_or("no press")?;
        world.set_block_state(&place, press.default_state.id, BlockFlags::FORCE_STATE);
        let shown = Shown::Block(world.get_block_entity(&place).ok_or("no entity")?);
        let layout = |window: &str, slots: &[(&str, bool)], bars: &[(&str, u16)]| Layout {
            window: window.to_owned(),
            slots: slots
                .iter()
                .map(|(name, puts)| ((*name).to_owned(), (0, *puts)))
                .collect(),
            bars: bars
                .iter()
                .map(|(name, full)| ((*name).to_owned(), *full))
                .collect(),
        };
        let machine = layout("hopper", &[("in", true), ("out", false)], &[("power", 50)]);
        let stores = shown.stores().ok_or("no stores")?;
        assert!(
            layout("beacon", &[("in", true), ("out", false)], &[])
                .plan(stores)
                .is_none()
        );
        let open = |player: &Player| {
            let plan = machine.plan(stores)?;
            Some(StoreScreenHandler::new(1, player.inventory(), &shown, plan))
        };
        let (mut first, second) = (open(&alex).ok_or("screen")?, open(&steve).ok_or("screen")?);
        alex.inventory()
            .set_stack(9, ItemStack::new(20, &Item::COAL));
        // The first slot of the player comes after the five of the window.
        first.quick_move(alex.as_ref(), 5);
        let slots = &second.behaviour.slots;
        assert_eq!(slots[0].get_stack().item_count, 20);
        assert!(slots[0].can_insert(&ItemStack::new(1, &Item::COAL)));
        assert!(!slots[1].can_insert(&ItemStack::new(1, &Item::COAL)));
        shown.contents(|contents| contents.amounts()[4].amount = 60);
        assert_eq!(second.behaviour.properties[0].get(), 30);
        world.set_block_state(&place, Block::AIR.default_state.id, BlockFlags::NOTIFY_ALL);
        assert!(!first.can_use(alex.as_ref()));

        let bag = Item::from_registry_key("test:bag").ok_or("no bag")?;
        steve.inventory().set_stack(0, ItemStack::new(1, bag));
        let shown = held(&steve, 0).ok_or("not held")?;
        let pocket = shown.inventory();
        assert!(!pocket.is_valid_slot_for(0, &ItemStack::new(1, bag)));
        pocket.set_stack(1, ItemStack::new(5, &Item::STICK));
        assert!(shown.is_near(steve.as_ref()) && pocket.get_stack(1).item_count == 5);
        let taken = steve.inventory().remove_stack(0);
        assert!(!shown.is_near(steve.as_ref()));
        let contents = Contents::of_item(&taken).ok_or("no contents")?;
        assert_eq!(contents.write().child_tags.len(), 1);
        server.shutdown().await;
        Ok(())
    }
}
