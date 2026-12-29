//! Lists of our own that data packs fill.
use pumpkin_core::enchantment::EnchantmentHelper;
use pumpkin_data::item::Item;
use pumpkin_data::item_stack::ItemStack;
use pumpkin_data::pack_tags::{ChangedTag, replace};
use pumpkin_data::tag::RegistryKey;

#[test]
fn packs_say_which_ammunition_is_never_used_up() {
    let bow = ItemStack::new(1, &Item::BOW);
    let used = |item| EnchantmentHelper::process_ammo_use(&bow, &ItemStack::new(1, item), 1);
    assert_eq!((used(&Item::ARROW), used(&Item::SPECTRAL_ARROW)), (1, 1));
    replace(vec![ChangedTag {
        registry: RegistryKey::Item,
        name: "pumpkin:never_used_up".to_owned(),
        values: vec!["minecraft:spectral_arrow".to_owned()],
        ids: vec![Item::SPECTRAL_ARROW.id],
    }]);
    assert_eq!((used(&Item::ARROW), used(&Item::SPECTRAL_ARROW)), (1, 0));
    // A reload without the list.
    replace(Vec::new());
    assert_eq!(used(&Item::SPECTRAL_ARROW), 1);
}
