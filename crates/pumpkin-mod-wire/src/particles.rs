//! Particles the server starts on clients that know the mods' particles.
//!
//! The content snapshot has one synced registry, [`REGISTRY`], with an entry for each particle
//! whose mod lets the server start it (`"synced": true` in `pumpkin/client.json`). The index of
//! an entry is its numeric id and its value is the vanilla particle shown to clients without
//! [`FEATURE`], or nothing. How it looks stays in the mod's `pumpkin/client.json`.
//!
//! The server offers [`FEATURE`] as optional. A client that selects it gets [`Spawn`]s on
//! [`CHANNEL`] during play. No other client is ever sent one, nor a mod particle's id.
use crate::WireError;

pub const FEATURE: &str = "pumpkin:particles";
pub const CHANNEL: &str = "pumpkin:particles_v1";
pub const REGISTRY: &str = "pumpkin:particle_type";
/// Most particles of one [`Spawn`].
pub const MAX_COUNT: u16 = 1024;
pub const MAX_SCALE: f32 = 16.0;
pub const MAX_LIFETIME: u16 = 1200;
pub const MAX_OPTIONS: usize = 1024;
const MAGIC: &[u8; 4] = b"PPS1";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// An id of `minecraft:particle_type`.
    Vanilla(u32),
    /// An index in [`REGISTRY`].
    Mod(u32),
}

/// Like vanilla's particle packet, with a look for each particle. `None` leaves that part as
/// the particle has it.
#[derive(Clone, Debug, PartialEq)]
pub struct Spawn {
    pub kind: Kind,
    /// Seen from up to 512 blocks and with few particles in the client's settings.
    pub far: bool,
    pub position: [f64; 3],
    /// How many. 0 is one particle at the exact position, moving by `spread` times `speed`.
    pub count: u16,
    pub spread: [f32; 3],
    pub speed: f32,
    /// Red, green, blue and alpha, in place of the particle's own.
    pub color: Option<[u8; 4]>,
    /// Times the particle's own size.
    pub scale: Option<f32>,
    /// In ticks, in place of the particle's own.
    pub lifetime: Option<u16>,
    /// A vanilla kind's options as in vanilla's packet, after the id. Empty for mod kinds.
    pub options: Vec<u8>,
}

impl Spawn {
    fn valid(&self) -> bool {
        self.position.iter().all(|value| value.is_finite())
            && self
                .spread
                .iter()
                .chain([&self.speed])
                .all(|value| value.is_finite())
            && self.count <= MAX_COUNT
            && self
                .scale
                .is_none_or(|scale| scale > 0.0 && scale <= MAX_SCALE)
            && self
                .lifetime
                .is_none_or(|ticks| (1..=MAX_LIFETIME).contains(&ticks))
            && self.options.len() <= MAX_OPTIONS
            && (matches!(self.kind, Kind::Vanilla(_)) || self.options.is_empty())
    }

    pub fn encode(&self) -> Result<Vec<u8>, WireError> {
        if !self.valid() {
            return Err(WireError::Limit);
        }
        let mut out = MAGIC.to_vec();
        let (kind, id) = match self.kind {
            Kind::Vanilla(id) => (0, id),
            Kind::Mod(id) => (1, id),
        };
        let flags = kind
            | u8::from(self.far) << 1
            | u8::from(self.color.is_some()) << 2
            | u8::from(self.scale.is_some()) << 3
            | u8::from(self.lifetime.is_some()) << 4;
        out.push(flags);
        out.extend(id.to_be_bytes());
        self.position
            .iter()
            .for_each(|value| out.extend(value.to_be_bytes()));
        out.extend(self.count.to_be_bytes());
        self.spread
            .iter()
            .for_each(|value| out.extend(value.to_be_bytes()));
        out.extend(self.speed.to_be_bytes());
        out.extend(self.color.iter().flatten());
        out.extend(self.scale.iter().flat_map(|scale| scale.to_be_bytes()));
        out.extend(self.lifetime.iter().flat_map(|ticks| ticks.to_be_bytes()));
        out.extend(&self.options);
        Ok(out)
    }

    pub fn decode(mut bytes: &[u8]) -> Result<Self, WireError> {
        fn take<const N: usize>(bytes: &mut &[u8]) -> Result<[u8; N], WireError> {
            let (value, rest) = bytes.split_first_chunk().ok_or(WireError::Malformed)?;
            *bytes = rest;
            Ok(*value)
        }
        let input = &mut bytes;
        if take::<4>(input)? != *MAGIC {
            return Err(WireError::Malformed);
        }
        let [flags] = take(input)?;
        if flags >= 1 << 5 {
            return Err(WireError::Malformed);
        }
        let set = |bit: u8| flags & 1 << bit != 0;
        let id = u32::from_be_bytes(take(input)?);
        let mut position = [0.0; 3];
        for value in &mut position {
            *value = f64::from_be_bytes(take(input)?);
        }
        let count = u16::from_be_bytes(take(input)?);
        let mut spread = [0.0; 3];
        for value in &mut spread {
            *value = f32::from_be_bytes(take(input)?);
        }
        let spawn = Self {
            kind: if set(0) {
                Kind::Mod(id)
            } else {
                Kind::Vanilla(id)
            },
            far: set(1),
            position,
            count,
            spread,
            speed: f32::from_be_bytes(take(input)?),
            color: if set(2) { Some(take(input)?) } else { None },
            scale: if set(3) {
                Some(f32::from_be_bytes(take(input)?))
            } else {
                None
            },
            lifetime: if set(4) {
                Some(u16::from_be_bytes(take(input)?))
            } else {
                None
            },
            options: input.to_vec(),
        };
        if spawn.valid() {
            Ok(spawn)
        } else {
            Err(WireError::Malformed)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn full() -> Spawn {
        Spawn {
            kind: Kind::Vanilla(21),
            far: true,
            position: [1.5, -2.0, 1e6],
            count: MAX_COUNT,
            spread: [0.5, 0.0, -1.0],
            speed: 0.25,
            color: Some([1, 2, 3, 4]),
            scale: Some(2.0),
            lifetime: Some(40),
            options: vec![9, 8, 7],
        }
    }

    #[test]
    fn spawns_round_trip_and_short_ones_are_refused() {
        let plain = Spawn {
            kind: Kind::Mod(3),
            far: false,
            color: None,
            scale: None,
            lifetime: None,
            options: Vec::new(),
            ..full()
        };
        for spawn in [
            full(),
            plain.clone(),
            Spawn {
                scale: Some(0.5),
                ..plain
            },
        ] {
            let bytes = spawn.encode().unwrap();
            assert_eq!(Spawn::decode(&bytes), Ok(spawn.clone()));
            for end in 0..bytes.len() - spawn.options.len() {
                assert!(Spawn::decode(&bytes[..end]).is_err(), "{end}");
            }
            if matches!(spawn.kind, Kind::Mod(_)) {
                assert!(Spawn::decode(&[bytes, vec![0]].concat()).is_err());
            }
        }
    }

    #[test]
    fn values_outside_the_bounds_are_refused_by_both_sides() {
        for bad in [
            Spawn {
                position: [f64::NAN, 0.0, 0.0],
                ..full()
            },
            Spawn {
                spread: [f32::INFINITY, 0.0, 0.0],
                ..full()
            },
            Spawn {
                speed: f32::NAN,
                ..full()
            },
            Spawn {
                count: MAX_COUNT + 1,
                ..full()
            },
            Spawn {
                scale: Some(0.0),
                ..full()
            },
            Spawn {
                scale: Some(f32::NAN),
                ..full()
            },
            Spawn {
                lifetime: Some(0),
                ..full()
            },
            Spawn {
                kind: Kind::Mod(0),
                ..full()
            },
            Spawn {
                options: vec![0; MAX_OPTIONS + 1],
                ..full()
            },
        ] {
            assert!(bad.encode().is_err(), "{bad:?}");
        }
        let mut bytes = full().encode().unwrap();
        // Written by hand: no time at all, and a flag nobody knows.
        let lifetime = bytes.len() - 5;
        bytes[lifetime..lifetime + 2].fill(0);
        assert!(Spawn::decode(&bytes).is_err());
        let mut bytes = full().encode().unwrap();
        bytes[4] |= 1 << 5;
        assert!(Spawn::decode(&bytes).is_err());
    }
}
