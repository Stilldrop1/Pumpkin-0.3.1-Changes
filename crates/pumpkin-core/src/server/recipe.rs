use std::sync::{Arc, PoisonError, RwLock};

use pumpkin_inventory::crafting::recipe_provider::RecipeProvider;
pub use pumpkin_protocol::codec::recipe::DynamicRecipe;

/// The recipes of packs and plugins.
#[derive(Default)]
pub struct RecipeManager {
    dynamic_recipes: RwLock<Arc<[DynamicRecipe]>>,
}

impl RecipeManager {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    pub fn add_recipe(&self, recipe: DynamicRecipe) {
        self.add_recipes([recipe]);
    }

    pub fn add_recipes(&self, new_recipes: impl IntoIterator<Item = DynamicRecipe>) {
        let mut recipes = self
            .dynamic_recipes
            .write()
            .unwrap_or_else(PoisonError::into_inner);
        *recipes = recipes.iter().cloned().chain(new_recipes).collect();
    }

    pub fn set_recipes(&self, new_recipes: Vec<DynamicRecipe>) {
        *self
            .dynamic_recipes
            .write()
            .unwrap_or_else(PoisonError::into_inner) = new_recipes.into();
    }

    pub fn clear(&self) {
        self.set_recipes(Vec::new());
    }

    pub fn get_dynamic_recipes_internal(&self) -> Arc<[DynamicRecipe]> {
        let recipes = self.dynamic_recipes.read();
        recipes.unwrap_or_else(PoisonError::into_inner).clone()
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
}
