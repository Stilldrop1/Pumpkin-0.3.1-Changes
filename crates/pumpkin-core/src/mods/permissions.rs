//! Asks the owner of the server what mods may do, and remembers it for exactly these files.
use crate::plugin::cache::PermissionCacheEntry;
use colored::Colorize;
use std::collections::BTreeSet;
use std::path::Path;
use std::{fs, io};
use tracing::warn;

/// A permission that was not decided yet, and whether the mod does not run without it.
pub type Wanted<'a> = (&'a str, bool);

fn describe(permission: &str) -> &str {
    match permission {
        "pumpkin:change_world" => "change blocks, play sounds and place features",
        "pumpkin:change_entities" => "add, move and hurt entities",
        "pumpkin:change_players" => "change players and show them screens and texts",
        "pumpkin:hold_areas" => "keep chunks loaded",
        "pumpkin:explode" => "make explosions",
        "pumpkin:run_commands" => "run commands like a data pack function",
        _ => "do something this server does not know",
    }
}

/// Asks in the console, one permission after the other.
///
/// There are fewer answers than questions if nobody can answer there.
#[must_use]
pub fn ask(id: &str, version: &str, wanted: &[Wanted<'_>]) -> Vec<bool> {
    let logger = crate::LOGGER_IMPL.get().and_then(Option::as_ref);
    let taken = logger.and_then(|(wrapper, ..)| Some((wrapper, wrapper.take_readline()?)));
    let Some((wrapper, mut console)) = taken else {
        warn!("Nobody can be asked what the mod {id} may do. Allow it in [mods.permissions]");
        return Vec::new();
    };
    let mut answers = Vec::new();
    for (permission, needed) in wanted {
        let note = if *needed { ", which it needs" } else { "" };
        let question = format!(
            "May the mod {} {version} {} ({permission}{note})? [y/N]: ",
            id.cyan(),
            describe(permission).bold()
        );
        let Ok(answer) = console.readline(&question) else {
            break;
        };
        let answer = answer.trim().to_lowercase();
        answers.push(matches!(answer.as_str(), "y" | "yes"));
    }
    wrapper.return_readline(console);
    answers
}

/// What a mod with this checksum may do of what it `wanted`.
///
/// `ask` is only used for what was not decided for the same files before. Without a permission that
/// it needs, a mod does not run, so a no to that is not remembered.
pub fn decide(
    folder: &Path,
    checksum: &[u8; 32],
    wanted: &[Wanted<'_>],
    ask: impl FnOnce(&[Wanted<'_>]) -> Vec<bool>,
) -> BTreeSet<String> {
    let digits = checksum.iter().map(|byte| format!("{byte:02x}"));
    let name = digits.collect::<String>();
    let path = PermissionCacheEntry::path(folder, &name);
    let mut known = read(&path).unwrap_or_else(|error| {
        warn!("{} can not be read: {error}", path.display());
        PermissionCacheEntry::default()
    });
    let open: Vec<_> = wanted
        .iter()
        .filter(|(permission, _)| !known.decided(permission))
        .copied()
        .collect();
    if !open.is_empty() {
        let answers = ask(&open);
        for ((permission, needed), yes) in open.into_iter().zip(answers) {
            if yes {
                known.granted.push(permission.to_owned());
            } else if !needed {
                known.denied.push(permission.to_owned());
            }
        }
        known.load = true;
        if let Err(error) = write(&path, &known) {
            warn!("{} can not be written: {error}", path.display());
        }
    }
    let granted = wanted.iter().map(|(permission, _)| *permission);
    let granted = granted.filter(|permission| known.is_granted(permission));
    granted.map(str::to_owned).collect()
}

fn read(path: &Path) -> io::Result<PermissionCacheEntry> {
    match fs::read(path) {
        Ok(json) => Ok(serde_json::from_slice(&json)?),
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            Ok(PermissionCacheEntry::default())
        }
        Err(error) => Err(error),
    }
}

fn write(path: &Path, known: &PermissionCacheEntry) -> io::Result<()> {
    if let Some(folder) = path.parent() {
        fs::create_dir_all(folder)?;
    }
    let new = path.with_extension("new");
    fs::write(&new, serde_json::to_vec_pretty(known)?)?;
    fs::rename(new, path)
}

#[cfg(test)]
mod tests {
    use super::decide;

    #[test]
    fn answers_count_for_the_same_files() {
        let folder = tempfile::tempdir().unwrap();
        let wanted = [("a:needed", true), ("a:extra", false), ("a:more", false)];
        let run = |checksum: u8, answers: &[bool], questions: usize| {
            let mut asked = 0;
            let granted = decide(folder.path(), &[checksum; 32], &wanted, |open| {
                asked = open.len();
                answers.to_vec()
            });
            assert_eq!(asked, questions);
            granted.into_iter().collect::<Vec<_>>()
        };
        // Nobody answers, then there is a no to what the mod needs.
        assert!(run(1, &[], 3).is_empty());
        assert_eq!(run(1, &[false, true, false], 3), ["a:extra"]);
        assert_eq!(run(1, &[true], 1), ["a:extra", "a:needed"]);
        assert_eq!(run(1, &[], 0), ["a:extra", "a:needed"]);
        // A changed file has another checksum.
        assert!(run(2, &[], 3).is_empty());
    }
}
