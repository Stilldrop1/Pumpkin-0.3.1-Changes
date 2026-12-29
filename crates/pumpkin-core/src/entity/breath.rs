use crate::entity::EntityBase;
use crate::entity::player::Player;
use crate::mods::hooks::Call;
use crate::mods::questions::{self, BREATHING};
use pumpkin_data::attributes::Attributes;
use pumpkin_data::damage::DamageType;
use pumpkin_protocol::codec::var_int::VarInt;
use pumpkin_util::GameMode;
use pumpkin_util::random::xoroshiro128::Xoroshiro;
use pumpkin_util::random::{RandomImpl, get_seed};
use std::sync::atomic::{AtomicI32, Ordering};

pub const MAX_AIR: i32 = 300;
pub const AIR_RECOVERY_RATE: i32 = 4;
pub const AIR_DEPLETION_RATE: i32 = 1;
pub const DROWNING_INTERVAL: i32 = 20;
pub const DROWNING_DAMAGE: f32 = 2.0;

pub struct BreathManager {
    pub air_supply: AtomicI32,
    pub drowning_tick: AtomicI32,
}

impl Default for BreathManager {
    fn default() -> Self {
        Self {
            air_supply: AtomicI32::new(MAX_AIR),
            drowning_tick: AtomicI32::new(0),
        }
    }
}

impl BreathManager {
    pub fn tick(&self, player: &Player) {
        // Preserve the air restored on death while the player waits to respawn underwater.
        if player.living_entity.health.load() <= 0.0 {
            return;
        }

        let mode = player.gamemode.load();

        if matches!(mode, GameMode::Creative | GameMode::Spectator) {
            if self.air_supply.load(Ordering::Relaxed) != MAX_AIR {
                self.air_supply.store(MAX_AIR, Ordering::Relaxed);
                self.send_air_supply(player);
            }
            self.drowning_tick.store(0, Ordering::Relaxed);
            return;
        }

        if !player.world().level_info.load().game_rules.drowning_damage {
            return;
        }

        let living = &player.living_entity;
        let water_breathing = living.has_water_breathing();
        let under_water = player.get_entity().loses_air();
        let data = |data: Call| data.with(player);
        let breathes = water_breathing || !under_water;
        let suffocates = !questions::decide(&player.world(), BREATHING, data, breathes);
        // This keeps the air as it is, so it does not come back under water.
        if !suffocates && under_water && !living.should_effects_refill_air_supply() {
            return;
        }

        let prev = self.air_supply.load(Ordering::Relaxed);

        if suffocates {
            let oxygen_bonus = player
                .living_entity
                .get_attribute_value(&Attributes::OXYGEN_BONUS);
            let depletion = if oxygen_bonus > 0.0
                && Xoroshiro::from_seed(get_seed()).next_f64() >= 1.0 / (oxygen_bonus + 1.0)
            {
                0
            } else {
                AIR_DEPLETION_RATE
            };
            let mut new_air = (prev - depletion).max(0);
            if new_air != prev {
                let server = player.world().server.upgrade();
                if let Some(server) = server {
                    let mut event = crate::plugin::api::events::entity::entity_air_change::EntityAirChangeEvent::new(
                        player.entity_id(),
                        new_air,
                    );
                    event = server.plugin_manager.fire_blocking(&server, event);
                    if event.cancelled || player.living_entity.health.load() <= 0.0 {
                        return;
                    }
                    new_air = event.amount.clamp(0, MAX_AIR);
                }
                self.air_supply.store(new_air, Ordering::Relaxed);
                self.send_air_supply(player);
            }

            if new_air <= 0 && depletion > 0 {
                let t = self.drowning_tick.fetch_add(1, Ordering::Relaxed) + 1;

                if t >= DROWNING_INTERVAL {
                    self.drowning_tick.store(0, Ordering::Relaxed);
                    player
                        .living_entity
                        .damage(player, DROWNING_DAMAGE, DamageType::DROWN);
                }
            }
        } else {
            let mut new_air = (prev + AIR_RECOVERY_RATE).min(MAX_AIR);
            if new_air != prev {
                let server = player.world().server.upgrade();
                if let Some(server) = server {
                    let mut event = crate::plugin::api::events::entity::entity_air_change::EntityAirChangeEvent::new(
                        player.entity_id(),
                        new_air,
                    );
                    event = server.plugin_manager.fire_blocking(&server, event);
                    if event.cancelled || player.living_entity.health.load() <= 0.0 {
                        return;
                    }
                    new_air = event.amount.clamp(0, MAX_AIR);
                }
                self.air_supply.store(new_air, Ordering::Relaxed);
                self.send_air_supply(player);
            }
            self.drowning_tick.store(0, Ordering::Relaxed);
        }
    }

    pub fn send_air_supply(&self, player: &Player) {
        let air = self.air_supply.load(Ordering::Relaxed).clamp(0, MAX_AIR);

        let mut bedrock_meta =
            pumpkin_protocol::bedrock::client::set_actor_data::SyncedActorDataList::new();
        bedrock_meta.set(
            pumpkin_protocol::bedrock::client::set_actor_data::entity_data_key::AIR_SUPPLY,
            pumpkin_protocol::bedrock::client::set_actor_data::MetadataValue::Short(air as i16),
        );

        player.get_entity().set_synced_data(
            pumpkin_data::tracked_data::entity::DATA_AIR_SUPPLY_ID,
            VarInt(air),
        );
        player.get_entity().send_bedrock_actor_data(&bedrock_meta);
    }

    pub fn reset(&self, player: &Player) {
        self.air_supply.store(MAX_AIR, Ordering::Relaxed);
        self.send_air_supply(player);
        self.drowning_tick.store(0, Ordering::Relaxed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entity::ai::test_support::{java_sound_recipient, server};
    use pumpkin_data::dimension::Dimension;
    use pumpkin_data::effect::StatusEffect;
    use pumpkin_data::potion::Effect;
    use pumpkin_util::math::{position::BlockPos, vector2::Vector2, vector3::Vector3};
    use pumpkin_world::world::BlockFlags;

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn conduit_power_refills_air_and_the_nautilus_keeps_it()
    -> Result<(), Box<dyn std::error::Error>> {
        let folder = tempfile::tempdir()?;
        let server = server(&folder).await?;
        let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
        world.level.loaded_chunks.insert(
            Vector2::new(0, 0),
            pumpkin_world::chunk::ChunkData::empty_sync(0, 0),
        );
        for y in 64..67 {
            world.set_block_state(
                &BlockPos::new(0, y, 0),
                pumpkin_data::Block::WATER.default_state.id,
                BlockFlags::FORCE_STATE,
            );
        }
        let (player, _peer) = java_sound_recipient(&server, &world, "Diver")?;
        player.get_entity().set_pos(Vector3::new(0.5, 64.0, 0.5));
        let breath = &player.breath_manager;

        for (effects, expected) in [
            (vec![], 99),
            (vec![&StatusEffect::CONDUIT_POWER], 104),
            (vec![&StatusEffect::BREATH_OF_THE_NAUTILUS], 100),
            (
                vec![
                    &StatusEffect::BREATH_OF_THE_NAUTILUS,
                    &StatusEffect::CONDUIT_POWER,
                ],
                104,
            ),
        ] {
            for effect in &effects {
                player.living_entity.add_effect(Effect {
                    effect_type: effect,
                    duration: 200,
                    amplifier: 0,
                    ambient: false,
                    show_particles: false,
                    show_icon: false,
                    blend: false,
                });
            }
            breath.air_supply.store(100, Ordering::Relaxed);
            breath.tick(&player);
            assert_eq!(breath.air_supply.load(Ordering::Relaxed), expected);
            for effect in effects {
                player.living_entity.remove_effect(effect);
            }
        }

        server.shutdown().await;
        Ok(())
    }
}
