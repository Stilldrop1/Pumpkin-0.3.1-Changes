//! One case for each number provider.
use super::*;
use crate::data::datapack::loot_table_loader::parse_loot_table;
use serde_json::{Value, json};

type TestResult = Result<(), Box<dyn std::error::Error>>;

fn number(provider: &Value, float: bool, params: &LootContextParameters<'_>) -> f32 {
    let mut rng = Xoroshiro::from_seed(5);
    let mut roll = numbers::Roll::new(params, &mut rng);
    if float {
        roll.float(provider)
    } else {
        roll.int(provider) as f32
    }
}

#[test]
// The list of cases is long; splitting it would hide what is covered.
#[allow(clippy::too_many_lines)]
fn every_number_provider_gives_vanillas_value() {
    let context = LootContextParameters {
        enchantment_level: Some(3),
        killed_by_player: Some(true),
        ..Default::default()
    };
    let yes = json!({"type": "killed_by_player"});
    let no = json!({"type": "inverted", "term": {"type": "killed_by_player"}});
    // provider, int result, float result; None when the type isn't of that kind
    let cases = [
        (json!(4), Some(4.0), Some(4.0)),
        (
            json!({"type": "constant", "value": 4}),
            Some(4.0),
            Some(4.0),
        ),
        (
            json!({"type": "uniform", "min": 2, "max": 2}),
            Some(2.0),
            Some(2.0),
        ),
        (
            json!({"type": "binomial", "n": 3, "p": 1}),
            Some(3.0),
            Some(3.0),
        ),
        (json!({"type": "abs", "input": -3}), Some(3.0), Some(3.0)),
        (
            json!({"type": "negate", "input": 3}),
            Some(-3.0),
            Some(-3.0),
        ),
        (
            json!({"type": "from_float", "input": 2.75}),
            Some(2.0),
            None,
        ),
        (json!({"type": "from_int", "input": 2}), None, Some(2.0)),
        (
            json!({"type": "add", "inputs": [1, 2, 3]}),
            Some(6.0),
            Some(6.0),
        ),
        (
            json!({"type": "sum", "inputs": [1, 2, 3]}),
            Some(6.0),
            Some(6.0),
        ),
        (
            json!({"type": "sub", "left": 5, "right": 7}),
            Some(-2.0),
            Some(-2.0),
        ),
        (
            json!({"type": "mul", "inputs": [2, 3]}),
            Some(6.0),
            Some(6.0),
        ),
        (
            json!({"type": "div", "left": -7, "right": 2}),
            Some(-3.0),
            Some(-3.5),
        ),
        (
            json!({"type": "div", "left": 7, "right": 0}),
            Some(0.0),
            Some(0.0),
        ),
        (
            json!({"type": "mod", "left": -7, "right": 3}),
            Some(-1.0),
            Some(-1.0),
        ),
        (
            json!({"type": "floor_div", "left": -7, "right": 2}),
            Some(-4.0),
            None,
        ),
        (
            json!({"type": "floor_mod", "left": -7, "right": 3}),
            Some(2.0),
            None,
        ),
        (
            json!({"type": "pow", "base": 2, "exponent": 5}),
            Some(32.0),
            Some(32.0),
        ),
        (
            json!({"type": "min", "inputs": [4, 2]}),
            Some(2.0),
            Some(2.0),
        ),
        (
            json!({"type": "max", "inputs": [4, 2]}),
            Some(4.0),
            Some(4.0),
        ),
        (
            json!({"type": "avg", "inputs": [4, 3]}),
            Some(3.0),
            Some(3.5),
        ),
        (json!({"type": "length", "inputs": [3, 4]}), None, Some(5.0)),
        (json!({"type": "ceil", "input": 1.25}), None, Some(2.0)),
        (json!({"type": "floor", "input": -1.25}), None, Some(-2.0)),
        (json!({"type": "round", "input": 1.5}), None, Some(2.0)),
        (
            json!({"type": "truncate", "input": -1.75}),
            None,
            Some(-1.0),
        ),
        (json!({"type": "sqrt", "input": 9}), None, Some(3.0)),
        (json!({"type": "sin", "input": 0}), None, Some(0.0)),
        (json!({"type": "cos", "input": 0}), None, Some(1.0)),
        (
            json!({"type": "conditional", "condition": yes, "on_true": 1, "on_false": 2}),
            Some(1.0),
            Some(1.0),
        ),
        (
            json!({"type": "conditional", "condition": no, "on_true": 1, "on_false": 2}),
            Some(2.0),
            Some(2.0),
        ),
        (
            json!({"type": "number_dispatcher", "cases": [{"condition": no, "value": 1}, {"condition": yes, "value": 2}], "default": 3}),
            Some(2.0),
            Some(2.0),
        ),
        (
            json!({"type": "weighted_list", "distribution": [{"data": 1, "weight": 0}, {"data": 2, "weight": 5}]}),
            Some(2.0),
            Some(2.0),
        ),
        (
            json!({"type": "enchantment_level", "amount": {"type": "linear", "base": 1, "per_level_above_first": 2}}),
            None,
            Some(5.0),
        ),
        (
            json!({"type": "score", "target": "this", "score": "x", "fallback": 8}),
            Some(8.0),
            None,
        ),
        (
            json!({"type": "storage", "storage": "a:b", "path": "c", "fallback": 8}),
            Some(8.0),
            Some(8.0),
        ),
    ];
    for (provider, int, float) in cases {
        for (expected, float) in [(int, false), (float, true)] {
            if let Some(expected) = expected {
                let rolled = number(&provider, float, &context);
                assert!(
                    (rolled - expected).abs() < 1e-6,
                    "{provider} float {float}: {rolled}"
                );
            }
        }
    }
    for value in [
        (
            json!({"type": "clamped", "value": 9, "min": 1, "max": 4}),
            4.0,
        ),
        (
            json!({"type": "fraction", "numerator": 3, "denominator": 2}),
            1.5,
        ),
        (json!({"type": "levels_squared", "added": 1}), 10.0),
        (json!({"type": "exponent", "base": 2, "power": 3}), 8.0),
        (
            json!({"type": "lookup", "values": [1, 2], "fallback": 7}),
            7.0,
        ),
    ] {
        let provider = json!({"type": "enchantment_level", "amount": value.0});
        let rolled = number(&provider, true, &context);
        assert!((rolled - value.1).abs() < 1e-6, "{provider}: {rolled}");
    }
    // A name that doesn't exist counts as 0, and one of vanilla's own is found without a server.
    assert_eq!(number(&json!("minecraft:foo"), false, &context), 0.0);
    let name = json!("minecraft:cooking/time_coal");
    assert_eq!(number(&name, false, &context), 1600.0);
}

fn count(provider: &Value, params: &LootContextParameters<'_>) -> Option<u8> {
    let table = json!({"pools": [{"rolls": 1, "entries": [{"type": "minecraft:item",
        "name": "minecraft:stone", "modifier": {"type": "set_count", "count": provider}}]}]});
    let table = parse_loot_table(&table.to_string())?;
    let stacks = generate_dynamic_loot_with_context(&table, 1, params);
    stacks.first().map(|stack| stack.item_count)
}

#[tokio::test]
async fn loot_counts_come_from_scores_storage_and_sums() -> TestResult {
    let folder = tempfile::tempdir()?;
    let server = crate::entity::ai::test_support::server(&folder).await?;
    let world = server.worlds.load()[0].clone();
    let (player, _peer) =
        crate::entity::ai::test_support::java_sound_recipient(&server, &world, "Looter")?;
    let mut board = world.scoreboard.lock().map_err(|_| "poisoned lock")?;
    board.add_objective(
        world.as_ref(),
        crate::world::scoreboard::ScoreboardObjective::new(
            "luck",
            pumpkin_util::text::TextComponent::text("luck"),
            pumpkin_protocol::java::client::play::RenderType::Integer,
            None,
            crate::world::scoreboard::ObjectiveCriterion::Dummy,
        ),
    );
    board.set_score_value(world.as_ref(), "Looter", "luck", 7);
    board.set_score_value(world.as_ref(), "#fixed", "luck", 9);
    drop(board);
    let mut stored = pumpkin_nbt::compound::NbtCompound::new();
    stored.put_int("amount", 11);
    server
        .command_storage
        .lock()
        .map_err(|_| "poisoned lock")?
        .insert("test:data".into(), stored);
    let context = LootContextParameters {
        world: Some(&world),
        this_entity: Some(player.as_ref()),
        ..Default::default()
    };
    let score = json!({"type": "score", "target": "this", "score": "luck"});
    let storage = json!({"type": "storage", "storage": "test:data", "path": "amount"});
    for (provider, expected) in [
        (score.clone(), 7),
        (
            json!({"type": "score", "target": {"type": "fixed", "name": "#fixed"}, "score": "luck"}),
            9,
        ),
        (
            json!({"type": "score", "target": "this", "score": "none", "fallback": 2}),
            2,
        ),
        (storage.clone(), 11),
        (json!({"type": "add", "inputs": [score, storage]}), 18),
    ] {
        assert_eq!(count(&provider, &context), Some(expected), "{provider}");
    }
    Ok(())
}

#[test]
fn a_chance_can_be_rolled_and_unknown_providers_are_skipped() -> TestResult {
    let params = LootContextParameters::default();
    for (chance, expected) in [(0, 0), (1, 1)] {
        let table = json!({"pools": [{"rolls": 1,
            "condition": {"type": "random_chance", "chance": {"type": "mul", "inputs": [chance, 1]}},
            "entries": [{"type": "minecraft:item", "name": "minecraft:stone"}]}]});
        let table = parse_loot_table(&table.to_string()).ok_or("the table can't be read")?;
        let stacks = generate_dynamic_loot_with_context(&table, 1, &params);
        assert_eq!(stacks.len(), expected);
    }
    // The count stays 1 because the function is left out.
    assert_eq!(
        count(&json!({"type": "nothing_like_it", "input": 1}), &params),
        Some(1)
    );
    assert_eq!(
        count(
            &json!({"type": "abs", "input": {"type": "nothing_like_it"}}),
            &params
        ),
        Some(1)
    );
    Ok(())
}
