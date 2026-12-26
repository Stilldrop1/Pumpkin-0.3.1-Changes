//! Time limits for goals of plugin mobs, so a slow plugin cannot hold up the server.
//!
//! All goals together may use [`TICK_LIMIT`] in a tick, the rest is skipped. A goal with a call
//! over [`CALL_LIMIT`] in [`MAX_STRIKES`] ticks in a row is never called again. A call that is
//! running is not interrupted.

use crate::LockIgnorePoison;
use std::collections::HashMap;
use std::sync::{LazyLock, Mutex};
use std::time::Duration;

const TICK_LIMIT: Duration = Duration::from_millis(5);
const CALL_LIMIT: Duration = Duration::from_millis(2);
const MAX_STRIKES: u32 = 3;

/// The address of the plugin and the id of its goal.
pub type GoalKey = (usize, u32);

/// What the goals of all plugins used.
pub static GOAL_BUDGET: LazyLock<GoalBudget> = LazyLock::new(GoalBudget::default);

#[derive(Default)]
struct GoalState {
    strikes: u32,
    /// The last tick with a call, and whether one of its calls took too long.
    last_tick: Option<(i32, bool)>,
    unloaded: bool,
}

#[derive(Default)]
struct BudgetState {
    tick: i32,
    used: Duration,
    goals: HashMap<GoalKey, GoalState>,
}

#[derive(Default)]
pub struct GoalBudget(Mutex<BudgetState>);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Admission {
    Run,
    /// The time of this tick is used up.
    NextTick,
    Unloaded,
}

impl BudgetState {
    const fn enter(&mut self, tick: i32) {
        if self.tick != tick {
            self.tick = tick;
            self.used = Duration::ZERO;
        }
    }
}

impl GoalBudget {
    /// Whether a goal may be called in this tick.
    pub fn admit(&self, goal: GoalKey, tick: i32) -> Admission {
        let mut state = self.0.lock_ignore_poison();
        state.enter(tick);
        if state.goals.get(&goal).is_some_and(|goal| goal.unloaded) {
            Admission::Unloaded
        } else if state.used < TICK_LIMIT {
            Admission::Run
        } else {
            Admission::NextTick
        }
    }

    /// Notes how long a call took. Returns whether the goal is unloaded because of it.
    pub fn record(&self, goal: GoalKey, tick: i32, elapsed: Duration) -> bool {
        let mut state = self.0.lock_ignore_poison();
        state.enter(tick);
        state.used += elapsed;
        let goal = state.goals.entry(goal).or_default();
        let already_slow = match goal.last_tick {
            Some((last, slow)) if last == tick => slow,
            Some((_, false)) => {
                goal.strikes = 0;
                false
            }
            _ => false,
        };
        let slow = elapsed > CALL_LIMIT;
        goal.last_tick = Some((tick, already_slow || slow));
        if goal.unloaded || already_slow || !slow {
            return false;
        }
        goal.strikes += 1;
        goal.unloaded = goal.strikes >= MAX_STRIKES;
        goal.unloaded
    }

    /// Forgets the goals of a plugin that is unloaded.
    pub fn forget_plugin(&self, plugin: usize) {
        self.0
            .lock_ignore_poison()
            .goals
            .retain(|(owner, _), _| *owner != plugin);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn goals_wait_for_the_next_tick_when_the_time_is_used_up() {
        let budget = GoalBudget::default();
        assert!(!budget.record((1, 1), 10, Duration::from_millis(5)));
        assert_eq!(budget.admit((1, 2), 10), Admission::NextTick);
        assert_eq!(budget.admit((1, 2), 11), Admission::Run);
    }

    #[test]
    fn a_goal_that_is_slow_three_ticks_in_a_row_is_unloaded() {
        let budget = GoalBudget::default();
        let (goal, slow, fast) = ((7, 4), Duration::from_millis(3), Duration::from_micros(100));
        assert!(!budget.record(goal, 1, slow));
        assert!(!budget.record(goal, 2, slow));
        // A tick in time starts the count again.
        assert!(!budget.record(goal, 3, fast));
        assert!(!budget.record(goal, 4, slow));
        assert!(!budget.record(goal, 4, slow));
        assert!(!budget.record(goal, 6, slow));
        assert!(budget.record(goal, 8, slow));
        assert_eq!(budget.admit(goal, 9), Admission::Unloaded);
        assert_eq!(budget.admit((7, 5), 9), Admission::Run);
        budget.forget_plugin(7);
        assert_eq!(budget.admit(goal, 10), Admission::Run);
    }
}
