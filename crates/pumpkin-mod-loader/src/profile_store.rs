//! The files of a server's mods, kept as numbered sets that can be switched back and forth.
//!
//! ```text
//! generations/<n>/files/<path>  the files of set n
//! generations/<n>/MANIFEST      their checksums, and what world they belong to
//! current                       the number of the set in use
//! staging/                      a set that is not finished
//! ```
//!
//! A new set is written and checked in `staging` first, so an update that is cancelled or
//! interrupted never changes what runs. A set that would change saved worlds needs an upgrade
//! check before it can be used.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::fs;
use std::io;
use std::path::{Component, Path, PathBuf};

use sha2::{Digest, Sha256};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum StoreError {
    #[error("profile I/O failed at {0}: {1}")]
    Io(PathBuf, io::Error),
    #[error("unsafe profile path {0:?}; use a relative path without `..`")]
    Path(String),
    #[error("{0} does not match its pinned digest; the replacement was not installed")]
    Digest(String),
    #[error("replacement differs from its pinned file list: {0}")]
    Inventory(String),
    #[error("world identity changes from {from} to {to}; run the world upgrade check first")]
    UpgradeCheckRequired { from: String, to: String },
    #[error("generation {0} is damaged: {1:?}; repair or roll back")]
    Damaged(u64, Vec<String>),
    #[error("no earlier verified generation to roll back to")]
    NoRollback,
    #[error("generation {0} is current and cannot be removed")]
    RemoveCurrent(u64),
    #[error("profile metadata is malformed: {0}")]
    Malformed(String),
}

fn io_at(path: &Path) -> impl FnOnce(io::Error) -> StoreError + '_ {
    move |error| StoreError::Io(path.to_path_buf(), error)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UpgradeCheck {
    NotRun,
    /// The operator ran the world upgrade check for this exact change.
    Passed,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Generation {
    pub number: u64,
    pub world: String,
    pub files: BTreeMap<String, String>,
}

pub struct Staged {
    world: String,
    files: BTreeMap<String, String>,
}

pub struct ProfileStore {
    root: PathBuf,
}

/// The SHA-256 of `bytes`, in lowercase digits.
#[must_use]
pub fn digest(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .fold(String::new(), |mut out, byte| {
            let _ = write!(out, "{byte:02x}");
            out
        })
}

fn safe(path: &str) -> Result<&Path, StoreError> {
    let candidate = Path::new(path);
    if path.is_empty()
        || path.contains('\\')
        || !candidate
            .components()
            .all(|c| matches!(c, Component::Normal(_)))
    {
        return Err(StoreError::Path(path.to_owned()));
    }
    Ok(candidate)
}

fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), StoreError> {
    let temp = path.with_extension("tmp");
    fs::write(&temp, bytes).map_err(io_at(&temp))?;
    fs::rename(&temp, path).map_err(io_at(path))
}

impl ProfileStore {
    /// Opens or creates a profile. An interrupted replacement left in
    /// `staging` is discarded; `current` is never touched here.
    pub fn open(root: &Path) -> Result<Self, StoreError> {
        fs::create_dir_all(root.join("generations")).map_err(io_at(root))?;
        let staging = root.join("staging");
        if staging.exists() {
            fs::remove_dir_all(&staging).map_err(io_at(&staging))?;
        }
        Ok(Self {
            root: root.to_path_buf(),
        })
    }

    fn generation_dir(&self, number: u64) -> PathBuf {
        self.root.join("generations").join(number.to_string())
    }

    pub fn current(&self) -> Result<Option<u64>, StoreError> {
        let path = self.root.join("current");
        match fs::read_to_string(&path) {
            Ok(text) => text
                .trim()
                .parse()
                .map(Some)
                .map_err(|_| StoreError::Malformed(text)),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(StoreError::Io(path, error)),
        }
    }

    pub fn generations(&self) -> Result<Vec<u64>, StoreError> {
        let dir = self.root.join("generations");
        let mut out = Vec::new();
        for entry in fs::read_dir(&dir).map_err(io_at(&dir))? {
            let entry = entry.map_err(io_at(&dir))?;
            if let Some(number) = entry.file_name().to_str().and_then(|n| n.parse().ok()) {
                out.push(number);
            }
        }
        out.sort_unstable();
        Ok(out)
    }

    pub fn inspect(&self, number: u64) -> Result<Generation, StoreError> {
        let path = self.generation_dir(number).join("MANIFEST");
        let text = fs::read_to_string(&path).map_err(io_at(&path))?;
        let mut world = None;
        let mut files = BTreeMap::new();
        for line in text.lines() {
            match line.split_once(' ') {
                Some(("world", identity)) => world = Some(identity.to_owned()),
                Some((sum, file)) if sum.len() == 64 => {
                    safe(file)?;
                    files.insert(file.to_owned(), sum.to_owned());
                }
                _ => return Err(StoreError::Malformed(line.to_owned())),
            }
        }
        let world = world.ok_or_else(|| StoreError::Malformed("missing world identity".into()))?;
        Ok(Generation {
            number,
            world,
            files,
        })
    }

    /// Writes a replacement into `staging` and verifies every byte against
    /// the pinned digests. Nothing becomes current here.
    pub fn stage(
        &self,
        world: &str,
        pinned: &BTreeMap<String, String>,
        files: &BTreeMap<String, Vec<u8>>,
    ) -> Result<Staged, StoreError> {
        if pinned.keys().ne(files.keys()) {
            let extra: Vec<&String> = files.keys().filter(|k| !pinned.contains_key(*k)).collect();
            let missing: Vec<&String> = pinned.keys().filter(|k| !files.contains_key(*k)).collect();
            return Err(StoreError::Inventory(format!(
                "extra {extra:?}, missing {missing:?}"
            )));
        }
        let staging = self.root.join("staging");
        if staging.exists() {
            fs::remove_dir_all(&staging).map_err(io_at(&staging))?;
        }
        for (name, bytes) in files {
            let target = staging.join("files").join(safe(name)?);
            if let Some(parent) = target.parent() {
                fs::create_dir_all(parent).map_err(io_at(parent))?;
            }
            fs::write(&target, bytes).map_err(io_at(&target))?;
            let written = fs::read(&target).map_err(io_at(&target))?;
            if pinned.get(name) != Some(&digest(&written)) {
                fs::remove_dir_all(&staging).map_err(io_at(&staging))?;
                return Err(StoreError::Digest(name.clone()));
            }
        }
        fs::create_dir_all(&staging).map_err(io_at(&staging))?;
        Ok(Staged {
            world: world.to_owned(),
            files: pinned.clone(),
        })
    }

    /// Switches to the staged replacement. A world identity change requires
    /// a passed upgrade check; otherwise the staged files are discarded.
    pub fn commit(&self, staged: Staged, check: UpgradeCheck) -> Result<u64, StoreError> {
        let staging = self.root.join("staging");
        if let Some(current) = self.current()? {
            let from = self.inspect(current)?.world;
            if from != staged.world && check != UpgradeCheck::Passed {
                fs::remove_dir_all(&staging).map_err(io_at(&staging))?;
                return Err(StoreError::UpgradeCheckRequired {
                    from,
                    to: staged.world,
                });
            }
        }
        let mut manifest = format!("world {}\n", staged.world);
        for (file, sum) in &staged.files {
            let _ = writeln!(manifest, "{sum} {file}");
        }
        fs::write(staging.join("MANIFEST"), manifest).map_err(io_at(&staging))?;
        let number = self.generations()?.last().map_or(1, |n| n + 1);
        let target = self.generation_dir(number);
        fs::rename(&staging, &target).map_err(io_at(&target))?;
        self.verify(number)?;
        write_atomic(&self.root.join("current"), number.to_string().as_bytes())?;
        Ok(number)
    }

    /// Re-hashes a generation against its manifest.
    pub fn verify(&self, number: u64) -> Result<(), StoreError> {
        let generation = self.inspect(number)?;
        let base = self.generation_dir(number).join("files");
        let damaged: Vec<String> = generation
            .files
            .iter()
            .filter(|(file, sum)| {
                fs::read(base.join(file)).map_or(true, |bytes| digest(&bytes) != **sum)
            })
            .map(|(file, _)| file.clone())
            .collect();
        if damaged.is_empty() {
            Ok(())
        } else {
            Err(StoreError::Damaged(number, damaged))
        }
    }

    /// Reads a file of the current generation after verifying it.
    pub fn read_current(&self, file: &str) -> Result<Vec<u8>, StoreError> {
        let number = self.current()?.ok_or(StoreError::NoRollback)?;
        let sum = self
            .inspect(number)?
            .files
            .get(file)
            .cloned()
            .ok_or_else(|| StoreError::Path(file.to_owned()))?;
        let path = self.generation_dir(number).join("files").join(safe(file)?);
        let bytes = fs::read(&path).map_err(io_at(&path))?;
        if digest(&bytes) == sum {
            Ok(bytes)
        } else {
            Err(StoreError::Damaged(number, vec![file.to_owned()]))
        }
    }

    /// Switches back to the newest earlier generation that still verifies
    /// and whose world identity equals the current one, unless an upgrade
    /// check for the reverse change passed.
    pub fn rollback(&self, check: UpgradeCheck) -> Result<u64, StoreError> {
        let current = self.current()?.ok_or(StoreError::NoRollback)?;
        let world = self.inspect(current)?.world;
        for number in self
            .generations()?
            .into_iter()
            .rev()
            .filter(|n| *n < current)
        {
            if self.verify(number).is_err() {
                continue;
            }
            let earlier = self.inspect(number)?.world;
            if earlier != world && check != UpgradeCheck::Passed {
                return Err(StoreError::UpgradeCheckRequired {
                    from: world,
                    to: earlier,
                });
            }
            write_atomic(&self.root.join("current"), number.to_string().as_bytes())?;
            return Ok(number);
        }
        Err(StoreError::NoRollback)
    }

    /// Makes an existing generation current after re-verifying it. A world
    /// identity change in either direction needs a passed upgrade check.
    pub fn enable(&self, number: u64, check: UpgradeCheck) -> Result<u64, StoreError> {
        self.verify(number)?;
        let target = self.inspect(number)?.world;
        if let Some(current) = self.current()? {
            let from = self.inspect(current)?.world;
            if from != target && check != UpgradeCheck::Passed {
                return Err(StoreError::UpgradeCheckRequired { from, to: target });
            }
        }
        write_atomic(&self.root.join("current"), number.to_string().as_bytes())?;
        Ok(number)
    }

    pub fn remove(&self, number: u64) -> Result<(), StoreError> {
        if self.current()? == Some(number) {
            return Err(StoreError::RemoveCurrent(number));
        }
        let dir = self.generation_dir(number);
        fs::remove_dir_all(&dir).map_err(io_at(&dir))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pin(files: &BTreeMap<String, Vec<u8>>) -> BTreeMap<String, String> {
        files.iter().map(|(k, v)| (k.clone(), digest(v))).collect()
    }

    fn files(code: &[u8]) -> BTreeMap<String, Vec<u8>> {
        BTreeMap::from([
            ("mods/a.pmod".to_owned(), code.to_vec()),
            ("config/a.toml".to_owned(), b"x=1".to_vec()),
        ])
    }

    #[test]
    fn staged_replacement_switches_only_after_verification() {
        let dir = tempfile::tempdir().unwrap();
        let store = ProfileStore::open(dir.path()).unwrap();
        let first = files(b"v1");
        let one = store
            .commit(
                store.stage("w1", &pin(&first), &first).unwrap(),
                UpgradeCheck::NotRun,
            )
            .unwrap();
        let second = files(b"v2");
        let mut bad = pin(&second);
        bad.insert("mods/a.pmod".into(), digest(b"other"));
        assert!(matches!(
            store.stage("w1", &bad, &second),
            Err(StoreError::Digest(_))
        ));
        assert_eq!(store.current().unwrap(), Some(one));
        assert_eq!(store.read_current("mods/a.pmod").unwrap(), b"v1");
        let mut extra = second.clone();
        extra.insert("mods/b.pmod".into(), b"b".to_vec());
        assert!(matches!(
            store.stage("w1", &pin(&second), &extra),
            Err(StoreError::Inventory(_))
        ));
        assert!(matches!(
            store.stage(
                "w1",
                &pin(&first),
                &BTreeMap::from([("../x".to_owned(), vec![])])
            ),
            Err(StoreError::Inventory(_))
        ));
        let traversal = BTreeMap::from([("../x".to_owned(), vec![])]);
        assert!(matches!(
            store.stage("w1", &pin(&traversal), &traversal),
            Err(StoreError::Path(_))
        ));
        let two = store
            .commit(
                store.stage("w1", &pin(&second), &second).unwrap(),
                UpgradeCheck::NotRun,
            )
            .unwrap();
        assert_eq!(store.read_current("mods/a.pmod").unwrap(), b"v2");
        assert_eq!(store.rollback(UpgradeCheck::NotRun).unwrap(), one);
        assert_eq!(store.read_current("mods/a.pmod").unwrap(), b"v1");
        assert!(matches!(
            store.remove(one),
            Err(StoreError::RemoveCurrent(_))
        ));
        store.remove(two).unwrap();
    }

    #[test]
    fn world_changes_need_an_upgrade_check_and_cancel_keeps_current() {
        let dir = tempfile::tempdir().unwrap();
        let store = ProfileStore::open(dir.path()).unwrap();
        let first = files(b"v1");
        let one = store
            .commit(
                store.stage("w1", &pin(&first), &first).unwrap(),
                UpgradeCheck::NotRun,
            )
            .unwrap();
        let second = files(b"v2");
        let refused = store.commit(
            store.stage("w2", &pin(&second), &second).unwrap(),
            UpgradeCheck::NotRun,
        );
        assert!(matches!(
            refused,
            Err(StoreError::UpgradeCheckRequired { .. })
        ));
        assert_eq!(store.current().unwrap(), Some(one));
        // Cancelled update: staged, never committed, then the launcher restarts.
        drop(store.stage("w2", &pin(&second), &second).unwrap());
        let store = ProfileStore::open(dir.path()).unwrap();
        assert!(!dir.path().join("staging").exists());
        assert_eq!(
            store
                .inspect(store.current().unwrap().unwrap())
                .unwrap()
                .world,
            "w1"
        );
        let two = store
            .commit(
                store.stage("w2", &pin(&second), &second).unwrap(),
                UpgradeCheck::Passed,
            )
            .unwrap();
        assert!(matches!(
            store.rollback(UpgradeCheck::NotRun),
            Err(StoreError::UpgradeCheckRequired { .. })
        ));
        assert_eq!(store.current().unwrap(), Some(two));
    }

    #[test]
    fn damaged_generations_are_detected_and_skipped_by_rollback() {
        let dir = tempfile::tempdir().unwrap();
        let store = ProfileStore::open(dir.path()).unwrap();
        let first = files(b"v1");
        let one = store
            .commit(
                store.stage("w", &pin(&first), &first).unwrap(),
                UpgradeCheck::NotRun,
            )
            .unwrap();
        let second = files(b"v2");
        store
            .commit(
                store.stage("w", &pin(&second), &second).unwrap(),
                UpgradeCheck::NotRun,
            )
            .unwrap();
        fs::write(
            dir.path()
                .join("generations")
                .join(one.to_string())
                .join("files/mods/a.pmod"),
            b"tampered",
        )
        .unwrap();
        assert!(matches!(store.verify(one), Err(StoreError::Damaged(..))));
        assert!(matches!(
            store.rollback(UpgradeCheck::NotRun),
            Err(StoreError::NoRollback)
        ));
        assert!(matches!(
            store.enable(one, UpgradeCheck::NotRun),
            Err(StoreError::Damaged(..))
        ));
    }

    #[test]
    fn enable_switches_to_a_verified_generation_and_guards_world_changes() {
        let dir = tempfile::tempdir().unwrap();
        let store = ProfileStore::open(dir.path()).unwrap();
        let first = files(b"v1");
        let one = store
            .commit(
                store.stage("w1", &pin(&first), &first).unwrap(),
                UpgradeCheck::NotRun,
            )
            .unwrap();
        let second = files(b"v2");
        let two = store
            .commit(
                store.stage("w1", &pin(&second), &second).unwrap(),
                UpgradeCheck::NotRun,
            )
            .unwrap();
        assert_eq!(store.enable(one, UpgradeCheck::NotRun).unwrap(), one);
        assert_eq!(store.read_current("mods/a.pmod").unwrap(), b"v1");
        assert_eq!(store.enable(two, UpgradeCheck::NotRun).unwrap(), two);
        let third = files(b"v3");
        let three = store
            .commit(
                store.stage("w2", &pin(&third), &third).unwrap(),
                UpgradeCheck::Passed,
            )
            .unwrap();
        assert!(matches!(
            store.enable(one, UpgradeCheck::NotRun),
            Err(StoreError::UpgradeCheckRequired { .. })
        ));
        assert_eq!(store.current().unwrap(), Some(three));
        assert_eq!(store.enable(one, UpgradeCheck::Passed).unwrap(), one);
    }
}
