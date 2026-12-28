pub mod armor_stand;
pub mod cushion;
pub mod display;
pub mod end_crystal;
pub mod item_frame;
pub mod leash_knot;
pub mod mannequin;
pub mod painting;

fn attachment_ignores_explosion(
    explosion: &crate::world::Explosion<'_>,
    world: &crate::world::World,
) -> bool {
    explosion
        .source()
        .is_some_and(|source| source.get_entity().is_in_water())
        || !explosion.should_affect_blocklike_entities(world)
}

use super::{Entity, EntityBase};
use crate::world::World;
use crate::world::game_event::GameEventContext;
use pumpkin_data::entity::EntityType;
use pumpkin_data::game_event::GameEvent;
use std::sync::{Arc, OnceLock};

pub(crate) struct LastDamage {
    pub(crate) cause: Option<Arc<dyn EntityBase>>,
    pub(crate) time: i64,
}

fn mob_damage_blocked(entity: &super::Entity, cause: Option<&dyn EntityBase>) -> bool {
    cause.is_some_and(|entity| entity.get_mob().is_some())
        && !entity
            .world
            .load()
            .level_info
            .load()
            .game_rules
            .mob_griefing
}

fn kill_with_damage(
    source: &dyn EntityBase,
    damage: &OnceLock<LastDamage>,
    cause: Option<&dyn EntityBase>,
) -> bool {
    let entity = source.get_entity();
    let world = entity.world.load_full();
    let context = GameEventContext::new(Some(source), None);
    // The victim is already the event source. A strong self-reference would keep it alive.
    let cause = cause.filter(|other| !std::ptr::eq(other.get_entity(), entity));
    let cause = GameEventContext::new(cause, None).captured_source;
    if entity.is_removed()
        || damage
            .set(LastDamage {
                cause,
                time: world.get_world_age(),
            })
            .is_err()
    {
        return false;
    }
    if !world.discard_entity(source) {
        return false;
    }
    world.emit_game_event_with_context(GameEvent::EntityDie.name(), entity.pos.load(), &context);
    true
}

use pumpkin_data::{Block, BlockDirection};
use pumpkin_util::math::boundingbox::BoundingBox;
use pumpkin_util::math::position::BlockPos;
use pumpkin_util::math::vector3::Vector3;
use std::sync::atomic::{AtomicI32, Ordering};

/// Vanilla `BlockAttachedEntity.CHECK_INTERVAL`.
const SUPPORT_CHECK_INTERVAL: i32 = 100;

/// Counts one tick. Returns whether the support has to be looked at now.
fn support_check_due(ticks: &AtomicI32) -> bool {
    if ticks.fetch_add(1, Ordering::Relaxed) < SUPPORT_CHECK_INTERVAL {
        return false;
    }
    ticks.store(0, Ordering::Relaxed);
    true
}

/// The box around `center` that is `width` by `height` on the wall and one pixel thick.
fn hanging_box(
    center: Vector3<f64>,
    facing: BlockDirection,
    width: f64,
    height: f64,
) -> BoundingBox {
    let offset = facing.to_offset();
    let half = |step: i32, size: f64| if step == 0 { size / 2.0 } else { 0.031_25 };
    let half_size = Vector3::new(
        half(offset.x, width),
        half(offset.y, height),
        half(offset.z, width),
    );
    BoundingBox::new(center.sub(&half_size), center.add(&half_size))
}

/// The most a painting reaches from its center.
const LARGEST_REACH: f64 = 2.0;

/// Vanilla `HangingEntity.canCoexist`: no other painting or frame that faces the same way is
/// in `space`, and with `type_excludes` none of the same type that faces another way either.
fn can_coexist(
    world: &World,
    own: Option<&Entity>,
    own_type: &EntityType,
    facing: BlockDirection,
    space: &BoundingBox,
    type_excludes: bool,
) -> bool {
    // The box an entity is found by does not have the size of its painting.
    let search = space.expand(LARGEST_REACH, LARGEST_REACH, LARGEST_REACH);
    world.get_entities_at_box(&search).iter().all(|other| {
        let entity = other.get_entity();
        if own.is_some_and(|own| own.entity_id == entity.entity_id) || entity.is_removed() {
            return true;
        }
        let other = other.cast_any();
        let (other_facing, other_space) =
            if let Some(painting) = other.downcast_ref::<painting::PaintingEntity>() {
                (painting.facing(), painting.space())
            } else if let Some(frame) = other.downcast_ref::<item_frame::ItemFrameEntity>() {
                (frame.get_facing(), frame.space())
            } else {
                return true;
            };
        !other_space.intersects(space)
            || (other_facing != facing && !(type_excludes && entity.entity_type == own_type))
    })
}

/// Vanilla `DiodeBlock.isDiode`.
fn is_diode(block: &Block) -> bool {
    block == &Block::REPEATER || block == &Block::COMPARATOR
}

/// Vanilla `HangingEntity`: half a pixel short of the block's center, against the wall.
const SHIFT_TO_BLOCK_WALL: f64 = 0.46875;

/// The offset of a hanging entity's position from the center of the block it hangs in
/// (vanilla `calculateBoundingBox`). A painting with an even width or height is shifted
/// half a block to its left or up; an item frame is one block in size.
fn hanging_offset(facing: BlockDirection, width: u32, height: u32) -> Vector3<f64> {
    let wall = facing.to_offset().to_f64() * -SHIFT_TO_BLOCK_WALL;
    let horizontal = if width.is_multiple_of(2) { 0.5 } else { 0.0 };
    let vertical = if height.is_multiple_of(2) { 0.5 } else { 0.0 };
    let left = if horizontal == 0.0 {
        Vector3::new(0.0, 0.0, 0.0)
    } else {
        facing.rotate_counter_clockwise().to_offset().to_f64() * horizontal
    };
    wall + left + Vector3::new(0.0, vertical, 0.0)
}

/// The position of a hanging entity that hangs in `block`, facing `facing`.
#[must_use]
pub fn hanging_position(
    block: BlockPos,
    facing: BlockDirection,
    width: u32,
    height: u32,
) -> Vector3<f64> {
    block.0.to_f64() + Vector3::new(0.5, 0.5, 0.5) + hanging_offset(facing, width, height)
}

/// The block a hanging entity at `position` hangs in (vanilla `HangingEntity.pos`), the
/// inverse of [`hanging_position`].
#[must_use]
pub fn hanging_block(
    position: Vector3<f64>,
    facing: BlockDirection,
    width: u32,
    height: u32,
) -> BlockPos {
    BlockPos::floored_v(position - hanging_offset(facing, width, height))
}

#[cfg(test)]
mod tests {
    use super::{hanging_block, hanging_position};
    use pumpkin_data::BlockDirection;
    use pumpkin_util::math::position::BlockPos;
    use pumpkin_util::math::vector3::Vector3;

    #[test]
    fn hanging_block_inverts_hanging_position() {
        let block = BlockPos(Vector3::new(10, 64, -20));
        for facing in [
            BlockDirection::North,
            BlockDirection::South,
            BlockDirection::West,
            BlockDirection::East,
        ] {
            for width in 1..=4 {
                for height in 1..=4 {
                    let position = hanging_position(block, facing, width, height);
                    assert_eq!(
                        hanging_block(position, facing, width, height),
                        block,
                        "{facing:?} {width}x{height}"
                    );
                }
            }
        }
        for facing in [BlockDirection::Up, BlockDirection::Down] {
            let position = hanging_position(block, facing, 1, 1);
            assert_eq!(hanging_block(position, facing, 1, 1), block);
        }
    }

    /// Vanilla: a 2x2 painting facing north sits half a block left and up of its block.
    #[test]
    fn even_sized_painting_sits_off_its_block_center() {
        let block = BlockPos(Vector3::new(10, 64, 19));
        let position = hanging_position(block, BlockDirection::North, 2, 2);
        assert_eq!(position.x, 10.0);
        assert_eq!(position.y, 65.0);
        assert!((position.z - 19.96875).abs() < 1e-9);
        // The client's `BlockPos.containing` of that position would be a different block,
        // which is why the block itself is sent.
        assert_ne!(BlockPos::floored_v(position), block);
    }

    /// Places `item` on the south side of `wall`. Returns what then hangs there.
    fn hang(
        server: &std::sync::Arc<crate::server::Server>,
        player: &crate::entity::player::Player,
        item: &'static pumpkin_data::item::Item,
        wall: BlockPos,
    ) -> Option<std::sync::Arc<dyn crate::entity::EntityBase>> {
        use crate::item::{ItemBehaviour, items::hanging_entity::HangingEntityItem};
        let world = player.world();
        let before = world.entities.load_full();
        HangingEntityItem.use_on_block(
            &mut pumpkin_data::item_stack::ItemStack::new(1, item),
            player,
            wall,
            BlockDirection::South,
            Vector3::new(0.5, 0.5, 1.0),
            world.get_block(&wall),
            server,
        );
        world
            .entities
            .load()
            .iter()
            .find(|entity| {
                before
                    .iter()
                    .all(|old| old.get_entity().entity_id != entity.get_entity().entity_id)
            })
            .cloned()
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn paintings_and_frames_need_a_wall_and_free_space()
    -> Result<(), Box<dyn std::error::Error>> {
        use crate::entity::{ai::test_support::java_sound_recipient, item::ItemEntity};
        use pumpkin_data::{Block, dimension::Dimension, item::Item};
        use pumpkin_util::math::vector2::Vector2;
        use pumpkin_world::{chunk::ChunkData, world::BlockFlags};

        let server = crate::test_support::TestServer::new();
        let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
        for x in -1..=1 {
            for z in -1..=1 {
                world
                    .level
                    .loaded_chunks
                    .insert(Vector2::new(x, z), ChunkData::empty_sync(x, z));
            }
        }
        let (player, _peer) = java_sound_recipient(&server, &world, "Decorator")?;
        let wall = BlockPos::new(8, 65, 8);
        let space = BlockPos::new(8, 65, 9);
        let set = |pos: &BlockPos, block: &Block| {
            world.set_block_state(pos, block.default_state.id, BlockFlags::NOTIFY_ALL);
        };
        for item in [&Item::PAINTING, &Item::ITEM_FRAME, &Item::GLOW_ITEM_FRAME] {
            assert!(hang(&server, &player, item, wall).is_none(), "on air");
            set(&wall, &Block::STONE);
            set(&space, &Block::STONE);
            assert!(hang(&server, &player, item, wall).is_none(), "in a block");

            // The wall goes away, then a block takes the space.
            for (pos, block) in [(wall, &Block::AIR), (space, &Block::STONE)] {
                set(&wall, &Block::STONE);
                set(&space, &Block::AIR);
                let hanging = hang(&server, &player, item, wall).ok_or("not placed")?;
                let tick = || {
                    for _ in 0..101 {
                        hanging.tick(hanging.as_ref(), &server);
                    }
                };
                tick();
                assert!(!hanging.get_entity().is_removed());
                set(&pos, block);
                tick();
                assert!(hanging.get_entity().is_removed());
                let drops: Vec<_> = world
                    .entities
                    .load()
                    .iter()
                    .filter_map(|entity| {
                        let stack = entity.cast_any().downcast_ref::<ItemEntity>()?;
                        Some(stack.get_item_stack().lock().ok()?.item.id)
                    })
                    .collect();
                assert_eq!(drops, [item.id]);
                world.entities.store(std::sync::Arc::new(Vec::new()));
            }
            set(&wall, &Block::AIR);
            set(&space, &Block::AIR);
        }
        Ok(())
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn paintings_and_frames_do_not_overlap() -> Result<(), Box<dyn std::error::Error>> {
        use super::painting::PaintingEntity;
        use crate::entity::ai::test_support::java_sound_recipient;
        use pumpkin_data::{Block, dimension::Dimension, item::Item};
        use pumpkin_util::math::vector2::Vector2;
        use pumpkin_world::{chunk::ChunkData, world::BlockFlags};

        let server = crate::test_support::TestServer::new();
        let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
        for x in -1..=1 {
            for z in -1..=1 {
                world
                    .level
                    .loaded_chunks
                    .insert(Vector2::new(x, z), ChunkData::empty_sync(x, z));
            }
        }
        let (player, _peer) = java_sound_recipient(&server, &world, "Decorator")?;
        let column = |x: i32| (64..68).map(move |y| BlockPos::new(x, y, 8));
        let build = |pos: BlockPos| {
            world.set_block_state(&pos, Block::STONE.default_state.id, BlockFlags::NOTIFY_ALL);
        };
        (7..11).flat_map(column).for_each(build);
        let center = BlockPos::new(8, 65, 8);
        let painting = hang(&server, &player, &Item::PAINTING, center).ok_or("no painting")?;
        let variant = painting
            .cast_any()
            .downcast_ref::<PaintingEntity>()
            .ok_or("not a painting")?
            .variant();
        assert_eq!((variant.width(), variant.height()), (4, 4));
        for wall in (7..11).flat_map(column) {
            for item in [&Item::ITEM_FRAME, &Item::PAINTING] {
                assert!(hang(&server, &player, item, wall).is_none(), "{wall:?}");
            }
        }

        // Beside it there is room, and neither pushes the other off.
        column(11).for_each(build);
        let frame = hang(
            &server,
            &player,
            &Item::ITEM_FRAME,
            BlockPos::new(11, 65, 8),
        )
        .ok_or("no frame")?;
        for hanging in [&painting, &frame] {
            for _ in 0..101 {
                hanging.tick(hanging.as_ref(), &server);
            }
            assert!(!hanging.get_entity().is_removed());
        }

        // One that got into its space takes the painting down.
        let position = hanging_position(BlockPos::new(10, 67, 9), BlockDirection::South, 1, 1);
        frame.get_entity().set_pos(position);
        for _ in 0..101 {
            painting.tick(painting.as_ref(), &server);
        }
        assert!(painting.get_entity().is_removed());
        Ok(())
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn being_moved_breaks_what_hangs_on_a_block() -> Result<(), Box<dyn std::error::Error>> {
        use super::{
            EntityBase, item_frame::ItemFrameEntity, leash_knot::LeashKnotEntity,
            painting::PaintingEntity,
        };
        use crate::entity::{Entity, MoverType};
        use pumpkin_data::{dimension::Dimension, entity::EntityType};
        use std::sync::Arc;

        let server = crate::test_support::TestServer::new();
        let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
        let pos = Vector3::new(8.5, 65.5, 8.031_25);
        let entity = |entity_type| Entity::new(world.clone(), pos, entity_type);
        let fixed = ItemFrameEntity::new(entity(&EntityType::ITEM_FRAME));
        fixed.set_fixed(true);
        let all: [(Arc<dyn EntityBase>, bool); 4] = [
            (
                Arc::new(PaintingEntity::new(entity(&EntityType::PAINTING))),
                true,
            ),
            (
                Arc::new(ItemFrameEntity::new(entity(&EntityType::ITEM_FRAME))),
                true,
            ),
            (
                Arc::new(LeashKnotEntity::new(entity(&EntityType::LEASH_KNOT))),
                true,
            ),
            (Arc::new(fixed), false),
        ];
        for (hanging, breaks) in all {
            assert!(world.add_entity_silent(hanging.clone()));
            let push = |motion| hanging.move_by(hanging.as_ref(), MoverType::Piston, motion);
            push(Vector3::default());
            assert!(!hanging.get_entity().is_removed());
            push(Vector3::new(0.0, 0.0, 0.5));
            assert_eq!(hanging.get_entity().is_removed(), breaks);
            assert_eq!(hanging.get_entity().pos.load(), pos);
        }
        // The painting and the frame leave their item.
        let drops = world
            .entities
            .load()
            .iter()
            .filter(|entity| entity.get_entity().entity_type == &EntityType::ITEM)
            .count();
        assert_eq!(drops, 2);
        Ok(())
    }
}
