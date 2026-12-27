//! A mod that uses all parts of the kit. The tests run it in the real loader.
#![no_std]
extern crate alloc;

use alloc::vec::Vec;
use pumpkin_mod_sdk::declare::{self, Argument, Listener, Part, PotionEffect, Setting, Shape};
use pumpkin_mod_sdk::event::{self, AnvilWorking, BlockBreak, ServerStarted};
use pumpkin_mod_sdk::types::Stack;
use pumpkin_mod_sdk::{Answer, Data, Event, Input, Mod, Result, Status, export_mod};

struct Kit;

impl Mod for Kit {
    fn declare() -> Result {
        declare::block("kit:lamp", r#"{"like": "stone"}"#)?;
        declare::item("kit:bulb", r#"{"like": "stick"}"#)?;
        declare::mob("kit:moth", r#"{"like": "bat"}"#)?;
        declare::effect("kit:glow", r#"{"category": "beneficial"}"#)?;
        declare::statistic("kit:lit", declare::StatisticFormat::Time)?;
        declare::attribute("kit:warmth", 1.0, 0.0, 8.0, true)?;
        let speed = PotionEffect {
            effect: "minecraft:speed",
            ticks: 200,
            amplifier: 1,
        };
        declare::potion("kit:brew", 0xFF_80_00, &[speed])?;
        declare::listener("kit:started", ServerStarted::NAME)?;
        Listener {
            priority: 5,
            before: &["kit:started"],
            ..Listener::new("kit:early", ServerStarted::NAME)
        }
        .declare()?;
        declare::listener("kit:broken", BlockBreak::NAME)?;
        declare::listener("kit:anvil", AnvilWorking::NAME)?;
        declare::function("kit:double")?;
        declare::setting("kit:loud", Setting::Flag { usual: true })?;
        let number = Setting::Number {
            usual: 3,
            min: 1,
            max: 9,
        };
        declare::setting("kit:count", number)?;
        declare::setting("kit:color", Setting::Choice(&["red", "blue"]))?;
        declare::list("kit:colors")?;
        declare::list_entry("kit:red", "kit:colors", &0xFF_00_00u32)?;
        let count = Argument::Integer { min: 1, max: 64 };
        let forms: &[&[Part<'_>]] = &[
            &[],
            &[Part::Fixed("give"), Part::Argument("count", count)],
            &[Part::Argument("place", Argument::Block)],
        ];
        declare::command("kit:lamp", "Gives lamps", 2, forms)?;
        let clicks = Shape::List(64, &[Shape::Id, Shape::Integer]);
        let last = Shape::Maybe(&Shape::Text);
        declare::data("kit:clicks", 1, &[clicks, last])?;
        declare::channel("kit:talk", false)
    }

    fn on_question(name: &str, data: Input<'_>) -> Result<Vec<u8>> {
        if name == "kit:anvil" {
            return event::answer(data, |event: &mut AnvilWorking, _| {
                event.result = Stack::new(&event.first.item, 2);
                event.levels = 7;
                Ok(())
            });
        }
        event::answer(data, |event: &mut BlockBreak, answer| {
            event.exp *= 2;
            if event.block == "bedrock" {
                *answer = Answer::No;
            }
            Ok(())
        })
    }

    fn on_call(name: &str, mut data: Input<'_>) -> Result<Vec<u8>> {
        match name {
            "kit:double" => Ok((data.read::<u32>()? * 2).bytes()),
            _ => Err(Status::Unsupported),
        }
    }
}

export_mod!(Kit);
