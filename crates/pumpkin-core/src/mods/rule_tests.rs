//! What packs and mods say about one thing changes only that thing.
use std::sync::{Arc, Once};

use pumpkin_data::block_properties::{OakDoorLikeProperties, RailShape, is_air};
use pumpkin_data::data_component_impl::PotionContentsImpl;
use pumpkin_data::dimension::Dimension;
use pumpkin_data::effect::StatusEffect;
use pumpkin_data::entity::EntityType;
use pumpkin_data::item::Item;
use pumpkin_data::item_stack::ItemStack;
use pumpkin_data::mod_potions::FIRST_ID;
use pumpkin_data::pack_tags::{ChangedTag, replace};
use pumpkin_data::potion::Potion;
use pumpkin_data::tag::RegistryKey;
use pumpkin_data::{Block, BlockDirection, BlockState, tag};
use pumpkin_util::PermissionLvl;
use pumpkin_util::math::{position::BlockPos, vector3::Vector3};
use pumpkin_world::chunk::ChunkData;
use pumpkin_world::world::BlockFlags;
use uuid::Uuid;

use super::hooks::{BlockHook, tests::HookMods};
use crate::block::blocks::redstone::rails::fitting_shape;
use crate::block::blocks::{bubble_column, coral, falling::FallingBlock, farmland, sponge};
use crate::block::entities::brewing_stand::tests::add_test_potion;
use crate::block::mod_block::tests::add_test_blocks;
use crate::command::{CapturedOutput, CommandSender};
use crate::entity::ai::brain::sensing::villager_hostiles::hostile_distance;
use crate::entity::ai::pathfinder::{node::PathType, pathfinding_context::PathfindingContext};
use crate::entity::ai::test_support::{java_sound_recipient, load_pack, server, server_with_mods};
use crate::entity::area_effect_cloud::AreaEffectCloudEntity;
use crate::entity::combat::AttackType;
use crate::entity::item::ItemEntity;
use crate::entity::missing::tests::add_test_mobs;
use crate::entity::mob::Mob;
use crate::entity::mob::equipment::{is_bow, is_crossbow};
use crate::entity::passive::{parrot::imitation, sheep::SheepEntity};
use crate::entity::projectile::ProjectileHit;
use crate::entity::projectile::lingering_potion::LingeringPotionEntity;
use crate::entity::projectile::splash_potion::SplashPotionEntity;
use crate::entity::r#type::from_type;
use crate::entity::vehicle::minecart::behavior::pushable_by;
use crate::entity::{Entity, EntityBase};
use crate::item::items::bucket::bucket_evaporates;
use crate::test_support::TestWorld;
use crate::world::World;
use crate::world::mod_requests::ModRequest;

type TestResult = Result<(), Box<dyn std::error::Error>>;

const PLACE: BlockPos = BlockPos::new(8, 80, 8);

/// Tags that a pack fills, for all tests, because every world shares them. They name things that
/// no other test uses.
pub fn add_test_tags() {
    static DONE: Once = Once::new();
    DONE.call_once(|| {
        add_test_blocks();
        let tag = |registry, name: &str, value: &str, id| ChangedTag {
            registry,
            name: name.to_owned(),
            values: vec![value.to_owned()],
            ids: vec![id],
        };
        let block = |name, value| {
            let id = Block::from_name(value).unwrap().id.as_u16();
            tag(RegistryKey::Block, name, value, id)
        };
        let item = |name, item: &Item| tag(RegistryKey::Item, name, item.registry_key, item.id);
        let mob = |name, kind: &EntityType| {
            let value = format!("minecraft:{}", kind.resource_name);
            tag(RegistryKey::EntityType, name, &value, kind.id)
        };
        let up = tag::Block::MINECRAFT_ENABLES_BUBBLE_COLUMN_PUSH_UP;
        let mut bubbles = block(
            "minecraft:enables_bubble_column_push_up",
            "minecraft:lodestone",
        );
        bubbles.values.extend(up.0.iter().map(ToString::to_string));
        bubbles.ids.extend(up.1);
        let own = tag::Item::MINECRAFT_SWORDS;
        let mut swords = item("minecraft:swords", &Item::ECHO_SHARD);
        swords.values.extend(own.0.iter().map(ToString::to_string));
        swords.ids.extend(own.1);
        // What vanilla has in a tag, and more.
        let more = |name: &str, own: &tag::Tag, names: &[&str]| {
            let mut all = tag(RegistryKey::Block, name, names[0], 0);
            all.values = own.0.iter().map(ToString::to_string).collect();
            all.values.extend(names.iter().map(ToString::to_string));
            all.ids = own.1.to_vec();
            let id = |name: &&str| Block::from_name(name).unwrap().id.as_u16();
            all.ids.extend(names.iter().map(id));
            all
        };
        let mut gems = item("minecraft:beacon_payment_items", &Item::ECHO_SHARD);
        let own = tag::Item::MINECRAFT_BEACON_PAYMENT_ITEMS;
        gems.values.extend(own.0.iter().map(ToString::to_string));
        gems.ids.extend(own.1);
        let mut red = item("c:dyes/red", &Item::ECHO_SHARD);
        red.values.push(Item::RED_DYE.registry_key.to_owned());
        red.ids.push(Item::RED_DYE.id);
        let rails = ["test:pusher", "test:tipper"];
        let metal = ["test:deaf"];
        replace(vec![
            more(
                "minecraft:doors",
                &tag::Block::MINECRAFT_DOORS,
                &["test:door"],
            ),
            more("minecraft:rails", &tag::Block::MINECRAFT_RAILS, &rails),
            more(
                "minecraft:beacon_base_blocks",
                &tag::Block::MINECRAFT_BEACON_BASE_BLOCKS,
                &metal,
            ),
            gems,
            block("pumpkin:straight_rails", "minecraft:lodestone"),
            block("pumpkin:flat_rails", "minecraft:blue_ice"),
            block("pumpkin:notices_comparator_signals", "test:alarm"),
            bubbles,
            item("pumpkin:mob_bows", &Item::BLAZE_ROD),
            item("pumpkin:mob_crossbows", &Item::BREEZE_ROD),
            red,
            swords,
            mob("pumpkin:not_pushed_by_minecarts", &EntityType::PANDA),
            mob("pumpkin:does_not_push_minecarts", &EntityType::POLAR_BEAR),
        ]);
    });
}

fn add_chunk(world: &World) {
    let chunk = ChunkData::empty_sync(0, 0);
    let chunks = &world.level.loaded_chunks;
    chunks.insert(PLACE.chunk_position(), chunk);
}

#[test]
fn rails_of_packs_do_not_curve_or_climb() {
    add_test_tags();
    let (curve, climb) = (RailShape::SouthEast, RailShape::AscendingEast);
    let (north, east) = (RailShape::NorthSouth, RailShape::EastWest);
    for (block, curved, climbing) in [
        (&Block::RAIL, curve, climb),
        (&Block::LODESTONE, north, climb),
        (&Block::BLUE_ICE, curve, east),
    ] {
        assert_eq!(fitting_shape(block, curve, north), curved, "{}", block.name);
        assert_eq!(
            fitting_shape(block, climb, east),
            climbing,
            "{}",
            block.name
        );
    }
}

#[test]
fn packs_add_bows_dyes_and_blocks_below_bubbles() {
    add_test_tags();
    assert!(is_bow(&Item::BLAZE_ROD) && !is_crossbow(&Item::BLAZE_ROD));
    assert!(is_crossbow(&Item::BREEZE_ROD) && !is_bow(&Item::BREEZE_ROD));
    assert!(is_bow(&Item::BOW) && !is_bow(&Item::STICK));

    let color = |item| ItemStack::new(1, item).dye_color().map(|color| color.id());
    assert_eq!(color(&Item::ECHO_SHARD), color(&Item::RED_DYE));
    assert!(color(&Item::RED_DYE).is_some() && color(&Item::STICK).is_none());

    let rises = |block| bubble_column::kind_from_support(block).is_some();
    assert!(rises(&Block::LODESTONE) && rises(&Block::SOUL_SAND) && !rises(&Block::STONE));
}

#[test]
fn a_mob_of_a_mod_is_known_like_its_example() {
    add_test_mobs();
    let mob = |name: &str| EntityType::from_name(name).unwrap();
    assert_eq!(hostile_distance(mob("base:zombie")), Some(8.0));
    assert_eq!(hostile_distance(mob("base:cow")), None);
    let creeper = imitation(&EntityType::CREEPER);
    assert!(creeper.is_some() && imitation(mob("base:creeper")) == creeper);
    assert_eq!(imitation(mob("base:cow")), None);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn packs_choose_what_minecarts_push() {
    add_test_tags();
    let folder = tempfile::tempdir().unwrap();
    let server = server(&folder).await.unwrap();
    let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
    add_chunk(&world);
    let place = PLACE.to_centered_f64();
    let make = |kind, x| from_type(kind, place.add_raw(x, 0.0, 0.0), &world, Uuid::new_v4());
    let pushed = |kind| pushable_by(-1, None, make(kind, 0.0).as_ref());
    assert!(pushed(&EntityType::COW) && !pushed(&EntityType::PANDA));

    let moves_cart = |kind| {
        let cart = make(&EntityType::MINECART, 0.0);
        cart.push(make(kind, 0.5).as_ref());
        cart.get_entity().velocity.load() != Vector3::default()
    };
    assert!(moves_cart(&EntityType::COW) && !moves_cart(&EntityType::POLAR_BEAR));
    server.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn packs_choose_fluids_that_make_drowned() -> TestResult {
    let folder = tempfile::tempdir()?;
    let server = server(&folder).await?;
    let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
    add_chunk(&world);
    for y in 0..3 {
        let lava = Block::LAVA.default_state.id;
        world.set_block_state(&PLACE.add(0, y, 0), lava, BlockFlags::FORCE_STATE);
    }
    let place = PLACE.to_centered_f64();
    let zombie = from_type(&EntityType::ZOMBIE, place, &world, Uuid::new_v4());
    let turns = || {
        let entity = zombie.get_entity();
        entity.has_eyes_in_water_or("#pumpkin:converts_to_drowned")
    };
    assert!(!turns());
    let file = "pumpkin/tags/fluid/converts_to_drowned.json";
    load_pack(
        &server,
        &[(file, serde_json::json!({ "values": ["lava"] }))],
    )?;
    assert!(turns());
    // A reload without the list.
    load_pack(&server, &[])?;
    assert!(!turns());
    server.shutdown().await;
    Ok(())
}

/// `test:brine` wets, and `test:oil` does not.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_fluid_says_whether_it_wets() {
    add_test_blocks();
    let world = TestWorld::new();
    add_chunk(&world);
    let air = Block::AIR.default_state.id;
    for (name, wets) in [("test:brine", true), ("test:oil", false), ("water", true)] {
        let fluid = Block::from_name(name).unwrap().default_state.id;
        world.set_block_state(&PLACE.east(), fluid, BlockFlags::FORCE_STATE);
        assert_eq!(farmland::is_water_nearby(&world, &PLACE), wets, "{name}");
        assert_eq!(coral::scan_for_water(&world, &PLACE), wets, "{name}");
        assert_eq!(
            FallingBlock::should_solidify(&**world, &PLACE),
            wets,
            "{name}"
        );
        let sponge = Block::SPONGE.default_state.id;
        world.set_block_state(&PLACE, sponge, BlockFlags::FORCE_STATE);
        // It soaks up what is next to it, if that did not happen already.
        sponge::SpongeBlock::absorb_water(&world, &PLACE);
        assert_eq!(
            world.get_block_state_id(&PLACE.east()) == air,
            wets,
            "{name}"
        );
        world.set_block_state(&PLACE, air, BlockFlags::FORCE_STATE);
    }
}

#[test]
fn a_fluid_says_whether_it_turns_to_steam() {
    add_test_blocks();
    let nether = TestWorld::in_dimension(Dimension::THE_NETHER);
    add_chunk(&nether);
    let steams = |item| bucket_evaporates(item, &nether, &PLACE);
    let oil = Item::from_registry_key("test:oil_bucket").unwrap();
    assert!(steams(&Item::WATER_BUCKET) && !steams(oil) && !steams(&Item::LAVA_BUCKET));
}

#[test]
fn a_block_can_be_like_air() {
    add_test_blocks();
    let mist = Block::from_name("test:mist").unwrap();
    assert!(is_air(mist.default_state.id) && mist.default_state.is_air());
    let lamp = Block::from_name("test:lamp").unwrap();
    assert!(!is_air(lamp.default_state.id));
    let world = TestWorld::new();
    add_chunk(&world);
    for (block, height) in [(mist, None), (lamp, Some(PLACE.0.y))] {
        world.set_block_state(&PLACE, block.default_state.id, BlockFlags::FORCE_STATE);
        assert_eq!(world.get_block(&PLACE), block);
        let chunk = world.level.loaded_chunks.get(&PLACE.chunk_position());
        let section = chunk.unwrap().section.block_sections.read().unwrap()[9].clone();
        assert_eq!(section.non_air_block_count() > 0, height.is_some());
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_item_can_not_be_thrown_away() -> TestResult {
    crate::stores::moves::tests::add_test_items();
    let folder = tempfile::tempdir()?;
    let server = server(&folder).await?;
    let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
    let (player, _peer) = java_sound_recipient(&server, &world, "Thrower")?;
    let bound = Item::from_registry_key("test:bound").ok_or("no item")?;
    for (item, stays) in [(bound, true), (&Item::STICK, false)] {
        let stack = ItemStack::new(1, item);
        player.inventory().set_held_item(stack);
        player.drop_held_item(true);
        assert_eq!(player.inventory().held_item().is_empty(), !stays);
    }
    server.shutdown().await;
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn packs_choose_what_floats_on_the_ground() -> TestResult {
    let folder = tempfile::tempdir()?;
    let server = server(&folder).await?;
    let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
    let file = "pumpkin/tags/item/floats_when_dropped.json";
    let floats = |item| {
        let entity = Entity::new(world.clone(), Vector3::default(), &EntityType::ITEM);
        let item = ItemEntity::new(entity, ItemStack::new(1, item));
        item.get_entity().has_no_gravity()
    };
    load_pack(
        &server,
        &[(file, serde_json::json!({ "values": ["feather"] }))],
    )?;
    assert!(floats(&Item::FEATHER) && !floats(&Item::STICK));
    load_pack(&server, &[])?;
    assert!(!floats(&Item::FEATHER));
    server.shutdown().await;
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_mod_keeps_one_mob() -> TestResult {
    use std::sync::atomic::Ordering::Relaxed;
    let folder = tempfile::tempdir()?;
    let server = server(&folder).await?;
    let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
    let mobs = [(); 2].map(|()| {
        let place = PLACE.to_centered_f64();
        let mob = from_type(&EntityType::ZOMBIE, place, &world, Uuid::new_v4());
        assert!(world.add_entity_silent(mob.clone()));
        mob
    });
    let kept = || {
        mobs.each_ref().map(|mob| {
            let mob = mob.get_mob().unwrap().get_mob_entity();
            mob.persistence_required.load(Relaxed)
        })
    };
    assert_eq!(kept(), [false, false]);
    for stays in [true, false] {
        let target = mobs[0].get_entity().entity_uuid;
        let request = ModRequest::KeepMob { target, stays };
        world.queue_mod_requests("kit".to_owned(), vec![request], |answer| {
            assert_eq!(answer, Ok(()));
        });
        world.run_mod_requests();
        assert_eq!(kept(), [stays, false]);
    }
    server.shutdown().await;
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_block_notices_the_signal_of_a_comparator() -> TestResult {
    add_test_tags();
    let folder = tempfile::tempdir()?;
    let (told, heard) = std::sync::mpsc::channel();
    let mods = HookMods(Box::new(move |name, _| {
        let _ = told.send(name.to_owned());
        Vec::new()
    }));
    let server = server_with_mods(&folder, Arc::new(mods)).await?;
    let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
    add_chunk(&world);
    // Both have code for changes of their neighbors.
    for (place, name) in [(PLACE.east(), "test:alarm"), (PLACE.west(), "test:deaf")] {
        let state = Block::from_name(name).ok_or("no block")?.default_state.id;
        world.set_block_state(&place, state, BlockFlags::FORCE_STATE);
    }
    let _ = heard.try_iter().count();
    world.update_neighbour_for_output_signal(&PLACE, &Block::CHEST);
    let heard: Vec<_> = heard.try_iter().collect();
    assert_eq!(heard, ["test:alarm"]);
    assert_ne!(BlockHook::Neighbor.bit(), 0);
    server.shutdown().await;
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn only_operators_use_selectors() -> TestResult {
    let folder = tempfile::tempdir()?;
    let server = server(&folder).await?;
    let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
    let (player, _peer) = java_sound_recipient(&server, &world, "Chatty")?;
    let run = |command: &str| {
        let output = CapturedOutput::new(CommandSender::Player(player.clone()), true);
        let source = CommandSender::Captured(output).into_source(&server);
        let dispatcher = server.command_dispatcher.load();
        dispatcher.run_command(&source, command).is_some()
    };
    player.permission_lvl.store(PermissionLvl::Zero);
    assert!(run("msg Chatty hello") && !run("msg @a hello"));
    player.permission_lvl.store(PermissionLvl::Two);
    assert!(run("msg @a hello"));
    server.shutdown().await;
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_command_shows_the_time_of_each_world() -> TestResult {
    let folder = tempfile::tempdir()?;
    let server = server(&folder).await?;
    let output = CapturedOutput::new(CommandSender::Console, true);
    let source = CommandSender::Captured(output.clone()).into_source(&server);
    let dispatcher = server.command_dispatcher.load();
    assert!(dispatcher.run_command(&source, "tps").is_some());
    let shown = format!("{:?}", output.take_messages());
    for world in server.worlds.load().iter() {
        assert!(shown.contains(world.get_world_name()), "{shown}");
    }
    assert!(dispatcher.run_command(&source, "tps nowhere").is_none());
    assert!(!output.take_messages().is_empty());
    server.shutdown().await;
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_potion_of_a_mod_works_in_every_way() -> TestResult {
    add_test_potion();
    let folder = tempfile::tempdir()?;
    let server = server(&folder).await?;
    let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
    add_chunk(&world);
    let (player, _peer) = java_sound_recipient(&server, &world, "Drinker")?;
    let place = PLACE.to_f64().add_raw(0.5, 0.0, 0.5);
    player.get_entity().set_pos(place);
    let potion = |item, id| {
        let mut stack = ItemStack::new(1, item);
        stack.set_data_component(PotionContentsImpl {
            potion_id: Some(id),
            custom_color: None,
            custom_effects: Vec::new(),
            custom_name: None,
        });
        stack
    };
    let hit = || ProjectileHit::Block {
        pos: PLACE.down(),
        face: BlockDirection::Up,
        hit_pos: place,
        normal: Vector3::new(0.0, 1.0, 0.0),
        world_border: false,
    };
    let clouds = || {
        let entities = world.entities.load();
        let clouds = entities.iter().filter(|entity| {
            entity.get_entity().entity_type == &EntityType::AREA_EFFECT_CLOUD
                && !entity.get_entity().is_removed()
        });
        clouds.cloned().collect::<Vec<_>>()
    };
    let living = &player.living_entity;
    let speed = &StatusEffect::SPEED;
    for (id, effect) in [
        (FIRST_ID, speed),
        (i32::from(Potion::STRENGTH.id), &StatusEffect::STRENGTH),
    ] {
        let took = || {
            let took = living.has_effect(effect);
            living.remove_effect(effect);
            took
        };
        assert!(!took());
        living.finish_using(player.as_ref(), &potion(&Item::POTION, id));
        assert!(took(), "drunk {id}");

        let splash = Entity::new(world.clone(), place, &EntityType::SPLASH_POTION);
        let splash = SplashPotionEntity::new(splash);
        *splash.item_stack.write().map_err(|_| "lock")? = potion(&Item::SPLASH_POTION, id);
        splash.on_hit(hit());
        assert!(took(), "splashed {id}");

        let lingering = Entity::new(world.clone(), place, &EntityType::LINGERING_POTION);
        let lingering = LingeringPotionEntity::new(lingering);
        lingering.set_item_stack(potion(&Item::LINGERING_POTION, id));
        lingering.on_hit(hit());
        let clouds = clouds();
        assert_eq!(clouds.len(), 1);
        let cloud = &clouds[0];
        // It waits for a second.
        for _ in 0..19 {
            cloud.tick(cloud.as_ref(), &server);
        }
        assert!(!took());
        for _ in 0..10 {
            cloud.tick(cloud.as_ref(), &server);
        }
        assert!(took(), "left behind {id}");
        cloud.get_entity().remove();
    }
    let breath = Entity::new(world.clone(), place, &EntityType::AREA_EFFECT_CLOUD);
    let breath = AreaEffectCloudEntity::create_dragon_breath(breath, None);
    let cow = from_type(&EntityType::COW, place, &world, Uuid::new_v4());
    assert!(world.add_entity_silent(cow.clone()));
    let living = cow.get_living_entity().ok_or("a living cow")?;
    let before = living.health.load();
    for _ in 0..30 {
        breath.tick(breath.as_ref(), &server);
    }
    assert!(living.health.load() < before, "the breath of a dragon");
    server.shutdown().await;
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_sword_sweeps_only_when_one_stands() -> TestResult {
    add_test_tags();
    let folder = tempfile::tempdir()?;
    let server = server(&folder).await?;
    let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
    let (player, _peer) = java_sound_recipient(&server, &world, "Fighter")?;
    let entity = player.get_entity();
    let attack = |item, sprints, stands: bool| {
        player.inventory().set_held_item(ItemStack::new(1, item));
        entity.set_sprinting(sprints);
        entity
            .on_ground
            .store(stands, std::sync::atomic::Ordering::Relaxed);
        entity.fall_distance.store(if stands { 0.0 } else { 1.0 });
        AttackType::new(&player, 1.0)
    };
    // The echo shard is a sword for a pack.
    for sword in [&Item::IRON_SWORD, &Item::ECHO_SHARD] {
        assert_eq!(attack(sword, false, true), AttackType::Sweeping);
        assert_eq!(attack(sword, true, true), AttackType::Knockback);
        assert_eq!(attack(sword, false, false), AttackType::Critical);
    }
    assert_eq!(attack(&Item::STICK, false, true), AttackType::Strong);
    server.shutdown().await;
    Ok(())
}

#[test]
fn doors_of_mods_are_doors_for_mobs() {
    add_test_tags();
    let world = TestWorld::new();
    add_chunk(&world);
    let own = Block::from_name("test:door").unwrap();
    for door in [&Block::OAK_DOOR, own] {
        for (open, expected) in [
            (true, PathType::DoorOpen),
            (false, PathType::DoorWoodClosed),
        ] {
            let is =
                |state: &&BlockState| OakDoorLikeProperties::from_state_id(state.id).open == open;
            let state = door.states.iter().find(is).unwrap();
            world.set_block_state(&PLACE, state.id, BlockFlags::FORCE_STATE);
            let mut context = PathfindingContext::new(PLACE.0, world.clone());
            assert_eq!(
                context.get_land_node_type(PLACE.0),
                expected,
                "{}",
                door.name
            );
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_tool_of_a_mod_shears_a_sheep() -> TestResult {
    crate::stores::moves::tests::add_test_items();
    let folder = tempfile::tempdir()?;
    let server = server(&folder).await?;
    let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
    add_chunk(&world);
    let (player, _peer) = java_sound_recipient(&server, &world, "Shearer")?;
    let clipper = Item::from_registry_key("test:clipper").ok_or("no item")?;
    for (item, shears) in [
        (clipper, true),
        (&Item::SHEARS, true),
        (&Item::STICK, false),
    ] {
        let place = PLACE.to_centered_f64();
        let sheep = SheepEntity::new(Entity::new(world.clone(), place, &EntityType::SHEEP));
        sheep.mob_interact(&player, &mut ItemStack::new(1, item));
        assert_eq!(sheep.is_sheared(), shears, "{}", item.registry_key);
    }
    server.shutdown().await;
    Ok(())
}
