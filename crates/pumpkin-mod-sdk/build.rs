//! Encodes the interface, which the linker needs to make a component.
use std::path::Path;
use std::{env, error::Error, fs};
use wit_component::{StringEncoding, metadata};
use wit_parser::Resolve;

const INTERFACE: &str = "wit/mod.wit";

fn main() -> Result<(), Box<dyn Error>> {
    println!("cargo::rerun-if-changed={INTERFACE}");
    let mut interface = Resolve::default();
    let package = interface.push_str(INTERFACE, &fs::read_to_string(INTERFACE)?)?;
    let world = interface.select_world(&[package], Some("server"))?;
    let encoded = metadata::encode(&interface, world, StringEncoding::UTF8, None, false)?;
    let folder = env::var("OUT_DIR")?;
    fs::write(Path::new(&folder).join("interface.bin"), encoded)?;
    Ok(())
}
