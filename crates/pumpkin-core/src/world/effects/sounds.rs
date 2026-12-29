//! Sound packets sent from `World` to nearby players.

use crate::world::World;
use crate::world::chunker::is_within_chebyshev_distance;
use crate::{
    entity::{EntityBase, player::Player},
    net::ClientPlatform,
};
use pumpkin_data::sound::{Sound, SoundCategory};
use pumpkin_protocol::codec::data_component::data_to_proto_sound;
use pumpkin_protocol::{
    IdOr, bedrock::client::level_sound_event::CLevelSoundEvent, codec::var_int::VarInt,
    java::client::play::CSoundEffect,
};
use pumpkin_util::math::{position::BlockPos, vector3::Vector3};
use pumpkin_util::random::RandomImpl;
use rand::{RngExt, rng};

impl World {
    pub fn play_sound(&self, sound: Sound, category: SoundCategory, position: &Vector3<f64>) {
        self.play_sound_raw(sound as u16, category, position, 1.0, 1.0);
    }

    pub fn play_sound_event(
        &self,
        sound: &pumpkin_data::data_component_impl::IdOr<
            pumpkin_data::data_component_impl::SoundEvent,
        >,
        category: SoundCategory,
        position: &Vector3<f64>,
    ) {
        self.play_sound_event_fine(sound, category, position, 1.0, 1.0);
    }

    pub fn play_sound_event_fine(
        &self,
        sound: &pumpkin_data::data_component_impl::IdOr<
            pumpkin_data::data_component_impl::SoundEvent,
        >,
        category: SoundCategory,
        position: &Vector3<f64>,
        volume: f32,
        pitch: f32,
    ) {
        let seed = rng().random::<i64>();
        let packet = CSoundEffect::new(
            data_to_proto_sound(sound),
            category,
            position,
            volume,
            pitch,
            seed,
        );
        self.broadcast_packet_all(&packet);
    }

    /// Plays a sound of vanilla or of a mod. Those of vanilla only go to players near it.
    pub(crate) fn play_any_sound(
        &self,
        sound: &pumpkin_data::data_component_impl::IdOr<
            pumpkin_data::data_component_impl::SoundEvent,
        >,
        category: SoundCategory,
        position: &Vector3<f64>,
        volume: f32,
        pitch: f32,
    ) {
        if let pumpkin_data::data_component_impl::IdOr::Id(sound) = sound {
            self.play_sound_fine(*sound, category, position, volume, pitch);
        } else {
            self.play_sound_event_fine(sound, category, position, volume, pitch);
        }
    }

    pub fn play_sound_event_expect(
        &self,
        player: &Player,
        sound: &pumpkin_data::data_component_impl::IdOr<
            pumpkin_data::data_component_impl::SoundEvent,
        >,
        category: SoundCategory,
        position: &Vector3<f64>,
    ) {
        let seed = rng().random::<i64>();
        let packet = CSoundEffect::new(
            data_to_proto_sound(sound),
            category,
            position,
            1.0,
            1.0,
            seed,
        );
        self.broadcast_packet_except(&[player.gameprofile.id], &packet);
    }

    pub fn play_sound_fine(
        &self,
        sound: Sound,
        category: SoundCategory,
        position: &Vector3<f64>,
        volume: f32,
        pitch: f32,
    ) {
        self.play_sound_raw(sound as u16, category, position, volume, pitch);
    }

    /// Plays a custom sound event by identifier for all players in range.
    pub fn play_custom_sound(
        &self,
        sound_name: &str,
        category: SoundCategory,
        position: &Vector3<f64>,
        volume: f32,
        pitch: f32,
    ) {
        let seed = rand::random::<i64>();
        let packet = CSoundEffect::new(
            pumpkin_protocol::IdOr::Value(pumpkin_protocol::SoundEvent {
                sound_name: sound_name.into(),
                range: None,
            }),
            category,
            position,
            volume,
            pitch,
            seed,
        );
        self.broadcast_packet_all(&packet);
    }

    /// Plays a Bedrock level sound for players close enough to hear it.
    pub fn play_bedrock_level_sound(
        &self,
        sound_id: &str,
        position: &Vector3<f64>,
        extra_data: i32,
    ) {
        self.broadcast_bedrock_level_sound(sound_id, position, extra_data, "");
    }

    /// Plays a Bedrock level sound that the client resolves from the actor's sound definitions.
    pub fn play_bedrock_actor_sound(
        &self,
        sound_id: &str,
        position: &Vector3<f64>,
        actor_identifier: &str,
    ) {
        self.broadcast_bedrock_level_sound(sound_id, position, -1, actor_identifier);
    }

    fn broadcast_bedrock_level_sound(
        &self,
        sound_id: &str,
        position: &Vector3<f64>,
        extra_data: i32,
        actor_identifier: &str,
    ) {
        let packet = CLevelSoundEvent {
            sound_event: sound_id.to_string(),
            position: Vector3::new(position.x as f32, position.y as f32, position.z as f32),
            data: VarInt(extra_data),
            actor_identifier: actor_identifier.to_string(),
            is_baby: false,
            is_global: false,
            actor_unique_id: 0,
            fire_at_position: None,
        };
        let chunk_pos = BlockPos::floored_v(*position).chunk_position();

        for player in self.players.load().iter() {
            if is_within_chebyshev_distance(chunk_pos, player.get_entity().chunk_pos.load(), 1)
                && let ClientPlatform::Bedrock(client) = player.client.as_ref()
                && let Ok(data) = client.serialize_packet(&packet)
            {
                client.try_enqueue_packet(data);
            }
        }
    }

    pub fn play_sound_expect(
        &self,
        player: &Player,
        sound: Sound,
        category: SoundCategory,
        position: &Vector3<f64>,
    ) {
        self.play_sound_raw_expect(player, sound as u16, category, position, 1.0, 1.0);
    }

    pub fn play_sound_raw(
        &self,
        sound_id: u16,
        category: SoundCategory,
        position: &Vector3<f64>,
        volume: f32,
        pitch: f32,
    ) {
        let seed = rand::rng().random::<i64>();
        self.play_sound_raw_with_seed(sound_id, category, position, volume, pitch, seed);
    }

    pub fn play_sound_raw_with_seed(
        &self,
        sound_id: u16,
        category: SoundCategory,
        position: &Vector3<f64>,
        volume: f32,
        pitch: f32,
        seed: i64,
    ) {
        let packet = CSoundEffect::new(IdOr::Id(sound_id), category, position, volume, pitch, seed);
        self.send_sound(&packet, position, volume);
    }

    /// Plays a sound by its name, also one that only resource packs know, for the players near it.
    pub(crate) fn play_named_sound(
        &self,
        name: &str,
        category: SoundCategory,
        position: &Vector3<f64>,
        volume: f32,
        pitch: f32,
    ) {
        let sound = IdOr::Value(pumpkin_protocol::SoundEvent {
            sound_name: name.into(),
            range: None,
        });
        let seed = rand::rng().random::<i64>();
        let packet = CSoundEffect::new(sound, category, position, volume, pitch, seed);
        self.send_sound(&packet, position, volume);
    }

    fn send_sound(&self, packet: &CSoundEffect, position: &Vector3<f64>, volume: f32) {
        // Calculate the number of chunks the sound can be heard from based on its volume.
        let audible_chunks = f64::from(volume.max(1.0)).ceil() as i32;
        let chunk_pos = BlockPos::floored_v(*position).chunk_position();

        let players = self.players.load();
        let recipients = players.iter().filter(|p| {
            let center = p.get_entity().chunk_pos.load();
            // If the sound reaches their chunk, send it!
            is_within_chebyshev_distance(chunk_pos, center, audible_chunks)
        });

        Self::broadcast_java_players(packet, recipients);
    }

    pub fn play_sound_raw_expect(
        &self,
        player: &Player,
        sound_id: u16,
        category: SoundCategory,
        position: &Vector3<f64>,
        volume: f32,
        pitch: f32,
    ) {
        let seed = rand::rng().random::<i64>();
        let packet = CSoundEffect::new(IdOr::Id(sound_id), category, position, volume, pitch, seed);

        let audible_chunks = f64::from(volume.max(1.0)).ceil() as i32;
        let chunk_pos = BlockPos::floored_v(*position).chunk_position();

        let players = self.players.load();
        let recipients = players.iter().filter(|p| {
            // Skip the expected player
            if p.gameprofile.id == player.gameprofile.id {
                return false;
            }

            let center = p.get_entity().chunk_pos.load();
            is_within_chebyshev_distance(chunk_pos, center, audible_chunks)
        });

        Self::broadcast_java_players(&packet, recipients);
    }

    pub(crate) fn play_block_toggle_sound(&self, sound: Sound, position: BlockPos) {
        let sample = self
            .random
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .next_f32();
        self.play_sound_fine(
            sound,
            SoundCategory::Blocks,
            &position.to_centered_f64(),
            1.0,
            sample * 0.1 + 0.9,
        );
    }

    pub fn play_block_sound(&self, sound: Sound, category: SoundCategory, position: BlockPos) {
        let new_vec = Vector3::new(
            f64::from(position.0.x) + 0.5,
            f64::from(position.0.y) + 0.5,
            f64::from(position.0.z) + 0.5,
        );
        self.play_sound(sound, category, &new_vec);
    }

    pub fn play_block_sound_expect(
        &self,
        player: &Player,
        sound: Sound,
        category: SoundCategory,
        position: BlockPos,
    ) {
        let new_vec = Vector3::new(
            f64::from(position.0.x) + 0.5,
            f64::from(position.0.y) + 0.5,
            f64::from(position.0.z) + 0.5,
        );
        self.play_sound_expect(player, sound, category, &new_vec);
    }
}

#[cfg(test)]
mod tests {
    use crate::entity::ai::test_support::{java_sound_recipient, server, wait_for_java_packets};
    use crate::entity::{missing::tests::add_test_mobs, r#type::from_type};
    use crate::plugin::api::events::{EventPriority, server::packet::PacketSentEvent};
    use crate::plugin::{BoxFuture, EventRwHandler};
    use crate::server::Server;
    use pumpkin_data::packet::clientbound::play::SOUND;
    use pumpkin_data::{damage::DamageType, dimension::Dimension, entity::EntityType};
    use std::sync::{Arc, Mutex, PoisonError};
    use uuid::Uuid;

    #[derive(Default)]
    struct Heard(Mutex<Vec<bool>>);

    impl EventRwHandler<PacketSentEvent> for Heard {
        fn handle<'a>(
            &'a self,
            _: &'a Arc<Server>,
            event: &'a mut PacketSentEvent,
        ) -> BoxFuture<'a, ()> {
            if event.packet_id == SOUND.0 {
                let own = event.payload.windows(8).any(|part| part == b"own:hiss");
                let mut heard = self.0.lock().unwrap_or_else(PoisonError::into_inner);
                heard.push(own);
            }
            Box::pin(std::future::ready(()))
        }
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_mob_makes_the_sound_of_its_mod() -> Result<(), Box<dyn std::error::Error>> {
        add_test_mobs();
        let folder = tempfile::tempdir()?;
        let server = server(&folder).await?;
        let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
        let (player, mut peer) = java_sound_recipient(&server, &world, "Listener")?;
        let heard = Arc::new(Heard::default());
        let manager = &server.plugin_manager;
        manager.register_blocking::<PacketSentEvent, _>(heard.clone(), EventPriority::Normal, None);
        for (name, own) in [("own:hydra", true), ("pig", false)] {
            let kind = EntityType::from_name(name).ok_or("no mob")?;
            let mob = from_type(kind, player.position(), &world, Uuid::new_v4());
            assert!(mob.damage(mob.as_ref(), 1.0, DamageType::GENERIC));
            wait_for_java_packets(&player, &mut peer).await?;
            let mut heard = heard.0.lock().map_err(|_| "lock")?;
            assert_eq!(*heard, [own], "{name}");
            heard.clear();
        }
        server.shutdown().await;
        Ok(())
    }
}
