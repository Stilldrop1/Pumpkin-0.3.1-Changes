//! What the clients of players need to know about mods, and the check of it before they join.
//!
//! The server names its mods in the message `pumpkin:mods` and goes on. A client that can load mods
//! answers with its own list on the same channel, and it does so before it answers anything that
//! came later. So a client that does not know about mods is found without waiting for it.
use super::fields::Value;
use bytes::Bytes;
use pumpkin_data::Block;
use pumpkin_data::data_maps::DataMap;
use pumpkin_protocol::ModVersion;
use pumpkin_protocol::codec::var_int::VarInt;
use pumpkin_protocol::ser::NetworkWriteExt;
use pumpkin_util::text::TextComponent;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::time::{Duration, Instant};

pub const CHANNEL: &str = "pumpkin:mods";
const FORMAT: u32 = 1;
const MAX_MODS: usize = 1024;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClientMod {
    pub id: String,
    pub version: String,
    /// The checksum of the files for clients, if the client needs its half of the mod.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub files: Option<String>,
}

/// The settings of the mods that the client needs: pairs of a name and a value.
const SETTINGS: &str = "pumpkin:mod_settings";
/// One thing that a mod added: what it is, its name, its first number, the number of its first
/// state and its description.
const CONTENT: &str = "pumpkin:mod_content";

/// The numbers of all states of blocks from mods that a new block can take the place of.
const REPLACEABLE: &str = "pumpkin:replaceable_blocks";

/// Other default values of an item: its number and the components as text.
const ITEM_CHANGES: &str = "pumpkin:item_changes";

/// Data maps, in several messages.
///
/// An empty one comes first and means that the client forgets the old maps. Each of the others has
/// a registry, the name of a map, and pairs of an entry and its value as JSON. A big map takes
/// more than one.
pub const DATA_MAPS: &str = "pumpkin:data_maps";
/// What clients take in one message is a little more.
const MAX_MAP_BYTES: usize = 512 << 10;

/// The messages for `DATA_MAPS`. Without maps for clients there are none, unless there were some.
#[must_use]
pub fn data_map_messages(maps: &[DataMap], had_some: bool) -> Vec<Vec<u8>> {
    let maps: Vec<_> = maps.iter().filter(|map| map.for_clients).collect();
    if maps.is_empty() && !had_some {
        return Vec::new();
    }
    let mut messages = vec![Vec::new()];
    for map in maps {
        let mut part = Vec::new();
        let mut bytes = 0;
        for (entry, value) in map.values.values() {
            let value = value.to_string();
            let more = entry.len() + value.len();
            if bytes + more > MAX_MAP_BYTES && !part.is_empty() {
                messages.push(data_map_message(map, &std::mem::take(&mut part)));
                bytes = 0;
            }
            bytes += more;
            part.push((entry.clone(), value));
        }
        messages.push(data_map_message(map, &part));
    }
    messages
}

fn data_map_message(map: &DataMap, values: &Vec<(String, String)>) -> Vec<u8> {
    let mut message = Vec::new();
    Value::write(&map.registry.identifier_string().to_owned(), &mut message);
    Value::write(&map.name, &mut message);
    Value::write(values, &mut message);
    message
}

/// How long mods can take before a player joins.
pub const JOIN_TIME: Duration = Duration::from_secs(30);
const MAX_MESSAGES: u32 = 100;
const MAX_BYTES: usize = 256 << 10;

/// The names of channels, with a 0 between them. Many clients and proxies know this message.
pub const CHANNELS: &str = "minecraft:register";
/// The loaders for Java first agree on a version of their messages, and then on channels.
pub const COMMON_VERSION: &str = "c:version";
pub const COMMON_CHANNELS: &str = "c:register";
/// A list with only version 1.
pub const COMMON_VERSIONS: &[u8] = &[1, 1];

/// Whether version 1 is in this list.
#[must_use]
pub fn knows_common_version(mut answer: &[u8]) -> bool {
    let Ok(count) = VarInt::decode(&mut answer) else {
        return false;
    };
    let versions = (0..count.0.min(16)).map_while(|_| VarInt::decode(&mut answer).ok());
    versions.into_iter().any(|version| version.0 == 1)
}

/// What a client has to have.
#[derive(Clone, Debug, Default)]
pub struct ClientNeeds {
    /// Even without mods in the list, it has to understand things that mods added.
    pub content: bool,
    pub mods: Vec<ClientMod>,
    /// The channels that mods have, and whether they are used before a player joins.
    pub channels: BTreeMap<String, bool>,
    /// What a client is sent as soon as it showed its mods, with the channel of each.
    pub messages: Vec<(&'static str, Vec<u8>)>,
}

/// Counts the messages of a client for mods. Those above the limits are dropped.
#[derive(Default)]
pub struct MessageLimit {
    second: Option<Instant>,
    messages: u32,
    bytes: usize,
    warned: bool,
}

impl MessageLimit {
    /// Whether a message of this size is still allowed. The first one that is not is logged.
    pub fn allows(&mut self, player: &str, channel: &str, bytes: usize) -> bool {
        self.allows_at(Instant::now(), player, channel, bytes)
    }

    fn allows_at(&mut self, now: Instant, player: &str, channel: &str, bytes: usize) -> bool {
        let same = |start| now.saturating_duration_since(start) < Duration::from_secs(1);
        if !self.second.is_some_and(same) {
            *self = Self {
                second: Some(now),
                ..Self::default()
            };
        }
        self.messages = self.messages.saturating_add(1);
        self.bytes = self.bytes.saturating_add(bytes);
        let allowed = self.messages <= MAX_MESSAGES && self.bytes <= MAX_BYTES;
        if !allowed && !self.warned {
            self.warned = true;
            tracing::warn!("Dropping messages of {player} on {channel}, which are too many");
        }
        allowed
    }
}

/// What the mod said to an answer of the client before joining.
#[derive(Debug, PartialEq, Eq)]
pub enum JoinStep {
    Done,
    /// The client is sent this and has to answer again.
    More(Vec<u8>),
    Refused(String),
}

impl JoinStep {
    /// Nothing means that the mod failed, so nobody waits for it.
    #[must_use]
    pub fn read(reply: Option<Vec<u8>>) -> Self {
        let reply = reply.unwrap_or_default();
        match reply.split_first() {
            Some((0, message)) => Self::More(message.to_vec()),
            Some((_, reason)) => Self::Refused(String::from_utf8_lossy(reason).into_owned()),
            None => Self::Done,
        }
    }
}

#[derive(Serialize, Deserialize)]
struct List {
    format: u32,
    mods: Vec<ClientMod>,
}

impl ClientNeeds {
    #[must_use]
    pub const fn any(&self) -> bool {
        self.content || !self.mods.is_empty()
    }

    /// The message for [`CHANNELS`].
    #[must_use]
    pub fn channel_names(&self) -> Vec<u8> {
        let names: Vec<_> = self.channels.keys().map(String::as_str).collect();
        names.join("\0").into_bytes()
    }

    /// The message for [`COMMON_CHANNELS`]: its version, when the channels are used, and them.
    #[must_use]
    pub fn common_channels(&self) -> Vec<u8> {
        let mut message = Vec::new();
        let mut write = || {
            message.write_var_int(&VarInt(1))?;
            message.write_string("play")?;
            message.write_var_int(&VarInt(self.channels.len() as i32))?;
            let mut names = self.channels.keys();
            names.try_for_each(|name| message.write_string(name))
        };
        // Writing to memory does not fail.
        write().map_or_else(|_| Vec::new(), |()| message)
    }

    /// Adds a setting to what clients are sent.
    pub fn add_setting(&mut self, name: &str, value: &[u8]) {
        if !self
            .messages
            .iter()
            .any(|(channel, _)| *channel == SETTINGS)
        {
            self.messages.push((SETTINGS, Vec::new()));
        }
        for (channel, message) in &mut self.messages {
            if *channel == SETTINGS {
                Value::write(&name.to_owned(), message);
                Value::write(&Bytes::copy_from_slice(value), message);
            }
        }
    }

    /// Adds a block or item to what clients are sent.
    pub fn add_content(
        &mut self,
        kind: &str,
        name: &str,
        number: u16,
        state: u16,
        description: &[u8],
    ) {
        let mut message = Vec::new();
        Value::write(&kind.to_owned(), &mut message);
        Value::write(&name.to_owned(), &mut message);
        Value::write(&number, &mut message);
        Value::write(&state, &mut message);
        message.extend(description);
        self.messages.push((CONTENT, message));
        self.content = true;
    }

    /// Tells clients about other default values of an item. Without them they would show it wrongly,
    /// so they need to know mods.
    pub fn add_item_change(&mut self, item: u16, components: &str) {
        let mut message = Vec::new();
        Value::write(&(item, components.to_owned()), &mut message);
        self.messages.push((ITEM_CHANGES, message));
        self.content = true;
    }

    /// Tells clients which of these blocks a new block can take the place of, so that they do not
    /// have to wait for the server when a player builds there.
    pub fn add_replaceable<'a>(&mut self, blocks: impl Iterator<Item = &'a Block>) {
        let states = blocks.flat_map(|block| block.states.iter());
        let states: Vec<_> = states
            .filter(|state| state.replaceable())
            .map(|state| state.id.as_u16())
            .collect();
        if !states.is_empty() {
            let mut message = Vec::new();
            Value::write(&states, &mut message);
            self.messages.push((REPLACEABLE, message));
        }
    }

    /// For the server list.
    #[must_use]
    pub fn versions(&self) -> Vec<ModVersion> {
        let version = |needed: &ClientMod| ModVersion {
            id: needed.id.clone(),
            version: needed.version.clone(),
        };
        self.mods.iter().map(version).collect()
    }

    /// The message that asks a client for its mods.
    #[must_use]
    pub fn question(&self) -> Vec<u8> {
        let list = List {
            format: FORMAT,
            mods: self.mods.clone(),
        };
        serde_json::to_vec(&list).unwrap_or_default()
    }

    /// Checks the answer of a client, or that it gave none. Returns why it can not join.
    pub fn check(&self, answer: Option<&[u8]>) -> Result<(), TextComponent> {
        if !self.any() {
            return Ok(());
        }
        let read = |answer| {
            let list = serde_json::from_slice::<List>(answer).ok()?;
            (list.format == FORMAT && list.mods.len() <= MAX_MODS).then_some(list.mods)
        };
        let Some(own) = answer.and_then(read) else {
            let start = "This server needs a client that can load mods";
            return Err(TextComponent::text(
                self.mods.iter().fold(start.to_owned(), |text, needed| {
                    format!("{text}\n{} {}", needed.id, needed.version)
                }),
            ));
        };
        let problem = |needed: &ClientMod| {
            needed.files.as_ref()?;
            let found = own.iter().find(|own| own.id == needed.id);
            let problem = match found {
                None => "missing".to_owned(),
                Some(found) if found.version != needed.version => {
                    format!("you have {:.64}", found.version)
                }
                Some(found) if found.files != needed.files => "its files are different".to_owned(),
                Some(_) => return None,
            };
            Some(format!("{} {} ({problem})", needed.id, needed.version))
        };
        let problems: Vec<_> = self.mods.iter().filter_map(problem).collect();
        if problems.is_empty() {
            return Ok(());
        }
        let list = problems.join("\n");
        Err(TextComponent::text(format!(
            "Your mods do not fit this server\n{list}"
        )))
    }
}

#[cfg(test)]
pub mod tests {
    use super::{
        BTreeMap, ClientMod, ClientNeeds, Duration, Instant, JoinStep, List, MAX_BYTES,
        MAX_MESSAGES, MessageLimit, TextComponent, data_map_messages,
    };
    use crate::mods::fields::{Input, Value};
    use pumpkin_data::{Block, data_maps::DataMap, tag::RegistryKey};

    #[test]
    fn clients_hear_what_gives_way() {
        let mut needs = ClientNeeds::default();
        needs.add_replaceable(std::iter::once(&Block::STONE));
        assert!(needs.messages.is_empty());
        needs.add_replaceable([&Block::STONE, &Block::SHORT_GRASS].into_iter());
        let (channel, message) = &needs.messages[0];
        let states = Vec::<u16>::read(&mut Input(message));
        let grass = Block::SHORT_GRASS.default_state.id.as_u16();
        assert_eq!((*channel, states), (super::REPLACEABLE, Some(vec![grass])));
    }

    #[must_use]
    pub fn needs() -> ClientNeeds {
        let needed = |id: &str, files: Option<&str>| ClientMod {
            id: id.into(),
            version: "1.2.0".into(),
            files: files.map(str::to_owned),
        };
        ClientNeeds {
            content: true,
            channels: BTreeMap::from([("lamps:key".into(), true)]),
            messages: vec![("pumpkin:mod_settings", vec![1])],
            mods: vec![
                needed("lamps", Some("aa")),
                needed("gears", Some("bb")),
                needed("stones", None),
            ],
        }
    }

    #[test]
    fn the_missing_mods_are_named() {
        let needs = needs();
        let answer = |change: &dyn Fn(&mut Vec<ClientMod>)| {
            let mut list: List = serde_json::from_slice(&needs.question()).unwrap();
            list.mods.pop();
            change(&mut list.mods);
            let answer = serde_json::to_vec(&list).unwrap();
            let refused = needs.check(Some(&answer)).err();
            refused.map(TextComponent::get_text)
        };
        assert_eq!(answer(&|_| {}), None);
        let wrong = answer(&|mods| {
            mods.remove(0);
            mods[0].version = "1.0.0".into();
        });
        let wrong = wrong.unwrap();
        assert!(wrong.contains("lamps 1.2.0 (missing)"));
        assert!(wrong.contains("gears 1.2.0 (you have 1.0.0)"));
        assert!(!wrong.contains("stones"));
        let other = answer(&|mods| mods[0].files = Some("cc".into())).unwrap();
        assert!(other.contains("lamps 1.2.0 (its files are different)"));

        let none = needs.check(None).err().unwrap().get_text();
        assert!(none.contains("stones 1.2.0"));
        assert!(ClientNeeds::default().check(None).is_ok());
    }

    #[test]
    fn other_loaders_get_the_channels() {
        let mut needs = needs();
        needs.channels.insert("lamps:light".into(), false);
        assert_eq!(needs.channel_names(), b"lamps:key\0lamps:light");
        let message = needs.common_channels();
        assert_eq!(message, b"\x01\x04play\x02\x09lamps:key\x0blamps:light");
        assert!(super::knows_common_version(super::COMMON_VERSIONS));
        assert!(super::knows_common_version(&[2, 3, 1]));
        assert!(!super::knows_common_version(&[1, 2]));
        assert!(!super::knows_common_version(&[]));
    }

    #[test]
    fn data_maps_are_sent_in_parts() {
        let map = |name: &str, for_clients, size| DataMap {
            registry: RegistryKey::Item,
            name: name.into(),
            for_clients,
            values: (0..3)
                .map(|number| (number, (format!("item{number}"), "x".repeat(size).into())))
                .collect(),
        };
        let own = [map("kit:own", false, 1)];
        assert!(data_map_messages(&own, false).is_empty());
        assert_eq!(data_map_messages(&own, true), [Vec::<u8>::new()]);

        let maps = [map("kit:small", true, 1), map("kit:big", true, 300 << 10)];
        let messages = data_map_messages(&maps, false);
        assert!(messages[0].is_empty());
        let read = |message: &Vec<u8>| {
            let mut input = Input(message);
            let registry: String = Value::read(&mut input).unwrap();
            assert_eq!(registry, "item");
            let name: String = Value::read(&mut input).unwrap();
            let values: Vec<(String, String)> = Value::read(&mut input).unwrap();
            assert!(input.0.is_empty());
            (name, values.len())
        };
        let read: Vec<_> = messages[1..].iter().map(read).collect();
        let part = |name: &str, entries| (name.to_owned(), entries);
        let big = part("kit:big", 1);
        assert_eq!(read, [part("kit:small", 3), big.clone(), big.clone(), big]);
    }

    #[test]
    fn too_many_messages_are_dropped() {
        let now = Instant::now();
        let mut limit = MessageLimit::default();
        let mut allows = |now, bytes| limit.allows_at(now, "Steve", "lamps:key", bytes);
        for _ in 0..MAX_MESSAGES {
            assert!(allows(now, 10));
        }
        assert!(!allows(now, 10));
        let later = now + Duration::from_secs(1);
        assert!(allows(later, MAX_BYTES));
        assert!(!allows(later, 1));

        assert_eq!(JoinStep::read(None), JoinStep::Done);
        assert_eq!(JoinStep::read(Some(vec![0, 7])), JoinStep::More(vec![7]));
        let refused = JoinStep::read(Some(b"\x01no".to_vec()));
        assert_eq!(refused, JoinStep::Refused("no".into()));
    }
}
