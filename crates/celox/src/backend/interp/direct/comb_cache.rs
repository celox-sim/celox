//! Track changes once per storage word, then visit affected statements in
//! program order. A snapshot at each pass boundary also catches host writes,
//! checkpoint restores, and writes made by other execution engines.
use super::*;

#[derive(Default)]
pub(super) struct Cache {
    pending: Vec<u64>,
    entries: Vec<Option<Entry>>,
    outputs: Vec<usize>,
    words: Vec<Word>,
    previous: Vec<u64>,
    runs: Vec<std::ops::Range<usize>>,
    listeners: Vec<Listener>,
}

struct Word {
    index: usize,

    listeners: std::ops::Range<usize>,
}

struct Listener {
    mask: u64,
    statement: usize,
}

struct Entry {
    outputs: std::ops::Range<usize>,
    self_read: bool,
    always: bool,
}

impl Cache {
    pub(super) fn new(
        body: &[Stmt],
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
                })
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
            for (pos, &i) in reads.iter().chain(&writes).enumerate() {
                let s = signals[i];
                let plane = s
                    .array_layout
                    .map_or_else(|| get_byte_size(s.width), |array| array.plane_size);
                let bytes = plane * if four_state && s.is_4state { 2 } else { 1 };
                let limit = s.offset + bytes;
                if subscriptions.len() - start + limit.div_ceil(8) - s.offset / 8 > budget {
                    subscriptions.truncate(start);
                    cache.outputs.truncate(output_start);
                    break;
                }
                for word in s.offset / 8..limit.div_ceil(8) {
                    let mut mask = [0u8; 8];
                    mask[s.offset.saturating_sub(word * 8)..(limit - word * 8).min(8)].fill(255);
                    subscriptions.push((word, entry, u64::from_ne_bytes(mask)));
                    if pos >= reads.len() {
                        cache.outputs.push(word);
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
                cache.listeners.push(Listener {
                    statement: uses[0].1,
                    mask: uses.iter().fold(0, |bits, item| bits | item.2),
                });
            }
            cache.words.push(Word {
                index: group[0].0,
                listeners: start..cache.listeners.len(),
            });
        }
        for word in &mut cache.outputs {
            *word = cache.words.binary_search_by_key(word, |w| w.index).unwrap();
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
        cache.previous.resize(cache.words.len(), 0);
        let mut start = 0;
        for words in cache.words.chunk_by(|a, b| b.index == a.index + 1) {
            for chunk in words.chunks(32) {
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
        self.pending[index / 64] &= !bit;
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
        if entry.always {
            self.pending[index / 64] |= bit;
        } else if !entry.self_read {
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
                    let id = listener.statement;
                    pending[id / 64] |= 1u64 << (id % 64);
                }
            }
        }
    }
}

// Even an RHS can call a function with nonlocal writes. Only
// classify expressions whose effects we know completely.
pub(super) fn pure(e: &Expr) -> bool {
    match &e.op {
        Op::Read(_) | Op::Const(..) | Op::Time(_) => true,
        Op::Unary(_, a)
        | Op::Select(a, _)
        | Op::ElementOffset(a, ..)
        | Op::Window(a, ..)
        | Op::Index(_, a) => pure(a),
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
