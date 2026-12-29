//! What mods want to run later. The world keeps it, so that it also runs after a restart.
use pumpkin_mod_loader::runtime::Status;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::{fs, io};
use tracing::error;
use uuid::Uuid;

/// Plans a task of the mod that asks, or replaces the one with that name. The request is the name
/// with its length, the ticks until it runs, the ticks between two runs or 0, and its data.
pub const PLAN: u32 = 128;
/// Drops a task. The request is its name.
pub const DROP: u32 = 129;
/// Like [`PLAN`] for an entity, whose id is in front. The task waits while the entity is not
/// loaded or the player is away, and is forgotten when the entity dies or is removed.
pub const PLAN_FOR: u32 = 130;
/// Like [`DROP`], with the id of the entity in front.
pub const DROP_FOR: u32 = 131;

const MAX_TASKS: usize = 256;
const MAX_NAME: usize = 256;
const MAX_DATA: usize = 4096;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Task {
    /// The id of the mod.
    pub owner: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    entity: Option<Uuid>,
    pub data: Vec<u8>,
    /// The age of the world.
    due: i64,
    every: u32,
}

type Key = (String, String, Option<Uuid>);

impl Task {
    fn key(&self) -> Key {
        (self.owner.clone(), self.name.clone(), self.entity)
    }
}

#[derive(Default)]
struct State {
    now: i64,
    tasks: BTreeMap<Key, Task>,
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
        let tasks = tasks.into_iter().map(|task| (task.key(), task));
        let state = Mutex::new(State {
            tasks: tasks.collect(),
            ..State::default()
        });
        Ok(Self { file, state })
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// `here` says whether an entity is in a world.
    pub fn change(
        &self,
        owner: &str,
        operation: u32,
        request: &[u8],
        here: impl Fn(Uuid) -> bool,
    ) -> Result<Vec<u8>, Status> {
        let (entity, request) = if matches!(operation, PLAN_FOR | DROP_FOR) {
            let (id, rest) = request.split_first_chunk().ok_or(Status::Malformed)?;
            (Some(Uuid::from_bytes(*id)), rest)
        } else {
            (None, request)
        };
        if operation == PLAN_FOR && !entity.is_some_and(here) {
            return Err(Status::InvalidTarget);
        }
        let mut state = self.state();
        if matches!(operation, DROP | DROP_FOR) {
            let name = std::str::from_utf8(request).map_err(|_| Status::Malformed)?;
            let key = (owner.to_owned(), name.to_owned(), entity);
            let found = state.tasks.remove(&key);
            found.ok_or(Status::InvalidTarget)?;
        } else {
            let mut task = read_task(owner, request)?;
            task.due = task.due.saturating_add(state.now);
            task.entity = entity;
            let key = task.key();
            let own = state.tasks.values().filter(|task| task.owner == owner);
            if !state.tasks.contains_key(&key) && own.count() >= MAX_TASKS {
                return Err(Status::Limit);
            }
            state.tasks.insert(key, task);
        }
        state.changed = true;
        Ok(Vec::new())
    }

    /// Forgets the tasks of an entity that does not come back.
    pub fn forget(&self, entity: Uuid) {
        let mut state = self.state();
        let before = state.tasks.len();
        state.tasks.retain(|_, task| task.entity != Some(entity));
        state.changed |= state.tasks.len() < before;
    }

    /// The tasks to run now. A task that repeats stays, and one that was missed runs once. `here`
    /// says whether an entity is in a world.
    pub fn take_due(&self, now: i64, here: impl Fn(Uuid) -> bool) -> Vec<Task> {
        let mut state = self.state();
        state.now = now;
        let due = state.tasks.values().filter(|task| task.due <= now);
        let mut due: Vec<_> = due.cloned().collect();
        drop(state);
        // This looks into the worlds, so nothing is locked here.
        due.retain(|task| task.entity.is_none_or(&here));
        let mut state = self.state();
        for task in &due {
            let key = task.key();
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
        entity: None,
        data: data.to_vec(),
        due: i64::from(u32::from_be_bytes(*delay)),
        every: u32::from_be_bytes(*every),
    })
}

#[cfg(test)]
mod tests {
    use super::{DROP, DROP_FOR, PLAN, PLAN_FOR, Tasks};
    use pumpkin_mod_loader::runtime::Status;
    use uuid::Uuid;

    #[test]
    fn tasks_of_an_entity_wait_for_it() {
        let world = tempfile::tempdir().unwrap();
        let (cow, pig) = (Uuid::from_u128(1), Uuid::from_u128(2));
        let request = |id: Uuid, rest: &[u8]| [&id.into_bytes()[..], rest].concat();
        // Named "a", in 5 ticks, once.
        let plan = [0, 0, 0, 1, b'a', 0, 0, 0, 5, 0, 0, 0, 0];
        let tasks = Tasks::open(world.path()).unwrap();
        let change = |operation, id, rest: &[u8]| {
            tasks.change("kit", operation, &request(id, rest), |id| id == cow)
        };
        assert_eq!(change(PLAN_FOR, pig, &plan), Err(Status::InvalidTarget));
        change(PLAN_FOR, cow, &plan).unwrap();
        assert_eq!(change(DROP_FOR, pig, b"a"), Err(Status::InvalidTarget));
        assert!(tasks.take_due(9, |_| false).is_empty());
        tasks.save();

        let tasks = Tasks::open(world.path()).unwrap();
        assert!(tasks.take_due(10, |_| false).is_empty());
        assert_eq!(tasks.take_due(11, |id| id == cow).len(), 1);
        assert!(tasks.take_due(12, |_| true).is_empty());

        let again = tasks.change("kit", PLAN_FOR, &request(cow, &plan), |_| true);
        again.unwrap();
        tasks.forget(pig);
        assert_eq!(tasks.state().tasks.len(), 1);
        tasks.forget(cow);
        assert!(tasks.take_due(99, |_| true).is_empty());
    }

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
                .take_due(now, |_| true)
                .into_iter()
                .map(|task| task.name)
                .collect()
        };
        let tasks = Tasks::open(world.path()).unwrap();
        assert!(tasks.take_due(100, |_| true).is_empty());
        let change =
            |owner, operation, request: &[u8]| tasks.change(owner, operation, request, |_| false);
        change("kit", PLAN, &plan("often", 5, 10)).unwrap();
        change("kit", PLAN, &plan("once", 6, 0)).unwrap();
        change("kit", PLAN, &plan("never", 6, 0)).unwrap();
        change("kit", DROP, b"never").unwrap();
        // Another mod can not drop it.
        let other = change("bells", DROP, b"once");
        assert_eq!(other, Err(Status::InvalidTarget));
        assert_eq!(names(&tasks, 104), [""; 0]);
        assert_eq!(names(&tasks, 105), ["often"]);
        tasks.save();

        let tasks = Tasks::open(world.path()).unwrap();
        let due = tasks.take_due(200, |_| true);
        assert_eq!(due.len(), 2);
        assert_eq!(
            (due[0].owner.as_str(), due[0].data.as_slice()),
            ("kit", &[7][..])
        );
        assert_eq!(names(&tasks, 209), [""; 0]);
        assert_eq!(names(&tasks, 210), ["often"]);
    }
}
