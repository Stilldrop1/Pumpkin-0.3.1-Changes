//! The blocks and items of mods.
use super::remember;
use super::sounds::{SoundForm, sounds};
use pumpkin_command::snbt::SnbtParser;
use pumpkin_command::string_reader::StringReader;
use pumpkin_core::entity::ai::pathfinder::node::PathType;
use pumpkin_core::mods::hooks::{BlockHook, ItemHook};
use pumpkin_data::abilities::Ability;
use pumpkin_data::block_state::PistonBehavior;
use pumpkin_data::data_component::DataComponent;
use pumpkin_data::data_component_impl::{EquipmentSlot, Operation};
use pumpkin_data::entity::EntityType;
use pumpkin_data::fluid::{Fluid, FluidFlow};
use pumpkin_data::item::Item;
use pumpkin_data::mod_items::Launcher;
use pumpkin_data::mod_stores::{Access, Holds, Store, Stores};
use pumpkin_data::sound::Sound;
use pumpkin_data::{
    Block, BlockId, Enchantment, Flammable, Property, mod_blocks, mod_fluids, mod_items,
};
use pumpkin_mod_loader::declarations::ContentKind;
use pumpkin_nbt::compound::NbtCompound;
use pumpkin_util::math::boundingbox::BoundingBox;
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::{fs, io};

/// The values of each property. The first one is the default.
pub(super) type Properties = BTreeMap<String, Vec<String>>;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct BlockForm {
    /// The vanilla block that decides everything which is not said here.
    like: String,
    /// Whether it also has the states of that block and does what it does.
    #[serde(default)]
    inherit: bool,
    #[serde(default)]
    properties: Properties,
    hardness: Option<f32>,
    blast_resistance: Option<f32>,
    slipperiness: Option<f32>,
    flammable: Option<FireForm>,
    push: Option<PushForm>,
    /// Pistons move its neighbours along.
    sticky: Option<StickyForm>,
    #[serde(default)]
    needs_support: bool,
    /// Whether one climbs it, falls softly and sinks when sneaking, like in scaffolding.
    #[serde(default)]
    scaffolding: bool,
    enchanting_power: Option<f32>,
    /// How it explodes, if it is like TNT.
    blast: Option<BlastForm>,
    /// What mobs think of it when they plan a way, such as `damage_other` or `water`.
    path_type: Option<String>,
    /// What they think of the places next to it, such as `danger_other`.
    adjacent_path_type: Option<String>,
    /// When code of the mod runs, such as `use`.
    #[serde(default)]
    hooks: Vec<String>,
    #[serde(default)]
    random_ticks: bool,
    /// Whether there is no item that places it.
    #[serde(default)]
    no_item: bool,
    /// The feature flag that the world has to have for this, such as `caves:deep`. A data pack
    /// turns it on.
    flag: Option<String>,
    #[serde(default)]
    states: Vec<StateForm>,
    /// What it holds, by name.
    #[serde(default)]
    stores: BTreeMap<String, StoreForm>,
    /// It is a fluid like water or lava. Its bucket is the item `<name>_bucket`, which the mod can
    /// also declare itself.
    fluid: Option<FluidForm>,
}

/// The names of blocks.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct MeetingForm {
    /// The name of a fluid or a block.
    with: String,
    /// What a source turns to, and flowing fluid without its own result.
    result: String,
    flowing_result: Option<String>,
}

/// Everything that is not said is as in the example.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FluidForm {
    /// The ticks between two steps.
    tick_delay: Option<u8>,
    /// The levels that it loses with each block.
    drop_off: Option<u8>,
    /// How far it looks for a way down.
    slope_distance: Option<u8>,
    /// Whether two sources next to each other make a new one.
    infinite: Option<bool>,
    extinguishes: Option<bool>,
    drowns: Option<bool>,
    push: Option<f64>,
    friction: Option<f64>,
    swim_speed: Option<f64>,
    sink: Option<f64>,
    item_friction: Option<f64>,
    slows_mining: Option<bool>,
    hydrates: Option<bool>,
    fill_sound: Option<String>,
    empty_sound: Option<String>,
    vaporize_sound: Option<String>,
    vaporizes: Option<bool>,
    boats: Option<bool>,
    /// What it turns to when it touches others. The first that fits counts.
    #[serde(default)]
    meets: Vec<MeetingForm>,
    /// The block of a mod that a cauldron turns to with this in it. It is like `cauldron` and
    /// its property `level` is how full it is.
    cauldron: Option<String>,
    drip_chance: Option<f32>,
    #[serde(default)]
    no_bucket: bool,
}

#[derive(Clone, Copy, Deserialize)]
#[serde(deny_unknown_fields)]
struct BlastForm {
    power: f32,
    fuse: u16,
}

/// Either slots for items, or an amount of a unit up to a capacity.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct StoreForm {
    items: Option<usize>,
    unit: Option<String>,
    capacity: Option<u64>,
    /// The names of what goes in, or `#` tags of items. Everything does without them.
    #[serde(default)]
    only: Vec<String>,
    /// What hoppers and pipes can do at each side: `in`, `out`, `both` or `none`. They can do both
    /// at every side without this, and nothing at sides that are missing in it.
    sides: Option<BTreeMap<String, SideForm>>,
    /// Whether players fill and empty it with items such as buckets.
    #[serde(default)]
    by_hand: bool,
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
enum SideForm {
    None,
    In,
    Out,
    Both,
}

impl SideForm {
    const fn access(self) -> Access {
        Access {
            puts: matches!(self, Self::In | Self::Both),
            takes: matches!(self, Self::Out | Self::Both),
        }
    }
}

/// Higher numbers catch fire or burn away sooner.
#[derive(Clone, Copy, Deserialize)]
#[serde(deny_unknown_fields)]
struct FireForm {
    spread_chance: u8,
    burn_chance: u8,
}

/// The names of blocks, or of tags with `#`.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct StickyForm {
    /// Without any it sticks to all.
    #[serde(default)]
    only: Vec<String>,
    #[serde(default)]
    never: Vec<String>,
}

/// What happens in front of a piston.
#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
enum PushForm {
    Normal,
    Destroy,
    Block,
    PushOnly,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct StateForm {
    #[serde(default)]
    when: BTreeMap<String, String>,
    light: Option<u8>,
    power: Option<u8>,
    comparator: Option<u8>,
    /// Boxes from one corner to the other, in sixteenths of a block as in models.
    shape: Option<Vec<[f64; 6]>>,
    /// The fluid that is in it, such as `minecraft:lava`. A block takes those that one of its
    /// states has, and changes to that state when a bucket is emptied into it.
    fluid: Option<String>,
    sounds: Option<SoundForm>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ItemForm {
    like: String,
    /// A click throws it.
    throw: Option<ThrowForm>,
    /// Bonuses that grow with what is in the stack.
    #[serde(default)]
    bonuses: Vec<BonusForm>,
    /// Written as in the give command, such as `{max_stack_size:16}`.
    #[serde(default)]
    components: String,
    /// When code of the mod runs, such as `use`.
    #[serde(default)]
    hooks: Vec<String>,
    /// What it can do as a tool, such as `axe_strip`. Without a list it can do what `like` can.
    abilities: Option<Vec<String>>,
    mending: Option<f32>,
    /// How it shoots, if it is like a bow.
    launcher: Option<LauncherForm>,
    /// A number in the custom data or a store of the item that decides how worn it is.
    durability: Option<DurabilityForm>,
    /// Whether two damaged ones can be crafted into one.
    #[serde(default = "yes")]
    combine: bool,
    /// The kind of entity that it places, if `like` is a boat, a minecart, a spawn egg or a bucket
    /// with a mob.
    places: Option<String>,
    /// The feature flag that the world has to have for this, such as `caves:deep`. A data pack
    /// turns it on.
    flag: Option<String>,
    #[serde(default = "yes")]
    grindstone: bool,
    /// How many fit in a stack that has a component, such as `{"custom_data": 1}`.
    #[serde(default)]
    stack_limits: BTreeMap<String, u8>,
    /// Whether players can throw it away.
    #[serde(default = "yes")]
    throwing: bool,
    /// How many ticks it lies on the ground before it is gone.
    lifetime: Option<i16>,
    /// Levels that every stack has, without showing them.
    #[serde(default)]
    enchantments: BTreeMap<String, i32>,
    /// Added to the levels of a stack that has them.
    #[serde(default)]
    enchantment_bonus: BTreeMap<String, i32>,
    /// Its own data that can change without starting to mine again, such as `custom_data`. This is
    /// for clients, as the server goes on anyway.
    #[serde(default)]
    keep_mining_on: Vec<String>,
    /// How a client shows that it is used, such as `drink` or an animation of the client half.
    use_animation: Option<String>,
    /// The tab for its recipes in the recipe book of clients, such as `kit:machines`.
    recipe_tab: Option<String>,
    /// What a single one holds, by name. The sides mean nothing here.
    #[serde(default)]
    stores: BTreeMap<String, StoreForm>,
}

/// Everything that is not said is as with a bow.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct LauncherForm {
    /// The names of what it shoots, or tags with a `#`.
    ammunition: Vec<String>,
    /// More of that, which only counts in the other hand.
    #[serde(default)]
    held_ammunition: Vec<String>,
    /// The ticks until it is drawn completely.
    draw_time: Option<f32>,
    /// The speed of a complete draw, in blocks per tick.
    velocity: Option<f32>,
    spread: Option<f32>,
    /// What flies instead of an arrow, such as `snowball`.
    projectile: Option<String>,
    /// What it shoots in creative mode without ammunition.
    creative_ammunition: Option<String>,
}

/// What a launcher can shoot besides arrows. Everything else needs more than a direction.
const PROJECTILES: [&EntityType; 9] = [
    &EntityType::SNOWBALL,
    &EntityType::EGG,
    &EntityType::ENDER_PEARL,
    &EntityType::EXPERIENCE_BOTTLE,
    &EntityType::FIREBALL,
    &EntityType::SMALL_FIREBALL,
    &EntityType::WITHER_SKULL,
    &EntityType::DRAGON_FIREBALL,
    &EntityType::WIND_CHARGE,
];

fn launcher(form: Option<LauncherForm>, like: &str) -> Result<Option<Launcher>, String> {
    let Some(form) = form else {
        return Ok(None);
    };
    if Item::from_registry_key(like) != Some(&Item::BOW) {
        return Err("only an item that is like a bow can be a launcher".to_owned());
    }
    let find = |name: &str| {
        let item = Item::from_registry_key(name.strip_prefix("minecraft:").unwrap_or(name));
        item.ok_or_else(|| format!("there is no item {name}"))
    };
    let names = |names: Vec<String>| {
        let names = names.into_iter().map(|name| {
            if name.starts_with('#') || (name.contains(':') && !name.starts_with("minecraft:")) {
                // Tags and the items of mods are only known later.
                return Ok(name);
            }
            find(&name).map(Item::key)
        });
        names.collect::<Result<Vec<_>, String>>()
    };
    let projectile = form.projectile.map(|name| {
        let kind = EntityType::from_name(&name).filter(|kind| PROJECTILES.contains(kind));
        kind.ok_or_else(|| format!("a launcher can not shoot {name}"))
    });
    let creative = form.creative_ammunition.as_deref().map(find).transpose()?;
    let (draw_time, velocity) = (form.draw_time.unwrap_or(20.0), form.velocity.unwrap_or(3.0));
    let spread = form.spread.unwrap_or(1.0);
    if !(draw_time > 0.0 && (0.0..=100.0).contains(&velocity) && spread >= 0.0) {
        return Err("the numbers of the launcher make no sense".to_owned());
    }
    Ok(Some(Launcher {
        ammunition: names(form.ammunition)?,
        held_ammunition: names(form.held_ammunition)?,
        draw_time,
        velocity,
        spread,
        projectile: projectile.transpose()?,
        creative_ammunition: creative.unwrap_or(&Item::ARROW),
    }))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DurabilityForm {
    per: String,
    /// The value of an item without wear.
    most: i32,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct BonusForm {
    attribute: String,
    /// Such as `mainhand` or `chest`.
    slot: String,
    /// A number in the custom data, or a store of the item.
    per: String,
    /// The bonus for each one of it.
    amount: f64,
    most: Option<f64>,
    /// As for the modifiers of vanilla items. Without one this is `add_value`.
    operation: Option<String>,
}

/// Everything that is not said is as for a snowball.
#[derive(Deserialize)]
#[serde(default, deny_unknown_fields)]
struct ThrowForm {
    speed: f32,
    gravity: f64,
    drag: f64,
    damage: f32,
    explosion: Option<f32>,
    sound: String,
}

impl Default for ThrowForm {
    fn default() -> Self {
        Self {
            speed: 1.5,
            gravity: 0.03,
            drag: 0.99,
            damage: 0.0,
            explosion: None,
            sound: "entity.snowball.throw".to_owned(),
        }
    }
}

const fn yes() -> bool {
    true
}

/// What mods declared so far.
#[derive(Default)]
pub struct Content {
    blocks: BTreeMap<String, BlockForm>,
    items: Vec<mod_items::Declaration>,
}

impl Content {
    pub fn add(&mut self, kind: ContentKind, name: &str, json: &[u8]) -> Result<(), String> {
        match kind {
            ContentKind::Block => {
                let form = read(json).map_err(|error| format!("the block {name}: {error}"))?;
                self.blocks.insert(name.to_owned(), form);
            }
            ContentKind::Item => {
                let item = item(name, json).map_err(|error| format!("the item {name}: {error}"))?;
                self.items.push(item);
            }
            ContentKind::Mob
            | ContentKind::Effect
            | ContentKind::Rarity
            | ContentKind::MobGroup
            | ContentKind::Job => {}
        }
        Ok(())
    }

    /// Puts everything in the lists of the game. `world` remembers the blocks and items, so that
    /// those of a missing mod keep their place and come back with it.
    pub fn publish(self, world: &Path) -> Result<(), String> {
        let (mut blocks, mut items) = (Vec::new(), self.items);
        let mut properties = BTreeMap::new();
        for (name, form) in self.blocks {
            let number = usize::from(Item::COUNT) + items.len();
            let mut block =
                block(&name, &form).map_err(|error| format!("the block {name}: {error}"))?;
            if let Some(fluid) = &mut block.fluid
                && form.fluid.as_ref().is_some_and(|form| !form.no_bucket)
            {
                fluid.bucket = bucket(&name, block.like, &mut items)?;
            }
            if !form.no_item && form.fluid.is_none() {
                // The mod can declare the item itself, under the same name.
                let own = items.iter().position(|item| item.name == name);
                let number = own.map_or(number, |own| usize::from(Item::COUNT) + own);
                block.item_id = u16::try_from(number).map_err(|_| "there are too many items")?;
                if own.is_none() {
                    let like = Item::from_id(block.like.item_id);
                    items.push(mod_items::Declaration {
                        name: name.clone(),
                        like: like.filter(|item| item.id != 0).unwrap_or(&Item::STONE),
                        components: NbtCompound::new(),
                        rules: mod_items::Rules {
                            flag: block.rules.flag,
                            ..mod_items::Rules::default()
                        },
                        stores: Stores::default(),
                        retired: false,
                    });
                }
            }
            properties.insert(name, known_properties(&block));
            blocks.push(block);
        }
        let failed = |error| format!("the blocks of mods could not be remembered: {error}");
        for (name, properties) in
            remember_blocks(&world.join("mod_blocks.json"), properties).map_err(failed)?
        {
            let form = BlockForm {
                like: "stone".to_owned(),
                inherit: false,
                properties,
                flammable: None,
                push: None,
                sticky: None,
                needs_support: false,
                scaffolding: false,
                enchanting_power: None,
                blast: None,
                path_type: None,
                adjacent_path_type: None,
                hooks: Vec::new(),
                hardness: None,
                blast_resistance: None,
                slipperiness: None,
                random_ticks: false,
                no_item: true,
                flag: None,
                states: Vec::new(),
                stores: BTreeMap::new(),
                fluid: None,
            };
            let mut block =
                block(&name, &form).map_err(|error| format!("the block {name}: {error}"))?;
            block.retired = true;
            blocks.push(block);
        }
        let names: BTreeSet<_> = items.iter().map(|item| item.name.clone()).collect();
        for name in remember(&world.join("mod_items.txt"), &names).map_err(failed)? {
            items.push(mod_items::Declaration {
                name,
                like: &Item::PAPER,
                components: NbtCompound::new(),
                rules: mod_items::Rules::default(),
                stores: Stores::default(),
                retired: true,
            });
        }
        if !blocks.is_empty() {
            mod_blocks::publish(blocks)
                .map_err(|refusal| format!("the blocks of mods were refused: {refusal:?}"))?;
        }
        if !items.is_empty() {
            mod_items::publish(items)
                .map_err(|refusal| format!("the items of mods were refused: {refusal:?}"))?;
        }
        Ok(())
    }
}

fn read<'a, T: Deserialize<'a>>(json: &'a [u8]) -> Result<T, String> {
    serde_json::from_slice(json).map_err(|error| error.to_string())
}

pub(super) fn hooks(names: &[String], bit: impl Fn(&str) -> Option<u32>) -> Result<u32, String> {
    names.iter().try_fold(0, |bits, name| {
        let bit = bit(name).ok_or_else(|| format!("there is no hook {name}"))?;
        Ok(bits | bit)
    })
}

/// Reads components that are written as in the give command. There can be none.
pub fn read_components(text: &str) -> Result<NbtCompound, String> {
    if text.is_empty() {
        return Ok(NbtCompound::new());
    }
    let mut reader = StringReader::new(text);
    let read = SnbtParser::parse_for_commands(&mut reader).ok();
    let read = read.filter(|_| !reader.can_read_char());
    let read = read.and_then(|components| components.extract_compound().cloned());
    read.ok_or_else(|| "the components can not be read".to_owned())
}

/// Checks what only clients use. The names of a mod start with its id.
fn check_shown(form: &ItemForm) -> Result<(), String> {
    let own = |name: &str| {
        name.split_once(':')
            .is_some_and(|(id, name)| !id.is_empty() && !name.is_empty())
    };
    if let Some(name) = &form.use_animation
        && !own(name)
        && name
            .parse::<pumpkin_data::data_component_impl::ConsumeAnimation>()
            .is_err()
    {
        return Err(format!("there is no animation {name}"));
    }
    if let Some(name) = &form.recipe_tab
        && !own(name)
    {
        return Err(format!("the recipe tab {name} should be like mod:name"));
    }
    Ok(())
}

fn bonus(form: &BonusForm) -> Result<mod_items::Bonus, String> {
    let attribute = pumpkin_data::mod_attributes::by_name(&form.attribute);
    let attribute = attribute.ok_or_else(|| format!("there is no attribute {}", form.attribute))?;
    let slot = EquipmentSlot::get_from_name(&form.slot);
    let operation = match form.operation.as_deref() {
        None | Some("add_value") => Operation::AddValue,
        Some("add_multiplied_base") => Operation::AddMultipliedBase,
        Some("add_multiplied_total") => Operation::AddMultipliedTotal,
        Some(other) => return Err(format!("there is no operation {other}")),
    };
    Ok(mod_items::Bonus {
        attribute: attribute.clone(),
        operation,
        slot: slot.ok_or_else(|| format!("there is no slot {}", form.slot))?,
        per: form.per.clone(),
        amount: form.amount,
        most: form.most,
    })
}

fn throw(form: &ThrowForm) -> Result<mod_items::Throw, String> {
    let good = (0.0..=10.0).contains(&form.speed)
        && (-1.0..=1.0).contains(&form.gravity)
        && (0.0..=1.0).contains(&form.drag)
        && (0.0..=10_000.0).contains(&form.damage)
        && form
            .explosion
            .is_none_or(|size| (0.0..=16.0).contains(&size));
    if !good {
        return Err("it can not fly like that".to_owned());
    }
    let sound = form.sound.strip_prefix("minecraft:").unwrap_or(&form.sound);
    let sound = Sound::from_name(sound).ok_or_else(|| format!("there is no sound {sound}"))?;
    Ok(mod_items::Throw {
        speed: form.speed,
        gravity: form.gravity,
        drag: form.drag,
        damage: form.damage,
        explosion: form.explosion,
        sound,
    })
}

fn item(name: &str, json: &[u8]) -> Result<mod_items::Declaration, String> {
    let form: ItemForm = read(json)?;
    check_shown(&form)?;
    let like = Item::from_registry_key(&form.like);
    for component in &form.keep_mining_on {
        let known = DataComponent::try_from_name(component);
        known.ok_or_else(|| format!("there is no component {component}"))?;
    }
    let components = read_components(&form.components)?;
    let levels = |levels: &BTreeMap<String, i32>| {
        let levels = levels.iter().map(|(name, level)| {
            let found = Enchantment::from_name(name);
            let found = found.ok_or_else(|| format!("there is no enchantment {name}"))?;
            Ok((found, *level))
        });
        levels.collect::<Result<Vec<_>, String>>()
    };
    let hooks = hooks(&form.hooks, |name| {
        ItemHook::from_name(name).map(ItemHook::bit)
    })?;
    let abilities = |names: Vec<String>| {
        names.iter().try_fold(0, |bits, name| {
            let ability = Ability::from_name(name);
            let ability = ability.ok_or_else(|| format!("there is no ability {name}"))?;
            Ok::<_, String>(bits | ability.bit())
        })
    };
    let limits = form.stack_limits.iter().map(|(name, limit)| {
        let component = DataComponent::try_from_name(name.trim_start_matches("minecraft:"));
        let component = component.or_else(|| DataComponent::try_from_name(name));
        let component = component.ok_or_else(|| format!("there is no component {name}"))?;
        Ok::<_, String>((component, *limit))
    });
    let durability = |form: DurabilityForm| {
        let durability = mod_items::Durability {
            per: form.per,
            most: form.most,
        };
        (form.most > 0)
            .then_some(durability)
            .ok_or("its durability needs a positive number")
    };
    let rules = mod_items::Rules {
        hooks,
        throw: form.throw.as_ref().map(throw).transpose()?,
        bonuses: form.bonuses.iter().map(bonus).collect::<Result<_, _>>()?,
        abilities: form.abilities.map(abilities).transpose()?,
        mending: form.mending,
        launcher: launcher(form.launcher, &form.like)?,
        durability: form.durability.map(durability).transpose()?,
        no_combining: !form.combine,
        places: form.places,
        flag: flag(form.flag)?,
        no_grindstone: !form.grindstone,
        stack_limits: limits.collect::<Result<_, _>>()?,
        no_throwing: !form.throwing,
        lifetime: form.lifetime.map(i32::from),
        enchantments: levels(&form.enchantments)?,
        enchantment_bonus: levels(&form.enchantment_bonus)?,
    };
    Ok(mod_items::Declaration {
        name: name.to_owned(),
        like: like.ok_or_else(|| format!("there is no item {}", form.like))?,
        components,
        rules,
        stores: stores(&form.stores)?,
        retired: false,
    })
}

/// The flags stay for as long as the server runs, like the things that depend on them.
pub fn flag(name: Option<String>) -> Result<Option<&'static str>, String> {
    name.map_or(Ok(None), |name| {
        let good = name.contains(':');
        let flag = || Some(&*Box::leak(name.clone().into_boxed_str()));
        good.then(flag)
            .ok_or_else(|| format!("the flag {name} needs the name of a mod"))
    })
}

/// Looks whether items place kinds that are there and fit. This needs the mobs of mods.
pub fn check_places() -> Result<(), String> {
    use pumpkin_data::entity::{EntityType, entity_from_egg};

    for item in mod_items::all() {
        let Some(name) = mod_items::rules(item).and_then(|rules| rules.places.as_ref()) else {
            continue;
        };
        let failed = |why: &str| Err(format!("the item {}: {why} {name}", item.registry_key));
        let Some(kind) = EntityType::from_name(name) else {
            return failed("there is no entity");
        };
        let like = mod_items::example(item.id).unwrap_or(item);
        let is_cart = |kind: &EntityType| kind.resource_name.ends_with("minecart");
        let example = kind.example();
        let fits = entity_from_egg(like.id).map_or_else(
            || kind.mob && like.registry_key.ends_with("_bucket"),
            |usual| {
                usual.mob == kind.mob
                    && usual.boat.is_some() == kind.boat.is_some()
                    && is_cart(usual) == is_cart(example)
            },
        );
        if !fits {
            return failed(&format!("{} can not place", like.registry_key));
        }
    }
    Ok(())
}

/// The number of the bucket of a fluid, which is added if the mod did not declare it.
fn bucket(
    fluid: &str,
    like: &'static Block,
    items: &mut Vec<mod_items::Declaration>,
) -> Result<u16, String> {
    let name = format!("{fluid}_bucket");
    let own = items.iter().position(|item| item.name == name);
    let number = usize::from(Item::COUNT) + own.unwrap_or(items.len());
    let is_lava = like == &Block::LAVA;
    let like = if is_lava {
        &Item::LAVA_BUCKET
    } else {
        &Item::WATER_BUCKET
    };
    match own {
        Some(own) if items[own].like.crafting_remainder.is_none() => {
            return Err(format!(
                "the item {name} has to be like {}",
                like.registry_key
            ));
        }
        Some(_) => {}
        None => items.push(mod_items::Declaration {
            name,
            like,
            components: NbtCompound::new(),
            rules: mod_items::Rules::default(),
            stores: Stores::default(),
            retired: false,
        }),
    }
    u16::try_from(number).map_err(|_| "there are too many items".to_owned())
}

fn sound(name: Option<&str>) -> Result<Option<Sound>, String> {
    let Some(name) = name else {
        return Ok(None);
    };
    let found = Sound::from_name(name.strip_prefix("minecraft:").unwrap_or(name));
    found
        .map(Some)
        .ok_or_else(|| format!("there is no sound {name}"))
}

fn meetings(forms: &[MeetingForm]) -> Result<&'static [mod_fluids::Meeting], String> {
    let good = |name: &str| name.contains(':') || Block::from_name(name).is_some();
    let all = forms.iter().map(|form| {
        let flowing = form.flowing_result.as_ref().unwrap_or(&form.result);
        if let Some(name) = [&form.with, &form.result, flowing]
            .into_iter()
            .find(|name| !good(name))
        {
            return Err(format!("there is no block {name}"));
        }
        Ok(mod_fluids::Meeting {
            with: form.with.clone(),
            source: form.result.clone(),
            flowing: flowing.clone(),
        })
    });
    // Fluids stay for as long as the server runs.
    Ok(Box::leak(all.collect::<Result<Box<_>, _>>()?))
}

fn cauldron(name: Option<&str>) -> Result<Option<&'static str>, String> {
    let Some(name) = name else {
        return Ok(None);
    };
    if !name.contains(':') || name.starts_with("minecraft:") {
        return Err(format!("{name} is no block of a mod"));
    }
    // Fluids stay for as long as the server runs.
    Ok(Some(Box::leak(Box::from(name))))
}

fn blast(
    form: Option<BlastForm>,
    inherits: bool,
    like: &Block,
) -> Result<Option<mod_blocks::Blast>, String> {
    let Some(form) = form else {
        return Ok(None);
    };
    if !inherits || like != &Block::TNT {
        return Err("a block with a blast has to inherit from tnt".to_owned());
    }
    if !(0.0..=128.0).contains(&form.power) {
        return Err("the power of a blast is from 0 to 128".to_owned());
    }
    Ok(Some(mod_blocks::Blast {
        power: form.power,
        fuse: form.fuse,
    }))
}

fn path_type(name: Option<&str>) -> Result<Option<u8>, String> {
    let Some(name) = name else {
        return Ok(None);
    };
    let found = PathType::from_name(name);
    let found = found.ok_or_else(|| format!("there is no path type {name}"))?;
    Ok(Some(found.number()))
}

fn fluid(form: &FluidForm, like: &Block) -> Result<mod_fluids::Rules, String> {
    let usual = match like.id {
        BlockId::WATER => Fluid::WATER.flow,
        BlockId::LAVA => Fluid::LAVA.flow,
        _ => return Err("a fluid has to be like water or lava".to_owned()),
    };
    let flow = FluidFlow {
        tick_delay: form.tick_delay.unwrap_or(usual.tick_delay),
        drop_off: form.drop_off.unwrap_or(usual.drop_off),
        slope_find_distance: form.slope_distance.unwrap_or(usual.slope_find_distance),
    };
    let good = flow.tick_delay > 0
        && (1..=8).contains(&flow.drop_off)
        && flow.slope_find_distance <= Fluid::MAX_SLOPE_FIND_DISTANCE;
    let moves = [
        form.push,
        form.friction,
        form.swim_speed,
        form.item_friction,
    ];
    let mut moves = moves.into_iter().flatten();
    let sinks = form.sink.is_none_or(|sink| (-1.0..=1.0).contains(&sink));
    if !good || !sinks || !moves.all(|part| (0.0..=1.0).contains(&part)) {
        return Err("the fluid can not flow like that".to_owned());
    }
    let changed = form.tick_delay.or(form.drop_off).or(form.slope_distance);
    Ok(mod_fluids::Rules {
        flow: changed.map(|_| flow),
        infinite: form.infinite,
        extinguishes: form.extinguishes,
        drowns: form.drowns,
        push: form.push,
        friction: form.friction,
        swim_speed: form.swim_speed,
        sink: form.sink,
        item_friction: form.item_friction,
        slows_mining: form.slows_mining,
        hydrates: form.hydrates,
        cauldron: cauldron(form.cauldron.as_deref())?,
        drip_chance: form.drip_chance,
        meets: meetings(&form.meets)?,
        fill_sound: sound(form.fill_sound.as_deref())?,
        empty_sound: sound(form.empty_sound.as_deref())?,
        vaporize_sound: sound(form.vaporize_sound.as_deref())?,
        vaporizes: form.vaporizes,
        boats: form.boats,
        bucket: 0,
    })
}

/// The properties by name, which is how the world remembers them.
fn known_properties(block: &mod_blocks::Declaration) -> Properties {
    let own = block.properties.iter().map(Vec::as_slice);
    let inherited = block.like.property_slots.iter().map(|slot| slot.values);
    let texts = |values: &[Property]| {
        let key = values.first()?.key().to_str().to_owned();
        let values = values.iter().map(|value| value.value_str().to_owned());
        Some((key, values.collect()))
    };
    if block.inherits {
        inherited.filter_map(texts).collect()
    } else {
        own.filter_map(texts).collect()
    }
}

pub(super) fn stores(forms: &BTreeMap<String, StoreForm>) -> Result<Stores, String> {
    let stores = forms.iter().map(|(name, form)| {
        let holds = match (form.items, &form.unit, form.capacity) {
            (Some(slots), None, None) => Holds::Items(slots),
            (None, Some(unit), Some(capacity)) => Holds::Amount {
                unit: unit.clone(),
                capacity,
            },
            _ => {
                return Err(format!(
                    "the store {name} needs either items or a unit and a capacity"
                ));
            }
        };
        let mut sides = [SideForm::Both.access(); 6];
        if let Some(form) = &form.sides {
            sides = [Access::default(); 6];
            for (side, access) in form {
                let names = ["down", "up", "north", "south", "west", "east"];
                let side = names.iter().position(|own| own == side);
                let side = side.ok_or_else(|| format!("the store {name} has an unknown side"))?;
                sides[side] = access.access();
            }
        }
        Ok(Store {
            name: name.clone(),
            holds,
            only: form.only.clone(),
            sides,
            by_hand: form.by_hand,
        })
    });
    let stores = Stores::new(stores.collect::<Result<_, _>>()?);
    stores.ok_or_else(|| "a store has no room, or there are more than 255 slots".to_owned())
}

pub(super) fn property(key: &str, value: &str) -> Result<Property, String> {
    Property::from_str_pair(key, value)
        .ok_or_else(|| format!("no vanilla block has the property {key}={value}"))
}

fn block(name: &str, form: &BlockForm) -> Result<mod_blocks::Declaration, String> {
    let like = Block::from_name(&form.like);
    let like = like.ok_or_else(|| format!("there is no block {}", form.like))?;
    let values = form.properties.iter().map(|(key, values)| {
        let values = values.iter().map(|value| property(key, value));
        values.collect::<Result<Vec<_>, _>>()
    });
    let properties = values.collect::<Result<Vec<_>, _>>()?;
    let inherited = like.property_slots.iter().map(|slot| slot.values.to_vec());
    let own = if form.inherit || form.fluid.is_some() {
        inherited.collect()
    } else {
        properties.clone()
    };
    let states = form.states.iter().map(|state| {
        let when = state.when.iter().map(|(key, value)| property(key, value));
        let when = when.collect::<Result<Vec<_>, _>>()?;
        if let Some(value) = when
            .iter()
            .find(|value| !own.iter().flatten().any(|own| own == *value))
        {
            return Err(format!("it does not have {value:?}"));
        }
        let shape = state.shape.as_ref().map(|boxes| {
            let boxes = boxes.iter().map(|corners| {
                let [x, y, z, to_x, to_y, to_z] = corners.map(|place| place / 16.0);
                let good = x < to_x && y < to_y && z < to_z;
                // As far as vanilla's largest shapes go, such as those of fences.
                let near = corners.iter().all(|place| (-16.0..=32.0).contains(place));
                (good && near)
                    .then(|| BoundingBox::new_array([x, y, z], [to_x, to_y, to_z]))
                    .ok_or_else(|| "a box of its shape has no good corners".to_owned())
            });
            boxes.collect::<Result<Vec<_>, _>>()
        });
        Ok(mod_blocks::StateChange {
            fluid: state.fluid.clone(),
            when,
            light: state.light,
            power: state.power,
            comparator: state.comparator,
            shape: shape.transpose()?,
            sounds: state.sounds.as_ref().map(sounds).transpose()?,
        })
    });
    let hooks = hooks(&form.hooks, |name| {
        BlockHook::from_name(name).map(BlockHook::bit)
    })?;
    Ok(mod_blocks::Declaration {
        name: name.to_owned(),
        like,
        states: states.collect::<Result<_, _>>()?,
        properties,
        hardness: form.hardness,
        blast_resistance: form.blast_resistance,
        slipperiness: form.slipperiness,
        inherits: form.inherit || form.fluid.is_some(),
        flammable: form.flammable.map(|fire| Flammable {
            spread_chance: fire.spread_chance,
            burn_chance: fire.burn_chance,
        }),
        piston_behavior: form.push.map(|push| match push {
            PushForm::Normal => PistonBehavior::Normal,
            PushForm::Destroy => PistonBehavior::Destroy,
            PushForm::Block => PistonBehavior::Block,
            PushForm::PushOnly => PistonBehavior::PushOnly,
        }),
        rules: mod_blocks::Rules {
            hooks,
            needs_support: form.needs_support,
            scaffolding: form.scaffolding,
            enchanting_power: form.enchanting_power,
            blast: blast(form.blast, form.inherit, like)?,
            path_type: path_type(form.path_type.as_deref())?,
            adjacent_path_type: path_type(form.adjacent_path_type.as_deref())?,
            // Without a word from the mod, a block that holds something stays, like in vanilla.
            moves_with_stores: matches!(form.push, Some(PushForm::Normal | PushForm::PushOnly)),
            // Blocks are only declared once.
            sticky: form.sticky.as_ref().map(|sticky| mod_blocks::Sticky {
                only: sticky.only.clone().leak(),
                never: sticky.never.clone().leak(),
            }),
            flag: flag(form.flag.clone())?,
        },
        stores: stores(&form.stores)?,
        fluid: form
            .fluid
            .as_ref()
            .map(|form| fluid(form, like))
            .transpose()?,
        random_ticks: form.random_ticks || hooks & BlockHook::RandomTick.bit() != 0,
        item_id: 0,
        retired: false,
    })
}

/// Adds the blocks to the file, and returns those in it that are not there now.
pub(super) fn remember_blocks(
    file: &Path,
    blocks: BTreeMap<String, Properties>,
) -> io::Result<BTreeMap<String, Properties>> {
    let mut known: BTreeMap<String, Properties> = match fs::read(file) {
        Ok(json) => serde_json::from_slice(&json)?,
        Err(error) if error.kind() == io::ErrorKind::NotFound => BTreeMap::new(),
        Err(error) => return Err(error),
    };
    let names: BTreeSet<_> = blocks.keys().cloned().collect();
    if blocks
        .iter()
        .any(|(name, block)| known.get(name) != Some(block))
    {
        known.extend(blocks);
        if let Some(folder) = file.parent() {
            fs::create_dir_all(folder)?;
        }
        let new = file.with_extension("tmp");
        fs::write(&new, serde_json::to_vec_pretty(&known)?)?;
        fs::rename(&new, file)?;
    }
    known.retain(|name, _| !names.contains(name));
    Ok(known)
}

#[cfg(test)]
mod tests {
    use super::*;
    use pumpkin_data::BlockDirection;
    use pumpkin_data::tag::{self, Taggable};

    fn content(blocks: &[(&str, &str)], items: &[(&str, &str)]) -> Result<Content, String> {
        let mut content = Content::default();
        for (name, json) in blocks {
            content.add(ContentKind::Block, name, json.as_bytes())?;
        }
        for (name, json) in items {
            content.add(ContentKind::Item, name, json.as_bytes())?;
        }
        Ok(content)
    }

    #[test]
    fn wrong_blocks_are_refused() {
        let world = tempfile::tempdir().unwrap();
        let refused = |json: &str| {
            let refused = content(&[("kit:lamp", json)], &[]);
            refused
                .and_then(|content| content.publish(world.path()))
                .unwrap_err()
        };
        assert!(refused("{}").contains("missing field `like`"));
        assert!(refused(r#"{"like": "nothing"}"#).contains("no block nothing"));
        let unknown = r#"{"like": "stone", "properties": {"color": ["red"]}}"#;
        assert!(refused(unknown).contains("color=red"));
        let missing = r#"{"like": "stone", "states": [{"when": {"lit": "true"}}]}"#;
        assert!(refused(missing).contains("does not have"));
        let shape = r#"{"like": "stone", "states": [{"shape": [[8, 0, 0, 0, 16, 16]]}]}"#;
        assert!(refused(shape).contains("shape"));
        let hook = r#"{"like": "stone", "hooks": ["dance"]}"#;
        assert!(refused(hook).contains("hook dance"));

        let store = r#"{"like": "stone", "stores": {"tank": {"unit": "pumpkin:fluid"}}}"#;
        assert!(refused(store).contains("a capacity"));
        let side = r#"{"like": "stone", "stores": {"in": {"items": 1, "sides": {"top": "in"}}}}"#;
        assert!(refused(side).contains("unknown side"));
        let slime = r#"{"like": "water", "fluid": {"drop_off": 0}}"#;
        assert!(refused(slime).contains("can not flow"));
        let glue = r#"{"like": "stone", "sticky": {"always": ["dirt"]}}"#;
        assert!(refused(glue).contains("unknown field `always`"));
        let glue = r##"{"like": "stone", "sticky": {"never": ["dirt", "#planks"]}}"##;
        assert!(content(&[("kit:glue", glue)], &[]).is_ok());
        assert!(refused(r#"{"like": "stone", "path_type": "hot"}"#).contains("path type"));
        let slime = r#"{"like": "water", "fluid": {"fill_sound": "splat"}}"#;
        assert!(refused(slime).contains("no sound splat"));
        let slime = r#"{"like": "water", "fluid": {"meets": [{"with": "lava", "result": "goo"}]}}"#;
        assert!(refused(slime).contains("no block goo"));
        let bomb = r#"{"like": "stone", "blast": {"power": 2, "fuse": 9}}"#;
        assert!(refused(bomb).contains("inherit from tnt"));
        let slime = r#"{"like": "stone", "fluid": {}}"#;
        assert!(refused(slime).contains("like water or lava"));
    }

    #[test]
    fn items_say_how_clients_show_them() {
        let good = r#"{"like": "potion", "use_animation": "kit:stir", "recipe_tab": "kit:drinks"}"#;
        assert!(content(&[], &[("kit:tea", good)]).is_ok());
        for bad in [
            r#"{"like": "potion", "use_animation": "stir"}"#,
            r#"{"like": "potion", "recipe_tab": "drinks"}"#,
        ] {
            assert!(content(&[], &[("kit:tea", bad)]).is_err(), "{bad}");
        }
    }

    #[test]
    fn blocks_and_items_are_there_and_those_of_a_lost_mod_stay() {
        let world = tempfile::tempdir().unwrap();
        let old = r#"{"kit:old": {"lit": ["false", "true"]}}"#;
        fs::write(world.path().join("mod_blocks.json"), old).unwrap();
        fs::write(world.path().join("mod_items.txt"), "kit:lost\n").unwrap();
        let lamp = r#"{
            "like": "minecraft:stone",
            "hooks": ["use", "random_tick"],
            "stores": {"bulbs": {"items": 2, "sides": {"up": "in"}}},
            "properties": {"lit": ["false", "true"]},
            "states": [
                {"shape": [[0, 0, 0, 16, 8, 16]]},
                {"when": {"lit": "true"}, "light": 12}
            ]
        }"#;
        let slime = r#"{"like": "lava", "fluid": {"drop_off": 3},
            "states": [{"when": {"level": "0"}, "light": 4}]}"#;
        let stairs = r#"{"like": "oak_stairs", "inherit": true, "push": "block"}"#;
        let wrench = r#"{"like": "stick", "components": "{max_stack_size: 1}", "hooks": ["swing"], "grindstone": false, "throwing": false, "lifetime": 200,
            "stack_limits": {"minecraft:custom_data": 1},
            "stores": {"power": {"unit": "pumpkin:power", "capacity": 80}},
            "abilities": ["shears_carve", "axe_strip"],
            "enchantments": {"minecraft:efficiency": 2}}"#;
        let content = content(
            &[
                ("kit:lamp", lamp),
                ("kit:stairs", stairs),
                ("kit:slime", slime),
            ],
            &[("kit:wrench", wrench), ("kit:lamp", r#"{"like": "torch"}"#)],
        )
        .unwrap();
        content.publish(world.path()).unwrap();

        let lamp = Block::from_name("kit:lamp").unwrap();
        assert_eq!(
            (lamp.states[0].luminance, lamp.states[1].luminance),
            (0, 12)
        );
        assert!(lamp.states[1].is_side_solid(BlockDirection::Down));
        assert!(!lamp.states[1].is_side_solid(BlockDirection::Up));
        let stores = mod_blocks::stores(lamp.id).unwrap();
        assert_eq!(stores.of_face(BlockDirection::Up), [0, 1]);
        assert!(stores.of_face(BlockDirection::Down).is_empty());
        let item = Item::from_registry_key("kit:lamp").unwrap();
        assert_eq!(lamp.item_id, item.id);
        assert_eq!(Block::from_item_id(item.id), Some(lamp));
        assert_eq!(mod_items::example(item.id), Some(&Item::TORCH));
        let wrench = Item::from_registry_key("kit:wrench").unwrap();
        let rules = mod_items::rules(wrench).unwrap();
        assert_eq!(mod_items::stores(wrench).unwrap().list()[0].name, "power");
        assert_eq!(rules.hooks, ItemHook::Swing.bit());
        assert!(rules.no_grindstone && !rules.no_combining);
        assert_eq!(rules.stack_limits, [(DataComponent::CustomData, 1)]);
        assert_eq!((rules.no_throwing, rules.lifetime), (true, Some(200)));
        assert!(wrench.can(Ability::ShearsCarve) && !wrench.can(Ability::ShearsTrim));
        assert!(rules.enchantments == [(&Enchantment::EFFICIENCY, 2)]);

        let stairs = Block::from_name("kit:stairs").unwrap();
        assert_eq!(stairs.states.len(), Block::OAK_STAIRS.states.len());
        assert_eq!(stairs.piston_behavior, PistonBehavior::Block);

        let slime = Block::from_name("kit:slime").unwrap();
        let fluid = Fluid::of_block_state(slime.states[3].id);
        assert_eq!((fluid.name, fluid.flow.drop_off), ("kit:slime", 3));
        assert_eq!(fluid.flow.tick_delay, Fluid::LAVA.flow.tick_delay);
        assert!(fluid.has_tag(&tag::Fluid::MINECRAFT_LAVA) && fluid.id != Fluid::LAVA.id);
        assert_eq!(slime.states[0].luminance, 4);
        let bucket = mod_fluids::bucket_of(slime.states[0].id).unwrap();
        assert_eq!(bucket.registry_key, "kit:slime_bucket");
        assert_eq!(
            mod_fluids::in_bucket(bucket).map(|fluid| fluid.id),
            Some(fluid.id)
        );

        let old = Block::from_name("kit:old").unwrap();
        assert_eq!(old.states.len(), 2);
        assert_eq!(
            old.states[1].id.network_id(),
            Block::STONE.default_state.id.as_u16()
        );
        let lost = Item::from_registry_key("kit:lost").unwrap();
        assert_eq!(lost.network_id(), Item::PAPER.id);
        let saved = fs::read_to_string(world.path().join("mod_blocks.json")).unwrap();
        assert!(saved.contains("straight"));
        assert!(saved.contains("kit:lamp") && saved.contains("kit:old"));
    }

    #[test]
    fn thrown_items_have_numbers_that_make_sense() -> Result<(), String> {
        let throw = |json: &str| item("kit:rock", json.as_bytes()).map(|item| item.rules.throw);
        let rock = throw(r#"{"like": "stick", "throw": {"damage": 4}}"#)?.ok_or("no throw")?;
        assert_eq!((rock.damage, rock.speed), (4.0, 1.5));
        assert_eq!(rock.sound, Sound::EntitySnowballThrow);
        assert!(throw(r#"{"like": "stick", "throw": {"drag": 3}}"#).is_err());
        assert_eq!(throw(r#"{"like": "stick"}"#)?, None);
        Ok(())
    }

    #[test]
    fn bonuses_grow_with_the_data_of_an_item() -> Result<(), String> {
        let bonus = |operation: &str| {
            let json = format!(
                r#"{{"like": "stick", "bonuses": [{{"attribute": "minecraft:attack_damage", "most": 5,
                "slot": "mainhand", "per": "souls", "amount": 0.5, "operation": "{operation}"}}]}}"#
            );
            item("kit:blade", json.as_bytes()).map(|item| item.rules.bonuses)
        };
        let made = bonus("add_value")?;
        let of = |souls| {
            use pumpkin_data::data_component_impl::CustomDataImpl;
            let mut stack = pumpkin_data::item_stack::ItemStack::new(1, &Item::STICK);
            let mut data = NbtCompound::new();
            data.put_int("souls", souls);
            stack.set_data_component(CustomDataImpl::new(data));
            made[0].of(&stack)
        };
        assert_eq!([of(0), of(4), of(90)], [0.0, 2.0, 5.0]);
        assert!(bonus("twice").is_err());
        Ok(())
    }
}
