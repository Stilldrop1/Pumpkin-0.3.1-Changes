use std::sync::Arc;

use crate::enchantment::effects::{DamageEntity, EnchantmentEntityEffectExt};
use crate::entity::attributes::{Modifier, ModifierOperation, send_attribute_updates_for_living};
use crate::entity::living::{LivingEntity, attribute_modifier_slot_matches};
use crate::entity::player::Player;
use crate::entity::projectile::arrow::ArrowEntity;
use crate::entity::{Entity, EntityBase};
use crate::world::World;
use crate::world::loot::LootContextParameters;
use pumpkin_data::damage::DamageType;
use pumpkin_data::data_component_impl::{EquipmentSlot, Operation};
use pumpkin_data::enchantment::{
    ConditionalEffect, Enchantment, EnchantmentEntityEffect, EnchantmentTarget,
    EnchantmentValueEffect, LevelBasedValue,
};
use pumpkin_data::entity::EntityType;
use pumpkin_data::item::Item;
use pumpkin_data::item_stack::ItemStack;
use pumpkin_data::pack_enchantments::FIRST_ID;
use pumpkin_data::tag::{self, Tag, Taggable};
use pumpkin_inventory::Inventory;
use pumpkin_util::loot_table::LootCondition;
use pumpkin_util::math::position::BlockPos;
use pumpkin_util::math::vector3::Vector3;
use pumpkin_util::random::{RandomGenerator, get_seed, xoroshiro128::Xoroshiro};

pub type ActiveLocationEffectKey = (EquipmentSlot, u8, usize);

/// Data-driven helper for enchantment effects matching vanilla `EnchantmentHelper`.
pub struct EnchantmentHelper;

impl EnchantmentHelper {
    /// Returns the highest level on equipment slots allowed by the enchantment.
    #[must_use]
    pub fn get_enchantment_level(
        enchantment: &'static Enchantment,
        caller: &dyn crate::entity::EntityBase,
    ) -> i32 {
        use crate::entity::living::attribute_modifier_slot_matches;
        use pumpkin_data::data_component_impl::EquipmentSlot;
        use pumpkin_inventory::Inventory;
        let Some(living) = caller.get_living_entity() else {
            return 0;
        };
        let level = |slot: &EquipmentSlot, stack: &ItemStack| {
            if !stack.is_empty()
                && enchantment
                    .slots
                    .iter()
                    .any(|group| attribute_modifier_slot_matches(group, slot))
            {
                stack.get_enchantment_level(enchantment)
            } else {
                0
            }
        };
        caller.get_player().map_or_else(
            || {
                living
                    .entity_equipment
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .equipment
                    .iter()
                    .map(|(slot, stack)| level(slot, stack))
                    .max()
                    .unwrap_or(0)
            },
            |player| {
                let main_hand = level(&EquipmentSlot::MAIN_HAND, &living.held_item(caller));
                player
                    .inventory
                    .equipment_slots
                    .iter()
                    .map(|(index, slot)| level(slot, &player.inventory.get_stack(*index)))
                    .max()
                    .unwrap_or(0)
                    .max(main_hand)
            },
        )
    }

    /// Iterates through enchantments on an item stack, matching vanilla `runIterationOnItem`.
    pub fn run_iteration_on_item<F>(item_stack: &ItemStack, mut visitor: F)
    where
        F: FnMut(&'static Enchantment, i32),
    {
        if let Some(enchantments) = item_stack.active_enchantments() {
            for (enchantment, level) in enchantments.enchantment.iter() {
                visitor(enchantment, *level);
            }
        }
    }

    /// Visits the enchantments of everything that `holder` wears or holds in a fitting slot.
    fn for_equipment(holder: &dyn EntityBase, mut visit: impl FnMut(&'static Enchantment, i32)) {
        let Some(living) = holder.get_living_entity() else {
            return;
        };
        // Requirements can look at the equipment, so it can't stay locked.
        for (slot, stack) in Self::equipped_stacks(living, holder.get_player()) {
            Self::run_iteration_on_item(&stack, |enchantment, level| {
                let mut slots = enchantment.slots.iter();
                if slots.any(|group| attribute_modifier_slot_matches(group, &slot)) {
                    visit(enchantment, level);
                }
            });
        }
    }

    /// What requirements see when an effect is only about an item.
    fn item_context(item: &ItemStack) -> LootContextParameters<'static> {
        LootContextParameters {
            tool: Some(item.clone()),
            ..Default::default()
        }
    }

    /// What requirements see when `user` uses an enchanted item.
    #[must_use]
    pub fn user_context<'a>(
        world: &'a World,
        user: &'a dyn EntityBase,
    ) -> LootContextParameters<'a> {
        LootContextParameters {
            world: Some(world),
            this_entity: Some(user),
            position: Some(user.get_entity().pos.load()),
            ..Default::default()
        }
    }

    /// What requirements see when `victim` is hurt.
    #[must_use]
    pub fn hit_context<'a>(
        world: &'a World,
        victim: &'a dyn EntityBase,
        attacker: Option<&'a dyn EntityBase>,
        direct_entity: Option<&'a dyn EntityBase>,
        damage_type: DamageType,
    ) -> LootContextParameters<'a> {
        LootContextParameters {
            killer_entity: attacker,
            direct_killer_entity: direct_entity,
            damage_type: Some(damage_type),
            ..Self::user_context(world, victim)
        }
    }

    /// Whether the requirements of an effect on the item itself are met.
    #[must_use]
    pub fn item_meets(requirements: LootCondition, item: &ItemStack, level: i32) -> bool {
        Self::requirements_match(Some(requirements), &Self::item_context(item), level)
    }

    /// Runs `value` through the effects whose requirements are met.
    fn change(
        effects: &[ConditionalEffect<EnchantmentValueEffect>],
        level: i32,
        params: &LootContextParameters<'_>,
        value: &mut f32,
    ) {
        for own in effects {
            if Self::requirements_match(own.requirements, params, level) {
                *value = own.effect.process(level, *value);
            }
        }
    }

    fn modify(
        item: &ItemStack,
        base: f32,
        params: &LootContextParameters<'_>,
        effects: impl Fn(&'static Enchantment) -> &'static [ConditionalEffect<EnchantmentValueEffect>],
    ) -> f32 {
        let mut value = base;
        Self::run_iteration_on_item(item, |enchantment, level| {
            Self::change(effects(enchantment), level, params, &mut value);
        });
        value
    }

    /// The entry for the highest level of an effect that lists one value for each level.
    #[must_use]
    pub fn pick_highest_level<T>(
        item: &ItemStack,
        list: impl Fn(&'static Enchantment) -> &'static [T],
    ) -> Option<&'static T> {
        let mut best = None;
        Self::run_iteration_on_item(item, |enchantment, level| {
            let values = list(enchantment);
            if !values.is_empty() && best.is_none_or(|(highest, _)| level > highest) {
                best = Some((level, values));
            }
        });
        let (level, values) = best?;
        let index = usize::try_from(level).ok()?.min(values.len());
        values.get(index.checked_sub(1)?)
    }

    /// Whether something that `victim` wears lets it ignore this damage (e.g. Frost Walker).
    #[must_use]
    pub fn is_immune_to_damage(
        victim: &dyn EntityBase,
        damage_type: DamageType,
        direct_entity: Option<&dyn EntityBase>,
        attacker: Option<&dyn EntityBase>,
    ) -> bool {
        let world = victim.get_entity().world.load_full();
        let params = Self::hit_context(&world, victim, attacker, direct_entity, damage_type);
        let mut immune = false;
        Self::for_equipment(victim, |enchantment, level| {
            let mut effects = enchantment.effects.damage_immunity.iter();
            immune |= effects.any(|own| Self::requirements_match(own.requirements, &params, level));
        });
        immune
    }

    /// Whether any enchantment on the item is in `tag`.
    #[must_use]
    pub fn has_tag(item_stack: &ItemStack, tag: &'static Tag) -> bool {
        let mut found = false;
        Self::run_iteration_on_item(item_stack, |enchantment, _| {
            found |= enchantment.has_tag(tag);
        });
        found
    }

    /// Applies projectile-spawned enchantment effects (e.g. Flame ignites the projectile for 100s).
    pub fn on_projectile_spawned(
        weapon: &ItemStack,
        projectile_entity: &Entity,
        arrow: Option<&ArrowEntity>,
    ) {
        let world = projectile_entity.world.load_full();
        Self::run_iteration_on_item(weapon, |enchantment, level| {
            for conditional_effect in enchantment.effects.projectile_spawned {
                let params = Self::user_context(&world, projectile_entity);
                if !Self::requirements_match(conditional_effect.requirements, &params, level) {
                    continue;
                }
                conditional_effect.effect.apply(
                    &world,
                    level,
                    None,
                    Some(projectile_entity),
                    projectile_entity.pos.load(),
                );
                if let EnchantmentEntityEffect::Ignite { .. } = &conditional_effect.effect
                    && let Some(arrow) = arrow
                {
                    arrow.set_flame(true);
                }
            }
        });
    }

    /// Applies the post-attack enchantment effects of the victim's equipment and the attacker's
    /// weapon, mirroring vanilla `doPostAttackEffectsWithItemSource`.
    pub fn on_post_attack(
        attacker: &dyn EntityBase,
        victim: &dyn EntityBase,
        weapon: &ItemStack,
        damage_type: DamageType,
    ) {
        let world = victim.get_entity().world.load_full();
        Self::apply_post_attack_effects(
            &world,
            victim,
            Some(weapon),
            Some(attacker),
            Some(attacker),
            damage_type,
        );
    }

    pub fn do_post_attack_effects(
        victim: &dyn EntityBase,
        attacker: Option<&dyn EntityBase>,
        direct_entity: Option<&dyn EntityBase>,
        damage_type: DamageType,
    ) {
        let weapon = attacker.and_then(|attacker| {
            attacker
                .get_living_entity()
                .map(|living| living.weapon_item(attacker))
        });
        Self::on_post_attack_with_item_source(
            victim,
            weapon.as_ref(),
            attacker,
            direct_entity,
            damage_type,
        );
    }

    pub fn on_post_attack_with_item_source(
        victim: &dyn EntityBase,
        weapon: Option<&ItemStack>,
        attacker: Option<&dyn EntityBase>,
        direct_entity: Option<&dyn EntityBase>,
        damage_type: DamageType,
    ) {
        let world = victim.get_entity().world.load_full();
        let weapon = weapon
            .filter(|_| attacker.is_some_and(|attacker| attacker.get_living_entity().is_some()));
        Self::apply_post_attack_effects(
            &world,
            victim,
            weapon,
            attacker,
            direct_entity,
            damage_type,
        );
    }

    pub(crate) fn equipped_stacks(
        living: &LivingEntity,
        player: Option<&Player>,
    ) -> Vec<(EquipmentSlot, ItemStack)> {
        let mut stacks = Vec::new();
        Self::visit_equipped_stacks(living, player, |slot, stack| {
            stacks.push((slot.clone(), stack.clone()));
        });
        stacks
    }

    pub(crate) fn visit_equipped_stacks(
        living: &LivingEntity,
        player: Option<&Player>,
        mut visit: impl FnMut(&EquipmentSlot, &ItemStack),
    ) {
        if let Some(player) = player {
            let main = player
                .inventory
                .main_inventory
                .read()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            visit(
                &EquipmentSlot::MAIN_HAND,
                &main[player.inventory.get_selected_slot() as usize],
            );
        }
        let equipment = living
            .entity_equipment
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        match player {
            Some(player) => {
                for slot in player.inventory.equipment_slots.values() {
                    visit(
                        slot,
                        equipment.equipment.get(slot).unwrap_or(ItemStack::EMPTY),
                    );
                }
            }
            None => {
                for (slot, stack) in &equipment.equipment {
                    visit(slot, stack);
                }
            }
        }
    }

    fn requirements_match(
        requirements: Option<LootCondition>,
        params: &LootContextParameters<'_>,
        level: i32,
    ) -> bool {
        requirements.is_none_or(|requirements| {
            let params = LootContextParameters {
                enchantment_level: Some(level),
                ..params.clone()
            };
            crate::world::loot::test_loot_condition(requirements, &params)
        })
    }

    fn post_attack_target<'a>(
        affected: Option<EnchantmentTarget>,
        victim: &'a dyn EntityBase,
        attacker: Option<&'a dyn EntityBase>,
        direct_entity: Option<&'a dyn EntityBase>,
    ) -> Option<&'a Entity> {
        match affected? {
            EnchantmentTarget::Attacker => attacker.map(EntityBase::get_entity),
            EnchantmentTarget::DamagingEntity => direct_entity.map(EntityBase::get_entity),
            EnchantmentTarget::Victim => Some(victim.get_entity()),
        }
    }

    fn apply_post_attack_effect(
        world: &Arc<World>,
        level: i32,
        effect: &EnchantmentEntityEffect,
        owner: Option<&Arc<Player>>,
        target: &Entity,
        holder: &dyn EntityBase,
        slot: &EquipmentSlot,
    ) {
        match effect {
            EnchantmentEntityEffect::AllOf(effects) => {
                for effect in *effects {
                    Self::apply_post_attack_effect(
                        world, level, effect, owner, target, holder, slot,
                    );
                }
            }
            EnchantmentEntityEffect::ChangeItemDamage { amount } => {
                if let Some(living) = holder.get_living_entity() {
                    living.damage_equipped_item(world, slot, amount.calculate(level) as i32);
                }
            }
            EnchantmentEntityEffect::DamageEntity {
                min_damage,
                max_damage,
                damage_type,
            } => {
                let mut rng = RandomGenerator::Xoroshiro(Xoroshiro::from_seed(get_seed()));
                let damage =
                    DamageEntity::new(min_damage.clone(), max_damage.clone(), *damage_type)
                        .calculate_damage(level, &mut rng);
                let damage_type = damage_type.copied().unwrap_or(DamageType::GENERIC);
                let target_entity = world
                    .get_player_by_id(target.entity_id)
                    .map(|p| p as Arc<dyn EntityBase>)
                    .or_else(|| world.get_entity_by_id(target.entity_id));
                if let Some(target_entity) = target_entity {
                    target_entity.damage_with_context(
                        target_entity.as_ref(),
                        damage,
                        damage_type,
                        None,
                        Some(holder),
                        Some(holder),
                    );
                }
            }
            EnchantmentEntityEffect::Ignite { duration } => {
                target.set_on_fire_by_entity(duration.calculate(level), holder.get_entity());
            }
            _ => effect.apply(world, level, owner, Some(target), target.pos.load()),
        }
    }

    fn apply_post_attack_effects(
        world: &Arc<World>,
        victim: &dyn EntityBase,
        weapon: Option<&ItemStack>,
        attacker: Option<&dyn EntityBase>,
        direct_entity: Option<&dyn EntityBase>,
        damage_type: DamageType,
    ) {
        let victim_entity = victim.get_entity();
        let params = LootContextParameters {
            world: Some(world.as_ref()),
            this_entity: Some(victim),
            killer_entity: attacker,
            direct_killer_entity: direct_entity,
            position: Some(victim_entity.pos.load()),
            damage_type: Some(damage_type),
            ..Default::default()
        };

        if let Some(living) = victim.get_living_entity() {
            let owner = world.get_player_by_id(victim_entity.entity_id);
            for (slot, stack) in Self::equipped_stacks(living, owner.as_deref()) {
                Self::run_iteration_on_item(&stack, |enchantment, level| {
                    if !enchantment
                        .slots
                        .iter()
                        .any(|group| attribute_modifier_slot_matches(group, &slot))
                    {
                        return;
                    }
                    for targeted_effect in enchantment.get_post_attack_effects() {
                        if targeted_effect.enchanted != Some(EnchantmentTarget::Victim)
                            || !Self::requirements_match(
                                targeted_effect.requirements,
                                &params,
                                level,
                            )
                        {
                            continue;
                        }
                        if let Some(target) = Self::post_attack_target(
                            targeted_effect.affected,
                            victim,
                            attacker,
                            direct_entity,
                        ) {
                            Self::apply_post_attack_effect(
                                world,
                                level,
                                &targeted_effect.effect,
                                owner.as_ref(),
                                target,
                                victim,
                                &slot,
                            );
                        }
                    }
                });
            }
        }

        if let Some(weapon) = weapon
            && let Some(attacker) = attacker
        {
            let owner = world.get_player_by_id(attacker.get_entity().entity_id);
            Self::run_iteration_on_item(weapon, |enchantment, level| {
                if !enchantment
                    .slots
                    .iter()
                    .any(|group| attribute_modifier_slot_matches(group, &EquipmentSlot::MAIN_HAND))
                {
                    return;
                }
                for targeted_effect in enchantment.get_post_attack_effects() {
                    if targeted_effect.enchanted != Some(EnchantmentTarget::Attacker)
                        || !Self::requirements_match(targeted_effect.requirements, &params, level)
                    {
                        continue;
                    }
                    if let Some(target) = Self::post_attack_target(
                        targeted_effect.affected,
                        victim,
                        Some(attacker),
                        direct_entity,
                    ) {
                        Self::apply_post_attack_effect(
                            world,
                            level,
                            &targeted_effect.effect,
                            owner.as_ref(),
                            target,
                            attacker,
                            &EquipmentSlot::MAIN_HAND,
                        );
                    }
                }
            });
        }
    }

    /// Computes projectile spread angle using data-driven projectile spread effects.
    #[must_use]
    pub fn process_projectile_spread(
        weapon: &ItemStack,
        base: f32,
        params: &LootContextParameters<'_>,
    ) -> f32 {
        Self::modify(weapon, base, params, |own| own.effects.projectile_spread)
    }

    /// Computes projectile count using data-driven projectile count effects.
    #[must_use]
    pub fn process_projectile_count(weapon: &ItemStack, base_count: usize) -> usize {
        let params = Self::item_context(weapon);
        Self::modify(weapon, base_count as f32, &params, |own| {
            own.effects.projectile_count
        }) as usize
    }

    /// Computes projectile piercing level using data-driven piercing effects.
    #[must_use]
    pub fn process_projectile_piercing(weapon: &ItemStack, ammo: &ItemStack, base: u8) -> u8 {
        let params = Self::item_context(ammo);
        Self::modify(weapon, f32::from(base), &params, |own| {
            own.effects.projectile_piercing
        }) as u8
    }

    /// Whether data packs say that a shot never uses it up.
    #[must_use]
    pub fn keeps_ammo(projectile: &ItemStack) -> bool {
        projectile.item.is_tagged_with("#pumpkin:never_used_up") == Some(true)
    }

    /// Computes ammo use using data-driven ammo use effects (e.g. Infinity).
    #[must_use]
    pub fn process_ammo_use(weapon: &ItemStack, projectile: &ItemStack, base_ammo: i32) -> i32 {
        if Self::keeps_ammo(projectile) {
            return 0;
        }
        let params = Self::item_context(projectile);
        Self::modify(weapon, base_ammo as f32, &params, |own| {
            // Infinity is only for normal arrows.
            if own.id < FIRST_ID && projectile.item.id != Item::ARROW.id {
                &[]
            } else {
                own.effects.ammo_use
            }
        }) as i32
    }

    /// Modifies damage using data-driven damage effects (e.g. Power / Sharpness).
    #[must_use]
    pub fn modify_damage(
        weapon: &ItemStack,
        base_damage: f64,
        params: &LootContextParameters<'_>,
    ) -> f64 {
        let mut damage = base_damage;
        Self::run_iteration_on_item(weapon, |enchantment, level| {
            if enchantment.id < FIRST_ID {
                enchantment.modify_damage(level, &mut damage);
            } else {
                let mut own = damage as f32;
                Self::change(enchantment.effects.damage, level, params, &mut own);
                damage = f64::from(own);
            }
        });
        damage
    }

    /// Modifies damage against a specific target type (e.g. Impaling, Smite, Bane of Arthropods, Sharpness).
    #[must_use]
    pub fn modify_damage_against(
        weapon: &ItemStack,
        base_damage: f64,
        params: &LootContextParameters<'_>,
    ) -> f64 {
        let victim_type = params
            .this_entity
            .map(|victim| victim.get_entity().entity_type);
        let mut damage = base_damage;
        Self::run_iteration_on_item(weapon, |enchantment, level| {
            if enchantment.id < FIRST_ID {
                enchantment.modify_damage_against(level, &mut damage, victim_type);
            } else {
                let mut own = damage as f32;
                Self::change(enchantment.effects.damage, level, params, &mut own);
                damage = f64::from(own);
            }
        });
        damage
    }

    /// Applies post-attack enchantment effects for a thrown trident hitting `victim`.
    pub fn on_trident_post_attack(
        world: &Arc<World>,
        trident: &Entity,
        owner: Option<&dyn EntityBase>,
        victim: &dyn EntityBase,
        weapon: &ItemStack,
    ) {
        let attacker = owner.unwrap_or(trident);
        Self::apply_post_attack_effects(
            world,
            victim,
            Some(weapon),
            Some(attacker),
            Some(trident),
            DamageType::TRIDENT,
        );
    }

    /// Modifies smash / fall-based damage using data-driven effects (e.g. Density).
    #[must_use]
    pub fn modify_fall_based_damage(
        weapon: &ItemStack,
        base: f32,
        params: &LootContextParameters<'_>,
    ) -> f32 {
        Self::modify(weapon, base, params, |own| {
            own.effects.smash_damage_per_fallen_block
        })
    }

    /// Modifies knockback using data-driven knockback effects (e.g. Punch / Knockback).
    #[must_use]
    pub fn modify_knockback(
        weapon: &ItemStack,
        base: f32,
        params: &LootContextParameters<'_>,
    ) -> f32 {
        Self::modify(weapon, base, params, |own| own.effects.knockback)
    }

    #[must_use]
    pub fn modify_melee_knockback(
        weapon: &ItemStack,
        base: f32,
        params: &LootContextParameters<'_>,
    ) -> f32 {
        Self::modify(weapon, base, params, |own| {
            if *own == Enchantment::PUNCH {
                &[]
            } else {
                own.effects.knockback
            }
        })
    }

    /// Modifies armor effectiveness using data-driven effects (e.g. Breach).
    #[must_use]
    pub fn modify_armor_effectiveness(
        weapon: &ItemStack,
        base: f32,
        params: &LootContextParameters<'_>,
    ) -> f32 {
        Self::modify(weapon, base, params, |own| own.effects.armor_effectiveness)
    }

    /// Modifies crossbow charge time using data-driven charge time effects (e.g. Quick Charge).
    #[must_use]
    pub fn modify_crossbow_charge_time(weapon: &ItemStack, base_ticks: i32) -> i32 {
        let mut charge_time = base_ticks as f32;
        if let Some(enchantments) = weapon.active_enchantments() {
            for (enchantment, level) in enchantments.enchantment.iter() {
                let mut change_sec = 0.0f32;
                enchantment.modify_crossbow_charge_time(*level, &mut change_sec);
                charge_time += change_sec * 20.0;
            }
        }
        (charge_time as i32).max(0)
    }

    /// Modifies durability change using data-driven item damage effects (e.g. Unbreaking).
    #[must_use]
    pub fn modify_durability_change(item: &ItemStack, base_change: f32) -> f32 {
        let params = Self::item_context(item);
        Self::modify(item, base_change, &params, |own| own.effects.item_damage)
    }

    /// Modifies block experience using data-driven block experience effects (e.g. Fortune).
    #[must_use]
    pub fn modify_block_experience(tool: &ItemStack, base_xp: i32) -> i32 {
        let params = Self::item_context(tool);
        let experience = Self::modify(tool, base_xp as f32, &params, |own| {
            own.effects.block_experience
        });
        (experience as i32).max(0)
    }

    /// Modifies mob experience using data-driven mob experience effects (e.g. Looting).
    #[must_use]
    pub fn modify_mob_experience(
        killer: &dyn EntityBase,
        base_xp: u32,
        params: &LootContextParameters<'_>,
    ) -> u32 {
        let mut experience = base_xp as f32;
        Self::for_equipment(killer, |enchantment, level| {
            Self::change(
                enchantment.effects.mob_experience,
                level,
                params,
                &mut experience,
            );
        });
        experience.max(0.0) as u32
    }

    /// The chance that `victim` drops a piece of its equipment (e.g. Looting).
    #[must_use]
    pub fn modify_equipment_drop_chance(
        victim: &dyn EntityBase,
        attacker: Option<&dyn EntityBase>,
        base_chance: f32,
        params: &LootContextParameters<'_>,
    ) -> f32 {
        let mut chance = base_chance;
        let mut change = |holder: &dyn EntityBase, side: EnchantmentTarget| {
            Self::for_equipment(holder, |enchantment, level| {
                for own in enchantment.effects.equipment_drops {
                    if own.enchanted == Some(side)
                        && Self::requirements_match(own.requirements, params, level)
                    {
                        chance = own.effect.process(level, chance);
                    }
                }
            });
        };
        change(victim, EnchantmentTarget::Victim);
        if let Some(attacker) = attacker {
            change(attacker, EnchantmentTarget::Attacker);
        }
        chance
    }

    /// Modifies durability to repair from experience using data-driven effects (e.g. Mending).
    #[must_use]
    pub fn modify_durability_to_repair_from_xp(item: &ItemStack, base_repair: f32) -> f32 {
        let rules = pumpkin_data::mod_items::rules(item.item);
        let repair = base_repair * rules.and_then(|rules| rules.mending).unwrap_or(1.0);
        let params = Self::item_context(item);
        Self::modify(item, repair, &params, |own| own.effects.repair_with_xp)
    }

    /// Modifies trident return acceleration using data-driven effects (e.g. Loyalty).
    #[must_use]
    pub fn modify_trident_return_acceleration(
        trident: &ItemStack,
        base: f32,
        params: &LootContextParameters<'_>,
    ) -> f32 {
        Self::modify(trident, base, params, |own| {
            own.effects.trident_return_acceleration
        })
    }

    /// Modifies trident spin attack strength using data-driven effects (e.g. Riptide).
    #[must_use]
    pub fn modify_trident_spin_attack_strength(trident: &ItemStack, base_strength: f32) -> f32 {
        let mut strength = base_strength;
        if let Some(enchantments) = trident.active_enchantments() {
            for (enchantment, level) in enchantments.enchantment.iter() {
                enchantment.modify_trident_spin_attack_strength(*level, &mut strength);
            }
        }
        strength
    }

    /// Modifies fishing time reduction using data-driven effects (e.g. Lure).
    #[must_use]
    pub fn modify_fishing_time_reduction(
        rod: &ItemStack,
        base: f32,
        params: &LootContextParameters<'_>,
    ) -> f32 {
        Self::modify(rod, base, params, |own| own.effects.fishing_time_reduction)
    }

    /// Modifies fishing luck bonus using data-driven effects (e.g. Luck of the Sea).
    #[must_use]
    pub fn modify_fishing_luck_bonus(
        rod: &ItemStack,
        base: f32,
        params: &LootContextParameters<'_>,
    ) -> f32 {
        Self::modify(rod, base, params, |own| own.effects.fishing_luck_bonus)
    }

    /// The protection of everything that `holder` wears against one kind of damage.
    #[must_use]
    pub fn damage_protection(
        holder: &dyn EntityBase,
        damage_type: &DamageType,
        params: &LootContextParameters<'_>,
    ) -> f32 {
        let mut protection = 0.0;
        Self::for_equipment(holder, |enchantment, level| {
            if enchantment.id < FIRST_ID {
                enchantment.modify_damage_protection_against(level, damage_type, &mut protection);
            } else {
                let own = enchantment.effects.damage_protection;
                Self::change(own, level, params, &mut protection);
            }
        });
        protection
    }

    pub fn run_location_changed_effects(caller: &dyn EntityBase) {
        let Some(living) = caller.get_living_entity() else {
            return;
        };
        for (slot, stack) in Self::equipped_stacks(living, caller.get_player()) {
            Self::run_location_changed_effects_in_slot(caller, living, &slot, &stack);
        }
    }

    pub fn run_location_changed_effects_in_slot(
        caller: &dyn EntityBase,
        living: &LivingEntity,
        slot: &EquipmentSlot,
        stack: &ItemStack,
    ) {
        Self::run_iteration_on_item(stack, |enchantment, level| {
            Self::run_enchantment_location_changed(caller, living, slot, enchantment, level);
        });
    }

    pub fn tick_effects(caller: &dyn EntityBase, living: &LivingEntity) {
        let mut has_tick_effects = false;
        Self::visit_equipped_stacks(living, caller.get_player(), |_, stack| {
            Self::run_iteration_on_item(stack, |enchantment, _| {
                has_tick_effects |= !enchantment.effects.tick.is_empty();
            });
        });
        if !has_tick_effects {
            return;
        }
        let entity = caller.get_entity();
        for (slot, stack) in Self::equipped_stacks(living, caller.get_player()) {
            Self::run_iteration_on_item(&stack, |enchantment, level| {
                if enchantment.effects.tick.is_empty()
                    || !enchantment
                        .slots
                        .iter()
                        .any(|modifier_slot| attribute_modifier_slot_matches(modifier_slot, &slot))
                {
                    return;
                }
                let world = entity.world.load_full();
                for conditional in enchantment.effects.tick {
                    let params = LootContextParameters {
                        world: Some(&world),
                        this_entity: Some(caller),
                        position: Some(entity.pos.load()),
                        enchantment_level: Some(level),
                        ..Default::default()
                    };
                    if Self::requirements_match(conditional.requirements, &params, level) {
                        Self::apply_location_effect(
                            &conditional.effect,
                            caller,
                            living,
                            &slot,
                            level,
                            false,
                        );
                    }
                }
            });
        }
    }

    pub fn stop_stale_location_effects(caller: &dyn EntityBase, living: &LivingEntity) {
        let mut active_slots: Vec<EquipmentSlot> = Vec::new();
        {
            let active = living
                .active_location_effects
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if active.is_empty() {
                return;
            }
            for key in active.keys() {
                if !active_slots.contains(&key.0) {
                    active_slots.push(key.0.clone());
                }
            }
        }
        for slot in active_slots {
            let stack = Self::equipped_stack(living, caller.get_player(), &slot);
            Self::stop_location_effects(living, &slot, |_, enchantment| {
                stack.get_enchantment_level(enchantment) == 0
            });
        }
    }

    fn equipped_stack(
        living: &LivingEntity,
        player: Option<&Player>,
        slot: &EquipmentSlot,
    ) -> ItemStack {
        player.map_or_else(
            || {
                living
                    .entity_equipment
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .get(slot)
            },
            |player| {
                player.inventory.equipment_slot_index(slot).map_or_else(
                    || ItemStack::EMPTY.clone(),
                    |index| player.inventory.get_stack(index),
                )
            },
        )
    }

    pub fn stop_location_based_effects(living: &LivingEntity) {
        let slots: Vec<EquipmentSlot> = living
            .active_location_effects
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .keys()
            .map(|key| key.0.clone())
            .collect();
        for slot in slots {
            Self::stop_location_based_effects_in_slot(living, &slot);
        }
    }

    pub fn stop_location_based_effects_in_slot(living: &LivingEntity, slot: &EquipmentSlot) {
        Self::stop_location_effects(living, slot, |_, _| true);
    }

    fn stop_location_effects(
        living: &LivingEntity,
        slot: &EquipmentSlot,
        filter: impl Fn(&ActiveLocationEffectKey, &'static Enchantment) -> bool,
    ) {
        let mut stopped = Vec::new();
        living
            .active_location_effects
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .retain(|key, enchantment| {
                if key.0 == *slot && filter(key, enchantment) {
                    stopped.push((key.2, *enchantment));
                    false
                } else {
                    true
                }
            });
        for (index, enchantment) in stopped {
            if let Some(conditional) = enchantment.effects.location_changed.get(index) {
                Self::deactivate_location_effect(&conditional.effect, living, slot);
            }
        }
    }

    fn run_enchantment_location_changed(
        caller: &dyn EntityBase,
        living: &LivingEntity,
        slot: &EquipmentSlot,
        enchantment: &'static Enchantment,
        level: i32,
    ) {
        if enchantment.effects.location_changed.is_empty() {
            return;
        }
        if !enchantment
            .slots
            .iter()
            .any(|modifier_slot| attribute_modifier_slot_matches(modifier_slot, slot))
        {
            Self::stop_location_effects(living, slot, |key, _| key.1 == enchantment.id);
            return;
        }

        let entity = caller.get_entity();
        let world = entity.world.load_full();
        let position = entity.pos.load();
        for (index, conditional) in enchantment.effects.location_changed.iter().enumerate() {
            let key = (slot.clone(), enchantment.id, index);
            let was_active = living
                .active_location_effects
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .contains_key(&key);
            let params = LootContextParameters {
                world: Some(&world),
                this_entity: Some(caller),
                position: Some(position),
                enchantment_level: Some(level),
                enchantment_active: Some(was_active),
                ..Default::default()
            };
            if Self::requirements_match(conditional.requirements, &params, level) {
                if !was_active {
                    living
                        .active_location_effects
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner)
                        .insert(key, enchantment);
                }
                Self::apply_location_effect(
                    &conditional.effect,
                    caller,
                    living,
                    slot,
                    level,
                    !was_active,
                );
            } else {
                let removed = living
                    .active_location_effects
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .remove(&key);
                if removed.is_some() {
                    Self::deactivate_location_effect(&conditional.effect, living, slot);
                }
            }
        }
    }

    fn apply_location_effect(
        effect: &EnchantmentEntityEffect,
        caller: &dyn EntityBase,
        living: &LivingEntity,
        slot: &EquipmentSlot,
        level: i32,
        became_active: bool,
    ) {
        match effect {
            EnchantmentEntityEffect::Attribute {
                id,
                attribute,
                amount,
                operation,
            } => {
                if became_active {
                    let modifier = Self::attribute_modifier(id, amount, operation, level, slot);
                    living.update_attribute(attribute, |instance| {
                        instance.add_or_replace_modifier(modifier);
                    });
                    send_attribute_updates_for_living(living, vec![(*attribute).clone()]);
                }
            }
            EnchantmentEntityEffect::ChangeItemDamage { amount } => {
                let world = caller.get_entity().world.load_full();
                living.damage_equipped_item(&world, slot, amount.calculate(level) as i32);
            }
            EnchantmentEntityEffect::AllOf(effects) => {
                for effect in *effects {
                    Self::apply_location_effect(effect, caller, living, slot, level, became_active);
                }
            }
            other => {
                let entity = caller.get_entity();
                let world = entity.world.load_full();
                other.apply(&world, level, None, Some(entity), entity.pos.load());
            }
        }
    }

    #[must_use]
    pub fn attribute_modifier(
        id: &str,
        amount: &LevelBasedValue,
        operation: &Operation,
        level: i32,
        slot: &EquipmentSlot,
    ) -> Modifier {
        Modifier {
            id: format!("{id}/{}", slot.to_name()),
            amount: f64::from(amount.calculate(level)),
            operation: match operation {
                Operation::AddValue => ModifierOperation::Add,
                Operation::AddMultipliedBase => ModifierOperation::MultiplyBase,
                Operation::AddMultipliedTotal => ModifierOperation::MultiplyTotal,
            },
        }
    }

    fn deactivate_location_effect(
        effect: &EnchantmentEntityEffect,
        living: &LivingEntity,
        slot: &EquipmentSlot,
    ) {
        match effect {
            EnchantmentEntityEffect::Attribute { id, attribute, .. } => {
                let modifier_id = format!("{id}/{}", slot.to_name());
                living.update_attribute(attribute, |instance| {
                    instance.remove_modifier(&modifier_id);
                });
                send_attribute_updates_for_living(living, vec![(*attribute).clone()]);
            }
            EnchantmentEntityEffect::AllOf(effects) => {
                for effect in *effects {
                    Self::deactivate_location_effect(effect, living, slot);
                }
            }
            _ => {}
        }
    }

    pub fn on_post_piercing_attack(caller: &dyn EntityBase, living: &LivingEntity) {
        let slot = EquipmentSlot::MAIN_HAND;
        let stack = Self::equipped_stack(living, caller.get_player(), &slot);
        let entity = caller.get_entity();
        let world = entity.world.load_full();
        let position = entity.pos.load();
        Self::run_iteration_on_item(&stack, |enchantment, level| {
            if !enchantment
                .slots
                .iter()
                .any(|modifier_slot| attribute_modifier_slot_matches(modifier_slot, &slot))
            {
                return;
            }
            for conditional in enchantment.effects.post_piercing_attack {
                let params = LootContextParameters {
                    world: Some(&world),
                    this_entity: Some(caller),
                    position: Some(position),
                    enchantment_level: Some(level),
                    ..Default::default()
                };
                if Self::requirements_match(conditional.requirements, &params, level) {
                    Self::apply_location_effect(
                        &conditional.effect,
                        caller,
                        living,
                        &slot,
                        level,
                        false,
                    );
                }
            }
        });
    }

    /// Applies `hit_block` enchantment effects for a projectile hitting `block_pos`.
    pub fn on_hit_block(
        world: &Arc<World>,
        projectile_entity: &Entity,
        owner: Option<&Arc<Player>>,
        block_pos: &BlockPos,
        hit_pos: Vector3<f64>,
        weapon: &ItemStack,
    ) {
        const CLAMP_EPSILON: f64 = 1.0e-5f32 as f64;
        let bx = f64::from(block_pos.0.x);
        let by = f64::from(block_pos.0.y);
        let bz = f64::from(block_pos.0.z);
        let compensated_pos = Vector3::new(
            hit_pos
                .x
                .clamp(bx + CLAMP_EPSILON, bx + 1.0 - CLAMP_EPSILON),
            hit_pos
                .y
                .clamp(by + CLAMP_EPSILON, by + 1.0 - CLAMP_EPSILON),
            hit_pos
                .z
                .clamp(bz + CLAMP_EPSILON, bz + 1.0 - CLAMP_EPSILON),
        );
        let clamped_block_pos = BlockPos::floored_v(compensated_pos);
        let params = LootContextParameters {
            position: Some(compensated_pos),
            block_state: Some(world.get_block_state(&clamped_block_pos)),
            ..Self::user_context(world, projectile_entity)
        };

        Self::run_iteration_on_item(weapon, |enchantment, level| {
            for conditional_effect in enchantment.effects.hit_block {
                if *enchantment == Enchantment::CHANNELING {
                    // Vanilla gates channeling's `hit_block` effect on trident entity type and
                    // thunderstorm / lightning-rod / sky visibility conditions.
                    if projectile_entity.entity_type == &EntityType::TRIDENT
                        && world.is_thunderstorm()
                        && world
                            .get_block(&clamped_block_pos)
                            .has_tag(&tag::Block::MINECRAFT_LIGHTNING_RODS)
                        && world.can_see_sky(&clamped_block_pos)
                    {
                        conditional_effect.effect.apply(
                            world,
                            level,
                            owner,
                            Some(projectile_entity),
                            compensated_pos,
                        );
                    }
                } else if Self::requirements_match(conditional_effect.requirements, &params, level)
                {
                    conditional_effect.effect.apply(
                        world,
                        level,
                        owner,
                        Some(projectile_entity),
                        compensated_pos,
                    );
                }
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::TestWorld;
    use pumpkin_data::enchantment::EnchantmentEffects;
    use pumpkin_util::loot_table::parser::parse_condition;

    fn own(id: u8, effects: EnchantmentEffects) -> &'static Enchantment {
        Box::leak(Box::new(Enchantment {
            id,
            name: "kit:own",
            registry_key: "kit:own",
            effects,
            ..Enchantment::SHARPNESS
        }))
    }

    fn if_met(
        requirements: &str,
        value: f32,
    ) -> &'static [ConditionalEffect<EnchantmentValueEffect>] {
        let condition = parse_condition(&serde_json::from_str(requirements).unwrap()).unwrap();
        Box::leak(Box::new([ConditionalEffect {
            effect: EnchantmentValueEffect::Add(LevelBasedValue::Linear {
                base: value,
                per_level_above_first: value,
            }),
            requirements: Some(LootCondition::Loaded(Box::leak(Box::new(condition)))),
        }]))
    }

    #[test]
    fn each_value_changes_by_level_when_its_requirements_are_met() {
        let world = TestWorld::new();
        let at = Vector3::new(0.0, 64.0, 0.0);
        let pig = Entity::new(world.clone(), at, &EntityType::PIG);
        let cow = Entity::new(world.clone(), at, &EntityType::COW);
        let pig_only = |value| {
            if_met(
                r#"{"condition": "minecraft:entity_properties", "entity": "this",
                    "predicate": {"minecraft:entity_type": "minecraft:pig"}}"#,
                value,
            )
        };
        let enchantment = own(
            200,
            EnchantmentEffects {
                damage: pig_only(2.0),
                knockback: pig_only(1.0),
                armor_effectiveness: pig_only(-0.25),
                ..Enchantment::SHARPNESS.effects.clone()
            },
        );
        let mut sword = ItemStack::new(1, &Item::IRON_SWORD);
        sword.enchant(enchantment, 3);
        let hit = |victim| {
            let kind = DamageType::MOB_ATTACK;
            let params = EnchantmentHelper::hit_context(&world, victim, None, None, kind);
            (
                EnchantmentHelper::modify_damage_against(&sword, 1.0, &params),
                EnchantmentHelper::modify_melee_knockback(&sword, 0.0, &params),
                EnchantmentHelper::modify_armor_effectiveness(&sword, 1.0, &params),
            )
        };
        assert_eq!(hit(&pig), (7.0, 3.0, 0.25));
        assert_eq!(hit(&cow), (1.0, 0.0, 1.0));
    }

    #[test]
    fn requirements_about_the_item_see_the_item() {
        let requirements = r#"{"condition": "minecraft:match_tool",
            "predicate": {"items": "minecraft:arrow"}}"#;
        let effects = EnchantmentEffects {
            ammo_use: if_met(requirements, 1.0),
            ..Enchantment::SHARPNESS.effects.clone()
        };
        let mut bow = ItemStack::new(1, &Item::BOW);
        bow.enchant(own(201, effects), 1);
        let arrow = ItemStack::new(1, &Item::ARROW);
        let other = ItemStack::new(1, &Item::TIPPED_ARROW);
        assert_eq!(EnchantmentHelper::process_ammo_use(&bow, &arrow, 1), 2);
        assert_eq!(EnchantmentHelper::process_ammo_use(&bow, &other, 1), 1);
    }

    #[test]
    fn a_hit_block_changes_only_when_the_requirements_are_met() {
        use pumpkin_data::Block;
        use pumpkin_world::chunk::ChunkData;
        use pumpkin_world::world::BlockFlags;

        let world = TestWorld::new();
        let (lamp, beside) = (BlockPos::new(2, 64, 2), BlockPos::new(3, 64, 2));
        world
            .level
            .loaded_chunks
            .insert(lamp.chunk_position(), ChunkData::empty_sync(0, 0));
        let condition = r#"{"condition": "minecraft:block_state_property",
            "block": "minecraft:redstone_lamp"}"#;
        let condition = parse_condition(&serde_json::from_str(condition).unwrap()).unwrap();
        let requirements = Some(LootCondition::Loaded(Box::leak(Box::new(condition))));
        let own = [
            EnchantmentEntityEffect::SetBlockProperties {
                properties: &[("lit", "true"), ("unknown", "1")],
                offset_x: 0,
                offset_y: 0,
                offset_z: 0,
                trigger_game_event: None,
            },
            EnchantmentEntityEffect::ReplaceBlock {
                offset_x: 1,
                offset_y: 0,
                offset_z: 0,
                predicate: None,
                block_state: Block::STONE.default_state,
                trigger_game_event: None,
            },
        ];
        let own = own.map(|effect| ConditionalEffect {
            effect,
            requirements,
        });
        let effects = EnchantmentEffects {
            hit_block: Box::leak(Box::new(own)),
            ..Enchantment::SHARPNESS.effects.clone()
        };
        let mut bow = ItemStack::new(1, &Item::BOW);
        bow.enchant(super::tests::own(202, effects), 1);
        let at = lamp.to_centered_f64();
        let arrow = Entity::new(world.clone(), at, &EntityType::ARROW);
        let hit = |block: &Block| {
            world.set_block_state(&lamp, block.default_state.id, BlockFlags::FORCE_STATE);
            EnchantmentHelper::on_hit_block(&world, &arrow, None, &lamp, at, &bow);
        };

        hit(&Block::DIRT);
        assert_eq!(world.get_block(&beside), &Block::AIR);
        hit(&Block::REDSTONE_LAMP);
        assert_eq!(world.get_block(&beside), &Block::STONE);
        let state = world.get_block_state_id(&lamp);
        let mut lit = Block::REDSTONE_LAMP.property_values(state);
        assert!(lit.any(|property| property.value_str() == "true"));
    }

    #[test]
    fn frost_walker_stops_damage_from_hot_floors_only() {
        use crate::entity::mob::bat::BatEntity;

        let world = TestWorld::new();
        let at = Vector3::new(0.0, 64.0, 0.0);
        let bat = BatEntity::new(Entity::new(world.clone(), at, &EntityType::BAT));
        let immune = |kind| EnchantmentHelper::is_immune_to_damage(bat.as_ref(), kind, None, None);
        assert!(!immune(DamageType::HOT_FLOOR));
        let mut boots = ItemStack::new(1, &Item::IRON_BOOTS);
        boots.enchant(&Enchantment::FROST_WALKER, 1);
        let mut equipment = bat
            .mob_entity
            .living_entity
            .entity_equipment
            .lock()
            .unwrap();
        equipment.put(&EquipmentSlot::FEET, boots);
        drop(equipment);
        assert!(immune(DamageType::HOT_FLOOR) && immune(DamageType::CAMPFIRE));
        assert!(!immune(DamageType::LAVA));
    }

    #[test]
    fn sounds_follow_the_level() {
        use pumpkin_data::sound::Sound;

        let sound = |level| {
            let mut trident = ItemStack::new(1, &Item::TRIDENT);
            trident.enchant(&Enchantment::RIPTIDE, level);
            EnchantmentHelper::pick_highest_level(&trident, |own| own.effects.trident_sound)
        };
        assert_eq!(sound(2), Some(&Sound::ItemTridentRiptide2));
        assert_eq!(sound(9), Some(&Sound::ItemTridentRiptide3));
    }
}
