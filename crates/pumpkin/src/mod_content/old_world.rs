//! Worlds of the modded 0.3.0 builds, which have no list of what mods added.
use super::blocks::{Properties, property, remember_blocks};
use super::remember;
use pumpkin_world::chunk::io::old_names::OldNames;
use std::collections::BTreeMap;
use std::fmt::Display;
use std::fs;
use std::path::Path;

/// Makes the list once, so that nothing becomes air when the world is converted.
pub fn remember_old_world(world: &Path) -> Result<(), String> {
    let list = world.join("mod_blocks.json");
    if !world.join(".pumpkin").join("format").is_file() || list.is_file() {
        return Ok(());
    }
    let failed = |error: &dyn Display| format!("an old world could not be read: {error}");
    let names = OldNames::read(world).map_err(|error| failed(&error))?;
    remember(&world.join("mod_items.txt"), &names.items).map_err(|error| failed(&error))?;
    let blocks = names.blocks.into_iter().map(|(name, properties)| {
        let properties = properties.into_iter().filter_map(|(key, values)| {
            let values = values.into_iter();
            let known: Vec<_> = values.filter(|it| property(&key, it).is_ok()).collect();
            (!known.is_empty()).then_some((key, known))
        });
        (name, properties.collect())
    });
    let blocks: BTreeMap<String, Properties> = blocks.collect();
    if blocks.is_empty() {
        return fs::write(list, "{}").map_err(|error| failed(&error));
    }
    let known = remember_blocks(&list, blocks);
    known.map(|_| ()).map_err(|error| failed(&error))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_old_world_gets_a_list_once() -> Result<(), Box<dyn std::error::Error>> {
        let world = tempfile::tempdir()?;
        let list = world.path().join("mod_blocks.json");
        remember_old_world(world.path())?;
        assert!(!list.exists(), "only worlds of the old builds need it");

        fs::create_dir(world.path().join(".pumpkin"))?;
        fs::write(world.path().join(".pumpkin").join("format"), "")?;
        remember_old_world(world.path())?;
        assert_eq!(fs::read_to_string(&list)?, "{}");
        Ok(())
    }
}
