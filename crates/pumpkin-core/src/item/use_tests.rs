//! What plugins do in the middle of a use, how weapons shoot, and what a stack keeps.
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};

use pumpkin_data::data_component::DataComponent;
use pumpkin_data::data_component_impl::{
    AttributeModifiersImpl, ChargedProjectilesImpl, CustomDataImpl, DataComponentImpl,
    EnchantmentsImpl, UseCooldownImpl,
};
use pumpkin_data::item_stack::ItemStack;
use pumpkin_data::{Block, Enchantment, dimension::Dimension, entity::EntityType, item::Item};
use pumpkin_nbt::{compound::NbtCompound, tag::NbtTag};
use pumpkin_util::Hand;
use pumpkin_util::math::{position::BlockPos, vector3::Vector3};
use pumpkin_world::{chunk::ChunkData, world::BlockFlags};
use tokio::io::DuplexStream;

use super::ItemBehaviour;
use super::items::bow::BowItem;
use super::items::bucket::{EmptyBucketItem, FilledBucketItem};
use super::items::crossbow::CrossbowItem;
use super::items::trident::TridentItem;
use crate::entity::EntityBase;
use crate::entity::ai::test_support::{java_sound_recipient, server, server_with_mods};
use crate::entity::player::Player;
use crate::entity::projectile::{ProjectileHit, may_hit};
use crate::entity::r#type::from_type;
use crate::mods::Answer;
use crate::mods::questions::{
    FINDING_AMMO,
    tests::{Answers, bytes},
};
use crate::plugin::api::events::entity::{
    entity_shoot_bow::EntityShootBowEvent, food_level_change::FoodLevelChangeEvent,
    projectile_hit::ProjectileHitEvent, projectile_launch::ProjectileLaunchEvent,
};
use crate::plugin::api::events::player::player_bucket::{
    PlayerBucketEmptyEvent, PlayerBucketFillEvent,
};
use crate::plugin::api::events::player::player_riptide::PlayerRiptideEvent;
use crate::plugin::event_change_tests::change;
use crate::server::Server;
use crate::stores::moves::tests::add_test_items;
use crate::world::World;

type TestResult = Result<(), Box<dyn std::error::Error>>;
type Stage = (Arc<World>, Arc<Player>, DuplexStream);

const PLACE: BlockPos = BlockPos::new(8, 70, 8);

fn stage(server: &Arc<Server>) -> Result<Stage, Box<dyn std::error::Error>> {
    let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
    let chunks = &world.level.loaded_chunks;
    chunks.insert(PLACE.chunk_position(), ChunkData::empty_sync(0, 0));
    let (player, peer) = java_sound_recipient(server, &world, "User")?;
    player.set_client_loaded(true);
    player
        .permission_lvl
        .store(pumpkin_util::permission::PermissionLvl::Four);
    player.get_entity().set_pos(PLACE.to_centered_f64());
    Ok((world, player, peer))
}

fn enchanted(item: &'static Item, enchantment: &'static Enchantment, level: i32) -> ItemStack {
    let mut stack = ItemStack::new(1, item);
    let enchantment = vec![(enchantment, level)].into();
    let enchantments = EnchantmentsImpl { enchantment };
    let enchantments = Some(enchantments.to_dyn());
    stack
        .patch
        .push((DataComponent::Enchantments, enchantments));
    stack
}

/// The plugin puts emeralds into the hand while the item is used. They have to stay.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_item_swapped_in_the_middle_of_a_use_stays() -> TestResult {
    let folder = tempfile::tempdir()?;
    let server = server(&folder).await?;
    let (world, player, _peer) = stage(&server)?;
    let asked = Arc::new(AtomicU32::new(0));
    let swap = {
        let (player, asked) = (player.clone(), asked.clone());
        move || {
            asked.fetch_add(1, Relaxed);
            let emeralds = ItemStack::new(3, &Item::EMERALD);
            player.inventory.set_held_item(emeralds);
        }
    };
    let again = swap.clone();
    change(&server, move |_: &mut FoodLevelChangeEvent| again());
    let again = swap.clone();
    change(&server, move |_: &mut EntityShootBowEvent| again());
    let again = swap.clone();
    change(&server, move |_: &mut PlayerRiptideEvent| again());
    let again = swap.clone();
    change(&server, move |_: &mut PlayerBucketFillEvent| again());
    change(&server, move |_: &mut PlayerBucketEmptyEvent| swap());

    let living = &player.living_entity;
    let hold = |stack: &ItemStack| player.inventory.set_held_item(stack.clone());
    let stays = |name: &str| {
        let held = player.inventory.held_item();
        assert_eq!((held.item, held.item_count), (&Item::EMERALD, 3), "{name}");
        assert_eq!(asked.swap(0, Relaxed), 1, "{name}");
        living.clear_active_hand();
    };

    player.hunger_manager.level.store(5);
    let bread = ItemStack::new(2, &Item::BREAD);
    hold(&bread);
    living.set_active_hand(Hand::Right, bread.clone(), 1);
    living.finish_using(player.as_ref(), &bread);
    stays("bread");

    let bow = ItemStack::new(1, &Item::BOW);
    player
        .inventory
        .set_slot(20, ItemStack::new(5, &Item::ARROW));
    hold(&bow);
    living.set_active_hand(Hand::Right, bow.clone(), BowItem::USE_DURATION - 20);
    BowItem::release_bow(&player, &bow);
    stays("bow");
    assert_eq!(player.inventory.get_slot(20).item_count, 4);

    let mut crossbow = ItemStack::new(1, &Item::CROSSBOW);
    let arrow = ItemStack::new(1, &Item::ARROW).to_nbt().ok_or("an arrow")?;
    crossbow.set_data_component(ChargedProjectilesImpl {
        projectiles: vec![arrow],
    });
    hold(&crossbow);
    CrossbowItem.normal_use_with_hand(crossbow.item, &player, 0.0, 0.0, Hand::Right);
    stays("crossbow");

    let trident = enchanted(&Item::TRIDENT, &Enchantment::RIPTIDE, 1);
    let water = Block::WATER.default_state.id;
    world.set_block_state(&PLACE, water, BlockFlags::FORCE_STATE);
    player.get_entity().touching_water.store(true, Relaxed);
    hold(&trident);
    living.set_active_hand(Hand::Right, trident.clone(), 72000 - 20);
    TridentItem.on_stopped_using(&trident, &player);
    stays("trident");

    // The player looks straight down.
    let floor = PLACE.down();
    let stone = Block::STONE.default_state.id;
    world.set_block_state(&PLACE, water, BlockFlags::FORCE_STATE);
    world.set_block_state(&floor, stone, BlockFlags::FORCE_STATE);
    hold(&ItemStack::new(1, &Item::BUCKET));
    EmptyBucketItem.normal_use_with_hand(&Item::BUCKET, &player, 0.0, 90.0, Hand::Right);
    stays("empty bucket");
    assert!(world.get_block_state(&PLACE).is_air());
    hold(&ItemStack::new(1, &Item::WATER_BUCKET));
    FilledBucketItem.normal_use_with_hand(&Item::WATER_BUCKET, &player, 0.0, 90.0, Hand::Right);
    stays("full bucket");
    assert_eq!(world.get_block(&PLACE), &Block::WATER);
    let buckets = (0..36).filter(|slot| {
        let item = player.inventory.get_slot(*slot).item;
        item == &Item::WATER_BUCKET || item == &Item::BUCKET
    });
    assert_eq!(buckets.count(), 0);
    server.shutdown().await;
    Ok(())
}

/// Holds and lets go of `weapon`, and returns what flies.
fn shoot(
    world: &Arc<World>,
    player: &Arc<Player>,
    weapon: &ItemStack,
) -> Option<Arc<dyn EntityBase>> {
    let before: Vec<i32> = world
        .entities
        .load()
        .iter()
        .map(|entity| entity.get_entity().entity_id)
        .collect();
    let registry = player.world().server.upgrade()?.item_registry.clone();
    player.inventory.set_held_item(weapon.clone());
    let living = &player.living_entity;
    registry.on_use(weapon, player, Hand::Right);
    living.item_use_time.store(72000 - 30, Relaxed);
    registry.on_stopped_using(weapon, player);
    if super::is_like(weapon.item, &Item::CROSSBOW) {
        // The first use loads it, and the second one shoots.
        registry.on_use(weapon, player, Hand::Right);
    }
    living.clear_active_hand();
    let entities = world.entities.load();
    let mut new = entities.iter().filter(|entity| {
        let id = entity.get_entity().entity_id;
        !before.contains(&id)
    });
    new.next().cloned()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn vanilla_weapons_and_those_of_mods_shoot_alike() -> TestResult {
    add_test_items();
    // A mod has the ammunition. There is none in the inventory.
    let ammunition = Some(ItemStack::new(9, &Item::SPECTRAL_ARROW));
    let mods = Arc::new(Answers {
        answers: vec![(FINDING_AMMO, Answer::Usual, bytes(&ammunition))],
        news: std::sync::Mutex::default(),
    });
    let folder = tempfile::tempdir()?;
    let server = server_with_mods(&folder, mods).await?;
    let (world, player, _peer) = stage(&server)?;
    let launches = Arc::new(AtomicU32::new(0));
    let hits = Arc::new(AtomicU32::new(0));
    let stops = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let (count, stop) = (launches.clone(), stops.clone());
    change(&server, move |event: &mut ProjectileLaunchEvent| {
        count.fetch_add(1, Relaxed);
        event.cancelled = stop.load(Relaxed);
    });
    let (count, stop) = (hits.clone(), stops.clone());
    change(&server, move |event: &mut ProjectileHitEvent| {
        count.fetch_add(1, Relaxed);
        event.cancelled = stop.load(Relaxed);
    });

    let spectral = &EntityType::SPECTRAL_ARROW;
    let (power, impaling) = (&Enchantment::POWER, &Enchantment::IMPALING);
    for (name, kind, enchantment) in [
        ("bow", spectral, power),
        ("test:longbow", spectral, power),
        ("crossbow", spectral, power),
        ("test:repeater", spectral, power),
        ("trident", &EntityType::TRIDENT, impaling),
        ("test:harpoon", &EntityType::TRIDENT, impaling),
    ] {
        let item = Item::from_registry_key(name).ok_or(name)?;
        let mut hurts = Vec::new();
        for weapon in [ItemStack::new(1, item), enchanted(item, enchantment, 5)] {
            let shot = shoot(&world, &player, &weapon).ok_or(name)?;
            assert_eq!(shot.get_entity().entity_type, kind, "{name}");
            assert_eq!(launches.swap(0, Relaxed), 1, "{name}");

            // Its enchantments are read when it hits.
            let place = PLACE.to_centered_f64().add_raw(3.0, 0.0, 0.0);
            let guardian = &EntityType::ELDER_GUARDIAN;
            let target = from_type(guardian, place, &world, uuid::Uuid::new_v4());
            assert!(world.add_entity_silent(target.clone()));
            let hit = || ProjectileHit::Entity {
                entity: target.clone(),
                hit_pos: place,
                normal: Vector3::new(-1.0, 0.0, 0.0),
            };
            let living = target.get_living_entity().ok_or("not alive")?;
            let health = living.health.load();
            stops.store(true, Relaxed);
            assert!(!may_hit(shot.as_ref(), &hit()));
            assert_eq!((hits.swap(0, Relaxed), living.health.load()), (1, health));
            stops.store(false, Relaxed);
            assert!(may_hit(shot.as_ref(), &hit()));
            shot.on_hit(hit());
            assert_eq!(hits.swap(0, Relaxed), 1, "{name}");
            hurts.push(health - living.health.load());
            world.remove_entity(target.as_ref());
            world.remove_entity(shot.as_ref());
        }
        assert!(
            hurts[0] > 0.0 && hurts[1] > hurts[0] + 1.0,
            "{name} {hurts:?}"
        );
        stops.store(true, Relaxed);
        assert!(shoot(&world, &player, &ItemStack::new(1, item)).is_none());
        assert_eq!(launches.swap(0, Relaxed), 1, "{name}");
        stops.store(false, Relaxed);
    }
    server.shutdown().await;
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_stack_keeps_its_values_on_the_ground_and_after_a_restart() -> TestResult {
    let mut data = NbtCompound::new();
    data.put_int("test:charge", 42);
    let mut modifier = NbtCompound::new();
    for (name, value) in [
        ("type", "minecraft:attack_damage"),
        ("id", "test:sharp"),
        ("operation", "add_value"),
        ("slot", "mainhand"),
    ] {
        modifier.put_string(name, value.to_owned());
    }
    modifier.put_double("amount", 6.5);
    let modifiers = NbtTag::List(vec![NbtTag::Compound(modifier)]);
    let modifiers = AttributeModifiersImpl::read_data(&modifiers).ok_or("no modifiers")?;
    let mut stack = ItemStack::new(1, &Item::STICK);
    stack.set_data_component(CustomDataImpl::new(data));
    stack.set_data_component(modifiers);
    stack.set_data_component(UseCooldownImpl::new(2.5, Some("test:wand".to_owned())));

    let folder = tempfile::tempdir()?;
    let first = server(&folder).await?;
    let (world, player, _peer) = stage(&first)?;
    player.inventory.set_held_item(stack.clone());
    player.drop_held_item(false);
    assert!(player.inventory.held_item().is_empty());
    let entities = world.entities.load();
    let mut items = entities.iter();
    let item = items.find(|entity| entity.get_entity().entity_type == &EntityType::ITEM);
    let item = item.ok_or("nothing was dropped")?;
    // The chunk is saved and loaded while it lies there.
    let mut saved = NbtCompound::new();
    item.write_nbt(&mut saved);
    saved.put_short("PickupDelay", 0);
    let place = PLACE.to_centered_f64();
    let loaded = from_type(&EntityType::ITEM, place, &world, uuid::Uuid::new_v4());
    loaded.read_nbt_non_mut(&saved);
    loaded.on_player_collision(&player);
    let same = |held: &ItemStack| held.are_items_and_components_equal(&stack);
    assert!(same(&player.inventory.held_item()));

    first
        .player_data_storage
        .extract_data_and_save_player(&player)?;
    let id = player.gameprofile.id;
    player.remove().await;
    first.shutdown().await;
    drop((entities, player, world, first));

    let second = server(&folder).await?;
    let (_, player, _peer) = stage(&second)?;
    let saved = second.player_data_storage.load_data(&id)?;
    player.read_nbt_non_mut(&saved.ok_or("the player was not saved")?);
    let held = player.inventory.held_item();
    assert!(same(&held));
    assert!(!player.is_on_cooldown("test:wand"));
    player.apply_use_cooldown(&held);
    assert!(player.is_on_cooldown("test:wand"));
    second.shutdown().await;
    Ok(())
}
