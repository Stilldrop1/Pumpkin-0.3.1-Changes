//! Data that mods save with worlds, chunks, block entities and entities. It is kept beside the
//! data of plugins and saved with it.
use super::fields::{Input, Value};
use super::operations::{Refusal, value, world};
use crate::entity::EntityBase;
use crate::server::Server;
use crate::world::World;
use pumpkin_nbt::compound::NbtCompound;
use pumpkin_nbt::tag::NbtTag;
use pumpkin_util::math::{position::BlockPos, vector2::Vector2};
use pumpkin_world::chunk::ChunkData;
use std::sync::Arc;

/// Where it is saved and its name: nothing, or its version and the data.
pub const READ: u32 = 160;
/// Where it is saved, its name, and the new data or nothing.
pub const WRITE: u32 = 161;

const MAX_DATA: usize = 64 << 10;

enum Place {
    World(Arc<World>),
    Chunk(Arc<ChunkData>),
    Block(Arc<World>, BlockPos),
    Entity(Arc<dyn EntityBase>),
}

impl Place {
    fn read(server: &Server, input: &mut Input<'_>) -> Result<Self, Refusal> {
        let kind: u8 = value(input)?;
        let world = world(server, input)?;
        Ok(match kind {
            0 => Self::World(world),
            1 => {
                let position: Vector2<i32> = value(input)?;
                let chunk = world.level.loaded_chunks.get(&position);
                Self::Chunk(chunk.ok_or(Refusal::Unloaded)?.value().clone())
            }
            2 => {
                let position: BlockPos = value(input)?;
                if world.read_block_state_id(&position).is_err() {
                    return Err(Refusal::Unloaded);
                }
                if world.get_block_entity(&position).is_none() {
                    return Err(Refusal::Gone);
                }
                Self::Block(world, position)
            }
            3 => {
                let id = value(input)?;
                Self::Entity(world.get_entity_by_uuid(id).ok_or(Refusal::Gone)?)
            }
            _ => return Err(Refusal::Malformed),
        })
    }

    fn get(&self, owner: &str, name: &str) -> Option<NbtTag> {
        match self {
            Self::World(world) => world.get_custom_data(owner, name),
            Self::Chunk(chunk) => chunk.get_custom_data(owner, name),
            Self::Block(world, position) => {
                world.get_block_entity_custom_data(position, owner, name)
            }
            Self::Entity(entity) => entity.get_entity().get_custom_data(owner, name),
        }
    }

    fn set(&self, owner: &str, name: &str, tag: NbtTag) {
        match self {
            Self::World(world) => world.set_custom_data(owner, name, tag),
            Self::Chunk(chunk) => chunk.set_custom_data(owner, name, tag),
            Self::Block(world, position) => {
                world.set_block_entity_custom_data(position, owner, name, tag);
            }
            Self::Entity(entity) => entity.get_entity().set_custom_data(owner, name, tag),
        }
    }

    fn remove(&self, owner: &str, name: &str) {
        match self {
            Self::World(world) => world.remove_custom_data(owner, name),
            Self::Chunk(chunk) => chunk.remove_custom_data(owner, name),
            Self::Block(world, position) => {
                world.remove_block_entity_custom_data(position, owner, name);
            }
            Self::Entity(entity) => entity.get_entity().remove_custom_data(owner, name),
        }
    }
}

/// Reads or writes data of a mod. `version` gives the version of a name, and nothing if the mod
/// did not declare it or if the new data does not fit.
pub fn call(
    server: &Server,
    mod_id: &str,
    version: impl Fn(&str, Option<&[u8]>) -> Option<i32>,
    operation: u32,
    request: &[u8],
) -> Result<Vec<u8>, Refusal> {
    let mut input = Input(request);
    let place = Place::read(server, &mut input)?;
    let name: String = value(&mut input)?;
    // A plugin can have the same name as the mod.
    let owner = format!("mod:{mod_id}");
    let known = version(&name, None).ok_or(Refusal::Malformed)?;
    let old = place.get(&owner, &name).as_ref().and_then(open);
    // An older version of the mod does not know what this means.
    if old.as_ref().is_some_and(|(version, _)| *version > known) {
        return Err(Refusal::Busy);
    }
    let mut out = Vec::new();
    if operation == READ {
        super::operations::finish(&input)?;
        out.push(u8::from(old.is_some()));
        if let Some((version, data)) = old {
            Value::write(&version, &mut out);
            out.extend(data);
        }
        return Ok(out);
    }
    if !value::<bool>(&mut input)? {
        super::operations::finish(&input)?;
        place.remove(&owner, &name);
        return Ok(out);
    }
    let data = input.0;
    if data.len() > MAX_DATA {
        return Err(Refusal::Limit);
    }
    let version = version(&name, Some(data)).ok_or(Refusal::Malformed)?;
    let mut tag = NbtCompound::new();
    tag.put_int("version", version);
    tag.put(
        "data",
        NbtTag::ByteArray(data.iter().map(|byte| byte.cast_signed()).collect()),
    );
    place.set(&owner, &name, NbtTag::Compound(tag));
    Ok(out)
}

fn open(tag: &NbtTag) -> Option<(i32, Vec<u8>)> {
    let tag = tag.extract_compound()?;
    let data = tag.get_byte_array("data")?.iter();
    let data = data.map(|byte| byte.cast_unsigned()).collect();
    Some((tag.get_int("version")?, data))
}

#[cfg(test)]
mod tests {
    use super::{READ, Refusal, Value, WRITE, call};
    use crate::test_support::TestServer;
    use pumpkin_data::{dimension::Dimension, entity::EntityType};
    use pumpkin_nbt::compound::NbtCompound;
    use pumpkin_util::math::vector3::Vector3;
    use uuid::Uuid;

    #[tokio::test]
    async fn data_is_saved_and_an_old_version_is_told() {
        let server = TestServer::new();
        let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
        let id = Uuid::new_v4();
        let place = Vector3::new(1.0, 64.0, 1.0);
        let cow = crate::entity::r#type::from_type(&EntityType::COW, place, &world, id);
        assert!(world.add_entity_silent(cow.clone()));
        let ask = |known: i32, operation, rest: &[u8]| {
            let mut request = vec![3];
            Value::write(&"minecraft:overworld".to_owned(), &mut request);
            Value::write(&id, &mut request);
            Value::write(&"milk".to_owned(), &mut request);
            request.extend(rest);
            let version = |name: &str, data: Option<&[u8]>| {
                (name == "milk" && data != Some(&[9])).then_some(known)
            };
            call(&server, "kit", version, operation, &request)
        };
        assert_eq!(ask(1, READ, &[]), Ok(vec![0]));
        assert_eq!(ask(1, WRITE, &[1, 9]), Err(Refusal::Malformed));
        assert_eq!(ask(1, WRITE, &[1, 5]), Ok(Vec::new()));

        let mut saved = NbtCompound::new();
        cow.get_entity().write_nbt(&mut saved);
        ask(1, WRITE, &[0]).unwrap();
        assert_eq!(ask(1, READ, &[]), Ok(vec![0]));
        cow.get_entity().read_nbt_non_mut(&saved);
        // The mod is newer now and can convert it. After that, the old mod can not use it.
        assert_eq!(ask(2, READ, &[]), Ok(vec![1, 0, 0, 0, 1, 5]));
        ask(2, WRITE, &[1, 6]).unwrap();
        assert_eq!(ask(2, READ, &[]), Ok(vec![1, 0, 0, 0, 2, 6]));
        assert_eq!(ask(1, READ, &[]), Err(Refusal::Busy));
        assert_eq!(ask(1, WRITE, &[1, 5]), Err(Refusal::Busy));
    }
}
