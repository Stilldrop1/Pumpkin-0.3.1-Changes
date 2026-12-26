//! The running mods of a server, and what they listen to.
use crate::declarations::{Declaration, DeclaredMod, Listener};
use crate::runtime::{CallLimits, HostOperations, Phase, RunError, RunningMod};
use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex, PoisonError};
use thiserror::Error;

const NOTICE: Phase = Phase {
    export: "on-event",
    operations: &[],
    replies: false,
};

#[derive(Debug, Error, PartialEq, Eq)]
pub enum ListenError {
    #[error("{listener} listens to {event}, which this server does not have")]
    Unknown { listener: String, event: String },
    #[error("the listeners {} all wait for each other", .0.join(", "))]
    Circle(Vec<String>),
}

struct Entry {
    slot: usize,
    name: String,
}

/// The mods of a server. One mod handles one event at a time.
pub struct ModHost {
    mods: Vec<Mutex<RunningMod>>,
    /// By event, in the order that they run in.
    listeners: BTreeMap<String, Vec<Entry>>,
}

impl ModHost {
    /// Takes the mods in the order that they were loaded in. `events` are the ones that this
    /// server tells mods about.
    pub fn new(mods: Vec<DeclaredMod>, events: &[&str]) -> Result<Self, ListenError> {
        let mut by_event: BTreeMap<String, Vec<(usize, Listener)>> = BTreeMap::new();
        let mut running = Vec::with_capacity(mods.len());
        for (slot, declared) in mods.into_iter().enumerate() {
            for declaration in declared.declarations {
                if let Declaration::Listener(listener) = declaration {
                    if !events.contains(&listener.event.as_str()) {
                        return Err(ListenError::Unknown {
                            listener: listener.name,
                            event: listener.event,
                        });
                    }
                    let same = by_event.entry(listener.event.clone()).or_default();
                    same.push((slot, listener));
                }
            }
            running.push(Mutex::new(declared.running));
        }
        let mut listeners = BTreeMap::new();
        for (event, same) in by_event {
            listeners.insert(event, order(same)?);
        }
        Ok(Self {
            mods: running,
            listeners,
        })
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
            if let Some(Err(error)) = self.call(entry, NOTICE, data, operations) {
                failed.push(error);
            }
        }
        failed
    }

    /// Nothing if the mod was stopped earlier.
    fn call(
        &self,
        entry: &Entry,
        phase: Phase,
        data: &[u8],
        operations: &Arc<dyn HostOperations>,
    ) -> Option<Result<Option<Vec<u8>>, RunError>> {
        let mut running = self.mods[entry.slot]
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if running.is_stopped() {
            return None;
        }
        let name = entry.name.as_bytes();
        let mut request = Vec::with_capacity(4 + name.len() + data.len());
        request.extend((name.len() as u32).to_be_bytes());
        request.extend(name);
        request.extend(data);
        Some(running.call(phase, request, CallLimits::default(), operations.clone()))
    }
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
        });
    }
    Ok(ordered)
}

#[cfg(test)]
mod tests {
    use super::{ListenError, ModHost, order};
    use crate::declarations::{DeclaredMod, LISTENER, Listener, declare};
    use crate::runtime::{HostOperations, RunLimits, Runtime};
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
        };
        (0, listener)
    }

    fn started(runtime: &Runtime, id: &str, on_event: &str) -> DeclaredMod {
        let name = text(&format!("{id}:join"));
        let listener = [name, text(JOIN), vec![0; 12]].concat();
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
        let host = ModHost::new(start(), &[JOIN]).unwrap();
        assert!(host.listens(JOIN) && !host.listens("pumpkin:other"));

        let operations: Arc<dyn HostOperations> = Arc::new(());
        let failed = host.notify(JOIN, &[0, 0, 0, 1, 2, 3], &operations);
        let failed: Vec<_> = failed.iter().map(ToString::to_string).collect();
        assert_eq!(failed.len(), 2, "{failed:?}");
        assert!(failed[0].starts_with("first was stopped in on-event"));
        assert!(failed[1].starts_with("third was stopped in on-event"));
        assert!(host.notify(JOIN, &[], &operations).is_empty());

        assert!(matches!(
            ModHost::new(start(), &[]),
            Err(ListenError::Unknown { .. })
        ));
    }
}
