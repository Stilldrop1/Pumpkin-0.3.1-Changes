use crate::block::blocks::plant::eyeblossom::EyeblossomBlock;
use crate::block::registry::BlockActionResult;
use crate::block::{
    BlockBehaviour, NormalUseArgs, PathComputationType, RandomTickArgs, UseWithItemArgs,
};
use pumpkin_data::flower_pot_transformations::get_potted_item;
use pumpkin_data::game_event::GameEvent;
use pumpkin_data::item::Item;
use pumpkin_data::item_stack::ItemStack;
use pumpkin_data::sound::{Sound, SoundCategory};
use pumpkin_data::{Block, BlockId, BlockState};
use pumpkin_data::{data_maps, tag::RegistryKey};
use pumpkin_macros::pumpkin_block_from_tag;
use pumpkin_world::world::BlockFlags;

#[pumpkin_block_from_tag("minecraft:flower_pots")]
pub struct FlowerPotBlock;

/// Which potted block belongs to an item, by name.
const POTTED_PLANTS: &str = "pumpkin:potted_plants";

fn potted_by_packs(item: &Item) -> Option<BlockId> {
    let own = data_maps::value(RegistryKey::Item, POTTED_PLANTS, item.id)?;
    Block::from_name(own.as_str()?).map(|block| block.id)
}

fn get_plant_item_from_potted_block(block: &Block) -> Option<&'static Item> {
    let own = data_maps::with(RegistryKey::Item, POTTED_PLANTS, |values| {
        let mut values = values.iter();
        let own = values.find(|(_, (_, potted))| {
            let potted = potted.as_str().and_then(Block::from_name);
            potted.is_some_and(|potted| potted.id == block.id)
        });
        own.and_then(|(item, _)| Item::from_id(*item))
    });
    if let Some(own) = own.flatten() {
        return Some(own);
    }
    let suffix = block.name.strip_prefix("potted_")?;
    let item_key = match suffix {
        "azalea_bush" => "azalea",
        "flowering_azalea_bush" => "flowering_azalea",
        other => other,
    };
    Item::from_registry_key(item_key)
}

impl BlockBehaviour for FlowerPotBlock {
    fn use_with_item(&self, args: UseWithItemArgs<'_>) -> BlockActionResult {
        let item = args.item_stack.item;
        let potted_block_id = potted_by_packs(item).unwrap_or_else(|| get_potted_item(item.id));
        if potted_block_id == BlockId::AIR {
            return BlockActionResult::PassToDefaultBlockAction;
        }

        if !args.block.eq(&Block::FLOWER_POT) {
            return BlockActionResult::Consume;
        }

        args.world.set_block_state(
            args.position,
            Block::from_id(potted_block_id).default_state.id,
            BlockFlags::NOTIFY_ALL,
        );
        args.world.emit_game_event(
            GameEvent::BlockChange.name(),
            args.position.to_centered_f64(),
        );
        args.player.increment_stat(
            pumpkin_data::statistic::StatisticCategory::Custom,
            pumpkin_data::statistic::CustomStatistic::PotFlower as i32,
            1,
        );
        args.item_stack
            .decrement_unless_creative(args.player.gamemode.load(), 1);
        BlockActionResult::Success
    }

    fn normal_use(&self, args: NormalUseArgs<'_>) -> BlockActionResult {
        if args.block.eq(&Block::FLOWER_POT) {
            return BlockActionResult::Consume;
        }

        if let Some(plant_item) = get_plant_item_from_potted_block(args.block) {
            let mut stack = ItemStack::new(1, plant_item);
            args.player.inventory.insert_stack_anywhere(&mut stack);
            args.player.sync_inventory_to_client();
            if !stack.is_empty() {
                args.player.drop_item(stack);
            }
        }

        args.world.set_block_state(
            args.position,
            Block::FLOWER_POT.default_state.id,
            BlockFlags::NOTIFY_ALL,
        );
        args.world.emit_game_event(
            GameEvent::BlockChange.name(),
            args.position.to_centered_f64(),
        );
        BlockActionResult::Success
    }

    fn random_tick(&self, args: RandomTickArgs<'_>) {
        let is_open_potted = args.block.eq(&Block::POTTED_OPEN_EYEBLOSSOM);
        let is_closed_potted = args.block.eq(&Block::POTTED_CLOSED_EYEBLOSSOM);
        if !is_open_potted && !is_closed_potted {
            return;
        }

        let is_open = is_open_potted;
        let should_be_open = args.world.eyeblossom_open(args.position).unwrap_or(is_open);

        if is_open != should_be_open {
            let (next_block, sound) = if should_be_open {
                (
                    &Block::POTTED_OPEN_EYEBLOSSOM,
                    Sound::BlockEyeblossomOpenLong,
                )
            } else {
                (
                    &Block::POTTED_CLOSED_EYEBLOSSOM,
                    Sound::BlockEyeblossomCloseLong,
                )
            };
            args.world.set_block_state(
                args.position,
                next_block.default_state.id,
                BlockFlags::NOTIFY_ALL,
            );
            EyeblossomBlock::spawn_transform_particle(args.world, args.position, should_be_open);
            args.world.play_sound_fine(
                sound,
                SoundCategory::Blocks,
                &args.position.to_centered_f64(),
                1.0,
                1.0,
            );
        }
    }

    fn is_pathfindable(&self, _state: &BlockState, _computation_type: PathComputationType) -> bool {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn packs_choose_what_fits_into_a_pot() -> Result<(), Box<dyn std::error::Error>> {
        use crate::entity::ai::test_support::{load_pack, server};
        use pumpkin_data::dimension::Dimension;
        let folder = tempfile::tempdir()?;
        let server = server(&folder).await?;
        let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
        let values = serde_json::json!({ "values": { "stick": "potted_dead_bush" } });
        load_pack(
            &server,
            &[("pumpkin/data_maps/item/potted_plants.json", values)],
        )?;
        assert!(world.server.upgrade().is_some());
        let potted = &Block::POTTED_DEAD_BUSH;
        assert_eq!(potted_by_packs(&Item::STICK), Some(potted.id));
        assert_eq!(get_plant_item_from_potted_block(potted), Some(&Item::STICK));
        assert_eq!(potted_by_packs(&Item::DIAMOND), None);
        server.shutdown().await;
        Ok(())
    }
}
