//! Plugin event helpers on `World`.

use std::sync::Arc;

use crate::plugin::api::events::block::block_fade::BlockFadeEvent;
use crate::plugin::api::events::{Cancellable, Payload};
use crate::world::World;
use pumpkin_util::math::position::BlockPos;
use pumpkin_util::math::vector2::Vector2;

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

    /// Whether the block at `position` may melt, burn out, dry up or die.
    pub fn may_block_fade(self: &Arc<Self>, position: &BlockPos) -> bool {
        !self.cancelled_by_plugin(|| {
            BlockFadeEvent::new(self.clone(), *position, self.get_block(position))
        })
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
    use crate::{
        entity::{EntityBase, r#type::from_type},
        plugin::{
            BoxFuture, EventPriority, EventRwHandler,
            api::events::entity::entity_remove::EntityRemoveEvent,
        },
        server::Server,
        test_support::TestServer,
    };
    use pumpkin_data::{dimension::Dimension, entity::EntityType};
    use pumpkin_util::math::vector3::Vector3;
    use std::sync::{Arc, Mutex, PoisonError};

    /// Notes every removal and keeps `kept` in the world.
    struct Watch {
        kept: i32,
        seen: Mutex<Vec<(i32, String)>>,
    }

    impl EventRwHandler<EntityRemoveEvent> for Watch {
        fn handle<'a>(
            &'a self,
            _: &'a Arc<Server>,
            event: &'a mut EntityRemoveEvent,
        ) -> BoxFuture<'a, ()> {
            Box::pin(async move {
                event.cancelled = event.entity_id == self.kept;
                self.seen
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .push((event.entity_id, event.cause.clone()));
            })
        }
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn plugins_see_and_stop_an_entity_removal() -> Result<(), Box<dyn std::error::Error>> {
        let server = TestServer::new();
        let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
        let pos = Vector3::new(8.5, 64.0, 8.5);
        let spawn = || {
            let cow = from_type(&EntityType::COW, pos, &world, uuid::Uuid::new_v4());
            assert!(world.add_entity_silent(cow.clone()));
            cow
        };
        let [kept, discarded, dead, unloaded] = [spawn(), spawn(), spawn(), spawn()];
        let id = |entity: &Arc<dyn EntityBase>| entity.get_entity().entity_id;
        let watch = Arc::new(Watch {
            kept: id(&kept),
            seen: Mutex::default(),
        });
        server
            .plugin_manager
            .register_blocking(watch.clone(), EventPriority::Normal, None);

        kept.get_entity().remove();
        assert!(!kept.get_entity().is_removed());
        assert!(world.get_entity_by_id(id(&kept)).is_some());

        discarded.get_entity().remove();
        dead.get_living_entity()
            .ok_or("not alive")?
            .health
            .store(0.0);
        dead.get_entity().remove();
        assert!(world.get_entity_by_id(id(&discarded)).is_none());
        assert!(world.get_entity_by_id(id(&dead)).is_none());

        // An unload only tells plugins, so `kept` leaves too.
        let chunk = unloaded.get_entity().block_pos.load().chunk_position();
        world.remove_entities_in_chunks([chunk]).await;
        assert!(world.entities.load().is_empty());

        let seen = watch.seen.lock().unwrap_or_else(PoisonError::into_inner);
        let expected = [
            (&kept, "discarded"),
            (&discarded, "discarded"),
            (&dead, "killed"),
            (&kept, "unloaded_to_chunk"),
            (&unloaded, "unloaded_to_chunk"),
        ]
        .map(|(entity, cause)| (id(entity), cause.to_string()));
        assert_eq!(*seen, expected);
        drop(seen);
        Ok(())
    }
}
