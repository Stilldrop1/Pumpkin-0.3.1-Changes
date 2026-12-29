//! Which block another one becomes when it ages, or when it gets or loses its wax.
//!
//! Packs can change this with the data maps `pumpkin:oxidizables` and `pumpkin:waxables` of
//! blocks. The value of a block is the name of the next one, or `null` for none.
use crate::tag::RegistryKey;
use crate::{Block, BlockId, block_transformer, data_maps};
use serde_json::Value;

const OXIDIZABLES: &str = "pumpkin:oxidizables";
const WAXABLES: &str = "pumpkin:waxables";
/// A pack can make blocks age in a circle, so the search for the first one has to end.
const MOST_STAGES: usize = 16;

type Pairs = fn(BlockId) -> Option<BlockId>;

fn after(map: &str, vanilla: Pairs, id: BlockId) -> Option<BlockId> {
    data_maps::value(RegistryKey::Block, map, id.as_u16()).map_or_else(
        || vanilla(id),
        |next| Block::from_name(next.as_str()?).map(|block| block.id),
    )
}

fn before(map: &str, vanilla: Pairs, id: BlockId) -> Option<BlockId> {
    let old = vanilla(id);
    let own = data_maps::with(RegistryKey::Block, map, |values| {
        let name = id.to_block().name;
        let becomes_this = |next: &Value| {
            let next = next.as_str().unwrap_or_default();
            next.strip_prefix("minecraft:").unwrap_or(next) == name
        };
        let mut all = values.iter();
        all.find(|(_, (_, next))| becomes_this(next))
            .and_then(|(from, _)| BlockId::from_number(*from))
            // The vanilla block before this one can have a new value.
            .or_else(|| old.filter(|from| !values.contains_key(&from.as_u16())))
    });
    own.unwrap_or(old)
}

#[must_use]
pub fn get_next_weathering(id: BlockId) -> Option<BlockId> {
    after(OXIDIZABLES, block_transformer::get_next_weathering, id)
}

#[must_use]
pub fn get_previous_weathering(id: BlockId) -> Option<BlockId> {
    before(OXIDIZABLES, block_transformer::get_previous_weathering, id)
}

#[must_use]
pub fn get_waxed(id: BlockId) -> Option<BlockId> {
    after(WAXABLES, block_transformer::get_waxed, id)
}

#[must_use]
pub fn get_unwaxed(id: BlockId) -> Option<BlockId> {
    before(WAXABLES, block_transformer::get_unwaxed, id)
}

/// The youngest block of the ones that age into this one, and how many steps that is ago.
/// Nothing for blocks that do not age.
#[must_use]
pub fn get_first_weathering(id: BlockId) -> Option<(BlockId, usize)> {
    let mut first = id;
    let mut steps = 0;
    while let Some(previous) = get_previous_weathering(first) {
        first = previous;
        steps += 1;
        if steps == MOST_STAGES {
            return None;
        }
    }
    (steps > 0 || get_next_weathering(id).is_some()).then_some((first, steps))
}
