//! Keeps what mods move between chunks and players whole if the server crashes.
//!
//! Chunks and players are saved at different times. After a crash, something that was moved from
//! one to the other could be in both or in none. So the end of a tick writes down how the places
//! look that were changed together. The next start brings those up to date that were saved before.
use crate::entity::player::Player;
use crate::entity::{EntityBase, NBTStorage};
use crate::server::Server;
use crate::world::World;
use pumpkin_data::BlockStateId;
use pumpkin_nbt::compound::NbtCompound;
use pumpkin_nbt::nbt_compress::{read_gzip_compound_tag, write_gzip_compound_tag_to_bytes};
use pumpkin_nbt::tag::NbtTag;
use pumpkin_util::math::position::BlockPos;
use pumpkin_util::math::vector2::Vector2;
use pumpkin_world::block::BlockStateCodec;
use pumpkin_world::chunk::ChunkData;
use std::collections::{BTreeMap, HashMap};
use std::fs::{self, OpenOptions};
use std::io::{self, Cursor, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{SystemTime, UNIX_EPOCH};
use uuid::Uuid;

const FILE: &str = "pumpkin_moves.dat";
/// Where a chunk and a player remember the last entry that they contain.
pub(crate) const OWNER: &str = "pumpkin";
pub(crate) const LAST: &str = "last_move";
/// The file is written anew when it is larger than this and mostly old.
const LARGE: u64 = 16 << 20;

#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
enum Place {
    Block(String, (i32, i32, i32)),
    Player(Uuid),
}

#[derive(Default)]
struct State {
    blocks: HashMap<(usize, BlockPos), Arc<World>>,
    players: HashMap<Uuid, Arc<Player>>,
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

    /// Writes down what was changed in this tick.
    pub(crate) fn write(&self, server: &Server) {
        let mut state = self.state();
        let blocks = std::mem::take(&mut state.blocks);
        let players = std::mem::take(&mut state.players);
        let mut chunks: Vec<_> = blocks
            .iter()
            .map(|((world, position), _)| (*world, position.chunk_position()))
            .collect();
        chunks.sort_unstable_by_key(|(world, chunk)| (*world, chunk.x, chunk.y));
        chunks.dedup();
        // One chunk or player is always saved as a whole.
        if chunks.len() + players.len() < 2 {
            return;
        }
        let Some(folder) = folder(server) else {
            return;
        };
        let last = state.last.max(now()) + 1;
        state.last = last;
        let mut entries = Vec::new();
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
        drop(state);
        for ((_, position), world) in blocks {
            let chunk = position.chunk_position();
            world.level.read_chunk_sync(&chunk, |chunk| {
                chunk.set_custom_data(OWNER, LAST, NbtTag::Long(last));
            });
        }
    }

    /// Saves what the entries are about, and forgets the entries that are surely on the disk.
    pub(crate) async fn settle(&self, server: &Server) {
        let open: Vec<_> = {
            let state = self.state();
            let open = state.open.iter();
            open.map(|(place, (number, _))| (place.clone(), *number))
                .collect()
        };
        if open.is_empty() {
            return;
        }
        let mut chunks: BTreeMap<&str, Vec<Vector2<i32>>> = BTreeMap::new();
        for (place, _) in &open {
            if let Place::Block(world, (x, y, z)) = place {
                let chunk = BlockPos::new(*x, *y, *z).chunk_position();
                let chunks = chunks.entry(world).or_default();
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
            .filter(|(place, number)| match place {
                Place::Block(world, _) => saved.contains(&world.as_str()),
                Place::Player(id) => players.contains_move(id, *number),
            })
            .collect();
        let mut state = self.state();
        for (place, number) in done {
            // It can have changed again since then.
            if state.open.get(place).is_some_and(|(now, _)| now == number) {
                state.open.remove(place);
            }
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
        let mut restored = 0;
        for (place, (number, nbt)) in open {
            match place {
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
        if restored > 0 {
            tracing::info!(
                "Restored {restored} places that mods changed before the server stopped"
            );
        }
        self.settle(server).await;
    }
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
    } else {
        let place = (nbt.get_int("x")?, nbt.get_int("y")?, nbt.get_int("z")?);
        Place::Block(nbt.get_string("world")?.to_owned(), place)
    };
    let data = nbt.get_compound("data")?.clone();
    Some((place, (nbt.get_long("number")?, data)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::TestServer;
    use pumpkin_data::Block;
    use pumpkin_data::dimension::Dimension;
    use pumpkin_data::item::Item;
    use pumpkin_data::item_stack::ItemStack;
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
