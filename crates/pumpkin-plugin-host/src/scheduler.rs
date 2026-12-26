use crate::{HostContext, HostResult};
use pumpkin_macros::api;
use std::sync::{Arc, Weak, atomic::Ordering};

pub const API_SINCE: &str = "0.1.0";

/// Plugin instance that owns scheduled tasks.
pub trait TaskOwner: Send + Sync {
    fn schedule_delayed_task(
        self: Arc<Self>,
        handler_id: u32,
        delay_ticks: u64,
        current_tick: u64,
    ) -> u32;

    fn schedule_repeating_task(
        self: Arc<Self>,
        handler_id: u32,
        delay_ticks: u64,
        period_ticks: u64,
        current_tick: u64,
    ) -> u32;

    fn cancel_task(&self, task_id: u32);

    fn on_saved_task(self: Arc<Self>, plugin: &str, name: String, handler_id: u32);
}

fn require_task_owner(ctx: &HostContext<'_>) -> HostResult<Arc<dyn TaskOwner>> {
    ctx.task_owner
        .as_ref()
        .and_then(Weak::upgrade)
        .ok_or("Plugin not found")
}

/// Schedules a task to be executed once after the specified number of ticks.
///
/// * `handler-id`: The unique ID of the handler to call when the task executes.
/// * `delay-ticks`: The number of game ticks to wait before execution (20 ticks = 1 second).
///
/// Returns a unique task ID that can be used to cancel the task.
#[api]
pub fn schedule_delayed_task(
    ctx: &HostContext<'_>,
    handler_id: u32,
    delay_ticks: u64,
) -> HostResult<u32> {
    let plugin = require_task_owner(ctx)?;
    let server = ctx.require_server()?;
    let tick_count = server.tick_count.load(Ordering::Relaxed) as u64;
    Ok(plugin.schedule_delayed_task(handler_id, delay_ticks, tick_count))
}

/// Schedules a task to be executed repeatedly.
///
/// * `handler-id`: The unique ID of the handler to call when the task executes.
/// * `delay-ticks`: The number of game ticks to wait before the first execution.
/// * `period-ticks`: The number of game ticks between subsequent executions.
///
/// Returns a unique task ID that can be used to cancel the task.
#[api]
pub fn schedule_repeating_task(
    ctx: &HostContext<'_>,
    handler_id: u32,
    delay_ticks: u64,
    period_ticks: u64,
) -> HostResult<u32> {
    let plugin = require_task_owner(ctx)?;
    let server = ctx.require_server()?;
    let tick_count = server.tick_count.load(Ordering::Relaxed) as u64;
    Ok(plugin.schedule_repeating_task(handler_id, delay_ticks, period_ticks, tick_count))
}

/// Cancels a scheduled task if it hasn't finished yet.
///
/// * `task-id`: The ID of the task to cancel.
#[api]
pub fn cancel_task(ctx: &HostContext<'_>, task_id: u32) -> HostResult<()> {
    let plugin = require_task_owner(ctx)?;
    plugin.cancel_task(task_id);
    Ok(())
}

/// Schedules a task that is saved with the world and goes on after a restart.
///
/// The plugin says what the task does with `on-saved-task`, each time it is loaded. Scheduling
/// a name again replaces the task.
///
/// * `name`: The name of the task. Each plugin has its own names.
/// * `delay-ticks`: The number of game ticks to wait before the first execution.
/// * `period-ticks`: The number of game ticks between executions, or none to run once.
#[api(since = "0.2.1")]
pub fn schedule_saved_task(
    ctx: &HostContext<'_>,
    name: &str,
    delay_ticks: u64,
    period_ticks: Option<u64>,
) -> HostResult<()> {
    let plugin = ctx.name.ok_or("Plugin name not available")?;
    let server = ctx.require_server()?;
    server
        .saved_tasks
        .schedule(plugin, name, delay_ticks, period_ticks);
    Ok(())
}

/// Cancels a saved task. Returns whether this plugin had a task with that name.
#[api(since = "0.2.1")]
pub fn cancel_saved_task(ctx: &HostContext<'_>, name: &str) -> HostResult<bool> {
    let plugin = ctx.name.ok_or("Plugin name not available")?;
    Ok(ctx.require_server()?.saved_tasks.cancel(plugin, name))
}

/// Sets the handler of a saved task. A task that came due in the meantime runs on the next tick.
///
/// * `name`: The name of the task.
/// * `handler-id`: The unique ID of the handler to call when the task executes.
#[api(since = "0.2.1")]
pub fn on_saved_task(ctx: &HostContext<'_>, name: String, handler_id: u32) -> HostResult<()> {
    let plugin = ctx.name.ok_or("Plugin name not available")?;
    require_task_owner(ctx)?.on_saved_task(plugin, name, handler_id);
    Ok(())
}
