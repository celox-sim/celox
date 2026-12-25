//! Runs of a design's compiled scheduler: the time slots it can take over
//! from the reference loop, and the hand-over of the scheduling state.

use std::cmp::Reverse;
use std::collections::BinaryHeap;

use celox_design::{SchedulerExit, edges::LEVEL_UNKNOWN};

use super::{
    Baseline, CompiledSlots, NativeResidency, NbaUpdate, SchedulerMode, SimulationExecutor,
    SimulationState,
};
use crate::{
    SimulatorErrorCode,
    backend::{EventHandle, SimBackend},
    schedule::SchedulerRefs,
    scheduler::{ClockDef, SimEvent},
    timing::{Halt, copy_planes},
};

/// The clock slots of `scheduler` whose host clock it runs: the periodic
/// clocks with exactly one queued edge, one bit per clock slot.
fn compiled_clocks<B: SimBackend>(
    scheduler: &SchedulerRefs,
    queue: &BinaryHeap<SimEvent<B>>,
    clocks: &[Option<ClockDef>],
) -> num_bigint::BigUint {
    let mut seen = num_bigint::BigUint::default();
    let mut twice = num_bigint::BigUint::default();
    for event in queue {
        if let Some(bit) = clock_slot(scheduler, event, clocks) {
            if seen.bit(bit as u64) {
                twice.set_bit(bit as u64, true);
            }
            seen.set_bit(bit as u64, true);
        }
    }
    seen ^ twice
}

/// The clock slot of `scheduler` that may run the queued `event`.
fn clock_slot<B: SimBackend>(
    scheduler: &SchedulerRefs,
    event: &SimEvent<B>,
    clocks: &[Option<ClockDef>],
) -> Option<usize> {
    let id = event.event_ref.id();
    if !event.periodic || clocks.get(id).is_none_or(Option::is_none) {
        return None;
    }
    scheduler.clock_of(id, event.signal)
}

/// The compiled scheduler of a model, which a run of it requires.
#[inline]
fn scheduler_refs(scheduler: &Option<SchedulerRefs>) -> Result<&SchedulerRefs, Halt> {
    match scheduler {
        Some(scheduler) => Ok(scheduler),
        None => Err(missing_scheduler()),
    }
}

#[cold]
fn missing_scheduler() -> Halt {
    SimulatorErrorCode::InternalError.into()
}

impl<B: SimBackend> SimulationState<B> {
    /// Whether a compiled scheduler may run slots of this simulation.
    pub(super) fn compiles_slots(&self) -> bool {
        self.model.scheduler.is_some() && self.stats.mode != SchedulerMode::Reference
    }

    /// The limit of a run of the compiled scheduler that may start now and
    /// end by `end`, running one slot only if `one_slot`, or `None` when the
    /// next slot needs the reference loop.
    ///
    /// A run takes the slots due to the kernels the scheduler runs while
    /// nothing else is pending: no process waits for an event or is ready,
    /// no nonblocking assignment is queued, no host change awaits a settle,
    /// and the slot comes before every scheduled event and every wakeup of
    /// another kernel. The caller has checked, once for its run loop, that
    /// what the host observes leaves the slots compiled
    /// ([`Self::observation_needs_reference`]).
    pub(super) fn compiled_limit<E>(&self, executor: &E, end: u64, one_slot: bool) -> Option<u64>
    where
        E: SimulationExecutor<Backend = B>,
    {
        let scheduler = self.model.scheduler.as_ref()?;
        let pending = &self.process_state;
        let native_nbas = executor.compiled_nba_queues();
        let region_pending = !pending.inactive.is_empty()
            || !pending.deferred_ready.is_empty()
            || !self.queues.observed.is_empty()
            || !self.queues.reactive.is_empty();
        let native_regions = executor.compiled_region_queues();
        if self.finished
            || self.stopped
            || self.suspended.is_some()
            || self.declarations_pending
            || (self.host_pending && !executor.compiled_host_inputs())
            || (region_pending
                && (!native_regions
                    || pending
                        .inactive
                        .iter()
                        .chain(&pending.deferred_ready)
                        .copied()
                        .chain(self.queues.observed.iter())
                        .chain(self.queues.reactive.iter())
                        .any(|process| {
                            self.model.processes[process].program.is_some()
                                || scheduler.ordinals.get(process).is_none_or(Option::is_none)
                                || self.writes_observed(scheduler, process)
                        })))
            || !pending.re_inactive.is_empty()
            || !pending.re_nba_queue.is_empty()
            || (!self.queues.ready.is_empty()
                && (!executor.compiled_ready_queue()
                    || self.queues.ready.iter().any(|process| {
                        scheduler.ordinals.get(process).is_none_or(Option::is_none)
                            || self.writes_observed(scheduler, process)
                    })))
            || (!native_nbas && (!pending.nba_queue.is_empty() || !pending.delayed_nba.is_empty()))
            || pending
                .nba_queue
                .iter()
                .any(|update| update.string_index.is_some())
            || pending
                .delayed_nba
                .values()
                .flatten()
                .any(|(program, update)| *program || update.string_index.is_some())
            || !pending.nba_events.is_empty()
            || pending.waiters.iter().any(|(process, _)| {
                scheduler.waits.get(process).is_none_or(Option::is_none)
                    || self.writes_observed(scheduler, process)
            })
        {
            return None;
        }
        let mut first = if pending.nba_queue.is_empty()
            && self.queues.ready.is_empty()
            && !self.host_pending
            && !region_pending
        {
            u64::MAX
        } else {
            self.scheduler.time
        };
        if let Some((&time, _)) = pending.delayed_nba.first_key_value() {
            first = first.min(time);
        }
        if let Some(native) = &self.native {
            first = first.min(native.next);
        }
        let mut other = pending
            .delayed_events
            .first_key_value()
            .map_or(u64::MAX, |(&time, _)| time);
        for &Reverse((time, process)) in self.process_wakeups.iter() {
            if scheduler.wake.get(process).is_some_and(Option::is_some)
                && !self.writes_observed(scheduler, process)
            {
                first = first.min(time);
            } else {
                other = other.min(time);
            }
        }
        // The host clocks the scheduler runs are its work; every other
        // scheduled event is the reference loop's.
        let queue = &self.scheduler.event_queue;
        // The clocks a resident run loop keeps in the slots are not queued:
        // an edge queued meanwhile is the reference loop's.
        if scheduler.clocks.is_empty() || self.native.is_some() {
            other = other.min(self.scheduler.next_event_time().unwrap_or(u64::MAX));
        } else {
            let clocks = &self.scheduler.clocks;
            let compiled = compiled_clocks(scheduler, queue, clocks);
            for event in queue {
                if clock_slot(scheduler, event, clocks).is_some_and(|bit| {
                    compiled.bit(bit as u64)
                        && !scheduler.clock_events[bit].intersects(&self.observed_events)
                }) {
                    first = first.min(event.time);
                } else {
                    other = other.min(event.time);
                }
            }
        }
        let reference = other;
        // Time zero starts processes in their own order; the reference loop
        // runs it.
        let cold_zero = first == 0
            && (!executor.compiled_host_inputs()
                || self
                    .process_wakeups
                    .iter()
                    .any(|&Reverse((time, process))| {
                        time == 0
                            && executor
                                .backend()
                                .get_as::<u8>(self.model.processes[process].status)
                                == 0
                    })
                || self.queues.ready.iter().any(|process| {
                    executor
                        .backend()
                        .get_as::<u8>(self.model.processes[process].status)
                        == 0
                }));
        if first == u64::MAX || cold_zero || first > end || first >= reference {
            return None;
        }
        let one_slot = match executor.compiled_slots() {
            CompiledSlots::None => return None,
            CompiledSlots::One => true,
            CompiledSlots::Any => one_slot || self.one_slot_runs(),
        };
        Some(if one_slot {
            first
        } else {
            end.min(reference - 1)
        })
    }

    /// Whether what the host observes keeps every slot in the reference
    /// loop, which only a change of the observed signals changes.
    pub(super) fn observation_needs_reference(&self) -> bool {
        let Some(scheduler) = &self.model.scheduler else {
            return false;
        };
        // Non-event data has no per-writer event mask. The reference loop
        // resumes a kernel a domain woke a round after the wave, and the
        // host sees the data in between: such kernels need its boundary.
        // A kernel another kernel's write wakes resumes in the same round.
        (self.observed_data
            && scheduler.waits.iter().enumerate().any(|(index, wait)| {
                wait.is_some()
                    && scheduler.domain_waits.get(index).copied().unwrap_or(true)
                    && self.model.processes[index]
                        .wait_sites
                        .iter()
                        .flatten()
                        .any(|term| term.driven)
            }))
            // A derived clock changes with the slots of its sources, which
            // the scheduler does not tell apart.
            || self.observed_events.intersects(&scheduler.derived_events)
    }

    /// Whether `process` may change an event the host observes, so that
    /// its slots run in the reference loop.
    fn writes_observed(&self, scheduler: &SchedulerRefs, process: usize) -> bool {
        scheduler
            .kernel_events
            .get(process)
            .is_some_and(|events| events.intersects(&self.observed_events))
    }

    /// Run the compiled scheduler for the slots up to `limit`, at most
    /// `budget` of them. Returns, like [`Self::step_until`], the time of the
    /// last slot run. With `resident`, a run that reaches its limit leaves
    /// the scheduler's kernels and clocks in its slots for the next run, as
    /// [`Self::unload_native`] describes.
    pub(super) fn run_compiled<E>(
        &mut self,
        executor: &mut E,
        limit: u64,
        budget: u64,
        resident: bool,
    ) -> Result<Option<u64>, SimulatorErrorCode>
    where
        E: SimulationExecutor<Backend = B>,
    {
        self.stopped = false;
        let result = self.run_compiled_slots(executor, limit, budget, resident);
        if result.is_err() && self.native.is_some() {
            // The terminal and error paths below read the runtime's queues.
            self.unload_native(executor.backend())?;
        }
        match result {
            Ok(time) => Ok(Some(time)),
            Err(Halt::Finish) => {
                self.finalize_terminal(executor)?;
                Ok(Some(self.scheduler.time))
            }
            Err(Halt::Stop) => Ok(Some(self.scheduler.time)),
            Err(Halt::Error(error)) => {
                if matches!(&error, SimulatorErrorCode::Fatal { .. }) {
                    let _ = self.finalize_terminal(executor);
                    return Err(error);
                }
                let _ = self.finish_timed_boundary(executor, self.scheduler.time);
                let _ = executor.flush_output();
                Err(error)
            }
        }
    }

    // The planner only admits single-activation roots with exclusive
    // scratch. Keep the same checkpoint frames the reference loop uses,
    // moving them once per run instead of once per process wakeup.
    fn compiled_root(&self, process: usize) -> bool {
        self.model
            .scheduler
            .as_ref()
            .is_some_and(|scheduler| scheduler.ordinals.get(process).is_some_and(Option::is_some))
            && self
                .process_state
                .activations
                .get(process)
                .is_none_or(|root| root.live)
    }

    fn restore_compiled_roots(&mut self, backend: &mut B) {
        for i in 0..self.frame_kernels.len() {
            let process = self.frame_kernels[i];
            if self.compiled_root(process) {
                self.restore_activation(backend, process);
            }
        }
    }

    fn save_compiled_roots(&mut self, backend: &B) {
        use celox_design::ProcessStatus;
        // The heap and observers can see the frame even when the next
        // run keeps its event queues in the native slots.
        for i in 0..self.frame_kernels.len() {
            let process = self.frame_kernels[i];
            if !self.compiled_root(process) {
                continue;
            }
            self.save_activation(backend, process);
            let slots = &self.model.processes[process];
            let status = ProcessStatus::from_code(backend.get_as(slots.status));
            self.process_state.activations[process].control.level_wait =
                matches!(status, Some(ProcessStatus::Wait | ProcessStatus::Pending))
                    && backend.get_as::<u64>(slots.delay) & celox_design::PROCESS_LEVEL_WAIT != 0;
            if status == Some(ProcessStatus::Done) {
                self.end_activation(process);
                self.retire_activation(process);
            }
        }
    }

    fn run_compiled_slots<E>(
        &mut self,
        executor: &mut E,
        limit: u64,
        budget: u64,
        resident: bool,
    ) -> Result<u64, Halt>
    where
        E: SimulationExecutor<Backend = B>,
    {
        // Designs with sampled values are limited to one slot, so `limit`
        // is that slot's timestamp. Keep its baseline on same-time reentry.
        if self.one_slot_runs() && limit > self.scheduler.time {
            self.sample_values(executor.backend_mut());
        }
        let host_entry = self.host_pending;
        if executor.compiled_host_inputs() {
            let writes = executor.take_host_writes();
            executor.put_compiled_host_inputs(host_entry, writes)?;
            self.host_pending = false;
        }
        if executor.compiled_nba_queues()
            && (!self.process_state.nba_queue.is_empty()
                || !self.process_state.delayed_nba.is_empty())
        {
            let immediate = std::mem::take(&mut self.process_state.nba_queue);
            let delayed = std::mem::take(&mut self.process_state.delayed_nba)
                .into_iter()
                .flat_map(|(time, updates)| {
                    updates.into_iter().map(move |(program, update)| {
                        debug_assert!(!program, "program queues use the Reactive regions");
                        (time, update)
                    })
                })
                .collect();
            executor.put_compiled_nbas(immediate, delayed)?;
        }
        let regions = &mut self.process_state;
        let region_entry = !regions.inactive.is_empty()
            || !regions.deferred_ready.is_empty()
            || !self.queues.observed.is_empty()
            || !self.queues.reactive.is_empty();
        if executor.compiled_region_queues() {
            executor.put_compiled_region_entry(region_entry);
            if region_entry {
                regions.deferred_ready.clear();
                self.queues.observed.clear();
                self.queues.reactive.clear();
            }
        }
        executor.set_compiled_host_budgets(self.round_budget, self.return_budget);
        if self.native.is_none() {
            self.restore_compiled_roots(executor.backend_mut());
        }
        let scheduler = scheduler_refs(&self.model.scheduler)?;
        let native_regions = executor.compiled_region_queues();
        let backend = executor.backend_mut();
        if host_entry {
            let mut values = num_bigint::BigUint::default();
            let mut unknowns = num_bigint::BigUint::default();
            for (bit, &id) in scheduler.events.iter().enumerate() {
                values.set_bit(bit as u64, self.last_level(id) & 1 != 0);
                unknowns.set_bit(bit as u64, self.last_level(id) & LEVEL_UNKNOWN != 0);
            }
            backend.set_wide(scheduler.levels, values);
            backend.set_wide(scheduler.unknown_levels, unknowns);
        }
        backend.set_scheduler_slot(scheduler.now, self.scheduler.time);
        backend.set_scheduler_slot(scheduler.limit, limit);
        backend.set_scheduler_slot(scheduler.exit, 0u8);
        backend.set_scheduler_slot(scheduler.finish, 0u8);
        // State may have been restored or a prior slot may have exited early.
        // Only hosts that prove their input state settled may enter clean.
        backend.set_scheduler_slot(scheduler.dirty, 1u8);
        backend.set_scheduler_slot(scheduler.count, 0u64);
        let budget = budget.min(backend.compiled_scheduler_budget());
        backend.set_scheduler_slot(scheduler.budget, budget);
        backend.set_scheduler_slot(scheduler.runtime_events, 0u64);
        // Between the runs of a run loop that keeps them resident, the
        // scheduler's slots still hold its kernels and host clocks.
        let clocks = match self.native.take() {
            Some(native) => {
                self.enter_resident(backend, native_regions)?;
                native.clocks
            }
            None => self.load_native(backend, native_regions)?,
        };
        let scheduler = scheduler_refs(&self.model.scheduler)?;
        let unit = scheduler.unit;
        self.stats.compiled_runs = self.stats.compiled_runs.saturating_add(1);
        let result = executor.run_process(unit);
        self.save_compiled_roots(executor.backend());
        if executor.has_compiled_nbas() {
            self.process_state
                .nba_queue
                .extend(executor.take_compiled_nbas());
            for (time, update) in executor.take_compiled_delayed_nbas() {
                self.process_state
                    .delayed_nba
                    .entry(time)
                    .or_default()
                    .push((false, update));
            }
        }

        let scheduler = scheduler_refs(&self.model.scheduler)?;
        let (count, now): (u64, u64) = {
            let backend = executor.backend();
            (
                backend.get_scheduler_slot(scheduler.count),
                backend.get_scheduler_slot(scheduler.now),
            )
        };
        let mut delayed_nba_overflow = false;
        if !executor.compiled_nba_queues() {
            // A fused flip-flop domain staged delayed updates during the
            // slot and set their sites' pending flags; no generated queue
            // publishes them in this executor, so queue them for their due
            // times here (IEEE 1800-2023 9.4.5, 10.4.2). Runs are one slot
            // at a time for such designs, so `now` is the capture time.
            let backend = executor.backend_mut();
            for process in &self.model.processes {
                for site in &process.nba_sites {
                    if !site.unit {
                        continue;
                    }
                    let Some(pending) = site.pending else {
                        continue;
                    };
                    if backend.get_as::<u8>(pending) == 0 {
                        continue;
                    }
                    backend.set(pending, 0u8);
                    let update = crate::timing::read(backend, site.value);
                    let update = NbaUpdate {
                        target: site.target,
                        lsb: site.lsb,
                        width: site.width,
                        value: update,
                        string_index: None,
                        drive: false,
                        at_event: Default::default(),
                    };
                    if site.delay > 0 {
                        // Past the last timestamp there is no time to
                        // publish at; the run ends below, as it does where
                        // a queued assignment overflows.
                        let Some(due) = now.checked_add(site.delay) else {
                            delayed_nba_overflow = true;
                            continue;
                        };
                        self.process_state
                            .delayed_nba
                            .entry(due)
                            .or_default()
                            .push((false, update));
                    } else {
                        self.process_state.nba_queue.push(update);
                    }
                }
            }
        }
        let backend = executor.backend();
        let exit = SchedulerExit::from_code(backend.get_scheduler_slot(scheduler.exit));
        let current: u64 = backend.get_scheduler_slot(scheduler.current);
        let complete = result.is_ok() && exit == Some(SchedulerExit::Limit);
        // A clock that overflows ends the run after its slot completed.
        let slot_complete = complete || exit == Some(SchedulerExit::ClockOverflow);
        let overflowed = scheduler
            .clocks
            .get(backend.get_scheduler_slot::<u64>(scheduler.exit_index()) as usize)
            .map(|&(event, _)| event);
        let clocked = clocks.iter().any(Option::is_some);
        // A run that reached its limit may leave its kernels and clocks in
        // the slots for the next run of the loop: the next slot of its own
        // work is all the runtime needs of them meanwhile.
        let next = if complete && resident {
            backend.get_scheduler_slot::<u64>(scheduler.next)
        } else {
            celox_design::SCHEDULER_NEXT_UNJUDGED
        };
        if next != celox_design::SCHEDULER_NEXT_UNJUDGED {
            self.native = Some(NativeResidency { next, clocks });
        } else {
            self.store_native(backend, clocks, complete, current)?;
        }
        let scheduler = scheduler_refs(&self.model.scheduler)?;
        self.stats.compiled_slots += count;
        if result.is_ok() && count > 0 {
            executor.backend_mut().account_compiled_slots(count);
        }
        if count > 0 {
            self.scheduler.time = now;
        }
        if slot_complete {
            // The slots ended with their levels as the baseline of the next.
            self.resample_clock_values(executor.backend());
        } else if count > 0 {
            // The baseline is the levels slot `now` started from; events the
            // kernels do not write kept theirs.
            // The frontend sizes the slots from an estimate, so they can be
            // wider than the events need.
            let plane = |slot: crate::SignalSlot| -> Box<dyn Fn(usize) -> bool> {
                if slot.width <= 64 {
                    let bits: u64 = executor.backend().get_as(slot);
                    Box::new(move |bit| bits >> bit & 1 != 0)
                } else {
                    let bits = executor.backend().get(slot);
                    Box::new(move |bit| bits.bit(bit as u64))
                }
            };
            let level = plane(scheduler.levels);
            let unknown = self.four_state.then(|| plane(scheduler.unknown_levels));
            // A run without clocks records no level of their events, which
            // only the clocks change.
            let scheduler = scheduler_refs(&self.model.scheduler)?;
            let recorded: Vec<(usize, u8)> = scheduler
                .events
                .iter()
                .enumerate()
                .filter(|&(_, &id)| {
                    clocked || scheduler.clocks.iter().all(|&(clock, _)| clock != id)
                })
                .map(|(bit, &id)| {
                    let unknown = unknown.as_ref().is_some_and(|unknown| unknown(bit));
                    (
                        id,
                        u8::from(level(bit)) | (u8::from(unknown) * LEVEL_UNKNOWN),
                    )
                })
                .collect();
            for (id, level) in recorded {
                self.record_level(id, level);
            }
        }
        // Domains mark trigger bits as they run; between slots none is set.
        executor.backend_mut().clear_triggered_bits();
        result?;
        if delayed_nba_overflow {
            return Err(Halt::Error(SimulatorErrorCode::Runtime {
                message: "nonblocking assignment delay overflows simulation time".into(),
                signals: Vec::new(),
            }));
        }
        match exit {
            Some(SchedulerExit::Limit) => {}
            Some(SchedulerExit::Finish) => return Err(Halt::Finish),
            Some(SchedulerExit::DelayOverflow) => {
                return Err(Halt::Error(SimulatorErrorCode::Runtime {
                    message: format!("process {current} delay overflows simulation time"),
                    signals: Vec::new(),
                }));
            }
            Some(SchedulerExit::ClockOverflow) => {
                let event = overflowed.ok_or(SimulatorErrorCode::InternalError)?;
                return Err(Halt::Error(SimulatorErrorCode::Runtime {
                    message: format!("event {event} overflows simulation time"),
                    signals: Vec::new(),
                }));
            }
            Some(SchedulerExit::Internal) | None => {
                return Err(SimulatorErrorCode::InternalError.into());
            }
        }
        self.retain_timed_roots(executor);
        // Backend safe points can interrupt a timestamp between generated
        // rounds. Observers must see it only after its continuations finish.
        if self.next_work_time() == Some(now) {
            return Ok(now);
        }
        executor.try_finish_timed_step(now)?;
        // What the host writes after the slot is an update of its time.
        if executor.take_slot_writes() {
            self.host_pending = true;
        }
        // A run of one slot ends it unless work is left at its time.
        if (self.one_slot_runs() || executor.compiled_slots() == CompiledSlots::One)
            && !self.host_pending
            && self.next_work_time() != Some(now)
        {
            self.end_time_slot(executor, now)?;
        }
        Ok(now)
    }

    /// Move the state of the compiled scheduler's kernels and host clocks
    /// into its slots for a run. Returns the event of each clock slot it
    /// armed.
    fn load_native(
        &mut self,
        backend: &mut B,
        native_regions: bool,
    ) -> Result<Vec<Option<B::Event>>, Halt> {
        let scheduler = scheduler_refs(&self.model.scheduler)?;
        for &(_, waiting) in scheduler.wake.iter().flatten() {
            backend.set(waiting, 0u8);
        }
        let mut ready = num_bigint::BigUint::default();
        while let Some(process) = self.queues.ready.pop_first() {
            let ordinal = scheduler
                .ordinals
                .get(process)
                .copied()
                .flatten()
                .ok_or(SimulatorErrorCode::InternalError)?;
            ready.set_bit(ordinal as u64, true);
        }
        backend.set_wide(scheduler.ready, ready);
        for (index, counted) in self.model.counted.iter().enumerate() {
            for &(_, kind) in &counted.domains {
                backend.set(
                    scheduler.counter_baseline(index, kind),
                    self.process_state.domain_counters[index][crate::timing::kind_index(kind)],
                );
            }
        }
        // The scheduler's waiting kernels wait in its slots during the run,
        // with the level each wait last saw.
        for (process, slots) in scheduler.waits.iter().enumerate() {
            let Some((waiting, baseline, site_terms)) = slots else {
                continue;
            };
            let (waiting, baseline) = (*waiting, *baseline);
            if let Some(layouts) = &scheduler.raw_waits[process] {
                let Some(waiter) = self.process_state.waiters.get(process) else {
                    backend.set(waiting, 0u8);
                    continue;
                };
                let layout = layouts
                    .get(waiter.site)
                    .ok_or_else(|| Self::site_error(process, waiter.site))?;
                let mut baselines = std::borrow::Cow::Borrowed(waiter.baselines.as_slice());
                if let Some(gates) = self
                    .model
                    .wait_gates
                    .get(process)
                    .and_then(|sites| sites.get(waiter.site))
                {
                    let terms = &self.model.processes[process].wait_sites[waiter.site];
                    for (index, gate) in gates.iter().enumerate() {
                        if let Some(counters) = gate.and_then(|gate| gate.counters)
                            && !matches!(baselines[index], Baseline::Gated { .. })
                        {
                            baselines.to_mut()[index].normalize_gate(
                                backend,
                                terms[index].signal,
                                counters,
                            );
                        }
                    }
                }
                let packed = pack_wait_snapshot(layout, &baselines)?;
                backend.set(waiting, 1u8);
                backend.set_wide(baseline, packed);
                self.process_state.waiters.remove(process);
                continue;
            }
            // The edge level of the one-bit signal: its value bit, and its
            // mask bit, which a two-state image lacks; above them the index
            // of the edge the wait site waits for.
            let level = match self.process_state.waiters.get(process) {
                Some(waiter) => match waiter.baselines.first() {
                    Some(Baseline::Raw(raw) | Baseline::RawCounter { raw, .. }) => {
                        let bit = |index: usize| raw.get(index).is_some_and(|byte| byte & 1 != 0);
                        u8::from(bit(0)) | (u8::from(bit(1)) * LEVEL_UNKNOWN)
                    }
                    Some(
                        Baseline::Value((value, mask))
                        | Baseline::Counter {
                            value: (value, mask),
                            ..
                        },
                    ) => u8::from(value.bit(0)) | (u8::from(mask.bit(0)) * LEVEL_UNKNOWN),
                    _ => return Err(SimulatorErrorCode::InternalError.into()),
                },
                None => {
                    // A kernel that also delays may wait for its wake time,
                    // which the wakeups below set.
                    backend.set(waiting, 0u8);
                    continue;
                }
            };
            let term = self
                .process_state
                .waiters
                .get(process)
                .and_then(|waiter| site_terms.get(waiter.site))
                .ok_or(SimulatorErrorCode::InternalError)?;
            let level = level | (*term as u8) << celox_design::BASELINE_TERM_SHIFT;
            backend.set(waiting, 1u8);
            match self
                .process_state
                .waiters
                .get(process)
                .and_then(|waiter| waiter.baselines.first())
            {
                Some(Baseline::RawCounter { seen, .. } | Baseline::Counter { seen, .. }) => {
                    backend.set(
                        baseline,
                        u64::from(level) | (u64::from(*seen) << celox_design::SCHEDULER_FLAG_WIDTH),
                    );
                }
                _ => backend.set(baseline, level),
            }
            self.process_state.waiters.remove(process);
        }
        // The scheduler's kernels wait in its wake slots during the run.
        let mut kept = Vec::with_capacity(self.process_wakeups.len());
        for wakeup @ Reverse((time, process)) in self.process_wakeups.drain() {
            match scheduler.wake.get(process).copied().flatten() {
                Some((wake, waiting)) => {
                    backend.set(wake, time);
                    backend.set(waiting, 1u8);
                }
                None => kept.push(wakeup),
            }
        }
        self.process_wakeups.extend(kept);
        if native_regions {
            for process in std::mem::take(&mut self.process_state.inactive) {
                let (wake, waiting) =
                    scheduler.wake[process].ok_or(SimulatorErrorCode::InternalError)?;
                backend.set(wake, self.scheduler.time);
                backend.set(waiting, 1u8);
            }
        }
        // The host clocks it runs wait in its clock slots during the run.
        let mut clocks = Vec::new();
        if !scheduler.clocks.is_empty() {
            let queue = &mut self.scheduler.event_queue;
            let compiled = compiled_clocks(scheduler, queue, &self.scheduler.clocks);
            clocks.resize(scheduler.clocks.len(), None);
            let mut values = num_bigint::BigUint::default();
            for event in queue.iter() {
                let Some(bit) = clock_slot(scheduler, event, &self.scheduler.clocks)
                    .filter(|&bit| compiled.bit(bit as u64))
                else {
                    continue;
                };
                let period = self.scheduler.clocks[event.event_ref.id()]
                    .as_ref()
                    .map_or(2, |clock| clock.period.max(2));
                backend.set(
                    SchedulerRefs::clock_element(scheduler.clock_next, bit),
                    event.time,
                );
                backend.set(
                    SchedulerRefs::clock_element(scheduler.clock_period, bit),
                    period,
                );
                values.set_bit(bit as u64, event.next_val != 0);
                clocks[bit] = Some(event.event_ref);
            }
            queue.retain(|event| {
                clock_slot(scheduler, event, &self.scheduler.clocks)
                    .is_none_or(|bit| !compiled.bit(bit as u64))
            });
            backend.set_wide(scheduler.clock_armed, compiled);
            backend.set_wide(scheduler.clock_value, values);
        }
        Ok(clocks)
    }

    /// Enter a run with the kernels and clocks still resident in the slots
    /// ([`Self::load_native`] for what the runtime holds meanwhile: ready
    /// kernels and restored Inactive work).
    fn enter_resident(&mut self, backend: &mut B, native_regions: bool) -> Result<(), Halt> {
        let scheduler = scheduler_refs(&self.model.scheduler)?;
        // A resident run loop files nothing of the scheduler's kernels in
        // the runtime's queues: only the reference loop does, which unloads
        // them first.
        debug_assert!(self.process_wakeups.iter().all(|&Reverse((_, process))| {
            scheduler.wake.get(process).is_none_or(Option::is_none)
        }));
        debug_assert!(
            self.process_state
                .waiters
                .iter()
                .all(|(process, _)| { scheduler.waits.get(process).is_none_or(Option::is_none) })
        );
        // The run that left the kernels resident completed its slots, which
        // left none of them ready.
        if !self.queues.ready.is_empty() {
            let mut ready = num_bigint::BigUint::default();
            while let Some(process) = self.queues.ready.pop_first() {
                let ordinal = scheduler
                    .ordinals
                    .get(process)
                    .copied()
                    .flatten()
                    .ok_or(SimulatorErrorCode::InternalError)?;
                ready.set_bit(ordinal as u64, true);
            }
            backend.set_wide(scheduler.ready, ready);
        }
        if native_regions && !self.process_state.inactive.is_empty() {
            for process in std::mem::take(&mut self.process_state.inactive) {
                let (wake, waiting) =
                    scheduler.wake[process].ok_or(SimulatorErrorCode::InternalError)?;
                backend.set(wake, self.scheduler.time);
                backend.set(waiting, 1u8);
            }
        }
        Ok(())
    }

    /// Move the state of the scheduler's kernels and of the clocks of
    /// `clocks` out of its slots into the runtime's queues after a run that
    /// returned at `current` unless `complete`.
    fn store_native(
        &mut self,
        backend: &B,
        clocks: Vec<Option<B::Event>>,
        complete: bool,
        current: u64,
    ) -> Result<(), Halt> {
        let scheduler = scheduler_refs(&self.model.scheduler)?;
        let ready = backend.get(scheduler.ready);
        self.wait_scan.reset();
        self.quiet_counters.clear();
        for (index, counted) in self.model.counted.iter().enumerate() {
            for &(_, kind) in &counted.domains {
                self.process_state.domain_counters[index][crate::timing::kind_index(kind)] =
                    backend.get_as(scheduler.counter_baseline(index, kind));
            }
        }
        // Armed clocks wait for their next edge in the event queue again; a
        // clock whose edge applied in a slot the run left unfinished is gone,
        // as the reference loop leaves it until the slot re-arms it.
        let armed = backend.get(scheduler.clock_armed);
        let values = backend.get(scheduler.clock_value);
        for (bit, event_ref) in clocks.into_iter().enumerate() {
            let Some(event_ref) = event_ref.filter(|_| armed.bit(bit as u64)) else {
                continue;
            };
            self.scheduler.push(SimEvent {
                time: backend.get_as(SchedulerRefs::clock_element(scheduler.clock_next, bit)),
                event_ref,
                signal: scheduler.clocks[bit].1,
                next_val: u8::from(values.bit(bit as u64)),
                periodic: true,
            });
        }
        // A run that returned in the middle of slot `now` leaves the kernel
        // that ended it filed nowhere, as the reference loop leaves it, and
        // the kernels still ready in the slot ready.
        let ordinals = &scheduler.ordinals;
        let is_ready = |process: usize| {
            ordinals
                .get(process)
                .copied()
                .flatten()
                .is_some_and(|ordinal| ready.bit(ordinal as u64))
        };
        let pending =
            |process: usize| !complete && (process as u64 == current || is_ready(process));
        // A waiting kernel waits for its wake time or its edge, as its
        // status says.
        let status = |process: usize| {
            celox_design::ProcessStatus::from_code(
                backend.get_as::<u8>(self.model.processes[process].status),
            )
        };
        for (process, wake) in scheduler.wake.iter().enumerate() {
            let Some((wake, waiting)) = *wake else {
                continue;
            };
            if pending(process)
                || backend.get_as::<u8>(waiting) == 0
                || !matches!(
                    status(process),
                    Some(
                        celox_design::ProcessStatus::Delay
                            | celox_design::ProcessStatus::InactiveDelay
                    )
                )
            {
                continue;
            }
            let time: u64 = backend.get_as(wake);
            self.process_wakeups.push(Reverse((time, process)));
        }
        // A waiting kernel whose wait ends at a time waits for it too.
        for (process, wake) in scheduler.wake.iter().enumerate() {
            let (Some(_), Some(deadline)) = (*wake, self.model.processes[process].deadline) else {
                continue;
            };
            if pending(process)
                || !matches!(
                    status(process),
                    Some(celox_design::ProcessStatus::Wait | celox_design::ProcessStatus::Pending)
                )
            {
                continue;
            }
            if let Some(time) = super::process::deadline_time(backend, deadline) {
                self.process_wakeups.push(Reverse((time, process)));
            }
        }
        for (process, slots) in scheduler.waits.iter().enumerate() {
            let Some((waiting, baseline, _)) = *slots else {
                continue;
            };
            if pending(process)
                || backend.get_as::<u8>(waiting) == 0
                || !matches!(
                    status(process),
                    Some(celox_design::ProcessStatus::Wait | celox_design::ProcessStatus::Pending)
                )
            {
                continue;
            }
            let site = (backend.get_as::<u64>(self.model.processes[process].delay)
                & !celox_design::PROCESS_LEVEL_WAIT) as usize;
            let terms = self.model.processes[process]
                .wait_sites
                .get(site)
                .ok_or_else(|| Self::site_error(process, site))?;
            if let Some(layouts) = &scheduler.raw_waits[process] {
                let layout = layouts
                    .get(site)
                    .ok_or_else(|| Self::site_error(process, site))?;
                let mut packed = backend.get(baseline).to_bytes_le();
                packed.resize(layout.bits.div_ceil(8), 0);
                let mut restored = Ok(());
                self.process_state.waiters.register_site(
                    process,
                    terms.iter().any(|term| term.driven),
                    terms.iter().any(|term| term.combinational),
                    |waiter| {
                        waiter.site = site;
                        restored = unpack_wait_snapshot(layout, &packed, &mut waiter.baselines);
                    },
                );
                restored?;
                continue;
            }
            // The frontend reserves room for a raw snapshot before the plan
            // selects the compact scalar form. Read only the compact prefix;
            // some backends require get_as's storage view to fit its type.
            let packed = backend.get_as::<u64>(crate::SignalSlot {
                width: baseline.width.min(u64::BITS as usize),
                ..baseline
            });
            let level = packed as u8;
            let counter = terms
                .first()
                .and_then(|term| term.counter)
                .map(|_| (packed >> celox_design::SCHEDULER_FLAG_WIDTH) as u32);
            // A four-state signal's image holds its mask plane after its value.
            let planes = [level & 1, u8::from(level & LEVEL_UNKNOWN != 0)];
            let level = if self.four_state && terms.iter().any(|term| term.signal.is_4state) {
                &planes[..]
            } else {
                &planes[..1]
            };
            // The slot keeps its storage, as `register_waiter` reuses it.
            self.process_state.waiters.register_site(
                process,
                terms.iter().any(|term| term.driven),
                terms.iter().any(|term| term.combinational),
                |waiter| {
                    waiter.site = site;
                    waiter.baselines.truncate(1);
                    if let Some(seen) = counter {
                        match waiter.baselines.first_mut() {
                            Some(Baseline::RawCounter { seen: last, raw }) => {
                                *last = seen;
                                copy_planes(raw, level, 1);
                            }
                            _ => {
                                let mut raw = Vec::with_capacity(level.len());
                                copy_planes(&mut raw, level, 1);
                                waiter.baselines.clear();
                                waiter.baselines.push(Baseline::RawCounter { seen, raw });
                            }
                        }
                        return;
                    }
                    match waiter.baselines.first_mut() {
                        Some(Baseline::Raw(raw)) => copy_planes(raw, level, 1),
                        _ => {
                            let mut raw = Vec::with_capacity(level.len());
                            copy_planes(&mut raw, level, 1);
                            waiter.baselines.clear();
                            waiter.baselines.push(Baseline::Raw(raw));
                        }
                    }
                },
            );
        }
        if !complete {
            for (process, ordinal) in ordinals.iter().enumerate() {
                if ordinal.is_none() || process as u64 == current {
                    continue;
                }
                // Region suspensions are stored as statuses while native
                // code owns the slot. Preserve their queues on early exit.
                match status(process) {
                    Some(celox_design::ProcessStatus::AssertionObserved) => {
                        self.queues.observed.insert(process);
                    }
                    Some(celox_design::ProcessStatus::AssertionReactive) => {
                        self.queues.reactive.insert(process);
                    }
                    Some(celox_design::ProcessStatus::DeferActive) if !is_ready(process) => {
                        self.process_state.deferred_ready.insert(process);
                    }
                    _ if is_ready(process) => {
                        self.queues.ready.insert(process);
                    }
                    _ => {}
                }
            }
        }
        Ok(())
    }

    /// Move what a resident run loop left in the compiled scheduler's slots
    /// back into the runtime's queues, which are then the whole scheduling
    /// state again. Does nothing when nothing is resident.
    #[cold]
    #[inline(never)]
    pub(super) fn unload_native(&mut self, backend: &B) -> Result<(), SimulatorErrorCode> {
        match self.native.take() {
            Some(native) => self
                .store_native(backend, native.clocks, true, u64::MAX)
                .map_err(|halt| match halt {
                    Halt::Error(error) => error,
                    _ => SimulatorErrorCode::InternalError,
                }),
            None => Ok(()),
        }
    }

    /// Whether the runs of a run loop may keep the compiled scheduler's
    /// kernels and host clocks resident in its slots: no kernel or clock
    /// it runs changes an event the host observes, which the reference loop
    /// would have to take over.
    pub(super) fn may_stay_resident(&self) -> bool {
        self.model.scheduler.as_ref().is_some_and(|scheduler| {
            !scheduler
                .kernel_events
                .iter()
                .chain(&scheduler.clock_events)
                .any(|events| events.intersects(&self.observed_events))
        })
    }

    /// Whether every run of the compiled scheduler takes one slot: the
    /// sampled copies are made before entering each later timestamp.
    fn one_slot_runs(&self) -> bool {
        // The runtime refreshes the sampled copies between runs, so a
        // compiled run may span timestamps only when the compiled
        // scheduler refreshes them at its own slot starts.
        !self.model.sample_shadows.is_empty() && !self.model.refreshes_sample_shadows
    }
}

fn pack_wait_snapshot(
    layout: &celox_design::schedule::CompiledWaitLayout,
    baselines: &[Baseline],
) -> Result<num_bigint::BigUint, SimulatorErrorCode> {
    if baselines.len() != layout.terms.len() {
        return Err(SimulatorErrorCode::InternalError);
    }
    let mut packed = vec![0u8; layout.bits.div_ceil(8)];
    for (term, baseline) in layout.terms.iter().zip(baselines) {
        let bytes = term.width.div_ceil(8);
        let len = bytes * if term.mask_offset.is_some() { 2 } else { 1 };
        let encoded;
        let raw = match baseline {
            Baseline::Raw(raw) | Baseline::RawCounter { raw, .. } | Baseline::Gated { raw, .. } => {
                raw.as_slice()
            }
            Baseline::Value(value) | Baseline::Counter { value, .. } => {
                encoded = crate::timing::encode_planes(value, term.width, len);
                &encoded
            }
        };
        if let Some(offset) = term.counter_offset {
            let seen = match baseline {
                Baseline::RawCounter { seen, .. } | Baseline::Counter { seen, .. } => *seen,
                Baseline::Gated { all, .. } => *all,
                _ => return Err(SimulatorErrorCode::InternalError),
            };
            packed[offset / 8..offset / 8 + 4].copy_from_slice(&seen.to_le_bytes());
        }
        if let Some(offset) = term.gated_counter_offset {
            let Baseline::Gated { gated, .. } = baseline else {
                return Err(SimulatorErrorCode::InternalError);
            };
            packed[offset / 8..offset / 8 + 4].copy_from_slice(&gated.to_le_bytes());
        }
        if raw.len() < len {
            return Err(SimulatorErrorCode::InternalError);
        }
        if layout.scalar_byte {
            packed[0] = (raw[0] & 1)
                | if term.mask_offset.is_some() {
                    (raw[1] & 1) << 1
                } else {
                    0
                };
            continue;
        }
        let at = term.value_offset / 8;
        packed[at..at + bytes].copy_from_slice(&raw[..bytes]);
        if let Some(mask) = term.mask_offset {
            let at = mask / 8;
            packed[at..at + bytes].copy_from_slice(&raw[bytes..bytes * 2]);
        }
        if term.width % 8 != 0 {
            let keep = ((1u16 << (term.width % 8)) - 1) as u8;
            packed[term.value_offset / 8 + bytes - 1] &= keep;
            if let Some(mask) = term.mask_offset {
                packed[mask / 8 + bytes - 1] &= keep;
            }
        }
    }
    Ok(num_bigint::BigUint::from_bytes_le(&packed))
}

fn unpack_wait_snapshot(
    layout: &celox_design::schedule::CompiledWaitLayout,
    packed: &[u8],
    baselines: &mut Vec<Baseline>,
) -> Result<(), SimulatorErrorCode> {
    if packed.len() < layout.bits.div_ceil(8) {
        return Err(SimulatorErrorCode::InternalError);
    }
    baselines.truncate(layout.terms.len());
    for (index, term) in layout.terms.iter().enumerate() {
        let bytes = term.width.div_ceil(8);
        let len = bytes * if term.mask_offset.is_some() { 2 } else { 1 };
        let seen = term.counter_offset.map(|offset| {
            u32::from_le_bytes(packed[offset / 8..offset / 8 + 4].try_into().unwrap())
        });
        let gated = term.gated_counter_offset.map(|offset| {
            u32::from_le_bytes(packed[offset / 8..offset / 8 + 4].try_into().unwrap())
        });
        let empty = || match (seen, gated) {
            (Some(all), Some(gated)) => Baseline::Gated {
                all,
                gated,
                raw: Vec::with_capacity(len),
            },
            (Some(seen), None) => Baseline::RawCounter {
                seen,
                raw: Vec::with_capacity(len),
            },
            _ => Baseline::Raw(Vec::with_capacity(len)),
        };
        if index == baselines.len() {
            baselines.push(empty());
        }
        if !matches!(
            (&baselines[index], seen, gated),
            (Baseline::Raw(_), None, None)
                | (Baseline::RawCounter { .. }, Some(_), None)
                | (Baseline::Gated { .. }, Some(_), Some(_))
        ) {
            baselines[index] = empty();
        }
        let raw = match &mut baselines[index] {
            Baseline::Raw(raw) => raw,
            Baseline::RawCounter { seen: last, raw } => {
                *last = seen.unwrap();
                raw
            }
            Baseline::Gated {
                all,
                gated: last,
                raw,
            } => {
                *all = seen.unwrap();
                *last = gated.unwrap();
                raw
            }
            _ => unreachable!(),
        };
        raw.resize(len, 0);
        if layout.scalar_byte {
            raw[0] = packed[0] & 1;
            if term.mask_offset.is_some() {
                raw[1] = (packed[0] >> 1) & 1;
            }
            continue;
        }
        let at = term.value_offset / 8;
        raw[..bytes].copy_from_slice(&packed[at..at + bytes]);
        if let Some(mask) = term.mask_offset {
            let at = mask / 8;
            raw[bytes..].copy_from_slice(&packed[at..at + bytes]);
        }
        // A narrower site reuses the preceding site's snapshot storage.
        // Generated loads/stores touch logical bits only; the last byte can
        // still contain high bits belonging to that preceding expression.
        if term.width % 8 != 0 {
            let keep = ((1u16 << (term.width % 8)) - 1) as u8;
            raw[bytes - 1] &= keep;
            if term.mask_offset.is_some() {
                raw[len - 1] &= keep;
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod raw_wait_snapshot_tests {
    use super::*;
    use num_bigint::BigUint;

    #[test]
    fn counted_wait_snapshot_preserves_counter_wrap_and_raw_planes() {
        let layout = celox_design::schedule::CompiledWaitLayout::with_counters(&[
            (65, true, true),
            (9, false, false),
            (1, true, true),
        ])
        .unwrap();
        let baselines = vec![
            Baseline::Counter {
                seen: u32::MAX,
                value: (BigUint::from(3u8) << 63, BigUint::from(1u8) << 64),
            },
            Baseline::Raw(vec![0x12, 1]),
            Baseline::RawCounter {
                seen: 0,
                raw: vec![1, 1],
            },
        ];
        let packed = pack_wait_snapshot(&layout, &baselines).unwrap();
        let mut bytes = packed.to_bytes_le();
        bytes.resize(layout.bits.div_ceil(8), 0);
        let mut restored = Vec::new();
        for _ in 0..2 {
            unpack_wait_snapshot(&layout, &bytes, &mut restored).unwrap();
            assert_eq!(pack_wait_snapshot(&layout, &restored).unwrap(), packed);
            assert!(matches!(
                restored[0],
                Baseline::RawCounter { seen: u32::MAX, .. }
            ));
            assert!(matches!(restored[2], Baseline::RawCounter { seen: 0, .. }));
        }
    }

    #[test]
    fn raw_wait_snapshot_handover_preserves_partial_bytes_and_mask_planes() {
        let dimensions = [(1, false), (9, true), (65, true), (127, false)];
        let layout = celox_design::schedule::CompiledWaitLayout::new(&dimensions).unwrap();
        let baselines = dimensions
            .iter()
            .map(|&(width, masked)| {
                let high = BigUint::from(1u8) << (width - 1);
                Baseline::Value((
                    high.clone() | BigUint::from(5u8),
                    if masked { high } else { BigUint::default() },
                ))
            })
            .collect::<Vec<_>>();
        let packed = pack_wait_snapshot(&layout, &baselines).unwrap();
        let mut bytes = packed.to_bytes_le();
        bytes.resize(layout.bits.div_ceil(8), 0);
        let mut restored = Vec::new();
        unpack_wait_snapshot(&layout, &bytes, &mut restored).unwrap();
        for ((term, expected), actual) in layout.terms.iter().zip(&baselines).zip(&restored) {
            let Baseline::Value(value) = expected else {
                unreachable!()
            };
            let Baseline::Raw(raw) = actual else {
                unreachable!()
            };
            let bytes = term.width.div_ceil(8) * if term.mask_offset.is_some() { 2 } else { 1 };
            assert_eq!(*raw, crate::timing::encode_planes(value, term.width, bytes));
        }
    }
}
