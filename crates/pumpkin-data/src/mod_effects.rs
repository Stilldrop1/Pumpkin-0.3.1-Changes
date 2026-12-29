//! Status effects declared by mods, next to the generated vanilla list.
//!
//! They get the numbers after vanilla's, once, before a world is opened. They are saved by name.
use crate::attributes::Attributes;
use crate::data_component_impl::Operation;
use crate::effect::{MobEffectCategory, Modifiers, StatusEffect};
use crate::entity::EntityType;
use crate::sound::Sound;
use crate::tag::Taggable;
use std::collections::HashSet;
use std::sync::OnceLock;

pub struct Declaration {
    /// `mod:path`.
    pub name: String,
    pub category: MobEffectCategory,
    pub color: i32,
    /// Each value counts once more for every level.
    pub modifiers: Vec<(&'static Attributes, f64, Operation)>,
    pub sound: Option<Sound>,
    pub rules: Rules,
}

/// What the game asks about an effect of a mod.
#[derive(Clone, Default)]
pub struct Rules {
    /// Which code of the mod runs for it. The game gives the bits their meaning.
    pub hooks: u32,
    /// How many ticks are between two runs of the code for ticks.
    pub every: i32,
    /// Names of entity types, or tags with a `#`. These never get the effect.
    pub immune: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// The effects are already there.
    TooLate,
    TooMany,
    BadName(String),
    NameTwice(String),
}

struct Table {
    effects: Vec<StatusEffect>,
    rules: Vec<Rules>,
}

static TABLE: OnceLock<Table> = OnceLock::new();

/// Adds the effects. The first one gets the number after the last one of vanilla. This works once.
pub fn publish(effects: Vec<Declaration>) -> Result<(), Refusal> {
    if TABLE.get().is_some() {
        return Err(Refusal::TooLate);
    }
    let table = build(effects)?;
    TABLE.set(table).map_err(|_| Refusal::TooLate)
}

/// How many vanilla effects there are.
const fn count() -> usize {
    StatusEffect::ALL.len()
}

fn build(declarations: Vec<Declaration>) -> Result<Table, Refusal> {
    let mut names = HashSet::new();
    let mut table = Table {
        effects: Vec::new(),
        rules: Vec::new(),
    };
    for declared in declarations {
        let name = declared.name;
        let Some((owner, path)) = name
            .split_once(':')
            .filter(|(owner, path)| *owner != "minecraft" && !path.is_empty())
        else {
            return Err(Refusal::BadName(name));
        };
        if !names.insert(name.clone()) {
            return Err(Refusal::NameTwice(name));
        }
        let id = u8::try_from(count() + table.effects.len()).map_err(|_| Refusal::TooMany)?;
        // These stay for as long as the server runs, like the vanilla effects.
        let leak = |text: String| -> &'static str { Box::leak(text.into_boxed_str()) };
        let modifiers = declared.modifiers.into_iter().enumerate();
        let modifiers = modifiers.map(|(index, (attribute, base_value, operation))| Modifiers {
            attribute,
            // Two changes of one attribute need two names.
            id: leak(format!("{owner}:effect.{path}.{index}")),
            base_value,
            operation,
        });
        table.effects.push(StatusEffect {
            minecraft_name: leak(name.clone()),
            id,
            category: declared.category,
            color: declared.color,
            translation_key: leak(format!("effect.{owner}.{}", path.replace('/', "."))),
            attribute_modifiers: Box::leak(modifiers.collect()),
            instantaneous: false,
            apply_sound: declared.sound,
            particle: None,
            fade_in_ticks: 0,
            fade_out_ticks: 0,
            fade_out_threshold_ticks: 0,
        });
        table.rules.push(declared.rules);
    }
    Ok(table)
}

/// The effects of all mods.
#[must_use]
pub fn all() -> &'static [StatusEffect] {
    TABLE.get().map_or(&[], |table| &table.effects)
}

pub(crate) fn by_id(id: u16) -> Option<&'static StatusEffect> {
    all().get(usize::from(id).checked_sub(count())?)
}

pub(crate) fn by_name(name: &str) -> Option<&'static StatusEffect> {
    all().iter().find(|effect| effect.minecraft_name == name)
}

/// Nothing if this is not an effect of a mod.
#[must_use]
pub fn rules(effect: &StatusEffect) -> Option<&'static Rules> {
    let index = usize::from(effect.id).checked_sub(count())?;
    TABLE.get()?.rules.get(index)
}

impl Rules {
    /// Whether entities of this type never get the effect.
    #[must_use]
    pub fn is_immune(&self, kind: &EntityType) -> bool {
        self.immune.iter().any(|name| {
            name.strip_prefix('#').map_or_else(
                || kind.key() == *name,
                |tag| kind.is_tagged_with(tag).unwrap_or_default(),
            )
        })
    }
}

impl StatusEffect {
    /// The effects of vanilla and of mods.
    pub fn all_with_mods() -> impl Iterator<Item = &'static Self> {
        Self::ALL.iter().copied().chain(all())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data_component_impl::IDSetContent;

    fn declared(name: &str) -> Declaration {
        Declaration {
            name: name.to_owned(),
            category: MobEffectCategory::Harmful,
            color: 0x40_80_20,
            modifiers: vec![(&Attributes::MOVEMENT_SPEED, -0.1, Operation::AddValue)],
            sound: None,
            rules: Rules {
                hooks: 1,
                every: 20,
                immune: vec!["#minecraft:undead".into(), "minecraft:pig".into()],
            },
        }
    }

    #[test]
    fn a_mod_effect_is_found_and_skips_its_mobs() {
        for (index, effect) in StatusEffect::ALL.iter().enumerate() {
            assert!(usize::from(effect.id) < count(), "{index}");
        }
        let refused = |effects| build(effects).err();
        assert_eq!(
            refused(vec![declared("minecraft:rot")]),
            Some(Refusal::BadName("minecraft:rot".into()))
        );
        assert_eq!(
            refused(vec![declared("kit:rot"), declared("kit:rot")]),
            Some(Refusal::NameTwice("kit:rot".into()))
        );

        publish(vec![declared("kit:rot")]).unwrap();
        let rot = StatusEffect::from_minecraft_name("kit:rot").unwrap();
        assert_eq!(StatusEffect::from_id(rot.registry_id()), Some(rot));
        assert_eq!(rot.translation_key, "effect.kit.rot");
        assert_eq!(StatusEffect::from_minecraft_name("kit:speed"), None);
        let rules = rules(rot).unwrap();
        assert!(rules.is_immune(&EntityType::PIG) && rules.is_immune(&EntityType::ZOMBIE));
        assert!(!rules.is_immune(&EntityType::COW));
        assert_eq!(publish(Vec::new()), Err(Refusal::TooLate));
    }
}
