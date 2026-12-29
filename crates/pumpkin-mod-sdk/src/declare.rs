//! What a mod adds. All of this only works in [`Mod::declare`](crate::Mod::declare).
//!
//! Every name is the id of the mod, a colon and a path, such as `lamps:bright_lamp`. If one of
//! them has something wrong with it, the server does not start and says why.
use crate::data::write_text;
use crate::{Data, Result, host};
use alloc::format;
use alloc::vec::Vec;

const BLOCK: u32 = 1024;
const ITEM: u32 = 1025;
const MOB: u32 = 1026;
const EFFECT: u32 = 1027;
const STATISTIC: u32 = 1051;
const ATTRIBUTE: u32 = 1055;
const POTION: u32 = 1057;
const LISTENER: u32 = 1058;
const FUNCTION: u32 = 1059;
const SETTING: u32 = 1060;
const LIST: u32 = 1061;
const LIST_ENTRY: u32 = 1062;
const COMMAND: u32 = 1063;
const DATA: u32 = 1064;
const CHANNEL: u32 = 1065;
const SOUND: u32 = 1066;
const RARITY: u32 = 1067;
const MOB_GROUP: u32 = 1068;
const JOB: u32 = 1069;

fn declare(operation: u32, name: &str, more: impl FnOnce(&mut Vec<u8>)) -> Result {
    let mut request = Vec::new();
    write_text(name, &mut request);
    more(&mut request);
    host::call(operation, &request).map(drop)
}

fn write_texts(texts: &[&str], out: &mut Vec<u8>) {
    (texts.len() as u32).write(out);
    for text in texts {
        write_text(text, out);
    }
}

/// Adds a block and its item. The description is JSON, and `{"like": "stone"}` is enough.
pub fn block(name: &str, description: &str) -> Result {
    declare(BLOCK, name, |out| out.extend(description.as_bytes()))
}

/// Adds an item. The description is JSON like the one of a block.
pub fn item(name: &str, description: &str) -> Result {
    declare(ITEM, name, |out| out.extend(description.as_bytes()))
}

/// Adds a mob. The description is JSON, and `like` names the mob that it acts like.
pub fn mob(name: &str, description: &str) -> Result {
    declare(MOB, name, |out| out.extend(description.as_bytes()))
}

/// Adds a status effect. The description is JSON.
pub fn effect(name: &str, description: &str) -> Result {
    declare(EFFECT, name, |out| out.extend(description.as_bytes()))
}

/// Adds a sound that mobs and [`Changes::play`](crate::changes::Changes::play) can use. The client
/// half of the mod has its files. It is heard from up to `range` blocks away, or further away the
/// louder it is.
pub fn sound(name: &str, range: Option<f32>) -> Result {
    declare(SOUND, name, |out| range.write(out))
}

/// Adds a rarity that items can have, such as with the components `{rarity:"kit:fine"}`. The name
/// of the item is shown in the color, a number like `0xFF_80_00`.
pub fn rarity(name: &str, color: u32) -> Result {
    let description = format!("{{\"color\":{color}}}");
    declare(RARITY, name, |out| out.extend(description.as_bytes()))
}

/// Adds a group for mobs, which they name as their `group`.
///
/// The description is JSON such as `{"max": 8}`: how many of them can be around a player before no
/// more appear by themselves. It can also have `friendly`, `stays` and `despawn_distance`.
pub fn mob_group(name: &str, description: &str) -> Result {
    declare(MOB_GROUP, name, |out| out.extend(description.as_bytes()))
}

/// Adds a job for villagers.
///
/// The description is JSON such as `{"blocks": ["kit:oven"]}`: where they do it. It can also have
/// `wants`, the items they pick up, and `work_sound`. Their trades are in the data files, such as
/// `data/kit/trade_set/baker/level_1.json` for `kit:baker`.
pub fn job(name: &str, description: &str) -> Result {
    declare(JOB, name, |out| out.extend(description.as_bytes()))
}

/// How a statistic is shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum StatisticFormat {
    Default,
    DivideByTen,
    Distance,
    Time,
}

pub fn statistic(name: &str, format: StatisticFormat) -> Result {
    declare(STATISTIC, name, |out| (format as u32).write(out))
}

/// Adds an attribute that things can have, with its usual, smallest and largest value. Clients are
/// told about it if it is `synced`.
pub fn attribute(name: &str, usual: f64, min: f64, max: f64, synced: bool) -> Result {
    declare(ATTRIBUTE, name, |out| {
        (usual, min, max).write(out);
        synced.write(out);
    })
}

/// A part of a potion.
#[derive(Clone, Copy, Debug)]
pub struct PotionEffect<'a> {
    /// Such as `minecraft:speed`.
    pub effect: &'a str,
    pub ticks: u32,
    /// 0 is level one.
    pub amplifier: u8,
}

/// Adds a potion. The color is a number like `0xFF_80_00`.
pub fn potion(name: &str, color: u32, effects: &[PotionEffect<'_>]) -> Result {
    declare(POTION, name, |out| {
        color.write(out);
        (effects.len() as u32).write(out);
        for effect in effects {
            write_text(effect.effect, out);
            (effect.ticks, effect.amplifier).write(out);
        }
    })
}

/// Code that runs when something happens. [`listener`] is enough for most of them.
#[derive(Clone, Copy, Debug)]
pub struct Listener<'a> {
    pub name: &'a str,
    /// Such as `pumpkin:block_break`.
    pub event: &'a str,
    /// Higher numbers run first.
    pub priority: i32,
    /// The listeners, also of other mods, that this one runs before and after. They do not have to
    /// be there, and they count more than the priority.
    pub before: &'a [&'a str],
    pub after: &'a [&'a str],
    /// Whether this one is also asked after another mod said no.
    pub hears_refused: bool,
}

impl<'a> Listener<'a> {
    #[must_use]
    pub const fn new(name: &'a str, event: &'a str) -> Self {
        Self {
            name,
            event,
            priority: 0,
            before: &[],
            after: &[],
            hears_refused: false,
        }
    }

    pub fn declare(&self) -> Result {
        declare(LISTENER, self.name, |out| {
            write_text(self.event, out);
            self.priority.write(out);
            write_texts(self.before, out);
            write_texts(self.after, out);
            self.hears_refused.write(out);
        })
    }
}

/// Listens to an event or a question.
pub fn listener(name: &str, event: &str) -> Result {
    Listener::new(name, event).declare()
}

/// Lets the mods that load later call this mod.
pub fn function(name: &str) -> Result {
    declare(FUNCTION, name, |_| {})
}

/// What a setting can be. The owner of the server changes it in `mods/settings`.
#[derive(Clone, Copy, Debug)]
pub enum Setting<'a> {
    Flag {
        usual: bool,
    },
    Number {
        usual: i64,
        min: i64,
        max: i64,
    },
    /// One of these texts. The first is the usual one.
    Choice(&'a [&'a str]),
}

pub fn setting(name: &str, kind: Setting<'_>) -> Result {
    declare(SETTING, name, |out| match kind {
        Setting::Flag { usual } => (0u8, usual).write(out),
        Setting::Number { usual, min, max } => {
            1u8.write(out);
            (usual, min, max).write(out);
        }
        Setting::Choice(choices) => {
            2u8.write(out);
            write_texts(choices, out);
        }
    })
}

/// Opens a list that every mod can add entries to.
pub fn list(name: &str) -> Result {
    declare(LIST, name, |_| {})
}

/// Adds an entry to a list of this or another mod. The mod of the list says what the data is.
pub fn list_entry(name: &str, list: &str, data: &impl Data) -> Result {
    declare(LIST_ENTRY, name, |out| {
        write_text(list, out);
        data.write(out);
    })
}

/// A word of a command.
#[derive(Clone, Copy, Debug)]
pub enum Part<'a> {
    /// This word.
    Fixed(&'a str),
    /// Something to fill in, with the name that players see.
    Argument(&'a str, Argument),
}

/// What can be filled in, and as what the mod reads it.
#[derive(Clone, Copy, Debug)]
pub enum Argument {
    /// A `String`.
    Word,
    /// A `String` with everything up to the end.
    Text,
    /// A `bool`.
    Flag,
    /// An `i64`.
    Integer { min: i64, max: i64 },
    /// An `f64`.
    Number { min: f64, max: f64 },
    /// The place of a block.
    Block,
    /// A list of ids of entities.
    Entities,
    /// A list of ids of players.
    Players,
}

/// Adds a command. Players need the operator `level`, where 0 is everyone. Each of the forms is a
/// way to write what comes after the name.
pub fn command(name: &str, description: &str, level: u8, forms: &[&[Part<'_>]]) -> Result {
    declare(COMMAND, name, |out| {
        write_text(description, out);
        level.write(out);
        (forms.len() as u32).write(out);
        for form in forms {
            (form.len() as u32).write(out);
            for part in *form {
                write_part(part, out);
            }
        }
    })
}

fn write_part(part: &Part<'_>, out: &mut Vec<u8>) {
    let (name, kind) = match part {
        Part::Fixed(word) => (word, 0u8),
        Part::Argument(name, argument) => {
            let kind = match argument {
                Argument::Word => 1,
                Argument::Text => 2,
                Argument::Flag => 3,
                Argument::Integer { .. } => 4,
                Argument::Number { .. } => 5,
                Argument::Block => 6,
                Argument::Entities => 7,
                Argument::Players => 8,
            };
            (name, kind)
        }
    };
    kind.write(out);
    write_text(name, out);
    match part {
        Part::Argument(_, Argument::Integer { min, max }) => (*min, *max).write(out),
        Part::Argument(_, Argument::Number { min, max }) => (*min, *max).write(out),
        _ => {}
    }
}

/// The shape of data that a mod saves, so that the server only saves what the mod can read again.
#[derive(Clone, Copy, Debug)]
pub enum Shape<'a> {
    /// A `bool`.
    Flag,
    /// A `u8`.
    Byte,
    /// A `u32` or an `i32`.
    Integer,
    /// A `u64` or an `i64`.
    Long,
    /// An `f64`.
    Number,
    /// A `String`.
    Text,
    /// The id of an entity or player.
    Id,
    /// An `Option`.
    Maybe(&'a Self),
    /// A `Vec` with at most this many entries, which have these fields.
    List(u32, &'a [Self]),
}

impl Shape<'_> {
    fn write(&self, out: &mut Vec<u8>) {
        let kind: u8 = match self {
            Self::Flag => 0,
            Self::Byte => 1,
            Self::Integer => 2,
            Self::Long => 3,
            Self::Number => 4,
            Self::Text => 5,
            Self::Id => 6,
            Self::Maybe(_) => 7,
            Self::List(..) => 8,
        };
        kind.write(out);
        match self {
            Self::Maybe(inner) => inner.write(out),
            Self::List(most, fields) => {
                most.write(out);
                Self::write_all(fields, out);
            }
            _ => {}
        }
    }

    fn write_all(fields: &[Self], out: &mut Vec<u8>) {
        (fields.len() as u32).write(out);
        for field in fields {
            field.write(out);
        }
    }
}

/// Lets the mod save something with worlds, chunks, block entities or entities. Raise the version
/// when the shape changes. The old data then still comes with its own version.
pub fn data(name: &str, version: u32, fields: &[Shape<'_>]) -> Result {
    declare(DATA, name, |out| {
        version.write(out);
        Shape::write_all(fields, out);
    })
}

/// Opens a channel to the half of the mod on clients. With `joining`, players wait before they
/// join until the mod let them.
pub fn channel(name: &str, joining: bool) -> Result {
    declare(CHANNEL, name, |out| joining.write(out))
}
