//! Spawn points that packs propose for new worlds, in `data/<namespace>/pumpkin/initial_spawn.json`.
pub use pumpkin_util::math::position::BlockPos;
use std::collections::BTreeMap;
use std::path::PathBuf;
use tracing::{error, info};

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    position: [i32; 3],
}

/// Finds what the packs in these folders propose. The one that is loaded later wins.
fn find(packs: &[PathBuf]) -> BTreeMap<String, BlockPos> {
    let mut found = BTreeMap::new();
    for pack in packs {
        let Ok(namespaces) = std::fs::read_dir(pack.join("data")) else {
            continue;
        };
        for namespace in namespaces.flatten() {
            let path = namespace.path().join("pumpkin/initial_spawn.json");
            if !path.is_file() {
                continue;
            }
            let file = super::read_json_file(&path)
                .map_err(|error| error.to_string())
                .and_then(|text| {
                    serde_json::from_str::<File>(&text).map_err(|error| error.to_string())
                });
            match file {
                Ok(File { position }) => {
                    let name = namespace.file_name().to_string_lossy().into_owned();
                    found.insert(name, BlockPos::new(position[0], position[1], position[2]));
                }
                Err(error) => error!("Failed to read {}: {error}", path.display()),
            }
        }
    }
    found
}

/// The spawn point that the owner of the server accepted, if there is one inside the world.
pub fn accepted(packs: &[PathBuf], from: &str, heights: std::ops::Range<i32>) -> Option<BlockPos> {
    let mut found = find(packs);
    if from.is_empty() {
        for (name, pos) in found {
            info!(
                "'{name}' proposes {pos} as the spawn point of new worlds. Set initial_spawn_from to use it"
            );
        }
        return None;
    }
    let Some(pos) = found.remove(from) else {
        error!("'{from}' in initial_spawn_from proposes no spawn point, so the usual one is used");
        return None;
    };
    if !heights.contains(&pos.0.y) || pos.0.x.abs().max(pos.0.z.abs()) >= 29_999_984 {
        error!(
            "The spawn point {pos} of '{from}' is outside of the world, so the usual one is used"
        );
        return None;
    }
    Some(pos)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_owner_accepts_a_spawn_point() -> std::io::Result<()> {
        let folder = tempfile::tempdir()?;
        for (name, json) in [
            ("lamps", r#"{"position": [100, 70, -20]}"#),
            ("high", r#"{"position": [0, 900, 0]}"#),
            ("broken", r#"{"position": "here"}"#),
        ] {
            let path = folder.path().join("data").join(name).join("pumpkin");
            std::fs::create_dir_all(&path)?;
            std::fs::write(path.join("initial_spawn.json"), json)?;
        }
        let packs = [folder.path().to_owned()];
        let accepted = |from: &str| accepted(&packs, from, -64..320);
        assert_eq!(accepted("lamps"), Some(BlockPos::new(100, 70, -20)));
        for from in ["", "high", "broken", "other"] {
            assert_eq!(accepted(from), None, "{from}");
        }
        Ok(())
    }
}
