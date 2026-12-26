//! Reads the packages of mods and runs them.
#![cfg_attr(test, allow(clippy::unwrap_used))]
pub mod acquisition;
pub mod declarations;
pub mod host;
pub mod package;
pub mod profile_store;
pub mod runtime;
pub mod server_plan;
pub mod settings;
pub mod startup;
#[cfg(test)]
mod test_guest;
