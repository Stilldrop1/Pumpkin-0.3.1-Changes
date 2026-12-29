//! What mods change in the game.
//!
//! This needs permissions, which `mod.toml` lists and the owner of the server gives: `pumpkin:change_world`, `pumpkin:change_entities`, `pumpkin:change_players`,
//! `pumpkin:hold_areas`, `pumpkin:explode` and `pumpkin:run_commands`.
use crate::data::write_text;
use crate::request::path;
use crate::types::{Id, Pos, Stack, State, Text, Vec3};
use crate::{Data, Result, host};
use alloc::string::String;
use alloc::vec::Vec;

const CHANGE: u32 = 96;
const CHANGE_RECIPES: u32 = 97;

/// Changes of one world. All of them happen in the next tick, or none if one is not possible. The
/// log of the server says why then.
///
/// ```no_run
/// use pumpkin_mod_sdk::changes::Changes;
/// use pumpkin_mod_sdk::types::{Id, Pos};
///
/// fn reward(player: Id, lamp: Pos, lit: u16) -> pumpkin_mod_sdk::Result {
///     let mut changes = Changes::new("minecraft:overworld");
///     changes.set_block(lamp, lit).experience(player, 5);
///     changes.send()
/// }
/// ```
#[derive(Clone, Debug)]
pub struct Changes {
    world: String,
    count: u32,
    list: Vec<u8>,
}

impl Changes {
    #[must_use]
    pub fn new(world: &str) -> Self {
        Self {
            world: world.into(),
            count: 0,
            list: Vec::new(),
        }
    }

    /// Asks the server for the changes, up to 1024 of them.
    pub fn send(&self) -> Result {
        let mut request = self.world.bytes();
        self.count.write(&mut request);
        request.extend(&self.list);
        host::call(CHANGE, &request).map(drop)
    }

    fn add(&mut self, kind: u8, write: impl FnOnce(&mut Vec<u8>)) -> &mut Self {
        self.count += 1;
        self.list.push(kind);
        write(&mut self.list);
        self
    }

    pub fn set_block(&mut self, position: Pos, state: State) -> &mut Self {
        self.add(0, |out| (position, state).write(out))
    }

    /// Lets a place shine with up to 15, or more brightly than its block does by itself. This is
    /// saved, and it lasts until another block is there. 0 takes it back.
    pub fn light(&mut self, position: Pos, light: u8) -> &mut Self {
        self.add(37, |out| (position, light).write(out))
    }

    /// The block gets a scheduled tick after `delay` ticks.
    pub fn tick_block(&mut self, position: Pos, delay: u8) -> &mut Self {
        self.add(12, |out| (position, delay).write(out))
    }

    /// Adds an entity, such as `cow`.
    pub fn spawn(&mut self, kind: &str, position: Vec3) -> &mut Self {
        self.add(1, |out| {
            write_text(kind, out);
            position.write(out);
        })
    }

    pub fn play(&mut self, sound: &Sound<'_>) -> &mut Self {
        self.add(2, |out| {
            write_text(sound.name, out);
            write_text(sound.category, out);
            (sound.position, sound.volume, sound.pitch).write(out);
            write_all(sound.players, out);
        })
    }

    pub fn particles(&mut self, particles: &Particles<'_>) -> &mut Self {
        self.add(35, |out| {
            write_text(particles.name, out);
            (particles.position, particles.count).write(out);
            let (x, y, z) = particles.spread;
            (x, y, z).write(out);
            (particles.speed, particles.far).write(out);
            (particles.color, particles.size, particles.ticks).write(out);
        })
    }

    /// Hurts an entity. The kind is the name of a damage type, such as `player_attack`.
    pub fn damage(
        &mut self,
        target: Id,
        amount: f32,
        kind: &str,
        attacker: Option<Id>,
    ) -> &mut Self {
        self.add(3, |out| {
            (target, amount).write(out);
            write_text(kind, out);
            attacker.write(out);
        })
    }

    /// Tells a mob what to do. Goals of its own that it still has can decide something else later,
    /// so take those away in its description.
    pub fn order(&mut self, mob: Id, order: Order) -> &mut Self {
        self.add(36, |out| {
            mob.write(out);
            match order {
                Order::Walk(place, speed) => (0u8, place, speed).write(out),
                Order::Look(place) => (1u8, place).write(out),
                Order::Fight(target) => (2u8, target).write(out),
                Order::Stand => 3u8.write(out),
                Order::Leave => 4u8.write(out),
            }
        })
    }

    /// Lets clients play an animation of the client half of this mod, such as `kit:wave`, for an
    /// entity. The speed is usually 1. Without a name the ones that play now stop.
    pub fn animate(&mut self, entity: Id, name: Option<&str>, speed: f32) -> &mut Self {
        self.add(39, |out| {
            (entity, name.map(String::from), speed).write(out);
        })
    }

    /// Like [`Self::animate`], but it plays again and again, also for players who come later. It
    /// ends with another one that repeats, or with `animate` without a name. The server does not
    /// save it.
    pub fn repeat_animation(&mut self, entity: Id, name: &str, speed: f32) -> &mut Self {
        self.add(40, |out| {
            (entity, Some(String::from(name)), speed).write(out);
        })
    }

    pub fn heal(&mut self, target: Id, amount: f32) -> &mut Self {
        self.add(4, |out| (target, amount).write(out))
    }

    /// Moves an entity. It keeps looking the same way without `look`, which is the yaw and pitch.
    pub fn teleport(&mut self, target: Id, position: Vec3, look: Option<(f32, f32)>) -> &mut Self {
        self.add(5, |out| {
            (target, position).write(out);
            (look.map(|(yaw, _)| yaw), look.map(|(_, pitch)| pitch)).write(out);
        })
    }

    /// Sets how fast the day of this world goes. With 0.5, it takes twice as long. The server keeps
    /// it after a restart, and all clients move the sun with it.
    pub fn clock_rate(&mut self, rate: f32) -> &mut Self {
        self.add(30, |out| rate.write(out))
    }

    /// Holds an entity still for some ticks: it does not move, act or age. With 0 it goes on. This
    /// is not for players.
    pub fn freeze(&mut self, target: Id, ticks: i32) -> &mut Self {
        self.add(29, |out| (target, ticks).write(out))
    }

    /// Adds to the movement of an entity.
    pub fn push(&mut self, target: Id, movement: Vec3) -> &mut Self {
        self.add(6, |out| (target, movement).write(out))
    }

    pub fn give_effect(&mut self, target: Id, effect: &NewEffect<'_>) -> &mut Self {
        self.add(22, |out| {
            target.write(out);
            write_text(effect.name, out);
            (effect.ticks, effect.amplifier).write(out);
            (effect.ambient, effect.particles, effect.icon).write(out);
        })
    }

    /// Makes something happen that sculk sensors and wardens can hear, such as `step`. A mod can have
    /// game events of its own: put a file in the folder `game_event` of its data, such as
    /// `{"like": "step", "vibration_frequency": 7}`. `source` is the entity that made it.
    pub fn game_event(&mut self, name: &str, position: Vec3, source: Option<Id>) -> &mut Self {
        self.add(33, |out| {
            write_text(name, out);
            (position, source).write(out);
        })
    }

    pub fn take_effect(&mut self, target: Id, name: &str) -> &mut Self {
        self.add(23, |out| {
            target.write(out);
            write_text(name, out);
        })
    }

    /// Says whether a mob stays when no player is near, like one with a name tag.
    pub fn keep_mob(&mut self, target: Id, stays: bool) -> &mut Self {
        self.add(26, |out| (target, stays).write(out))
    }

    /// Gives a player experience points, or takes them away.
    pub fn experience(&mut self, player: Id, points: i32) -> &mut Self {
        self.add(7, |out| (player, points).write(out))
    }

    /// Lets a player respawn next to a block from now on. The block has to be in the tag
    /// `pumpkin:respawn_places` now and at the time of the respawn.
    pub fn respawn_place(&mut self, player: Id, position: Pos) -> &mut Self {
        self.add(31, |out| (player, position).write(out))
    }

    /// Lets a player lie down on a block in the tag `pumpkin:sleeping_places`. The player gets up
    /// when the block is gone. Whether it is dark enough is for you to check.
    pub fn sleep(&mut self, player: Id, position: Pos) -> &mut Self {
        self.add(32, |out| (player, position).write(out))
    }

    /// Meets the criteria of advancements that have this trigger, such as `lamps:lit`. `fields` is a
    /// JSON object, which needs all conditions of the criterion with the same values.
    pub fn trigger(&mut self, player: Id, name: &str, fields: &str) -> &mut Self {
        self.add(27, |out| {
            player.write(out);
            write_text(name, out);
            write_text(fields, out);
        })
    }

    /// Meets a criterion of an advancement with a name such as `minecraft:story/root`, or all of
    /// its criteria.
    pub fn grant(&mut self, player: Id, name: &str, criterion: Option<&str>) -> &mut Self {
        self.add(28, |out| {
            player.write(out);
            write_text(name, out);
            criterion.is_some().write(out);
            if let Some(criterion) = criterion {
                write_text(criterion, out);
            }
        })
    }

    /// Gives a player levels, or takes them away.
    pub fn levels(&mut self, player: Id, levels: i32) -> &mut Self {
        self.add(8, |out| (player, levels).write(out))
    }

    /// The name of a player in the list, or the usual one again.
    pub fn list_name(&mut self, player: Id, name: Option<Text>) -> &mut Self {
        self.add(9, |out| (player, name).write(out))
    }

    /// The texts above and below the list, as this player sees them.
    pub fn list_texts(&mut self, player: Id, above: Text, below: Text) -> &mut Self {
        self.add(10, |out| (player, above, below).write(out))
    }

    pub fn kick(&mut self, player: Id, reason: Text) -> &mut Self {
        self.add(11, |out| (player, reason).write(out))
    }

    /// Sends data to the half of this mod on a client. The channel has to be one of this mod.
    pub fn message(&mut self, player: Id, channel: &str, data: &impl Data) -> &mut Self {
        self.add(13, |out| {
            player.write(out);
            write_text(channel, out);
            data.bytes().write(out);
        })
    }

    /// Shows a boss bar, or changes the one that has this name.
    pub fn show_bar(&mut self, bar: &Bar<'_>) -> &mut Self {
        self.add(14, |out| {
            write_text(bar.name, out);
            (bar.title.clone(), bar.health).write(out);
            (bar.color as u8, bar.notches as u8).write(out);
            let flags = [bar.dark_sky, bar.boss_music, bar.fog];
            let flags = flags.iter().rev();
            flags
                .fold(0, |bits, flag| bits << 1 | u8::from(*flag))
                .write(out);
            write_all(bar.players, out);
            bar.owner.write(out);
        })
    }

    pub fn hide_bar(&mut self, name: &str) -> &mut Self {
        self.add(15, |out| write_text(name, out))
    }

    /// Opens a menu. [`hook::MenuHook`](crate::hook::MenuHook) tells what the player does with it.
    pub fn open_menu(&mut self, player: Id, menu: &Menu<'_>) -> &mut Self {
        self.add(16, |out| {
            write_text(path(menu.name), out);
            (player, menu.title.clone(), menu.rows).write(out);
            write_all(menu.items, out);
            (menu.takes, menu.puts).write(out);
            menu.owner.write(out);
        })
    }

    /// Keeps the chunks around a place loaded, for some ticks or until it is let go. The radius is
    /// in chunks and can be up to 15.
    pub fn hold_area(
        &mut self,
        name: &str,
        middle: Pos,
        radius: u8,
        ticks: Option<u32>,
    ) -> &mut Self {
        self.add(17, |out| {
            write_text(name, out);
            (middle, radius, ticks).write(out);
        })
    }

    pub fn release_area(&mut self, name: &str) -> &mut Self {
        self.add(18, |out| write_text(name, out))
    }

    pub fn explode(
        &mut self,
        position: Vec3,
        power: f32,
        breaks_blocks: bool,
        source: Option<Id>,
    ) -> &mut Self {
        self.add(19, |out| {
            (position, power, breaks_blocks).write(out);
            source.write(out);
        })
    }

    /// Drops what a loot table gives, for a tool and an entity if they matter.
    pub fn drop_loot(
        &mut self,
        table: &str,
        position: Vec3,
        tool: Option<Stack>,
        luck: f32,
        entity: Option<Id>,
    ) -> &mut Self {
        self.add(20, |out| {
            write_text(table, out);
            (position, tool).write(out);
            (luck, entity).write(out);
        })
    }

    /// Runs a command at a place, with the rights of a data pack function. Commands of plugins work
    /// too, so this is how a mod calls a plugin.
    pub fn command(&mut self, command: &str, position: Vec3) -> &mut Self {
        self.add(38, |out| {
            write_text(command, out);
            position.write(out);
        })
    }

    /// Places something of the world generation, such as a tree.
    pub fn place_feature(&mut self, name: &str, position: Pos) -> &mut Self {
        self.add(21, |out| {
            write_text(name, out);
            position.write(out);
        })
    }
}

fn write_all<T: Data>(values: &[T], out: &mut Vec<u8>) {
    (values.len() as u32).write(out);
    for value in values {
        value.write(out);
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Sound<'a> {
    /// Such as `block.bell.use`.
    pub name: &'a str,
    /// What players can make quieter, such as `blocks`.
    pub category: &'a str,
    pub position: Vec3,
    pub volume: f32,
    pub pitch: f32,
    /// Who hears it. Everyone near it if this is empty.
    pub players: &'a [Id],
}

impl<'a> Sound<'a> {
    #[must_use]
    pub const fn new(name: &'a str, position: Vec3) -> Self {
        Self {
            name,
            category: "blocks",
            position,
            volume: 1.0,
            pitch: 1.0,
            players: &[],
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct NewEffect<'a> {
    /// Such as `minecraft:speed`.
    pub name: &'a str,
    /// -1 if it does not end.
    pub ticks: i32,
    /// 0 is level one.
    pub amplifier: u8,
    pub ambient: bool,
    pub particles: bool,
    pub icon: bool,
}

impl<'a> NewEffect<'a> {
    #[must_use]
    pub const fn new(name: &'a str, ticks: i32, amplifier: u8) -> Self {
        Self {
            name,
            ticks,
            amplifier,
            ambient: false,
            particles: true,
            icon: true,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum BarColor {
    Pink,
    Blue,
    Red,
    Green,
    Yellow,
    Purple,
    White,
}

/// In how many parts a boss bar is divided.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Notches {
    None,
    Six,
    Ten,
    Twelve,
    Twenty,
}

#[derive(Clone, Copy, Debug)]
pub struct Bar<'a> {
    pub name: &'a str,
    pub title: &'a Text,
    /// From 0 to 1.
    pub health: f32,
    pub color: BarColor,
    pub notches: Notches,
    pub dark_sky: bool,
    pub boss_music: bool,
    pub fog: bool,
    pub players: &'a [Id],
    /// The bar goes away with this entity.
    pub owner: Option<Id>,
}

/// A menu that looks like a chest.
#[derive(Clone, Copy, Debug)]
pub struct Menu<'a> {
    /// The hooks get this name, so it starts with the id of the mod.
    pub name: &'a str,
    pub title: &'a Text,
    /// From 1 to 6.
    pub rows: u8,
    pub items: &'a [Stack],
    /// Whether players can take items out.
    pub takes: bool,
    /// Whether players can put items in.
    pub puts: bool,
    /// The menu closes with this entity.
    pub owner: Option<Id>,
}

/// Adds recipes, which are given as the JSON of a file in a data pack, or removes them. All of
/// them change at once, or none.
pub fn recipes(changes: &[(&str, Option<&str>)]) -> Result {
    let mut request = Vec::new();
    (changes.len() as u32).write(&mut request);
    for (id, recipe) in changes {
        write_text(id, &mut request);
        recipe.is_some().write(&mut request);
        if let Some(recipe) = recipe {
            write_text(recipe, &mut request);
        }
    }
    host::call(CHANGE_RECIPES, &request).map(drop)
}

/// Particles for [`Changes::particles`].
#[derive(Clone, Copy, Debug)]
pub struct Particles<'a> {
    /// One of vanilla such as `flame`, or one of this mod such as `lamps:spark`. Only the client
    /// half of the mod knows how its own ones look.
    pub name: &'a str,
    pub position: Vec3,
    /// Up to 1024. With 0 there is one that moves by `spread` times `speed`.
    pub count: i32,
    /// How far they are from the position, to each side.
    pub spread: (f32, f32, f32),
    pub speed: f32,
    /// Players see them from up to 512 blocks and not only from 32.
    pub far: bool,
    /// As `0xAARRGGBB`. Those of vanilla only take it if they come in colors, such as `dust`.
    pub color: Option<i32>,
    /// Up to 16. Those of vanilla only take it if they come in sizes, such as `dust`.
    pub size: Option<f32>,
    /// How long they last, up to 1200. Those of vanilla do not take it.
    pub ticks: Option<i32>,
}

impl<'a> Particles<'a> {
    /// One particle that stays where it is.
    #[must_use]
    pub const fn new(name: &'a str, position: Vec3) -> Self {
        Self {
            name,
            position,
            count: 1,
            spread: (0.0, 0.0, 0.0),
            speed: 0.0,
            far: false,
            color: None,
            size: None,
            ticks: None,
        }
    }
}

/// What a mob can be told with [`Changes::order`].
#[derive(Clone, Copy, Debug)]
pub enum Order {
    /// Walks to a place. A speed of 1 is its usual one.
    Walk(Vec3, f64),
    Look(Vec3),
    /// Has this entity as its target, or none. It needs a goal that attacks, such as those of a
    /// zombie. [`Changes::damage`] with the mob as the attacker is a single hit.
    Fight(Option<Id>),
    /// Stops to walk.
    Stand,
    /// Goes away without a trace.
    Leave,
}
