use pumpkin_data::BlockStateId;
use pumpkin_data::block_properties::HorizontalAxis;
use pumpkin_data::dimension::Dimension;
use pumpkin_data::environment_attribute::EnvironmentAttribute;
use pumpkin_data::fluid::Fluid;
use pumpkin_data::tag::{self, Taggable};
use pumpkin_data::{Block, BlockDirection, BlockId};
use pumpkin_macros::pumpkin_block;
use pumpkin_util::math::position::BlockPos;
use pumpkin_util::math::vector3::Vector3;
use pumpkin_world::tick::TickPriority;
use pumpkin_world::world::{BlockAccessor, BlockFlags};
use rand::RngExt;
use std::sync::Arc;

use crate::block::blocks::tnt::TNTBlock;
use crate::block::{
    BlockBehaviour, CanPlaceAtArgs, GetStateForNeighborUpdateArgs, OnEntityCollisionArgs,
    OnScheduledTickArgs, PlacedArgs,
};
use crate::plugin::api::events::world::portal_create::{PortalCreateEvent, PortalType};
use crate::world::World;
use crate::world::portal::nether::NetherPortal;

type FireProperties = pumpkin_data::block_properties::FireLikeProperties;

use super::FireBlockBase;

#[pumpkin_block("minecraft:fire")]
pub struct FireBlock;

impl FireBlock {
    #[must_use]
    pub fn get_fire_tick_delay() -> i32 {
        30 + rand::rng().random_range(0..10)
    }

    /// `side` is the one that the fire is at.
    fn is_flammable(id: BlockStateId, side: BlockDirection) -> bool {
        let block = id.to_block();

        if block.is_waterlogged(id) {
            return false;
        }

        block.burning(id, side).is_some_and(|f| f.burn_chance > 0)
    }

    fn are_blocks_around_flammable(block_accessor: &dyn BlockAccessor, pos: &BlockPos) -> bool {
        for direction in BlockDirection::all() {
            let neighbor_pos = pos.offset(direction.to_offset());
            let state_id = block_accessor.get_block_state_id(&neighbor_pos);
            if Self::is_flammable(state_id, direction.opposite()) {
                return true;
            }
        }
        false
    }

    pub fn get_state_for_position(
        &self,
        world: &World,
        block: &Block,
        pos: &BlockPos,
    ) -> BlockStateId {
        let down_pos = pos.down();
        let down_state = world.get_block_state(&down_pos);
        if Self::is_flammable(down_state.id, BlockDirection::Up)
            || down_state.is_side_solid(BlockDirection::Up)
        {
            return block.default_state.id;
        }
        let mut fire_props = FireProperties::from_state_id(block.default_state.id);
        for direction in BlockDirection::all() {
            let neighbor_pos = pos.offset(direction.to_offset());
            let neighbor_state_id = world.get_block_state_id(&neighbor_pos);
            if Self::is_flammable(neighbor_state_id, direction.opposite()) {
                match direction {
                    BlockDirection::North => fire_props.north = true,
                    BlockDirection::South => fire_props.south = true,
                    BlockDirection::East => fire_props.east = true,
                    BlockDirection::West => fire_props.west = true,
                    BlockDirection::Up => fire_props.up = true,
                    BlockDirection::Down => {}
                }
            }
        }
        fire_props.to_state_id(block)
    }

    /// Whether the data map `pumpkin:eternal_fire` keeps fire on top of this state burning.
    fn burns_forever(state: BlockStateId) -> bool {
        let own = pumpkin_data::data_maps::state_value("pumpkin:eternal_fire", state);
        own.is_some_and(|own| own == true)
    }

    // Used for spreading fire
    pub fn get_burn_chance(&self, world: &Arc<World>, pos: &BlockPos) -> i32 {
        let block_state = world.get_block_state(pos);
        if !block_state.is_air() {
            return 0;
        }
        let mut total_burn_chance = 0;

        for dir in BlockDirection::all() {
            let (neighbor_block, neighbor) =
                world.get_block_and_state(&pos.offset(dir.to_offset()));
            if *world.get_fluid(&pos.offset(dir.to_offset())) != Fluid::EMPTY {
                continue; // Skip if there is a fluid
            }
            if let Some(flammable) = neighbor_block.burning(neighbor.id, dir.opposite()) {
                total_burn_chance = total_burn_chance.max(i32::from(flammable.spread_chance));
            }
        }

        total_burn_chance
    }

    fn is_near_rain(world: &World, pos: &BlockPos) -> bool {
        world.is_raining_at(pos)
            || world.is_raining_at(&pos.west())
            || world.is_raining_at(&pos.east())
            || world.is_raining_at(&pos.north())
            || world.is_raining_at(&pos.south())
    }

    // Get burn odds for a block, used in try_spreading_fire
    fn get_burn_odds(block: &Block, state: BlockStateId, side: BlockDirection) -> i32 {
        block
            .burning(state, side)
            .map_or(0, |f| f.burn_chance.into())
    }

    fn is_increased_burnout_biome(world: &World, pos: &BlockPos) -> bool {
        world
            .environment_attributes()
            .get_value_bool(EnvironmentAttribute::GameplayIncreasedFireBurnout, pos)
    }

    fn try_spreading_fire(
        &self,
        world: &Arc<World>,
        pos: &BlockPos,
        side: BlockDirection,
        chance: i32,
        age: u8,
    ) {
        let state_id = world.get_block_state_id(pos);
        let block = state_id.to_block();
        if block.is_waterlogged(state_id) {
            return;
        }
        let odds = Self::get_burn_odds(block, state_id, side);
        if rand::rng().random_range(0..chance) < odds {
            let event = crate::plugin::api::events::block::block_burn::BlockBurnEvent {
                world: world.clone(),
                igniting_block: &Block::FIRE,
                block,
                block_pos: *pos,
                cancelled: false,
            };
            if world.fire_block_event(pos, block, event).is_none() {
                return;
            }
            let old_block = block;
            if rand::rng().random_range(0..(age + 10) as i32) < 5
                && !Self::is_near_rain(world.as_ref(), pos)
            {
                let new_age = (age + (rand::rng().random_range(0..5) / 4)).min(15) as u8;
                let fire = self.get_state_for_position(world.as_ref(), &Block::FIRE, pos);
                let mut fire_props = FireProperties::from_state_id(fire);
                fire_props.age = new_age;
                let new_state_id = fire_props.to_state_id(&Block::FIRE);
                world.set_block_state(pos, new_state_id, BlockFlags::NOTIFY_ALL);
            } else {
                world.set_block_state(pos, Block::AIR.default_state.id, BlockFlags::NOTIFY_ALL);
            }

            // The TNT was already replaced above, so `prime` would find no TNT here.
            if old_block.id.kind() == BlockId::TNT {
                TNTBlock::spawn_primed(world, pos, state_id, None);
            }
        }
    }
}

impl FireBlock {
    fn burn_out(world: &Arc<World>, pos: &BlockPos, flags: BlockFlags) {
        if world.may_block_fade(pos) {
            world.set_block_state(pos, Block::AIR.default_state.id, flags);
        }
    }
}

impl BlockBehaviour for FireBlock {
    fn placed(&self, args: PlacedArgs<'_>) {
        if args.old_state_id == args.state_id {
            // Already a fire
            return;
        }

        let dimension = &args.world.dimension;
        // First lets check if we are in OverWorld or Nether, its not possible to place an Nether portal in other dimensions in Vanilla
        if (dimension == &Dimension::OVERWORLD || dimension == &Dimension::THE_NETHER)
            && let Some(portal) =
                NetherPortal::get_new_portal(args.world, args.position, HorizontalAxis::X)
            && !args
                .world
                .cancelled_by_plugin(|| PortalCreateEvent::new(*args.position, PortalType::Nether))
        {
            portal.create(args.world);
            return;
        }

        args.world.schedule_block_tick(
            args.block,
            *args.position,
            Self::get_fire_tick_delay() as u8,
            TickPriority::Normal,
        );
    }

    fn on_entity_collision(&self, args: OnEntityCollisionArgs<'_>) {
        FireBlockBase::apply_fire_collision(&args, false);
    }

    fn get_state_for_neighbor_update(
        &self,
        args: GetStateForNeighborUpdateArgs<'_>,
    ) -> BlockStateId {
        if self.can_place_at(CanPlaceAtArgs {
            server: None,
            world: Some(args.world),
            block_accessor: args.world,
            block: &Block::FIRE,
            state: Block::FIRE.default_state,
            position: args.position,
            direction: None,
            player: None,
            place_context: None,
        }) {
            let age = FireProperties::from_state_id(args.state_id).age;
            let state_id = self.get_state_for_position(args.world, args.block, args.position);
            let mut props = FireProperties::from_state_id(state_id);
            props.age = age;
            props.to_state_id(args.block)
        } else {
            Block::AIR.default_state.id
        }
    }

    fn can_place_at(&self, args: CanPlaceAtArgs<'_>) -> bool {
        let state = args.block_accessor.get_block_state(&args.position.down());
        if state.is_side_solid(BlockDirection::Up) {
            return true;
        }
        Self::are_blocks_around_flammable(args.block_accessor, args.position)
    }

    #[expect(clippy::too_many_lines)]
    fn on_scheduled_tick(&self, args: OnScheduledTickArgs<'_>) {
        let (world, block, pos) = (args.world, args.block, args.position);

        // Schedule next tick first
        world.schedule_block_tick(
            block,
            *pos,
            Self::get_fire_tick_delay() as u8,
            TickPriority::Normal,
        );

        // Check if fire can survive
        if !self.can_place_at(CanPlaceAtArgs {
            server: None,
            world: Some(world),
            block_accessor: world.as_ref(),
            block,
            state: block.default_state,
            position: pos,
            direction: None,
            player: None,
            place_context: None,
        }) {
            Self::burn_out(world, pos, BlockFlags::NOTIFY_NEIGHBORS);
            return;
        }

        let block_state = world.get_block_state(pos);
        let block_below = world.get_block(&pos.down());

        // Check for infiniburn blocks (depending on dimension)
        let infiniburn = world.dimension.infiniburn.trim_start_matches('#');
        let infiniburn = pumpkin_data::pack_tags::find(tag::RegistryKey::Block, infiniburn)
            .is_some_and(|tag| block_below.has_tag(tag));
        let below = world.get_block_state_id(&pos.down());
        let infiniburn = infiniburn || Self::burns_forever(below);

        let mut fire_props = FireProperties::from_state_id(block_state.id);
        let age = fire_props.age;

        // Check if rain should extinguish the fire
        if !infiniburn && Self::is_near_rain(world.as_ref(), pos) {
            let rain_chance = 0.2 + (age as f32) * 0.03;
            if rand::random::<f32>() < rain_chance {
                Self::burn_out(world, pos, BlockFlags::NOTIFY_NEIGHBORS);
                return;
            }
        }

        // Increment age
        let random = (rand::rng().random_range(0..3) / 2) as u8;
        let new_age = (age + random).min(15);
        if new_age != age {
            fire_props.age = new_age;
            let new_state_id = fire_props.to_state_id(&Block::FIRE);
            world.set_block_state(pos, new_state_id, BlockFlags::NOTIFY_ALL);
        }

        if !infiniburn {
            // Check if fire should extinguish due to lack of fuel
            if !Self::are_blocks_around_flammable(world.as_ref(), pos) {
                let block_below_state = world.get_block_state(&pos.down());
                if !block_below_state.is_side_solid(BlockDirection::Up) || new_age > 3 {
                    Self::burn_out(world, pos, BlockFlags::NOTIFY_ALL);
                    return;
                }
            }

            // At max age, fire has a chance to extinguish if not on flammable block
            if new_age == 15
                && rand::rng().random_range(0..4) == 0
                && !Self::is_flammable(world.get_block_state_id(&pos.down()), BlockDirection::Up)
            {
                Self::burn_out(world, pos, BlockFlags::NOTIFY_ALL);
                return;
            }
        }

        // Respect the `fire_spread_radius_around_player` gamerule before burning or spreading.
        // -1 = unlimited spread, 0 = disabled (no burn/spread), >0 = radius in blocks
        let spread_radius = world
            .level_info
            .load()
            .game_rules
            .fire_spread_radius_around_player;
        if spread_radius == 0 {
            return;
        }
        if spread_radius > 0
            && world
                .get_closest_player(pos.to_centered_f64(), spread_radius as f64)
                .is_none()
        {
            return;
        }

        // Burn adjacent blocks
        let extra = if Self::is_increased_burnout_biome(world, pos) {
            -50 // Increases chance of block being destroyed
        } else {
            0
        };

        self.try_spreading_fire(
            world,
            &pos.offset(BlockDirection::East.to_offset()),
            BlockDirection::West,
            300 + extra,
            new_age,
        );
        self.try_spreading_fire(
            world,
            &pos.offset(BlockDirection::West.to_offset()),
            BlockDirection::East,
            300 + extra,
            new_age,
        );
        self.try_spreading_fire(
            world,
            &pos.offset(BlockDirection::Down.to_offset()),
            BlockDirection::Up,
            250 + extra,
            new_age,
        );
        self.try_spreading_fire(
            world,
            &pos.offset(BlockDirection::Up.to_offset()),
            BlockDirection::Down,
            250 + extra,
            new_age,
        );
        self.try_spreading_fire(
            world,
            &pos.offset(BlockDirection::North.to_offset()),
            BlockDirection::South,
            300 + extra,
            new_age,
        );
        self.try_spreading_fire(
            world,
            &pos.offset(BlockDirection::South.to_offset()),
            BlockDirection::North,
            300 + extra,
            new_age,
        );

        // Try to spread fire to nearby air blocks
        let difficulty = world.level_info.load().difficulty as i32;
        for xx in -1..=1 {
            for zz in -1..=1 {
                for yy in -1..=4 {
                    if xx != 0 || yy != 0 || zz != 0 {
                        let offset_pos = pos.offset(Vector3::new(xx, yy, zz));
                        let ignite_odds = self.get_burn_chance(world, &offset_pos);

                        if ignite_odds > 0 {
                            if spread_radius != -1 {
                                let center = offset_pos.to_centered_f64();
                                if world
                                    .get_closest_player(center, spread_radius as f64)
                                    .is_none()
                                {
                                    continue;
                                }
                            }

                            // Calculate spread rate based on height
                            let rate = if yy > 1 { 100 + (yy - 1) * 100 } else { 100 };

                            // Calculate odds of spreading
                            let mut odds =
                                (ignite_odds + 40 + difficulty * 7) / (new_age as i32 + 30);

                            // Reduce spread odds in certain biomes
                            if Self::is_increased_burnout_biome(world, &offset_pos) {
                                odds /= 2; // Fire spreads 50% slower
                            }

                            if odds > 0
                                && rand::rng().random_range(0..rate) <= odds
                                && !Self::is_near_rain(world.as_ref(), &offset_pos)
                            {
                                let spread_age =
                                    (new_age + rand::rng().random_range(0..5) / 4).min(15) as u8;
                                let fire_state_id =
                                    self.get_state_for_position(world.as_ref(), block, &offset_pos);
                                let mut new_fire_props =
                                    FireProperties::from_state_id(fire_state_id);
                                new_fire_props.age = spread_age;
                                let new_state_id = new_fire_props.to_state_id(&Block::FIRE);

                                let target_state_id = world.get_block_state_id(&offset_pos);
                                let event = crate::plugin::api::events::block::block_spread::BlockSpreadEvent::new(
                                    *pos,
                                    offset_pos,
                                    world.clone(),
                                    new_state_id,
                                );
                                let target = Block::from_state_id(target_state_id);
                                let Some(event) =
                                    world.fire_block_event(&offset_pos, target, event)
                                else {
                                    continue;
                                };

                                world.set_block_state_if(
                                    &offset_pos,
                                    event.new_state_id,
                                    BlockFlags::NOTIFY_NEIGHBORS,
                                    |id| id == target_state_id,
                                );
                            }
                        }
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entity::ai::test_support::{load_pack, server};
    use serde_json::json;

    /// All tests share the data maps, and these write the same one.
    static FLAMMABLE: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

    #[tokio::test]
    async fn packs_change_how_blocks_burn() -> Result<(), Box<dyn std::error::Error>> {
        let _map = FLAMMABLE.lock().await;
        let folder = tempfile::tempdir()?;
        let server = server(&folder).await?;
        let load = |value: serde_json::Value| {
            let file = json!({"values": {"end_stone_bricks": value, "dried_kelp_block": null}});
            load_pack(&server, &[("pumpkin/data_maps/block/flammable.json", file)])
        };
        let burns = |block: &Block| {
            let state = block.default_state;
            (
                FireBlock::is_flammable(state.id, BlockDirection::Up),
                FireBlock::get_burn_odds(block, state.id, BlockDirection::Up),
                Block::burns_from_lava(state, BlockDirection::Up),
            )
        };
        let bricks = &Block::END_STONE_BRICKS;
        assert_eq!(burns(bricks), (false, 0, false));
        load(json!({"ignite": 30, "burn": 60}))?;
        assert_eq!(burns(bricks), (true, 60, true));
        assert_eq!(burns(&Block::DRIED_KELP_BLOCK), (false, 0, false));
        assert_eq!(burns(&Block::OAK_PLANKS), (true, 20, true));
        load(json!({"burn": 5}))?;
        assert_eq!(burns(bricks), (true, 5, false));
        server.shutdown().await;
        Ok(())
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn packs_let_states_and_sides_burn() -> Result<(), Box<dyn std::error::Error>> {
        use pumpkin_data::block_properties::{FurnaceLikeProperties, HorizontalFacing};
        use pumpkin_data::dimension::Dimension;
        let _map = FLAMMABLE.lock().await;
        let folder = tempfile::tempdir()?;
        let server = server(&folder).await?;
        let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
        let values = serde_json::json!({ "values": { "smoker": {
            "states": [{
                "when": { "facing": "north", "lit": false },
                "value": { "ignite": 5, "burn": 9, "sides": ["south"] },
            }],
        } } });
        load_pack(
            &server,
            &[("pumpkin/data_maps/block/flammable.json", values)],
        )?;
        assert!(world.server.upgrade().is_some());
        let state = |facing| {
            let mut properties = FurnaceLikeProperties::default(&Block::SMOKER);
            properties.facing = facing;
            properties.to_state_id(&Block::SMOKER)
        };
        let north = state(HorizontalFacing::North);
        assert!(FireBlock::is_flammable(north, BlockDirection::South));
        assert!(!FireBlock::is_flammable(north, BlockDirection::Up));
        let east = state(HorizontalFacing::East);
        assert!(!FireBlock::is_flammable(east, BlockDirection::South));
        assert!(!FireBlock::burns_forever(north));
        server.shutdown().await;
        Ok(())
    }
}
