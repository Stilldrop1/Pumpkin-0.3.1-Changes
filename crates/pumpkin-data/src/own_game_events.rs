//! Game events from data packs, next to the generated vanilla list. Sculk sensors hear them.
use crate::game_event::GameEvent;
use std::sync::{Arc, LazyLock, PoisonError, RwLock};

#[derive(Debug, PartialEq, Eq, Hash)]
pub struct OwnGameEvent {
    /// `namespace:path`.
    pub name: &'static str,
    /// The vanilla one that decides which blocks and mobs hear it.
    pub like: GameEvent,
    pub radius: i32,
    /// The strength of the signal of a sculk sensor, up to 15.
    pub frequency: u8,
}

type Set = Arc<Vec<&'static OwnGameEvent>>;
static PUBLISHED: LazyLock<RwLock<Set>> = LazyLock::new(RwLock::default);

/// Replaces the game events that are not vanilla's.
pub fn publish(events: Vec<OwnGameEvent>) {
    // Vibrations keep references, and this only runs when a world is opened.
    let events = events.into_iter().map(|event| &*Box::leak(Box::new(event)));
    *PUBLISHED.write().unwrap_or_else(PoisonError::into_inner) = Arc::new(events.collect());
}

pub(crate) fn by_name(name: &str) -> Option<&'static OwnGameEvent> {
    // Vanilla names are never looked for here.
    if !name.contains(':') {
        return None;
    }
    let set = PUBLISHED.read().unwrap_or_else(PoisonError::into_inner);
    set.iter().copied().find(|event| event.name == name)
}

impl GameEvent {
    /// The vanilla event whose tags count for this one.
    #[must_use]
    pub const fn like(self) -> Self {
        match self {
            Self::Own(own) => own.like,
            vanilla => vanilla,
        }
    }
}
