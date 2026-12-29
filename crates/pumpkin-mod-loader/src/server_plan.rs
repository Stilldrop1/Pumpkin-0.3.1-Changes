//! Decides which mods a server loads and in what order, before any of their code runs.
use crate::package::dependencies::{RelationError, resolve};
use crate::package::{Manifest, Permission, Role, VerifiedPackage};
use semver::Version;
use std::collections::{BTreeMap, BTreeSet};
use thiserror::Error;

/// A checked package, and its signature if it has one.
pub struct PackageInput {
    pub package: VerifiedPackage,
    pub signature: Option<[u8; 64]>,
}

/// Asks the owner for permissions that a mod was not given, and returns those it gets.
///
/// Each has whether the mod does not run without it.
pub type Ask = Box<dyn Fn(&VerifiedPackage, &[(&str, bool)]) -> BTreeSet<String>>;

/// What this server offers to mods, and what its operator allows.
#[derive(Default)]
pub struct HostProfile {
    /// The versions of the mod interface that this server runs.
    pub abi_versions: BTreeSet<Version>,
    pub features: BTreeMap<String, Version>,
    /// The permissions that each mod was given.
    pub grants: BTreeMap<String, BTreeSet<String>>,
    pub ask: Option<Ask>,
    pub trusted_keys: Vec<[u8; 32]>,
    pub require_signatures: bool,
}

/// A mod that this server can load.
#[derive(Debug)]
pub struct PlannedMod {
    package: VerifiedPackage,
    abi: Version,
    grants: BTreeSet<String>,
    dependencies: Vec<String>,
}

impl PlannedMod {
    #[must_use]
    pub const fn package(&self) -> &VerifiedPackage {
        &self.package
    }
    #[must_use]
    pub const fn manifest(&self) -> &Manifest {
        self.package.manifest()
    }
    /// The code of the server half.
    #[must_use]
    pub fn component(&self) -> &[u8] {
        self.package.module(Role::Server).unwrap_or_default()
    }
    #[must_use]
    pub const fn abi(&self) -> &Version {
        &self.abi
    }
    #[must_use]
    pub const fn grants(&self) -> &BTreeSet<String> {
        &self.grants
    }
    /// The mods that this one needs and that are there. They load first.
    #[must_use]
    pub fn dependencies(&self) -> &[String] {
        &self.dependencies
    }
}

#[derive(Debug, Error)]
pub enum PlanError {
    #[error("{id} is there twice")]
    Duplicate { id: String },
    #[error("{id} has no signature, and this server asks for one")]
    SignatureRequired { id: String },
    #[error("{id} is not signed by a key that this server trusts")]
    SignatureRejected { id: String },
    #[error("{id} was built for {world}, which this server does not run")]
    UnsupportedAbi { id: String, world: String },
    #[error("{id} needs {feature} {required} of the server, but found {found}")]
    HostFeature {
        id: String,
        feature: String,
        required: String,
        found: String,
    },
    #[error("{id} needs the permission {permission}, which it was not given")]
    Permission { id: String, permission: String },
    #[error("{path} of {id} is not a WebAssembly component")]
    Component { id: String, path: String },
    #[error("{path} of {id} is damaged: {source}")]
    InvalidComponent {
        id: String,
        path: String,
        source: wasmparser::BinaryReaderError,
    },
    #[error(transparent)]
    Relation(#[from] RelationError),
}

/// Puts the mods for a server in the order that they load in. None of their code runs here.
pub fn plan_server(
    inputs: Vec<PackageInput>,
    host: &HostProfile,
) -> Result<Vec<PlannedMod>, PlanError> {
    let mut ids = BTreeSet::new();
    let mut selected = BTreeMap::new();
    for input in inputs {
        let id = input.package.manifest().id.clone();
        if !ids.insert(id.clone()) {
            return Err(PlanError::Duplicate { id });
        }
        if let Some(planned) = admit(input, host)? {
            selected.insert(id, planned);
        }
    }
    let manifests = selected
        .iter()
        .map(|(id, planned)| (id.clone(), planned.manifest()))
        .collect();
    let mut found = resolve(&manifests, Role::Server, &host.features)?;
    Ok(found
        .order
        .iter()
        .filter_map(|id| {
            let mut planned = selected.remove(id)?;
            planned.dependencies = found.linked.remove(id).unwrap_or_default();
            Some(planned)
        })
        .collect())
}

/// Checks what a mod asks of this server. A mod without a server half is left out.
fn admit(input: PackageInput, host: &HostProfile) -> Result<Option<PlannedMod>, PlanError> {
    let package = input.package;
    let manifest = package.manifest();
    let id = &manifest.id;
    match input.signature {
        Some(signature)
            if !host
                .trusted_keys
                .iter()
                .any(|key| package.verify_signature(key, &signature).is_ok()) =>
        {
            return Err(PlanError::SignatureRejected { id: id.clone() });
        }
        None if host.require_signatures => {
            return Err(PlanError::SignatureRequired { id: id.clone() });
        }
        _ => {}
    }

    let (Some(module), Some(bytes)) = (
        manifest.modules.get(&Role::Server),
        package.module(Role::Server),
    ) else {
        return Ok(None);
    };
    let abi = module
        .world
        .rsplit_once('@')
        .and_then(|(_, version)| Version::parse(version).ok())
        .filter(|version| host.abi_versions.contains(version))
        .ok_or_else(|| PlanError::UnsupportedAbi {
            id: id.clone(),
            world: module.world.clone(),
        })?;
    for (feature, requirement) in &manifest.host_features {
        let found = host.features.get(feature);
        if !found.is_some_and(|version| requirement.matches(version)) {
            return Err(PlanError::HostFeature {
                id: id.clone(),
                feature: feature.clone(),
                required: requirement.to_string(),
                found: found.map_or_else(|| "nothing".to_owned(), ToString::to_string),
            });
        }
    }

    if !wasmparser::Parser::is_component(bytes) {
        return Err(PlanError::Component {
            id: id.clone(),
            path: module.path.clone(),
        });
    }
    wasmparser::Validator::new()
        .validate_all(bytes)
        .map_err(|source| PlanError::InvalidComponent {
            id: id.clone(),
            path: module.path.clone(),
            source,
        })?;

    let mut grants = BTreeSet::new();
    let mut missing = Vec::new();
    let given = host.grants.get(id);
    for (permission, request) in &manifest.permissions {
        if given.is_some_and(|given| given.contains(permission)) {
            grants.insert(permission.clone());
        } else {
            missing.push((permission.as_str(), *request == Permission::Required));
        }
    }
    if let Some(ask) = host.ask.as_ref().filter(|_| !missing.is_empty()) {
        grants.extend(ask(&package, &missing));
    }
    for (permission, required) in missing {
        if required && !grants.contains(permission) {
            return Err(PlanError::Permission {
                id: id.clone(),
                permission: permission.to_owned(),
            });
        }
    }

    Ok(Some(PlannedMod {
        package,
        abi,
        grants,
        dependencies: Vec::new(),
    }))
}

#[cfg(test)]
mod tests {
    use super::{HostProfile, PackageInput, plan_server};
    use crate::package::tests::{manifest_of, package};
    use crate::package::verify_zip;
    use semver::Version;
    use std::collections::{BTreeMap, BTreeSet};

    const COMPONENT: &[u8] = b"\0asm\x0d\0\x01\0";

    fn input(id: &str, extra: &str, code: &[u8]) -> PackageInput {
        let files = [("server.wasm", code), ("data/lamp.json", &b"{}"[..])];
        PackageInput {
            package: verify_zip(package(&manifest_of(id, extra, &files), &files)).unwrap(),
            signature: None,
        }
    }

    #[test]
    fn mods_are_put_in_order_and_a_refused_one_is_named() {
        let mut host = HostProfile {
            abi_versions: BTreeSet::from([Version::new(1, 0, 0)]),
            ..HostProfile::default()
        };
        let needs = "[dependencies]\nwires = { version = \"^1\" }";
        let plan = plan_server(
            vec![
                input("lamps", needs, COMPONENT),
                input("wires", "", COMPONENT),
            ],
            &host,
        )
        .unwrap();
        let order: Vec<_> = plan.iter().map(|m| m.manifest().id.as_str()).collect();
        assert_eq!(order, ["wires", "lamps"]);
        assert_eq!(plan[1].dependencies(), ["wires"]);

        let asks = "[permissions]\n\"pumpkin:network\" = \"required\"";
        for (mods, message) in [
            (
                vec![input("lamps", asks, COMPONENT)],
                "lamps needs the permission pumpkin:network, which it was not given",
            ),
            (
                vec![input("lamps", "", b"code")],
                "server.wasm of lamps is not a WebAssembly component",
            ),
            (
                vec![input("lamps", "", COMPONENT), input("lamps", "", COMPONENT)],
                "lamps is there twice",
            ),
        ] {
            assert_eq!(plan_server(mods, &host).unwrap_err().to_string(), message);
        }
        let granted = BTreeSet::from(["pumpkin:network".to_owned()]);
        host.grants = BTreeMap::from([("lamps".to_owned(), granted.clone())]);
        let plan = plan_server(vec![input("lamps", asks, COMPONENT)], &host).unwrap();
        assert_eq!(plan[0].grants(), &granted);
        host.grants.clear();
        host.ask = Some(Box::new(|package, missing| {
            assert_eq!(package.manifest().id, "lamps");
            missing.iter().map(|(name, _)| (*name).to_owned()).collect()
        }));
        let plan = plan_server(vec![input("lamps", asks, COMPONENT)], &host).unwrap();
        assert_eq!(plan[0].grants(), &granted);
        host.require_signatures = true;
        assert_eq!(
            plan_server(vec![input("lamps", asks, COMPONENT)], &host)
                .unwrap_err()
                .to_string(),
            "lamps has no signature, and this server asks for one"
        );
    }
}
