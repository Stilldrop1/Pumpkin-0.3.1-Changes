//! Puts the biomes of data packs and mods in place of others.
use pumpkin_data::chunk::Biome;
use pumpkin_data::pack_biomes::{self, Placement};
use rustc_hash::FxHashSet;

use super::{ActiveBiomeSupplier, BiomeSupplier};
use crate::generation::noise::router::multi_noise_sampler::MultiNoiseSampler;

/// The size of a region, in biome cells of 4 blocks.
const REGION: i32 = 64;

/// The biomes that vanilla would choose, and those of packs that take parts of them.
#[derive(Clone, Copy)]
pub struct PlacedBiomeSupplier {
    pub vanilla: ActiveBiomeSupplier,
    placements: &'static [Placement],
    seed: u64,
}

impl PlacedBiomeSupplier {
    #[must_use]
    pub fn new(vanilla: ActiveBiomeSupplier, seed: u64) -> Self {
        Self::with(vanilla, seed, pack_biomes::placements())
    }

    const fn with(
        vanilla: ActiveBiomeSupplier,
        seed: u64,
        placements: &'static [Placement],
    ) -> Self {
        Self {
            vanilla,
            placements,
            seed,
        }
    }

    #[must_use]
    pub const fn has_placements(&self) -> bool {
        !self.placements.is_empty()
    }

    /// What is at this place where vanilla would have `vanilla`.
    #[must_use]
    pub fn replace(&self, vanilla: &'static Biome, x: i32, z: i32) -> &'static Biome {
        let mut own = self.placements.iter();
        if !own.any(|placement| placement.over.contains(&vanilla.id)) {
            return vanilla;
        }
        let mut roll = region(self.seed, x, z);
        for placement in self.placements {
            if !placement.over.contains(&vanilla.id) {
                continue;
            }
            if roll < placement.chance {
                return placement.biome;
            }
            roll -= placement.chance;
        }
        vanilla
    }

    #[must_use]
    pub fn possible_biomes(&self) -> FxHashSet<u16> {
        let mut biomes = self.vanilla.possible_biomes();
        let own = self.placements.iter().filter(|placement| {
            let mut over = placement.over.iter();
            over.any(|id| biomes.contains(&u16::from(*id)))
        });
        let own: Vec<_> = own.map(|own| u16::from(own.biome.id)).collect();
        biomes.extend(own);
        biomes
    }
}

impl BiomeSupplier for PlacedBiomeSupplier {
    fn biome(&self, x: i32, y: i32, z: i32, noise: &mut MultiNoiseSampler<'_>) -> &'static Biome {
        let vanilla = self.vanilla.biome(x, y, z, noise);
        self.replace(vanilla, x, z)
    }
}

/// A number from 0 to 1 that is the same in the whole region around this place.
///
/// Every square has one center at a random place, and a region is what is closest to it.
fn region(seed: u64, x: i32, z: i32) -> f32 {
    let (square_x, square_z) = (x.div_euclid(REGION), z.div_euclid(REGION));
    let near = (-1..=1).flat_map(|dx| (-1..=1).map(move |dz| (square_x + dx, square_z + dz)));
    let centers = near.map(|(square_x, square_z)| {
        let random = mix(seed, square_x, square_z);
        let place = |square: i32, bits: u64| {
            i64::from(square) * i64::from(REGION) + (bits % REGION as u64) as i64
        };
        let dx = place(square_x, random) - i64::from(x);
        let dz = place(square_z, random >> 16) - i64::from(z);
        (dx * dx + dz * dz, random >> 40)
    });
    let (_, random) = centers.min().unwrap_or_default();
    random as f32 / (1u64 << 24) as f32
}

/// `SplitMix64` over the seed and the square. Worlds rely on it staying the same.
const fn mix(seed: u64, x: i32, z: i32) -> u64 {
    let square = ((x as u32 as u64) << 32) | z as u32 as u64;
    let mut value = seed ^ square.wrapping_mul(0x9E37_79B9_7F4A_7C15);
    value = (value ^ (value >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    value = (value ^ (value >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    value ^ (value >> 31)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::biome::FixedBiomeSupplier;

    fn over_plains(seed: u64) -> PlacedBiomeSupplier {
        let placements = vec![Placement {
            biome: &Biome::DESERT,
            over: vec![Biome::PLAINS.id],
            chance: 0.25,
        }];
        let vanilla = ActiveBiomeSupplier::Fixed(FixedBiomeSupplier::new(&Biome::PLAINS));
        PlacedBiomeSupplier::with(vanilla, seed, placements.leak())
    }

    #[test]
    fn a_biome_takes_its_part_of_the_others() {
        let supplier = over_plains(7);
        let places = (0..400).flat_map(|x| (0..400).map(move |z| (x * 16, z * 16)));
        let taken = places
            .filter(|(x, z)| supplier.replace(&Biome::PLAINS, *x, *z) == &Biome::DESERT)
            .count();
        let part = taken as f32 / 160_000.0;
        assert!((0.22..0.28).contains(&part), "{part}");
        assert!((0..400).all(|x| supplier.replace(&Biome::RIVER, x * 16, 0) == &Biome::RIVER));
        let possible = supplier.possible_biomes();
        assert!(possible.contains(&u16::from(Biome::DESERT.id)));
    }

    #[test]
    fn regions_are_connected_and_belong_to_the_seed() {
        let row = |seed| {
            let supplier = over_plains(seed);
            let row = (-2000..2000).map(|x| supplier.replace(&Biome::PLAINS, x, -5).id);
            row.collect::<Vec<_>>()
        };
        let first = row(7);
        let changes = first.windows(2).filter(|pair| pair[0] != pair[1]).count();
        assert!((1..100).contains(&changes), "{changes}");
        assert_eq!(first, row(7));
        assert_ne!(first, row(8));
    }
}
