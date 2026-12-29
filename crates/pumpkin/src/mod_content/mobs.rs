//! The mobs of mods.
use super::blocks::{StoreForm, stores};
use super::remember;
use pumpkin_core::mods::hooks::MobHook;
use pumpkin_data::chunk::Biome;
use pumpkin_data::entity::EntityType;
use pumpkin_data::mod_entities::{self, Code, Declaration, Goal, GoalKind, Part, Size, Spawn};
use pumpkin_data::mod_groups;
use pumpkin_data::mod_sounds;
use pumpkin_data::mod_stores::Stores;
use pumpkin_data::tag::{RegistryKey, get_tag_ids};
use pumpkin_util::math::vector3::Vector3;
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct MobForm {
    /// The vanilla mob that decides everything which is not said here.
    like: String,
    /// Which mobs it is counted with when mobs appear by themselves, such as `creature`.
    group: Option<String>,
    size: Option<SizeForm>,
    #[serde(default)]
    attributes: BTreeMap<String, f64>,
    fire_immune: Option<bool>,
    experience: Option<u32>,
    hurt_sound: Option<String>,
    death_sound: Option<String>,
    ambient_sound: Option<String>,
    /// Parts of the behavior that it does not have, such as `melee_attack`.
    #[serde(default)]
    without: Vec<String>,
    /// Parts of the behavior that it has on top.
    #[serde(default)]
    goals: Vec<GoalForm>,
    #[serde(default)]
    spawns: Vec<SpawnForm>,
    /// The feature flag that the world has to have for this, such as `caves:deep`. A data pack
    /// turns it on.
    flag: Option<String>,
    /// What each one carries, by name. The sides mean nothing here.
    #[serde(default)]
    stores: BTreeMap<String, StoreForm>,
    /// What the mod has code for, such as `mob_use`.
    #[serde(default)]
    hooks: Vec<String>,
    /// How many ticks pass between two `mob_tick`.
    every: Option<u16>,
    /// Boxes of their own that can be hit, such as a head.
    #[serde(default)]
    parts: Vec<PartForm>,
    /// Whether those who ride on it stand instead of sitting. This is for clients.
    #[serde(default)]
    #[expect(dead_code, reason = "clients get the whole description")]
    rider_stands: bool,
    /// Whether players can click it while they ride on it. This is for clients.
    #[serde(default)]
    #[expect(dead_code, reason = "clients get the whole description")]
    rider_can_click: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PartForm {
    name: String,
    /// In blocks from the feet: to its left, up and forward.
    offset: [f64; 3],
    width: f32,
    height: f32,
    /// A hit there does this many times the damage.
    #[serde(default = "whole")]
    damage: f32,
}

const fn whole() -> f32 {
    1.0
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct GoalForm {
    /// Such as `melee_attack`.
    goal: String,
    /// Lower ones go first.
    priority: u8,
    /// Compared to how fast the mob usually is.
    #[serde(default = "usual_speed")]
    speed: f64,
    /// How many blocks it looks for its target.
    #[serde(default = "usual_range")]
    range: f32,
    /// The kind of entity it is about. Without one these are players.
    target: Option<String>,
}

const fn usual_speed() -> f64 {
    1.0
}

const fn usual_range() -> f32 {
    8.0
}

/// In blocks.
#[derive(Clone, Copy, Deserialize)]
#[serde(deny_unknown_fields)]
struct SizeForm {
    width: f32,
    height: f32,
    eye_height: f32,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SpawnForm {
    /// Names of biomes, or tags with a `#`.
    biomes: Vec<String>,
    weight: i32,
    min: i32,
    max: i32,
}

/// Puts the mobs in the list of the game. `world` remembers them, so that those of a missing mod
/// are kept and come back with it.
pub fn publish(mobs: &[(&str, &[u8])], world: &Path) -> Result<(), String> {
    let all = mobs.iter().map(|(name, json)| {
        let form = serde_json::from_slice(json).map_err(|error| error.to_string());
        let mob = form.and_then(|form| declaration(name, form));
        mob.map_err(|error| format!("the mob {name}: {error}"))
    });
    let mut all = all.collect::<Result<Vec<_>, _>>()?;
    let names: BTreeSet<_> = all.iter().map(|mob| mob.name.clone()).collect();
    let gone = remember(&world.join("mod_mobs.txt"), &names)
        .map_err(|error| format!("the mobs of mods could not be remembered: {error}"))?;
    all.extend(gone.into_iter().map(|name| Declaration {
        name,
        like: &EntityType::MARKER,
        group: None,
        size: None,
        attributes: Vec::new(),
        fire_immune: None,
        experience: None,
        hurt_sound: None,
        death_sound: None,
        ambient_sound: None,
        without: Vec::new(),
        goals: Vec::new(),
        spawns: Vec::new(),
        stores: Stores::default(),
        code: Code::default(),
        parts: Vec::new(),
        retired: true,
        flag: None,
    }));
    if all.is_empty() {
        return Ok(());
    }
    mod_entities::publish(all)
        .map_err(|refusal| format!("the mobs of mods were refused: {refusal:?}"))
}

fn declaration(name: &str, form: MobForm) -> Result<Declaration, String> {
    let like = EntityType::from_name(&form.like).filter(|kind| mod_entities::can_be_example(kind));
    let sound = |name: Option<String>| {
        let found = name
            .map(|name| mod_sounds::find(&name).ok_or_else(|| format!("there is no sound {name}")));
        found.transpose()
    };
    let attributes = form.attributes.iter().map(|(name, value)| {
        let attribute = pumpkin_data::mod_attributes::by_name(name)
            .ok_or_else(|| format!("there is no attribute {name}"))?;
        let fits = (attribute.min_value..=attribute.max_value).contains(value);
        fits.then(|| (attribute.clone(), *value))
            .ok_or_else(|| format!("{name} can not be {value}"))
    });
    let size = form.size.map(|size| Size {
        width: size.width,
        height: size.height,
        eye_height: size.eye_height,
    });
    let possible = |length: f32| length > 0.0 && length <= 64.0;
    if size.is_some_and(|size| !possible(size.width) || !possible(size.height)) {
        return Err("its size is not possible".to_owned());
    }
    let group = form
        .group
        .map(|name| mod_groups::by_name(&name).ok_or_else(|| format!("there is no group {name}")));
    Ok(Declaration {
        group: group.transpose()?,
        name: name.to_owned(),
        like: like.ok_or_else(|| format!("there is no mob {}", form.like))?,
        size,
        attributes: attributes.collect::<Result<_, _>>()?,
        fire_immune: form.fire_immune,
        experience: form.experience,
        hurt_sound: sound(form.hurt_sound)?,
        death_sound: sound(form.death_sound)?,
        ambient_sound: sound(form.ambient_sound)?,
        without: form.without,
        goals: form.goals.iter().map(goal).collect::<Result<_, _>>()?,
        spawns: form.spawns.iter().map(spawn).collect::<Result<_, _>>()?,
        stores: stores(&form.stores)?,
        code: Code {
            hooks: super::blocks::hooks(&form.hooks, |name| {
                MobHook::from_name(name).map(MobHook::bit)
            })?,
            every: form.every.unwrap_or(1).into(),
        },
        parts: parts(form.parts)?,
        retired: false,
        flag: super::blocks::flag(form.flag)?,
    })
}

fn goal(form: &GoalForm) -> Result<Goal, String> {
    let kind = GoalKind::from_name(&form.goal);
    let kind = kind.ok_or_else(|| format!("there is no goal {}", form.goal))?;
    let good = (0.0..=10.0).contains(&form.speed) && (0.0..=128.0).contains(&form.range);
    if !good {
        return Err(format!(
            "the numbers of its goal {} make no sense",
            form.goal
        ));
    }
    Ok(Goal {
        kind,
        priority: form.priority,
        speed: form.speed,
        range: form.range,
        target: form.target.clone(),
    })
}

fn parts(forms: Vec<PartForm>) -> Result<Vec<Part>, String> {
    let mut names = BTreeSet::new();
    let parts = forms.into_iter().map(|form| {
        let possible = |length: f32| length > 0.0 && length <= 64.0;
        let near = form.offset.iter().all(|way| way.abs() <= 64.0);
        if !names.insert(form.name.clone()) {
            return Err(format!("the part {} is there twice", form.name));
        }
        if !near
            || !possible(form.width)
            || !possible(form.height)
            || !(0.0..=1000.0).contains(&form.damage)
        {
            return Err(format!(
                "the numbers of the part {} are not possible",
                form.name
            ));
        }
        let [left, up, forward] = form.offset;
        Ok(Part {
            name: form.name,
            offset: Vector3::new(left, up, forward),
            width: form.width,
            height: form.height,
            damage: form.damage,
        })
    });
    parts.collect()
}

fn spawn(form: &SpawnForm) -> Result<Spawn, String> {
    if form.weight < 1 || form.min < 1 || form.max < form.min {
        return Err("its numbers for spawning make no sense".to_owned());
    }
    let mut biomes: Vec<&'static Biome> = Vec::new();
    for name in &form.biomes {
        let found: Vec<_> = if let Some(tag) = name.strip_prefix('#') {
            let ids = get_tag_ids(RegistryKey::WorldgenBiome, tag);
            let ids = ids.ok_or_else(|| format!("there is no biome tag {tag}"))?;
            let ids = ids.iter().filter_map(|id| u8::try_from(*id).ok());
            ids.filter_map(Biome::from_id).collect()
        } else {
            let biome = Biome::from_name(name.strip_prefix("minecraft:").unwrap_or(name));
            vec![biome.ok_or_else(|| format!("there is no biome {name}"))?]
        };
        for biome in found {
            // One can be named twice, by itself and by a tag.
            if !biomes.contains(&biome) {
                biomes.push(biome);
            }
        }
    }
    Ok(Spawn {
        biomes,
        weight: form.weight,
        min_count: form.min,
        max_count: form.max,
    })
}

#[cfg(test)]
mod tests {
    use super::{MobHook, publish};
    use pumpkin_data::chunk::Biome;
    use pumpkin_data::entity::{EntityType, MobCategory};
    use pumpkin_data::mod_entities::spawners;
    use std::fs;

    #[test]
    fn a_mob_appears_in_its_biomes_and_a_lost_one_is_remembered() {
        let world = tempfile::tempdir().unwrap();
        let refused = |json: &str| publish(&[("kit:mole", json.as_bytes())], world.path());
        let refused = |json: &str| refused(json).unwrap_err();
        assert!(refused(r#"{"like": "arrow"}"#).contains("no mob arrow"));
        assert!(
            refused(r#"{"like": "pig", "attributes": {"max_health": -1}}"#).contains("max_health")
        );
        assert!(refused(r#"{"like": "pig", "hooks": ["use"]}"#).contains("no hook use"));
        let part = r#"{"name": "head", "offset": [0, 1, 1], "width": 0, "height": 1}"#;
        let part = refused(&format!(r#"{{"like": "pig", "parts": [{part}]}}"#));
        assert!(part.contains("the part head"));
        assert!(refused(r#"{"like": "pig", "group": "kit:no"}"#).contains("no group kit:no"));
        let goal = r#"{"like": "pig", "goals": [{"goal": "dance", "priority": 1}]}"#;
        assert!(refused(goal).contains("no goal dance"));
        let nowhere = r##"{"like": "pig", "spawns": [{"biomes": ["#a:b"], "weight": 1, "min": 1, "max": 1}]}"##;
        assert!(refused(nowhere).contains("a:b"));

        fs::write(world.path().join("mod_mobs.txt"), "kit:lost\n").unwrap();
        let mole = r##"{
            "like": "minecraft:pig",
            "group": "ambient",
            "size": {"width": 0.5, "height": 0.5, "eye_height": 0.3},
            "attributes": {"minecraft:max_health": 4},
            "without": ["tempt"],
            "hooks": ["mob_tick"],
            "every": 20,
            "parts": [{"name": "head", "offset": [0, 0.5, 1], "width": 0.5, "height": 0.5, "damage": 2}],
            "goals": [{"goal": "hunt", "priority": 2, "target": "cow"}],
            "stores": {"cheeks": {"items": 2}},
            "spawns": [{"biomes": ["forest", "#minecraft:is_forest"], "weight": 8, "min": 1, "max": 2}]
        }"##;
        publish(&[("kit:mole", mole.as_bytes())], world.path()).unwrap();
        let mole = EntityType::from_name("kit:mole").unwrap();
        assert_eq!((mole.width(), mole.without().len()), (0.5, 1));
        assert_eq!(mole.stores().unwrap().slots(), 2);
        assert_eq!((mole.parts().len(), mole.parts()[0].damage), (1, 2.0));
        assert_eq!(
            (mole.code().hooks, mole.code().every),
            (MobHook::Tick.bit(), 20)
        );
        assert_eq!(mole.goals()[0].target.as_deref(), Some("cow"));
        assert!(EntityType::from_name("kit:lost").unwrap().is_retired());
        assert_eq!(mole.category, &MobCategory::AMBIENT);
        let forest = spawners(&Biome::FOREST, &MobCategory::AMBIENT);
        let moles = forest.iter().filter(|spawner| spawner.r#type == "kit:mole");
        assert_eq!(moles.count(), 1);
    }
}
