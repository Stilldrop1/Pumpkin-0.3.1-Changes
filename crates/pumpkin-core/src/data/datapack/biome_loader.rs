//! Reads biomes of data packs and mods, which use vanilla's file format.
//!
//! Vanilla chooses where biomes generate in the file of the dimension. To add one without
//! replacing that file, a biome can have `pumpkin:generation` with the biomes it generates
//! over, and the part of them that it takes.
//!
//! Files in `pumpkin/biome_features` add features to biomes, also to those of others. Then those
//! in `pumpkin/biome_changes` take features away, add or take away carvers and spawns, and change
//! the climate, the colors and the attributes, such as music.
use std::collections::{BTreeMap, HashMap};
use std::path::Path;

use pumpkin_data::biome::{Biome, SpawnCosts, SpawnGroups, Spawner};
use pumpkin_data::carver::{self, CarverConfig};
use pumpkin_data::entity::{EntityType, MobCategory};
use pumpkin_data::environment_attribute::EnvironmentAttribute;
use pumpkin_data::mod_entities;
use pumpkin_data::pack_biomes;
use pumpkin_data::pack_structures;
use pumpkin_data::placed_feature::PlacedFeature;
use pumpkin_data::registry::RegistryEntryData;
use pumpkin_data::structures::{BoundingBoxType, SpawnOverride, Structure, StructureKeys};
use pumpkin_data::tag::RegistryKey;
use pumpkin_nbt::Nbt;
use pumpkin_nbt::compound::NbtCompound;
use pumpkin_nbt::deserializer::NbtReadHelperJava;
use pumpkin_util::biome::{TemperatureModifier, Weather};
use pumpkin_world::generation::feature::pack_features;
use serde::Deserialize;
use serde_json::Value;
use tracing::{error, warn};

use super::carver_loader;
use super::dynamic_registry_loader::{json_to_nbt_tag, load_registry_dir_recursive};
use super::dynamic_registry_manager::DynamicRegistryManager;
use super::structure_files;
use super::tag_loader::{self, DynamicTagEntry};

pub(super) type Read<T> = Result<T, String>;
type Tags = HashMap<String, HashMap<String, DynamicTagEntry>>;

/// The files about world generation, by name. Always in the same order, because it decides which
/// biome gets a place that two want.
#[derive(Default)]
pub(super) struct WorldgenFiles {
    biomes: BTreeMap<String, Value>,
    /// What to add to biomes.
    additions: BTreeMap<String, Value>,
    changes: BTreeMap<String, Value>,
    structures: BTreeMap<String, Value>,
    own_structures: BTreeMap<String, Value>,
    structure_sets: BTreeMap<String, Value>,
    features: pack_features::Files,
    carvers: BTreeMap<String, Value>,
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
        let additions = path.join("pumpkin/biome_features");
        load(namespace, &additions, &mut self.additions);
        let changes = path.join("pumpkin/biome_changes");
        load(namespace, &changes, &mut self.changes);
        let structures = path.join("pumpkin/structure_spawns");
        load(namespace, &structures, &mut self.structures);
        let own = path.join("worldgen/structure");
        load(namespace, &own, &mut self.own_structures);
        let sets = path.join("worldgen/structure_set");
        load(namespace, &sets, &mut self.structure_sets);
        for folder in ["worldgen/configured_carver", "worldgen/carver"] {
            load(namespace, &path.join(folder), &mut self.carvers);
        }
        let features = &mut self.features;
        let placed = path.join("worldgen/placed_feature");
        load(namespace, &placed, &mut features.placed);
        let providers = path.join("worldgen/block_state_provider");
        load(namespace, &providers, &mut features.providers);
        for folder in ["worldgen/configured_feature", "worldgen/feature"] {
            load(namespace, &path.join(folder), &mut features.configured);
        }
    }

    /// Changes how clients see the biomes. Files that are wrong are named by [`Self::publish`].
    pub fn change_looks(
        &self,
        tags: &Tags,
        biomes: &mut HashMap<String, RegistryEntryData>,
        vanilla: &DynamicRegistryManager,
    ) {
        for json in self.changes.values() {
            let Ok(form) = ChangeForm::deserialize(json) else {
                continue;
            };
            for name in names_with_tags(tags, &form.biomes) {
                let entry_id = full(&name);
                let own = biomes
                    .get(&entry_id)
                    .and_then(|biome| biome.data.as_deref());
                let old =
                    own.or_else(|| vanilla.vanilla_data("minecraft:worldgen/biome", &entry_id));
                if let Some(data) = old.and_then(|old| form.looks.apply(old)) {
                    let data = Some(data);
                    biomes.insert(entry_id.clone(), RegistryEntryData { entry_id, data });
                }
            }
        }
    }

    /// Makes the world generate and act as the files say. `numbers` has the number of every biome.
    pub fn publish(self, tags: &Tags, numbers: &HashMap<String, u16>) {
        // The biomes name features.
        if !self.features.placed.is_empty() || !self.features.configured.is_empty() {
            for error in pack_features::publish(&self.features) {
                error!("Features of data packs: {error}");
            }
        }
        let mut carvers = HashMap::new();
        for (name, json) in self.carvers {
            match carver_loader::read(json) {
                Ok(carver) => {
                    carvers.insert(plain(&name).to_owned(), &*Box::leak(Box::new(carver)));
                }
                Err(error) => error!("The carver {name} is not used: {error}"),
            }
        }
        let reader = Reader {
            tags,
            numbers,
            carvers,
        };
        let mut biomes = Vec::new();
        for (name, json) in self.biomes {
            match reader.read(&name, json) {
                Ok(biome) => biomes.push(biome),
                Err(error) => error!("The biome {name} does not generate: {error}"),
            }
        }
        for (name, json) in self.additions {
            if let Err(error) = reader.add_features(&mut biomes, json) {
                error!("{name} adds no features: {error}");
            }
        }
        let mut whole_spawns = Vec::new();
        for (name, json) in self.changes {
            if let Err(error) = reader.change(&mut biomes, &mut whole_spawns, json) {
                error!("{name} changes no biomes: {error}");
            }
        }
        if (!self.own_structures.is_empty() || !self.structure_sets.is_empty())
            && !pack_structures::publish(structure_files::read(
                &reader,
                self.own_structures,
                self.structure_sets,
            ))
        {
            warn!("Structures of data packs only change when the server restarts");
        }
        let mut changed = HashMap::new();
        for (name, json) in self.structures {
            if let Err(error) = reader.change_structures(&mut changed, json) {
                error!("{name} changes no structures: {error}");
            }
        }
        pack_structures::replace(changed);
        if biomes.is_empty() {
            return;
        }
        if pack_biomes::publish(biomes) {
            pack_biomes::publish_whole_spawns(whole_spawns);
        } else {
            warn!("Biomes of data packs only change when the server restarts");
        }
    }
}

/// A name, a tag with `#`, or a list of these.
#[derive(Deserialize)]
#[serde(untagged)]
pub(super) enum Names {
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

#[derive(Clone, Copy, Default, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Modifier {
    #[default]
    None,
    Frozen,
}

impl From<Modifier> for TemperatureModifier {
    fn from(modifier: Modifier) -> Self {
        match modifier {
            Modifier::None => Self::None,
            Modifier::Frozen => Self::Frozen,
        }
    }
}

#[derive(Deserialize)]
struct GenerationForm {
    over: Names,
    chance: f32,
}

#[derive(Deserialize)]
struct AdditionForm {
    biomes: Names,
    step: String,
    features: Names,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ChangeForm {
    biomes: Names,
    #[serde(default)]
    remove_features: Names,
    #[serde(default)]
    add_carvers: Names,
    #[serde(default)]
    remove_carvers: Names,
    /// By the category of the mobs, such as `monster`.
    #[serde(default)]
    add_spawns: BTreeMap<String, Vec<SpawnerForm>>,
    #[serde(default)]
    remove_spawns: Names,
    #[serde(default)]
    spawn_costs: BTreeMap<String, CostForm>,
    #[serde(default)]
    remove_spawn_costs: Names,
    #[serde(flatten)]
    looks: Looks,
}

/// The parts of a biome that clients use too, with the names of vanilla.
#[derive(Default, Deserialize)]
#[serde(default)]
struct Looks {
    has_precipitation: Option<bool>,
    temperature: Option<f32>,
    temperature_modifier: Option<Modifier>,
    downfall: Option<f32>,
    /// Colors, by name.
    effects: BTreeMap<String, Value>,
    attributes: BTreeMap<String, Value>,
    /// These are taken away before others are added.
    remove_attributes: Vec<String>,
}

/// Mobs have fields of their own in these files.
const SPAWNS: &str = "gameplay/natural_mob_spawns";

fn full(name: &str) -> String {
    if name.contains(':') {
        name.to_owned()
    } else {
        format!("minecraft:{name}")
    }
}

impl Looks {
    fn check(&self) -> Read<()> {
        let mut names = self.attributes.keys().chain(&self.remove_attributes);
        if names.any(|name| plain(name) == SPAWNS) {
            return Err(format!(
                "{SPAWNS} is changed with add_spawns and remove_spawns"
            ));
        }
        Ok(())
    }

    /// Changes a biome as clients get it. Without a change there is nothing.
    fn apply(&self, biome: &[u8]) -> Option<Box<[u8]>> {
        self.check().ok()?;
        let mut reader = NbtReadHelperJava::new(std::io::Cursor::new(biome));
        let old = Nbt::read_unnamed(&mut reader).ok()?.root_tag;
        let mut new = old.clone();
        if let Some(rains) = self.has_precipitation {
            new.put_bool("has_precipitation", rains);
        }
        if let Some(temperature) = self.temperature {
            new.put_float("temperature", temperature);
        }
        if let Some(modifier) = self.temperature_modifier {
            let name = match modifier {
                Modifier::None => "none",
                Modifier::Frozen => "frozen",
            };
            new.put_string("temperature_modifier", name.to_owned());
        }
        if let Some(downfall) = self.downfall {
            new.put_float("downfall", downfall);
        }
        let part = |name| old.get_compound(name).cloned().unwrap_or_default();
        let mut effects = part("effects");
        for (name, value) in &self.effects {
            effects.put(name, json_to_nbt_tag(value));
        }
        new.put_compound("effects", effects);
        let mut attributes = NbtCompound::new();
        for (name, value) in &part("attributes").child_tags {
            let mut removed = self.remove_attributes.iter();
            if !removed.any(|removed| plain(removed) == plain(name)) {
                attributes.put(name, value.clone());
            }
        }
        for (name, value) in &self.attributes {
            attributes.put(&full(name), json_to_nbt_tag(value));
        }
        new.put_compound("attributes", attributes);
        (new != old).then(|| Nbt::from(new).write_unnamed().to_vec().into_boxed_slice())
    }

    fn change(&self, biome: &mut Biome) {
        biome.weather.change(
            self.has_precipitation,
            self.temperature,
            self.temperature_modifier.map(Into::into),
            self.downfall,
        );
        let removed = |name: &str| self.remove_attributes.iter().any(|own| plain(own) == name);
        let named = |name: &str| {
            let mut all = self.attributes.iter();
            let found = all.find(|(own, _)| plain(own) == name);
            found.map(|(_, value)| argument(value))
        };
        let probability = "gameplay/creature_world_gen_spawn_probability";
        if removed(probability) {
            biome.creature_spawn_probability = 0.1;
        }
        if let Some(value) = named(probability).and_then(Value::as_f64) {
            biome.creature_spawn_probability = value as f32;
        }
        let new = self.attributes.iter().filter_map(|(name, value)| {
            let attribute = EnvironmentAttribute::from_name(plain(name))?;
            Some((attribute, argument(value).as_bool()?))
        });
        let mut switches: Vec<_> = new.collect();
        for (attribute, value) in biome.boolean_attributes {
            let gone =
                |name: &String| EnvironmentAttribute::from_name(plain(name)) == Some(*attribute);
            let replaced = switches.iter().any(|(new, _)| new == attribute);
            if !replaced && !self.remove_attributes.iter().any(gone) {
                switches.push((*attribute, *value));
            }
        }
        biome.boolean_attributes = keep(switches);
    }
}

/// The names in a list, with those of its tags.
fn names_with_tags(tags: &Tags, names: &Names) -> Vec<String> {
    let mut found = Vec::new();
    for name in names.list() {
        if let Some(tag) = name.strip_prefix('#') {
            let pack = tags.get(RegistryKey::WorldgenBiome.identifier_string());
            found.extend(tag_loader::values(pack, RegistryKey::WorldgenBiome, tag));
        } else {
            found.push(name.clone());
        }
    }
    found
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct StructureForm {
    structures: Names,
    /// The categories that lose all their spawns first.
    #[serde(default)]
    clear: Names,
    #[serde(default)]
    add_spawns: BTreeMap<String, Vec<SpawnerForm>>,
    #[serde(default)]
    remove_spawns: Names,
}

/// The steps of generation, in order.
pub(super) const STEPS: [&str; 11] = [
    "raw_generation",
    "lakes",
    "local_modifications",
    "underground_structures",
    "surface_structures",
    "strongholds",
    "underground_ores",
    "underground_decoration",
    "fluid_springs",
    "vegetal_decoration",
    "top_layer_modification",
];

#[derive(Default, Deserialize)]
#[serde(default)]
struct SpawnsForm {
    spawns_by_category: BTreeMap<String, Vec<SpawnerForm>>,
    spawn_costs: BTreeMap<String, CostForm>,
}

#[derive(Deserialize)]
pub(super) struct SpawnerForm {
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

pub(super) fn keep<T>(values: Vec<T>) -> &'static [T] {
    Box::leak(values.into_boxed_slice())
}

pub(super) fn plain(name: &str) -> &str {
    name.strip_prefix("minecraft:").unwrap_or(name)
}

pub(super) fn known<T>(kind: &str, name: &str, found: Option<T>) -> Read<T> {
    found.ok_or_else(|| format!("there is no {kind} {name}"))
}

fn vanilla_carver(name: &str) -> Option<&'static CarverConfig> {
    Some(match name {
        "canyon" => &carver::CANYON,
        "cave" => &carver::CAVE,
        "cave_extra_underground" => &carver::CAVE_EXTRA_UNDERGROUND,
        "nether_cave" => &carver::NETHER_CAVE,
        _ => return None,
    })
}

/// The value of an attribute, which can be inside of a modifier.
fn argument(value: &Value) -> &Value {
    value.get("argument").unwrap_or(value)
}

pub(super) fn spawners(forms: Option<Vec<SpawnerForm>>) -> &'static [Spawner] {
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

fn placed_features(names: &Names) -> Read<Vec<PlacedFeature>> {
    let features = names.list().iter();
    let features =
        features.map(|name| known("placed feature", name, PlacedFeature::from_name(name)));
    features.collect()
}

/// A biome, the numbers of those it generates over, and the part of them it takes.
type Placed = (Biome, Vec<u8>, f32);

/// Reads the biomes of one load of the data packs.
pub(super) struct Reader<'a> {
    pub(super) tags: &'a Tags,
    /// The number of every biome, also of those that are not read yet.
    pub(super) numbers: &'a HashMap<String, u16>,
    /// Those of packs.
    pub(super) carvers: HashMap<String, &'static CarverConfig>,
}

impl Reader<'_> {
    fn carver(&self, name: &str) -> Read<&'static CarverConfig> {
        let own = self.carvers.get(plain(name)).copied();
        known("carver", name, own.or_else(|| vanilla_carver(plain(name))))
    }

    fn number(&self, name: &str) -> Option<u8> {
        let number = self.numbers.get(plain(name))?;
        u8::try_from(*number).ok()
    }

    fn read(&self, name: &str, json: Value) -> Read<Placed> {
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
        let carvers = form.carvers.list().iter().map(|name| self.carver(name));
        let step = |names: &Names| placed_features(names).map(keep);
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
                form.temperature_modifier.into(),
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

    fn add_features(&self, own: &mut Vec<Placed>, json: Value) -> Read<()> {
        let form: AdditionForm = serde_json::from_value(json).map_err(|error| error.to_string())?;
        let step = STEPS.iter().position(|step| *step == plain(&form.step));
        let step = known("step", &form.step, step)?;
        let added = placed_features(&form.features)?;
        for id in self.biomes(&form.biomes)? {
            let Some(biome) = editable(own, id) else {
                continue;
            };
            let mut steps = biome.features.to_vec();
            steps.resize(steps.len().max(step + 1), &[]);
            let mut features = steps[step].to_vec();
            features.extend(added.iter().filter(|new| !steps[step].contains(new)));
            steps[step] = keep(features);
            biome.features = keep(steps);
        }
        Ok(())
    }

    /// `whole_spawns` gets the biomes that have all spawns, also those of mods.
    fn change(&self, own: &mut Vec<Placed>, whole_spawns: &mut Vec<u8>, json: Value) -> Read<()> {
        let form: ChangeForm = serde_json::from_value(json).map_err(|error| error.to_string())?;
        form.looks.check()?;
        let gone = placed_features(&form.remove_features)?;
        let carvers = |names: &Names| {
            let carvers = names.list().iter().map(|name| self.carver(name));
            carvers.collect::<Read<Vec<_>>>()
        };
        let (added, removed) = (carvers(&form.add_carvers)?, carvers(&form.remove_carvers)?);
        let spawns = SpawnChange {
            added: groups(form.add_spawns)?,
            removed: self.mobs(&form.remove_spawns)?,
            costs: costs(form.spawn_costs),
            free: self.mobs(&form.remove_spawn_costs)?,
        };
        for id in self.biomes(&form.biomes)? {
            let Some(biome) = editable(own, id) else {
                continue;
            };
            if !whole_spawns.contains(&id) {
                whole_spawns.push(id);
                let mut spawners = biome.spawners.clone();
                for (list, category) in lists(&mut spawners) {
                    *list = mod_entities::spawners(biome, category);
                }
                biome.spawners = spawners;
            }
            if !gone.is_empty() {
                let steps = biome.features.iter().map(|step| {
                    let stays = step.iter().filter(|feature| !gone.contains(feature));
                    keep(stays.copied().collect())
                });
                biome.features = keep(steps.collect());
            }
            if !added.is_empty() || !removed.is_empty() {
                let mut all = biome.carvers.to_vec();
                let new = added.iter().filter(|new| !has_carver(biome.carvers, new));
                all.extend(new);
                all.retain(|carver| !has_carver(&removed, carver));
                biome.carvers = keep(all);
            }
            spawns.apply(biome);
            form.looks.change(biome);
        }
        Ok(())
    }

    /// Changes the spawns in structures. Without spawns of its own, a structure has those of the
    /// biome.
    fn change_structures(
        &self,
        changed: &mut HashMap<StructureKeys, &'static [SpawnOverride]>,
        json: Value,
    ) -> Read<()> {
        let form: StructureForm =
            serde_json::from_value(json).map_err(|error| error.to_string())?;
        let mut cleared = Vec::new();
        for name in form.clear.list() {
            let mut categories = CATEGORIES.iter().copied();
            let category = categories.find(|(known, _)| known == name);
            cleared.push(known("kind of mob", name, category)?.1);
        }
        let removed = self.mobs(&form.remove_spawns)?;
        let mut added = groups(form.add_spawns)?;
        let added = lists(&mut added).map(|(list, category)| (*list, category));
        for name in form.structures.list() {
            let key = known("structure", name, StructureKeys::from_name(name))?;
            let old = changed.get(&key).copied();
            let mut all = old
                .unwrap_or_else(|| Structure::get(&key).spawn_overrides)
                .to_vec();
            all.retain(|own| !cleared.contains(&own.category));
            for (new, category) in added.iter().filter(|(new, _)| !new.is_empty()) {
                if let Some(own) = all.iter_mut().find(|own| own.category == *category) {
                    let both = own.spawns.iter().chain(*new);
                    own.spawns = keep(both.map(|spawner| Spawner { ..*spawner }).collect());
                } else {
                    all.push(SpawnOverride {
                        category,
                        bounding_box: BoundingBoxType::Piece,
                        spawns: new,
                    });
                }
            }
            for own in &mut all {
                own.spawns = without(own.spawns, &removed);
            }
            changed.insert(key, keep(all));
        }
        Ok(())
    }

    /// The names of kinds of entities, without that of vanilla in front.
    fn mobs(&self, names: &Names) -> Read<Vec<String>> {
        let mut found = Vec::new();
        for name in names.list() {
            if let Some(tag) = name.strip_prefix('#') {
                let pack = self.tags.get(RegistryKey::EntityType.identifier_string());
                let names = tag_loader::values(pack, RegistryKey::EntityType, tag);
                found.extend(names.iter().map(|name| plain(name).to_owned()));
            } else {
                known("entity", name, EntityType::from_name(plain(name)))?;
                found.push(plain(name).to_owned());
            }
        }
        Ok(found)
    }

    pub(super) fn biomes(&self, names: &Names) -> Read<Vec<u8>> {
        let names = names_with_tags(self.tags, names);
        let ids = names
            .iter()
            .map(|name| known("biome", name, self.number(name)));
        ids.collect()
    }
}

/// What a file adds to the spawns of its biomes, and what it takes away afterwards.
struct SpawnChange {
    added: SpawnGroups,
    removed: Vec<String>,
    costs: &'static [(&'static str, SpawnCosts)],
    /// The mobs that no longer have a cost.
    free: Vec<String>,
}

impl SpawnChange {
    fn apply(&self, biome: &mut Biome) {
        let mut added = self.added.clone();
        let added = lists(&mut added).map(|(list, _)| *list);
        for ((list, _), new) in lists(&mut biome.spawners).into_iter().zip(added) {
            let all = list.iter().chain(new);
            let all = all.map(|spawner| Spawner { ..*spawner });
            *list = without(&all.collect::<Vec<_>>(), &self.removed);
        }
        let is_new = |name: &str| self.costs.iter().any(|(new, _)| *new == name);
        let old = biome.spawn_costs.iter().filter(|(name, _)| !is_new(name));
        let all = old.chain(self.costs);
        let stays = all.filter(|(name, _)| !self.free.iter().any(|free| free == name));
        let copy = |(name, cost): &(&'static str, SpawnCosts)| {
            let SpawnCosts {
                energy_budget,
                charge,
            } = *cost;
            let cost = SpawnCosts {
                energy_budget,
                charge,
            };
            (*name, cost)
        };
        biome.spawn_costs = keep(stays.map(copy).collect());
    }
}

fn without(spawners: &[Spawner], removed: &[String]) -> &'static [Spawner] {
    let stays = spawners
        .iter()
        .filter(|spawner| !removed.iter().any(|name| name == plain(spawner.r#type)));
    keep(stays.map(|spawner| Spawner { ..*spawner }).collect())
}

pub(super) const CATEGORIES: [(&str, &MobCategory); 8] = [
    ("monster", &MobCategory::MONSTER),
    ("ambient", &MobCategory::AMBIENT),
    ("axolotls", &MobCategory::AXOLOTLS),
    ("creature", &MobCategory::CREATURE),
    ("misc", &MobCategory::MISC),
    (
        "underground_water_creature",
        &MobCategory::UNDERGROUND_WATER_CREATURE,
    ),
    ("water_ambient", &MobCategory::WATER_AMBIENT),
    ("water_creature", &MobCategory::WATER_CREATURE),
];

/// The lists of a biome with their categories.
const fn lists(groups: &mut SpawnGroups) -> [(&mut &'static [Spawner], &'static MobCategory); 8] {
    [
        (&mut groups.monster, &MobCategory::MONSTER),
        (&mut groups.ambient, &MobCategory::AMBIENT),
        (&mut groups.axolotls, &MobCategory::AXOLOTLS),
        (&mut groups.creature, &MobCategory::CREATURE),
        (&mut groups.misc, &MobCategory::MISC),
        (
            &mut groups.underground_water_creature,
            &MobCategory::UNDERGROUND_WATER_CREATURE,
        ),
        (&mut groups.water_ambient, &MobCategory::WATER_AMBIENT),
        (&mut groups.water_creature, &MobCategory::WATER_CREATURE),
    ]
}

/// The biome of a pack, or a copy of the one of vanilla that replaces it. There is none if its file
/// was wrong.
fn editable(own: &mut Vec<Placed>, id: u8) -> Option<&mut Biome> {
    let index = own.iter().position(|(biome, ..)| biome.id == id);
    let index = if let Some(index) = index {
        index
    } else {
        let vanilla = Biome::ALL.get(usize::from(id))?;
        own.push(((*vanilla).clone(), Vec::new(), 0.0));
        own.len() - 1
    };
    Some(&mut own[index].0)
}

/// The same carver can be at more than one address.
fn has_carver(carvers: &[&CarverConfig], carver: &CarverConfig) -> bool {
    let wanted = format!("{carver:?}");
    carvers.iter().any(|own| format!("{own:?}") == wanted)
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
            carvers: HashMap::new(),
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
            carvers: HashMap::new(),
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

    #[test]
    fn features_can_be_added_to_the_biomes_of_vanilla() {
        let (tags, numbers) = (HashMap::new(), numbers());
        let reader = Reader {
            tags: &tags,
            numbers: &numbers,
            carvers: HashMap::new(),
        };
        let mut biomes = Vec::new();
        let json = serde_json::json!({
            "biomes": ["minecraft:desert", "minecraft:plains"],
            "step": "underground_ores", "features": "minecraft:ore_emerald"
        });
        reader.add_features(&mut biomes, json.clone()).unwrap();
        reader.add_features(&mut biomes, json).unwrap();
        assert_eq!(biomes.len(), 2);
        let (desert, ..) = &biomes[0];
        assert_eq!(desert, &Biome::DESERT);
        let vanilla = Biome::DESERT.features;
        assert_eq!(desert.features[..6], vanilla[..6]);
        let (new, old) = desert.features[6].split_last().unwrap();
        assert_eq!((*new, old), (PlacedFeature::OreEmerald, vanilla[6]));
        assert_eq!(desert.features[7..], vanilla[7..]);
        let wrong = serde_json::json!({"biomes": [], "step": "ores", "features": []});
        assert!(reader.add_features(&mut biomes, wrong).is_err());
    }

    #[test]
    fn features_and_carvers_can_be_taken_away() {
        let (tags, numbers) = (HashMap::new(), numbers());
        let reader = Reader {
            tags: &tags,
            numbers: &numbers,
            carvers: HashMap::new(),
        };
        let mut biomes = Vec::new();
        let json = serde_json::json!({
            "biomes": "minecraft:plains", "remove_features": ["minecraft:ore_dirt"],
            "add_carvers": "minecraft:nether_cave", "remove_carvers": "minecraft:canyon"
        });
        reader.change(&mut biomes, &mut Vec::new(), json).unwrap();
        let (plains, ..) = &biomes[0];
        let has = |biome: &Biome| biome.features.concat().contains(&PlacedFeature::OreDirt);
        assert!(has(&Biome::PLAINS) && !has(plains));
        let features = |biome: &Biome| biome.features.concat().len();
        assert_eq!(features(plains), features(&Biome::PLAINS) - 1);
        assert_eq!(plains.carvers.len(), 3);
        assert!(!has_carver(plains.carvers, &carver::CANYON));
        assert!(has_carver(plains.carvers, &carver::NETHER_CAVE));
        let wrong = serde_json::json!({"biomes": [], "remove_carvers": "kit:none"});
        assert!(reader.change(&mut biomes, &mut Vec::new(), wrong).is_err());
    }

    #[test]
    fn the_climate_and_colors_can_change() {
        let json = serde_json::json!({
            "biomes": "plains", "temperature": 0.0, "has_precipitation": false,
            "effects": {"water_color": 7},
            "attributes": {"gameplay/creature_world_gen_spawn_probability": 0.5},
            "remove_attributes": ["audio/background_music"]
        });
        let (tags, numbers) = (HashMap::new(), numbers());
        let mut files = WorldgenFiles::default();
        files.changes.insert("kit:cold".to_owned(), json.clone());
        let mut looks = HashMap::new();
        files.change_looks(&tags, &mut looks, &DynamicRegistryManager::default());
        let plains = looks["minecraft:plains"].data.as_deref().unwrap();
        let mut reader = NbtReadHelperJava::new(std::io::Cursor::new(plains));
        let plains = Nbt::read_unnamed(&mut reader).unwrap().root_tag;
        assert_eq!(plains.get_float("temperature"), Some(0.0));
        assert!(plains.has("downfall"));
        let effects = plains.get_compound("effects").unwrap();
        assert_eq!(effects.get_int("water_color"), Some(7));
        let attributes = plains.get_compound("attributes").unwrap();
        assert!(!attributes.has("minecraft:audio/background_music"));
        assert!(attributes.has("minecraft:gameplay/natural_mob_spawns"));

        let reader = Reader {
            tags: &tags,
            numbers: &numbers,
            carvers: HashMap::new(),
        };
        let mut biomes = Vec::new();
        reader.change(&mut biomes, &mut Vec::new(), json).unwrap();
        let (plains, ..) = &biomes[0];
        assert!(!plains.weather.has_precipitation());
        assert!(plains.weather.base_temperature() < 0.1);
        assert!((plains.creature_spawn_probability - 0.5).abs() < 0.01);
        let spawns = serde_json::json!({"biomes": [], "remove_attributes": [SPAWNS]});
        assert!(reader.change(&mut biomes, &mut Vec::new(), spawns).is_err());
    }

    #[test]
    fn spawns_can_be_added_and_taken_away() {
        let (tags, numbers) = (HashMap::new(), numbers());
        let reader = Reader {
            tags: &tags,
            numbers: &numbers,
            carvers: HashMap::new(),
        };
        let (mut biomes, mut whole) = (Vec::new(), Vec::new());
        let mut change = |json| reader.change(&mut biomes, &mut whole, json);
        change(serde_json::json!({
            "biomes": "minecraft:plains",
            "add_spawns": {"monster": [{"type": "minecraft:blaze", "count": 2, "weight": 7}]},
            "spawn_costs": {"minecraft:blaze": {"energy_budget": 0.1, "charge": 0.5}}
        }))
        .unwrap();
        change(serde_json::json!({
            "biomes": "minecraft:plains", "remove_spawns": ["creeper", "#minecraft:skeletons"]
        }))
        .unwrap();
        assert!(change(serde_json::json!({"biomes": [], "remove_spawns": "kit:none"})).is_err());
        assert_eq!(whole, [Biome::PLAINS.id]);
        let (plains, ..) = &biomes[0];
        let has = |biome: &Biome, name| {
            let mut monsters = biome.spawners.monster.iter();
            monsters.any(|spawner| plain(spawner.r#type) == name)
        };
        assert!(has(plains, "blaze") && has(plains, "zombie"));
        assert!(has(&Biome::PLAINS, "creeper") && !has(plains, "creeper"));
        assert!(has(&Biome::PLAINS, "skeleton") && !has(plains, "skeleton"));
        assert!(plains.spawn_cost("blaze").is_some());
    }

    #[test]
    fn the_spawns_of_structures_can_change() {
        let (tags, numbers) = (HashMap::new(), numbers());
        let reader = Reader {
            tags: &tags,
            numbers: &numbers,
            carvers: HashMap::new(),
        };
        let mut changed = HashMap::new();
        let mut change = |json| reader.change_structures(&mut changed, json);
        change(serde_json::json!({
            "structures": "minecraft:fortress", "remove_spawns": "blaze",
            "add_spawns": {"creature": [{"type": "minecraft:pig", "count": 1, "weight": 1}]}
        }))
        .unwrap();
        let outpost = serde_json::json!({"structures": "pillager_outpost", "clear": "monster"});
        change(outpost).unwrap();
        assert!(change(serde_json::json!({"structures": "kit:none"})).is_err());
        let names = |key: StructureKeys, category: &MobCategory| {
            let mut own = changed[&key].iter();
            let own = own.find(|own| own.category == category)?;
            let names = own.spawns.iter().map(|spawner| plain(spawner.r#type));
            Some(names.collect::<Vec<_>>())
        };
        let monsters = names(StructureKeys::Fortress, &MobCategory::MONSTER).unwrap();
        assert!(!monsters.contains(&"blaze") && monsters.contains(&"wither_skeleton"));
        let pigs = names(StructureKeys::Fortress, &MobCategory::CREATURE);
        assert_eq!(pigs.unwrap(), ["pig"]);
        assert!(names(StructureKeys::PillagerOutpost, &MobCategory::MONSTER).is_none());
    }
}
