use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Instant;

use crate::goal_budget::{Admission, GOAL_BUDGET, GoalKey};
use crate::plugin::WasmPlugin;
use pumpkin_core::entity::EntityBase;
use pumpkin_core::entity::ai::goal::Goal;
use pumpkin_core::entity::mob::Mob as InternalMob;
use pumpkin_core::server::Server;
use pumpkin_plugin_host::world_mob::GoalCallbacks;

pub struct CustomWasmGoal {
    pub plugin: Arc<WasmPlugin>,
    pub goal_id: u32,
}

fn current_mob_entity(mob: &dyn InternalMob) -> Option<Arc<dyn EntityBase>> {
    let entity = mob.get_entity();
    entity.world.load().get_entity_by_id(entity.entity_id)
}

#[derive(Clone, Copy)]
enum GoalCall {
    CanStart,
    ShouldContinue,
    Start,
    Tick,
    Stop,
}

impl CustomWasmGoal {
    /// Calls the goal of the plugin. Returns `None` if it could not answer.
    fn invoke(&self, mob: &dyn InternalMob, call: GoalCall) -> Option<bool> {
        if !self.plugin.goal_times.can_run(self.goal_id) {
            return None;
        }
        let entity = current_mob_entity(mob)?;
        let world = entity.get_entity().world.load();
        let server = world.server.upgrade()?;
        let tick = server.tick_count.load(Ordering::Relaxed);
        match GOAL_BUDGET.admit(self.budget_key(), tick) {
            Admission::Unloaded => return None,
            // A running goal keeps running, and it always hears that it stopped.
            Admission::NextTick if !matches!(call, GoalCall::Stop) => {
                return Some(matches!(call, GoalCall::ShouldContinue));
            }
            Admission::NextTick | Admission::Run => {}
        }
        self.call_guest(&server, entity, call)
    }

    fn budget_key(&self) -> GoalKey {
        (Arc::as_ptr(&self.plugin) as usize, self.goal_id)
    }

    #[expect(clippy::too_many_lines)]
    fn call_guest(
        &self,
        server: &Arc<Server>,
        entity: Arc<dyn EntityBase>,
        call: GoalCall,
    ) -> Option<bool> {
        let plugin = self.plugin.clone();
        let goal_id = self.goal_id;
        let key = self.budget_key();
        let tick = server.tick_count.load(Ordering::Relaxed);
        let run = async move {
            let started = Instant::now();
            let plugin_for_call = Arc::clone(&plugin);
            let answer = plugin
                .store
                .call_guest(move |mut guest| {
                    Box::pin(async move {
                        let (server_resource, entity_resource) = guest.with(|mut store| {
                            let server = store.data_mut().server.clone().ok_or_else(|| {
                                wasmtime::Error::msg("Wasm plugin server is not available")
                            })?;
                            let server_resource = store.data_mut().add(server)?;
                            let server_rep = server_resource.rep();
                            let entity_resource = match store.data_mut().add(entity) {
                                Ok(resource) => resource,
                                Err(error) => {
                                    let _ = store.data_mut().resource_table.delete::<Arc<Server>>(
                                        wasmtime::component::Resource::new_own(server_rep),
                                    );
                                    return Err(error);
                                }
                            };
                            Ok::<_, wasmtime::Error>((server_resource, entity_resource))
                        })?;
                        let instance = plugin_for_call.instance::<crate::Plugin>();
                        match call {
                            GoalCall::CanStart => {
                                instance
                                    .call_handle_ai_goal_can_start(
                                        &mut guest,
                                        goal_id,
                                        server_resource,
                                        entity_resource,
                                    )
                                    .await
                            }
                            GoalCall::ShouldContinue => {
                                instance
                                    .call_handle_ai_goal_should_continue(
                                        &mut guest,
                                        goal_id,
                                        server_resource,
                                        entity_resource,
                                    )
                                    .await
                            }
                            GoalCall::Start => instance
                                .call_handle_ai_goal_start(
                                    &mut guest,
                                    goal_id,
                                    server_resource,
                                    entity_resource,
                                )
                                .await
                                .map(|()| true),
                            GoalCall::Tick => instance
                                .call_handle_ai_goal_tick(
                                    &mut guest,
                                    goal_id,
                                    server_resource,
                                    entity_resource,
                                )
                                .await
                                .map(|()| true),
                            GoalCall::Stop => instance
                                .call_handle_ai_goal_stop(
                                    &mut guest,
                                    goal_id,
                                    server_resource,
                                    entity_resource,
                                )
                                .await
                                .map(|()| true),
                        }
                    })
                })
                .await;
            let elapsed = started.elapsed();
            if GOAL_BUDGET.record(key, tick, elapsed) {
                let name = plugin.store.call(|state| state.name.clone()).await;
                tracing::warn!(
                    "Unloaded AI goal {goal_id} of plugin {}: it was too slow three ticks in a row, the last call took {elapsed:?}",
                    name.ok().flatten().unwrap_or_default()
                );
            }
            answer
                .inspect_err(|error| {
                    tracing::error!(goal_id, %error, "Wasm AI goal callback failed");
                })
                .ok()
        };

        let run = self.plugin.goal_times.run(&server.runtime, goal_id, run);
        let run = async { run.await.flatten() };
        if tokio::runtime::Handle::try_current().is_ok() {
            tokio::task::block_in_place(|| server.runtime.block_on(run))
        } else {
            server.runtime.block_on(run)
        }
    }
}

impl Goal for CustomWasmGoal {
    fn can_start(&mut self, mob: &dyn InternalMob) -> bool {
        self.invoke(mob, GoalCall::CanStart).unwrap_or(false)
    }

    fn should_continue(&mut self, mob: &dyn InternalMob) -> bool {
        self.invoke(mob, GoalCall::ShouldContinue).unwrap_or(false)
    }

    fn start(&mut self, mob: &dyn InternalMob) {
        self.invoke(mob, GoalCall::Start);
    }

    fn tick(&mut self, mob: &dyn InternalMob) {
        self.invoke(mob, GoalCall::Tick);
    }

    fn stop(&mut self, mob: &dyn InternalMob) {
        self.invoke(mob, GoalCall::Stop);
    }
}

impl GoalCallbacks for WasmPlugin {
    fn add_custom_goal(self: Arc<Self>, mob: &dyn InternalMob, priority: u8, goal_id: u32) {
        mob.get_mob_entity().add_goal(
            priority,
            CustomWasmGoal {
                plugin: self,
                goal_id,
            },
        );
    }
}
