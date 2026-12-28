//! Light that mods gave to single places. It is saved with the data of the chunk.
use super::ChunkData;
use pumpkin_nbt::compound::NbtCompound;
use pumpkin_nbt::tag::NbtTag;
use pumpkin_util::math::position::BlockPos;
use rustc_hash::FxHashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};

const OWNER: &str = "pumpkin";
const NAME: &str = "own_light";

type Cell = (u8, i32, u8);

#[derive(Default)]
pub struct OwnLight {
    /// Nearly no chunk has any, so the light engine only looks here.
    any: AtomicBool,
    places: Mutex<FxHashMap<Cell, u8>>,
}

const fn cell(position: &BlockPos) -> Cell {
    let place = position.0;
    ((place.x & 15) as u8, place.y, (place.z & 15) as u8)
}

impl OwnLight {
    /// Two numbers for each place: x, z and the light together, and the height.
    #[must_use]
    pub fn read(custom_data: &NbtCompound) -> Self {
        let own = custom_data
            .get_compound(OWNER)
            .and_then(|own| own.get(NAME));
        let Some(NbtTag::IntArray(numbers)) = own else {
            return Self::default();
        };
        let (pairs, _) = numbers.as_chunks::<2>();
        let places = pairs.iter().map(|[packed, y]| {
            let part = |shift: i32| (packed >> shift & 15) as u8;
            ((part(0), *y, part(4)), part(8))
        });
        let places: FxHashMap<_, _> = places.collect();
        Self {
            any: AtomicBool::new(!places.is_empty()),
            places: Mutex::new(places),
        }
    }

    fn places(&self) -> MutexGuard<'_, FxHashMap<Cell, u8>> {
        self.places.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// 0 is none.
    #[must_use]
    pub fn at(&self, position: &BlockPos) -> u8 {
        if !self.any.load(Ordering::Relaxed) {
            return 0;
        }
        let light = self.places().get(&cell(position)).copied();
        light.unwrap_or(0)
    }

    /// The heights that have light of their own.
    #[must_use]
    pub fn heights(&self) -> Vec<i32> {
        if !self.any.load(Ordering::Relaxed) {
            return Vec::new();
        }
        self.places().keys().map(|(_, y, _)| *y).collect()
    }
}

impl ChunkData {
    /// Returns whether something changed. The light engine has to look at the place then.
    pub fn set_own_light(&self, position: &BlockPos, light: u8) -> bool {
        if light == 0 && !self.own_light.any.load(Ordering::Relaxed) {
            return false;
        }
        let mut places = self.own_light.places();
        let old = if light == 0 {
            places.remove(&cell(position))
        } else {
            places.insert(cell(position), light.min(15))
        };
        if old.unwrap_or(0) == light {
            return false;
        }
        let numbers = places.iter().flat_map(|((x, y, z), light)| {
            let packed = i32::from(*x) | i32::from(*z) << 4 | i32::from(*light) << 8;
            [packed, *y]
        });
        let numbers: Vec<_> = numbers.collect();
        self.own_light
            .any
            .store(!places.is_empty(), Ordering::Relaxed);
        drop(places);
        self.set_custom_data(OWNER, NAME, NbtTag::IntArray(numbers));
        true
    }
}
