//! The names of placed features from data packs and mods.
//!
//! They are set once, before a world is opened. What they place is in the world crate.
use crate::placed_feature::PlacedFeature;
use std::sync::OnceLock;

static NAMES: OnceLock<Vec<&'static str>> = OnceLock::new();

/// Sets the names, each `namespace:path`. This works once.
pub fn publish(names: Vec<String>) -> bool {
    let names = names.into_iter();
    let names = names.map(|name| &*Box::leak(name.into_boxed_str()));
    NAMES.set(names.collect()).is_ok()
}

pub(crate) fn by_name(name: &str) -> Option<PlacedFeature> {
    let index = names().iter().position(|known| *known == name)?;
    u16::try_from(index).ok().map(PlacedFeature::Pack)
}

pub(crate) fn name(index: u16) -> &'static str {
    names().get(usize::from(index)).copied().unwrap_or_default()
}

#[must_use]
pub fn names() -> &'static [&'static str] {
    NAMES.get().map_or(&[], Vec::as_slice)
}
