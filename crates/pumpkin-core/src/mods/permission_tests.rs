use super::Answer;
use super::questions::{PERMISSION, tests::Answers};
use crate::entity::ai::test_support::{java_sound_recipient, server_with_mods};
use crate::mods::fields::Value;
use pumpkin_data::dimension::Dimension;
use std::sync::{Arc, Mutex, atomic::Ordering};

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_mod_decides_about_permissions() -> Result<(), Box<dyn std::error::Error>> {
    let node = "minecraft:command.give";
    for (answer, expected) in [(Answer::Yes, true), (Answer::Usual, false)] {
        let mut value = Vec::new();
        Value::write(&false, &mut value);
        let mods = Arc::new(Answers {
            answers: vec![(PERMISSION, answer, value)],
            news: Mutex::default(),
        });
        let folder = tempfile::tempdir()?;
        let server = server_with_mods(&folder, mods).await?;
        let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
        let (player, _peer) = java_sound_recipient(&server, &world, "visitor")?;
        assert_eq!(player.has_permission(&server, node), expected);
        // The kept answer is the same, and so is a new one.
        assert_eq!(player.has_permission(&server, node), expected);
        player.tick_counter.fetch_add(20, Ordering::Relaxed);
        assert_eq!(player.has_permission(&server, node), expected);
        server.shutdown().await;
    }
    Ok(())
}
