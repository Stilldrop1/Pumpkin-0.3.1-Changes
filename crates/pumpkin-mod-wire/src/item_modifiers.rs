//! The attribute modifiers that mod items have built in, as clients learn them: one synced
//! registry in the content snapshot, entry = item key, value = [`encode`]'s text.
//!
//! A stack whose `minecraft:attribute_modifiers` component was changed carries its own list,
//! which replaces this one.

pub const REGISTRY: &str = "pumpkin:item_modifiers";
pub const MAX_MODIFIERS: usize = 256;
const OPERATIONS: [&str; 3] = ["add_value", "add_multiplied_base", "add_multiplied_total"];
const SLOTS: [&str; 11] = [
    "any", "mainhand", "offhand", "hand", "feet", "legs", "chest", "head", "armor", "body",
    "saddle",
];

#[derive(Clone, Debug, PartialEq)]
pub struct Modifier {
    /// A vanilla attribute such as `minecraft:armor`, or one from `pumpkin:attribute`.
    pub attribute: String,
    pub id: String,
    pub amount: f64,
    /// Vanilla's number: add value, add multiplied base, add multiplied total.
    pub operation: u8,
    /// Vanilla's number, from any (0) to saddle (10).
    pub slot: u8,
}

/// One line for each modifier: `<attribute>;<id>;<amount>;<operation>;<slot>`, such as
/// `minecraft:armor;example:helmet;2;add_value;head`. `None` for a number out of range.
#[must_use]
pub fn encode(modifiers: &[Modifier]) -> Option<String> {
    let lines = modifiers.iter().map(|m| {
        let operation = OPERATIONS.get(usize::from(m.operation))?;
        let slot = SLOTS.get(usize::from(m.slot))?;
        let plain = |name: &str| !name.is_empty() && !name.contains([';', '\n']);
        (m.amount.is_finite() && plain(&m.attribute) && plain(&m.id))
            .then(|| format!("{};{};{};{operation};{slot}", m.attribute, m.id, m.amount))
    });
    let lines = lines.collect::<Option<Vec<_>>>()?;
    (lines.len() <= MAX_MODIFIERS).then(|| lines.join("\n"))
}

#[must_use]
pub fn decode(value: &[u8]) -> Option<Vec<Modifier>> {
    let number = |names: &[&str], name| {
        names
            .iter()
            .position(|known| *known == name)
            .and_then(|at| u8::try_from(at).ok())
    };
    let mut modifiers = Vec::new();
    for line in std::str::from_utf8(value).ok()?.split('\n') {
        let parts: Vec<_> = line.split(';').collect();
        let [attribute, id, amount, operation, slot] = parts[..] else {
            return None;
        };
        if attribute.is_empty() || id.is_empty() || modifiers.len() == MAX_MODIFIERS {
            return None;
        }
        modifiers.push(Modifier {
            attribute: attribute.into(),
            id: id.into(),
            amount: amount
                .parse()
                .ok()
                .filter(|amount: &f64| amount.is_finite())?,
            operation: number(&OPERATIONS, operation)?,
            slot: number(&SLOTS, slot)?,
        });
    }
    Some(modifiers)
}

#[cfg(test)]
mod tests {
    use super::{MAX_MODIFIERS, Modifier, decode, encode};

    #[test]
    fn text_round_trips_and_bad_text_is_refused() {
        let armor = Modifier {
            attribute: "minecraft:armor".into(),
            id: "example:helmet".into(),
            amount: 2.0,
            operation: 0,
            slot: 7,
        };
        let speed = Modifier {
            amount: -0.1,
            operation: 2,
            slot: 0,
            ..armor.clone()
        };
        let text = encode(&[armor.clone(), speed.clone()]).unwrap_or_default();
        assert!(text.starts_with("minecraft:armor;example:helmet;2;add_value;head\n"));
        assert_eq!(decode(text.as_bytes()), Some(vec![armor.clone(), speed]));
        for wrong in [
            Modifier {
                operation: 3,
                ..armor.clone()
            },
            Modifier {
                slot: 11,
                ..armor.clone()
            },
            Modifier {
                amount: f64::NAN,
                ..armor.clone()
            },
            Modifier {
                id: "a;b".into(),
                ..armor.clone()
            },
        ] {
            assert_eq!(encode(&[wrong]), None);
        }
        assert_eq!(encode(&vec![armor; MAX_MODIFIERS + 1]), None);
        for bad in [
            "",
            "a:b;c:d;1;add_value",
            "a:b;c:d;1;add;head",
            "a:b;c:d;inf;add_value;head",
            "a:b;c:d;1;add_value;head;",
        ] {
            assert_eq!(decode(bad.as_bytes()), None, "{bad}");
        }
    }
}
