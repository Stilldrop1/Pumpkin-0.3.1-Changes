//! Players fill and empty the stores of a block with the item in their hand.
use super::Contents;
use super::moves::{Goods, Holders, Spot, Step};
use crate::entity::player::Player;
use crate::item::items::bucket::create_filled_result;
use crate::world::World;
use pumpkin_data::item_stack::ItemStack;
use pumpkin_data::mod_blocks;
use pumpkin_data::mod_stores::{FLUID, Holds};
use pumpkin_data::sound::{Sound, SoundCategory};
use pumpkin_inventory::{Inventory, SimpleInventory};
use pumpkin_util::math::position::BlockPos;
use std::sync::Arc;

/// Empties the item into the block, or else fills it from there. Whether anything moved.
pub fn use_item(
    world: &Arc<World>,
    position: &BlockPos,
    player: &Player,
    stack: &mut ItemStack,
) -> bool {
    let Some(stores) = mod_blocks::stores(world.get_block(position).id) else {
        return false;
    };
    let by_hand = || stores.list().iter().filter(|store| store.by_hand);
    let single = stack.copy_with_count(1);
    let Some(inside) = Contents::of_item(&single).filter(|_| by_hand().next().is_some()) else {
        return false;
    };
    // A stack of buckets gives one of them.
    let hand = Arc::new(SimpleInventory::new(1));
    hand.set_stack(0, single);
    let mut holders = Holders::default();
    holders.add_block(world, *position, None);
    holders.add_loose(world, hand.clone(), player.position());
    if holders.add_item(1, None, 0).is_none() {
        return false;
    }
    let there: Vec<_> = holders.read(0);
    for store in by_hand() {
        let Holds::Amount { unit, .. } = &store.holds else {
            continue;
        };
        let own = inside.stores.list().iter().zip(inside.amounts().clone());
        let own = own.filter(|(own, now)| {
            let same = matches!(&own.holds, Holds::Amount { unit: other, .. } if other == unit);
            same && now.amount > 0
        });
        let puts = own.map(|(_, now)| (now.content, true));
        let takes = there.iter().filter_map(|(name, found)| {
            let now = found.amount().filter(|now| now.amount > 0)?;
            (*name == store.name).then(|| (now.content.clone(), false))
        });
        for (content, puts) in puts.chain(takes) {
            let block = Spot {
                holder: 0,
                store: Some(store.name.clone()),
                slot: None,
            };
            let item = Spot {
                holder: 2,
                store: None,
                slot: None,
            };
            let (from, to) = if puts { (item, block) } else { (block, item) };
            let step = Step {
                from: Some(from),
                to: Some(to),
                goods: Goods::Content {
                    unit: unit.clone(),
                    content: content.clone(),
                },
                amount: u64::MAX,
                exact: false,
            };
            if holders.run(&[step], true).is_some_and(|moved| moved[0] > 0) {
                create_filled_result(stack, player, hand.get_stack(0), true);
                if unit == FLUID {
                    let sound = match (puts, content.as_str()) {
                        (true, "minecraft:lava") => Sound::ItemBucketEmptyLava,
                        (true, _) => Sound::ItemBucketEmpty,
                        (false, "minecraft:lava") => Sound::ItemBucketFillLava,
                        (false, _) => Sound::ItemBucketFill,
                    };
                    world.play_sound(sound, SoundCategory::Blocks, &position.to_centered_f64());
                }
                return true;
            }
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::block::mod_block::tests::add_test_blocks;
    use crate::entity::ai::test_support::{java_sound_recipient, server};
    use pumpkin_data::dimension::Dimension;
    use pumpkin_data::{Block, item::Item};
    use pumpkin_world::chunk::ChunkData;
    use pumpkin_world::world::BlockFlags;

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_player_fills_a_tank_with_a_bucket() -> Result<(), Box<dyn std::error::Error>> {
        add_test_blocks();
        let folder = tempfile::tempdir()?;
        let server = server(&folder).await?;
        let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
        let (player, _peer) = java_sound_recipient(&server, &world, "Alex")?;
        let place = BlockPos::new(3, 70, 3);
        let chunk = ChunkData::empty_sync(0, 0);
        world
            .level
            .loaded_chunks
            .insert(place.chunk_position(), chunk);
        let press = Block::from_name("test:press").ok_or("no press")?;
        world.set_block_state(&place, press.default_state.id, BlockFlags::FORCE_STATE);

        let mut stack = ItemStack::new(1, &Item::WATER_BUCKET);
        let click = |stack: &mut ItemStack| use_item(&world, &place, &player, stack);
        assert!(click(&mut stack) && stack.item == &Item::BUCKET);
        let mut lava = ItemStack::new(1, &Item::LAVA_BUCKET);
        assert!(!click(&mut lava) && lava.item == &Item::LAVA_BUCKET);
        let mut buckets = ItemStack::new(3, &Item::BUCKET);
        assert!(click(&mut buckets));
        assert_eq!((buckets.item, buckets.item_count), (&Item::BUCKET, 2));
        let filled = |stack: &ItemStack| stack.item == &Item::WATER_BUCKET;
        let items = player.inventory().main_inventory.read();
        assert!(items.map_err(|_| "items")?.iter().any(filled));
        assert!(!click(&mut stack));
        server.shutdown().await;
        Ok(())
    }
}
