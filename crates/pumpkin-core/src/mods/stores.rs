//! How mods ask what things hold, and how they move it.
use super::fields::{Input, Value};
use super::operations::{
    CHANGE_ENTITIES, CHANGE_PLAYERS, CHANGE_WORLD, Refusal, finish, value, world,
};
use crate::entity::EntityBase;
use crate::server::Server;
use crate::stores::moves::{Found, Goods, Holders, Spot, Step};
use crate::world::World;
use pumpkin_data::{BlockDirection, item_stack::ItemStack};
use pumpkin_util::math::position::BlockPos;
use std::sync::Arc;

/// The most holders and the most steps of a request.
const MAX_LIST: u32 = 256;

/// The kind, the world, the position or the id, and the number of the side or 6. Kind 0 is a
/// block and 1 an entity. Kind 2 is an item: the place of an earlier holder in the list, a store
/// if it matters, and the slot in it. `allowed` gets the permission that it needs to change the thing.
fn read_holders(
    server: &Server,
    input: &mut Input<'_>,
    allowed: impl Fn(&World, Option<BlockPos>, &'static str) -> bool,
) -> Result<Holders, Refusal> {
    let count: u32 = value(input)?;
    if count > MAX_LIST {
        return Err(Refusal::Limit);
    }
    let mut holders = Holders::default();
    for _ in 0..count {
        let kind: u8 = value(input)?;
        if kind == 2 {
            let holder: u32 = value(input)?;
            let store: Option<String> = value(input)?;
            let slot: u32 = value(input)?;
            let added = holders.add_item(holder as usize, store.as_deref(), slot as usize);
            added.ok_or(Refusal::Gone)?;
            continue;
        }
        let world: Arc<World> = world(server, input)?;
        if kind == 0 {
            let position: BlockPos = value(input)?;
            if world.read_block_state_id(&position).is_err() {
                return Err(Refusal::Unloaded);
            }
            if !allowed(&world, Some(position), CHANGE_WORLD) {
                return Err(Refusal::Denied);
            }
            holders.add_block(&world, position, read_side(input)?);
        } else if kind == 1 {
            let entity = world.get_entity_by_uuid(value(input)?);
            let entity: Arc<dyn EntityBase> = entity.ok_or(Refusal::Gone)?;
            let player = entity.get_player().is_some();
            let permission = if player {
                CHANGE_PLAYERS
            } else {
                CHANGE_ENTITIES
            };
            if !allowed(&world, None, permission) {
                return Err(Refusal::Denied);
            }
            holders.add_entity(&world, &entity, read_side(input)?);
        } else {
            return Err(Refusal::Malformed);
        }
    }
    Ok(holders)
}

fn read_side(input: &mut Input<'_>) -> Result<Option<BlockDirection>, Refusal> {
    match value(input)? {
        6 => Ok(None),
        side => BlockDirection::from_index(side)
            .map(Some)
            .ok_or(Refusal::Malformed),
    }
}

/// Lists for each holder its stores with their names. They have the number 0 and the stacks, or
/// 1, the unit, the capacity, the content and the amount.
pub(super) fn read(
    server: &Server,
    input: &mut Input<'_>,
    out: &mut Vec<u8>,
) -> Result<(), Refusal> {
    let holders = read_holders(server, input, |_, _, _| true)?;
    finish(input)?;
    Value::write(&(holders.len() as u32), out);
    for holder in 0..holders.len() {
        let found = holders.read(holder);
        Value::write(&(found.len() as u32), out);
        for (name, found) in found {
            Value::write(&name, out);
            match found {
                Found::Items(stacks) => {
                    out.push(0);
                    Value::write(&stacks, out);
                }
                Found::Amount {
                    unit,
                    capacity,
                    now,
                } => {
                    out.push(1);
                    Value::write(&(unit, capacity), out);
                    Value::write(&(now.content, now.amount), out);
                }
            }
        }
    }
    Ok(())
}

/// The holders, the steps, and whether to really do it. The answer is what each step moved, or
/// nothing if one of them could not be done. A mod needs no permission for its own blocks.
pub(super) fn run(
    server: &Server,
    mod_id: &str,
    allowed: impl Fn(&str) -> bool,
    request: &[u8],
) -> Result<Vec<u8>, Refusal> {
    let mut input = Input(request);
    let mut holders = read_holders(server, &mut input, |world, position, permission| {
        let own = position.is_some_and(|position| {
            let owner = world.get_block(&position).name.split_once(':');
            owner.is_some_and(|(owner, _)| owner == mod_id)
        });
        own || allowed(permission)
    })?;
    let count: u32 = value(&mut input)?;
    if count > MAX_LIST {
        return Err(Refusal::Limit);
    }
    let steps = (0..count).map(|_| read_step(&mut input));
    let steps = steps.collect::<Result<Vec<_>, _>>()?;
    let really = value(&mut input)?;
    finish(&input)?;
    let mut out = Vec::new();
    Value::write(&holders.run(&steps, really), &mut out);
    Ok(out)
}

/// The place in the list of holders, the store and the slot in it, each if it matters.
fn read_spot(input: &mut Input<'_>) -> Result<Option<Spot>, Refusal> {
    if !value::<bool>(input)? {
        return Ok(None);
    }
    let holder: u32 = value(input)?;
    let store = value(input)?;
    let slot: Option<u32> = value(input)?;
    Ok(Some(Spot {
        holder: holder as usize,
        store,
        slot: slot.map(|slot| slot as usize),
    }))
}

/// From where, to where, the item or the unit and the content, how much, and whether less is no
/// use.
fn read_step(input: &mut Input<'_>) -> Result<Step, Refusal> {
    let from = read_spot(input)?;
    let to = read_spot(input)?;
    let goods = if value(input)? {
        let item: ItemStack = value(input)?;
        if item.is_empty() {
            return Err(Refusal::Malformed);
        }
        Goods::Item(item)
    } else {
        let unit = value(input)?;
        let content = value(input)?;
        Goods::Content { unit, content }
    };
    Ok(Step {
        from,
        to,
        goods,
        amount: value(input)?,
        exact: value(input)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::block::mod_block::tests::add_test_blocks;
    use crate::mods::operations;
    use crate::test_support::TestServer;
    use pumpkin_data::dimension::Dimension;
    use pumpkin_data::entity::EntityType;
    use pumpkin_data::{Block, item::Item};
    use pumpkin_world::chunk::ChunkData;
    use pumpkin_world::world::BlockFlags;
    use uuid::Uuid;

    #[tokio::test]
    async fn a_mod_needs_permission_for_what_others_hold() {
        add_test_blocks();
        let server = TestServer::new();
        let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
        let place = BlockPos::new(3, 70, 3);
        let chunk = ChunkData::empty_sync(0, 0);
        world
            .level
            .loaded_chunks
            .insert(place.chunk_position(), chunk);
        let press = Block::from_name("test:press").unwrap();
        world.set_block_state(&place, press.default_state.id, BlockFlags::FORCE_STATE);
        let id = Uuid::new_v4();
        let zombie =
            crate::entity::r#type::from_type(&EntityType::ZOMBIE, place.to_f64(), &world, id);
        assert!(world.add_entity_silent(zombie));

        let name = "minecraft:overworld".to_owned();
        let holders = |out: &mut Vec<u8>, entity: bool| {
            Value::write(&(1 + u32::from(entity)), out);
            Value::write(&(0u8, name.clone()), out);
            Value::write(&(place, 6u8), out);
            if entity {
                Value::write(&(1u8, name.clone()), out);
                Value::write(&(id, 6u8), out);
            }
        };
        let ask = |entity: bool, own: &str, really: bool| {
            let mut request = Vec::new();
            holders(&mut request, entity);
            Value::write(&1u32, &mut request);
            // Nothing before, and the last holder in the list.
            request.push(0);
            Value::write(&(true, u32::from(entity)), &mut request);
            Value::write(&(None::<String>, entity.then_some(1u32)), &mut request);
            Value::write(&(true, ItemStack::new(1, &Item::STICK)), &mut request);
            Value::write(&(1u64, true), &mut request);
            Value::write(&really, &mut request);
            operations::change(&server, own, |_| false, operations::MOVE, &request)
        };
        assert_eq!(ask(true, "test", true), Err(Refusal::Denied));
        assert_eq!(ask(false, "other", true), Err(Refusal::Denied));
        let mut one = vec![1];
        Value::write(&vec![1u64], &mut one);
        assert_eq!(ask(false, "test", true), Ok(one));

        let mut request = Vec::new();
        holders(&mut request, true);
        let found = operations::read(&server, operations::READ_STORES, &request).unwrap();
        let mut found = Input(&found);
        assert_eq!(<(u32, u32) as Value>::read(&mut found), Some((2, 5)));
        assert_eq!(
            <(String, u8) as Value>::read(&mut found),
            Some(("a_mold".to_owned(), 0))
        );
    }
}
