//! Loads the mods and connects them to the game.
use crate::mod_content::publish;
use pumpkin_config::ModsConfig;
use pumpkin_core::mods::{Answer, ModPack, Mods, events};
use pumpkin_mod_loader::host::{self, ModHost};
use pumpkin_mod_loader::runtime::{HostOperations, RunError};
use pumpkin_mod_loader::server_plan::HostProfile;
use pumpkin_mod_loader::startup::{LoadedFolder, load_folder};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tracing::{error, info, warn};

/// The version of the interface between this server and mods.
const INTERFACE: semver::Version = semver::Version::new(0, 2, 0);

struct LoadedMods {
    host: ModHost,
    data: Vec<(String, PathBuf)>,
    operations: Arc<dyn HostOperations>,
}

/// The mods in the `mods` folder, or nothing if there are none. Call it before `world` is opened.
pub fn load(
    directory: &Path,
    world: &Path,
    config: &ModsConfig,
) -> Result<Option<Arc<dyn Mods>>, String> {
    let loaded = start(directory, config)?;
    let content = loaded.as_ref().map_or(&[][..], |mods| mods.host.content());
    publish(content, world).map_err(|error| format!("The mods could not be loaded: {error}"))?;
    let Some(LoadedFolder { host, data }) = loaded else {
        return Ok(None);
    };
    let ids: Vec<_> = host.ids().collect();
    info!("Loaded {} mod(s): {}", ids.len(), ids.join(", "));
    Ok(Some(Arc::new(LoadedMods {
        host,
        data,
        operations: Arc::new(()),
    })))
}

fn start(directory: &Path, config: &ModsConfig) -> Result<Option<LoadedFolder>, String> {
    if !config.enabled {
        return Ok(None);
    }
    let keys = config.trusted_keys.iter().map(|key| {
        read_key(key).ok_or_else(|| format!("{key:?} in trusted_keys is not 64 hexadecimal digits"))
    });
    let grants = config
        .permissions
        .iter()
        .map(|(id, permissions)| (id.clone(), permissions.iter().cloned().collect()));
    let profile = HostProfile {
        abi_versions: BTreeSet::from([INTERFACE]),
        grants: grants.collect(),
        trusted_keys: keys.collect::<Result<_, _>>()?,
        require_signatures: config.require_signatures,
        ..HostProfile::default()
    };
    let loaded = load_folder(&directory.join("mods"), &profile, &events(), |problem| {
        warn!("{problem}");
    })
    .map_err(|error| format!("The mods could not be loaded: {error}"))?;
    let any = loaded.host.ids().next().is_some();
    Ok(any.then_some(loaded))
}

fn read_key(digits: &str) -> Option<[u8; 32]> {
    if digits.len() != 64 || !digits.bytes().all(|digit| digit.is_ascii_hexdigit()) {
        return None;
    }
    let mut key = [0; 32];
    for (index, byte) in key.iter_mut().enumerate() {
        *byte = u8::from_str_radix(digits.get(index * 2..index * 2 + 2)?, 16).ok()?;
    }
    Some(key)
}

fn report(failed: &[RunError]) {
    for error in failed {
        error!("{error}. It does not run until the server starts again.");
    }
}

impl Mods for LoadedMods {
    fn data_packs(&self) -> Vec<ModPack> {
        let pack = |(id, root): &(String, PathBuf)| ModPack {
            id: id.clone(),
            root: root.clone(),
        };
        self.data.iter().map(pack).collect()
    }

    fn listens(&self, event: &str) -> bool {
        self.host.listens(event)
    }

    fn notify(&self, event: &str, data: &[u8]) {
        report(&self.host.notify(event, data, &self.operations));
    }

    fn ask(&self, event: &str, data: Vec<u8>, valid: &dyn Fn(&[u8]) -> bool) -> (Answer, Vec<u8>) {
        let asked = self.host.ask(event, data, valid, &self.operations);
        report(&asked.failed);
        let answer = match asked.answer {
            host::Answer::Usual => Answer::Usual,
            host::Answer::Yes => Answer::Yes,
            host::Answer::No => Answer::No,
        };
        (answer, asked.data)
    }
}

#[cfg(test)]
mod tests {
    use super::read_key;
    use pumpkin_config::ModsConfig;

    #[test]
    fn keys_are_hexadecimal() {
        assert_eq!(read_key(&"0a".repeat(32)), Some([10; 32]));
        assert_eq!(read_key(&"0a".repeat(31)), None);
        assert_eq!(read_key(&"+a".repeat(32)), None);
    }

    #[test]
    fn a_server_without_mods_has_none() {
        let directory = tempfile::tempdir().unwrap();
        assert!(matches!(
            super::start(directory.path(), &ModsConfig::default()),
            Ok(None)
        ));
    }
}
