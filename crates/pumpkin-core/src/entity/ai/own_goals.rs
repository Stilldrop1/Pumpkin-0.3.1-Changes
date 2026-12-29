//! The goals that mods give to their mobs.
use super::goal::{
    active_target::ActiveTargetGoal, avoid_entity::AvoidEntityGoal,
    escape_danger::EscapeDangerGoal, flee_sun::FleeSunGoal, leap_at_target::LeapAtTargetGoal,
    look_around::RandomLookAroundGoal, look_at_entity::LookAtEntityGoal,
    melee_attack::MeleeAttackGoal, open_door::OpenDoorGoal, revenge::RevengeGoal, swim::SwimGoal,
    wander_around::WanderAroundGoal,
};
use crate::entity::mob::MobEntity;
use pumpkin_data::entity::EntityType;
use pumpkin_data::mod_entities::{Goal, GoalKind};

pub fn add(mob: &MobEntity, goals: &[Goal]) {
    for goal in goals {
        add_one(mob, goal);
    }
}

fn add_one(mob: &MobEntity, goal: &Goal) {
    let named = goal.target.as_deref().map(|name| {
        let name = name.strip_prefix("minecraft:").unwrap_or(name);
        EntityType::from_name(name)
    });
    // The names were checked when the mobs were declared.
    let Some(target) = named.unwrap_or(Some(&EntityType::PLAYER)) else {
        return;
    };
    let (actions, targets) = (&mob.goals_selector, &mob.target_selector);
    let (priority, speed) = (goal.priority, goal.speed);
    match goal.kind {
        GoalKind::Swim => actions.add_own_goal(priority, Box::new(SwimGoal::default())),
        GoalKind::Panic => actions.add_own_goal(priority, EscapeDangerGoal::new(speed)),
        GoalKind::Wander => {
            actions.add_own_goal(priority, Box::new(WanderAroundGoal::water_avoiding(speed)));
        }
        GoalKind::LookAround => {
            actions.add_own_goal(priority, Box::new(RandomLookAroundGoal::default()));
        }
        GoalKind::LookAt => {
            let look = LookAtEntityGoal::at_kind(target, goal.range);
            actions.add_own_goal(priority, Box::new(look));
        }
        GoalKind::Avoid => {
            let avoid = AvoidEntityGoal::new(target, f64::from(goal.range), speed, speed);
            actions.add_own_goal(priority, Box::new(avoid));
        }
        GoalKind::FleeSun => actions.add_own_goal(priority, Box::new(FleeSunGoal::new(speed))),
        GoalKind::OpenDoor => actions.add_own_goal(priority, Box::new(OpenDoorGoal::new(true))),
        GoalKind::MeleeAttack => {
            actions.add_own_goal(priority, Box::new(MeleeAttackGoal::new(speed, false)));
        }
        GoalKind::Leap => actions.add_own_goal(priority, Box::new(LeapAtTargetGoal::new(0.4))),
        GoalKind::Hunt => {
            targets.add_own_goal(priority, ActiveTargetGoal::with_default(mob, target, true));
        }
        GoalKind::FightBack => targets.add_own_goal(priority, Box::new(RevengeGoal::new(true))),
    }
}
