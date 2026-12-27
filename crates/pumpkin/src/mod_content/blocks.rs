//! The blocks and items of mods.
use super::remember;
use pumpkin_command::snbt::SnbtParser;
use pumpkin_command::string_reader::StringReader;
use pumpkin_core::mods::hooks::{BlockHook, ItemHook};
use pumpkin_data::abilities::Ability;
use pumpkin_data::block_state::PistonBehavior;
use pumpkin_data::item::Item;
use pumpkin_data::mod_stores::{Access, Holds, Store, Stores};
use pumpkin_data::{Block, Enchantment, Flammable, Property, mod_blocks, mod_items};
use pumpkin_mod_loader::declarations::ContentKind;
use pumpkin_nbt::compound::NbtCompound;
use pumpkin_util::math::boundingbox::BoundingBox;
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::{fs, io};

/// The values of each property. The first one is the default.
type Properties = BTreeMap<String, Vec<String>>;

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
    #[serde(default)]
    needs_support: bool,
    enchanting_power: Option<f32>,
    /// When code of the mod runs, such as `use`.
    #[serde(default)]
    hooks: Vec<String>,
    #[serde(default)]
    random_ticks: bool,
    /// Whether there is no item that places it.
    #[serde(default)]
    no_item: bool,
    #[serde(default)]
    states: Vec<StateForm>,
    /// What it holds, by name.
    #[serde(default)]
    stores: BTreeMap<String, StoreForm>,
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
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ItemForm {
    like: String,
    /// Written as in the give command, such as `{max_stack_size:16}`.
    #[serde(default)]
    components: String,
    /// When code of the mod runs, such as `use`.
    #[serde(default)]
    hooks: Vec<String>,
    /// What it can do as a tool, such as `axe_strip`. Without a list it can do what `like` can.
    abilities: Option<Vec<String>>,
    mending: Option<f32>,
    /// Whether two damaged ones can be crafted into one.
    #[serde(default = "yes")]
    combine: bool,
    #[serde(default = "yes")]
    grindstone: bool,
    /// Levels that every stack has, without showing them.
    #[serde(default)]
    enchantments: BTreeMap<String, i32>,
    /// Added to the levels of a stack that has them.
    #[serde(default)]
    enchantment_bonus: BTreeMap<String, i32>,
    /// What a single one holds, by name. The sides mean nothing here.
    #[serde(default)]
    stores: BTreeMap<String, StoreForm>,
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
            ContentKind::Mob | ContentKind::Effect => {}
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
            if !form.no_item {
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
                        rules: mod_items::Rules::default(),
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
                needs_support: false,
                enchanting_power: None,
                hooks: Vec::new(),
                hardness: None,
                blast_resistance: None,
                slipperiness: None,
                random_ticks: false,
                no_item: true,
                states: Vec::new(),
                stores: BTreeMap::new(),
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

fn item(name: &str, json: &[u8]) -> Result<mod_items::Declaration, String> {
    let form: ItemForm = read(json)?;
    let like = Item::from_registry_key(&form.like);
    let components = if form.components.is_empty() {
        NbtCompound::new()
    } else {
        let mut reader = StringReader::new(&form.components);
        let read = SnbtParser::parse_for_commands(&mut reader).ok();
        let read = read.filter(|_| !reader.can_read_char());
        let read = read.and_then(|components| components.extract_compound().cloned());
        read.ok_or("the components can not be read")?
    };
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
    let rules = mod_items::Rules {
        hooks,
        abilities: form.abilities.map(abilities).transpose()?,
        mending: form.mending,
        no_combining: !form.combine,
        no_grindstone: !form.grindstone,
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

fn property(key: &str, value: &str) -> Result<Property, String> {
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
    let own = if form.inherit {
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
            when,
            light: state.light,
            power: state.power,
            comparator: state.comparator,
            shape: shape.transpose()?,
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
        inherits: form.inherit,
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
            enchanting_power: form.enchanting_power,
        },
        stores: stores(&form.stores)?,
        random_ticks: form.random_ticks || hooks & BlockHook::RandomTick.bit() != 0,
        item_id: 0,
        retired: false,
    })
}

/// Adds the blocks to the file, and returns those in it that are not there now.
fn remember_blocks(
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
    fn blocks_and_items_are_there_and_those_of_a_lost_mod_stay() {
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
        let stairs = r#"{"like": "oak_stairs", "inherit": true, "push": "block"}"#;
        let wrench = r#"{"like": "stick", "components": "{max_stack_size: 1}", "hooks": ["swing"], "grindstone": false,
            "stores": {"power": {"unit": "pumpkin:power", "capacity": 80}},
            "abilities": ["shears_carve", "axe_strip"],
            "enchantments": {"minecraft:efficiency": 2}}"#;
        let content = content(
            &[("kit:lamp", lamp), ("kit:stairs", stairs)],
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
        assert!(wrench.can(Ability::ShearsCarve) && !wrench.can(Ability::ShearsTrim));
        assert!(rules.enchantments == [(&Enchantment::EFFICIENCY, 2)]);

        let stairs = Block::from_name("kit:stairs").unwrap();
        assert_eq!(stairs.states.len(), Block::OAK_STAIRS.states.len());
        assert_eq!(stairs.piston_behavior, PistonBehavior::Block);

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
}
