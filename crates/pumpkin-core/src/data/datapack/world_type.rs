//! The types of new worlds, in `data/<namespace>/worldgen/world_preset/<name>.json` of a pack.
use pumpkin_util::world_seed::Seed;
use pumpkin_world::world_info::{WorldGenSettings, WorldInfoError, WorldPreset};
use serde_json::Value;
use std::path::PathBuf;

const SETTINGS: &str = "pumpkin:settings";

/// Something that can be chosen for a world of this type.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Setting {
    name: String,
    /// The JSON pointer to the value in the file.
    place: String,
    min: Option<f64>,
    max: Option<f64>,
    #[serde(default)]
    choices: Vec<Value>,
}

impl Setting {
    /// Puts the value in its place, if it is one of those that are allowed.
    fn choose(&self, file: &mut Value, text: &str) -> Result<(), String> {
        let place = file
            .pointer_mut(&self.place)
            .ok_or_else(|| format!("'{}' has no value at {}", self.name, self.place))?;
        let chosen = if place.is_string() {
            Value::from(text)
        } else {
            serde_json::from_str(text).unwrap_or_else(|_| Value::from(text))
        };
        let same_kind = std::mem::discriminant(place) == std::mem::discriminant(&chosen);
        let in_range = chosen.as_f64().is_none_or(|number| {
            self.min.is_none_or(|min| number >= min) && self.max.is_none_or(|max| number <= max)
        });
        let listed = self.choices.is_empty() || self.choices.contains(&chosen);
        if !(same_kind && in_range && listed) {
            return Err(format!("'{}' can not be {text}", self.name));
        }
        *place = chosen;
        Ok(())
    }
}

/// How a new world of this type is made. The packs are asked before the game, the last one first.
///
/// `chosen` has entries like `height=8` for the settings that the file of a pack lists.
pub fn world_type(
    packs: &[PathBuf],
    name: &str,
    chosen: &[String],
    seed: Seed,
) -> Result<WorldGenSettings, WorldInfoError> {
    let wrong = |reason: String| {
        WorldInfoError::DeserializationError(format!("The world type '{name}': {reason}"))
    };
    let (namespace, path) = name.split_once(':').unwrap_or(("minecraft", name));
    let plain = |text: &str| {
        let mut parts = text.split('/');
        parts.all(|part| !part.is_empty() && !part.contains(['.', '\\', ':']))
    };
    if !plain(namespace) || !plain(path) {
        return Err(wrong("this is no name".to_owned()));
    }
    let file = format!("data/{namespace}/worldgen/world_preset/{path}.json");
    let own = packs.iter().rev().map(|pack| pack.join(&file));
    let Some(own) = own.into_iter().find(|path| path.is_file()) else {
        if let Some(entry) = chosen.first() {
            return Err(wrong(format!("it has no settings, but got '{entry}'")));
        }
        return WorldGenSettings::from_preset_name(name, seed)
            .ok_or_else(|| wrong("no pack and no mod has it".to_owned()));
    };
    let mut json: Value = super::read_json_file(own)
        .map_err(|error| error.to_string())
        .and_then(|text| serde_json::from_str(&text).map_err(|error| error.to_string()))
        .map_err(wrong)?;
    let settings = json
        .get(SETTINGS)
        .cloned()
        .unwrap_or_else(|| Value::Array(Vec::new()));
    let settings: Vec<Setting> =
        serde_json::from_value(settings).map_err(|error| wrong(error.to_string()))?;
    for entry in chosen {
        let (key, value) = entry
            .split_once('=')
            .ok_or_else(|| wrong(format!("'{entry}' should be like name=value")))?;
        let setting = settings
            .iter()
            .find(|setting| setting.name == key.trim())
            .ok_or_else(|| wrong(format!("it has no setting '{key}'")))?;
        setting.choose(&mut json, value.trim()).map_err(wrong)?;
    }
    let preset: WorldPreset =
        serde_json::from_value(json).map_err(|error| wrong(error.to_string()))?;
    if !preset.dimensions.contains_key("minecraft:overworld") {
        return Err(wrong("it has no minecraft:overworld".to_owned()));
    }
    Ok(WorldGenSettings::from_preset(&preset, seed))
}

#[cfg(test)]
mod tests {
    use super::*;
    use pumpkin_world::world_info::GeneratorSettings;

    const FILE: &str = r#"{
        "pumpkin:settings": [
            {"name": "height", "place": "/dimensions/minecraft:overworld/generator/settings/layers/0/height", "min": 1, "max": 64},
            {"name": "biome", "place": "/dimensions/minecraft:overworld/generator/settings/biome", "choices": ["minecraft:plains", "minecraft:desert"]}
        ],
        "dimensions": {"minecraft:overworld": {"type": "minecraft:overworld", "generator": {
            "type": "minecraft:flat",
            "settings": {"biome": "minecraft:plains", "layers": [{"block": "minecraft:glass", "height": 3}]}
        }}}
    }"#;

    #[test]
    fn a_new_world_has_the_type_and_the_settings_that_were_chosen() -> std::io::Result<()> {
        let folder = tempfile::tempdir()?;
        let path = folder.path().join("data/lamps/worldgen/world_preset");
        std::fs::create_dir_all(&path)?;
        std::fs::write(path.join("glass.json"), FILE)?;
        let packs = [folder.path().to_owned()];
        let make = |name: &str, chosen: &[&str]| {
            let chosen: Vec<String> = chosen.iter().map(ToString::to_string).collect();
            world_type(&packs, name, &chosen, Seed(5)).ok()
        };
        let world = make("lamps:glass", &["height=8", "biome=minecraft:desert"]);
        let world = world.ok_or(std::io::ErrorKind::NotFound)?;
        assert_eq!(world.seed, 5);
        let generator = &world.dimensions["minecraft:overworld"].generator;
        let flat = generator
            .settings
            .as_ref()
            .and_then(GeneratorSettings::as_flat_settings);
        let flat = flat.ok_or(std::io::ErrorKind::NotFound)?;
        assert_eq!(
            (flat.layers[0].height, &*flat.biome),
            (8, "minecraft:desert")
        );

        assert!(make("flat", &[]).is_some());
        for (name, chosen) in [
            ("lamps:glass", "height=65"),
            ("lamps:glass", "height=high"),
            ("lamps:glass", "biome=minecraft:river"),
            ("lamps:glass", "color=red"),
            ("flat", "height=8"),
        ] {
            assert!(make(name, &[chosen]).is_none(), "{chosen}");
        }
        assert!(make("lamps:other", &[]).is_none());
        assert!(make("lamps:../glass", &[]).is_none());
        Ok(())
    }
}
