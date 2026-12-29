//! Things to do later. The world remembers them, so they also run after a restart.
use crate::request::Request;
use crate::{Data, Result, host};

const PLAN: u32 = 128;
const DROP: u32 = 129;

/// Runs [`Mod::on_task`](crate::Mod::on_task) after `delay` ticks. A task that was planned with
/// this name before is replaced.
pub fn once(name: &str, delay: u32, data: &impl Data) -> Result {
    plan(name, delay, 0, data)
}

/// Like [`once`], and then again and again after `every` ticks. What was missed while the server
/// was off runs once.
pub fn repeat(name: &str, delay: u32, every: u32, data: &impl Data) -> Result {
    plan(name, delay, every.max(1), data)
}

fn plan(name: &str, delay: u32, every: u32, data: &impl Data) -> Result {
    let request = Request::default().text(name).with(&(delay, every));
    request.with(data).call(PLAN).map(drop)
}

/// Forgets a task. Fails with [`Status::InvalidTarget`](crate::Status::InvalidTarget) if there is
/// none with this name.
pub fn cancel(name: &str) -> Result {
    host::call(DROP, name.as_bytes()).map(drop)
}
