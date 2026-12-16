//! The timed scheduler usually wakes many nearby static process IDs at once.
//! Keep their ordering and deduplication without a tree lookup per activation.
//! A dynamically allocated process ID can be arbitrarily high.

use super::ProcessState;
use std::collections::BTreeSet;

#[derive(Default)]
pub(super) struct Queues {
    pub(super) ready: ReadySet,
    pub(super) observed: ReadySet,
    pub(super) reactive: ReadySet,
}

impl Queues {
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
        for (queue, saved) in [
            (&mut self.ready, &mut state.ready),
            (&mut self.observed, &mut state.observed),
            (&mut self.reactive, &mut state.reactive),
        ] {
            queue.clear();
            queue.extend(std::mem::take(saved));
        }
    }
}

/// Each occupied word has one bit in `blocks`. This bounds the bitmap at
/// 4096 IDs (512 bytes) and makes selecting the least ID constant time.
/// Larger IDs follow it in the same order, without expanding to the
/// largest dynamic ID ever used.
#[derive(Default)]
pub(super) struct ReadySet {
    blocks: u64,
    words: Vec<u64>,
    count: usize,
    overflow: BTreeSet<usize>,
}

impl ReadySet {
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
        if slot >= 64 {
            if !self.overflow.insert(id) {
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
        if slot >= 64 {
            return self.overflow.contains(id);
        }
        self.words
            .get(slot)
            .is_some_and(|word| word & (1u64 << (*id % 64)) != 0)
    }

    #[inline]
    pub(super) fn remove(&mut self, id: &usize) -> bool {
        let slot = *id / 64;
        if slot >= 64 {
            if !self.overflow.remove(id) {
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

    #[inline]
    pub(super) fn pop_first(&mut self) -> Option<usize> {
        let id = if self.blocks == 0 {
            self.overflow.pop_first()?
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
            .chain(self.overflow.iter().copied())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ready_order_survives_wakes_during_a_drain() {
        let mut queue = ReadySet::default();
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
    fn checkpoint_replaces_all_three_regions() {
        let mut state = ProcessState::default();
        let mut queues = Queues::default();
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
}
