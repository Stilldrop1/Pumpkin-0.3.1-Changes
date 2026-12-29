//! Statistics declared by mods. Players keep them by name.
use std::collections::BTreeMap;
use std::sync::{Arc, LazyLock, PoisonError, RwLock};

/// How a statistic is shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StatFormat {
    Default,
    DivideByTen,
    Distance,
    Time,
}

/// The formats of the statistics by name, `namespace:path`.
type Declared = Arc<BTreeMap<String, StatFormat>>;
static PUBLISHED: LazyLock<RwLock<Declared>> = LazyLock::new(RwLock::default);

/// Replaces the statistics of mods.
pub fn publish(stats: BTreeMap<String, StatFormat>) {
    *PUBLISHED.write().unwrap_or_else(PoisonError::into_inner) = Arc::new(stats);
}

#[must_use]
pub fn declared() -> Declared {
    PUBLISHED
        .read()
        .unwrap_or_else(PoisonError::into_inner)
        .clone()
}
