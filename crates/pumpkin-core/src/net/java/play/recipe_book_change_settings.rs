#[allow(clippy::wildcard_imports)]
use super::*;

impl JavaClient {
    pub fn handle_recipe_book_change_settings(
        &self,
        server: &Arc<Server>,
        player: &Arc<Player>,
        packet: &SRecipeBookChangeSettings,
    ) {
        let book = |kind: i32| format!("{:?}", VarInt(kind));
        let mut event = crate::plugin::api::events::player::player_recipe_book_settings_change::PlayerRecipeBookSettingsChangeEvent::new(
            player.clone(),
            book(packet.book_type.0),
            packet.is_open,
            packet.is_filtering,
        );
        event = server.plugin_manager.fire_blocking(server, event);
        if event.cancelled {
            return;
        }
        let chosen = (0..4).find(|kind| book(*kind) == event.book_type);
        player
            .recipe_book_settings
            .store(player.recipe_book_settings.load().with(
                chosen.unwrap_or(packet.book_type.0),
                event.is_open,
                event.is_filtering,
            ));
    }
}
