#[tokio::test]
async fn plugin_data_on_a_world_is_back_after_a_restart() -> Result<(), Box<dyn std::error::Error>>
{
    let folder = tempfile::tempdir()?;
    let world = crate::entity::ai::test_support::world(&folder);
    world.set_custom_data("plugin", "visits", pumpkin_nbt::tag::NbtTag::Int(7));
    world.save().await?;
    world.level.shutdown().await;

    let world = crate::entity::ai::test_support::world(&folder);
    assert_eq!(
        world.get_custom_data("plugin", "visits"),
        Some(pumpkin_nbt::tag::NbtTag::Int(7))
    );
    world.level.shutdown().await;
    Ok(())
}

#[tokio::test]
async fn removed_plugin_data_does_not_come_back() -> Result<(), Box<dyn std::error::Error>> {
    let folder = tempfile::tempdir()?;
    let world = crate::entity::ai::test_support::world(&folder);
    world.set_custom_data("plugin", "visits", pumpkin_nbt::tag::NbtTag::Int(7));
    world.save().await?;
    world.remove_custom_data("plugin", "visits");
    world.save().await?;
    world.level.shutdown().await;

    let world = crate::entity::ai::test_support::world(&folder);
    assert!(!world.has_custom_data("plugin", "visits"));
    world.level.shutdown().await;
    Ok(())
}

#[tokio::test]
async fn each_dimension_keeps_its_own_plugin_data() -> Result<(), Box<dyn std::error::Error>> {
    use crate::entity::ai::test_support::world_in_dimension;
    use pumpkin_data::dimension::Dimension;
    use pumpkin_nbt::{Nbt, compound::NbtCompound, tag::NbtTag};

    let folder = tempfile::tempdir()?;
    // The file that all dimensions shared before.
    let mut values = NbtCompound::new();
    values.put_int("old", 1);
    let mut shared = NbtCompound::new();
    shared.put_compound("plugin", values);
    std::fs::write(
        folder.path().join("pumpkin_custom_data.nbt"),
        Nbt::from(shared).try_write()?,
    )?;

    let dimensions = [(Dimension::OVERWORLD, 1), (Dimension::THE_NETHER, 2)];
    for (dimension, number) in &dimensions {
        let world = world_in_dimension(&folder, dimension.clone());
        assert_eq!(world.get_custom_data("plugin", "old"), Some(NbtTag::Int(1)));
        world.set_custom_data("plugin", "number", NbtTag::Int(*number));
        world.remove_custom_data("plugin", "old");
        world.save().await?;
        world.level.shutdown().await;
    }
    for (dimension, number) in &dimensions {
        let world = world_in_dimension(&folder, dimension.clone());
        assert_eq!(
            world.get_custom_data("plugin", "number"),
            Some(NbtTag::Int(*number))
        );
        assert!(!world.has_custom_data("plugin", "old"));
        world.level.shutdown().await;
    }
    Ok(())
}
