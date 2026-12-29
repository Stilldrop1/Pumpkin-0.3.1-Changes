use pumpkin_data::{Block, item::Item, item_stack::ItemStack};
use pumpkin_gametest::{GameTestContext, GameTestResult};
use pumpkin_util::{
    GameMode, Hand,
    math::{position::BlockPos, vector3::Vector3},
};

use crate::server::server_test_manager::server_world;

pub(super) async fn test_menu_items_drop_on_disconnect(
    test: GameTestContext,
) -> GameTestResult<()> {
    test.set_dimensions(5, 5, 5).await?;
    test.build_floor(5, 5, &Block::STONE).await?;
    let table = BlockPos::new(2, 1, 3);
    test.set_block_default(&table, &Block::CRAFTING_TABLE)
        .await?;
    let simulated = test
        .spawn_simulated_player("Leaver", Vector3::new(2.5, 1.0, 1.5), GameMode::Survival)
        .await?;
    let player = server_world(&test)?
        .get_player_by_id(simulated.entity_id())
        .ok_or_else(|| test.fail("Simulated player is missing"))?;
    let position = test.absolute_pos(&table);
    simulated.use_block(&position, Hand::Right)?;
    test.assert_true(
        player.open_container_pos.load() == Some(position),
        "The crafting table did not open",
    )?;
    player
        .current_screen_handler
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .get_behaviour()
        .slots[1]
        .set_stack(ItemStack::new(3, &Item::OAK_PLANKS));

    simulated.disconnect().await?;
    test.assert_true(
        player.inventory().count_item(&Item::OAK_PLANKS) == 0,
        "The items in the crafting grid went to the inventory",
    )?;
    test.assert_item_entity_count("minecraft:oak_planks", &table, 4.0, 3)
        .await?;
    test.succeed();
    Ok(())
}
