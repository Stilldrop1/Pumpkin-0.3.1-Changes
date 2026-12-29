//! What the stores of a block, an entity or an item of a mod have in them.
pub mod moves;
mod worn;

use pumpkin_data::item_stack::ItemStack;
use pumpkin_data::mod_stores::{Holds, Stores};
use pumpkin_nbt::{compound::NbtCompound, tag::NbtTag};
use std::sync::{Mutex, MutexGuard, PoisonError, RwLock};

/// The content is empty if there is nothing.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Amount {
    pub content: String,
    pub amount: u64,
}

pub struct Contents {
    pub stores: &'static Stores,
    /// The slots of all item stores.
    pub items: RwLock<Vec<ItemStack>>,
    /// One for each store, also for those with items.
    amounts: Mutex<Vec<Amount>>,
    /// Saved things that the mod has no store or slot for now. They come back with it.
    rest: NbtCompound,
}

impl Contents {
    #[must_use]
    pub fn new(stores: &'static Stores) -> Self {
        Self::read(stores, &NbtCompound::new())
    }

    pub fn amounts(&self) -> MutexGuard<'_, Vec<Amount>> {
        self.amounts.lock().unwrap_or_else(PoisonError::into_inner)
    }

    #[must_use]
    pub fn read(stores: &'static Stores, nbt: &NbtCompound) -> Self {
        let mut items = vec![ItemStack::EMPTY.clone(); stores.slots()];
        let mut amounts = vec![Amount::default(); stores.list().len()];
        let mut rest = NbtCompound::new();
        for (name, tag) in &nbt.child_tags {
            let found = stores.find(name).zip(tag.extract_compound());
            let Some((store, saved)) = found else {
                rest.put(name, tag.clone());
                continue;
            };
            match (&stores.list()[store].holds, saved.get_list("items")) {
                (Holds::Items(_), Some(list)) => {
                    let slots = &mut items[stores.slots_of(store)];
                    let mut left = Vec::new();
                    for tag in list {
                        let entry = tag.extract_compound();
                        let place = entry.and_then(|entry| entry.get_int("slot"));
                        let slot =
                            place.and_then(|place| slots.get_mut(usize::try_from(place).ok()?));
                        let stack = entry.and_then(ItemStack::read_item_stack);
                        match slot.zip(stack) {
                            Some((slot, stack)) => *slot = stack,
                            None => left.push(tag.clone()),
                        }
                    }
                    if !left.is_empty() {
                        let mut saved = NbtCompound::new();
                        saved.put("items", NbtTag::List(left));
                        rest.put(name, NbtTag::Compound(saved));
                    }
                }
                (Holds::Amount { .. }, None) => {
                    amounts[store] = Amount {
                        content: saved.get_string("content").unwrap_or_default().to_owned(),
                        amount: saved.get_long("amount").unwrap_or(0).cast_unsigned(),
                    };
                }
                _ => rest.put(name, tag.clone()),
            }
        }
        Self {
            stores,
            items: RwLock::new(items),
            amounts: Mutex::new(amounts),
            rest,
        }
    }

    /// Stores with nothing in them are left out.
    #[must_use]
    pub fn write(&self) -> NbtCompound {
        let mut nbt = self.rest.clone();
        let items = self.items.read().unwrap_or_else(PoisonError::into_inner);
        let amounts = self.amounts();
        for (place, store) in self.stores.list().iter().enumerate() {
            let mut saved = NbtCompound::new();
            if let Holds::Items(_) = store.holds {
                let slots = items[self.stores.slots_of(place)].iter().enumerate();
                let mut list: Vec<_> = slots
                    .filter_map(|(slot, stack)| {
                        let mut entry = stack.to_nbt()?;
                        entry.put_int("slot", slot as i32);
                        Some(NbtTag::Compound(entry))
                    })
                    .collect();
                let more = self.rest.get_compound(&store.name);
                list.extend(
                    more.and_then(|more| more.get_list("items"))
                        .into_iter()
                        .flatten()
                        .cloned(),
                );
                if list.is_empty() {
                    continue;
                }
                saved.put("items", NbtTag::List(list));
            } else {
                let Amount { content, amount } = &amounts[place];
                if *amount == 0 {
                    continue;
                }
                saved.put_string("content", content.clone());
                saved.put_long("amount", amount.cast_signed());
            }
            nbt.put(&store.name, NbtTag::Compound(saved));
        }
        nbt
    }
}
