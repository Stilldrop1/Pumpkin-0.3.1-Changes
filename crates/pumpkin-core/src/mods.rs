//! How the game talks to mods. The code that runs them is in `pumpkin-mod-loader`.
pub mod calls;
pub mod clients;
pub mod commands;
pub mod data;
#[cfg(test)]
mod event_tests;
pub mod fields;
pub mod hooks;
mod names;
pub mod operations;
#[cfg(test)]
mod our_calls;
#[cfg(test)]
mod permission_tests;
pub mod permissions;
#[cfg(test)]
pub(crate) mod player_tests;
pub mod questions;
#[cfg(test)]
pub mod restart_tests;
#[cfg(test)]
pub(crate) mod rule_tests;
#[cfg(test)]
mod start_tests;
mod stores;
pub(crate) mod teleports;

use crate::server::Server;
use pumpkin_data::dimension::Dimension;
use pumpkin_world::generation::generator::WorldgenOverlay;
use std::path::PathBuf;
use std::sync::Weak;

/// Told once, when the worlds are there, before the first tick and before plugins are loaded.
pub const SERVER_STARTING: &str = "pumpkin:server_starting";
/// Told once, when the worlds are ready and before players can join.
pub const SERVER_STARTED: &str = "pumpkin:server_started";
/// Told once, after the last player left and before the worlds are saved.
pub const SERVER_STOPPING: &str = "pumpkin:server_stopping";
/// Asked before an entity gets a status effect. The data is the world, the entity, the name of the
/// effect, how many ticks it has and its level.
pub const EFFECT_ADDING: &str = "pumpkin:effect_adding";
/// Asked before a status effect ends. The data is like for [`EFFECT_ADDING`], and then why: 0 if
/// something removes it, 1 if it ran out and 2 if the entity died. Only the first can be refused.
pub const EFFECT_ENDING: &str = "pumpkin:effect_ending";
/// Everything that mods can listen to. The events of plugins are named like their types, so
/// `BlockBreakEvent` is `pumpkin:block_break`.
#[must_use]
pub fn events() -> Vec<&'static str> {
    let mut events = names::PLUGIN_EVENTS.to_vec();
    events.extend([
        SERVER_STARTING,
        SERVER_STARTED,
        SERVER_STOPPING,
        EFFECT_ADDING,
        EFFECT_ENDING,
    ]);
    events.extend(questions::ALL);
    events
}

/// The data of a mod in the form of a data pack.
#[derive(Clone, Debug)]
pub struct ModPack {
    /// The id of the mod.
    pub id: String,
    /// The folder that `data` is in.
    pub root: PathBuf,
}

/// What mods want to happen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Answer {
    /// The game decides as it does without mods.
    Usual,
    /// It happens, even if the game would not allow it.
    Yes,
    No,
}

/// The mods of a server. Its functions wait until the mods are done, so do not hold a lock that
/// other code of the tick needs.
pub trait Mods: Send + Sync {
    /// The data of the mods, in the order that they were loaded in.
    fn data_packs(&self) -> Vec<ModPack>;

    /// What mods add to the chunks of a world while they are made. This is asked once for each
    /// world, before there are any.
    fn world_workers(&self, _dimension: &Dimension, _seed: u64) -> Vec<WorldgenOverlay> {
        Vec::new()
    }

    /// What clients need to join. This stays the same while the server runs.
    fn client_needs(&self) -> &clients::ClientNeeds;

    /// Gives the mods the server that they can ask things of.
    fn connect(&self, server: Weak<Server>);

    /// Runs what mods planned for this tick. `time` is the age of the world in ticks.
    fn tick(&self, time: i64);

    /// An entity died or was removed for good. Locks can be held, so no code of mods runs here.
    fn entity_gone(&self, _id: uuid::Uuid) {}

    /// The commands of the mods.
    fn commands(&self) -> Vec<commands::ModCommand>;

    /// Runs the command `name`. Nothing comes back if its mod failed.
    fn run_command(&self, name: &str, data: &[u8]) -> Option<Vec<u8>>;

    /// Runs the code that a mod has for its block, item or other thing `name`. Nothing comes back
    /// if the mod failed.
    fn run_hook(&self, name: &str, data: &[u8]) -> Option<Vec<u8>>;

    /// Whether a mod listens to `event`. Ask this before collecting the data of an event.
    fn listens(&self, event: &str) -> bool;

    fn notify(&self, event: &str, data: &[u8]);

    /// Returns the answer of the mods, and the data with their changes. `valid` checks these.
    fn ask(&self, event: &str, data: Vec<u8>, valid: &dyn Fn(&[u8]) -> bool) -> (Answer, Vec<u8>);
}

#[cfg(test)]
pub mod tests {
    use super::{Answer, ModPack, Mods, clients};
    use crate::entity::RemovalReason;
    use crate::entity::ai::test_support::server_with_mods;
    use crate::entity::r#type::from_type;
    use crate::plugin::PluginManager;
    use crate::plugin::api::events::Payload;
    use crate::plugin::api::events::block::block_break::BlockBreakEvent;
    use crate::test_support::TestWorld;
    use pumpkin_data::Block;
    use pumpkin_data::dimension::Dimension;
    use pumpkin_data::entity::EntityType;
    use pumpkin_util::math::position::BlockPos;
    use pumpkin_util::math::vector3::Vector3;
    use std::sync::{Arc, Mutex};

    /// Answers with the last byte of the data and changes the experience.
    struct Test {
        answer: Mutex<Answer>,
        experience: u8,
        broken: bool,
    }

    pub static NO_NEEDS: clients::ClientNeeds = clients::ClientNeeds {
        content: false,
        mods: Vec::new(),
        channels: std::collections::BTreeMap::new(),
        messages: Vec::new(),
    };

    impl Mods for Test {
        fn data_packs(&self) -> Vec<ModPack> {
            Vec::new()
        }
        fn client_needs(&self) -> &clients::ClientNeeds {
            &NO_NEEDS
        }
        fn connect(&self, _server: std::sync::Weak<crate::server::Server>) {}
        fn tick(&self, _time: i64) {}
        fn entity_gone(&self, _id: uuid::Uuid) {
            *self.answer.lock().unwrap() = Answer::No;
        }
        fn commands(&self) -> Vec<super::commands::ModCommand> {
            Vec::new()
        }
        fn run_command(&self, _name: &str, _data: &[u8]) -> Option<Vec<u8>> {
            None
        }
        fn run_hook(&self, _name: &str, _data: &[u8]) -> Option<Vec<u8>> {
            None
        }
        fn listens(&self, event: &str) -> bool {
            event == "pumpkin:block_break"
        }
        fn notify(&self, _event: &str, _data: &[u8]) {}
        fn ask(
            &self,
            _event: &str,
            data: Vec<u8>,
            valid: &dyn Fn(&[u8]) -> bool,
        ) -> (Answer, Vec<u8>) {
            let mut changed = data.clone();
            // The experience is in front of the two flags.
            let end = changed.len();
            changed[end - 3] = self.experience;
            if self.broken {
                changed[0] ^= 1;
            }
            let data = if valid(&changed) { changed } else { data };
            (*self.answer.lock().unwrap(), data)
        }
    }

    #[test]
    fn a_mod_changes_and_answers_an_event() {
        let world = TestWorld::new();
        let fire = |answer, broken, cancelled| {
            let mods = Test {
                answer: Mutex::new(answer),
                experience: 9,
                broken,
            };
            let manager = PluginManager::new(Vec::new()).with_mods(Some(Arc::new(mods)));
            assert!(manager.has_handlers::<BlockBreakEvent>());
            let world = Arc::clone(&world);
            let position = BlockPos::new(1, 2, 3);
            let mut event = BlockBreakEvent::new(world, None, &Block::STONE, position, 5, true);
            event.cancelled = cancelled;
            let event = manager.ask_mods(event);
            (event.cancelled, event.exp)
        };
        assert_eq!(fire(Answer::Usual, false, false), (false, 9));
        assert_eq!(fire(Answer::No, false, false), (true, 9));
        assert_eq!(fire(Answer::Yes, false, true), (false, 9));
        assert_eq!(fire(Answer::Usual, false, true), (true, 9));
        // The world can not be changed, so nothing is.
        assert_eq!(fire(Answer::Usual, true, false), (false, 5));
    }

    #[tokio::test]
    async fn mods_learn_which_entities_do_not_come_back() -> Result<(), Box<dyn std::error::Error>>
    {
        let folder = tempfile::tempdir()?;
        let mods = Arc::new(Test {
            answer: Mutex::new(Answer::Usual),
            experience: 0,
            broken: false,
        });
        let server = server_with_mods(&folder, mods.clone()).await?;
        let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
        let remove = |reason| {
            let place = Vector3::new(1.0, 64.0, 1.0);
            let cow = from_type(&EntityType::COW, place, &world, uuid::Uuid::new_v4());
            assert!(world.add_entity_silent(cow.clone()));
            assert!(world.remove_entity_with_reason(cow.as_ref(), reason));
            *mods.answer.lock().unwrap()
        };
        assert_eq!(remove(RemovalReason::UnloadedToChunk), Answer::Usual);
        assert_eq!(remove(RemovalReason::Killed), Answer::No);
        server.shutdown().await;
        Ok(())
    }

    /// The list is needed at the start, before any event is fired.
    #[test]
    #[cfg_attr(target_os = "android", ignore = "the emulator has no source tree")]
    fn every_event_of_plugins_is_listed() {
        fn add(folder: &std::path::Path, count: &mut usize) {
            for entry in std::fs::read_dir(folder).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    add(&path, count);
                } else {
                    let text = std::fs::read_to_string(path).unwrap();
                    let derives = text
                        .lines()
                        .filter(|line| line.starts_with("#[derive(") && line.contains("Event"));
                    *count += derives.count();
                }
            }
        }
        let mut count = 0;
        let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/src/plugin/api/events");
        add(folder.as_ref(), &mut count);
        assert_eq!(super::names::PLUGIN_EVENTS.len(), count);
        let name = BlockBreakEvent::mod_name().unwrap();
        assert!(super::names::PLUGIN_EVENTS.contains(&name));
    }
}
