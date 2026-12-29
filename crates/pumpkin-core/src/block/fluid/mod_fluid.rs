//! Fluids of mods. They flow like water or lava, with the changes that the mod declared.
use super::flowing_trait::FlowingFluid;
use super::lava::FlowingLava;
use super::water::FlowingWater;
use super::{FluidBehaviour, form_from_fluid};
use crate::entity::EntityBase;
use crate::world::World;
use pumpkin_data::fluid::{FlowingFluidProperties, Fluid};
use pumpkin_data::mod_fluids::{self, Rules};
use pumpkin_data::world::WorldEvent;
use pumpkin_data::{Block, BlockDirection, BlockStateId};
use pumpkin_util::math::position::BlockPos;
use pumpkin_world::tick::TickPriority;
use std::sync::Arc;

pub struct ModFluid {
    fluid: &'static Fluid,
    rules: Rules,
    is_lava: bool,
}

impl ModFluid {
    #[must_use]
    pub fn new(fluid: &'static Fluid) -> Self {
        Self {
            fluid,
            rules: mod_fluids::rules(fluid).copied().unwrap_or_default(),
            is_lava: *fluid.example() == Fluid::LAVA,
        }
    }

    /// Whether it is still there after it met the fluids and blocks around it.
    fn stays(&self, world: &Arc<World>, position: &BlockPos) -> bool {
        if let Some(stays) = self.meet(world, position) {
            return stays;
        }
        !self.is_lava || FlowingLava::meet_neighbors(world, position, self.fluid)
    }

    /// Turns it to what its mod said about what it touches. Nothing if there is no such thing.
    fn meet(&self, world: &Arc<World>, position: &BlockPos) -> Option<bool> {
        if self.rules.meets.is_empty() {
            return None;
        }
        let sides = BlockDirection::all().into_iter();
        let sides = sides.filter(|side| *side != BlockDirection::Down);
        let neighbors: Vec<_> = sides
            .map(|side| world.get_block_state_id(&position.offset(side.to_offset())))
            .map(|state| (state.to_block(), Fluid::of_block_state(state)))
            .collect();
        let mut meets = self.rules.meets.iter();
        let found = meets.find(|own| {
            neighbors
                .iter()
                .any(|(block, fluid)| own.is_with(block, fluid))
        })?;
        let state = world.get_block_state_id(position);
        let is_source = self.fluid.liquid_block_source == Some(state);
        let result = if is_source {
            &found.source
        } else {
            &found.flowing
        };
        let formed = form_from_fluid(world, position, state.to_block(), Block::from_name(result)?);
        if formed.is_none() {
            world.sync_world_event(WorldEvent::LavaFizz, *position, 0);
        }
        Some(formed.unwrap_or_default())
    }

    fn plan(&self, world: &Arc<World>, position: &BlockPos) {
        let delay = self.get_flow_speed(world);
        world.schedule_fluid_tick(self.fluid, *position, delay, TickPriority::Normal);
    }
}

impl FluidBehaviour for ModFluid {
    fn placed(
        &self,
        world: &Arc<World>,
        _fluid: &'static Fluid,
        state_id: BlockStateId,
        block_pos: &BlockPos,
        old_state_id: BlockStateId,
        _notify: bool,
    ) {
        if old_state_id != state_id && self.stays(world, block_pos) {
            self.plan(world, block_pos);
        }
    }

    fn on_scheduled_tick(&self, world: &Arc<World>, fluid: &'static Fluid, block_pos: &BlockPos) {
        self.on_scheduled_tick_internal(world, fluid, block_pos);
    }

    fn on_neighbor_update(
        &self,
        world: &Arc<World>,
        fluid: &'static Fluid,
        block_pos: &BlockPos,
        _notify: bool,
    ) {
        if self.stays(world, block_pos) && !world.is_fluid_tick_scheduled(block_pos, fluid) {
            self.plan(world, block_pos);
        }
    }

    fn on_entity_collision(&self, entity: &dyn EntityBase) {
        if self.rules.extinguishes.unwrap_or(!self.is_lava) {
            FlowingWater.on_entity_collision(entity);
        } else if self.is_lava {
            FlowingLava.on_entity_collision(entity);
        }
    }

    fn random_tick(&self, fluid: &'static Fluid, world: &Arc<World>, block_pos: &BlockPos) {
        if self.is_lava && self.rules.extinguishes != Some(true) {
            FlowingLava.random_tick(fluid, world, block_pos);
        }
    }
}

impl FlowingFluid for ModFluid {
    fn fluid(&self) -> &'static Fluid {
        self.fluid
    }

    fn can_convert_to_source(&self, world: &Arc<World>) -> bool {
        self.rules.infinite.unwrap_or_else(|| {
            if self.is_lava {
                FlowingLava.can_convert_to_source(world)
            } else {
                FlowingWater.can_convert_to_source(world)
            }
        })
    }

    fn before_destroying_block(&self, world: &Arc<World>, pos: &BlockPos) {
        if self.is_lava {
            FlowingLava.before_destroying_block(world, pos);
        }
    }

    fn spread_to(
        &self,
        world: &Arc<World>,
        fluid: &'static Fluid,
        pos: &BlockPos,
        props: FlowingFluidProperties,
    ) {
        if self.is_lava {
            FlowingLava.spread_to(world, fluid, pos, props);
        } else {
            self.apply_spread(world, fluid, pos, props);
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::block::mod_block::tests::add_test_blocks;
    use crate::entity::ai::test_support::server;
    use crate::item::items::bucket::{dispense_filled_bucket_at, try_pickup_fluid_at};
    use pumpkin_data::dimension::Dimension;
    use pumpkin_data::entity::EntityType;
    use pumpkin_data::fluid::Fluid;
    use pumpkin_data::item::Item;
    use pumpkin_data::item_stack::ItemStack;
    use pumpkin_data::{Block, BlockDirection};
    use pumpkin_util::math::position::BlockPos;
    use pumpkin_util::math::vector3::Vector3;
    use pumpkin_world::chunk::ChunkData;
    use pumpkin_world::world::BlockFlags;
    use std::sync::atomic::Ordering;
    use uuid::Uuid;

    /// The numbers and sounds of the oil of the tests, next to those of water.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_mod_fluid_keeps_its_own_rules() -> Result<(), Box<dyn std::error::Error>> {
        use crate::entity::item::ItemEntity;
        use crate::entity::{Entity, r#type::from_type};
        use crate::item::items::bucket::{get_empty_sound, get_fill_sound};
        use pumpkin_data::sound::Sound;
        add_test_blocks();
        let folder = tempfile::tempdir()?;
        let server = server(&folder).await?;
        let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
        let place = BlockPos::new(7, 70, 7);
        let chunk = ChunkData::empty_sync(0, 0);
        world
            .level
            .loaded_chunks
            .insert(place.chunk_position(), chunk);
        let position = Vector3::new(7.5, 70.0, 7.5);
        let mut found = Vec::new();
        for name in ["test:oil", "water"] {
            let fluid = Block::from_name(name).ok_or("no fluid")?;
            // One source next to a flowing one gives a current.
            let source = fluid.default_state.id;
            let lower = fluid.states.get(3).ok_or("no level")?.id;
            world.set_block_state(&place, source, BlockFlags::FORCE_STATE);
            world.set_block_state(&place.up(), source, BlockFlags::FORCE_STATE);
            let pig = from_type(&EntityType::PIG, position, &world, Uuid::new_v4());
            let entity = pig.get_entity();
            entity.tick_fluids(pig.as_ref());
            let slow = entity.is_slowed_by_fluid();
            entity.velocity.store(Vector3::default());
            let living = pig.get_living_entity().ok_or("no body")?;
            living.travel_in_water(pig.as_ref(), 0.08, true);
            let sinks = -entity.velocity.load().y;

            let item = Entity::new(world.clone(), position, &EntityType::ITEM);
            let item = ItemEntity::new(item, ItemStack::new(1, &Item::STICK));
            item.get_entity().tick_fluids(&item);
            let floats = item
                .apply_fluid_drag_or_gravity(Vector3::new(1.0, 0.0, 0.0))
                .x;

            world.set_block_state(
                &place.up(),
                Block::AIR.default_state.id,
                BlockFlags::FORCE_STATE,
            );
            let next = place.offset(BlockDirection::East.to_offset());
            world.set_block_state(&next, lower, BlockFlags::FORCE_STATE);
            let boat = from_type(&EntityType::PIG, position, &world, Uuid::new_v4());
            boat.get_entity().tick_fluids(boat.as_ref());
            let pushed = boat.get_entity().velocity.load().x;
            world.set_block_state(&next, Block::AIR.default_state.id, BlockFlags::FORCE_STATE);
            found.push((slow, sinks, floats, pushed));
        }
        let (oil, water) = (found[0], found[1]);
        assert!(!oil.0 && water.0, "mining {found:?}");
        assert!(oil.1 > water.1 * 2.0 && water.1 > 0.0, "sinking {found:?}");
        assert!(
            (oil.2 - 0.5).abs() < 1e-6 && (water.2 - 0.99).abs() < 1e-6,
            "{found:?}"
        );
        // Both push something that lies still with their whole strength.
        assert!((oil.3 - 0.2).abs() < 1e-6, "current {found:?}");
        assert!((water.3 - 0.014).abs() < 1e-6, "current {found:?}");

        let bucket = Item::from_registry_key("test:oil_bucket").ok_or("no bucket")?;
        let sounds = |item| (get_fill_sound(item) as u16, get_empty_sound(item) as u16);
        let own = (
            Sound::BlockHoneyBlockHit as u16,
            Sound::BlockHoneyBlockPlace as u16,
        );
        assert_eq!(sounds(bucket), own);
        let usual = (Sound::ItemBucketFill as u16, Sound::ItemBucketEmpty as u16);
        assert_eq!(sounds(&Item::WATER_BUCKET), usual);
        server.shutdown().await;
        Ok(())
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_mod_fluid_flows_and_fits_into_its_bucket() -> Result<(), Box<dyn std::error::Error>>
    {
        add_test_blocks();
        let folder = tempfile::tempdir()?;
        let server = server(&folder).await?;
        let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
        let chunk = ChunkData::empty_sync(0, 0);
        let place = BlockPos::new(7, 70, 7);
        world
            .level
            .loaded_chunks
            .insert(place.chunk_position(), chunk);
        for (x, z) in (3..12).flat_map(|x| (3..12).map(move |z| (x, z))) {
            let floor = BlockPos::new(x, 69, z);
            world.set_block_state(
                &floor,
                Block::STONE.default_state.id,
                BlockFlags::FORCE_STATE,
            );
        }
        let oil = Block::from_name("test:oil").ok_or("no oil")?;
        let fluid = Fluid::from_registry_key("test:oil").ok_or("no fluid")?;
        let bucket = ItemStack::new(1, Item::from_registry_key("test:oil_bucket").ok_or("item")?);
        assert!(dispense_filled_bucket_at(
            &world,
            place.up(),
            BlockDirection::Down,
            &bucket
        ));
        assert_eq!(world.get_block_state_id(&place), oil.default_state.id);
        let handler = world
            .block_registry
            .get_pumpkin_fluid(fluid.id)
            .ok_or("handler")?;
        handler.on_scheduled_tick(&world, fluid, &place);
        // It loses three levels with each block.
        let next = BlockPos::new(8, 70, 7);
        let (found, state) = world.get_fluid_and_fluid_state(&next);
        assert_eq!((found.id, state.level), (fluid.id, 5));

        let position = Vector3::new(7.5, 70.0, 7.5);
        let pig =
            crate::entity::r#type::from_type(&EntityType::PIG, position, &world, Uuid::new_v4());
        let entity = pig.get_entity();
        assert!(!entity.loses_air());
        entity.fire_ticks.store(100, Ordering::Relaxed);
        handler.on_entity_collision(pig.as_ref());
        assert!(entity.is_on_fire());

        // It is as thick as the mod says.
        entity.tick_fluids(pig.as_ref());
        assert_eq!(entity.fluid_rules().friction, Some(0.25));
        entity.velocity.store(Vector3::new(1.0, 0.0, 0.0));
        let living = pig.get_living_entity().ok_or("no body")?;
        living.travel_in_water(pig.as_ref(), 0.0, false);
        assert!((entity.velocity.load().x - 0.25).abs() < 0.01);
        assert!(!entity.is_kept_wet());

        assert!(!fluid.carries_boats() && Fluid::WATER.carries_boats());

        let lava = place.up();
        world.set_block_state(&lava, Block::LAVA.default_state.id, BlockFlags::FORCE_STATE);
        handler.on_neighbor_update(&world, fluid, &next, true);
        assert_eq!(world.get_block(&next).id, oil.id);
        world.set_block_state(&lava, Block::AIR.default_state.id, BlockFlags::FORCE_STATE);
        world.set_block_state(
            &next.up(),
            Block::LAVA.default_state.id,
            BlockFlags::FORCE_STATE,
        );
        handler.on_neighbor_update(&world, fluid, &next, true);
        assert_eq!(world.get_block(&next), &Block::GRAVEL);

        assert_eq!(try_pickup_fluid_at(&world, place), Some(bucket.item));
        assert!(world.get_block_state(&place).is_air());
        server.shutdown().await;
        Ok(())
    }
}
