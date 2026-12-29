use std::any::Any;
use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};

use crate::inventory::Inventory;
use crate::window_property::PropertyDelegate;
use pumpkin_data::data_component_impl::BrewingFuelImpl;
use pumpkin_data::item::Item;
use pumpkin_data::item_stack::ItemStack;
use pumpkin_data::potion_brewing::{BREWING_RECIPE_IDS, BREWING_RECIPES, BrewingRecipe};
use pumpkin_protocol::codec::recipe::{DynamicRecipe, OwnedBrewingRecipe};

use crate::crafting::recipe_provider::{RecipeProvider, VanillaRecipes};
use pumpkin_data::screen::WindowType;

use crate::player::player_inventory::PlayerInventory;
use crate::screen_handler::{
    InventoryPlayer, ScreenHandler, ScreenHandlerBehaviour, ScreenProperty,
};
use crate::slot::Slot;

#[must_use]
pub fn is_fuel(stack: &ItemStack) -> bool {
    stack.get_data_component::<BrewingFuelImpl>().is_some()
}

/// Whether a recipe of vanilla, a pack or a plugin brews something with this item.
#[must_use]
pub fn is_ingredient(item: &Item, provider: Option<&dyn RecipeProvider>) -> bool {
    static ALL: &[BrewingRecipe] = &BREWING_RECIPES;
    let vanilla = VanillaRecipes::of(provider);
    let mut all = vanilla.of_list(ALL, BREWING_RECIPE_IDS);
    all.any(|recipe| recipe.ingredient() == item)
        || of_recipes(provider, |recipe| recipe.reagent == item.key())
}

/// Whether an item goes into the lower slots.
#[must_use]
pub fn fits_bottle_slot(item: &Item, provider: Option<&dyn RecipeProvider>) -> bool {
    is_potion_item(item) || of_recipes(provider, |recipe| recipe.input_item == item.key())
}

fn of_recipes(
    provider: Option<&dyn RecipeProvider>,
    fits: impl Fn(&OwnedBrewingRecipe) -> bool,
) -> bool {
    provider.is_some_and(|provider| {
        let recipes = provider.get_dynamic_recipes();
        let mut recipes = recipes.iter();
        recipes.any(|recipe| matches!(recipe, DynamicRecipe::Brewing(recipe) if fits(recipe)))
    })
}

#[must_use]
pub const fn is_potion_item(item: &Item) -> bool {
    item.id == Item::POTION.id
        || item.id == Item::SPLASH_POTION.id
        || item.id == Item::LINGERING_POTION.id
        || item.id == Item::GLASS_BOTTLE.id
}

pub struct BrewingScreenHandler {
    pub inventory: Arc<dyn Inventory>,
    pub behaviour: ScreenHandlerBehaviour,
    pub property_delegate: Arc<dyn PropertyDelegate>,
    pub recipe_provider: Option<Arc<dyn RecipeProvider>>,
}

impl BrewingScreenHandler {
    pub const BOTTLE_SLOT_START: usize = 0;
    pub const BOTTLE_SLOT_END: usize = 2;
    pub const INGREDIENT_SLOT: usize = 3;
    pub const FUEL_SLOT: usize = 4;
    pub const SLOT_COUNT: usize = 5;
    pub const DATA_COUNT: usize = 4;
    pub const INV_SLOT_START: usize = 5;
    pub const INV_SLOT_END: usize = 32;
    pub const USE_ROW_SLOT_START: usize = 32;
    pub const USE_ROW_SLOT_END: usize = 41;

    pub fn new(
        sync_id: u8,
        player_inventory: &Arc<PlayerInventory>,
        inventory: Arc<dyn Inventory>,
        property_delegate: &Arc<dyn PropertyDelegate>,
        recipe_provider: Option<Arc<dyn RecipeProvider>>,
    ) -> Self {
        let mut handler = Self {
            inventory: inventory.clone(),
            behaviour: ScreenHandlerBehaviour::new(sync_id, Some(WindowType::BrewingStand)),
            property_delegate: property_delegate.clone(),
            recipe_provider: recipe_provider.clone(),
        };

        handler.add_property(ScreenProperty::new(property_delegate.clone(), 0));
        handler.add_property(ScreenProperty::new(property_delegate.clone(), 1));
        handler.add_property(ScreenProperty::new(property_delegate.clone(), 2));
        handler.add_property(ScreenProperty::new(property_delegate.clone(), 3));

        for i in 0..3 {
            handler.add_slot(Arc::new(BrewingPotionSlot::new(
                inventory.clone(),
                i,
                recipe_provider.clone(),
            )));
        }
        handler.add_slot(Arc::new(BrewingIngredientSlot::new(
            inventory.clone(),
            3,
            recipe_provider,
        )));
        handler.add_slot(Arc::new(BrewingFuelSlot::new(inventory, 4)));

        let pi: Arc<dyn Inventory> = player_inventory.clone();
        handler.add_player_slots(&pi);

        handler
    }

    #[must_use]
    pub fn get_fuel(&self) -> i32 {
        self.property_delegate.get_property(1)
    }

    #[must_use]
    pub fn get_brewing_ticks(&self) -> i32 {
        self.property_delegate.get_property(0)
    }
}

impl ScreenHandler for BrewingScreenHandler {
    fn as_any(&self) -> &dyn Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }

    fn can_use(&self, player: &dyn InventoryPlayer) -> bool {
        self.inventory.still_valid(player)
    }

    fn get_behaviour(&self) -> &ScreenHandlerBehaviour {
        &self.behaviour
    }

    fn get_behaviour_mut(&mut self) -> &mut ScreenHandlerBehaviour {
        &mut self.behaviour
    }

    fn on_closed(&mut self, player: &dyn InventoryPlayer) {
        self.default_on_closed(player);
    }

    fn quick_move(&mut self, _player: &dyn InventoryPlayer, slot_index: i32) -> ItemStack {
        let mut clicked = ItemStack::EMPTY.clone();
        let slot = self.get_behaviour().slots.get(slot_index as usize).cloned();

        if let Some(slot) = slot {
            if !slot.has_stack() {
                return clicked;
            }

            let mut stack = slot.get_stack();
            clicked = stack.clone();

            if slot_index >= 5 {
                if is_fuel(&clicked) {
                    if self.insert_item(&mut stack, 4, 5, false)
                        || (is_ingredient(clicked.item, self.recipe_provider.as_deref())
                            && !self.insert_item(&mut stack, 3, 4, false))
                    {
                        // Unlike the arms below this one returns after a successful
                        // move, so the source slot has to be written back here.
                        if stack.is_empty() {
                            slot.set_stack(ItemStack::EMPTY.clone());
                        } else {
                            slot.set_stack(stack.clone());
                        }
                        return ItemStack::EMPTY.clone();
                    }
                } else if is_ingredient(clicked.item, self.recipe_provider.as_deref()) {
                    if !self.insert_item(&mut stack, 3, 4, false) {
                        return ItemStack::EMPTY.clone();
                    }
                } else if fits_bottle_slot(clicked.item, self.recipe_provider.as_deref()) {
                    if !self.insert_item(&mut stack, 0, 3, false) {
                        return ItemStack::EMPTY.clone();
                    }
                } else if (5..32).contains(&slot_index) {
                    if !self.insert_item(&mut stack, 32, 41, false) {
                        return ItemStack::EMPTY.clone();
                    }
                } else if (32..41).contains(&slot_index) {
                    if !self.insert_item(&mut stack, 5, 32, false) {
                        return ItemStack::EMPTY.clone();
                    }
                } else if !self.insert_item(&mut stack, 5, 41, false) {
                    return ItemStack::EMPTY.clone();
                }
            } else {
                if !self.insert_item(&mut stack, 5, 41, true) {
                    return ItemStack::EMPTY.clone();
                }

                slot.on_quick_move_crafted(stack.clone(), clicked.clone());
            }

            if stack.is_empty() {
                slot.set_stack(ItemStack::EMPTY.clone());
            } else {
                slot.set_stack(stack.clone());
            }

            if stack.item_count == clicked.item_count {
                return ItemStack::EMPTY.clone();
            }
        }

        clicked
    }
}

pub struct BrewingPotionSlot {
    inventory: Arc<dyn Inventory>,
    index: usize,
    id: AtomicU8,
    recipe_provider: Option<Arc<dyn RecipeProvider>>,
}

impl BrewingPotionSlot {
    #[must_use]
    pub fn new(
        inventory: Arc<dyn Inventory>,
        index: usize,
        recipe_provider: Option<Arc<dyn RecipeProvider>>,
    ) -> Self {
        Self {
            inventory,
            index,
            id: AtomicU8::new(0),
            recipe_provider,
        }
    }
}

impl Slot for BrewingPotionSlot {
    fn get_inventory(&self) -> Arc<dyn Inventory> {
        self.inventory.clone()
    }

    fn get_index(&self) -> usize {
        self.index
    }

    fn set_id(&self, id: usize) {
        self.id.store(id as u8, Ordering::Relaxed);
    }

    fn can_insert(&self, stack: &ItemStack) -> bool {
        fits_bottle_slot(stack.item, self.recipe_provider.as_deref())
    }

    fn get_max_item_count(&self) -> u8 {
        1
    }

    fn get_max_item_count_for_stack(&self, _stack: &ItemStack) -> u8 {
        1
    }

    fn get_stack(&self) -> ItemStack {
        self.inventory.get_stack(self.index)
    }

    fn get_cloned_stack(&self) -> ItemStack {
        self.inventory.get_stack(self.index)
    }

    fn has_stack(&self) -> bool {
        !self.inventory.get_stack(self.index).is_empty()
    }

    fn set_stack(&self, stack: ItemStack) {
        self.inventory.set_stack(self.index, stack);
    }

    fn set_stack_prev(&self, _stack: ItemStack, _previous_stack: ItemStack) {}

    fn mark_dirty(&self) {
        self.inventory.mark_dirty();
    }

    fn on_take_item(&self, player: &dyn InventoryPlayer, stack: &ItemStack) {
        if is_potion_item(stack.item) && stack.item.id != Item::GLASS_BOTTLE.id {
            player.on_brewed_potion();
            player.on_result_taken("brewing", stack);
        }
    }
}

pub struct BrewingIngredientSlot {
    inventory: Arc<dyn Inventory>,
    index: usize,
    id: AtomicU8,
    recipe_provider: Option<Arc<dyn RecipeProvider>>,
}

impl BrewingIngredientSlot {
    #[must_use]
    pub fn new(
        inventory: Arc<dyn Inventory>,
        index: usize,
        recipe_provider: Option<Arc<dyn RecipeProvider>>,
    ) -> Self {
        Self {
            inventory,
            index,
            id: AtomicU8::new(0),
            recipe_provider,
        }
    }
}

impl Slot for BrewingIngredientSlot {
    fn get_inventory(&self) -> Arc<dyn Inventory> {
        self.inventory.clone()
    }

    fn get_index(&self) -> usize {
        self.index
    }

    fn set_id(&self, id: usize) {
        self.id.store(id as u8, Ordering::Relaxed);
    }

    fn can_insert(&self, stack: &ItemStack) -> bool {
        is_ingredient(stack.item, self.recipe_provider.as_deref())
    }

    fn get_stack(&self) -> ItemStack {
        self.inventory.get_stack(self.index)
    }

    fn get_cloned_stack(&self) -> ItemStack {
        self.inventory.get_stack(self.index)
    }

    fn has_stack(&self) -> bool {
        !self.inventory.get_stack(self.index).is_empty()
    }

    fn set_stack(&self, stack: ItemStack) {
        self.inventory.set_stack(self.index, stack);
    }

    fn set_stack_prev(&self, _stack: ItemStack, _previous_stack: ItemStack) {}

    fn mark_dirty(&self) {
        self.inventory.mark_dirty();
    }
}

pub struct BrewingFuelSlot {
    inventory: Arc<dyn Inventory>,
    index: usize,
    id: AtomicU8,
}

impl BrewingFuelSlot {
    #[must_use]
    pub fn new(inventory: Arc<dyn Inventory>, index: usize) -> Self {
        Self {
            inventory,
            index,
            id: AtomicU8::new(0),
        }
    }
}

impl Slot for BrewingFuelSlot {
    fn get_inventory(&self) -> Arc<dyn Inventory> {
        self.inventory.clone()
    }

    fn get_index(&self) -> usize {
        self.index
    }

    fn set_id(&self, id: usize) {
        self.id.store(id as u8, Ordering::Relaxed);
    }

    fn can_insert(&self, stack: &ItemStack) -> bool {
        is_fuel(stack)
    }

    fn get_stack(&self) -> ItemStack {
        self.inventory.get_stack(self.index)
    }

    fn get_cloned_stack(&self) -> ItemStack {
        self.inventory.get_stack(self.index)
    }

    fn has_stack(&self) -> bool {
        !self.inventory.get_stack(self.index).is_empty()
    }

    fn set_stack(&self, stack: ItemStack) {
        self.inventory.set_stack(self.index, stack);
    }

    fn set_stack_prev(&self, _stack: ItemStack, _previous_stack: ItemStack) {}

    fn mark_dirty(&self) {
        self.inventory.mark_dirty();
    }
}

pub fn create_brewing(
    sync_id: u8,
    player_inventory: &Arc<PlayerInventory>,
    inventory: Arc<dyn Inventory>,
    property_delegate: &Arc<dyn PropertyDelegate>,
    recipe_provider: Option<Arc<dyn RecipeProvider>>,
) -> Option<BrewingScreenHandler> {
    let handler = BrewingScreenHandler::new(
        sync_id,
        player_inventory,
        inventory,
        property_delegate,
        recipe_provider,
    );
    Some(handler)
}
