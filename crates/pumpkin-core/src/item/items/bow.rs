use crate::enchantment::EnchantmentHelper;
use std::any::Any;
use std::sync::atomic::Ordering;

use crate::entity::EntityBase;
use crate::entity::player::Player;
use crate::entity::projectile::arrow::ArrowEntity;
use crate::item::items::projectile_weapon::{ProjectileWeaponItem, shot_force};
use crate::item::{ItemBehaviour, ItemMetadata};
use pumpkin_data::item::Item;
use pumpkin_data::item_stack::ItemStack;
use pumpkin_data::mod_items;
use pumpkin_data::sound::{Sound, SoundCategory};
use pumpkin_data::statistic::StatisticCategory;
use pumpkin_inventory::player::player_inventory::PlayerInventory;
use pumpkin_protocol::IdOr;
use pumpkin_protocol::java::client::play::CSoundEffect;
use pumpkin_util::{GameMode, Hand};

pub struct BowItem;

impl ItemMetadata for BowItem {
    fn ids() -> Box<[u16]> {
        Box::new([Item::BOW.id])
    }
}

impl ItemBehaviour for BowItem {
    fn normal_use_with_hand(
        &self,
        _item: &Item,
        player: &Player,
        _yaw: f32,
        _pitch: f32,
        hand: Hand,
    ) {
        // Check if player has arrows (or is in creative mode)
        let stack = player.inventory.get_stack_in_hand(hand);
        let has_arrows = Self::find_arrow(player, &stack).is_some()
            || Self::find_own_arrow(player, &stack, false).is_some();
        let gamemode = player.gamemode.load();

        if !has_arrows && gamemode != GameMode::Creative {
            return;
        }

        // Start the bow drawing animation
        player
            .living_entity
            .set_active_hand(hand, stack, Self::USE_DURATION);
    }

    fn on_stopped_using(&self, stack: &ItemStack, player: &Player) {
        Self::release_bow(player, stack);
    }

    fn get_use_duration(&self) -> i32 {
        Self::USE_DURATION
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}

impl BowItem {
    /// The maximum number of ticks a bow can be drawn for
    pub const USE_DURATION: i32 = 72000;
    const MAX_DRAW_DURATION: f32 = 20.0;
    pub const ARROW_SPEED_MULTIPLIER: f32 = 3.0;

    const fn shot_rotation(pitch: f32, yaw: f32, angle: f32) -> (f32, f32) {
        (pitch, yaw + angle)
    }

    /// Called when the player releases the bow
    pub fn release_bow(player: &Player, weapon: &ItemStack) {
        // Get the used ticks
        let use_ticks = player.living_entity.item_use_time.load(Ordering::Relaxed);
        let use_ticks = Self::USE_DURATION - use_ticks;

        // Check minimum draw time
        if use_ticks < 3 {
            return;
        }

        // Check arrows again
        let own_arrow = Self::find_own_arrow(player, weapon, false);
        let arrow_slot = Self::find_arrow(player, weapon).filter(|_| own_arrow.is_none());
        let gamemode = player.gamemode.load();

        if arrow_slot.is_none() && own_arrow.is_none() && gamemode != GameMode::Creative {
            return;
        }

        let launcher = mod_items::launcher(weapon.item);
        let creative_ammunition =
            launcher.map_or(&Item::ARROW, |launcher| launcher.creative_ammunition);
        let has_own_arrow = own_arrow.is_some();
        let projectile = own_arrow.unwrap_or_else(|| {
            arrow_slot.map_or_else(
                || ItemStack::new(1, creative_ammunition),
                |slot| player.inventory.get_slot(slot).copy_with_count(1),
            )
        });
        let infinite_projectile = projectile.item.id == Item::ARROW.id;

        // Calculate power and fire
        let draw_time = launcher.map_or(Self::MAX_DRAW_DURATION, |launcher| launcher.draw_time);
        let power = Self::power_after(use_ticks, draw_time);
        let is_creative = gamemode == GameMode::Creative;

        // Check for Infinity enchantment
        let has_infinity = weapon.active_enchantments().is_some_and(|enchantments| {
            enchantments
                .enchantment
                .iter()
                .any(|(e, _)| **e == pumpkin_data::Enchantment::INFINITY)
        });

        let is_free = is_creative
            || (has_infinity && infinite_projectile)
            || EnchantmentHelper::keeps_ammo(&projectile);
        if has_own_arrow && !is_free && Self::find_own_arrow(player, weapon, true).is_none() {
            return;
        }

        let fired_projectiles = ProjectileWeaponItem::draw(weapon, &projectile, is_creative);
        if fired_projectiles.is_empty() {
            return;
        }

        let is_crit = (power - 1.0).abs() < f32::EPSILON;
        let Some(power) = shot_force(player, "minecraft:bow", power) else {
            return;
        };
        let spread = launcher.map_or(1.0, |launcher| launcher.spread);
        Self::shoot(player, weapon, &fired_projectiles, power, spread, is_crit);

        // Consume arrow (if not creative and no Infinity)
        if let Some(slot) = arrow_slot
            && !is_free
            && player.inventory.get_slot(slot).item == projectile.item
        {
            player.consume_arrow(slot);
        }

        // Damage bow
        let active_hand = *player
            .living_entity
            .active_hand
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let slot = if active_hand == Some(Hand::Left) {
            pumpkin_data::data_component_impl::EquipmentSlot::OFF_HAND
        } else {
            pumpkin_data::data_component_impl::EquipmentSlot::MAIN_HAND
        };
        let hand = active_hand.unwrap_or(Hand::Right);
        // Not what a plugin put there meanwhile.
        if player.inventory.get_stack_in_hand(hand).item == weapon.item {
            player.damage_item_in_slot(&slot, 1);
        }
        player.increment_stat(StatisticCategory::Used, i32::from(weapon.item.id), 1);
    }

    fn find_own_arrow(player: &Player, weapon: &ItemStack, take: bool) -> Option<ItemStack> {
        player.find_ammo_of_mods(weapon, take, |item| {
            let launcher = mod_items::launcher(weapon.item);
            launcher.map_or_else(
                || ProjectileWeaponItem::is_arrow(item),
                |launcher| launcher.takes(item, true),
            )
        })
    }

    /// The slot with the ammunition: the other hand first, then the rest of the inventory.
    fn find_arrow(player: &Player, weapon: &ItemStack) -> Option<usize> {
        let Some(launcher) = mod_items::launcher(weapon.item) else {
            return player.find_arrow();
        };
        let fits = |slot: &usize| {
            let stack = player.inventory.get_slot(*slot);
            let held = *slot == PlayerInventory::OFF_HAND_SLOT;
            stack.item_count > 0 && launcher.takes(stack.item, held)
        };
        let mut slots =
            std::iter::once(PlayerInventory::OFF_HAND_SLOT).chain(0..PlayerInventory::MAIN_SIZE);
        slots.find(fits)
    }

    /// Calculate the power/charge of the bow based on time held
    #[must_use]
    pub fn get_power_for_time(time_held: i32) -> f32 {
        Self::power_after(time_held, Self::MAX_DRAW_DURATION)
    }

    fn power_after(time_held: i32, draw_time: f32) -> f32 {
        let mut power = time_held as f32 / draw_time;
        power = (power * power + power * 2.0) / 3.0;
        if power > 1.0 {
            power = 1.0;
        }
        power
    }

    /// Creates projectile matching vanilla `ProjectileWeaponItem::createProjectile`.
    pub fn create_projectile(
        player: &Player,
        weapon: &ItemStack,
        projectile: &ItemStack,
        is_crit: bool,
    ) -> ArrowEntity {
        let world = player.world();
        let is_creative = player.gamemode.load() == GameMode::Creative;
        ProjectileWeaponItem::create_projectile(
            world,
            player.get_entity(),
            weapon,
            projectile,
            is_crit,
            is_creative,
        )
    }

    /// Shoot projectile matching vanilla `ProjectileWeaponItem::shoot`.
    pub fn shoot(
        player: &Player,
        weapon: &ItemStack,
        projectiles: &[ItemStack],
        power: f32,
        uncertainty: f32,
        is_crit: bool,
    ) {
        if power < 0.1 || projectiles.is_empty() {
            return;
        }

        let world = player.world();
        let is_creative = player.gamemode.load() == GameMode::Creative;
        let velocity = mod_items::launcher(weapon.item)
            .map_or(ProjectileWeaponItem::ARROW_SPEED_MULTIPLIER, |launcher| {
                launcher.velocity
            });
        let speed = power * velocity;

        ProjectileWeaponItem::shoot_projectiles(
            &world,
            player.get_entity(),
            weapon,
            projectiles,
            speed,
            uncertainty,
            is_crit,
            is_creative,
            Self::shot_rotation,
        );

        let sound_pitch = 1.0 / (rand::random::<f32>() * 0.4 + 1.2) + power * 0.5;
        let sound_packet = CSoundEffect::new(
            IdOr::Id(Sound::EntityArrowShoot as u16),
            SoundCategory::Players,
            &player.position(),
            1.0,
            sound_pitch,
            0,
        );
        let chunk_pos = player.get_entity().chunk_pos.load();
        world.broadcast_to_chunk(chunk_pos, &sound_packet);
    }

    /// Fire an arrow from the bow with explicit critical flag
    pub fn fire_arrow_with_crit(
        player: &Player,
        power: f32,
        projectile: &ItemStack,
        is_crit: bool,
    ) {
        let held = player.inventory().held_item();
        Self::shoot(
            player,
            &held,
            std::slice::from_ref(projectile),
            power,
            1.0,
            is_crit,
        );
    }

    /// Fire an arrow from the bow
    pub fn fire_arrow(player: &Player, power: f32, projectile: &ItemStack) {
        Self::fire_arrow_with_crit(player, power, projectile, power >= 1.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entity::ai::test_support::{java_sound_recipient, server};
    use crate::stores::moves::tests::add_test_items;
    use pumpkin_data::dimension::Dimension;
    use pumpkin_data::entity::EntityType;
    use pumpkin_world::chunk::ChunkData;

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_launcher_of_a_mod_has_its_own_rules() -> Result<(), Box<dyn std::error::Error>> {
        add_test_items();
        let folder = tempfile::tempdir()?;
        let server = server(&folder).await?;
        let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
        let (player, _peer) = java_sound_recipient(&server, &world, "slinger")?;
        let chunk = player.get_entity().chunk_pos.load();
        world
            .level
            .loaded_chunks
            .insert(chunk, ChunkData::empty_sync(chunk.x, chunk.y));
        player.gamemode.store(GameMode::Survival);
        let slingshot = Item::from_registry_key("test:slingshot").ok_or("no slingshot")?;
        let slingshot = ItemStack::new(1, slingshot);
        let inventory = &player.inventory;
        inventory.set_slot(20, ItemStack::new(5, &Item::ARROW));
        inventory.set_slot(21, ItemStack::new(5, &Item::CLAY_BALL));
        assert_eq!(BowItem::find_arrow(&player, &slingshot), None);
        inventory.set_slot(22, ItemStack::new(5, &Item::FLINT));
        assert_eq!(BowItem::find_arrow(&player, &slingshot), Some(22));
        let other = PlayerInventory::OFF_HAND_SLOT;
        inventory.set_slot(other, ItemStack::new(5, &Item::CLAY_BALL));
        assert_eq!(BowItem::find_arrow(&player, &slingshot), Some(other));

        // Five ticks are enough for all of its power.
        let left = BowItem::USE_DURATION - 5;
        let living = &player.living_entity;
        living.item_use_time.store(left, Ordering::Relaxed);
        BowItem::release_bow(&player, &slingshot);
        let entities = world.entities.load();
        let mut shots = entities.iter().map(|entity| entity.get_entity());
        let shot = shots.find(|entity| entity.entity_type == &EntityType::SNOWBALL);
        let speed = shot.ok_or("nothing flies")?.velocity.load().length();
        assert!((speed - 2.0).abs() < 0.01);
        assert_eq!(inventory.get_slot(other).item_count, 4);
        server.shutdown().await;
        Ok(())
    }
}
