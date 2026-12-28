//! The checksum of a package. It covers the manifest and every file that the package declares.
use super::{ClientRequirement, Manifest, PackageError, Permission, Role, invalid, unique_sorted};
use semver::{Op, Version, VersionReq};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fmt::Write;

impl Manifest {
    /// The checksum for `content.digest`, over the manifest and the files of the package.
    pub fn package_digest(
        &self,
        files: &BTreeMap<String, Vec<u8>>,
    ) -> Result<String, PackageError> {
        self.digest(files).map(|digest| digest_text(&digest))
    }

    pub(super) fn digest(
        &self,
        files: &BTreeMap<String, Vec<u8>>,
    ) -> Result<[u8; 32], PackageError> {
        let canonical = self.canonical_bytes()?;
        let mut hash = Sha256::new();
        hash.update(b"pumpkin-package-v1\0");
        hash.update((canonical.len() as u32).to_be_bytes());
        hash.update(canonical);
        hash.update((files.len() as u32).to_be_bytes());
        for (name, bytes) in files {
            hash.update((name.len() as u32).to_be_bytes());
            hash.update(name.as_bytes());
            hash.update(Sha256::digest(bytes));
        }
        Ok(hash.finalize().into())
    }

    /// The manifest without its checksum. Comments, spaces and order make no difference.
    fn canonical_bytes(&self) -> Result<Vec<u8>, PackageError> {
        self.validate()?;
        let mut out = Vec::new();
        number(&mut out, self.format);
        text(&mut out, &self.id);
        version(&mut out, &self.version);
        range(&mut out, &self.host_api)?;
        count(&mut out, self.modules.len());
        for (role, module) in &self.modules {
            number(&mut out, role_tag(*role));
            text(&mut out, &module.path);
            text(&mut out, &module.world);
        }
        count(&mut out, self.dependencies.len());
        for (id, dependency) in &self.dependencies {
            text(&mut out, id);
            range(&mut out, &dependency.version)?;
            let sides = unique_sorted(&dependency.sides)?;
            count(&mut out, sides.len());
            for side in sides {
                number(&mut out, role_tag(side));
            }
            number(&mut out, dependency.kind as u32);
            number(&mut out, dependency.ordering as u32);
            text(&mut out, dependency.reason.as_deref().unwrap_or(""));
            text(&mut out, dependency.feature.as_deref().unwrap_or(""));
        }
        ranges(&mut out, &self.host_features)?;
        count(&mut out, self.permissions.len());
        for (key, permission) in &self.permissions {
            text(&mut out, key);
            number(
                &mut out,
                match permission {
                    Permission::Required => 0,
                    Permission::Optional => 1,
                },
            );
        }
        number(
            &mut out,
            match self.client_requirement {
                ClientRequirement::ServerOnly => 0,
                ClientRequirement::DeclarativeContent => 1,
                ClientRequirement::RequiredClientModule => 2,
            },
        );
        ranges(&mut out, &self.client_features)?;
        for roots in [&self.content.data_roots, &self.content.asset_roots] {
            count(&mut out, roots.len());
            for root in unique_sorted(roots)? {
                text(&mut out, &root);
            }
        }
        Ok(out)
    }
}

pub(super) fn digest_text(digest: &[u8; 32]) -> String {
    digest
        .iter()
        .fold(String::from("sha256:"), |mut text, byte| {
            let _ = write!(text, "{byte:02x}");
            text
        })
}

const fn role_tag(role: Role) -> u32 {
    match role {
        Role::Server => 0,
        Role::Client => 1,
    }
}
fn number(out: &mut Vec<u8>, value: u32) {
    out.extend(value.to_be_bytes());
}
/// A manifest is at most 1 MiB, so every count in it fits.
fn count(out: &mut Vec<u8>, value: usize) {
    number(out, value as u32);
}
fn text(out: &mut Vec<u8>, value: &str) {
    count(out, value.len());
    out.extend(value.as_bytes());
}

fn version(out: &mut Vec<u8>, value: &Version) {
    for part in [value.major, value.minor, value.patch] {
        out.extend(part.to_be_bytes());
    }
    text(out, value.pre.as_str());
    text(out, value.build.as_str());
}

fn range(out: &mut Vec<u8>, req: &VersionReq) -> Result<(), PackageError> {
    let mut records = Vec::new();
    for cmp in &req.comparators {
        let tag = match cmp.op {
            Op::Exact => 0,
            Op::Greater => 1,
            Op::GreaterEq => 2,
            Op::Less => 3,
            Op::LessEq => 4,
            Op::Tilde => 5,
            Op::Caret => 6,
            Op::Wildcard => 7,
            _ => return Err(invalid("unsupported semver comparator")),
        };
        let mut record = Vec::new();
        number(&mut record, tag);
        record.extend(cmp.major.to_be_bytes());
        for part in [cmp.minor, cmp.patch] {
            record.push(u8::from(part.is_some()));
            if let Some(value) = part {
                record.extend(value.to_be_bytes());
            }
        }
        text(&mut record, cmp.pre.as_str());
        records.push(record);
    }
    records.sort_unstable();
    records.dedup();
    count(out, records.len());
    for record in records {
        out.extend(record);
    }
    Ok(())
}

fn ranges(out: &mut Vec<u8>, map: &BTreeMap<String, VersionReq>) -> Result<(), PackageError> {
    count(out, map.len());
    for (name, req) in map {
        text(out, name);
        range(out, req)?;
    }
    Ok(())
}
