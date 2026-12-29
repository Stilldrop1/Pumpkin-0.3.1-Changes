//! Reads a package without unpacking it, and checks it before anything uses it.
use super::digest::digest_text;
use super::{MAX_MANIFEST, Manifest, PackageError, Role, invalid, path_ok};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::io::{Read, Seek, SeekFrom};

const MAX_FILE: u64 = 64 << 20;
const MAX_PACKAGE: u64 = 512 << 20;

/// A package that passed every check.
#[derive(Debug)]
pub struct VerifiedPackage {
    manifest: Manifest,
    digest: [u8; 32],
    files: BTreeMap<String, Vec<u8>>,
}

impl VerifiedPackage {
    /// The declared files. Others in the archive are left out.
    pub fn files(&self) -> impl Iterator<Item = (&str, &[u8])> {
        self.files
            .iter()
            .map(|(path, bytes)| (path.as_str(), bytes.as_slice()))
    }
    #[must_use]
    pub const fn manifest(&self) -> &Manifest {
        &self.manifest
    }
    #[must_use]
    pub const fn digest(&self) -> &[u8; 32] {
        &self.digest
    }
    #[must_use]
    pub fn file(&self, path: &str) -> Option<&[u8]> {
        self.files.get(path).map(Vec::as_slice)
    }
    #[must_use]
    pub fn module(&self, role: Role) -> Option<&[u8]> {
        self.file(&self.manifest.modules.get(&role)?.path)
    }

    /// The files that clients need: the client half and the assets. The server half and the data
    /// are not for them.
    pub fn client_files(&self) -> impl Iterator<Item = (&str, &[u8])> {
        let module = self.manifest.modules.get(&Role::Client);
        let module = module.map(|module| module.path.as_str());
        let roots = &self.manifest.content.asset_roots;
        self.files().filter(move |(path, _)| {
            let inside = |root: &String| {
                let rest = path.strip_prefix(root.as_str());
                rest.is_some_and(|rest| rest.starts_with('/'))
            };
            module == Some(*path) || roots.iter().any(inside)
        })
    }

    /// The checksum of [`Self::client_files`], or nothing if there are none.
    #[must_use]
    pub fn client_digest(&self) -> Option<[u8; 32]> {
        let mut hash = Sha256::new();
        let mut any = false;
        for (path, bytes) in self.client_files() {
            any = true;
            for part in [path.as_bytes(), bytes] {
                hash.update((part.len() as u64).to_be_bytes());
                hash.update(part);
            }
        }
        any.then(|| hash.finalize().into())
    }

    /// What the author of a mod signs.
    #[must_use]
    pub fn signature_payload(&self) -> Vec<u8> {
        let mut message = b"pumpkin-package-signature-v1\0".to_vec();
        message.extend(self.digest);
        message
    }

    /// Checks who signed this package. The caller decides which keys it trusts.
    pub fn verify_signature(
        &self,
        trusted_key: &[u8; 32],
        signature: &[u8; 64],
    ) -> Result<(), PackageError> {
        ed25519_dalek::VerifyingKey::from_bytes(trusted_key)
            .and_then(|key| {
                key.verify_strict(
                    &self.signature_payload(),
                    &ed25519_dalek::Signature::from_bytes(signature),
                )
            })
            .map_err(|_| PackageError::SignatureRejected)
    }
}

/// Checks a package and reads its declared files.
pub fn verify_zip(input: impl Read + Seek) -> Result<VerifiedPackage, PackageError> {
    verify_zip_with_limits(input, MAX_PACKAGE, MAX_PACKAGE).map(|(package, _, _)| package)
}

/// Checks a package, within what is left of the limits for a set of packages. Also returns how
/// many bytes the archive and its files have.
pub fn verify_zip_with_limits(
    mut input: impl Read + Seek,
    archive_limit: u64,
    expanded_limit: u64,
) -> Result<(VerifiedPackage, u64, u64), PackageError> {
    let archive_size = input.seek(SeekFrom::End(0))?;
    if archive_size > archive_limit.min(MAX_PACKAGE) {
        return Err(PackageError::Limit("archive bytes"));
    }
    input.seek(SeekFrom::Start(0))?;
    preflight_directory(&mut input, archive_size)?;
    input.seek(SeekFrom::Start(0))?;
    let mut archive = zip::ZipArchive::new(input)?;
    if archive.len() > 8192 {
        return Err(PackageError::Limit("archive entries"));
    }
    if archive.has_duplicate_names() {
        return Err(invalid("duplicate ZIP entry"));
    }
    archive.validate_header_consistency()?;

    let (entries, files, expanded) = list_entries(&archive, expanded_limit)?;
    let (manifest_index, manifest_size) = *files
        .get("mod.toml")
        .ok_or_else(|| invalid("missing mod.toml"))?;
    let manifest_bytes = read_entry(&mut archive, manifest_index, manifest_size, MAX_MANIFEST)?;
    let manifest = Manifest::parse(
        std::str::from_utf8(&manifest_bytes).map_err(|_| invalid("non-UTF-8 manifest"))?,
    )?;
    let roots: Vec<_> = manifest
        .content
        .data_roots
        .iter()
        .chain(&manifest.content.asset_roots)
        .collect();
    for root in &roots {
        if entries.get(&root.to_ascii_lowercase()) != Some(&((*root).clone(), true)) {
            return Err(invalid(format!("missing content directory {root:?}")));
        }
    }
    for module in manifest.modules.values() {
        if !files.contains_key(&module.path) {
            return Err(invalid(format!("missing module {:?}", module.path)));
        }
    }
    let inventory: Vec<_> = files
        .into_iter()
        .filter(|(name, _)| {
            manifest.modules.values().any(|module| &module.path == name)
                || roots.iter().any(|root| {
                    name.strip_prefix(root.as_str())
                        .is_some_and(|suffix| suffix.starts_with('/'))
                })
        })
        .collect();
    if inventory.len() > 4096 {
        return Err(PackageError::Limit("inventory files"));
    }

    let mut verified = BTreeMap::new();
    for (name, (index, size)) in inventory {
        let bytes = read_entry(&mut archive, index, size, MAX_FILE)?;
        verified.insert(name, bytes);
    }
    let digest = manifest.digest(&verified)?;
    let computed = digest_text(&digest);
    if manifest.content.digest != computed {
        return Err(PackageError::DigestMismatch {
            declared: manifest.content.digest,
            computed,
        });
    }
    Ok((
        VerifiedPackage {
            manifest,
            digest,
            files: verified,
        },
        archive_size,
        expanded,
    ))
}

/// Bound central-directory metadata before the ZIP library materializes it.
/// Packages use one disk and archive-relative offsets, including ZIP64 offsets.
fn preflight_directory(input: &mut (impl Read + Seek), size: u64) -> Result<(), PackageError> {
    let tail_length = size.min(65_557) as usize;
    input.seek(SeekFrom::End(-(tail_length as i64)))?;
    let mut tail = vec![0; tail_length];
    input.read_exact(&mut tail)?;
    let end_index = (0..tail.len().saturating_sub(21))
        .rev()
        .find(|&index| {
            tail[index..].starts_with(b"PK\x05\x06")
                && index + 22 + le16(&tail[index + 20..]) as usize == tail.len()
        })
        .ok_or_else(|| invalid("missing bounded ZIP end record"))?;
    let end = &tail[end_index..];
    let end_offset = size - tail_length as u64 + end_index as u64;
    if le16(&end[4..]) != 0 || le16(&end[6..]) != 0 {
        return Err(invalid("multi-disk ZIP packages are unsupported"));
    }
    let mut count = le16(&end[10..]) as u64;
    let mut directory_size = le32(&end[12..]) as u64;
    let mut offset = le32(&end[16..]) as u64;
    let mut directory_end = end_offset;
    if count == u16::MAX as u64 || directory_size == u32::MAX as u64 || offset == u32::MAX as u64 {
        let locator_offset = end_offset
            .checked_sub(20)
            .ok_or_else(|| invalid("missing ZIP64 locator"))?;
        input.seek(SeekFrom::Start(locator_offset))?;
        let mut locator = [0; 20];
        input.read_exact(&mut locator)?;
        if &locator[..4] != b"PK\x06\x07" || le32(&locator[4..]) != 0 || le32(&locator[16..]) != 1 {
            return Err(invalid("invalid ZIP64 locator"));
        }
        directory_end = le64(&locator[8..]);
        if directory_end
            .checked_add(56)
            .is_none_or(|end| end > locator_offset)
        {
            return Err(invalid("invalid ZIP64 end offset"));
        }
        input.seek(SeekFrom::Start(directory_end))?;
        let mut record = [0; 56];
        input.read_exact(&mut record)?;
        if &record[..4] != b"PK\x06\x06"
            || le64(&record[4..]) < 44
            || directory_end
                .checked_add(12)
                .and_then(|value| value.checked_add(le64(&record[4..])))
                != Some(locator_offset)
            || le32(&record[16..]) != 0
            || le32(&record[20..]) != 0
            || le64(&record[24..]) != le64(&record[32..])
        {
            return Err(invalid("invalid ZIP64 directory metadata"));
        }
        count = le64(&record[32..]);
        directory_size = le64(&record[40..]);
        offset = le64(&record[48..]);
    } else if le16(&end[8..]) != le16(&end[10..]) {
        return Err(invalid("inconsistent ZIP entry count"));
    }
    if count > 8192 {
        return Err(PackageError::Limit("archive entries"));
    }
    if offset.checked_add(directory_size) != Some(directory_end) {
        return Err(invalid("invalid archive-relative directory bounds"));
    }
    input.seek(SeekFrom::Start(offset))?;
    for _ in 0..count {
        let mut header = [0; 46];
        if input
            .stream_position()?
            .checked_add(46)
            .is_none_or(|end| end > directory_end)
        {
            return Err(invalid("truncated central directory"));
        }
        input.read_exact(&mut header)?;
        if &header[..4] != b"PK\x01\x02" {
            return Err(invalid("invalid central directory entry"));
        }
        let name_length = le16(&header[28..]) as u64;
        if !(1..=241).contains(&name_length) {
            return Err(invalid("invalid ZIP entry path length"));
        }
        let remaining = name_length + le16(&header[30..]) as u64 + le16(&header[32..]) as u64;
        let next = input
            .stream_position()?
            .checked_add(remaining)
            .ok_or_else(|| invalid("ZIP offset overflow"))?;
        if next > directory_end {
            return Err(invalid("truncated central directory entry"));
        }
        input.seek(SeekFrom::Start(next))?;
    }
    if input.stream_position()? != directory_end {
        return Err(invalid("inconsistent central directory entry count"));
    }
    Ok(())
}

/// Every path with its real spelling and whether it is a folder, by its lower case form.
type Entries = BTreeMap<String, (String, bool)>;
/// The place in the archive and the size of every file.
type Files = BTreeMap<String, (usize, u64)>;

/// The paths and the files of an archive, and the size of all files.
fn list_entries(
    archive: &zip::ZipArchive<impl Read + Seek>,
    expanded_limit: u64,
) -> Result<(Entries, Files, u64), PackageError> {
    // Include implicit parents when detecting case aliases and file/directory conflicts.
    let mut entries = Entries::new();
    let mut files = BTreeMap::new();
    let mut expanded = 0;
    for index in 0..archive.len() {
        let entry = archive.by_index_data(index)?;
        let dir = entry.is_dir();
        let name =
            std::str::from_utf8(entry.name_raw()).map_err(|_| invalid("non-UTF-8 ZIP path"))?;
        let name = if dir {
            name.strip_suffix('/').unwrap_or(name)
        } else {
            name
        };
        let mode_kind = entry.unix_mode().unwrap_or(0) & 0o170000;
        if !path_ok(name)
            || entry.is_symlink()
            || entry.external_attributes() & 0x400 != 0
            || (mode_kind != 0 && mode_kind != if dir { 0o040000 } else { 0o100000 })
        {
            return Err(invalid(format!("invalid ZIP entry {name:?}")));
        }
        for (path, directory) in name
            .match_indices('/')
            .map(|(end, _)| (&name[..end], true))
            .chain(std::iter::once((name, dir)))
        {
            let key = path.to_ascii_lowercase();
            if let Some((previous, kind)) = entries.get(&key) {
                if previous != path || *kind != directory {
                    return Err(invalid(format!("conflicting ZIP path {path:?}")));
                }
            } else {
                entries.insert(key, (path.to_owned(), directory));
            }
        }
        if !dir {
            if entry.size() > MAX_FILE {
                return Err(PackageError::Limit("expanded file bytes"));
            }
            expanded += entry.size();
            if expanded > expanded_limit.min(MAX_PACKAGE) {
                return Err(PackageError::Limit("expanded package bytes"));
            }
            files.insert(name.to_owned(), (index, entry.size()));
        }
    }
    Ok((entries, files, expanded))
}

fn le16(bytes: &[u8]) -> u16 {
    bytes
        .first_chunk()
        .map_or(0, |bytes| u16::from_le_bytes(*bytes))
}
fn le32(bytes: &[u8]) -> u32 {
    bytes
        .first_chunk()
        .map_or(0, |bytes| u32::from_le_bytes(*bytes))
}
fn le64(bytes: &[u8]) -> u64 {
    bytes
        .first_chunk()
        .map_or(0, |bytes| u64::from_le_bytes(*bytes))
}

fn read_entry(
    archive: &mut zip::ZipArchive<impl Read + Seek>,
    index: usize,
    size: u64,
    limit: u64,
) -> Result<Vec<u8>, PackageError> {
    if size > limit {
        return Err(PackageError::Limit("entry bytes"));
    }
    let mut bytes = Vec::new();
    archive
        .by_index(index)?
        .take(size + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() as u64 != size {
        return Err(invalid("expanded size differs from ZIP metadata"));
    }
    Ok(bytes)
}

#[cfg(test)]
pub mod tests {
    use super::{Manifest, PackageError, Role, verify_zip};
    use ed25519_dalek::{Signer, SigningKey};
    use std::collections::BTreeMap;
    use std::io::{Cursor, Write};
    use zip::{ZipWriter, write::SimpleFileOptions};

    fn manifest(id: &str, extra: &str, digest: &str) -> String {
        format!(
            r#"format = 2
id = "{id}"
version = "1.0.0"
host_api = "^1"
client_requirement = "server-only"
[modules.server]
path = "server.wasm"
world = "pumpkin:mod/server@1.0.0"
[content]
data_roots = ["data"]
digest = "{digest}"
{extra}"#
        )
    }

    pub fn package(manifest: &str, files: &[(&str, &[u8])]) -> Cursor<Vec<u8>> {
        let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
        for (name, bytes) in std::iter::once(&("mod.toml", manifest.as_bytes())).chain(files) {
            zip.start_file(*name, SimpleFileOptions::default()).unwrap();
            zip.write_all(bytes).unwrap();
        }
        zip.finish().unwrap()
    }

    /// A `mod.toml` with the checksum of `files`.
    pub fn manifest_of(id: &str, extra: &str, files: &[(&str, &[u8])]) -> String {
        let inventory: BTreeMap<_, _> = files
            .iter()
            .map(|(name, bytes)| ((*name).to_owned(), bytes.to_vec()))
            .collect();
        let empty = format!("sha256:{}", "0".repeat(64));
        let digest = Manifest::parse(&manifest(id, extra, &empty))
            .unwrap()
            .package_digest(&inventory)
            .unwrap();
        manifest(id, extra, &digest)
    }

    #[test]
    fn only_the_signed_package_is_accepted() {
        let key = SigningKey::from_bytes(&[7; 32]);
        let trusted = key.verifying_key().to_bytes();
        let open = |code: &[u8]| {
            let files = [("server.wasm", code), ("data/lamp.json", b"{}")];
            verify_zip(package(&manifest_of("lamps", "", &files), &files)).unwrap()
        };
        let lamps = open(b"code");
        let signature = key.sign(&lamps.signature_payload()).to_bytes();
        assert!(lamps.verify_signature(&trusted, &signature).is_ok());

        let changed = open(b"other code");
        let stranger = SigningKey::from_bytes(&[8; 32]).verifying_key().to_bytes();
        for refused in [
            changed.verify_signature(&trusted, &signature),
            lamps.verify_signature(&stranger, &signature),
        ] {
            assert!(matches!(refused, Err(PackageError::SignatureRejected)));
        }
    }

    #[test]
    fn a_good_package_opens_and_a_damaged_one_is_refused() {
        let files: [(&str, &[u8]); 2] = [("server.wasm", b"code"), ("data/lamp.json", b"{}")];
        let good = manifest_of("lamps", "", &files);

        let opened = verify_zip(package(&good, &files)).unwrap();
        assert_eq!(opened.manifest().id, "lamps");
        assert_eq!(opened.module(Role::Server), Some(&b"code"[..]));
        assert_eq!(opened.file("data/lamp.json"), Some(&b"{}"[..]));

        let changed = [files[0], ("data/lamp.json", b"{ }")];
        assert!(matches!(
            verify_zip(package(&good, &changed)),
            Err(PackageError::DigestMismatch { .. })
        ));
        for name in ["../lamp.json", "data/CON.json", "DATA/lamp.json"] {
            let extra = [files[0], files[1], (name, b"")];
            assert!(verify_zip(package(&good, &extra)).is_err(), "{name}");
        }
        assert!(verify_zip(package(&good, &files[1..])).is_err());
    }
}
