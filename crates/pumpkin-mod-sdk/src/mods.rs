//! What mods do for each other, and what the owner of the server set for them.
use crate::request::{Request, path};
use crate::{Data, Input, Result, Status, host};
use alloc::borrow::ToOwned;
use alloc::string::String;
use alloc::vec::Vec;

const CALL: u32 = 32;
const READ_SETTING: u32 = 33;
const READ_LIST: u32 = 34;

/// Calls a function of a mod that loaded earlier, so name it as a dependency.
///
/// Fails with [`Status::InvalidTarget`] if it is not there and [`Status::Denied`] if the mod
/// returned an error.
pub fn call<T: Data>(function: &str, data: &impl Data) -> Result<T> {
    Request::default().text(function).with(data).ask(CALL)
}

/// The entries of a list with their names.
pub fn list<T: Data>(name: &str) -> Result<Vec<(String, T)>> {
    let mut entries = Vec::new();
    for index in 0u32.. {
        let entry = Request::default().text(name).with(&index).call(READ_LIST);
        let entry = match entry {
            Err(Status::InvalidTarget) => break,
            entry => entry?,
        };
        let mut entry = Input::new(&entry);
        entries.push((entry.read()?, T::from_bytes(entry.rest())?));
    }
    Ok(entries)
}

/// A setting that this mod declared as a flag.
pub fn flag(name: &str) -> Result<bool> {
    bool::from_bytes(&setting(name)?)
}

/// A setting that this mod declared as a number.
pub fn number(name: &str) -> Result<i64> {
    i64::from_bytes(&setting(name)?)
}

/// A setting that this mod declared as a choice.
pub fn choice(name: &str) -> Result<String> {
    let value = setting(name)?;
    let value = core::str::from_utf8(&value).map_err(|_| Status::Malformed)?;
    Ok(value.to_owned())
}

fn setting(name: &str) -> Result<Vec<u8>> {
    host::call(READ_SETTING, path(name).as_bytes())
}
