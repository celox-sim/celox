//! The round of a design without processes, and the stable-edge helpers it
//! calls, kept in one module.

use bit_set::BitSet;
use celox_design::edges::{LEVEL_UNKNOWN, settled_edge};

use super::SimulationState;
use super::host::SimulationExecutor;
use crate::{
    SignalSlot,
    backend::SimBackend,
    scheduler::SimEvent,
    timing::{Halt, read},
};

/// The level of an event signal: its value bits, without the unused bits
/// above its width that share its storage byte. Backends need not keep those
/// bits clear (a four-state X initialization sets them), so a one-bit clock
/// that reads as a whole byte would stay "high" after it falls.
pub(crate) fn event_level<B: SimBackend>(backend: &B, signal: SignalSlot) -> u8 {
    let value: u8 = backend.get_as(signal);
    match signal.width {
        width @ 1..8 => value & ((1u8 << width) - 1),
        _ => value,
    }
}

/// The edge level (see [`celox_design::edges`]) of an event signal: 0, 1,
/// or, in a four-state design, [`LEVEL_UNKNOWN`] with the value bit for x
/// and z. `FOUR_STATE` is the design's state mode; a two-state design reads
/// only the value bits, as [`event_level`] does.
#[inline]
pub(crate) fn edge_level<const FOUR_STATE: bool, B: SimBackend>(
    backend: &B,
    signal: SignalSlot,
) -> u8 {
    // Match the scalar event snapshots taken before process writes.
    // Both the stable edge filter and the new baseline only need bit 0
    // of the value and (when present) the adjacent unknown plane.
    if signal.width == 1 && signal.array_layout.is_none() {
        return crate::timing::StateView::new(backend)
            .scalar_level(signal.offset, u8::from(FOUR_STATE && signal.is_4state));
    }
    let value = u8::from(event_level(backend, signal) != 0);
    if FOUR_STATE && signal.is_4state && event_unknown(backend, signal) {
        value | LEVEL_UNKNOWN
    } else {
        value
    }
}

/// Whether a four-state event signal has unknown bits. Its mask plane
/// follows its value bytes in the state image.
#[inline]
fn event_unknown<B: SimBackend>(backend: &B, signal: SignalSlot) -> bool {
    let mask = SignalSlot {
        offset: signal.offset + celox_state_layout::get_byte_size(signal.width),
        width: signal.width,
        is_4state: false,
        array_layout: None,
    };
    event_level(backend, mask) != 0
}

impl<B: SimBackend> SimulationState<B> {
    #[inline(always)]
    pub(super) fn stable_edge_triggered(&self, backend: &B, id: usize) -> bool {
        if self.four_state {
            self.stable_edge_triggered_four_state(backend, id)
        } else {
            self.stable_edge_triggered_in::<false>(backend, id)
        }
    }

    #[inline(never)]
    fn stable_edge_triggered_four_state(&self, backend: &B, id: usize) -> bool {
        self.stable_edge_triggered_in::<true>(backend, id)
    }

    #[inline(always)]
    fn stable_edge_triggered_in<const FOUR_STATE: bool>(&self, backend: &B, id: usize) -> bool {
        let Some((signal, _)) = self
            .model
            .topo_signals
            .get(self.model.signal_index_by_id[id])
        else {
            return true;
        };
        let was = self.last_level(id);
        let is = edge_level::<FOUR_STATE, _>(backend, *signal);
        settled_edge::<FOUR_STATE>(self.model.domain_kinds[id], was, is)
    }

    // Judge each derived domain at its settled level and advance its
    // baseline even for a transition that does not trigger this edge.
    // Only a missing event signal is unconditionally approved.
    pub(super) fn judge_derived(
        &mut self,
        backend: &mut B,
        source: usize,
        mut approve: impl FnMut(usize),
    ) {
        let derived = &self.model.combinational_derived[source];
        if let Some(events) = &self.model.scalar_events {
            let mut ids = derived.iter();
            while !ids.as_slice().is_empty() {
                // A mark can write backend storage. Share a view across
                // inactive gates and renew it after each mark.
                let state = crate::timing::StateView::new(backend);
                let hit = ids.find(|&&id| {
                    let Some(&(offset, mask, _)) = events.get(self.model.signal_index_by_id[id])
                    else {
                        return true;
                    };
                    let is = state.scalar_level(offset, mask);
                    let was = self.last_levels[id];
                    if was == is {
                        return false;
                    }
                    // scalar_level already strips the padding of both planes.
                    self.last_levels[id] = is;
                    let kind = self.model.domain_kinds[id];
                    if self.four_state {
                        settled_edge::<true>(kind, was, is)
                    } else {
                        settled_edge::<false>(kind, was, is)
                    }
                });
                if let Some(&id) = hit {
                    backend.mark_triggered_bit(id);
                    approve(id);
                }
            }
            return;
        }
        for index in 0..derived.len() {
            let id = self.model.combinational_derived[source][index];
            if self.stable_edge_triggered(backend, id) {
                backend.mark_triggered_bit(id);
                approve(id);
            }
            if let Some(&(signal, _)) = self
                .model
                .topo_signals
                .get(self.model.signal_index_by_id[id])
            {
                let level = self.level(backend, signal);
                self.record_level(id, level);
            }
        }
    }

    /// A process or the host can change a gate input alongside a scheduled
    /// edge. Include all settled edges before an active commit or #0 advances
    /// the baseline, so the domains sample the same pre-NBA state (IEEE
    /// 1800-2023 4.5). Retain scheduled pulses even when their settled levels
    /// no longer show an edge.
    pub(super) fn mark_settled_and_scheduled(&self, backend: &mut B, scheduled: &BitSet) {
        self.replace_triggers_with_stable_edges(backend);
        for id in scheduled.iter() {
            backend.mark_triggered_bit(id);
        }
    }

    pub(super) fn replace_triggers_with_stable_edges(&self, backend: &mut B) {
        if self.four_state {
            self.replace_triggers_in::<true>(backend);
        } else {
            self.replace_triggers_in::<false>(backend);
        }
    }

    fn replace_triggers_in<const FOUR_STATE: bool>(&self, backend: &mut B) {
        backend.clear_triggered_bits();
        if let Some(bytes) = &self.model.event_bytes {
            let mut start = 0;
            while start < bytes.len() / 2 {
                // A mark may write backend memory. Resume with a fresh
                // view at the first pair we have not sampled yet.
                let hit = crate::timing::StateView::new(backend)
                    .event_levels(bytes.start + 2 * start..bytes.end)
                    .zip(start..)
                    .find(|&(is, id)| {
                        let was = self.last_levels[id];
                        was != is
                            && settled_edge::<FOUR_STATE>(self.model.domain_kinds[id], was, is)
                    });
                let Some((_, id)) = hit else {
                    break;
                };
                backend.mark_triggered_bit(id);
                start = id + 1;
            }
            return;
        }
        if let Some(events) = &self.model.scalar_events {
            let mut events = events.iter();
            while !events.as_slice().is_empty() {
                let state = crate::timing::StateView::new(backend);
                let edge = events.find(|&&(offset, mask, id)| {
                    if id == usize::MAX {
                        return false;
                    }
                    let was = self.last_level(id);
                    let is = state.scalar_level(offset, mask);
                    was != is && settled_edge::<FOUR_STATE>(self.model.domain_kinds[id], was, is)
                });
                if let Some(&(_, _, id)) = edge {
                    backend.mark_triggered_bit(id);
                }
            }
            return;
        }
        for (signal, id) in &self.model.topo_signals {
            if *id == usize::MAX {
                continue;
            }
            let was = self.last_level(*id);
            let is = edge_level::<FOUR_STATE, _>(backend, *signal);
            if settled_edge::<FOUR_STATE>(self.model.domain_kinds[*id], was, is) {
                backend.mark_triggered_bit(*id);
            }
        }
    }

    /// The round of a design without processes: the batch step as it was
    /// before process rounds, kept apart from [`Self::step_round`] so that
    /// such designs run its code unchanged. Counted signals add only a
    /// check of their counters after each evaluation.
    pub(super) fn batch_round<E>(
        &mut self,
        executor: &mut E,
        current_time: u64,
        events_to_process: Vec<SimEvent<B>>,
    ) -> Result<(), Halt>
    where
        E: SimulationExecutor<Backend = B>,
    {
        let num_events = executor.backend().num_events();
        let counted = !self.model.counted.is_empty();
        for event in &events_to_process {
            let backend = executor.backend_mut();
            match counted
                .then(|| self.model.counted_by_offset.get(&event.signal.offset))
                .flatten()
            {
                Some(&counted) => {
                    let old = read(backend, event.signal);
                    backend.set(event.signal, event.next_val);
                    let new = read(backend, event.signal);
                    self.model.counted[counted].refs.bump(backend, &old, &new);
                }
                None => backend.set(event.signal, event.next_val),
            }
            // Each scheduled value is an update of its own.
            self.report_update(executor)?;
        }

        let mut triggered_domains = BitSet::with_capacity(num_events);
        let mut discovered_in_this_step = BitSet::with_capacity(num_events);
        let mut scheduled_trigger_ids = BitSet::with_capacity(num_events);
        // An external drive may already have been combinationally evaluated
        // by a testbench read. Compare against our saved baseline even if that
        // evaluation's transient trigger bits have since been cleared.
        let mut track_stable_edges = events_to_process.is_empty();
        executor.backend_mut().clear_triggered_bits();

        let scheduled = events_to_process.iter().flat_map(|event| {
            self.model
                .signal_to_ids
                .get(&event.signal)
                .into_iter()
                .flatten()
                .map(move |&id| (id, u8::from(event.next_val != 0)))
        });
        // Scheduled signals that changed level and gate derived clocks.
        let mut gating_sources = Vec::new();
        for (id, is) in scheduled {
            track_stable_edges = true;
            let was = self.last_level(id);
            if was != is
                && self
                    .model
                    .combinational_derived
                    .get(id)
                    .is_some_and(|derived| !derived.is_empty())
            {
                gating_sources.push(id);
            }
            if self.scheduled_edge(id, was, is) {
                scheduled_trigger_ids.insert(id);
                executor.backend_mut().mark_triggered_bit(id);
            }
        }

        executor.eval_comb()?;
        if track_stable_edges {
            self.mark_settled_and_scheduled(executor.backend_mut(), &scheduled_trigger_ids);
        }
        // Clocks computed from a changed scheduled signal, such as
        // `clk & enable`, change at the same instant, in the active region
        // before any nonblocking update (IEEE 1800-2023 4.4.2, 4.5): their
        // edges are judged now, from the state before any domain commits, and
        // their domains evaluate together with the scheduled ones. Their
        // levels at this instant become the baseline for the rounds after the
        // commit, where a gate the commit moves (an enable register rising
        // with the edge) gives a further edge, as the update events of the
        // NBA region do.
        let mut edge_approved: Option<BitSet> = None;
        if counted {
            self.mark_counted_domains_in_batch(executor.backend_mut(), &mut edge_approved);
        }
        for &source in &gating_sources {
            self.judge_derived(executor.backend_mut(), source, |id| {
                edge_approved
                    .get_or_insert_with(|| BitSet::with_capacity(num_events))
                    .insert(id);
            });
        }

        self.report_update(executor)?;
        let mut comb_already_done = false;
        loop {
            let mut any_new_outer_loop_trigger = false;
            let mut newly_triggered = Vec::new();

            loop {
                let mut any_new_sequential_trigger = false;
                let marked_bits = executor.backend().get_triggered_bits();
                executor.backend_mut().clear_triggered_bits();

                let mut can_use_eval_apply =
                    triggered_domains.is_empty() && marked_bits.count() == 1;
                if can_use_eval_apply {
                    let single_id = marked_bits.iter().next().expect("one marked trigger");
                    let info = self.model.event_info[single_id];
                    can_use_eval_apply = !info.is_cascaded && !info.may_halt;
                    if can_use_eval_apply {
                        if let Some(event) = info.eval_ff_event {
                            discovered_in_this_step.insert(single_id);
                            triggered_domains.insert(info.canonical_id);
                            any_new_outer_loop_trigger = true;
                            executor.stage_external_event(event, current_time)?;
                            executor.eval_apply_ff_at(event)?;
                            executor.fire_external_event(event, current_time)?;
                            self.report_update(executor)?;
                            executor.eval_comb()?;
                            if track_stable_edges {
                                self.replace_triggers_with_stable_edges(executor.backend_mut());
                            }
                            if counted {
                                self.mark_counted_domains_in_batch(
                                    executor.backend_mut(),
                                    &mut edge_approved,
                                );
                            }
                            self.report_update(executor)?;
                            comb_already_done = true;
                            break;
                        }
                    }
                }

                for id in marked_bits.iter() {
                    if discovered_in_this_step.contains(id) {
                        continue;
                    }
                    let info = self.model.event_info[id];
                    if triggered_domains.contains(info.canonical_id) {
                        continue;
                    }
                    // Native trigger bits can be coarse hints raised by a
                    // working-region write before its commit. A derived clock
                    // must have the requested stable edge before its FFs run.
                    if info.is_cascaded
                        && !edge_approved.as_ref().is_some_and(|ids| ids.contains(id))
                        && !self.stable_edge_triggered(executor.backend(), id)
                    {
                        continue;
                    }
                    discovered_in_this_step.insert(id);
                    triggered_domains.insert(info.canonical_id);
                    any_new_sequential_trigger = true;
                    newly_triggered.push(info.canonical_id);

                    if let Some(event) = info.eval_only_event {
                        executor.stage_external_event(
                            info.eval_ff_event.unwrap_or(event),
                            current_time,
                        )?;
                        executor.eval_only_ff_at(event)?;
                    } else if let Some(event) = info.eval_ff_event {
                        executor.stage_external_event(event, current_time)?;
                        executor.eval_apply_ff_at(event)?;
                    } else {
                        unreachable!(
                            "FF trigger discovered without a corresponding execution unit"
                        );
                    }
                }

                if !any_new_sequential_trigger {
                    break;
                }
            }

            if newly_triggered.is_empty() && !any_new_outer_loop_trigger {
                break;
            }

            for id in &newly_triggered {
                if let Some(event) = self.model.event_info[*id].apply_event {
                    executor.apply_ff_at(event)?;
                }
            }
            for id in &newly_triggered {
                if let Some(event) = self.model.event_info[*id].eval_ff_event {
                    executor.fire_external_event(event, current_time)?;
                }
            }
            self.report_update(executor)?;

            if comb_already_done {
                comb_already_done = false;
            } else {
                executor.eval_comb()?;
                if track_stable_edges {
                    self.replace_triggers_with_stable_edges(executor.backend_mut());
                }
                if counted {
                    self.mark_counted_domains_in_batch(executor.backend_mut(), &mut edge_approved);
                }
                self.report_update(executor)?;
            }
        }

        self.resample_clock_values(executor.backend());

        self.rearm_clocks(current_time, &events_to_process)
    }
}
