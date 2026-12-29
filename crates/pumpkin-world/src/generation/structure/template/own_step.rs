//! Steps of mods for the blocks of structures.
//!
//! A list of processors uses one by its name:
//!
//! ```json
//! {"processor_type": "lamps:glow", "blocks": ["minecraft:torch", "lamps:lamp"], "config": 3}
//! ```
use super::processor::{RawOutputState, StructureProcessor, resolve_output_state};
use pumpkin_data::BlockState;
use pumpkin_util::math::vector3::Vector3;
use std::fmt::Debug;
use std::sync::{Arc, LazyLock};

/// What the code of a mod hears about one block.
#[derive(Clone, Copy, Debug)]
pub struct OwnStep {
    pub config: i32,
    /// Where the block goes.
    pub position: Vector3<i32>,
    /// Which of the listed blocks this is, or -1.
    pub block: i32,
    /// Which of the listed blocks is in that place now, or -1.
    pub place: i32,
    /// A number to make choices with. It is the same each time this place is made.
    pub random: i64,
}

/// Code that says which of the listed blocks comes there. -1 keeps the block and -2 leaves it out.
/// It runs on the threads that make chunks.
pub trait OwnProcessor: Debug + Send + Sync {
    fn choose(&self, step: OwnStep) -> i32;
}

static OWN: LazyLock<dashmap::DashMap<String, Arc<dyn OwnProcessor>>> =
    LazyLock::new(dashmap::DashMap::new);

/// Lets lists of processors use the code. Call it before data packs are loaded.
pub fn register_own_processor(name: &str, code: Arc<dyn OwnProcessor>) {
    OWN.insert(name.to_owned(), code);
}

/// A step in a list of processors.
#[derive(Clone, Debug)]
pub struct OwnUse {
    code: Arc<dyn OwnProcessor>,
    blocks: Vec<&'static BlockState>,
    config: i32,
}

/// Fails if no mod has the step, or if a listed block does not exist.
pub(super) fn read(
    name: &str,
    blocks: &[RawOutputState],
    config: i32,
) -> Option<StructureProcessor> {
    let code = OWN.get(name)?.value().clone();
    let blocks = blocks.iter().map(resolve_output_state);
    Some(StructureProcessor::Own(OwnUse {
        code,
        blocks: blocks.collect::<Option<_>>()?,
        config,
    }))
}

impl OwnUse {
    pub(super) fn process(
        &self,
        position: Vector3<i32>,
        state: &'static BlockState,
        place: &'static BlockState,
        random: i64,
    ) -> Option<&'static BlockState> {
        let number = |state: &BlockState| {
            let block = state.id.to_block_id();
            let mut blocks = self.blocks.iter();
            let index = blocks.position(|other| other.id.to_block_id() == block);
            index.and_then(|index| index.try_into().ok()).unwrap_or(-1)
        };
        let choice = self.code.choose(OwnStep {
            config: self.config,
            position,
            block: number(state),
            place: number(place),
            random,
        });
        if choice == -2 {
            return None;
        }
        let chosen = usize::try_from(choice).ok();
        Some(
            chosen
                .and_then(|index| self.blocks.get(index))
                .map_or(state, |state| *state),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::super::register_dynamic_processor_list;
    use super::*;
    use pumpkin_data::{Block, BlockStateId};
    use pumpkin_nbt::compound::NbtCompound;
    use pumpkin_util::HeightMap;

    #[derive(Debug)]
    struct Swap;

    impl OwnProcessor for Swap {
        fn choose(&self, step: OwnStep) -> i32 {
            match step.block {
                0 => step.config,
                1 => -2,
                _ => -1,
            }
        }
    }

    struct Nothing;

    impl super::super::BlockPlacer for Nothing {
        fn get_block_state(&self, _: &Vector3<i32>) -> BlockStateId {
            Block::AIR.default_state.id
        }
        fn set_block_state(&mut self, _: &Vector3<i32>, _: &BlockState) {}
        fn add_block_entity(&mut self, _: NbtCompound) {}
        fn get_height(&self, _: HeightMap, _: i32, _: i32) -> Option<i32> {
            None
        }
    }

    #[test]
    fn mods_have_their_own_steps() -> Result<(), Box<dyn std::error::Error>> {
        register_own_processor("lamps:swap", Arc::new(Swap));
        let list = |name: &str| {
            let text = r#"{"processors": [{"processor_type": "NAME", "config": 2,
                "blocks": ["minecraft:torch", "minecraft:dirt", "minecraft:lantern"]}]}"#;
            register_dynamic_processor_list("lamps:own_step", &text.replace("NAME", name))
        };
        assert!(list("lamps:other").is_err());
        assert!(list("minecraft:rule").is_err());
        let steps = list("lamps:swap")?;
        let step = steps.first().ok_or("step")?;
        let place = |block: &'static Block| {
            let made = step.process(&Nothing, Vector3::new(1, 2, 3), block.default_state);
            made.map(|state| state.id)
        };
        assert_eq!(place(&Block::TORCH), Some(Block::LANTERN.default_state.id));
        assert_eq!(place(&Block::DIRT), None);
        assert_eq!(place(&Block::STONE), Some(Block::STONE.default_state.id));
        Ok(())
    }
}
