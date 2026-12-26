use super::{Controls, Goal, to_goal_ticks};

use crate::entity::ai::pathfinder::NavigatorGoal;
use crate::entity::{ai::goal::ParentHandle, mob::Mob};
use crate::plugin::api::events::entity::entity_target_block::EntityTargetBlockEvent;
use crate::world::World;
use pumpkin_util::math::position::BlockPos;
use pumpkin_util::math::vector3::Vector3;
use rand::RngExt;

const GIVE_UP_TICKS: i32 = 1200;
const STAY_TICKS: i32 = 1200;
const INTERVAL_TICKS: i32 = 200;

/// Mirrors vanilla Minecraft's `net.minecraft.world.entity.ai.goal.MoveToBlockGoal`.
pub struct MoveToTargetPosGoal<M: MoveToTargetPos> {
    goal_control: Controls,
    pub move_to_target_pos: ParentHandle<M>,
    pub speed: f64,
    pub cooldown: i32,
    pub trying_time: i32,
    pub safe_waiting_time: i32,
    pub target_pos: BlockPos,
    pub reached: bool,
    pub range: i32,
    pub max_y_difference: i32,
    pub lowest_y: i32,
}

impl<M: MoveToTargetPos> MoveToTargetPosGoal<M> {
    #[must_use]
    pub fn new(
        move_to_target_pos: ParentHandle<M>,
        speed: f64,
        range: i32,
        max_y_difference: i32,
    ) -> Self {
        Self {
            goal_control: Controls::MOVE | Controls::JUMP,
            move_to_target_pos,
            speed,
            cooldown: 0,
            trying_time: 0,
            safe_waiting_time: 0,
            target_pos: BlockPos::new(0, 0, 0),
            reached: false,
            range,
            max_y_difference,
            lowest_y: 0,
        }
    }

    #[must_use]
    pub fn with_default(move_to_target_pos: ParentHandle<M>, speed: f64, range: i32) -> Self {
        Self::new(move_to_target_pos, speed, range, 1)
    }

    pub fn get_interval(mob: &dyn Mob) -> i32 {
        to_goal_ticks(INTERVAL_TICKS + mob.get_random().random_range(0..INTERVAL_TICKS))
    }

    pub fn find_target_pos(&mut self, mob: &dyn Mob) -> bool {
        let block_pos = mob.get_entity().block_pos.load();
        let mut block_pos_mut = BlockPos::new(0, 0, 0);
        let world = mob.get_entity().world.load_full();

        let mut k = self.lowest_y;
        while k <= self.max_y_difference {
            for l in 0..self.range {
                let mut m = 0;
                while m <= l {
                    let mut n = if m < l && m > -l { l } else { 0 };
                    while n <= l {
                        block_pos_mut.0.x = block_pos.0.x + m;
                        block_pos_mut.0.y = block_pos.0.y + k - 1;
                        block_pos_mut.0.z = block_pos.0.z + n;
                        let can_target =
                            self.move_to_target_pos
                                .get()
                                .is_some_and(|move_to_target_pos| {
                                    move_to_target_pos.is_target_pos(&world, block_pos_mut)
                                });

                        if mob
                            .get_mob_entity()
                            .is_in_position_target_range_pos(&block_pos_mut)
                            && can_target
                            && !world.cancelled_by_plugin(|| {
                                EntityTargetBlockEvent::new(
                                    mob.get_entity().entity_id,
                                    block_pos_mut,
                                )
                            })
                        {
                            self.target_pos = block_pos_mut;
                            return true;
                        }

                        n = if n > 0 { -n } else { 1 - n };
                    }
                    m = if m > 0 { -m } else { 1 - m };
                }
            }
            k = if k > 0 { -k } else { 1 - k };
        }

        false
    }

    #[must_use]
    pub fn get_target_pos(&self) -> BlockPos {
        self.move_to_target_pos.get().map_or_else(
            || self.target_pos.up(),
            |m| m.get_move_to_target(self.target_pos),
        )
    }

    #[must_use]
    pub const fn is_reached_target(&self) -> bool {
        self.reached
    }

    pub fn move_mob_to_block(&self, mob: &dyn Mob) {
        let target = self.target_pos.up();
        let steered = mob.get_mob_entity().steered();
        let mut navigator = steered.navigator();

        navigator.set_progress(NavigatorGoal {
            current_progress: mob.get_entity().pos.load(),
            destination: Vector3::new(
                target.0.x as f64 + 0.5,
                target.0.y as f64,
                target.0.z as f64 + 0.5,
            ),
            speed: self.speed,
        });
    }
}

// Contains overridable functions
pub trait MoveToTargetPos: Send + Sync {
    fn is_target_pos(&self, world: &World, block_pos: BlockPos) -> bool;

    fn get_move_to_target(&self, target_pos: BlockPos) -> BlockPos {
        target_pos.up()
    }

    fn get_desired_distance_to_target(&self) -> f64 {
        1.0
    }

    fn should_recalculate_path(&self, trying_time: i32) -> bool {
        trying_time % 40 == 0
    }

    fn next_start_tick(&self, mob: &dyn Mob) -> i32
    where
        Self: Sized,
    {
        MoveToTargetPosGoal::<Self>::get_interval(mob)
    }
}

impl<M: MoveToTargetPos> Goal for MoveToTargetPosGoal<M> {
    fn can_start(&mut self, mob: &dyn Mob) -> bool {
        if self.cooldown > 0 {
            self.cooldown -= 1;
            return false;
        }
        self.cooldown = self.move_to_target_pos.get().map_or_else(
            || Self::get_interval(mob),
            |move_to_target_pos| move_to_target_pos.next_start_tick(mob),
        );
        self.find_target_pos(mob)
    }

    fn should_continue(&mut self, mob: &dyn Mob) -> bool {
        let world = mob.get_entity().world.load_full();
        let can_target = self
            .move_to_target_pos
            .get()
            .is_some_and(|move_to_target_pos| {
                move_to_target_pos.is_target_pos(&world, self.target_pos)
            });
        self.trying_time >= -self.safe_waiting_time
            && self.trying_time <= GIVE_UP_TICKS
            && can_target
    }

    fn start(&mut self, mob: &dyn Mob) {
        self.move_mob_to_block(mob);
        self.trying_time = 0;
        let bound = mob.get_random().random_range(0..STAY_TICKS) + STAY_TICKS;
        self.safe_waiting_time = mob.get_random().random_range(0..bound) + STAY_TICKS;
    }

    fn tick(&mut self, mob: &dyn Mob) {
        let target = self.get_target_pos();
        let target_center = Vector3::new(
            target.0.x as f64 + 0.5,
            target.0.y as f64 + 0.5,
            target.0.z as f64 + 0.5,
        );
        let Some(move_to_target_pos) = self.move_to_target_pos.get() else {
            return;
        };
        let desired_distance = move_to_target_pos.get_desired_distance_to_target();

        if target_center.squared_distance_to_vec(&mob.get_entity().pos.load())
            < desired_distance * desired_distance
        {
            self.reached = true;
            self.trying_time -= 1;
        } else {
            self.reached = false;
            self.trying_time += 1;
            if move_to_target_pos.should_recalculate_path(self.trying_time) {
                let steered = mob.get_mob_entity().steered();
                let mut navigator = steered.navigator();

                navigator.set_progress(NavigatorGoal {
                    current_progress: mob.get_entity().pos.load(),
                    destination: Vector3::new(
                        target.0.x as f64 + 0.5,
                        target.0.y as f64,
                        target.0.z as f64 + 0.5,
                    ),
                    speed: self.speed,
                });
            }
        }
    }

    fn should_run_every_tick(&self) -> bool {
        true
    }

    fn controls(&self) -> Controls {
        self.goal_control
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex, PoisonError};

    use pumpkin_data::{Block, dimension::Dimension, entity::EntityType};
    use pumpkin_world::{chunk::ChunkData, world::BlockFlags};

    use super::*;
    use crate::{
        entity::r#type::from_type,
        plugin::{BoxFuture, EventPriority, EventRwHandler},
        server::Server,
        test_support::TestServer,
    };

    struct Gold;

    impl MoveToTargetPos for Gold {
        fn is_target_pos(&self, world: &World, block_pos: BlockPos) -> bool {
            world.get_block(&block_pos) == &Block::GOLD_BLOCK
        }
    }

    /// Cancels the first block and remembers all of them.
    struct Targets(Mutex<Vec<(i32, BlockPos)>>);

    impl EventRwHandler<EntityTargetBlockEvent> for Targets {
        fn handle<'a>(
            &'a self,
            _: &'a Arc<Server>,
            event: &'a mut EntityTargetBlockEvent,
        ) -> BoxFuture<'a, ()> {
            Box::pin(async move {
                let mut seen = self.0.lock().unwrap_or_else(PoisonError::into_inner);
                event.cancelled = seen.is_empty();
                seen.push((event.entity_id, event.block_pos));
            })
        }
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_plugin_can_stop_a_mob_from_targeting_a_block()
    -> Result<(), Box<dyn std::error::Error>> {
        static GOLD: Gold = Gold;
        let server = TestServer::new();
        let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
        let (near, far) = (BlockPos::new(8, 63, 8), BlockPos::new(11, 63, 8));
        world
            .level
            .loaded_chunks
            .insert(near.chunk_position(), ChunkData::empty_sync(0, 0));
        for pos in [near, far] {
            world.set_block_state(
                &pos,
                Block::GOLD_BLOCK.default_state.id,
                BlockFlags::empty(),
            );
        }
        let cat = from_type(
            &EntityType::CAT,
            Vector3::new(8.5, 64.0, 8.5),
            &world,
            uuid::Uuid::new_v4(),
        );
        let mob = cat.get_mob().ok_or("a cat is a mob")?;
        let mut goal = MoveToTargetPosGoal::new(ParentHandle::from_static(&GOLD), 1.0, 8, 1);
        assert!(goal.find_target_pos(mob));
        assert_eq!(goal.target_pos, near);

        let targets = Arc::new(Targets(Mutex::default()));
        server
            .plugin_manager
            .register_blocking(targets.clone(), EventPriority::Normal, None);
        assert!(goal.find_target_pos(mob));
        assert_eq!(goal.target_pos, far);
        let id = cat.get_entity().entity_id;
        let seen = targets.0.lock().unwrap_or_else(PoisonError::into_inner);
        assert_eq!(*seen, [(id, near), (id, far)]);
        Ok(())
    }
}
