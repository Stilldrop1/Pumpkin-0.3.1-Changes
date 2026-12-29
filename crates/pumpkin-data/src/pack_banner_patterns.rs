//! Banner patterns from data packs, next to the generated vanilla list.
use crate::banner_pattern::BannerPattern;
use crate::data_component_impl::BannerPatternHolder;
use pumpkin_util::identifier::Identifier;
use std::sync::{Arc, LazyLock, PoisonError, RwLock};

#[derive(Debug, PartialEq, Eq, Hash)]
pub struct PackPattern {
    /// `namespace:path`.
    pub name: String,
    /// The number in the registry that clients get.
    pub id: u16,
    pub asset_id: Identifier,
    pub translation_key: String,
}

type Set = Arc<Vec<&'static PackPattern>>;
static PUBLISHED: LazyLock<RwLock<Set>> = LazyLock::new(RwLock::default);

/// Replaces the patterns that are not vanilla's.
pub fn publish(patterns: Vec<PackPattern>) {
    // Items keep references, and this only runs when a world is opened.
    let patterns = patterns.into_iter().map(|own| &*Box::leak(Box::new(own)));
    *PUBLISHED.write().unwrap_or_else(PoisonError::into_inner) = Arc::new(patterns.collect());
}

/// A pattern of vanilla or of a pack.
#[must_use]
pub fn by_name(name: &str) -> Option<BannerPatternHolder> {
    BannerPattern::from_name(name)
        .map(BannerPatternHolder::Reference)
        .or_else(|| {
            let set = PUBLISHED.read().unwrap_or_else(PoisonError::into_inner);
            let own = set.iter().copied().find(|own| own.name == name)?;
            Some(BannerPatternHolder::Pack(own))
        })
}

/// The number in the registry that clients get.
#[must_use]
pub fn number(name: &str) -> Option<u16> {
    match by_name(name)? {
        BannerPatternHolder::Reference(pattern) => u16::try_from(pattern.id()).ok(),
        BannerPatternHolder::Pack(own) => Some(own.id),
        BannerPatternHolder::Inline { .. } => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data_component_impl::{BannerPatternsImpl, DataComponentImpl};
    use pumpkin_nbt::{compound::NbtCompound, tag::NbtTag};

    #[test]
    fn a_pattern_of_a_pack_is_kept_on_a_banner() {
        publish(vec![PackPattern {
            name: "kit:gear".to_owned(),
            id: 43,
            asset_id: pumpkin_util::identifier::Identifier::parse("kit:gear").unwrap(),
            translation_key: "block.kit.gear".to_owned(),
        }]);
        let layer = |pattern: &str| {
            let mut layer = NbtCompound::new();
            layer.put_string("pattern", pattern.to_owned());
            layer.put_string("color", "red".to_owned());
            NbtTag::Compound(layer)
        };
        let saved = NbtTag::List(vec![layer("minecraft:cross"), layer("kit:gear")]);
        let read = BannerPatternsImpl::read_data(&saved).unwrap();
        assert_eq!(read.layers.len(), 2);
        assert_eq!(read.write_data(), saved);
        assert_eq!(number("kit:gear"), Some(43));
        assert!(by_name("kit:lost").is_none());
    }
}
