//! Reads all recipes that are in use in one form.
use super::RecipeManager;
use crate::data::datapack::recipe_loader;
use pumpkin_data::item::Item;
use pumpkin_data::item_stack::ItemStack;
use pumpkin_data::mod_potions;
use pumpkin_data::potion_brewing::{BREWING_RECIPE_IDS, BREWING_RECIPES, BrewingRecipe};
use pumpkin_data::recipes::{
    CookingRecipeType, CraftingRecipeTypes, RECIPES_COOKING, RECIPES_CRAFTING,
    RECIPES_CRAFTING_IDS, RECIPES_SMITHING_TRANSFORM, RECIPES_SMITHING_TRANSFORM_IDS,
    RECIPES_SMITHING_TRIM, RECIPES_SMITHING_TRIM_IDS, RECIPES_STONECUTTING,
    RECIPES_STONECUTTING_IDS, RecipeIngredientTypes, RecipeResultStruct, SpecialCraftingRecipe,
};
use pumpkin_inventory::crafting::recipe_provider::{RecipeProvider, VanillaRecipes, result_stack};
use pumpkin_protocol::codec::recipe::{
    DynamicRecipe, OwnRecipeShape, OwnedBrewingRecipe, OwnedCookingRecipeType, OwnedCraftingRecipe,
    OwnedRecipeIngredient,
};

/// What there is to know about a recipe of any kind.
#[derive(Clone)]
pub struct RecipeInfo {
    pub id: String,
    /// The type as in a file of a pack, such as `minecraft:smelting`.
    pub kind: String,
    pub group: Option<String>,
    /// Shaped recipes list them row by row, without the empty places. Smithing recipes list the
    /// template, the base and the addition. It is empty where code decides what fits.
    pub ingredients: Vec<OwnedRecipeIngredient>,
    /// Missing where it depends on what is used.
    pub result: Option<ItemStack>,
}

fn owned(ingredient: &RecipeIngredientTypes) -> OwnedRecipeIngredient {
    match ingredient {
        RecipeIngredientTypes::Simple(id) => OwnedRecipeIngredient::Simple((*id).to_owned()),
        RecipeIngredientTypes::Tagged(tag) => {
            OwnedRecipeIngredient::Tagged(tag.trim_start_matches('#').to_owned())
        }
        RecipeIngredientTypes::OneOf(ids) => {
            OwnedRecipeIngredient::OneOf(ids.iter().map(|id| (*id).to_owned()).collect())
        }
    }
}

fn made(result: &RecipeResultStruct) -> Option<ItemStack> {
    let name = result.id.strip_prefix("minecraft:").unwrap_or(result.id);
    let mut stack = ItemStack::new(result.count, Item::from_registry_key(name)?);
    for (component, value) in result.components {
        stack.patch.push((*component, Some(value.clone_dyn())));
    }
    Some(stack)
}

const fn special_kind(recipe: &SpecialCraftingRecipe) -> &'static str {
    match recipe {
        SpecialCraftingRecipe::Dye { .. } => "crafting_dye",
        SpecialCraftingRecipe::Imbue { .. } => "crafting_imbue",
        SpecialCraftingRecipe::ShieldDecoration { .. } => "crafting_special_shielddecoration",
        SpecialCraftingRecipe::BannerDuplicate { .. } => "crafting_special_bannerduplicate",
        SpecialCraftingRecipe::BookCloning { .. } => "crafting_special_bookcloning",
        SpecialCraftingRecipe::FireworkStar { .. } => "crafting_special_firework_star",
        SpecialCraftingRecipe::FireworkStarFade { .. } => "crafting_special_firework_star_fade",
        SpecialCraftingRecipe::FireworkRocket { .. } => "crafting_special_firework_rocket",
        SpecialCraftingRecipe::MapExtending { .. } => "crafting_special_mapextending",
        SpecialCraftingRecipe::RepairItem => "crafting_special_repairitem",
    }
}

impl RecipeInfo {
    fn new(id: &str, kind: &str) -> Self {
        Self {
            id: id.to_owned(),
            kind: format!("minecraft:{kind}"),
            group: None,
            ingredients: Vec::new(),
            result: None,
        }
    }

    fn with(mut self, parts: &[&RecipeIngredientTypes], result: Option<ItemStack>) -> Self {
        self.ingredients = parts.iter().map(|part| owned(part)).collect();
        self.result = result;
        self
    }

    fn of_group(mut self, group: Option<&str>) -> Self {
        self.group = group.map(str::to_owned);
        self
    }

    fn crafting(id: &str, recipe: &CraftingRecipeTypes) -> Self {
        match recipe {
            CraftingRecipeTypes::CraftingShaped {
                group,
                key,
                pattern,
                result,
                ..
            } => {
                let part = |place| key.iter().find(|(own, _)| *own == place);
                let places = pattern.iter().flat_map(|row| row.chars());
                let parts: Vec<_> = places.filter_map(part).map(|(_, part)| part).collect();
                let info = Self::new(id, "crafting_shaped").of_group(*group);
                info.with(&parts, made(result))
            }
            CraftingRecipeTypes::CraftingShapeless {
                group,
                ingredients,
                result,
                ..
            } => {
                let parts: Vec<_> = ingredients.iter().collect();
                let info = Self::new(id, "crafting_shapeless").of_group(*group);
                info.with(&parts, made(result))
            }
            CraftingRecipeTypes::CraftingTransmute {
                group,
                input,
                material,
                result,
                ..
            } => {
                let info = Self::new(id, "crafting_transmute").of_group(*group);
                info.with(&[input, material], made(result))
            }
            CraftingRecipeTypes::CraftingDecoratedPot { .. } => {
                Self::new(id, "crafting_decorated_pot")
            }
            CraftingRecipeTypes::CraftingSpecial(special) => Self::new(id, special_kind(special)),
        }
    }

    fn cooking(recipe: &CookingRecipeType) -> Self {
        let kind = match recipe {
            CookingRecipeType::Blasting(_) => "blasting",
            CookingRecipeType::Smelting(_) => "smelting",
            CookingRecipeType::Smoking(_) => "smoking",
            CookingRecipeType::CampfireCooking(_) => "campfire_cooking",
        };
        let recipe = recipe.recipe();
        let info = Self::new(recipe.recipe_id, kind).of_group(recipe.group);
        info.with(&[&recipe.ingredient], made(&recipe.result))
    }

    fn brewing(id: &str, recipe: &BrewingRecipe) -> Self {
        let name = |potion: i32| mod_potions::name_of(potion);
        Self::of_brewing(&OwnedBrewingRecipe {
            recipe_id: id.to_owned(),
            input_item: recipe.from_item().key(),
            input_potion: name(i32::from(recipe.from_potion().id)),
            reagent: recipe.ingredient().key(),
            output_item: recipe.to_item().key(),
            output_potion: name(i32::from(recipe.to_potion().id)),
        })
    }

    fn of_brewing(recipe: &OwnedBrewingRecipe) -> Self {
        let name = &recipe.output_item;
        let item = Item::from_registry_key(name.strip_prefix("minecraft:").unwrap_or(name));
        let result = item.map(|item| {
            let mut stack = ItemStack::new(1, item);
            let potion = recipe.output_potion.as_deref();
            if let Some(potion) = potion.and_then(mod_potions::usable_id_of) {
                stack.set_data_component(pumpkin_data::data_component_impl::PotionContentsImpl {
                    potion_id: Some(potion),
                    custom_color: None,
                    custom_effects: Vec::new(),
                    custom_name: None,
                });
            }
            stack
        });
        let part = |id: &String| OwnedRecipeIngredient::Simple(id.clone());
        Self {
            ingredients: vec![part(&recipe.input_item), part(&recipe.reagent)],
            result,
            ..Self::new(&recipe.recipe_id, "brewing")
        }
    }

    fn of_pack(recipe: &DynamicRecipe) -> Option<Self> {
        let id = recipe.recipe_id()?;
        let (kind, group, ingredients, result) = match recipe {
            DynamicRecipe::Crafting(OwnedCraftingRecipe::Shaped {
                group,
                key,
                pattern,
                result,
                ..
            }) => {
                let part = |place| key.iter().find(|(own, _)| *own == place);
                let places = pattern.iter().flat_map(|row| row.chars());
                let parts = places.filter_map(part).map(|(_, part)| part.clone());
                (
                    "crafting_shaped",
                    group.as_deref(),
                    parts.collect(),
                    Some(result),
                )
            }
            DynamicRecipe::Crafting(OwnedCraftingRecipe::Shapeless {
                group,
                ingredients,
                result,
                ..
            }) => (
                "crafting_shapeless",
                group.as_deref(),
                ingredients.clone(),
                Some(result),
            ),
            DynamicRecipe::Cooking(cooking) => {
                let kind = match cooking {
                    OwnedCookingRecipeType::Blasting(_) => "blasting",
                    OwnedCookingRecipeType::Smelting(_) => "smelting",
                    OwnedCookingRecipeType::Smoking(_) => "smoking",
                    OwnedCookingRecipeType::CampfireCooking(_) => "campfire_cooking",
                };
                let own = cooking.recipe();
                let parts = vec![own.ingredient.clone()];
                (kind, own.group.as_deref(), parts, Some(&own.result))
            }
            DynamicRecipe::Brewing(recipe) => return Some(Self::of_brewing(recipe)),
            DynamicRecipe::Stonecutting(own) => {
                let parts = vec![own.ingredient.clone()];
                (
                    "stonecutting",
                    own.group.as_deref(),
                    parts,
                    Some(&own.result),
                )
            }
            DynamicRecipe::SmithingTransform(own) => {
                let parts = [&own.template, &own.base, &own.addition].map(Clone::clone);
                (
                    "smithing_transform",
                    None,
                    parts.to_vec(),
                    Some(&own.result),
                )
            }
            DynamicRecipe::SmithingTrim(own) => {
                let parts = [&own.template, &own.base, &own.addition].map(Clone::clone);
                ("smithing_trim", None, parts.to_vec(), None)
            }
            DynamicRecipe::Own(own) => {
                let ingredients = match &own.shape {
                    OwnRecipeShape::Shaped { places, .. } => {
                        let parts = places.iter().flatten();
                        parts.filter_map(|part| part.items.clone()).collect()
                    }
                    OwnRecipeShape::Shapeless(parts) => {
                        let parts = parts.iter();
                        parts.filter_map(|part| part.items.clone()).collect()
                    }
                    OwnRecipeShape::Free => Vec::new(),
                };
                return Some(Self {
                    kind: own.kind.clone(),
                    ingredients,
                    result: own.result.as_ref().and_then(result_stack),
                    ..Self::new(id, "")
                });
            }
            DynamicRecipe::SpecialCrafting(_) => return None,
        };
        Some(Self {
            ingredients,
            result: result.and_then(result_stack),
            ..Self::new(id, kind).of_group(group)
        })
    }
}

/// Puts an id without a namespace into the one of vanilla.
#[must_use]
pub fn full_id(id: &str) -> String {
    if id.contains(':') {
        id.to_owned()
    } else {
        format!("minecraft:{id}")
    }
}

impl RecipeManager {
    /// All recipes that are in use and pass a test, first those of vanilla.
    #[must_use]
    pub fn find_recipes(&self, wanted: impl Fn(&RecipeInfo) -> bool) -> Vec<RecipeInfo> {
        let vanilla = VanillaRecipes::of(Some(self));
        let with_ids = |ids: &'static [&'static str]| {
            let vanilla = &vanilla;
            let ids = ids.iter().enumerate();
            ids.filter(move |(_, id)| vanilla.has(id))
        };
        let crafting = with_ids(RECIPES_CRAFTING_IDS)
            .map(|(place, id)| RecipeInfo::crafting(id, &RECIPES_CRAFTING[place]));
        let cooking = RECIPES_COOKING.iter().map(RecipeInfo::cooking);
        let cooking = cooking.filter(|info| vanilla.has(&info.id));
        let stonecutting = with_ids(RECIPES_STONECUTTING_IDS).map(|(place, id)| {
            let recipe = &RECIPES_STONECUTTING[place];
            let info = RecipeInfo::new(id, "stonecutting").of_group(recipe.group);
            info.with(&[&recipe.ingredient], made(&recipe.result))
        });
        let transforms = with_ids(RECIPES_SMITHING_TRANSFORM_IDS).map(|(place, id)| {
            let recipe = &RECIPES_SMITHING_TRANSFORM[place];
            let parts = [&recipe.template, &recipe.base, &recipe.addition];
            RecipeInfo::new(id, "smithing_transform").with(&parts, made(&recipe.result))
        });
        let trims = with_ids(RECIPES_SMITHING_TRIM_IDS).map(|(place, id)| {
            let recipe = &RECIPES_SMITHING_TRIM[place];
            let parts = [&recipe.template, &recipe.base, &recipe.addition];
            RecipeInfo::new(id, "smithing_trim").with(&parts, None)
        });
        let all_brewing = BREWING_RECIPES;
        let brewing = with_ids(BREWING_RECIPE_IDS)
            .map(|(place, id)| RecipeInfo::brewing(id, &all_brewing[place]));
        let added = self.get_dynamic_recipes();
        let added = added.iter().filter_map(RecipeInfo::of_pack);
        let all = crafting.chain(cooking).chain(stonecutting);
        let all = all
            .chain(transforms)
            .chain(trims)
            .chain(brewing)
            .chain(added);
        all.filter(|info| wanted(info)).collect()
    }

    #[must_use]
    pub fn recipe_info(&self, id: &str) -> Option<RecipeInfo> {
        self.find_recipes(|info| info.id == id).pop()
    }

    /// The recipes that can use an item.
    #[must_use]
    pub fn recipes_with(&self, item: &Item) -> Vec<RecipeInfo> {
        self.find_recipes(|info| info.ingredients.iter().any(|part| part.match_item(item)))
    }

    /// The recipes that make an item.
    #[must_use]
    pub fn recipes_for(&self, item: &Item) -> Vec<RecipeInfo> {
        let makes = |info: &RecipeInfo| info.result.as_ref().is_some_and(|own| own.item == item);
        self.find_recipes(makes)
    }

    /// Adds a recipe from the text of a file as packs have it.
    pub fn add_from_json(&self, id: &str, json: &str) -> Result<(), String> {
        self.change_from_json(&[(id.to_owned(), Some(json.to_owned()))])
    }

    /// Adds the recipes that have a text, as files of packs have it, and removes the others.
    /// Nothing changes if one of them is wrong.
    pub fn change_from_json(&self, changes: &[(String, Option<String>)]) -> Result<(), String> {
        let mut recipes = Vec::new();
        for (id, json) in changes {
            let id = full_id(id);
            let (namespace, name) = id.split_once(':').ok_or("an id has no namespace")?;
            let Some(json) = json else { continue };
            let recipe = recipe_loader::parse_recipe(namespace, name, json)
                .filter(|recipe| !matches!(recipe, DynamicRecipe::SpecialCrafting(_)))
                .ok_or_else(|| format!("{id} is not a recipe that the server knows"))?;
            recipes.push(recipe);
        }
        for (id, _) in changes.iter().filter(|(_, json)| json.is_none()) {
            self.remove_recipe(&full_id(id));
        }
        self.add_recipes(recipes);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pumpkin_inventory::Inventory;
    use pumpkin_inventory::crafting::crafting_inventory::CraftingInventory;
    use pumpkin_inventory::crafting::crafting_screen_handler::match_crafting_recipe;
    use pumpkin_inventory::crafting::own_recipes::{Grid, find_own_recipe};

    #[test]
    fn every_recipe_can_be_looked_up() {
        let recipes = RecipeManager::new();
        let all = recipes.find_recipes(|_| true);
        let mut ids: Vec<_> = all.iter().map(|info| info.id.clone()).collect();
        let mut expected = recipes.recipe_ids();
        ids.sort_unstable();
        expected.sort_unstable();
        assert_eq!(ids, expected);

        let bread = recipes.recipe_info("minecraft:bread").unwrap();
        assert_eq!(
            (bread.ingredients.len(), bread.result.unwrap().item),
            (3, &Item::BREAD)
        );
        let sand = recipes.recipes_with(&Item::SAND);
        assert!(sand.iter().any(|info| info.kind == "minecraft:smelting"));
        assert!(sand.iter().any(|info| info.id == "minecraft:tnt"));
    }

    #[test]
    fn the_brewing_menu_takes_the_items_of_added_recipes() {
        use pumpkin_inventory::brewing::brewing_screen_handler::{fits_bottle_slot, is_ingredient};

        let recipes = RecipeManager::new();
        let json = r#"{"type": "brewing", "input": {"item": "bucket"},
            "reagent": {"item": "dirt"}, "output": {"id": "water_bucket"}}"#;
        assert!(!is_ingredient(&Item::DIRT, Some(&recipes)));
        recipes.add_from_json("kit:mud", json).unwrap();
        assert!(is_ingredient(&Item::DIRT, Some(&recipes)));
        assert!(is_ingredient(&Item::NETHER_WART, Some(&recipes)));
        assert!(!is_ingredient(&Item::BUCKET, Some(&recipes)));
        assert!(fits_bottle_slot(&Item::BUCKET, Some(&recipes)));
        assert!(!fits_bottle_slot(&Item::DIRT, Some(&recipes)));
    }

    #[test]
    fn a_recipe_of_nine_by_nine_is_found() {
        let recipes = RecipeManager::new();
        let row = "ab       ";
        let pattern = [row; 8].join(r#"", ""#);
        let press = format!(
            r#"{{"type": "kit:press", "pattern": ["{pattern}", "        a"], "result": "torch",
                "key": {{"a": "stick", "b": "dirt"}}, "pressure": 7}}"#
        );
        recipes.add_from_json("kit:big", &press).unwrap();
        let mut grid = vec![ItemStack::EMPTY.clone(); 81];
        for y in 0..8 {
            grid[y * 9] = ItemStack::new(1, &Item::STICK);
            grid[y * 9 + 1] = ItemStack::new(1, &Item::DIRT);
        }
        let find = |kind: &str, grid: &[ItemStack]| {
            let grid = Grid::new(grid, 9).unwrap();
            find_own_recipe(kind, grid, &recipes).map(|found| found.result.item)
        };
        assert_eq!(find("kit:press", &grid), None);
        grid[80] = ItemStack::new(1, &Item::STICK);
        assert_eq!(find("kit:press", &grid), Some(&Item::TORCH));
        assert_eq!(find("kit:oven", &grid), None);
        grid[40] = ItemStack::new(1, &Item::STICK);
        assert_eq!(find("kit:press", &grid), None);
        assert_eq!(recipes.recipe_info("kit:big").unwrap().kind, "kit:press");
    }

    #[test]
    fn ingredients_share_the_items_that_fit() {
        let recipes = RecipeManager::new();
        let json = r#"{"type": "pumpkin:crafting", "ingredients": [["stick", "dirt"], "stick"],
            "result": "torch"}"#;
        recipes.add_from_json("kit:both", json).unwrap();
        let table = CraftingInventory::new(3, 3);
        let craft = |items: [&'static Item; 2]| {
            for (place, item) in items.into_iter().enumerate() {
                table.set_stack(place, ItemStack::new(1, item));
            }
            let found = match_crafting_recipe(&table, Some(&recipes));
            found.map(|found| found.to_item_stack().item)
        };
        assert_eq!(craft([&Item::STICK, &Item::DIRT]), Some(&Item::TORCH));
        assert_eq!(craft([&Item::DIRT, &Item::STICK]), Some(&Item::TORCH));
        assert_eq!(craft([&Item::DIRT, &Item::DIRT]), None);
    }

    #[test]
    fn a_recipe_of_each_kind_can_be_added_and_removed() {
        let recipes = RecipeManager::new();
        for (kind, rest) in [
            (
                "crafting_shapeless",
                r#""ingredients": ["stick"], "result": "torch""#,
            ),
            ("smelting", r#""ingredient": "stick", "result": "torch""#),
            (
                "stonecutting",
                r#""ingredient": "stick", "result": "torch""#,
            ),
            (
                "smithing_transform",
                r#""template": "stick", "base": "stick", "addition": "stick", "result": "torch""#,
            ),
            (
                "brewing",
                r#""input": {"item": "stick"}, "reagent": {"item": "dirt"}, "output": {"id": "torch"}"#,
            ),
        ] {
            let json = format!(r#"{{"type": "minecraft:{kind}", {rest}}}"#);
            assert_eq!(recipes.add_from_json("kit:torch", &json), Ok(()), "{kind}");
            let torch = recipes.recipe_info("kit:torch").unwrap();
            assert_eq!(torch.kind, format!("minecraft:{kind}"));
            assert_eq!(torch.result.unwrap().item, &Item::TORCH);
            assert!(torch.ingredients[0].match_item(&Item::STICK));
            assert!(
                recipes
                    .recipes_for(&Item::TORCH)
                    .iter()
                    .any(|own| own.id == "kit:torch")
            );
            assert!(recipes.remove_recipe("kit:torch"));
            assert!(recipes.recipe_info("kit:torch").is_none());
        }
        assert!(recipes.add_from_json("kit:torch", "{}").is_err());
    }
}
