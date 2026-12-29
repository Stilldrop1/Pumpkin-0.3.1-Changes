//! The enchantments that mod items have built in, as clients learn them: one synced registry
//! in the content snapshot, entry = item key, value = [`encode`]'s text.
//!
//! A stack's levels are its own and the built-in ones, whichever is higher, plus its bonus
//! levels: [`total`]. The bonus is text like the values here, in the stack's
//! `minecraft:custom_data` under [`BONUS`]. Only the stack's own levels can be changed.

pub const REGISTRY: &str = "pumpkin:innate_enchantments";
/// Key in the custom data that clients get. Servers never read it back.
pub const BONUS: &str = "pumpkin:bonus_enchantments";
pub const MAX_LEVEL: i32 = 255;
const MAX_ENCHANTMENTS: usize = 256;

/// `<enchantment>=<level>` separated by commas, such as `minecraft:sharpness=3,example:glow=1`.
#[must_use]
pub fn encode(levels: &[(String, i32)]) -> String {
    let levels = levels.iter().map(|(id, level)| format!("{id}={level}"));
    levels.collect::<Vec<_>>().join(",")
}

/// Reads built-in or bonus levels. A bonus may be negative.
#[must_use]
pub fn decode(value: &[u8]) -> Option<Vec<(String, i32)>> {
    let mut levels = Vec::new();
    for entry in std::str::from_utf8(value).ok()?.split(',') {
        let (id, level) = entry.split_once('=')?;
        if id.is_empty() || levels.len() == MAX_ENCHANTMENTS {
            return None;
        }
        levels.push((id.into(), level.parse().ok()?));
    }
    Some(levels)
}

/// The level that counts, or `None` when the stack doesn't have the enchantment.
#[must_use]
pub fn total(own: i32, built_in: i32, bonus: i32) -> Option<i32> {
    let level = own.max(built_in).saturating_add(bonus).min(MAX_LEVEL);
    (level > 0).then_some(level)
}

#[cfg(test)]
mod tests {
    use super::{decode, encode, total};

    #[test]
    fn text_round_trips_and_levels_add_up() {
        let levels = vec![
            ("minecraft:sharpness".into(), 3),
            ("example:glow".into(), -1),
        ];
        let text = encode(&levels);
        assert_eq!(text, "minecraft:sharpness=3,example:glow=-1");
        assert_eq!(decode(text.as_bytes()), Some(levels));
        for bad in ["", "a:b", "=1", "a:b=x", "a:b=1,"] {
            assert_eq!(decode(bad.as_bytes()), None, "{bad}");
        }
        assert_eq!(total(2, 3, 0), Some(3));
        assert_eq!(total(5, 3, 1), Some(6));
        assert_eq!(total(1, 0, -1), None);
        assert_eq!(total(200, 0, i32::MAX), Some(255));
    }
}
