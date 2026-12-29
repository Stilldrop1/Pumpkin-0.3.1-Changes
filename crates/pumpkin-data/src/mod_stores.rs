//! What the things of mods can hold: items, and amounts of something, such as a fluid or power.
use crate::BlockDirection;
use crate::item::Item;
use crate::mod_fluids;
use crate::tag::Taggable;
use std::collections::BTreeSet;
use std::sync::LazyLock;

/// The unit of tanks. The content is the name of a fluid, and 1000 are a block or a bucket of it.
pub const FLUID: &str = "pumpkin:fluid";
/// The unit of batteries. Its only content is the unit itself.
pub const POWER: &str = "pumpkin:power";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Holds {
    /// Slots for items.
    Items(usize),
    /// Up to this much of one content at a time. Mods can make up units.
    Amount { unit: String, capacity: u64 },
}

/// What pipes and hoppers can do at a side.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Access {
    pub puts: bool,
    pub takes: bool,
}

#[derive(Clone, Debug)]
pub struct Store {
    pub name: String,
    pub holds: Holds,
    /// The names of what goes in, or `#` tags of items. Without any, everything does.
    pub only: Vec<String>,
    /// By the number of the side.
    pub sides: [Access; 6],
    /// Whether players fill and empty it with items such as buckets.
    pub by_hand: bool,
}

impl Store {
    #[must_use]
    pub fn takes_item(&self, item: &Item) -> bool {
        self.only.is_empty()
            || self.only.iter().any(|only| {
                only.strip_prefix('#').map_or_else(
                    || *only == item.key(),
                    |tag| item.is_tagged_with(tag).unwrap_or(false),
                )
            })
    }

    #[must_use]
    pub fn takes_content(&self, content: &str) -> bool {
        match &self.holds {
            Holds::Items(_) => false,
            Holds::Amount { unit, .. } if unit == POWER => content == POWER,
            Holds::Amount { .. } => {
                self.only.is_empty() || self.only.iter().any(|only| only == content)
            }
        }
    }
}

/// What a bucket has in it. An empty one has an empty name, and other items have none.
#[must_use]
pub fn bucket_content(item: &Item) -> Option<&'static str> {
    let mut all = BUCKETS.iter();
    let found = all.find_map(|(own, content)| (**own == *item).then_some(*content));
    found.or_else(|| mod_fluids::in_bucket(item).map(|fluid| fluid.name))
}

/// The bucket with this in it.
#[must_use]
pub fn bucket_of(content: &str) -> Option<&'static Item> {
    let mut all = BUCKETS.iter();
    let found = all.find_map(|(item, own)| (*own == content).then_some(*item));
    found.or_else(|| {
        let fluid = mod_fluids::by_name(content)?;
        mod_fluids::bucket_of(fluid.liquid_block_source?)
    })
}

/// Milk is no fluid of the game. The mods share this one, so that the milk of one mod fits into
/// the tanks of another.
const MILK: &str = "pumpkin:milk";

const BUCKETS: [(&Item, &str); 4] = [
    (&Item::BUCKET, ""),
    (&Item::WATER_BUCKET, "minecraft:water"),
    (&Item::LAVA_BUCKET, "minecraft:lava"),
    (&Item::MILK_BUCKET, MILK),
];

/// What buckets hold.
#[must_use]
pub fn bucket() -> &'static Stores {
    static BUCKET: LazyLock<Stores> = LazyLock::new(|| {
        let store = Store {
            name: "fluid".to_owned(),
            holds: Holds::Amount {
                unit: FLUID.to_owned(),
                capacity: 1000,
            },
            only: BUCKETS[1..]
                .iter()
                .map(|(_, content)| *content)
                .chain(mod_fluids::all().map(|fluid| fluid.name))
                .map(str::to_owned)
                .collect(),
            sides: [Access::default(); 6],
            by_hand: false,
        };
        Stores::new(vec![store]).unwrap_or_default()
    });
    &BUCKET
}

/// All stores of one kind of thing. The slots of the item stores follow each other.
#[derive(Clone, Debug, Default)]
pub struct Stores {
    list: Vec<Store>,
    /// The first slot of each store.
    first: Vec<usize>,
    slots: usize,
    faces: [Vec<usize>; 6],
}

impl Stores {
    /// Nothing comes back if two have the same name, one has no room, or there are more than 255
    /// slots.
    #[must_use]
    pub fn new(list: Vec<Store>) -> Option<Self> {
        let names: BTreeSet<_> = list.iter().map(|store| &store.name).collect();
        if names.len() != list.len() {
            return None;
        }
        let mut stores = Self::default();
        for store in &list {
            stores.first.push(stores.slots);
            let count = match store.holds {
                Holds::Items(0) | Holds::Amount { capacity: 0, .. } => return None,
                Holds::Items(count) => count,
                Holds::Amount { .. } => 0,
            };
            for (face, access) in stores.faces.iter_mut().zip(store.sides) {
                if access.puts || access.takes {
                    face.extend(stores.slots..stores.slots + count);
                }
            }
            stores.slots += count;
        }
        stores.list = list;
        (stores.slots <= 255).then_some(stores)
    }

    #[must_use]
    pub fn list(&self) -> &[Store] {
        &self.list
    }

    #[must_use]
    pub const fn slots(&self) -> usize {
        self.slots
    }

    /// The place of a store in the list.
    #[must_use]
    pub fn find(&self, name: &str) -> Option<usize> {
        self.list.iter().position(|store| store.name == name)
    }

    /// The slots of a store, by its place in the list.
    #[must_use]
    pub fn slots_of(&self, store: usize) -> std::ops::Range<usize> {
        let count = match self.list[store].holds {
            Holds::Items(count) => count,
            Holds::Amount { .. } => 0,
        };
        self.first[store]..self.first[store] + count
    }

    /// The store that has a slot.
    #[must_use]
    pub fn of_slot(&self, slot: usize) -> Option<&Store> {
        let mut places = 0..self.list.len();
        let place = places.find(|store| self.slots_of(*store).contains(&slot))?;
        Some(&self.list[place])
    }

    /// The slots that can be used at a side.
    #[must_use]
    pub fn of_face(&self, side: BlockDirection) -> &[usize] {
        &self.faces[side.to_index() as usize]
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn mods_share_their_milk() {
        use super::{bucket, bucket_content, bucket_of};
        use crate::item::Item;

        assert_eq!(bucket_content(&Item::MILK_BUCKET), Some("pumpkin:milk"));
        assert_eq!(bucket_of("pumpkin:milk"), Some(&Item::MILK_BUCKET));
        let holds = &bucket().list()[0];
        assert!(holds.only.iter().any(|name| name == "pumpkin:milk"));
    }
}
