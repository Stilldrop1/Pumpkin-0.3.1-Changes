//! Puts what mods add into the lists of the game, before the worlds are opened.
mod blocks;
mod effects;
mod jobs;
mod kinds;
mod mobs;

use blocks::Content;
pub use blocks::read_components;
use pumpkin_core::entity::mod_stats::{self, StatFormat};
use pumpkin_data::effect::StatusEffect;
use pumpkin_data::potion::Effect;
use pumpkin_data::{mod_attributes, mod_potions, mod_sounds};
use pumpkin_mod_loader::declarations::{ContentKind, Declaration, PotionEffect, StatisticFormat};
use std::collections::BTreeSet;
use std::path::Path;
use std::{fs, io};

/// Replaces what the lists have from mods. `world` remembers the potions, so that items keep
/// the name of a potion while its mod is gone.
pub fn publish(content: &[Declaration], world: &Path) -> Result<(), String> {
    kinds::publish(content, world)?;
    let mut statistics = std::collections::BTreeMap::new();
    let mut attributes = Vec::new();
    let mut potions = Vec::new();
    let mut blocks = Content::default();
    let mut mobs = Vec::new();
    let mut effects = Vec::new();
    for declaration in content {
        match declaration {
            Declaration::Content {
                kind: ContentKind::Mob,
                name,
                description,
            } => mobs.push((name.as_str(), description.as_slice())),
            Declaration::Content {
                kind: ContentKind::Effect,
                name,
                description,
            } => effects.push((name.as_str(), description.as_slice())),
            Declaration::Content {
                kind,
                name,
                description,
            } => blocks.add(*kind, name, description)?,
            Declaration::Statistic { name, format } => {
                let format = match format {
                    StatisticFormat::Default => StatFormat::Default,
                    StatisticFormat::DivideByTen => StatFormat::DivideByTen,
                    StatisticFormat::Distance => StatFormat::Distance,
                    StatisticFormat::Time => StatFormat::Time,
                };
                statistics.insert(name.clone(), format);
            }
            Declaration::Attribute {
                name,
                default,
                min,
                max,
                synced,
            } => attributes.push(mod_attributes::Declaration {
                name: name.clone(),
                default_value: *default,
                min_value: *min,
                max_value: *max,
                client_syncable: *synced,
            }),
            Declaration::Potion {
                name,
                color,
                effects,
            } => potions.push((name, color.cast_signed(), effects)),
            // The mod host keeps these, and sounds come later.
            Declaration::Listener(_)
            | Declaration::Sound { .. }
            | Declaration::Function { .. }
            | Declaration::Setting { .. }
            | Declaration::List { .. }
            | Declaration::ListEntry { .. }
            | Declaration::Command(_)
            | Declaration::Data { .. }
            | Declaration::Channel { .. } => {}
        }
    }
    if !content.is_empty() {
        attributes.extend(mod_attributes::Own::declarations());
    }
    // Effects can change the attributes of mods, items can use both, and potions have effects.
    mod_attributes::publish(attributes)
        .map_err(|refusal| format!("the attributes of mods were refused: {refusal:?}"))?;
    effects::publish(&effects)?;
    let potions = potions.into_iter().map(|(name, color, effects)| {
        let effects = effects.iter().map(|effect| {
            read_effect(effect)
                .ok_or_else(|| format!("{name} has the unknown effect {}", effect.effect))
        });
        let effects = effects.collect::<Result<Vec<_>, _>>()?;
        Ok::<_, String>((name.clone(), color, effects))
    });
    let potions = potions.collect::<Result<Vec<_>, _>>()?;
    blocks.publish(world)?;
    mod_stats::publish(statistics);
    publish_sounds(content);
    jobs::publish(content, world)?;
    mobs::publish(&mobs, world)?;
    publish_potions(potions, world)
}

/// The name, the color and the effects of each.
type Potions = Vec<(String, i32, Vec<Effect>)>;

/// The name, the color and the effects of each.
type Potions = Vec<(String, i32, Vec<Effect>)>;

fn publish_potions(mut potions: Potions, world: &Path) -> Result<(), String> {
    let names = potions.iter().map(|(name, ..)| name.clone()).collect();
    let gone = remember(&world.join("mod_potions.txt"), &names)
        .map_err(|error| format!("the potions of mods could not be remembered: {error}"))?;
    potions.sort_by(|a, b| a.0.cmp(&b.0));
    let present = potions
        .into_iter()
        .map(|(name, colour, effects)| (name, colour, effects, false));
    let gone = gone.into_iter().map(|name| (name, 0, Vec::new(), true));
    let numbered = (mod_potions::FIRST_ID..).zip(present.chain(gone));
    let potions = numbered.map(
        |(id, (name, colour, effects, retired))| mod_potions::ModPotion {
            id,
            name,
            effects,
            colour,
            retired,
        },
    );
    mod_potions::publish(potions.collect());
    Ok(())
}

fn publish_sounds(content: &[Declaration]) {
    let sounds = content.iter().filter_map(|declaration| match declaration {
        Declaration::Sound { name, range } => Some((name.clone(), *range)),
        _ => None,
    });
    mod_sounds::publish(sounds.collect());
}

fn read_effect(effect: &PotionEffect) -> Option<Effect> {
    let kind = StatusEffect::from_minecraft_name(&effect.effect)?;
    let ticks = i32::try_from(effect.ticks).ok()?;
    Some(Effect::new(kind, ticks, effect.amplifier))
}

/// Adds `names` to the file, and returns the names in it that are not in `names`.
fn remember(file: &Path, names: &BTreeSet<String>) -> io::Result<Vec<String>> {
    let known: BTreeSet<String> = match fs::read_to_string(file) {
        Ok(text) => text.lines().map(str::to_owned).collect(),
        Err(error) if error.kind() == io::ErrorKind::NotFound => BTreeSet::new(),
        Err(error) => return Err(error),
    };
    if !names.is_subset(&known) {
        let all: Vec<_> = known.union(names).map(String::as_str).collect();
        if let Some(folder) = file.parent() {
            fs::create_dir_all(folder)?;
        }
        let new = file.with_extension("tmp");
        fs::write(&new, all.join("\n") + "\n")?;
        fs::rename(&new, file)?;
    }
    Ok(known.difference(names).cloned().collect())
}

#[cfg(test)]
pub mod tests {
    use super::publish;
    use pumpkin_data::data_component_impl::IdOr;
    use pumpkin_data::{mod_attributes, mod_potions, mod_sounds};
    use pumpkin_mod_loader::declarations::{Declaration, PotionEffect};
    use std::sync::{Mutex, MutexGuard, PoisonError};

    /// What is published counts for the whole process, so tests that do it take turns.
    pub fn turn() -> MutexGuard<'static, ()> {
        static TURN: Mutex<()> = Mutex::new(());
        TURN.lock().unwrap_or_else(PoisonError::into_inner)
    }

    #[test]
    fn declared_things_are_found_and_a_lost_potion_keeps_its_name() {
        let _turn = turn();
        let world = tempfile::tempdir().unwrap();
        let potion = |effect: &str| Declaration::Potion {
            name: "kit:rush".into(),
            color: 0x12_34_56,
            effects: vec![PotionEffect {
                effect: effect.into(),
                ticks: 200,
                amplifier: 1,
            }],
        };
        let reach = Declaration::Attribute {
            name: "kit:reach".into(),
            default: 3.0,
            min: 0.0,
            max: 8.0,
            synced: true,
        };
        let horn = Declaration::Sound {
            name: "kit:horn".into(),
            range: Some(80.0),
        };
        publish(&[potion("minecraft:speed"), reach, horn], world.path()).unwrap();
        assert!(matches!(mod_sounds::find("kit:horn"),
            Some(IdOr::Value(sound)) if sound.range == Some(80.0)));
        let bell = mod_sounds::find("minecraft:block.bell.use");
        assert!(matches!(bell, Some(IdOr::Id(_))));
        assert!(mod_attributes::by_name("kit:reach").is_some());
        let id = mod_potions::usable_id_of("kit:rush").unwrap();
        assert_eq!(mod_potions::effects_of(id)[0].duration, 200);

        let unknown = publish(&[potion("kit:nothing")], world.path()).unwrap_err();
        assert_eq!(unknown, "kit:rush has the unknown effect kit:nothing");

        publish(&[], world.path()).unwrap();
        assert!(mod_attributes::by_name("kit:reach").is_none());
        assert!(mod_sounds::find("kit:horn").is_none());
        assert!(mod_potions::usable_id_of("kit:rush").is_none());
        let id = mod_potions::id_of("kit:rush").unwrap();
        assert_eq!(mod_potions::name_of(id).as_deref(), Some("kit:rush"));
    }
}
