use crate::block::entities::BlockEntity;
use crate::command::argument_types::identifier::IdentifierArgumentType;
use crate::entity::{EntityBase, player::Player};
use crate::world::loot::{LootContextParameters, modify_item};
use pumpkin_data::command_registry::context_key_set;
use pumpkin_data::data_component_impl::EquipmentSlot;
use pumpkin_data::item_stack::ItemStack;
use pumpkin_data::translation;
use pumpkin_inventory::Inventory;
use pumpkin_protocol::codec::item_stack_seralizer::ItemStackSerializer;
use pumpkin_protocol::java::client::play::CSetPlayerInventory;
use pumpkin_util::PermissionLvl;
use pumpkin_util::permission::{Permission, PermissionDefault, PermissionRegistry};
use pumpkin_util::text::TextComponent;
use pumpkin_util::text::hover::HoverEvent;
use serde_json::Value;

use crate::command::argument_builder::{
    ArgumentBuilder, RequiredArgumentBuilder, argument, command, literal,
};
use crate::command::argument_types::argument_type::JavaClientArgumentType;
use crate::command::argument_types::client_parsed::ClientParsed;
use crate::command::argument_types::coordinates::block_pos::BlockPosArgumentType;
use crate::command::argument_types::core::integer::IntegerArgumentType;
use crate::command::argument_types::entity::EntityArgumentType;
use crate::command::argument_types::item::ItemStackArgumentType;
use crate::command::argument_types::slot::SlotArgumentType;
use crate::command::context::command_context::CommandContext;
use crate::command::errors::error_types::CommandErrorType;
use crate::command::node::dispatcher::CommandDispatcher;
use crate::command::node::{CommandExecutor, CommandExecutorResult};
use crate::command::suggestion::provider::SuggestionProvider;
use crate::command::suggestion::suggestions::{Suggestions, SuggestionsBuilder};

const DESCRIPTION: &str = "Modifies items in block or entity inventories.";
const PERMISSION: &str = "minecraft:command.item";

const ERROR_NOT_CONTAINER: CommandErrorType<3> = CommandErrorType::new(
    translation::java::COMMANDS_ITEM_TARGET_NOT_A_CONTAINER,
    translation::java::COMMANDS_ITEM_TARGET_NOT_A_CONTAINER,
);

const ERROR_NO_SUCH_SLOT: CommandErrorType<1> = CommandErrorType::new(
    translation::java::COMMANDS_ITEM_TARGET_NO_SUCH_SLOT,
    translation::java::COMMANDS_ITEM_TARGET_NO_SUCH_SLOT,
);

const ERROR_FAILED: CommandErrorType<0> = CommandErrorType::new(
    translation::java::COMMANDS_ITEM_TARGET_FAILED,
    translation::java::COMMANDS_ITEM_TARGET_FAILED,
);

const ERROR_UNKNOWN_MODIFIER: CommandErrorType<2> = CommandErrorType::new(
    translation::java::ARGUMENT_RESOURCE_OR_ID_NO_SUCH_ELEMENT,
    translation::java::ARGUMENT_RESOURCE_OR_ID_NO_SUCH_ELEMENT,
);

struct BlockReplaceExecutor {
    has_count: bool,
}

impl CommandExecutor for BlockReplaceExecutor {
    fn execute(&self, context: &CommandContext) -> CommandExecutorResult {
        let world = context.source.world();
        let pos = BlockPosArgumentType::get_loaded_block_pos(context, "target")?;
        let slot = SlotArgumentType::get(context, "slots")?;
        let parsed_stack = ItemStackArgumentType::get(context, "item")?;
        let item = parsed_stack.item;
        let count = if self.has_count {
            IntegerArgumentType::get(context, "count")?
        } else {
            1
        };

        let block_entity = world.get_block_entity(&pos).ok_or_else(|| {
            ERROR_NOT_CONTAINER.create_without_context(
                TextComponent::text(pos.0.x.to_string()),
                TextComponent::text(pos.0.y.to_string()),
                TextComponent::text(pos.0.z.to_string()),
            )
        })?;

        crate::block::blocks::chests::unpack_loot_table(world, &block_entity, None);
        let inventory = block_entity.get_inventory().ok_or_else(|| {
            ERROR_NOT_CONTAINER.create_without_context(
                TextComponent::text(pos.0.x.to_string()),
                TextComponent::text(pos.0.y.to_string()),
                TextComponent::text(pos.0.z.to_string()),
            )
        })?;

        if slot >= inventory.size() {
            return Err(
                ERROR_NO_SUCH_SLOT.create_without_context(TextComponent::text(slot.to_string()))
            );
        }

        let mut item_stack = parsed_stack.clone();
        item_stack.item_count = count as u8;
        inventory.set_stack(slot, item_stack);

        let item_name = item.registry_key;
        let msg = TextComponent::translate_cross(
            translation::java::COMMANDS_ITEM_BLOCK_SET_SUCCESS,
            translation::java::COMMANDS_ITEM_BLOCK_SET_SUCCESS,
            [
                TextComponent::text(pos.0.x.to_string()),
                TextComponent::text(pos.0.y.to_string()),
                TextComponent::text(pos.0.z.to_string()),
                TextComponent::text("[")
                    .add_child(parsed_stack.translated_name())
                    .add_child(TextComponent::text("]"))
                    .hover_event(HoverEvent::ShowItem {
                        id: item_name.to_string().into(),
                        count: Some(count),
                        components: None,
                    }),
            ],
        );
        context.source.send_feedback(msg, true);

        Ok(1)
    }
}

fn player_slot(player: &Player, slot: usize) -> Option<usize> {
    match slot {
        98 => Some(player.inventory().get_selected_slot() as usize),
        99 => Some(40),
        100..=103 => Some(slot - 64),
        0..=35 => Some(slot),
        _ => None,
    }
}

const fn equipment_slot(slot: usize) -> Option<EquipmentSlot> {
    match slot {
        98 => Some(EquipmentSlot::MAIN_HAND),
        99 => Some(EquipmentSlot::OFF_HAND),
        100 => Some(EquipmentSlot::FEET),
        101 => Some(EquipmentSlot::LEGS),
        102 => Some(EquipmentSlot::CHEST),
        103 => Some(EquipmentSlot::HEAD),
        105 => Some(EquipmentSlot::BODY),
        106 => Some(EquipmentSlot::SADDLE),
        _ => None,
    }
}

/// What an entity has in a slot. The inventories of mobs can not be read.
fn get_slot(target: &dyn EntityBase, slot: usize) -> Option<ItemStack> {
    let Some(player) = target.get_player() else {
        let equipment = target.get_living_entity()?.entity_equipment.lock();
        let equipment = equipment.unwrap_or_else(std::sync::PoisonError::into_inner);
        return Some(equipment.get(&equipment_slot(slot)?));
    };
    if let Some(slot) = slot.checked_sub(200) {
        let chest = &player.ender_chest_inventory;
        return (slot < chest.size()).then(|| chest.get_stack(slot));
    }
    let slot = player_slot(player, slot)?;
    Some(player.inventory().get_stack(slot))
}

fn set_slot(target: &dyn EntityBase, mojang_slot: usize, item_stack: &ItemStack) -> bool {
    if let Some(player) = target.get_player() {
        if let Some(player_arc) = player.world().get_player_by_uuid(player.gameprofile.id) {
            if (200..=226).contains(&mojang_slot) {
                let ender_slot = mojang_slot - 200;
                if ender_slot < player.ender_chest_inventory.size() {
                    player_arc
                        .ender_chest_inventory
                        .set_stack(ender_slot, item_stack.clone());
                    return true;
                }
            } else {
                let inventory = player.inventory();
                let mapped_slot = player_slot(player, mojang_slot);

                if let Some(slot) = mapped_slot
                    && slot < inventory.size()
                {
                    player_arc.inventory().set_stack(slot, item_stack.clone());

                    let stack_serializer = ItemStackSerializer::from(item_stack.clone());
                    let packet = CSetPlayerInventory::new((slot as i32).into(), &stack_serializer);
                    player_arc.try_send_slot_set_packet(&packet);

                    let eq_slot = if slot == 36 {
                        Some(EquipmentSlot::FEET)
                    } else if slot == 37 {
                        Some(EquipmentSlot::LEGS)
                    } else if slot == 38 {
                        Some(EquipmentSlot::CHEST)
                    } else if slot == 39 {
                        Some(EquipmentSlot::HEAD)
                    } else if slot == 40 {
                        Some(EquipmentSlot::OFF_HAND)
                    } else if slot == inventory.get_selected_slot() as usize {
                        Some(EquipmentSlot::MAIN_HAND)
                    } else {
                        None
                    };

                    if let Some(eq) = eq_slot {
                        player
                            .living_entity
                            .send_equipment_changes(&[(eq, item_stack.clone())]);
                    }

                    return true;
                }
            }
        }
    } else if let Some(living) = target.get_living_entity() {
        let mapped_eq = equipment_slot(mojang_slot);

        if let Some(eq) = mapped_eq {
            living
                .entity_equipment
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .put(&eq, item_stack.clone());
            living.send_equipment_changes(&[(eq, item_stack.clone())]);
            return true;
        } else if target
            .get_mob()
            .is_some_and(|mob| mob.set_inventory_slot(mojang_slot, item_stack.clone()))
        {
            return true;
        }
    }
    false
}

/// `/item modify`, for the slot of a block or of entities.
struct ModifyExecutor {
    is_block: bool,
}

impl ModifyExecutor {
    /// The stack after the modifier, or nothing if the modifier leaves it as it is.
    fn change(context: &CommandContext, modifier: &Value, old: &ItemStack) -> Option<ItemStack> {
        let source = &context.source;
        let params = LootContextParameters {
            world: Some(source.world()),
            this_entity: source.entity.as_deref(),
            position: Some(source.position),
            ..Default::default()
        };
        let new = modify_item(modifier, old.clone(), &params);
        (!new.are_equal(old)).then_some(new)
    }

    fn modify_block(
        context: &CommandContext,
        slot: usize,
        modifier: &Value,
    ) -> CommandExecutorResult {
        let pos = BlockPosArgumentType::get_loaded_block_pos(context, "target")?;
        let [x, y, z] = [pos.0.x, pos.0.y, pos.0.z].map(|at| TextComponent::text(at.to_string()));
        let entity = context.source.world().get_block_entity(&pos);
        let Some(inventory) = entity.and_then(BlockEntity::get_inventory) else {
            return Err(ERROR_NOT_CONTAINER.create_without_context(x, y, z));
        };
        if slot >= inventory.size() {
            let slot = TextComponent::text(slot.to_string());
            return Err(ERROR_NO_SUCH_SLOT.create_without_context(slot));
        }
        let Some(new) = Self::change(context, modifier, &inventory.get_stack(slot)) else {
            return Err(ERROR_FAILED.create_without_context());
        };
        inventory.set_stack(slot, new);
        let key = translation::java::COMMANDS_ITEM_BLOCK_MODIFY_SUCCESS;
        let message = TextComponent::translate_cross(key, key, [TextComponent::text("1"), x, y, z]);
        context.source.send_feedback(message, true);
        Ok(1)
    }

    fn modify_entities(
        context: &CommandContext,
        slot: usize,
        modifier: &Value,
    ) -> CommandExecutorResult {
        let targets = EntityArgumentType::get_entities(context, "target")?;
        let mut changed = Vec::new();
        for target in &targets {
            if let Some(old) = get_slot(target.as_ref(), slot)
                && let Some(new) = Self::change(context, modifier, &old)
                && set_slot(target.as_ref(), slot, &new)
            {
                changed.push(target);
            }
        }
        let message = match changed.as_slice() {
            [] => return Err(ERROR_FAILED.create_without_context()),
            [only] => {
                let key = translation::java::COMMANDS_ITEM_ENTITY_MODIFY_SUCCESS_SINGLE;
                let name = only.get_display_name();
                TextComponent::translate_cross(key, key, [TextComponent::text("1"), name])
            }
            several => {
                let key = translation::java::COMMANDS_ITEM_ENTITY_MODIFY_SUCCESS_MULTIPLE;
                let count = TextComponent::text(several.len().to_string());
                TextComponent::translate_cross(key, key, [count])
            }
        };
        context.source.send_feedback(message, true);
        Ok(changed.len() as i32)
    }
}

struct ModifierSuggestions;

impl SuggestionProvider for ModifierSuggestions {
    fn suggest(&self, context: &CommandContext, builder: SuggestionsBuilder) -> Suggestions {
        let names = context.server().datapack_manager.get_item_modifier_ids();
        builder.filter_and_suggest_lowercase(names).build()
    }
}

impl CommandExecutor for ModifyExecutor {
    fn execute(&self, context: &CommandContext) -> CommandExecutorResult {
        let slot = SlotArgumentType::get(context, "slots")?;
        let name = IdentifierArgumentType::get(context, "modifier")?.to_string();
        let packs = &context.source.server().datapack_manager;
        let modifier = packs.get_item_modifier(&name).ok_or_else(|| {
            let registry = TextComponent::text("minecraft:item_modifier");
            ERROR_UNKNOWN_MODIFIER.create_without_context(TextComponent::text(name), registry)
        })?;
        if self.is_block {
            Self::modify_block(context, slot, &modifier)
        } else {
            Self::modify_entities(context, slot, &modifier)
        }
    }
}

struct EntityReplaceExecutor {
    has_count: bool,
}

impl CommandExecutor for EntityReplaceExecutor {
    fn execute(&self, context: &CommandContext) -> CommandExecutorResult {
        let targets = EntityArgumentType::get_entities(context, "target")?;
        let mojang_slot = SlotArgumentType::get(context, "slots")?;
        let parsed_stack = ItemStackArgumentType::get(context, "item")?;
        let item = parsed_stack.item;
        let count = if self.has_count {
            IntegerArgumentType::get(context, "count")?
        } else {
            1
        };

        let mut modified_count = 0;
        let mut item_stack = parsed_stack.clone();
        item_stack.item_count = count as u8;

        for target in &targets {
            if set_slot(target.as_ref(), mojang_slot, &item_stack) {
                modified_count += 1;
            }
        }

        if modified_count == 0 {
            return Err(ERROR_NO_SUCH_SLOT
                .create_without_context(TextComponent::text(mojang_slot.to_string())));
        }

        let item_name = item.registry_key;
        let msg = if targets.len() == 1 {
            TextComponent::translate_cross(
                translation::java::COMMANDS_ITEM_ENTITY_SET_SUCCESS_SINGLE,
                translation::java::COMMANDS_ITEM_ENTITY_SET_SUCCESS_SINGLE,
                [
                    targets[0].as_ref().get_display_name(),
                    TextComponent::text("[")
                        .add_child(parsed_stack.translated_name())
                        .add_child(TextComponent::text("]"))
                        .hover_event(HoverEvent::ShowItem {
                            id: item_name.to_string().into(),
                            count: Some(count),
                            components: None,
                        }),
                ],
            )
        } else {
            TextComponent::translate_cross(
                translation::java::COMMANDS_ITEM_ENTITY_SET_SUCCESS_MULTIPLE,
                translation::java::COMMANDS_ITEM_ENTITY_SET_SUCCESS_MULTIPLE,
                [
                    TextComponent::text(modified_count.to_string()),
                    TextComponent::text("[")
                        .add_child(parsed_stack.translated_name())
                        .add_child(TextComponent::text("]"))
                        .hover_event(HoverEvent::ShowItem {
                            id: item_name.to_string().into(),
                            count: Some(count),
                            components: None,
                        }),
                ],
            )
        };
        context.source.send_feedback(msg, true);

        Ok(modified_count)
    }
}

fn slots_argument() -> RequiredArgumentBuilder {
    argument(
        "slots",
        ClientParsed::new(
            SlotArgumentType,
            JavaClientArgumentType::SlotSource {
                context: context_key_set::COMMAND_SLOT_SOURCE,
            },
        ),
    )
}

fn block_item_node() -> RequiredArgumentBuilder {
    argument("item", ItemStackArgumentType)
        .executes(BlockReplaceExecutor { has_count: false })
        .then(
            argument("count", IntegerArgumentType::new(1, 99))
                .executes(BlockReplaceExecutor { has_count: true }),
        )
}

fn entity_item_node() -> RequiredArgumentBuilder {
    argument("item", ItemStackArgumentType)
        .executes(EntityReplaceExecutor { has_count: false })
        .then(
            argument("count", IntegerArgumentType::new(1, 99))
                .executes(EntityReplaceExecutor { has_count: true }),
        )
}

pub fn register(dispatcher: &mut CommandDispatcher, registry: &PermissionRegistry) {
    registry.register_permission_or_panic(Permission::new(
        PERMISSION,
        DESCRIPTION,
        PermissionDefault::Op(PermissionLvl::Two),
    ));

    let block_node = literal("block").then(
        argument("target", BlockPosArgumentType)
            .then(slots_argument().then(literal("with").then(block_item_node()))),
    );

    let entity_node = literal("entity").then(
        argument("target", EntityArgumentType::Entities)
            .then(slots_argument().then(literal("with").then(entity_item_node()))),
    );

    let modifier = |is_block| {
        slots_argument().then(
            argument("modifier", IdentifierArgumentType)
                .suggests(ModifierSuggestions)
                .executes(ModifyExecutor { is_block }),
        )
    };
    let modify_block = argument("target", BlockPosArgumentType).then(modifier(true));
    let modify_entity = argument("target", EntityArgumentType::Entities).then(modifier(false));
    let modify = literal("modify")
        .then(literal("block").then(modify_block))
        .then(literal("entity").then(modify_entity));

    dispatcher.register(
        command("item", DESCRIPTION)
            .requires(PERMISSION)
            .then(literal("replace").then(block_node).then(entity_node))
            .then(modify),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_item_modifier_keeps_what_it_does_not_change() {
        use pumpkin_data::item::Item;

        let mut sword = ItemStack::new(1, &Item::IRON_SWORD);
        sword.set_damage(7);
        let modifier = serde_json::json!([{
            "function": "minecraft:set_enchantments",
            "enchantments": { "minecraft:sharpness": 2 },
        }]);
        let changed = modify_item(&modifier, sword, &LootContextParameters::default());
        let sharpness = &pumpkin_data::Enchantment::SHARPNESS;
        assert_eq!(changed.get_enchantment_level(sharpness), 2);
        assert_eq!((changed.get_damage(), changed.item_count), (7, 1));
    }
}
