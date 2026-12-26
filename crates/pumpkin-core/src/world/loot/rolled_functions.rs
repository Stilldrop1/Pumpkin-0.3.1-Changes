//! The loot functions that set an item's data with numbers or picks from the loot roll.
use pumpkin_data::data_component::DataComponent;
use pumpkin_data::data_component_impl::{DataComponentImpl, DyedColorImpl};
use pumpkin_data::item_stack::ItemStack;
use pumpkin_data::potion::Potion;
use pumpkin_data::tag::{RegistryKey, get_tag_values};
use pumpkin_nbt::{compound::NbtCompound, tag::NbtTag};
use pumpkin_util::random::RandomImpl;
use serde_json::Value;

use super::components::{change_list, get_compound, get_list, set, set_nbt};
use super::functions::{bare, kind, many, text};
use super::generation::{Generator, Stack};
use super::predicates::json_to_nbt;

/// The colors the 16 dyes give to leather, in the order of the dyes.
const DYE_COLORS: [i32; 16] = [
    0x00F9_FFFE,
    0x00F9_801D,
    0x00C7_4EBD,
    0x003A_B3DA,
    0x00FE_D83D,
    0x0080_C71F,
    0x00F3_8BAA,
    0x0047_4F52,
    0x009D_9D97,
    0x0016_9C9C,
    0x0089_32B8,
    0x003C_44AA,
    0x0083_5432,
    0x005E_7C16,
    0x00B0_2E26,
    0x001D_1D21,
];

/// Whether this function needs the loot roll's random numbers.
pub(super) fn needs_roll(function: &Value) -> bool {
    matches!(
        kind(function),
        "set_random_dyes"
            | "set_random_potion"
            | "set_attributes"
            | "set_custom_model_data"
            | "set_instrument"
    )
}

/// The color vanilla gives an item dyed with all of these colors.
fn mix(colors: &[i32]) -> i32 {
    let count = colors.len().max(1) as i32;
    let mut totals = [0; 3];
    let mut intensity = 0;
    for color in colors {
        let rgb = [(color >> 16) & 255, (color >> 8) & 255, color & 255];
        intensity += rgb[0].max(rgb[1]).max(rgb[2]);
        for (total, part) in totals.iter_mut().zip(rgb) {
            *total += part;
        }
    }
    let rgb = totals.map(|total| total / count);
    let average = intensity as f32 / count as f32;
    let strongest = rgb[0].max(rgb[1]).max(rgb[2]) as f32;
    let [red, green, blue] = rgb.map(|part| (part as f32 * average / strongest) as i32);
    (red << 16) | (green << 8) | blue
}

/// The potions an id, a list or a `#tag` stands for; every potion when none is named.
fn potions(options: Option<&Value>) -> Vec<String> {
    if options.is_some() {
        return named(options, RegistryKey::Potion);
    }
    (0..=u8::MAX)
        .map_while(Potion::from_id)
        .map(|potion| potion.name.to_owned())
        .collect()
}

/// The names an id, a list or a `#tag` stands for.
fn named(options: Option<&Value>, registry: RegistryKey) -> Vec<String> {
    options
        .map_or(&[][..], many)
        .iter()
        .filter_map(Value::as_str)
        .flat_map(|name| {
            name.strip_prefix('#').map_or_else(
                || vec![name.to_owned()],
                |tag| {
                    get_tag_values(registry, &format!("minecraft:{}", bare(tag)))
                        .unwrap_or_default()
                        .iter()
                        .map(|name| (*name).to_owned())
                        .collect()
                },
            )
        })
        .collect()
}

impl<R: RandomImpl> Generator<'_, '_, R> {
    /// Runs a function from [`needs_roll`]. An empty stack stays empty but uses the same numbers.
    pub(super) fn set_rolled(&mut self, function: &Value, stack: &mut Stack) {
        let mut item = stack.to_item();
        let mut count = stack.count;
        match kind(function) {
            "set_random_dyes" => {
                if self.set_random_dyes(function, &mut item) {
                    count = 1;
                }
            }
            "set_random_potion" => {
                if let Some(name) = self.pick(&potions(function.get("options"))) {
                    let mut potion = get_compound(&item, DataComponent::PotionContents);
                    potion.put_string("potion", format!("minecraft:{}", bare(&name)));
                    set_nbt(
                        &mut item,
                        DataComponent::PotionContents,
                        &NbtTag::Compound(potion),
                    );
                }
            }
            "set_instrument" => {
                let options = named(function.get("options"), RegistryKey::Instrument);
                if let Some(name) = self.pick(&options) {
                    let name = NbtTag::String(format!("minecraft:{}", bare(&name)).into());
                    set_nbt(&mut item, DataComponent::Instrument, &name);
                }
            }
            "set_attributes" => self.set_attributes(function, &mut item),
            _ => self.set_custom_model_data(function, &mut item),
        }
        if !stack.is_empty() {
            stack.change_item(|own| *own = item);
            stack.count = count;
        }
    }

    fn pick<T: Clone>(&mut self, values: &[T]) -> Option<T> {
        let count = i32::try_from(values.len())
            .ok()
            .filter(|count| *count > 0)?;
        values
            .get(self.rng.next_bounded_i32(count) as usize)
            .cloned()
    }

    /// Dyes the item. Vanilla then gives back only one, which `true` stands for.
    fn set_random_dyes(&mut self, function: &Value, item: &mut ItemStack) -> bool {
        let rolls = function
            .get("number_of_dyes")
            .map_or(0, |number| self.roll().int(number));
        if rolls <= 0 {
            return false;
        }
        let mut colors: Vec<i32> = item
            .get_data_component::<DyedColorImpl>()
            .map(|dyed| dyed.rgb)
            .into_iter()
            .collect();
        for _ in 0..rolls {
            colors.extend(self.pick(&DYE_COLORS));
        }
        let rgb = mix(&colors);
        set(
            item,
            DataComponent::DyedColor,
            Some(DyedColorImpl { rgb }.to_dyn()),
        );
        true
    }

    fn set_attributes(&mut self, function: &Value, item: &mut ItemStack) {
        let mut list = if function.get("replace") == Some(&Value::Bool(false)) {
            get_list(item, DataComponent::AttributeModifiers)
        } else {
            Vec::new()
        };
        for modifier in function.get("modifiers").map_or(&[][..], many) {
            let slots: Vec<_> = modifier
                .get("slot")
                .map_or(&[][..], many)
                .iter()
                .filter_map(Value::as_str)
                .collect();
            let (Some(slot), Some(id), Some(attribute), Some(operation)) = (
                self.pick(&slots),
                text(modifier, "id"),
                text(modifier, "attribute"),
                text(modifier, "operation"),
            ) else {
                continue;
            };
            let amount = modifier
                .get("amount")
                .map_or(0.0, |amount| self.roll().float(amount));
            let same = |tag: &NbtTag, key: &str, name: &str| {
                tag.extract_compound()
                    .and_then(|compound| compound.get_string(key))
                    .is_some_and(|own| bare(own) == bare(name))
            };
            list.retain(|own| !(same(own, "id", id) && same(own, "type", attribute)));
            let mut entry = NbtCompound::new();
            entry.put_string("type", format!("minecraft:{}", bare(attribute)));
            entry.put_string("slot", slot.to_owned());
            entry.put_string("id", id.to_owned());
            entry.put_double("amount", f64::from(amount));
            entry.put_string("operation", operation.to_owned());
            list.push(NbtTag::Compound(entry));
        }
        set_nbt(item, DataComponent::AttributeModifiers, &NbtTag::List(list));
    }

    fn set_custom_model_data(&mut self, function: &Value, item: &mut ItemStack) {
        let mut model = get_compound(item, DataComponent::CustomModelData);
        for key in ["floats", "flags", "strings", "colors"] {
            let Some(change) = function.get(key) else {
                continue;
            };
            let values = change
                .get("values")
                .map_or(&[][..], many)
                .iter()
                .filter_map(|value| match (key, value) {
                    ("floats", value) => Some(NbtTag::Float(self.roll().float(value))),
                    ("colors", Value::Array(parts)) => {
                        let part = |index: usize| {
                            let part = parts.get(index).and_then(Value::as_f64).unwrap_or(0.0);
                            (part * 255.0).floor() as i32 & 255
                        };
                        Some(NbtTag::Int(
                            (255 << 24) | (part(0) << 16) | (part(1) << 8) | part(2),
                        ))
                    }
                    ("colors", value) => Some(NbtTag::Int(self.roll().int(value))),
                    (_, value) => json_to_nbt(value),
                })
                .collect();
            let original = model.get_list(key).unwrap_or_default();
            let changed = change_list(change, original, values, usize::MAX);
            model.put_list(key, changed);
        }
        set_nbt(
            item,
            DataComponent::CustomModelData,
            &NbtTag::Compound(model),
        );
    }
}
