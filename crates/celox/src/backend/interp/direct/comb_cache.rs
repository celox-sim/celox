//! Track changes once per storage word, then visit affected statements in
//! program order. Bound writes narrow each pass to the words whose values
//! could have changed. Unknown writers reconcile the full snapshot.
use super::*;
use celox_frontend_core::direct::{Function, FunctionStep, Invocation, LoopTest};

mod activity;
mod clock;
#[cfg(target_endian = "little")]
mod lanes;
pub(super) use clock::GROUP;
#[cfg(all(hotspot_jit, target_arch = "x86_64"))]
mod schedule;
use activity::{Activity, Readers};
#[cfg(all(hotspot_jit, target_arch = "x86_64"))]
pub(super) use schedule::Batch as DriverBatch;

struct Writes {
    readers: Readers,
    slots: Vec<usize>,
}

enum Writer {
    Process(usize),
    Sample(usize),
    Publish(usize),
}

struct ClockWrites {
    active: Writes,
    deferred: Writes,
    groups: Vec<Writes>,
}

// Follow Eval::statement. A blocking assignment is visible at the
// sampling boundary, even when nested in the guard of a deferred write.
// Only classify a body when every expression and destination is known.
fn clock_statement(
    s: &Stmt,
    active: &mut Vec<usize>,
    deferred: &mut impl FnMut(usize, &Stmt),
    indices: bool,
) -> Option<()> {
    clock_effects(s, active, deferred, &mut Scan::Pure { indices })
}

// Calls run while the NBA is sampled. Their actuals, locals and global
// stores can wake waiters immediately. Only the enclosing destination
// waits for publication. Group skipping still requires a pure body.
fn clock_writes(
    body: &[Stmt],
    functions: &HashMap<usize, Function>,
) -> Option<(Vec<usize>, Vec<usize>)> {
    let mut active = Vec::new();
    let mut deferred = Vec::new();
    let mut implicit = Vec::new();
    let mut scan = Scan::Kernel {
        functions: Some(functions),
        implicit: &mut implicit,
    };
    for stmt in body {
        clock_effects(stmt, &mut active, &mut |i, _| deferred.push(i), &mut scan)?;
    }
    active.extend(implicit);
    Some((active, deferred))
}

fn clock_effects(
    s: &Stmt,
    active: &mut Vec<usize>,
    deferred: &mut impl FnMut(usize, &Stmt),
    scan: &mut Scan<'_>,
) -> Option<()> {
    match s {
        Stmt::Blocking(inner) | Stmt::Active(inner) => {
            scan.statement(inner, &mut |i, _| active.push(i))?
        }
        Stmt::Block(parts) => {
            for part in parts {
                clock_effects(part, active, deferred, scan)?;
            }
        }
        Stmt::If(cond, yes, no) if scan.expression(cond) => {
            for part in yes.iter().chain(no) {
                clock_effects(part, active, deferred, scan)?;
            }
        }
        _ => scan.statement(s, deferred)?,
    }
    Some(())
}

#[derive(Default)]
pub(in crate::backend::interp) struct Cache {
    waits: Activity,
    recent_writes: Vec<WriteRange>,
    #[cfg(all(hotspot_jit, target_arch = "x86_64"))]
    native: schedule::NativePass,
    clocks: Vec<Option<clock::Clock>>,
    #[cfg(all(hotspot_jit, target_arch = "x86_64"))]
    sample_slots: Vec<std::ops::Range<usize>>,
    ports: Vec<clock::port::Port>,
    pending: Vec<u64>,
    dirty: Vec<usize>,
    rescan: bool,
    pub(in crate::backend::interp) untracked: bool,
    processes: Vec<Option<Writes>>,
    domains: Vec<Option<ClockWrites>>,
    bindings: Vec<Binding>,
    #[cfg(target_endian = "little")]
    pub(super) assignments: scalar::Assignments,

    entries: Vec<Option<Entry>>,
    outputs: Vec<usize>,
    words: Vec<Word>,
    previous: Vec<u64>,
    runs: Vec<std::ops::Range<usize>>,
    listeners: Vec<Listener>,
    indexed_feedback: Vec<Option<FeedbackOutputs>>,
    memory_reads: HashMap<usize, MemoryRead>,
}

// Reuse the same slot for a wire and a bound single-word
// assignment. Sparse designs only need one binding per driver.
enum Binding {
    Other,
    Wire(WireCopy),
    #[cfg(target_endian = "little")]
    Lane(lanes::Lane),
}

// Repeated port wiring is common in flattened designs. Preserve
// statement order and separate storage for the host and checkpoints.
struct WireCopy {
    counters: Option<Box<celox_runtime::timing::CountedRefs>>,
    read: WireRead,
    target: usize,
    // One snapshot word covers most scalar stores, including their mask.
    output: Option<std::num::NonZeroUsize>,
}

#[derive(Clone, Copy)]
struct WireRead {
    source: usize,
    // Byte distance to the unknown plane. Zero for two-state storage.
    plane: usize,
    shift: u8,
    width: u8,
}

impl WireRead {
    #[inline]
    fn load(self, image: &mut [u64]) -> (u64, u64) {
        if self.width == 1 {
            let bytes = memory_bytes(image);
            let bit = |byte: usize| u64::from(bytes[byte] >> self.shift & 1);
            return (
                bit(self.source),
                if self.plane == 0 {
                    0
                } else {
                    bit(self.source + self.plane)
                },
            );
        }
        let read = |byte| {
            read_lane_plane(
                image,
                byte,
                usize::from(self.shift),
                usize::from(self.width),
            )
        };
        (
            read(self.source),
            if self.plane == 0 {
                0
            } else {
                read(self.source + self.plane)
            },
        )
    }
}

impl WireCopy {
    fn bind(
        stmt: &Stmt,
        signals: &[SignalSlot],
        observer: &Observer,
        four_state: bool,
    ) -> Option<Self> {
        let Stmt::Assign(i, expr) = stmt else {
            return None;
        };
        let (base, bit) = match &expr.op {
            Op::Select(base, bit) => (base.as_ref(), *bit),
            Op::Read(_) => (expr, 0),
            _ => return None,
        };
        let Op::Read(j) = base.op else { return None };
        let source = signals[j];
        let target = signals[*i];
        if expr.width != target.width
            || base.width != source.width
            || target.array_layout.is_some()
            || four_state && source.is_4state != target.is_4state
            || observer.needs_service(*i)
            || expr.width != 1 && observer.observed(*i)
        {
            return None;
        }
        let (lane, offset, plane) = locate_lane(source, bit, expr.width)?;
        Some(Self {
            counters: observer.counters(*i).map(Box::new),
            read: WireRead {
                source: lane.offset + offset / 8,
                shift: (offset % 8) as u8,
                width: expr.width as u8,
                plane: if four_state && target.is_4state {
                    plane
                } else {
                    0
                },
            },
            target: target.offset,
            output: None,
        })
    }
}

// Physical bits within one storage plane. For selections spanning
// unpacked elements the interval may include padding between elements.
fn selected_bits(s: SignalSlot, selection: Option<(usize, usize)>) -> Option<std::ops::Range<u64>> {
    let (lsb, width) = selection?;
    let end = lsb.checked_add(width)?;
    if width == 0 || end > s.width {
        return None;
    }
    let Some(layout) = s.array_layout else {
        return Some(lsb as u64..end as u64);
    };
    let physical = |bit: usize| {
        (bit / layout.element_width * layout.element_stride) as u64 * 8
            + (bit % layout.element_width) as u64
    };
    (end.div_ceil(layout.element_width) <= layout.element_count)
        .then(|| physical(lsb)..physical(end - 1) + 1)
}

// Memory words are native endian, but bit zero of each signal lives in
// its lowest addressed byte. A change in a neighbouring bit must not
// schedule every one-bit consumer of a wide bus.
fn subscription_mask(word: usize, bits: &std::ops::Range<u64>) -> u64 {
    let word = word as u64;
    let skip = bits.start.saturating_sub(word * 64);
    let take = (bits.end - word * 64).min(64);
    ((u64::MAX << skip) & (u64::MAX >> (64 - take))).to_le()
}

// A static part-select only reads its own bits. A wide packed bus
// may otherwise exhaust the budget or wake all its consumers.
fn subscribe_words(
    signal: SignalSlot,
    four_state: bool,
    selection: Option<(usize, usize)>,
    mut remaining: usize,
    mut visit: impl FnMut(usize, u64),
) -> bool {
    let plane = signal
        .array_layout
        .map_or_else(|| get_byte_size(signal.width), |array| array.plane_size);
    let has_mask = usize::from(four_state && signal.is_4state);
    let (bits, last_plane) = if let Some(range) = selected_bits(signal, selection) {
        (range, has_mask)
    } else {
        (0..(plane * (1 + has_mask)) as u64 * 8, 0)
    };
    for part in 0..=last_plane {
        // A byte address fits in usize, its bit address may need
        // three additional bits on 32-bit hosts.
        let base = (signal.offset + part * plane) as u64 * 8;
        let range = base + bits.start..base + bits.end;
        let words = (range.start / 64) as usize..range.end.div_ceil(64) as usize;
        if words.len() > remaining {
            return false;
        }
        remaining -= words.len();
        for word in words {
            visit(word, subscription_mask(word, &range));
        }
    }
    true
}

type ReadRange = (usize, Option<(usize, usize)>);

// De-duplicate before charging the subscription budget. A permutation
// can read thousands of adjacent one-bit slices of the same bus. Count
// their union once in each plane, retaining holes between disjoint runs.
// Vec::dedup_by passes the later element first.
fn merge_ranges(next: &mut ReadRange, prev: &mut ReadRange) -> bool {
    if prev.0 != next.0 {
        return false;
    }
    match (&mut prev.1, next.1) {
        (None, _) => true,
        (Some((start, len)), Some((bit, width))) if bit <= start.saturating_add(*len) => {
            *len = (*len).max((bit - *start).saturating_add(width));
            true
        }
        _ => false,
    }
}

// Keep the range of a constant selection through guards, partial
// writes and parallel assignments, in both combinational and clocked
// logic. A dynamic selection subscribes to the source and its index.
fn inputs(stmt: &Stmt, visit: &mut dyn FnMut(Input, Option<(usize, usize)>)) {
    match stmt {
        Stmt::Assign(_, e) => e.input_ranges(visit),
        Stmt::Store(_, pos, _, e) => {
            pos.input_ranges(visit);
            e.input_ranges(visit);
        }
        Stmt::If(cond, yes, no) => {
            cond.input_ranges(visit);
            for s in yes.iter().chain(no) {
                inputs(s, visit);
            }
        }
        Stmt::Block(body) | Stmt::Parallel(body) => {
            for s in body {
                inputs(s, visit);
            }
        }
        _ => stmt.accesses(&mut |input| visit(input, None), &mut |_| {}),
    }
}

// A repeated write to a watched signal can produce a pulse even if the
// final value stays unchanged. With disjoint constant slices each bit
// is written at most once, even in a sequential block. This only proves
// when a visit can be skipped. Keep the original RHS and store order.
fn disjoint_scatter(stmt: &Stmt) -> bool {
    let (Stmt::Parallel(parts) | Stmt::Block(parts)) = stmt else {
        return false;
    };
    let Some(Stmt::Store(target, ..)) = parts.first() else {
        return false;
    };
    scatter_ranges(parts, *target).is_some()
}

fn fixed_start(pos: &Expr) -> Option<usize> {
    let Op::Const(value, mask) = &pos.op else {
        return None;
    };
    if !mask.is_zero() || pos.width == 0 || pos.signed && value.bit(pos.width as u64 - 1) {
        return None;
    }
    value.to_usize()
}

// Return disjoint lanes in bit order, retaining the source order index.
fn scatter_ranges(parts: &[Stmt], target: usize) -> Option<Vec<(usize, usize, usize)>> {
    let mut ranges = Vec::with_capacity(parts.len());
    for (index, part) in parts.iter().enumerate() {
        let Stmt::Store(id, pos, width, _) = part else {
            return None;
        };
        if *id != target {
            return None;
        }
        let start = fixed_start(pos)?;
        ranges.push((start, start.checked_add(*width)?, index));
    }
    ranges.sort_unstable();
    ranges
        .windows(2)
        .all(|w| w[0].1 <= w[1].0)
        .then_some(ranges)
}

// Publish a complete set of disjoint slices with one store. Parallel
// assignments already sample every RHS before any write. For sequential
// stores also prove that no RHS can read a previously written slice.
pub(super) fn pack(
    stmt: &mut Stmt,
    signals: &[SignalSlot],
    observed: impl FnOnce(usize) -> bool,
) -> Option<()> {
    let sequential = matches!(stmt, Stmt::Block(_));
    let (Stmt::Parallel(parts) | Stmt::Block(parts)) = stmt else {
        return None;
    };
    let Stmt::Store(dest, ..) = parts.first()? else {
        return None;
    };
    let dest = *dest;
    let signal = signals[dest];
    if !(1..=4096).contains(&signal.width)
        || parts.len() > 128
        || signal.array_layout.is_some()
        || observed(dest)
        || parts.len() > signal.width
    {
        return None;
    }
    let ranges = scatter_ranges(parts, dest)?;
    let mut next = 0;
    for &(start, end, index) in &ranges {
        let Stmt::Store(_, _, width, rhs) = &parts[index] else {
            unreachable!()
        };
        if start != next || *width == 0 || *width != rhs.width || !pure_with_indices(rhs, false) {
            return None;
        }
        if sequential {
            // Distinct signal indices may name overlapping memory. Include
            // mask bytes and the padding between unpacked array elements.
            let (start, size) = extent(signal);
            let mut overlap = false;
            rhs.input_ranges(&mut |source, _| {
                if let Input::Signal(i) = source {
                    let (offset, len) = extent(signals[i]);
                    overlap |=
                        start < offset.saturating_add(len) && offset < start.saturating_add(size);
                }
            });
            if overlap {
                return None;
            }
        }
        next = end;
    }
    if next != signal.width {
        return None;
    }
    let mut fields = ranges.into_iter().rev().map(|(_, _, index)| {
        let Stmt::Store(_, _, _, rhs) =
            std::mem::replace(&mut parts[index], Stmt::Block(Vec::new()))
        else {
            unreachable!()
        };
        rhs
    });
    let rhs = if fields.len() == 1 {
        fields.next()?
    } else {
        Expr {
            width: signal.width,
            signed: false,
            op: Op::Concat(fields.collect()),
        }
    };
    *stmt = Stmt::Assign(dest, rhs);
    Some(())
}

// A large RAM can exceed the subscription budget. If its address is
// a pure expression of one signal, reuse only the decoded position.
// Compare the selected value and destination at the point of execution:
// either can have changed since the last pass, including via a restore.
struct MemoryRead {
    inverted: bool,
    address: SignalSlot,
    memory: SignalSlot,
    target: SignalSlot,
    previous: Option<(u64, u64)>,
    window: Option<Window>,
}

impl MemoryRead {
    fn slice(expr: &Expr) -> Option<(&Expr, &Expr, bool)> {
        let (slice, inverted) = match &expr.op {
            Op::Unary(UnaryOp::BitNot, a) if a.width == expr.width => (a.as_ref(), true),
            _ => (expr, false),
        };
        let Op::Slice(base, index) = &slice.op else {
            return None;
        };
        Some((base, index, inverted))
    }

    fn bind(stmt: &Stmt, signals: &[SignalSlot], four_state: bool) -> Option<Self> {
        let Stmt::Assign(dest, expr) = stmt else {
            return None;
        };
        let (base, index, inverted) = Self::slice(expr)?;
        let Op::Read(slot) = base.op else { return None };
        let memory = signals[slot];
        let target = signals[*dest];
        if memory.width != base.width
            || expr.width != target.width
            || expr.width == 0
            || target.array_layout.is_some()
            || four_state && !target.is_4state
            || !pure_with_indices(index, false)
        {
            return None;
        }
        let mut input = None;
        let mut single = true;
        index.inputs(&mut |source| match source {
            Input::Time => single = false,
            Input::Signal(i) => single &= *input.get_or_insert(i) == i,
        });
        let address = signals[input?];
        if !single || !(1..=64).contains(&address.width) || address.array_layout.is_some() {
            return None;
        }
        Some(Self {
            inverted,
            address,
            memory,
            target,
            previous: None,
            window: None,
        })
    }

    fn unchanged(&mut self, eval: &mut Eval<'_>, position: &Expr) -> Exec<bool> {
        let address = read_lane(eval.backend, self.address, 0, self.address.width);
        let width = self.target.width;
        if self.previous != address || address.is_none() {
            self.window = eval.window(position, self.memory.width, width)?;
            self.previous = address;
        }
        // Compare in place. read_lane retains the parent mask stride
        // even if the selected element spans several machine words.
        if self.window.is_some_and(|w| w.width != width) {
            return Ok(false);
        }
        for offset in (0..width).step_by(64) {
            let n = (width - offset).min(64);
            let (mut data, mask) = if let Some(w) = self.window {
                let Some(lane) = read_lane(eval.backend, self.memory, w.object + offset, n) else {
                    return Ok(false);
                };
                lane
            } else {
                let missing = if eval.backend.four_state {
                    narrow_mask(n)
                } else {
                    0
                };
                (missing, missing)
            };
            if self.inverted {
                // Bitwise NOT maps both Z and X to X.
                data = (!data | mask) & narrow_mask(n);
            }
            if read_lane(eval.backend, self.target, offset, n) != Some((data, mask)) {
                return Ok(false);
            }
        }
        Ok(true)
    }
}

// Scheduler writes to an NBA destination or counter tend to revisit
// the same handful of byte ranges. Cache the two interval searches only.
// Apply their effects on every write, even after a cache hit.
#[derive(Clone, Default)]
struct WriteRange {
    offset: usize,
    len: usize,
    waits: std::ops::Range<usize>,
    words: std::ops::Range<usize>,
}

struct Word {
    index: usize,

    listeners: std::ops::Range<usize>,
}

#[derive(Clone, Copy)]
struct Listener {
    mask: u64,
    block: usize,
    statements: u64,
}

struct FeedbackOutputs {
    outputs: std::ops::Range<usize>,
    readers: Readers,
}

// Publish each affected word before clearing the converged members.
// A word can also contain a preceding, downstream or clock driver.
fn retire(words: &mut [u64], range: std::ops::Range<usize>) {
    let mut i = range.start;
    while i < range.end {
        let lo = i % 64;
        let n = (range.end - i).min(64 - lo);
        let mask = (u64::MAX >> (64 - n)) << lo;
        words[i / 64] &= !mask;
        i += n;
    }
}

// An unconditional call starts with fresh parameter values. Its other
// static slots must also be fully assigned before any read. In particular
// this excludes automatic frames (restored on return), partial stores,
// calls in conditional arms, and functions that retain state across calls.
fn initializes_frame(f: &Function, call: &Invocation, slots: &[usize]) -> bool {
    if !f.locals.is_empty()
        || !call.dependencies.is_empty()
        || call.parameters.len() != call.arguments.len()
    {
        return false;
    }
    let initial = f.body.iter().map_while(|s| match s {
        FunctionStep::Execute(Stmt::Assign(
            i,
            Expr {
                op: Op::Const(..), ..
            },
        )) => Some(*i),
        _ => None,
    });
    slots
        .iter()
        .all(|i| call.parameters.contains(i) || initial.clone().any(|j| j == *i))
}

// A slice store evaluates its RHS only after finding a valid window.
// A single store can occur inside a concatenation assignment. Keep the
// destination subscribed even when its call frame is overwritten.
fn assigned_value<'a>(mut stmt: &'a Stmt, signals: &[SignalSlot]) -> Option<(usize, &'a Expr)> {
    while let Stmt::Block(parts) | Stmt::Parallel(parts) = stmt {
        let [only] = parts.as_slice() else {
            return None;
        };
        stmt = only;
    }
    match stmt {
        Stmt::Assign(dst, rhs) => Some((*dst, rhs)),
        Stmt::Store(dst, pos, width, rhs)
            if *width != 0 && fixed_start(pos)? < signals[*dst].width =>
        {
            Some((*dst, rhs))
        }
        _ => None,
    }
}

// The argument scan checks each call's own frame. Also prove that
// each call executes on every evaluation of the enclosing assignment.
// Conditions, variable windows and short circuits can skip an operand.
fn unconditional_calls(e: &Expr) -> bool {
    match &e.op {
        Op::Invoke(call) => call.arguments.iter().all(unconditional_calls),
        Op::Unary(_, a) | Op::Select(a, _) => unconditional_calls(a),
        Op::Binary(op, a, b) if !matches!(op, BinaryOp::LogicAnd | BinaryOp::LogicOr) => {
            unconditional_calls(a) && unconditional_calls(b)
        }
        Op::Concat(parts) => parts.iter().all(unconditional_calls),
        _ => pure(e),
    }
}

fn storage_words(signal: SignalSlot, four_state: bool) -> std::ops::Range<usize> {
    let plane = signal
        .array_layout
        .map_or_else(|| get_byte_size(signal.width), |a| a.plane_size);
    let bytes = plane * if four_state && signal.is_4state { 2 } else { 1 };
    signal.offset / 8..(signal.offset + bytes).div_ceil(8)
}

// Both lists advance in address order. Unindexed readers still observe
// intervening stores to their words, including masks and array padding.
fn unindexed_word(ranges: &mut &[std::ops::Range<usize>], word: usize) -> bool {
    while let Some((r, rest)) = ranges.split_first() {
        if r.end > word {
            return r.start <= word;
        }
        *ranges = rest;
    }
    false
}

// Subscriptions to one physical word in driver order. A positive segment
// marks an unconditional frame store. Walk backwards to the last such
// store before each reader. A reader in the same driver (an actual) sees
// the preceding value. A missing access summary starts a new segment.
fn trim_overwrites(uses: &mut [(usize, usize, u64, usize)]) {
    let mut segment = 0;
    let mut overwritten = 0;
    for driver in uses.chunk_by_mut(|a, b| a.1 == b.1).rev() {
        let mut reads = 0;
        let mut writes = 0;
        for (_, _, mask, run) in driver {
            if *run == 0 {
                reads |= *mask;
            } else {
                if *run != segment {
                    segment = *run;
                    overwritten = 0;
                }
                writes |= *mask;
                *mask &= !overwritten;
            }
        }
        overwritten = (overwritten | writes) & !reads;
    }
}

struct Entry {
    outputs: std::ops::Range<usize>,
    self_read: bool,
    always: bool,
}

impl Cache {
    pub(super) fn new(
        body: &[Stmt],
        feedback: &[celox_frontend_core::direct::Feedback],
        signals: &[SignalSlot],
        drivers: Drivers<'_>,
        backend: &InterpBackend,
        domains: &[Domain],
        #[cfg(all(hotspot_jit, target_arch = "x86_64"))] source: Option<&jit::Source>,
    ) -> Self {
        let four_state = backend.four_state;
        let partitioned = backend.layout.settle.is_some();
        let observer = drivers.observer;
        let mut hidden = Vec::new();
        let mut cache = Self::default();
        // Tiny plans cost less to execute directly than to index.
        if body.len() < 64 && !partitioned {
            return cache;
        }
        cache.waits = Activity::new(drivers.kernels, signals, observer);
        cache.bindings = body
            .iter()
            .map(|s| {
                WireCopy::bind(s, signals, observer, four_state)
                    .map_or(Binding::Other, Binding::Wire)
            })
            .collect();
        #[cfg(target_endian = "little")]
        if four_state {
            cache.assignments = scalar::Assignments::bind(body, signals, observer, |i| {
                matches!(cache.bindings[i], Binding::Wire(_))
            });
        }
        cache.pending = vec![u64::MAX; body.len().div_ceil(64)];
        let mut subscriptions = Vec::new();
        let mut segment = 1;
        let mut unindexed = Vec::new();
        let mut in_feedback = vec![false; body.len()];
        for group in feedback {
            in_feedback[group.range.clone()].fill(true);
        }
        let mut writes = Vec::new();
        let mut reads = Vec::new();
        for stmt in body {
            let entry = cache.entries.len();
            if in_feedback[entry] {
                segment = entry + 1;
            }
            cache.entries.push(None);
            writes.clear();
            hidden.clear();
            let mut initialized = true;
            let mut scan = Scan::Driver {
                initialized: &mut initialized,
                functions: drivers.functions,
                stops: &|i| {
                    // Eval::emit aborts the pass before completed() only for
                    // immediate fatals. A deferred event can recur every pass.
                    let site = &drivers.sites[i];
                    site.kind.is_fatal() && site.deferred.is_none()
                },
                slots: &mut hidden,
            };
            // Reuse the same proof for process wakeups and for the
            // snapshot. Include implicit stores to loop counters and
            // private callee frames. An incomplete scan must wake all
            // processes even if it has already found some destinations.
            let bounded = scan.statement(stmt, &mut |i, _| writes.push(i)).is_some()
                && !hidden.iter().any(|&i| observer.observed(i));
            cache
                .waits
                .bind_driver(bounded.then(|| writes.iter().chain(&hidden).map(|&i| signals[i])));
            if !bounded || writes.is_empty() {
                segment = entry + 2;
                continue;
            }
            reads.clear();
            // A shared static slot is observable at the end of the pass,
            // but an earlier call need not wake merely to reproduce a
            // value the next call overwrites before anyone reads it.
            let fresh = !hidden.is_empty()
                && !in_feedback[entry]
                && !observer.sensitive(entry)
                && initialized
                && assigned_value(stmt, signals)
                    .is_some_and(|(dst, rhs)| !hidden.contains(&dst) && unconditional_calls(rhs));
            if !fresh {
                reads.extend(hidden.iter().map(|&i| (i, None)));
            }
            writes.extend_from_slice(&hidden);
            let mut timed = false;
            let mut subscribe = |source, selection| match source {
                Input::Time => timed = true,
                Input::Signal(i) => reads.push((i, selection)),
            };
            inputs(stmt, &mut subscribe);
            reads.sort_unstable_by_key(|&(i, range)| (signals[i].offset, i, range));
            reads.dedup_by(merge_ranges);
            // A sequence of observed writes could pulse even when its
            // final value stays unchanged. Single stores cannot do so.
            writes.sort_unstable_by_key(|&i| signals[i].offset);
            if timed
                || writes.windows(2).any(|pair| {
                    signals[pair[0]].offset == signals[pair[1]].offset
                        && pair.iter().any(|&i| observer.observed(i))
                }) && !disjoint_scatter(stmt)
            {
                segment = entry + 2;
                continue;
            }
            writes.dedup();
            let self_read = !hidden.is_empty()
                || writes.iter().any(|&i| {
                    reads
                        .binary_search_by_key(&signals[i].offset, |&(j, _)| signals[j].offset)
                        .is_ok()
                });
            // For a large parallel scatter the cost of evaluating every
            // store scales with the number of parts. Allow proportionally
            // more words, without indexing an unbounded dynamic RAM read.
            let budget = match stmt {
                Stmt::Parallel(parts) => parts.len().saturating_mul(4).clamp(512, 8192),
                _ => 512,
            };
            let start = subscriptions.len();
            let output_start = cache.outputs.len();
            let inputs = reads.len();
            reads.extend(writes.iter().map(|&i| (i, None)));
            for (pos, &(i, selection)) in reads.iter().enumerate() {
                let remaining = budget - (subscriptions.len() - start);
                if !subscribe_words(
                    signals[i],
                    four_state,
                    selection,
                    remaining,
                    |word, mask| {
                        let run = if pos >= inputs && fresh && hidden.contains(&i) {
                            segment
                        } else {
                            0
                        };
                        subscriptions.push((word, entry, mask, run));
                        if pos >= inputs {
                            cache.outputs.push(word);
                        }
                    },
                ) {
                    subscriptions.truncate(start);
                    cache.outputs.truncate(output_start);
                    // The access set is complete even when its expansion
                    // exceeds the word budget. Preserve every input and
                    // output range without splitting unrelated frames.
                    unindexed.extend(
                        reads
                            .iter()
                            .map(|&(i, _)| storage_words(signals[i], four_state)),
                    );
                    break;
                }
            }
            if subscriptions.len() != start {
                cache.entries[entry] = Some(Entry {
                    outputs: output_start..cache.outputs.len(),
                    self_read,
                    always: false,
                });
            }
        }
        #[cfg(all(hotspot_jit, target_arch = "x86_64"))]
        if let Some(source) = source {
            cache.index_samples(
                source
                    .sample_slots()
                    .map(|slot| backend.resolve_signal(slot)),
            );
        }
        // The timed scheduler publishes one batch per edge. On large
        // plans reuse the same dependency index before the first native
        // edge and when running entirely in the interpreter.
        if backend.emit_triggers
            && body.len() >= 4096
            && !partitioned
            && backend.layout.trace.is_none()
        {
            for domain in domains {
                let clock =
                    cache.bind_clock(domain, signals, observer, &mut subscriptions, four_state);
                cache.clocks.push(clock);
            }
            #[cfg(all(hotspot_jit, target_arch = "x86_64"))]
            if let Some(source) = source {
                for (clock, masks) in cache.clocks.iter_mut().zip(&source.masks) {
                    if let Some(clock) = clock {
                        clock
                            .offsets
                            .extend(masks.iter().map(|slot| backend.resolve_signal(slot).offset));
                    }
                }
            }
        }
        // Index only referenced words. A large memory elsewhere in the
        // address space must not increase the cost of checking these drivers.
        subscriptions.sort_unstable();
        unindexed.sort_unstable_by_key(|r| r.start);
        let mut ranges = unindexed.as_slice();
        for group in subscriptions.chunk_by_mut(|a, b| a.0 == b.0) {
            if group.len() > 1
                && group.iter().any(|use_| use_.3 != 0)
                && !unindexed_word(&mut ranges, group[0].0)
            {
                trim_overwrites(group);
            }
            let start = cache.listeners.len();
            for uses in group.chunk_by(|a, b| a.1 == b.1) {
                // Fanout from a clock or input port often occupies a run
                // of adjacent drivers. Set their pending bits together if
                // they subscribe to exactly the same bytes of this word.
                let id = uses[0].1;
                let block = id / 64;
                let bit = 1u64 << (id % 64);
                let mask = uses.iter().fold(0, |bits, item| bits | item.2);
                if mask == 0 {
                    continue;
                }
                if let Some(last) = cache.listeners[start..].last_mut()
                    && last.block == block
                    && last.mask == mask
                {
                    last.statements |= bit;
                } else {
                    cache.listeners.push(Listener {
                        mask,
                        block,
                        statements: bit,
                    });
                }
            }
            group_listeners(&mut cache.listeners, start);
            // Compare across holes of at most half a cache line. A padding
            // word participates in the snapshot but cannot wake a driver.
            const MAX_GAP: usize = 4;
            if let Some(last) = cache.words.last().map(|w| w.index)
                && group[0].0 - last - 1 <= MAX_GAP
            {
                for index in last + 1..group[0].0 {
                    cache.words.push(Word {
                        index,
                        listeners: 0..0,
                    });
                }
            }
            cache.words.push(Word {
                index: group[0].0,
                listeners: start..cache.listeners.len(),
            });
        }
        for word in &mut cache.outputs {
            *word = cache.words.binary_search_by_key(word, |w| w.index).unwrap();
        }
        for (copy, entry) in cache.bindings.iter_mut().zip(&cache.entries) {
            if let (Binding::Wire(copy), Some(entry)) = (copy, entry)
                && !entry.self_read
                && let [id] = &cache.outputs[entry.outputs.clone()]
            {
                copy.output = std::num::NonZeroUsize::new(id + 1);
            }
        }
        // A guarded driver or a large read may need to execute on every
        // pass. If its writes are bounded, still propagate only those.
        for (id, entry) in cache.entries.iter_mut().enumerate() {
            if entry.is_some() {
                continue;
            }
            writes.clear();
            if driver_outputs(&body[id], &mut writes).is_none() {
                continue;
            }
            writes.sort_unstable();
            writes.dedup();
            let start = cache.outputs.len();
            for &i in &writes {
                let words = storage_words(signals[i], four_state);
                let begin = cache.words.partition_point(|w| w.index < words.start);
                let end = cache.words.partition_point(|w| w.index < words.end);
                cache.outputs.extend(begin..end);
            }
            if let Some(read) = MemoryRead::bind(&body[id], signals, four_state) {
                cache.memory_reads.insert(id, read);
            }
            *entry = Some(Entry {
                outputs: start..cache.outputs.len(),
                always: true,
                self_read: false,
            });
        }
        // A purely combinational loop can be cached as one stable result.
        // Procedures with hidden sensitivity state and writes that can
        // generate pulses must still execute on every pass.
        cache.indexed_feedback = feedback
            .iter()
            .map(|group| {
                hidden.clear();
                let reusable = group.range.clone().all(|index| {
                    if observer.sensitive(index)
                        || cache.entries[index]
                            .as_ref()
                            .is_none_or(|entry| entry.always)
                    {
                        return false;
                    }
                    writes.clear();
                    let stmt = &body[index];
                    let simple = comb_statement(stmt, &mut writes).is_some();
                    if !simple {
                        writes.clear();
                        let mut scan = Scan::Feedback {
                            functions: drivers.functions,
                            hidden: &mut hidden,
                        };
                        if scan.statement(stmt, &mut |i, _| writes.push(i)).is_none() {
                            return false;
                        }
                    }
                    writes.iter().all(|&slot| !observer.observed(slot))
                });
                if !reusable || !hidden_disjoint(&body[group.range.clone()], &hidden) {
                    return None;
                }
                // Entries already list physical words including both
                // planes. Multiple members can share a word or rewrite
                // the same destination before reaching a fixed point.
                let mut words = Vec::new();
                for entry in cache.entries[group.range.clone()].iter().flatten() {
                    words.extend_from_slice(&cache.outputs[entry.outputs.clone()]);
                }
                words.sort_unstable();
                words.dedup();
                let start = cache.outputs.len();
                cache.outputs.extend(words);
                let end = cache.outputs.len();
                Some(FeedbackOutputs {
                    outputs: start..end,
                    readers: Readers::default(),
                })
            })
            .collect();
        #[cfg(target_endian = "little")]
        if four_state && !partitioned && backend.layout.trace.is_none() {
            cache.bind_lanes(observer);
        }
        cache.previous.resize(cache.words.len(), 0);
        let mut start = 0;
        for words in cache.words.chunk_by(|a, b| b.index == a.index + 1) {
            // Limit rescanning after a mismatch to one KiB.
            for chunk in words.chunks(128) {
                cache.runs.push(start..start + chunk.len());
                start += chunk.len();
            }
        }
        cache
    }

    pub(super) fn mark_partitions(&mut self, flags: &[u8], untracked: bool) {
        if untracked {
            self.pending.fill(u64::MAX);
            return;
        }
        for (i, &flag) in flags.iter().enumerate() {
            if flag != 0 {
                self.pending[i / 64] |= 1u64 << (i % 64);
            }
        }
    }

    // Compile the write sets against the final image layout. A slot here
    // indexes a watched word, not a declaration. This includes aliases,
    // unaligned writes and both planes of four-state storage.
    fn slots(&self, writes: impl IntoIterator<Item = SignalSlot>) -> Vec<usize> {
        let mut slots = Vec::new();
        for signal in writes {
            let (offset, len) = extent(signal);
            slots.extend(watched(&self.words, offset, len));
        }
        slots.sort_unstable();
        slots.dedup();
        slots
    }

    pub(super) fn bind_writes(program: &mut Program) {
        Self::bind_ports(program);
        if program.cache.words.is_empty() {
            // No snapshot means there is no index of writes to publish.
            program.cache.clocks.clear();
            program.cache.waits = Activity::default();
            return;
        }
        let mut waits = std::mem::take(&mut program.cache.waits);
        let cache = &program.cache;
        let processes = (0..program.kernels.len())
            .map(|i| {
                // A kernel samples its NBAs into private slots. Publication
                // goes through the signal write barrier, possibly in a later
                // slot. Only active writes can change the snapshot here.
                let signals = program.kernel_writes(i)?;
                Some(Writes {
                    readers: waits.bind_writes(signals.iter().copied(), Some(i)),
                    slots: cache.slots(signals),
                })
            })
            .collect();
        let mut bind = |ids: &[usize]| {
            let signals = ids.iter().map(|&i| program.signals[i]);
            Writes {
                readers: waits.bind(signals.clone()),
                slots: cache.slots(signals),
            }
        };
        let domains = program
            .domains
            .iter()
            .enumerate()
            .map(|(index, domain)| {
                let (active, deferred) = clock_writes(&domain.body, &program.functions)?;
                let mut groups = Vec::new();
                if cache.clocks.get(index).is_some_and(Option::is_some) {
                    let mut outputs = Vec::new();
                    for chunk in domain.body.chunks(GROUP) {
                        outputs.clear();
                        for stmt in chunk {
                            clock_statement(
                                stmt,
                                &mut Vec::new(),
                                &mut |i, _| outputs.push(i),
                                true,
                            )?;
                        }
                        groups.push(bind(&outputs));
                    }
                }
                Some(ClockWrites {
                    groups,
                    active: bind(&active),
                    deferred: bind(&deferred),
                })
            })
            .collect();
        if cache.words.len() >= 256 {
            let entries = (cache.words.len() / 8).min(1024).next_power_of_two();
            program.cache.recent_writes = vec![WriteRange::default(); entries];
        }
        for (group, info) in program
            .feedback
            .iter()
            .zip(&mut program.cache.indexed_feedback)
        {
            if let Some(info) = info {
                info.readers = waits.bind_group(group.range.clone());
            }
        }
        program.cache.waits = waits;
        program.cache.domains = domains;
        program.cache.processes = processes;
        program.cache.invalidate();
    }

    pub(in crate::backend::interp) fn process(&mut self, index: usize) {
        self.record_writes(Writer::Process(index));
    }

    pub(super) fn sample(&mut self, index: usize) {
        self.record_writes(Writer::Sample(index));
    }

    pub(super) fn domain(&mut self, index: usize) {
        if let Some(Some(clock)) = self.clocks.get(index) {
            self.pending[clock.blocks.clone()].fill(u64::MAX);
        }
        self.record_writes(Writer::Publish(index));
    }

    #[inline]
    fn record_writes(&mut self, writer: Writer) {
        let writes = match writer {
            Writer::Process(i) => self.processes.get(i).and_then(Option::as_ref),
            Writer::Sample(i) => self
                .domains
                .get(i)
                .and_then(Option::as_ref)
                .map(|d| &d.active),
            Writer::Publish(i) => self
                .domains
                .get(i)
                .and_then(Option::as_ref)
                .map(|d| &d.deferred),
        };
        let Some(writes) = writes else {
            self.reconcile();
            return;
        };
        self.waits.record(writes.readers);
        if self.rescan || writes.slots.is_empty() {
            return;
        }
        if self.dirty.len().saturating_add(writes.slots.len()) <= self.words.len() / 4 {
            self.dirty.extend_from_slice(&writes.slots);
        } else {
            self.rescan_words();
        }
    }

    pub(in crate::backend::interp) fn wait_term_changes(&self) -> &[u64] {
        if self.untracked {
            &[]
        } else {
            self.waits.terms()
        }
    }

    pub(in crate::backend::interp) fn take_wait_terms(&mut self, process: usize) -> u64 {
        if self.untracked {
            u64::MAX
        } else {
            self.waits.take_terms(process)
        }
    }

    pub(in crate::backend::interp) fn take_wait_changes(
        &mut self,
        pending: &mut [u64],
        processes: usize,
    ) -> bool {
        !self.untracked && self.waits.take(pending, processes)
    }

    // Process and domain writes can require a complete word comparison
    // without disturbing the private sample slots of other domains.
    fn reconcile(&mut self) {
        self.waits.record(Readers::ALL);
        self.rescan_words();
    }

    // Once the list of dirty words is long, comparing the full snapshot
    // is cheaper. This does not change which waiters the writers reached.
    // Keep recording readers even after we stop appending dirty words.
    fn rescan_words(&mut self) {
        self.rescan = true;
        self.dirty.clear();
    }

    pub(in crate::backend::interp) fn invalidate(&mut self) {
        self.reconcile();
        self.invalidate_samples();
    }

    fn invalidate_samples(&mut self) {
        if !self.clocks.is_empty() {
            self.pending[self.entries.len().div_ceil(64)..].fill(u64::MAX);
        }
    }

    pub(in crate::backend::interp) fn written(&mut self, offset: usize, len: usize) {
        // Only writes that can replace a private sample (including
        // checkpoint restores) make all cached operands cold. Ordinary
        // writes still wake the groups that read or drive their range.
        #[cfg(all(hotspot_jit, target_arch = "x86_64"))]
        if self.overwrites_samples(offset, len) {
            self.invalidate_samples();
        }
        self.track_range(offset, len);
    }

    fn track_range(&mut self, offset: usize, len: usize) {
        if len == 0 {
            return;
        }
        let find = || WriteRange {
            offset,
            len,
            waits: self.waits.overlapping(offset, len),
            words: watched(&self.words, offset, len),
        };
        let range = if self.recent_writes.is_empty() {
            find()
        } else {
            let index = (offset ^ (offset >> 10) ^ (offset >> 20)) & (self.recent_writes.len() - 1);
            let recent = &mut self.recent_writes[index];
            if recent.offset != offset || recent.len != len {
                *recent = find();
            }
            recent.clone()
        };
        self.waits.written(offset, range.waits);
        self.mark_ports(offset, len);
        if self.rescan {
            return;
        }
        let range = range.words;
        if self.dirty.len().saturating_add(range.len()) > self.words.len() / 4 {
            self.rescan_words();
        } else {
            self.dirty.extend(range);
        }
    }

    pub(in crate::backend::interp) fn signal(&mut self, signal: SignalSlot) {
        let (offset, len) = extent(signal);
        self.track_range(offset, len);
    }

    pub(super) fn begin(&mut self, memory: &MemoryImage) {
        if !self.flush(memory) {
            self.rescan = false;
            self.dirty.clear();
            if self.untracked || !memory.vcd_tracking_enabled() {
                self.refresh(memory);
            } else {
                self.refresh_words(memory);
            }
        }
    }

    // Clocked code can run all its groups instead of scanning the
    // whole image. Only the next combinational pass needs that scan.
    #[inline]
    fn flush(&mut self, memory: &MemoryImage) -> bool {
        // Raw views remain live across invocations. They have no write
        // barrier. Compare all watched words on every pass after exposure.
        if self.rescan
            || !memory.vcd_tracking_enabled()
            || self.untracked
            || self.dirty.len() > self.words.len() / 4
        {
            return false;
        }
        if !self.dirty.is_empty() {
            self.observe_dirty(memory);
        }
        true
    }

    fn observe_dirty(&mut self, memory: &MemoryImage) {
        let image = memory.as_slice();
        for id in self.dirty.drain(..) {
            let word = &self.words[id];
            word.observe(
                image[word.index],
                &mut self.previous[id],
                &self.listeners,
                &mut self.pending,
            );
        }
    }

    pub(super) fn refresh(&mut self, memory: &MemoryImage) {
        self.waits.record(Readers::ALL);
        self.refresh_words(memory);
    }

    fn refresh_words(&mut self, memory: &MemoryImage) {
        self.mark_ports(0, usize::MAX);
        let image = memory.as_slice();
        for range in &self.runs {
            let index = self.words[range.start].index;
            let current = &image[index..index + range.len()];
            let previous = &mut self.previous[range.clone()];
            if current != previous {
                for ((word, last), &value) in
                    self.words[range.clone()].iter().zip(previous).zip(current)
                {
                    word.observe(value, last, &self.listeners, &mut self.pending);
                }
            }
        }
    }

    pub(super) fn next(&self, index: usize, end: usize) -> Option<usize> {
        if self.pending.is_empty() || index >= end {
            return (index < end).then_some(index);
        }
        let mut block = index / 64;
        let mut bits = self.pending[block] & (u64::MAX << (index % 64));
        if bits == 0 {
            // Only the cursor word needs masking. Skip long idle runs
            // without recomputing the bit position in each word. The
            // pending set may continue with clock groups past the drivers.
            block += 1;
            let mut rest = &self.pending[block..end.div_ceil(64)];
            while let Some((chunk, tail)) = rest.split_first_chunk::<4>() {
                if chunk.iter().fold(0, |any, &word| any | word) != 0 {
                    break;
                }
                block += chunk.len();
                rest = tail;
            }
            let offset = rest.iter().position(|&word| word != 0)?;
            bits = rest[offset];
            block += offset;
        }
        let found = block * 64 + bits.trailing_zeros() as usize;
        (found < end).then_some(found)
    }

    #[inline]
    pub(super) fn unchanged_memory(
        &mut self,
        i: usize,
        stmt: &Stmt,
        eval: &mut Eval<'_>,
    ) -> Exec<bool> {
        if !self.memory_reads.is_empty()
            && let Stmt::Assign(_, expr) = stmt
            && let Some((_, position, _)) = MemoryRead::slice(expr)
            && let Some(read) = self.memory_reads.get_mut(&i)
        {
            return read.unchanged(eval, position);
        }
        Ok(false)
    }

    fn observe_outputs(&mut self, outputs: std::ops::Range<usize>, memory: &MemoryImage) {
        let image = memory.as_slice();
        for &id in &self.outputs[outputs] {
            let word = &self.words[id];
            word.observe(
                image[word.index],
                &mut self.previous[id],
                &self.listeners,
                &mut self.pending,
            );
        }
    }

    // Sensitivity and pulses can require a fresh evaluation every
    // pass even when all destinations are known. Compare only those
    // words after convergence, without retiring any group members.
    pub(super) fn refresh_group(&mut self, range: std::ops::Range<usize>, memory: &MemoryImage) {
        for index in range {
            let Some(Some(entry)) = self.entries.get(index) else {
                self.refresh(memory);
                return;
            };
            self.observe_outputs(entry.outputs.clone(), memory);
        }
        self.mark_ports(0, usize::MAX);
        self.waits.record(Readers::ALL);
    }

    pub(super) fn indexed_group(&self, index: usize) -> bool {
        self.indexed_feedback
            .get(index)
            .is_some_and(Option::is_some)
    }

    // The dependency index tracks external writes to a destination
    // as well as its inputs. Start a converged component with just the
    // affected batches. A dirty word may also contain unrelated drivers.
    #[cfg(hotspot_jit)]
    pub(super) fn feedback_mask(&self, range: std::ops::Range<usize>, width: usize) -> u64 {
        debug_assert!(range.len() <= 64 * width);
        let mut mask = 0;
        let mut cursor = range.start;
        while let Some(i) = self.next(cursor, range.end) {
            let n = (i - range.start) / width;
            mask |= 1u64 << n;
            cursor = range.start + (n + 1) * width;
        }
        mask
    }

    pub(super) fn completed_group(
        &mut self,
        id: usize,
        range: std::ops::Range<usize>,
        backend: &InterpBackend,
    ) {
        let group = self.indexed_feedback[id]
            .as_ref()
            .expect("indexed component");
        self.waits.record(group.readers);
        self.observe_outputs(group.outputs.clone(), &backend.memory);
        retire(&mut self.pending, range);
    }

    #[inline]
    pub(super) fn run_bound(
        &mut self,
        index: usize,
        #[cfg(target_endian = "little")] allow_expression: bool,
        backend: &mut InterpBackend,
    ) -> bool {
        let copy = match self.bindings.get(index) {
            Some(Binding::Wire(copy)) => copy,
            #[cfg(target_endian = "little")]
            Some(Binding::Lane(lane)) => {
                return self.run_lane(
                    *lane,
                    index,
                    allow_expression,
                    backend.memory.as_mut_slice(),
                );
            }
            _ => return false,
        };
        let bytes = get_byte_size(usize::from(copy.read.width));
        celox_runtime::backend::SimBackend::mark_vcd_range(backend, copy.target, bytes);
        let (data, mask) = copy.read.load(backend.memory.as_mut_slice());
        let four = copy.read.plane != 0;
        let dst = &mut backend.memory.as_mut_bytes()[copy.target..];
        if copy.read.width == 1 {
            let old = (dst[0] & 1 != 0, four && dst[1] & 1 != 0);
            dst[0] = data as u8;
            if four {
                dst[1] = mask as u8;
            }
            if let Some(counters) = &copy.counters {
                counters.bump_scalar(backend, old, (data != 0, mask != 0));
            }
        } else {
            dst[..bytes].copy_from_slice(&data.to_le_bytes()[..bytes]);
            if four {
                dst[bytes..bytes * 2].copy_from_slice(&mask.to_le_bytes()[..bytes]);
            }
        }
        if let Some(output) = copy.output {
            self.waits.driver(index);
            let id = output.get() - 1;
            let word = &self.words[id];
            word.observe(
                backend.memory.as_slice()[word.index],
                &mut self.previous[id],
                &self.listeners,
                &mut self.pending,
            );
            self.pending[index / 64] &= !(1u64 << (index % 64));
        } else {
            self.completed(index, backend);
        }
        true
    }

    // An input gate rejected this visit, so there were no writes.
    // Only indexed statements will be woken by their next input change.
    pub(super) fn unchanged(&mut self, index: usize) {
        if let Some(Some(entry)) = self.entries.get(index)
            && !entry.always
        {
            self.pending[index / 64] &= !(1u64 << (index % 64));
        }
    }

    pub(super) fn completed(&mut self, index: usize, backend: &mut InterpBackend) {
        self.waits.driver(index);
        let Some(entry) = self.entries.get(index) else {
            return;
        };
        let Some(entry) = entry else {
            // A call may write nonlocal signals. Reconcile the image before
            // visiting the next driver. The caller itself stays scheduled.
            self.refresh(&backend.memory);
            return;
        };
        let bit = 1u64 << (index % 64);
        if entry.self_read && !entry.always {
            self.pending[index / 64] &= !bit;
        }
        let clear = !entry.always && !entry.self_read;
        self.observe_outputs(entry.outputs.clone(), &backend.memory);
        // Other drivers of this destination must run. The producer itself
        // only needs another pass if it may have changed one of its inputs.
        if clear {
            self.pending[index / 64] &= !bit;
        }
    }
}

// A subview of an unpacked array retains the full distance between
// planes. Cover the last element even when each element has padding.
pub(super) fn extent(signal: SignalSlot) -> (usize, usize) {
    let (data, plane) = signal.array_layout.map_or_else(
        || {
            let bytes = get_byte_size(signal.width);
            (bytes, bytes)
        },
        |a| {
            (
                a.element_count.saturating_mul(a.element_stride),
                a.plane_size,
            )
        },
    );
    let size = if signal.is_4state {
        plane.saturating_add(data)
    } else {
        data
    };
    (signal.offset, size)
}

fn watched(words: &[Word], offset: usize, len: usize) -> std::ops::Range<usize> {
    let start = words.partition_point(|w| w.index < offset / 8);
    let end = offset.saturating_add(len).div_ceil(8);
    let limit = start + words[start..].partition_point(|w| w.index < end);
    start..limit
}

impl Word {
    #[inline]
    fn observe(
        &self,
        current: u64,
        previous: &mut u64,
        listeners: &[Listener],
        pending: &mut [u64],
    ) {
        let delta = current ^ *previous;
        if delta != 0 {
            *previous = current;
            let range = &listeners[self.listeners.clone()];
            if range.len() >= LARGE_FANOUT {
                notify_many(delta, range, pending);
            } else {
                notify(delta, range, pending);
            }
        }
    }
}

// A word can be shared by a high-fanout input and a frequently
// changing neighbour. Keep runs of identical masks together so that
// unrelated changes can skip the whole run.
const LARGE_FANOUT: usize = 128;

fn group_listeners(listeners: &mut Vec<Listener>, start: usize) {
    if listeners.len() - start < LARGE_FANOUT {
        return;
    }
    // Notifications only OR bits into the pending set. Driver order
    // is determined by the pending scan, independent of this ordering.
    listeners[start..].sort_unstable_by_key(|l| (l.mask, l.block));
    let mut next = start;
    for i in start..listeners.len() {
        let entry = listeners[i];
        if next > start
            && listeners[next - 1].mask == entry.mask
            && listeners[next - 1].block == entry.block
        {
            listeners[next - 1].statements |= entry.statements;
        } else {
            listeners[next] = entry;
            next += 1;
        }
    }
    listeners.truncate(next);
}

fn notify_many(delta: u64, mut listeners: &[Listener], pending: &mut [u64]) {
    while listeners.len() >= 16 {
        let mask = listeners[0].mask;
        if listeners[15].mask != mask {
            notify(delta, &listeners[..16], pending);
            listeners = &listeners[16..];
            continue;
        }
        // The slice starts at the smallest remaining mask. Distinct
        // masks cannot occur between the two equal endpoints above.
        let end = listeners.partition_point(|l| l.mask == mask);
        if delta & mask != 0 {
            for l in &listeners[..end] {
                pending[l.block] |= l.statements;
            }
        }
        listeners = &listeners[end..];
    }
    notify(delta, listeners, pending);
}

#[inline]
fn notify(delta: u64, listeners: &[Listener], pending: &mut [u64]) {
    for listener in listeners {
        if listener.mask & delta != 0 {
            pending[listener.block] |= listener.statements;
        }
    }
}

// A driver that must execute on every pass can still publish just the
// words it writes. This weaker check cannot authorize skipping the driver,
// reordering its actions or compiling it as a pure expression.
fn driver_outputs(stmt: &Stmt, writes: &mut Vec<usize>) -> Option<()> {
    Scan::Outputs.statement(stmt, &mut |i, _| writes.push(i))
}

pub(super) fn pure(e: &Expr) -> bool {
    pure_with_indices(e, true)
}

// The worker uses the same local-storage proof as the dependency
// index. A call with a watched slot cannot hide its intermediate
// writes. Keep shared index evaluation on the host.
#[cfg(hotspot_jit)]
pub(super) fn native_driver(
    stmt: &Stmt,
    functions: &HashMap<usize, Function>,
    observer: &Observer,
    remaining: usize,
) -> Option<()> {
    Scan::Native {
        functions,
        observer,
        remaining,
    }
    .statement(stmt, &mut |_, _| {})
}

pub(super) fn pure_with_indices(e: &Expr, indices: bool) -> bool {
    Scan::Pure { indices }.expression(e)
}

pub(super) fn statement(s: &Stmt, writes: &mut Vec<usize>) -> Option<()> {
    pure_statement(s, &mut |i, _| writes.push(i), true)
}

fn pure_statement(s: &Stmt, writes: &mut impl FnMut(usize, &Stmt), indices: bool) -> Option<()> {
    Scan::Pure { indices }.statement(s, writes)
}

// A combinational pass has no pending NBA list. A blocking wrapper
// just executes its body immediately, including in a nested conditional.
// Clock sampling still distinguishes active and deferred writes.
pub(super) fn comb_statement(stmt: &Stmt, writes: &mut Vec<usize>) -> Option<()> {
    Scan::Comb.statement(stmt, &mut |i, _| writes.push(i))
}

pub(super) struct Drivers<'a> {
    pub(super) kernels: &'a [Kernel],
    pub(super) observer: &'a Observer,
    pub(super) functions: &'a HashMap<usize, Function>,
    pub(super) sites: &'a [celox_design::RuntimeEventSite],
}

// A driver may leave its static arguments, result and locals in the
// simulation image. Even automatic locals can start with a value from a
// checkpoint and are restored by Eval::invoke_frame. Account for all of
// them in the snapshot. Inspect the executable body, since the invocation's
// dependencies alone cannot prove that there are no nonlocal writes.
fn local_call(
    functions: &HashMap<usize, Function>,
    call: &Invocation,
    slots: &mut Vec<usize>,
) -> bool {
    // Bound both recursion and repeated visits through a fan-out of calls.
    inspect_call(functions, call, slots, &mut 16)
}

fn inspect_call(
    functions: &HashMap<usize, Function>,
    call: &Invocation,
    slots: &mut Vec<usize>,
    remaining: &mut usize,
) -> bool {
    if *remaining == 0 {
        return false;
    }
    *remaining -= 1;
    let Some(f) = functions.get(&call.function) else {
        return false;
    };
    if !call.references.is_empty() || !call.outputs.is_empty() {
        return false;
    }
    let start = slots.len();
    slots.extend_from_slice(&f.locals);
    slots.extend_from_slice(&call.parameters);
    slots.extend(f.result);
    let end = slots.len();
    // First collect the slots of every reachable nested call. Keep each
    // frame's own storage test separate: sharing a slot with a nested
    // callee cannot turn a nonlocal read or store into a local one.
    if !(Scan::Callee {
        functions,
        slots,
        remaining,
    })
    .steps(&f.body)
    {
        return false;
    }
    let local = |i| slots[start..end].contains(&i);
    // Static temporaries do not belong to the list of automatic slots
    // restored on return. Track their actual storage in both directions.
    // Never infer that a write dominates a read or that the cell is private:
    // a partial update, another call or a restore can change its next input.
    let mut reads = Vec::new();
    let mut writes = Vec::new();
    for step in &f.body {
        let mut timed = false;
        step.accesses(
            &mut |input| match input {
                Input::Signal(i) if !local(i) => reads.push(i),
                Input::Time => timed = true,
                _ => {}
            },
            &mut |i| {
                if !local(i) {
                    writes.push(i)
                }
            },
        );
        if timed {
            return false;
        }
    }
    if reads.is_empty() && writes.is_empty() {
        return true;
    }
    // Keep free inputs and externally visible stores on their own paths.
    // Only closed calls with the same additional read and write sets
    // can use the read-write slot index.
    if !call.dependencies.is_empty() {
        return false;
    }
    reads.sort_unstable();
    reads.dedup();
    writes.sort_unstable();
    writes.dedup();
    if reads != writes {
        return false;
    }
    slots.extend(writes);
    true
}

// Feedback components require a stronger proof than driver caching.
fn local_step(step: &FunctionStep) -> bool {
    Scan::Comb.step(step)
}

// A process always runs. Its write index can include effects that
// would make it unsafe to cache a driver or eliminate an evaluation.
// Collect the active stores of all operands, even in the index and
// delay of an NBA. The NBA destination is published separately.
pub(super) fn kernel_outputs(
    actions: &[Action],
    functions: &HashMap<usize, Function>,
) -> Option<Vec<usize>> {
    let mut writes = Vec::new();
    let mut implicit = Vec::new();
    let mut scan = Scan::Kernel {
        functions: Some(functions),
        implicit: &mut implicit,
    };
    for action in actions {
        match action {
            Action::Assign(i, e) | Action::Sample(i, e) | Action::Probe(i, e)
                if scan.expression(e) =>
            {
                writes.push(*i)
            }
            Action::Execute(s) | Action::ForceStore(s) => {
                scan.statement(s, &mut |i, _| writes.push(i))?
            }
            Action::Nonblocking(_, pos, _, e, delay, None, _)
                if scan.sampled(pos) && scan.sampled(delay) && scan.expression(e) => {}
            Action::IfFalse(e, _) | Action::Eval(e) | Action::Pause(e, _) if scan.expression(e) => {
            }
            Action::Emit(_, args) if args.iter().all(|e| scan.expression(e)) => {}
            Action::Host(_)
            | Action::Local(_)
            | Action::Stop
            | Action::Wait(_)
            | Action::LevelWait(_)
            | Action::Pending(_)
            | Action::Yield
            | Action::PublishOutput
            | Action::Jump(_)
            | Action::Delay(_)
            | Action::DeferActive
            | Action::AssertionRegion { .. }
            | Action::Finish => {}
            _ => return None,
        }
    }
    writes.extend(implicit);
    Some(writes)
}

// Match Eval::invoke_frame including the argument stores and the
// restoration of automatic locals. Do not follow reference aliases
// or recurse into another callee. Ordinary global stores are explicit.
fn kernel_call(
    functions: &HashMap<usize, Function>,
    call: &Invocation,
    implicit: &mut Vec<usize>,
) -> bool {
    let Some(f) = functions.get(&call.function) else {
        return false;
    };
    if !call.references.is_empty() || !call.outputs.is_empty() {
        return false;
    }
    implicit.extend_from_slice(&call.parameters);
    implicit.extend_from_slice(&f.locals);
    let mut inner = Vec::new();
    let mut scan = Scan::Kernel {
        functions: None,
        implicit: &mut inner,
    };
    // Validate every condition, label and operand before trusting the
    // body. A process may execute any arm, including nonlocal stores.
    if !scan.steps(&f.body) {
        return false;
    }
    for step in &f.body {
        step.accesses(&mut |_| {}, &mut |i| implicit.push(i));
    }
    implicit.extend(inner);
    true
}

// The dependency index already watches a local call's private slots
// and excludes observed slots. A component can retire the pending bits
// of those calls only if each invocation overwrites its result before
// using it, and no other statement uses the slots as ordinary signals.
pub(super) fn hidden_disjoint(stmts: &[Stmt], slots: &[usize]) -> bool {
    slots.is_empty()
        || stmts.iter().all(|s| {
            let mut reads = false;
            let mut writes = false;
            s.visit(&mut |i| reads |= slots.contains(&i), &mut |i| {
                writes |= slots.contains(&i)
            });
            !reads && !writes
        })
}

fn feedback_call(
    functions: &HashMap<usize, Function>,
    call: &Invocation,
    hidden: &mut Vec<usize>,
) -> bool {
    let Some(f) = functions.get(&call.function) else {
        return false;
    };
    let Some(result) = f.result else {
        return false;
    };
    if !call.references.is_empty()
        || !call.outputs.is_empty()
        || call.arguments.len() != call.parameters.len()
        || call.parameters.contains(&result)
        || !matches!(f.body.first(),Some(FunctionStep::Execute(Stmt::Assign(i,_))) if *i==result)
    {
        return false;
    }
    for step in &f.body {
        if !local_step(step) {
            return false;
        }
        let mut inputs = true;
        let mut outputs = true;
        step.accesses(
            &mut |x| inputs &= matches!(x,Input::Signal(i) if call.parameters.contains(&i)),
            &mut |i| outputs &= i == result,
        );
        if !inputs || !outputs {
            return false;
        }
    }
    hidden.extend_from_slice(&call.parameters);
    hidden.push(result);
    true
}

#[cfg(hotspot_jit)]
pub(super) fn feedback_outputs(
    stmt: &Stmt,
    functions: &HashMap<usize, Function>,
    writes: &mut Vec<usize>,
    hidden: &mut Vec<usize>,
) -> Option<()> {
    Scan::Feedback { functions, hidden }.statement(stmt, &mut |i, _| writes.push(i))
}

/// A probe can read a field through a handle. Its frame operands are
/// still explicit. Do not admit calls with implicit receivers or scratch.
pub(super) fn explicit_probe(expr: &Expr) -> bool {
    Scan::Probe.expression(expr)
}

enum Scan<'a> {
    Probe,
    Callee {
        functions: &'a HashMap<usize, Function>,
        slots: &'a mut Vec<usize>,
        remaining: &'a mut usize,
    },
    Feedback {
        functions: &'a HashMap<usize, Function>,
        hidden: &'a mut Vec<usize>,
    },
    Kernel {
        functions: Option<&'a HashMap<usize, Function>>,
        implicit: &'a mut Vec<usize>,
    },
    #[cfg(hotspot_jit)]
    Native {
        remaining: usize,
        functions: &'a HashMap<usize, Function>,
        observer: &'a Observer,
    },
    Driver {
        functions: &'a HashMap<usize, Function>,
        initialized: &'a mut bool,
        stops: &'a dyn Fn(usize) -> bool,
        slots: &'a mut Vec<usize>,
    },
    Pure {
        indices: bool,
    },
    Comb,
    Outputs,
}

impl Scan<'_> {
    fn steps(&mut self, steps: &[FunctionStep]) -> bool {
        steps.iter().all(|step| self.step(step))
    }

    fn step(&mut self, step: &FunctionStep) -> bool {
        use FunctionStep::*;
        match step {
            Execute(stmt) => self.statement(stmt, &mut |_, _| {}).is_some(),
            Named(_, parts) => self.steps(parts),
            If(cond, yes, no) => self.expression(cond) && self.steps(yes) && self.steps(no),
            Case(cond, arms, other) => {
                self.expression(cond)
                    && arms.iter().all(|(labels, parts)| {
                        labels.iter().all(|e| self.expression(e)) && self.steps(parts)
                    })
                    && self.steps(other)
            }
            Loop(test, parts, step) => {
                let valid = match test {
                    LoopTest::Always => true,
                    LoopTest::Before(e) | LoopTest::After(e) | LoopTest::Repeat(e) => {
                        self.expression(e)
                    }
                };
                valid && self.steps(parts) && self.steps(step)
            }
            Return | Break | Continue | Disable(_) => true,
        }
    }

    fn sampled<T>(&mut self, value: &Sample<T>) -> bool {
        match value {
            Sample::Fixed(_) => true,
            Sample::Dynamic(e) => self.expression(e),
        }
    }

    // Even an RHS can call a function with nonlocal writes. Check every
    // operand, including exponents, gathered inputs and event arguments.
    fn expression(&mut self, e: &Expr) -> bool {
        use celox_frontend_core::direct::{ContainerMethod, ObjectMethod};
        match &e.op {
            Op::Read(_) | Op::Const(..) | Op::Time(_) => true,
            Op::Unary(_, a) | Op::Select(a, _) | Op::ElementOffset(a, ..) | Op::Window(a, ..) => {
                self.expression(a)
            }
            #[cfg(hotspot_jit)]
            Op::Index(..) if matches!(self, Self::Native { .. }) => false,
            Op::Index(_, a) => !matches!(self, Self::Pure { indices: false }) && self.expression(a),
            Op::Binary(_, a, b) | Op::Slice(a, b) => self.expression(a) && self.expression(b),
            Op::Mux(a, b, c) => self.expression(a) && self.expression(b) && self.expression(c),
            Op::Concat(parts) | Op::Lookup(parts) => parts.iter().all(|e| self.expression(e)),
            Op::Object(method, args)
                if matches!(self, Self::Probe) && matches!(**method, ObjectMethod::Load(_)) =>
            {
                args.iter().all(|e| self.expression(e))
            }
            // Interned literals and record values live in the heap. The
            // receiver can still write a signal, e.g. when popping a queue.
            Op::String(_) if matches!(self, Self::Kernel { .. }) => true,
            Op::Object(method, args)
                if matches!(self, Self::Kernel { .. })
                    && matches!(
                        **method,
                        ObjectMethod::Load(_) | ObjectMethod::Box { .. } | ObjectMethod::Unbox(_)
                    ) =>
            {
                args.iter().all(|e| self.expression(e))
            }
            // An unseeded draw advances only the private process stream.
            Op::Object(method, args)
                if matches!(self, Self::Kernel { .. })
                    && args.is_empty()
                    && matches!(**method, ObjectMethod::Random { range: false }) =>
            {
                true
            }
            // These operations return a value to an explicit destination.
            // Their argument expressions may still perform hidden writes.
            // A packed path (for example $readmemh(file_bits, ram))
            // interns bytes without writing any other signal. Visit the
            // operand just like the file request's other arguments.
            Op::StringMethod(celox_frontend_core::direct::StringMethod::FromBits, args)
            | Op::ReadMemory(_, args)
            | Op::TimeFormat(_, args)
                if matches!(self, Self::Kernel { .. }) =>
            {
                args.iter().all(|e| self.expression(e))
            }
            Op::Container(method, _, args) if matches!(self, Self::Kernel { .. }) => {
                match method {
                    ContainerMethod::Element { .. }
                    | ContainerMethod::Call(
                        celox_heap::containers::EXISTS | celox_heap::containers::LEN,
                    ) => {}
                    ContainerMethod::Update { .. } => {
                        // A copy-on-write update stores the replacement
                        // handle in the receiver. A nested path or object
                        // field needs its own write and alias analysis.
                        let Some(Expr {
                            op: Op::Read(i), ..
                        }) = args.first()
                        else {
                            return false;
                        };
                        if let Self::Kernel { implicit, .. } = self {
                            implicit.push(*i);
                            if let Some(counter) = containers::update_args(*method, args).1 {
                                let Op::Read(slot) = counter.op else {
                                    return false;
                                };
                                implicit.push(slot);
                            }
                        }
                    }
                    _ => return false,
                }
                args.iter().all(|e| self.expression(e))
            }
            Op::Invoke(call) => {
                let private = match self {
                    Self::Feedback { functions, hidden } => feedback_call(functions, call, hidden),
                    Self::Callee {
                        functions,
                        slots,
                        remaining,
                    } => inspect_call(functions, call, slots, remaining),
                    Self::Kernel {
                        functions: Some(functions),
                        implicit,
                    } => kernel_call(functions, call, implicit),
                    Self::Driver {
                        functions,
                        slots,
                        initialized,
                        ..
                    } => {
                        let start = slots.len();
                        if !local_call(functions, call, slots) {
                            return false;
                        }
                        // Only this call's writes may establish its frame.
                        // A later argument can call the very same function.
                        if **initialized {
                            **initialized = initializes_frame(
                                &functions[&call.function],
                                call,
                                &slots[start..],
                            );
                        }
                        true
                    }
                    #[cfg(hotspot_jit)]
                    Self::Native {
                        functions,
                        observer,
                        ..
                    } => {
                        let mut slots = Vec::new();
                        local_call(functions, call, &mut slots)
                            && !slots.into_iter().any(|i| observer.observed(i))
                    }
                    _ => false,
                };
                private && call.inputs().all(|e| self.expression(e))
            }
            Op::Power(a, b) if matches!(self, Self::Outputs) => {
                self.expression(a) && self.expression(b)
            }
            Op::Gather(_, args) if matches!(self, Self::Outputs) => {
                args.iter().all(|e| self.expression(e))
            }
            _ => false,
        }
    }

    fn statement(&mut self, s: &Stmt, writes: &mut impl FnMut(usize, &Stmt)) -> Option<()> {
        self.visit(s, writes, false)
    }

    fn visit(
        &mut self,
        s: &Stmt,
        writes: &mut impl FnMut(usize, &Stmt),
        repeated: bool,
    ) -> Option<()> {
        #[cfg(hotspot_jit)]
        if let Self::Native { remaining, .. } = self {
            *remaining = remaining.checked_sub(1)?;
        }
        let mut store = |i, s: &Stmt| {
            writes(i, s);
            // A single store site in a loop can pulse a watched output.
            if repeated {
                writes(i, s);
            }
        };
        match s {
            Stmt::Assign(i, e) if self.expression(e) => store(*i, s),
            Stmt::Store(i, pos, _, e) if self.expression(pos) && self.expression(e) => store(*i, s),
            Stmt::Block(parts) | Stmt::Parallel(parts) => {
                for part in parts {
                    self.visit(part, writes, repeated)?;
                }
            }
            Stmt::If(cond, yes, no) if self.expression(cond) => {
                for part in yes.iter().chain(no) {
                    self.visit(part, writes, repeated)?;
                }
            }
            Stmt::Loop {
                test,
                body,
                step,
                progress,
            } => {
                match self {
                    Self::Driver { stops, slots, .. } => {
                        if let Some((id, site)) = *progress {
                            if !stops(site) {
                                return None;
                            }
                            slots.push(id);
                        }
                    }
                    // The statement compiler must also prove that the
                    // induction step cannot trigger the stall diagnostic.
                    #[cfg(hotspot_jit)]
                    Self::Native { .. } if progress.is_some() => {}
                    Self::Outputs => {}
                    _ => return None,
                }
                if let LoopTest::Before(e) | LoopTest::After(e) | LoopTest::Repeat(e) =
                    test.as_ref()
                    && !self.expression(e)
                {
                    return None;
                }
                let in_loop = matches!(self, Self::Driver { .. });
                for part in body.iter().chain(step) {
                    self.visit(part, writes, in_loop)?;
                }
            }
            Stmt::OnChange(_, parts, _) if matches!(self, Self::Outputs) => {
                for part in parts {
                    self.visit(part, writes, repeated)?;
                }
            }
            // In a combinational driver, an unrolled induction update is
            // immediate. Validate its RHS and keep it in statement order.
            #[cfg(hotspot_jit)]
            Stmt::Blocking(inner) if matches!(self, Self::Native { .. }) => {
                self.visit(inner, writes, repeated)?
            }
            Stmt::Blocking(inner)
                if matches!(
                    self,
                    Self::Comb
                        | Self::Feedback { .. }
                        | Self::Outputs
                        | Self::Driver { .. }
                        | Self::Callee { .. }
                ) =>
            {
                self.visit(inner, writes, repeated)?
            }
            // Emit records an event in its own buffer, outside the signal image.
            Stmt::Emit(_, args)
                if matches!(self, Self::Outputs | Self::Kernel { .. })
                    && args.iter().all(|e| self.expression(e)) => {}
            _ => return None,
        }
        Some(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn direct_dependencies_cover_only_stored_planes() {
        let source = "module Top(input logic [62:0] a, input bit [60:0] b,
                          output logic [62:0] q);
            assign q = a ^ {2'b00, b};
        endmodule";
        for four_state in [false, true] {
            let sim = crate::Simulation::from_sv_sources(
                vec![(source, std::path::Path::new("planes.sv"))],
                "Top",
            )
            .four_state(four_state)
            .build_interpreter()
            .unwrap();
            let backend = &sim.simulator.backend;
            let plan = backend.direct.as_ref().unwrap();
            // Both declarations occupy eight bytes per plane. In a
            // two-state image the next eight bytes belong to another net.
            for (width, planes) in [(63, if four_state { 2 } else { 1 }), (61, 1)] {
                let signal = *plan.signals.iter().find(|s| s.width == width).unwrap();
                assert_eq!(extent(signal), (signal.offset, 8 * planes));
            }
            // The public layout retains the declared logic type.
            assert!(
                backend
                    .layout
                    .widths
                    .iter()
                    .any(|(a, w)| *w == 63 && backend.layout.is_4states[a])
            );
        }
    }

    #[test]
    fn clock_writes_separate_call_side_effects_from_nba_publication() {
        let expr = |op| Expr {
            op,
            width: 8,
            signed: false,
        };
        let read = |i| expr(Op::Read(i));
        let invoke = |id| {
            expr(Op::Invoke(Box::new(Invocation {
                function: id,
                parameters: vec![2],
                arguments: vec![read(0)],
                references: vec![],
                outputs: vec![],
                dependencies: vec![],
            })))
        };
        let mut functions = HashMap::default();
        functions.insert(
            3,
            Function {
                result: Some(3),
                locals: vec![3],
                body: vec![
                    FunctionStep::Execute(Stmt::Assign(4, read(2))),
                    FunctionStep::Execute(Stmt::Assign(3, read(4))),
                ],
            },
        );
        let body = [Stmt::Block(vec![
            Stmt::If(
                invoke(3),
                vec![Stmt::Active(Box::new(Stmt::Assign(5, read(1))))],
                vec![
                    Stmt::Assign(6, invoke(3)),
                    Stmt::Store(7, invoke(3), 1, read(0)),
                ],
            ),
            Stmt::Emit(0, vec![invoke(3)]),
        ])];
        let (mut active, deferred) = clock_writes(&body, &functions).unwrap();
        active.sort_unstable();
        active.dedup();
        assert_eq!(active, [2, 3, 4, 5]);
        assert_eq!(deferred, [6, 7]);
        // A known write set does not make a call safe to skip.
        assert!(clock_statement(&body[0], &mut Vec::new(), &mut |_, _| {}, false).is_none());
        assert!(clock_writes(&[Stmt::Emit(0, vec![invoke(99)])], &functions).is_none());
        functions
            .get_mut(&3)
            .unwrap()
            .body
            .push(FunctionStep::Execute(Stmt::Assign(4, invoke(3))));
        assert!(clock_writes(&body, &functions).is_none());
    }

    #[test]
    fn packed_path_conversion_preserves_process_write_tracking() {
        use celox_frontend_core::direct::{ContainerMethod, StringMethod};
        let expr = |op| Expr {
            width: 32,
            signed: false,
            op,
        };
        let read = |i| expr(Op::Read(i));
        let path = |value| expr(Op::StringMethod(StringMethod::FromBits, vec![value]));
        let functions = HashMap::default();
        let input = path(read(3));
        assert!(!pure(&input));
        let convert = Action::Assign(4, input);
        assert_eq!(kernel_outputs(&[convert], &functions).unwrap(), [4]);
        // Converting a value must not hide the write made by evaluating it.
        let pop = expr(Op::Container(
            ContainerMethod::Update {
                opcode: celox_heap::containers::DELETE,
                back: false,
                pop: true,
            },
            0,
            vec![read(7)],
        ));
        let mut out = kernel_outputs(&[Action::Assign(5, path(pop))], &functions).unwrap();
        out.sort_unstable();
        assert_eq!(out, [5, 7]);
    }

    #[test]
    fn boxed_queue_records_preserve_receiver_writes() {
        use celox_frontend_core::direct::{ContainerMethod, Field, ObjectMethod};
        let expr = |op| Expr {
            width: 32,
            signed: false,
            op,
        };
        let read = |i| expr(Op::Read(i));
        let field = Field {
            offset: 0,
            width: 32,
            four_state: false,
            nullable: true,
        };
        let object = |method, arg| expr(Op::Object(Box::new(method), vec![arg]));
        let update = |slot, opcode, pop: bool, value| {
            expr(Op::Container(
                ContainerMethod::Update {
                    opcode,
                    back: !pop,
                    pop,
                },
                0,
                vec![read(slot), read(0), value],
            ))
        };
        let boxed = object(
            ObjectMethod::Box {
                size: 4,
                fields: vec![(field, None)],
            },
            read(2),
        );
        let pop = update(4, celox_heap::containers::DELETE, true, read(1));
        let loaded = object(ObjectMethod::Load(field), pop);
        let actions = [
            Action::Eval(update(3, celox_heap::containers::INSERT, false, boxed)),
            Action::Eval(loaded.clone()),
            Action::Assign(5, expr(Op::String(b"init.hex".to_vec()))),
        ];
        let functions = HashMap::default();
        let mut outputs = kernel_outputs(&actions, &functions).unwrap();
        outputs.sort_unstable();
        assert_eq!(outputs, [3, 4, 5]);
        assert!(!pure(&loaded));
        assert!(explicit_probe(&object(ObjectMethod::Load(field), read(4))));
        assert!(!explicit_probe(&loaded));
        let store = expr(Op::Object(
            Box::new(ObjectMethod::Store(field)),
            vec![read(2), read(1), read(6)],
        ));
        assert!(!explicit_probe(&store));
        assert!(kernel_outputs(&[Action::Eval(store)], &functions).is_none());
    }

    #[test]
    fn nested_driver_calls_publish_their_private_words_across_branches() {
        let mut source = String::from(
            "module Top(input logic sel, input logic [7:0] a,output wire [7:0] q);
            function [7:0] inc(input logic [7:0] v);
                reg [7:0] tmp;
                begin
                    case(v[0])
                       1'b0: tmp=v+1;
                       default: tmp=v-1;
                    endcase
                    inc=tmp;
                end
            endfunction
            function [7:0] flip(input logic [7:0] v);
                reg [7:0] tmp;
                begin
                    case(v[7])
                       1'b1: tmp=v;
                       default: tmp=~v;
                    endcase
                    flip=tmp;
                end
            endfunction
            function [7:0] choose(input logic take,input logic [7:0] val);
                reg [7:0] result;
                begin
                    if(take) result=inc(val);
                    else result=flip(val);
                    choose=result;
                end
            endfunction
            assign q=choose(sel,a);",
        );
        for i in 0..96 {
            source.push_str(&format!("wire [7:0] w{i}=~a;"));
        }
        source.push_str("endmodule");
        let mut sim = crate::Simulation::from_sv_sources(
            vec![(source.as_str(), std::path::Path::new("nested-call.sv"))],
            "Top",
        )
        .four_state(true)
        .build_interpreter()
        .unwrap();
        {
            let program = sim.simulator.backend.direct.as_ref().unwrap();
            let driver = program
                .comb
                .iter()
                .position(|s| {
                    matches!(
                        s,
                        Stmt::Assign(
                            _,
                            Expr {
                                op: Op::Invoke(_),
                                ..
                            }
                        )
                    )
                })
                .unwrap();
            let entry = program.cache.entries[driver]
                .as_ref()
                .expect("bounded nested calls");
            assert!(entry.self_read && !entry.always);
            let mut functions = 0;
            for f in program.functions.values() {
                let result = f.result.unwrap();
                let word = program.signals[result].offset / 8;
                assert!(
                    program.cache.outputs[entry.outputs.clone()]
                        .iter()
                        .any(|&i| program.cache.words[i].index == word)
                );
                functions += 1;
            }
            assert_eq!(functions, 3);
        }
        let (a, sel, q) = (sim.signal("a"), sim.signal("sel"), sim.signal("q"));
        sim.simulator.set(a, 0x02u8);
        sim.simulator.set(sel, 0u8);
        sim.run_until(1).unwrap();
        assert_eq!(sim.get(q), 0xfdu8.into());
        let cp = sim.checkpoint().unwrap();
        sim.simulator.set(sel, 1u8);
        sim.run_until(2).unwrap();
        assert_eq!(sim.get(q), 0x03u8.into());
        sim.restore(&cp).unwrap();
        sim.simulator.set(a, 0x18u8);
        sim.run_until(3).unwrap();
        assert_eq!(sim.get(q), 0xe7u8.into());
    }

    #[test]
    fn process_writes_follow_all_control_paths_and_implicit_updates() {
        use celox_frontend_core::direct::ContainerMethod;
        let expr = |op| Expr {
            width: 32,
            signed: false,
            op,
        };
        let read = |i| expr(Op::Read(i));
        let update = expr(Op::Container(
            ContainerMethod::Update {
                opcode: celox_heap::containers::SET,
                back: false,
                pop: false,
            },
            0,
            // Receiver, index, value, and the counter for a waiting ref.
            vec![read(12), read(13), read(14), read(15)],
        ));
        let length = expr(Op::Container(
            ContainerMethod::Call(celox_heap::containers::LEN),
            0,
            vec![read(1)],
        ));
        let mut functions = HashMap::default();
        functions.insert(
            4,
            Function {
                result: Some(4),
                locals: vec![8],
                body: vec![
                    FunctionStep::If(
                        length.clone(),
                        vec![FunctionStep::Execute(Stmt::Assign(4, read(2)))],
                        vec![FunctionStep::Case(
                            read(3),
                            vec![(
                                vec![update],
                                vec![FunctionStep::Execute(Stmt::Assign(6, read(7)))],
                            )],
                            vec![FunctionStep::Execute(Stmt::Store(10, read(3), 1, read(7)))],
                        )],
                    ),
                    FunctionStep::Return,
                ],
            },
        );
        let call = expr(Op::Invoke(Box::new(Invocation {
            function: 4,
            parameters: vec![2],
            arguments: vec![length.clone()],
            references: vec![],
            outputs: vec![],
            dependencies: vec![],
        })));
        let actions = [
            Action::LevelWait(0),
            Action::Pending(1),
            Action::Probe(9, call),
            Action::Yield,
            Action::Assign(
                11,
                expr(Op::TimeFormat(
                    false,
                    vec![read(0), read(2), read(3), read(7), read(13)],
                )),
            ),
        ];
        let mut outputs = kernel_outputs(&actions, &functions).unwrap();
        outputs.sort_unstable();
        outputs.dedup();
        assert_eq!(outputs, [2, 4, 6, 8, 9, 10, 11, 12, 15]);
        assert!(!pure(&length));
        // An unknown store, even inside a conditional path, prevents
        // the process from claiming that its write set is complete.
        let body = functions.get_mut(&4).unwrap();
        body.body.push(FunctionStep::If(
            read(3),
            vec![],
            vec![FunctionStep::Execute(Stmt::Assign(
                4,
                expr(Op::Container(
                    ContainerMethod::Update {
                        opcode: celox_heap::containers::SET,
                        back: false,
                        pop: false,
                    },
                    0,
                    vec![length, read(13), read(14)],
                )),
            ))],
        ));
        assert!(kernel_outputs(&actions, &functions).is_none());
    }

    #[test]
    fn process_writes_include_container_receivers_and_callee_stores() {
        use celox_frontend_core::direct::{ContainerMethod, ObjectMethod};
        let expr = |op| Expr {
            width: 32,
            signed: false,
            op,
        };
        let read = |i| expr(Op::Read(i));
        let update = |receiver| {
            expr(Op::Container(
                ContainerMethod::Update {
                    opcode: celox_heap::containers::SET,
                    back: false,
                    pop: false,
                },
                0,
                vec![receiver, read(3), read(4)],
            ))
        };
        let get = expr(Op::Container(
            ContainerMethod::Element { fixed_row: false },
            0,
            vec![read(2), read(3)],
        ));
        let random = expr(Op::Object(
            Box::new(ObjectMethod::Random { range: false }),
            vec![],
        ));
        let mut functions = HashMap::default();
        functions.insert(
            5,
            Function {
                locals: vec![9],
                result: Some(5),
                body: vec![
                    FunctionStep::Execute(Stmt::Assign(5, random.clone())),
                    FunctionStep::Execute(Stmt::Assign(7, read(6))),
                    FunctionStep::Return,
                ],
            },
        );
        let mut call = Invocation {
            function: 5,
            parameters: vec![6],
            arguments: vec![get.clone()],
            references: vec![],
            outputs: vec![],
            dependencies: vec![],
        };
        let invoke = |call: Invocation| expr(Op::Invoke(Box::new(call)));
        let actions = [
            Action::Eval(update(read(1))),
            Action::Assign(8, get.clone()),
            Action::Nonblocking(
                10,
                Sample::Dynamic(Box::new(invoke(call.clone()))),
                32,
                get.clone(),
                Sample::Fixed(0),
                None,
                None,
            ),
        ];
        let mut outputs = kernel_outputs(&actions, &functions).unwrap();
        outputs.sort_unstable();
        outputs.dedup();
        assert_eq!(outputs, [1, 5, 6, 7, 8, 9]);
        // Only the process write index may admit these effects.
        assert!(!pure(&random) && !pure(&get) && !pure(&update(read(1))));
        assert!(kernel_outputs(&[Action::Eval(update(get))], &functions).is_none());
        let run = |c| kernel_outputs(&[Action::Eval(invoke(c))], &functions);
        call.outputs.push((20, read(5)));
        assert!(run(call.clone()).is_none());
        call.outputs.clear();
        functions.get_mut(&5).unwrap().body =
            vec![FunctionStep::Execute(Stmt::Assign(5, invoke(call.clone())))];
        assert!(kernel_outputs(&[Action::Eval(invoke(call))], &functions).is_none());
    }

    #[cfg(hotspot_jit)]
    #[test]
    fn initial_feedback_batches_ignore_dirty_neighbors_and_cover_unaligned_ranges() {
        let mut cache = Cache {
            pending: vec![0; 10],
            ..Default::default()
        };
        for start in 0..64 {
            for len in [32, 33, 63, 64, 65, 256, 511, 512] {
                for pattern in [1, 1 << 63, u64::MAX, 0x0400404000000180, 0] {
                    cache.pending.fill(pattern);
                    let range = start..start + len;
                    let mut bits = 0;
                    for index in range.clone() {
                        if pattern & (1u64 << (index % 64)) != 0 {
                            bits |= 1u64 << ((index - start) / 8);
                        }
                    }
                    assert_eq!(cache.feedback_mask(range, 8), bits);
                }
            }
        }
    }

    #[test]
    fn completing_feedback_preserves_neighboring_pending_drivers() {
        for start in 0..64 {
            for len in [1, 2, 63, 64, 65, 129, 192, 512] {
                let mut words = [u64::MAX; 10];
                let mut expected = words;
                for i in start..start + len {
                    expected[i / 64] &= !(1u64 << (i % 64));
                }
                retire(&mut words, start..start + len);
                assert_eq!(words, expected);
            }
        }
    }

    #[test]
    fn process_writes_track_only_active_outputs_before_nba_publication() {
        // Both buses feed the snapshot. The process increments a
        // immediately and queues two overlapping delayed updates
        // to q. Other waiters enable the per-process activity index.
        let mut src = String::from(
            "`timescale 1ns/1ns
            module tb;
            bit clk, idle;
            bit [15:0] sink;
            logic [63:0] a = 0, q = 0;
            wire [63:0] copy_a = a, copy_q = q;
            bit [7:0] observed;
            always @(clk) begin
                a = a + 1;
                q <= #2 a;
                q[7:4] <= #2 4'b1xz0;
            end
            always @(copy_q) observed = observed + 1;
            initial #2 clk = 1;",
        );
        for i in 0..128 {
            src.push_str(&format!("wire w{i} = ~idle;"));
        }
        for i in 0..16 {
            src.push_str(&format!(
                "initial begin @(posedge idle); sink[{i}] = 1; end "
            ));
        }
        src.push_str("endmodule");
        let mut sim = crate::Simulation::from_sv_sources(
            vec![(src.as_str(), std::path::Path::new("nba_slots.sv"))],
            "tb",
        )
        .four_state(true)
        .build_interpreter()
        .unwrap();
        let a = sim.signal_layout(sim.signal("a"));
        let q = sim.signal_layout(sim.signal("q"));
        let p = sim.simulator.backend.direct.as_ref().unwrap();
        let id = p
            .kernels
            .iter()
            .position(|k| !k.nonblocking.is_empty())
            .unwrap();
        let cache = &p.cache;
        let writes = cache.processes[id].as_ref().unwrap();
        let active = cache.slots([a]);
        assert!(!active.is_empty());
        assert!(!cache.slots([q]).is_empty());
        assert_eq!(writes.slots, active);
        assert!(!cache.waits.terms().is_empty());

        sim.run_until(3).unwrap();
        assert_eq!(sim.get(sim.signal("copy_a")), 1u8.into());
        assert_eq!(sim.get(sim.signal("copy_q")), 0u8.into());
        let hits = sim.get(sim.signal("observed"));
        let checkpoint = sim.checkpoint().unwrap();
        for _ in 0..2 {
            sim.run_until(5).unwrap();
            assert_eq!(
                sim.get_four_state(sim.signal("copy_q")),
                (0xc1u8.into(), 0x60u8.into())
            );
            assert_eq!(sim.get(sim.signal("observed")), &hits + 1u8);
            sim.restore(&checkpoint).unwrap();
        }
    }

    #[test]
    fn shared_words_notify_only_subscribers_of_the_changed_bits() {
        let prefix = Listener {
            mask: 1,
            block: 0,
            statements: 1,
        };
        let mut listeners = vec![prefix];
        // Interleave two high fanouts with short runs, including
        // subscriptions to several bits in different pending words.
        for i in 0..2048 {
            let mask = match i % 4 {
                0 | 2 => 1 << 63,
                1 => 0x101,
                _ => 1 << (i / 4 % 64),
            };
            listeners.push(Listener {
                mask,
                block: i / 64,
                statements: 1 << (i % 64),
            });
        }
        let original = listeners.clone();
        group_listeners(&mut listeners, 1);
        assert_eq!(listeners[0].mask, 1);
        assert_eq!(listeners[0].statements, 1);
        assert!(listeners.len() < original.len());
        let word = Word {
            index: 0,
            listeners: 1..listeners.len(),
        };
        assert!(word.listeners.len() >= LARGE_FANOUT);
        for delta in (0..64)
            .map(|i| 1 << i)
            .chain([0, 3, 0x8010_0000_0000_0100, u64::MAX])
        {
            let mut expected = [0x40; 32];
            notify(delta, &original[1..], &mut expected);
            let mut pending = [0x40; 32];
            let old = 0x325;
            let mut previous = old;
            word.observe(old ^ delta, &mut previous, &listeners, &mut pending);
            assert_eq!(pending, expected, "delta {delta:#018x}");
            assert_eq!(previous, old ^ delta);
        }
    }

    #[test]
    fn output_tracking_does_not_let_drivers_skip_observable_actions() {
        use celox_frontend_core::direct::{Invocation, StreamPart};

        let expr = |op| Expr {
            width: 8,
            signed: false,
            op,
        };
        let gather = |source| {
            expr(Op::Gather(
                vec![StreamPart {
                    source: Some((0, 0)),
                    width: 8,
                    two_state: false,
                }],
                vec![source],
            ))
        };
        let power = |base| expr(Op::Power(Box::new(base), Box::new(expr(Op::Read(1)))));
        let invoke = || {
            expr(Op::Invoke(Box::new(Invocation {
                function: 0,
                parameters: vec![],
                references: vec![],
                arguments: vec![],
                outputs: vec![],
                dependencies: vec![],
            })))
        };
        let driver = Stmt::OnChange(
            vec![(0, 0, 8)],
            vec![Stmt::Block(vec![
                Stmt::Blocking(Box::new(Stmt::Assign(2, expr(Op::Read(0))))),
                Stmt::If(
                    expr(Op::Read(2)),
                    vec![Stmt::Store(
                        3,
                        power(expr(Op::Read(2))),
                        8,
                        gather(expr(Op::Read(1))),
                    )],
                    vec![Stmt::Parallel(vec![Stmt::Assign(4, expr(Op::Read(0)))])],
                ),
                Stmt::Emit(0, vec![expr(Op::Read(2))]),
            ])],
            None,
        );
        let mut writes = Vec::new();
        assert!(driver_outputs(&driver, &mut writes).is_some());
        assert_eq!(writes, [2, 3, 4]);
        if let Stmt::OnChange(_, body, _) = &driver {
            assert!(statement(&body[0], &mut Vec::new()).is_none());
        }
        // A call anywhere in an operand can write beyond the destinations.
        for unsafe_driver in [
            Stmt::Assign(4, gather(invoke())),
            Stmt::Store(3, power(invoke()), 8, expr(Op::Read(1))),
            Stmt::Blocking(Box::new(Stmt::Assign(2, invoke()))),
            Stmt::If(invoke(), vec![], vec![]),
            Stmt::OnChange(vec![], vec![Stmt::Emit(0, vec![invoke()])], None),
        ] {
            assert!(driver_outputs(&unsafe_driver, &mut Vec::new()).is_none());
        }
    }

    #[test]
    fn comb_dependencies_include_nested_blocking_assignments() {
        let read = |i| Expr {
            width: 8,
            signed: false,
            op: Op::Read(i),
        };
        let stmt = Stmt::Block(vec![
            Stmt::Assign(3, read(0)),
            Stmt::If(
                read(1),
                vec![Stmt::Blocking(Box::new(Stmt::Assign(4, read(3))))],
                vec![Stmt::Store(5, read(2), 8, read(0))],
            ),
        ]);
        let mut outputs = Vec::new();
        comb_statement(&stmt, &mut outputs).unwrap();
        assert_eq!(outputs, [3, 4, 5]);
        let mut reads = Vec::new();
        inputs(&stmt, &mut |input, _| {
            if let Input::Signal(i) = input {
                reads.push(i)
            }
        });
        assert_eq!(reads, [0, 1, 3, 2, 0]);
        let mut active = Vec::new();
        let mut deferred = Vec::new();
        clock_statement(&stmt, &mut active, &mut |i, _| deferred.push(i), true).unwrap();
        assert_eq!(active, [4]);
        assert_eq!(deferred, [3, 5]);
        for inner in [
            Stmt::Emit(0, vec![read(3)]),
            Stmt::OnChange(vec![(0, 0, 8)], vec![Stmt::Assign(1, read(0))], None),
        ] {
            assert!(comb_statement(&Stmt::Blocking(Box::new(inner)), &mut Vec::new()).is_none());
        }
    }

    #[test]
    fn driver_scan_distinguishes_stopping_loops_and_hidden_call_storage() {
        let read = |i| Expr {
            width: 8,
            signed: false,
            op: Op::Read(i),
        };
        let loop_stmt = |progress| Stmt::Loop {
            test: Box::new(LoopTest::Before(read(2))),
            body: vec![Stmt::Blocking(Box::new(Stmt::Assign(3, read(0))))],
            step: vec![Stmt::Assign(2, read(1))],
            progress,
        };
        let scan = |stmt: &Stmt, functions: &HashMap<usize, Function>| {
            let mut writes = Vec::new();
            let mut slots = Vec::new();
            Scan::Driver {
                functions,
                initialized: &mut true,
                stops: &|site| site == 0,
                slots: &mut slots,
            }
            .statement(stmt, &mut |i, _| writes.push(i))?;
            Some((writes, slots))
        };
        let mut functions = HashMap::default();
        let stmt = loop_stmt(Some((2, 0)));
        let (writes, slots) = scan(&stmt, &functions).unwrap();
        assert_eq!(writes, [3, 3, 2, 2]);
        assert_eq!(slots, [2]);
        let mut reads = Vec::new();
        inputs(&stmt, &mut |input, _| {
            if let Input::Signal(i) = input {
                reads.push(i)
            }
        });
        assert_eq!(reads, [2, 0, 1]);
        assert!(statement(&stmt, &mut Vec::new()).is_none());
        assert!(comb_statement(&stmt, &mut Vec::new()).is_none());
        assert!(scan(&loop_stmt(None), &functions).is_some());
        // A deferred or nonfatal event can be emitted again on the next visit.
        assert!(scan(&loop_stmt(Some((2, 1))), &functions).is_none());
        let mut outputs = Vec::new();
        driver_outputs(&stmt, &mut outputs).unwrap();
        assert_eq!(outputs, [3, 2]);

        let call = Invocation {
            function: 7,
            parameters: vec![10],
            arguments: vec![read(0)],
            references: vec![],
            outputs: vec![],
            dependencies: vec![],
        };
        let invoke = |call: Invocation| Expr {
            width: 8,
            signed: false,
            op: Op::Invoke(Box::new(call)),
        };
        let stmt = Stmt::Assign(2, invoke(call.clone()));
        assert!(scan(&stmt, &functions).is_none());
        let assign = |i, e| FunctionStep::Execute(Stmt::Assign(i, e));
        let mut function = Function {
            locals: vec![11],
            result: Some(12),
            body: vec![
                assign(11, read(10)),
                FunctionStep::If(read(11), vec![assign(12, read(11))], vec![]),
            ],
        };
        functions.insert(7, function.clone());
        // If the branch is not taken the function returns its previous result.
        let (writes, slots) = scan(&stmt, &functions).unwrap();
        assert_eq!(writes, [2]);
        assert_eq!(slots, [11, 10, 12]);
        assert!(driver_outputs(&stmt, &mut Vec::new()).is_none());
        assert!(comb_statement(&stmt, &mut Vec::new()).is_none());
        for step in [
            assign(11, read(1)),
            assign(1, read(10)),
            assign(11, invoke(call.clone())),
            FunctionStep::Execute(Stmt::Emit(0, vec![])),
        ] {
            function.body.push(step);
            functions.insert(7, function.clone());
            assert!(scan(&stmt, &functions).is_none());
            function.body.pop();
        }
        functions.insert(7, function);
        let mut copy_out = call;
        copy_out.outputs.push((1, read(12)));
        assert!(scan(&Stmt::Assign(2, invoke(copy_out)), &functions).is_none());
    }

    #[test]
    fn cached_function_wakes_its_consumer_without_disturbing_unrelated_waits() {
        let mut source=String::from(
            "module Top(input bit cold, input bit en, input logic [7:0] d, output wire [7:0] q, output bit seen, output bit [15:0] sink);
             function logic [7:0] hold(input bit set, input logic [7:0] value);
                if (set) hold=value;
             endfunction
             assign q=hold(en,d);
             initial begin @(q); seen=1; end "
        );
        for i in 0..128 {
            source.push_str(&format!("wire w{i}=~cold;"));
        }
        for i in 0..16 {
            source.push_str(&format!("initial begin @(posedge cold); sink[{i}]=1; end "));
        }
        source.push_str("endmodule");
        let mut sim = crate::Simulation::from_sv_sources(
            vec![(source.as_str(), std::path::Path::new("call_wake.sv"))],
            "Top",
        )
        .four_state(true)
        .build_interpreter()
        .unwrap();
        let q = sim.signal_layout(sim.signal("q"));
        let p = sim.simulator.backend.direct.as_mut().unwrap();
        let consumer = p
            .kernels
            .iter()
            .position(|k| {
                k.process
                    .waits
                    .iter()
                    .flatten()
                    .any(|&(i, _)| p.signals[i].offset == q.offset)
            })
            .unwrap();
        let driver = p
            .comb
            .iter()
            .position(|s| {
                matches!(
                    s,
                    Stmt::Assign(
                        _,
                        Expr {
                            op: Op::Invoke(_),
                            ..
                        }
                    )
                )
            })
            .unwrap();
        assert!(p.cache.entries[driver].is_some());
        let n = p.kernels.len();
        assert!((17..=64).contains(&n));
        let mut before = [0];
        assert!(p.cache.waits.take(&mut before, n));
        p.cache.waits.driver(driver);
        let mut pending = [0];
        assert!(p.cache.waits.take(&mut pending, n));
        assert_eq!(pending, [1 << consumer]);
    }

    #[test]
    fn unindexed_operands_block_only_overlapping_frame_words() {
        // The ranges are sorted by start but can overlap and nest. A
        // later reader must still see the first of two stores to word 9.
        let spans = [3..6, 4..5, 5..7, 9..11, 18..22];
        let mut rest = spans.as_slice();
        let exposed: Vec<_> = (1..=24).filter(|i| unindexed_word(&mut rest, *i)).collect();
        assert_eq!(exposed, [3, 4, 5, 6, 9, 10, 18, 19, 20, 21]);
    }

    #[test]
    fn a_slice_must_be_in_range_before_its_call_can_overwrite_a_frame() {
        let signals = [SignalSlot {
            offset: 0,
            width: 256,
            is_4state: true,
            array_layout: None,
        }];
        let expr = |op| Expr {
            op,
            width: 16,
            signed: false,
        };
        let source = || {
            expr(Op::Invoke(Box::new(Invocation {
                function: 2,
                parameters: vec![1],
                arguments: vec![expr(Op::Read(0))],
                references: vec![],
                outputs: vec![],
                dependencies: vec![],
            })))
        };
        let indexed = |pos| Stmt::Store(0, pos, 16, source());
        let literal = |v: u16, mask: u16| expr(Op::Const(v.into(), mask.into()));
        let always = |stmt| {
            assigned_value(&stmt, &signals)
                .is_some_and(|(dst, rhs)| dst == 0 && unconditional_calls(rhs))
        };
        assert!(always(Stmt::Parallel(vec![indexed(literal(0, 0))])));
        assert!(always(Stmt::Block(vec![indexed(literal(240, 0))])));
        assert!(!always(indexed(literal(256, 0))));
        assert!(!always(indexed(literal(0, 1))));
        assert!(!always(indexed(expr(Op::Read(3)))));
        let mut negative = literal(0x80, 0);
        negative.width = 8;
        negative.signed = true;
        assert!(!always(indexed(negative)));
        assert!(!always(Stmt::Parallel(vec![
            indexed(literal(0, 0)),
            indexed(literal(16, 0))
        ])));
    }

    #[test]
    fn overwritten_call_slots_respect_intervening_reads_and_barriers() {
        // One word can contain part of another signal. Only an unobserved
        // overwrite of the same bits before the next reader is redundant.
        let mut uses = [
            (4, 0, 0xffff, 1),
            (4, 1, 0x000f, 0),
            (4, 2, 0x0fff, 1),
            (4, 3, 0xffff, 4),
            (4, 4, 0x00ff, 0),
            (4, 4, 0xffff, 4),
        ];
        trim_overwrites(&mut uses);
        assert_eq!(
            uses.map(|(_, _, m, _)| m),
            [0xf00f, 0xf, 0xfff, 0xff, 0xff, 0xffff]
        );
    }

    #[test]
    fn shared_case_calls_quiesce_and_keep_the_last_frame_visible() {
        shared_case_calls(false, false);
    }

    #[test]
    fn inverted_case_call_quiesces_before_a_second_call() {
        shared_case_calls(true, false);
    }

    #[test]
    fn nested_case_actuals_quiesce_with_a_shared_inner_frame() {
        shared_case_calls(false, true);
    }

    fn shared_case_calls(invert: bool, nested: bool) {
        let mut source = String::from(
            "module Top(input logic sel,input logic [7:0] a,b,output wire [7:0] q,r);
            function [7:0] choose;
                input [7:0] left;
                input [7:0] right;
                input take;
                reg [7:0] result;
                begin
                    case (take)
                        1'b0: result=left;
                        default: result=right;
                    endcase
                    choose=result;
                end
            endfunction
            assign q=choose(a,8'h11,sel);
            assign r=choose(b,8'h22,sel);",
        );
        if nested {
            source = source
                .replace(
                    "assign q=choose(a,",
                    "function [7:0] track(input [7:0] v); track=v; endfunction
                assign q=choose(track(a),",
                )
                .replace("assign r=choose(b,", "assign r=choose(track(b),");
        }
        if invert {
            source = source.replace("q=choose", "q=~choose");
        }
        let expected = |v: u8| if invert { !v } else { v };
        for i in 0..96 {
            source.push_str(&format!("wire [7:0] w{i}=~a;"));
        }
        source.push_str("endmodule");
        let mut sim = crate::Simulation::from_sv_sources(
            vec![(source.as_str(), std::path::Path::new("shared-frame.sv"))],
            "Top",
        )
        .four_state(true)
        .build_interpreter()
        .unwrap();
        let (a, b, sel, q, r) = (
            sim.signal("a"),
            sim.signal("b"),
            sim.signal("sel"),
            sim.signal("q"),
            sim.signal("r"),
        );
        let drivers = {
            let program = sim.simulator.backend.direct.as_ref().unwrap();
            program
                .comb
                .iter()
                .enumerate()
                .filter_map(|(i, s)| {
                    let Stmt::Assign(dst, rhs) = s else {
                        return None;
                    };
                    let value = match &rhs.op {
                        Op::Unary(_, e) => e.as_ref(),
                        _ => rhs,
                    };
                    let Op::Invoke(call) = &value.op else {
                        return None;
                    };
                    Some((i, program.signals[*dst], program.signals[call.function]))
                })
                .collect::<Vec<_>>()
        };
        assert_eq!(drivers.len(), 2);
        assert_eq!(drivers[0].2.offset, drivers[1].2.offset);
        sim.simulator.set(a, 0x31u8);
        sim.simulator.set(b, 0x42u8);
        sim.simulator.set(sel, 0u8);
        sim.run_until(1).unwrap();
        assert_eq!(sim.get(q), expected(0x31).into());
        assert_eq!(sim.get(r), 0x42u8.into());
        let cp = sim.checkpoint().unwrap();
        for (t, v) in [(2, 0x56u8), (3, 0x73u8)] {
            if t == 3 {
                sim.restore(&cp).unwrap();
            }
            sim.simulator.set(a, v);
            sim.run_until(t).unwrap();
            assert_eq!(sim.get(q), expected(v).into());
            assert_eq!(sim.get(r), 0x42u8.into());
            // Publishing a changed result can schedule the producer itself.
            // An idle pass must consume that work without ping-ponging.
            sim.simulator.eval_comb().unwrap();
            let backend = &sim.simulator.backend;
            assert_eq!(backend.get(drivers[1].2), backend.get(drivers[1].1));
            let program = backend.direct.as_ref().unwrap();
            let first = drivers[0].0;
            assert_eq!(program.cache.next(first, first + 1), None);
        }
    }

    #[test]
    fn static_case_temporary_is_an_input_and_output_of_its_driver() {
        let mut source = String::from(
            "module Top(input logic sel,input logic [7:0] a,b,output wire [7:0] q);
            function [7:0] choose;
                input [7:0] left;
                input [7:0] right;
                input take;
                reg [7:0] result;
                begin
                    case (take)
                        1'b0: result=left;
                        default: result=right;
                    endcase
                    choose=result;
                end
            endfunction
            assign q=choose(a,b,sel);",
        );
        for i in 0..96 {
            source.push_str(&format!("wire [7:0] w{i}=~a;"));
        }
        source.push_str("endmodule");
        let mut sim = crate::Simulation::from_sv_sources(
            vec![(source.as_str(), std::path::Path::new("case-temp.sv"))],
            "Top",
        )
        .four_state(true)
        .build_interpreter()
        .unwrap();
        let (a, b, sel, q) = (
            sim.signal("a"),
            sim.signal("b"),
            sim.signal("sel"),
            sim.signal("q"),
        );
        {
            let program = sim.simulator.backend.direct.as_ref().unwrap();
            let (driver, call) = program
                .comb
                .iter()
                .enumerate()
                .find_map(|(i, s)| match s {
                    Stmt::Assign(
                        _,
                        Expr {
                            op: Op::Invoke(call),
                            ..
                        },
                    ) => Some((i, call)),
                    _ => None,
                })
                .unwrap();
            let entry = program.cache.entries[driver]
                .as_ref()
                .expect("bounded call");
            assert!(entry.self_read && !entry.always);
            let f = &program.functions[&call.function];
            let mut writes = Vec::new();
            for step in &f.body {
                step.accesses(&mut |_| {}, &mut |i| writes.push(i));
            }
            let temp = writes
                .into_iter()
                .find(|&i| {
                    Some(i) != f.result && !call.parameters.contains(&i) && !f.locals.contains(&i)
                })
                .unwrap();
            let word = program.signals[temp].offset / 8;
            assert!(
                program.cache.outputs[entry.outputs.clone()]
                    .iter()
                    .any(|&i| program.cache.words[i].index == word)
            );
        }
        sim.simulator.set(a, 0x37u8);
        sim.simulator.set(b, 0xa5u8);
        sim.simulator.set(sel, 0u8);
        sim.run_until(1).unwrap();
        assert_eq!(sim.get(q), 0x37u8.into());
        let cp = sim.checkpoint().unwrap();
        sim.simulator.set(sel, 1u8);
        sim.run_until(2).unwrap();
        assert_eq!(sim.get(q), 0xa5u8.into());
        sim.restore(&cp).unwrap();
        sim.simulator.set(a, 0x66u8);
        sim.run_until(3).unwrap();
        assert_eq!(sim.get(q), 0x66u8.into());
    }

    #[test]
    fn driver_scan_keeps_function_results_across_calls_and_restore() {
        let mut source = String::from(
            "module Top(input bit en,input logic [7:0] d,output wire [7:0] q,r);
                function logic [7:0] hold(input bit set,input logic [7:0] value);
                    if(set) hold=value;
                endfunction
                function automatic logic [7:0] echo(input logic [7:0] value);
                    repeat(2) echo=value;
                endfunction
                assign q=hold(en,d);
                assign r=echo(d);",
        );
        for i in 0..96 {
            source.push_str(&format!("wire [7:0] w{i}=~d;"));
        }
        source.push_str("endmodule");
        let mut sim = crate::Simulation::from_sv_sources(
            vec![(source.as_str(), std::path::Path::new("functions.sv"))],
            "Top",
        )
        .four_state(true)
        .build_interpreter()
        .unwrap();
        let (en, d, q, r) = (
            sim.signal("en"),
            sim.signal("d"),
            sim.signal("q"),
            sim.signal("r"),
        );
        {
            let program = sim.simulator.backend.direct.as_ref().unwrap();
            let mut found = 0;
            for (i, s) in program.comb.iter().enumerate() {
                if let Stmt::Assign(
                    _,
                    Expr {
                        op: Op::Invoke(_), ..
                    },
                ) = s
                {
                    let entry = program.cache.entries[i].as_ref().unwrap();
                    assert!(entry.self_read && !entry.always);
                    found += 1;
                }
            }
            assert_eq!(
                found,
                2,
                "{:?}",
                program.comb.iter().take(3).collect::<Vec<_>>()
            );
        }
        sim.simulator.set(en, 1u8);
        sim.simulator.set(d, 65u8);
        sim.run_until(1).unwrap();
        assert_eq!(sim.get(q), 65u8.into());
        let saved = sim.checkpoint().unwrap();
        for value in [0u8, 0xff] {
            sim.simulator.set(en, 0u8);
            sim.simulator.set(d, value);
            sim.run_until(2).unwrap();
            assert_eq!(sim.get(q), 65u8.into());
            assert_eq!(sim.get(r), value.into());
            sim.simulator.set(en, 1u8);
            sim.run_until(3).unwrap();
            assert_eq!(sim.get(q), value.into());
            sim.restore(&saved).unwrap();
        }
    }

    #[test]
    fn cached_feedback_calls_cannot_carry_static_state_between_activations() {
        let read = |i| Expr {
            width: 2,
            signed: false,
            op: Op::Read(i),
        };
        let call = Invocation {
            function: 7,
            parameters: vec![8],
            arguments: vec![read(2)],
            references: vec![],
            outputs: vec![],
            dependencies: vec![],
        };
        let stmt = Stmt::Assign(
            3,
            Expr {
                width: 2,
                signed: false,
                op: Op::Invoke(Box::new(call.clone())),
            },
        );
        let assign = |i, j| FunctionStep::Execute(Stmt::Assign(i, read(j)));
        let store = |i| {
            FunctionStep::Execute(Stmt::Store(
                7,
                Expr {
                    width: 32,
                    signed: false,
                    op: Op::Const(0u8.into(), 0u8.into()),
                },
                1,
                Expr {
                    width: 1,
                    signed: false,
                    op: Op::Select(Box::new(read(i)), 0),
                },
            ))
        };
        let scan = |body| {
            let mut functions = HashMap::default();
            functions.insert(
                7,
                Function {
                    locals: vec![],
                    result: Some(7),
                    body,
                },
            );
            let mut hidden = Vec::new();
            let mut outputs = Vec::new();
            Scan::Feedback {
                functions: &functions,
                hidden: &mut hidden,
            }
            .statement(&stmt, &mut |i, _| outputs.push(i))?;
            Some((outputs, hidden))
        };
        assert_eq!(
            scan(vec![assign(7, 8), store(8)]),
            Some((vec![3], vec![8, 7]))
        );
        // A partial write alone can retain a previous result. Reads of
        // static data and writes outside the result are not reusable.
        for body in [
            vec![store(8)],
            vec![assign(7, 7)],
            vec![assign(7, 9)],
            vec![assign(7, 8), assign(9, 8)],
            vec![assign(7, 8), store(7)],
        ] {
            assert!(scan(body).is_none());
        }
        assert!(hidden_disjoint(std::slice::from_ref(&stmt), &[8, 7]));
        assert!(!hidden_disjoint(
            &[stmt.clone(), Stmt::Assign(4, read(7))],
            &[8, 7]
        ));
        assert!(!hidden_disjoint(&[stmt, Stmt::Assign(8, read(4))], &[8, 7]));
    }

    #[test]
    fn repeating_feedback_only_checks_possible_outputs() {
        // This group must keep running. A producer can pulse and
        // return to the same final value. The pending bit of another
        // group must survive, and its snapshot must stay untouched.
        let mut cache = Cache {
            words: (0..3)
                .map(|index| Word {
                    index,
                    listeners: index..index + 1,
                })
                .collect(),
            listeners: (0..3)
                .map(|i| Listener {
                    mask: u64::MAX,
                    block: 0,
                    statements: 1 << (i + 4),
                })
                .collect(),
            entries: vec![
                Some(Entry {
                    outputs: 0..2,
                    always: true,
                    self_read: false,
                }),
                Some(Entry {
                    outputs: 2..3,
                    always: false,
                    self_read: true,
                }),
                None,
            ],
            outputs: vec![0, 1, 1],
            previous: vec![0, 0, 0],
            pending: vec![7],
            runs: std::iter::once(0..3).collect(),
            ..Cache::default()
        };
        let mut memory = MemoryImage::zeroed(3);
        // A changed payload, a changed X/Z mask, and a canary for
        // an unrelated word. Two drivers share the mask word.
        memory.as_mut_slice().copy_from_slice(&[1, 4, 8]);
        cache.refresh_group(0..2, &memory);
        assert_eq!(cache.previous, [1, 4, 0]);
        assert_eq!(cache.pending, [7 | 16 | 32]);
        cache.pending[0] = 7;
        cache.refresh_group(0..2, &memory);
        assert_eq!(cache.pending, [7]);
        // A driver with unknown writes can also touch the canary.
        memory.as_mut_slice()[1] = 0;
        cache.refresh_group(1..3, &memory);
        assert_eq!(cache.previous, [1, 0, 8]);
        assert_eq!(cache.pending, [7 | 32 | 64]);
    }

    #[test]
    fn inverted_wide_memory_reads_compare_each_lane_after_a_restore() {
        // The memory exceeds the driver's subscription budget. Include a
        // partial final word and change a bit beyond the first two lanes.
        let mut source = String::from(
            "module Top(output wire [134:0] q);
                timeunit 1ps; timeprecision 1ps;
                logic [134:0] mem [0:255];
                logic [8:0] addr;
                assign q = ~mem[addr];
                initial begin
                    addr=7;
                    mem[7]='0;
                    mem[8]='1;
                    #2; mem[7][132]=1;
                    #2; mem[7][67:66]=2'bzx;
                    #2; addr=8;
                    #2; addr=256;
                end",
        );
        for i in 0..96 {
            source.push_str(&format!(" wire [8:0] w{i}=~addr;"));
        }
        source.push_str("endmodule");
        for four in [true, false] {
            let mut sim = crate::Simulation::from_sv_sources(
                vec![(source.as_str(), std::path::Path::new("wide-read.sv"))],
                "Top",
            )
            .four_state(four)
            .build_interpreter()
            .unwrap();
            let q = sim.signal("q");
            let q_slot = sim.signal_layout(q);
            let full = low_mask(135);
            sim.run_until(1).unwrap();
            let cp = sim.checkpoint().unwrap();
            assert_eq!(sim.get_four_state(q), (full.clone(), 0u8.into()));
            {
                let plan = sim.simulator.backend.direct.as_ref().unwrap();
                assert!(
                    plan.cache
                        .memory_reads
                        .values()
                        .any(|r| r.target.offset == q_slot.offset && r.previous.is_some())
                );
            }
            let changed = &full ^ (BigUint::from(1u8) << 132usize);
            sim.run_until(3).unwrap();
            assert_eq!(sim.get_four_state(q), (changed.clone(), 0u8.into()));
            sim.run_until(5).unwrap();
            let mask = if four {
                BigUint::from(3u8) << 66usize
            } else {
                BigUint::zero()
            };
            assert_eq!(sim.get_four_state(q), (changed.clone(), mask));
            sim.run_until(7).unwrap();
            assert_eq!(sim.get_four_state(q), (0u8.into(), 0u8.into()));
            sim.run_until(9).unwrap();
            assert_eq!(
                sim.get_four_state(q),
                (full.clone(), if four { full.clone() } else { 0u8.into() })
            );
            sim.restore(&cp).unwrap();
            sim.run_until(3).unwrap();
            assert_eq!(sim.get_four_state(q), (changed, 0u8.into()));
        }
    }

    #[test]
    fn pending_drivers_match_a_bit_scan_across_idle_runs() {
        let mut cache = Cache {
            pending: vec![0; 67],
            ..Default::default()
        };
        let live = [
            0,
            6,
            63,
            64,
            127,
            18 * 64,
            18 * 64 + 4,
            51 * 64 - 1,
            66 * 64 + 7,
        ];
        for index in live {
            cache.pending[index / 64] |= 1 << (index % 64);
        }
        let original = cache.pending.clone();
        for end in [
            0,
            6,
            64,
            126,
            127,
            128,
            18 * 64,
            18 * 64 + 1,
            51 * 64,
            66 * 64 + 7,
            67 * 64,
        ] {
            for cursor in 0..=end {
                let expected = live.into_iter().find(|&i| (cursor..end).contains(&i));
                assert_eq!(cache.next(cursor, end), expected, "{cursor}..{end}");
            }
        }
        assert_eq!(cache.pending, original);
        cache.pending.fill(0);
        assert_eq!(cache.next(3, 67 * 64), None);
        cache.pending.clear();
        assert_eq!(cache.next(3, 10), Some(3));
        assert_eq!(cache.next(10, 10), None);
    }

    #[test]
    fn repeated_writes_recheck_length_and_colliding_offsets() {
        // A single table slot forces eviction on each distinct range.
        let mut cache = Cache {
            recent_writes: vec![WriteRange::default()],
            words: (0..16)
                .map(|index| Word {
                    index,
                    listeners: 0..0,
                })
                .collect(),
            ..Cache::default()
        };
        for (offset, len, expected) in [
            (7, 1, &[0][..]),
            (7, 2, &[0, 1][..]),
            (7, 2, &[0, 1][..]),
            (71, 2, &[8, 9][..]),
            (7, 2, &[0, 1][..]),
            (7, 0, &[][..]),
        ] {
            cache.dirty.clear();
            cache.track_range(offset, len);
            assert_eq!(cache.dirty, expected);
        }
    }
    #[test]
    fn subscriptions_wake_only_for_selected_bits_across_words_and_strides() {
        let signal = SignalSlot {
            offset: 0,
            width: 13 * 8,
            is_4state: true,
            array_layout: Some(celox_runtime::SignalArrayLayout {
                element_width: 13,
                element_count: 8,
                element_stride: 2,
                plane_size: 16,
            }),
        };
        let bits = selected_bits(signal, Some((3 * 13 + 11, 5))).unwrap();
        assert_eq!(bits, 59..67);
        assert_eq!(subscription_mask(0, &bits), (0x1fu64 << 59).to_le());
        assert_eq!(subscription_mask(1, &bits), 7u64.to_le());
        assert_eq!(subscription_mask(2, &(129..130)), 2u64.to_le());
        assert_eq!(subscription_mask(1, &(0..128)), u64::MAX);
        assert_eq!(selected_bits(signal, Some((103, 2))), None);
    }

    #[test]
    fn selected_inputs_preserve_gaps_and_bound_large_permutations() {
        let select = |lsb| Expr {
            width: 1,
            signed: false,
            op: Op::Select(
                Box::new(Expr {
                    width: 8192,
                    signed: false,
                    op: Op::Read(0),
                }),
                lsb,
            ),
        };
        let group = Stmt::Parallel(
            (0..4608)
                .rev()
                .map(|bit| {
                    Stmt::Store(
                        1,
                        Expr {
                            width: 32,
                            signed: false,
                            op: Op::Const(((bit * 7) as u64).into(), Default::default()),
                        },
                        1,
                        select(bit),
                    )
                })
                .collect(),
        );
        let stmt = Stmt::If(
            select(6123),
            vec![group],
            vec![Stmt::Assign(2, select(1024))],
        );
        let mut reads = Vec::new();
        inputs(&stmt, &mut |source, range| {
            let Input::Signal(id) = source else { panic!() };
            reads.push((id, range));
        });
        reads.sort_unstable();
        reads.dedup_by(merge_ranges);
        assert_eq!(reads, [(0, Some((0, 4608))), (0, Some((6123, 1)))]);
        reads.extend([(0, None), (1, Some((0, 1)))]);
        reads.sort_unstable();
        reads.dedup_by(merge_ranges);
        assert_eq!(reads, [(0, None), (1, Some((0, 1)))]);
    }

    #[test]
    fn unchanged_gates_retire_only_indexed_visits() {
        let indexed = |always| {
            Some(Entry {
                outputs: 0..0,
                self_read: true,
                always,
            })
        };
        let mut cache = Cache {
            entries: vec![None, indexed(true), indexed(false)],
            pending: vec![7],
            ..Cache::default()
        };
        for i in 0..3 {
            cache.unchanged(i);
        }
        assert_eq!(cache.pending, [3]);
        assert_eq!(cache.next(2, 3), None);
        let word = Word {
            index: 0,
            listeners: 0..1,
        };
        let subscription = [Listener {
            mask: 8,
            block: 0,
            statements: 4,
        }];
        let mut old = 0;
        word.observe(4, &mut old, &subscription, &mut cache.pending);
        assert_eq!(cache.next(2, 3), None);
        word.observe(12, &mut old, &subscription, &mut cache.pending);
        assert_eq!(cache.next(2, 3), Some(2));
    }

    #[test]
    fn pack_sequential_slices_preserves_dependencies_and_original_bit_order() {
        let signal = |offset, width| SignalSlot {
            offset,
            width,
            is_4state: true,
            array_layout: None,
        };
        let signals = [
            signal(8, 16),
            signal(5, 8),
            signal(9, 8),
            signal(11, 8),
            signal(12, 8),
        ];
        let store = |bit: u8, src| {
            Stmt::Store(
                0,
                Expr {
                    width: 32,
                    signed: false,
                    op: Op::Const(bit.into(), Default::default()),
                },
                8,
                Expr {
                    width: 8,
                    signed: false,
                    op: if src == 0 {
                        Op::Select(
                            Box::new(Expr {
                                width: 16,
                                signed: false,
                                op: Op::Read(0),
                            }),
                            0,
                        )
                    } else {
                        Op::Read(src)
                    },
                },
            )
        };
        let parts = |src| vec![store(0, 1), store(8, src)];
        let mut independent = Stmt::Block(parts(4));
        pack(&mut independent, &signals, |_| false).unwrap();
        let Stmt::Assign(
            0,
            Expr {
                op: Op::Concat(fields),
                ..
            },
        ) = independent
        else {
            panic!("expected a packed assignment");
        };
        assert!(matches!(
            fields.as_slice(),
            [
                Expr {
                    op: Op::Read(4),
                    ..
                },
                Expr {
                    op: Op::Read(1),
                    ..
                }
            ]
        ));
        for src in [0, 2, 3] {
            let mut dependent = Stmt::Block(parts(src));
            assert!(pack(&mut dependent, &signals, |_| false).is_none());
            assert!(matches!(dependent, Stmt::Block(_)));
        }
        assert!(pack(&mut Stmt::Block(parts(4)), &signals, |_| true).is_none());
        assert!(pack(&mut Stmt::Parallel(parts(2)), &signals, |_| false).is_some());
    }

    #[test]
    fn watched_scatter_requires_disjoint_constant_positions() {
        let literal = |n: u64| Expr {
            width: 128,
            signed: false,
            op: Op::Const(n.into(), Default::default()),
        };
        let store = |pos, width| Stmt::Store(7, pos, width, literal(0));
        for group in [Stmt::Parallel, Stmt::Block] {
            let disjoint = |pos| {
                disjoint_scatter(&group(vec![
                    store(literal(10), 3),
                    store(literal(0), 6),
                    store(pos, 4),
                ]))
            };
            assert!(disjoint(literal(6)));
            assert!(!disjoint(literal(5)));
            assert!(!disjoint(literal(7)));
            assert!(!disjoint(Expr {
                op: Op::Read(2),
                ..literal(6)
            }));
            assert!(!disjoint(Expr {
                op: Op::Const(6u8.into(), 1u8.into()),
                ..literal(6)
            }));
            assert!(!disjoint(Expr {
                width: 4,
                signed: true,
                ..literal(15)
            }));
            assert!(!disjoint_scatter(&group(vec![
                store(literal(0), 1),
                Stmt::Store(8, literal(1), 1, literal(1)),
            ])));
        }
    }
}
