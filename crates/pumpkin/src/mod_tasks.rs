//! What mods want to run later. The world keeps it, so that it also runs after a restart.
use pumpkin_mod_loader::runtime::Status;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::{fs, io};
use tracing::error;

/// Plans a task of the mod that asks, or replaces the one with that name. The request is the name
/// with its length, the ticks until it runs, the ticks between two runs or 0, and its data.
pub const PLAN: u32 = 128;
/// Drops a task. The request is its name.
pub const DROP: u32 = 129;

const MAX_TASKS: usize = 256;
const MAX_NAME: usize = 256;
const MAX_DATA: usize = 4096;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Task {
    /// The id of the mod.
    pub owner: String,
    pub name: String,
    pub data: Vec<u8>,
    /// The age of the world.
    due: i64,
    every: u32,
}

#[derive(Default)]
struct State {
    now: i64,
    tasks: BTreeMap<(String, String), Task>,
    /// Whether the file is out of date.
    changed: bool,
}

pub struct Tasks {
    file: PathBuf,
    state: Mutex<State>,
}

impl Tasks {
    pub fn open(world: &Path) -> io::Result<Self> {
        let file = world.join("mod_tasks.json");
        let tasks: Vec<Task> = match fs::read(&file) {
            Ok(bytes) => serde_json::from_slice(&bytes)?,
            Err(error) if error.kind() == io::ErrorKind::NotFound => Vec::new(),
            Err(error) => return Err(error),
        };
        let tasks = tasks
            .into_iter()
            .map(|task| ((task.owner.clone(), task.name.clone()), task));
        let state = Mutex::new(State {
            tasks: tasks.collect(),
            ..State::default()
        });
        Ok(Self { file, state })
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn change(&self, owner: &str, operation: u32, request: &[u8]) -> Result<Vec<u8>, Status> {
        let mut state = self.state();
        if operation == DROP {
            let name = std::str::from_utf8(request).map_err(|_| Status::Malformed)?;
            let found = state.tasks.remove(&(owner.to_owned(), name.to_owned()));
            found.ok_or(Status::InvalidTarget)?;
        } else {
            let mut task = read_task(owner, request)?;
            task.due = task.due.saturating_add(state.now);
            let key = (task.owner.clone(), task.name.clone());
            let own = state.tasks.values().filter(|task| task.owner == owner);
            if !state.tasks.contains_key(&key) && own.count() >= MAX_TASKS {
                return Err(Status::Limit);
            }
            state.tasks.insert(key, task);
        }
        state.changed = true;
        Ok(Vec::new())
    }

    /// The tasks to run now. A task that repeats stays, and one that was missed runs once.
    pub fn take_due(&self, now: i64) -> Vec<Task> {
        let mut state = self.state();
        state.now = now;
        let due: Vec<_> = state
            .tasks
            .values()
            .filter(|task| task.due <= now)
            .cloned()
            .collect();
        for task in &due {
            let key = (task.owner.clone(), task.name.clone());
            if task.every == 0 {
                state.tasks.remove(&key);
                state.changed = true;
            } else if let Some(task) = state.tasks.get_mut(&key) {
                task.due = now.saturating_add(i64::from(task.every));
            }
        }
        due
    }

    /// Writes the file if a task came or went. Times of tasks that repeat are not worth a write.
    pub fn save(&self) {
        let mut state = self.state();
        if !std::mem::take(&mut state.changed) {
            return;
        }
        let tasks: Vec<_> = state.tasks.values().collect();
        let new = self.file.with_extension("tmp");
        let written = serde_json::to_vec(&tasks)
            .map_err(io::Error::from)
            .and_then(|bytes| fs::write(&new, bytes))
            .and_then(|()| fs::rename(&new, &self.file));
        drop(state);
        if let Err(problem) = written {
            error!("The tasks of mods could not be saved: {problem}");
        }
    }
}

/// `due` is still the time from now on.
fn read_task(owner: &str, request: &[u8]) -> Result<Task, Status> {
    let (length, rest) = request.split_first_chunk().ok_or(Status::Malformed)?;
    let length = u32::from_be_bytes(*length) as usize;
    let (name, rest) = rest.split_at_checked(length).ok_or(Status::Malformed)?;
    let (delay, rest) = rest.split_first_chunk().ok_or(Status::Malformed)?;
    let (every, data) = rest.split_first_chunk().ok_or(Status::Malformed)?;
    if name.len() > MAX_NAME || data.len() > MAX_DATA {
        return Err(Status::Limit);
    }
    Ok(Task {
        owner: owner.to_owned(),
        name: String::from_utf8(name.to_vec()).map_err(|_| Status::Malformed)?,
        data: data.to_vec(),
        due: i64::from(u32::from_be_bytes(*delay)),
        every: u32::from_be_bytes(*every),
    })
}

#[cfg(test)]
mod tests {
    use super::{DROP, PLAN, Tasks};
    use pumpkin_mod_loader::runtime::Status;

    #[test]
    fn tasks_run_again_after_a_restart() {
        let world = tempfile::tempdir().unwrap();
        let plan = |name: &str, delay: u32, every: u32| {
            let length = (name.len() as u32).to_be_bytes();
            let times = [delay.to_be_bytes(), every.to_be_bytes()].concat();
            [&length, name.as_bytes(), &times, &[7]].concat()
        };
        let names = |tasks: &Tasks, now| -> Vec<String> {
            tasks
                .take_due(now)
                .into_iter()
                .map(|task| task.name)
                .collect()
        };
        let tasks = Tasks::open(world.path()).unwrap();
        assert!(tasks.take_due(100).is_empty());
        tasks.change("kit", PLAN, &plan("often", 5, 10)).unwrap();
        tasks.change("kit", PLAN, &plan("once", 6, 0)).unwrap();
        tasks.change("kit", PLAN, &plan("never", 6, 0)).unwrap();
        tasks.change("kit", DROP, b"never").unwrap();
        // Another mod can not drop it.
        let other = tasks.change("bells", DROP, b"once");
        assert_eq!(other, Err(Status::InvalidTarget));
        assert_eq!(names(&tasks, 104), [""; 0]);
        assert_eq!(names(&tasks, 105), ["often"]);
        tasks.save();

        let tasks = Tasks::open(world.path()).unwrap();
        let due = tasks.take_due(200);
        assert_eq!(due.len(), 2);
        assert_eq!(
            (due[0].owner.as_str(), due[0].data.as_slice()),
            ("kit", &[7][..])
        );
        assert_eq!(names(&tasks, 209), [""; 0]);
        assert_eq!(names(&tasks, 210), ["often"]);
    }
}
