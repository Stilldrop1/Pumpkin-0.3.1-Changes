use pumpkin_macros::{Event, cancellable};
use pumpkin_util::text::TextComponent;
use std::net::SocketAddr;
use uuid::Uuid;

/// What the server decided about a login.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LoginResult {
    Allowed,
    Banned,
    NotWhitelisted,
    ServerFull,
}

/// An asynchronous event that occurs when a connection attempts to pre-login.
///
/// `result` and `kick_message` start with what the server decided. A plugin that sets the
/// result to `Allowed` lets the player in anyway. Cancelling always refuses the login.
#[cancellable]
#[derive(Event, Clone)]
#[event(writeback = "selective")]
pub struct AsyncPlayerPreLoginEvent {
    /// The player username.
    pub player_name: String,

    /// The player unique ID.
    pub player_uuid: Uuid,

    /// The remote IP address.
    pub ip_address: SocketAddr,

    /// The kick message if the connection is rejected.
    #[event(writable)]
    pub kick_message: TextComponent,

    /// What the server decided.
    #[event(extension = "login-details")]
    pub result: LoginResult,
}
