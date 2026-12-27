//! Moving processes and all descendants at a time-slot boundary.
//! Only the logical stops cross the boundary. The receiving executor
//! supplies its own resume points, event handles, and wait baselines.

use super::{
    Activation, SchedulerStats, SimulationState,
    activation::frame_image::{FrameImage, ImageLayout},
    process::deadline_time,
};
use crate::timing::Value;
use crate::{SignalSlot, backend::SimBackend, timing::ProcessState};
use celox_design::{ProcessKind, ProcessStatus};
use fxhash::FxHashMap;
use std::sync::Arc;

fn positions(slots: &[SignalSlot]) -> FxHashMap<SignalSlot, usize> {
    slots
        .iter()
        .copied()
        .enumerate()
        .map(|(i, slot)| (slot, i))
        .collect()
}

/// Values visible to one invocation, before exposing its caller's bindings.
#[doc(hidden)]
pub struct CallBindings<'a> {
    positions: &'a FxHashMap<SignalSlot, usize>,
    locals: &'a [Option<usize>],
    cells: &'a [Value],
    private: &'a FrameImage,
}

impl CallBindings<'_> {
    /// A fork shares this particular cell with its parent and siblings.
    /// An automatic declaration that has not run yet has no live cell.
    pub fn cell(&self, slot: SignalSlot) -> Option<(usize, &Value)> {
        let i = self.positions.get(&slot)?;
        let id = self.locals[*i]?;
        Some((id, &self.cells[id]))
    }

    /// Return None for a module variable, which the backend owns.
    pub fn value(&self, slot: SignalSlot) -> Option<std::borrow::Cow<'_, Value>> {
        use std::borrow::Cow;
        if let Some(&i) = self.positions.get(&slot) {
            return Some(match self.locals[i] {
                Some(id) => Cow::Borrowed(&self.cells[id]),
                None => Cow::Owned(Value::default()),
            });
        }
        self.private.value_of(slot).map(Cow::Owned)
    }
}

/// The only stops for which the activation is fully represented by the
/// design variables and the following scheduling data.
#[doc(hidden)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ProcessStop {
    Final,
    Done,
    Request {
        resume: u32,
        site: u32,
    },
    Join {
        resume: u32,
    },
    Timer {
        resume: u32,
        status: ProcessStatus,
        delay: u64,
        // A suspended activation keeps its deadline off the live queue.
        at: Option<u64>,
    },
    Event {
        resume: u32,
        sample: Option<u16>,
        site: usize,
        level: bool,
        deadline: Option<u64>,
    },
}

/// The native kernel and continuation for one activation. Roots
/// come first, followed by the descendants that use their code.
#[doc(hidden)]
#[derive(Clone, Copy, Debug)]
pub struct ProcessEntry {
    pub source: Option<usize>,
    pub kernel: usize,
    pub stop: ProcessStop,
}

impl<B: SimBackend> SimulationState<B> {
    #[doc(hidden)]
    pub fn activation_kernel(&self, index: usize) -> usize {
        self.process_state
            .activations
            .get(index)
            .map_or(index, |a| a.kernel)
    }

    /// Value of a live automatic in this particular activation. The
    /// backend slot may currently contain another caller's instance.
    #[doc(hidden)]
    pub fn activation_value(
        &self,
        index: usize,
        signal: SignalSlot,
    ) -> Option<std::borrow::Cow<'_, crate::timing::Value>> {
        super::activation::activation_value(
            None,
            &self.process_state.activations,
            &self.process_state.cells,
            &self.model.processes[index],
            index,
            signal,
        )
    }

    /// Translate the continuations of watched calls after replacing the
    /// direct scheduler's activation frames by native call stacks.
    #[doc(hidden)]
    pub fn translate_block_calls<E>(
        &mut self,
        mut translate: impl FnMut(
            usize,
            &mut super::BlockCall,
            Option<&super::SavedCalls>,
        ) -> Result<(), E>,
    ) -> Result<(), E> {
        let state = &mut self.process_state;
        for (index, activation) in state.activations.iter_mut().enumerate() {
            if activation.live {
                for call in &mut activation.control.block_calls {
                    translate(activation.kernel, call, state.call_stacks.get(&index))?;
                }
            }
        }
        Ok(())
    }

    /// Inspect a suspended chain from its innermost call out. Each call's
    /// first binding of a lexical local saved the previous cell, so each
    /// visitor sees the bindings visible at that depth, even for recursion.
    #[doc(hidden)]
    pub fn visit_calls<E>(
        &self,
        index: usize,
        mut visit: impl FnMut(u32, &CallBindings<'_>) -> Result<(), E>,
    ) -> Result<(), E> {
        let state = &self.process_state;
        let Some(root) = state
            .activations
            .get(index)
            .filter(|a| a.live && !a.calls.is_empty())
        else {
            return Ok(());
        };
        let frame = self.model.processes[index]
            .frame
            .as_ref()
            .expect("calls require a frame");
        let positions = positions(&frame.locals);
        let mut locals = root.locals.clone();
        for call in root.calls.iter().rev() {
            visit(
                call.resume,
                &CallBindings {
                    positions: &positions,
                    locals: &locals,
                    cells: &state.cells,
                    private: &root.private,
                },
            )?;
            for &(i, outer) in &call.shadowed {
                locals[i] = outer;
            }
        }
        Ok(())
    }

    /// Read between time slots. Never discard a queued transaction, a
    /// paused call, a dynamic activation, or a host-scheduled event.
    #[doc(hidden)]
    pub fn process_stops(&self, backend: &B) -> Option<Vec<ProcessStop>> {
        if self.declarations_pending
            || self.host_pending
            || self.finished
            || self.finalizing.is_some()
            || self.stopped
            || self.suspended.is_some()
            || self.native.is_some()
            || !self.spawned.is_empty()
            || !self.scheduler.event_queue.is_empty()
            || self.scheduler.clocks.iter().any(Option::is_some)
        {
            return None;
        }
        // Only same-slot work prevents a boundary. Waiters, delayed
        // updates and synchronization objects are persistent state.
        let state = &self.process_state;
        if !self.queues.ready.is_empty()
            || !self.queues.observed.is_empty()
            || !self.queues.reactive.is_empty()
            || !state.deferred_ready.is_empty()
            || !state.inactive.is_empty()
            || !state.re_inactive.is_empty()
            || !state.nba_queue.is_empty()
            || !state.re_nba_queue.is_empty()
            || !state.nba_events.is_empty()
            || !state.call_stacks.is_empty()
            || state.activations.iter().any(|a| !a.pending.is_empty())
        {
            return None;
        }
        let waiting = &state.waiters;
        let mut timers = vec![None; self.model.processes.len()];
        for &std::cmp::Reverse((at, index)) in &self.process_wakeups {
            if at <= self.time() || timers.get_mut(index)?.replace(at).is_some() {
                return None;
            }
        }
        let mut roots = Vec::with_capacity(self.model.processes.len());
        for (index, refs) in self.model.processes.iter().enumerate() {
            // A child may have been the last user of the shared kernel
            // storage. In that case the saved frame is authoritative.
            let activation = self.process_state.activations.get(index);
            let saved = |slot| {
                activation
                    .and_then(|a| a.private.value_of(slot))
                    .map(|(value, _)| value.iter_u64_digits().next().unwrap_or(0))
            };
            let resume = saved(refs.resume)
                .map(|v| v as u32)
                .unwrap_or_else(|| backend.get_scheduler_slot::<u32>(refs.resume));
            let status = if activation.is_some_and(|a| !a.live) {
                Some(ProcessStatus::Done)
            } else {
                ProcessStatus::from_code(
                    saved(refs.status)
                        .map(|v| v as u8)
                        .unwrap_or_else(|| backend.get_scheduler_slot::<u8>(refs.status)),
                )
            };
            let word = || {
                saved(refs.delay).unwrap_or_else(|| backend.get_scheduler_slot::<u64>(refs.delay))
            };
            let suspended = activation.and_then(|a| a.control.suspended.as_ref());
            let site = waiting.get(index).map(|w| w.site).or_else(|| {
                let saved = suspended?;
                if matches!(status, Some(ProcessStatus::Wait | ProcessStatus::Pending)) {
                    // Detach removes the waiter, but the process is still
                    // at this control. Rebind even an already-runnable wait.
                    let word = saved.wait_word.unwrap_or_else(word);
                    Some((word & !celox_design::PROCESS_LEVEL_WAIT) as usize)
                } else {
                    None
                }
            });
            let stop = match (timers[index], site, status) {
                (None, None, _) if refs.kind == ProcessKind::Final => ProcessStop::Final,
                (None, None, Some(ProcessStatus::Done)) => ProcessStop::Done,
                (None, None, Some(ProcessStatus::HostRequest)) => {
                    let (celox_design::HostRequestKind::Process, site) =
                        celox_design::HostRequestKind::decode(word())?
                    else {
                        return None;
                    };
                    ProcessStop::Request { resume, site }
                }
                (None, None, Some(ProcessStatus::Fork | ProcessStatus::WaitFork))
                    if activation.is_some_and(|a| a.join.is_some()) =>
                {
                    ProcessStop::Join { resume }
                }
                (
                    at,
                    None,
                    Some(status @ (ProcessStatus::Delay | ProcessStatus::InactiveDelay)),
                ) if at.is_some() || suspended.is_some() => ProcessStop::Timer {
                    resume,
                    status,
                    delay: word(),
                    at,
                },
                (deadline, Some(site), Some(ProcessStatus::Wait | ProcessStatus::Pending))
                    if suspended.is_some()
                        || deadline == refs.deadline.and_then(|s| deadline_time(backend, s)) =>
                {
                    ProcessStop::Event {
                        resume,
                        sample: None,
                        site,
                        level: word() & celox_design::PROCESS_LEVEL_WAIT != 0,
                        deadline,
                    }
                }
                _ => return None,
            };
            roots.push(stop);
        }
        Some(roots)
    }

    /// Install a complete set of re-bound continuations into a
    /// freshly built, unstarted simulation at its current time. Call only
    /// after restoring and settling the design variables. On failure the
    /// new, unpublished simulation must be discarded.
    #[doc(hidden)]
    pub fn resume_processes(
        &mut self,
        backend: &mut B,
        entries: &[ProcessEntry],
        previous: &Self,
        variables: &[(SignalSlot, SignalSlot)],
    ) -> bool {
        self.resume_processes_with_calls(backend, entries, previous, variables, Default::default())
    }

    /// Install the saved native frames at their destination activation
    /// indices. A chain and its outer entry are committed together.
    #[doc(hidden)]
    pub fn resume_processes_with_calls(
        &mut self,
        backend: &mut B,
        entries: &[ProcessEntry],
        previous: &Self,
        variables: &[(SignalSlot, SignalSlot)],
        mut calls: std::collections::BTreeMap<usize, super::SavedCalls>,
    ) -> bool {
        if entries.len() < self.kernel_count
            || self.native.is_some()
            || entries.iter().enumerate().any(|(index, entry)| {
                entry.kernel >= self.kernel_count
                    || (index < self.kernel_count && index != entry.kernel)
                    || (index >= self.kernel_count
                        && self.model.processes[entry.kernel].frame.is_none())
            })
        {
            return false;
        }
        let mut parts = self.export_schedule(backend);
        parts.process_state.ready.clear();
        parts.process_wakeups.clear();
        parts.process_state.domain_counters = self
            .model
            .counted
            .iter()
            .map(|c| c.refs.snapshot(backend))
            .collect();
        let old = &previous.process_state;
        let mut mapping = fxhash::FxHashMap::default();
        if !old.activations.is_empty()
            || !old.delayed_nba.is_empty()
            || !old.delayed_events.is_empty()
        {
            mapping.extend(variables.iter().copied());
        }
        let state = &mut parts.process_state;
        let Some(relocated) = relocate_objects(
            old,
            state,
            entries,
            previous.model.processes.len(),
            &mapping,
        ) else {
            return false;
        };
        let locate = |id: usize| relocated.get(id).copied().flatten();
        if !self.frame_kernels.is_empty() {
            state.cells.clone_from(&old.cells);
            state.activations = entries
                .iter()
                .map(|entry| Activation::root(entry.kernel))
                .collect();
        }
        let mut layouts = vec![None; self.kernel_count];
        for (
            index,
            &ProcessEntry {
                source,
                kernel,
                stop,
            },
        ) in entries.iter().enumerate()
        {
            let refs = &self.model.processes[kernel];
            if (refs.kind == ProcessKind::Final) != (stop == ProcessStop::Final) {
                return false;
            }
            let suspended = source
                .and_then(|id| old.activations.get(id))
                .and_then(|a| a.control.suspended.as_ref());
            let (resume, status, word) = match stop {
                ProcessStop::Final => continue,
                ProcessStop::Done => (0, ProcessStatus::Done, 0),
                ProcessStop::Request { resume, site } if resume != 0 => {
                    let kind = celox_design::HostRequestKind::Process;
                    (resume, ProcessStatus::HostRequest, kind.encode(site))
                }
                ProcessStop::Join { resume } if resume != 0 => (resume, ProcessStatus::WaitFork, 0),
                ProcessStop::Timer {
                    resume,
                    status,
                    delay,
                    at,
                } if resume != 0
                    && at.map_or_else(|| suspended.is_some(), |time| time > self.time())
                    && matches!(status, ProcessStatus::Delay | ProcessStatus::InactiveDelay) =>
                {
                    if let Some(at) = at {
                        parts.process_wakeups.push((index, at));
                    }
                    (resume, status, delay)
                }
                ProcessStop::Event {
                    resume,
                    site,
                    level,
                    deadline,
                    ..
                } if resume != 0
                    && site < refs.wait_sites.len()
                    && (suspended.is_some()
                        || deadline == refs.deadline.and_then(|s| deadline_time(backend, s))) =>
                {
                    if let Some(time) = deadline {
                        parts.process_wakeups.push((index, time));
                    }
                    let mut word = site as u64;
                    if level {
                        word |= celox_design::PROCESS_LEVEL_WAIT;
                    }
                    (resume, ProcessStatus::Wait, word)
                }
                _ => return false,
            };
            let active = source
                .and_then(|i| old.activations.get(i))
                .is_some_and(|a| a.live && !a.calls.is_empty());
            let resume = match (active, calls.remove(&index)) {
                (false, None) => resume,
                (true, Some(saved))
                    if refs.call_top.is_some() && !saved.stack.is_empty() && resume != 0 =>
                {
                    let Ok(entry) = u32::try_from(saved.resume) else {
                        return false;
                    };
                    if entry == 0 {
                        return false;
                    }
                    state.call_stacks.insert(index, saved);
                    entry
                }
                _ => return false,
            };
            backend.set_scheduler_slot(refs.resume, resume);
            backend.set_scheduler_slot(refs.status, status.code());
            backend.set_scheduler_slot(refs.delay, word);
            if let Some(target) = state.activations.get_mut(index) {
                target.live = status != ProcessStatus::Done;
                if let Some(src) = source
                    && let Some(root) = old.activations.get(src)
                {
                    // Save the relationship graph, including a terminated
                    // parent of a still-running join_none child. Handles are
                    // opaque to HDL and do not change when indices move.
                    target.control.clone_from(&root.control);
                    if let Some(held) = &mut target.control.suspended
                        && held.wait_word.is_some()
                    {
                        held.wait_word = Some(word);
                    }
                    target.control.level_wait =
                        matches!(stop, ProcessStop::Event { level: true, .. });
                    if let Some(id) = root.parent {
                        let Some(parent) = locate(id) else {
                            return false;
                        };
                        target.parent = Some(parent);
                    }
                    if let Some((join, children)) = &root.join {
                        let Some(ids) = children
                            .iter()
                            .copied()
                            .map(&locate)
                            .collect::<Option<Vec<_>>>()
                        else {
                            return false;
                        };
                        target.join = Some((*join, ids));
                    }
                    if let Some(id) = root.control.awaiting {
                        let Some(other) = locate(id) else {
                            return false;
                        };
                        target.control.awaiting = Some(other);
                    }
                    for id in &mut target.control.observes {
                        let Some(other) = locate(*id) else {
                            return false;
                        };
                        *id = other;
                    }
                    if target.live
                        && let Some(frame) = &refs.frame
                    {
                        let prior = previous.model.processes[src].frame.as_ref();
                        let (layout, local_positions) = layouts[kernel].get_or_insert_with(|| {
                            (
                                Arc::new(ImageLayout::new(
                                    &frame.private,
                                    backend.layout().four_state,
                                )),
                                positions(&frame.locals),
                            )
                        });
                        target.private = FrameImage::capture(layout, backend);
                        target.locals.resize(frame.locals.len(), None);
                        if let Some(before) = prior {
                            if let Some(random) = root.private.value_of(before.random) {
                                target.private.set_value_of(frame.random, &random);
                            }
                            for &slot in &before.private {
                                if let Some(&after) = mapping.get(&slot)
                                    && let Some(value) = root.private.value_of(slot)
                                {
                                    // An unshared automatic can have private
                                    // storage in a direct process and a local
                                    // cell in the compiled kernel. Give each
                                    // such activation its own cell.
                                    if !target.private.set_value_of(after, &value)
                                        && let Some(&i) = local_positions.get(&after)
                                    {
                                        target.locals[i] = Some(state.cells.len());
                                        state.cells.push(value);
                                    }
                                }
                            }
                            // The kernel owns the cells visible before its
                            // outermost call. The others now live in the stack.
                            let mut locals = std::borrow::Cow::Borrowed(&root.locals);
                            for call in root.calls.iter().rev() {
                                for &(i, outer) in &call.shadowed {
                                    locals.to_mut()[i] = outer;
                                }
                            }
                            for (&slot, &cell) in before.locals.iter().zip(locals.iter()) {
                                if let Some(cell) = cell
                                    && let Some(after) = mapping.get(&slot)
                                {
                                    if let Some(&i) = local_positions.get(after) {
                                        target.locals[i] = Some(cell);
                                    } else {
                                        target.private.set_value_of(*after, &state.cells[cell]);
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
        if !calls.is_empty() {
            return false;
        }
        self.import_schedule(parts);
        self.synchronize_event_values(backend);
        for (index, entry) in entries.iter().enumerate() {
            if let ProcessStop::Event {
                site,
                sample,
                resume,
                ..
            } = entry.stop
            {
                if self.model.processes[index].frame.is_some() {
                    self.restore_activation(backend, index);
                }
                let mut site = site;
                if let Some(probe) = sample {
                    if self.process_state.call_stacks.contains_key(&index) {
                        // The innermost frame enters its sampling code.
                        // The original suspension saves the continuation
                        // and selects the active event site for this frame.
                        self.restore_call_stack(backend, index);
                        let refs = &self.model.processes[index];
                        if backend.run_process(entry.kernel).is_err()
                            || backend.get_scheduler_slot::<u8>(refs.status)
                                != ProcessStatus::Wait.code()
                        {
                            return false;
                        }
                        let word = backend.get_scheduler_slot::<u64>(refs.delay);
                        site = (word & !celox_design::PROCESS_LEVEL_WAIT) as usize;
                        if site >= refs.wait_sites.len() {
                            return false;
                        }
                        self.save_call_stack(backend, index);
                        if !self.process_state.call_stacks.contains_key(&index) {
                            return false;
                        }
                    } else {
                        let refs = &self.model.processes[index];
                        backend.set_scheduler_slot(refs.resume, probe);
                        if backend.run_process(entry.kernel).is_err()
                            || backend.get_scheduler_slot::<u8>(refs.status)
                                != ProcessStatus::EventProbe.code()
                        {
                            return false;
                        }
                        backend.set_scheduler_slot(refs.resume, resume);
                        backend.set_scheduler_slot(refs.status, ProcessStatus::Wait.code());
                    }
                    self.save_activation(backend, index);
                }
                // Suspended waits are rearmed by process::resume, at
                // the then-current input values and clock time.
                let suspended = self
                    .process_state
                    .activations
                    .get(index)
                    .is_some_and(|a| a.control.suspended.is_some());
                // Named events bind on entry. A call frame may share its
                // staging signals with another invocation, and the event
                // variables themselves may already have been reassigned.
                // Both frontends preserve the source order of named terms.
                let terms = &self.model.processes[index].wait_sites[site];
                if terms.iter().any(|t| t.named)
                    && let Some(source) = entry.source
                    && let Some(waiter) = old.waiters.get(source)
                {
                    let saved = previous.model.processes[source].wait_sites[waiter.site]
                        .iter()
                        .zip(&waiter.baselines)
                        .filter_map(|(term, baseline)| term.named.then_some(baseline));
                    for (term, baseline) in terms.iter().filter(|t| t.named).zip(saved) {
                        if let super::wait::Baseline::Value((value, mask)) = baseline {
                            backend.set_four_state(term.signal, value.clone(), mask.clone());
                        }
                    }
                }
                if !suspended && self.rearm_waiter(backend, index, site).is_err() {
                    return false;
                }
            }
        }
        self.stats = SchedulerStats {
            mode: self.stats.mode,
            kernels: std::mem::take(&mut self.stats.kernels),
            ..previous.stats.clone()
        };
        true
    }
}

/// Process handles are stable HDL values. Their targets, synchronization
/// queues and pending transactions use layout-local indices.
fn relocate_objects(
    old: &ProcessState,
    state: &mut ProcessState,
    entries: &[ProcessEntry],
    count: usize,
    mapping: &fxhash::FxHashMap<SignalSlot, SignalSlot>,
) -> Option<Vec<Option<usize>>> {
    let mut relocated = vec![None; count];
    for (index, entry) in entries.iter().enumerate() {
        if let Some(source) = entry.source {
            let target = relocated.get_mut(source)?;
            // An HDL process handle can only resolve to one activation.
            if target.replace(index).is_some() {
                return None;
            }
        }
    }
    let locate = |id: usize| relocated.get(id).copied().flatten();

    state.event_time = old.event_time;
    state.next_trigger_id = old.next_trigger_id;
    state.armed_triggers.clone_from(&old.armed_triggers);
    // Only relocate the targets of sampled assignments. Their positions,
    // values, masks, issue order and publication regions must remain intact.
    state.delayed_nba.clone_from(&old.delayed_nba);
    for queue in state.delayed_nba.values_mut() {
        for (_, update) in queue {
            update.target = *mapping.get(&update.target)?;
        }
    }
    state.delayed_events.clone_from(&old.delayed_events);
    for queue in state.delayed_events.values_mut() {
        for event in queue {
            for update in &mut event.preceding {
                let target = mapping.get(&update.target)?;
                update.target = *target;
            }
        }
    }
    state.events.clone_from(&old.events);
    for event in state.events.values_mut() {
        for id in &mut event.waiters {
            let new = locate(*id)?;
            *id = new;
        }
    }
    state.semaphore_limit = old.semaphore_limit;
    state.semaphores.clone_from(&old.semaphores);
    for semaphore in state.semaphores.values_mut() {
        for (id, _) in &mut semaphore.queue {
            let new = locate(*id)?;
            *id = new;
        }
    }
    state.waiters.level_predicates.clear();
    for (&id, handles) in &old.waiters.level_predicates {
        state
            .waiters
            .level_predicates
            .insert(locate(id)?, handles.clone());
    }
    state.mailbox_limit = old.mailbox_limit;
    state.mailboxes.clone_from(&old.mailboxes);
    for mailbox in state.mailboxes.values_mut() {
        for id in mailbox
            .getters
            .iter_mut()
            .chain(&mut mailbox.peekers)
            .chain(&mut mailbox.delivered)
            // Paired heap queues retain cancelled messages until the
            // next operation. An ENDED entry isn't an activation index.
            .chain(
                mailbox
                    .putters
                    .iter_mut()
                    .chain(&mut mailbox.handed)
                    .filter(|id| **id != crate::timing::ENDED),
            )
        {
            let new = locate(*id)?;
            *id = new;
        }
    }
    state.process_handle_collection = old.process_handle_collection;
    for (&handle, &id) in &old.process_handles {
        let new = locate(id)?;
        state.process_handles.insert(handle, new);
    }
    for &id in &old.nba_observers {
        let new = locate(id)?;
        state.nba_observers.push(new);
    }

    Some(relocated)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::timing::{ENDED, NbaEvent, NbaUpdate};

    fn entry(source: usize) -> ProcessEntry {
        ProcessEntry {
            source: Some(source),
            kernel: 0,
            stop: ProcessStop::Done,
        }
    }

    #[test]
    fn object_queues_and_handles_follow_reordered_activations() {
        let mut old = ProcessState::default();
        old.process_handles.insert(128, 1);
        old.events.entry(3).or_default().waiters = vec![2, 0];
        old.nba_observers = vec![2, 1];
        old.semaphores.entry(4).or_default().queue = [(1, 5), (0, 3)].into();
        old.waiters.level_predicates.insert(2, vec![5, 9]);
        let mailbox = old.mailboxes.entry(5).or_default();
        mailbox.putters = [1, ENDED, 0].into();
        mailbox.handed = vec![ENDED, 2];
        let mut state = ProcessState::default();
        let entries = [entry(2), entry(0), entry(1)];
        relocate_objects(&old, &mut state, &entries, 3, &Default::default()).unwrap();
        assert_eq!(state.process_handles[&128], 2);
        assert_eq!(state.events[&3].waiters, [0, 1]);
        assert_eq!(state.nba_observers, [0, 2]);
        assert_eq!(state.semaphores[&4].queue, [(2, 5), (1, 3)]);
        assert_eq!(state.mailboxes[&5].putters, [2, ENDED, 1]);
        assert_eq!(state.mailboxes[&5].handed, [ENDED, 0]);
        assert_eq!(state.waiters.level_predicates[&0], [5, 9]);
        assert_eq!(old.process_handles[&128], 1);
    }

    #[test]
    fn delayed_stores_keep_both_planes_and_their_publication_region() {
        let source = SignalSlot {
            offset: 64,
            width: 32,
            is_4state: true,
            array_layout: None,
        };
        let target = SignalSlot {
            offset: 256,
            ..source
        };
        let update = NbaUpdate {
            target: source,
            lsb: 9,
            width: 8,
            value: (0x42u8.into(), 0x0fu8.into()),
            drive: false,
            at_event: Default::default(),
            string_index: None,
        };
        let mut old = ProcessState::default();
        old.delayed_nba
            .insert(17, vec![(true, update.clone()), (false, update.clone())]);
        old.delayed_events.insert(
            23,
            vec![NbaEvent {
                handle: 1,
                preceding: vec![update.clone()],
            }],
        );
        let mut state = ProcessState::default();
        let mapping = [(source, target)].into_iter().collect();
        relocate_objects(&old, &mut state, &[], 0, &mapping).unwrap();
        let moved = NbaUpdate { target, ..update };
        assert_eq!(
            state.delayed_nba[&17],
            [(true, moved.clone()), (false, moved.clone())]
        );
        assert_eq!(state.delayed_events[&23][0].preceding, [moved]);
        assert_eq!(old.delayed_nba[&17][0].1.target, source);
    }

    #[test]
    fn a_live_handle_cannot_have_two_targets_or_vanish() {
        let mut old = ProcessState::default();
        old.process_handles.insert(42, 0);
        for entries in [&[entry(0), entry(0)][..], &[]] {
            let mut state = ProcessState::default();
            assert!(relocate_objects(&old, &mut state, entries, 1, &Default::default()).is_none());
        }
        assert_eq!(old.process_handles[&42], 0);
    }
}
