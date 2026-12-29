use crate::plugin::api::events::entity::entity_dye::ask_dye;
use std::sync::Arc;

use crate::block::entities::{BlockEntity, sign::Text};
use pumpkin_data::tag;
use pumpkin_data::tag::Taggable;

use crate::{
    block::{UseWithItemArgs, registry::BlockActionResult},
    entity::player::Player,
    item::{ItemBehaviour, ItemMetadata},
    plugin::api::events::entity::sheep_dye_wool::SheepDyeWoolEvent,
};

use crate::entity::EntityBase;
use pumpkin_data::item_stack::ItemStack;

pub struct DyeItem;

impl ItemMetadata for DyeItem {
    fn ids() -> Box<[u16]> {
        tag::Item::C_DYES.1.into()
    }
}

impl ItemBehaviour for DyeItem {
    fn use_on_entity(
        &self,
        item: &mut ItemStack,
        player: &Player,
        entity: Arc<dyn EntityBase>,
    ) -> bool {
        let Some(color) = item.dye_color().map(|color| color.id()) else {
            return false;
        };
        if let Some(sheep) = entity
            .cast_any()
            .downcast_ref::<crate::entity::passive::sheep::SheepEntity>()
            && item.item.has_tag(&tag::Item::MINECRAFT_SHEEP_WOOL_DYES)
            && entity.get_entity().is_alive()
            && !sheep.is_sheared()
        {
            if color == sheep.get_color() {
                return true;
            }
            let ent = entity.get_entity();
            let world = ent.world.load();
            let event = world.plugin_event(|| SheepDyeWoolEvent {
                entity_id: ent.entity_id,
                dye_color: color,
                player_id: Some(player.entity_id()),
                cancelled: false,
            });
            if event.as_ref().is_some_and(|event| event.cancelled) {
                return true;
            }
            let color = event.map_or(color, |event| event.dye_color & 0x0F);
            let Some(color) = ask_dye(ent, color, player) else {
                return true;
            };
            world.play_sound_expect(
                player,
                pumpkin_data::sound::Sound::ItemDyeUse,
                pumpkin_data::sound::SoundCategory::Players,
                &ent.pos.load(),
            );
            sheep.set_color(color);
            item.decrement_unless_creative(player.gamemode.load(), 1);
            return true;
        }
        false
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

impl DyeItem {
    pub fn apply_to_sign(
        &self,
        args: &UseWithItemArgs<'_>,
        block_entity: &Arc<dyn BlockEntity>,
        text: &Text,
    ) -> BlockActionResult {
        if !text.has_message(args.player.is_text_filtering_enabled()) {
            return BlockActionResult::PassToDefaultBlockAction;
        }
        let Some(dye_color) = args.item_stack.dye_color() else {
            return BlockActionResult::PassToDefaultBlockAction;
        };
        if text.get_color() == dye_color {
            return BlockActionResult::PassToDefaultBlockAction;
        }

        text.set_color(dye_color);

        args.world.update_block_entity(block_entity);
        args.world.play_block_sound(
            pumpkin_data::sound::Sound::ItemDyeUse,
            pumpkin_data::sound::SoundCategory::Blocks,
            *args.position,
        );
        BlockActionResult::Success
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        entity::{Entity, ai::test_support::java_sound_recipient, passive::sheep::SheepEntity},
        plugin::{BoxFuture, EventPriority, EventRwHandler},
        server::Server,
        test_support::TestServer,
    };
    use pumpkin_data::{dimension::Dimension, entity::EntityType, item::Item};
    use pumpkin_util::math::vector3::Vector3;

    const WHITE: u8 = 0;
    const RED: u8 = 14;
    const BLACK: u8 = 15;

    /// Keeps the sheep with this id as it is and turns every other one black.
    struct Repaint(i32);

    impl EventRwHandler<SheepDyeWoolEvent> for Repaint {
        fn handle<'a>(
            &'a self,
            _: &'a Arc<Server>,
            event: &'a mut SheepDyeWoolEvent,
        ) -> BoxFuture<'a, ()> {
            Box::pin(async move {
                assert_eq!(event.dye_color, RED);
                assert!(event.player_id.is_some());
                event.cancelled = event.entity_id == self.0;
                event.dye_color = BLACK;
            })
        }
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_plugin_can_stop_or_change_a_sheep_dye() -> Result<(), Box<dyn std::error::Error>> {
        let server = TestServer::new();
        let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
        let (player, _peer) = java_sound_recipient(&server, &world, "Shepherd")?;
        let sheep = || {
            let pos = Vector3::new(8.5, 64.0, 8.5);
            let sheep = SheepEntity::new(Entity::new(world.clone(), pos, &EntityType::SHEEP));
            sheep.set_color(WHITE);
            sheep
        };
        let (kept, repainted) = (sheep(), sheep());
        server.plugin_manager.register_blocking(
            Arc::new(Repaint(kept.get_entity().entity_id)),
            EventPriority::Normal,
            None,
        );
        let mut dye = ItemStack::new(2, &Item::RED_DYE);
        assert!(DyeItem.use_on_entity(&mut dye, &player, kept.clone()));
        assert_eq!((kept.get_color(), dye.item_count), (WHITE, 2));
        assert!(DyeItem.use_on_entity(&mut dye, &player, repainted.clone()));
        assert_eq!((repainted.get_color(), dye.item_count), (BLACK, 1));
        Ok(())
    }
}
