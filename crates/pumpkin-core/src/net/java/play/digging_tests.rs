use std::sync::{Arc, Mutex, atomic::Ordering};

use pumpkin_data::{Block, dimension::Dimension};
use pumpkin_protocol::java::server::play::{SPlayerAction, Status};
use pumpkin_util::math::position::BlockPos;
use pumpkin_world::{chunk::ChunkData, world::BlockFlags};

use crate::entity::{ai::test_support, player::Player};
use crate::mods::questions::{
    MINING_SPEED,
    tests::{Answers, bytes},
};
use crate::mods::{Answer, Mods};
use crate::server::Server;

type TestResult = Result<(), Box<dyn std::error::Error>>;

/// Digs the block in two parts, and says whether it broke.
fn dig(server: &Server, player: &Arc<Player>, position: BlockPos, early: bool) -> bool {
    let world = player.world();
    world.set_block_state(
        &position,
        Block::DIRT.default_state.id,
        BlockFlags::NOTIFY_ALL,
    );
    let send = |status: Status| {
        let packet = SPlayerAction {
            status: (status as i32).into(),
            position,
            face: 1,
            sequence: 0.into(),
        };
        if let Some(client) = player.client.java() {
            client.handle_player_action(player, &packet, server);
        }
    };
    let wait = |ticks| player.tick_counter.fetch_add(ticks, Ordering::Relaxed);
    let broken = || world.get_block(&position) == &Block::AIR;

    send(Status::StartedDigging);
    wait(3);
    send(Status::CancelledDigging);
    wait(if early { 1 } else { 40 });
    send(Status::FinishedDigging);
    if early {
        // The server is behind the client, and breaks the block a little later.
        if broken() {
            return false;
        }
        wait(40);
        player.tick_delayed_destroy();
    }
    broken()
}

async fn two_players_dig(mods: Option<Arc<dyn Mods>>) -> TestResult {
    let folder = tempfile::tempdir()?;
    let server = match mods {
        Some(mods) => test_support::server_with_mods(&folder, mods).await?,
        None => test_support::server(&folder).await?,
    };
    let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
    let place = BlockPos::new(8, 64, 8);
    let chunk = ChunkData::empty_sync(0, 0);
    world
        .level
        .loaded_chunks
        .insert(place.chunk_position(), chunk);
    let (first, _peer) = test_support::java_sound_recipient(&server, &world, "First")?;
    let (second, _other_peer) = test_support::java_sound_recipient(&server, &world, "Second")?;
    let lost = |player: &Arc<Player>, position: BlockPos| {
        player.living_entity.entity.set_pos(place.to_centered_f64());
        player
            .living_entity
            .entity
            .on_ground
            .store(true, Ordering::Relaxed);
        player.set_client_loaded(true);
        let rounds = 0..200;
        rounds
            .filter(|round| !dig(&server, player, position, round % 2 == 0))
            .count()
    };
    let lost = std::thread::scope(|scope| {
        let other = scope.spawn(|| lost(&second, place.east()));
        (lost(&first, place.west()), other.join().ok())
    });
    assert_eq!(lost, (0, Some(0)));
    server.shutdown().await;
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn no_break_is_lost_when_two_players_go_on_digging() -> TestResult {
    two_players_dig(None).await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn no_break_is_lost_while_a_mod_decides_the_speed() -> TestResult {
    let mods = Answers {
        answers: vec![(MINING_SPEED, Answer::Usual, bytes(&1.5f32))],
        news: Mutex::default(),
    };
    two_players_dig(Some(Arc::new(mods))).await
}
