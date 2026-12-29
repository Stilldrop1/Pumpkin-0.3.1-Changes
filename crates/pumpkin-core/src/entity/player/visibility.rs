//! Entities that plugins hide from a player.

use super::Player;
use crate::entity::EntityBase;
use crate::plugin::api::events::player::{PlayerHideEntityEvent, PlayerShowEntityEvent};
use crate::world::World;
use pumpkin_protocol::java::client::play::CRemovePlayerInfo;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use uuid::Uuid;

/// The ids of hidden entities, each with the plugins that hide it.
pub type HiddenEntities = HashMap<Uuid, HashSet<String>>;

impl Player {
    /// Hides an entity from this player until every plugin that hid it shows it again.
    ///
    /// For a player this includes the tab list, name suggestions and selectors. `source` is
    /// the name of the plugin.
    pub fn hide_entity(self: &Arc<Self>, source: &str, other: &Arc<dyn EntityBase>) {
        let id = other.get_entity().entity_uuid;
        if id == self.gameprofile.id {
            return;
        }
        let was_visible = self.can_see(&id);
        if was_visible && let Some(server) = self.world().server.upgrade() {
            let event = PlayerHideEntityEvent {
                player: self.clone(),
                entity_id: other.get_entity().entity_id,
                cancelled: false,
            };
            if server
                .plugin_manager
                .fire_blocking(&server, event)
                .cancelled
            {
                return;
            }
        }
        self.change_hidden(|hidden| {
            hidden.entry(id).or_default().insert(source.to_string());
        });
        if was_visible {
            self.refresh_visibility(other);
        }
    }

    /// Takes back [`Self::hide_entity`]. The entity stays hidden while another plugin hides it.
    pub fn show_entity(self: &Arc<Self>, source: &str, other: &Arc<dyn EntityBase>) {
        let id = other.get_entity().entity_uuid;
        let hidden = self.hidden_entities.load();
        let Some(sources) = hidden.get(&id).filter(|sources| sources.contains(source)) else {
            return;
        };
        if sources.len() == 1
            && let Some(server) = self.world().server.upgrade()
        {
            let event = PlayerShowEntityEvent {
                player: self.clone(),
                entity_id: other.get_entity().entity_id,
                cancelled: false,
            };
            if server
                .plugin_manager
                .fire_blocking(&server, event)
                .cancelled
            {
                return;
            }
        }
        self.change_hidden(|hidden| {
            if let Some(sources) = hidden.get_mut(&id) {
                sources.remove(source);
                if sources.is_empty() {
                    hidden.remove(&id);
                }
            }
        });
        if self.can_see(&id) {
            self.refresh_visibility(other);
        }
    }

    /// Shows everything a plugin hid, for when it is unloaded.
    pub(crate) fn show_all_hidden_by(self: &Arc<Self>, source: &str) {
        let before = self.hidden_entities.load_full();
        self.change_hidden(|hidden| {
            hidden.retain(|_, sources| {
                sources.remove(source);
                !sources.is_empty()
            });
        });
        let world = self.world();
        for id in before.keys().filter(|id| self.can_see(id)) {
            let player = world
                .server
                .upgrade()
                .and_then(|s| s.get_player_by_uuid(*id));
            let entity = player
                .map(|player| player as Arc<dyn EntityBase>)
                .or_else(|| world.get_entity_by_uuid(*id));
            if let Some(entity) = entity {
                self.refresh_visibility(&entity);
            }
        }
    }

    /// Whether no plugin hides the entity with this id from this player.
    #[must_use]
    pub fn can_see(&self, id: &Uuid) -> bool {
        !self.hidden_entities.load().contains_key(id)
    }

    fn change_hidden(&self, change: impl Fn(&mut HiddenEntities)) {
        self.hidden_entities.rcu(|hidden| {
            let mut hidden = (**hidden).clone();
            change(&mut hidden);
            hidden
        });
    }

    /// Updates the client after [`Self::can_see`] changed for `other`.
    fn refresh_visibility(self: &Arc<Self>, other: &Arc<dyn EntityBase>) {
        let world = self.world();
        let entity = other.get_entity();
        let update_entity = || {
            if Arc::ptr_eq(&world, &entity.world.load_full())
                && let Some(tracked) = world.entity_tracker.get_tracked_entity(entity.entity_id)
            {
                tracked.update_player(self, &world);
            }
        };
        let Some(player) = other.get_player() else {
            update_entity();
            return;
        };
        // Java drops a player that has no tab list entry, so the entry comes first and goes last.
        if self.can_see(&entity.entity_uuid) {
            if let Some(server) = world.server.upgrade()
                && let Some(player) = server.get_player_by_uuid(entity.entity_uuid)
            {
                World::send_player_list_entry(&server, self, &player);
            }
            update_entity();
        } else {
            update_entity();
            self.client.try_enqueue_packet_editioned(
                &CRemovePlayerInfo::new(&[entity.entity_uuid]),
                &player.bedrock_player_list_removal(),
            );
        }
    }
}
