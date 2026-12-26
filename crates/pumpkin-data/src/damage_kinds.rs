//! The poison damage type and the tags that sort damage by its kind. Vanilla has neither.
use crate::damage::DamageType;
use crate::tag::Tag;
use std::sync::LazyLock;

/// The name of [`DamageType::POISON`].
pub const POISON_KEY: &str = "pumpkin:poison";

impl DamageType {
    /// What the poison effect does. It is [`Self::MAGIC`] in every rule, tag and message, and
    /// clients are told magic. Packs can not have its number.
    pub const POISON: Self = Self {
        id: u8::MAX,
        ..Self::MAGIC
    };

    /// The number that clients are sent.
    #[must_use]
    pub const fn network_id(&self) -> u8 {
        if self.id == Self::POISON.id {
            Self::MAGIC.id
        } else {
            self.id
        }
    }
}

/// Packs and mods can add more to each.
const TAGS: [(&str, &[&str]); 6] = [
    (
        "pumpkin:is_magic",
        &[
            "magic",
            "indirect_magic",
            "dragon_breath",
            "sonic_boom",
            "thorns",
            "wither",
            "wither_skull",
            POISON_KEY,
        ],
    ),
    (
        "pumpkin:is_physical",
        &[
            "arrow",
            "falling_anvil",
            "falling_block",
            "falling_stalactite",
            "mace_smash",
            "mob_attack",
            "mob_attack_no_aggro",
            "mob_projectile",
            "player_attack",
            "spear",
            "spit",
            "sting",
            "thrown",
            "trident",
            "wind_charge",
        ],
    ),
    (
        "pumpkin:is_environment",
        &[
            "cactus",
            "campfire",
            "cramming",
            "drown",
            "dry_out",
            "fall",
            "falling_stalactite",
            "fly_into_wall",
            "freeze",
            "hot_floor",
            "in_fire",
            "in_wall",
            "lava",
            "lightning_bolt",
            "on_fire",
            "stalagmite",
            "starve",
            "sulfur_cube_hot",
            "sweet_berry_bush",
        ],
    ),
    (
        "pumpkin:is_technical",
        &["generic_kill", "out_of_world", "outside_border"],
    ),
    ("pumpkin:is_poison", &[POISON_KEY]),
    ("pumpkin:is_wither", &["wither", "wither_skull"]),
];

static BUILT: LazyLock<Vec<(&'static str, Tag)>> = LazyLock::new(|| {
    let tag = |(name, values): (&'static str, &'static [&'static str])| {
        let ids = values
            .iter()
            .filter_map(|value| DamageType::from_name(value));
        let ids: Vec<u16> = ids.map(|kind| kind.id.into()).collect();
        // No built-in tag has this number.
        let tag: Tag = (values, Box::leak(ids.into_boxed_slice()), u16::MAX);
        (name, tag)
    };
    TAGS.into_iter().map(tag).collect()
});

/// The tags with their names.
pub fn all() -> impl Iterator<Item = (&'static str, &'static Tag)> {
    BUILT.iter().map(|(name, tag)| (*name, tag))
}

pub(crate) fn find(name: &str) -> Option<&'static Tag> {
    all().find(|(own, _)| *own == name).map(|(_, tag)| tag)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data_component_impl::IDSetContent;
    use crate::pack_tags;
    use crate::tag::{self, RegistryKey, Taggable};

    #[test]
    fn poison_is_magic_for_vanilla_and_poison_for_mods() {
        for (name, tag) in all() {
            assert_eq!(tag.0.len(), tag.1.len(), "{name}");
        }
        let poison = DamageType::from_name(POISON_KEY).unwrap();
        assert_eq!(poison, DamageType::POISON);
        assert_ne!(poison, DamageType::MAGIC);
        assert_eq!(IDSetContent::to_string(&poison), POISON_KEY);
        assert_eq!(poison.network_id(), DamageType::MAGIC.id);
        assert!(poison.has_tag(&tag::DamageType::MINECRAFT_BYPASSES_ARMOR));
        assert_eq!(
            poison.is_tagged_with("#minecraft:bypasses_armor"),
            Some(true)
        );
        assert_eq!(poison.is_tagged_with("pumpkin:is_poison"), Some(true));
        let magic = DamageType::MAGIC;
        assert_eq!(magic.is_tagged_with("pumpkin:is_poison"), Some(false));
        assert_eq!(magic.is_tagged_with("pumpkin:is_magic"), Some(true));

        let sent = pack_tags::for_clients(RegistryKey::DamageType);
        let poison = u16::from(DamageType::POISON.id);
        assert!(
            sent.iter()
                .all(|(name, ids)| !name.starts_with("pumpkin:") && !ids.contains(&poison))
        );
    }
}
