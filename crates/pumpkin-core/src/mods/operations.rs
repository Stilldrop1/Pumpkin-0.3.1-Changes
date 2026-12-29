//! What mods can ask of the server while they run. The data has the form of the event fields.
use super::fields::{EventField, Input, Value, write_choice, write_optional, write_part};
use crate::entity::EntityBase;
use crate::server::Server;
use crate::world::World;
use pumpkin_data::data_component_impl::EquipmentSlot;
use pumpkin_data::item_stack::ItemStack;
use pumpkin_data::{Block, BlockStateId};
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
            Value::write(
                &find_blocks(&world, middle, distance as i32, block, most as usize),
                &mut out,
            );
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
    use super::{FIND_BLOCKS, READ_BLOCK, READ_ENTITY, Refusal, Value, find_blocks, read};
    use crate::test_support::TestServer;
    use pumpkin_data::{Block, dimension::Dimension, entity::EntityType};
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

        let id = Uuid::new_v4();
        let entity = |out: &mut Vec<u8>| Value::write(&id, out);
        assert_eq!(ask(READ_ENTITY, &[&entity]), Err(Refusal::Gone));
        let cow = crate::entity::r#type::from_type(&EntityType::COW, place.to_f64(), &world, id);
        assert!(world.add_entity_silent(cow));
        let cow = ask(READ_ENTITY, &[&entity]).unwrap();
        assert_eq!(&cow[..7], b"\0\0\0\x03cow");
        assert_eq!(cow[7..15], place.to_f64().x.to_be_bytes());
    }
}
