//! The names of blocks and items for arguments whose names Java clients complete themselves. Those
//! only know the vanilla ones, so the server does it as soon as mods add some.
use pumpkin_data::tag::RegistryKey;
use pumpkin_data::{Block, BlockId, item::Item, mod_blocks, mod_items, pack_tags};
use pumpkin_protocol::java::client::play::SuggestionProviders;

use crate::suggestion::suggestions::{Suggestions, SuggestionsBuilder};

fn full(name: &str) -> String {
    if name.contains(':') {
        name.to_owned()
    } else {
        format!("minecraft:{name}")
    }
}

pub fn suggest_blocks(mut builder: SuggestionsBuilder, tags: bool) -> Suggestions {
    if tags {
        let tags = pack_tags::all(RegistryKey::Block);
        builder = builder.filter_and_suggest_tags(tags.into_iter().map(|(name, _)| name));
    }
    let vanilla = (0..BlockId::COUNT)
        .filter_map(BlockId::new)
        .map(|id| Block::from_id(id).name);
    let names = vanilla.chain(mod_blocks::names()).map(full);
    builder.filter_and_suggest_iter(names).build()
}

pub fn suggest_items(mut builder: SuggestionsBuilder, tags: bool) -> Suggestions {
    if tags {
        let tags = pack_tags::all(RegistryKey::Item);
        builder = builder.filter_and_suggest_tags(tags.into_iter().map(|(name, _)| name));
    }
    let vanilla = (0..Item::COUNT)
        .filter_map(Item::from_id)
        .map(|item| item.registry_key);
    let names = vanilla.chain(mod_items::names()).map(full);
    builder.filter_and_suggest_iter(names).build()
}

pub fn block_provider() -> Option<SuggestionProviders> {
    let any = mod_blocks::names().next().is_some();
    any.then_some(SuggestionProviders::AskServer)
}

pub fn item_provider() -> Option<SuggestionProviders> {
    let any = mod_items::names().next().is_some();
    any.then_some(SuggestionProviders::AskServer)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::argument_types::{argument_type::ArgumentType, block::BlockArgumentType};
    use crate::source::DummySource;
    use pumpkin_data::mod_blocks::{Declaration, Rules};

    fn asks_server() -> bool {
        let provider =
            ArgumentType::<DummySource>::override_suggestion_providers(&BlockArgumentType);
        matches!(provider, Some(SuggestionProviders::AskServer))
    }

    fn names(typed: &str, tags: bool) -> Vec<String> {
        let list = suggest_blocks(SuggestionsBuilder::new(typed, 0), tags);
        let texts = list.suggestions.iter();
        texts.map(|one| one.text.cached_text().clone()).collect()
    }

    #[test]
    fn blocks_of_mods_are_completed() {
        assert!(!asks_server());
        let lamp = |name: &str, retired| Declaration {
            name: name.into(),
            like: &Block::STONE,
            inherits: false,
            properties: Vec::new(),
            hardness: None,
            blast_resistance: None,
            slipperiness: None,
            flammable: None,
            piston_behavior: None,
            rules: Rules::default(),
            stores: pumpkin_data::mod_stores::Stores::default(),
            fluid: None,
            random_ticks: false,
            item_id: 0,
            retired,
            states: Vec::new(),
        };
        let blocks = vec![lamp("lamps:lantern_lamp", false), lamp("lamps:gone", true)];
        assert_eq!(mod_blocks::publish(blocks), Ok(()));
        assert!(asks_server());
        assert_eq!(names("lamps:", true), ["lamps:lantern_lamp"]);
        assert_eq!(names("redstone_lam", false), ["minecraft:redstone_lamp"]);
        assert!(names("#wool", true).contains(&"#minecraft:wool".to_owned()));
        assert!(names("#wool", false).is_empty());
    }
}
