//! A machine that presses ingots into plates.
//!
//! It shows a block and an item, things that a block holds, a screen, and recipes of an own type
//! that data packs can add to.
#![no_std]
extern crate alloc;

use alloc::vec::Vec;
use core::slice;
use pumpkin_mod_sdk::changes::Changes;
use pumpkin_mod_sdk::declare;
use pumpkin_mod_sdk::hook::{BlockEvent, BlockHook, Click};
use pumpkin_mod_sdk::stores::{self, Contents, Goods, Holder, Owner, Screen, Spot, Step};
use pumpkin_mod_sdk::types::{Pos, Stack, Text};
use pumpkin_mod_sdk::{Input, Mod, Result, Status, export_mod, server};

const PRESS: &str = "press:press";

/// How many ticks it takes to press one.
const TICKS: u8 = 20;

/// Hoppers put things in from above and take them out below.
const BLOCK: &str = r#"{
    "like": "iron_block",
    "hooks": ["placed", "scheduled_tick", "use"],
    "stores": {
        "input": {"items": 1, "sides": {"up": "in"}},
        "output": {"items": 4, "sides": {"down": "out"}}
    }
}"#;

struct Press;

impl Mod for Press {
    fn declare() -> Result {
        declare::block(PRESS, BLOCK)?;
        declare::item("press:iron_plate", r#"{"like": "iron_ingot"}"#)
    }

    fn on_hook(_: &str, data: Input<'_>) -> Result<Vec<u8>> {
        let BlockHook {
            world,
            position,
            event,
            ..
        } = BlockHook::read(data)?;
        match event {
            BlockEvent::Use { player, .. } => {
                let screen = Screen {
                    name: "press:screen",
                    title: &Text::translated("block.press.press"),
                    owner: Owner::Block(position),
                    window: "hopper",
                    slots: &[
                        ("input", 0, true),
                        ("output", 0, false),
                        ("output", 1, false),
                        ("output", 2, false),
                        ("output", 3, false),
                    ],
                    bars: &[],
                };
                stores::open(&world, player, &screen)?;
                return Ok(Click::Done.reply());
            }
            BlockEvent::ScheduledTick => work(&world, position)?,
            _ => {}
        }
        Changes::new(&world).tick_block(position, TICKS).send()?;
        Ok(Vec::new())
    }
}

/// Presses one item if there is a recipe for it and room for the result.
fn work(world: &str, position: Pos) -> Result {
    let press = [Holder::Block(world, position, None)];
    let held = stores::read(&press)?.pop().ok_or(Status::InvalidTarget)?;
    let input = held
        .into_iter()
        .find_map(|(name, contents)| match contents {
            Contents::Items(mut stacks) if name == "input" => stacks.pop(),
            _ => None,
        });
    let Some(input) = input.filter(|stack| !stack.is_empty()) else {
        return Ok(());
    };
    let recipes = server::match_recipes("press:pressing", 1, slice::from_ref(&input))?;
    let Some(recipe) = recipes.first() else {
        return Ok(());
    };
    let spot = |store| {
        Some(Spot {
            store: Some(store),
            ..Spot::any(0)
        })
    };
    let step = |from, to, item, amount| Step {
        from,
        to,
        goods: Goods::Item(item),
        amount,
        exact: true,
    };
    let made: &Stack = &recipe.result;
    let count = u64::from(made.count.unsigned_abs());
    let steps = [
        step(spot("input"), None, &input, 1),
        step(None, spot("output"), made, count),
    ];
    // Without room for the result, the item stays too.
    stores::transfer(&press, &steps).map(drop)
}

export_mod!(Press);
