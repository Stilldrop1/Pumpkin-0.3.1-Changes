use pumpkin_macros::{Event, cancellable};
use std::sync::Arc;

use crate::{entity::player::Player, server::Server};

use super::PlayerEvent;

/// An event that occurs when a player sends a chat message.
///
/// This event contains information about the sender, message, and recipients.
#[cancellable]
#[derive(Event, Clone)]
pub struct PlayerChatEvent {
    /// The player who sent the message.
    pub player: Arc<Player>,

    /// The message being sent.
    pub message: String,

    /// The recipients of the message. If empty, the message is broadcasted to all players.
    pub recipients: Vec<Arc<Player>>,

    /// The optional 256-byte cryptographic signature of the message.
    pub signature: Option<Vec<u8>>,
}

impl PlayerChatEvent {
    /// Creates a new instance of `PlayerChatEvent`.
    ///
    /// # Arguments
    /// - `player`: A reference to the player sending the message.
    /// - `message`: The message being sent.
    /// - `recipients`: The recipients of the message. If empty, the message is broadcasted to all players.
    /// - `signature`: The optional cryptographic signature of the message.
    ///
    /// # Returns
    /// A new instance of `PlayerChatEvent`.
    pub const fn new(
        player: Arc<Player>,
        message: String,
        recipients: Vec<Arc<Player>>,
        signature: Option<Vec<u8>>,
    ) -> Self {
        Self {
            player,
            message,
            recipients,
            signature,
            cancelled: false,
        }
    }

    /// The players who get the message.
    #[must_use]
    pub fn audience(&self, server: &Server) -> Vec<Arc<Player>> {
        if self.recipients.is_empty() {
            server.player_list()
        } else {
            self.recipients.clone()
        }
    }
}

impl PlayerEvent for PlayerChatEvent {
    fn get_player(&self) -> &Arc<Player> {
        &self.player
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{entity::ai::test_support, test_support::TestServer};
    use pumpkin_data::dimension::Dimension;

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_message_goes_to_the_chosen_players() -> Result<(), Box<dyn std::error::Error>> {
        let server = TestServer::new();
        let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
        let (sender, _sender_peer) = test_support::java_sound_recipient(&server, &world, "Sender")?;
        let (friend, _friend_peer) = test_support::java_sound_recipient(&server, &world, "Friend")?;

        let mut event = PlayerChatEvent::new(sender, "hi".to_string(), Vec::new(), None);
        assert_eq!(event.audience(&server).len(), 2);
        event.recipients.push(friend.clone());
        let audience = event.audience(&server);
        assert_eq!(audience.len(), 1);
        assert!(Arc::ptr_eq(&audience[0], &friend));
        Ok(())
    }
}
