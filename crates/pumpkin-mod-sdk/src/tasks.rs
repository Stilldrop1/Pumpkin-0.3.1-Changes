//! Things to do later. The world remembers them, so they also run after a restart.
use crate::request::Request;
use crate::types::Id;
use crate::{Data, Result, host};

const PLAN: u32 = 128;
const DROP: u32 = 129;
const PLAN_FOR: u32 = 130;
const DROP_FOR: u32 = 131;

/// Runs [`Mod::on_task`](crate::Mod::on_task) after `delay` ticks. A task that was planned with
/// this name before is replaced.
pub fn once(name: &str, delay: u32, data: &impl Data) -> Result {
    plan(None, name, delay, 0, data)
}

/// Like [`once`], and then again and again after `every` ticks. What was missed while the server
/// was off runs once.
pub fn repeat(name: &str, delay: u32, every: u32, data: &impl Data) -> Result {
    plan(None, name, delay, every.max(1), data)
}

/// Like [`once`], for an entity or a player.
///
/// Each of them can have a task with the same name. The task waits while the entity is not loaded or the player is away. It is forgotten when the entity
/// dies or is removed, but not when a player dies. `data` has to say which entity it is, if that
/// matters.
pub fn once_for(entity: Id, name: &str, delay: u32, data: &impl Data) -> Result {
    plan(Some(entity), name, delay, 0, data)
}

/// Like [`once_for`], and then again and again after `every` ticks.
pub fn repeat_for(entity: Id, name: &str, delay: u32, every: u32, data: &impl Data) -> Result {
    plan(Some(entity), name, delay, every.max(1), data)
}

fn plan(entity: Option<Id>, name: &str, delay: u32, every: u32, data: &impl Data) -> Result {
    let request = Request::default();
    let (request, operation) = match entity {
        Some(entity) => (request.with(&entity), PLAN_FOR),
        None => (request, PLAN),
    };
    let request = request.text(name).with(&(delay, every));
    request.with(data).call(operation).map(drop)
}

/// Forgets a task. Fails with [`Status::InvalidTarget`](crate::Status::InvalidTarget) if there is
/// none with this name.
pub fn cancel(name: &str) -> Result {
    host::call(DROP, name.as_bytes()).map(drop)
}

/// Like [`cancel`], for a task of an entity or a player.
pub fn cancel_for(entity: Id, name: &str) -> Result {
    let request = [&entity.0[..], name.as_bytes()].concat();
    host::call(DROP_FOR, &request).map(drop)
}
