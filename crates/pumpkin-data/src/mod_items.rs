//! Items declared by mods, next to the generated vanilla list.
//!
//! They get the numbers after vanilla's, once, before a world is opened. Items are saved by name.
use crate::attributes::Attributes;
use crate::data_component::DataComponent;
use crate::data_component_impl::{
    CustomDataImpl, DataComponentImpl, EnchantmentsImpl, EquipmentSlot, ItemNameImpl, Operation,
    read_data,
};
use crate::data_component_impl::{DamageImpl, MaxDamageImpl, MaxStackSizeImpl};
use crate::enchantment::Enchantment;
use crate::entity::EntityType;
use crate::item::Item;
use crate::item_stack::ItemStack;
use crate::mod_stores::Stores;
use crate::sound::Sound;
use crate::tag::Taggable;
use pumpkin_nbt::compound::NbtCompound;
use pumpkin_nbt::tag::NbtTag;
use std::collections::HashSet;
use std::sync::OnceLock;

pub struct Declaration {
    /// `mod:path`.
    pub name: String,
    /// The vanilla item that decides everything which is not said here.
    pub like: &'static Item,
    /// Written as in a saved item. `!name` takes one away.
    pub components: NbtCompound,
    pub rules: Rules,
    /// What a single one holds.
    pub stores: Stores,
    /// Its mod is gone. It is only kept, and clients see the example.
    pub retired: bool,
}

/// How an item shoots that is like a bow.
#[derive(Clone, Debug, PartialEq)]
pub struct Launcher {
    /// The names of what it shoots, or tags with a `#`.
    pub ammunition: Vec<String>,
    /// More of that, which only counts in the other hand.
    pub held_ammunition: Vec<String>,
    /// The ticks until it is drawn completely.
    pub draw_time: f32,
    /// The speed of a complete draw, in blocks per tick. A bow has 3.
    pub velocity: f32,
    /// How far shots stray. A bow has 1.
    pub spread: f32,
    /// What flies. Without it, that is an arrow like the ammunition.
    pub projectile: Option<&'static EntityType>,
    /// What it shoots in creative mode without ammunition.
    pub creative_ammunition: &'static Item,
}

impl Launcher {
    /// Whether it shoots this item. `held` says that it is in a hand.
    #[must_use]
    pub fn takes(&self, item: &Item, held: bool) -> bool {
        let fits = |name: &String| {
            name.strip_prefix('#').map_or_else(
                || *name == item.key(),
                |tag| item.is_tagged_with(tag).unwrap_or(false),
            )
        };
        self.ammunition.iter().any(fits) || (held && self.held_ammunition.iter().any(fits))
    }
}

/// Nothing if this item is no launcher of a mod.
#[must_use]
pub fn launcher(item: &Item) -> Option<&'static Launcher> {
    rules(item)?.launcher.as_ref()
}

/// A bonus for the one who wears or holds the item, which grows with a value in its data.
#[derive(Clone)]
pub struct Bonus {
    pub attribute: Attributes,
    pub operation: Operation,
    pub slot: &'static EquipmentSlot,
    /// A number in the custom data, or the store of the item whose content counts.
    pub per: String,
    /// The bonus for each one of the value.
    pub amount: f64,
    /// It does not get more than this.
    pub most: Option<f64>,
}

impl Bonus {
    #[must_use]
    pub fn of(&self, stack: &ItemStack) -> f64 {
        let bonus = value(stack, &self.per) * self.amount;
        self.most.map_or(bonus, |most| bonus.clamp(-most, most))
    }
}

/// A number in the custom data of the stack, or how much is in its store with this name. Without
/// both this is 0.
#[must_use]
pub fn value(stack: &ItemStack, name: &str) -> f64 {
    let Some(data) = stack.get_data_component::<CustomDataImpl>() else {
        return 0.0;
    };
    let stored = || {
        let stores = data.data.get_compound(IN_ITEM)?;
        stores.get_compound(name)?.get_numeric_double("amount")
    };
    let value = data.data.get_numeric_double(name).or_else(stored);
    value.filter(|value| value.is_finite()).unwrap_or(0.0)
}

/// Where the custom data of an item has what is in its stores.
pub const IN_ITEM: &str = "pumpkin:stores";

/// How an item flies when a player throws it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Throw {
    /// In blocks for each tick. A snowball has 1.5.
    pub speed: f32,
    /// What it falls faster in each tick. A snowball has 0.03.
    pub gravity: f64,
    /// The part of its speed that it keeps in each tick. A snowball has 0.99.
    pub drag: f64,
    pub damage: f32,
    /// The size of the explosion where it hits. TNT has 4.
    pub explosion: Option<f32>,
    pub sound: Sound,
}

/// How worn an item is comes from a value in its data. It stays when nothing is left.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Durability {
    /// A number in the custom data, or the store of the item whose content counts.
    pub per: String,
    /// The value of an item without wear.
    pub most: i32,
}

/// What the game asks about a mod item.
#[derive(Clone, Default)]
pub struct Rules {
    /// Which code of the mod runs for it. The game gives the bits their meaning.
    pub hooks: u32,
    /// How it shoots. Its example is the bow then.
    pub launcher: Option<Launcher>,
    /// Bonuses that depend on what is in the stack.
    pub bonuses: Vec<Bonus>,
    /// A click throws it.
    pub throw: Option<Throw>,
    /// How much more than usual mending repairs.
    pub mending: Option<f32>,
    pub durability: Option<Durability>,
    /// The bits of what it can do as a tool. Without this it can do what its example can.
    pub abilities: Option<u32>,
    /// Two damaged ones can not be crafted into one.
    pub no_combining: bool,
    /// The kind of entity that it places. How it does this is up to the example, such as a boat or a
    /// spawn egg.
    pub places: Option<String>,
    /// The feature flag that the world has to have for this. Without one it is always there.
    pub flag: Option<&'static str>,
    /// Grindstones do not take it.
    pub no_grindstone: bool,
    /// How many fit in a stack that has the component, if that is less than usual.
    pub stack_limits: Vec<(DataComponent, u8)>,
    /// Players can not throw it away. It still drops when they die.
    pub no_throwing: bool,
    /// How many ticks it lies on the ground before it is gone.
    pub lifetime: Option<i32>,
    /// Every stack has at least these levels, without showing them.
    pub enchantments: Vec<(&'static Enchantment, i32)>,
    /// Added to the levels of a stack that has them.
    pub enchantment_bonus: Vec<(&'static Enchantment, i32)>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// The items are already there.
    TooLate,
    TooMany,
    BadName(String),
    NameTwice(String),
    /// The item, and the component that is not known or makes no sense.
    BadComponent(String, String),
}

struct Table {
    items: Vec<Item>,
    /// What each item is like, for clients that can not have mods.
    examples: Vec<&'static Item>,
    retired: Vec<bool>,
    rules: Vec<Rules>,
    stores: Vec<Stores>,
}

static TABLE: OnceLock<Table> = OnceLock::new();

/// Adds the items. The first one gets the number [`Item::COUNT`]. This works once.
pub fn publish(items: Vec<Declaration>) -> Result<(), Refusal> {
    if TABLE.get().is_some() {
        return Err(Refusal::TooLate);
    }
    let table = build(items)?;
    TABLE.set(table).map_err(|_| Refusal::TooLate)
}

fn build(declarations: Vec<Declaration>) -> Result<Table, Refusal> {
    let mut names = HashSet::new();
    let mut table = Table {
        items: Vec::new(),
        examples: Vec::new(),
        retired: Vec::new(),
        rules: Vec::new(),
        stores: Vec::new(),
    };
    for declared in declarations {
        let name = declared.name.clone();
        let split = name.split_once(':');
        if !split.is_some_and(|(owner, path)| owner != "minecraft" && !path.is_empty()) {
            return Err(Refusal::BadName(name));
        }
        if !names.insert(name.clone()) {
            return Err(Refusal::NameTwice(name));
        }
        // The last number says that there is no item.
        let id = usize::from(Item::COUNT) + table.items.len();
        let id = u16::try_from(id).ok().filter(|id| *id != u16::MAX);
        table.examples.push(declared.like);
        table.retired.push(declared.retired);
        table.rules.push(declared.rules.clone());
        let components = components(&declared)?;
        table.stores.push(declared.stores);
        table.items.push(Item {
            id: id.ok_or(Refusal::TooMany)?,
            components,
            // These stay for as long as the server runs, like the vanilla items.
            registry_key: Box::leak(declared.name.into_boxed_str()),
            crafting_remainder: declared.like.crafting_remainder,
        });
    }
    Ok(table)
}

pub(crate) type Component = (DataComponent, &'static dyn DataComponentImpl);

fn components(declared: &Declaration) -> Result<&'static [Component], Refusal> {
    let mut components = declared.like.components.to_vec();
    let name = ItemNameImpl {
        name: format!("item.{}", declared.name.replace([':', '/'], ".")).into(),
    };
    components.retain(|(other, _)| *other != DataComponent::ItemName);
    components.push((DataComponent::ItemName, &*Box::leak(name.to_dyn())));
    if let Some(durability) = &declared.rules.durability {
        // A new one has none of the value.
        let most = durability.most.max(1);
        let most_worn = DamageImpl { damage: most - 1 };
        let max_damage = MaxDamageImpl { max_damage: most };
        let single = MaxStackSizeImpl { size: 1 };
        let own: [Component; 3] = [
            (DataComponent::Damage, &*Box::leak(most_worn.to_dyn())),
            (DataComponent::MaxDamage, &*Box::leak(max_damage.to_dyn())),
            (DataComponent::MaxStackSize, &*Box::leak(single.to_dyn())),
        ];
        components.retain(|(id, _)| own.iter().all(|(other, _)| other != id));
        components.extend(own);
    }
    change_components(&declared.name, &mut components, &declared.components)?;
    Ok(Box::leak(components.into_boxed_slice()))
}

/// Puts the values of a description over those that are there.
pub(crate) fn change_components(
    item: &str,
    components: &mut Vec<Component>,
    changes: &NbtCompound,
) -> Result<(), Refusal> {
    let mut set = |id, value: Option<&'static dyn DataComponentImpl>| {
        components.retain(|(other, _)| *other != id);
        components.extend(value.map(|value| (id, value)));
    };
    for (name, data) in &changes.child_tags {
        let bad = || Refusal::BadComponent(item.to_owned(), name.to_string());
        if let Some(name) = name.strip_prefix('!') {
            set(DataComponent::try_from_name(name).ok_or_else(bad)?, None);
        } else {
            let id = DataComponent::try_from_name(name).ok_or_else(bad)?;
            let value = read_data(id, data).ok_or_else(bad)?;
            set(id, Some(&*Box::leak(value)));
        }
    }
    Ok(())
}

/// The items of all mods.
#[must_use]
pub fn all() -> &'static [Item] {
    TABLE.get().map_or(&[], |table| &table.items)
}

pub(crate) fn by_id(id: u16) -> Option<&'static Item> {
    all().get(usize::from(id.checked_sub(Item::COUNT)?))
}

/// The names of those whose mod is still there and whose flag is on.
pub fn names() -> impl Iterator<Item = &'static str> {
    let table = TABLE.get().into_iter();
    let all = table.flat_map(|table| table.items.iter().zip(&table.retired));
    all.filter_map(|(entry, retired)| {
        (!retired && entry.is_enabled()).then_some(entry.registry_key)
    })
}

pub(crate) fn by_name(name: &str) -> Option<&'static Item> {
    // Vanilla names are never looked for here.
    name.contains(':')
        .then(|| all().iter().find(|item| item.registry_key == name))?
}

/// What an item holds: something that a mod declared, or a bucket of a fluid.
#[must_use]
pub fn stores(item: &Item) -> Option<&'static Stores> {
    if crate::mod_stores::bucket_content(item).is_some() {
        return Some(crate::mod_stores::bucket());
    }
    let index = usize::from(item.id.checked_sub(Item::COUNT)?);
    let stores = TABLE.get()?.stores.get(index)?;
    (!stores.list().is_empty()).then_some(stores)
}

/// Nothing if this is not a mod item.
#[must_use]
pub fn rules(item: &Item) -> Option<&'static Rules> {
    let index = usize::from(item.id.checked_sub(Item::COUNT)?);
    TABLE.get()?.rules.get(index)
}

/// Changes a number that [`value`] reads. An empty store stays empty, as nobody knows of what.
fn set_value(stack: &mut ItemStack, name: &str, value: i32) {
    let data = stack.get_data_component::<CustomDataImpl>();
    let mut data = data.map_or_else(NbtCompound::new, |data| data.data.clone());
    let is_store = stores(stack.item).is_some_and(|stores| {
        let mut all = stores.list().iter();
        all.any(|store| store.name == name)
    });
    if is_store {
        let Some(NbtTag::Compound(all)) = data.child_tags.get_mut(IN_ITEM) else {
            return;
        };
        if value == 0 {
            all.child_tags.remove(name);
        } else if let Some(NbtTag::Compound(store)) = all.child_tags.get_mut(name) {
            store.put_long("amount", i64::from(value));
        }
        if all.child_tags.is_empty() {
            data.child_tags.remove(IN_ITEM);
        }
    } else {
        data.put_int(name, value);
    }
    let custom_data = DataComponent::CustomData;
    stack.patch.retain(|(id, _)| *id != custom_data);
    if !data.child_tags.is_empty() {
        stack.set_data_component(CustomDataImpl::new(data));
    }
}

impl ItemStack {
    fn durability(&self) -> Option<&'static Durability> {
        rules(self.item)?.durability.as_ref()
    }

    /// Lets the wear follow the value that it depends on, after that changed.
    pub fn settle_durability(&mut self) {
        if let Some(durability) = self.durability() {
            let most = durability.most.max(1);
            let left = value(self, &durability.per).clamp(0.0, f64::from(most)) as i32;
            self.write_damage((most - left).min(most - 1));
        }
    }

    /// Changes the value that the wear comes from. Nothing happens for other items.
    pub(crate) fn wear_value(&mut self, damage: i32) -> bool {
        let Some(durability) = self.durability() else {
            return false;
        };
        let most = durability.most.max(1);
        set_value(self, &durability.per, (most - damage).clamp(0, most));
        self.settle_durability();
        true
    }
}

impl Rules {
    /// The lowest limit that holds for the stack.
    pub(crate) fn stack_limit(&self, stack: &ItemStack) -> Option<u8> {
        let holds = |(component, _): &&(DataComponent, u8)| stack.has_data_component(*component);
        let limits = self.stack_limits.iter().filter(holds);
        limits.map(|(_, limit)| (*limit).max(1)).min()
    }

    pub(crate) fn enchantments_of(&self, own: Option<&EnchantmentsImpl>) -> EnchantmentsImpl {
        let mut levels = own.map_or_else(Vec::new, |own| own.enchantment.to_vec());
        for (enchantment, least) in &self.enchantments {
            let known = levels.iter_mut().find(|(other, _)| other == enchantment);
            match known {
                Some((_, level)) => *level = (*level).max(*least),
                None => levels.push((enchantment, *least)),
            }
        }
        for (enchantment, more) in &self.enchantment_bonus {
            for (other, level) in &mut levels {
                if other == enchantment {
                    *level += more;
                }
            }
        }
        EnchantmentsImpl {
            enchantment: levels.into(),
        }
    }
}

/// The kind of entity that a mod item places instead of the one of its example.
#[must_use]
pub fn places(item: &Item) -> Option<&'static EntityType> {
    EntityType::from_name(rules(item)?.places.as_ref()?)
}

impl EntityType {
    /// The item of a mod that places this kind of a mod.
    #[must_use]
    pub fn placed_by(&self, example: impl Fn(&Item) -> bool) -> Option<&'static Item> {
        if self.example_id() == self.id {
            return None;
        }
        let table = TABLE.get()?;
        let mut all = table.items.iter().zip(&table.examples);
        let found = all.find(|(item, like)| example(like) && places(item) == Some(self));
        found.map(|(item, _)| item)
    }
}

/// The vanilla item that a mod item is like.
#[must_use]
pub fn example(id: u16) -> Option<&'static Item> {
    let index = usize::from(id.checked_sub(Item::COUNT)?);
    TABLE.get()?.examples.get(index).copied()
}

impl Item {
    /// The number that Java clients are sent.
    #[must_use]
    pub fn network_id(&self) -> u16 {
        let retired = || {
            let index = usize::from(self.id.checked_sub(Self::COUNT)?);
            let table = TABLE.get()?;
            table.retired.get(index)?.then(|| table.examples[index].id)
        };
        retired().unwrap_or(self.id)
    }

    /// The full name, such as `minecraft:stone` or `mod:path`.
    #[must_use]
    pub fn key(&self) -> String {
        if self.registry_key.contains(':') {
            self.registry_key.to_owned()
        } else {
            format!("minecraft:{}", self.registry_key)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data_component_impl::MaxStackSizeImpl;

    fn wrench(name: &str, component: &str) -> Declaration {
        let mut components = NbtCompound::new();
        components.put_int(component, 7);
        components.put_int("!minecraft:rarity", 0);
        Declaration {
            name: name.into(),
            like: &Item::STICK,
            components,
            rules: Rules {
                enchantments: vec![(&Enchantment::EFFICIENCY, 2)],
                enchantment_bonus: vec![(&Enchantment::EFFICIENCY, 1)],
                stack_limits: vec![(DataComponent::CustomName, 2)],
                ..Rules::default()
            },
            stores: Stores::default(),
            retired: name == "tools:other",
        }
    }

    #[test]
    fn a_mod_item_is_saved_by_name() {
        let size = "minecraft:max_stack_size";
        let refused = |names: [&str; 2], component| {
            let items = names.map(|name| wrench(name, component));
            build(items.into()).err().unwrap()
        };
        let name = || "tools:wrench".to_owned();
        assert_eq!(
            refused(["tools:wrench"; 2], size),
            Refusal::NameTwice(name())
        );
        assert_eq!(
            refused(["tools:wrench", "wrench"], size),
            Refusal::BadName("wrench".into())
        );
        assert_eq!(
            refused(["tools:wrench"; 2], "minecraft:nothing"),
            Refusal::BadComponent(name(), "minecraft:nothing".into())
        );

        assert!(Item::from_id(Item::COUNT).is_none());
        assert!(Item::from_id(Item::COUNT - 1).is_some());
        publish(vec![
            wrench("tools:other", size),
            wrench("tools:wrench", size),
        ])
        .unwrap();
        assert_eq!(publish(Vec::new()), Err(Refusal::TooLate));

        let item = Item::from_registry_key("tools:wrench").unwrap();
        assert_eq!(
            (item.id, item.network_id()),
            (Item::COUNT + 1, Item::COUNT + 1)
        );
        let gone = Item::from_registry_key("tools:other").unwrap();
        assert_eq!(gone.network_id(), Item::STICK.id);
        assert_eq!(Item::from_id(item.id), Some(item));
        let stack = ItemStack::new(3, item);
        assert_eq!(stack.get_max_stack_size(), 7);
        let mut with_name = stack.clone();
        with_name.set_custom_name("Mine".to_owned());
        assert_eq!(with_name.get_max_stack_size(), 2);
        let saved = stack.to_nbt().unwrap();
        assert_eq!(saved.get_string("id"), Some("tools:wrench"));
        let read = ItemStack::read_item_stack(&saved).unwrap();
        assert!(read.are_equal(&stack));

        let level = |stack: &ItemStack| stack.get_enchantment_level(&Enchantment::EFFICIENCY);
        assert_eq!((level(&stack), stack.has_enchantments()), (3, false));
        let mut better = stack.clone();
        better.add_enchantment(&Enchantment::EFFICIENCY, 4);
        assert_eq!(level(&better), 5);
        assert_eq!(level(&ItemStack::new(1, &Item::STICK)), 0);

        let named = stack.get_data_component::<ItemNameImpl>().unwrap();
        assert_eq!(named.name, "item.tools.wrench");
        assert!(stack.get_data_component::<MaxStackSizeImpl>().is_some());
        assert!(!stack.has_data_component(DataComponent::Rarity));
        assert_eq!(example(item.id), Some(&Item::STICK));
        assert_eq!(Item::STICK.key(), "minecraft:stick");
    }
}
