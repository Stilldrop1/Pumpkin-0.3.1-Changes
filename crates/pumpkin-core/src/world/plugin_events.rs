//! Plugin event helpers on `World`.

use std::sync::Arc;

use crate::entity::Entity;
use crate::mods::questions::{self, CHUNK_GENERATED, CHUNK_LEVEL, CHUNK_LOADED, CHUNK_UNLOADED};
use crate::plugin::api::events::block::block_fade::BlockFadeEvent;
use crate::plugin::api::events::entity::entity_change_block::EntityChangeBlockEvent;
use crate::plugin::api::events::{Cancellable, Payload};
use crate::world::World;
use pumpkin_data::{Block, BlockStateId};
use pumpkin_util::math::position::BlockPos;
use pumpkin_util::math::vector2::Vector2;
use pumpkin_util::resource_location::ToResourceLocation;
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

    /// Whether plugins or mods keep this entity from changing the block here into `new`.
    pub(crate) fn refuses_block_change(
        &self,
        entity: &Entity,
        pos: BlockPos,
        new: BlockStateId,
    ) -> bool {
        self.cancelled_by_plugin(|| {
            EntityChangeBlockEvent::new(
                entity.entity_id,
                pos,
                Block::from_state_id(new).to_resource_location(),
            )
        })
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

    /// Asks plugins whether the time of day may jump by this many ticks.
    #[must_use]
    pub fn may_skip_time(&self, ticks: i64) -> bool {
        !self.cancelled_by_plugin(|| {
            crate::plugin::api::events::world::time_skip::TimeSkipEvent::new(ticks)
        })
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

#[cfg(test)]
mod joined_tests1 {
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
            LoadedChunkChange::Level(pos, Some(0), None),
            LoadedChunkChange::Unloaded(pos),
        ]);
        let news = mods.news.lock().map_err(|_| "lock")?.clone();
        let expected = [CHUNK_LOADED, CHUNK_GENERATED, CHUNK_LEVEL, CHUNK_UNLOADED];
        assert_eq!(news, expected);
        server.shutdown().await;
        Ok(())
    }
}

#[cfg(test)]
mod joined_tests2 {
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
