//! Fine-grain process control over dynamic activations (IEEE 1800-2023 9.7).
use super::{SimulationExecutor, SimulationState, SuspendedProcess, wait::wake_in_region};
use crate::{SignalSlot, SimulatorErrorCode, backend::SimBackend, timing::Halt};
use celox_design::{HostRequestSite, PROCESS_LEVEL_WAIT, ProcessOp, ValueKind};
use num_bigint::BigUint;
// The class of the heap objects the scheduler owns, semaphores and mailboxes.
use celox_heap::SCHEDULER_CLASS;

fn error(message: impl Into<String>) -> Halt {
    SimulatorErrorCode::Runtime {
        message: message.into(),
        signals: Vec::new(),
    }
    .into()
}

impl crate::timing::ProcessState {
    // A level predicate can run many times before any of its events fire.
    // Unregister its reads on both sides, even within one time slot. A
    // later evaluation may read a different set of event handles.
    pub(super) fn cancel_event_waits(&mut self, process: usize) {
        let control = &mut self.activations[process].control;
        for handle in control
            .events
            .drain(..)
            .chain(control.observed_events.drain(..))
        {
            if let Some(event) = self.events.get_mut(&handle) {
                event.waiters.retain(|&waiter| waiter != process);
            }
        }
    }
}

impl<B: SimBackend> SimulationState<B> {
    fn process_slot(&self, backend: &B, current: usize, target: usize, slot: SignalSlot) -> u64 {
        if current == target {
            return backend.get_as(slot);
        }
        let activation = &self.process_state.activations[target];
        if activation.private.is_empty() {
            return activation.control.random.unwrap_or(0);
        }
        let value = activation
            .private
            .value_of(slot)
            .expect("a private slot of the frame");
        value.0.to_u64_digits().first().copied().unwrap_or(0)
    }
    fn set_process_slot(
        &mut self,
        backend: &mut B,
        current: usize,
        target: usize,
        slot: SignalSlot,
        value: u64,
    ) {
        if current == target {
            backend.set(slot, value);
            return;
        }
        if self.process_state.activations[target].private.is_empty() {
            self.process_state.activations[target].control.random = Some(value);
            return;
        }
        let set = self.process_state.activations[target]
            .private
            .set_value_of(slot, &(value.into(), 0u8.into()));
        assert!(set, "a private slot of the frame");
    }
    fn wake_controlled(&mut self, process: usize) {
        if !self.process_state.activations[process].live
            || self.process_state.activations[process]
                .control
                .suspended
                .is_some()
        {
            return;
        }
        self.process_state.waiters.remove(process);
        wake_in_region(&self.model.processes, &mut self.queues, process);
    }
    // A disable ends every current execution, including those in other
    // activations that would otherwise wait indefinitely. Wake them at
    // their original continuation. Its generation check takes the exit.
    fn interrupt_block<E: SimulationExecutor<Backend = B>>(
        &mut self,
        executor: &mut E,
        now: u64,
        current: usize,
        id: u64,
    ) -> Result<(), Halt> {
        let (branches, peers): (Vec<_>, Vec<_>) = self
            .process_state
            .activations
            .iter()
            .enumerate()
            .filter(|(process, a)| {
                (*process != current || a.control.spawned_in(id))
                    && a.live
                    && a.control.watching_blocks.contains(&id)
            })
            .map(|(process, _)| process)
            .partition(|&process| {
                self.process_state.activations[process]
                    .control
                    .spawned_in(id)
            });
        // End exactly the branches started in this block. Siblings
        // spawned earlier by the same caller have independent lifetimes.
        // Descendants inherit the enclosing IDs, even after join_none.
        if !branches.is_empty() {
            if branches.contains(&current) {
                self.save_activation(executor.backend(), current);
            }
            let mut cancelled = vec![false; self.process_state.activations.len()];
            for child in branches {
                cancelled[child] = true;
            }
            let mut ended_programs = Vec::new();
            for child in self.cancel_activations(&cancelled) {
                if let Some(program) = self.model.processes[child].program
                    && !ended_programs.contains(&program)
                {
                    ended_programs.push(program);
                }
                executor.disable_process(child, now)?;
            }
            if !ended_programs.is_empty() && self.finalizing.is_none() {
                self.finish_programs_if_ended(executor, now, &ended_programs)?;
            }
        }
        if peers.is_empty() {
            return Ok(());
        }
        // Remove the old timer for every interrupted delay in a single
        // pass. Enumeration above yields process indices in sorted order.
        self.process_wakeups
            .retain(|&std::cmp::Reverse((_, process))| peers.binary_search(&process).is_err());
        self.cancel_semaphore_waits(&peers);
        for process in peers {
            self.process_state.cancel_event_waits(process);
            self.process_state.activations[process].join = None;
            let control = &mut self.process_state.activations[process].control;
            let call = control.end_watch(Some(id));
            control.observes.clear();
            control.ordered_result = None;
            control.awaiting = None;
            control.named_match = false;
            self.cancel_mailbox_wait(process);
            if let Some(call) = call {
                executor.unwind_host_calls(process, call.host_call, now)?;
                self.abandon_block_call(process, &call)?;
            }
            if let Some(held) = &mut self.process_state.activations[process].control.suspended {
                held.wait_word = None;
                held.wake_time = None;
                held.runnable = true;
                continue;
            }
            self.process_state.inactive.remove(&process);
            self.process_state.re_inactive.remove(&process);
            self.process_state.deferred_ready.remove(&process);
            self.sampled_waiters.remove(&process);
            self.wake_controlled(process);
        }
        Ok(())
    }
    pub(super) fn process_changed(&mut self, target: usize) {
        // Only self() can expose an identity to status predicates or await().
        // Ordinary fork workloads need no process-observer scan.
        if !self
            .process_state
            .activations
            .get(target)
            .is_some_and(|a| a.control.exposed)
        {
            return;
        }
        let completed = self
            .process_state
            .activations
            .get(target)
            .is_some_and(|a| !a.live);
        let mut wake = Vec::new();
        for (id, activation) in self.process_state.activations.iter_mut().enumerate() {
            if !activation.live || id == target {
                continue;
            }
            if completed && activation.control.awaiting == Some(target) {
                activation.control.awaiting = None;
                wake.push(id);
            }
            if activation.control.level_wait && activation.control.observes.contains(&target) {
                wake.push(id);
            }
        }
        for id in wake {
            self.wake_controlled(id);
        }
    }
    fn detach_process(
        &mut self,
        current: usize,
        target: usize,
        now: u64,
        backend: &B,
    ) -> SuspendedProcess {
        let state = &self.process_state;
        let runnable = target == current
            || (self.queues.ready.contains(&target) || state.deferred_ready.contains(&target))
            || self.queues.reactive.contains(&target);
        let wake_time = self
            .process_wakeups
            .iter()
            .find_map(|std::cmp::Reverse((time, id))| (*id == target).then_some(*time))
            .or_else(|| {
                (state.inactive.contains(&target) || state.re_inactive.contains(&target))
                    .then_some(now)
            });
        let wait_word = state.waiters.get(target).map(|_| {
            self.process_slot(backend, current, target, self.model.processes[target].delay)
        });
        self.queues.ready.remove(&target);
        self.process_state.deferred_ready.remove(&target);
        self.queues.reactive.remove(&target);
        self.process_state.inactive.remove(&target);
        self.process_state.re_inactive.remove(&target);
        self.sampled_waiters.remove(&target);
        self.process_state.waiters.remove(target);
        self.process_wakeups
            .retain(|std::cmp::Reverse((_, id))| *id != target);
        SuspendedProcess {
            runnable,
            wake_time,
            wait_word,
        }
    }
    pub(super) fn process_request<E: SimulationExecutor<Backend = B>>(
        &mut self,
        executor: &mut E,
        now: u64,
        current: usize,
        request: &HostRequestSite<SignalSlot>,
    ) -> Result<bool, Halt> {
        let op = ProcessOp::from_code(request.operation & 0xff)
            .ok_or(SimulatorErrorCode::InternalError)?;
        if matches!(
            op,
            ProcessOp::Trigger
                | ProcessOp::NamedWaitMatched
                | ProcessOp::TriggerOnEvent
                | ProcessOp::TriggerNonblocking
                | ProcessOp::WaitOrder
                | ProcessOp::WaitOrderSucceeded
                | ProcessOp::WaitEvent
                | ProcessOp::Triggered
                | ProcessOp::WaitTriggered
        ) {
            return self.event_request(executor, now, current, op, request);
        }
        if matches!(
            op,
            ProcessOp::SemaphoreNew
                | ProcessOp::SemaphorePut
                | ProcessOp::SemaphoreGet
                | ProcessOp::SemaphoreTryGet
        ) {
            return self.semaphore_request(executor, current, op, request);
        }
        if matches!(
            op,
            ProcessOp::MailboxNew
                | ProcessOp::MailboxNum
                | ProcessOp::MailboxPut
                | ProcessOp::MailboxTryPut
                | ProcessOp::MailboxGet
                | ProcessOp::MailboxTryGet
                | ProcessOp::MailboxPeek
                | ProcessOp::MailboxTryPeek
        ) {
            return self.mailbox_request(executor, current, op, request);
        }
        if matches!(op, ProcessOp::WatchBlock | ProcessOp::DisableBlock) {
            // Keep a stable key across backend switches and state files.
            // A zero operand marks a call boundary, never a declaration.
            let kernel = self.activation_kernel(current);
            let key = |slot: SignalSlot| -> Result<u64, Halt> {
                let &(owner, declaration) = self
                    .model
                    .block_owners
                    .get(&(kernel, slot))
                    .ok_or(SimulatorErrorCode::InternalError)?;
                let id = declaration.unwrap_or_else(|| executor.backend().get_as::<u64>(slot));
                Ok(if id == 0 {
                    0
                } else {
                    fxhash::hash64(&(owner.0 as u64, id)) | 1 << 63
                })
            };
            if request.results.len() != 1
                || (op == ProcessOp::DisableBlock && request.args.len() != 1)
            {
                return Err(SimulatorErrorCode::InternalError.into());
            }
            if op == ProcessOp::WatchBlock {
                let activation = &mut self.process_state.activations[current];
                if request.args.is_empty() {
                    activation.control.end_watch(None);
                } else {
                    let mut args = request.args.as_slice();
                    let blocks = &mut activation.control.watching_blocks;
                    if key(args[0].id)? == 0 {
                        args = &args[1..];
                        if args.is_empty() {
                            return Err(SimulatorErrorCode::InternalError.into());
                        }
                        let slots = &self.model.processes[current];
                        let resume = executor.backend().get_as::<u64>(slots.resume);
                        let top = slots
                            .call_top
                            .map_or(0, |slot| executor.backend().get_as::<u32>(slot) as usize);
                        let unit = if top == 0 {
                            None
                        } else {
                            Some(
                                executor
                                    .unit_continuation(activation.kernel, resume, top)
                                    .ok_or(SimulatorErrorCode::InternalError)?,
                            )
                        };
                        activation.control.block_calls.push(super::BlockCall {
                            outer: blocks.len(),
                            resume,
                            depth: activation.calls.len(),
                            top,
                            unit,
                            host_call: executor.current_host_call(current),
                        });
                    }
                    if !blocks.is_empty() {
                        blocks.push(0);
                    }
                    for arg in args {
                        let id = key(arg.id)?;
                        if id == 0 {
                            return Err(SimulatorErrorCode::InternalError.into());
                        }
                        blocks.push(id);
                    }
                }
            } else {
                let counter = request.args[0].id;
                let id = key(counter)?;
                // A recursive task or C callback can disable an enclosing
                // call in its own process. Its local exit instruction
                // won't execute after we abandon the issuing frame.
                let interrupted = self.process_state.activations[current]
                    .control
                    .watching_blocks
                    .contains(&id)
                    && self.model.block_owners[&(kernel, counter)].1.is_some();
                if interrupted {
                    let epoch = executor.backend().get_as::<u64>(counter);
                    executor.backend_mut().set(counter, epoch.wrapping_add(1));
                }
                self.interrupt_block(executor, now, current, id)?;
                if interrupted && self.process_state.activations[current].live {
                    // Restore the enclosing caller before the run loop
                    // saves the active frame or runs another statement.
                    self.save_activation(executor.backend(), current);
                    self.save_call_stack(executor.backend_mut(), current);
                    let call = self.process_state.activations[current]
                        .control
                        .end_watch(Some(id))
                        .ok_or(SimulatorErrorCode::InternalError)?;
                    executor.unwind_host_calls(current, call.host_call, now)?;
                    self.abandon_block_call(current, &call)?;
                    self.restore_activation(executor.backend_mut(), current);
                    self.restore_call_stack(executor.backend_mut(), current);
                    if let Some(slot) = self.model.processes[current].call_top {
                        executor.backend_mut().set(slot, call.top as u32);
                    }
                }
                return Ok(self.process_state.activations[current].live);
            }
            return Ok(true);
        }
        // A kill of any ancestor would cancel the issuer along with
        // its siblings. Let a multi-site disable defer that entire branch
        // until it has visited all other sites. A disarmed site can pass
        // a null handle here.
        if op == ProcessOp::SelfHandleInternal
            && let [arg] = request.args.as_slice()
        {
            let [result] = request.results.as_slice() else {
                return Err(SimulatorErrorCode::InternalError.into());
            };
            let handle = executor.backend().get_as::<u32>(arg.id);
            let activations = &self.process_state.activations;
            let enclosing = std::iter::successors(Some(current), |&id| activations[id].parent)
                .any(|id| activations[id].control.handle == Some(handle));
            executor
                .backend_mut()
                .set(result.id, if enclosing { handle } else { celox_heap::NULL });
            return Ok(true);
        }
        let count = match op {
            ProcessOp::SelfHandle | ProcessOp::SelfHandleInternal | ProcessOp::Observe => 0,
            ProcessOp::Srandom | ProcessOp::SetRandstate => 2,
            _ => 1,
        };
        if request.args.len() != count || request.results.len() != 1 {
            return Err(SimulatorErrorCode::InternalError.into());
        }
        if op == ProcessOp::Observe {
            // A tagged Observe starts a predicate. Keep the observation
            // scope on the activation across calls, including recursive
            // units shared with code outside a wait. An untagged Observe
            // ends the scope once the condition holds.
            let predicates = &mut self.process_state.waiters.level_predicates;
            if request.operation & 0x100 != 0 {
                predicates.entry(current).or_default().clear();
            } else {
                predicates.remove(&current);
            }
            self.process_state.activations[current]
                .control
                .observes
                .clear();
            self.process_state.cancel_event_waits(current);
            return Ok(true);
        }
        let final_identity = self.finalizing.and_then(|_| self.final_process_identity());
        let target = if matches!(op, ProcessOp::SelfHandle | ProcessOp::SelfHandleInternal) {
            final_identity.unwrap_or(current)
        } else {
            let handle: u32 = executor.backend().get_as(request.args[0].id);
            if handle == celox_heap::NULL {
                return Err(error("method called on a null process handle"));
            }
            *self
                .process_state
                .process_handles
                .get(&handle)
                .ok_or_else(|| error(format!("invalid process handle {handle}")))?
        };
        if matches!(
            op,
            ProcessOp::Kill | ProcessOp::Await | ProcessOp::Suspend | ProcessOp::Resume
        ) && self.model.processes[target].kind != celox_design::ProcessKind::Regular
        {
            return Err(error(
                "process control requires an initial, always, or fork process",
            ));
        }
        let mut value = 0u32;
        match op {
            ProcessOp::SelfHandle | ProcessOp::SelfHandleInternal => {
                value = self.process_handle(executor.backend_mut().heap_mut(), target);
                if op == ProcessOp::SelfHandleInternal {
                    self.process_state.activations[target].control.internal = true;
                }
            }
            ProcessOp::Status => {
                let activation = &self.process_state.activations[target];
                value = if activation.control.killed {
                    4
                } else if !activation.live {
                    0
                } else if activation.control.suspended.is_some() {
                    3
                } else if target == current
                    || Some(target) == final_identity
                    || (self.queues.ready.contains(&target)
                        || self.process_state.deferred_ready.contains(&target))
                    || self.queues.reactive.contains(&target)
                {
                    1
                } else {
                    2
                };
                if self
                    .process_state
                    .waiters
                    .level_predicates
                    .contains_key(&current)
                    && !self.process_state.activations[current]
                        .control
                        .observes
                        .contains(&target)
                {
                    self.process_state.activations[current]
                        .control
                        .observes
                        .push(target);
                }
            }
            ProcessOp::Kill => {
                // Killing an ancestor retires the caller too. Capture the live
                // backend frame before descendant cancellation can release it.
                self.save_activation(executor.backend(), current);
                let mut ended_programs = Vec::new();
                if self.process_state.activations[target].live
                    && let Some(program) = self.model.processes[target].program
                {
                    ended_programs.push(program);
                }
                for id in self.disable_children(target) {
                    if let Some(program) = self.model.processes[id].program
                        && !ended_programs.contains(&program)
                    {
                        ended_programs.push(program);
                    }
                    executor.disable_process(id, now)?;
                }
                if self.process_state.activations[target].live {
                    self.detach_process(current, target, now, executor.backend());
                    self.process_state.activations[target].control.killed = true;
                    self.process_state.activations[target].control.suspended = None;
                    self.process_state.activations[target].control.awaiting = None;
                    self.end_activation(target);
                    executor.disable_process(target, now)?;
                    self.process_changed(target);
                    // The current frame is saved and retired by run_process.
                    // A cancelled external target will never run again.
                    if target != current {
                        self.retire_activation(target);
                    }
                }
                if !ended_programs.is_empty() && self.finalizing.is_none() {
                    self.finish_programs_if_ended(executor, now, &ended_programs)?;
                }
            }
            ProcessOp::Await => {
                if target == current {
                    return Err(error("a process cannot await itself"));
                }
                if self.process_state.activations[target].live {
                    self.process_state.activations[current].control.awaiting = Some(target);
                    return Ok(false);
                }
            }
            ProcessOp::Suspend => {
                if target == current && request.operation & 0x200 != 0 {
                    return Err(error("a function cannot suspend its current process"));
                }
                if self.process_state.activations[target].live
                    && self.process_state.activations[target]
                        .control
                        .suspended
                        .is_none()
                {
                    let saved = self.detach_process(current, target, now, executor.backend());
                    self.process_state.activations[target].control.suspended = Some(saved);
                    self.process_changed(target);
                }
            }
            ProcessOp::Resume => {
                if self.process_state.activations[target].live
                    && let Some(saved) = self.process_state.activations[target]
                        .control
                        .suspended
                        .take()
                {
                    if let Some(time) = saved.wake_time {
                        if time <= now {
                            self.wake_controlled(target);
                        } else {
                            self.process_wakeups.push(std::cmp::Reverse((time, target)));
                        }
                    } else if let Some(word) = saved.wait_word {
                        if word & PROCESS_LEVEL_WAIT != 0 {
                            self.wake_controlled(target);
                        } else {
                            self.save_activation(executor.backend(), current);
                            self.restore_activation(executor.backend_mut(), target);
                            let result =
                                self.rearm_waiter(executor.backend_mut(), target, word as usize);
                            self.restore_activation(executor.backend_mut(), current);
                            result?;
                        }
                    } else if saved.runnable
                        || (self.process_state.activations[target].join.is_none()
                            && self.process_state.activations[target]
                                .control
                                .awaiting
                                .is_none()
                            && self.process_state.activations[target]
                                .control
                                .events
                                .is_empty()
                            && self.process_state.activations[target]
                                .control
                                .semaphore
                                .is_none()
                            && (self.process_state.activations[target]
                                .control
                                .mailbox
                                .is_none()
                                || self.mailbox_served(target)))
                    {
                        self.wake_controlled(target);
                    }
                    self.process_changed(target);
                }
            }
            ProcessOp::Srandom | ProcessOp::GetRandstate | ProcessOp::SetRandstate => {
                // All final kernels execute on the same process RNG. Their
                // active frame is synchronized at each terminal continuation.
                let target = if Some(target) == final_identity {
                    current
                } else {
                    target
                };
                let frame = self.model.processes[target]
                    .frame
                    .as_ref()
                    .ok_or(SimulatorErrorCode::InternalError)?;
                let slot = frame.random;
                let mut state = self.process_slot(executor.backend(), current, target, slot);
                if state == 0 {
                    state = u64::from(frame.seed) | (1 << 32);
                }
                match op {
                    ProcessOp::Srandom => {
                        let seed: u32 = executor.backend().get_as(request.args[1].id);
                        self.set_process_slot(
                            executor.backend_mut(),
                            current,
                            target,
                            slot,
                            u64::from(seed) | (1 << 32),
                        );
                    }
                    ProcessOp::GetRandstate => {
                        value = executor
                            .backend_mut()
                            .heap_mut()
                            .intern(format!("celox-process-rng:{state:09x}").as_bytes());
                    }
                    ProcessOp::SetRandstate => {
                        let handle: u32 = executor.backend().get_as(request.args[1].id);
                        let bytes = executor.backend().heap().string(handle);
                        let state = std::str::from_utf8(bytes)
                            .ok()
                            .and_then(|s| s.strip_prefix("celox-process-rng:"))
                            .and_then(|s| u64::from_str_radix(s, 16).ok())
                            .filter(|&n| n <= 0x1ffffffff && n & (1 << 32) != 0)
                            .ok_or_else(|| error("invalid process random state"))?;
                        self.set_process_slot(executor.backend_mut(), current, target, slot, state);
                    }
                    _ => unreachable!(),
                }
            }
            ProcessOp::WatchBlock
            | ProcessOp::DisableBlock
            | ProcessOp::Observe
            | ProcessOp::Trigger
            | ProcessOp::NamedWaitMatched
            | ProcessOp::TriggerOnEvent
            | ProcessOp::TriggerNonblocking
            | ProcessOp::WaitOrder
            | ProcessOp::WaitOrderSucceeded
            | ProcessOp::WaitEvent
            | ProcessOp::Triggered
            | ProcessOp::WaitTriggered
            | ProcessOp::SemaphoreNew
            | ProcessOp::SemaphorePut
            | ProcessOp::SemaphoreGet
            | ProcessOp::SemaphoreTryGet
            | ProcessOp::MailboxNew
            | ProcessOp::MailboxNum
            | ProcessOp::MailboxPut
            | ProcessOp::MailboxTryPut
            | ProcessOp::MailboxGet
            | ProcessOp::MailboxTryGet
            | ProcessOp::MailboxPeek
            | ProcessOp::MailboxTryPeek => unreachable!(),
        }
        if let Some(result) = request.results.first() {
            executor.backend_mut().set(result.id, value);
        }
        Ok(self.process_state.activations[current].live
            && self.process_state.activations[current]
                .control
                .suspended
                .is_none())
    }

    /// Operations on named events (IEEE 1800-2023 15.5). A handle of 0 is
    /// `null`: triggering it has no effect and it is never triggered, and a
    /// process waiting only for it blocks forever (15.5.5.2).
    fn event_request<E: SimulationExecutor<Backend = B>>(
        &mut self,
        executor: &mut E,
        now: u64,
        current: usize,
        op: ProcessOp,
        request: &HostRequestSite<SignalSlot>,
    ) -> Result<bool, Halt> {
        let valid = match op {
            ProcessOp::WaitEvent | ProcessOp::WaitOrder => !request.args.is_empty(),
            ProcessOp::WaitOrderSucceeded => request.args.is_empty(),
            ProcessOp::NamedWaitMatched => request.args.len() <= 1,
            ProcessOp::TriggerNonblocking => matches!(request.args.len(), 1 | 2),
            ProcessOp::TriggerOnEvent => request.args.len() >= 3,
            _ => request.args.len() == 1,
        };
        if !valid || request.results.len() != 1 {
            return Err(SimulatorErrorCode::InternalError.into());
        }
        let event_args = if op == ProcessOp::TriggerNonblocking {
            &request.args[..1]
        } else if op == ProcessOp::TriggerOnEvent {
            &request.args[1..]
        } else {
            &request.args[..]
        };
        let mut handles: Vec<u32> = event_args
            .iter()
            .map(|arg| executor.backend().get_as(arg.id))
            .collect();
        self.expire_events(now);
        let triggered = |state: &crate::timing::ProcessState, handle: u32| {
            handle != 0
                && state
                    .events
                    .get(&handle)
                    .is_some_and(|event| event.triggered == Some(now))
        };
        let mut value = 0u32;
        let blocked = match op {
            ProcessOp::Trigger => {
                self.trigger_event(executor.backend_mut(), handles[0], now)?;
                false
            }
            ProcessOp::TriggerNonblocking => {
                if handles[0] != 0 {
                    let delay = request
                        .args
                        .get(1)
                        .map_or(0u64, |arg| executor.backend().get_as(arg.id));
                    let due = if delay == 0 {
                        None
                    } else {
                        Some(now.checked_add(delay).ok_or_else(|| {
                            error("nonblocking event delay overflows simulation time")
                        })?)
                    };
                    self.queue_nba_event(executor.backend_mut(), handles[0], due)?;
                }
                false
            }
            ProcessOp::TriggerOnEvent => {
                let target = handles[0];
                let count = &request.args[0];
                let (remaining, mask) = executor.backend().get_four_state(count.id);
                let immediate = remaining.bits() == 0
                    || mask.bits() != 0
                    || (count.signed && remaining.bit((count.width - 1) as u64));
                if target != 0 && immediate {
                    self.queue_nba_event(executor.backend_mut(), target, None)?;
                } else if target != 0 {
                    let mut sources = handles.split_off(1);
                    sources.retain(|&source| source != 0);
                    sources.sort_unstable();
                    sources.dedup();
                    if !sources.is_empty() {
                        let state = &mut self.process_state;
                        let id = state.next_trigger_id;
                        state.next_trigger_id = id
                            .checked_add(1)
                            .ok_or_else(|| error("event trigger count overflow"))?;
                        for &source in &sources {
                            state
                                .events
                                .entry(source)
                                .or_default()
                                .nba_triggers
                                .insert(id);
                        }
                        state.armed_triggers.insert(
                            id,
                            crate::timing::ArmedEventTrigger {
                                target,
                                sources,
                                remaining,
                            },
                        );
                    }
                }
                false
            }
            ProcessOp::Triggered => {
                value = u32::from(triggered(&self.process_state, handles[0]));
                // A level-wait predicate checks it again at the next trigger.
                let control = &mut self.process_state.activations[current].control;
                if self
                    .process_state
                    .waiters
                    .level_predicates
                    .contains_key(&current)
                    && handles[0] != 0
                    && !control.observed_events.contains(&handles[0])
                {
                    control.observed_events.push(handles[0]);
                    self.process_state
                        .events
                        .entry(handles[0])
                        .or_default()
                        .waiters
                        .push(current);
                }
                false
            }
            ProcessOp::WaitTriggered if triggered(&self.process_state, handles[0]) => false,
            ProcessOp::NamedWaitMatched => {
                value = u32::from(if let Some(&term) = handles.first() {
                    self.process_state
                        .waiters
                        .named_term_matched(current, term as usize)
                } else {
                    std::mem::take(&mut self.process_state.activations[current].control.named_match)
                });
                false
            }
            ProcessOp::WaitOrderSucceeded => {
                value = u32::from(
                    self.process_state.activations[current]
                        .control
                        .ordered_result
                        .take()
                        .ok_or(SimulatorErrorCode::InternalError)?,
                );
                false
            }
            ProcessOp::WaitEvent | ProcessOp::WaitTriggered | ProcessOp::WaitOrder => {
                if op == ProcessOp::WaitOrder {
                    // Only the first event can consume a persistent trigger.
                    handles.reverse();
                    if triggered(&self.process_state, *handles.last().unwrap()) {
                        handles.pop();
                    }
                    self.process_state.activations[current]
                        .control
                        .ordered_result = Some(handles.is_empty());
                }
                for &handle in handles.iter().filter(|&&h| h != 0) {
                    let waiters = &mut self.process_state.events.entry(handle).or_default().waiters;
                    if !waiters.contains(&current) {
                        waiters.push(current);
                    }
                }
                // Null handles are never triggered. In an ordered wait a null
                // still occupies its position in the remaining sequence.
                let blocked = !handles.is_empty();
                self.process_state.activations[current].control.events = handles;
                value = u32::from(blocked);
                blocked
            }
            _ => unreachable!(),
        };
        if let Some(result) = request.results.first() {
            executor.backend_mut().set(result.id, value);
        }
        Ok(!blocked
            && self.process_state.activations[current].live
            && self.process_state.activations[current]
                .control
                .suspended
                .is_none())
    }

    /// Forget the events that were last triggered before time `now` and that
    /// no process waits for: their state is as if they were never used. Each
    /// time this runs at a later time it scans the events once.
    fn expire_events(&mut self, now: u64) {
        let state = &mut self.process_state;
        if state.event_time >= now {
            return;
        }
        state.event_time = now;
        let activations = &state.activations;
        state.events.retain(|&handle, event| {
            event.waiters.retain(|&process| {
                activations.get(process).is_some_and(|activation| {
                    activation.live
                        && (activation.control.events.contains(&handle)
                            || (activation.control.level_wait
                                && activation.control.observed_events.contains(&handle)))
                })
            });
            !event.waiters.is_empty()
                || !event.nba_triggers.is_empty()
                || event.triggered == Some(now)
        });
    }

    /// Trigger named event `handle` at time `now`: unblock the processes
    /// waiting for it (IEEE 1800-2023 15.5.1).
    pub(super) fn trigger_event(
        &mut self,
        backend: &mut B,
        handle: u32,
        now: u64,
    ) -> Result<(), Halt> {
        if handle == 0 {
            return Ok(());
        }
        self.observe_named_event(backend, handle)?;
        self.expire_events(now);
        let event = self.process_state.events.entry(handle).or_default();
        event.triggered = Some(now);
        let waiters = std::mem::take(&mut event.waiters);
        for id in std::mem::take(&mut event.nba_triggers) {
            let state = &mut self.process_state;
            let trigger = state
                .armed_triggers
                .get_mut(&id)
                .expect("registered event trigger");
            trigger.remaining -= 1u8;
            if trigger.remaining.bits() != 0 {
                state
                    .events
                    .get_mut(&handle)
                    .unwrap()
                    .nba_triggers
                    .insert(id);
                continue;
            }
            let trigger = state.armed_triggers.remove(&id).unwrap();
            for source in trigger.sources {
                if source != handle
                    && let Some(other) = state.events.get_mut(&source)
                {
                    other.nba_triggers.remove(&id);
                }
            }
            self.queue_nba_event(backend, trigger.target, None)?;
        }
        let mut still_waiting = Vec::new();
        for process in waiters {
            let Some(activation) = self.process_state.activations.get_mut(process) else {
                continue;
            };
            if !activation.live {
                continue;
            }
            // A suspended process misses the trigger: once resumed, it still
            // waits for a later one, as for a signal event (9.7).
            let blocked = activation.control.events.contains(&handle);
            let observed = activation.control.level_wait
                && activation.control.observed_events.contains(&handle);
            if (blocked || observed) && activation.control.suspended.is_some() {
                still_waiting.push(process);
                continue;
            }
            if !blocked && !observed {
                continue;
            }
            if blocked && let Some(passed) = &mut activation.control.ordered_result {
                let remaining = &mut activation.control.events;
                if remaining.last() == Some(&handle) {
                    remaining.pop();
                    if !remaining.is_empty() {
                        if remaining.contains(&handle) {
                            still_waiting.push(process);
                        }
                        continue;
                    }
                    *passed = true;
                }
            }
            // A predicate will register its current dependencies on retry.
            self.process_state.cancel_event_waits(process);
            self.wake_controlled(process);
        }
        if !still_waiting.is_empty()
            && let Some(event) = self.process_state.events.get_mut(&handle)
        {
            event.waiters.extend(still_waiting);
        }
        Ok(())
    }

    /// Operations on semaphores (IEEE 1800-2023 15.3).
    fn semaphore_request<E: SimulationExecutor<Backend = B>>(
        &mut self,
        executor: &mut E,
        current: usize,
        op: ProcessOp,
        request: &HostRequestSite<SignalSlot>,
    ) -> Result<bool, Halt> {
        let count = if op == ProcessOp::SemaphoreNew { 1 } else { 2 };
        if request.args.len() != count || request.results.len() != 1 {
            return Err(SimulatorErrorCode::InternalError.into());
        }
        let args: Vec<u32> = request
            .args
            .iter()
            .map(|arg| executor.backend().get_as(arg.id))
            .collect();
        let arg = |index: usize| args[index];
        let mut value = 0u32;
        let mut blocked = false;
        if op == ProcessOp::SemaphoreNew {
            let heap = executor.backend_mut().heap_mut();
            self.forget_collected_semaphores(heap);
            value = heap.new_object(SCHEDULER_CLASS, 0);
            let keys = i64::from(arg(0) as i32);
            self.process_state.semaphores.insert(
                value,
                crate::timing::Semaphore {
                    keys,
                    queue: Default::default(),
                },
            );
        } else {
            let handle = arg(0);
            let keys = arg(1) as i32;
            if keys < 0 {
                return Err(error(format!(
                    "semaphore {} with a negative key count",
                    match op {
                        ProcessOp::SemaphorePut => "put",
                        ProcessOp::SemaphoreGet => "get",
                        _ => "try_get",
                    }
                )));
            }
            let keys = keys as u32;
            if !self.process_state.semaphores.contains_key(&handle) {
                return Err(error(if handle == 0 {
                    "method called on a null semaphore handle"
                } else {
                    "invalid semaphore handle"
                }));
            }
            match op {
                ProcessOp::SemaphorePut => {
                    self.process_state.semaphores.get_mut(&handle).unwrap().keys += i64::from(keys);
                    self.serve_semaphore(handle);
                }
                ProcessOp::SemaphoreTryGet => {
                    let semaphore = self.process_state.semaphores.get_mut(&handle).unwrap();
                    if semaphore.keys >= i64::from(keys) {
                        semaphore.keys -= i64::from(keys);
                        value = 1;
                    }
                }
                ProcessOp::SemaphoreGet => {
                    // IEEE 1800-2023 15.3.3: the semaphore waiting queue is
                    // strict FIFO. Take available keys immediately only when
                    // no live waiter is ahead in the queue; otherwise queue
                    // behind existing waiters.
                    let state = &mut self.process_state;
                    let activations = &state.activations;
                    let semaphore = state.semaphores.get_mut(&handle).unwrap();
                    semaphore.queue.retain(|&(process, _)| {
                        process != current
                            && activations.get(process).is_some_and(|activation| {
                                activation.live && activation.control.semaphore == Some(handle)
                            })
                    });
                    if semaphore.queue.is_empty() && semaphore.keys >= i64::from(keys) {
                        semaphore.keys -= i64::from(keys);
                    } else {
                        semaphore.queue.push_back((current, keys));
                        state.activations[current].control.semaphore = Some(handle);
                        blocked = true;
                    }
                }
                _ => unreachable!(),
            }
        }
        if let Some(result) = request.results.first() {
            executor.backend_mut().set(result.id, value);
        }
        Ok(!blocked
            && self.process_state.activations[current].live
            && self.process_state.activations[current]
                .control
                .suspended
                .is_none())
    }

    /// The handle that names activation `target` (IEEE 1800-2023 9.7): the
    /// heap object made for it the first time, while the heap keeps it, so
    /// that two handles of a process are equal. The collector keeps it while
    /// a handle is anywhere: the activation is free for reuse once it ended
    /// and the heap collected its handle (see
    /// [`Self::forget_collected_process_handles`]).
    fn process_handle(&mut self, heap: &mut celox_heap::Heap, target: usize) -> u32 {
        let control = &self.process_state.activations[target].control;
        if let Some(handle) = control.handle
            && heap.contains_object(handle)
        {
            return handle;
        }
        self.forget_collected_process_handles(heap);
        let handle = heap.new_object(SCHEDULER_CLASS, 0);
        let state = &mut self.process_state;
        let control = &mut state.activations[target].control;
        if let Some(previous) = control.handle.replace(handle) {
            state.process_handles.remove(&previous);
        }
        control.exposed = true;
        state.process_handles.insert(handle, target);
        handle
    }

    /// Forget the process handles the heap collected, once after each
    /// collection: no handle names their activations any more, and each
    /// that ended may be reused. One that another process awaits or
    /// observes the status of keeps its handle (the waiter holds a copy of
    /// it).
    fn forget_collected_process_handles(&mut self, heap: &celox_heap::Heap) {
        let state = &mut self.process_state;
        if state.process_handle_collection == heap.collections() {
            return;
        }
        state.process_handle_collection = heap.collections();
        let watched: fxhash::FxHashSet<usize> = state
            .activations
            .iter()
            .filter(|activation| activation.live)
            .flat_map(|activation| {
                activation
                    .control
                    .awaiting
                    .iter()
                    .chain(&activation.control.observes)
                    .copied()
            })
            .collect();
        let mut released = Vec::new();
        state.process_handles.retain(|&handle, &mut id| {
            let live = heap.contains_object(handle) || watched.contains(&id);
            if !live {
                released.push(id);
            }
            live
        });
        for id in released {
            let control = &mut self.process_state.activations[id].control;
            control.exposed = false;
            control.handle = None;
            // No handle names it any more, and the compiler variable
            // that held a compiler-owned one was cleared with it, so a
            // killed internal activation is reusable from here: the
            // exclusion in `activation_reusable` guards only the window
            // before this invalidation.
            control.internal = false;
            self.offer_ended_activation(id);
        }
    }

    /// Forget the semaphores the heap collected that no process waits for,
    /// once there are twice as many as the last time this looked.
    fn forget_collected_semaphores(&mut self, heap: &celox_heap::Heap) {
        let state = &mut self.process_state;
        if state.semaphores.len() < state.semaphore_limit {
            return;
        }
        state.semaphores.retain(|&handle, semaphore| {
            heap.contains_object(handle) || !semaphore.queue.is_empty()
        });
        state.semaphore_limit = (2 * state.semaphores.len()).max(64);
    }

    /// Forget the mailboxes the heap collected that no process waits for,
    /// once there are twice as many as the last time this looked.
    fn forget_collected_mailboxes(&mut self, heap: &celox_heap::Heap) {
        let state = &mut self.process_state;
        if state.mailboxes.len() < state.mailbox_limit {
            return;
        }
        state
            .mailboxes
            .retain(|&handle, mailbox| heap.contains_object(handle) || !mailbox.is_idle());
        state.mailbox_limit = (2 * state.mailboxes.len()).max(64);
    }

    /// Stop process `process`, which ended while it waited for a mailbox,
    /// from waiting: its turn passes to the next process.
    pub(super) fn cancel_mailbox_wait(&mut self, process: usize) {
        self.process_state.waiters.level_predicates.remove(&process);
        let Some(handle) = self.process_state.activations[process]
            .control
            .mailbox
            .take()
        else {
            return;
        };
        if let Some(mailbox) = self.process_state.mailboxes.get_mut(&handle) {
            mailbox.forget(process);
        }
    }

    pub(super) fn cancel_semaphore_wait(&mut self, process: usize) {
        self.cancel_semaphore_waits(&[process]);
    }

    /// Withdraw all interrupted requests before serving any remaining
    /// waiter. Otherwise removing a large request at the head of a queue
    /// could grant a key to a smaller request cancelled by the same disable.
    fn cancel_semaphore_waits(&mut self, processes: &[usize]) {
        let mut affected = std::collections::BTreeSet::new();
        for &process in processes {
            let control = &mut self.process_state.activations[process].control;
            if let Some(handle) = control.semaphore.take() {
                affected.insert(handle);
            }
        }
        for handle in affected {
            let state = &mut self.process_state;
            if let Some(semaphore) = state.semaphores.get_mut(&handle) {
                semaphore.queue.retain(|&(waiter, _)| {
                    state.activations.get(waiter).is_some_and(|activation| {
                        activation.live && activation.control.semaphore == Some(handle)
                    })
                });
                self.serve_semaphore(handle);
            }
        }
    }

    /// Give the keys of semaphore `handle` to its waiting processes in
    /// arrival order, while the first one's request can be met (15.3.2,
    /// 15.3.3).
    fn serve_semaphore(&mut self, handle: u32) {
        loop {
            let Some(&(process, keys)) = self.process_state.semaphores[&handle].queue.front()
            else {
                return;
            };
            let waiting = self
                .process_state
                .activations
                .get(process)
                .is_some_and(|activation| {
                    activation.live && activation.control.semaphore == Some(handle)
                });
            let semaphore = self.process_state.semaphores.get_mut(&handle).unwrap();
            if waiting {
                if semaphore.keys < i64::from(keys) {
                    return;
                }
                semaphore.keys -= i64::from(keys);
            }
            semaphore.queue.pop_front();
            if waiting {
                self.process_state.activations[process].control.semaphore = None;
                self.wake_controlled(process);
            }
        }
    }

    /// Operations on mailboxes (IEEE 1800-2023 15.4). A mailbox is a heap
    /// object whose handle fields hold its queue of messages and the
    /// messages it handed over or holds back (see [`MailboxQueue`]). A
    /// blocking operation that cannot complete returns 0 and parks the
    /// process; the operation that serves it does its work and wakes it, and
    /// its call again collects the result.
    fn mailbox_request<E: SimulationExecutor<Backend = B>>(
        &mut self,
        executor: &mut E,
        current: usize,
        op: ProcessOp,
        request: &HostRequestSite<SignalSlot>,
    ) -> Result<bool, Halt> {
        let (count, results) = match op {
            ProcessOp::MailboxNew | ProcessOp::MailboxPut | ProcessOp::MailboxTryPut => (2, 1),
            ProcessOp::MailboxNum => (1, 1),
            _ => (1, 2),
        };
        if request.args.len() != count || request.results.len() != results {
            return Err(SimulatorErrorCode::InternalError.into());
        }
        let backend = executor.backend();
        let handle: u32 = backend.get_as(request.args[0].id);
        if op == ProcessOp::MailboxNew {
            let bound = handle as i32;
            if bound < 0 {
                return Err(error("mailbox with a negative bound"));
            }
            let layout: u64 = backend.get_as(request.args[1].id);
            let heap = executor.backend_mut().heap_mut();
            self.forget_collected_mailboxes(heap);
            let mailbox = heap.new_object(SCHEDULER_CLASS, 3 * celox_heap::HANDLE_BYTES);
            for queue in [
                MailboxQueue::Messages,
                MailboxQueue::Handed,
                MailboxQueue::Held,
            ] {
                heap.declare_handle(
                    mailbox,
                    queue.offset() as u32,
                    celox_heap::HandleKind::Object,
                );
            }
            self.process_state.mailboxes.insert(
                mailbox,
                crate::timing::Mailbox {
                    bound: bound as u32,
                    layout,
                    ..Default::default()
                },
            );
            executor.backend_mut().set(request.results[0].id, mailbox);
            return Ok(true);
        }
        let Some(mailbox) = self.process_state.mailboxes.get_mut(&handle) else {
            return Err(error(if handle == 0 {
                "method called on a null mailbox handle"
            } else {
                "invalid mailbox handle"
            }));
        };
        let (bound, layout) = (mailbox.bound, mailbox.layout);
        let sent = matches!(op, ProcessOp::MailboxPut | ProcessOp::MailboxTryPut)
            .then(|| executor.backend().get_four_state(request.args[1].id));
        let mut queues = MailboxQueues {
            heap: executor.backend_mut().heap_mut(),
            handle,
            layout,
        };
        queues.drop_ended(self.process_state.mailboxes.get_mut(&handle).unwrap());
        let mut status = 0u32;
        let mut received = (BigUint::default(), BigUint::default());
        let mut changed = false;
        let mut blocked = false;
        let mailbox = self.process_state.mailboxes.get_mut(&handle).unwrap();
        match op {
            ProcessOp::MailboxNum => status = queues.len(MailboxQueue::Messages) as u32,
            ProcessOp::MailboxPut | ProcessOp::MailboxTryPut => {
                if let Some(index) = mailbox.delivered.iter().position(|&p| p == current) {
                    // A `get` made room and moved the message in.
                    mailbox.delivered.swap_remove(index);
                    status = 1;
                } else if bound == 0 || queues.len(MailboxQueue::Messages) < u64::from(bound) {
                    let message = queues.pack(request, sent.unwrap());
                    changed = true;
                    queues.push(MailboxQueue::Messages, message);
                    status = 1;
                    self.serve_mailbox(&mut queues);
                } else if op == ProcessOp::MailboxPut {
                    mailbox.forget(current);
                    mailbox.putters.push_back(current);
                    let message = queues.pack(request, sent.unwrap());
                    queues.push(MailboxQueue::Held, message);
                    blocked = true;
                }
            }
            _ => {
                let get = matches!(op, ProcessOp::MailboxGet | ProcessOp::MailboxTryGet);
                let handed = mailbox.handed.iter().position(|&p| p == current);
                if handed.is_some() || queues.len(MailboxQueue::Messages) > 0 {
                    // Check the first message before removing it or making
                    // room for a waiting writer (15.4.5-8). The same check
                    // applies when a put supplied a blocked get or peek.
                    let (queue, index) = match handed {
                        Some(index) => (MailboxQueue::Handed, index as u64),
                        None => (MailboxQueue::Messages, 0),
                    };
                    let message = queues.read(queue, index);
                    if let Some(value) = queues.unpack(request, op, message)? {
                        received = value;
                        status = 1;
                        if let Some(index) = handed {
                            mailbox.handed.remove(index);
                            queues.remove(queue, index as u64);
                        } else if get {
                            changed = true;
                            queues.remove(queue, index);
                            self.serve_mailbox(&mut queues);
                        }
                    } else {
                        // Try functions return a negative int on mismatch.
                        status = u32::MAX;
                    }
                } else if matches!(op, ProcessOp::MailboxGet | ProcessOp::MailboxPeek) {
                    mailbox.forget(current);
                    // Record both `get` and `peek` waiters in `getters` in
                    // FIFO arrival order (IEEE 1800-2023 15.4.5, 15.4.7), and
                    // tag `peek` waiters in `peekers`.
                    mailbox.getters.push_back(current);
                    if !get {
                        mailbox.peekers.push(current);
                    }
                    blocked = true;
                }
            }
        }
        if let Some(handles) = self
            .process_state
            .waiters
            .level_predicates
            .get_mut(&current)
            && !handles.contains(&handle)
        {
            handles.push(handle);
        }
        // An empty slot can be filled by a blocked sender immediately.
        // The count may be unchanged but a different message is now at
        // the front. A failed try or a peek leaves the queue unchanged.
        if changed && !self.process_state.waiters.level_predicates.is_empty() {
            let state = &self.process_state;
            let wake: Vec<_> = state
                .waiters
                .level_predicates
                .iter()
                .filter_map(|(&id, handles)| {
                    (id != current
                        && state.activations[id].control.level_wait
                        && handles.contains(&handle))
                    .then_some(id)
                })
                .collect();
            for id in wake {
                self.wake_controlled(id);
            }
        }
        // A process waits for one mailbox at a time, and until it collects
        // what a served operation left for it.
        self.process_state.activations[current].control.mailbox = blocked.then_some(handle);
        let backend = executor.backend_mut();
        backend.set(request.results[0].id, status);
        if let Some(result) = request.results.get(1) {
            backend.set_four_state(result.id, received.0, received.1);
        }
        Ok(!blocked
            && self.process_state.activations[current].live
            && self.process_state.activations[current]
                .control
                .suspended
                .is_none())
    }

    /// Serve the processes waiting for mailbox `queues.handle`, in arrival
    /// order, while it has room and messages: the first process in `put`
    /// moves its message in (15.4.3), and waiting `get`/`peek` processes are
    /// served strictly in FIFO arrival order (15.4.5, 15.4.7): consecutive
    /// `peek` waiters at the front copy the first message without removing it,
    /// while a `get` waiter pops the first message and stops subsequent
    /// waiters until another message is available. Each served process is
    /// woken to collect the result.
    fn serve_mailbox(&mut self, queues: &mut MailboxQueues<'_>) {
        let handle = queues.handle;
        loop {
            let mailbox = self.process_state.mailboxes.get_mut(&handle).unwrap();
            let room =
                mailbox.bound == 0 || queues.len(MailboxQueue::Messages) < u64::from(mailbox.bound);
            if room && let Some(putter) = mailbox.putters.pop_front() {
                let message = queues.take(MailboxQueue::Held, 0);
                if self.mailbox_waiter(handle, putter) {
                    queues.push(MailboxQueue::Messages, message);
                    let mailbox = self.process_state.mailboxes.get_mut(&handle).unwrap();
                    mailbox.delivered.push(putter);
                    self.wake_controlled(putter);
                }
                continue;
            }
            if queues.len(MailboxQueue::Messages) == 0 {
                return;
            }
            let next = loop {
                let entry = {
                    let mailbox = self.process_state.mailboxes.get_mut(&handle).unwrap();
                    if let Some(waiter) = mailbox.getters.pop_front() {
                        let is_peek =
                            if let Some(pos) = mailbox.peekers.iter().position(|&p| p == waiter) {
                                mailbox.peekers.swap_remove(pos);
                                true
                            } else {
                                false
                            };
                        Some((waiter, is_peek))
                    } else if !mailbox.peekers.is_empty() {
                        // Legacy checkpoint compatibility: an older snapshot may
                        // hold peekers that were not mirrored in `getters`.
                        Some((mailbox.peekers.remove(0), true))
                    } else {
                        None
                    }
                };
                match entry {
                    Some((waiter, is_peek)) if self.mailbox_waiter(handle, waiter) => {
                        break Some((waiter, is_peek));
                    }
                    Some(_) => {}
                    None => break None,
                }
            };
            let Some((waiter, is_peek)) = next else {
                return;
            };
            let message = if is_peek {
                queues.read(MailboxQueue::Messages, 0)
            } else {
                queues.take(MailboxQueue::Messages, 0)
            };
            queues.push(MailboxQueue::Handed, message);
            let mailbox = self.process_state.mailboxes.get_mut(&handle).unwrap();
            mailbox.handed.push(waiter);
            self.wake_controlled(waiter);
        }
    }

    /// Whether the mailbox that `process` waits for served it, so that it
    /// only has to collect the result.
    fn mailbox_served(&self, process: usize) -> bool {
        self.process_state.activations[process]
            .control
            .mailbox
            .and_then(|handle| self.process_state.mailboxes.get(&handle))
            .is_some_and(|mailbox| {
                mailbox.handed.contains(&process) || mailbox.delivered.contains(&process)
            })
    }

    /// Whether `process` still waits for mailbox `handle`.
    fn mailbox_waiter(&self, handle: u32, process: usize) -> bool {
        self.process_state
            .activations
            .get(process)
            .is_some_and(|activation| activation.live && activation.control.mailbox == Some(handle))
    }
}

/// The heap queues of a mailbox object, one per handle field.
#[derive(Clone, Copy)]
enum MailboxQueue {
    /// Its messages, in put order.
    Messages,
    /// The messages taken or copied for the processes of
    /// [`crate::timing::Mailbox::handed`], in the same order.
    Handed,
    /// The messages of the processes of [`crate::timing::Mailbox::putters`],
    /// in the same order.
    Held,
}

impl MailboxQueue {
    fn offset(self) -> usize {
        self as usize * celox_heap::HANDLE_BYTES
    }
}

/// The queues of the heap object of mailbox `handle`.
struct MailboxQueues<'a> {
    heap: &'a mut celox_heap::Heap,
    handle: u32,
    layout: u64,
}

impl MailboxQueues<'_> {
    /// A typed message that fits in a queue word is stored directly.
    /// Wider or typeless messages hold a reference to a box containing
    /// both planes of the value and a type tag (empty for typed messages).
    /// Keep a handle at offset zero so the collector traces it, including
    /// while a message is held or handed to a waiter.
    fn pack(
        &mut self,
        request: &HostRequestSite<SignalSlot>,
        (value, mask): (BigUint, BigUint),
    ) -> (u64, u64) {
        let Some(tag) = request.strings.first() else {
            let word = |value: BigUint| value.iter_u64_digits().next().unwrap_or(0);
            return (word(value), word(mask));
        };
        let arg = &request.args[1];
        let kind = match arg.value_kind {
            ValueKind::StrRef => Some(celox_heap::HandleKind::String),
            ValueKind::ObjRef => Some(celox_heap::HandleKind::Object),
            ValueKind::Bits => None,
        };
        let len = arg.width.div_ceil(8);
        let mut bytes = value.to_bytes_le();
        bytes.resize(len, 0);
        bytes.extend(mask.to_bytes_le());
        bytes.resize(2 * len, 0);
        bytes.extend_from_slice(tag.as_bytes());
        bytes.extend_from_slice(&(tag.len() as u32).to_le_bytes());
        (self.heap.new_box(&bytes, kind).into(), 0)
    }

    /// A type mismatch is a run-time error for get and peek, and a
    /// failed operation (None) for try_get and try_peek (15.4.5–8).
    fn unpack(
        &self,
        request: &HostRequestSite<SignalSlot>,
        op: ProcessOp,
        (value, mask): (u64, u64),
    ) -> Result<Option<(BigUint, BigUint)>, Halt> {
        let Some(tag) = request.strings.first() else {
            return Ok(Some((value.into(), mask.into())));
        };
        let invalid = || SimulatorErrorCode::InternalError;
        let (bytes, _) = self.heap.box_contents(value as u32).ok_or_else(invalid)?;
        let (bytes, len) = bytes.split_last_chunk::<4>().ok_or_else(invalid)?;
        let start = bytes
            .len()
            .checked_sub(u32::from_le_bytes(*len) as usize)
            .ok_or_else(invalid)?;
        let (planes, actual) = bytes.split_at(start);
        if actual != tag.as_bytes() {
            if matches!(op, ProcessOp::MailboxTryGet | ProcessOp::MailboxTryPeek) {
                return Ok(None);
            }
            return Err(error(format!(
                "mailbox message type mismatch, cannot receive `{}` into `{tag}`",
                String::from_utf8_lossy(actual)
            )));
        }
        let width = request.results[1].width.div_ceil(8);
        if planes.len() != 2 * width {
            return Err(invalid().into());
        }
        let (value, mask) = planes.split_at(width);
        Ok(Some((
            BigUint::from_bytes_le(value),
            BigUint::from_bytes_le(mask),
        )))
    }

    fn call(&mut self, op: u64, queue: u64, index: u64) -> u64 {
        self.heap
            .call(celox_heap::ops::encode(op, self.layout), queue, index, 0)
    }

    fn queue(&mut self, queue: MailboxQueue) -> u64 {
        self.heap
            .load(self.handle, queue.offset(), celox_heap::HANDLE_BYTES)
    }

    fn len(&mut self, queue: MailboxQueue) -> u64 {
        let handle = self.queue(queue);
        self.call(celox_heap::containers::LEN, handle, 0)
    }

    fn read(&mut self, queue: MailboxQueue, index: u64) -> (u64, u64) {
        use celox_heap::containers::{GET, GET_MASK};
        let handle = self.queue(queue);
        (
            self.call(GET, handle, index),
            self.call(GET_MASK, handle, index),
        )
    }

    fn push(&mut self, queue: MailboxQueue, (value, mask): (u64, u64)) {
        use celox_heap::containers::{INSERT, SET_MASK};
        let handle = self.queue(queue);
        let len = self.call(celox_heap::containers::LEN, handle, 0);
        let inserted = self.heap.call(
            celox_heap::ops::encode(INSERT, self.layout),
            handle,
            len,
            value,
        );
        let handle = self.heap.call(
            celox_heap::ops::encode(SET_MASK, self.layout),
            inserted,
            len,
            mask,
        );
        self.heap.store(
            self.handle,
            queue.offset(),
            celox_heap::HANDLE_BYTES,
            handle,
        );
    }

    fn take(&mut self, queue: MailboxQueue, index: u64) -> (u64, u64) {
        let message = self.read(queue, index);
        self.remove(queue, index);
        message
    }

    fn remove(&mut self, queue: MailboxQueue, index: u64) {
        let handle = self.queue(queue);
        let handle = self.call(celox_heap::containers::DELETE, handle, index);
        self.heap.store(
            self.handle,
            queue.offset(),
            celox_heap::HANDLE_BYTES,
            handle,
        );
    }

    /// Drop the entries of `mailbox` and their messages for processes that
    /// ended (see [`crate::timing::Mailbox::forget`]).
    fn drop_ended(&mut self, mailbox: &mut crate::timing::Mailbox) {
        use crate::timing::ENDED;
        for index in (0..mailbox.handed.len()).rev() {
            if mailbox.handed[index] == ENDED {
                mailbox.handed.remove(index);
                self.take(MailboxQueue::Handed, index as u64);
            }
        }
        for index in (0..mailbox.putters.len()).rev() {
            if mailbox.putters[index] == ENDED {
                mailbox.putters.remove(index);
                self.take(MailboxQueue::Held, index as u64);
            }
        }
    }
}
