use std::borrow::Cow;
use std::collections::HashMap;
use std::fs;
use std::path::Path;

use pumpkin_data::tag::{RegistryKey, get_tag_references, get_tag_values};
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

/// Whether `entry` is in `tag` (without `#`), counting the built-in values, the values packs
/// add and the tags nested in them.
pub(super) fn is_in_tag<S: std::hash::BuildHasher>(
    category_tags: Option<&HashMap<String, DynamicTagEntry, S>>,
    registry: RegistryKey,
    tag: &str,
    entry: &str,
) -> bool {
    let mut pending = vec![tag];
    let mut next = 0;
    while let Some(&tag) = pending.get(next) {
        next += 1;
        let full_tag = if tag.contains(':') {
            Cow::Borrowed(tag)
        } else {
            Cow::Owned(format!("minecraft:{tag}"))
        };
        let pack_tag = category_tags.and_then(|tags| tags.get(full_tag.as_ref()));
        // The built-in tags name other tags too, and a pack may have added to one of those.
        let built_in = if pack_tag.is_some_and(|tag| tag.replace) {
            &[]
        } else {
            get_tag_references(registry, &full_tag)
                .or_else(|| get_tag_values(registry, &full_tag))
                .unwrap_or_default()
        };
        let pack_values = pack_tag.into_iter().flat_map(|tag| &tag.values);
        for value in pack_values
            .map(String::as_str)
            .chain(built_in.iter().copied())
        {
            if let Some(nested) = value.strip_prefix('#') {
                if !pending.contains(&nested) {
                    pending.push(nested);
                }
            } else if strip_default_namespace(value) == strip_default_namespace(entry) {
                return true;
            }
        }
    }
    false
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

        assert!(axe("minecraft:stone"));
        assert!(axe("minecraft:oak_log"));
        assert!(!axe("minecraft:birch_log"));
        assert!(!axe("minecraft:dirt"));
        Ok(())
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
