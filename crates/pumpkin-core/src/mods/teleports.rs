//! Tells mods where a teleport ended.
use super::questions;
use crate::entity::EntityBase;
use crate::entity::player::Player;

/// The client of the player is at the new place.
pub fn ended(player: &Player) {
    let place = player.get_entity().pos.load();
    questions::tell(&player.world(), questions::TELEPORTED, |call| {
        call.with(&player.gameprofile.id).with(&place)
    });
}

#[cfg(test)]
mod tests {
    use super::questions;
    use crate::entity::ai::test_support::{java_sound_recipient, server_with_mods};
    use crate::mods::questions::tests::Answers;
    use pumpkin_data::dimension::Dimension;
    use pumpkin_protocol::java::server::play::SConfirmTeleport;
    use pumpkin_util::math::vector3::Vector3;
    use std::sync::{Arc, Mutex, atomic::Ordering};

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn mods_hear_of_a_teleport_once_the_client_is_there()
    -> Result<(), Box<dyn std::error::Error>> {
        let mods = Arc::new(Answers {
            answers: Vec::new(),
            news: Mutex::default(),
        });
        let folder = tempfile::tempdir()?;
        let server = server_with_mods(&folder, mods.clone()).await?;
        let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
        let (player, _peer) = java_sound_recipient(&server, &world, "Traveler")?;
        let place = Vector3::new(8.5, 90.0, 8.5);
        let heard = || mods.news.lock().map(|news| news.clone());

        player.request_teleport(place, 0.0, 0.0);
        assert!(
            !heard()
                .map_err(|_| "lock")?
                .contains(&questions::TELEPORTED.to_owned())
        );
        let confirm = SConfirmTeleport {
            teleport_id: player.teleport_id_count.load(Ordering::Relaxed).into(),
            position: place,
            yaw: 0.0,
            pitch: 0.0,
        };
        let client = player.client.java().ok_or("client")?;
        client.handle_confirm_teleport(&player, &confirm);
        assert!(
            heard()
                .map_err(|_| "lock")?
                .contains(&questions::TELEPORTED.to_owned())
        );
        server.shutdown().await;
        Ok(())
    }
}
