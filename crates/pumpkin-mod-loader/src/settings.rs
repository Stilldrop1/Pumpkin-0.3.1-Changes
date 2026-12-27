//! The settings of mods. Each mod has a file, which the owner of the server can change.
use crate::declarations::{Declaration, SettingKind};
use std::collections::BTreeMap;
use std::fmt::Write;
use std::path::{Path, PathBuf};
use std::{fs, io};
use toml::{Table, Value};

/// The values in the form that mods read them in, by name.
#[derive(Clone, Default)]
pub struct Settings(BTreeMap<String, Vec<u8>>);

impl Settings {
    /// Reads `folder/mod.toml` for each mod with settings, and writes the files that are missing.
    /// Also returns what is wrong in the files. A wrong value does not count, so that the default
    /// is used.
    pub fn read(
        folder: &Path,
        declared: &[Declaration],
    ) -> Result<(Self, Vec<String>), (PathBuf, io::Error)> {
        let mut by_mod: BTreeMap<&str, Vec<(&str, &SettingKind)>> = BTreeMap::new();
        for declaration in declared {
            if let Declaration::Setting { name, kind } = declaration
                && let Some((id, key)) = name.split_once(':')
            {
                by_mod.entry(id).or_default().push((key, kind));
            }
        }
        let mut values = BTreeMap::new();
        let mut problems = Vec::new();
        for (id, settings) in by_mod {
            let path = folder.join(format!("{id}.toml"));
            let file = match fs::read_to_string(&path) {
                Ok(text) => text.parse::<Table>().unwrap_or_else(|error| {
                    problems.push(format!("{} is not used: {error}", path.display()));
                    Table::new()
                }),
                Err(error) if error.kind() == io::ErrorKind::NotFound => {
                    fs::create_dir_all(folder)
                        .and_then(|()| fs::write(&path, defaults(&settings)))
                        .map_err(|error| (path.clone(), error))?;
                    Table::new()
                }
                Err(error) => return Err((path, error)),
            };
            for (key, kind) in &settings {
                let set = file.get(*key).and_then(|value| {
                    let read = kind.read(value);
                    if read.is_none() {
                        problems.push(format!(
                            "{key} in {} is {value}, but has to be {}",
                            path.display(),
                            kind.wanted()
                        ));
                    }
                    read
                });
                let value = set.or_else(|| kind.read(&kind.default()));
                values.insert(format!("{id}:{key}"), value.unwrap_or_default());
            }
            for key in file.keys() {
                if !settings.iter().any(|(known, _)| known == key) {
                    problems.push(format!("{key} in {} is not a setting", path.display()));
                }
            }
        }
        Ok((Self(values), problems))
    }

    /// Every setting of the mod `id` with its value, as [`Self::get`] returns it.
    pub fn of<'a>(&'a self, id: &'a str) -> impl Iterator<Item = (&'a str, &'a [u8])> {
        let own = move |name: &str| name.split_once(':').is_some_and(|(owner, _)| owner == id);
        let all = self.0.iter();
        all.filter(move |(name, _)| own(name))
            .map(|(name, value)| (name.as_str(), value.as_slice()))
    }

    /// The value of `mod:key`: a byte for a flag, eight for a number, and the text of a choice.
    #[must_use]
    pub fn get(&self, name: &str) -> Option<&[u8]> {
        self.0.get(name).map(Vec::as_slice)
    }
}

impl Settings {
    /// Whether the value of a setting is this one.
    pub(crate) fn is(&self, name: &str, value: &serde_json::Value) -> bool {
        let wanted = match value {
            serde_json::Value::Bool(flag) => vec![u8::from(*flag)],
            serde_json::Value::Number(number) => match number.as_i64() {
                Some(number) => number.to_be_bytes().to_vec(),
                None => return false,
            },
            serde_json::Value::String(choice) => choice.clone().into_bytes(),
            _ => return false,
        };
        self.get(name) == Some(&wanted)
    }
}

impl SettingKind {
    fn default(&self) -> Value {
        match self {
            Self::Flag { default } => Value::Boolean(*default),
            Self::Number { default, .. } => Value::Integer(*default),
            Self::Choice { choices } => Value::String(choices.first().cloned().unwrap_or_default()),
        }
    }

    fn read(&self, value: &Value) -> Option<Vec<u8>> {
        match (self, value) {
            (Self::Flag { .. }, Value::Boolean(flag)) => Some(vec![u8::from(*flag)]),
            (Self::Number { min, max, .. }, Value::Integer(number)) => (min..=max)
                .contains(&number)
                .then(|| number.to_be_bytes().to_vec()),
            (Self::Choice { choices }, Value::String(choice)) => choices
                .contains(choice)
                .then(|| choice.clone().into_bytes()),
            _ => None,
        }
    }

    fn wanted(&self) -> String {
        match self {
            Self::Flag { .. } => "true or false".into(),
            Self::Number { min, max, .. } => format!("a whole number from {min} to {max}"),
            Self::Choice { choices } => format!("one of {}", choices.join(", ")),
        }
    }
}

/// A file with every setting at its default.
fn defaults(settings: &[(&str, &SettingKind)]) -> String {
    let mut text = String::new();
    for (key, kind) in settings {
        let key = Value::String((*key).to_owned());
        let _ = writeln!(text, "# {}", kind.wanted().escape_debug());
        let _ = writeln!(text, "{key} = {}\n", kind.default());
    }
    text
}

#[cfg(test)]
mod tests {
    use super::Settings;
    use crate::declarations::{Declaration, SettingKind};
    use std::fs;

    #[test]
    fn a_wrong_value_is_named_and_the_default_is_used() {
        let folder = tempfile::tempdir().unwrap();
        let setting = |name: &str, kind| Declaration::Setting {
            name: name.into(),
            kind,
        };
        let number = SettingKind::Number {
            default: 7,
            min: 0,
            max: 15,
        };
        let choices = vec!["red".to_owned(), "blue".to_owned()];
        let declared = [
            setting("lamps:on", SettingKind::Flag { default: true }),
            setting("lamps:light/level", number),
            setting("lamps:color", SettingKind::Choice { choices }),
        ];
        let read = || Settings::read(folder.path(), &declared).unwrap();
        // The file with the defaults can be read again.
        assert!(read().1.is_empty());
        let (settings, problems) = read();
        assert!(problems.is_empty(), "{problems:?}");
        assert_eq!(settings.get("lamps:color"), Some(&b"red"[..]));

        let file = folder.path().join("lamps.toml");
        let text = "on = false\n\"light/level\" = 16\ncolor = \"blue\"\nsize = 1\n";
        fs::write(&file, text).unwrap();
        let (settings, problems) = read();
        assert_eq!(settings.get("lamps:on"), Some(&[0][..]));
        assert_eq!(settings.get("lamps:color"), Some(&b"blue"[..]));
        assert_eq!(
            settings.get("lamps:light/level"),
            Some(&7i64.to_be_bytes()[..])
        );
        assert_eq!(problems.len(), 2);
        assert!(problems[0].contains("is 16, but has to be a whole number from 0 to 15"));
        assert!(problems[1].starts_with("size in"));

        fs::write(&file, "on = ").unwrap();
        let (settings, problems) = read();
        assert_eq!(settings.get("lamps:on"), Some(&[1][..]));
        assert_eq!(problems.len(), 1);
    }
}
