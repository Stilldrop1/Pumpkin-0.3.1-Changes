//! What mods added to a world of the modded 0.3.0 builds, which kept no list of it.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File};
use std::io::Cursor;
use std::path::{Path, PathBuf};

use pumpkin_nbt::deserializer::{NbtReadHelperJava, NbtStreamReader};
use pumpkin_nbt::{
    COMPOUND_ID, Nbt, NbtCompound, nbt_compress::read_gzip_compound_tag, tag::NbtTag,
};
use tracing::warn;

use super::RegionFile;
use super::converter::{ChunkConversionError, discover_dimension_folders, parse_region_file_name};
use crate::chunk::format::anvil::CHUNK_COUNT;
use crate::chunk::format::{anvil_in_pump, pump::PumpFile};

/// The names of blocks and items that are not from vanilla.
#[derive(Default, Debug, PartialEq, Eq)]
pub struct OldNames {
    /// The properties of each block, with the values that were seen.
    pub blocks: BTreeMap<String, BTreeMap<String, BTreeSet<String>>>,
    pub items: BTreeSet<String>,
}

impl OldNames {
    /// Looks through the chunks, the entities and the players of a world.
    pub fn read(world: &Path) -> Result<Self, ChunkConversionError> {
        let mut names = Self::default();
        for dimension in discover_dimension_folders(world) {
            for folder in ["region", "entities"] {
                for file in files(&dimension.join(folder))? {
                    names.read_region(&file)?;
                }
            }
        }
        for file in files(&world.join("players").join("data"))? {
            match read_gzip_compound_tag(File::open(&file)?) {
                Ok(player) => names.read_compound(&player),
                Err(error) => warn!("{} could not be read: {error}", file.display()),
            }
        }
        Ok(names)
    }

    fn read_region(&mut self, file: &Path) -> Result<(), ChunkConversionError> {
        let name = file.file_name().and_then(|name| name.to_str());
        let Some((position, _)) = name.and_then(parse_region_file_name) else {
            return Ok(());
        };
        if file.extension().is_none_or(|extension| extension != "pump") {
            return Ok(());
        }
        let region = PumpFile::open(file, position)?;
        for index in 0..CHUNK_COUNT {
            if let Some(raw) = region.read_chunk(index)? {
                self.read_payload(&PumpFile::decode_chunk(raw)?);
            }
        }
        Ok(())
    }

    /// Chunks in the format of 0.3.1 are not from those builds.
    fn read_payload(&mut self, payload: &[u8]) {
        let data = anvil_in_pump(payload).unwrap_or(payload);
        if data.first() != Some(&COMPOUND_ID) {
            return;
        }
        let mut cursor = Cursor::new(data);
        let mut reader = NbtReadHelperJava::new(NbtStreamReader(&mut cursor));
        let nbt = if data.starts_with(&[COMPOUND_ID, 0, 0]) {
            Nbt::read(&mut reader)
        } else {
            Nbt::read_unnamed(&mut reader)
        };
        if let Ok(nbt) = nbt {
            self.read_compound(&nbt.root_tag);
        }
    }

    fn read_compound(&mut self, compound: &NbtCompound) {
        if let Some(name) = compound.get_string("id").filter(|name| from_mod(name))
            && compound.get("count").is_some()
        {
            self.items.insert(name.to_owned());
        }
        for (key, tag) in &compound.child_tags {
            match tag {
                NbtTag::List(list) if &**key == "palette" => self.read_palette(list),
                _ => self.read_tag(tag),
            }
        }
    }

    fn read_tag(&mut self, tag: &NbtTag) {
        match tag {
            NbtTag::Compound(compound) => self.read_compound(compound),
            NbtTag::List(list) => list.iter().for_each(|tag| self.read_tag(tag)),
            _ => {}
        }
    }

    fn read_palette(&mut self, palette: &[NbtTag]) {
        for entry in palette {
            let NbtTag::Compound(entry) = entry else {
                continue;
            };
            let Some(name) = entry.get_string("Name").filter(|name| from_mod(name)) else {
                continue;
            };
            let block = self.blocks.entry(name.to_owned()).or_default();
            if let Some(properties) = entry.get_compound("Properties") {
                for (key, value) in &properties.child_tags {
                    if let NbtTag::String(value) = value {
                        let values = block.entry(key.to_string()).or_default();
                        values.insert(value.to_string());
                    }
                }
            }
        }
    }
}

fn from_mod(name: &str) -> bool {
    let namespace = name.split_once(':').map(|(namespace, _)| namespace);
    namespace.is_some_and(|namespace| namespace != "minecraft")
}

fn files(folder: &Path) -> std::io::Result<Vec<PathBuf>> {
    if !folder.is_dir() {
        return Ok(Vec::new());
    }
    let files = fs::read_dir(folder)?.map(|entry| Ok(entry?.path()));
    files.collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blocks_and_items_of_mods_are_found() {
        let compound = |tags: &[(&str, NbtTag)]| {
            let mut compound = NbtCompound::new();
            for (name, tag) in tags {
                compound.put(name, tag.clone());
            }
            NbtTag::Compound(compound)
        };
        let text = |text: &str| NbtTag::String(text.into());
        let block = |name, lit| {
            let properties = compound(&[("lit", text(lit))]);
            compound(&[("Name", text(name)), ("Properties", properties)])
        };
        let palette = NbtTag::List(vec![
            block("kit:lamp", "true"),
            block("minecraft:furnace", "true"),
            block("kit:lamp", "false"),
        ]);
        let item = |name| compound(&[("id", text(name)), ("count", NbtTag::Int(2))]);
        let chest = compound(&[
            ("id", text("kit:chest")),
            (
                "Items",
                NbtTag::List(vec![item("kit:gear"), item("minecraft:stone")]),
            ),
        ]);
        let chunk = compound(&[
            ("palette", palette),
            ("block_entities", NbtTag::List(vec![chest])),
        ]);

        let mut names = OldNames::default();
        names.read_tag(&chunk);
        assert_eq!(names.items, BTreeSet::from(["kit:gear".to_owned()]));
        assert_eq!(names.blocks.len(), 1);
        let values: Vec<_> = names.blocks["kit:lamp"]["lit"].iter().collect();
        assert_eq!(values, ["false", "true"]);
    }
}
