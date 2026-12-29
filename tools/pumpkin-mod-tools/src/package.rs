//! Makes a package from the folder of a mod.
use crate::ToolError;
use pumpkin_mod_loader::package::{Manifest, VerifiedPackage, verify_zip};
use std::collections::BTreeMap;
use std::fs;
use std::io::{Cursor, Write};
use std::path::Path;
use zip::{ZipWriter, write::SimpleFileOptions};

/// Reads the folder with a `mod.toml` and returns the package. The checksum is filled in.
pub fn pack(source: &Path) -> Result<Vec<u8>, ToolError> {
    let path = source.join("mod.toml");
    let text = fs::read_to_string(&path).map_err(|error| ToolError::File(path, error))?;
    let mut document: toml::Table = toml::from_str(&text)?;
    set_digest(&mut document, format!("sha256:{}", "0".repeat(64)))?;
    let manifest = Manifest::parse(&toml::to_string(&document)?)?;

    let mut files = BTreeMap::new();
    let mut folders = Vec::new();
    for module in manifest.modules.values() {
        read(source, &module.path, &mut files)?;
    }
    let content = &manifest.content;
    for folder in content.data_roots.iter().chain(&content.asset_roots) {
        read(source, folder, &mut files)?;
        folders.push(folder);
    }
    refuse_home(&files)?;
    set_digest(&mut document, manifest.package_digest(&files)?)?;

    folders.sort();
    folders.dedup();
    let options = SimpleFileOptions::default();
    let mut archive = ZipWriter::new(Cursor::new(Vec::new()));
    archive.start_file("mod.toml", options)?;
    archive.write_all(toml::to_string(&document)?.as_bytes())?;
    for folder in folders {
        archive.add_directory(format!("{folder}/"), options)?;
    }
    for (name, bytes) in &files {
        archive.start_file(name, options)?;
        archive.write_all(bytes)?;
    }
    let package = archive.finish()?.into_inner();
    open(&package)?;
    Ok(package)
}

/// Checks a package.
pub fn open(package: &[u8]) -> Result<VerifiedPackage, ToolError> {
    Ok(verify_zip(Cursor::new(package))?)
}

fn set_digest(document: &mut toml::Table, digest: String) -> Result<(), ToolError> {
    let content = document
        .entry("content")
        .or_insert_with(|| toml::Table::new().into());
    let content = content.as_table_mut().ok_or(ToolError::Content)?;
    content.insert("digest".to_owned(), digest.into());
    Ok(())
}

/// Adds a file, or everything in a folder. Links are refused, as they can point anywhere.
fn read(source: &Path, name: &str, files: &mut BTreeMap<String, Vec<u8>>) -> Result<(), ToolError> {
    let path = source.join(name);
    let problem = |error| ToolError::File(path.clone(), error);
    let kind = fs::symlink_metadata(&path).map_err(problem)?.file_type();
    if kind.is_symlink() {
        return Err(ToolError::Link(path));
    }
    if !kind.is_dir() {
        files.insert(name.to_owned(), fs::read(&path).map_err(problem)?);
        return Ok(());
    }
    for entry in fs::read_dir(&path).map_err(problem)? {
        let entry = entry.map_err(problem)?.file_name();
        read(
            source,
            &format!("{name}/{}", entry.to_string_lossy()),
            files,
        )?;
    }
    Ok(())
}

/// Compilers like to write the paths of the author into their output.
fn refuse_home(files: &BTreeMap<String, Vec<u8>>) -> Result<(), ToolError> {
    let home = std::env::home_dir().and_then(|home| home.into_os_string().into_string().ok());
    let Some(home) = home.filter(|home| home.len() > 3) else {
        return Ok(());
    };
    let held = files.iter().find(|(_, bytes)| mentions(bytes, &home));
    held.map_or(Ok(()), |(name, _)| Err(ToolError::Home(name.clone())))
}

/// Whether the path is in there, with either kind of slash and in any case.
fn mentions(bytes: &[u8], path: &str) -> bool {
    let plain = |bytes: &[u8]| {
        let mut plain: Vec<_> = bytes.to_ascii_lowercase();
        plain
            .iter_mut()
            .filter(|byte| **byte == b'\\')
            .for_each(|byte| *byte = b'/');
        plain.dedup_by(|a, b| *a == b'/' && *b == b'/');
        plain
    };
    let (bytes, path) = (plain(bytes), plain(path.as_bytes()));
    bytes.windows(path.len()).any(|part| part == path)
}

#[cfg(test)]
mod tests {
    use super::{ToolError, mentions, open, pack};
    use std::fs;

    const MANIFEST: &str = r#"
        format = 2
        id = "lamps"
        version = "1.0.0"
        host_api = "^1"
        client_requirement = "server-only"
        [modules.server]
        path = "server.wasm"
        world = "pumpkin:mod/server@1.0.0"
        [content]
        data_roots = ["data"]
    "#;

    #[test]
    fn a_folder_becomes_a_package() {
        let folder = tempfile::tempdir().unwrap();
        let source = folder.path();
        fs::write(source.join("mod.toml"), MANIFEST).unwrap();
        fs::write(source.join("server.wasm"), b"code").unwrap();
        fs::write(source.join("notes.txt"), b"not for others").unwrap();
        assert!(matches!(pack(source), Err(ToolError::File(..))));

        fs::create_dir_all(source.join("data/lamps")).unwrap();
        fs::write(source.join("data/lamps/lamp.json"), b"{}").unwrap();
        let package = open(&pack(source).unwrap()).unwrap();
        let names: Vec<_> = package.files().map(|(name, _)| name).collect();
        assert_eq!(names, ["data/lamps/lamp.json", "server.wasm"]);
        assert_eq!(package.manifest().id, "lamps");
    }

    #[test]
    fn paths_of_the_author_are_found() {
        let home = r"C:\Users\Someone";
        assert!(mentions(b"at c:/users/someone/lamp.rs:3", home));
        assert!(mentions(br"C:\\Users\\Someone\\lamp.rs", home));
        assert!(!mentions(b"at /src/lamp.rs:3", home));
    }
}
