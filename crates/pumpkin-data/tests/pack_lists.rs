//! Lists of our own that data packs fill.
use pumpkin_data::block_rotation::Rotation;
use pumpkin_data::item::Item;
use pumpkin_data::item_stack::ItemStack;
use pumpkin_data::pack_tags::{ChangedTag, replace};
use pumpkin_data::tag::RegistryKey;
use pumpkin_data::{Block, BlockStateId};

/// One test, because all of a process share the lists.
#[test]
fn own_lists_count_until_the_next_load() {
    let furnace = &Block::FURNACE;
    let state = furnace.default_state.id;
    let turned =
        |block: &Block, state: BlockStateId| block.rotate(state, Rotation::Clockwise90).id != state;
    let fits = |item| ItemStack::new(1, item).fits_into_items();
    let blast = &Block::BLAST_FURNACE;
    let check = |listed: bool| {
        assert_eq!(turned(furnace, state), !listed);
        assert!(turned(blast, blast.default_state.id));
        assert_eq!(fits(&Item::DIAMOND), !listed);
        assert!(fits(&Item::STICK) && !fits(&Item::SHULKER_BOX));
    };
    let list = |registry, name: &str, value: &str, id| ChangedTag {
        registry,
        name: name.to_owned(),
        values: vec![value.to_owned()],
        ids: vec![id],
    };
    check(false);
    replace(vec![
        list(
            RegistryKey::Block,
            "pumpkin:keeps_facing",
            "minecraft:furnace",
            furnace.id.as_u16(),
        ),
        list(
            RegistryKey::Item,
            "pumpkin:stays_out_of_items",
            "minecraft:diamond",
            Item::DIAMOND.id,
        ),
    ]);
    check(true);
    replace(Vec::new());
    check(false);
}
