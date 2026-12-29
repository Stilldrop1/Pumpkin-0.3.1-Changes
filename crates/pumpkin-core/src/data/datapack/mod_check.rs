//! Checks the data of mods before a reload uses any of it.
use super::{read_json_file, recipe_loader};
use crate::mods::ModPack;
use std::fs;
use std::path::Path;

/// The error names the first file that is wrong.
pub(super) fn check(packs: &[ModPack]) -> Result<(), String> {
    packs.iter().try_for_each(|pack| {
        let data = pack.root.join("data");
        check_folder(&data, &data).map_err(|error| format!("The mod {}: {error}", pack.id))
    })
}

fn check_folder(data: &Path, folder: &Path) -> Result<(), String> {
    let problem = |error: std::io::Error| format!("{}: {error}", folder.display());
    for entry in fs::read_dir(folder).map_err(problem)? {
        let path = entry.map_err(problem)?.path();
        if path.is_dir() {
            check_folder(data, &path)?;
        } else if path.extension().is_some_and(|end| end == "json") {
            check_file(data, &path).map_err(|error| format!("{}: {error}", path.display()))?;
        }
    }
    Ok(())
}

fn check_file(data: &Path, path: &Path) -> Result<(), String> {
    let text = read_json_file(path).map_err(|error| error.to_string())?;
    serde_json::from_str::<serde::de::IgnoredAny>(&text).map_err(|error| error.to_string())?;
    let inside = path.strip_prefix(data).unwrap_or(path);
    let parts: Vec<_> = inside.iter().filter_map(|part| part.to_str()).collect();
    if let [namespace, "recipe" | "recipes", name @ ..] = &parts[..]
        && recipe_loader::parse_recipe(namespace, &name.join("/"), &text).is_none()
    {
        return Err("this is not a recipe".to_owned());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn broken_files_of_mods_are_named() -> std::io::Result<()> {
        let folder = tempfile::tempdir()?;
        let recipes = folder.path().join("data/lamps/recipe");
        fs::create_dir_all(&recipes)?;
        let packs = [ModPack {
            id: "lamps".to_owned(),
            root: folder.path().to_owned(),
        }];
        let good = r#"{"type":"crafting_shapeless","ingredients":["minecraft:torch"],
            "result":{"id":"minecraft:lantern"}}"#;
        let file = recipes.join("lamp.json");
        fs::write(&file, good)?;
        assert_eq!(check(&packs), Ok(()));
        for broken in [&good[..30], "{}"] {
            fs::write(&file, broken)?;
            assert!(check(&packs).is_err_and(|error| error.contains("lamp.json")));
        }
        Ok(())
    }
}
