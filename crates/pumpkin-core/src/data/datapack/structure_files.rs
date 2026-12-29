//! Reads structures and structure sets of data packs and mods, which use vanilla's file format.
//!
//! A file with the name of one of vanilla takes its place.
use std::collections::BTreeMap;
use std::num::NonZero;

use pumpkin_data::pack_structures::{PackStructure, PackStructures};
use pumpkin_data::structures::{
    BoundingBoxType, ConcentricRingsStructurePlacement, ExclusionZone, FrequencyReductionMethod,
    GenerationStep, HeightProvider, PoolAliasBinding, RandomSpreadStructurePlacement,
    SpawnOverride, SpreadType, Structure, StructureKeys, StructurePlacement,
    StructurePlacementType, StructureSet, StructureType, TerrainAdaptation,
    TrapezoidHeightProvider, UniformHeightProvider, VeryBiasedToBottomHeightProvider,
    WeightedEntry, WeightedPoolAliasGroup, WeightedPoolAliasTarget,
};
use pumpkin_util::y_offset::YOffset;
use serde::Deserialize;
use serde_json::Value;
use tracing::error;

use super::biome_loader::{
    CATEGORIES, Names, Read, Reader, STEPS, SpawnerForm, keep, known, plain, spawners,
};

#[derive(Deserialize)]
struct StructureFile {
    r#type: String,
    biomes: Names,
    step: String,
    start_pool: Option<String>,
    start_jigsaw_name: Option<String>,
    size: Option<i32>,
    #[serde(default)]
    terrain_adaptation: Terrain,
    #[serde(alias = "height")]
    start_height: Option<Height>,
    project_start_to_heightmap: Option<String>,
    max_distance_from_center: Option<i32>,
    liquid_settings: Option<String>,
    dimension_padding: Option<i32>,
    use_expansion_hack: Option<bool>,
    #[serde(default)]
    pool_aliases: Vec<Alias>,
    #[serde(default)]
    spawn_overrides: BTreeMap<String, Spawns>,
    is_beached: Option<bool>,
    mineshaft_type: Option<String>,
    biome_temp: Option<String>,
    cluster_probability: Option<f32>,
    large_probability: Option<f32>,
}

#[derive(Clone, Copy, Default, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Terrain {
    #[default]
    None,
    BeardThin,
    BeardBox,
    Bury,
    Encapsulate,
}

impl From<Terrain> for TerrainAdaptation {
    fn from(terrain: Terrain) -> Self {
        match terrain {
            Terrain::None => Self::None,
            Terrain::BeardThin => Self::BeardThin,
            Terrain::BeardBox => Self::BeardBox,
            Terrain::Bury => Self::Bury,
            Terrain::Encapsulate => Self::Encapsulate,
        }
    }
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Height {
    Range {
        r#type: String,
        min_inclusive: YOffset,
        max_inclusive: YOffset,
        plateau: Option<i32>,
        inner: Option<NonZero<u32>>,
    },
    Constant {
        value: YOffset,
    },
    Same(YOffset),
}

impl Height {
    fn read(self) -> Read<HeightProvider> {
        let (r#type, min_inclusive, max_inclusive, plateau, inner) = match self {
            Self::Range {
                r#type,
                min_inclusive,
                max_inclusive,
                plateau,
                inner,
            } => (r#type, min_inclusive, max_inclusive, plateau, inner),
            Self::Constant { value } | Self::Same(value) => {
                return Ok(HeightProvider::Uniform(UniformHeightProvider {
                    min_inclusive: value,
                    max_inclusive: value,
                }));
            }
        };
        Ok(match plain(&r#type) {
            "uniform" => HeightProvider::Uniform(UniformHeightProvider {
                min_inclusive,
                max_inclusive,
            }),
            "trapezoid" => HeightProvider::Trapezoid(TrapezoidHeightProvider {
                min_inclusive,
                max_inclusive,
                plateau,
            }),
            "very_biased_to_bottom" => {
                HeightProvider::VeryBiasedToBottom(VeryBiasedToBottomHeightProvider {
                    min_inclusive,
                    max_inclusive,
                    inner,
                })
            }
            other => return Err(format!("there is no height {other}")),
        })
    }
}

#[derive(Deserialize)]
#[serde(tag = "type")]
enum Alias {
    #[serde(rename = "minecraft:direct", alias = "direct")]
    Direct { alias: String, target: String },
    #[serde(rename = "minecraft:random", alias = "random")]
    Random {
        alias: String,
        targets: Vec<Weighted<String>>,
    },
    #[serde(rename = "minecraft:random_group", alias = "random_group")]
    RandomGroup { groups: Vec<Weighted<Vec<Self>>> },
}

#[derive(Deserialize)]
struct Weighted<T> {
    data: T,
    weight: u32,
}

impl Alias {
    fn read(self) -> PoolAliasBinding {
        match self {
            Self::Direct { alias, target } => PoolAliasBinding::Direct {
                alias: text(alias),
                target: text(target),
            },
            Self::Random { alias, targets } => {
                let targets = targets.into_iter().map(|target| WeightedPoolAliasTarget {
                    target: text(target.data),
                    weight: target.weight,
                });
                PoolAliasBinding::Random {
                    alias: text(alias),
                    targets: keep(targets.collect()),
                }
            }
            Self::RandomGroup { groups } => {
                let groups = groups.into_iter().map(|group| WeightedPoolAliasGroup {
                    bindings: keep(group.data.into_iter().map(Self::read).collect()),
                    weight: group.weight,
                });
                PoolAliasBinding::RandomGroup {
                    groups: keep(groups.collect()),
                }
            }
        }
    }
}

#[derive(Deserialize)]
struct Spawns {
    bounding_box: Area,
    spawns: Vec<SpawnerForm>,
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Area {
    Piece,
    Full,
}

#[derive(Deserialize)]
struct SetFile {
    placement: Placement,
    structures: Vec<Entry>,
}

#[derive(Deserialize)]
struct Entry {
    structure: String,
    weight: u32,
}

#[derive(Deserialize)]
struct Placement {
    #[serde(default)]
    frequency_reduction_method: Option<Method>,
    frequency: Option<f32>,
    salt: u32,
    exclusion_zone: Option<Zone>,
    #[serde(flatten)]
    kind: Kind,
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Method {
    Default,
    #[serde(rename = "legacy_type_1")]
    LegacyOne,
    #[serde(rename = "legacy_type_2")]
    LegacyTwo,
    #[serde(rename = "legacy_type_3")]
    LegacyThree,
}

impl From<Method> for FrequencyReductionMethod {
    fn from(method: Method) -> Self {
        match method {
            Method::Default => Self::Default,
            Method::LegacyOne => Self::LegacyType1,
            Method::LegacyTwo => Self::LegacyType2,
            Method::LegacyThree => Self::LegacyType3,
        }
    }
}

#[derive(Deserialize)]
struct Zone {
    other_set: String,
    chunk_count: i32,
}

#[derive(Deserialize)]
#[serde(tag = "type")]
enum Kind {
    #[serde(rename = "minecraft:random_spread", alias = "random_spread")]
    RandomSpread {
        spacing: i32,
        separation: i32,
        spread_type: Option<Spread>,
    },
    #[serde(rename = "minecraft:concentric_rings", alias = "concentric_rings")]
    ConcentricRings {
        spread: i32,
        distance: i32,
        count: i32,
        preferred_biomes: String,
    },
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Spread {
    Linear,
    Triangular,
}

const STEP_VALUES: [GenerationStep; 11] = [
    GenerationStep::RawGeneration,
    GenerationStep::Lakes,
    GenerationStep::LocalModifications,
    GenerationStep::UndergroundStructures,
    GenerationStep::SurfaceStructures,
    GenerationStep::Strongholds,
    GenerationStep::UndergroundOres,
    GenerationStep::UndergroundDecoration,
    GenerationStep::FluidSprings,
    GenerationStep::VegetalDecoration,
    GenerationStep::TopLayerModification,
];

/// Structures live as long as the server.
fn text(text: String) -> &'static str {
    Box::leak(text.into_boxed_str())
}

fn kind(name: &str) -> Option<StructureType> {
    Some(match plain(name) {
        "jigsaw" => StructureType::Jigsaw,
        "buried_treasure" => StructureType::BuriedTreasure,
        "desert_pyramid" => StructureType::DesertPyramid,
        "end_city" => StructureType::EndCity,
        "fortress" => StructureType::Fortress,
        "igloo" => StructureType::Igloo,
        "jungle_temple" => StructureType::JungleTemple,
        "woodland_mansion" => StructureType::WoodlandMansion,
        "mineshaft" => StructureType::Mineshaft,
        "ocean_monument" => StructureType::OceanMonument,
        "nether_fossil" => StructureType::NetherFossil,
        "ocean_ruin" => StructureType::OceanRuin,
        "ruined_portal" => StructureType::RuinedPortal,
        "shipwreck" => StructureType::Shipwreck,
        "stronghold" => StructureType::Stronghold,
        "swamp_hut" => StructureType::SwampHut,
        _ => return None,
    })
}

/// Reads one structure without its biomes. `vanilla` is the one that it takes the place of.
fn structure(file: StructureFile, vanilla: Option<&Structure>) -> Read<Structure> {
    let structure_type = known("type of structure", &file.r#type, kind(&file.r#type))?;
    if vanilla.is_some_and(|vanilla| vanilla.structure_type != structure_type) {
        return Err("a structure of vanilla keeps its type".into());
    }
    if vanilla.is_none() && structure_type == StructureType::RuinedPortal {
        return Err("new ruined portals are not supported".into());
    }
    if structure_type == StructureType::Jigsaw && (file.start_pool.is_none() || file.size.is_none())
    {
        return Err("a jigsaw structure has a start_pool and a size".into());
    }
    let step = STEPS.iter().position(|step| *step == file.step);
    let step = known("step", &file.step, step.map(|index| STEP_VALUES[index]))?;
    let mut spawn_overrides = Vec::new();
    for (name, own) in file.spawn_overrides {
        let mut categories = CATEGORIES.iter().copied();
        let category = categories.find(|(known, _)| *known == name);
        spawn_overrides.push(SpawnOverride {
            category: known("kind of mob", &name, category)?.1,
            bounding_box: match own.bounding_box {
                Area::Piece => BoundingBoxType::Piece,
                Area::Full => BoundingBoxType::Full,
            },
            spawns: spawners(Some(own.spawns)),
        });
    }
    let biomes = match file.biomes {
        Names::One(name) => text(name),
        Names::Many(_) => "",
    };
    Ok(Structure {
        biomes,
        step,
        start_pool: file.start_pool.map(text),
        start_jigsaw_name: file.start_jigsaw_name.map(text),
        size: file.size,
        terrain_adaptation: file.terrain_adaptation.into(),
        start_height: file.start_height.map(Height::read).transpose()?,
        project_start_to_heightmap: file.project_start_to_heightmap.map(text),
        max_distance_from_center: file.max_distance_from_center,
        liquid_settings: file.liquid_settings.map(text),
        dimension_padding: file.dimension_padding,
        use_expansion_hack: file.use_expansion_hack,
        pool_aliases: keep(file.pool_aliases.into_iter().map(Alias::read).collect()),
        spawn_overrides: keep(spawn_overrides),
        is_beached: file.is_beached,
        mineshaft_type: file.mineshaft_type.map(text),
        biome_temp: file.biome_temp.map(text),
        cluster_probability: file.cluster_probability,
        large_probability: file.large_probability,
        structure_type,
    })
}

/// Reads one set. `rings` says that its structures may be in rings around the middle of the world.
fn set(
    json: Value,
    rings: bool,
    key: impl Fn(&str) -> Option<StructureKeys>,
) -> Read<StructureSet> {
    let file: SetFile = serde_json::from_value(json).map_err(|error| error.to_string())?;
    let placement_type = match file.placement.kind {
        Kind::RandomSpread {
            spacing,
            separation,
            spread_type,
        } => {
            if separation < 0 || spacing <= separation {
                return Err("the spacing is larger than the separation".into());
            }
            StructurePlacementType::RandomSpread(RandomSpreadStructurePlacement {
                spacing,
                separation,
                spread_type: spread_type.map(|spread| match spread {
                    Spread::Linear => SpreadType::Linear,
                    Spread::Triangular => SpreadType::Triangular,
                }),
            })
        }
        Kind::ConcentricRings { .. } if !rings => {
            return Err("only strongholds are placed in rings".into());
        }
        Kind::ConcentricRings {
            spread,
            distance,
            count,
            preferred_biomes,
        } => StructurePlacementType::ConcentricRings(ConcentricRingsStructurePlacement {
            spread,
            distance,
            count,
            preferred_biomes: text(preferred_biomes),
        }),
    };
    let entries = file.structures.into_iter().map(|entry| {
        if entry.weight == 0 {
            return Err(format!("{} has no weight", entry.structure));
        }
        Ok(WeightedEntry {
            structure: known("structure", &entry.structure, key(&entry.structure))?,
            weight: entry.weight,
        })
    });
    Ok(StructureSet {
        placement: StructurePlacement {
            frequency_reduction_method: file.placement.frequency_reduction_method.map(Into::into),
            frequency: file.placement.frequency,
            salt: file.placement.salt,
            exclusion_zone: file.placement.exclusion_zone.map(|zone| ExclusionZone {
                other_set: text(zone.other_set),
                chunk_count: zone.chunk_count,
            }),
            placement_type,
        },
        structures: keep(entries.collect::<Read<_>>()?),
    })
}

/// Reads all files, by name. Those with a mistake are left out.
pub(super) fn read(
    reader: &Reader<'_>,
    structures: BTreeMap<String, Value>,
    sets: BTreeMap<String, Value>,
) -> PackStructures {
    let mut all = PackStructures::default();
    for (name, json) in structures {
        if let Err(error) = add(reader, &mut all, &name, json) {
            error!("The structure {name} is not used: {error}");
        }
    }
    for (name, json) in sets {
        let key = |wanted: &str| {
            let own = all.names.iter().position(|own| own == wanted);
            let own = own.and_then(|index| u16::try_from(index).ok());
            own.map(StructureKeys::Pack)
                .or_else(|| StructureKeys::from_name(wanted))
        };
        match set(json, plain(&name) == "strongholds", key) {
            Ok(set) => all.sets.push((plain(&name).to_owned(), set)),
            Err(error) => error!("The structure set {name} is not used: {error}"),
        }
    }
    all
}

fn add(reader: &Reader<'_>, all: &mut PackStructures, name: &str, json: Value) -> Read<()> {
    let file: StructureFile = serde_json::from_value(json).map_err(|error| error.to_string())?;
    let biomes = reader.biomes(&file.biomes)?;
    let vanilla = StructureKeys::vanilla(plain(name));
    let structure = structure(file, vanilla.as_ref().map(Structure::vanilla))?;
    let key = if let Some(vanilla) = vanilla {
        vanilla
    } else {
        let number = u16::try_from(all.names.len()).map_err(|error| error.to_string())?;
        all.names.push(name.to_owned());
        StructureKeys::Pack(number)
    };
    let biomes = biomes.into_iter().map(u16::from).collect();
    all.structures
        .insert(key, PackStructure { structure, biomes });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use pumpkin_data::biome::Biome;
    use std::collections::HashMap;

    fn vanilla_file(kind: &str, name: &str) -> Value {
        let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../assets/datapack/data/minecraft/worldgen");
        let file = folder.join(kind).join(format!("{name}.json"));
        serde_json::from_str(&std::fs::read_to_string(file).unwrap()).unwrap()
    }

    #[test]
    fn the_files_of_vanilla_give_the_built_in_structures() {
        for name in StructureKeys::all_names() {
            let vanilla = Structure::vanilla(&StructureKeys::vanilla(plain(name)).unwrap());
            let file = serde_json::from_value(vanilla_file("structure", plain(name))).unwrap();
            let read = structure(file, Some(vanilla)).unwrap();
            assert_eq!(format!("{read:?}"), format!("{vanilla:?}"));
        }
        for (name, vanilla) in StructureSet::NAMES.iter().zip(StructureSet::ALL) {
            let file = vanilla_file("structure_set", name);
            let read = set(file, true, |name| StructureKeys::vanilla(plain(name))).unwrap();
            assert_eq!(format!("{read:?}"), format!("{vanilla:?}"));
        }
    }

    #[test]
    fn packs_add_and_replace_structures() {
        let names = Biome::ALL.iter().map(|biome| biome.registry_id.to_owned());
        let (tags, numbers) = (HashMap::new(), names.zip(0..).collect());
        let reader = Reader {
            tags: &tags,
            numbers: &numbers,
            carvers: HashMap::new(),
        };
        let mut tower = vanilla_file("structure", "pillager_outpost");
        tower["biomes"] = "minecraft:desert".into();
        let mut igloo = vanilla_file("structure", "igloo");
        igloo["biomes"] = serde_json::json!(["minecraft:plains"]);
        let mut wrong = tower.clone();
        wrong["biomes"] = "kit:none".into();
        let structures = [
            ("kit:tower", tower.clone()),
            ("kit:wrong", wrong),
            ("minecraft:igloo", igloo),
            ("minecraft:mansion", tower),
        ];
        let structures = structures.map(|(name, json)| (name.to_owned(), json));
        let mut towers = vanilla_file("structure_set", "igloos");
        towers["structures"][0]["structure"] = "kit:tower".into();
        let mut rings = vanilla_file("structure_set", "strongholds");
        rings["structures"] = towers["structures"].clone();
        let mut close = towers.clone();
        close["placement"]["separation"] = 99.into();
        let sets = [
            ("kit:towers", towers),
            ("kit:rings", rings),
            ("kit:close", close),
        ];
        let sets = sets.map(|(name, json)| (name.to_owned(), json));
        let read = read(&reader, structures.into(), sets.into());
        assert_eq!(read.names, ["kit:tower"]);
        assert_eq!(read.structures.len(), 2);
        let biomes = |key| read.structures[&key].biomes.as_slice();
        assert_eq!(
            biomes(StructureKeys::Pack(0)),
            [u16::from(Biome::DESERT.id)]
        );
        assert_eq!(biomes(StructureKeys::Igloo), [u16::from(Biome::PLAINS.id)]);
        assert_eq!(read.sets.len(), 1);
        let (name, set) = &read.sets[0];
        assert_eq!(name, "kit:towers");
        assert_eq!(set.structures[0].structure, StructureKeys::Pack(0));
    }
}
