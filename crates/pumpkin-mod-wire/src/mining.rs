//! How fast a player mines one block, where a mod decided it.
//!
//! The server sends this when mining starts and whenever it changes. It is good for that
//! position, whatever stands there, until the next message; nothing is sent for blocks that
//! take their usual time. Then the client uses it instead of its own numbers. The server
//! also tells when a block is back to its usual time, with the usual numbers.

pub const CHANNEL: &str = "pumpkin:mining_v1";
const BYTES: usize = 17;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Mining {
    pub position: [i32; 3],
    /// How much of the block goes in one tick; 1 is all of it, 0 means it never breaks.
    pub progress: f32,
    /// Whether the player gets the drops.
    pub harvests: bool,
}
impl Mining {
    #[must_use]
    pub fn encode(&self) -> [u8; BYTES] {
        let mut bytes = [0; BYTES];
        for (to, from) in bytes.as_chunks_mut::<4>().0.iter_mut().zip(self.position) {
            to.copy_from_slice(&from.to_le_bytes());
        }
        bytes[12..16].copy_from_slice(&self.progress.to_le_bytes());
        bytes[16] = u8::from(self.harvests);
        bytes
    }

    /// `None` when it is not such a message.
    #[must_use]
    pub fn decode(bytes: &[u8]) -> Option<Self> {
        let bytes: &[u8; BYTES] = bytes.try_into().ok()?;
        let word = |at: usize| [bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]];
        let progress = f32::from_le_bytes(word(12));
        if !progress.is_finite() || progress < 0.0 || bytes[16] > 1 {
            return None;
        }
        Some(Self {
            position: [0, 4, 8].map(|at| i32::from_le_bytes(word(at))),
            progress,
            harvests: bytes[16] == 1,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::Mining;

    #[test]
    fn it_comes_back_as_it_was_and_nonsense_does_not() {
        let mining = Mining {
            position: [-30_000_000, -64, 7],
            progress: 0.2,
            harvests: true,
        };
        let bytes = mining.encode();
        assert_eq!(Mining::decode(&bytes), Some(mining));
        assert_eq!(Mining::decode(&bytes[1..]), None);
        let mut other = bytes;
        other[16] = 2;
        assert_eq!(Mining::decode(&other), None);
        for progress in [-1.0, f32::NAN, f32::INFINITY] {
            assert_eq!(
                Mining::decode(&Mining { progress, ..mining }.encode()),
                None
            );
        }
    }
}
