//! The loot functions that set an item's data from their own fields and the context.
use pumpkin_command::{snbt::SnbtParser, string_reader::StringReader};
use pumpkin_data::data_component::DataComponent;
use pumpkin_data::data_component_impl::{DataComponentImpl, ProfileImpl, ProfileProperty};
use pumpkin_data::item::Item;
use pumpkin_data::item_stack::ItemStack;
use pumpkin_nbt::{compound::NbtCompound, tag::NbtTag};
use serde_json::Value;

use super::LootContextParameters;
use super::components::{change_list, component_nbt, get_compound, get_list, set, set_nbt};
use super::copied_functions::{copy_components, copy_custom_data};
use super::predicates::json_to_nbt;
use crate::entity::EntityBase;

const MAX_LORE: usize = 256;
const MAX_WRITABLE_PAGES: usize = 100;

pub(super) fn bare(name: &str) -> &str {
    name.strip_prefix("minecraft:").unwrap_or(name)
}

pub(super) fn kind(value: &Value) -> &str {
    bare(
        text(value, "type")
            .or_else(|| text(value, "function"))
            .unwrap_or_default(),
    )
}

pub(super) fn text<'v>(value: &'v Value, key: &str) -> Option<&'v str> {
    value.get(key)?.as_str()
}

fn flag(value: &Value, key: &str) -> bool {
    value.get(key).and_then(Value::as_bool).unwrap_or(false)
}

pub(super) fn many(value: &Value) -> &[Value] {
    value
        .as_array()
        .map_or_else(|| std::slice::from_ref(value), Vec::as_slice)
}

fn text_compound(stack: &ItemStack) -> NbtCompound {
    get_compound(stack, DataComponent::WrittenBookContent)
}

fn parse_snbt(text: &str) -> Option<NbtTag> {
    SnbtParser::parse_for_commands(&mut StringReader::new(text)).ok()
}

pub(super) fn entity<'b>(
    params: &LootContextParameters<'b>,
    name: &str,
) -> Option<&'b dyn EntityBase> {
    match name {
        "this" => params.this_entity,
        "attacker" | "killer" => params.killer_entity,
        "direct_attacker" | "direct_killer" => params.direct_killer_entity,
        "attacking_player" => params.killer_entity.filter(|killer| {
            params.killed_by_player == Some(true) && killer.get_player().is_some()
        }),
        _ => None,
    }
}

/// The functions that only read their own fields and the context.
pub(super) fn set_data(value: &Value, params: &LootContextParameters<'_>, stack: &mut ItemStack) {
    if stack.is_empty() {
        return;
    }
    match kind(value) {
        "set_item" => {
            if let Some(item) =
                text(value, "item").and_then(|name| Item::from_registry_key(bare(name)))
            {
                stack.item = item;
            }
        }
        "set_components" => set_components(value, stack),
        "copy_name" => copy_name(value, params, stack),
        "copy_components" => copy_components(value, params, stack),
        "copy_custom_data" => {
            let _ = copy_custom_data(value, params, stack);
        }
        "set_custom_data" => {
            let tag = match value.get("tag") {
                Some(Value::String(text)) => parse_snbt(text),
                Some(tag) => json_to_nbt(tag),
                None => None,
            };
            if let Some(NbtTag::Compound(tag)) = tag {
                let mut data = get_compound(stack, DataComponent::CustomData);
                merge(&mut data, &tag);
                set_nbt(stack, DataComponent::CustomData, &NbtTag::Compound(data));
            }
        }
        "set_name" => {
            let component = if text(value, "target") == Some("item_name") {
                DataComponent::ItemName
            } else {
                DataComponent::CustomName
            };
            if let Some(name) = value.get("name").and_then(json_to_nbt) {
                set_nbt(stack, component, &name);
            }
        }
        "set_lore" => {
            let lines = value
                .get("lore")
                .map_or(&[][..], many)
                .iter()
                .filter_map(json_to_nbt)
                .collect();
            let lore = change_list(
                value,
                &get_list(stack, DataComponent::Lore),
                lines,
                MAX_LORE,
            );
            set_nbt(stack, DataComponent::Lore, &NbtTag::List(lore));
        }
        "set_loot_table" => {
            let mut loot = NbtCompound::new();
            let id = text(value, "loot_table_id").or_else(|| text(value, "name"));
            loot.put_string("loot_table", id.unwrap_or_default().to_owned());
            if let Some(seed) = value
                .get("seed")
                .and_then(Value::as_i64)
                .filter(|s| *s != 0)
            {
                loot.put_long("seed", seed);
            }
            set_nbt(stack, DataComponent::ContainerLoot, &NbtTag::Compound(loot));
        }
        "fill_player_head" => fill_player_head(value, params, stack),
        "set_banner_pattern" => {
            let mut patterns = if flag(value, "append") {
                get_list(stack, DataComponent::BannerPatterns)
            } else {
                Vec::new()
            };
            patterns.extend(
                value
                    .get("patterns")
                    .map_or(&[][..], many)
                    .iter()
                    .filter_map(json_to_nbt),
            );
            set_nbt(
                stack,
                DataComponent::BannerPatterns,
                &NbtTag::List(patterns),
            );
        }
        "toggle_tooltips" => toggle_tooltips(value, stack),
        _ => set_book_or_firework(value, stack),
    }
}

fn set_components(value: &Value, stack: &mut ItemStack) {
    for (name, value) in value
        .get("components")
        .and_then(Value::as_object)
        .into_iter()
        .flatten()
    {
        if let Some(removed) = name.strip_prefix('!') {
            if let Some(component) = DataComponent::try_from_name(removed) {
                set(stack, component, None);
            }
        } else if let Some(component) = DataComponent::try_from_name(name)
            && let Some(tag) = component_nbt(component, value)
        {
            set_nbt(stack, component, &tag);
        }
    }
}

fn copy_name(value: &Value, params: &LootContextParameters<'_>, stack: &mut ItemStack) {
    let name = match text(value, "source") {
        Some("block_entity") => match params.block_entity.as_ref() {
            Some(block_entity) => block_entity.get_custom_name(),
            None => return,
        },
        Some(source) => match entity(params, source) {
            // A player has no custom name.
            Some(entity) if entity.get_player().is_some() => None,
            Some(entity) => entity.get_entity().custom_name.load().as_ref().clone(),
            None => return,
        },
        None => return,
    };
    let name = name.map(|name| pumpkin_data::data_component_impl::CustomNameImpl { name }.to_dyn());
    // Vanilla `set(CUSTOM_NAME, null)` takes the name off.
    set(stack, DataComponent::CustomName, name);
}

fn fill_player_head(value: &Value, params: &LootContextParameters<'_>, stack: &mut ItemStack) {
    if stack.item != &Item::PLAYER_HEAD {
        return;
    }
    let Some(player) = text(value, "entity")
        .and_then(|name| entity(params, name))
        .and_then(crate::entity::EntityBase::get_player)
    else {
        return;
    };
    let profile = &player.gameprofile;
    let (high, low) = profile.id.as_u64_pair();
    let id = [
        (high >> 32) as i32,
        high as i32,
        (low >> 32) as i32,
        low as i32,
    ];
    let properties = profile
        .properties
        .load()
        .iter()
        .map(|property| ProfileProperty {
            name: property.name.to_string(),
            value: property.value.to_string(),
            signature: property.signature.as_ref().map(ToString::to_string),
        })
        .collect();
    let profile = ProfileImpl {
        name: Some(profile.name.clone()),
        id: Some(id),
        properties,
        ..Default::default()
    };
    set(stack, DataComponent::Profile, Some(profile.to_dyn()));
}

fn toggle_tooltips(value: &Value, stack: &mut ItemStack) {
    let mut display = get_compound(stack, DataComponent::TooltipDisplay);
    let mut hidden = display
        .get_list("hidden_components")
        .map(<[NbtTag]>::to_vec)
        .unwrap_or_default();
    for (name, shown) in value
        .get("toggles")
        .and_then(Value::as_object)
        .into_iter()
        .flatten()
    {
        hidden.retain(|own| {
            own.extract_string()
                .is_none_or(|own| bare(own) != bare(name))
        });
        if shown == &Value::Bool(false) {
            hidden.push(NbtTag::String(
                format!("minecraft:{}", bare(name)).into_boxed_str(),
            ));
        }
    }
    display.put_list("hidden_components", hidden);
    set_nbt(
        stack,
        DataComponent::TooltipDisplay,
        &NbtTag::Compound(display),
    );
}

fn set_book_or_firework(value: &Value, stack: &mut ItemStack) {
    let nbt = |key: &str| value.get(key).and_then(json_to_nbt);
    let pages = |original: Option<&[NbtTag]>, max: usize| {
        let pages = value
            .get("pages")
            .map_or(&[][..], many)
            .iter()
            .filter_map(json_to_nbt)
            .collect();
        change_list(value, original.unwrap_or_default(), pages, max)
    };
    let (component, result) = match kind(value) {
        "set_fireworks" => {
            let own = get_compound(stack, DataComponent::Fireworks);
            let mut fireworks = NbtCompound::new();
            let flight = value
                .get("flight_duration")
                .and_then(Value::as_i64)
                .map_or_else(
                    || own.get_numeric_int("flight_duration").unwrap_or(0),
                    |flight| flight as i32,
                );
            fireworks.put_int("flight_duration", flight);
            let original = own.get_list("explosions").unwrap_or_default();
            let explosions = value.get("explosions").map_or_else(
                || original.to_vec(),
                |change| {
                    let values = change
                        .get("values")
                        .map_or(&[][..], many)
                        .iter()
                        .filter_map(json_to_nbt)
                        .collect();
                    change_list(change, original, values, 256)
                },
            );
            fireworks.put_list("explosions", explosions);
            (DataComponent::Fireworks, fireworks)
        }
        "set_firework_explosion" => {
            let mut explosion = get_compound(stack, DataComponent::FireworkExplosion);
            if explosion.get("shape").is_none() {
                explosion.put_string("shape", "small_ball".to_owned());
            }
            for (from, to) in [
                ("shape", "shape"),
                ("colors", "colors"),
                ("fade_colors", "fade_colors"),
                ("trail", "has_trail"),
                ("twinkle", "has_twinkle"),
            ] {
                if let Some(tag) = nbt(from).or_else(|| nbt(to)) {
                    explosion.put(to, tag);
                }
            }
            (DataComponent::FireworkExplosion, explosion)
        }
        "set_book_cover" => {
            let mut book = text_compound(stack);
            for key in ["title", "author", "generation"] {
                if let Some(tag) = nbt(key) {
                    book.put(key, tag);
                }
            }
            (DataComponent::WrittenBookContent, book)
        }
        "set_written_book_pages" => {
            let mut book = text_compound(stack);
            let changed = pages(book.get_list("pages"), usize::MAX);
            book.put_list("pages", changed);
            (DataComponent::WrittenBookContent, book)
        }
        "set_writable_book_pages" => {
            let mut book = get_compound(stack, DataComponent::WritableBookContent);
            let changed = pages(book.get_list("pages"), MAX_WRITABLE_PAGES);
            book.put_list("pages", changed);
            (DataComponent::WritableBookContent, book)
        }
        name => {
            tracing::error!("Loot function \"{name}\" can't be run");
            return;
        }
    };
    set_nbt(stack, component, &NbtTag::Compound(result));
}

/// Vanilla `CompoundTag.merge`: compounds are joined, anything else is replaced.
pub(super) fn merge(target: &mut NbtCompound, from: &NbtCompound) {
    for (key, value) in &from.child_tags {
        if let NbtTag::Compound(value) = value
            && let Some(NbtTag::Compound(own)) = target.child_tags.get_mut(key)
        {
            merge(own, value);
        } else {
            target.put(key, value.clone());
        }
    }
}
