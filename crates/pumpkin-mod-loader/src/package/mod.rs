//! The format of a mod package: a ZIP file with a `mod.toml`, the code and the data of a mod.
mod archive;
pub mod dependencies;
mod digest;

use semver::{Version, VersionReq};
use serde::Deserialize;
use std::collections::BTreeMap;
use thiserror::Error;

#[cfg(test)]
pub(crate) use archive::tests;
pub use archive::{VerifiedPackage, verify_zip, verify_zip_with_limits};

const MAX_MANIFEST: u64 = 1 << 20;

/// The half of the game that a module runs in.
#[derive(Clone, Copy, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    Server,
    Client,
}

/// What a player needs to join a server with the mod.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum ClientRequirement {
    /// Nothing. A vanilla client can join.
    ServerOnly,
    /// A client that can show content of mods.
    DeclarativeContent,
    /// The client half of this mod.
    RequiredClientModule,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Permission {
    Required,
    Optional,
}

/// The `mod.toml` of a package.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    pub format: u32,
    pub id: String,
    pub version: Version,
    #[serde(deserialize_with = "deserialize_range")]
    pub host_api: VersionReq,
    pub modules: BTreeMap<Role, Module>,
    #[serde(default)]
    pub dependencies: BTreeMap<String, dependencies::Dependency>,
    #[serde(default, deserialize_with = "deserialize_ranges")]
    pub host_features: BTreeMap<String, VersionReq>,
    #[serde(default)]
    pub permissions: BTreeMap<String, Permission>,
    pub client_requirement: ClientRequirement,
    #[serde(default, deserialize_with = "deserialize_ranges")]
    pub client_features: BTreeMap<String, VersionReq>,
    pub content: Content,
}

/// A file with code, and the interface that it was built for.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Module {
    pub path: String,
    pub world: String,
}

/// The folders with data and assets, and the checksum of the package.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Content {
    #[serde(default)]
    pub data_roots: Vec<String>,
    #[serde(default)]
    pub asset_roots: Vec<String>,
    pub digest: String,
}

#[derive(Debug, Error)]
pub enum PackageError {
    #[error("invalid manifest: {0}")]
    Manifest(#[from] toml::de::Error),
    #[error("invalid package: {0}")]
    Invalid(String),
    #[error("package limit exceeded: {0}")]
    Limit(&'static str),
    #[error("package digest mismatch: declared {declared}, computed {computed}")]
    DigestMismatch { declared: String, computed: String },
    #[error("the signature of the package is not valid")]
    SignatureRejected,
    #[error("archive error: {0}")]
    Archive(#[from] zip::result::ZipError),
    #[error("package I/O: {0}")]
    Io(#[from] std::io::Error),
}

fn invalid(message: impl Into<String>) -> PackageError {
    PackageError::Invalid(message.into())
}

fn parse_range<E: serde::de::Error>(text: &str) -> Result<VersionReq, E> {
    if text.contains('+') {
        return Err(E::custom("build metadata is not allowed in version ranges"));
    }
    VersionReq::parse(text).map_err(E::custom)
}

fn deserialize_range<'de, D: serde::Deserializer<'de>>(input: D) -> Result<VersionReq, D::Error> {
    parse_range(&String::deserialize(input)?)
}

fn deserialize_ranges<'de, D: serde::Deserializer<'de>>(
    input: D,
) -> Result<BTreeMap<String, VersionReq>, D::Error> {
    BTreeMap::<String, String>::deserialize(input)?
        .into_iter()
        .map(|(key, value)| Ok((key, parse_range(&value)?)))
        .collect()
}

/// Whether `id` can name a mod. Mods use it as the namespace of what they add.
#[must_use]
pub fn valid_id(id: &str) -> bool {
    (2..=64).contains(&id.len())
        && id.starts_with(|first: char| first.is_ascii_lowercase())
        && id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
}

/// Whether `path` is the same file on every system.
pub(super) fn path_ok(path: &str) -> bool {
    path.len() <= 240
        && path.split('/').count() <= 16
        && path.split('/').all(|part| {
            let stem = part.split('.').next().unwrap_or("").to_ascii_uppercase();
            let numbered_device = stem.len() == 4
                && (stem.starts_with("COM") || stem.starts_with("LPT"))
                && stem.as_bytes()[3].is_ascii_digit();
            !part.is_empty()
                && part.len() <= 64
                && !part.ends_with('.')
                && !matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
                && !numbered_device
                && part
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
        })
}

fn capability_key(key: &str) -> bool {
    let Some((namespace, path)) = key.split_once(':') else {
        return false;
    };
    valid_id(namespace)
        && path.len() <= 192
        && path.split('/').all(|part| {
            !matches!(part, "" | "." | "..")
                && part
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"_.-".contains(&b))
        })
}

fn unique_sorted<T: Ord + Clone>(items: &[T]) -> Result<Vec<T>, PackageError> {
    let mut sorted = items.to_vec();
    sorted.sort_unstable();
    if sorted.windows(2).any(|pair| pair[0] == pair[1]) {
        return Err(invalid("repeated set element"));
    }
    Ok(sorted)
}

impl Manifest {
    pub fn parse(text: &str) -> Result<Self, PackageError> {
        if text.len() as u64 > MAX_MANIFEST {
            return Err(PackageError::Limit("manifest bytes"));
        }
        let manifest: Self = toml::from_str(text)?;
        manifest.validate()?;
        Ok(manifest)
    }

    fn validate(&self) -> Result<(), PackageError> {
        if self.format != 2 {
            return Err(invalid("expected manifest format 2"));
        }
        if !valid_id(&self.id) || matches!(self.id.as_str(), "minecraft" | "pumpkin") {
            return Err(invalid("invalid or reserved mod ID"));
        }
        self.validate_modules()?;
        self.validate_dependencies()?;
        for roots in [&self.content.data_roots, &self.content.asset_roots] {
            unique_sorted(roots)?;
            if roots.iter().any(|path| !path_ok(path)) {
                return Err(invalid("invalid content root"));
            }
        }
        for keys in [
            self.host_features.keys().collect::<Vec<_>>(),
            self.client_features.keys().collect(),
            self.permissions.keys().collect(),
        ] {
            if keys.len() > 128 || keys.iter().any(|key| !capability_key(key)) {
                return Err(invalid("invalid feature/permission key or map size"));
            }
        }
        let digest = self.content.digest.strip_prefix("sha256:");
        if !digest.is_some_and(|hex| {
            hex.len() == 64
                && hex
                    .bytes()
                    .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        }) {
            return Err(invalid("expected sha256: and 64 lowercase digits"));
        }
        Ok(())
    }

    fn validate_modules(&self) -> Result<(), PackageError> {
        let server = self.modules.contains_key(&Role::Server);
        let client = self.modules.contains_key(&Role::Client);
        if !match self.client_requirement {
            ClientRequirement::RequiredClientModule => client,
            ClientRequirement::DeclarativeContent => server && !client,
            ClientRequirement::ServerOnly => server && !client && self.client_features.is_empty(),
        } {
            return Err(invalid(
                "modules or features conflict with client requirement",
            ));
        }
        for (role, module) in &self.modules {
            let expected = match role {
                Role::Server => "pumpkin:mod/server",
                Role::Client => "pumpkin:mod/client",
            };
            let Some((world, abi)) = module.world.rsplit_once('@') else {
                return Err(invalid("module world must include an ABI version"));
            };
            let abi = Version::parse(abi).map_err(|_| invalid("invalid module ABI version"))?;
            if world != expected || !self.host_api.matches(&abi) {
                return Err(invalid(
                    "module world conflicts with role or host API range",
                ));
            }
            if !path_ok(&module.path) || module.path.eq_ignore_ascii_case("mod.toml") {
                return Err(invalid(format!("invalid module path {:?}", module.path)));
            }
        }
        Ok(())
    }
}
