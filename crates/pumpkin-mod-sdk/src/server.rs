//! What mods can ask about the game while they run. A world is given by its name, such as
//! `minecraft:overworld`.
use crate::request::Request;
use crate::types::{Id, Pos, Stack, State, Vec3};
use crate::{Result, record};
use alloc::string::String;
use alloc::vec::Vec;

const READ_ENTITY: u32 = 64;
const READ_BLOCK: u32 = 65;
const FIND_BLOCKS: u32 = 66;
const LOOK_AT: u32 = 67;
const PLAYER_NAME: u32 = 68;
const FIND_STATE: u32 = 69;
const DESCRIBE_STATE: u32 = 70;
const READ_DATA_MAP: u32 = 71;
const FIND_RECIPES: u32 = 72;
const MATCH_RECIPES: u32 = 73;

record! {
    /// How an entity is right now.
    pub struct Entity {
        /// Such as `cow`.
        pub kind: String,
        pub position: Vec3,
        pub yaw: f32,
        pub pitch: f32,
        pub movement: Vec3,
        pub in_water: bool,
        pub in_lava: bool,
        /// Only for things that live.
        pub living: Option<Living>,
    }

    pub struct Living {
        pub health: f32,
        pub max_health: f32,
        pub effects: Vec<ActiveEffect>,
        /// What it has in the main hand and the other one, and on the feet, legs, chest and head.
        pub gear: Vec<Stack>,
    }

    pub struct ActiveEffect {
        pub name: String,
        /// -1 if it does not end.
        pub ticks: i32,
        /// 0 is level one.
        pub amplifier: u8,
    }

    /// The place on a block that something looks at.
    pub struct Target {
        pub block: Pos,
        /// `Down`, `Up`, `North`, `South`, `West` or `East`.
        pub side: String,
        pub place: Vec3,
    }

    pub struct Recipe {
        pub id: String,
        pub kind: String,
        pub group: Option<String>,
        /// The items that fit each place. A tag starts with `#`.
        pub ingredients: Vec<Vec<String>>,
        pub result: Option<Stack>,
    }

    /// A recipe that fits the items and fluids of a machine.
    ///
    /// Give the steps for all of it to one `stores::transfer`, so that nothing is lost if a part is
    /// not there anymore.
    pub struct FluidMatch {
        pub id: String,
        /// The JSON of the recipe.
        pub file: String,
        pub result: Stack,
        /// The names of the fluids to take, and how much of each.
        pub fluids: Vec<(String, u64)>,
        pub made_fluids: Vec<(String, u64)>,
    }

    /// A recipe that fits the items of a grid.
    pub struct Match {
        pub id: String,
        /// The JSON of the recipe.
        pub file: String,
        pub result: Stack,
    }
}

pub fn entity(world: &str, id: Id) -> Result<Entity> {
    Request::default().text(world).with(&id).ask(READ_ENTITY)
}

/// Fails with [`Status::Unloaded`](crate::Status::Unloaded) if the chunk is not there.
pub fn block(world: &str, position: Pos) -> Result<State> {
    let request = Request::default().text(world).with(&position);
    request.ask(READ_BLOCK)
}

/// The nearest blocks of a kind, at most `most` of them. The distance can be up to 32 blocks and
/// `most` up to 1024.
pub fn find_blocks(
    world: &str,
    middle: Pos,
    distance: u32,
    block: &str,
    most: u32,
) -> Result<Vec<Pos>> {
    let request = Request::default().text(world).with(&(middle, distance));
    request.text(block).with(&most).ask(FIND_BLOCKS)
}

/// The block that an entity looks at, up to 128 blocks away.
pub fn looks_at(world: &str, entity: Id, distance: f64) -> Result<Option<Target>> {
    let request = Request::default().text(world).with(&(entity, distance));
    request.ask(LOOK_AT)
}

/// The last name that this server knows, also of a player that is not here.
pub fn player_name(player: Id) -> Result<Option<String>> {
    Request::default().with(&player).ask(PLAYER_NAME)
}

/// The state of a block with these properties. The others have their usual values.
pub fn state(block: &str, properties: &[(&str, &str)]) -> Result<State> {
    let mut request = Request::default().text(block);
    request = request.with(&(properties.len() as u32));
    for (key, value) in properties {
        request = request.text(key).text(value);
    }
    request.ask(FIND_STATE)
}

/// The block of a state and all its properties.
pub fn describe(state: State) -> Result<(String, Vec<(String, String)>)> {
    Request::default().with(&state).ask(DESCRIBE_STATE)
}

/// The JSON that a data map has for an entry of a registry.
pub fn data_map(registry: &str, map: &str, entry: &str) -> Result<Option<String>> {
    let request = Request::default().text(registry).text(map).text(entry);
    request.ask(READ_DATA_MAP)
}

/// What recipes have to be like. What is not set does not matter.
#[derive(Clone, Copy, Debug, Default)]
pub struct Wanted<'a> {
    pub id: Option<&'a str>,
    /// The item that they make.
    pub makes: Option<&'a str>,
    /// An item that they use.
    pub uses: Option<&'a str>,
}

pub fn recipes(wanted: Wanted<'_>) -> Result<Vec<Recipe>> {
    let mut request = Request::default();
    for part in [wanted.id, wanted.makes, wanted.uses] {
        request = request.with(&part.is_some());
        if let Some(part) = part {
            request = request.text(part);
        }
    }
    request.ask(FIND_RECIPES)
}

/// The recipes of a type that a mod added which fit these items, the one to use first. The items
/// are given row by row.
///
/// If an ingredient has a `test` or the recipe is `computed`, the mod has to do that itself.
pub fn match_recipes(kind: &str, columns: u32, items: &[Stack]) -> Result<Vec<Match>> {
    let mut request = Request::default().text(kind).with(&columns);
    request = request.with(&(items.len() as u32));
    for item in items {
        request = request.with(item);
    }
    request.ask(MATCH_RECIPES)
}

/// Like `match_recipes`, for recipes with `fluids` and `result_fluids`. `tanks` are the names of
/// the fluids that there are, and how much of each.
pub fn match_fluid_recipes(
    kind: &str,
    columns: u32,
    items: &[Stack],
    tanks: &[(String, u64)],
) -> Result<Vec<FluidMatch>> {
    let mut request = Request::default().text(kind).with(&columns);
    request = request.with(&(items.len() as u32));
    for item in items {
        request = request.with(item);
    }
    request = request.with(&(tanks.len() as u32));
    for tank in tanks {
        request = request.with(tank);
    }
    request.ask(MATCH_RECIPES)
}
