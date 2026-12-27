use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, LazyLock, Mutex, PoisonError, RwLock};

use crate::mods::questions::{self, CRAFTING, TESTING_INGREDIENT};
use crate::mods::{Answer, Mods, hooks::Call};
use pumpkin_data::item_stack::ItemStack;
use pumpkin_data::potion_brewing::BREWING_RECIPE_IDS;
use pumpkin_data::recipes::{
    RECIPES_COOKING, RECIPES_CRAFTING_IDS, RECIPES_SMITHING_TRANSFORM_IDS,
    RECIPES_SMITHING_TRIM_IDS, RECIPES_STONECUTTING_IDS,
};
use pumpkin_inventory::crafting::own_recipes::{Grid, OwnMatch};
use pumpkin_inventory::crafting::recipe_provider::RecipeProvider;
pub use pumpkin_protocol::codec::recipe::DynamicRecipe;
use pumpkin_protocol::codec::recipe::OwnRecipe;

pub mod lookup;

/// Where the recipes that are not vanilla come from.
#[derive(Default)]
struct Sources {
    packs: Vec<DynamicRecipe>,
    /// From plugins, which add their recipes once and so expect them to outlast `/reload`.
    added: Vec<DynamicRecipe>,
    removed: HashSet<String>,
    priorities: Arc<BTreeMap<String, i32>>,
}

#[derive(Default)]
struct InUse {
    recipes: Arc<[DynamicRecipe]>,
    /// The vanilla recipes that are not in use.
    hidden: Arc<HashSet<String>>,
    priorities: Arc<BTreeMap<String, i32>>,
}

/// The recipes of packs and plugins, and which vanilla ones they replace or remove.
#[derive(Default)]
pub struct RecipeManager {
    sources: Mutex<Sources>,
    in_use: RwLock<InUse>,
    /// Whether players still have to hear of a change.
    changed: AtomicBool,
    mods: Option<Arc<dyn Mods>>,
}

fn vanilla_ids() -> impl Iterator<Item = &'static str> {
    RECIPES_CRAFTING_IDS
        .iter()
        .chain(RECIPES_STONECUTTING_IDS)
        .chain(RECIPES_SMITHING_TRANSFORM_IDS)
        .chain(RECIPES_SMITHING_TRIM_IDS)
        .chain(BREWING_RECIPE_IDS)
        .copied()
        .chain(RECIPES_COOKING.iter().map(|own| own.recipe().recipe_id))
}

fn is_vanilla(id: &str) -> bool {
    static IDS: LazyLock<HashSet<&str>> = LazyLock::new(|| vanilla_ids().collect());
    IDS.contains(id)
}

impl RecipeManager {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// The mods are asked about their ingredients and results.
    #[must_use]
    pub fn with_mods(mods: Option<Arc<dyn Mods>>) -> Self {
        Self {
            mods,
            ..Self::default()
        }
    }

    /// Adds a recipe that stays after `/reload`. It replaces one with the same id.
    pub fn add_recipe(&self, recipe: DynamicRecipe) {
        self.add_recipes([recipe]);
    }

    pub fn add_recipes(&self, new_recipes: impl IntoIterator<Item = DynamicRecipe>) {
        self.change(|sources| {
            for recipe in new_recipes {
                if let Some(id) = recipe.recipe_id() {
                    sources.added.retain(|own| own.recipe_id() != Some(id));
                    sources.removed.remove(id);
                }
                sources.added.push(recipe);
            }
        });
    }

    /// Replaces the recipes of packs.
    pub fn set_recipes(&self, new_recipes: Vec<DynamicRecipe>) {
        self.change(|sources| sources.packs = new_recipes);
    }

    /// Replaces which recipes of packs win, see [`RecipeProvider::priorities`].
    pub fn set_priorities(&self, priorities: BTreeMap<String, i32>) {
        self.change(|sources| sources.priorities = Arc::new(priorities));
    }

    /// Only vanilla recipes are left after this.
    pub fn clear(&self) {
        self.change(|sources| *sources = Sources::default());
    }

    /// Removes a recipe, also a vanilla one, until one with this id is added. Returns whether it
    /// was in use.
    pub fn remove_recipe(&self, id: &str) -> bool {
        if !self.has_recipe(id) {
            return false;
        }
        self.change(|sources| {
            sources.added.retain(|own| own.recipe_id() != Some(id));
            sources.removed.insert(id.to_owned());
        });
        true
    }

    #[must_use]
    pub fn has_recipe(&self, id: &str) -> bool {
        let in_use = self.in_use.read().unwrap_or_else(PoisonError::into_inner);
        let added = in_use.recipes.iter();
        added
            .filter_map(DynamicRecipe::recipe_id)
            .any(|own| own == id)
            || (is_vanilla(id) && !in_use.hidden.contains(id))
    }

    /// The ids of all recipes that are in use, first those of vanilla.
    #[must_use]
    pub fn recipe_ids(&self) -> Vec<String> {
        let in_use = self.in_use.read().unwrap_or_else(PoisonError::into_inner);
        let mut ids: Vec<_> = vanilla_ids()
            .filter(|id| !in_use.hidden.contains(*id))
            .map(str::to_owned)
            .collect();
        let added = in_use.recipes.iter();
        ids.extend(added.filter_map(|own| own.recipe_id().map(str::to_owned)));
        ids
    }

    fn change(&self, change: impl FnOnce(&mut Sources)) {
        let mut sources = self.sources.lock().unwrap_or_else(PoisonError::into_inner);
        change(&mut sources);

        // The last one with an id counts, like for other files of packs.
        let all = sources.packs.iter().chain(&sources.added);
        let all: Vec<_> = all.enumerate().collect();
        let last: HashMap<_, _> = all
            .iter()
            .filter_map(|(index, own)| Some((own.recipe_id()?, *index)))
            .collect();
        let mut recipes: Vec<_> = all
            .iter()
            .filter(|(index, own)| {
                own.recipe_id()
                    .is_none_or(|id| last[id] == *index && !sources.removed.contains(id))
            })
            .map(|(_, own)| (*own).clone())
            .collect();
        if !sources.priorities.is_empty() {
            recipes.sort_by_key(|own| {
                let priority = own.recipe_id().and_then(|id| sources.priorities.get(id));
                std::cmp::Reverse(priority.copied().unwrap_or(0))
            });
        }
        // The special recipes of packs are only known by name, so the vanilla ones do their work.
        let replaced = recipes
            .iter()
            .filter(|own| !matches!(own, DynamicRecipe::SpecialCrafting(_)))
            .filter_map(DynamicRecipe::recipe_id);
        let hidden = replaced
            .chain(sources.removed.iter().map(String::as_str))
            .filter(|id| is_vanilla(id))
            .map(str::to_owned)
            .collect();
        *self.in_use.write().unwrap_or_else(PoisonError::into_inner) = InUse {
            recipes: recipes.into(),
            hidden: Arc::new(hidden),
            priorities: sources.priorities.clone(),
        };
        self.changed.store(true, Ordering::Release);
    }

    /// Whether recipes changed since the last time this was asked.
    pub fn take_changed(&self) -> bool {
        self.changed.swap(false, Ordering::AcqRel)
    }

    pub fn get_dynamic_recipes_internal(&self) -> Arc<[DynamicRecipe]> {
        let in_use = self.in_use.read().unwrap_or_else(PoisonError::into_inner);
        in_use.recipes.clone()
    }

    /// The experience for each time that this recipe is used in a furnace.
    #[must_use]
    pub fn experience(&self, id: &str) -> Option<f32> {
        let recipes = self.get_dynamic_recipes_internal();
        let mut own = recipes.iter().filter_map(|recipe| match recipe {
            DynamicRecipe::Cooking(recipe) => Some(recipe.recipe()),
            _ => None,
        });
        own.find(|recipe| recipe.recipe_id == id).map_or_else(
            || pumpkin_data::recipes::get_recipe_experience(id),
            |recipe| Some(recipe.experience),
        )
    }
}

impl RecipeProvider for RecipeManager {
    fn get_dynamic_recipes(&self) -> Arc<[DynamicRecipe]> {
        self.get_dynamic_recipes_internal()
    }

    fn passes(&self, test: &str, data: &str, stack: &ItemStack) -> bool {
        let fixed = |call: Call| {
            let call = call.with(&test.to_owned()).with(&data.to_owned());
            call.with(stack)
        };
        let (answer, passes) =
            questions::ask_mods(self.mods.as_deref(), TESTING_INGREDIENT, fixed, false);
        match answer {
            Answer::Usual => passes,
            answer => answer == Answer::Yes,
        }
    }

    fn compute(&self, recipe: &OwnRecipe, grid: Grid<'_>, found: OwnMatch) -> Option<OwnMatch> {
        let fixed = |call: Call| {
            let call = call.with(&recipe.recipe_id).with(&recipe.json);
            call.with(&(grid.width() as u32))
                .with(&grid.items().to_vec())
        };
        let usual = (found.result, found.leftovers);
        let mods = self.mods.as_deref();
        let (answer, (result, leftovers)) = questions::ask_mods(mods, CRAFTING, fixed, usual);
        (answer != Answer::No).then_some(OwnMatch {
            id: found.id,
            result,
            leftovers,
        })
    }

    fn priorities(&self) -> Arc<BTreeMap<String, i32>> {
        let in_use = self.in_use.read().unwrap_or_else(PoisonError::into_inner);
        in_use.priorities.clone()
    }

    fn hidden_recipes(&self) -> Arc<HashSet<String>> {
        let in_use = self.in_use.read().unwrap_or_else(PoisonError::into_inner);
        in_use.hidden.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pumpkin_data::item::Item;
    use pumpkin_data::recipes::CookingRecipeKind::Smelting;
    use pumpkin_inventory::crafting::recipe_provider::find_cooking_recipe;
    use pumpkin_inventory::stonecutter_screen_handler::get_stonecutter_recipes;
    use pumpkin_protocol::codec::recipe::{
        OwnedCookingRecipe, OwnedCookingRecipeType, OwnedRecipeIngredient, OwnedRecipeResult,
    };

    fn smelting(id: &str, from: &str, to: &str) -> DynamicRecipe {
        DynamicRecipe::Cooking(OwnedCookingRecipeType::Smelting(OwnedCookingRecipe {
            recipe_id: id.into(),
            category: pumpkin_data::recipes::RecipeCategoryTypes::Misc,
            group: None,
            ingredient: OwnedRecipeIngredient::Simple(from.into()),
            cooking_time: 10,
            experience: 0.0,
            result: OwnedRecipeResult {
                item_id: to.into(),
                count: 1,
            },
        }))
    }

    #[test]
    fn the_recipe_with_the_highest_priority_wins() {
        let recipes = RecipeManager::new();
        let made = || {
            let found = find_cooking_recipe(&Item::SAND, Smelting, Some(&recipes));
            found.map(|found| found.result.item)
        };
        let of = |name: &str, item| smelting(&format!("kit:{name}"), "minecraft:sand", item);
        recipes.set_recipes(vec![of("a", "minecraft:stick"), of("b", "minecraft:dirt")]);
        assert_eq!(made(), Some(&Item::STICK));
        let set = |name: &str, priority| {
            recipes.set_priorities(BTreeMap::from([(name.to_owned(), priority)]));
        };
        set("kit:b", 1);
        assert_eq!(made(), Some(&Item::DIRT));
        set("minecraft:glass", 1);
        assert_eq!(made(), Some(&Item::GLASS));
        set("kit:a", -1);
        assert_eq!(made(), Some(&Item::DIRT));
    }

    #[test]
    fn recipes_can_be_replaced_and_removed() {
        let recipes = RecipeManager::new();
        let made = |item| {
            let found = find_cooking_recipe(item, Smelting, Some(&recipes));
            found.map(|found| found.result.item)
        };
        let glass = "minecraft:glass";
        assert!(!recipes.take_changed());
        assert_eq!(made(&Item::SAND), Some(&Item::GLASS));

        let from_pack = smelting(glass, "minecraft:dirt", "minecraft:glass");
        recipes.set_recipes(vec![from_pack.clone()]);
        assert!(recipes.take_changed() && !recipes.take_changed());
        assert_eq!(
            (made(&Item::SAND), made(&Item::DIRT)),
            (None, Some(&Item::GLASS))
        );

        recipes.add_recipe(smelting(glass, "minecraft:sand", "minecraft:stick"));
        recipes.set_recipes(vec![from_pack]);
        assert_eq!(
            (made(&Item::SAND), made(&Item::DIRT)),
            (Some(&Item::STICK), None)
        );
        assert_eq!(
            recipes
                .recipe_ids()
                .iter()
                .filter(|id| *id == glass)
                .count(),
            1
        );

        assert!(recipes.remove_recipe(glass) && !recipes.remove_recipe(glass));
        assert_eq!((made(&Item::SAND), made(&Item::DIRT)), (None, None));
        recipes.clear();
        assert_eq!(made(&Item::SAND), Some(&Item::GLASS));

        let stone = ItemStack::new(1, &Item::STONE);
        let choices = || get_stonecutter_recipes(&stone, Some(&recipes)).len();
        let all = choices();
        assert!(recipes.remove_recipe("minecraft:stone_slab_from_stone_stonecutting"));
        assert_eq!(choices(), all - 1);
    }
}
