//! Describes a dialog that the server sends as NBT to plugins.

use std::sync::Arc;

use pumpkin_data::item::Item;
use pumpkin_nbt::{compound::NbtCompound, tag::NbtTag};
use pumpkin_protocol::java::client::dialog::{
    ActionButton, Dialog, DialogAction, DialogBody, DialogInput,
};
use pumpkin_util::text::TextComponent;

use super::DialogShowEvent;
use crate::entity::player::Player;

/// Whether a plugin stops this dialog from being shown to the player.
pub fn dialog_cancelled_by_plugin(player: &Arc<Player>, dialog: &NbtCompound) -> bool {
    player
        .world()
        .cancelled_by_plugin(|| DialogShowEvent::new(player.clone(), dialog_from_nbt(dialog)))
}

fn dialog_from_nbt(nbt: &NbtCompound) -> Dialog {
    let buttons = ["action", "yes", "no"]
        .into_iter()
        .filter_map(|name| nbt.get_compound(name))
        .chain(compounds(nbt, "actions"))
        .map(button)
        .collect();
    Dialog {
        r#type: kind(nbt).to_owned(),
        title: text(nbt, "title"),
        body: compounds(nbt, "body").filter_map(body).collect(),
        inputs: compounds(nbt, "inputs").filter_map(input).collect(),
        buttons,
        links: Vec::new(),
        exit_action: nbt.get_compound("exit_action").map(action),
        after_action: nbt.get_string("after_action").map(str::to_owned),
        can_close_with_escape: nbt.get_bool("can_close_with_escape").unwrap_or(true),
        external_title: optional_text(nbt, "external_title"),
    }
}

/// A list of compounds, which can also be written as one compound.
fn compounds<'a>(nbt: &'a NbtCompound, name: &str) -> impl Iterator<Item = &'a NbtCompound> {
    let (list, single) = match nbt.get(name) {
        Some(NbtTag::List(list)) => (list.as_slice(), None),
        Some(NbtTag::Compound(compound)) => (&[][..], Some(compound)),
        _ => (&[][..], None),
    };
    list.iter()
        .filter_map(NbtTag::extract_compound)
        .chain(single)
}

fn kind(nbt: &NbtCompound) -> &str {
    nbt.get_string("type").unwrap_or_default()
}

fn optional_text(nbt: &NbtCompound, name: &str) -> Option<TextComponent> {
    nbt.get(name).map(TextComponent::from_nbt)
}

fn text(nbt: &NbtCompound, name: &str) -> TextComponent {
    optional_text(nbt, name).unwrap_or_else(TextComponent::empty)
}

fn body(nbt: &NbtCompound) -> Option<DialogBody> {
    match kind(nbt).trim_start_matches("minecraft:") {
        "plain_message" => Some(DialogBody::PlainMessage {
            contents: text(nbt, "contents"),
        }),
        "item" => {
            let item = nbt.get("item")?;
            let id = item
                .extract_string()
                .or_else(|| item.extract_compound()?.get_string("id"))?;
            let item = Item::from_registry_key(id.trim_start_matches("minecraft:"))?;
            Some(DialogBody::Item {
                item: i32::from(item.id),
            })
        }
        _ => None,
    }
}

fn input(nbt: &NbtCompound) -> Option<DialogInput> {
    let label = text(nbt, "label");
    let number = |name| nbt.get_numeric_float(name);
    match kind(nbt).trim_start_matches("minecraft:") {
        "boolean" => Some(DialogInput::Boolean {
            label,
            default_value: nbt.get_bool("initial").unwrap_or(false),
        }),
        "text" => Some(DialogInput::Text {
            label,
            placeholder: TextComponent::empty(),
            default_value: nbt.get_string("initial").unwrap_or_default().to_owned(),
        }),
        "number_range" => {
            let (min, max) = (number("start")?, number("end")?);
            Some(DialogInput::NumberRange {
                label,
                min,
                max,
                initial: number("initial").unwrap_or(f32::midpoint(min, max)),
                step: number("step").unwrap_or(0.0),
                label_format: nbt.get_string("label_format").map(str::to_owned),
            })
        }
        "single_option" => {
            let options = nbt.get_list("options").unwrap_or_default();
            let initial = options.iter().position(|option| {
                option
                    .extract_compound()
                    .is_some_and(|option| option.get_bool("initial").unwrap_or(false))
            });
            Some(DialogInput::SingleOption {
                label,
                options: options.iter().map(option_text).collect(),
                initial_index: initial.unwrap_or(0) as u32,
            })
        }
        _ => None,
    }
}

/// An option is its id, or a compound that may add a text to show.
fn option_text(option: &NbtTag) -> TextComponent {
    match option {
        NbtTag::Compound(option) => {
            optional_text(option, "display").unwrap_or_else(|| text(option, "id"))
        }
        id => TextComponent::from_nbt(id),
    }
}

fn button(nbt: &NbtCompound) -> ActionButton {
    ActionButton {
        text: text(nbt, "label"),
        tooltip: optional_text(nbt, "tooltip"),
        width: nbt
            .get_numeric_int("width")
            .and_then(|width| u32::try_from(width).ok()),
        action: action(nbt),
    }
}

/// Buttons that neither open a page nor are custom are given with their action type as id.
fn action(button: &NbtCompound) -> DialogAction {
    let action = button.get_compound("action");
    let kind = action.map_or("", kind).trim_start_matches("minecraft:");
    let field = |name| {
        action
            .and_then(|action| action.get_string(name))
            .map(str::to_owned)
    };
    match (kind, field("url"), field("id")) {
        ("open_url", Some(url), _) => DialogAction::OpenUrl { url },
        ("custom" | "dynamic/custom", _, Some(id)) => DialogAction::Custom { id, payload: None },
        _ => DialogAction::Custom {
            id: kind.to_owned(),
            payload: None,
        },
    }
}
