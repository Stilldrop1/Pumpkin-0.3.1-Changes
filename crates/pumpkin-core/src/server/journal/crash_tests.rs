//! Copies the folder of a running server, which is what is left of it when it is killed, and
//! starts another one there.
use super::{LAST, OWNER, last_of};
use crate::entity::ai::test_support::server;
use pumpkin_data::Block;
use pumpkin_data::dimension::Dimension;
use pumpkin_data::item::Item;
use pumpkin_data::item_stack::ItemStack;
use pumpkin_util::math::position::BlockPos;
use pumpkin_world::chunk::ChunkData;
use pumpkin_world::level::ChunkSaveHook;
use pumpkin_world::world::BlockFlags;
use std::path::Path;
use std::sync::PoisonError;
use tempfile::TempDir;

type TestResult<T> = Result<T, Box<dyn std::error::Error>>;

fn copy(from: &Path, to: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(to)?;
    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        let to = to.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy(&entry.path(), &to)?;
        } else if entry.file_name() != "session.lock" {
            std::fs::copy(entry.path(), to)?;
        }
    }
    Ok(())
}

/// How many items are in the chests of a server that starts in this folder.
async fn count(folder: &TempDir, places: &[BlockPos]) -> TestResult<i32> {
    let server = server(folder).await?;
    server.journal.recover(&server).await;
    let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
    let mut count = 0;
    for place in places {
        let items = |chunk: &ChunkData| {
            let entities = chunk.pending_block_entities.lock();
            let entities = entities.unwrap_or_else(PoisonError::into_inner);
            let chest = entities
                .get(place)
                .and_then(|chest| chest.get_list("Items"));
            let items = chest.into_iter().flatten();
            let counts = items.filter_map(|item| item.extract_compound()?.get_int("count"));
            counts.sum::<i32>()
        };
        let chunk = place.chunk_position();
        let chunk = world
            .level
            .try_get_or_fetch_chunk(chunk, |chunk| items(chunk));
        count += chunk.await.ok_or("chunk")?;
    }
    server.shutdown().await;
    Ok(count)
}

#[tokio::test]
async fn a_chunk_does_not_say_that_it_has_what_came_after_its_save() -> TestResult<()> {
    let server = crate::test_support::TestServer::new();
    let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
    let places = [BlockPos::new(1, 64, 1), BlockPos::new(17, 64, 1)];
    let chunks = places.map(|place| {
        let chunk = place.chunk_position();
        ChunkData::empty_sync(chunk.x, chunk.y)
    });
    for (place, chunk) in places.iter().zip(&chunks) {
        let position = place.chunk_position();
        world.level.loaded_chunks.insert(position, chunk.clone());
    }
    let change = || {
        for place in places {
            server.journal.block(&world, place);
        }
        server.journal.write(&server);
        server.journal.last()
    };
    let mark = || last_of(chunks[0].get_custom_data(OWNER, LAST).as_ref());
    let first = change();
    world.before_chunk_save(&chunks[0], false);
    assert_eq!(mark(), first);
    // The contents for the save are ready, and only then a mod changes them.
    let second = change();
    assert_eq!(mark(), first);
    world.before_chunk_save(&chunks[0], false);
    assert_eq!(mark(), second);
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn mods_go_on_while_the_server_saves() -> TestResult<()> {
    let folder = tempfile::tempdir()?;
    let server = server(&folder).await?;
    let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
    let places = [BlockPos::new(1, 64, 1), BlockPos::new(17, 64, 1)];
    let chest = Block::CHEST.default_state.id;
    for place in places {
        let chunk = place.chunk_position();
        let empty = ChunkData::empty_sync(chunk.x, chunk.y);
        world.level.loaded_chunks.insert(chunk, empty);
        world.set_block_state(&place, chest, BlockFlags::NOTIFY_ALL);
    }
    let put = |counts: [u8; 2]| -> TestResult<()> {
        for (place, count) in places.iter().zip(counts) {
            let chest = world.get_block_entity(place).ok_or("chest")?;
            let items = chest.get_inventory().ok_or("items")?;
            items.set_stack(0, ItemStack::new(count, &Item::COAL));
            server.journal.block(&world, *place);
        }
        server.journal.write(&server);
        Ok(())
    };
    let mut copies = Vec::new();
    let mut kill = || -> TestResult<()> {
        let left = tempfile::tempdir()?;
        copy(folder.path(), left.path())?;
        copies.push(left);
        Ok(())
    };
    // Ten saves, and in each one a mod moves two pieces of coal to the other chest.
    for round in 0..10 {
        put([40 - 2 * round, 2 * round])?;
        kill()?;
        let ((), moved) = tokio::join!(server.journal.settle(&server), async {
            put([39 - 2 * round, 2 * round + 1])
        });
        moved?;
        kill()?;
    }
    for left in &copies {
        assert_eq!(count(left, &places).await?, 40);
    }
    server.shutdown().await;
    Ok(())
}
