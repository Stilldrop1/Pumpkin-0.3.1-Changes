//! Damage types from data packs and mods, next to the generated vanilla list.
use crate::damage::DamageType;
use crate::damage_kinds::POISON_KEY;
use crate::sound::Sound;
use std::borrow::Cow;
use std::sync::{Arc, LazyLock, PoisonError, RwLock};

/// The first number that is not vanilla's.
pub const FIRST_ID: u8 = 51;

pub struct PackDamage {
    /// `namespace:path`.
    pub name: Cow<'static, str>,
    pub kind: DamageType,
    pub rules: Rules,
}

/// What a damage type can say that vanilla's format has no place for.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Rules {
    /// Heard instead of the usual sound of whoever is hurt.
    pub sound: Option<Sound>,
    /// What damage to players is multiplied with on peaceful, easy, normal and hard. The scaling
    /// of the type does not count then.
    pub difficulty_factors: Option<[f32; 4]>,
    /// Used like `message_id` if an entity is to blame.
    pub message_by_entity: Option<String>,
    /// Used like `message_id` if an entity with a named item is to blame.
    pub message_with_item: Option<String>,
}

type Set = Arc<Vec<&'static PackDamage>>;
static PUBLISHED: LazyLock<RwLock<Set>> = LazyLock::new(RwLock::default);

/// Replaces the damage types that are not vanilla's.
pub fn publish(types: Vec<PackDamage>) {
    // Entities and commands keep references, and this only runs when a world is opened.
    let types = types.into_iter().map(|kind| &*Box::leak(Box::new(kind)));
    *PUBLISHED.write().unwrap_or_else(PoisonError::into_inner) = Arc::new(types.collect());
}

fn find(wanted: impl Fn(&PackDamage) -> bool) -> Option<&'static PackDamage> {
    let set = PUBLISHED
        .read()
        .unwrap_or_else(PoisonError::into_inner)
        .clone();
    set.iter().copied().find(|kind| wanted(kind))
}

static POISON: PackDamage = PackDamage {
    name: Cow::Borrowed(POISON_KEY),
    kind: DamageType::POISON,
    rules: Rules {
        sound: None,
        difficulty_factors: None,
        message_by_entity: None,
        message_with_item: None,
    },
};

pub(crate) fn by_name(name: &str) -> Option<&'static PackDamage> {
    if name == POISON_KEY {
        return Some(&POISON);
    }
    // Vanilla names are never looked for here.
    name.contains(':')
        .then(|| find(|kind| kind.name == name))
        .flatten()
}

pub(crate) fn by_id(id: u8) -> Option<&'static PackDamage> {
    if id == POISON.kind.id {
        return Some(&POISON);
    }
    (id >= FIRST_ID)
        .then(|| find(|kind| kind.kind.id == id))
        .flatten()
}

/// Nothing for the types of vanilla.
#[must_use]
pub fn rules(kind: &DamageType) -> Option<&'static Rules> {
    by_id(kind.id).map(|kind| &kind.rules)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data_component_impl::IDSetContent;

    #[test]
    fn a_damage_type_of_a_pack_is_found_by_name_and_number() {
        assert!(DamageType::from_id(FIRST_ID - 1).is_some());
        assert!(DamageType::from_id(FIRST_ID).is_none());
        publish(vec![PackDamage {
            name: "kit:arrow".into(),
            kind: DamageType {
                id: FIRST_ID,
                ..DamageType::CACTUS
            },
            rules: Rules::default(),
        }]);
        let own = DamageType::from_name("kit:arrow").unwrap();
        assert_eq!(own.id, FIRST_ID);
        assert_eq!(IDSetContent::to_string(&own), "kit:arrow");
        assert_eq!(<DamageType as IDSetContent>::from_id(51), Some(&own));
        assert!(rules(&own).is_some() && rules(&DamageType::ARROW).is_none());
        assert_eq!(DamageType::from_name("arrow"), Some(DamageType::ARROW));
        let vanilla = DamageType::IN_FIRE;
        assert_eq!(IDSetContent::to_string(&vanilla), "minecraft:in_fire");
    }
}
