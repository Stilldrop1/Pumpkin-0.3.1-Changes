//! Mod attributes as clients learn them: one synced registry in the content
//! snapshot, entry = attribute key, value = [`Attribute`] as text.
//!
//! `UPDATE_ATTRIBUTES` and the `attribute_modifiers` item component name mod
//! attributes by the numeric [`Attribute::id`], which follows the vanilla ids
//! but not the entry order. The server requires [`FEATURE`] of every client
//! when the registry is present, so a client that cannot decode the ids is
//! refused at login.

pub const FEATURE: &str = "pumpkin:attributes";
pub const REGISTRY: &str = "pumpkin:attribute";

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Attribute {
    /// The id in the `minecraft:attribute` registry.
    pub id: u32,
    pub default: f64,
    pub min: f64,
    pub max: f64,
    /// Whether entities' values are sent to clients.
    pub synced: bool,
}

impl Attribute {
    /// `<id>;<default>;<min>;<max>;<synced>`, such as `40;4;0;64;true`.
    #[must_use]
    pub fn encode(&self) -> String {
        format!(
            "{};{};{};{};{}",
            self.id, self.default, self.min, self.max, self.synced
        )
    }

    #[must_use]
    pub fn decode(value: &[u8]) -> Option<Self> {
        let mut parts = std::str::from_utf8(value).ok()?.split(';');
        let mut next = || parts.next();
        let id = next()?.parse().ok()?;
        let mut number = || {
            next()?
                .parse::<f64>()
                .ok()
                .filter(|value| value.is_finite())
        };
        let (default, min, max) = (number()?, number()?, number()?);
        let synced = next()?.parse().ok()?;
        (parts.next().is_none() && min <= max && (min..=max).contains(&default)).then_some(Self {
            id,
            default,
            min,
            max,
            synced,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::Attribute;

    #[test]
    fn text_round_trips_and_bad_text_is_refused() {
        let reach = Attribute {
            id: 40,
            default: 4.5,
            min: -1.0,
            max: 1e30,
            synced: true,
        };
        assert_eq!(Attribute::decode(reach.encode().as_bytes()), Some(reach));
        assert_eq!(
            Attribute { max: 64.0, ..reach }.encode(),
            "40;4.5;-1;64;true"
        );
        for bad in [
            "",
            "40;4;0;64",
            "40;4;0;64;true;1",
            "40;9;0;8;true",
            "40;NaN;0;8;true",
            "-1;4;0;8;true",
        ] {
            assert_eq!(Attribute::decode(bad.as_bytes()), None, "{bad}");
        }
    }
}
