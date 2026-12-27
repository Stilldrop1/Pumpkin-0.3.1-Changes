//! Reads carvers of data packs and mods, which use vanilla's file format.
use pumpkin_data::carver::{
    CanyonCarverConfig, CanyonShapeConfig, CarverAdditionalConfig, CarverConfig, CaveCarverConfig,
    HeightProvider, TrapezoidHeightProvider, UniformHeightProvider,
    VeryBiasedToBottomHeightProvider,
};
use pumpkin_util::math::float_provider::FloatProvider;
use pumpkin_util::math::int_provider::IntProvider;
use pumpkin_util::y_offset::YOffset;
use serde::Deserialize;
use serde_json::Value;
use std::num::NonZero;

use super::biome_loader::Read;

#[derive(Deserialize)]
struct CarverForm {
    r#type: String,
    probability: f32,
    y: HeightForm,
}

#[derive(Deserialize)]
struct HeightForm {
    r#type: String,
    min_inclusive: YOffset,
    max_inclusive: YOffset,
    plateau: Option<i32>,
    inner: Option<NonZero<u32>>,
}

const fn one() -> FloatProvider {
    FloatProvider::Constant(1.0)
}

/// What a file leaves out is as in vanilla.
#[derive(Deserialize)]
struct CaveForm {
    count: IntProvider,
    #[serde(default = "one")]
    horizontal_radius_multiplier: FloatProvider,
    #[serde(default = "one")]
    vertical_radius_multiplier: FloatProvider,
    floor_level: FloatProvider,
    room_vertical_radius_multiplier: FloatProvider,
    #[serde(default = "one")]
    start_vertical_radius_multiplier: FloatProvider,
    thickness: FloatProvider,
    #[serde(default)]
    weird_thickness_bias: bool,
}

#[derive(Deserialize)]
struct CanyonForm {
    vertical_rotation: FloatProvider,
    shape: ShapeForm,
}

#[derive(Deserialize)]
struct ShapeForm {
    distance_factor: FloatProvider,
    thickness: FloatProvider,
    width_smoothness: i32,
    horizontal_radius_factor: FloatProvider,
    vertical_radius_default_factor: f32,
    vertical_radius_center_factor: f32,
    y_scale: FloatProvider,
}

fn form<T: for<'de> Deserialize<'de>>(json: &Value) -> Read<T> {
    T::deserialize(json).map_err(|error| error.to_string())
}

fn height(form: HeightForm) -> Read<HeightProvider> {
    let HeightForm {
        r#type,
        min_inclusive,
        max_inclusive,
        plateau,
        inner,
    } = form;
    Ok(match r#type.strip_prefix("minecraft:").unwrap_or(&r#type) {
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

pub(super) fn read(mut json: Value) -> Read<CarverConfig> {
    // Older files have everything but the type in here.
    if let Some(config) = json.get_mut("config").map(Value::take) {
        let kind = json["type"].take();
        json = config;
        json["type"] = kind;
    }
    let CarverForm {
        r#type,
        probability,
        y,
    } = form(&json)?;
    if !(0.0..=1.0).contains(&probability) {
        return Err("the probability goes from 0 to 1".into());
    }
    let additional = match r#type.strip_prefix("minecraft:").unwrap_or(&r#type) {
        "cave" => {
            let form: CaveForm = form(&json)?;
            CarverAdditionalConfig::Cave(CaveCarverConfig {
                count: form.count,
                horizontal_radius_multiplier: form.horizontal_radius_multiplier,
                vertical_radius_multiplier: form.vertical_radius_multiplier,
                floor_level: form.floor_level,
                room_vertical_radius_multiplier: form.room_vertical_radius_multiplier,
                start_vertical_radius_multiplier: form.start_vertical_radius_multiplier,
                thickness: form.thickness,
                weird_thickness_bias: form.weird_thickness_bias,
            })
        }
        "canyon" => {
            let CanyonForm {
                vertical_rotation,
                shape,
            } = form(&json)?;
            CarverAdditionalConfig::Canyon(CanyonCarverConfig {
                vertical_rotation,
                shape: CanyonShapeConfig {
                    distance_factor: shape.distance_factor,
                    thickness: shape.thickness,
                    width_smoothness: shape.width_smoothness,
                    horizontal_radius_factor: shape.horizontal_radius_factor,
                    vertical_radius_default_factor: shape.vertical_radius_default_factor,
                    vertical_radius_center_factor: shape.vertical_radius_center_factor,
                    y_scale: shape.y_scale,
                },
            })
        }
        other => return Err(format!("there is no kind of carver {other}")),
    };
    Ok(CarverConfig {
        probability,
        y: height(y)?,
        additional,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use pumpkin_data::carver;

    #[test]
    fn the_files_of_vanilla_give_the_built_in_carvers() {
        let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../assets/datapack/data/minecraft/worldgen/carver");
        for (name, vanilla) in [
            ("canyon", &carver::CANYON),
            ("cave", &carver::CAVE),
            ("cave_extra_underground", &carver::CAVE_EXTRA_UNDERGROUND),
            ("nether_cave", &carver::NETHER_CAVE),
        ] {
            let json = std::fs::read_to_string(folder.join(format!("{name}.json"))).unwrap();
            let read = read(serde_json::from_str(&json).unwrap()).unwrap();
            assert_eq!(format!("{read:?}"), format!("{vanilla:?}"));
        }
        assert!(read(serde_json::json!({"type": "kit:own"})).is_err());
    }
}
