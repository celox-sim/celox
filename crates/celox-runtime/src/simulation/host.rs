//! The contract between the scheduler and the host that executes units.

use fxhash::{FxHashMap, FxHashSet};

use crate::{
    SignalSlot, SimulatorErrorCode,
    backend::SimBackend,
    timing::{CountedRefs, GatedWriteRefs, Halt, Value, read, write_gated},
};

/// The units a timed step executes: combinational settling, flip-flop
/// domains and process kernels.
pub trait UnitExecutor {
    type Backend: SimBackend;

    fn backend(&self) -> &Self::Backend;
    fn backend_mut(&mut self) -> &mut Self::Backend;
    fn eval_comb(&mut self) -> Result<(), Halt>;
    fn eval_apply_ff_at(&mut self, event: <Self::Backend as SimBackend>::Event)
    -> Result<(), Halt>;
    fn eval_only_ff_at(&mut self, event: <Self::Backend as SimBackend>::Event) -> Result<(), Halt>;
    fn apply_ff_at(&mut self, event: <Self::Backend as SimBackend>::Event) -> Result<(), Halt>;
    /// Run only when no intermediate observation is necessary.
    #[doc(hidden)]
    fn run_nba_batch(
        &mut self,
        _index: usize,
        _batch: &mut crate::timing::NbaBatch<'_>,
    ) -> Result<bool, Halt> {
        Ok(false)
    }

    /// Stage one iteration of a nonblocking event loop without
    /// publishing the updates or running an observation callback.
    #[doc(hidden)]
    fn stage_wait_updates(&mut self, _process: usize) -> Result<Option<u64>, Halt> {
        Ok(None)
    }

    /// As in SimBackend::stage_ready_group, with no intervening host work.
    #[doc(hidden)]
    fn stage_ready_group(
        &mut self,
        _base: usize,
        _bits: u64,
        _sites: &mut [u64; 64],
    ) -> Result<u64, Halt> {
        Ok(0)
    }

    /// As in SimBackend::run_ready_group, with no intervening host work.
    #[doc(hidden)]
    fn run_ready_group(&mut self, _base: usize, _bits: u64) -> Result<u64, Halt> {
        Ok(0)
    }

    fn run_process(&mut self, index: usize) -> Result<(), Halt> {
        Ok(self.backend_mut().run_process(index)?)
    }

    /// Run a process kernel on behalf of one dynamic activation. A
    /// host with suspended native calls must distinguish concurrent
    /// executions of the same kernel.
    fn run_process_activation(&mut self, _process: usize, kernel: usize) -> Result<(), Halt> {
        self.run_process(kernel)
    }

    /// The innermost host call of this process, or zero outside a callback.
    fn current_host_call(&self, _process: usize) -> u64 {
        0
    }

    /// Disable calls made inside a block, retaining its host caller.
    fn unwind_host_calls(&mut self, _process: usize, _keep: u64, _now: u64) -> Result<(), Halt> {
        Ok(())
    }

    /// The byte offset and value of the resume slot of the innermost
    /// function unit suspended in this process. Only needed for a watched
    /// call made from a resumable unit.
    fn unit_continuation(&self, _kernel: usize, _resume: u64, _top: usize) -> Option<(usize, u64)> {
        None
    }

    /// Release resources owned by a disabled process before its ID can
    /// be reused, including any outstanding deferred assertions. A host
    /// callback resumed by the disable observes its time in ticks.
    fn disable_process(&mut self, process: usize, _now: u64) -> Result<(), Halt> {
        self.cancel_deferred_assertion_process(process);
        Ok(())
    }

    /// Attribute deferred assertion records to this dynamic process execution.
    fn enter_deferred_assertion_process(&mut self, _process: usize) {}
    /// Consume this invocation's records before another execution context runs.
    fn leave_deferred_assertion_process(&mut self) {}
    /// A naturally completed process retains its pending assertion reports.
    fn finish_deferred_assertion_process(&mut self, _process: usize) {}
    /// Disabling a live process flushes its deferred assertion reports (16.4.4).
    fn cancel_deferred_assertion_process(&mut self, _process: usize) {}

    /// Prepare the declaration-only state before runtime static initializers.
    fn reset_declaration_startup(&mut self) -> Result<(), Halt> {
        Ok(())
    }
    /// Arm wildcard sensitivity against the completed declaration state.
    fn prime_declaration_startup(&mut self) -> Result<(), Halt> {
        Ok(())
    }
    /// Publish folded ordinary initial writes after static initialization.
    fn apply_declaration_startup(&mut self) -> Result<(), Halt> {
        Ok(())
    }

    /// Supply the per-slot bounds to synchronous native services, which
    /// enforce them without entering the reference scheduler.
    fn set_compiled_host_budgets(&mut self, _rounds: u64, _returns: u64) {}

    /// Replay raw host writes and settle the host's current-time changes in
    /// generated code before resuming HDL processes.
    fn compiled_host_inputs(&self) -> bool {
        false
    }

    fn put_compiled_host_inputs(
        &mut self,
        pending: bool,
        writes: Vec<(SignalSlot, Value)>,
    ) -> Result<(), SimulatorErrorCode> {
        if !pending && writes.is_empty() {
            Ok(())
        } else {
            Err(SimulatorErrorCode::InternalError)
        }
    }

    /// Import static Inactive, deferred Active and assertion region queues.
    fn compiled_region_queues(&self) -> bool {
        false
    }

    fn put_compiled_region_entry(&mut self, _pending: bool) {}

    /// Import the current Active ready queue into the generated scheduler.
    fn compiled_ready_queue(&self) -> bool {
        false
    }

    /// Import portable NBA queues at invocation boundaries and schedule their
    /// publication without the reference loop.
    fn compiled_nba_queues(&self) -> bool {
        false
    }

    fn put_compiled_nbas(
        &mut self,
        ready: Vec<super::NbaUpdate>,
        delayed: Vec<(u64, super::NbaUpdate)>,
    ) -> Result<(), SimulatorErrorCode> {
        if ready.is_empty() && delayed.is_empty() {
            Ok(())
        } else {
            Err(SimulatorErrorCode::InternalError)
        }
    }

    fn take_compiled_delayed_nbas(&mut self) -> Vec<(u64, super::NbaUpdate)> {
        Vec::new()
    }

    /// Whether a native run may have left NBA values for
    /// [`Self::take_compiled_nbas`] or [`Self::take_compiled_delayed_nbas`].
    /// By default, whenever native runs hold the queues.
    fn has_compiled_nbas(&self) -> bool {
        self.compiled_nba_queues()
    }

    /// Unpublished NBA values left by a native run, including an early error.
    fn take_compiled_nbas(&mut self) -> Vec<super::NbaUpdate> {
        Vec::new()
    }

    /// Perform a synchronous request after a kernel has stored its
    /// arguments and before that kernel resumes. The timestamp is the
    /// current scheduler time in the design's precision units.
    fn host_request(
        &mut self,
        request: &celox_design::HostRequestSite<SignalSlot>,
        _timestamp: u64,
    ) -> Result<(), Halt> {
        Err(SimulatorErrorCode::Runtime {
            message: format!(
                "host does not support {:?} request {}",
                request.kind, request.operation
            ),
            signals: Vec::new(),
        }
        .into())
    }
}

/// What a timed step tells the host around the units it executes. Every
/// hook defaults to doing nothing.
pub trait HostBoundary: UnitExecutor {
    /// Values the host wrote to signals that a wait watches since the last
    /// call, in write order (see [`crate::HostWatch`]).
    fn take_host_writes(&mut self) -> Vec<(SignalSlot, Value)> {
        Vec::new()
    }

    /// The design finished the simulation: further evaluation must not
    /// change its state.
    fn freeze(&mut self) {}

    /// Publish buffered diagnostic output without ending or freezing execution.
    fn flush_output(&mut self) -> Result<(), SimulatorErrorCode> {
        Ok(())
    }

    /// Freeze after a design-requested finish, reporting output failures.
    fn try_freeze(&mut self) -> Result<(), SimulatorErrorCode> {
        let output = self.flush_output();
        self.freeze();
        output
    }

    /// Whether to call [`Self::before_domains`] and sample event signals
    /// around that boundary. Hosts with no observer can skip both. Keep
    /// existing hosts that implement `before_domains` enabled by default.
    fn observes_domains(&self) -> bool {
        true
    }

    /// Called in every round when its processes and scheduled values have
    /// run and its flip-flop domains are about to evaluate: the round's
    /// edges are in state, and no domain has committed. Returns whether the
    /// host wrote state; the round then settles it before the domains read
    /// it. Writes to signals a wait watches are logged as in
    /// [`Self::take_host_writes`].
    fn before_domains(&mut self, _timestamp: u64) -> Result<bool, Halt> {
        Ok(false)
    }

    /// Whether the host watches the updates of a slot through
    /// [`Self::after_update`].
    fn observes_updates(&self) -> bool {
        false
    }

    /// Called after each update of a slot that may change a value the host
    /// watches: a process ran until it suspended, flip-flop domains
    /// committed, nonblocking assignments were published, scheduled values
    /// applied, or combinational logic settled. A value change callback runs
    /// after the change (IEEE 1800-2023 38.36.1, 4.10). Returns whether the
    /// host wrote state, as [`Self::before_domains`] does.
    fn after_update(&mut self, _timestamp: u64) -> Result<bool, Halt> {
        Ok(false)
    }

    /// Whether the host wrote state in [`Self::try_finish_timed_step`]
    /// since the last call. The writes are updates of that slot's time: the
    /// next step settles them there.
    fn take_slot_writes(&mut self) -> bool {
        false
    }

    /// Snapshot external-component inputs immediately before an event domain
    /// evaluates its sequential logic.
    fn stage_external_event(
        &mut self,
        _event: <Self::Backend as SimBackend>::Event,
        _timestamp: u64,
    ) -> Result<(), SimulatorErrorCode> {
        Ok(())
    }

    /// Fire external-component hooks after the event domain commits and
    /// before the following combinational settle.
    fn fire_external_event(
        &mut self,
        _event: <Self::Backend as SimBackend>::Event,
        _timestamp: u64,
    ) -> Result<(), SimulatorErrorCode> {
        Ok(())
    }

    /// How many time slots a compiled scheduler may run between calls of
    /// [`Self::try_finish_timed_step`]. The default keeps every slot in the
    /// runtime's loop.
    fn compiled_slots(&self) -> CompiledSlots {
        CompiledSlots::None
    }

    /// Called before every step of the reference loop and every run of the
    /// compiled scheduler: a host whose runtime events another thread
    /// drains waits here until that thread has taken them all, so that the
    /// next step's fit the ring buffer (a compiled run records at most a
    /// batch before it returns, plus its last slot's).
    fn await_runtime_event_room(&mut self) {}

    /// At a timed boundary, will the host collect or inspect roots? A host
    /// returning false must defer collection until it receives a fresh set
    /// of process values, queued payloads and suspended calls.
    fn needs_timed_process_roots(&mut self) -> bool {
        true
    }

    /// Include this slot in [`Self::retain_process_values`]. Hosts that can
    /// rule out a root by address may skip materializing the saved value.
    /// Existing hosts receive all the live slots in frame order.
    fn needs_process_value(&self, _signal: crate::SignalSlot) -> bool {
        true
    }

    /// Live values kept in dynamic process frames, outside backend state memory.
    fn retain_process_values(&mut self, _values: &[(crate::SignalSlot, crate::timing::Value)]) {}

    /// Visit the live values in frame order at one safepoint. Hosts that
    /// only need heap handles can consume them as the frames are decoded.
    /// The default delivers the complete slice to existing hosts.
    #[doc(hidden)]
    fn retain_live_process_values(
        &mut self,
        visit: impl FnOnce(&Self, &mut dyn FnMut(SignalSlot, std::borrow::Cow<'_, Value>)),
    ) where
        Self: Sized,
    {
        let mut values = Vec::new();
        visit(self, &mut |slot, value| {
            values.push((slot, value.into_owned()))
        });
        self.retain_process_values(&values);
    }

    /// Captured assignment payloads kept outside backend memory until their NBA region.
    fn retain_queued_nbas<'a>(&mut self, _updates: impl Iterator<Item = &'a super::NbaUpdate>)
    where
        Self: Sized,
    {
    }

    /// The frames of the calls that activations are suspended inside, kept
    /// outside backend state memory: each with the kernel it runs, called
    /// after [`Self::retain_process_values`] at the same safepoint.
    fn retain_call_stacks(&mut self, _stacks: &[(usize, &super::SavedCalls)]) {}

    /// Called after the state for a simulation timestamp has stabilized.
    fn finish_timed_step(&mut self, _timestamp: u64) {}

    /// Fallible timestamp boundary. The default preserves the original
    /// infallible hook for existing executor implementations.
    fn try_finish_timed_step(&mut self, timestamp: u64) -> Result<(), Halt> {
        self.finish_timed_step(timestamp);
        Ok(())
    }

    /// Active-region work has drained. Mature Observed deferred assertions
    /// before entering Reactive, so a later wakeup cannot flush them (16.4.1).
    fn try_observed_deferred_assertions(&mut self, _timestamp: u64) -> Result<(), Halt> {
        Ok(())
    }

    /// Called after [`Self::try_finish_timed_step`] when the time slot
    /// `timestamp` is over: no more work is due at that time. A step ends
    /// before its slot does when a process waits for zero time. The
    /// runtime's loop calls it; a host that has work here returns
    /// [`CompiledSlots::None`] from [`Self::compiled_slots`].
    fn try_end_time_slot(&mut self, _timestamp: u64) -> Result<(), Halt> {
        Ok(())
    }

    /// Called before a run or a step moves from `timestamp` to a later time:
    /// before the step of a later slot, and at the end of a run to a time
    /// without work. An error ends the run there, as an error of a step
    /// does, and so does a `$finish` the host ran there.
    fn try_leave_time(&mut self, _timestamp: u64) -> Result<(), Halt> {
        Ok(())
    }
}

/// How many time slots a compiled scheduler may run at once (see
/// [`HostBoundary::compiled_slots`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CompiledSlots {
    /// None: the runtime's loop runs every slot.
    None,
    /// One per run: the host acts at every slot boundary.
    One,
    /// Any number: the host's boundary call after the last slot of a run
    /// stands for the calls after the others.
    Any,
}

/// Backend execution hooks needed by the timed simulation engine: its
/// units and its host boundary.
///
/// The facade implements this contract to retain policy such as runtime-event
/// decoration and waveform capture outside the backend-independent scheduler.
pub trait SimulationExecutor: UnitExecutor + HostBoundary {}

impl<T: UnitExecutor + HostBoundary + ?Sized> SimulationExecutor for T {}

/// Host writes the runtime must observe one at a time: writes of counted
/// signals bump their counters, and writes of signals a wait watches are
/// logged for the waits to examine. Empty unless a timed simulation with
/// such signals is attached, so ordinary writes pay one emptiness check.
#[derive(Clone, Debug, Default)]
pub struct HostWatch {
    counted: FxHashMap<usize, CountedRefs>,
    waited: FxHashSet<usize>,
    /// Gated wait terms by the offset of their signal, whose counters a
    /// write bumps with the gate as the write leaves it.
    gated: FxHashMap<usize, Vec<GatedWriteRefs>>,
    log: Vec<(SignalSlot, Value)>,
}

impl HostWatch {
    pub fn new(counted: impl IntoIterator<Item = CountedRefs>, waited: FxHashSet<usize>) -> Self {
        Self {
            counted: counted
                .into_iter()
                .map(|refs| (refs.signal.offset, refs))
                .collect(),
            waited,
            gated: FxHashMap::default(),
            log: Vec::new(),
        }
    }

    /// Also count the writes of the signals of `gated` terms.
    pub fn with_gated(mut self, gated: FxHashMap<usize, Vec<GatedWriteRefs>>) -> Self {
        self.gated = gated;
        self
    }

    pub fn is_empty(&self) -> bool {
        self.counted.is_empty() && self.waited.is_empty() && self.gated.is_empty()
    }

    /// Run `write`, which writes `signal` in `backend`, and observe it.
    pub fn write<B: SimBackend>(
        &mut self,
        backend: &mut B,
        signal: SignalSlot,
        write: impl FnOnce(&mut B),
    ) {
        let counted = self.counted.get(&signal.offset).copied();
        let waited = self.waited.contains(&signal.offset);
        if counted.is_none() && !waited {
            if !self.gated.is_empty()
                && let Some(gated) = self.gated.get(&signal.offset)
            {
                write_gated(backend, signal, gated, write);
            } else {
                write(backend);
            }
            return;
        }
        let old = read(backend, signal);
        write(backend);
        let new = read(backend, signal);
        if let Some(counted) = counted {
            counted.bump(backend, &old, &new);
        }
        for term in self.gated.get(&signal.offset).into_iter().flatten() {
            term.bump(backend, &old, &new);
        }
        if waited && old != new {
            self.log.push((signal, new));
        }
    }

    /// The logged values of waited signals, in write order.
    pub fn log(&self) -> &[(SignalSlot, Value)] {
        &self.log
    }

    /// Replace the log, as when returning to a saved state.
    pub fn set_log(&mut self, log: Vec<(SignalSlot, Value)>) {
        self.log = log;
    }

    /// Take the logged values of waited signals, in write order.
    pub fn take_log(&mut self) -> Vec<(SignalSlot, Value)> {
        std::mem::take(&mut self.log)
    }

    pub fn has_log(&self) -> bool {
        !self.log.is_empty()
    }
}
