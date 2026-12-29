use pumpkin_inventory::crafting::recipe_provider::RecipeProvider;
use std::any::Any;
use std::collections::BTreeSet;

use crate::entity::player::Player;
use crate::item::{ItemBehaviour, ItemMetadata};
use pumpkin_data::data_component_impl::{CustomDataImpl, RecipesImpl};
use pumpkin_data::item::Item;
use pumpkin_data::statistic::StatisticCategory;
use pumpkin_inventory::player::player_inventory::PlayerInventory;
use pumpkin_nbt::tag::NbtTag;
use pumpkin_protocol::codec::recipe::DynamicRecipe;
use pumpkin_protocol::java::client::play::{ChosenRecipes, recipe_displays};
use pumpkin_util::Hand;

pub struct KnowledgeBookItem;
pub struct DiscFragmentItem;

impl ItemMetadata for KnowledgeBookItem {
    fn ids() -> Box<[u16]> {
        Box::new([Item::KNOWLEDGE_BOOK.id])
    }
}

impl ItemBehaviour for KnowledgeBookItem {
    fn normal_use(&self, item: &Item, player: &Player) {
        let (yaw, pitch) = player.rotation();
        self.normal_use_with_hand(item, player, yaw, pitch, Hand::Right);
    }

    fn normal_use_with_hand(
        &self,
        _item: &Item,
        player: &Player,
        _yaw: f32,
        _pitch: f32,
        hand: Hand,
    ) {
        let mut held = player.inventory().get_stack_in_hand(hand);
        if held.is_empty() || held.item.id != Item::KNOWLEDGE_BOOK.id {
            return;
        }

        let mut recipe_ids: Vec<String> = held
            .get_data_component::<RecipesImpl>()
            .map(|r| r.recipes.iter().map(ToString::to_string).collect())
            .unwrap_or_default();

        if recipe_ids.is_empty()
            && let Some(custom) = held.get_data_component::<CustomDataImpl>()
            && let Some(list) = custom
                .data
                .get_list("Recipes")
                .or_else(|| custom.data.get_list("recipes"))
        {
            for tag in list {
                if let NbtTag::String(s) = tag {
                    recipe_ids.push(s.to_string());
                }
            }
        }

        held.decrement_unless_creative(player.gamemode.load(), 1);
        player.inventory().set_stack_in_hand(hand, held.clone());
        let slot_index = match hand {
            Hand::Right => player.inventory().get_selected_slot() as usize,
            Hand::Left => PlayerInventory::OFF_HAND_SLOT,
        };
        player.sync_hand_slot(slot_index, held);

        if recipe_ids.is_empty() {
            return;
        }

        let Some(server) = player.world().server.upgrade() else {
            return;
        };
        let all_recipes = server.recipe_manager.get_dynamic_recipes_internal();
        let names: BTreeSet<&str> = recipe_displays(&all_recipes)
            .map(|(_, name)| name)
            .chain(all_recipes.iter().map(DynamicRecipe::name))
            .collect();
        let mut wanted = BTreeSet::new();
        for recipe_id in &recipe_ids {
            let name = if recipe_id.contains(':') {
                recipe_id.clone()
            } else {
                format!("minecraft:{recipe_id}")
            };
            let Some(name) = names.get(name.as_str()) else {
                tracing::error!("Invalid recipe: {recipe_id}");
                return;
            };
            wanted.insert(*name);
        }
        let given = player
            .recipe_book
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .give(&wanted);

        let hidden = server.recipe_manager.hidden_recipes();
        if !given.is_empty() {
            player.try_send_client_packet(&ChosenRecipes {
                replace: false,
                dynamic_recipes: &all_recipes,
                shown: &|name| given.contains(name) && !hidden.contains(name),
                highlighted: &|_| true,
            });
        }
        player.increment_stat(
            StatisticCategory::Used,
            i32::from(Item::KNOWLEDGE_BOOK.id),
            1,
        );
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}

impl ItemMetadata for DiscFragmentItem {
    fn ids() -> Box<[u16]> {
        Box::new([Item::DISC_FRAGMENT_5.id])
    }
}

impl ItemBehaviour for DiscFragmentItem {
    fn as_any(&self) -> &dyn Any {
        self
    }
}
