//! One case for each loot function that sets item data.
use super::*;
use crate::data::datapack::loot_table_loader::parse_loot_table;
use pumpkin_data::data_component::DataComponent;
use serde_json::{Value, json};

type TestResult = Result<(), Box<dyn std::error::Error>>;

fn one(
    item: &str,
    function: &Value,
    params: &LootContextParameters<'_>,
) -> Result<ItemStack, Box<dyn std::error::Error>> {
    let table = json!({"pools": [{"rolls": 1, "entries": [
        {"type": "minecraft:item", "name": format!("minecraft:{item}"), "modifier": function}
    ]}]});
    let table = parse_loot_table(&table.to_string()).ok_or("the table can't be read")?;
    let mut stacks = generate_dynamic_loot_with_context(&table, 1, params);
    assert_eq!(stacks.len(), 1, "{function}");
    Ok(stacks.remove(0))
}

fn component(stack: &ItemStack, name: &str) -> Option<Value> {
    components::get_nbt(stack, DataComponent::try_from_name(name)?)
        .map(|tag| pumpkin_protocol::ser::nbt_tag_to_json(&tag))
}

#[test]
// The list of cases is long; splitting it would hide what is covered.
#[allow(clippy::too_many_lines)]
fn functions_set_the_data_they_name() -> TestResult {
    // function, start item, result item, component, its value
    let cases = [
        (
            json!({"type": "set_item", "item": "minecraft:dirt"}),
            "stone",
            "dirt",
            "lore",
            json!([]),
        ),
        (
            json!({"type": "set_components", "components": {"minecraft:max_stack_size": 7}}),
            "stone",
            "stone",
            "max_stack_size",
            json!(7),
        ),
        (
            json!({"type": "set_components", "components": {"!minecraft:lore": {}}}),
            "stone",
            "stone",
            "lore",
            Value::Null,
        ),
        (
            json!({"type": "set_custom_data", "tag": {"a": {"b": 1}}}),
            "stone",
            "stone",
            "custom_data",
            json!({"a": {"b": 1}}),
        ),
        (
            json!([{"type": "set_custom_data", "tag": "{a:{b:1},c:2}"}, {"type": "set_custom_data", "tag": {"a": {"d": 3}, "c": 4}}]),
            "stone",
            "stone",
            "custom_data",
            json!({"a": {"b": 1, "d": 3}, "c": 4}),
        ),
        (
            json!([{"type": "set_lore", "lore": ["a", "c"], "mode": "replace_all"}, {"type": "set_lore", "lore": ["b"], "mode": "insert", "offset": 1}]),
            "stone",
            "stone",
            "lore",
            json!(["a", "b", "c"]),
        ),
        (
            json!([{"type": "set_lore", "lore": ["a", "b", "c"], "mode": "append"}, {"type": "set_lore", "lore": ["x"], "mode": "replace_section", "offset": 1, "size": 2}]),
            "stone",
            "stone",
            "lore",
            json!(["a", "x"]),
        ),
        (
            json!({"type": "set_loot_table", "loot_table_id": "minecraft:chests/simple_dungeon", "seed": 7}),
            "chest",
            "chest",
            "container_loot",
            json!({"loot_table": "minecraft:chests/simple_dungeon", "seed": 7}),
        ),
        (
            json!({"type": "set_banner_pattern", "append": false, "patterns": [{"pattern": "minecraft:cross", "color": "red"}]}),
            "white_banner",
            "white_banner",
            "banner_patterns",
            json!([{"pattern": "minecraft:cross", "color": "red"}]),
        ),
        (
            json!({"type": "set_fireworks", "flight_duration": 2, "explosions": {"mode": "append", "values": [{"shape": "star", "colors": [255]}]}}),
            "firework_rocket",
            "firework_rocket",
            "fireworks",
            json!({"flight_duration": 2, "explosions": [{"shape": "star", "colors": [255], "fade_colors": [], "has_trail": 0, "has_twinkle": 0}]}),
        ),
        (
            json!({"type": "set_firework_explosion", "shape": "burst", "colors": [1, 2], "trail": true}),
            "firework_star",
            "firework_star",
            "firework_explosion",
            json!({"shape": "burst", "colors": [1, 2], "fade_colors": [], "has_trail": 1, "has_twinkle": 0}),
        ),
        (
            json!([{"type": "set_book_cover", "title": "T", "author": "A", "generation": 1}, {"type": "set_written_book_pages", "mode": "append", "pages": ["one"]}]),
            "written_book",
            "written_book",
            "written_book_content",
            json!({"title": {"raw": {"text": "T"}}, "author": "A", "generation": 1, "pages": [{"raw": {"text": "one"}}], "resolved": 0}),
        ),
        (
            json!({"type": "set_writable_book_pages", "mode": "append", "pages": ["one", "two"]}),
            "writable_book",
            "writable_book",
            "writable_book_content",
            json!({"pages": [{"raw": {"text": "one"}}, {"raw": {"text": "two"}}]}),
        ),
        (
            json!({"type": "toggle_tooltips", "toggles": {"minecraft:enchantments": false}}),
            "stone",
            "stone",
            "tooltip_display",
            json!({"hidden_components": ["minecraft:enchantments"]}),
        ),
    ];
    let context = LootContextParameters::default();
    for (function, start, item, name, expected) in cases {
        let stack = one(start, &function, &context)?;
        assert_eq!(stack.item.registry_key, item, "{function}");
        let found = component(&stack, name).unwrap_or_default();
        assert_eq!(found, expected, "{function}");
    }
    Ok(())
}

#[tokio::test]
async fn names_and_heads_are_copied_from_the_context() -> TestResult {
    let server = crate::test_support::TestServer::new();
    let world = server.get_world_from_dimension(&pumpkin_data::dimension::Dimension::OVERWORLD);
    let (player, _peer) =
        crate::entity::ai::test_support::java_sound_recipient(&server, &world, "Miner")?;
    let mob = crate::entity::r#type::from_type(
        &pumpkin_data::entity::EntityType::COW,
        pumpkin_util::math::vector3::Vector3::default(),
        &world,
        uuid::Uuid::new_v4(),
    );
    mob.get_entity()
        .set_custom_name(pumpkin_util::text::TextComponent::text("Bessie"));
    let params = LootContextParameters {
        this_entity: Some(mob.as_ref()),
        killer_entity: Some(player.as_ref()),
        killed_by_player: Some(true),
        ..Default::default()
    };
    let name = one(
        "stone",
        &json!({"type": "copy_name", "source": "this"}),
        &params,
    )?;
    assert_eq!(component(&name, "custom_name"), Some(json!("Bessie")));

    let fill = json!({"type": "fill_player_head", "entity": "attacking_player"});
    let head = one("player_head", &fill, &params)?;
    let profile = component(&head, "profile").ok_or("no profile")?;
    assert_eq!(profile["name"], "Miner");
    assert_eq!(component(&one("stone", &fill, &params)?, "profile"), None);
    Ok(())
}

#[test]
fn trial_chamber_armor_has_its_trim() -> TestResult {
    let table = get_loot_table("minecraft:equipment/trial_chamber").ok_or("no table")?;
    let armor: Vec<_> = (0..50)
        .flat_map(|seed| generate_loot_from_handle(&table, seed, &LootContextParameters::default()))
        .collect();
    assert!(!armor.is_empty());
    for piece in armor {
        assert!(
            component(&piece, "trim").is_some(),
            "{}",
            piece.item.registry_key
        );
    }
    Ok(())
}

fn roll(function: &Value, params: &LootContextParameters<'_>) -> Vec<(&'static str, u8)> {
    let table = json!({"pools": [{"rolls": 1, "entries": [
        {"type": "item", "name": "stone", "modifier": function}
    ]}]});
    parse_loot_table(&table.to_string())
        .map(|table| generate_dynamic_loot_with_context(&table, 1, params))
        .unwrap_or_default()
        .iter()
        .map(|stack| (stack.item.registry_key, stack.item_count))
        .collect()
}

#[test]
fn functions_run_or_replace_other_functions() {
    let count = |count: i32| json!({"type": "set_count", "count": count});
    let filtered = |item: &str| {
        json!({"type": "filtered", "item_filter": {"items": item},
            "on_pass": count(2), "on_fail": [{"type": "discard"}, count(9)]})
    };
    let params = LootContextParameters::default();
    let sequence = json!({"type": "sequence", "functions": [
        count(3), {"type": "set_item", "item": "dirt"}
    ]});
    assert_eq!(roll(&sequence, &params), [("dirt", 3)]);
    assert_eq!(roll(&filtered("minecraft:stone"), &params), [("stone", 2)]);
    assert_eq!(roll(&filtered("minecraft:dirt"), &params), []);
    let kept = json!({"type": "discard", "condition": {"type": "killed_by_player"}});
    assert_eq!(roll(&kept, &params), [("stone", 1)]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn named_item_modifiers_run_and_loops_stop() -> TestResult {
    let folder = tempfile::tempdir()?;
    let server = crate::entity::ai::test_support::server(&folder).await?;
    let packs = tempfile::tempdir()?;
    let pack = packs.path().join("datapacks/loot");
    let modifiers = pack.join("data/test/item_modifier");
    std::fs::create_dir_all(&modifiers)?;
    let meta = json!({"pack": {"description": "", "pack_format": 100}});
    std::fs::write(pack.join("pack.mcmeta"), meta.to_string())?;
    let two = json!([{"type": "set_count", "count": 2}, "test:loop"]);
    std::fs::write(modifiers.join("two.json"), two.to_string())?;
    let endless = json!({"type": "reference", "name": "test:loop"});
    std::fs::write(modifiers.join("loop.json"), endless.to_string())?;
    server.datapack_manager.load_all(
        packs.path(),
        &["file/loot".to_owned()],
        &server.recipe_manager,
    );
    let world = server.get_world_from_dimension(&pumpkin_data::dimension::Dimension::OVERWORLD);
    let params = LootContextParameters {
        world: Some(&world),
        ..Default::default()
    };
    let by_name = json!({"type": "reference", "name": "test:two"});
    assert_eq!(roll(&by_name, &params), [("stone", 2)]);
    assert_eq!(roll(&json!("test:two"), &params), [("stone", 2)]);
    server.shutdown().await;
    Ok(())
}

#[test]
fn contents_are_filled_and_changed() -> TestResult {
    let params = LootContextParameters::default();
    let fill = |component: &str| {
        json!({"type": "set_contents", "component": component, "entries": [
            {"type": "item", "name": "stone"},
            {"type": "item", "name": "dirt", "modifier": {"type": "set_count", "count": 65}}
        ]})
    };
    let held = |stack: &ItemStack, component: &str| -> Vec<(&str, u8)> {
        let items = components::contents(stack, component).unwrap_or_default();
        let items = items.iter();
        items
            .map(|item| (item.item.registry_key, item.item_count))
            .collect()
    };
    let chest = one("chest", &fill("minecraft:container"), &params)?;
    let expected = [("stone", 1), ("dirt", 64), ("dirt", 1)];
    assert_eq!(held(&chest, "container"), expected);

    let one_each = json!({"type": "set_contents", "component": "bundle_contents",
        "entries": [{"type": "item", "name": "stone"}]});
    let more = json!({"type": "modify_contents", "component": "bundle_contents",
        "modifier": {"type": "set_count", "count": 9}});
    let bundle = one("bundle", &json!([one_each, more]), &params)?;
    assert_eq!(held(&bundle, "bundle_contents"), [("stone", 9)]);

    let crossbow = one("crossbow", &fill("charged_projectiles"), &params)?;
    assert_eq!(held(&crossbow, "charged_projectiles"), expected);
    Ok(())
}

#[test]
fn functions_set_values_from_the_roll() -> TestResult {
    let context = LootContextParameters::default();
    let model = json!({"type": "set_custom_model_data",
        "floats": {"mode": "append", "values": [1.5]},
        "flags": {"mode": "append", "values": [true]},
        "strings": {"mode": "append", "values": ["s"]},
        "colors": {"mode": "append", "values": [3, [1, 0, 0]]}});
    let stack = one("stone", &model, &context)?;
    assert_eq!(
        component(&stack, "custom_model_data"),
        Some(json!({"floats": [1.5], "flags": [1], "strings": ["s"], "colors": [3, -65536]}))
    );
    let armor = json!({"type": "set_attributes", "modifiers": [{"id": "a:b", "slot": "head",
        "attribute": "minecraft:armor", "operation": "add_value", "amount": 2}]});
    assert_eq!(
        component(&one("stone", &armor, &context)?, "attribute_modifiers"),
        Some(
            json!([{"type": "minecraft:armor", "slot": "head", "id": "a:b", "amount": 2.0, "operation": "add_value"}])
        )
    );
    let potion = json!({"type": "set_random_potion", "options": ["minecraft:swiftness"]});
    assert_eq!(
        component(&one("potion", &potion, &context)?, "potion_contents"),
        Some(json!({"potion": pumpkin_data::potion::Potion::SWIFTNESS.id}))
    );
    Ok(())
}

#[test]
fn random_dyes_can_give_every_color() -> TestResult {
    let table = json!({"pools": [{"rolls": 1, "entries": [{"type": "minecraft:item",
        "name": "minecraft:leather_helmet",
        "modifier": {"type": "set_random_dyes", "number_of_dyes": 1}}]}]});
    let table = parse_loot_table(&table.to_string()).ok_or("the table can't be read")?;
    let colors: std::collections::HashSet<_> = (0..400)
        .flat_map(|seed| {
            generate_dynamic_loot_with_context(&table, seed, &LootContextParameters::default())
        })
        .filter_map(|stack| component(&stack, "dyed_color")?.as_i64())
        .collect();
    assert_eq!(colors.len(), 16);
    assert!(colors.contains(&0x00F9_FFFE), "white");
    Ok(())
}

#[test]
fn data_is_copied_from_the_tool_and_block_entity() -> TestResult {
    let mut tool = ItemStack::new(1, &Item::STONE);
    let mine = pumpkin_nbt::tag::NbtTag::String("Mine".into());
    components::set_nbt(&mut tool, DataComponent::CustomName, &mine);
    let barrel = crate::block::entities::barrel::BarrelBlockEntity::new(
        pumpkin_util::math::position::BlockPos::ZERO,
    );
    pumpkin_inventory::Inventory::set_stack(&barrel, 1, ItemStack::new(3, &Item::STONE));
    let context = LootContextParameters {
        tool: Some(tool),
        block_entity: Some(std::sync::Arc::new(barrel)),
        ..Default::default()
    };
    for (list, expected) in [("include", Some(json!("Mine"))), ("exclude", None)] {
        let copy =
            json!({"type": "copy_components", "source": "tool", list: ["minecraft:custom_name"]});
        assert_eq!(
            component(&one("dirt", &copy, &context)?, "custom_name"),
            expected
        );
    }
    let copy = json!({"type": "copy_custom_data", "source": "block_entity", "ops": [
        {"source": "Items[0].count", "target": "a.count", "op": "replace"},
        {"source": "Items[].id", "target": "ids", "op": "append"},
        {"source": "Items[0]", "target": "merged", "op": "merge"},
        {"source": "missing", "target": "missing", "op": "replace"},
    ]});
    let data = component(&one("dirt", &copy, &context)?, "custom_data").unwrap_or_default();
    assert_eq!(data["a"]["count"], json!(3), "{data}");
    assert_eq!(data["ids"], json!(["minecraft:stone"]));
    assert_eq!(data["merged"]["id"], json!("minecraft:stone"));
    assert_eq!(data.get("missing"), None);
    Ok(())
}

#[test]
fn names_keep_their_style_and_horns_take_a_list() -> TestResult {
    let context = LootContextParameters::default();
    let name = json!({"type": "set_name", "name": {"text": "A", "color": "red"}});
    let found = component(&one("stone", &name, &context)?, "custom_name").unwrap_or_default();
    assert_eq!(found["color"], json!("red"), "{found}");
    let horn = json!({"type": "set_instrument", "options": ["minecraft:ponder_goat_horn"]});
    assert_eq!(
        component(&one("goat_horn", &horn, &context)?, "instrument"),
        Some(json!("minecraft:ponder_goat_horn"))
    );
    Ok(())
}
