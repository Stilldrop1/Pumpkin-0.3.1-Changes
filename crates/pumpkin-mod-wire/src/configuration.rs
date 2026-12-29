//! Bounded pre-play task plans. Successful peer ACKs are progress, not attestation.
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet, VecDeque};

pub const FEATURE: &str = "pumpkin:configuration-tasks";
pub const OPTIONAL_FEATURE: &str = "pumpkin:configuration-optional-tasks";
pub const CHANNEL: &str = "pumpkin:configuration_tasks_v1";
pub const MAX_TASKS: usize = 128;
pub const MAX_BYTES: usize = 65536;
pub const MAX_TASK_MS: u64 = 30000;
pub const MAX_SESSION_MS: u64 = 120000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum Error {
    #[error("invalid configuration task plan")]
    Plan,
    #[error("invalid configuration task frame")]
    Frame,
    #[error("configuration task session closed")]
    Closed,
    #[error("configuration task deadline exceeded")]
    Timeout,
    #[error("configuration task identity/order mismatch")]
    Identity,
    #[error("required configuration task unavailable or failed")]
    Required,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Task {
    pub key: String,
    pub codec: String,
    pub version: u32,
    pub required: bool,
    pub dependencies: BTreeSet<String>,
    pub timeout_ms: u64,
}

fn key(value: &str) -> bool {
    let Some((owner, path)) = value.split_once(':') else {
        return false;
    };
    !owner.is_empty()
        && !path.is_empty()
        && value.len() <= 255
        && owner
            .bytes()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'_')
        && path
            .bytes()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || b"_-/".contains(&c))
        && !path.starts_with('/')
        && !path.ends_with('/')
        && !path.contains("//")
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Plan {
    pub format: u32,
    /// Native connection nonce, generation and readiness identity are hashed here.
    pub session: [u8; 32],
    pub tasks: Vec<Task>,
}
impl Plan {
    pub fn validate(&self) -> Result<(), Error> {
        if self.format != 1 || self.session == [0; 32] || self.tasks.len() > MAX_TASKS {
            return Err(Error::Plan);
        }
        let mut known = BTreeMap::new();
        for task in &self.tasks {
            if !key(&task.key)
                || !key(&task.codec)
                || task.version == 0
                || task.dependencies.len() > MAX_TASKS
                || task.timeout_ms == 0
                || task.timeout_ms > MAX_TASK_MS
                || known.insert(&task.key, task).is_some()
            {
                return Err(Error::Plan);
            }
        }
        for task in &self.tasks {
            for dependency in &task.dependencies {
                let parent = known.get(dependency).ok_or(Error::Plan)?;
                if task.key == *dependency || (task.required && !parent.required) {
                    return Err(Error::Plan);
                }
            }
        }
        // A stable topological pass rejects cycles without recursive stack use.
        let mut finished = BTreeSet::new();
        loop {
            let before = finished.len();
            for task in &self.tasks {
                if task
                    .dependencies
                    .iter()
                    .all(|d| finished.contains(d.as_str()))
                {
                    finished.insert(task.key.as_str());
                }
            }
            if finished.len() == self.tasks.len() {
                break;
            }
            if before == finished.len() {
                return Err(Error::Plan);
            }
        }
        if serde_json::to_vec(self).map_err(|_| Error::Plan)?.len() > MAX_BYTES {
            return Err(Error::Plan);
        }
        Ok(())
    }
    pub fn encode(&self) -> Result<Vec<u8>, Error> {
        self.validate()?;
        serde_json::to_vec(self).map_err(|_| Error::Frame)
    }
    pub fn decode(bytes: &[u8]) -> Result<Self, Error> {
        if bytes.len() > MAX_BYTES {
            return Err(Error::Frame);
        }
        let plan: Self = serde_json::from_slice(bytes).map_err(|_| Error::Frame)?;
        plan.validate()?;
        Ok(plan)
    }
    pub fn digest(&self) -> Result<[u8; 32], Error> {
        let mut hash = Sha256::new();
        hash.update(b"pumpkin-configuration-tasks-v1\0");
        hash.update(self.encode()?);
        Ok(hash.finalize().into())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Outcome {
    Complete,
    Unavailable,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Ack {
    pub session: [u8; 32],
    pub plan: [u8; 32],
    pub task: String,
    pub codec: String,
    pub version: u32,
    pub invocation: u64,
    pub outcome: Outcome,
}
impl Ack {
    pub fn encode(&self) -> Result<Vec<u8>, Error> {
        if self.session == [0; 32]
            || self.plan == [0; 32]
            || !key(&self.task)
            || !key(&self.codec)
            || self.version == 0
            || self.invocation == 0
        {
            return Err(Error::Frame);
        }
        let bytes = serde_json::to_vec(self).map_err(|_| Error::Frame)?;
        if bytes.len() > 2048 {
            return Err(Error::Frame);
        }
        Ok(bytes)
    }
    pub fn decode(bytes: &[u8]) -> Result<Self, Error> {
        if bytes.len() > 2048 {
            return Err(Error::Frame);
        }
        let ack: Self = serde_json::from_slice(bytes).map_err(|_| Error::Frame)?;
        ack.encode()?;
        Ok(ack)
    }
}

/// Configuration control frames are distinct from play payload fragments.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case", deny_unknown_fields)]
pub enum Frame {
    NativeSettings {
        control: crate::settings::Control,
    },
    NativeConfiguration {
        control: crate::payload::configuration::Control,
    },
    NativePayload {
        control: crate::payload::preplay::Control,
    },
    Plan {
        plan: Plan,
    },
    Run {
        challenge: Ack,
        input: Vec<u8>,
    },
    Result {
        ack: Ack,
        output: Vec<u8>,
    },
    Finished {
        session: [u8; 32],
        plan: [u8; 32],
    },
}
impl Frame {
    fn validate(&self) -> Result<(), Error> {
        match self {
            Self::NativeSettings { control } => control.validate().map_err(|_| Error::Frame),
            Self::NativeConfiguration { control } => control.validate().map_err(|_| Error::Frame),
            Self::NativePayload { control } => control.validate().map_err(|_| Error::Frame),
            Self::Plan { plan } => plan.validate(),
            Self::Run { challenge, input } => {
                challenge.encode()?;
                if challenge.outcome != Outcome::Complete || input.is_empty() || input.len() > 4096
                {
                    return Err(Error::Frame);
                }
                Ok(())
            }
            Self::Result { ack, output } => {
                ack.encode()?;
                if output.len() > 4096
                    || (ack.outcome == Outcome::Complete && output.is_empty())
                    || (ack.outcome != Outcome::Complete && !output.is_empty())
                {
                    return Err(Error::Frame);
                }
                Ok(())
            }
            Self::Finished { session, plan } => {
                if *session == [0; 32] || *plan == [0; 32] {
                    return Err(Error::Frame);
                }
                Ok(())
            }
        }
    }
    pub fn encode(&self) -> Result<Vec<u8>, Error> {
        self.validate()?;
        let bytes = serde_json::to_vec(self).map_err(|_| Error::Frame)?;
        if bytes.len() > MAX_BYTES {
            return Err(Error::Frame);
        }
        Ok(bytes)
    }
    pub fn decode(bytes: &[u8]) -> Result<Self, Error> {
        if bytes.len() > MAX_BYTES {
            return Err(Error::Frame);
        }
        let frame: Self = serde_json::from_slice(bytes).map_err(|_| Error::Frame)?;
        frame.validate()?;
        Ok(frame)
    }
}

/// One in-flight task per connection. No network activity extends deadlines.
pub struct Gate {
    plan: Plan,
    digest: [u8; 32],
    deadline: u64,
    last_now: u64,
    next_invocation: u64,
    pending: Option<(usize, u64, u64)>,
    completed: BTreeMap<String, Outcome>,
    issued: BTreeMap<String, u64>,
    expired: VecDeque<Ack>,
    remote_failures: BTreeSet<String>,
    closed: bool,
}
impl Gate {
    pub fn new(plan: Plan, now_ms: u64) -> Result<Self, Error> {
        let digest = plan.digest()?;
        Ok(Self {
            plan,
            digest,
            deadline: now_ms.checked_add(MAX_SESSION_MS).ok_or(Error::Timeout)?,
            last_now: now_ms,
            next_invocation: 1,
            pending: None,
            completed: BTreeMap::new(),
            issued: BTreeMap::new(),
            expired: VecDeque::new(),
            remote_failures: BTreeSet::new(),
            closed: false,
        })
    }
    pub const fn cancel(&mut self) {
        self.closed = true;
        self.pending = None;
    }
    pub fn poll(&mut self, now_ms: u64) -> Result<(), Error> {
        if self.closed {
            return Err(Error::Closed);
        }
        if now_ms < self.last_now || now_ms >= self.deadline {
            self.cancel();
            return Err(Error::Timeout);
        }
        self.last_now = now_ms;
        if let Some((index, invocation, deadline)) = self.pending
            && now_ms >= deadline
        {
            let task = &self.plan.tasks[index];
            if task.required {
                self.cancel();
                return Err(Error::Timeout);
            }
            self.completed.insert(task.key.clone(), Outcome::Failed);
            self.expired.push_back(Ack {
                session: self.plan.session,
                plan: self.digest,
                task: task.key.clone(),
                codec: task.codec.clone(),
                version: task.version,
                invocation,
                outcome: Outcome::Failed,
            });
            self.pending = None;
        }
        Ok(())
    }
    /// A challenge mirrors the exact expected ACK identity. The native task runner
    /// supplies the outcome only after its bounded local work has succeeded.
    pub fn next(&mut self, now_ms: u64) -> Result<Option<Ack>, Error> {
        self.poll(now_ms)?;
        if self.pending.is_some() {
            return Ok(None);
        }
        loop {
            let candidate = self.plan.tasks.iter().enumerate().find(|(_, task)| {
                !self.completed.contains_key(&task.key)
                    && task
                        .dependencies
                        .iter()
                        .all(|d| self.completed.contains_key(d))
            });
            let Some((index, task)) = candidate else {
                return Ok(None);
            };
            if task
                .dependencies
                .iter()
                .any(|d| self.completed[d] != Outcome::Complete)
            {
                if task.required {
                    self.cancel();
                    return Err(Error::Required);
                }
                self.completed
                    .insert(task.key.clone(), Outcome::Unavailable);
                continue;
            }
            let invocation = self.next_invocation;
            self.next_invocation = invocation.checked_add(1).ok_or_else(|| {
                self.closed = true;
                Error::Closed
            })?;
            self.pending = Some((
                index,
                invocation,
                now_ms.saturating_add(task.timeout_ms).min(self.deadline),
            ));
            self.issued.insert(task.key.clone(), invocation);
            return Ok(Some(Ack {
                session: self.plan.session,
                plan: self.digest,
                task: task.key.clone(),
                codec: task.codec.clone(),
                version: task.version,
                invocation,
                outcome: Outcome::Complete,
            }));
        }
    }
    pub fn accept(&mut self, ack: &Ack, now_ms: u64) -> Result<(), Error> {
        self.poll(now_ms)?;
        let result = self.accept_inner(ack);
        if result.is_err() {
            self.cancel();
        }
        result
    }
    fn accept_inner(&mut self, ack: &Ack) -> Result<(), Error> {
        let (index, invocation, _) = self.pending.ok_or(Error::Identity)?;
        let task = &self.plan.tasks[index];
        if ack.session != self.plan.session
            || ack.plan != self.digest
            || ack.task != task.key
            || ack.codec != task.codec
            || ack.version != task.version
            || ack.invocation != invocation
        {
            return Err(Error::Identity);
        }
        if task.required && ack.outcome != Outcome::Complete {
            return Err(Error::Required);
        }
        self.completed.insert(task.key.clone(), ack.outcome);
        self.pending = None;
        Ok(())
    }
    pub fn ready(&mut self, now_ms: u64) -> Result<bool, Error> {
        self.poll(now_ms)?;
        Ok(self.pending.is_none() && self.completed.len() == self.plan.tasks.len())
    }
    #[must_use]
    pub fn pending_deadline(&self) -> Option<u64> {
        self.pending.map(|(_, _, deadline)| deadline)
    }
    #[must_use]
    pub fn was_issued(&self, task: &str, invocation: u64) -> bool {
        self.issued.get(task) == Some(&invocation)
    }
    /// The adapter must notify the peer of every authoritative optional expiry.
    /// Retained invocation identities prevent late replies from completing a successor.
    pub fn take_expired(&mut self) -> Option<Ack> {
        if self.closed {
            None
        } else {
            self.expired.pop_front()
        }
    }
    /// A server may time out an optional operation after the client completed it
    /// locally. Downgrade only the last issued optional task, once, before another
    /// task is started. Never let progress notices complete required work.
    pub fn apply_remote_failure(&mut self, ack: &Ack, now_ms: u64) -> Result<(), Error> {
        self.poll(now_ms)?;
        let valid = self.plan.tasks.iter().any(|task| {
            !task.required
                && task.key == ack.task
                && task.codec == ack.codec
                && task.version == ack.version
        }) && ack.session == self.plan.session
            && ack.plan == self.digest
            && ack.outcome != Outcome::Complete
            && self.issued.get(&ack.task) == Some(&ack.invocation)
            && ack.invocation.checked_add(1) == Some(self.next_invocation)
            && !self.remote_failures.contains(&ack.task);
        if !valid {
            self.cancel();
            return Err(Error::Identity);
        }
        if let Some((index, _, _)) = self.pending {
            if self.plan.tasks[index].key != ack.task {
                self.cancel();
                return Err(Error::Identity);
            }
            self.pending = None;
        }
        self.completed.insert(ack.task.clone(), ack.outcome);
        self.expired.retain(|expired| expired.task != ack.task);
        self.remote_failures.insert(ack.task.clone());
        Ok(())
    }
}
