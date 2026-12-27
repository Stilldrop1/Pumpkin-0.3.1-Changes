//! Which plants packs let stand on a block.
use crate::entity::player::advancement::predicate::matches_any_tag_or_id;
use pumpkin_data::{Block, data_maps, tag::RegistryKey};
use pumpkin_util::math::position::BlockPos;
use pumpkin_world::world::BlockAccessor;

/// What the block below says about this one, if it says anything.
///
/// The data map `pumpkin:soil` of blocks has the plants that can stand on a block in `accepts`, and
/// those that can not in `refuses`. Each is a name, a tag or a list of them.
pub(super) fn carries(
    blocks: &dyn BlockAccessor,
    plant: &Block,
    position: &BlockPos,
) -> Option<bool> {
    data_maps::with(RegistryKey::Block, "pumpkin:soil", |values| {
        let soil = blocks.get_block_state_id(&position.down()).to_block_id();
        let (_, rules) = values.get(&soil.as_u16())?;
        let names = |key: &str| {
            rules
                .get(key)
                .is_some_and(|names| matches_any_tag_or_id(RegistryKey::Block, names, plant.name))
        };
        if names("refuses") {
            Some(false)
        } else {
            names("accepts").then_some(true)
        }
    })?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn packs_choose_what_soil_carries() -> Result<(), Box<dyn std::error::Error>> {
        use crate::entity::ai::test_support::{load_pack, server};
        use pumpkin_data::dimension::Dimension;
        use pumpkin_world::world::BlockFlags;
        let folder = tempfile::tempdir()?;
        let server = server(&folder).await?;
        let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
        let values = serde_json::json!({ "values": {
            "calcite": { "accepts": ["poppy", "wheat"] },
            "rooted_dirt": { "refuses": "#minecraft:small_flowers" }
        } });
        load_pack(&server, &[("pumpkin/data_maps/block/soil.json", values)])?;
        let chunk = pumpkin_world::chunk::ChunkData::empty_sync(0, 0);
        let pos = BlockPos::new(4, 70, 4);
        world
            .level
            .loaded_chunks
            .insert(pos.chunk_position(), chunk);
        let on = |soil: &Block, plant: &Block| {
            let flags = BlockFlags::NOTIFY_LISTENERS;
            world.set_block_state(&pos.down(), soil.default_state.id, flags);
            world.block_registry.can_place_at(
                None,
                Some(&world),
                world.as_ref(),
                None,
                plant,
                plant.default_state,
                &pos,
                None,
                None,
            )
        };
        assert!(on(&Block::CALCITE, &Block::POPPY) && !on(&Block::CALCITE, &Block::DANDELION));
        assert!(
            !on(&Block::ROOTED_DIRT, &Block::POPPY) && on(&Block::ROOTED_DIRT, &Block::SHORT_GRASS)
        );
        server.shutdown().await;
        Ok(())
    }
}
