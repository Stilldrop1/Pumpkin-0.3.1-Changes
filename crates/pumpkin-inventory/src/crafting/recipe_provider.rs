use pumpkin_data::item::Item;
use pumpkin_data::item_stack::ItemStack;
use pumpkin_data::recipes::{CookingRecipeKind, RECIPES_COOKING};
use pumpkin_protocol::codec::recipe::{DynamicRecipe, OwnedCookingRecipeType, OwnedRecipeResult};
use std::borrow::Cow;
use std::collections::HashSet;
use std::sync::Arc;

pub trait RecipeProvider: Send + Sync {
    fn get_dynamic_recipes(&self) -> Arc<[DynamicRecipe]>;

    /// The ids of vanilla recipes that were removed or replaced.
    fn hidden_recipes(&self) -> Arc<HashSet<String>> {
        Arc::default()
    }
}

/// Which vanilla recipes are in use.
pub struct VanillaRecipes(Option<Arc<HashSet<String>>>);

impl VanillaRecipes {
    #[must_use]
    pub fn of(provider: Option<&dyn RecipeProvider>) -> Self {
        let hidden = provider.map(RecipeProvider::hidden_recipes);
        Self(hidden.filter(|hidden| !hidden.is_empty()))
    }

    #[must_use]
    pub fn has(&self, id: &str) -> bool {
        self.0.as_ref().is_none_or(|hidden| !hidden.contains(id))
    }

    /// Those of a list with their ids in a second one.
    pub fn of_list<T>(
        &self,
        recipes: &'static [T],
        ids: &'static [&'static str],
    ) -> impl Iterator<Item = &'static T> {
        let all = recipes.iter().zip(ids);
        all.filter(|(_, id)| self.has(id)).map(|(recipe, _)| recipe)
    }
}

/// A recipe for furnaces and campfires, from vanilla, a pack or a plugin.
pub struct FoundCookingRecipe {
    pub id: Cow<'static, str>,
    pub cooking_time: i32,
    pub experience: f32,
    pub result: ItemStack,
}

/// Looks for a recipe of packs and plugins first, and then for one of vanilla.
#[must_use]
pub fn find_cooking_recipe(
    item: &Item,
    kind: CookingRecipeKind,
    provider: Option<&dyn RecipeProvider>,
) -> Option<FoundCookingRecipe> {
    let added = provider.and_then(|provider| {
        let recipes = provider.get_dynamic_recipes();
        recipes.iter().find_map(|recipe| {
            let DynamicRecipe::Cooking(recipe) = recipe else {
                return None;
            };
            let (own, recipe) = match recipe {
                OwnedCookingRecipeType::Blasting(own) => (CookingRecipeKind::Blasting, own),
                OwnedCookingRecipeType::Smelting(own) => (CookingRecipeKind::Smelting, own),
                OwnedCookingRecipeType::Smoking(own) => (CookingRecipeKind::Smoking, own),
                OwnedCookingRecipeType::CampfireCooking(own) => {
                    (CookingRecipeKind::CampfireCooking, own)
                }
            };
            if own != kind || !recipe.ingredient.match_item(item) {
                return None;
            }
            Some(FoundCookingRecipe {
                id: Cow::Owned(recipe.recipe_id.clone()),
                // The timers of furnaces go no further.
                cooking_time: recipe.cooking_time.clamp(1, i32::from(i16::MAX)),
                experience: recipe.experience,
                result: result_stack(&recipe.result)?,
            })
        })
    });
    added.or_else(|| {
        let vanilla = VanillaRecipes::of(provider);
        let mut all = RECIPES_COOKING
            .iter()
            .filter(|recipe| vanilla.has(recipe.recipe().recipe_id));
        let recipe = all.find(|recipe| {
            CookingRecipeKind::from(*recipe) == kind && recipe.recipe().ingredient.match_item(item)
        })?;
        let recipe = recipe.recipe();
        let name = recipe.result.id;
        let made = Item::from_registry_key(name.strip_prefix("minecraft:").unwrap_or(name))?;
        let mut result = ItemStack::new(recipe.result.count, made);
        for (component, value) in recipe.result.components {
            result.patch.push((*component, Some(value.clone_dyn())));
        }
        Some(FoundCookingRecipe {
            id: Cow::Borrowed(recipe.recipe_id),
            cooking_time: recipe.cookingtime,
            experience: recipe.experience,
            result,
        })
    })
}

/// Nothing comes back if there is no such item.
#[must_use]
pub fn result_stack(result: &OwnedRecipeResult) -> Option<ItemStack> {
    let name = &result.item_id;
    let item = Item::from_registry_key(name.strip_prefix("minecraft:").unwrap_or(name))?;
    Some(ItemStack::new(result.count, item))
}

#[derive(Clone, Copy)]
pub enum GenericRecipe<'a> {
    Vanilla(&'a pumpkin_data::recipes::CraftingRecipeTypes),
    Dynamic(&'a pumpkin_protocol::codec::recipe::OwnedCraftingRecipe),
}

#[derive(Clone, Copy)]
pub enum IngredientRef<'a> {
    Vanilla(&'a pumpkin_data::recipes::RecipeIngredientTypes),
    Dynamic(&'a pumpkin_protocol::codec::recipe::OwnedRecipeIngredient),
}

impl IngredientRef<'_> {
    #[must_use]
    pub fn match_item(&self, item: &pumpkin_data::item::Item) -> bool {
        match self {
            Self::Vanilla(v) => v.match_item(item),
            Self::Dynamic(d) => d.match_item(item),
        }
    }
}
