//! Data packs can change every tag that the game code asks for.
use pumpkin_data::pack_tags::{ChangedTag, contains, current, replace};
use pumpkin_data::tag::{RegistryKey, get_latest_map, get_tag_ids};

#[test]
fn a_new_entry_counts_in_every_tag_until_the_next_load() {
    let new = u16::MAX - 1;
    let registries = || RegistryKey::ALL.iter().copied();
    let tags = || {
        registries().flat_map(|registry| {
            let tags = get_latest_map(registry).entries();
            tags.map(move |(name, tag)| (registry, *name, *tag))
        })
    };
    let change = |(registry, name, tag): (_, &str, &pumpkin_data::tag::Tag)| ChangedTag {
        registry,
        name: name.to_owned(),
        values: vec!["pack:new".to_owned()],
        ids: tag.1.iter().copied().chain([new]).collect(),
    };
    assert!(tags().count() > 500);
    assert!(tags().all(|(_, _, tag)| !contains(tag, new)));

    replace(tags().map(change).collect());
    for (registry, name, tag) in tags() {
        assert!(contains(tag, new), "{name}");
        assert!(current(tag).1.contains(&new), "{name}");
        let named = get_tag_ids(registry, name);
        assert!(named.is_some_and(|ids| ids.contains(&new)), "{name}");
    }

    replace(Vec::new());
    assert!(tags().all(|(_, _, tag)| !contains(tag, new)));
}
