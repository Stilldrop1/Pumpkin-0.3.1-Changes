//! A save that fails or stops in the middle never leaves a file that can't be read.
use std::io::{Error, ErrorKind, Write};
use std::path::Path;
use std::sync::Arc;

use pumpkin_data::dimension::Dimension;
use pumpkin_nbt::nbt_compress::read_gzip_compound_tag;
use pumpkin_util::math::{position::BlockPos, vector3::Vector3};
use pumpkin_world::chunk::io::replace_file;

use super::Server;
use crate::block::entities::structure_block::save_structure_from_world;
use crate::command::CommandSender;
use crate::entity::ai::test_support::server;

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

const HOUSE: &str = "generated/kit/structure/house.nbt";

fn run(server: &Arc<Server>, command: &str) {
    let source = CommandSender::Console.into_source(server);
    let dispatcher = server.command_dispatcher.load();
    assert!(
        dispatcher.run_command(&source, command).is_some(),
        "{command}"
    );
}

fn save_house(server: &Arc<Server>, author: &str) -> bool {
    let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
    let (place, size) = (BlockPos::new(0, 64, 0), Vector3::new(2, 2, 2));
    save_structure_from_world(&world, "kit:house", place, size, author, true, &[])
}

/// Changes a score, the time, a map and a structure.
fn change(server: &Arc<Server>, round: i32) {
    run(
        server,
        &format!("scoreboard players set someone rounds {round}"),
    );
    run(server, &format!("time set {round}"));
    let maps = &server.map_manager;
    let _ = maps.create_map(1, Dimension::OVERWORLD, round, 0, 0);
    save_house(server, &round.to_string());
}

fn copy(from: &Path, to: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(to)?;
    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        let name = entry.file_name();
        if entry.file_type()?.is_dir() {
            copy(&entry.path(), &to.join(name))?;
        } else if name != "session.lock" {
            let copied = std::fs::copy(entry.path(), to.join(&name));
            // A new file can get its real name while this runs.
            if !name.to_string_lossy().ends_with(".tmp") {
                copied?;
            }
        }
    }
    Ok(())
}

/// The score, the time and the place of the map in a server that starts in this folder.
async fn read(folder: &tempfile::TempDir) -> TestResult<[i64; 3]> {
    let server = server(folder).await?;
    let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
    let score = {
        let board = world.scoreboard.lock().map_err(|_| "scoreboard")?;
        board
            .get_score_value("someone", "rounds")
            .ok_or("no score")?
    };
    let time = world.level_time.lock().map_err(|_| "time")?.time_of_day;
    let map = server.map_manager.get_map(1).ok_or("no map")?;
    let place = map.lock().map_err(|_| "map")?.center_x;
    let house = std::fs::File::open(folder.path().join(HOUSE))?;
    read_gzip_compound_tag(house)?;
    server.shutdown().await;
    Ok([score.into(), time, place.into()])
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_full_disk_keeps_the_old_files() -> TestResult {
    let folder = tempfile::tempdir()?;
    let file = folder.path().join("some.dat");
    replace_file(&file, true, |file| file.write_all(b"old"))?;
    let full = replace_file(&file, true, |file| {
        file.write_all(b"ne")?;
        Err(Error::from(ErrorKind::StorageFull))
    });
    assert_eq!(
        full.map_err(|error| error.kind()),
        Err(ErrorKind::StorageFull)
    );
    assert_eq!(std::fs::read(&file)?, b"old");
    assert_eq!(std::fs::read_dir(folder.path())?.count(), 1);

    // Folders with the names of the new files keep the server from writing those.
    let world = tempfile::tempdir()?;
    let first = server(&world).await?;
    run(&first, "scoreboard objectives add rounds dummy");
    change(&first, 1);
    first.save_all_to_disk().await?;
    let house = std::fs::read(world.path().join(HOUSE))?;
    let blocked = [
        world.path().join(HOUSE).with_extension("tmp"),
        world.path().join("data/minecraft/scoreboard.dat.tmp"),
    ];
    for name in &blocked {
        std::fs::create_dir(name)?;
    }
    assert!(!save_house(&first, "2"));
    assert_eq!(std::fs::read(world.path().join(HOUSE))?, house);
    run(&first, "scoreboard players set someone rounds 2");
    assert!(first.save_all_to_disk().await.is_err());
    let left = tempfile::tempdir()?;
    copy(world.path(), left.path())?;
    assert_eq!(read(&left).await?[0], 1);

    // It is saved as soon as there is room again.
    for name in &blocked {
        std::fs::remove_dir(name)?;
    }
    first.save_all_to_disk().await?;
    first.shutdown().await;
    assert_eq!(read(&world).await?[0], 2);
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_stop_at_any_moment_of_a_save_leaves_files_that_can_be_read() -> TestResult {
    let folder = tempfile::tempdir()?;
    let first = server(&folder).await?;
    run(&first, "scoreboard objectives add rounds dummy");
    change(&first, 1);
    first.save_all_to_disk().await?;

    // Copies the folder again and again while the server saves.
    let from = folder.path().to_owned();
    let copies = tokio::task::spawn_blocking(move || -> std::io::Result<_> {
        let mut copies = Vec::new();
        for _ in 0..200 {
            let left = tempfile::tempdir()?;
            if copy(&from, left.path()).is_ok() {
                copies.push(left);
            }
            if copies.len() == 8 {
                break;
            }
        }
        Ok(copies)
    });
    let mut round = 1;
    while !copies.is_finished() {
        round += 1;
        change(&first, round);
        // While a file is being copied it may refuse to be replaced, which is also a failed save.
        let _ = first.save_all_to_disk().await;
    }
    let copies = copies.await??;
    assert!(copies.len() == 8 && round > 2, "{} {round}", copies.len());
    change(&first, round);
    first.save_all_to_disk().await?;
    first.shutdown().await;
    for left in &copies {
        // What a stop leaves behind of the file that was being written.
        let data = left.path().join("data/minecraft");
        let board = std::fs::read(data.join("scoreboard.dat"))?;
        std::fs::write(data.join("scoreboard.dat.tmp"), &board[..board.len() / 2])?;
        for value in read(left).await? {
            assert!(
                (1..=i64::from(round)).contains(&value),
                "{value} of {round}"
            );
        }
    }
    let last = i64::from(round);
    assert_eq!(read(&folder).await?, [last; 3]);
    Ok(())
}
