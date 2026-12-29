use std::sync::Arc;

use crate::block::blocks::speleothem::{CauldronDripFluid, cauldron_drip_fluid};
use crate::block::registry::BlockActionResult;
use crate::block::{
    BlockBehaviour, BlockMetadata, GetComparatorOutputArgs, GetInsideCollisionShapeArgs,
    OnEntityCollisionArgs, OnScheduledTickArgs, PathComputationType, UseWithItemArgs,
};
use crate::entity::EntityBase;
use crate::entity::player::Player;
use crate::item::items::bucket::{create_filled_result, get_empty_sound, get_fill_sound};
use crate::item::items::glass_bottle::water_bottle;
use crate::plugin::block::cauldron_level_change::{CauldronChangeReason, CauldronLevelChangeEvent};
use crate::world::World;
use pumpkin_data::block_properties::WaterCauldronLikeProperties;
use pumpkin_data::damage::DamageType;
use pumpkin_data::data_component::DataComponent;
use pumpkin_data::data_component_impl::{BannerPatternsImpl, DyedColorImpl, PotionContentsImpl};
use pumpkin_data::data_maps;
use pumpkin_data::fluid::Fluid;
use pumpkin_data::game_event::GameEvent;
use pumpkin_data::item::Item;
use pumpkin_data::item_stack::ItemStack;
use pumpkin_data::mod_fluids;
use pumpkin_data::potion::Potion;
use pumpkin_data::sound::{Sound, SoundCategory};
use pumpkin_data::statistic::{CustomStatistic, StatisticCategory};
use pumpkin_data::tag::{self, RegistryKey, Taggable};
use pumpkin_data::world::WorldEvent;
use pumpkin_data::{Block, BlockId, BlockState, BlockStateId, Property, PropertyKey};
use pumpkin_util::math::boundingbox::BoundingBox;
use pumpkin_util::math::position::BlockPos;
use pumpkin_world::world::BlockFlags;
use rand::RngExt;
use serde::Deserialize;

const RAIN_FILL_CHANCE: f32 = 0.05;
const POWDER_SNOW_FILL_CHANCE: f32 = 0.1;

pub struct CauldronBlock;

impl BlockMetadata for CauldronBlock {
    fn ids() -> Box<[BlockId]> {
        [
            BlockId::CAULDRON,
            BlockId::WATER_CAULDRON,
            BlockId::LAVA_CAULDRON,
            BlockId::POWDER_SNOW_CAULDRON,
        ]
        .into()
    }
}

/// Fires `CauldronLevelChangeEvent` and sets `new_state_id` only if the cauldron is still in
/// `state_id`, so a listener's change stands. Returns whether the cauldron changed.
#[expect(clippy::too_many_arguments)]
fn change_cauldron(
    world: &Arc<World>,
    pos: BlockPos,
    state_id: BlockStateId,
    old_level: i32,
    new_level: i32,
    new_state_id: BlockStateId,
    reason: CauldronChangeReason,
    entity: Option<Arc<dyn EntityBase>>,
) -> bool {
    if world.get_block_state_id(&pos) != state_id {
        return false;
    }
    let event =
        CauldronLevelChangeEvent::new(pos, world.clone(), old_level, new_level, reason, entity);
    let Some(event) = world.fire_block_event(&pos, Block::from_state_id(state_id), event) else {
        return false;
    };
    let new_state_id = if event.new_level == new_level {
        new_state_id
    } else {
        // A cauldron that would have become empty keeps what it held.
        let emptied = Block::from_state_id(new_state_id).id == BlockId::CAULDRON;
        with_level(
            if emptied { state_id } else { new_state_id },
            event.new_level,
        )
    };
    world
        .set_block_state_if(&pos, new_state_id, BlockFlags::NOTIFY_ALL, |id| {
            id == state_id
        })
        .is_some()
}

/// The state of the same cauldron with the closest level that is not higher.
fn with_level(state_id: BlockStateId, level: i32) -> BlockStateId {
    if level <= 0 {
        return Block::CAULDRON.default_state.id;
    }
    let block = state_id.to_block();
    let Some(slot) = block.property_slot(PropertyKey::Level) else {
        return state_id;
    };
    let fits =
        |value: &&Property| matches!(value, Property::Level(own) if i32::from(*own) <= level);
    let best = slot.values.iter().rfind(fits);
    let state = best.and_then(|value| block.with_property(state_id, *value));
    state.unwrap_or(state_id)
}

/// The cauldron of a mod that is full of a fluid.
fn full_of(fluid: &Fluid) -> Option<BlockStateId> {
    let block = Block::from_name(mod_fluids::rules(fluid)?.cauldron?)?;
    Some(with_level(block.default_state.id, i32::MAX))
}

/// The fluid in the cauldron of a mod, its level and the highest level.
fn mod_content(state_id: BlockStateId) -> Option<(&'static Fluid, i32, i32)> {
    let fluid = mod_fluids::in_cauldron(state_id.to_block())?;
    let level = |state: BlockStateId| {
        let level = state.to_block().get_property(state, PropertyKey::Level);
        level.map_or(1, |level| match level {
            Property::Level(level) => i32::from(level),
            _ => 1,
        })
    };
    let highest = level(with_level(state_id, i32::MAX));
    Some((fluid, level(state_id), highest))
}

/// Whether a drop of a fluid of a mod can get into this block.
pub(super) fn takes_drip(block: &Block, fluid: u16) -> bool {
    let own = mod_fluids::in_cauldron(block);
    block.id == BlockId::CAULDRON || own.is_some_and(|own| own.id == fluid)
}

fn drip_into(world: &Arc<World>, position: &BlockPos, state_id: BlockStateId, fluid: u16) {
    let Some(fluid) = Fluid::from_id(fluid) else {
        return;
    };
    let (level, new) = if state_id == Block::CAULDRON.default_state.id {
        (0, full_of(fluid).map(|full| with_level(full, 1)))
    } else {
        let content = mod_content(state_id);
        let content = content.filter(|(own, level, highest)| own.id == fluid.id && level < highest);
        let level = content.map_or(0, |(_, level, _)| level);
        (level, content.map(|_| with_level(state_id, level + 1)))
    };
    let Some(new) = new else {
        return;
    };
    let reason = CauldronChangeReason::NaturalFill;
    if change_cauldron(
        world,
        *position,
        state_id,
        level,
        level + 1,
        new,
        reason,
        None,
    ) {
        world.emit_game_event(GameEvent::BlockChange.name(), position.to_centered_f64());
        let sound = if *fluid.example() == Fluid::LAVA {
            WorldEvent::SoundDripLavaIntoCauldron
        } else {
            WorldEvent::SoundDripWaterIntoCauldron
        };
        world.sync_world_event(sound, *position, 0);
    }
}

fn cauldron_level(block_id: BlockId, state_id: BlockStateId) -> i32 {
    match block_id {
        BlockId::WATER_CAULDRON | BlockId::POWDER_SNOW_CAULDRON => {
            i32::from(WaterCauldronLikeProperties::from_state_id(state_id).level)
        }
        BlockId::LAVA_CAULDRON => 3,
        _ => mod_content(state_id).map_or(0, |(_, level, _)| level),
    }
}

fn layered_state_id(block: &Block, level: u8) -> BlockStateId {
    let mut props = WaterCauldronLikeProperties::default(block);
    props.level = level;
    props.to_state_id(block)
}

fn is_under_water(world: &World, pos: &BlockPos) -> bool {
    world
        .get_fluid(&pos.up())
        .has_tag(&tag::Fluid::MINECRAFT_WATER)
}

pub(crate) fn is_water_potion(stack: &ItemStack) -> bool {
    stack.item.id == Item::POTION.id
        && stack
            .get_data_component::<PotionContentsImpl>()
            .is_some_and(|contents| contents.potion_id == Some(i32::from(Potion::WATER.id)))
}

/// Vanilla `LayeredCauldronBlock.lowerFillLevel` target state.
fn lowered_state_id(block: &Block, current_level: u8) -> BlockStateId {
    if current_level <= 1 {
        Block::CAULDRON.default_state.id
    } else {
        layered_state_id(block, current_level - 1)
    }
}

fn content_collision_box(block_id: BlockId, state_id: BlockStateId) -> BoundingBox {
    let max_y = match block_id {
        BlockId::WATER_CAULDRON | BlockId::POWDER_SNOW_CAULDRON => {
            let level = WaterCauldronLikeProperties::from_state_id(state_id).level;
            (6.0 + 3.0 * f64::from(level)) / 16.0
        }
        BlockId::LAVA_CAULDRON => 15.0 / 16.0,
        _ => 4.0 / 16.0,
    };
    BoundingBox::new_array([0.125, 0.25, 0.125], [0.875, max_y, 0.875])
}

pub(crate) fn clean_shulker_box_copy(stack: &ItemStack) -> ItemStack {
    let mut cleaned = stack.copy_with_count(1);
    cleaned.item = &Item::SHULKER_BOX;
    cleaned
}

pub(crate) fn clean_banner_single_layer(stack: &ItemStack) -> Option<ItemStack> {
    if !stack.item.has_tag(&tag::Item::MINECRAFT_BANNERS) {
        return None;
    }
    let patterns = stack.get_data_component::<BannerPatternsImpl>()?;
    if patterns.layers.is_empty() {
        return None;
    }
    let mut remaining_layers = patterns.layers.clone();
    remaining_layers.pop();
    let mut cleaned = stack.copy_with_count(1);
    if remaining_layers.is_empty() {
        cleaned
            .patch
            .retain(|(id, _)| *id != DataComponent::BannerPatterns);
    } else {
        cleaned.set_data_component(BannerPatternsImpl {
            layers: remaining_layers,
        });
    }
    Some(cleaned)
}

pub(crate) fn remove_cauldron_dye(stack: &mut ItemStack) -> bool {
    if !stack
        .item
        .has_tag(&tag::Item::MINECRAFT_CAULDRON_CAN_REMOVE_DYE)
        || stack.get_data_component::<DyedColorImpl>().is_none()
    {
        return false;
    }
    if stack
        .item
        .defaults()
        .iter()
        .any(|(id, _)| *id == DataComponent::DyedColor)
    {
        stack.remove_data_component(DataComponent::DyedColor);
    } else {
        stack
            .patch
            .retain(|(id, _)| *id != DataComponent::DyedColor);
    }
    true
}

/// The fluid and how much of it a cauldron has, where 1000 fill it. Only fluids count.
pub(crate) fn fluid_in(state_id: BlockStateId) -> Option<(&'static str, u64)> {
    let block = state_id.to_block().id;
    let level = cauldron_level(block, state_id) as u64;
    match block {
        BlockId::CAULDRON => Some(("", 0)),
        BlockId::WATER_CAULDRON => Some(("minecraft:water", level * 1000 / 3)),
        BlockId::LAVA_CAULDRON => Some(("minecraft:lava", 1000)),
        _ => mod_content(state_id).map(|(fluid, level, highest)| {
            let part = level.unsigned_abs() * 1000 / highest.unsigned_abs().max(1);
            (fluid.name, u64::from(part))
        }),
    }
}

/// Fills or empties a cauldron, if it is as it was and no plugin is against it.
pub(crate) fn set_fluid(
    world: &Arc<World>,
    position: BlockPos,
    old: BlockStateId,
    content: &str,
) -> bool {
    let new = match content {
        "" => Block::CAULDRON.default_state.id,
        "minecraft:water" => layered_state_id(&Block::WATER_CAULDRON, 3),
        "minecraft:lava" => Block::LAVA_CAULDRON.default_state.id,
        _ => match Fluid::from_registry_key(content).and_then(full_of) {
            Some(full) => full,
            None => return false,
        },
    };
    let level = |state: BlockStateId| cauldron_level(state.to_block().id, state);
    let reason = CauldronChangeReason::Unknown;
    change_cauldron(
        world,
        position,
        old,
        level(old),
        level(new),
        new,
        reason,
        None,
    )
}

impl CauldronBlock {
    pub fn handle_precipitation(
        world: &Arc<World>,
        pos: &BlockPos,
        block_id: BlockId,
        state_id: BlockStateId,
        is_rain: bool,
    ) {
        let chance = if is_rain {
            RAIN_FILL_CHANCE
        } else {
            POWDER_SNOW_FILL_CHANCE
        };
        if rand::rng().random::<f32>() >= chance {
            return;
        }
        match block_id {
            BlockId::CAULDRON => {
                let target_block = if is_rain {
                    &Block::WATER_CAULDRON
                } else {
                    &Block::POWDER_SNOW_CAULDRON
                };
                if !change_cauldron(
                    world,
                    *pos,
                    state_id,
                    0,
                    1,
                    layered_state_id(target_block, 1),
                    CauldronChangeReason::NaturalFill,
                    None,
                ) {
                    return;
                }
                world.emit_game_event(GameEvent::BlockChange.name(), pos.to_centered_f64());
            }
            BlockId::WATER_CAULDRON if is_rain => {
                let level = WaterCauldronLikeProperties::from_state_id(state_id).level;
                if level < 3
                    && change_cauldron(
                        world,
                        *pos,
                        state_id,
                        i32::from(level),
                        i32::from(level + 1),
                        layered_state_id(&Block::WATER_CAULDRON, level + 1),
                        CauldronChangeReason::NaturalFill,
                        None,
                    )
                {
                    world.emit_game_event(GameEvent::BlockChange.name(), pos.to_centered_f64());
                }
            }
            BlockId::POWDER_SNOW_CAULDRON if !is_rain => {
                let level = WaterCauldronLikeProperties::from_state_id(state_id).level;
                if level < 3
                    && change_cauldron(
                        world,
                        *pos,
                        state_id,
                        i32::from(level),
                        i32::from(level + 1),
                        layered_state_id(&Block::POWDER_SNOW_CAULDRON, level + 1),
                        CauldronChangeReason::NaturalFill,
                        None,
                    )
                {
                    world.emit_game_event(GameEvent::BlockChange.name(), pos.to_centered_f64());
                }
            }
            _ => {}
        }
    }

    fn try_empty_bucket(
        world: &Arc<World>,
        pos: &BlockPos,
        player: &Arc<Player>,
        item_stack: &mut ItemStack,
        state_id: BlockStateId,
        new_state_id: BlockStateId,
        sound: Sound,
    ) -> BlockActionResult {
        let entity: Arc<dyn EntityBase> = Arc::clone(player) as Arc<dyn EntityBase>;
        if !change_cauldron(
            world,
            *pos,
            state_id,
            cauldron_level(Block::from_state_id(state_id).id, state_id),
            3,
            new_state_id,
            CauldronChangeReason::BucketEmpty,
            Some(entity),
        ) {
            return BlockActionResult::Pass;
        }
        let used_item_id = item_stack.item.id;
        create_filled_result(item_stack, player, ItemStack::new(1, &Item::BUCKET), true);
        player.increment_stat(
            StatisticCategory::Custom,
            CustomStatistic::FillCauldron as i32,
            1,
        );
        player.increment_stat(StatisticCategory::Used, i32::from(used_item_id), 1);
        world.play_sound(sound, SoundCategory::Blocks, &pos.to_f64());
        world.emit_game_event(GameEvent::FluidPlace.name(), pos.to_centered_f64());
        BlockActionResult::Success
    }

    fn try_fill_bucket(
        world: &Arc<World>,
        pos: &BlockPos,
        player: &Arc<Player>,
        item_stack: &mut ItemStack,
        block_id: BlockId,
        state_id: BlockStateId,
    ) -> BlockActionResult {
        let (filled_item, sound) = match block_id {
            BlockId::WATER_CAULDRON
                if WaterCauldronLikeProperties::from_state_id(state_id).level == 3 =>
            {
                (&Item::WATER_BUCKET, Sound::ItemBucketFill)
            }
            BlockId::LAVA_CAULDRON => (&Item::LAVA_BUCKET, Sound::ItemBucketFillLava),
            BlockId::POWDER_SNOW_CAULDRON
                if WaterCauldronLikeProperties::from_state_id(state_id).level == 3 =>
            {
                (&Item::POWDER_SNOW_BUCKET, Sound::ItemBucketFillPowderSnow)
            }
            _ => {
                let content = mod_content(state_id);
                let content = content.filter(|(_, level, highest)| level == highest);
                let source = content.and_then(|(fluid, ..)| fluid.liquid_block_source);
                match source.and_then(mod_fluids::bucket_of) {
                    Some(bucket) => (bucket, get_fill_sound(bucket)),
                    None => return BlockActionResult::PassToDefaultBlockAction,
                }
            }
        };
        let entity: Arc<dyn EntityBase> = Arc::clone(player) as Arc<dyn EntityBase>;
        if !change_cauldron(
            world,
            *pos,
            state_id,
            3,
            0,
            Block::CAULDRON.default_state.id,
            CauldronChangeReason::BucketFill,
            Some(entity),
        ) {
            return BlockActionResult::Pass;
        }
        create_filled_result(item_stack, player, ItemStack::new(1, filled_item), true);
        player.increment_stat(
            StatisticCategory::Custom,
            CustomStatistic::UseCauldron as i32,
            1,
        );
        player.increment_stat(StatisticCategory::Used, i32::from(Item::BUCKET.id), 1);
        world.play_sound(sound, SoundCategory::Blocks, &pos.to_f64());
        world.emit_game_event(GameEvent::FluidPickup.name(), pos.to_centered_f64());
        BlockActionResult::Success
    }

    fn interact_empty_cauldron(
        world: &Arc<World>,
        pos: &BlockPos,
        player: &Arc<Player>,
        item_stack: &mut ItemStack,
        state_id: BlockStateId,
    ) -> BlockActionResult {
        if !is_water_potion(item_stack) {
            return BlockActionResult::PassToDefaultBlockAction;
        }
        let entity: Arc<dyn EntityBase> = Arc::clone(player) as Arc<dyn EntityBase>;
        if !change_cauldron(
            world,
            *pos,
            state_id,
            0,
            1,
            layered_state_id(&Block::WATER_CAULDRON, 1),
            CauldronChangeReason::BottleEmpty,
            Some(entity),
        ) {
            return BlockActionResult::Pass;
        }
        create_filled_result(
            item_stack,
            player,
            ItemStack::new(1, &Item::GLASS_BOTTLE),
            true,
        );
        player.increment_stat(
            StatisticCategory::Custom,
            CustomStatistic::UseCauldron as i32,
            1,
        );
        player.increment_stat(StatisticCategory::Used, i32::from(Item::POTION.id), 1);
        world.play_sound(Sound::ItemBottleEmpty, SoundCategory::Blocks, &pos.to_f64());
        world.emit_game_event(GameEvent::FluidPlace.name(), pos.to_centered_f64());
        BlockActionResult::Success
    }

    fn interact_water_cauldron(
        world: &Arc<World>,
        pos: &BlockPos,
        player: &Arc<Player>,
        item_stack: &mut ItemStack,
        state_id: BlockStateId,
        level: u8,
    ) -> BlockActionResult {
        let item_id = item_stack.item.id;
        let entity = || -> Arc<dyn EntityBase> { Arc::clone(player) as Arc<dyn EntityBase> };

        if item_id == Item::GLASS_BOTTLE.id {
            if !change_cauldron(
                world,
                *pos,
                state_id,
                i32::from(level),
                i32::from(level - 1),
                lowered_state_id(&Block::WATER_CAULDRON, level),
                CauldronChangeReason::BottleFill,
                Some(entity()),
            ) {
                return BlockActionResult::Pass;
            }
            create_filled_result(item_stack, player, water_bottle(), true);
            player.increment_stat(
                StatisticCategory::Custom,
                CustomStatistic::UseCauldron as i32,
                1,
            );
            player.increment_stat(StatisticCategory::Used, i32::from(Item::GLASS_BOTTLE.id), 1);
            world.emit_game_event(GameEvent::BlockChange.name(), pos.to_centered_f64());
            world.play_sound(Sound::ItemBottleFill, SoundCategory::Blocks, &pos.to_f64());
            world.emit_game_event(GameEvent::FluidPickup.name(), pos.to_centered_f64());
            return BlockActionResult::Success;
        }

        if item_id == Item::POTION.id {
            if level >= 3 || !is_water_potion(item_stack) {
                return BlockActionResult::PassToDefaultBlockAction;
            }
            if !change_cauldron(
                world,
                *pos,
                state_id,
                i32::from(level),
                i32::from(level + 1),
                layered_state_id(&Block::WATER_CAULDRON, level + 1),
                CauldronChangeReason::BottleEmpty,
                Some(entity()),
            ) {
                return BlockActionResult::Pass;
            }
            create_filled_result(
                item_stack,
                player,
                ItemStack::new(1, &Item::GLASS_BOTTLE),
                true,
            );
            player.increment_stat(
                StatisticCategory::Custom,
                CustomStatistic::UseCauldron as i32,
                1,
            );
            player.increment_stat(StatisticCategory::Used, i32::from(Item::POTION.id), 1);
            world.play_sound(Sound::ItemBottleEmpty, SoundCategory::Blocks, &pos.to_f64());
            world.emit_game_event(GameEvent::FluidPlace.name(), pos.to_centered_f64());
            return BlockActionResult::Success;
        }

        Self::try_clean_water_cauldron_item(world, pos, player, item_stack, state_id, level)
    }

    fn try_clean_water_cauldron_item(
        world: &Arc<World>,
        pos: &BlockPos,
        player: &Arc<Player>,
        item_stack: &mut ItemStack,
        state_id: BlockStateId,
        level: u8,
    ) -> BlockActionResult {
        let entity = || -> Arc<dyn EntityBase> { Arc::clone(player) as Arc<dyn EntityBase> };

        if item_stack.item.has_tag(&tag::Item::MINECRAFT_SHULKER_BOXES)
            && item_stack.item.id != Item::SHULKER_BOX.id
        {
            if !change_cauldron(
                world,
                *pos,
                state_id,
                i32::from(level),
                i32::from(level - 1),
                lowered_state_id(&Block::WATER_CAULDRON, level),
                CauldronChangeReason::Unknown,
                Some(entity()),
            ) {
                return BlockActionResult::Pass;
            }
            let cleaned = clean_shulker_box_copy(item_stack);
            create_filled_result(item_stack, player, cleaned, false);
            player.increment_stat(
                StatisticCategory::Custom,
                CustomStatistic::CleanShulkerBox as i32,
                1,
            );
            world.emit_game_event(GameEvent::BlockChange.name(), pos.to_centered_f64());
            return BlockActionResult::Success;
        }

        if let Some(cleaned_banner) = clean_banner_single_layer(item_stack) {
            if !change_cauldron(
                world,
                *pos,
                state_id,
                i32::from(level),
                i32::from(level - 1),
                lowered_state_id(&Block::WATER_CAULDRON, level),
                CauldronChangeReason::Unknown,
                Some(entity()),
            ) {
                return BlockActionResult::Pass;
            }
            create_filled_result(item_stack, player, cleaned_banner, false);
            player.increment_stat(
                StatisticCategory::Custom,
                CustomStatistic::CleanBanner as i32,
                1,
            );
            world.emit_game_event(GameEvent::BlockChange.name(), pos.to_centered_f64());
            return BlockActionResult::Success;
        }

        if item_stack
            .item
            .has_tag(&tag::Item::MINECRAFT_CAULDRON_CAN_REMOVE_DYE)
            && item_stack.get_data_component::<DyedColorImpl>().is_some()
        {
            if !change_cauldron(
                world,
                *pos,
                state_id,
                i32::from(level),
                i32::from(level - 1),
                lowered_state_id(&Block::WATER_CAULDRON, level),
                CauldronChangeReason::Unknown,
                Some(entity()),
            ) {
                return BlockActionResult::Pass;
            }
            remove_cauldron_dye(item_stack);
            player.increment_stat(
                StatisticCategory::Custom,
                CustomStatistic::CleanArmor as i32,
                1,
            );
            world.emit_game_event(GameEvent::BlockChange.name(), pos.to_centered_f64());
            return BlockActionResult::Success;
        }

        BlockActionResult::PassToDefaultBlockAction
    }
}

/// What packs and mods let items do at cauldrons. Each item has a list, and the first use that
/// fits counts.
const USES_MAP: &str = "pumpkin:cauldron_uses";

#[derive(Deserialize)]
struct CauldronUse {
    /// The cauldron that it works at.
    #[serde(rename = "in")]
    cauldron: String,
    /// How full that has to be.
    #[serde(default)]
    min_level: i32,
    /// The cauldron after it, or the same one.
    becomes: Option<String>,
    /// How full it is after it, or as before.
    level: Option<i32>,
    /// What the player gets for the item.
    gives: Option<String>,
    #[serde(default = "one")]
    count: u8,
    sound: Option<String>,
}

const fn one() -> u8 {
    1
}

impl CauldronUse {
    /// The state and the level after it, if it works at this cauldron.
    fn result(&self, state_id: BlockStateId, old_level: i32) -> Option<(BlockStateId, i32)> {
        let block = state_id.to_block();
        if old_level < self.min_level || *Block::from_name(&self.cauldron)? != *block {
            return None;
        }
        let level = self.level.unwrap_or(old_level);
        let state = match &self.becomes {
            Some(name) => Block::from_name(name)?.default_state.id,
            None => state_id,
        };
        Some((with_level(state, level), level))
    }
}

/// Nothing if no pack or mod says what the item does here.
fn use_from_map(args: &mut UseWithItemArgs<'_>, state_id: BlockStateId) -> Option<bool> {
    let uses = data_maps::value(RegistryKey::Item, USES_MAP, args.item_stack.item.id)?;
    let uses: Vec<CauldronUse> = serde_json::from_value(uses).ok()?;
    let old_level = cauldron_level(args.block.id, state_id);
    let (own, (state, level)) = uses
        .iter()
        .find_map(|own| Some((own, own.result(state_id, old_level)?)))?;
    let entity: Arc<dyn EntityBase> = Arc::clone(args.player) as Arc<dyn EntityBase>;
    let reason = CauldronChangeReason::Unknown;
    let position = *args.position;
    if state != state_id
        && !change_cauldron(
            args.world,
            position,
            state_id,
            old_level,
            level,
            state,
            reason,
            Some(entity),
        )
    {
        return Some(false);
    }
    match own.gives.as_deref().and_then(Item::from_registry_key) {
        Some(item) => {
            let result = ItemStack::new(own.count, item);
            create_filled_result(args.item_stack, args.player, result, false);
        }
        None => args
            .item_stack
            .decrement_unless_creative(args.player.gamemode.load(), 1),
    }
    let use_statistic = CustomStatistic::UseCauldron as i32;
    args.player
        .increment_stat(StatisticCategory::Custom, use_statistic, 1);
    let sound = own.sound.as_deref();
    let sound = sound.map(|name| name.strip_prefix("minecraft:").unwrap_or(name));
    if let Some(sound) = sound.and_then(Sound::from_name) {
        args.world
            .play_sound(sound, SoundCategory::Blocks, &position.to_f64());
    }
    args.world
        .emit_game_event(GameEvent::BlockChange.name(), position.to_centered_f64());
    Some(true)
}

impl BlockBehaviour for CauldronBlock {
    fn use_with_item(&self, mut args: UseWithItemArgs<'_>) -> BlockActionResult {
        let state_id = args.world.get_block_state_id(args.position);
        match use_from_map(&mut args, state_id) {
            Some(true) => return BlockActionResult::Success,
            Some(false) => return BlockActionResult::Pass,
            None => {}
        }
        let item_id = args.item_stack.item.id;
        let block_id = args.block.id;

        if item_id == Item::WATER_BUCKET.id {
            return Self::try_empty_bucket(
                args.world,
                args.position,
                args.player,
                args.item_stack,
                state_id,
                layered_state_id(&Block::WATER_CAULDRON, 3),
                Sound::ItemBucketEmpty,
            );
        }
        if item_id == Item::LAVA_BUCKET.id {
            if is_under_water(args.world, args.position) {
                return BlockActionResult::Consume;
            }
            return Self::try_empty_bucket(
                args.world,
                args.position,
                args.player,
                args.item_stack,
                state_id,
                Block::LAVA_CAULDRON.default_state.id,
                Sound::ItemBucketEmptyLava,
            );
        }
        if item_id == Item::POWDER_SNOW_BUCKET.id {
            if is_under_water(args.world, args.position) {
                return BlockActionResult::Consume;
            }
            return Self::try_empty_bucket(
                args.world,
                args.position,
                args.player,
                args.item_stack,
                state_id,
                layered_state_id(&Block::POWDER_SNOW_CAULDRON, 3),
                Sound::ItemBucketEmptyPowderSnow,
            );
        }
        if let Some(fluid) = mod_fluids::in_bucket(args.item_stack.item)
            && let Some(full) = full_of(fluid)
        {
            if *fluid.example() == Fluid::LAVA && is_under_water(args.world, args.position) {
                return BlockActionResult::Consume;
            }
            let sound = get_empty_sound(args.item_stack.item);
            return Self::try_empty_bucket(
                args.world,
                args.position,
                args.player,
                args.item_stack,
                state_id,
                full,
                sound,
            );
        }
        if item_id == Item::BUCKET.id {
            return Self::try_fill_bucket(
                args.world,
                args.position,
                args.player,
                args.item_stack,
                block_id,
                state_id,
            );
        }

        if block_id == BlockId::CAULDRON {
            return Self::interact_empty_cauldron(
                args.world,
                args.position,
                args.player,
                args.item_stack,
                state_id,
            );
        }

        if block_id == BlockId::WATER_CAULDRON {
            let level = WaterCauldronLikeProperties::from_state_id(state_id).level;
            if level > 0 {
                return Self::interact_water_cauldron(
                    args.world,
                    args.position,
                    args.player,
                    args.item_stack,
                    state_id,
                    level,
                );
            }
        }

        BlockActionResult::PassToDefaultBlockAction
    }

    fn get_inside_collision_shape(&self, args: GetInsideCollisionShapeArgs<'_>) -> BoundingBox {
        content_collision_box(args.block.id, args.state.id)
    }

    fn on_entity_collision(&self, args: OnEntityCollisionArgs<'_>) {
        let content_box =
            content_collision_box(args.block.id, args.state.id).at_pos(*args.position);
        let base_entity = args.entity.get_entity();
        if !base_entity.bounding_box.load().intersects(&content_box) {
            return;
        }

        match args.block.id {
            BlockId::WATER_CAULDRON | BlockId::POWDER_SNOW_CAULDRON => {
                if args.entity.is_on_fire() {
                    let may_interact = args.entity.get_player().is_some()
                        || args.world.may_grief(args.entity.get_entity());
                    if may_interact {
                        let level = WaterCauldronLikeProperties::from_state_id(args.state.id).level;
                        let entity_arc = args
                            .world
                            .get_entity_by_id(base_entity.entity_id)
                            .or_else(|| {
                                args.entity
                                    .get_player()
                                    .and_then(|p| args.world.get_player_by_id(p.entity_id()))
                                    .map(|p| p as Arc<dyn EntityBase>)
                            });
                        // Powder snow cauldrons melt into a lowered water cauldron when extinguishing fire.
                        if change_cauldron(
                            args.world,
                            *args.position,
                            args.state.id,
                            i32::from(level),
                            i32::from(level.saturating_sub(1)),
                            lowered_state_id(&Block::WATER_CAULDRON, level),
                            CauldronChangeReason::Extinguish,
                            entity_arc,
                        ) {
                            args.world.emit_game_event(
                                GameEvent::BlockChange.name(),
                                args.position.to_centered_f64(),
                            );
                        }
                    }
                }
                base_entity.extinguish();
            }
            BlockId::LAVA_CAULDRON => {
                base_entity.set_frozen_ticks(0);
                if !base_entity.is_fire_immune() {
                    args.entity.set_on_fire_by_block(15.0, &|| *args.position);
                    if args.entity.damage(args.entity, 4.0, DamageType::LAVA) {
                        let pitch = 2.0 + rand::rng().random::<f32>() * 0.4;
                        args.entity
                            .play_entity_sound(Sound::EntityGenericBurn, 0.4, pitch);
                    }
                }
            }
            _ => {}
        }
    }

    fn on_scheduled_tick(&self, args: OnScheduledTickArgs<'_>) {
        let Some(fluid) = cauldron_drip_fluid(args.world, args.position) else {
            return;
        };
        let state_id = args.world.get_block_state_id(args.position);
        match (args.block.id, fluid) {
            (_, CauldronDripFluid::Mod(fluid)) => {
                drip_into(args.world, args.position, state_id, fluid);
            }
            (BlockId::CAULDRON, CauldronDripFluid::Water) => {
                if !change_cauldron(
                    args.world,
                    *args.position,
                    state_id,
                    0,
                    1,
                    layered_state_id(&Block::WATER_CAULDRON, 1),
                    CauldronChangeReason::NaturalFill,
                    None,
                ) {
                    return;
                }
                args.world.emit_game_event(
                    GameEvent::BlockChange.name(),
                    args.position.to_centered_f64(),
                );
                args.world.sync_world_event(
                    WorldEvent::SoundDripWaterIntoCauldron,
                    *args.position,
                    0,
                );
            }
            (BlockId::CAULDRON, CauldronDripFluid::Lava) => {
                if !change_cauldron(
                    args.world,
                    *args.position,
                    state_id,
                    0,
                    3,
                    Block::LAVA_CAULDRON.default_state.id,
                    CauldronChangeReason::NaturalFill,
                    None,
                ) {
                    return;
                }
                args.world.emit_game_event(
                    GameEvent::BlockChange.name(),
                    args.position.to_centered_f64(),
                );
                args.world.sync_world_event(
                    WorldEvent::SoundDripLavaIntoCauldron,
                    *args.position,
                    0,
                );
            }
            (BlockId::WATER_CAULDRON, CauldronDripFluid::Water) => {
                let level = WaterCauldronLikeProperties::from_state_id(state_id).level;
                if level >= 3
                    || !change_cauldron(
                        args.world,
                        *args.position,
                        state_id,
                        i32::from(level),
                        i32::from(level + 1),
                        layered_state_id(&Block::WATER_CAULDRON, level + 1),
                        CauldronChangeReason::NaturalFill,
                        None,
                    )
                {
                    return;
                }
                args.world.emit_game_event(
                    GameEvent::BlockChange.name(),
                    args.position.to_centered_f64(),
                );
                args.world.sync_world_event(
                    WorldEvent::SoundDripWaterIntoCauldron,
                    *args.position,
                    0,
                );
            }
            _ => {}
        }
    }

    fn get_comparator_output(&self, args: GetComparatorOutputArgs<'_>) -> Option<u8> {
        match args.block.id {
            BlockId::WATER_CAULDRON | BlockId::POWDER_SNOW_CAULDRON => {
                let state_id = args.world.get_block_state_id(args.position);
                let props = WaterCauldronLikeProperties::from_state_id(state_id);
                Some(props.level)
            }
            BlockId::LAVA_CAULDRON => Some(3),
            _ => Some(0),
        }
    }

    fn is_pathfindable(&self, _state: &BlockState, _computation_type: PathComputationType) -> bool {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::block::mod_block::tests::add_test_blocks;
    use crate::test_support::TestWorld;
    use crate::{
        plugin::{BoxFuture, EventPriority, EventRwHandler},
        server::Server,
        test_support::TestServer,
    };
    use pumpkin_data::block_properties::{PointedDripstoneLikeProperties, VerticalDirection};
    use pumpkin_data::data_component_impl::{
        BannerPatternHolder, BannerPatternLayer, CustomNameImpl,
    };
    use pumpkin_data::dimension::Dimension;
    use pumpkin_data::dye_color::DyeColor;
    use pumpkin_util::text::TextComponent;
    use pumpkin_world::chunk::ChunkData;

    #[test]
    fn a_cauldron_holds_a_fluid_of_a_mod() {
        add_test_blocks();
        let world = TestWorld::new();
        let place = BlockPos::new(5, 70, 5);
        let chunk = ChunkData::empty_sync(0, 0);
        world
            .level
            .loaded_chunks
            .insert(place.chunk_position(), chunk);
        let set = |position: &BlockPos, state| {
            world.set_block_state(position, state, BlockFlags::FORCE_STATE);
        };
        let empty = Block::CAULDRON.default_state.id;
        set(&place, empty);
        let content = || fluid_in(world.get_block_state_id(&place));
        assert!(set_fluid(&world, place, empty, "test:oil"));
        assert_eq!(content(), Some(("test:oil", 1000)));
        let full = world.get_block_state_id(&place);
        assert!(set_fluid(&world, place, full, ""));

        // One drop after the other.
        let mut tip = PointedDripstoneLikeProperties::default(&Block::POINTED_DRIPSTONE);
        tip.vertical_direction = VerticalDirection::Down;
        set(
            &place.up_height(4),
            Block::from_name("test:oil").unwrap().default_state.id,
        );
        set(&place.up_height(3), Block::STONE.default_state.id);
        set(
            &place.up_height(2),
            tip.to_state_id(&Block::POINTED_DRIPSTONE),
        );
        for amount in [333, 666, 1000, 1000] {
            CauldronBlock.on_scheduled_tick(OnScheduledTickArgs {
                world: &world,
                block: world.get_block(&place),
                state_id: world.get_block_state_id(&place),
                position: &place,
            });
            assert_eq!(content(), Some(("test:oil", amount)));
        }
    }

    #[test]
    fn a_pack_says_what_an_item_does_at_a_cauldron() -> Result<(), serde_json::Error> {
        let own: CauldronUse = serde_json::from_str(
            r#"{"in": "water_cauldron", "min_level": 2, "level": 1, "gives": "minecraft:clay"}"#,
        )?;
        let state = |level| layered_state_id(&Block::WATER_CAULDRON, level);
        assert_eq!(own.result(state(3), 3), Some((state(1), 1)));
        assert_eq!(own.result(state(1), 1), None);
        assert_eq!(own.result(Block::LAVA_CAULDRON.default_state.id, 3), None);
        let fills = r#"{"in": "cauldron", "becomes": "water_cauldron", "level": 2}"#;
        let fills: CauldronUse = serde_json::from_str(fills)?;
        let empty = Block::CAULDRON.default_state.id;
        assert_eq!(fills.result(empty, 0), Some((state(2), 2)));
        Ok(())
    }

    #[test]
    fn a_cauldron_has_the_closest_level() {
        let full = layered_state_id(&Block::WATER_CAULDRON, 3);
        let lava = Block::LAVA_CAULDRON.default_state.id;
        assert_eq!(
            with_level(full, 2),
            layered_state_id(&Block::WATER_CAULDRON, 2)
        );
        assert_eq!(with_level(full, 9), full);
        assert_eq!(with_level(full, 0), Block::CAULDRON.default_state.id);
        assert_eq!(with_level(lava, 1), lava);
    }

    struct SetLevel(i32);

    impl EventRwHandler<CauldronLevelChangeEvent> for SetLevel {
        fn handle<'a>(
            &'a self,
            _: &'a Arc<Server>,
            event: &'a mut CauldronLevelChangeEvent,
        ) -> BoxFuture<'a, ()> {
            Box::pin(async move { event.new_level = self.0 })
        }
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_plugin_can_change_the_new_level() {
        let empty = Block::CAULDRON.default_state.id;
        let lava = Block::LAVA_CAULDRON.default_state.id;
        let water = |level| layered_state_id(&Block::WATER_CAULDRON, level);
        // The level the plugin sets, the state before, the usual next state and the expected one.
        for (level, old, new, expected) in [
            (3, empty, water(1), water(3)),
            (9, water(1), water(2), water(3)),
            (0, water(1), water(2), empty),
            (2, water(1), empty, water(2)),
            (2, empty, lava, lava),
        ] {
            let server = TestServer::new();
            let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
            let pos = BlockPos::new(8, 64, 8);
            world
                .level
                .loaded_chunks
                .insert(pos.chunk_position(), ChunkData::empty_sync(0, 0));
            server.plugin_manager.register_blocking(
                Arc::new(SetLevel(level)),
                EventPriority::Normal,
                None,
            );
            world.set_block_state(&pos, old, BlockFlags::empty());
            let old_level = cauldron_level(Block::from_state_id(old).id, old);
            let new_level = cauldron_level(Block::from_state_id(new).id, new);
            let reason = CauldronChangeReason::Unknown;
            assert!(change_cauldron(
                &world, pos, old, old_level, new_level, new, reason, None
            ));
            assert_eq!(world.get_block_state_id(&pos), expected);
        }
    }

    #[test]
    fn water_potion_detection_rejects_non_water_potions() {
        let water = water_bottle();
        assert!(is_water_potion(&water));

        let mut healing = ItemStack::new(1, &Item::POTION);
        healing.set_data_component(PotionContentsImpl {
            potion_id: Some(i32::from(Potion::HEALING.id)),
            custom_color: None,
            custom_effects: Vec::new(),
            custom_name: None,
        });
        assert!(!is_water_potion(&healing));
    }

    #[test]
    fn banner_cleaning_ignores_blank_banners_and_pops_one_layer_at_a_time() {
        let blank = ItemStack::new(1, &Item::WHITE_BANNER);
        assert!(clean_banner_single_layer(&blank).is_none());

        let mut patterned = ItemStack::new(2, &Item::WHITE_BANNER);
        patterned.set_data_component(BannerPatternsImpl {
            layers: vec![
                BannerPatternLayer {
                    pattern: BannerPatternHolder::Reference(
                        pumpkin_data::banner_pattern::BannerPattern::StripeBottom,
                    ),
                    color: DyeColor::Red,
                },
                BannerPatternLayer {
                    pattern: BannerPatternHolder::Reference(
                        pumpkin_data::banner_pattern::BannerPattern::Cross,
                    ),
                    color: DyeColor::Blue,
                },
            ],
        });

        let after_first = clean_banner_single_layer(&patterned).expect("two-layer banner cleans");
        assert_eq!(after_first.item_count, 1);
        let first_layers = &after_first
            .get_data_component::<BannerPatternsImpl>()
            .expect("patterns component present")
            .layers;
        assert_eq!(first_layers.len(), 1);
        assert_eq!(
            first_layers[0].pattern,
            BannerPatternHolder::Reference(
                pumpkin_data::banner_pattern::BannerPattern::StripeBottom
            )
        );

        let after_second =
            clean_banner_single_layer(&after_first).expect("one-layer banner cleans");
        assert!(
            after_second.are_items_and_components_equal(&blank),
            "fully cleaned banner should stack with blank banners"
        );
    }

    #[test]
    fn shulker_box_cleaning_preserves_components_and_single_count() {
        let mut dyed = ItemStack::new(2, &Item::RED_SHULKER_BOX);
        dyed.set_data_component(CustomNameImpl {
            name: TextComponent::text("Loot"),
        });

        let cleaned = clean_shulker_box_copy(&dyed);
        assert_eq!(cleaned.item.id, Item::SHULKER_BOX.id);
        assert_eq!(cleaned.item_count, 1);
        assert!(cleaned.get_data_component::<CustomNameImpl>().is_some());
    }

    #[test]
    fn remove_dye_checks_tag_and_restores_clean_patch() {
        let clean_helmet = ItemStack::new(1, &Item::LEATHER_HELMET);
        let mut dyed_helmet = ItemStack::new(1, &Item::LEATHER_HELMET);
        dyed_helmet.set_data_component(DyedColorImpl { rgb: 0xFF0000 });

        assert!(remove_cauldron_dye(&mut dyed_helmet));
        assert!(dyed_helmet.are_items_and_components_equal(&clean_helmet));
        assert!(!remove_cauldron_dye(&mut dyed_helmet));
    }
}
