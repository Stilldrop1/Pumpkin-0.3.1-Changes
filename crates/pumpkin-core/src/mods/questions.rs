//! Questions and news that only mods get, besides the events of plugins.
//!
//! The data of a question ends with a value that mods can change. Everything before it is fixed.
//! Do not ask while a lock is held that code of a mod could need, such as the one of an inventory.
use super::{Answer, fields::Input, fields::Value, hooks::Call};
use crate::world::World;

macro_rules! names {
    ($($(#[$text:meta])* $name:ident = $value:literal;)*) => {
        $($(#[$text])* pub const $name: &str = $value;)*
        pub(super) const ALL: &[&str] = &[$($name,)*];
    };
}

names! {
    /// An axe, a hoe or a shovel is about to change a block. The data is the player, the position,
    /// the state of the block and what the tool does, such as `axe_strip`. The value is the new
    /// state.
    TOOL_USING = "pumpkin:tool_using";
}

/// Asks the mods. All data starts with the world. Without an answer, the value is the same.
pub(crate) fn ask<T: Value>(
    world: &World,
    question: &str,
    data: impl FnOnce(Call) -> Call,
    value: T,
) -> (Answer, T) {
    let server = world.server.upgrade();
    let mods = server.as_ref().and_then(|server| server.mods.as_ref());
    let Some(mods) = mods.filter(|mods| mods.listens(question)) else {
        return (Answer::Usual, value);
    };
    let fixed = data(Call::data_only().with(world));
    let fixed = fixed.data();
    let mut all = fixed.to_vec();
    Value::write(&value, &mut all);
    let read = |data: &[u8]| {
        let mut input = Input(data.strip_prefix(fixed)?);
        let value = T::read(&mut input)?;
        input.0.is_empty().then_some(value)
    };
    let (answer, all) = mods.ask(question, all, &|data| read(data).is_some());
    (answer, read(&all).unwrap_or(value))
}
