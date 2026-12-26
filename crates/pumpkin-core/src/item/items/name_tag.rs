use std::sync::Arc;
use std::sync::atomic::Ordering;

use crate::entity::EntityBase;
use crate::entity::player::Player;
use crate::item::{ItemBehaviour, ItemMetadata};
use crate::plugin::api::events::player::player_name_entity::PlayerNameEntityEvent;
use pumpkin_data::data_component_impl::CustomNameImpl;
use pumpkin_data::item::Item;
use pumpkin_data::item_stack::ItemStack;

pub struct NameTagItem;

impl ItemMetadata for NameTagItem {
    fn ids() -> Box<[u16]> {
        [Item::NAME_TAG.id].into()
    }
}

impl ItemBehaviour for NameTagItem {
    fn use_on_entity(
        &self,
        item: &mut ItemStack,
        player: &Player,
        entity: Arc<dyn EntityBase>,
    ) -> bool {
        let raw_entity = entity.get_entity();
        if let Some(living) = entity.get_living_entity()
            && raw_entity.entity_type.saveable
            && living.entity.is_alive()
            && let Some(name) = item.get_data_component::<CustomNameImpl>()
        {
            let mut name = name.name.clone();
            let world = raw_entity.world.load();
            if let Some(player) = world.get_player_by_id(player.entity_id())
                && let Some(event) = world.plugin_event(|| PlayerNameEntityEvent {
                    player,
                    entity_id: raw_entity.entity_id,
                    name: name.clone(),
                    cancelled: false,
                })
            {
                if event.cancelled {
                    return true;
                }
                name = event.name;
            }
            entity.set_custom_name(name);
            if let Some(mob) = entity.get_mob() {
                mob.get_mob_entity()
                    .persistence_required
                    .store(true, Ordering::Relaxed);
            }
            item.decrement_unless_creative(player.gamemode.load(), 1);
            return true;
        }
        false
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        entity::{ai::test_support::java_sound_recipient, r#type::from_type},
        plugin::{BoxFuture, EventPriority, EventRwHandler},
        server::Server,
        test_support::TestServer,
    };
    use pumpkin_data::{dimension::Dimension, entity::EntityType};
    use pumpkin_util::{math::vector3::Vector3, text::TextComponent};

    /// Leaves the entity with this id without a name and calls every other one Bessie.
    struct Rename(i32);

    impl EventRwHandler<PlayerNameEntityEvent> for Rename {
        fn handle<'a>(
            &'a self,
            _: &'a Arc<Server>,
            event: &'a mut PlayerNameEntityEvent,
        ) -> BoxFuture<'a, ()> {
            Box::pin(async move {
                assert_eq!(event.player.gameprofile.name, "Farmer");
                assert_eq!(event.name, TextComponent::text("Daisy"));
                event.cancelled = event.entity_id == self.0;
                event.name = TextComponent::text("Bessie");
            })
        }
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_plugin_can_stop_or_change_a_name_tag() -> Result<(), Box<dyn std::error::Error>> {
        let server = TestServer::new();
        let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
        let (player, _peer) = java_sound_recipient(&server, &world, "Farmer")?;
        let cow = || {
            let pos = Vector3::new(8.5, 64.0, 8.5);
            from_type(&EntityType::COW, pos, &world, uuid::Uuid::new_v4())
        };
        let (nameless, renamed) = (cow(), cow());
        server.plugin_manager.register_blocking(
            Arc::new(Rename(nameless.get_entity().entity_id)),
            EventPriority::Normal,
            None,
        );
        let mut tags = ItemStack::new(2, &Item::NAME_TAG);
        tags.set_data_component(CustomNameImpl {
            name: TextComponent::text("Daisy"),
        });

        assert!(NameTagItem.use_on_entity(&mut tags, &player, nameless.clone()));
        assert!(nameless.get_entity().custom_name.load().is_none());
        assert_eq!(tags.item_count, 2);

        assert!(NameTagItem.use_on_entity(&mut tags, &player, renamed.clone()));
        let name = renamed.get_entity().custom_name.load_full();
        assert_eq!(*name, Some(TextComponent::text("Bessie")));
        assert_eq!(tags.item_count, 1);
        Ok(())
    }
}
