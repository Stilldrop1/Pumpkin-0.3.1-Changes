//! How the game talks to mods. The code that runs them is in `pumpkin-mod-loader`.
use std::path::PathBuf;

/// Told once, when the worlds are ready and before players can join.
pub const SERVER_STARTED: &str = "pumpkin:server_started";
/// Told once, after the last player left and before the worlds are saved.
pub const SERVER_STOPPING: &str = "pumpkin:server_stopping";
/// Everything that mods can listen to.
pub const EVENTS: &[&str] = &[SERVER_STARTED, SERVER_STOPPING];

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

    /// Whether a mod listens to `event`. Ask this before collecting the data of an event.
    fn listens(&self, event: &str) -> bool;

    fn notify(&self, event: &str, data: &[u8]);

    /// Returns the answer of the mods, and the data with their changes. `valid` checks these.
    fn ask(&self, event: &str, data: Vec<u8>, valid: &dyn Fn(&[u8]) -> bool) -> (Answer, Vec<u8>);
}
