//! Attributes declared by mods, next to the generated vanilla list.
//!
//! They get their numbers at startup. Saved data uses their names, as the numbers can change.
use crate::attributes::Attributes;
use std::sync::{Arc, LazyLock, PoisonError, RwLock};

/// The first number a mod attribute can have.
#[expect(
    clippy::cast_possible_truncation,
    reason = "vanilla attribute ids are u8"
)]
pub const FIRST_ID: u8 = Attributes::ALL.len() as u8;

/// What a mod says about its attribute. The name is `namespace:path`.
pub struct Declaration {
    pub name: String,
    pub default_value: f64,
    pub min_value: f64,
    pub max_value: f64,
    pub client_syncable: bool,
}

/// Attributes that mods get from the server.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Own {
    /// What the speed in water is multiplied with.
    SwimSpeed,
    /// From how many blocks away others see the name.
    NametagDistance,
    /// Above 0, a player can fly like in creative mode.
    CreativeFlight,
    /// Above 0, a player can glide without an elytra.
    Gliding,
}

impl Own {
    const ALL: [Self; 4] = [
        Self::SwimSpeed,
        Self::NametagDistance,
        Self::CreativeFlight,
        Self::Gliding,
    ];

    const fn name(self) -> &'static str {
        match self {
            Self::SwimSpeed => "pumpkin:swim_speed",
            Self::NametagDistance => "pumpkin:nametag_distance",
            Self::CreativeFlight => "pumpkin:creative_flight",
            Self::Gliding => "pumpkin:gliding",
        }
    }

    /// All of them, to publish them with those of mods.
    pub fn declarations() -> impl Iterator<Item = Declaration> {
        Self::ALL.into_iter().map(|own| {
            let (default_value, max_value) = match own {
                Self::SwimSpeed => (1.0, 1024.0),
                Self::NametagDistance => (64.0, 512.0),
                Self::CreativeFlight | Self::Gliding => (0.0, 1.0),
            };
            Declaration {
                name: own.name().to_owned(),
                default_value,
                min_value: 0.0,
                max_value,
                client_syncable: true,
            }
        })
    }

    /// Nothing if there are no mods.
    #[must_use]
    pub fn get(self) -> Option<&'static Attributes> {
        OWN.read().unwrap_or_else(PoisonError::into_inner)[self as usize]
    }
}

static OWN: RwLock<[Option<&'static Attributes>; 4]> = RwLock::new([None; 4]);

/// Why the declared attributes were refused.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// The name is taken, or has no namespace of its own.
    Name(String),
    /// The default is not between the smallest and largest value.
    Range(String),
    /// There are more than fit next to vanilla's.
    TooMany,
}

type Set = Arc<Vec<&'static Attributes>>;
static PUBLISHED: LazyLock<RwLock<Set>> = LazyLock::new(RwLock::default);

/// Replaces the mod attributes. They are numbered in the order of their names. If one is
/// refused, nothing changes.
pub fn publish(mut declared: Vec<Declaration>) -> Result<(), Refusal> {
    declared.sort_by(|a, b| a.name.cmp(&b.name));
    let mut set: Vec<&'static Attributes> = Vec::with_capacity(declared.len());
    for pair in declared.windows(2) {
        if pair[0].name == pair[1].name {
            return Err(Refusal::Name(pair[0].name.clone()));
        }
    }
    for (index, attribute) in declared.iter().enumerate() {
        let own_name = attribute
            .name
            .split_once(':')
            .is_some_and(|(namespace, path)| {
                !matches!(namespace, "" | "minecraft") && !path.is_empty()
            });
        if !own_name {
            return Err(Refusal::Name(attribute.name.clone()));
        }
        let in_range = attribute.min_value <= attribute.default_value
            && attribute.default_value <= attribute.max_value;
        if !in_range {
            return Err(Refusal::Range(attribute.name.clone()));
        }
        if index > usize::from(u8::MAX - FIRST_ID) {
            return Err(Refusal::TooMany);
        }
    }
    for (id, attribute) in (FIRST_ID..=u8::MAX).zip(declared) {
        // Items and entities keep references, and this only runs when mods are loaded.
        set.push(Box::leak(Box::new(Attributes {
            id,
            default_value: attribute.default_value,
            min_value: attribute.min_value,
            max_value: attribute.max_value,
            client_syncable: attribute.client_syncable,
            name: Box::leak(attribute.name.into_boxed_str()),
        })));
    }
    let own = Own::ALL.map(|own| {
        let mut all = set.iter().copied();
        all.find(|attribute| attribute.name == own.name())
    });
    *OWN.write().unwrap_or_else(PoisonError::into_inner) = own;
    *PUBLISHED.write().unwrap_or_else(PoisonError::into_inner) = Arc::new(set);
    Ok(())
}

/// The mod attributes, in the order of their numbers.
#[must_use]
pub fn declared() -> Set {
    PUBLISHED
        .read()
        .unwrap_or_else(PoisonError::into_inner)
        .clone()
}

/// A vanilla or mod attribute.
#[must_use]
pub fn by_id(id: u8) -> Option<&'static Attributes> {
    if id < FIRST_ID {
        return Attributes::ALL.iter().find(|attribute| attribute.id == id);
    }
    declared()
        .iter()
        .copied()
        .find(|attribute| attribute.id == id)
}

/// A vanilla or mod attribute. Names without a namespace are vanilla's.
#[must_use]
pub fn by_name(name: &str) -> Option<&'static Attributes> {
    let short = name.strip_prefix("minecraft:").unwrap_or(name);
    Attributes::ALL
        .iter()
        .find(|attribute| attribute.name.strip_prefix("minecraft:") == Some(short))
        .or_else(|| {
            declared()
                .iter()
                .copied()
                .find(|attribute| attribute.name == name)
        })
}

/// Whether a client without mods knows this attribute.
#[must_use]
pub const fn is_vanilla(attribute: &Attributes) -> bool {
    attribute.id < FIRST_ID
}

#[cfg(test)]
mod tests {
    use super::*;

    fn declaration(name: &str, default_value: f64) -> Declaration {
        Declaration {
            name: name.to_owned(),
            default_value,
            min_value: 0.0,
            max_value: 64.0,
            client_syncable: true,
        }
    }

    #[test]
    fn a_new_attribute_is_found_by_name_and_number() {
        for (index, attribute) in Attributes::ALL.iter().enumerate() {
            assert_eq!(usize::from(attribute.id), index);
        }
        let new = vec![declaration("kit:reach", 4.0), declaration("kit:aim", 1.0)];
        assert_eq!(publish(new), Ok(()));
        assert_eq!(by_name("kit:aim").map(|a| a.id), Some(FIRST_ID));
        assert_eq!(by_id(FIRST_ID + 1).map(|a| a.name), Some("kit:reach"));
        assert_eq!(by_name("armor").map(|a| a.id), Some(Attributes::ARMOR.id));

        // A refused list leaves the earlier one in place.
        let taken = vec![declaration("kit:a", 0.0), declaration("kit:a", 0.0)];
        assert_eq!(publish(taken), Err(Refusal::Name("kit:a".to_owned())));
        let vanilla = vec![declaration("minecraft:armor", 0.0)];
        assert!(matches!(publish(vanilla), Err(Refusal::Name(_))));
        let outside = vec![declaration("kit:b", 65.0)];
        assert_eq!(publish(outside), Err(Refusal::Range("kit:b".to_owned())));
        assert!(by_name("kit:reach").is_some());
    }
}
