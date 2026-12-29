//! The boxes that mods add to their mobs, such as a head that hurts more. They follow the body.
use super::hit_changes::Hit;
use super::{Entity, EntityBase, living::LivingEntity};
use pumpkin_data::damage::DamageType;
use pumpkin_data::mod_entities::Part;
use pumpkin_util::math::boundingbox::EntityDimensions;
use pumpkin_util::math::vector3::Vector3;
use std::any::Any;
use std::sync::{Arc, Weak};
use uuid::Uuid;

pub struct MobPart {
    entity: Entity,
    rules: &'static Part,
}

/// Those of one mob. Clients count their numbers up from the one of the mob, in the same order.
pub struct MobParts(Vec<Arc<MobPart>>);

impl MobParts {
    pub fn new(whole: &Entity) -> Self {
        let parts = whole.entity_type.parts().iter().zip(1..);
        let parts = parts.map(|(rules, number)| {
            let mut entity = Entity::from_uuid_with_id(
                whole.entity_id.wrapping_add(number),
                Uuid::new_v4(),
                whole.world.load_full(),
                whole.pos.load(),
                whole.entity_type,
            );
            entity.part_of = Some(whole.entity_id);
            Arc::new(MobPart { entity, rules })
        });
        let parts = Self(parts.collect());
        parts.follow(whole);
        parts
    }

    pub fn all(&self) -> &[Arc<MobPart>] {
        &self.0
    }

    pub fn collect(&self, found: &mut Vec<Weak<dyn EntityBase>>) {
        for part in &self.0 {
            found.push(Arc::downgrade(part) as Weak<dyn EntityBase>);
        }
    }

    /// Puts them where the body is now.
    pub fn follow(&self, whole: &Entity) {
        if self.0.is_empty() {
            return;
        }
        // Small ones and those with another scale have smaller parts too.
        let size = whole.height() / whole.entity_type.height();
        let (sin, cos) = f64::from(whole.body_yaw.load()).to_radians().sin_cos();
        let world = whole.world.load_full();
        for part in &self.0 {
            let (entity, rules) = (&part.entity, part.rules);
            if !Arc::ptr_eq(&world, &entity.world.load()) {
                entity.world.store(world.clone());
            }
            let (width, height) = (rules.width * size, rules.height * size);
            if (entity.width() - width).abs() > 1e-4 || (entity.height() - height).abs() > 1e-4 {
                let eyes = height / 2.0;
                entity.set_default_dimensions(EntityDimensions::new(width, height, eyes));
            }
            let Vector3 { x, y, z } = rules.offset * f64::from(size);
            entity.update_last_pos();
            let offset = Vector3::new(x.mul_add(cos, -z * sin), y, x.mul_add(sin, z * cos));
            entity.set_pos(whole.pos.load() + offset);
        }
    }
}

/// The mob that is used with a click on one of its parts.
pub fn whole(target: &Arc<dyn EntityBase>) -> Arc<dyn EntityBase> {
    let is_part = target.cast_any().is::<MobPart>();
    let whole = is_part.then(|| target.get_entity().parent_entity());
    whole.flatten().unwrap_or_else(|| target.clone())
}

impl EntityBase for MobPart {
    fn get_entity(&self) -> &Entity {
        &self.entity
    }

    fn damage_with_context(
        &self,
        _caller: &dyn EntityBase,
        amount: f32,
        damage_type: DamageType,
        position: Option<Vector3<f64>>,
        source: Option<&dyn EntityBase>,
        cause: Option<&dyn EntityBase>,
    ) -> bool {
        let Some(whole) = self.entity.parent_entity() else {
            return false;
        };
        let hit = Hit {
            target: whole.get_entity(),
            damage_type,
            attacker: cause.or(source),
        };
        let amount = hit.on_part(&self.rules.name, amount * self.rules.damage);
        amount.is_some_and(|amount| {
            whole.damage_with_context(whole.as_ref(), amount, damage_type, position, source, cause)
        })
    }

    fn cast_any(&self) -> &dyn Any {
        self
    }

    fn get_living_entity(&self) -> Option<&LivingEntity> {
        None
    }

    fn can_hit(&self) -> bool {
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entity::ai::test_support::server_with_mods;
    use crate::entity::missing::tests::add_test_mobs;
    use crate::entity::r#type::from_type;
    use crate::mods::Answer;
    use crate::mods::questions::{self, tests::Answers, tests::bytes};
    use pumpkin_data::dimension::Dimension;
    use pumpkin_data::entity::EntityType;
    use std::sync::Mutex;

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_hit_on_a_part_hurts_the_mob_by_its_own_rule()
    -> Result<(), Box<dyn std::error::Error>> {
        add_test_mobs();
        let kind = EntityType::from_name("own:hydra").ok_or("no mob")?;
        let four = (questions::PART_HIT, Answer::Usual, bytes(&4.0f32));
        let none = (questions::PART_HIT, Answer::No, Vec::new());
        for (answers, lost) in [(vec![], 6.0), (vec![four], 4.0), (vec![none], 0.0)] {
            let news = Mutex::default();
            let folder = tempfile::tempdir()?;
            let server = server_with_mods(&folder, Arc::new(Answers { answers, news })).await?;
            let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
            let place = Vector3::new(0.0, 80.0, 0.0);
            let hydra = from_type(kind, place, &world, Uuid::new_v4());
            assert!(world.spawn_entity(hydra.clone()));
            let mob = hydra.get_mob().ok_or("no mob")?.get_mob_entity();
            // It looks to the west, so its left is the south.
            let entity = hydra.get_entity();
            entity.body_yaw.store(90.0);
            mob.parts.follow(entity);
            let head = world.get_entity_or_part(entity.entity_id + 1);
            let head = head.ok_or("no head")?;
            let away = head.get_entity().pos.load() - Vector3::new(-3.0, 81.5, 1.0);
            assert!(away.length_squared() < 1e-6);
            assert!(Arc::ptr_eq(&whole(&head), &hydra));

            let living = &mob.living_entity;
            let before = living.health.load();
            let hurt = head.damage(head.as_ref(), 3.0, DamageType::GENERIC);
            assert_eq!(hurt, lost > 0.0);
            assert!((before - living.health.load() - lost).abs() < 0.01);
            world.remove_entity(hydra.as_ref());
            assert!(world.get_entity_or_part(entity.entity_id + 1).is_none());
            server.shutdown().await;
        }
        Ok(())
    }
}
