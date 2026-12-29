//! Every vanilla mob can be the base of a mob of a mod.
use crate::entity::ai::test_support::{load_pack, server};
use crate::entity::item::ItemEntity;
use crate::entity::missing::tests::add_test_mobs;
use crate::entity::r#type::{from_type, load_entity_from_nbt};
use crate::server::Server;
use crate::world::World;
use pumpkin_data::attributes::Attributes;
use pumpkin_data::damage::DamageType;
use pumpkin_data::dimension::Dimension;
use pumpkin_data::entity::EntityType;
use pumpkin_data::item::Item;
use pumpkin_data::mod_entities::can_be_example;
use pumpkin_nbt::compound::NbtCompound;
use pumpkin_util::math::vector2::Vector2;
use pumpkin_util::math::vector3::Vector3;
use pumpkin_world::chunk::ChunkData;
use std::sync::Arc;
use uuid::Uuid;

/// These hit in another way, such as from afar or by exploding.
const NO_BITE: [&EntityType; 1] = [&EntityType::CREEPER];

fn drops(world: &World) -> usize {
    let mut found = 0;
    for entity in world.entities.load().iter() {
        let item = entity.cast_any().downcast_ref::<ItemEntity>();
        let is_loot = item.is_some_and(|item| {
            let stack = item.get_item_stack().lock();
            stack.is_ok_and(|stack| stack.item == &Item::DIAMOND)
        });
        if is_loot {
            entity.get_entity().remove();
            found += 1;
        }
    }
    found
}

/// Gives the first thing that a mob with this base can not do.
fn try_base(server: &Server, world: &Arc<World>, base: &EntityType) -> Option<&'static str> {
    let place = Vector3::new(8.5, 100.0, 8.5);
    let kind = EntityType::from_name(&format!("base:{}", base.resource_name))?;
    let mob = from_type(kind, place, world, Uuid::new_v4());
    if mob.get_mob().is_none() || !world.spawn_entity(mob.clone()) {
        return Some("spawn");
    }
    mob.tick(mob.as_ref(), server);

    let bites = base
        .attributes
        .iter()
        .any(|(kind, damage)| kind.id == Attributes::ATTACK_DAMAGE.id && *damage > 0.0);
    if bites && !NO_BITE.contains(&base) {
        let target = from_type(&EntityType::COW, place, world, Uuid::new_v4());
        world.spawn_entity(target.clone());
        let hit = mob
            .get_mob()
            .is_some_and(|mob| mob.do_hurt_target(target.as_ref()));
        target.get_entity().remove();
        if !hit {
            return Some("fight");
        }
    }

    let mut saved = NbtCompound::new();
    mob.write_nbt(&mut saved);
    let loaded = load_entity_from_nbt(&saved, place, world);
    if !loaded.is_some_and(|loaded| loaded.get_entity().entity_type == kind) {
        return Some("save");
    }

    drops(world);
    mob.damage(mob.as_ref(), 100_000.0, DamageType::GENERIC_KILL);
    let dropped = drops(world);
    mob.get_entity().remove();
    (dropped != 1).then_some("drop")
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn mobs_of_mods_can_be_like_every_vanilla_mob() -> Result<(), Box<dyn std::error::Error>> {
    add_test_mobs();
    let folder = tempfile::tempdir()?;
    let server = server(&folder).await?;
    let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
    for x in -1..=1 {
        for z in -1..=1 {
            let chunk = ChunkData::empty_sync(x, z);
            world.level.loaded_chunks.insert(Vector2::new(x, z), chunk);
        }
    }
    let table = serde_json::json!({"type": "minecraft:entity", "pools": [{"rolls": 1,
        "entries": [{"type": "minecraft:item", "name": "minecraft:diamond"}]}]});
    let bases: Vec<_> = EntityType::ALL
        .iter()
        .copied()
        .filter(|base| base.mob && can_be_example(base))
        .collect();
    let files: Vec<_> = bases
        .iter()
        .map(|base| format!("base/loot_table/entities/{}.json", base.resource_name))
        .collect();
    let pack: Vec<_> = files
        .iter()
        .map(|file| (file.as_str(), table.clone()))
        .collect();
    load_pack(&server, &pack)?;
    let wrong: Vec<_> = bases
        .iter()
        .filter_map(|base| Some((base.resource_name, try_base(&server, &world, base)?)))
        .collect();
    assert!(wrong.is_empty(), "{wrong:?}");
    assert!(bases.len() > 80);
    server.shutdown().await;
    Ok(())
}
