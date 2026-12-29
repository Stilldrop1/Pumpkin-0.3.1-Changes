use pumpkin_macros::{Event, cancellable};
use pumpkin_util::math::vector3::Vector3;
use std::sync::Arc;

use crate::entity::player::Player;
use crate::world::World;

use super::PlayerEvent;

/// Why a player is being teleported.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TeleportCause {
    /// A thrown ender pearl landed.
    EnderPearl,
    /// A command such as `/tp`.
    Command,
    /// A plugin asked for it.
    Plugin,
    NetherPortal,
    EndPortal,
    EndGateway,
    /// Spectating an entity or player.
    Spectate,
    /// A consumed item, such as a chorus fruit.
    ConsumableEffect,
    /// Not set anywhere yet.
    Dismount,
    /// Not set anywhere yet.
    ExitBed,
    /// The caller gave no cause.
    Unknown,
}

/// An event that occurs when a player teleports.
///
/// If the event is cancelled, the teleportation will not happen.
///
/// This event contains information about the player, the position from which the player teleported, and the position to which the player teleported.
#[cancellable]
#[derive(Event, Clone)]
pub struct PlayerTeleportEvent {
    /// The player who teleported.
    pub player: Arc<Player>,

    /// The position from which the player teleported.
    pub from: Vector3<f64>,

    /// The position to which the player teleported.
    pub to: Vector3<f64>,

    /// The yaw the player ends up with. `None` keeps the player's own view.
    #[event(extension = "teleport-details")]
    pub yaw: Option<f32>,

    /// The pitch the player ends up with. `None` keeps the player's own view.
    #[event(extension = "teleport-details")]
    pub pitch: Option<f32>,

    /// Why the player is teleported.
    #[event(extension = "teleport-details")]
    pub cause: TeleportCause,

    /// The world the player leaves. Changing it does nothing.
    #[event(extension = "teleport-worlds")]
    pub from_world: Arc<World>,

    /// The world the player ends up in. Changing it does nothing.
    #[event(extension = "teleport-worlds")]
    pub to_world: Arc<World>,
}

impl PlayerEvent for PlayerTeleportEvent {
    fn get_player(&self) -> &Arc<Player> {
        &self.player
    }
}
