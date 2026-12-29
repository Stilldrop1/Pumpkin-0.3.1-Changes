//! Light that mods give to single places.
use super::World;
use crate::net::java::ChunkLightExt;
use pumpkin_protocol::java::client::play::CLightUpdate;
use pumpkin_util::math::position::BlockPos;
use pumpkin_util::math::vector2::Vector2;
use std::collections::HashSet;
use std::sync::{Mutex, PoisonError};

/// Clients only work out the light of blocks, so they have to hear about these chunks.
#[derive(Default)]
pub(super) struct NewLight(Mutex<HashSet<Vector2<i32>>>);

impl World {
    /// Lets a place shine by itself, at least as much as its block. This lasts until another block
    /// is there. Returns whether something changed.
    pub(crate) fn set_own_light(&self, position: &BlockPos, light: u8) -> bool {
        let chunk = position.chunk_position();
        let set =
            |chunk: &_| pumpkin_world::chunk::ChunkData::set_own_light(chunk, position, light);
        if self.level.read_chunk_sync(&chunk, |chunk| set(chunk)) != Some(true) {
            return false;
        }
        let new = self.new_light.0.lock();
        let around = (-1..=1).flat_map(|x| (-1..=1).map(move |y| Vector2::new(x, y)));
        new.unwrap_or_else(PoisonError::into_inner)
            .extend(around.map(|next| Vector2::new(chunk.x + next.x, chunk.y + next.y)));
        true
    }

    pub(super) fn send_own_light(&self) {
        let new = self.new_light.0.lock();
        let new = std::mem::take(&mut *new.unwrap_or_else(PoisonError::into_inner));
        for position in new {
            let sky = self.dimension.has_skylight;
            let update = |chunk: &_| <CLightUpdate as ChunkLightExt>::from_chunk(chunk, sky);
            let update = self.level.read_chunk_sync(&position, |chunk| update(chunk));
            match update {
                Some(Ok(update)) => self.broadcast_to_chunk(position, &update),
                Some(Err(error)) => tracing::warn!("Could not send the light of a chunk: {error}"),
                None => {}
            }
        }
    }
}
