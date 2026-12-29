use std::any::Any;
use std::sync::Arc;

use crate::block::registry::BlockActionResult;
use crate::entity::player::Player;
use crate::item::{ItemBehaviour, ItemMetadata};
use crate::server::Server;
use crate::world::World;
use pumpkin_data::block_properties::{
    BlockProperties, HorizontalFacing, LadderLikeProperties, WaterLikeProperties,
};
use pumpkin_data::game_event::GameEvent;
use pumpkin_data::item::Item;
use pumpkin_data::item_stack::ItemStack;
use pumpkin_data::tag::{self, Taggable};
use pumpkin_data::world::WorldEvent;
use pumpkin_data::{Block, BlockDirection, BlockId, BlockState, BlockStateId};
use pumpkin_util::gamemode::GameMode;
use pumpkin_util::math::position::BlockPos;
use pumpkin_util::math::vector3::Vector3;
use pumpkin_world::world::BlockFlags;
use rand::{RngExt, seq::IndexedRandom};

pub struct BoneMealItem;

fn is_full_water_source(block: &Block, state: &BlockState) -> bool {
    block == &Block::WATER && WaterLikeProperties::from_state_id(state.id).level == 0
}

fn pick_random_tagged_block(
    tag: &'static tag::Tag,
    rng: &mut impl RngExt,
) -> Option<&'static Block> {
    let blocks = pumpkin_data::pack_tags::current(tag).1;
    let block = blocks.choose(rng).and_then(|id| BlockId::new(*id));
    block.map(BlockId::to_block)
}

fn pick_coral_growth(
    attempt: usize,
    clicked_face: Option<BlockDirection>,
    rng: &mut impl RngExt,
) -> Option<(&'static Block, BlockStateId)> {
    if attempt == 0
        && let Some(face) = clicked_face
        && let Some(horizontal) = face.to_horizontal_facing()
        && let Some(wall_coral) = pick_random_tagged_block(&tag::Block::MINECRAFT_WALL_CORALS, rng)
    {
        let mut state_id = wall_coral.default_state.id;
        if LadderLikeProperties::handles_block_id(wall_coral.id) {
            let mut props = LadderLikeProperties::from_state_id(state_id);
            props.facing = horizontal;
            props.waterlogged = true;
            state_id = props.to_state_id(wall_coral);
        }
        return Some((wall_coral, state_id));
    }

    if rng.random_range(0..4u8) == 0
        && let Some(underwater) =
            pick_random_tagged_block(&tag::Block::MINECRAFT_UNDERWATER_BONEMEALS, rng)
    {
        let state_id = underwater
            .set_waterlogged(underwater.default_state.id, true)
            .unwrap_or(underwater.default_state.id);
        return Some((underwater, state_id));
    }
    None
}

impl BoneMealItem {
    pub fn grow_crop(stack: &mut ItemStack, world: &Arc<World>, pos: &BlockPos) -> bool {
        let (block, state) = world.get_block_and_state(pos);
        if world.block_registry.bone_meal(block, world, pos, state.id) {
            stack.decrement(1);
            if stack.item_count == 0 {
                stack.clear();
            }
            true
        } else {
            false
        }
    }

    pub fn grow_water_plant(
        stack: &mut ItemStack,
        world: &Arc<World>,
        pos: &BlockPos,
        clicked_face: Option<BlockDirection>,
    ) -> bool {
        let (initial_block, initial_state) = world.get_block_and_state(pos);
        if !is_full_water_source(initial_block, initial_state) {
            return false;
        }

        let server = world.server.upgrade();
        let mut rng = rand::rng();
        let horizontal_facings = [
            HorizontalFacing::North,
            HorizontalFacing::East,
            HorizontalFacing::South,
            HorizontalFacing::West,
        ];

        'attempts: for j in 0..128 {
            let mut test_pos = *pos;
            let mut block_to_grow: &'static Block = &Block::SEAGRASS;
            let mut state_id_to_grow = block_to_grow.default_state.id;

            for _ in 0..(j / 16) {
                let dx = rng.random_range(0..3i32) - 1;
                let dy = (rng.random_range(0..3i32) - 1) * rng.random_range(0..3i32) / 2;
                let dz = rng.random_range(0..3i32) - 1;
                test_pos = BlockPos::new(test_pos.0.x + dx, test_pos.0.y + dy, test_pos.0.z + dz);
                if world.get_block_state(&test_pos).is_full_cube() {
                    continue 'attempts;
                }
            }

            let biome = world.get_biome(&test_pos);
            if biome.has_tag(&tag::WorldgenBiome::MINECRAFT_PRODUCES_CORALS_FROM_BONEMEAL)
                && let Some((coral_block, coral_state_id)) =
                    pick_coral_growth(j, clicked_face, &mut rng)
            {
                block_to_grow = coral_block;
                state_id_to_grow = coral_state_id;
            }

            if block_to_grow.has_tag(&tag::Block::MINECRAFT_WALL_CORALS)
                && LadderLikeProperties::handles_block_id(block_to_grow.id)
            {
                for _ in 0..4 {
                    let state_obj = BlockState::from_id(state_id_to_grow);
                    if world.block_registry.can_place_at(
                        server.as_deref(),
                        Some(world.as_ref()),
                        world.as_ref(),
                        None,
                        block_to_grow,
                        state_obj,
                        &test_pos,
                        None,
                        None,
                    ) {
                        break;
                    }
                    let mut props = LadderLikeProperties::from_state_id(state_id_to_grow);
                    props.facing = horizontal_facings[rng.random_range(0..4)];
                    state_id_to_grow = props.to_state_id(block_to_grow);
                }
            }

            let state_obj = BlockState::from_id(state_id_to_grow);
            if !world.block_registry.can_place_at(
                server.as_deref(),
                Some(world.as_ref()),
                world.as_ref(),
                None,
                block_to_grow,
                state_obj,
                &test_pos,
                None,
                None,
            ) {
                continue;
            }

            let (test_block, test_state) = world.get_block_and_state(&test_pos);
            if is_full_water_source(test_block, test_state) {
                world.set_block_state(&test_pos, state_id_to_grow, BlockFlags::NOTIFY_ALL);
            } else if test_block == &Block::SEAGRASS && rng.random_range(0..10u8) == 0 {
                let _ = world
                    .block_registry
                    .bone_meal(test_block, world, &test_pos, test_state.id);
            }
        }

        stack.decrement(1);
        if stack.item_count == 0 {
            stack.clear();
        }
        true
    }
}

impl ItemMetadata for BoneMealItem {
    fn ids() -> Box<[u16]> {
        Box::new([Item::BONE_MEAL.id])
    }
}

impl ItemBehaviour for BoneMealItem {
    fn use_on_block(
        &self,
        item: &mut ItemStack,
        player: &Player,
        location: BlockPos,
        face: BlockDirection,
        _cursor_pos: Vector3<f32>,
        _block: &Block,
        _server: &Server,
    ) -> BlockActionResult {
        let world = player.world();
        let original = (player.gamemode.load() == GameMode::Creative).then(|| item.clone());
        if Self::grow_crop(item, &world, &location) {
            player
                .living_entity
                .cause_use_vibration(item, GameEvent::ItemInteractFinish);
            if let Some(original) = original {
                *item = original;
            }
            world.sync_world_event(WorldEvent::ParticlesAndSoundPlantGrowth, location, 15);
            return BlockActionResult::SuccessServer;
        }

        let clicked_state = world.get_block_state(&location);
        let relative = location.offset(face.to_offset());
        if clicked_state.is_side_solid(face)
            && Self::grow_water_plant(item, &world, &relative, Some(face))
        {
            player
                .living_entity
                .cause_use_vibration(item, GameEvent::ItemInteractFinish);
            if let Some(original) = original {
                *item = original;
            }
            world.sync_world_event(WorldEvent::ParticlesAndSoundPlantGrowth, relative, 15);
            BlockActionResult::Success
        } else {
            BlockActionResult::Pass
        }
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        entity::{EntityBase, ai::test_support},
        test_support::TestServer,
    };
    use pumpkin_data::dimension::Dimension;
    use pumpkin_util::math::vector2::Vector2;
    use pumpkin_world::chunk::ChunkData;

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn sculk_sensor_only_hears_a_standing_player_with_bone_meal_left()
    -> Result<(), Box<dyn std::error::Error>> {
        let server = TestServer::new();
        let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
        for x in -1..=1 {
            for z in -1..=1 {
                world
                    .level
                    .loaded_chunks
                    .insert(Vector2::new(x, z), ChunkData::empty_sync(x, z));
            }
        }
        let (player, _peer) = test_support::java_sound_recipient(&server, &world, "Farmer")?;
        player.get_entity().set_pos(Vector3::new(8.5, 64.0, 10.5));
        let sensor = BlockPos::new(8, 64, 12);
        let plant = BlockPos::new(8, 64, 8);
        let floor = BlockPos::new(4, 64, 8);

        for (target, clicked, grown) in [
            (plant, &Block::WHEAT, None),
            (floor, &Block::STONE, Some(&Block::WATER)),
        ] {
            for (sneaking, count, heard) in [(true, 2, false), (false, 1, false), (false, 2, true)]
            {
                world.set_block_state(&target, clicked.default_state.id, BlockFlags::empty());
                if let Some(water) = grown {
                    world.set_block_state(
                        &target.up(),
                        water.default_state.id,
                        BlockFlags::empty(),
                    );
                }
                for block in [&Block::AIR, &Block::SCULK_SENSOR] {
                    world.set_block_state(&sensor, block.default_state.id, BlockFlags::NOTIFY_ALL);
                }
                player.get_entity().set_sneaking(sneaking);
                let mut stack = ItemStack::new(count, &Item::BONE_MEAL);
                let result = BoneMealItem.use_on_block(
                    &mut stack,
                    &player,
                    target,
                    BlockDirection::Up,
                    Vector3::new(0.5, 1.0, 0.5),
                    clicked,
                    &server,
                );
                assert!(result.consumes_action());
                assert_eq!(stack.item_count, count - 1);
                let saved = world
                    .get_block_entity_nbt(&sensor)
                    .ok_or("missing sensor")?;
                let event = saved
                    .get_compound("listener")
                    .and_then(|listener| listener.get_compound("selector"))
                    .and_then(|selector| selector.get_compound("event"))
                    .and_then(|event| event.get_string("game_event"));
                assert_eq!(
                    event,
                    heard.then_some("minecraft:item_interact_finish"),
                    "{} sneaking={sneaking} count={count}",
                    clicked.name
                );
            }
        }
        Ok(())
    }
}
