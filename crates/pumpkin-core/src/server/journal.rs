//! Keeps what mods move between chunks and players whole if the server crashes.
//!
//! Chunks and players are saved at different times. After a crash, something that was moved from
//! one to the other could be in both or in none. So the end of a tick writes down how the places
//! look that were changed together. The next start brings those up to date that were saved before.
use crate::entity::player::Player;
use crate::entity::{EntityBase, NBTStorage, RemovalReason};
use crate::server::Server;
use crate::world::World;
use pumpkin_data::BlockStateId;
use pumpkin_nbt::compound::NbtCompound;
use pumpkin_nbt::nbt_compress::{read_gzip_compound_tag, write_gzip_compound_tag_to_bytes};
use pumpkin_nbt::tag::NbtTag;
use pumpkin_util::math::position::BlockPos;
use pumpkin_util::math::vector2::Vector2;
use pumpkin_world::block::BlockStateCodec;
use pumpkin_world::chunk::{ChunkData, ChunkEntityData};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs::{self, OpenOptions};
use std::io::{self, Cursor, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{SystemTime, UNIX_EPOCH};
use uuid::Uuid;

const FILE: &str = "pumpkin_moves.dat";
pub(crate) use pumpkin_world::chunk::format::{LAST, OWNER};
/// The file is written anew when it is larger than this and mostly old.
const LARGE: u64 = 16 << 20;

#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
enum Place {
    Block(String, (i32, i32, i32)),
    Player(Uuid),
    /// Something that lies, stands or walks around in a world.
    Entity(String, Uuid),
}

type Living = (Arc<World>, Arc<dyn EntityBase>);

#[derive(Default)]
struct State {
    entities: HashMap<Uuid, Living>,
    /// What came into the worlds in this tick.
    spawned: Vec<Living>,
    /// What players picked up since the last save, and since the one before.
    picked: [HashMap<Uuid, Vec<Living>>; 2],
    blocks: HashMap<(usize, BlockPos), Arc<World>>,
    players: HashMap<Uuid, Arc<Player>>,
    /// The chunks that entries were written for since all of them were saved.
    chunks: HashSet<(usize, Vector2<i32>)>,
    /// The newest entry of each place that may not be saved yet.
    open: BTreeMap<Place, (i64, NbtCompound)>,
    last: i64,
    size: u64,
    /// The size at which it is written anew.
    full: u64,
}

#[derive(Default)]
pub struct Journal(Mutex<State>);

impl Journal {
    fn go_on(&self, last: i64, open: &BTreeMap<Place, (i64, NbtCompound)>) {
        let mut state = self.state();
        state.last = last;
        state.open.clone_from(open);
    }

    fn state(&self) -> std::sync::MutexGuard<'_, State> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The block was changed together with other things in this tick.
    pub fn block(&self, world: &Arc<World>, position: BlockPos) {
        let key = (Arc::as_ptr(world) as usize, position);
        self.state().blocks.insert(key, world.clone());
    }

    /// The player was changed together with other things in this tick.
    pub fn player(&self, player: &Arc<Player>) {
        let id = player.gameprofile.id;
        self.state().players.insert(id, player.clone());
    }

    /// The entity was changed together with other things in this tick, or came or went with them.
    pub fn entity(&self, world: &Arc<World>, entity: &Arc<dyn EntityBase>) {
        let id = entity.get_entity().entity_uuid;
        let entry = (world.clone(), entity.clone());
        self.state().entities.insert(id, entry);
    }

    pub(crate) fn spawned(&self, world: &Arc<World>, entity: &Arc<dyn EntityBase>) {
        let entry = (world.clone(), entity.clone());
        self.state().spawned.push(entry);
    }

    /// What came into the world in this tick belongs to what mods changed.
    pub(crate) fn keep_spawned(&self, world: &Arc<World>) {
        let mut state = self.state();
        let spawned = std::mem::take(&mut state.spawned);
        for (place, entity) in spawned {
            if Arc::ptr_eq(&place, world) {
                let id = entity.get_entity().entity_uuid;
                state.entities.insert(id, (place, entity));
            } else {
                state.spawned.push((place, entity));
            }
        }
    }

    /// This only matters if a mod changes the player before the next save.
    pub(crate) fn picked(&self, player: &Player, world: &Arc<World>, entity: Arc<dyn EntityBase>) {
        let id = player.gameprofile.id;
        let mut state = self.state();
        let picked = state.picked[0].entry(id).or_default();
        picked.push((world.clone(), entity));
    }

    /// The number of the last entry.
    pub(crate) fn last(&self) -> i64 {
        self.state().last
    }

    /// The last entry that a chunk surely contains if its contents are read now for a save. Ask
    /// this before reading them, as mods go on in the meantime.
    pub(crate) fn contained(&self, world: &World, chunk: Vector2<i32>) -> Option<i64> {
        let state = self.state();
        let key = (std::ptr::from_ref(world) as usize, chunk);
        state.chunks.contains(&key).then_some(state.last)
    }

    /// Writes down what was changed in this tick.
    pub(crate) fn write(&self, server: &Server) {
        let mut state = self.state();
        let blocks = std::mem::take(&mut state.blocks);
        let players = std::mem::take(&mut state.players);
        let mut things = std::mem::take(&mut state.entities);
        state.spawned.clear();
        for id in players.keys() {
            for picked in &mut state.picked {
                let picked = picked.remove(id).unwrap_or_default();
                things.extend(picked.into_iter().map(|(world, entity)| {
                    let id = entity.get_entity().entity_uuid;
                    (id, (world, entity))
                }));
            }
        }
        let things: Vec<_> = things
            .into_iter()
            .filter_map(|(id, (world, entity))| {
                let name = world.dimension.minecraft_name.to_owned();
                let place = Place::Entity(name, id);
                let before = state.open.get(&place).map(|(_, nbt)| nbt);
                let nbt = entity_entry(entity.as_ref(), before)?;
                Some((place, nbt))
            })
            .collect();
        let mut entity_chunks: Vec<_> = things
            .iter()
            .flat_map(|(place, nbt)| {
                let world = match place {
                    Place::Entity(world, _) => world.as_str(),
                    _ => "",
                };
                entity_chunks(nbt).map(move |chunk| (world, chunk.x, chunk.y))
            })
            .collect();
        entity_chunks.sort_unstable();
        entity_chunks.dedup();
        let mut chunks: Vec<_> = blocks
            .iter()
            .map(|((world, position), _)| (*world, position.chunk_position()))
            .collect();
        chunks.sort_unstable_by_key(|(world, chunk)| (*world, chunk.x, chunk.y));
        chunks.dedup();
        // One chunk or player is always saved as a whole.
        if chunks.len() + players.len() + entity_chunks.len() < 2 {
            return;
        }
        let Some(folder) = folder(server) else {
            return;
        };
        let last = state.last.max(now()) + 1;
        state.last = last;
        let mut entries = things;
        for ((_, position), world) in &blocks {
            let Some(id) = world.get_block_state_id_if_loaded(position) else {
                continue;
            };
            let mut nbt = NbtCompound::new();
            nbt.put_compound("state", BlockStateCodec::state_to_nbt(id));
            if let Some(entity) = world.get_block_entity(position) {
                let mut saved = NbtCompound::new();
                entity.write_internal(&mut saved);
                nbt.put_compound("entity", saved);
            }
            let name = world.dimension.minecraft_name.to_owned();
            let place = (position.0.x, position.0.y, position.0.z);
            entries.push((Place::Block(name, place), nbt));
        }
        for (id, player) in &players {
            let mark = NbtTag::Long(last);
            player.get_entity().set_custom_data(OWNER, LAST, mark);
            let mut nbt = NbtCompound::new();
            NBTStorage::write_nbt(player.as_ref(), &mut nbt);
            entries.push((Place::Player(*id), nbt));
        }
        let entries: Vec<_> = entries
            .into_iter()
            .map(|(place, nbt)| (place, (last, nbt)))
            .collect();
        let file = folder.join(FILE);
        match append(&file, last, &entries) {
            Ok(size) => state.size += size,
            Err(error) => {
                tracing::error!("Could not write down what mods moved: {error}");
                return;
            }
        }
        state.open.extend(entries);
        if state.size > state.full.max(LARGE) {
            rewrite(&file, &mut state);
        }
        state.chunks.extend(chunks);
        drop(state);
        for ((_, position), world) in blocks {
            let chunk = position.chunk_position();
            world.level.read_chunk_sync(&chunk, |chunk| {
                chunk.dirty.store(true, Ordering::Relaxed);
            });
        }
    }

    /// Saves what the entries are about, and forgets the entries that are surely on the disk.
    pub(crate) async fn settle(&self, server: &Server) {
        let open: Vec<_> = {
            let mut state = self.state();
            let [new, old] = &mut state.picked;
            *old = std::mem::take(new);
            let open = state.open.iter();
            open.map(|(place, (number, nbt))| {
                let chunks: Vec<_> = match place {
                    Place::Entity(..) => entity_chunks(nbt).collect(),
                    _ => Vec::new(),
                };
                (place.clone(), *number, chunks)
            })
            .collect()
        };
        if open.is_empty() {
            return;
        }
        let mut chunks: BTreeMap<&str, Vec<Vector2<i32>>> = BTreeMap::new();
        for (place, _, around) in &open {
            let (world, around) = match place {
                Place::Block(world, (x, y, z)) => {
                    (world, vec![BlockPos::new(*x, *y, *z).chunk_position()])
                }
                Place::Entity(world, _) => (world, around.clone()),
                Place::Player(_) => continue,
            };
            let chunks = chunks.entry(world).or_default();
            for chunk in around {
                if !chunks.contains(&chunk) {
                    chunks.push(chunk);
                }
            }
        }
        let mut saved = Vec::new();
        for (name, chunks) in chunks {
            let Some(world) = find_world(server, name) else {
                continue;
            };
            match world.level.save_chunk_snapshot(&chunks).await {
                Ok(()) => saved.push(name),
                Err(error) => tracing::warn!("Keeping what mods moved in {name}: {error}"),
            }
        }
        let players = &server.player_data_storage;
        let done: Vec<_> = open
            .iter()
            .filter(|(place, number, around)| match place {
                Place::Block(world, _) => saved.contains(&world.as_str()),
                Place::Player(id) => players.contains_move(id, *number),
                Place::Entity(world, _) => {
                    saved.contains(&world.as_str()) && contain(server, world, around, *number)
                }
            })
            .collect();
        let mut state = self.state();
        for (place, number, _) in done {
            // It can have changed again since then.
            if state.open.get(place).is_some_and(|(now, _)| now == number) {
                state.open.remove(place);
            }
        }
        if state.open.is_empty() {
            state.chunks.clear();
        }
        if let Some(folder) = folder(server) {
            rewrite(&folder.join(FILE), &mut state);
        }
    }

    /// Brings places up to date that were not saved any more before the server stopped. This has
    /// to run before the first tick.
    pub(crate) async fn recover(&self, server: &Arc<Server>) {
        let Some(folder) = folder(server) else {
            return;
        };
        let (last, open) = match fs::read(folder.join(FILE)) {
            Ok(bytes) => read(&bytes),
            Err(error) if error.kind() == io::ErrorKind::NotFound => return,
            Err(error) => {
                tracing::error!("Could not read what mods moved: {error}");
                return;
            }
        };
        if open.is_empty() {
            self.state().last = last;
            return;
        }
        self.go_on(last, &open);
        let mut chunks: BTreeMap<(String, i32, i32), Vec<_>> = BTreeMap::new();
        let mut things: BTreeMap<(String, i32, i32), Vec<Thing>> = BTreeMap::new();
        let mut restored = 0;
        for (place, (number, nbt)) in open {
            match place {
                Place::Entity(world, id) => {
                    let now = chunk_of(&nbt, "now");
                    for chunk in entity_chunks(&nbt) {
                        let data = nbt.get_compound("entity").filter(|_| Some(chunk) == now);
                        let things = things.entry((world.clone(), chunk.x, chunk.y));
                        things.or_default().push((id, number, data.cloned()));
                    }
                }
                Place::Block(world, (x, y, z)) => {
                    let position = BlockPos::new(x, y, z);
                    let chunk = position.chunk_position();
                    let blocks = chunks.entry((world, chunk.x, chunk.y)).or_default();
                    blocks.push((position, number, nbt));
                }
                Place::Player(id) => {
                    restored += u32::from(server.player_data_storage.restore(&id, number, nbt));
                }
            }
        }
        for ((name, x, y), blocks) in chunks {
            let Some(world) = find_world(server, &name) else {
                tracing::warn!("Mods moved something in {name}, but there is no such world");
                continue;
            };
            let place = Vector2::new(x, y);
            let changed = world
                .level
                .try_get_or_fetch_chunk(place, |chunk| restore_blocks(chunk, &blocks));
            if let Some(count) = changed.await {
                restored += count;
            } else {
                tracing::error!("Could not restore the chunk {x} {y} in {name}");
            }
        }
        for ((name, x, y), things) in things {
            let Some(world) = find_world(server, &name) else {
                continue;
            };
            let chunk = world.level.load_entity_chunk(Vector2::new(x, y)).await;
            if let Some(chunk) = chunk {
                restored += restore_entities(&chunk, &things);
            } else {
                tracing::error!("Could not restore what was in the chunk {x} {y} in {name}");
            }
        }
        if restored > 0 {
            tracing::info!(
                "Restored {restored} places that mods changed before the server stopped"
            );
        }
        self.settle(server).await;
    }
}

/// An entity, the number of its entry, and its data if it is in this chunk.
type Thing = (Uuid, i64, Option<NbtCompound>);

/// How an entity looks now, and where it was saved before. There is nothing to write down for one
/// that came and went without a save.
fn entity_entry(entity: &dyn EntityBase, before: Option<&NbtCompound>) -> Option<NbtCompound> {
    let base = entity.get_entity();
    if base.has_vehicle() || base.removal_reason.load() == Some(RemovalReason::UnloadedToChunk) {
        return None;
    }
    let mut nbt = NbtCompound::new();
    let put = |nbt: &mut NbtCompound, name: &str, chunk: Vector2<i32>| {
        nbt.put(name, NbtTag::IntArray(vec![chunk.x, chunk.y]));
    };
    let old = base.saved_chunk.load();
    let old = old.or_else(|| before.and_then(|nbt| chunk_of(nbt, "now")));
    if let Some(old) = old {
        put(&mut nbt, "old", old);
    }
    if !base.is_removed() {
        put(&mut nbt, "now", base.chunk_pos.load());
        let mut saved = NbtCompound::new();
        entity.write_nbt(&mut saved);
        nbt.put_compound("entity", saved);
    } else if old.is_none() {
        return None;
    }
    Some(nbt)
}

fn chunk_of(nbt: &NbtCompound, name: &str) -> Option<Vector2<i32>> {
    match nbt.get(name) {
        Some(NbtTag::IntArray(place)) => Some(Vector2::new(*place.first()?, *place.get(1)?)),
        _ => None,
    }
}

/// The chunks that the entry of an entity is about.
fn entity_chunks(nbt: &NbtCompound) -> impl Iterator<Item = Vector2<i32>> {
    let now = chunk_of(nbt, "now");
    let old = chunk_of(nbt, "old").filter(|old| Some(*old) != now);
    now.into_iter().chain(old)
}

/// Whether the saved entities of these chunks are at least as new as the entry.
fn contain(server: &Server, world: &str, chunks: &[Vector2<i32>], number: i64) -> bool {
    find_world(server, world).is_some_and(|world| {
        chunks.iter().all(|chunk| {
            let saved = world.level.get_entity_chunk_sync(chunk);
            // One that is not loaded was saved when it was unloaded.
            saved.is_none_or(|chunk| chunk.last_move.load(Ordering::Relaxed) >= number)
        })
    })
}

/// Returns how many entities were older than their entry.
fn restore_entities(chunk: &ChunkEntityData, things: &[Thing]) -> u32 {
    let last = chunk.last_move.load(Ordering::Relaxed);
    let mut data = chunk.data.lock().unwrap_or_else(PoisonError::into_inner);
    let mut newest = last;
    let mut count = 0;
    for (id, number, now) in things {
        if *number <= last {
            continue;
        }
        data.retain(|saved| saved.get_uuid("UUID") != Some(*id));
        data.extend(now.clone());
        newest = newest.max(*number);
        count += 1;
    }
    drop(data);
    if count > 0 {
        chunk.last_move.store(newest, Ordering::Relaxed);
        chunk.dirty.store(true, Ordering::Relaxed);
    }
    count
}

fn find_world(server: &Server, name: &str) -> Option<Arc<World>> {
    let worlds = server.worlds.load();
    let world = worlds
        .iter()
        .find(|world| world.dimension.minecraft_name == name);
    world.cloned()
}

fn folder(server: &Server) -> Option<PathBuf> {
    let worlds = server.worlds.load();
    Some(worlds.first()?.level.level_folder.root_folder.clone())
}

/// A new file starts here, so its numbers are higher than those that chunks remember.
fn now() -> i64 {
    let time = SystemTime::now().duration_since(UNIX_EPOCH);
    time.map_or(0, |time| i64::try_from(time.as_millis()).unwrap_or(0))
}

/// The entry that a saved thing contains.
pub(crate) const fn last_of(custom_data: Option<&NbtTag>) -> i64 {
    match custom_data {
        Some(NbtTag::Long(last)) => *last,
        _ => 0,
    }
}

/// Returns how many blocks were older than their entry.
fn restore_blocks(chunk: &ChunkData, blocks: &[(BlockPos, i64, NbtCompound)]) -> u32 {
    let last = last_of(chunk.get_custom_data(OWNER, LAST).as_ref());
    let mut newest = last;
    let mut count = 0;
    for (position, number, nbt) in blocks {
        let state = nbt.get_compound("state");
        let state: Option<BlockStateId> = state.and_then(BlockStateCodec::state_from_nbt);
        let Some(state) = state.filter(|_| *number > last) else {
            continue;
        };
        let (_, inside) = position.chunk_and_chunk_relative_position();
        chunk.set_block_absolute_y(inside.x as usize, position.0.y, inside.z as usize, state);
        let entities = chunk.pending_block_entities.lock();
        let mut entities = entities.unwrap_or_else(PoisonError::into_inner);
        let old = entities.remove(position);
        if let Some(mut entity) = nbt.get_compound("entity").cloned() {
            // Data of plugins is not part of the entry.
            if let Some(data) = old.and_then(|old| old.get_compound("PumpkinCustomData").cloned()) {
                entity.put_compound("PumpkinCustomData", data);
            }
            entities.insert(*position, entity);
        }
        drop(entities);
        newest = newest.max(*number);
        count += 1;
    }
    if count > 0 {
        chunk.set_custom_data(OWNER, LAST, NbtTag::Long(newest));
        chunk.dirty.store(true, Ordering::Relaxed);
    }
    count
}

type Entry = (Place, (i64, NbtCompound));

/// One piece of the file. It has its length in front, and only counts if it is complete.
fn piece(last: i64, entries: &[Entry]) -> io::Result<Vec<u8>> {
    let list = entries.iter().map(|(place, (number, data))| {
        let mut nbt = NbtCompound::new();
        nbt.put_long("number", *number);
        nbt.put_compound("data", data.clone());
        match place {
            Place::Block(world, (x, y, z)) => {
                nbt.put_string("world", world.clone());
                nbt.put_int("x", *x);
                nbt.put_int("y", *y);
                nbt.put_int("z", *z);
            }
            Place::Player(id) => nbt.put_string("player", id.to_string()),
            Place::Entity(world, id) => {
                nbt.put_string("world", world.clone());
                nbt.put_uuid("thing", *id);
            }
        }
        NbtTag::Compound(nbt)
    });
    let mut nbt = NbtCompound::new();
    nbt.put("entries", NbtTag::List(list.collect()));
    nbt.put_long("last", last);
    let bytes = write_gzip_compound_tag_to_bytes(nbt).map_err(io::Error::other)?;
    let length = u32::try_from(bytes.len()).map_err(io::Error::other)?;
    let mut out = length.to_be_bytes().to_vec();
    out.extend(bytes);
    Ok(out)
}

fn append(file: &Path, last: i64, entries: &[Entry]) -> io::Result<u64> {
    let bytes = piece(last, entries)?;
    let mut file = OpenOptions::new().create(true).append(true).open(file)?;
    file.write_all(&bytes)?;
    Ok(bytes.len() as u64)
}

/// Writes a new file with only what is still needed.
fn rewrite(file: &Path, state: &mut State) {
    let entries: Vec<_> = state
        .open
        .iter()
        .map(|(place, entry)| (place.clone(), entry.clone()))
        .collect();
    let new = file.with_extension("tmp");
    let written = piece(state.last, &entries).and_then(|bytes| {
        fs::write(&new, &bytes)?;
        fs::rename(&new, file)?;
        Ok(bytes.len() as u64)
    });
    match written {
        Ok(size) => {
            state.size = if entries.is_empty() { 0 } else { size };
            state.full = size * 2;
        }
        Err(error) => tracing::error!("Could not write down what mods moved: {error}"),
    }
}

/// Reads up to the first piece that is not complete, which is where the server stopped.
fn read(mut bytes: &[u8]) -> (i64, BTreeMap<Place, (i64, NbtCompound)>) {
    let mut last = 0;
    let mut open = BTreeMap::new();
    while let Some((length, rest)) = bytes.split_first_chunk() {
        let Some((data, rest)) = rest.split_at_checked(u32::from_be_bytes(*length) as usize) else {
            break;
        };
        let Ok(nbt) = read_gzip_compound_tag(Cursor::new(data)) else {
            break;
        };
        bytes = rest;
        last = nbt.get_long("last").unwrap_or(last);
        let entries = nbt.get_list("entries").into_iter().flatten();
        open.extend(entries.filter_map(read_entry));
    }
    (last, open)
}

fn read_entry(tag: &NbtTag) -> Option<Entry> {
    let nbt = tag.extract_compound()?;
    let place = if let Some(id) = nbt.get_string("player") {
        Place::Player(Uuid::parse_str(id).ok()?)
    } else if let Some(id) = nbt.get_uuid("thing") {
        Place::Entity(nbt.get_string("world")?.to_owned(), id)
    } else {
        let place = (nbt.get_int("x")?, nbt.get_int("y")?, nbt.get_int("z")?);
        Place::Block(nbt.get_string("world")?.to_owned(), place)
    };
    let data = nbt.get_compound("data")?.clone();
    Some((place, (nbt.get_long("number")?, data)))
}

#[cfg(test)]
mod crash_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entity::Entity;
    use crate::entity::ai::test_support::{java_sound_recipient, server};
    use crate::entity::item::ItemEntity;
    use crate::test_support::TestServer;
    use pumpkin_data::Block;
    use pumpkin_data::dimension::Dimension;
    use pumpkin_data::entity::EntityType;
    use pumpkin_data::item::Item;
    use pumpkin_data::item_stack::ItemStack;
    use pumpkin_util::math::vector3::Vector3;
    use pumpkin_world::world::BlockFlags;

    /// The items in the saved chests, which are in two chunks.
    fn count(chunks: &[Arc<ChunkData>]) -> i32 {
        let mut count = 0;
        for chunk in chunks {
            for entity in chunk.pending_block_entities.lock().unwrap().values() {
                let items = entity.get_list("Items").into_iter().flatten();
                let items = items.filter_map(|item| item.extract_compound()?.get_int("count"));
                count += items.sum::<i32>();
            }
        }
        count
    }

    #[tokio::test]
    async fn nothing_is_lost_or_doubled_wherever_the_server_stops() {
        let server = TestServer::new();
        let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
        let places = [BlockPos::new(1, 64, 1), BlockPos::new(17, 64, 1)];
        let fresh = || {
            places.map(|place| {
                let chunk = place.chunk_position();
                ChunkData::empty_sync(chunk.x, chunk.y)
            })
        };
        for (place, chunk) in places.iter().zip(fresh()) {
            world
                .level
                .loaded_chunks
                .insert(place.chunk_position(), chunk);
            let chest = Block::CHEST.default_state.id;
            world.set_block_state(place, chest, BlockFlags::NOTIFY_ALL);
        }
        let chest = |place| {
            world
                .get_block_entity(place)
                .unwrap()
                .get_inventory()
                .unwrap()
        };
        let journal = Journal::default();
        let put = |counts: [u8; 2]| {
            for (place, count) in places.iter().zip(counts) {
                chest(place).set_stack(0, ItemStack::new(count, &Item::COAL));
                journal.block(&world, *place);
            }
            journal.write(&server);
        };
        put([9, 0]);
        let file = folder(&server).unwrap().join(FILE);
        let before = fs::read(&file).unwrap();
        put([4, 5]);
        let after = fs::read(&file).unwrap();

        // The server can stop at every byte of the second entry, with any of the chunks saved.
        for end in before.len()..=after.len() {
            let (last, open) = read(&after[..end]);
            for saved in 0..4 {
                let chunks = fresh();
                for (index, (place, chunk)) in places.iter().zip(&chunks).enumerate() {
                    // A chunk is only saved with a change after the entry is written.
                    if saved & (1 << index) != 0 && end == after.len() {
                        let (number, nbt) = &open[&key(&world, place)];
                        restore_blocks(chunk, &[(*place, *number, nbt.clone())]);
                    }
                }
                for (place, chunk) in places.iter().zip(&chunks) {
                    let (number, nbt) = &open[&key(&world, place)];
                    restore_blocks(chunk, &[(*place, *number, nbt.clone())]);
                    assert!(last_of(chunk.get_custom_data(OWNER, LAST).as_ref()) <= last);
                    // What was saved later stays.
                    assert_eq!(restore_blocks(chunk, &[(*place, *number, nbt.clone())]), 0);
                }
                assert_eq!(count(&chunks), 9);
            }
        }
        journal.settle(&server).await;
        assert!(read(&fs::read(&file).unwrap()).1.is_empty());
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_dropped_stack_is_never_lost_or_doubled() {
        let folder = tempfile::tempdir().unwrap();
        let server = server(&folder).await.unwrap();
        let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
        let (player, _peer) = java_sound_recipient(&server, &world, "Finder").unwrap();
        let journal = &server.journal;
        let place = BlockPos::new(1, 64, 1);
        let ground = Vector3::new(1.5, 64.0, 1.5);
        let entity = Entity::new(world.clone(), ground, &EntityType::ITEM);
        let stack = ItemEntity::new(entity, ItemStack::new(3, &Item::COAL));
        let stack: Arc<dyn EntityBase> = Arc::new(stack);
        let id = stack.get_entity().entity_uuid;
        let name = world.dimension.minecraft_name.to_owned();
        let key = Place::Entity(name, id);
        let entry = |key: &Place| journal.state().open.get(key).cloned();
        let chunk = |records: Vec<NbtCompound>| ChunkEntityData {
            x: 0,
            z: 0,
            data: Mutex::new(records),
            live: false.into(),
            dirty: false.into(),
            last_move: 0.into(),
        };
        let thing =
            |(number, nbt): (i64, NbtCompound)| [(id, number, nbt.get_compound("entity").cloned())];
        let count = |chunk: &ChunkEntityData| chunk.data.lock().unwrap().len();

        // A block of a mod breaks, and what it held lies on the ground.
        assert!(world.spawn_entity(stack.clone()));
        journal.spawned(&world, &stack);
        journal.block(&world, place);
        journal.keep_spawned(&world);
        journal.write(&server);
        let dropped = thing(entry(&key).unwrap());
        let ground = chunk(Vec::new());
        assert_eq!(restore_entities(&ground, &dropped), 1);
        assert_eq!(restore_entities(&ground, &dropped), 0);
        assert_eq!(count(&ground), 1);

        // It was saved there. Then a player takes it, and a mod changes the player.
        let saved = ground.data.lock().unwrap().clone();
        stack
            .get_entity()
            .saved_chunk
            .store(Some(Vector2::new(0, 0)));
        journal.picked(&player, &world, stack.clone());
        stack.get_entity().remove();
        journal.write(&server);
        assert!(entry(&key).unwrap().1.get_compound("entity").is_some());
        journal.player(&player);
        journal.write(&server);
        let gone = thing(entry(&key).unwrap());
        assert!(entry(&Place::Player(player.gameprofile.id)).is_some());
        let ground = chunk(saved.clone());
        assert_eq!(restore_entities(&ground, &gone), 1);
        assert_eq!(count(&ground), 0);
        // What was saved later stays.
        let later = chunk(saved);
        later.last_move.store(gone[0].1, Ordering::Relaxed);
        assert_eq!(restore_entities(&later, &gone), 0);
        assert_eq!(count(&later), 1);

        let file = super::folder(&server).unwrap().join(FILE);
        let open = read(&fs::read(file).unwrap()).1;
        assert!(open.contains_key(&key));
        server.shutdown().await;
    }

    #[tokio::test]
    async fn an_older_player_file_is_replaced_once() {
        let server = TestServer::new();
        let id = Uuid::new_v4();
        let data = |last: i64, level| {
            let mut own = NbtCompound::new();
            own.put_long(LAST, last);
            let mut custom = NbtCompound::new();
            custom.put_compound(OWNER, own);
            let mut data = NbtCompound::new();
            data.put_compound("data", custom);
            data.put_int("XpLevel", level);
            data
        };
        let storage = &server.player_data_storage;
        assert!(storage.restore(&id, 5, data(5, 1)));
        assert!(storage.contains_move(&id, 5));
        assert!(!storage.restore(&id, 5, data(5, 2)));
        assert!(storage.restore(&id, 6, data(6, 3)));
        let saved = storage.load_data(&id).unwrap().unwrap();
        assert_eq!(saved.get_int("XpLevel"), Some(3));
    }

    fn key(world: &World, place: &BlockPos) -> Place {
        let name = world.dimension.minecraft_name.to_owned();
        Place::Block(name, (place.0.x, place.0.y, place.0.z))
    }
}
