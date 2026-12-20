//! Nonblocking assignments of process kernels and the NBA region.

use num_bigint::BigUint;

use super::SimulationState;
use super::host::SimulationExecutor;
use super::round::Round;
use crate::{
    SignalRef,
    backend::SimBackend,
    timing::{Halt, NbaSiteRefs, Value, read},
};

impl<B: SimBackend> SimulationState<B> {
    /// Move the value staged at nonblocking site `site` of `process` into
    /// the ordered queue.
    pub(super) fn queue_nba(
        &mut self,
        backend: &mut B,
        process: usize,
        site: usize,
    ) -> Result<(), Halt> {
        let refs = self.model.processes[process]
            .nba_sites
            .get(site)
            .ok_or_else(|| Self::site_error(process, site))?;
        if let Some(pending) = refs.pending {
            // The flag is set: the kernel reached the site again before the
            // NBA region and returned before staging over the earlier value.
            backend.set(pending, 0u8);
        }
        let Some((lsb, width)) = refs.range(backend) else {
            return Ok(());
        };
        // A program's updates, and synchronous drives, happen in the Re-NBA
        // region (IEEE 1800-2023 4.4.2.8, 14.16).
        let program = self.model.processes[process].program.is_some() || refs.re_nba;
        // A drive executed before the clocking event it matures at waits for
        // the event in a process of the analysis, a child activation of no
        // parent: every drive executed at the event is later.
        let deferred = refs.re_nba
            && process >= self.kernel_count
            && self
                .process_state
                .activations
                .get(process)
                .is_some_and(|activation| activation.parent.is_none());
        // A string position must fit the heap address space. Test the complete
        // subscript before conversion, including high bits outside a machine word.
        let string_index = if let Some(slot) = refs.string_index {
            let (value, unknown) = read(backend, slot);
            let Ok(index) = u64::try_from(value) else {
                return Ok(());
            };
            if unknown != BigUint::default() {
                return Ok(());
            }
            Some(index)
        } else {
            None
        };
        let update = NbaUpdate {
            target: refs.target,
            lsb,
            width,
            value: read(backend, refs.value),
            string_index,
            drive: refs.re_nba,
            at_event: if refs.re_nba && !deferred {
                (BigUint::from(1u8) << width) - 1u8
            } else {
                BigUint::default()
            },
        };
        let delay = refs
            .delay_slot
            .map_or(refs.delay, |slot| backend.get_as::<u64>(slot));
        if delay > 0 {
            let time = self.scheduler.time.checked_add(delay).ok_or_else(|| {
                Halt::Error(crate::SimulatorErrorCode::Runtime {
                    message: "nonblocking assignment delay overflows simulation time".into(),
                    signals: Vec::new(),
                })
            })?;
            let queued = self.process_state.delayed_nba.entry(time).or_default();
            let update = coalesce_drives(queued, update, |(_, queued)| queued);
            queued.push((program, update));
        } else if program {
            let queue = &mut self.process_state.re_nba_queue;
            let update = coalesce_drives(queue, update, |queued| queued);
            queue.push(update);
        } else {
            self.process_state.nba_queue.push(update);
        }
        Ok(())
    }

    /// Capture the writes of the same NBA region that precede this trigger.
    /// Deferred assignment sites may still hold a value in backend memory.
    pub(super) fn queue_nba_event(
        &mut self,
        backend: &mut B,
        handle: u32,
        due: Option<u64>,
    ) -> Result<(), Halt> {
        self.capture_flagged(backend, false)?;
        let state = &mut self.process_state;
        if let Some(time) = due {
            let mut preceding = Vec::new();
            if let Some(delayed) = state.delayed_nba.get_mut(&time) {
                preceding.extend(
                    delayed
                        .extract_if(.., |(program, _)| !*program)
                        .map(|(_, update)| update),
                );
                if delayed.is_empty() {
                    state.delayed_nba.remove(&time);
                }
            }
            state
                .delayed_events
                .entry(time)
                .or_default()
                .push(crate::timing::NbaEvent { handle, preceding });
        } else {
            state.nba_events.push(crate::timing::NbaEvent {
                handle,
                preceding: std::mem::take(&mut state.nba_queue),
            });
        }
        Ok(())
    }

    /// Freeze the pending values in issue order before observer execution
    /// can reach their staging slots again (4.6, 10.4.2).
    fn capture_flagged(&mut self, backend: &mut B, program: bool) -> Result<(), Halt> {
        for index in 0..self.model.flagged_processes.len() {
            let process = self.model.flagged_processes[index];
            if self.model.processes[process].program.is_some() == program {
                self.capture_process_nba(backend, process)?;
            }
        }
        Ok(())
    }

    /// Move one process's staged values into their respective queues.
    pub(super) fn capture_process_nba(
        &mut self,
        backend: &mut B,
        process: usize,
    ) -> Result<(), Halt> {
        for site in 0..self.model.processes[process].nba_sites.len() {
            let pending = self.model.processes[process].nba_sites[site].pending;
            if pending.is_some_and(|flag| backend.get_as::<u8>(flag) != 0) {
                self.queue_nba(backend, process, site)?;
            }
        }
        Ok(())
    }

    /// Publish the queued and flagged nonblocking assignments of process
    /// kernels (the NBA region, IEEE 1800-2023 4.5): the queued ones in
    /// issue order, then the flagged ones.
    pub(super) fn publish_nba<E>(
        &mut self,
        executor: &mut E,
        round: &mut Round,
    ) -> Result<bool, Halt>
    where
        E: SimulationExecutor<Backend = B>,
    {
        if round.nba_published {
            return Ok(false);
        }
        round.nba_published = true;
        // Pending flags are set by process kernels and by fused flip-flop
        // domains staging a delayed update, so a round in which only
        // domains ran may still have flagged sites to publish.
        let observing = !self.process_state.nba_observers.is_empty();
        let flagged = if observing {
            self.capture_flagged(executor.backend_mut(), false)?;
            0
        } else if !self.model.flagged_processes.is_empty() {
            let backend = executor.backend();
            // Only zero, one and several affect transition recording.
            self.model
                .flagged_processes
                .iter()
                .map(|&i| &self.model.processes[i])
                .filter(|process| process.program.is_none())
                .flat_map(|process| &process.nba_sites)
                .filter_map(|site| site.pending)
                .filter(|&pending| backend.get_as::<u8>(pending) != 0)
                .take(2)
                .count()
        } else {
            0
        };
        // `->>` triggers its events in this region (IEEE 1800-2023 15.5.1).
        let events = !self.process_state.nba_events.is_empty();
        if events {
            let now = self.scheduler.time;
            let end = self.process_state.nba_events.len();
            self.event_values(executor.backend(), &mut round.before);
            round.transitions.clear();
            while self.process_state.delivered_nba_events < end {
                let index = self.process_state.delivered_nba_events;
                let event = &mut self.process_state.nba_events[index];
                let handle = event.handle;
                let preceding = std::mem::take(&mut event.preceding);
                if !preceding.is_empty() {
                    self.publish_queued(executor, round, &preceding, true, false)?;
                    // Refresh expression operands before sampling a named item's gate.
                    if self.model.has_named_waits {
                        executor.eval_comb()?;
                        self.record_transitions(executor.backend(), round);
                    }
                    round.track_stable_edges = true;
                }
                self.trigger_event(executor.backend_mut(), handle, now)?;
                self.process_state.delivered_nba_events += 1;
                // A controlled trigger can append the next occurrence during delivery.
                if index + 1 < self.process_state.nba_events.len()
                    && self.resume_event_observers(false)
                {
                    break;
                }
            }
            if self.process_state.delivered_nba_events == end {
                self.process_state.nba_events.drain(..end);
                self.process_state.delivered_nba_events = 0;
            }
            let transitions = std::mem::take(&mut round.transitions);
            self.mark_occurrences(executor.backend_mut(), round, &transitions);
            round.transitions = transitions;
            round.transitions.clear();
            if !self.process_state.nba_events.is_empty() {
                return Ok(true);
            }
        }
        let mut queued = std::mem::take(&mut self.process_state.nba_queue);
        if queued.is_empty() && flagged == 0 {
            self.process_state.nba_queue = queued;
            return Ok(events);
        }
        // Several updates may pulse an event signal: each is an update the
        // event domains see, not only the final value.
        let several = queued.len() + flagged > 1;
        if several {
            self.event_values(executor.backend(), &mut round.before);
            round.transitions.clear();
        }
        self.publish_queued(executor, round, &queued, several, false)?;
        // Keep the queue's storage for the next time slot.
        if self.process_state.nba_queue.is_empty() {
            queued.clear();
            self.process_state.nba_queue = queued;
        }
        if flagged > 0 {
            self.publish_flagged(executor, round, false, several)?;
        }
        if several {
            let transitions = std::mem::take(&mut round.transitions);
            self.mark_occurrences(executor.backend_mut(), round, &transitions);
            round.transitions = transitions;
            round.transitions.clear();
        }
        round.track_stable_edges = true;
        Ok(true)
    }

    /// Publish the nonblocking assignments of program processes (the Re-NBA
    /// region, IEEE 1800-2023 4.4.2.8): the queued ones in issue order, then
    /// the flagged ones. Like the writes of a process run, each is recorded
    /// in `round.transitions` for the caller to settle. Returns whether any
    /// was published.
    pub(super) fn publish_re_nba<E>(
        &mut self,
        executor: &mut E,
        round: &mut Round,
    ) -> Result<bool, Halt>
    where
        E: SimulationExecutor<Backend = B>,
    {
        let observing = !self.process_state.nba_observers.is_empty();
        if observing {
            self.capture_flagged(executor.backend_mut(), true)?;
        }
        let any_flagged = !observing && !self.model.flagged_processes.is_empty() && {
            let backend = executor.backend();
            self.model
                .program_processes
                .iter()
                .flat_map(|&process| &self.model.processes[process].nba_sites)
                .filter_map(|site| site.pending)
                .any(|pending| backend.get_as::<u8>(pending) != 0)
        };
        if self.process_state.re_nba_queue.is_empty() && !any_flagged {
            return Ok(false);
        }
        self.event_values(executor.backend(), &mut round.before);
        let mut queued = std::mem::take(&mut self.process_state.re_nba_queue);
        self.publish_queued(executor, round, &queued, true, true)?;
        // Keep the queue's storage for the next time slot.
        if self.process_state.re_nba_queue.is_empty() {
            queued.clear();
            self.process_state.re_nba_queue = queued;
        }
        if any_flagged {
            self.publish_flagged(executor, round, true, true)?;
        }
        Ok(true)
    }

    /// Publish `queued` in issue order, recording the transitions of each in
    /// `round.transitions` if `record`.
    fn publish_queued<E>(
        &mut self,
        executor: &mut E,
        round: &mut Round,
        queued: &[NbaUpdate],
        record: bool,
        reactive: bool,
    ) -> Result<(), Halt>
    where
        E: SimulationExecutor<Backend = B>,
    {
        // Static waits only read shared storage. In the ordinary NBA region
        // a queued write then cannot affect other source bytes unless it
        // also updates a counter or runs an observer.
        let indexed = record
            && !reactive
            && !self.shows_updates
            && self.model.processes.len() == self.kernel_count
            && self.model.scalar_events.is_some()
            && self.process_state.nba_events.is_empty()
            && self.process_state.nba_observers.is_empty();
        // Compare only in the indexed region. It has no intervening
        // host callbacks or event triggers. In particular, do this at
        // publication, after every preceding update of the same bits.
        let compare = indexed
            && self.model.event_sources.is_some()
            && self.four_state
            && executor.backend().layout().trace.is_none()
            && executor.backend().layout().settle.is_none();
        for update in queued {
            if compare && {
                let state = crate::timing::StateView::new(executor.backend());
                update.unchanged(|offset| state.word_at(offset))
            } {
                // An earlier producer may have changed the target since
                // a waiter last sampled it. Preserve this observation point.
                if !self.process_state.waiters.is_empty() {
                    self.observe(executor.backend_mut(), Some(update.target))?;
                }
                continue;
            }
            let new = NbaValue::Queued(&update.value);
            self.publish_update(executor.backend_mut(), update, new)?;
            if !self.process_state.nba_observers.is_empty() {
                self.run_nba_observers(executor, reactive, update.target)?;
            }
            if record {
                let target = update.target;
                if indexed
                    && let Some(sources) = &self.model.event_sources
                    && !self.model.counted_by_offset.contains_key(&target.offset)
                    && !self.model.probes_by_offset.contains_key(&target.offset)
                    && !self.model.gated_writes.contains_key(&target.offset)
                    && sources
                        .overlapping(target, self.four_state)
                        .next()
                        .is_none()
                {
                    continue;
                }
                self.record_transitions(executor.backend(), round);
            }
        }
        Ok(())
    }

    /// Publish the flagged nonblocking sites of the program processes if
    /// `program`, otherwise of the design's, in declaration order, recording
    /// the transitions of each in `round.transitions` if `record`.
    fn publish_flagged<E>(
        &mut self,
        executor: &mut E,
        round: &mut Round,
        program: bool,
        record: bool,
    ) -> Result<(), Halt>
    where
        E: SimulationExecutor<Backend = B>,
    {
        for index in 0..self.model.flagged_processes.len() {
            let process = self.model.flagged_processes[index];
            if self.model.processes[process].program.is_some() != program {
                continue;
            }
            for site in 0..self.model.processes[process].nba_sites.len() {
                let backend = executor.backend_mut();
                let Some(pending) = self.model.processes[process].nba_sites[site].pending else {
                    continue;
                };
                if backend.get_as::<u8>(pending) == 0 {
                    continue;
                }
                backend.set(pending, 0u8);
                let site = &self.model.processes[process].nba_sites[site];
                let Some((lsb, width)) = site.range(backend) else {
                    continue;
                };
                let (target, value) = (site.target, site.value);
                if site.delay > 0 {
                    // A delayed update is queued for its due time, as a
                    // kernel's delayed nonblocking assignment is (IEEE
                    // 1800-2023 9.4.5, 10.4.2).
                    let time = self.scheduler.time.checked_add(site.delay).ok_or_else(|| {
                        Halt::Error(crate::SimulatorErrorCode::Runtime {
                            message: "nonblocking assignment delay overflows simulation time"
                                .into(),
                            signals: Vec::new(),
                        })
                    })?;
                    let update = NbaUpdate {
                        target,
                        lsb,
                        width,
                        value: read(backend, value),
                        string_index: None,
                        drive: false,
                        at_event: Default::default(),
                    };
                    self.process_state
                        .delayed_nba
                        .entry(time)
                        .or_default()
                        .push((program, update));
                    continue;
                }
                let update = NbaUpdate {
                    target,
                    lsb,
                    width,
                    value: Value::default(),
                    string_index: None,
                    drive: false,
                    at_event: Default::default(),
                };
                self.publish_update(backend, &update, NbaValue::Staged(value))?;
                if record {
                    self.record_transitions(executor.backend(), round);
                }
            }
        }
        Ok(())
    }

    /// Write `update`, whose value is `new`, into its target. Merge each
    /// contiguous plane of a narrow scalar as a machine word.
    fn publish_update(
        &mut self,
        backend: &mut B,
        update: &NbaUpdate,
        new: NbaValue<'_>,
    ) -> Result<(), Halt> {
        let target = update.target;
        // Sample the RHS and subscript at issue, but the force controls
        // here. A #0 force (or release) can intervene in the Inactive region.
        let forced;
        let new = if let Some((enable, value)) = backend.nba_force(target) {
            let (enable, lsb) = update.window(enable);
            let all = (BigUint::from(1u8) << update.width) - 1u8;
            let mask = (read(backend, enable).0 >> lsb) & &all;
            if mask.bits() != 0 {
                let keep = all ^ &mask;
                let (value, lsb) = update.window(value);
                let override_bits = read(backend, value);
                let staged;
                let sampled = match new {
                    NbaValue::Queued(bits) => bits,
                    NbaValue::Staged(signal) => {
                        staged = read(backend, signal);
                        &staged
                    }
                };
                let merge =
                    |old: &BigUint, forced: BigUint| (old & &keep) | ((forced >> lsb) & &mask);
                forced = (
                    merge(&sampled.0, override_bits.0),
                    merge(&sampled.1, override_bits.1),
                );
                NbaValue::Queued(&forced)
            } else {
                new
            }
        } else {
            new
        };
        let character_value;
        let new = if let Some(index) = update.string_index {
            // The array element (if any) and the byte were captured at issue.
            // Other assignments may have replaced the string in the meantime.
            let handle = (&read(backend, target).0 >> update.lsb)
                .iter_u32_digits()
                .next()
                .unwrap_or(0);
            let byte = update.value.0.iter_u32_digits().next().unwrap_or(0) as u8;
            let heap = backend.heap_mut();
            let Some(&old) = usize::try_from(index)
                .ok()
                .and_then(|i| heap.string(handle).get(i))
            else {
                return Ok(());
            };
            if byte == 0 || old == byte {
                return Ok(());
            }
            use celox_heap::ops;
            let buffer = heap.call(ops::COPY, u64::from(handle), 0, 0);
            heap.call(ops::PUTC, buffer, index, u64::from(byte));
            let result = heap.call(ops::FREEZE, buffer, 0, 0);
            character_value = (result.into(), BigUint::default());
            NbaValue::Queued(&character_value)
        } else {
            new
        };
        if self.four_state
            && target.is_4state
            && target.array_layout.is_none()
            && target.width <= 64
            && update.width != 0
            && update.lsb + update.width <= target.width
        {
            let state = crate::timing::StateView::new(backend);
            let words = match new {
                NbaValue::Queued(value) => Some((
                    value.0.iter_u64_digits().next().unwrap_or(0),
                    value.1.iter_u64_digits().next().unwrap_or(0),
                )),
                NbaValue::Staged(signal) => state.plane_words(signal),
            };
            if let Some((value, mask)) = words
                && let Some(old) = state.plane_words(target)
            {
                let value = update.merge_narrow(old.0, value);
                let mask = update.merge_narrow(old.1, mask);
                return self.write_signal(backend, target, |backend| {
                    backend.set_four_state_word(target, value, mask)
                });
            }
        }
        let narrow = |signal: SignalRef| {
            signal.width <= 64
                && signal.array_layout.is_none()
                && !(self.four_state && signal.is_4state)
        };
        let inside = update.lsb + update.width <= target.width && narrow(target);
        let new = match new {
            NbaValue::Queued(value) if inside => Ok(value.0.iter_u64_digits().next().unwrap_or(0)),
            NbaValue::Staged(value) if inside && narrow(value) => Ok(backend.get_as::<u64>(value)),
            NbaValue::Queued(value) => Err(value.clone()),
            NbaValue::Staged(value) => Err(read(backend, value)),
        };
        match new {
            Ok(new) => {
                let all = low_bits(target.width);
                let old = backend.get_as::<u64>(target) & all;
                let merged = update.merge_narrow(old, new);
                self.write_signal(backend, target, |backend| backend.set(target, merged))?;
            }
            Err(value) => {
                let (part, lsb) = update.array_window();
                let merged = NbaUpdate {
                    value,
                    target: part,
                    lsb,
                    width: update.width,
                    string_index: update.string_index,
                    drive: update.drive,
                    at_event: BigUint::default(),
                }
                .merge_into(&read(backend, part));
                self.write_signal(backend, target, |backend| {
                    if target.is_4state {
                        backend.set_four_state(part, merged.0, merged.1);
                    } else {
                        backend.set_wide(part, merged.0);
                    }
                })?;
            }
        }
        Ok(())
    }
}

impl crate::timing::NbaBatch<'_> {
    /// The next invocation resumes after the last successful issue.
    /// On a budget overrun the scheduler must charge the extra issue
    /// before attempting that resumption.
    pub fn invocations(&self) -> u64 {
        self.issued.min(self.remaining).saturating_add(1)
    }

    /// Snapshot the operands now, including a dynamic position. A
    /// zero-width write still consumes one kernel return.
    pub fn issue<B: SimBackend>(
        &mut self,
        backend: &B,
        site: usize,
    ) -> Result<bool, crate::SimulatorErrorCode> {
        let refs = self
            .sites
            .get(site)
            .ok_or(crate::SimulatorErrorCode::InternalError)?;
        if let Some((lsb, width)) = refs.range(backend) {
            self.queue.push(NbaUpdate {
                target: refs.target,
                lsb,
                width,
                value: read(backend, refs.value),
                string_index: None,
                drive: false,
                at_event: BigUint::default(),
            });
        }
        self.issued = self.issued.saturating_add(1);
        Ok(self.issued <= self.remaining)
    }
}

impl NbaSiteRefs {
    /// The bit position and the number of bits the site writes now, or
    /// `None` when it writes nothing.
    fn range<B: SimBackend>(&self, backend: &B) -> Option<(usize, usize)> {
        let Some(position) = self.position else {
            return Some((self.lsb, self.width));
        };
        let width = backend.get_as::<u64>(position.width) as usize;
        let offset = backend.get_as::<u64>(position.offset) as usize;
        (width != 0).then(|| (self.lsb + offset, width.min(self.width)))
    }
}

/// The value of a nonblocking update: queued, or staged in a site's value
/// object.
enum NbaValue<'a> {
    Queued(&'a Value),
    Staged(SignalRef),
}

/// The low `width` bits of a `u64`, for `width` up to 64.
fn low_bits(width: usize) -> u64 {
    u64::MAX >> (64 - width)
}

/// The working and sparse working state: the next-state values of
/// evaluated but unpublished flip-flop domains.
pub(super) fn working_image<B: SimBackend>(backend: &B) -> Vec<u8> {
    let layout = backend.layout();
    let range = layout.working_base_offset..layout.triggered_bits_offset;
    let (ptr, len) = backend.memory_as_ptr();
    assert!(range.end <= len, "working state exceeds the memory image");
    // Safety: the backend exposes `len` readable bytes at `ptr`.
    let memory = unsafe { std::slice::from_raw_parts(ptr, len) };
    memory[range].to_vec()
}

pub(super) fn restore_working_image<B: SimBackend>(backend: &mut B, image: &[u8]) {
    let offset = backend.layout().working_base_offset;
    backend.write_memory(offset, image);
}

/// A nonblocking assignment waiting for the NBA region.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct NbaUpdate {
    pub target: SignalRef,
    /// Bit position of the assigned range in the target.
    pub lsb: usize,
    pub width: usize,
    pub value: Value,
    /// If present, the low byte of the value replaces this character at publication.
    #[serde(default)]
    pub string_index: Option<u64>,
    /// A synchronous drive (IEEE 1800-2023 14.16): of the drives of the
    /// same bits that mature in one Re-NBA region, only the last is driven
    /// (14.16.2).
    #[serde(default)]
    pub drive: bool,
    /// The bits of a drive whose value a drive executed at its clocking
    /// event gave, relative to `lsb`; the other bits come from drives
    /// executed before the event, which are earlier than any executed at it
    /// (14.16.2). Only drives that mature together are merged, all queued
    /// in one time slot, so a state file, saved between slots, has no use
    /// for it.
    #[serde(skip)]
    pub at_event: BigUint,
}

/// `update` with the queued synchronous drives of `queue` that drive some
/// of its bits taken out of the queue and merged with it: of the drives of
/// a bit that mature together only the last one executed is driven (IEEE
/// 1800-2023 14.16.2), and the bits of an earlier drive that `update`
/// leaves alone are still driven. The queued drives of a target drive
/// disjoint bits, so each bit `update` shares with one comes from `update`
/// itself.
fn coalesce_drives<T>(
    queue: &mut Vec<T>,
    mut update: NbaUpdate,
    update_of: impl Fn(&T) -> &NbaUpdate,
) -> NbaUpdate {
    if !update.drive {
        return update;
    }
    while let Some(index) = queue
        .iter()
        .position(|queued| update_of(queued).drives_bits_of(&update))
    {
        let earlier = queue.remove(index);
        update = update_of(&earlier).under(&update);
    }
    update
}

impl NbaUpdate {
    /// Whether `self` and `other` are drives of some of the same bits.
    fn drives_bits_of(&self, other: &Self) -> bool {
        self.drive
            && other.drive
            && self.target == other.target
            && self.lsb < other.lsb + other.width
            && other.lsb < self.lsb + self.width
    }

    /// The drive of the bits of the queued `self` and of the overlapping
    /// `later`, with the value of `later` where both drive a bit, but where
    /// `self` has the value of a drive executed at the clocking event and
    /// `later` one executed before it.
    fn under(&self, later: &Self) -> Self {
        let lsb = self.lsb.min(later.lsb);
        let width = (self.lsb + self.width).max(later.lsb + later.width) - lsb;
        let all = (BigUint::from(1u8) << width) - 1u8;
        let place = |update: &Self, bits: &BigUint| {
            let offset = update.lsb - lsb;
            let range = ((BigUint::from(1u8) << update.width) - 1u8) << offset;
            (range.clone(), (bits << offset) & range)
        };
        let (_, earlier_at_event) = place(self, &self.at_event);
        let (range, later_at_event) = place(later, &later.at_event);
        let taken = &range & (&later_at_event | (&all ^ &earlier_at_event));
        let kept = &all ^ &taken;
        let plane = |old: &BigUint, new: &BigUint| {
            ((old << (self.lsb - lsb)) & &kept) | ((new << (later.lsb - lsb)) & &taken)
        };
        Self {
            target: later.target,
            lsb,
            width,
            value: (
                plane(&self.value.0, &later.value.0),
                plane(&self.value.1, &later.value.1),
            ),
            string_index: None,
            drive: true,
            at_event: (earlier_at_event & &kept) | (later_at_event & &taken),
        }
    }

    // Compare both planes of a packed slice, or a slice contained in
    // one unpacked element. Padding and neighboring bits are irrelevant.
    // A word past the end of the image or a slice spanning two elements
    // needs the full publication path.
    fn unchanged(&self, word_at: impl Fn(usize) -> Option<u64>) -> bool {
        if !self.target.is_4state
            || self.string_index.is_some()
            || self.drive
            || !(1..=64).contains(&self.width)
            || self
                .lsb
                .checked_add(self.width)
                .is_none_or(|end| end > self.target.width)
        {
            return false;
        }
        let (base, lsb, stride) = match self.target.array_layout {
            Some(array) if array.element_width != 0 => {
                let lsb = self.lsb % array.element_width;
                if lsb + self.width > array.element_width {
                    return false;
                }
                (
                    self.target.offset + self.lsb / array.element_width * array.element_stride,
                    lsb,
                    array.plane_size,
                )
            }
            Some(_) => return false,
            None => (self.target.offset, self.lsb, self.target.width.div_ceil(8)),
        };
        let shift = lsb % 8;
        if shift + self.width > 64 {
            return false;
        }
        let addr = base + lsb / 8;
        let same = |offset, word: &BigUint| {
            word_at(offset).is_some_and(|old| {
                ((old >> shift) ^ word.iter_u64_digits().next().unwrap_or(0)) & low_bits(self.width)
                    == 0
            })
        };
        same(addr, &self.value.0) && same(addr + stride, &self.value.1)
    }

    // Keep the original plane distance so the mask of a selected element
    // stays in the same place. Event observation still uses the full signal.
    fn array_window(&self) -> (SignalRef, usize) {
        self.window(self.target)
    }

    fn window(&self, mut part: SignalRef) -> (SignalRef, usize) {
        let Some(mut layout) = part.array_layout else {
            return (part, self.lsb);
        };
        let end = self.lsb.saturating_add(self.width);
        if self.width == 0 || end > part.width {
            return (part, self.lsb);
        }
        let first = self.lsb / layout.element_width;
        let last = end.div_ceil(layout.element_width);
        part.offset += first * layout.element_stride;
        layout.element_count = last - first;
        part.width = layout.element_count * layout.element_width;
        part.array_layout = Some(layout);
        (part, self.lsb % layout.element_width)
    }

    /// Write the update into the target's value.
    pub fn merge_into(&self, target: &Value) -> Value {
        let width = self.target.width;
        let range = ((BigUint::from(1u8) << self.width) - 1u8) << self.lsb;
        let all = (BigUint::from(1u8) << width) - 1u8;
        let keep = &all ^ (&range & &all);
        let place =
            |old: &BigUint, new: &BigUint| ((old & &keep) | ((new << self.lsb) & &range)) & &all;
        (
            place(&target.0, &self.value.0),
            place(&target.1, &self.value.1),
        )
    }

    /// Apply [`Self::merge_into`] to one plane of a target of at most 64 bits.
    fn merge_narrow(&self, old: u64, new: u64) -> u64 {
        let all = low_bits(self.target.width);
        let range = (low_bits(self.width) << self.lsb) & all;
        ((old & !range) | ((new << self.lsb) & range)) & all
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unchanged_queued_slices_use_the_published_data_and_mask() {
        let mut update = NbaUpdate {
            target: SignalRef {
                offset: 3,
                width: 96,
                is_4state: true,
                array_layout: None,
            },
            lsb: 16,
            width: 64,
            value: (0x8000_0000_0000_0001u64.into(), (1u64 << 62).into()),
            string_index: None,
            drive: false,
            at_event: Default::default(),
        };
        let mut bytes = [0xff; 48];
        let same = |update: &NbaUpdate, bytes: &[u8]| {
            update.unchanged(|i| Some(u64::from_le_bytes(*bytes.get(i..)?.first_chunk()?)))
        };
        // Publish a first write, then a second to the same range. Even
        // a change confined to the unknown plane must be published.
        assert!(!same(&update, &bytes));
        bytes[5..13].copy_from_slice(&0x8000_0000_0000_0001u64.to_le_bytes());
        bytes[17..25].copy_from_slice(&(1u64 << 62).to_le_bytes());
        assert!(same(&update, &bytes));
        assert!(!same(&update, &bytes[..24]));
        bytes[24] ^= 0x40;
        assert!(!same(&update, &bytes));
        bytes[24] ^= 0x40;
        bytes[12] ^= 0x80;
        assert!(!same(&update, &bytes));

        // The third 11-bit element starts at byte 7 and its mask at
        // byte 23. The other bits of each byte deliberately differ.
        update.target.width = 44;
        update.target.array_layout = Some(crate::SignalArrayLayout {
            element_count: 4,
            element_width: 11,
            element_stride: 2,
            plane_size: 16,
        });
        update.lsb = 22 + 6;
        update.width = 5;
        update.value = (0b10110u8.into(), 0b11001u8.into());
        bytes[7..9].copy_from_slice(&((0b10110u16 << 6) | 0x3f).to_le_bytes());
        bytes[23..25].copy_from_slice(&((0b11001u16 << 6) | 0xf800).to_le_bytes());
        assert!(same(&update, &bytes));
        bytes[23] ^= 0x40;
        assert!(!same(&update, &bytes));
        update.width = 6;
        assert!(!update.unchanged(|_| panic!("cross-element read")));
        update.width = 0;
        assert!(!update.unchanged(|_| panic!("empty range")));
        update.width = 1;
        update.string_index = Some(0);
        assert!(!update.unchanged(|_| panic!("string character")));
    }

    #[test]
    fn narrow_array_publication_matches_full_plane_merge() {
        let array = crate::SignalArrayLayout {
            element_count: 9,
            element_width: 11,
            element_stride: 2,
            plane_size: 24,
        };
        let target = SignalRef {
            offset: 4,
            width: 99,
            is_4state: true,
            array_layout: Some(array),
        };
        let mut bytes = [0xa5; 52];
        for (lsb, width) in [(0, 1), (10, 2), (44, 11), (37, 31), (98, 1)] {
            let update = NbaUpdate {
                target,
                lsb,
                width,
                value: (0x12345678u32.into(), 0x55aau32.into()),
                string_index: None,
                drive: false,
                at_event: Default::default(),
            };
            let read = |bytes: &[u8], signal: SignalRef| {
                let layout = signal.array_layout.unwrap();
                (
                    layout.gather(&bytes[signal.offset..]),
                    layout.gather(&bytes[signal.offset + layout.plane_size..]),
                )
            };
            let expected = update.merge_into(&read(&bytes, target));
            let (part, lsb) = update.array_window();
            let layout = part.array_layout.unwrap();
            assert!(part.width < target.width);
            let (data, mask) = NbaUpdate {
                target: part,
                lsb,
                ..update
            }
            .merge_into(&read(&bytes, part));
            layout.scatter(&mut bytes[part.offset..], &data);
            layout.scatter(&mut bytes[part.offset + layout.plane_size..], &mask);
            assert_eq!(read(&bytes, target), expected);
        }
    }

    #[test]
    fn narrow_merges_match_wide_merges() {
        let patterns = [0u64, u64::MAX, 0xa5a5_5a5a_0f0f_f0f0, 0x8000_0000_0000_0001];
        for target_width in [1, 7, 8, 9, 16, 33, 63, 64] {
            for lsb in 0..target_width {
                for width in 1..=target_width - lsb {
                    for (old, new) in patterns.iter().zip(patterns.iter().rev()) {
                        let all = low_bits(target_width);
                        let update = NbaUpdate {
                            target: SignalRef {
                                offset: 0,
                                width: target_width,
                                is_4state: false,
                                array_layout: None,
                            },
                            lsb,
                            width,
                            value: (BigUint::from(new & low_bits(width)), BigUint::default()),
                            string_index: None,
                            drive: false,
                            at_event: Default::default(),
                        };
                        let wide =
                            update.merge_into(&(BigUint::from(old & all), BigUint::default()));
                        assert_eq!(
                            BigUint::from(update.merge_narrow(old & all, *new)),
                            wide.0,
                            "target {target_width}, lsb {lsb}, width {width}"
                        );
                    }
                }
            }
        }
    }
}
