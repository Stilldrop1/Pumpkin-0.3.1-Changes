//! Recipes of types that mods made up, for their own machines and for crafting tables.
use super::recipe_provider::{RecipeProvider, result_stack};
use pumpkin_data::item_stack::ItemStack;
use pumpkin_protocol::codec::recipe::{DynamicRecipe, OwnIngredient, OwnRecipe, OwnRecipeShape};

/// The type of the recipes that work in crafting tables and crafters.
pub const CRAFTING: &str = "pumpkin:crafting";

/// Items in rows of the same length, at most nine rows of nine.
#[derive(Clone, Copy)]
pub struct Grid<'a> {
    items: &'a [ItemStack],
    width: usize,
}

impl<'a> Grid<'a> {
    /// Nothing comes back if the items do not fill the rows, or if there are too many.
    #[must_use]
    pub fn new(items: &'a [ItemStack], width: usize) -> Option<Self> {
        let fits = (1..=9).contains(&width) && items.len().is_multiple_of(width);
        (fits && !items.is_empty() && items.len() <= width * 9).then_some(Self { items, width })
    }

    #[must_use]
    pub const fn items(&self) -> &'a [ItemStack] {
        self.items
    }

    #[must_use]
    pub const fn width(&self) -> usize {
        self.width
    }

    const fn at(&self, x: usize, y: usize) -> &'a ItemStack {
        &self.items[y * self.width + x]
    }

    /// The first column and row with an item, and how many there are up to the last ones.
    fn filled(&self) -> Option<[usize; 4]> {
        let filled = self.items.iter().enumerate();
        let mut places = filled
            .filter(|(_, stack)| !stack.is_empty())
            .map(|(place, _)| (place % self.width, place / self.width));
        let (x, y) = places.next()?;
        let [left, top, right, bottom] = places.fold([x, y, x, y], |[a, b, c, d], (x, y)| {
            [a.min(x), b.min(y), c.max(x), d.max(y)]
        });
        Some([left, top, right + 1 - left, bottom + 1 - top])
    }
}

/// What a recipe makes.
pub struct OwnMatch {
    pub id: String,
    pub result: ItemStack,
    /// What stays in each place of the grid, if this is not as usual. An empty stack means that
    /// nothing does.
    pub leftovers: Vec<Option<ItemStack>>,
}

/// Whether every need can get a thing of its own.
fn all_served(needs: usize, things: usize, fits: impl Fn(usize, usize) -> bool) -> bool {
    serve_all(needs, things, fits).is_some()
}

/// Gives every need a thing of its own, and says which need each thing went to.
fn serve_all(
    needs: usize,
    things: usize,
    fits: impl Fn(usize, usize) -> bool,
) -> Option<Vec<Option<usize>>> {
    fn serve(
        need: usize,
        fits: &impl Fn(usize, usize) -> bool,
        users: &mut [Option<usize>],
        tried: &mut [bool],
    ) -> bool {
        for thing in 0..users.len() {
            if tried[thing] || !fits(need, thing) {
                continue;
            }
            tried[thing] = true;
            if users[thing].is_none_or(|user| serve(user, fits, users, tried)) {
                users[thing] = Some(need);
                return true;
            }
        }
        false
    }
    let mut users = vec![None; things];
    (0..needs)
        .all(|need| serve(need, &fits, &mut users, &mut vec![false; things]))
        .then_some(users)
}

/// With a provider, mods are asked for their tests.
fn fits_grid(recipe: &OwnRecipe, grid: Grid<'_>, provider: Option<&dyn RecipeProvider>) -> bool {
    let fits = |need: &OwnIngredient, stack: &ItemStack| {
        need.match_item(stack.item)
            && need.test.as_ref().is_none_or(|(test, data)| {
                provider.is_none_or(|provider| provider.passes(test, data, stack))
            })
    };
    let Some([left, top, width, height]) = grid.filled() else {
        return false;
    };
    match &recipe.shape {
        OwnRecipeShape::Free => true,
        OwnRecipeShape::Shaped { width: own, places } => {
            if (*own, places.len()) != (width, width * height) {
                return false;
            }
            [false, true].into_iter().any(|mirrored| {
                places.iter().enumerate().all(|(place, need)| {
                    let (x, y) = (place % width, place / width);
                    let x = if mirrored { width - 1 - x } else { x };
                    let stack = grid.at(left + x, top + y);
                    need.as_ref().map_or(stack.is_empty(), |need| {
                        !stack.is_empty() && fits(need, stack)
                    })
                })
            })
        }
        OwnRecipeShape::Shapeless(needs) => {
            let filled = grid.items.iter().filter(|stack| !stack.is_empty());
            let filled: Vec<_> = filled.collect();
            if needs.len() != filled.len() {
                return false;
            }
            // Each pair is only looked at once.
            let pairs: Vec<Vec<bool>> = needs
                .iter()
                .map(|need| filled.iter().map(|stack| fits(need, stack)).collect())
                .collect();
            all_served(needs.len(), filled.len(), |need, thing| pairs[need][thing])
        }
    }
}

/// What a recipe makes of a grid. Nothing comes back if it does not fit. Without a provider, the
/// tests of mods and the results that they work out are left to the caller.
#[must_use]
pub fn match_own(
    recipe: &OwnRecipe,
    grid: Grid<'_>,
    provider: Option<&dyn RecipeProvider>,
) -> Option<OwnMatch> {
    if !fits_grid(recipe, grid, provider) {
        return None;
    }
    let result = recipe.result.as_ref().and_then(result_stack);
    let found = OwnMatch {
        id: recipe.recipe_id.clone(),
        result: result.unwrap_or_else(|| ItemStack::EMPTY.clone()),
        leftovers: Vec::new(),
    };
    match provider.filter(|_| recipe.computed) {
        Some(provider) => provider.compute(recipe, grid, found),
        None => Some(found),
    }
}

/// Which of these fluids each part of a recipe takes. Nothing comes back if one is missing.
#[must_use]
pub fn match_fluids(recipe: &OwnRecipe, given: &[(String, u64)]) -> Option<Vec<(String, u64)>> {
    let fits = |need: usize, tank: usize| {
        let (name, amount) = &given[tank];
        recipe.fluids[need].matches(name, *amount)
    };
    let users = serve_all(recipe.fluids.len(), given.len(), fits)?;
    let taken = recipe.fluids.iter().enumerate().map(|(need, fluid)| {
        let tank = users.iter().position(|user| *user == Some(need))?;
        Some((given[tank].0.clone(), fluid.amount))
    });
    taken.collect()
}

/// The recipe of a type that fits a grid.
#[must_use]
pub fn find_own_recipe(
    kind: &str,
    grid: Grid<'_>,
    provider: &dyn RecipeProvider,
) -> Option<OwnMatch> {
    let recipes = provider.get_dynamic_recipes();
    recipes.iter().find_map(|recipe| match recipe {
        DynamicRecipe::Own(recipe) if recipe.kind == kind => {
            match_own(recipe, grid, Some(provider))
        }
        _ => None,
    })
}
