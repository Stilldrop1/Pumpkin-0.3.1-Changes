//! Tells plugins about chunks and structures.
use crate::plugin::api::events::world::{
    async_structure_generate::AsyncStructureGenerateEvent,
    async_structure_spawn::AsyncStructureSpawnEvent, chunk_load::ChunkLoad, chunk_save::ChunkSave,
};
use crate::world::World;
use pumpkin_util::math::vector2::Vector2;
use pumpkin_world::chunk::ChunkData;
use std::sync::Arc;

impl World {
    /// Tells plugins about chunks that were loaded, and about structures in new ones.
    pub(super) fn tell_chunk_news(self: &Arc<Self>, loaded: Vec<Vector2<i32>>) {
        while let Some((structure, pos)) = self.level.new_structures.pop() {
            let world = self.get_world_name();
            let name = format!("minecraft:{}", structure.to_name());
            self.plugin_event(|| AsyncStructureSpawnEvent::new(world.into(), name.clone(), pos));
            self.plugin_event(|| AsyncStructureGenerateEvent::new(world.into(), name, pos));
        }
        for pos in loaded {
            let chunk = self.level.loaded_chunks.get(&pos);
            if let Some(chunk) = chunk.map(|chunk| chunk.value().clone()) {
                self.plugin_event(|| ChunkLoad {
                    world: self.clone(),
                    chunk,
                    cancelled: false,
                });
            }
        }
    }

    /// Tells plugins that a chunk is saved. That happens on the thread that loads chunks for the
    /// plugins too, so it does not wait for them.
    pub(super) fn tell_chunk_save(&self, chunk: &Arc<ChunkData>) {
        let Some(server) = self.server.upgrade() else {
            return;
        };
        if !server.plugin_manager.has_handlers::<ChunkSave>() {
            return;
        }
        let event = ChunkSave {
            world: server.get_world_from_dimension(&self.dimension),
            chunk: chunk.clone(),
            cancelled: false,
        };
        let teller = server.clone();
        server.spawn_task(async move {
            teller.plugin_manager.fire(&teller, event).await;
        });
    }
}
