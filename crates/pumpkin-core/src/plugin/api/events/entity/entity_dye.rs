use crate::entity::Entity;
use crate::entity::player::Player;
use pumpkin_macros::{Event, cancellable};
use std::sync::Arc;

/// The 16 colors available for dyeing entities.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DyeColor {
    White,
    Orange,
    Magenta,
    LightBlue,
    Yellow,
    Lime,
    Pink,
    Gray,
    LightGray,
    Cyan,
    Purple,
    Blue,
    Brown,
    Green,
    Red,
    Black,
}

/// An event that occurs when an entity is dyed.
#[cancellable]
#[derive(Event, Clone)]
pub struct EntityDyeEvent {
    /// The ID of the dyed entity.
    pub entity_id: i32,

    /// The color applied.
    #[event(default = "white")]
    pub color: DyeColor,

    /// The player dyeing the entity, if any.
    pub player: Option<Arc<Player>>,
}

impl EntityDyeEvent {
    #[must_use]
    pub const fn new(entity_id: i32, color: DyeColor, player: Option<Arc<Player>>) -> Self {
        Self {
            entity_id,
            color,
            player,
            cancelled: false,
        }
    }
}

impl DyeColor {
    const ALL: [Self; 16] = [
        Self::White,
        Self::Orange,
        Self::Magenta,
        Self::LightBlue,
        Self::Yellow,
        Self::Lime,
        Self::Pink,
        Self::Gray,
        Self::LightGray,
        Self::Cyan,
        Self::Purple,
        Self::Blue,
        Self::Brown,
        Self::Green,
        Self::Red,
        Self::Black,
    ];

    /// The color with this number in vanilla.
    #[must_use]
    pub const fn from_id(id: u8) -> Self {
        Self::ALL[(id & 15) as usize]
    }
}

/// Asks plugins whether a player may dye this mob. Returns the color it gets.
#[must_use]
pub fn ask_dye(entity: &Entity, color: u8, player: &Player) -> Option<u8> {
    let world = entity.world.load();
    let event = || {
        let player = world.get_player_by_uuid(player.gameprofile.id);
        EntityDyeEvent::new(entity.entity_id, DyeColor::from_id(color), player)
    };
    let Some(event) = world.plugin_event(event) else {
        return Some(color);
    };
    (!event.cancelled).then_some(event.color as u8)
}
