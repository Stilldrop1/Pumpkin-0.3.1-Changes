//! The running mods of a server, and what they listen to.
use crate::declarations::{Declaration, DeclaredMod, Listener};
use crate::lists::Lists;
use crate::runtime::{CallLimits, HostOperations, Phase, RunError, RunningMod, Status};
use crate::settings::Settings;
use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet};
use std::ops::RangeInclusive;
use std::sync::{Arc, Mutex, PoisonError};
use thiserror::Error;

/// Calls a function of another mod. The request is the name with its length, and then the data.
const CALL_MOD: u32 = 32;
/// Reads a setting of the mod that asks. The request is the part of the name after the id.
const READ_SETTING: u32 = 33;
/// Reads one entry of a list. The request is the name with its length, and then the index.
const READ_LIST: u32 = 34;
/// From 64 on, the server answers.
const OPERATIONS: &[RangeInclusive<u32>] = &[CALL_MOD..=READ_LIST, 64..=1023];

const NOTICE: Phase = Phase {
    export: "on-event",
    operations: OPERATIONS,
    replies: false,
};

const QUESTION: Phase = Phase {
    export: "on-question",
    operations: OPERATIONS,
    replies: true,
};
const FUNCTION: Phase = Phase {
    export: "on-call",
    operations: OPERATIONS,
    replies: true,
};

const TASK: Phase = Phase {
    export: "on-task",
    operations: OPERATIONS,
    replies: false,
};

const COMMAND: Phase = Phase {
    export: "on-command",
    operations: OPERATIONS,
    replies: true,
};

/// Code for one block, item or other thing of the mod.
const HOOK: Phase = Phase {
    export: "on-hook",
    operations: OPERATIONS,
    replies: true,
};

/// What mods want to happen.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum Answer {
    /// The game decides as it does without mods.
    #[default]
    Usual = 0,
    /// It happens, even if the game would not allow it.
    Yes = 1,
    No = 2,
}

/// What came out of a question.
pub struct Asked {
    pub answer: Answer,
    /// The data of the event, with the changes that mods made to it.
    pub data: Vec<u8>,
    /// The mods that failed and were stopped.
    pub failed: Vec<RunError>,
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum ListenError {
    #[error("{listener} listens to {event}, which this server does not have")]
    Unknown { listener: String, event: String },
    #[error("{first} and {second} both listen to {event}, which only one mod can answer")]
    Both {
        first: String,
        second: String,
        event: String,
    },
    #[error("{entry} is for the list {list}, which no mod has")]
    NoList { entry: String, list: String },
    #[error("the listeners {} all wait for each other", .0.join(", "))]
    Circle(Vec<String>),
}

struct Entry {
    slot: usize,
    name: String,
    hears_refused: bool,
}

struct Running {
    mods: Vec<Mutex<RunningMod>>,
    /// The mod of each function.
    functions: BTreeMap<String, usize>,
    ids: Vec<String>,
    settings: Settings,
    lists: Lists,
}

/// What a mod can ask for during a call.
struct Operations {
    running: Arc<Running>,
    /// The mod that asks.
    slot: usize,
    server: Arc<dyn HostOperations>,
    /// The mods that failed while this one called them.
    failed: Arc<Mutex<Vec<RunError>>>,
}

impl HostOperations for Operations {
    fn limit(&self, id: u32) -> Option<u32> {
        self.server.limit(id)
    }

    fn call(&self, operation: u32, request: &[u8], most: usize) -> Result<Vec<u8>, Status> {
        if operation == READ_SETTING {
            let key = std::str::from_utf8(request).map_err(|_| Status::Malformed)?;
            let name = format!("{}:{key}", self.running.ids[self.slot]);
            let value = self.running.settings.get(&name);
            return value.map(<[u8]>::to_vec).ok_or(Status::InvalidTarget);
        }
        if !matches!(operation, CALL_MOD | READ_LIST) {
            let id = &self.running.ids[self.slot];
            return self.server.call_from(id, operation, request, most);
        }
        let (length, rest) = request.split_first_chunk().ok_or(Status::Malformed)?;
        let length = u32::from_be_bytes(*length) as usize;
        let (name, rest) = rest.split_at_checked(length).ok_or(Status::Malformed)?;
        let name = std::str::from_utf8(name).map_err(|_| Status::Malformed)?;
        if operation == READ_LIST {
            let index = rest.try_into().map_err(|_| Status::Malformed)?;
            let index = u32::from_be_bytes(index) as usize;
            let entry = self.running.lists.entry(name, index);
            return entry.ok_or(Status::InvalidTarget);
        }
        let slot = *self
            .running
            .functions
            .get(name)
            .ok_or(Status::InvalidTarget)?;
        // Calls only go to mods that loaded earlier, so two mods never wait for each other.
        if slot >= self.slot {
            return Err(Status::WrongScope);
        }
        let reply = self
            .running
            .call(slot, FUNCTION, request.to_vec(), &self.server, &self.failed);
        match reply {
            Some(Ok(reply)) => Ok(reply.unwrap_or_default()),
            Some(Err(RunError::Denied { .. })) => Err(Status::Denied),
            Some(Err(error)) => {
                self.failed
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .push(error);
                Err(Status::InvalidTarget)
            }
            None => Err(Status::InvalidTarget),
        }
    }
}

impl Running {
    /// Nothing if the mod was stopped earlier.
    fn call(
        self: &Arc<Self>,
        slot: usize,
        phase: Phase,
        request: Vec<u8>,
        server: &Arc<dyn HostOperations>,
        failed: &Arc<Mutex<Vec<RunError>>>,
    ) -> Option<Result<Option<Vec<u8>>, RunError>> {
        let mut running = self.mods[slot]
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if running.is_stopped() {
            return None;
        }
        let operations = Arc::new(Operations {
            running: self.clone(),
            slot,
            server: server.clone(),
            failed: failed.clone(),
        });
        let number = server.begin(&self.ids[slot], phase.export, &request);
        let reply = running.call(phase, request, CallLimits::default(), operations);
        server.end(number, matches!(reply, Err(RunError::Stopped { .. })));
        Some(reply)
    }
}

/// Questions that one mod answers for the whole server.
const ONE_ANSWER: &[&str] = &["pumpkin:permission"];

/// The mods of a server. One mod handles one event at a time.
pub struct ModHost {
    content: Vec<Declaration>,
    running: Arc<Running>,
    /// By event, in the order that they run in.
    listeners: BTreeMap<String, Vec<Entry>>,
}

impl ModHost {
    /// Takes the mods in the order that they were loaded in. `events` are the ones that this
    /// server tells mods about.
    pub fn new(
        mods: Vec<DeclaredMod>,
        events: &[&str],
        settings: Settings,
    ) -> Result<Self, ListenError> {
        let mut by_event: BTreeMap<String, Vec<(usize, Listener)>> = BTreeMap::new();
        let ids = mods.iter().map(|declared| declared.running.id().to_owned());
        let ids = ids.collect();
        let mut content = Vec::new();
        let mut functions = BTreeMap::new();
        let mut running = Vec::with_capacity(mods.len());
        for (slot, declared) in mods.into_iter().enumerate() {
            for declaration in declared.declarations {
                let listener = match declaration {
                    Declaration::Listener(listener) => listener,
                    Declaration::Function { name } => {
                        functions.insert(name, slot);
                        continue;
                    }
                    // These are read before.
                    Declaration::Setting { .. } => continue,
                    other => {
                        content.push(other);
                        continue;
                    }
                };
                if !events.contains(&listener.event.as_str()) {
                    return Err(ListenError::Unknown {
                        listener: listener.name,
                        event: listener.event,
                    });
                }
                let same = by_event.entry(listener.event.clone()).or_default();
                if let Some((_, first)) = same.first()
                    && ONE_ANSWER.contains(&listener.event.as_str())
                {
                    return Err(ListenError::Both {
                        first: first.name.clone(),
                        second: listener.name,
                        event: listener.event,
                    });
                }
                same.push((slot, listener));
            }
            running.push(Mutex::new(declared.running));
        }
        let mut listeners = BTreeMap::new();
        for (event, same) in by_event {
            listeners.insert(event, order(same)?);
        }
        let lists = Lists::take(&mut content)
            .map_err(|(entry, list)| ListenError::NoList { entry, list })?;
        Ok(Self {
            content,
            running: Arc::new(Running {
                mods: running,
                functions,
                ids,
                settings,
                lists,
            }),
            listeners,
        })
    }

    /// The mods in the order that they were loaded in.
    pub fn ids(&self) -> impl Iterator<Item = &str> {
        self.running.ids.iter().map(String::as_str)
    }

    /// What the mods add to the game.
    #[must_use]
    pub fn content(&self) -> &[Declaration] {
        &self.content
    }

    #[must_use]
    pub fn settings(&self) -> &Settings {
        &self.running.settings
    }

    /// Whether a mod listens to `event`, so that its data is needed.
    #[must_use]
    pub fn listens(&self, event: &str) -> bool {
        self.listeners.contains_key(event)
    }

    /// Tells every listener of `event`. A mod that fails is stopped and returned once. The
    /// others still hear of it.
    pub fn notify(
        &self,
        event: &str,
        data: &[u8],
        operations: &Arc<dyn HostOperations>,
    ) -> Vec<RunError> {
        let mut failed = Vec::new();
        for entry in self.listeners.get(event).into_iter().flatten() {
            if let Some(Err(error)) = self.call(entry, NOTICE, data, operations, &mut failed) {
                failed.push(error);
            }
        }
        failed
    }

    /// Runs a task that the mod `id` planned. Returns the mods that failed.
    pub fn run_task(
        &self,
        id: &str,
        name: &str,
        data: &[u8],
        operations: &Arc<dyn HostOperations>,
    ) -> Vec<RunError> {
        let Some(slot) = self.ids().position(|other| other == id) else {
            return Vec::new();
        };
        let entry = Entry {
            slot,
            name: name.to_owned(),
            hears_refused: false,
        };
        let mut failed = Vec::new();
        if let Some(Err(error)) = self.call(&entry, TASK, data, operations, &mut failed) {
            failed.push(error);
        }
        failed
    }

    /// Runs the command `name` of a mod. Returns its reply if it did not fail, and the mods that
    /// failed.
    pub fn run_command(
        &self,
        name: &str,
        data: &[u8],
        operations: &Arc<dyn HostOperations>,
    ) -> (Option<Vec<u8>>, Vec<RunError>) {
        self.run_named(COMMAND, name, data, operations)
    }

    /// Runs the code that a mod has for its block, item or other thing `name`. The data starts
    /// with what happens to it. Returns the same as [`Self::run_command`].
    pub fn run_hook(
        &self,
        name: &str,
        data: &[u8],
        operations: &Arc<dyn HostOperations>,
    ) -> (Option<Vec<u8>>, Vec<RunError>) {
        self.run_named(HOOK, name, data, operations)
    }

    fn run_named(
        &self,
        phase: Phase,
        name: &str,
        data: &[u8],
        operations: &Arc<dyn HostOperations>,
    ) -> (Option<Vec<u8>>, Vec<RunError>) {
        let mut failed = Vec::new();
        let owner = name.split_once(':').map_or(name, |(owner, _)| owner);
        let Some(slot) = self.ids().position(|id| id == owner) else {
            return (None, failed);
        };
        let entry = Entry {
            slot,
            name: name.to_owned(),
            hears_refused: false,
        };
        let reply = match self.call(&entry, phase, data, operations, &mut failed) {
            None => None,
            Some(Ok(reply)) => Some(reply.unwrap_or_default()),
            Some(Err(error)) => {
                failed.push(error);
                None
            }
        };
        (reply, failed)
    }

    /// Asks the listeners of `event` one after another. Each gets the answer so far and the data
    /// as the ones before it left it. The last yes or "as usual" counts, but a no stays.
    /// `valid` checks changed data. A mod whose reply makes no sense is stopped, and its reply is
    /// not used.
    pub fn ask(
        &self,
        event: &str,
        data: Vec<u8>,
        valid: impl Fn(&[u8]) -> bool,
        operations: &Arc<dyn HostOperations>,
    ) -> Asked {
        let mut asked = Asked {
            answer: Answer::Usual,
            data,
            failed: Vec::new(),
        };
        for entry in self.listeners.get(event).into_iter().flatten() {
            let refused = asked.answer == Answer::No;
            if refused && !entry.hears_refused {
                continue;
            }
            let question = [&[asked.answer as u8], asked.data.as_slice()].concat();
            match self.call(entry, QUESTION, &question, operations, &mut asked.failed) {
                None => {}
                Some(Err(error)) => asked.failed.push(error),
                Some(Ok(reply)) => match read_reply(reply.as_deref(), &valid) {
                    Some(_) if refused => {}
                    Some((answer, changed)) => {
                        asked.answer = answer;
                        if let Some(changed) = changed {
                            asked.data = changed;
                        }
                    }
                    None => asked.failed.push(self.stop(entry)),
                },
            }
        }
        asked
    }

    fn stop(&self, entry: &Entry) -> RunError {
        let mut running = self.running.mods[entry.slot]
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        running.stop();
        RunError::Stopped {
            id: running.id().to_owned(),
            export: QUESTION.export,
            reason: format!("the reply of {} makes no sense", entry.name),
        }
    }

    /// Nothing if the mod was stopped earlier. Adds the other mods that failed to `failed`.
    fn call(
        &self,
        entry: &Entry,
        phase: Phase,
        data: &[u8],
        operations: &Arc<dyn HostOperations>,
        failed: &mut Vec<RunError>,
    ) -> Option<Result<Option<Vec<u8>>, RunError>> {
        let name = entry.name.as_bytes();
        let mut request = Vec::with_capacity(4 + name.len() + data.len());
        request.extend((name.len() as u32).to_be_bytes());
        request.extend(name);
        request.extend(data);
        let others = Arc::default();
        let reply = self
            .running
            .call(entry.slot, phase, request, operations, &others);
        failed.append(&mut others.lock().unwrap_or_else(PoisonError::into_inner));
        reply
    }
}

/// A reply is the answer, and then the new data if the mod changes it.
fn read_reply(
    reply: Option<&[u8]>,
    valid: impl Fn(&[u8]) -> bool,
) -> Option<(Answer, Option<Vec<u8>>)> {
    let (answer, data) = reply?.split_first()?;
    let answer = match answer {
        0 => Answer::Usual,
        1 => Answer::Yes,
        2 => Answer::No,
        _ => return None,
    };
    if data.is_empty() {
        return Some((answer, None));
    }
    valid(data).then(|| (answer, Some(data.to_vec())))
}

/// By priority, then in the order that the mods were loaded in, except where a listener asks to
/// run before or after another.
fn order(mut listeners: Vec<(usize, Listener)>) -> Result<Vec<Entry>, ListenError> {
    listeners.sort_by_key(|(_, listener)| Reverse(listener.priority));
    let mut waits: BTreeMap<String, BTreeSet<String>> = listeners
        .iter()
        .map(|(_, listener)| {
            let after = listener.after.iter().cloned().collect();
            (listener.name.clone(), after)
        })
        .collect();
    for (_, listener) in &listeners {
        for later in &listener.before {
            if let Some(waits) = waits.get_mut(later) {
                waits.insert(listener.name.clone());
            }
        }
    }
    let names: BTreeSet<_> = waits.keys().cloned().collect();
    for waits in waits.values_mut() {
        waits.retain(|name| names.contains(name));
    }

    let mut ordered = Vec::with_capacity(listeners.len());
    while !listeners.is_empty() {
        let ready = |(_, listener): &(usize, Listener)| waits[&listener.name].is_empty();
        let Some(next) = listeners.iter().position(ready) else {
            let names = listeners.into_iter().map(|(_, listener)| listener.name);
            return Err(ListenError::Circle(names.collect()));
        };
        let (slot, listener) = listeners.remove(next);
        for waits in waits.values_mut() {
            waits.remove(&listener.name);
        }
        ordered.push(Entry {
            slot,
            name: listener.name,
            hears_refused: listener.hears_refused,
        });
    }
    Ok(ordered)
}

#[cfg(test)]
mod tests {
    use super::{Answer, ListenError, ModHost, order};
    use crate::declarations::{
        DeclaredMod, FUNCTION, LIST, LIST_ENTRY, LISTENER, Listener, declare,
    };
    use crate::runtime::{HostOperations, RunLimits, Runtime};
    use crate::settings::Settings;
    use crate::test_guest::{guest, text};
    use std::sync::Arc;

    const JOIN: &str = "pumpkin:player_join";

    fn listener(name: &str, priority: i32, before: &[&str], after: &[&str]) -> (usize, Listener) {
        let names = |names: &[&str]| names.iter().map(|&name| name.into()).collect();
        let listener = Listener {
            name: name.into(),
            event: JOIN.into(),
            priority,
            before: names(before),
            after: names(after),
            hears_refused: false,
        };
        (0, listener)
    }

    fn started(runtime: &Runtime, id: &str, on_event: &str) -> DeclaredMod {
        let name = text(&format!("{id}:join"));
        let listener = [name, text(JOIN), vec![0; 13]].concat();
        let code = guest(&[(LISTENER, listener)], on_event);
        declare(runtime.start_component(id, &code).unwrap()).unwrap()
    }

    #[test]
    fn priorities_and_wishes_set_the_order() {
        let ordered = order(vec![
            listener("a:x", 0, &[], &["d:x", "gone:x"]),
            listener("b:x", -5, &[], &[]),
            listener("c:x", 10, &[], &[]),
            listener("d:x", 0, &["c:x"], &[]),
        ])
        .unwrap();
        let names: Vec<_> = ordered.iter().map(|entry| entry.name.as_str()).collect();
        assert_eq!(names, ["d:x", "c:x", "a:x", "b:x"]);

        let circle = order(vec![
            listener("a:x", 0, &["b:x"], &[]),
            listener("b:x", 0, &["a:x"], &[]),
        ]);
        let names = vec!["a:x".to_owned(), "b:x".to_owned()];
        assert_eq!(circle.err(), Some(ListenError::Circle(names)));
    }

    #[test]
    fn a_failing_listener_is_named_and_skipped() {
        let runtime = Runtime::new(RunLimits::default()).unwrap();
        // The second one only fails if it gets the data of the event, which starts at byte 14.
        let checks = "(if (i64.ne (call $request (i32.const 2)) (i64.const 0x0001020300000000)) (then (return (i32.const 0)))) unreachable";
        let start = || {
            vec![
                started(&runtime, "first", "unreachable"),
                started(&runtime, "third", checks),
                started(&runtime, "quiet", ""),
            ]
        };
        let host = ModHost::new(start(), &[JOIN], Settings::default()).unwrap();
        assert!(host.listens(JOIN) && !host.listens("pumpkin:other"));

        let operations: Arc<dyn HostOperations> = Arc::new(());
        let failed = host.notify(JOIN, &[0, 0, 0, 1, 2, 3], &operations);
        let failed: Vec<_> = failed.iter().map(ToString::to_string).collect();
        assert_eq!(failed.len(), 2, "{failed:?}");
        assert!(failed[0].starts_with("first was stopped in on-event"));
        assert!(failed[1].starts_with("third was stopped in on-event"));
        assert!(host.notify(JOIN, &[], &operations).is_empty());

        assert!(matches!(
            ModHost::new(start(), &[], Settings::default()),
            Err(ListenError::Unknown { .. })
        ));
    }

    #[test]
    fn only_one_mod_decides_about_permissions() {
        let runtime = Runtime::new(RunLimits::default()).unwrap();
        let event = super::ONE_ANSWER[0];
        let start = |id: &str| {
            let name = text(&format!("{id}:who"));
            let listener = [name, text(event), vec![0; 13]].concat();
            let code = guest(&[(LISTENER, listener)], "");
            declare(runtime.start_component(id, &code).unwrap()).unwrap()
        };
        let host = |mods| ModHost::new(mods, &[event], Settings::default());
        assert!(host(vec![start("first")]).is_ok());
        let both = ListenError::Both {
            first: "first:who".to_owned(),
            second: "second:who".to_owned(),
            event: event.to_owned(),
        };
        let refused = host(vec![start("first"), start("second")]);
        assert_eq!(refused.err(), Some(both));
    }

    #[test]
    fn mods_answer_yes_no_or_as_usual() {
        let runtime = Runtime::new(RunLimits::default()).unwrap();
        // Replies with these bytes.
        let reply = |bytes: &[u8]| {
            let mut word = [0; 8];
            word[..bytes.len()].copy_from_slice(bytes);
            let (length, word) = (bytes.len(), i64::from_be_bytes(word));
            format!(
                "(drop (call $begin_reply (i32.const {length})))
                (drop (call $push_reply (i64.const {word}) (i64.const 0) (i64.const 0) (i64.const 0)))
                (return (call $end_reply))"
            )
        };
        let ask = |replies: &[&[u8]]| {
            let ids = ["aa", "bb", "cc"];
            let mods = replies.iter().zip(ids);
            let mods = mods.map(|(bytes, id)| started(&runtime, id, &reply(bytes)));
            let host = ModHost::new(mods.collect(), &[JOIN], Settings::default()).unwrap();
            let operations: Arc<dyn HostOperations> = Arc::new(());
            let asked = host.ask(JOIN, vec![7], |data| data.len() == 1, &operations);
            (asked.answer, asked.data[0], asked.failed.len())
        };
        assert_eq!(ask(&[&[0]]), (Answer::Usual, 7, 0));
        assert_eq!(ask(&[&[1, 9], &[1]]), (Answer::Yes, 9, 0));
        // The third one is not asked after a no.
        assert_eq!(ask(&[&[1], &[2], &[1, 9]]), (Answer::No, 7, 0));
        // An unknown answer and data of the wrong size are not used.
        assert_eq!(ask(&[&[3], &[1, 9, 9], &[1, 8]]), (Answer::Yes, 8, 2));
    }

    #[test]
    fn a_mod_calls_a_function_of_another() {
        let runtime = Runtime::new(RunLimits::default()).unwrap();
        // Answers "yes" with the data 5, for a call and a question alike.
        let answer = "(drop (call $begin_reply (i32.const 2)))
            (drop (call $push_reply (i64.const 0x0105000000000000) (i64.const 0) (i64.const 0) (i64.const 0)))
            (return (call $end_reply))";
        let function = |name: &str| (FUNCTION, text(name));
        let start = |id: &str, name: &str, code: &str| {
            let code = guest(&[function(name)], code);
            declare(runtime.start_component(id, &code).unwrap()).unwrap()
        };
        // Calls "wires:on" and answers with what comes back.
        let caller = "(drop (call $begin (i32.const 32) (i32.const 12)))
            (drop (call $push (i64.const 0x0000000877697265) (i64.const 0x733a6f6e00000000) (i64.const 0) (i64.const 0)))
            (if (call $end) (then (return (i32.const 1))))
            (drop (call $begin_reply (i32.const 2)))
            (drop (call $push_reply (call $response (i32.const 0)) (i64.const 0) (i64.const 0) (i64.const 0)))
            (return (call $end_reply))";
        let ask = |mods| {
            let host = ModHost::new(mods, &[JOIN], Settings::default()).unwrap();
            let operations: Arc<dyn HostOperations> = Arc::new(());
            let asked = host.ask(JOIN, vec![7], |_| true, &operations);
            let failed: Vec<_> = asked.failed.iter().map(ToString::to_string).collect();
            (asked.data[0], failed)
        };
        let lamps = || started(&runtime, "lamps", caller);
        let found = ask(vec![start("wires", "wires:on", answer), lamps()]);
        assert_eq!(found, (5, vec![]));

        // Nobody offers it, or the mod loads later. The caller is told and can go on.
        let refused = (7, vec!["lamps refused on-question".to_owned()]);
        assert_eq!(ask(vec![lamps()]), refused);
        let later = ask(vec![lamps(), start("wires", "wires:on", answer)]);
        assert_eq!(later, refused);

        let (data, failed) = ask(vec![start("wires", "wires:on", "unreachable"), lamps()]);
        assert_eq!((data, failed.len()), (7, 2));
        assert!(failed[0].starts_with("wires was stopped in on-call"));
    }

    #[test]
    fn a_mod_reads_the_list_of_another() {
        let runtime = Runtime::new(RunLimits::default()).unwrap();
        // Reads the entry with this index from "wires:kinds" and stops if it is not there.
        let reader = |index: u32| {
            format!(
                "(drop (call $begin (i32.const 34) (i32.const 19)))
                (drop (call $push (i64.const 0x0000000b77697265) (i64.const 0x733a6b696e647300) (i64.const {}) (i64.const 0)))
                (if (call $end) (then (unreachable)))",
                u64::from(index) << 40
            )
        };
        for (index, failures) in [(0, 0), (1, 1)] {
            let wires = guest(&[(LIST, text("wires:kinds"))], "");
            let entry = [text("lamps:thin"), text("wires:kinds"), vec![7]].concat();
            let listener = [text("lamps:start"), text(JOIN), vec![0; 13]].concat();
            let things = [(LIST_ENTRY, entry), (LISTENER, listener)];
            let lamps = guest(&things, &reader(index));
            let start = |id: &str, code: &[u8]| {
                declare(runtime.start_component(id, code).unwrap()).unwrap()
            };
            let mods = vec![start("wires", &wires), start("lamps", &lamps)];
            let host = ModHost::new(mods, &[JOIN], Settings::default()).unwrap();
            let operations: Arc<dyn HostOperations> = Arc::new(());
            assert_eq!(host.notify(JOIN, &[], &operations).len(), failures);
        }
    }
}
