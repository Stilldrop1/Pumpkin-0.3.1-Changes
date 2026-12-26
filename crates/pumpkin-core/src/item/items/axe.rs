use crate::block::registry::BlockActionResult;
use crate::entity::player::Player;
use crate::item::{ItemBehaviour, ItemMetadata};
use crate::server::Server;
use pumpkin_data::block_properties::{
    ChestLikeProperties, ChestType, DoubleBlockHalf, OakDoorLikeProperties,
};
use pumpkin_data::block_transformer::{BlockTransformer, TransformResult};
use pumpkin_data::data_component_impl::BlockTransformerImpl;
use pumpkin_data::game_event::GameEvent;
use pumpkin_data::item_stack::ItemStack;
use pumpkin_data::sound::SoundCategory;
use pumpkin_data::tag::Taggable;
use pumpkin_data::weathering::{get_previous_weathering, get_unwaxed};
use pumpkin_data::{Block, BlockDirection, BlockStateId, block_transformer, tag};
use pumpkin_util::GameMode;
use pumpkin_util::math::position::BlockPos;
use pumpkin_util::math::vector3::Vector3;
use pumpkin_world::world::BlockFlags;

pub struct AxeItem;

impl ItemMetadata for AxeItem {
    fn ids() -> Box<[u16]> {
        tag::Item::MINECRAFT_AXES.1.into()
    }
}

impl ItemBehaviour for AxeItem {
    fn use_on_block(
        &self,
        item: &mut ItemStack,
        player: &Player,
        location: BlockPos,
        face: BlockDirection,
        _cursor_pos: Vector3<f32>,
        block: &Block,
        _server: &Server,
    ) -> BlockActionResult {
        let Some(transformer) = item
            .get_data_component::<BlockTransformerImpl>()
            .and_then(BlockTransformerImpl::get_transformer)
        else {
            return BlockActionResult::Pass;
        };

        let world = player.world();
        let get_block = |dx: i8, dy: i8, dz: i8| {
            let check_pos = BlockPos(location.0 + Vector3::new(dx as i32, dy as i32, dz as i32));
            world.get_block(&check_pos)
        };

        let current_state_id = world.get_block_state_id(&location);

        if let Some(result) = transform(transformer, block, current_state_id, face, &get_block) {
            if let Some(sound) = result.entry.sound {
                world.play_block_sound_expect(player, sound, SoundCategory::Blocks, location);
            }
            if let Some(particle) = result.entry.particle {
                world.sync_world_event_from(Some(player), particle, location, 0);
            }

            if block.has_tag(&tag::Block::MINECRAFT_DOORS) {
                let door_props = OakDoorLikeProperties::from_state_id(current_state_id);
                let other_half_pos = match door_props.half {
                    DoubleBlockHalf::Lower => location.up(),
                    DoubleBlockHalf::Upper => location.down(),
                };
                let (other_block, other_state_id) = world.get_block_and_state_id(&other_half_pos);
                if other_block == block {
                    let other_new_state_id = result
                        .target_block
                        .with_properties_of(other_block, other_state_id);
                    world.set_block_state(
                        &other_half_pos,
                        other_new_state_id,
                        BlockFlags::NOTIFY_LISTENERS | BlockFlags::FORCE_STATE,
                    );
                }
            } else if block.has_tag(&tag::Block::MINECRAFT_COPPER_CHESTS) {
                let chest_props = ChestLikeProperties::from_state_id(current_state_id);
                if chest_props.r#type != ChestType::Single {
                    let neighbor_dir = match chest_props.r#type {
                        ChestType::Left => chest_props.facing.rotate_clockwise(),
                        ChestType::Right => chest_props.facing.rotate_counter_clockwise(),
                        ChestType::Single => chest_props.facing,
                    };
                    let neighbor_pos = location.offset(neighbor_dir.to_offset());
                    let (neighbor_block, neighbor_state_id) =
                        world.get_block_and_state_id(&neighbor_pos);
                    if neighbor_block == block {
                        let neighbor_new_state_id = result
                            .target_block
                            .with_properties_of(neighbor_block, neighbor_state_id);
                        world.set_block_state(
                            &neighbor_pos,
                            neighbor_new_state_id,
                            BlockFlags::NOTIFY_LISTENERS,
                        );
                        if let Some(particle) = result.entry.particle {
                            world.sync_world_event_from(Some(player), particle, neighbor_pos, 0);
                        }
                    }
                }
            }

            world.set_block_state(&location, result.new_state_id, BlockFlags::NOTIFY_ALL);
            world.emit_game_event(GameEvent::BlockChange.name(), location.to_f64());

            if player.gamemode.load() != GameMode::Creative {
                let _ = item.damage_item(i32::from(result.entry.item_damage_per_use));
            }
            return BlockActionResult::Success;
        }
        BlockActionResult::Pass
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

/// What the tool makes of a block. Packs can change how copper is scraped and loses its wax.
fn transform(
    transformer: &BlockTransformer,
    block: &Block,
    state: BlockStateId,
    face: BlockDirection,
    get_block: &impl Fn(i8, i8, i8) -> &'static Block,
) -> Option<TransformResult> {
    let scraped = get_previous_weathering(block.id);
    let unwaxed = get_unwaxed(block.id);
    let (target, example) = if scraped != block_transformer::get_previous_weathering(block.id) {
        (scraped?, &Block::EXPOSED_COPPER)
    } else if unwaxed != block_transformer::get_unwaxed(block.id) {
        (unwaxed?, &Block::WAXED_COPPER_BLOCK)
    } else {
        return transformer.transform(block, state, face, get_block);
    };
    let example_state = example.default_state.id;
    let result = transformer.transform(example, example_state, face, &|_, _, _| example)?;
    let target_block = target.to_block();
    Some(TransformResult {
        new_state_id: target_block.with_properties_of(block, state),
        target_block,
        ..result
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entity::ai::test_support::{load_pack, server};
    use pumpkin_data::block_transformer::AXE;
    use pumpkin_data::weathering::{get_first_weathering, get_next_weathering, get_waxed};
    use serde_json::json;

    #[tokio::test]
    async fn packs_change_how_blocks_age_and_get_wax() -> Result<(), Box<dyn std::error::Error>> {
        let folder = tempfile::tempdir()?;
        let server = server(&folder).await?;
        let load = |ages: serde_json::Value, wax: serde_json::Value| {
            let ages = json!({ "values": ages });
            let wax = json!({ "values": wax });
            let map = "pumpkin/data_maps/block";
            let files = [
                (&*format!("{map}/oxidizables.json"), ages),
                (&*format!("{map}/waxables.json"), wax),
            ];
            load_pack(&server, &files)
        };
        let axe = |block: &'static Block| {
            let state = block.default_state.id;
            let face = BlockDirection::Up;
            transform(&AXE, block, state, face, &|_, _, _| block).map(|result| result.target_block)
        };
        let (bricks, mossy) = (&Block::MUD_BRICKS, &Block::PACKED_MUD);
        assert_eq!(axe(mossy), None);
        load(
            json!({"mud_bricks": "minecraft:packed_mud", "packed_mud": "mud_bricks"}),
            json!({"mud_bricks": "mud"}),
        )?;
        assert_eq!(get_next_weathering(bricks.id), Some(mossy.id));
        assert_eq!(axe(mossy), Some(bricks));
        assert_eq!(axe(&Block::MUD), Some(bricks));
        assert_eq!(axe(&Block::OAK_LOG), Some(&Block::STRIPPED_OAK_LOG));
        assert_eq!(axe(&Block::EXPOSED_COPPER), Some(&Block::COPPER_BLOCK));
        // A circle has no first block.
        assert_eq!(get_first_weathering(bricks.id), None);

        load(json!({"mud_bricks": "clay"}), json!({"mud_bricks": null}))?;
        assert_eq!(axe(mossy), None);
        assert_eq!(axe(&Block::CLAY), Some(bricks));
        assert_eq!(get_first_weathering(Block::CLAY.id), Some((bricks.id, 1)));
        assert_eq!(get_waxed(bricks.id), None);
        assert_eq!(axe(&Block::MUD), None);
        server.shutdown().await;
        Ok(())
    }
}
