//! A way back to an older build: worlds say which build they need at least, and get a copy before
//! a newer one opens them for the first time.
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::{MAXIMUM_SUPPORTED_WORLD_DATA_VERSION, WorldInfoError};

/// Has to grow with every change after which older builds can't read a world any more.
pub const SAVE_VERSION: u32 = 1;

const FILE: &str = "data/pumpkin/save_version.json";

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
struct Saved {
    /// The oldest [`SAVE_VERSION`] that can read the world.
    needs: u32,
    /// The data version of the Minecraft version it was last opened with.
    data_version: i32,
}

const CURRENT: Saved = Saved {
    needs: SAVE_VERSION,
    data_version: MAXIMUM_SUPPORTED_WORLD_DATA_VERSION,
};

/// Refuses a world that only a newer build can read.
pub fn check(world: &Path) -> Result<(), WorldInfoError> {
    match read(world)? {
        Some(saved) if saved.needs > SAVE_VERSION => {
            Err(WorldInfoError::NeedsNewerBuild(saved.needs))
        }
        _ => Ok(()),
    }
}

/// Writes into the world which build it needs.
pub(super) fn write(world: &Path) -> Result<(), WorldInfoError> {
    if read(world)? == Some(CURRENT) {
        return Ok(());
    }
    let file = world.join(FILE);
    if let Some(folder) = file.parent() {
        fs::create_dir_all(folder)?;
    }
    let text = serde_json::to_string(&CURRENT)
        .map_err(|error| WorldInfoError::SerializationError(error.to_string()))?;
    fs::write(file, text)?;
    Ok(())
}

/// Has to run before anything in the world changes. Copies the world when an older build or
/// Minecraft itself saved it, and says where the copy is.
pub fn copy_before_first_open(world: &Path) -> Result<Option<PathBuf>, WorldInfoError> {
    check(world)?;
    let older = read(world)?.is_none_or(|saved| {
        saved.needs < CURRENT.needs || saved.data_version < CURRENT.data_version
    });
    if !older || !world.join("level.dat").exists() {
        return Ok(None);
    }
    let name = world.file_name().unwrap_or_default().to_string_lossy();
    let copies = (1..).map(|number| world.with_file_name(format!("{name}-copy-{number}")));
    let Some(target) = copies.into_iter().find(|copy| !copy.exists()) else {
        return Ok(None);
    };
    // A copy that stopped halfway never has the name of a finished one.
    let unfinished = world.with_file_name(format!("{name}-copy-unfinished"));
    if unfinished.exists() {
        fs::remove_dir_all(&unfinished)?;
    }
    copy_folder(world, &unfinished)?;
    fs::rename(&unfinished, &target)?;
    write(world)?;
    Ok(Some(target))
}

fn read(world: &Path) -> Result<Option<Saved>, WorldInfoError> {
    match fs::read_to_string(world.join(FILE)) {
        Ok(text) => serde_json::from_str(&text)
            .map(Some)
            .map_err(|error| WorldInfoError::DeserializationError(format!("{FILE}: {error}"))),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error.into()),
    }
}

fn copy_folder(from: &Path, to: &Path) -> io::Result<()> {
    fs::create_dir_all(to)?;
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        let (path, target) = (entry.path(), to.join(entry.file_name()));
        if path.is_dir() {
            copy_folder(&path, &target)?;
        } else if entry.file_name() != "session.lock" {
            fs::copy(&path, &target)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::super::{LevelData, WorldInfoReader, WorldInfoWriter, anvil::AnvilLevelInfo};
    use super::*;
    use pumpkin_util::world_seed::Seed;

    #[test]
    fn an_older_world_is_copied_once_and_a_newer_one_refused()
    -> Result<(), Box<dyn std::error::Error>> {
        let folder = tempfile::tempdir()?;
        let world = folder.path().join("world");
        assert_eq!(copy_before_first_open(&world)?, None);

        AnvilLevelInfo.write_world_info(&LevelData::default(Seed(1)), &world)?;
        assert_eq!(copy_before_first_open(&world)?, None);

        fs::remove_file(world.join(FILE))?;
        fs::create_dir_all(world.join("region"))?;
        fs::write(world.join("region/r.0.0.mca"), "land")?;
        let copy = folder.path().join("world-copy-1");
        assert_eq!(copy_before_first_open(&world)?, Some(copy.clone()));
        assert_eq!(fs::read_to_string(copy.join("region/r.0.0.mca"))?, "land");
        assert!(!copy.join(FILE).exists());
        assert_eq!(copy_before_first_open(&world)?, None);
        AnvilLevelInfo.read_world_info(&copy)?;

        fs::write(world.join(FILE), r#"{"needs":999,"data_version":1}"#)?;
        let refused = AnvilLevelInfo.read_world_info(&world);
        assert!(matches!(refused, Err(WorldInfoError::NeedsNewerBuild(999))));
        assert!(copy_before_first_open(&world).is_err());
        Ok(())
    }
}
