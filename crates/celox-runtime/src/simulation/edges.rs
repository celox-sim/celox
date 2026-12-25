//! Edges of event signals: marking the domains that scheduled values,
//! process writes, publications and counters trigger.

use celox_design::edges::{LEVEL_UNKNOWN, scheduled_edge, settled_edge};

use super::round::Round;
use super::{SimulationState, edge_level};
use crate::{SignalSlot, backend::SimBackend};

impl<B: SimBackend> SimulationState<B> {
    /// Take the levels of the event signals as the baseline that edge
    /// detection compares against.
    #[inline(always)]
    pub(super) fn resample_clock_values(&mut self, backend: &B) {
        self.record_all_levels(backend);
    }

    /// Rebase edge detection after state was advanced outside this scheduler.
    pub fn synchronize_event_values(&mut self, backend: &B) {
        self.last_levels.fill(0);
        self.record_all_levels(backend);
    }

    /// Restore samples saved by a generated scheduler before it ran a slot.
    /// This preserves pending asynchronous edges when execution returns to the queue.
    pub fn restore_event_baselines(&mut self, levels: impl IntoIterator<Item = (usize, u8)>) {
        for (event, level) in levels {
            self.record_level(event, level);
        }
    }

    /// Whether an event signal changed outside the queue since its last sample.
    /// Callers must settle pending combinational writes before treating `false`
    /// as permission to bypass the queue's transition detection.
    pub fn has_unsampled_event_changes(&self, backend: &B) -> bool {
        self.model.topo_signals.iter().any(|&(signal, id)| {
            id != usize::MAX && self.level(backend, signal) != self.last_level(id)
        })
    }

    /// Whether a settled asynchronous reset has an active edge relative
    /// to the queue's last sample, including transitions to X or Z.
    pub fn has_unsampled_reset_edge(&self, backend: &B) -> bool {
        use celox_design::DomainKind::{ResetAsyncHigh, ResetAsyncLow};
        self.model.topo_signals.iter().any(|&(_, id)| {
            id != usize::MAX
                && matches!(
                    self.model.domain_kinds[id],
                    Some(ResetAsyncLow | ResetAsyncHigh)
                )
                && self.stable_edge_triggered(backend, id)
        })
    }

    // The four-state paths of the level helpers stay out of line, so that a
    // two-state design's callers keep the size and inlining they had before.

    /// The current edge level of an event signal (see [`edge_level`]).
    #[inline]
    pub(super) fn level(&self, backend: &B, signal: SignalSlot) -> u8 {
        if self.four_state {
            self.level_four_state(backend, signal)
        } else {
            edge_level::<false, _>(backend, signal)
        }
    }

    #[inline(never)]
    fn level_four_state(&self, backend: &B, signal: SignalSlot) -> u8 {
        edge_level::<true, _>(backend, signal)
    }

    /// The edge level of event `id` when edge detection last sampled it.
    #[inline]
    pub(super) fn last_level(&self, id: usize) -> u8 {
        self.last_levels.get(id).copied().unwrap_or_default()
    }

    /// Make `level` the baseline of event `id`'s next edge.
    #[inline]
    pub(super) fn record_level(&mut self, id: usize, level: u8) {
        if let Some(sample) = self.last_levels.get_mut(id) {
            *sample = level
                & if self.four_state {
                    1 | LEVEL_UNKNOWN
                } else {
                    1
                };
        }
    }

    /// Make every event's current level the baseline of its next edge.
    #[inline(always)]
    pub(super) fn record_all_levels(&mut self, backend: &B) {
        if self.four_state {
            self.record_levels_four_state(backend);
        } else {
            self.record_levels::<false>(backend);
        }
    }

    #[inline(never)]
    fn record_levels_four_state(&mut self, backend: &B) {
        self.record_levels::<true>(backend);
    }

    #[inline(always)]
    fn record_levels<const FOUR_STATE: bool>(&mut self, backend: &B) {
        if let Some(bytes) = &self.model.event_bytes {
            let state = crate::timing::StateView::new(backend);
            for (last, level) in self
                .last_levels
                .iter_mut()
                .zip(state.event_levels(bytes.clone()))
            {
                *last = level;
            }
            return;
        }
        if let Some(events) = &self.model.scalar_events {
            let state = crate::timing::StateView::new(backend);
            for &(offset, mask, id) in events {
                if id != usize::MAX {
                    self.last_levels[id] = state.scalar_level(offset, mask);
                }
            }
            return;
        }
        for index in 0..self.model.topo_signals.len() {
            let (signal, id) = self.model.topo_signals[index];
            if id == usize::MAX {
                continue;
            }
            let level = edge_level::<FOUR_STATE, _>(backend, signal);
            self.last_levels[id] = level;
        }
    }

    /// Whether a scheduled or process-driven change of event `id` from level
    /// `was` to `is` triggers its domain.
    #[inline]
    pub(super) fn scheduled_edge(&self, id: usize, was: u8, is: u8) -> bool {
        let kind = self.model.domain_kinds[id];
        if self.four_state {
            scheduled_edge::<true>(kind, was, is)
        } else {
            scheduled_edge::<false>(kind, was, is)
        }
    }

    // Scan with one shared view until a write is necessary. Marking a
    // trigger may mutate backend storage, so renew the view after each hit.
    fn mark_moved_counters(&mut self, backend: &mut B, mut mark: impl FnMut(usize)) {
        if let Some(range) = &self.model.counter_bytes {
            let state = crate::timing::StateView::new(backend);
            let current = state.bytes_at(range.start, range.len());
            if current == self.quiet_counters {
                return;
            }
            self.quiet_counters.clear();
            self.quiet_counters.extend_from_slice(current);
        }
        let mut triggers = self.model.counted_triggers.iter();
        while !triggers.as_slice().is_empty() {
            let state = crate::timing::StateView::new(backend);
            let changed = triggers.find(|trigger| {
                let value = state.counter_at(trigger.offset);
                let (index, kind) = trigger.seen;
                let seen = &mut self.process_state.domain_counters[index][kind];
                if value == *seen {
                    return false;
                }
                *seen = value;
                true
            });
            if let Some(trigger) = changed {
                // A mark can change storage seen later in this scan.
                // Only a pass without any marks certifies the snapshot.
                self.quiet_counters.clear();
                backend.mark_triggered_bit(trigger.id);
                mark(trigger.id);
            }
        }
    }

    /// Mark the domains whose counters moved since they last triggered.
    pub(super) fn mark_counted_domains(&mut self, backend: &mut B, round: &mut Round) {
        self.mark_moved_counters(backend, |id| {
            round.scheduled_trigger_ids.insert(id);
            round.counted_triggered.insert(id);
            round.track_stable_edges = true;
        });
    }

    /// Like [`Self::mark_counted_domains`], for the batch round: a counted
    /// occurrence is an edge even where the settled levels show none, so
    /// the marked domains are added to `approved`.
    pub(super) fn mark_counted_domains_in_batch(
        &mut self,
        backend: &mut B,
        approved: &mut Option<bit_set::BitSet>,
    ) {
        self.mark_moved_counters(backend, |id| {
            approved.get_or_insert_with(Default::default).insert(id);
        });
    }

    /// Mark the domains a scheduled or process-driven value of an event
    /// signal triggers, against the values of the last settled round.
    #[inline]
    pub(super) fn mark_scheduled_edges(
        &self,
        backend: &mut B,
        round: &mut Round,
        values: &[(usize, u8)],
    ) {
        for &(id, is) in values {
            round.track_stable_edges = true;
            // A signal written again compares with its preceding level.
            let was = round.previous(id, is, || self.last_level(id));
            if was != is
                && self
                    .model
                    .combinational_derived
                    .get(id)
                    .is_some_and(|derived| !derived.is_empty())
            {
                round.gating_sources.push(id);
            }
            if self.scheduled_edge(id, was, is) {
                round.scheduled_trigger_ids.insert(id);
                backend.mark_triggered_bit(id);
            }
        }
    }

    /// The edge level (see [`edge_level`]) of every event signal.
    pub(super) fn event_values(&self, backend: &B, values: &mut Vec<u8>) {
        values.clear();
        if let Some(bytes) = &self.model.event_bytes {
            let state = crate::timing::StateView::new(backend);
            values.extend(state.event_levels(bytes.clone()));
            return;
        }
        if let Some(events) = &self.model.scalar_events {
            let state = crate::timing::StateView::new(backend);
            values.extend(
                events
                    .iter()
                    .map(|&(offset, mask, _)| state.scalar_level(offset, mask)),
            );
            return;
        }
        values.extend(
            self.model
                .topo_signals
                .iter()
                .map(|(signal, _)| self.level(backend, *signal)),
        );
    }

    /// A process may pulse an event between two activations of the same
    /// batch. Advance just its possible sources, retaining every alias and
    /// the same transition order as a comparison of the complete images.
    pub(super) fn record_process_transitions(
        &self,
        backend: &B,
        round: &mut Round,
        process: usize,
    ) {
        if !self.shows_updates
            && self.model.processes.len() == self.kernel_count
            && let Some(events) = &self.model.scalar_events
            && let Some(Some(positions)) = self.model.process_events.get(process)
        {
            let state = crate::timing::StateView::new(backend);
            for &position in positions {
                let (offset, mask, _) = events[position];
                let new = state.scalar_level(offset, mask);
                let old = &mut round.before[position];
                if *old != new {
                    *old = new;
                    let id = self.model.topo_signals[position].1;
                    if id != usize::MAX {
                        round.transitions.push((id, new));
                    }
                }
            }
            return;
        }
        self.record_transitions(backend, round);
    }

    /// Record the event signals that changed since `round.before`.
    pub(super) fn record_transitions(&self, backend: &B, round: &mut Round) {
        self.event_values(backend, &mut round.after);
        if round.before == round.after {
            return;
        }
        for (((_, id), &old), &new) in self
            .model
            .topo_signals
            .iter()
            .zip(&round.before)
            .zip(&round.after)
        {
            if *id != usize::MAX && old != new {
                round.transitions.push((*id, new));
            }
        }
        std::mem::swap(&mut round.before, &mut round.after);
    }

    /// Mark the domains that edges among `transitions` trigger, even if the
    /// signals end at their old values, and keep them marked through the
    /// settles of this round.
    pub(super) fn mark_occurrences(
        &self,
        backend: &mut B,
        round: &mut Round,
        transitions: &[(usize, u8)],
    ) {
        for &(id, is) in transitions {
            let was = round.previous(id, is, || self.last_level(id));
            // Clocks computed from the signal are judged at the settle that
            // follows, as for the processes' writes (`mark_scheduled_edges`).
            if was != is
                && self
                    .model
                    .combinational_derived
                    .get(id)
                    .is_some_and(|derived| !derived.is_empty())
            {
                round.gating_sources.push(id);
            }
            let kind = self.model.domain_kinds[id];
            let triggered = if self.four_state {
                settled_edge::<true>(kind, was, is)
            } else {
                settled_edge::<false>(kind, was, is)
            };
            if triggered {
                round.occurrences.insert(id);
                round.scheduled_trigger_ids.insert(id);
                round.track_stable_edges = true;
                backend.mark_triggered_bit(id);
            }
        }
    }
}
