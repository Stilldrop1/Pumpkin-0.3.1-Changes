//! The lists that mods share: a pack adds to them, and a reload without it takes that back.
use pumpkin_data::tag::Taggable;
use pumpkin_data::{Block, entity::EntityType, fluid::Fluid, item::Item};
use serde_json::json;

use crate::entity::ai::test_support::{load_pack, server};
use crate::server::Server;

type TestResult = Result<(), Box<dyn std::error::Error>>;

/// `own` is in the list from the start, and `new` only with the pack. A list without anything has
/// `new` twice.
fn check<T: Taggable>(server: &Server, folder: &str, lists: &[(&str, &T, &T)]) -> TestResult {
    let has = |list: &str, entry: &T| server.datapack_manager.has_tag(entry, &format!("c:{list}"));
    let files = lists.iter().map(|(list, _, new)| {
        let values = json!({ "values": [new.registry_key()] });
        (format!("c/tags/{folder}/{list}.json"), values)
    });
    let files: Vec<_> = files.collect();
    let files: Vec<_> = files
        .iter()
        .map(|(path, values)| (path.as_str(), values.clone()))
        .collect();
    for loaded in [false, true, true, false] {
        load_pack(server, if loaded { &files } else { &[] })?;
        for (list, own, new) in lists {
            let empty = own.registry_key() == new.registry_key();
            assert!(empty || has(list, own), "{list}");
            assert_eq!(has(list, new), loaded, "{list}");
        }
    }
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn packs_add_to_the_lists_that_mods_share() -> TestResult {
    let folder = tempfile::tempdir()?;
    let server = server(&folder).await?;
    let stick = &Item::STICK;
    check(
        &server,
        "item",
        &[
            ("bars/iron", &Item::IRON_BARS, stick),
            ("chains", &Item::IRON_CHAIN, stick),
            ("ropes", stick, stick),
            ("dyed/red", &Item::RED_WOOL, stick),
            ("dyes/red", &Item::RED_DYE, stick),
            ("fences/wooden", &Item::OAK_FENCE, stick),
            ("fence_gates/wooden", &Item::OAK_FENCE_GATE, stick),
            ("natural_logs/overworld", &Item::OAK_LOG, stick),
            ("stripped_woods", &Item::STRIPPED_OAK_WOOD, stick),
            ("flowers/small", &Item::DANDELION, stick),
            ("mushrooms", &Item::RED_MUSHROOM, stick),
            ("pumpkins/carved", &Item::CARVED_PUMPKIN, stick),
            ("feathers", &Item::FEATHER, stick),
            ("gunpowders", &Item::GUNPOWDER, stick),
            ("slime_balls", &Item::SLIME_BALL, stick),
        ],
    )?;
    check(
        &server,
        "block",
        &[
            ("bars/copper", &Block::COPPER_BARS, &Block::DIRT),
            ("dyed/blue", &Block::BLUE_WOOL, &Block::DIRT),
            (
                "fences/nether_brick",
                &Block::NETHER_BRICK_FENCE,
                &Block::DIRT,
            ),
            ("natural_logs/nether", &Block::CRIMSON_STEM, &Block::DIRT),
            ("flowers/tall", &Block::SUNFLOWER, &Block::DIRT),
            ("ice", &Block::PACKED_ICE, &Block::DIRT),
            ("froglights", &Block::OCHRE_FROGLIGHT, &Block::DIRT),
        ],
    )?;
    let cow = &EntityType::COW;
    check(
        &server,
        "entity_type",
        &[
            ("bosses", &EntityType::WITHER, cow),
            ("minecarts", &EntityType::MINECART, cow),
            ("boats", &EntityType::OAK_BOAT, cow),
        ],
    )?;
    check(
        &server,
        "fluid",
        &[
            ("water", &Fluid::WATER, &Fluid::LAVA),
            ("lava", &Fluid::LAVA, &Fluid::WATER),
        ],
    )?;
    server.shutdown().await;
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn packs_add_to_the_lists_of_biomes() -> TestResult {
    use pumpkin_data::biome::Biome;
    let folder = tempfile::tempdir()?;
    let server = server(&folder).await?;
    check(
        &server,
        "worldgen/biome",
        &[
            ("is_hot/overworld", &Biome::DESERT, &Biome::ICE_SPIKES),
            ("is_cold/overworld", &Biome::ICE_SPIKES, &Biome::DESERT),
            ("is_wet/overworld", &Biome::JUNGLE, &Biome::DESERT),
            (
                "is_dense_vegetation/overworld",
                &Biome::JUNGLE,
                &Biome::DESERT,
            ),
            ("is_floral", &Biome::FLOWER_FOREST, &Biome::DESERT),
            (
                "primary_wood_type/birch",
                &Biome::BIRCH_FOREST,
                &Biome::DESERT,
            ),
            (
                "primary_wood_type/cherry",
                &Biome::CHERRY_GROVE,
                &Biome::DESERT,
            ),
            ("is_mountain/peak", &Biome::JAGGED_PEAKS, &Biome::DESERT),
            ("is_end", &Biome::THE_END, &Biome::DESERT),
            ("is_nether", &Biome::NETHER_WASTES, &Biome::DESERT),
        ],
    )?;
    server.shutdown().await;
    Ok(())
}
