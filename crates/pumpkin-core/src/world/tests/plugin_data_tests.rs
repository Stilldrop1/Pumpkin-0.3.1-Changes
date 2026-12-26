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
