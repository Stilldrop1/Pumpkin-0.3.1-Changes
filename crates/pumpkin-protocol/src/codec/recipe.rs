use pumpkin_data::recipes::RecipeCategoryTypes;

use pumpkin_data::fluid::Fluid;
use pumpkin_data::item::Item;
use pumpkin_data::tag::Taggable;

#[derive(Clone, Debug)]
pub enum OwnedRecipeIngredient {
    Simple(String),
    Tagged(String),
    OneOf(Vec<String>),
}

impl OwnedRecipeIngredient {
    #[must_use]
    pub fn match_item(&self, item: &Item) -> bool {
        match self {
            Self::Simple(id) => {
                let name = item.key();
                name == *id
            }
            Self::Tagged(tag) => item.is_tagged_with(tag).unwrap_or(false),
            Self::OneOf(ids) => {
                let name = item.key();
                ids.contains(&name)
            }
        }
    }
}

#[derive(Clone, Debug)]
pub struct OwnedRecipeResult {
    pub item_id: String,
    pub count: u8,
    // TODO: Add components/enchantments if needed for the display result
}

#[derive(Clone, Debug)]
pub enum OwnedCraftingRecipe {
    Shaped {
        recipe_id: Option<String>,
        category: RecipeCategoryTypes,
        group: Option<String>,
        show_notification: bool,
        key: Vec<(char, OwnedRecipeIngredient)>,
        pattern: Vec<String>,
        result: OwnedRecipeResult,
    },
    Shapeless {
        recipe_id: Option<String>,
        category: RecipeCategoryTypes,
        group: Option<String>,
        ingredients: Vec<OwnedRecipeIngredient>,
        result: OwnedRecipeResult,
    },
}

#[derive(Clone, Debug)]
pub struct OwnedCookingRecipe {
    pub recipe_id: String,
    pub category: RecipeCategoryTypes,
    pub group: Option<String>,
    pub ingredient: OwnedRecipeIngredient,
    pub cooking_time: i32,
    pub experience: f32,
    pub result: OwnedRecipeResult,
}

#[derive(Clone, Debug)]
pub enum OwnedCookingRecipeType {
    Blasting(OwnedCookingRecipe),
    Smelting(OwnedCookingRecipe),
    Smoking(OwnedCookingRecipe),
    CampfireCooking(OwnedCookingRecipe),
}

impl OwnedCookingRecipeType {
    #[must_use]
    pub const fn recipe(&self) -> &OwnedCookingRecipe {
        match self {
            Self::Blasting(recipe)
            | Self::Smelting(recipe)
            | Self::Smoking(recipe)
            | Self::CampfireCooking(recipe) => recipe,
        }
    }
}

#[derive(Clone, Debug)]
pub struct OwnedBrewingRecipe {
    pub recipe_id: String,
    pub input_item: String,
    pub input_potion: Option<String>,
    pub reagent: String,
    pub output_item: String,
    pub output_potion: Option<String>,
}

#[derive(Clone, Debug)]
pub struct OwnedStonecutterRecipe {
    pub recipe_id: String,
    pub group: Option<String>,
    pub ingredient: OwnedRecipeIngredient,
    pub result: OwnedRecipeResult,
}

#[derive(Clone, Debug)]
pub struct OwnedSmithingTransformRecipe {
    pub recipe_id: String,
    pub template: OwnedRecipeIngredient,
    pub base: OwnedRecipeIngredient,
    pub addition: OwnedRecipeIngredient,
    pub result: OwnedRecipeResult,
}

#[derive(Clone, Debug)]
pub struct OwnedSmithingTrimRecipe {
    pub recipe_id: String,
    pub template: OwnedRecipeIngredient,
    pub base: OwnedRecipeIngredient,
    pub addition: OwnedRecipeIngredient,
    pub pattern: String,
}

#[derive(Clone, Debug)]
pub struct OwnedSpecialCraftingRecipe {
    pub recipe_id: String,
    pub category: RecipeCategoryTypes,
}

/// An ingredient that code of a mod can have a say in.
#[derive(Clone, Debug)]
pub struct OwnIngredient {
    /// Any item is fine without this.
    pub items: Option<OwnedRecipeIngredient>,
    /// The name of a test that a stack also has to pass, and the JSON of the ingredient.
    pub test: Option<(String, String)>,
}

impl OwnIngredient {
    /// Whether the item is right. A test can still refuse the stack.
    #[must_use]
    pub fn match_item(&self, item: &Item) -> bool {
        self.items
            .as_ref()
            .is_none_or(|items| items.match_item(item))
    }
}

/// A fluid that a recipe uses up.
#[derive(Clone, Debug)]
pub struct OwnFluid {
    /// The name of a fluid, or of a tag after a `#`.
    pub name: String,
    pub amount: u64,
}

impl OwnFluid {
    #[must_use]
    pub fn matches(&self, name: &str, amount: u64) -> bool {
        amount >= self.amount
            && self.name.strip_prefix('#').map_or_else(
                || self.name == name,
                |tag| {
                    let name = name.strip_prefix("minecraft:").unwrap_or(name);
                    let fluid = Fluid::from_registry_key(name);
                    fluid.is_some_and(|fluid| fluid.is_tagged_with(tag) == Some(true))
                },
            )
    }
}

#[derive(Clone, Debug)]
pub enum OwnRecipeShape {
    /// Row by row, with nothing where no item can be. Empty rows and columns around it are cut.
    Shaped {
        width: usize,
        places: Vec<Option<OwnIngredient>>,
    },
    Shapeless(Vec<OwnIngredient>),
    /// The file has neither a pattern nor ingredients, so any items fit.
    Free,
}

/// A recipe with a type that a mod made up. Clients do not get it.
#[derive(Clone, Debug)]
pub struct OwnRecipe {
    pub recipe_id: String,
    /// The type, with its namespace.
    pub kind: String,
    pub shape: OwnRecipeShape,
    pub result: Option<OwnedRecipeResult>,
    /// Whether a mod works out the result.
    pub computed: bool,
    pub fluids: Vec<OwnFluid>,
    /// The names of the fluids that it makes too, and how much.
    pub made_fluids: Vec<(String, u64)>,
    /// The whole file, for what else the mod wants to know.
    pub json: String,
}

#[derive(Clone, Debug)]
pub enum DynamicRecipe {
    Crafting(OwnedCraftingRecipe),
    Cooking(OwnedCookingRecipeType),
    Brewing(OwnedBrewingRecipe),
    Stonecutting(OwnedStonecutterRecipe),
    SmithingTransform(OwnedSmithingTransformRecipe),
    SmithingTrim(OwnedSmithingTrimRecipe),
    SpecialCrafting(OwnedSpecialCraftingRecipe),
    Own(OwnRecipe),
}

impl DynamicRecipe {
    #[must_use]
    pub fn recipe_id(&self) -> Option<&str> {
        match self {
            Self::Crafting(
                OwnedCraftingRecipe::Shaped { recipe_id, .. }
                | OwnedCraftingRecipe::Shapeless { recipe_id, .. },
            ) => recipe_id.as_deref(),
            Self::Cooking(
                OwnedCookingRecipeType::Blasting(r)
                | OwnedCookingRecipeType::Smelting(r)
                | OwnedCookingRecipeType::Smoking(r)
                | OwnedCookingRecipeType::CampfireCooking(r),
            ) => Some(&r.recipe_id),
            Self::Brewing(r) => Some(&r.recipe_id),
            Self::Stonecutting(r) => Some(&r.recipe_id),
            Self::SmithingTransform(r) => Some(&r.recipe_id),
            Self::SmithingTrim(r) => Some(&r.recipe_id),
            Self::SpecialCrafting(r) => Some(&r.recipe_id),
            Self::Own(r) => Some(&r.recipe_id),
        }
    }

    /// The recipe's name in the recipe book and in commands. A crafting recipe that was
    /// added without an id goes by its result.
    #[must_use]
    pub fn name(&self) -> &str {
        self.recipe_id().unwrap_or_else(|| match self {
            Self::Crafting(
                OwnedCraftingRecipe::Shaped { result, .. }
                | OwnedCraftingRecipe::Shapeless { result, .. },
            ) => &result.item_id,
            _ => "",
        })
    }
}
