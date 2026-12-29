//! What plugins do in the middle of a use, how weapons shoot, and what a stack keeps.
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::sync::{Arc, PoisonError};

use pumpkin_data::data_component::DataComponent;
use pumpkin_data::data_component_impl::{
    AttributeModifiersImpl, BundleContentsImpl, ChargedProjectilesImpl, CustomDataImpl,
    CustomNameImpl, DataComponentImpl, EnchantmentsImpl, EquipmentSlot, UseCooldownImpl,
};
use pumpkin_data::item_stack::ItemStack;
use pumpkin_data::{
    Block, BlockDirection, Enchantment, dimension::Dimension, entity::EntityType, item::Item,
};
use pumpkin_nbt::{compound::NbtCompound, tag::NbtTag};
use pumpkin_protocol::codec::var_int::VarInt;
use pumpkin_protocol::java::server::play::{SInteract, SUseItem, SUseItemOn};
use pumpkin_util::Hand;
use pumpkin_util::math::{position::BlockPos, vector3::Vector3};
use pumpkin_world::{chunk::ChunkData, world::BlockFlags};
use tokio::io::DuplexStream;

use super::ItemBehaviour;
use super::items::bow::BowItem;
use super::items::bucket::{EmptyBucketItem, FilledBucketItem};
use super::items::bundle::BundleItem;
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
use crate::plugin::api::events::Payload;
use crate::plugin::api::events::block::{
    block_fertilize::BlockFertilizeEvent, block_ignite::BlockIgniteEvent,
    block_place::BlockPlaceEvent,
};
use crate::plugin::api::events::entity::{
    entity_enter_love_mode::EntityEnterLoveModeEvent, entity_shoot_bow::EntityShootBowEvent,
    entity_spawn::EntitySpawnEvent, food_level_change::FoodLevelChangeEvent,
    projectile_hit::ProjectileHitEvent, projectile_launch::ProjectileLaunchEvent,
};
use crate::plugin::api::events::hanging::hanging_place::HangingPlaceEvent;
use crate::plugin::api::events::player::player_bucket::{
    PlayerBucketEmptyEvent, PlayerBucketFillEvent,
};
use crate::plugin::api::events::player::player_riptide::PlayerRiptideEvent;
use crate::plugin::api::events::player::{
    fish::PlayerFishEvent, player_item_damage::PlayerItemDamageEvent,
    player_name_entity::PlayerNameEntityEvent,
    player_statistic_increment::PlayerStatisticIncrementEvent,
};
use crate::plugin::api::events::server::map_initialize::MapInitializeEvent;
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

/// Where a plugin puts emeralds into the hand.
struct Swaps {
    player: Arc<Player>,
    /// The event that does it next.
    wanted: std::sync::Mutex<&'static str>,
}

impl Swaps {
    fn at(&self, event: &str) {
        let mut wanted = self.wanted.lock().unwrap_or_else(PoisonError::into_inner);
        if *wanted == event {
            *wanted = "";
            drop(wanted);
            let emeralds = ItemStack::new(3, &Item::EMERALD);
            self.player.inventory.set_held_item(emeralds);
        }
    }

    fn listen<E: Payload + Send + Sync + 'static>(
        self: &Arc<Self>,
        server: &Arc<Server>,
        name: &'static str,
    ) {
        let swaps = self.clone();
        change(server, move |_: &mut E| swaps.at(name));
    }

    /// Uses `stack` and looks whether the emeralds are still there.
    fn check(&self, stack: ItemStack, event: &'static str, usage: impl FnOnce()) {
        let name = stack.item.registry_key;
        self.player.inventory.set_held_item(stack);
        *self.wanted.lock().unwrap_or_else(PoisonError::into_inner) = event;
        usage();
        let wanted =
            std::mem::take(&mut *self.wanted.lock().unwrap_or_else(PoisonError::into_inner));
        assert_eq!(wanted, "", "{name} never got to its event");
        let held = self.player.inventory.held_item();
        assert_eq!((held.item, held.item_count), (&Item::EMERALD, 3), "{name}");
        self.player.living_entity.clear_active_hand();
        let world = self.player.world();
        for entity in world.entities.load().iter() {
            world.remove_entity(entity.as_ref());
        }
    }
}

/// Every kind of item, used with the packets of a client.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[expect(clippy::too_many_lines)]
async fn an_item_swapped_during_any_kind_of_use_stays() -> TestResult {
    let folder = tempfile::tempdir()?;
    let server = server(&folder).await?;
    let (world, player, _peer) = stage(&server)?;
    let client = player.client.java().ok_or("a Java client")?;
    let swaps = Arc::new(Swaps {
        player: player.clone(),
        wanted: std::sync::Mutex::default(),
    });
    swaps.listen::<BlockPlaceEvent>(&server, "place");
    swaps.listen::<BlockIgniteEvent>(&server, "ignite");
    swaps.listen::<BlockFertilizeEvent>(&server, "fertilize");
    swaps.listen::<HangingPlaceEvent>(&server, "hang");
    swaps.listen::<EntitySpawnEvent>(&server, "spawn");
    swaps.listen::<ProjectileLaunchEvent>(&server, "launch");
    swaps.listen::<PlayerItemDamageEvent>(&server, "damage");
    swaps.listen::<PlayerFishEvent>(&server, "fish");
    swaps.listen::<MapInitializeEvent>(&server, "map");
    swaps.listen::<PlayerStatisticIncrementEvent>(&server, "count");
    swaps.listen::<PlayerNameEntityEvent>(&server, "name");
    swaps.listen::<EntityEnterLoveModeEvent>(&server, "love");
    let set = |place: &BlockPos, block: &Block| {
        world.set_block_state(place, block.default_state.id, BlockFlags::FORCE_STATE);
    };

    // On a block next to the player.
    let floor = PLACE.down().east().east();
    for (item, block, event) in [
        (&Item::STONE, &Block::STONE, "place"),
        (&Item::OAK_DOOR, &Block::STONE, "place"),
        (&Item::FLINT_AND_STEEL, &Block::STONE, "ignite"),
        (&Item::FIRE_CHARGE, &Block::STONE, "ignite"),
        (&Item::BONE_MEAL, &Block::GRASS_BLOCK, "fertilize"),
        (&Item::ITEM_FRAME, &Block::STONE, "hang"),
        (&Item::ARMOR_STAND, &Block::STONE, "spawn"),
        (&Item::END_CRYSTAL, &Block::OBSIDIAN, "spawn"),
        (&Item::MINECART, &Block::RAIL, "spawn"),
        (&Item::PIG_SPAWN_EGG, &Block::STONE, "spawn"),
        (&Item::FIREWORK_ROCKET, &Block::STONE, "launch"),
        (&Item::IRON_HOE, &Block::DIRT, "damage"),
        (&Item::IRON_SHOVEL, &Block::GRASS_BLOCK, "damage"),
        (&Item::IRON_AXE, &Block::OAK_LOG, "damage"),
    ] {
        for place in [floor.up(), floor.up_height(2)] {
            set(&place, &Block::AIR);
        }
        set(&floor.down(), &Block::STONE);
        set(&floor, block);
        let usage = SUseItemOn {
            hand: VarInt(0),
            position: floor,
            face: VarInt(BlockDirection::Up.to_index().into()),
            cursor_pos: Vector3::new(0.5, 1.0, 0.5),
            inside_block: false,
            is_against_world_border: false,
            sequence: VarInt(1),
        };
        swaps.check(ItemStack::new(1, item), event, || {
            let done = client.handle_use_item_on(&player, &usage, &server);
            assert!(done.is_ok(), "{}", item.registry_key);
        });
    }

    // Into the air. The player looks down into water.
    let water = PLACE.down();
    set(&water.down(), &Block::STONE);
    set(&water, &Block::WATER);
    let look = |pitch| SUseItem {
        hand: VarInt(0),
        sequence: VarInt(1),
        yaw: 0.0,
        pitch,
    };
    let mut bundle = ItemStack::new(1, &Item::BUNDLE);
    let contents = vec![ItemStack::new(5, &Item::DIRT)];
    bundle.set_data_component(BundleContentsImpl::new(contents));
    let one = |item| ItemStack::new(1, item);
    for (stack, pitch, event) in [
        (ItemStack::new(2, &Item::SNOWBALL), -90.0, "launch"),
        (ItemStack::new(2, &Item::EGG), -90.0, "launch"),
        (ItemStack::new(2, &Item::ENDER_PEARL), -90.0, "launch"),
        (ItemStack::new(2, &Item::EXPERIENCE_BOTTLE), -90.0, "launch"),
        (ItemStack::new(2, &Item::WIND_CHARGE), -90.0, "launch"),
        (one(&Item::SPLASH_POTION), -90.0, "launch"),
        (one(&Item::LINGERING_POTION), -90.0, "launch"),
        (one(&Item::FISHING_ROD), -90.0, "fish"),
        (one(&Item::OAK_BOAT), 90.0, "spawn"),
        (ItemStack::new(2, &Item::PIG_SPAWN_EGG), 90.0, "spawn"),
        (ItemStack::new(2, &Item::MAP), -90.0, "map"),
        (one(&Item::MAP), -90.0, "map"),
        (bundle, -90.0, "spawn"),
        (ItemStack::new(2, &Item::GLASS_BOTTLE), 90.0, "count"),
        (one(&Item::GLASS_BOTTLE), 90.0, "count"),
    ] {
        swaps.check(stack.clone(), event, || {
            let bundle = stack.item == &Item::BUNDLE;
            client.handle_use_item(&player, &look(pitch), &server);
            if bundle {
                // It empties while it is held.
                BundleItem.on_use_tick(&stack, player.as_ref(), 200);
            }
        });
    }

    // On an entity.
    let near = PLACE.to_centered_f64().add_raw(1.0, 0.0, 0.0);
    let mut name = ItemStack::new(2, &Item::NAME_TAG);
    let text = pumpkin_util::text::TextComponent::text("Bob");
    name.set_data_component(CustomNameImpl { name: text });
    for (stack, kind, event) in [
        (name, &EntityType::COW, "name"),
        (ItemStack::new(2, &Item::WHEAT), &EntityType::COW, "love"),
        (one(&Item::SHEARS), &EntityType::SHEEP, "damage"),
    ] {
        let target = from_type(kind, near, &world, uuid::Uuid::new_v4());
        assert!(world.add_entity_silent(target.clone()));
        let interact = SInteract {
            entity_id: VarInt(target.get_entity().entity_id),
            r#type: VarInt(2),
            target_position: Some(Vector3::new(0.0, 0.5, 0.0)),
            hand: Some(VarInt(0)),
            sneaking: false,
        };
        swaps.check(stack, event, || {
            client.handle_interact(&player, &interact, &server);
        });
    }

    // While riding.
    let pig = from_type(&EntityType::PIG, near, &world, uuid::Uuid::new_v4());
    let living = pig.get_living_entity().ok_or("a pig")?;
    living
        .entity_equipment
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .put(&EquipmentSlot::SADDLE, one(&Item::SADDLE));
    assert!(world.add_entity_silent(pig.clone()));
    player
        .inventory
        .set_held_item(one(&Item::CARROT_ON_A_STICK));
    let rides = pig.get_entity().add_passenger(pig.clone(), player.clone());
    assert!(rides);
    swaps.check(one(&Item::CARROT_ON_A_STICK), "damage", || {
        client.handle_use_item(&player, &look(0.0), &server);
    });
    server.shutdown().await;
    Ok(())
}
