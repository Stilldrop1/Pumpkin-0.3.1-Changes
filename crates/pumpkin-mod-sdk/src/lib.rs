//! What mods for a Pumpkin server are written with.
//!
//! A mod is a library for `wasm32-wasip2` without the standard library:
//!
//! ```ignore
//! #![no_std]
//! use pumpkin_mod_sdk::{Mod, Result, export_mod};
//!
//! struct Lamps;
//!
//! impl Mod for Lamps {
//!     fn declare() -> Result {
//!         Ok(())
//!     }
//! }
//!
//! export_mod!(Lamps);
//! ```
//!
//! `GUIDE.md` shows how to get from there to a mod on a server. The module `how_to` has short
//! answers for common things, and says what each error means.
#![no_std]

#[doc(hidden)]
pub extern crate alloc;
#[cfg(not(target_family = "wasm"))]
extern crate std;

pub mod changes;
mod data;
pub mod declare;
/// How to do common things, and what the errors mean.
#[doc = include_str!("../HOWTO.md")]
pub mod how_to {}
pub mod event;
#[cfg(target_family = "wasm")]
#[allow(unsafe_code)]
mod heap;
pub mod hook;
pub mod host;
pub mod mods;
mod request;
pub mod save;
pub mod server;
mod status;
pub mod stores;
pub mod tasks;
pub mod types;

pub use data::{Data, Fixed, Input};
pub use event::{Answer, Event};
pub use status::{Result, Status};

use alloc::vec::Vec;

/// The code of a mod.
///
/// The `name` is always the one that the mod declared, such as `lamps:on_click`. A function that
/// returns an error changes nothing, and the error is written to the log of the server.
pub trait Mod {
    /// Says what the mod adds. This runs once, when the server starts, and it can not ask the
    /// server for anything else.
    fn declare() -> Result;

    /// Something happened that a listener of the mod waits for.
    fn on_event(_name: &str, _data: Input<'_>) -> Result {
        Ok(())
    }

    /// Something is about to happen, and the listeners can change it or say yes or no. The data
    /// starts with the answer so far. The reply is the new answer, and then the new data if the mod
    /// changes it.
    fn on_question(_name: &str, mut data: Input<'_>) -> Result<Vec<u8>> {
        // The answer stays.
        Ok(data.take(1)?.to_vec())
    }

    /// Another mod calls a function.
    fn on_call(_name: &str, _data: Input<'_>) -> Result<Vec<u8>> {
        Err(Status::Unsupported)
    }

    /// A task that the mod planned is due.
    fn on_task(_name: &str, _data: Input<'_>) -> Result {
        Ok(())
    }

    /// Someone used a command.
    fn on_command(_name: &str, _data: Input<'_>) -> Result<Vec<u8>> {
        Ok(Vec::new())
    }

    /// Something happens to a block, item or other thing of the mod. The data starts with what it
    /// is. An empty reply means that the game goes on as usual.
    fn on_hook(_name: &str, _data: Input<'_>) -> Result<Vec<u8>> {
        Ok(Vec::new())
    }
}

/// For [`export_mod`]. The number that the server gets for a result.
#[doc(hidden)]
#[must_use]
pub const fn number(result: Result) -> u32 {
    match result {
        Ok(()) => 0,
        Err(Status::Fatal) => 2,
        Err(_) => 1,
    }
}

/// For [`export_mod`].
#[doc(hidden)]
pub fn run(function: impl FnOnce(&str, Input<'_>) -> Result) -> Result {
    let request = host::request();
    let mut data = Input::new(&request);
    let name = data.text()?;
    function(name, data)
}

/// For [`export_mod`].
#[doc(hidden)]
pub fn answer(function: impl FnOnce(&str, Input<'_>) -> Result<Vec<u8>>) -> Result {
    run(|name, data| host::reply(&function(name, data)?))
}

/// For [`export_mod`]. Tells the linker what the interface looks like.
#[doc(hidden)]
pub const INTERFACE: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/interface.bin"));

/// For [`export_mod`]. The bytes as an array, which a part of the file has to be.
#[doc(hidden)]
#[must_use]
pub const fn array<const N: usize>(bytes: &[u8]) -> [u8; N] {
    let mut array = [0; N];
    let mut index = 0;
    while index < N {
        array[index] = bytes[index];
        index += 1;
    }
    array
}

/// Makes a type with [`Mod`] the mod of this library. Use it once.
#[macro_export]
macro_rules! export_mod {
    ($code:ty) => {
        // So that the type is also used where nothing is exported.
        const _: fn() -> $crate::Result = <$code as $crate::Mod>::declare;

        #[cfg(target_family = "wasm")]
        const _: () = {
            use $crate::Mod;

            #[used]
            #[unsafe(link_section = "component-type:pumpkin-mod")]
            static INTERFACE: [u8; $crate::INTERFACE.len()] = $crate::array($crate::INTERFACE);

            #[unsafe(export_name = "declare")]
            extern "C" fn declare() -> u32 {
                $crate::number(<$code>::declare())
            }
            #[unsafe(export_name = "on-event")]
            extern "C" fn on_event() -> u32 {
                $crate::number($crate::run(<$code>::on_event))
            }
            #[unsafe(export_name = "on-question")]
            extern "C" fn on_question() -> u32 {
                $crate::number($crate::answer(<$code>::on_question))
            }
            #[unsafe(export_name = "on-call")]
            extern "C" fn on_call() -> u32 {
                $crate::number($crate::answer(<$code>::on_call))
            }
            #[unsafe(export_name = "on-task")]
            extern "C" fn on_task() -> u32 {
                $crate::number($crate::run(<$code>::on_task))
            }
            #[unsafe(export_name = "on-command")]
            extern "C" fn on_command() -> u32 {
                $crate::number($crate::answer(<$code>::on_command))
            }
            #[unsafe(export_name = "on-hook")]
            extern "C" fn on_hook() -> u32 {
                $crate::number($crate::answer(<$code>::on_hook))
            }
        };
    };
}

#[cfg(test)]
mod tests {
    use crate::{Data, Status};
    use alloc::string::String;
    use alloc::vec::Vec;

    #[test]
    fn values_have_the_form_that_the_server_reads() {
        let value = (
            Some(String::from("hi")),
            (7u16, true, -1i32),
            Vec::from([2u8]),
        );
        let bytes = value.bytes();
        let expected = b"\x01\0\0\0\x02hi\0\x07\x01\xff\xff\xff\xff\0\0\0\x01\x02";
        assert_eq!(bytes, expected);
        assert_eq!(Data::from_bytes(&bytes), Ok(value));

        // The list says that it has more than there is.
        let long = Vec::<String>::from_bytes(&[255; 8]);
        assert_eq!(long, Err(Status::Malformed));
        assert_eq!(bool::from_bytes(&[2]), Err(Status::Malformed));
        assert_eq!(u8::from_bytes(&[1, 2]), Err(Status::Malformed));
    }
}
