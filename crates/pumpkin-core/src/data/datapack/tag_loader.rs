use std::borrow::Cow;
use std::collections::HashMap;
use std::fs;
use std::path::Path;

use pumpkin_data::biome::Biome;
use pumpkin_data::damage::DamageType;
use pumpkin_data::damage_kinds;
use pumpkin_data::entity::EntityType;
use pumpkin_data::fluid::Fluid;
use pumpkin_data::game_event::GameEvent;
use pumpkin_data::item::Item;
use pumpkin_data::pack_tags::ChangedTag;
use pumpkin_data::poi_type::PoiType;
use pumpkin_data::potion::Potion;
use pumpkin_data::tag::{RegistryKey, Taggable, get_latest_map, get_tag_references};
use pumpkin_data::{Block, Enchantment};
use serde::Deserialize;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DynamicTagEntry {
    pub id: String,
    pub values: Vec<String>,
    /// A pack replaced the tag, so the built-in values no longer count.
    pub replace: bool,
}

#[derive(Deserialize, Debug)]
struct RawTagFile {
    #[serde(default)]
    replace: bool,
    #[serde(default)]
    values: Vec<RawTagValue>,
}

#[derive(Deserialize, Debug)]
#[serde(untagged)]
enum RawTagValue {
    String(String),
    Object { id: String },
}

/// Whether a tag file can be read.
pub(super) fn check_tag(json: &str) -> serde_json::Result<()> {
    serde_json::from_str::<RawTagFile>(json).map(drop)
}

pub fn load_tags_from_dir<S1: std::hash::BuildHasher + Default, S2: std::hash::BuildHasher>(
    namespace: &str,
    tags_dir: &Path,
    tags: &mut HashMap<String, HashMap<String, DynamicTagEntry, S1>, S2>,
) -> usize {
    let mut total_loaded = 0;
    let Ok(entries) = fs::read_dir(tags_dir) else {
        return 0;
    };

    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }

        let cat_name = entry.file_name().to_string_lossy().to_string();
        if cat_name == "worldgen" {
            // Worldgen tags are nested, e.g. tags/worldgen/biome
            if let Ok(wg_entries) = fs::read_dir(&path) {
                for wg_entry in wg_entries.flatten() {
                    let wg_path = wg_entry.path();
                    if wg_path.is_dir() {
                        let sub_cat =
                            format!("worldgen/{}", wg_entry.file_name().to_string_lossy());
                        let category_map = tags.entry(sub_cat).or_default();
                        let before = category_map.len();
                        load_tag_category_recursive(namespace, &wg_path, &wg_path, category_map);
                        total_loaded += category_map.len() - before;
                    }
                }
            }
        } else {
            let category_map = tags.entry(cat_name).or_default();
            let before = category_map.len();
            load_tag_category_recursive(namespace, &path, &path, category_map);
            total_loaded += category_map.len() - before;
        }
    }

    total_loaded
}

fn load_tag_category_recursive<S: std::hash::BuildHasher>(
    namespace: &str,
    base_dir: &Path,
    current_dir: &Path,
    category_map: &mut HashMap<String, DynamicTagEntry, S>,
) {
    let Ok(entries) = fs::read_dir(current_dir) else {
        return;
    };

    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            load_tag_category_recursive(namespace, base_dir, &path, category_map);
        } else if path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("json"))
            && let Ok(rel_path) = path.strip_prefix(base_dir)
        {
            let mut stem_path = rel_path.to_string_lossy().to_string();
            if let Some(stem) = stem_path.strip_suffix(".json") {
                stem_path = stem.to_string();
            }
            let stem_path = stem_path.replace('\\', "/");
            let tag_id = format!("{namespace}:{stem_path}");

            if let Ok(content) = super::read_json_file(&path)
                && let Ok(raw) = serde_json::from_str::<RawTagFile>(&content)
            {
                let mut string_values = Vec::with_capacity(raw.values.len());
                for val in raw.values {
                    match val {
                        RawTagValue::String(s) => string_values.push(s),
                        RawTagValue::Object { id } => string_values.push(id),
                    }
                }

                if raw.replace {
                    category_map.insert(
                        tag_id.clone(),
                        DynamicTagEntry {
                            id: tag_id,
                            values: string_values,
                            replace: true,
                        },
                    );
                } else {
                    let entry =
                        category_map
                            .entry(tag_id.clone())
                            .or_insert_with(|| DynamicTagEntry {
                                id: tag_id,
                                values: Vec::new(),
                                replace: false,
                            });
                    for val in string_values {
                        if !entry.values.contains(&val) {
                            entry.values.push(val);
                        }
                    }
                }
            }
        }
    }
}

fn strip_default_namespace(id: &str) -> &str {
    id.strip_prefix("minecraft:").unwrap_or(id)
}

type PackTags<S> = HashMap<String, DynamicTagEntry, S>;

/// Hands every entry of `tag` (without `#`) to `found` until it says stop. These are the built-in
/// values, the values packs add and those of the tags nested in them.
fn walk<'a, S: std::hash::BuildHasher>(
    pack_tags: Option<&'a PackTags<S>>,
    registry: RegistryKey,
    tag: &'a str,
    mut found: impl FnMut(&'a str) -> bool,
) {
    let mut pending = vec![tag];
    let mut next = 0;
    while let Some(&tag) = pending.get(next) {
        next += 1;
        let full_tag = if tag.contains(':') {
            Cow::Borrowed(tag)
        } else {
            Cow::Owned(format!("minecraft:{tag}"))
        };
        let pack_tag = pack_tags.and_then(|tags| tags.get(full_tag.as_ref()));
        // The built-in tags name other tags too, and a pack may have added to one of those.
        let built_in = if pack_tag.is_some_and(|tag| tag.replace) {
            &[]
        } else {
            get_tag_references(registry, &full_tag)
                .or_else(|| get_latest_map(registry).get(&full_tag).map(|tag| tag.0))
                .or_else(|| {
                    let mut kinds = damage_kinds::all();
                    let own = kinds.find(|(name, _)| *name == full_tag);
                    own.filter(|_| registry == RegistryKey::DamageType)
                        .map(|(_, tag)| tag.0)
                })
                .unwrap_or_default()
        };
        let pack_values = pack_tag.into_iter().flat_map(|tag| &tag.values);
        for value in built_in
            .iter()
            .copied()
            .chain(pack_values.map(String::as_str))
        {
            if let Some(nested) = value.strip_prefix('#') {
                if !pending.contains(&nested) {
                    pending.push(nested);
                }
            } else if found(strip_default_namespace(value)) {
                return;
            }
        }
    }
}

/// Whether `entry` is in `tag` (without `#`) with the loaded packs.
pub(super) fn is_in_tag<S: std::hash::BuildHasher>(
    pack_tags: Option<&PackTags<S>>,
    registry: RegistryKey,
    tag: &str,
    entry: &str,
) -> bool {
    let entry = strip_default_namespace(entry);
    let mut is_in = false;
    walk(pack_tags, registry, tag, |value| {
        is_in = value == entry;
        is_in
    });
    is_in
}

/// The entries of `tag` (without `#`), also through tags in it.
pub(super) fn values<S: std::hash::BuildHasher>(
    pack_tags: Option<&PackTags<S>>,
    registry: RegistryKey,
    tag: &str,
) -> Vec<String> {
    let mut values = Vec::new();
    walk(pack_tags, registry, tag, |value| {
        if !values.iter().any(|known| known == value) {
            values.push(value.to_owned());
        }
        false
    });
    values
}

/// The blocks of this tag need a netherite tool, so mods do not have to name every weaker tool.
const NEEDS_NETHERITE: &str = "pumpkin:needs_netherite_tool";

/// Adds [`NEEDS_NETHERITE`] to the tags of the weaker tools.
pub(super) fn add_netherite_blocks<S: std::hash::BuildHasher>(
    block_tags: &mut HashMap<String, DynamicTagEntry, S>,
) {
    if !block_tags.contains_key(NEEDS_NETHERITE) {
        return;
    }
    for tool in ["wooden", "stone", "copper", "iron", "gold", "diamond"] {
        let id = format!("minecraft:incorrect_for_{tool}_tool");
        let tag = block_tags.entry(id.clone()).or_default();
        tag.id = id;
        tag.values.push(format!("#{NEEDS_NETHERITE}"));
    }
}

/// The tags that are not the built-in ones with these packs, also through tags in them.
pub(super) fn changed_tags<S1, S2>(
    tags: &HashMap<String, HashMap<String, DynamicTagEntry, S1>, S2>,
) -> Vec<ChangedTag>
where
    S1: std::hash::BuildHasher,
    S2: std::hash::BuildHasher,
{
    let mut changed = Vec::new();
    for (category, pack_tags) in tags {
        let Some(registry) = RegistryKey::from_string(category) else {
            continue;
        };
        if pack_tags.is_empty() {
            continue;
        }
        let built_in = get_latest_map(registry);
        let own = pack_tags.keys().map(String::as_str);
        let new = own.filter(|name| !built_in.contains_key(name));
        for name in built_in.keys().copied().chain(new) {
            let mut values = Vec::new();
            walk(Some(pack_tags), registry, name, |value| {
                if !values.contains(&value) {
                    values.push(value);
                }
                false
            });
            let same = built_in.get(name).is_some_and(|tag| {
                tag.0.len() == values.len() && tag.0.iter().all(|value| values.contains(value))
            });
            if !same {
                changed.push(ChangedTag {
                    registry,
                    name: name.to_owned(),
                    ids: values
                        .iter()
                        .filter_map(|value| entry_id(registry, value))
                        .collect(),
                    values: values.into_iter().map(str::to_owned).collect(),
                });
            }
        }
    }
    changed
}

pub(super) fn entry_id(registry: RegistryKey, name: &str) -> Option<u16> {
    match registry {
        RegistryKey::Block => Block::from_name(name).map(Taggable::registry_id),
        RegistryKey::Item => Item::from_registry_key(name).map(Taggable::registry_id),
        RegistryKey::EntityType => EntityType::from_name(name).map(Taggable::registry_id),
        RegistryKey::Fluid => Fluid::from_registry_key(name).map(Taggable::registry_id),
        RegistryKey::Enchantment => Enchantment::from_name(name).map(Taggable::registry_id),
        RegistryKey::WorldgenBiome => Biome::from_name(name).map(Taggable::registry_id),
        RegistryKey::DamageType => DamageType::from_name(name).map(|kind| kind.registry_id()),
        RegistryKey::PointOfInterestType => PoiType::from_name(name).map(|poi| poi.registry_id()),
        RegistryKey::GameEvent => GameEvent::from_name(name).and_then(GameEvent::id),
        RegistryKey::BannerPattern => pumpkin_data::pack_banner_patterns::number(name),
        RegistryKey::Potion => Potion::from_name(name).map(|potion| u16::from(potion.id)),
        // The game only has numbers for the entries that built-in tags name.
        _ => {
            let tags = get_latest_map(registry).values();
            tags.filter(|tag| tag.0.len() == tag.1.len())
                .find_map(|tag| {
                    let index = tag.0.iter().position(|value| *value == name)?;
                    Some(tag.1[index])
                })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_and_load_tags() {
        let temp = tempfile::tempdir().expect("tempdir");
        let tags_dir = temp.path().join("tags");
        let block_tags = tags_dir.join("block");
        fs::create_dir_all(&block_tags).expect("create dir");
        fs::write(
            block_tags.join("custom_tag.json"),
            r#"{"replace": false, "values": ["minecraft:stone", {"id": "minecraft:dirt"}]}"#,
        )
        .expect("write");

        let mut map: HashMap<String, HashMap<String, DynamicTagEntry>> = HashMap::new();
        let loaded = load_tags_from_dir("custom", &tags_dir, &mut map);
        assert_eq!(loaded, 1);
        let block_map = map.get("block").expect("block tags");
        let entry = block_map.get("custom:custom_tag").expect("custom_tag");
        assert_eq!(entry.values, ["minecraft:stone", "minecraft:dirt"]);
    }

    #[test]
    fn lookup_joins_built_in_pack_and_nested_values() -> Result<(), Box<dyn std::error::Error>> {
        let temp = tempfile::tempdir()?;
        let item_tags = temp.path().join("item");
        fs::create_dir_all(&item_tags)?;
        fs::write(
            item_tags.join("piglin_safe_armor.json"),
            r##"{"values": ["#minecraft:hats"]}"##,
        )?;
        fs::write(
            item_tags.join("hats.json"),
            r##"{"values": ["minecraft:iron_helmet", "#minecraft:piglin_safe_armor"]}"##,
        )?;
        fs::write(
            item_tags.join("gaze_disguise_equipment.json"),
            r#"{"replace": true, "values": ["minecraft:iron_helmet"]}"#,
        )?;
        let mut tags: HashMap<String, HashMap<String, DynamicTagEntry>> = HashMap::new();
        load_tags_from_dir("minecraft", temp.path(), &mut tags);
        let contains = |tag, entry| is_in_tag(tags.get("item"), RegistryKey::Item, tag, entry);

        assert!(contains("minecraft:piglin_safe_armor", "golden_helmet"));
        assert!(contains("piglin_safe_armor", "minecraft:iron_helmet"));
        assert!(!contains("minecraft:piglin_safe_armor", "diamond_helmet"));
        assert!(contains("minecraft:gaze_disguise_equipment", "iron_helmet"));
        assert!(!contains(
            "minecraft:gaze_disguise_equipment",
            "carved_pumpkin"
        ));
        Ok(())
    }

    #[test]
    fn built_in_tags_follow_the_tags_they_include() -> Result<(), Box<dyn std::error::Error>> {
        let temp = tempfile::tempdir()?;
        let block_tags = temp.path().join("block");
        fs::create_dir_all(&block_tags)?;
        fs::write(
            block_tags.join("oak_logs.json"),
            r#"{"values": ["minecraft:stone"]}"#,
        )?;
        fs::write(
            block_tags.join("birch_logs.json"),
            r#"{"replace": true, "values": []}"#,
        )?;
        let mut tags: HashMap<String, HashMap<String, DynamicTagEntry>> = HashMap::new();
        load_tags_from_dir("minecraft", temp.path(), &mut tags);
        // `mineable/axe` includes `logs`, which includes the logs of every wood.
        let axe = |entry| {
            is_in_tag(
                tags.get("block"),
                RegistryKey::Block,
                "minecraft:mineable/axe",
                entry,
            )
        };

        let changed = changed_tags(&tags);
        let axe_tag = changed
            .iter()
            .find(|tag| tag.name == "minecraft:mineable/axe");
        let axe_tag = axe_tag.ok_or("no axe tag")?;
        assert!(axe_tag.ids.contains(&Block::STONE.id.as_u16()));
        assert!(!axe_tag.ids.contains(&Block::BIRCH_LOG.id.as_u16()));
        assert!(
            !changed
                .iter()
                .any(|tag| tag.name == "minecraft:mineable/hoe")
        );

        assert!(axe("minecraft:stone"));
        assert!(axe("minecraft:oak_log"));
        assert!(!axe("minecraft:birch_log"));
        assert!(!axe("minecraft:dirt"));
        Ok(())
    }

    #[test]
    fn one_tag_asks_for_a_netherite_tool() {
        let mut tags = HashMap::new();
        add_netherite_blocks(&mut tags);
        assert!(tags.is_empty());
        let own = DynamicTagEntry {
            id: NEEDS_NETHERITE.to_owned(),
            values: vec!["minecraft:sponge".to_owned()],
            replace: false,
        };
        tags.insert(own.id.clone(), own);
        add_netherite_blocks(&mut tags);
        let too_weak = |tool: &str, block| {
            let tag = format!("minecraft:incorrect_for_{tool}_tool");
            is_in_tag(Some(&tags), RegistryKey::Block, &tag, block)
        };
        assert!(too_weak("diamond", "sponge") && too_weak("wooden", "sponge"));
        assert!(!too_weak("netherite", "sponge") && !too_weak("diamond", "stone"));
        assert!(too_weak("wooden", "obsidian"));
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn worlds_see_the_tags_of_loaded_packs() -> Result<(), Box<dyn std::error::Error>> {
        use crate::entity::ai::test_support::{load_tag_pack, server};
        use pumpkin_data::{Block, dimension::Dimension};

        let folder = tempfile::tempdir()?;
        let server = server(&folder).await?;
        let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
        let axe = |block| world.has_live_tag(block, "#minecraft:mineable/axe");
        assert!(axe(&Block::OAK_LOG));
        assert!(!axe(&Block::STONE));

        load_tag_pack(&server, "block/oak_logs", &["minecraft:stone"])?;
        assert!(axe(&Block::OAK_LOG));
        assert!(axe(&Block::STONE));

        server.shutdown().await;
        Ok(())
    }
}
