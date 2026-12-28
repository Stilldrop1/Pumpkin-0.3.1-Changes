//! Values that data packs give to entries of a registry, like the burn time of an item.
//!
//! Each map has a name and belongs to one registry. The values are what the packs wrote, so
//! whoever asks for one also decides what it can be.
use crate::BlockStateId;
use crate::tag::RegistryKey;
use arc_swap::ArcSwap;
use serde_json::Value;
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, LazyLock};

#[derive(Clone, Debug, PartialEq)]
pub struct DataMap {
    pub registry: RegistryKey,
    /// With its namespace.
    pub name: String,
    /// Clients with mods get it too.
    pub for_clients: bool,
    /// The number and the name of each entry that has a value.
    pub values: BTreeMap<u16, (String, Value)>,
}

/// Without packs, asking for a value costs no more than this.
static ANY: AtomicBool = AtomicBool::new(false);
static MAPS: LazyLock<ArcSwap<Vec<DataMap>>> = LazyLock::new(ArcSwap::default);

/// Uses these maps from now on, and no others.
pub fn replace(maps: Vec<DataMap>) {
    let any = !maps.is_empty();
    MAPS.store(Arc::new(maps));
    ANY.store(any, Ordering::Release);
}

/// Uses these maps too. They replace those with the same registry and name.
pub fn add(maps: Vec<DataMap>) {
    let any = !maps.is_empty();
    MAPS.rcu(|old| {
        let mut all = maps.clone();
        let other = |own: &&DataMap| {
            !maps
                .iter()
                .any(|map| map.registry == own.registry && map.name == own.name)
        };
        all.extend(old.iter().filter(other).cloned());
        all
    });
    ANY.fetch_or(any, Ordering::Release);
}

#[must_use]
pub fn all() -> Arc<Vec<DataMap>> {
    MAPS.load_full()
}

/// What a map says about the entry with this number.
#[inline]
#[must_use]
pub fn value(registry: RegistryKey, map: &str, entry: u16) -> Option<Value> {
    with(registry, map, |values| {
        values.get(&entry).map(|(_, value)| value.clone())
    })?
}

/// What a map says about a state of a block.
///
/// A value with `states` is a list of rules: each has the properties that the state needs in
/// `when`, and what holds then in `value`. The first one that fits counts, and `otherwise` if none
/// does. Any other value counts for all states.
#[must_use]
pub fn state_value(map: &str, state: BlockStateId) -> Option<Value> {
    let block = state.to_block();
    let mut value = value(RegistryKey::Block, map, block.id.as_u16())?;
    let Some(rules) = value.get_mut("states").map(Value::take) else {
        return Some(value);
    };
    let properties = block.properties(state).map(|all| all.to_props());
    let properties = properties.unwrap_or_default();
    let fits = |rule: &&Value| {
        let mut wanted = rule["when"].as_object().into_iter().flatten();
        wanted.all(|(key, wanted)| {
            let wanted = wanted
                .as_str()
                .map_or_else(|| wanted.to_string(), str::to_owned);
            let mut own = properties.iter();
            own.any(|own| own.key_str() == key.as_str() && own.value_str() == wanted.as_str())
        })
    };
    let rule = rules.as_array()?.iter().find(fits);
    match rule {
        Some(rule) => rule.get("value").cloned(),
        None => value.get("otherwise").cloned(),
    }
}

/// Looks at all values of a map, if there is one.
#[inline]
pub fn with<R>(
    registry: RegistryKey,
    map: &str,
    look: impl FnOnce(&BTreeMap<u16, (String, Value)>) -> R,
) -> Option<R> {
    if !ANY.load(Ordering::Acquire) {
        return None;
    }
    let maps = MAPS.load();
    let mut maps = maps.iter();
    let map = maps.find(|own| own.registry == registry && own.name == map)?;
    Some(look(&map.values))
}
