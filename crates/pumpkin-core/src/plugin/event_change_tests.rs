//! What a plugin changes in an event has to count.

use std::sync::{Arc, Mutex};

use futures::future::BoxFuture;
use pumpkin_data::item_stack::ItemStack;
use pumpkin_data::{
    Block, damage::DamageType, dimension::Dimension, entity::EntityType, item::Item,
};
use pumpkin_util::math::{position::BlockPos, vector3::Vector3};
use pumpkin_world::chunk::{ChunkData, io::Dirtiable};
use pumpkin_world::level::ChunkSaveHook;
use pumpkin_world::world::BlockFlags;

use super::api::events::Payload;
use super::api::events::block::sculk_bloom::SculkBloomEvent;
use super::api::events::block::vault_display_item::VaultDisplayItemEvent;
use super::api::events::entity::{
    entity_change_block::EntityChangeBlockEvent,
    entity_combust::EntityCombustEvent,
    entity_death::{EntityDeathEvent, PlayerDeathEvent},
    entity_regain_health::EntityRegainHealthEvent,
    entity_spawn::EntitySpawnEvent,
    explosion_prime::ExplosionPrimeEvent,
    projectile_hit::ProjectileHitEvent,
};
use super::api::events::entity::{
    entity_dye::{DyeColor, EntityDyeEvent},
    entity_interact::EntityInteractEvent,
    entity_transform::EntityTransformEvent,
};
use super::api::events::player::{
    item_held::PlayerItemHeldEvent, player_drop_item::PlayerDropItemEvent,
    player_level_change::PlayerLevelChangeEvent,
};
use super::api::events::raid::{
    raid_spawn_wave::RaidSpawnWaveEvent, raid_stop::RaidStopEvent, raid_trigger::RaidTriggerEvent,
};
use super::api::events::vehicle::{
    vehicle_create::VehicleCreateEvent, vehicle_entity_collision::VehicleEntityCollisionEvent,
    vehicle_move::VehicleMoveEvent,
};
use super::api::events::world::time_skip::TimeSkipEvent;
use super::api::events::world::weather_change::WeatherChangeEvent;
use super::api::events::world::{
    async_structure_generate::AsyncStructureGenerateEvent, chunk_load::ChunkLoad,
    chunk_save::ChunkSave, entities_load::EntitiesLoadEvent,
};
use super::{EventPriority, EventRwHandler};
use crate::block::entities::{
    BlockEntity, sculk_catalyst::SculkCatalystBlockEntity, vault::VaultBlockEntity,
};
use crate::block::{OnEntityCollisionArgs, blocks::tnt::TNTBlock};
use crate::entity::ai::test_support;
use crate::entity::falling::FallingEntity;
use crate::entity::mob::conversion::{ConversionParams, convert_to};
use crate::entity::passive::sheep::SheepEntity;
use crate::entity::projectile::ProjectileHit;
use crate::entity::r#type::from_type;
use crate::entity::vehicle::boat::BoatEntity;
use crate::item::{ItemBehaviour, items::dye::DyeItem};
use crate::server::Server;
use crate::world::raid::Raids;
use pumpkin_data::block_properties::{
    SculkCatalystLikeProperties, VaultLikeProperties, VaultState,
};
use pumpkin_data::structures::StructureKeys;
use pumpkin_inventory::Inventory;
use pumpkin_nbt::compound::NbtCompound;
use pumpkin_util::math::vector2::Vector2;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};

type TestResult = Result<(), Box<dyn std::error::Error>>;

struct Change<F>(F);

impl<E: Payload, F: Fn(&mut E) + Send + Sync> EventRwHandler<E> for Change<F> {
    fn handle<'a>(&'a self, _: &'a Arc<Server>, event: &'a mut E) -> BoxFuture<'a, ()> {
        (self.0)(event);
        Box::pin(std::future::ready(()))
    }
}

/// A plugin that changes every event of this kind.
pub fn change<E: Payload + Send + Sync + 'static>(
    server: &Server,
    how: impl Fn(&mut E) + Send + Sync + 'static,
) {
    server.plugin_manager.register_blocking::<E, _>(
        Arc::new(Change(how)),
        EventPriority::Normal,
        None,
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_changed_block_and_blast_count() -> TestResult {
    let folder = tempfile::tempdir()?;
    let server = test_support::server(&folder).await?;
    let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
    change(&server, |event: &mut EntityChangeBlockEvent| {
        event.new_block = "minecraft:glass".to_owned();
    });
    change(&server, |event: &mut ExplosionPrimeEvent| {
        event.radius = 7.0;
    });

    let pos = BlockPos::new(8, 64, 8);
    let chunk = ChunkData::empty_sync(0, 0);
    world
        .level
        .loaded_chunks
        .insert(pos.chunk_position(), chunk);
    let sand = Block::SAND.default_state.id;
    world.set_block_state(&pos, sand, BlockFlags::empty());
    assert!(FallingEntity::replace_spawn(&world, pos, sand).is_some());
    assert_eq!(world.get_block(&pos), &Block::GLASS);

    let pos = BlockPos::new(4, 64, 4);
    let tnt = Block::TNT.default_state.id;
    world.set_block_state(&pos, tnt, BlockFlags::empty());
    assert!(TNTBlock::prime(&world, &pos));
    let entities = world.entities.load();
    let primed = entities
        .iter()
        .find(|entity| entity.get_entity().entity_type == &EntityType::TNT)
        .ok_or("no lit TNT")?;
    let mut saved = pumpkin_nbt::compound::NbtCompound::new();
    primed.write_nbt(&mut saved);
    assert_eq!(saved.get_float("explosion_power"), Some(7.0));
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn changes_to_the_events_of_entities_count() -> TestResult {
    let folder = tempfile::tempdir()?;
    let server = test_support::server(&folder).await?;
    let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
    let moved = Vector3::new(9.5, 70.0, 9.5);
    let chunk = ChunkData::empty_sync(0, 0);
    let place = BlockPos::floored_v(moved).chunk_position();
    world.level.loaded_chunks.insert(place, chunk);
    change(&server, |event: &mut EntityCombustEvent| {
        event.duration_secs = 30.0;
    });
    change(&server, |event: &mut EntityRegainHealthEvent| {
        event.amount *= 3.0;
    });
    change(&server, |event: &mut EntityDeathEvent| {
        event.dropped_exp = 40;
    });
    change(&server, move |event: &mut EntitySpawnEvent| {
        if event.entity_type == EntityType::COW.id.to_string() {
            event.position = moved;
        }
    });

    let place = Vector3::new(8.5, 64.0, 8.5);
    let cow = from_type(&EntityType::COW, place, &world, uuid::Uuid::new_v4());
    assert!(world.spawn_entity(cow.clone()));
    assert_eq!(cow.get_entity().pos.load(), moved);
    cow.set_on_fire_for(1.0);
    assert_eq!(cow.get_entity().fire_ticks.load(Relaxed), 600);
    let living = cow.get_living_entity().ok_or("a cow lives")?;
    living.health.store(1.0);
    living.heal(2.0);
    assert_eq!(living.health.load(), 7.0);
    let orbs = || {
        let entities = world.entities.load();
        let kinds = entities
            .iter()
            .map(|entity| entity.get_entity().entity_type);
        kinds
            .filter(|kind| *kind == &EntityType::EXPERIENCE_ORB)
            .count()
    };
    assert_eq!(orbs(), 0);
    living.on_death(DamageType::GENERIC, None, None);
    assert!(orbs() > 0);

    let sheep = from_type(&EntityType::SHEEP, place, &world, uuid::Uuid::new_v4());
    let health = || sheep.get_living_entity().map(|living| living.health.load());
    let arrow = from_type(&EntityType::ARROW, place, &world, uuid::Uuid::new_v4());
    arrow
        .get_entity()
        .velocity
        .store(Vector3::new(1.0, 0.0, 0.0));
    let hit = || ProjectileHit::Entity {
        entity: sheep.clone(),
        hit_pos: place,
        normal: Vector3::new(0.0, 1.0, 0.0),
    };
    change(&server, |event: &mut ProjectileHitEvent| {
        event.cancelled = true;
    });
    let before = health();
    assert!(!crate::entity::projectile::may_hit(arrow.as_ref(), &hit()));
    assert_eq!(health(), before);

    change(&server, |event: &mut PlayerDeathEvent| {
        event.keep_inventory = true;
    });
    let (player, _peer) = test_support::java_sound_recipient(&server, &world, "Keeper")?;
    let inventory = player.inventory();
    inventory.set_stack(0, ItemStack::new(3, &Item::BOOK));
    player
        .living_entity
        .on_death(DamageType::GENERIC, None, None);
    assert_eq!(inventory.count_item(&Item::BOOK), 3);
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn changes_to_the_events_of_players_count() -> TestResult {
    let folder = tempfile::tempdir()?;
    let server = test_support::server(&folder).await?;
    let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
    change(&server, |event: &mut PlayerItemHeldEvent| {
        event.new_slot = 5;
    });
    change(&server, |event: &mut PlayerDropItemEvent| {
        event.count = 2;
    });
    change(&server, |event: &mut PlayerLevelChangeEvent| {
        event.new_level = 9;
    });
    change(&server, |event: &mut WeatherChangeEvent| {
        event.to_weather_state = true;
    });

    let (player, _peer) = test_support::java_sound_recipient(&server, &world, "Changed")?;
    assert!(player.change_selected_slot(&server, 1));
    let inventory = player.inventory();
    assert_eq!(inventory.get_selected_slot(), 5);
    inventory.set_stack(5, ItemStack::new(3, &Item::BOOK));
    player.drop_held_item(true);
    assert_eq!(inventory.count_item(&Item::BOOK), 1);
    player.set_experience(3, 0.0, 0);
    assert_eq!(player.experience_level.load(Relaxed), 9);
    world.set_raining(false);
    assert!(world.is_raining());
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn plugins_decide_about_raids() -> TestResult {
    let folder = tempfile::tempdir()?;
    let server = test_support::server(&folder).await?;
    let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
    let (player, _peer) = test_support::java_sound_recipient(&server, &world, "Raided")?;
    let pos = BlockPos::new(8, 64, 8);
    let chunk = ChunkData::empty_sync(0, 0);
    world
        .level
        .loaded_chunks
        .insert(pos.chunk_position(), chunk);
    test_support::load_entities(&world, pos.chunk_position());
    let refuse = Arc::new(AtomicBool::new(true));
    let refused = refuse.clone();
    change(&server, move |event: &mut RaidTriggerEvent| {
        event.cancelled = refused.load(Relaxed);
    });
    assert!(!world.may_start_raid(&player, pos));
    refuse.store(false, Relaxed);
    assert!(world.may_start_raid(&player, pos));

    let mut raids = Raids::default();
    let (id, _) = raids
        .create_or_extend_raid(&player, pos, &world, Some(0))
        .ok_or("no raid")?;
    let waves = Arc::new(AtomicU32::new(0));
    let seen = waves.clone();
    change(&server, move |event: &mut RaidSpawnWaveEvent| {
        seen.store(event.wave, Relaxed);
        event.cancelled = true;
    });
    change(&server, |event: &mut RaidStopEvent| {
        event.cancelled = event.reason == "timeout";
    });
    let raid = raids.get_mut(id).ok_or("no raid")?;
    raid.raid_cooldown_ticks = 0;
    raid.ticks_active = 48_000;
    raids.tick(&world);
    let raid = raids.get_mut(id).ok_or("no raid")?;
    assert_eq!(waves.load(Relaxed), 1);
    assert!(!raid.is_stopped());
    assert_eq!(
        (raid.groups_spawned, raid.get_total_raiders_alive()),
        (1, 0)
    );
    assert_eq!(raid.raid_cooldown_ticks, 300);
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn plugins_keep_the_weather_and_the_time() -> TestResult {
    let folder = tempfile::tempdir()?;
    let server = test_support::server(&folder).await?;
    let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
    change(&server, |event: &mut WeatherChangeEvent| {
        event.cancelled = event.to_weather_state;
    });
    change(&server, |event: &mut TimeSkipEvent| {
        event.cancelled = event.skip_amount > 100;
    });
    assert!(world.may_skip_time(100));
    assert!(!world.may_skip_time(12_000));

    assert!(!world.may_change_weather(true, false));
    assert!(world.may_change_weather(false, false));
    let weather = world.weather.lock();
    weather
        .map_err(|_| "lock")?
        .set_weather_parameters(&world, 0, 1, false, false);
    assert_eq!(world.weather_kept_by_plugins(), (true, false));
    world.tick_environment();
    let weather = world.weather.lock().map_err(|_| "lock")?;
    assert!(!weather.raining && weather.thundering);
    assert!(weather.rain_time > 1);
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn plugins_decide_about_vehicles() -> TestResult {
    let folder = tempfile::tempdir()?;
    let server = test_support::server(&folder).await?;
    let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
    let place = Vector3::new(8.5, 64.0, 8.5);
    let chunk = BlockPos::floored_v(place).chunk_position();
    let empty = ChunkData::empty_sync(0, 0);
    world.level.loaded_chunks.insert(chunk, empty);
    change(&server, |event: &mut VehicleEntityCollisionEvent| {
        event.cancelled = true;
    });
    change(&server, |event: &mut VehicleMoveEvent| {
        event.cancelled = event.to.x > 9.0;
    });
    let make = |kind| from_type(kind, place, &world, uuid::Uuid::new_v4());
    let boat = make(&EntityType::OAK_BOAT);
    assert!(world.spawn_entity(boat.clone()));
    let cow = make(&EntityType::COW);
    boat.push(cow.as_ref());
    assert_eq!(boat.get_entity().velocity.load(), Vector3::default());

    let entity = boat.get_entity();
    let boat = boat
        .cast_any()
        .downcast_ref::<BoatEntity>()
        .ok_or("no boat")?;
    let moved = |x| Vector3::new(x, 64.0, 8.5);
    boat.vehicle.report_move();
    for (to, stays) in [(8.7, 8.7), (9.5, 8.7), (8.9, 8.9)] {
        entity.set_pos(moved(to));
        boat.vehicle.report_move();
        assert_eq!(entity.pos.load(), moved(stays));
    }

    change(&server, |event: &mut VehicleCreateEvent| {
        event.cancelled = true;
    });
    assert!(!world.spawn_entity(make(&EntityType::OAK_CHEST_BOAT)));
    assert!(!world.spawn_entity(make(&EntityType::HOPPER_MINECART)));
    assert!(world.spawn_entity(cow));
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn plugins_decide_what_mobs_do() -> TestResult {
    let folder = tempfile::tempdir()?;
    let server = test_support::server(&folder).await?;
    let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
    let place = Vector3::new(8.5, 64.0, 8.5);
    let pos = BlockPos::floored_v(place);
    let empty = ChunkData::empty_sync(0, 0);
    world
        .level
        .loaded_chunks
        .insert(pos.chunk_position(), empty);
    let (player, _peer) = test_support::java_sound_recipient(&server, &world, "Dyer")?;
    change(&server, |event: &mut EntityDyeEvent| {
        event.color = DyeColor::Red;
    });
    let make = |kind| from_type(kind, place, &world, uuid::Uuid::new_v4());
    let sheep = make(&EntityType::SHEEP);
    let mut dye = ItemStack::new(2, &Item::BLUE_DYE);
    assert!(DyeItem.use_on_entity(&mut dye, &player, sheep.clone()));
    let sheep = sheep
        .cast_any()
        .downcast_ref::<SheepEntity>()
        .ok_or("no sheep")?;
    assert_eq!(
        (sheep.get_color(), dye.item_count),
        (DyeColor::Red as u8, 1)
    );

    change(&server, |event: &mut EntityTransformEvent| {
        event.cancelled = event.transform_reason == "zombified";
    });
    let hoglin = make(&EntityType::HOGLIN);
    let turn = |kind| {
        let params = ConversionParams::single(true, true);
        convert_to(hoglin.get_mob()?, kind, params, |_| {})
    };
    assert!(turn(&EntityType::ZOGLIN).is_none());
    assert!(!hoglin.get_entity().is_removed());
    assert!(turn(&EntityType::COW).is_some());

    change(&server, |event: &mut EntityInteractEvent| {
        event.cancelled = true;
    });
    let plate = &Block::STONE_PRESSURE_PLATE;
    let cow = make(&EntityType::COW);
    let args = OnEntityCollisionArgs {
        server: &server,
        world: &world,
        block: plate,
        state: plate.default_state,
        position: &pos,
        entity: cow.as_ref(),
    };
    assert!(!crate::block::blocks::redstone::may_trigger(&args));
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_vault_shows_items_and_throws_out_its_loot() -> TestResult {
    let folder = tempfile::tempdir()?;
    let server = test_support::server(&folder).await?;
    let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
    let pos = BlockPos::new(8, 64, 8);
    let empty = ChunkData::empty_sync(0, 0);
    world
        .level
        .loaded_chunks
        .insert(pos.chunk_position(), empty);
    test_support::load_entities(&world, pos.chunk_position());
    let (player, _peer) = test_support::java_sound_recipient(&server, &world, "Looter")?;
    let beside = Vector3::new(9.5, 64.0, 8.5);
    player.living_entity.entity.set_pos(beside);
    let state = Block::VAULT.default_state.id;
    world.set_block_state(&pos, state, BlockFlags::NOTIFY_ALL);
    let vault = world.get_block_entity(&pos).ok_or("no vault")?;
    let tick_at = |now| {
        world.level_time.lock().map_err(|_| "lock")?.world_age = now;
        vault.tick(&world);
        let state = world.get_block_state_id(&pos);
        Ok::<_, &str>(VaultLikeProperties::from_state_id(state).vault_state)
    };
    let shown = || {
        let nbt = vault.chunk_data_nbt()?;
        let shared = nbt.get_compound("shared_data")?;
        ItemStack::read_item_stack(shared.get_compound("display_item")?)
    };
    let hide = Arc::new(AtomicBool::new(true));
    let hidden = hide.clone();
    change(&server, move |event: &mut VaultDisplayItemEvent| {
        event.cancelled = hidden.load(Relaxed);
    });
    assert_eq!(tick_at(20)?, VaultState::Active);
    assert!(shown().is_none());
    hide.store(false, Relaxed);
    assert_eq!(tick_at(40)?, VaultState::Active);
    assert!(shown().is_some());

    let mut keys = ItemStack::new(2, &Item::TRIAL_KEY);
    let vault_entity = vault
        .as_any()
        .downcast_ref::<VaultBlockEntity>()
        .ok_or("no vault")?;
    assert!(vault_entity.insert_key(&world, &player, &mut keys));
    assert_eq!(keys.item_count, 1);
    assert_eq!(tick_at(53)?, VaultState::Unlocking);
    assert_eq!(tick_at(54)?, VaultState::Ejecting);
    let items = || world.entities.load().len();
    let mut now = 74;
    assert_eq!(tick_at(now)?, VaultState::Ejecting);
    assert_eq!(items(), 1);
    while tick_at(now + 20)? == VaultState::Ejecting {
        now += 20;
        assert!(now < 1000);
    }
    assert!(shown().is_none());
    assert!(!vault_entity.insert_key(&world, &player, &mut keys));

    let mut saved = NbtCompound::new();
    vault.write_nbt(&mut saved);
    let again = VaultBlockEntity::from_nbt(&saved, pos);
    let mut saved_again = NbtCompound::new();
    again.write_nbt(&mut saved_again);
    assert_eq!(saved, saved_again);
    let rewarded = saved
        .get_compound("server_data")
        .and_then(|data| data.get_list("rewarded_players"));
    assert_eq!(rewarded.map(<[_]>::len), Some(1));
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_catalyst_turns_experience_into_sculk() -> TestResult {
    let folder = tempfile::tempdir()?;
    let server = test_support::server(&folder).await?;
    let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
    for (x, z) in [(0, 0), (0, 1), (1, 0), (1, 1)] {
        let chunk = Vector2::new(x, z);
        let empty = ChunkData::empty_sync(x, z);
        world.level.loaded_chunks.insert(chunk, empty);
        test_support::load_entities(&world, chunk);
    }
    let chunks = (0..4).map(|i| Vector2::new(i % 2, i / 2));
    *world.active_chunks.write().map_err(|_| "lock")? = Arc::new(chunks.collect());
    for (x, z) in (8..25).flat_map(|x| (8..25).map(move |z| (x, z))) {
        let floor = Block::DIRT.default_state.id;
        world.set_block_state(&BlockPos::new(x, 63, z), floor, BlockFlags::empty());
    }
    let (near, far) = (BlockPos::new(16, 64, 16), BlockPos::new(20, 64, 16));
    for pos in [near, far] {
        let state = Block::SCULK_CATALYST.default_state.id;
        world.set_block_state(&pos, state, BlockFlags::NOTIFY_ALL);
    }
    let blooms = |pos: &BlockPos| {
        SculkCatalystLikeProperties::from_state_id(world.get_block_state_id(pos)).bloom
    };
    let refuse = Arc::new(AtomicBool::new(true));
    let refused = refuse.clone();
    change(&server, move |event: &mut SculkBloomEvent| {
        event.cancelled = refused.load(Relaxed);
        event.charge = 500;
    });
    let kill = || {
        let place = Vector3::new(15.5, 64.0, 14.5);
        let cow = from_type(&EntityType::COW, place, &world, uuid::Uuid::new_v4());
        world.spawn_entity(cow.clone());
        let living = cow.get_living_entity()?;
        living.on_death(DamageType::GENERIC, None, None);
        Some(living.experience_consumed.load(Relaxed))
    };
    assert_eq!(kill(), Some(false));
    assert!(!blooms(&near));
    refuse.store(false, Relaxed);
    assert_eq!(kill(), Some(true));
    assert!(blooms(&near) && !blooms(&far));

    let catalyst = world.get_block_entity(&near).ok_or("no catalyst")?;
    let mut saved = NbtCompound::new();
    catalyst.write_nbt(&mut saved);
    assert_eq!(saved.get_list("cursors").map(<[_]>::len), Some(1));
    let loaded = SculkCatalystBlockEntity::from_nbt(&saved, near);
    let mut saved_again = NbtCompound::new();
    loaded.write_nbt(&mut saved_again);
    assert_eq!(saved, saved_again);
    for _ in 0..200 {
        catalyst.tick(&world);
    }
    let floor = (8..25).flat_map(|x| (8..25).map(move |z| BlockPos::new(x, 63, z)));
    let sculk = floor.filter(|pos| world.get_block(pos) == &Block::SCULK);
    assert!(sculk.count() > 3);
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn plugins_hear_of_chunks() -> TestResult {
    let folder = tempfile::tempdir()?;
    let server = test_support::server(&folder).await?;
    let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
    let heard = Arc::new(Mutex::new(Vec::new()));
    let hear = |name: &'static str| {
        let heard = heard.clone();
        move |place: String| {
            if let Ok(mut heard) = heard.lock() {
                heard.push((name, place));
            }
        }
    };
    let (tell, load) = (hear("load"), hear("entities"));
    change(&server, move |event: &mut ChunkLoad| {
        tell(format!("{} {}", event.chunk.x, event.chunk.z));
    });
    change(&server, move |event: &mut EntitiesLoadEvent| {
        load(format!("{}", event.entity_count));
    });
    let (tell, save) = (hear("structure"), hear("save"));
    change(&server, move |event: &mut AsyncStructureGenerateEvent| {
        tell(event.structure_name.clone());
    });
    change(&server, move |event: &mut ChunkSave| {
        save(format!("{} {}", event.chunk.x, event.chunk.z));
    });

    let pos = Vector2::new(40, 41);
    let chunk = ChunkData::empty_sync(pos.x, pos.y);
    world.level.insert_loaded_chunk(pos, chunk.clone());
    let igloo = (StructureKeys::Igloo, BlockPos::new(640, 64, 656));
    world.level.new_structures.push(igloo);
    world.update_active_chunks();
    test_support::load_entities(&world, pos);
    chunk.mark_dirty(true);
    world.before_chunk_save(&chunk, false);
    let is_saved = || heard.lock().is_ok_and(|heard| heard.len() > 3);
    for _ in 0..500 {
        if is_saved() {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    let heard = heard.lock().map_err(|_| "lock")?;
    let expected = [
        ("structure", "minecraft:igloo"),
        ("load", "40 41"),
        ("entities", "0"),
        ("save", "40 41"),
    ];
    let heard: Vec<_> = heard.iter().map(|(name, at)| (*name, &**at)).collect();
    assert_eq!(heard, expected);
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_changed_result_pickup_and_packet_count() -> TestResult {
    use super::api::events::entity::entity_pickup_item::EntityPickupItemEvent;
    use super::api::events::inventory::prepare_smithing::PrepareSmithingEvent;
    use crate::plugin::server::packet::PacketSentEvent;
    use pumpkin_data::packet::CURRENT_MC_VERSION;
    use pumpkin_inventory::smithing_table_screen_handler::SmithingTableScreenHandler;
    use pumpkin_protocol::java::client::play::{CKeepAlive, CSetSelectedSlot};
    use pumpkin_protocol::java::packet_decoder::TCPNetworkDecoder;
    use pumpkin_protocol::packet::MultiVersionJavaPacket;

    let folder = tempfile::tempdir()?;
    let server = test_support::server(&folder).await?;
    let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
    let (player, peer) = test_support::java_sound_recipient(&server, &world, "User")?;

    let table = SmithingTableScreenHandler::new(1, &player.inventory, None);
    for (slot, item) in [
        &Item::NETHERITE_UPGRADE_SMITHING_TEMPLATE,
        &Item::DIAMOND_SWORD,
        &Item::NETHERITE_INGOT,
    ]
    .into_iter()
    .enumerate()
    {
        table
            .input_inventory
            .set_stack(slot, ItemStack::new(1, item));
    }
    let result = || {
        table.update_output_for(player.as_ref());
        table.output_inventory.get_stack(0).item
    };
    assert_eq!(result(), &Item::NETHERITE_SWORD);
    change(&server, |event: &mut PrepareSmithingEvent| {
        assert_eq!(event.result_item.as_deref(), Some("netherite_sword"));
        event.result_item = Some("minecraft:stick".to_owned());
    });
    assert_eq!(result(), &Item::STICK);

    // Three of the ten stay on the ground.
    change(&server, |event: &mut EntityPickupItemEvent| event.count = 7);
    let place = player.living_entity.entity.pos.load();
    let item = from_type(&EntityType::ITEM, place, &world, uuid::Uuid::new_v4());
    let mut saved = NbtCompound::new();
    item.write_nbt(&mut saved);
    let stack = ItemStack::new(10, &Item::DIRT);
    saved.put("Item", stack.to_nbt().ok_or("a stack")?);
    saved.put_short("PickupDelay", 0);
    item.read_nbt_non_mut(&saved);
    item.on_player_collision(&player);
    assert_eq!(player.inventory.held_item().item_count, 7);
    let mut saved = NbtCompound::new();
    item.write_nbt(&mut saved);
    let left = saved
        .get_compound("Item")
        .and_then(|item| item.get_int("count"));
    assert_eq!(left, Some(3));

    let slot = CSetSelectedSlot::to_id(CURRENT_MC_VERSION);
    change(&server, move |event: &mut PacketSentEvent| {
        if event.packet_id == slot {
            event.payload = vec![6].into();
        }
    });
    let java = player.client.java().ok_or("a Java client")?;
    assert!(java.try_send_packet(&CSetSelectedSlot::new(2)));
    assert!(java.try_send_packet(&CKeepAlive::new(1)));
    let mut decoder = TCPNetworkDecoder::new(tokio::io::BufReader::new(peer));
    let packets =
        test_support::read_java_packets_through_marker(&mut decoder, CURRENT_MC_VERSION, 1).await?;
    let packet = packets.iter().rfind(|packet| packet.id == slot);
    assert_eq!(packet.ok_or("no packet")?.payload.as_ref(), [6]);
    server.shutdown().await;
    Ok(())
}
