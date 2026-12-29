use std::any::Any;
use std::sync::Arc;

use crate::inventory::Inventory;
use pumpkin_data::Block;
use pumpkin_data::Enchantment;
use pumpkin_data::data_component_impl::{
    EnchantableImpl, MAX_ENCHANTMENT_LEVEL, StoredEnchantmentsImpl,
};
use pumpkin_data::item::Item;
use pumpkin_data::item_stack::ItemStack;
use pumpkin_data::screen::WindowType;
use pumpkin_data::sound::Sound;
use pumpkin_data::statistic::{CustomStatistic, StatisticCategory};
use pumpkin_data::tag::{Enchantment as EnchantmentTag, Taggable};
use pumpkin_util::random::{RandomImpl, legacy_rand::LegacyRand};

use crate::{
    player::player_inventory::PlayerInventory,
    screen_handler::{InventoryPlayer, ScreenHandler, ScreenHandlerBehaviour, offer_or_drop_stack},
    slot::{NormalSlot, Slot},
    window_property::{EnchantmentTable, WindowProperty},
};

struct LapisSlot(NormalSlot);

/// Data packs can add payments.
fn pays(stack: &ItemStack) -> bool {
    stack.item == &Item::LAPIS_LAZULI
        || stack.item.is_tagged_with("#pumpkin:pays_for_enchanting") == Some(true)
}

impl LapisSlot {
    fn new(inventory: Arc<dyn Inventory>) -> Self {
        Self(NormalSlot::new(inventory, 1))
    }
}

impl Slot for LapisSlot {
    fn get_inventory(&self) -> Arc<dyn Inventory> {
        self.0.get_inventory()
    }

    fn get_index(&self) -> usize {
        self.0.get_index()
    }

    fn set_id(&self, id: usize) {
        self.0.set_id(id);
    }

    fn can_insert(&self, stack: &ItemStack) -> bool {
        pays(stack)
    }

    fn mark_dirty(&self) {
        self.0.mark_dirty();
    }
}

/// Holds one item, so a stack of books is not enchanted at once.
struct ItemSlot(NormalSlot);

impl Slot for ItemSlot {
    fn get_inventory(&self) -> Arc<dyn Inventory> {
        self.0.get_inventory()
    }

    fn get_index(&self) -> usize {
        self.0.get_index()
    }

    fn set_id(&self, id: usize) {
        self.0.set_id(id);
    }

    fn get_max_item_count(&self) -> u8 {
        1
    }

    fn mark_dirty(&self) {
        self.0.mark_dirty();
    }
}

pub struct EnchantingTableScreenHandler {
    pub inventory: Arc<dyn Inventory>,
    behaviour: ScreenHandlerBehaviour,
    pub level_requirements: [i32; 3],
    pub enchantment_id: [i32; 3],
    pub enchantment_level: [i32; 3],
    pub enchantment_seed: i32,
}

impl EnchantingTableScreenHandler {
    pub fn new(
        sync_id: u8,
        player_inventory: &Arc<PlayerInventory>,
        inventory: &Arc<dyn Inventory>,
        enchantment_seed: i32,
    ) -> Self {
        let mut handler = Self {
            inventory: inventory.clone(),
            behaviour: ScreenHandlerBehaviour::new(sync_id, Some(WindowType::Enchantment)),
            level_requirements: [0; 3],
            enchantment_id: [-1; 3],
            enchantment_level: [-1; 3],
            enchantment_seed,
        };

        // Enchanting slots: 0 is item, 1 is lapis
        handler.add_slot(Arc::new(ItemSlot(NormalSlot::new(inventory.clone(), 0))));
        handler.add_slot(Arc::new(LapisSlot::new(inventory.clone())));

        let player_inventory: Arc<dyn Inventory> = player_inventory.clone();
        handler.add_player_slots(&player_inventory);

        handler
    }

    pub fn update_enchantments(&mut self, player: &dyn InventoryPlayer) {
        let item = self.inventory.get_stack(0);

        if item.is_empty() || item.has_enchantments() {
            for i in 0..3 {
                self.level_requirements[i] = 0;
                self.enchantment_id[i] = -1;
                self.enchantment_level[i] = -1;
            }
        } else {
            let enchantability = item
                .get_data_component::<EnchantableImpl>()
                .map_or(0, |e| e.value);

            if enchantability <= 0 {
                for i in 0..3 {
                    self.level_requirements[i] = 0;
                    self.enchantment_id[i] = -1;
                    self.enchantment_level[i] = -1;
                }
            } else {
                // More than 15 bookshelves change nothing.
                let bookshelf_count = player.enchantment_power().min(15);
                let mut random = LegacyRand::from_seed(self.enchantment_seed as u64);

                for (i, requirement) in self.level_requirements.iter_mut().enumerate() {
                    let cost = Self::get_enchantment_cost(&mut random, i, bookshelf_count);
                    *requirement = if cost < i as i32 + 1 { 0 } else { cost };
                }

                for i in 0..3 {
                    if self.level_requirements[i] > 0 {
                        let mut random = self.create_enchantment_random(i);
                        let enchantments = Self::get_enchantment_list(
                            &mut random,
                            &item,
                            self.level_requirements[i],
                            player,
                        );
                        if enchantments.is_empty() {
                            self.enchantment_id[i] = -1;
                            self.enchantment_level[i] = -1;
                        } else {
                            let clue_index =
                                random.next_bounded_i32(enchantments.len() as i32) as usize;
                            let clue = enchantments[clue_index];
                            self.enchantment_id[i] = clue.0.id as i32;
                            self.enchantment_level[i] = clue.1;
                        }
                    } else {
                        self.enchantment_id[i] = -1;
                        self.enchantment_level[i] = -1;
                    }
                }

                if player.fire_prepare_item_enchant_event(
                    &item,
                    &mut self.level_requirements,
                    &mut self.enchantment_id,
                    &mut self.enchantment_level,
                    bookshelf_count,
                ) {
                    for i in 0..3 {
                        self.level_requirements[i] = 0;
                        self.enchantment_id[i] = -1;
                        self.enchantment_level[i] = -1;
                    }
                }
            }
        }
        self.send_property_updates();
    }

    /// Vanilla `EnchantmentHelper.getEnchantmentCost`.
    fn get_enchantment_cost(random: &mut LegacyRand, slot: usize, bookshelves: i32) -> i32 {
        let selected = random.next_bounded_i32(8)
            + 1
            + (bookshelves >> 1)
            + random.next_bounded_i32(bookshelves + 1);

        match slot {
            0 => (selected / 3).max(1),
            1 => selected * 2 / 3 + 1,
            _ => selected.max(bookshelves * 2),
        }
    }

    const fn create_enchantment_random(&self, slot: usize) -> LegacyRand {
        LegacyRand::from_seed(self.enchantment_seed.wrapping_add(slot as i32) as u64)
    }

    fn get_enchantment_list(
        random: &mut LegacyRand,
        item: &ItemStack,
        level: i32,
        player: &dyn InventoryPlayer,
    ) -> Vec<(&'static Enchantment, i32)> {
        let enchantability = item
            .get_data_component::<EnchantableImpl>()
            .map_or(0, |e| e.value);
        let mut enchant_level = level
            + 1
            + random.next_bounded_i32(enchantability / 4 + 1)
            + random.next_bounded_i32(enchantability / 4 + 1);
        let bonus = (random.next_f32() + random.next_f32() - 1.0) * 0.15;
        enchant_level = (enchant_level as f32 + enchant_level as f32 * bonus).round() as i32;
        enchant_level = enchant_level.max(1);

        let is_book = item.item == &Item::BOOK;
        let fits = |enchantment: &'static Enchantment| {
            let usual = is_book || enchantment.is_primary_item(item.item);
            player.accepts_enchantment(item, enchantment, true, usual)
        };
        let mut available = Vec::new();
        // The order of the tag decides which enchantment a seed picks. Those of packs follow.
        let tag = &EnchantmentTag::MINECRAFT_IN_ENCHANTING_TABLE;
        let vanilla = tag.1.iter();
        let vanilla: Vec<_> = vanilla
            .filter_map(|id| Enchantment::from_id(*id as u8))
            .collect();
        let mut others = pumpkin_data::pack_enchantments::all();
        others.retain(|enchantment| !vanilla.contains(enchantment));
        for enchant in vanilla.into_iter().chain(others) {
            if enchant.has_tag(tag) && fits(enchant) {
                for l in (1..=enchant.max_level).rev() {
                    if enchant_level >= enchant.min_cost.calculate(l)
                        && enchant_level <= enchant.max_cost.calculate(l)
                    {
                        available.push((enchant, l));
                        break;
                    }
                }
            }
        }

        if available.is_empty() {
            return Vec::new();
        }

        let total_weight: i32 = available.iter().map(|(e, _)| e.weight).sum();
        if total_weight <= 0 {
            return Vec::new();
        }

        let mut weight = random.next_bounded_i32(total_weight);
        let mut selected = None;
        for (e, l) in &available {
            weight -= e.weight;
            if weight < 0 {
                selected = Some((*e, *l));
                break;
            }
        }

        let mut result = Vec::new();
        if let Some(s) = selected {
            result.push(s);

            // Add more?
            let mut current_level = enchant_level;
            while random.next_bounded_i32(50) <= current_level {
                available.retain(|(e, _)| {
                    for (se, _) in &result {
                        if !e.are_compatible(se) {
                            return false;
                        }
                    }
                    true
                });

                if available.is_empty() {
                    break;
                }

                let total_weight: i32 = available.iter().map(|(e, _)| e.weight).sum();
                let mut weight = random.next_bounded_i32(total_weight);
                for (e, l) in &available {
                    weight -= e.weight;
                    if weight < 0 {
                        result.push((*e, *l));
                        break;
                    }
                }
                current_level /= 2;
            }
        }
        if is_book && result.len() > 1 {
            let removed = random.next_bounded_i32(result.len() as i32) as usize;
            result.remove(removed);
        }

        result
    }

    /// Vanilla turns a book into an enchanted book, which keeps its enchantments in another component.
    fn apply_enchantments(
        item: ItemStack,
        enchantments: Vec<(&'static Enchantment, i32)>,
    ) -> ItemStack {
        if item.item != &Item::BOOK {
            let mut item = item;
            for (enchant, level) in enchantments {
                item.enchant(enchant, level);
            }
            return item;
        }

        let mut book = item.transmute_copy(&Item::ENCHANTED_BOOK, item.item_count);
        let mut stored = book
            .get_data_component::<StoredEnchantmentsImpl>()
            .map_or_else(Vec::new, |stored| stored.enchantment.to_vec());
        for (enchant, level) in enchantments {
            let level = level.min(MAX_ENCHANTMENT_LEVEL);
            if level <= 0 {
                continue;
            }
            if let Some((_, old_level)) = stored.iter_mut().find(|(e, _)| *e == enchant) {
                *old_level = level.max(*old_level);
            } else {
                stored.push((enchant, level));
            }
        }
        book.set_data_component(StoredEnchantmentsImpl {
            enchantment: stored.into(),
        });
        book
    }

    fn send_property_updates(&self) {
        if let Some(sync_handler) = self.behaviour.sync_handler.as_ref() {
            for i in 0..3 {
                let (id, val) = WindowProperty::new(
                    EnchantmentTable::LevelRequirement { slot: i as u8 },
                    self.level_requirements[i] as i16,
                )
                .into_tuple();
                sync_handler.update_property(&self.behaviour, id as i32, val as i32);

                let (id, val) = WindowProperty::new(
                    EnchantmentTable::EnchantmentId { slot: i as u8 },
                    self.enchantment_id[i] as i16,
                )
                .into_tuple();
                sync_handler.update_property(&self.behaviour, id as i32, val as i32);

                let (id, val) = WindowProperty::new(
                    EnchantmentTable::EnchantmentLevel { slot: i as u8 },
                    self.enchantment_level[i] as i16,
                )
                .into_tuple();
                sync_handler.update_property(&self.behaviour, id as i32, val as i32);
            }

            let (id, val) = WindowProperty::new(
                EnchantmentTable::EnchantmentSeed,
                (self.enchantment_seed & 0xFFFF) as i16,
            )
            .into_tuple();
            sync_handler.update_property(&self.behaviour, id as i32, val as i32);
        }
    }
}

impl ScreenHandler for EnchantingTableScreenHandler {
    fn as_any(&self) -> &dyn Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }

    fn can_use(&self, player: &dyn InventoryPlayer) -> bool {
        player.can_use_block_menu(|block| block == &Block::ENCHANTING_TABLE)
    }

    fn get_behaviour(&self) -> &ScreenHandlerBehaviour {
        &self.behaviour
    }

    fn get_behaviour_mut(&mut self) -> &mut ScreenHandlerBehaviour {
        &mut self.behaviour
    }

    fn on_closed(&mut self, player: &dyn InventoryPlayer) {
        self.default_on_closed(player);
        self.inventory.on_close();
        // Return items to player
        for i in 0..2 {
            let stack = self.inventory.remove_stack(i);
            if !stack.is_empty() {
                offer_or_drop_stack(player, stack);
            }
        }
    }

    fn on_button_click(&mut self, player: &dyn InventoryPlayer, id: i32) -> bool {
        if !(0..3).contains(&id) {
            return false;
        }

        let level_req = self.level_requirements[id as usize];
        if level_req <= 0
            || (!player.is_creative() && player.experience_level() < level_req.max(id + 1))
        {
            return false;
        }

        let mut lapis_stack = self.inventory.get_stack(1);
        let lapis_cost = (id + 1) as u8;

        if !player.is_creative()
            && (lapis_stack.is_empty()
                || !pays(&lapis_stack)
                || lapis_stack.item_count < lapis_cost)
        {
            return false;
        }

        // Perform enchantment
        let item_stack = self.inventory.get_stack(0);

        if item_stack.is_empty() || item_stack.has_enchantments() {
            return false;
        }

        let mut random = self.create_enchantment_random(id as usize);
        let mut enchantments =
            Self::get_enchantment_list(&mut random, &item_stack, level_req, player);

        if enchantments.is_empty() {
            return false;
        }

        if player.fire_enchant_item_event(&item_stack, id, level_req, &mut enchantments)
            || enchantments.is_empty()
        {
            return false;
        }

        if !player.is_creative() {
            player.add_experience_levels(-(id + 1));
            lapis_stack.decrement(lapis_cost);
            self.inventory.set_stack(1, lapis_stack);
        }

        let item_stack = Self::apply_enchantments(item_stack, enchantments);
        let item_stack = player.finish_enchanting(item_stack);
        self.inventory.set_stack(0, item_stack);

        // Update seed
        player.set_enchantment_seed(rand::random());
        self.enchantment_seed = player.enchantment_seed();

        self.update_enchantments(player);
        self.send_content_updates();

        // Vanilla plays the table use sound at a random pitch in [0.9, 1.0)
        let pitch = rand::random::<f32>().mul_add(0.1, 0.9);
        player.play_block_sound(Sound::BlockEnchantmentTableUse, pitch);

        player.increment_stat(
            StatisticCategory::Custom,
            CustomStatistic::EnchantItem as i32,
            1,
        );

        player.on_enchanted_item(id + 1);

        true
    }

    fn quick_move(&mut self, _player: &dyn InventoryPlayer, slot_index: i32) -> ItemStack {
        let mut stack_left = ItemStack::EMPTY.clone();
        let slot = self.get_behaviour().slots[slot_index as usize].clone();

        if slot.has_stack() {
            let mut slot_stack = slot.get_stack();
            stack_left = slot_stack.clone();

            if slot_index < 2 {
                // From enchanting to player
                if !self.insert_item(
                    &mut slot_stack,
                    2,
                    self.get_behaviour().slots.len() as i32,
                    true,
                ) {
                    return ItemStack::EMPTY.clone();
                }
            } else {
                // From player to enchanting
                if pays(&slot_stack) {
                    if !self.insert_item(&mut slot_stack, 1, 2, false) {
                        return ItemStack::EMPTY.clone();
                    }
                } else if !self.insert_item(&mut slot_stack, 0, 1, false) {
                    return ItemStack::EMPTY.clone();
                }
            }

            if slot_stack.is_empty() {
                slot.set_stack(ItemStack::EMPTY.clone());
            } else {
                slot.set_stack(slot_stack);
            }
        }

        stack_left
    }

    fn on_slot_click(
        &mut self,
        slot_index: i32,
        button: i32,
        action_type: pumpkin_protocol::java::server::play::SlotActionType,
        player: &dyn InventoryPlayer,
    ) {
        let before = [self.inventory.get_stack(0), self.inventory.get_stack(1)];
        self.internal_on_slot_click(slot_index, button, action_type, player);

        // Shift-clicks and drags change the input slots through another slot index.
        let changed = before.iter().enumerate().any(|(slot, old)| {
            let new = self.inventory.get_stack(slot);
            old.item_count != new.item_count || !old.are_items_and_components_equal(&new)
        });
        if changed {
            self.update_enchantments(player);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packs_add_what_pays_for_enchanting() {
        let pays = |item| pays(&ItemStack::new(1, item));
        assert!(pays(&Item::LAPIS_LAZULI) && !pays(&Item::EMERALD));
        let own = pumpkin_data::pack_tags::ChangedTag {
            registry: pumpkin_data::tag::RegistryKey::Item,
            name: "pumpkin:pays_for_enchanting".to_owned(),
            values: vec!["minecraft:emerald".to_owned()],
            ids: vec![Item::EMERALD.id],
        };
        pumpkin_data::pack_tags::replace(vec![own]);
        assert!(pays(&Item::LAPIS_LAZULI) && pays(&Item::EMERALD) && !pays(&Item::DIAMOND));
        // A reload without the list.
        pumpkin_data::pack_tags::replace(Vec::new());
        assert!(pays(&Item::LAPIS_LAZULI) && !pays(&Item::EMERALD));
    }
    use crate::anvil::anvil_screen_handler::tests::DummyPlayer;
    use crate::inventory::SimpleInventory;

    #[test]
    fn the_table_offers_enchantments_on_their_main_items() {
        let player = DummyPlayer::new(30, true);
        let offered = |item: &'static Item| {
            let item = ItemStack::new(1, item);
            let lists = (0..300).map(|seed| {
                let mut random = LegacyRand::from_seed(seed);
                EnchantingTableScreenHandler::get_enchantment_list(&mut random, &item, 30, &player)
            });
            let mut all = lists.flatten();
            all.any(|(enchantment, _)| enchantment == &Enchantment::SHARPNESS)
        };
        assert!(Enchantment::SHARPNESS.can_enchant(&Item::DIAMOND_AXE));
        assert!(!offered(&Item::DIAMOND_AXE));
        assert!(offered(&Item::DIAMOND_SWORD));
    }
    use crate::entity_equipment::EntityEquipment;
    use pumpkin_protocol::java::client::play::{
        CSetContainerContent, CSetContainerProperty, CSetContainerSlot, CSetCursorItem,
        CSetPlayerInventory, CSetSelectedSlot,
    };
    use pumpkin_protocol::java::server::play::SlotActionType;
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicI32, Ordering};

    struct TestPlayer {
        inventory: Arc<PlayerInventory>,
        levels: AtomicI32,
        seed: AtomicI32,
        bookshelves: AtomicI32,
        enchanted_with: AtomicI32,
    }

    impl InventoryPlayer for TestPlayer {
        fn as_any(&self) -> &dyn Any {
            self
        }
        fn drop_item(&self, _item: ItemStack, _retain_ownership: bool) {}
        fn get_inventory(&self) -> Arc<PlayerInventory> {
            self.inventory.clone()
        }
        fn has_infinite_materials(&self) -> bool {
            false
        }
        fn is_creative(&self) -> bool {
            false
        }
        fn experience_level(&self) -> i32 {
            self.levels.load(Ordering::Relaxed)
        }
        fn add_experience_levels(&self, levels: i32) {
            self.levels.fetch_add(levels, Ordering::Relaxed);
        }
        fn enchantment_seed(&self) -> i32 {
            self.seed.load(Ordering::Relaxed)
        }
        fn set_enchantment_seed(&self, seed: i32) {
            self.seed.store(seed, Ordering::Relaxed);
        }
        fn enqueue_inventory_packet(
            &self,
            _packet: &CSetContainerContent,
            _window_type: Option<WindowType>,
        ) {
        }
        fn enqueue_slot_packet(
            &self,
            _packet: &CSetContainerSlot,
            _window_type: Option<WindowType>,
            _total_slots: usize,
        ) {
        }
        fn enqueue_cursor_packet(&self, _packet: &CSetCursorItem) {}
        fn enqueue_property_packet(
            &self,
            _packet: &CSetContainerProperty,
            _window_type: Option<WindowType>,
        ) {
        }
        fn enqueue_slot_set_packet(&self, _packet: &CSetPlayerInventory) {}
        fn enqueue_set_held_item_packet(&self, _packet: &CSetSelectedSlot) {}
        fn enqueue_equipment_change(
            &self,
            _slot: &pumpkin_data::data_component_impl::EquipmentSlot,
            _stack: &ItemStack,
        ) {
        }
        fn award_experience(&self, _amount: i32) {}
        fn increment_stat(&self, _category: StatisticCategory, _stat_id: i32, _amount: i32) {}
        fn play_block_sound(&self, _sound: Sound, _pitch: f32) {}
        fn enchantment_power(&self) -> i32 {
            self.bookshelves.load(Ordering::Relaxed)
        }
        fn on_enchanted_item(&self, levels: i32) {
            self.enchanted_with.store(levels, Ordering::Relaxed);
        }
    }

    fn open_menu(seed: i32, bookshelves: i32) -> (TestPlayer, EnchantingTableScreenHandler) {
        let player = TestPlayer {
            inventory: Arc::new(PlayerInventory::new(
                Arc::new(Mutex::new(EntityEquipment::new())),
                Arc::new(rustc_hash::FxHashMap::default()),
            )),
            levels: AtomicI32::new(30),
            seed: AtomicI32::new(seed),
            bookshelves: AtomicI32::new(bookshelves),
            enchanted_with: AtomicI32::new(0),
        };
        let inventory: Arc<dyn Inventory> = Arc::new(SimpleInventory::new(2));
        let handler = EnchantingTableScreenHandler::new(1, &player.inventory, &inventory, seed);
        (player, handler)
    }

    fn costs(seed: i32, bookshelves: i32) -> [i32; 3] {
        let (player, mut handler) = open_menu(seed, bookshelves);
        handler
            .inventory
            .set_stack(0, ItemStack::new(1, &Item::DIAMOND_SWORD));
        handler.update_enchantments(&player);
        handler.level_requirements
    }

    fn roll(item: &'static Item, seed: u64) -> Vec<(&'static Enchantment, i32)> {
        EnchantingTableScreenHandler::get_enchantment_list(
            &mut LegacyRand::from_seed(seed),
            &ItemStack::new(1, item),
            30,
            &DummyPlayer::new(30, true),
        )
    }

    #[test]
    fn lapis_slot_only_accepts_lapis_lazuli() {
        assert!(pays(&ItemStack::new(1, &Item::LAPIS_LAZULI)));
        assert!(!pays(&ItemStack::new(1, &Item::DIRT)));
    }

    /// Expected values come from the vanilla formula run with `java.util.Random`.
    #[test]
    fn offer_costs_match_vanilla() {
        assert_eq!(costs(12345, 15), [6, 20, 30]);
        assert_eq!(costs(-1, 15), [5, 11, 30]);
        assert_eq!(costs(9, 7), [3, 11, 16]);
        assert_eq!(costs(4, 0), [2, 6, 8]);
        // More than 15 bookshelves change nothing.
        assert_eq!(costs(12345, 32), [6, 20, 30]);
        // An offer below its own number is not available.
        assert_eq!(costs(1, 0), [2, 3, 0]);
        assert_eq!(costs(3, 0), [2, 0, 0]);
    }

    #[test]
    fn an_axe_gets_no_sword_enchantments() {
        for seed in 0..500 {
            for (enchantment, _) in roll(&Item::DIAMOND_AXE, seed) {
                assert!(
                    enchantment.is_primary_item(&Item::DIAMOND_AXE),
                    "{} at seed {seed}",
                    enchantment.name
                );
            }
        }
    }

    #[test]
    fn an_extra_enchantment_is_rolled_against_the_whole_level() {
        // At level 30 the modified level is 27 to 42, so vanilla adds an extra one to 56 to 86
        // percent of the swords. Half the level gives 28 to 44 percent.
        let several = (0..1000)
            .filter(|seed| roll(&Item::DIAMOND_SWORD, *seed).len() > 1)
            .count();
        assert!(several > 550, "{several} of 1000");
    }

    #[test]
    fn a_book_becomes_an_enchanted_book() {
        let (player, mut handler) = open_menu(12345, 15);
        handler
            .inventory
            .set_stack(0, ItemStack::new(1, &Item::BOOK));
        handler
            .inventory
            .set_stack(1, ItemStack::new(5, &Item::LAPIS_LAZULI));
        handler.update_enchantments(&player);
        assert_eq!(handler.level_requirements, [6, 20, 30]);
        let clue = (handler.enchantment_id[2], handler.enchantment_level[2]);

        assert!(handler.on_button_click(&player, 2));

        let book = handler.inventory.get_stack(0);
        assert_eq!(book.item, &Item::ENCHANTED_BOOK);
        assert_eq!(book.item_count, 1);
        assert!(!book.has_enchantments());
        let stored = book.get_data_component::<StoredEnchantmentsImpl>().unwrap();
        assert!(
            stored
                .enchantment
                .iter()
                .any(|(enchantment, level)| (i32::from(enchantment.id), *level) == clue)
        );
        assert_eq!(player.experience_level(), 27);
        assert_eq!(handler.inventory.get_stack(1).item_count, 2);
        assert_eq!(player.enchanted_with.load(Ordering::Relaxed), 3);
    }

    #[test]
    fn an_empty_offer_cannot_be_bought() {
        let (player, mut handler) = open_menu(1, 0);
        handler
            .inventory
            .set_stack(0, ItemStack::new(1, &Item::DIAMOND_SWORD));
        handler
            .inventory
            .set_stack(1, ItemStack::new(3, &Item::LAPIS_LAZULI));
        handler.update_enchantments(&player);
        assert_eq!(handler.level_requirements[2], 0);

        assert!(!handler.on_button_click(&player, 2));
        assert!(!handler.inventory.get_stack(0).has_enchantments());
        assert_eq!(player.experience_level(), 30);
    }

    #[test]
    fn a_shift_click_moves_one_item_and_shows_the_offers() {
        let (player, mut handler) = open_menu(12345, 15);
        player
            .inventory
            .set_stack(0, ItemStack::new(64, &Item::BOOK));
        // The hotbar follows the 2 table slots and the 27 inventory slots.
        handler.on_slot_click(29, 0, SlotActionType::QuickMove, &player);

        assert_eq!(handler.inventory.get_stack(0).item_count, 1);
        assert_eq!(player.inventory.get_stack(0).item_count, 63);
        assert_eq!(handler.level_requirements, [6, 20, 30]);
    }

    #[test]
    fn a_drag_shows_the_offers() {
        let (player, mut handler) = open_menu(12345, 15);
        *handler.behaviour.cursor_stack.lock().unwrap() = ItemStack::new(2, &Item::BOOK);
        handler.on_slot_click(-999, 0, SlotActionType::QuickCraft, &player);
        handler.on_slot_click(0, 1, SlotActionType::QuickCraft, &player);
        handler.on_slot_click(2, 1, SlotActionType::QuickCraft, &player);
        handler.on_slot_click(-999, 2, SlotActionType::QuickCraft, &player);

        assert_eq!(handler.inventory.get_stack(0).item_count, 1);
        assert_eq!(handler.level_requirements, [6, 20, 30]);
    }

    #[test]
    fn bookshelves_are_counted_again_when_the_item_changes() {
        let (player, mut handler) = open_menu(12345, 15);
        player
            .inventory
            .set_stack(0, ItemStack::new(1, &Item::DIAMOND_SWORD));
        handler.on_slot_click(29, 0, SlotActionType::QuickMove, &player);
        assert_eq!(handler.level_requirements, [6, 20, 30]);

        player.bookshelves.store(0, Ordering::Relaxed);
        handler.on_slot_click(0, 0, SlotActionType::Pickup, &player);
        assert_eq!(handler.level_requirements, [0, 0, 0]);
        handler.on_slot_click(0, 0, SlotActionType::Pickup, &player);
        assert_eq!(handler.level_requirements, [1, 6, 7]);
    }
}
