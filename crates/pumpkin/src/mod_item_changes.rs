//! Files of mods that give other default values to items of the game and of other mods, such as
//! `data/lamps/item_changes/torches.json`.
use crate::mod_content::read_components;
use crate::mod_workers::files;
use pumpkin_data::item::Item;
use pumpkin_data::item_changes;
use pumpkin_nbt::compound::NbtCompound;
use serde::Deserialize;
use std::fs;
use std::path::Path;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ChangeForm {
    /// The names of the items. Those of mods that are not there are left out.
    items: Vec<String>,
    /// Written as in the give command, such as `{max_stack_size:16}`.
    components: String,
}

/// A changed item, and the text and the values of the change.
type Change = (&'static Item, String, NbtCompound);

/// Reads the changes of all mods and makes them count. Clients have to hear of them.
pub fn publish<'a>(
    roots: impl Iterator<Item = &'a Path>,
) -> Result<Vec<(&'static Item, String)>, String> {
    let mut changes = Vec::new();
    for file in roots.flat_map(|root| files(root, "item_changes", "json")) {
        let found = read(&file).map_err(|error| format!("{}: {error}", file.display()))?;
        changes.extend(found);
    }
    let (values, texts): (Vec<_>, Vec<_>) = changes
        .into_iter()
        .map(|(item, text, components)| ((item, components), (item, text)))
        .unzip();
    if !values.is_empty() {
        item_changes::publish(&values)
            .map_err(|refusal| format!("the changed items were refused: {refusal:?}"))?;
    }
    Ok(texts)
}

fn read(file: &Path) -> Result<Vec<Change>, String> {
    let json = fs::read(file).map_err(|error| error.to_string())?;
    let form: ChangeForm = serde_json::from_slice(&json).map_err(|error| error.to_string())?;
    let components = read_components(&form.components)?;
    let mut changes = Vec::new();
    for name in &form.items {
        match Item::from_registry_key(name.strip_prefix("minecraft:").unwrap_or(name)) {
            Some(item) => changes.push((item, form.components.clone(), components.clone())),
            None if name.starts_with("minecraft:") || !name.contains(':') => {
                return Err(format!("there is no item {name}"));
            }
            None => {}
        }
    }
    Ok(changes)
}

#[cfg(test)]
mod tests {
    use super::publish;
    use pumpkin_data::item::Item;
    use pumpkin_data::item_stack::ItemStack;
    use std::fs;

    #[test]
    fn a_file_changes_items_of_the_game() {
        let root = tempfile::tempdir().unwrap();
        let folder = root.path().join("data/lamps/item_changes");
        fs::create_dir_all(&folder).unwrap();
        let write = |items: &str| {
            let json = format!(r#"{{"items": [{items}], "components": "{{max_stack_size:9}}"}}"#);
            fs::write(folder.join("discs.json"), json).unwrap();
            publish(std::iter::once(root.path()))
        };
        assert!(
            write(r#""minecraft:no_disc""#)
                .unwrap_err()
                .contains("no_disc")
        );
        let told = write(r#""minecraft:music_disc_wait", "other:disc""#).unwrap();
        assert_eq!(told.len(), 1);
        assert_eq!(told[0].0, &Item::MUSIC_DISC_WAIT);
        let disc = ItemStack::new(1, &Item::MUSIC_DISC_WAIT);
        assert_eq!(disc.get_max_stack_size(), 9);
    }
}
