//! Copies the folder of a running server, which is what is left of it when it is killed, and
//! starts another one there.
use super::{LAST, OWNER, last_of};
use crate::entity::ai::test_support::{java_sound_recipient, server, server_with_mods};
use crate::entity::item::ItemEntity;
use crate::entity::{Entity, EntityBase};
use crate::mods::Answer;
use crate::mods::player_tests::{Listening, mana};
use crate::mods::questions::{PICKING_UP, tests::bytes};
use pumpkin_data::Block;
use pumpkin_data::dimension::Dimension;
use pumpkin_data::entity::EntityType;
use pumpkin_data::item::Item;
use pumpkin_data::item_stack::ItemStack;
use pumpkin_inventory::Inventory;
use pumpkin_nbt::tag::NbtTag;
use pumpkin_util::math::position::BlockPos;
use pumpkin_util::math::vector2::Vector2;
use pumpkin_util::math::vector3::Vector3;
use pumpkin_world::chunk::ChunkData;
use pumpkin_world::level::ChunkSaveHook;
use pumpkin_world::world::BlockFlags;
use std::path::Path;
use std::sync::{Arc, PoisonError};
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

/// How much coal lies on the ground, is with the player and is in its bag, in a server that starts
/// in this folder.
async fn count_coal(folder: &TempDir, id: uuid::Uuid) -> TestResult<[i32; 3]> {
    let server = server(folder).await?;
    server.journal.recover(&server).await;
    let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
    let chunk = world.level.load_entity_chunk(Vector2::new(0, 0)).await;
    let ground = {
        let chunk = chunk.ok_or("chunk")?;
        let things = chunk.data.lock().unwrap_or_else(PoisonError::into_inner);
        let stacks = things.iter().filter_map(|thing| thing.get_compound("Item"));
        stacks.filter_map(|stack| stack.get_int("count")).sum()
    };
    let saved = server.player_data_storage.load_data(&id)?;
    let saved = saved.ok_or("no player")?;
    let coal = |tag: &NbtTag| {
        let stack = tag.extract_compound()?;
        let is_coal = stack.get_string("id") == Some("minecraft:coal");
        stack.get_int("count").filter(|_| is_coal)
    };
    let items = saved.get_list("Inventory").unwrap_or_default();
    let carried = items.iter().filter_map(coal).sum();
    let bag = saved.get_compound("data").and_then(|data| {
        data.get_compound("mod:kit")?
            .get_compound("mana")?
            .get("data")
    });
    let bag = match bag {
        Some(NbtTag::ByteArray(bytes)) => i32::from(*bytes.first().ok_or("empty")?),
        _ => 0,
    };
    server.shutdown().await;
    Ok([ground, carried, bag])
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_bag_and_the_rest_of_a_stack_survive_a_crash() -> TestResult<()> {
    // The bag of a mod takes three pieces, and what is left goes on as usual.
    let mods = || {
        Listening::new(PICKING_UP, |server, data, valid| {
            mana(server, Some(mana(server, None).unwrap_or(0) + 3));
            let left = bytes(&ItemStack::new(7, &Item::COAL));
            let mut changed = (0..data.len()).map(|start| [&data[..start], &left].concat());
            let changed = changed.find(|changed| valid(changed));
            (Answer::Usual, changed.unwrap_or(data))
        })
    };
    for (full, world_first) in [(false, false), (false, true), (true, false), (true, true)] {
        let folder = tempfile::tempdir()?;
        let server = server_with_mods(&folder, mods()).await?;
        let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
        let chunk = Vector2::new(0, 0);
        let empty = ChunkData::empty_sync(0, 0);
        world.level.loaded_chunks.insert(chunk, empty);
        let (player, _peer) = java_sound_recipient(&server, &world, "Collector")?;
        if full {
            for slot in 0..36 {
                let dirt = ItemStack::new(64, &Item::DIRT);
                player.inventory().set_stack(slot, dirt);
            }
        }
        let ground = Vector3::new(1.5, 64.0, 1.5);
        let entity = Entity::new(world.clone(), ground, &EntityType::ITEM);
        let stack = Arc::new(ItemEntity::new(entity, ItemStack::new(10, &Item::COAL)));
        stack.set_pickup_delay(0);
        assert!(world.spawn_entity(stack.clone()));
        let players = &server.player_data_storage;
        players.extract_data_and_save_player(&player)?;
        world.save().await?;
        world.level.flush().await?;

        let id = player.gameprofile.id;
        let after = if full { [7, 0, 3] } else { [0, 7, 3] };
        let kill = || -> TestResult<TempDir> {
            let left = tempfile::tempdir()?;
            copy(folder.path(), left.path())?;
            Ok(left)
        };
        let before = kill()?;
        stack.on_player_collision(&player);
        let during = kill()?;
        for left in [&before, &during] {
            assert_eq!(count_coal(left, id).await?, [10, 0, 0]);
        }
        server.journal.write(&server);
        let mut copies = vec![kill()?];
        for step in 0..2 {
            if world_first == (step == 0) {
                world.save().await?;
                world.level.flush().await?;
            } else {
                players.extract_data_and_save_player(&player)?;
            }
            copies.push(kill()?);
        }
        server.journal.settle(&server).await;
        copies.push(kill()?);
        for (moment, left) in copies.iter().enumerate() {
            assert_eq!(count_coal(left, id).await?, after, "{full} {moment}");
        }
        server.shutdown().await;
    }
    Ok(())
}
