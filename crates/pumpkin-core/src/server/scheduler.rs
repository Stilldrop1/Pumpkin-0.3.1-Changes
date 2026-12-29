use crate::server::Server;
use std::cmp::Ordering;
use std::collections::BinaryHeap;
use std::sync::Arc;
use std::sync::Mutex;

use pumpkin_nbt::{compound::NbtCompound, tag::NbtTag};
use pumpkin_world::world_info::MAXIMUM_SUPPORTED_WORLD_DATA_VERSION as CURRENT_DATA_VERSION;
use pumpkin_world::world_info::data_files::{read_saved_data, write_scheduled_events_stub};
use std::path::Path;
use tracing::warn;

pub(crate) const SAVE_FILE: &str = "scheduled_events.dat";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScheduledFunctionEvent {
    pub id: String,
    /// The game time of the overworld at which the function runs.
    pub trigger_tick: u64,
    pub function_name: String,
    pub is_tag: bool,
}

impl ScheduledFunctionEvent {
    fn from_nbt(tag: &NbtTag) -> Option<Self> {
        let NbtTag::Compound(event) = tag else {
            return None;
        };
        let callback = event.get_compound("callback")?;
        let function = callback.get_string("id")?;
        let kind = callback.get_string("type")?;
        let is_tag = kind.strip_prefix("minecraft:").unwrap_or(kind) == "function_tag";
        Some(Self {
            id: event.get_string("id")?.to_owned(),
            trigger_tick: u64::try_from(event.get_long("trigger_time")?).unwrap_or(0),
            function_name: if is_tag {
                format!("#{function}")
            } else {
                function.to_owned()
            },
            is_tag,
        })
    }

    fn to_nbt(&self) -> NbtTag {
        let (kind, function) = self
            .function_name
            .strip_prefix('#')
            .map_or(("minecraft:function", self.function_name.as_str()), |tag| {
                ("minecraft:function_tag", tag)
            });
        let mut callback = NbtCompound::new();
        callback.put_string("type", kind.to_owned());
        callback.put_string("id", function.to_owned());
        let mut event = NbtCompound::new();
        event.put_string("id", self.id.clone());
        event.put_long(
            "trigger_time",
            i64::try_from(self.trigger_tick).unwrap_or(i64::MAX),
        );
        event.put_compound("callback", callback);
        NbtTag::Compound(event)
    }
}

impl PartialOrd for ScheduledFunctionEvent {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for ScheduledFunctionEvent {
    fn cmp(&self, other: &Self) -> Ordering {
        other.trigger_tick.cmp(&self.trigger_tick)
    }
}

#[derive(Default)]
pub struct ScheduledFunctionQueue {
    queue: Mutex<BinaryHeap<ScheduledFunctionEvent>>,
}

impl ScheduledFunctionQueue {
    #[must_use]
    pub const fn new() -> Self {
        Self {
            queue: Mutex::new(BinaryHeap::new()),
        }
    }

    /// The functions that were still waiting when the world was saved.
    #[must_use]
    pub fn read(world_folder: &Path) -> Self {
        // An older version kept them in `level.dat`.
        if world_folder.join("level.dat").is_file()
            && let Err(error) = write_scheduled_events_stub(world_folder, CURRENT_DATA_VERSION)
        {
            warn!("Failed to take over the scheduled functions: {error}");
        }
        let data = read_saved_data(world_folder, SAVE_FILE).unwrap_or_else(|error| {
            warn!("Failed to read the scheduled functions: {error}");
            None
        });
        let events = data
            .as_ref()
            .and_then(|data| data.get_list("events"))
            .unwrap_or_default()
            .iter()
            .filter_map(ScheduledFunctionEvent::from_nbt)
            .collect();
        Self {
            queue: Mutex::new(events),
        }
    }

    /// The format of vanilla `TimerQueue`.
    #[must_use]
    pub fn to_save_data(&self) -> NbtCompound {
        let events = self
            .queue
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .iter()
            .map(ScheduledFunctionEvent::to_nbt)
            .collect();
        let mut data = NbtCompound::new();
        data.put_list("events", events);
        data
    }

    pub fn schedule(
        &self,
        id: String,
        trigger_tick: u64,
        function_name: String,
        is_tag: bool,
        replace: bool,
    ) {
        let mut queue = self
            .queue
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if replace {
            let mut retained = Vec::new();
            while let Some(event) = queue.pop() {
                if event.id != id {
                    retained.push(event);
                }
            }
            for event in retained {
                queue.push(event);
            }
        }
        queue.push(ScheduledFunctionEvent {
            id,
            trigger_tick,
            function_name,
            is_tag,
        });
    }

    pub fn remove(&self, id: &str) -> usize {
        let mut queue = self
            .queue
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut count = 0;
        let mut retained = Vec::new();
        while let Some(event) = queue.pop() {
            if event.id == id {
                count += 1;
            } else {
                retained.push(event);
            }
        }
        for event in retained {
            queue.push(event);
        }
        count
    }

    #[must_use]
    pub fn get_event_ids(&self) -> Vec<String> {
        let queue = self
            .queue
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut ids: Vec<String> = queue.iter().map(|e| e.id.clone()).collect();
        ids.sort();
        ids.dedup();
        ids
    }

    pub fn tick(&self, server: &Arc<Server>, current_tick: u64) {
        let mut to_run = Vec::new();
        {
            let mut queue = self
                .queue
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            while let Some(event) = queue.peek() {
                if event.trigger_tick > current_tick {
                    break;
                }
                if let Some(event) = queue.pop() {
                    to_run.push(event);
                }
            }
        }
        for event in to_run {
            let _ = crate::data::datapack::DatapackManager::execute_function_from_console(
                server,
                &event.function_name,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::ScheduledFunctionQueue;
    use crate::entity::ai::test_support::server;
    use pumpkin_data::dimension::Dimension;

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn scheduled_functions_are_back_after_a_restart() -> Result<(), Box<dyn std::error::Error>>
    {
        let folder = tempfile::tempdir()?;
        let first = server(&folder).await?;
        for name in ["pack:door", "#pack:lights"] {
            let id = name.to_owned();
            let tag = name.starts_with('#');
            first
                .scheduled_functions
                .schedule(id, 72_000, name.to_owned(), tag, true);
        }
        let overworld = first.get_world_from_dimension(&Dimension::OVERWORLD);
        overworld.save().await?;

        let restarted = server(&folder).await?;
        let waiting = |queue: &ScheduledFunctionQueue| {
            queue.queue.lock().map_or_else(
                |_| Vec::new(),
                |queue| {
                    let mut events = queue.clone().into_vec();
                    events.sort_by(|a, b| a.id.cmp(&b.id));
                    events
                },
            )
        };
        assert_eq!(waiting(&restarted.scheduled_functions).len(), 2);
        assert_eq!(
            waiting(&restarted.scheduled_functions),
            waiting(&first.scheduled_functions)
        );
        Ok(())
    }
}
