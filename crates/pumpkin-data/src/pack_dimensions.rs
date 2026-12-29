//! Dimensions from data packs and mods, next to the generated vanilla list.
use crate::dimension::Dimension;
use std::sync::OnceLock;

static DIMENSIONS: OnceLock<Vec<Dimension>> = OnceLock::new();

/// Adds the dimensions. This works once, but the same ones can come again.
pub fn publish(dimensions: Vec<Dimension>) -> bool {
    let known = DIMENSIONS.get_or_init(|| dimensions.clone());
    *known == dimensions
}

#[must_use]
pub fn all() -> &'static [Dimension] {
    DIMENSIONS.get().map_or(&[], Vec::as_slice)
}

pub(crate) fn by_name(name: &str) -> Option<&'static Dimension> {
    let mut all = all().iter();
    all.find(|dimension| dimension.minecraft_name == name)
}
