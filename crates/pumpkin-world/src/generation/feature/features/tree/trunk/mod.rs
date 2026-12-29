use fancy::FancyTrunkPlacer;
use pumpkin_data::BlockState;
use pumpkin_data::{Block, data_maps, tag::RegistryKey};
use pumpkin_util::{
    math::position::BlockPos,
    random::{RandomGenerator, RandomImpl},
};

use straight::StraightTrunkPlacer;

use super::{TreeFeature, TreeNode};
use crate::generation::block_state_provider::BlockStateProvider;
use crate::generation::feature::features::tree::trunk::{
    bending::BendingTrunkPlacer, cherry::CherryTrunkPlacer, dark_oak::DarkOakTrunkPlacer,
    forking::ForkingTrunkPlacer, giant::GiantTrunkPlacer, mega_jungle::MegaJungleTrunkPlacer,
    poplar::PoplarTrunkPlacer, upwards_branching::UpwardsBranchingTrunkPlacer,
};
use crate::generation::proto_chunk::GenerationCache;
use crate::world::WorldPortalExt;

pub mod bending;
pub mod cherry;
pub mod dark_oak;
pub mod fancy;
pub mod forking;
pub mod giant;
pub mod mega_jungle;
pub mod poplar;
pub mod straight;
pub mod upwards_branching;

pub struct TrunkPlacer {
    pub base_height: u8,
    pub height_rand_a: u8,
    pub height_rand_b: u8,
    pub r#type: TrunkType,
}

impl TrunkPlacer {
    pub fn get_height(&self, random: &mut RandomGenerator) -> u32 {
        self.base_height as u32
            + random.next_bounded_i32(self.height_rand_a as i32 + 1) as u32
            + random.next_bounded_i32(self.height_rand_b as i32 + 1) as u32
    }

    pub fn set_dirt<T: GenerationCache>(
        block_registry: &dyn WorldPortalExt,
        chunk: &mut T,
        random: &mut RandomGenerator,
        pos: &BlockPos,
        below_trunk_provider: &BlockStateProvider,
    ) -> bool {
        if let Some(soil) = soil_by_packs(chunk, pos) {
            chunk.set_block_state(&pos.0, soil);
            return true;
        }
        below_trunk_provider
            .get_optional(block_registry, chunk, random, *pos)
            .is_some_and(|state| {
                chunk.set_block_state(&pos.0, state);
                true
            })
    }

    pub fn place<T: GenerationCache>(
        chunk: &mut T,
        pos: &BlockPos,
        trunk_block: &BlockState,
    ) -> bool {
        let block = GenerationCache::get_block_state(chunk, &pos.0);
        if TreeFeature::can_replace(block.to_state(), block.to_block_id()) {
            chunk.set_block_state(&pos.0, trunk_block);
            return true;
        }
        false
    }

    pub fn try_place<T: GenerationCache>(
        chunk: &mut T,
        pos: &BlockPos,
        trunk_block: &BlockState,
    ) -> bool {
        let block = GenerationCache::get_block_state(chunk, &pos.0);
        if TreeFeature::can_replace_or_log(block.to_state(), block.to_block_id()) {
            return Self::place(chunk, pos, trunk_block);
        }
        false
    }

    #[expect(clippy::too_many_arguments)]
    pub fn generate<T: GenerationCache>(
        &self,
        block_registry: &dyn WorldPortalExt,
        height: u32,
        start_pos: BlockPos,
        chunk: &mut T,
        random: &mut RandomGenerator,
        below_trunk_provider: &BlockStateProvider,
        trunk_state: &BlockState,
    ) -> (Vec<TreeNode>, Vec<BlockPos>) {
        self.r#type.generate(
            block_registry,
            self,
            height,
            start_pos,
            chunk,
            random,
            below_trunk_provider,
            trunk_state,
        )
    }
}

pub enum TrunkType {
    Straight(StraightTrunkPlacer),
    Forking(ForkingTrunkPlacer),
    Giant(GiantTrunkPlacer),
    MegaJungle(MegaJungleTrunkPlacer),
    DarkOak(DarkOakTrunkPlacer),
    Fancy(FancyTrunkPlacer),
    Bending(BendingTrunkPlacer),
    UpwardsBranching(UpwardsBranchingTrunkPlacer),
    Cherry(CherryTrunkPlacer),
    Poplar(PoplarTrunkPlacer),
}

impl TrunkType {
    #[expect(clippy::too_many_arguments)]
    #[expect(clippy::too_many_lines)]
    pub fn generate<T: GenerationCache>(
        &self,
        block_registry: &dyn WorldPortalExt,
        placer: &TrunkPlacer,
        height: u32,
        start_pos: BlockPos,
        chunk: &mut T,
        random: &mut RandomGenerator,
        below_trunk_provider: &BlockStateProvider,
        trunk_state: &BlockState,
    ) -> (Vec<TreeNode>, Vec<BlockPos>) {
        match self {
            Self::Straight(_) => StraightTrunkPlacer::generate(
                block_registry,
                placer,
                height,
                start_pos,
                chunk,
                random,
                below_trunk_provider,
                trunk_state,
            ),
            Self::Forking(_) => ForkingTrunkPlacer::generate(
                block_registry,
                placer,
                height,
                start_pos,
                chunk,
                random,
                below_trunk_provider,
                trunk_state,
            ),
            Self::Giant(_) => GiantTrunkPlacer::generate(
                block_registry,
                placer,
                height,
                start_pos,
                chunk,
                random,
                below_trunk_provider,
                trunk_state,
            ),
            Self::MegaJungle(_) => MegaJungleTrunkPlacer::generate(
                block_registry,
                placer,
                height,
                start_pos,
                chunk,
                random,
                below_trunk_provider,
                trunk_state,
            ),
            Self::DarkOak(_) => DarkOakTrunkPlacer::generate(
                block_registry,
                placer,
                height,
                start_pos,
                chunk,
                random,
                below_trunk_provider,
                trunk_state,
            ),
            Self::Fancy(_) => FancyTrunkPlacer::generate(
                block_registry,
                placer,
                height,
                start_pos,
                chunk,
                random,
                below_trunk_provider,
                trunk_state,
            ),
            Self::Bending(bending) => bending.generate(
                block_registry,
                placer,
                height,
                start_pos,
                chunk,
                random,
                below_trunk_provider,
                trunk_state,
            ),
            Self::UpwardsBranching(upwards_branching) => upwards_branching.generate(
                block_registry,
                placer,
                height,
                start_pos,
                chunk,
                random,
                below_trunk_provider,
                trunk_state,
            ),
            Self::Cherry(cherry) => cherry.generate(
                block_registry,
                placer,
                height,
                start_pos,
                chunk,
                random,
                below_trunk_provider,
                trunk_state,
            ),
            Self::Poplar(poplar) => poplar.generate(
                block_registry,
                placer,
                height,
                start_pos,
                chunk,
                random,
                below_trunk_provider,
                trunk_state,
            ),
        }
    }
}

/// What the data map `pumpkin:tree_soil` of blocks says that the ground here becomes when a tree
/// stands on it, by name. A block can stay as it is by naming itself.
pub(crate) fn soil_by_packs<T: GenerationCache>(
    chunk: &T,
    pos: &BlockPos,
) -> Option<&'static BlockState> {
    data_maps::with(RegistryKey::Block, "pumpkin:tree_soil", |values| {
        let state = GenerationCache::get_block_state(chunk, &pos.0);
        let block = state.to_block();
        let (_, soil) = values.get(&block.id.as_u16())?;
        let soil = Block::from_name(soil.as_str()?)?;
        if soil.id == block.id {
            Some(state.to_state())
        } else {
            Some(soil.default_state)
        }
    })?
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::generation::block_state_provider::SimpleStateProvider;
    use crate::generation::generator::{GeneratorInit, VanillaGenerator, WorldGenerator};
    use crate::generation::proto_chunk::ProtoChunk;
    use crate::generation::proto_chunk_test::stage_parity::TestBlockRegistry;
    use pumpkin_data::data_maps::DataMap;
    use pumpkin_data::dimension::Dimension;
    use pumpkin_util::random::legacy_rand::LegacyRand;
    use pumpkin_util::world_seed::Seed;
    use std::sync::Arc;

    #[test]
    fn packs_choose_the_soil_below_trees() {
        let generator = VanillaGenerator::new(Seed(42), Dimension::OVERWORLD);
        let mut chunk = ProtoChunk::new(0, 0, &WorldGenerator::Noise(Arc::new(generator)));
        let mut random = RandomGenerator::Legacy(LegacyRand::from_seed(1));
        let dirt = BlockStateProvider::Simple(SimpleStateProvider {
            state: Block::DIRT.default_state,
        });
        let pos = BlockPos::new(3, 70, 3);
        let mut below = |ground: &Block| {
            chunk.set_block_state(pos.0.x, pos.0.y, pos.0.z, ground.default_state);
            TrunkPlacer::set_dirt(&TestBlockRegistry, &mut chunk, &mut random, &pos, &dirt);
            GenerationCache::get_block_state(&chunk, &pos.0).to_block()
        };
        // No other test looks at these.
        let grounds = [&Block::CALCITE, &Block::TUFF, &Block::MOSS_BLOCK];
        assert_eq!(grounds.map(&mut below), [&Block::DIRT; 3]);
        let value = |ground: &Block, soil: &str| {
            let name = format!("minecraft:{}", ground.name);
            (ground.id.as_u16(), (name, serde_json::json!(soil)))
        };
        let soils = [value(grounds[0], "mud"), value(grounds[1], "tuff")];
        data_maps::add(vec![DataMap {
            registry: RegistryKey::Block,
            name: "pumpkin:tree_soil".to_owned(),
            for_clients: false,
            values: soils.into_iter().collect(),
        }]);
        let now = grounds.map(&mut below);
        assert_eq!(now, [&Block::MUD, &Block::TUFF, &Block::DIRT]);
    }
}
