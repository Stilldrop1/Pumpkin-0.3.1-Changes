//! Particles that mods start.
use super::World;
use super::mod_requests::RequestRefusal;
use crate::mods::fields::Value;
use pumpkin_data::particle::{Particle, ParticleField};
use pumpkin_protocol::codec::var_int::VarInt;
use pumpkin_protocol::java::client::play::{CCustomPayload, CParticle};
use pumpkin_util::math::vector3::Vector3;

/// Tells clients about particles that mods made themselves. It has the fields of [`ModParticles`]
/// in their order.
const CHANNEL: &str = "pumpkin:particles";
const MAX_COUNT: i32 = 1024;
const MAX_SIZE: f32 = 16.0;
const MAX_TICKS: i32 = 1200;

#[derive(Clone)]
pub struct ModParticles {
    /// One of vanilla, or one of the mod that only its client half knows.
    pub name: String,
    pub position: Vector3<f64>,
    /// With 0 there is one that moves by `spread` times `speed`.
    pub count: i32,
    pub spread: Vector3<f32>,
    pub speed: f32,
    /// Players see them from up to 512 blocks and not only from 32.
    pub far: bool,
    /// As `0xAARRGGBB`. Those of vanilla only take it if they come in colors.
    pub color: Option<i32>,
    /// Those of vanilla only take it if they come in sizes.
    pub size: Option<f32>,
    /// How long they last. Those of vanilla do not take it.
    pub ticks: Option<i32>,
}

impl ModParticles {
    fn vanilla(&self) -> Option<Particle> {
        let name = self.name.strip_prefix("minecraft:").unwrap_or(&self.name);
        Particle::from_name(name)
    }

    pub(super) fn check(&self, owner: &str) -> Result<(), RequestRefusal> {
        let known = self.vanilla().map_or_else(
            || {
                let namespace = self.name.split_once(':').map(|(namespace, _)| namespace);
                namespace == Some(owner)
            },
            |particle| options(particle, None, None).is_some(),
        );
        if !known {
            return Err(RequestRefusal::Unknown);
        }
        let size_fits = |size: f32| size > 0.0 && size <= MAX_SIZE;
        let numbers = [self.spread.x, self.spread.y, self.spread.z, self.speed];
        let fits = (0..=MAX_COUNT).contains(&self.count)
            && numbers.iter().all(|number| number.is_finite())
            && self.size.is_none_or(size_fits)
            && self
                .ticks
                .is_none_or(|ticks| (1..=MAX_TICKS).contains(&ticks));
        fits.then_some(()).ok_or(RequestRefusal::BadNumber)
    }

    /// The message for particles that vanilla does not have.
    fn message(&self) -> Vec<u8> {
        let mut out = Vec::new();
        Value::write(&self.name, &mut out);
        Value::write(&self.position, &mut out);
        Value::write(&self.count, &mut out);
        Value::write(&self.spread, &mut out);
        Value::write(&self.speed, &mut out);
        Value::write(&self.far, &mut out);
        Value::write(&self.color, &mut out);
        Value::write(&self.size, &mut out);
        Value::write(&self.ticks, &mut out);
        out
    }
}

/// The usual options of a particle of vanilla, with this color and size where it has them. Nothing
/// comes back for one that needs more than that, such as a block.
fn options(particle: Particle, color: Option<i32>, size: Option<f32>) -> Option<Vec<u8>> {
    let fields = particle.option_fields();
    let simple = |field: &ParticleField| matches!(field, ParticleField::Int | ParticleField::Float);
    if !fields.iter().all(simple) {
        return particle.default_options().map(<[u8]>::to_vec);
    }
    let mut usual = particle.default_options().unwrap_or_default();
    let mut options = Vec::new();
    for field in fields {
        let (now, rest) = match usual.split_first_chunk::<4>() {
            Some((now, rest)) => (Some(*now), rest),
            None => (None, usual),
        };
        usual = rest;
        options.extend(match field {
            ParticleField::Float => size
                .map(f32::to_be_bytes)
                .or(now)
                .unwrap_or(1f32.to_be_bytes()),
            // White.
            _ => color.map(i32::to_be_bytes).or(now).unwrap_or([255; 4]),
        });
    }
    Some(options)
}

impl World {
    pub(super) fn show_mod_particles(&self, shown: &ModParticles) {
        let reach: f64 = if shown.far { 512.0 } else { 32.0 };
        let players = self.players.load();
        let near = players.iter().filter(|player| {
            player.position().squared_distance_to_vec(&shown.position) <= reach.powi(2)
        });
        if let Some(particle) = shown.vanilla() {
            let options = options(particle, shown.color, shown.size).unwrap_or_default();
            let packet = CParticle::new(
                shown.far,
                false,
                shown.position,
                shown.spread,
                shown.speed,
                shown.count,
                VarInt(i32::from(particle.to_id())),
                &options,
            );
            near.for_each(|player| player.try_send_client_packet(&packet));
        } else {
            let message = shown.message();
            let packet = CCustomPayload::new(CHANNEL, &message);
            near.for_each(|player| player.try_send_client_packet(&packet));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{ModParticles, Particle, RequestRefusal, Vector3, options};
    use crate::mods::fields::{Input, Value};

    #[test]
    fn particles_of_vanilla_take_a_color_and_a_size() {
        let dust = options(Particle::Dust, Some(0x1234), Some(2.0));
        let wanted = [0x1234i32.to_be_bytes(), 2.0f32.to_be_bytes()].concat();
        assert_eq!(dust, Some(wanted));
        assert_eq!(
            options(Particle::Flame, Some(1), Some(2.0)),
            Some(Vec::new())
        );
        let usual = options(Particle::Effect, None, None);
        assert_eq!(usual.as_deref(), Particle::Effect.default_options());
        assert!(options(Particle::Item, None, None).is_none());
    }

    #[test]
    fn mods_only_start_their_own_particles() {
        let shown = |name: &str, count| ModParticles {
            name: name.to_owned(),
            position: Vector3::new(1.0, 2.0, 3.0),
            count,
            spread: Vector3::new(0.0, 0.0, 0.0),
            speed: 0.0,
            far: false,
            color: Some(5),
            size: None,
            ticks: Some(20),
        };
        let check = |name, count| shown(name, count).check("kit");
        assert_eq!(check("minecraft:flame", 3), Ok(()));
        assert_eq!(check("kit:spark", 3), Ok(()));
        assert_eq!(check("other:spark", 3), Err(RequestRefusal::Unknown));
        assert_eq!(check("kit:spark", 5000), Err(RequestRefusal::BadNumber));
        let message = shown("kit:spark", 3).message();
        let mut input = Input(&message);
        assert_eq!(String::read(&mut input).as_deref(), Some("kit:spark"));
    }
}
