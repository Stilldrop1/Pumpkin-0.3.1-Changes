use std::sync::Arc;

use crate::enchantment::EnchantmentHelper;
use crate::entity::player::Player;
use crate::entity::projectile::arrow::{ArrowEntity, ArrowPickup};
use crate::entity::{Entity, EntityBase, r#type::from_type};
use crate::item::is_like;
use crate::plugin::api::events::entity::entity_shoot_bow::EntityShootBowEvent;
use crate::world::World;
use pumpkin_data::entity::EntityType;
use pumpkin_data::item::Item;
use pumpkin_data::item_stack::ItemStack;
use pumpkin_data::mod_items;
use pumpkin_data::sound::Sound;
use pumpkin_inventory::screen_handler::ScreenHandler;
use uuid::Uuid;

/// Abstraction for projectile-firing weapons (Bow, Crossbow), matching vanilla `ProjectileWeaponItem`.
pub struct ProjectileWeaponItem;

impl ProjectileWeaponItem {
    pub const ARROW_SPEED_MULTIPLIER: f32 = 3.0;

    #[must_use]
    pub const fn is_arrow(item: &Item) -> bool {
        item.id == Item::ARROW.id
            || item.id == Item::TIPPED_ARROW.id
            || item.id == Item::SPECTRAL_ARROW.id
    }

    #[must_use]
    pub const fn is_arrow_or_firework(item: &Item) -> bool {
        Self::is_arrow(item) || item.id == Item::FIREWORK_ROCKET.id
    }

    /// Creates a projectile matching vanilla `ProjectileWeaponItem::createProjectile`.
    pub fn create_projectile(
        world: Arc<World>,
        shooter: &Entity,
        weapon: &ItemStack,
        projectile: &ItemStack,
        is_crit: bool,
        is_creative: bool,
    ) -> ArrowEntity {
        let arrow_entity = Entity::new(
            world,
            shooter.pos.load(),
            ArrowEntity::entity_type_for_item(projectile.item),
        );
        let pickup = if is_creative {
            ArrowPickup::CreativeOnly
        } else {
            ArrowPickup::Allowed
        };
        let arrow =
            ArrowEntity::new_shot_with_weapon(arrow_entity, shooter, projectile, weapon, pickup);
        if is_like(weapon.item, &Item::CROSSBOW) {
            arrow.set_sound_event(Sound::ItemCrossbowHit);
        }

        // Data-driven PROJECTILE_SPAWNED effects (e.g. Flame enchantment -> Ignite effect)
        arrow.apply_on_projectile_spawned(projectile);

        if is_crit {
            arrow.set_critical(true);
        }

        arrow
    }

    /// Draws ammo for projectile weapon matching vanilla `ProjectileWeaponItem::draw`.
    #[must_use]
    pub fn draw(weapon: &ItemStack, projectile: &ItemStack, is_creative: bool) -> Vec<ItemStack> {
        if projectile.item_count == 0 {
            return Vec::new();
        }

        let num_projectiles = EnchantmentHelper::process_projectile_count(weapon, 1);
        let mut drawn = Vec::with_capacity(num_projectiles);
        let projectile_copy = projectile.copy_with_count(1);

        for i in 0..num_projectiles {
            let drawn_stack = Self::use_ammo(
                weapon,
                if i == 0 { projectile } else { &projectile_copy },
                is_creative,
                i > 0,
            );
            if drawn_stack.item_count > 0 {
                drawn.push(drawn_stack);
            }
        }

        drawn
    }

    /// Handles ammo usage logic matching vanilla `ProjectileWeaponItem::useAmmo`.
    #[must_use]
    pub fn use_ammo(
        weapon: &ItemStack,
        projectile: &ItemStack,
        is_creative: bool,
        force_infinite: bool,
    ) -> ItemStack {
        let ammo_to_use = if force_infinite || is_creative {
            0
        } else {
            EnchantmentHelper::process_ammo_use(weapon, projectile, 1)
        };

        if ammo_to_use > projectile.item_count as i32 {
            return ItemStack::EMPTY.clone();
        }

        let mut copy = projectile.copy_with_count(1);
        if ammo_to_use == 0 {
            copy.set_data_component(pumpkin_data::data_component_impl::IntangibleProjectileImpl);
        }

        copy
    }

    /// What the launcher of a mod shoots instead of an arrow.
    fn own_projectile(
        world: &Arc<World>,
        shooter: &Entity,
        kind: &'static EntityType,
    ) -> Arc<dyn EntityBase> {
        let mut position = shooter.pos.load();
        position.y = shooter.get_eye_y() - 0.1;
        let shot = from_type(kind, position, world, Uuid::new_v4());
        if let Some(owner) = shot.get_projectile_owner() {
            owner.set_uuid(Some(shooter.entity_uuid));
        }
        shot
    }

    /// Shoots projectiles matching vanilla `ProjectileWeaponItem::shoot`.
    #[allow(clippy::too_many_arguments)]
    pub fn shoot_projectiles(
        world: &Arc<World>,
        shooter: &Entity,
        weapon: &ItemStack,
        projectiles: &[ItemStack],
        power: f32,
        uncertainty: f32,
        is_crit: bool,
        is_creative: bool,
        shot_rotation: fn(f32, f32, f32) -> (f32, f32),
    ) {
        if projectiles.is_empty() {
            return;
        }

        let params = EnchantmentHelper::user_context(world, shooter);
        let max_angle = EnchantmentHelper::process_projectile_spread(weapon, 0.0, &params);
        let angle_step = if projectiles.len() == 1 {
            0.0
        } else {
            2.0 * max_angle / (projectiles.len() as f32 - 1.0)
        };
        let angle_offset = ((projectiles.len() - 1) % 2) as f32 * angle_step / 2.0;
        let mut direction = 1.0f32;

        let (yaw, pitch) = (shooter.yaw.load(), shooter.pitch.load());

        for (i, projectile) in projectiles.iter().enumerate() {
            if projectile.item_count == 0 {
                continue;
            }

            let angle = angle_offset + direction * (i.div_ceil(2) as f32) * angle_step;
            direction = -direction;
            let (shot_pitch, shot_yaw) = shot_rotation(pitch, yaw, angle);

            let own = mod_items::launcher(weapon.item).and_then(|launcher| launcher.projectile);
            if let Some(kind) = own {
                let shot = Self::own_projectile(world, shooter, kind);
                shot.get_entity()
                    .set_velocity_from(shot_pitch, shot_yaw, 0.0, power, uncertainty);
                world.spawn_entity(shot);
            } else if projectile.item.id == Item::FIREWORK_ROCKET.id {
                let shooter_pos = shooter.pos.load();
                let eye_y = shooter.get_eye_y();
                let entity = Entity::new(
                    world.clone(),
                    pumpkin_util::math::vector3::Vector3::new(
                        shooter_pos.x,
                        eye_y - 0.15,
                        shooter_pos.z,
                    ),
                    &pumpkin_data::entity::EntityType::FIREWORK_ROCKET,
                );
                let rocket =
                    crate::entity::projectile::firework_rocket::FireworkRocketEntity::new_shot_at_angle(
                        entity,
                        shooter,
                        projectile.copy_with_count(1),
                    );
                rocket
                    .entity
                    .set_velocity_from(shot_pitch, shot_yaw, 0.0, power, uncertainty);
                let rocket_arc: Arc<dyn EntityBase> = Arc::new(rocket);
                world.spawn_entity(rocket_arc);
            } else {
                let arrow = Self::create_projectile(
                    world.clone(),
                    shooter,
                    weapon,
                    projectile,
                    is_crit,
                    is_creative,
                );
                arrow.set_velocity_from_rotation(shot_pitch, shot_yaw, 0.0, power, uncertainty);
                let arrow_arc: Arc<dyn EntityBase> = Arc::new(arrow);
                world.spawn_entity(arrow_arc);
            }
        }
    }
}

/// Tells plugins that a player shoots. Returns the force of the shot, or nothing if a plugin
/// stops it. The client already took the ammunition away then, so it gets its items again.
pub(super) fn shot_force(player: &Player, weapon: &str, force: f32) -> Option<f32> {
    let Some(server) = player.world().server.upgrade() else {
        return Some(force);
    };
    let event = EntityShootBowEvent::new(player.entity_id(), weapon.to_owned(), force);
    let event = server.plugin_manager.fire_blocking(&server, event);
    if event.cancelled {
        if let Ok(mut handler) = player.player_screen_handler.lock() {
            handler.sync_state();
        }
        return None;
    }
    Some(event.force)
}
