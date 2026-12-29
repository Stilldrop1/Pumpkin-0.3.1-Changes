#[allow(clippy::wildcard_imports)]
use super::*;

impl JavaClient {
    pub fn handle_recipe_book_seen_recipe(
        &self,
        server: &Arc<Server>,
        player: &Arc<Player>,
        packet: &SRecipeBookSeenRecipe,
    ) {
        let mut event = crate::plugin::api::events::player::player_recipe_discover::PlayerRecipeDiscoverEvent::new(
            player.clone(),
            format!("display_{}", packet.recipe_display_id.0),
        );
        event = server.plugin_manager.fire_blocking(server, event);
        if event.cancelled {
            return;
        }
        let chosen = event.recipe_id.strip_prefix("display_");
        let chosen = chosen.and_then(|id| id.parse().ok());
        player
            .recipe_book
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .seen(
                chosen.unwrap_or(packet.recipe_display_id.0),
                &server.recipe_manager.get_dynamic_recipes_internal(),
            );
    }
}
