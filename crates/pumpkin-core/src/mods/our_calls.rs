//! Finds the calls of mods that an update of the game code lost.
//!
//! `our_calls.txt` lists how often each file of the game uses something for mods. After a change that
//! removes one on purpose, run the test with `UPDATE_CALLS=1` to write the list again.
use super::questions::ALL_NAMES;
use std::collections::BTreeMap;
use std::path::Path;
use std::{fs, io};

const LIST: &str = "src/mods/our_calls.txt";

/// What a line uses, such as `questions::ask` or `MINING_SPEED`.
fn uses(line: &str) -> impl Iterator<Item = String> {
    let other = |c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == ':');
    line.split(other).filter_map(|word| {
        let parts: Vec<&str> = word.split("::").collect();
        let last = parts.last()?;
        if ALL_NAMES.contains(last) {
            return Some((*last).to_owned());
        }
        let ours = |part: &&str| {
            part.starts_with("mod_") || ["questions", "hooks", "data_maps", "stores"].contains(part)
        };
        let at = parts.iter().position(ours)?;
        let used = parts.get(at + 1).filter(|used| !used.is_empty())?;
        Some(format!("{}::{used}", parts[at]))
    })
}

fn count(folder: &Path, root: &Path, found: &mut BTreeMap<String, usize>) -> io::Result<()> {
    for entry in fs::read_dir(folder)? {
        let path = entry?.path();
        let file = path.strip_prefix(root).unwrap_or(&path);
        let file = file.to_string_lossy().replace('\\', "/");
        // Files that are only about mods are not touched by an update, and the names are no calls.
        let only_ours = file.ends_with("/mods/questions.rs")
            || file.contains("/mod_")
            || file.contains("pumpkin-mod-");
        if only_ours || file.ends_with("/generated") || file.ends_with("/tests") {
            continue;
        }
        if path.is_dir() {
            count(&path, root, found)?;
        } else if path.extension().is_some_and(|end| end == "rs") {
            let text = fs::read_to_string(&path)?;
            let code = text.lines().map(str::trim_start);
            let code = code.filter(|line| !line.starts_with("//") && !line.starts_with("use "));
            for used in code.flat_map(uses) {
                *found.entry(format!("{file} {used}")).or_default() += 1;
            }
        }
    }
    Ok(())
}

#[test]
#[cfg_attr(target_os = "android", ignore = "the emulator has no source tree")]
fn no_call_was_lost() -> io::Result<()> {
    let own = Path::new(env!("CARGO_MANIFEST_DIR"));
    let crates = own.parent().ok_or(io::ErrorKind::NotFound)?;
    let mut found = BTreeMap::new();
    for entry in fs::read_dir(crates)? {
        let source = entry?.path().join("src");
        if source.is_dir() {
            count(&source, crates, &mut found)?;
        }
    }
    let list = own.join(LIST);
    if std::env::var_os("UPDATE_CALLS").is_some() {
        let lines: Vec<String> = found
            .iter()
            .map(|(what, times)| format!("{times} {what}\n"))
            .collect();
        return fs::write(list, lines.concat());
    }
    let text = fs::read_to_string(list)?;
    let lost: Vec<&str> = text
        .lines()
        .filter(|line| {
            let Some((times, what)) = line.split_once(' ') else {
                return true;
            };
            times.parse().ok() > found.get(what).copied()
        })
        .collect();
    assert!(lost.is_empty(), "these are missing now: {lost:#?}");
    for name in ALL_NAMES {
        let end = format!(" {name}");
        let asked = found.keys().any(|what| what.ends_with(&end));
        assert!(asked, "nothing asks {name}");
    }
    Ok(())
}
