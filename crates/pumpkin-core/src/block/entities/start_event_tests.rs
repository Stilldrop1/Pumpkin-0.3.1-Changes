use std::sync::{Arc, Mutex, PoisonError};

use pumpkin_data::{
    Block, data_component_impl::PotionContentsImpl, dimension::Dimension, item::Item,
    item_stack::ItemStack, potion::Potion,
};
use pumpkin_inventory::Inventory;
use pumpkin_nbt::{compound::NbtCompound, tag::NbtTag};
use pumpkin_util::math::position::BlockPos;
use pumpkin_world::{chunk::ChunkData, world::BlockFlags};

use super::{
    BlockEntity, brewing_stand::BrewingStandBlockEntity, campfire::CampfireBlockEntity,
    furnace::FurnaceBlockEntity,
};
use crate::{
    plugin::{
        BoxFuture, EventPriority, EventRwHandler,
        api::events::block::inventory_block_start::InventoryBlockStartEvent,
    },
    server::Server,
    test_support::TestServer,
};

struct Started(Mutex<Vec<BlockPos>>);

impl EventRwHandler<InventoryBlockStartEvent> for Started {
    fn handle<'a>(
        &'a self,
        _: &'a Arc<Server>,
        event: &'a mut InventoryBlockStartEvent,
    ) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            self.0
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push(event.block_pos);
        })
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_plugin_hears_when_a_block_starts_working() -> Result<(), Box<dyn std::error::Error>> {
    let server = TestServer::new();
    let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
    let positions = [4, 6, 8].map(|x| BlockPos::new(x, 64, 8));
    let [furnace_pos, stand_pos, campfire_pos] = positions;
    world
        .level
        .loaded_chunks
        .insert(furnace_pos.chunk_position(), ChunkData::empty_sync(0, 0));
    for (pos, block) in [
        (furnace_pos, &Block::FURNACE),
        (stand_pos, &Block::BREWING_STAND),
        (campfire_pos, &Block::CAMPFIRE),
    ] {
        world.set_block_state(&pos, block.default_state.id, BlockFlags::empty());
    }

    let furnace = FurnaceBlockEntity::new(furnace_pos);
    furnace.set_stack(0, ItemStack::new(1, &Item::RAW_IRON));
    furnace.set_stack(1, ItemStack::new(1, &Item::COAL));

    let stand = BrewingStandBlockEntity::new(stand_pos);
    let mut bottle = ItemStack::new(1, &Item::POTION);
    bottle.set_data_component(PotionContentsImpl {
        potion_id: Some(i32::from(Potion::WATER.id)),
        custom_color: None,
        custom_effects: vec![],
        custom_name: None,
    });
    stand.set_stack(0, bottle);
    stand.set_stack(3, ItemStack::new(1, &Item::NETHER_WART));
    stand.set_stack(4, ItemStack::new(1, &Item::BLAZE_POWDER));

    let mut beef = ItemStack::new(1, &Item::BEEF)
        .to_nbt()
        .ok_or("beef has no NBT")?;
    beef.put_byte("Slot", 0);
    let mut saved = NbtCompound::new();
    saved.put_list("Items", vec![NbtTag::Compound(beef)]);
    let campfire = CampfireBlockEntity::from_nbt(&saved, campfire_pos);

    let started = Arc::new(Started(Mutex::default()));
    server
        .plugin_manager
        .register_blocking(started.clone(), EventPriority::Normal, None);
    for _ in 0..5 {
        furnace.tick(&world);
        stand.tick(&world);
        campfire.tick(&world);
    }
    let seen = started.0.lock().unwrap_or_else(PoisonError::into_inner);
    assert_eq!(*seen, positions);
    Ok(())
}
