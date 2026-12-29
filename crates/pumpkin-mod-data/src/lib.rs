//! Writes the data files of a mod, and finds the mistakes in them before a server does.
//!
//! A mod uses this in a small program of its own, which it runs before it is packed:
//!
//! ```
//! use pumpkin_mod_data::{Ingredient, ModData, Recipe};
//!
//! # fn main() -> Result<(), pumpkin_mod_data::DataError> {
//! let mut data = ModData::default();
//! let coal = Ingredient::Tag("minecraft:coals");
//! data.recipe("lamps:lamp", Recipe::Shapeless(&[coal]), "lamps:lamp", 2)?;
//! data.drops_itself("lamps:lamp")?;
//! # let folder = tempfile::tempdir().unwrap();
//! # let folder = folder.path();
//! data.write(folder)?;
//! # Ok(())
//! # }
//! ```
mod recipe;
mod sounds;

pub use recipe::{Cooking, Ingredient, Recipe};
pub use sounds::{Sound, Sounds};

use serde_json::{Map, Value, json};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::{fs, io};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum DataError {
    #[error("{0:?} is not a name like mod:path")]
    Name(String),
    #[error("the recipe is wrong: {0}")]
    Recipe(&'static str),
    #[error("{0} is not a JSON object")]
    NoObject(String),
    #[error("there are two files {0}")]
    Twice(String),
    #[error("there is no file {0}")]
    Missing(String),
    #[error("could not write {0}: {1}")]
    Io(PathBuf, io::Error),
}

/// Gives the name back if it is a good one.
fn check_name(name: &str) -> Result<&str, DataError> {
    split(name).map(|_| name)
}

fn split(name: &str) -> Result<(&str, &str), DataError> {
    let sign = |b: u8| b.is_ascii_lowercase() || b.is_ascii_digit() || b"_.-".contains(&b);
    let part = |part: &str| !matches!(part, "" | "." | "..") && part.bytes().all(sign);
    name.split_once(':')
        .filter(|(owner, path)| part(owner) && path.split('/').all(part))
        .ok_or_else(|| DataError::Name(name.to_owned()))
}

/// An item, a block or something else in a tag or a data map.
#[derive(Clone, Copy, Debug)]
pub enum Entry<'a> {
    One(&'a str),
    /// Everything in this tag.
    Tag(&'a str),
}

impl Entry<'_> {
    fn text(self) -> Result<String, DataError> {
        Ok(match self {
            Self::One(name) => check_name(name)?.to_owned(),
            Self::Tag(name) => format!("#{}", check_name(name)?),
        })
    }
}

/// When a file is used. All of it has to hold.
#[derive(Clone, Debug, Default)]
pub struct LoadIf<'a> {
    /// The ids of mods that have to be there.
    pub mods: &'a [&'a str],
    pub without_mods: &'a [&'a str],
    /// Settings of mods and the values that they need, such as `lamps:color` and `"red"`.
    pub settings: &'a [(&'a str, Value)],
}

/// The files of a mod by their paths.
#[derive(Clone, Debug, Default)]
pub struct ModData(BTreeMap<String, Value>);

impl ModData {
    /// Adds a recipe that makes `count` of an item. Its name is only the one of the recipe.
    pub fn recipe(
        &mut self,
        name: &str,
        recipe: Recipe<'_>,
        makes: &str,
        count: u8,
    ) -> Result<(), DataError> {
        self.file("recipe", name, recipe.json(makes, count)?)
    }

    /// Adds a recipe of a type that a mod made up. The `fields` are what the mod reads, and
    /// `pattern` and `key` or `ingredients` work like in a crafting table.
    pub fn own_recipe(&mut self, name: &str, kind: &str, fields: Value) -> Result<(), DataError> {
        let mut recipe = fields;
        let Some(object) = recipe.as_object_mut() else {
            return Err(DataError::NoObject(name.to_owned()));
        };
        object.insert("type".to_owned(), json!(check_name(kind)?));
        self.file("recipe", name, recipe)
    }

    /// Says which recipes win if several fit. The highest number does, and the usual one is 0.
    pub fn recipe_priorities(
        &mut self,
        mod_id: &str,
        numbers: &[(&str, i32)],
    ) -> Result<(), DataError> {
        let numbers = numbers
            .iter()
            .map(|(name, number)| Ok((check_name(name)?.to_owned(), json!(number))));
        let numbers: Map<_, _> = numbers.collect::<Result<_, DataError>>()?;
        let path = format!("{mod_id}/recipe_priorities.json");
        self.insert(path, Value::Object(numbers))
    }

    /// Adds entries to a tag of a registry such as `item`. With `replace`, what packs before this
    /// one put there is gone.
    pub fn tag(
        &mut self,
        registry: &str,
        name: &str,
        replace: bool,
        entries: &[Entry<'_>],
    ) -> Result<(), DataError> {
        let entries = entries.iter().map(|entry| entry.text());
        let entries = entries.collect::<Result<Vec<_>, _>>()?;
        let tag = json!({ "replace": replace, "values": entries });
        self.file(&format!("tags/{registry}"), name, tag)
    }

    /// Gives values to entries of a registry, such as for how long an item burns.
    pub fn data_map(
        &mut self,
        registry: &str,
        name: &str,
        values: &[(Entry<'_>, Value)],
    ) -> Result<(), DataError> {
        let mut map = Map::new();
        for (entry, value) in values {
            let entry = entry.text()?;
            if map.insert(entry.clone(), value.clone()).is_some() {
                return Err(DataError::Twice(entry));
            }
        }
        let map = json!({ "values": map });
        self.file(&format!("data_maps/{registry}"), name, map)
    }

    /// Lets the clients that have mods know a data map too.
    pub fn data_map_for_clients(&mut self, registry: &str, name: &str) -> Result<(), DataError> {
        let folder = format!("data_map_types/{registry}");
        self.file(&folder, name, json!({ "synced": true }))
    }

    /// The loot table of a block that drops its own item, unless an explosion destroys it.
    pub fn drops_itself(&mut self, block: &str) -> Result<(), DataError> {
        let (owner, path) = split(block)?;
        let table = json!({
            "type": "minecraft:block",
            "pools": [{
                "rolls": 1,
                "entries": [{ "type": "minecraft:item", "name": block }],
                "conditions": [{ "condition": "minecraft:survives_explosion" }],
            }],
        });
        self.file("loot_table", &format!("{owner}:blocks/{path}"), table)
    }

    /// Adds any other file of a data pack. The kind is its folder, such as `loot_table`,
    /// `enchantment` or `worldgen/placed_feature`.
    pub fn file(&mut self, kind: &str, name: &str, content: Value) -> Result<(), DataError> {
        let (owner, path) = split(name)?;
        let path = format!("{owner}/{}/{path}.json", kind.trim_matches('/'));
        if !content.is_object() {
            return Err(DataError::NoObject(path));
        }
        self.insert(path, content)
    }

    /// Makes the server only use a file, which was added before, under these conditions.
    pub fn load_if(
        &mut self,
        kind: &str,
        name: &str,
        conditions: &LoadIf<'_>,
    ) -> Result<(), DataError> {
        let (owner, path) = split(name)?;
        let path = format!("{owner}/{}/{path}.json", kind.trim_matches('/'));
        let Some(file) = self.0.get_mut(&path) else {
            return Err(DataError::Missing(path));
        };
        let settings = conditions.settings.iter();
        let settings: Map<_, _> = settings
            .map(|(name, value)| ((*name).to_owned(), value.clone()))
            .collect();
        file["pumpkin:load_if"] = json!({
            "mods": conditions.mods,
            "without_mods": conditions.without_mods,
            "settings": settings,
        });
        Ok(())
    }

    fn insert(&mut self, path: String, content: Value) -> Result<(), DataError> {
        if self.0.contains_key(&path) {
            return Err(DataError::Twice(path));
        }
        self.0.insert(path, content);
        Ok(())
    }

    /// Writes the files into the `data` folder of the mod. Returns the other files that are there,
    /// which can be old ones or ones that were written by hand.
    pub fn write(&self, folder: &Path) -> Result<Vec<PathBuf>, DataError> {
        for (name, content) in &self.0 {
            let path = folder.join(name);
            let made = path.parent().map_or(Ok(()), fs::create_dir_all);
            made.and_then(|()| fs::write(&path, format!("{content:#}\n")))
                .map_err(|error| DataError::Io(path, error))?;
        }
        let mut others = Vec::new();
        self.find_others(folder, "", &mut others)
            .map_err(|error| DataError::Io(folder.to_owned(), error))?;
        others.sort();
        Ok(others)
    }

    fn find_others(&self, folder: &Path, start: &str, others: &mut Vec<PathBuf>) -> io::Result<()> {
        if !folder.is_dir() {
            return Ok(());
        }
        for entry in fs::read_dir(folder)? {
            let entry = entry?;
            let name = format!("{start}{}", entry.file_name().to_string_lossy());
            if entry.file_type()?.is_dir() {
                self.find_others(&entry.path(), &format!("{name}/"), others)?;
            } else if !self.0.contains_key(&name) {
                others.push(entry.path());
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::{Entry, Ingredient, LoadIf, ModData, Recipe};
    use serde_json::{Value, json};
    use std::error::Error;
    use std::fs;

    #[test]
    fn files_are_written_where_servers_read_them() -> Result<(), Box<dyn Error>> {
        let mut data = ModData::default();
        let coal = Ingredient::Tag("minecraft:coals");
        let recipe = Recipe::Shaped {
            rows: &["c", "c"],
            key: &[('c', coal)],
        };
        data.recipe("lamps:deep/lamp", recipe, "lamps:lamp", 2)?;
        let conditions = LoadIf {
            settings: &[("lamps:cheap", json!(true))],
            ..LoadIf::default()
        };
        data.load_if("recipe", "lamps:deep/lamp", &conditions)?;
        let lamps = [Entry::One("lamps:lamp"), Entry::Tag("lamps:others")];
        data.tag("block", "minecraft:mineable/pickaxe", false, &lamps)?;

        let folder = tempfile::tempdir()?;
        fs::write(folder.path().join("old.json"), "{}")?;
        let others = data.write(folder.path())?;
        assert_eq!(others, [folder.path().join("old.json")]);
        let read = |path| -> Result<Value, Box<dyn Error>> {
            Ok(serde_json::from_slice(&fs::read(
                folder.path().join(path),
            )?)?)
        };
        let recipe = read("lamps/recipe/deep/lamp.json")?;
        assert_eq!(recipe["key"]["c"], json!({ "tag": "minecraft:coals" }));
        assert_eq!(recipe["result"], json!({ "id": "lamps:lamp", "count": 2 }));
        let cheap = &recipe["pumpkin:load_if"]["settings"]["lamps:cheap"];
        assert_eq!(cheap, true);
        let tag = read("minecraft/tags/block/mineable/pickaxe.json")?;
        assert_eq!(tag["values"], json!(["lamps:lamp", "#lamps:others"]));
        Ok(())
    }

    #[test]
    fn mistakes_are_found() {
        let mut data = ModData::default();
        let coal = Ingredient::Item("minecraft:coal");
        let mut add = |name, rows, count| {
            let key = &[('c', coal)];
            let recipe = Recipe::Shaped { rows, key };
            data.recipe(name, recipe, "lamps:lamp", count)
        };
        assert!(add("lamps:lamp", &["c c"], 1).is_ok());
        assert!(add("lamps:lamp", &["c c"], 1).is_err());
        assert!(add("lamps:uneven", &["cc", "c"], 1).is_err());
        assert!(add("lamps:unknown", &["cd"], 1).is_err());
        assert!(add("lamps:many", &["c"], 100).is_err());
        assert!(add("../lamps:out", &["c"], 1).is_err());
        assert!(add("lamps:a/../../b", &["c"], 1).is_err());
    }
}
