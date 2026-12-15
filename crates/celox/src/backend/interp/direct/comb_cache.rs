//! Track changes once per storage word, then visit affected statements in
//! program order. A snapshot at each pass boundary also catches host writes,
//! checkpoint restores, and writes made by other execution engines.
use super::*;

#[derive(Default)]
pub(super) struct Cache {
    pending: Vec<u64>,
    copies: Vec<Option<ScalarCopy>>,
    entries: Vec<Option<Entry>>,
    outputs: Vec<usize>,
    words: Vec<Word>,
    previous: Vec<u64>,
    runs: Vec<std::ops::Range<usize>>,
    listeners: Vec<Listener>,
    indexed_feedback: Vec<bool>,
}

// Repeated clock and input-port wiring is common in flattened designs.
// Resolve the two byte offsets once, but keep the original driver order
// and separate storage for host access, waveforms, and checkpoints.
struct ScalarCopy {
    counters: Option<Box<celox_runtime::timing::CountedRefs>>,
    source: usize,
    target: usize,
    // One snapshot word covers most scalar stores, including their mask.
    output: Option<std::num::NonZeroUsize>,
    four_state: bool,
}

impl ScalarCopy {
    fn bind(
        stmt: &Stmt,
        signals: &[SignalRef],
        observer: &Observer,
        four_state: bool,
    ) -> Option<Self> {
        let Stmt::Assign(i, expr) = stmt else {
            return None;
        };
        let Op::Read(j) = expr.op else { return None };
        let source = signals[j];
        let target = signals[*i];
        if expr.width != 1
            || source.width != 1
            || target.width != 1
            || source.array_layout.is_some()
            || target.array_layout.is_some()
            || four_state && source.is_4state != target.is_4state
            // Gated and slice observers need the full assignment observer.
            || observer.needs_service(*i)
        {
            return None;
        }
        Some(Self {
            counters: observer.counters(*i).map(Box::new),
            source: source.offset,
            target: target.offset,
            output: None,
            four_state: four_state && target.is_4state,
        })
    }
}

// The byte range of a constant select within one storage plane.
// Unpacked elements can have padding between them.
fn selected_bytes(stmt: &Stmt, index: usize, s: SignalRef) -> Option<std::ops::Range<usize>> {
    let Stmt::Assign(_, rhs) = stmt else {
        return None;
    };
    let Op::Select(base, lsb) = &rhs.op else {
        return None;
    };
    let end = lsb.checked_add(rhs.width)?;
    if !matches!(base.op, Op::Read(id) if id == index) || rhs.width == 0 || end > s.width {
        return None;
    }
    let Some(layout) = s.array_layout else {
        return Some(lsb / 8..end.div_ceil(8));
    };
    let first = lsb / layout.element_width;
    let last = end.div_ceil(layout.element_width);
    (last <= layout.element_count)
        .then(|| first * layout.element_stride..last * layout.element_stride)
}

// A repeated write to a watched signal can produce a pulse even if the
// final value stays unchanged. A parallel scatter samples every RHS first,
// so disjoint constant slices of one destination cannot do that.
fn disjoint_scatter(stmt: &Stmt) -> bool {
    let Stmt::Parallel(parts) = stmt else {
        return false;
    };
    let Some(Stmt::Store(target, ..)) = parts.first() else {
        return false;
    };
    scatter_ranges(parts, *target).is_some()
}

// Return disjoint lanes in bit order, retaining the source order index.
fn scatter_ranges(parts: &[Stmt], target: usize) -> Option<Vec<(usize, usize, usize)>> {
    let mut ranges = Vec::with_capacity(parts.len());
    for (index, part) in parts.iter().enumerate() {
        let Stmt::Store(id, pos, width, _) = part else {
            return None;
        };
        let Op::Const(value, mask) = &pos.op else {
            return None;
        };
        if *id != target
            || !mask.is_zero()
            || pos.width == 0
            || pos.signed && value.bit(pos.width as u64 - 1)
        {
            return None;
        }
        let start = value.to_usize()?;
        ranges.push((start, start.checked_add(*width)?, index));
    }
    ranges.sort_unstable();
    ranges
        .windows(2)
        .all(|w| w[0].1 <= w[1].0)
        .then_some(ranges)
}

// Publish a complete parallel assignment to a narrow packed signal with
// one store. Preserve the original stores for watched destinations and
// expressions whose evaluation order matters, including captured indices.
pub(super) fn pack(stmt: &mut Stmt, signals: &[SignalRef], observer: &Observer) -> Option<()> {
    let Stmt::Parallel(parts) = stmt else {
        return None;
    };
    let Stmt::Store(dest, ..) = parts.first()? else {
        return None;
    };
    let dest = *dest;
    let signal = signals[dest];
    if !(1..=64).contains(&signal.width)
        || signal.array_layout.is_some()
        || observer.observed(dest)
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

struct Word {
    index: usize,

    listeners: std::ops::Range<usize>,
}

struct Listener {
    mask: u64,
    block: usize,
    statements: u64,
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
        signals: &[SignalRef],
        observer: &Observer,
        four_state: bool,
        partitioned: bool,
    ) -> Self {
        let mut cache = Self::default();
        // Tiny plans cost less to execute directly than to index.
        if body.len() < 64 && !partitioned {
            return cache;
        }
        cache.copies = body
            .iter()
            .map(|s| ScalarCopy::bind(s, signals, observer, four_state))
            .collect();
        cache.pending = vec![u64::MAX; body.len().div_ceil(64)];
        let mut subscriptions = Vec::new();
        let mut writes = Vec::new();
        let mut reads = Vec::new();
        for stmt in body {
            let entry = cache.entries.len();
            cache.entries.push(None);
            writes.clear();
            if statement(stmt, &mut writes).is_none() || writes.is_empty() {
                continue;
            }
            reads.clear();
            let mut timed = false;
            stmt.accesses(
                &mut |source| match source {
                    Input::Time => timed = true,
                    Input::Signal(i) => reads.push(i),
                },
                &mut |_| {},
            );
            reads.sort_unstable_by_key(|&i| signals[i].offset);
            reads.dedup();
            // A sequence of observed writes could pulse even when its
            // final value stays unchanged. Single stores cannot do so.
            writes.sort_unstable_by_key(|&i| signals[i].offset);
            if timed
                || writes.windows(2).any(|pair| {
                    signals[pair[0]].offset == signals[pair[1]].offset
                        && pair.iter().any(|&i| observer.observed(i))
                }) && !disjoint_scatter(stmt)
            {
                continue;
            }
            writes.dedup();
            let self_read = writes.iter().any(|&i| {
                reads
                    .binary_search_by_key(&signals[i].offset, |&j| signals[j].offset)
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
            'signals: for (pos, &i) in reads.iter().chain(&writes).enumerate() {
                let s = signals[i];
                let plane = s
                    .array_layout
                    .map_or_else(|| get_byte_size(s.width), |array| array.plane_size);
                // A static part-select only reads its own bytes. A wide
                // packed bus may otherwise exhaust the budget or wake
                // every slice when just one word changes. Writes still
                // cover the whole destination, including other drivers.
                let has_mask = usize::from(four_state && s.is_4state);
                let (bytes, last_plane) = if pos < reads.len()
                    && let Some(range) = selected_bytes(stmt, i, s)
                {
                    (range, has_mask)
                } else {
                    (0..plane * (1 + has_mask), 0)
                };
                for part in 0..=last_plane {
                    let base = s.offset + part * plane;
                    let first = base + bytes.start;
                    let limit = base + bytes.end;
                    if subscriptions.len() - start + limit.div_ceil(8) - first / 8 > budget {
                        subscriptions.truncate(start);
                        cache.outputs.truncate(output_start);
                        break 'signals;
                    }
                    for word in first / 8..limit.div_ceil(8) {
                        let mut mask = [0u8; 8];
                        mask[first.saturating_sub(word * 8)..(limit - word * 8).min(8)].fill(255);
                        subscriptions.push((word, entry, u64::from_ne_bytes(mask)));
                        if pos >= reads.len() {
                            cache.outputs.push(word);
                        }
                    }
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
        // Index only referenced words. A large memory elsewhere in the
        // address space must not increase the cost of checking these drivers.
        subscriptions.sort_unstable();
        for group in subscriptions.chunk_by(|a, b| a.0 == b.0) {
            let start = cache.listeners.len();
            for uses in group.chunk_by(|a, b| a.1 == b.1) {
                // Fanout from a clock or input port often occupies a run
                // of adjacent drivers. Set their pending bits together if
                // they subscribe to exactly the same bytes of this word.
                let id = uses[0].1;
                let block = id / 64;
                let bit = 1u64 << (id % 64);
                let mask = uses.iter().fold(0, |bits, item| bits | item.2);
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
        for (copy, entry) in cache.copies.iter_mut().zip(&cache.entries) {
            if let (Some(copy), Some(entry)) = (copy, entry)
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
            let known = match &body[id] {
                Stmt::OnChange(_, stmts, _) => {
                    stmts.iter().all(|s| statement(s, &mut writes).is_some())
                }
                stmt => statement(stmt, &mut writes).is_some(),
            };
            if !known {
                continue;
            }
            writes.sort_unstable();
            writes.dedup();
            let start = cache.outputs.len();
            for &i in &writes {
                let signal = signals[i];
                let plane = signal
                    .array_layout
                    .map_or_else(|| get_byte_size(signal.width), |a| a.plane_size);
                let bytes = plane * if four_state && signal.is_4state { 2 } else { 1 };
                let begin = cache.words.partition_point(|w| w.index < signal.offset / 8);
                let end = cache
                    .words
                    .partition_point(|w| w.index < (signal.offset + bytes).div_ceil(8));
                cache.outputs.extend(begin..end);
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
                group.range.clone().all(|index| {
                    if observer.sensitive(index)
                        || cache.entries[index]
                            .as_ref()
                            .is_none_or(|entry| entry.always)
                    {
                        return false;
                    }
                    writes.clear();
                    statement(&body[index], &mut writes).is_some()
                        && writes.iter().all(|&slot| !observer.observed(slot))
                })
            })
            .collect();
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

    pub(super) fn refresh(&mut self, backend: &mut InterpBackend) {
        let image = backend.memory.as_mut_slice();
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

    pub(super) fn next(&self, mut index: usize, end: usize) -> Option<usize> {
        if self.pending.is_empty() {
            return (index < end).then_some(index);
        }
        while index < end {
            let bits = self.pending[index / 64] & (u64::MAX << (index % 64));
            let base = index / 64 * 64;
            if bits != 0 {
                let found = base + bits.trailing_zeros() as usize;
                return (found < end).then_some(found);
            }
            index = base + 64;
        }
        None
    }

    pub(super) fn indexed_group(&self, index: usize) -> bool {
        self.indexed_feedback.get(index).copied().unwrap_or(false)
    }

    pub(super) fn completed_group(
        &mut self,
        range: std::ops::Range<usize>,
        backend: &mut InterpBackend,
    ) {
        // Publish only the converged image. A later writer outside the
        // component can still schedule it again on the following pass.
        for index in range.clone() {
            self.completed(index, backend);
        }
        for index in range {
            self.pending[index / 64] &= !(1u64 << (index % 64));
        }
    }

    #[inline]
    pub(super) fn copy_scalar(&mut self, index: usize, backend: &mut InterpBackend) -> bool {
        let Some(Some(copy)) = self.copies.get(index) else {
            return false;
        };
        celox_runtime::backend::SimBackend::mark_vcd_range(backend, copy.target, 1);
        let image = backend.memory.as_mut_bytes();
        let data = image[copy.source] & 1;
        let old = (
            image[copy.target] & 1 != 0,
            copy.four_state && image[copy.target + 1] & 1 != 0,
        );
        if copy.four_state {
            image[copy.target + 1] = image[copy.source + 1] & 1;
        }
        image[copy.target] = data;
        if let Some(counters) = &copy.counters {
            let new = (data != 0, copy.four_state && image[copy.target + 1] != 0);
            counters.bump_scalar(backend, old, new);
        }
        if let Some(output) = copy.output {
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

    pub(super) fn completed(&mut self, index: usize, backend: &mut InterpBackend) {
        let Some(entry) = self.entries.get(index) else {
            return;
        };
        let Some(entry) = entry else {
            // A call may write nonlocal signals. Reconcile the image before
            // visiting the next driver. The caller itself stays scheduled.
            self.refresh(backend);
            return;
        };
        let bit = 1u64 << (index % 64);
        if entry.self_read && !entry.always {
            self.pending[index / 64] &= !bit;
        }
        let image = backend.memory.as_mut_slice();
        for &id in &self.outputs[entry.outputs.clone()] {
            let word = &self.words[id];
            word.observe(
                image[word.index],
                &mut self.previous[id],
                &self.listeners,
                &mut self.pending,
            );
        }
        // Other drivers of this destination must run. The producer itself
        // only needs another pass if it may have changed one of its inputs.
        if !entry.always && !entry.self_read {
            self.pending[index / 64] &= !bit;
        }
    }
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
            for listener in &listeners[self.listeners.clone()] {
                if listener.mask & delta != 0 {
                    pending[listener.block] |= listener.statements;
                }
            }
        }
    }
}

// Even an RHS can call a function with nonlocal writes. Only
// classify expressions whose effects we know completely.
pub(super) fn pure(e: &Expr) -> bool {
    pure_with_indices(e, true)
}

fn pure_with_indices(e: &Expr, allow_indices: bool) -> bool {
    let pure = |e: &Expr| pure_with_indices(e, allow_indices);
    match &e.op {
        Op::Read(_) | Op::Const(..) | Op::Time(_) => true,
        Op::Unary(_, a) | Op::Select(a, _) | Op::ElementOffset(a, ..) | Op::Window(a, ..) => {
            pure(a)
        }
        Op::Index(_, a) => allow_indices && pure(a),
        Op::Binary(_, a, b) | Op::Slice(a, b) => pure(a) && pure(b),
        Op::Mux(a, b, c) => pure(a) && pure(b) && pure(c),
        Op::Concat(parts) | Op::Lookup(parts) => parts.iter().all(pure),
        _ => false,
    }
}
pub(super) fn statement(s: &Stmt, writes: &mut Vec<usize>) -> Option<()> {
    match s {
        Stmt::Assign(i, e) if pure(e) => writes.push(*i),
        Stmt::Store(i, pos, _, e) if pure(pos) && pure(e) => writes.push(*i),
        Stmt::Block(parts) | Stmt::Parallel(parts) => {
            for part in parts {
                statement(part, writes)?;
            }
        }
        Stmt::If(cond, yes, no) if pure(cond) => {
            for part in yes.iter().chain(no) {
                statement(part, writes)?;
            }
        }
        _ => return None,
    }
    Some(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn watched_scatter_requires_disjoint_constant_positions() {
        let literal = |n: u64| Expr {
            width: 128,
            signed: false,
            op: Op::Const(n.into(), Default::default()),
        };
        let store = |pos, width| Stmt::Store(7, pos, width, literal(0));
        let disjoint = |pos| {
            disjoint_scatter(&Stmt::Parallel(vec![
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
    }
}
