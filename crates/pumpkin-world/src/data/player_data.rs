use pumpkin_nbt::{compound::NbtCompound, nbt_compress::write_gzip_compound_tag_to_bytes};
use std::fs::{self, File, create_dir_all};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};
use std::time::{SystemTime, UNIX_EPOCH};
use tracing::{debug, error, warn};
use uuid::Uuid;

/// Manages the storage and retrieval of player data from disk and memory cache.
///
/// This struct provides functions to load and save player data to/from NBT files,
/// with a memory cache to handle player disconnections temporarily.
pub struct PlayerDataStorage {
    /// Path to the directory where player data is stored
    data_path: PathBuf,
    /// Whether player data saving is enabled
    save_enabled: bool,
    /// Held while the files of a player are read or replaced.
    file_lock: Mutex<()>,
}

#[derive(Debug, thiserror::Error)]
pub enum PlayerDataError {
    #[error("IO error: {0}")]
    Io(#[from] io::Error),
    #[error("NBT error: {0}")]
    Nbt(String),
}

impl PlayerDataStorage {
    /// Creates a new `PlayerDataStorage` with the specified data path and cache expiration time.
    pub fn new(data_path: impl Into<PathBuf>, enabled: bool) -> Self {
        let path = data_path.into();
        if !path.exists()
            && let Err(e) = create_dir_all(&path)
        {
            error!(
                "Failed to create player data directory at {}: {e}",
                path.display()
            );
        }

        Self {
            data_path: path,
            save_enabled: enabled,
            file_lock: Mutex::new(()),
        }
    }

    #[must_use]
    pub const fn get_data_path(&self) -> &PathBuf {
        &self.data_path
    }

    #[must_use]
    pub const fn is_save_enabled(&self) -> bool {
        self.save_enabled
    }

    pub const fn set_save_enabled(&mut self, enabled: bool) {
        self.save_enabled = enabled;
    }

    /// Returns the path for a player's data file based on their UUID.
    #[must_use]
    pub fn get_player_data_path(&self, uuid: &Uuid) -> PathBuf {
        self.get_data_path().join(format!("{uuid}.dat"))
    }

    /// The save before the current one, as in vanilla.
    fn previous_data_path(&self, uuid: &Uuid) -> PathBuf {
        self.get_data_path().join(format!("{uuid}.dat_old"))
    }

    fn read_file(path: &Path) -> Result<NbtCompound, PlayerDataError> {
        pumpkin_nbt::nbt_compress::read_gzip_compound_tag(File::open(path)?)
            .map_err(|e| PlayerDataError::Nbt(e.to_string()))
    }

    /// Keeps a copy of an unreadable player file, because the next save replaces it.
    fn keep_corrupted(&self, uuid: &Uuid, path: &Path) {
        let time = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |time| time.as_secs());
        let copy = self
            .get_data_path()
            .join(format!("{uuid}_corrupted_{time}.dat"));
        if let Err(e) = fs::copy(path, copy) {
            warn!("Failed to copy the unreadable player data file for {uuid}: {e}");
        }
    }

    /// Loads player data from NBT file or cache.
    ///
    /// This function first checks if player data exists in the cache.
    /// If not, it attempts to load the data from a .dat file on disk, and from the save
    /// before it when that file is missing or unreadable.
    ///
    /// # Arguments
    ///
    /// * `uuid` - The UUID of the player to load data for.
    ///
    /// # Returns
    ///
    /// A Result containing either the player's NBT data or an error.
    pub fn load_player_data(&self, uuid: &Uuid) -> Result<(bool, NbtCompound), PlayerDataError> {
        // If player data saving is disabled, return empty data
        if !self.is_save_enabled() {
            return Ok((false, NbtCompound::new()));
        }

        let _files = self
            .file_lock
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        // If not in cache, load from disk
        let path = self.get_player_data_path(uuid);
        let current = path.exists().then(|| Self::read_file(&path));
        let problem = match current {
            Some(Ok(nbt)) => {
                debug!("Loaded player data for {uuid} from disk");
                return Ok((true, nbt));
            }
            Some(Err(e)) => {
                error!("Failed to read player data for {uuid}: {e}");
                self.keep_corrupted(uuid, &path);
                Some(e)
            }
            None => None,
        };

        let previous = self.previous_data_path(uuid);
        if previous.exists() {
            match Self::read_file(&previous) {
                Ok(nbt) => {
                    warn!("Loaded the previous save of player {uuid}");
                    return Ok((true, nbt));
                }
                Err(e) => error!("Failed to read the previous save of player {uuid}: {e}"),
            }
        }
        problem.map_or_else(
            || {
                debug!("No player data file found for {uuid}");
                Ok((false, NbtCompound::new()))
            },
            Err,
        )
    }

    /// Saves player data to NBT file and updates cache.
    ///
    /// This function saves the player's data to a .dat file on disk and also
    /// updates the in-memory cache with the latest data. A crash at any moment leaves
    /// a complete save on disk.
    ///
    /// # Arguments
    ///
    /// * `uuid` - The UUID of the player to save data for.
    /// * `data` - The NBT compound data to save.
    ///
    /// # Returns
    ///
    /// A Result indicating success or the error that occurred.
    pub fn save_player_data(&self, uuid: &Uuid, data: NbtCompound) -> Result<(), PlayerDataError> {
        // Skip saving if disabled in config
        if !self.is_save_enabled() {
            return Ok(());
        }

        let path = self.get_player_data_path(uuid);

        // Ensure parent directory exists
        if let Some(parent) = path.parent()
            && let Err(e) = create_dir_all(parent)
        {
            error!("Failed to create player data directory for {uuid}: {e}");
            return Err(PlayerDataError::Io(e));
        }

        let bytes = write_gzip_compound_tag_to_bytes(data).map_err(|e| {
            error!("Failed to serialize player data for {uuid}: {e}");
            PlayerDataError::Nbt(e.to_string())
        })?;
        let _files = self
            .file_lock
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        self.replace_file(uuid, &path, &bytes).inspect_err(|e| {
            error!("Failed to write player data for {uuid}: {e}");
        })?;
        debug!("Saved player data for {uuid} to disk");
        Ok(())
    }

    /// Vanilla `Util.safeReplaceFile`: writes beside the current file, keeps that one as the
    /// previous save, then swaps the new one in.
    fn replace_file(&self, uuid: &Uuid, path: &Path, bytes: &[u8]) -> io::Result<()> {
        let temporary = self.get_data_path().join(format!("{uuid}.dat_tmp"));
        let mut file = File::create(&temporary)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        drop(file);
        // An unreadable file must not replace the last good save.
        if path.exists() && Self::read_file(path).is_ok() {
            fs::rename(path, self.previous_data_path(uuid))?;
        }
        fs::rename(temporary, path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn data(value: i32) -> NbtCompound {
        let mut nbt = NbtCompound::new();
        nbt.put_int("value", value);
        nbt
    }

    fn loaded(storage: &PlayerDataStorage, uuid: &Uuid) -> Option<i32> {
        storage.load_player_data(uuid).unwrap().1.get_int("value")
    }

    #[test]
    fn a_damaged_file_falls_back_to_the_previous_save() {
        let dir = tempfile::tempdir().unwrap();
        let storage = PlayerDataStorage::new(dir.path(), true);
        let uuid = Uuid::from_u128(1);
        storage.save_player_data(&uuid, data(1)).unwrap();
        storage.save_player_data(&uuid, data(2)).unwrap();
        assert_eq!(loaded(&storage, &uuid), Some(2));

        let path = storage.get_player_data_path(&uuid);
        fs::write(&path, b"cut off").unwrap();
        assert_eq!(loaded(&storage, &uuid), Some(1));
        let corrupted = fs::read_dir(dir.path()).unwrap().any(|entry| {
            let name = entry.unwrap().file_name();
            name.to_string_lossy().contains("_corrupted_")
        });
        assert!(corrupted);

        // The damaged file does not replace the good previous save.
        storage.save_player_data(&uuid, data(3)).unwrap();
        fs::write(&path, b"cut off").unwrap();
        assert_eq!(loaded(&storage, &uuid), Some(1));
    }

    #[test]
    fn a_crash_between_the_two_renames_keeps_the_previous_save() {
        let dir = tempfile::tempdir().unwrap();
        let storage = PlayerDataStorage::new(dir.path(), true);
        let uuid = Uuid::from_u128(2);
        storage.save_player_data(&uuid, data(7)).unwrap();
        fs::rename(
            storage.get_player_data_path(&uuid),
            dir.path().join(format!("{uuid}.dat_old")),
        )
        .unwrap();
        assert_eq!(loaded(&storage, &uuid), Some(7));
    }
}

#[cfg(test)]
mod joined_tests1 {
    use super::*;

    #[test]
    fn a_half_written_file_does_not_replace_the_old_one() {
        let folder = tempfile::tempdir().unwrap();
        let storage = PlayerDataStorage::new(folder.path(), true);
        let id = Uuid::new_v4();
        let mut data = NbtCompound::new();
        data.put_int("XpLevel", 7);
        storage.save_player_data(&id, data).unwrap();
        // The new file can not be made while there is a folder with its name.
        let new = storage.get_player_data_path(&id).with_extension("dat_new");
        std::fs::create_dir(&new).unwrap();
        assert!(storage.save_player_data(&id, NbtCompound::new()).is_err());
        let (_, data) = storage.load_player_data(&id).unwrap();
        assert_eq!(data.get_int("XpLevel"), Some(7));
    }
}
