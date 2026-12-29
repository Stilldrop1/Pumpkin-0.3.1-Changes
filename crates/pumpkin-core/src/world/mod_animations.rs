//! Animations of mods that clients play for an entity.
use super::World;
use super::mod_requests::RequestRefusal;
use crate::entity::{Entity, EntityBase};
use crate::mods::fields::Value;
use pumpkin_protocol::java::client::play::CCustomPayload;
use std::sync::PoisonError;
use std::time::Instant;
use uuid::Uuid;

/// Tells clients about an animation: the entity, its name, its speed, whether it repeats until
/// another message, and for how many seconds it has played. Without a name the ones that play now
/// stop.
pub const CHANNEL: &str = "pumpkin:animation";
const MAX_SPEED: f32 = 100.0;

#[derive(Clone, Debug)]
pub struct ModAnimation {
    pub entity: Uuid,
    /// One of the client half of the mod.
    pub name: Option<String>,
    /// How many times faster than usual it plays.
    pub speed: f32,
    /// It plays again and again, also for those who come later. An entity has one of these at a
    /// time, and it is not saved.
    pub repeats: bool,
}

/// The animation that an entity repeats, and since when.
pub struct Repeating {
    animation: ModAnimation,
    start: Instant,
}

impl ModAnimation {
    pub(super) fn check(&self, owner: &str) -> Result<(), RequestRefusal> {
        let own = |name: &String| {
            name.split_once(':')
                .is_some_and(|(id, name)| id == owner && !name.is_empty())
        };
        if !self.name.as_ref().is_none_or(own) {
            return Err(RequestRefusal::Unknown);
        }
        let fits = self.speed > 0.0 && self.speed <= MAX_SPEED;
        fits.then_some(()).ok_or(RequestRefusal::BadNumber)
    }

    fn message(&self, entity: i32, seconds: f32) -> Vec<u8> {
        let mut out = Vec::new();
        Value::write(&entity, &mut out);
        Value::write(&self.name, &mut out);
        Value::write(&self.speed, &mut out);
        Value::write(&(self.repeats, seconds), &mut out);
        out
    }
}

impl World {
    pub(super) fn play_mod_animation(&self, entity: &dyn EntityBase, animation: &ModAnimation) {
        let entity = entity.get_entity();
        let stops = animation.name.is_none();
        if stops || animation.repeats {
            let repeating = (!stops).then(|| Repeating {
                animation: animation.clone(),
                start: Instant::now(),
            });
            *entity
                .repeating_animation
                .lock()
                .unwrap_or_else(PoisonError::into_inner) = repeating;
        }
        let message = animation.message(entity.entity_id, 0.0);
        self.broadcast_packet_all(&CCustomPayload::new(CHANNEL, &message));
    }
}

/// The message for a client that did not see this entity before, if it repeats an animation.
pub fn message_on_sight(entity: &Entity) -> Option<Vec<u8>> {
    let repeating = entity.repeating_animation.lock();
    let repeating = repeating.unwrap_or_else(PoisonError::into_inner);
    let repeating = repeating.as_ref()?;
    let seconds = repeating.start.elapsed().as_secs_f32();
    Some(repeating.animation.message(entity.entity_id, seconds))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mods::fields::Input;

    #[test]
    fn mods_play_their_own_animations() {
        let check = |name: Option<&str>, speed| {
            let animation = ModAnimation {
                entity: Uuid::nil(),
                name: name.map(str::to_owned),
                speed,
                repeats: true,
            };
            animation.check("kit").map(|()| animation.message(7, 1.5))
        };
        assert_eq!(check(Some("other:wave"), 1.0), Err(RequestRefusal::Unknown));
        assert_eq!(check(Some("wave"), 1.0), Err(RequestRefusal::Unknown));
        assert_eq!(check(Some("kit:wave"), 0.0), Err(RequestRefusal::BadNumber));
        assert_eq!(
            check(Some("kit:wave"), f32::NAN),
            Err(RequestRefusal::BadNumber)
        );
        assert!(check(None, 1.0).is_ok());
        let message = check(Some("kit:wave"), 2.0).unwrap_or_default();
        let mut input = Input(&message);
        assert_eq!(i32::read(&mut input), Some(7));
        assert_eq!(
            Option::<String>::read(&mut input),
            Some(Some("kit:wave".to_owned()))
        );
        assert_eq!(
            <(f32, (bool, f32)) as Value>::read(&mut input),
            Some((2.0, (true, 1.5)))
        );
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn who_comes_later_sees_what_repeats() -> Result<(), Box<dyn std::error::Error>> {
        use crate::entity::ai::test_support::{packets_on_sight, server_with_mods};
        use crate::mods::clients::tests::needs;
        use crate::net::java::login::tests::NeedsMods;
        use pumpkin_data::packet::CURRENT_MC_VERSION;
        use pumpkin_data::{dimension::Dimension, entity::EntityType};
        use pumpkin_protocol::MultiVersionJavaPacket;
        use pumpkin_util::math::vector3::Vector3;

        let folder = tempfile::tempdir()?;
        let mods = std::sync::Arc::new(NeedsMods(needs()));
        let server = server_with_mods(&folder, mods).await?;
        let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
        let place = Vector3::new(0.0, 80.0, 0.0);
        let cow = &EntityType::COW;
        let mob = crate::entity::r#type::from_type(cow, place, &world, Uuid::new_v4());
        assert!(world.add_entity_silent(mob.clone()));
        let play = |name: Option<&str>, repeats| {
            let animation = ModAnimation {
                entity: mob.get_entity().entity_uuid,
                name: name.map(str::to_owned),
                speed: 1.0,
                repeats,
            };
            world.play_mod_animation(mob.as_ref(), &animation);
        };
        // One that plays once does not end the one that repeats.
        let steps = [
            (Some("kit:wave"), false, None),
            (Some("kit:spin"), true, Some("kit:spin")),
            (Some("kit:wave"), false, Some("kit:spin")),
            (None, false, None),
        ];
        for (name, repeats, expected) in steps {
            play(name, repeats);
            let seen = packets_on_sight(&server, &world, &mob).await?;
            let payload = CCustomPayload::to_id(CURRENT_MC_VERSION);
            let mut shown = seen.iter().filter(|packet| packet.id == payload);
            let shown = shown.find_map(|packet| {
                let data = packet.payload.strip_prefix(&[CHANNEL.len() as u8])?;
                let mut input = Input(data.strip_prefix(CHANNEL.as_bytes())?);
                <(i32, Option<String>)>::read(&mut input)?.1
            });
            assert_eq!(shown.as_deref(), expected);
        }
        server.shutdown().await;
        Ok(())
    }
}
