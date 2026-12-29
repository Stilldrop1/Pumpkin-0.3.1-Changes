use crate::mods::hooks::Call;
use crate::mods::questions::{self, SPAWNER_RUNNING};
use crate::world::World;
use pumpkin_util::math::position::BlockPos;

pub mod cat_spawner;
pub mod natural_spawner;
pub mod pack_rules;
pub mod patrol_spawner;
pub mod phantom_spawner;
pub mod village_siege;
pub mod wandering_trader_spawner;

/// Whether mods let the mobs of this spawner come here.
pub(crate) fn may_run(world: &World, spawner: &str, position: BlockPos) -> bool {
    let data = |data: Call| data.with(&spawner.to_owned()).with(&position);
    questions::decide(world, SPAWNER_RUNNING, data, true)
}
