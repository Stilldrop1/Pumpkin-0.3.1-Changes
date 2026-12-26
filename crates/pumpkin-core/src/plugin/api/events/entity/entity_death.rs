use crate::entity::EntityBase;
use crate::entity::player::Player;
use pumpkin_data::damage::DamageType;
use pumpkin_data::item_stack::ItemStack;
use pumpkin_macros::{Event, cancellable};
use pumpkin_util::text::TextComponent;
use std::sync::Arc;

/// An event that occurs when an entity dies, before its drops appear.
///
/// The inventory of a player and of mobs that carry things is not among the drops.
#[derive(Event, Clone)]
pub struct EntityDeathEvent {
    /// The ID of the entity that died.
    pub entity_id: i32,

    /// The amount of experience dropped by the entity.
    pub dropped_exp: i32,

    /// The dropped items.
    #[event(extension = "entity-death-details")]
    pub drops: Vec<ItemStack>,

    /// The kind of damage that killed the entity.
    #[event(extension = "entity-death-details")]
    pub damage_type: DamageType,

    /// Who is responsible, such as the shooter of an arrow.
    #[event(extension = "entity-death-details")]
    pub killer: Option<Arc<dyn EntityBase>>,

    /// What touched the entity, such as the arrow.
    #[event(extension = "entity-death-details")]
    pub direct_killer: Option<Arc<dyn EntityBase>>,
}

/// An event that occurs when a player dies.
#[cancellable]
#[derive(Event, Clone)]
pub struct PlayerDeathEvent {
    /// The player that died.
    pub player: Arc<Player>,

    /// The death message to be broadcasted.
    pub death_message: TextComponent,

    /// The amount of experience dropped by the player.
    pub dropped_exp: i32,

    /// Whether the player keeps their inventory upon death.
    pub keep_inventory: bool,
}

impl PlayerDeathEvent {
    #[must_use]
    pub const fn new(player: Arc<Player>, death_message: TextComponent, dropped_exp: i32) -> Self {
        Self {
            player,
            death_message,
            dropped_exp,
            keep_inventory: false,
            cancelled: false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entity::ai::test_support;
    use crate::entity::r#type::from_type;
    use crate::plugin::{EventPriority, EventRwHandler};
    use crate::server::Server;
    use crate::test_support::TestServer;
    use crate::world::World;
    use pumpkin_data::{dimension::Dimension, entity::EntityType, item::Item};
    use pumpkin_util::math::vector3::Vector3;
    use std::pin::Pin;

    struct ChangeDrops;

    impl EventRwHandler<EntityDeathEvent> for ChangeDrops {
        fn handle<'a>(
            &'a self,
            _server: &'a Arc<Server>,
            event: &'a mut EntityDeathEvent,
        ) -> Pin<Box<dyn Future<Output = ()> + Send + 'a>> {
            Box::pin(async move {
                assert_eq!(event.damage_type.id, DamageType::PLAYER_ATTACK.id);
                assert!(event.killer.is_some());
                event.drops = vec![ItemStack::new(2, &Item::DIAMOND)];
                event.dropped_exp = 9;
            })
        }
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn plugins_change_drops_and_experience() -> Result<(), Box<dyn std::error::Error>> {
        let server = TestServer::new();
        let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
        let (killer, _peer) = test_support::java_sound_recipient(&server, &world, "Killer")?;
        server
            .plugin_manager
            .register_blocking::<EntityDeathEvent, _>(
                Arc::new(ChangeDrops),
                EventPriority::Normal,
                None,
            );
        let position = Vector3::new(0.5, 100.0, 0.5);
        let cow = from_type(&EntityType::COW, position, &world, uuid::Uuid::new_v4());
        world.add_entity_silent(cow.clone());
        let living = cow.get_living_entity().ok_or("a cow lives")?;
        let killer: &dyn EntityBase = killer.as_ref();
        living.on_death(DamageType::PLAYER_ATTACK, Some(killer), Some(killer));

        let count = |world: &World, kind: &'static EntityType| {
            let entities = world.entities.load();
            entities
                .iter()
                .filter(|entity| entity.get_entity().entity_type == kind)
                .count()
        };
        assert_eq!(count(&world, &EntityType::ITEM), 1);
        assert!(count(&world, &EntityType::EXPERIENCE_ORB) > 0);
        Ok(())
    }
}
