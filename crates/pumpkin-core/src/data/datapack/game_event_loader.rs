//! Game events from the folder `game_event` of data packs.
use pumpkin_data::game_event::GameEvent;
use pumpkin_data::own_game_events::OwnGameEvent;
use serde::Deserialize;
use std::collections::BTreeMap;
use std::path::Path;

const fn usual_radius() -> i32 {
    16
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Definition {
    /// The vanilla event that decides who hears it, such as `step`.
    like: String,
    /// The strength of the signal of a sculk sensor, from 1 to 15.
    vibration_frequency: u8,
    #[serde(default = "usual_radius")]
    notification_radius: i32,
}

pub(super) fn load(namespace: &str, folder: &Path, files: &mut BTreeMap<String, String>) {
    for entry in walkdir(folder) {
        let Ok(path) = entry.strip_prefix(folder) else {
            continue;
        };
        let path = path.with_extension("").to_string_lossy().replace('\\', "/");
        match super::read_json_file(&entry) {
            Ok(file) => {
                files.insert(format!("{namespace}:{path}"), file);
            }
            Err(error) => tracing::warn!("Could not read {}: {error}", entry.display()),
        }
    }
}

/// The JSON files in a folder and those below it.
fn walkdir(folder: &Path) -> Vec<std::path::PathBuf> {
    let mut found = Vec::new();
    let mut folders = vec![folder.to_owned()];
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
            let path = entry.path();
            if path.is_dir() {
                folders.push(path);
            } else if path.extension().is_some_and(|end| end == "json") {
                found.push(path);
            }
        }
    }
    found
}

/// Reads the files. Those with mistakes are left out with a warning.
pub(super) fn read(files: BTreeMap<String, String>) -> Vec<OwnGameEvent> {
    let read = files.into_iter().filter_map(|(name, file)| {
        let event = read_one(&name, &file);
        event
            .inspect_err(|error| tracing::warn!("The game event {name} is left out: {error}"))
            .ok()
    });
    read.collect()
}

fn read_one(name: &str, file: &str) -> Result<OwnGameEvent, String> {
    if name.starts_with("minecraft:") {
        return Err("those of vanilla can not be replaced".to_owned());
    }
    let own: Definition = serde_json::from_str(file).map_err(|error| error.to_string())?;
    let like = GameEvent::from_name(&own.like).filter(|like| like.id().is_some());
    let like = like.ok_or_else(|| format!("vanilla has no game event {}", own.like))?;
    if !(1..=15).contains(&own.vibration_frequency) || !(1..=64).contains(&own.notification_radius)
    {
        return Err("the frequency goes up to 15 and the radius to 64".to_owned());
    }
    Ok(OwnGameEvent {
        name: Box::leak(name.to_owned().into_boxed_str()),
        like,
        radius: own.notification_radius,
        frequency: own.vibration_frequency,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::game_event::{GameEventContext, vibration};
    use pumpkin_data::tag;

    #[test]
    fn a_game_event_of_a_pack_is_heard_like_its_example() {
        let folder = tempfile::tempdir().unwrap();
        let write = |name: &str, file: &str| {
            std::fs::write(folder.path().join(name), file).unwrap();
        };
        write("gong.json", r#"{"like": "step", "vibration_frequency": 7}"#);
        write(
            "loud.json",
            r#"{"like": "step", "vibration_frequency": 16}"#,
        );
        write("odd.json", r#"{"like": "yodel", "vibration_frequency": 3}"#);
        let mut files = BTreeMap::new();
        load("bells", folder.path(), &mut files);
        assert_eq!(files.len(), 3);
        let events = read(files);
        assert_eq!(events.len(), 1);
        pumpkin_data::own_game_events::publish(events);

        let gong = GameEvent::from_name("bells:gong").unwrap();
        assert_eq!(
            (gong.name(), gong.notification_radius()),
            ("bells:gong", 16)
        );
        assert_eq!(vibration::frequency(gong), 7);
        let heard = |tag| {
            let context = GameEventContext::new(None, None);
            vibration::is_valid_vibration(gong, &context, tag, false)
        };
        assert!(heard(&tag::GameEvent::MINECRAFT_VIBRATIONS));
        assert!(!heard(&tag::GameEvent::MINECRAFT_SHRIEKER_CAN_LISTEN));
        assert!(GameEvent::from_name("bells:loud").is_none());
    }
}
