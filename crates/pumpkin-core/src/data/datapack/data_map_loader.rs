//! Reads the data maps of packs: `data/<namespace>/data_maps/<registry>/<name>.json`.
//!
//! A file has `values`, by the names of entries or of tags with `#`, and a list `remove`. Packs
//! add to each other, unless `replace` is true. A file with the same path in `data_map_types` and
//! `"synced": true` in it makes the server send the map to clients that have mods.
//! Some maps of the server itself are always sent.
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::Path;

use pumpkin_data::data_maps::DataMap;
use pumpkin_data::tag::RegistryKey;
use serde::Deserialize;
use serde_json::Value;
use tracing::warn;

use super::dynamic_registry_loader::load_registry_dir_recursive;
use super::tag_loader::{self, DynamicTagEntry};

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct MapFile {
    replace: bool,
    values: BTreeMap<String, Value>,
    remove: Vec<String>,
}

/// The maps of the server itself that clients need as well, because they move players, pick
/// entities and draw. Packs do not have to ask for it.
const FOR_CLIENTS: [(RegistryKey, &str); 7] = [
    (RegistryKey::Block, "pumpkin:beam_colors"),
    (RegistryKey::Block, "pumpkin:climbable"),
    (RegistryKey::Block, "pumpkin:connects"),
    (RegistryKey::Block, "pumpkin:movement"),
    (RegistryKey::Block, "pumpkin:rail_boost"),
    (RegistryKey::Block, "pumpkin:walk_sounds"),
    (RegistryKey::EntityType, "pumpkin:sizes"),
];

#[derive(Default)]
pub(super) struct DataMapFiles {
    /// By the name with the registry in it, like `kit:item/weights`, in the order of the packs.
    maps: BTreeMap<String, Vec<MapFile>>,
    for_clients: BTreeSet<String>,
}

impl DataMapFiles {
    /// Reads the files of one namespace of a pack.
    pub fn load(&mut self, namespace: &str, path: &Path) {
        let folder = path.join("data_maps");
        load_registry_dir_recursive(namespace, &folder, &folder, &mut |name, json| {
            match serde_json::from_value::<MapFile>(json) {
                Ok(file) => {
                    let files = self.maps.entry(name).or_default();
                    if file.replace {
                        files.clear();
                    }
                    files.push(file);
                }
                Err(error) => warn!("The data map {name} is not used: {error}"),
            }
        });
        let folder = path.join("data_map_types");
        load_registry_dir_recursive(namespace, &folder, &folder, &mut |name, json| {
            if json["synced"] == true {
                self.for_clients.insert(name);
            }
        });
    }

    /// The maps with the tags as they are now. Entries that do not exist are left out.
    pub fn maps(self, tags: &HashMap<String, HashMap<String, DynamicTagEntry>>) -> Vec<DataMap> {
        let mut maps = Vec::new();
        for (path, files) in self.maps {
            let Some((registry, name)) = split(&path) else {
                warn!("The data map {path} is for an unknown registry");
                continue;
            };
            let entries = |key: &str| {
                let tags = tags.get(registry.identifier_string());
                let names = key.strip_prefix('#').map_or_else(
                    || vec![key.to_owned()],
                    |tag| tag_loader::values(tags, registry, tag),
                );
                let entry = |name: String| {
                    let name = name.strip_prefix("minecraft:").unwrap_or(&name);
                    let number = tag_loader::entry_id(registry, name)?;
                    Some((number, name.to_owned()))
                };
                names.into_iter().filter_map(entry).collect::<Vec<_>>()
            };
            let mut values = BTreeMap::new();
            for file in files {
                // An entry that is named itself wins over the tags it is in.
                let (of_tags, own): (Vec<_>, Vec<_>) = file
                    .values
                    .iter()
                    .partition(|(key, _)| key.starts_with('#'));
                for (key, value) in of_tags.into_iter().chain(own) {
                    for (number, name) in entries(key) {
                        values.insert(number, (name, value.clone()));
                    }
                }
                for (number, _) in file.remove.iter().flat_map(|key| entries(key)) {
                    values.remove(&number);
                }
            }
            let own = FOR_CLIENTS.contains(&(registry, name.as_str()));
            maps.push(DataMap {
                registry,
                name,
                for_clients: own || self.for_clients.contains(&path),
                values,
            });
        }
        maps
    }
}

/// Splits `kit:item/weights` into the registry and `kit:weights`.
fn split(path: &str) -> Option<(RegistryKey, String)> {
    let (namespace, path) = path.split_once(':')?;
    let start = path
        .strip_prefix("worldgen/")
        .map_or(0, |_| "worldgen/".len());
    let end = start + path[start..].find('/')?;
    let registry = RegistryKey::from_string(&path[..end])?;
    Some((registry, format!("{namespace}:{}", &path[end + 1..])))
}

#[cfg(test)]
mod tests {
    use super::*;
    use pumpkin_data::{Block, chunk::Biome, item::Item, tag::Taggable};

    #[test]
    fn clients_get_the_maps_that_they_need() {
        let folder = tempfile::tempdir().unwrap();
        let blocks = folder.path().join("data_maps/block");
        let entities = folder.path().join("data_maps/entity_type");
        for path in [&blocks, &entities] {
            std::fs::create_dir_all(path).unwrap();
        }
        let slippery = r#"{"values": {"stone": {"slipperiness": 0.9}}}"#;
        for name in ["movement.json", "soil.json", "sizes.json"] {
            std::fs::write(blocks.join(name), slippery).unwrap();
        }
        std::fs::write(entities.join("sizes.json"), r#"{"values": {"cow": {}}}"#).unwrap();
        let mut files = DataMapFiles::default();
        files.load("pumpkin", folder.path());
        let maps = files.maps(&HashMap::new());
        assert_eq!(maps.len(), 4);
        let sent = maps.iter().filter(|map| map.for_clients);
        let sent: Vec<_> = sent.map(|map| (map.registry, map.name.as_str())).collect();
        assert_eq!(
            sent,
            [
                (RegistryKey::Block, "pumpkin:movement"),
                (RegistryKey::EntityType, "pumpkin:sizes")
            ]
        );
    }

    #[test]
    fn packs_add_to_each_other() {
        let folder = tempfile::tempdir().unwrap();
        let write = |pack: &str, name: &str, json: Value| {
            let file = folder.path().join(pack).join(name);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file, json.to_string()).unwrap();
        };
        let first = serde_json::json!({
            "values": {"minecraft:stick": 7, "#minecraft:logs": 1, "oak_log": 3, "kit:gone": 2}
        });
        write("a", "data_maps/item/weights.json", first);
        write(
            "a",
            "data_map_types/item/weights.json",
            serde_json::json!({"synced": true}),
        );
        write(
            "a",
            "data_maps/block/heat.json",
            serde_json::json!({"values": {"stone": 1}}),
        );
        let biome = serde_json::json!({"values": {"minecraft:desert": {"dry": true}}});
        write("a", "data_maps/worldgen/biome/air.json", biome);
        write(
            "a",
            "data_maps/item/wrong.json",
            serde_json::json!({"other": {}}),
        );
        let second = serde_json::json!({"values": {"stick": 8}, "remove": ["minecraft:birch_log"]});
        write("b", "data_maps/item/weights.json", second);
        let heat = serde_json::json!({"replace": true, "values": {"dirt": 4}});
        write("b", "data_maps/block/heat.json", heat);

        let mut files = DataMapFiles::default();
        for pack in ["a", "b"] {
            files.load("kit", &folder.path().join(pack));
        }
        let maps = files.maps(&HashMap::new());
        assert_eq!(maps.len(), 3);
        let value = |registry, name: &str, entry: u16| {
            let mut maps = maps.iter();
            let map = maps.find(|map| map.registry == registry && map.name == name);
            map.and_then(|map| Some(map.values.get(&entry)?.1.clone()))
        };
        let weight = |item: &Item| value(RegistryKey::Item, "kit:weights", item.registry_id());
        assert_eq!(weight(&Item::STICK), Some(8.into()));
        assert_eq!(weight(&Item::OAK_LOG), Some(3.into()));
        assert_eq!(weight(&Item::SPRUCE_LOG), Some(1.into()));
        assert_eq!(weight(&Item::BIRCH_LOG), None);
        let heat = |block: &Block| value(RegistryKey::Block, "kit:heat", block.registry_id());
        assert_eq!(
            (heat(&Block::STONE), heat(&Block::DIRT)),
            (None, Some(4.into()))
        );
        let air = value(
            RegistryKey::WorldgenBiome,
            "kit:air",
            Biome::DESERT.registry_id(),
        );
        assert_eq!(air.unwrap()["dry"], true);
        let sent = maps.iter().filter(|map| map.for_clients);
        assert_eq!(
            sent.map(|map| &map.name).collect::<Vec<_>>(),
            ["kit:weights"]
        );
    }
}
