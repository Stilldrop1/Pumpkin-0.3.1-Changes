use pumpkin_data::block_state::PistonBehavior;
use std::sync::Arc;
use std::sync::atomic::{AtomicI32, AtomicI64, AtomicU8, Ordering};

use crate::entity::player::Player;
use crate::entity::{
    Entity, EntityBase,
    living::{LivingEntity, prevents_equipment_drop},
};
use crate::plugin::api::events::player::player_armor_stand_manipulate::PlayerArmorStandManipulateEvent;
use crossbeam::atomic::AtomicCell;
use pumpkin_data::item_stack::ItemStack;
use pumpkin_data::{
    Block,
    attributes::Attributes,
    damage::DamageType,
    data_component_impl::{CustomNameImpl, EquipmentSlot, EquipmentType, EquippableImpl},
    entity::{EntityStatus, EntityType},
    game_event::GameEvent,
    item::Item,
    sound::{Sound, SoundCategory},
};
use pumpkin_nbt::{compound::NbtCompound, tag::NbtTag};
use pumpkin_protocol::bedrock::server::actor_event::ActorEventID;
use pumpkin_util::math::{
    boundingbox::EntityDimensions, euler_angle::EulerAngle, vector3::Vector3,
};

#[derive(Debug, Clone, Copy)]
pub struct PackedRotation {
    pub head: EulerAngle,
    pub body: EulerAngle,
    pub left_arm: EulerAngle,
    pub right_arm: EulerAngle,
    pub left_leg: EulerAngle,
    pub right_leg: EulerAngle,
}

impl Default for PackedRotation {
    fn default() -> Self {
        Self {
            head: EulerAngle::new(0.0, 0.0, 0.0),
            body: EulerAngle::new(0.0, 0.0, 0.0),
            left_arm: EulerAngle::new(-10.0, 0.0, -10.0),
            right_arm: EulerAngle::new(-15.0, 0.0, 10.0),
            left_leg: EulerAngle::new(-1.0, 0.0, -1.0),
            right_leg: EulerAngle::new(1.0, 0.0, 1.0),
        }
    }
}

impl From<PackedRotation> for NbtTag {
    fn from(val: PackedRotation) -> Self {
        let mut compound = NbtCompound::new();
        compound.put("Head", val.head);
        compound.put("Body", val.body);
        compound.put("LeftArm", val.left_arm);
        compound.put("RightArm", val.right_arm);
        compound.put("LeftLeg", val.left_leg);
        compound.put("RightLeg", val.right_leg);
        Self::Compound(compound)
    }
}

impl From<NbtTag> for PackedRotation {
    #[expect(clippy::unnecessary_fallible_conversions)]
    fn from(tag: NbtTag) -> Self {
        if let NbtTag::Compound(compound) = tag {
            fn get_rotation(
                compound: &NbtCompound,
                key: &'static str,
                default: EulerAngle,
            ) -> EulerAngle {
                compound
                    .get(key)
                    .and_then(|tag| tag.clone().try_into().ok())
                    .unwrap_or(default)
            }

            let default = Self::default();

            Self {
                head: get_rotation(&compound, "Head", default.head),
                body: get_rotation(&compound, "Body", default.body),
                left_arm: get_rotation(&compound, "LeftArm", default.left_arm),
                right_arm: get_rotation(&compound, "RightArm", default.right_arm),
                left_leg: get_rotation(&compound, "LeftLeg", default.left_leg),
                right_leg: get_rotation(&compound, "RightLeg", default.right_leg),
            }
        } else {
            Self::default()
        }
    }
}

pub struct ArmorStandEntity {
    pub(crate) last_damage: std::sync::OnceLock<super::LastDamage>,
    living_entity: LivingEntity,

    armor_stand_flags: AtomicU8,
    last_hit_time: AtomicI64,
    disabled_slots: AtomicI32,

    rotation: AtomicCell<PackedRotation>,
}

impl ArmorStandEntity {
    pub fn new(entity: Entity) -> Self {
        let living_entity = LivingEntity::new(entity);
        let packed_rotation = PackedRotation::default();

        Self {
            last_damage: std::sync::OnceLock::new(),
            living_entity,
            armor_stand_flags: AtomicU8::new(0),
            last_hit_time: AtomicI64::new(0),
            disabled_slots: AtomicI32::new(0),
            rotation: AtomicCell::new(packed_rotation),
        }
    }

    pub fn set_small(&self, small: bool) {
        self.set_bit_field(ArmorStandFlags::Small, small);
    }

    pub fn is_small(&self) -> bool {
        (self.armor_stand_flags.load(Ordering::Relaxed) & ArmorStandFlags::Small as u8) != 0
    }

    pub fn set_show_arms(&self, show_arms: bool) {
        self.set_bit_field(ArmorStandFlags::ShowArms, show_arms);
    }

    pub fn should_show_arms(&self) -> bool {
        (self.armor_stand_flags.load(Ordering::Relaxed) & ArmorStandFlags::ShowArms as u8) != 0
    }

    pub fn set_hide_base_plate(&self, hide_base_plate: bool) {
        self.set_bit_field(ArmorStandFlags::HideBasePlate, hide_base_plate);
    }

    pub fn should_show_base_plate(&self) -> bool {
        (self.armor_stand_flags.load(Ordering::Relaxed) & ArmorStandFlags::HideBasePlate as u8) == 0
    }

    pub fn set_marker(&self, marker: bool) {
        self.set_bit_field(ArmorStandFlags::Marker, marker);
    }

    pub fn is_marker(&self) -> bool {
        (self.armor_stand_flags.load(Ordering::Relaxed) & ArmorStandFlags::Marker as u8) != 0
    }

    fn set_bit_field(&self, bit_field: ArmorStandFlags, set: bool) {
        let current = self.armor_stand_flags.load(Ordering::Relaxed);
        let new_value = if set {
            current | bit_field as u8
        } else {
            current & !(bit_field as u8)
        };
        self.armor_stand_flags.store(new_value, Ordering::Relaxed);
        self.update_dimensions();
    }

    /// Vanilla `ArmorStand.getDefaultDimensions`: a marker has no size, a small stand half.
    fn update_dimensions(&self) {
        let dimensions = if self.is_marker() {
            EntityDimensions::new(0.0, 0.0, 0.0)
        } else if self.is_small() {
            let size = Entity::type_dimensions(&EntityType::ARMOR_STAND).scale(0.5);
            EntityDimensions::new(size.width, size.height, 0.9875)
        } else {
            Entity::type_dimensions(&EntityType::ARMOR_STAND)
        };
        self.living_entity.entity.set_default_dimensions(dimensions);
    }

    pub fn can_use_slot(&self, slot: &EquipmentSlot) -> bool {
        !matches!(slot, EquipmentSlot::Body(_) | EquipmentSlot::Saddle(_))
            && !self.is_slot_disabled(slot)
    }

    pub fn is_slot_disabled(&self, slot: &EquipmentSlot) -> bool {
        self.has_slot_bit(slot, 0)
            || (slot.slot_type() == EquipmentType::Hand && !self.should_show_arms())
    }

    /// Vanilla `disabledSlots & (1 << slot.getFilterBit(offset))`: offset 0 locks
    /// the slot, 8 locks taking or replacing, 16 locks placing.
    fn has_slot_bit(&self, slot: &EquipmentSlot, offset: i32) -> bool {
        self.disabled_slots.load(Ordering::Relaxed) & (1 << (slot.get_slot_index() + offset)) != 0
    }

    fn equipped(&self, slot: &EquipmentSlot) -> ItemStack {
        self.living_entity
            .entity_equipment
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(slot)
    }

    pub fn set_slot_disabled(&self, slot: &EquipmentSlot, disabled: bool) {
        let slot_bit = 1 << slot.get_slot_index();
        let current = self.disabled_slots.load(Ordering::Relaxed);

        let new_val = if disabled {
            current | slot_bit
        } else {
            current & !slot_bit
        };

        self.disabled_slots.store(new_val, Ordering::Relaxed);
    }

    pub fn is_invisible(&self) -> bool {
        self.get_entity().invisible.load(Ordering::Relaxed)
    }

    pub fn pack_rotation(&self) -> PackedRotation {
        self.rotation.load()
    }

    pub fn unpack_rotation(&self, packed: &PackedRotation) {
        self.rotation.store(packed.to_owned());
    }

    /// Vanilla `ArmorStand.getClickedSlot`; `height` is measured from the feet.
    fn clicked_slot(&self, height: f64) -> EquipmentSlot {
        let equipment = self
            .living_entity
            .entity_equipment
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let has = |slot: &EquipmentSlot| !equipment.get(slot).is_empty();
        let small = self.is_small();
        let height = height / self.living_entity.get_attribute_value(&Attributes::SCALE)
            * if small { 2.0 } else { 1.0 };
        let within = |from: f64, size: f64| (from..from + size).contains(&height);
        let extra = |small_value: f64, value: f64| if small { small_value } else { value };
        if within(0.1, extra(0.8, 0.45)) && has(&EquipmentSlot::FEET) {
            EquipmentSlot::FEET
        } else if within(0.9 + extra(0.3, 0.0), extra(1.0, 0.7)) && has(&EquipmentSlot::CHEST) {
            EquipmentSlot::CHEST
        } else if within(0.4, extra(1.0, 0.8)) && has(&EquipmentSlot::LEGS) {
            EquipmentSlot::LEGS
        } else if height >= 1.6 && has(&EquipmentSlot::HEAD) {
            EquipmentSlot::HEAD
        } else if !has(&EquipmentSlot::MAIN_HAND) && has(&EquipmentSlot::OFF_HAND) {
            EquipmentSlot::OFF_HAND
        } else {
            EquipmentSlot::MAIN_HAND
        }
    }

    /// Vanilla `ArmorStand.swapItem`. Returns whether the click is used up.
    fn swap_item(&self, player: &Arc<Player>, slot: &EquipmentSlot, held: &mut ItemStack) -> bool {
        const DISABLE_TAKING_OFFSET: i32 = 8;
        const DISABLE_PUTTING_OFFSET: i32 = 16;

        let worn = self.equipped(slot);
        let lock_offset = if worn.is_empty() {
            DISABLE_PUTTING_OFFSET
        } else {
            DISABLE_TAKING_OFFSET
        };
        if self.has_slot_bit(slot, lock_offset) {
            return false;
        }
        let copies = player.is_creative() && worn.is_empty() && !held.is_empty();
        if !copies && held.item_count > 1 && !worn.is_empty() {
            return false;
        }

        let entity = &self.living_entity.entity;
        if entity
            .world
            .load()
            .cancelled_by_plugin(|| PlayerArmorStandManipulateEvent {
                player: player.clone(),
                armor_stand_id: entity.entity_id,
                slot: slot.discriminant() as u8,
                cancelled: false,
            })
        {
            return true;
        }

        if copies {
            self.set_equipment(slot, &held.copy_with_count(1));
        } else if held.is_empty() || held.item_count <= 1 {
            self.set_equipment(slot, &std::mem::replace(held, worn));
        } else {
            self.set_equipment(slot, &held.split(1));
        }
        true
    }

    fn set_equipment(&self, slot: &EquipmentSlot, stack: &ItemStack) {
        let old = self
            .living_entity
            .entity_equipment
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .put(slot, stack.clone());
        self.living_entity
            .send_equipment_changes(&[(slot.clone(), stack.clone())]);
        if old.are_equal(stack) {
            return;
        }
        let entity = &self.living_entity.entity;
        let world = entity.world.load();
        let equippable = stack
            .get_data_component::<EquippableImpl>()
            .filter(|equippable| equippable.slot == slot);
        if let Some(equip_sound) = equippable.and_then(|equippable| equippable.equip_sound.as_ref())
            && !entity.silent.load(Ordering::Relaxed)
        {
            world.play_sound_event(equip_sound, SoundCategory::Neutral, &entity.pos.load());
        }
        let event = if equippable.is_some() {
            GameEvent::Equip
        } else {
            GameEvent::Unequip
        };
        world.emit_game_event(event.name(), entity.pos.load());
    }

    fn break_and_drop_items(&self) {
        let entity = self.get_entity();
        let mut armor_stand_item = ItemStack::new(1, &Item::ARMOR_STAND);
        if let Some(name) = entity.custom_name.load().as_ref().clone() {
            armor_stand_item.set_data_component(CustomNameImpl { name });
        }
        entity
            .world
            .load()
            .drop_stack(&entity.block_pos.load(), armor_stand_item);

        self.on_break();
    }

    /// Vanilla `ArmorStand.brokenByAnything`: the sound, and what it wore and held.
    fn on_break(&self) {
        let entity = self.get_entity();
        let world = entity.world.load();
        world.play_sound(
            Sound::EntityArmorStandBreak,
            SoundCategory::Neutral,
            &entity.pos.load(),
        );

        let equipment = std::mem::take(
            &mut self
                .living_entity
                .entity_equipment
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .equipment,
        );
        for stack in equipment.into_values() {
            if !stack.is_empty() && !prevents_equipment_drop(&stack) {
                world.drop_stack(&entity.block_pos.load().up(), stack);
            }
        }
    }

    /// Spawns break particles at the armor stand's position.
    fn spawn_break_particles(entity: &Entity) {
        let world = entity.world.load();
        let pos = entity.pos.load();
        let width = entity.width();
        let height = entity.height();

        // ArmorStand.showBreakingParticles
        world.spawn_block_particle(
            Vector3::new(pos.x, pos.y + f64::from(height) / 1.5, pos.z),
            Vector3::new(width / 4.0, height / 4.0, width / 4.0),
            0.05,
            10,
            Block::OAK_PLANKS.default_state.id.as_u16(),
        );
    }
}

impl EntityBase for ArmorStandEntity {
    fn ignore_explosion(
        &self,
        explosion: &crate::world::Explosion<'_>,
        world: &crate::world::World,
    ) -> bool {
        self.is_invisible() || !explosion.should_affect_blocklike_entities(world)
    }

    fn piston_push_reaction(&self) -> PistonBehavior {
        if self.is_marker() {
            PistonBehavior::Ignore
        } else {
            PistonBehavior::Normal
        }
    }

    fn can_hit(&self) -> bool {
        !self.get_entity().is_removed() && !self.is_marker()
    }

    fn can_be_seen_by_anyone(&self) -> bool {
        !self.is_invisible() && !self.is_marker()
    }

    fn write_custom_nbt(&self, nbt: &mut NbtCompound) {
        let disabled_slots = self.disabled_slots.load(Ordering::Relaxed);
        // ...

        nbt.put_bool("Invisible", self.is_invisible());
        nbt.put_bool("Small", self.is_small());
        nbt.put_bool("ShowArms", self.should_show_arms());
        nbt.put_int("DisabledSlots", disabled_slots);
        nbt.put_bool("NoBasePlate", !self.should_show_base_plate());
        if self.is_marker() {
            nbt.put_bool("Marker", true);
        }

        nbt.put("Pose", self.pack_rotation());
    }

    fn read_custom_nbt(&self, nbt: &NbtCompound) {
        let mut flags = 0u8;
        // ...

        if let Some(invisible) = nbt.get_bool("Invisible")
            && invisible
        {
            self.get_entity().set_invisible(invisible);
        }

        if let Some(small) = nbt.get_bool("Small")
            && small
        {
            flags |= ArmorStandFlags::Small as u8;
        }

        if let Some(show_arms) = nbt.get_bool("ShowArms")
            && show_arms
        {
            flags |= ArmorStandFlags::ShowArms as u8;
        }

        if let Some(disabled_slots) = nbt.get_int("DisabledSlots") {
            self.disabled_slots.store(disabled_slots, Ordering::Relaxed);
        }

        if let Some(no_base_plate) = nbt.get_bool("NoBasePlate")
            && no_base_plate
        {
            flags |= ArmorStandFlags::HideBasePlate as u8;
        }

        if let Some(marker) = nbt.get_bool("Marker")
            && marker
        {
            flags |= ArmorStandFlags::Marker as u8;
        }

        self.armor_stand_flags.store(flags, Ordering::Relaxed);
        self.update_dimensions();

        if let Some(pose_tag) = nbt.get("Pose") {
            let packed: PackedRotation = pose_tag.clone().into();
            self.unpack_rotation(&packed);
        }
    }

    fn get_entity(&self) -> &Entity {
        &self.living_entity.entity
    }

    fn get_living_entity(&self) -> Option<&LivingEntity> {
        Some(&self.living_entity)
    }

    fn kill(&self, _caller: &dyn EntityBase) {
        let entity = self.get_entity();
        let world = entity.world.load_full();
        let context = crate::world::game_event::GameEventContext::new(Some(self), None);
        if world.discard_entity(self) {
            world.emit_game_event_with_context(
                pumpkin_data::game_event::GameEvent::EntityDie.name(),
                entity.pos.load(),
                &context,
            );
        }
    }

    /// Vanilla `ArmorStand.interact`. Clients before 26.1 send the click a second time
    /// without its position.
    fn interact_at(
        &self,
        player: &Arc<Player>,
        item_stack: &mut ItemStack,
        hand: pumpkin_util::Hand,
        location: Option<Vector3<f64>>,
    ) -> Option<bool> {
        if let Some(location) = location
            && !self.is_marker()
            && item_stack.item != &Item::NAME_TAG
        {
            if player.is_spectator() {
                return Some(true);
            }
            if item_stack.is_empty() {
                let clicked = self.clicked_slot(location.y);
                let slot = if self.is_slot_disabled(&clicked) {
                    EquipmentSlot::MAIN_HAND
                } else {
                    clicked
                };
                if !self.equipped(&slot).is_empty() && self.swap_item(player, &slot, item_stack) {
                    return Some(true);
                }
            } else {
                let slot = item_stack
                    .get_data_component::<EquippableImpl>()
                    .map(|equippable| equippable.slot.clone())
                    .filter(|slot| self.can_use_slot(slot))
                    .unwrap_or(EquipmentSlot::MAIN_HAND);
                if self.is_slot_disabled(&slot) {
                    return Some(false);
                }
                if self.swap_item(player, &slot, item_stack) {
                    return Some(true);
                }
            }
        }
        self.interact_with_hand(player, item_stack, hand)
    }

    fn damage_with_context(
        &self,
        _caller: &dyn EntityBase,
        _amount: f32,
        damage_type: DamageType,
        _position: Option<Vector3<f64>>,
        source: Option<&dyn EntityBase>,
        cause: Option<&dyn EntityBase>,
    ) -> bool {
        let entity = self.get_entity();
        if entity.is_removed() {
            return false;
        }

        let world = entity.world.load();

        // Vanilla: only mob attackers are stopped by `mobGriefing`.
        if cause
            .is_some_and(|cause| cause.get_mob().is_some() && !world.may_grief(cause.get_entity()))
        {
            return false;
        }

        if self
            .get_entity()
            .world
            .load()
            .has_live_tag(&damage_type, "minecraft:bypasses_invulnerability")
        {
            super::kill_with_damage(self, &self.last_damage, cause);
            return false;
        }

        if entity.is_invulnerable_to(&damage_type, cause) || self.is_invisible() || self.is_marker()
        {
            return false;
        }

        if self
            .get_entity()
            .world
            .load()
            .has_live_tag(&damage_type, "minecraft:is_explosion")
        {
            self.on_break();
            super::kill_with_damage(self, &self.last_damage, cause);
            return false;
        }

        // TODO: IGNITES_ARMOR_STANDS (in_fire, campfire) - set on fire
        // TODO: BURNS_ARMOR_STANDS (on_fire) - reduce health

        let can_break = self
            .get_entity()
            .world
            .load()
            .has_live_tag(&damage_type, "minecraft:can_break_armor_stand");
        let always_kills = self
            .get_entity()
            .world
            .load()
            .has_live_tag(&damage_type, "minecraft:always_kills_armor_stands");

        if !can_break && !always_kills {
            return false;
        }

        let attacker = cause.or(source);
        if let Some(attacker) = attacker
            && let Some(player) = attacker.get_player()
        {
            if !player
                .abilities
                .try_lock()
                .is_ok_and(|a| a.allow_modify_world)
            {
                return false;
            } else if player.is_creative() {
                Self::spawn_break_particles(entity);
                super::kill_with_damage(self, &self.last_damage, cause);
                return true;
            }
        }

        let time = world
            .level_time
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .query_gametime();

        if time - self.last_hit_time.load(Ordering::Relaxed) > 5 && !always_kills {
            world.send_entity_status(entity, EntityStatus::ArmorstandWobble, ActorEventID::None);
            world.play_sound(
                Sound::EntityArmorStandHit,
                SoundCategory::Neutral,
                &entity.block_pos.load().to_f64(),
            );
            world.emit_game_event_with_context(
                pumpkin_data::game_event::GameEvent::EntityDamage.name(),
                entity.pos.load(),
                &crate::world::game_event::GameEventContext::new(cause, None),
            );
            self.last_hit_time.store(time, Ordering::Relaxed);
        } else {
            Self::spawn_break_particles(entity);
            world.play_sound(
                Sound::EntityArmorStandBreak,
                SoundCategory::Neutral,
                &entity.block_pos.load().to_f64(),
            );
            self.break_and_drop_items();
            super::kill_with_damage(self, &self.last_damage, cause);
        }

        true
    }

    fn get_gravity(&self) -> f64 {
        0.08
    }

    fn cast_any(&self) -> &dyn std::any::Any {
        self
    }
}

pub enum ArmorStandFlags {
    /// Small armor stand Flag
    Small = 1,
    /// Show arms Flag
    ShowArms = 4,
    /// Hide base plate fLag
    HideBasePlate = 8,
    /// Marker Flag
    Marker = 16,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::TestWorld;
    use crate::{
        entity::ai::test_support::java_sound_recipient,
        plugin::{BoxFuture, EventPriority, EventRwHandler},
        server::Server,
        test_support::TestServer,
    };
    use pumpkin_data::dimension::Dimension;
    use pumpkin_util::{Hand, text::TextComponent};
    use pumpkin_world::chunk::ChunkData;

    #[tokio::test]
    async fn base_plate_survives_saving_and_loading() {
        let world = TestWorld::new();
        let stand = || {
            ArmorStandEntity::new(Entity::new(
                world.clone(),
                Vector3::new(0.5, 64.0, 0.5),
                &EntityType::ARMOR_STAND,
            ))
        };
        for (tag, shown) in [(Some(true), false), (Some(false), true), (None, true)] {
            let mut nbt = NbtCompound::new();
            if let Some(tag) = tag {
                nbt.put_bool("NoBasePlate", tag);
            }
            let loaded = stand();
            loaded.read_custom_nbt(&nbt);
            assert_eq!(loaded.should_show_base_plate(), shown, "{tag:?}");

            let mut saved = NbtCompound::new();
            loaded.write_custom_nbt(&mut saved);
            assert_eq!(saved.get_bool("NoBasePlate"), Some(!shown), "{tag:?}");
        }
    }

    #[tokio::test]
    async fn a_broken_stand_drops_its_name_and_everything_it_wore() {
        let world = TestWorld::new();
        let pos = Vector3::new(8.5, 64.0, 8.5);
        world.level.loaded_chunks.insert(
            pos.to_block_pos().chunk_position(),
            ChunkData::empty_sync(0, 0),
        );
        let stand =
            ArmorStandEntity::new(Entity::new(world.clone(), pos, &EntityType::ARMOR_STAND));
        stand
            .get_entity()
            .set_custom_name(TextComponent::text("Guard"));
        for (slot, item) in [
            (EquipmentSlot::HEAD, &Item::IRON_HELMET),
            (EquipmentSlot::MAIN_HAND, &Item::STICK),
        ] {
            stand
                .living_entity
                .entity_equipment
                .lock()
                .unwrap()
                .put(&slot, ItemStack::new(1, item));
        }

        stand.break_and_drop_items();
        let mut dropped: Vec<_> = world
            .entities
            .load()
            .iter()
            .filter_map(|entity| {
                let stack = entity
                    .clone()
                    .get_item_entity()?
                    .get_item_stack()
                    .lock()
                    .unwrap()
                    .clone();
                Some((stack.item.registry_key, stack.get_custom_name().is_some()))
            })
            .collect();
        dropped.sort_unstable();
        assert_eq!(
            dropped,
            [
                ("armor_stand", true),
                ("iron_helmet", false),
                ("stick", false)
            ]
        );
    }

    /// Each slot has its own lock bits: vanilla `EquipmentSlot.getFilterBit`.
    #[tokio::test]
    async fn locking_one_slot_leaves_the_others_open() {
        let world = TestWorld::new();
        let stand = ArmorStandEntity::new(Entity::new(
            world.clone(),
            Vector3::new(0.5, 64.0, 0.5),
            &EntityType::ARMOR_STAND,
        ));
        stand.set_show_arms(true);
        let slots = [
            EquipmentSlot::MAIN_HAND,
            EquipmentSlot::FEET,
            EquipmentSlot::LEGS,
            EquipmentSlot::CHEST,
            EquipmentSlot::HEAD,
            EquipmentSlot::OFF_HAND,
        ];
        for (bit, locked) in slots.iter().enumerate() {
            stand.disabled_slots.store(1 << bit, Ordering::Relaxed);
            for slot in &slots {
                assert_eq!(stand.is_slot_disabled(slot), slot == locked);
            }
            stand.disabled_slots.store(0, Ordering::Relaxed);
            stand.set_slot_disabled(locked, true);
            assert_eq!(stand.disabled_slots.load(Ordering::Relaxed), 1 << bit);
        }
    }

    struct Refuse;

    impl EventRwHandler<PlayerArmorStandManipulateEvent> for Refuse {
        fn handle<'a>(
            &'a self,
            _: &'a Arc<Server>,
            event: &'a mut PlayerArmorStandManipulateEvent,
        ) -> BoxFuture<'a, ()> {
            Box::pin(async move { event.cancelled = true })
        }
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_player_dresses_and_undresses_a_stand_unless_it_is_locked() {
        let server = TestServer::new();
        let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
        let (player, _peer) = java_sound_recipient(&server, &world, "Dresser").unwrap();
        let stand = ArmorStandEntity::new(Entity::new(
            world,
            Vector3::new(0.5, 64.0, 0.5),
            &EntityType::ARMOR_STAND,
        ));
        let click = |height: f64, held: &mut ItemStack| {
            stand.interact_at(
                &player,
                held,
                Hand::Right,
                Some(Vector3::new(0.0, height, 0.0)),
            )
        };
        let worn = || stand.equipped(&EquipmentSlot::HEAD).item.registry_key;
        let helmet = || ItemStack::new(1, &Item::IRON_HELMET);

        let mut held = helmet();
        assert_eq!(click(0.5, &mut held), Some(true));
        assert!(held.is_empty());
        assert_eq!(worn(), "iron_helmet");
        assert_eq!(click(1.7, &mut held), Some(true));
        assert_eq!(held.item.registry_key, "iron_helmet");
        assert_eq!(worn(), "air");

        // Bit 16 above the head slot only stops putting something on.
        stand.disabled_slots.store(1 << (4 + 16), Ordering::Relaxed);
        click(0.5, &mut held);
        assert_eq!(held.item.registry_key, "iron_helmet");
        assert_eq!(worn(), "air");

        stand.disabled_slots.store(0, Ordering::Relaxed);
        server
            .plugin_manager
            .register_blocking(Arc::new(Refuse), EventPriority::Normal, None);
        click(0.5, &mut held);
        assert_eq!(held.item.registry_key, "iron_helmet");
        assert_eq!(worn(), "air");
    }
}
