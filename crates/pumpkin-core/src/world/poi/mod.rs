use pumpkin_data::{BlockStateId, data_maps, poi_type::PoiType};

pub mod poi_scan;

/// What villagers and others can use this state as.
///
/// The data map `pumpkin:point_of_interest` of blocks has the name of a kind of vanilla, such as
/// `butcher`, for the block or some of its states.
pub(crate) fn type_of(state: BlockStateId) -> Option<PoiType> {
    PoiType::from_state_id(state.as_u16()).or_else(|| {
        let own = data_maps::state_value("pumpkin:point_of_interest", state)?;
        let name = own.as_str()?;
        PoiType::from_name(name.strip_prefix("minecraft:").unwrap_or(name))
    })
}

/// All tests of the process share the data map, so they load the same one.
#[cfg(test)]
pub(crate) fn test_kinds() -> (&'static str, serde_json::Value) {
    let values = serde_json::json!({ "values": {
        "pale_oak_door": {
            "states": [{ "when": { "half": "upper" }, "value": "minecraft:butcher" }],
        },
        "packed_mud": "farmer",
    } });
    ("pumpkin/data_maps/block/point_of_interest.json", values)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn packs_make_job_sites() -> Result<(), Box<dyn std::error::Error>> {
        use crate::entity::ai::test_support::{load_pack, server};
        use pumpkin_data::Block;
        use pumpkin_data::block_properties::{DoubleBlockHalf, OakDoorLikeProperties};
        use pumpkin_data::dimension::Dimension;
        let folder = tempfile::tempdir()?;
        let server = server(&folder).await?;
        let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
        load_pack(&server, &[test_kinds()])?;
        assert!(world.server.upgrade().is_some());
        let mut door = OakDoorLikeProperties::default(&Block::PALE_OAK_DOOR);
        door.half = DoubleBlockHalf::Upper;
        let upper = door.to_state_id(&Block::PALE_OAK_DOOR);
        assert_eq!(
            type_of(upper).map(PoiType::name),
            PoiType::from_name("butcher").map(PoiType::name)
        );
        door.half = DoubleBlockHalf::Lower;
        assert!(type_of(door.to_state_id(&Block::PALE_OAK_DOOR)).is_none());
        server.shutdown().await;
        Ok(())
    }
}
