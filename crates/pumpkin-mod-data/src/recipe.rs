//! Recipes, with the mistakes that the server would only skip the file for.
use crate::{DataError, check_name};
use serde_json::{Map, Value, json};
use std::collections::BTreeSet;

const MAX_COUNT: u8 = 99;

/// What fits a place of a recipe.
#[derive(Clone, Copy, Debug)]
pub enum Ingredient<'a> {
    Item(&'a str),
    Tag(&'a str),
    /// One of these items.
    OneOf(&'a [&'a str]),
}

impl Ingredient<'_> {
    pub(crate) fn json(self) -> Result<Value, DataError> {
        Ok(match self {
            Self::Item(name) => json!(check_name(name)?),
            Self::Tag(name) => json!({ "tag": check_name(name)? }),
            Self::OneOf([]) => {
                return Err(DataError::Recipe("an ingredient has no items"));
            }
            Self::OneOf(names) => {
                let names = names.iter().map(|name| check_name(name));
                json!(names.collect::<Result<Vec<_>, _>>()?)
            }
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cooking {
    Smelting,
    Blasting,
    Smoking,
    Campfire,
}

/// What a recipe needs.
#[derive(Clone, Copy, Debug)]
pub enum Recipe<'a> {
    /// Up to three rows. Each sign stands for one of the ingredients, and a space for nothing.
    Shaped {
        rows: &'a [&'a str],
        key: &'a [(char, Ingredient<'a>)],
    },
    Shapeless(&'a [Ingredient<'a>]),
    Cooking {
        way: Cooking,
        ingredient: Ingredient<'a>,
        ticks: u32,
        experience: f32,
    },
    Stonecutting(Ingredient<'a>),
    /// In a smithing table.
    Smithing {
        template: Ingredient<'a>,
        base: Ingredient<'a>,
        addition: Ingredient<'a>,
    },
}

impl Recipe<'_> {
    pub(crate) fn json(self, makes: &str, count: u8) -> Result<Value, DataError> {
        if !(1..=MAX_COUNT).contains(&count) {
            return Err(DataError::Recipe("it makes less than 1 or more than 99"));
        }
        let mut recipe = match self {
            Self::Shaped { rows, key } => shaped(rows, key)?,
            Self::Shapeless(ingredients) => {
                if !(1..=9).contains(&ingredients.len()) {
                    return Err(DataError::Recipe("it needs 1 to 9 ingredients"));
                }
                let ingredients = ingredients.iter().map(|one| one.json());
                json!({
                    "type": "minecraft:crafting_shapeless",
                    "ingredients": ingredients.collect::<Result<Vec<_>, _>>()?,
                })
            }
            Self::Cooking {
                way,
                ingredient,
                ticks,
                experience,
            } => {
                if ticks == 0 || !experience.is_finite() || experience < 0.0 {
                    return Err(DataError::Recipe("the time or the experience is no good"));
                }
                json!({
                    "type": match way {
                        Cooking::Smelting => "minecraft:smelting",
                        Cooking::Blasting => "minecraft:blasting",
                        Cooking::Smoking => "minecraft:smoking",
                        Cooking::Campfire => "minecraft:campfire_cooking",
                    },
                    "ingredient": ingredient.json()?,
                    "cookingtime": ticks,
                    "experience": experience,
                })
            }
            Self::Stonecutting(ingredient) => json!({
                "type": "minecraft:stonecutting",
                "ingredient": ingredient.json()?,
            }),
            Self::Smithing {
                template,
                base,
                addition,
            } => json!({
                "type": "minecraft:smithing_transform",
                "template": template.json()?,
                "base": base.json()?,
                "addition": addition.json()?,
            }),
        };
        recipe["result"] = json!({ "id": check_name(makes)?, "count": count });
        Ok(recipe)
    }
}

fn shaped(rows: &[&str], key: &[(char, Ingredient<'_>)]) -> Result<Value, DataError> {
    let width = rows.first().map_or(0, |row| row.chars().count());
    let even = rows.iter().all(|row| row.chars().count() == width);
    if !even || !(1..=3).contains(&width) || !(1..=3).contains(&rows.len()) {
        return Err(DataError::Recipe(
            "the rows are not 1 to 3 of the same length",
        ));
    }
    let used: BTreeSet<_> = rows.iter().flat_map(|row| row.chars()).collect();
    let known: BTreeSet<_> = key.iter().map(|(sign, _)| *sign).collect();
    let used: BTreeSet<_> = used.into_iter().filter(|sign| *sign != ' ').collect();
    if used.is_empty() || used != known || known.len() != key.len() {
        return Err(DataError::Recipe(
            "the signs in the rows and the key differ",
        ));
    }
    let key = key
        .iter()
        .map(|(sign, ingredient)| Ok((sign.to_string(), ingredient.json()?)));
    let key: Map<_, _> = key.collect::<Result<_, DataError>>()?;
    Ok(json!({ "type": "minecraft:crafting_shaped", "pattern": rows, "key": key }))
}
