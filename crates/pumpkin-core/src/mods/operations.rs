//! What mods can ask of the server while they run. The data has the form of the event fields.
use super::fields::{EventField, Input, Value, write_choice, write_optional, write_part};
use crate::entity::EntityBase;
use crate::entity::own_mobs::MobOrder;
use crate::server::Server;
use crate::stores::menu::Layout;
use crate::world::World;
use crate::world::mod_animations::ModAnimation;
use crate::world::mod_particles::ModParticles;
use crate::world::mod_requests::ModRequest;
use crate::world::mod_things::ModAction;
use crate::world::mod_things::Place;
use pumpkin_data::Advancement;
use pumpkin_data::damage::DamageType;
use pumpkin_data::data_component_impl::EquipmentSlot;
use pumpkin_data::effect::StatusEffect;
use pumpkin_data::game_event::GameEvent;
use pumpkin_data::item::Item;
use pumpkin_data::item_stack::ItemStack;
use pumpkin_data::potion::Effect;
use pumpkin_data::sound::SoundCategory;
use pumpkin_data::tag::RegistryKey;
use pumpkin_data::{Block, BlockStateId, Property};
use pumpkin_inventory::crafting::own_recipes::{Grid, match_fluids, match_own};
use pumpkin_protocol::codec::recipe::{DynamicRecipe, OwnedRecipeIngredient};
use pumpkin_util::math::{position::BlockPos, vector3::Vector3};
use std::sync::{Arc, PoisonError};
use uuid::Uuid;

/// The world and the id: type, position, rotation, movement, then the things of living ones.
const READ_ENTITY: u32 = 64;
/// The world and the place: the number of the state.
const READ_BLOCK: u32 = 65;
/// The world, the middle, the distance, the block and the most that are wanted: the places.
const FIND_BLOCKS: u32 = 66;
/// The world, the id and the distance: the block that the entity looks at.
const LOOK_AT: u32 = 67;
/// The id of a player: the last name that this server knows.
const PLAYER_NAME: u32 = 68;

/// The name of a block and values of its properties: the number of the state. The numbers are only
/// the same until the server stops.
const FIND_STATE: u32 = 69;
/// The number of a state: the name of the block and the values of all its properties.
const DESCRIBE_STATE: u32 = 70;
/// A registry, a data map and an entry, all by name: the value as JSON, if it has one.
const READ_DATA_MAP: u32 = 71;
/// The id of a recipe, an item that it makes and an item that it uses, each if it matters: the
/// recipes that fit all of them. Each has its id, type and group, the items or `#` tags for each ingredient,
/// and the result.
const FIND_RECIPES: u32 = 72;
/// A type of recipes, how many columns the grid has, and its items row by row. The answer lists
/// the id, the file and the result of each recipe that fits, the one to use first. The mod has to
/// do the tests of ingredients and computed results itself, as the file says.
const MATCH_RECIPES: u32 = 73;
/// How many tanks a recipe can take fluids from.
const MAX_TANKS: usize = 64;
/// Blocks and entities: what they hold.
pub(super) const READ_STORES: u32 = 74;

/// The world and a list of changes. All of them happen in the next tick, or none.
const CHANGE: u32 = 96;
/// A list of ids of recipes, each with the JSON of a data pack file or with nothing to remove it.
/// All of them change at once, or none.
const CHANGE_RECIPES: u32 = 97;
/// Moves items, fluids, power and the like between blocks and entities, all of it or nothing.
pub(super) const MOVE: u32 = 98;

/// What a mod needs for blocks, spawning and sounds.
pub const CHANGE_WORLD: &str = "pumpkin:change_world";
/// What a mod needs to hurt, heal or move things.
pub const CHANGE_ENTITIES: &str = "pumpkin:change_entities";
/// What a mod needs for experience, the player list and kicking.
pub const CHANGE_PLAYERS: &str = "pumpkin:change_players";
/// What a mod needs to keep areas loaded.
pub const HOLD_AREAS: &str = "pumpkin:hold_areas";
/// What a mod needs to make explosions.
pub const EXPLODE: &str = "pumpkin:explode";
/// What a mod needs to run commands.
pub const RUN_COMMANDS: &str = "pumpkin:run_commands";
/// The most changes of one request.
const MAX_CHANGES: u32 = 1024;

const MAX_FIND_DISTANCE: u32 = 32;
const MAX_FOUND: u32 = 1024;
const MAX_LOOK_DISTANCE: f64 = 128.0;

/// Why the server did not do what a mod asked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    Unsupported,
    Malformed,
    /// More than a mod can ask for at once.
    Limit,
    /// The mod does not have the permission.
    Denied,
    /// The world, the entity or the player is not there.
    Gone,
    Unloaded,
    /// Something else is changing it. Asking later helps.
    Busy,
}

/// Queues what a mod wants to change. `allowed` tells whether it has a permission.
pub fn change(
    server: &Server,
    mod_id: &str,
    allowed: impl Fn(&str) -> bool,
    operation: u32,
    request: &[u8],
) -> Result<Vec<u8>, Refusal> {
    if operation == CHANGE_RECIPES {
        if !allowed(CHANGE_WORLD) {
            return Err(Refusal::Denied);
        }
        let mut input = Input(request);
        let changes: Vec<(String, Option<String>)> = value(&mut input)?;
        finish(&input)?;
        let changed = server.recipe_manager.change_from_json(&changes);
        return changed.map(|()| Vec::new()).map_err(|error| {
            tracing::warn!("The recipes of the mod {mod_id} are not used: {error}");
            Refusal::Malformed
        });
    }
    if operation == MOVE {
        return super::stores::run(server, mod_id, allowed, request);
    }
    if operation != CHANGE {
        return Err(Refusal::Unsupported);
    }
    let mut input = Input(request);
    let world = world(server, &mut input)?;
    let count: u32 = value(&mut input)?;
    if count > MAX_CHANGES {
        return Err(Refusal::Limit);
    }
    let mut changes = Vec::new();
    for _ in 0..count {
        let (permission, change) = read_change(&mut input)?;
        let others = |channel: &str| {
            let owner = channel.split_once(':').map(|(owner, _)| owner);
            owner != Some(mod_id)
        };
        let foreign = matches!(&change, ModRequest::Message { channel, .. } if others(channel));
        if foreign || !allowed(permission) {
            return Err(Refusal::Denied);
        }
        changes.push(change);
    }
    finish(&input)?;
    // A refusal is written to the log with the name of the mod.
    world.queue_mod_requests(mod_id.to_owned(), changes, drop);
    Ok(Vec::new())
}

fn read_change(input: &mut Input<'_>) -> Result<(&'static str, ModRequest), Refusal> {
    Ok(match value::<u8>(input)? {
        0 => (
            CHANGE_WORLD,
            ModRequest::SetBlock {
                position: value(input)?,
                state: value(input)?,
            },
        ),
        1 => (
            CHANGE_WORLD,
            ModRequest::Spawn {
                kind: value(input)?,
                position: value(input)?,
            },
        ),
        2 => (
            CHANGE_WORLD,
            ModRequest::Sound {
                sound: named(input, pumpkin_data::mod_sounds::find)?,
                category: named(input, SoundCategory::from_name)?,
                position: value(input)?,
                volume: value(input)?,
                pitch: value(input)?,
                players: value(input)?,
            },
        ),
        3 => (
            CHANGE_ENTITIES,
            ModRequest::Damage {
                target: value(input)?,
                amount: value(input)?,
                kind: named(input, DamageType::from_name)?,
                attacker: value(input)?,
            },
        ),
        4 => (
            CHANGE_ENTITIES,
            ModRequest::Heal {
                target: value(input)?,
                amount: value(input)?,
            },
        ),
        kind @ (33 | 35 | 37) => (CHANGE_WORLD, read_effect(kind, input)?),
        kind @ (36 | 39 | 40) => (CHANGE_ENTITIES, read_order(kind, input)?),
        5 => (
            CHANGE_ENTITIES,
            ModRequest::Teleport {
                target: value(input)?,
                position: value(input)?,
                yaw: value(input)?,
                pitch: value(input)?,
            },
        ),
        6 => (
            CHANGE_ENTITIES,
            ModRequest::Push {
                target: value(input)?,
                velocity: value(input)?,
            },
        ),
        12 => {
            let (position, delay) = (value(input)?, value(input)?);
            (CHANGE_WORLD, ModRequest::BlockTick { position, delay })
        }
        kind @ (14..=21 | 24 | 34 | 38) => {
            let (permission, action) = read_action(kind, input)?;
            (permission, ModRequest::Action(action))
        }
        22 => (
            CHANGE_ENTITIES,
            ModRequest::GiveEffect {
                target: value(input)?,
                effect: Effect {
                    effect_type: effect_kind(input)?,
                    duration: value(input)?,
                    amplifier: value(input)?,
                    ambient: value(input)?,
                    show_particles: value(input)?,
                    show_icon: value(input)?,
                    blend: false,
                },
            },
        ),
        kind @ (23 | 29) => (CHANGE_ENTITIES, read_entity_change(kind, input)?),
        30 => (
            CHANGE_WORLD,
            ModRequest::ClockRate {
                rate: value(input)?,
            },
        ),
        26 => (
            CHANGE_ENTITIES,
            ModRequest::KeepMob {
                target: value(input)?,
                stays: value(input)?,
            },
        ),
        kind => (CHANGE_PLAYERS, read_player_change(kind, input)?),
    })
}

fn read_entity_change(kind: u8, input: &mut Input<'_>) -> Result<ModRequest, Refusal> {
    let target = value(input)?;
    Ok(if kind == 23 {
        let effect = effect_kind(input)?;
        ModRequest::TakeEffect { target, effect }
    } else {
        let ticks = value(input)?;
        ModRequest::Freeze { target, ticks }
    })
}

fn effect_kind(input: &mut Input<'_>) -> Result<&'static StatusEffect, Refusal> {
    let name: String = value(input)?;
    StatusEffect::from_minecraft_name(&name).ok_or(Refusal::Malformed)
}

fn read_action(kind: u8, input: &mut Input<'_>) -> Result<(&'static str, ModAction), Refusal> {
    Ok(match kind {
        14 => {
            let action = ModAction::ShowBar {
                name: value(input)?,
                title: value(input)?,
                health: value(input)?,
                look: value(input)?,
                flags: value(input)?,
                players: value(input)?,
                owner: value(input)?,
            };
            (CHANGE_PLAYERS, action)
        }
        15 => {
            let name = value(input)?;
            (CHANGE_PLAYERS, ModAction::HideBar { name })
        }
        16 => {
            let action = ModAction::OpenMenu {
                name: value(input)?,
                player: value(input)?,
                title: value(input)?,
                rows: value(input)?,
                items: value(input)?,
                moves: value(input)?,
                owner: value(input)?,
            };
            (CHANGE_PLAYERS, action)
        }
        17 => {
            let action = ModAction::HoldArea {
                name: value(input)?,
                position: value(input)?,
                radius: value(input)?,
                ticks: value(input)?,
            };
            (HOLD_AREAS, action)
        }
        18 => {
            let name = value(input)?;
            (HOLD_AREAS, ModAction::ReleaseArea { name })
        }
        19 => {
            let action = ModAction::Explode {
                position: value(input)?,
                power: value(input)?,
                breaks_blocks: value(input)?,
                source: value(input)?,
            };
            (EXPLODE, action)
        }
        38 => {
            let (text, position): (_, Vector3<f64>) = (value(input)?, value(input)?);
            if !position.length_squared().is_finite() {
                return Err(Refusal::Malformed);
            }
            (RUN_COMMANDS, ModAction::Command { text, position })
        }
        20 => {
            let action = ModAction::RollLoot {
                table: value(input)?,
                position: value(input)?,
                tool: value(input)?,
                luck: value(input)?,
                entity: value(input)?,
            };
            (CHANGE_WORLD, action)
        }
        24 | 34 => {
            let action = ModAction::OpenStores {
                name: value(input)?,
                player: value(input)?,
                title: value(input)?,
                place: if kind == 34 {
                    Place::Mob(value(input)?)
                } else if value(input)? {
                    Place::Block(value(input)?)
                } else {
                    Place::Slot(value(input)?)
                },
                layout: Layout {
                    window: value(input)?,
                    slots: value(input)?,
                    bars: value(input)?,
                },
            };
            (CHANGE_PLAYERS, action)
        }
        _ => {
            let action = ModAction::PlaceFeature {
                name: value(input)?,
                position: value(input)?,
            };
            (CHANGE_WORLD, action)
        }
    })
}

fn read_player_change(kind: u8, input: &mut Input<'_>) -> Result<ModRequest, Refusal> {
    let player = value(input)?;
    Ok(match kind {
        7 => ModRequest::Experience {
            player,
            points: value(input)?,
        },
        8 => ModRequest::Levels {
            player,
            levels: value(input)?,
        },
        9 => ModRequest::ListName {
            player,
            name: value(input)?,
        },
        10 => ModRequest::ListTexts {
            player,
            header: value(input)?,
            footer: value(input)?,
        },
        13 => ModRequest::Message {
            player,
            channel: value(input)?,
            data: value(input)?,
        },
        11 => ModRequest::Kick {
            player,
            reason: value(input)?,
        },
        31 => ModRequest::RespawnPlace {
            player,
            position: value(input)?,
        },
        32 => ModRequest::Sleep {
            player,
            position: value(input)?,
        },
        25 => ModRequest::Cooldown {
            player,
            group: value(input)?,
            ticks: value(input)?,
        },
        28 => {
            let name: String = value(input)?;
            let advancement = Advancement::from_minecraft_name(&name);
            ModRequest::Advancement {
                player,
                advancement: advancement.ok_or(Refusal::Malformed)?,
                criterion: value(input)?,
            }
        }
        27 => {
            let name: String = value(input)?;
            // Those of the game only come from the game.
            if name.starts_with("minecraft:") || !name.contains(':') {
                return Err(Refusal::Malformed);
            }
            let fields: String = value(input)?;
            let fields = serde_json::from_str(&fields).map_err(|_| Refusal::Malformed)?;
            ModRequest::Trigger {
                player,
                name,
                fields,
            }
        }
        _ => return Err(Refusal::Malformed),
    })
}

fn named<T>(input: &mut Input<'_>, find: impl Fn(&str) -> Option<T>) -> Result<T, Refusal> {
    let name: String = value(input)?;
    find(name.strip_prefix("minecraft:").unwrap_or(&name)).ok_or(Refusal::Malformed)
}

/// What a mob should do, or an animation of any entity.
fn read_order(kind: u8, input: &mut Input<'_>) -> Result<ModRequest, Refusal> {
    if kind == 39 || kind == 40 {
        return Ok(ModRequest::Animation(ModAnimation {
            entity: value(input)?,
            name: value(input)?,
            speed: value(input)?,
            repeats: kind == 40,
        }));
    }
    let mob = value(input)?;
    let order = match value::<u8>(input)? {
        0 => MobOrder::Walk(value(input)?, value(input)?),
        1 => MobOrder::Look(value(input)?),
        2 => MobOrder::Fight(value(input)?),
        3 => MobOrder::Stand,
        4 => MobOrder::Leave,
        _ => return Err(Refusal::Malformed),
    };
    Ok(ModRequest::Order { mob, order })
}

/// A game event, particles or light.
fn read_effect(kind: u8, input: &mut Input<'_>) -> Result<ModRequest, Refusal> {
    if kind == 37 {
        let (position, light) = (value(input)?, value(input)?);
        return Ok(ModRequest::Light { position, light });
    }
    if kind == 35 {
        return Ok(ModRequest::Particles(ModParticles {
            name: value(input)?,
            position: value(input)?,
            count: value(input)?,
            spread: value(input)?,
            speed: value(input)?,
            far: value(input)?,
            color: value(input)?,
            size: value(input)?,
            ticks: value(input)?,
        }));
    }
    Ok(ModRequest::GameEvent {
        event: named(input, GameEvent::from_name)?,
        position: value(input)?,
        source: value(input)?,
    })
}
fn find_recipes(server: &Server, input: &mut Input<'_>, out: &mut Vec<u8>) -> Result<(), Refusal> {
    let id: Option<String> = value(input)?;
    let made: Option<&'static Item> = value(input)?;
    let used: Option<&'static Item> = value(input)?;
    finish(input)?;
    let found = server.recipe_manager.find_recipes(|info| {
        let result = info.result.as_ref();
        id.as_ref().is_none_or(|id| info.id == *id)
            && made.is_none_or(|item| result.is_some_and(|own| own.item == item))
            && used.is_none_or(|item| info.ingredients.iter().any(|own| own.match_item(item)))
    });
    Value::write(&(found.len() as u32), out);
    for info in found {
        Value::write(&info.id, out);
        Value::write(&info.kind, out);
        Value::write(&info.group, out);
        let parts = info.ingredients.iter().map(|part| match part {
            OwnedRecipeIngredient::Simple(id) => vec![id.clone()],
            OwnedRecipeIngredient::Tagged(tag) => vec![format!("#{tag}")],
            OwnedRecipeIngredient::OneOf(ids) => ids.clone(),
        });
        Value::write(&parts.collect::<Vec<_>>(), out);
        Value::write(&info.result, out);
    }
    Ok(())
}

fn match_recipes(server: &Server, input: &mut Input<'_>, out: &mut Vec<u8>) -> Result<(), Refusal> {
    let kind: String = value(input)?;
    let width: u32 = value(input)?;
    let items: Vec<ItemStack> = value(input)?;
    // Without tanks, the mod does not expect to hear about fluids.
    let tanks: Option<Vec<(String, u64)>> = match input.0 {
        [] => None,
        _ => Some(value(input)?),
    };
    finish(input)?;
    let grid = Grid::new(&items, width as usize).ok_or(Refusal::Limit)?;
    let given = tanks.as_deref().unwrap_or_default();
    if given.len() > MAX_TANKS {
        return Err(Refusal::Limit);
    }
    let recipes = server.recipe_manager.get_dynamic_recipes_internal();
    let found = recipes.iter().filter_map(|recipe| match recipe {
        DynamicRecipe::Own(own) if own.kind == kind => {
            let taken = match_fluids(own, given)?;
            let found = match_own(own, grid, None)?;
            let found = ((found.id, own.json.clone()), found.result);
            Some((found, (taken, own.made_fluids.clone())))
        }
        _ => None,
    });
    if tanks.is_some() {
        Value::write(&found.collect::<Vec<_>>(), out);
    } else {
        let found = found.filter(|(_, (_, made))| made.is_empty());
        Value::write(&found.map(|(found, _)| found).collect::<Vec<_>>(), out);
    }
    Ok(())
}

fn read_data_map(input: &mut Input<'_>, out: &mut Vec<u8>) -> Result<(), Refusal> {
    let registry: String = value(input)?;
    let name: String = value(input)?;
    let entry: String = value(input)?;
    finish(input)?;
    let registry = RegistryKey::from_string(&registry).ok_or(Refusal::Malformed)?;
    let maps = pumpkin_data::data_maps::all();
    let mut maps = maps.iter();
    let map = maps.find(|own| own.registry == registry && own.name == name);
    let entry = entry.strip_prefix("minecraft:").unwrap_or(&entry);
    let found = map.and_then(|map| map.values.values().find(|(name, _)| name == entry));
    Value::write(&found.map(|(_, value)| value.to_string()), out);
    Ok(())
}

/// Answers what a mod wants to know.
pub fn read(server: &Server, operation: u32, request: &[u8]) -> Result<Vec<u8>, Refusal> {
    let mut input = Input(request);
    let mut out = Vec::new();
    match operation {
        READ_ENTITY => {
            let (_, entity) = entity(server, &mut input)?;
            finish(&input)?;
            write_entity(entity.as_ref(), &mut out)?;
        }
        READ_BLOCK => {
            let world = world(server, &mut input)?;
            let position: BlockPos = value(&mut input)?;
            finish(&input)?;
            let state = world
                .read_block_state_id(&position)
                .map_err(|_| Refusal::Unloaded)?;
            Value::write(&state, &mut out);
        }
        FIND_BLOCKS => {
            let world = world(server, &mut input)?;
            let middle = value(&mut input)?;
            let distance: u32 = value(&mut input)?;
            let block = value(&mut input)?;
            let most: u32 = value(&mut input)?;
            finish(&input)?;
            if distance > MAX_FIND_DISTANCE || most > MAX_FOUND {
                return Err(Refusal::Limit);
            }
            let found = find_blocks(&world, middle, distance as i32, block, most as usize);
            Value::write(&found, &mut out);
        }
        LOOK_AT => {
            let (world, entity) = entity(server, &mut input)?;
            let distance: f64 = value(&mut input)?;
            finish(&input)?;
            if !(0.0..=MAX_LOOK_DISTANCE).contains(&distance) {
                return Err(Refusal::Limit);
            }
            let entity = entity.get_entity();
            let look = Vector3::rotation_vector(
                f64::from(entity.pitch.load()),
                f64::from(entity.yaw.load()),
            );
            let eye = entity.get_eye_pos();
            let found = world.ray_trace_block(eye, eye + look * distance, false);
            write_optional(found, &mut out, |(position, side, place), out| {
                Value::write(&position, out);
                write_choice(&side, out);
                Value::write(&place, out);
            });
        }
        PLAYER_NAME => {
            let id: Uuid = value(&mut input)?;
            finish(&input)?;
            let mut names = server
                .data
                .user_cache
                .write()
                .unwrap_or_else(PoisonError::into_inner);
            let name = names.get_by_uuid(id).map(|entry| entry.name);
            Value::write(&name, &mut out);
        }
        FIND_STATE => {
            let block: &Block = value(&mut input)?;
            let values: Vec<(String, String)> = value(&mut input)?;
            finish(&input)?;
            let values = values.iter().map(|(key, text)| {
                let value = Property::from_str_pair(key, text);
                value.filter(|value| {
                    let slot = block.property_slot(value.key());
                    slot.is_some_and(|slot| slot.index_of(*value).is_some())
                })
            });
            let values: Vec<_> = values.collect::<Option<_>>().ok_or(Refusal::Malformed)?;
            Value::write(
                &block.apply_properties(block.default_state.id, &values),
                &mut out,
            );
        }
        DESCRIBE_STATE => {
            let state: BlockStateId = value(&mut input)?;
            finish(&input)?;
            let block = Block::from_state_id(state);
            let values = block.property_values(state).map(|value| {
                let key = value.key().to_str().to_owned();
                (key, value.value_str().to_owned())
            });
            Value::write(&block, &mut out);
            Value::write(&values.collect::<Vec<_>>(), &mut out);
        }
        FIND_RECIPES => find_recipes(server, &mut input, &mut out)?,
        MATCH_RECIPES => match_recipes(server, &mut input, &mut out)?,
        READ_STORES => super::stores::read(server, &mut input, &mut out)?,
        READ_DATA_MAP => read_data_map(&mut input, &mut out)?,
        _ => return Err(Refusal::Unsupported),
    }
    Ok(out)
}

pub(super) fn value<T: Value>(input: &mut Input<'_>) -> Result<T, Refusal> {
    T::read(input).ok_or(Refusal::Malformed)
}

pub(super) const fn finish(input: &Input<'_>) -> Result<(), Refusal> {
    if input.0.is_empty() {
        Ok(())
    } else {
        Err(Refusal::Malformed)
    }
}

pub(super) fn world(server: &Server, input: &mut Input<'_>) -> Result<Arc<World>, Refusal> {
    let name: String = value(input)?;
    let worlds = server.worlds.load();
    let found = worlds
        .iter()
        .find(|world| world.dimension.minecraft_name == name);
    found.cloned().ok_or(Refusal::Gone)
}

fn entity(
    server: &Server,
    input: &mut Input<'_>,
) -> Result<(Arc<World>, Arc<dyn EntityBase>), Refusal> {
    let world = world(server, input)?;
    let entity = world
        .get_entity_by_uuid(value(input)?)
        .ok_or(Refusal::Gone)?;
    Ok((world, entity))
}

fn write_entity(entity: &dyn EntityBase, out: &mut Vec<u8>) -> Result<(), Refusal> {
    let base = entity.get_entity();
    EventField::write(&base.entity_type, out);
    Value::write(&base.pos.load(), out);
    Value::write(&(base.yaw.load(), base.pitch.load()), out);
    Value::write(&base.velocity.load(), out);
    Value::write(&base.is_in_water(), out);
    Value::write(&(base.is_in_liquid() && !base.is_in_water()), out);
    let living = entity.get_living_entity();
    Value::write(&living.is_some(), out);
    let Some(living) = living else {
        return Ok(());
    };
    Value::write(&(living.health.load(), living.get_max_health()), out);
    // The game can hold these while it asks a mod.
    let effects = living
        .active_effects
        .try_lock()
        .map_err(|_| Refusal::Busy)?;
    Value::write(&(effects.len() as u32), out);
    for effect in effects.values() {
        write_part(effect.effect_type.minecraft_name.as_bytes(), out);
        Value::write(&(effect.duration, effect.amplifier), out);
    }
    drop(effects);
    let gear = living
        .entity_equipment
        .try_lock()
        .map_err(|_| Refusal::Busy)?;
    let mut worn: Vec<ItemStack> = [
        EquipmentSlot::MAIN_HAND,
        EquipmentSlot::OFF_HAND,
        EquipmentSlot::FEET,
        EquipmentSlot::LEGS,
        EquipmentSlot::CHEST,
        EquipmentSlot::HEAD,
    ]
    .iter()
    .map(|slot| gear.get(slot))
    .collect();
    drop(gear);
    if let Some(player) = entity.get_player() {
        let inventory = &player.inventory;
        let items = inventory
            .main_inventory
            .try_read()
            .map_err(|_| Refusal::Busy)?;
        if let Some(held) = items.get(usize::from(inventory.get_selected_slot())) {
            worn[0] = held.clone();
        }
    }
    Value::write(&worn, out);
    Ok(())
}

/// The nearest ones come first. Chunks that are not loaded are left out.
fn find_blocks(
    world: &World,
    middle: BlockPos,
    distance: i32,
    block: &'static Block,
    most: usize,
) -> Vec<BlockPos> {
    let mut found = Vec::new();
    let is_block = |id: BlockStateId| Block::from_state_id(id).id == block.id;
    for shell in 0..=distance {
        for x in -shell..=shell {
            for y in -shell..=shell {
                let edge = x.abs() == shell || y.abs() == shell;
                let step = if edge { 1 } else { (2 * shell).max(1) };
                for z in (-shell..=shell).step_by(step as usize) {
                    if found.len() == most {
                        return found;
                    }
                    let Some(place) = offset(middle, x, y, z) else {
                        continue;
                    };
                    if world.read_block_state_id(&place).is_ok_and(is_block) {
                        found.push(place);
                    }
                }
            }
        }
    }
    found
}

fn offset(middle: BlockPos, x: i32, y: i32, z: i32) -> Option<BlockPos> {
    Some(BlockPos::new(
        middle.0.x.checked_add(x)?,
        middle.0.y.checked_add(y)?,
        middle.0.z.checked_add(z)?,
    ))
}

#[cfg(test)]
mod tests {
    use super::{
        CHANGE, CHANGE_RECIPES, CHANGE_WORLD, DESCRIBE_STATE, FIND_BLOCKS, FIND_RECIPES,
        FIND_STATE, Input, MATCH_RECIPES, READ_BLOCK, READ_DATA_MAP, READ_ENTITY, Refusal, Value,
        change, find_blocks, read,
    };
    use crate::test_support::TestServer;
    use pumpkin_data::data_maps::DataMap;
    use pumpkin_data::item_stack::ItemStack;
    use pumpkin_data::tag::RegistryKey;
    use pumpkin_data::{Block, dimension::Dimension, entity::EntityType, item::Item};
    use pumpkin_util::math::position::BlockPos;
    use pumpkin_world::chunk::ChunkData;
    use pumpkin_world::world::BlockFlags;
    use uuid::Uuid;

    type Part<'a> = &'a dyn Fn(&mut Vec<u8>);

    #[tokio::test]
    async fn a_mod_reads_blocks_and_entities() {
        let server = TestServer::new();
        let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
        let place = BlockPos::new(8, 64, 8);
        let chunk = ChunkData::empty_sync(0, 0);
        world
            .level
            .loaded_chunks
            .insert(place.chunk_position(), chunk);
        for x in [1, 3, 6] {
            let state = Block::STONE.default_state.id;
            world.set_block_state(&place.add(x, 0, 0), state, BlockFlags::empty());
        }
        let near = find_blocks(&world, place, 4, &Block::STONE, 9);
        assert_eq!(near, [place.add(1, 0, 0), place.add(3, 0, 0)]);
        assert_eq!(find_blocks(&world, place, 8, &Block::STONE, 1).len(), 1);

        let name = "minecraft:overworld".to_owned();
        let ask = |operation, parts: &[Part<'_>]| {
            let mut request = Vec::new();
            name.write(&mut request);
            for part in parts {
                part(&mut request);
            }
            read(&server, operation, &request)
        };
        let far = BlockPos::new(500, 64, 0);
        let unloaded = ask(READ_BLOCK, &[&|out| Value::write(&far, out)]);
        assert_eq!(unloaded, Err(Refusal::Unloaded));
        let too_far = |out: &mut Vec<u8>| {
            Value::write(&place, out);
            Value::write(&33u32, out);
            Value::write(&&Block::STONE, out);
            Value::write(&1u32, out);
        };
        assert_eq!(ask(FIND_BLOCKS, &[&too_far]), Err(Refusal::Limit));

        let values = |half: &str| {
            let mut request = Vec::new();
            Value::write(&&Block::OAK_SLAB, &mut request);
            Value::write(&vec![("type".to_owned(), half.to_owned())], &mut request);
            read(&server, FIND_STATE, &request)
        };
        assert_eq!(values("middle"), Err(Refusal::Malformed));
        let top = values("top").unwrap();
        let described = read(&server, DESCRIBE_STATE, &top).unwrap();
        let mut described = Input(&described);
        let block: &Block = Value::read(&mut described).unwrap();
        assert_eq!(block, &Block::OAK_SLAB);
        let values: Vec<(String, String)> = Value::read(&mut described).unwrap();
        assert!(values.contains(&("type".to_owned(), "top".to_owned())));

        let id = Uuid::new_v4();
        let entity = |out: &mut Vec<u8>| Value::write(&id, out);
        assert_eq!(ask(READ_ENTITY, &[&entity]), Err(Refusal::Gone));
        let cow = crate::entity::r#type::from_type(&EntityType::COW, place.to_f64(), &world, id);
        assert!(world.add_entity_silent(cow));
        let cow = ask(READ_ENTITY, &[&entity]).unwrap();
        assert_eq!(&cow[..7], b"\0\0\0\x03cow");
        assert_eq!(cow[7..15], place.to_f64().x.to_be_bytes());
    }

    #[test]
    fn a_mod_changes_and_finds_recipes() {
        let server = TestServer::new();
        let ask = |changes: &[(&str, Option<&str>)]| {
            let changes = changes.iter();
            let changes = changes.map(|(id, json)| ((*id).to_owned(), json.map(str::to_owned)));
            let mut request = Vec::new();
            Value::write(&changes.collect::<Vec<_>>(), &mut request);
            change(&server, "kit", |_| true, CHANGE_RECIPES, &request)
        };
        let find = |id: &str| {
            let mut request = Vec::new();
            Value::write(&Some(id.to_owned()), &mut request);
            Value::write(&None::<&'static Item>, &mut request);
            Value::write(&Some(&Item::STICK), &mut request);
            read(&server, FIND_RECIPES, &request).unwrap()
        };
        let json = r#"{"type": "smelting", "ingredient": "stick", "result": "torch"}"#;
        assert!(find("minecraft:ladder")[3] == 1 && find("kit:torch")[3] == 0);
        assert_eq!(
            ask(&[("ladder", None), ("kit:torch", Some("{}"))]),
            Err(Refusal::Malformed)
        );
        assert_eq!(find("minecraft:ladder")[3], 1);
        assert_eq!(
            ask(&[("ladder", None), ("kit:torch", Some(json))]),
            Ok(Vec::new())
        );
        assert_eq!(find("minecraft:ladder")[3], 0);
        let found = find("kit:torch");
        let mut input = Input(&found);
        assert_eq!(u32::read(&mut input), Some(1));
        assert_eq!(String::read(&mut input).as_deref(), Some("kit:torch"));
        assert_eq!(
            String::read(&mut input).as_deref(),
            Some("minecraft:smelting")
        );
        assert_eq!(Option::<String>::read(&mut input), Some(None));
        let parts = Vec::<Vec<String>>::read(&mut input);
        assert_eq!(parts, Some(vec![vec!["minecraft:stick".to_owned()]]));
        let made = Option::<ItemStack>::read(&mut input).unwrap().unwrap();
        assert_eq!((made.item, input.0.len()), (&Item::TORCH, 0));
    }

    #[test]
    fn the_machine_of_a_mod_finds_its_recipe() {
        let server = TestServer::new();
        let json = r#"{"type": "kit:press", "ingredients": ["stick", "dirt"], "seconds": 4}"#;
        let recipes = &server.recipe_manager;
        recipes.add_from_json("kit:pressed", json).unwrap();
        let ask = |width: u32, items: &[&'static Item]| {
            let items = items.iter().map(|item| ItemStack::new(1, item));
            let mut request = Vec::new();
            Value::write(&"kit:press".to_owned(), &mut request);
            Value::write(&width, &mut request);
            Value::write(&items.collect::<Vec<_>>(), &mut request);
            read(&server, MATCH_RECIPES, &request)
        };
        let found = ask(2, &[&Item::DIRT, &Item::STICK]).unwrap();
        let mut input = Input(&found);
        let found = Vec::<((String, String), ItemStack)>::read(&mut input).unwrap();
        assert_eq!((found.len(), input.0.len()), (1, 0));
        let ((id, file), result) = &found[0];
        assert!(id == "kit:pressed" && file.contains("seconds") && result.is_empty());
        assert_eq!(ask(2, &[&Item::DIRT, &Item::DIRT]), Ok(vec![0; 4]));
        assert_eq!(ask(3, &[&Item::DIRT, &Item::DIRT]), Err(Refusal::Limit));
    }

    #[test]
    fn a_recipe_takes_fluids() {
        type Fluids = Vec<(String, u64)>;
        type Found = Vec<(((String, String), ItemStack), (Fluids, Fluids))>;
        let server = TestServer::new();
        let json = r##"{
            "type": "kit:mix",
            "ingredients": ["stick"],
            "fluids": [{"fluid": "#water", "amount": 500}, {"fluid": "lava", "amount": 20}],
            "result_fluids": [{"fluid": "kit:mud", "amount": 520}]
        }"##;
        let recipes = &server.recipe_manager;
        recipes.add_from_json("kit:mixed", json).unwrap();
        let table = json.replace("kit:mix", "pumpkin:crafting");
        assert!(recipes.add_from_json("kit:table", &table).is_err());
        let ask = |tanks: Option<&[(&str, u64)]>| {
            let mut request = Vec::new();
            Value::write(&"kit:mix".to_owned(), &mut request);
            Value::write(&1u32, &mut request);
            Value::write(&vec![ItemStack::new(1, &Item::STICK)], &mut request);
            if let Some(tanks) = tanks {
                let tanks = tanks.iter();
                let tanks = tanks.map(|(name, amount)| ((*name).to_owned(), *amount));
                Value::write(&tanks.collect::<Vec<_>>(), &mut request);
            }
            read(&server, MATCH_RECIPES, &request).unwrap()
        };
        assert_eq!(ask(None), [0; 4]);
        assert_eq!(
            ask(Some(&[("minecraft:water", 499), ("minecraft:lava", 20)])),
            [0; 4]
        );
        let found = ask(Some(&[("minecraft:lava", 30), ("minecraft:water", 500)]));
        let mut input = Input(&found);
        let found = Found::read(&mut input).unwrap();
        let (taken, made) = &found[0].1;
        let water = ("minecraft:water".to_owned(), 500);
        assert_eq!(*taken, [water, ("minecraft:lava".to_owned(), 20)]);
        assert_eq!(*made, [("kit:mud".to_owned(), 520)]);
        assert_eq!((found.len(), input.0.len()), (1, 0));
    }

    #[test]
    fn a_mod_reads_data_maps() {
        let server = TestServer::new();
        let weight = ("stick".to_owned(), serde_json::json!({"grams": 7}));
        let map = DataMap {
            registry: RegistryKey::Item,
            name: "kit:weights".into(),
            for_clients: false,
            values: [(Item::STICK.id, weight)].into(),
        };
        pumpkin_data::data_maps::add(vec![map]);
        let ask = |registry: &str, entry: &str| {
            let mut request = Vec::new();
            for text in [registry, "kit:weights", entry] {
                Value::write(&text.to_owned(), &mut request);
            }
            let answer = read(&server, READ_DATA_MAP, &request)?;
            Ok(Value::read(&mut Input(&answer)).unwrap())
        };
        let grams = Some(r#"{"grams":7}"#.to_owned());
        assert_eq!(ask("item", "minecraft:stick"), Ok(grams));
        assert_eq!(ask("item", "minecraft:stone"), Ok(None));
        assert_eq!(ask("block", "minecraft:stick"), Ok(None));
        assert_eq!(ask("tools", "minecraft:stick"), Err(Refusal::Malformed));
        let read = pumpkin_data::data_maps::value(RegistryKey::Item, "kit:weights", Item::STICK.id);
        assert_eq!(read.unwrap()["grams"], 7);
    }

    #[tokio::test]
    async fn a_change_needs_its_permission() {
        let server = TestServer::new();
        let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
        let place = BlockPos::new(1, 64, 1);
        let chunk = ChunkData::empty_sync(0, 0);
        world
            .level
            .loaded_chunks
            .insert(place.chunk_position(), chunk);
        let mut request = Vec::new();
        "minecraft:overworld".to_owned().write(&mut request);
        Value::write(&2u32, &mut request);
        request.push(0);
        Value::write(&place, &mut request);
        Value::write(&Block::STONE.default_state.id, &mut request);
        let kick = request.len();
        request.push(11);
        Value::write(&Uuid::new_v4(), &mut request);
        Value::write(
            &pumpkin_util::text::TextComponent::text("bye"),
            &mut request,
        );

        let ask =
            |request: &[u8]| change(&server, "kit", |name| name == CHANGE_WORLD, CHANGE, request);
        assert_eq!(ask(&request), Err(Refusal::Denied));
        request.truncate(kick);
        assert_eq!(ask(&request), Err(Refusal::Malformed));
        let mut message = request[.."minecraft:overworld".len() + 4].to_vec();
        Value::write(&1u32, &mut message);
        message.push(13);
        Value::write(&Uuid::new_v4(), &mut message);
        Value::write(&"other:key".to_owned(), &mut message);
        Value::write(&bytes::Bytes::new(), &mut message);
        let any = change(&server, "kit", |_| true, CHANGE, &message);
        assert_eq!(any, Err(Refusal::Denied));
        assert!(change(&server, "other", |_| true, CHANGE, &message).is_ok());
        let count = "minecraft:overworld".len() + 7;
        request[count] = 1;
        assert_eq!(ask(&request), Ok(Vec::new()));
        world.run_mod_requests();
        assert_eq!(world.get_block(&place), &Block::STONE);
    }
}
