//! The same bit guards sampling and publication. Skipped groups retain
//! their last complete set of sample slots. They can still publish it if
//! another process writes a destination before the NBA region.
use super::*;

pub(super) mod port;

pub(in crate::backend::interp::direct) const GROUP: usize = 2;

pub(super) struct Clock {
    pub(super) blocks: std::ops::Range<usize>,
    #[cfg(all(hotspot_jit, target_arch = "x86_64"))]
    pub(super) offsets: Vec<usize>,
    storage: Option<Storage>,
    always: Vec<u64>,
    selected: Vec<u64>,
    #[cfg(test)]
    skipped: usize,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Storage {
    Interpreted,
    #[cfg(all(hotspot_jit, target_arch = "x86_64"))]
    Native,
}

impl Clock {
    // Iterate in source order and ignore the padding of the final word.
    fn groups(&self, count: usize) -> impl Iterator<Item = usize> + '_ {
        self.selected
            .iter()
            .enumerate()
            .flat_map(|(i, &word)| {
                let mut bits = word;
                std::iter::from_fn(move || {
                    if bits == 0 {
                        return None;
                    }
                    let group = i * 64 + bits.trailing_zeros() as usize;
                    bits &= bits - 1;
                    Some(group)
                })
            })
            .take_while(move |&group| group < count)
    }

    #[cfg(all(hotspot_jit, target_arch = "x86_64"))]
    fn write_masks(&self, memory: &mut MemoryImage) {
        debug_assert_eq!(self.offsets.len(), self.selected.len());
        for (&offset, bits) in self.offsets.iter().zip(&self.selected) {
            memory.write_bytes(offset, &bits.to_le_bytes());
        }
    }
}

fn span(signal: SignalRef) -> std::ops::Range<usize> {
    let (offset, len) = extent(signal);
    offset..offset + len
}

// A group that can write an observed destination twice may create a
// pulse even when its final value is unchanged. Count writes along a
// single execution path. Only one arm of an if can run at an edge.
fn possible_writes(
    body: &[Stmt],
    signals: &[SignalRef],
    range: &std::ops::Range<usize>,
    budget: &mut usize,
) -> usize {
    let mut writes = 0;
    for stmt in body {
        if *budget == 0 {
            return 2;
        }
        *budget -= 1;
        writes += match stmt {
            Stmt::Assign(i, _) | Stmt::Store(i, ..) => {
                let target = span(signals[*i]);
                usize::from(range.start < target.end && target.start < range.end)
            }
            Stmt::If(_, yes, no) => possible_writes(yes, signals, range, budget)
                .max(possible_writes(no, signals, range, budget)),
            Stmt::Block(stmts) | Stmt::Parallel(stmts) => {
                possible_writes(stmts, signals, range, budget)
            }
            _ => return 2,
        };
        if writes >= 2 {
            return 2;
        }
    }
    writes
}

impl Cache {
    // Coalesce only adjacent or overlapping slots. The allocator may
    // interleave clock operands, masks and ordinary signals.
    #[cfg(all(hotspot_jit, target_arch = "x86_64"))]
    pub(super) fn index_samples(&mut self, slots: impl Iterator<Item = SignalRef>) {
        let mut ranges: Vec<_> = slots.map(span).collect();
        ranges.sort_unstable_by_key(|r| r.start);
        for range in ranges {
            if let Some(last) = self.sample_slots.last_mut()
                && range.start <= last.end
            {
                last.end = last.end.max(range.end);
            } else {
                self.sample_slots.push(range);
            }
        }
    }

    #[cfg(all(hotspot_jit, target_arch = "x86_64"))]
    pub(super) fn overwrites_samples(&self, offset: usize, len: usize) -> bool {
        let i = self.sample_slots.partition_point(|r| r.end <= offset);
        len != 0
            && self
                .sample_slots
                .get(i)
                .is_some_and(|r| r.start < offset.saturating_add(len))
    }

    pub(super) fn bind_clock(
        &mut self,
        domain: &Domain,
        signals: &[SignalRef],
        observer: &Observer,
        subscriptions: &mut Vec<(usize, usize, u64)>,
    ) -> Option<Clock> {
        if domain.body.is_empty() {
            return None;
        }
        let start = self.pending.len();
        let blocks = start..start + domain.body.len().div_ceil(GROUP * 64);
        let mut always = vec![0; blocks.len()];
        let mut force = |bit: usize| always[bit / 64] |= 1u64 << (bit % 64);
        let mut active = Vec::new();
        let mut outputs = Vec::new();
        let mut destinations = Vec::new();
        for (bit, chunk) in domain.body.chunks(GROUP).enumerate() {
            let before = active.len();
            outputs.clear();
            // Shared index temporaries can span more than one group.
            // Preserve their original first use by sampling that body whole.
            for stmt in chunk {
                clock_statement(stmt, &mut active, &mut outputs, false)?;
            }
            if active.len() != before {
                force(bit);
            }
            for &i in &outputs {
                let range = span(signals[i]);
                destinations.push((range.start, range.end, bit, observer.observed(i)));
            }
        }
        // Preserve ordered writes across groups, and any intermediate
        // pulses on watched signals within a group. Include storage aliases.
        destinations.sort_unstable();
        // Bound the total number of visits across all observed destinations
        // in a group, even if a large block writes many of them repeatedly.
        let mut budget = vec![512; domain.body.len().div_ceil(GROUP)];
        let mut rest = destinations.as_slice();
        while let Some(&(_, mut end, bit, _)) = rest.first() {
            let mut n = 1;
            while n < rest.len() && rest[n].0 < end {
                end = end.max(rest[n].1);
                n += 1;
            }
            let (overlap, tail) = rest.split_at(n);
            if n > 1 {
                let shared = overlap.iter().any(|&(_, _, group, _)| group != bit);
                let watched = overlap.iter().any(|&(_, _, _, watched)| watched);
                let lo = bit * GROUP;
                let hi = (lo + GROUP).min(domain.body.len());
                if shared
                    || watched
                        && possible_writes(
                            &domain.body[lo..hi],
                            signals,
                            &(overlap[0].0..end),
                            &mut budget[bit],
                        ) > 1
                {
                    for &(_, _, group, _) in overlap {
                        force(group);
                    }
                }
            }
            rest = tail;
        }
        // Limit both fanout per group and the span of a single read.
        // A dynamic RAM address must not turn an entire memory into
        // watched words just to skip a small piece of clocked logic.
        const GROUP_BUDGET: usize = 256;
        const SIGNAL_BUDGET: usize = 16;
        let mut uses = Vec::new();
        let mut writes = Vec::new();
        for (bit, chunk) in domain.body.chunks(GROUP).enumerate() {
            if always[bit / 64] & (1u64 << (bit % 64)) != 0 {
                continue;
            }
            let mut timed = false;
            uses.clear();
            writes.clear();
            for stmt in chunk {
                inputs(stmt, &mut |input, selection| match input {
                    Input::Signal(i) => uses.push((i, selection)),
                    Input::Time => timed = true,
                });
                stmt.accesses(&mut |_| {}, &mut |i| writes.push((i, None)));
            }
            // A destination changed by the host or a different domain
            // must also be restored, even when the RHS never changes.
            uses.append(&mut writes);
            uses.sort_unstable();
            uses.dedup();
            let before = subscriptions.len();
            let begin_ports = self.ports.len();
            if timed
                || uses.iter().any(|&(i, selection)| {
                    let range = span(signals[i]);
                    if active.iter().any(|&j| {
                        let other = span(signals[j]);
                        other.start < range.end && range.start < other.end
                    }) {
                        return true;
                    }
                    if selection.is_none()
                        && signals[i].array_layout.is_some()
                        && range.len() > 64
                        && !observer.observed(i)
                        && let Some(port) = port::Port::bind(
                            signals[i],
                            chunk,
                            signals,
                            self.clocks.len(),
                            start * 64 + bit,
                        )
                    {
                        self.ports.push(port);
                        return false;
                    }
                    !subscribe_words(
                        signals[i],
                        true,
                        selection,
                        (GROUP_BUDGET - (subscriptions.len() - before)).min(SIGNAL_BUDGET),
                        |word, mask| subscriptions.push((word, start * 64 + bit, mask)),
                    )
                })
            {
                subscriptions.truncate(before);
                self.ports.truncate(begin_ports);
                always[bit / 64] |= 1u64 << (bit % 64);
            }
        }
        // The first sample in each storage format must populate every group.
        self.pending.resize(blocks.end, u64::MAX);
        Some(Clock {
            selected: vec![0; blocks.len()],
            blocks,
            #[cfg(all(hotspot_jit, target_arch = "x86_64"))]
            offsets: Vec::new(),
            storage: None,
            always,
            #[cfg(test)]
            skipped: 0,
        })
    }

    #[cfg(all(hotspot_jit, target_arch = "x86_64"))]
    pub(in crate::backend::interp::direct) fn masks(&self, id: usize) -> &[usize] {
        self.clocks
            .get(id)
            .and_then(Option::as_ref)
            .map_or(&[], |c| &c.offsets)
    }

    pub(in crate::backend::interp::direct) fn sample_groups<'a>(
        &'a mut self,
        id: usize,
        memory: &MemoryImage,
        count: usize,
    ) -> Option<impl Iterator<Item = usize> + use<'a>> {
        self.clocks.get(id)?.as_ref()?;
        self.domains.get(id)?.as_ref()?;
        self.select(id, memory, false, Storage::Interpreted);
        Some(self.clocks[id].as_ref().unwrap().groups(count))
    }

    pub(in crate::backend::interp::direct) fn publish_groups<'a>(
        &'a mut self,
        id: usize,
        memory: &MemoryImage,
        count: usize,
    ) -> impl Iterator<Item = usize> + use<'a> {
        self.publication(id, memory, false);
        self.clocks[id].as_ref().unwrap().groups(count)
    }

    #[cfg(all(hotspot_jit, target_arch = "x86_64"))]
    pub(in crate::backend::interp::direct) fn sample_mask(
        &mut self,
        id: usize,
        memory: &mut MemoryImage,
        superseded: bool,
    ) -> bool {
        let active = self.select(id, memory, superseded, Storage::Native);
        if active {
            self.clocks[id].as_ref().unwrap().write_masks(memory);
        }
        active
    }

    fn select(
        &mut self,
        id: usize,
        memory: &MemoryImage,
        superseded: bool,
        storage: Storage,
    ) -> bool {
        let full_scan = !self.flush(memory);
        let clock = self.clocks[id].as_mut().unwrap();
        // Native shadow slots and retained interpreter writes are
        // independent. Changing execution tiers needs one full sample.
        let previous = clock.storage.replace(storage);
        #[cfg(test)]
        if previous != Some(storage) {
            clock.skipped = 0;
        }
        let full = superseded || full_scan || previous != Some(storage);
        // An idle domain still needs to clear its selection so only
        // intervening writes can reactivate the publication.
        if !full
            && clock.blocks.len() == 1
            && self.pending[clock.blocks.start] | clock.always[0] == 0
        {
            clock.selected[0] = 0;
            #[cfg(test)]
            {
                clock.skipped += 1;
            }
            return false;
        }
        let mut active = 0;
        for (i, bits) in self.pending[clock.blocks.clone()].iter_mut().enumerate() {
            let selected = std::mem::take(bits) | clock.always[i];
            let value = if full { u64::MAX } else { selected };
            active |= value;
            clock.selected[i] = value;
            #[cfg(test)]
            if value == 0 {
                clock.skipped += 1;
            }
        }
        active != 0
    }

    #[cfg(all(hotspot_jit, target_arch = "x86_64"))]
    pub(in crate::backend::interp::direct) fn publish_mask(
        &mut self,
        id: usize,
        memory: &mut MemoryImage,
        saved: bool,
    ) -> bool {
        let active = self.publication(id, memory, saved);
        if active {
            self.clocks[id].as_ref().unwrap().write_masks(memory);
        }
        active
    }

    fn publication(&mut self, id: usize, memory: &MemoryImage, saved: bool) -> bool {
        let full_scan = !self.flush(memory);
        if saved || full_scan {
            self.domain(id);
            self.clocks[id].as_mut().unwrap().selected.fill(u64::MAX);
            return true;
        }
        let clock = self.clocks[id].as_mut().unwrap();
        if clock.blocks.len() == 1 && self.pending[clock.blocks.start] | clock.selected[0] == 0 {
            return false;
        }
        let groups = &self.domains[id].as_ref().unwrap().groups;
        let mut active = 0;
        for (i, &pending) in self.pending[clock.blocks.clone()].iter().enumerate() {
            // Keep intervening changes pending for the next sample. This
            // publication must still read the original sampled operands.
            let mut bits = clock.selected[i] | pending;
            active |= bits;
            clock.selected[i] = bits;
            while bits != 0 && !self.rescan {
                let bit = bits.trailing_zeros() as usize;
                let Some(writes) = groups.get(i * 64 + bit) else {
                    break;
                };
                self.waits.record(writes.readers);
                if self.dirty.len().saturating_add(writes.slots.len()) > self.words.len() / 4 {
                    // All remaining mask words still need to be published.
                    self.rescan = true;
                    self.dirty.clear();
                    self.waits.record(Readers::ALL);
                } else {
                    self.dirty.extend_from_slice(&writes.slots);
                }
                bits &= bits - 1;
            }
        }
        active != 0
    }

    #[cfg(test)]
    pub(in crate::backend) fn skipped_clock_words(&self) -> usize {
        self.clocks.iter().flatten().map(|c| c.skipped).sum()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(all(hotspot_jit, target_arch = "x86_64"))]
    #[test]
    fn sample_storage_covers_both_planes_without_covering_holes() {
        let mut cache = Cache::default();
        let slot = |offset| SignalRef {
            offset,
            width: 12,
            is_4state: true,
            array_layout: None,
        };
        cache.index_samples([slot(32), slot(12), slot(10), slot(6)].into_iter());
        assert_eq!(cache.sample_slots, [6..16, 32..36]);
        for start in 0..40 {
            for len in 0..=40 {
                let overlaps =
                    (start..start + len).any(|i| (6..16).contains(&i) || (32..36).contains(&i));
                assert_eq!(cache.overwrites_samples(start, len), overlaps);
            }
        }
        assert!(cache.overwrites_samples(3, usize::MAX));
    }

    #[test]
    fn count_writes_on_one_clocked_path_including_aliases() {
        let signal = |offset| SignalRef {
            offset,
            width: 16,
            is_4state: true,
            array_layout: None,
        };
        let signals = [signal(0), signal(3), signal(8)];
        let value = || Expr {
            width: 1,
            signed: false,
            op: Op::Const(1u8.into(), 0u8.into()),
        };
        let write = |i| Stmt::Assign(i, value());
        let select = || {
            Stmt::If(
                value(),
                vec![write(0)],
                vec![Stmt::Store(1, value(), 1, value())],
            )
        };
        let count = |body: &[Stmt]| possible_writes(body, &signals, &(0..7), &mut 32);
        assert_eq!(possible_writes(&[select()], &signals, &(0..7), &mut 1), 2);
        assert_eq!(count(&[write(2)]), 0);
        assert_eq!(count(&[select(), write(2)]), 1);
        assert_eq!(
            count(&[Stmt::If(value(), vec![select()], vec![write(0)])]),
            1
        );
        assert_eq!(count(&[select(), write(1)]), 2);
        assert_eq!(
            count(&[Stmt::If(value(), vec![write(0), write(1)], vec![])]),
            2
        );
        assert_eq!(count(&[Stmt::Parallel(vec![write(0), write(1)])]), 2);
    }
}
