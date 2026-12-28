#![no_std]
extern crate alloc;

use alloc::vec::Vec;
use pumpkin_mod_sdk::hook;
use pumpkin_mod_sdk::types::Text;
use pumpkin_mod_sdk::{Input, Mod, Result, declare, export_mod};

struct MyMod;

impl Mod for MyMod {
    fn declare() -> Result {
        declare::command("my_mod:hello", "Says hello", 0, &[&[]])
    }

    fn on_command(_name: &str, _data: Input<'_>) -> Result<Vec<u8>> {
        Ok(hook::worked(1, Some(Text::plain("Hello!"))))
    }
}

export_mod!(MyMod);
