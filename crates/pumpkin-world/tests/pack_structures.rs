//! A process of its own, because structures of packs are set only once.
#![allow(clippy::unwrap_used)]

use pumpkin_data::dimension::Dimension;
use pumpkin_data::pack_structures::{self, PackStructure, PackStructures};
use pumpkin_data::structures::{
    RandomSpreadStructurePlacement, Structure, StructureKeys, StructurePlacement,
    StructurePlacementType, StructureSet, TerrainAdaptation, WeightedEntry,
};
use pumpkin_util::math::position::BlockPos;
use pumpkin_util::world_seed::Seed;
use pumpkin_world::generation::generator::structure_finder::{
    find_nearest_structure_start, structure_set_containing,
};
use pumpkin_world::generation::generator::{VanillaGenerator, WorldGenerator};
use pumpkin_world::generation::structure::structures::jigsaw::register_dynamic_template_pool_json;
use std::sync::Arc;

const POOL: &str = r#"{
    "fallback": "minecraft:empty",
    "elements": [{
        "weight": 1,
        "element": {
            "element_type": "minecraft:single_pool_element",
            "location": "minecraft:igloo/top",
            "processors": [{"processor_type": "minecraft:block_age", "mossiness": 0.5}],
            "projection": "rigid",
            "pumpkin:terrain_adaptation": "beard_box"
        }
    }]
}"#;

#[test]
fn a_structure_of_a_pack_is_placed_and_found() {
    register_dynamic_template_pool_json("kit:hut", POOL).unwrap();
    let key = StructureKeys::Pack(0);
    let structure = Structure {
        start_pool: Some("kit:hut"),
        size: Some(1),
        terrain_adaptation: TerrainAdaptation::None,
        ..Structure::ABANDONED_CAMP_FOREST
    };
    let biomes = (0..=u16::from(u8::MAX)).collect();
    let set = StructureSet {
        placement: StructurePlacement {
            frequency_reduction_method: None,
            frequency: None,
            salt: 7,
            exclusion_zone: None,
            placement_type: StructurePlacementType::RandomSpread(RandomSpreadStructurePlacement {
                spacing: 6,
                separation: 2,
                spread_type: None,
            }),
        },
        structures: &[WeightedEntry {
            structure: StructureKeys::Pack(0),
            weight: 1,
        }],
    };
    assert!(pack_structures::publish(PackStructures {
        names: vec!["kit:hut".to_owned()],
        structures: [(key, PackStructure { structure, biomes })].into(),
        sets: vec![("kit:huts".to_owned(), set)],
    }));
    assert_eq!(StructureKeys::from_name("kit:hut"), Some(key));
    let index = structure_set_containing(key).unwrap();
    assert_eq!(index, StructureSet::ALL.len());

    let generator = VanillaGenerator::new_with_settings(Seed(5), Dimension::OVERWORLD, None);
    let generator = WorldGenerator::Noise(Arc::new(generator));
    assert!(generator.can_locate_structure(index, key));
    let set = pack_structures::sets()[index];
    let middle = BlockPos::new(0, 64, 0);
    let found = find_nearest_structure_start(middle, set, &[key], 3, &generator);
    let (place, found) = found.unwrap();
    assert_eq!(found, key);
    let mut heights = -64..320;
    assert!(heights.any(|y| {
        let place = BlockPos::new(place.0.x, y, place.0.z);
        generator.has_structure_piece_at(place, &[key])
    }));
}
