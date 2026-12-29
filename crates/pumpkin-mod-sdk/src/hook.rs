//! What happens to the blocks, items, mobs, effects, menus and channels of a mod.
//!
//! [`Mod::on_hook`](crate::Mod::on_hook) gets the name of the thing, and the data can be read as
//! the kind of hook that fits it. A block, an item, a mob or an effect only has the hooks that are listed
//! in its description.
use crate::types::{Id, Pos, Stack, State, Text, Vec3};
use crate::{Data, Input, Result, Status};
use alloc::string::String;
use alloc::vec::Vec;

/// The place on a block that was clicked, from 0 to 1.
pub type Cursor = (f32, f32, f32);

macro_rules! kinds {
    ($(#[$note:meta])* $kind:ident {
        $($(#[$about:meta])* $name:literal => $hook:ident $({ $($field:ident: $type:ty),* })?,)*
    }) => {
        $(#[$note])*
        #[derive(Clone, Debug)]
        pub enum $kind {
            $($(#[$about])* $hook $({ $($field: $type),* })?,)*
        }

        impl $kind {
            fn read(name: &str, input: &mut Input<'_>) -> Result<Self> {
                Ok(match name {
                    $($name => Self::$hook $({ $($field: input.read::<$type>()?),* })?,)*
                    _ => return Err(Status::Unsupported),
                })
            }
        }
    };
}

kinds! {
    /// What happens to a block. Only `Use` and `UseItem`, with a [`Click`], and `Place` have a
    /// reply.
    BlockEvent {
        /// A player clicks it without using the item.
        "use" => Use { player: Id, side: String, cursor: Cursor },
        /// A player clicks it with an item. The reply can end with the stack that is there now.
        "use_item" => UseItem { player: Id, side: String, cursor: Cursor, stack: Stack },
        /// Reply with the state that is placed.
        "place" => Place { player: Id, side: String },
        /// It was placed where `old` was.
        "placed" => Placed { old: State },
        /// Another block is there now.
        "removed" => Removed,
        /// Something next to it changed.
        "neighbor" => Neighbor { block: String },
        "random_tick" => RandomTick,
        /// The mod planned this with `tick_block`.
        "scheduled_tick" => ScheduledTick,
        /// A player starts to mine it.
        "attack" => Attack { player: Id },
        /// An entity is on top of it.
        "step" => Step { entity: Id },
        /// An entity is inside of it.
        "touch" => Touch { entity: Id },
        "projectile" => Projectile { projectile: Id, place: Vec3 },
        "explode" => Explode,
        /// It came with a structure that is turned. Its state is turned already, and this is the
        /// time to turn the data that the mod saved with it. The rotation is `none`,
        /// `clockwise_90`, `180` or `counterclockwise_90`, and the mirror is `none`, `left_right`
        /// or `front_back`.
        "structure" => Structure { rotation: String, mirror: String },
    }
}

kinds! {
    /// What happens to an item. The ones with a click reply with a [`Click`].
    ItemEvent {
        /// A player clicks with it. The hand is `Right` for the main one and `Left` for the other.
        "use" => Use { hand: String },
        /// A player clicks a block with it, before the block does anything.
        "use_first" => UseFirst { hand: String, block: Pos, side: String, cursor: Cursor },
        /// A player clicked a block with it, and the block did nothing.
        "use_on_block" => UseOnBlock { hand: String, block: Pos, side: String, cursor: Cursor },
        /// A player clicks an entity with it.
        "use_on_entity" => UseOnEntity { entity: Id },
        /// It was thrown and hit something, an entity or a block. The holder is the thrown entity.
        /// There is no reply.
        "landed" => Landed { owner: Option<Id>, entity: Option<Id>, place: Vec3 },
        /// Someone wears it, and not in a hand. This comes in every tick. The slot is such as
        /// `chest`, `body` or `saddle`. The reply can be the stack that is there now.
        "worn" => Worn { slot: String },
        /// It is held in use. There is no reply.
        "use_tick" => UseTick { ticks_left: i32 },
        /// The player let go. There is no reply.
        "release" => Release,
        /// It was used until the end, such as eaten. Reply with the stack that is there now instead
        /// of what is left.
        "finish" => Finish { left: Stack },
        /// A player hits an entity with it. This is a click.
        "hit" => Hit { entity: Id },
        /// This is a click.
        "swing" => Swing { hand: String },
        /// It lies on the ground. This comes once a second. The reply can be the stack that is there
        /// now.
        "ground" => Ground,
        /// It wore out. There is no reply.
        "broken" => Broken,
        /// A player holds or wears it. This comes every tick. The reply can be the stack that is
        /// there now.
        "carried" => Carried,
    }
}

kinds! {
    /// What happens to a mob of the mod. Only `Use` has a reply, which is a [`Click`].
    MobEvent {
        /// It is new in the world, and was not loaded with it.
        "mob_spawned" => Spawned,
        /// This comes every tick, or as often as `every` in the description says.
        "mob_tick" => Tick,
        "mob_hurt" => Hurt { damage_type: String, attacker: Option<Id>, lost_health: f32 },
        "mob_died" => Died { damage_type: String, attacker: Option<Id> },
        /// A player clicks it. The reply can end with the stack that is there now.
        "mob_use" => Use { player: Id, hand: String, stack: Stack },
        /// It wears because a player used it. Reply with how much is left to wear, and the stack if
        /// it changed.
        "wear" => Wear { amount: i32 },
        /// It lies on the ground, and something such as fire destroys it. Reply with a list of the
        /// stacks that stay.
        "destroyed" => Destroyed,
    }
}

kinds! {
    /// What happens to a menu. Only clicks have a reply.
    MenuEvent {
        /// A button of the screen, such as of an enchanting table.
        "menu_button" => Button { button: i32 },
        /// Reply with [`refuse_click`] or [`allow_click`]. The slots of the player come after the ones
        /// of the menu, and -999 is outside. The way is 0 for a click, 1 with shift, 2 for a number
        /// key, 3 to copy, 4 to drop, 5 to drag and 6 for a double click.
        "menu_click" => Click { slot: i16, way: u8, button: u8 },
        "menu_closed" => Closed,
    }
}

#[derive(Clone, Debug)]
pub struct BlockHook {
    pub world: String,
    pub position: Pos,
    pub state: State,
    pub event: BlockEvent,
}

#[derive(Clone, Debug)]
pub struct ItemHook {
    pub world: String,
    /// Who has the item, or the item itself if it lies on the ground.
    pub holder: Id,
    pub stack: Stack,
    pub event: ItemEvent,
}

#[derive(Clone, Debug)]
pub struct MobHook {
    pub world: String,
    pub mob: Id,
    pub event: MobEvent,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EffectEvent {
    Start,
    /// The description says how often this comes.
    Tick,
    RanOut,
    Removed,
    Died,
}

/// None of these has a reply.
#[derive(Clone, Debug)]
pub struct EffectHook {
    pub world: String,
    pub entity: Id,
    /// -1 if it does not end.
    pub ticks: i32,
    /// 0 is level one.
    pub amplifier: u8,
    pub event: EffectEvent,
}

#[derive(Clone, Debug)]
pub struct MenuHook {
    pub world: String,
    pub player: Id,
    /// What the menu holds, without the slots of the player.
    pub items: Vec<Stack>,
    pub event: MenuEvent,
}

/// What the half of the mod on a client sent.
#[derive(Clone, Debug)]
pub struct Message {
    pub world: String,
    pub player: Id,
    pub data: Vec<u8>,
}

/// A player waits to join on a channel with `joining`. Reply with a [`Join`].
#[derive(Clone, Debug)]
pub struct Joining {
    pub player: Id,
    /// Nothing at first, and then what the client answered to the last [`Join::Ask`].
    pub answer: Option<Vec<u8>>,
}

fn finish<T>(input: &Input<'_>, value: T) -> Result<T> {
    (input.left() == 0)
        .then_some(value)
        .ok_or(Status::Malformed)
}

impl BlockHook {
    pub fn read(mut data: Input<'_>) -> Result<Self> {
        let name = data.text()?;
        let hook = Self {
            world: data.read()?,
            position: data.read()?,
            state: data.read()?,
            event: BlockEvent::read(name, &mut data)?,
        };
        finish(&data, hook)
    }
}

impl ItemHook {
    pub fn read(mut data: Input<'_>) -> Result<Self> {
        let name = data.text()?;
        let hook = Self {
            world: data.read()?,
            holder: data.read()?,
            stack: data.read()?,
            event: ItemEvent::read(name, &mut data)?,
        };
        finish(&data, hook)
    }
}

impl MobHook {
    pub fn read(mut data: Input<'_>) -> Result<Self> {
        let name = data.text()?;
        let hook = Self {
            world: data.read()?,
            mob: data.read()?,
            event: MobEvent::read(name, &mut data)?,
        };
        finish(&data, hook)
    }
}

impl EffectHook {
    pub fn read(mut data: Input<'_>) -> Result<Self> {
        let name = data.text()?;
        let hook = Self {
            world: data.read()?,
            entity: data.read()?,
            ticks: data.read()?,
            amplifier: data.read()?,
            event: match (name, data.read::<u8>()?) {
                ("effect_start", _) => EffectEvent::Start,
                ("effect_tick", _) => EffectEvent::Tick,
                ("effect_end", 0) => EffectEvent::Removed,
                ("effect_end", 1) => EffectEvent::RanOut,
                ("effect_end", 2) => EffectEvent::Died,
                _ => return Err(Status::Unsupported),
            },
        };
        finish(&data, hook)
    }
}

impl MenuHook {
    pub fn read(mut data: Input<'_>) -> Result<Self> {
        let name = data.text()?;
        let hook = Self {
            world: data.read()?,
            player: data.read()?,
            items: data.read()?,
            event: MenuEvent::read(name, &mut data)?,
        };
        finish(&data, hook)
    }
}

impl Message {
    pub fn read(mut data: Input<'_>) -> Result<Self> {
        if data.text()? != "message" {
            return Err(Status::Unsupported);
        }
        let message = Self {
            world: data.read()?,
            player: data.read()?,
            data: data.read()?,
        };
        finish(&data, message)
    }
}

impl Joining {
    pub fn read(mut data: Input<'_>) -> Result<Self> {
        if data.text()? != "join" {
            return Err(Status::Unsupported);
        }
        let joining = Self {
            player: data.read()?,
            answer: data.read()?,
        };
        finish(&data, joining)
    }
}

/// What a mod did with a click.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Click {
    /// The game goes on as usual.
    Pass,
    Done,
    /// Nothing else happens.
    Refused,
}

impl Click {
    #[must_use]
    pub fn reply(self) -> Vec<u8> {
        Vec::from([self as u8])
    }

    /// With the stack that the player holds now. Only for clicks with an item.
    #[must_use]
    pub fn reply_with(self, stack: &Stack) -> Vec<u8> {
        let mut reply = self.reply();
        stack.write(&mut reply);
        reply
    }
}

/// The items are new ones for the menu.
#[must_use]
pub fn allow_click(items: Option<&Vec<Stack>>) -> Vec<u8> {
    click_reply(false, items)
}

/// The items are new ones for the menu.
#[must_use]
pub fn refuse_click(items: Option<&Vec<Stack>>) -> Vec<u8> {
    click_reply(true, items)
}

fn click_reply(refused: bool, items: Option<&Vec<Stack>>) -> Vec<u8> {
    let mut reply = refused.bytes();
    if let Some(items) = items {
        items.write(&mut reply);
    }
    reply
}

/// What happens with a player who waits to join.
#[derive(Clone, Debug)]
pub enum Join {
    Allow,
    /// The client is sent this and has to answer.
    Ask(Vec<u8>),
    /// The player sees this reason.
    Refuse(String),
}

impl Join {
    #[must_use]
    pub fn reply(&self) -> Vec<u8> {
        let (first, rest) = match self {
            Self::Allow => return Vec::new(),
            Self::Ask(message) => (0, message.as_slice()),
            Self::Refuse(reason) => (1, reason.as_bytes()),
        };
        [&[first], rest].concat()
    }
}

/// Who used a command, in [`Mod::on_command`](crate::Mod::on_command).
#[derive(Clone, Debug)]
pub struct Sender {
    /// Which of the forms of the command was written.
    pub form: u32,
    pub name: String,
    /// Nothing for the console.
    pub entity: Option<Id>,
    pub world: Option<String>,
    pub position: Vec3,
}

impl Sender {
    /// Reads who it was. The arguments are what comes next in the data.
    pub fn read(data: &mut Input<'_>) -> Result<Self> {
        Ok(Self {
            form: data.read()?,
            name: data.read()?,
            entity: data.read()?,
            world: data.read()?,
            position: data.read()?,
        })
    }
}

/// The reply of a command that worked. The number is what command blocks get.
#[must_use]
pub fn worked(number: i32, text: Option<Text>) -> Vec<u8> {
    (true, number, text).bytes()
}

/// The reply of a command that did not work.
#[must_use]
pub fn failed(text: Text) -> Vec<u8> {
    (false, 0i32, Some(text)).bytes()
}
