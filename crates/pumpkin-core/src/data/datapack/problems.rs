//! Finds the files of a data pack that cannot be loaded.

use std::fs;
use std::path::Path;

use serde::de::IgnoredAny;

/// Every unreadable JSON file of a pack, each with its path and the reason. Broken JSON also names
/// the line.
pub(super) fn find_problems(pack: &Path) -> Vec<String> {
    let mut problems = Vec::new();
    for namespace in sorted_entries(&pack.join("data")) {
        for category in sorted_entries(&namespace) {
            if category.is_dir() && category.file_name().is_some_and(|name| name != "datapacks") {
                check_dir(pack, &category, &mut problems);
            }
        }
    }
    problems
}

fn sorted_entries(dir: &Path) -> Vec<std::path::PathBuf> {
    let mut paths: Vec<_> = fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .collect();
    paths.sort_unstable();
    paths
}

fn check_dir(pack: &Path, dir: &Path, problems: &mut Vec<String>) {
    for path in sorted_entries(dir) {
        if path.is_dir() {
            check_dir(pack, &path, problems);
        } else if path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("json"))
            && let Err(reason) = check_file(pack, &path)
        {
            problems.push(format!("{}: {reason}", path.display()));
        }
    }
}

fn check_file(pack: &Path, path: &Path) -> Result<(), String> {
    let json = super::read_json_file(path).map_err(|err| err.to_string())?;
    serde_json::from_str::<IgnoredAny>(&json).map_err(|err| err.to_string())?;
    let category = path
        .strip_prefix(pack.join("data"))
        .ok()
        .and_then(|path| path.iter().nth(1)?.to_str());
    match category {
        Some("tags") => super::tag_loader::check_tag(&json).map_err(|err| err.to_string()),
        Some("recipe" | "recipes")
            if super::recipe_loader::parse_recipe("", "", &json).is_none() =>
        {
            Err("unknown recipe type, or a field is missing or wrong".to_owned())
        }
        Some("loot_table" | "loot_tables")
            if super::loot_table_loader::parse_loot_table(&json).is_none() =>
        {
            Err("not a valid loot table".to_owned())
        }
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_broken_file_is_named_at_once() -> Result<(), Box<dyn std::error::Error>> {
        let pack = tempfile::tempdir()?;
        let write = |name: &str, json: &str| {
            let path = pack.path().join("data/test").join(name);
            fs::create_dir_all(path.parent().unwrap_or(pack.path()))?;
            fs::write(path, json)
        };
        write("predicate/broken.json", "{\n  \"condition\": \n}")?;
        write(
            "recipe/unknown.json",
            r#"{"type": "minecraft:no_such_type"}"#,
        )?;
        write("tags/item/wrong.json", r#"{"values": 5}"#)?;
        write("tags/item/good.json", r#"{"values": ["minecraft:stone"]}"#)?;

        let problems = find_problems(pack.path());
        assert_eq!(problems.len(), 3, "{problems:?}");
        assert!(problems[0].contains("broken.json: ") && problems[0].contains("line 3"));
        assert!(problems[1].contains("unknown.json: unknown recipe type"));
        assert!(problems[2].contains("wrong.json: ") && problems[2].contains("line 1"));
        Ok(())
    }

    #[test]
    fn vanilla_data_has_no_problems() {
        let pack = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/datapack");
        assert_eq!(find_problems(&pack), Vec::<String>::new());
    }
}
