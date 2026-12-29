use std::sync::Arc;
use std::sync::atomic::Ordering;

use pumpkin_data::block_properties::WhiteBedLikeProperties;
use pumpkin_data::entity::{EntityPose, EntityType};
use pumpkin_data::tag::{Block as BlockTag, Taggable};
use pumpkin_data::tracked_data;
use pumpkin_data::{Block, BlockState, BlockStateId};
use pumpkin_util::math::boundingbox::BoundingBox;
use pumpkin_util::math::position::BlockPos;
use pumpkin_util::math::vector3::Vector3;

use crate::block::blocks::bed::BedBlock;
use crate::entity::EntityBase;
use crate::entity::ai::brain::memory::types;
use crate::world::World;

use super::VillagerEntity;

const ADJUST_HEIGHT: f64 = 0.125;

impl VillagerEntity {
    #[must_use]
    pub fn is_sleeping(&self) -> bool {
        self.sleeping_pos
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .is_some()
    }

    pub fn start_sleeping(&self, bed_pos: BlockPos) -> bool {
        let world = self.get_entity().world.load();
        let (block, state) = world.get_block_and_state(&bed_pos);
        let Some(lying) = lying_pos(bed_pos, block, state) else {
            return false;
        };
        self.get_entity().set_pos(lying);
        BedBlock::set_occupied(true, &world, block, &bed_pos, state.id);
        self.get_entity().set_pose(EntityPose::Sleeping);
        self.get_entity()
            .set_synced_data(tracked_data::villager::SLEEPING_POS_ID, Some(bed_pos));
        self.get_entity().set_velocity(Vector3::default());
        *self
            .sleeping_pos
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(bed_pos);
        true
    }

    pub fn stop_sleeping(&self) {
        let world = self.get_entity().world.load();
        let bed_pos = self
            .sleeping_pos
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take();
        if let Some(bed_pos) = bed_pos
            && let Some(state_id) = world.get_block_state_id_if_loaded(&bed_pos)
        {
            let block = Block::from_state_id(state_id);
            if block.has_tag(&BlockTag::MINECRAFT_BEDS) {
                self.release_bed(&world, block, &bed_pos, state_id);

                BedBlock::stand_up(self.get_entity(), &world, &bed_pos, state_id);
            }
        }

        let position = self.get_entity().pos.load();
        self.get_entity().set_pose(EntityPose::Standing);
        self.get_entity().set_pos(position);
        self.get_entity()
            .set_synced_data(tracked_data::villager::SLEEPING_POS_ID, None::<BlockPos>);
    }

    /// Vanilla `LivingEntity.readAdditionalSaveData` for `sleeping_pos`.
    pub(super) fn restore_sleeping_pos(&self, bed_pos: BlockPos) {
        let entity = self.get_entity();
        // A villager that is still loading only gets its saved state back. The first tick checks
        // the bed, so a spawn that is refused never touches the world.
        if entity.first_tick.load(Ordering::Relaxed) {
            self.set_sleeping_pos(bed_pos);
            entity.restore_pose(EntityPose::Sleeping);
            return;
        }

        entity.set_pose(EntityPose::Sleeping);
        if entity.pose.load() != EntityPose::Sleeping {
            return;
        }
        let world = entity.world.load();
        // A `/data merge` that moves a sleeper to another bed frees the one it leaves.
        if let Some(previous) = self.set_sleeping_pos(bed_pos)
            && previous != bed_pos
            && let Some(state_id) = world.get_block_state_id_if_loaded(&previous)
        {
            let block = Block::from_state_id(state_id);
            if block.has_tag(&BlockTag::MINECRAFT_BEDS) {
                self.release_bed(&world, block, &previous, state_id);
            }
        }

        if !bed_chunk_loaded(&world, &bed_pos) {
            return;
        }
        let (block, state) = world.get_block_and_state(&bed_pos);
        if let Some(lying) = lying_pos(bed_pos, block, state) {
            entity.set_pos(lying);
            if !WhiteBedLikeProperties::from_state_id(state.id).occupied {
                BedBlock::set_occupied(true, &world, block, &bed_pos, state.id);
            }
        } else {
            self.stop_sleeping();
        }
    }

    /// Stores and syncs the bed, and returns the one it replaces.
    fn set_sleeping_pos(&self, bed_pos: BlockPos) -> Option<BlockPos> {
        self.get_entity()
            .set_synced_data(tracked_data::villager::SLEEPING_POS_ID, Some(bed_pos));
        self.sleeping_pos
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .replace(bed_pos)
    }

    /// `sleeping_pos` can come from NBT, so leave the bed occupied while someone else sleeps on
    /// either half of it.
    fn release_bed(
        &self,
        world: &Arc<World>,
        block: &Block,
        bed_pos: &BlockPos,
        state_id: BlockStateId,
    ) {
        let entity_id = self.get_entity().entity_id;
        let halves = [*bed_pos, BedBlock::other_half_pos(bed_pos, state_id)];
        let bed_box =
            BoundingBox::from_block(&halves[0]).minmax(&BoundingBox::from_block(&halves[1]));
        let other_sleeper = world
            .get_entities_of_type_at_box(&bed_box, |entity_type| {
                entity_type == &EntityType::VILLAGER
            })
            .iter()
            .filter(|entity| entity.get_entity().entity_id != entity_id)
            .filter_map(|entity| entity.cast_any().downcast_ref::<Self>())
            .any(|villager| {
                villager
                    .sleeping_pos
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .is_some_and(|pos| halves.contains(&pos))
            });
        let player_sleeping = world.players.load().iter().any(|player| {
            player
                .sleeping_bed_pos
                .load()
                .is_some_and(|pos| halves.contains(&pos))
        });
        if !other_sleeper && !player_sleeping {
            BedBlock::set_occupied(false, world, block, bed_pos, state_id);
        }
    }

    pub fn wake_up(&self) {
        self.stop_sleeping();
        let time = self
            .get_entity()
            .world
            .load()
            .level_time
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .world_age;
        self.mob_entity
            .with_brain(self, |brain| brain.set(types::LAST_WOKEN, time));
    }

    #[must_use]
    pub fn check_bed_exists(&self) -> bool {
        if !self.is_sleeping() {
            return false;
        }
        let Some(bed_pos) = *self
            .sleeping_pos
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
        else {
            return false;
        };
        let world = self.get_entity().world.load();
        // An unloaded bed reads as air, but it is not gone.
        if !bed_chunk_loaded(&world, &bed_pos) {
            return true;
        }
        let (block, state) = world.get_block_and_state(&bed_pos);
        block.has_tag(&BlockTag::MINECRAFT_BEDS) && BedBlock::get_sleep_height(state).is_some()
    }
}

fn bed_chunk_loaded(world: &World, bed_pos: &BlockPos) -> bool {
    world
        .level
        .is_chunk_loaded(&bed_pos.chunk_and_chunk_relative_position().0)
}

/// Where a villager lies on the bed at `bed_pos`, or `None` if it can't sleep on that block.
fn lying_pos(bed_pos: BlockPos, block: &Block, state: &BlockState) -> Option<Vector3<f64>> {
    if !block.has_tag(&BlockTag::MINECRAFT_BEDS) {
        return None;
    }
    BedBlock::get_sleep_height(state)
        .map(|height| bed_pos.to_f64().add_raw(0.0, height + ADJUST_HEIGHT, 0.0))
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::AtomicUsize;

    use pumpkin_data::dimension::Dimension;
    use pumpkin_nbt::compound::NbtCompound;
    use pumpkin_util::math::vector2::Vector2;
    use pumpkin_world::chunk::ChunkData;
    use pumpkin_world::world::BlockFlags;

    use super::*;
    use crate::entity::Entity;
    use crate::entity::ai::test_support::server;
    use crate::plugin::{
        BoxFuture, EventRwHandler,
        api::events::{EventPriority, entity::entity_pose_change::EntityPoseChangeEvent},
    };
    use crate::server::Server;

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn waking_from_a_restored_bed_keeps_it_occupied_for_its_sleeper()
    -> Result<(), Box<dyn std::error::Error>> {
        let folder = tempfile::tempdir()?;
        let server = server(&folder).await?;
        let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
        world
            .level
            .loaded_chunks
            .insert(Vector2::new(0, 0), ChunkData::empty_sync(0, 0));
        let bed = BlockPos(Vector3::new(8, 64, 8));
        world.set_block_state(&bed, Block::WHITE_BED.default_state.id, BlockFlags::empty());
        let occupied =
            || WhiteBedLikeProperties::from_state_id(world.get_block_state(&bed).id).occupied;

        let sleeper = VillagerEntity::new(Entity::new(
            world.clone(),
            bed.to_f64(),
            &EntityType::VILLAGER,
        ));
        world.spawn_entity(sleeper.clone());
        assert!(sleeper.start_sleeping(bed));

        let intruder = VillagerEntity::new(Entity::new(
            world.clone(),
            bed.to_f64(),
            &EntityType::VILLAGER,
        ));
        intruder
            .get_entity()
            .first_tick
            .store(false, Ordering::Relaxed);
        intruder.restore_sleeping_pos(bed);
        intruder.stop_sleeping();
        assert!(occupied());

        let other_half = BedBlock::other_half_pos(&bed, world.get_block_state(&bed).id);
        intruder.restore_sleeping_pos(other_half);
        intruder.stop_sleeping();
        assert!(occupied());

        sleeper.stop_sleeping();
        assert!(!occupied());
        server.shutdown().await;
        Ok(())
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_sleeping_villager_stays_asleep_after_save_and_load()
    -> Result<(), Box<dyn std::error::Error>> {
        let folder = tempfile::tempdir()?;
        let server = server(&folder).await?;
        let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
        world
            .level
            .loaded_chunks
            .insert(Vector2::new(0, 0), ChunkData::empty_sync(0, 0));
        let bed = BlockPos(Vector3::new(8, 64, 8));
        world.set_block_state(&bed, Block::WHITE_BED.default_state.id, BlockFlags::empty());
        let occupied =
            || WhiteBedLikeProperties::from_state_id(world.get_block_state(&bed).id).occupied;
        let villager = || {
            VillagerEntity::new(Entity::new(
                world.clone(),
                bed.to_f64(),
                &EntityType::VILLAGER,
            ))
        };

        let saved = villager();
        assert!(saved.start_sleeping(bed));
        let mut nbt = NbtCompound::new();
        saved.write_nbt(&mut nbt);

        let loaded = villager();
        loaded.read_nbt_non_mut(&nbt);
        assert!(loaded.is_sleeping());
        assert_eq!(loaded.get_entity().pose.load(), EntityPose::Sleeping);
        assert_eq!(
            loaded.get_entity().pos.load(),
            saved.get_entity().pos.load()
        );
        assert!(occupied());

        // Waking up has to free the bed, or no villager can sleep in it again.
        loaded.wake_up();
        assert!(!loaded.is_sleeping());
        assert!(!occupied());
        server.shutdown().await;
        Ok(())
    }

    struct VetoSleepingPose(Arc<AtomicUsize>);

    impl EventRwHandler<EntityPoseChangeEvent> for VetoSleepingPose {
        fn handle<'a>(
            &'a self,
            _server: &'a Arc<Server>,
            event: &'a mut EntityPoseChangeEvent,
        ) -> BoxFuture<'a, ()> {
            Box::pin(async move {
                self.0.fetch_add(1, Ordering::Relaxed);
                event.cancelled = true;
            })
        }
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn loading_restores_sleep_without_events_or_block_changes()
    -> Result<(), Box<dyn std::error::Error>> {
        let folder = tempfile::tempdir()?;
        let server = server(&folder).await?;
        let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
        let bed = BlockPos(Vector3::new(8, 64, 8));
        let villager = VillagerEntity::new(Entity::new(
            world.clone(),
            bed.to_f64(),
            &EntityType::VILLAGER,
        ));
        let events = Arc::new(AtomicUsize::new(0));
        server.plugin_manager.register_blocking(
            Arc::new(VetoSleepingPose(events.clone())),
            EventPriority::Normal,
            None,
        );

        villager.restore_sleeping_pos(bed);
        assert_eq!(events.load(Ordering::Relaxed), 0);
        assert_eq!(villager.get_entity().pose.load(), EntityPose::Sleeping);
        // The bed's chunk is not loaded yet, which is not the same as a missing bed.
        assert!(villager.check_bed_exists());

        world
            .level
            .loaded_chunks
            .insert(Vector2::new(0, 0), ChunkData::empty_sync(0, 0));
        assert!(!villager.check_bed_exists());
        world.set_block_state(&bed, Block::WHITE_BED.default_state.id, BlockFlags::empty());
        villager.restore_sleeping_pos(bed);
        assert!(villager.check_bed_exists());
        assert!(!WhiteBedLikeProperties::from_state_id(world.get_block_state(&bed).id).occupied);

        // A vetoed live edit leaves an awake villager alone.
        let awake = VillagerEntity::new(Entity::new(
            world.clone(),
            bed.to_f64(),
            &EntityType::VILLAGER,
        ));
        awake
            .get_entity()
            .first_tick
            .store(false, Ordering::Relaxed);
        awake.restore_sleeping_pos(bed);
        assert_eq!(events.load(Ordering::Relaxed), 1);
        assert!(!awake.is_sleeping());
        assert!(!WhiteBedLikeProperties::from_state_id(world.get_block_state(&bed).id).occupied);
        server.shutdown().await;
        Ok(())
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_live_edit_puts_the_sleeper_back_on_its_bed() -> Result<(), Box<dyn std::error::Error>>
    {
        let folder = tempfile::tempdir()?;
        let server = server(&folder).await?;
        let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
        world
            .level
            .loaded_chunks
            .insert(Vector2::new(0, 0), ChunkData::empty_sync(0, 0));
        let bed = BlockPos(Vector3::new(8, 64, 8));
        world.set_block_state(&bed, Block::WHITE_BED.default_state.id, BlockFlags::empty());
        let villager = VillagerEntity::new(Entity::new(
            world.clone(),
            bed.to_f64(),
            &EntityType::VILLAGER,
        ));
        villager
            .get_entity()
            .first_tick
            .store(false, Ordering::Relaxed);
        assert!(villager.start_sleeping(bed));
        let lying = villager.get_entity().pos.load();

        villager.get_entity().set_pos(lying.add_raw(5.0, 0.0, 0.0));
        villager.restore_sleeping_pos(bed);
        assert_eq!(villager.get_entity().pos.load(), lying);
        server.shutdown().await;
        Ok(())
    }
}
