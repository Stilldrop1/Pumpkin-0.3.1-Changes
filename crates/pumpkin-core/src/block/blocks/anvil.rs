use crate::block::blocks::falling::FallingBlock;
use crate::block::registry::BlockActionResult;
use crate::block::{
    BlockBehaviour, GetScreenHandlerFactoryArgs, GetStateForNeighborUpdateArgs, NormalUseArgs,
    OnPlaceArgs, OnScheduledTickArgs, PathComputationType, PlacedArgs,
};

use pumpkin_data::block_properties::WallTorchLikeProperties;
use pumpkin_data::translation;
use pumpkin_data::{Block, BlockState, BlockStateId};
use pumpkin_inventory::SimpleInventory;
use pumpkin_inventory::anvil::AnvilScreenHandler;
use pumpkin_inventory::player::player_inventory::PlayerInventory;
use pumpkin_inventory::screen_handler::{
    InventoryPlayer, ScreenHandlerFactory, SharedScreenHandler,
};
use pumpkin_macros::pumpkin_block_from_tag;
use pumpkin_util::text::TextComponent;
use std::sync::Arc;
use std::sync::Mutex;

#[pumpkin_block_from_tag("minecraft:anvil")]
pub struct AnvilBlock;

impl AnvilBlock {
    #[must_use]
    pub fn damage(state_id: BlockStateId) -> Option<BlockStateId> {
        let block = Block::from_state_id(state_id);
        let next_block = if block == &Block::ANVIL {
            &Block::CHIPPED_ANVIL
        } else if block == &Block::CHIPPED_ANVIL {
            &Block::DAMAGED_ANVIL
        } else {
            return None;
        };
        let props = WallTorchLikeProperties::from_state_id(state_id);
        Some(props.to_state_id(next_block))
    }
}

impl BlockBehaviour for AnvilBlock {
    fn normal_use(&self, args: NormalUseArgs<'_>) -> BlockActionResult {
        if let Some(factory) = self.get_screen_handler_factory(GetScreenHandlerFactoryArgs {
            server: args.server,
            world: args.world,
            block: args.block,
            position: args.position,
            player: args.player,
        }) {
            args.player.increment_stat(
                pumpkin_data::statistic::StatisticCategory::Custom,
                pumpkin_data::statistic::CustomStatistic::InteractWithAnvil as i32,
                1,
            );
            args.player
                .open_handled_screen(factory.as_ref(), Some(*args.position));
        }

        BlockActionResult::Success
    }

    fn get_screen_handler_factory(
        &self,
        _args: GetScreenHandlerFactoryArgs<'_>,
    ) -> Option<Box<dyn ScreenHandlerFactory>> {
        Some(Box::new(AnvilScreenFactory))
    }

    fn placed(&self, args: PlacedArgs<'_>) {
        FallingBlock::placed(&FallingBlock, args);
    }

    fn on_place(&self, args: OnPlaceArgs<'_>) -> BlockStateId {
        let dir = args
            .player
            .living_entity
            .entity
            .get_horizontal_facing()
            .rotate_clockwise();

        let mut props = WallTorchLikeProperties::default(args.block);

        props.facing = dir;
        props.to_state_id(args.block)
    }

    fn on_scheduled_tick(&self, args: OnScheduledTickArgs<'_>) {
        FallingBlock::on_scheduled_tick(&FallingBlock, args);
    }

    fn get_state_for_neighbor_update(
        &self,
        args: GetStateForNeighborUpdateArgs<'_>,
    ) -> BlockStateId {
        FallingBlock::get_state_for_neighbor_update(&FallingBlock, args)
    }

    fn is_pathfindable(&self, _state: &BlockState, _computation_type: PathComputationType) -> bool {
        false
    }
}

struct AnvilScreenFactory;

impl ScreenHandlerFactory for AnvilScreenFactory {
    fn create_screen_handler(
        &self,
        sync_id: u8,
        player_inventory: &Arc<PlayerInventory>,
        player: &dyn InventoryPlayer,
    ) -> Option<SharedScreenHandler> {
        let inventory = Arc::new(SimpleInventory::new(3));
        let handler = AnvilScreenHandler::new(sync_id, player_inventory, inventory)
            .with_item_tags(player.item_tags());
        let concrete_arc = Arc::new(Mutex::new(handler));

        Some(concrete_arc as SharedScreenHandler)
    }

    fn get_display_name(&self) -> TextComponent {
        pumpkin_macros::translate_cross!(
            translation::java::CONTAINER_REPAIR,
            translation::bedrock::CONTAINER_REPAIR
        )
    }
}

#[cfg(test)]
mod tests {
    use pumpkin_data::{
        data_component_impl::DamageImpl, dimension::Dimension, item::Item, item_stack::ItemStack,
    };

    use super::*;
    use crate::entity::ai::test_support::{java_sound_recipient, load_tag_pack, server};

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn data_pack_materials_repair_items() -> Result<(), Box<dyn std::error::Error>> {
        let folder = tempfile::tempdir()?;
        let server = server(&folder).await?;
        let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
        let (player, _peer) = java_sound_recipient(&server, &world, "Smith")?;
        let repaired = || -> Result<bool, &'static str> {
            let handler = AnvilScreenFactory
                .create_screen_handler(1, player.inventory(), player.as_ref())
                .ok_or("no anvil screen")?;
            let mut handler = handler
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let anvil = handler
                .as_any_mut()
                .downcast_mut::<AnvilScreenHandler>()
                .ok_or("not an anvil")?;
            let mut pickaxe = ItemStack::new(1, &Item::IRON_PICKAXE);
            pickaxe.set_data_component(DamageImpl { damage: 200 });
            anvil.inventory.set_stack(0, pickaxe);
            anvil.inventory.set_stack(1, ItemStack::new(1, &Item::DIRT));
            anvil.create_result(false);
            Ok(!anvil.inventory.get_stack(2).is_empty())
        };
        assert!(!repaired()?);

        load_tag_pack(&server, "item/iron_tool_materials", &["minecraft:dirt"])?;
        assert!(repaired()?);

        server.shutdown().await;
        Ok(())
    }
}
