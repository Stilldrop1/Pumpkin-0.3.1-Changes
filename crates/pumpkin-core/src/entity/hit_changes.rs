//! What mods have a say in while a hit lands.
use super::{Entity, EntityBase};
use crate::mods::hooks::Call;
use crate::mods::{Answer, questions};
use pumpkin_data::damage::DamageType;
use pumpkin_data::data_component_impl::EquipmentSlot;
use pumpkin_data::item_stack::ItemStack;

pub(super) struct Hit<'a> {
    pub target: &'a Entity,
    pub damage_type: DamageType,
    pub attacker: Option<&'a dyn EntityBase>,
}

impl Hit<'_> {
    fn data(&self, call: Call) -> Call {
        let id = |entity: &dyn EntityBase| entity.get_entity().entity_uuid;
        call.with(&self.target.entity_uuid)
            .with(&self.damage_type)
            .with(&self.attacker.map(id))
    }

    pub fn is_immune(&self, usual: bool) -> bool {
        let world = self.target.world.load();
        questions::decide(&world, questions::IMMUNE, |call| self.data(call), usual)
    }

    /// The part that a shield blocks, and how much that wears it out.
    pub fn blocked(&self, damage: f32, usual: (f32, i32)) -> (f32, i32) {
        let world = self.target.world.load();
        let data = |call| self.data(call).with(&damage);
        match questions::ask(&world, questions::BLOCKING, data, usual) {
            (Answer::No, _) => (0.0, 0),
            (_, (blocked, wear)) => (blocked, wear.max(0)),
        }
    }

    pub fn wear(&self, slot: &EquipmentSlot, stack: &ItemStack, usual: i32) -> i32 {
        let world = self.target.world.load();
        let slot = slot.to_name().to_string();
        let data = |call| self.data(call).with(&slot).with(stack);
        match questions::ask(&world, questions::GEAR_WEARING, data, usual) {
            (Answer::No, _) => 0,
            (_, wear) => wear.max(0),
        }
    }

    /// What is left of `damage` after armor, effects and enchantments.
    pub fn reduced(&self, damage: f32, usual: f32) -> f32 {
        let world = self.target.world.load();
        let data = |call| self.data(call).with(&damage);
        match questions::ask(&world, questions::HIT_REDUCED, data, usual) {
            (Answer::No, _) => 0.0,
            (_, left) => left.max(0.0),
        }
    }

    /// The damage of a hit on a part, or none if it does nothing.
    pub fn on_part(&self, part: &str, damage: f32) -> Option<f32> {
        let world = self.target.world.load();
        let part = part.to_owned();
        let data = |call| self.data(call).with(&part);
        match questions::ask(&world, questions::PART_HIT, data, damage) {
            (Answer::No, _) => None,
            (_, damage) => Some(damage.max(0.0)),
        }
    }

    pub fn landed(&self, lost_health: f32) {
        let world = self.target.world.load();
        questions::tell(&world, questions::HIT_LANDED, |call| {
            self.data(call).with(&lost_health)
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entity::ai::test_support::{java_sound_recipient, server_with_mods};
    use crate::entity::living::LivingEntity;
    use crate::mods::questions::tests::{Answers, bytes};
    use pumpkin_data::{dimension::Dimension, entity::EntityType, item::Item};
    use pumpkin_util::{Hand, math::vector3::Vector3};
    use std::sync::{Arc, Mutex, atomic::Ordering};

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn mods_change_every_step_of_a_hit() -> TestResult {
        let mods = Arc::new(Answers {
            answers: vec![
                (questions::IMMUNE, Answer::No, Vec::new()),
                (questions::GEAR_WEARING, Answer::Usual, bytes(&7i32)),
                (questions::HIT_REDUCED, Answer::Usual, bytes(&3.0f32)),
            ],
            news: Mutex::default(),
        });
        let folder = tempfile::tempdir()?;
        let server = server_with_mods(&folder, mods.clone()).await?;
        let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
        let place = Vector3::new(0.0, 80.0, 0.0);
        let blaze = LivingEntity::new(Entity::new(world, place, &EntityType::BLAZE));
        let chest = EquipmentSlot::CHEST;
        let plate = ItemStack::new(1, &Item::IRON_CHESTPLATE);
        let gear = || blaze.entity_equipment.lock().map_err(|_| "lock");
        gear()?.put(&chest, plate);
        let health = blaze.health.load();

        // Usually fire does nothing to it.
        assert!(blaze.damage(&blaze, 8.0, DamageType::LAVA));
        assert!((health - blaze.health.load() - 3.0).abs() < 0.01);
        let slots = std::slice::from_ref(&chest);
        blaze.do_hurt_equipment(DamageType::MOB_ATTACK, 8.0, slots);
        assert_eq!(gear()?.get(&chest).get_damage(), 7);
        let news = mods.news.lock().map_err(|_| "lock")?.clone();
        assert_eq!(news, [questions::HIT_LANDED]);
        server.shutdown().await;
        Ok(())
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn mods_change_what_a_shield_blocks() -> TestResult {
        let mods = Arc::new(Answers {
            answers: vec![(questions::BLOCKING, Answer::Usual, bytes(&(6.0f32, 9i32)))],
            news: Mutex::default(),
        });
        let folder = tempfile::tempdir()?;
        let server = server_with_mods(&folder, mods).await?;
        let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
        let (player, _peer) = java_sound_recipient(&server, &world, "Shielded")?;
        let shield = ItemStack::new(1, &Item::SHIELD);
        player
            .inventory
            .set_stack_in_hand(Hand::Right, shield.clone());
        let living = &player.living_entity;
        living.set_active_hand(Hand::Right, shield.clone(), shield.get_max_use_time());
        let held = shield.get_max_use_time() - 20;
        living.item_use_time.store(held, Ordering::Relaxed);
        assert!(living.is_blocking());
        let front = living.entity.pos.load()
            + Vector3::rotation_vector(0.0, f64::from(living.entity.head_yaw.load()));
        let blocked = living.apply_item_blocking(
            player.as_ref(),
            &world,
            &DamageType::MOB_ATTACK,
            8.0,
            Some(front),
            None,
        );
        assert_eq!(blocked, Some(6.0));
        let shield = player.inventory.get_stack_in_hand(Hand::Right);
        assert_eq!(shield.get_damage(), 9);
        server.shutdown().await;
        Ok(())
    }
}
