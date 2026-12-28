//! A mod that uses all parts of the kit. The tests run it in the real loader.
#![no_std]
extern crate alloc;

use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use pumpkin_mod_sdk::changes::{Bar, BarColor, Changes, Notches};
use pumpkin_mod_sdk::declare::{self, Argument, Listener, Part, PotionEffect, Setting, Shape};
use pumpkin_mod_sdk::event::{self, AnvilWorking, BlockBreak, ServerStarted};
use pumpkin_mod_sdk::hook::{self, BlockEvent, BlockHook, Click, Sender};
use pumpkin_mod_sdk::save::{self, Place};
use pumpkin_mod_sdk::stores::{self, Goods, Holder, Side, Spot, Step};
use pumpkin_mod_sdk::types::{Id, Pos, Stack, Text};
use pumpkin_mod_sdk::{
    Answer, Data, Event, Input, Mod, Result, Status, export_mod, mods, record, server, tasks,
};

record! {
    #[derive(Default)]
    struct Clicks {
        players: Vec<(Id, u32)>,
        last: Option<String>,
    }
}

struct Kit;

impl Mod for Kit {
    fn declare() -> Result {
        declare::block(
            "kit:lamp",
            r#"{"like": "stone", "hooks": ["use_item", "removed"]}"#,
        )?;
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

    fn on_task(name: &str, mut data: Input<'_>) -> Result {
        let place: Pos = data.read()?;
        if name == "kit:pump" {
            let side = Some(Side::Up);
            let chest = Holder::Block("minecraft:overworld", place, side);
            let bucket = Holder::Item {
                holder: 0,
                store: None,
                slot: 4,
            };
            let step = Step {
                from: Some(Spot::any(1)),
                to: None,
                goods: Goods::Content {
                    unit: "pumpkin:fluid",
                    content: "minecraft:water",
                },
                amount: 81_000,
                exact: true,
            };
            let moved = stores::transfer(&[chest, bucket], &[step])?;
            return moved.map(drop).ok_or(Status::Fatal);
        }
        let mut changes = Changes::new("minecraft:overworld");
        changes.set_block(place, 9).spawn("bat", place.center());
        changes.show_bar(&Bar {
            name: "moths",
            title: &Text::plain("Moths"),
            health: 0.5,
            color: BarColor::Green,
            notches: Notches::Six,
            dark_sky: false,
            boss_music: true,
            fog: true,
            players: &[],
            owner: None,
        });
        changes.send()
    }

    fn on_command(_: &str, mut data: Input<'_>) -> Result<Vec<u8>> {
        let sender = Sender::read(&mut data)?;
        match sender.form {
            0 => Ok(hook::failed(Text::plain("How many?"))),
            1 => {
                let count: i64 = data.read()?;
                let text = Text::plain(&format!("Here you are, {}", sender.name));
                Ok(hook::worked(count as i32, Some(text)))
            }
            _ => {
                let place: Pos = data.read()?;
                let world = sender.world.ok_or(Status::InvalidTarget)?;
                let state = server::block(&world, place)?;
                let red: Vec<(String, u32)> = mods::list("kit:colors")?;
                if mods::flag("kit:loud")? && !red.is_empty() {
                    let ticks = mods::number("kit:count")? as u32;
                    tasks::once("kit:later", ticks, &place)?;
                }
                let place = Place::World(&world);
                let mut last: Clicks = save::read(place, "kit:clicks")?.unwrap_or_default();
                last.last = Some(sender.name);
                save::write(place, "kit:clicks", &last)?;
                Ok(hook::worked(state.into(), None))
            }
        }
    }

    fn on_hook(name: &str, data: Input<'_>) -> Result<Vec<u8>> {
        if name != "kit:lamp" {
            return Err(Status::Unsupported);
        }
        match BlockHook::read(data)?.event {
            BlockEvent::UseItem { mut stack, .. } => {
                stack.count -= 1;
                Ok(Click::Done.reply_with(&stack))
            }
            _ => Ok(Vec::new()),
        }
    }
}

export_mod!(Kit);
