//! Trees, plants and choices between features from data packs and mods, in vanilla's file format.
use pumpkin_data::BlockDirection;
use pumpkin_data::block_properties::PropertyKey;
use pumpkin_data::placed_feature::PlacedFeature as PlacedName;
use pumpkin_util::math::int_provider::IntProvider;
use pumpkin_util::math::pool::Weighted;
use pumpkin_util::math::vertical_surface_type::VerticalSurfaceType;
use serde::Deserialize;
use serde_json::{Value, json};

use super::configured_features::ConfiguredFeature;
use super::features::block_column::{BlockColumnFeature, Layer};
use super::features::block_pile::BlockPileFeature;
use super::features::disk::DiskFeature;
use super::features::fallen_tree::FallenTreeFeature;
use super::features::overlay::OverlayFeature;
use super::features::random_boolean_selector::RandomBooleanFeature;
use super::features::random_selector::{RandomFeature, RandomFeatureEntry};
use super::features::simple_random_selector::SimpleRandomFeature;
use super::features::vegetation_patch::VegetationPatchFeature;
use super::features::weighted_random_selector::{
    WeightedRandomFeature, WeightedRandomFeatureEntry,
};
use super::pack_features::{Packs, Read, StateForm, form, plain, read_placed, read_predicate};
use super::pack_trees::{TreeForm, decorators, read_tree};
use super::placed_features::{PlacedFeature, PlacedFeatureWrapper};
use crate::generation::block_state_provider::{
    BlockStateProvider, BlockStateRule, PillarBlockStateProvider, RandomizedIntBlockStateProvider,
    RuleBasedBlockStateProvider, SimpleStateProvider, WeightedBlockStateProvider,
};

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum PlantForm {
    Tree(Box<TreeForm>),
    FallenTree {
        trunk_provider: Value,
        log_length: IntProvider,
        #[serde(default)]
        stump_decorators: Vec<Value>,
        #[serde(default)]
        log_decorators: Vec<Value>,
    },
    BlockPile {
        state_provider: Value,
    },
    BlockColumn {
        layers: Vec<LayerForm>,
        direction: BlockDirection,
        allowed_placement: Value,
        prioritize_tip: bool,
    },
    Disk {
        state_provider: Value,
        target: Value,
        radius: IntProvider,
        half_height: i32,
    },
    VegetationPatch(Box<PatchForm>),
    Overlay {
        features: Vec<Value>,
    },
    Sequence {
        features: Vec<Value>,
    },
}

#[derive(Deserialize)]
#[serde(tag = "type")]
enum ChoiceForm {
    #[serde(rename = "random_selector")]
    Random {
        features: Vec<ChanceForm>,
        default: Value,
    },
    #[serde(rename = "simple_random_selector")]
    Simple { features: Vec<Value> },
    #[serde(rename = "weighted_random_selector")]
    Weighted { features: Vec<WeightForm> },
    #[serde(rename = "random_boolean_selector")]
    Boolean {
        feature_true: Value,
        feature_false: Value,
    },
}

/// Those that `PlantForm` and `ChoiceForm` can read.
const KINDS: [&str; 12] = [
    "tree",
    "fallen_tree",
    "block_pile",
    "block_column",
    "disk",
    "vegetation_patch",
    "random_selector",
    "simple_random_selector",
    "weighted_random_selector",
    "random_boolean_selector",
    "overlay",
    "sequence",
];

#[derive(Deserialize)]
struct LayerForm {
    height: IntProvider,
    provider: Value,
}

#[derive(Deserialize)]
struct ChanceForm {
    feature: Value,
    chance: f32,
}

#[derive(Deserialize)]
struct WeightForm {
    data: Value,
    weight: i32,
}

#[derive(Deserialize)]
struct PatchForm {
    replaceable: Value,
    ground_state: Value,
    vegetation_feature: Value,
    surface: VerticalSurfaceType,
    depth: IntProvider,
    extra_bottom_block_chance: f32,
    vertical_range: i32,
    vegetation_chance: f32,
    xz_radius: IntProvider,
    extra_edge_column_chance: f32,
}

/// Reads a feature of one of these kinds. There is nothing for the others.
pub(super) fn read(json: &Value, packs: Packs<'_>) -> Read<Option<ConfiguredFeature>> {
    let kind = json.get("type").and_then(Value::as_str).unwrap_or_default();
    if !KINDS.contains(&plain(kind)) {
        return Ok(None);
    }
    let packs = packs.deeper()?;
    if kind.ends_with("_selector") {
        return read_choice(form(json, "type")?, packs).map(Some);
    }
    let provider = |json: &Value| read_provider(json, packs);
    let choices = |features: Vec<Value>| {
        let features = features.iter().map(|json| choice(json, packs));
        let features = features.collect::<Read<_>>()?;
        Ok::<_, String>(OverlayFeature { features })
    };
    Ok(Some(match form(json, "type")? {
        PlantForm::Tree(form) => ConfiguredFeature::Tree(Box::new(read_tree(&form, packs)?)),
        PlantForm::FallenTree {
            trunk_provider,
            log_length,
            stump_decorators,
            log_decorators,
        } => ConfiguredFeature::FallenTree(FallenTreeFeature {
            trunk_provider: provider(&trunk_provider)?,
            log_length,
            stump_decorators: decorators(&stump_decorators, packs)?,
            log_decorators: decorators(&log_decorators, packs)?,
        }),
        PlantForm::BlockPile { state_provider } => ConfiguredFeature::BlockPile(BlockPileFeature {
            state_provider: provider(&state_provider)?,
        }),
        PlantForm::BlockColumn {
            layers,
            direction,
            allowed_placement,
            prioritize_tip,
        } => {
            let layers = layers.into_iter().map(|form| {
                Ok(Layer {
                    height: form.height,
                    provider: provider(&form.provider)?,
                })
            });
            ConfiguredFeature::BlockColumn(BlockColumnFeature {
                layers: layers.collect::<Read<_>>()?,
                direction,
                allowed_placement: read_predicate(&allowed_placement)?,
                prioritize_tip,
            })
        }
        PlantForm::Disk {
            state_provider,
            target,
            radius,
            half_height,
        } => ConfiguredFeature::Disk(DiskFeature {
            state_provider: provider(&state_provider)?,
            target: read_predicate(&target)?,
            radius,
            half_height,
        }),
        PlantForm::VegetationPatch(form) => {
            ConfiguredFeature::VegetationPatch(read_patch(*form, packs)?)
        }
        PlantForm::Overlay { features } => ConfiguredFeature::Overlay(choices(features)?),
        PlantForm::Sequence { features } => ConfiguredFeature::Sequence(choices(features)?),
    }))
}

fn read_choice(form: ChoiceForm, packs: Packs<'_>) -> Read<ConfiguredFeature> {
    Ok(match form {
        ChoiceForm::Random { features, default } => {
            let features = features.into_iter().map(|form| {
                Ok(RandomFeatureEntry {
                    feature: choice(&form.feature, packs)?,
                    chance: form.chance,
                })
            });
            ConfiguredFeature::RandomSelector(RandomFeature {
                features: features.collect::<Read<_>>()?,
                default: Box::new(choice(&default, packs)?),
            })
        }
        ChoiceForm::Simple { features } => {
            if features.is_empty() {
                return Err("there is no feature to choose".into());
            }
            let features = features.iter().map(|json| whole(json, packs));
            ConfiguredFeature::SimpleRandomSelector(SimpleRandomFeature {
                features: features.collect::<Read<_>>()?,
            })
        }
        ChoiceForm::Weighted { features } => {
            let total_weight = total(features.iter().map(|form| form.weight))?;
            let features = features.into_iter().map(|form| {
                Ok(WeightedRandomFeatureEntry {
                    feature: choice(&form.data, packs)?,
                    weight: form.weight,
                })
            });
            ConfiguredFeature::WeightedRandomSelector(WeightedRandomFeature {
                features: features.collect::<Read<_>>()?,
                total_weight,
            })
        }
        ChoiceForm::Boolean {
            feature_true,
            feature_false,
        } => ConfiguredFeature::RandomBooleanSelector(RandomBooleanFeature {
            feature_true: Box::new(choice(&feature_true, packs)?),
            feature_false: Box::new(choice(&feature_false, packs)?),
        }),
    })
}

fn read_patch(form: PatchForm, packs: Packs<'_>) -> Read<VegetationPatchFeature> {
    Ok(VegetationPatchFeature {
        replaceable: read_predicate(&form.replaceable)?,
        ground_state: read_provider(&form.ground_state, packs)?,
        vegetation_feature: Box::new(whole(&form.vegetation_feature, packs)?),
        surface: form.surface,
        depth: form.depth,
        extra_bottom_block_chance: form.extra_bottom_block_chance,
        vertical_range: form.vertical_range,
        vegetation_chance: form.vegetation_chance,
        xz_radius: form.xz_radius,
        extra_edge_column_chance: form.extra_edge_column_chance,
    })
}

/// The sum of weights, which is more than 0.
fn total(mut weights: impl Iterator<Item = i32>) -> Read<i32> {
    let sum = weights.try_fold(0i32, |sum, weight| {
        sum.checked_add(weight).filter(|_| weight >= 0)
    });
    sum.filter(|sum| *sum > 0)
        .ok_or_else(|| "the weights are wrong".into())
}

/// A placed feature that is written out, or that is in a file of a pack.
fn whole(json: &Value, packs: Packs<'_>) -> Read<PlacedFeature> {
    let Value::String(name) = json else {
        return read_placed(json, packs);
    };
    let own = packs.placed(name);
    let own = own.ok_or_else(|| format!("no pack has the placed feature {name}"))?;
    read_placed(own, packs)
}

fn choice(json: &Value, packs: Packs<'_>) -> Read<PlacedFeatureWrapper> {
    if let Value::String(name) = json
        && packs.placed(name).is_none()
        && let Some(name) = PlacedName::from_name(plain(name))
    {
        return Ok(PlacedFeatureWrapper::Named(name));
    }
    whole(json, packs).map(PlacedFeatureWrapper::Direct)
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum ProviderForm {
    #[serde(alias = "simple_state_provider")]
    Simple { state: StateForm },
    #[serde(alias = "weighted_state_provider")]
    Weighted { entries: Vec<WeightedState> },
    #[serde(alias = "rotated_block_provider")]
    Rotated { state: StateForm },
    #[serde(alias = "rule_based_state_provider")]
    RuleBased {
        fallback: Option<Value>,
        rules: Vec<RuleForm>,
    },
    #[serde(alias = "randomized_int_state_provider")]
    RandomizedInt {
        source: Value,
        property: String,
        values: IntProvider,
    },
}

#[derive(Deserialize)]
struct WeightedState {
    data: StateForm,
    weight: i32,
}

#[derive(Deserialize)]
struct RuleForm {
    if_true: Value,
    then: Value,
}

/// Reads what chooses the blocks: a state, one of the kinds above, or the name of a file.
pub(super) fn read_provider(json: &Value, packs: Packs<'_>) -> Read<BlockStateProvider> {
    if let Value::String(name) = json {
        if let Some(own) = packs.provider(name) {
            return read_provider(own, packs.deeper()?);
        }
        let ground = match plain(name) {
            "soil_beneath_tree" => json!({
                "type": "rule_based",
                "rules": [{
                    "if_true": {
                        "type": "not",
                        "predicate": "#minecraft:cannot_replace_below_tree_trunk"
                    },
                    "then": "minecraft:dirt"
                }]
            }),
            "podzol_beneath_tree" => json!({
                "type": "rule_based",
                "rules": [{
                    "if_true": "#minecraft:beneath_tree_podzol_replaceable",
                    "then": "minecraft:podzol"
                }]
            }),
            // The name of a block.
            _ => Value::Null,
        };
        if !ground.is_null() {
            return read_provider(&ground, packs.deeper()?);
        }
    }
    if json.get("type").is_none() {
        let state = StateForm::deserialize(json).map_err(|error| error.to_string())?;
        return simple(state);
    }
    Ok(match form(json, "type")? {
        ProviderForm::Simple { state } => return simple(state),
        ProviderForm::Rotated { state } => BlockStateProvider::Pillar(PillarBlockStateProvider {
            state: state.read()?.get_state(),
        }),
        ProviderForm::Weighted { entries } => {
            total(entries.iter().map(|entry| entry.weight))?;
            let entries = entries.into_iter().map(|entry| {
                Ok(Weighted {
                    data: entry.data.read()?.get_state(),
                    weight: entry.weight,
                })
            });
            BlockStateProvider::Weighted(WeightedBlockStateProvider {
                entries: entries.collect::<Read<_>>()?,
            })
        }
        ProviderForm::RandomizedInt {
            source,
            property,
            values,
        } => {
            let key = PropertyKey::from_str(&property);
            BlockStateProvider::RandomizedInt(RandomizedIntBlockStateProvider {
                source: Box::new(read_provider(&source, packs.deeper()?)?),
                property: key.ok_or_else(|| format!("there is no property {property}"))?,
                values,
            })
        }
        ProviderForm::RuleBased { fallback, rules } => {
            let packs = packs.deeper()?;
            let rules = rules.into_iter().map(|rule| {
                Ok(BlockStateRule {
                    if_true: read_predicate(&rule.if_true)?,
                    then: read_provider(&rule.then, packs)?,
                })
            });
            let fallback = fallback.map(|json| read_provider(&json, packs));
            BlockStateProvider::Rule(RuleBasedBlockStateProvider {
                fallback: fallback.transpose()?.map(Box::new),
                rules: rules.collect::<Read<_>>()?,
            })
        }
    })
}

fn simple(state: StateForm) -> Read<BlockStateProvider> {
    let state = state.read()?.get_state();
    Ok(BlockStateProvider::Simple(SimpleStateProvider { state }))
}
