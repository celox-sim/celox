//! Process waits, counted signals and nonblocking assignments of process
//! kernels.
//!
//! Most watched signals change at most once between two points at which the
//! runtime checks them, so a wait compares values: it remembers the value
//! of each of its signals when it began and tests every later value against
//! the edge it waits for (IEEE 1800-2023 9.4.2, Table 9-2). A *counted*
//! signal may change several times without a check in between; the code
//! that writes it counts each occurrence, and a wait on it compares
//! counters instead.

use celox_design::{CounterKind, NbaPosition};
use num_bigint::BigUint;

pub use crate::simulation::{Baseline, HostWatch, NbaUpdate, Waiter, Waiters};
use crate::{SignalSlot, SimulatorErrorCode, backend::SimBackend};

/// Why a simulation stopped executing before completing the work it was
/// given: the design finished the simulation, or an error occurred.
#[derive(Debug, Clone, PartialEq)]
pub enum Halt {
    /// `$finish`: the simulation ends where it is (IEEE 1800-2023 20.2).
    Finish,
    /// `$stop`: the simulation is suspended where it is (IEEE 1800-2023
    /// 20.2), and continues there with the next step.
    Stop,
    Error(SimulatorErrorCode),
}

impl From<SimulatorErrorCode> for Halt {
    fn from(error: SimulatorErrorCode) -> Self {
        Self::Error(error)
    }
}

/// A four-state value: payload and unknown-bit mask.
pub type Value = (BigUint, BigUint);

pub(crate) fn read<B: SimBackend>(backend: &B, signal: SignalSlot) -> Value {
    if signal.is_4state {
        backend.get_four_state(signal)
    } else {
        (backend.get(signal), BigUint::default())
    }
}

/// Whether the change from `old` to `new` is an occurrence of `kind`.
pub fn occurs(kind: CounterKind, old: &Value, new: &Value) -> bool {
    if kind == CounterKind::Changes {
        return old != new;
    }
    let bit = |value: &Value| (value.0.bit(0), value.1.bit(0));
    edge(kind, bit(old), bit(new))
}

// The two words contain the payload and unknown plane after conversion
// to the destination width. Only a change event considers the high bits.
#[inline]
fn word_occurs(kind: CounterKind, old: (u64, u64), new: (u64, u64)) -> bool {
    if kind == CounterKind::Changes {
        return old != new;
    }
    let low = |(bits, mask): (u64, u64)| (bits & 1 != 0, mask & 1 != 0);
    edge(kind, low(old), low(new))
}

/// Whether a least significant bit changing from `old` to `new`, each a
/// value and an unknown flag, is an edge of `kind`.
#[inline]
fn edge(
    kind: CounterKind,
    (old_value, old_unknown): (bool, bool),
    (new_value, new_unknown): (bool, bool),
) -> bool {
    if (old_value, old_unknown) == (new_value, new_unknown) {
        return false;
    }
    let (from, to) = if kind == CounterKind::Rises {
        (false, true)
    } else {
        (true, false)
    };
    // Table 9-2: a positive edge leaves 0 or reaches 1, a negative edge
    // leaves 1 or reaches 0.
    (!old_unknown && old_value == from) || (!new_unknown && new_value == to)
}

/// Occurrence counters of a counted signal.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CountedRefs {
    pub signal: SignalSlot,
    pub changes: Option<SignalSlot>,
    pub rises: Option<SignalSlot>,
    pub falls: Option<SignalSlot>,
}

impl CountedRefs {
    pub fn counter(&self, kind: CounterKind) -> Option<SignalSlot> {
        match kind {
            CounterKind::Changes => self.changes,
            CounterKind::Rises => self.rises,
            CounterKind::Falls => self.falls,
        }
    }

    pub(crate) fn snapshot<B: SimBackend>(&self, backend: &B) -> [u32; 3] {
        CounterKind::ALL.map(|kind| self.counter(kind).map_or(0, |addr| backend.get_as(addr)))
    }

    /// Observe one scalar assignment without constructing integer planes.
    /// Each level is (value, unknown), keeping X and Z distinct for changes.
    #[inline]
    pub fn bump_scalar<B: SimBackend>(
        &self,
        backend: &mut B,
        old: (bool, bool),
        new: (bool, bool),
    ) {
        debug_assert_eq!(self.signal.width, 1);
        if old != new {
            self.bump_where(backend, |kind| {
                kind == CounterKind::Changes || edge(kind, old, new)
            });
        }
    }

    /// Count a write to a signal of up to 64 bits. Each pair contains
    /// the payload and mask already truncated to the signal width.
    #[inline]
    pub fn bump_word<B: SimBackend>(&self, backend: &mut B, old: (u64, u64), new: (u64, u64)) {
        debug_assert!(self.signal.width <= 64);
        self.bump_where(backend, |kind| word_occurs(kind, old, new));
    }

    /// Count the occurrences of a change from `old` to `new`.
    pub fn bump<B: SimBackend>(&self, backend: &mut B, old: &Value, new: &Value) {
        self.bump_where(backend, |kind| occurs(kind, old, new));
    }

    #[inline]
    fn bump_where<B: SimBackend>(&self, backend: &mut B, test: impl Fn(CounterKind) -> bool) {
        for kind in CounterKind::ALL {
            if let Some(counter) = self.counter(kind)
                && test(kind)
            {
                let value: u32 = backend.get_as(counter);
                backend.set(counter, value.wrapping_add(1));
            }
        }
    }
}

/// The `iff` gate of a wait term ([`celox_design::WaitGate`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GateRefs {
    pub signal: SignalSlot,
    pub at_write: bool,
    /// The counters of a gate judged at each write
    /// ([`celox_design::GateCounters`]).
    pub counters: Option<GateCounterRefs>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GateCounterRefs {
    pub gated: SignalSlot,
    pub all: SignalSlot,
}

/// Whether the least significant bit of `gate` is a known 1.
pub fn gate_holds<B: SimBackend>(backend: &B, gate: SignalSlot) -> bool {
    StateView::new(backend).gate_holds(gate).unwrap_or_else(|| {
        let (value, unknown) = read(backend, gate);
        value.bit(0) && !unknown.bit(0)
    })
}

/// A gated term whose counters a write of its signal by the runtime or the
/// host bumps.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GatedWriteRefs {
    pub signal: SignalSlot,
    pub kind: CounterKind,
    pub gate: SignalSlot,
    pub counters: GateCounterRefs,
}

impl GatedWriteRefs {
    /// Count a change from `old` to `new`, judging the gate after it.
    pub fn bump<B: SimBackend>(&self, backend: &mut B, old: &Value, new: &Value) {
        if occurs(self.kind, old, new) {
            self.count(backend);
        }
    }

    /// Count the event on a narrow signal after both planes are stored.
    /// As in [`CountedRefs::bump_word`], the caller clips the two planes.
    pub fn bump_word<B: SimBackend>(&self, backend: &mut B, old: (u64, u64), new: (u64, u64)) {
        if word_occurs(self.kind, old, new) {
            self.count(backend);
        }
    }

    /// Count one occurrence, judging the gate as it is now.
    pub fn count<B: SimBackend>(&self, backend: &mut B) {
        let all: u32 = backend.get_as(self.counters.all);
        backend.set(self.counters.all, all.wrapping_add(1));
        if gate_holds(backend, self.gate) {
            let gated: u32 = backend.get_as(self.counters.gated);
            backend.set(self.counters.gated, gated.wrapping_add(1));
        }
    }
}

/// Run `write`, which writes `signal` in `backend`, and count it in the
/// gated `terms` on the signal, comparing the signal's planes in place.
pub fn write_gated<B: SimBackend>(
    backend: &mut B,
    signal: SignalSlot,
    terms: &[GatedWriteRefs],
    write: impl FnOnce(&mut B),
) {
    // A plain signal's planes fit a small buffer; others are read as values.
    const SMALL: usize = 32;
    let len = planes(backend, signal).map_or(usize::MAX, <[u8]>::len);
    if len > SMALL {
        let old = read(backend, signal);
        write(backend);
        let new = read(backend, signal);
        for term in terms {
            term.bump(backend, &old, &new);
        }
        return;
    }
    let mut old = [0u8; SMALL];
    old[..len].copy_from_slice(planes(backend, signal).expect("a plain signal"));
    write(backend);
    let mut new = [0u8; SMALL];
    new[..len].copy_from_slice(planes(backend, signal).expect("a plain signal"));
    for term in terms {
        if planes_occur(term.kind, &old[..len], &new[..len], signal.width) {
            term.count(backend);
        }
    }
}

/// A bit range whose changes bump an occurrence counter.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ProbeRefs {
    pub lsb: usize,
    pub msb: usize,
    pub counter: SignalSlot,
}

impl ProbeRefs {
    /// Whether the probed range differs between `old` and `new`.
    pub fn changed(&self, old: &Value, new: &Value) -> bool {
        let width = self.msb - self.lsb + 1;
        let mask = (BigUint::from(1u8) << width) - 1u8;
        let bits = |plane: &BigUint| (plane >> self.lsb) & &mask;
        bits(&old.0) != bits(&new.0) || bits(&old.1) != bits(&new.1)
    }

    pub fn bump<B: SimBackend>(&self, backend: &mut B) {
        let value: u32 = backend.get_as(self.counter);
        backend.set(self.counter, value.wrapping_add(1));
    }
}

/// One term of a wait site.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TermRefs {
    pub sampled: bool,
    pub combinational: bool,
    pub named: bool,
    pub signal: SignalSlot,
    pub kind: CounterKind,
    /// The counter of `kind`, if the signal is counted.
    pub counter: Option<SignalSlot>,
    /// Design code may write the signal. Otherwise only the host and the
    /// scheduler do, and the runtime checks the term only where they write.
    pub driven: bool,
}

/// Capture each suspension of a service-free kernel before it can
/// reuse the same NBA site. Only the scheduler constructs a batch.
#[doc(hidden)]
pub struct NbaBatch<'a> {
    pub(crate) sites: &'a [NbaSiteRefs],
    pub(crate) queue: &'a mut Vec<NbaUpdate>,
    pub(crate) remaining: u64,
    pub(crate) issued: u64,
}

/// A nonblocking assignment site.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NbaSiteRefs {
    pub delay: u64,
    pub delay_slot: Option<SignalSlot>,
    pub string_index: Option<SignalSlot>,
    pub target: SignalSlot,
    pub lsb: usize,
    pub width: usize,
    pub value: SignalSlot,
    pub position: Option<NbaPosition<SignalSlot>>,
    pub pending: Option<SignalSlot>,
    /// The site belongs to a fused flip-flop domain: its commit unit, not
    /// a process kernel, stages the update and sets the pending flag.
    pub unit: bool,
    /// See [`celox_design::NbaSite::re_nba`].
    pub re_nba: bool,
}

/// Control slots and sites of one process kernel.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProcessRefs {
    pub frame: Option<celox_design::ProcessFrame<SignalSlot>>,
    pub kind: celox_design::ProcessKind,
    /// The status slot naming the program instance of a program kernel
    /// ([`celox_design::ProcessSlots::program`]), which runs in the reactive
    /// region set.
    pub program: Option<SignalSlot>,
    /// See [`celox_design::ProcessSlots::assertion`].
    pub assertion: bool,
    pub resume: SignalSlot,
    /// A converted edge procedure starts by registering its event control
    /// before scheduled time-zero inputs are applied.
    pub starts_with_event_wait: bool,
    pub status: SignalSlot,
    pub delay: SignalSlot,
    /// See [`celox_design::ProcessSlots::call_top`].
    pub call_top: Option<SignalSlot>,
    /// See [`celox_design::ProcessSlots::deadline`].
    pub deadline: Option<SignalSlot>,
    /// Wait sites by local index: their terms.
    pub wait_sites: Vec<Vec<TermRefs>>,
    /// Nonblocking sites by local index.
    pub nba_sites: Vec<NbaSiteRefs>,
    pub host_requests: Vec<celox_design::HostRequestSite<SignalSlot>>,
}

impl ProcessRefs {
    /// The bytes this description holds, its vectors' capacities included.
    pub fn bytes(&self) -> usize {
        use std::mem::size_of;
        size_of::<Self>()
            + self.wait_sites.capacity() * size_of::<Vec<TermRefs>>()
            + self
                .wait_sites
                .iter()
                .map(|site| site.capacity() * size_of::<TermRefs>())
                .sum::<usize>()
            + self.nba_sites.capacity() * size_of::<NbaSiteRefs>()
            + self.host_requests.capacity() * size_of::<celox_design::HostRequestSite<SignalSlot>>()
            + self
                .host_requests
                .iter()
                .map(|site| {
                    (site.args.capacity() + site.results.capacity())
                        * size_of::<celox_design::HostRequestValue<SignalSlot>>()
                        + site.strings.capacity() * size_of::<String>()
                        + site.strings.iter().map(String::capacity).sum::<usize>()
                })
                .sum::<usize>()
            + self.frame.as_ref().map_or(0, |frame| {
                (frame.private.capacity() + frame.locals.capacity()) * size_of::<SignalSlot>()
                    + frame.event_probes.capacity()
                        * size_of::<celox_design::ProcessEventProbe<SignalSlot>>()
                    + frame
                        .event_probes
                        .iter()
                        .map(|probe| {
                            (probe.inputs.capacity() + probe.scratch.capacity())
                                * size_of::<SignalSlot>()
                        })
                        .sum::<usize>()
            })
    }

    /// A process without wait or nonblocking sites.
    pub fn new(status: SignalSlot, delay: SignalSlot) -> Self {
        Self {
            frame: None,
            kind: celox_design::ProcessKind::Regular,
            program: None,
            assertion: false,
            resume: status,
            starts_with_event_wait: false,
            status,
            delay,
            call_top: None,
            deadline: None,
            wait_sites: Vec::new(),
            nba_sites: Vec::new(),
            host_requests: Vec::new(),
        }
    }
}

/// A counted signal and the canonical event domains its counters trigger.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CountedDomainRefs {
    pub refs: CountedRefs,
    /// Event ids and the counter that triggers each.
    pub domains: Vec<(usize, CounterKind)>,
}

/// The state of a contiguous signal: the bytes of its
/// value plane followed, for a four-state signal in a four-state layout, by
/// those of its mask plane. `None` for noncontiguous array storage.
pub fn planes<B: SimBackend>(backend: &B, signal: SignalSlot) -> Option<&[u8]> {
    StateView::new(backend).planes(signal)
}

/// The state image of a backend, read without going through the backend
/// for every signal.
pub struct StateView<'a> {
    memory: &'a [u8],
    four_state: bool,
}

impl<'a> StateView<'a> {
    pub fn new<B: SimBackend>(backend: &'a B) -> Self {
        let (ptr, size) = backend.memory_as_ptr();
        Self {
            // Safety: the backend exposes `size` readable bytes at `ptr` for
            // as long as it is borrowed.
            memory: unsafe { std::slice::from_raw_parts(ptr, size) },
            four_state: backend.layout().four_state,
        }
    }

    /// Whether the least significant bit of a plain `gate` is a known 1.
    pub fn gate_holds(&self, gate: SignalSlot) -> Option<bool> {
        let image = self.planes(gate)?;
        let bytes = gate.width.div_ceil(8).max(1);
        Some(image[0] & 1 == 1 && image.get(bytes).is_none_or(|unknown| unknown & 1 == 0))
    }

    /// The extent of each plane and the offset of the optional mask.
    /// A view of part of an array has the original plane stride, even if
    /// the view itself contains only a few elements.
    pub(crate) fn storage_planes(&self, signal: SignalSlot) -> (usize, Option<usize>) {
        let (extent, stride) = match signal.array_layout {
            Some(array) => (array.element_extent(), array.plane_size),
            None => {
                let bytes = signal.width.div_ceil(8);
                (bytes, bytes)
            }
        };
        let mask = (self.four_state && signal.is_4state).then(|| signal.offset + stride);
        (extent, mask)
    }

    /// Return up to one complete storage word from a previously bound
    /// byte offset. Signal values need not start on word boundaries.
    #[inline]
    pub(crate) fn word_at(&self, offset: usize) -> Option<u64> {
        self.memory
            .get(offset..)?
            .first_chunk()
            .copied()
            .map(u64::from_le_bytes)
    }

    #[inline]
    pub(crate) fn bytes_at(&self, offset: usize, len: usize) -> &[u8] {
        &self.memory[offset..offset + len]
    }

    /// Complete storage words for change detection. The wait index
    /// checks terms touching a partial final word on every scan.
    #[inline]
    pub(crate) fn storage_words(&self) -> &[[u8; 8]] {
        self.memory.as_chunks().0
    }

    /// Read scalar value and mask bits at a resolved event offset. For a
    /// two-state source the selector is zero, so both reads use the value byte.
    #[inline]
    pub(crate) fn scalar_level(&self, offset: usize, mask: u8) -> u8 {
        let unknown = self.memory[offset + usize::from(mask)] & mask;
        (self.memory[offset] & 1) | (unknown * celox_design::edges::LEVEL_UNKNOWN)
    }

    /// Read four-state scalars from a range verified during schedule
    /// resolution. Both bytes may contain nonzero padding.
    #[inline]
    pub(crate) fn event_levels(
        &self,
        bytes: std::ops::Range<usize>,
    ) -> impl ExactSizeIterator<Item = u8> + '_ {
        self.memory[bytes]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|&[value, mask]| (value & 1) | ((mask & 1) * celox_design::edges::LEVEL_UNKNOWN))
    }

    /// The value of a 32-bit two-state counter.
    pub fn counter(&self, counter: SignalSlot) -> u32 {
        self.counter_at(counter.offset)
    }

    #[inline]
    pub(crate) fn counter_at(&self, offset: usize) -> u32 {
        let bytes = &self.memory[offset..offset + 4];
        u32::from_le_bytes(bytes.try_into().expect("four bytes"))
    }

    /// Read the low bits of both planes from a contiguous narrow object.
    /// A two-state source contributes a zero mask.
    #[inline]
    pub(crate) fn plane_words(&self, signal: SignalSlot) -> Option<(u64, u64)> {
        if !(1..=64).contains(&signal.width) {
            return None;
        }
        let image = self.planes(signal)?;
        let (data, mask) = image.split_at(signal.width.div_ceil(8));
        let word = |bytes: &[u8]| {
            let mut raw = [0; 8];
            raw[..bytes.len()].copy_from_slice(bytes);
            u64::from_le_bytes(raw) & (u64::MAX >> (64 - signal.width))
        };
        Some((word(data), word(mask)))
    }

    /// The physical bytes for a signal transfer between two backends in
    /// the same state mode. A packed value and an array of whole bytes
    /// can share a representation. Padded elements require matching slots.
    /// A partial array can retain its parent's mask stride, in which case
    /// the gap between planes belongs to other elements and cannot move.
    pub fn transfer_image(&self, src: SignalSlot, dst: SignalSlot) -> Option<&'a [u8]> {
        if src.width != dst.width || (self.four_state && src.is_4state != dst.is_4state) {
            return None;
        }
        let mask = self.four_state && src.is_4state;
        let storage = |signal: SignalSlot| {
            let Some(array) = signal.array_layout else {
                return Some((signal.width.div_ceil(8), None));
            };
            let extent = array.element_extent();
            if (mask && extent != array.plane_size)
                || array.element_count.checked_mul(array.element_width)? != signal.width
            {
                return None;
            }
            Some((extent, (!array.contiguous()).then_some(array)))
        };
        let shape = storage(src)?;
        if shape != storage(dst)? {
            return None;
        }
        let len = if mask {
            shape.0.checked_mul(2)?
        } else {
            shape.0
        };
        self.memory.get(src.offset..src.offset.checked_add(len)?)
    }

    /// See [`planes`].
    pub fn planes(&self, signal: SignalSlot) -> Option<&'a [u8]> {
        let bytes = signal.width.div_ceil(8);
        let has_mask = self.four_state && signal.is_4state;
        if let Some(array) = signal.array_layout
            && (!array.contiguous()
                || array.element_extent() != bytes
                || (has_mask && array.plane_size != bytes))
        {
            return None;
        }
        let len = if has_mask { 2 * bytes } else { bytes };
        Some(&self.memory[signal.offset..signal.offset + len])
    }
}

#[inline]
fn top_mask(width: usize) -> u8 {
    0xff >> ((8 - width % 8) % 8)
}

/// Whether two plane images of a `width`-bit signal hold the same state.
#[inline]
pub fn planes_equal(left: &[u8], right: &[u8], width: usize) -> bool {
    let bytes = width.div_ceil(8).max(1);
    let top = top_mask(width);
    if left.len() != right.len() {
        return false;
    }
    if width.is_multiple_of(8) {
        return left == right;
    }
    if left.len() >= 8 && left == right {
        return true;
    }
    // Images are a few bytes: compare them in place.
    let mut position = 0;
    for (left, right) in left.iter().zip(right) {
        let mask = if position == bytes - 1 { top } else { 0xff };
        if (left ^ right) & mask != 0 {
            return false;
        }
        position = if position == bytes - 1 {
            0
        } else {
            position + 1
        };
    }
    true
}

/// Copy a plane image, clearing the bits above `width`.
#[inline]
pub fn copy_planes(target: &mut Vec<u8>, source: &[u8], width: usize) {
    let bytes = width.div_ceil(8).max(1);
    let top = top_mask(width);
    if target.len() != source.len() {
        target.clear();
        target.resize(source.len(), 0);
    }
    let mut position = 0;
    for (target, source) in target.iter_mut().zip(source) {
        *target = if position == bytes - 1 {
            source & top
        } else {
            *source
        };
        position = if position == bytes - 1 {
            0
        } else {
            position + 1
        };
    }
}

/// The plane image of `value` for a `width`-bit signal whose image is
/// `len` bytes long.
pub fn encode_planes(value: &Value, width: usize, len: usize) -> Vec<u8> {
    let bytes = width.div_ceil(8).max(1);
    let plane = |number: &BigUint| {
        let mut data = number.to_bytes_le();
        data.resize(bytes, 0);
        data
    };
    let mut image = plane(&value.0);
    if len > bytes {
        image.extend(plane(&value.1));
    }
    let mut masked = Vec::with_capacity(len);
    copy_planes(&mut masked, &image, width);
    masked
}

/// Whether the change from plane image `old` to `new` of a `width`-bit
/// signal is an occurrence of `kind` (Table 9-2 on the least significant
/// bit).
#[inline(always)]
pub fn planes_occur(kind: CounterKind, old: &[u8], new: &[u8], width: usize) -> bool {
    if kind == CounterKind::Changes {
        return !planes_equal(old, new, width);
    }
    let bytes = width.div_ceil(8).max(1);
    let lsb = |image: &[u8]| {
        (
            image[0] & 1 != 0,
            image.get(bytes).is_some_and(|mask| mask & 1 != 0),
        )
    };
    edge(kind, lsb(old), lsb(new))
}

/// A named trigger and the design-region writes that precede it at its due time.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct NbaEvent {
    pub handle: u32,
    pub preceding: Vec<NbaUpdate>,
}

/// Mutable process scheduling state beyond the delay queue: who waits for
/// what, the inactive and post-NBA queues, and the queued nonblocking
/// assignments. All of it is empty in a design without process kernels.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ProcessState {
    pub activations: Vec<crate::simulation::Activation>,
    /// The call stack below [`celox_design::ProcessSlots::call_top`] of
    /// each activation suspended inside a call, by activation, kept while
    /// other code runs on the one stack.
    #[serde(default)]
    pub call_stacks: std::collections::BTreeMap<usize, crate::simulation::SavedCalls>,
    pub cells: Vec<Value>,
    /// Processes suspended at a wait.
    pub waiters: Waiters,
    /// Processes ready to run in the active region of the current time.
    pub ready: std::collections::BTreeSet<usize>,
    /// Runnable continuations placed after other work of their current region.
    #[serde(default)]
    pub deferred_ready: std::collections::BTreeSet<usize>,
    /// Independent event-controlled assignments, in issue order (4.6, 10.4.2).
    #[serde(default)]
    pub nba_observers: Vec<usize>,
    /// Processes that resume in the inactive region (`#0`).
    pub inactive: std::collections::BTreeSet<usize>,
    /// Queued nonblocking assignments, in issue order.
    pub nba_queue: Vec<NbaUpdate>,
    /// Future NBA and Re-NBA updates, in issue order at each time.
    #[serde(default)]
    pub delayed_nba: std::collections::BTreeMap<u64, Vec<(bool, NbaUpdate)>>,
    /// Program processes ready to run in the Reactive region of the current
    /// time (IEEE 1800-2023 4.4.2.6).
    pub reactive: std::collections::BTreeSet<usize>,
    /// Assertion predicates waiting for Active/NBA quiescence.
    #[serde(default)]
    pub observed: std::collections::BTreeSet<usize>,
    /// Program processes that resume in the Re-Inactive region (`#0`,
    /// 4.4.2.7).
    pub re_inactive: std::collections::BTreeSet<usize>,
    /// Nonblocking assignments of program processes for the Re-NBA region
    /// (4.4.2.8), in issue order.
    pub re_nba_queue: Vec<NbaUpdate>,
    /// Counter values each counted domain last triggered on, by counted
    /// signal index and kind.
    pub domain_counters: Vec<[u32; 3]>,
    /// The named events that were triggered or waited for, by handle (IEEE
    /// 1800-2023 15.5).
    #[serde(default)]
    pub events: std::collections::BTreeMap<u32, NamedEvent>,
    /// Events `->>` triggers in the nonblocking assignment region of the
    /// current time (15.5.1), in issue order.
    #[serde(default)]
    pub nba_events: Vec<NbaEvent>,
    /// Delivered prefix of the current batch while an event-controlled
    /// assignment re-arms between named triggers in the same NBA region.
    #[serde(default)]
    pub delivered_nba_events: usize,
    /// Named events due in a future NBA region, in issue order at each time.
    #[serde(default)]
    pub delayed_events: std::collections::BTreeMap<u64, Vec<NbaEvent>>,
    /// Issue order for one-shot triggers waiting on named events.
    #[serde(default)]
    pub next_trigger_id: u64,
    /// Updates counting occurrences of named events, by issue order (9.4.5).
    #[serde(default)]
    pub armed_triggers: std::collections::BTreeMap<u64, ArmedEventTrigger>,
    /// The time [`Self::events`] was last cleared of expired events.
    #[serde(default)]
    pub event_time: u64,
    /// The semaphores, by handle (IEEE 1800-2023 15.3).
    #[serde(default)]
    pub semaphores: std::collections::BTreeMap<u32, Semaphore>,
    /// The number of semaphores at which the next new one first forgets
    /// those the heap collected.
    #[serde(default)]
    pub semaphore_limit: usize,
    /// The mailboxes, by the handle of the heap object holding their
    /// messages (IEEE 1800-2023 15.4).
    #[serde(default)]
    pub mailboxes: std::collections::BTreeMap<u32, Mailbox>,
    /// The number of mailboxes at which the next new one first forgets
    /// those the heap collected.
    #[serde(default)]
    pub mailbox_limit: usize,
    /// The activations that `process::self()` named, by the handle of the
    /// heap object it returned for each (IEEE 1800-2023 9.7).
    #[serde(default)]
    pub process_handles: std::collections::BTreeMap<u32, usize>,
    /// The heap collection (see `celox_heap::Heap::collections`) after
    /// which the next new process handle first forgets those the heap
    /// collected.
    #[serde(default)]
    pub process_handle_collection: u64,
}

/// A mailbox: its bound and the processes waiting for it (IEEE 1800-2023
/// 15.4). Its messages are a queue in the heap, held by the mailbox's heap
/// object so that the collector keeps the handles in them alive; so are the
/// messages of [`Mailbox::handed`] and [`Mailbox::putters`]. A waiting entry
/// is stale once the process no longer waits for this mailbox in
/// [`crate::simulation::ProcessControl::mailbox`].
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Mailbox {
    /// The most messages it holds, or 0 if it is unbounded (15.4.1).
    pub bound: u32,
    /// The heap container parameter of its message queue.
    pub layout: u64,
    /// Processes in `get`, in arrival order (15.4.5).
    pub getters: std::collections::VecDeque<usize>,
    /// Processes in `peek`.
    pub peekers: Vec<usize>,
    /// Processes in `put` on a full mailbox, in arrival order (15.4.3), with
    /// their messages in the same order in the heap.
    pub putters: std::collections::VecDeque<usize>,
    /// Woken processes in `get` or `peek` whose messages wait in the heap, in
    /// the same order, for them to collect.
    #[serde(default)]
    pub handed: Vec<usize>,
    /// Woken processes in `put` whose messages entered the mailbox.
    #[serde(default)]
    pub delivered: Vec<usize>,
}

/// The entry of [`Mailbox::handed`] or [`Mailbox::putters`] of a process
/// that ended, whose message the next operation on the mailbox drops.
pub(crate) const ENDED: usize = usize::MAX;

impl Mailbox {
    /// Forget process `process`, which ended or waits anew.
    pub(crate) fn forget(&mut self, process: usize) {
        self.getters.retain(|&waiter| waiter != process);
        self.peekers.retain(|&waiter| waiter != process);
        self.delivered.retain(|&waiter| waiter != process);
        for waiter in self.putters.iter_mut().chain(self.handed.iter_mut()) {
            if *waiter == process {
                *waiter = ENDED;
            }
        }
    }

    /// Whether no process waits for it or has something to collect.
    pub(crate) fn is_idle(&self) -> bool {
        self.getters.is_empty()
            && self.peekers.is_empty()
            && self.putters.is_empty()
            && self.handed.is_empty()
            && self.delivered.is_empty()
    }
}

/// A semaphore: its keys and the processes waiting for them (IEEE 1800-2023
/// 15.3).
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Semaphore {
    /// The available keys; the initial count may be negative (15.3.1).
    pub keys: i64,
    /// The blocked `get` calls as (process, keys), in arrival order (15.3.3).
    /// An entry is stale once the process no longer waits for this semaphore
    /// in [`crate::simulation::ProcessControl::semaphore`].
    pub queue: std::collections::VecDeque<(usize, u32)>,
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ArmedEventTrigger {
    pub target: u32,
    pub sources: Vec<u32>,
    pub remaining: BigUint,
}

/// The synchronization object of a named event (IEEE 1800-2023 15.5).
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct NamedEvent {
    /// The time of its last trigger, which `triggered` compares with the
    /// current time (15.5.3).
    pub triggered: Option<u64>,
    /// The processes blocked on it. An entry is stale once the process no
    /// longer lists the event in [`crate::simulation::ProcessControl::events`].
    pub waiters: Vec<usize>,
    /// One-shot NBA triggers armed by `->> @this_event target` (15.5.1).
    #[serde(default)]
    pub nba_triggers: std::collections::BTreeSet<u64>,
}

pub(crate) fn kind_index(kind: CounterKind) -> usize {
    match kind {
        CounterKind::Changes => 0,
        CounterKind::Rises => 1,
        CounterKind::Falls => 2,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn observed_word_edges_and_changes_match_two_integer_planes() {
        for high in [1, 7, 31, 63] {
            let planes = |v: u64| {
                (
                    v & 1 | (v >> 2 & 1) << high,
                    v >> 1 & 1 | (v >> 3 & 1) << high,
                )
            };
            let value = |(a, m): (u64, u64)| (a.into(), m.into());
            for old in (0..16).map(planes) {
                for new in (0..16).map(planes) {
                    for kind in CounterKind::ALL {
                        assert_eq!(
                            word_occurs(kind, old, new),
                            occurs(kind, &value(old), &value(new)),
                            "{kind:?} {old:?} -> {new:?}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn packed_event_levels_match_scalar_reads_with_padding() {
        let memory: Vec<u8> = (0..131)
            .map(|i| 0xfe | if i % 2 == 1 { (i / 2) & 1 } else { (i / 4) & 1 })
            .collect();
        let view = StateView {
            memory: &memory,
            four_state: true,
        };
        assert!(
            view.event_levels(1..131).eq((1..131)
                .step_by(2)
                .map(|offset| view.scalar_level(offset, 1)))
        );
    }

    #[test]
    fn scalar_words_preserve_unknowns_and_discard_padding() {
        for width in 1usize..=64 {
            let bytes = width.div_ceil(8);
            let mut memory = vec![0x55; 1 + bytes * 2];
            memory[1 + bytes..].fill(0xaa);
            let signal = SignalSlot {
                offset: 1,
                width,
                is_4state: true,
                array_layout: None,
            };
            let mut state = StateView {
                memory: &memory,
                four_state: true,
            };
            let bits = u64::MAX >> (64 - width);
            let data = 0x5555_5555_5555_5555 & bits;
            let mask = 0xaaaa_aaaa_aaaa_aaaa & bits;
            assert_eq!(state.plane_words(signal), Some((data, mask)));
            assert_eq!(
                state.plane_words(SignalSlot {
                    is_4state: false,
                    ..signal
                }),
                Some((data, 0))
            );
            state.four_state = false;
            assert_eq!(state.plane_words(signal), Some((data, 0)));
        }
    }

    #[test]
    fn transfer_images_require_compatible_physical_storage() {
        let memory: Vec<u8> = (0..64).collect();
        let source = StateView {
            memory: &memory,
            four_state: true,
        };
        let packed = SignalSlot {
            offset: 1,
            width: 24,
            is_4state: true,
            array_layout: None,
        };
        let array = crate::SignalArrayLayout {
            element_width: 8,
            element_count: 3,
            element_stride: 1,
            plane_size: 3,
        };
        let bytes = SignalSlot {
            offset: 8,
            array_layout: Some(array),
            ..packed
        };
        assert_eq!(source.transfer_image(packed, bytes), Some(&memory[1..7]));
        assert_eq!(source.transfer_image(bytes, packed), Some(&memory[8..14]));
        let padded = SignalSlot {
            array_layout: Some(crate::SignalArrayLayout {
                element_width: 3,
                element_count: 8,
                plane_size: 8,
                ..array
            }),
            ..bytes
        };
        assert_eq!(
            source.transfer_image(
                padded,
                SignalSlot {
                    offset: 0,
                    ..padded
                }
            ),
            Some(&memory[8..24])
        );
        assert!(source.transfer_image(padded, bytes).is_none());
        assert!(source.transfer_image(bytes, padded).is_none());
        let partial = SignalSlot {
            array_layout: Some(crate::SignalArrayLayout {
                plane_size: 12,
                ..array
            }),
            ..bytes
        };
        assert!(source.transfer_image(partial, partial).is_none());
        assert!(
            source
                .transfer_image(
                    bytes,
                    SignalSlot {
                        is_4state: false,
                        ..bytes
                    }
                )
                .is_none()
        );
    }

    #[test]
    fn strided_subarray_scan_uses_the_original_mask_stride() {
        let signal = SignalSlot {
            offset: 16,
            width: 15,
            is_4state: true,
            array_layout: Some(crate::SignalArrayLayout {
                element_width: 3,
                element_stride: 1,
                element_count: 5,
                plane_size: 64,
            }),
        };
        let mut state = StateView {
            memory: &[0; 128],
            four_state: true,
        };
        assert_eq!(state.storage_planes(signal), (5, Some(80)));
        assert_eq!(state.plane_words(signal), None);
        state.four_state = false;
        assert_eq!(state.storage_planes(signal), (5, None));
    }

    #[test]
    fn plane_images_ignore_bits_above_the_width() {
        // A 4-bit four-state signal: value 0b0101 and mask 0b0010, with
        // garbage above bit 3 in both planes.
        let memory = [0b1111_0101, 0b1010_0010];
        let mut image = Vec::new();
        copy_planes(&mut image, &memory, 4);
        assert_eq!(image, [0b0101, 0b0010]);
        assert!(planes_equal(&image, &memory, 4));
        assert_eq!(
            encode_planes(&(BigUint::from(5u8), BigUint::from(2u8)), 4, 2),
            image
        );
        assert!(!planes_equal(&image, &[0b0101, 0b0011], 4));
        // 0 with an unknown bit 1 -> 1: no edge on the least significant bit,
        // but a change.
        assert!(!planes_occur(CounterKind::Rises, &image, &[0b0101, 0], 4));
        assert!(planes_occur(CounterKind::Changes, &image, &[0b0101, 0], 4));
        assert!(planes_occur(
            CounterKind::Falls,
            &image,
            &[0b0100, 0b0010],
            4
        ));
    }

    fn v(value: u8, mask: u8) -> Value {
        (BigUint::from(value), BigUint::from(mask))
    }

    #[test]
    fn edges_follow_table_9_2() {
        // (old, new, posedge, negedge); 2 = x, 3 = z share the mask bit.
        let x = v(0, 1);
        let z = v(1, 1);
        let zero = v(0, 0);
        let one = v(1, 0);
        for (old, new, rise, fall) in [
            (&zero, &one, true, false),
            (&zero, &x, true, false),
            (&zero, &z, true, false),
            (&x, &one, true, false),
            (&z, &one, true, false),
            (&one, &zero, false, true),
            (&one, &x, false, true),
            (&one, &z, false, true),
            (&x, &zero, false, true),
            (&z, &zero, false, true),
            (&x, &z, false, false),
            (&one, &one, false, false),
        ] {
            assert_eq!(
                occurs(CounterKind::Rises, old, new),
                rise,
                "{old:?} -> {new:?}"
            );
            assert_eq!(
                occurs(CounterKind::Falls, old, new),
                fall,
                "{old:?} -> {new:?}"
            );
        }
        assert!(occurs(CounterKind::Changes, &x, &z));
        assert!(!occurs(CounterKind::Changes, &x, &x));
    }

    #[test]
    fn nba_updates_merge_their_range() {
        let target = SignalSlot {
            offset: 0,
            width: 8,
            is_4state: true,
            array_layout: None,
        };
        let update = NbaUpdate {
            target,
            lsb: 2,
            width: 3,
            value: v(0b101, 0b010),
            string_index: None,
            drive: false,
            at_event: Default::default(),
        };
        assert_eq!(
            update.merge_into(&v(0xff, 0x00)),
            v(0b1111_0111, 0b0000_1000)
        );
    }
}
