//! What blocks become when a tool is used on them.
//!
//! Packs can add to this with the data map `pumpkin:transformables` of blocks. A block has a value
//! for each ability, such as `{"axe_strip": "minecraft:stripped_oak_log"}`. Instead of a block
//! this can be a rule or a list of rules, of which the first that fits is used. `null` means that
//! the tool does nothing.
use super::items::axe;
use crate::entity::player::Player;
use crate::mods::Answer;
use crate::mods::questions::{TOOL_USING, ask};
use pumpkin_data::abilities::Ability;
use pumpkin_data::block_transformer::{
    AXE, BlockTransformer, BlockTransformerEntry, HOE, SHOVEL, get_previous_weathering, get_unwaxed,
};
use pumpkin_data::data_component_impl::BlockTransformerImpl;
use pumpkin_data::item_stack::ItemStack;
use pumpkin_data::sound::Sound;
use pumpkin_data::tag::RegistryKey;
use pumpkin_data::{Block, BlockDirection, BlockStateId, data_maps};
use pumpkin_util::math::position::BlockPos;
use pumpkin_util::math::vector3::Vector3;
use serde::Deserialize;
use std::collections::BTreeMap;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Tool {
    Axe,
    Hoe,
    Shovel,
}

pub struct Change {
    pub new_state_id: BlockStateId,
    pub target_block: &'static Block,
    pub entry: BlockTransformerEntry,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Rules {
    Block(String),
    One(Rule),
    Many(Vec<Rule>),
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Rule {
    block: String,
    /// What the old block has to have.
    #[serde(default)]
    when: BTreeMap<String, String>,
    /// What the new block gets. Everything else comes from the old one.
    #[serde(default)]
    properties: BTreeMap<String, String>,
    sound: Option<String>,
}

impl Tool {
    const fn vanilla(self) -> &'static BlockTransformer {
        match self {
            Self::Axe => &AXE,
            Self::Hoe => &HOE,
            Self::Shovel => &SHOVEL,
        }
    }

    pub const fn abilities(self) -> &'static [Ability] {
        match self {
            Self::Axe => &[Ability::AxeStrip, Ability::AxeScrape, Ability::AxeWaxOff],
            Self::Hoe => &[Ability::HoeTill],
            Self::Shovel => &[Ability::ShovelFlatten],
        }
    }

    /// What changes a block in the game without packs.
    const fn ability(self, block: &Block) -> Ability {
        match self {
            Self::Hoe => Ability::HoeTill,
            Self::Shovel => Ability::ShovelFlatten,
            Self::Axe if get_previous_weathering(block.id).is_some() => Ability::AxeScrape,
            Self::Axe if get_unwaxed(block.id).is_some() => Ability::AxeWaxOff,
            Self::Axe => Ability::AxeStrip,
        }
    }
}

/// A vanilla block that shows how the tool sounds and where it can be used.
const fn example(ability: Ability) -> &'static Block {
    match ability {
        Ability::AxeScrape => &Block::EXPOSED_COPPER,
        Ability::AxeWaxOff => &Block::WAXED_COPPER_BLOCK,
        Ability::HoeTill | Ability::ShovelFlatten => &Block::DIRT,
        _ => &Block::OAK_LOG,
    }
}

impl Rule {
    fn fits(&self, block: &Block, state: BlockStateId) -> bool {
        self.when.iter().all(|(key, value)| {
            let wanted = block.parse_property(key, value).ok();
            wanted.is_some_and(|wanted| block.with_property(state, wanted) == Some(state))
        })
    }

    fn change(
        &self,
        block: &Block,
        state: BlockStateId,
        mut entry: BlockTransformerEntry,
    ) -> Option<Change> {
        let target_block = Block::from_name(&self.block)?;
        let properties = self.properties.iter();
        let properties =
            properties.filter_map(|(key, value)| target_block.parse_property(key, value).ok());
        let properties: Vec<_> = properties.collect();
        let state = target_block.with_properties_of(block, state);
        if let Some(sound) = &self.sound {
            entry.sound = Sound::from_name(sound.strip_prefix("minecraft:").unwrap_or(sound));
        }
        Some(Change {
            new_state_id: target_block.apply_properties(state, &properties),
            target_block,
            entry,
        })
    }
}

/// What packs make of a block. The ability is added to `decided` if they say anything about it.
fn from_packs(
    tool: Tool,
    ability: Ability,
    block: &Block,
    state: BlockStateId,
    face: BlockDirection,
    around: &impl Fn(i8, i8, i8) -> &'static Block,
    decided: &mut Vec<Ability>,
) -> Option<Change> {
    let map = "pumpkin:transformables";
    let rules = data_maps::value(RegistryKey::Block, map, block.id.as_u16())?;
    let rules = rules.get(ability.name())?.clone();
    decided.push(ability);
    let rules = match serde_json::from_value(rules) {
        Ok(Rules::Block(block)) => vec![Rule {
            block,
            when: BTreeMap::new(),
            properties: BTreeMap::new(),
            sound: None,
        }],
        Ok(Rules::One(rule)) => vec![rule],
        Ok(Rules::Many(rules)) => rules,
        Err(_) => return None,
    };
    let example = example(ability);
    let usual = tool
        .vanilla()
        .transform(example, example.default_state.id, face, &|x, y, z| {
            if (x, y, z) == (0, 0, 0) {
                example
            } else {
                around(x, y, z)
            }
        });
    let rule = rules.iter().find(|rule| rule.fits(block, state));
    rule?.change(block, state, *usual?.entry)
}

fn find(
    tool: Tool,
    stack: &ItemStack,
    block: &Block,
    state: BlockStateId,
    face: BlockDirection,
    around: &impl Fn(i8, i8, i8) -> &'static Block,
) -> Option<(Ability, Change)> {
    let own = stack
        .get_data_component::<BlockTransformerImpl>()
        .and_then(BlockTransformerImpl::get_transformer);
    let can = |ability| own.is_some() || stack.item.can(ability);
    let mut decided = Vec::new();
    for &ability in tool.abilities() {
        if !can(ability) || stack.item.lacks(ability) {
            continue;
        }
        let change = from_packs(tool, ability, block, state, face, around, &mut decided);
        if let Some(change) = change {
            return Some((ability, change));
        }
    }
    let ability = tool.ability(block);
    if !can(ability) || stack.item.lacks(ability) || decided.contains(&ability) {
        return None;
    }
    let transformer = own.unwrap_or_else(|| tool.vanilla());
    let result = if tool == Tool::Axe {
        axe::transform(transformer, block, state, face, around)
    } else {
        transformer.transform(block, state, face, around)
    }?;
    let change = Change {
        new_state_id: result.new_state_id,
        target_block: result.target_block,
        entry: *result.entry,
    };
    Some((ability, change))
}

/// What the tool makes of the block here, if packs and mods agree.
pub fn change(
    tool: Tool,
    stack: &ItemStack,
    player: &Player,
    position: BlockPos,
    face: BlockDirection,
) -> Option<Change> {
    let world = player.world();
    let (block, state) = world.get_block_and_state_id(&position);
    let around = |x: i8, y: i8, z: i8| {
        let offset = Vector3::new(i32::from(x), i32::from(y), i32::from(z));
        world.get_block(&position.offset(offset))
    };
    let (ability, mut change) = find(tool, stack, block, state, face, &around)?;
    let (answer, state) = ask(
        &world,
        TOOL_USING,
        |data| {
            let data = data.with(player).with(&position).with(&state);
            data.with(&ability.name().to_owned())
        },
        change.new_state_id,
    );
    if answer == Answer::No {
        return None;
    }
    change.new_state_id = state;
    change.target_block = state.to_block();
    Some(change)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entity::ai::test_support::{load_pack, server};
    use pumpkin_data::item::Item;
    use serde_json::json;

    #[tokio::test]
    async fn packs_change_what_tools_do() -> Result<(), Box<dyn std::error::Error>> {
        let folder = tempfile::tempdir()?;
        let server = server(&folder).await?;
        let load = |values: serde_json::Value| {
            let map = "pumpkin/data_maps/block/transformables.json";
            load_pack(&server, &[(map, json!({ "values": values }))])
        };
        let on = |tool, item, block: &'static Block, above: &'static Block| {
            let stack = ItemStack::new(1, item);
            let state = block.default_state.id;
            let around = |x, y, z| if (x, y, z) == (0, 0, 0) { block } else { above };
            let found = find(tool, &stack, block, state, BlockDirection::Up, &around);
            found.map(|(ability, change)| (ability, change.target_block, change.entry.sound))
        };
        let air = &Block::AIR;
        let axe = |block| on(Tool::Axe, &Item::IRON_AXE, block, air);
        let bricks = &Block::NETHER_BRICKS;
        assert!(axe(bricks).is_none());
        load(json!({
            "nether_bricks": {
                "axe_strip": "minecraft:cracked_nether_bricks",
                "hoe_till": [
                    {"block": "stone", "when": {"lit": "true"}},
                    {"block": "netherrack", "sound": "minecraft:entity.cow.ambient"}
                ]
            },
            "crimson_stem": {"axe_strip": null}
        }))?;
        let strip = Ability::AxeStrip;
        let cracked = &Block::CRACKED_NETHER_BRICKS;
        assert_eq!(
            axe(bricks),
            Some((strip, cracked, Some(Sound::ItemAxeStrip)))
        );
        assert!(axe(&Block::CRIMSON_STEM).is_none());
        assert_eq!(axe(&Block::OAK_LOG).ok_or("no log")?.0, strip);
        assert_eq!(
            axe(&Block::EXPOSED_COPPER).ok_or("no copper")?.0,
            Ability::AxeScrape
        );
        assert!(on(Tool::Axe, &Item::STICK, bricks, air).is_none());
        let hoe = |above| on(Tool::Hoe, &Item::IRON_HOE, bricks, above);
        let (_, target, sound) = hoe(air).ok_or("not tilled")?;
        assert_eq!(
            (target, sound),
            (&Block::NETHERRACK, Sound::from_name("entity.cow.ambient"))
        );
        assert!(hoe(&Block::STONE).is_none());

        load(json!({"nether_bricks": {"axe_strip": "stone"}}))?;
        assert_eq!(axe(bricks).ok_or("not changed")?.1, &Block::STONE);
        assert!(hoe(air).is_none());
        server.shutdown().await;
        Ok(())
    }
}
