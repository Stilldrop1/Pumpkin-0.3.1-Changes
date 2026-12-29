use std::sync::Arc;

use pumpkin_data::{Block, item::Item, item_stack::ItemStack};
use pumpkin_gametest::{GameTestContext, GameTestResult};
use pumpkin_util::{
    GameMode, Hand,
    math::{position::BlockPos, vector3::Vector3},
};

use crate::{
    entity::{EntityBase, player::Player},
    server::server_test_manager::server_world,
};

async fn open_menu(
    test: &GameTestContext,
    name: &str,
    stand: Vector3<f64>,
    block: &BlockPos,
) -> GameTestResult<Arc<Player>> {
    let simulated = test
        .spawn_simulated_player(name, stand, GameMode::Survival)
        .await?;
    let player = server_world(test)?
        .get_player_by_id(simulated.entity_id())
        .ok_or_else(|| test.fail("Simulated player is missing"))?;
    let position = test.absolute_pos(block);
    simulated.use_block(&position, Hand::Right)?;
    test.assert_true(
        player.open_container_pos.load() == Some(position),
        "The menu did not open",
    )?;
    Ok(player)
}

pub(super) async fn test_menus_close_without_their_block(
    test: GameTestContext,
) -> GameTestResult<()> {
    test.set_dimensions(5, 5, 5).await?;
    test.build_floor(5, 5, &Block::STONE).await?;
    let table = BlockPos::new(1, 1, 3);
    let chest = BlockPos::new(3, 1, 3);
    test.set_block_default(&table, &Block::CRAFTING_TABLE)
        .await?;
    test.set_block_default(&chest, &Block::CHEST).await?;

    let crafter = open_menu(&test, "Crafter", Vector3::new(1.5, 1.0, 1.5), &table).await?;
    crafter
        .current_screen_handler
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .get_behaviour()
        .slots[1]
        .set_stack(ItemStack::new(3, &Item::OAK_PLANKS));
    let looter = open_menu(&test, "Looter", Vector3::new(3.5, 1.0, 1.5), &chest).await?;

    test.set_block_default(&table, &Block::AIR).await?;
    looter
        .get_entity()
        .set_pos(test.absolute_vec(Vector3::new(3.5, 21.0, 1.5)));
    test.succeed_when(move |test| {
        let crafter = crafter.clone();
        let looter = looter.clone();
        async move {
            test.assert_true(
                crafter.open_container_pos.load().is_none(),
                "The menu stayed open after its block was removed",
            )?;
            test.assert_true(
                crafter.inventory().count_item(&Item::OAK_PLANKS) == 3,
                "The items in the crafting grid were not returned",
            )?;
            test.assert_true(
                looter.open_container_pos.load().is_none(),
                "The menu stayed open out of reach",
            )
        }
    })?;
    Ok(())
}

pub(super) async fn test_lectern_menu_closes_when_book_is_taken(
    test: GameTestContext,
) -> GameTestResult<()> {
    test.set_dimensions(5, 5, 5).await?;
    test.build_floor(5, 5, &Block::STONE).await?;
    let lectern = BlockPos::new(2, 1, 3);
    test.set_block_default(&lectern, &Block::LECTERN).await?;
    let librarian = test
        .spawn_simulated_player("Librarian", Vector3::new(2.5, 1.0, 1.5), GameMode::Survival)
        .await?;
    librarian.set_held_item(Hand::Right, ItemStack::new(1, &Item::WRITABLE_BOOK))?;
    librarian.use_block(&test.absolute_pos(&lectern), Hand::Right)?;

    let taker = open_menu(&test, "Taker", Vector3::new(1.5, 1.0, 1.5), &lectern).await?;
    let reader = open_menu(&test, "Reader", Vector3::new(3.5, 1.0, 1.5), &lectern).await?;
    {
        let menu = taker
            .current_screen_handler
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone();
        menu.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .on_button_click(
                taker.as_ref(),
                pumpkin_inventory::lectern_screen_handler::LecternScreenHandler::TAKE_BOOK_BUTTON_ID,
            )
    };
    test.succeed_when(move |test| {
        let taker = taker.clone();
        let reader = reader.clone();
        async move {
            test.assert_true(
                taker.inventory().count_item(&Item::WRITABLE_BOOK) == 1,
                "The book was not taken",
            )?;
            test.assert_true(
                reader.open_container_pos.load().is_none(),
                "The menu stayed open without a book",
            )
        }
    })?;
    Ok(())
}
