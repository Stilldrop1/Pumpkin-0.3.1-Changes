use std::sync::{
    Arc, Mutex, PoisonError,
    atomic::{AtomicBool, Ordering::Relaxed},
};

use pumpkin_data::dimension::Dimension;
use pumpkin_world::chunk::ChunkData;

use super::*;
use crate::{
    plugin::{BoxFuture, EventPriority, EventRwHandler},
    server::Server,
    test_support::TestServer,
};

#[derive(Default)]
struct Spells {
    allow: AtomicBool,
    seen: Mutex<Vec<(i32, String)>>,
}

impl EventRwHandler<EntitySpellCastEvent> for Spells {
    fn handle<'a>(
        &'a self,
        _: &'a Arc<Server>,
        event: &'a mut EntitySpellCastEvent,
    ) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            event.cancelled = !self.allow.load(Relaxed);
            self.seen
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push((event.entity_id, event.spell.clone()));
        })
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_plugin_can_stop_an_evoker_spell() -> Result<(), Box<dyn std::error::Error>> {
    let server = TestServer::new();
    let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
    let pos = Vector3::new(8.5, 64.0, 8.5);
    world.level.loaded_chunks.insert(
        BlockPos::floored_v(pos).chunk_position(),
        ChunkData::empty_sync(0, 0),
    );
    let evoker = EvokerEntity::new(Entity::new(world.clone(), pos, &EntityType::EVOKER));
    let sheep = SheepEntity::new(Entity::new(world.clone(), pos, &EntityType::SHEEP));
    sheep.set_color(DyeColor::Blue as u8);
    world.add_entity_silent(evoker.clone());
    world.add_entity_silent(sheep.clone());
    evoker.mob_entity.set_target(Some(sheep.clone()));
    let spells = Arc::new(Spells::default());
    server
        .plugin_manager
        .register_blocking(spells.clone(), EventPriority::Normal, None);

    let weak = Arc::downgrade(&evoker);
    let mut goals: [Box<dyn Goal>; 3] = [
        Box::new(EvokerAttackSpellGoal::new(weak.clone())),
        Box::new(EvokerSummonSpellGoal::new(weak.clone())),
        Box::new(EvokerWololoSpellGoal::new(weak)),
    ];
    let mut cast_all = || {
        for goal in &mut goals {
            evoker
                .wololo_target_id
                .store(Some(sheep.get_entity().entity_id));
            goal.start(evoker.as_ref());
            for _ in 0..40 {
                goal.tick(evoker.as_ref());
            }
        }
    };
    let effects = || {
        let entities = world.entities.load();
        let count = |kind| {
            entities
                .iter()
                .filter(|e| e.get_entity().entity_type == kind)
                .count()
        };
        (
            count(&EntityType::EVOKER_FANGS) > 0,
            count(&EntityType::VEX),
            sheep.get_color() == DyeColor::Red as u8,
        )
    };
    for x in 5..=11 {
        for z in 5..=11 {
            world.set_block_state(
                &BlockPos::new(x, 63, z),
                pumpkin_data::Block::STONE.default_state.id,
                pumpkin_world::world::BlockFlags::empty(),
            );
        }
    }

    cast_all();
    assert_eq!(effects(), (false, 0, false));
    spells.allow.store(true, Relaxed);
    cast_all();
    assert_eq!(effects(), (true, 3, true));

    let seen = spells.seen.lock().unwrap_or_else(PoisonError::into_inner);
    let id = evoker.get_entity().entity_id;
    let expected = ["fangs", "summon_vex", "wololo"].map(|spell| (id, spell.to_owned()));
    assert_eq!(*seen, [expected.clone(), expected].concat());
    Ok(())
}
