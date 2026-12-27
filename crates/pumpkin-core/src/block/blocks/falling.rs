use crate::world::World;
use crate::{
    block::{
        BlockBehaviour, BlockMetadata, GetStateForNeighborUpdateArgs, OnPlaceArgs,
        OnScheduledTickArgs, PlacedArgs,
    },
    entity::falling::FallingEntity,
};
use pumpkin_data::{
    Block, BlockDirection, BlockId, BlockState, BlockStateId,
    fluid::Fluid,
    tag::{self, Taggable},
};
use pumpkin_data::{data_maps, tag::RegistryKey};
use pumpkin_util::math::position::BlockPos;
use pumpkin_world::tick::TickPriority;
use pumpkin_world::world::BlockAccessor;
use serde_json::Value;
use std::sync::Arc;

pub struct FallingBlock;

impl FallingBlock {
    // FallingBlock.getDelayAfterPlace
    const DELAY_AFTER_PLACE: u8 = 2;

    /// `FallingBlock.onPlace`, for subclasses that override `getDelayAfterPlace` in vanilla (`DragonEggBlock`).
    pub fn placed_with_delay(args: &PlacedArgs<'_>, delay: u8) {
        args.world
            .schedule_block_tick(args.block, *args.position, delay, TickPriority::Normal);
    }

    /// `FallingBlock.updateShape`, for subclasses that override `getDelayAfterPlace`.
    #[must_use]
    pub fn get_state_for_neighbor_update_with_delay(
        args: &GetStateForNeighborUpdateArgs<'_>,
        delay: u8,
    ) -> BlockStateId {
        args.world
            .schedule_block_tick(args.block, *args.position, delay, TickPriority::Normal);
        args.state_id
    }

    /// What the data map `pumpkin:falling` of blocks says. `damage` is what a fall of one block
    /// does to those below, and `max_damage` is the limit.
    fn own_rules(block: &Block) -> Option<Value> {
        data_maps::value(RegistryKey::Block, "pumpkin:falling", block.id.as_u16())
    }

    /// Whether packs let this block fall.
    #[must_use]
    pub fn has_own_rules(block: &Block) -> bool {
        Self::own_rules(block).is_some()
    }

    pub(crate) fn plan_fall(world: &World, block: &Block, position: &BlockPos) {
        world.schedule_block_tick(
            block,
            *position,
            Self::DELAY_AFTER_PLACE,
            TickPriority::Normal,
        );
    }

    /// Lets the block fall if nothing is below it, and returns whether it does.
    pub(crate) fn fall(world: &Arc<World>, position: &BlockPos) -> bool {
        let (block, state) = world.get_block_and_state(&position.down());
        if !Self::can_fall_through(state, block) || position.0.y < world.min_y {
            return false;
        }
        let (block, state) = world.get_block_and_state(position);
        let falling = FallingEntity::replace_spawn(world, *position, state.id);
        if let (Some(falling), Some(rules)) = (&falling, Self::own_rules(block))
            && let Some(damage) = rules["damage"].as_f64()
        {
            let most = rules["max_damage"].as_i64().unwrap_or(40);
            falling.set_hurts_entities(damage as f32, most.clamp(0, 1000) as i32);
        }
        falling.is_some()
    }

    #[must_use]
    pub fn can_fall_through(state: &BlockState, block: &Block) -> bool {
        // Vanilla also checks liquid(), but only water, lava and bubble columns set it and
        // those are replaceable. is_liquid() would also match waterlogged blocks.
        state.is_air() || block.has_tag(&tag::Block::MINECRAFT_FIRE) || state.replaceable()
    }

    #[must_use]
    pub fn can_solidify(state: &BlockState) -> bool {
        state.is_waterlogged()
            || Fluid::from_state_id(state.id)
                .is_some_and(|f| f.has_tag(&tag::Fluid::MINECRAFT_WATER))
    }

    #[must_use]
    pub fn touches_liquid(world: &dyn BlockAccessor, pos: &BlockPos) -> bool {
        let current = world.get_block_state(pos);
        for dir in BlockDirection::all() {
            if dir == BlockDirection::Down && !Self::can_solidify(current) {
                continue;
            }
            let neighbor = world.get_block_state(&pos.offset(dir.to_offset()));
            if Self::can_solidify(neighbor) && !neighbor.is_side_solid(dir.opposite()) {
                return true;
            }
        }
        false
    }

    #[must_use]
    pub fn should_solidify(world: &dyn BlockAccessor, pos: &BlockPos) -> bool {
        Self::can_solidify(world.get_block_state(pos)) || Self::touches_liquid(world, pos)
    }

    /// Vanilla `ConcretePowderBlock.concrete`: the block a powder hardens into.
    #[must_use]
    pub fn concrete_of(block: &Block) -> Option<&'static Block> {
        if !block.has_tag(&tag::Block::MINECRAFT_CONCRETE_POWDERS) {
            return None;
        }
        Block::from_name(block.name.strip_suffix("_powder")?)
    }
}

impl BlockMetadata for FallingBlock {
    fn ids() -> Box<[BlockId]> {
        [
            BlockId::GRAVEL,
            BlockId::SAND,
            BlockId::RED_SAND,
            BlockId::WHITE_CONCRETE_POWDER,
            BlockId::ORANGE_CONCRETE_POWDER,
            BlockId::MAGENTA_CONCRETE_POWDER,
            BlockId::LIGHT_BLUE_CONCRETE_POWDER,
            BlockId::YELLOW_CONCRETE_POWDER,
            BlockId::LIME_CONCRETE_POWDER,
            BlockId::PINK_CONCRETE_POWDER,
            BlockId::GRAY_CONCRETE_POWDER,
            BlockId::LIGHT_GRAY_CONCRETE_POWDER,
            BlockId::CYAN_CONCRETE_POWDER,
            BlockId::PURPLE_CONCRETE_POWDER,
            BlockId::BLUE_CONCRETE_POWDER,
            BlockId::BROWN_CONCRETE_POWDER,
            BlockId::GREEN_CONCRETE_POWDER,
            BlockId::RED_CONCRETE_POWDER,
            BlockId::BLACK_CONCRETE_POWDER,
        ]
        .into()
    }
}

impl BlockBehaviour for FallingBlock {
    fn on_place(&self, args: OnPlaceArgs<'_>) -> BlockStateId {
        // Vanilla getPlacementState uses shouldSolidify (own position OR neighbors),
        // so powder placed directly into water hardens even without a water neighbor.
        if let Some(concrete) = Self::concrete_of(args.block)
            && Self::should_solidify(args.world, args.position)
        {
            return concrete.default_state.id;
        }
        args.block.default_state.id
    }

    fn placed(&self, args: PlacedArgs<'_>) {
        Self::placed_with_delay(&args, Self::DELAY_AFTER_PLACE);
    }

    fn get_state_for_neighbor_update(
        &self,
        args: GetStateForNeighborUpdateArgs<'_>,
    ) -> BlockStateId {
        if let Some(concrete) = Self::concrete_of(args.block)
            && Self::touches_liquid(args.world, args.position)
        {
            return concrete.default_state.id;
        }

        Self::get_state_for_neighbor_update_with_delay(&args, Self::DELAY_AFTER_PLACE)
    }

    fn on_scheduled_tick(&self, args: OnScheduledTickArgs<'_>) {
        Self::fall(args.world, args.position);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn packs_let_blocks_fall() -> Result<(), Box<dyn std::error::Error>> {
        use crate::entity::ai::test_support::{load_pack, server};
        use pumpkin_data::dimension::Dimension;
        let folder = tempfile::tempdir()?;
        let server = server(&folder).await?;
        let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
        let values = serde_json::json!({ "values": { "purpur_pillar": { "damage": 2 } } });
        load_pack(&server, &[("pumpkin/data_maps/block/falling.json", values)])?;
        let chunk = pumpkin_world::chunk::ChunkData::empty_sync(0, 0);
        let pos = BlockPos::new(4, 70, 4);
        world
            .level
            .loaded_chunks
            .insert(pos.chunk_position(), chunk);
        let falls = |block: &Block| {
            let flags = pumpkin_world::world::BlockFlags::NOTIFY_LISTENERS;
            world.set_block_state(&pos, block.default_state.id, flags);
            FallingBlock::has_own_rules(block) && FallingBlock::fall(&world, &pos)
        };
        assert!(falls(&Block::PURPUR_PILLAR) && !falls(&Block::STONE));
        assert_eq!(world.get_block(&pos), &Block::STONE);
        server.shutdown().await;
        Ok(())
    }
}
