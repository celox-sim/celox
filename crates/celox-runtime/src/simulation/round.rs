//! Rounds of a time slot with processes: settling,
//! derived-clock edges, domains evaluated before an inactive region and
//! their publication.

use bit_set::BitSet;
use celox_design::edges::settled_edge;

use super::host::SimulationExecutor;
use super::nba::{restore_working_image, working_image};
use super::{EventInfo, SimulationState, Suspended};
use crate::{
    SignalSlot, SimulatorErrorCode,
    backend::SimBackend,
    scheduler::SimEvent,
    timing::{Halt, read, write_gated},
};

/// Bookkeeping of one round of a time slot.
#[derive(Default)]
pub(super) struct Round {
    // A domain can be reached through multiple event aliases. Retain
    // the canonical set and the ordered publication list between rounds.
    triggered_domains: BitSet,
    newly_triggered: Vec<usize>,
    /// The round's process phase is the reactive region set's: it runs
    /// program processes, and the design activity they create follows it
    /// (IEEE 1800-2023 4.5).
    pub(super) reactive: bool,
    /// The stopped process resumes before any newly woken ready processes.
    pub(super) resume_process: Option<usize>,
    /// Event ids whose trigger survives the settling filter.
    pub(super) scheduled_trigger_ids: BitSet,
    /// Domains a round ended before evaluating, because a process the
    /// publication woke runs first (see `continue_round`): the next
    /// round's `reset` moves them into `scheduled_trigger_ids`, since
    /// their event signals may be copies the settling filter cannot
    /// judge again from levels.
    carried_triggers: BitSet,
    pub(super) track_stable_edges: bool,
    /// Event ids a counter triggered; they bypass the stable-edge test of
    /// cascaded domains, since a counted pulse may end at its old value.
    pub(super) counted_triggered: BitSet,
    /// Domains evaluated before an inactive region, in evaluation order,
    /// with the working image of an evaluation that a later one of the
    /// same domain superseded (IEEE 1800-2023 4.5: their nonblocking
    /// assignments wait for the NBA region).
    deferred: Vec<(usize, Option<Vec<u8>>)>,
    /// Latest deferred evaluation by canonical domain. Indices may survive
    /// a drain or reset, so always check the entry's domain before use.
    deferred_index: Vec<usize>,
    /// Kernels ran in this round, so pending nonblocking flags may be set.
    pub(super) kernels_ran: bool,
    pub(super) nba_published: bool,
    /// Event-signal levels (see [`super::edge_level`]) scheduled or written
    /// by processes, not yet marked.
    pub(super) transitions: Vec<(usize, u8)>,
    /// Event-signal levels before and after a process run.
    pub(super) before: Vec<u8>,
    pub(super) after: Vec<u8>,
    /// Event ids a pulse of several publications triggered; like counted
    /// triggers they survive settling and bypass the stable-edge test.
    pub(super) occurrences: BitSet,
    /// A domain published several evaluations and `transitions` records
    /// the event signals they changed.
    publishing: bool,
    /// Event ids whose level change gates combinationally derived clocks,
    /// not yet judged.
    pub(super) gating_sources: Vec<usize>,
    /// Derived clocks whose edge was judged at their source's change; they
    /// bypass the stable-edge test of cascaded domains.
    edge_approved: BitSet,
    /// The latest value of each event signal among the transitions marked
    /// since the baseline (`last_levels`) was last taken, valid where
    /// the stamp equals `generation`: a value written in one wave of the
    /// active region is the previous value of the next wave's write.
    latest: Vec<(u32, u8)>,
    generation: u32,
}

impl Round {
    fn defer(&mut self, id: usize) {
        if self.deferred_index.len() <= id {
            self.deferred_index.resize(id + 1, usize::MAX);
        }
        self.deferred_index[id] = self.deferred.len();
        self.deferred.push((id, None));
    }

    /// Only the last evaluation of a domain can still own its working state.
    /// A second trigger after it was saved must not replace that snapshot.
    fn supersede(&mut self, id: usize, snapshot: impl FnOnce() -> Vec<u8>) {
        if let Some(&index) = self.deferred_index.get(id)
            && let Some((domain, image)) = self.deferred.get_mut(index)
            && *domain == id
            && image.is_none()
        {
            *image = Some(snapshot());
        }
    }

    /// Start a scan of transitions over `events` event ids against a new
    /// baseline.
    fn begin_scan(&mut self, events: usize) {
        if self.latest.len() < events {
            self.latest.resize(events, (0, 0));
        }
        self.generation = self.generation.wrapping_add(1);
        if self.generation == 0 {
            // Stamps of an earlier wrap must not match.
            self.latest.fill((0, 0));
            self.generation = 1;
        }
    }

    /// The level event `id` had before this transition: its latest level in
    /// the scan, or `baseline`; records `value` as its latest.
    pub(super) fn previous(&mut self, id: usize, value: u8, baseline: impl FnOnce() -> u8) -> u8 {
        let (stamp, latest) = std::mem::replace(&mut self.latest[id], (self.generation, value));
        if stamp == self.generation {
            latest
        } else {
            baseline()
        }
    }
}

impl Round {
    /// Start a round, keeping the buffers of earlier ones.
    fn reset(&mut self, track_stable_edges: bool, reactive: bool) {
        self.reactive = reactive;
        self.resume_process = None;
        self.scheduled_trigger_ids.make_empty();
        self.scheduled_trigger_ids
            .union_with(&self.carried_triggers);
        self.track_stable_edges = track_stable_edges;
        self.counted_triggered.make_empty();
        self.occurrences.make_empty();
        self.occurrences.union_with(&self.carried_triggers);
        self.publishing = false;
        self.gating_sources.clear();
        self.edge_approved.make_empty();
        // A carried cascaded edge keeps its approval through the process
        // phase's inactive-region filter, whose baseline has moved on.
        self.edge_approved.union_with(&self.carried_triggers);
        self.carried_triggers.make_empty();
        self.deferred.clear();
        self.kernels_ran = false;
        self.nba_published = false;
        self.transitions.clear();
    }
}

impl<B: SimBackend> SimulationState<B> {
    /// Show the host an update of the slot
    /// ([`super::host::HostBoundary::after_update`]) and settle what it
    /// writes, until it writes nothing.
    #[inline]
    pub(super) fn report_update<E>(&mut self, executor: &mut E) -> Result<(), Halt>
    where
        E: SimulationExecutor<Backend = B>,
    {
        if self.shows_updates {
            self.show_update(executor)
        } else {
            Ok(())
        }
    }

    #[cold]
    #[inline(never)]
    fn show_update<E>(&mut self, executor: &mut E) -> Result<(), Halt>
    where
        E: SimulationExecutor<Backend = B>,
    {
        while executor.after_update(self.scheduler.time)? {
            self.charge_pass()?;
            // The writes are blocking updates of the host: the waits see
            // them, and the logic they drive settles, which is another
            // update.
            for (signal, value) in executor.take_host_writes() {
                self.observe_host_write(signal, &value);
            }
            executor.eval_comb()?;
            self.observe_driven(executor.backend_mut())?;
        }
        Ok(())
    }

    /// Settle combinational logic after the round's sources changed, and
    /// keep the triggers the round considers stable.
    #[inline]
    pub(super) fn settle_marked<E>(
        &mut self,
        executor: &mut E,
        round: &mut Round,
    ) -> Result<(), Halt>
    where
        E: SimulationExecutor<Backend = B>,
    {
        executor.eval_comb()?;
        if round.track_stable_edges {
            self.mark_settled_and_scheduled(executor.backend_mut(), &round.scheduled_trigger_ids);
            // Derived clocks judged at an earlier settle of the round keep
            // their edge until their domain evaluates; their baseline
            // already moved.
            for id in round.edge_approved.iter() {
                executor.backend_mut().mark_triggered_bit(id);
            }
        }
        if !round.gating_sources.is_empty() {
            self.judge_derived_edges(executor.backend_mut(), round);
        }
        if !self.model.counted.is_empty() {
            self.mark_counted_domains(executor.backend_mut(), round);
        }
        self.report_update(executor)
    }

    /// Host-created edges are valid independently of the suspended round's
    /// pending source edges. Keep them through subsequent process settles,
    /// including when an inactive region advances the edge baselines.
    pub(super) fn settle_host_resume<E>(
        &mut self,
        executor: &mut E,
        round: &mut Round,
        before_host: &[u8],
    ) -> Result<(), Halt>
    where
        E: SimulationExecutor<Backend = B>,
    {
        self.settle_marked(executor, round)?;
        self.mark_host_edges(executor.backend_mut(), round, before_host);
        Ok(())
    }

    // The global baseline may precede another transition (including
    // a filtered pre-stop edge). Compare with the levels immediately
    // before the host's writes. Mark new edges alongside the pending
    // sources, before the first NBA publication can change their inputs.
    fn mark_host_edges(&mut self, backend: &mut B, round: &mut Round, before_host: &[u8]) {
        for (index, &was) in before_host.iter().enumerate() {
            let (signal, id) = self.model.topo_signals[index];
            if id == usize::MAX {
                continue;
            }
            let is = self.level(backend, signal);
            round.previous(id, is, || was);
            if was == is {
                continue;
            }
            let kind = self.model.domain_kinds[id];
            let triggered = if self.four_state {
                settled_edge::<true>(kind, was, is)
            } else {
                settled_edge::<false>(kind, was, is)
            };
            if triggered {
                round.edge_approved.insert(id);
                backend.mark_triggered_bit(id);
            }
            // Opposite-edge aliases also need the intermediate level for a
            // reversal in this round. Leave unaffected baselines alone.
            self.record_level(id, is);
        }
    }

    fn observe_domains<E>(
        &mut self,
        executor: &mut E,
        current_time: u64,
        round: &mut Round,
    ) -> Result<bool, Halt>
    where
        E: SimulationExecutor<Backend = B>,
    {
        // `after` is scratch between transition scans. `before` may still
        // hold the baseline of a deferred evaluation.
        let mut levels = std::mem::take(&mut round.after);
        self.event_values(executor.backend(), &mut levels);
        let wrote = executor.before_domains(current_time)?;
        if wrote {
            for (signal, value) in executor.take_host_writes() {
                self.observe_host_write(signal, &value);
            }
            executor.eval_comb()?;
            self.mark_host_edges(executor.backend_mut(), round, &levels);
            self.observe_driven(executor.backend_mut())?;
        }
        round.after = levels;
        Ok(wrote)
    }

    /// Clocks computed from a changed scheduled or process-driven signal,
    /// such as `clk & enable`, change at the same instant, in the active
    /// region before any nonblocking update (IEEE 1800-2023 4.4.2, 4.5):
    /// their edges are judged now, from the state before any domain commits,
    /// and their domains evaluate together with the source's. Their levels
    /// at this instant become the baseline for the rounds after the commit,
    /// where a gate the commit moves (an enable register rising with the
    /// edge) gives a further edge, as the update events of the NBA region do.
    fn judge_derived_edges(&mut self, backend: &mut B, round: &mut Round) {
        for source in round.gating_sources.drain(..) {
            self.judge_derived(backend, source, |id| {
                round.edge_approved.insert(id);
            });
        }
    }

    /// A marked trigger evaluates a domain that commits its blocking
    /// results in the active region (the filter of
    /// [`Self::evaluate_before_inactive`]).
    pub(super) fn active_commit_triggered(&self, backend: &B, round: &Round) -> bool {
        if self.model.active_commits.is_empty() {
            return false;
        }
        backend.get_triggered_bits().iter().any(|id| {
            let info = self.model.event_info[id];
            info.canonical_id != usize::MAX
                && info.eval_only_event.is_some()
                && self.model.active_commits.contains(info.canonical_id)
                && (!info.is_cascaded
                    || round.counted_triggered.contains(id)
                    || round.edge_approved.contains(id)
                    || self.stable_edge_triggered(backend, id))
        })
    }

    /// Evaluate the triggered domains before an inactive region runs. Their
    /// nonblocking assignments stay in the working state until the NBA
    /// region. A domain that commits its blocking results does so now, in
    /// the active region: combinational logic follows them and the domains
    /// their edges trigger are marked. Returns whether a domain committed
    /// its blocking results.
    pub(super) fn evaluate_before_inactive<E>(
        &mut self,
        executor: &mut E,
        current_time: u64,
        round: &mut Round,
    ) -> Result<bool, Halt>
    where
        E: SimulationExecutor<Backend = B>,
    {
        let marked = executor.backend().get_triggered_bits();
        executor.backend_mut().clear_triggered_bits();
        if !self.model.active_commits.is_empty() {
            // The levels before any blocking result is committed.
            self.event_values(executor.backend(), &mut round.before);
        }
        let mut evaluated = BitSet::new();
        let mut committed = false;
        let mut unsplit = Vec::new();
        for id in marked.iter() {
            let info = self.model.event_info[id];
            if info.canonical_id == usize::MAX || evaluated.contains(info.canonical_id) {
                continue;
            }
            if info.is_cascaded
                && !round.counted_triggered.contains(id)
                && !round.edge_approved.contains(id)
                && !self.stable_edge_triggered(executor.backend(), id)
            {
                continue;
            }
            evaluated.insert(info.canonical_id);
            if info.eval_only_event.is_none() {
                // Without a separate evaluation unit the domain cannot
                // publish later; it evaluates with the remaining domains.
                unsplit.push(id);
                continue;
            }
            round.edge_approved.remove(id);
            // This occurrence has now evaluated. Keeping it until NBA would
            // replay it when an unrelated publication triggers another wave.
            round.occurrences.remove(id);
            committed |= self.model.active_commits.contains(info.canonical_id);
            self.evaluate_deferred(executor, current_time, round, info)?;
        }
        // Edges the committed blocking results give, directly or through
        // combinational logic, are occurrences of this active region.
        let mut occurred = Vec::new();
        if committed {
            let pending = executor.backend().get_triggered_bits();
            executor.eval_comb()?;
            // The settle's own trigger marks are replaced by the edges judged
            // against the levels before the commits.
            executor.backend_mut().clear_triggered_bits();
            self.record_transitions(executor.backend(), round);
            let transitions = std::mem::take(&mut round.transitions);
            round.begin_scan(self.model.domain_kinds.len());
            self.mark_occurrences(executor.backend_mut(), round, &transitions);
            occurred.extend(executor.backend().get_triggered_bits().iter());
            executor.backend_mut().clear_triggered_bits();
            for id in pending.iter() {
                executor.backend_mut().mark_triggered_bit(id);
            }
            round.transitions = transitions;
            round.transitions.clear();
        }
        // The edges are consumed: later rounds compare against the values
        // they were evaluated at.
        self.synchronize_event_values(executor.backend());
        round.begin_scan(self.model.domain_kinds.len());
        round.scheduled_trigger_ids.make_empty();
        round.counted_triggered.make_empty();
        for id in unsplit.into_iter().chain(occurred) {
            // The edge stays approved: the new baseline no longer shows it.
            executor.backend_mut().mark_triggered_bit(id);
            round.scheduled_trigger_ids.insert(id);
            round.edge_approved.insert(id);
        }
        if committed {
            self.report_update(executor)?;
        }
        Ok(committed)
    }

    fn evaluate_deferred<E>(
        &mut self,
        executor: &mut E,
        current_time: u64,
        round: &mut Round,
        info: EventInfo<B>,
    ) -> Result<(), Halt>
    where
        E: SimulationExecutor<Backend = B>,
    {
        round.supersede(info.canonical_id, || working_image(executor.backend()));
        let Some(event) = info.eval_only_event else {
            return Err(SimulatorErrorCode::InternalError.into());
        };
        executor.stage_external_event(info.eval_ff_event.unwrap_or(event), current_time)?;
        executor.eval_only_ff_at(event)?;
        round.defer(info.canonical_id);
        Ok(())
    }

    /// Apply the domains evaluated before an inactive region.
    fn apply_deferred<E>(&mut self, executor: &mut E, round: &mut Round) -> Result<Vec<usize>, Halt>
    where
        E: SimulationExecutor<Backend = B>,
    {
        let mut deferred = std::mem::take(&mut round.deferred);
        if deferred.is_empty() {
            return Ok(Vec::new());
        }
        let superseded = deferred.iter().any(|(_, image)| image.is_some());
        if superseded {
            // A domain publishes several evaluations, each an update of its
            // outputs: waits and event domains see each one.
            self.event_values(executor.backend(), &mut round.before);
            round.transitions.clear();
            let live = working_image(executor.backend());
            for (id, image) in &deferred {
                if let Some(image) = image {
                    restore_working_image(executor.backend_mut(), image);
                    if let Some(event) = self.model.event_info[*id].apply_event {
                        executor.apply_ff_at(event)?;
                    }
                    self.record_transitions(executor.backend(), round);
                    self.observe_driven_unsettled(executor.backend_mut())?;
                }
            }
            restore_working_image(executor.backend_mut(), &live);
        }
        let mut applied = Vec::new();
        for (id, image) in deferred.drain(..) {
            if image.is_none() {
                if let Some(event) = self.model.event_info[id].apply_event {
                    executor.apply_ff_at(event)?;
                }
                applied.push(id);
            }
        }
        // The domains' last evaluations may still publish with the NBA
        // region: their edges are marked once that is done.
        round.deferred = deferred;
        round.publishing = superseded;
        Ok(applied)
    }

    /// After the NBA region of a round in which a domain published several
    /// evaluations: see the last publication and mark the domains the
    /// edges among all of them trigger.
    fn finish_publications(&self, backend: &mut B, round: &mut Round) {
        if !std::mem::take(&mut round.publishing) {
            return;
        }
        self.record_transitions(backend, round);
        let transitions = std::mem::take(&mut round.transitions);
        self.mark_occurrences(backend, round, &transitions);
        round.transitions = transitions;
        round.transitions.clear();
    }

    /// Apply `events_to_process`, run the ready processes, and settle the
    /// edges they cause.
    ///
    /// A round is the batch step of a time slot with a process phase in
    /// front of the flip-flop domains (IEEE 1800-2023 4.5): processes run
    /// in the active region, the domains they and the scheduled values
    /// trigger evaluate, zero-delay processes run in the inactive region,
    /// and only then are nonblocking assignments published. A round
    /// without ready processes and counted signals does exactly the batch
    /// step. In a `reactive` round the process phase is that of the reactive
    /// region set, and the domains its processes trigger evaluate after it.
    pub(super) fn step_round<E>(
        &mut self,
        executor: &mut E,
        current_time: u64,
        events_to_process: Vec<SimEvent<B>>,
        ready_processes: Vec<usize>,
        entry: bool,
        reactive: bool,
    ) -> Result<(), Halt>
    where
        E: SimulationExecutor<Backend = B>,
    {
        self.advance_time(executor.backend_mut(), current_time);
        // The host's interest holds for the round.
        self.shows_updates = executor.observes_updates();
        if !self.model.timed {
            return self.batch_round(executor, current_time, events_to_process);
        }
        // Host writes the waits must see one at a time.
        for (signal, value) in executor.take_host_writes() {
            self.observe_host_write(signal, &value);
        }

        for (index, event) in events_to_process.iter().enumerate() {
            let signal = event.signal;
            let value = event.next_val;
            if let Some(&counted) = self.model.counted_by_offset.get(&signal.offset) {
                let backend = executor.backend_mut();
                let old = read(backend, signal);
                backend.set(signal, value);
                let new = read(backend, signal);
                self.model.counted[counted].refs.bump(backend, &old, &new);
                // The gate as the scheduled values before this one left it.
                for term in self
                    .model
                    .gated_writes
                    .get(&signal.offset)
                    .into_iter()
                    .flatten()
                {
                    term.bump(backend, &old, &new);
                }
            } else if !self.model.gated_writes.is_empty()
                && let Some(gated) = self.model.gated_writes.get(&signal.offset)
            {
                write_gated(executor.backend_mut(), signal, gated, |backend| {
                    backend.set(signal, value)
                });
            } else {
                executor.backend_mut().set(signal, value);
            }
            // A signal the batch writes again pulses: its waits see each
            // value. So do they when the host sees the update, whose writes
            // may restore the value. Otherwise one check after the batch
            // sees the edge.
            if !self.process_state.waiters.is_empty()
                && (self.shows_updates
                    || events_to_process[index + 1..]
                        .iter()
                        .any(|later| later.signal == signal))
            {
                self.observe(executor.backend_mut(), Some(signal))?;
            }
            // Each scheduled value is an update of its own.
            self.report_update(executor)?;
        }
        if !self.process_state.waiters.is_empty() && !events_to_process.is_empty() {
            // The scheduled values wake their processes before the process
            // phase runs.
            self.observe(executor.backend_mut(), None)?;
        }

        let mut round = self.scratch.take().unwrap_or_default();
        round.reset(events_to_process.is_empty(), reactive);
        round.begin_scan(self.model.domain_kinds.len());
        self.queues.ready.extend(ready_processes);
        executor.backend_mut().clear_triggered_bits();
        // An external drive may already have been combinationally evaluated
        // by a testbench read. Compare against our saved baseline even if that
        // evaluation's transient trigger bits have since been cleared.
        round
            .transitions
            .extend(events_to_process.iter().flat_map(|event| {
                self.model
                    .signal_to_ids
                    .get(&event.signal)
                    .into_iter()
                    .flatten()
                    .map(move |&id| (id, u8::from(event.next_val != 0)))
            }));

        // The check after the batch already saw every signal.
        let entry = entry && events_to_process.is_empty();
        self.continue_round(executor, current_time, round, events_to_process, entry)
    }

    fn trigger_signal(&self, id: usize) -> Option<SignalSlot> {
        self.model
            .topo_signals
            .get(self.model.signal_index_by_id[id])
            .map(|&(signal, _)| signal)
    }

    /// The rest of a round from its process phase. A `$stop` there suspends
    /// the round, and the next step continues it here.
    pub(super) fn continue_round<E>(
        &mut self,
        executor: &mut E,
        current_time: u64,
        mut round: Box<Round>,
        events_to_process: Vec<SimEvent<B>>,
        entry: bool,
    ) -> Result<(), Halt>
    where
        E: SimulationExecutor<Backend = B>,
    {
        // A round a stop suspended continues here.
        self.shows_updates = executor.observes_updates();
        match self.process_phase(executor, current_time, &mut round, entry) {
            Ok(()) => {}
            Err(Halt::Stop) => {
                // Preserve the settle's accepted triggers, not its filtered
                // transient levels, if host writes require another settle.
                round
                    .edge_approved
                    .union_with(&executor.backend().get_triggered_bits());
                let mut levels = Vec::new();
                self.event_values(executor.backend(), &mut levels);
                self.suspended = Some(Suspended {
                    round,
                    events: events_to_process,
                    levels,
                });
                return Err(Halt::Stop);
            }
            Err(halt) => return Err(halt),
        }

        let mut triggered_domains = std::mem::take(&mut round.triggered_domains);
        triggered_domains.make_empty();
        let mut newly_triggered = std::mem::take(&mut round.newly_triggered);
        let mut comb_already_done = false;
        let mut deferred_pending = !round.deferred.is_empty();
        let mut woke_on_publication = false;
        loop {
            let mut any_new_outer_loop_trigger = false;
            newly_triggered.clear();
            // Processes an NBA publication woke run in the Active region
            // of the next iteration, before the domains that same update
            // triggers evaluate (IEEE 1800-2023 4.4-4.5, 9.4.2): end the
            // round here, with those domains still triggered, and the
            // next round runs the processes first. The publication above
            // may not have observed its waits yet.
            let mut marked = None;
            if !round.reactive && round.deferred.is_empty() {
                let bits = executor.backend().get_triggered_bits();
                // Use the publication list as scratch until evaluation starts.
                // Keep event ids without a signal as well, for carry-over.
                newly_triggered.extend(bits.iter().filter(|&id| {
                    !triggered_domains.contains(self.model.event_info[id].canonical_id)
                }));
                let has_signal = newly_triggered
                    .iter()
                    .any(|&id| self.trigger_signal(id).is_some());
                if has_signal {
                    self.observe_driven(executor.backend_mut())?;
                    // A process woken directly by another NBA in this
                    // publication also runs before the next NBA wave. Its
                    // wait may need to rearm before a newly clocked domain
                    // publishes. Pure comb changes still keep the domains
                    // of a wave set together.
                    let woke_on_pending = woke_on_publication
                        || self.queues.ready.iter().any(|process| {
                            self.process_state
                                .waiters
                                .last_site(process)
                                .and_then(|site| self.model.processes[process].wait_sites.get(site))
                                .is_some_and(|terms| {
                                    newly_triggered
                                        .iter()
                                        .filter_map(|&id| self.trigger_signal(id))
                                        .any(|signal| {
                                            terms.iter().any(|term| term.signal == signal)
                                        })
                                })
                        });
                    if woke_on_pending {
                        for &id in &newly_triggered {
                            round.carried_triggers.insert(id);
                        }
                        break;
                    }
                }
                newly_triggered.clear();
                // Indexed waits only read signal state. Expression probes
                // can run a backend entry, so rediscover triggers after them.
                if !has_signal
                    || self.model.waits_by_offset.is_some()
                        && self.model.processes.len() == self.kernel_count
                {
                    marked = Some(bits);
                }
            }
            woke_on_publication = false;
            // The host sees the wave's edges before its domains commit, and
            // its writes are in state before they evaluate.
            if executor.observes_domains()
                && self.observe_domains(executor, current_time, &mut round)?
            {
                marked = None;
            }

            loop {
                let mut any_new_sequential_trigger = false;
                // Only the initial wave can use the pre-publication scan.
                // A host update or domain evaluation may add new edges.
                let marked_bits = marked
                    .take()
                    .unwrap_or_else(|| executor.backend().get_triggered_bits());
                executor.backend_mut().clear_triggered_bits();

                let mut can_use_eval_apply =
                    !deferred_pending && triggered_domains.is_empty() && marked_bits.count() == 1;
                if can_use_eval_apply {
                    let single_id = marked_bits.iter().next().expect("one marked trigger");
                    let info = self.model.event_info[single_id];
                    can_use_eval_apply = !info.is_cascaded && !info.may_halt;
                    if can_use_eval_apply {
                        if let Some(event) = info.eval_ff_event {
                            triggered_domains.insert(info.canonical_id);
                            any_new_outer_loop_trigger = true;
                            executor.stage_external_event(event, current_time)?;
                            executor.eval_apply_ff_at(event)?;
                            executor.fire_external_event(event, current_time)?;
                            let ready = self.queues.ready.len();
                            self.publish_nba(executor, &mut round)?;
                            woke_on_publication = self.queues.ready.len() > ready;
                            self.report_update(executor)?;
                            executor.eval_comb()?;
                            if round.track_stable_edges {
                                self.replace_triggers_with_stable_edges(executor.backend_mut());
                                // Pulses of the publications end where they
                                // started; the filter cannot see them.
                                for id in round.occurrences.iter() {
                                    executor.backend_mut().mark_triggered_bit(id);
                                }
                            }
                            if !self.model.counted.is_empty() {
                                self.mark_counted_domains(executor.backend_mut(), &mut round);
                            }
                            self.report_update(executor)?;
                            // Each update is seen by the waits on it
                            // (IEEE 1800-2023 4.5).
                            self.observe_driven(executor.backend_mut())?;
                            comb_already_done = true;
                            break;
                        }
                    }
                }

                for id in marked_bits.iter() {
                    let info = self.model.event_info[id];
                    if triggered_domains.contains(info.canonical_id) {
                        continue;
                    }
                    // Native trigger bits can be coarse hints raised by a
                    // working-region write before its commit. A derived clock
                    // must have the requested stable edge before its FFs run.
                    if info.is_cascaded
                        && !round.counted_triggered.contains(id)
                        && !round.occurrences.contains(id)
                        && !round.edge_approved.contains(id)
                        && !self.stable_edge_triggered(executor.backend(), id)
                    {
                        continue;
                    }
                    triggered_domains.insert(info.canonical_id);
                    any_new_sequential_trigger = true;
                    newly_triggered.push(info.canonical_id);

                    if !round.deferred.is_empty() {
                        round.supersede(info.canonical_id, || working_image(executor.backend()));
                    }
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

            let mut published = false;
            if deferred_pending {
                deferred_pending = false;
                // Domains evaluated before an inactive region that did not
                // trigger again publish with this NBA region.
                for id in self.apply_deferred(executor, &mut round)? {
                    // Deferred updates publish in the first iteration only,
                    // when triggered_domains contains exactly this batch.
                    if !triggered_domains.contains(id)
                        && let Some(event) = self.model.event_info[id].eval_ff_event
                    {
                        executor.fire_external_event(event, current_time)?;
                    }
                }
                published = true;
            }

            if newly_triggered.is_empty() && !any_new_outer_loop_trigger {
                if published {
                    self.finish_publications(executor.backend_mut(), &mut round);
                    self.observe_driven_unsettled(executor.backend_mut())?;
                }
                // The NBA region still publishes the processes' assignments,
                // which may trigger further domains.
                let ready = self.queues.ready.len();
                if self.publish_nba(executor, &mut round)? || published {
                    woke_on_publication = self.queues.ready.len() > ready;
                    self.report_update(executor)?;
                    self.settle_marked(executor, &mut round)?;
                    continue;
                }
                break;
            }

            for id in &newly_triggered {
                if let Some(event) = self.model.event_info[*id].apply_event {
                    executor.apply_ff_at(event)?;
                }
            }
            if round.publishing {
                self.finish_publications(executor.backend_mut(), &mut round);
                self.observe_driven_unsettled(executor.backend_mut())?;
            }
            for id in &newly_triggered {
                if let Some(event) = self.model.event_info[*id].eval_ff_event {
                    executor.fire_external_event(event, current_time)?;
                }
            }
            self.publish_nba(executor, &mut round)?;
            self.report_update(executor)?;

            if comb_already_done {
                comb_already_done = false;
            } else {
                executor.eval_comb()?;
                if round.track_stable_edges {
                    self.replace_triggers_with_stable_edges(executor.backend_mut());
                    for id in round.occurrences.iter() {
                        executor.backend_mut().mark_triggered_bit(id);
                    }
                }
                if !self.model.counted.is_empty() {
                    self.mark_counted_domains(executor.backend_mut(), &mut round);
                }
                self.report_update(executor)?;
                // A combinational value between two waves of domains is
                // an update the waits see (IEEE 1800-2023 4.5).
                self.observe_driven(executor.backend_mut())?;
            }
        }

        self.resample_clock_values(executor.backend());

        // Processes the published values wake run in the next round.
        self.observe_driven(executor.backend_mut())?;

        self.rearm_clocks(current_time, &events_to_process)?;

        round.triggered_domains = triggered_domains;
        round.newly_triggered = newly_triggered;
        self.scratch = Some(round);
        Ok(())
    }
}

#[cfg(test)]
mod deferred_tests {
    use super::Round;

    #[test]
    fn snapshots_follow_the_latest_evaluation_in_this_batch() {
        let mut round = Round::default();
        round.defer(17);
        round.defer(2);
        round.supersede(17, || vec![11]);
        round.supersede(17, || panic!("already saved"));
        round.defer(17);
        round.supersede(17, || vec![22]);
        assert_eq!(
            round.deferred,
            [(17, Some(vec![11])), (2, None), (17, Some(vec![22]))]
        );
        round.reset(false, false);
        round.defer(5);
        round.defer(7);
        round.supersede(2, || panic!("stale index"));
        round.supersede(17, || panic!("outside the batch"));
        round.supersede(7, || vec![33]);
        assert_eq!(round.deferred, [(5, None), (7, Some(vec![33]))]);
    }
}
