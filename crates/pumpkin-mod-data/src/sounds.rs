use crate::{DataError, check_name, split};
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

/// One sound of a mod.
#[derive(Clone, Copy, Debug, Default)]
pub struct Sound<'a> {
    /// The name that the mod plays, such as `lamps:hum`.
    pub name: &'a str,
    /// The files without `.ogg`, such as `lamps:block/hum`. The client picks one of them each time.
    pub files: &'a [&'a str],
    /// The key of the text that players with subtitles see.
    pub subtitle: Option<&'a str>,
    /// For long files such as music.
    pub stream: bool,
}

/// Writes the list of sounds that clients need, which is `assets/<namespace>/sounds.json`.
#[derive(Clone, Debug, Default)]
pub struct Sounds(BTreeMap<String, Map<String, Value>>);

impl Sounds {
    pub fn add(&mut self, sound: &Sound<'_>) -> Result<(), DataError> {
        let (namespace, path) = split(sound.name)?;
        let files = sound.files.iter().map(|file| {
            let name = check_name(file)?;
            Ok(if sound.stream {
                json!({ "name": name, "stream": true })
            } else {
                json!(name)
            })
        });
        let files = files.collect::<Result<Vec<_>, DataError>>()?;
        if files.is_empty() {
            return Err(DataError::Missing(format!("for the sound {}", sound.name)));
        }
        let mut entry = json!({ "sounds": files });
        if let Some(subtitle) = sound.subtitle {
            entry["subtitle"] = json!(subtitle);
        }
        let list = self.0.entry(namespace.to_owned()).or_default();
        if list.insert(path.to_owned(), entry).is_some() {
            return Err(DataError::Twice(sound.name.to_owned()));
        }
        Ok(())
    }

    /// Writes the lists into the `assets` folder of the mod. Fails if one of the files that they
    /// name is not there.
    pub fn write(&self, folder: &Path) -> Result<(), DataError> {
        for (namespace, list) in &self.0 {
            let entries = list.values().filter_map(|entry| entry["sounds"].as_array());
            for file in entries.flatten() {
                let name = file.as_str().or_else(|| file["name"].as_str());
                let (owner, path) = split(name.unwrap_or_default())?;
                let file = folder.join(format!("{owner}/sounds/{path}.ogg"));
                if owner != "minecraft" && !file.is_file() {
                    return Err(DataError::Missing(file.display().to_string()));
                }
            }
            let path = folder.join(namespace).join("sounds.json");
            let text = format!("{:#}\n", Value::Object(list.clone()));
            fs::create_dir_all(folder.join(namespace))
                .and_then(|()| fs::write(&path, text))
                .map_err(|error| DataError::Io(path, error))?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_list_names_files_that_are_there() -> Result<(), Box<dyn std::error::Error>> {
        let folder = tempfile::tempdir()?;
        let mut sounds = Sounds::default();
        let hum = Sound {
            name: "lamps:lamp.hum",
            files: &["lamps:lamp/hum", "minecraft:random/click"],
            subtitle: Some("subtitles.lamps.hum"),
            stream: false,
        };
        sounds.add(&hum)?;
        assert!(matches!(sounds.add(&hum), Err(DataError::Twice(_))));
        assert!(matches!(
            sounds.write(folder.path()),
            Err(DataError::Missing(_))
        ));
        let files = folder.path().join("lamps/sounds/lamp");
        fs::create_dir_all(&files)?;
        fs::write(files.join("hum.ogg"), "")?;
        sounds.write(folder.path())?;
        let text = fs::read_to_string(folder.path().join("lamps/sounds.json"))?;
        let expected = json!({ "lamp.hum": {
            "sounds": ["lamps:lamp/hum", "minecraft:random/click"],
            "subtitle": "subtitles.lamps.hum",
        } });
        assert_eq!(serde_json::from_str::<Value>(&text)?, expected);
        Ok(())
    }
}
