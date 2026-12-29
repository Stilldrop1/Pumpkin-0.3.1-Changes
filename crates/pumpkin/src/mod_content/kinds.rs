//! The rarities and the groups of mobs of mods.
use super::remember;
use pumpkin_data::entity::MobCategory;
use pumpkin_data::{mod_groups, mod_rarities};
use pumpkin_mod_loader::declarations::{ContentKind, Declaration};
use serde::Deserialize;
use std::collections::BTreeSet;
use std::path::Path;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RarityForm {
    /// Red, green and blue in one number.
    color: u32,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct GroupForm {
    /// How many of them can be around a player before no more appear.
    max: u16,
    /// Whether they appear in a peaceful world too.
    #[serde(default)]
    friendly: bool,
    /// Whether they stay when no player is near, and so appear less often.
    #[serde(default)]
    stays: bool,
    #[serde(default = "usual_distance")]
    despawn_distance: u16,
}

const fn usual_distance() -> u16 {
    128
}

/// Items and mobs use these, so this comes before them.
pub fn publish(content: &[Declaration], world: &Path) -> Result<(), String> {
    let mut rarities = BTreeSet::new();
    let mut groups = Vec::new();
    for declaration in content {
        let Declaration::Content {
            kind,
            name,
            description,
        } = declaration
        else {
            continue;
        };
        match kind {
            ContentKind::Rarity => {
                let form = serde_json::from_slice(description);
                let form: RarityForm =
                    form.map_err(|error| format!("the rarity {name}: {error}"))?;
                if form.color > 0xFF_FF_FF {
                    return Err(format!("the rarity {name}: the color is not a color"));
                }
                rarities.insert(name.clone());
            }
            ContentKind::MobGroup => {
                let form = serde_json::from_slice(description);
                let form: GroupForm = form.map_err(|error| format!("the group {name}: {error}"))?;
                let category = MobCategory {
                    id: 0,
                    max: form.max.into(),
                    is_friendly: form.friendly,
                    is_persistent: form.stays,
                    despawn_distance: form.despawn_distance.into(),
                };
                groups.push((name.clone(), category));
            }
            _ => {}
        }
    }
    let gone = remember(&world.join("mod_rarities.txt"), &rarities)
        .map_err(|error| format!("the rarities of mods could not be remembered: {error}"))?;
    let present = rarities.into_iter().map(|name| (name, false));
    let gone = gone.into_iter().map(|name| (name, true));
    if !mod_rarities::publish(present.chain(gone).collect()) {
        return Err("there are too many rarities".to_owned());
    }
    if !mod_groups::publish(groups) {
        return Err("there are too many groups of mobs".to_owned());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::publish;
    use pumpkin_data::{data_component_impl::Rarity, mod_groups};
    use pumpkin_mod_loader::declarations::{ContentKind, Declaration};

    #[test]
    fn rarities_and_groups_of_mods_are_found() {
        let _turn = crate::mod_content::tests::turn();
        let world = tempfile::tempdir().unwrap();
        let content = |kind, name: &str, json: &str| Declaration::Content {
            kind,
            name: name.to_owned(),
            description: json.as_bytes().to_vec(),
        };
        let deep = content(ContentKind::MobGroup, "kit:deep", r#"{"max": 6}"#);
        let fine = content(ContentKind::Rarity, "kit:fine", r#"{"color": 65280}"#);
        let bad = content(ContentKind::Rarity, "kit:bad", r#"{"color": -1}"#);
        assert!(
            publish(&[bad], world.path())
                .unwrap_err()
                .contains("kit:bad")
        );

        publish(&[deep, fine], world.path()).unwrap();
        let deep = mod_groups::by_name("kit:deep").unwrap();
        assert_eq!((deep.max, deep.despawn_distance), (6, 128));
        assert!(mod_groups::all().contains(&deep));
        let fine = Rarity::from_name("kit:fine").unwrap();
        assert_eq!(fine.for_clients(), fine);

        publish(&[], world.path()).unwrap();
        assert!(mod_groups::by_name("kit:deep").is_none());
        let fine = Rarity::from_name("kit:fine").unwrap();
        assert_eq!(fine.for_clients(), Rarity::Common);
    }
}
