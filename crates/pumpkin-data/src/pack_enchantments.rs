//! Enchantments from data packs and mods, next to the generated vanilla list.
use crate::enchantment::Enchantment;
use std::sync::{Arc, LazyLock, PoisonError, RwLock};

/// The first number that is not vanilla's.
pub const FIRST_ID: u8 = 43;

type Set = Arc<Vec<&'static Enchantment>>;
static PUBLISHED: LazyLock<RwLock<Set>> = LazyLock::new(RwLock::default);

/// Replaces the enchantments that are not vanilla's.
pub fn publish(enchantments: Vec<Enchantment>) {
    // Items keep references, and this only runs when a world is opened.
    let kept = enchantments
        .into_iter()
        .map(|own| &*Box::leak(Box::new(own)));
    *PUBLISHED.write().unwrap_or_else(PoisonError::into_inner) = Arc::new(kept.collect());
}

fn published() -> Set {
    let set = PUBLISHED.read().unwrap_or_else(PoisonError::into_inner);
    set.clone()
}

pub(crate) fn by_name(name: &str) -> Option<&'static Enchantment> {
    // Vanilla names are never looked for here.
    let found = || published().iter().copied().find(|own| own.name == name);
    name.contains(':').then(found).flatten()
}

pub(crate) fn by_id(id: u8) -> Option<&'static Enchantment> {
    let found = || published().iter().copied().find(|own| own.id == id);
    (id >= FIRST_ID).then(found).flatten()
}

/// All enchantments, those of vanilla first.
#[must_use]
pub fn all() -> Vec<&'static Enchantment> {
    let vanilla = Enchantment::ALL.iter().copied();
    vanilla.chain(published().iter().copied()).collect()
}

#[cfg(test)]
mod tests {
    use super::FIRST_ID;
    use crate::enchantment::Enchantment;

    #[test]
    fn own_numbers_start_after_those_of_vanilla() {
        assert_eq!(usize::from(FIRST_ID), Enchantment::ALL.len());
    }
}
