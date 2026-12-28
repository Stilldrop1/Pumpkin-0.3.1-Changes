//! What mods add to the game. Every mod says it once, when the server starts.
mod layout;
mod reader;

pub use layout::Shape;

use crate::package::valid_id;
use crate::runtime::{
    CallLimits, HostOperations, Phase, RunError, RunLimits, RunningMod, Runtime, Status,
};
use crate::server_plan::PlannedMod;
use CommandPart::{Argument, Fixed};
use reader::Reader;
use std::collections::BTreeSet;
use std::ops::RangeInclusive;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use thiserror::Error;

/// Operation `1024 + n` declares a thing of kind `n`.
const FIRST_OPERATION: u32 = 1024;
#[expect(clippy::single_range_in_vec_init, reason = "it is a list of ranges")]
const OPERATIONS: &[RangeInclusive<u32>] = &[FIRST_OPERATION..=FIRST_OPERATION + 63];
const BLOCK: u32 = FIRST_OPERATION;
const ITEM: u32 = FIRST_OPERATION + 1;
const MOB: u32 = FIRST_OPERATION + 2;
const EFFECT: u32 = FIRST_OPERATION + 3;
const STATISTIC: u32 = FIRST_OPERATION + 27;
const ATTRIBUTE: u32 = FIRST_OPERATION + 31;
const POTION: u32 = FIRST_OPERATION + 33;
pub(crate) const LISTENER: u32 = FIRST_OPERATION + 34;
pub(crate) const FUNCTION: u32 = FIRST_OPERATION + 35;
pub(crate) const SETTING: u32 = FIRST_OPERATION + 36;
pub(crate) const LIST: u32 = FIRST_OPERATION + 37;
pub(crate) const LIST_ENTRY: u32 = FIRST_OPERATION + 38;
pub(crate) const COMMAND: u32 = FIRST_OPERATION + 39;
pub(crate) const DATA: u32 = FIRST_OPERATION + 40;
const CHANNEL: u32 = FIRST_OPERATION + 41;
const SOUND: u32 = FIRST_OPERATION + 42;
const RARITY: u32 = FIRST_OPERATION + 43;
const MOB_GROUP: u32 = FIRST_OPERATION + 44;
const JOB: u32 = FIRST_OPERATION + 45;

const DECLARE: Phase = Phase {
    export: "declare",
    operations: OPERATIONS,
    replies: false,
};
const LIMITS: CallLimits = CallLimits {
    request_bytes: 0,
    reply_bytes: 0,
    call_bytes: 128 << 10,
    response_bytes: 0,
    transfer_bytes: 8 << 20,
    calls: 262_144,
};
const MAX_DECLARATIONS: usize = 4096;
const MAX_POTION_EFFECTS: usize = 16;
const MAX_LISTENER_LINKS: usize = 64;
const MAX_CHOICES: usize = 256;
const MAX_COMMAND_FORMS: usize = 64;
const MAX_COMMAND_PARTS: usize = 16;

/// Something that a mod adds. The names are `mod:path`.
#[derive(Clone, Debug, PartialEq)]
pub enum Declaration {
    /// Something that the game reads from a description in JSON.
    Content {
        kind: ContentKind,
        name: String,
        description: Vec<u8>,
    },
    Statistic {
        name: String,
        format: StatisticFormat,
    },
    Attribute {
        name: String,
        default: f64,
        min: f64,
        max: f64,
        synced: bool,
    },
    Potion {
        name: String,
        /// `0xRRGGBB`.
        color: u32,
        effects: Vec<PotionEffect>,
    },
    Listener(Listener),
    /// Something that the mods which load after this one can call.
    Function {
        name: String,
    },
    /// Something that the owner of the server can change in a file.
    Setting {
        name: String,
        kind: SettingKind,
    },
    /// A list that every mod can add to.
    List {
        name: String,
    },
    /// Something in the list of any mod. The mods agree on what the data means.
    ListEntry {
        name: String,
        list: String,
        data: Vec<u8>,
    },
    Command(Command),
    /// What a mod saves with a world, chunk, block or entity.
    Data {
        name: String,
        /// Goes up when the shape changes.
        version: u32,
        shape: Vec<Shape>,
    },
    /// Messages between the mod and its half on the client.
    Channel {
        name: String,
        /// Whether both have to finish something on it before a player joins.
        joining: bool,
    },
    /// A sound that the clients of the mod have files for.
    Sound {
        name: String,
        /// From how many blocks away it is heard, if that does not depend on the volume.
        range: Option<f32>,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ContentKind {
    Block,
    Item,
    Mob,
    Effect,
    Rarity,
    /// Mobs that are counted together when mobs appear by themselves.
    MobGroup,
    /// What villagers can be.
    Job,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Command {
    pub name: String,
    pub description: String,
    /// The operator level that is needed, from 0 for everyone to 4.
    pub level: u8,
    /// The ways to write what comes after the name.
    pub forms: Vec<Vec<CommandPart>>,
}

/// A word that is always the same, or something to fill in.
#[derive(Clone, Debug, PartialEq)]
pub enum CommandPart {
    Fixed(String),
    Argument { name: String, kind: ArgumentKind },
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ArgumentKind {
    Word,
    /// Everything up to the end.
    Text,
    Flag,
    Integer {
        min: i64,
        max: i64,
    },
    Number {
        min: f64,
        max: f64,
    },
    Block,
    Entities,
    Players,
}

impl CommandPart {
    fn read(data: &mut Reader<'_>) -> Result<Self, Status> {
        let kind = data.byte()?;
        let name = data.text()?;
        let kind = match kind {
            0 => return Ok(Self::Fixed(name)),
            1 => ArgumentKind::Word,
            2 => ArgumentKind::Text,
            3 => ArgumentKind::Flag,
            4 => ArgumentKind::Integer {
                min: data.i64()?,
                max: data.i64()?,
            },
            5 => ArgumentKind::Number {
                min: data.f64()?,
                max: data.f64()?,
            },
            6 => ArgumentKind::Block,
            7 => ArgumentKind::Entities,
            8 => ArgumentKind::Players,
            _ => return Err(Status::Malformed),
        };
        Ok(Self::Argument { name, kind })
    }
}

impl Command {
    fn problem(&self) -> Option<&'static str> {
        if self.level > 4 {
            return Some("there is no such operator level");
        }
        for form in &self.forms {
            let mut names = BTreeSet::new();
            for (index, part) in form.iter().enumerate() {
                let (Fixed(name) | Argument { name, .. }) = part;
                if name.is_empty() || !name.bytes().all(|b| b.is_ascii_graphic()) {
                    return Some("a part of it has no good name");
                }
                let Argument { name, kind } = part else {
                    continue;
                };
                if !names.insert(name) {
                    return Some("two arguments have the same name");
                }
                match kind {
                    ArgumentKind::Text if index + 1 < form.len() => {
                        return Some("something comes after the text");
                    }
                    ArgumentKind::Integer { min, max } if min > max => {
                        return Some("the smallest number is larger than the largest");
                    }
                    ArgumentKind::Number { min, max } if min > max => {
                        return Some("the smallest number is larger than the largest");
                    }
                    _ => {}
                }
            }
        }
        // The same words can not mean two things.
        let twice = |form| self.forms.iter().filter(|other| *other == form).count() > 1;
        if self.forms.is_empty() || self.forms.iter().any(twice) {
            return Some("it has no form, or one twice");
        }
        None
    }
}

/// What a setting can be, and what it is if the file does not say.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SettingKind {
    Flag {
        default: bool,
    },
    Number {
        default: i64,
        min: i64,
        max: i64,
    },
    /// One of these. The first is the default.
    Choice {
        choices: Vec<String>,
    },
}

/// Code of a mod that runs when something happens.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Listener {
    pub name: String,
    pub event: String,
    /// Higher numbers run first.
    pub priority: i32,
    /// The listeners of any mod that this one runs before and after, if they are there. This
    /// counts more than the priority.
    pub before: Vec<String>,
    pub after: Vec<String>,
    /// Whether this one is also asked after another mod said no.
    pub hears_refused: bool,
}

/// How a statistic is shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StatisticFormat {
    Default,
    DivideByTen,
    Distance,
    Time,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PotionEffect {
    /// Such as `minecraft:speed`.
    pub effect: String,
    pub ticks: u32,
    /// 0 is level one.
    pub amplifier: u8,
}

const fn content_kind(operation: u32) -> ContentKind {
    match operation {
        BLOCK => ContentKind::Block,
        ITEM => ContentKind::Item,
        MOB => ContentKind::Mob,
        RARITY => ContentKind::Rarity,
        MOB_GROUP => ContentKind::MobGroup,
        JOB => ContentKind::Job,
        _ => ContentKind::Effect,
    }
}

impl Declaration {
    fn read(operation: u32, data: &[u8]) -> Result<Self, Status> {
        let mut data = Reader::new(data);
        let name = data.text()?;
        let declaration = match operation {
            BLOCK..=EFFECT | RARITY | MOB_GROUP | JOB => Self::Content {
                kind: content_kind(operation),
                name,
                description: data.rest(),
            },
            STATISTIC => Self::Statistic {
                name,
                format: match data.u32()? {
                    0 => StatisticFormat::Default,
                    1 => StatisticFormat::DivideByTen,
                    2 => StatisticFormat::Distance,
                    3 => StatisticFormat::Time,
                    _ => return Err(Status::Malformed),
                },
            },
            ATTRIBUTE => Self::Attribute {
                name,
                default: data.f64()?,
                min: data.f64()?,
                max: data.f64()?,
                synced: data.flag()?,
            },
            POTION => Self::Potion {
                name,
                color: data.u32()?,
                effects: data.list(MAX_POTION_EFFECTS, |data| {
                    Ok(PotionEffect {
                        effect: data.text()?,
                        ticks: data.u32()?,
                        amplifier: data.byte()?,
                    })
                })?,
            },
            LISTENER => Self::Listener(Listener {
                name,
                event: data.text()?,
                priority: data.u32()?.cast_signed(),
                before: data.list(MAX_LISTENER_LINKS, Reader::text)?,
                after: data.list(MAX_LISTENER_LINKS, Reader::text)?,
                hears_refused: data.flag()?,
            }),
            FUNCTION => Self::Function { name },
            SETTING => Self::Setting {
                name,
                kind: match data.byte()? {
                    0 => SettingKind::Flag {
                        default: data.flag()?,
                    },
                    1 => SettingKind::Number {
                        default: data.i64()?,
                        min: data.i64()?,
                        max: data.i64()?,
                    },
                    2 => SettingKind::Choice {
                        choices: data.list(MAX_CHOICES, Reader::text)?,
                    },
                    _ => return Err(Status::Malformed),
                },
            },
            LIST => Self::List { name },
            LIST_ENTRY => Self::ListEntry {
                name,
                list: data.text()?,
                data: data.rest(),
            },
            COMMAND => Self::Command(Command {
                name,
                description: data.text()?,
                level: data.byte()?,
                forms: data.list(MAX_COMMAND_FORMS, |data| {
                    data.list(MAX_COMMAND_PARTS, CommandPart::read)
                })?,
            }),
            CHANNEL => Self::Channel {
                name,
                joining: data.flag()?,
            },
            SOUND => Self::Sound {
                name,
                range: data.optional_f32()?,
            },
            DATA => Self::Data {
                name,
                version: data.u32()?,
                shape: data.list(layout::MAX_FIELDS, |data| Shape::read(data, 0))?,
            },
            _ => return Err(Status::Unsupported),
        };
        data.finish()?;
        Ok(declaration)
    }

    #[must_use]
    pub fn name(&self) -> &str {
        match self {
            Self::Content { name, .. }
            | Self::Statistic { name, .. }
            | Self::Attribute { name, .. }
            | Self::Potion { name, .. }
            | Self::Listener(Listener { name, .. })
            | Self::Function { name }
            | Self::Setting { name, .. }
            | Self::List { name }
            | Self::ListEntry { name, .. }
            | Self::Command(Command { name, .. })
            | Self::Data { name, .. }
            | Self::Channel { name, .. }
            | Self::Sound { name, .. } => name,
        }
    }

    const fn kind(&self) -> &'static str {
        match self {
            Self::Content { kind, .. } => match kind {
                ContentKind::Block => "block",
                ContentKind::Item => "item",
                ContentKind::Mob => "mob",
                ContentKind::Effect => "effect",
                ContentKind::Rarity => "rarity",
                ContentKind::MobGroup => "group of mobs",
                ContentKind::Job => "job",
            },
            Self::Statistic { .. } => "statistic",
            Self::Attribute { .. } => "attribute",
            Self::Potion { .. } => "potion",
            Self::Listener(_) => "listener",
            Self::Function { .. } => "function",
            Self::Setting { .. } => "setting",
            Self::List { .. } => "list",
            Self::ListEntry { .. } => "list entry",
            Self::Command(_) => "command",
            Self::Data { .. } => "data",
            Self::Channel { .. } => "channel",
            Self::Sound { .. } => "sound",
        }
    }

    /// What is wrong with the values.
    fn problem(&self) -> Option<&'static str> {
        match self {
            Self::Content { .. }
            | Self::Statistic { .. }
            | Self::Listener(_)
            | Self::Function { .. }
            | Self::List { .. }
            | Self::ListEntry { .. }
            | Self::Channel { .. } => None,
            Self::Command(command) => command.problem(),
            Self::Sound { range, .. } => {
                let good = range.is_none_or(|range| range > 0.0 && range <= 1024.0);
                (!good).then_some("the range is not possible")
            }
            Self::Data { version, .. } => {
                (i32::try_from(*version).is_err()).then_some("the version is too high")
            }
            Self::Setting { kind, .. } => match kind {
                SettingKind::Number { default, min, max } if min > default || default > max => {
                    Some("the default is not between the smallest and largest value")
                }
                SettingKind::Choice { choices } if choices.is_empty() => {
                    Some("there is nothing to choose from")
                }
                _ => None,
            },
            Self::Attribute {
                default, min, max, ..
            } => (min > default || default > max)
                .then_some("the default is not between the smallest and largest value"),
            Self::Potion { color, effects, .. } => {
                if *color > 0xFF_FF_FF {
                    return Some("the color is not a color");
                }
                let mut names = BTreeSet::new();
                let good = effects.iter().all(|effect| {
                    effect.ticks > 0
                        && i32::try_from(effect.ticks).is_ok()
                        && split(&effect.effect).is_some()
                        && names.insert(&effect.effect)
                });
                (!good).then_some("an effect has no good name or duration, or is there twice")
            }
        }
    }
}

/// The two parts of a name such as `mod:path`.
fn split(name: &str) -> Option<(&str, &str)> {
    let (namespace, path) = name.split_once(':')?;
    let part = |part: &str| {
        !matches!(part, "" | "." | "..")
            && part
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"_.-".contains(&b))
    };
    let good = valid_id(namespace) && path.len() <= 192 && path.split('/').all(part);
    good.then_some((namespace, path))
}

/// Why the declarations of a mod were refused. Nothing of it is used then.
#[derive(Debug, Error)]
pub enum DeclareError {
    #[error("{id} declares something that this server can not read: {reason}")]
    Unreadable { id: String, reason: Status },
    #[error("{id} declares the {kind} {name:?}, but its names have to start with {id}:")]
    Name {
        id: String,
        kind: &'static str,
        name: String,
    },
    #[error("{id} declares the {kind} {name} twice")]
    Twice {
        id: String,
        kind: &'static str,
        name: String,
    },
    #[error("{id} declares the {kind} {name}, but {problem}")]
    Value {
        id: String,
        kind: &'static str,
        name: String,
        problem: &'static str,
    },
    #[error("{id} declares more than {MAX_DECLARATIONS} things")]
    TooMany { id: String },
    #[error(transparent)]
    Run(#[from] RunError),
}

/// Takes what one mod declares while it runs.
struct Collector {
    id: String,
    taken: Mutex<Taken>,
}

#[derive(Default)]
struct Taken {
    names: BTreeSet<(&'static str, String)>,
    declarations: Vec<Declaration>,
    refusal: Option<DeclareError>,
}

impl Collector {
    fn taken(&self) -> MutexGuard<'_, Taken> {
        self.taken.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn check(&self, taken: &mut Taken, read: Result<Declaration, Status>) -> Option<DeclareError> {
        let id = self.id.clone();
        let declaration = match read {
            Ok(declaration) => declaration,
            Err(reason) => return Some(DeclareError::Unreadable { id, reason }),
        };
        let (kind, name) = (declaration.kind(), declaration.name().to_owned());
        if split(&name).is_none_or(|(namespace, _)| namespace != id) {
            return Some(DeclareError::Name { id, kind, name });
        }
        if let Some(problem) = declaration.problem() {
            return Some(DeclareError::Value {
                id,
                kind,
                name,
                problem,
            });
        }
        if taken.declarations.len() == MAX_DECLARATIONS {
            return Some(DeclareError::TooMany { id });
        }
        if !taken.names.insert((kind, name.clone())) {
            return Some(DeclareError::Twice { id, kind, name });
        }
        taken.declarations.push(declaration);
        None
    }
}

impl HostOperations for Collector {
    fn call(&self, operation: u32, data: &[u8], _: usize) -> Result<Vec<u8>, Status> {
        let mut taken = self.taken();
        let refusal = self.check(&mut taken, Declaration::read(operation, data));
        if refusal.is_none() {
            return Ok(Vec::new());
        }
        taken.refusal = refusal;
        Err(Status::Fatal)
    }
}

/// A running mod and what it declared.
pub struct DeclaredMod {
    pub running: RunningMod,
    pub declarations: Vec<Declaration>,
}

/// Starts the mods in order and asks each what it adds. If one is refused, none are used.
pub fn declare_all(
    runtime: &Runtime,
    plan: &[PlannedMod],
) -> Result<Vec<DeclaredMod>, DeclareError> {
    plan.iter()
        .map(|planned| declare(runtime.start(planned)?))
        .collect()
}

/// Starts code for servers and asks what it adds, to check a mod without a server.
pub fn try_out(id: &str, code: &[u8]) -> Result<Vec<Declaration>, DeclareError> {
    let runtime = Runtime::new(RunLimits::default())?;
    declare(runtime.start_component(id, code)?).map(|declared| declared.declarations)
}

pub(crate) fn declare(mut running: RunningMod) -> Result<DeclaredMod, DeclareError> {
    let collector = Arc::new(Collector {
        id: running.id().to_owned(),
        taken: Mutex::default(),
    });
    let result = running.call(DECLARE, Vec::new(), LIMITS, collector.clone());
    let taken = std::mem::take(&mut *collector.taken());
    if let Some(refusal) = taken.refusal {
        return Err(refusal);
    }
    result?;
    Ok(DeclaredMod {
        running,
        declarations: taken.declarations,
    })
}

#[cfg(test)]
mod tests {
    use super::{ATTRIBUTE, Declaration, POTION, SOUND, STATISTIC, declare};
    use crate::runtime::{RunLimits, Runtime};
    use crate::test_guest::{guest, text};

    fn statistic(name: &str) -> (u32, Vec<u8>) {
        (STATISTIC, [text(name), vec![0, 0, 0, 3]].concat())
    }

    fn attribute(name: &str, default: f64) -> (u32, Vec<u8>) {
        let mut data = text(name);
        for value in [default, 0.0, 8.0] {
            data.extend(value.to_be_bytes());
        }
        data.push(1);
        (ATTRIBUTE, data)
    }

    fn declared(id: &str, things: &[(u32, Vec<u8>)]) -> Result<Vec<Declaration>, String> {
        let runtime = Runtime::new(RunLimits::default()).unwrap();
        let running = runtime.start_component(id, &guest(things, "")).unwrap();
        declare(running)
            .map(|declared| declared.declarations)
            .map_err(|error| error.to_string())
    }

    #[test]
    fn a_name_belongs_to_one_mod_and_is_used_once() {
        let potion = [
            text("kit:rush"),
            vec![0, 1, 2, 3, 0, 0, 0, 1],
            text("minecraft:speed"),
            vec![0, 0, 0, 20, 1],
        ]
        .concat();
        // The same name for another kind of thing is fine.
        let things = [
            statistic("kit:rush"),
            attribute("kit:rush", 1.0),
            (POTION, potion),
        ];
        let found = declared("kit", &things).unwrap();
        assert_eq!(found.len(), 3);
        assert!(
            matches!(&found[2], Declaration::Potion { color: 0x01_02_03, effects, .. }
            if effects[0].effect == "minecraft:speed" && effects[0].ticks == 20)
        );

        let twice = [statistic("kit:a"), statistic("kit:a")];
        assert_eq!(
            declared("kit", &twice).unwrap_err(),
            "kit declares the statistic kit:a twice"
        );
        let other = declared("lamps", &[statistic("kit:a")]).unwrap_err();
        assert!(other.contains("have to start with lamps:"), "{other}");
    }

    #[test]
    fn bad_values_and_unknown_things_are_named() {
        let outside = declared("kit", &[attribute("kit:reach", 9.0)]).unwrap_err();
        assert!(outside.contains("attribute kit:reach, but the default"));
        let endless = [
            text("kit:horn"),
            vec![1],
            f32::INFINITY.to_be_bytes().to_vec(),
        ]
        .concat();
        let endless = declared("kit", &[(SOUND, endless)]).unwrap_err();
        assert!(endless.contains("the range is not possible"));
        let (kind, mut data) = statistic("kit:a");
        data.push(0);
        let longer = declared("kit", &[(kind, data)]).unwrap_err();
        assert!(longer.ends_with("malformed data"), "{longer}");
        let unknown = declared("kit", &[(1024 + 63, text("kit:a"))]).unwrap_err();
        assert!(unknown.ends_with("not supported"), "{unknown}");
    }

    #[test]
    fn a_command_has_clear_forms() {
        use super::{ArgumentKind, Command, CommandPart};
        let argument = |name: &str, kind| CommandPart::Argument {
            name: name.into(),
            kind,
        };
        let problem = |forms: Vec<Vec<CommandPart>>| {
            let command = Command {
                name: "kit:give".into(),
                description: String::new(),
                level: 2,
                forms,
            };
            command.problem()
        };
        let count = argument("count", ArgumentKind::Integer { min: 1, max: 9 });
        let text = argument("why", ArgumentKind::Text);
        assert_eq!(
            problem(vec![vec![], vec![count.clone(), text.clone()]]),
            None
        );
        assert!(problem(Vec::new()).is_some());
        assert!(problem(vec![vec![count.clone()], vec![count.clone()]]).is_some());
        assert!(problem(vec![vec![count.clone(), count.clone()]]).is_some());
        assert!(problem(vec![vec![text, count]]).is_some());
        let wrong = argument("count", ArgumentKind::Integer { min: 9, max: 1 });
        assert!(problem(vec![vec![wrong]]).is_some());
    }
}
