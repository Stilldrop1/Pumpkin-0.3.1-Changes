use super::{Entity, EntityBase, living::LivingEntity, projectile::owner::EntityReference};
use crate::server::Server;
use crate::world::explosion::Explosion;
use crate::world::{ExplosionInteraction, World};
use core::f32;
use crossbeam::atomic::AtomicCell;
use pumpkin_data::entity::EntityType;
use pumpkin_data::{Block, BlockStateId, mod_blocks};
use pumpkin_nbt::compound::NbtCompound;
use pumpkin_protocol::codec::var_int::VarInt;
use pumpkin_util::math::position::BlockPos;
use pumpkin_util::math::vector3::Vector3;
use pumpkin_world::block::BlockStateCodec;
use std::{
    f64::consts::TAU,
    sync::{
        Arc,
        atomic::{
            AtomicBool, AtomicU32,
            Ordering::{self, Relaxed},
        },
    },
};

/// Vanilla `Entity.getAirDrag`, applied every tick.
const AIR_DRAG: f32 = 0.98;

// TODO: `owner` (igniter, projectile owner or explosion source): NBT, kill credit, damage source.
// TODO: `usedPortal` damage calculator.
pub struct TNTEntity {
    entity: Entity,
    power: AtomicCell<f32>,
    /// Whether the explosion lights fires. Only plugins ask for this.
    lights_fires: AtomicBool,
    fuse: AtomicU32,
    /// What it looks like. TNT of mods looks like itself.
    block_state: AtomicCell<BlockStateId>,
    /// Whoever lit it, credited for the explosion.
    pub owner: EntityReference,
}

impl TNTEntity {
    /// Vanilla `PrimedTnt.DEFAULT_FUSE_TIME`.
    pub const DEFAULT_FUSE: u32 = 80;
    /// Vanilla `PrimedTnt.DEFAULT_EXPLOSION_POWER`.
    pub const DEFAULT_POWER: f32 = 4.0;

    pub const fn new(mut entity: Entity, power: f32, fuse: u32) -> Self {
        entity.blocks_building = true;
        Self {
            entity,
            power: AtomicCell::new(power),
            lights_fires: AtomicBool::new(false),
            fuse: AtomicU32::new(fuse),
            block_state: AtomicCell::new(Block::TNT.default_state.id),
            owner: EntityReference::none(),
        }
    }

    pub fn set_lights_fires(&self, lights: bool) {
        self.lights_fires.store(lights, Relaxed);
    }

    pub(crate) fn is_about_to_explode(&self) -> bool {
        self.fuse.load(Relaxed) <= 1
    }

    /// Vanilla primed-TNT constructor: block centre plus the random launch impulse.
    pub fn primed(
        world: &Arc<World>,
        position: &BlockPos,
        fuse: u32,
        owner: Option<&Entity>,
    ) -> Arc<Self> {
        let pos = Vector3::new(
            f64::from(position.0.x) + 0.5,
            f64::from(position.0.y),
            f64::from(position.0.z) + 0.5,
        );
        let entity = Entity::new(world.clone(), pos, &EntityType::TNT);
        // TODO: vanilla rolls from `level.random`; same odds, not seed-reproducible.
        let rot = rand::random::<f64>() * TAU;
        entity
            .velocity
            .store(Vector3::new(-rot.sin() * 0.02, 0.2, -rot.cos() * 0.02));
        let tnt = Self::new(entity, Self::DEFAULT_POWER, fuse);
        tnt.owner.set_uuid(owner.map(|owner| owner.entity_uuid));
        Arc::new(tnt)
    }

    /// The power and the fuse of a TNT block.
    #[must_use]
    pub fn blast_of(state: BlockStateId) -> (f32, u32) {
        let own = mod_blocks::rules(state.to_block().id).and_then(|rules| rules.blast);
        own.map_or((Self::DEFAULT_POWER, Self::DEFAULT_FUSE), |own| {
            (own.power, u32::from(own.fuse))
        })
    }

    /// Makes it the lit form of a block. Call this before it is in the world.
    pub fn set_block(&self, state: BlockStateId) {
        self.block_state.store(state);
        self.power.store(Self::blast_of(state).0);
    }

    /// Sets the power of the explosion.
    pub fn set_power(&self, power: f32) {
        self.power.store(power);
    }

    /// Vanilla `PrimedTnt.getRandomShortFuse`.
    #[must_use]
    pub fn random_short_fuse(fuse: u32) -> u32 {
        rand::random_range(0..(fuse / 4).max(1)) + fuse / 8
    }
}

impl EntityBase for TNTEntity {
    fn can_hit(&self) -> bool {
        !self.get_entity().is_removed()
    }

    /// Vanilla `PrimedTnt.addAdditionalSaveData`. Without it a chunk reload resets a
    /// nearly-detonated fuse and the TNT explodes late.
    fn write_custom_nbt(&self, nbt: &mut NbtCompound) {
        nbt.put_short("fuse", self.fuse.load(Relaxed) as i16);
        let power = self.power.load();
        if (power - Self::DEFAULT_POWER).abs() > f32::EPSILON {
            nbt.put_float("explosion_power", power);
        }
        let state = BlockStateCodec::state_to_nbt(self.block_state.load());
        nbt.put_compound("block_state", state);
        if self.lights_fires.load(Relaxed) {
            nbt.put_bool("pumpkin:lights_fires", true);
        }
        self.owner.write_nbt(nbt, "owner");
    }

    /// Vanilla `PrimedTnt.readAdditionalSaveData`.
    fn read_custom_nbt(&self, nbt: &NbtCompound) {
        let fuse = nbt
            .get_numeric_short("fuse")
            .map_or(Self::DEFAULT_FUSE, |fuse| fuse.max(0) as u32);
        self.fuse.store(fuse, Relaxed);
        let state = nbt.get_compound("block_state");
        let state = state.and_then(BlockStateCodec::state_from_nbt);
        self.block_state
            .store(state.unwrap_or(Block::TNT.default_state.id));
        self.power.store(
            nbt.get_numeric_float("explosion_power")
                .unwrap_or(Self::DEFAULT_POWER)
                .clamp(0.0, 128.0),
        );
        self.set_lights_fires(nbt.get_bool("pumpkin:lights_fires").unwrap_or(false));
        self.owner.read_nbt(nbt, "owner");
    }

    fn tick(&self, caller: &dyn EntityBase, _server: &Server) {
        let entity = &self.entity;

        let mut velo = entity.velocity.load();
        velo.y -= self.get_gravity();
        entity.velocity.store(velo);

        entity.move_entity(caller, velo);
        entity.apply_effects_from_blocks(caller);

        // Read back what actually happened instead of reusing the pre-move value:
        // `move_entity` clamps on collision, and an explosion may have pushed us while we
        // were moving above. Air drag applies every tick, the ground factors on top of it.
        let drag = f64::from(AIR_DRAG);
        let velo = entity.velocity.load().multiply(drag, drag, drag);
        let velo = if entity.on_ground.load(Ordering::Relaxed) {
            velo.multiply(0.7, -0.5, 0.7)
        } else {
            velo
        };
        entity.velocity.store(velo);

        // Vanilla `setFuse` every tick; the tracker picks it up through `is_dirty`.
        let fuse = self.fuse.load(Relaxed).saturating_sub(1);
        self.fuse.store(fuse, Relaxed);
        entity.set_synced_data(
            pumpkin_data::tracked_data::tnt::FUSE_ID,
            VarInt(fuse as i32),
        );

        if fuse == 0 {
            entity.remove();
            let world = entity.world.load_full();
            if world.level_info.load().game_rules.tnt_explodes {
                // Vanilla `PrimedTnt.explode`: `getY(0.0625)`.
                let pos = entity.pos.load();
                let y = f64::from(entity.entity_type.dimension[1]).mul_add(0.0625, pos.y);
                let interaction = world.get_block_interaction(ExplosionInteraction::Tnt);
                let center = Vector3::new(pos.x, y, pos.z);
                let explosion = Explosion::new(self.power.load(), center, interaction)
                    .with_source(caller)
                    .with_fire(self.lights_fires.load(Relaxed));
                world.run_explosion(&explosion);
            }
        } else {
            entity.update_fluid_state(caller);
        }
    }

    fn init_data_tracker(&self) {
        self.entity.set_synced_data(
            pumpkin_data::tracked_data::tnt::FUSE_ID,
            VarInt(self.fuse.load(Relaxed) as i32),
        );
        self.entity.set_synced_data(
            pumpkin_data::tracked_data::tnt::BLOCK_STATE_ID,
            VarInt(i32::from(self.block_state.load().as_u16())),
        );
    }

    fn get_entity(&self) -> &Entity {
        &self.entity
    }

    fn get_living_entity(&self) -> Option<&LivingEntity> {
        None
    }

    fn get_gravity(&self) -> f64 {
        0.04
    }

    fn entity_bedrock_spawn_metadata(
        &self,
    ) -> Option<pumpkin_protocol::bedrock::client::set_actor_data::SyncedActorDataList> {
        let mut meta =
            pumpkin_protocol::bedrock::client::set_actor_data::SyncedActorDataList::new();
        let fuse = self.fuse.load(Ordering::Relaxed) as i32;
        meta.set(
            pumpkin_protocol::bedrock::client::set_actor_data::entity_data_key::FUSE_TIME,
            pumpkin_protocol::bedrock::client::set_actor_data::MetadataValue::Int(fuse),
        );
        Some(meta)
    }

    fn bedrock_y_offset(&self) -> f64 {
        0.49
    }

    fn cast_any(&self) -> &dyn std::any::Any {
        self
    }
}
