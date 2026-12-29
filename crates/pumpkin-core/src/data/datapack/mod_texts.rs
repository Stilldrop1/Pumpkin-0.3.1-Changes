//! Reads the texts of mods, for all that the server writes itself.
use super::read_json_file;
use crate::mods::ModPack;
use pumpkin_util::translation::{Locale, add_translation};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use tracing::warn;

/// Bedrock clients and the console do not have the files of mods, so the server puts the texts of
/// `data/<namespace>/lang/<language>.json` in place of their keys.
pub(super) fn load(packs: &[ModPack]) {
    for pack in packs {
        for namespace in files_in(&pack.root.join("data")) {
            for file in files_in(&namespace.join("lang")) {
                if let Err(error) = load_file(&file) {
                    warn!("The mod {}: {}: {error}", pack.id, file.display());
                }
            }
        }
    }
}

fn files_in(folder: &Path) -> Vec<PathBuf> {
    let entries = fs::read_dir(folder).into_iter().flatten().flatten();
    entries.map(|entry| entry.path()).collect()
}

fn load_file(file: &Path) -> Result<(), String> {
    let name = file.file_stem().and_then(|name| name.to_str());
    let language = name.and_then(|name| name.parse::<Locale>().ok());
    let language = language.ok_or("the name of the file is not a language")?;
    let text = read_json_file(file).map_err(|error| error.to_string())?;
    let texts: HashMap<String, String> =
        serde_json::from_str(&text).map_err(|error| error.to_string())?;
    for (key, text) in texts {
        add_translation("minecraft".to_owned(), key, text, language);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use pumpkin_util::text::TextComponent;

    #[test]
    fn the_server_knows_the_texts_of_mods() -> std::io::Result<()> {
        let folder = tempfile::tempdir()?;
        let texts = folder.path().join("data/lamps/lang");
        fs::create_dir_all(&texts)?;
        let key = "advancements.lamps.first.title";
        fs::write(
            texts.join("en_us.json"),
            format!(r#"{{"{key}":"First light"}}"#),
        )?;
        fs::write(
            texts.join("de_de.json"),
            format!(r#"{{"{key}":"Erstes Licht"}}"#),
        )?;
        fs::write(texts.join("nothing.json"), "{}")?;
        load(&[ModPack {
            id: "lamps".to_owned(),
            root: folder.path().to_owned(),
        }]);
        let title = TextComponent::translate(key, []);
        assert_eq!(title.0.to_bedrock_legacy(Locale::EnUs), "First light");
        assert_eq!(title.0.to_bedrock_legacy(Locale::DeDe), "Erstes Licht");
        // A language without the text shows the English one.
        assert_eq!(title.0.to_bedrock_legacy(Locale::FrFr), "First light");
        Ok(())
    }
}
