//! Plugin event helpers on `World`.

use crate::mods::questions::{self, CHUNK_GENERATED, CHUNK_LEVEL, CHUNK_LOADED, CHUNK_UNLOADED};
use crate::plugin::api::events::{Cancellable, Payload};
use crate::world::World;
use pumpkin_util::math::position::BlockPos;
use pumpkin_util::math::vector2::Vector2;
use pumpkin_world::chunk_system::ChunkLoading;
use pumpkin_world::level::LoadedChunkChange;

impl World {
    /// Fires the event built by `event`, or returns `None` without building it when no plugin listens.
    pub fn plugin_event<E: Payload + 'static>(&self, event: impl FnOnce() -> E) -> Option<E> {
        let server = self.server.upgrade()?;
        if !server.plugin_manager.has_handlers::<E>() {
            return None;
        }
        Some(server.plugin_manager.fire_blocking(&server, event()))
    }

    /// Whether a plugin cancelled the event, see [`Self::plugin_event`].
    pub fn cancelled_by_plugin<E: Payload + Cancellable + 'static>(
        &self,
        event: impl FnOnce() -> E,
    ) -> bool {
        self.plugin_event(event)
            .is_some_and(|event| event.cancelled())
    }

    /// Tells plugins and mods which chunks came and went since the last tick.
    pub(super) fn tell_chunk_changes(&self, changes: &[LoadedChunkChange]) {
        let watched = questions::has_listeners(self, CHUNK_LEVEL);
        self.level.watch_levels(watched);
        for change in changes {
            let (news, pos) = match change {
                LoadedChunkChange::Level(pos, old, new) => {
                    // Vanilla calls the first level of a whole chunk 33.
                    let number = |level: &Option<i8>| {
                        level.map(|level| i32::from(level - ChunkLoading::FULL_CHUNK_LEVEL) + 33)
                    };
                    questions::tell(self, CHUNK_LEVEL, |data| {
                        data.with(pos).with(&number(old)).with(&number(new))
                    });
                    continue;
                }
                LoadedChunkChange::Loaded(pos) => (CHUNK_LOADED, pos),
                LoadedChunkChange::Generated(pos) => {
                    self.populate_chunk(*pos);
                    (CHUNK_GENERATED, pos)
                }
                LoadedChunkChange::Unloaded(pos) => {
                    self.unload_chunk(*pos);
                    (CHUNK_UNLOADED, pos)
                }
            };
            questions::tell(self, news, |data| data.with(pos));
        }
    }

    pub fn populate_chunk(&self, chunk_pos: Vector2<i32>) {
        let populate_event =
            crate::plugin::api::events::world::chunk_populate::ChunkPopulateEvent::new(chunk_pos);
        if let Some(server) = self.server.upgrade() {
            server.plugin_manager.fire_blocking(&server, populate_event);
        }
    }

    pub fn unload_chunk(&self, chunk_pos: Vector2<i32>) {
        let unload_event =
            crate::plugin::api::events::world::chunk_unload::ChunkUnloadEvent::new(chunk_pos);
        if let Some(server) = self.server.upgrade() {
            server.plugin_manager.fire_blocking(&server, unload_event);
        }
    }

    pub fn load_entities(&self, chunk_pos: Vector2<i32>, entity_count: usize) {
        let load_event = crate::plugin::api::events::world::entities_load::EntitiesLoadEvent::new(
            chunk_pos,
            entity_count,
        );
        if let Some(server) = self.server.upgrade() {
            server.plugin_manager.fire_blocking(&server, load_event);
        }
    }

    pub fn unload_entities(&self, chunk_pos: Vector2<i32>, entity_count: usize) {
        let unload_event =
            crate::plugin::api::events::world::entities_unload::EntitiesUnloadEvent::new(
                chunk_pos,
                entity_count,
            );
        if let Some(server) = self.server.upgrade() {
            server.plugin_manager.fire_blocking(&server, unload_event);
        }
    }

    /// The state that an entity puts at `pos`, or `None` when a plugin cancels the change.
    pub fn entity_changes_block(
        &self,
        entity: &crate::entity::Entity,
        pos: BlockPos,
        new: pumpkin_data::BlockStateId,
    ) -> Option<pumpkin_data::BlockStateId> {
        use crate::plugin::api::events::entity::entity_change_block::EntityChangeBlockEvent;
        use pumpkin_data::Block;
        use pumpkin_util::resource_location::ToResourceLocation;

        let name = Block::from_state_id(new).to_resource_location();
        let event =
            self.plugin_event(|| EntityChangeBlockEvent::new(entity.entity_id, pos, name.clone()));
        let Some(event) = event else {
            return Some(new);
        };
        let other = (event.new_block != name).then(|| Block::from_name(&event.new_block));
        let other = other.flatten().map(|block| block.default_state.id);
        (!event.cancelled).then(|| other.unwrap_or(new))
    }

    pub fn skip_time(&self, skip_amount: i64) {
        let time_event =
            crate::plugin::api::events::world::time_skip::TimeSkipEvent::new(skip_amount);
        if let Some(server) = self.server.upgrade() {
            server.plugin_manager.fire_blocking(&server, time_event);
        }
    }

    pub fn trigger_raid(&self, pos: BlockPos) {
        let raid_event = crate::plugin::api::events::raid::raid_trigger::RaidTriggerEvent::new(pos);
        if let Some(server) = self.server.upgrade() {
            server.plugin_manager.fire_blocking(&server, raid_event);
        }
    }

    pub fn spawn_raid_wave(&self, wave: u32, pos: BlockPos) {
        let wave_event =
            crate::plugin::api::events::raid::raid_spawn_wave::RaidSpawnWaveEvent::new(wave, pos);
        if let Some(server) = self.server.upgrade() {
            server.plugin_manager.fire_blocking(&server, wave_event);
        }
    }

    pub fn finish_raid(&self, victory: bool) {
        let raid_event =
            crate::plugin::api::events::raid::raid_finish::RaidFinishEvent::new(victory);
        if let Some(server) = self.server.upgrade() {
            server.plugin_manager.fire_blocking(&server, raid_event);
        }
    }

    pub fn stop_raid(&self, reason: String) {
        let raid_event = crate::plugin::api::events::raid::raid_stop::RaidStopEvent::new(reason);
        if let Some(server) = self.server.upgrade() {
            server.plugin_manager.fire_blocking(&server, raid_event);
        }
    }

    pub fn async_structure_generate(
        &self,
        world_name: String,
        structure_name: String,
        pos: BlockPos,
    ) {
        let event = crate::plugin::api::events::world::async_structure_generate::AsyncStructureGenerateEvent::new(
            world_name,
            structure_name,
            pos,
        );
        if let Some(server) = self.server.upgrade() {
            server.plugin_manager.fire_blocking(&server, event);
        }
    }

    pub fn async_structure_spawn(&self, world_name: String, structure_name: String, pos: BlockPos) {
        let event =
            crate::plugin::api::events::world::async_structure_spawn::AsyncStructureSpawnEvent::new(
                world_name,
                structure_name,
                pos,
            );
        if let Some(server) = self.server.upgrade() {
            server.plugin_manager.fire_blocking(&server, event);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entity::ai::test_support::server_with_mods;
    use crate::mods::questions::tests::Answers;
    use pumpkin_data::dimension::Dimension;
    use std::sync::{Arc, Mutex};

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn levels_of_chunks_are_told_while_someone_listens()
    -> Result<(), Box<dyn std::error::Error>> {
        let world = crate::test_support::TestWorld::new();
        let place = Vector2::new(40, 40);
        let change = |adds: bool| {
            let mut loading = world
                .level
                .chunk_loading
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if adds {
                loading.add_ticket(place, ChunkLoading::FULL_CHUNK_LEVEL);
            } else {
                loading.remove_ticket(place, ChunkLoading::FULL_CHUNK_LEVEL);
            }
            loading.send_change();
        };
        world.level.watch_levels(true);
        let full = Some(ChunkLoading::FULL_CHUNK_LEVEL);
        for (adds, expected) in [(true, (None, full)), (false, (full, None))] {
            change(adds);
            let told = async {
                loop {
                    for change in world.level.loaded_chunk_changes() {
                        if let LoadedChunkChange::Level(pos, old, new) = change
                            && pos == place
                        {
                            return (old, new);
                        }
                    }
                    tokio::time::sleep(std::time::Duration::from_millis(5)).await;
                }
            };
            let told = tokio::time::timeout(std::time::Duration::from_secs(10), told).await?;
            assert_eq!(told, expected);
        }
        world.level.shutdown().await;
        Ok(())
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn mods_hear_of_chunks() -> Result<(), Box<dyn std::error::Error>> {
        let mods = Arc::new(Answers {
            answers: Vec::new(),
            news: Mutex::default(),
        });
        let folder = tempfile::tempdir()?;
        let server = server_with_mods(&folder, mods.clone()).await?;
        let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
        mods.news.lock().map_err(|_| "lock")?.clear();
        let pos = Vector2::new(3, 4);
        world.tell_chunk_changes(&[
            LoadedChunkChange::Loaded(pos),
            LoadedChunkChange::Generated(pos),
            LoadedChunkChange::Unloaded(pos),
        ]);
        let news = mods.news.lock().map_err(|_| "lock")?.clone();
        assert_eq!(news, [CHUNK_LOADED, CHUNK_GENERATED, CHUNK_UNLOADED]);
        server.shutdown().await;
        Ok(())
    }
}
