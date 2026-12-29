//! Damage of a type tagged `pumpkin:no_flinch` moves nobody's camera.
//!
//! The server leaves out the packets that shake and flash. A player's own client also flashes
//! when its health drops, so it gets this message, without content, before the health packet
//! of such damage: the next drop in health is shown without the flash.

pub const CHANNEL: &str = "pumpkin:calm_damage_v1";
