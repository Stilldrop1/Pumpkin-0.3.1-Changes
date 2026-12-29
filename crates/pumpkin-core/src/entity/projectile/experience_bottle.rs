use std::sync::RwLock;
use std::sync::atomic::Ordering;

use crate::entity::experience_orb::ExperienceOrbEntity;
use crate::entity::projectile::owner::ProjectileOwner;
use crate::entity::projectile::{ProjectileHit, ThrownItemEntity};
use crate::entity::{Entity, EntityBase};
use crate::plugin::api::events::entity::exp_bottle::ExpBottleEvent;
use crate::server::Server;
use pumpkin_data::item::Item;
use pumpkin_data::item_stack::ItemStack;
use pumpkin_data::world::WorldEvent;
use pumpkin_protocol::codec::item_stack_seralizer::ItemStackSerializer;
use pumpkin_util::math::position::BlockPos;
use rand::RngExt;

const GRAVITY: f64 = 0.07;
const WATER_COLOR: i32 = -13_083_194; // 0xFF385DC6

pub struct ExperienceBottleEntity {
    pub thrown: ThrownItemEntity,
    pub item_stack: RwLock<ItemStack>,
}

impl ExperienceBottleEntity {
    pub fn new(entity: Entity) -> Self {
        Self {
            thrown: ThrownItemEntity {
                entity,
                owner: ProjectileOwner::none(),
                gravity: GRAVITY,
            },
            item_stack: RwLock::new(ItemStack::new(1, &Item::EXPERIENCE_BOTTLE)),
        }
    }

    pub fn new_shot(entity: Entity, shooter: &Entity) -> Self {
        Self {
            thrown: ThrownItemEntity::new(entity, shooter, GRAVITY),
            item_stack: RwLock::new(ItemStack::new(1, &Item::EXPERIENCE_BOTTLE)),
        }
    }

    pub fn set_item_stack(&self, item_stack: ItemStack) {
        let mut write = self
            .item_stack
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        *write = item_stack;
    }
}

impl EntityBase for ExperienceBottleEntity {
    fn get_projectile_owner(&self) -> Option<&ProjectileOwner> {
        Some(&self.thrown.owner)
    }

    fn init_data_tracker(&self) {
        let entity = self.get_entity();
        let stack = self
            .item_stack
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner);

        entity.set_synced_data(
            pumpkin_data::tracked_data::experience_bottle::ITEM_STACK,
            ItemStackSerializer::from(stack.clone()),
        );
    }

    fn tick(&self, caller: &dyn EntityBase, server: &Server) {
        self.thrown.process_tick(caller, server);
    }

    fn get_entity(&self) -> &Entity {
        self.thrown.get_entity()
    }

    fn get_living_entity(&self) -> Option<&crate::entity::living::LivingEntity> {
        None
    }

    fn on_hit(&self, hit: ProjectileHit) {
        let entity = self.get_entity();
        let world = entity.world.load();
        let hit_pos = hit.hit_pos();
        let block_pos = BlockPos::floored(hit_pos.x, hit_pos.y, hit_pos.z);

        let mut xp_count = {
            let mut rng = rand::rng();
            3 + rng.random_range(0..5) + rng.random_range(0..5)
        };
        let show_effect = if let Some(event) = world.plugin_event(|| {
            ExpBottleEvent::new(entity.entity_id, xp_count as i32, block_pos, true)
        }) {
            if event.cancelled {
                return;
            }
            xp_count = event.experience.max(0) as u32;
            event.show_effect
        } else {
            true
        };

        if show_effect {
            world.sync_world_event(
                WorldEvent::ParticlesSpellPotionSplash,
                block_pos,
                WATER_COLOR,
            );
            if !entity.silent.load(Ordering::Relaxed) {
                world.sync_world_event(WorldEvent::SoundSpellPotionSplash, block_pos, 0);
            }
        }

        ExperienceOrbEntity::spawn(&world, hit_pos, xp_count);
    }

    fn cast_any(&self) -> &dyn std::any::Any {
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        plugin::{BoxFuture, EventPriority, EventRwHandler},
        test_support::TestServer,
    };
    use pumpkin_data::{BlockDirection, dimension::Dimension, entity::EntityType};
    use pumpkin_util::math::vector3::Vector3;
    use std::sync::Arc;

    /// Empties the bottle with this id and puts one point in every other.
    struct Refill(i32);

    impl EventRwHandler<ExpBottleEvent> for Refill {
        fn handle<'a>(
            &'a self,
            _: &'a Arc<Server>,
            event: &'a mut ExpBottleEvent,
        ) -> BoxFuture<'a, ()> {
            Box::pin(async move {
                assert!((3..=11).contains(&event.experience));
                assert_eq!(event.location, BlockPos::new(8, 64, 8));
                event.cancelled = event.entity_id == self.0;
                event.experience = 1;
            })
        }
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_plugin_decides_what_an_experience_bottle_holds() {
        let server = TestServer::new();
        let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
        let pos = Vector3::new(8.5, 64.5, 8.5);
        let bottle = || {
            let entity = Entity::new(world.clone(), pos, &EntityType::EXPERIENCE_BOTTLE);
            ExperienceBottleEntity::new(entity)
        };
        let (empty, other) = (bottle(), bottle());
        server.plugin_manager.register_blocking(
            Arc::new(Refill(empty.get_entity().entity_id)),
            EventPriority::Normal,
            None,
        );
        let break_bottle = |bottle: &ExperienceBottleEntity| {
            bottle.on_hit(ProjectileHit::Block {
                pos: BlockPos::new(8, 63, 8),
                face: BlockDirection::Up,
                hit_pos: pos,
                normal: Vector3::new(0.0, 1.0, 0.0),
                world_border: false,
            });
            let entities = world.entities.load();
            let orbs = entities
                .iter()
                .filter_map(|entity| entity.cast_any().downcast_ref::<ExperienceOrbEntity>());
            orbs.map(ExperienceOrbEntity::experience_amount)
                .sum::<u32>()
        };
        assert_eq!(break_bottle(&empty), 0);
        assert_eq!(break_bottle(&other), 1);
    }
}
