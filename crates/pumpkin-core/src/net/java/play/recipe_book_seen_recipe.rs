#[allow(clippy::wildcard_imports)]
use super::*;

impl JavaClient {
    pub fn handle_recipe_book_seen_recipe(
        &self,
        server: &Arc<Server>,
        player: &Arc<Player>,
        packet: &SRecipeBookSeenRecipe,
    ) {
        player
            .recipe_book
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .seen(
                packet.recipe_display_id.0,
                &server.recipe_manager.get_dynamic_recipes_internal(),
            );
        let event = crate::plugin::api::events::player::player_recipe_discover::PlayerRecipeDiscoverEvent::new(
            player.clone(),
            format!("display_{}", packet.recipe_display_id.0),
        );
        server.plugin_manager.fire_blocking(server, event);
    }
}
