//! The `filter` section of a `pack.mcmeta`: a pack can hide files of the packs below it.

use std::fs;
use std::io;
use std::path::Path;

use regex::Regex;
use serde_json::Value;
use tempfile::TempDir;
use tracing::warn;

/// One entry of `filter.block`. A missing pattern matches everything.
struct Block {
    namespace: Option<Regex>,
    path: Option<Regex>,
}

/// Vanilla `ResourceFilterSection`.
#[derive(Default)]
pub struct PackFilter(Vec<Block>);

impl PackFilter {
    /// Reads the filter of a pack. An invalid one hides nothing.
    pub fn read(pack: &Path) -> Self {
        let Ok(text) = fs::read_to_string(pack.join("pack.mcmeta")) else {
            return Self::default();
        };
        let Ok(meta) = serde_json::from_str::<Value>(&text) else {
            return Self::default();
        };
        let Some(filter) = meta.get("filter") else {
            return Self::default();
        };
        Self::parse(filter).unwrap_or_else(|| {
            warn!("The filter of the data pack {} is invalid", pack.display());
            Self::default()
        })
    }

    fn parse(filter: &Value) -> Option<Self> {
        let pattern = |entry: &Value, key| match entry.get(key) {
            Some(text) => Regex::new(text.as_str()?).ok().map(Some),
            None => Some(None),
        };
        let blocks = filter.get("block")?.as_array()?.iter().map(|entry| {
            Some(Block {
                namespace: pattern(entry, "namespace")?,
                path: pattern(entry, "path")?,
            })
        });
        blocks.collect::<Option<_>>().map(Self)
    }

    /// Vanilla compares the namespace and the path on their own, so they can match in two entries.
    fn hides(&self, namespace: &str, path: &str) -> bool {
        let matches = |pattern: Option<&Regex>, text| pattern.is_none_or(|it| it.is_match(text));
        let mut blocks = self.0.iter();
        blocks.any(|block| matches(block.namespace.as_ref(), namespace))
            && self.0.iter().any(|it| matches(it.path.as_ref(), path))
    }
}

/// A copy of a pack without the files that the packs above it hide, if they can hide any.
pub fn without_hidden(pack: &Path, above: &[PackFilter]) -> io::Result<Option<TempDir>> {
    if above.iter().all(|filter| filter.0.is_empty()) {
        return Ok(None);
    }
    let copy = tempfile::tempdir()?;
    let data = pack.join("data");
    if data.is_dir() {
        for namespace in fs::read_dir(&data)? {
            let namespace = namespace?;
            let name = namespace.file_name().to_string_lossy().into_owned();
            if namespace.path().is_dir() {
                let hides = |path: &str| above.iter().any(|filter| filter.hides(&name, path));
                let target = copy.path().join("data").join(&name);
                copy_visible(&namespace.path(), &target, "", &hides)?;
            }
        }
    }
    Ok(Some(copy))
}

fn copy_visible(
    source: &Path,
    target: &Path,
    folder: &str,
    hides: &impl Fn(&str) -> bool,
) -> io::Result<()> {
    for entry in fs::read_dir(source)? {
        let entry = entry?;
        let path = format!("{folder}{}", entry.file_name().to_string_lossy());
        let target = target.join(entry.file_name());
        if entry.path().is_dir() {
            copy_visible(&entry.path(), &target, &format!("{path}/"), hides)?;
        } else if !hides(&path) {
            if let Some(folder) = target.parent() {
                fs::create_dir_all(folder)?;
            }
            fs::copy(entry.path(), target)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pack_hides_files_of_the_packs_below() -> Result<(), Box<dyn std::error::Error>> {
        let folder = tempfile::tempdir()?;
        let write = |file: &str, text: &str| {
            let path = folder.path().join(file);
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent)?;
            }
            fs::write(path, text)
        };
        write("low/pack.mcmeta", r#"{"pack": {}}"#)?;
        write("low/data/a/function/keep.mcfunction", "")?;
        write("low/data/a/function/deep/gone.mcfunction", "")?;
        write("low/data/other/function/gone.mcfunction", "")?;
        let filter = r#"{"filter": {"block": [{"namespace": "^a$", "path": "gone\\.mc"}]}}"#;
        write("high/pack.mcmeta", filter)?;
        write(
            "wrong/pack.mcmeta",
            r#"{"filter": {"block": [{"path": "("}]}}"#,
        )?;

        let low = folder.path().join("low");
        let read = |name| PackFilter::read(&folder.path().join(name));
        assert!(without_hidden(&low, &[read("low"), read("wrong")])?.is_none());
        let copy = without_hidden(&low, &[read("low"), read("high")])?.ok_or("nothing hidden")?;
        let is_there = |file: &str| copy.path().join("data").join(file).is_file();
        assert!(is_there("a/function/keep.mcfunction"));
        assert!(!is_there("a/function/deep/gone.mcfunction"));
        assert!(is_there("other/function/gone.mcfunction"));
        Ok(())
    }
}
