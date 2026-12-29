use pumpkin_core::server::recipe::lookup::{RecipeInfo as Found, full_id};
use pumpkin_data::item::Item;
use pumpkin_data::recipes::RecipeCategoryTypes;
use pumpkin_inventory::Inventory;
use pumpkin_inventory::crafting::{
    crafting_inventory::CraftingInventory,
    crafting_screen_handler::{crafting_leftovers, match_crafting_recipe},
};
use pumpkin_macros::api;
use pumpkin_protocol::codec::recipe::{
    DynamicRecipe, OwnedBrewingRecipe, OwnedCookingRecipe, OwnedCookingRecipeType,
    OwnedCraftingRecipe, OwnedRecipeIngredient, OwnedRecipeResult, OwnedSmithingTransformRecipe,
    OwnedSmithingTrimRecipe, OwnedStonecutterRecipe,
};
use std::sync::Arc;
use tokio::sync::Mutex;

pub const API_SINCE: &str = "0.1.0";

#[api(import = "item-stack")]
pub type ItemStack = crate::item_stack::SharedStack;

/// Recipe category for the recipe book.
#[api]
#[derive(Clone, Copy)]
pub enum RecipeCategory {
    Building,
    Redstone,
    Equipment,
    Misc,
    Food,
    Blocks,
}

/// Represents an ingredient in a recipe.
#[api]
pub enum Ingredient {
    /// A specific item (e.g. "minecraft:diamond").
    Item(String),
    /// A tag group of items (e.g., "minecraft:logs").
    Tag(String),
    /// One of multiple specific items.
    OneOf(Vec<String>),
}

/// Represents a shaped crafting recipe.
#[api]
pub struct ShapedRecipe {
    /// The pattern of the recipe (e.g., `["# #", " s ", "# #"]`).
    pub pattern: Vec<String>,
    /// Mapping of characters in the pattern to ingredients.
    pub key: Vec<(String, Ingredient)>,
    /// The resulting item stack.
    pub output: ItemStack,
    /// The recipe group (optional).
    pub group: Option<String>,
    /// The recipe category in the recipe book.
    pub category: Option<RecipeCategory>,
    /// Whether to show a toast notification when the recipe is unlocked.
    pub show_notification: Option<bool>,
}

/// Represents a shapeless crafting recipe.
#[api]
pub struct ShapelessRecipe {
    /// The list of ingredients required.
    pub ingredients: Vec<Ingredient>,
    /// The resulting item stack.
    pub output: ItemStack,
    /// The recipe group (optional).
    pub group: Option<String>,
    /// The recipe category in the recipe book.
    pub category: Option<RecipeCategory>,
}

/// Represents a cooking recipe (Smelting, Blasting, Smoking, Campfire).
#[api]
pub struct CookingRecipe {
    /// The ingredient to cook.
    pub ingredient: Ingredient,
    /// The resulting item stack.
    pub output: ItemStack,
    /// Experience points awarded.
    pub experience: f32,
    /// Cooking time in ticks.
    pub cooking_time: u32,
    /// The recipe group (optional).
    pub group: Option<String>,
    /// The recipe category in the recipe book.
    pub category: Option<RecipeCategory>,
}

/// Types of cooking stations.
#[api]
#[derive(Clone, Copy)]
pub enum CookingType {
    Smelting,
    Blasting,
    Smoking,
    Campfire,
}

/// A stonecutter recipe.
#[api(since = "0.2.1")]
pub struct StonecuttingRecipe {
    pub ingredient: Ingredient,
    pub output: ItemStack,
    /// The recipe group (optional).
    pub group: Option<String>,
}

/// A smithing table recipe that turns the base into another item and keeps its components.
#[api(since = "0.2.1")]
pub struct SmithingTransformRecipe {
    pub template: Ingredient,
    pub base: Ingredient,
    pub addition: Ingredient,
    pub output: ItemStack,
}

/// A smithing table recipe that gives the base an armor trim.
#[api(since = "0.2.1")]
pub struct SmithingTrimRecipe {
    pub template: Ingredient,
    pub base: Ingredient,
    pub addition: Ingredient,
    /// The trim pattern, such as "minecraft:coast".
    pub pattern: String,
}

/// A brewing stand recipe. Items and potions are given by id.
#[api(since = "0.2.1")]
pub struct BrewingRecipe {
    pub input_item: String,
    /// Any potion fits without one.
    pub input_potion: Option<String>,
    /// The item in the upper slot.
    pub reagent: String,
    pub output_item: String,
    /// Without one, the potion stays the same.
    pub output_potion: Option<String>,
}

/// What there is to know about a recipe of any kind.
#[api(since = "0.2.1")]
pub struct RecipeInfo {
    pub id: String,
    /// The type as in a file of a data pack, such as "minecraft:smelting".
    pub kind: String,
    pub group: Option<String>,
    /// Shaped recipes list them row by row, without the empty places. Smithing recipes list the
    /// template, the base and the addition. It is empty where code decides what fits.
    pub ingredients: Vec<Ingredient>,
    /// Missing where it depends on what is used.
    pub output: Option<ItemStack>,
}

/// Common interface for registering recipes.
#[repr(transparent)]
#[derive(ref_cast::RefCast)]
pub struct RecipeManager(pub Arc<pumpkin_core::server::RecipeManager>);

impl<'a> From<&'a Arc<pumpkin_core::server::RecipeManager>> for &'a RecipeManager {
    fn from(manager: &'a Arc<pumpkin_core::server::RecipeManager>) -> Self {
        ref_cast::RefCast::ref_cast(manager)
    }
}

#[api(resource, mapped)]
impl RecipeManager {
    /// Registers a shaped crafting recipe.
    pub async fn register_shaped(&self, id: String, recipe: ShapedRecipe) {
        let result = recipe_output(&recipe.output).await;

        let category = recipe
            .category
            .map_or(RecipeCategoryTypes::Misc, RecipeCategoryTypes::from);

        let owned_recipe = OwnedCraftingRecipe::Shaped {
            recipe_id: Some(id),
            category,
            group: recipe.group,
            show_notification: recipe.show_notification.unwrap_or(true),
            key: recipe
                .key
                .into_iter()
                .map(|(k, ing)| {
                    (
                        k.chars().next().unwrap_or(' '),
                        OwnedRecipeIngredient::from(ing),
                    )
                })
                .collect(),
            pattern: recipe.pattern,
            result,
        };

        self.0.add_recipe(DynamicRecipe::Crafting(owned_recipe));
    }

    /// Registers a shapeless crafting recipe.
    pub async fn register_shapeless(&self, id: String, recipe: ShapelessRecipe) {
        let result = recipe_output(&recipe.output).await;

        let category = recipe
            .category
            .map_or(RecipeCategoryTypes::Misc, RecipeCategoryTypes::from);

        let owned_recipe = OwnedCraftingRecipe::Shapeless {
            recipe_id: Some(id),
            category,
            group: recipe.group,
            ingredients: recipe
                .ingredients
                .into_iter()
                .map(OwnedRecipeIngredient::from)
                .collect(),
            result,
        };

        self.0.add_recipe(DynamicRecipe::Crafting(owned_recipe));
    }

    /// Registers a cooking recipe.
    pub async fn register_cooking(
        &self,
        id: String,
        station_type: CookingType,
        recipe: CookingRecipe,
    ) {
        let result = recipe_output(&recipe.output).await;

        let category = recipe
            .category
            .map_or(RecipeCategoryTypes::Misc, RecipeCategoryTypes::from);

        let owned_cooking = OwnedCookingRecipe {
            recipe_id: id,
            category,
            group: recipe.group,
            ingredient: OwnedRecipeIngredient::from(recipe.ingredient),
            cooking_time: recipe.cooking_time as i32,
            experience: recipe.experience,
            result,
        };

        let dynamic_recipe = match station_type {
            CookingType::Smelting => {
                DynamicRecipe::Cooking(OwnedCookingRecipeType::Smelting(owned_cooking))
            }
            CookingType::Blasting => {
                DynamicRecipe::Cooking(OwnedCookingRecipeType::Blasting(owned_cooking))
            }
            CookingType::Smoking => {
                DynamicRecipe::Cooking(OwnedCookingRecipeType::Smoking(owned_cooking))
            }
            CookingType::Campfire => {
                DynamicRecipe::Cooking(OwnedCookingRecipeType::CampfireCooking(owned_cooking))
            }
        };

        self.0.add_recipe(dynamic_recipe);
    }

    /// Registers a stonecutter recipe. Like all recipes, it replaces one with the same id, stays
    /// after `/reload`, and players see it within a tick.
    #[api(since = "0.2.1")]
    pub async fn register_stonecutting(&self, id: String, recipe: StonecuttingRecipe) {
        let recipe = OwnedStonecutterRecipe {
            recipe_id: full_id(&id),
            group: recipe.group,
            ingredient: recipe.ingredient.into(),
            result: recipe_output(&recipe.output).await,
        };
        self.0.add_recipe(DynamicRecipe::Stonecutting(recipe));
    }

    /// Registers a smithing table recipe that turns an item into another.
    #[api(since = "0.2.1")]
    pub async fn register_smithing_transform(&self, id: String, recipe: SmithingTransformRecipe) {
        let recipe = OwnedSmithingTransformRecipe {
            recipe_id: full_id(&id),
            template: recipe.template.into(),
            base: recipe.base.into(),
            addition: recipe.addition.into(),
            result: recipe_output(&recipe.output).await,
        };
        self.0.add_recipe(DynamicRecipe::SmithingTransform(recipe));
    }

    /// Registers a smithing table recipe that gives an item an armor trim.
    #[api(since = "0.2.1")]
    #[expect(
        clippy::needless_pass_by_value,
        reason = "the WIT signature takes ownership"
    )]
    pub fn register_smithing_trim(&self, id: String, recipe: SmithingTrimRecipe) {
        let recipe = OwnedSmithingTrimRecipe {
            recipe_id: full_id(&id),
            template: recipe.template.into(),
            base: recipe.base.into(),
            addition: recipe.addition.into(),
            pattern: full_id(&recipe.pattern),
        };
        self.0.add_recipe(DynamicRecipe::SmithingTrim(recipe));
    }

    /// Registers a brewing stand recipe.
    #[api(since = "0.2.1")]
    #[expect(
        clippy::needless_pass_by_value,
        reason = "the WIT signature takes ownership"
    )]
    pub fn register_brewing(&self, id: String, recipe: BrewingRecipe) {
        let recipe = OwnedBrewingRecipe {
            recipe_id: full_id(&id),
            input_item: full_id(&recipe.input_item),
            input_potion: recipe.input_potion.as_deref().map(full_id),
            reagent: full_id(&recipe.reagent),
            output_item: full_id(&recipe.output_item),
            output_potion: recipe.output_potion.as_deref().map(full_id),
        };
        self.0.add_recipe(DynamicRecipe::Brewing(recipe));
    }

    /// Registers a recipe of any kind from the JSON of a data pack file.
    #[api(since = "0.2.1")]
    #[expect(
        clippy::needless_pass_by_value,
        reason = "the WIT signature takes ownership"
    )]
    pub fn register_json(&self, id: String, json: String) -> Result<(), String> {
        self.0.add_from_json(&id, &json)
    }

    /// Removes a recipe, also a vanilla one, until one with this id is registered again. Returns
    /// whether it was in use.
    #[api(since = "0.2.1")]
    #[expect(
        clippy::needless_pass_by_value,
        reason = "the WIT signature takes ownership"
    )]
    #[must_use]
    pub fn remove_recipe(&self, id: String) -> bool {
        self.0.remove_recipe(&full_id(&id))
    }

    /// The ids of all recipes that are in use.
    #[api(since = "0.2.1")]
    #[must_use]
    pub fn get_recipe_ids(&self) -> Vec<String> {
        self.0.recipe_ids()
    }

    #[api(since = "0.2.1")]
    #[expect(
        clippy::needless_pass_by_value,
        reason = "the WIT signature takes ownership"
    )]
    pub fn get_recipe(&self, id: String) -> Option<RecipeInfo> {
        self.0.recipe_info(&full_id(&id)).map(RecipeInfo::from)
    }

    /// The recipes that make an item.
    #[api(since = "0.2.1")]
    #[expect(
        clippy::needless_pass_by_value,
        reason = "the WIT signature takes ownership"
    )]
    pub fn get_recipes_for(&self, item_id: String) -> Vec<RecipeInfo> {
        let found = item(&item_id).map(|item| self.0.recipes_for(item));
        found.into_iter().flatten().map(RecipeInfo::from).collect()
    }

    /// The recipes that can use an item.
    #[api(since = "0.2.1")]
    #[expect(
        clippy::needless_pass_by_value,
        reason = "the WIT signature takes ownership"
    )]
    pub fn get_recipes_with(&self, item_id: String) -> Vec<RecipeInfo> {
        let found = item(&item_id).map(|item| self.0.recipes_with(item));
        found.into_iter().flatten().map(RecipeInfo::from).collect()
    }

    /// What a crafting grid with 1, 4 or 9 places makes. Nothing is used up.
    #[api(since = "0.2.1")]
    pub async fn craft(&self, grid: Vec<Option<ItemStack>>) -> Option<ItemStack> {
        let inventory = crafting_grid(grid).await?;
        let made = match_crafting_recipe(&inventory, Some(self.0.as_ref()))?.to_item_stack();
        (!made.is_empty()).then(|| Arc::new(Mutex::new(made)))
    }

    /// What stays in each place of such a grid if one of each item is used, such as an empty
    /// bucket. It is empty if the grid makes nothing.
    #[api(since = "0.2.1")]
    pub async fn get_crafting_leftovers(
        &self,
        grid: Vec<Option<ItemStack>>,
    ) -> Vec<Option<ItemStack>> {
        let Some(inventory) = crafting_grid(grid).await else {
            return Vec::new();
        };
        let left = crafting_leftovers(&inventory, Some(self.0.as_ref()));
        let left = left.into_iter().flatten();
        left.map(|stack| (!stack.is_empty()).then(|| Arc::new(Mutex::new(stack))))
            .collect()
    }
}

async fn crafting_grid(grid: Vec<Option<ItemStack>>) -> Option<CraftingInventory> {
    let size = [1usize, 2, 3]
        .into_iter()
        .find(|size| size * size == grid.len())?;
    let inventory = CraftingInventory::new(size as u8, size as u8);
    for (slot, stack) in grid.into_iter().enumerate() {
        if let Some(stack) = stack {
            inventory.set_stack(slot, stack.lock().await.clone());
        }
    }
    Some(inventory)
}

fn item(id: &str) -> Option<&'static Item> {
    Item::from_registry_key(id.strip_prefix("minecraft:").unwrap_or(id))
}

impl From<Found> for RecipeInfo {
    fn from(found: Found) -> Self {
        let ingredients = found.ingredients.into_iter().map(|part| match part {
            OwnedRecipeIngredient::Simple(id) => Ingredient::Item(id),
            OwnedRecipeIngredient::Tagged(tag) => Ingredient::Tag(tag),
            OwnedRecipeIngredient::OneOf(ids) => Ingredient::OneOf(ids),
        });
        Self {
            id: found.id,
            kind: found.kind,
            group: found.group,
            ingredients: ingredients.collect(),
            output: found.result.map(|stack| Arc::new(Mutex::new(stack))),
        }
    }
}

async fn recipe_output(stack: &ItemStack) -> OwnedRecipeResult {
    let stack = stack.lock().await;
    OwnedRecipeResult {
        item_id: stack.item.registry_key.to_string(),
        count: stack.item_count,
    }
}

impl From<RecipeCategory> for RecipeCategoryTypes {
    fn from(cat: RecipeCategory) -> Self {
        match cat {
            RecipeCategory::Building => Self::Building,
            RecipeCategory::Redstone => Self::Restone,
            RecipeCategory::Equipment => Self::Equipment,
            RecipeCategory::Misc => Self::Misc,
            RecipeCategory::Food => Self::Food,
            RecipeCategory::Blocks => Self::Blocks,
        }
    }
}

impl From<Ingredient> for OwnedRecipeIngredient {
    fn from(ing: Ingredient) -> Self {
        match ing {
            Ingredient::Item(id) => Self::Simple(id),
            Ingredient::Tag(tag) => Self::Tagged(tag),
            Ingredient::OneOf(items) => Self::OneOf(items),
        }
    }
}
