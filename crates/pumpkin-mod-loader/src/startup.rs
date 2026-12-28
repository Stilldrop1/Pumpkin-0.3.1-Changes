//! Loads the mods of a server from a folder.
use crate::conditions::apply;
use crate::declarations::{DeclareError, declare_all};
use crate::host::{ListenError, ModHost};
use crate::package::{ClientRequirement, PackageError, verify_zip};
use crate::runtime::{RunError, RunLimits, Runtime};
use crate::server_plan::{HostProfile, PackageInput, PlanError, PlannedMod, plan_server};
use crate::settings::Settings;
use semver::Version;
use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};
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
    #[error("the file {file} of {id} can not be read: {error}")]
    Data {
        id: String,
        file: String,
        error: serde_json::Error,
    },
    #[error(transparent)]
    Plan(Box<PlanError>),
    #[error(transparent)]
    Run(#[from] RunError),
    #[error(transparent)]
    Declare(Box<DeclareError>),
    #[error(transparent)]
    Listen(#[from] ListenError),
}

/// The mods of a folder.
pub struct LoadedFolder {
    pub host: ModHost,
    /// In load order.
    pub versions: Vec<(String, Version)>,
    /// The ids of the mods with data, and the folders that their `data` is in, in load order.
    pub data: Vec<(String, PathBuf)>,
    /// The permissions of each mod.
    pub grants: BTreeMap<String, BTreeSet<String>>,
    /// The mods that clients have to know of, in load order.
    pub for_clients: Vec<ClientMod>,
}

/// A mod that a client can not do without.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClientMod {
    pub id: String,
    pub version: Version,
    /// The checksum of the files for clients, if the client needs its half of the mod.
    pub files: Option<[u8; 32]>,
}

fn for_clients(planned: &PlannedMod) -> Option<ClientMod> {
    let manifest = planned.manifest();
    let files = match manifest.client_requirement {
        ClientRequirement::ServerOnly => return None,
        ClientRequirement::DeclarativeContent => None,
        ClientRequirement::RequiredClientModule => planned.package().client_digest(),
    };
    Some(ClientMod {
        id: manifest.id.clone(),
        version: manifest.version.clone(),
        files,
    })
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
) -> Result<LoadedFolder, LoadError> {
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
    let data = unpack(&plan, &settings, &folder.join(".data"))?;
    let host = ModHost::new(declared, events, settings)?;
    let versions = plan.iter().map(|planned| {
        let manifest = planned.manifest();
        (manifest.id.clone(), manifest.version.clone())
    });
    let versions = versions.collect();
    let grants = plan
        .iter()
        .map(|planned| (planned.manifest().id.clone(), planned.grants().clone()));
    let grants = grants.collect();
    Ok(LoadedFolder {
        host,
        versions,
        data,
        grants,
        for_clients: plan.iter().filter_map(for_clients).collect(),
    })
}

/// Replaces `folder` with the data of the mods.
fn unpack(
    plan: &[PlannedMod],
    settings: &Settings,
    folder: &Path,
) -> Result<Vec<(String, PathBuf)>, LoadError> {
    let mods = plan.iter().map(|planned| planned.manifest().id.as_str());
    let mods = mods.collect();
    match fs::remove_dir_all(folder) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => {
            return Err(LoadError::Io(folder.to_owned(), error));
        }
        _ => {}
    }
    let mut found = Vec::new();
    for planned in plan {
        let manifest = planned.manifest();
        let root = folder.join(&manifest.id);
        for data_root in &manifest.content.data_roots {
            for (name, bytes) in planned.package().files() {
                let inside = name.strip_prefix(data_root.as_str());
                let Some(name) = inside.and_then(|name| name.strip_prefix('/')) else {
                    continue;
                };
                let bytes = if Path::new(name).extension().is_some_and(|end| end == "json") {
                    apply(bytes, &mods, settings).map_err(|error| LoadError::Data {
                        id: manifest.id.clone(),
                        file: name.to_owned(),
                        error,
                    })?
                } else {
                    Some(Cow::Borrowed(bytes))
                };
                let Some(bytes) = bytes else {
                    continue;
                };
                let path = root.join("data").join(name);
                path.parent()
                    .map_or(Ok(()), fs::create_dir_all)
                    .and_then(|()| fs::write(&path, bytes))
                    .map_err(|error| LoadError::Io(path, error))?;
            }
        }
        if root.is_dir() {
            found.push((manifest.id.clone(), root));
        }
    }
    Ok(found)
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
    use super::{ClientMod, LoadedFolder, Version, load_folder};
    use crate::declarations::LISTENER;
    use crate::package::tests::{manifest_of, package};
    use crate::package::{Manifest, verify_zip};
    use crate::server_plan::HostProfile;
    use crate::test_guest::{guest, text};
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
        assert_eq!(load().unwrap().host.ids().count(), 0);

        let listener = [text("lamps:start"), text("pumpkin:start"), vec![0; 13]].concat();
        let code = guest(&[(LISTENER, listener)], "");
        let files = [
            ("server.wasm", code.as_slice()),
            ("data/a.json", &b"{}"[..]),
            (
                "data/b.json",
                br#"{"pumpkin:load_if": {"mods": ["bells"]}}"#,
            ),
        ];
        let zip = package(&manifest_of("lamps", "", &files), &files).into_inner();
        fs::write(folder.path().join("lamps.zip"), zip).unwrap();
        fs::write(folder.path().join("notes.txt"), "not a mod").unwrap();
        fs::create_dir_all(folder.path().join(".data/gone/data")).unwrap();
        let LoadedFolder { host, data, .. } = load().unwrap();
        let root = folder.path().join(".data/lamps");
        assert_eq!(fs::read(root.join("data/a.json")).unwrap(), b"{}");
        assert!(!root.join("data/b.json").exists());
        assert_eq!(data, [("lamps".to_owned(), root)]);
        assert!(!folder.path().join(".data/gone").exists());
        assert_eq!(host.ids().collect::<Vec<_>>(), ["lamps"]);
        assert!(host.listens("pumpkin:start"));

        let code = guest(&[], "");
        let files = [
            ("server.wasm", code.as_slice()),
            ("client.wasm", code.as_slice()),
            ("assets/lamp.png", b"picture"),
            ("data/secret.json", b"{}"),
        ];
        let both = manifest_of("bells", "", &files)
            .replace("server-only", "required-client-module")
            .replace(
                "[content]",
                "[modules.client]\npath = \"client.wasm\"\nworld = \"pumpkin:mod/client@1.0.0\"\n[content]\nasset_roots = [\"assets\"]",
            );
        let digest = Manifest::parse(&both).unwrap();
        let inventory = files.map(|(name, bytes)| (name.to_owned(), bytes.to_vec()));
        let digest = digest.package_digest(&inventory.into()).unwrap();
        let old = both
            .split("digest = ")
            .nth(1)
            .unwrap()
            .lines()
            .next()
            .unwrap();
        let both = both.replace(old, &format!("{digest:?}"));
        let zip = package(&both, &files).into_inner();
        let bells = verify_zip(std::io::Cursor::new(&zip)).unwrap();
        let names: Vec<_> = bells.client_files().map(|(name, _)| name).collect();
        assert_eq!(names, ["assets/lamp.png", "client.wasm"]);
        fs::remove_file(folder.path().join("lamps.zip")).unwrap();
        fs::write(folder.path().join("bells.zip"), zip).unwrap();
        let bells = ClientMod {
            id: "bells".into(),
            version: Version::new(1, 0, 0),
            files: bells.client_digest(),
        };
        assert_eq!(load().err().map(|error| error.to_string()), None);
        assert_eq!(load().unwrap().for_clients, [bells]);

        fs::write(folder.path().join("broken.zip"), "not a package").unwrap();
        let error = load().err().unwrap().to_string();
        assert!(error.contains("broken.zip is not a good mod package"));
    }
}
