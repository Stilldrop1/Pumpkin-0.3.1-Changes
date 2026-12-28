use std::sync::Arc;

use pumpkin_data::{
    Block, BlockId, BlockState, BlockStateId, Rotation,
    block_properties::{Axis, PaleOakWoodLikeProperties},
    data_maps,
    entity::{EntityStatus, EntityType},
    item_stack::ItemStack,
    tag::{self, RegistryKey},
};
use pumpkin_protocol::bedrock::server::actor_event::ActorEventID;
use pumpkin_util::{Difficulty, math::position::BlockPos};
use serde_json::Value;
use uuid::Uuid;

use crate::{
    block::{BlockBehaviour, BlockMetadata, OnPlaceArgs},
    entity::r#type::from_type,
    world::World,
};

pub struct InfestedBlock;

/// The name of the infested form of a block, from packs and mods.
const INFESTED_MAP: &str = "pumpkin:infested";

impl InfestedBlock {
    pub(crate) fn infested_by_host(host: &Block) -> Option<&'static Block> {
        let own = data_maps::value(RegistryKey::Block, INFESTED_MAP, host.id.as_u16());
        own.map_or_else(
            || Some(host.id.infested_by_host()?.to_block()),
            |name| Block::from_name(name.as_str()?),
        )
    }

    fn host_by_infested(infested: &Block) -> Option<&'static Block> {
        let own = data_maps::with(RegistryKey::Block, INFESTED_MAP, |values| {
            let mut values = values.iter();
            let names = |name: &Value| name.as_str().and_then(Block::from_name) == Some(infested);
            let host = values.find(|(_, (_, name))| names(name));
            host.and_then(|(host, _)| BlockId::new(*host))
        });
        own.flatten()
            .map(BlockId::to_block)
            .or_else(|| Some(infested.id.host_by_infested()?.to_block()))
    }

    pub(crate) fn infested_state_by_host(state: &BlockState) -> Option<BlockStateId> {
        let block = state.id.to_block();
        let infested = Self::infested_by_host(block)?;
        Some(infested.with_properties_of(block, state.id))
    }

    pub(crate) fn host_state_by_infested(state: &BlockState) -> Option<BlockStateId> {
        let block = state.id.to_block();
        let host = Self::host_by_infested(block)?;
        Some(host.with_properties_of(block, state.id))
    }

    pub(crate) fn spawn_after_break(world: &Arc<World>, pos: &BlockPos, tool: &ItemStack) {
        let kind = &EntityType::SILVERFISH;
        let info = world.level_info.load();
        if !info.game_rules.block_drops
            || (!kind.allowed_in_peaceful && info.difficulty == Difficulty::Peaceful)
            || tool.has_enchantment_tag(&tag::Enchantment::MINECRAFT_PREVENTS_INFESTED_SPAWNS)
        {
            return;
        }

        let silverfish = from_type(kind, pos.to_f64(), world, Uuid::new_v4());
        if world.spawn_entity(silverfish.clone()) {
            world.broadcast_entity_event(
                silverfish.get_entity(),
                EntityStatus::SilverfishMergeAnim,
                ActorEventID::SilverfishMergeAnimation,
            );
        }
    }
}

impl BlockMetadata for InfestedBlock {
    fn ids() -> Box<[BlockId]> {
        BlockId::INFESTED_BLOCKS.into()
    }
}

impl BlockBehaviour for InfestedBlock {
    fn on_place(&self, args: OnPlaceArgs<'_>) -> BlockStateId {
        if args.block == &Block::INFESTED_DEEPSLATE {
            let mut props = PaleOakWoodLikeProperties::default(args.block);
            props.axis = args.direction.to_axis();
            props.to_state_id(args.block)
        } else {
            args.block.default_state.id
        }
    }

    fn rotate(
        &self,
        block: &Block,
        state_id: BlockStateId,
        rotation: Rotation,
    ) -> &'static BlockState {
        if block == &Block::INFESTED_DEEPSLATE {
            let mut props = PaleOakWoodLikeProperties::from_state_id(state_id);
            if matches!(
                rotation,
                Rotation::Clockwise90 | Rotation::CounterClockwise90
            ) {
                props.axis = match props.axis {
                    Axis::X => Axis::Z,
                    Axis::Z => Axis::X,
                    Axis::Y => Axis::Y,
                };
            }
            BlockState::from_id(props.to_state_id(block))
        } else {
            BlockState::from_id(state_id)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{InfestedBlock, RegistryKey, data_maps};
    use pumpkin_data::Block;
    use std::collections::BTreeMap;

    #[test]
    fn packs_name_the_infested_form_of_a_block() {
        let (host, infested) = (&Block::TUFF, &Block::CHISELED_TUFF);
        assert_eq!(InfestedBlock::infested_by_host(host), None);
        let value = ("tuff".to_owned(), "minecraft:chiseled_tuff".into());
        data_maps::add(vec![data_maps::DataMap {
            registry: RegistryKey::Block,
            name: super::INFESTED_MAP.to_owned(),
            for_clients: false,
            values: BTreeMap::from([(host.id.as_u16(), value)]),
        }]);
        assert_eq!(InfestedBlock::infested_by_host(host), Some(infested));
        assert_eq!(InfestedBlock::host_by_infested(infested), Some(host));
        let stone = InfestedBlock::infested_by_host(&Block::STONE);
        assert_eq!(stone, Some(&Block::INFESTED_STONE));
    }
}
