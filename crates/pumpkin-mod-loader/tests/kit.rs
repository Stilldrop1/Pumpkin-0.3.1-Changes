//! Builds the example `kit` of `pumpkin-mod-sdk` and runs it.
//!
//! The first run needs `rustup target add wasm32-wasip2`.
#![cfg(not(target_os = "android"))]
#![expect(clippy::unwrap_used, reason = "a failed setup should stop the test")]

use pumpkin_mod_loader::declarations::Declaration;
use pumpkin_mod_loader::package::Manifest;
use pumpkin_mod_loader::server_plan::HostProfile;
use pumpkin_mod_loader::startup::{LoadedFolder, load_folder};
use semver::Version;
use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;
use zip::{ZipWriter, write::SimpleFileOptions};

fn code() -> &'static [u8] {
    static CODE: OnceLock<Vec<u8>> = OnceLock::new();
    CODE.get_or_init(|| {
        let target = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("kit");
        let mut build = Command::new(env!("CARGO"));
        build.args(["build", "--locked", "--release", "--example", "kit"]);
        build.args(["--package", "pumpkin-mod-sdk"]);
        build.args(["--target", "wasm32-wasip2", "--target-dir"]);
        assert!(build.arg(&target).status().unwrap().success());
        fs::read(target.join("wasm32-wasip2/release/examples/kit.wasm")).unwrap()
    })
}

/// A server with only this mod, whose files are in `folder`.
fn load(folder: &Path) -> LoadedFolder {
    let manifest = |digest: &str| {
        format!(
            "format = 2\nid = \"kit\"\nversion = \"1.0.0\"\nhost_api = \"^0.2\"\n\
             client_requirement = \"server-only\"\n\
             [modules.server]\npath = \"server.wasm\"\nworld = \"pumpkin:mod/server@0.2.0\"\n\
             [content]\ndigest = \"{digest}\"\n"
        )
    };
    let files = BTreeMap::from([("server.wasm".to_owned(), code().to_vec())]);
    let draft = Manifest::parse(&manifest(&format!("sha256:{}", "0".repeat(64)))).unwrap();
    let manifest = manifest(&draft.package_digest(&files).unwrap());
    let mut package = ZipWriter::new(File::create(folder.join("kit.zip")).unwrap());
    for (name, bytes) in [("mod.toml", manifest.as_bytes()), ("server.wasm", code())] {
        let options = SimpleFileOptions::default();
        package.start_file(name, options).unwrap();
        package.write_all(bytes).unwrap();
    }
    package.finish().unwrap();
    let profile = HostProfile {
        abi_versions: BTreeSet::from([Version::new(0, 2, 0)]),
        ..HostProfile::default()
    };
    let events = ["pumpkin:server_started"];
    load_folder(folder, &profile, &events, |_| {}).unwrap()
}

#[test]
fn everything_a_mod_declares_arrives() {
    let folder = tempfile::tempdir().unwrap();
    let host = load(folder.path()).host;
    // Listeners, functions, settings and lists are not in the content.
    let names: Vec<_> = host.content().iter().map(Declaration::name).collect();
    let expected = [
        "lamp", "bulb", "moth", "glow", "lit", "warmth", "brew", "lamp", "clicks", "talk",
    ];
    assert_eq!(names, expected.map(|name| format!("kit:{name}")));
    assert!(host.listens("pumpkin:server_started"));
    let setting = |name| host.settings().get(name);
    assert_eq!(setting("kit:loud"), Some(&[1][..]));
    assert_eq!(setting("kit:count"), Some(&3i64.to_be_bytes()[..]));
    assert_eq!(setting("kit:color"), Some(&b"red"[..]));
}
