//! The jobs of villagers that mods add.
use super::remember;
use pumpkin_data::item::Item;
use pumpkin_data::{Block, mod_jobs, mod_sounds};
use pumpkin_mod_loader::declarations::{ContentKind, Declaration};
use serde::Deserialize;
use std::path::Path;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct JobForm {
    /// Villagers do it at one of these.
    blocks: Vec<String>,
    /// The items that they pick up.
    #[serde(default)]
    wants: Vec<String>,
    work_sound: Option<String>,
}

/// They use blocks, items and sounds, so this comes after them.
pub fn publish(content: &[Declaration], world: &Path) -> Result<(), String> {
    let jobs = content.iter().filter_map(|declaration| match declaration {
        Declaration::Content {
            kind: ContentKind::Job,
            name,
            description,
        } => Some(job(name, description).map_err(|error| format!("the job {name}: {error}"))),
        _ => None,
    });
    let jobs = jobs.collect::<Result<Vec<_>, _>>()?;
    let names = jobs.iter().map(|job| job.name.clone()).collect();
    let gone = remember(&world.join("mod_jobs.txt"), &names)
        .map_err(|error| format!("the jobs of mods could not be remembered: {error}"))?;
    let published = mod_jobs::publish(jobs, gone.into_iter().collect());
    published.map_err(|error| format!("the jobs of mods were refused: {error}"))
}

fn job(name: &str, json: &[u8]) -> Result<mod_jobs::Declaration, String> {
    let form: JobForm = serde_json::from_slice(json).map_err(|error| error.to_string())?;
    if form.blocks.is_empty() {
        return Err("it has no block".to_owned());
    }
    let blocks = form.blocks.iter().map(|name| {
        let block = Block::from_name(name).filter(|block| *block != &Block::AIR);
        block.ok_or_else(|| format!("there is no block {name}"))
    });
    let wants = form.wants.iter().map(|name| {
        let key = name.strip_prefix("minecraft:").unwrap_or(name);
        Item::from_registry_key(key).ok_or_else(|| format!("there is no item {name}"))
    });
    let sound = form
        .work_sound
        .map(|name| mod_sounds::find(&name).ok_or_else(|| format!("there is no sound {name}")));
    Ok(mod_jobs::Declaration {
        name: name.to_owned(),
        blocks: blocks.collect::<Result<_, _>>()?,
        wants: wants.collect::<Result<_, _>>()?,
        sound: sound.transpose()?,
    })
}

#[cfg(test)]
mod tests {
    use super::publish;
    use pumpkin_data::{item::Item, villager::VillagerProfession};
    use pumpkin_mod_loader::declarations::{ContentKind, Declaration};

    #[test]
    fn a_job_is_found_and_a_lost_one_is_remembered() {
        let world = tempfile::tempdir().unwrap();
        let publish = |json: &str| {
            let job = Declaration::Content {
                kind: ContentKind::Job,
                name: "kit:baker".to_owned(),
                description: json.as_bytes().to_vec(),
            };
            publish(&[job], world.path())
        };
        let refused = |json: &str| publish(json).unwrap_err();
        assert!(refused(r#"{"blocks": []}"#).contains("no block"));
        assert!(refused(r#"{"blocks": ["kit:no"]}"#).contains("kit:no"));
        assert!(refused(r#"{"blocks": ["loom"]}"#).contains("already used"));

        let baker = r#"{"blocks": ["bricks"], "wants": ["minecraft:egg"], "work_sound": "block.anvil.use"}"#;
        publish(baker).unwrap();
        let baker = VillagerProfession::from_name("kit:baker").unwrap();
        assert_eq!(baker.requested_items(), [&Item::EGG]);
        assert_eq!(baker.held_job_site().len(), 1);

        super::publish(&[], world.path()).unwrap();
        let baker = VillagerProfession::from_name("kit:baker").unwrap();
        assert_eq!(
            (baker.to_name(), baker.held_job_site()),
            ("kit:baker", &[][..])
        );
    }
}
