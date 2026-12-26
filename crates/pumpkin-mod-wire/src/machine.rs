//! Durable machine resources and deterministic bounded task state.
//! The complete envelope is one schema-owned block-entity record payload.
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use thiserror::Error;

/// Machine slots; 288 = 9 columns x 32 rows, the largest declared menu type.
pub const MAX_SLOTS: usize = 288;
pub const MAX_TANKS: usize = 16;
pub const MAX_ENERGY: usize = 16;
pub const MAX_TASKS: usize = 32;
pub const MAX_COMPONENT_BYTES: usize = 8192;
pub const MAX_PAYLOAD: usize = 60 * 1024;
const MAGIC: &[u8; 8] = b"PMCH\0\0\0\x01";

#[derive(Debug, Error, PartialEq, Eq)]
pub enum Error {
    #[error("malformed machine state")]
    Malformed,
    #[error("machine state exceeds bounded capacity")]
    Limit,
    #[error("machine endpoint does not support this operation")]
    Unsupported,
    #[error("machine state changed before commit")]
    Conflict,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Item {
    pub key: String,
    /// Portable canonical item-component NBT, never a runtime numeric item ID.
    pub components: Vec<u8>,
    pub count: u32,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Fluid {
    pub key: String,
    /// Integer millibuckets; one bucket is exactly 1,000 units.
    pub amount: u64,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Energy {
    /// Namespaced unit; conversion between different units is never implicit.
    pub unit: String,
    pub amount: u64,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Task {
    pub id: String,
    pub handler: String,
    /// Persistent world-age tick, independent of time-of-day commands.
    pub due: u64,
    /// Until first eligible loaded tick, due/expiry are activation-relative offsets.
    pub relative: bool,
    pub interval: u64,
    pub expires: Option<u64>,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct State {
    /// Host-assigned placement incarnation, preserved by updates and migration.
    pub instance: [u8; 16],
    pub items: Vec<Option<Item>>,
    pub fluids: Vec<Option<Fluid>>,
    pub energy: Vec<Energy>,
    pub tasks: Vec<Task>,
    pub user: Vec<u8>,
}
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Slot {
    pub capacity: u32,
    #[serde(default)]
    pub filter: Vec<String>,
    /// Output role: players take from this slot but never insert into it.
    /// Omitted from the encoding when false so older definitions keep their bytes.
    #[serde(default, skip_serializing_if = "is_false")]
    pub output: bool,
}
#[allow(
    clippy::trivially_copy_pass_by_ref,
    reason = "serde skip_serializing_if takes a reference"
)]
const fn is_false(value: &bool) -> bool {
    !*value
}
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Tank {
    pub capacity: u64,
    #[serde(default)]
    pub filter: Vec<String>,
}
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Power {
    pub unit: String,
    pub capacity: u64,
}
#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum Access {
    Input,
    Output,
    Both,
}
impl Access {
    #[must_use]
    pub const fn input(self) -> bool {
        matches!(self, Self::Input | Self::Both)
    }
    #[must_use]
    pub const fn output(self) -> bool {
        matches!(self, Self::Output | Self::Both)
    }
}
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Port {
    pub kind: Kind,
    pub index: usize,
    /// Vanilla direction bit set: down/up/north/south/west/east.
    pub faces: u8,
    pub access: Access,
}
#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum Kind {
    Item,
    Fluid,
    Energy,
}
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Definition {
    pub block: String,
    pub factory: String,
    pub handler: String,
    pub title: String,
    #[serde(default)]
    pub menu: Layout,
    #[serde(default)]
    pub slots: Vec<Slot>,
    #[serde(default)]
    pub tanks: Vec<Tank>,
    #[serde(default)]
    pub energy: Vec<Power>,
    #[serde(default)]
    pub ports: Vec<Port>,
    #[serde(default = "default_budget")]
    pub task_budget: usize,
}
const fn default_budget() -> usize {
    4
}
fn token(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 64
        && value.bytes().all(|b| {
            b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'_' | b'-' | b'.')
        })
}
fn key(value: &str) -> bool {
    value.split_once(':').is_some_and(|(namespace, path)| {
        namespace.len() <= 64
            && namespace.len() >= 2
            && namespace.as_bytes()[0].is_ascii_lowercase()
            && namespace
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
            && !path.is_empty()
            && path.len() <= 256
            && path.bytes().all(|b| {
                b.is_ascii_lowercase()
                    || b.is_ascii_digit()
                    || matches!(b, b'_' | b'-' | b'.' | b'/')
            })
    })
}
/// A tank filter entry: a fluid key, or `#` and a fluid tag key.
fn fluid_filter_entry(value: &str) -> bool {
    key(value.strip_prefix('#').unwrap_or(value))
}
/// Whether a tank filter takes `fluid`, where an empty filter takes anything, a plain entry the same key, a `#tag` entry
/// every fluid `in_tag(tag, fluid)` reports as a member.
pub fn tank_filter_admits(
    filter: &[String],
    fluid: &str,
    in_tag: &dyn Fn(&str, &str) -> bool,
) -> bool {
    filter.is_empty()
        || filter.iter().any(|entry| {
            entry
                .strip_prefix('#')
                .map_or_else(|| entry == fluid, |tag| in_tag(tag, fluid))
        })
}
impl Definition {
    pub fn validate(&self, owner: &str) -> Result<(), Error> {
        if !self.block.starts_with(&format!("{owner}:"))
            || !self.factory.starts_with(&format!("{owner}:"))
            || !key(&self.block)
            || !key(&self.factory)
            || !token(&self.handler)
            || self.title.is_empty()
            || self.title.len() > 256
            || self.title.chars().any(char::is_control)
        {
            return Err(Error::Malformed);
        }
        if self.slots.len() > MAX_SLOTS
            || self.tanks.len() > MAX_TANKS
            || self.energy.len() > MAX_ENERGY
            || !(1..=16).contains(&self.task_budget)
            || self.ports.len() > 96
        {
            return Err(Error::Limit);
        }
        for slot in &self.slots {
            if slot.capacity == 0
                || slot.capacity > 99
                || slot.filter.len() > 64
                || slot.filter.iter().any(|s| !key(s))
            {
                return Err(Error::Malformed);
            }
        }
        for tank in &self.tanks {
            if tank.capacity == 0
                || tank.filter.len() > 64
                || tank.filter.iter().any(|s| !fluid_filter_entry(s))
            {
                return Err(Error::Malformed);
            }
        }
        for energy in &self.energy {
            if !key(&energy.unit) || energy.capacity == 0 {
                return Err(Error::Malformed);
            }
        }
        let mut ports = BTreeSet::new();
        for port in &self.ports {
            let length = match port.kind {
                Kind::Item => self.slots.len(),
                Kind::Fluid => self.tanks.len(),
                Kind::Energy => self.energy.len(),
            };
            if port.index >= length || port.faces == 0 || port.faces & !63 != 0 {
                return Err(Error::Malformed);
            }
            for face in 0..6 {
                if port.faces & (1 << face) != 0 {
                    for direction in 0..2 {
                        if (direction == 0 && port.access.input()
                            || direction == 1 && port.access.output())
                            && !ports.insert((port.kind as u8, port.index, face, direction))
                        {
                            return Err(Error::Malformed);
                        }
                    }
                }
            }
        }
        self.menu
            .validate(self.slots.len(), self.tanks.len(), self.energy.len())?;
        Ok(())
    }
    #[must_use]
    pub fn empty(&self) -> State {
        State {
            items: vec![None; self.slots.len()],
            fluids: vec![None; self.tanks.len()],
            energy: self
                .energy
                .iter()
                .map(|e| Energy {
                    unit: e.unit.clone(),
                    amount: 0,
                })
                .collect(),
            ..Default::default()
        }
    }
    pub fn check(&self, state: &State) -> Result<(), Error> {
        if state.items.len() != self.slots.len()
            || state.fluids.len() != self.tanks.len()
            || state.energy.len() != self.energy.len()
            || state.tasks.len() > MAX_TASKS
        {
            return Err(Error::Malformed);
        }
        for (item, slot) in state.items.iter().zip(&self.slots) {
            if let Some(item) = item
                && (!key(&item.key)
                    || item.count == 0
                    || item.count > slot.capacity
                    || item.components.len() > MAX_COMPONENT_BYTES
                    || (!slot.filter.is_empty() && !slot.filter.contains(&item.key)))
            {
                return Err(Error::Limit);
            }
        }
        for (fluid, tank) in state.fluids.iter().zip(&self.tanks) {
            if let Some(fluid) = fluid
                && (!key(&fluid.key)
                    || fluid.amount == 0
                    || fluid.amount > tank.capacity
                    // Tag entries were checked by the host when the fluid went in.
                    || !tank_filter_admits(&tank.filter, &fluid.key, &|_, _| true))
            {
                return Err(Error::Limit);
            }
        }
        for (actual, defined) in state.energy.iter().zip(&self.energy) {
            if actual.unit != defined.unit || actual.amount > defined.capacity {
                return Err(Error::Limit);
            }
        }
        for widget in &self.menu.widgets {
            if let Widget::Progress { offset, .. } = widget
                && offset
                    .checked_add(8)
                    .is_none_or(|end| end > state.user.len())
            {
                return Err(Error::Malformed);
            }
        }
        let mut ids = BTreeSet::new();
        for task in &state.tasks {
            if !token(&task.id)
                || !token(&task.handler)
                || task.handler != self.handler
                || !ids.insert(&task.id)
                || task.expires.is_some_and(|end| end < task.due)
            {
                return Err(Error::Malformed);
            }
        }
        Ok(())
    }
    pub fn port(&self, kind: Kind, index: usize, face: u8, output: bool) -> Result<(), Error> {
        if face > 5
            || !self.ports.iter().any(|p| {
                p.kind == kind
                    && p.index == index
                    && p.faces & (1 << face) != 0
                    && if output {
                        p.access.output()
                    } else {
                        p.access.input()
                    }
            })
        {
            return Err(Error::Unsupported);
        }
        Ok(())
    }
}
impl State {
    pub fn schedule(&mut self, task: Task) -> Result<(), Error> {
        if !token(&task.id)
            || !token(&task.handler)
            || task.expires.is_some_and(|end| end < task.due)
        {
            return Err(Error::Malformed);
        }
        if self.tasks.iter().any(|old| old.id == task.id) {
            return Err(Error::Conflict);
        }
        if self.tasks.len() == MAX_TASKS {
            return Err(Error::Limit);
        }
        self.tasks.push(task);
        Ok(())
    }
    pub fn cancel(&mut self, id: &str) -> bool {
        let before = self.tasks.len();
        self.tasks.retain(|task| task.id != id);
        before != self.tasks.len()
    }
    /// Anchor newly created tasks once. Reloading existing absolute tasks never
    /// resets their due time. Compute on a private copy so overflow is a refusal.
    pub fn activate(&mut self, now: u64) -> Result<bool, Error> {
        let mut next = self.tasks.clone();
        let mut changed = false;
        for task in &mut next {
            if task.relative {
                task.due = now.checked_add(task.due).ok_or(Error::Limit)?;
                task.expires = task
                    .expires
                    .map(|end| now.checked_add(end).ok_or(Error::Limit))
                    .transpose()?;
                task.relative = false;
                changed = true;
            }
        }
        if changed {
            self.tasks = next;
        }
        Ok(changed)
    }
    /// Caller persists the resulting envelope in the same record transaction.
    pub fn prune_expired(&mut self, now: u64) -> bool {
        let before = self.tasks.len();
        self.tasks
            .retain(|task| task.relative || task.expires.is_none_or(|end| now <= end));
        before != self.tasks.len()
    }
    /// Deterministic due/id order; overdue tasks remain pending for bounded catch-up.
    #[must_use]
    pub fn due(&self, now: u64, budget: usize) -> Vec<Task> {
        let mut tasks: Vec<_> = self
            .tasks
            .iter()
            .filter(|task| {
                !task.relative && task.due <= now && task.expires.is_none_or(|end| now <= end)
            })
            .cloned()
            .collect();
        tasks.sort_by(|a, b| a.due.cmp(&b.due).then_with(|| a.id.cmp(&b.id)));
        tasks.truncate(budget.min(16));
        tasks
    }
    pub fn acknowledge(&mut self, id: &str) -> Result<(), Error> {
        let Some(index) = self.tasks.iter().position(|task| task.id == id) else {
            return Err(Error::Conflict);
        };
        let task = &mut self.tasks[index];
        if task.interval == 0 {
            self.tasks.remove(index);
        } else {
            task.due = task.due.checked_add(task.interval).ok_or(Error::Limit)?;
        }
        Ok(())
    }
    pub fn encode(&self) -> Result<Vec<u8>, Error> {
        let mut out = MAGIC.to_vec();
        out.extend(self.instance);
        put_count(&mut out, self.items.len(), MAX_SLOTS)?;
        for item in &self.items {
            out.push(u8::from(item.is_some()));
            if let Some(item) = item {
                put_bytes(&mut out, item.key.as_bytes())?;
                out.extend(item.count.to_be_bytes());
                put_bytes(&mut out, &item.components)?;
            }
        }
        put_count(&mut out, self.fluids.len(), MAX_TANKS)?;
        for fluid in &self.fluids {
            out.push(u8::from(fluid.is_some()));
            if let Some(fluid) = fluid {
                put_bytes(&mut out, fluid.key.as_bytes())?;
                out.extend(fluid.amount.to_be_bytes());
            }
        }
        put_count(&mut out, self.energy.len(), MAX_ENERGY)?;
        for e in &self.energy {
            put_bytes(&mut out, e.unit.as_bytes())?;
            out.extend(e.amount.to_be_bytes());
        }
        put_count(&mut out, self.tasks.len(), MAX_TASKS)?;
        for task in &self.tasks {
            put_bytes(&mut out, task.id.as_bytes())?;
            put_bytes(&mut out, task.handler.as_bytes())?;
            out.extend(task.due.to_be_bytes());
            out.push(u8::from(task.relative));
            out.extend(task.interval.to_be_bytes());
            out.push(u8::from(task.expires.is_some()));
            if let Some(end) = task.expires {
                out.extend(end.to_be_bytes());
            }
        }
        put_bytes(&mut out, &self.user)?;
        if out.len() > MAX_PAYLOAD {
            return Err(Error::Limit);
        }
        Ok(out)
    }
    pub fn decode(bytes: &[u8]) -> Result<Self, Error> {
        if bytes.len() > MAX_PAYLOAD || bytes.get(..8) != Some(MAGIC.as_slice()) {
            return Err(Error::Malformed);
        }
        let mut r = Reader(&bytes[8..]);
        let mut state = Self {
            instance: r.take(16)?.try_into().map_err(|_| Error::Malformed)?,
            ..Default::default()
        };
        for _ in 0..r.count(MAX_SLOTS)? {
            state.items.push(if r.flag()? {
                Some(Item {
                    key: r.text(321)?,
                    count: r.word()?,
                    components: r.bytes(MAX_COMPONENT_BYTES)?.to_vec(),
                })
            } else {
                None
            });
        }
        for _ in 0..r.count(MAX_TANKS)? {
            state.fluids.push(if r.flag()? {
                Some(Fluid {
                    key: r.text(321)?,
                    amount: r.long()?,
                })
            } else {
                None
            });
        }
        for _ in 0..r.count(MAX_ENERGY)? {
            state.energy.push(Energy {
                unit: r.text(321)?,
                amount: r.long()?,
            });
        }
        for _ in 0..r.count(MAX_TASKS)? {
            state.tasks.push(Task {
                id: r.text(64)?,
                handler: r.text(64)?,
                due: r.long()?,
                relative: r.flag()?,
                interval: r.long()?,
                expires: if r.flag()? { Some(r.long()?) } else { None },
            });
        }
        state.user = r.bytes(MAX_PAYLOAD)?.to_vec();
        if !r.0.is_empty() {
            return Err(Error::Malformed);
        }
        Ok(state)
    }
}
fn put_count(out: &mut Vec<u8>, value: usize, max: usize) -> Result<(), Error> {
    if value > max {
        return Err(Error::Limit);
    }
    out.extend((value as u32).to_be_bytes());
    Ok(())
}
fn put_bytes(out: &mut Vec<u8>, bytes: &[u8]) -> Result<(), Error> {
    if bytes.len() > MAX_PAYLOAD {
        return Err(Error::Limit);
    }
    out.extend((bytes.len() as u32).to_be_bytes());
    out.extend(bytes);
    Ok(())
}
struct Reader<'a>(&'a [u8]);
impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8], Error> {
        let out = self.0.get(..n).ok_or(Error::Malformed)?;
        self.0 = &self.0[n..];
        Ok(out)
    }
    fn word(&mut self) -> Result<u32, Error> {
        Ok(u32::from_be_bytes(
            self.take(4)?.try_into().map_err(|_| Error::Malformed)?,
        ))
    }
    fn long(&mut self) -> Result<u64, Error> {
        Ok(u64::from_be_bytes(
            self.take(8)?.try_into().map_err(|_| Error::Malformed)?,
        ))
    }
    fn count(&mut self, max: usize) -> Result<usize, Error> {
        let n = self.word()? as usize;
        if n > max {
            return Err(Error::Limit);
        }
        Ok(n)
    }
    fn flag(&mut self) -> Result<bool, Error> {
        match self.take(1)?[0] {
            0 => Ok(false),
            1 => Ok(true),
            _ => Err(Error::Malformed),
        }
    }
    fn bytes(&mut self, max: usize) -> Result<&'a [u8], Error> {
        let n = self.count(max)?;
        self.take(n)
    }
    fn text(&mut self, max: usize) -> Result<String, Error> {
        String::from_utf8(self.bytes(max)?.to_vec()).map_err(|_| Error::Malformed)
    }
}
/// Stage a face-sensitive transfer on private copies.
///
/// Both states are unchanged on
/// refusal, and simulation never changes either state. World commits still bind
/// both exact record revisions; this function alone performs no publication.
#[expect(
    clippy::too_many_arguments,
    clippy::too_many_lines,
    reason = "Both typed endpoints and their face are explicit transaction inputs"
)]
pub fn transfer(
    source_definition: &Definition,
    source: &mut State,
    source_index: usize,
    source_face: u8,
    destination_definition: &Definition,
    destination: &mut State,
    destination_index: usize,
    destination_face: u8,
    kind: Kind,
    requested: u64,
    simulate: bool,
) -> Result<u64, Error> {
    source_definition.check(source)?;
    destination_definition.check(destination)?;
    source_definition.port(kind, source_index, source_face, true)?;
    destination_definition.port(kind, destination_index, destination_face, false)?;
    let mut next_source = source.clone();
    let mut next_destination = destination.clone();
    let amount = match kind {
        Kind::Item => {
            let Some(item) = next_source
                .items
                .get(source_index)
                .ok_or(Error::Malformed)?
                .clone()
            else {
                return Ok(0);
            };
            let slot = destination_definition
                .slots
                .get(destination_index)
                .ok_or(Error::Malformed)?;
            if !slot.filter.is_empty() && !slot.filter.contains(&item.key) {
                return Ok(0);
            }
            let old = next_destination
                .items
                .get(destination_index)
                .ok_or(Error::Malformed)?
                .clone();
            if old
                .as_ref()
                .is_some_and(|old| old.key != item.key || old.components != item.components)
            {
                return Ok(0);
            }
            let count = old.as_ref().map_or(0, |old| old.count);
            let amount = requested.min(u64::from(item.count)).min(u64::from(
                slot.capacity.checked_sub(count).ok_or(Error::Limit)?,
            ));
            if amount == 0 {
                return Ok(0);
            }
            let amount32 = u32::try_from(amount).map_err(|_| Error::Limit)?;
            next_destination.items[destination_index] = Some(Item {
                count: count.checked_add(amount32).ok_or(Error::Limit)?,
                ..item.clone()
            });
            next_source.items[source_index] = if item.count == amount32 {
                None
            } else {
                Some(Item {
                    count: item.count - amount32,
                    ..item
                })
            };
            amount
        }
        Kind::Fluid => {
            let Some(fluid) = next_source
                .fluids
                .get(source_index)
                .ok_or(Error::Malformed)?
                .clone()
            else {
                return Ok(0);
            };
            let tank = destination_definition
                .tanks
                .get(destination_index)
                .ok_or(Error::Malformed)?;
            // No tag data here: a `#tag` entry only takes fluid through the host.
            if !tank_filter_admits(&tank.filter, &fluid.key, &|_, _| false) {
                return Ok(0);
            }
            let old = next_destination
                .fluids
                .get(destination_index)
                .ok_or(Error::Malformed)?
                .clone();
            if old.as_ref().is_some_and(|old| old.key != fluid.key) {
                return Ok(0);
            }
            let count = old.as_ref().map_or(0, |old| old.amount);
            let amount = requested
                .min(fluid.amount)
                .min(tank.capacity.checked_sub(count).ok_or(Error::Limit)?);
            if amount == 0 {
                return Ok(0);
            }
            next_destination.fluids[destination_index] = Some(Fluid {
                key: fluid.key.clone(),
                amount: count.checked_add(amount).ok_or(Error::Limit)?,
            });
            next_source.fluids[source_index] = if fluid.amount == amount {
                None
            } else {
                Some(Fluid {
                    amount: fluid.amount - amount,
                    ..fluid
                })
            };
            amount
        }
        Kind::Energy => {
            let actual = next_source
                .energy
                .get_mut(source_index)
                .ok_or(Error::Malformed)?;
            let target = next_destination
                .energy
                .get_mut(destination_index)
                .ok_or(Error::Malformed)?;
            if actual.unit != target.unit {
                return Err(Error::Unsupported);
            }
            let capacity = destination_definition
                .energy
                .get(destination_index)
                .ok_or(Error::Malformed)?
                .capacity;
            let amount = requested
                .min(actual.amount)
                .min(capacity.checked_sub(target.amount).ok_or(Error::Limit)?);
            actual.amount -= amount;
            target.amount = target.amount.checked_add(amount).ok_or(Error::Limit)?;
            amount
        }
    };
    source_definition.check(&next_source)?;
    destination_definition.check(&next_destination)?;
    if !simulate {
        *source = next_source;
        *destination = next_destination;
    }
    Ok(amount)
}

pub const MENU_CHANNEL: &str = "pumpkin:machine_menu";
pub const ACTION_CHANNEL: &str = "pumpkin:machine_action";
pub const MAX_MENU_BYTES: usize = 512 * 1024;
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Layout {
    pub width: u16,
    pub height: u16,
    #[serde(default)]
    pub widgets: Vec<Widget>,
    /// A scrolling region (menu rows past the visible ones). Widgets inside
    /// `viewport`'s columns at or below its top are laid out in content
    /// coordinates down to `viewport.y + content_height`; the client shows
    /// `viewport.height` pixels of it and scrolls the rest. Omitted when absent
    /// so older layouts keep their bytes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scroll: Option<Scroll>,
}
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
/// Scrolling region of a [`Layout`].
pub struct Scroll {
    /// Visible part, in layout pixels; not empty and inside the layout frame.
    pub viewport: Rect,
    /// Height of the whole scrolled content in pixels, from `viewport.height` to 4096.
    pub content_height: u16,
}
impl Default for Layout {
    fn default() -> Self {
        Self {
            width: 176,
            height: 72,
            widgets: Vec::new(),
            scroll: None,
        }
    }
}
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Rect {
    pub x: u16,
    pub y: u16,
    pub width: u16,
    pub height: u16,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "kebab-case", deny_unknown_fields)]
pub enum Widget {
    Slot {
        rect: Rect,
        index: usize,
        label: String,
    },
    Label {
        rect: Rect,
        text: String,
    },
    Progress {
        rect: Rect,
        offset: usize,
        max: u64,
        label: String,
    },
    Tank {
        rect: Rect,
        index: usize,
        label: String,
    },
    Energy {
        rect: Rect,
        index: usize,
        label: String,
    },
    Button {
        rect: Rect,
        id: String,
        handler: String,
        label: String,
    },
    Input {
        rect: Rect,
        id: String,
        handler: String,
        label: String,
        max_bytes: usize,
    },
    /// A number the server shows, as a bar from 0 to `max`. Its value is
    /// `fields.<name>` in the snapshot's `state.user` JSON (see [`menu_field`]).
    Field {
        /// Place in layout pixels.
        rect: Rect,
        /// Field name, unique in the layout.
        name: String,
        /// Largest value, 1 to 65535.
        max: u32,
        /// Text beside the bar; may be empty.
        label: String,
    },
}
/// The value of menu field `name` in a snapshot's `state.user`, or 0.
#[must_use]
pub fn menu_field(user: &[u8], name: &str) -> u32 {
    #[derive(Deserialize)]
    struct User {
        #[serde(default)]
        fields: std::collections::BTreeMap<String, u32>,
    }
    serde_json::from_slice::<User>(user)
        .ok()
        .and_then(|user| user.fields.get(name).copied())
        .unwrap_or(0)
}
impl Widget {
    const fn rect(&self) -> Rect {
        match self {
            Self::Slot { rect, .. }
            | Self::Label { rect, .. }
            | Self::Progress { rect, .. }
            | Self::Tank { rect, .. }
            | Self::Energy { rect, .. }
            | Self::Button { rect, .. }
            | Self::Input { rect, .. }
            | Self::Field { rect, .. } => *rect,
        }
    }
}
impl Layout {
    /// Lowest pixel a widget may reach: the frame, or the scrolled content.
    fn scroll_bottom(&self) -> Result<u32, Error> {
        let Some(scroll) = self.scroll else {
            return Ok(u32::from(self.height));
        };
        let v = scroll.viewport;
        if v.width == 0
            || v.height == 0
            || u32::from(v.x) + u32::from(v.width) > u32::from(self.width)
            || u32::from(v.y) + u32::from(v.height) > u32::from(self.height)
            || scroll.content_height < v.height
            || scroll.content_height > 4096
        {
            return Err(Error::Malformed);
        }
        Ok(u32::from(self.height).max(u32::from(v.y) + u32::from(scroll.content_height)))
    }
    pub fn validate(&self, slots: usize, tanks: usize, energy: usize) -> Result<(), Error> {
        if self.width < 64
            || self.width > 512
            || self.height < 24
            || self.height > 512
            || self.widgets.len() > 128
        {
            return Err(Error::Limit);
        }
        let bottom = self.scroll_bottom()?;
        let mut actions = BTreeSet::new();
        let mut shown_slots = BTreeSet::new();
        let mut fields = BTreeSet::new();
        for widget in &self.widgets {
            let r = widget.rect();
            if r.width == 0
                || r.height == 0
                || u32::from(r.x) + u32::from(r.width) > u32::from(self.width)
                || u32::from(r.y) + u32::from(r.height) > bottom
            {
                return Err(Error::Malformed);
            }
            let label = match widget {
                Widget::Label { text, .. } => text,
                Widget::Slot { index, label, .. } => {
                    if *index >= slots || !shown_slots.insert(*index) {
                        return Err(Error::Malformed);
                    }
                    label
                }
                Widget::Tank { index, label, .. } => {
                    if *index >= tanks {
                        return Err(Error::Malformed);
                    }
                    label
                }
                Widget::Energy { index, label, .. } => {
                    if *index >= energy {
                        return Err(Error::Malformed);
                    }
                    label
                }
                Widget::Progress {
                    offset, max, label, ..
                } => {
                    if *offset > MAX_PAYLOAD - 8 || *max == 0 {
                        return Err(Error::Malformed);
                    }
                    label
                }
                Widget::Button {
                    id, handler, label, ..
                }
                | Widget::Input {
                    id, handler, label, ..
                } => {
                    if !token(id) || !token(handler) || !actions.insert(id) {
                        return Err(Error::Malformed);
                    }
                    if let Widget::Input { max_bytes, .. } = widget
                        && (*max_bytes == 0 || *max_bytes > 1024)
                    {
                        return Err(Error::Limit);
                    }
                    label
                }
                Widget::Field {
                    name, max, label, ..
                } => {
                    if !token(name)
                        || !(1..=u32::from(u16::MAX)).contains(max)
                        || !fields.insert(name)
                    {
                        return Err(Error::Malformed);
                    }
                    label
                }
            };
            if label.len() > 512 || label.chars().any(|c| c.is_control() && c != '\n') {
                return Err(Error::Limit);
            }
        }
        Ok(())
    }
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct MenuSnapshot {
    /// Fresh unguessable nonce per player/open; scoped by the admitted connection.
    pub session: [u8; 16],
    pub world: String,
    pub position: [i32; 3],
    pub revision: u64,
    pub acknowledged: u64,
    pub title: String,
    pub definition: Definition,
    pub state: State,
    pub inventory: Vec<Option<Item>>,
    pub cursor: Option<Item>,
    pub status: String,
    pub closed: bool,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct MenuAction {
    pub session: [u8; 16],
    pub revision: u64,
    pub sequence: u64,
    pub action: Action,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "kebab-case", deny_unknown_fields)]
pub enum Action {
    /// Vanilla click modes0..6: pickup, quick move, hotbar, clone, throw, drag,
    /// pickup-all. Only slot/button/mode are input; claimed stacks are never trusted.
    Click {
        slot: i32,
        button: i32,
        mode: u8,
    },
    Button {
        id: String,
    },
    Input {
        id: String,
        text: String,
    },
    Close,
}
pub fn encode_menu(snapshot: &MenuSnapshot) -> Result<Vec<u8>, Error> {
    validate_menu(snapshot)?;
    encode_json(*b"PMSN\0\0\0\x01", snapshot)
}
pub fn decode_menu(bytes: &[u8]) -> Result<MenuSnapshot, Error> {
    let result = decode_json(bytes, *b"PMSN\0\0\0\x01")?;
    validate_menu(&result)?;
    Ok(result)
}
pub fn encode_action(action: &MenuAction) -> Result<Vec<u8>, Error> {
    validate_action(action)?;
    encode_json(*b"PMSA\0\0\0\x01", action)
}
pub fn decode_action(bytes: &[u8]) -> Result<MenuAction, Error> {
    let result = decode_json(bytes, *b"PMSA\0\0\0\x01")?;
    validate_action(&result)?;
    Ok(result)
}
fn encode_json<T: Serialize>(magic: [u8; 8], value: &T) -> Result<Vec<u8>, Error> {
    let mut out = magic.to_vec();
    out.extend(serde_json::to_vec(value).map_err(|_| Error::Malformed)?);
    if out.len() > MAX_MENU_BYTES {
        return Err(Error::Limit);
    }
    Ok(out)
}
fn decode_json<'a, T: Deserialize<'a>>(bytes: &'a [u8], magic: [u8; 8]) -> Result<T, Error> {
    if bytes.len() > MAX_MENU_BYTES {
        return Err(Error::Limit);
    }
    if bytes.get(..8) != Some(&magic[..]) {
        return Err(Error::Malformed);
    }
    serde_json::from_slice(&bytes[8..]).map_err(|_| Error::Malformed)
}
fn validate_action(action: &MenuAction) -> Result<(), Error> {
    if action.session == [0; 16] || action.sequence == 0 {
        return Err(Error::Malformed);
    }
    match &action.action {
        Action::Click { slot, button, mode } => {
            if *slot < -999 || *slot > 4096 || *button < 0 || *button > 10 || *mode > 6 {
                return Err(Error::Malformed);
            }
        }
        Action::Button { id } => {
            if !token(id) {
                return Err(Error::Malformed);
            }
        }
        Action::Input { id, text } => {
            if !token(id) || text.len() > 1024 || text.chars().any(char::is_control) {
                return Err(Error::Malformed);
            }
        }
        Action::Close => {}
    }
    Ok(())
}
fn validate_menu(snapshot: &MenuSnapshot) -> Result<(), Error> {
    if snapshot.session == [0; 16]
        || snapshot.world.is_empty()
        || snapshot.world.len() > 128
        || snapshot.title.len() > 512
        || snapshot.status.len() > 512
        || snapshot.inventory.len() != 36
    {
        return Err(Error::Malformed);
    }
    let owner = snapshot
        .definition
        .block
        .split_once(':')
        .ok_or(Error::Malformed)?
        .0;
    snapshot.definition.validate(owner)?;
    snapshot.definition.menu.validate(
        snapshot.definition.slots.len(),
        snapshot.definition.tanks.len(),
        snapshot.definition.energy.len(),
    )?;
    snapshot.definition.check(&snapshot.state)?;
    snapshot.state.encode()?;
    for item in snapshot
        .inventory
        .iter()
        .chain(std::iter::once(&snapshot.cursor))
        .flatten()
    {
        if !key(&item.key)
            || item.count == 0
            || item.count > 99
            || item.components.len() > MAX_COMPONENT_BYTES
        {
            return Err(Error::Limit);
        }
    }
    Ok(())
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MachineEvent {
    Task { id: String, due: u64 },
    Menu { id: String, input: String },
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EventRequest {
    pub world: String,
    pub dimension: String,
    pub tick: u64,
    pub actor: u64,
    pub position: [i32; 3],
    pub handler: String,
    pub event: MachineEvent,
}
pub fn encode_event(request: &EventRequest) -> Result<Vec<u8>, Error> {
    if request.world.is_empty()
        || request.world.len() > 128
        || request.dimension.is_empty()
        || request.dimension.len() > 257
        || !token(&request.handler)
    {
        return Err(Error::Malformed);
    }
    let mut out = b"PMEV\0\0\0\x01".to_vec();
    put_bytes(&mut out, request.world.as_bytes())?;
    put_bytes(&mut out, request.dimension.as_bytes())?;
    out.extend(request.tick.to_be_bytes());
    out.extend(request.actor.to_be_bytes());
    for n in request.position {
        out.extend(n.to_be_bytes());
    }
    put_bytes(&mut out, request.handler.as_bytes())?;
    match &request.event {
        MachineEvent::Task { id, due } => {
            if !token(id) || request.actor != 0 {
                return Err(Error::Malformed);
            }
            out.push(0);
            put_bytes(&mut out, id.as_bytes())?;
            out.extend(due.to_be_bytes());
        }
        MachineEvent::Menu { id, input } => {
            if !token(id)
                || input.len() > 1024
                || input.chars().any(char::is_control)
                || request.actor == 0
            {
                return Err(Error::Malformed);
            }
            out.push(1);
            put_bytes(&mut out, id.as_bytes())?;
            put_bytes(&mut out, input.as_bytes())?;
        }
    }
    if out.len() > 4096 {
        return Err(Error::Limit);
    }
    Ok(out)
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MachineReply {
    pub commit: bool,
    pub reason: String,
}
pub fn decode_reply(bytes: &[u8]) -> Result<MachineReply, Error> {
    if bytes.len() > 544 || bytes.get(..8) != Some(b"PMER\0\0\0\x01") {
        return Err(Error::Malformed);
    }
    let mut r = Reader(&bytes[8..]);
    let commit = r.flag()?;
    let reason = r.text(512)?;
    if !r.0.is_empty() || reason.chars().any(|c| c.is_control() && c != '\n') {
        return Err(Error::Malformed);
    }
    Ok(MachineReply { commit, reason })
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Transfer {
    pub face: u8,
    pub kind: Kind,
    pub source: usize,
    pub destination: usize,
    pub amount: u64,
    pub simulate: bool,
    pub pull: bool,
}
pub fn decode_transfer(bytes: &[u8]) -> Result<Transfer, Error> {
    let mut r = Reader(bytes);
    let face = r.take(1)?[0];
    let kind = decode_kind(r.take(1)?[0])?;
    let source = r.word()? as usize;
    let destination = r.word()? as usize;
    let amount = r.long()?;
    let simulate = r.flag()?;
    let pull = r.flag()?;
    if face > 5 || source > MAX_SLOTS || destination > MAX_SLOTS || !r.0.is_empty() {
        return Err(Error::Malformed);
    }
    Ok(Transfer {
        face,
        kind,
        source,
        destination,
        amount,
        simulate,
        pull,
    })
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Discovery {
    pub face: u8,
    pub kind: Kind,
    pub index: usize,
}
pub fn decode_discovery(bytes: &[u8]) -> Result<Discovery, Error> {
    let mut r = Reader(bytes);
    let face = r.take(1)?[0];
    let kind = decode_kind(r.take(1)?[0])?;
    let index = r.word()? as usize;
    if face > 5 || index > MAX_SLOTS || !r.0.is_empty() {
        return Err(Error::Malformed);
    }
    Ok(Discovery { face, kind, index })
}
const fn decode_kind(value: u8) -> Result<Kind, Error> {
    match value {
        0 => Ok(Kind::Item),
        1 => Ok(Kind::Fluid),
        2 => Ok(Kind::Energy),
        _ => Err(Error::Malformed),
    }
}
pub fn encode_endpoint(
    position: [i32; 3],
    kind: Kind,
    index: usize,
    capacity: u64,
    amount: u64,
    resource: &str,
) -> Result<Vec<u8>, Error> {
    if index > MAX_SLOTS || amount > capacity || resource.len() > 321 {
        return Err(Error::Malformed);
    }
    let mut out = b"PMEP\0\0\0\x01".to_vec();
    for n in position {
        out.extend(n.to_be_bytes());
    }
    out.push(kind as u8);
    out.extend((index as u32).to_be_bytes());
    out.extend(capacity.to_be_bytes());
    out.extend(amount.to_be_bytes());
    put_bytes(&mut out, resource.as_bytes())?;
    Ok(out)
}
/// Shared synchronous export budget used by Core and the retained component host.
/// Keeping it here avoids a Core/loader dependency cycle and charges actual exports.
pub struct InvocationBudget {
    remaining: std::sync::atomic::AtomicUsize,
    denied: std::sync::atomic::AtomicBool,
}
impl InvocationBudget {
    #[must_use]
    pub fn new(limit: usize) -> std::sync::Arc<Self> {
        std::sync::Arc::new(Self {
            remaining: std::sync::atomic::AtomicUsize::new(limit),
            denied: std::sync::atomic::AtomicBool::new(false),
        })
    }
    pub fn remaining(&self) -> usize {
        self.remaining.load(std::sync::atomic::Ordering::Relaxed)
    }
    pub fn enter(self: &std::sync::Arc<Self>) -> InvocationBudgetScope {
        InvocationBudgetScope {
            previous: INVOCATION_BUDGET.with(|slot| slot.replace(Some(self.clone()))),
            _not_send: std::marker::PhantomData,
        }
    }
}
thread_local! {static INVOCATION_BUDGET:std::cell::RefCell<Option<std::sync::Arc<InvocationBudget>>>=const{std::cell::RefCell::new(None)};}
pub struct InvocationBudgetScope {
    previous: Option<std::sync::Arc<InvocationBudget>>,
    _not_send: std::marker::PhantomData<std::rc::Rc<()>>,
}
impl Drop for InvocationBudgetScope {
    fn drop(&mut self) {
        INVOCATION_BUDGET.with(|slot| {
            slot.replace(self.previous.take());
        });
    }
}
#[must_use]
pub fn charge_invocation() -> bool {
    INVOCATION_BUDGET.with(|slot| {
        if let Some(budget) = slot.borrow().as_ref()
            && budget
                .remaining
                .try_update(
                    std::sync::atomic::Ordering::AcqRel,
                    std::sync::atomic::Ordering::Relaxed,
                    |remaining| remaining.checked_sub(1),
                )
                .is_err()
        {
            budget
                .denied
                .store(true, std::sync::atomic::Ordering::Release);
            return false;
        }
        true
    })
}
#[must_use]
pub fn budget_denied() -> bool {
    INVOCATION_BUDGET.with(|slot| {
        slot.borrow()
            .as_ref()
            .is_some_and(|budget| budget.denied.load(std::sync::atomic::Ordering::Acquire))
    })
}
