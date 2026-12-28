//! `/pumpkin timings [seconds]`: what takes the time of the server.
use super::perf::ALREADY_RUNNING_ERROR_TYPE;
use crate::command::argument_builder::{
    ArgumentBuilder, LiteralArgumentBuilder, argument, literal,
};
use crate::command::argument_types::core::integer::IntegerArgumentType;
use crate::command::context::command_context::CommandContext;
use crate::command::node::{CommandExecutor, CommandExecutorResult};
use crate::server::timings::Costs;
use pumpkin_util::PermissionLvl;
use pumpkin_util::permission::{Permission, PermissionDefault, PermissionRegistry};
use pumpkin_util::text::TextComponent;
use std::fmt::Write as _;
use std::time::Duration;

const DESCRIPTION: &str = "Shows which blocks, entities, plugins and mods take the most time.";
const PERMISSION: &str = "pumpkin:command.pumpkin.timings";
const ARG_SECONDS: &str = "seconds";
const DEFAULT_SECONDS: i32 = 10;
const MAX_SECONDS: i32 = 300;
/// The lines of one answer.
const MAX_LISTED: usize = 10;

/// The answer after a recording.
fn describe(costs: &Costs, seconds: u64) -> String {
    let rows = costs.rows();
    if rows.is_empty() {
        return format!("Nothing ran in {seconds} seconds.");
    }
    let mut text = format!("What took the most time in {seconds} seconds:");
    for (it, cost) in rows.iter().take(MAX_LISTED) {
        let (time, longest) = (cost.time, cost.longest);
        let _ = write!(text, "\n{it}");
        if let Some(place) = cost.place {
            let _ = write!(text, " {place}");
        }
        let runs = cost.runs;
        let _ = write!(text, ": {time:.2?} in {runs} runs, longest {longest:.2?}");
    }
    let more = rows.len().saturating_sub(MAX_LISTED);
    if more > 0 {
        let _ = write!(text, "\n...and {more} more");
    }
    if costs.left_out() > 0 {
        let _ = write!(text, "\n{} runs did not fit", costs.left_out());
    }
    text
}

struct Executor {
    seconds_given: bool,
}

impl CommandExecutor for Executor {
    fn execute(&self, context: &CommandContext) -> CommandExecutorResult {
        let seconds = if self.seconds_given {
            IntegerArgumentType::get(context, ARG_SECONDS)?
        } else {
            DEFAULT_SECONDS
        };
        let seconds = u64::from(seconds.unsigned_abs());
        let server = context.server().clone();
        if !server.timings.start() {
            return Err(ALREADY_RUNNING_ERROR_TYPE.create_without_context());
        }
        let text = format!("Timing the server for {seconds} seconds...");
        context
            .source
            .send_feedback(TextComponent::text(text), false);

        // The command can run on the tick thread, outside a Tokio runtime context.
        let runtime = server.runtime.clone();
        let source = context.source.clone();
        runtime.spawn(async move {
            tokio::time::sleep(Duration::from_secs(seconds)).await;
            let text = describe(&server.timings.finish(), seconds);
            source.send_feedback(TextComponent::text(text), false);
        });
        Ok(1)
    }
}

/// The part of `/pumpkin`.
pub(super) fn timings(registry: &PermissionRegistry) -> LiteralArgumentBuilder {
    registry.register_permission_or_panic(Permission::new(
        PERMISSION,
        DESCRIPTION,
        PermissionDefault::Op(PermissionLvl::Four),
    ));
    let seconds = IntegerArgumentType::new(1, MAX_SECONDS);
    literal("timings")
        .requires(PERMISSION)
        .executes(Executor {
            seconds_given: false,
        })
        .then(argument(ARG_SECONDS, seconds).executes(Executor {
            seconds_given: true,
        }))
}
