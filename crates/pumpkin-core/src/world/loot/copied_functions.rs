//! The loot functions that copy data from the tool, an entity, a block entity or storage.
use pumpkin_data::data_component::DataComponent;
use pumpkin_data::data_component_impl::DataComponentImpl;
use pumpkin_data::item_stack::ItemStack;
use pumpkin_nbt::{compound::NbtCompound, tag::NbtTag};
use serde_json::Value;

use super::LootContextParameters;
use super::components::{get_compound, set, set_nbt};
use super::functions::{entity, kind, merge, text};
use super::numbers::{parse_path, storage};

pub(super) fn copy_components(
    function: &Value,
    params: &LootContextParameters<'_>,
    stack: &mut ItemStack,
) {
    let listed = |key: &str| -> Option<Vec<DataComponent>> {
        Some(
            function
                .get(key)?
                .as_array()?
                .iter()
                .filter_map(|name| DataComponent::try_from_name(name.as_str()?))
                .collect(),
        )
    };
    let include = listed("include");
    let exclude = listed("exclude").unwrap_or_default();
    for (component, value) in source_components(function, params, stack, include.as_deref()) {
        if !exclude.contains(&component)
            && include
                .as_ref()
                .is_none_or(|include| include.contains(&component))
        {
            set(stack, component, Some(value));
        }
    }
}

fn source_components(
    function: &Value,
    params: &LootContextParameters<'_>,
    stack: &ItemStack,
    include: Option<&[DataComponent]>,
) -> Vec<(DataComponent, Box<dyn DataComponentImpl>)> {
    match text(function, "source") {
        Some("block_entity") => {
            let mut source = ItemStack::new(1, stack.item);
            if let Some(block_entity) = &params.block_entity {
                block_entity.collect_pick_item_components(&mut source);
            }
            source
                .patch
                .into_iter()
                .filter_map(|(id, value)| Some((id, value?)))
                .collect()
        }
        Some("tool") => params.tool.as_ref().map_or_else(Vec::new, |tool| {
            let changed = tool
                .patch
                .iter()
                .filter_map(|(id, value)| Some((*id, value.as_ref()?.clone_dyn())));
            tool.item
                .components
                .iter()
                .filter(|(id, _)| !tool.patch.iter().any(|(own, _)| own == id))
                .map(|(id, value)| (*id, value.clone_dyn()))
                .chain(changed)
                .collect()
        }),
        Some(name) => entity(params, name).map_or_else(Vec::new, |entity| {
            let all: Vec<_> = include.map_or_else(
                || {
                    (0..=u8::MAX)
                        .filter_map(DataComponent::try_from_id)
                        .collect()
                },
                <[DataComponent]>::to_vec,
            );
            all.into_iter()
                .filter_map(|id| Some((id, entity.get_component(id)?)))
                .collect()
        }),
        None => Vec::new(),
    }
}

/// The data an entity, a block entity or a storage would save.
fn nbt_source(source: &Value, params: &LootContextParameters<'_>) -> Option<NbtTag> {
    let target = match source.as_str() {
        Some(target) => target,
        None if kind(source) == "storage" => {
            let server = params.world?.server.upgrade()?;
            return Some(storage(&server, text(source, "source")?));
        }
        None => text(source, "target")?,
    };
    let mut nbt = NbtCompound::new();
    if target == "block_entity" {
        let block_entity = params.block_entity.as_ref()?;
        block_entity.write_nbt(&mut nbt);
        let position = block_entity.get_position().0;
        nbt.put_string("id", block_entity.resource_location().to_owned());
        nbt.put_int("x", position.x);
        nbt.put_int("y", position.y);
        nbt.put_int("z", position.z);
    } else {
        let entity = entity(params, target)?;
        entity.write_nbt(&mut nbt);
        if let Some(player) = entity.get_player()
            && let Some(held) = player.inventory().held_item().to_nbt()
        {
            nbt.put_compound("SelectedItem", held);
        }
    }
    Some(NbtTag::Compound(nbt))
}

pub(super) fn copy_custom_data(
    function: &Value,
    params: &LootContextParameters<'_>,
    stack: &mut ItemStack,
) -> Option<()> {
    let source = nbt_source(function.get("source")?, params)?;
    let mut data = NbtTag::Compound(get_compound(stack, DataComponent::CustomData));
    let mut changed = false;
    for op in function.get("ops")?.as_array()? {
        let from = parse_path(text(op, "source")?)?;
        let to = parse_path(text(op, "target")?)?;
        // Like vanilla, an operation that can't run is left out.
        let Ok(found) = from.get(&source) else {
            continue;
        };
        let Some(last) = found.last() else {
            continue;
        };
        changed = true;
        let result = match text(op, "op")? {
            "append" => to.insert(-1, &mut data, &found),
            "merge" => {
                let mut merged = match to.get(&data).ok().and_then(|own| own.last().cloned()) {
                    Some(NbtTag::Compound(own)) => own,
                    Some(_) => continue,
                    None => NbtCompound::new(),
                };
                for tag in &found {
                    if let NbtTag::Compound(tag) = tag {
                        merge(&mut merged, tag);
                    }
                }
                to.set(&mut data, NbtTag::Compound(merged))
            }
            _ => to.set(&mut data, last.clone()),
        };
        drop(result);
    }
    if changed {
        set_nbt(stack, DataComponent::CustomData, &data);
    }
    Some(())
}
