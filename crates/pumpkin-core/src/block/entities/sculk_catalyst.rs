use super::BlockEntity;
use crate::enchantment::EnchantmentHelper;
use crate::entity::player::advancement::trigger::AdvancementTrigger;
use crate::plugin::api::events::block::sculk_bloom::SculkBloomEvent;
use crate::world::World;
use crate::world::game_event::{GameEventContext, GameEventListener};
use crate::world::loot::LootContextParameters;
use pumpkin_data::block_properties::SculkCatalystLikeProperties;
use pumpkin_data::fluid::Fluid;
use pumpkin_data::game_event::GameEvent;
use pumpkin_data::particle::Particle;
use pumpkin_data::sound::{Sound, SoundCategory};
use pumpkin_data::world::WorldEvent;
use pumpkin_data::{Block, BlockDirection, BlockId, BlockState, BlockStateId};
use pumpkin_nbt::compound::NbtCompound;
use pumpkin_nbt::tag::NbtTag;
use pumpkin_util::math::position::BlockPos;
use pumpkin_util::math::vector3::Vector3;
use pumpkin_util::random::{RandomGenerator, xoroshiro128::Xoroshiro};
use pumpkin_world::generation::feature::features::sculk::SculkLevel;
use pumpkin_world::generation::feature::features::sculk::spreader::{ChargeCursor, SculkSpreader};
use pumpkin_world::tick::TickPriority;
use pumpkin_world::world::BlockFlags;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

const LISTENER_RADIUS: i32 = 8;
const PULSE_TICKS: u8 = 8;
/// The names of the block faces, in the order of their numbers.
const FACES: [&str; 6] = ["down", "up", "north", "south", "west", "east"];

pub struct SculkCatalystBlockEntity {
    pub position: BlockPos,
    spreader: Mutex<SculkSpreader>,
    dirty: AtomicBool,
}

fn read_cursor(tag: &NbtTag) -> Option<ChargeCursor> {
    let nbt = tag.extract_compound()?;
    let &[x, y, z] = nbt.get_int_array("pos")? else {
        return None;
    };
    let charge = nbt.get_int("charge").unwrap_or(0).clamp(0, 1000);
    let delay = |name, default| {
        let ticks = nbt.get_int(name).unwrap_or(default);
        u8::try_from(ticks).unwrap_or(0)
    };
    let faces = nbt.get_list("facings").map(|names| {
        let names = names.iter().filter_map(NbtTag::extract_string);
        let faces = names.filter_map(|name| FACES.iter().position(|face| *face == name));
        faces.fold(0, |bits, index| bits | 1 << index)
    });
    Some(ChargeCursor {
        update_delay: delay("update_delay", 0),
        decay_delay: delay("decay_delay", 1),
        faces,
        ..ChargeCursor::new(BlockPos::new(x, y, z), charge as u16)
    })
}

fn write_cursor(cursor: &ChargeCursor) -> NbtTag {
    let mut nbt = NbtCompound::new();
    let pos = cursor.pos.0;
    nbt.put("pos", NbtTag::IntArray(vec![pos.x, pos.y, pos.z]));
    nbt.put_int("charge", cursor.charge.into());
    nbt.put_int("decay_delay", cursor.decay_delay.into());
    nbt.put_int("update_delay", cursor.update_delay.into());
    if cursor.faces.is_some() {
        let faces = cursor.facing_directions();
        let faces = faces.map(|face| NbtTag::from(FACES[usize::from(face.to_index())]));
        nbt.put_list("facings", faces.collect());
    }
    NbtTag::Compound(nbt)
}

impl BlockEntity for SculkCatalystBlockEntity {
    fn resource_location(&self) -> &'static str {
        Self::ID
    }

    fn get_position(&self) -> BlockPos {
        self.position
    }

    fn from_nbt(nbt: &NbtCompound, position: BlockPos) -> Self
    where
        Self: Sized,
    {
        let catalyst = Self::new(position);
        let cursors = nbt.get_list("cursors").unwrap_or_default();
        catalyst
            .spreader()
            .extend(cursors.iter().filter_map(read_cursor));
        catalyst
    }

    fn write_nbt(&self, nbt: &mut NbtCompound) {
        let spreader = self.spreader();
        let cursors = spreader.cursors().iter().map(write_cursor);
        nbt.put_list("cursors", cursors.collect());
    }

    fn is_ticking(&self) -> bool {
        true
    }

    fn tick(&self, world: &Arc<World>) {
        // Blocks change below, and what hears of that may come back here.
        let mut spreader = {
            let mut spreader = self.spreader();
            if spreader.cursors().is_empty() {
                return;
            }
            std::mem::replace(&mut *spreader, SculkSpreader::new_level_spreader())
        };
        let mut random = RandomGenerator::Xoroshiro(Xoroshiro::from_seed(rand::random()));
        spreader.update_cursors(&mut LiveSculk(world), self.position, &mut random, true);
        let mut current = self.spreader();
        spreader.extend(current.take_cursors());
        *current = spreader;
        self.dirty.store(true, Ordering::Relaxed);
    }

    fn game_event_listener(&self) -> Option<&dyn GameEventListener> {
        Some(self)
    }

    fn is_dirty(&self) -> bool {
        self.dirty.load(Ordering::Relaxed)
    }

    fn clear_dirty(&self) {
        self.dirty.store(false, Ordering::Relaxed);
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

impl SculkCatalystBlockEntity {
    pub const ID: &'static str = "minecraft:sculk_catalyst";

    #[must_use]
    pub const fn new(position: BlockPos) -> Self {
        Self {
            position,
            spreader: Mutex::new(SculkSpreader::new_level_spreader()),
            dirty: AtomicBool::new(false),
        }
    }

    fn spreader(&self) -> MutexGuard<'_, SculkSpreader> {
        self.spreader.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Lets the catalyst light up for a moment.
    fn bloom(&self, world: &Arc<World>) {
        let state = world.get_block_state_id(&self.position);
        if state.to_block_id() != BlockId::SCULK_CATALYST {
            return;
        }
        let mut props = SculkCatalystLikeProperties::from_state_id(state);
        props.bloom = true;
        let block = &Block::SCULK_CATALYST;
        let state = props.to_state_id(block);
        world.set_block_state(&self.position, state, BlockFlags::NOTIFY_ALL);
        world.schedule_block_tick(block, self.position, PULSE_TICKS, TickPriority::Normal);
        let center = self.position.to_centered_f64();
        world.spawn_particle(
            center + Vector3::new(0.0, 0.65, 0.0),
            Vector3::new(0.2, 0.0, 0.2),
            0.0,
            2,
            Particle::SculkSoul,
        );
        world.play_sound_fine(
            Sound::BlockSculkCatalystBloom,
            SoundCategory::Blocks,
            &center,
            2.0,
            0.4f32.mul_add(rand::random(), 0.6),
        );
    }
}

impl GameEventListener for SculkCatalystBlockEntity {
    fn listener_position(&self) -> Vector3<f64> {
        self.position.to_centered_f64()
    }

    fn listener_radius(&self) -> i32 {
        LISTENER_RADIUS
    }

    fn nearest_first(&self) -> bool {
        true
    }

    /// Turns the experience of what died nearby into sculk. A plugin can change how much there is,
    /// or leave the experience to the players.
    fn handle_game_event(
        &self,
        world: &World,
        event: GameEvent,
        context: &GameEventContext<'_>,
        source_position: Vector3<f64>,
    ) -> bool {
        if event != GameEvent::EntityDie {
            return false;
        }
        let Some((entity, living)) = context
            .source_entity
            .and_then(|entity| Some((entity, entity.get_living_entity()?)))
        else {
            return false;
        };
        if living.experience_consumed.load(Ordering::Relaxed) {
            return true;
        }
        let Some(server) = world.server.upgrade() else {
            return false;
        };
        let world = server.get_world_from_dimension(&world.dimension);
        let killer = living.get_last_hurt_by_mob();
        let mut charge = 0;
        if entity.should_drop_experience() {
            charge = entity.get_experience_reward(killer.as_deref());
            if let Some(killer) = &killer {
                let params = LootContextParameters {
                    world: Some(&world),
                    this_entity: Some(entity),
                    killer_entity: Some(killer.as_ref()),
                    ..Default::default()
                };
                charge = EnchantmentHelper::modify_mob_experience(killer.as_ref(), charge, &params);
            }
        }
        if charge > 0 {
            let mut charge = i32::try_from(charge).unwrap_or(i32::MAX);
            let event = || SculkBloomEvent::new(self.position, world.clone(), charge);
            if let Some(event) = world.plugin_event(event) {
                if event.cancelled {
                    return false;
                }
                charge = event.charge;
            }
            let start = BlockPos::floored_v(source_position + Vector3::new(0.0, 0.5, 0.0));
            self.spreader().add_cursors(start, charge);
            self.dirty.store(true, Ordering::Relaxed);
            if let Some(player) = killer.as_ref().and_then(|killer| killer.get_player()) {
                player.trigger_advancement(AdvancementTrigger::KillMobNearSculkCatalyst);
            }
        }
        living.experience_consumed.store(true, Ordering::Relaxed);
        self.bloom(&world);
        true
    }
}

/// The running world, as the code that spreads sculk sees it.
struct LiveSculk<'a>(&'a Arc<World>);

impl LiveSculk<'_> {
    fn state(&self, pos: BlockPos) -> Option<&'static BlockState> {
        self.0.get_block_state_if_loaded(&pos)
    }
}

impl SculkLevel for LiveSculk<'_> {
    fn sculk_get(&self, pos: BlockPos) -> Option<BlockStateId> {
        self.state(pos).map(|state| state.id)
    }

    fn sculk_set(&mut self, pos: BlockPos, state: &'static BlockState) {
        self.0
            .set_block_state(&pos, state.id, BlockFlags::NOTIFY_ALL);
        let sound = match state.id.to_block_id() {
            BlockId::SCULK => Sound::BlockSculkSpread,
            BlockId::SCULK_SENSOR => Sound::BlockSculkSensorPlace,
            BlockId::SCULK_SHRIEKER => Sound::BlockSculkShriekerPlace,
            _ => return,
        };
        self.0.play_block_sound(sound, SoundCategory::Blocks, pos);
    }

    fn sculk_ticks(&self, pos: BlockPos) -> bool {
        let active = self.0.active_chunks.read();
        active
            .unwrap_or_else(PoisonError::into_inner)
            .contains(&pos.chunk_position())
    }

    fn sculk_show_charge(&mut self, pos: BlockPos, data: i32) {
        let event = WorldEvent::ParticlesSculkCharge;
        self.0.sync_world_event(event, pos, data);
    }

    fn sculk_is_air(&self, pos: BlockPos) -> bool {
        self.state(pos).is_some_and(BlockState::is_air)
    }

    fn sculk_is_water_source(&self, pos: BlockPos) -> bool {
        let (fluid, state) = self.0.get_fluid_and_fluid_state(&pos);
        *fluid == Fluid::WATER && state.is_source
    }

    fn sculk_is_water(&self, pos: BlockPos) -> bool {
        *self.0.get_fluid(&pos) == Fluid::WATER
    }

    fn sculk_is_face_sturdy(&self, pos: BlockPos, face: BlockDirection) -> bool {
        self.state(pos)
            .is_some_and(|state| state.is_side_solid(face))
    }

    fn sculk_is_full_cube(&self, pos: BlockPos) -> bool {
        self.state(pos).is_some_and(BlockState::is_full_cube)
    }
}
