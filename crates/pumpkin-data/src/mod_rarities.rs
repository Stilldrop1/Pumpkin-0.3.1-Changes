//! Rarities declared by mods, next to the four of vanilla.
//!
//! Items are saved with the name of their rarity, so its number can change.
use crate::data_component_impl::Rarity;
use std::sync::{PoisonError, RwLock};

/// The number of the first one.
const FIRST_ID: i32 = 4;

struct Own {
    name: &'static str,
    /// Its mod is gone. Items keep it, and clients see a common one.
    retired: bool,
}

static PUBLISHED: RwLock<Vec<Own>> = RwLock::new(Vec::new());

/// Replaces the rarities of mods with these names, and whether the mod of each is gone. If there
/// are too many, nothing changes and the answer is false.
#[must_use]
pub fn publish(rarities: Vec<(String, bool)>) -> bool {
    if rarities.len() > usize::from(u8::MAX) {
        return false;
    }
    let own = rarities.into_iter().map(|(name, retired)| Own {
        // This only runs when mods are loaded.
        name: Box::leak(name.into_boxed_str()),
        retired,
    });
    *PUBLISHED.write().unwrap_or_else(PoisonError::into_inner) = own.collect();
    true
}

fn get<T>(number: u8, read: impl Fn(&Own) -> T) -> Option<T> {
    let own = PUBLISHED.read().unwrap_or_else(PoisonError::into_inner);
    own.get(usize::from(number)).map(read)
}

pub(crate) fn name(number: u8) -> &'static str {
    get(number, |own| own.name).unwrap_or("common")
}

pub(crate) fn by_name(name: &str) -> Option<Rarity> {
    let own = PUBLISHED.read().unwrap_or_else(PoisonError::into_inner);
    let index = own.iter().position(|own| own.name == name)?;
    u8::try_from(index).ok().map(Rarity::Own)
}

pub(crate) fn id(number: u8) -> i32 {
    FIRST_ID + i32::from(number)
}

pub(crate) fn by_id(id: i32) -> Option<Rarity> {
    let number = u8::try_from(id.checked_sub(FIRST_ID)?).ok()?;
    get(number, |own| own.retired)
        .is_some_and(|retired| !retired)
        .then_some(Rarity::Own(number))
}

/// What clients are told.
pub(crate) fn client_form(number: u8) -> Rarity {
    by_id(id(number)).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::{Rarity, publish};

    #[test]
    fn a_lost_rarity_is_kept_and_clients_see_a_common_one() {
        let rarities = [("kit:fine", false), ("kit:lost", true)];
        let rarities = rarities.map(|(name, retired)| (name.to_owned(), retired));
        assert!(publish(rarities.into()));
        let [fine, lost] = ["kit:fine", "kit:lost"].map(|name| {
            let rarity = Rarity::from_name(name).unwrap();
            assert_eq!(rarity.to_name(), name);
            rarity
        });
        assert_eq!((fine.to_id(), Rarity::from_id(4)), (4, Some(fine)));
        let shown = (fine.for_clients(), lost.for_clients());
        assert_eq!(shown, (fine, Rarity::Common));
        assert_eq!(
            (Rarity::from_id(5), Rarity::from_name("kit:no")),
            (None, None)
        );
    }
}
