//! What a mod adds stays in the world after a restart, also while the mod is away.
//!
//! A program can only add mobs and biome features once, so every start of the server is a new run
//! of this test program.
use std::path::{Path, PathBuf};
use std::sync::{Arc, Weak};

use pumpkin_data::biome::Biome;
use pumpkin_data::dimension::Dimension;
use pumpkin_data::entity::EntityType;
use pumpkin_data::item::Item;
use pumpkin_data::item_stack::ItemStack;
use pumpkin_data::mod_entities::{self, Code, Declaration, Goal, GoalKind};
use pumpkin_data::mod_stores::{Access, Holds, POWER, Store, Stores};
use pumpkin_data::{Block, mod_attributes, mod_effects, mod_sounds};
use pumpkin_nbt::compound::NbtCompound;
use pumpkin_util::math::{position::BlockPos, vector2::Vector2, vector3::Vector3};
use serde_json::json;
use uuid::Uuid;

use super::clients::ClientNeeds;
use super::commands::ModCommand;
use super::{Answer, ModPack, Mods};
use crate::block::entities::brewing_stand::tests::add_test_potion;
use crate::block::mod_block::tests::add_test_blocks;
use crate::command::{CommandSender, node::dispatcher::CommandDispatcher};
use crate::entity::EntityBase;
use crate::entity::ai::goal::{
    active_target::ActiveTargetGoal, wander_around::WanderAroundGoal,
    zombie_attack::ZombieAttackGoal,
};
use crate::entity::ai::test_support::{java_sound_recipient, keep_chunk, load_pack, server_in};
use crate::entity::r#type::from_type;
use crate::server::Server;
use crate::stores::moves::tests::add_test_items;
use crate::stores::moves::{Found, Goods, Holders, Spot, Step};
use crate::world::World;

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

const PHASE: &str = "PUMPKIN_TEST_PHASE";
const FOLDER: &str = "PUMPKIN_TEST_FOLDER";
const MOB: Uuid = Uuid::from_u128(0xCA7);

/// A mod that is only its data pack.
struct Kit(PathBuf);

impl Mods for Kit {
    fn data_packs(&self) -> Vec<ModPack> {
        vec![ModPack {
            id: "kit".to_owned(),
            root: self.0.clone(),
        }]
    }
    fn client_needs(&self) -> &ClientNeeds {
        &super::tests::NO_NEEDS
    }
    fn connect(&self, _server: Weak<Server>) {}
    fn tick(&self, _time: i64) {}
    fn commands(&self) -> Vec<ModCommand> {
        Vec::new()
    }
    fn run_command(&self, _name: &str, _data: &[u8]) -> Option<Vec<u8>> {
        None
    }
    fn run_hook(&self, _name: &str, _data: &[u8]) -> Option<Vec<u8>> {
        None
    }
    fn listens(&self, _event: &str) -> bool {
        false
    }
    fn notify(&self, _event: &str, _data: &[u8]) {}
    fn ask(&self, _: &str, data: Vec<u8>, _: &dyn Fn(&[u8]) -> bool) -> (Answer, Vec<u8>) {
        (Answer::Usual, data)
    }
}

/// Whether this program only runs one start of a server, so that nothing else sees what it adds.
#[must_use]
pub fn is_one_start() -> bool {
    std::env::var_os(PHASE).is_some()
}

/// Runs the test `name` of this file again, as its own program.
fn run_again(name: &str, phase: &str, folder: &Path) -> TestResult {
    let (_, module) = module_path!().split_once("::").ok_or("no module")?;
    let output = std::process::Command::new(std::env::current_exe()?)
        .args([&format!("{module}::{name}"), "--exact", "--nocapture"])
        .env(PHASE, phase)
        .env(FOLDER, folder)
        .output()?;
    let text = String::from_utf8_lossy(&output.stdout);
    let errors = String::from_utf8_lossy(&output.stderr);
    // A name that fits no test would also end well.
    assert!(
        output.status.success() && text.contains("1 passed"),
        "{phase}:\n{text}\n{errors}"
    );
    Ok(())
}

fn mole(gone: bool) -> TestResult<Declaration> {
    let hunt = Goal {
        kind: GoalKind::Hunt,
        priority: 1,
        speed: 1.0,
        range: 8.0,
        target: Some("minecraft:cow".to_owned()),
    };
    let wander = Goal {
        kind: GoalKind::Wander,
        ..hunt.clone()
    };
    let store = |name: &str, holds| Store {
        name: name.to_owned(),
        holds,
        only: Vec::new(),
        sides: [Access::default(); 6],
        by_hand: false,
    };
    let power = Holds::Amount {
        unit: POWER.to_owned(),
        capacity: 9,
    };
    let stores = Stores::new(vec![store("sack", Holds::Items(1)), store("power", power)]);
    let stores = stores.ok_or("stores")?;
    let names = ["zombie_attack", "wander_around"];
    // Only its name is known when the mod is gone.
    Ok(Declaration {
        name: "kit:mole".to_owned(),
        like: &EntityType::ZOMBIE,
        group: None,
        size: None,
        attributes: Vec::new(),
        fire_immune: None,
        experience: None,
        hurt_sound: None,
        death_sound: None,
        ambient_sound: None,
        without: if gone {
            Vec::new()
        } else {
            names.map(str::to_owned).to_vec()
        },
        goals: if gone { Vec::new() } else { vec![wander, hunt] },
        spawns: Vec::new(),
        stores: if gone { Stores::default() } else { stores },
        code: Code::default(),
        parts: Vec::new(),
        retired: gone,
        flag: None,
    })
}

fn write_pack(root: &Path) -> TestResult {
    let rule = json!({"predicate_type": "minecraft:tag_match",
        "tag": "minecraft:stone_ore_replaceables"});
    let files = [
        (
            "worldgen/feature/ore.json",
            json!({"type": "minecraft:ore", "discard_chance_on_air_exposure": 0.0, "size": 9,
                "targets": [{"state": "minecraft:gold_block", "target": rule}]}),
        ),
        (
            "worldgen/placed_feature/ore.json",
            json!({"feature": "kit:ore", "placement": [
                {"type": "minecraft:count", "count": 40}, {"type": "minecraft:in_square"},
                {"type": "minecraft:height_range", "height": {"type": "minecraft:uniform",
                    "min_inclusive": {"absolute": 5}, "max_inclusive": {"absolute": 50}}},
                {"type": "minecraft:biome"}
            ]}),
        ),
        (
            "advancement/root.json",
            json!({"criteria": {"done": {"trigger": "minecraft:impossible"}}}),
        ),
        (
            "pumpkin/biome_features/ore.json",
            json!({"biomes": "#minecraft:is_overworld", "step": "underground_ores",
                "features": "kit:ore"}),
        ),
        (
            "worldgen/biome/glade.json",
            json!({"has_precipitation": false, "temperature": 0.5, "downfall": 0.1,
                "effects": {"water_color": "#3f76e4"}}),
        ),
    ];
    for (name, json) in files {
        let file = root.join("data/kit").join(name);
        std::fs::create_dir_all(file.parent().ok_or("no folder")?)?;
        std::fs::write(file, json.to_string())?;
    }
    Ok(())
}

async fn gold_in(world: &Arc<World>, chunk: Vector2<i32>) -> TestResult<usize> {
    keep_chunk(world, chunk).await.ok_or("no chunk")?;
    let places = (0..16).flat_map(|x| (0..16).flat_map(move |z| (-10..70).map(move |y| (x, y, z))));
    let places = places.map(|(x, y, z)| BlockPos::new(chunk.x * 16 + x, y, chunk.y * 16 + z));
    let gold = places.filter(|place| world.get_block(place) == &Block::GOLD_BLOCK);
    Ok(gold.count())
}

/// Fills the stores of the mob, or checks that all is still in them.
fn use_stores(world: &Arc<World>, mob: &Arc<dyn EntityBase>, fill: bool) -> TestResult {
    let mut holders = Holders::default();
    holders.add_entity(world, mob, None);
    if fill {
        let into = |goods, amount| Step {
            from: None,
            to: Some(Spot {
                holder: 0,
                store: None,
                slot: None,
            }),
            goods,
            amount,
            exact: false,
        };
        let power = Goods::Content {
            unit: POWER.to_owned(),
            content: POWER.to_owned(),
        };
        let stick = Goods::Item(ItemStack::new(1, &Item::STICK));
        let moved = holders.run(&[into(stick, 3), into(power, 20)], true);
        assert_eq!(moved, Some(vec![3, 9]));
    }
    let mut holders = Holders::default();
    holders.add_entity(world, mob, None);
    let found = holders.read(0);
    assert!(matches!(&found[0].1, Found::Items(items) if items[0].item_count == 3));
    assert_eq!(found[1].1.amount().ok_or("no power")?.amount, 9);
    Ok(())
}

fn check_goals(mob: &Arc<dyn EntityBase>) -> TestResult {
    let mob = mob.get_mob().ok_or("not a mob")?.get_mob_entity();
    assert!(mob.goals_selector.has::<WanderAroundGoal>());
    assert!(!mob.goals_selector.has::<ZombieAttackGoal>());
    assert!(mob.target_selector.has::<ActiveTargetGoal>());
    Ok(())
}

async fn one_start(phase: &str, folder: &Path) -> TestResult {
    let (first, gone) = (phase == "new", phase == "gone");
    mod_entities::publish(vec![mole(gone)?]).map_err(|_| "the mob was refused")?;
    if first {
        add_content()?;
    }
    let mods = (!gone).then(|| Arc::new(Kit(folder.join("kit"))) as Arc<dyn Mods>);
    let server = server_in(&folder.join("world"), mods).await?;
    let world = server.get_world_from_dimension(&Dimension::OVERWORLD);

    let features = Biome::from_id(Biome::PLAINS.id)
        .ok_or("no plains")?
        .features;
    let has_ore = features
        .concat()
        .iter()
        .any(|feature| feature.to_name() == "kit:ore");
    assert_eq!(has_ore, !gone);
    let home = Vector2::new(0, 0);
    // The old chunk keeps its ore, and a new one only gets some from the mod.
    assert!(gold_in(&world, home).await? > 0, "{phase}");
    let fresh = Vector2::new(if gone { 7 } else { -7 }, 0);
    assert_eq!(gold_in(&world, fresh).await? > 0, !gone, "{phase}");

    let chunk = world.level.load_entity_chunk(home).await;
    world.activate_entity_chunk(&chunk.ok_or("no entities")?);
    if first {
        let kind = EntityType::from_name("kit:mole").ok_or("no mole")?;
        let place = Vector3::new(8.5, 200.0, 8.5);
        assert!(world.spawn_entity(from_type(kind, place, &world, MOB)));
    }
    let mob = {
        let entities = world.entities.load();
        let mut entities = entities.iter();
        entities
            .find(|entity| entity.get_entity().entity_uuid == MOB)
            .cloned()
    };
    let mob = mob.ok_or("the mob is gone")?;
    if gone {
        assert!(mob.get_mob().is_none(), "it is only kept");
        let mut saved = NbtCompound::new();
        mob.write_nbt(&mut saved);
        assert_eq!(saved.get_string("id"), Some("kit:mole"));
    } else {
        check_goals(&mob)?;
        use_stores(&world, &mob, first)?;
    }
    if first {
        names_of_mods_are_completed(&server, &world)?;
    }
    drop(mob);
    server.shutdown().await;
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_mob_with_goals_and_stores_and_a_biome_feature_survive_restarts() -> TestResult {
    let name = "a_mob_with_goals_and_stores_and_a_biome_feature_survive_restarts";
    if let (Ok(phase), Some(folder)) = (std::env::var(PHASE), std::env::var_os(FOLDER)) {
        return one_start(&phase, Path::new(&folder)).await;
    }
    let folder = tempfile::tempdir()?;
    write_pack(&folder.path().join("kit"))?;
    for phase in ["new", "again", "gone", "back"] {
        run_again(name, phase, folder.path())?;
    }
    Ok(())
}

/// One thing of every kind that only a whole program can add.
fn add_content() -> TestResult {
    add_test_blocks();
    add_test_items();
    add_test_potion();
    mod_sounds::publish([("kit:horn".to_owned(), None)].into());
    let effect = mod_effects::Declaration {
        name: "kit:luck".to_owned(),
        category: pumpkin_data::effect::MobEffectCategory::Neutral,
        color: 1,
        modifiers: Vec::new(),
        sound: None,
        rules: mod_effects::Rules::default(),
    };
    mod_effects::publish(vec![effect]).map_err(|_| "the effect was refused")?;
    let attribute = mod_attributes::Declaration {
        name: "kit:magic".to_owned(),
        default_value: 1.0,
        min_value: 0.0,
        max_value: 9.0,
        client_syncable: true,
    };
    mod_attributes::publish(vec![attribute]).map_err(|_| "the attribute was refused")?;
    Ok(())
}

fn names_of_mods_are_completed(server: &Arc<Server>, world: &Arc<World>) -> TestResult {
    let table = json!({"pools": [{"rolls": 1, "entries": [
        {"type": "minecraft:item", "name": "test:bag"}]}]});
    let slow = json!({
        "description": "Slow", "supported_items": "#minecraft:swords", "weight": 1,
        "max_level": 2, "anvil_cost": 1, "slots": ["mainhand"],
        "min_cost": {"base": 1, "per_level_above_first": 1},
        "max_cost": {"base": 9, "per_level_above_first": 1}
    });
    load_pack(
        server,
        &[
            ("kit/loot_table/gift.json", table),
            ("kit/enchantment/slow.json", slow),
            (
                "kit/damage_type/zap.json",
                json!({"message_id": "zap", "exhaustion": 0.1, "scaling": "never"}),
            ),
            (
                "kit/item_modifier/more.json",
                json!({"function": "minecraft:set_count", "count": 2}),
            ),
            (
                "kit/recipe/lamp.json",
                json!({"type": "minecraft:crafting_shapeless", "ingredients": ["minecraft:stick"],
                    "result": {"id": "test:lamp"}}),
            ),
        ],
    )?;
    let source = CommandSender::Console.into_source(server);
    let dispatcher: Arc<CommandDispatcher> = server.command_dispatcher.load_full();
    let mut missing = Vec::new();
    for (input, name) in [
        ("give @a ", "test:bag"),
        ("clear @a ", "test:bag"),
        ("item replace entity @a weapon with ", "test:bag"),
        ("item replace block 0 0 0 container.0 with ", "test:bag"),
        ("item modify entity @a weapon ", "kit:more"),
        ("setblock 0 0 0 ", "test:lamp"),
        ("fill 0 0 0 1 1 1 ", "test:lamp"),
        ("fill 0 0 0 1 1 1 stone replace ", "test:lamp"),
        ("clone 0 0 0 1 1 1 5 5 5 filtered ", "test:lamp"),
        ("execute if block 0 0 0 ", "test:lamp"),
        ("execute unless block 0 0 0 ", "test:lamp"),
        ("execute if biome 0 0 0 ", "kit:glade"),
        ("execute if entity @e[type=", "kit:mole"),
        ("execute if entity @e[type=!", "kit:mole"),
        ("kill @e[type=kit", "kit:mole"),
        ("summon ", "kit:mole"),
        ("effect give @a ", "kit:luck"),
        ("effect clear @a ", "kit:luck"),
        ("attribute @s ", "kit:magic"),
        ("enchant @a ", "kit:slow"),
        ("damage @s 1 ", "kit:zap"),
        ("playsound ", "kit:horn"),
        ("stopsound @a * ", "kit:horn"),
        ("stopsound @a music ", "kit:horn"),
        ("loot give @a loot ", "kit:gift"),
        ("loot give @a kill @e[type=", "kit:mole"),
        ("loot give @a mine 0 0 0 ", "test:bag"),
        ("loot give @a fish kit:gift 0 0 0 ", "test:bag"),
        ("recipe give @a ", "kit:lamp"),
        ("recipe take @a ", "kit:lamp"),
        ("advancement grant @a only ", "kit:root"),
        ("place feature ", "kit:ore"),
        ("locate biome ", "kit:glade"),
        ("fillbiome 0 0 0 1 1 1 ", "kit:glade"),
        ("fillbiome 0 0 0 1 1 1 plains replace ", "kit:glade"),
        ("scoreboard objectives add x ", "minecraft.mined:test.lamp"),
        ("scoreboard objectives add x ", "minecraft.used:test.bag"),
        ("scoreboard objectives add x ", "minecraft.killed:kit.mole"),
    ] {
        let found = dispatcher.suggest(input, &source);
        if !found.iter().any(|found| found.suggestion == name) {
            missing.push(input);
        }
    }
    assert!(missing.is_empty(), "{missing:#?}");
    for name in ["mined:test.lamp", "used:test.bag", "killed:kit.mole"] {
        let objective = name.replace(':', ".");
        let command = format!("scoreboard objectives add {objective} minecraft.{name}");
        assert!(
            dispatcher.run_command(&source, &command).is_some(),
            "{name}"
        );
    }

    let (player, _peer) = java_sound_recipient(server, world, "Chatty")?;
    for (level, offered) in [
        (pumpkin_util::PermissionLvl::Zero, false),
        (pumpkin_util::PermissionLvl::Two, true),
    ] {
        player.permission_lvl.store(level);
        let source = CommandSender::Player(player.clone()).into_source(server);
        let found = dispatcher.suggest("msg ", &source);
        assert!(found.iter().any(|found| found.suggestion == "Chatty"));
        assert_eq!(found.iter().any(|found| found.suggestion == "@a"), offered);
    }
    Ok(())
}
