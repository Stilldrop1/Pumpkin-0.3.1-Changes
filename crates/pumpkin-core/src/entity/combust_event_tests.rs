use std::sync::{Arc, Mutex, PoisonError, atomic::Ordering::Relaxed};

use pumpkin_data::{
    Block, Enchantment, damage::DamageType, dimension::Dimension, entity::EntityType, fluid::Fluid,
    item::Item, item_stack::ItemStack,
};
use pumpkin_util::math::{position::BlockPos, vector3::Vector3};
use pumpkin_world::{chunk::ChunkData, world::BlockFlags};

use super::{
    Entity, EntityBase,
    lightning::LightningBoltEntity,
    projectile::{ProjectileHit, arrow::ArrowEntity, small_fireball::SmallFireballEntity},
    r#type::from_type,
};
use crate::{
    enchantment::EnchantmentHelper,
    plugin::{
        BoxFuture, EventPriority, EventRwHandler,
        api::events::entity::{EntityCombustByBlockEvent, EntityCombustByEntityEvent},
    },
    server::Server,
    test_support::TestServer,
    world::World,
};

/// Cancels the first event, shortens the others to two seconds and remembers what it saw.
struct Combust<T>(Mutex<Vec<(i32, T, f32)>>);

fn cow_at(world: &Arc<World>, pos: BlockPos) -> Arc<dyn EntityBase> {
    world
        .level
        .loaded_chunks
        .insert(pos.chunk_position(), ChunkData::empty_sync(0, 0));
    let cow = from_type(
        &EntityType::COW,
        Vector3::new(8.5, 64.0, 8.5),
        world,
        uuid::Uuid::new_v4(),
    );
    cow.get_entity().fire_ticks.store(0, Relaxed);
    cow
}

impl EventRwHandler<EntityCombustByBlockEvent> for Combust<BlockPos> {
    fn handle<'a>(
        &'a self,
        _: &'a Arc<Server>,
        event: &'a mut EntityCombustByBlockEvent,
    ) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            let mut seen = self.0.lock().unwrap_or_else(PoisonError::into_inner);
            event.cancelled = seen.is_empty();
            seen.push((event.entity_id, event.combuster, event.duration));
            event.duration = 2.0;
        })
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_plugin_can_stop_and_change_burning_from_a_block() {
    let server = TestServer::new();
    let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
    let pos = BlockPos::new(8, 64, 8);
    let combust = Arc::new(Combust(Mutex::default()));
    server
        .plugin_manager
        .register_blocking(combust.clone(), EventPriority::Normal, None);
    for (block, seconds) in [
        (&Block::FIRE, 8.0),
        (&Block::LAVA_CAULDRON, 15.0),
        (&Block::LAVA, 15.0),
    ] {
        let cow = cow_at(&world, pos);
        let state = block.default_state;
        world.set_block_state(&pos, state.id, BlockFlags::empty());
        for fire_ticks in [0, 40] {
            if block == &Block::LAVA {
                world
                    .block_registry
                    .on_entity_collision_fluid(&Fluid::LAVA, cow.as_ref());
            } else {
                world.block_registry.on_entity_collision(
                    block,
                    &world,
                    cow.as_ref(),
                    &pos,
                    state,
                    &server,
                );
            }
            assert_eq!(cow.get_entity().fire_ticks.load(Relaxed), fire_ticks);
        }
        let id = cow.get_entity().entity_id;
        let seen = std::mem::take(&mut *combust.0.lock().unwrap_or_else(PoisonError::into_inner));
        assert_eq!(seen, [(id, pos, seconds); 2]);
    }
}

impl EventRwHandler<EntityCombustByEntityEvent> for Combust<i32> {
    fn handle<'a>(
        &'a self,
        _: &'a Arc<Server>,
        event: &'a mut EntityCombustByEntityEvent,
    ) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            let mut seen = self.0.lock().unwrap_or_else(PoisonError::into_inner);
            event.cancelled = seen.is_empty();
            seen.push((event.entity_id, event.combuster_id, event.duration));
            event.duration = 2.0;
        })
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_plugin_can_stop_and_change_burning_from_an_entity() {
    let server = TestServer::new();
    let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
    let pos = Vector3::new(8.5, 64.0, 8.5);
    let combust = Arc::new(Combust(Mutex::default()));
    server
        .plugin_manager
        .register_blocking(combust.clone(), EventPriority::Normal, None);
    let entity = |entity_type| Entity::new(world.clone(), pos, entity_type);
    let mut sword = ItemStack::new(1, &Item::DIAMOND_SWORD);
    sword.enchant(&Enchantment::FIRE_ASPECT, 1);
    let attacker = from_type(&EntityType::COW, pos, &world, uuid::Uuid::new_v4());
    let bolt = LightningBoltEntity::new(entity(&EntityType::LIGHTNING_BOLT));

    for (source, seconds) in [
        ("lightning", 8.0),
        ("arrow", 5.0),
        ("fireball", 5.0),
        ("sword", 4.0),
    ] {
        let mut expected = Vec::new();
        for fire_ticks in [0, 40] {
            // A hit that does no damage takes its fire back, so use an unhurt cow each time.
            let cow = cow_at(&world, BlockPos::floored_v(pos));
            let hit = || ProjectileHit::Entity {
                entity: cow.clone(),
                hit_pos: pos,
                normal: Vector3::default(),
            };
            let combuster = match source {
                "lightning" => {
                    cow.on_lightning_strike(cow.as_ref(), &bolt);
                    bolt.get_entity().entity_id
                }
                "arrow" => {
                    let arrow = ArrowEntity::new(entity(&EntityType::ARROW), None);
                    arrow
                        .get_entity()
                        .velocity
                        .store(Vector3::new(1.0, 0.0, 0.0));
                    arrow.get_entity().fire_ticks.store(100, Relaxed);
                    arrow.on_hit(hit());
                    arrow.get_entity().entity_id
                }
                "fireball" => {
                    let fireball = SmallFireballEntity::new(entity(&EntityType::SMALL_FIREBALL));
                    fireball.on_hit(hit());
                    fireball.get_entity().entity_id
                }
                _ => {
                    EnchantmentHelper::on_post_attack(
                        attacker.as_ref(),
                        cow.as_ref(),
                        &sword,
                        DamageType::MOB_ATTACK,
                    );
                    attacker.get_entity().entity_id
                }
            };
            expected.push((cow.get_entity().entity_id, combuster, seconds));
            let ticks = cow.get_entity().fire_ticks.load(Relaxed);
            assert_eq!(ticks, fire_ticks, "{source}");
        }
        let seen = std::mem::take(&mut *combust.0.lock().unwrap_or_else(PoisonError::into_inner));
        assert_eq!(seen, expected, "{source}");
    }
}
