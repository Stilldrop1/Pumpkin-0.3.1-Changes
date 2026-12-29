//! Vanilla `Mob.finalizeSpawn`: the step run on freshly created mobs before they enter the world.

use std::sync::Arc;

use pumpkin_data::Block;
use pumpkin_data::attributes::Attributes;
use pumpkin_data::data_component_impl::EquipmentSlot;
use pumpkin_data::effect::StatusEffect;
use pumpkin_data::entity_variant::{AxolotlVariant, FoxVariant, HorseVariant, RabbitVariant};
use pumpkin_data::item_stack::ItemStack;
use pumpkin_data::mod_attributes;
use pumpkin_util::random::RandomImpl;

use crate::entity::EntityBase;
use crate::entity::attributes::{Modifier, ModifierOperation};
use crate::entity::mob::MobEntity;
use crate::mods::hooks::Call;
use crate::mods::questions::{self, MOB_SPAWNING};
use crate::world::World;
use crate::world::brightness::light_level_curve;
use pumpkin_data::chunk::Biome;
use pumpkin_data::fluid::Fluid;
use pumpkin_util::math::boundingbox::BoundingBox;
use pumpkin_util::math::position::BlockPos;
use pumpkin_world::world::BlockAccessor;
use tracing::warn;

pub(crate) const RANDOM_SPAWN_BONUS_ID: &str = "minecraft:random_spawn_bonus";

pub trait SpawnRuleLevel: BlockAccessor {
    fn world(&self) -> &World;

    fn get_sky_light_level(&self, pos: &BlockPos) -> u8;

    fn get_block_light_level(&self, pos: &BlockPos) -> u8;

    fn get_sky_darken(&self) -> u8;

    fn get_biome(&self, pos: &BlockPos) -> &'static Biome;

    fn get_fluid(&self, pos: &BlockPos) -> &'static Fluid {
        Fluid::of_block_state(self.get_block_state_id(pos))
    }

    fn get_raw_brightness(&self, pos: &BlockPos, sky_darken: u8) -> u8 {
        self.get_sky_light_level(pos)
            .saturating_sub(sky_darken)
            .max(self.get_block_light_level(pos))
    }

    fn get_max_local_raw_brightness(&self, pos: &BlockPos) -> u8 {
        self.get_raw_brightness(pos, self.get_sky_darken())
    }

    fn get_pathfinding_cost_from_light_levels(&self, pos: &BlockPos) -> f32 {
        light_level_curve(
            self.get_max_local_raw_brightness(pos),
            self.world().dimension.ambient_light,
        ) - 0.5
    }

    fn contains_any_liquid(&self, bounding_box: BoundingBox) -> bool {
        let min = BlockPos::new(
            bounding_box.min.x.floor() as i32,
            bounding_box.min.y.floor() as i32,
            bounding_box.min.z.floor() as i32,
        );
        let max = BlockPos::new(
            bounding_box.max.x.ceil() as i32 - 1,
            bounding_box.max.y.ceil() as i32 - 1,
            bounding_box.max.z.ceil() as i32 - 1,
        );
        BlockPos::iterate(min, max).any(|pos| self.get_fluid(&pos).id != Fluid::EMPTY.id)
    }

    fn is_space_empty(&self, bounding_box: BoundingBox) -> bool {
        BlockPos::iterate(bounding_box.min_block_pos(), bounding_box.max_block_pos()).all(|pos| {
            !World::check_collision(
                &bounding_box,
                pos,
                self.get_block_state(&pos),
                false,
                |_| (),
            )
        })
    }

    fn can_see_sky_from_below_water(&self, pos: &BlockPos) -> bool {
        let sea_level = self.world().sea_level;
        if pos.0.y >= sea_level {
            return self.can_see_sky(pos);
        }
        let mut scan = BlockPos::new(pos.0.x, sea_level, pos.0.z);
        if !self.can_see_sky(&scan) {
            return false;
        }
        for y in (pos.0.y + 1..sea_level).rev() {
            scan.0.y = y;
            let (block, state) = self.get_block_and_state(&scan);
            // Vanilla BlockState.liquid() excludes waterlogged blocks and aquatic plants.
            if state.opacity > 0
                && ![&Block::WATER, &Block::LAVA, &Block::BUBBLE_COLUMN].contains(&block)
            {
                return false;
            }
        }
        true
    }

    fn can_see_sky(&self, pos: &BlockPos) -> bool {
        let dimension = &self.world().dimension;
        pos.0.y >= dimension.min_y
            && pos.0.y < dimension.min_y + dimension.height
            && self.get_sky_light_level(pos) >= crate::world::MAX_LIGHT_LEVEL
    }
}

impl SpawnRuleLevel for World {
    fn world(&self) -> &World {
        self
    }

    fn get_sky_light_level(&self, pos: &BlockPos) -> u8 {
        Self::get_sky_light_level(self, pos)
    }

    fn get_block_light_level(&self, pos: &BlockPos) -> u8 {
        Self::get_block_light_level(self, pos).unwrap_or(0)
    }

    fn get_sky_darken(&self) -> u8 {
        Self::get_sky_darken(self) as u8
    }

    fn get_biome(&self, pos: &BlockPos) -> &'static Biome {
        Self::get_biome(self, pos)
    }

    fn get_pathfinding_cost_from_light_levels(&self, pos: &BlockPos) -> f32 {
        Self::get_pathfinding_cost_from_light_levels(self, pos)
    }

    fn contains_any_liquid(&self, bounding_box: BoundingBox) -> bool {
        Self::contains_any_liquid(self, bounding_box)
    }

    fn is_space_empty(&self, bounding_box: BoundingBox) -> bool {
        Self::is_space_empty(self, bounding_box)
    }

    fn can_see_sky(&self, pos: &BlockPos) -> bool {
        Self::can_see_sky(self, pos)
    }
}

/// State shared by every mob of one spawn group (vanilla `SpawnGroupData`).
pub enum SpawnGroupData {
    WolfPack(pumpkin_data::wolf_variant::WolfVariant),
    Ageable {
        group_size: u32,
        should_spawn_baby: bool,
        baby_spawn_chance: f32,
    },
    School(std::sync::Weak<dyn EntityBase>),
    TropicalFish {
        leader: std::sync::Weak<dyn EntityBase>,
        variant: i32,
    },
    /// The effect the first spider of a group rolled on hard difficulty.
    SpiderEffects(Option<&'static StatusEffect>),
    /// A llama spawn group sharing the first llama's variant.
    Llama {
        variant: pumpkin_data::entity_variant::LlamaVariant,
        group_size: u32,
    },
    /// A horse spawn group sharing the first horse's coat color.
    Horse {
        color: HorseVariant,
        group_size: u32,
    },
    /// Vanilla `FoxGroupData`: the group's variant and how many joined so far.
    Fox {
        variant: FoxVariant,
        size: u32,
    },
    Rabbit {
        variant: RabbitVariant,
        group_size: u32,
    },
    Zombie {
        is_baby: bool,
        can_spawn_jockey: bool,
    },
    Axolotl {
        types: [AxolotlVariant; 2],
        group_size: u32,
    },
}

impl MobEntity {
    /// Vanilla `Mob.finalizeSpawn`: random follow range bonus and left-handedness.
    pub fn finalize_spawn_base(&self) {
        let world = self.living_entity.entity.world.load();
        let left_handed = {
            let mut attributes = self
                .living_entity
                .attributes
                .write()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let mut rng = world
                .random
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if let Some(follow_range) = attributes.get_mut(&Attributes::FOLLOW_RANGE.id)
                && !follow_range
                    .modifiers
                    .iter()
                    .any(|modifier| modifier.id == RANDOM_SPAWN_BONUS_ID)
            {
                follow_range.add_or_replace_permanent_modifier(Modifier {
                    id: RANDOM_SPAWN_BONUS_ID.to_string(),
                    amount: rng.next_triangular(0.0, 0.114_850_000_000_000_01),
                    operation: ModifierOperation::MultiplyBase,
                });
            }
            rng.next_f32() < 0.05
        };
        self.set_left_handed(left_handed);
    }

    /// Queues a mob to be added and mounted onto this one when it enters the world.
    pub fn add_pending_rider(&self, rider: Arc<dyn EntityBase>) {
        self.pending_riders
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push(rider);
    }

    /// Queues a vehicle this mob rides as its first passenger once it enters the world.
    pub fn set_pending_vehicle(&self, vehicle: Arc<dyn EntityBase>) {
        *self
            .pending_vehicle
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(vehicle);
    }

    pub(crate) fn take_pending_vehicle(&self) -> Option<Arc<dyn EntityBase>> {
        self.pending_vehicle
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take()
    }

    pub(crate) fn take_pending_riders(&self) -> Vec<Arc<dyn EntityBase>> {
        std::mem::take(
            &mut *self
                .pending_riders
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner),
        )
    }
}

/// Why a mob is being spawned, passed to [`finalize_spawn`].
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum EntitySpawnReason {
    Natural,
    /// The biome at the spawn position is only available in the generation region.
    ChunkGeneration(&'static Biome),
    Spawner,
    Structure,
    Breeding,
    MobSummoned,
    Jockey,
    Event,
    Conversion,
    Reinforcement,
    Triggered,
    Bucket,
    SpawnItemUse,
    Command,
    Dispenser,
    Patrol,
    TrialSpawner,
    Load,
    DimensionTravel,
}

impl EntitySpawnReason {
    #[must_use]
    pub const fn is_spawner(self) -> bool {
        matches!(self, Self::Spawner | Self::TrialSpawner)
    }

    #[must_use]
    pub const fn ignores_light_requirements(self) -> bool {
        matches!(self, Self::TrialSpawner)
    }
}

/// Finalizes `entity` if it is a mob, and returns the group data for the next mob of the group.
pub fn finalize_spawn(
    entity: &Arc<dyn EntityBase>,
    world: &Arc<World>,
    reason: EntitySpawnReason,
    group_data: Option<SpawnGroupData>,
) -> Option<SpawnGroupData> {
    let Some(mob) = entity.get_mob() else {
        return group_data;
    };
    let group_data = mob.finalize_spawn(world, reason, group_data);
    equip_for_mods(mob.get_mob_entity(), world, reason);
    group_data
}

/// Lets mods set the gear and the attributes of a new mob.
fn equip_for_mods(mob: &MobEntity, world: &World, reason: EntitySpawnReason) {
    if !questions::has_listeners(world, MOB_SPAWNING) {
        return;
    }
    let living = &mob.living_entity;
    let entity = &living.entity;
    let reason = match reason {
        EntitySpawnReason::ChunkGeneration(_) => "ChunkGeneration".to_owned(),
        reason => format!("{reason:?}"),
    };
    let data = |data: Call| {
        let data = data.with(&entity.entity_type.resource_name.to_owned());
        let data = data.with(&entity.entity_uuid).with(&entity.pos.load());
        data.with(&reason)
    };
    let gear: Vec<(String, ItemStack)> = Vec::new();
    let attributes: Vec<(String, f64)> = Vec::new();
    let (_, given) = questions::ask(world, MOB_SPAWNING, data, (gear, attributes));
    let (gear, attributes) = given;
    let mut worn = Vec::new();
    for (slot, stack) in gear {
        if let Some(slot) = EquipmentSlot::get_from_name(&slot) {
            worn.push((slot.clone(), stack));
        } else {
            warn!("A mod gives a new mob something for the slot {slot}, which is not there");
        }
    }
    {
        let mut equipment = living
            .entity_equipment
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        for (slot, stack) in &worn {
            equipment.put(slot, stack.clone());
        }
    }
    living.send_equipment_changes(&worn);
    let mut stronger = false;
    for (name, value) in attributes {
        let attribute = attribute_by_name(&name).filter(|_| value.is_finite());
        if let Some(attribute) = attribute {
            living.set_attribute_base(attribute, value);
            stronger |= attribute.id == Attributes::MAX_HEALTH.id;
        } else {
            warn!("A mod sets {name} of a new mob to {value}, which does not work");
        }
    }
    if stronger {
        living.set_health(living.get_max_health());
    }
}

fn attribute_by_name(name: &str) -> Option<&'static Attributes> {
    let name = name.strip_prefix("minecraft:").unwrap_or(name);
    let mut ids = 0..=u8::MAX;
    ids.find_map(|id| {
        let attribute = mod_attributes::by_id(id)?;
        let own = attribute.name.strip_prefix("minecraft:");
        (own.unwrap_or(attribute.name) == name).then_some(attribute)
    })
}

impl MobEntity {
    /// Baby state kept only as a negative age and the shared baby flag (zombified piglins,
    /// which never grow up).
    pub fn set_baby_by_age(&self) {
        let entity = &self.living_entity.entity;
        entity
            .age
            .store(-24000, std::sync::atomic::Ordering::Relaxed);
        entity.set_synced_data(pumpkin_data::tracked_data::ageable_mob::DATA_BABY_ID, true);
        entity.refresh_dimensions();
    }

    /// Baby state kept as a mob's own flag and synced key (vanilla zombies and piglins), so it
    /// never ages up.
    pub fn set_baby_flag(
        &self,
        flag: &std::sync::atomic::AtomicBool,
        tracked: pumpkin_data::tracked_data::TrackedData,
        baby: bool,
    ) {
        flag.store(baby, std::sync::atomic::Ordering::Relaxed);
        let entity = &self.living_entity.entity;
        entity.set_synced_data(tracked, baby);
        // Pumpkin's negative age is what reports the Bedrock baby flag.
        entity.age.store(
            if baby { -24000 } else { 0 },
            std::sync::atomic::Ordering::Relaxed,
        );
        entity.refresh_dimensions();
    }
}

#[cfg(test)]
mod mod_tests {
    use super::*;
    use crate::entity::ai::test_support::server_with_mods;
    use crate::entity::r#type::from_type;
    use crate::mods::Answer;
    use crate::mods::questions::tests::Answers;
    use crate::mods::questions::tests::bytes;
    use pumpkin_data::dimension::Dimension;
    use pumpkin_data::entity::EntityType;
    use pumpkin_data::item::Item;
    use pumpkin_util::math::vector3::Vector3;
    use std::sync::Mutex;

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn mods_equip_new_mobs() -> Result<(), Box<dyn std::error::Error>> {
        let gear = vec![("head".to_owned(), ItemStack::new(1, &Item::GOLDEN_HELMET))];
        let values = vec![("minecraft:max_health".to_owned(), 50.0f64)];
        let mods = Arc::new(Answers {
            answers: vec![(MOB_SPAWNING, Answer::Usual, bytes(&(gear, values)))],
            news: Mutex::default(),
        });
        let folder = tempfile::tempdir()?;
        let server = server_with_mods(&folder, mods).await?;
        let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
        let position = Vector3::new(1.0, 64.0, 1.0);
        let pig = from_type(&EntityType::PIG, position, &world, uuid::Uuid::new_v4());
        finalize_spawn(&pig, &world, EntitySpawnReason::Command, None);
        let living = pig.get_living_entity().ok_or("not living")?;
        assert_eq!(
            (living.get_max_health(), living.health.load()),
            (50.0, 50.0)
        );
        let worn = {
            let worn = living.entity_equipment.lock().map_err(|_| "lock")?;
            worn.get(&EquipmentSlot::HEAD).item
        };
        assert_eq!(worn, &Item::GOLDEN_HELMET);
        server.shutdown().await;
        Ok(())
    }
}
