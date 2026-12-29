//! Data that is saved with a world, a chunk, a block entity or an entity. Each name has to be
//! declared with [`declare::data`](crate::declare::data).
use crate::request::{Request, path};
use crate::types::{Id, Pos};
use crate::{Data, Input, Result};
use alloc::vec::Vec;

const READ: u32 = 160;
const WRITE: u32 = 161;

/// What the data belongs to. The first part is the world.
#[derive(Clone, Copy, Debug)]
pub enum Place<'a> {
    World(&'a str),
    /// The numbers of a chunk, which are the ones of its blocks divided by 16.
    Chunk(&'a str, i32, i32),
    /// Only blocks with a block entity can save something.
    Block(&'a str, Pos),
    Entity(&'a str, Id),
}

impl Place<'_> {
    fn request(self) -> Request {
        let start = |kind: u8, world| Request::default().with(&kind).text(world);
        match self {
            Self::World(world) => start(0, world),
            Self::Chunk(world, x, z) => start(1, world).with(&(x, z)),
            Self::Block(world, position) => start(2, world).with(&position),
            Self::Entity(world, id) => start(3, world).with(&id),
        }
    }
}

/// What this mod saved, if it saved something. Use [`read_old`] if the shape changed since the
/// first version.
pub fn read<T: Data>(place: Place<'_>, name: &str) -> Result<Option<T>> {
    let found = read_old(place, name)?;
    found.map(|(_, data)| T::from_bytes(&data)).transpose()
}

/// What this mod saved and the version it had then.
pub fn read_old(place: Place<'_>, name: &str) -> Result<Option<(i32, Vec<u8>)>> {
    let found = place.request().text(path(name)).call(READ)?;
    let mut found = Input::new(&found);
    if !found.read::<bool>()? {
        return Ok(None);
    }
    Ok(Some((found.read()?, found.rest().to_vec())))
}

/// Saves something, up to 64 KiB. The data has to have the shape that was declared.
pub fn write(place: Place<'_>, name: &str, data: &impl Data) -> Result {
    let request = place.request().text(path(name)).with(&true);
    request.with(data).call(WRITE).map(drop)
}

pub fn remove(place: Place<'_>, name: &str) -> Result {
    let request = place.request().text(path(name)).with(&false);
    request.call(WRITE).map(drop)
}
