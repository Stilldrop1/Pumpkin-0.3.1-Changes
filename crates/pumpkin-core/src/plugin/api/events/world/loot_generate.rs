use pumpkin_data::item_stack::ItemStack;
use pumpkin_macros::{Event, cancellable};
use pumpkin_util::math::position::BlockPos;

/// An event that occurs when the loot of a container is generated, before it goes in.
///
/// If the event is cancelled, the container stays empty.
#[cancellable]
#[derive(Event, Clone)]
pub struct LootGenerateEvent {
    /// Loot table identifier. The loot is already made, so changing it does nothing.
    pub loot_table: String,

    /// What goes into the container.
    #[event(extension = "loot-details")]
    pub items: Vec<ItemStack>,

    /// The place of the container.
    #[event(extension = "loot-details")]
    pub position: Option<BlockPos>,

    /// The ID of the entity that opened or broke it. Hoppers have none.
    #[event(extension = "loot-details")]
    pub entity_id: Option<i32>,
}

impl LootGenerateEvent {
    #[must_use]
    pub const fn new(loot_table: String) -> Self {
        Self {
            loot_table,
            items: Vec::new(),
            position: None,
            entity_id: None,
            cancelled: false,
        }
    }
}
