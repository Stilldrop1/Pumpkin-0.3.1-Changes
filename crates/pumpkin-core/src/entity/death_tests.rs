//! Who gets a kill, from where and with what.
use std::sync::{Arc, Mutex, PoisonError};

use pumpkin_data::damage::DamageType;
use pumpkin_data::dimension::Dimension;
use pumpkin_data::effect::StatusEffect;
use pumpkin_data::entity::EntityType;
use pumpkin_data::item::Item;
use pumpkin_data::item_stack::ItemStack;
use pumpkin_data::potion::Effect;
use pumpkin_data::statistic::StatisticCategory;
use pumpkin_data::{Advancement, damage};
use pumpkin_util::math::{vector2::Vector2, vector3::Vector3};
use pumpkin_world::chunk::ChunkData;
use serde_json::json;
use uuid::Uuid;

use crate::entity::ai::test_support::{java_sound_recipient, load_pack, server_with_nether};
use crate::entity::mob::slime::SlimeEntity;
use crate::entity::player::Player;
use crate::entity::projectile::arrow::ArrowEntity;
use crate::entity::r#type::from_type;
use crate::entity::{Entity, EntityBase};
use crate::plugin::entity::entity_death::EntityDeathEvent;
use crate::plugin::{BoxFuture, EventPriority, EventRwHandler};
use crate::server::Server;
use crate::stores::moves::tests::add_test_items;
use crate::world::World;

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

/// Who killed, and the kind of what touched the victim.
type Seen = (Option<Uuid>, Option<&'static str>, u16);

#[derive(Default)]
struct Deaths(Mutex<Vec<Seen>>);

impl EventRwHandler<EntityDeathEvent> for Deaths {
    fn handle<'a>(
        &'a self,
        _: &'a Arc<Server>,
        event: &'a mut EntityDeathEvent,
    ) -> BoxFuture<'a, ()> {
        let killer = event.killer.as_ref();
        let direct = event.direct_killer.as_ref();
        let seen = (
            killer.map(|killer| killer.get_entity().entity_uuid),
            direct.map(|direct| direct.get_entity().entity_type.resource_name),
            event.damage_type.id.into(),
        );
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(seen);
        Box::pin(std::future::ready(()))
    }
}

/// A new victim that dies by this.
fn kill(
    world: &Arc<World>,
    kind: &'static EntityType,
    place: Vector3<f64>,
    damage: damage::DamageType,
    source: &dyn EntityBase,
    player: &Player,
) -> TestResult {
    let victim = from_type(kind, place, world, Uuid::new_v4());
    world.add_entity_silent(victim.clone());
    let living = victim.get_living_entity().ok_or("not alive")?;
    let hit = living.damage_with_context(
        victim.as_ref(),
        1000.0,
        damage,
        None,
        Some(source),
        Some(player),
    );
    assert!(hit && living.health.load() <= 0.0);
    let killed = player.stats.lock().map_err(|_| "stats")?;
    let killed = killed.get(StatisticCategory::Killed, i32::from(kind.id));
    assert_eq!(killed, 1, "{}", kind.resource_name);
    Ok(())
}

/// Kills a pig without and a cow with the weapon of a mod, which only then drops a diamond.
fn loot_knows_the_weapon(
    server: &Arc<Server>,
    world: &Arc<World>,
    player: &Arc<Player>,
    place: Vector3<f64>,
) -> TestResult {
    let table = json!({"type": "minecraft:entity", "pools": [{"rolls": 1, "entries": [{
        "type": "minecraft:item", "name": "minecraft:diamond", "condition": {
            "type": "minecraft:entity_properties", "entity": "attacker",
            "predicate": {"minecraft:equipment": {"mainhand": {"items": "test:bag"}}}
        }
    }]}]});
    load_pack(
        server,
        &[
            ("minecraft/loot_table/entities/cow.json", table.clone()),
            ("minecraft/loot_table/entities/pig.json", table),
        ],
    )?;
    let diamonds = || {
        let entities = world.entities.load();
        let items = entities
            .iter()
            .filter_map(|entity| entity.get_item_entity());
        items
            .filter(|item| {
                let stack = item.get_item_stack().lock();
                stack.is_ok_and(|stack| stack.item == &Item::DIAMOND)
            })
            .count()
    };
    let punch = DamageType::PLAYER_ATTACK;
    kill(
        world,
        &EntityType::PIG,
        place,
        punch,
        player.as_ref(),
        player,
    )?;
    assert_eq!(diamonds(), 0);
    let weapon = Item::from_registry_key("test:bag").ok_or("no weapon")?;
    player.inventory().set_held_item(ItemStack::new(1, weapon));
    kill(
        world,
        &EntityType::COW,
        place,
        punch,
        player.as_ref(),
        player,
    )?;
    assert_eq!(diamonds(), 1);
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn kills_count_from_another_dimension_by_arrow_and_by_the_weapon_of_a_mod() -> TestResult {
    add_test_items();
    let folder = tempfile::tempdir()?;
    let server = server_with_nether(&folder, None).await?;
    let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
    let nether = server.get_world_from_dimension(&Dimension::THE_NETHER);
    for world in [&world, &nether] {
        let chunk = ChunkData::empty_sync(0, 0);
        world.level.loaded_chunks.insert(Vector2::new(0, 0), chunk);
    }
    let (player, _peer) = java_sound_recipient(&server, &world, "Hunter")?;
    player
        .advancements
        .lock()
        .map_err(|_| "advancements")?
        .set_player(&player);
    let id = player.gameprofile.id;
    let deaths = Arc::new(Deaths::default());
    server
        .plugin_manager
        .register_blocking(deaths.clone(), EventPriority::Normal, None);
    let last = || deaths.0.lock().ok().and_then(|mut deaths| deaths.pop());
    let place = Vector3::new(8.5, 80.0, 8.5);
    player.get_entity().set_pos(place);

    // The player went away before the wind charge hit. The reward waits for the player's turn.
    let charge = from_type(
        &EntityType::BREEZE_WIND_CHARGE,
        place,
        &nether,
        Uuid::new_v4(),
    );
    nether.add_entity_silent(charge.clone());
    let wind = DamageType::WIND_CHARGE;
    kill(
        &nether,
        &EntityType::BREEZE,
        place,
        wind,
        charge.as_ref(),
        &player,
    )?;
    let seen = (Some(id), Some("breeze_wind_charge"), wind.id.into());
    assert_eq!(last(), Some(seen));
    assert!(!player.has_advancement(Advancement::ADVENTURE_BLOWBACK));
    player.tick(&server);
    assert!(player.has_advancement(Advancement::ADVENTURE_BLOWBACK));

    // An arrow, first from too near and then from far enough for its advancement.
    let arrow = Entity::new(world.clone(), place, &EntityType::ARROW);
    let arrow = Arc::new(ArrowEntity::new(arrow, Some(player.get_entity())));
    world.add_entity_silent(arrow.clone());
    player.get_entity().set_pos(place);
    let hit = DamageType::ARROW;
    let near = place.add_raw(5.0, 0.0, 0.0);
    kill(
        &world,
        &EntityType::SPIDER,
        near,
        hit,
        arrow.as_ref(),
        &player,
    )?;
    assert!(!player.has_advancement(Advancement::ADVENTURE_SNIPER_DUEL));
    let far = place.add_raw(60.0, 0.0, 0.0);
    kill(
        &world,
        &EntityType::SKELETON,
        far,
        hit,
        arrow.as_ref(),
        &player,
    )?;
    assert!(player.has_advancement(Advancement::ADVENTURE_SNIPER_DUEL));
    assert_eq!(last(), Some((Some(id), Some("arrow"), hit.id.into())));

    let punch = DamageType::PLAYER_ATTACK;
    loot_knows_the_weapon(&server, &world, &player, place)?;
    assert_eq!(last(), Some((Some(id), Some("player"), punch.id.into())));
    server.shutdown().await;
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_dead_slime_gives_its_effects_to_the_halves() -> TestResult {
    let world = crate::test_support::TestWorld::new();
    let place = Vector3::new(0.0, 64.0, 0.0);
    let slime = SlimeEntity::new(Entity::new(world.clone(), place, &EntityType::SLIME));
    slime.set_size(4, true);
    let cow = from_type(&EntityType::COW, place, &world, Uuid::new_v4());
    world.add_entity_silent(slime.clone());
    world.add_entity_silent(cow.clone());
    let speed = Effect {
        effect_type: &StatusEffect::SPEED,
        duration: 200,
        amplifier: 2,
        ambient: false,
        show_particles: true,
        show_icon: true,
        blend: false,
    };
    let kept = |entity: &dyn EntityBase| -> TestResult<bool> {
        let living = entity.get_living_entity().ok_or("not alive")?;
        Ok(living.has_effect(&StatusEffect::SPEED))
    };
    for entity in [slime.clone() as Arc<dyn EntityBase>, cow] {
        let living = entity.get_living_entity().ok_or("not alive")?;
        living.add_effect(speed.clone());
        living.set_health(0.0);
        living.on_death(DamageType::GENERIC, None, None);
        let is_slime = entity.get_entity().entity_type == &EntityType::SLIME;
        assert_eq!(kept(entity.as_ref())?, is_slime);
    }
    world.remove_entity(slime.as_ref());
    let entities = world.entities.load();
    let halves = entities.iter();
    let halves = halves.filter(|half| half.get_entity().entity_type == &EntityType::SLIME);
    let mut count = 0;
    for half in halves {
        assert!(kept(half.as_ref())?);
        count += 1;
    }
    assert!((2..=4).contains(&count), "{count}");
    Ok(())
}
