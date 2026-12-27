//! Items of mods that fly when a player clicks with them.
use crate::entity::player::Player;
use crate::entity::projectile::{ProjectileHit, snowball::SnowballEntity};
use crate::entity::{Entity, EntityBase};
use crate::mods::hooks::{ItemHook, ask_item};
use crate::world::ExplosionInteraction;
use pumpkin_data::damage::DamageType;
use pumpkin_data::entity::EntityType;
use pumpkin_data::item_stack::ItemStack;
use pumpkin_data::mod_items::{self, Throw};
use pumpkin_data::sound::SoundCategory;
use pumpkin_data::statistic::StatisticCategory;
use pumpkin_util::Hand;
use rand::RngExt;
use std::sync::Arc;

/// How the item flies, if its mod says that it can be thrown.
#[must_use]
pub fn rules(stack: &ItemStack) -> Option<&'static Throw> {
    mod_items::rules(stack.item)?.throw.as_ref()
}

pub(super) fn throw(rules: &Throw, player: &Player, yaw: f32, pitch: f32, hand: Hand) {
    // A mod can have changed the stack since the click.
    let mut stack = player.inventory.get_stack_in_hand(hand);
    if stack.is_empty() {
        return;
    }
    let (position, world) = (player.position(), player.world());
    let pitch_of_sound = 0.4 / (rand::rng().random::<f32>() * 0.4 + 0.8);
    world.play_sound_fine(
        rules.sound,
        SoundCategory::Neutral,
        &position,
        0.5,
        pitch_of_sound,
    );
    let entity = Entity::new(world.clone(), position, &EntityType::SNOWBALL);
    let thrown = SnowballEntity::new_shot(entity, player.get_entity());
    thrown
        .thrown
        .set_velocity_from(pitch, yaw, 0.0, rules.speed, 1.0);
    thrown.set_item_stack(stack.copy_with_count(1));
    world.spawn_entity(Arc::new(thrown));
    let item = i32::from(stack.item.id);
    stack.decrement_unless_creative(player.gamemode.load(), 1);
    player.inventory.set_stack_in_hand(hand, stack);
    player.increment_stat(StatisticCategory::Used, item, 1);
}

/// What it does where it hits, before its mod hears of it.
pub fn land(thrown: &SnowballEntity, rules: &Throw, hit: &ProjectileHit) {
    let world = thrown.get_entity().world.load();
    let owner = thrown.thrown.owner.get(&world);
    let place = hit.hit_pos();
    let entity = match hit {
        ProjectileHit::Entity { entity, .. } => Some(entity),
        ProjectileHit::Block { .. } => None,
    };
    if let Some(entity) = entity.filter(|_| rules.damage > 0.0) {
        entity.damage_with_context(
            entity.as_ref(),
            rules.damage,
            DamageType::THROWN,
            Some(place),
            Some(thrown),
            owner.as_deref(),
        );
    }
    if let Some(size) = rules.explosion {
        world.explode_from(thrown, place, size, ExplosionInteraction::Tnt);
    }
    let _ = ask_item(ItemHook::Landed, thrown, &thrown.item(), |call| {
        call.with(&thrown.thrown.owner.uuid())
            .with(&entity.map(|entity| entity.get_entity().entity_uuid))
            .with(&place)
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entity::ai::test_support::{java_sound_recipient, server_with_mods};
    use crate::entity::r#type::from_type;
    use crate::mods::hooks::tests::HookMods;
    use crate::stores::moves::tests::add_test_items;
    use pumpkin_data::BlockDirection;
    use pumpkin_data::dimension::Dimension;
    use pumpkin_data::item::Item;
    use pumpkin_util::math::position::BlockPos;
    use pumpkin_util::math::vector3::Vector3;
    use std::sync::Mutex;

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_thrown_item_hurts_and_tells_its_mod() -> Result<(), Box<dyn std::error::Error>> {
        add_test_items();
        let calls = Arc::new(Mutex::new(Vec::new()));
        let kept = calls.clone();
        let mods = HookMods(Box::new(move |item, data| {
            let landed = data.windows(6).any(|part| part == b"landed");
            if let Ok(mut kept) = kept.lock() {
                kept.push((item.to_owned(), landed));
            }
            Vec::new()
        }));
        let folder = tempfile::tempdir()?;
        let server = server_with_mods(&folder, Arc::new(mods)).await?;
        let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
        let (player, _peer) = java_sound_recipient(&server, &world, "thrower")?;
        let bag = Item::from_registry_key("test:bag").ok_or("no bag")?;
        let stack = ItemStack::new(3, bag);
        let hand = Hand::Right;
        player.inventory.set_stack_in_hand(hand, stack.clone());
        server.item_registry.on_use(&stack, &player, hand);
        assert_eq!(player.inventory.get_stack_in_hand(hand).item_count, 2);

        let base = |kind| Entity::new(world.clone(), Vector3::default(), kind);
        let thrown = SnowballEntity::new_shot(base(&EntityType::SNOWBALL), player.get_entity());
        thrown.set_item_stack(ItemStack::new(1, bag));
        let mut saved = pumpkin_nbt::compound::NbtCompound::new();
        thrown.write_custom_nbt(&mut saved);
        let loaded = SnowballEntity::new(base(&EntityType::SNOWBALL));
        loaded.read_custom_nbt(&saved);
        assert_eq!(loaded.item().item, bag);

        let uuid = uuid::Uuid::new_v4();
        let cow = from_type(&EntityType::COW, Vector3::default(), &world, uuid);
        let health = || cow.get_living_entity().map(|cow| cow.health.load());
        let before = health().ok_or("no health")?;
        thrown.on_hit(ProjectileHit::Entity {
            entity: cow.clone(),
            hit_pos: Vector3::default(),
            normal: Vector3::default(),
        });
        assert_eq!(health(), Some(before - 4.0));
        thrown.on_hit(ProjectileHit::Block {
            pos: BlockPos::new(0, 0, 0),
            face: BlockDirection::Up,
            hit_pos: Vector3::default(),
            normal: Vector3::default(),
            world_border: false,
        });
        let landed = (bag.registry_key.to_owned(), true);
        assert_eq!(*calls.lock().map_err(|_| "lock")?, [landed.clone(), landed]);
        server.shutdown().await;
        Ok(())
    }

    #[test]
    fn a_heavy_item_falls_faster() {
        let rules = Throw {
            speed: 1.0,
            gravity: 0.1,
            drag: 0.5,
            damage: 0.0,
            explosion: None,
            sound: pumpkin_data::sound::Sound::EntitySnowballThrow,
        };
        let start = Vector3::new(1.0, 0.0, 0.0);
        let before = crate::entity::projectile::snowball::prepare(start, &rules, true);
        // What every thrown item does afterwards.
        let after = (before - Vector3::new(0.0, 0.03, 0.0)) * 0.99;
        assert!((after.x - 0.5).abs() < 1e-6 && (after.y + 0.05).abs() < 1e-6);
    }
}
