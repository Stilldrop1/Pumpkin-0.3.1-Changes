//! What blocks, entities and items hold: items, fluids, power and the like.
//!
//! Without a side, everything in a thing is meant. Moving something of another mod or of the game
//! needs a permission like the ones for [`changes`](crate::changes).
use crate::data::write_text;
use crate::request::{Request, path};
use crate::types::{Id, Pos, Stack, Text};
use crate::{Data, Input, Result, Status};
use alloc::string::String;
use alloc::vec::Vec;

const READ_STORES: u32 = 74;
const MOVE: u32 = 98;
const CHANGE: u32 = 96;
const OPEN_STORES: u8 = 24;
const OPEN_MOB: u8 = 34;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Side {
    Down,
    Up,
    North,
    South,
    West,
    East,
}

const NO_SIDE: u8 = 6;

/// A thing that holds something. The first part is the world.
#[derive(Clone, Copy, Debug)]
pub enum Holder<'a> {
    Block(&'a str, Pos, Option<Side>),
    Entity(&'a str, Id, Option<Side>),
    /// The item in a slot of an earlier holder of the same list, such as a bucket in a chest. The
    /// store is its name, if that matters.
    Item {
        holder: u32,
        store: Option<&'a str>,
        slot: u32,
    },
}

impl Holder<'_> {
    fn write(&self, out: &mut Vec<u8>) {
        let side = |side: Option<Side>| side.map_or(NO_SIDE, |side| side as u8);
        match *self {
            Self::Block(world, position, from) => {
                out.push(0);
                write_text(world, out);
                (position, side(from)).write(out);
            }
            Self::Entity(world, id, from) => {
                out.push(1);
                write_text(world, out);
                (id, side(from)).write(out);
            }
            Self::Item {
                holder,
                store,
                slot,
            } => {
                out.push(2);
                holder.write(out);
                write_optional(store, out);
                slot.write(out);
            }
        }
    }
}

fn write_optional(text: Option<&str>, out: &mut Vec<u8>) {
    text.is_some().write(out);
    if let Some(text) = text {
        write_text(text, out);
    }
}

fn write_holders(holders: &[Holder<'_>], out: &mut Vec<u8>) {
    (holders.len() as u32).write(out);
    for holder in holders {
        holder.write(out);
    }
}

/// What a store holds right now.
#[derive(Clone, Debug)]
pub enum Contents {
    Items(Vec<Stack>),
    Amount {
        /// What it is counted in, such as `pumpkin:fluid`.
        unit: String,
        capacity: u64,
        /// What is in it, such as `minecraft:water`.
        content: String,
        amount: u64,
    },
}

impl Data for Contents {
    fn write(&self, out: &mut Vec<u8>) {
        match self {
            Self::Items(stacks) => {
                out.push(0);
                stacks.write(out);
            }
            Self::Amount {
                unit,
                capacity,
                content,
                amount,
            } => {
                out.push(1);
                (unit.clone(), *capacity).write(out);
                (content.clone(), *amount).write(out);
            }
        }
    }
    fn read(input: &mut Input<'_>) -> Result<Self> {
        match input.read::<u8>()? {
            0 => input.read().map(Self::Items),
            1 => Ok(Self::Amount {
                unit: input.read()?,
                capacity: input.read()?,
                content: input.read()?,
                amount: input.read()?,
            }),
            _ => Err(Status::Malformed),
        }
    }
}

/// The stores of each holder with their names.
pub fn read(holders: &[Holder<'_>]) -> Result<Vec<Vec<(String, Contents)>>> {
    let mut request = Vec::new();
    write_holders(holders, &mut request);
    Vec::from_bytes(&crate::host::call(READ_STORES, &request)?)
}

/// Where something comes from or goes to.
#[derive(Clone, Copy, Debug)]
pub struct Spot<'a> {
    /// The place in the list of holders.
    pub holder: u32,
    /// Every store that fits is used without this.
    pub store: Option<&'a str>,
    pub slot: Option<u32>,
}

impl Spot<'_> {
    /// Any store of a holder.
    #[must_use]
    pub const fn any(holder: u32) -> Self {
        Self {
            holder,
            store: None,
            slot: None,
        }
    }

    fn write(spot: Option<&Self>, out: &mut Vec<u8>) {
        spot.is_some().write(out);
        if let Some(spot) = spot {
            spot.holder.write(out);
            write_optional(spot.store, out);
            spot.slot.write(out);
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub enum Goods<'a> {
    /// Items like this one. Its count does not matter.
    Item(&'a Stack),
    /// Something that is counted in this unit.
    Content { unit: &'a str, content: &'a str },
}

#[derive(Clone, Copy, Debug)]
pub struct Step<'a> {
    /// The mod makes the things if there is nothing here.
    pub from: Option<Spot<'a>>,
    /// The things are used up if there is nothing here.
    pub to: Option<Spot<'a>>,
    pub goods: Goods<'a>,
    pub amount: u64,
    /// Whether nothing at all happens if less can be moved.
    pub exact: bool,
}

/// Does all of the steps in this order and returns how much each moved. Nothing comes back, and
/// nothing changes, if one of them could not be done.
pub fn transfer(holders: &[Holder<'_>], steps: &[Step<'_>]) -> Result<Option<Vec<u64>>> {
    run(holders, steps, true)
}

/// What [`transfer`] would do. Nothing changes.
pub fn try_transfer(holders: &[Holder<'_>], steps: &[Step<'_>]) -> Result<Option<Vec<u64>>> {
    run(holders, steps, false)
}

fn run(holders: &[Holder<'_>], steps: &[Step<'_>], really: bool) -> Result<Option<Vec<u64>>> {
    let mut request = Vec::new();
    write_holders(holders, &mut request);
    (steps.len() as u32).write(&mut request);
    for step in steps {
        Spot::write(step.from.as_ref(), &mut request);
        Spot::write(step.to.as_ref(), &mut request);
        match step.goods {
            Goods::Item(item) => {
                true.write(&mut request);
                item.write(&mut request);
            }
            Goods::Content { unit, content } => {
                false.write(&mut request);
                write_text(unit, &mut request);
                write_text(content, &mut request);
            }
        }
        (step.amount, step.exact).write(&mut request);
    }
    really.write(&mut request);
    Option::from_bytes(&crate::host::call(MOVE, &request)?)
}

/// What a screen for stores belongs to.
#[derive(Clone, Copy, Debug)]
pub enum Owner {
    Block(Pos),
    /// The item in this slot of the player.
    Slot(u32),
    /// A mob of a mod.
    Mob(Id),
}

/// A screen that shows the stores of a block, a mob or an item. Everyone who opens it sees the same.
#[derive(Clone, Copy, Debug)]
pub struct Screen<'a> {
    /// The hooks get this name, so it starts with the id of the mod.
    pub name: &'a str,
    pub title: &'a Text,
    pub owner: Owner,
    /// The window of the game that it looks like, such as `generic_9x3` or `furnace`.
    pub window: &'a str,
    /// For each slot of the window a store, the slot in it, and whether players can put items there.
    pub slots: &'a [(&'a str, u32, bool)],
    /// For each number that the window shows a store and what means full, such as the arrow of a
    /// furnace.
    pub bars: &'a [(&'a str, u16)],
}

/// Shows a screen to a player in the next tick.
pub fn open(world: &str, player: Id, screen: &Screen<'_>) -> Result {
    let mut list = Vec::new();
    write_text(path(screen.name), &mut list);
    player.write(&mut list);
    screen.title.write(&mut list);
    match screen.owner {
        Owner::Block(position) => (true, position).write(&mut list),
        Owner::Slot(slot) => (false, slot).write(&mut list),
        Owner::Mob(id) => id.write(&mut list),
    }
    write_text(screen.window, &mut list);
    (screen.slots.len() as u32).write(&mut list);
    for (store, slot, puts) in screen.slots {
        write_text(store, &mut list);
        (*slot, *puts).write(&mut list);
    }
    (screen.bars.len() as u32).write(&mut list);
    for (store, full) in screen.bars {
        write_text(store, &mut list);
        full.write(&mut list);
    }
    let kind = match screen.owner {
        Owner::Block(_) | Owner::Slot(_) => OPEN_STORES,
        Owner::Mob(_) => OPEN_MOB,
    };
    let request = Request::default().text(world).with(&(1u32, kind));
    request.raw(&list).call(CHANGE).map(drop)
}
