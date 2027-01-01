//! The process phase of a round: running ready kernels and filing them
//! where they resume.

use super::ready::ReadySet;
use crate::schedule::Rearm;

use celox_design::{HostRequestKind, ProcessOp, ProcessStatus};

use super::host::SimulationExecutor;
use super::round::Round;
use super::wait::wake_in_region;
use super::{RESUMED_PROCESSES, SimulationState};
use crate::{SignalSlot, SimulatorErrorCode, backend::SimBackend, timing::Halt};

/// What follows a kernel return. A publication may run combinational
/// code and probes on the same stack, so save the writer first.
enum Continuation {
    Suspend,
    Run,
    Publish,
}

impl From<bool> for Continuation {
    fn from(again: bool) -> Self {
        if again { Self::Run } else { Self::Suspend }
    }
}

impl<B: SimBackend> SimulationState<B> {
    /// Execute static declaration initializers before any ordinary process,
    /// combinational evaluation, or externally scheduled time-zero event.
    pub fn initialize_declarations<E>(&mut self, executor: &mut E) -> Result<(), SimulatorErrorCode>
    where
        E: SimulationExecutor<Backend = B>,
    {
        match self.initialize_declarations_inner(executor) {
            Ok(()) => Ok(()),
            Err(Halt::Finish) => self.finalize_terminal(executor),
            Err(Halt::Stop) => {
                self.stopped = true;
                Ok(())
            }
            Err(Halt::Error(error)) => {
                if matches!(&error, SimulatorErrorCode::Fatal { .. }) {
                    let _ = self.finalize_terminal(executor);
                }
                Err(error)
            }
        }
    }

    pub(super) fn initialize_declarations_inner<E>(&mut self, executor: &mut E) -> Result<(), Halt>
    where
        E: SimulationExecutor<Backend = B>,
    {
        if self.finished || !self.declarations_pending {
            return Ok(());
        }
        let declarations = self.declaration_processes.clone();
        let status = |executor: &E, process: usize| -> u8 {
            executor
                .backend()
                .get_as(self.model.processes[process].status)
        };
        if declarations
            .iter()
            .all(|&index| status(executor, index) == ProcessStatus::Done.code())
        {
            self.declarations_pending = false;
            return Ok(());
        }
        let started = declarations.iter().any(|&index| {
            status(executor, index) != 0
                || executor
                    .backend()
                    .get_as::<u32>(self.model.processes[index].resume)
                    != 0
        });
        if !started {
            executor.reset_declaration_startup()?;
        }
        let mut returns = 0;
        for &index in &declarations {
            loop {
                let status: u8 = executor
                    .backend()
                    .get_as(self.model.processes[index].status);
                if status == ProcessStatus::Done.code() {
                    break;
                }
                if !self.run_process(executor, 0, index, &mut returns)? {
                    let status: u8 = executor
                        .backend()
                        .get_as(self.model.processes[index].status);
                    if status != ProcessStatus::Done.code() {
                        return Err(SimulatorErrorCode::Runtime {
                            message: "static declaration initializer cannot suspend for HDL timing"
                                .into(),
                            signals: Vec::new(),
                        }
                        .into());
                    }
                }
            }
        }
        executor.prime_declaration_startup()?;
        self.quiet_counters.clear();
        self.synchronize_event_values(executor.backend());
        for (saved, counted) in self
            .process_state
            .domain_counters
            .iter_mut()
            .zip(&self.model.counted)
        {
            *saved = counted.refs.snapshot(executor.backend());
        }
        self.process_wakeups
            .retain(|std::cmp::Reverse((_, index))| !declarations.contains(index));
        for index in declarations {
            self.queues.ready.remove(&index);
        }
        executor.apply_declaration_startup()?;
        // The startup copies a variable's initialized value into its
        // copies (16.5.1 histories, hidden event copies); that copy is no
        // edge of the variable, so rebase edge detection on it.
        self.synchronize_event_values(executor.backend());
        self.declarations_pending = false;
        Ok(())
    }

    /// Run process `process` once and file it where it resumes. Returns
    /// whether it resumes at once (a queued nonblocking assignment or a
    /// yield), in which case the caller checks the state before running it
    /// again: the return separates the writes before and after it.
    pub(super) fn run_process<E>(
        &mut self,
        executor: &mut E,
        current_time: u64,
        process: usize,
        returns: &mut u64,
    ) -> Result<bool, Halt>
    where
        E: SimulationExecutor<Backend = B>,
    {
        self.run_one(executor, current_time, process, returns, None)
    }

    fn save_resident(&mut self, backend: &mut B, process: usize) {
        self.save_call_stack(backend, process);
        self.save_private(backend, process);
    }

    fn run_one<E: SimulationExecutor<Backend = B>>(
        &mut self,
        executor: &mut E,
        current_time: u64,
        process: usize,
        returns: &mut u64,
        mut resident: Option<&mut bool>,
    ) -> Result<bool, Halt> {
        // Only the immediate continuation loop can retain a frame.
        // Taking ownership here consumes the previous iteration's loan.
        let retained = resident.as_deref_mut().is_some_and(std::mem::take);
        self.note_resumption(process);
        self.sampled_waiters.remove(&process);
        // A static root without handles or children needs only its event
        // baselines rearmed. Its backend still executes the body, including
        // the stores to continuation, status and delay used by checkpoints.
        if !retained
            && !self.shows_updates
            && self.kernel_count == self.model.processes.len()
            && self
                .process_state
                .activations
                .get(process)
                .map_or(self.frame_kernels.is_empty(), |a| {
                    a.kernel == process && a.live && a.pending.is_empty() && !a.control.exposed
                })
        {
            let plain = match self.model.rearm[process] {
                Rearm::FirstWait => true,
                Rearm::Dynamic => false,
                // The resume ID lives in the checkpointed image. Even
                // after a restore the initial #0 must visit Inactive.
                Rearm::AfterInitialDelay => {
                    executor
                        .backend()
                        .get_as::<u64>(self.model.processes[process].resume)
                        != 0
                }
            };
            if plain || self.stage_updates(executor, process, returns)? {
                if let Some(a) = self.process_state.activations.get_mut(process) {
                    a.control.level_wait = false;
                }
                self.continued = None;
                if plain {
                    executor.run_process_activation(process, process)?;
                }
                self.register_waiter(executor.backend_mut(), process, 0)?;
                return Ok(false);
            }
        }
        // Its wait or its deadline resumed it: neither holds any more, and it
        // arms both again when it waits again.
        if self.model.processes[process].deadline.is_some() {
            self.process_state.waiters.remove(process);
            self.process_wakeups
                .retain(|&std::cmp::Reverse((_, id))| id != process);
        }
        let slots = &self.model.processes[process];
        let call_top = slots.call_top;
        let stack = call_top.is_some();
        let private = slots.frame.is_some();
        let requests = !slots.host_requests.is_empty();
        let kernel = if retained && private {
            self.resident_activation(executor.backend(), process)
        } else {
            self.restore_activation(executor.backend_mut(), process)
        };
        if let Some(activation) = self.process_state.activations.get_mut(process) {
            activation.control.level_wait = false;
        }
        if let Some(top) = call_top {
            if retained {
                // Consume the previous suspension's length just as saving
                // the stack would. The frame data stays in the same buffer.
                executor.backend_mut().set(top, 0u32);
            } else {
                self.restore_call_stack(executor.backend_mut(), process);
            }
        }
        if requests {
            self.restore_parked_result(executor.backend_mut(), process);
        } else {
            // Consume the one-shot continuation marker even if this process
            // has no host site that could have parked a result.
            self.continued = None;
        }
        let result = self.run_activation(executor, current_time, process, kernel, returns);
        // Publish the shared cells on every return. Only the immediate
        // continuation of this process may keep private bytes resident.
        // A generated event probe can use the same stack even during
        // observation of a single statement.
        if let Some(retain) = resident
            && (private || stack)
            && matches!(result, Ok(Continuation::Run))
            && !self.shows_updates
            && !self.has_write_observers()
            && self.process_state.waiters.get(process).is_none()
            && self
                .process_state
                .activations
                .get(process)
                .is_none_or(|a| a.live)
            && (!stack
                || (executor.backend().retains_call_stack()
                    && (!self.has_event_probes || self.process_state.waiters.none_driven())))
        {
            *retain = true;
        } else if private || stack {
            self.save_resident(executor.backend_mut(), process);
        }
        if private {
            self.save_locals(executor.backend(), process);
        }
        let result = match result {
            Ok(Continuation::Publish) => {
                executor.eval_comb()?;
                self.observe_settled(executor.backend_mut())?;
                Ok(true)
            }
            Ok(Continuation::Run) => Ok(true),
            Ok(Continuation::Suspend) => Ok(false),
            Err(halt) => Err(halt),
        };
        // The run may have spawned children, exposed a handle or exited.
        // Inspect the activation after it ran. Only children and status
        // observers need a read of the result status here.
        if let Some(activation) = self.process_state.activations.get(process) {
            let retire = !activation.live;
            if matches!(result, Ok(false))
                && (!activation.pending.is_empty() || activation.control.exposed)
            {
                let status = executor
                    .backend()
                    .get_as::<u8>(self.model.processes[process].status);
                if status != ProcessStatus::Arm.code() {
                    self.release_children(process);
                    // A false reevaluation remains at the same wait. Announcing
                    // it could make mutual status observers wake forever.
                    if status != ProcessStatus::Pending.code() {
                        self.process_changed(process);
                    }
                }
            }
            if retire {
                self.retire_activation(process);
            }
        }
        result
    }

    // Keep NBA publication, sampling order and return accounting in the
    // scheduler. The backend only captures private values between waits.
    fn stage_updates<E: SimulationExecutor<Backend = B>>(
        &mut self,
        executor: &mut E,
        process: usize,
        returns: &mut u64,
    ) -> Result<bool, Halt> {
        let refs = &self.model.processes[process];
        if refs.nba_sites.is_empty()
            || refs.nba_sites.len() > 64
            || self.return_budget.saturating_sub(*returns) < refs.nba_sites.len() as u64
            || self.has_write_observers()
            || self.model.waits_by_offset.is_none()
            || refs.frame.is_some()
            || refs.call_top.is_some()
            || refs.deadline.is_some()
            || refs.program.is_some()
            || !refs.host_requests.is_empty()
            // An overflowing delay must stop at the issuing continuation,
            // before evaluating any later site or rearming the wait.
            || refs.nba_sites.iter().any(|s| s.delay > u64::MAX - self.scheduler.time)
        {
            return Ok(false);
        }
        let Some(bits) = executor.stage_wait_updates(process)? else {
            // A loop can revisit one site, so the single-use mask cannot
            // represent its issues. Keep the ordered queue and reuse the
            // compiled entry if its private writes need no observations.
            if self.model.scalar_events.is_none()
                || !matches!(self.model.process_events[process].as_deref(), Some([]))
                || !matches!(self.model.wait_listeners[process].as_deref(), Some([]))
                || refs.nba_sites.iter().any(|s| {
                    s.unit
                        || s.pending.is_some()
                        || s.string_index.is_some()
                        || s.re_nba
                        || s.delay_slot.is_some()
                        || s.delay != 0
                })
            {
                return Ok(false);
            }
            let mut batch = crate::timing::NbaBatch {
                sites: &refs.nba_sites,
                queue: &mut self.process_state.nba_queue,
                remaining: self.return_budget - *returns,
                issued: 0,
            };
            let completed = executor.run_nba_batch(process, &mut batch);
            // The initial invocation is already in the history. If the
            // last return failed its budget check there was no next run.
            let resumed = batch.invocations() - 1;
            *returns += batch.issued;
            for _ in 0..resumed.min(RESUMED_PROCESSES as u64) {
                self.note_resumption(process);
            }
            self.charge(*returns, Some(process))?;
            return completed;
        };
        self.enqueue_staged(executor.backend_mut(), process, returns, bits)?;
        Ok(true)
    }

    fn enqueue_staged(
        &mut self,
        backend: &mut B,
        process: usize,
        returns: &mut u64,
        mut bits: u64,
    ) -> Result<(), Halt> {
        while bits != 0 {
            let site = bits.trailing_zeros() as usize;
            bits &= bits - 1;
            self.queue_nba(backend, process, site)?;
            *returns += 1;
            self.note_resumption(process);
        }
        Ok(())
    }

    /// Give `process`, resumed after a process request parked it, the result
    /// that the park gave: a status of 0 for a blocking mailbox method, which
    /// calls it again to collect what a later operation left for it (see
    /// `SimulationState::mailbox_request`), and 1 for an event wait, which
    /// tells it that it resumed from the wait. A request of a function unit
    /// passes its results through staging variables that every activation of
    /// its site shares (see `Ff::request_host` in `celox-frontend-sv`), which
    /// the requests of other processes may have written since. The site is
    /// the one its own status and delay slots still name; a process that a
    /// request did not park runs again right away with the results it wrote.
    ///
    /// This covers every result read after a park: those of the other
    /// requests that park (a semaphore's `get`, `await`, `suspend`) are
    /// ignored, and other host requests never park. If a new kind of request
    /// that parks a process comes with a result, keep the staging of each
    /// request in the frame slots of its activation instead, so that
    /// activations cannot overwrite each other's results. That needs a
    /// frame-relative form of the host request values in `celox-design` (a
    /// breaking change), the frame layout of each site from the frontend, and
    /// the translation in the runtime, also for checkpoints of saved call
    /// stacks: about 400 to 800 lines.
    fn restore_parked_result(&mut self, backend: &mut B, process: usize) {
        if self.continued.take() == Some(process) {
            return;
        }
        let slots = &self.model.processes[process];
        let status: u8 = backend.get_as(slots.status);
        if ProcessStatus::from_code(status) != Some(ProcessStatus::HostRequest) {
            return;
        }
        let Some((HostRequestKind::Process, index)) =
            HostRequestKind::decode(backend.get_as(slots.delay))
        else {
            return;
        };
        let Some(site) =
            celox_design::host_request_site(&slots.host_requests, HostRequestKind::Process, index)
        else {
            return;
        };
        let parked = match ProcessOp::from_code(site.operation & 0xff) {
            Some(ProcessOp::MailboxPut | ProcessOp::MailboxGet | ProcessOp::MailboxPeek) => 0u32,
            Some(ProcessOp::WaitEvent | ProcessOp::WaitTriggered | ProcessOp::WaitOrder) => 1,
            _ => return,
        };
        if let Some(result) = site.results.first() {
            backend.set(result.id, parked);
        }
    }

    fn run_activation<E>(
        &mut self,
        executor: &mut E,
        current_time: u64,
        process: usize,
        kernel: usize,
        returns: &mut u64,
    ) -> Result<Continuation, Halt>
    where
        E: SimulationExecutor<Backend = B>,
    {
        {
            executor.enter_deferred_assertion_process(process);
            let result = executor.run_process_activation(process, kernel);
            executor.leave_deferred_assertion_process();
            result?;
            let status: u8 = executor
                .backend()
                .get_as(self.model.processes[process].status);
            let delay = || -> u64 {
                executor
                    .backend()
                    .get_as(self.model.processes[process].delay)
            };
            match ProcessStatus::from_code(status) {
                Some(ProcessStatus::Delay) => {
                    let delay = delay();
                    self.wake_after(current_time, delay, process)?;
                }
                Some(ProcessStatus::InactiveDelay) => {
                    let delay = delay();
                    if delay != 0 {
                        self.wake_after(current_time, delay, process)?;
                    } else if self.model.processes[process].program.is_some() {
                        // A program process resumes in the Re-Inactive
                        // region (IEEE 1800-2023 4.4.2.7).
                        self.process_state.re_inactive.insert(process);
                    } else {
                        self.process_state.inactive.insert(process);
                    }
                }
                Some(ProcessStatus::Done) => {
                    self.end_activation(process);
                    executor.finish_deferred_assertion_process(process);
                    // A declaration may start a program sampler. Completing
                    // the initializer does not end an initial procedure.
                    if let Some(program) = self.model.processes[process].program
                        && self.model.processes[process].kind
                            != celox_design::ProcessKind::Initializer
                    {
                        self.finish_program_if_ended(executor, current_time, program)?;
                    }
                }
                Some(ProcessStatus::Exit) => {
                    let program = self.model.processes[process]
                        .program
                        .ok_or(SimulatorErrorCode::InternalError)?;
                    self.exit_program_instance(executor, current_time, program)?;
                    self.program_kernel_ended(executor.backend())?;
                }
                Some(ProcessStatus::Finish) => return Err(Halt::Finish),
                Some(ProcessStatus::Wait | ProcessStatus::Pending) => {
                    let word = delay();
                    let site = (word & !celox_design::PROCESS_LEVEL_WAIT) as usize;
                    if let Some(activation) = self.process_state.activations.get_mut(process) {
                        activation.control.level_wait =
                            word & celox_design::PROCESS_LEVEL_WAIT != 0;
                    }
                    self.arm_waiter(
                        executor.backend_mut(),
                        process,
                        site,
                        status == ProcessStatus::Pending.code(),
                    )?;
                    // A wait that also ends at a time resumes the process
                    // then, unless a change resumes it first. An earlier
                    // time is one that overflowed.
                    if let Some(deadline) = self.model.processes[process].deadline
                        && let Some(time) = deadline_time(executor.backend(), deadline)
                    {
                        if time < self.scheduler.time {
                            return Err(Halt::Error(SimulatorErrorCode::Runtime {
                                message: format!(
                                    "process {process} delay overflows simulation time"
                                ),
                                signals: Vec::new(),
                            }));
                        }
                        self.process_wakeups
                            .push(std::cmp::Reverse((time, process)));
                    }
                }
                Some(status @ (ProcessStatus::Fork | ProcessStatus::Arm)) => {
                    let encoded = delay();
                    *returns += 1;
                    self.charge(*returns, Some(process))?;
                    return self
                        .fork_activation(
                            executor.backend_mut(),
                            process,
                            encoded,
                            status == ProcessStatus::Arm,
                        )
                        .map(Into::into);
                }
                Some(ProcessStatus::WaitFork) => return Ok(self.wait_for_children(process).into()),
                Some(ProcessStatus::DisableFork) => {
                    for child in self.disable_children(process) {
                        executor.disable_process(child, current_time)?;
                    }
                    return Ok(Continuation::Run);
                }
                Some(
                    action @ (ProcessStatus::EnterCall
                    | ProcessStatus::ReturnCall
                    | ProcessStatus::LeaveCall
                    | ProcessStatus::Local),
                ) => {
                    // A loop can cross a kernel boundary on every iteration.
                    // Its backedge counter is local to each invocation.
                    *returns += 1;
                    self.charge(*returns, Some(process))?;
                    self.advance_frame(executor.backend_mut(), process, action)?;
                    return Ok(Continuation::Run);
                }
                Some(ProcessStatus::Nba) => {
                    let site = delay() as usize;
                    self.queue_nba(executor.backend_mut(), process, site)?;
                    *returns += 1;
                    self.charge(*returns, Some(process))?;
                    return Ok(Continuation::Run);
                }
                Some(ProcessStatus::AssertionObserved) => {
                    self.queues.observed.insert(process);
                }
                Some(ProcessStatus::AssertionReactive) => {
                    self.queues.reactive.insert(process);
                }
                Some(ProcessStatus::HostRequest) => {
                    let (kind, index) = HostRequestKind::decode(delay())
                        .ok_or(SimulatorErrorCode::InternalError)?;
                    let request = celox_design::host_request_site(
                        &self.model.processes[process].host_requests,
                        kind,
                        index,
                    )
                    .ok_or(SimulatorErrorCode::InternalError)?;
                    if kind == HostRequestKind::Process {
                        let request = request.clone();
                        *returns += 1;
                        self.charge(*returns, Some(process))?;
                        let continued =
                            self.process_request(executor, current_time, process, &request)?;
                        if continued {
                            self.continued = Some(process);
                        }
                        return Ok(continued.into());
                    }
                    executor.enter_deferred_assertion_process(process);
                    let result = executor.host_request(request, current_time);
                    executor.leave_deferred_assertion_process();
                    result?;
                    *returns += 1;
                    self.charge(*returns, Some(process))?;
                    return Ok(Continuation::Run);
                }
                // The process continues after the `$stop`, first, when the
                // simulation does.
                Some(ProcessStatus::Stop) => {
                    self.stopped = true;
                    wake_in_region(&self.model.processes, &mut self.queues, process);
                    return Err(Halt::Stop);
                }
                Some(ProcessStatus::DeferActive) => {
                    *returns += 1;
                    self.charge(*returns, Some(process))?;
                    // An independent intra-assignment control has no user
                    // code after its comparison. Rearm it before the next
                    // store, even if the control counts repeated events.
                    if self.process_state.nba_observers.contains(&process) {
                        return Ok(Continuation::Run);
                    }
                    self.process_state.deferred_ready.insert(process);
                    return Ok(Continuation::Suspend);
                }
                Some(status @ (ProcessStatus::PublishOutput | ProcessStatus::Yield)) => {
                    *returns += 1;
                    self.charge(*returns, Some(process))?;
                    return Ok(
                        if status == ProcessStatus::PublishOutput
                            && !self.process_state.waiters.none_driven()
                        {
                            Continuation::Publish
                        } else {
                            Continuation::Run
                        },
                    );
                }
                Some(ProcessStatus::EventProbe) | None => {
                    return Err(SimulatorErrorCode::InternalError.into());
                }
            }
            Ok(Continuation::Suspend)
        }
    }

    #[inline]
    fn note_resumption(&mut self, process: usize) {
        if self.slot_resumed.len() == RESUMED_PROCESSES {
            self.slot_resumed.pop_front();
        }
        self.slot_resumed.push_back(process);
    }

    // Only enter from pop_first. The stopped process, spawned
    // activations and event observers have their own priority rules.
    #[inline]
    fn try_group<E: SimulationExecutor<Backend = B>>(
        &mut self,
        executor: &mut E,
        first: usize,
        reactive: bool,
        observing: bool,
        returns: &mut u64,
    ) -> Result<bool, Halt> {
        let Some(&group) = self.group_masks.get(first / 64) else {
            return Ok(false);
        };
        let staged = group.staged & (1 << (first % 64)) != 0;
        let allowed = if staged {
            if observing || group.max_delay > u64::MAX - self.scheduler.time {
                return Ok(false);
            }
            // A plain wait or an assertion between two NBA producers
            // still belongs to the same independent, ordered prefix.
            group.staged | group.ordinary
        } else {
            group.ordinary
        };
        if self.shows_updates
            || self.kernel_count != self.model.processes.len()
            || allowed & (1 << (first % 64)) == 0
        {
            return Ok(false);
        }
        let base = first / 64 * 64;
        let mask = if observing {
            self.queues.observed.prefix(first, allowed)
        } else {
            self.region_ready(reactive).prefix(first, allowed)
        };
        // The group can issue at most 64 sites per root. Near the
        // return limit, charge individual suspensions in execution order.
        if staged
            && self.return_budget.saturating_sub(*returns)
                < u64::from((mask & group.staged).count_ones()) * 64
        {
            return Ok(false);
        }
        // charge_pass already accounted for the first Observed invocation.
        if observing
            && self.round_budget.saturating_sub(self.slot_passes) < u64::from(mask.count_ones() - 1)
        {
            return Ok(false);
        }
        // As for a single static wait, let the first activation initialize
        // the frames. Do not bypass handle publication or child release.
        let activations = &self.process_state.activations;
        if activations.is_empty() {
            if !self.frame_kernels.is_empty() {
                return Ok(false);
            }
        } else {
            let mut tail = mask;
            while tail != 0 {
                let process = base + tail.trailing_zeros() as usize;
                let Some(a) = activations.get(process) else {
                    return Ok(false);
                };
                if a.kernel != process || !a.live || !a.pending.is_empty() || a.control.exposed {
                    return Ok(false);
                }
                tail &= tail - 1;
            }
        }
        let mut sites = if staged { Some([0; 64]) } else { None };
        let mut ran = if let Some(updates) = &mut sites {
            executor.stage_ready_group(base, mask, updates)?
        } else {
            executor.run_ready_group(base, mask)?
        };
        if ran == 0 {
            return Ok(false);
        }
        debug_assert_eq!(ran & mask, ran);
        debug_assert_eq!(ran.trailing_zeros(), mask.trailing_zeros());
        if observing {
            self.slot_passes += u64::from(ran.count_ones() - 1);
            self.queues.observed.consume(first, ran);
        } else {
            self.region_ready(reactive).consume(first, ran);
        }
        self.continued = None;
        while ran != 0 {
            let id = base + ran.trailing_zeros() as usize;
            ran &= ran - 1;
            self.note_resumption(id);
            if let Some(a) = self.process_state.activations.get_mut(id) {
                a.control.level_wait = false;
            }
            let producer = group.staged & (1 << (id - base)) != 0;
            if producer && let Some(updates) = &sites {
                self.enqueue_staged(executor.backend_mut(), id, returns, updates[id - base])?;
            }
            if producer || self.model.rearm[id] != Rearm::Dynamic {
                self.register_waiter(executor.backend_mut(), id, 0)?;
            } else {
                match ProcessStatus::from_code(
                    executor.backend().get_as(self.model.processes[id].status),
                ) {
                    Some(ProcessStatus::Wait) => {
                        self.register_waiter(executor.backend_mut(), id, 0)?
                    }
                    Some(ProcessStatus::AssertionObserved) => {
                        self.queues.observed.insert(id);
                    }
                    Some(ProcessStatus::AssertionReactive) => {
                        self.queues.reactive.insert(id);
                    }
                    _ => return Err(SimulatorErrorCode::InternalError.into()),
                }
            }
        }
        Ok(true)
    }

    /// Resume the stopped process first, then run ready processes in declaration
    /// order, including those they wake, recording the event signals each changes.
    fn run_ready<E>(
        &mut self,
        executor: &mut E,
        current_time: u64,
        round: &mut Round,
        returns: &mut u64,
    ) -> Result<bool, Halt>
    where
        E: SimulationExecutor<Backend = B>,
    {
        let reactive = round.reactive;
        if self.region_ready(reactive).is_empty() {
            return Ok(false);
        }
        self.event_values(executor.backend(), &mut round.before);
        // The first observation also covers changes made before this batch.
        let mut observed = false;
        let mut resume_process = round.resume_process.take();
        if let Some(process) = resume_process {
            self.region_ready(reactive).remove(&process);
        }
        loop {
            let priority = resume_process
                .take()
                .or_else(|| {
                    let id = self.ready_observer(reactive)?;
                    self.region_ready(reactive).remove(&id);
                    Some(id)
                })
                .or_else(|| self.next_spawned(reactive));
            let process = if let Some(process) = priority {
                process
            } else if let Some(process) = self.region_ready(reactive).pop_first() {
                // The first observation may also pick up unrelated writes.
                if observed
                    && !self.has_write_observers()
                    && self.try_group(executor, process, reactive, false, returns)?
                {
                    continue;
                }
                process
            } else {
                break;
            };
            let mut resident = false;
            loop {
                let again = self.run_one(
                    executor,
                    current_time,
                    process,
                    returns,
                    Some(&mut resident),
                );
                if matches!(again, Err(Halt::Stop)) {
                    round.resume_process = Some(process);
                }
                // Each run is a separate update of the event signals, so a
                // pulse across two runs is an edge. A stop keeps those of its
                // run for the rest of the round.
                if matches!(again, Ok(_) | Err(Halt::Stop)) {
                    self.record_process_transitions(executor.backend(), round, process);
                }
                // A run that stops or finishes the simulation made its
                // updates all the same.
                if matches!(again, Ok(_) | Err(Halt::Stop | Halt::Finish)) {
                    self.report_update(executor)?;
                }
                let again = again?;
                // Before the next run, its edges must be seen. After the last
                // one, the check following the settle sees them: a settle
                // does not write what processes write.
                if again || !self.region_ready(reactive).is_empty() {
                    let writer = (observed && !self.shows_updates).then_some(process);
                    if let Err(error) = self.observe_process_writes(executor.backend_mut(), writer)
                    {
                        if resident {
                            self.save_resident(executor.backend_mut(), process);
                        }
                        return Err(error);
                    }
                    observed = true;
                }
                if resident {
                    debug_assert!(again && !self.shows_updates);
                    if !self.has_write_observers() {
                        // Neither a settle nor a generated observer can run.
                        continue;
                    }
                    self.save_resident(executor.backend_mut(), process);
                    resident = false;
                }
                if again && self.settle_event_observer_inputs(executor, None)? {
                    self.record_transitions(executor.backend(), round);
                }
                if again && self.resume_event_observers(reactive) {
                    // Deliver the occurrence and re-arm repeated controls
                    // before a later statement can issue another update
                    // or trigger the same named event again.
                    self.region_ready(reactive).insert(process);
                    self.spawned.push_front(process);
                    break;
                }
                if !again {
                    break;
                }
            }
        }
        Ok(true)
    }

    pub(super) fn run_observed_assertions<E>(
        &mut self,
        executor: &mut E,
        time: u64,
    ) -> Result<(), Halt>
    where
        E: SimulationExecutor<Backend = B>,
    {
        let mut returns = 0;
        while !self.queues.observed.is_empty() {
            self.charge_pass()?;
            let process = self
                .queues
                .observed
                .pop_first()
                .expect("nonempty observed queue");
            if self.try_group(executor, process, false, true, &mut returns)? {
                continue;
            }
            loop {
                match self.run_process(executor, time, process, &mut returns) {
                    Ok(true) => continue,
                    Ok(false) => break,
                    Err(halt) => {
                        if matches!(halt, Halt::Stop) {
                            self.queues.observed.insert(process);
                        }
                        return Err(halt);
                    }
                }
            }
        }
        Ok(())
    }

    #[inline]
    pub(super) fn has_write_observers(&self) -> bool {
        !self.process_state.nba_observers.is_empty() || !self.sampled_waiters.is_empty()
    }

    pub(super) fn observes_nba_writes(&self) -> bool {
        self.has_write_observers() || self.process_state.waiters.needs_nba_settle()
    }

    /// Re-arm each independent event control (9.4.5) before the next
    /// occurrence. It can be driven by another process in either region;
    /// its final update still uses the NBA or Re-NBA queue of its issuer.
    pub(super) fn resume_event_observers(&mut self, reactive: bool) -> bool {
        let state = &mut self.process_state;
        let (current, other) = if reactive {
            (&mut self.queues.reactive, &mut self.queues.ready)
        } else {
            (&mut self.queues.ready, &mut self.queues.reactive)
        };
        if !other.is_empty() {
            for process in state.nba_observers.iter().chain(&self.sampled_waiters) {
                if other.remove(process) {
                    current.insert(*process);
                }
            }
        }
        self.ready_observer(reactive).is_some()
    }

    /// A generated wait can read a combinational event expression or truth
    /// value. Refresh these before judging an occurrence at a write boundary
    /// (9.4.2.3), including a transition followed immediately by another one.
    fn settle_event_observer_inputs<E>(
        &mut self,
        executor: &mut E,
        written: Option<crate::SignalSlot>,
    ) -> Result<bool, Halt>
    where
        E: SimulationExecutor<Backend = B>,
    {
        let state = &self.process_state;
        let needed = written.is_some() && self.process_state.waiters.needs_nba_settle()
            || state
                .nba_observers
                .iter()
                .chain(&self.sampled_waiters)
                .any(|&process| {
                    let Some(waiter) = state.waiters.get(process) else {
                        return false;
                    };
                    let kernel = state.activations.get(process).map_or(process, |a| a.kernel);
                    let gates = self
                        .model
                        .wait_gates
                        .get(kernel)
                        .and_then(|sites| sites.get(waiter.site));
                    self.model.processes[process].wait_sites[waiter.site]
                        .iter()
                        .enumerate()
                        .any(|(index, term)| {
                            !term.named
                                && ((term.driven && Some(term.signal) != written)
                                    || gates
                                        .and_then(|site| site.get(index))
                                        .copied()
                                        .flatten()
                                        .is_some_and(|gate| !gate.at_write))
                        })
                });
        if needed {
            executor.eval_comb()?;
            self.observe_settled(executor.backend_mut())?;
        }
        Ok(needed)
    }

    /// A signal NBA can wake an independent control before the next NBA
    /// writes the same signal. Run only generated continuations here: each
    /// re-arms its wait or enqueues its captured assignment or trigger.
    pub(super) fn run_nba_observers<E>(
        &mut self,
        executor: &mut E,
        reactive: bool,
        written: crate::SignalSlot,
    ) -> Result<(), Halt>
    where
        E: SimulationExecutor<Backend = B>,
    {
        self.settle_event_observer_inputs(executor, Some(written))?;
        if self.resume_event_observers(reactive) {
            let mut returns = 0;
            while let Some(process) = self.ready_observer(reactive) {
                self.region_ready(reactive).remove(&process);
                while self.run_process(executor, self.scheduler.time, process, &mut returns)? {}
                // Keep this observer's staged value before running the next
                // one. Its update follows the original batch in its own region.
                self.capture_process_nba(executor.backend_mut(), process)?;
            }
        }
        Ok(())
    }

    fn ready_observer(&self, reactive: bool) -> Option<usize> {
        let state = &self.process_state;
        let ready = if reactive {
            &self.queues.reactive
        } else {
            &self.queues.ready
        };
        if ready.is_empty() {
            return None;
        }
        state
            .nba_observers
            .iter()
            .chain(&self.sampled_waiters)
            .copied()
            .find(|id| ready.contains(id))
    }

    /// The next child a process released when it blocked that is ready in
    /// the Reactive region if `reactive`, otherwise in the Active region.
    /// The processes of a fork start when their parent blocks (IEEE
    /// 1800-2023 9.3.2): they run before the other ready processes, as
    /// other simulators run them, rather than in the order of their index,
    /// after the processes the parent's blocking statement wakes, the
    /// parent among them. Region order and execution order within a region
    /// are otherwise free (4.7); this keeps both deterministic.
    fn next_spawned(&mut self, reactive: bool) -> Option<usize> {
        while let Some(child) = self.spawned.pop_front() {
            if self.region_ready(reactive).remove(&child) {
                return Some(child);
            }
        }
        None
    }

    /// The processes ready in the Reactive region if `reactive`, otherwise in
    /// the Active region.
    #[inline]
    fn region_ready(&mut self, reactive: bool) -> &mut ReadySet {
        if reactive {
            &mut self.queues.reactive
        } else {
            &mut self.queues.ready
        }
    }

    /// Choose these runnable Active/Reactive continuations after the ordinary
    /// ready work, while still preceding the Inactive and NBA regions (4.7).
    fn promote_deferred_ready(&mut self, reactive: bool) -> bool {
        let continuations: Vec<_> = self
            .process_state
            .deferred_ready
            .iter()
            .copied()
            .filter(|&index| self.model.processes[index].program.is_some() == reactive)
            .collect();
        for &index in &continuations {
            self.process_state.deferred_ready.remove(&index);
            self.region_ready(reactive).insert(index);
        }
        !continuations.is_empty()
    }

    /// `$exit` of program instance `program` (IEEE 1800-2023 24.7): every
    /// kernel and descendant of that program instance ends, as if it had run
    /// to its end, and any pending deferred assertions or host calls of
    /// still-active processes in that instance are flushed.
    fn exit_program_instance<E>(
        &mut self,
        executor: &mut E,
        current_time: u64,
        program: SignalSlot,
    ) -> Result<(), Halt>
    where
        E: SimulationExecutor<Backend = B>,
    {
        self.exit_program(executor.backend_mut(), program);
        // `$exit` kills the program's processes (IEEE 1800-2023 24.7): as for
        // kill() and a disable (9.7, 16.4.4), the reports still pending in
        // their queues are flushed. One that already finished keeps the
        // reports it left.
        for (index, candidate) in self.model.processes.iter().enumerate() {
            if candidate.program == Some(program) {
                executor.disable_process(index, current_time)?;
            }
        }
        Ok(())
    }

    /// `$exit` state transition for program instance `program` (IEEE 1800-2023
    /// 24.7): every kernel of its program instance ends, as if it had run to
    /// its end.
    fn exit_program(&mut self, backend: &mut B, program: SignalSlot) {
        let mut ended = Vec::new();
        let mut exited = Vec::new();
        for index in 0..self.model.processes.len() {
            let refs = &self.model.processes[index];
            if refs.program != Some(program) {
                continue;
            }
            backend.set(refs.status, ProcessStatus::Done.code());
            if let Some(activation) = self.process_state.activations.get_mut(index) {
                if activation.live {
                    ended.push(index);
                }
                activation.live = false;
                activation.control.suspended = None;
                activation.control.awaiting = None;
                activation.control.observes.clear();
                activation.control.level_wait = false;
                activation.pending.clear();
                activation.join = None;
            }
            let state = &mut self.process_state;
            self.sampled_waiters.remove(&index);
            state.waiters.remove(index);
            self.queues.ready.remove(&index);
            state.deferred_ready.remove(&index);
            self.queues.reactive.remove(&index);
            state.re_inactive.remove(&index);
            exited.push(index);
        }
        // Its processes are queued and waiting nowhere any more, also not
        // for the Observed region (16.4) or a mailbox (15.4).
        self.release_for_reuse(&exited, true);
        let model = &self.model;
        self.process_wakeups
            .retain(|std::cmp::Reverse((_, index))| {
                model.processes[*index].program != Some(program)
            });
        // Notify after the whole program is dead so awakened observers see
        // the terminal state of every sibling and descendant, not just the caller.
        for index in ended {
            self.process_changed(index);
        }
    }

    fn program_initial_done(&self, backend: &B, process: usize) -> bool {
        let done = ProcessStatus::Done.code();
        self.process_state
            .activations
            .get(process)
            .filter(|_| self.model.processes[process].frame.is_some())
            .map_or_else(
                || backend.get_as::<u8>(self.model.processes[process].status) == done,
                |activation| !activation.live,
            )
    }

    fn program_initials_done(&self, backend: &B, program: SignalSlot) -> bool {
        self.model
            .program_processes
            .iter()
            .copied()
            .filter(|&process| self.model.processes[process].program == Some(program))
            .all(|process| self.program_initial_done(backend, process))
    }

    /// A program process ended. Once every `initial` procedure of its program
    /// instance has ended, that instance implicitly executes `$exit`
    /// (IEEE 1800-2023 24.3, 24.7), terminating its descendant threads even
    /// while other program instances remain active. Once every program has
    /// ended, the simulation ends with an implicit `$finish`.
    pub(super) fn finish_program_if_ended<E>(
        &mut self,
        executor: &mut E,
        current_time: u64,
        program: SignalSlot,
    ) -> Result<(), Halt>
    where
        E: SimulationExecutor<Backend = B>,
    {
        self.finish_programs_if_ended(executor, current_time, &[program])
    }

    /// Check each affected program instance for implicit `$exit` before
    /// checking whether all programs in the simulation have ended.
    pub(super) fn finish_programs_if_ended<E>(
        &mut self,
        executor: &mut E,
        current_time: u64,
        programs: &[SignalSlot],
    ) -> Result<(), Halt>
    where
        E: SimulationExecutor<Backend = B>,
    {
        for &program in programs {
            if self.program_initials_done(executor.backend(), program) {
                self.exit_program_instance(executor, current_time, program)?;
            }
        }
        self.program_kernel_ended(executor.backend())
    }

    /// A program kernel ended. Once every program kernel has, the simulation
    /// ends with an implicit `$finish` (IEEE 1800-2023 24.3).
    fn program_kernel_ended(&self, backend: &B) -> Result<(), Halt> {
        let all_done = self
            .model
            .program_processes
            .iter()
            .all(|&process| self.program_initial_done(backend, process));
        if all_done { Err(Halt::Finish) } else { Ok(()) }
    }

    /// Mark the edges the processes of a pass caused and settle them.
    fn settle_pass<E>(&mut self, executor: &mut E, round: &mut Round) -> Result<(), Halt>
    where
        E: SimulationExecutor<Backend = B>,
    {
        let transitions = std::mem::take(&mut round.transitions);
        self.mark_scheduled_edges(executor.backend_mut(), round, &transitions);
        round.transitions = transitions;
        round.transitions.clear();
        self.settle_marked(executor, round)
    }

    /// The process phase of a round: the active and inactive regions before
    /// any domain publishes (IEEE 1800-2023 4.5). Without ready processes,
    /// waits or counted signals this is one settle, the batch step's.
    pub(super) fn process_phase<E>(
        &mut self,
        executor: &mut E,
        current_time: u64,
        round: &mut Round,
        mut entry: bool,
    ) -> Result<(), Halt>
    where
        E: SimulationExecutor<Backend = B>,
    {
        let mut returns = 0;
        let mut first = true;
        loop {
            self.charge_pass()?;
            // Processes run after this time's scheduled values are applied
            // and see the state settled at the previous time. The event
            // signals they change are edges of this time, like scheduled
            // events.
            let ran = match self.run_ready(executor, current_time, round, &mut returns) {
                // The host sees the state settled at the stop.
                Err(Halt::Stop) => {
                    round.kernels_ran = true;
                    self.settle_pass(executor, round)?;
                    return Err(Halt::Stop);
                }
                ran => ran?,
            };
            round.kernels_ran |= ran;
            if first || ran {
                self.settle_pass(executor, round)?;
                first = false;
            }
            if entry {
                // Scheduled and host values, including raw writes of the
                // host's view of the state, and what the settle derived.
                entry = false;
                if !self.process_state.waiters.is_empty() {
                    self.observe_settled(executor.backend_mut())?;
                }
            } else {
                self.observe_driven(executor.backend_mut())?;
            }
            if round.reactive {
                // The Reactive region is empty: the Re-Inactive region's
                // processes resume, and once both are empty the Re-NBA region
                // publishes the program's nonblocking assignments. Design
                // processes and domains wait for the active region set (IEEE
                // 1800-2023 4.5, 24.3.1).
                if !self.queues.reactive.is_empty() {
                    continue;
                }
                if self.promote_deferred_ready(true) {
                    continue;
                }
                if !self.process_state.re_inactive.is_empty() {
                    let inactive = std::mem::take(&mut self.process_state.re_inactive);
                    self.queues.reactive.extend(inactive);
                    continue;
                }
                if self.publish_re_nba(executor, round)? {
                    self.settle_pass(executor, round)?;
                    self.observe_driven(executor.backend_mut())?;
                    continue;
                }
                return Ok(());
            }
            if !self.queues.ready.is_empty() {
                continue;
            }
            if self.promote_deferred_ready(false) {
                continue;
            }
            if self.process_state.inactive.is_empty() {
                // A domain whose blocking results are observed commits them
                // in the active region: the processes they wake run before
                // the NBA region publishes its nonblocking results (IEEE
                // 1800-2023 4.5).
                if self.active_commit_triggered(executor.backend(), round)
                    && self.evaluate_before_inactive(executor, current_time, round)?
                {
                    self.observe_driven(executor.backend_mut())?;
                    continue;
                }
                return Ok(());
            }
            // The active region is empty: the domains it triggered evaluate
            // before the inactive region's processes resume.
            if self.evaluate_before_inactive(executor, current_time, round)? {
                // Their blocking results are updates of the active region:
                // the waits they wake and the domains their edges trigger run
                // before the inactive region (IEEE 1800-2023 4.5).
                self.observe_driven(executor.backend_mut())?;
                if !self.queues.ready.is_empty()
                    || !executor.backend().get_triggered_bits().is_empty()
                {
                    continue;
                }
            }
            let inactive = std::mem::take(&mut self.process_state.inactive);
            self.queues.ready.extend(inactive);
        }
    }
}

/// The time a wait that ends at a time ends at
/// ([`celox_design::ProcessSlots::deadline`]), if it is armed.
pub(super) fn deadline_time<B: SimBackend>(backend: &B, deadline: SignalSlot) -> Option<u64> {
    let value = backend.get(deadline);
    value
        .bit(celox_design::PROCESS_DEADLINE_ARMED_BIT as u64)
        .then(|| value.iter_u64_digits().next().unwrap_or(0))
}
