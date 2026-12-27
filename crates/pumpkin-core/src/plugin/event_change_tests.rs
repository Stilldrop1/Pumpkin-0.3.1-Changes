//! What a plugin changes in an event has to count.

use std::sync::Arc;

use futures::future::BoxFuture;
use pumpkin_data::{Block, dimension::Dimension, entity::EntityType};
use pumpkin_util::math::position::BlockPos;
use pumpkin_world::{chunk::ChunkData, world::BlockFlags};

use super::api::events::Payload;
use super::api::events::entity::{
    entity_change_block::EntityChangeBlockEvent, explosion_prime::ExplosionPrimeEvent,
};
use super::{EventPriority, EventRwHandler};
use crate::block::blocks::tnt::TNTBlock;
use crate::entity::ai::test_support;
use crate::entity::falling::FallingEntity;
use crate::server::Server;

type TestResult = Result<(), Box<dyn std::error::Error>>;

struct Change<F>(F);

impl<E: Payload, F: Fn(&mut E) + Send + Sync> EventRwHandler<E> for Change<F> {
    fn handle<'a>(&'a self, _: &'a Arc<Server>, event: &'a mut E) -> BoxFuture<'a, ()> {
        (self.0)(event);
        Box::pin(std::future::ready(()))
    }
}

/// A plugin that changes every event of this kind.
fn change<E: Payload + Send + Sync + 'static>(
    server: &Server,
    how: impl Fn(&mut E) + Send + Sync + 'static,
) {
    server.plugin_manager.register_blocking::<E, _>(
        Arc::new(Change(how)),
        EventPriority::Normal,
        None,
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_changed_block_and_blast_count() -> TestResult {
    let folder = tempfile::tempdir()?;
    let server = test_support::server(&folder).await?;
    let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
    change(&server, |event: &mut EntityChangeBlockEvent| {
        event.new_block = "minecraft:glass".to_owned();
    });
    change(&server, |event: &mut ExplosionPrimeEvent| {
        event.radius = 7.0;
    });

    let pos = BlockPos::new(8, 64, 8);
    let chunk = ChunkData::empty_sync(0, 0);
    world
        .level
        .loaded_chunks
        .insert(pos.chunk_position(), chunk);
    let sand = Block::SAND.default_state.id;
    world.set_block_state(&pos, sand, BlockFlags::empty());
    assert!(FallingEntity::replace_spawn(&world, pos, sand).is_some());
    assert_eq!(world.get_block(&pos), &Block::GLASS);

    let pos = BlockPos::new(4, 64, 4);
    let tnt = Block::TNT.default_state.id;
    world.set_block_state(&pos, tnt, BlockFlags::empty());
    assert!(TNTBlock::prime(&world, &pos));
    let entities = world.entities.load();
    let primed = entities
        .iter()
        .find(|entity| entity.get_entity().entity_type == &EntityType::TNT)
        .ok_or("no lit TNT")?;
    let mut saved = pumpkin_nbt::compound::NbtCompound::new();
    primed.write_nbt(&mut saved);
    assert_eq!(saved.get_float("explosion_power"), Some(7.0));
    Ok(())
}
