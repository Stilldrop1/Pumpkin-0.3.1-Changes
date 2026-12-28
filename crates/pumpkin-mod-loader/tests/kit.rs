//! Builds the example `kit` of `pumpkin-mod-sdk` and runs it.
//!
//! The first run needs `rustup target add wasm32-wasip2`.
#![cfg(not(target_os = "android"))]
#![expect(clippy::unwrap_used, reason = "a failed setup should stop the test")]

use pumpkin_mod_loader::declarations::Declaration;
use pumpkin_mod_loader::host::Answer;
use pumpkin_mod_loader::package::Manifest;
use pumpkin_mod_loader::runtime::{HostOperations, Status};
use pumpkin_mod_loader::server_plan::HostProfile;
use pumpkin_mod_loader::startup::{LoadedFolder, load_folder};
use semver::Version;
use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex, OnceLock};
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
    let events = ["server_started", "block_break", "anvil_working"];
    let events = events.map(|name| format!("pumpkin:{name}"));
    let events = events.each_ref().map(String::as_str);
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

fn text(text: &str) -> Vec<u8> {
    [&(text.len() as u32).to_be_bytes(), text.as_bytes()].concat()
}

/// The server writes the parts of an item in any order.
fn sticks(count: u8) -> Vec<u8> {
    let start = "\n\x03\0\x05count\0\0\0";
    let end = "\x08\0\x02id\0\x0fminecraft:stick\0";
    text(&format!("{start}{}{end}", char::from(count)))
}

/// A server that can not do anything.
struct Nothing;

impl HostOperations for Nothing {
    fn call(&self, _: u32, _: &[u8], _: usize) -> Result<Vec<u8>, Status> {
        Err(Status::Unsupported)
    }
}

#[test]
fn a_mod_changes_and_answers_an_event() {
    let folder = tempfile::tempdir().unwrap();
    let host = load(folder.path()).host;
    let server: Arc<dyn HostOperations> = Arc::new(Nothing);
    // The world, no player, the block, its place, the experience and two flags.
    let broken = |block, experience: u32| {
        let place = [0; 13];
        let experience = experience.to_be_bytes();
        [
            &text("minecraft:overworld"),
            &[0][..],
            &text(block),
            &place[1..],
            &experience,
            &[1, 0],
        ]
        .concat()
    };
    let ask = |block| {
        let asked = host.ask("pumpkin:block_break", broken(block, 5), |_| true, &server);
        assert!(asked.failed.is_empty());
        assert_eq!(asked.data, broken(block, 10));
        asked.answer
    };
    assert_eq!(ask("stone"), Answer::Usual);
    assert_eq!(ask("bedrock"), Answer::No);
}

#[test]
fn what_a_mod_can_not_change_comes_back_as_it_was() {
    let folder = tempfile::tempdir().unwrap();
    let host = load(folder.path()).host;
    let server: Arc<dyn HostOperations> = Arc::new(Nothing);
    let stack = sticks(5);
    let empty = [0; 4];
    // The world, the player, both items and no name.
    let start = [
        &text("minecraft:overworld"),
        &[9; 16][..],
        &stack,
        &empty,
        &[0],
    ]
    .concat();
    let data = [&start[..], &empty, &[0; 8]].concat();
    let asked = host.ask("pumpkin:anvil_working", data, |_| true, &server);
    assert!(asked.failed.is_empty());
    let value = asked.data.strip_prefix(start.as_slice()).unwrap();
    assert!(value.ends_with(&[0, 0, 0, 7, 0, 0, 0, 0]));
    assert!(value.windows(15).any(|part| part == b"minecraft:stick"));
}

#[test]
fn commands_and_hooks_get_replies() {
    let folder = tempfile::tempdir().unwrap();
    let host = load(folder.path()).host;
    let server: Arc<dyn HostOperations> = Arc::new(Nothing);
    // The form, the name, no entity, no world, the place and the argument.
    let command = |form: u8, argument: &[u8]| {
        let start = [&[0, 0, 0, form][..], &text("Ann"), &[0; 26]].concat();
        host.run_command("kit:lamp", &[&start, argument].concat(), &server)
    };
    let (reply, failed) = command(1, &5i64.to_be_bytes());
    let expected = [
        &[1, 0, 0, 0, 5, 1][..],
        &text(r#"{"text":"Here you are, Ann"}"#),
    ]
    .concat();
    assert_eq!((reply, failed.len()), (Some(expected), 0));
    let (reply, _) = command(0, &[]);
    assert_eq!(reply.unwrap()[..6], [0, 0, 0, 0, 0, 1]);

    let hook = |event: &str, more: &[u8]| {
        // The world, the place and the state.
        let start = [text(event), text("minecraft:overworld"), vec![0; 14]].concat();
        host.run_hook("kit:lamp", &[&start, more].concat(), &server)
    };
    // The player, the side, the place on it and the stack.
    let click = [&[9; 16][..], &text("Up"), &[0; 12], &sticks(5)].concat();
    let (reply, failed) = hook("use_item", &click);
    let reply = reply.unwrap();
    assert!(failed.is_empty() && reply[0] == 1);
    assert!(reply.windows(9).any(|part| part == b"count\0\0\0\x04"));
    // Nothing to say is not a failure.
    let (reply, failed) = hook("removed", &[]);
    assert_eq!((reply, failed.len()), (Some(Vec::new()), 0));
}

/// Answers that every block has the state 7, and keeps what it was asked.
#[derive(Default)]
struct Asked(Mutex<Vec<(u32, Vec<u8>)>>);

impl HostOperations for Asked {
    fn call(&self, operation: u32, request: &[u8], _: usize) -> Result<Vec<u8>, Status> {
        self.0.lock().unwrap().push((operation, request.to_vec()));
        Ok(match operation {
            65 => vec![0, 7],
            // One step moved something.
            98 => [&[1, 0, 0, 0, 1][..], &[1; 8]].concat(),
            // Nothing is saved.
            160 => vec![0],
            _ => Vec::new(),
        })
    }
}

#[test]
fn a_mod_asks_the_server() {
    let folder = tempfile::tempdir().unwrap();
    let host = load(folder.path()).host;
    let asked = Arc::new(Asked::default());
    let server: Arc<dyn HostOperations> = asked.clone();
    let world = text("minecraft:overworld");
    let place = [0, 0, 0, 1, 0, 0, 0, 64, 0, 0, 0, 2];
    // The form, the name, no entity, the world, where it was used, and the argument.
    let start = [&[0, 0, 0, 2][..], &text("Ann"), &[0, 1], &world, &[0; 24]].concat();
    let data = [&start[..], &place].concat();
    let (reply, failed) = host.run_command("kit:lamp", &data, &server);
    assert_eq!((reply, failed.len()), (Some(vec![1, 0, 0, 0, 7, 0]), 0));
    let saved = [&[0][..], &world, &text("clicks")].concat();
    let clicks = [&saved[..], &[1, 0, 0, 0, 0, 1], &text("Ann")].concat();
    let expected = [
        (65, [&world[..], &place].concat()),
        // In 3 ticks, and only once.
        (
            128,
            [&text("kit:later")[..], &[0, 0, 0, 3, 0, 0, 0, 0], &place].concat(),
        ),
        (160, saved),
        (161, clicks),
    ];
    assert_eq!(*asked.0.lock().unwrap(), expected);
}

#[test]
fn a_task_changes_the_world() {
    let folder = tempfile::tempdir().unwrap();
    let host = load(folder.path()).host;
    let asked = Arc::new(Asked::default());
    let server: Arc<dyn HostOperations> = asked.clone();
    let failed = host.run_task("kit", "kit:later", &[0; 12], &server);
    assert!(failed.is_empty());
    let middle = 0.5f64.to_be_bytes().repeat(3);
    let half = 0.5f32.to_be_bytes();
    let expected = [
        &text("minecraft:overworld")[..],
        &[0, 0, 0, 3],
        // The state of a block.
        &[&[0; 13][..], &[0, 9]].concat(),
        &[&[1][..], &text("bat"), &middle].concat(),
        // Green, six parts, music and fog, and nobody sees it.
        &[
            &[14][..],
            &text("moths"),
            &text(r#"{"text":"Moths"}"#),
            &half,
            &[3, 1, 6],
            &[0; 5],
        ]
        .concat(),
    ];
    assert_eq!(*asked.0.lock().unwrap(), [(96, expected.concat())]);
}

#[test]
fn a_task_moves_what_things_hold() {
    let folder = tempfile::tempdir().unwrap();
    let host = load(folder.path()).host;
    let asked = Arc::new(Asked::default());
    let server: Arc<dyn HostOperations> = asked.clone();
    let failed = host.run_task("kit", "kit:pump", &[0; 12], &server);
    assert!(failed.is_empty());
    let expected = [
        &[0, 0, 0, 2, 0][..],
        &text("minecraft:overworld"),
        // The place and the upper side, and then slot 4 of the first holder.
        &[&[0; 12][..], &[1, 2, 0, 0, 0, 0, 0, 0, 0, 0, 4]].concat(),
        // One step from any store of the second holder to nowhere.
        &[0, 0, 0, 1, 1, 0, 0, 0, 1, 0, 0, 0, 0],
        &text("pumpkin:fluid"),
        &text("minecraft:water"),
        &81_000u64.to_be_bytes(),
        // Exactly this much, and really.
        &[1, 1],
    ];
    assert_eq!(*asked.0.lock().unwrap(), [(98, expected.concat())]);
}
