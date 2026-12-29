//! What a mod wants to hear about its own items, as clients learn it: one synced registry in the
//! content snapshot, entry = item key, value = the hooks' names with commas between them.
//!
//! A client needs it to run a mod's client part for an item that is held or worn
//! ([`INVENTORY_TICK`]), and to know that a click may start a timed use ([`USE`], [`USE_FIRST`]).

pub const REGISTRY: &str = "pumpkin:item_hooks";
pub const USE: &str = "use";
pub const USE_FIRST: &str = "use_first";
pub const INVENTORY_TICK: &str = "inventory_tick";
/// Every hook; bit n of [`encode`]'s number stands for the name at n.
pub const NAMES: [&str; 8] = [
    USE,
    USE_FIRST,
    "use_tick",
    "release",
    "finish",
    "attack",
    "swing",
    INVENTORY_TICK,
];

/// The names of the bits that are set. `None` without any, or with an unknown one.
#[must_use]
pub fn encode(bits: u32) -> Option<String> {
    if bits == 0 || bits >> NAMES.len() != 0 {
        return None;
    }
    let names = NAMES
        .iter()
        .enumerate()
        .filter(|(bit, _)| bits >> bit & 1 != 0);
    Some(names.map(|(_, name)| *name).collect::<Vec<_>>().join(","))
}

/// The names in a value. A newer server may name hooks that [`NAMES`] doesn't have; pass over them.
#[must_use]
pub fn decode(value: &[u8]) -> Option<Vec<&str>> {
    let names: Vec<_> = std::str::from_utf8(value).ok()?.split(',').collect();
    names.iter().all(|name| !name.is_empty()).then_some(names)
}

#[cfg(test)]
mod tests {
    use super::{INVENTORY_TICK, NAMES, USE, decode, encode};

    #[test]
    fn names_round_trip_and_unknown_bits_are_refused() {
        assert_eq!(encode(0b1000_0001).as_deref(), Some("use,inventory_tick"));
        assert_eq!(
            decode(b"use,inventory_tick"),
            Some(vec![USE, INVENTORY_TICK])
        );
        assert_eq!(
            decode(encode(0xFF).unwrap_or_default().as_bytes()),
            Some(NAMES.to_vec())
        );
        assert_eq!((encode(0), encode(0x100)), (None, None));
        assert_eq!(
            (decode(b""), decode(b"use,"), decode(b"\xFF")),
            (None, None, None)
        );
        assert_eq!(decode(b"later"), Some(vec!["later"]));
    }
}
