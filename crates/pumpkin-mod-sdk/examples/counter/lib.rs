//! Counts the blocks that each player mines, and gives experience for every hundredth.
//!
//! It shows events, settings, saved data, a command and changes. Players can use it without mods.
#![no_std]
extern crate alloc;

use alloc::format;
use alloc::vec::Vec;
use pumpkin_mod_sdk::changes::Changes;
use pumpkin_mod_sdk::declare::{self, Setting, Shape};
use pumpkin_mod_sdk::event::{self, BlockBreak};
use pumpkin_mod_sdk::hook::{self, Sender};
use pumpkin_mod_sdk::save::{self, Place};
use pumpkin_mod_sdk::types::{Id, Text};
use pumpkin_mod_sdk::{Event, Input, Mod, Result, export_mod, mods};

const MINED: &str = "counter:mined";
/// All numbers are saved with this world.
const HOME: Place<'_> = Place::World("minecraft:overworld");

type Mined = Vec<(Id, u32)>;

struct Counter;

impl Mod for Counter {
    fn declare() -> Result {
        let every = Setting::Number {
            usual: 100,
            min: 1,
            max: 10_000,
        };
        declare::setting("counter:every", every)?;
        let players = Shape::List(1000, &[Shape::Id, Shape::Integer]);
        declare::data(MINED, 1, &[players])?;
        declare::listener("counter:block", BlockBreak::NAME)?;
        declare::command("counter:mined", "Shows how much you mined", 0, &[&[]])
    }

    fn on_question(_: &str, data: Input<'_>) -> Result<Vec<u8>> {
        event::answer(data, |event: &mut BlockBreak, _| {
            let Some(player) = *event.player else {
                return Ok(());
            };
            let mut mined: Mined = save::read(HOME, MINED)?.unwrap_or_default();
            let place = mined.iter().position(|(id, _)| *id == player);
            let place = place.unwrap_or_else(|| {
                // The shape has no room for more than 1000 players.
                mined.truncate(999);
                mined.insert(0, (player, 0));
                0
            });
            let count = &mut mined[place].1;
            *count = count.wrapping_add(1);
            if i64::from(*count) % mods::number("counter:every")? == 0 {
                Changes::new(&event.world).experience(player, 10).send()?;
            }
            save::write(HOME, MINED, &mined)
        })
    }

    fn on_command(_: &str, mut data: Input<'_>) -> Result<Vec<u8>> {
        let sender = Sender::read(&mut data)?;
        let mined: Mined = save::read(HOME, MINED)?.unwrap_or_default();
        let own = mined.iter().filter(|(id, _)| Some(*id) == sender.entity);
        let count: u32 = own.map(|(_, count)| *count).sum();
        let text = Text::plain(&format!("You mined {count} blocks"));
        Ok(hook::worked(count.cast_signed(), Some(text)))
    }
}

export_mod!(Counter);
