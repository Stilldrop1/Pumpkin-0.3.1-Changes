//! Jobs of villagers that mods add, each with the blocks where it is done.
//!
//! Villagers and places are saved with the name of the job, so its number can change.
use crate::Block;
use crate::data_component_impl::{IdOr, SoundEvent};
use crate::item::Item;
use crate::poi_type::PoiType;
use std::collections::HashMap;
use std::sync::{PoisonError, RwLock};

/// The most jobs that mods can add, with those of missing mods.
pub const MAX: usize = 200;

pub struct Declaration {
    pub name: String,
    /// Villagers do it at one of these, which have no other use for villagers.
    pub blocks: Vec<&'static Block>,
    /// What villagers with it pick up.
    pub wants: Vec<&'static Item>,
    pub sound: Option<IdOr<SoundEvent>>,
}

/// What does not change any more, as the lists of vanilla have it too.
struct Job {
    name: &'static str,
    translation_key: &'static str,
    wants: &'static [&'static Item],
    /// None if its mod is gone. Villagers keep the job then, but can not do it.
    site: &'static [PoiType],
    sound: Option<IdOr<SoundEvent>>,
}

#[derive(Default)]
struct Table {
    jobs: Vec<Job>,
    by_state: HashMap<u16, u8>,
    /// Those of vanilla and of mods, from when they are first needed.
    all_sites: Option<&'static [PoiType]>,
}

static PUBLISHED: RwLock<Option<Table>> = RwLock::new(None);

/// Replaces the jobs of mods. `gone` are the names of those whose mod is missing.
pub fn publish(jobs: Vec<Declaration>, gone: Vec<String>) -> Result<(), String> {
    if jobs.len() + gone.len() > MAX {
        return Err("there are too many jobs".to_owned());
    }
    let mut table = Table::default();
    // This only runs when mods are loaded, so what it leaks stays small.
    let key = |name: &str| {
        let (space, path) = name.split_once(':').unwrap_or(("minecraft", name));
        &*Box::leak(format!("entity.{space}.villager.{path}").into_boxed_str())
    };
    for (number, job) in (0..).zip(jobs) {
        for block in job.blocks {
            for state in block.states {
                let state = state.id.as_u16();
                let own = table.by_state.insert(state, number);
                if own.is_some_and(|other| other != number)
                    || PoiType::vanilla_from_state_id(state).is_some()
                {
                    return Err(format!("{} is already used for something else", block.name));
                }
            }
        }
        table.jobs.push(Job {
            translation_key: key(&job.name),
            name: Box::leak(job.name.into_boxed_str()),
            wants: Box::leak(job.wants.into_boxed_slice()),
            site: Box::leak(Box::new([PoiType::Own(number)])),
            sound: job.sound,
        });
    }
    table.jobs.extend(gone.into_iter().map(|name| Job {
        translation_key: key(&name),
        name: Box::leak(name.into_boxed_str()),
        wants: &[],
        site: &[],
        sound: None,
    }));
    *PUBLISHED.write().unwrap_or_else(PoisonError::into_inner) = Some(table);
    Ok(())
}

fn table<T>(read: impl FnOnce(&Table) -> Option<T>) -> Option<T> {
    let published = PUBLISHED.read().unwrap_or_else(PoisonError::into_inner);
    published.as_ref().and_then(read)
}

fn job<T>(number: u8, read: impl FnOnce(&Job) -> T) -> Option<T> {
    table(|table| table.jobs.get(usize::from(number)).map(read))
}

pub(crate) fn by_number(number: i32) -> Option<u8> {
    let number = u8::try_from(number).ok()?;
    job(number, |_| number)
}

pub(crate) fn by_name(name: &str) -> Option<u8> {
    let index = table(|table| table.jobs.iter().position(|job| job.name == name))?;
    u8::try_from(index).ok()
}

pub(crate) fn by_site(state: u16) -> Option<u8> {
    table(|table| table.by_state.get(&state).copied())
}

pub(crate) fn name(number: u8) -> &'static str {
    job(number, |job| job.name).unwrap_or("none")
}

pub(crate) fn translation_key(number: u8) -> &'static str {
    job(number, |job| job.translation_key).unwrap_or("entity.minecraft.villager.none")
}

pub(crate) fn wants(number: u8) -> &'static [&'static Item] {
    job(number, |job| job.wants).unwrap_or_default()
}

pub(crate) fn site(number: u8) -> &'static [PoiType] {
    job(number, |job| job.site).unwrap_or_default()
}

/// Whether its mod is there.
#[must_use]
pub fn is_present(number: u8) -> bool {
    !site(number).is_empty()
}

/// What villagers sound like when they do it.
#[must_use]
pub fn sound(number: u8) -> Option<IdOr<SoundEvent>> {
    job(number, |job| job.sound.clone()).flatten()
}

/// These places of vanilla and those of mods.
pub(crate) fn all_sites(vanilla: &'static [PoiType]) -> &'static [PoiType] {
    let mut published = PUBLISHED.write().unwrap_or_else(PoisonError::into_inner);
    let Some(table) = published.as_mut() else {
        return vanilla;
    };
    let jobs = &table.jobs;
    table.all_sites.get_or_insert_with(|| {
        let own = jobs.iter().flat_map(|job| job.site);
        let all: Vec<_> = vanilla.iter().chain(own).copied().collect();
        Box::leak(all.into_boxed_slice())
    })
}

#[cfg(test)]
mod tests {
    use super::{Declaration, publish};
    use crate::Block;
    use crate::poi_type::PoiType;
    use crate::villager::VillagerProfession;

    #[test]
    fn a_job_of_a_mod_has_its_own_place() {
        let job = |name: &str, block| Declaration {
            name: name.to_owned(),
            blocks: vec![block],
            wants: Vec::new(),
            sound: None,
        };
        assert!(publish(vec![job("kit:cook", &Block::LOOM)], Vec::new()).is_err());
        let twice = ["kit:cook", "kit:baker"].map(|name| job(name, &Block::BOOKSHELF));
        assert!(publish(twice.into(), Vec::new()).is_err());

        let cook = job("kit:cook", &Block::BOOKSHELF);
        publish(vec![cook], vec!["kit:lost".to_owned()]).unwrap();
        let site = PoiType::from_state_id(Block::BOOKSHELF.default_state.id.as_u16()).unwrap();
        let cook = VillagerProfession::from_held_job_site(site).unwrap();
        assert_eq!((cook.to_name(), site.name()), ("kit:cook", "kit:cook"));
        assert_eq!(PoiType::from_name("kit:cook"), Some(site));
        assert_eq!(cook.translation_key(), "entity.kit.villager.cook");
        assert_eq!(VillagerProfession::from_i32(cook.to_i32()), Some(cook));
        let jobless = VillagerProfession::None.acquirable_job_site();
        assert!(jobless.contains(&site) && jobless.contains(&PoiType::Farmer));
        assert!(
            !VillagerProfession::Farmer
                .acquirable_job_site()
                .contains(&site)
        );

        let lost = VillagerProfession::from_name("kit:lost").unwrap();
        assert_eq!(
            (lost.to_name(), lost.held_job_site()),
            ("kit:lost", &[][..])
        );
        assert_eq!(VillagerProfession::from_name("kit:never"), None);
    }
}
