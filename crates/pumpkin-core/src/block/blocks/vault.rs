use pumpkin_data::BlockStateId;
use pumpkin_data::block_properties::VaultLikeProperties;
use pumpkin_macros::pumpkin_block;

use crate::block::entities::vault::VaultBlockEntity;
use crate::block::registry::BlockActionResult;
use crate::block::{BlockBehaviour, OnPlaceArgs, UseWithItemArgs};

#[pumpkin_block("minecraft:vault")]
pub struct VaultBlock;

impl BlockBehaviour for VaultBlock {
    fn on_place(&self, args: OnPlaceArgs<'_>) -> BlockStateId {
        let mut props = VaultLikeProperties::default(args.block);
        props.facing = args
            .player
            .living_entity
            .entity
            .get_horizontal_facing()
            .opposite();
        props.to_state_id(args.block)
    }

    fn use_with_item(&self, args: UseWithItemArgs<'_>) -> BlockActionResult {
        if args.item_stack.is_empty() {
            return BlockActionResult::PassToDefaultBlockAction;
        }
        let Some(block_entity) = args.world.get_block_entity(args.position) else {
            return BlockActionResult::PassToDefaultBlockAction;
        };
        let Some(vault) = block_entity.as_any().downcast_ref::<VaultBlockEntity>() else {
            return BlockActionResult::PassToDefaultBlockAction;
        };
        if vault.insert_key(args.world, args.player, args.item_stack) {
            BlockActionResult::SuccessServer
        } else {
            BlockActionResult::PassToDefaultBlockAction
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::plugin::api::events::block::block_dispense_loot::BlockDispenseLootEvent;
    use pumpkin_data::block_properties::VaultState;
    use pumpkin_data::item::Item;
    use pumpkin_data::item_stack::ItemStack;
    use pumpkin_world::world::BlockFlags;
    use std::sync::{
        Arc,
        atomic::{AtomicBool, Ordering::Relaxed},
    };

    use pumpkin_data::{
        Block, BlockDirection, data_component_impl::EquipmentSlot, dimension::Dimension,
    };
    use pumpkin_util::math::{position::BlockPos, vector3::Vector3};
    use pumpkin_world::chunk::ChunkData;

    use super::*;
    use crate::{
        block::BlockHitResult,
        entity::ai::test_support::java_sound_recipient,
        plugin::{BoxFuture, EventPriority, EventRwHandler},
        server::Server,
        test_support::TestServer,
    };

    const POS: BlockPos = BlockPos::new(8, 64, 8);

    #[derive(Default)]
    struct Loot(AtomicBool);

    impl EventRwHandler<BlockDispenseLootEvent> for Loot {
        fn handle<'a>(
            &'a self,
            _: &'a Arc<Server>,
            event: &'a mut BlockDispenseLootEvent,
        ) -> BoxFuture<'a, ()> {
            Box::pin(async move {
                assert_eq!(event.block_pos, POS);
                assert!(!event.items.is_empty());
                event.cancelled = !self.0.load(Relaxed);
            })
        }
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_plugin_can_stop_vault_loot() -> Result<(), Box<dyn std::error::Error>> {
        let server = TestServer::new();
        let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
        world
            .level
            .loaded_chunks
            .insert(POS.chunk_position(), ChunkData::empty_sync(0, 0));
        let mut props = VaultLikeProperties::default(&Block::VAULT);
        props.vault_state = VaultState::Active;
        world.set_block_state(&POS, props.to_state_id(&Block::VAULT), BlockFlags::empty());
        let vault = Arc::new(VaultBlockEntity::new(POS));
        world.add_block_entity(vault.clone());
        let (player, _peer) = java_sound_recipient(&server, &world, "Raider")?;
        let loot = Arc::new(Loot::default());
        server
            .plugin_manager
            .register_blocking(loot.clone(), EventPriority::Normal, None);

        let mut keys = ItemStack::new(2, &Item::TRIAL_KEY);
        for (allowed, keys_left) in [(false, 2), (true, 1)] {
            loot.0.store(allowed, Relaxed);
            VaultBlock.use_with_item(UseWithItemArgs {
                server: &server,
                world: &world,
                block: &Block::VAULT,
                position: &POS,
                player: &player,
                hit: &BlockHitResult {
                    face: &BlockDirection::Up,
                    cursor_pos: &Vector3::new(0.5, 1.0, 0.5),
                },
                item_stack: &mut keys,
                equipment_slot: &EquipmentSlot::MAIN_HAND,
            });
            assert_eq!(keys.item_count, keys_left);
            let state =
                VaultLikeProperties::from_state_id(world.get_block_state_id(&POS)).vault_state;
            assert_eq!(state == VaultState::Unlocking, allowed);
        }
        Ok(())
    }
}
