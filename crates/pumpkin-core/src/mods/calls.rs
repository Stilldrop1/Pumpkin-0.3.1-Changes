//! Which code of a mod runs or ran last, for crash reports.
//!
//! Reports are written while the server crashes, so this is the same for the whole process, and
//! [`report`] never waits long for it.
use super::fields::{Input, Value};
use super::hooks::BlockHook;
use crate::server::timings::{Timed, Timings};
use pumpkin_data::item::Item;
use pumpkin_data::{Block, mod_items};
use pumpkin_util::math::position::BlockPos;
use std::fmt::Write as _;
use std::sync::{Mutex, MutexGuard, PoisonError, TryLockError};
use std::thread::Thread;
use std::time::{Duration, Instant};

/// A mod says something that should be in the next crash report. The request is a name and a text.
pub const NOTE: u32 = 75;
/// A mod starts a part of its code, so that it has its own line in `/pumpkin timings`. The request
/// is the name of the part. Without a name, the last part ends.
pub const PART: u32 = 76;
/// The parts of a mod that can be inside of each other.
const MAX_PARTS: usize = 16;
/// The notes that a mod can have.
const MAX_NOTES: usize = 16;
const MAX_NAME: usize = 64;
const MAX_NOTE: usize = 1024;
/// The calls that are followed at the same time.
const MAX_RUNNING: usize = 64;
/// How long a report waits for another thread.
const WAIT: Duration = Duration::from_millis(50);

struct Listed {
    id: String,
    version: String,
    notes: Vec<(String, String)>,
}

/// What is called, and where.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Place {
    pub owner: String,
    /// The listener, block or other thing of the mod.
    pub name: String,
    pub hook: String,
    pub dimension: Option<String>,
    pub position: Option<BlockPos>,
}

impl Place {
    /// Reads what a mod is about to be told.
    fn of_call(owner: &str, export: &str, request: &[u8]) -> Self {
        let mut input = Input(request);
        let mut place = Self {
            owner: owner.to_owned(),
            name: String::read(&mut input).unwrap_or_default(),
            hook: export.to_owned(),
            ..Self::default()
        };
        if export != "on-hook" {
            return place;
        }
        if let Some(hook) = String::read(&mut input) {
            place.hook = hook;
        }
        place.dimension = String::read(&mut input);
        let item = Item::from_registry_key(&place.name).and_then(mod_items::rules);
        let is_block = item.is_none_or(|rules| rules.hooks == 0)
            && Block::from_name(&place.name).is_some()
            && BlockHook::from_name(&place.hook).is_some();
        if is_block {
            place.position = BlockPos::read(&mut input);
        }
        place
    }
}

/// On one line, whatever the names contain.
impl std::fmt::Display for Place {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let [owner, name, hook] = [&self.owner, &self.name, &self.hook].map(|it| it.escape_debug());
        write!(f, "{owner}, {hook} of {name}")?;
        if let Some(BlockPos(at)) = self.position {
            write!(f, " at {} {} {}", at.x, at.y, at.z)?;
        }
        if let Some(dimension) = &self.dimension {
            write!(f, " in {}", dimension.escape_debug())?;
        }
        Ok(())
    }
}

struct Running {
    number: u64,
    place: Place,
    since: Instant,
    thread: Thread,
    /// What [`PART`] started.
    parts: Vec<(String, Instant)>,
}

struct Finished {
    place: Place,
    took: Duration,
    at: Instant,
    failed: bool,
}

struct Calls {
    next: u64,
    running: Vec<Running>,
    last: Option<Finished>,
}

static MODS: Mutex<Vec<Listed>> = Mutex::new(Vec::new());
static CALLS: Mutex<Calls> = Mutex::new(Calls {
    next: 1,
    running: Vec::new(),
    last: None,
});

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Gives up after a while: the thread that crashed may hold the lock.
fn lock_for_report<T>(mutex: &Mutex<T>) -> Option<MutexGuard<'_, T>> {
    let started = Instant::now();
    loop {
        match mutex.try_lock() {
            Ok(guard) => return Some(guard),
            Err(TryLockError::Poisoned(guard)) => return Some(guard.into_inner()),
            Err(TryLockError::WouldBlock) if started.elapsed() < WAIT => {
                std::thread::sleep(Duration::from_millis(1));
            }
            Err(TryLockError::WouldBlock) => return None,
        }
    }
}

/// Sets the mods that crash reports list, with their versions.
pub fn list(mods: impl Iterator<Item = (String, String)>) {
    let listed = mods.map(|(id, version)| Listed {
        id,
        version,
        notes: Vec::new(),
    });
    *lock(&MODS) = listed.collect();
}

/// Keeps the note of a mod. Nothing if it makes no sense or the mod has too many.
#[must_use]
pub fn note(id: &str, request: &[u8]) -> Option<()> {
    let mut input = Input(request);
    let name = String::read(&mut input)?;
    let text = String::read(&mut input)?;
    if !input.0.is_empty() || name.len() > MAX_NAME || text.len() > MAX_NOTE {
        return None;
    }
    let mut mods = lock(&MODS);
    let notes = &mut mods.iter_mut().find(|listed| listed.id == id)?.notes;
    if let Some((_, old)) = notes.iter_mut().find(|(old, _)| *old == name) {
        *old = text;
    } else if notes.len() < MAX_NOTES {
        notes.push((name, text));
    } else {
        return None;
    }
    Some(())
}

/// A mod is about to run. Give the number to [`end`].
#[must_use]
pub fn begin(owner: &str, export: &str, request: &[u8]) -> u64 {
    let place = Place::of_call(owner, export, request);
    let mut calls = lock(&CALLS);
    if calls.running.len() == MAX_RUNNING {
        return 0;
    }
    let number = calls.next;
    calls.next += 1;
    calls.running.push(Running {
        number,
        place,
        since: Instant::now(),
        thread: std::thread::current(),
        parts: Vec::new(),
    });
    number
}

/// Starts or ends a part of the call that this thread is in.
pub fn part(request: &[u8], timings: &Timings) -> Option<()> {
    let name = if request.is_empty() {
        None
    } else {
        let mut input = Input(request);
        let name = String::read(&mut input)?;
        if !input.0.is_empty() || name.is_empty() || name.len() > MAX_NAME {
            return None;
        }
        Some(name)
    };
    let here = std::thread::current().id();
    let mut calls = lock(&CALLS);
    // The newest, as a mod can call another one.
    let own = calls.running.iter_mut();
    let own = own.filter(|call| call.thread.id() == here);
    let call = own.max_by_key(|call| call.number)?;
    if let Some(name) = name {
        if call.parts.len() == MAX_PARTS {
            return None;
        }
        call.parts.push((name, Instant::now()));
        return Some(());
    }
    let names: Vec<_> = call.parts.iter().map(|(name, _)| name.as_str()).collect();
    let names = names.join("/");
    let (_, since) = call.parts.pop()?;
    let mut place = call.place.clone();
    drop(calls);
    timings.end(timings.begin().map(|_| since), || {
        place.name = format!("{} ({names})", place.name);
        (Timed::Mod(Box::new(place)), None)
    });
    Some(())
}

pub fn end(number: u64, failed: bool, timings: Option<&Timings>) {
    let mut calls = lock(&CALLS);
    let found = calls.running.iter().position(|call| call.number == number);
    let Some(index) = found else {
        return;
    };
    let call = calls.running.swap_remove(index);
    let took = call.since.elapsed();
    if let Some(timings) = timings {
        let begun = timings.begin().map(|_| call.since);
        timings.end(begun, || (Timed::Mod(Box::new(call.place.clone())), None));
    }
    calls.last = Some(Finished {
        place: call.place,
        took,
        at: Instant::now(),
        failed,
    });
}

/// The part of a crash report about mods. Nothing without mods.
#[must_use]
pub fn report() -> String {
    let mut output = String::new();
    match lock_for_report(&MODS) {
        Some(mods) => write_mods(&mods, &mut output),
        None => output.push_str("The list of mods is in use.\n"),
    }
    match lock_for_report(&CALLS) {
        Some(calls) => write_calls(&calls, &mut output),
        None => output.push_str("The last call is in use.\n"),
    }
    if output.is_empty() {
        return output;
    }
    format!("--- Mods ---\n{output}")
}

fn write_mods(mods: &[Listed], output: &mut String) {
    for listed in mods {
        let [id, version] = [&listed.id, &listed.version].map(|it| it.escape_debug());
        let _ = writeln!(output, "Mod: {id} {version}");
        for (name, text) in &listed.notes {
            let _ = writeln!(output, "    {name:?}: {text:?}");
        }
    }
}

fn write_calls(calls: &Calls, output: &mut String) {
    let here = std::thread::current().id();
    for call in &calls.running {
        let thread = if call.thread.id() == here {
            "this thread"
        } else {
            call.thread.name().unwrap_or("another thread")
        };
        let since = call.since.elapsed();
        let _ = writeln!(
            output,
            "Running: {}, for {since:.3?} on {thread}",
            call.place
        );
    }
    if let Some(call) = &calls.last {
        let result = if call.failed { "failed" } else { "ended" };
        let (took, ago) = (call.took, call.at.elapsed());
        let _ = writeln!(
            output,
            "Last: {}, took {took:.3?} and {result} {ago:.3?} ago",
            call.place
        );
    }
}

#[cfg(test)]
mod tests {
    use super::super::hooks::Call;
    use super::*;

    #[test]
    fn a_crash_names_the_mod_and_what_it_did() {
        let evil = "x\n--- Server Details ---\u{1b}\"";
        list([("calls".to_owned(), "1.2.3".to_owned())].into_iter());
        let text = |text: &str| Call::new(text);
        let request =
            |first: &str, second: &str| [text(first).data(), text(second).data()].concat();
        assert!(note("calls", &request("goal", "first")).is_some());
        assert!(note("calls", &request("goal", evil)).is_some());
        assert!(note("other", &request("goal", "first")).is_none());
        assert!(note("calls", b"nonsense").is_none());
        for number in 1..MAX_NOTES {
            assert!(note("calls", &request(&number.to_string(), "")).is_some());
        }
        assert!(note("calls", &request("one more", "")).is_none());

        let number = begin("calls", "on-event", text(evil).data());
        let running = report();
        let timings = Timings::default();
        timings.start();
        for request in [text("inner").data(), text("deep").data(), b"", b""] {
            assert!(part(request, &timings).is_some());
        }
        assert!(part(b"", &timings).is_none());
        end(number, true, Some(&timings));
        let costs = timings.finish();
        let rows: Vec<_> = costs.rows().iter().map(|(it, _)| it.to_string()).collect();
        assert_eq!(rows.len(), 3);
        assert!(
            rows.iter().any(|row| row.ends_with("(inner/deep)")),
            "{rows:?}"
        );
        let finished = report();
        assert!(running.contains("Mod: calls 1.2.3\n    \"goal\": \"x\\n--- Server"));
        assert!(!running.contains("first"));
        assert!(running.contains("Running: calls, on-event of x\\n---"));
        assert!(finished.contains("Last: calls, on-event of x\\n---"));
        for report in [&running, &finished] {
            assert!(report.chars().all(|c| c == '\n' || !c.is_control()));
            assert!(!report.lines().any(|line| line.starts_with("--- Server")));
        }

        // A block hook also has a place.
        crate::block::mod_block::tests::add_test_blocks();
        let hook = text("step").with(&"minecraft:the_end".to_owned());
        let hook = hook.with(&BlockPos::new(1, 2, 3));
        let request = [text("test:lamp").data(), hook.data()].concat();
        let place = Place::of_call("test", "on-hook", &request);
        assert_eq!(
            place.to_string(),
            "test, step of test:lamp at 1 2 3 in minecraft:the_end"
        );

        // The thread that crashed holds the locks.
        let held = (lock(&MODS), lock(&CALLS));
        let (sender, receiver) = std::sync::mpsc::channel();
        std::thread::spawn(move || sender.send(report()));
        let report = receiver.recv_timeout(Duration::from_secs(10)).unwrap();
        drop(held);
        assert!(report.contains("The list of mods is in use."));
    }
}
