use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use futures::StreamExt;
use pumpkin_util::PermissionLvl;
use pumpkin_util::math::vector2::Vector2;
use pumpkin_util::permission::{Permission, PermissionDefault, PermissionRegistry};
use pumpkin_util::text::TextComponent;
use tokio_util::sync::CancellationToken;

use crate::command::argument_builder::{ArgumentBuilder, argument, command, literal};
use crate::command::argument_types::coordinates::column_pos::ColumnPosArgumentType;
use crate::command::argument_types::core::integer::IntegerArgumentType;
use crate::command::context::command_context::CommandContext;
use crate::command::node::dispatcher::CommandDispatcher;
use crate::command::node::{CommandExecutor, CommandExecutorResult};
use crate::server::Server;
use crate::world::World;

const DESCRIPTION: &str = "Generates chunks before players come to them.";
const PERMISSION: &str = "pumpkin:command.pregenerate";

/// The most chunks at work at the same time.
const AT_ONCE: usize = 8;
/// With longer ticks than this, in milliseconds, no new chunks are started.
const SLOW_TICK: f64 = 40.0;
const MAX_RADIUS: i32 = 1000;

struct Run {
    total: u64,
    done: AtomicU64,
    stop: CancellationToken,
}

/// The runs by the name of the world, at most one for each.
type Runs = Arc<Mutex<HashMap<String, Arc<Run>>>>;

/// The chunks around the center, the nearest ones first.
fn outward(center: Vector2<i32>, radius: i32) -> impl Iterator<Item = Vector2<i32>> {
    (0..=radius).flat_map(move |ring| {
        (-ring..=ring).flat_map(move |x| {
            // Only the first and the last column of a ring are full.
            let step = if x.abs() == ring {
                1
            } else {
                (2 * ring).max(1)
            };
            (-ring..=ring)
                .step_by(step as usize)
                .map(move |z| Vector2::new(center.x + x, center.y + z))
        })
    })
}

async fn generate(
    server: Arc<Server>,
    world: Arc<World>,
    chunks: Vec<Vector2<i32>>,
    run: Arc<Run>,
) {
    let work = async {
        let mut chunks = futures::stream::iter(chunks.into_iter().map(|pos| {
            let level = &world.level;
            async move {
                if !level.is_chunk_generated(pos).await && !level.generate_chunk(pos).await {
                    tracing::warn!("Could not generate the chunk {}, {}", pos.x, pos.y);
                }
            }
        }))
        .buffer_unordered(AT_ONCE);
        while chunks.next().await.is_some() {
            run.done.fetch_add(1, Relaxed);
            while server.get_mspt() > SLOW_TICK {
                tokio::time::sleep(Duration::from_millis(250)).await;
            }
        }
    };
    tokio::select! {
        () = work => {}
        () = run.stop.cancelled() => {}
    }
}

struct Start(Runs);

impl CommandExecutor for Start {
    fn execute(&self, context: &CommandContext) -> CommandExecutorResult {
        let center = ColumnPosArgumentType::get_column_pos(context, "center")?;
        let radius = IntegerArgumentType::get(context, "radius")?;
        let world = context.source.world().clone();
        let name = world.get_world_name().to_string();
        let mut runs = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if runs.contains_key(&name) {
            let message = "Chunks of this world are already being generated";
            context.source.send_error(TextComponent::text(message));
            return Ok(0);
        }
        let center = Vector2::new(center.0.x >> 4, center.0.y >> 4);
        let chunks: Vec<_> = outward(center, radius).collect();
        let total = chunks.len() as u64;
        let run = Arc::new(Run {
            total,
            done: AtomicU64::new(0),
            stop: world.level.cancel_token.child_token(),
        });
        runs.insert(name.clone(), run.clone());
        drop(runs);

        let server = context.source.server().clone();
        let runs = self.0.clone();
        let task = generate(server.clone(), world, chunks, run.clone());
        server.spawn_task(async move {
            task.await;
            let mut runs = runs.lock().unwrap_or_else(PoisonError::into_inner);
            runs.remove(&name);
            let done = run.done.load(Relaxed);
            tracing::info!("Went through {done} of {total} chunks of {name}");
        });
        let message = format!("Generating {total} chunks");
        context
            .source
            .send_feedback(TextComponent::text(message), true);
        Ok(1)
    }
}

/// Tells how far the runs are, or stops the one of this world.
struct Look {
    runs: Runs,
    stop: bool,
}

impl CommandExecutor for Look {
    fn execute(&self, context: &CommandContext) -> CommandExecutorResult {
        let world = context.source.world().get_world_name().to_string();
        let runs = self.runs.lock().unwrap_or_else(PoisonError::into_inner);
        let mut lines = Vec::new();
        for (name, run) in runs
            .iter()
            .filter(|(name, _)| !self.stop || **name == world)
        {
            let (done, total) = (run.done.load(Relaxed), run.total);
            let percent = done as f64 * 100.0 / total as f64;
            let stopped = if self.stop { ", stopped" } else { "" };
            lines.push(format!(
                "{name}: {done} of {total} chunks, {percent:.1}%{stopped}"
            ));
            if self.stop {
                run.stop.cancel();
            }
        }
        drop(runs);
        let count = lines.len() as i32;
        if lines.is_empty() {
            lines.push("No chunks are being generated".to_owned());
        }
        let message = TextComponent::text(lines.join("\n"));
        context.source.send_feedback(message, self.stop);
        Ok(count)
    }
}

pub fn register(dispatcher: &mut CommandDispatcher, registry: &PermissionRegistry) {
    registry.register_permission_or_panic(Permission::new(
        PERMISSION,
        DESCRIPTION,
        PermissionDefault::Op(PermissionLvl::Four),
    ));
    let runs = Runs::default();
    let look = |stop| Look {
        runs: runs.clone(),
        stop,
    };
    let radius = argument("radius", IntegerArgumentType::new(0, MAX_RADIUS));
    let start =
        argument("center", ColumnPosArgumentType).then(radius.executes(Start(runs.clone())));
    dispatcher.register(
        command("pregenerate", DESCRIPTION)
            .requires(PERMISSION)
            .then(literal("start").then(start))
            .then(literal("status").executes(look(false)))
            .then(literal("stop").executes(look(true))),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chunks_come_once_and_from_the_middle() {
        let chunks: Vec<_> = outward(Vector2::new(5, -3), 4).collect();
        assert_eq!(chunks.len(), 81);
        let distance = |pos: &Vector2<i32>| (pos.x - 5).abs().max((pos.y + 3).abs());
        assert!(chunks.is_sorted_by_key(distance));
        let mut different = chunks;
        different.sort_unstable_by_key(|pos| (pos.x, pos.y));
        different.dedup();
        assert_eq!(different.len(), 81);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_run_leaves_generated_chunks() -> Result<(), Box<dyn std::error::Error>> {
        use pumpkin_data::dimension::Dimension;

        let folder = tempfile::tempdir()?;
        let server = crate::entity::ai::test_support::server(&folder).await?;
        let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
        let chunks: Vec<_> = outward(Vector2::new(30, 30), 1).collect();
        let run = Arc::new(Run {
            total: 9,
            done: AtomicU64::new(0),
            stop: CancellationToken::new(),
        });
        let task = generate(server.clone(), world.clone(), chunks.clone(), run.clone());
        tokio::time::timeout(Duration::from_secs(60), task).await?;
        assert_eq!(run.done.load(Relaxed), 9);
        // Also when they are loaded already.
        world.level.get_or_fetch_chunk(chunks[0], |_| ()).await;
        for pos in chunks {
            let again = world.level.generate_chunk(pos);
            assert!(tokio::time::timeout(Duration::from_secs(60), again).await?);
        }
        server.shutdown().await;
        Ok(())
    }
}
