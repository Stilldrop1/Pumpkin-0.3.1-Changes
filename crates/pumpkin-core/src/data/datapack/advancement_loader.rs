use crate::entity::player::advancement::predicate::CriterionConditions;
use pumpkin_data::advancement_data::{
    AdvancementCondition, AdvancementCriterion, AdvancementDisplay, AdvancementReward, FrameType,
};
use pumpkin_data::item::Item;
use pumpkin_data::item_stack::ItemStack;
use pumpkin_data::{Advancement, pack_advancements};
use pumpkin_util::identifier::Identifier;
use pumpkin_util::text::TextComponent;
use serde::Deserialize;
use serde_json::{Map, Value};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::path::Path;
use std::sync::Arc;
use tracing::{error, warn};

/// A parsed dynamic advancement definition from a datapack with pre-parsed criteria.
#[derive(Clone, Debug)]
pub struct DynamicAdvancementDefinition {
    pub id: String,
    pub json: String,
    pub criteria: HashMap<String, (String, Arc<CriterionConditions>)>,
}

/// What a player gets besides experience.
#[derive(Deserialize)]
pub(crate) struct Rewards {
    #[serde(default)]
    pub loot: Vec<String>,
    pub function: Option<String>,
}

#[derive(Deserialize)]
struct Icon {
    id: String,
}

const fn yes() -> bool {
    true
}

#[derive(Deserialize)]
struct DisplayForm {
    icon: Icon,
    title: TextComponent,
    description: TextComponent,
    #[serde(default)]
    frame: FrameType,
    background: Option<String>,
    #[serde(default = "yes")]
    show_toast: bool,
    #[serde(default = "yes")]
    announce_to_chat: bool,
    #[serde(default)]
    hidden: bool,
}

#[derive(Deserialize)]
struct CriterionForm {
    trigger: String,
    #[serde(default)]
    conditions: Option<Value>,
}

#[derive(Deserialize)]
struct AdvancementForm {
    parent: Option<String>,
    display: Option<DisplayForm>,
    criteria: BTreeMap<String, CriterionForm>,
    /// Without it, all criteria are needed.
    requirements: Option<Vec<Vec<String>>>,
    #[serde(default)]
    rewards: Value,
    #[serde(default)]
    sends_telemetry_event: bool,
}

fn leak(text: String) -> &'static str {
    Box::leak(text.into_boxed_str())
}

fn keep<T>(list: Vec<T>) -> &'static [T] {
    Box::leak(list.into_boxed_slice())
}

fn identifier(name: &str) -> Result<Identifier, String> {
    Identifier::parse(name).map_err(|_| format!("{name} is not a name"))
}

impl DynamicAdvancementDefinition {
    pub(crate) fn rewards(&self) -> Option<Rewards> {
        let mut json: Value = serde_json::from_str(&self.json).ok()?;
        serde_json::from_value(json.get_mut("rewards")?.take()).ok()
    }

    /// `row` is where old clients show it.
    fn build(&self, row: f32) -> Result<Advancement, String> {
        let form: AdvancementForm =
            serde_json::from_str(&self.json).map_err(|error| error.to_string())?;
        let display = form.display.map(|form| display(form, row)).transpose()?;
        let names = form.criteria.keys().cloned().map(leak);
        let names = keep(names.collect::<Vec<_>>());
        let named = |name: &String| {
            let found = names.iter().copied().find(|own| own == name);
            found.ok_or_else(|| format!("it requires {name}, which is not one of its criteria"))
        };
        let requirements = match form.requirements {
            Some(groups) => {
                let groups = groups.iter().map(|group| {
                    let group: Result<Vec<_>, _> = group.iter().map(named).collect();
                    group.map(keep)
                });
                groups.collect::<Result<Vec<_>, _>>()?
            }
            None => names.iter().map(|name| keep(vec![*name])).collect(),
        };
        let criteria = names.iter().zip(form.criteria.into_values());
        let criteria = criteria.map(|(name, criterion)| {
            let conditions = criterion
                .conditions
                .unwrap_or_else(|| Value::Object(Map::new()));
            AdvancementCriterion {
                name,
                trigger: leak(full_name(&criterion.trigger)),
                conditions: AdvancementCondition::Custom(leak(conditions.to_string())),
            }
        });
        let criteria = keep(criteria.collect());
        let experience = form.rewards.get("experience").and_then(Value::as_i64);
        let reward = AdvancementReward {
            experience: experience.map_or(Ok(0), i32::try_from).unwrap_or(0),
            recipes: &[],
        };
        Ok(Advancement {
            id: identifier(&self.id)?,
            parent: form.parent.as_deref().map(identifier).transpose()?,
            send_telemetry: form.sends_telemetry_event,
            display: display.map(|display| &*Box::leak(Box::new(display))),
            reward: Box::leak(Box::new(reward)),
            requirements: keep(requirements),
            criteria: names,
            criteria_definitions: criteria,
        })
    }
}

fn full_name(name: &str) -> String {
    if name.contains(':') {
        name.to_owned()
    } else {
        format!("minecraft:{name}")
    }
}

fn display(form: DisplayForm, row: f32) -> Result<AdvancementDisplay, String> {
    let icon = &form.icon.id;
    let item = Item::from_registry_key(icon.strip_prefix("minecraft:").unwrap_or(icon));
    let item = item.ok_or_else(|| format!("there is no item {icon}"))?;
    let mut display = AdvancementDisplay::new(
        "",
        "",
        ItemStack::new(1, item),
        form.frame,
        form.background.map(leak),
        form.show_toast,
        form.hidden,
        form.announce_to_chat,
        0.0,
        row,
    );
    display.own_texts = Some((form.title, form.description));
    Ok(display)
}

/// Builds the advancements that vanilla does not have, parents first. What is wrong is left out,
/// with its children.
fn build_all<S: std::hash::BuildHasher>(
    registry: &HashMap<String, DynamicAdvancementDefinition, S>,
) -> Vec<Advancement> {
    let vanilla = Advancement::get_identifier_list();
    let mut placed: HashSet<String> = vanilla.iter().map(ToString::to_string).collect();
    let own = registry.values().filter(|own| !placed.contains(&own.id));
    let mut own: Vec<_> = own.collect();
    own.sort_by(|a, b| a.id.cmp(&b.id));
    let mut waiting = Vec::new();
    for (row, file) in (0u16..).zip(own) {
        match file.build(row.into()) {
            Ok(advancement) => waiting.push(advancement),
            Err(error) => error!("The advancement {} is not used: {error}", file.id),
        }
    }
    let mut built = Vec::new();
    loop {
        let (ready, rest): (Vec<_>, Vec<_>) = waiting.into_iter().partition(|own| {
            let parent = own.parent.as_ref().map(ToString::to_string);
            parent.is_none_or(|parent| placed.contains(&parent))
        });
        waiting = rest;
        if ready.is_empty() {
            break;
        }
        placed.extend(ready.iter().map(ToString::to_string));
        built.extend(ready);
    }
    for own in waiting {
        error!("The advancement {own} is not used, as its parent is missing");
    }
    built
}

/// Gives the advancements of packs to the players. This has to happen before the first one joins.
pub fn publish<S: std::hash::BuildHasher>(
    registry: &HashMap<String, DynamicAdvancementDefinition, S>,
) {
    if pack_advancements::is_published() {
        let is_new = |id: &&String| Advancement::from_minecraft_name(id).is_none();
        if let Some(id) = registry.keys().find(is_new) {
            warn!("New advancements such as {id} need a restart of the server");
        }
        return;
    }
    pack_advancements::publish(build_all(registry));
}

/// Loads all advancement JSON files from a directory recursively into `registry`.
pub fn load_advancements_from_dir<S: std::hash::BuildHasher>(
    namespace: &str,
    dir: &Path,
    registry: &mut HashMap<String, DynamicAdvancementDefinition, S>,
) -> usize {
    if !dir.is_dir() {
        return 0;
    }
    let before = registry.len();
    load_advancements_recursive(namespace, dir, dir, registry);
    registry.len() - before
}

fn load_advancements_recursive<S: std::hash::BuildHasher>(
    namespace: &str,
    base_dir: &Path,
    current_dir: &Path,
    registry: &mut HashMap<String, DynamicAdvancementDefinition, S>,
) {
    let Ok(entries) = fs::read_dir(current_dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            load_advancements_recursive(namespace, base_dir, &path, registry);
        } else if path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("json"))
            && let Ok(rel_path) = path.strip_prefix(base_dir)
        {
            let mut stem_path = rel_path.to_string_lossy().to_string();
            if let Some(stem) = stem_path.strip_suffix(".json") {
                stem_path = stem.to_string();
            }
            let stem_path = stem_path.replace('\\', "/");
            let adv_id = format!("{namespace}:{stem_path}");

            if let Ok(content) = super::read_json_file(&path) {
                if let Ok(val) = serde_json::from_str::<Value>(&content) {
                    let mut criteria = HashMap::new();
                    if let Some(crit_obj) = val.get("criteria").and_then(Value::as_object) {
                        for (name, c_val) in crit_obj {
                            let trigger = c_val
                                .get("trigger")
                                .and_then(Value::as_str)
                                .unwrap_or("")
                                .to_string();
                            let cond_str = c_val
                                .get("conditions")
                                .map_or_else(|| "{}".to_string(), ToString::to_string);
                            let parsed = Arc::new(CriterionConditions::parse(&trigger, &cond_str));
                            criteria.insert(name.clone(), (trigger, parsed));
                        }
                    }

                    registry.insert(
                        adv_id.clone(),
                        DynamicAdvancementDefinition {
                            id: adv_id,
                            json: content,
                            criteria,
                        },
                    );
                } else {
                    warn!("Failed to parse advancement JSON at {}", path.display());
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(id: &str, json: &str) -> (String, DynamicAdvancementDefinition) {
        let file = DynamicAdvancementDefinition {
            id: id.to_owned(),
            json: json.to_owned(),
            criteria: HashMap::new(),
        };
        (id.to_owned(), file)
    }

    #[test]
    fn files_of_packs_become_advancements() {
        let files = HashMap::from([
            file(
                "kit:a_child",
                r#"{"parent": "kit:root", "criteria": {"a": {"trigger": "kit:rung"},
                    "b": {"trigger": "tick"}}, "requirements": [["a", "b"]],
                    "rewards": {"experience": 5, "loot": ["kit:gift"]}}"#,
            ),
            file(
                "kit:root",
                r#"{"display": {"icon": {"id": "minecraft:bell"}, "title": "Bells",
                    "description": {"text": "Ring one"}, "frame": "goal"},
                    "criteria": {"a": {"trigger": "impossible"}}}"#,
            ),
            file("kit:lost", r#"{"parent": "kit:none", "criteria": {}}"#),
            file("kit:broken", r#"{"criteria": {}, "requirements": [["c"]]}"#),
            file("minecraft:story/root", "{}"),
        ]);
        let built = build_all(&files);
        let [root, child] = &built[..] else {
            panic!("{} were built", built.len());
        };
        assert_eq!(root.to_string(), "kit:root");
        assert_eq!(root.requirements, [["a"]]);
        let display = root.display.unwrap();
        assert_eq!(display.get_title(), TextComponent::text("Bells"));
        assert!(display.show_toast && !display.hidden);
        assert_eq!(child.requirements, [["a", "b"]]);
        assert_eq!(child.criteria_definitions[1].trigger, "minecraft:tick");
        assert_eq!(child.reward.experience, 5);
        assert_eq!(files["kit:a_child"].rewards().unwrap().loot, ["kit:gift"]);
    }
}
