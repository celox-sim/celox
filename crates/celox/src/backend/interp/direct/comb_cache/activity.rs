//! Index the waiters reached by each bounded writer. The scheduler owns
//! the occurrence test, ordering, and the baselines in saved state.
use super::*;

#[derive(Clone, Copy, Default)]
pub(super) struct Readers(usize);
impl Readers {
    pub(super) const ALL: Self = Self(usize::MAX);
}

struct Range {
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
    pub(super) process: Vec<Readers>,
    drivers: Vec<Readers>,
}

impl Activity {
    pub(super) fn new(p: &Program) -> Self {
        let mut activity = Self::default();
        if p.kernels.len() < 64 {
            return activity;
        }
        for (process, kernel) in p.kernels.iter().enumerate() {
            let sites = &kernel.process.waits;
            let selective = matches!(sites.as_slice(), [site] if (4..=64).contains(&site.len()));
            for (index, &(signal, kind)) in sites.iter().flatten().enumerate() {
                let term = if selective { 1u64 << index } else { 0 };
                let (start, len) = extent(p.signals[signal]);
                activity.ranges.push(Range {
                    start,
                    end: start + len,
                    process,
                    term,
                    through: 0,
                });
                if let Some(c) = p.observer.counters(signal).and_then(|c| c.counter(kind)) {
                    activity.ranges.push(Range {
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
            .sort_unstable_by_key(|r| (r.start, r.end, r.process, r.term));
        activity
            .ranges
            .dedup_by_key(|r| (r.start, r.end, r.process, r.term));
        let mut high = 0;
        for r in &mut activity.ranges {
            high = high.max(r.end);
            r.through = high;
        }
        activity.process_words = p.kernels.len().div_ceil(64);
        activity.pending = vec![u64::MAX; activity.process_words + p.kernels.len()];
        // Deferred updates go through the host write barrier on publication.
        // A process can otherwise reach only its active outputs.
        for i in 0..p.kernels.len() {
            let readers = p
                .kernel_writes(i)
                .map_or(Readers::ALL, |writes| activity.bind(writes.into_iter()));
            activity.process.push(readers);
        }
        let mut writes = Vec::new();
        for stmt in p.comb.iter() {
            writes.clear();
            let readers = if statement(stmt, &mut writes).is_some() {
                activity.bind(writes.iter().map(|&i| p.signals[i]))
            } else {
                Readers::ALL
            };
            activity.drivers.push(readers);
        }
        activity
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
                self.pending[r.process / 64] |= 1u64 << (r.process % 64);
                if r.term != 0 {
                    self.pending[self.process_words + r.process] |= r.term;
                }
            }
        }
    }

    // Coalesce duplicate terms and all consumers in the same 64-process
    // block. Zero denotes an empty write set and needs no table entry.
    pub(super) fn bind(&mut self, signals: impl Iterator<Item = SignalRef>) -> Readers {
        let start = self.blocks.len();
        for s in signals {
            let (offset, len) = extent(s);
            for r in &self.ranges[self.overlapping(offset, len)] {
                if r.end > offset {
                    self.blocks.push((r.process / 64, 1u64 << (r.process % 64)));
                    if r.term != 0 {
                        self.blocks.push((self.process_words + r.process, r.term));
                    }
                }
            }
        }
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
        if self.process.is_empty()
            || self.process.len() != processes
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
