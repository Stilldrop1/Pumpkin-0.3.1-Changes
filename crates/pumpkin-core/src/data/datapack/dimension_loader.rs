//! Dimensions that data packs and mods add, which use vanilla's file format.
use std::collections::HashMap;

use pumpkin_data::dimension::Dimension;
use pumpkin_data::material_rule::MaterialRule;
use pumpkin_data::noise_settings::NoiseSettings;
use pumpkin_data::pack_dimensions;
use pumpkin_world::world_info::{self, BiomeSource, Dimensions, Generator, GeneratorSettings};
use serde_json::Value;
use tracing::error;

use super::DatapackManager;
use crate::world::time::{ClockRules, publish_clock};

impl DatapackManager {
    /// The dimensions that vanilla does not have. How they generate goes to `generators`.
    ///
    /// Those with a number in `pumpkin:seed` get it as their own seed, in `seeds`.
    ///
    /// One with a wrong file is left out. Its folder in the world stays as it is.
    pub(crate) fn own_dimensions(
        &self,
        definitions: &mut HashMap<String, Value>,
        generators: &mut Dimensions,
        seeds: &mut HashMap<String, i64>,
    ) -> Vec<Dimension> {
        let mut names: Vec<String> = definitions.keys().cloned().collect();
        names.retain(|name| !name.starts_with("minecraft:"));
        names.sort_unstable();
        let mut own = Vec::new();
        for name in names {
            let Some(definition) = definitions.remove(&name) else {
                continue;
            };
            let seed = own_seed(&definition);
            match self.own_dimension(&name, definition) {
                Ok((dimension, form)) => {
                    if let Some(seed) = seed {
                        seeds.insert(name.clone(), seed);
                    }
                    own.push(dimension);
                    generators.insert(name, form);
                }
                Err(error) => error!("The dimension {name} is not loaded: {error}"),
            }
        }
        if !own.is_empty() && !pack_dimensions::publish(own.clone()) {
            error!("This process already runs a server with other dimensions of data packs");
            own.clear();
        }
        own
    }

    fn own_dimension(
        &self,
        name: &str,
        mut definition: Value,
    ) -> Result<(Dimension, world_info::Dimension), String> {
        if definition
            .pointer("/generator/biome_source/biomes")
            .is_some()
        {
            return Err("a list of biomes can not be used yet, only a preset or one biome".into());
        }
        let clock = take_clock(&mut definition)?;
        let mut form: world_info::Dimension =
            serde_json::from_value(definition).map_err(|error| error.to_string())?;
        if !form.dimension_type.contains(':') {
            form.dimension_type.insert_str(0, "minecraft:");
        }
        check(&form.generator)?;
        let kind = self.dimension_of_type(&form.dimension_type)?;
        publish_clock(name, clock);
        let dimension = Dimension {
            minecraft_name: Box::leak(name.to_owned().into_boxed_str()),
            ..kind
        };
        Ok((dimension, form))
    }
}

fn take_clock(definition: &mut Value) -> Result<ClockRules, String> {
    let clock = definition
        .as_object_mut()
        .and_then(|definition| definition.remove("pumpkin:clock"));
    let rules = clock.map(serde_json::from_value).transpose();
    rules
        .map(Option::unwrap_or_default)
        .map_err(|error| format!("the clock is wrong: {error}"))
}

fn own_seed(definition: &Value) -> Option<i64> {
    definition.get("pumpkin:seed")?.as_i64()
}

/// Whether the world can really generate like this, instead of like something else.
fn check(generator: &Generator) -> Result<(), String> {
    match generator.generator_type.as_str() {
        "minecraft:flat" => {
            let settings = generator.settings.as_ref();
            let settings = settings.and_then(GeneratorSettings::as_flat_settings);
            settings.map(drop).ok_or("expected flat settings")?;
        }
        "minecraft:noise" => {
            let Some(GeneratorSettings::Reference(name)) = &generator.settings else {
                return Err("expected the name of noise settings of vanilla".into());
            };
            if NoiseSettings::from_name(name).is_none() || MaterialRule::from_name(name).is_none() {
                return Err(format!("there are no noise settings {name} in vanilla"));
            }
            match &generator.biome_source {
                Some(BiomeSource::Fixed { .. } | BiomeSource::WithPreset { .. }) => {}
                Some(BiomeSource::Simple { biome_type }) if biome_type == "minecraft:the_end" => {}
                _ => return Err("expected a preset of biomes or one biome".into()),
            }
        }
        other => return Err(format!("there is no generator {other}")),
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_generators_that_exist_are_used() {
        let checked = |json: Value| check(&serde_json::from_value(json).unwrap());
        let biomes =
            serde_json::json!({"type": "minecraft:multi_noise", "preset": "minecraft:nether"});
        let noise = |settings: &str, biomes: &Value| {
            checked(serde_json::json!({
                "type": "minecraft:noise", "settings": settings, "biome_source": biomes
            }))
        };
        assert_eq!(noise("minecraft:nether", &biomes), Ok(()));
        assert!(noise("kit:own", &biomes).is_err());
        let checkerboard = serde_json::json!({"type": "minecraft:checkerboard"});
        assert!(noise("minecraft:nether", &checkerboard).is_err());
        assert!(checked(serde_json::json!({"type": "kit:generator"})).is_err());
    }

    #[test]
    fn a_dimension_says_what_its_clock_ignores() {
        let mut definition = serde_json::json!({
            "type": "kit:low", "pumpkin:clock": {"ignores_pause": true}
        });
        let rules = take_clock(&mut definition).unwrap();
        assert!(rules.ignores_pause && !rules.ignores_time_rule);
        assert_eq!(definition, serde_json::json!({"type": "kit:low"}));
        assert_eq!(take_clock(&mut definition), Ok(ClockRules::default()));
        let mut wrong = serde_json::json!({"pumpkin:clock": {"speed": 2}});
        assert!(take_clock(&mut wrong).is_err());
    }

    #[test]
    fn a_dimension_can_have_its_own_seed() {
        assert_eq!(
            own_seed(&serde_json::json!({ "pumpkin:seed": -7 })),
            Some(-7)
        );
        assert_eq!(own_seed(&serde_json::json!({ "pumpkin:seed": "x" })), None);
        assert_eq!(own_seed(&serde_json::json!({})), None);
    }
}
