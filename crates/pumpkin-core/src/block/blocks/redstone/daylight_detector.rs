use std::sync::Arc;

use pumpkin_data::BlockState;
use pumpkin_data::game_event::GameEvent;
use pumpkin_macros::pumpkin_block;
use pumpkin_util::math::{cos, position::BlockPos};
use pumpkin_world::world::BlockFlags;

use crate::block::{
    BlockActionResult, BlockBehaviour, BrokenArgs, EmitsRedstonePowerArgs, GetRedstonePowerArgs,
    NormalUseArgs,
};
use crate::world::World;
use crate::world::game_event::GameEventContext;

type DaylightDetectorProperties = pumpkin_data::block_properties::DaylightDetectorLikeProperties;

#[pumpkin_block("minecraft:daylight_detector")]
pub struct DaylightDetectorBlock;

impl BlockBehaviour for DaylightDetectorBlock {
    fn broken(&self, args: BrokenArgs<'_>) {
        args.world.remove_block_entity(args.position);
    }

    fn normal_use(&self, args: NormalUseArgs<'_>) -> BlockActionResult {
        if !args.player.may_build() {
            return BlockActionResult::Pass;
        }

        let state = args.world.get_block_state(args.position);
        let mut props = DaylightDetectorProperties::from_state_id(state.id);
        props.inverted = !props.inverted;

        let new_state = props.to_state_id(args.block);
        args.world
            .set_block_state(args.position, new_state, BlockFlags::NOTIFY_LISTENERS);
        args.world.emit_game_event_with_context(
            GameEvent::BlockChange.name(),
            args.position.to_centered_f64(),
            &GameEventContext::new(
                Some(args.player.as_ref()),
                Some(BlockState::from_id(new_state)),
            ),
        );

        Self::update_signal_strength(args.world, args.position);

        BlockActionResult::Success
    }

    fn get_weak_redstone_power(&self, args: GetRedstonePowerArgs<'_>) -> u8 {
        let props = DaylightDetectorProperties::from_state_id(args.state.id);
        props.power
    }

    fn emits_redstone_power(&self, _args: EmitsRedstonePowerArgs<'_>) -> bool {
        true
    }
}

impl DaylightDetectorBlock {
    #[must_use]
    pub fn calculate_signal_strength(
        effective_sky_brightness: i32,
        sun_angle_radians: f32,
        is_inverted: bool,
    ) -> u8 {
        let mut target = effective_sky_brightness;
        let mut sun_angle = sun_angle_radians;
        if is_inverted {
            target = 15 - target;
        } else if target > 0 {
            let offset = if sun_angle < std::f32::consts::PI {
                0.0
            } else {
                std::f32::consts::PI * 2.0
            };
            sun_angle += (offset - sun_angle) * 0.2;
            target = ((target as f32 * cos(sun_angle)) + 0.5).floor() as i32;
        }

        target.clamp(0, 15) as u8
    }

    pub fn update_signal_strength(world: &Arc<World>, block_pos: &BlockPos) {
        let (block, state) = world.get_block_and_state(block_pos);
        let mut props = DaylightDetectorProperties::from_state_id(state.id);

        let target = Self::calculate_signal_strength(
            world.get_effective_sky_brightness(block_pos),
            world.get_sun_angle(block_pos),
            props.inverted,
        );

        if props.power != target {
            props.power = target;
            let new_state = props.to_state_id(block);
            world.set_block_state(block_pos, new_state, BlockFlags::NOTIFY_ALL);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};

    use pumpkin_data::{Block, BlockDirection, dimension::Dimension};
    use pumpkin_util::math::{position::BlockPos, vector2::Vector2, vector3::Vector3};
    use pumpkin_world::{chunk::ChunkData, world::BlockFlags};

    use super::{DaylightDetectorBlock, DaylightDetectorProperties};
    use crate::block::{BlockBehaviour, BlockHitResult, NormalUseArgs};
    use crate::entity::ai::test_support;
    use crate::entity::player::Player;
    use crate::plugin::{
        BoxFuture, EventRwHandler,
        api::events::{EventPriority, world::generic_game::GenericGameEvent},
    };
    use crate::server::Server;
    use crate::world::calculate_celestial_angle;

    struct ReadsAbilities {
        player: Arc<Player>,
        readable: Arc<AtomicBool>,
    }

    impl EventRwHandler<GenericGameEvent> for ReadsAbilities {
        fn handle<'a>(
            &'a self,
            _server: &'a Arc<Server>,
            _event: &'a mut GenericGameEvent,
        ) -> BoxFuture<'a, ()> {
            Box::pin(async move {
                self.readable
                    .store(self.player.abilities.try_lock().is_ok(), Ordering::Relaxed);
            })
        }
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn toggling_leaves_player_abilities_readable_for_plugins()
    -> Result<(), Box<dyn std::error::Error>> {
        let folder = tempfile::tempdir()?;
        let server = test_support::server(&folder).await?;
        let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
        world
            .level
            .loaded_chunks
            .insert(Vector2::new(0, 0), ChunkData::empty_sync(0, 0));
        let position = BlockPos::new(8, 64, 8);
        world.set_block_state(
            &position,
            Block::DAYLIGHT_DETECTOR.default_state.id,
            BlockFlags::NOTIFY_LISTENERS,
        );
        let (player, _peer) = test_support::java_sound_recipient(&server, &world, "Tinkerer")?;
        let readable = Arc::new(AtomicBool::new(false));
        server
            .plugin_manager
            .register_blocking::<GenericGameEvent, _>(
                Arc::new(ReadsAbilities {
                    player: player.clone(),
                    readable: readable.clone(),
                }),
                EventPriority::Normal,
                None,
            );

        DaylightDetectorBlock.normal_use(NormalUseArgs {
            server: &server,
            world: &world,
            block: &Block::DAYLIGHT_DETECTOR,
            position: &position,
            player: &player,
            hit: &BlockHitResult {
                face: &BlockDirection::Up,
                cursor_pos: &Vector3::new(0.5, 0.375, 0.5),
            },
        });

        assert!(readable.load(Ordering::Relaxed));
        let state = world.get_block_state(&position);
        assert!(DaylightDetectorProperties::from_state_id(state.id).inverted);
        server.shutdown().await;
        Ok(())
    }

    #[test]
    fn daylight_detector_matches_vanilla_day_cycle_and_shade() {
        // Outputs from vanilla 26.3 DaylightDetectorBlock.updateSignalStrength.
        for (time, sky_brightness, normal, inverted) in [
            (0, 15, 7, 0),
            (6000, 15, 15, 0),
            (12000, 15, 7, 0),
            (18000, 4, 0, 11),
            (6000, 0, 0, 15),
            (6000, 5, 5, 10),
            (6000, 10, 10, 5),
        ] {
            let angle = calculate_celestial_angle(time) * 360.0 * (std::f32::consts::PI / 180.0);
            for (is_inverted, expected) in [(false, normal), (true, inverted)] {
                assert_eq!(
                    DaylightDetectorBlock::calculate_signal_strength(
                        sky_brightness,
                        angle,
                        is_inverted,
                    ),
                    expected,
                    "time={time}, sky={sky_brightness}, inverted={is_inverted}",
                );
            }
        }
    }

    #[test]
    fn daylight_detector_matches_vanilla_cosine_rounding_boundaries() {
        // Vanilla's Mth.cos lookup changes the rounding boundary on both sides of noon.
        for (time, sky_brightness, expected) in [
            (2446, 15, 12),
            (2447, 15, 12),
            (2448, 15, 13),
            (7821, 13, 13),
            (7822, 13, 13),
            (7823, 13, 12),
        ] {
            let angle = calculate_celestial_angle(time) * 360.0 * (std::f32::consts::PI / 180.0);
            assert_eq!(
                DaylightDetectorBlock::calculate_signal_strength(sky_brightness, angle, false),
                expected,
                "time={time}, sky={sky_brightness}",
            );
        }
    }
}
