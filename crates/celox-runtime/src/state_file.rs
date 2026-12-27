//! Layout-independent state files.
//!
//! A state file records the value of every state object by its hierarchical
//! path instead of by memory offset. It can therefore be loaded into a
//! simulator built with a different backend, optimization level or memory
//! layout, as long as the design declares the same state.
//!
//! The encoding is little-endian binary:
//!
//! ```text
//! magic "CXSTATE\0" | version u16 | flags u16
//! object count u32, then per object:
//!   path str | width u64 | role u8 | is_4state u8
//!   value [ceil(width/8) bytes] | mask [same size, only for four-state objects
//!   in a four-state file]
//! schedule (only with FLAG_SCHEDULE):
//!   time u64
//!   clock count u32, then per clock: event str | period u64
//!   event count u32, then per event: scheduled event
//!   periodic count u32, then per marker: scheduled event | count u64
//!   high count u32, then per event: event str
//!   (only with FLAG_UNKNOWN_EVENTS) unknown count u32, then per event:
//!   event str
//!   processes (version 2):
//!     wakeup count u32, then per wakeup: process str | time u64
//!     waiter count u32, then per waiter:
//!       process str | site u64 | baseline count u32, then per baseline:
//!         0 u8 | counter u32 | value bytes | mask bytes, or
//!         1 u8 | value bytes | mask bytes, or
//!         2 u8 | gated counter u32 | all counter u32 | value bytes | mask bytes
//!     ready count u32, then per process: process str
//!     inactive count u32, then per process: process str
//!     update count u32, then per update:
//!       target str | lsb u64 | width u64 | value bytes | mask bytes
//!     counted count u32, then per signal: signal str | 3 × counter u32
//!     write count u32, then per host write: signal str | value bytes | mask bytes
//!     host pending u8 | finished u8
//!   version 3 replaces each process string with a tagged kernel path or
//!   activation ID, then appends the named activation graph, typed shared
//!   cells and Reactive/Re-Inactive/Re-NBA queues (see `activations`).
//! strings (only with FLAG_STRINGS): count u32, then per string: bytes
//! heap (only with FLAG_HEAP, version 5): next object handle u64
//! scheduled event: time u64 | event str | signal str | value u8
//! str: byte length u32 | UTF-8
//! bytes: byte length u32 | little-endian bytes
//! ```
//!
//! The value of a string object is one little-endian u32 per element: 0 for
//! `""`, otherwise one more than the index of its contents in the strings
//! section. Files without strings keep the earlier encoding.
//!
//! Version 1 files, which have no process section, still load. A file whose
//! processes have nothing to record is written as version 1, which older
//! builds read too. Static-only process schedules retain version 2; graphs
//! and reactive queues require version 3. Pending Observed assertion evaluations
//! require version 4, and a heap section version 5. Versions 1 through 4
//! remain readable. Version 6 adds future NBA updates after the Observed queue;
//! older versions remain readable and are still written when sufficient.
//! Version 7 adds, after the deferred ready queue, the call stacks of the
//! processes suspended inside a call: count u32, then per stack: process |
//! resume point u64 | stack bytes. A string handle in a saved frame is
//! written like the value of a string object.
//! Version 8 adds, after the call stacks, the boxes the saved frames hold
//! (see `celox_heap::BOX_CLASS`): count u32, then per box: kind u8 (0 bits,
//! 1 string) | bytes, a string written like the value of a string object. A
//! box handle in a saved frame is written as one more than the index of its
//! box.
//! Version 9 adds, after the boxes, the updates that are synchronous drives
//! (see [`NbaRecord::drive`]): count u32, then per update: queue u8 (0 NBA,
//! 1 Re-NBA, 2 future) | index u32 in that queue.
//! Version 10 adds the ordered list of activation references for pending event-controlled NBAs.
//! In version 11 each queued assignment carries a flag after its mask. A set flag
//! identifies little-endian string IDs referring to the strings section.
//! The design locates them in a string array or in fields of a mixed record.
//! Version 12 adds an optional 64-bit character offset to queued NBA records.
//! Version 13 adds the active call frames after an activation's join.
//! Each frame lists its u32 continuation and the local bindings it shadows.
//! Version 14 follows the calls with a count and u64 IDs of watched blocks.
//! Zero separates groups and marks an inherited group at the start.
//! Then come the watched calls, with
//! their outer watch length, resume point, call depth and stack byte count.
//! A nonempty stack names a unit resume slot and its continuation.
//! Files without watches or suspended activation calls keep their earlier
//! encoding.

use std::io::{self, Read, Write};

const MAGIC: &[u8; 8] = b"CXSTATE\0";
const VERSION: u16 = 14;

mod activations;
use activations::*;
pub use activations::{
    ActivationCallRecord, ActivationRecord, FrameValueKind, FrameValueRecord, ProcessRef,
};
const FLAG_FOUR_STATE: u16 = 1 << 0;
const FLAG_SCHEDULE: u16 = 1 << 1;
/// The schedule lists events whose signal was x or z. Set only when there are
/// any, so other files keep their earlier encoding.
const FLAG_UNKNOWN_EVENTS: u16 = 1 << 2;
/// String objects refer to a strings section after the schedule.
const FLAG_STRINGS: u16 = 1 << 3;
/// A heap section after the strings records the next object handle, which
/// the handles of named events in the saved values stay below.
const FLAG_HEAP: u16 = 1 << 4;

/// How a state object gets its value.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StateRole {
    /// Held across evaluations: registers, memories and inputs.
    State,
    /// Written by combinational logic and recomputed from the other state.
    Comb,
}

/// The saved value of one state object.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StateObject {
    pub path: String,
    pub width: usize,
    pub role: StateRole,
    pub is_4state: bool,
    /// `ceil(width / 8)` little-endian bytes.
    pub value: Vec<u8>,
    /// X/Z mask with the layout of `value`, present for four-state objects
    /// of a four-state simulation.
    pub mask: Option<Vec<u8>>,
}

/// A pending event of a time-based simulation, identified by name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScheduledEvent {
    pub time: u64,
    /// Path of the event (clock or reset) domain.
    pub event: String,
    /// Path of the signal the event drives.
    pub signal: String,
    pub value: u8,
}

/// Scheduling state of a time-based simulation.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ScheduleRecord {
    pub time: u64,
    /// Periodic clocks as (event path, period).
    pub clocks: Vec<(String, u64)>,
    /// Pending events, in no particular order.
    pub events: Vec<ScheduledEvent>,
    /// Pending events that a periodic clock re-schedules when they fire, with
    /// the number of identical such events.
    pub periodic: Vec<(ScheduledEvent, u64)>,
    /// Event paths whose signal was high when edge detection last sampled it.
    /// An x counts as high.
    pub high_events: Vec<String>,
    /// Event paths whose signal was x or z when edge detection last sampled
    /// it.
    pub unknown_events: Vec<String>,
    /// Scheduling state of the design's processes.
    pub processes: ProcessRecord,
}

/// Scheduling state of process kernels, by name. A process is named by the
/// path of its status slot, a signal by its state object path.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ProcessRecord {
    /// File-local activation graph; static kernels and frame slots are named.
    /// Child records occur in spawn order. All edges refer to IDs.
    pub activations: Vec<ActivationRecord>,
    /// Values shared by automatic locals across activations.
    pub cells: Vec<FrameValueRecord>,
    pub reactive: Vec<ProcessRef>,
    pub observed: Vec<ProcessRef>,
    pub re_inactive: Vec<ProcessRef>,
    pub re_nba_queue: Vec<NbaRecord>,
    /// Suspended processes and the time each resumes at.
    pub wakeups: Vec<(ProcessRef, u64)>,
    /// Processes suspended at a wait.
    pub waiters: Vec<WaiterRecord>,
    /// Processes ready in the active region of the current time.
    pub ready: Vec<ProcessRef>,
    pub deferred_ready: Vec<ProcessRef>,
    /// Event-controlled NBA observers in their registration order.
    pub nba_observers: Vec<ProcessRef>,
    /// Processes resuming in the inactive region of the current time.
    pub inactive: Vec<ProcessRef>,
    /// Queued nonblocking assignments, in issue order.
    pub nba_queue: Vec<NbaRecord>,
    /// Future updates: due time, Re-NBA region, captured assignment.
    pub delayed_nba: Vec<(u64, bool, NbaRecord)>,
    /// Counter values each counted domain last triggered on, by counted
    /// signal, in changes/rises/falls order.
    pub domain_counters: Vec<(String, [u32; 3])>,
    /// Values the host wrote to waited signals that the next step has yet
    /// to show the waits, in write order: signal, value and mask bytes.
    pub host_writes: Vec<(String, Vec<u8>, Vec<u8>)>,
    /// The host changed state the next step settles at the current time.
    pub host_pending: bool,
    /// A process finished the simulation.
    pub finished: bool,
    /// The frames of the calls processes are suspended inside.
    pub call_stacks: Vec<CallStackRecord>,
    /// The values of the boxes the saved frames hold: a box handle in a
    /// frame is written as one more than the index of its box here, so the
    /// frames that shared a box share it again when the file is loaded.
    pub boxes: Vec<BoxRecord>,
}

/// The value of a box (see `celox_heap::BOX_CLASS`): its bytes, a string
/// handle among them written as the value of a string object.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BoxRecord {
    /// [`FrameValueKind::String`] when the value is a string.
    pub kind: FrameValueKind,
    pub bytes: Vec<u8>,
}

/// The frames of the calls a process is suspended inside (see
/// `celox_runtime::SavedCalls`): its kernel's resume point and the stack
/// below the innermost live frame, with each string handle written as the
/// value of a string object.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CallStackRecord {
    pub process: ProcessRef,
    pub resume: u64,
    pub stack: Vec<u8>,
}

/// A process suspended at a wait.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WaiterRecord {
    pub process: ProcessRef,
    /// Index of the wait site among the process's sites.
    pub site: u64,
    /// What each term of the site compares against.
    pub baselines: Vec<BaselineRecord>,
}

/// What one term of a waiting process compares against.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BaselineRecord {
    /// A counted signal's counter value when the wait began, and its value
    /// at the last check as little-endian bytes.
    Counter {
        seen: u32,
        value: Vec<u8>,
        mask: Vec<u8>,
    },
    /// The signal's value at the last check, as little-endian bytes.
    Value { value: Vec<u8>, mask: Vec<u8> },
    /// A term whose `iff` gate a write judges at the write: its gated
    /// counter when the wait began, its counter of all occurrences and the
    /// signal's value at the last check, as little-endian bytes.
    Gated {
        gated: u32,
        all: u32,
        value: Vec<u8>,
        mask: Vec<u8>,
    },
}

impl ProcessRecord {
    /// Updates in the NBA, Re-NBA and future queues, in that order.
    pub fn queued_nbas(&self) -> impl Iterator<Item = &NbaRecord> {
        self.nba_queue
            .iter()
            .chain(&self.re_nba_queue)
            .chain(self.delayed_nba.iter().map(|(_, _, update)| update))
    }
}

/// A queued nonblocking assignment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NbaRecord {
    pub target: String,
    /// The value contains portable string IDs at the string slots of the
    /// assigned range. In a mixed record, other fields retain their bits.
    pub string_ids: bool,
    /// A sampled subscript for a string character update. Its value holds one byte.
    pub string_index: Option<u64>,
    pub lsb: u64,
    pub width: u64,
    /// Little-endian bytes of the assigned value and its unknown bits.
    pub value: Vec<u8>,
    pub mask: Vec<u8>,
    /// A synchronous drive of a clocking block output, of which only the
    /// last of those that mature together for the same bits is driven (IEEE
    /// 1800-2023 14.16.2).
    pub drive: bool,
}

/// Contents of a state file.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct StateFile {
    pub four_state: bool,
    pub objects: Vec<StateObject>,
    pub schedule: Option<ScheduleRecord>,
    /// Contents of the strings that string objects refer to.
    pub strings: Vec<Vec<u8>>,
    /// The handle the next heap object gets, when named events, whose
    /// handles are saved as values, were created (IEEE 1800-2023 15.5).
    pub next_object: Option<u64>,
}

/// A state file that could not be read.
#[derive(Debug, thiserror::Error)]
pub enum StateFileError {
    #[error(transparent)]
    Io(#[from] io::Error),
    #[error("not a Celox state file")]
    BadMagic,
    #[error("unsupported state file version {0} (this build reads version {VERSION})")]
    UnsupportedVersion(u16),
    #[error("malformed state file: {0}")]
    Malformed(String),
}

/// A state object whose saved values differ between two files.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StateDifference {
    /// Present in both files with a different width or value.
    Changed {
        path: String,
        left: StateObject,
        right: StateObject,
    },
    /// Present only in the left file.
    OnlyLeft(StateObject),
    /// Present only in the right file.
    OnlyRight(StateObject),
}

impl StateFile {
    pub fn write_to(&self, mut writer: impl Write) -> io::Result<()> {
        let w = &mut writer;
        w.write_all(MAGIC)?;
        let processes = self
            .schedule
            .as_ref()
            .map(|schedule| &schedule.processes)
            .filter(|processes| **processes != ProcessRecord::default());
        let version = processes.map_or(1, |p| {
            if p.activations
                .iter()
                .any(|a| !a.watching_blocks.is_empty() || !a.block_calls.is_empty())
            {
                14
            } else if p.activations.iter().any(|a| !a.calls.is_empty()) {
                13
            } else if p.queued_nbas().any(|n| n.string_index.is_some()) {
                12
            } else if p.queued_nbas().any(|n| n.string_ids) {
                11
            } else if !p.nba_observers.is_empty() {
                10
            } else if drives(p).next().is_some() {
                9
            } else if !p.boxes.is_empty() {
                8
            } else if !p.call_stacks.is_empty() {
                7
            } else if !p.delayed_nba.is_empty() || !p.deferred_ready.is_empty() {
                6
            } else if !p.observed.is_empty() {
                4
            } else if needs_v3(p) {
                3
            } else {
                2
            }
        });
        // A heap section needs version 5, which always lists processes.
        let empty = ProcessRecord::default();
        let (version, processes) = match (self.next_object, &self.schedule) {
            (Some(_), Some(_)) => (version.max(5), Some(processes.unwrap_or(&empty))),
            (Some(_), None) => (5, processes),
            (None, _) => (version, processes),
        };
        put_u16(w, version)?;
        let mut flags = 0;
        if self.four_state {
            flags |= FLAG_FOUR_STATE;
        }
        if let Some(schedule) = &self.schedule {
            flags |= FLAG_SCHEDULE;
            if !schedule.unknown_events.is_empty() {
                flags |= FLAG_UNKNOWN_EVENTS;
            }
        }
        if !self.strings.is_empty() {
            flags |= FLAG_STRINGS;
        }
        if self.next_object.is_some() {
            flags |= FLAG_HEAP;
        }
        put_u16(w, flags)?;
        put_len(w, self.objects.len())?;
        for object in &self.objects {
            put_str(w, &object.path)?;
            put_u64(w, object.width as u64)?;
            w.write_all(&[
                match object.role {
                    StateRole::State => 0,
                    StateRole::Comb => 1,
                },
                object.is_4state as u8,
            ])?;
            let size = object.width.div_ceil(8);
            assert_eq!(object.value.len(), size, "value size of `{}`", object.path);
            w.write_all(&object.value)?;
            if self.four_state && object.is_4state {
                let mask = object.mask.as_deref().unwrap_or_default();
                assert_eq!(mask.len(), size, "mask size of `{}`", object.path);
                w.write_all(mask)?;
            }
        }
        if let Some(schedule) = &self.schedule {
            put_u64(w, schedule.time)?;
            put_len(w, schedule.clocks.len())?;
            for (event, period) in &schedule.clocks {
                put_str(w, event)?;
                put_u64(w, *period)?;
            }
            put_len(w, schedule.events.len())?;
            for event in &schedule.events {
                put_event(w, event)?;
            }
            put_len(w, schedule.periodic.len())?;
            for (event, count) in &schedule.periodic {
                put_event(w, event)?;
                put_u64(w, *count)?;
            }
            put_len(w, schedule.high_events.len())?;
            for event in &schedule.high_events {
                put_str(w, event)?;
            }
            if !schedule.unknown_events.is_empty() {
                put_len(w, schedule.unknown_events.len())?;
                for event in &schedule.unknown_events {
                    put_str(w, event)?;
                }
            }
            if let Some(processes) = processes {
                put_processes(w, processes, version)?;
            }
        }
        if !self.strings.is_empty() {
            put_len(w, self.strings.len())?;
            for string in &self.strings {
                put_bytes(w, string)?;
            }
        }
        if let Some(next_object) = self.next_object {
            put_u64(w, next_object)?;
        }
        Ok(())
    }

    pub fn read_from(mut reader: impl Read) -> Result<Self, StateFileError> {
        let r = &mut reader;
        let mut magic = [0; 8];
        r.read_exact(&mut magic)?;
        if &magic != MAGIC {
            return Err(StateFileError::BadMagic);
        }
        let version = get_u16(r)?;
        if !(1..=VERSION).contains(&version) {
            return Err(StateFileError::UnsupportedVersion(version));
        }
        let flags = get_u16(r)?;
        let four_state = flags & FLAG_FOUR_STATE != 0;
        let count = get_u32(r)?;
        let mut objects = Vec::new();
        for _ in 0..count {
            let path = get_str(r)?;
            let width = usize::try_from(get_u64(r)?)
                .map_err(|_| StateFileError::Malformed(format!("width of `{path}`")))?;
            let mut tags = [0; 2];
            r.read_exact(&mut tags)?;
            let role = match tags[0] {
                0 => StateRole::State,
                1 => StateRole::Comb,
                other => {
                    return Err(StateFileError::Malformed(format!(
                        "role {other} of `{path}`"
                    )));
                }
            };
            let is_4state = tags[1] != 0;
            let size = width.div_ceil(8);
            let value = get_bytes(r, size)?;
            let mask = if four_state && is_4state {
                Some(get_bytes(r, size)?)
            } else {
                None
            };
            objects.push(StateObject {
                path,
                width,
                role,
                is_4state,
                value,
                mask,
            });
        }
        let schedule = if flags & FLAG_SCHEDULE != 0 {
            let time = get_u64(r)?;
            let clocks = (0..get_u32(r)?)
                .map(|_| Ok((get_str(r)?, get_u64(r)?)))
                .collect::<Result<_, StateFileError>>()?;
            let events = (0..get_u32(r)?)
                .map(|_| get_event(r))
                .collect::<Result<_, _>>()?;
            let periodic = (0..get_u32(r)?)
                .map(|_| Ok((get_event(r)?, get_u64(r)?)))
                .collect::<Result<_, StateFileError>>()?;
            let high_events = (0..get_u32(r)?)
                .map(|_| get_str(r))
                .collect::<Result<_, _>>()?;
            let unknown_events = if flags & FLAG_UNKNOWN_EVENTS != 0 {
                (0..get_u32(r)?)
                    .map(|_| get_str(r))
                    .collect::<Result<_, _>>()?
            } else {
                Vec::new()
            };
            let processes = if version >= 2 {
                get_processes(r, version)?
            } else {
                ProcessRecord::default()
            };
            Some(ScheduleRecord {
                time,
                clocks,
                events,
                periodic,
                high_events,
                unknown_events,
                processes,
            })
        } else {
            None
        };
        let strings = if flags & FLAG_STRINGS != 0 {
            (0..get_u32(r)?)
                .map(|_| get_len_bytes(r))
                .collect::<Result<_, _>>()?
        } else {
            Vec::new()
        };
        let next_object = if flags & FLAG_HEAP != 0 {
            Some(get_u64(r)?)
        } else {
            None
        };
        let mut rest = [0; 1];
        if r.read(&mut rest)? != 0 {
            return Err(StateFileError::Malformed(
                "trailing bytes after the last section".into(),
            ));
        }
        Ok(Self {
            four_state,
            objects,
            schedule,
            strings,
            next_object,
        })
    }

    /// Objects whose saved values differ between `self` and `other`, by
    /// path. Combinational objects are recomputed from the other state, so
    /// they are compared only with `include_comb`; an object counts as
    /// combinational if either file says so, which hides values that
    /// optimizations left stale.
    pub fn diff(&self, other: &Self, include_comb: bool) -> Vec<StateDifference> {
        use std::collections::BTreeMap;

        let left: BTreeMap<_, _> = self.objects.iter().map(|o| (&o.path, o)).collect();
        let right: BTreeMap<_, _> = other.objects.iter().map(|o| (&o.path, o)).collect();
        let compared = |object: &StateObject| include_comb || object.role == StateRole::State;
        let mut differences = Vec::new();
        for (path, l) in &left {
            match right.get(path) {
                Some(r) => {
                    if !(compared(l) && compared(r)) {
                        continue;
                    }
                    let lmask = l.mask.as_deref().unwrap_or_default();
                    let rmask = r.mask.as_deref().unwrap_or_default();
                    if l.width != r.width || l.value != r.value || !masks_equal(lmask, rmask) {
                        differences.push(StateDifference::Changed {
                            path: (*path).clone(),
                            left: (*l).clone(),
                            right: (*r).clone(),
                        });
                    }
                }
                None if compared(l) => differences.push(StateDifference::OnlyLeft((*l).clone())),
                None => {}
            }
        }
        for (path, r) in &right {
            if !left.contains_key(path) && compared(r) {
                differences.push(StateDifference::OnlyRight((*r).clone()));
            }
        }
        differences
    }
}

/// A missing mask means all bits are known.
fn masks_equal(left: &[u8], right: &[u8]) -> bool {
    let len = left.len().max(right.len());
    (0..len).all(|i| left.get(i).copied().unwrap_or(0) == right.get(i).copied().unwrap_or(0))
}

/// Format little-endian bytes as a hexadecimal number of `width` bits, with
/// X/Z bits from `mask` shown as `x`.
pub fn format_state_value(value: &[u8], mask: Option<&[u8]>, width: usize) -> String {
    let digits = width.div_ceil(4).max(1);
    (0..digits)
        .rev()
        .map(|digit| {
            let nibble = |bytes: &[u8]| {
                let byte = bytes.get(digit / 2).copied().unwrap_or(0);
                (byte >> ((digit % 2) * 4)) & 0xf
            };
            if mask.is_some_and(|mask| nibble(mask) != 0) {
                'x'
            } else {
                char::from_digit(u32::from(nibble(value)), 16).unwrap()
            }
        })
        .collect()
}

fn put_u16(w: &mut impl Write, value: u16) -> io::Result<()> {
    w.write_all(&value.to_le_bytes())
}

fn put_u64(w: &mut impl Write, value: u64) -> io::Result<()> {
    w.write_all(&value.to_le_bytes())
}

fn put_len(w: &mut impl Write, len: usize) -> io::Result<()> {
    let len = u32::try_from(len)
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "too many entries"))?;
    w.write_all(&len.to_le_bytes())
}

fn put_str(w: &mut impl Write, value: &str) -> io::Result<()> {
    put_len(w, value.len())?;
    w.write_all(value.as_bytes())
}

fn put_event(w: &mut impl Write, event: &ScheduledEvent) -> io::Result<()> {
    put_u64(w, event.time)?;
    put_str(w, &event.event)?;
    put_str(w, &event.signal)?;
    w.write_all(&[event.value])
}

fn put_bytes(w: &mut impl Write, bytes: &[u8]) -> io::Result<()> {
    put_len(w, bytes.len())?;
    w.write_all(bytes)
}

fn put_processes(w: &mut impl Write, processes: &ProcessRecord, version: u16) -> io::Result<()> {
    put_len(w, processes.wakeups.len())?;
    for (process, time) in &processes.wakeups {
        put_process(w, process, version)?;
        put_u64(w, *time)?;
    }
    put_len(w, processes.waiters.len())?;
    for waiter in &processes.waiters {
        put_process(w, &waiter.process, version)?;
        put_u64(w, waiter.site)?;
        put_len(w, waiter.baselines.len())?;
        for baseline in &waiter.baselines {
            match baseline {
                BaselineRecord::Counter { seen, value, mask } => {
                    w.write_all(&[0])?;
                    w.write_all(&seen.to_le_bytes())?;
                    put_bytes(w, value)?;
                    put_bytes(w, mask)?;
                }
                BaselineRecord::Value { value, mask } => {
                    w.write_all(&[1])?;
                    put_bytes(w, value)?;
                    put_bytes(w, mask)?;
                }
                BaselineRecord::Gated {
                    gated,
                    all,
                    value,
                    mask,
                } => {
                    w.write_all(&[2])?;
                    w.write_all(&gated.to_le_bytes())?;
                    w.write_all(&all.to_le_bytes())?;
                    put_bytes(w, value)?;
                    put_bytes(w, mask)?;
                }
            }
        }
    }
    put_process_list(w, &processes.ready, version)?;
    put_process_list(w, &processes.inactive, version)?;
    put_len(w, processes.nba_queue.len())?;
    for update in &processes.nba_queue {
        put_nba(w, update, version)?;
    }
    put_len(w, processes.domain_counters.len())?;
    for (signal, counters) in &processes.domain_counters {
        put_str(w, signal)?;
        for counter in counters {
            w.write_all(&counter.to_le_bytes())?;
        }
    }
    put_len(w, processes.host_writes.len())?;
    for (signal, value, mask) in &processes.host_writes {
        put_str(w, signal)?;
        put_bytes(w, value)?;
        put_bytes(w, mask)?;
    }
    w.write_all(&[processes.host_pending as u8, processes.finished as u8])?;
    if version >= 3 {
        put_extension(w, processes, version)?;
    }
    if version >= 4 {
        put_process_list(w, &processes.observed, version)?;
    }
    if version >= 6 {
        put_len(w, processes.delayed_nba.len())?;
        for (time, program, update) in &processes.delayed_nba {
            put_u64(w, *time)?;
            w.write_all(&[u8::from(*program)])?;
            put_nba(w, update, version)?;
        }
        put_process_list(w, &processes.deferred_ready, version)?;
    }
    if version >= 7 {
        put_len(w, processes.call_stacks.len())?;
        for saved in &processes.call_stacks {
            put_process(w, &saved.process, version)?;
            put_u64(w, saved.resume)?;
            put_bytes(w, &saved.stack)?;
        }
    }
    if version >= 8 {
        put_len(w, processes.boxes.len())?;
        for saved in &processes.boxes {
            w.write_all(&[u8::from(saved.kind == FrameValueKind::String)])?;
            put_bytes(w, &saved.bytes)?;
        }
    }
    if version >= 9 {
        let drives: Vec<_> = drives(processes).collect();
        put_len(w, drives.len())?;
        for (queue, index) in drives {
            w.write_all(&[queue])?;
            put_len(w, index)?;
        }
    }
    if version >= 10 {
        put_process_list(w, &processes.nba_observers, version)?;
    }
    Ok(())
}

/// The queue (0 NBA, 1 Re-NBA, 2 future) and the index in it of each
/// synchronous drive of `processes` (see the version 9 section).
fn drives(processes: &ProcessRecord) -> impl Iterator<Item = (u8, usize)> + '_ {
    let delayed = processes.delayed_nba.iter().map(|(_, _, update)| update);
    let drives =
        |queue: u8, update: (usize, &NbaRecord)| update.1.drive.then_some((queue, update.0));
    let nba = processes.nba_queue.iter().enumerate();
    let re_nba = processes.re_nba_queue.iter().enumerate();
    nba.filter_map(move |update| drives(0, update))
        .chain(re_nba.filter_map(move |update| drives(1, update)))
        .chain(
            delayed
                .enumerate()
                .filter_map(move |update| drives(2, update)),
        )
}

fn get_flag(r: &mut impl Read) -> Result<bool, StateFileError> {
    let mut flag = [0; 1];
    r.read_exact(&mut flag)?;
    match flag[0] {
        0 => Ok(false),
        1 => Ok(true),
        other => Err(StateFileError::Malformed(format!("flag {other}"))),
    }
}

fn get_len_bytes(r: &mut impl Read) -> Result<Vec<u8>, StateFileError> {
    let len = get_u32(r)? as usize;
    Ok(get_bytes(r, len)?)
}

fn put_nba(w: &mut impl Write, update: &NbaRecord, version: u16) -> io::Result<()> {
    put_str(w, &update.target)?;
    put_u64(w, update.lsb)?;
    put_u64(w, update.width)?;
    put_bytes(w, &update.value)?;
    put_bytes(w, &update.mask)?;
    if version >= 11 {
        w.write_all(&[u8::from(update.string_ids)])?;
    }
    if version >= 12 {
        w.write_all(&[u8::from(update.string_index.is_some())])?;
        if let Some(index) = update.string_index {
            w.write_all(&index.to_le_bytes())?;
        }
    }
    Ok(())
}

fn get_nba(r: &mut impl Read, version: u16) -> Result<NbaRecord, StateFileError> {
    Ok(NbaRecord {
        target: get_str(r)?,
        lsb: get_u64(r)?,
        width: get_u64(r)?,
        value: get_len_bytes(r)?,
        mask: get_len_bytes(r)?,
        string_ids: version >= 11 && get_flag(r)?,
        string_index: if version >= 12 && get_flag(r)? {
            Some(get_u64(r)?)
        } else {
            None
        },
        drive: false,
    })
}

fn get_processes(r: &mut impl Read, version: u16) -> Result<ProcessRecord, StateFileError> {
    let wakeups = (0..get_u32(r)?)
        .map(|_| Ok((get_process(r, version)?, get_u64(r)?)))
        .collect::<Result<_, StateFileError>>()?;
    let waiters = (0..get_u32(r)?)
        .map(|_| {
            let process = get_process(r, version)?;
            let site = get_u64(r)?;
            let baselines = (0..get_u32(r)?)
                .map(|_| {
                    let mut tag = [0; 1];
                    r.read_exact(&mut tag)?;
                    match tag[0] {
                        0 => Ok(BaselineRecord::Counter {
                            seen: get_u32(r)?,
                            value: get_len_bytes(r)?,
                            mask: get_len_bytes(r)?,
                        }),
                        1 => Ok(BaselineRecord::Value {
                            value: get_len_bytes(r)?,
                            mask: get_len_bytes(r)?,
                        }),
                        2 => Ok(BaselineRecord::Gated {
                            gated: get_u32(r)?,
                            all: get_u32(r)?,
                            value: get_len_bytes(r)?,
                            mask: get_len_bytes(r)?,
                        }),
                        other => Err(StateFileError::Malformed(format!("baseline {other}"))),
                    }
                })
                .collect::<Result<_, StateFileError>>()?;
            Ok(WaiterRecord {
                process,
                site,
                baselines,
            })
        })
        .collect::<Result<_, StateFileError>>()?;
    let ready = get_process_list(r, version)?;
    let inactive = get_process_list(r, version)?;
    let nba_queue = (0..get_u32(r)?)
        .map(|_| get_nba(r, version))
        .collect::<Result<_, StateFileError>>()?;
    let domain_counters = (0..get_u32(r)?)
        .map(|_| Ok((get_str(r)?, [get_u32(r)?, get_u32(r)?, get_u32(r)?])))
        .collect::<Result<_, StateFileError>>()?;
    let host_writes = (0..get_u32(r)?)
        .map(|_| Ok((get_str(r)?, get_len_bytes(r)?, get_len_bytes(r)?)))
        .collect::<Result<_, StateFileError>>()?;
    let mut result = ProcessRecord {
        wakeups,
        waiters,
        ready,
        inactive,
        nba_queue,
        domain_counters,
        host_writes,
        host_pending: get_flag(r)?,
        finished: get_flag(r)?,
        ..ProcessRecord::default()
    };
    if version >= 3 {
        get_extension(r, &mut result, version)?;
    }
    if version >= 4 {
        result.observed = get_process_list(r, version)?;
    }
    if version >= 6 {
        result.delayed_nba = (0..get_u32(r)?)
            .map(|_| Ok((get_u64(r)?, get_flag(r)?, get_nba(r, version)?)))
            .collect::<Result<_, StateFileError>>()?;
        result.deferred_ready = get_process_list(r, version)?;
    }
    if version >= 7 {
        result.call_stacks = (0..get_u32(r)?)
            .map(|_| {
                Ok(CallStackRecord {
                    process: get_process(r, version)?,
                    resume: get_u64(r)?,
                    stack: get_len_bytes(r)?,
                })
            })
            .collect::<Result<_, StateFileError>>()?;
    }
    if version >= 8 {
        result.boxes = (0..get_u32(r)?)
            .map(|_| {
                let kind = if get_flag(r)? {
                    FrameValueKind::String
                } else {
                    FrameValueKind::Bits
                };
                Ok(BoxRecord {
                    kind,
                    bytes: get_len_bytes(r)?,
                })
            })
            .collect::<Result<_, StateFileError>>()?;
    }
    if version >= 9 {
        for _ in 0..get_u32(r)? {
            let queue = get_u8(r)?;
            let index = get_u32(r)? as usize;
            let update = match queue {
                0 => result.nba_queue.get_mut(index),
                1 => result.re_nba_queue.get_mut(index),
                2 => result
                    .delayed_nba
                    .get_mut(index)
                    .map(|(_, _, update)| update),
                _ => None,
            };
            update
                .ok_or_else(|| StateFileError::Malformed(format!("drive {queue} {index}")))?
                .drive = true;
        }
    }
    if version >= 10 {
        result.nba_observers = get_process_list(r, version)?;
    }
    Ok(result)
}

fn get_u8(r: &mut impl Read) -> io::Result<u8> {
    let mut byte = [0; 1];
    r.read_exact(&mut byte)?;
    Ok(byte[0])
}

fn get_u16(r: &mut impl Read) -> io::Result<u16> {
    let mut bytes = [0; 2];
    r.read_exact(&mut bytes)?;
    Ok(u16::from_le_bytes(bytes))
}

fn get_u32(r: &mut impl Read) -> io::Result<u32> {
    let mut bytes = [0; 4];
    r.read_exact(&mut bytes)?;
    Ok(u32::from_le_bytes(bytes))
}

fn get_u64(r: &mut impl Read) -> io::Result<u64> {
    let mut bytes = [0; 8];
    r.read_exact(&mut bytes)?;
    Ok(u64::from_le_bytes(bytes))
}

fn get_bytes(r: &mut impl Read, len: usize) -> io::Result<Vec<u8>> {
    // Read through `take` so a corrupt length fails at end of input instead
    // of allocating the claimed size up front.
    let mut bytes = Vec::new();
    r.take(len as u64).read_to_end(&mut bytes)?;
    if bytes.len() != len {
        return Err(io::ErrorKind::UnexpectedEof.into());
    }
    Ok(bytes)
}

fn get_str(r: &mut impl Read) -> Result<String, StateFileError> {
    let len = get_u32(r)? as usize;
    String::from_utf8(get_bytes(r, len)?)
        .map_err(|_| StateFileError::Malformed("path is not UTF-8".into()))
}

fn get_event(r: &mut impl Read) -> Result<ScheduledEvent, StateFileError> {
    let time = get_u64(r)?;
    let event = get_str(r)?;
    let signal = get_str(r)?;
    let mut value = [0; 1];
    r.read_exact(&mut value)?;
    Ok(ScheduledEvent {
        time,
        event,
        signal,
        value: value[0],
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn object(path: &str, role: StateRole, value: u8) -> StateObject {
        StateObject {
            path: path.into(),
            width: 8,
            role,
            is_4state: true,
            value: vec![value],
            mask: Some(vec![0]),
        }
    }

    fn sample() -> StateFile {
        let event = ScheduledEvent {
            time: 15,
            event: "clk".into(),
            signal: "clk".into(),
            value: 1,
        };
        StateFile {
            four_state: true,
            objects: vec![
                object("q", StateRole::State, 3),
                StateObject {
                    path: "wide".into(),
                    width: 70,
                    role: StateRole::State,
                    is_4state: false,
                    value: (0..9).collect(),
                    mask: None,
                },
                object("y", StateRole::Comb, 4),
            ],
            schedule: Some(ScheduleRecord {
                time: 10,
                clocks: vec![("clk".into(), 10)],
                events: vec![event.clone()],
                periodic: vec![(event, 1)],
                high_events: vec!["clk".into()],
                unknown_events: vec!["rst".into()],
                processes: ProcessRecord {
                    wakeups: vec![("$process[0].status".into(), 20)],
                    waiters: vec![WaiterRecord {
                        process: "$process[1].status".into(),
                        site: 2,
                        baselines: vec![
                            BaselineRecord::Counter {
                                seen: 7,
                                value: vec![2],
                                mask: vec![0],
                            },
                            BaselineRecord::Value {
                                value: vec![1],
                                mask: vec![0],
                            },
                            BaselineRecord::Gated {
                                gated: 3,
                                all: 5,
                                value: vec![1],
                                mask: vec![],
                            },
                        ],
                    }],
                    ready: vec!["$process[2].status".into()],
                    inactive: vec!["$process[3].status".into()],
                    nba_queue: vec![NbaRecord {
                        target: "q".into(),
                        string_index: None,
                        string_ids: false,
                        lsb: 2,
                        width: 3,
                        value: vec![5],
                        mask: vec![2],
                        drive: false,
                    }],
                    domain_counters: vec![("clk".into(), [1, 2, 3])],
                    host_writes: vec![("go".into(), vec![1], vec![])],
                    host_pending: true,
                    finished: false,
                    ..ProcessRecord::default()
                },
            }),
            strings: Vec::new(),
            next_object: None,
        }
    }

    #[test]
    fn strings_round_trip_after_the_schedule() {
        let mut file = sample();
        file.strings = vec![b"abc".to_vec(), Vec::new(), b"\xff".to_vec()];
        let mut bytes = Vec::new();
        file.write_to(&mut bytes).unwrap();
        assert_eq!(StateFile::read_from(bytes.as_slice()).unwrap(), file);
        file.schedule = None;
        let mut bytes = Vec::new();
        file.write_to(&mut bytes).unwrap();
        assert_eq!(StateFile::read_from(bytes.as_slice()).unwrap(), file);
    }

    #[test]
    fn deferred_active_continuations_keep_their_queue_in_version_six() {
        let mut file = sample();
        file.schedule.as_mut().unwrap().processes.deferred_ready =
            vec!["$process[4].status".into()];
        let mut bytes = Vec::new();
        file.write_to(&mut bytes).unwrap();
        assert_eq!(bytes[8..10], 6u16.to_le_bytes());
        assert_eq!(StateFile::read_from(bytes.as_slice()).unwrap(), file);
    }

    #[test]
    fn files_without_process_state_are_version_1() {
        let mut file = sample();
        let mut bytes = Vec::new();
        file.write_to(&mut bytes).unwrap();
        assert_eq!(bytes[8..10], 2u16.to_le_bytes());
        file.schedule.as_mut().unwrap().processes = ProcessRecord::default();
        let mut bytes = Vec::new();
        file.write_to(&mut bytes).unwrap();
        // Version 1 ends after the high events.
        assert_eq!(bytes[8..10], 1u16.to_le_bytes());
        assert_eq!(StateFile::read_from(bytes.as_slice()).unwrap(), file);
    }

    #[test]
    fn round_trips() {
        let file = sample();
        let mut bytes = Vec::new();
        file.write_to(&mut bytes).unwrap();
        assert_eq!(StateFile::read_from(bytes.as_slice()).unwrap(), file);
    }

    #[test]
    fn legacy_processes_keep_v2_and_activation_records_use_v3() {
        let mut file = sample();
        let mut bytes = Vec::new();
        file.write_to(&mut bytes).unwrap();
        assert_eq!(bytes[8..10], 2u16.to_le_bytes());
        let process = &mut file.schedule.as_mut().unwrap().processes;
        process.activations.push(ActivationRecord {
            block_calls: Vec::new(),
            watching_blocks: Vec::new(),
            calls: Vec::new(),
            id: 100,
            root: true,
            kernel: "kernel.status".into(),
            parent: None,
            live: true,
            private: vec![(
                "local".into(),
                FrameValueRecord {
                    width: 32,
                    is_4state: false,
                    kind: FrameValueKind::String,
                    value: vec![1, 0, 0, 0],
                    mask: vec![0; 4],
                },
            )],
            locals: vec![("shared".into(), None)],
            pending: vec![400],
            join: Some((celox_design::ForkJoin::Any, vec![400])),
        });
        process.ready = vec![ProcessRef::Activation(100)];
        process.reactive = vec![ProcessRef::Kernel("program.status".into())];
        file.strings.push(b"off-backend".to_vec());
        bytes.clear();
        file.write_to(&mut bytes).unwrap();
        assert_eq!(bytes[8..10], 3u16.to_le_bytes());
        assert_eq!(StateFile::read_from(bytes.as_slice()).unwrap(), file);
    }

    #[test]
    fn observed_assertion_queue_round_trips_in_v4() {
        let mut file = sample();
        file.schedule.as_mut().unwrap().processes.observed = vec![
            ProcessRef::Kernel("assertion.status".into()),
            ProcessRef::Activation(12),
        ];
        let mut bytes = Vec::new();
        file.write_to(&mut bytes).unwrap();
        assert_eq!(bytes[8..10], 4u16.to_le_bytes());
        assert_eq!(StateFile::read_from(bytes.as_slice()).unwrap(), file);
    }

    #[test]
    fn suspended_calls_use_v13_without_watches_and_v14_with_watches() {
        let mut file = sample();
        let p = &mut file.schedule.as_mut().unwrap().processes;
        p.activations.push(ActivationRecord {
            block_calls: Vec::new(),
            watching_blocks: Vec::new(),
            id: 0,
            root: true,
            kernel: "process".into(),
            parent: None,
            live: true,
            private: Vec::new(),
            locals: vec![("value".into(), Some(1))],
            pending: Vec::new(),
            join: None,
            calls: vec![
                ActivationCallRecord {
                    resume: 4,
                    shadowed: vec![(0, None)],
                },
                ActivationCallRecord {
                    resume: 7,
                    shadowed: vec![(0, Some(0))],
                },
            ],
        });
        for value in [1, 2] {
            p.cells.push(FrameValueRecord {
                width: 8,
                is_4state: false,
                kind: FrameValueKind::Bits,
                value: vec![value],
                mask: Vec::new(),
            });
        }
        let mut bytes = Vec::new();
        file.write_to(&mut bytes).unwrap();
        assert_eq!(bytes[8..10], 13u16.to_le_bytes());
        assert_eq!(StateFile::read_from(bytes.as_slice()).unwrap(), file);
        assert!(StateFile::read_from(&bytes[..bytes.len() - 1]).is_err());

        file.schedule.as_mut().unwrap().processes.activations[0].watching_blocks =
            vec![u64::MAX, 0, 1 << 63, (1 << 63) + 2];
        file.schedule.as_mut().unwrap().processes.activations[0].block_calls =
            vec![crate::BlockCall {
                resume: 2,
                unit: Some((6, 12)),
                top: 24,
                ..Default::default()
            }];
        bytes.clear();
        file.write_to(&mut bytes).unwrap();
        assert_eq!(bytes[8..10], 14u16.to_le_bytes());
        assert_eq!(StateFile::read_from(bytes.as_slice()).unwrap(), file);
        assert!(StateFile::read_from(&bytes[..bytes.len() - 1]).is_err());

        // Process-local C stack identities cannot be serialized.
        file.schedule.as_mut().unwrap().processes.activations[0].block_calls[0].host_call = 1;
        assert_eq!(
            file.write_to(Vec::new()).unwrap_err().kind(),
            io::ErrorKind::InvalidInput
        );
    }

    #[test]
    fn synchronous_drives_round_trip_in_v9() {
        let mut file = sample();
        let processes = &mut file.schedule.as_mut().unwrap().processes;
        let update = processes.nba_queue[0].clone();
        processes.re_nba_queue = vec![
            update.clone(),
            NbaRecord {
                drive: true,
                ..update.clone()
            },
        ];
        processes.delayed_nba = vec![(
            7,
            false,
            NbaRecord {
                drive: true,
                ..update
            },
        )];
        let mut bytes = Vec::new();
        file.write_to(&mut bytes).unwrap();
        assert_eq!(bytes[8..10], 9u16.to_le_bytes());
        assert_eq!(StateFile::read_from(bytes.as_slice()).unwrap(), file);
    }

    #[test]
    fn string_assignment_payloads_in_all_queues_round_trip_in_v11() {
        let mut file = sample();
        file.strings.push(b"captured".to_vec());
        let p = &mut file.schedule.as_mut().unwrap().processes;
        let mut update = p.nba_queue[0].clone();
        update.string_ids = true;
        update.width = 32;
        update.lsb = 0;
        update.value = 1u32.to_le_bytes().to_vec();
        update.mask.clear();
        p.nba_queue.push(update.clone());
        p.re_nba_queue.push(update.clone());
        p.delayed_nba.push((9, false, update));
        let mut bytes = Vec::new();
        file.write_to(&mut bytes).unwrap();
        assert_eq!(bytes[8..10], 11u16.to_le_bytes());
        assert_eq!(StateFile::read_from(bytes.as_slice()).unwrap(), file);
    }

    #[test]
    fn string_character_updates_round_trip_in_v12() {
        let mut file = sample();
        let processes = &mut file.schedule.as_mut().unwrap().processes;
        let whole = processes.nba_queue[0].clone();
        let byte = NbaRecord {
            string_index: Some(1_u64 << 48),
            ..whole.clone()
        };
        processes.nba_queue.push(byte.clone());
        processes.re_nba_queue = vec![byte.clone(), whole.clone()];
        processes.delayed_nba = vec![(27, false, whole), (27, false, byte)];
        let mut bytes = Vec::new();
        file.write_to(&mut bytes).unwrap();
        assert_eq!(bytes[8..10], 12u16.to_le_bytes());
        assert_eq!(StateFile::read_from(bytes.as_slice()).unwrap(), file);
    }

    #[test]
    fn heap_section_round_trips_in_v5() {
        let mut file = sample();
        file.next_object = Some(42);
        file.schedule.as_mut().unwrap().processes = ProcessRecord::default();
        let mut bytes = Vec::new();
        file.write_to(&mut bytes).unwrap();
        assert_eq!(bytes[8..10], 5u16.to_le_bytes());
        assert_eq!(StateFile::read_from(bytes.as_slice()).unwrap(), file);
        file.schedule = None;
        let mut bytes = Vec::new();
        file.write_to(&mut bytes).unwrap();
        assert_eq!(StateFile::read_from(bytes.as_slice()).unwrap(), file);
    }

    #[test]
    fn rejects_foreign_and_truncated_input() {
        assert!(matches!(
            StateFile::read_from(&b"not a state file"[..]),
            Err(StateFileError::BadMagic)
        ));
        let mut bytes = Vec::new();
        sample().write_to(&mut bytes).unwrap();
        for len in [10, bytes.len() - 1] {
            assert!(StateFile::read_from(&bytes[..len]).is_err());
        }
        bytes.push(0);
        assert!(matches!(
            StateFile::read_from(bytes.as_slice()),
            Err(StateFileError::Malformed(_))
        ));
    }

    #[test]
    fn diff_ignores_combinational_objects_unless_asked() {
        let left = sample();
        let mut right = sample();
        right.objects[0].value = vec![5];
        right.objects[2].value = vec![9];
        let paths = |differences: Vec<StateDifference>| -> Vec<String> {
            differences
                .into_iter()
                .map(|difference| match difference {
                    StateDifference::Changed { path, .. } => path,
                    StateDifference::OnlyLeft(o) | StateDifference::OnlyRight(o) => o.path,
                })
                .collect()
        };
        assert_eq!(paths(left.diff(&right, false)), ["q"]);
        assert_eq!(paths(left.diff(&right, true)), ["q", "y"]);

        // A stale value under a state role on one side is still hidden when
        // the other side knows the object is combinational.
        right.objects[2].role = StateRole::State;
        assert_eq!(paths(left.diff(&right, false)), ["q"]);
    }

    #[test]
    fn formats_values_with_unknown_bits() {
        assert_eq!(format_state_value(&[0x3c, 0x01], None, 12), "13c");
        assert_eq!(format_state_value(&[0x3c], Some(&[0xf0]), 8), "xc");
    }
}
