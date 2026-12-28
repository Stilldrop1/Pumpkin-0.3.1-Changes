//! Animations of mods that clients play for an entity.
use super::World;
use super::mod_requests::RequestRefusal;
use crate::entity::EntityBase;
use crate::mods::fields::Value;
use pumpkin_protocol::java::client::play::CCustomPayload;
use uuid::Uuid;

/// Tells clients about an animation: the entity, its name and its speed. Without a name the ones
/// that play now stop.
const CHANNEL: &str = "pumpkin:animation";
const MAX_SPEED: f32 = 100.0;

#[derive(Clone, Debug)]
pub struct ModAnimation {
    pub entity: Uuid,
    /// One of the client half of the mod.
    pub name: Option<String>,
    /// How many times faster than usual it plays.
    pub speed: f32,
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

    fn message(&self, entity: i32) -> Vec<u8> {
        let mut out = Vec::new();
        Value::write(&entity, &mut out);
        Value::write(&self.name, &mut out);
        Value::write(&self.speed, &mut out);
        out
    }
}

impl World {
    pub(super) fn play_mod_animation(&self, entity: &dyn EntityBase, animation: &ModAnimation) {
        let message = animation.message(entity.get_entity().entity_id);
        self.broadcast_packet_all(&CCustomPayload::new(CHANNEL, &message));
    }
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
            };
            animation.check("kit").map(|()| animation.message(7))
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
        assert_eq!(f32::read(&mut input), Some(2.0));
    }
}
