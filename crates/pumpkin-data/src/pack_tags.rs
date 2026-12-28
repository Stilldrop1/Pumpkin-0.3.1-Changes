//! What data packs change about the built-in tags, for every place that asks for a tag.
use crate::damage::DamageType;
use crate::tag::{RegistryKey, TAG_COUNT, Tag, get_latest_map};
use arc_swap::ArcSwap;
use std::borrow::Cow;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, LazyLock, Mutex, PoisonError};

/// A tag whose values are not the built-in ones.
pub struct ChangedTag {
    pub registry: RegistryKey,
    /// With its namespace.
    pub name: String,
    /// The names of all entries.
    pub values: Vec<String>,
    /// The numbers of the entries that have one.
    pub ids: Vec<u16>,
}

type Names = HashMap<RegistryKey, HashMap<&'static str, &'static Tag>>;

#[derive(Default)]
struct Changes {
    /// By the number of the built-in tag.
    numbered: Vec<Option<&'static Tag>>,
    named: Names,
}

/// Without packs, asking for a tag costs no more than this.
static CHANGED: AtomicBool = AtomicBool::new(false);
static CHANGES: LazyLock<ArcSwap<Changes>> = LazyLock::new(ArcSwap::default);
/// Changed tags live as long as the server, like the built-in ones. The same tag is only kept once
/// however often packs are loaded.
static KEPT: Mutex<Vec<(&'static str, &'static Tag)>> = Mutex::new(Vec::new());

/// Uses these tags from now on, and the built-in ones for the rest.
pub fn replace(tags: Vec<ChangedTag>) {
    let mut changes = Changes::default();
    let mut kept = KEPT.lock().unwrap_or_else(PoisonError::into_inner);
    for tag in tags {
        let built_in = get_latest_map(tag.registry).get(&tag.name);
        let number = built_in.map_or(u16::MAX, |tag| tag.2);
        let same = kept.iter().find(|(name, old)| {
            *name == tag.name && old.2 == number && old.0 == tag.values && old.1 == tag.ids
        });
        let (name, changed) = same.copied().unwrap_or_else(|| {
            let new = keep(tag.name, tag.values, tag.ids, number);
            kept.push(new);
            new
        });
        if number < TAG_COUNT {
            changes.numbered.resize(usize::from(TAG_COUNT), None);
            changes.numbered[usize::from(number)] = Some(changed);
        }
        let names = changes.named.entry(tag.registry).or_default();
        names.insert(name, changed);
    }
    let any = !changes.named.is_empty();
    CHANGES.store(Arc::new(changes));
    CHANGED.store(any, Ordering::Release);
}

fn keep(
    name: String,
    values: Vec<String>,
    ids: Vec<u16>,
    number: u16,
) -> (&'static str, &'static Tag) {
    let values = values
        .into_iter()
        .map(|value| &*Box::leak(value.into_boxed_str()));
    let tag: Tag = (
        Box::leak(values.collect::<Box<[&'static str]>>()),
        Box::leak(ids.into_boxed_slice()),
        number,
    );
    (Box::leak(name.into_boxed_str()), Box::leak(Box::new(tag)))
}

/// The tag as it is with the loaded data packs.
#[inline]
#[must_use]
pub fn current(tag: &'static Tag) -> &'static Tag {
    if CHANGED.load(Ordering::Acquire) {
        changed(tag.2).unwrap_or(tag)
    } else {
        tag
    }
}

/// Blocks that a feature names, one by one or with a tag.
#[derive(Clone, Copy)]
pub enum BlockList {
    Tag(&'static Tag),
    Ids(&'static [u16]),
}

impl BlockList {
    #[must_use]
    pub fn contains(&self, id: u16) -> bool {
        match self {
            Self::Tag(tag) => contains(tag, id),
            Self::Ids(ids) => ids.contains(&id),
        }
    }
}

/// Whether the tag holds this number.
#[inline]
#[must_use]
pub fn contains(tag: &Tag, id: u16) -> bool {
    let changed = CHANGED.load(Ordering::Acquire).then(|| changed(tag.2));
    changed.flatten().map_or(tag.1, |tag| tag.1).contains(&id)
}

fn changed(number: u16) -> Option<&'static Tag> {
    let changes = CHANGES.load();
    changes.numbered.get(usize::from(number)).copied()?
}

/// Finds a tag by its full name.
#[must_use]
pub fn find(registry: RegistryKey, name: &str) -> Option<&'static Tag> {
    if CHANGED.load(Ordering::Acquire) {
        let changes = CHANGES.load();
        let names = changes.named.get(&registry);
        if let Some(tag) = names.and_then(|names| names.get(name)) {
            return Some(tag);
        }
    }
    let built_in = get_latest_map(registry).get(name).copied();
    built_in.or_else(|| {
        (registry == RegistryKey::DamageType).then(|| crate::damage_kinds::find(name))?
    })
}

/// All tags of a registry, also those that only packs have.
#[must_use]
pub fn all(registry: RegistryKey) -> Vec<(&'static str, &'static Tag)> {
    let built_in = get_latest_map(registry);
    let mut tags: Vec<_> = built_in
        .entries()
        .map(|(name, tag)| (*name, current(tag)))
        .collect();
    let changes = CHANGES.load();
    let named = changes.named.get(&registry).into_iter().flatten();
    let new = named.filter(|(name, _)| !built_in.contains_key(name));
    tags.extend(new.map(|(name, tag)| (*name, *tag)));
    if registry == RegistryKey::DamageType {
        for (name, tag) in crate::damage_kinds::all() {
            if !tags.iter().any(|(other, _)| *other == name) {
                tags.push((name, tag));
            }
        }
    }
    tags
}

/// The numbers in each tag of a registry, without what only the server knows.
#[must_use]
pub fn for_clients(registry: RegistryKey) -> Vec<(&'static str, Cow<'static, [u16]>)> {
    let all = all(registry).into_iter();
    if registry != RegistryKey::DamageType {
        return all
            .map(|(name, tag)| (name, Cow::Borrowed(tag.1)))
            .collect();
    }
    let known = all.filter(|(name, _)| !crate::damage_kinds::all().any(|(own, _)| own == *name));
    let poison = u16::from(DamageType::POISON.id);
    let known = known.map(|(name, tag)| {
        let ids = tag.1.iter().copied().filter(|id| *id != poison);
        (name, ids.collect::<Cow<'static, [u16]>>())
    });
    known.collect()
}

#[cfg(test)]
mod tests {
    use super::{ChangedTag, KEPT, all, replace};
    use crate::tag::{self, RegistryKey, Taggable};
    use crate::{Block, item::Item};

    #[test]
    fn changed_tags_count_everywhere_until_the_next_load() {
        // Other tests do not ask for these.
        let bats = &tag::Block::MINECRAFT_BATS_SPAWNABLE_ON;
        let change = || {
            let tag = |name: &str, value: &Block| ChangedTag {
                registry: RegistryKey::Block,
                name: name.to_owned(),
                values: vec![value.name.to_owned()],
                ids: vec![value.id.as_u16()],
            };
            vec![
                tag("minecraft:bats_spawnable_on", &Block::SPONGE),
                tag("pack:soft", &Block::SPONGE),
            ]
        };
        assert!(Block::STONE.has_tag(bats) && !Block::SPONGE.has_tag(bats));
        assert_eq!(Block::SPONGE.is_tagged_with("#pack:soft"), None);
        let built_in = all(RegistryKey::Block).len();

        for _ in 0..2 {
            replace(change());
            assert!(!Block::STONE.has_tag(bats) && Block::SPONGE.has_tag(bats));
            assert!(Block::SPONGE.id.has_tag(*bats));
            assert_eq!(
                Block::SPONGE.is_tagged_with("bats_spawnable_on"),
                Some(true)
            );
            assert_eq!(Block::SPONGE.is_tagged_with("#pack:soft"), Some(true));
            assert_eq!(Block::get_tag_values("pack:soft"), Some(&["sponge"][..]));
            assert_eq!(Item::SPONGE.is_tagged_with("#pack:soft"), None);
            assert_eq!(all(RegistryKey::Block).len(), built_in + 1);
            assert_eq!(KEPT.lock().unwrap().len(), 2);
        }

        replace(Vec::new());
        assert!(Block::STONE.has_tag(bats) && !Block::SPONGE.has_tag(bats));
        assert_eq!(all(RegistryKey::Block).len(), built_in);
    }
}
