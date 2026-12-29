//! What takes the time of the server, for `/pumpkin timings`.
use crate::mods::calls;
use pumpkin_util::math::position::BlockPos;
use rustc_hash::FxHashMap;
use std::cmp::Reverse;
use std::fmt::{Display, Formatter};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

/// The rows of one recording. What does not fit is only counted.
const MAX_ROWS: usize = 65_536;

/// Something that ran.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Timed {
    BlockEntity(&'static str),
    /// Entities are told apart by their number.
    Entity(&'static str, i32),
    /// The plugin, if it is known, and the event.
    Plugin(Option<String>, &'static str),
    /// The place is a part of it.
    Mod(Box<calls::Place>),
}

/// Where it was.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Place {
    pub dimension: &'static str,
    pub position: BlockPos,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Cost {
    pub runs: u64,
    pub time: Duration,
    pub longest: Duration,
    /// The last place it was at.
    pub place: Option<Place>,
}

/// Entities move, so only blocks are told apart by their place.
type Key = (Timed, Option<Place>);

#[derive(Debug, Default)]
pub struct Costs {
    rows: FxHashMap<Key, Cost>,
    /// How many runs are missing in the rows.
    left_out: u64,
}

impl Costs {
    /// The most expensive first.
    #[must_use]
    pub fn rows(&self) -> Vec<(&Timed, &Cost)> {
        let mut rows: Vec<_> = self.rows.iter().map(|((it, _), cost)| (it, cost)).collect();
        rows.sort_by_key(|(_, cost)| Reverse(cost.time));
        rows
    }

    #[must_use]
    pub const fn left_out(&self) -> u64 {
        self.left_out
    }
}

/// One recording at a time. Without one, this costs almost nothing.
#[derive(Default)]
pub struct Timings {
    running: AtomicBool,
    costs: Mutex<Costs>,
}

impl Timings {
    fn costs(&self) -> MutexGuard<'_, Costs> {
        self.costs.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Whether this started a recording. There may be one already.
    pub fn start(&self) -> bool {
        !self.running.swap(true, Ordering::AcqRel)
    }

    pub fn finish(&self) -> Costs {
        self.running.store(false, Ordering::Release);
        std::mem::take(&mut *self.costs())
    }

    /// The time now, if someone wants to know how long the next thing takes.
    #[must_use]
    pub fn begin(&self) -> Option<Instant> {
        self.running.load(Ordering::Acquire).then(Instant::now)
    }

    /// Call it with what [`Self::begin`] returned.
    pub fn end(&self, begun: Option<Instant>, it: impl FnOnce() -> (Timed, Option<Place>)) {
        let Some(begun) = begun else {
            return;
        };
        let took = begun.elapsed();
        let (it, place) = it();
        let mut costs = self.costs();
        // It may have ended meanwhile.
        if !self.running.load(Ordering::Acquire) {
            return;
        }
        let fixed = place.filter(|_| !matches!(it, Timed::Entity(..)));
        let key = (it, fixed);
        if costs.rows.len() >= MAX_ROWS && !costs.rows.contains_key(&key) {
            costs.left_out += 1;
            return;
        }
        let cost = costs.rows.entry(key).or_default();
        cost.runs += 1;
        cost.time += took;
        cost.longest = cost.longest.max(took);
        cost.place = place;
    }
}

impl Display for Timed {
    fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::BlockEntity(name) => write!(f, "block entity {name}"),
            Self::Entity(name, number) => write!(f, "entity {name} {number}"),
            Self::Plugin(name, event) => {
                let name = name.as_deref().unwrap_or("unknown").escape_debug();
                write!(f, "plugin {name} in {event}")
            }
            Self::Mod(place) => write!(f, "mod {place}"),
        }
    }
}

impl Display for Place {
    fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
        let at = self.position.0;
        write!(f, "at {} {} {} in {}", at.x, at.y, at.z, self.dimension)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slow_things_come_first_with_their_place() {
        let timings = Timings::default();
        assert!(timings.begin().is_none());
        assert!(timings.start() && !timings.start());
        let ago = |milliseconds| Instant::now().checked_sub(Duration::from_millis(milliseconds));
        let place = |x| {
            Some(Place {
                dimension: "minecraft:overworld",
                position: BlockPos::new(x, 64, 0),
            })
        };
        let cow = || Timed::Entity("cow", 7);
        let furnace = || Timed::BlockEntity("minecraft:furnace");
        timings.end(ago(10), || (cow(), place(1)));
        timings.end(ago(10), || (cow(), place(2)));
        timings.end(ago(500), || (furnace(), place(3)));
        timings.end(ago(1), || (furnace(), place(4)));

        let costs = timings.finish();
        let rows = costs.rows();
        let names: Vec<_> = rows.iter().map(|(it, _)| it.to_string()).collect();
        assert_eq!(
            names[..2],
            ["block entity minecraft:furnace", "entity cow 7"]
        );
        assert_eq!((rows.len(), rows[1].1.runs), (3, 2));
        assert_eq!((rows[0].1.place, rows[1].1.place), (place(3), place(2)));
        // Nothing is left for the next recording.
        timings.end(ago(1), || (cow(), None));
        assert!(timings.finish().rows().is_empty());
    }
}
