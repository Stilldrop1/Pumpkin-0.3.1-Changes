//! What an item can do as a tool, such as stripping wood or shearing.
use crate::item::Item;
use crate::mod_items;
use crate::tag::{self, Taggable};

macro_rules! abilities {
    ($($ability:ident $name:literal: $vanilla:expr,)*) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum Ability {
            $($ability,)*
        }

        impl Ability {
            #[must_use]
            pub fn from_name(name: &str) -> Option<Self> {
                match name {
                    $($name => Some(Self::$ability),)*
                    _ => None,
                }
            }

            #[must_use]
            pub const fn name(self) -> &'static str {
                match self {
                    $(Self::$ability => $name,)*
                }
            }

            fn is_vanilla(self, item: &Item) -> bool {
                let test: fn(&Item) -> bool = match self {
                    $(Self::$ability => $vanilla,)*
                };
                test(item)
            }
        }
    };
}

fn is_axe(item: &Item) -> bool {
    item.has_tag(&tag::Item::MINECRAFT_AXES)
}

fn is_shears(item: &Item) -> bool {
    item == &Item::SHEARS
}

abilities! {
    AxeStrip "axe_strip": is_axe,
    AxeScrape "axe_scrape": is_axe,
    AxeWaxOff "axe_wax_off": is_axe,
    HoeTill "hoe_till": |item| item.has_tag(&tag::Item::MINECRAFT_HOES),
    ShovelFlatten "shovel_flatten": |item| item.has_tag(&tag::Item::MINECRAFT_SHOVELS),
    ShearsDig "shears_dig": is_shears,
    ShearsHarvest "shears_harvest": is_shears,
    ShearsRemoveArmor "shears_remove_armor": is_shears,
    ShearsCarve "shears_carve": is_shears,
    ShearsDisarm "shears_disarm": is_shears,
    ShearsTrim "shears_trim": is_shears,
    BrushBrush "brush_brush": |item| item == &Item::BRUSH,
    FirestarterLight "firestarter_light": |item| item == &Item::FLINT_AND_STEEL,
    FishingRodCast "fishing_rod_cast": |item| item == &Item::FISHING_ROD,
    LeadTie "lead_tie": |item| item == &Item::LEAD,
    NameTagName "name_tag_name": |item| item == &Item::NAME_TAG,
}

impl Ability {
    #[must_use]
    pub const fn bit(self) -> u32 {
        1 << self as u32
    }
}

impl Item {
    /// What the mod of this item says that it can do.
    #[must_use]
    pub fn own_abilities(&self) -> Option<u32> {
        mod_items::rules(self)?.abilities
    }

    /// Whether this item can do it. Items of mods that say nothing can do what their example can.
    #[must_use]
    pub fn can(&self, ability: Ability) -> bool {
        self.own_abilities().map_or_else(
            || {
                let example = mod_items::example(self.id);
                ability.is_vanilla(self) || example.is_some_and(|item| ability.is_vanilla(item))
            },
            |own| own & ability.bit() != 0,
        )
    }

    /// Whether the mod of this item takes away what its example can do.
    #[must_use]
    pub fn lacks(&self, ability: Ability) -> bool {
        self.own_abilities()
            .is_some_and(|own| own & ability.bit() == 0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vanilla_tools_can_do_what_they_do_in_vanilla() {
        let can = |item: &Item| {
            let names = [
                "axe_scrape",
                "hoe_till",
                "shears_carve",
                "firestarter_light",
            ];
            names.map(|name| item.can(Ability::from_name(name).unwrap()))
        };
        assert_eq!(can(&Item::IRON_AXE), [true, false, false, false]);
        assert_eq!(can(&Item::IRON_HOE), [false, true, false, false]);
        assert_eq!(can(&Item::SHEARS), [false, false, true, false]);
        assert_eq!(can(&Item::FLINT_AND_STEEL), [false, false, false, true]);
        assert_eq!(can(&Item::STICK), [false; 4]);
        assert_eq!(Ability::from_name("dance"), None);
        assert_eq!(Ability::ShearsDig.name(), "shears_dig");
    }
}
