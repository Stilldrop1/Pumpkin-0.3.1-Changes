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
