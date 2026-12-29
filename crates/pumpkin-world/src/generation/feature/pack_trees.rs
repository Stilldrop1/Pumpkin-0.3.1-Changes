//! Trees from data packs and mods, in vanilla's file format.
use pumpkin_data::BlockDirection;
use pumpkin_util::math::int_provider::{IntProvider, UniformIntProvider};
use serde::Deserialize;
use serde_json::Value;

use super::features::tree::TreeFeature;
use super::features::tree::decorator::{
    TreeDecorator, alter_ground::AlterGroundTreeDecorator,
    attached_to_leaves::AttachedToLeavesTreeDecorator,
    attached_to_logs::AttachedToLogsTreeDecorator, beehive::BeehiveTreeDecorator,
    cocoa::CocoaTreeDecorator, creaking_heart::CreakingHeartTreeDecorator,
    leave_vine::LeavesVineTreeDecorator, pale_moss::PaleMossTreeDecorator,
    place_on_ground::PlaceOnGroundTreeDecorator, trunk_vine::TrunkVineTreeDecorator,
};
use super::features::tree::foliage::{
    FoliagePlacer, FoliageType, acacia::AcaciaFoliagePlacer, blob::BlobFoliagePlacer,
    bush::BushFoliagePlacer, cherry::CherryFoliagePlacer, dark_oak::DarkOakFoliagePlacer,
    fancy::LargeOakFoliagePlacer, jungle::JungleFoliagePlacer, mega_pine::MegaPineFoliagePlacer,
    pine::PineFoliagePlacer, poplar::PoplarFoliagePlacer, random_spread::RandomSpreadFoliagePlacer,
    spruce::SpruceFoliagePlacer,
};
use super::features::tree::trunk::{
    TrunkPlacer, TrunkType, bending::BendingTrunkPlacer, cherry::CherryTrunkPlacer,
    dark_oak::DarkOakTrunkPlacer, fancy::FancyTrunkPlacer, forking::ForkingTrunkPlacer,
    giant::GiantTrunkPlacer, mega_jungle::MegaJungleTrunkPlacer, poplar::PoplarTrunkPlacer,
    straight::StraightTrunkPlacer,
};
use super::pack_features::{Packs, Read, form};
use super::pack_plants::read_provider;
use super::size::{FeatureSize, FeatureSizeType, ThreeLayersFeatureSize, TwoLayersFeatureSize};

#[derive(Deserialize)]
pub(super) struct TreeForm {
    trunk_provider: Value,
    trunk_placer: Value,
    foliage_provider: Value,
    foliage_placer: Value,
    minimum_size: Value,
    #[serde(default)]
    ignore_vines: bool,
    #[serde(default)]
    decorators: Vec<Value>,
    below_trunk_provider: Value,
    root_placer: Option<Value>,
}

pub(super) fn read_tree(form: &TreeForm, packs: Packs<'_>) -> Read<TreeFeature> {
    if form.root_placer.is_some() {
        return Err("trees with roots can only be used by the names of vanilla".into());
    }
    let provider = |json: &Value| read_provider(json, packs);
    Ok(TreeFeature {
        trunk_provider: provider(&form.trunk_provider)?,
        trunk_placer: read_trunk(&form.trunk_placer)?,
        foliage_provider: provider(&form.foliage_provider)?,
        foliage_placer: read_foliage(&form.foliage_placer)?,
        minimum_size: read_size(&form.minimum_size)?,
        ignore_vines: form.ignore_vines,
        decorators: decorators(&form.decorators, packs)?,
        below_trunk_provider: provider(&form.below_trunk_provider)?,
        root_placer: None,
    })
}

#[derive(Deserialize)]
struct HeightForm {
    base_height: u8,
    height_rand_a: u8,
    height_rand_b: u8,
}

#[derive(Deserialize)]
#[serde(tag = "type")]
enum TrunkForm {
    #[serde(rename = "straight_trunk_placer")]
    Straight,
    #[serde(rename = "forking_trunk_placer")]
    Forking,
    #[serde(rename = "giant_trunk_placer")]
    Giant,
    #[serde(rename = "mega_jungle_trunk_placer")]
    MegaJungle,
    #[serde(rename = "dark_oak_trunk_placer")]
    DarkOak,
    #[serde(rename = "fancy_trunk_placer")]
    Fancy,
    #[serde(rename = "bending_trunk_placer")]
    Bending {
        #[serde(default = "one")]
        min_height_for_leaves: u32,
        bend_length: IntProvider,
    },
    #[serde(rename = "cherry_trunk_placer")]
    Cherry {
        branch_count: IntProvider,
        branch_horizontal_length: IntProvider,
        branch_start_offset_from_top: UniformIntProvider,
        branch_end_offset_from_top: IntProvider,
    },
    #[serde(rename = "poplar_trunk_placer")]
    Poplar {
        trunk_height_above_branches: IntProvider,
        branch_amount: IntProvider,
    },
}

const fn one() -> u32 {
    1
}

fn read_trunk(json: &Value) -> Read<TrunkPlacer> {
    let height = HeightForm::deserialize(json).map_err(|error| error.to_string())?;
    let kind = match form(json, "type")? {
        TrunkForm::Straight => TrunkType::Straight(StraightTrunkPlacer),
        TrunkForm::Forking => TrunkType::Forking(ForkingTrunkPlacer),
        TrunkForm::Giant => TrunkType::Giant(GiantTrunkPlacer),
        TrunkForm::MegaJungle => TrunkType::MegaJungle(MegaJungleTrunkPlacer),
        TrunkForm::DarkOak => TrunkType::DarkOak(DarkOakTrunkPlacer),
        TrunkForm::Fancy => TrunkType::Fancy(FancyTrunkPlacer),
        TrunkForm::Bending {
            min_height_for_leaves,
            bend_length,
        } => TrunkType::Bending(BendingTrunkPlacer {
            min_height_for_leaves,
            bend_length,
        }),
        TrunkForm::Cherry {
            branch_count: count,
            branch_horizontal_length: horizontal_length,
            branch_start_offset_from_top: start_offset_from_top,
            branch_end_offset_from_top: end_offset_from_top,
        } => TrunkType::Cherry(CherryTrunkPlacer {
            count,
            horizontal_length,
            start_offset_from_top,
            end_offset_from_top,
        }),
        TrunkForm::Poplar {
            trunk_height_above_branches,
            branch_amount,
        } => TrunkType::Poplar(PoplarTrunkPlacer {
            trunk_height_above_branches,
            branch_amount,
        }),
    };
    Ok(TrunkPlacer {
        base_height: height.base_height,
        height_rand_a: height.height_rand_a,
        height_rand_b: height.height_rand_b,
        r#type: kind,
    })
}

#[derive(Deserialize)]
struct RadiusForm {
    radius: IntProvider,
    offset: IntProvider,
}

#[derive(Deserialize)]
#[serde(tag = "type")]
enum FoliageForm {
    #[serde(rename = "blob_foliage_placer")]
    Blob { height: i32 },
    #[serde(rename = "spruce_foliage_placer")]
    Spruce { trunk_height: IntProvider },
    #[serde(rename = "pine_foliage_placer")]
    Pine { height: IntProvider },
    #[serde(rename = "acacia_foliage_placer")]
    Acacia,
    #[serde(rename = "bush_foliage_placer")]
    Bush { height: i32 },
    #[serde(rename = "fancy_foliage_placer")]
    Fancy { height: i32 },
    #[serde(rename = "jungle_foliage_placer")]
    Jungle { height: i32 },
    #[serde(rename = "mega_pine_foliage_placer")]
    MegaPine { crown_height: IntProvider },
    #[serde(rename = "dark_oak_foliage_placer")]
    DarkOak,
    #[serde(rename = "random_spread_foliage_placer")]
    RandomSpread {
        foliage_height: IntProvider,
        leaf_placement_attempts: i32,
    },
    #[serde(rename = "cherry_foliage_placer")]
    Cherry {
        height: IntProvider,
        wide_bottom_layer_hole_chance: f32,
        corner_hole_chance: f32,
        hanging_leaves_chance: f32,
        hanging_leaves_extension_chance: f32,
    },
    #[serde(rename = "poplar_foliage_placer")]
    Poplar {
        height: IntProvider,
        side_hole_chance: f32,
    },
}

fn read_foliage(json: &Value) -> Read<FoliagePlacer> {
    let size = RadiusForm::deserialize(json).map_err(|error| error.to_string())?;
    let kind = match form(json, "type")? {
        FoliageForm::Blob { height } => FoliageType::Blob(BlobFoliagePlacer { height }),
        FoliageForm::Spruce { trunk_height } => {
            FoliageType::Spruce(SpruceFoliagePlacer { trunk_height })
        }
        FoliageForm::Pine { height } => FoliageType::Pine(PineFoliagePlacer { height }),
        FoliageForm::Acacia => FoliageType::Acacia(AcaciaFoliagePlacer),
        FoliageForm::Bush { height } => FoliageType::Bush(BushFoliagePlacer { height }),
        FoliageForm::Fancy { height } => FoliageType::Fancy(LargeOakFoliagePlacer { height }),
        FoliageForm::Jungle { height } => FoliageType::Jungle(JungleFoliagePlacer { height }),
        FoliageForm::MegaPine { crown_height } => {
            FoliageType::MegaPine(MegaPineFoliagePlacer { crown_height })
        }
        FoliageForm::DarkOak => FoliageType::DarkOak(DarkOakFoliagePlacer),
        FoliageForm::RandomSpread {
            foliage_height,
            leaf_placement_attempts,
        } => FoliageType::RandomSpread(RandomSpreadFoliagePlacer {
            foliage_height,
            leaf_placement_attempts,
        }),
        FoliageForm::Cherry {
            height,
            wide_bottom_layer_hole_chance,
            corner_hole_chance,
            hanging_leaves_chance,
            hanging_leaves_extension_chance,
        } => FoliageType::Cherry(CherryFoliagePlacer {
            height,
            wide_bottom_layer_hole_chance,
            corner_hole_chance,
            hanging_leaves_chance,
            hanging_leaves_extension_chance,
        }),
        FoliageForm::Poplar {
            height,
            side_hole_chance,
        } => FoliageType::Poplar(PoplarFoliagePlacer {
            height,
            side_hole_chance,
        }),
    };
    Ok(FoliagePlacer {
        radius: size.radius,
        offset: size.offset,
        r#type: kind,
    })
}

#[derive(Deserialize)]
struct SizeForm {
    r#type: String,
    min_clipped_height: Option<u8>,
    limit: Option<u8>,
    upper_limit: Option<u8>,
    lower_size: Option<u8>,
    middle_size: Option<u8>,
    upper_size: Option<u8>,
}

fn read_size(json: &Value) -> Read<FeatureSize> {
    let form: SizeForm = form(json, "type")?;
    let limit = form.limit.unwrap_or(1);
    let lower_size = form.lower_size.unwrap_or(0);
    let upper_size = form.upper_size.unwrap_or(1);
    let kind = match form.r#type.as_str() {
        "two_layers_feature_size" => FeatureSizeType::TwoLayersFeatureSize(TwoLayersFeatureSize {
            limit,
            lower_size,
            upper_size,
        }),
        "three_layers_feature_size" => {
            FeatureSizeType::ThreeLayersFeatureSize(ThreeLayersFeatureSize {
                limit,
                upper_limit: form.upper_limit.unwrap_or(1),
                lower_size,
                middle_size: form.middle_size.unwrap_or(1),
                upper_size,
            })
        }
        other => return Err(format!("there is no size of trees {other}")),
    };
    Ok(FeatureSize {
        min_clipped_height: form.min_clipped_height,
        r#type: kind,
    })
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum DecoratorForm {
    TrunkVine,
    LeaveVine {
        probability: f32,
    },
    Cocoa {
        probability: f32,
    },
    Beehive {
        probability: f32,
    },
    CreakingHeart {
        probability: f32,
    },
    AlterGround {
        provider: Value,
    },
    AttachedToLogs {
        probability: f32,
        block_provider: Value,
        directions: Vec<BlockDirection>,
    },
    AttachedToLeaves {
        probability: f32,
        exclusion_radius_xz: i32,
        exclusion_radius_y: i32,
        block_provider: Value,
        required_empty_blocks: i32,
        directions: Vec<BlockDirection>,
    },
    PlaceOnGround {
        #[serde(default = "tries")]
        tries: i32,
        #[serde(default = "two")]
        radius: i32,
        #[serde(default = "one_block")]
        height: i32,
        block_state_provider: Value,
    },
    PaleMoss {
        leaves_probability: f32,
        trunk_probability: f32,
        ground_probability: f32,
    },
}

const fn tries() -> i32 {
    128
}

const fn two() -> i32 {
    2
}

const fn one_block() -> i32 {
    1
}

pub(super) fn decorators(json: &[Value], packs: Packs<'_>) -> Read<Vec<TreeDecorator>> {
    json.iter().map(|json| decorator(json, packs)).collect()
}

fn decorator(json: &Value, packs: Packs<'_>) -> Read<TreeDecorator> {
    let provider = |json: &Value| read_provider(json, packs);
    Ok(match form(json, "type")? {
        DecoratorForm::TrunkVine => TreeDecorator::TrunkVine(TrunkVineTreeDecorator),
        DecoratorForm::LeaveVine { probability } => {
            TreeDecorator::LeaveVine(LeavesVineTreeDecorator { probability })
        }
        DecoratorForm::Cocoa { probability } => {
            TreeDecorator::Cocoa(CocoaTreeDecorator { probability })
        }
        DecoratorForm::Beehive { probability } => {
            TreeDecorator::Beehive(BeehiveTreeDecorator { probability })
        }
        DecoratorForm::CreakingHeart { probability } => {
            TreeDecorator::CreakingHeart(CreakingHeartTreeDecorator { probability })
        }
        DecoratorForm::AlterGround { provider: json } => {
            TreeDecorator::AlterGround(AlterGroundTreeDecorator {
                provider: provider(&json)?,
            })
        }
        DecoratorForm::AttachedToLogs {
            probability,
            block_provider,
            directions,
        } => TreeDecorator::AttachedToLogs(AttachedToLogsTreeDecorator {
            probability,
            block_provider: provider(&block_provider)?,
            directions,
        }),
        DecoratorForm::AttachedToLeaves {
            probability,
            exclusion_radius_xz,
            exclusion_radius_y,
            block_provider,
            required_empty_blocks,
            directions,
        } => TreeDecorator::AttachedToLeaves(AttachedToLeavesTreeDecorator {
            probability,
            exclusion_radius_xz,
            exclusion_radius_y,
            block_provider: provider(&block_provider)?,
            required_empty_blocks,
            directions,
        }),
        DecoratorForm::PlaceOnGround {
            tries,
            radius,
            height,
            block_state_provider,
        } => TreeDecorator::PlaceOnGround(PlaceOnGroundTreeDecorator {
            tries,
            radius,
            height,
            block_state_provider: provider(&block_state_provider)?,
        }),
        DecoratorForm::PaleMoss {
            leaves_probability,
            trunk_probability,
            ground_probability,
        } => TreeDecorator::PaleMoss(PaleMossTreeDecorator {
            leaves_probability,
            trunk_probability,
            ground_probability,
        }),
    })
}
