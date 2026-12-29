#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
use pumpkin_mod_wire::configuration::{Ack, Error, Gate, MAX_SESSION_MS, Outcome, Plan, Task};

fn task(id: &str, required: bool, dependencies: &[&str]) -> Task {
    Task {
        key: format!("example:{id}"),
        codec: "example:codec".into(),
        version: 1,
        required,
        dependencies: dependencies
            .iter()
            .map(|d| format!("example:{d}"))
            .collect(),
        timeout_ms: 100,
    }
}
const fn plan(tasks: Vec<Task>) -> Plan {
    Plan {
        format: 1,
        session: [1; 32],
        tasks,
    }
}

#[test]
fn plans_reject_cycles_missing_dependencies_and_optional_required_ancestry() {
    for tasks in [
        vec![task("a", true, &["missing"])],
        vec![task("a", true, &["b"]), task("b", true, &["a"])],
        vec![task("a", true, &[]), task("a", true, &[])],
        vec![task("a", true, &["b"]), task("b", false, &[])],
    ] {
        assert_eq!(plan(tasks).validate(), Err(Error::Plan));
    }
    let valid = plan(vec![
        task("child", true, &["parent"]),
        task("parent", true, &[]),
    ]);
    assert_eq!(Plan::decode(&valid.encode().unwrap()).unwrap(), valid);
    let mut altered = valid.clone();
    altered.tasks[0].version = 2;
    assert_ne!(valid.digest().unwrap(), altered.digest().unwrap());
    let mut invalid = valid.clone();
    invalid.tasks[0].key = "example:../escape".into();
    assert_eq!(invalid.validate(), Err(Error::Plan));
    let mut json = serde_json::to_value(&valid).unwrap();
    json["unknown"] = true.into();
    assert!(Plan::decode(&serde_json::to_vec(&json).unwrap()).is_err());
    assert!(Plan::decode(&vec![b' '; 65537]).is_err());
}

#[test]
fn tasks_are_dependency_ordered_and_acknowledgements_are_exact_and_single_use() {
    let tasks = plan(vec![
        task("child", true, &["parent"]),
        task("parent", true, &[]),
    ]);
    let mut gate = Gate::new(tasks.clone(), 0).unwrap();
    assert!(!gate.ready(0).unwrap());
    let parent = gate.next(0).unwrap().unwrap();
    assert_eq!(parent.task, "example:parent");
    assert!(gate.next(1).unwrap().is_none());
    assert_eq!(Ack::decode(&parent.encode().unwrap()).unwrap(), parent);
    gate.accept(&parent, 2).unwrap();
    let child = gate.next(3).unwrap().unwrap();
    assert_eq!(child.task, "example:child");
    assert_ne!(parent.invocation, child.invocation);
    gate.accept(&child, 4).unwrap();
    assert!(gate.ready(4).unwrap());
    assert_eq!(gate.accept(&child, 5), Err(Error::Identity));
    assert_eq!(gate.ready(5), Err(Error::Closed));
    for field in 0..6 {
        let mut gate = Gate::new(tasks.clone(), 0).unwrap();
        let mut ack = gate.next(0).unwrap().unwrap();
        match field {
            0 => ack.session[0] ^= 1,
            1 => ack.plan[0] ^= 1,
            2 => ack.task = "example:child".into(),
            3 => ack.codec = "example:other".into(),
            4 => ack.version += 1,
            _ => ack.invocation += 1,
        }
        assert_eq!(gate.accept(&ack, 1), Err(Error::Identity));
        assert_eq!(gate.next(1), Err(Error::Closed));
    }
}

#[test]
fn required_failure_and_absolute_timeouts_close_without_revival() {
    let tasks = plan(vec![task("a", true, &[])]);
    let mut gate = Gate::new(tasks.clone(), 10).unwrap();
    let mut ack = gate.next(10).unwrap().unwrap();
    ack.outcome = Outcome::Unavailable;
    assert_eq!(gate.accept(&ack, 11), Err(Error::Required));
    assert_eq!(gate.ready(12), Err(Error::Closed));
    let mut gate = Gate::new(tasks.clone(), 10).unwrap();
    let ack = gate.next(10).unwrap().unwrap();
    gate.poll(109).unwrap();
    assert_eq!(gate.accept(&ack, 110), Err(Error::Timeout));
    assert_eq!(gate.poll(109), Err(Error::Closed));
    let mut gate = Gate::new(tasks, 0).unwrap();
    assert_eq!(gate.next(MAX_SESSION_MS), Err(Error::Timeout));
    let mut gate = Gate::new(plan(vec![]), 10).unwrap();
    assert_eq!(gate.ready(9), Err(Error::Timeout));
    assert!(Gate::new(plan(vec![]), u64::MAX).is_err());
}

#[test]
fn optional_failure_propagates_and_sessions_cannot_complete_each_other() {
    let tasks = plan(vec![
        task("a", false, &[]),
        task("b", false, &["a"]),
        task("c", true, &[]),
    ]);
    let mut gate = Gate::new(tasks.clone(), 0).unwrap();
    gate.next(0).unwrap().unwrap();
    // Optional timeout is a bounded unavailable branch, not a permanent blocker.
    let required = gate.next(100).unwrap().unwrap();
    assert_eq!(required.task, "example:c");
    gate.accept(&required, 101).unwrap();
    assert!(gate.ready(101).unwrap());
    let mut other = tasks;
    other.session = [2; 32];
    let mut other = Gate::new(other, 0).unwrap();
    let mut original = Gate::new(plan(vec![task("a", false, &[])]), 0).unwrap();
    let ack = original.next(0).unwrap().unwrap();
    other.next(0).unwrap();
    assert_eq!(other.accept(&ack, 1), Err(Error::Identity));
    original.accept(&ack, 1).unwrap();
    assert!(original.ready(1).unwrap());
}

#[test]
fn control_frames_reject_unknown_fields_unbounded_bodies_and_wrong_outcomes() {
    use pumpkin_mod_wire::configuration::Frame;
    let plan = plan(vec![task("a", true, &[])]);
    let mut gate = Gate::new(plan.clone(), 0).unwrap();
    let challenge = gate.next(0).unwrap().unwrap();
    let frame = Frame::Run {
        challenge: challenge.clone(),
        input: vec![1, 2, 3],
    };
    let bytes = frame.encode().unwrap();
    assert_eq!(Frame::decode(&bytes).unwrap(), frame);
    for length in 0..bytes.len() {
        assert!(Frame::decode(&bytes[..length]).is_err());
    }
    let mut unknown = serde_json::to_value(&frame).unwrap();
    unknown["extra"] = true.into();
    assert!(Frame::decode(&serde_json::to_vec(&unknown).unwrap()).is_err());
    assert!(
        Frame::Run {
            challenge: challenge.clone(),
            input: vec![0; 4097]
        }
        .encode()
        .is_err()
    );
    let mut failed = challenge.clone();
    failed.outcome = Outcome::Failed;
    assert!(
        Frame::Run {
            challenge: failed.clone(),
            input: vec![1]
        }
        .encode()
        .is_err()
    );
    assert!(
        Frame::Result {
            ack: failed.clone(),
            output: vec![1]
        }
        .encode()
        .is_err()
    );
    assert!(
        Frame::Result {
            ack: challenge,
            output: vec![]
        }
        .encode()
        .is_err()
    );
    let skip = Frame::Result {
        ack: failed,
        output: vec![],
    };
    assert_eq!(Frame::decode(&skip.encode().unwrap()).unwrap(), skip);
    assert!(
        Frame::Finished {
            session: [0; 32],
            plan: plan.digest().unwrap()
        }
        .encode()
        .is_err()
    );
    assert!(Frame::decode(&vec![0; 65537]).is_err());
}

#[test]
fn optional_expiry_retains_exact_identity_and_remote_failure_downgrades_before_successors() {
    let tasks = plan(vec![
        task("a", false, &[]),
        task("b", false, &["a"]),
        task("c", true, &[]),
    ]);
    let mut server = Gate::new(tasks.clone(), 0).unwrap();
    let challenge = server.next(0).unwrap().unwrap();
    assert_eq!(server.pending_deadline(), Some(100));
    server.poll(100).unwrap();
    let expired = server.take_expired().unwrap();
    assert_eq!(expired.invocation, challenge.invocation);
    assert_eq!(expired.outcome, Outcome::Failed);
    assert!(server.take_expired().is_none());
    let successor = server.next(100).unwrap().unwrap();
    assert_eq!(successor.task, "example:c");
    assert_eq!(server.accept(&challenge, 101), Err(Error::Identity));

    // The client completed locally, but no dependent work has started yet.
    let mut client = Gate::new(tasks.clone(), 0).unwrap();
    let ack = client.next(0).unwrap().unwrap();
    client.accept(&ack, 1).unwrap();
    client.apply_remote_failure(&expired, 2).unwrap();
    assert_eq!(client.next(2).unwrap().unwrap().task, "example:c");
    assert_eq!(
        client.apply_remote_failure(&expired, 3),
        Err(Error::Identity)
    );

    // An unissued/foreign/required operation can never be failed via this path.
    let mut fresh = Gate::new(tasks.clone(), 0).unwrap();
    assert_eq!(
        fresh.apply_remote_failure(&expired, 0),
        Err(Error::Identity)
    );
    let mut required = Gate::new(plan(vec![task("c", true, &[])]), 0).unwrap();
    let mut ack = required.next(0).unwrap().unwrap();
    ack.outcome = Outcome::Failed;
    assert_eq!(required.apply_remote_failure(&ack, 1), Err(Error::Identity));
    let mut client = Gate::new(tasks, 0).unwrap();
    client.next(0).unwrap();
    let mut foreign = expired;
    foreign.session = [9; 32];
    assert_eq!(
        client.apply_remote_failure(&foreign, 1),
        Err(Error::Identity)
    );
}
