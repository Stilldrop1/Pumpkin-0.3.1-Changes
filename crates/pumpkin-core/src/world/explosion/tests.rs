use std::sync::Arc;

use super::{
    BlockInteraction, Explosion, ExplosionDamageCalculator, SimpleExplosionDamageCalculator,
    add_or_append_stack,
};
use crate::block::entities::creaking_heart::CreakingHeartBlockEntity;
use pumpkin_data::item::Item;
use pumpkin_data::item_stack::ItemStack;
use pumpkin_data::{Block, fluid::Fluid, particle::Particle, sound::Sound, tag};
use pumpkin_data::{
    block_properties::CreakingHeartLikeProperties, dimension::Dimension, entity::EntityType,
};
use pumpkin_util::math::{position::BlockPos, vector3::Vector3};
use pumpkin_world::{chunk::ChunkData, world::BlockFlags};

use crate::{
    entity::{Entity, EntityBase, mob::creaking::CreakingEntity},
    plugin::{
        BoxFuture, EventRwHandler,
        api::events::{
            EventPriority, block::block_drop_item::BlockDropItemEvent,
            world::generic_game::GenericGameEvent,
        },
    },
    server::Server,
};

use crate::block::blocks::tnt::TNTBlock;
use crate::plugin::api::events::entity::explosion_prime::ExplosionPrimeEvent;
use pumpkin_nbt::compound::NbtCompound;

struct ReplantHeart(BlockPos);

impl EventRwHandler<GenericGameEvent> for ReplantHeart {
    fn handle<'a>(
        &'a self,
        server: &'a Arc<Server>,
        event: &'a mut GenericGameEvent,
    ) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            if event.event_key == "entity_die" {
                let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
                let mut props = CreakingHeartLikeProperties::from_state_id(
                    Block::CREAKING_HEART.default_state.id,
                );
                props.natural = !props.natural;
                world.set_block_state(
                    &self.0,
                    props.to_state_id(&Block::CREAKING_HEART),
                    BlockFlags::NOTIFY_ALL,
                );
            }
        })
    }
}

impl EventRwHandler<BlockDropItemEvent> for ReplantHeart {
    fn handle<'a>(
        &'a self,
        _server: &'a Arc<Server>,
        event: &'a mut BlockDropItemEvent,
    ) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            if event.block_pos == self.0 {
                event.world.set_block_state(
                    &self.0,
                    Block::CREAKING_HEART.default_state.id,
                    BlockFlags::NOTIFY_ALL,
                );
            }
        })
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn destructive_explosion_preserves_creaking_hearts_replanted_by_listeners()
-> Result<(), Box<dyn std::error::Error>> {
    let folder = tempfile::tempdir()?;
    let server = crate::entity::ai::test_support::server(&folder).await?;
    let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
    let position = BlockPos::new(8, 64, 8);
    let chunk_pos = position.chunk_position();
    world
        .level
        .loaded_chunks
        .insert(chunk_pos, ChunkData::empty_sync(chunk_pos.x, chunk_pos.y));
    let heart_state = Block::CREAKING_HEART.default_state.id;
    world.set_block_state(&position, heart_state, BlockFlags::NOTIFY_ALL);
    let block_entity = world.get_block_entity(&position).ok_or("missing heart")?;
    let heart = block_entity
        .as_any()
        .downcast_ref::<CreakingHeartBlockEntity>()
        .ok_or("wrong heart type")?;
    let protector = CreakingEntity::new(Entity::new(
        world.clone(),
        Vector3::new(11.5, 64.0, 8.5),
        &EntityType::CREAKING,
    ));
    protector.set_transient(position);
    assert!(world.spawn_entity(protector.clone()));
    assert!(heart.try_adopt_legacy_protector(&world, &protector));
    assert!(heart.is_protector(protector.get_entity().entity_uuid));
    assert!(!protector.is_tearing_down());

    let explode = |interaction| {
        Explosion::new(6.0, position.to_centered_f64(), interaction)
            .with_damage_calculator(Arc::new(SimpleExplosionDamageCalculator::new(
                true, false, None, None,
            )))
            .explode(&world)
    };
    assert!(explode(BlockInteraction::TriggerBlock) > 0);
    assert_eq!(world.get_block_state_id(&position), heart_state);
    assert!(!protector.is_tearing_down());

    let listener = Arc::new(ReplantHeart(position));
    server
        .plugin_manager
        .register_blocking::<GenericGameEvent, _>(listener.clone(), EventPriority::Normal, None);
    assert!(explode(BlockInteraction::Destroy) > 0);
    assert!(protector.is_tearing_down());
    assert!(!protector.get_entity().is_removed());
    let next = world
        .get_block_entity(&position)
        .ok_or("missing death replacement")?;
    assert!(!Arc::ptr_eq(&block_entity, &next));
    assert_ne!(world.get_block_state_id(&position), heart_state);

    server
        .plugin_manager
        .register_blocking::<BlockDropItemEvent, _>(listener, EventPriority::Normal, None);
    assert!(explode(BlockInteraction::Destroy) > 0);
    assert_eq!(world.get_block_state_id(&position), heart_state);
    let last = world
        .get_block_entity(&position)
        .ok_or("missing loot replacement")?;
    assert!(!Arc::ptr_eq(&next, &last));
    world.level.shutdown().await;
    Ok(())
}

#[test]
fn tnt_minecart_rail_protection_covers_every_rail_type() {
    for rail in [
        &Block::RAIL,
        &Block::POWERED_RAIL,
        &Block::DETECTOR_RAIL,
        &Block::ACTIVATOR_RAIL,
    ] {
        assert!(Explosion::is_rail(rail));
    }
    assert!(!Explosion::is_rail(&Block::STONE));
}

/// Lays a floor that survives explosions. Returns a function that counts and clears the fires.
fn fireproof_floor(
    world: &Arc<crate::world::World>,
    floor: &'static Block,
) -> impl Fn(&Block) -> usize {
    for x in -1..=1 {
        for z in -1..=1 {
            let pos = pumpkin_util::math::vector2::Vector2::new(x, z);
            world
                .level
                .loaded_chunks
                .insert(pos, ChunkData::empty_sync(x, z));
        }
    }
    let area = || (0..16).flat_map(|x| (0..16).map(move |z| BlockPos::new(x, 65, z)));
    let state = floor.default_state.id;
    for pos in area() {
        world.set_block_state(&pos.down(), state, BlockFlags::FORCE_STATE);
    }
    let world = world.clone();
    move |fire| {
        let mut count = 0;
        for pos in area() {
            count += usize::from(world.get_block(&pos) == fire);
            world.set_block_state(&pos.down(), state, BlockFlags::FORCE_STATE);
            world.set_block_state(&pos, Block::AIR.default_state.id, BlockFlags::FORCE_STATE);
        }
        count
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn explosions_light_fires_only_when_they_should() -> Result<(), Box<dyn std::error::Error>> {
    let server = crate::test_support::TestServer::new();
    let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
    let center = Vector3::new(8.0, 66.0, 8.0);
    for (floor, fire) in [
        (&Block::OBSIDIAN, &Block::FIRE),
        (&Block::SOUL_SOIL, &Block::SOUL_FIRE),
    ] {
        let fires = fireproof_floor(&world, floor);
        // Fires are lit even when the explosion breaks no blocks.
        for lights in [true, false] {
            Explosion::new(4.0, center, BlockInteraction::Keep)
                .with_fire(lights)
                .explode(&world);
            assert_eq!(fires(fire) > 0, lights, "{}", floor.name);
        }
    }
    Ok(())
}

struct SeenBlocks(std::sync::Mutex<Vec<BlockPos>>);

impl EventRwHandler<crate::plugin::block::block_explode::BlockExplodeEvent> for SeenBlocks {
    fn handle<'a>(
        &'a self,
        _server: &'a Arc<Server>,
        event: &'a mut crate::plugin::block::block_explode::BlockExplodeEvent,
    ) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            if let Ok(mut seen) = self.0.lock() {
                seen.clone_from(&event.affected_blocks);
            }
        })
    }
}

/// The air an explosion reaches is counted for the client, but isn't a block for plugins.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn plugins_only_see_the_blocks_an_explosion_reaches() {
    let server = crate::test_support::TestServer::new();
    let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
    let seen = Arc::new(SeenBlocks(std::sync::Mutex::default()));
    server
        .plugin_manager
        .register_blocking::<crate::plugin::block::block_explode::BlockExplodeEvent, _>(
            seen.clone(),
            EventPriority::Normal,
            None,
        );
    drop(fireproof_floor(&world, &Block::OBSIDIAN));
    let stone = BlockPos::new(8, 65, 8);
    world.set_block_state(
        &stone,
        Block::STONE.default_state.id,
        BlockFlags::FORCE_STATE,
    );
    let center = Vector3::new(8.5, 66.5, 8.5);
    let count = Explosion::new(2.0, center, BlockInteraction::Destroy).explode(&world);
    assert!(count > 1);
    assert!(seen.0.lock().is_ok_and(|seen| *seen == [stone]));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn beds_anchors_and_ghast_fireballs_light_fires() -> Result<(), Box<dyn std::error::Error>> {
    use crate::block::{BlockHitResult, NormalUseArgs};
    use crate::entity::{
        ai::test_support::java_sound_recipient, projectile::fireball::FireballEntity,
    };
    use pumpkin_data::{
        BlockDirection,
        block_properties::{BedPart, RespawnAnchorLikeProperties, WhiteBedLikeProperties},
    };

    let server = crate::test_support::TestServer::new();
    let overworld = server.get_world_from_dimension(&Dimension::OVERWORLD);
    let nether = crate::test_support::TestWorld::in_dimension(Dimension::THE_NETHER);
    let (player, _peer) = java_sound_recipient(&server, &overworld, "Sleeper")?;
    let pos = BlockPos::new(8, 65, 8);

    let mut anchor = RespawnAnchorLikeProperties::default(&Block::RESPAWN_ANCHOR);
    anchor.charges = 1;
    let mut bed = WhiteBedLikeProperties::default(&Block::WHITE_BED);
    bed.part = BedPart::Head;
    for (world, block, state) in [
        (
            &overworld,
            &Block::RESPAWN_ANCHOR,
            anchor.to_state_id(&Block::RESPAWN_ANCHOR),
        ),
        (
            &*nether,
            &Block::WHITE_BED,
            bed.to_state_id(&Block::WHITE_BED),
        ),
    ] {
        let fires = fireproof_floor(world, &Block::OBSIDIAN);
        world.set_block_state(&pos, state, BlockFlags::FORCE_STATE);
        let behavior = world
            .block_registry
            .get_pumpkin_block(block.id)
            .ok_or("no behavior")?;
        behavior.normal_use(NormalUseArgs {
            server: &server,
            world,
            block,
            position: &pos,
            player: &player,
            hit: &BlockHitResult {
                face: &BlockDirection::Up,
                cursor_pos: &Vector3::new(0.5, 0.5, 0.5),
            },
        });
        assert!(fires(&Block::FIRE) > 0, "{}", block.name);
    }

    let fires = fireproof_floor(&overworld, &Block::OBSIDIAN);
    for mob_griefing in [true, false] {
        overworld.level_info.rcu(|info| {
            let mut info = (**info).clone();
            info.game_rules.mob_griefing = mob_griefing;
            info
        });
        let entity = Entity::new(
            overworld.clone(),
            Vector3::new(8.0, 66.0, 8.0),
            &EntityType::FIREBALL,
        );
        let fireball = FireballEntity::new(entity);
        fireball.set_explosion_power(4.0);
        fireball.explode();
        assert_eq!(fires(&Block::FIRE) > 0, mob_griefing);
    }
    Ok(())
}

#[test]
fn explosion_drops_merge_into_piles_of_16() {
    let mut drops = Vec::new();
    for x in 0..20 {
        add_or_append_stack(
            &mut drops,
            ItemStack::new(1, &Item::COBBLESTONE),
            BlockPos::new(x, 0, 0),
        );
    }
    add_or_append_stack(
        &mut drops,
        ItemStack::new(1, &Item::DIRT),
        BlockPos::new(0, 1, 0),
    );

    let counts: Vec<_> = drops
        .iter()
        .map(|(pos, stack)| (pos.0.x, stack.item.id, stack.item_count))
        .collect();
    assert_eq!(
        counts,
        [
            (0, Item::COBBLESTONE.id, 16),
            (16, Item::COBBLESTONE.id, 4),
            (0, Item::DIRT.id, 1),
        ]
    );
}

/// A multi-item stack tops up a pile to 16, the rest becomes one pile of any size.
#[test]
fn multi_item_drop_tops_up_then_stays_one_pile() {
    let mut drops = vec![(
        BlockPos::new(0, 0, 0),
        ItemStack::new(10, &Item::COBBLESTONE),
    )];

    add_or_append_stack(
        &mut drops,
        ItemStack::new(32, &Item::COBBLESTONE),
        BlockPos::new(1, 0, 0),
    );

    let counts: Vec<_> = drops.iter().map(|(_, stack)| stack.item_count).collect();
    assert_eq!(counts, [16, 26]);
}

/// Vanilla `areMergable` checks the whole incoming count: 10 + 60 > 64 skips a pile with room for 6.
#[test]
fn pile_with_room_is_skipped_when_both_exceed_the_max_stack() {
    let mut drops = vec![(
        BlockPos::new(0, 0, 0),
        ItemStack::new(10, &Item::COBBLESTONE),
    )];

    add_or_append_stack(
        &mut drops,
        ItemStack::new(60, &Item::COBBLESTONE),
        BlockPos::new(1, 0, 0),
    );

    let counts: Vec<_> = drops.iter().map(|(_, stack)| stack.item_count).collect();
    assert_eq!(counts, [10, 60]);
}

/// The pre-cache ray march, one block read per 0.3 step, kept as the reference.
fn stepwise_positions(
    explosion: &Explosion<'_>,
    world: &crate::world::World,
    mut ray_roll: impl FnMut() -> f32,
) -> rustc_hash::FxHashSet<BlockPos> {
    use pumpkin_data::BlockState;
    let mut positions = rustc_hash::FxHashSet::default();
    let calc = super::DefaultExplosionDamageCalculator;
    for x in 0..16 {
        for y in 0..16 {
            for z in 0..16 {
                if x > 0 && x < 15 && y > 0 && y < 15 && z > 0 && z < 15 {
                    continue;
                }
                let mut dir_x = f64::from(x) / 7.5 - 1.0;
                let mut dir_y = f64::from(y) / 7.5 - 1.0;
                let mut dir_z = f64::from(z) / 7.5 - 1.0;
                let length = (dir_x * dir_x + dir_y * dir_y + dir_z * dir_z).sqrt();
                dir_x /= length;
                dir_y /= length;
                dir_z /= length;
                let (mut pos_x, mut pos_y, mut pos_z) =
                    (explosion.pos.x, explosion.pos.y, explosion.pos.z);
                let mut h = explosion.power * ray_roll().mul_add(0.6, 0.7);
                while h > 0.0 {
                    let block_pos = BlockPos::floored(pos_x, pos_y, pos_z);
                    if !world.is_in_build_limit(block_pos) {
                        break;
                    }
                    let state_id = world.get_block_state_id(&block_pos);
                    let (block, state) = BlockState::from_id_with_block(state_id);
                    let (_fluid, fluid_state) = Fluid::fluid_state_of(state_id);
                    let empty = state.is_air() && fluid_state.is_empty;
                    let protects_rail = explosion.protects_rail(world, &block_pos, block);
                    let resistance = if empty {
                        None
                    } else if protects_rail {
                        Some(0.0)
                    } else {
                        calc.get_block_explosion_resistance(
                            explosion,
                            world,
                            &block_pos,
                            block,
                            &fluid_state,
                        )
                    };
                    if let Some(resistance) = resistance {
                        h -= (resistance + 0.3) * 0.3;
                    }
                    if h > 0.0
                        && !protects_rail
                        && calc.should_block_explode(explosion, world, &block_pos, block, h)
                    {
                        positions.insert(block_pos);
                    }
                    pos_x += dir_x * 0.3;
                    pos_y += dir_y * 0.3;
                    pos_z += dir_z * 0.3;
                    h -= 0.225_000_01;
                }
            }
        }
    }
    positions
}

/// Reading each block once per ray, not once per step, explodes exactly the same blocks.
#[tokio::test]
async fn cached_ray_march_matches_the_stepwise_march() -> Result<(), Box<dyn std::error::Error>> {
    use crate::world::BlockFlags;
    use pumpkin_util::math::vector2::Vector2;

    let folder = tempfile::tempdir()?;
    let world = crate::entity::ai::test_support::world(&folder);
    for cx in -2..=1 {
        for cz in -2..=1 {
            world.level.loaded_chunks.insert(
                Vector2::new(cx, cz),
                pumpkin_world::chunk::ChunkData::empty_sync(cx, cz),
            );
        }
    }
    // A deterministic mix of air, weak, strong and fluid blocks, rails included.
    let palette = [
        Block::AIR.default_state.id,
        Block::AIR.default_state.id,
        Block::AIR.default_state.id,
        Block::STONE.default_state.id,
        Block::OAK_PLANKS.default_state.id,
        Block::GLASS.default_state.id,
        Block::OBSIDIAN.default_state.id,
        Block::WATER.default_state.id,
        Block::TNT.default_state.id,
        Block::RAIL.default_state.id,
        Block::DIRT.default_state.id,
    ];
    let mut seed = 7u64;
    let mut next = move || {
        seed = seed
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (seed >> 33) as u32
    };
    for x in -9..9 {
        for y in 56..74 {
            for z in -9..9 {
                let state = palette[next() as usize % palette.len()];
                world.set_block_state(&BlockPos::new(x, y, z), state, BlockFlags::FORCE_STATE);
            }
        }
    }

    for (power, rails) in [(4.0, false), (4.0, true), (2.0, false), (6.0, false)] {
        let center = Vector3::new(0.37, 64.81, -0.52);
        let mut explosion = Explosion::new(power, center, BlockInteraction::Destroy);
        if rails {
            explosion = explosion.preserving_rails();
        }
        let rolls: Vec<f32> = (0..1352).map(|_| (next() % 1000) as f32 / 1000.0).collect();
        let mut cached_rolls = rolls.iter().copied();
        let mut stepwise_rolls = rolls.iter().copied();
        let chunks = super::ExplosionChunks::around(&world, center, f64::from(power) * 2.0 + 2.0);
        let cached =
            explosion.exploded_positions(&world, &chunks, || cached_rolls.next().unwrap_or(0.5));
        let stepwise =
            stepwise_positions(&explosion, &world, || stepwise_rolls.next().unwrap_or(0.5));
        assert!(!stepwise.is_empty());
        assert_eq!(cached, stepwise, "power {power}, rails {rails}");

        // Exposure through the cached chunks sees what a clip through the world sees.
        for _ in 0..40 {
            let at = Vector3::new(
                f64::from(next() % 1400) / 100.0 - 7.0,
                f64::from(next() % 1400) / 100.0 + 57.0,
                f64::from(next() % 1400) / 100.0 - 7.0,
            );
            let body = crate::entity::Entity::new(
                world.clone(),
                at,
                &pumpkin_data::entity::EntityType::ZOMBIE,
            );
            chunks.next_pass();
            let through_cache = Explosion::calculate_exposure(&center, &body, &chunks);
            let through_world = Explosion::calculate_exposure(&center, &body, world.as_ref());
            assert_eq!(
                through_cache.to_bits(),
                through_world.to_bits(),
                "at {at:?}"
            );
        }
    }
    world.level.shutdown().await;
    Ok(())
}

#[tokio::test]
async fn only_a_destructive_explosion_releases_a_silverfish()
-> Result<(), Box<dyn std::error::Error>> {
    use crate::world::BlockFlags;
    use pumpkin_data::entity::EntityType;
    use pumpkin_world::chunk::ChunkData;

    let folder = tempfile::tempdir()?;
    let world = crate::entity::ai::test_support::world(&folder);
    let pos = BlockPos::new(8, 64, 8);
    world
        .level
        .loaded_chunks
        .insert(pos.chunk_position(), ChunkData::empty_sync(0, 0));
    world.set_block_state(
        &pos,
        Block::INFESTED_STONE.default_state.id,
        BlockFlags::FORCE_STATE,
    );

    let center = pos.to_centered_f64();
    Explosion::new(2.0, center, BlockInteraction::TriggerBlock).explode(&world);
    assert_eq!(world.get_block(&pos), &Block::INFESTED_STONE);
    assert!(world.entities.load().is_empty());

    Explosion::new(2.0, center, BlockInteraction::DestroyWithDecay).explode(&world);
    assert_eq!(world.get_block(&pos), &Block::AIR);
    let entities = world.entities.load_full();
    assert_eq!(entities.len(), 1);
    let silverfish = &entities[0];
    assert_eq!(silverfish.get_entity().entity_type, &EntityType::SILVERFISH);
    assert!(
        silverfish
            .get_mob()
            .is_some_and(|mob| mob.get_mob_entity().living_entity.is_alive())
    );

    world.level.shutdown().await;
    Ok(())
}

#[tokio::test]
async fn wind_burst_explosion_uses_large_gust_particle_and_immune_block_resistance()
-> Result<(), Box<dyn std::error::Error>> {
    let folder = tempfile::tempdir()?;
    let world = crate::entity::ai::test_support::world(&folder);
    let explosion = Explosion::new(
        3.5,
        Vector3::new(0.0, 64.0, 0.0),
        BlockInteraction::TriggerBlock,
    )
    .with_particles_and_sound(
        Particle::GustEmitterSmall,
        Particle::GustEmitterLarge,
        Sound::EntityWindChargeWindBurst,
    );
    assert!(!explosion.is_small());
    assert_eq!(explosion.particle(), Particle::GustEmitterLarge);
    assert_eq!(explosion.sound(), Sound::EntityWindChargeWindBurst);

    let calc = SimpleExplosionDamageCalculator::new(
        true,
        false,
        Some(1.2),
        Some(&tag::Block::MINECRAFT_BLOCKS_WIND_CHARGE_EXPLOSIONS),
    );
    let pos = BlockPos::new(0, 64, 0);
    let empty_fluid = &Fluid::EMPTY.states[0];
    assert_eq!(
        calc.get_block_explosion_resistance(&explosion, &world, &pos, &Block::BEDROCK, empty_fluid),
        Some(3_600_000.0)
    );
    assert_eq!(
        calc.get_block_explosion_resistance(&explosion, &world, &pos, &Block::LEVER, empty_fluid),
        None
    );
    assert!(calc.should_block_explode(&explosion, &world, &pos, &Block::LEVER, 1.0));

    world.level.shutdown().await;
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn blocks_give_experience_when_a_player_blows_them_up()
-> Result<(), Box<dyn std::error::Error>> {
    use crate::entity::{
        ai::test_support::java_sound_recipient, experience_orb::ExperienceOrbEntity,
    };
    use pumpkin_util::math::vector2::Vector2;

    let server = crate::test_support::TestServer::new();
    let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
    for x in -1..=1 {
        for z in -1..=1 {
            let pos = Vector2::new(x, z);
            world
                .level
                .loaded_chunks
                .insert(pos, ChunkData::empty_sync(x, z));
        }
    }
    let (player, _peer) = java_sound_recipient(&server, &world, "Miner")?;
    let ore = BlockPos::new(8, 65, 8);
    for (by_player, block_drops) in [(true, true), (true, false), (false, true)] {
        world.level_info.rcu(|info| {
            let mut info = (**info).clone();
            info.game_rules.block_drops = block_drops;
            info
        });
        world.set_block_state(
            &ore,
            Block::DIAMOND_ORE.default_state.id,
            BlockFlags::NOTIFY_ALL,
        );
        let mut explosion =
            Explosion::new(2.0, ore.up().to_centered_f64(), BlockInteraction::Destroy);
        if by_player {
            explosion = explosion.with_indirect_source(Some(player.clone()));
        }
        explosion.explode(&world);
        assert!(world.get_block_state(&ore).is_air());
        let experience = world
            .entities
            .load()
            .iter()
            .filter(|entity| entity.cast_any().is::<ExperienceOrbEntity>())
            .count();
        assert_eq!(experience > 0, by_player && block_drops);
        world.entities.store(Arc::new(Vec::new()));
    }
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn ores_give_experience_if_a_player_blows_them_up() -> Result<(), Box<dyn std::error::Error>>
{
    let folder = tempfile::tempdir()?;
    let server = crate::entity::ai::test_support::server(&folder).await?;
    let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
    let ore = BlockPos::new(8, 64, 8);
    let chunk = ore.chunk_position();
    let empty = ChunkData::empty_sync(chunk.x, chunk.y);
    world.level.loaded_chunks.insert(chunk, empty);
    let (player, _peer) =
        crate::entity::ai::test_support::java_sound_recipient(&server, &world, "OreTest")?;
    let orbs = || {
        let near = pumpkin_util::math::boundingbox::BoundingBox::from_block(&ore);
        let kind = |kind: &EntityType| kind == &EntityType::EXPERIENCE_ORB;
        world.get_entities_of_type_at_box(&near, kind).len()
    };
    for by_player in [false, true] {
        let state = Block::DIAMOND_ORE.default_state.id;
        world.set_block_state(&ore, state, BlockFlags::NOTIFY_ALL);
        let cause = by_player.then(|| player.clone() as Arc<dyn EntityBase>);
        Explosion::new(4.0, ore.to_centered_f64(), BlockInteraction::Destroy)
            .with_indirect_source(cause)
            .explode(&world);
        assert_eq!(world.get_block_state_id(&ore), Block::AIR.default_state.id);
        assert_eq!(orbs() > 0, by_player);
    }
    server.shutdown().await;
    Ok(())
}

struct LightsFires;

impl EventRwHandler<ExplosionPrimeEvent> for LightsFires {
    fn handle<'a>(
        &'a self,
        _server: &'a Arc<Server>,
        event: &'a mut ExplosionPrimeEvent,
    ) -> BoxFuture<'a, ()> {
        Box::pin(async move { event.fire = true })
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_plugin_lets_tnt_light_fires() -> Result<(), Box<dyn std::error::Error>> {
    let server = crate::test_support::TestServer::new();
    let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
    let fires = fireproof_floor(&world, &Block::OBSIDIAN);
    let place = BlockPos::new(8, 65, 8);
    for lights in [false, true] {
        if lights {
            server
                .plugin_manager
                .register_blocking::<ExplosionPrimeEvent, _>(
                    Arc::new(LightsFires),
                    EventPriority::Normal,
                    None,
                );
        }
        let tnt = TNTBlock::prepare(&world, &place, Block::TNT.default_state.id, None)
            .ok_or("not primed")?;
        // The fuse is saved with it.
        let mut nbt = NbtCompound::new();
        tnt.write_custom_nbt(&mut nbt);
        nbt.put_short("fuse", 1);
        tnt.read_custom_nbt(&nbt);
        tnt.tick(tnt.as_ref(), &server);
        assert_eq!(fires(&Block::FIRE) > 0, lights);
    }
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn packs_say_which_blocks_a_blast_leaves_nothing_of() -> Result<(), Box<dyn std::error::Error>>
{
    use crate::entity::ai::test_support::{load_pack, server};
    let folder = tempfile::tempdir()?;
    let server = server(&folder).await?;
    let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
    let pos = BlockPos::new(8, 64, 8);
    let empty = ChunkData::empty_sync(0, 0);
    world
        .level
        .loaded_chunks
        .insert(pos.chunk_position(), empty);
    let new_items = |block: &Block| {
        let items = || {
            let entities = world.entities.load();
            let kinds = entities.iter().map(|own| own.get_entity().entity_type);
            kinds.filter(|kind| *kind == &EntityType::ITEM).count()
        };
        let before = items();
        world.set_block_state(&pos, block.default_state.id, BlockFlags::NOTIFY_ALL);
        Explosion::new(4.0, pos.to_centered_f64(), BlockInteraction::Destroy).explode(&world);
        assert_eq!(world.get_block_state_id(&pos), Block::AIR.default_state.id);
        items() - before
    };
    assert_eq!(
        (new_items(&Block::DIRT), new_items(&Block::OAK_PLANKS)),
        (1, 1)
    );
    let list = "pumpkin/tags/block/drops_nothing_when_exploded.json";
    load_pack(&server, &[(list, serde_json::json!({"values": ["dirt"]}))])?;
    assert_eq!(
        (new_items(&Block::DIRT), new_items(&Block::OAK_PLANKS)),
        (0, 1)
    );
    load_pack(&server, &[])?;
    assert_eq!(new_items(&Block::DIRT), 1);
    server.shutdown().await;
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn mods_decide_which_blasts_light_fires() -> Result<(), Box<dyn std::error::Error>> {
    use crate::block::{BlockHitResult, NormalUseArgs};
    use crate::entity::ai::test_support::{java_sound_recipient, server_with_nether};
    use crate::entity::mob::creeper::CreeperEntity;
    use crate::entity::projectile::wind_charge::WindChargeEntity;
    use crate::entity::r#type::from_type;
    use crate::mods::questions::{LIGHTING_FIRES, tests::Answers};
    use crate::mods::{Answer, Mods};
    use crate::world::{mod_requests::ModRequest, mod_things::ModAction};
    use pumpkin_data::BlockDirection;
    use pumpkin_data::block_properties::{BedPart, WhiteBedLikeProperties};

    let pos = BlockPos::new(8, 65, 8);
    let middle = pos.to_centered_f64();
    let mut bed = WhiteBedLikeProperties::default(&Block::WHITE_BED);
    bed.part = BedPart::Head;
    let bed = bed.to_state_id(&Block::WHITE_BED);
    for lights in [true, false] {
        let answer = if lights { Answer::Yes } else { Answer::No };
        let mods: Arc<dyn Mods> = Arc::new(Answers {
            answers: vec![(LIGHTING_FIRES, answer, Vec::new())],
            news: std::sync::Mutex::default(),
        });
        let folder = tempfile::tempdir()?;
        let server = server_with_nether(&folder, Some(mods)).await?;
        let world = server.get_world_from_dimension(&Dimension::THE_NETHER);
        let (player, _peer) = java_sound_recipient(&server, &world, "Sleeper")?;
        let fires = fireproof_floor(&world, &Block::OBSIDIAN);
        let blast = |kind: &str| -> Result<(), Box<dyn std::error::Error>> {
            match kind {
                "TNT" => {
                    let tnt = TNTBlock::prepare(&world, &pos, Block::TNT.default_state.id, None)
                        .ok_or("not primed")?;
                    let mut nbt = NbtCompound::new();
                    tnt.write_custom_nbt(&mut nbt);
                    nbt.put_short("fuse", 1);
                    tnt.read_custom_nbt(&nbt);
                    tnt.tick(tnt.as_ref(), &server);
                }
                "creeper" => {
                    let entity = Entity::new(world.clone(), middle, &EntityType::CREEPER);
                    CreeperEntity::new(entity).explode();
                }
                "bed" => {
                    world.set_block_state(&pos, bed, BlockFlags::FORCE_STATE);
                    let behavior = world.block_registry.get_pumpkin_block(Block::WHITE_BED.id);
                    behavior.ok_or("no behavior")?.normal_use(NormalUseArgs {
                        server: &server,
                        world: &world,
                        block: &Block::WHITE_BED,
                        position: &pos,
                        player: &player,
                        hit: &BlockHitResult {
                            face: &BlockDirection::Up,
                            cursor_pos: &Vector3::new(0.5, 0.5, 0.5),
                        },
                    });
                }
                "wind charge" => {
                    let id = uuid::Uuid::new_v4();
                    let charge = from_type(&EntityType::WIND_CHARGE, middle, &world, id);
                    let charge = charge.cast_any().downcast_ref::<WindChargeEntity>();
                    charge.ok_or("no wind charge")?.create_explosion(middle);
                }
                _ => {
                    let action = ModAction::Explode {
                        position: middle,
                        power: 4.0,
                        breaks_blocks: true,
                        source: None,
                    };
                    let request = vec![ModRequest::Action(action)];
                    world.queue_mod_requests("kit".to_owned(), request, drop);
                    world.run_mod_requests();
                }
            }
            Ok(())
        };
        for kind in ["TNT", "creeper", "bed", "wind charge", "mod"] {
            // Only one block in three burns, and a wind charge reaches few of them.
            let mut lit = 0;
            for _ in 0..20 {
                blast(kind)?;
                lit += fires(&Block::FIRE);
            }
            assert_eq!(lit > 0, lights, "{kind}");
        }
        server.shutdown().await;
    }
    Ok(())
}
