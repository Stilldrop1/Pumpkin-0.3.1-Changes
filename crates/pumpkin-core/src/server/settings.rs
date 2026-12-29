//! Settings of the configuration that can change while the server runs.
use super::Server;
use crate::world::chunker::update_position;
use pumpkin_protocol::java::client::play::{CSetChunkCacheRadius, CSetSimulationDistance};
use pumpkin_util::text::TextComponent;
use std::num::NonZero;
use std::sync::atomic::Ordering::Relaxed;
use std::sync::{Arc, PoisonError, atomic::AtomicU32};

fn distance(value: &AtomicU32) -> NonZero<u8> {
    let value = u8::try_from(value.load(Relaxed)).unwrap_or(u8::MAX);
    NonZero::new(value).unwrap_or(NonZero::<u8>::MIN)
}

impl Server {
    /// Returns the maximum number of players allowed on the server.
    #[must_use]
    pub fn max_players(&self) -> u32 {
        self.management_hub.settings.max_players.load(Relaxed)
    }

    pub fn set_max_players(&self, max: u32) {
        let settings = &self.management_hub.settings;
        settings.max_players.store(max, Relaxed);
        let mut listing = self.listing.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(players) = &mut listing.status_response.players {
            players.max = max;
        }
    }

    /// The text in the server list of Java players.
    #[must_use]
    pub fn motd(&self) -> Arc<String> {
        self.management_hub.settings.motd.load_full()
    }

    pub fn set_motd(&self, motd: &str) {
        let settings = &self.management_hub.settings;
        settings.motd.store(Arc::new(motd.to_owned()));
        let mut listing = self.listing.lock().unwrap_or_else(PoisonError::into_inner);
        listing.status_response.description = TextComponent::text(motd.to_owned());
    }

    /// How far Java players can see, in chunks.
    #[must_use]
    pub fn view_distance(&self) -> NonZero<u8> {
        distance(&self.management_hub.settings.view_distance)
    }

    pub fn set_view_distance(&self, distance: NonZero<u8>) {
        let settings = &self.management_hub.settings;
        let chunks = distance.get();
        settings.view_distance.store(chunks.into(), Relaxed);
        for player in self.get_all_players() {
            if let Some(client) = player.client.java() {
                let radius = i32::from(chunks).into();
                client.try_send_packet(&CSetChunkCacheRadius::new(radius));
                update_position(&player);
            }
        }
    }

    /// How far from players the world is active, in chunks.
    #[must_use]
    pub fn simulation_distance(&self) -> NonZero<u8> {
        distance(&self.management_hub.settings.simulation_distance)
    }

    pub fn set_simulation_distance(&self, distance: NonZero<u8>) {
        let settings = &self.management_hub.settings;
        let chunks = distance.get();
        settings.simulation_distance.store(chunks.into(), Relaxed);
        for player in self.get_all_players() {
            if let Some(client) = player.client.java() {
                let distance = i32::from(chunks).into();
                client.try_send_packet(&CSetSimulationDistance::new(distance));
            }
        }
    }

    pub(crate) fn spawn_protection(&self) -> u32 {
        let settings = &self.management_hub.settings;
        settings.spawn_protection_radius.load(Relaxed)
    }

    pub(crate) fn accepts_transfers(&self) -> bool {
        self.management_hub.settings.accept_transfers.load(Relaxed)
    }

    pub(crate) fn enforces_whitelist(&self) -> bool {
        self.management_hub.settings.enforce_allowlist.load(Relaxed)
    }

    pub(crate) fn forces_gamemode(&self) -> bool {
        self.management_hub.settings.force_game_mode.load(Relaxed)
    }
}
