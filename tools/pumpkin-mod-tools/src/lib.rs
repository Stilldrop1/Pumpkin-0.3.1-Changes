//! What authors of mods need to pack, sign and check them.
#![cfg_attr(test, allow(clippy::unwrap_used))]
pub mod package;
pub mod signing;

use pumpkin_mod_loader::declarations::DeclareError;
use pumpkin_mod_loader::package::PackageError;
use std::path::PathBuf;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum ToolError {
    #[error("{0}: {1}")]
    File(PathBuf, std::io::Error),
    #[error("{0} is a link")]
    Link(PathBuf),
    #[error("{0} has the path of your home folder in it. Build it with --remap-path-prefix")]
    Home(String),
    #[error("content in mod.toml has to be a table")]
    Content,
    #[error("a public key has 64 hexadecimal digits")]
    PublicKey,
    #[error("{0} does not have the size of a key or signature")]
    Size(PathBuf),
    #[error("the mod has no code for servers")]
    NoServerCode,
    #[error("mod.toml: {0}")]
    Read(#[from] toml::de::Error),
    #[error("mod.toml: {0}")]
    Write(#[from] toml::ser::Error),
    #[error(transparent)]
    Package(#[from] PackageError),
    #[error(transparent)]
    Archive(#[from] zip::result::ZipError),
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error(transparent)]
    Declare(Box<DeclareError>),
}
