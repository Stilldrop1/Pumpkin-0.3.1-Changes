//! Features of data packs and mods, which use vanilla's file format.
//!
//! These can place ores, trees, plants, single blocks and choices between them, and every feature
//! of vanilla in other places.
use std::collections::{BTreeMap, HashMap};
use std::num::NonZero;
use std::sync::OnceLock;

use pumpkin_data::configured_feature::ConfiguredFeature as FeatureName;
use pumpkin_data::pack_tags;
use pumpkin_data::placed_feature::PlacedFeature as PlacedName;
use pumpkin_data::tag::{RegistryKey, Tag};
use pumpkin_data::{Block, BlockDirection};
use pumpkin_util::HeightMap;
use pumpkin_util::math::int_provider::IntProvider;
use pumpkin_util::math::position::BlockPos;
use pumpkin_util::math::vector3::Vector3;
use pumpkin_util::y_offset::YOffset;
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::Value;

use super::configured_features::{CONFIGURED_FEATURES, ConfiguredFeature};
use super::features::ore::{OreFeature, OreTarget};
use super::features::scattered_ore::ScatteredOreFeature;
use super::features::simple_block::SimpleBlockFeature;
use super::placed_features::{
    BiomePlacementModifier, BlockFilterPlacementModifier, CountOnEveryLayerPlacementModifier,
    CountPlacementModifier, EnvironmentScanPlacementModifier, Feature,
    HeightRangePlacementModifier, HeightmapPlacementModifier, NoiseBasedCountPlacementModifier,
    NoiseThresholdCountPlacementModifier, OffsetPlacementModifier, PLACED_FEATURES, PlacedFeature,
    PlacementModifier, RandomOffsetPlacementModifier, RarityFilterPlacementModifier,
    SquarePlacementModifier, SurfaceThresholdFilterPlacementModifier,
    SurfaceWaterDepthFilterPlacementModifier,
};
use crate::block::BlockStateCodec;
use crate::generation::block_predicate::{
    AllOfBlockPredicate, AnyOfBlockPredicate, BelowHeightmapBlockPredicate, BlockPredicate,
    HasSturdyFacePredicate, HeightRangeBlockPredicate, InsideWorldBoundsBlockPredicate,
    MatchingBlockTagPredicate, MatchingBlocksBlockPredicate, MatchingBlocksWrapper,
    MatchingFluidsBlockPredicate, NotBlockPredicate, OffsetBlocksBlockPredicate,
    ReplaceableBlockPredicate, SolidBlockPredicate, WouldSurviveBlockPredicate,
};
use crate::generation::height_provider::{
    HeightProvider, TrapezoidHeightProvider, UniformHeightProvider,
    VeryBiasedToBottomHeightProvider,
};
use crate::generation::rule::{
    RuleTest, block_match::BlockMatchRuleTest, block_state_match::BlockStateMatchRuleTest,
    random_block_match::RandomBlockMatchRuleTest,
    random_block_state_match::RandomBlockStateMatchRuleTest, tag_match::TagMatchRuleTest,
};

pub(super) type Read<T> = Result<T, String>;

#[derive(Default)]
struct Own {
    placed: HashMap<PlacedName, PlacedFeature>,
    configured: HashMap<FeatureName, ConfiguredFeature>,
}

static OWN: OnceLock<Own> = OnceLock::new();

/// What this feature places, as the data packs have it.
#[must_use]
pub fn placed(name: &PlacedName) -> Option<&'static PlacedFeature> {
    let own = OWN.get().and_then(|own| own.placed.get(name));
    own.or_else(|| PLACED_FEATURES.get(name))
}

/// The feature with this name, as the data packs have it.
#[must_use]
pub fn configured(name: &FeatureName) -> Option<&'static ConfiguredFeature> {
    let own = OWN.get().and_then(|own| own.configured.get(name));
    own.or_else(|| CONFIGURED_FEATURES.get(name))
}

/// The files of the features, by name.
#[derive(Default)]
pub struct Files {
    pub placed: BTreeMap<String, Value>,
    pub configured: BTreeMap<String, Value>,
    /// What chooses blocks.
    pub providers: BTreeMap<String, Value>,
}

/// The files that a feature can name.
#[derive(Clone, Copy)]
pub(super) struct Packs<'a> {
    files: &'a Files,
    depth: u8,
}

fn named<'a>(files: &'a BTreeMap<String, Value>, name: &str) -> Option<&'a Value> {
    let own = files.get(name);
    own.or_else(|| files.get(&format!("minecraft:{}", plain(name))))
}

impl<'a> Packs<'a> {
    const fn new(files: &'a Files) -> Self {
        Self { files, depth: 0 }
    }

    /// For what is inside of a feature. A feature that has itself inside would never end.
    pub fn deeper(self) -> Read<Self> {
        if self.depth >= 32 {
            return Err("too many features are inside of each other".into());
        }
        Ok(Self {
            depth: self.depth + 1,
            ..self
        })
    }

    pub fn placed(self, name: &str) -> Option<&'a Value> {
        named(&self.files.placed, name)
    }

    pub fn provider(self, name: &str) -> Option<&'a Value> {
        named(&self.files.providers, name)
    }
}

/// Uses these features from now on. This works once.
///
/// Returns what is wrong with those that can not be used.
pub fn publish(files: &Files) -> Vec<String> {
    let mut errors = Vec::new();
    let mut own = Own::default();
    for (name, json) in &files.configured {
        // The others are read by what places them.
        if let Some(key) = FeatureName::from_name(plain(name)) {
            match read_configured(json, Packs::new(files)) {
                Ok(feature) => _ = own.configured.insert(key, feature),
                Err(error) => errors.push(format!("{name}: {error}")),
            }
        }
    }
    let mut placed = Vec::new();
    for (name, json) in &files.placed {
        match read_placed(json, Packs::new(files)) {
            Ok(feature) => placed.push((name.clone(), feature)),
            Err(error) => errors.push(format!("{name}: {error}")),
        }
    }
    let vanilla = PlacedName::all_names();
    let new = placed.iter().map(|(name, _)| name.clone());
    let new = new.filter(|name| !vanilla.contains(&name.as_str()));
    if !pumpkin_data::pack_features::publish(new.collect()) {
        errors.push("they only change when the server restarts".into());
        return errors;
    }
    for (name, feature) in placed {
        if let Some(key) = PlacedName::from_name(&name) {
            own.placed.insert(key, feature);
        }
    }
    _ = OWN.set(own);
    errors
}

pub(super) fn plain(name: &str) -> &str {
    name.strip_prefix("minecraft:").unwrap_or(name)
}

/// Reads a form whose `kind` says which one it is, with or without a namespace.
pub(super) fn form<T: DeserializeOwned>(json: &Value, kind: &str) -> Read<T> {
    let mut json = json.clone();
    if let Some(Value::String(name)) = json.get_mut(kind) {
        *name = plain(name).to_owned();
    }
    let named = json.get(kind).map(ToString::to_string).unwrap_or_default();
    serde_json::from_value(json).map_err(|error| format!("{named} {error}"))
}

fn block(name: &str) -> Read<&'static Block> {
    Block::from_name(name).ok_or_else(|| format!("there is no block {name}"))
}

fn block_tag(name: &str) -> Read<Tag> {
    let name = name.strip_prefix('#').unwrap_or(name);
    let name = if name.contains(':') {
        name.to_owned()
    } else {
        format!("minecraft:{name}")
    };
    let tag = pack_tags::find(RegistryKey::Block, &name);
    tag.copied()
        .ok_or_else(|| format!("there is no block tag {name}"))
}

#[derive(Deserialize)]
#[serde(untagged)]
pub(super) enum StateForm {
    Name(String),
    State {
        #[serde(alias = "Name")]
        id: String,
        #[serde(default, alias = "Properties")]
        properties: HashMap<String, String>,
    },
}

impl StateForm {
    pub fn read(self) -> Read<BlockStateCodec> {
        let (id, properties) = match self {
            Self::Name(id) => (id, HashMap::new()),
            Self::State { id, properties } => (id, properties),
        };
        let name = block(&id)?;
        for (key, value) in &properties {
            name.parse_property(key, value)
                .map_err(|_| format!("the block {id} has no property {key}={value}"))?;
        }
        Ok(BlockStateCodec {
            name,
            properties: (!properties.is_empty()).then_some(properties),
        })
    }
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum FeatureForm {
    NoOp,
    Ore(OreForm),
    ScatteredOre(OreForm),
    SimpleBlock {
        to_place: Value,
        schedule_tick: Option<bool>,
    },
}

#[derive(Deserialize)]
struct OreForm {
    size: i32,
    #[serde(default)]
    discard_chance_on_air_exposure: f32,
    targets: Vec<TargetForm>,
}

#[derive(Deserialize)]
struct TargetForm {
    target: Value,
    state: StateForm,
}

impl OreForm {
    fn targets(&mut self) -> Read<Vec<OreTarget>> {
        if !(0..=64).contains(&self.size) {
            return Err("the size of an ore goes from 0 to 64".into());
        }
        let targets = std::mem::take(&mut self.targets).into_iter();
        let targets = targets.map(|form| {
            Ok(OreTarget {
                target: read_rule(&form.target)?,
                state: form.state.read()?.get_state(),
            })
        });
        targets.collect()
    }
}

fn read_configured(json: &Value, packs: Packs<'_>) -> Read<ConfiguredFeature> {
    // Older packs have the settings in `config`.
    let mut json = json.clone();
    if let Some(Value::Object(config)) = json.get_mut("config").map(Value::take)
        && let Value::Object(own) = &mut json
    {
        own.extend(config);
    }
    if let Some(plant) = super::pack_plants::read(&json, packs)? {
        return Ok(plant);
    }
    Ok(match form(&json, "type")? {
        FeatureForm::NoOp => ConfiguredFeature::NoOp,
        FeatureForm::Ore(mut form) => ConfiguredFeature::Ore(OreFeature {
            targets: form.targets()?,
            size: form.size,
            discard_chance_on_air_exposure: form.discard_chance_on_air_exposure,
        }),
        FeatureForm::ScatteredOre(mut form) => {
            ConfiguredFeature::ScatteredOre(ScatteredOreFeature {
                targets: form.targets()?,
                size: form.size,
                discard_chance_on_air_exposure: form.discard_chance_on_air_exposure,
            })
        }
        FeatureForm::SimpleBlock {
            to_place,
            schedule_tick,
        } => ConfiguredFeature::SimpleBlock(SimpleBlockFeature {
            to_place: super::pack_plants::read_provider(&to_place, packs)?,
            schedule_tick,
        }),
    })
}

#[derive(Deserialize)]
struct PlacedForm {
    feature: Value,
    #[serde(default)]
    placement: Vec<Value>,
}

pub(super) fn read_placed(json: &Value, packs: Packs<'_>) -> Read<PlacedFeature> {
    let form: PlacedForm = form(json, "type")?;
    let feature = match &form.feature {
        Value::String(name) => {
            if let Some(name) = FeatureName::from_name(plain(name)) {
                Feature::Named(name)
            } else {
                let json = packs.files.configured.get(name);
                let json = json.ok_or_else(|| format!("there is no feature {name}"))?;
                Feature::Inlined(Box::new(read_configured(json, packs.deeper()?)?))
            }
        }
        inline => Feature::Inlined(Box::new(read_configured(inline, packs.deeper()?)?)),
    };
    let placement = form.placement.iter().map(read_modifier);
    Ok(PlacedFeature {
        feature,
        placement: placement.collect::<Read<_>>()?,
    })
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum ModifierForm {
    Biome,
    InSquare,
    FixedPlacement {
        positions: Vec<[i32; 3]>,
    },
    Heightmap {
        heightmap: HeightMap,
    },
    HeightRange {
        height: Value,
    },
    Count {
        count: IntProvider,
    },
    CountOnEveryLayer {
        count: IntProvider,
    },
    RarityFilter {
        chance: NonZero<u32>,
    },
    BlockPredicateFilter {
        predicate: Value,
    },
    SurfaceRelativeThresholdFilter {
        heightmap: HeightMap,
        min_inclusive: Option<i32>,
        max_inclusive: Option<i32>,
    },
    SurfaceWaterDepthFilter {
        max_water_depth: i32,
    },
    NoiseBasedCount {
        noise_to_count_ratio: i32,
        noise_factor: f64,
        #[serde(default)]
        noise_offset: f64,
    },
    NoiseThresholdCount {
        noise_level: f64,
        below_noise: i32,
        above_noise: i32,
    },
    EnvironmentScan {
        direction_of_search: BlockDirection,
        target_condition: Value,
        allowed_search_condition: Option<Value>,
        max_steps: i32,
    },
    RandomOffset {
        xz_spread: IntProvider,
        y_spread: IntProvider,
    },
    Offset {
        x: IntProvider,
        y: IntProvider,
        z: IntProvider,
    },
}

fn read_modifier(json: &Value) -> Read<PlacementModifier> {
    use PlacementModifier as Modifier;

    Ok(match form(json, "type")? {
        ModifierForm::Biome => Modifier::Biome(BiomePlacementModifier),
        ModifierForm::InSquare => Modifier::InSquare(SquarePlacementModifier),
        ModifierForm::FixedPlacement { positions } => {
            let positions = positions.into_iter();
            Modifier::FixedPlacement(positions.map(|[x, y, z]| BlockPos::new(x, y, z)).collect())
        }
        ModifierForm::Heightmap { heightmap } => {
            Modifier::Heightmap(HeightmapPlacementModifier { heightmap })
        }
        ModifierForm::HeightRange { height } => {
            Modifier::HeightRange(HeightRangePlacementModifier {
                height: read_height(&height)?,
            })
        }
        ModifierForm::Count { count } => Modifier::Count(CountPlacementModifier { count }),
        ModifierForm::CountOnEveryLayer { count } => {
            Modifier::CountOnEveryLayer(CountOnEveryLayerPlacementModifier { count })
        }
        ModifierForm::RarityFilter { chance } => {
            Modifier::RarityFilter(RarityFilterPlacementModifier {
                chance: chance.get(),
            })
        }
        ModifierForm::BlockPredicateFilter { predicate } => {
            Modifier::BlockPredicateFilter(BlockFilterPlacementModifier {
                predicate: read_predicate(&predicate)?,
            })
        }
        ModifierForm::SurfaceRelativeThresholdFilter {
            heightmap,
            min_inclusive,
            max_inclusive,
        } => Modifier::SurfaceRelativeThresholdFilter(SurfaceThresholdFilterPlacementModifier {
            heightmap,
            min_inclusive,
            max_inclusive,
        }),
        ModifierForm::SurfaceWaterDepthFilter { max_water_depth } => {
            Modifier::SurfaceWaterDepthFilter(SurfaceWaterDepthFilterPlacementModifier {
                max_water_depth,
            })
        }
        ModifierForm::NoiseBasedCount {
            noise_to_count_ratio: to_count_ratio,
            noise_factor: factor,
            noise_offset: offset,
        } => Modifier::NoiseBasedCount(NoiseBasedCountPlacementModifier {
            to_count_ratio,
            factor,
            offset,
        }),
        ModifierForm::NoiseThresholdCount {
            noise_level,
            below_noise,
            above_noise,
        } => Modifier::NoiseThresholdCount(NoiseThresholdCountPlacementModifier {
            noise_level,
            below_noise,
            above_noise,
        }),
        ModifierForm::EnvironmentScan {
            direction_of_search,
            target_condition,
            allowed_search_condition,
            max_steps,
        } => {
            let allowed = allowed_search_condition.as_ref().map(read_predicate);
            Modifier::EnvironmentScan(EnvironmentScanPlacementModifier {
                direction_of_search,
                target_condition: read_predicate(&target_condition)?,
                allowed_search_condition: allowed.transpose()?,
                max_steps,
            })
        }
        ModifierForm::RandomOffset {
            xz_spread,
            y_spread,
        } => Modifier::RandomOffset(RandomOffsetPlacementModifier {
            xz_spread,
            y_spread,
        }),
        ModifierForm::Offset { x, y, z } => Modifier::Offset(OffsetPlacementModifier { x, y, z }),
    })
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum HeightForm {
    Uniform {
        min_inclusive: YOffset,
        max_inclusive: YOffset,
    },
    Trapezoid {
        min_inclusive: YOffset,
        max_inclusive: YOffset,
        plateau: Option<i32>,
    },
    VeryBiasedToBottom {
        min_inclusive: YOffset,
        max_inclusive: YOffset,
        inner: Option<NonZero<u32>>,
    },
}

fn read_height(json: &Value) -> Read<HeightProvider> {
    Ok(match form(json, "type")? {
        HeightForm::Uniform {
            min_inclusive,
            max_inclusive,
        } => HeightProvider::Uniform(UniformHeightProvider {
            min_inclusive,
            max_inclusive,
        }),
        HeightForm::Trapezoid {
            min_inclusive,
            max_inclusive,
            plateau,
        } => HeightProvider::Trapezoid(TrapezoidHeightProvider {
            min_inclusive,
            max_inclusive,
            plateau,
        }),
        HeightForm::VeryBiasedToBottom {
            min_inclusive,
            max_inclusive,
            inner,
        } => HeightProvider::VeryBiasedToBottom(VeryBiasedToBottomHeightProvider {
            min_inclusive,
            max_inclusive,
            inner,
        }),
    })
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Names {
    One(String),
    Many(Vec<String>),
}

impl Names {
    fn read(self) -> MatchingBlocksWrapper {
        match self {
            Self::One(name) => MatchingBlocksWrapper::Single(name),
            Self::Many(names) => MatchingBlocksWrapper::Multiple(names),
        }
    }
}

#[derive(Default, Deserialize)]
struct FluidForm {
    source: Option<String>,
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum PredicateForm {
    True,
    /// Not tested yet, also for the features of vanilla.
    VolumeMatch,
    MatchingBlocks {
        offset: Option<[i32; 3]>,
        blocks: Names,
    },
    MatchingBlockTag {
        offset: Option<[i32; 3]>,
        tag: String,
    },
    MatchingFluids {
        offset: Option<[i32; 3]>,
        fluids: Names,
        #[serde(default)]
        state: FluidForm,
    },
    HasSturdyFace {
        offset: Option<[i32; 3]>,
        direction: BlockDirection,
    },
    Solid {
        offset: Option<[i32; 3]>,
    },
    Replaceable {
        offset: Option<[i32; 3]>,
    },
    WouldSurvive {
        offset: Option<[i32; 3]>,
        state: StateForm,
    },
    InsideWorldBounds {
        #[serde(default)]
        offset: [i32; 3],
    },
    HeightRange {
        min_inclusive: YOffset,
        max_inclusive: YOffset,
    },
    BelowHeightmap {
        heightmap: HeightMap,
    },
    AnyOf {
        predicates: Vec<Value>,
    },
    AllOf {
        predicates: Vec<Value>,
    },
    Not {
        predicate: Value,
    },
}

fn offset(offset: Option<[i32; 3]>) -> OffsetBlocksBlockPredicate {
    OffsetBlocksBlockPredicate {
        offset: offset.map(|[x, y, z]| Vector3::new(x, y, z)),
    }
}

pub(super) fn read_predicate(json: &Value) -> Read<BlockPredicate> {
    use BlockPredicate as Predicate;

    if let Some(tag) = json.as_str().and_then(|name| name.strip_prefix('#')) {
        return Ok(Predicate::MatchingBlockTag(MatchingBlockTagPredicate {
            offset: offset(None),
            tag: block_tag(tag)?,
        }));
    }
    if matches!(json.as_str(), Some("true" | "minecraft:true")) {
        return Ok(Predicate::AlwaysTrue);
    }
    let all = |predicates: Vec<Value>| predicates.iter().map(read_predicate).collect::<Read<_>>();
    Ok(match form(json, "type")? {
        PredicateForm::True | PredicateForm::VolumeMatch => Predicate::AlwaysTrue,
        PredicateForm::MatchingBlocks { offset: at, blocks } => {
            Predicate::MatchingBlocks(MatchingBlocksBlockPredicate {
                offset: offset(at),
                blocks: blocks.read(),
            })
        }
        PredicateForm::MatchingBlockTag { offset: at, tag } => {
            Predicate::MatchingBlockTag(MatchingBlockTagPredicate {
                offset: offset(at),
                tag: block_tag(&tag)?,
            })
        }
        PredicateForm::MatchingFluids {
            offset: at,
            fluids,
            state,
        } => Predicate::MatchingFluids(MatchingFluidsBlockPredicate {
            offset: offset(at),
            fluids: fluids.read(),
            source: state.source.map(|source| source == "true"),
        }),
        PredicateForm::HasSturdyFace {
            offset: at,
            direction,
        } => Predicate::HasSturdyFace(HasSturdyFacePredicate {
            offset: offset(at),
            direction,
        }),
        PredicateForm::Solid { offset: at } => {
            Predicate::Solid(SolidBlockPredicate { offset: offset(at) })
        }
        PredicateForm::Replaceable { offset: at } => {
            Predicate::Replaceable(ReplaceableBlockPredicate { offset: offset(at) })
        }
        PredicateForm::WouldSurvive { offset: at, state } => {
            Predicate::WouldSurvive(WouldSurviveBlockPredicate {
                offset: offset(at),
                state: state.read()?,
            })
        }
        PredicateForm::InsideWorldBounds { offset: [x, y, z] } => {
            Predicate::InsideWorldBounds(InsideWorldBoundsBlockPredicate {
                offset: Vector3::new(x, y, z),
            })
        }
        PredicateForm::HeightRange {
            min_inclusive,
            max_inclusive,
        } => Predicate::HeightRange(HeightRangeBlockPredicate {
            min_inclusive,
            max_inclusive,
        }),
        PredicateForm::BelowHeightmap { heightmap } => {
            Predicate::BelowHeightmap(BelowHeightmapBlockPredicate { heightmap })
        }
        PredicateForm::AnyOf { predicates } => Predicate::AnyOf(AnyOfBlockPredicate {
            predicates: all(predicates)?,
        }),
        PredicateForm::AllOf { predicates } => Predicate::AllOf(AllOfBlockPredicate {
            predicates: all(predicates)?,
        }),
        PredicateForm::Not { predicate } => Predicate::Not(NotBlockPredicate {
            predicate: Box::new(read_predicate(&predicate)?),
        }),
    })
}

#[derive(Deserialize)]
#[serde(tag = "predicate_type", rename_all = "snake_case")]
enum RuleForm {
    AlwaysTrue,
    BlockMatch {
        block: String,
    },
    BlockstateMatch {
        block_state: StateForm,
    },
    TagMatch {
        tag: String,
    },
    RandomBlockMatch {
        block: String,
        probability: f32,
    },
    RandomBlockstateMatch {
        block_state: StateForm,
        probability: f32,
    },
    AnyOf {
        rules: Vec<Value>,
    },
    AllOf {
        rules: Vec<Value>,
    },
    Not {
        rule: Value,
    },
    HeightMatch {
        min_inclusive: Option<i32>,
        max_inclusive: Option<i32>,
    },
}

fn read_rule(json: &Value) -> Read<RuleTest> {
    let all = |rules: Vec<Value>| rules.iter().map(read_rule).collect::<Read<_>>();
    Ok(match form(json, "predicate_type")? {
        RuleForm::AlwaysTrue => RuleTest::AlwaysTrue,
        RuleForm::BlockMatch { block: name } => RuleTest::BlockMatch(BlockMatchRuleTest {
            block: block(&name)?.id,
        }),
        RuleForm::BlockstateMatch { block_state } => {
            RuleTest::BlockStateMatch(BlockStateMatchRuleTest {
                block_state: block_state.read()?.get_state_id(),
            })
        }
        RuleForm::TagMatch { tag } => RuleTest::TagMatch(TagMatchRuleTest {
            tag: block_tag(&tag)?,
        }),
        RuleForm::RandomBlockMatch {
            block: name,
            probability,
        } => RuleTest::RandomBlockMatch(RandomBlockMatchRuleTest {
            block: block(&name)?.id,
            probability,
        }),
        RuleForm::RandomBlockstateMatch {
            block_state,
            probability,
        } => RuleTest::RandomBlockStateMatch(RandomBlockStateMatchRuleTest {
            block_state: block_state.read()?.get_state_id(),
            probability,
        }),
        RuleForm::AnyOf { rules } => RuleTest::AnyOf(all(rules)?),
        RuleForm::AllOf { rules } => RuleTest::AllOf(all(rules)?),
        RuleForm::Not { rule } => RuleTest::Not(Box::new(read_rule(&rule)?)),
        RuleForm::HeightMatch {
            min_inclusive,
            max_inclusive,
        } => RuleTest::HeightMatch {
            min_inclusive: min_inclusive.unwrap_or(i32::MIN),
            max_inclusive: max_inclusive.unwrap_or(i32::MAX),
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vanilla(folder: &str) -> BTreeMap<String, Value> {
        let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../assets/datapack/data/minecraft/worldgen")
            .join(folder);
        let files = std::fs::read_dir(folder).unwrap();
        let files = files.map(|file| file.unwrap().path());
        let files = files.filter(|path| path.is_file()).map(|path| {
            let json = std::fs::read_to_string(&path).unwrap();
            let name = path.file_stem().unwrap().to_string_lossy().into_owned();
            (name, serde_json::from_str(&json).unwrap())
        });
        files.collect()
    }

    #[test]
    #[cfg_attr(target_os = "android", ignore = "the emulator has no source tree")]
    fn the_files_of_vanilla_place_like_the_built_in_features() {
        let mut compared = 0;
        for (name, json) in vanilla("placed_feature") {
            // Features of other kinds can only be used by name.
            if !json["feature"].is_string() {
                continue;
            }
            let read = read_placed(&json, Packs::new(&Files::default()));
            let read = read.unwrap_or_else(|error| panic!("{name}: {error}"));
            let built_in = &PLACED_FEATURES[&PlacedName::from_name(&name).unwrap()];
            let (read, built_in) = (&read.placement, &built_in.placement);
            assert_eq!(format!("{read:?}"), format!("{built_in:?}"), "{name}");
            compared += 1;
        }
        assert!(compared > 100, "{compared}");
    }

    #[test]
    #[cfg_attr(target_os = "android", ignore = "the emulator has no source tree")]
    fn the_ores_of_vanilla_are_like_the_built_in_ones() {
        let mut compared = 0;
        for (name, json) in vanilla("feature") {
            let kind = json["type"].as_str().unwrap_or_default();
            if !matches!(plain(kind), "ore" | "scattered_ore") {
                continue;
            }
            let built_in = &CONFIGURED_FEATURES[&FeatureName::from_name(&name).unwrap()];
            let read = read_configured(&json, Packs::new(&Files::default())).unwrap();
            let summary = |feature: &ConfiguredFeature| match feature {
                ConfiguredFeature::Ore(ore) => format!(
                    "{} {} {:?}",
                    ore.size, ore.discard_chance_on_air_exposure, ore.targets
                ),
                ConfiguredFeature::ScatteredOre(ore) => format!(
                    "scattered {} {} {:?}",
                    ore.size, ore.discard_chance_on_air_exposure, ore.targets
                ),
                _ => String::new(),
            };
            assert_eq!(summary(&read), summary(built_in), "{name}");
            compared += 1;
        }
        assert!(compared > 20, "{compared}");
    }

    #[test]
    fn the_trees_of_vanilla_are_like_the_built_in_ones() {
        let files = Files {
            providers: vanilla("block_state_provider"),
            ..Files::default()
        };
        let mut compared = 0;
        for (name, json) in vanilla("feature") {
            let text = json.to_string();
            // Roots, and what the server does not have yet.
            let others = ["root_placer", "upwards_branching", "shelf_mushroom"];
            if plain(json["type"].as_str().unwrap_or_default()) != "tree"
                || others.iter().any(|other| text.contains(other))
            {
                continue;
            }
            let read = read_configured(&json, Packs::new(&files));
            let read = read.unwrap_or_else(|error| panic!("{name}: {error}"));
            let built_in = &CONFIGURED_FEATURES[&FeatureName::from_name(&name).unwrap()];
            let summary = |feature: &ConfiguredFeature| {
                let ConfiguredFeature::Tree(tree) = feature else {
                    return String::new();
                };
                let (trunk, leaves) = (&tree.trunk_placer, &tree.foliage_placer);
                let decorators = tree.decorators.iter().map(std::mem::discriminant);
                format!(
                    "{:?} {:?} {:?} {:?} {:?} {:?} {}",
                    (trunk.base_height, trunk.height_rand_a, trunk.height_rand_b),
                    std::mem::discriminant(&trunk.r#type),
                    (&leaves.radius, &leaves.offset),
                    std::mem::discriminant(&leaves.r#type),
                    decorators.collect::<Vec<_>>(),
                    (0..9)
                        .map(|y| tree.minimum_size.r#type.get_radius(9, y))
                        .collect::<Vec<_>>(),
                    tree.ignore_vines,
                )
            };
            assert_eq!(summary(&read), summary(built_in), "{name}");
            assert!(!summary(&read).is_empty());
            compared += 1;
        }
        assert!(compared > 25, "{compared}");
    }

    #[test]
    fn features_of_packs_can_be_chosen() {
        let choose = |feature: &str| {
            serde_json::json!({
                "type": "random_selector",
                "features": [{"chance": 0.5, "feature": feature}],
                "default": "minecraft:oak"
            })
        };
        let pile = serde_json::json!({
            "type": "block_pile",
            "state_provider": {"type": "weighted", "entries": [
                {"data": "minecraft:stone", "weight": 1},
                {"data": {"id": "minecraft:dirt"}, "weight": 2}
            ]}
        });
        let files = Files {
            placed: BTreeMap::from([
                ("kit:pile".into(), serde_json::json!({"feature": pile})),
                (
                    "kit:loop".into(),
                    serde_json::json!({"feature": choose("kit:loop")}),
                ),
            ]),
            ..Files::default()
        };
        let read = |feature: &str| read_configured(&choose(feature), Packs::new(&files));
        let Ok(ConfiguredFeature::RandomSelector(selector)) = read("kit:pile") else {
            panic!("not read");
        };
        let pile = selector.features[0].feature.get().unwrap();
        let Feature::Inlined(pile) = &pile.feature else {
            panic!("not the one of the pack");
        };
        assert!(matches!(&**pile, ConfiguredFeature::BlockPile(_)));
        assert!(
            read("kit:loop")
                .err()
                .unwrap()
                .contains("inside of each other")
        );
        assert!(read("kit:none").err().unwrap().contains("kit:none"));
    }

    #[test]
    fn a_wrong_file_says_what_is_wrong() {
        let read = |feature: &str| {
            let json = serde_json::json!({"feature": feature, "placement": []});
            let configured = BTreeMap::from([
                (
                    "kit:unknown_kind".to_owned(),
                    serde_json::json!({"type": "kit:kind"}),
                ),
                (
                    "kit:unknown_block".to_owned(),
                    serde_json::json!({"type": "simple_block", "to_place": "kit:none"}),
                ),
            ]);
            let files = Files {
                configured,
                ..Files::default()
            };
            let read = read_placed(&json, Packs::new(&files));
            read.err().unwrap_or_default()
        };
        assert!(read("kit:none").contains("there is no feature kit:none"));
        assert!(read("kit:unknown_kind").contains("kit:kind"));
        assert!(read("kit:unknown_block").contains("there is no block kit:none"));
        assert_eq!(read("minecraft:ore_iron"), "");
    }
}
