use crate::entity::projectile::owner::ProjectileOwner;
use crate::item::thrown;
use pumpkin_data::mod_items::Throw;
use pumpkin_nbt::compound::NbtCompound;
use pumpkin_util::math::vector3::Vector3;

use crate::entity::projectile::ProjectileHit;
use crate::{
    entity::{Entity, EntityBase, projectile::ThrownItemEntity},
    server::Server,
};
use pumpkin_data::damage::DamageType;
use pumpkin_data::entity::{EntityStatus, EntityType};
use pumpkin_data::item::Item;
use pumpkin_data::item_stack::ItemStack;
use pumpkin_protocol::bedrock::server::actor_event::ActorEventID;
use pumpkin_protocol::codec::item_stack_seralizer::ItemStackSerializer;
use std::sync::RwLock;

const GRAVITY: f64 = 0.03;

pub struct SnowballEntity {
    pub thrown: ThrownItemEntity,
    pub item_stack: RwLock<ItemStack>,
}

impl SnowballEntity {
    pub fn new(entity: Entity) -> Self {
        let thrown = ThrownItemEntity {
            entity,
            owner: ProjectileOwner::none(),
            gravity: GRAVITY,
        };

        Self {
            thrown,
            item_stack: RwLock::new(ItemStack::new(1, &Item::SNOWBALL)),
        }
    }

    pub fn new_shot(entity: Entity, shooter: &Entity) -> Self {
        let thrown = ThrownItemEntity::new(entity, shooter, GRAVITY);
        Self {
            thrown,
            item_stack: RwLock::new(ItemStack::new(1, &Item::SNOWBALL)),
        }
    }

    pub fn set_item_stack(&self, item_stack: ItemStack) {
        *self
            .item_stack
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = item_stack;
    }

    #[must_use]
    pub fn item(&self) -> ItemStack {
        self.item_stack
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }
}

/// Changes the velocity so that the gravity and the drag of a snowball, which come next, end in
/// the ones of the item.
pub(crate) fn prepare(velocity: Vector3<f64>, rules: &Throw, falls: bool) -> Vector3<f64> {
    let (own, usual) = if falls {
        (rules.gravity, GRAVITY)
    } else {
        (0.0, 0.0)
    };
    let fallen = velocity - Vector3::new(0.0, own, 0.0);
    fallen * (rules.drag / super::AIR_INERTIA) + Vector3::new(0.0, usual, 0.0)
}

impl EntityBase for SnowballEntity {
    fn get_projectile_owner(&self) -> Option<&ProjectileOwner> {
        Some(&self.thrown.owner)
    }

    fn init_data_tracker(&self) {
        self.get_entity().set_synced_data(
            pumpkin_data::tracked_data::snowball::ITEM_STACK,
            ItemStackSerializer::from(self.item()),
        );
    }

    fn write_custom_nbt(&self, nbt: &mut NbtCompound) {
        if let Some(item) = self.item().to_nbt() {
            nbt.put_compound("Item", item);
        }
    }

    fn read_custom_nbt(&self, nbt: &NbtCompound) {
        let item = nbt.get_compound("Item");
        if let Some(item) = item.and_then(ItemStack::read_item_stack) {
            self.set_item_stack(item);
        }
    }

    fn tick(&self, caller: &dyn EntityBase, server: &Server) {
        if let Some(rules) = thrown::rules(&self.item()) {
            let entity = self.get_entity();
            let velocity = entity.velocity.load();
            let falls = !entity.has_no_gravity();
            entity.velocity.store(prepare(velocity, rules, falls));
        }
        self.thrown.process_tick(caller, server);
    }

    fn get_entity(&self) -> &Entity {
        self.thrown.get_entity()
    }

    fn get_living_entity(&self) -> Option<&crate::entity::living::LivingEntity> {
        None
    }
    fn cast_any(&self) -> &dyn std::any::Any {
        self
    }

    fn on_hit(&self, hit: crate::entity::projectile::ProjectileHit) {
        let world = self.get_entity().world.load();

        if let Some(rules) = thrown::rules(&self.item()) {
            thrown::land(self, rules, &hit);
        } else if let ProjectileHit::Entity {
            ref entity,
            hit_pos,
            ..
        } = hit
        {
            let is_blaze = entity.get_entity().entity_type.id == EntityType::BLAZE.id;
            let damage = if is_blaze { 3.0 } else { 0.0 };
            let owner = self.thrown.owner.get(&world);
            let was_hurt = entity.damage_with_context(
                entity.as_ref(),
                damage,
                DamageType::THROWN,
                Some(hit_pos),
                Some(self),
                owner.as_deref(),
            );
            if was_hurt && damage > 0.0 && entity.get_living_entity().is_some() {
                crate::enchantment::EnchantmentHelper::on_post_attack_with_item_source(
                    entity.as_ref(),
                    Some(&self.item()),
                    owner.as_deref(),
                    Some(self),
                    DamageType::THROWN,
                );
            }
        }
        world.send_entity_status(self.get_entity(), EntityStatus::Death, ActorEventID::Death);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entity::ai::test_support::server;
    use crate::entity::projectile::{HitOutcome, hit_target_or_deflect_self};
    use crate::entity::{
        ai::test_support::world, mob::blaze::BlazeEntity, passive::snow_golem::SnowGolemEntity,
    };
    use crate::plugin::api::events::entity::{
        projectile_hit::ProjectileHitEvent, projectile_launch::ProjectileLaunchEvent,
    };
    use crate::plugin::{EventPriority, EventRwHandler};
    use crate::server::Server;
    use futures::future::BoxFuture;
    use pumpkin_data::dimension::Dimension;
    use pumpkin_util::math::vector3::Vector3;
    use pumpkin_world::chunk::ChunkData;
    use std::sync::Arc;
    type TestResult = Result<(), Box<dyn std::error::Error>>;

    struct Peaceful;

    macro_rules! refuse {
        ($event:ty) => {
            impl EventRwHandler<$event> for Peaceful {
                fn handle<'a>(
                    &'a self,
                    _server: &'a Arc<Server>,
                    event: &'a mut $event,
                ) -> BoxFuture<'a, ()> {
                    Box::pin(async move { event.cancelled = true })
                }
            }
        };
    }
    refuse!(ProjectileHitEvent);
    refuse!(ProjectileLaunchEvent);

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn plugins_stop_a_snowball() -> TestResult {
        let folder = tempfile::tempdir()?;
        let server = server(&folder).await?;
        let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
        let position = Vector3::new(4.5, 70.0, 4.5);
        let chunk = ChunkData::empty_sync(0, 0);
        let place = position.to_block_pos().chunk_position();
        world.level.loaded_chunks.insert(place, chunk);
        let shooter = Entity::new(world.clone(), position, &EntityType::SNOW_GOLEM);
        let throw = || {
            let entity = Entity::new(world.clone(), position, &EntityType::SNOWBALL);
            Arc::new(SnowballEntity::new_shot(entity, &shooter))
        };
        let hit = || ProjectileHit::Entity {
            entity: BlazeEntity::new(Entity::new(world.clone(), position, &EntityType::BLAZE)),
            hit_pos: position,
            normal: Vector3::new(0.0, 1.0, 0.0),
        };
        let snowball = throw();
        assert!(world.spawn_entity(snowball.clone()));
        let outcome = || hit_target_or_deflect_self(snowball.as_ref(), hit(), &server);
        assert_eq!(outcome(), HitOutcome::Hit);

        let listener = Arc::new(Peaceful);
        let plugins = &server.plugin_manager;
        let normal = EventPriority::Normal;
        plugins.register_blocking::<ProjectileHitEvent, _>(listener.clone(), normal.clone(), None);
        plugins.register_blocking::<ProjectileLaunchEvent, _>(listener, normal, None);
        assert_eq!(outcome(), HitOutcome::Ignored);
        assert!(!world.spawn_entity(throw()));
        server.shutdown().await;
        Ok(())
    }

    #[tokio::test]
    async fn snowball_damage_records_the_golem_as_attacker() -> TestResult {
        let folder = tempfile::tempdir()?;
        let world = world(&folder);
        let owner = SnowGolemEntity::new(Entity::new(
            world.clone(),
            Vector3::new(0.5, 64.0, 0.5),
            &EntityType::SNOW_GOLEM,
        ));
        world.spawn_entity(owner.clone());
        let target = BlazeEntity::new(Entity::new(
            world.clone(),
            Vector3::new(4.5, 64.0, 0.5),
            &EntityType::BLAZE,
        ));
        let snowball = SnowballEntity::new_shot(
            Entity::new(world.clone(), Vector3::default(), &EntityType::SNOWBALL),
            owner.get_entity(),
        );
        snowball.on_hit(ProjectileHit::Entity {
            entity: target.clone(),
            hit_pos: target.get_entity().pos.load(),
            normal: Vector3::new(-1.0, 0.0, 0.0),
        });
        assert_eq!(
            target.entity.living_entity.get_last_damage_source(),
            Some((DamageType::THROWN, owner.get_entity().entity_id))
        );
        world.level.shutdown().await;
        Ok(())
    }
}
