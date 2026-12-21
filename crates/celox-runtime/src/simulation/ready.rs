//! The timed scheduler usually wakes many nearby static process IDs at once.
//! Keep their ordering and deduplication without a tree lookup per activation.
//! A dynamically allocated process ID can be arbitrarily high.

use super::ProcessState;
use std::collections::BTreeSet;

#[derive(Clone, Copy, Default)]
pub(super) struct Group {
    pub(super) ordinary: u64,
    pub(super) staged: u64,
    pub(super) max_delay: u64,
}

// If a writer can wake another process it might also change an
// earlier process's wait baseline. Only defer rearm across a group
// when every member is independent in both respects.
pub(super) fn group_masks<B: crate::backend::SimBackend>(
    model: &super::ResolvedSchedule<B>,
) -> Vec<Group> {
    if model.waits_by_offset.is_none() || model.scalar_events.is_none() {
        return Vec::new();
    }
    let mut masks = vec![Group::default(); model.processes.len().div_ceil(64).min(64)];
    for (id, p) in model.processes.iter().take(4096).enumerate() {
        if p.frame.is_none()
            && p.call_top.is_none()
            && p.deadline.is_none()
            && matches!(model.process_events[id].as_deref(), Some([]))
            && matches!(model.wait_listeners[id].as_deref(),Some(ids) if ids.iter().all(|x|x.process==id))
        {
            let group = &mut masks[id / 64];
            let bit = 1u64 << (id % 64);
            if model.rearm[id] != crate::schedule::Rearm::Dynamic || p.assertion {
                group.ordinary |= bit;
            } else if p.program.is_none()
                && p.host_requests.is_empty()
                && (1..=64).contains(&p.nba_sites.len())
                && p.nba_sites.iter().all(|s| {
                    !s.unit
                        && !s.re_nba
                        && s.delay_slot.is_none()
                        && s.pending.is_none()
                        && s.string_index.is_none()
                        && s.position.is_none()
                })
            {
                // Private sites keep their sampled values until the scheduler
                // queues them. Check the time bound before running any member.
                for site in &p.nba_sites {
                    group.max_delay = group.max_delay.max(site.delay);
                }
                group.staged |= bit;
            }
        }
    }
    masks
}

pub(super) struct Queues {
    last_spawn: u64,
    pub(super) ready: ReadySet,
    pub(super) observed: ReadySet,
    pub(super) reactive: ReadySet,
}

impl Queues {
    pub(super) fn new(kernels: usize) -> Self {
        Self {
            last_spawn: 0,
            ready: ReadySet::new(kernels),
            observed: ReadySet::new(kernels),
            reactive: ReadySet::new(kernels),
        }
    }

    /// Reclamation depends on when handles are collected. Reusing a
    /// physical slot must not let a younger sibling jump the queue.
    pub(super) fn spawn(&mut self, id: usize) -> Option<u64> {
        self.last_spawn = self.last_spawn.checked_add(1)?;
        for queue in [&mut self.ready, &mut self.observed, &mut self.reactive] {
            debug_assert!(!queue.contains(&id));
            let index = id - queue.kernels;
            if index == queue.spawn_order.len() {
                queue.spawn_order.push(self.last_spawn);
            } else {
                queue.spawn_order[index] = self.last_spawn;
            }
        }
        Some(self.last_spawn)
    }

    // The live queues are authoritative while running. Keep the public
    // schedule, checkpoint and state-file representation as ordered sets.
    pub(super) fn capture(&self, state: &ProcessState) -> ProcessState {
        debug_assert!(
            state.ready.is_empty() && state.observed.is_empty() && state.reactive.is_empty()
        );
        ProcessState {
            ready: self.ready.iter().collect(),
            observed: self.observed.iter().collect(),
            reactive: self.reactive.iter().collect(),
            ..state.clone()
        }
    }

    pub(super) fn restore(&mut self, state: &mut ProcessState) {
        self.last_spawn = state
            .activations
            .iter()
            .map(|a| a.control.spawn_order)
            .max()
            .unwrap_or(0);
        for (queue, saved) in [
            (&mut self.ready, &mut state.ready),
            (&mut self.observed, &mut state.observed),
            (&mut self.reactive, &mut state.reactive),
        ] {
            queue.clear();
            queue.spawn_order.clear();
            queue.spawn_order.extend(
                state
                    .activations
                    .iter()
                    .skip(queue.kernels)
                    .map(|a| a.control.spawn_order),
            );
            queue.extend(std::mem::take(saved));
        }
    }
}

/// Each occupied word has one bit in `blocks`. This bounds the bitmap at
/// 4096 IDs (512 bytes) and makes selecting the least ID constant time.
/// Higher kernel IDs retain their numeric order. Dynamic processes
/// follow them by creation order, independent of the placement of
/// recycled slots and the order in which wait probes woke them.
#[derive(Default)]
pub(super) struct ReadySet {
    blocks: u64,
    words: Vec<u64>,
    count: usize,
    dense_end: usize,
    kernels: usize,
    spawn_order: Vec<u64>,
    overflow: BTreeSet<(u64, usize)>,
}

impl ReadySet {
    fn new(kernels: usize) -> Self {
        Self {
            dense_end: kernels.min(4096),
            kernels,
            ..Self::default()
        }
    }

    fn key(&self, id: usize) -> (u64, usize) {
        let order = if id < self.kernels {
            0
        } else {
            self.spawn_order
                .get(id - self.kernels)
                .copied()
                .unwrap_or(0)
        };
        (order, id)
    }

    #[inline]
    pub(super) fn is_empty(&self) -> bool {
        self.count == 0
    }

    #[inline]
    pub(super) fn len(&self) -> usize {
        self.count
    }

    pub(super) fn clear(&mut self) {
        self.blocks = 0;
        self.words.clear();
        self.overflow.clear();
        self.count = 0;
    }

    #[inline]
    pub(super) fn insert(&mut self, id: usize) -> bool {
        let slot = id / 64;
        if id >= self.dense_end {
            if !self.overflow.insert(self.key(id)) {
                return false;
            }
        } else {
            if slot >= self.words.len() {
                self.words.resize(slot + 1, 0);
            }
            let bit = 1u64 << (id % 64);
            if self.words[slot] & bit != 0 {
                return false;
            }
            self.words[slot] |= bit;
            self.blocks |= 1u64 << slot;
        }
        self.count += 1;
        true
    }

    pub(super) fn extend(&mut self, ids: impl IntoIterator<Item = usize>) {
        for id in ids {
            self.insert(id);
        }
    }

    #[inline]
    pub(super) fn contains(&self, id: &usize) -> bool {
        let slot = *id / 64;
        if *id >= self.dense_end {
            return self.overflow.contains(&self.key(*id));
        }
        self.words
            .get(slot)
            .is_some_and(|word| word & (1u64 << (*id % 64)) != 0)
    }

    #[inline]
    pub(super) fn remove(&mut self, id: &usize) -> bool {
        let slot = *id / 64;
        if *id >= self.dense_end {
            if !self.overflow.remove(&self.key(*id)) {
                return false;
            }
        } else {
            let Some(word) = self.words.get_mut(slot) else {
                return false;
            };
            let bit = 1u64 << (*id % 64);
            if *word & bit == 0 {
                return false;
            }
            *word &= !bit;
            if *word == 0 {
                self.blocks &= !(1u64 << slot);
            }
        }
        self.count -= 1;
        true
    }

    /// Prefix of eligible IDs in the word of the just-popped process.
    /// A hole is fine. An ineligible ready process ends the prefix.
    #[inline]
    pub(super) fn prefix(&self, first: usize, allowed: u64) -> u64 {
        let word = self.words[first / 64] | (1u64 << (first % 64));
        let blocked = word & !allowed;
        word & blocked.isolate_lowest_one().wrapping_sub(1)
    }

    #[inline]
    pub(super) fn consume(&mut self, first: usize, bits: u64) {
        let rest = bits & !(1u64 << (first % 64));
        if rest == 0 {
            return;
        }
        let slot = first / 64;
        debug_assert_eq!(self.words[slot] & rest, rest);
        self.words[slot] &= !rest;
        self.count -= rest.count_ones() as usize;
        if self.words[slot] == 0 {
            self.blocks &= !(1u64 << slot);
        }
    }

    #[inline]
    pub(super) fn pop_first(&mut self) -> Option<usize> {
        let id = if self.blocks == 0 {
            self.overflow.pop_first()?.1
        } else {
            let slot = self.blocks.trailing_zeros() as usize;
            let word = &mut self.words[slot];
            let bit = word.trailing_zeros() as usize;
            *word &= *word - 1;
            if *word == 0 {
                self.blocks &= self.blocks - 1;
            }
            slot * 64 + bit
        };
        self.count -= 1;
        Some(id)
    }

    pub(super) fn iter(&self) -> impl Iterator<Item = usize> + '_ {
        fn bits(mut mask: u64) -> impl Iterator<Item = usize> {
            std::iter::from_fn(move || {
                if mask == 0 {
                    return None;
                }
                let bit = mask.trailing_zeros() as usize;
                mask &= mask - 1;
                Some(bit)
            })
        }
        bits(self.blocks)
            .flat_map(|slot| bits(self.words[slot]).map(move |bit| slot * 64 + bit))
            .chain(self.overflow.iter().map(|&(_, id)| id))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ready_order_survives_wakes_during_a_drain() {
        let mut queue = ReadySet::new(usize::MAX);
        let mut reference = BTreeSet::new();
        let ids = [usize::MAX, 4096, 63, 64, 4095, 0, 65, 128, 8192, 63, 4097];
        for id in ids.into_iter().chain((0..4200).step_by(7).rev()) {
            assert_eq!(queue.insert(id), reference.insert(id));
            assert!(queue.contains(&id));
        }
        for id in (0..4200).step_by(11).chain(ids) {
            assert_eq!(queue.remove(&id), reference.remove(&id));
            assert!(!queue.contains(&id));
        }
        for id in [usize::MAX, 1, 3000, 4096, 0, 4095, 1, 63, 64] {
            assert_eq!(queue.pop_first(), reference.pop_first());
            assert_eq!(queue.insert(id), reference.insert(id));
            assert_eq!(queue.len(), reference.len());
            assert!(queue.iter().eq(reference.iter().copied()));
        }
        while !reference.is_empty() {
            assert_eq!(queue.pop_first(), reference.pop_first());
        }
        assert!(queue.is_empty());
        assert_eq!(queue.pop_first(), None);
    }

    #[test]
    fn ready_children_follow_birth_order_across_slot_reuse() {
        for roots in [2, 4095, 4096, 4100] {
            let mut queues = Queues::new(roots);
            for id in [roots, roots + 1, roots + 2, roots] {
                queues.spawn(id).unwrap();
            }
            for queue in [
                &mut queues.ready,
                &mut queues.observed,
                &mut queues.reactive,
            ] {
                queue.extend([roots, roots + 2, 1, roots + 1, roots - 1, 1, roots]);
                let mut expected = vec![1, roots - 1, roots + 1, roots + 2, roots];
                expected.dedup();
                assert!(queue.iter().eq(expected.iter().copied()));
                assert!(queue.remove(&(roots + 2)));
                assert!(!queue.contains(&(roots + 2)));
                assert!(queue.insert(roots + 2));
                for id in expected {
                    assert_eq!(queue.pop_first(), Some(id));
                }
                assert!(queue.is_empty());
            }
        }
    }

    #[test]
    fn checkpoint_replaces_all_three_regions() {
        let mut state = ProcessState::default();
        let mut queues = Queues::new(usize::MAX);
        queues.ready.extend([4096, 2, 64]);
        queues.observed.extend([4095, 65, 66]);
        queues.reactive.extend([8192, 0]);
        let mut saved = queues.capture(&state);
        let expected = saved.clone();
        queues.ready.extend([65, 4100]);
        queues.observed.clear();
        queues.reactive.insert(100);
        queues.restore(&mut saved);
        assert_eq!(saved, state);
        assert_eq!(queues.capture(&state), expected);
        queues.restore(&mut state);
        assert_eq!(queues.capture(&state), state);
    }

    #[test]
    fn prefix_stops_before_a_ready_barrier_and_consumes_only_the_executed_bits() {
        let mut ready = ReadySet::new(usize::MAX);
        ready.extend([64, 66, 68, 69, 127, 128, 4096]);
        let first = ready.pop_first().unwrap();
        let mask = ready.prefix(first, !(1 << 5));
        assert_eq!(mask, 0b10101);
        ready.consume(first, mask & 7);
        assert_eq!(ready.len(), 5);
        let next = ready.pop_first().unwrap();
        assert_eq!(next, 68);
        let tail = ready.prefix(next, u64::MAX);
        assert_eq!(tail, (1 << 63) | (1 << 5) | (1 << 4));
        ready.consume(next, tail);
        assert_eq!(ready.len(), 2);
        assert_eq!(ready.pop_first(), Some(128));
        assert_eq!(ready.pop_first(), Some(4096));
        assert!(ready.is_empty());
    }
}
