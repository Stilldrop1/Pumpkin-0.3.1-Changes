use rand::{RngExt, rng};
use std::sync::Arc;

use crate::entity::Entity;
use crate::entity::EntityBase;
use crate::entity::player::Player;
use crate::entity::projectile::snowball::SnowballEntity;
use crate::item::{ItemBehaviour, ItemMetadata};
use pumpkin_data::entity::EntityType;
use pumpkin_data::item::Item;
use pumpkin_data::sound::Sound;
use pumpkin_data::statistic::StatisticCategory;

pub struct SnowBallItem;

impl ItemMetadata for SnowBallItem {
    fn ids() -> Box<[u16]> {
        [Item::SNOWBALL.id].into()
    }
}

const POWER: f32 = 1.5;
const THROW_SOUND_VOLUME: f32 = 0.5;

impl ItemBehaviour for SnowBallItem {
    fn normal_use(&self, item: &Item, player: &Player) {
        let (yaw, pitch) = player.rotation();
        self.normal_use_with_hand(item, player, yaw, pitch, pumpkin_util::Hand::Right);
    }

    fn normal_use_with_hand(
        &self,
        _item: &Item,
        player: &Player,
        yaw: f32,
        pitch: f32,
        hand: pumpkin_util::Hand,
    ) {
        let stack = match hand {
            pumpkin_util::Hand::Right => player.inventory.held_item(),
            pumpkin_util::Hand::Left => player.inventory.off_hand_item(),
        };
        if stack.is_empty() || stack.item.id != Item::SNOWBALL.id {
            return;
        }

        let position = player.position();
        let world = player.world();
        world.play_sound_fine(
            Sound::EntitySnowballThrow,
            pumpkin_data::sound::SoundCategory::Neutral,
            &position,
            THROW_SOUND_VOLUME,
            0.4 / (rng().random::<f32>() * 0.4 + 0.8),
        );
        let entity = Entity::new(world.clone(), position, &EntityType::SNOWBALL);
        let snowball = SnowballEntity::new_shot(entity, player.get_entity());
        snowball
            .thrown
            .set_velocity_from(pitch, yaw, 0.0, POWER, 1.0);
        snowball.set_item_stack(stack.copy_with_count(1));
        world.spawn_entity(Arc::new(snowball));

        let item_id = stack.item.id;
        player.use_up(hand, &stack);
        player.increment_stat(StatisticCategory::Used, i32::from(item_id), 1);
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entity::ai::test_support;
    use crate::plugin::api::events::EventPriority;
    use crate::plugin::api::events::entity::projectile_launch::ProjectileLaunchEvent;
    use crate::plugin::{BoxFuture, EventRwHandler};
    use crate::server::Server;
    use pumpkin_data::dimension::Dimension;
    use pumpkin_data::item_stack::ItemStack;
    use pumpkin_util::Hand;
    use pumpkin_util::math::vector3::Vector3;
    use pumpkin_world::chunk::ChunkData;

    /// Puts something else into the hand that throws.
    struct Swap(Arc<Player>, ItemStack);

    impl EventRwHandler<ProjectileLaunchEvent> for Swap {
        fn handle<'a>(
            &'a self,
            _: &'a Arc<Server>,
            _: &'a mut ProjectileLaunchEvent,
        ) -> BoxFuture<'a, ()> {
            self.0.inventory.set_held_item(self.1.clone());
            Box::pin(std::future::ready(()))
        }
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn what_plugins_put_into_the_hand_stays() -> Result<(), Box<dyn std::error::Error>> {
        let folder = tempfile::tempdir()?;
        let server = test_support::server(&folder).await?;
        let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
        let chunk = ChunkData::empty_sync(0, 0);
        world
            .level
            .insert_loaded_chunk(pumpkin_util::math::vector2::Vector2::new(0, 0), chunk);
        let (player, _peer) = test_support::java_sound_recipient(&server, &world, "Thrower")?;
        player.get_entity().set_pos(Vector3::new(4.5, 70.0, 4.5));
        let throw = || {
            let snowballs = ItemStack::new(5, &Item::SNOWBALL);
            player.inventory.set_held_item(snowballs);
            SnowBallItem.normal_use_with_hand(&Item::SNOWBALL, &player, 0.0, 0.0, Hand::Right);
            let left = player.inventory.held_item();
            (left.item.id, left.item_count)
        };
        assert_eq!(throw(), (Item::SNOWBALL.id, 4));
        for (stack, left) in [(&Item::DIAMOND, 7), (&Item::SNOWBALL, 6)] {
            let swap = Swap(player.clone(), ItemStack::new(7, stack));
            let plugins = &server.plugin_manager;
            plugins.register_blocking::<ProjectileLaunchEvent, _>(
                Arc::new(swap),
                EventPriority::Normal,
                None,
            );
            assert_eq!(throw(), (stack.id, left));
        }
        server.shutdown().await;
        Ok(())
    }
}
