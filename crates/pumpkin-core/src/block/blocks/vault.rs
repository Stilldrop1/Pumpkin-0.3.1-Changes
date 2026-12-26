use pumpkin_data::BlockStateId;
use pumpkin_data::block_properties::{VaultLikeProperties, VaultState};
use pumpkin_data::item::Item;
use pumpkin_data::item_stack::ItemStack;
use pumpkin_data::sound::{Sound, SoundCategory};
use pumpkin_macros::pumpkin_block;
use pumpkin_world::world::BlockFlags;

use crate::block::entities::vault::VaultBlockEntity;
use crate::block::registry::BlockActionResult;
use crate::block::{BlockBehaviour, OnPlaceArgs, UseWithItemArgs};
use crate::entity::EntityBase;
use crate::plugin::api::events::block::block_dispense_loot::BlockDispenseLootEvent;
use crate::world::loot::{LootContextParameters, generate_loot_from_handle};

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
        let state_id = args.world.get_block_state_id(args.position);
        let mut props = VaultLikeProperties::from_state_id(state_id);
        if props.vault_state != VaultState::Active {
            return BlockActionResult::PassToDefaultBlockAction;
        }

        let Some(block_entity) = args.world.get_block_entity(args.position) else {
            return BlockActionResult::PassToDefaultBlockAction;
        };
        let Some(vault_entity) = block_entity.as_any().downcast_ref::<VaultBlockEntity>() else {
            return BlockActionResult::PassToDefaultBlockAction;
        };

        let item_id = args.item_stack.item.id;
        let is_valid_key = if props.ominous {
            item_id == Item::OMINOUS_TRIAL_KEY.id
        } else {
            item_id == Item::TRIAL_KEY.id
        };

        if !is_valid_key {
            args.world.play_sound(
                Sound::BlockVaultInsertItemFail,
                SoundCategory::Blocks,
                &args.position.to_f64(),
            );
            return BlockActionResult::SuccessServer;
        }

        let player_uuid = args.player.gameprofile.id;

        if vault_entity.has_rewarded(&player_uuid) {
            args.world.play_sound(
                Sound::BlockVaultRejectRewardedPlayer,
                SoundCategory::Blocks,
                &args.position.to_f64(),
            );
            return BlockActionResult::SuccessServer;
        }

        let loot_stacks = roll_loot(&args, vault_entity, props.ominous);
        if !loot_stacks.is_empty()
            && args.world.cancelled_by_plugin(|| {
                BlockDispenseLootEvent::new(*args.position, args.world.clone(), loot_stacks.clone())
            })
        {
            return BlockActionResult::SuccessServer;
        }

        vault_entity.mark_rewarded(player_uuid);

        args.item_stack
            .decrement_unless_creative(args.player.gamemode.load(), 1);

        args.world.play_sound(
            Sound::BlockVaultInsertItem,
            SoundCategory::Blocks,
            &args.position.to_f64(),
        );
        args.world.play_sound(
            Sound::BlockVaultOpenShutter,
            SoundCategory::Blocks,
            &args.position.to_f64(),
        );

        props.vault_state = VaultState::Ejecting;
        args.world.set_block_state(
            args.position,
            props.to_state_id(args.block),
            BlockFlags::NOTIFY_ALL,
        );

        args.world.play_sound(
            Sound::BlockVaultEjectItem,
            SoundCategory::Blocks,
            &args.position.to_f64(),
        );

        for stack in loot_stacks {
            args.world.drop_stack(args.position, stack);
        }

        props.vault_state = VaultState::Active;
        args.world.set_block_state(
            args.position,
            props.to_state_id(args.block),
            BlockFlags::NOTIFY_ALL,
        );

        BlockActionResult::SuccessServer
    }
}

fn roll_loot(
    args: &UseWithItemArgs<'_>,
    vault: &VaultBlockEntity,
    ominous: bool,
) -> Vec<ItemStack> {
    let custom_loot_table = vault
        .config
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .as_ref()
        .and_then(|cfg| cfg.get_string("loot_table").map(str::to_owned));
    let default_loot_table = if ominous {
        "minecraft:chests/trial_chambers/reward_ominous"
    } else {
        "minecraft:chests/trial_chambers/reward"
    };
    let loot_table_key = custom_loot_table.as_deref().unwrap_or(default_loot_table);
    args.world
        .get_loot_table(loot_table_key)
        .map(|handle| {
            let params = LootContextParameters {
                world: Some(args.world),
                position: Some(args.position.to_centered_f64()),
                this_entity: Some(args.player.as_ref() as &dyn EntityBase),
                ..Default::default()
            };
            generate_loot_from_handle(&handle, rand::random(), &params)
        })
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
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
            assert_eq!(vault.has_rewarded(&player.gameprofile.id), allowed);
            assert_eq!(!world.entities.load().is_empty(), allowed);
        }
        Ok(())
    }
}
