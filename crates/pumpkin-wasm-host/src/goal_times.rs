//! Keeps slow or hanging AI goals of plugins from holding up the server.
use std::collections::HashMap;
use std::future::Future;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};
use tokio::runtime::Handle;

/// How long the server waits for a goal. The plugin counts as hanging after that.
const LONGEST_WAIT: Duration = Duration::from_millis(250);
/// A call that takes longer is slow. A tick has 50 ms for everything.
const SLOW: Duration = Duration::from_millis(10);
/// A goal is turned off after this many slow calls in a row.
const SLOW_CALLS: u32 = 5;

/// The calls into the goals of one plugin.
pub struct GoalTimes {
    plugin: String,
    /// The calls that did not come back yet, although nobody waits for them any more.
    hanging: Arc<AtomicU32>,
    /// The slow calls in a row of each goal.
    slow: Mutex<HashMap<u32, u32>>,
}

impl GoalTimes {
    #[must_use]
    pub fn new(plugin: String) -> Self {
        Self {
            plugin,
            hanging: Arc::default(),
            slow: Mutex::default(),
        }
    }

    /// Whether the goal can be called. If not, it was turned off, or the plugin hangs.
    #[must_use]
    pub fn can_run(&self, goal: u32) -> bool {
        let slow = self.slow.lock().unwrap_or_else(PoisonError::into_inner);
        self.hanging.load(Ordering::Relaxed) == 0
            && slow.get(&goal).is_none_or(|calls| *calls < SLOW_CALLS)
    }

    /// Waits for a call, but not longer than the server can afford.
    pub async fn run<T: Send + 'static>(
        &self,
        runtime: &Handle,
        goal: u32,
        call: impl Future<Output = T> + Send + 'static,
    ) -> Option<T> {
        let started = Instant::now();
        let mut call = runtime.spawn(call);
        let answer = tokio::time::timeout(LONGEST_WAIT, &mut call).await;
        if answer.is_err() {
            tracing::error!(
                plugin = self.plugin,
                goal,
                "An AI goal of a plugin hangs. The goals of the plugin are skipped until it is done"
            );
            self.hanging.fetch_add(1, Ordering::Relaxed);
            let hanging = Arc::clone(&self.hanging);
            runtime.spawn(async move {
                let _ = call.await;
                hanging.fetch_sub(1, Ordering::Relaxed);
            });
        }
        self.count(goal, started.elapsed());
        answer.ok()?.ok()
    }

    fn count(&self, goal: u32, took: Duration) {
        let mut slow = self.slow.lock().unwrap_or_else(PoisonError::into_inner);
        if took <= SLOW {
            slow.remove(&goal);
            return;
        }
        let calls = slow.entry(goal).or_default();
        *calls += 1;
        if *calls == SLOW_CALLS {
            tracing::error!(
                plugin = self.plugin,
                goal,
                ?took,
                "An AI goal of a plugin is too slow and was turned off"
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{GoalTimes, SLOW, SLOW_CALLS};
    use std::time::Duration;
    use tokio::runtime::Handle;

    #[tokio::test]
    async fn a_hanging_goal_does_not_hold_up_the_server() {
        let times = GoalTimes::new("test".to_owned());
        let (finish, finished) = tokio::sync::oneshot::channel::<()>();
        let hanging = async {
            let _ = finished.await;
        };
        times.run(&Handle::current(), 1, hanging).await;
        assert!(!times.can_run(1) && !times.can_run(2));
        drop(finish);
        while !times.can_run(1) {
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
    }

    #[test]
    fn a_goal_that_is_always_slow_is_turned_off() {
        let times = GoalTimes::new("test".to_owned());
        for _ in 1..SLOW_CALLS {
            times.count(1, SLOW * 2);
        }
        times.count(1, SLOW);
        assert!(times.can_run(1));
        for _ in 0..SLOW_CALLS {
            times.count(1, SLOW * 2);
        }
        assert!(!times.can_run(1) && times.can_run(2));
    }
}
