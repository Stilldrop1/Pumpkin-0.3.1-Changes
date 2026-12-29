//! What mods have a say in when loot is made.
use super::{LootContextParameters, World};
use crate::entity::EntityBase;
use crate::mods::hooks::Call;
use crate::mods::{Answer, questions};
use pumpkin_data::item_stack::ItemStack;

/// The entity the loot is about, who killed or used it, the position and the tool.
fn circumstances(params: &LootContextParameters<'_>, call: Call) -> Call {
    let id = |entity: Option<&dyn EntityBase>| entity.map(|entity| entity.get_entity().entity_id);
    call.with(&id(params.this_entity))
        .with(&id(params.killer_entity))
        .with(&params.position)
        .with(&params.tool)
}

/// The luck of a whole roll.
pub(super) fn luck(params: &LootContextParameters<'_>) -> f32 {
    let ask = |world: &World| {
        let data = |call| circumstances(params, call);
        questions::ask(world, questions::LOOT_LUCK, data, params.luck).1
    };
    params.world.map_or(params.luck, ask)
}

/// The level of an enchantment, such as fortune or looting, for one use in a roll.
pub(super) fn level(params: &LootContextParameters<'_>, enchantment: &str, level: i32) -> i32 {
    let Some(world) = params.world else {
        return level;
    };
    let name = enchantment.trim_start_matches("minecraft:").to_owned();
    let data = |call| circumstances(params, call).with(&name);
    questions::ask(world, questions::LOOT_LEVEL, data, level).1
}

/// A condition that code of a mod checks. Nothing if no mod knows it.
pub(super) fn test(params: &LootContextParameters<'_>, name: &str, json: &str) -> Option<bool> {
    let data = |call| {
        let call = circumstances(params, call);
        call.with(&name.to_owned()).with(&json.to_owned())
    };
    match questions::ask(params.world?, questions::TESTING_LOOT, data, false).0 {
        Answer::Usual => None,
        answer => Some(answer == Answer::Yes),
    }
}

/// A function that is code of a mod. Nothing is left if the mod says no.
pub(super) fn change(
    params: &LootContextParameters<'_>,
    [name, json]: [&str; 2],
    stack: ItemStack,
    count: i32,
) -> (ItemStack, i32) {
    let Some(world) = params.world else {
        return (stack, count);
    };
    let data = |call| {
        let call = circumstances(params, call);
        call.with(&name.to_owned()).with(&json.to_owned())
    };
    match questions::ask(world, questions::CHANGING_LOOT, data, (stack, count)) {
        (Answer::No, (stack, _)) => (stack, 0),
        (_, made) => made,
    }
}
