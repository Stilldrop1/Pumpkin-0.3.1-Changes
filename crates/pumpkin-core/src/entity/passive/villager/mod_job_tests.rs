use super::{VillagerData, VillagerEntity, VillagerProfession, VillagerType};
use crate::entity::ai::test_support::{load_pack, server};
use crate::entity::{Entity, NBTStorage};
use pumpkin_data::poi_type::PoiType;
use pumpkin_data::{Block, dimension::Dimension, entity::EntityType, item::Item, mod_jobs};
use pumpkin_nbt::compound::NbtCompound;
use pumpkin_protocol::java::client::play::MetadataSerializer;
use pumpkin_util::{math::vector3::Vector3, version::JavaMinecraftVersion};

fn sent(data: VillagerData) -> Vec<u8> {
    let mut sent = Vec::new();
    let version = JavaMinecraftVersion::V_26_4;
    data.write_metadata(&mut sent, &version).unwrap();
    sent
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_villager_trades_with_a_job_of_a_mod_and_keeps_it() {
    let folder = tempfile::tempdir().unwrap();
    let server = server(&folder).await.unwrap();
    let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
    let baker = mod_jobs::Declaration {
        name: "own:baker".to_owned(),
        blocks: vec![&Block::CHISELED_TUFF],
        wants: vec![&Item::EGG],
        sound: None,
    };
    mod_jobs::publish(vec![baker], Vec::new()).unwrap();
    let trade = serde_json::json!({
        "wants": { "id": "minecraft:egg", "count": 3 },
        "gives": { "id": "minecraft:cake" },
        "max_uses": 4,
    });
    let set = serde_json::json!({ "trades": ["own:baker/cake"], "amount": 1 });
    let files = [
        ("own/villager_trade/baker/cake.json", trade),
        ("own/trade_set/baker/level_1.json", set),
    ];
    load_pack(&server, &files).unwrap();

    let state = Block::CHISELED_TUFF.default_state.id.as_u16();
    let site = PoiType::from_state_id(state).unwrap();
    let job = VillagerProfession::from_held_job_site(site).unwrap();
    let position = Vector3::new(0.5, 64.0, 0.5);
    let villager =
        || VillagerEntity::new(Entity::new(world.clone(), position, &EntityType::VILLAGER));
    let first = villager();
    let data = VillagerData::new(VillagerType::Plains, job, 1);
    first.set_villager_data(data);
    first.generate_trades(job, 1);
    let sells: Vec<_> = {
        let offers = first.offers.lock().unwrap();
        offers.iter().map(|offer| offer.output.0.item.id).collect()
    };
    assert_eq!(sells, [Item::CAKE.id]);
    assert_eq!(sent(data)[1], 15);

    // Without the mod it keeps the job, and clients see none.
    let mut saved = NbtCompound::new();
    NBTStorage::write_nbt(&*first, &mut saved);
    mod_jobs::publish(Vec::new(), vec!["own:baker".to_owned()]).unwrap();
    let second = villager();
    NBTStorage::read_nbt_non_mut(&*second, &saved);
    let data = *second.villager_data.lock().unwrap();
    assert_eq!(data.profession_enum().to_name(), "own:baker");
    assert_eq!(sent(data)[1], 0);
    assert_eq!(data.write_nbt().get_string("profession"), Some("own:baker"));
    server.shutdown().await;
}
