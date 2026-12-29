//! Every way to teleport asks once, moves, waits for the client and tells the mods.
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::sync::{Arc, Mutex};

use pumpkin_data::{BlockDirection, dimension::Dimension, entity::EntityType};
use pumpkin_protocol::java::server::play::SConfirmTeleport;
use pumpkin_util::math::{position::BlockPos, vector3::Vector3};
use pumpkin_world::chunk::ChunkData;

use super::ai::test_support::{java_sound_recipient, server_with_mods};
use super::projectile::{ProjectileHit, ender_pearl::EnderPearlEntity};
use super::r#type::from_type;
use super::{Entity, EntityBase};
use crate::command::CommandSender;
use crate::entity::player::Player;
use crate::mods::questions::{TELEPORTED, tests::Answers};
use crate::plugin::api::events::player::player_teleport::{PlayerTeleportEvent, TeleportCause};
use crate::plugin::event_change_tests::change;
use crate::server::Server;
use crate::world::{World, portal::TeleportTransition};

type TestResult = Result<(), Box<dyn std::error::Error>>;

const START: Vector3<f64> = Vector3::new(4.5, 70.0, 4.5);
const GOAL: Vector3<f64> = Vector3::new(10.5, 80.0, 10.5);
const OTHER: Vector3<f64> = Vector3::new(12.5, 90.0, 12.5);

fn pearl(_: &Arc<Server>, world: &Arc<World>, player: &Arc<Player>) {
    let entity = Entity::new(world.clone(), GOAL, &EntityType::ENDER_PEARL);
    let pearl = EnderPearlEntity::new_shot(entity, player.get_entity());
    // It teleports to where the pearl was before it hit.
    pearl.get_entity().last_pos.store(GOAL);
    pearl.on_hit(ProjectileHit::Block {
        pos: BlockPos::floored_v(GOAL).down(),
        face: BlockDirection::Up,
        hit_pos: GOAL,
        normal: Vector3::new(0.0, 1.0, 0.0),
        world_border: false,
    });
}

fn command(server: &Arc<Server>, world: &Arc<World>, _: &Arc<Player>) {
    let source = CommandSender::Console.into_source(server);
    let source = source.with_world(world.clone());
    let dispatcher = server.command_dispatcher.load();
    let _ = dispatcher.run_command(&source, "tp Traveler 10.5 80.0 10.5");
}

fn portal(_: &Arc<Server>, world: &Arc<World>, player: &Arc<Player>) {
    let traveler: Arc<dyn EntityBase> = player.clone();
    let transition = TeleportTransition {
        new_world: world.clone(),
        position: GOAL,
        yaw: None,
        pitch: None,
        relative_rotation: false,
        missing_respawn_block: false,
    };
    Entity::complete_portal_teleport(world, &traveler, TeleportCause::NetherPortal, transition);
}

fn plugin(_: &Arc<Server>, world: &Arc<World>, player: &Arc<Player>) {
    player.teleport(GOAL, None, None, world.clone());
}

type Way = fn(&Arc<Server>, &Arc<World>, &Arc<Player>);

#[derive(Clone, Copy, Debug, PartialEq)]
enum Company {
    Alone,
    /// A cow rides the player.
    Carries,
    /// The player sits in a boat.
    Rides,
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn every_way_to_teleport_asks_once_moves_and_reports() -> TestResult {
    let ways: [(&str, Way); 4] = [
        ("pearl", pearl),
        ("command", command),
        ("portal", portal),
        ("plugin", plugin),
    ];
    for (name, way) in ways {
        for company in [Company::Alone, Company::Carries, Company::Rides] {
            // One that sits in something can not use a portal.
            if name == "portal" && company == Company::Rides {
                continue;
            }
            for (stop, to) in [(false, GOAL), (true, GOAL), (false, OTHER)] {
                teleport(name, way, company, stop, to).await?;
            }
        }
    }
    Ok(())
}

async fn teleport(
    name: &str,
    way: Way,
    company: Company,
    stop: bool,
    to: Vector3<f64>,
) -> TestResult {
    let case = format!("{name} {company:?} {stop} {to:?}");
    let mods = Arc::new(Answers {
        answers: Vec::new(),
        news: Mutex::default(),
    });
    let folder = tempfile::tempdir()?;
    let server = server_with_mods(&folder, mods.clone()).await?;
    let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
    let chunks = &world.level.loaded_chunks;
    chunks.insert(BlockPos::ZERO.chunk_position(), ChunkData::empty_sync(0, 0));
    let (player, _peer) = java_sound_recipient(&server, &world, "Traveler")?;
    player.set_client_loaded(true);
    player.get_entity().set_pos(START);
    let asked = Arc::new(AtomicU32::new(0));
    let count = asked.clone();
    change(&server, move |event: &mut PlayerTeleportEvent| {
        count.fetch_add(1, Relaxed);
        assert_eq!((event.from, event.to), (START, GOAL));
        event.to = to;
        event.cancelled = stop;
    });
    let make = |kind| {
        let entity = from_type(kind, START, &world, uuid::Uuid::new_v4());
        assert!(world.add_entity_silent(entity.clone()));
        entity
    };
    let body = player.get_entity();
    let other = match company {
        Company::Alone => None,
        Company::Carries => {
            let cow = make(&EntityType::COW);
            body.try_add_passenger(player.clone(), cow.clone());
            Some(cow)
        }
        Company::Rides => {
            let boat = make(&EntityType::OAK_BOAT);
            boat.get_entity()
                .try_add_passenger(boat.clone(), player.clone());
            body.set_pos(START);
            Some(boat)
        }
    };
    // Whether the two are still together, from both sides.
    let together = || {
        let other = other.as_ref()?;
        let (vehicle, rider) = match company {
            Company::Rides => (other.get_entity(), body),
            _ => (body, other.get_entity()),
        };
        let passengers = vehicle.passengers.lock().ok()?;
        let sits = !passengers.is_empty();
        assert_eq!(sits, rider.has_vehicle(), "{case}");
        Some(sits)
    };
    let company_before = other.as_ref().map(|_| true);
    assert_eq!(together(), company_before, "{case}");
    let told = || {
        let news = mods.news.lock().map(|news| news.clone());
        let news = news.unwrap_or_default();
        news.iter().filter(|news| *news == TELEPORTED).count()
    };

    way(&server, &world, &player);
    assert_eq!(asked.load(Relaxed), 1, "{case}");
    let place = if stop { START } else { to };
    assert_eq!(body.pos.load(), place, "{case}");
    // It leaves what it sits in, and what sits on it comes along.
    let still = company_before.map(|_| stop || company == Company::Carries);
    assert_eq!(together(), still, "{case}");

    assert_eq!(told(), 0, "{case}");
    let java = player.client.java().ok_or("a Java client")?;
    let confirm = SConfirmTeleport {
        teleport_id: player.teleport_id_count.load(Relaxed).into(),
        position: place,
        yaw: 0.0,
        pitch: 0.0,
    };
    if !stop {
        java.handle_confirm_teleport(&player, &confirm);
        assert_eq!(told(), 1, "{case}");
    }
    player.remove().await;
    server.shutdown().await;
    Ok(())
}
