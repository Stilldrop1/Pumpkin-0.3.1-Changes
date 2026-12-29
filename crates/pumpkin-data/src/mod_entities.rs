//! Mobs declared by mods, next to the generated vanilla list.
//!
//! They get the numbers after vanilla's, once, before a world is opened. Mobs are saved by name.
use crate::attributes::Attributes;
use crate::biome::Spawner;
use crate::chunk::Biome;
use crate::data_component_impl::{IdOr, SoundEvent};
use crate::entity::{EntityType, MobCategory};
use crate::mod_stores::Stores;
use crate::sound::Sound;
use pumpkin_util::math::boundingbox::EntityDimensions;
use pumpkin_util::math::vector3::Vector3;
use std::collections::{HashMap, HashSet};
use std::sync::OnceLock;

#[derive(Clone)]
pub struct Declaration {
    /// `mod:path`.
    pub name: String,
    /// The vanilla mob that decides everything which is not said here.
    pub like: &'static EntityType,
    /// Its group, if it has not the one of the vanilla mob.
    pub group: Option<&'static MobCategory>,
    pub size: Option<Size>,
    /// These replace the values of the vanilla mob.
    pub attributes: Vec<(Attributes, f64)>,
    pub fire_immune: Option<bool>,
    pub experience: Option<u32>,
    pub hurt_sound: Option<IdOr<SoundEvent>>,
    pub death_sound: Option<IdOr<SoundEvent>>,
    pub ambient_sound: Option<IdOr<SoundEvent>>,
    /// Parts of the behavior that it does not have, such as `melee_attack`.
    pub without: Vec<String>,
    /// Parts of the behavior that it has on top.
    pub goals: Vec<Goal>,
    pub spawns: Vec<Spawn>,
    /// What each one carries. The sides mean nothing here.
    pub stores: Stores,
    pub code: Code,
    pub parts: Vec<Part>,
    /// Its mod is gone. It is only kept.
    pub retired: bool,
    /// The feature flag that the world has to have for this. Without one it is always there.
    pub flag: Option<&'static str>,
}

/// What its mod has code for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Code {
    /// One bit for each hook.
    pub hooks: u32,
    /// The code for a tick only runs once in this many.
    pub every: i32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Size {
    pub width: f32,
    pub height: f32,
    pub eye_height: f32,
}

/// A box of its own that players and arrows can hit.
#[derive(Clone, Debug, PartialEq)]
pub struct Part {
    pub name: String,
    /// From the feet: to its left, up and forward.
    pub offset: Vector3<f64>,
    pub width: f32,
    pub height: f32,
    /// A hit there does this many times the damage.
    pub damage: f32,
}

/// When a mob makes a sound.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Voice {
    Hurt,
    Death,
    Ambient,
}

/// A part of the behavior of vanilla mobs, with its own numbers.
#[derive(Clone, Debug, PartialEq)]
pub struct Goal {
    pub kind: GoalKind,
    /// Lower ones go first.
    pub priority: u8,
    /// Compared to how fast the mob usually is.
    pub speed: f64,
    /// In blocks.
    pub range: f32,
    /// The kind of entity it is about. Without one these are players.
    pub target: Option<String>,
}

macro_rules! goal_kinds {
    ($($(#[$text:meta])* $kind:ident = $name:literal,)*) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum GoalKind {
            $($(#[$text])* $kind,)*
        }

        impl GoalKind {
            #[must_use]
            pub fn from_name(name: &str) -> Option<Self> {
                match name {
                    $($name => Some(Self::$kind),)*
                    _ => None,
                }
            }
        }
    };
}

goal_kinds! {
    Swim = "swim",
    /// Runs away after a hit or from fire.
    Panic = "panic",
    Wander = "wander",
    LookAround = "look_around",
    LookAt = "look_at",
    /// Keeps away from the target.
    Avoid = "avoid",
    FleeSun = "flee_sun",
    OpenDoor = "open_door",
    /// Goes to the one it wants to attack, and hits it.
    MeleeAttack = "melee_attack",
    Leap = "leap",
    /// Wants to attack the nearest target.
    Hunt = "hunt",
    /// Wants to attack who hurt it.
    FightBack = "fight_back",
}

/// Where it appears by itself.
#[derive(Clone, Debug)]
pub struct Spawn {
    pub biomes: Vec<&'static Biome>,
    pub weight: i32,
    pub min_count: i32,
    pub max_count: i32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// The mobs are already there.
    TooLate,
    TooMany,
    BadName(String),
    NameTwice(String),
    /// The vanilla thing is not a mob that others can be like.
    NotAMob(String),
    /// The mob, and the target of a goal that does not exist.
    NoTarget(String, String),
}

struct Table {
    kinds: Vec<EntityType>,
    examples: Vec<&'static EntityType>,
    without: Vec<Vec<String>>,
    goals: Vec<Vec<Goal>>,
    retired: Vec<bool>,
    flags: Vec<Option<&'static str>>,
    stores: Vec<Stores>,
    code: Vec<Code>,
    parts: Vec<Vec<Part>>,
    /// In the order of [`Voice`].
    voices: Vec<[Option<IdOr<SoundEvent>>; 3]>,
    /// The spawners of vanilla and of mods, for biomes that have some of mods.
    spawners: HashMap<(u8, usize), Vec<Spawner>>,
}

static TABLE: OnceLock<Table> = OnceLock::new();

/// Adds the mobs. The first one gets the number [`count`]. This works once.
pub fn publish(mobs: Vec<Declaration>) -> Result<(), Refusal> {
    if TABLE.get().is_some() {
        return Err(Refusal::TooLate);
    }
    let table = build(mobs)?;
    TABLE.set(table).map_err(|_| Refusal::TooLate)
}

/// How many vanilla types there are.
const fn count() -> usize {
    EntityType::ALL.len()
}

/// Whether an entity of a mod can be based on this: a mob, a boat or a minecart.
#[must_use]
pub fn can_be_example(kind: &EntityType) -> bool {
    let is_vehicle = kind.boat.is_some() || kind.resource_name.ends_with("minecart");
    let is_mob = kind.mob && *kind != EntityType::ENDER_DRAGON && *kind != EntityType::PLAYER;
    is_mob || is_vehicle
}

fn build(declarations: Vec<Declaration>) -> Result<Table, Refusal> {
    let mut names = HashSet::new();
    let mut table = Table {
        kinds: Vec::new(),
        examples: Vec::new(),
        without: Vec::new(),
        goals: Vec::new(),
        retired: Vec::new(),
        flags: Vec::new(),
        stores: Vec::new(),
        code: Vec::new(),
        parts: Vec::new(),
        voices: Vec::new(),
        spawners: HashMap::new(),
    };
    for declared in declarations {
        let name = declared.name.clone();
        let split = name.split_once(':');
        if !split.is_some_and(|(owner, path)| owner != "minecraft" && !path.is_empty()) {
            return Err(Refusal::BadName(name));
        }
        if !names.insert(name.clone()) {
            return Err(Refusal::NameTwice(name));
        }
        if !declared.retired && !can_be_example(declared.like) {
            return Err(Refusal::NotAMob(name));
        }
        let id = u16::try_from(count() + table.kinds.len()).map_err(|_| Refusal::TooMany)?;
        // These stay for as long as the server runs, like the vanilla types.
        let name: &'static str = Box::leak(name.into_boxed_str());
        for spawn in &declared.spawns {
            let group = declared.group.unwrap_or(declared.like.category);
            add_spawn(&mut table.spawners, name, group, spawn);
        }
        table.kinds.push(kind(id, name, &declared));
        table.examples.push(declared.like);
        table.without.push(declared.without);
        table.goals.push(declared.goals);
        table.retired.push(declared.retired);
        table.flags.push(declared.flag);
        table.stores.push(declared.stores);
        table.code.push(declared.code);
        table.parts.push(declared.parts);
        table.voices.push([
            declared.hurt_sound,
            declared.death_sound,
            declared.ambient_sound,
        ]);
    }
    check_targets(&table)?;
    Ok(table)
}

/// Goals can also be about the mobs of other mods, so this comes after all of them are there.
fn check_targets(table: &Table) -> Result<(), Refusal> {
    for (mob, goals) in table.kinds.iter().zip(&table.goals) {
        for target in goals.iter().filter_map(|goal| goal.target.as_ref()) {
            let own = || table.kinds.iter().any(|kind| kind.resource_name == target);
            let vanilla = target.strip_prefix("minecraft:").unwrap_or(target);
            if EntityType::from_name(vanilla).is_none() && !own() {
                let mob = mob.resource_name.to_owned();
                return Err(Refusal::NoTarget(mob, target.clone()));
            }
        }
    }
    Ok(())
}

fn kind(id: u16, name: &'static str, declared: &Declaration) -> EntityType {
    let like = declared.like;
    let mut kind = EntityType {
        id,
        resource_name: name,
        saveable: true,
        ..like.clone()
    };
    if !declared.attributes.is_empty() {
        let mut all = like.attributes.to_vec();
        for (attribute, value) in &declared.attributes {
            all.retain(|(other, _)| other.id != attribute.id);
            all.push((attribute.clone(), *value));
        }
        kind.attributes = Box::leak(all.into_boxed_slice());
    }
    if let Some(size) = declared.size {
        kind.dimension = [size.width, size.height];
        kind.eye_height = size.eye_height;
        // Those of the vanilla mob do not fit any more, so the usual ones for the size count.
        (kind.poses, kind.baby_poses) = (&[], &[]);
        kind.baby_attachments = None;
        kind.baby_dimensions = like.baby_dimensions.map(|_| EntityDimensions {
            width: size.width / 2.0,
            height: size.height / 2.0,
            eye_height: size.eye_height / 2.0,
        });
    }
    kind.category = declared.group.unwrap_or(like.category);
    kind.fire_immune = declared.fire_immune.unwrap_or(like.fire_immune);
    kind.experience_reward = declared.experience.unwrap_or(like.experience_reward);
    kind.hurt_sound = vanilla_sound(declared.hurt_sound.as_ref()).or(like.hurt_sound);
    kind.death_sound = vanilla_sound(declared.death_sound.as_ref()).or(like.death_sound);
    kind.ambient_sound = vanilla_sound(declared.ambient_sound.as_ref()).or(like.ambient_sound);
    kind
}

const fn vanilla_sound(sound: Option<&IdOr<SoundEvent>>) -> Option<Sound> {
    match sound {
        Some(IdOr::Id(sound)) => Some(*sound),
        _ => None,
    }
}

fn add_spawn(
    spawners: &mut HashMap<(u8, usize), Vec<Spawner>>,
    name: &'static str,
    category: &'static MobCategory,
    spawn: &Spawn,
) {
    for biome in &spawn.biomes {
        let list = spawners.entry((biome.id, category.id)).or_insert_with(|| {
            let vanilla = vanilla_spawners(biome, category).iter();
            let copy = vanilla.map(|spawner| Spawner { ..*spawner });
            copy.collect()
        });
        list.push(Spawner {
            r#type: name,
            min_count: spawn.min_count,
            max_count: spawn.max_count,
            weight: spawn.weight,
        });
    }
}

fn vanilla_spawners(biome: &Biome, category: &MobCategory) -> &'static [Spawner] {
    let spawners = &biome.spawners;
    match category.id {
        id if id == MobCategory::MONSTER.id => spawners.monster,
        id if id == MobCategory::CREATURE.id => spawners.creature,
        id if id == MobCategory::AMBIENT.id => spawners.ambient,
        id if id == MobCategory::AXOLOTLS.id => spawners.axolotls,
        id if id == MobCategory::UNDERGROUND_WATER_CREATURE.id => {
            spawners.underground_water_creature
        }
        id if id == MobCategory::WATER_CREATURE.id => spawners.water_creature,
        id if id == MobCategory::WATER_AMBIENT.id => spawners.water_ambient,
        id if id == MobCategory::MISC.id => spawners.misc,
        _ => &[],
    }
}

/// What can appear by itself in a biome, from vanilla and from mods.
#[must_use]
pub fn spawners(biome: &Biome, category: &MobCategory) -> &'static [Spawner] {
    if crate::pack_biomes::has_whole_spawns(biome.id) {
        return vanilla_spawners(biome, category);
    }
    TABLE
        .get()
        .and_then(|table| table.spawners.get(&(biome.id, category.id)))
        .map_or_else(|| vanilla_spawners(biome, category), Vec::as_slice)
}

/// The mobs of all mods, without those whose mod is gone.
pub fn all() -> impl Iterator<Item = &'static EntityType> {
    let all = TABLE.get().into_iter();
    all.flat_map(|table| table.kinds.iter().zip(&table.retired))
        .filter(|(_, retired)| !**retired)
        .map(|(kind, _)| kind)
}

pub(crate) fn by_id(id: u16) -> Option<&'static EntityType> {
    let index = usize::from(id).checked_sub(count())?;
    TABLE.get()?.kinds.get(index)
}

pub(crate) fn by_name(name: &str) -> Option<&'static EntityType> {
    // Vanilla names are never looked for here.
    name.contains(':').then(|| {
        let mut all = TABLE.get()?.kinds.iter();
        all.find(|kind| kind.resource_name == name)
    })?
}

impl EntityType {
    fn mod_index(&self) -> Option<usize> {
        usize::from(self.id).checked_sub(count())
    }

    /// The vanilla type that this one is like, which is itself for vanilla types.
    #[must_use]
    pub fn example(&'static self) -> &'static Self {
        let example = self
            .mod_index()
            .and_then(|index| TABLE.get()?.examples.get(index).copied());
        example.unwrap_or(self)
    }

    /// The number of the vanilla type that this one is like.
    #[must_use]
    pub fn example_id(&self) -> u16 {
        let example = self
            .mod_index()
            .and_then(|index| TABLE.get()?.examples.get(index));
        example.map_or(self.id, |example| example.id)
    }

    /// Whether the mod of this mob is gone.
    #[must_use]
    pub fn is_retired(&self) -> bool {
        self.mod_index()
            .and_then(|index| TABLE.get()?.retired.get(index).copied())
            .unwrap_or_default()
    }

    pub(crate) fn flag(&self) -> Option<&'static str> {
        *TABLE.get()?.flags.get(self.mod_index()?)?
    }

    /// What each mob of this type carries.
    #[must_use]
    pub fn stores(&self) -> Option<&'static Stores> {
        let index = self.mod_index()?;
        let stores = TABLE.get()?.stores.get(index)?;
        (!stores.list().is_empty()).then_some(stores)
    }

    #[must_use]
    pub fn code(&self) -> Code {
        self.mod_index()
            .and_then(|index| TABLE.get()?.code.get(index).copied())
            .unwrap_or_default()
    }

    /// The sound that its mod chose for this, whatever the vanilla mob does.
    #[must_use]
    pub fn own_sound(&self, voice: Voice) -> Option<&'static IdOr<SoundEvent>> {
        let index = self.mod_index()?;
        TABLE.get()?.voices.get(index)?[voice as usize].as_ref()
    }

    /// The boxes that can be hit besides its body.
    #[must_use]
    pub fn parts(&self) -> &'static [Part] {
        self.mod_index()
            .and_then(|index| TABLE.get()?.parts.get(index))
            .map_or(&[], Vec::as_slice)
    }

    /// Parts of the behavior that a mod took away.
    #[must_use]
    pub fn without(&self) -> &'static [String] {
        self.mod_index()
            .and_then(|index| TABLE.get()?.without.get(index))
            .map_or(&[], Vec::as_slice)
    }

    /// What a mob of a mod does on top of its example.
    #[must_use]
    pub fn goals(&self) -> &'static [Goal] {
        self.mod_index()
            .and_then(|index| TABLE.get()?.goals.get(index))
            .map_or(&[], Vec::as_slice)
    }

    fn owner_and_path(&self) -> (&'static str, &'static str) {
        let name = self.resource_name;
        name.split_once(':').unwrap_or(("minecraft", name))
    }

    /// The full name, such as `minecraft:pig` or `mod:path`.
    #[must_use]
    pub fn key(&self) -> String {
        let (owner, path) = self.owner_and_path();
        format!("{owner}:{path}")
    }

    /// The name of the loot table for its drops.
    #[must_use]
    pub fn loot_table(&self) -> String {
        let (owner, path) = self.owner_and_path();
        format!("{owner}:entities/{path}")
    }

    /// The name of the loot table for shearing a mob of a mod.
    #[must_use]
    pub fn shearing_table(&self) -> Option<String> {
        self.mod_index()?;
        let (owner, path) = self.owner_and_path();
        Some(format!("{owner}:shearing/{path}"))
    }

    #[must_use]
    pub fn translation_key(&self) -> String {
        let (owner, path) = self.owner_and_path();
        format!("entity.{owner}.{}", path.replace('/', "."))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn brute(name: &str) -> Declaration {
        Declaration {
            name: name.to_owned(),
            like: &EntityType::ZOMBIE,
            group: None,
            size: Some(Size {
                width: 1.0,
                height: 3.0,
                eye_height: 2.5,
            }),
            attributes: vec![(Attributes::MAX_HEALTH, 60.0)],
            fire_immune: Some(true),
            experience: None,
            hurt_sound: None,
            death_sound: None,
            ambient_sound: None,
            without: vec!["zombie_attack".to_owned()],
            goals: Vec::new(),
            spawns: vec![Spawn {
                biomes: vec![&Biome::PLAINS],
                weight: 10,
                min_count: 1,
                max_count: 2,
            }],
            stores: Stores::default(),
            code: Code::default(),
            parts: Vec::new(),
            retired: false,
            flag: None,
        }
    }

    #[test]
    fn a_mod_mob_is_like_its_example() {
        let refused = |mobs| build(mobs).err();
        let twice = refused(vec![brute("caves:brute"), brute("caves:brute")]);
        assert_eq!(twice, Some(Refusal::NameTwice("caves:brute".into())));
        let dart = Declaration {
            like: &EntityType::ARROW,
            ..brute("caves:dart")
        };
        assert_eq!(
            refused(vec![dart]),
            Some(Refusal::NotAMob("caves:dart".into()))
        );

        let hunter = |target: &str| {
            let mut mob = brute("caves:brute");
            mob.goals.push(Goal {
                kind: GoalKind::Hunt,
                priority: 1,
                speed: 1.0,
                range: 8.0,
                target: Some(target.to_owned()),
            });
            refused(vec![mob])
        };
        assert_eq!(hunter("minecraft:cow"), None);
        assert_eq!(hunter("caves:brute"), None);
        let nobody = Refusal::NoTarget("caves:brute".into(), "caves:moth".into());
        assert_eq!(hunter("caves:moth"), Some(nobody));

        let mut gone = brute("caves:gone");
        gone.retired = true;
        gone.spawns.clear();
        publish(vec![brute("caves:deep/brute"), gone]).unwrap();
        let mob = EntityType::from_name("caves:deep/brute").unwrap();
        assert_eq!(EntityType::from_raw(mob.id), Some(mob));
        assert_eq!(mob.example(), &EntityType::ZOMBIE);
        assert_ne!(mob, &EntityType::ZOMBIE);
        assert_eq!((mob.height(), mob.fire_immune), (3.0, true));
        assert_eq!(mob.experience_reward, EntityType::ZOMBIE.experience_reward);
        let health = mob.attributes.iter();
        let mut health = health.filter(|(kind, _)| kind.id == Attributes::MAX_HEALTH.id);
        assert_eq!(health.next().map(|(_, value)| *value), Some(60.0));
        assert!(health.next().is_none());
        assert_eq!(mob.loot_table(), "caves:entities/deep/brute");
        let shearing = mob.shearing_table();
        assert_eq!(shearing.as_deref(), Some("caves:shearing/deep/brute"));
        assert_eq!(EntityType::SHEEP.shearing_table(), None);
        assert_eq!(mob.translation_key(), "entity.caves.deep.brute");
        assert_eq!(EntityType::PIG.key(), "minecraft:pig");
        assert!(EntityType::from_name("caves:gone").unwrap().is_retired());
        assert_eq!(all().count(), 1);

        let plains = spawners(&Biome::PLAINS, &MobCategory::MONSTER);
        assert_eq!(plains.len(), Biome::PLAINS.spawners.monster.len() + 1);
        let desert = spawners(&Biome::DESERT, &MobCategory::MONSTER);
        assert_eq!(desert.len(), Biome::DESERT.spawners.monster.len());
    }
}
