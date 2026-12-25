//! The domain waves of a slot with derived clocks, and the edges of counted
//! and gated events.
use super::*;

impl Plan<'_> {
    /// Whether a ready process runs before the domains an NBA
    /// publication triggered evaluate: one that waited on a domain
    /// event, or whose wait is reactive (IEEE 1800-2023 4.4-4.5, 9.4.2).
    /// A process a combinational change woke does not split a wave set
    /// whose domains publish together.
    pub(super) fn event_wait_resume(
        &self,
        g: &mut Generator<'_>,
        checks: &[WaitCheck<'_>],
        event_only: bool,
    ) -> celox_sir::RegisterId {
        let shared = g.shared.clone();
        let storage = |address: AbsoluteAddr| shared.get(&address).copied().unwrap_or(address);
        let signals: HashSet<_> = self
            .events
            .iter()
            .flat_map(|event| [storage(event.canonical), storage(event.signal)])
            .collect();
        let mut mask = g.constant(0, g.ready_bits);
        for check in checks.iter().filter(|check| {
            let on_event = check.wait.terms.iter().any(|(signal, kind)| {
                signals.contains(&storage(*signal))
                    && (!event_only || *kind != celox_design::CounterKind::Changes)
            });
            // An edge wait on any signal also runs first: its occurrence
            // is counted where the signal is written, and a later wave
            // would judge it from the settled level. An any-change wait
            // on a combinational signal does not: it counts the wave
            // set's settled changes once it publishes.
            let edge = check
                .wait
                .terms
                .iter()
                .any(|(_, kind)| *kind != celox_design::CounterKind::Changes);
            on_event || (!event_only && check.wait.reactive) || (event_only && edge)
        }) {
            let bit = g.single(check.ordinal, g.ready_bits);
            mask = g.binary(g.ready_bits, mask, BinaryOp::Or, bit);
        }
        let ready = g.load(g.slots.ready, g.ready_bits);
        let waiting = g.binary(g.ready_bits, ready, BinaryOp::And, mask);
        let zero = g.constant(0, g.ready_bits);
        g.binary(1, waiting, BinaryOp::Ne, zero)
    }

    /// The domains of a slot of a design with derived clocks, as the
    /// reference loop's waves run them: combinational logic settles; the
    /// domains of scheduled and counted edges evaluate together with
    /// those of all tracked events that settled to an active edge. A process
    /// may drive a gate input alongside a source clock, and the resulting
    /// edge must sample the same pre-NBA state (IEEE 1800-2023 4.5). After
    /// each wave commits and logic settles, the domains not run yet whose
    /// clocks moved to their active edge run in another, until none does.
    /// The domains run in the slot collect in `exit_arg`.
    /// Active-region domain waves, with NBA publication deferred until
    /// blocking-result edges have quiesced. The upper half of `exit_arg`
    /// holds the deferred-domain mask across the shared settle continuation.
    pub(super) fn batch_active(
        &self,
        g: &mut Generator<'_>,
        tracked: &[usize],
        slot_end: celox_sir::BlockId,
        finish_exit: celox_sir::BlockId,
        checks: &[WaitCheck<'_>],
        pick: celox_sir::BlockId,
        wave: celox_sir::BlockId,
    ) {
        if let Some(ordered) = self.ordered {
            self.batch_ordered(
                g,
                ordered,
                tracked,
                slot_end,
                finish_exit,
                checks,
                pick,
                wave,
            );
            return;
        }
        let slots = g.slots;
        let empty = g.constant(0, self.event_bits);
        g.store_at(slots.exit_arg, self.event_bits, self.event_bits, empty);
        let flush = g.b.new_block();
        let mask = g.b.alloc_bit(self.event_bits, false);
        let fire = g.b.new_block_with(vec![mask]);
        let judge = g.b.new_block();
        // A pass of the process phase settles before the domains; a
        // deferred one runs now.
        match &self.lazy {
            Some(_) => g.settle_then("active waves: before judging", judge),
            None => {
                g.b.seal_block(SIRTerminator::Jump(judge, Vec::new()));
            }
        }

        g.b.switch_to_block(judge);
        let active = g.load(slots.exit_arg, self.event_bits);
        let levels = g.load_levels();
        let stable = self.stable_edges(g, tracked, levels);
        let counted = self.counted_edges(g, true);
        let active = g.binary(self.event_bits, active, BinaryOp::Or, counted);
        let triggers = g.binary(self.event_bits, active, BinaryOp::Or, stable);
        let zero = g.constant(0, self.event_bits);
        g.store(slots.exit_arg, self.event_bits, triggers);
        let quiet = g.binary(1, triggers, BinaryOp::Eq, zero);
        g.count_judgment("active waves: first", quiet);
        let first = g.b.new_block();
        g.b.seal_block(SIRTerminator::Branch {
            cond: quiet,
            true_block: (flush, Vec::new()),
            false_block: (first, Vec::new()),
        });
        g.b.switch_to_block(first);
        g.b.seal_block(SIRTerminator::Jump(fire, vec![triggers]));

        // A wave after a commit: the domains not run yet whose clocks moved.
        g.b.switch_to_block(wave);
        let pending = g.load_at(slots.exit_arg, self.event_bits, self.event_bits);
        let zero = g.constant(0, self.event_bits);
        let post = g.binary(1, pending, BinaryOp::Eq, zero);
        g.if_bit(post, 0, |g| {
            self.observe_slot(g, tracked, checks, finish_exit, false)
        });
        if self
            .kernels
            .iter()
            .flatten()
            .any(|kernel| kernel.wait.is_some())
        {
            // A later derived domain can restore an expression's old value.
            // Match the reference round: remember the occurrence at this
            // settle and drain its ready processes after the domain waves.
            // Before this batch publishes its deferred domains, every
            // ready process runs first; after the publication, only a
            // process that waited on an edge of a domain event does:
            // processes the NBA region woke run in the Active region of
            // the next iteration, before the domains that same update
            // triggers publish their own nonblocking assignments (IEEE
            // 1800-2023 4.4-4.5, 9.4.2), while an any-change wait on a
            // counted signal counts the wave set's settled changes.
            g.check_waits(checks);
            let ready = g.load(slots.ready, g.ready_bits);
            let pending = g.load_at(slots.exit_arg, self.event_bits, self.event_bits);
            let zero = g.constant(0, self.event_bits);
            let before_nba = g.binary(1, pending, BinaryOp::Ne, zero);
            let zero = g.constant(0, g.ready_bits);
            let any_ready = g.binary(1, ready, BinaryOp::Ne, zero);
            let before_nba = g.binary(1, before_nba, BinaryOp::And, any_ready);
            let on_event = self.event_wait_resume(g, checks, true);
            let resume = g.binary(1, before_nba, BinaryOp::Or, on_event);
            let drain = g.b.new_block();
            let next = g.b.new_block();
            g.b.seal_block(SIRTerminator::Branch {
                cond: resume,
                true_block: (drain, Vec::new()),
                false_block: (next, Vec::new()),
            });
            g.b.switch_to_block(drain);
            let flag = g.constant(1, SCHEDULER_FLAG_WIDTH);
            g.store_at(
                slots.defer_limit_settle,
                celox_design::SCHEDULER_ACTIVE_RESUME_BIT,
                SCHEDULER_FLAG_WIDTH,
                flag,
            );
            g.b.seal_block(SIRTerminator::Jump(pick, Vec::new()));
            g.b.switch_to_block(next);
        }

        let fired = g.load(slots.exit_arg, self.event_bits);
        let levels = g.load_levels();
        let stable = self.stable_edges(g, tracked, levels);
        let counted = self.counted_edges(g, true);
        let stable = g.binary(self.event_bits, stable, BinaryOp::Or, counted);
        let all = g.ones(self.event_bits);
        let unfired = g.binary(self.event_bits, fired, BinaryOp::Xor, all);
        let ready = g.binary(self.event_bits, stable, BinaryOp::And, unfired);
        let zero = g.constant(0, self.event_bits);
        let quiet = g.binary(1, ready, BinaryOp::Eq, zero);
        g.count_judgment("active waves: later", quiet);
        let drained = g.b.new_block();
        let next = g.b.new_block();
        g.b.seal_block(SIRTerminator::Branch {
            cond: quiet,
            true_block: (drained, Vec::new()),
            false_block: (next, Vec::new()),
        });
        g.b.switch_to_block(next);
        let fired = g.binary(self.event_bits, fired, BinaryOp::Or, ready);
        g.store(slots.exit_arg, self.event_bits, fired);
        g.b.seal_block(SIRTerminator::Jump(fire, vec![ready]));

        g.b.switch_to_block(drained);
        let pending = g.load_at(slots.exit_arg, self.event_bits, self.event_bits);
        let zero = g.constant(0, self.event_bits);
        let empty = g.binary(1, pending, BinaryOp::Eq, zero);
        // A process resumed after the last publication may have queued a
        // nonblocking assignment that fires no domain: publish it through
        // the flush instead of ending the slot with it still staged. The
        // flush clears the resume bit, so the next drained wave ends it.
        let resumed = g.load_at(
            slots.defer_limit_settle,
            celox_design::SCHEDULER_ACTIVE_RESUME_BIT,
            SCHEDULER_FLAG_WIDTH,
        );
        let no_resume = g.constant(0, SCHEDULER_FLAG_WIDTH);
        let resumed = g.binary(1, resumed, BinaryOp::Ne, no_resume);
        let zero_bit = g.constant(0, 1);
        let pending_left = g.binary(1, empty, BinaryOp::Eq, zero_bit);
        let publish_first = g.binary(1, pending_left, BinaryOp::Or, resumed);
        g.b.seal_block(SIRTerminator::Branch {
            cond: publish_first,
            true_block: (flush, Vec::new()),
            false_block: (slot_end, Vec::new()),
        });

        // Evaluation commits blocking results immediately, while every NBA
        // stays in working state. Their Active-region edges settle and run
        // before this batch publishes any deferred domain (LRM 4.5).
        g.b.switch_to_block(fire);
        for &index in tracked {
            g.if_bit(mask, index, |g| {
                g.inline_event_writers(
                    &self.events[index],
                    self.events[index]
                        .eval_only
                        .as_ref()
                        .expect("split active domain"),
                    finish_exit,
                );
            });
        }
        let pending = g.load_at(slots.exit_arg, self.event_bits, self.event_bits);
        let pending = g.binary(self.event_bits, pending, BinaryOp::Or, mask);
        g.store_at(slots.exit_arg, self.event_bits, self.event_bits, pending);
        let mut active = g.constant(0, self.event_bits);
        for &index in &self.active {
            let bit = g.single(index, self.event_bits);
            active = g.binary(self.event_bits, active, BinaryOp::Or, bit);
        }
        let active = g.binary(self.event_bits, mask, BinaryOp::And, active);
        let zero = g.constant(0, self.event_bits);
        let committed = g.binary(1, active, BinaryOp::Ne, zero);
        let settle = g.b.new_block();
        g.b.seal_block(SIRTerminator::Branch {
            cond: committed,
            true_block: (settle, Vec::new()),
            false_block: (flush, Vec::new()),
        });
        g.b.switch_to_block(settle);
        g.settle_then("active waves: after an Active commit", wave);

        // No Active work remains: publish the deferred NBA results, then
        // judge the edges that those updates cause in another wave.
        g.b.switch_to_block(flush);
        let flag = g.constant(0, SCHEDULER_FLAG_WIDTH);
        g.store_at(
            slots.defer_limit_settle,
            celox_design::SCHEDULER_ACTIVE_RESUME_BIT,
            SCHEDULER_FLAG_WIDTH,
            flag,
        );
        let pending = g.load_at(slots.exit_arg, self.event_bits, self.event_bits);
        for &index in tracked {
            g.if_bit(pending, index, |g| {
                g.inline_event_writers(
                    &self.events[index],
                    self.events[index]
                        .apply
                        .as_ref()
                        .expect("split active domain"),
                    finish_exit,
                );
            });
        }
        let staged: Vec<&Staged> = self
            .kernels
            .iter()
            .flatten()
            .filter_map(|kernel| kernel.wait.as_ref())
            .flat_map(|wait| &wait.sites)
            .collect();
        g.publish(&staged);
        g.publish_service(
            self.service_function
                .filter(|_| !self.nba_processes.is_empty()),
            checks,
        );
        let empty = g.constant(0, self.event_bits);
        g.store_at(slots.exit_arg, self.event_bits, self.event_bits, empty);
        g.settle_then("active waves: after NBA publication", wave);
    }

    pub(super) fn batch(
        &self,
        g: &mut Generator<'_>,
        tracked: &[usize],
        slot_end: celox_sir::BlockId,
        finish_exit: celox_sir::BlockId,
        checks: &[WaitCheck<'_>],
        pick: celox_sir::BlockId,
        resume: Option<celox_sir::BlockId>,
    ) {
        let slots = g.slots;
        let wave = g.b.new_block();
        let mask = g.b.alloc_bit(self.event_bits, false);
        let fire = g.b.new_block_with(vec![mask]);
        let judge = g.b.new_block();
        // A pass of the process phase settles before the domains; a
        // deferred one runs now.
        match &self.lazy {
            Some(_) => g.settle_then("waves: before judging", judge),
            None => {
                g.b.seal_block(SIRTerminator::Jump(judge, Vec::new()));
            }
        }

        g.b.switch_to_block(judge);
        let active = g.load(slots.exit_arg, self.event_bits);
        let levels = g.load_levels();
        let stable = self.stable_edges(g, tracked, levels);
        let counted = self.counted_edges(g, true);
        let active = g.binary(self.event_bits, active, BinaryOp::Or, counted);
        let triggers = g.binary(self.event_bits, active, BinaryOp::Or, stable);
        let zero = g.constant(0, self.event_bits);
        g.store(slots.exit_arg, self.event_bits, triggers);
        let quiet = g.binary(1, triggers, BinaryOp::Eq, zero);
        g.count_judgment("waves: first", quiet);
        let first = g.b.new_block();
        let flush_only = g.b.new_block();
        g.b.seal_block(SIRTerminator::Branch {
            cond: quiet,
            true_block: (flush_only, Vec::new()),
            false_block: (first, Vec::new()),
        });
        g.b.switch_to_block(flush_only);
        let staged: Vec<&Staged> = self
            .kernels
            .iter()
            .flatten()
            .filter_map(|kernel| kernel.wait.as_ref())
            .flat_map(|wait| &wait.sites)
            .collect();
        g.publish(&staged);
        g.publish_service(
            self.service_function
                .filter(|_| !self.nba_processes.is_empty()),
            checks,
        );
        g.settle_then("waves: after NBA publication without domains", wave);
        g.b.switch_to_block(first);
        g.b.seal_block(SIRTerminator::Jump(fire, vec![triggers]));

        // A wave after a commit: the domains not run yet whose clocks moved.
        g.b.switch_to_block(wave);
        self.observe_slot(g, tracked, checks, finish_exit, false);
        if self
            .kernels
            .iter()
            .flatten()
            .any(|kernel| kernel.wait.is_some())
        {
            // A later derived domain can restore an expression's old value.
            // Match the reference round: remember the occurrence at this
            // settle and drain its ready processes after the domain waves.
            // Processes the NBA region woke run in the Active region of
            // the next iteration, before the domains that same update
            // triggers publish their own nonblocking assignments (IEEE
            // 1800-2023 4.4-4.5, 9.4.2).
            g.check_waits(checks);
            if resume.is_some() {
                let more = self.event_wait_resume(g, checks, true);
                let drain = g.b.new_block();
                let next = g.b.new_block();
                g.b.seal_block(SIRTerminator::Branch {
                    cond: more,
                    true_block: (drain, Vec::new()),
                    false_block: (next, Vec::new()),
                });
                g.b.switch_to_block(drain);
                let flag = g.constant(1, SCHEDULER_FLAG_WIDTH);
                g.store_at(
                    slots.defer_limit_settle,
                    celox_design::SCHEDULER_ACTIVE_RESUME_BIT,
                    SCHEDULER_FLAG_WIDTH,
                    flag,
                );
                g.b.seal_block(SIRTerminator::Jump(pick, Vec::new()));
                g.b.switch_to_block(next);
            }
        }

        let fired = g.load(slots.exit_arg, self.event_bits);
        let levels = g.load_levels();
        let stable = self.stable_edges(g, tracked, levels);
        let counted = self.counted_edges(g, true);
        let stable = g.binary(self.event_bits, stable, BinaryOp::Or, counted);
        let all = g.ones(self.event_bits);
        let unfired = g.binary(self.event_bits, fired, BinaryOp::Xor, all);
        let ready = g.binary(self.event_bits, stable, BinaryOp::And, unfired);
        let zero = g.constant(0, self.event_bits);
        let quiet = g.binary(1, ready, BinaryOp::Eq, zero);
        g.count_judgment("waves: later", quiet);
        let next = g.b.new_block();
        // A process resumed after the last wave may have queued a
        // nonblocking assignment that fires no domain: publish it at the
        // wave's commit instead of ending the slot with it still staged.
        let quiet_block = g.b.new_block();
        g.b.seal_block(SIRTerminator::Branch {
            cond: quiet,
            true_block: (quiet_block, Vec::new()),
            false_block: (next, Vec::new()),
        });
        g.b.switch_to_block(quiet_block);
        let resumed = g.load_at(
            slots.defer_limit_settle,
            celox_design::SCHEDULER_ACTIVE_RESUME_BIT,
            SCHEDULER_FLAG_WIDTH,
        );
        let no_resume = g.constant(0, SCHEDULER_FLAG_WIDTH);
        let resumed = g.binary(1, resumed, BinaryOp::Ne, no_resume);
        let publish = g.b.new_block();
        g.b.seal_block(SIRTerminator::Branch {
            cond: resumed,
            true_block: (publish, Vec::new()),
            false_block: (slot_end, Vec::new()),
        });
        g.b.switch_to_block(publish);
        let clear = g.constant(0, SCHEDULER_FLAG_WIDTH);
        g.store_at(
            slots.defer_limit_settle,
            celox_design::SCHEDULER_ACTIVE_RESUME_BIT,
            SCHEDULER_FLAG_WIDTH,
            clear,
        );
        g.publish(&staged);
        g.publish_service(
            self.service_function
                .filter(|_| !self.nba_processes.is_empty()),
            checks,
        );
        g.settle_then("waves: after a resumed process's publication", wave);
        g.b.switch_to_block(next);
        let fired = g.binary(self.event_bits, fired, BinaryOp::Or, ready);
        g.store(slots.exit_arg, self.event_bits, fired);
        g.b.seal_block(SIRTerminator::Jump(fire, vec![ready]));

        // A wave: one domain evaluates and commits at once, several
        // evaluate, then commit, in event order; then logic settles.
        g.b.switch_to_block(fire);
        let zero = g.constant(0, self.event_bits);
        let one = g.constant(1, self.event_bits);
        let lower = g.binary(self.event_bits, mask, BinaryOp::Sub, one);
        let others = g.binary(self.event_bits, mask, BinaryOp::And, lower);
        let single = g.binary(1, others, BinaryOp::Eq, zero);
        if g.profiling() {
            let several = g.binary(1, others, BinaryOp::Ne, zero);
            g.count_if(ActivationKind::DomainJudge, "several", several, |_| {
                "waves".into()
            });
        }
        let alone = g.b.new_block();
        let together = g.b.new_block();
        let committed = g.b.new_block();
        g.b.seal_block(SIRTerminator::Branch {
            cond: single,
            true_block: (alone, Vec::new()),
            false_block: (together, Vec::new()),
        });
        g.b.switch_to_block(alone);
        for &index in tracked {
            g.if_bit(mask, index, |g| {
                let event = &self.events[index];
                if event
                    .eval_apply
                    .iter()
                    .any(|unit| fails(unit) || emits_finish(unit, &self.finish_sites))
                {
                    let eval = event
                        .eval_only
                        .as_ref()
                        .expect("derived domains have separate units");
                    let apply = event
                        .apply
                        .as_ref()
                        .expect("derived domains have separate units");
                    if let Some(guard) = &event.termination_guard {
                        let split_block = g.b.new_block();
                        let fast_block = g.b.new_block();
                        let done = g.b.new_block();
                        guard.emit(g, split_block, fast_block);

                        g.b.switch_to_block(split_block);
                        g.inline_event_writers(event, eval, finish_exit);
                        g.inline_event_writers(event, apply, finish_exit);
                        g.b.seal_block(SIRTerminator::Jump(done, Vec::new()));

                        g.b.switch_to_block(fast_block);
                        g.inline_event_writers(event, &event.eval_apply, finish_exit);
                        g.b.seal_block(SIRTerminator::Jump(done, Vec::new()));

                        g.b.switch_to_block(done);
                    } else {
                        // The reference stops after an evaluation unit that
                        // ends the run, before publishing its deferred NBAs.
                        // A combined unit would publish them before `inline`
                        // can inspect the finish flag.
                        for units in [eval, apply] {
                            g.inline_event_writers(event, units, finish_exit);
                        }
                    }
                } else {
                    g.inline_event_writers(event, &event.eval_apply, finish_exit);
                }
            });
        }
        g.b.seal_block(SIRTerminator::Jump(committed, Vec::new()));
        g.b.switch_to_block(together);
        if tracked.len() > 1 {
            for phase in [Phase::Evaluate, Phase::Apply] {
                for &index in tracked {
                    let event = &self.events[index];
                    let units = match phase {
                        Phase::Evaluate => event.eval_only.as_ref(),
                        Phase::Apply => event.apply.as_ref(),
                    }
                    .expect("tracked events have their units (`Plan::new`)");
                    g.if_bit(mask, index, |g| {
                        g.inline_event_writers(event, units, finish_exit);
                    });
                }
            }
        }
        g.b.seal_block(SIRTerminator::Jump(committed, Vec::new()));
        g.b.switch_to_block(committed);
        g.publish(&staged);
        g.publish_service(
            self.service_function
                .filter(|_| !self.nba_processes.is_empty()),
            checks,
        );
        g.settle_then("waves: after a wave", wave);
        if let Some(resume_block) = resume {
            g.b.switch_to_block(resume_block);
            g.b.seal_block(SIRTerminator::Jump(wave, Vec::new()));
        }
    }

    /// Consume counted occurrences at the same settle boundaries as the
    /// reference work list. A pulse remains an event after its level returns.
    pub(super) fn counted_edges(&self, g: &mut Generator<'_>, consume: bool) -> RegisterId {
        let mut edges = g.constant(0, self.event_bits);
        for counted in &self.counted {
            let seen = g.load_at(g.slots.levels, counted.baseline_offset, 32);
            let current = g.load(counted.counter, 32);
            let changed = g.binary(1, seen, BinaryOp::Ne, current);
            if consume {
                g.store_at(g.slots.levels, counted.baseline_offset, 32, current);
            }
            for &event in &counted.events {
                let bit = g.event_bit(changed, event);
                edges = g.binary(self.event_bits, edges, BinaryOp::Or, bit);
            }
        }
        edges
    }

    /// Reference `judge_derived_edges`: capture gate edges at the first
    /// settle after clock sources run, before newly woken processes run.
    /// Only positive-delay kernels and host clocks drive event signals;
    /// each runs once before this first settle. Later domain waves already
    /// track transitions from the baselines recorded here.
    pub(super) fn judge_gates(&self, g: &mut Generator<'_>, tracked: &[usize]) {
        if self.gating.is_empty() {
            return;
        }
        let slots = g.slots;
        let judged = g.load_at(
            slots.defer_limit_settle,
            GATES_JUDGED_BIT,
            SCHEDULER_FLAG_WIDTH,
        );
        let first = g.b.new_block();
        let done = g.b.new_block();
        g.b.seal_block(SIRTerminator::Branch {
            cond: judged,
            true_block: (done, Vec::new()),
            false_block: (first, Vec::new()),
        });
        g.b.switch_to_block(first);
        let mut active = g.load(slots.exit_arg, self.event_bits);
        let levels = g.load_levels();
        let (active, updated) = match self.judge_gates_batched(g, tracked, levels, active) {
            Some(judged) => judged,
            None => {
                let mut updated = levels;
                for (source, gated) in &self.gating {
                    let was = g.saved_level(levels, position(tracked, *source));
                    let is = g.level(&self.events[*source]);
                    let changed = g.binary(1, was, BinaryOp::Ne, is);
                    for &clock in gated {
                        let bit = position(tracked, clock);
                        let was = g.saved_level(levels, bit);
                        let is = g.level(&self.events[clock]);
                        let edge = g.settled_edge(&self.events[clock], was, is);
                        let edge = g.binary(1, edge, BinaryOp::And, changed);
                        let edge = g.event_bit(edge, clock);
                        active = g.binary(self.event_bits, active, BinaryOp::Or, edge);
                        let level = g.b.alloc_bit(g.level_width(), false);
                        let prior = g.saved_level(updated, bit);
                        g.b.emit(SIRInstruction::Mux(level, changed, is, prior));
                        updated = g.replace_level(updated, level, bit);
                    }
                }
                (active, updated)
            }
        };
        g.store_levels(updated);
        g.store(slots.exit_arg, self.event_bits, active);
        let one = g.constant(1, SCHEDULER_FLAG_WIDTH);
        g.store_at(
            slots.defer_limit_settle,
            GATES_JUDGED_BIT,
            SCHEDULER_FLAG_WIDTH,
            one,
        );
        g.b.seal_block(SIRTerminator::Jump(done, Vec::new()));
        g.b.switch_to_block(done);
    }

    /// [`Self::judge_gates`] as bit planes over the tracked positions, when
    /// the event word fits in one machine word: the gated clocks a changed
    /// source judges form a mask, their current levels form one word (two in
    /// four-state mode), and the edge formulas run once per word instead of
    /// once per clock. Returns the active edges and the updated levels, or
    /// `None` where the per-clock form is needed.
    fn judge_gates_batched(
        &self,
        g: &mut Generator<'_>,
        tracked: &[usize],
        levels: Levels,
        active: RegisterId,
    ) -> Option<(RegisterId, Levels)> {
        let width = self.event_bits;
        if width > 64 || tracked.len() > width {
            return None;
        }
        let four_state = g.four_state.is_some();
        let zero = g.constant(0, width);
        // The positions whose clocks a changed source judges.
        let mut judged = zero;
        for (source, gated) in &self.gating {
            let was = g.saved_level(levels, position(tracked, *source));
            let is = g.level(&self.events[*source]);
            let changed = g.binary(1, was, BinaryOp::Ne, is);
            let mask = gated.iter().fold(BigUint::default(), |mask, &clock| {
                mask | (BigUint::from(1u8) << position(tracked, clock))
            });
            let mask = g.wide_constant(mask, width);
            let selected = g.b.alloc_bit(width, false);
            g.b.emit(SIRInstruction::Mux(selected, changed, mask, zero));
            judged = g.binary(width, judged, BinaryOp::Or, selected);
        }
        // The current levels of the gated clocks, at their positions, and
        // the positions of each edge kind.
        let mut clocks: Vec<usize> = self
            .gating
            .iter()
            .flat_map(|(_, gated)| gated.iter().copied())
            .collect();
        clocks.sort_unstable_by_key(|&clock| position(tracked, clock));
        clocks.dedup();
        let mut is_values = zero;
        let mut is_unknown = four_state.then_some(zero);
        let (mut rising, mut falling, mut toggling) =
            (BigUint::default(), BigUint::default(), BigUint::default());
        for &clock in &clocks {
            let bit = position(tracked, clock);
            let event = &self.events[clock];
            let one = BigUint::from(1u8) << bit;
            if event.any_settled {
                toggling |= one;
            } else if event.active != 0 {
                rising |= one;
            } else {
                falling |= one;
            }
        }
        let place_lanes =
            |g: &mut Generator<'_>, acc: RegisterId, lanes: RegisterId, len: usize, base: usize| {
                let widened = if len == width {
                    lanes
                } else {
                    g.widen_to(lanes, len, width)
                };
                let shifted = if base == 0 {
                    widened
                } else {
                    let shift = g.constant(base as u64, width);
                    g.binary(width, widened, BinaryOp::Shl, shift)
                };
                g.binary(width, acc, BinaryOp::Or, shifted)
            };
        let mut rest = clocks.as_slice();
        while let Some((&clock, tail)) = rest.split_first() {
            let base_bit = position(tracked, clock);
            let contig_len = rest
                .iter()
                .enumerate()
                .take_while(|&(lane, &c)| position(tracked, c) == base_bit + lane)
                .count();
            if let Some((val_lanes, unk_lanes, len)) =
                self.sample_clock_bytes(g, &rest[..contig_len])
            {
                is_values = place_lanes(g, is_values, val_lanes, len, base_bit);
                if let (Some(acc_unk), Some(unk)) = (is_unknown, unk_lanes) {
                    is_unknown = Some(place_lanes(g, acc_unk, unk, len, base_bit));
                }
                rest = &rest[len..];
            } else {
                let level = g.level(&self.events[clock]);
                let (val, unk) = g.level_planes(level);
                let set = g.bit_of(val, base_bit, width);
                is_values = g.binary(width, is_values, BinaryOp::Or, set);
                if let (Some(acc_unk), Some(unk)) = (is_unknown, unk) {
                    let set_unk = g.bit_of(unk, base_bit, width);
                    is_unknown = Some(g.binary(width, acc_unk, BinaryOp::Or, set_unk));
                }
                rest = tail;
            }
        }
        let was = levels.values;
        let is = is_values;
        let all = g.ones(width);
        let not_was = g.binary(width, was, BinaryOp::Xor, all);
        let not_is = g.binary(width, is, BinaryOp::Xor, all);
        let (rises, falls, toggles) =
            if let Some((old_unknown, new_unknown)) = levels.unknown.zip(is_unknown) {
                let both_unknown = g.binary(width, old_unknown, BinaryOp::And, new_unknown);
                let some_known = g.binary(width, both_unknown, BinaryOp::Xor, all);
                // Table 9-2 rising: (was != 1) & (is != 0) & !(was_u & is_u)
                let rise_leaves = g.binary(width, not_was, BinaryOp::Or, old_unknown);
                let rise_reaches = g.binary(width, is, BinaryOp::Or, new_unknown);
                let rises = g.binary(width, rise_leaves, BinaryOp::And, rise_reaches);
                let rises = g.binary(width, rises, BinaryOp::And, some_known);
                // Table 9-2 falling: (was != 0) & (is != 1) & !(was_u & is_u)
                let fall_leaves = g.binary(width, was, BinaryOp::Or, old_unknown);
                let fall_reaches = g.binary(width, not_is, BinaryOp::Or, new_unknown);
                let falls = g.binary(width, fall_leaves, BinaryOp::And, fall_reaches);
                let falls = g.binary(width, falls, BinaryOp::And, some_known);
                // Any settled change: value bit or unknown bit differs.
                let val_diff = g.binary(width, was, BinaryOp::Xor, is);
                let unk_diff = g.binary(width, old_unknown, BinaryOp::Xor, new_unknown);
                let toggles = g.binary(width, val_diff, BinaryOp::Or, unk_diff);
                (rises, falls, toggles)
            } else {
                let rises = g.binary(width, not_was, BinaryOp::And, is);
                let falls = g.binary(width, was, BinaryOp::And, not_is);
                let toggles = g.binary(width, was, BinaryOp::Xor, is);
                (rises, falls, toggles)
            };
        let mut edges = zero;
        for (kind_edges, lanes) in [(rises, rising), (falls, falling), (toggles, toggling)] {
            if lanes == BigUint::default() {
                continue;
            }
            let lanes = g.wide_constant(lanes, width);
            let masked = g.binary(width, kind_edges, BinaryOp::And, lanes);
            edges = g.binary(width, edges, BinaryOp::Or, masked);
        }
        let edges = g.binary(width, edges, BinaryOp::And, judged);
        // From tracked positions to event indices.
        let edges = if clocks
            .iter()
            .all(|&clock| position(tracked, clock) == clock)
        {
            edges
        } else {
            let mut by_index = zero;
            for &clock in &clocks {
                let lane = g.mask_bit(edges, position(tracked, clock));
                let bit = g.event_bit(lane, clock);
                by_index = g.binary(width, by_index, BinaryOp::Or, bit);
            }
            by_index
        };
        let active = g.binary(width, active, BinaryOp::Or, edges);
        let kept_mask = g.binary(width, judged, BinaryOp::Xor, all);
        let kept = g.binary(width, was, BinaryOp::And, kept_mask);
        let moved = g.binary(width, is, BinaryOp::And, judged);
        let values = g.binary(width, kept, BinaryOp::Or, moved);
        let unknown = levels.unknown.zip(is_unknown).map(|(old_u, new_u)| {
            let kept_u = g.binary(width, old_u, BinaryOp::And, kept_mask);
            let moved_u = g.binary(width, new_u, BinaryOp::And, judged);
            g.binary(width, kept_u, BinaryOp::Or, moved_u)
        });
        Some((active, Levels { values, unknown }))
    }

    /// The tracked events whose levels moved to their active edge against
    /// `levels`, their baselines, as bits by event index.
    pub(super) fn stable_edges(
        &self,
        g: &mut Generator<'_>,
        tracked: &[usize],
        levels: Levels,
    ) -> RegisterId {
        let current = self.sample_clock_levels(g, tracked);
        self.edges_between(g, tracked, levels, current)
    }

    /// Baselines use tracked positions; wave masks use event indices.
    pub(super) fn edges_between(
        &self,
        g: &mut Generator<'_>,
        tracked: &[usize],
        levels: Levels,
        current: Levels,
    ) -> RegisterId {
        if tracked.len() >= 4 {
            return self.batched_stable_edges(g, tracked, levels, current);
        }
        let mut edges = g.constant(0, self.event_bits);
        for (position, &index) in tracked.iter().enumerate() {
            let was = g.saved_level(levels, position);
            let is = g.saved_level(current, position);
            let edge = g.settled_edge(&self.events[index], was, is);
            let bit = g.event_bit(edge, index);
            edges = g.binary(self.event_bits, edges, BinaryOp::Or, bit);
        }
        edges
    }

    pub(super) fn save_clock_levels(&self, g: &mut Generator<'_>, tracked: &[usize]) {
        let levels = self.sample_clock_levels(g, tracked);
        g.store_levels(levels);
    }

    /// Sample the tracked positions, leaving the unused high lanes at zero.
    pub(super) fn sample_clock_levels(&self, g: &mut Generator<'_>, tracked: &[usize]) -> Levels {
        let width = self.event_bits;
        let mut values = Vec::new();
        let mut unknowns = Vec::new();
        let mut rest = tracked;
        while let Some((&index, tail)) = rest.split_first() {
            if let Some((value, unknown, len)) = self.sample_clock_bytes(g, rest) {
                values.push(value);
                unknowns.extend(unknown);
                rest = &rest[len..];
            } else {
                let level = g.level(&self.events[index]);
                let (value, unknown) = g.level_planes(level);
                values.push(value);
                unknowns.extend(unknown);
                rest = tail;
            }
        }
        let four_state = g.four_state.is_some();
        let mut pack = |mut parts: Vec<RegisterId>| {
            if tracked.len() < width {
                parts.push(g.constant(0, width - tracked.len()));
            }
            if parts.len() == 1 {
                return parts[0];
            }
            parts.reverse();
            let plane = g.b.alloc_bit(width, false);
            g.b.emit(SIRInstruction::Concat(plane, parts));
            plane
        };
        Levels {
            values: pack(values),
            unknown: four_state.then(|| pack(unknowns)),
        }
    }

    /// Gather the low bits of consecutive one-bit state bytes into bit planes.
    ///
    /// Two-state one-bit signals occupy 1 byte each (`[v0, v1, ..., v7]`), so
    /// one 64-bit `ReadState` load gathers up to 8 signals. Four-state one-bit
    /// signals occupy 2 bytes each (`[v0, m0, v1, m1, v2, m2, v3, m3]`), so
    /// one 64-bit `ReadState` load gathers both value and mask planes for up
    /// to 4 signals with zero cross-lane carry.
    fn sample_clock_bytes(
        &self,
        g: &mut Generator<'_>,
        events: &[usize],
    ) -> Option<(RegisterId, Option<RegisterId>, usize)> {
        if events.len() < 2 || g.outlined.is_none() {
            return None;
        }
        let layout = g.program.layout();
        let first_event = &self.events[events[0]];
        if first_event.width != 1 || layout.unpacked_arrays.contains_key(&first_event.signal) {
            return None;
        }
        let first_four_state = g.keeps_unknowns(first_event.signal);
        let base = layout.offsets.get(&first_event.signal).copied()?;
        if base.checked_add(8)? > layout.total_size {
            return None;
        }

        if first_four_state {
            if layout.plane_size(&first_event.signal) != 1 {
                return None;
            }
            let offset = |index: usize| {
                let event = &self.events[index];
                if event.width != 1
                    || !g.keeps_unknowns(event.signal)
                    || layout.unpacked_arrays.contains_key(&event.signal)
                    || layout.plane_size(&event.signal) != 1
                {
                    return None;
                }
                layout.offsets.get(&event.signal).copied()
            };
            let len = events
                .iter()
                .take(4)
                .enumerate()
                .take_while(|&(lane, &event)| offset(event) == Some(base + lane * 2))
                .count();
            if len < 2 {
                return None;
            }
            let address = g.constant(base as u64, 64);
            let word = g.native_load(
                celox_sir::native_memory::NativeMemoryOp::ReadState,
                vec![address],
            );
            let mask = g.constant(0x0001_0001_0001_0001, 64);
            let stride = g.constant(0x0001_0002_0004_0008, 64);
            // Bit 0 of bytes 0, 2, 4, 6 lands at bits 48..51 with no bit overlap.
            let v_bits = g.binary(64, word, BinaryOp::And, mask);
            let v_prod = g.binary(64, v_bits, BinaryOp::Mul, stride);
            let v_lanes = g.b.alloc_bit(len, false);
            g.b.emit(SIRInstruction::Slice(v_lanes, v_prod, 48, len));
            // Bit 0 of bytes 1, 3, 5, 7 lands at bits 48..51 after shifting by 8.
            let eight = g.constant(8, 64);
            let shifted = g.binary(64, word, BinaryOp::Shr, eight);
            let m_bits = g.binary(64, shifted, BinaryOp::And, mask);
            let m_prod = g.binary(64, m_bits, BinaryOp::Mul, stride);
            let m_lanes = g.b.alloc_bit(len, false);
            g.b.emit(SIRInstruction::Slice(m_lanes, m_prod, 48, len));
            return Some((v_lanes, Some(m_lanes), len));
        }

        if events.len() < 3 {
            return None;
        }
        let offset = |index: usize| {
            let event = &self.events[index];
            if event.width != 1
                || g.keeps_unknowns(event.signal)
                || layout.unpacked_arrays.contains_key(&event.signal)
            {
                return None;
            }
            layout.offsets.get(&event.signal).copied()
        };
        let len = events
            .iter()
            .take(8)
            .enumerate()
            .take_while(|&(lane, &event)| offset(event) == Some(base + lane))
            .count();
        if len < 3 {
            return None;
        }
        let address = g.constant(base as u64, 64);
        let word = g.native_load(
            celox_sir::native_memory::NativeMemoryOp::ReadState,
            vec![address],
        );
        let mask = g.constant(0x0101_0101_0101_0101, 64);
        let bits = g.binary(64, word, BinaryOp::And, mask);
        // The high byte of the product contains bit 0 of each input byte in address order.
        let stride = g.constant(0x0102_0408_1020_4080, 64);
        let product = g.binary(64, bits, BinaryOp::Mul, stride);
        let lanes = g.b.alloc_bit(len, false);
        g.b.emit(SIRInstruction::Slice(lanes, product, 56, len));
        let unknown = g.four_state.is_some().then(|| g.constant(0, len));
        Some((lanes, unknown, len))
    }
    /// Judge independent edges as bit planes, in chunks of at most one word.
    /// Baselines use tracked positions; the result uses event indices, which
    /// need not be contiguous. No level or event is published by this check.
    fn batched_stable_edges(
        &self,
        g: &mut Generator<'_>,
        tracked: &[usize],
        levels: Levels,
        current: Levels,
    ) -> RegisterId {
        let zero = g.constant(0, 1);
        let mut result = vec![zero; self.event_bits];
        for (chunk, events) in tracked.chunks(64).enumerate() {
            let width = events.len();
            let mut falling = 0u64;
            let mut any_change = 0u64;
            for (bit, &index) in events.iter().enumerate() {
                let event = &self.events[index];
                if event.active == 0 {
                    falling |= 1u64 << bit;
                }
                if event.any_settled {
                    any_change |= 1u64 << bit;
                }
            }
            let slice = |g: &mut Generator<'_>, source: RegisterId| {
                let result = g.b.alloc_bit(width, false);
                g.b.emit(SIRInstruction::Slice(result, source, chunk * 64, width));
                result
            };
            let was = slice(g, levels.values);
            let is = slice(g, current.values);
            // Invert both value planes of falling-edge lanes. Their masks
            // stay unchanged, turning the same edge formula into negedge.
            let falling = g.constant(falling, width);
            let was = g.binary(width, was, BinaryOp::Xor, falling);
            let is = g.binary(width, is, BinaryOp::Xor, falling);
            let all = g.ones(width);
            let not_was = g.binary(width, was, BinaryOp::Xor, all);
            let mut changed = (any_change != 0).then(|| g.binary(width, was, BinaryOp::Xor, is));
            let edges =
                if let Some((old_unknown, new_unknown)) = levels.unknown.zip(current.unknown) {
                    let old_unknown = slice(g, old_unknown);
                    let new_unknown = slice(g, new_unknown);
                    if let Some(values) = changed {
                        let masks = g.binary(width, old_unknown, BinaryOp::Xor, new_unknown);
                        changed = Some(g.binary(width, values, BinaryOp::Or, masks));
                    }
                    // Table 9-2: leave known zero or reach known one, excluding
                    // all unknown-to-unknown transitions (including X <-> Z).
                    let leaves = g.binary(width, not_was, BinaryOp::Or, old_unknown);
                    let reaches = g.binary(width, is, BinaryOp::Or, new_unknown);
                    let both_unknown = g.binary(width, old_unknown, BinaryOp::And, new_unknown);
                    let some_known = g.binary(width, both_unknown, BinaryOp::Xor, all);
                    let edges = g.binary(width, leaves, BinaryOp::And, reaches);
                    g.binary(width, edges, BinaryOp::And, some_known)
                } else {
                    g.binary(width, not_was, BinaryOp::And, is)
                };
            let edges = if let Some(changed) = changed {
                let any = g.constant(any_change, width);
                let ordinary = g.binary(width, any, BinaryOp::Xor, all);
                let edges = g.binary(width, edges, BinaryOp::And, ordinary);
                let changed = g.binary(width, changed, BinaryOp::And, any);
                g.binary(width, edges, BinaryOp::Or, changed)
            } else {
                edges
            };
            for (bit, &index) in events.iter().enumerate() {
                let lane = g.b.alloc_bit(1, false);
                g.b.emit(SIRInstruction::Slice(lane, edges, bit, 1));
                result[index] = lane;
            }
        }
        result.reverse();
        let edges = g.b.alloc_bit(self.event_bits, false);
        g.b.emit(SIRInstruction::Concat(edges, result));
        edges
    }
}
