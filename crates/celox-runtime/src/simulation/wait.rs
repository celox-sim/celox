//! Waiting processes: registering waits and testing them against writes.

use celox_design::CounterKind;

use super::{SimulationState, ready::Queues};
mod compact;
use crate::{
    SignalSlot, SimulatorErrorCode, TermRefs,
    backend::SimBackend,
    timing::{
        GateCounterRefs, GateRefs, GatedWriteRefs, Halt, ProcessRefs, ProcessState, StateView,
        Value, copy_planes, encode_planes, occurs, planes, planes_equal, planes_occur, read,
        write_gated,
    },
};
use compact::{CompactSite, CompactTerm};

impl<B: SimBackend> SimulationState<B> {
    pub(super) fn site_error(process: usize, site: usize) -> Halt {
        Halt::Error(SimulatorErrorCode::Runtime {
            message: format!("process {process} reported unknown site {site}"),
            signals: Vec::new(),
        })
    }

    /// Resensitize an event wait after process suspension. A saved expression
    /// slot may predate changes to shared automatic operands, so recompute the
    /// relevant pure probes before taking the new baselines (9.7).
    pub(super) fn rearm_waiter(
        &mut self,
        backend: &mut B,
        process: usize,
        site: usize,
    ) -> Result<(), Halt> {
        let refs = &self.model.processes[process];
        let terms = refs
            .wait_sites
            .get(site)
            .ok_or_else(|| Self::site_error(process, site))?;
        if let Some(frame) = &refs.frame {
            for probe in &frame.event_probes {
                if terms.iter().any(|term| term.signal == probe.result) {
                    let value = super::activation::event_probe(
                        &mut self.probe_storage,
                        backend,
                        refs,
                        &self.process_state.activations[process],
                        &self.process_state.cells,
                        probe,
                    )?;
                    backend.set_four_state(probe.result, value.0, value.1);
                }
            }
        }
        self.register_waiter(backend, process, site)
    }

    /// Process `process` waits at its wait site `site`: remember what each
    /// term compares against from now on.
    pub(super) fn register_waiter(
        &mut self,
        backend: &mut B,
        process: usize,
        site: usize,
    ) -> Result<(), Halt> {
        self.arm_waiter(backend, process, site, false)
    }

    pub(super) fn arm_waiter(
        &mut self,
        backend: &mut B,
        process: usize,
        site: usize,
        pending: bool,
    ) -> Result<(), Halt> {
        let terms = self.model.processes[process]
            .wait_sites
            .get(site)
            .ok_or_else(|| Self::site_error(process, site))?;
        if let Some(activation) = self.process_state.activations.get_mut(process) {
            activation.control.named_match = false;
        }
        if terms.first().is_some_and(|t| t.sampled) {
            self.sampled_waiters.insert(process);
        }
        // A tracked writer will report every subsequent write, including
        // a return to the old value. A snapshot comparison can miss that
        // return when the waiter rearmed between scans.
        if !self.wait_scan.tracked {
            self.wait_scan.mark(process);
        }
        // Reuse a baseline only for the same compact, single-site root.
        // Clear the terms here, never on observation. A hit can short-
        // circuit the scan and the body may write more terms before rearm.
        let changed = if self.wait_scan.tracked
            && site == 0
            && self.model.processes.len() == self.kernel_count
            && (4..=64).contains(&terms.len())
            && self.wait_scan.compact.get(process).is_some_and(|c| c.valid)
        {
            backend.take_wait_terms(process)
        } else {
            u64::MAX
        };
        let state = StateView::new(backend);
        // Spawned activations use the general walker, which may have
        // advanced a baseline without updating this cache.
        if self.model.processes.len() == self.kernel_count
            && let Some(c) = self.wait_scan.compact.get_mut(process)
        {
            // While armed, the cache and the checkpoint baselines describe
            // the same bytes. A new site or a host replay breaks that link.
            let waiters = &mut self.process_state.waiters;
            if site == 0
                && !c.terms.is_empty()
                && let Some(w) = waiters.slots.get_mut(process)
                && w.site == 0
                && w.baselines.len() == c.terms.len()
                && CompactTerm::rearm(&mut c.terms, &state, &mut w.baselines, c.valid, changed)
            {
                c.valid = true;
                waiters.register_site(process, c.driven, c.combinational, |_| {});
                return Ok(());
            }
            c.valid = false;
        }
        let driven = terms.iter().any(|term| term.driven);
        let combinational = terms.iter().any(|term| term.combinational);
        let gates = &self.model.wait_gates;
        let frame = &self.model.processes[process].frame;
        self.process_state
            .waiters
            .register_site(process, driven, combinational, |waiter| {
                // Re-arming at the same site reuses the baselines' storage.
                let reuse = waiter.site == site && waiter.baselines.len() == terms.len();
                waiter.site = site;
                if !reuse {
                    waiter.baselines.clear();
                    waiter
                        .baselines
                        .extend(terms.iter().map(|_| Baseline::Value(Value::default())));
                }
                for (term, baseline) in terms.iter().zip(&mut waiter.baselines) {
                    // Rechecking the same event expression takes a fresh
                    // value sample, but retains every original event handle.
                    if term.named && pending && reuse {
                        continue;
                    }
                    if term.named
                        || frame.as_ref().is_some_and(|frame| {
                            frame.locals.contains(&term.signal)
                                || frame.private.contains(&term.signal)
                        })
                    {
                        *baseline = Baseline::Value(read(backend, term.signal));
                        continue;
                    }
                    match term.counter {
                        Some(counter) => {
                            let seen = backend.get_as(counter);
                            match planes(backend, term.signal) {
                                Some(image) => {
                                    if let Baseline::RawCounter { seen: last, raw } = baseline {
                                        *last = seen;
                                        copy_planes(raw, image, term.signal.width);
                                    } else {
                                        let mut raw = Vec::with_capacity(image.len());
                                        copy_planes(&mut raw, image, term.signal.width);
                                        *baseline = Baseline::RawCounter { seen, raw };
                                    }
                                }
                                None => {
                                    *baseline = Baseline::Counter {
                                        seen,
                                        value: read(backend, term.signal),
                                    }
                                }
                            }
                        }
                        None => match planes(backend, term.signal) {
                            Some(image) => {
                                if let Baseline::Raw(raw) = baseline {
                                    copy_planes(raw, image, term.signal.width);
                                } else {
                                    let mut raw = Vec::with_capacity(image.len());
                                    copy_planes(&mut raw, image, term.signal.width);
                                    *baseline = Baseline::Raw(raw);
                                }
                            }
                            None => *baseline = Baseline::Value(read(backend, term.signal)),
                        },
                    }
                }
                let kernel = self
                    .process_state
                    .activations
                    .get(process)
                    .map_or(process, |a| a.kernel);
                let gates = gates.get(kernel).map_or(&[][..], |sites| &sites[site]);
                for (index, gate) in gates.iter().enumerate() {
                    if let Some(GateRefs {
                        counters: Some(counters),
                        ..
                    }) = gate
                    {
                        let signal = terms[index].signal;
                        let image = planes(backend, signal).expect("a plain signal");
                        let mut raw = Vec::with_capacity(image.len());
                        copy_planes(&mut raw, image, signal.width);
                        waiter.baselines[index] = Baseline::Gated {
                            gated: backend.get_as(counters.gated),
                            all: backend.get_as(counters.all),
                            raw,
                        };
                    }
                }
            });
        Ok(())
    }

    /// Write `signal` on behalf of the runtime, counting a counted signal's
    /// occurrences and showing the value to the waits on it.
    #[inline]
    pub(super) fn write_signal(
        &mut self,
        backend: &mut B,
        signal: SignalSlot,
        write: impl FnOnce(&mut B),
    ) -> Result<(), Halt> {
        if self.model.counted.is_empty()
            && self.model.probes_by_offset.is_empty()
            && self.process_state.waiters.is_empty()
        {
            write(backend);
            return Ok(());
        }
        let counted = self.model.counted_by_offset.get(&signal.offset).copied();
        let probes = self.model.probes_by_offset.get(&signal.offset);
        if counted.is_none() && probes.is_none() {
            if !self.model.gated_writes.is_empty()
                && let Some(gated) = self.model.gated_writes.get(&signal.offset)
            {
                write_gated(backend, signal, gated, write);
            } else {
                write(backend);
            }
        } else {
            let old = read(backend, signal);
            write(backend);
            let new = read(backend, signal);
            if let Some(counted) = counted {
                self.model.counted[counted].refs.bump(backend, &old, &new);
            }
            for term in self
                .model
                .gated_writes
                .get(&signal.offset)
                .into_iter()
                .flatten()
            {
                term.bump(backend, &old, &new);
            }
            // One counter can observe several ranges of the signal; a write
            // is one occurrence.
            let mut bumped: Vec<SignalSlot> = Vec::new();
            for probe in probes.into_iter().flatten() {
                if !bumped.contains(&probe.counter) && probe.changed(&old, &new) {
                    probe.bump(backend);
                    bumped.push(probe.counter);
                }
            }
        }
        if !self.process_state.waiters.is_empty() {
            self.observe(backend, Some(signal))?;
        }
        Ok(())
    }

    /// Observe writes before or after combinational settling. Ungated
    /// designs monomorphize away every gate lookup.
    pub(super) fn observe(
        &mut self,
        backend: &mut B,
        only: Option<SignalSlot>,
    ) -> Result<(), Halt> {
        self.observe_waits(backend, only, false, false, None)
    }
    pub(super) fn observe_settled(&mut self, backend: &mut B) -> Result<(), Halt> {
        self.observe_waits(backend, None, false, true, None)
    }
    pub(super) fn observe_driven(&mut self, backend: &mut B) -> Result<(), Halt> {
        if self.process_state.waiters.none_driven() {
            return Ok(());
        }
        self.observe_waits(backend, None, true, true, None)
    }
    pub(super) fn observe_driven_unsettled(&mut self, backend: &mut B) -> Result<(), Halt> {
        self.observe_process_writes(backend, None)
    }
    pub(super) fn observe_process_writes(
        &mut self,
        backend: &mut B,
        writer: Option<usize>,
    ) -> Result<(), Halt> {
        if self.process_state.waiters.none_driven() {
            return Ok(());
        }
        self.observe_waits(backend, None, true, false, writer)
    }
    #[inline]
    fn observe_waits(
        &mut self,
        backend: &mut B,
        only: Option<SignalSlot>,
        driven_only: bool,
        settled: bool,
        writer: Option<usize>,
    ) -> Result<(), Halt> {
        if let Some(index) = &self.model.waits_by_offset
            && self.model.processes.len() == self.kernel_count
        {
            // No spawned activations, gates or expression probes. Raw
            // baselines refer to shared storage, never activation cells.
            let listeners = writer.and_then(|id| self.model.wait_listeners[id].as_deref());
            let by_signal = if let Some(signal) = only {
                let Some(ids) = index.get(&signal.offset) else {
                    return Ok(());
                };
                Some(ids)
            } else if matches!(listeners, Some([])) {
                return Ok(());
            } else {
                None
            };
            if listeners.is_none() && only.is_none() {
                let tracked =
                    backend.take_wait_changes(&mut self.wait_scan.pending, self.kernel_count);
                if self.wait_scan.tracked && !tracked {
                    // The raw snapshot predates every tracked change. Even
                    // a return to that snapshot can be an edge for a waiter.
                    self.wait_scan.pending.fill(u64::MAX);
                }
                self.wait_scan.tracked = tracked;
                // Only a complete write barrier supersedes the raw scan
                // and its unconditional terms. Include changes carried
                // over from earlier partial and driven-only observations.
                if tracked
                    && self
                        .wait_scan
                        .pending
                        .iter()
                        .copied()
                        .fold(0, |bits, word| bits | word)
                        == 0
                {
                    return Ok(());
                }
            }
            let state = StateView::new(&*backend);
            let processes = &self.model.processes;
            let ProcessState {
                waiters,
                activations,
                ..
            } = &mut self.process_state;
            let keep = |id: usize, waiter: &mut Waiter, compact: &mut CompactSite, mask: u64| {
                let refs = &processes[id];
                if only.is_none() && waiter.site == 0 && compact.valid {
                    return !CompactTerm::matches(
                        &mut compact.terms,
                        &state,
                        &mut waiter.baselines,
                        driven_only,
                        mask,
                    );
                }
                compact.valid = false;
                for (term, baseline) in refs.wait_sites[waiter.site]
                    .iter()
                    .zip(&mut waiter.baselines)
                {
                    if term.named
                        || (driven_only && !term.driven)
                        || only.is_some_and(|signal| signal != term.signal)
                    {
                        continue;
                    }
                    if Self::occurred(&state, backend, term, baseline) {
                        return false;
                    }
                }
                true
            };
            let mut wake = |id: usize| {
                if let Some(activation) = activations.get_mut(id) {
                    activation.control.named_match = false;
                }
                wake_in_region(processes, &mut self.queues, id);
            };
            if listeners.is_some() || only.is_some() {
                let mut observe = |id: usize, mask: u64| {
                    if waiters.waiting.get(id) == Some(&true) {
                        if keep(
                            id,
                            &mut waiters.slots[id],
                            &mut self.wait_scan.compact[id],
                            mask,
                        ) {
                            // A partial check can advance a baseline even if
                            // the signal changes back before the next scan.
                            self.wait_scan.mark(id);
                        } else {
                            wake(id);
                            waiters.remove(id);
                        }
                    }
                };
                if let Some(ids) = by_signal {
                    for &id in ids {
                        observe(id, u64::MAX);
                    }
                } else if let Some(listeners) = listeners {
                    for listener in listeners {
                        observe(listener.process, listener.terms);
                    }
                }
            } else {
                let changes = if self.wait_scan.tracked {
                    backend.wait_term_changes()
                } else {
                    &[]
                };
                self.wait_scan.visit(&state, driven_only, |id, compact| {
                    if waiters.waiting.get(id) == Some(&true)
                        && (!driven_only || waiters.driven[id])
                        && !keep(
                            id,
                            &mut waiters.slots[id],
                            compact,
                            if (4..=64).contains(&compact.terms.len()) {
                                changes.get(id).copied().unwrap_or(u64::MAX)
                            } else {
                                u64::MAX
                            },
                        )
                    {
                        wake(id);
                        waiters.remove(id);
                    }
                });
            }
            return Ok(());
        }
        if self.model.wait_gates.is_empty() {
            self.check_waits::<false>(backend, only, driven_only, settled, None)
        } else {
            self.check_waits::<true>(backend, only, driven_only, settled, None)
        }
    }

    pub(super) fn observe_named_event(&mut self, backend: &mut B, handle: u32) -> Result<(), Halt> {
        if self.model.has_named_waits {
            self.check_waits::<true>(backend, None, false, true, Some(handle))?;
        }
        Ok(())
    }

    fn check_waits<const GATED: bool>(
        &mut self,
        backend: &mut B,
        only: Option<SignalSlot>,
        driven_only: bool,
        settled: bool,
        named: Option<u32>,
    ) -> Result<(), Halt> {
        let processes = &self.model.processes;
        let ProcessState {
            waiters,
            activations,
            cells,
            ..
        } = &mut self.process_state;
        let all_gates = &self.model.wait_gates;
        let mut error = None;
        waiters.retain_for_trigger(driven_only, named, |process, waiter| {
            if error.is_some() {
                return true;
            }
            let terms = &processes[process].wait_sites[waiter.site];
            let mut wake = false;
            for (index, term) in terms.iter().enumerate() {
                if term.named != named.is_some() {
                    continue;
                }
                if let Some(handle) = named {
                    let Baseline::Value((saved, _)) = &waiter.baselines[index] else {
                        unreachable!("named-event handle baseline")
                    };
                    if saved.iter_u32_digits().next().unwrap_or(0) != handle {
                        continue;
                    }
                }
                let gate = if GATED {
                    let kernel = activations.get(process).map_or(process, |a| a.kernel);
                    all_gates
                        .get(kernel)
                        .and_then(|sites| sites.get(waiter.site))
                        .and_then(|gates| gates.get(index))
                        .copied()
                        .flatten()
                } else {
                    None
                };
                if let Some(gate) = gate {
                    if let Some(counters) = gate.counters {
                        if only.is_some_and(|signal| signal != term.signal)
                            || (driven_only && !term.driven)
                        {
                            continue;
                        }
                        let state = StateView::new(&*backend);
                        wake |= Self::gated_occurred(
                            &state,
                            backend,
                            term,
                            gate.signal,
                            counters,
                            &mut waiter.baselines[index],
                        );
                        continue;
                    }
                    if !settled && !gate.at_write {
                        continue;
                    }
                }
                let gate_holds = match gate {
                    None => true,
                    Some(gate) => {
                        let probe = processes[process].frame.as_ref().and_then(|frame| {
                            frame
                                .event_probes
                                .iter()
                                .find(|probe| probe.result == gate.signal)
                        });
                        let value = if let Some(probe) = probe {
                            match super::activation::event_probe(
                                &mut self.probe_storage,
                                backend,
                                &processes[process],
                                &activations[process],
                                cells,
                                probe,
                            ) {
                                Ok(value) => value,
                                Err(failure) => {
                                    error = Some(failure);
                                    return true;
                                }
                            }
                        } else {
                            super::activation::activation_value(
                                Some(&mut self.wait_scan.locals),
                                activations,
                                cells,
                                &processes[process],
                                process,
                                gate.signal,
                            )
                            .map(std::borrow::Cow::into_owned)
                            .unwrap_or_else(|| read(backend, gate.signal))
                        };
                        value.0.bit(0) && !value.1.bit(0)
                    }
                };
                if term.named {
                    wake |= gate_holds;
                    continue;
                }
                if let Some(probe) = processes[process].frame.as_ref().and_then(|frame| {
                    frame
                        .event_probes
                        .iter()
                        .find(|probe| probe.result == term.signal)
                }) {
                    if only.is_some_and(|signal| !probe.inputs.contains(&signal)) {
                        continue;
                    }
                    match super::activation::event_probe(
                        &mut self.probe_storage,
                        backend,
                        &processes[process],
                        &activations[process],
                        cells,
                        probe,
                    ) {
                        Ok(value) => {
                            let Baseline::Value(last) = &mut waiter.baselines[index] else {
                                error = Some(SimulatorErrorCode::InternalError.into());
                                return true;
                            };
                            wake |= occurs(term.kind, last, &value) & gate_holds;
                            *last = value;
                        }
                        Err(failure) => {
                            error = Some(failure);
                            return true;
                        }
                    }
                    continue;
                }
                let state = StateView::new(&*backend);
                if only.is_some_and(|signal| signal != term.signal) || (driven_only && !term.driven)
                {
                    continue;
                }
                let baseline = &mut waiter.baselines[index];
                if let Baseline::Value(last) = baseline
                    && let Some(value) = super::activation::activation_value(
                        Some(&mut self.wait_scan.locals),
                        activations,
                        cells,
                        &processes[process],
                        process,
                        term.signal,
                    )
                {
                    wake |= occurs(term.kind, last, &value) & gate_holds;
                    *last = value.into_owned();
                    continue;
                }
                let occurred = Self::occurred(&state, backend, term, baseline);
                wake |= occurred && gate_holds;
                if occurred
                    && !gate_holds
                    && let Some(counter) = term.counter
                {
                    if let Baseline::RawCounter { seen, .. } | Baseline::Counter { seen, .. } =
                        baseline
                    {
                        *seen = backend.get_as(counter);
                    }
                }
            }
            if wake {
                if let Some(activation) = activations.get_mut(process) {
                    activation.control.named_match = named.is_some();
                }
                wake_in_region(processes, &mut self.queues, process);
            }
            !wake
        });
        error.map_or(Ok(()), Err)
    }

    fn gated_occurred(
        state: &StateView<'_>,
        backend: &B,
        term: &TermRefs,
        gate: SignalSlot,
        counters: GateCounterRefs,
        baseline: &mut Baseline,
    ) -> bool {
        let now = state.planes(term.signal).expect("a plain signal");
        let all = state.counter(counters.all);
        baseline.normalize_gate(backend, term.signal, counters);
        let Baseline::Gated {
            gated,
            all: counted,
            raw,
        } = baseline
        else {
            unreachable!("converted above");
        };
        let changed = Self::advance(term.kind, raw, now, term.signal.width);
        let uncounted = changed && all == *counted;
        *counted = all;
        state.counter(counters.gated) != *gated
            || (uncounted && Self::gate_holds(state, backend, gate))
    }

    /// Whether `term` occurred since `baseline`, which becomes the current
    /// state: the body of [`Self::check_waits`] for one term.
    #[inline(always)]
    fn occurred(
        state: &StateView<'_>,
        backend: &B,
        term: &TermRefs,
        baseline: &mut Baseline,
    ) -> bool {
        // The common term: a plain signal no counter counts.
        if let Baseline::Raw(last) = baseline {
            let now = state.planes(term.signal).expect("a plain signal");
            return Self::advance(term.kind, last, now, term.signal.width);
        }
        let counted = |seen: u32| {
            term.counter
                .is_some_and(|counter| state.counter(counter) != seen)
        };
        match baseline {
            Baseline::RawCounter { seen, raw } => {
                let now = state.planes(term.signal).expect("a plain signal");
                let changed = Self::advance(term.kind, raw, now, term.signal.width);
                counted(*seen) || changed
            }
            Baseline::Counter { seen, value } => match state.planes(term.signal) {
                // A baseline loaded from a state file.
                Some(now) => {
                    let seen = *seen;
                    let mut raw = encode_planes(value, term.signal.width, now.len());
                    let changed = Self::advance(term.kind, &mut raw, now, term.signal.width);
                    *baseline = Baseline::RawCounter { seen, raw };
                    counted(seen) || changed
                }
                None => {
                    let now = read(backend, term.signal);
                    let changed = occurs(term.kind, value, &now);
                    *value = now;
                    counted(*seen) || changed
                }
            },
            Baseline::Raw(_) => unreachable!("tested above"),
            // Only gated terms with counters have it.
            Baseline::Gated { .. } => false,
            Baseline::Value(last) => match state.planes(term.signal) {
                // A baseline loaded from a state file.
                Some(now) => {
                    let mut raw = encode_planes(last, term.signal.width, now.len());
                    let hit = Self::advance(term.kind, &mut raw, now, term.signal.width);
                    *baseline = Baseline::Raw(raw);
                    hit
                }
                None => {
                    let now = read(backend, term.signal);
                    let hit = occurs(term.kind, last, &now);
                    *last = now;
                    hit
                }
            },
        }
    }

    /// Whether the least significant bit of `gate` is a known 1.
    fn gate_holds(state: &StateView<'_>, backend: &B, gate: SignalSlot) -> bool {
        state.gate_holds(gate).unwrap_or_else(|| {
            let (value, unknown) = read(backend, gate);
            value.bit(0) && !unknown.bit(0)
        })
    }

    /// Whether the change from the image `last` to `now` is an occurrence of
    /// `kind`; `last` becomes `now`.
    #[inline]
    fn advance(kind: CounterKind, last: &mut Vec<u8>, now: &[u8], width: usize) -> bool {
        if planes_equal(last, now, width) {
            return false;
        }
        let hit = kind == CounterKind::Changes || planes_occur(kind, last, now, width);
        copy_planes(last, now, width);
        hit
    }

    /// The host wrote gated signals between steps: with `raw`, in place,
    /// otherwise through tracked writes, which counted their occurrences.
    /// A raw change of a gated term's signal since its baseline counts as
    /// one write, judging the gate as the writes left it. Either way the
    /// baseline (the signal's planes and the counter of all occurrences)
    /// becomes the current state, so the check that follows judges only
    /// later changes, and checkpoints and state files keep it.
    pub fn note_gated_host_writes(&mut self, backend: &mut B, raw: bool) {
        if self.model.wait_gates.is_empty() {
            return;
        }
        let processes = &self.model.processes;
        let gates = &self.model.wait_gates;
        for (process, waiter) in self.process_state.waiters.iter_mut() {
            let kernel = self
                .process_state
                .activations
                .get(process)
                .map_or(process, |a| a.kernel);
            let Some(gates) = gates.get(kernel).and_then(|sites| sites.get(waiter.site)) else {
                continue;
            };
            for (index, gate) in gates.iter().enumerate() {
                let Some(GateRefs {
                    signal: gate,
                    counters: Some(counters),
                    ..
                }) = *gate
                else {
                    continue;
                };
                let term = processes[process].wait_sites[waiter.site][index];
                let Baseline::Gated { all, raw: last, .. } = &mut waiter.baselines[index] else {
                    continue;
                };
                let Some(now) = planes(backend, term.signal).map(<[u8]>::to_vec) else {
                    continue;
                };
                if raw && planes_occur(term.kind, last, &now, term.signal.width) {
                    let refs = GatedWriteRefs {
                        signal: term.signal,
                        kind: term.kind,
                        gate,
                        counters,
                    };
                    refs.count(backend);
                }
                copy_planes(last, &now, term.signal.width);
                *all = backend.get_as(counters.all);
            }
        }
    }

    /// Show the waits one value the host wrote to `signal`.
    pub(super) fn observe_host_write(&mut self, signal: SignalSlot, value: &Value) {
        // A host can supply intermediate values without a scan. They
        // advance the saved baseline outside of the compact walker.
        if let Some(listeners) = self
            .model
            .waits_by_offset
            .as_ref()
            .and_then(|map| map.get(&signal.offset))
        {
            for &id in listeners {
                self.wait_scan.compact[id].valid = false;
                self.wait_scan.mark(id);
            }
        }
        let processes = &self.model.processes;
        let gates = &self.model.wait_gates;
        let ProcessState {
            waiters,
            activations,
            cells,
            ..
        } = &mut self.process_state;
        waiters.retain(false, |process, waiter| {
            let gates = gates
                .get(activations.get(process).map_or(process, |a| a.kernel))
                .map_or(&[][..], |sites| &sites[waiter.site]);
            let mut wake = false;
            for (index, (term, baseline)) in processes[process].wait_sites[waiter.site]
                .iter()
                .zip(&mut waiter.baselines)
                .enumerate()
            {
                if term.named || term.signal != signal {
                    continue;
                }
                let gate_holds = match gates.get(index).copied().flatten() {
                    None => true,
                    Some(gate) if gate.at_write && gate.counters.is_none() => {
                        // No module counter can capture an activation-local
                        // gate. Replay each host value with that activation's
                        // unchanged gate before HDL execution resumes.
                        let Some(value) = super::activation::activation_value(
                            Some(&mut self.wait_scan.locals),
                            activations,
                            cells,
                            &processes[process],
                            process,
                            gate.signal,
                        ) else {
                            continue;
                        };
                        value.0.bit(0) && !value.1.bit(0)
                    }
                    Some(_) => continue,
                };
                match baseline {
                    // Counters are bumped by the write itself.
                    Baseline::Counter { .. }
                    | Baseline::RawCounter { .. }
                    | Baseline::Gated { .. } => {}
                    Baseline::Raw(last) => {
                        let now = encode_planes(value, signal.width, last.len());
                        wake |= Self::advance(term.kind, last, &now, signal.width) & gate_holds;
                    }
                    Baseline::Value(last) => {
                        wake |= occurs(term.kind, last, value) & gate_holds;
                        *last = value.clone();
                    }
                }
            }
            if wake {
                wake_in_region(processes, &mut self.queues, process);
            }
            !wake
        });
    }
}

/// Make the woken `process` ready: in the Reactive region if it is a program
/// process (IEEE 1800-2023 24.3.1), otherwise in the Active region.
#[inline]
pub(super) fn wake_in_region(
    processes: &[std::sync::Arc<ProcessRefs>],
    queues: &mut Queues,
    process: usize,
) {
    if processes[process].program.is_some() {
        queues.reactive.insert(process);
    } else {
        queues.ready.insert(process);
    }
}

/// What one term of a waiting process compares against.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Baseline {
    /// The counter's value when the wait began, and the signal's value at
    /// the last check. Only kernels and combinational process units count a
    /// signal's writes, so a write the counter misses, such as one of a
    /// continuous assignment to other bits, shows as a change of value.
    Counter { seen: u32, value: Value },
    /// The signal's value at the last check.
    Value(Value),
    /// The signal's state at the last check, as the bytes of its planes
    /// (see [`planes`]) with the bits above its width cleared. Checks
    /// compare it with the state in place.
    Raw(Vec<u8>),
    /// Like `Counter`, with the signal's state at the last check kept as
    /// in [`Baseline::Raw`].
    RawCounter { seen: u32, raw: Vec<u8> },
    /// A term whose `iff` gate a write judges at the write
    /// ([`celox_design::GateCounters`]): the gated counter when the wait
    /// began, the counter of all occurrences and the signal's state as in
    /// [`Baseline::Raw`] at the last check.
    Gated { gated: u32, all: u32, raw: Vec<u8> },
}

impl Baseline {
    /// Restore the legacy value/counter encoding before a gated wait is checked
    /// or handed to generated code. A legacy counter records accepted (gated)
    /// occurrences; it is not the counter of all signal changes.
    pub(super) fn normalize_gate<B: SimBackend>(
        &mut self,
        backend: &B,
        signal: SignalSlot,
        counters: GateCounterRefs,
    ) {
        if matches!(self, Self::Gated { .. }) {
            return;
        }
        let (gated, value) = match self {
            Self::Counter { seen, value } => (*seen, value.clone()),
            Self::Value(value) => (backend.get_as(counters.gated), value.clone()),
            _ => (backend.get_as(counters.gated), read(backend, signal)),
        };
        let len = planes(backend, signal).expect("a gated plain signal").len();
        *self = Self::Gated {
            gated,
            all: backend.get_as(counters.all),
            raw: encode_planes(&value, signal.width, len),
        };
    }
}

/// A process suspended at a wait.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Waiter {
    pub site: usize,
    pub baselines: Vec<Baseline>,
}

/// The processes suspended at a wait, by process index. A slot keeps its
/// storage while its process runs, so suspending again reuses it.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Waiters {
    slots: Vec<Waiter>,
    waiting: Vec<bool>,
    /// Whether a slot's site has a term on a driven signal.
    driven: Vec<bool>,
    count: usize,
    driven_count: usize,
    /// A sampled wait may have several gated named sources, including
    /// aliases. Preserve the trigger until the frame tests its gates.
    #[serde(default)]
    named_triggers: fxhash::FxHashMap<usize, u32>,
    /// Each activation evaluating or blocked on a level wait has an entry,
    /// including while running a callee. Its value lists the mailboxes
    /// actually observed by this evaluation. Check them in process order on
    /// a queue change (IEEE 1800-2023 9.4.3, 15.4).
    #[serde(default)]
    pub(super) level_predicates: std::collections::BTreeMap<usize, Vec<u32>>,
    /// Waiting processes whose inputs require a settle between NBA
    /// writes. Local to this layout and rebuilt from the armed sites.
    #[serde(skip)]
    combinational: fxhash::FxHashSet<usize>,
}

impl Waiters {
    pub fn is_empty(&self) -> bool {
        self.count == 0
    }

    pub fn len(&self) -> usize {
        self.count
    }

    /// Whether no waiting process has a term on a driven signal.
    pub fn none_driven(&self) -> bool {
        self.driven_count == 0
    }

    pub(super) fn needs_nba_settle(&self) -> bool {
        !self.combinational.is_empty()
    }

    pub(super) fn rebuild_observers(
        &mut self,
        processes: &[std::sync::Arc<ProcessRefs>],
        sampled: &mut std::collections::BTreeSet<usize>,
    ) {
        sampled.clear();
        let mut combinational = fxhash::FxHashSet::default();
        for (id, waiter) in self.iter() {
            let terms = &processes[id].wait_sites[waiter.site];
            if terms.iter().any(|term| term.combinational) {
                combinational.insert(id);
            }
            if terms.first().is_some_and(|term| term.sampled) {
                sampled.insert(id);
            }
        }
        self.combinational = combinational;
    }

    fn slot(&mut self, process: usize) -> &mut Waiter {
        if process >= self.slots.len() {
            self.slots.resize_with(process + 1, Waiter::default);
            self.waiting.resize(process + 1, false);
            self.driven.resize(process + 1, false);
        }
        &mut self.slots[process]
    }

    /// Process `process` waits at a site with a term on a driven signal if
    /// `driven`; `fill` sets its site and baselines in the slot's previous
    /// storage.
    pub fn register(&mut self, process: usize, driven: bool, fill: impl FnOnce(&mut Waiter)) {
        fill(self.slot(process));
        self.remove(process);
        self.waiting[process] = true;
        self.driven[process] = driven;
        self.count += 1;
        self.driven_count += usize::from(driven);
    }

    pub(super) fn register_site(
        &mut self,
        process: usize,
        driven: bool,
        combinational: bool,
        fill: impl FnOnce(&mut Waiter),
    ) {
        self.register(process, driven, fill);
        if combinational {
            self.combinational.insert(process);
        }
    }

    /// Process `process` waits as `waiter`.
    pub fn insert(&mut self, process: usize, driven: bool, waiter: Waiter) {
        self.register(process, driven, |slot| *slot = waiter);
    }

    /// The site process `process` last waited at, also after it woke:
    /// its slot keeps the site until it waits again.
    pub fn last_site(&self, process: usize) -> Option<usize> {
        self.slots.get(process).map(|waiter| waiter.site)
    }

    /// The wait of process `process`, if it waits.
    pub fn get(&self, process: usize) -> Option<&Waiter> {
        self.waiting
            .get(process)
            .copied()
            .unwrap_or(false)
            .then(|| &self.slots[process])
    }

    /// Process `process` no longer waits.
    pub fn remove(&mut self, process: usize) {
        if !self.named_triggers.is_empty() {
            self.named_triggers.remove(&process);
        }
        if self.waiting.get(process).copied().unwrap_or(false) {
            if !self.combinational.is_empty() {
                self.combinational.remove(&process);
            }
            self.waiting[process] = false;
            self.count -= 1;
            self.driven_count -= usize::from(self.driven[process]);
        }
    }

    /// The waiting processes in index order.
    pub fn iter(&self) -> impl Iterator<Item = (usize, &Waiter)> {
        self.slots
            .iter()
            .enumerate()
            .filter(|(process, _)| self.waiting[*process])
    }

    /// Keep the waiting processes for which `keep` holds, in index order.
    /// Keep the waiting processes for which `keep` holds, in index order;
    /// with `driven_only`, consider only those with a term on a driven
    /// signal.
    #[inline]
    pub fn retain(&mut self, driven_only: bool, keep: impl FnMut(usize, &mut Waiter) -> bool) {
        self.retain_for_trigger(driven_only, None, keep);
    }

    /// The event variable can already point elsewhere. Compare the
    /// trigger with the handle saved on entering this particular wait.
    pub(super) fn named_term_matched(&self, process: usize, term: usize) -> bool {
        let Some(&handle) = self.named_triggers.get(&process) else {
            return false;
        };
        matches!(self.slots[process].baselines.get(term),
            Some(Baseline::Value((saved, _))) if saved.iter_u32_digits().next() == Some(handle))
    }

    #[inline]
    fn retain_for_trigger(
        &mut self,
        driven_only: bool,
        named: Option<u32>,
        mut keep: impl FnMut(usize, &mut Waiter) -> bool,
    ) {
        for process in 0..self.slots.len() {
            if self.waiting[process]
                && (!driven_only || self.driven[process])
                && !keep(process, &mut self.slots[process])
            {
                self.remove(process);
                if let Some(handle) = named {
                    self.named_triggers.insert(process, handle);
                }
            }
        }
    }

    /// The waiting processes in index order, for updating their baselines.
    pub fn iter_mut(&mut self) -> impl Iterator<Item = (usize, &mut Waiter)> {
        let waiting = &self.waiting;
        self.slots
            .iter_mut()
            .enumerate()
            .filter(move |(process, _)| waiting[*process])
    }
}

/// Filter scans of static wait sites by changed storage words. The regular
/// occurrence check still compares the armed site's exact value and counter.
/// Neither this index nor its snapshots are part of checkpoint state.
#[derive(Default)]
pub(super) struct WaitScan {
    locals: super::activation::WaitLocals,
    tracked: bool,
    compact: Vec<CompactSite>,
    runs: Vec<(usize, usize)>,
    previous: Vec<[u8; 8]>,
    starts: Vec<usize>,
    users: Vec<(usize, u64, u64)>,
    pending: Vec<u64>,
    always: Vec<u64>,
    undriven: Vec<u64>,
}

impl WaitScan {
    pub(super) fn new(processes: &[std::sync::Arc<ProcessRefs>], state: &StateView<'_>) -> Self {
        let blocks = processes.len().div_ceil(64);
        let mut scan = Self {
            pending: vec![u64::MAX; blocks],
            always: vec![0; blocks],
            undriven: vec![0; blocks],
            ..Self::default()
        };
        let mut subscriptions = Vec::new();
        for (id, process) in processes.iter().enumerate() {
            let bit = 1 << (id % 64);
            let compact = if process.wait_sites.len() == 1 && process.frame.is_none() {
                process.wait_sites[0]
                    .iter()
                    .map(|term| CompactTerm::new(term, state))
                    .collect::<Option<Vec<_>>>()
                    .unwrap_or_default()
            } else {
                Vec::new()
            };
            scan.compact.push(CompactSite {
                valid: false,
                driven: compact.iter().any(|term| term.driven),
                combinational: !compact.is_empty()
                    && process.wait_sites[0].iter().any(|t| t.combinational),
                terms: compact,
            });
            for term in process
                .wait_sites
                .iter()
                .flatten()
                .filter(|term| !term.named)
            {
                if !term.driven {
                    scan.undriven[id / 64] |= bit;
                }
                // Subscribe to the physical slots, including any padding.
                // A padding change can only cause an extra exact check.
                // Bound the index size for waits on large memories.
                let (extent, mask) = state.storage_planes(term.signal);
                if extent > 128 {
                    scan.always[id / 64] |= bit;
                    // Later terms may be host-driven. Record them even
                    // when this process needs an unconditional raw scan.
                    continue;
                }
                let mut add = |offset: usize, len: usize| {
                    for word in offset / 8..(offset + len).div_ceil(8) {
                        let lo = offset.saturating_sub(word * 8);
                        let hi = (offset + len - word * 8).min(8);
                        let mask = (u64::MAX << (lo * 8)) & (u64::MAX >> ((8 - hi) * 8));
                        subscriptions.push((word, id / 64, mask, bit));
                    }
                };
                add(term.signal.offset, extent);
                if let Some(offset) = mask {
                    add(offset, extent);
                }
                if let Some(counter) = term.counter {
                    add(counter.offset, 4);
                }
            }
        }
        subscriptions.sort_unstable();
        let mut end = 0;
        for word in subscriptions.chunk_by(|a, b| a.0 == b.0) {
            // Resolve the partial tail once. All other comparisons can
            // read whole words, regardless of the backend's alignment.
            if word[0].0 >= state.storage_words().len() {
                for &(_, block, _, mask) in word {
                    scan.always[block] |= mask;
                }
                continue;
            }
            // Adjacent sources are sampled together. Bound the amount
            // of work needed to locate a change within one run.
            let index = word[0].0;
            if end != index
                || scan
                    .runs
                    .last()
                    .is_none_or(|&(start, _)| index - start == 32)
            {
                scan.runs.push((index, scan.previous.len()));
            }
            end = index + 1;
            scan.previous.push([0; 8]);
            scan.starts.push(scan.users.len());
            for block in word.chunk_by(|a, b| a.1 == b.1 && a.2 == b.2) {
                scan.users.push((
                    block[0].1,
                    block[0].2,
                    block.iter().fold(0, |mask, item| mask | item.3),
                ));
            }
        }
        scan.starts.push(scan.users.len());
        scan.runs.push((end, scan.previous.len()));
        scan
    }

    fn mark(&mut self, id: usize) {
        if let Some(block) = self.pending.get_mut(id / 64) {
            *block |= 1 << (id % 64);
        }
    }

    pub(super) fn reset(&mut self) {
        self.pending.fill(u64::MAX);
        for c in &mut self.compact {
            c.valid = false;
        }
    }

    fn scan_words(&mut self, state: &StateView<'_>) {
        let image = state.storage_words();
        for pair in self.runs.windows(2) {
            let (offset, start) = pair[0];
            let end = pair[1].1;
            let current = &image[offset..offset + (end - start)];
            let previous = &mut self.previous[start..end];
            if current.len() > 4 && current == previous {
                continue;
            }
            for (index, (last, &value)) in previous.iter_mut().zip(current).enumerate() {
                if *last != value {
                    let delta = u64::from_le_bytes(*last) ^ u64::from_le_bytes(value);
                    *last = value;
                    let i = start + index;
                    for &(block, bytes, mask) in &self.users[self.starts[i]..self.starts[i + 1]] {
                        if bytes & delta != 0 {
                            self.pending[block] |= mask;
                        }
                    }
                }
            }
        }
    }

    fn visit(
        &mut self,
        state: &StateView<'_>,
        driven_only: bool,
        mut visit: impl FnMut(usize, &mut CompactSite),
    ) {
        if !self.tracked {
            self.scan_words(state);
        }
        for (i, block) in self.pending.iter_mut().enumerate() {
            // The unconditional set covers signals omitted from the raw
            // snapshot. It is redundant with a complete write barrier.
            let mut pending = *block;
            if !self.tracked {
                pending |= self.always[i];
            }
            // A driven-only observation cannot consume an outstanding
            // change to a host-driven term of the same process.
            *block = if driven_only {
                *block & self.undriven[i]
            } else {
                0
            };
            while pending != 0 {
                let id = i * 64 + pending.trailing_zeros() as usize;
                if let Some(compact) = self.compact.get_mut(id) {
                    visit(id, compact);
                }
                pending &= pending - 1;
            }
        }
    }
}
