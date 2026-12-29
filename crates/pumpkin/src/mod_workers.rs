//! Code of mods that changes chunks while they are made.
//!
//! A mod puts a file like `data/lamps/worldgen_worker/caves.json` next to `caves.wasm`. The code
//! is built with `pumpkin-worldgen-api`, like the workers of plugins. It runs on the threads that
//! make chunks, with a limit for its time and memory, and can not ask the server anything. If it
//! fails, the chunks are made without it from then on.
use pumpkin_core::mods::ModPack;
use pumpkin_data::dimension::Dimension;
use pumpkin_wasm_host::structure_step::StructureStep;
use pumpkin_wasm_host::worldgen_worker::SyncWasmWorldgen;
use pumpkin_world::generation::generator::{OverlayPhases, WorldgenOverlay};
use pumpkin_world::generation::structure::template::own_step::register_own_processor;
use serde::Deserialize;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct WorkerForm {
    /// Such as `minecraft:overworld`.
    dimension: String,
    /// When it runs, after the usual code for this: `biomes`, `noise`, `surface`, `carvers` or
    /// `features`.
    phases: Vec<Phase>,
    /// Workers with a lower number run first.
    #[serde(default)]
    priority: i32,
    /// The code gets this text when it starts.
    #[serde(default)]
    config: String,
}

#[derive(Clone, Copy, Deserialize, PartialEq)]
#[serde(rename_all = "snake_case")]
enum Phase {
    Biomes,
    Noise,
    Surface,
    Carvers,
    Features,
}

/// The workers of all mods for a world.
pub fn load(packs: &[ModPack], dimension: &Dimension, seed: u64) -> Vec<WorldgenOverlay> {
    let mut workers = Vec::new();
    for pack in packs {
        for file in files(&pack.root, "worldgen_worker", "json") {
            match worker(pack, &file, dimension, seed) {
                Ok(worker) => workers.extend(worker),
                Err(error) => {
                    tracing::error!("Mod {}: {} is left out: {error}", pack.id, file.display());
                }
            }
        }
    }
    workers.sort_by_key(|worker| worker.priority);
    workers
}

/// Lets structures use steps like `data/lamps/worldgen/processor_code/glow.wasm`.
pub fn publish_steps<'a>(roots: impl Iterator<Item = &'a Path>) {
    for file in roots.flat_map(|root| files(root, "worldgen/processor_code", "wasm")) {
        let space = file.ancestors().nth(3).and_then(Path::file_name);
        let (Some(space), Some(name)) = (space, file.file_stem()) else {
            continue;
        };
        let name = format!("{}:{}", space.display(), name.display());
        let code = fs::read(&file).map_err(|error| error.to_string());
        let step = code.and_then(|code| {
            StructureStep::new(name.clone(), &code).map_err(|error| format!("{error:#}"))
        });
        match step {
            Ok(step) => register_own_processor(&name, Arc::new(step)),
            Err(error) => tracing::error!("The structure step {name} is left out: {error}"),
        }
    }
}

pub fn files(root: &Path, kind: &str, end: &str) -> Vec<PathBuf> {
    let list = |folder: PathBuf| fs::read_dir(folder).into_iter().flatten().flatten();
    let spaces = list(root.join("data"));
    let files = spaces.flat_map(|space| list(space.path().join(kind)));
    let files = files.map(|file| file.path());
    let mut files: Vec<_> = files
        .filter(|file| file.extension().is_some_and(|found| found == end))
        .collect();
    files.sort();
    files
}

fn worker(
    pack: &ModPack,
    file: &Path,
    dimension: &Dimension,
    seed: u64,
) -> Result<Option<WorldgenOverlay>, String> {
    let read = |file: &Path| fs::read(file).map_err(|error| error.to_string());
    let form: WorkerForm =
        serde_json::from_slice(&read(file)?).map_err(|error| error.to_string())?;
    if form.dimension != dimension.minecraft_name {
        return Ok(None);
    }
    let code = read(&file.with_extension("wasm"))?;
    let config = form.config.into_bytes();
    let worker = SyncWasmWorldgen::new(&code, dimension.clone(), seed, config, None);
    let runs = |phase| form.phases.contains(&phase);
    Ok(Some(WorldgenOverlay {
        id: 0,
        priority: form.priority,
        owner: Some(pack.id.as_str().into()),
        generator: Arc::new(worker.map_err(|error| format!("{error:#}"))?),
        phases: OverlayPhases {
            biomes: runs(Phase::Biomes),
            noise: runs(Phase::Noise),
            surface: runs(Phase::Surface),
            carvers: runs(Phase::Carvers),
            features: runs(Phase::Features),
        },
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use pumpkin_data::Block;
    use pumpkin_world::ProtoChunk;
    use pumpkin_world::generation::generator::WorldGenerator;

    /// Puts state 1, which is stone, at 0 64 0 in every phase.
    const CODE: &[u8] = &[
        0, 0x61, 0x73, 0x6D, 1, 0, 0, 0, // the types of the functions
        1, 12, 2, 0x60, 4, 0x7F, 0x7F, 0x7F, 0x7F, 0, 0x60, 1, 0x7F, 0, // what it uses
        2, 30, 1, 7, b'p', b'u', b'm', b'p', b'k', b'i', b'n', 18, b's', b'e', b't', b'_', b'b',
        b'l', b'o', b'c', b'k', b'_', b's', b't', b'a', b't', b'e', b'_', b'i', b'd', 0, 0,
        // its function and its memory
        3, 2, 1, 1, 5, 3, 1, 0, 1, // what it offers
        7, 30, 2, 6, b'm', b'e', b'm', b'o', b'r', b'y', 2, 0, 17, b'w', b'g', b'_', b'g', b'e',
        b'n', b'e', b'r', b'a', b't', b'e', b'_', b'p', b'h', b'a', b's', b'e', 0, 1,
        // the code
        10, 15, 1, 13, 0, 0x41, 0, 0x41, 0xC0, 0, 0x41, 0, 0x41, 1, 0x10, 0, 0x0B,
    ];

    #[test]
    fn mods_have_workers_for_their_world() -> Result<(), Box<dyn std::error::Error>> {
        let root = tempfile::tempdir()?;
        let folder = root.path().join("data/lamps/worldgen_worker");
        fs::create_dir_all(&folder)?;
        let form = r#"{"dimension": "minecraft:overworld", "phases": ["noise"]}"#;
        for (name, code) in [("broken", b"no code".as_slice()), ("stone", CODE)] {
            fs::write(folder.join(name).with_extension("json"), form)?;
            fs::write(folder.join(name).with_extension("wasm"), code)?;
        }
        let packs = [ModPack {
            id: "lamps".to_owned(),
            root: root.path().to_owned(),
        }];
        assert!(load(&packs, &Dimension::THE_END, 0).is_empty());
        let workers = load(&packs, &Dimension::OVERWORLD, 0);
        let [worker] = workers.as_slice() else {
            return Err("there is not exactly one worker".into());
        };
        assert!(worker.phases.noise && !worker.phases.features);
        let generator = WorldGenerator::Custom(worker.generator.clone());
        let mut chunk = ProtoChunk::new(0, 0, &generator);
        worker.generator.step_to_noise(&mut chunk);
        let height = 64 - i32::from(chunk.bottom_y());
        let stone = Block::STONE.default_state.id;
        assert_eq!(chunk.get_block_state_raw(0, height, 0), stone);
        Ok(())
    }
}
