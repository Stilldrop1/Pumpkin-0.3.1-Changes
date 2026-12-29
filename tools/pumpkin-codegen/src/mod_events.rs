//! The events of plugins as types for `pumpkin-mod-sdk`.
//!
//! `mod-events` writes the file, and a test checks that it is current. The fields and names have
//! to be the same as those that `#[derive(Event)]` in `pumpkin-macros` gives to mods.
use heck::ToSnakeCase;
use quote::ToTokens;
use std::collections::BTreeMap;
use std::error::Error;
use std::fs;
use std::path::Path;
use syn::{Attribute, Expr, Field, Item, ItemStruct, Lit, Meta, Type};

const EVENTS: &str = "../../crates/pumpkin-core/src/plugin/api/events";
const OUT_FILE: &str = "../../crates/pumpkin-mod-sdk/src/generated/events.rs";
const HEADER: &str = "\
/* This file is generated. Do not edit manually. */
use crate::types::{Id, Pos, Stack, State, Text, Vec3};
use crate::{Event, Fixed, record};
use alloc::string::String;
use alloc::vec::Vec;
";

pub fn write() -> Result<(), Box<dyn Error>> {
    Ok(fs::write(OUT_FILE, build()?)?)
}

fn build() -> Result<String, Box<dyn Error>> {
    let mut events = BTreeMap::new();
    collect(Path::new(EVENTS), &mut events)?;
    let events: String = events.into_values().collect();
    Ok(format!("{HEADER}{events}"))
}

fn collect(folder: &Path, events: &mut BTreeMap<String, String>) -> Result<(), Box<dyn Error>> {
    for entry in fs::read_dir(folder)? {
        let path = entry?.path();
        if path.is_dir() {
            collect(&path, events)?;
            continue;
        }
        for item in syn::parse_file(&fs::read_to_string(&path)?)?.items {
            let Item::Struct(event) = item else { continue };
            if event.attrs.iter().any(is_event) {
                let written = write_event(&event).map_err(|problem| {
                    format!("{} in {}: {problem}", event.ident, path.display())
                })?;
                events.insert(event.ident.to_string(), written);
            }
        }
    }
    Ok(())
}

fn is_event(attribute: &Attribute) -> bool {
    let Meta::List(list) = &attribute.meta else {
        return false;
    };
    let mut names = list.tokens.clone().into_iter();
    attribute.path().is_ident("derive") && names.any(|name| name.to_string() == "Event")
}

fn has(attributes: &[Attribute], word: &str) -> bool {
    attributes.iter().any(|attribute| {
        attribute.path().is_ident("event")
            && matches!(&attribute.meta, Meta::List(list)
                if list.tokens.to_string().split(' ').any(|token| token.trim_matches('"') == word))
    })
}

fn write_event(event: &ItemStruct) -> Result<String, String> {
    let own = event.ident.to_string();
    let short = own.strip_suffix("Event").unwrap_or(&own);
    let name = format!("pumpkin:{}", short.to_snake_case());
    let fixed = has(&event.attrs, "cancel_only");
    let selective = has(&event.attrs, "selective");
    let docs = docs(&event.attrs, "    ");
    let mut fields = String::new();
    for field in &event.fields {
        let can_change = !fixed && (!selective || has(&field.attrs, "writable"));
        fields += &write_field(field, can_change)?;
    }
    if event.attrs.iter().any(|a| a.path().is_ident("cancellable")) {
        fields += "        /// Whether it was refused so far. Answer to change this.\n";
        fields += "        pub cancelled: Fixed<bool>,\n";
    }
    Ok(format!(
        "
record! {{
{docs}    pub struct {short} {{
{fields}    }}
}}

impl Event for {short} {{
    const NAME: &'static str = \"{name}\";
}}
"
    ))
}

/// The first paragraph, without links.
fn docs(attributes: &[Attribute], space: &str) -> String {
    let lines = attributes.iter().filter_map(|attribute| {
        if let Meta::NameValue(doc) = &attribute.meta
            && doc.path.is_ident("doc")
            && let Expr::Lit(text) = &doc.value
            && let Lit::Str(text) = &text.lit
        {
            Some(text.value())
        } else {
            None
        }
    });
    let lines = lines.take_while(|line| !line.trim().is_empty());
    let lines = lines.map(|line| line.replace("[`", "`").replace("`]", "`"));
    lines.map(|line| format!("{space}///{line}\n")).collect()
}

fn write_field(field: &Field, can_change: bool) -> Result<String, String> {
    let written = field.ty.to_token_stream().to_string().replace(' ', "");
    let Some((mut kind, replaceable)) = field_type(&written) else {
        return if written.contains("dynstd::any::Any") {
            // Mods get nothing for it.
            Ok(String::new())
        } else {
            Err(format!("no type for mods for {written}"))
        };
    };
    if !(can_change && replaceable) {
        kind = format!("Fixed<{kind}>");
    }
    let name = field.ident.as_ref().ok_or("a field has no name")?;
    let docs = docs(&field.attrs, "        ");
    Ok(format!("{docs}        pub {name}: {kind},\n"))
}

/// The type for mods, and whether a mod can put another value there.
fn field_type(kind: &str) -> Option<(String, bool)> {
    for outer in ["Option<", "Vec<"] {
        if let Some(inner) = kind.strip_prefix(outer) {
            let (inner, replaceable) = field_type(inner.strip_suffix('>')?)?;
            return Some((format!("{outer}{inner}>"), replaceable));
        }
    }
    if let Some(parts) = kind.strip_prefix('(').and_then(|k| k.strip_suffix(')')) {
        let (first, second) = parts.split_once(',')?;
        let ((first, a), (second, b)) = (field_type(first)?, field_type(second)?);
        return Some((format!("({first}, {second})"), a && b));
    }
    let kind = kind.rsplit_once("::").map_or(kind, |(path, last)| {
        // Only the path of the type itself, not the one of an argument.
        if path.contains('<') { kind } else { last }
    });
    let (kind, replaceable) = match kind {
        "i32" | "u32" | "i64" | "u64" | "u8" | "u16" | "i16" | "f32" | "f64" | "bool"
        | "String" => (kind, true),
        "usize" => ("u64", true),
        "Uuid" => ("Id", true),
        "BlockPos" | "[i32;3]" => ("Pos", true),
        "Vector3<f64>" => ("Vec3", true),
        "Vector2<i32>" => ("(i32, i32)", true),
        "ItemStack" => ("Stack", true),
        "TextComponent" => ("Text", true),
        "BlockStateId" => ("State", true),
        "Bytes" => ("Vec<u8>", true),
        "GameMode" => ("u8", true),
        "&'staticBlock" | "&'staticEntityType" | "&'staticEnchantment" => ("String", true),
        "Arc<Player>" | "Arc<dynEntityBase>" => ("Id", false),
        "Arc<ChunkData>" => ("(i32, i32)", false),
        "Arc<RwLock<ChunkData>>" => ("Option<(i32, i32)>", false),
        // Names.
        "Arc<World>"
        | "SocketAddr"
        | "DamageType"
        | "Dialog"
        | "BlockDirection"
        | "WindowType"
        | "Hand"
        | "JavaMinecraftVersion"
        | "BedrockMinecraftVersion"
        | "ConnectionState"
        | "ActionType"
        | "ClickType"
        | "DyeColor"
        | "TargetReason"
        | "PlayerFishState"
        | "InteractAction"
        | "TeleportCause"
        | "PlayerAnimationType"
        | "LoadType"
        | "ServerListPingAddress"
        | "CauldronChangeReason"
        | "PortalType"
        | "TreeType"
        | "LoginResult"
        | "RespawnPlace" => ("String", false),
        _ => return None,
    };
    Some((kind.to_owned(), replaceable))
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_events_for_mods_are_current() {
        // Run `cargo run --locked -p pumpkin-codegen -- mod-events` if this fails.
        let written = std::fs::read_to_string(super::OUT_FILE).unwrap();
        assert!(written.replace('\r', "") == super::build().unwrap());
    }
}
