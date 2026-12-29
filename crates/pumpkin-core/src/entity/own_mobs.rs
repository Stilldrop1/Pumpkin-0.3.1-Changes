//! Runs the code that mods have for their own mobs, and steers mobs for mods.
use super::EntityBase;
use super::ai::pathfinder::NavigatorGoal;
use crate::mods::hooks::{Call, MobHook, Use};
use pumpkin_data::damage::DamageType;
use pumpkin_util::math::vector3::Vector3;
use std::sync::{Arc, PoisonError};
use uuid::Uuid;

/// What a mod tells a mob to do. Its own goals can still decide something else later.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum MobOrder {
    /// Walks to a place. A speed of 1 is its usual one.
    Walk(Vector3<f64>, f64),
    Look(Vector3<f64>),
    /// Fights an entity, or nothing.
    Fight(Option<Uuid>),
    /// Stops to walk.
    Stand,
    /// Goes away without a trace.
    Leave,
}

impl MobOrder {
    /// Whether all of its numbers can be used.
    #[must_use]
    pub fn is_possible(self) -> bool {
        let finite =
            |place: Vector3<f64>| [place.x, place.y, place.z].iter().all(|n| n.is_finite());
        match self {
            Self::Walk(place, speed) => finite(place) && speed > 0.0 && speed <= 16.0,
            Self::Look(place) => finite(place),
            Self::Fight(_) | Self::Stand | Self::Leave => true,
        }
    }

    pub(crate) fn run(self, entity: &dyn EntityBase) {
        let Some(mob) = entity.get_mob() else {
            return;
        };
        let own = mob.get_mob_entity();
        match self {
            Self::Walk(place, speed) => {
                let from = entity.get_entity().pos.load();
                let goal = NavigatorGoal::new(from, place, speed);
                own.steered().navigator().set_progress(goal);
            }
            Self::Look(place) => own
                .look_control
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .look_at_position(mob, place),
            Self::Fight(target) => {
                let world = entity.get_entity().world.load();
                own.set_target(target.and_then(|id| world.get_entity_by_uuid(id)));
            }
            Self::Stand => own.steered().navigator().stop(),
            Self::Leave => entity.get_entity().remove(),
        }
    }
}

/// Runs the code of a mod for its mob. Nothing comes back if it has none for this.
pub(crate) fn run(
    mob: &dyn EntityBase,
    hook: MobHook,
    more: impl FnOnce(Call) -> Call,
) -> Option<Vec<u8>> {
    let entity = mob.get_entity();
    let code = entity.entity_type.code();
    if code.hooks & hook.bit() == 0 {
        return None;
    }
    let world = entity.world.load_full();
    let call = Call::new(hook.name()).with(&*world);
    more(call.with(&entity.entity_uuid)).run(&world, entity.entity_type.resource_name)
}

pub(crate) fn tick(mob: &dyn EntityBase) {
    let entity = mob.get_entity();
    let age = entity.tick_count.load(std::sync::atomic::Ordering::Relaxed);
    if age % entity.entity_type.code().every.max(1) == 0 {
        run(mob, MobHook::Tick, |call| call);
    }
}

pub(crate) fn hurt(
    mob: &dyn EntityBase,
    damage_type: DamageType,
    attacker: Option<&dyn EntityBase>,
    lost_health: f32,
) {
    let attacker = attacker.map(|attacker| attacker.get_entity().entity_uuid);
    run(mob, MobHook::Hurt, |call| {
        call.with(&damage_type).with(&attacker).with(&lost_health)
    });
}

pub(crate) fn died(
    mob: &dyn EntityBase,
    damage_type: DamageType,
    attacker: Option<&dyn EntityBase>,
) {
    let attacker = attacker.map(|attacker| attacker.get_entity().entity_uuid);
    run(mob, MobHook::Died, |call| {
        call.with(&damage_type).with(&attacker)
    });
}

/// A click of a player. Nothing means that the game goes on as usual.
pub(crate) fn click(
    mob: &dyn EntityBase,
    player: &Arc<super::player::Player>,
    stack: &mut pumpkin_data::item_stack::ItemStack,
    hand: pumpkin_util::Hand,
) -> Option<bool> {
    let reply = run(mob, MobHook::Use, |call| {
        call.with(&player.gameprofile.id).with(&hand).with(&*stack)
    })?;
    match Use::read_with_stack(&reply, stack) {
        Use::Pass => None,
        Use::Done => Some(true),
        Use::Refused => Some(false),
    }
}

#[cfg(test)]
mod tests {
    use super::{Arc, DamageType, MobHook, MobOrder, Uuid, Vector3};
    use crate::entity::ai::test_support::{java_sound_recipient, server_with_mods};
    use crate::entity::missing::tests::add_test_mobs;
    use crate::entity::r#type::from_type;
    use crate::mods::hooks::tests::HookMods;
    use crate::world::mod_requests::{ModRequest, RequestRefusal};
    use pumpkin_data::dimension::Dimension;
    use pumpkin_data::entity::EntityType;
    use pumpkin_data::item_stack::ItemStack;
    use pumpkin_util::Hand;
    use std::sync::Mutex;
    use std::sync::mpsc::channel;

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_mob_runs_the_code_of_its_mod_and_follows_orders() -> TestResult {
        let hooks = [
            MobHook::Spawned,
            MobHook::Tick,
            MobHook::Hurt,
            MobHook::Died,
            MobHook::Use,
        ];
        add_test_mobs();
        let ran = Arc::new(Mutex::new(Vec::new()));
        let seen = ran.clone();
        let mods = HookMods(Box::new(move |name, data| {
            let hooks = [
                MobHook::Spawned,
                MobHook::Tick,
                MobHook::Hurt,
                MobHook::Died,
                MobHook::Use,
            ];
            let hook = hooks.into_iter().find(|hook| {
                data.windows(hook.name().len())
                    .any(|part| part == hook.name().as_bytes())
            });
            if name == "own:golem"
                && let Ok(mut seen) = seen.lock()
            {
                seen.extend(hook);
            }
            // The click is refused.
            vec![2]
        }));
        let folder = tempfile::tempdir()?;
        let server = server_with_mods(&folder, Arc::new(mods)).await?;
        let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
        let (player, _peer) = java_sound_recipient(&server, &world, "Clicker")?;
        let kind = EntityType::from_name("own:golem").ok_or("golem")?;
        let place = Vector3::new(0.5, 80.0, 0.5);
        let golem = from_type(kind, place, &world, Uuid::new_v4());
        assert!(world.spawn_entity(golem.clone()));
        let mut stack = ItemStack::EMPTY.clone();
        let clicked = golem.interact_with_hand(&player, &mut stack, Hand::Right);
        assert_eq!(clicked, Some(false));
        super::tick(golem.as_ref());

        let mob = golem.get_mob().ok_or("mob")?.get_mob_entity();
        let (send, answers) = channel();
        let order = |order| {
            let request = ModRequest::Order {
                mob: golem.get_entity().entity_uuid,
                order,
            };
            let send = send.clone();
            world.queue_mod_requests("own".to_owned(), vec![request], move |answer| {
                let _ = send.send(answer);
            });
            world.run_mod_requests();
        };
        order(MobOrder::Fight(Some(player.gameprofile.id)));
        assert_eq!(answers.recv()?, Ok(()));
        let target = mob.target.lock().map_err(|_| "lock")?.clone();
        let target = target.and_then(|target| target.upgrade()).ok_or("target")?;
        assert_eq!(target.get_entity().entity_uuid, player.gameprofile.id);
        order(MobOrder::Walk(place, f64::NAN));
        assert_eq!(answers.recv()?, Err(RequestRefusal::BadNumber));
        order(MobOrder::Walk(Vector3::new(4.5, 80.0, 0.5), 1.0));
        assert_eq!(answers.recv()?, Ok(()));
        assert!(!mob.steered().navigator().is_idle());

        golem.damage(golem.as_ref(), 1.0, DamageType::GENERIC);
        golem.damage(golem.as_ref(), 1000.0, DamageType::GENERIC_KILL);
        let ran = ran.lock().map_err(|_| "lock")?.clone();
        for hook in hooks {
            assert!(ran.contains(&hook), "{hook:?} did not run");
        }
        server.shutdown().await;
        Ok(())
    }
}
