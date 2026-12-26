use std::borrow::Cow;
use std::sync::{Arc, Mutex, PoisonError};

use pumpkin_data::{
    dimension::Dimension, entity::EntityType, item::Item, item_stack::ItemStack,
    villager::VillagerProfession,
};
use pumpkin_protocol::{
    codec::item_stack_seralizer::ItemStackSerializer, java::client::play::MerchantOffer,
};
use pumpkin_util::math::vector3::Vector3;

use super::VillagerEntity;
use crate::{
    entity::{Entity, EntityBase},
    plugin::{
        BoxFuture, EventPriority, EventRwHandler, Payload,
        api::events::entity::villager_acquire_trade::VillagerAcquireTradeEvent,
    },
    server::Server,
    test_support::TestServer,
    world::World,
};

struct Listener<F>(F);

impl<E: Payload, F: Fn(&mut E) + Send + Sync> EventRwHandler<E> for Listener<F> {
    fn handle<'a>(&'a self, _: &'a Arc<Server>, event: &'a mut E) -> BoxFuture<'a, ()> {
        Box::pin(async move { (self.0)(event) })
    }
}

fn listen<E: Payload + 'static>(
    server: &Arc<Server>,
    handler: impl Fn(&mut E) + Send + Sync + 'static,
) {
    server.plugin_manager.register_blocking::<E, _>(
        Arc::new(Listener(handler)),
        EventPriority::Normal,
        None,
    );
}

fn villager(world: &Arc<World>) -> Arc<VillagerEntity> {
    let pos = Vector3::new(8.5, 64.0, 8.5);
    let villager = VillagerEntity::new(Entity::new(world.clone(), pos, &EntityType::VILLAGER));
    world.add_entity_silent(villager.clone());
    villager
}

fn offer(uses: i32) -> MerchantOffer {
    let stack = |item| ItemStackSerializer(Cow::Owned(ItemStack::new(1, item)));
    MerchantOffer {
        base_cost_a: stack(&Item::EMERALD),
        output: stack(&Item::BREAD),
        cost_b: None,
        reward_exp: true,
        uses,
        max_uses: 16,
        xp: 1,
        special_price: 0,
        price_multiplier: 0.05,
        demand: 0,
    }
}

fn uses(villager: &VillagerEntity) -> Vec<i32> {
    let offers = villager
        .offers
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    offers.iter().map(|offer| offer.uses).collect()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_plugin_can_stop_or_move_a_new_trade() {
    let server = TestServer::new();
    let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
    let villager = villager(&world);
    let id = villager.get_entity().entity_id;
    // The marks are uses, a trade the villager just got has none.
    let old = || {
        *villager
            .offers
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = vec![offer(1), offer(2)];
    };

    old();
    villager.add_trades(VillagerProfession::Farmer, 1);
    assert_eq!(uses(&villager), [1, 2, 0, 0]);

    let seen = Arc::new(Mutex::new(Vec::new()));
    listen(&server, {
        let seen = seen.clone();
        move |event: &mut VillagerAcquireTradeEvent| {
            assert_eq!(event.entity_id, id);
            let mut seen = seen.lock().unwrap_or_else(PoisonError::into_inner);
            seen.push(event.recipe_index);
            event.cancelled = seen.len() == 1;
            event.recipe_index = 1;
        }
    });
    old();
    villager.add_trades(VillagerProfession::Farmer, 1);
    assert_eq!(uses(&villager), [1, 0, 2]);
    assert_eq!(*seen.lock().unwrap_or_else(PoisonError::into_inner), [2, 2]);
}
