//! Registering the waits of the kernels and checking them for their edges.
use super::*;
use celox_design::schedule::{CompiledWaitLayout, CompiledWaitTerm};

/// The instructions of a scan of the waits from which it is a callee of its
/// own ([`Generator::check_waits_at`]): a call and its return cost a few
/// instructions where the scan runs, and the scan is compiled once instead of
/// at each of the places it runs.
const OUTLINED_SCAN_INSTRUCTIONS: usize = 256;

/// Even a few waits can exceed the instruction threshold with wide
/// four-state snapshots and occurrence counters. Below this cutoff leave
/// large individual lists to [`Generator::wait_body`].
const OUTLINED_SCAN_MIN_WAITS: usize = 4;

/// The instructions of the observation of a wait from which it is a callee
/// of its own ([`Generator::wait_body`]), compiled once for every place that
/// checks the wait: after each kernel that can change its signals, at host
/// inputs and in the scans. The test whether its kernel waits stays where the
/// check runs, so the call costs only when the kernel waits and its signals
/// changed.
const OUTLINED_WAIT_INSTRUCTIONS: usize = 64;

/// The status with which a scheduler callee ends on an internal error, where
/// the scheduler exits with [`SchedulerExit::Internal`]: negative and outside
/// the statuses of fatal assertions and of failed lazy compiles, it is an
/// internal error of the run that calls it.
pub(crate) const CALLEE_INTERNAL_STATUS: i64 = i64::MIN;

/// A scalar on its own can use a narrower encoding than the same scalar in
/// an event list. Only share samples with the same representation.
type WaitSamples = HashMap<(AbsoluteAddr, usize, bool), RegisterId>;

impl Wait {
    pub(super) fn change_list(&self) -> Option<&CompiledWaitLayout> {
        self.raw.as_ref().filter(|_| {
            self.gates.iter().all(Option::is_none)
                && self
                    .terms
                    .iter()
                    .all(|(_, kind)| *kind == CounterKind::Changes)
        })
    }
}

/// The waits of the waiting kernels of `kernels`.
pub(super) fn waits_of<'a>(
    kernels: &'a [Option<Kernel>],
    ordinals: &[usize],
    schema: &celox_design::RuntimeSchema<AbsoluteAddr>,
) -> Vec<WaitCheck<'a>> {
    kernels
        .iter()
        .enumerate()
        .filter_map(|(index, kernel)| {
            let kernel = kernel.as_ref()?;
            Some(WaitCheck {
                index,
                delay: schema.processes[index].delay,
                ordinal: ordinals[index],
                wait: kernel.wait.as_ref()?,
                status: kernel.delays.then_some(schema.processes[index].status),
            })
        })
        .collect()
}

/// The place of each kernel among those the scheduler runs, in kernel
/// order; unused for the others.
pub(super) fn ordinals(kernels: &[Option<Kernel>]) -> Vec<usize> {
    let mut next = 0;
    kernels
        .iter()
        .map(|kernel| {
            let ordinal = next;
            next += usize::from(kernel.is_some());
            ordinal
        })
        .collect()
}

impl Generator<'_> {
    /// Store the baseline of kernel `index`, which suspended at the wait
    /// site in its `delay` slot, then continue at `target`: the level of
    /// the site's edge's signal now, with the edge's index when the kernel
    /// waits for several.
    pub(super) fn register_wait(
        &mut self,
        index: usize,
        delay: AbsoluteAddr,
        wait: &Wait,
        target: celox_sir::BlockId,
        internal_exit: celox_sir::BlockId,
    ) {
        if !wait.alternatives.is_empty() {
            let site = self.load(delay, SCHEDULER_TIME_WIDTH);
            let blocks: Vec<_> = wait
                .alternatives
                .iter()
                .map(|_| self.b.new_block())
                .collect();
            let sites: Vec<_> = wait.site_terms.iter().map(|&index| blocks[index]).collect();
            self.dispatch_sites(site, &sites, internal_exit);
            for (alternative, block) in wait.alternatives.iter().zip(blocks) {
                self.b.switch_to_block(block);
                self.capture_raw_wait(index, alternative);
                self.b.seal_block(SIRTerminator::Jump(target, Vec::new()));
            }
            return;
        }
        if wait.raw.is_some() {
            self.capture_raw_wait(index, wait);
            self.b.seal_block(SIRTerminator::Jump(target, Vec::new()));
            return;
        }
        if let [(signal, _)] = wait.terms[..] {
            self.capture_compact_counter(index, wait.counters[0]);
            let level = self.signal_level(signal);
            let level = self.baseline_byte(level);
            self.store(self.slots.baseline[index], SCHEDULER_FLAG_WIDTH, level);
            self.b.seal_block(SIRTerminator::Jump(target, Vec::new()));
            return;
        }
        // The site index, which `Plan::new` bounds by a switch selector's
        // width.
        let site = self.load(delay, SITE_BITS);
        let blocks: Vec<celox_sir::BlockId> =
            wait.terms.iter().map(|_| self.b.new_block()).collect();
        let cases = wait
            .site_terms
            .iter()
            .enumerate()
            .map(|(site, &term)| SIRSwitchCase {
                value: site.into(),
                target: blocks[term],
            })
            .collect();
        self.b.seal_block(SIRTerminator::Switch {
            selector: site,
            cases,
            default: internal_exit,
        });
        for (term, (&(signal, _), block)) in wait.terms.iter().zip(blocks).enumerate() {
            self.b.switch_to_block(block);
            self.capture_compact_counter(index, wait.counters[term]);
            let level = self.signal_level(signal);
            let level = self.baseline_byte(level);
            let index_bits =
                self.constant((term as u64) << BASELINE_TERM_SHIFT, SCHEDULER_FLAG_WIDTH);
            let byte = self.binary(SCHEDULER_FLAG_WIDTH, level, BinaryOp::Or, index_bits);
            self.store(self.slots.baseline[index], SCHEDULER_FLAG_WIDTH, byte);
            self.b.seal_block(SIRTerminator::Jump(target, Vec::new()));
        }
    }

    /// The preceding check established every active wait's baseline. Between
    /// it and this boundary only this unit ran, apart from the time slots
    /// updated at slot entry. Host writes are observed before native entry.
    /// Opaque calls and host requests keep a full scan. Buffered
    /// event notifications do not change simulation state at this boundary;
    /// cyclic SCHEDULER_RUN calls only charge the work budget.
    pub(super) fn check_waits_after_unit(
        &mut self,
        waits: &[WaitCheck],
        unit: &Unit,
        time_slots: &[AbsoluteAddr],
    ) {
        let functions = &self.program.runtime.runtime_schema.extern_functions;
        if instructions(unit).any(|inst| makes_opaque_calls(inst, functions)) {
            self.check_waits_at(waits, false);
            return;
        }
        let storage = |address| self.shared.get(&address).copied().unwrap_or(address);
        let writes: HashSet<_> = instructions(unit)
            .flat_map(written_storage)
            .filter(|write| write.region == STABLE_REGION)
            .map(|write| storage(write.absolute_addr()))
            .chain(time_slots.iter().copied().map(storage))
            .collect();
        let affected: Vec<_> = waits
            .iter()
            .copied()
            .filter(|check| {
                check
                    .wait
                    .terms
                    .iter()
                    .any(|(signal, _)| writes.contains(&storage(*signal)))
                    || check
                        .wait
                        .counters
                        .iter()
                        .flatten()
                        .any(|counter| writes.contains(&storage(*counter)))
            })
            .collect();
        tracing::debug!(target: "celox::scheduler", total=waits.len(), affected=affected.len(), "filtered post-kernel wait checks");
        self.check_waits_at(&affected, false);
    }

    /// Test the waits of `waits` against their signals now
    /// (`check_waits`): a wait whose edge occurred since its baseline wakes
    /// its kernel; every changed signal becomes the baseline.
    pub(super) fn check_waits(&mut self, waits: &[WaitCheck]) {
        self.check_waits_at(waits, true);
    }

    /// Test the waits of `waits` as [`Self::check_waits`] does, `settled`
    /// telling whether the settle ran since they changed. A scan of at least
    /// [`OUTLINED_SCAN_INSTRUCTIONS`] instructions is a callee of its own,
    /// compiled once for every place that scans the same waits; a smaller one
    /// stays where it runs, which the call would cost more than it saves.
    pub(super) fn check_waits_at(&mut self, waits: &[WaitCheck], settled: bool) {
        // A generator without an inline budget inlines every body.
        let callees = self
            .outlined
            .as_ref()
            .is_some_and(|outlines| outlines.inline_budget.is_some());
        if waits.len() < OUTLINED_SCAN_MIN_WAITS || !callees {
            self.check_waits_inline(waits, settled);
            return;
        }
        self.check_waits_outlined(waits, settled, None);
    }

    /// [`Self::check_waits_at`] of the slot's own wait list `waits`, which
    /// lives as long as the generator: its callee is made once, however many
    /// kernel runs that are callees scan every wait.
    pub(super) fn check_slot_waits(&mut self, waits: &[WaitCheck], settled: bool) {
        let callees = self
            .outlined
            .as_ref()
            .is_some_and(|outlines| outlines.inline_budget.is_some());
        if waits.len() < OUTLINED_SCAN_MIN_WAITS || !callees {
            self.check_waits_inline(waits, settled);
            return;
        }
        let key = (waits.as_ptr() as usize, waits.len(), settled);
        if let Some(&callee) = self.scans.get(&key) {
            self.call_callee(callee);
            return;
        }
        self.check_waits_outlined(waits, settled, Some(key));
    }

    /// A scan of at least [`OUTLINED_SCAN_INSTRUCTIONS`] as its callee,
    /// remembered under `key`, a smaller one inline.
    fn check_waits_outlined(
        &mut self,
        waits: &[WaitCheck],
        settled: bool,
        key: Option<(usize, usize, bool)>,
    ) {
        let Some(unit) = self.unit_of(|g| g.check_waits_inline(waits, settled)) else {
            self.check_waits_inline(waits, settled);
            return;
        };
        if instructions(&unit).take(OUTLINED_SCAN_INSTRUCTIONS).count() < OUTLINED_SCAN_INSTRUCTIONS
        {
            self.check_waits_inline(waits, settled);
            return;
        }
        let callee = self.outlined_index(&unit);
        if let Some(key) = key {
            self.scans.insert(key, callee);
        }
        self.call_callee(callee);
    }

    /// The code `emit` generates, as a unit of its own: a builder of its
    /// own receives it, with no constants shared with the current block.
    /// A callee cannot exit the scheduler: an internal error ends it with
    /// the status [`CALLEE_INTERNAL_STATUS`], which its caller returns, and
    /// the unit is `None` when it would exit for another reason.
    pub(super) fn unit_of(&mut self, emit: impl FnOnce(&mut Self)) -> Option<Unit> {
        self.unit_leaving(false, emit)
    }

    /// [`Self::unit_of`], whose other exits, when `leaving`, store their
    /// code in the exit slot as the scheduler's exit blocks do and return:
    /// its caller then leaves the scheduler when the slot is set
    /// ([`SchedulerSlots::exit`] is clear while a run runs). A leaving unit
    /// calls the callees observing the waits, as the scheduler does; the
    /// others observe them inline.
    pub(super) fn unit_leaving(
        &mut self,
        leaving: bool,
        emit: impl FnOnce(&mut Self),
    ) -> Option<Unit> {
        let builder = std::mem::replace(&mut self.b, Builder::new());
        let constant_block = self.constant_block.take();
        let constants = std::mem::take(&mut self.constants);
        let exits = self.exits.len();
        let wait_bodies = if leaving {
            None
        } else {
            Some(self.wait_bodies.take())
        };
        // A partitioned settle marks after the generated stores of each
        // unit's own blocks.
        let glue = self
            .partitioned_glue
            .as_mut()
            .map(|(_, blocks)| std::mem::take(blocks));
        emit(self);
        if let Some(wait_bodies) = wait_bodies {
            self.wait_bodies = wait_bodies;
        }
        let exits = self.exits.split_off(exits);
        let internal = exits
            .iter()
            .all(|&(_, exit)| exit == SchedulerExit::Internal);
        let complete = internal || leaving;
        if complete && !exits.is_empty() {
            if self.b.has_open_block() {
                self.b.seal_block(SIRTerminator::Return);
            }
            for (block, exit) in exits {
                self.b.switch_to_block(block);
                if exit == SchedulerExit::Internal {
                    self.b
                        .seal_block(SIRTerminator::Error(CALLEE_INTERNAL_STATUS));
                } else {
                    let code = self.constant(exit as u64, SCHEDULER_FLAG_WIDTH);
                    self.store(self.slots.exit, SCHEDULER_FLAG_WIDTH, code);
                    self.b.seal_block(SIRTerminator::Return);
                }
            }
        }
        let mut unit = std::mem::replace(&mut self.b, builder).flush_eu();
        if let (Some((marker, blocks)), Some(glue)) = (&mut self.partitioned_glue, glue) {
            let own = std::mem::replace(blocks, glue);
            if let (Some(marker), Some(unit)) = (marker.as_ref(), &mut unit)
                && !own.is_empty()
            {
                marker.instrument(unit, &own);
            }
        }
        self.constant_block = constant_block;
        self.constants = constants;
        unit.filter(|_| complete)
    }

    /// The callee observing the wait of `check` and waking its kernel when
    /// the wait's edge occurred, when its observation has at least
    /// [`OUTLINED_WAIT_INSTRUCTIONS`] instructions; a smaller one stays where
    /// it is checked. Decided once per wait and `settled`.
    fn wait_body(&mut self, check: &WaitCheck, settled: bool) -> Option<u32> {
        // A generator without an inline budget inlines every body.
        if !self
            .outlined
            .as_ref()
            .is_some_and(|outlines| outlines.inline_budget.is_some())
        {
            return None;
        }
        let key = (check.index, settled);
        if let Some(&body) = self.wait_bodies.as_ref()?.get(&key) {
            return body;
        }
        let body = self
            .unit_of(|g| g.observe_and_wake(check, settled))
            .filter(|unit| {
                instructions(unit).take(OUTLINED_WAIT_INSTRUCTIONS).count()
                    == OUTLINED_WAIT_INSTRUCTIONS
            })
            .map(|unit| {
                // The observation often does not depend on the settle.
                let other = self
                    .wait_bodies
                    .as_ref()
                    .and_then(|bodies| bodies.get(&(check.index, !settled)).copied().flatten())
                    .filter(|&other| *self.callee(other) == unit);
                other.unwrap_or_else(|| self.add_callee(unit))
            });
        self.wait_bodies.as_mut()?.insert(key, body);
        body
    }

    /// Observe the wait of `check` (`observe_wait`) and wake its kernel when
    /// its edge occurred.
    fn observe_and_wake(&mut self, check: &WaitCheck, settled: bool) {
        let wake = self.observe_wait(check, settled);
        self.wake(check, wake);
    }

    /// Wake the kernel of `check` when `wake` is set.
    fn wake(&mut self, check: &WaitCheck, wake: RegisterId) {
        self.if_bit(wake, 0, |g| {
            let idle = g.constant(0, SCHEDULER_FLAG_WIDTH);
            g.store(g.slots.waiting[check.index], SCHEDULER_FLAG_WIDTH, idle);
            let one = g.constant(1, 1);
            g.store_at(g.slots.ready, check.ordinal, 1, one);
        });
    }

    fn check_waits_inline(&mut self, waits: &[WaitCheck], settled: bool) {
        if waits.is_empty() {
            return;
        }
        // A process's wait flag is set when a signal its wait watches
        // changes (`SettlePartitions::waits`): a wait checked since can wake
        // only once the flag is set again, so a clear flag skips the check.
        // The untracked byte stands for changes no one reports.
        let gate = self
            .program
            .runtime()
            .runtime_schema
            .settle_partitions
            .as_ref()
            .filter(|settle| settle.waits > 0)
            .map(|settle| {
                (
                    settle.flags,
                    settle.partitions as usize,
                    settle.waits as usize,
                )
            });
        let untracked = gate.map(|(flags, partitions, _)| {
            let byte = self.load_at(
                flags,
                celox_design::settle_untracked_flag(partitions) * 8,
                SCHEDULER_FLAG_WIDTH,
            );
            let zero = self.constant(0, SCHEDULER_FLAG_WIDTH);
            self.binary(1, byte, BinaryOp::Ne, zero)
        });
        // The flagged checks, by the word of up to eight flag bytes holding
        // theirs: one load tells whether any of them is set, and a clear
        // word skips its checks together.
        let mut words: BTreeMap<usize, Vec<&WaitCheck>> = BTreeMap::new();
        // An ordinary scan writes only private scheduler slots. Samples taken
        // before a wake branch dominate the following checks in this scan.
        let mut samples = WaitSamples::default();
        for check in waits {
            match gate {
                Some((_, _, waits)) if check.index < waits => {
                    words.entry(check.index / 8).or_default().push(check);
                }
                _ => self.check_wait(check, settled, &mut samples),
            }
        }
        if let (Some((flags, partitions, _)), Some(untracked)) = (gate, untracked) {
            for checks in words.values() {
                self.check_wait_word(flags, partitions, checks, untracked, settled);
            }
        }
    }

    fn check_wait_word(
        &mut self,
        flags: AbsoluteAddr,
        partitions: usize,
        checks: &[&WaitCheck],
        untracked: RegisterId,
        settled: bool,
    ) {
        // Waits are collected in process order; a scan after one writer
        // may check only a subset of the bytes in this word.
        let first = checks[0].index;
        let last = checks.last().unwrap().index;
        let width = (last - first + 1) * SCHEDULER_FLAG_WIDTH;
        let offset = celox_design::settle_wait_flag(partitions, first) * 8;
        let bytes = self.load_at(flags, offset, width);
        let zero = self.constant(0, width);
        if let [check] = checks {
            let notified = self.binary(1, bytes, BinaryOp::Ne, zero);
            let dirty = self.binary(1, notified, BinaryOp::Or, untracked);
            self.if_bit(dirty, 0, |g| {
                g.store_at(flags, offset, width, zero);
                g.check_wait(check, settled, &mut WaitSamples::default());
            });
            return;
        }
        let mask = checks.iter().fold(0u64, |mask, check| {
            mask | (0xff << ((check.index - first) * SCHEDULER_FLAG_WIDTH))
        });
        let keep_mask = !mask & (u64::MAX >> (64 - width));
        let all = self.constant(mask, width);
        let selected = if keep_mask == 0 {
            bytes
        } else {
            self.binary(width, bytes, BinaryOp::And, all)
        };
        let pending = self.b.alloc_bit(width, false);
        self.b
            .emit(SIRInstruction::Mux(pending, untracked, all, selected));
        let dirty = self.binary(1, pending, BinaryOp::Ne, zero);
        self.if_bit(dirty, 0, |g| {
            // Observing a wait writes only scheduler-private state. Consume
            // these flags together, keeping the bytes of any skipped waits.
            let rest = if keep_mask == 0 {
                zero
            } else {
                let keep = g.constant(keep_mask, width);
                g.binary(width, bytes, BinaryOp::And, keep)
            };
            g.store_at(flags, offset, width, rest);
            for check in checks {
                let byte = g.b.alloc_bit(SCHEDULER_FLAG_WIDTH, false);
                g.b.emit(SIRInstruction::Slice(
                    byte,
                    pending,
                    (check.index - first) * SCHEDULER_FLAG_WIDTH,
                    SCHEDULER_FLAG_WIDTH,
                ));
                let zero = g.constant(0, SCHEDULER_FLAG_WIDTH);
                let dirty = g.binary(1, byte, BinaryOp::Ne, zero);
                g.if_bit(dirty, 0, |g| {
                    g.check_wait(check, settled, &mut WaitSamples::default());
                });
            }
        });
    }

    fn waiting_for_edge(&mut self, check: &WaitCheck) -> RegisterId {
        let mut waiting = self.waiting(check.index);
        if let Some(status) = check.status {
            let edge = self.equals_at(status, ProcessStatus::Wait);
            let pending = self.equals_at(status, ProcessStatus::Pending);
            let edge = self.binary(1, edge, BinaryOp::Or, pending);
            waiting = self.binary(1, waiting, BinaryOp::And, edge);
        }
        waiting
    }

    fn check_wait(&mut self, check: &WaitCheck, settled: bool, samples: &mut WaitSamples) {
        let wait = check.wait;
        // An unqualified change consumes the whole wait. Its snapshot stays
        // valid until rearm, so unchanged inputs need no process-state reads.
        let short = wait.change_list().filter(|raw| raw.terms.len() <= 4);
        let flag = self
            .outlined
            .as_ref()
            .and_then(|o| o.wait_flags.get(&(check.index, wait.terms.len())).copied());
        let test = if let Some(raw) = short {
            self.changed_terms(
                check.index,
                &wait.terms,
                &raw.terms,
                &wait.counters,
                samples,
            )
        } else {
            let waiting = self.waiting_for_edge(check);
            if let Some(flag) = flag {
                let dirty = self.load(flag, SCHEDULER_FLAG_WIDTH);
                self.binary(1, dirty, BinaryOp::And, waiting)
            } else {
                waiting
            }
        };
        self.if_bit(test, 0, |g| {
            if let Some(flag) = flag {
                let zero = g.constant(0, SCHEDULER_FLAG_WIDTH);
                g.store(flag, SCHEDULER_FLAG_WIDTH, zero);
            }
            if short.is_some() {
                let wake = g.waiting_for_edge(check);
                g.wake(check, wake);
            } else if let Some(body) = g.wait_body(check, settled) {
                g.call_callee(body);
            } else {
                g.observe_and_wake(check, settled);
            }
        });
    }

    fn observe_wait(&mut self, check: &WaitCheck, settled: bool) -> RegisterId {
        let wait = check.wait;
        if !wait.alternatives.is_empty() {
            self.check_wait_site(check.index, check.delay, wait, settled)
        } else if wait.raw.is_some() {
            self.check_raw_wait(check.index, wait, settled)
        } else {
            let baseline = self.load(self.slots.baseline[check.index], SCHEDULER_FLAG_WIDTH);
            let level_width = if self.four_state.is_none() { 1 } else { 2 };
            // With several edges, the byte holds the edge's index above the
            // level (`BASELINE_TERM_SHIFT`).
            let (stored, term) = if wait.terms.len() == 1 {
                (baseline, None)
            } else {
                let level = self.b.alloc_bit(level_width, false);
                self.b
                    .emit(SIRInstruction::Slice(level, baseline, 0, level_width));
                let level = self.widen_to(level, level_width, SCHEDULER_FLAG_WIDTH);
                let shift = self.constant(u64::from(BASELINE_TERM_SHIFT), SCHEDULER_FLAG_WIDTH);
                let term = self.binary(SCHEDULER_FLAG_WIDTH, baseline, BinaryOp::Shr, shift);
                (level, Some(term))
            };
            let mut occurred = self.constant(0, 1);
            let mut current = None;
            let mut levels: Vec<(AbsoluteAddr, RegisterId)> = Vec::new();
            for (ordinal, &(signal, kind)) in wait.terms.iter().enumerate() {
                let is = match levels.iter().find(|(known, _)| *known == signal) {
                    Some(&(_, level)) => level,
                    None => {
                        let level = self.signal_level(signal);
                        levels.push((signal, level));
                        level
                    }
                };
                let mut edge = self.occurred(stored, is, kind);
                if let Some(counter) = wait.counters[ordinal] {
                    let previous =
                        self.load_at(self.slots.baseline[check.index], SCHEDULER_FLAG_WIDTH, 32);
                    let current = self.load(counter, 32);
                    let counted = self.binary(1, previous, BinaryOp::Ne, current);
                    edge = self.binary(1, edge, BinaryOp::Or, counted);
                }
                let (edge, is) = match term {
                    None => (edge, is),
                    Some(term) => {
                        let selected = self.equals(term, ordinal as u64);
                        let edge = self.binary(1, edge, BinaryOp::And, selected);
                        let is = match current {
                            None => is,
                            Some(other) => {
                                let level = self.b.alloc_bit(level_width, false);
                                self.b.emit(SIRInstruction::Mux(level, selected, is, other));
                                level
                            }
                        };
                        (edge, is)
                    }
                };
                occurred = self.binary(1, occurred, BinaryOp::Or, edge);
                current = Some(is);
            }
            let is = current.expect("a wait has an edge");
            let mut level = self.baseline_byte(is);
            if term.is_some() {
                // Keep the edge's index.
                let mask = self.constant(
                    (1 << SCHEDULER_FLAG_WIDTH) - (1 << BASELINE_TERM_SHIFT),
                    SCHEDULER_FLAG_WIDTH,
                );
                let index = self.binary(SCHEDULER_FLAG_WIDTH, baseline, BinaryOp::And, mask);
                level = self.binary(SCHEDULER_FLAG_WIDTH, level, BinaryOp::Or, index);
            }
            self.store(
                self.slots.baseline[check.index],
                SCHEDULER_FLAG_WIDTH,
                level,
            );
            occurred
        }
    }

    /// Whether the edge `kind` occurred from the level of the baseline byte
    /// `baseline`, its edge index cleared, to the level `is`.
    fn occurred(&mut self, baseline: RegisterId, is: RegisterId, kind: CounterKind) -> RegisterId {
        if self.four_state.is_none() {
            let zero = self.constant(0, SCHEDULER_FLAG_WIDTH);
            let was = self.binary(1, baseline, BinaryOp::Ne, zero);
            let changed = self.binary(1, was, BinaryOp::Ne, is);
            match kind {
                CounterKind::Changes => changed,
                CounterKind::Rises => self.binary(1, changed, BinaryOp::And, is),
                CounterKind::Falls => self.binary(1, changed, BinaryOp::And, was),
            }
        } else {
            // The baseline byte holds the level (`baseline_byte`); the
            // edges are those of `timing::occurs`, Table 9-2's.
            let was = self.b.alloc_bit(2, false);
            self.b.emit(SIRInstruction::Slice(was, baseline, 0, 2));
            match kind {
                CounterKind::Changes => self.binary(1, was, BinaryOp::Ne, is),
                CounterKind::Rises => self.level_edge(true, was, is),
                CounterKind::Falls => self.level_edge(false, was, is),
            }
        }
    }
}

impl Generator<'_> {
    fn raw_wait_planes(
        &mut self,
        signal: AbsoluteAddr,
        term: &celox_design::schedule::CompiledWaitTerm,
    ) -> RegisterId {
        if term.plane_bits == 1 && term.mask_offset.is_some() {
            return self.signal_level(signal);
        }
        if term.mask_offset.is_none() {
            return self.load(signal, term.width);
        }
        let mut value = self.load_state(signal, 0, term.width);
        if term.width < term.plane_bits {
            let padding = self.b.alloc_logic(term.plane_bits - term.width);
            self.b
                .emit(SIRInstruction::Imm(padding, SIRValue::new(0u64)));
            let padded = self.b.alloc_logic(term.plane_bits);
            self.b
                .emit(SIRInstruction::Concat(padded, vec![padding, value]));
            value = padded;
        }
        let planes = self.b.alloc_bit(term.plane_bits * 2, false);
        self.b.emit(SIRInstruction::Unary(
            planes,
            celox_design::UnaryOp::ToPlanes,
            value,
        ));
        planes
    }

    fn raw_wait_level(
        &mut self,
        planes: RegisterId,
        term: &celox_design::schedule::CompiledWaitTerm,
    ) -> RegisterId {
        let value = self.b.alloc_bit(1, false);
        self.b.emit(SIRInstruction::Slice(value, planes, 0, 1));
        if term.mask_offset.is_none() {
            return value;
        }
        let mask = self.b.alloc_bit(1, false);
        self.b
            .emit(SIRInstruction::Slice(mask, planes, term.plane_bits, 1));
        let level = self.b.alloc_bit(2, false);
        self.b
            .emit(SIRInstruction::Concat(level, vec![mask, value]));
        level
    }

    fn capture_compact_counter(&mut self, process: usize, counter: Option<AbsoluteAddr>) {
        if let Some(counter) = counter {
            let seen = self.load(counter, 32);
            self.store_at(self.slots.baseline[process], SCHEDULER_FLAG_WIDTH, 32, seen);
        }
    }

    fn capture_raw_wait(&mut self, process: usize, wait: &Wait) {
        for (ordinal, ((&(signal, _kind), term), counter)) in wait
            .terms
            .iter()
            .zip(&wait.raw.as_ref().unwrap().terms)
            .zip(&wait.counters)
            .enumerate()
        {
            if let (Some(offset), Some(counter)) = (term.counter_offset, counter) {
                let seen = self.load(*counter, 32);
                self.store_at(self.slots.baseline[process], offset, 32, seen);
            }
            if let Some(offset) = term.gated_counter_offset {
                let counter = wait.gates[ordinal].unwrap().counters.unwrap().gated;
                let seen = self.load(counter, 32);
                self.store_at(self.slots.baseline[process], offset, 32, seen);
            }
            let planes = self.raw_wait_planes(signal, term);
            let width = if term.mask_offset.is_some() {
                term.plane_bits * 2
            } else {
                term.width
            };
            self.store_at(
                self.slots.baseline[process],
                term.value_offset,
                width,
                planes,
            );
        }
    }

    fn changed_terms(
        &mut self,
        process: usize,
        signals: &[(AbsoluteAddr, CounterKind)],
        terms: &[CompiledWaitTerm],
        counters: &[Option<AbsoluteAddr>],
        samples: &mut WaitSamples,
    ) -> RegisterId {
        let mut differences = self.constant(0, 1);
        let mut difference_width = 1;
        for ((&(signal, _), term), &counter) in signals.iter().zip(terms).zip(counters) {
            // A pulse may already have returned to the captured value. A
            // changed counter consumes this wait just like a changed plane,
            // and capture_raw_wait refreshes both together on rearm.
            if let (Some(offset), Some(counter)) = (term.counter_offset, counter) {
                let seen = self.load_at(self.slots.baseline[process], offset, 32);
                let current = self.load(counter, 32);
                let different = self.binary(32, seen, BinaryOp::Xor, current);
                difference_width = difference_width.max(32);
                differences = self.binary(difference_width, differences, BinaryOp::Or, different);
            }
            let width = if term.mask_offset.is_some() {
                term.plane_bits * 2
            } else {
                term.width
            };
            let previous = self.load_at(self.slots.baseline[process], term.value_offset, width);
            let key = (signal, term.plane_bits, term.mask_offset.is_some());
            let current = *samples
                .entry(key)
                .or_insert_with(|| self.raw_wait_planes(signal, term));
            // These are raw, two-state planes. Merge differing bits
            // before reducing to a boolean, instead of materializing a
            // comparison result for every value and mask chunk.
            let different = self.binary(width, previous, BinaryOp::Xor, current);
            difference_width = difference_width.max(width);
            differences = self.binary(difference_width, differences, BinaryOp::Or, different);
        }
        let no_difference = self.constant(0, difference_width);
        self.binary(1, differences, BinaryOp::Ne, no_difference)
    }

    /// A change-only OR wait can stop at its first changed expression.
    /// If none changed, its snapshot already equals the current state. If
    /// any changed, the wait is consumed and capture_raw_wait replaces the
    /// entire snapshot when the process next suspends. Edge-sensitive waits
    /// cannot do this: non-triggering changes must advance their baselines.
    fn check_change_wait(&mut self, process: usize, wait: &Wait) -> RegisterId {
        let zero = self.constant(0, 1);
        let one = self.constant(1, 1);
        let result = self.b.alloc_bit(1, false);
        let done = self.b.new_block_with(vec![result]);
        let raw = wait.raw.as_ref().unwrap();
        let mut samples = WaitSamples::default();
        for ((signals, terms), counters) in wait
            .terms
            .chunks(4)
            .zip(raw.terms.chunks(4))
            .zip(wait.counters.chunks(4))
        {
            let changed = self.changed_terms(process, signals, terms, counters, &mut samples);
            let next = self.b.new_block();
            self.b.seal_block(SIRTerminator::Branch {
                cond: changed,
                true_block: (done, vec![one]),
                false_block: (next, Vec::new()),
            });
            self.b.switch_to_block(next);
        }
        self.b.seal_block(SIRTerminator::Jump(done, vec![zero]));
        self.b.switch_to_block(done);
        result
    }

    /// Test every expression in an OR event list against its own snapshot,
    /// before publishing one ready bit and clearing the process's wait flag.
    pub(super) fn check_raw_wait(
        &mut self,
        process: usize,
        wait: &Wait,
        settled: bool,
    ) -> RegisterId {
        if let Some(raw) = wait.change_list() {
            if raw.terms.len() <= 4 {
                return self.changed_terms(
                    process,
                    &wait.terms,
                    &raw.terms,
                    &wait.counters,
                    &mut WaitSamples::default(),
                );
            }
            return self.check_change_wait(process, wait);
        }
        let mut occurred = self.constant(0, 1);
        for (ordinal, ((&(signal, kind), term), counter)) in wait
            .terms
            .iter()
            .zip(&wait.raw.as_ref().unwrap().terms)
            .zip(&wait.counters)
            .enumerate()
        {
            let gate = wait.gates.get(ordinal).copied().flatten();
            if !settled && gate.is_some_and(|gate| !gate.at_write && gate.counters.is_none()) {
                continue;
            }
            let width = if term.mask_offset.is_some() {
                term.plane_bits * 2
            } else {
                term.width
            };
            let previous = self.load_at(self.slots.baseline[process], term.value_offset, width);
            let current = self.raw_wait_planes(signal, term);
            let changed = self.binary(1, previous, BinaryOp::Ne, current);
            let edge = match kind {
                CounterKind::Changes => changed,
                CounterKind::Rises | CounterKind::Falls if term.mask_offset.is_some() => {
                    let was = self.raw_wait_level(previous, term);
                    let is = self.raw_wait_level(current, term);
                    self.level_edge(kind == CounterKind::Rises, was, is)
                }
                CounterKind::Rises | CounterKind::Falls => {
                    let was = self.raw_wait_level(previous, term);
                    let is = self.raw_wait_level(current, term);
                    let changed = self.binary(1, was, BinaryOp::Ne, is);
                    self.binary(
                        1,
                        changed,
                        BinaryOp::And,
                        if kind == CounterKind::Rises { is } else { was },
                    )
                }
            };
            let gate_holds = gate.map(|gate| {
                let level = self.signal_level(gate.signal);
                self.equals(level, 1)
            });
            let edge = if let (Some(offset), Some(counter)) = (term.counter_offset, counter) {
                let seen = self.load_at(self.slots.baseline[process], offset, 32);
                let current = self.load(*counter, 32);
                let counted = self.binary(1, seen, BinaryOp::Ne, current);
                self.store_at(self.slots.baseline[process], offset, 32, current);
                if let Some(gated_offset) = term.gated_counter_offset {
                    let gated = gate.unwrap().counters.unwrap().gated;
                    let seen = self.load_at(self.slots.baseline[process], gated_offset, 32);
                    let current = self.load(gated, 32);
                    let accepted = self.binary(1, seen, BinaryOp::Ne, current);
                    let one = self.constant(1, 1);
                    let uncounted = self.binary(1, counted, BinaryOp::Xor, one);
                    let raw = self.binary(1, edge, BinaryOp::And, uncounted);
                    let raw = self.binary(1, raw, BinaryOp::And, gate_holds.unwrap());
                    self.binary(1, accepted, BinaryOp::Or, raw)
                } else {
                    let edge = self.binary(1, edge, BinaryOp::Or, counted);
                    gate_holds.map_or(edge, |gate| self.binary(1, edge, BinaryOp::And, gate))
                }
            } else {
                gate_holds.map_or(edge, |gate| self.binary(1, edge, BinaryOp::And, gate))
            };
            occurred = self.binary(1, occurred, BinaryOp::Or, edge);
            self.store_at(
                self.slots.baseline[process],
                term.value_offset,
                width,
                current,
            );
        }
        occurred
    }
}

#[cfg(hotspot_jit)]
impl Plan<'_> {
    /// Invalidate long change lists at their writers, after outlining so
    /// that event bodies, inlined kernels and generated NBA stores are all
    /// covered. On every entry host writes and restored state are unknown.
    pub(super) fn instrument_wait_flags(
        &self,
        program: &LaidOutProgram,
        unit: &mut Unit,
        wait_flags: &HashMap<(usize, usize), AbsoluteAddr>,
        callees: &mut [Cow<'_, Unit>],
    ) {
        let shared = program.shared_storage();
        let home = |a| shared.get(&a).copied().unwrap_or(a);
        let mut watches: HashMap<_, BTreeSet<_>> = HashMap::default();
        let mut all = BTreeSet::new();
        for (&(i, _), &flag) in wait_flags {
            let wait = self.kernels[i].as_ref().unwrap().wait.as_ref().unwrap();
            all.insert(flag);
            for signal in wait
                .terms
                .iter()
                .map(|t| t.0)
                .chain(wait.counters.iter().flatten().copied())
            {
                watches.entry(home(signal)).or_default().insert(flag);
            }
        }
        let functions = &program.runtime.runtime_schema.extern_functions;
        for (index, body) in std::iter::once(unit)
            .chain(callees.iter_mut().map(Cow::to_mut))
            .enumerate()
        {
            let mut next = body.register_map.keys().map(|r| r.0 + 1).max().unwrap_or(0);
            for (id, block) in &mut body.blocks {
                let mut marks = Vec::new();
                let mut marked = BTreeSet::new();
                if index == 0 && *id == body.entry_block_id {
                    marks.extend(all.iter().map(|&flag| (0, flag)));
                    marked.clone_from(&all);
                }
                for (pos, inst) in block.instructions.iter().enumerate() {
                    if let SIRInstruction::ExternCall { func, .. } = inst
                        && celox_sir::extern_abi::native_kernel_index(*func).is_some()
                    {
                        // These callees are themselves instrumented. They
                        // can also check a wait, consuming its flag.
                        marked.clear();
                        continue;
                    }
                    let mut mark = |&flag| {
                        if marked.insert(flag) {
                            marks.push((pos + 1, flag));
                        }
                    };
                    if makes_opaque_calls(inst, functions)
                        || inst.state_writes().objects().is_none()
                    {
                        all.iter().for_each(mark);
                    } else {
                        for write in written_storage(inst).filter(|w| w.region == STABLE_REGION) {
                            let address = write.absolute_addr();
                            if let Some(flags) = watches.get(&home(address)) {
                                flags.iter().for_each(&mut mark);
                            }
                        }
                        for write in written_storage(inst) {
                            marked.remove(&write.absolute_addr());
                        }
                    }
                }
                if marks.is_empty() {
                    continue;
                }
                let one = RegisterId(next);
                next += 1;
                body.register_map.insert(
                    one,
                    celox_sir::RegisterType::Bit {
                        width: SCHEDULER_FLAG_WIDTH,
                        signed: false,
                    },
                );
                let old = std::mem::take(&mut block.instructions);
                block.instructions.reserve(old.len() + marks.len() + 1);
                block
                    .instructions
                    .push(SIRInstruction::Imm(one, SIRValue::new(1u64)));
                let mut instructions = old.into_iter();
                let mut prev = 0;
                for (pos, flag) in marks {
                    block
                        .instructions
                        .extend(instructions.by_ref().take(pos - prev));
                    block.instructions.push(SIRInstruction::Store(
                        stable(flag),
                        SIROffset::Static(0),
                        SCHEDULER_FLAG_WIDTH,
                        one,
                        Vec::new(),
                        Vec::new(),
                    ));
                    prev = pos;
                }
                block.instructions.extend(instructions);
            }
        }
    }
}
