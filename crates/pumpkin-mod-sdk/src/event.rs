//! What happens in the game, and what mods say to it.
use crate::{Data, Input, Result, Status};
use alloc::vec::Vec;

mod plugin {
    include!("generated/events.rs");
}
pub use plugin::*;
mod question;
pub use question::*;

/// Data that the server gives to a listener, with the name to listen to.
pub trait Event: Data {
    const NAME: &'static str;
}

/// What a mod wants to happen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Answer {
    /// The game decides as it does without mods.
    Usual,
    /// It happens, even if the game would not allow it.
    Yes,
    /// It does not happen, whatever other mods say.
    No,
}

impl Data for Answer {
    fn write(&self, out: &mut Vec<u8>) {
        out.push(*self as u8);
    }
    fn read(input: &mut Input<'_>) -> Result<Self> {
        match input.read::<u8>()? {
            0 => Ok(Self::Usual),
            1 => Ok(Self::Yes),
            2 => Ok(Self::No),
            _ => Err(Status::Malformed),
        }
    }
}

/// Reads the event in [`Mod::on_event`](crate::Mod::on_event).
pub fn read<E: Event>(mut data: Input<'_>) -> Result<E> {
    E::from_bytes(data.rest())
}

/// Answers in [`Mod::on_question`](crate::Mod::on_question), which hears of every event besides
/// [`ServerStarting`], [`ServerStarted`], [`ServerStopping`], [`Jumped`], [`Attacked`], [`HitLanded`],
/// [`Teleported`] and [`ResultTaken`].
///
/// The code gets the event and the answer of the mods before, and changes them if it wants to.
///
/// ```
/// use pumpkin_mod_sdk::event::{self, Answer, BlockBreak};
/// use pumpkin_mod_sdk::{Input, Result};
///
/// fn on_question(name: &str, data: Input<'_>) -> Result<Vec<u8>> {
///     event::answer(data, |event: &mut BlockBreak, answer| {
///         event.exp *= 2;
///         if event.block == "bedrock" {
///             *answer = Answer::No;
///         }
///         Ok(())
///     })
/// }
/// ```
pub fn answer<E: Event>(
    mut data: Input<'_>,
    code: impl FnOnce(&mut E, &mut Answer) -> Result,
) -> Result<Vec<u8>> {
    let mut answer: Answer = data.read()?;
    let mut event = E::from_bytes(data.rest())?;
    let old = event.bytes();
    code(&mut event, &mut answer)?;
    let mut reply = answer.bytes();
    let new = event.bytes();
    // Without the data, nothing is changed.
    if new != old {
        reply.extend(new);
    }
    Ok(reply)
}
