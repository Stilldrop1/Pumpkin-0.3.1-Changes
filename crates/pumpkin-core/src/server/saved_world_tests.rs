//! What the server takes from a world that was made elsewhere.
use std::time::Duration;

use pumpkin_data::dimension::Dimension;
use pumpkin_nbt::compound::NbtCompound;
use pumpkin_protocol::java::server::play::SClientCommand;
use pumpkin_util::math::vector2::Vector2;
use pumpkin_util::{Difficulty, GameMode, world_seed::Seed};
use pumpkin_world::chunk::ChunkData;
use pumpkin_world::world_info::{LevelData, WorldInfoWriter, anvil::AnvilLevelInfo};

use crate::command::{CapturedOutput, CommandSender};
use crate::entity::EntityBase;
use crate::entity::ai::test_support::{java_sound_recipient, server, server_with_nether};

type TestResult = Result<(), Box<dyn std::error::Error>>;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_negative_seed_is_shown_as_it_is() -> TestResult {
    let folder = tempfile::tempdir()?;
    let info = LevelData::default(Seed((-42i64).cast_unsigned()));
    AnvilLevelInfo.write_world_info(&info, folder.path())?;
    let server = server(&folder).await?;
    let output = CapturedOutput::new(CommandSender::Console, true);
    let source = CommandSender::Captured(output.clone()).into_source(&server);
    let dispatcher = server.command_dispatcher.load();
    assert_eq!(dispatcher.run_command(&source, "seed"), Some(-42));
    let shown = output.take_messages();
    assert!(
        shown
            .iter()
            .any(|text| text.clone().get_text().contains("-42"))
    );
    server.shutdown().await;
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_hardcore_world_stays_hardcore() -> TestResult {
    let folder = tempfile::tempdir()?;
    let mut info = LevelData::default(Seed(1));
    info.enable_hardcore();
    AnvilLevelInfo.write_world_info(&info, folder.path())?;
    // The settings of this server say nothing about it.
    let server = server(&folder).await?;
    assert!(!server.basic_config.hardcore && server.is_hardcore());
    server.set_difficulty(Difficulty::Easy, true);
    assert_eq!(server.level_info.load().difficulty, Difficulty::Hard);

    let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
    let (player, _peer) = java_sound_recipient(&server, &world, "Brave")?;
    player.gamemode.store(GameMode::Survival);
    player.living_entity.health.store(0.0);
    let client = player.client.java().ok_or("client")?;
    let respawn = SClientCommand {
        action_id: SClientCommand::PERFORM_RESPAWN.into(),
    };
    client.handle_client_status(&player, &respawn);
    let respawned = async {
        while player.gamemode.load() != GameMode::Spectator {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    };
    tokio::time::timeout(Duration::from_secs(20), respawned).await?;
    server.shutdown().await;
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn players_come_back_to_a_spawn_in_another_dimension() -> TestResult {
    let folder = tempfile::tempdir()?;
    let mut info = LevelData::default(Seed(1));
    info.spawn_dimension = Dimension::THE_NETHER.minecraft_name.to_owned();
    (info.spawn_x, info.spawn_y, info.spawn_z) = (8, 80, 8);
    AnvilLevelInfo.write_world_info(&info, folder.path())?;
    // Again after a restart.
    for _ in 0..2 {
        let server = server_with_nether(&folder, None).await?;
        let nether = server.find_respawn_dimension();
        assert_eq!(nether.dimension, Dimension::THE_NETHER);
        let chunk = ChunkData::empty_sync(0, 0);
        let chunks = &nether.level.loaded_chunks;
        chunks.insert(Vector2::new(0, 0), chunk);
        let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
        let (player, _peer) = java_sound_recipient(&server, &world, "Lost")?;
        player.living_entity.health.store(0.0);
        world.respawn_player(&player, false).await;
        assert_eq!(player.world().dimension, Dimension::THE_NETHER);
        let place = player.position();
        assert_eq!((place.x, place.z), (8.5, 8.5));

        let mut saved = NbtCompound::new();
        player.write_custom_nbt(&mut saved);
        let dimension = saved.get_string("Dimension");
        assert_eq!(dimension, Some(Dimension::THE_NETHER.minecraft_name));
        server.shutdown().await;
    }
    Ok(())
}
