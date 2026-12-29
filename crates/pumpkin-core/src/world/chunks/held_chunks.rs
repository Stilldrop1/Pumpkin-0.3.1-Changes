//! Chunks that plugins keep loaded, each with an owner and an optional time limit.

use std::collections::BTreeMap;
use std::path::Path;

use pumpkin_nbt::{compound::NbtCompound, tag::NbtTag};
use pumpkin_util::math::vector2::Vector2;
use pumpkin_world::world_info::data_files::read_saved_data;
use tracing::warn;

use crate::world::World;

pub(in crate::world) const SAVE_FILE: &str = "pumpkin_held_chunks.dat";

/// The ticks left for every owner and chunk, `None` until released.
#[derive(Default)]
pub(in crate::world) struct HeldChunks(BTreeMap<(String, i32, i32), Option<u32>>);

impl HeldChunks {
    pub fn read(dimension_folder: &Path) -> Self {
        read_saved_data(dimension_folder, SAVE_FILE)
            .unwrap_or_else(|error| {
                warn!("Failed to read the chunks held by plugins: {error}");
                None
            })
            .map_or_else(Self::default, |data| Self::from_save_data(&data))
    }

    fn from_save_data(data: &NbtCompound) -> Self {
        let held = data.get_list("chunks").unwrap_or_default().iter();
        Self(
            held.filter_map(|tag| {
                let NbtTag::Compound(chunk) = tag else {
                    return None;
                };
                let key = (
                    chunk.get_string("owner")?.to_owned(),
                    chunk.get_int("x")?,
                    chunk.get_int("z")?,
                );
                let ticks = chunk.get_int("ticks").and_then(|t| u32::try_from(t).ok());
                Some((key, ticks))
            })
            .collect(),
        )
    }

    pub fn to_save_data(&self) -> NbtCompound {
        let chunks = self
            .0
            .iter()
            .map(|((owner, x, z), ticks)| {
                let mut chunk = NbtCompound::new();
                chunk.put_string("owner", owner.clone());
                chunk.put_int("x", *x);
                chunk.put_int("z", *z);
                if let Some(ticks) = ticks {
                    chunk.put_int("ticks", i32::try_from(*ticks).unwrap_or(i32::MAX));
                }
                NbtTag::Compound(chunk)
            })
            .collect();
        let mut data = NbtCompound::new();
        data.put_list("chunks", chunks);
        data
    }

    pub fn chunks(&self) -> impl Iterator<Item = Vector2<i32>> {
        self.0.keys().map(|(_, x, z)| Vector2::new(*x, *z))
    }

    /// Removes every entry that `keep` rejects and returns the chunks of those.
    fn retain(
        &mut self,
        mut keep: impl FnMut(&str, Vector2<i32>, &mut Option<u32>) -> bool,
    ) -> Vec<Vector2<i32>> {
        let mut released = Vec::new();
        self.0.retain(|(owner, x, z), ticks| {
            let pos = Vector2::new(*x, *z);
            let kept = keep(owner, pos, ticks);
            if !kept {
                released.push(pos);
            }
            kept
        });
        released
    }
}

impl World {
    /// Keeps a chunk loaded and ticking for `owner`, for `ticks` or until it is released. Holding
    /// it again replaces the time. This also lasts through a restart.
    pub fn hold_chunk(&self, owner: &str, pos: Vector2<i32>, ticks: Option<u32>) {
        let previous = self
            .held_chunks
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .0
            .insert((owner.to_owned(), pos.x, pos.y), ticks);
        if previous.is_none() {
            let mut loading = self
                .level
                .chunk_loading
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            loading.add_ticking_ticket(pos);
            loading.send_change();
        }
    }

    /// Releases a chunk that `owner` holds. Returns whether it held it.
    pub fn release_chunk(&self, owner: &str, pos: Vector2<i32>) -> bool {
        self.retain_held_chunks(|held_by, chunk, _| held_by != owner || chunk != pos)
    }

    /// Releases all chunks of the owners that `keep` rejects.
    pub fn retain_chunk_owners(&self, keep: impl Fn(&str) -> bool) {
        self.retain_held_chunks(|owner, _, _| keep(owner));
    }

    pub(in crate::world) fn tick_held_chunks(&self) {
        self.retain_held_chunks(|_, _, ticks| match ticks {
            Some(0) => false,
            Some(ticks) => {
                *ticks -= 1;
                true
            }
            None => true,
        });
    }

    fn retain_held_chunks(
        &self,
        keep: impl FnMut(&str, Vector2<i32>, &mut Option<u32>) -> bool,
    ) -> bool {
        let released = self
            .held_chunks
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .retain(keep);
        if released.is_empty() {
            return false;
        }
        let mut loading = self
            .level
            .chunk_loading
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        for pos in released {
            loading.remove_ticking_ticket(pos);
        }
        loading.send_change();
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entity::ai::test_support;
    use pumpkin_world::chunk_system::ChunkLoading;

    /// Whether the chunk is held, ticks and has a loading ticket.
    fn is_held(world: &std::sync::Arc<World>, pos: Vector2<i32>) -> bool {
        world.update_active_chunks();
        let ticking = world
            .active_chunks
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .contains(&pos);
        let loading = world
            .level
            .chunk_loading
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let ticket = loading
            .ticket
            .get(&pos)
            .is_some_and(|levels| levels.contains(&ChunkLoading::TICKING_CHUNK_LEVEL));
        assert_eq!(ticking, ticket);
        ticket
    }

    #[tokio::test]
    async fn a_held_chunk_stays_until_its_time_ends_or_its_owner_goes()
    -> Result<(), Box<dyn std::error::Error>> {
        let folder = tempfile::tempdir()?;
        let world = test_support::world(&folder);
        let timed = Vector2::new(100, 100);
        let shared = Vector2::new(200, 200);
        world.hold_chunk("a", timed, Some(5));
        world.hold_chunk("a", shared, None);
        world.hold_chunk("b", shared, None);
        for _ in 0..3 {
            world.tick_held_chunks();
        }

        // The time and the owners last through a save, without a clean stop.
        world.save().await?;
        let copy = tempfile::tempdir()?;
        let data = "dimensions/minecraft/overworld/data/minecraft";
        std::fs::create_dir_all(copy.path().join(data))?;
        std::fs::copy(
            folder.path().join(data).join(SAVE_FILE),
            copy.path().join(data).join(SAVE_FILE),
        )?;
        world.level.shutdown().await;
        let world = test_support::world(&copy);

        crate::test_support::load_around(&world, timed);
        crate::test_support::load_around(&world, shared);
        assert!(is_held(&world, timed));
        world.tick_held_chunks();
        world.tick_held_chunks();
        assert!(is_held(&world, timed));
        world.tick_held_chunks();
        assert!(!is_held(&world, timed));

        // Another owner still needs the shared chunk, and holding it twice counts once.
        world.hold_chunk("a", shared, None);
        assert!(world.release_chunk("a", shared));
        assert!(!world.release_chunk("a", shared));
        assert!(is_held(&world, shared));
        world.retain_chunk_owners(|owner| owner != "b");
        assert!(!is_held(&world, shared));
        world.level.shutdown().await;
        Ok(())
    }
}
