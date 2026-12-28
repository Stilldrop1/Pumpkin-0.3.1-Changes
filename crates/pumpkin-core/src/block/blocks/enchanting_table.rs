use pumpkin_data::mod_blocks;
use std::sync::Arc;
use std::sync::Mutex;

use crate::block::registry::BlockActionResult;
use crate::block::{
    BlockBehaviour, GetScreenHandlerFactoryArgs, NormalUseArgs, PathComputationType,
};
use crate::world::World;
use pumpkin_data::{
    Block, BlockState,
    tag::{self, Taggable},
    translation,
};
use pumpkin_inventory::enchanting::enchanting_screen_handler::EnchantingTableScreenHandler;
use pumpkin_inventory::player::player_inventory::PlayerInventory;
use pumpkin_inventory::screen_handler::{
    InventoryPlayer, ScreenHandlerFactory, SharedScreenHandler,
};
use pumpkin_inventory::{Inventory, SimpleInventory};
use pumpkin_macros::pumpkin_block;
use pumpkin_util::math::position::BlockPos;
use pumpkin_util::text::TextComponent;

#[pumpkin_block("minecraft:enchanting_table")]
pub struct EnchantingTableBlock;

impl BlockBehaviour for EnchantingTableBlock {
    fn normal_use(&self, args: NormalUseArgs<'_>) -> BlockActionResult {
        if let Some(factory) = self.get_screen_handler_factory(GetScreenHandlerFactoryArgs {
            server: args.server,
            world: args.world,
            block: args.block,
            position: args.position,
            player: args.player,
        }) {
            args.player
                .open_handled_screen(factory.as_ref(), Some(*args.position));
        }
        BlockActionResult::Success
    }

    fn get_screen_handler_factory(
        &self,
        args: GetScreenHandlerFactoryArgs<'_>,
    ) -> Option<Box<dyn ScreenHandlerFactory>> {
        Some(Box::new(EnchantingTableScreenFactory {
            seed: args.player.enchantment_seed(),
        }))
    }

    fn is_pathfindable(&self, _state: &BlockState, _computation_type: PathComputationType) -> bool {
        false
    }
}

impl EnchantingTableBlock {
    /// How many bookshelves the block counts as.
    fn power(block: &Block) -> f32 {
        let own = mod_blocks::rules(block.id).and_then(|rules| rules.enchanting_power);
        own.unwrap_or_else(|| {
            let provider = &tag::Block::MINECRAFT_ENCHANTMENT_POWER_PROVIDER;
            f32::from(u8::from(block.has_tag(provider)))
        })
    }

    /// Counts the bookshelves in the ring around the table that have a free gap in front of them.
    pub fn count_bookshelves(world: &World, table: &BlockPos) -> i32 {
        Self::count_valid_bookshelves(|x, y, z| world.get_block(&table.add(x, y, z)))
    }

    /// `get_block` returns the block at an offset from the table.
    fn count_valid_bookshelves(get_block: impl Fn(i32, i32, i32) -> &'static Block) -> i32 {
        let mut power = 0.0;
        for x in -2i32..=2 {
            for y in 0..=1 {
                for z in -2i32..=2 {
                    if (x.abs() == 2 || z.abs() == 2)
                        && get_block(x / 2, y, z / 2)
                            .has_tag(&tag::Block::MINECRAFT_ENCHANTMENT_POWER_TRANSMITTER)
                    {
                        power += Self::power(get_block(x, y, z));
                    }
                }
            }
        }
        power.max(0.0) as i32
    }
}

struct EnchantingTableScreenFactory {
    seed: i32,
}

impl ScreenHandlerFactory for EnchantingTableScreenFactory {
    fn create_screen_handler(
        &self,
        sync_id: u8,
        player_inventory: &Arc<PlayerInventory>,
        _player: &dyn InventoryPlayer,
    ) -> Option<SharedScreenHandler> {
        let inventory: Arc<dyn Inventory> = Arc::new(SimpleInventory::new(2));
        let handler =
            EnchantingTableScreenHandler::new(sync_id, player_inventory, &inventory, self.seed);
        let screen_handler_arc = Arc::new(Mutex::new(handler));
        Some(screen_handler_arc as SharedScreenHandler)
    }

    fn get_display_name(&self) -> TextComponent {
        pumpkin_macros::translate_cross!(
            translation::java::CONTAINER_ENCHANT,
            translation::bedrock::CONTAINER_ENCHANT
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn count(blocks: &[((i32, i32, i32), &'static Block)]) -> i32 {
        EnchantingTableBlock::count_valid_bookshelves(|x, y, z| {
            blocks
                .iter()
                .find(|(pos, _)| *pos == (x, y, z))
                .map_or(&Block::AIR, |(_, block)| *block)
        })
    }

    #[test]
    fn a_bookshelf_counts_through_the_gap_vanilla_checks() {
        let shelf = ((2, 0, 1), &Block::BOOKSHELF);
        assert_eq!(count(&[shelf]), 1);
        // The gap of (2, 0, 1) is (1, 0, 0), not the corner (1, 0, 1).
        assert_eq!(count(&[shelf, ((1, 0, 0), &Block::STONE)]), 0);
        assert_eq!(count(&[shelf, ((1, 0, 1), &Block::STONE)]), 1);

        let corner = ((2, 0, 2), &Block::BOOKSHELF);
        assert_eq!(count(&[corner, ((1, 0, 1), &Block::STONE)]), 0);
        // A torch and a carpet block the gap, short grass and water do not.
        assert_eq!(count(&[corner, ((1, 0, 1), &Block::TORCH)]), 0);
        assert_eq!(count(&[corner, ((1, 0, 1), &Block::WHITE_CARPET)]), 0);
        assert_eq!(count(&[corner, ((1, 0, 1), &Block::SHORT_GRASS)]), 1);
        assert_eq!(count(&[corner, ((1, 0, 1), &Block::WATER)]), 1);
    }

    #[test]
    fn every_bookshelf_in_the_ring_counts() {
        let all = EnchantingTableBlock::count_valid_bookshelves(|x, _, z| {
            if x.abs() == 2 || z.abs() == 2 {
                &Block::BOOKSHELF
            } else {
                &Block::AIR
            }
        });
        assert_eq!(all, 32);
    }
}
