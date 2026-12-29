//! Launching a projectile where a player looks, without using an item.

use super::ThrownItemEntity;
use super::arrow::{ArrowEntity, ArrowPickup};
use super::egg::EggEntity;
use super::ender_pearl::EnderPearlEntity;
use super::fireball::FireballEntity;
use super::firework_rocket::FireworkRocketEntity;
use super::small_fireball::SmallFireballEntity;
use super::snowball::SnowballEntity;
use super::splash_potion::SplashPotionEntity;
use super::trident::TridentEntity;
use super::wind_charge::{WIND_CHARGE_GRAVITY, WindChargeEntity};
use crate::entity::player::Player;
use crate::entity::{Entity, EntityBase};
use pumpkin_data::entity::EntityType;
use pumpkin_data::item::Item;
use pumpkin_data::item_stack::ItemStack;
use pumpkin_util::math::vector3::Vector3;
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProjectileKind {
    Arrow,
    Snowball,
    Egg,
    EnderPearl,
    SplashPotion,
    Fireball,
    SmallFireball,
    Trident,
    WindCharge,
}

impl ProjectileKind {
    const fn entity_type(self) -> &'static EntityType {
        match self {
            Self::Arrow => &EntityType::ARROW,
            Self::Snowball => &EntityType::SNOWBALL,
            Self::Egg => &EntityType::EGG,
            Self::EnderPearl => &EntityType::ENDER_PEARL,
            Self::SplashPotion => &EntityType::SPLASH_POTION,
            Self::Fireball => &EntityType::FIREBALL,
            Self::SmallFireball => &EntityType::SMALL_FIREBALL,
            Self::Trident => &EntityType::TRIDENT,
            Self::WindCharge => &EntityType::WIND_CHARGE,
        }
    }
}

impl Player {
    /// Launches a projectile from the eyes of this player, as fast as the item does it.
    /// An arrow flies like one from a fully drawn bow.
    ///
    /// Returns `None` if a plugin cancelled it.
    pub fn launch_projectile(&self, kind: ProjectileKind) -> Option<Arc<dyn EntityBase>> {
        let shooter = self.get_entity();
        let (yaw, pitch) = self.rotation();
        let look = Vector3::rotation_vector(f64::from(pitch), f64::from(yaw));
        let entity = Entity::new(self.world(), self.eye_position(), kind.entity_type());
        let projectile: Arc<dyn EntityBase> = match kind {
            ProjectileKind::Arrow => {
                let item = ItemStack::new(1, &Item::ARROW);
                let arrow = ArrowEntity::new_shot(entity, shooter, &item, ArrowPickup::Allowed);
                arrow.set_velocity_from_rotation(pitch, yaw, 0.0, 3.0, 1.0);
                Arc::new(arrow)
            }
            ProjectileKind::Trident => {
                let item = ItemStack::new(1, &Item::TRIDENT);
                let trident = TridentEntity::new_shot(entity, shooter, item, ArrowPickup::Allowed);
                trident.shoot_from_rotation(shooter, pitch, yaw, 0.0, 2.5, 1.0);
                Arc::new(trident)
            }
            ProjectileKind::Snowball => {
                let snowball = SnowballEntity::new_shot(entity, shooter);
                snowball.thrown.set_velocity_from(pitch, yaw, 0.0, 1.5, 1.0);
                Arc::new(snowball)
            }
            ProjectileKind::Egg => {
                let egg = EggEntity::new_shot(entity, shooter);
                egg.thrown.set_velocity_from(pitch, yaw, 0.0, 1.5, 1.0);
                Arc::new(egg)
            }
            ProjectileKind::EnderPearl => {
                let pearl = EnderPearlEntity::new_shot(entity, shooter);
                pearl.thrown.set_velocity_from(pitch, yaw, 0.0, 1.5, 1.0);
                Arc::new(pearl)
            }
            ProjectileKind::SplashPotion => {
                let potion = SplashPotionEntity::new_shot(entity, shooter);
                potion.thrown.set_velocity_from(pitch, yaw, -20.0, 0.5, 1.0);
                Arc::new(potion)
            }
            ProjectileKind::WindCharge => {
                let thrown = ThrownItemEntity::owned(entity, shooter, WIND_CHARGE_GRAVITY);
                thrown.set_velocity_from(pitch, yaw, 0.0, 1.5, 1.0);
                Arc::new(WindChargeEntity::new_normal(thrown))
            }
            ProjectileKind::Fireball => Arc::new(FireballEntity::new_shot(entity, shooter, look)),
            ProjectileKind::SmallFireball => {
                Arc::new(SmallFireballEntity::new_shot(entity, shooter, look))
            }
        };
        self.world()
            .spawn_entity(projectile.clone())
            .then_some(projectile)
    }

    /// Launches a firework rocket from the eyes of this player, like a crossbow does.
    ///
    /// Returns `None` if `rocket` is not a firework rocket or a plugin cancelled it.
    pub fn launch_firework(&self, rocket: &ItemStack) -> Option<Arc<dyn EntityBase>> {
        if rocket.is_empty() || rocket.item.id != Item::FIREWORK_ROCKET.id {
            return None;
        }
        let (yaw, pitch) = self.rotation();
        let position = self.eye_position();
        let entity = Entity::new(self.world(), position, &EntityType::FIREWORK_ROCKET);
        let stack = rocket.copy_with_count(1);
        let rocket = FireworkRocketEntity::new_shot_at_angle(entity, self.get_entity(), stack);
        rocket.entity.set_velocity_from(pitch, yaw, 0.0, 1.6, 1.0);
        let rocket: Arc<dyn EntityBase> = Arc::new(rocket);
        self.world().spawn_entity(rocket.clone()).then_some(rocket)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entity::ai::test_support;
    use crate::test_support::TestServer;
    use pumpkin_data::dimension::Dimension;

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn projectiles_fly_where_the_player_looks() -> Result<(), Box<dyn std::error::Error>> {
        let server = TestServer::new();
        let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
        let (player, _peer) = test_support::java_sound_recipient(&server, &world, "Shooter")?;
        // South, a bit up.
        player.get_entity().set_rotation(0.0, -10.0);

        for kind in [
            ProjectileKind::Arrow,
            ProjectileKind::Snowball,
            ProjectileKind::Egg,
            ProjectileKind::EnderPearl,
            ProjectileKind::SplashPotion,
            ProjectileKind::Fireball,
            ProjectileKind::SmallFireball,
            ProjectileKind::Trident,
            ProjectileKind::WindCharge,
        ] {
            let projectile = player.launch_projectile(kind).ok_or("nothing launched")?;
            let entity = projectile.get_entity();
            assert_eq!(entity.entity_type, kind.entity_type());
            let velocity = entity.velocity.load();
            assert!(velocity.z > velocity.x.abs(), "{kind:?}: {velocity:?}");
        }
        assert!(
            player
                .launch_firework(&ItemStack::new(1, &Item::STICK))
                .is_none()
        );
        let rocket = ItemStack::new(1, &Item::FIREWORK_ROCKET);
        assert!(player.launch_firework(&rocket).is_some());
        Ok(())
    }
}
