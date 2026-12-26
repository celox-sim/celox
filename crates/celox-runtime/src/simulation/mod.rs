//! The timed scheduler: time slots, rounds, the process phase and the
//! batch step of designs without processes.

mod activation;
pub use activation::{
    Activation, ActivationCall, BlockCall, ProcessControl, SuspendedProcess,
    frame_image::{FrameImage, ImageLayout},
};
mod batch;
mod compiled;
mod edges;
mod host;
mod nba;
mod persist;
mod process;
mod process_control;
mod ready;
mod round;
mod stats;
mod terminal;
mod transfer;
pub use transfer::{CallBindings, ProcessEntry, ProcessStop};
mod time;
mod wait;

use std::{cmp::Reverse, collections::BinaryHeap};

pub(crate) use batch::{edge_level, event_level};
pub use host::{CompiledSlots, HostBoundary, HostWatch, SimulationExecutor, UnitExecutor};
pub use nba::NbaUpdate;
pub use persist::{PersistedSimulationSnapshot, ScheduleKey, ScheduleParts, SimulationSnapshot};
pub use stats::{KernelSchedule, SchedulerMode, SchedulerStats};
pub use wait::{Baseline, Waiter, Waiters};

use self::round::Round;
use crate::{
    SignalSlot, SimulatorErrorCode,
    backend::SimBackend,
    schedule::ResolvedSchedule,
    scheduler::{Scheduler, SimEvent},
    timing::{Halt, ProcessState},
};

/// Kernel returns a round may spend on `Yield` and nonblocking staging
/// before the runtime reports a process that never suspends.
const SLOT_RETURN_BUDGET: u64 = 1 << 24;

/// Rounds one time slot may run before the runtime reports processes that
/// keep resuming at that time, such as `forever #0`.
const SLOT_ROUND_BUDGET: u64 = 1 << 20;

/// A process waiting for simulation time to reach `time`. Ordered so that a
/// max-heap pops the earliest time first and, within one time, the process
/// that was declared first.
type ProcessWakeup = Reverse<(u64, usize)>;

/// Runtime metadata for one event domain.
pub struct EventInfo<B: SimBackend> {
    pub canonical_id: usize,
    pub is_cascaded: bool,
    pub may_halt: bool,
    pub eval_ff_event: Option<B::Event>,
    pub eval_only_event: Option<B::Event>,
    pub apply_event: Option<B::Event>,
}

impl<B: SimBackend> Clone for EventInfo<B> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<B: SimBackend> Copy for EventInfo<B> {}

impl<B: SimBackend> std::fmt::Debug for EventInfo<B> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("EventInfo")
            .field("canonical_id", &self.canonical_id)
            .field("is_cascaded", &self.is_cascaded)
            .field("may_halt", &self.may_halt)
            .field("eval_ff_event", &self.eval_ff_event)
            .field("eval_only_event", &self.eval_only_event)
            .field("apply_event", &self.apply_event)
            .finish()
    }
}

/// A round suspended by `$stop` in its process phase: the round and the
/// scheduled events it processes, whose periodic clocks re-arm at its end.
struct Suspended<B: SimBackend> {
    round: Box<Round>,
    events: Vec<SimEvent<B>>,
    /// Settled event levels before the host can write the suspended state.
    levels: Vec<u8>,
}

/// Sees the steps of [`SimulationState::run_until_observed`] and
/// [`SimulationState::step_until_observed`].
pub trait StepObserver<E: SimulationExecutor> {
    /// Whether a run of the compiled scheduler takes one slot at a time, so
    /// that every slot is a step the observer sees.
    fn one_slot(&self) -> bool {
        false
    }

    /// The most time slots the next run of the compiled scheduler may run.
    fn budget(&self, _state: &SimulationState<E::Backend>) -> u64 {
        u64::MAX
    }

    /// Whether the run returns before its next step.
    fn interrupts(&mut self, _state: &SimulationState<E::Backend>) -> bool {
        false
    }

    /// Whether the observer reads the scheduling state of the simulation
    /// between steps. Unless it does, consecutive runs of the compiled
    /// scheduler keep the state of its kernels and clocks in its slots,
    /// where the runtime's queues do not show it.
    fn reads_scheduling_state(&self) -> bool {
        true
    }

    /// Called before a step, with the state it starts from.
    fn before_step(&mut self, state: &SimulationState<E::Backend>, executor: &mut E);

    /// Called after a step to at most `limit` that returned `result`. An
    /// error replaces the step's result.
    fn after_step(
        &mut self,
        state: &SimulationState<E::Backend>,
        executor: &mut E,
        limit: u64,
        result: &Result<Option<u64>, SimulatorErrorCode>,
    ) -> Result<(), SimulatorErrorCode>;
}

/// No observer.
impl<E: SimulationExecutor> StepObserver<E> for () {
    fn reads_scheduling_state(&self) -> bool {
        false
    }

    fn before_step(&mut self, _: &SimulationState<E::Backend>, _: &mut E) {}

    fn after_step(
        &mut self,
        _: &SimulationState<E::Backend>,
        _: &mut E,
        _: u64,
        _: &Result<Option<u64>, SimulatorErrorCode>,
    ) -> Result<(), SimulatorErrorCode> {
        Ok(())
    }
}

/// The frames of the calls an activation is suspended inside: the stack
/// below [`celox_design::ProcessSlots::call_top`] when it suspended, and its
/// kernel's resume point then, which names the call the first frame belongs
/// to (see [`celox_design::FunctionFrame`]).
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct SavedCalls {
    pub resume: u64,
    pub stack: Vec<u8>,
}

/// Backend-independent state and execution rules for timed simulation.
pub struct SimulationState<B: SimBackend> {
    scheduler: Scheduler<B>,
    /// Last sampled edge level of each event, indexed by event ID. The
    /// value and unknown bits are read and updated together on each sample.
    last_levels: Vec<u8>,
    /// Exact bytes of a scan that matched every domain counter. Discard
    /// when the baselines change, including on scheduler or state restore.
    quiet_counters: Vec<u8>,
    /// The design keeps unknown bits, so edges follow the four-state rows
    /// of IEEE 1800-2023 Table 9-2.
    four_state: bool,
    /// Scheduling facts, including descriptors for dynamically spawned processes.
    model: ResolvedSchedule<B>,
    kernel_count: usize,
    /// Only these static processes can hold values in private frames. Dynamic
    /// activations follow the static range and can change kernels on reuse.
    frame_kernels: Vec<usize>,
    wait_scan: wait::WaitScan,
    /// A suspended expression can need a new sample before the writer
    /// continues. Derived from the wait sites on arm and after restore.
    sampled_waiters: std::collections::BTreeSet<usize>,
    /// A wait scan can enter a generated probe, which shares the backend's
    /// call stack. Spawned activations use these same kernels.
    has_event_probes: bool,
    probe_storage: activation::ProbeStorage,
    process_wakeups: BinaryHeap<ProcessWakeup>,
    process_state: ProcessState,
    queues: ready::Queues,
    /// Static processes with no effects on another process's wait
    /// or on a clock. The backend checks the current continuation.
    group_masks: Vec<ready::Group>,
    /// The number of activations whose parent each activation is, by
    /// activation: one with children is not reused, as they name it.
    activation_children: Vec<u32>,
    /// The cell-bearing slots of each activation, derived from its bindings.
    live_locals: Vec<activation::LiveLocals>,
    /// Spawned activations that were reusable when they became so, smallest
    /// first: each is checked again when a fork takes it (see
    /// [`Self::take_reusable_activation`]).
    reusable_activations: BinaryHeap<Reverse<usize>>,
    /// Activations reused, for sampling the check of their counts.
    reuses: u64,
    declaration_processes: Vec<usize>,
    declarations_pending: bool,
    /// The host changed state that the next step must settle at the
    /// current time, including before a suspended process resumes.
    host_pending: bool,
    /// A process requested the end of the simulation.
    finished: bool,
    /// Next final procedure while terminal execution is suspended by `$stop`.
    finalizing: Option<usize>,
    /// A process suspended the simulation (`$stop`) in the last step.
    stopped: bool,
    /// The round a `$stop` suspended, which the next step continues.
    suspended: Option<Suspended<B>>,
    /// Buffers of the round in progress, kept between rounds.
    scratch: Option<Box<Round>>,
    /// Rounds and process-phase passes one time slot may run, and kernel
    /// returns one round may spend, before the slot is reported as not
    /// settling.
    round_budget: u64,
    return_budget: u64,
    /// Rounds and process-phase passes the current time slot has run.
    slot_passes: u64,
    /// The processes the current time slot ran, most recent last, up to
    /// [`RESUMED_PROCESSES`]: the ones a slot that does not settle reports.
    slot_resumed: std::collections::VecDeque<usize>,
    /// The activation whose process request was just served without parking
    /// it, which runs again right away with the results the request wrote
    /// (see `restore_parked_result`).
    continued: Option<usize>,
    /// The children that processes released when they blocked, those of the
    /// latest first, which run before the other processes ready in their
    /// region (see `SimulationState::next_spawned`). Transient: it is empty
    /// between steps unless a halt cut a region short, a checkpoint leaves
    /// it out, and a restore clears it.
    spawned: std::collections::VecDeque<usize>,
    /// Names of the processes for diagnostics, by index.
    process_names: Vec<String>,
    /// The loop that runs time slots, and the slots each loop ran.
    stats: SchedulerStats,
    /// The bits of the compiled scheduler's events whose changes the host
    /// observes inside a slot: the kernels and host clocks that write them
    /// run in the reference loop.
    observed_events: crate::schedule::EventMask,
    /// A host also watches data without a compiled event bit. Its changes
    /// must be reported before native waiting kernels consume them.
    observed_data: bool,
    /// Set between two runs of the compiled scheduler in one run loop that
    /// left its kernels and clocks in its slots instead of the queues above.
    native: Option<NativeResidency<B>>,
    /// The host watches every update of the current round
    /// ([`HostBoundary::observes_updates`]).
    shows_updates: bool,
}

/// What the runtime keeps of the compiled scheduler's kernels and host
/// clocks while they stay resident in its slots between the runs of a run
/// loop.
struct NativeResidency<B: SimBackend> {
    /// The time of the next slot of their work, `u64::MAX` for none.
    next: u64,
    /// The event of each clock slot armed in the slots.
    clocks: Vec<Option<B::Event>>,
}

/// The most recent processes of a time slot that a slot that does not
/// settle reports.
const RESUMED_PROCESSES: usize = 64;

impl<B: SimBackend> SimulationState<B> {
    /// Bound the work of one time slot: `rounds` rounds and passes of the
    /// process phase, and `returns` kernel returns per round, before a step
    /// reports processes that keep resuming at that time. The defaults are
    /// 2^20 and 2^24.
    pub fn set_slot_budgets(&mut self, rounds: u64, returns: u64) {
        self.round_budget = rounds;
        self.return_budget = returns;
    }

    /// Name the processes, by index, in diagnostics such as a time slot
    /// that does not settle.
    pub fn set_process_names(&mut self, names: Vec<String>) {
        self.process_names = names;
    }

    /// Every process of `model` starts at time zero, in list order.
    pub fn new(backend: &B, model: ResolvedSchedule<B>) -> Self {
        let group_masks = ready::group_masks(&model);
        let process_state = ProcessState {
            domain_counters: model
                .counted
                .iter()
                .map(|counted| counted.refs.snapshot(backend))
                .collect(),
            ..ProcessState::default()
        };
        let declaration_processes: Vec<_> = model
            .processes
            .iter()
            .enumerate()
            .filter_map(|(index, process)| {
                (process.kind == celox_design::ProcessKind::Initializer).then_some(index)
            })
            .collect();
        let declarations_pending = !declaration_processes.is_empty();
        let mut state = Self {
            scheduler: Scheduler::new(),
            last_levels: vec![0; backend.num_events()],
            quiet_counters: Vec::new(),
            four_state: backend.layout().four_state,
            process_wakeups: (0..model.processes.len())
                .filter(|&index| {
                    matches!(
                        model.processes[index].kind,
                        celox_design::ProcessKind::Regular | celox_design::ProcessKind::Initializer
                    )
                })
                .map(|process| Reverse((0, process)))
                .collect(),
            kernel_count: model.processes.len(),
            frame_kernels: model
                .processes
                .iter()
                .enumerate()
                .filter_map(|(i, process)| process.frame.as_ref().map(|_| i))
                .collect(),
            has_event_probes: model
                .processes
                .iter()
                .any(|p| p.frame.as_ref().is_some_and(|f| !f.event_probes.is_empty())),
            probe_storage: activation::ProbeStorage::default(),
            sampled_waiters: Default::default(),
            wait_scan: if model.waits_by_offset.is_some() {
                wait::WaitScan::new(&model.processes, &crate::timing::StateView::new(backend))
            } else {
                wait::WaitScan::default()
            },
            queues: ready::Queues::new(model.processes.len()),
            model,
            process_state,
            group_masks,
            activation_children: Vec::new(),
            live_locals: Vec::new(),
            reusable_activations: BinaryHeap::new(),
            reuses: 0,
            declaration_processes,
            declarations_pending,
            host_pending: false,
            finished: false,
            finalizing: None,
            stopped: false,
            suspended: None,
            scratch: None,
            round_budget: SLOT_ROUND_BUDGET,
            return_budget: SLOT_RETURN_BUDGET,
            slot_passes: 0,
            slot_resumed: std::collections::VecDeque::new(),
            continued: None,
            spawned: std::collections::VecDeque::new(),
            process_names: Vec::new(),
            stats: SchedulerStats::default(),
            observed_events: Default::default(),
            observed_data: false,
            native: None,
            shows_updates: false,
        };
        state.refresh_kernel_stats();
        state.synchronize_event_values(backend);
        state
    }

    fn refresh_kernel_stats(&mut self) {
        self.stats.kernels = (0..self.model.processes.len())
            .map(|index| match self.model.kernel_fallback.get(index) {
                Some(None) if self.model.scheduler.is_some() => KernelSchedule::Compiled,
                Some(Some(reason)) => KernelSchedule::Reference(reason.clone()),
                _ => KernelSchedule::Reference("the design has no compiled scheduler".into()),
            })
            .collect();
    }

    /// Settle host writes at the current time, then advance to the next time
    /// with scheduled events or processes and run it. Returns that time, the
    /// current time when only host writes were settled, or `None` when
    /// nothing was to do.
    pub fn step<E>(&mut self, executor: &mut E) -> Result<Option<u64>, SimulatorErrorCode>
    where
        E: SimulationExecutor<Backend = B>,
    {
        self.step_until(executor, u64::MAX)
    }

    // Install only the scheduler bindings. The event queue, waiters,
    // clock state and pending updates still belong to the live simulation.
    fn adopt_scheduler(&mut self, backend: &B) -> bool {
        if self.model.scheduler.is_some() {
            return false;
        }
        let Some(model) = backend.published_schedule() else {
            return false;
        };
        let resolved = ResolvedSchedule::resolve(backend, model);
        self.model.scheduler = resolved.scheduler;
        self.model.refreshes_sample_shadows = resolved.refreshes_sample_shadows;
        self.model.kernel_fallback = resolved.kernel_fallback;
        self.refresh_kernel_stats();
        self.model.scheduler.is_some()
    }

    /// Like [`Self::step`], but run no time after `limit`: settle host
    /// writes at the current time if it is not after `limit`, and advance
    /// only to a time up to `limit`. Returns `None` when nothing was run.
    pub fn step_until<E>(
        &mut self,
        executor: &mut E,
        limit: u64,
    ) -> Result<Option<u64>, SimulatorErrorCode>
    where
        E: SimulationExecutor<Backend = B>,
    {
        self.stopped = false;
        let mut settled = None;
        let mut native_time = None;
        let mut native_rounds = 0u64;
        let mut host_only = false;
        // The observed signals do not change during the loop.
        self.adopt_scheduler(executor.backend());
        let observable = !self.observation_needs_reference();
        while self.compiles_slots()
            && observable
            && self.finalizing.is_none()
            && self.suspended.is_none()
            && !self.declarations_pending
        {
            let Some(next) = self.next_event_time().filter(|&time| time <= limit) else {
                return Ok(settled);
            };
            let Some(end) = self.compiled_limit(executor, limit, true) else {
                break;
            };
            if next > self.scheduler.time && !self.leave_time(executor)? {
                return Ok(Some(self.scheduler.time));
            }
            if native_time != Some(next) {
                // Native reentry has consumed host_pending and may have queued
                // same-time continuations. Classify the whole timestamp once.
                host_only = self.host_pending && self.next_work_time() != Some(next);
            }
            executor.await_runtime_event_room();
            // `end` bounds this run to the first timestamp. A zero delay
            // may need several generated rounds to finish that timestamp.
            let before = self.stats.compiled_slots;
            settled = self.run_compiled(executor, end, u64::MAX, false)?;
            let rounds = self.stats.compiled_slots - before;
            native_rounds = if native_time == Some(next) {
                native_rounds.saturating_add(rounds)
            } else {
                // Like the reference loop, charge rounds after the first.
                rounds.saturating_sub(1)
            };
            native_time = Some(next);
            // A backend safe point must not restart the timestamp's bound.
            if let Err(Halt::Error(error)) = self.charge(native_rounds, None) {
                let _ = self.finish_timed_boundary(executor, self.scheduler.time);
                let _ = executor.flush_output();
                return Err(error);
            }
            // Public step advances beyond host-only settling when another
            // event is available, just like the reference step_time contract.
            if self.stopped || self.finished || (!host_only && self.next_work_time() != Some(next))
            {
                return Ok(settled);
            }
        }
        self.step_reference_until(executor, limit)
            .map(|time| time.or(settled))
    }

    fn step_reference_until<E>(
        &mut self,
        executor: &mut E,
        limit: u64,
    ) -> Result<Option<u64>, SimulatorErrorCode>
    where
        E: SimulationExecutor<Backend = B>,
    {
        if self.native.is_some() {
            self.unload_native(executor.backend())?;
        }
        self.stats.reference_steps = self.stats.reference_steps.saturating_add(1);
        executor.await_runtime_event_room();
        self.stopped = false;
        if self.finalizing.is_some() {
            if self.scheduler.time > limit {
                return Ok(None);
            }
            self.finalize_terminal(executor)?;
            return Ok(Some(self.scheduler.time));
        }
        match self.step_time(executor, limit) {
            Ok(time) => Ok(time),
            Err(Halt::Finish) => {
                self.finalize_terminal(executor)?;
                Ok(Some(self.scheduler.time))
            }
            // The time slot goes on when the simulation continues.
            Err(Halt::Stop) => {
                self.stopped = true;
                Ok(Some(self.scheduler.time))
            }
            Err(Halt::Error(error)) => {
                if matches!(&error, SimulatorErrorCode::Fatal { .. }) {
                    let _ = self.finalize_terminal(executor);
                    return Err(error);
                }
                // Preserve the primary runtime failure even if diagnostic
                // waveform output also fails. This does not resume processes.
                let _ = self.finish_timed_boundary(executor, self.scheduler.time);
                let _ = executor.flush_output();
                Err(error)
            }
        }
    }

    /// Run every time slot with work up to and including `end`, then move
    /// to `end`. A target before the current time changes nothing. Returns
    /// whether the simulation is at `end` afterwards; it is not when a
    /// process stopped it (`$stop`) or finished it on the way.
    pub fn run_until<E>(&mut self, executor: &mut E, end: u64) -> Result<bool, SimulatorErrorCode>
    where
        E: SimulationExecutor<Backend = B>,
    {
        self.run_until_observed(executor, end, &mut ())
    }

    /// [`Self::run_until`], showing every step to `observer`.
    pub fn run_until_observed<E, O>(
        &mut self,
        executor: &mut E,
        end: u64,
        observer: &mut O,
    ) -> Result<bool, SimulatorErrorCode>
    where
        E: SimulationExecutor<Backend = B>,
        O: StepObserver<E>,
    {
        if end < self.scheduler.time {
            // Time only moves forward. Moving the timestamp back while the
            // design keeps the state it reached would leave the two
            // describing different moments, so an earlier target is a no-op.
            return Ok(false);
        }
        if !self.run_slots_to(executor, end, observer)? {
            return Ok(false);
        }
        if self.finished {
            return Ok(false);
        }
        if end > self.scheduler.time && !self.leave_time(executor)? {
            return Ok(false);
        }
        self.advance_time(executor.backend_mut(), end);
        Ok(true)
    }

    /// Run time slots, as [`Self::run_until`] runs them, until nothing is
    /// due, the simulation stops or finishes, or `observer` interrupts the
    /// run between two steps. Unlike [`Self::run_until`], time stays at the
    /// last slot run.
    pub fn run_slots_observed<E, O>(
        &mut self,
        executor: &mut E,
        observer: &mut O,
    ) -> Result<(), SimulatorErrorCode>
    where
        E: SimulationExecutor<Backend = B>,
        O: StepObserver<E>,
    {
        self.run_slots_to(executor, u64::MAX, observer).map(drop)
    }

    /// The steps of the slots up to `end`. Returns whether every slot up to
    /// `end` ran: not when a process stopped the run or `observer`
    /// interrupted it. Unless `observer` reads the scheduling state, the
    /// consecutive runs of the compiled scheduler keep its kernels and clocks
    /// resident in its slots; the queues hold all of it again on return.
    fn run_slots_to<E, O>(
        &mut self,
        executor: &mut E,
        end: u64,
        observer: &mut O,
    ) -> Result<bool, SimulatorErrorCode>
    where
        E: SimulationExecutor<Backend = B>,
        O: StepObserver<E>,
    {
        // Observations remain fixed, but a newly published scheduler may
        // let the run keep its queues resident across multiple slots.
        self.adopt_scheduler(executor.backend());
        let mut resident = !observer.reads_scheduling_state() && self.may_stay_resident();
        let mut compiles = self.compiles_slots() && !self.observation_needs_reference();
        let mut waiting_kernels = self
            .model
            .scheduler
            .as_ref()
            .map_or(0, |scheduler| scheduler.wait_kernels);
        while let Some(next_time) = self.next_event_time() {
            if next_time > end {
                break;
            }
            if observer.interrupts(self) {
                return self.leave_resident(executor, Ok(false));
            }
            if !compiles && self.adopt_scheduler(executor.backend()) {
                compiles = self.compiles_slots() && !self.observation_needs_reference();
                waiting_kernels = self.model.scheduler.as_ref().unwrap().wait_kernels;
                resident = !observer.reads_scheduling_state() && self.may_stay_resident();
            }
            // A process the scheduler does not run waits: the slot stays in
            // the reference loop. Test that first, as designs with such
            // processes fail it at every step.
            let compiled = if self.finalizing.is_none()
                && compiles
                && self.process_state.waiters.len() <= waiting_kernels
            {
                self.compiled_limit(executor, end, observer.one_slot())
            } else {
                None
            };
            // A host that stops or finishes the run there unloads first.
            if compiled.is_some()
                && next_time > self.scheduler.time
                && !self.leave_time(executor)?
            {
                return Ok(false);
            }
            observer.before_step(self, executor);
            let result = match compiled {
                Some(limit) => {
                    executor.await_runtime_event_room();
                    let budget = observer.budget(self);
                    self.run_compiled(executor, limit, budget, resident)
                }
                None => self.step_reference_until(executor, end),
            };
            if let Err(error) = observer.after_step(self, executor, end, &result) {
                return self.leave_resident(executor, Err(error));
            }
            // A failed run or step unloaded before it returned.
            result?;
            if self.stopped {
                return self.leave_resident(executor, Ok(false));
            }
        }
        self.leave_resident(executor, Ok(true))
    }

    /// `result`, with the queues the scheduling state again: a run loop
    /// returns through it.
    #[inline]
    fn leave_resident<E>(
        &mut self,
        executor: &mut E,
        result: Result<bool, SimulatorErrorCode>,
    ) -> Result<bool, SimulatorErrorCode>
    where
        E: SimulationExecutor<Backend = B>,
    {
        if self.native.is_some() {
            self.unload_native(executor.backend())?;
        }
        result
    }

    /// The host's work before a run leaves the current time
    /// ([`HostBoundary::try_leave_time`]). Returns `false` when it stopped
    /// or finished the simulation.
    fn leave_time<E>(&mut self, executor: &mut E) -> Result<bool, SimulatorErrorCode>
    where
        E: SimulationExecutor<Backend = B>,
    {
        let left = executor.try_leave_time(self.scheduler.time);
        if left.is_err() && self.native.is_some() {
            // The terminal and error paths below read the runtime's queues.
            self.unload_native(executor.backend())?;
        }
        match left {
            Ok(()) => Ok(true),
            Err(Halt::Stop) => {
                self.stopped = true;
                Ok(false)
            }
            Err(Halt::Finish) => {
                self.finalize_terminal(executor)?;
                Ok(false)
            }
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

    /// Select the loop that runs time slots.
    pub fn set_scheduler_mode(&mut self, mode: SchedulerMode) {
        self.stats.mode = mode;
    }

    /// The loop that runs time slots, what it ran and how each process
    /// kernel is scheduled.
    pub fn scheduler_stats(&self) -> &SchedulerStats {
        &self.stats
    }

    /// Whether a process handle names a process (IEEE 1800-2023 9.7), which
    /// state files do not record.
    pub fn names_processes(&self) -> bool {
        !self.process_state.process_handles.is_empty()
    }

    /// The activations held and the bytes they hold: each one's own state
    /// and saved call stack, each process description they refer to once,
    /// as activations of one kernel share its description, and the pool of
    /// local cells they share.
    pub fn activation_footprint(&self) -> (u64, u64) {
        let activations = &self.process_state.activations;
        let own: usize = activations
            .iter()
            .map(|activation| {
                std::mem::size_of::<Activation>()
                    + activation.private.bytes()
                    + activation.locals.capacity() * std::mem::size_of::<Option<usize>>()
                    + activation.pending.capacity() * std::mem::size_of::<usize>()
                    + activation.control.observes.capacity() * std::mem::size_of::<usize>()
                    + (activation.control.events.capacity()
                        + activation.control.observed_events.capacity())
                        * std::mem::size_of::<u32>()
                    + activation
                        .join
                        .as_ref()
                        .map_or(0, |(_, children)| children.capacity())
                        * std::mem::size_of::<usize>()
            })
            .sum();
        let stacks: usize = self
            .process_state
            .call_stacks
            .values()
            .map(|saved| saved.stack.capacity())
            .sum();
        let mut seen = fxhash::FxHashSet::default();
        let descriptions: usize = self
            .model
            .processes
            .iter()
            .filter(|refs| seen.insert(std::sync::Arc::as_ptr(refs)))
            .map(|refs| refs.bytes())
            .sum();
        // The pool of local cells the activations share, once, with the
        // digits of each value's planes.
        let digits = |value: &num_bigint::BigUint| value.bits().div_ceil(64) as usize * 8;
        let cells: usize = self.process_state.cells.capacity()
            * std::mem::size_of::<crate::timing::Value>()
            + self
                .process_state
                .cells
                .iter()
                .map(|(value, mask)| digits(value) + digits(mask))
                .sum::<usize>();
        let count = activations.len().max(self.model.processes.len());
        (count as u64, (own + stacks + descriptions + cells) as u64)
    }

    /// The signals whose changes the host observes inside a time slot (see
    /// [`HostBoundary::before_domains`]). The slots in which a kernel or
    /// host clock of the compiled scheduler may change an observed event
    /// signal run in the reference loop, where the host sees the change
    /// before any domain commits; the other kernels' slots stay compiled.
    /// When data without an event bit is observed, slots that can resume
    /// waiters a domain wakes also use the reference loop, preserving the
    /// boundary between a domain's change and the processes it wakes.
    pub fn set_observed_signals(&mut self, signals: impl IntoIterator<Item = SignalSlot>) {
        // Residency is judged once per run loop, from the observed events.
        debug_assert!(self.native.is_none());
        let Some(scheduler) = &self.model.scheduler else {
            return;
        };
        self.observed_data = false;
        self.observed_events =
            crate::schedule::EventMask::of(signals.into_iter().flat_map(|signal| {
                let mut found = false;
                let bits: Vec<usize> = self
                    .model
                    .signal_to_ids
                    .get(&signal)
                    .into_iter()
                    .flatten()
                    .filter_map(|event| scheduler.events.iter().position(|id| id == event))
                    .inspect(|_| found = true)
                    .collect();
                self.observed_data |= !found;
                bits
            }));
    }

    /// [`Self::step_until`], showing the step to `observer`. An error of
    /// the observer replaces the step's result.
    pub fn step_until_observed<E, O>(
        &mut self,
        executor: &mut E,
        limit: u64,
        observer: &mut O,
    ) -> Result<Option<u64>, SimulatorErrorCode>
    where
        E: SimulationExecutor<Backend = B>,
        O: StepObserver<E>,
    {
        observer.before_step(self, executor);
        let result = self.step_until(executor, limit);
        observer.after_step(self, executor, limit, &result)?;
        result
    }

    /// Whether the host changed state that the next step settles at the
    /// current time first.
    pub fn host_pending(&self) -> bool {
        self.host_pending
    }

    /// Whether runtime-owned activation storage needs a same-design checkpoint.
    pub fn has_fork_activations(&self) -> bool {
        !self.process_state.activations.is_empty()
    }

    /// Set whether the next step settles host changes at the current time
    /// first, as when copying another simulation's state.
    #[doc(hidden)]
    pub fn set_host_pending(&mut self, pending: bool) {
        self.host_pending = pending;
    }

    /// Complete a boundary reached from an entry point that returns runtime
    /// errors rather than scheduler control halts.
    fn finish_timed_boundary<E>(
        &mut self,
        executor: &mut E,
        time: u64,
    ) -> Result<(), SimulatorErrorCode>
    where
        E: SimulationExecutor<Backend = B>,
    {
        self.retain_timed_roots(executor);
        match executor.try_finish_timed_step(time) {
            Ok(()) => Ok(()),
            Err(Halt::Error(error)) => {
                if matches!(&error, SimulatorErrorCode::Fatal { .. }) {
                    let _ = self.finalize_terminal(executor);
                }
                Err(error)
            }
            Err(Halt::Finish) => {
                self.finalize_terminal(executor)?;
                Ok(())
            }
            Err(Halt::Stop) => {
                self.stopped = true;
                Ok(())
            }
        }
    }

    /// Whether a process requested the end of the simulation.
    pub fn is_finished(&self) -> bool {
        self.finished
    }

    /// Whether the last step returned because a process suspended the
    /// simulation with `$stop` (IEEE 1800-2023 20.2). The simulation is
    /// suspended in the middle of a time slot, and the next step continues it
    /// after the `$stop`.
    pub fn is_stopped(&self) -> bool {
        self.stopped
    }

    /// Whether the simulation is suspended in the middle of a time slot, so
    /// that its scheduling state cannot be captured.
    pub fn is_suspended(&self) -> bool {
        self.suspended.is_some()
            || (self.stopped && (self.declarations_pending || self.finalizing.is_some()))
    }

    /// Settle externally driven state against the previous edge baseline even
    /// when no clock/reset signal is explicitly scheduled at this timestamp.
    pub fn settle_at<E>(
        &mut self,
        executor: &mut E,
        time: u64,
    ) -> Result<Option<u64>, SimulatorErrorCode>
    where
        E: SimulationExecutor<Backend = B>,
    {
        self.slot_passes = 0;
        self.slot_resumed.clear();
        match self.step_round(executor, time, Vec::new(), Vec::new(), true, false) {
            Ok(()) => {
                self.finish_timed_boundary(executor, time)?;
                Ok(Some(time))
            }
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
                // Preserve the primary runtime failure even if diagnostic
                // waveform output also fails. This does not resume processes.
                let _ = self.finish_timed_boundary(executor, self.scheduler.time);
                let _ = executor.flush_output();
                Err(error)
            }
        }
    }

    /// Whether [`Self::note_host_writes`] needs settled combinational values to
    /// detect changes on combinationally driven event signals (such as gated or
    /// data-driven clocks and combinational asynchronous resets).
    pub fn needs_comb_for_host_writes(&self, logged: bool) -> bool {
        !self.finished
            && self.model.has_combinational_events
            && self.suspended.is_none()
            && !logged
            && self.process_state.waiters.is_empty()
            && self.model.counted.is_empty()
    }

    /// The host changed state since the last step: note whether the next
    /// step must settle the current time first because an event signal
    /// changed or a process may be woken.
    pub fn note_host_writes(&mut self, backend: &B, logged: bool) {
        if self.finished {
            return;
        }
        // With waiting processes or counted signals, a write may reach a
        // waited or counted signal through combinational logic that has not
        // settled yet; only settling the current time tells. Processes that
        // finished or wait for a time do not see it.
        // A suspended process must also see ordinary raw input writes settled
        // before its continuation reads combinational results.
        if self.suspended.is_some()
            || logged
            || !self.process_state.waiters.is_empty()
            || !self.model.counted.is_empty()
        {
            self.host_pending = true;
            return;
        }
        // Otherwise only an event signal's change needs the current time.
        for (signal, id) in &self.model.topo_signals {
            if *id != usize::MAX && self.level(backend, *signal) != self.last_level(*id) {
                self.host_pending = true;
                return;
            }
        }
    }

    pub fn time(&self) -> u64 {
        self.scheduler.time
    }

    /// Set the scheduler time and publish it to the design's time slots.
    /// This does not evaluate processes or combinational logic.
    pub fn set_time(&mut self, backend: &mut B, time: u64) {
        self.scheduler.time = time;
        self.publish_time(backend, time);
    }

    /// Move to `time` without running anything there, as the end of a run
    /// to a time without work does. Design code reads the new time.
    pub fn advance_time(&mut self, backend: &mut B, time: u64) {
        if time > self.scheduler.time {
            self.sample_values(backend);
        }
        self.set_time(backend, time);
    }

    /// Copy each sampled variable into its copy, which then holds the value
    /// the variable has in the Preponed region of the next time slot (IEEE
    /// 1800-2023 4.4.2.1, 16.5.1). A timed simulation does it before
    /// advancing to a later timestamp and once before the first slot.
    /// Returning to the host at the same timestamp must retain the copy.
    pub fn sample_values(&self, backend: &mut B) {
        for &(variable, copy) in &self.model.sample_shadows {
            crate::copy_signal(backend, variable, copy);
        }
    }

    /// Store `time` where design code reads the simulation time (`$time`).
    fn publish_time(&self, backend: &mut B, time: u64) {
        for &slot in &self.model.time_slots {
            backend.set(slot, time);
        }
    }

    /// Time of the next scheduled event or process wakeup. `None` once a
    /// process has finished the simulation.
    pub fn next_event_time(&self) -> Option<u64> {
        if self.finished {
            return None;
        }
        // Host writes are work of the current time.
        if self.host_pending || self.finalizing.is_some() {
            return Some(self.scheduler.time);
        }
        self.next_work_time()
    }

    /// Periodic clocks as (event id, period).
    pub fn clock_periods(&self) -> Vec<(usize, u64)> {
        self.scheduler
            .clocks
            .iter()
            .enumerate()
            .filter_map(|(id, clock)| Some((id, clock.as_ref()?.period.max(2))))
            .collect()
    }
}
