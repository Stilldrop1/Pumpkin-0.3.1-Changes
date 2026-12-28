//! Reads biomes of data packs and mods, which use vanilla's file format.
//!
//! Vanilla chooses where biomes generate in the file of the dimension. To add one without
//! replacing that file, a biome can have `pumpkin:generation` with the biomes it generates
//! over, and the part of them that it takes.
use std::collections::{BTreeMap, HashMap};
use std::path::Path;

use pumpkin_data::biome::{Biome, SpawnCosts, SpawnGroups, Spawner};
use pumpkin_data::carver::{self, CarverConfig};
use pumpkin_data::environment_attribute::EnvironmentAttribute;
use pumpkin_data::pack_biomes;
use pumpkin_data::placed_feature::PlacedFeature;
use pumpkin_data::tag::RegistryKey;
use pumpkin_util::biome::{TemperatureModifier, Weather};
use serde::Deserialize;
use serde_json::Value;
use tracing::{error, warn};

use super::dynamic_registry_loader::load_registry_dir_recursive;
use super::tag_loader::{self, DynamicTagEntry};

type Read<T> = Result<T, String>;
type Tags = HashMap<String, HashMap<String, DynamicTagEntry>>;

/// The files about world generation, by name. Always in the same order, because it decides which
/// biome gets a place that two want.
#[derive(Default)]
pub(super) struct WorldgenFiles {
    biomes: BTreeMap<String, Value>,
}

fn load(namespace: &str, folder: &Path, files: &mut BTreeMap<String, Value>) {
    load_registry_dir_recursive(namespace, folder, folder, &mut |name, json| {
        files.insert(name, json);
    });
}

impl WorldgenFiles {
    /// Reads the files of one namespace of a pack.
    pub fn load(&mut self, namespace: &str, path: &Path) {
        load(namespace, &path.join("worldgen/biome"), &mut self.biomes);
    }

    /// Makes the world generate and act as the files say. `numbers` has the number of every biome.
    pub fn publish(self, tags: &Tags, numbers: &HashMap<String, u16>) {
        let reader = Reader { tags, numbers };
        let mut biomes = Vec::new();
        for (name, json) in self.biomes {
            match reader.read(&name, json) {
                Ok(biome) => biomes.push(biome),
                Err(error) => error!("The biome {name} does not generate: {error}"),
            }
        }
        if !biomes.is_empty() && !pack_biomes::publish(biomes) {
            warn!("Biomes of data packs only change when the server restarts");
        }
    }
}

/// A name, a tag with `#`, or a list of these.
#[derive(Deserialize)]
#[serde(untagged)]
enum Names {
    One(String),
    Many(Vec<String>),
}

impl Default for Names {
    fn default() -> Self {
        Self::Many(Vec::new())
    }
}

impl Names {
    fn list(&self) -> &[String] {
        match self {
            Self::One(name) => std::slice::from_ref(name),
            Self::Many(names) => names,
        }
    }
}

#[derive(Deserialize)]
struct BiomeForm {
    has_precipitation: bool,
    temperature: f32,
    downfall: f32,
    #[serde(default)]
    temperature_modifier: Modifier,
    #[serde(default)]
    carvers: Names,
    #[serde(default)]
    features: Vec<Names>,
    #[serde(default)]
    attributes: BTreeMap<String, Value>,
    #[serde(rename = "pumpkin:generation")]
    generation: Option<GenerationForm>,
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Modifier {
    #[default]
    None,
    Frozen,
}

#[derive(Deserialize)]
struct GenerationForm {
    over: Names,
    chance: f32,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct SpawnsForm {
    spawns_by_category: BTreeMap<String, Vec<SpawnerForm>>,
    spawn_costs: BTreeMap<String, CostForm>,
}

#[derive(Deserialize)]
struct SpawnerForm {
    r#type: String,
    count: CountForm,
    weight: i32,
}

#[derive(Clone, Copy, Deserialize)]
#[serde(untagged)]
enum CountForm {
    Same(i32),
    Between {
        min_inclusive: i32,
        max_inclusive: i32,
    },
}

#[derive(Deserialize)]
struct CostForm {
    energy_budget: f64,
    charge: f64,
}

fn keep<T>(values: Vec<T>) -> &'static [T] {
    Box::leak(values.into_boxed_slice())
}

fn plain(name: &str) -> &str {
    name.strip_prefix("minecraft:").unwrap_or(name)
}

fn known<T>(kind: &str, name: &str, found: Option<T>) -> Read<T> {
    found.ok_or_else(|| format!("there is no {kind} {name}"))
}

fn carver(name: &str) -> Read<&'static CarverConfig> {
    Ok(match plain(name) {
        "canyon" => &carver::CANYON,
        "cave" => &carver::CAVE,
        "cave_extra_underground" => &carver::CAVE_EXTRA_UNDERGROUND,
        "nether_cave" => &carver::NETHER_CAVE,
        _ => return Err(format!("there is no carver {name}")),
    })
}

/// The value of an attribute, which can be inside of a modifier.
fn argument(value: &Value) -> &Value {
    value.get("argument").unwrap_or(value)
}

fn spawners(forms: Option<Vec<SpawnerForm>>) -> &'static [Spawner] {
    let forms = forms.into_iter().flatten().map(|form| {
        let (min_count, max_count) = match form.count {
            CountForm::Same(count) => (count, count),
            CountForm::Between {
                min_inclusive,
                max_inclusive,
            } => (min_inclusive, max_inclusive),
        };
        Spawner {
            r#type: Box::leak(form.r#type.into_boxed_str()),
            min_count,
            max_count,
            weight: form.weight,
        }
    });
    keep(forms.collect())
}

/// Reads the biomes of one load of the data packs.
struct Reader<'a> {
    tags: &'a Tags,
    /// The number of every biome, also of those that are not read yet.
    numbers: &'a HashMap<String, u16>,
}

impl Reader<'_> {
    fn number(&self, name: &str) -> Option<u8> {
        let number = self.numbers.get(plain(name))?;
        u8::try_from(*number).ok()
    }

    /// The biome, the numbers of those it generates over, and the part of them it takes.
    fn read(&self, name: &str, json: Value) -> Read<(Biome, Vec<u8>, f32)> {
        let form: BiomeForm = serde_json::from_value(json).map_err(|error| error.to_string())?;
        let id = self.number(name).ok_or("there are too many biomes")?;
        let vanilla = Biome::from_name(plain(name));
        let attribute = |name: &str| {
            let value = form.attributes.get(name);
            let value = value.or_else(|| form.attributes.get(plain(name)));
            value.map(argument)
        };
        let spawns: SpawnsForm = attribute("minecraft:gameplay/natural_mob_spawns")
            .map(SpawnsForm::deserialize)
            .transpose()
            .map_err(|error| format!("natural_mob_spawns: {error}"))?
            .unwrap_or_default();
        let probability = attribute("minecraft:gameplay/creature_world_gen_spawn_probability");
        let switches = form.attributes.iter().filter_map(|(name, value)| {
            let attribute = EnvironmentAttribute::from_name(plain(name))?;
            Some((attribute, argument(value).as_bool()?))
        });
        let carvers = form.carvers.list().iter().map(|name| carver(name));
        let step = |names: &Names| {
            let features = names.list().iter();
            let features =
                features.map(|name| known("placed feature", name, PlacedFeature::from_name(name)));
            features.collect::<Read<Vec<_>>>().map(keep)
        };
        let features = form.features.iter().map(step).collect::<Read<Vec<_>>>()?;
        let (over, chance) = match &form.generation {
            Some(generation) => (self.biomes(&generation.over)?, generation.chance),
            None => (Vec::new(), 0.0),
        };
        if !(0.0..=1.0).contains(&chance) {
            return Err("the chance goes from 0 to 1".into());
        }
        let biome = Biome {
            id,
            registry_id: Box::leak(plain(name).to_owned().into_boxed_str()),
            // Bedrock clients see plains.
            be_network_id: vanilla.map_or(Biome::PLAINS.be_network_id, |own| own.be_network_id),
            boolean_attributes: keep(switches.collect()),
            weather: Weather::new(
                form.has_precipitation,
                form.temperature,
                match form.temperature_modifier {
                    Modifier::None => TemperatureModifier::None,
                    Modifier::Frozen => TemperatureModifier::Frozen,
                },
                form.downfall,
            ),
            carvers: keep(carvers.collect::<Read<_>>()?),
            features: keep(features),
            creature_spawn_probability: probability
                .and_then(Value::as_f64)
                .map_or(0.1, |probability| probability as f32),
            spawners: groups(spawns.spawns_by_category)?,
            spawn_costs: costs(spawns.spawn_costs),
        };
        Ok((biome, over, chance))
    }

    fn biomes(&self, names: &Names) -> Read<Vec<u8>> {
        let mut found = Vec::new();
        let mut add = |name: &str| known("biome", name, self.number(name)).map(|id| found.push(id));
        for name in names.list() {
            if let Some(tag) = name.strip_prefix('#') {
                let pack = self
                    .tags
                    .get(RegistryKey::WorldgenBiome.identifier_string());
                for name in tag_loader::values(pack, RegistryKey::WorldgenBiome, tag) {
                    add(&name)?;
                }
            } else {
                add(name)?;
            }
        }
        Ok(found)
    }
}

fn groups(mut forms: BTreeMap<String, Vec<SpawnerForm>>) -> Read<SpawnGroups> {
    let mut group = |name: &str| spawners(forms.remove(name));
    let groups = SpawnGroups {
        monster: group("monster"),
        ambient: group("ambient"),
        axolotls: group("axolotls"),
        creature: group("creature"),
        misc: group("misc"),
        underground_water_creature: group("underground_water_creature"),
        water_ambient: group("water_ambient"),
        water_creature: group("water_creature"),
    };
    forms.keys().next().map_or(Ok(groups), |name| {
        Err(format!("there is no kind of mob {name}"))
    })
}

fn costs(forms: BTreeMap<String, CostForm>) -> &'static [(&'static str, SpawnCosts)] {
    let costs = forms.into_iter().map(|(name, cost)| {
        let name: &'static str = Box::leak(plain(&name).to_owned().into_boxed_str());
        let cost = SpawnCosts {
            energy_budget: cost.energy_budget,
            charge: cost.charge,
        };
        (name, cost)
    });
    keep(costs.collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn numbers() -> HashMap<String, u16> {
        let names = Biome::ALL.iter().map(|biome| biome.registry_id.to_owned());
        let names = names.chain(["kit:own".to_owned()]);
        names.zip(0..).collect()
    }

    #[test]
    #[cfg_attr(target_os = "android", ignore = "the emulator has no source tree")]
    fn the_files_of_vanilla_give_the_built_in_biomes() {
        let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../assets/datapack/data/minecraft/worldgen/biome");
        let (tags, numbers) = (HashMap::new(), numbers());
        let reader = Reader {
            tags: &tags,
            numbers: &numbers,
        };
        for vanilla in Biome::ALL {
            let file = folder.join(format!("{}.json", vanilla.registry_id));
            let json = std::fs::read_to_string(file).unwrap();
            let json = serde_json::from_str(&json).unwrap();
            let (biome, over, _) = reader.read(vanilla.registry_id, json).unwrap();
            assert_eq!(format!("{biome:?}"), format!("{vanilla:?}"));
            assert!(over.is_empty());
        }
    }

    #[test]
    fn a_biome_says_what_it_generates_over() {
        let (tags, numbers) = (HashMap::new(), numbers());
        let reader = Reader {
            tags: &tags,
            numbers: &numbers,
        };
        let read = |over: &str| {
            let json = serde_json::json!({
                "has_precipitation": true, "temperature": 0.5, "downfall": 0.5,
                "features": [["minecraft:lake_lava_underground"]],
                "pumpkin:generation": {"over": over, "chance": 0.25}
            });
            reader.read("kit:own", json)
        };
        let (biome, over, chance) = read("minecraft:plains").unwrap();
        assert_eq!(usize::from(biome.id), Biome::ALL.len());
        assert_eq!((biome.full_name().as_str(), chance), ("kit:own", 0.25));
        assert_eq!(over, [Biome::PLAINS.id]);
        let (_, rivers, _) = read("#minecraft:is_river").unwrap();
        assert!(rivers.contains(&Biome::FROZEN_RIVER.id));
        assert!(read("kit:none").unwrap_err().contains("kit:none"));
    }
}
