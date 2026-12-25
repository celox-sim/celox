//! Index the waiters reached by each bounded writer. The scheduler owns
//! the occurrence test, ordering, and the baselines in saved state.
use super::*;

#[derive(Clone, Copy, Default)]
pub(super) struct Readers(usize);
impl Readers {
    pub(super) const ALL: Self = Self(usize::MAX);
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Watch {
    Signal,
    // A continuous driver publishes occurrences on the result. The
    // waiting process itself only samples a baseline into this slot.
    Sample,
    // An operand write can change the next baseline without publishing
    // an occurrence on the result (e.g. a different bit of the bus).
    Operand,
}

// A sample is performed on every arm of this one wait. Where it
// reads a fixed part of a signal, an unchanged operand gives us the same
// value again. Track the operand until rearm, including writes by the body.
// Keep normal tracking for any conflicting store, even through an alias.
fn sampled_inputs(kernel: &Kernel, signals: &[SignalSlot]) -> Vec<(usize, usize)> {
    let (samples, body) = if let Some((body, samples)) = kernel.delayed_wait() {
        (samples, body)
    } else {
        let actions = &kernel.process.actions;
        let n = actions
            .iter()
            .take_while(|a| matches!(a, Action::Sample(..)))
            .count();
        if n == 0 || !kernel.rearms_first_wait() {
            return Vec::new();
        }
        actions.split_at(n)
    };
    if samples.is_empty() || samples.len() > 64 {
        return Vec::new();
    }
    let mut writes = Vec::new();
    for action in body {
        match action {
            Action::Assign(i, _) => writes.push(*i),
            Action::Execute(stmt) | Action::ForceStore(stmt) => {
                if statement(stmt, &mut writes).is_none() {
                    return Vec::new();
                }
            }
            Action::IfFalse(..) | Action::Jump(_) | Action::Wait(0) => {}
            _ => return Vec::new(),
        }
    }
    let mut inputs = Vec::new();
    for (index, action) in samples.iter().enumerate() {
        let Action::Sample(slot, value) = action else {
            unreachable!()
        };
        let input = match &value.op {
            Op::Select(base, _) => base,
            _ => value,
        };
        let Op::Read(source) = input.op else { continue };
        let (start, len) = extent(signals[*slot]);
        let overlaps = |&i: &usize| {
            let (offset, size) = extent(signals[i]);
            start < offset + size && offset < start + len
        };
        if writes.iter().any(overlaps)
            || samples
                .iter()
                .enumerate()
                .any(|(j, a)| index != j && matches!(a, Action::Sample(i, _) if overlaps(i)))
        {
            continue;
        }
        inputs.push((*slot, source));
    }
    inputs
}

struct Range {
    watch: Watch,
    start: usize,
    end: usize,
    process: usize,
    // For a single static site the bit position is the schema term
    // ordinal, including duplicates and edge counters.
    term: u64,
    // Maximum end address through this entry. A subview can overlap
    // several earlier entries, including a larger array.
    through: usize,
}

#[derive(Default)]
pub(super) struct Activity {
    ranges: Vec<Range>,
    readers: Vec<std::ops::Range<usize>>,
    blocks: Vec<(usize, u64)>,
    // Process blocks followed by one term mask per process. Native
    // scheduling pages and interpreted writes OR into the same buffer.
    pending: Vec<u64>,
    process_words: usize,
    drivers: Vec<Readers>,
}

impl Activity {
    pub(super) fn new(kernels: &[Kernel], signals: &[SignalSlot], observer: &Observer) -> Self {
        let mut activity = Self::default();
        // The runtime indexes shared waits starting at eight processes.
        // Even within one word, marking only the affected listeners avoids
        // comparing every sampled input between consecutive writes.
        if kernels.len() < 8 {
            return activity;
        }
        for (process, kernel) in kernels.iter().enumerate() {
            let sites = &kernel.process.waits;
            let selective = matches!(sites.as_slice(), [site] if (4..=64).contains(&site.len()));
            let inputs = if selective {
                sampled_inputs(kernel, signals)
            } else {
                Vec::new()
            };
            for (index, &(signal, kind)) in sites.iter().flatten().enumerate() {
                let term = if selective { 1u64 << index } else { 0 };
                let (start, len) = extent(signals[signal]);
                let watch =
                    if let Some(&(_, source)) = inputs.iter().find(|(slot, _)| *slot == signal) {
                        let (offset, size) = extent(signals[source]);
                        activity.ranges.push(Range {
                            watch: Watch::Operand,
                            start: offset,
                            end: offset + size,
                            process,
                            term,
                            through: 0,
                        });
                        Watch::Sample
                    } else {
                        Watch::Signal
                    };
                activity.ranges.push(Range {
                    watch,
                    start,
                    end: start + len,
                    process,
                    term,
                    through: 0,
                });
                if let Some(c) = observer.counters(signal).and_then(|c| c.counter(kind)) {
                    activity.ranges.push(Range {
                        watch: Watch::Signal,
                        start: c.offset,
                        end: c.offset + 4,
                        process,
                        term,
                        through: 0,
                    });
                }
            }
        }
        if activity.ranges.is_empty() {
            return activity;
        }
        activity
            .ranges
            .sort_unstable_by_key(|r| (r.start, r.end, r.process, r.term, r.watch));
        activity
            .ranges
            .dedup_by_key(|r| (r.start, r.end, r.process, r.term, r.watch));
        let mut high = 0;
        for r in &mut activity.ranges {
            high = high.max(r.end);
            r.through = high;
        }
        activity.process_words = kernels.len().div_ceil(64);
        activity.pending = vec![u64::MAX; activity.process_words + kernels.len()];
        activity
    }

    pub(super) fn bind_driver(&mut self, outputs: Option<impl Iterator<Item = SignalSlot>>) {
        if !self.ranges.is_empty() {
            let readers = outputs.map_or(Readers::ALL, |writes| self.bind(writes));
            self.drivers.push(readers);
        }
    }

    pub(super) fn overlapping(&self, offset: usize, len: usize) -> std::ops::Range<usize> {
        let start = self.ranges.partition_point(|r| r.through <= offset);
        let end =
            start + self.ranges[start..].partition_point(|r| r.start < offset.saturating_add(len));
        start..end
    }

    pub(super) fn written(&mut self, offset: usize, range: std::ops::Range<usize>) {
        for r in &self.ranges[range] {
            if r.end > offset {
                if r.watch != Watch::Operand {
                    self.pending[r.process / 64] |= 1u64 << (r.process % 64);
                }
                if r.term != 0 {
                    self.pending[self.process_words + r.process] |= r.term;
                }
            }
        }
    }

    // Coalesce duplicate terms and all consumers in the same 64-process
    // block. Zero denotes an empty write set and needs no table entry.
    pub(super) fn bind(&mut self, signals: impl Iterator<Item = SignalSlot>) -> Readers {
        self.bind_writes(signals, None)
    }

    pub(super) fn bind_writes(
        &mut self,
        signals: impl Iterator<Item = SignalSlot>,
        writer: Option<usize>,
    ) -> Readers {
        let start = self.blocks.len();
        for s in signals {
            let (offset, len) = extent(s);
            for r in &self.ranges[self.overlapping(offset, len)] {
                if r.end > offset {
                    if r.watch == Watch::Sample && writer == Some(r.process) {
                        continue;
                    }
                    if r.watch != Watch::Operand {
                        self.blocks.push((r.process / 64, 1u64 << (r.process % 64)));
                    }
                    if r.term != 0 {
                        self.blocks.push((self.process_words + r.process, r.term));
                    }
                }
            }
        }
        self.finish_blocks(start)
    }

    pub(super) fn bind_group(&mut self, range: std::ops::Range<usize>) -> Readers {
        if self.drivers.is_empty() {
            return Readers::default();
        }
        let drivers = &self.drivers[range];
        if drivers.iter().any(|r| r.0 == Readers::ALL.0) {
            return Readers::ALL;
        }
        let start = self.blocks.len();
        for r in drivers {
            if r.0 != 0 {
                self.blocks
                    .extend_from_within(self.readers[r.0 - 1].clone());
            }
        }
        self.finish_blocks(start)
    }

    fn finish_blocks(&mut self, start: usize) -> Readers {
        if self.blocks.len() == start {
            return Readers::default();
        }
        self.blocks[start..].sort_unstable();
        let mut out = start;
        for i in start + 1..self.blocks.len() {
            let (word, bits) = self.blocks[i];
            if self.blocks[out].0 == word {
                self.blocks[out].1 |= bits;
            } else {
                out += 1;
                self.blocks[out] = (word, bits);
            }
        }
        self.blocks.truncate(out + 1);
        self.readers.push(start..out + 1);
        Readers(self.readers.len())
    }

    #[inline]
    pub(super) fn record(&mut self, readers: Readers) {
        if readers.0 == 0 {
            return;
        }
        if readers.0 == Readers::ALL.0 {
            self.pending.fill(u64::MAX);
            return;
        }
        for &(i, bits) in &self.blocks[self.readers[readers.0 - 1].clone()] {
            self.pending[i] |= bits;
        }
    }

    #[cfg(all(hotspot_jit, target_arch = "x86_64"))]
    pub(super) fn driver_blocks(&self, index: usize) -> Option<&[(usize, u64)]> {
        let readers = self.drivers.get(index).copied().unwrap_or_default();
        if readers.0 == 0 {
            return Some(&[]);
        }
        let range = self.readers.get(readers.0 - 1)?;
        self.blocks.get(range.clone())
    }

    #[cfg(all(hotspot_jit, target_arch = "x86_64"))]
    pub(super) fn activity_words(&mut self) -> &mut [u64] {
        &mut self.pending
    }

    #[inline]
    pub(super) fn driver(&mut self, index: usize) {
        if let Some(&readers) = self.drivers.get(index) {
            self.record(readers);
        }
    }

    pub(super) fn terms(&self) -> &[u64] {
        &self.pending[self.process_words..]
    }

    pub(super) fn take_terms(&mut self, id: usize) -> u64 {
        self.pending[self.process_words..]
            .get_mut(id)
            .map_or(u64::MAX, std::mem::take)
    }

    pub(super) fn take(&mut self, pending: &mut [u64], processes: usize) -> bool {
        if self.pending.is_empty()
            || self.terms().len() != processes
            || self.process_words != pending.len()
        {
            return false;
        }
        for (dst, src) in pending.iter_mut().zip(&mut self.pending) {
            *dst |= std::mem::take(src);
        }
        true
    }
}

#[cfg(test)]
mod group_tests {
    use super::*;
    #[test]
    fn dense_known_writes_keep_waiters_precise_across_a_full_word_scan() {
        let mut cache = Cache {
            waits: Activity {
                blocks: vec![(0, 2), (0, 4)],
                readers: vec![0..1, 1..2],
                pending: vec![0],
                ..Default::default()
            },
            processes: vec![
                Some(Writes {
                    readers: Readers(1),
                    slots: vec![0],
                }),
                Some(Writes {
                    readers: Readers(2),
                    slots: vec![0],
                }),
                None,
            ],
            words: vec![Word {
                index: 0,
                listeners: 0..1,
            }],
            listeners: vec![Listener {
                mask: 1,
                block: 0,
                statements: 8,
            }],
            runs: std::iter::once(0..1).collect(),
            previous: vec![0],
            pending: vec![0],
            ..Default::default()
        };
        let mut memory = MemoryImage::zeroed(1);
        cache.process(0);
        assert!(cache.rescan);
        cache.process(1);
        memory.as_mut_slice()[0] = 1;
        cache.begin(&memory);
        assert_eq!(cache.waits.pending, [6]);
        assert_eq!(cache.pending, [8]);
        assert_eq!(cache.previous, [1]);

        // An unknown writer in the same batch or a raw memory view
        // makes every waiter a candidate, even with a short dirty list.
        cache.waits.pending.fill(0);
        cache.process(0);
        cache.process(2);
        cache.begin(&memory);
        assert_eq!(cache.waits.pending, [u64::MAX]);
        cache.waits.pending.fill(0);
        memory.expose_mut_ptr();
        cache.begin(&memory);
        assert_eq!(cache.waits.pending, [u64::MAX]);
    }

    #[test]
    fn feedback_readers_cover_each_driver_and_conservative_wakeups() {
        let mut activity = Activity {
            drivers: vec![Readers(0), Readers(1), Readers(0), Readers(2), Readers::ALL],
            blocks: vec![(0, 1), (1, 3), (0, 2), (1, 7)],
            readers: vec![0..2, 2..4],
            pending: vec![0, 0],
            ..Default::default()
        };
        let group = activity.bind_group(1..4);
        activity.record(group);
        assert_eq!(activity.pending, [3, 7]);
        let all = activity.bind_group(2..5);
        activity.record(all);
        assert_eq!(activity.pending, [u64::MAX, u64::MAX]);
        let none = Activity::default().bind_group(2..5);
        assert_eq!(none.0, 0);
    }
}
