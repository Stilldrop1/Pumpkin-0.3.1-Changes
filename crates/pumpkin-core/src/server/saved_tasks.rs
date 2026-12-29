//! Delayed and repeating plugin tasks that go on after a restart.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Mutex;

use pumpkin_nbt::{compound::NbtCompound, tag::NbtTag};
use pumpkin_world::world_info::data_files::read_saved_data;
use tracing::warn;

pub(crate) const SAVE_FILE: &str = "pumpkin_plugin_tasks.dat";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct SavedTask {
    ticks_left: u64,
    period: Option<u64>,
}

/// Tasks by plugin and name. A task that is due waits until its plugin says what to run, so
/// it isn't lost while the plugin is still loading or missing.
#[derive(Default)]
pub struct SavedTasks(Mutex<BTreeMap<(String, String), SavedTask>>);

impl SavedTasks {
    /// Runs the task after `delay` ticks, and then every `period` ticks if there is one.
    /// Replaces the plugin's task with the same name.
    pub fn schedule(&self, plugin: &str, name: &str, delay: u64, period: Option<u64>) {
        let task = SavedTask {
            ticks_left: delay,
            period: period.map(|ticks| ticks.max(1)),
        };
        self.lock()
            .insert((plugin.to_owned(), name.to_owned()), task);
    }

    /// Returns whether there was such a task.
    pub fn cancel(&self, plugin: &str, name: &str) -> bool {
        self.lock()
            .remove(&(plugin.to_owned(), name.to_owned()))
            .is_some()
    }

    pub(crate) fn tick(&self) {
        for task in self.lock().values_mut() {
            task.ticks_left = task.ticks_left.saturating_sub(1);
        }
    }

    /// Whether the task has to run now. A repeating task starts counting again.
    pub fn take_due(&self, plugin: &str, name: &str) -> bool {
        let key = (plugin.to_owned(), name.to_owned());
        let mut tasks = self.lock();
        let Some(task) = tasks.get_mut(&key).filter(|task| task.ticks_left == 0) else {
            return false;
        };
        if let Some(period) = task.period {
            task.ticks_left = period;
        } else {
            tasks.remove(&key);
        }
        true
    }

    #[must_use]
    pub fn read(world_folder: &Path) -> Self {
        let data = read_saved_data(world_folder, SAVE_FILE).unwrap_or_else(|error| {
            warn!("Failed to read the saved plugin tasks: {error}");
            None
        });
        let tasks = data
            .as_ref()
            .and_then(|data| data.get_list("tasks"))
            .unwrap_or_default()
            .iter()
            .filter_map(|tag| {
                let NbtTag::Compound(task) = tag else {
                    return None;
                };
                let ticks = |key| {
                    task.get_long(key)
                        .map(|ticks| u64::try_from(ticks).unwrap_or(0))
                };
                let key = (
                    task.get_string("plugin")?.to_owned(),
                    task.get_string("name")?.to_owned(),
                );
                let task = SavedTask {
                    ticks_left: ticks("ticks_left")?,
                    period: ticks("period"),
                };
                Some((key, task))
            })
            .collect();
        Self(Mutex::new(tasks))
    }

    #[must_use]
    pub fn to_save_data(&self) -> NbtCompound {
        let long = |ticks| i64::try_from(ticks).unwrap_or(i64::MAX);
        let tasks = self
            .lock()
            .iter()
            .map(|((plugin, name), task)| {
                let mut nbt = NbtCompound::new();
                nbt.put_string("plugin", plugin.clone());
                nbt.put_string("name", name.clone());
                nbt.put_long("ticks_left", long(task.ticks_left));
                if let Some(period) = task.period {
                    nbt.put_long("period", long(period));
                }
                NbtTag::Compound(nbt)
            })
            .collect();
        let mut data = NbtCompound::new();
        data.put_list("tasks", tasks);
        data
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, BTreeMap<(String, String), SavedTask>> {
        self.0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

#[cfg(test)]
mod tests {
    use crate::entity::ai::test_support::server;
    use pumpkin_data::dimension::Dimension;

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_task_set_for_one_hour_fires_after_a_restart()
    -> Result<(), Box<dyn std::error::Error>> {
        const HOUR: u64 = 20 * 60 * 60;
        let folder = tempfile::tempdir()?;
        let first = server(&folder).await?;
        first.saved_tasks.schedule("farm", "grow", HOUR, None);
        first.saved_tasks.schedule("farm", "water", HOUR, Some(5));
        first.saved_tasks.schedule("farm", "sell", HOUR, None);
        assert!(first.saved_tasks.cancel("farm", "sell"));
        for _ in 0..1_000 {
            first.saved_tasks.tick();
        }
        let overworld = first.get_world_from_dimension(&Dimension::OVERWORLD);
        overworld.save().await?;

        let restarted = server(&folder).await?;
        let tasks = &restarted.saved_tasks;
        for _ in 1_000..HOUR - 1 {
            tasks.tick();
        }
        assert!(!tasks.take_due("farm", "grow"));
        tasks.tick();
        assert!(!tasks.take_due("shop", "grow"));
        assert!(tasks.take_due("farm", "grow"));
        assert!(!tasks.take_due("farm", "grow"));
        assert!(!tasks.take_due("farm", "sell"));

        assert!(tasks.take_due("farm", "water"));
        assert!(!tasks.take_due("farm", "water"));
        for _ in 0..5 {
            tasks.tick();
        }
        assert!(tasks.take_due("farm", "water"));
        Ok(())
    }
}
