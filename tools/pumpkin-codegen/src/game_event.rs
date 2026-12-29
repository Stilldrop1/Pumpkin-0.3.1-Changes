use std::fs;

use heck::ToPascalCase;
use proc_macro2::TokenStream;
use quote::{format_ident, quote};

#[derive(serde::Deserialize)]
pub(crate) struct GameEvent {
    pub(crate) name: String,
    notification_radius: i32,
    vibration_frequency: u8,
}

/// Generates game events and their listener position source types.
pub fn build() -> TokenStream {
    let game_events: Vec<GameEvent> =
        serde_json::from_str(&fs::read_to_string("../../assets/game_event.json").unwrap())
            .expect("Failed to parse game_event.json");
    let position_source_types: Vec<String> = serde_json::from_str(
        &fs::read_to_string("../../assets/position_source_type.json").unwrap(),
    )
    .expect("Failed to parse position_source_type.json");
    let position_source_variants = crate::array_to_tokenstream(&position_source_types);

    let mut variants = TokenStream::new();
    let mut from_name_match = TokenStream::new();
    let mut to_name_match = TokenStream::new();
    let mut radius_match = TokenStream::new();
    let mut frequency_match = TokenStream::new();
    let mut id_match = TokenStream::new();

    for (id, definition) in (0u16..).zip(&game_events) {
        let event = &definition.name;
        let radius = definition.notification_radius;
        let frequency = definition.vibration_frequency;
        let ident = format_ident!("{}", event.to_pascal_case());
        let namespaced = format!("minecraft:{event}");
        variants.extend(quote! {
            #ident,
        });
        from_name_match.extend(quote! {
            #event | #namespaced => Some(Self::#ident),
        });
        to_name_match.extend(quote! {
            Self::#ident => #event,
        });
        id_match.extend(quote! { Self::#ident => Some(#id), });
        radius_match.extend(quote! { Self::#ident => #radius, });
        frequency_match.extend(quote! { Self::#ident => #frequency, });
    }

    quote! {
        use crate::own_game_events::OwnGameEvent;

        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        #[repr(i32)]
        pub enum PositionSourceType {
            #position_source_variants
        }

        impl PositionSourceType {
            #[must_use]
            pub const fn to_id(self) -> i32 {
                self as i32
            }
        }

        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        pub enum GameEvent {
            #variants
            /// One from a data pack.
            Own(&'static OwnGameEvent),
        }

        impl GameEvent {
            /// The number in the vanilla registry.
            #[must_use]
            pub const fn id(self) -> Option<u16> {
                match self { #id_match Self::Own(_) => None, }
            }

            #[must_use]
            pub const fn notification_radius(self) -> i32 {
                match self { #radius_match Self::Own(own) => own.radius, }
            }

            #[must_use]
            pub const fn vibration_frequency(self) -> u8 {
                match self { #frequency_match Self::Own(own) => own.frequency, }
            }

            #[must_use]
            pub const fn name(&self) -> &'static str {
                match self {
                    #to_name_match
                    Self::Own(own) => own.name,
                }
            }

            #[must_use]
            pub fn from_name(name: &str) -> Option<Self> {
                match name {
                    #from_name_match
                    _ => crate::own_game_events::by_name(name).map(Self::Own),
                }
            }
        }
    }
}
