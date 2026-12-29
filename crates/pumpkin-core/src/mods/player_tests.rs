//! What mods do when a player comes, dies or drops something, alone and next to a plugin.
use std::sync::{Arc, Mutex, OnceLock, PoisonError, Weak};

use pumpkin_data::dimension::Dimension;
use pumpkin_data::item::Item;
use pumpkin_data::item_stack::ItemStack;
use pumpkin_data::{Block, entity::EntityType};
use pumpkin_inventory::Inventory;
use pumpkin_nbt::compound::NbtCompound;
use pumpkin_protocol::java::server::play::SSetCreativeSlot;
use pumpkin_util::GameMode;
use pumpkin_util::math::{position::BlockPos, vector3::Vector3};
use pumpkin_util::text::TextComponent;
use pumpkin_world::chunk::ChunkData;
use pumpkin_world::world::BlockFlags;

use super::fields::{Input, Value};
use super::tests::NO_NEEDS;
use super::{Answer, ModPack, Mods, clients::ClientNeeds, commands::ModCommand, data};
use crate::block::blocks::chests::unpack_loot_table;
use crate::entity::ai::test_support::{java_sound_recipient, server_with_mods};
use crate::entity::player::Player;
use crate::plugin::api::events::player::player_drop_item::PlayerDropItemEvent;
use crate::plugin::api::events::world::loot_generate::LootGenerateEvent;
use crate::plugin::{BoxFuture, EventPriority, EventRwHandler};
use crate::server::Server;

type TestResult = Result<(), Box<dyn std::error::Error>>;
pub type Listener = fn(&Server, Vec<u8>, &dyn Fn(&[u8]) -> bool) -> (Answer, Vec<u8>);

const PLACE: BlockPos = BlockPos::new(8, 65, 8);

/// Answers one event with a function that may use the server.
pub struct Listening {
    event: &'static str,
    listener: Listener,
    server: OnceLock<Weak<Server>>,
    heard: Mutex<u32>,
}

impl Listening {
    pub fn new(event: &'static str, listener: Listener) -> Arc<Self> {
        Arc::new(Self {
            event,
            listener,
            server: OnceLock::new(),
            heard: Mutex::new(0),
        })
    }

    fn heard(&self) -> u32 {
        *self.heard.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Mods for Listening {
    fn data_packs(&self) -> Vec<ModPack> {
        Vec::new()
    }
    fn client_needs(&self) -> &ClientNeeds {
        &NO_NEEDS
    }
    fn connect(&self, server: Weak<Server>) {
        let _ = self.server.set(server);
    }
    fn tick(&self, _time: i64) {}
    fn commands(&self) -> Vec<ModCommand> {
        Vec::new()
    }
    fn run_command(&self, _name: &str, _data: &[u8]) -> Option<Vec<u8>> {
        None
    }
    fn run_hook(&self, _name: &str, _data: &[u8]) -> Option<Vec<u8>> {
        None
    }
    fn listens(&self, event: &str) -> bool {
        event == self.event
    }
    fn notify(&self, _event: &str, _data: &[u8]) {}
    fn ask(&self, _: &str, data: Vec<u8>, valid: &dyn Fn(&[u8]) -> bool) -> (Answer, Vec<u8>) {
        *self.heard.lock().unwrap_or_else(PoisonError::into_inner) += 1;
        let server = self.server.get().and_then(Weak::upgrade);
        (self.listener)(&server.expect("a server"), data, valid)
    }
}

/// The mana that the mod `kit` keeps with the only player.
pub fn mana(server: &Server, new: Option<u8>) -> Option<u8> {
    let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
    let id = world.players.load().first()?.gameprofile.id;
    let mut request = vec![3];
    Value::write(&"minecraft:overworld".to_owned(), &mut request);
    Value::write(&id, &mut request);
    Value::write(&"mana".to_owned(), &mut request);
    let operation = new.map_or(data::READ, |new| {
        request.extend([1, new]);
        data::WRITE
    });
    let answer = data::call(server, "kit", |_, _| Some(1), operation, &request);
    answer.expect("the data").get(5).copied()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_mod_welcomes_a_player() -> TestResult {
    let mods = Listening::new("pumpkin:player_join", |server, data, valid| {
        mana(server, Some(20));
        let mut end = Vec::new();
        Value::write(&TextComponent::text("Welcome!"), &mut end);
        // It is not cancelled.
        end.push(0);
        let mut changed = (0..data.len()).map(|start| [&data[..start], &end].concat());
        let changed = changed.find(|changed| valid(changed));
        (Answer::Usual, changed.expect("a place for the text"))
    });
    let folder = tempfile::tempdir()?;
    let server = server_with_mods(&folder, mods.clone()).await?;
    let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
    let (player, mut peer) = java_sound_recipient(&server, &world, "Coming")?;
    assert_eq!(mana(&server, None), None);
    world.announce_player_join(&player, &server).await;
    assert_eq!((mods.heard(), mana(&server, None)), (1, Some(20)));

    let text = b"Welcome!";
    let mut received = Vec::new();
    let reading = async {
        use tokio::io::AsyncReadExt;
        while !received.windows(text.len()).any(|part| part == text) {
            peer.read_buf(&mut received).await?;
        }
        Ok::<_, std::io::Error>(())
    };
    tokio::time::timeout(std::time::Duration::from_secs(10), reading).await??;
    server.shutdown().await;
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_mod_takes_half_of_its_mana_at_a_death() -> TestResult {
    let mods = Listening::new("pumpkin:player_respawn", |server, data, _| {
        let left = mana(server, None).map(|mana| mana / 2);
        mana(server, left);
        (Answer::Usual, data)
    });
    let folder = tempfile::tempdir()?;
    let server = server_with_mods(&folder, mods.clone()).await?;
    let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
    let (player, _peer) = java_sound_recipient(&server, &world, "Mage")?;
    mana(&server, Some(20));
    world.respawn_player(&player, false).await;
    assert_eq!((mods.heard(), mana(&server, None)), (1, Some(10)));
    server.shutdown().await;
    Ok(())
}

struct KeepDiamonds;

impl EventRwHandler<PlayerDropItemEvent> for KeepDiamonds {
    fn handle<'a>(
        &'a self,
        _: &'a Arc<Server>,
        event: &'a mut PlayerDropItemEvent,
    ) -> BoxFuture<'a, ()> {
        Box::pin(async move { event.cancelled = event.item_name.contains("diamond") })
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_refused_drop_stays_in_its_slot() -> TestResult {
    let mods = Listening::new("pumpkin:player_drop_item", |_, data, _| {
        let emerald = data.windows(7).any(|part| part == b"emerald");
        (if emerald { Answer::No } else { Answer::Usual }, data)
    });
    let folder = tempfile::tempdir()?;
    let server = server_with_mods(&folder, mods.clone()).await?;
    server
        .plugin_manager
        .register_blocking(Arc::new(KeepDiamonds), EventPriority::Normal, None);
    let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
    let chunk = ChunkData::empty_sync(0, 0);
    let chunks = &world.level.loaded_chunks;
    chunks.insert(PLACE.chunk_position(), chunk);
    let (player, _peer) = java_sound_recipient(&server, &world, "Holding")?;
    let place = Vector3::new(8.5, 65.0, 8.5);
    player.living_entity.entity.pos.store(place);
    let drop = |player: &Player, item, all| {
        let inventory = player.inventory();
        inventory.set_held_item(ItemStack::new(5, item));
        player.drop_held_item(all);
        let entities = world.entities.load();
        let kinds = entities.iter().map(|entity| entity.get_entity());
        let dropped = kinds.filter(|entity| entity.entity_type == &EntityType::ITEM);
        (inventory.held_item().item_count, dropped.count())
    };
    for all in [false, true] {
        assert_eq!(drop(&player, &Item::DIAMOND, all), (5, 0));
        assert_eq!(drop(&player, &Item::EMERALD, all), (5, 0));
    }
    assert_eq!(drop(&player, &Item::STICK, false), (4, 1));
    assert_eq!(drop(&player, &Item::STICK, true), (0, 2));
    server.shutdown().await;
    Ok(())
}

struct AddEmerald;

impl EventRwHandler<LootGenerateEvent> for AddEmerald {
    fn handle<'a>(
        &'a self,
        _: &'a Arc<Server>,
        event: &'a mut LootGenerateEvent,
    ) -> BoxFuture<'a, ()> {
        Box::pin(async move { event.items = vec![ItemStack::new(3, &Item::EMERALD)] })
    }
}

/// Plugins come first, so the mod sees what the plugin put in.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_plugin_and_a_mod_change_the_same_chest() -> TestResult {
    let mods = Listening::new("pumpkin:loot_generate", |_, data, _| {
        let mut input = Input(&data);
        let table = String::read(&mut input).expect("a table");
        let mut items = Vec::<ItemStack>::read(&mut input).expect("items");
        let counts: Vec<_> = items.iter().map(|item| item.item_count).collect();
        assert_eq!((items[0].item, &counts[..]), (&Item::EMERALD, &[3][..]));
        items.push(ItemStack::new(2, &Item::DIAMOND));
        let mut changed = Vec::new();
        Value::write(&table, &mut changed);
        Value::write(&items, &mut changed);
        changed.extend(input.0);
        (Answer::Usual, changed)
    });
    let folder = tempfile::tempdir()?;
    let server = server_with_mods(&folder, mods.clone()).await?;
    server
        .plugin_manager
        .register_blocking(Arc::new(AddEmerald), EventPriority::Normal, None);
    let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
    let chunk = ChunkData::empty_sync(0, 0);
    let chunks = &world.level.loaded_chunks;
    chunks.insert(PLACE.chunk_position(), chunk);
    for turn in 1..=2 {
        let state = Block::CHEST.default_state.id;
        world.set_block_state(&PLACE, Block::AIR.default_state.id, BlockFlags::NOTIFY_ALL);
        world.set_block_state(&PLACE, state, BlockFlags::NOTIFY_ALL);
        let mut data = NbtCompound::new();
        data.put_string("LootTable", "minecraft:chests/simple_dungeon".into());
        data.put_long("LootTableSeed", 123);
        assert_eq!(world.load_block_entity_nbt(PLACE, &data), Some(true));
        let chest = world.get_block_entity(&PLACE).ok_or("no chest")?;
        unpack_loot_table(&world, &chest, None);
        let chest = chest.get_inventory().ok_or("nothing in it")?;
        let count = |item: &Item| {
            let stacks = (0..chest.size()).map(|slot| chest.get_stack(slot));
            let own = stacks.filter(|stack| stack.get_item() == item);
            own.map(|stack| u32::from(stack.item_count)).sum::<u32>()
        };
        assert_eq!((count(&Item::EMERALD), count(&Item::DIAMOND)), (3, 2));
        assert_eq!(mods.heard(), turn);
    }
    server.shutdown().await;
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_mod_can_refuse_a_new_spawn_point() -> TestResult {
    let mods = Listening::new("pumpkin:player_spawn_change", |_, data, _| {
        (Answer::No, data)
    });
    for (mods, changes) in [(None, true), (Some(mods), false)] {
        let folder = tempfile::tempdir()?;
        let server = if let Some(mods) = &mods {
            server_with_mods(&folder, mods.clone()).await?
        } else {
            crate::entity::ai::test_support::server(&folder).await?
        };
        let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
        let (player, _peer) = java_sound_recipient(&server, &world, "Sleepy")?;
        let set = player.set_respawn_point(Dimension::OVERWORLD, PLACE, 0.0, 0.0, false);
        assert_eq!(set, changes);
        assert_eq!(mods.map_or(1, |mods| mods.heard()), 1);
        let is_set = {
            let point = player.respawn_point.lock();
            point.unwrap_or_else(PoisonError::into_inner).is_some()
        };
        assert_eq!(is_set, changes);
        server.shutdown().await;
    }
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn only_creative_players_can_make_items() -> TestResult {
    let folder = tempfile::tempdir()?;
    let server = crate::entity::ai::test_support::server(&folder).await?;
    let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
    let (player, _peer) = java_sound_recipient(&server, &world, "Maker")?;
    let client = player.client.java().ok_or("a Java client")?;
    let modes = [
        (GameMode::Survival, false),
        (GameMode::Adventure, false),
        (GameMode::Spectator, false),
        (GameMode::Creative, true),
    ];
    for (mode, allowed) in modes {
        player.gamemode.store(mode);
        let stack = ItemStack::new(64, &Item::DIAMOND_BLOCK);
        let packet = SSetCreativeSlot::new(36, stack.into());
        let answer = client.handle_set_creative_slot(&player, packet);
        assert_eq!(answer.is_ok(), allowed, "{mode:?}");
        let made = player.inventory().get_stack(0).item_count;
        assert_eq!(made, if allowed { 64 } else { 0 }, "{mode:?}");
        // Dropping one that was just made is the same.
        let stack = ItemStack::new(1, &Item::DIAMOND);
        let packet = SSetCreativeSlot::new(-1, stack.into());
        let answer = client.handle_set_creative_slot(&player, packet);
        assert_eq!(answer.is_ok(), allowed, "{mode:?}");
        assert_eq!(world.entities.load().len(), usize::from(allowed));
    }
    server.shutdown().await;
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_mod_decides_which_neighbors_are_told() -> TestResult {
    use super::questions::TELLING_NEIGHBORS;

    // The east is the last of the sides.
    const EAST: u8 = 1 << 5;
    let usual: Listener = |_, data, _| (Answer::Usual, data);
    let stops: Listener = |_, data, _| (Answer::No, data);
    let changes: Listener = |_, mut data, valid| {
        if let Some(sides) = data.last_mut() {
            *sides &= !EAST;
        }
        assert!(valid(&data));
        (Answer::Usual, data)
    };
    for (listener, [east, west]) in [
        (usual, [true, true]),
        (stops, [false, false]),
        (changes, [false, true]),
    ] {
        let mods = Listening::new(TELLING_NEIGHBORS, listener);
        let folder = tempfile::tempdir()?;
        let server = server_with_mods(&folder, mods.clone()).await?;
        let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
        let chunks = &world.level.loaded_chunks;
        chunks.insert(PLACE.chunk_position(), ChunkData::empty_sync(0, 0));
        // Lamps that do not know yet that there is power next to them.
        let sides = [PLACE.east(), PLACE.west()];
        for (place, block) in [
            (sides[0], &Block::REDSTONE_LAMP),
            (sides[1], &Block::REDSTONE_LAMP),
            (PLACE, &Block::REDSTONE_BLOCK),
        ] {
            world.set_block_state(&place, block.default_state.id, BlockFlags::FORCE_STATE);
        }
        let before = mods.heard();
        world.update_neighbors_at(&PLACE, &Block::REDSTONE_BLOCK, None);
        assert_eq!(mods.heard() - before, 1);
        let dark = Block::REDSTONE_LAMP.default_state.id;
        let lit = sides.map(|side| world.get_block_state_id(&side) != dark);
        assert_eq!(lit, [east, west]);
        server.shutdown().await;
    }
    Ok(())
}
