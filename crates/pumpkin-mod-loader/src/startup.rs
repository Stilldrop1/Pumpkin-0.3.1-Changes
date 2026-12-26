//! Loads the mods of a server from a folder.
use crate::declarations::{DeclareError, declare_all};
use crate::host::{ListenError, ModHost};
use crate::package::{PackageError, verify_zip};
use crate::runtime::{RunError, RunLimits, Runtime};
use crate::server_plan::{HostProfile, PackageInput, PlanError, plan_server};
use crate::settings::Settings;
use std::fs::{self, File};
use std::io::{self, BufReader};
use std::path::{Path, PathBuf};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum LoadError {
    #[error("could not read {0}: {1}")]
    Io(PathBuf, io::Error),
    #[error("{0} is not a good mod package: {1}")]
    Package(PathBuf, Box<PackageError>),
    #[error("{0} is not a signature of 64 bytes")]
    Signature(PathBuf),
    #[error(transparent)]
    Plan(Box<PlanError>),
    #[error(transparent)]
    Run(#[from] RunError),
    #[error(transparent)]
    Declare(Box<DeclareError>),
    #[error(transparent)]
    Listen(#[from] ListenError),
}

/// Starts the mods in `folder`, which are the files that end with `.zip`.
///
/// The signature of `lamps.zip` is in `lamps.zip.sig`. If one mod can not be loaded, none are,
/// because a world that is opened without one of its mods can lose what belongs to it.
/// The settings are in the folder `settings` next to the mods. What is wrong in those files is
/// given to `warn`.
pub fn load_folder(
    folder: &Path,
    profile: &HostProfile,
    events: &[&str],
    warn: impl FnMut(String),
) -> Result<ModHost, LoadError> {
    let mut paths = Vec::new();
    match fs::read_dir(folder) {
        Ok(entries) => {
            for entry in entries {
                let path = entry
                    .map_err(|error| LoadError::Io(folder.to_owned(), error))?
                    .path();
                if path.extension().is_some_and(|end| end == "zip") {
                    paths.push(path);
                }
            }
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(LoadError::Io(folder.to_owned(), error)),
    }
    paths.sort();
    let packages = paths
        .into_iter()
        .map(|path| {
            let file = File::open(&path).map_err(|error| LoadError::Io(path.clone(), error))?;
            let signature = signature(&path)?;
            let package = verify_zip(BufReader::new(file))
                .map_err(|error| LoadError::Package(path, Box::new(error)))?;
            Ok(PackageInput { package, signature })
        })
        .collect::<Result<_, LoadError>>()?;
    let plan = plan_server(packages, profile).map_err(|error| LoadError::Plan(Box::new(error)))?;
    let runtime = Runtime::new(RunLimits::default())?;
    let declared =
        declare_all(&runtime, &plan).map_err(|error| LoadError::Declare(Box::new(error)))?;
    let all: Vec<_> = declared
        .iter()
        .flat_map(|declared| declared.declarations.iter().cloned())
        .collect();
    let (settings, problems) = Settings::read(&folder.join("settings"), &all)
        .map_err(|(path, error)| LoadError::Io(path, error))?;
    problems.into_iter().for_each(warn);
    Ok(ModHost::new(declared, events, settings)?)
}

fn signature(package: &Path) -> Result<Option<[u8; 64]>, LoadError> {
    let path = package.with_extension("zip.sig");
    match fs::read(&path) {
        Ok(bytes) => {
            let signature = bytes.try_into().map_err(|_| LoadError::Signature(path))?;
            Ok(Some(signature))
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(LoadError::Io(path, error)),
    }
}

#[cfg(test)]
mod tests {
    use super::load_folder;
    use crate::declarations::LISTENER;
    use crate::package::tests::{manifest_of, package};
    use crate::server_plan::HostProfile;
    use crate::test_guest::{guest, text};
    use semver::Version;
    use std::collections::BTreeSet;
    use std::fs;

    #[test]
    fn mods_are_loaded_from_a_folder() {
        let folder = tempfile::tempdir().unwrap();
        let profile = HostProfile {
            abi_versions: BTreeSet::from([Version::new(1, 0, 0)]),
            ..HostProfile::default()
        };
        let load = || load_folder(folder.path(), &profile, &["pumpkin:start"], |_| {});
        assert_eq!(load().unwrap().ids().count(), 0);

        let listener = [text("lamps:start"), text("pumpkin:start"), vec![0; 13]].concat();
        let code = guest(&[(LISTENER, listener)], "");
        let files = [
            ("server.wasm", code.as_slice()),
            ("data/a.json", &b"{}"[..]),
        ];
        let zip = package(&manifest_of("lamps", "", &files), &files).into_inner();
        fs::write(folder.path().join("lamps.zip"), zip).unwrap();
        fs::write(folder.path().join("notes.txt"), "not a mod").unwrap();
        let host = load().unwrap();
        assert_eq!(host.ids().collect::<Vec<_>>(), ["lamps"]);
        assert!(host.listens("pumpkin:start"));

        fs::write(folder.path().join("broken.zip"), "not a package").unwrap();
        let error = load().err().unwrap().to_string();
        assert!(error.contains("broken.zip is not a good mod package"));
    }
}
