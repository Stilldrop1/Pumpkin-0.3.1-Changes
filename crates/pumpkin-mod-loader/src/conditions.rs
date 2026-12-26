//! Data files that are only loaded with another mod or with some setting.
use crate::settings::Settings;
use serde::Deserialize;
use serde_json::Value;
use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};

const KEY: &str = "pumpkin:load_if";

/// All of these have to hold.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Conditions {
    #[serde(default)]
    mods: Vec<String>,
    #[serde(default)]
    without_mods: Vec<String>,
    /// The values of settings such as `lamps:color`. The setting of a missing mod has none.
    #[serde(default)]
    settings: BTreeMap<String, Value>,
}

/// The file without its conditions, or nothing if one of them does not hold. A file that is not
/// JSON is refused here, so that it can not fail later during a reload.
pub fn apply<'a>(
    file: &'a [u8],
    mods: &BTreeSet<&str>,
    settings: &Settings,
) -> serde_json::Result<Option<Cow<'a, [u8]>>> {
    let mut json: Value = serde_json::from_slice(file)?;
    let Some(conditions) = json.as_object_mut().and_then(|json| json.remove(KEY)) else {
        return Ok(Some(Cow::Borrowed(file)));
    };
    let conditions: Conditions = serde_json::from_value(conditions)?;
    let is_there = |id: &String| mods.contains(id.as_str());
    let holds = conditions.mods.iter().all(is_there)
        && !conditions.without_mods.iter().any(is_there)
        && conditions
            .settings
            .iter()
            .all(|(name, value)| settings.is(name, value));
    if !holds {
        return Ok(None);
    }
    serde_json::to_vec(&json).map(|file| Some(Cow::Owned(file)))
}

#[cfg(test)]
mod tests {
    use super::apply;
    use crate::declarations::{Declaration, SettingKind};
    use crate::settings::Settings;
    use std::collections::BTreeSet;

    #[test]
    fn a_file_is_loaded_when_its_conditions_hold() {
        let folder = tempfile::tempdir().unwrap();
        let bright = Declaration::Setting {
            name: "lamps:bright".into(),
            kind: SettingKind::Flag { default: true },
        };
        let (settings, _) = Settings::read(folder.path(), &[bright]).unwrap();
        let mods = BTreeSet::from(["lamps", "wires"]);
        let loads = |conditions: &str| {
            let file = format!(r#"{{"pumpkin:load_if": {conditions}, "a": 1}}"#);
            let file = apply(file.as_bytes(), &mods, &settings);
            file.map(|file| file.map(std::borrow::Cow::into_owned))
        };
        let kept = Some(br#"{"a":1}"#.to_vec());
        assert_eq!(loads("{}").unwrap(), kept);
        assert_eq!(loads(r#"{"mods": ["wires"]}"#).unwrap(), kept);
        assert_eq!(loads(r#"{"mods": ["wires", "bells"]}"#).unwrap(), None);
        assert_eq!(loads(r#"{"without_mods": ["wires"]}"#).unwrap(), None);
        assert_eq!(
            loads(r#"{"settings": {"lamps:bright": true}}"#).unwrap(),
            kept
        );
        assert_eq!(
            loads(r#"{"settings": {"lamps:bright": false}}"#).unwrap(),
            None
        );
        assert_eq!(
            loads(r#"{"settings": {"bells:loud": true}}"#).unwrap(),
            None
        );
        assert!(loads(r#"{"mod": ["wires"]}"#).is_err());
        assert!(apply(b"not even json", &mods, &settings).is_err());
    }
}
