//! Plugins change what blocks drop, whatever broke them.
use std::sync::atomic::Ordering::Relaxed;
use std::sync::{Arc, Mutex, PoisonError};

use pumpkin_data::block_properties::{Facing, StickyPistonLikeProperties as PistonProps};
use pumpkin_data::item::Item;
use pumpkin_data::item_stack::ItemStack;
use pumpkin_data::{Block, BlockDirection, dimension::Dimension};
use pumpkin_util::GameMode;
use pumpkin_util::math::{position::BlockPos, vector2::Vector2};
use pumpkin_util::permission::PermissionLvl;
use pumpkin_world::{chunk::ChunkData, world::BlockFlags};

use crate::block::mod_block::tests::add_test_blocks;
use crate::data::datapack::loot_table_loader::parse_loot_table;
use crate::entity::EntityBase;
use crate::entity::ai::test_support::java_sound_recipient;
use crate::plugin::block::block_drop_item::BlockDropItemEvent;
use crate::plugin::{BoxFuture, EventPriority, EventRwHandler};
use crate::server::Server;
use crate::test_support::TestServer;
use crate::world::explosion::{BlockInteraction, Explosion};

/// Turns all drops into an emerald and remembers who broke the block.
#[derive(Default)]
struct Emeralds(Mutex<Vec<Option<String>>>);

impl EventRwHandler<BlockDropItemEvent> for Emeralds {
    fn handle<'a>(
        &'a self,
        _: &'a Arc<Server>,
        event: &'a mut BlockDropItemEvent,
    ) -> BoxFuture<'a, ()> {
        let player = event.player.as_ref();
        let name = player.map(|player| player.gameprofile.name.clone());
        let mut seen = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        seen.push(name);
        event.items = vec![ItemStack::new(1, &Item::EMERALD)];
        Box::pin(std::future::ready(()))
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn plugins_change_drops_and_hear_who_broke_the_block()
-> Result<(), Box<dyn std::error::Error>> {
    let server = TestServer::new();
    let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
    for (x, z) in (-1..=1).flat_map(|x| (-1..=1).map(move |z| (x, z))) {
        let chunk = ChunkData::empty_sync(x, z);
        world.level.loaded_chunks.insert(Vector2::new(x, z), chunk);
    }
    let (player, _peer) = java_sound_recipient(&server, &world, "Miner")?;
    player.permission_lvl.store(PermissionLvl::Four);
    player.gamemode.store(GameMode::Survival);
    let pickaxe = ItemStack::new(1, &Item::IRON_PICKAXE);
    player.inventory().set_held_item(pickaxe);
    let plugin = Arc::new(Emeralds::default());
    server
        .plugin_manager
        .register_blocking(plugin.clone(), EventPriority::Normal, None);

    let place = BlockPos::new(8, 65, 8);
    let piston = place.west();
    for (cause, breaker) in [
        ("player", Some("Miner")),
        ("nobody", None),
        ("blast", None),
        ("piston", None),
    ] {
        let block = if cause == "piston" {
            &Block::MELON
        } else {
            &Block::DIAMOND_ORE
        };
        let state = block.default_state.id;
        world.set_block_state(&place, state, BlockFlags::NOTIFY_ALL);
        match cause {
            "player" => assert!(player.break_block(&world, &place)),
            "nobody" => {
                world.break_block(&place, None, BlockFlags::NOTIFY_ALL);
            }
            "piston" => {
                let mut facing = PistonProps::default(&Block::PISTON);
                facing.facing = Facing::East;
                let state = facing.to_state_id(&Block::PISTON);
                world.set_block_state(&piston, state, BlockFlags::FORCE_STATE);
                let power = Block::REDSTONE_BLOCK.default_state.id;
                world.set_block_state(&piston.west(), power, BlockFlags::FORCE_STATE);
                let blocks = &server.block_registry;
                let east = BlockDirection::East.to_index();
                assert!(blocks.on_synced_block_event(&Block::PISTON, &world, &piston, 0, east));
            }
            _ => {
                Explosion::new(1.5, place.up().to_centered_f64(), BlockInteraction::Destroy)
                    .explode(&world);
            }
        }
        assert_ne!(world.get_block(&place), block, "{cause}");
        let seen = std::mem::take(&mut *plugin.0.lock().map_err(|_| "lock")?);
        assert_eq!(seen, [breaker.map(ToOwned::to_owned)], "{cause}");
        let entities = world.entities.load();
        let items: Vec<_> = entities
            .iter()
            .filter_map(|entity| entity.get_item_entity())
            .map(|entity| {
                let stack = entity.get_item_stack().lock();
                let stack = stack.unwrap_or_else(PoisonError::into_inner);
                (stack.item, stack.item_count)
            })
            .collect();
        assert_eq!(items, [(&Item::EMERALD, 1)], "{cause}");
        world.entities.store(Arc::new(Vec::new()));
    }
    Ok(())
}

/// Both tables only give something to a player who sneaks.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn loot_can_need_a_certain_player_for_every_block() -> Result<(), Box<dyn std::error::Error>>
{
    add_test_blocks();
    let server = TestServer::new();
    let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
    let chunk = ChunkData::empty_sync(0, 0);
    world.level.loaded_chunks.insert(Vector2::new(0, 0), chunk);
    let (player, _peer) = java_sound_recipient(&server, &world, "Miner")?;
    player.permission_lvl.store(PermissionLvl::Four);
    let place = BlockPos::new(8, 65, 8);
    let stone = Block::STONE.default_state.id;
    world.set_block_state(&place.down(), stone, BlockFlags::FORCE_STATE);
    let bomb = Block::from_name("test:bomb").ok_or("no bomb")?;
    for block in [&Block::DIRT, bomb] {
        let json = r#"{"pools":[{"rolls":1,"entries":[{"type":"minecraft:item",
            "name":"minecraft:diamond","conditions":[{"condition":"minecraft:entity_properties",
            "entity":"this","predicate":{"flags":{"is_sneaking":true}}}]}]}]}"#;
        let table = parse_loot_table(json).ok_or("bad table")?;
        let name = block.loot_table.ok_or("no table")?;
        let name = if name.contains(':') {
            name.to_owned()
        } else {
            format!("minecraft:{name}")
        };
        server
            .datapack_manager
            .insert_loot_table(name, table.into());
        for (sneaks, by_player, drops) in [(true, true, 1), (false, true, 0), (true, false, 0)] {
            player.get_entity().sneaking.store(sneaks, Relaxed);
            let state = block.default_state.id;
            world.set_block_state(&place, state, BlockFlags::FORCE_STATE);
            if by_player {
                assert!(player.break_block(&world, &place));
            } else {
                world.break_block(&place, None, BlockFlags::NOTIFY_ALL);
            }
            assert!(world.get_block_state(&place).is_air());
            let entities = world.entities.swap(Arc::new(Vec::new()));
            let items = entities
                .iter()
                .filter_map(|entity| entity.get_item_entity());
            let case = format!("{}, sneaks {sneaks}, by player {by_player}", block.name);
            assert_eq!(items.count(), drops, "{case}");
        }
    }
    Ok(())
}
