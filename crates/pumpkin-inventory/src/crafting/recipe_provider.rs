use super::own_recipes::{Grid, OwnMatch};
use pumpkin_data::item::Item;
use pumpkin_data::item_stack::ItemStack;
use pumpkin_data::recipes::{CookingRecipeKind, RECIPES_COOKING};
use pumpkin_protocol::codec::recipe::{
    DynamicRecipe, OwnRecipe, OwnedCookingRecipeType, OwnedRecipeResult,
};
use std::borrow::Cow;
use std::collections::{BTreeMap, HashSet};
use std::sync::Arc;

pub trait RecipeProvider: Send + Sync {
    fn get_dynamic_recipes(&self) -> Arc<[DynamicRecipe]>;

    /// Whether a stack passes a test of a mod. The data is the JSON of the ingredient.
    fn passes(&self, _test: &str, _data: &str, _stack: &ItemStack) -> bool {
        false
    }

    /// Lets a mod work out what a recipe makes, and what stays in the grid.
    fn compute(&self, _recipe: &OwnRecipe, _grid: Grid<'_>, found: OwnMatch) -> Option<OwnMatch> {
        Some(found)
    }

    /// Which recipe wins if several fit: the one with the highest number. It is 0 for those that
    /// are not in here.
    fn priorities(&self) -> Arc<BTreeMap<String, i32>> {
        Arc::default()
    }

    /// The ids of vanilla recipes that were removed or replaced.
    fn hidden_recipes(&self) -> Arc<HashSet<String>> {
        Arc::default()
    }
}

/// The first of the matches with the highest priority, and this priority.
pub fn first_of<'a, T>(
    priorities: &BTreeMap<String, i32>,
    mut matches: impl Iterator<Item = (&'a str, T)>,
) -> Option<(i32, T)> {
    if priorities.is_empty() {
        return matches.next().map(|(_, found)| (0, found));
    }
    matches.fold(None, |best: Option<(i32, T)>, (id, found)| {
        let priority = priorities.get(id).copied().unwrap_or(0);
        match best {
            Some(best) if best.0 >= priority => Some(best),
            _ => Some((priority, found)),
        }
    })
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
        self.with_ids(recipes, ids).map(|(_, recipe)| recipe)
    }

    /// Like [`Self::of_list`], with the ids.
    pub fn with_ids<T>(
        &self,
        recipes: &'static [T],
        ids: &'static [&'static str],
    ) -> impl Iterator<Item = (&'static str, &'static T)> {
        let all = ids.iter().copied().zip(recipes);
        all.filter(|(id, _)| self.has(id))
    }
}

/// A recipe for furnaces and campfires, from vanilla, a pack or a plugin.
#[derive(Clone)]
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
    let priorities = provider.map(RecipeProvider::priorities).unwrap_or_default();
    let added = provider.and_then(|provider| {
        let recipes = provider.get_dynamic_recipes();
        let found = recipes.iter().filter_map(|recipe| {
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
            let found = FoundCookingRecipe {
                id: Cow::Owned(recipe.recipe_id.clone()),
                // The timers of furnaces go no further.
                cooking_time: recipe.cooking_time.clamp(1, i32::from(i16::MAX)),
                experience: recipe.experience,
                result: result_stack(&recipe.result)?,
            };
            Some((recipe.recipe_id.as_str(), found))
        });
        first_of(&priorities, found)
    });
    let of_vanilla = || {
        let vanilla = VanillaRecipes::of(provider);
        let all = RECIPES_COOKING
            .iter()
            .filter(|recipe| vanilla.has(recipe.recipe().recipe_id));
        let all = all.filter(|recipe| {
            CookingRecipeKind::from(*recipe) == kind && recipe.recipe().ingredient.match_item(item)
        });
        let found = all.map(|recipe| (recipe.recipe().recipe_id, recipe.recipe()));
        let (priority, recipe) = first_of(&priorities, found)?;
        let name = recipe.result.id;
        let made = Item::from_registry_key(name.strip_prefix("minecraft:").unwrap_or(name))?;
        let mut result = ItemStack::new(recipe.result.count, made);
        for (component, value) in recipe.result.components {
            result.patch.push((*component, Some(value.clone_dyn())));
        }
        let found = FoundCookingRecipe {
            id: Cow::Borrowed(recipe.recipe_id),
            cooking_time: recipe.cookingtime,
            experience: recipe.experience,
            result,
        };
        Some((priority, found))
    };
    match added {
        // Without priorities there is no need to look further.
        Some((_, found)) if priorities.is_empty() => Some(found),
        Some((priority, found)) => match of_vanilla() {
            Some((other, vanilla)) if other > priority => Some(vanilla),
            _ => Some(found),
        },
        None => of_vanilla().map(|(_, found)| found),
    }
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
