//! Reads and writes item components for loot functions.
use pumpkin_data::data_component::DataComponent;
use pumpkin_data::data_component_impl::{
    BundleContentsImpl, ChargedProjectilesImpl, ContainerImpl, DataComponentImpl, read_data,
};
use pumpkin_data::item_stack::ItemStack;
use pumpkin_nbt::{compound::NbtCompound, tag::NbtTag};
use serde_json::Value;

use super::predicates::{get_item_data_component, json_to_nbt};

/// Number fields vanilla stores as floats. JSON doesn't tell `1` from `1.0`.
const FLOAT_FIELDS: [&str; 30] = [
    "range",
    "speed",
    "default_mining_speed",
    "disable_blocking_for_seconds",
    "min_reach",
    "max_reach",
    "min_creative_reach",
    "max_creative_reach",
    "hitbox_margin",
    "mob_factor",
    "block_delay_seconds",
    "disable_cooldown_scale",
    "horizontal_blocking_angle",
    "base",
    "factor",
    "threshold",
    "min_speed",
    "min_relative_speed",
    "forward_movement",
    "damage_multiplier",
    "visibility",
    "saturation",
    "diameter",
    "probability",
    "consume_seconds",
    "speed_multiplier",
    "seconds",
    "floats",
    "minimum_attack_charge",
    "potion_duration_scale",
];

fn floats(field: &str, value: &Value) -> Option<NbtTag> {
    match value {
        Value::Number(number) if number.is_f64() || FLOAT_FIELDS.contains(&field) => {
            Some(NbtTag::Float(number.as_f64()? as f32))
        }
        Value::Array(values) => values
            .iter()
            .map(|value| floats(field, value))
            .collect::<Option<_>>()
            .map(NbtTag::List),
        Value::Object(values) => {
            let mut compound = NbtCompound::new();
            for (key, value) in values {
                compound.put(key, floats(key, value)?);
            }
            Some(NbtTag::Compound(compound))
        }
        value => json_to_nbt(value),
    }
}

/// A component's JSON in the number types its reader wants.
pub(super) fn component_nbt(component: DataComponent, value: &Value) -> Option<NbtTag> {
    match component {
        DataComponent::CustomData
        | DataComponent::EntityData
        | DataComponent::BlockEntityData
        | DataComponent::BucketEntityData
        | DataComponent::AttributeModifiers => json_to_nbt(value),
        _ => floats(component.to_name().trim_start_matches("minecraft:"), value),
    }
}

/// Changes one component like vanilla's `PatchedDataComponentMap`: a value equal to the
/// item's own leaves no patch. `None` removes the component.
pub(super) fn set(
    stack: &mut ItemStack,
    component: DataComponent,
    value: Option<Box<dyn DataComponentImpl>>,
) {
    stack.patch.retain(|(id, _)| *id != component);
    let redundant = {
        let own = stack
            .item
            .components
            .iter()
            .find_map(|(id, own)| (*id == component).then_some(own));
        match (&value, own) {
            (Some(value), Some(own)) => value.equal(*own),
            (None, None) => true,
            _ => false,
        }
    };
    if !redundant {
        stack.patch.push((component, value));
    }
}

/// The component as NBT; `None` when the item doesn't have it.
pub(super) fn get_nbt(stack: &ItemStack, component: DataComponent) -> Option<NbtTag> {
    get_item_data_component(stack, component).map(DataComponentImpl::write_data)
}

pub(super) fn get_compound(stack: &ItemStack, component: DataComponent) -> NbtCompound {
    match get_nbt(stack, component) {
        Some(NbtTag::Compound(compound)) => compound,
        _ => NbtCompound::new(),
    }
}

pub(super) fn get_list(stack: &ItemStack, component: DataComponent) -> Vec<NbtTag> {
    match get_nbt(stack, component) {
        Some(NbtTag::List(values)) => values,
        _ => Vec::new(),
    }
}

pub(super) fn set_nbt(stack: &mut ItemStack, component: DataComponent, tag: &NbtTag) {
    if let Some(value) = read_data(component, tag) {
        set(stack, component, Some(value));
    } else {
        tracing::error!(
            "A loot function made an invalid value for {}: {tag:?}",
            component.to_name()
        );
    }
}

/// `replace_all`, `replace_section`, `insert` or `append`, with vanilla's size limit.
pub(super) fn change_list<T: Clone>(
    operation: &Value,
    original: &[T],
    values: Vec<T>,
    max: usize,
) -> Vec<T> {
    let whole = |key: &str| {
        operation
            .get(key)
            .and_then(Value::as_u64)
            .and_then(|value| usize::try_from(value).ok())
    };
    let offset = whole("offset").unwrap_or(0);
    let (start, end) = match operation.get("mode").and_then(Value::as_str) {
        Some("append") => (original.len(), original.len()),
        Some("insert") => (offset, offset),
        Some("replace_section") => {
            let size = whole("size").unwrap_or(values.len());
            (offset, offset.saturating_add(size).min(original.len()))
        }
        _ => return values,
    };
    let Some(head) = original.get(..start) else {
        tracing::error!("Cannot insert when offset is out of bounds");
        return original.to_vec();
    };
    let mut changed = head.to_vec();
    changed.extend(values);
    changed.extend_from_slice(original.get(end..).unwrap_or_default());
    if changed.len() > max {
        tracing::error!("Contents overflow in a loot function");
        return original.to_vec();
    }
    changed
}

/// The items in a container component; `None` when the item doesn't have it.
pub(super) fn contents(stack: &ItemStack, component: &str) -> Option<Vec<ItemStack>> {
    match component.trim_start_matches("minecraft:") {
        "container" => {
            let container = stack.get_data_component::<ContainerImpl>()?;
            let slots = container.slots().into_iter();
            Some(
                slots
                    .map(|slot| slot.unwrap_or(ItemStack::EMPTY).clone())
                    .collect(),
            )
        }
        "bundle_contents" => {
            let bundle = stack.get_data_component::<BundleContentsImpl>()?;
            Some(bundle.items.clone())
        }
        "charged_projectiles" => {
            let charged = stack.get_data_component::<ChargedProjectilesImpl>()?;
            let items = charged.projectiles.iter();
            Some(
                items
                    .filter_map(|item| ItemStack::read_item_stack(item))
                    .collect(),
            )
        }
        _ => None,
    }
}

pub(super) fn set_contents(stack: &mut ItemStack, component: &str, items: Vec<ItemStack>) {
    let filled = |items: Vec<ItemStack>| items.into_iter().filter(|item| !item.is_empty());
    let (component, value) = match component.trim_start_matches("minecraft:") {
        "container" => {
            let items = (0..=u8::MAX)
                .zip(items)
                .filter(|(_, item)| !item.is_empty())
                .collect();
            (DataComponent::Container, ContainerImpl { items }.to_dyn())
        }
        "bundle_contents" => {
            // Vanilla adds one at a time and leaves out what no longer fits.
            let mut bundle = BundleContentsImpl {
                items: Vec::new(),
                selected_item: -1,
            };
            for mut item in filled(items) {
                bundle.try_insert(&mut item);
            }
            (DataComponent::BundleContents, bundle.to_dyn())
        }
        "charged_projectiles" => {
            let projectiles = filled(items).filter_map(|item| item.to_nbt()).collect();
            (
                DataComponent::ChargedProjectiles,
                ChargedProjectilesImpl { projectiles }.to_dyn(),
            )
        }
        name => {
            tracing::error!("Unknown container component \"{name}\" in a loot table");
            return;
        }
    };
    set(stack, component, Some(value));
}
