//! What mods need of each other, and the order that they load in.
use super::{Manifest, PackageError, Role, capability_key, invalid, unique_sorted, valid_id};
use semver::{Version, VersionReq};
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};
use thiserror::Error;

/// How a mod relates to another one.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Dependency {
    #[serde(deserialize_with = "super::deserialize_range")]
    pub version: VersionReq,
    #[serde(default = "all_roles")]
    pub sides: Vec<Role>,
    #[serde(default)]
    pub kind: DependencyKind,
    /// Shown to players and operators when the relation refuses or warns.
    #[serde(default)]
    pub reason: Option<String>,
    #[serde(default)]
    pub ordering: LoadOrder,
    /// The relation applies only while the host (server or client) offers this feature.
    #[serde(default)]
    pub feature: Option<String>,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum DependencyKind {
    #[default]
    Required,
    Optional,
    /// Refuses to load while a matching version is present.
    Incompatible,
    /// Loads, with a warning, while a matching version is present.
    Discouraged,
}

/// Where this mod loads relative to the dependency when both are present.
#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum LoadOrder {
    #[default]
    None,
    Before,
    After,
}

impl Dependency {
    /// Required or optional: the dependency is version checked, and its code can be called.
    #[must_use]
    pub const fn links(&self) -> bool {
        matches!(
            self.kind,
            DependencyKind::Required | DependencyKind::Optional
        )
    }
    #[must_use]
    pub fn is_optional(&self) -> bool {
        self.kind == DependencyKind::Optional
    }
    /// Whether the dependency loads first.
    #[must_use]
    pub fn loads_first(&self) -> bool {
        self.links() && self.ordering != LoadOrder::Before
    }
    /// Whether the relation applies on a host offering `features`.
    #[must_use]
    pub fn active(&self, features: &BTreeMap<String, Version>) -> bool {
        self.feature
            .as_ref()
            .is_none_or(|feature| features.contains_key(feature))
    }
    fn reason_text(&self) -> &str {
        self.reason.as_deref().unwrap_or("no reason given")
    }
}

impl Manifest {
    pub(super) fn validate_dependencies(&self) -> Result<(), PackageError> {
        for (id, dependency) in &self.dependencies {
            if !valid_id(id) || dependency.sides.is_empty() || id == &self.id {
                return Err(invalid("invalid dependency ID or sides"));
            }
            unique_sorted(&dependency.sides)?;
            if dependency.kind == DependencyKind::Required
                && dependency.ordering == LoadOrder::Before
            {
                return Err(invalid(format!(
                    "{id}: a required dependency always loads first"
                )));
            }
            if dependency.kind == DependencyKind::Incompatible
                && dependency.ordering != LoadOrder::None
            {
                return Err(invalid(format!(
                    "{id}: an incompatible mod has no load order"
                )));
            }
            if dependency.reason.as_ref().is_some_and(|reason| {
                reason.is_empty() || reason.len() > 256 || reason.chars().any(char::is_control)
            }) {
                return Err(invalid(format!("{id}: invalid dependency reason")));
            }
            if dependency
                .feature
                .as_ref()
                .is_some_and(|feature| !capability_key(feature))
            {
                return Err(invalid(format!("{id}: invalid dependency feature")));
            }
        }
        Ok(())
    }
}

/// A relation that stops a plan.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum RelationError {
    #[error("{id} needs {dependency} {required}, which is not there")]
    Missing {
        id: String,
        dependency: String,
        required: String,
    },
    #[error("{id} needs {dependency} {required}, but found {found}")]
    Version {
        id: String,
        dependency: String,
        required: String,
        found: String,
    },
    #[error("{id} does not work with {dependency} {found}: {reason}")]
    Incompatible {
        id: String,
        dependency: String,
        required: String,
        found: String,
        reason: String,
    },
    #[error("these mods need each other to load first: {0}")]
    Cycle(String),
}

/// A resolved side: load order and each mod's locked dependencies.
pub struct Resolution {
    pub order: Vec<String>,
    pub linked: BTreeMap<String, Vec<String>>,
}

/// Check every relation of the selected mods on one side and order them, before any code runs.
pub fn resolve(
    selected: &BTreeMap<String, &Manifest>,
    side: Role,
    features: &BTreeMap<String, Version>,
) -> Result<Resolution, RelationError> {
    let mut linked = BTreeMap::new();
    let mut after = BTreeMap::<&str, BTreeSet<&str>>::new();
    for (id, manifest) in selected {
        let mut dependencies = Vec::new();
        after.entry(id).or_default();
        for (dependency, relation) in &manifest.dependencies {
            if !relation.sides.contains(&side) || !relation.active(features) {
                continue;
            }
            let Some((target_id, target)) = selected.get_key_value(dependency) else {
                if relation.links() && !relation.is_optional() {
                    return Err(RelationError::Missing {
                        id: id.clone(),
                        dependency: dependency.clone(),
                        required: relation.version.to_string(),
                    });
                }
                continue;
            };
            let matches = relation.version.matches(&target.version);
            match relation.kind {
                DependencyKind::Incompatible if matches => {
                    return Err(RelationError::Incompatible {
                        id: id.clone(),
                        dependency: dependency.clone(),
                        required: relation.version.to_string(),
                        found: target.version.to_string(),
                        reason: relation.reason_text().to_owned(),
                    });
                }
                DependencyKind::Required | DependencyKind::Optional if !matches => {
                    return Err(RelationError::Version {
                        id: id.clone(),
                        dependency: dependency.clone(),
                        required: relation.version.to_string(),
                        found: target.version.to_string(),
                    });
                }
                _ => {}
            }
            if relation.loads_first() {
                dependencies.push(dependency.clone());
            }
            match relation.ordering {
                LoadOrder::Before => {
                    after.entry(target_id).or_default().insert(id);
                }
                LoadOrder::After => {
                    after.entry(id).or_default().insert(target_id);
                }
                LoadOrder::None if relation.loads_first() => {
                    after.entry(id).or_default().insert(target_id);
                }
                LoadOrder::None => {}
            }
        }
        linked.insert(id.clone(), dependencies);
    }
    let order = sort(&after)?;
    Ok(Resolution { order, linked })
}

/// Puts every mod behind those that load before it. Equal ones go by name.
fn sort(after: &BTreeMap<&str, BTreeSet<&str>>) -> Result<Vec<String>, RelationError> {
    let mut remaining: BTreeMap<&str, usize> =
        after.iter().map(|(id, edges)| (*id, edges.len())).collect();
    let mut dependents = BTreeMap::<&str, Vec<&str>>::new();
    for (id, edges) in after {
        for edge in edges {
            dependents.entry(edge).or_default().push(id);
        }
    }
    let mut ready: BTreeSet<&str> = remaining
        .iter()
        .filter(|(_, count)| **count == 0)
        .map(|(id, _)| *id)
        .collect();
    let mut order = Vec::with_capacity(after.len());
    while let Some(id) = ready.pop_first() {
        remaining.remove(id);
        for dependent in dependents.remove(id).unwrap_or_default() {
            if let Some(count) = remaining.get_mut(dependent) {
                *count -= 1;
                if *count == 0 {
                    ready.insert(dependent);
                }
            }
        }
        order.push(id.to_owned());
    }
    if let Some((start, _)) = remaining.first_key_value() {
        let mut visited = BTreeMap::new();
        let mut chain = Vec::new();
        let mut id = *start;
        loop {
            if let Some(index) = visited.insert(id, chain.len()) {
                chain.push(id);
                return Err(RelationError::Cycle(chain[index..].join(" -> ")));
            }
            chain.push(id);
            let Some(next) = after[id].iter().find(|edge| remaining.contains_key(*edge)) else {
                return Err(RelationError::Cycle(chain.join(" -> ")));
            };
            id = next;
        }
    }
    Ok(order)
}

/// The mods that `mods` would rather not run with, for the log.
#[must_use]
pub fn discouraged(
    mods: &BTreeMap<String, &Manifest>,
    side: Role,
    features: &BTreeMap<String, Version>,
) -> Vec<String> {
    let mut warnings = Vec::new();
    for (id, manifest) in mods {
        for (dependency, relation) in &manifest.dependencies {
            if relation.kind == DependencyKind::Discouraged
                && relation.sides.contains(&side)
                && relation.active(features)
                && let Some(target) = mods.get(dependency)
                && relation.version.matches(&target.version)
            {
                warnings.push(format!(
                    "{id} discourages {dependency} {} ({})",
                    target.version,
                    relation.reason_text()
                ));
            }
        }
    }
    warnings
}

fn all_roles() -> Vec<Role> {
    vec![Role::Server, Role::Client]
}

#[cfg(test)]
mod tests {
    use super::{RelationError, discouraged, resolve};
    use crate::package::{Manifest, PackageError, Role};
    use std::collections::BTreeMap;

    fn load(mods: &[(&str, &str)]) -> Result<Vec<Manifest>, PackageError> {
        mods.iter()
            .map(|(id, dependencies)| {
                Manifest::parse(&format!(
                    r#"format = 2
id = "{id}"
version = "1.0.0"
host_api = "^1"
client_requirement = "server-only"
[modules.server]
path = "server.wasm"
world = "pumpkin:mod/server@1.0.0"
[content]
digest = "sha256:{}"
[dependencies]
{dependencies}"#,
                    "0".repeat(64)
                ))
            })
            .collect()
    }

    fn order(mods: &[(&str, &str)]) -> Result<Vec<String>, RelationError> {
        let mods = load(mods).unwrap();
        let mods = mods.iter().map(|m| (m.id.clone(), m)).collect();
        resolve(&mods, Role::Server, &BTreeMap::new()).map(|found| found.order)
    }

    #[test]
    fn mods_load_after_what_they_need_and_problems_are_named() {
        assert_eq!(
            order(&[
                ("lamps", r#"wires = { version = "^1" }"#),
                (
                    "maps",
                    r#"lamps = { version = "^1", kind = "optional", ordering = "before" }"#
                ),
                ("wires", ""),
            ]),
            Ok(["maps", "wires", "lamps"].map(str::to_owned).to_vec())
        );
        for (mods, message) in [
            (
                vec![("lamps", r#"wires = { version = "^1" }"#)],
                "lamps needs wires ^1, which is not there",
            ),
            (
                vec![("lamps", r#"wires = { version = "^2" }"#), ("wires", "")],
                "lamps needs wires ^2, but found 1.0.0",
            ),
            (
                vec![
                    (
                        "lamps",
                        r#"wires = { version = "^1", kind = "incompatible", reason = "both add light" }"#,
                    ),
                    ("wires", ""),
                ],
                "lamps does not work with wires 1.0.0: both add light",
            ),
            (
                vec![
                    ("lamps", r#"wires = { version = "^1" }"#),
                    ("wires", r#"lamps = { version = "^1" }"#),
                ],
                "these mods need each other to load first: lamps -> wires -> lamps",
            ),
        ] {
            assert_eq!(order(&mods).unwrap_err().to_string(), message);
        }
        let mods = load(&[
            (
                "lamps",
                r#"wires = { version = "^1", kind = "discouraged" }"#,
            ),
            ("wires", ""),
        ])
        .unwrap();
        let mods = mods.iter().map(|m| (m.id.clone(), m)).collect();
        assert_eq!(
            discouraged(&mods, Role::Server, &BTreeMap::new()),
            ["lamps discourages wires 1.0.0 (no reason given)"]
        );
    }
}
