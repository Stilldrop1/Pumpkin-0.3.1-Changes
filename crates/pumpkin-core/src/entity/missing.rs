//! Mobs whose mod is not there.
use pumpkin_data::block_state::PistonBehavior;
use std::sync::{Mutex, PoisonError, atomic::Ordering};

use crate::{
    entity::{Entity, EntityBase, living::LivingEntity},
    net::{bedrock::BedrockClient, java::JavaClient},
    server::Server,
};
use pumpkin_data::damage::DamageType;
use pumpkin_nbt::compound::NbtCompound;
use pumpkin_util::math::vector3::Vector3;

/// Keeps the saved data of a mob until its mod is back. Players do not see it.
pub struct MissingEntity {
    entity: Entity,
    data: Mutex<NbtCompound>,
}

impl MissingEntity {
    #[must_use]
    pub fn new(entity: Entity) -> Self {
        entity.no_physics.store(true, Ordering::Relaxed);
        Self {
            entity,
            data: Mutex::new(NbtCompound::new()),
        }
    }
}

impl EntityBase for MissingEntity {
    fn piston_push_reaction(&self) -> PistonBehavior {
        PistonBehavior::Ignore
    }

    fn write_custom_nbt(&self, nbt: &mut NbtCompound) {
        let data = self.data.lock().unwrap_or_else(PoisonError::into_inner);
        for (name, tag) in &data.child_tags {
            // Entities that ride on it are saved by themselves.
            if &**name != "Passengers" {
                nbt.put(name, tag.clone());
            }
        }
    }

    fn read_custom_nbt(&self, nbt: &NbtCompound) {
        *self.data.lock().unwrap_or_else(PoisonError::into_inner) = nbt.clone();
    }

    fn tick(&self, _caller: &dyn EntityBase, _server: &Server) {}

    fn init_data_tracker(&self) {}

    fn get_entity(&self) -> &Entity {
        &self.entity
    }

    fn get_living_entity(&self) -> Option<&LivingEntity> {
        None
    }

    fn cast_any(&self) -> &dyn std::any::Any {
        self
    }

    fn is_pushable(&self) -> bool {
        false
    }

    fn is_pushed_by_fluids(&self) -> bool {
        false
    }

    fn can_hit(&self) -> bool {
        false
    }

    fn ignore_explosion(
        &self,
        _explosion: &crate::world::Explosion<'_>,
        _world: &crate::world::World,
    ) -> bool {
        true
    }

    fn damage_with_context(
        &self,
        _caller: &dyn EntityBase,
        _amount: f32,
        _damage_type: DamageType,
        _position: Option<Vector3<f64>>,
        _source: Option<&dyn EntityBase>,
        _cause: Option<&dyn EntityBase>,
    ) -> bool {
        false
    }

    fn send_java_spawn_packets(&self, _client: &JavaClient, _send: &mut dyn FnMut(bytes::Bytes)) {}

    fn send_bedrock_spawn_packets(
        &self,
        _client: &BedrockClient,
        _send: &mut dyn FnMut(bytes::Bytes),
    ) {
    }
}

#[cfg(test)]
pub mod tests {
    use crate::entity::ai::goal::active_target::ActiveTargetGoal;
    use crate::entity::ai::goal::wander_around::WanderAroundGoal;
    use crate::entity::ai::goal::zombie_attack::ZombieAttackGoal;
    use crate::entity::ai::test_support::{load_pack, server};
    use crate::entity::shearable::shearing_loot;
    use crate::entity::r#type::{from_type, load_entity_from_nbt};
    use crate::entity::vehicle::minecart::{AbstractMinecart, MinecartType};
    use crate::item::items::boat::BoatItem;
    use crate::item::items::spawn_egg::entity_type_from_spawn_egg_stack;
    use crate::stores::moves::{Found, Goods, Holders, Spot, Step};
    use crate::test_support::TestWorld;
    use pumpkin_data::attributes::Attributes;
    use pumpkin_data::data_component_impl::EntityDataImpl;
    use pumpkin_data::data_component_impl::{IdOr, SoundEvent};
    use pumpkin_data::dimension::Dimension;
    use pumpkin_data::entity::EntityType;
    use pumpkin_data::item::Item;
    use pumpkin_data::item_stack::ItemStack;
    use pumpkin_data::mod_entities::{
        Code, Declaration, Goal, GoalKind, Part, can_be_example, publish,
    };
    use pumpkin_data::mod_stores::{Access, Holds, POWER, Store, Stores};
    use pumpkin_nbt::compound::NbtCompound;
    use pumpkin_util::math::vector3::Vector3;
    use uuid::Uuid;

    fn ram() -> Declaration {
        let hunt = Goal {
            kind: GoalKind::Hunt,
            priority: 1,
            speed: 1.0,
            range: 8.0,
            target: Some("minecraft:cow".to_owned()),
        };
        let wander = Goal {
            kind: GoalKind::Wander,
            ..hunt.clone()
        };
        Declaration {
            like: &EntityType::SHEEP,
            // Its own one stays when the one of the example is left out.
            without: vec!["wander_around".to_owned()],
            goals: vec![wander, hunt],
            ..declaration("caves:ram", false)
        }
    }

    fn declaration(name: &str, retired: bool) -> Declaration {
        Declaration {
            name: name.to_owned(),
            like: &EntityType::ZOMBIE,
            group: None,
            size: None,
            attributes: vec![(Attributes::MAX_HEALTH, 60.0)],
            fire_immune: None,
            experience: None,
            hurt_sound: None,
            death_sound: None,
            ambient_sound: None,
            without: vec!["zombie_attack".to_owned()],
            goals: Vec::new(),
            spawns: Vec::new(),
            stores: Stores::default(),
            code: Code::default(),
            parts: Vec::new(),
            retired,
            flag: None,
        }
    }

    /// The mobs of all tests, because they can only be added once.
    pub fn add_test_mobs() {
        static ADDED: std::sync::Once = std::sync::Once::new();
        ADDED.call_once(|| {
            let mut brute = declaration("caves:brute", false);
            let store = |name: &str, holds| Store {
                name: name.to_owned(),
                holds,
                only: Vec::new(),
                sides: [Access::default(); 6],
                by_hand: false,
            };
            let power = Holds::Amount {
                unit: POWER.to_owned(),
                capacity: 9,
            };
            let stores = vec![store("sack", Holds::Items(1)), store("power", power)];
            brute.stores = Stores::new(stores).unwrap();
            let mut golem = declaration("own:golem", false);
            golem.like = &EntityType::PIG;
            golem.code = Code {
                hooks: u32::MAX,
                every: 1,
            };
            let mut hydra = declaration("own:hydra", false);
            hydra.like = &EntityType::PIG;
            hydra.hurt_sound = Some(IdOr::Value(SoundEvent {
                sound_name: "own:hiss".to_owned(),
                range: Some(40.0),
            }));
            hydra.parts = vec![Part {
                name: "head".to_owned(),
                offset: Vector3::new(1.0, 1.5, 3.0),
                width: 1.0,
                height: 1.0,
                damage: 2.0,
            }];
            let gone = declaration("caves:gone", true);
            let mut mobs = vec![brute, gone, ram(), golem, hydra];
            mobs.extend(more());
            let bases = EntityType::ALL.iter().copied();
            mobs.extend(bases.filter(|base| can_be_example(base)).map(|like| {
                let name = format!("base:{}", like.resource_name);
                Declaration {
                    like,
                    attributes: Vec::new(),
                    without: Vec::new(),
                    ..declaration(&name, false)
                }
            }));
            publish(mobs).unwrap();
        });
    }

    fn from_spawner(
        kind: &'static EntityType,
        world: &std::sync::Arc<crate::world::World>,
    ) -> std::sync::Arc<dyn crate::entity::EntityBase> {
        use crate::block::entities::spawn_data::{SpawnData, load_spawner_entity};
        let mut data = SpawnData::from_entity_type(kind);
        data.entity.put_int("Mood", 4);
        let kind = data.entity_type().unwrap();
        load_spawner_entity(kind, Vector3::default(), &data.entity, world).unwrap()
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn mod_mobs_are_saved_and_kept_without_their_mod() {
        add_test_mobs();
        let world = TestWorld::new();
        let kind = EntityType::from_name("caves:brute").unwrap();
        let brute = from_type(kind, Vector3::default(), &world, Uuid::new_v4());
        let zombie = &EntityType::ZOMBIE;
        let zombie = from_type(zombie, Vector3::default(), &world, Uuid::new_v4());
        let attacks = |mob: &dyn crate::entity::EntityBase| {
            let mob = mob.get_mob().unwrap().get_mob_entity();
            mob.goals_selector.has::<ZombieAttackGoal>()
        };
        assert!(attacks(zombie.as_ref()) && !attacks(brute.as_ref()));
        let living = brute.get_living_entity().unwrap();
        assert!((living.get_max_health() - 60.0).abs() < f32::EPSILON);

        let mut holders = Holders::default();
        holders.add_entity(&world, &brute, None);
        let into = |goods, amount| Step {
            from: None,
            to: Some(Spot {
                holder: 0,
                store: None,
                slot: None,
            }),
            goods,
            amount,
            exact: false,
        };
        let power = Goods::Content {
            unit: POWER.to_owned(),
            content: POWER.to_owned(),
        };
        let stick = Goods::Item(ItemStack::new(1, &Item::STICK));
        let moved = holders.run(&[into(stick, 3), into(power, 20)], true);
        assert_eq!(moved, Some(vec![3, 9]));

        let mut saved = NbtCompound::new();
        brute.write_nbt(&mut saved);
        assert_eq!(saved.get_string("id"), Some("caves:brute"));
        items_place_them(&world);
        saved.put_int("Mood", 3);
        let load = |nbt: &NbtCompound| {
            let entity = load_entity_from_nbt(nbt, Vector3::default(), &world);
            entity.unwrap()
        };
        let loaded = load(&saved);
        assert_eq!(loaded.get_entity().entity_type, kind);
        let mut holders = Holders::default();
        holders.add_entity(&world, &loaded, None);
        let found = holders.read(0);
        assert!(matches!(&found[0].1, Found::Items(items) if items[0].item_count == 3));
        assert_eq!(found[1].1.amount().unwrap().amount, 9);

        // A spawner makes them with their data too.
        let spawned = from_spawner(kind, &world);
        assert_eq!(spawned.get_entity().entity_type, kind);

        saved.put_string("id", "caves:gone".to_owned());
        let mut again = NbtCompound::new();
        load(&saved).write_nbt(&mut again);
        assert_eq!(again.get_string("id"), Some("caves:gone"));
        assert_eq!(again.get_int("Mood"), Some(3));

        let folder = tempfile::tempdir().unwrap();
        let server = server(&folder).await.unwrap();
        let table = r#"{"type": "minecraft:shearing", "pools": [{"rolls": 1,
            "entries": [{"type": "minecraft:item", "name": "minecraft:diamond"}]}]}"#;
        load_pack(
            &server,
            &[(
                "caves/loot_table/shearing/ram.json",
                serde_json::from_str(table).unwrap(),
            )],
        )
        .unwrap();
        let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
        crate::stores::menu::tests::look_into_a_bag(&server, &world).unwrap();
        let ram = EntityType::from_name("caves:ram").unwrap();
        let ram = from_type(ram, Vector3::default(), &world, Uuid::new_v4());
        let selectors = ram.get_mob().unwrap().get_mob_entity();
        assert!(selectors.goals_selector.has::<WanderAroundGoal>());
        assert!(selectors.target_selector.has::<ActiveTargetGoal>());
        let tool = ItemStack::new(1, &Item::SHEARS);
        let loot = shearing_loot(ram.as_ref(), "minecraft:shearing/sheep/white", &tool);
        assert_eq!(loot.len(), 1);
        a_trial_spawner_makes_them(&server);
        assert_eq!(loot[0].item, &Item::DIAMOND);
        server.shutdown().await;
    }

    fn more() -> Vec<Declaration> {
        let vehicle = |name: &str, like| Declaration {
            like,
            attributes: Vec::new(),
            ..declaration(name, false)
        };
        vec![
            vehicle("caves:raft", &EntityType::OAK_BOAT),
            vehicle("caves:cart", &EntityType::CHEST_MINECART),
            Declaration {
                flag: Some("test:off"),
                ..declaration("caves:shy", false)
            },
        ]
    }

    fn items_place_them(world: &std::sync::Arc<crate::world::World>) {
        crate::stores::moves::tests::add_test_items();
        let stack = |name: &str| ItemStack::new(1, Item::from_registry_key(name).unwrap());
        let kind = |name: &str| EntityType::from_name(name).unwrap();

        let raft = stack("test:raft").item;
        assert_eq!(BoatItem::item_to_entity(raft), kind("caves:raft"));
        let new = |kind| from_type(kind, Vector3::default(), world, Uuid::new_v4());
        let placed = new(kind("caves:raft"));
        assert_eq!(placed.get_pick_result().unwrap().item, raft);

        let cart = stack("test:cart");
        let like = MinecartType::from_item(cart.item).unwrap();
        assert_eq!(like, MinecartType::Chest);
        let place = Vector3::default();
        let placed = AbstractMinecart::create(world.clone(), place, like, &cart, None);
        assert_eq!(placed.vehicle.entity.entity_type, kind("caves:cart"));
        assert!(placed.container_signal().is_some());
        assert_eq!(kind("caves:cart").placed_by(|_| true), Some(cart.item));

        // Without its flag it is only kept, like one whose mod is gone.
        assert!(new(kind("caves:shy")).get_mob().is_none());

        let mut egg = stack("test:brute_egg");
        let of_egg = entity_type_from_spawn_egg_stack;
        assert_eq!(of_egg(&egg), Some(kind("caves:brute")));
        // What the stack itself says goes first.
        let cow = ItemStack::new(1, &Item::COW_SPAWN_EGG);
        let data = cow.get_data_component::<EntityDataImpl>().unwrap();
        egg.set_data_component(data.clone());
        assert_eq!(of_egg(&egg), Some(&EntityType::COW));
    }

    fn a_trial_spawner_makes_them(server: &crate::server::Server) {
        use crate::block::entities::trial_spawner::TrialSpawnerBlockEntity;
        use pumpkin_data::Block;
        use pumpkin_data::trial_spawner::TrialSpawnerKey;
        use pumpkin_util::math::position::BlockPos;
        use pumpkin_world::chunk::ChunkData;
        use pumpkin_world::world::BlockFlags;

        let table = serde_json::json!({"pools": [{"rolls": 1, "entries": [
            {"type": "minecraft:item", "name": "test:bag"}
        ]}]});
        load_pack(server, &[("caves/loot_table/reward.json", table)]).unwrap();
        let world = &server.get_world_from_dimension(&Dimension::OVERWORLD);
        let place = BlockPos::new(8, 64, 8);
        let chunk = ChunkData::empty_sync(0, 0);
        let chunks = &world.level.loaded_chunks;
        chunks.insert(place.chunk_position(), chunk);
        let state = Block::TRIAL_SPAWNER.default_state.id;
        world.set_block_state(&place, state, BlockFlags::empty());
        let block = TrialSpawnerBlockEntity::from_key(place, &TrialSpawnerKey::MeleeZombie);
        let kind = EntityType::from_name("caves:brute").unwrap();
        block.set_entity_type(kind, None, world);
        let mut spawner = block.trial_spawner.lock().unwrap();
        // The place is random and can be in a wall, as in the game.
        let spawned = (0..200).find_map(|_| spawner.spawn_mob(world, place));
        let entities = world.entities.load();
        let mut all = entities.iter().map(|entity| entity.get_entity());
        assert!(spawned.is_some() && all.any(|entity| entity.entity_type == kind));

        spawner.eject_reward(world, place, Some("caves:reward"));
        let entities = world.entities.load();
        let mut items = entities
            .iter()
            .filter_map(|entity| entity.get_item_entity());
        assert!(
            items.any(|item| item.get_item_stack().lock().unwrap().item.registry_key == "test:bag")
        );
    }
}
