//! Tight inner slot loop for single-delay-kernel, single-edge designs.
//!
//! When a design has one compiled process kernel that only suspends with a
//! positive delay (e.g. `always #5 clk = ~clk;`), one edged clock domain,
//! lazy settles with no eager slice, no waits/host clocks/NBAs/waves, and no
//! host inputs or observers active, the compiled scheduler can step
//! consecutive half-cycles without round-tripping through `next_slot`,
//! `start_slot`, `pick_kernel`, and `settle_pass` on every toggle.
use super::*;

pub(super) struct FastLoopConfig {
    pub(super) kernel_index: usize,
    pub(super) ordinal: usize,
    pub(super) event_index: usize,
    /// Constant positive delay if every `Delay` return writes the same literal;
    /// otherwise loaded from `process.delay` after running the kernel.
    pub(super) const_delay: Option<u64>,
    /// Latest slot timestamp safe to execute in the fast loop without risking
    /// `u64::MAX` delay overflow before a deferred settle (`lazy.latest`).
    pub(super) latest: u64,
    /// True when the kernel can only return `ProcessStatus::Delay` (never `Done`).
    pub(super) always_delay: bool,
    pub(super) heap_only: bool,
    pub(super) clear_guard_valid: bool,
}

impl Plan<'_> {
    /// Whether this plan qualifies for the single-delay-clock fast loop.
    pub(super) fn single_delay_clock_fast_loop_config(
        &self,
        g: &Generator<'_>,
        cx: &Slot<'_>,
        nbas: &Option<nba::Sites>,
        guards: &Option<ordered::Guards>,
        updates: Option<u32>,
        heap_mode: super::NativeSlotEnd,
    ) -> Result<FastLoopConfig, &'static str> {
        let reject = |why: &'static str| -> Result<FastLoopConfig, &'static str> {
            tracing::debug!(reason = why, "single-delay-clock fast loop skipped");
            Err(why)
        };
        if g.profiling() {
            return reject("profiling");
        }
        let heap_only = match heap_mode {
            super::NativeSlotEnd::None => false,
            super::NativeSlotEnd::HeapOnly => true,
            super::NativeSlotEnd::ServiceCall => return reject("heap_mode=ServiceCall"),
        };
        let &[(kernel_index, None)] = cx.delays else {
            return reject("delays != [(k, None)]");
        };
        let Some(kernel) = self.kernels.get(kernel_index).and_then(Option::as_ref) else {
            return reject("kernel missing");
        };
        let Some(&ordinal) = cx.ordinals.get(kernel_index) else {
            return reject("ordinal missing");
        };
        if !cx.waits.is_empty() {
            return reject("waits");
        }
        if !cx.checks.is_empty() {
            return reject("checks");
        }
        if !self.clocks.is_empty() {
            return reject("clocks");
        }
        if nbas.is_some() {
            return reject("nbas");
        }
        if updates.is_some() {
            return reject("updates");
        }
        if !self.inactive.is_empty() {
            return reject("inactive");
        }
        if !cx.deferred.is_empty() {
            return reject("deferred");
        }
        if cx.assertions {
            return reject("assertions");
        }
        if self.nba_processes.contains(&kernel_index) {
            return reject("nba_processes");
        }
        if self.service_processes.contains(&kernel_index) {
            return reject("service_processes");
        }
        if !self.gating.is_empty() {
            return reject("gating");
        }
        if !self.derived.is_empty() {
            return reject("derived");
        }
        if !self.counted.is_empty() {
            return reject("counted");
        }
        if !self.active.is_empty() {
            return reject("active");
        }
        if self.ordered.is_some() {
            return reject("ordered");
        }
        if self.cyclic {
            return reject("cyclic");
        }
        if self.observers.is_some() {
            return reject("observers");
        }
        if !cx.schema.sample_shadows.is_empty() {
            return reject("sample_shadows");
        }
        if !cx.schema.time_slots.is_empty() {
            return reject("time_slots");
        }
        if self.events.iter().any(|event| event.any_settled) {
            return reject("any_settled");
        }
        if cx.edged.len() != 1 {
            return reject("edged.len != 1");
        }
        let event_index = cx.edged[0];
        if cx.tracked != [event_index] {
            return reject("tracked != [event_index]");
        }
        if kernel.writes != [event_index] {
            return reject("kernel.writes != [event_index]");
        }
        let event = &self.events[event_index];
        if g.settle_reads(event.signal) {
            return reject("settle_reads(event.signal)");
        }
        let Some(lazy) = self.lazy.as_ref() else {
            return reject("lazy is None");
        };
        if !lazy.eager.is_empty() {
            return reject("lazy.eager non-empty");
        }
        if lazy.kernels[kernel_index] {
            return reject("lazy.kernels[kernel_index]");
        }
        let unit = &cx.program.sir.processes[kernel_index];
        let process = &cx.schema.processes[kernel_index];
        if shortest_delay(unit, process.delay) == 0 {
            return reject("shortest_delay == 0");
        }
        if emits_finish(unit, &self.finish_sites) {
            return reject("emits_finish");
        }
        if fails(unit) {
            return reject("fails");
        }
        if instructions(unit).any(|inst| {
            makes_extern_calls(inst)
                || matches!(
                    inst,
                    SIRInstruction::RuntimeEvent { .. } | SIRInstruction::CombCaptureEvent { .. }
                )
        }) {
            return reject("kernel extern/event");
        }
        if instructions(unit).nth(128).is_some() {
            return reject("kernel too large");
        }
        if !statuses_only(
            unit,
            process.status,
            &[
                ProcessStatus::Delay,
                ProcessStatus::InactiveDelay,
                ProcessStatus::Done,
            ],
        ) {
            return reject("statuses_only");
        }
        let exits = returned_words(unit, process.status, process.delay);
        let delay_code = u64::from(ProcessStatus::Delay.code());
        let inactive_delay_code = u64::from(ProcessStatus::InactiveDelay.code());
        let is_delay_code = |code: u64| code == delay_code || code == inactive_delay_code;
        let mut delay_amounts = exits
            .iter()
            .filter(|&&(status, _)| status.is_none_or(is_delay_code))
            .map(|&(_, amount)| amount);
        let const_delay = match delay_amounts.next().flatten() {
            Some(delay) if delay > 0 && delay_amounts.all(|amount| amount == Some(delay)) => {
                Some(delay)
            }
            _ => None,
        };
        let always_delay = statuses_only(
            unit,
            process.status,
            &[ProcessStatus::Delay, ProcessStatus::InactiveDelay],
        );
        // Reject designs whose combinational or domain units can invoke host
        // DPI-C functions that might mutate `ArenaHeader` flags mid-loop.
        let has_non_heap_extern = |u: &Unit| {
            instructions(u).any(|inst| {
                matches!(
                    inst,
                    SIRInstruction::ExternCall { func, .. }
                        if *func != celox_sir::extern_abi::HEAP_HELPER_ID
                )
            })
        };
        let fused_units = match &lazy.domains[event_index] {
            DomainSettle::Fused(units) => units.as_slice(),
            _ => &[],
        };
        if cx
            .program
            .sir
            .updates
            .observe
            .iter()
            .chain(event.eval_apply.iter())
            .chain(event.eval_only.iter().flat_map(|u| u.iter()))
            .chain(event.apply.iter().flat_map(|u| u.iter()))
            .chain(fused_units.iter())
            .any(has_non_heap_extern)
        {
            return reject("non-heap extern in domain/comb");
        }
        Ok(FastLoopConfig {
            kernel_index,
            ordinal,
            event_index,
            const_delay,
            latest: lazy.latest,
            always_delay,
            heap_only,
            clear_guard_valid: guards.is_some(),
        })
    }

    /// Emit the single-delay-clock fast loop entered from `try_fast`.
    ///
    /// Falls back to `cx.header` when the entry preconditions fail or when the
    /// next wake time exceeds `slots.limit`, and exits through `unjudged` when
    /// budget, runtime-event batching, or heap attention requests a host return.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn emit_single_delay_clock_fast_loop(
        &self,
        g: &mut Generator<'_>,
        cx: &Slot<'_>,
        cfg: FastLoopConfig,
        try_fast: celox_sir::BlockId,
        unjudged: celox_sir::BlockId,
        finish_exit: celox_sir::BlockId,
    ) {
        let &Slot {
            program,
            slots,
            schema,
            header,
            host_inputs,
            ..
        } = cx;
        let FastLoopConfig {
            kernel_index,
            ordinal,
            event_index,
            const_delay,
            latest,
            always_delay,
            heap_only,
            clear_guard_valid,
        } = cfg;
        let event = &self.events[event_index];
        let unit = &program.sir.processes[kernel_index];
        let process = &schema.processes[kernel_index];
        let level_bits = if g.four_state.is_some() { 2 } else { 1 };
        let compute_fast_limit = |g: &mut Generator<'_>| {
            let limit = g.load(slots.limit, SCHEDULER_TIME_WIDTH);
            if latest < u64::MAX {
                let cap = g.constant(latest, SCHEDULER_TIME_WIDTH);
                let over = g.binary(1, limit, BinaryOp::GtU, cap);
                let clamped = g.b.alloc_bit(SCHEDULER_TIME_WIDTH, false);
                g.b.emit(SIRInstruction::Mux(clamped, over, cap, limit));
                clamped
            } else {
                limit
            }
        };

        let store_single_level = |g: &mut Generator<'_>, level: RegisterId| {
            let empty = g.no_levels();
            let levels = g.with_level(empty, level, 0);
            g.store_levels(levels);
        };
        let invalidate_guards = |g: &mut Generator<'_>| {
            if clear_guard_valid {
                let zero = g.constant(0, 64);
                g.arena_header_store(
                    std::mem::offset_of!(crate::simulator::native_io::ArenaHeader, guard_valid),
                    zero,
                );
            }
        };

        // Entry guard (checked once per fast-loop entry, not per half-cycle):
        // kernel `kernel_index` (at `ordinal`) is the sole armed timed kernel,
        // no ready kernels exist, and no host input, region entry, or slot
        // observer is pending.
        g.b.switch_to_block(try_fast);
        let ready = g.load(slots.ready, g.ready_bits);
        let zero_ready = g.constant(0, g.ready_bits);
        let no_ready = g.binary(1, ready, BinaryOp::Eq, zero_ready);
        let timed = g.load(slots.timed, g.ready_bits);
        let only_k_mask = g.single(ordinal, g.ready_bits);
        let only_k_timed = g.binary(1, timed, BinaryOp::Eq, only_k_mask);
        let mut can_enter = g.binary(1, no_ready, BinaryOp::And, only_k_timed);
        if host_inputs {
            let host = host_inputs::pending(g);
            let no_host = g.equals(host, 0);
            can_enter = g.binary(1, can_enter, BinaryOp::And, no_host);
            let region = g.arena_header_load(std::mem::offset_of!(
                crate::simulator::native_io::ArenaHeader,
                region_entry
            ));
            let no_region = g.equals(region, 0);
            can_enter = g.binary(1, can_enter, BinaryOp::And, no_region);
        }
        if self.service_function.is_some() {
            let obs = g.arena_header_load(std::mem::offset_of!(
                crate::simulator::native_io::ArenaHeader,
                slot_observer
            ));
            let no_obs = g.equals(obs, 0);
            can_enter = g.binary(1, can_enter, BinaryOp::And, no_obs);
        }
        let enter_fast = g.b.new_block();
        g.b.seal_block(SIRTerminator::Branch {
            cond: can_enter,
            true_block: (enter_fast, Vec::new()),
            false_block: (header, Vec::new()),
        });

        let wake_param = g.b.alloc_bit(SCHEDULER_TIME_WIDTH, false);
        let count_param = g.b.alloc_bit(SCHEDULER_TIME_WIDTH, false);
        let prev_now_param = g.b.alloc_bit(SCHEDULER_TIME_WIDTH, false);
        let prev_level_param = g.b.alloc_bit(level_bits, false);
        let prev_exit_arg_param = g.b.alloc_bit(self.event_bits, false);
        let limit_param = g.b.alloc_bit(SCHEDULER_TIME_WIDTH, false);
        let budget_param = g.b.alloc_bit(SCHEDULER_TIME_WIDTH, false);
        let fast_head = g.b.new_block_with(vec![
            wake_param,
            count_param,
            prev_now_param,
            prev_level_param,
            prev_exit_arg_param,
            limit_param,
            budget_param,
        ]);

        g.b.switch_to_block(enter_fast);
        let wake0 = g.load(slots.wake[kernel_index], SCHEDULER_TIME_WIDTH);
        let count0 = g.load(slots.count, SCHEDULER_TIME_WIDTH);
        let now0 = g.load(slots.now, SCHEDULER_TIME_WIDTH);
        let levels0 = g.load_levels();
        let level0 = g.saved_level(levels0, 0);
        let exit_arg0 = g.load(slots.exit_arg, self.event_bits);
        let limit0 = compute_fast_limit(g);
        let budget0 = g.load(slots.budget, SCHEDULER_TIME_WIDTH);
        g.b.seal_block(SIRTerminator::Jump(
            fast_head,
            vec![wake0, count0, now0, level0, exit_arg0, limit0, budget0],
        ));

        // Fast loop header: check time limit (clamped to `lazy.latest`) before
        // advancing into the slot.
        g.b.switch_to_block(fast_head);
        let after_limit = g.binary(1, wake_param, BinaryOp::GtU, limit_param);
        let exit_limit = g.b.new_block();
        let step = g.b.new_block();
        g.b.seal_block(SIRTerminator::Branch {
            cond: after_limit,
            true_block: (exit_limit, Vec::new()),
            false_block: (step, Vec::new()),
        });

        // Time limit reached: flush deferred slot state and delegate exact
        // `Limit` / `u64::MAX` / `defer_limit_settle` handling to `header`.
        g.b.switch_to_block(exit_limit);
        invalidate_guards(g);
        g.store(slots.now, SCHEDULER_TIME_WIDTH, prev_now_param);
        g.store(slots.wake[kernel_index], SCHEDULER_TIME_WIDTH, wake_param);
        g.store(slots.count, SCHEDULER_TIME_WIDTH, count_param);
        store_single_level(g, prev_level_param);
        g.store(slots.exit_arg, self.event_bits, prev_exit_arg_param);
        g.b.seal_block(SIRTerminator::Jump(header, Vec::new()));

        // Execute one half-cycle: run kernel, detect clock edge, compute next wake.
        g.b.switch_to_block(step);
        let time = wake_param;
        let one = g.constant(1, SCHEDULER_TIME_WIDTH);
        let next_count = g.binary(SCHEDULER_TIME_WIDTH, count_param, BinaryOp::Add, one);
        let was = g.level(event);
        let previous = std::mem::replace(
            &mut g.role,
            format!("kernel {}", profile::kernel_name(program, kernel_index)),
        );
        g.inline_writer(unit, finish_exit);
        g.role = previous;
        let is = g.level(event);
        let edge = g.edge(event, was, is);
        if !always_delay {
            let status = g.load(process.status, celox_design::PROCESS_STATUS_WIDTH);
            let is_delay = g.equals(status, u64::from(ProcessStatus::Delay.code()));
            let is_inactive = g.equals(status, u64::from(ProcessStatus::InactiveDelay.code()));
            let delayed = g.binary(1, is_delay, BinaryOp::Or, is_inactive);
            let still_delayed = g.b.new_block();
            let ended_kernel = g.b.new_block();
            g.b.seal_block(SIRTerminator::Branch {
                cond: delayed,
                true_block: (still_delayed, Vec::new()),
                false_block: (ended_kernel, Vec::new()),
            });
            // Kernel returned `Done`: disarm timed/waiting, flush slot state,
            // run the domain if this final step produced an edge, then return
            // to `header` (which will exit via `Limit` with no remaining work).
            g.b.switch_to_block(ended_kernel);
            invalidate_guards(g);
            let idle = g.constant(0, SCHEDULER_FLAG_WIDTH);
            g.store(slots.waiting[kernel_index], SCHEDULER_FLAG_WIDTH, idle);
            g.set_timed(cx.ordinals[kernel_index], false);
            g.store(slots.now, SCHEDULER_TIME_WIDTH, time);
            g.store(slots.wake[kernel_index], SCHEDULER_TIME_WIDTH, time);
            g.store(slots.count, SCHEDULER_TIME_WIDTH, next_count);
            store_single_level(g, was);
            let done_edge_bits = g.event_bit(edge, event_index);
            g.store(slots.exit_arg, self.event_bits, done_edge_bits);
            let done_triggered = g.b.new_block();
            let done_after = g.b.new_block();
            g.b.seal_block(SIRTerminator::Branch {
                cond: edge,
                true_block: (done_triggered, Vec::new()),
                false_block: (done_after, Vec::new()),
            });
            g.b.switch_to_block(done_triggered);
            self.emit_single_domain(g, cx, event_index, done_after, finish_exit);
            g.b.switch_to_block(done_after);
            let done_count = g.load(slots.count, SCHEDULER_TIME_WIDTH);
            let done_budget = g.load(slots.budget, SCHEDULER_TIME_WIDTH);
            let mut done_returns = g.binary(1, done_count, BinaryOp::GeU, done_budget);
            if heap_only {
                let heap_returns = Self::emit_heap_attention(g);
                done_returns = g.binary(1, done_returns, BinaryOp::Or, heap_returns);
            }
            if let Some(batch) = g.event_batch {
                let events = g.load(slots.events, SCHEDULER_TIME_WIDTH);
                let batch = g.constant(batch, SCHEDULER_TIME_WIDTH);
                let full = g.binary(1, events, BinaryOp::GeU, batch);
                done_returns = g.binary(1, done_returns, BinaryOp::Or, full);
            }
            g.b.seal_block(SIRTerminator::Branch {
                cond: done_returns,
                true_block: (unjudged, Vec::new()),
                false_block: (header, Vec::new()),
            });
            g.b.switch_to_block(still_delayed);
        }
        let delay_val = match const_delay {
            Some(delay) => g.constant(delay, SCHEDULER_TIME_WIDTH),
            None => g.load(process.delay, celox_design::PROCESS_DELAY_WIDTH),
        };
        let next_wake = g.binary(SCHEDULER_TIME_WIDTH, time, BinaryOp::Add, delay_val);
        // `fast_head` already guards `time <= latest`; when every delay is a
        // constant `<= u64::MAX - latest`, `time + delay` cannot overflow.
        let can_overflow = !const_delay.is_some_and(|delay| delay <= u64::MAX - latest);
        if can_overflow {
            let overflow = g.binary(1, next_wake, BinaryOp::LtU, time);
            let exit_overflow = g.b.new_block();
            let dispatch = g.b.new_block();
            g.b.seal_block(SIRTerminator::Branch {
                cond: overflow,
                true_block: (exit_overflow, Vec::new()),
                false_block: (dispatch, Vec::new()),
            });

            // Delay overflow: restore exact mid-slot state matching the standard loop.
            g.b.switch_to_block(exit_overflow);
            invalidate_guards(g);
            g.store(slots.now, SCHEDULER_TIME_WIDTH, time);
            g.store(slots.count, SCHEDULER_TIME_WIDTH, next_count);
            let current = g.constant(kernel_index as u64, SCHEDULER_TIME_WIDTH);
            g.store(slots.current, SCHEDULER_TIME_WIDTH, current);
            store_single_level(g, was);
            let edge_bits = g.event_bit(edge, event_index);
            g.store(slots.exit_arg, self.event_bits, edge_bits);
            let overflow_exit = g.exit_block(SchedulerExit::DelayOverflow);
            g.b.seal_block(SIRTerminator::Jump(overflow_exit, Vec::new()));

            g.b.switch_to_block(dispatch);
        }
        let triggered = g.b.new_block();
        let quiet = g.b.new_block();
        g.b.seal_block(SIRTerminator::Branch {
            cond: edge,
            true_block: (triggered, Vec::new()),
            false_block: (quiet, Vec::new()),
        });

        // Quiet half-cycle (e.g. `negedge clk`): no domain, no settle, no
        // extern calls, and no events, so heap attention and event batching
        // cannot change here. Stay completely register-resident unless budget
        // is reached.
        g.b.switch_to_block(quiet);
        let quiet_returns = g.binary(1, next_count, BinaryOp::GeU, budget_param);
        let exit_quiet = g.b.new_block();
        let zero_event = g.constant(0, self.event_bits);
        g.b.seal_block(SIRTerminator::Branch {
            cond: quiet_returns,
            true_block: (exit_quiet, Vec::new()),
            false_block: (
                fast_head,
                vec![
                    next_wake,
                    next_count,
                    time,
                    was,
                    zero_event,
                    limit_param,
                    budget_param,
                ],
            ),
        });

        g.b.switch_to_block(exit_quiet);
        invalidate_guards(g);
        g.store(slots.now, SCHEDULER_TIME_WIDTH, time);
        g.store(slots.wake[kernel_index], SCHEDULER_TIME_WIDTH, next_wake);
        g.store(slots.count, SCHEDULER_TIME_WIDTH, next_count);
        store_single_level(g, was);
        g.store(slots.exit_arg, self.event_bits, zero_event);
        g.b.seal_block(SIRTerminator::Jump(unjudged, Vec::new()));

        // Active clock edge (e.g. `posedge clk`): flush slot state before
        // `settle_then` / `eval_apply` (which may `$display`, `$finish`, or
        // dispatch through the shared `self.comb` block), run the domain, then
        // reload slot state after `self.comb` dominance breaks.
        g.b.switch_to_block(triggered);
        g.store(slots.now, SCHEDULER_TIME_WIDTH, time);
        g.store(slots.wake[kernel_index], SCHEDULER_TIME_WIDTH, next_wake);
        g.store(slots.count, SCHEDULER_TIME_WIDTH, next_count);
        store_single_level(g, was);
        let active_edge = g.single(event_index, self.event_bits);
        g.store(slots.exit_arg, self.event_bits, active_edge);
        let evaluated = g.b.new_block();
        self.emit_single_domain(g, cx, event_index, evaluated, finish_exit);

        g.b.switch_to_block(evaluated);
        let cur_count = g.load(slots.count, SCHEDULER_TIME_WIDTH);
        let cur_budget = g.load(slots.budget, SCHEDULER_TIME_WIDTH);
        let mut active_returns = g.binary(1, cur_count, BinaryOp::GeU, cur_budget);
        if heap_only {
            let heap_returns = Self::emit_heap_attention(g);
            active_returns = g.binary(1, active_returns, BinaryOp::Or, heap_returns);
        }
        if let Some(batch) = g.event_batch {
            let events = g.load(slots.events, SCHEDULER_TIME_WIDTH);
            let batch = g.constant(batch, SCHEDULER_TIME_WIDTH);
            let full = g.binary(1, events, BinaryOp::GeU, batch);
            active_returns = g.binary(1, active_returns, BinaryOp::Or, full);
        }
        let exit_active = g.b.new_block();
        let continue_active = g.b.new_block();
        g.b.seal_block(SIRTerminator::Branch {
            cond: active_returns,
            true_block: (exit_active, Vec::new()),
            false_block: (continue_active, Vec::new()),
        });

        g.b.switch_to_block(exit_active);
        invalidate_guards(g);
        g.b.seal_block(SIRTerminator::Jump(unjudged, Vec::new()));

        g.b.switch_to_block(continue_active);
        let cur_wake = g.load(slots.wake[kernel_index], SCHEDULER_TIME_WIDTH);
        let cur_now = g.load(slots.now, SCHEDULER_TIME_WIDTH);
        let cur_levels = g.load_levels();
        let cur_level = g.saved_level(cur_levels, 0);
        let cur_edge = g.single(event_index, self.event_bits);
        let cur_limit = compute_fast_limit(g);
        g.b.seal_block(SIRTerminator::Jump(
            fast_head,
            vec![
                cur_wake, cur_count, cur_now, cur_level, cur_edge, cur_limit, cur_budget,
            ],
        ));
    }
}

#[cfg(test)]
mod tests {
    use crate::{KernelSchedule, SchedulerMode, Simulation};

    #[test]
    fn single_delay_clock_fast_loop_emits_and_matches_reference() {
        let source = r#"`timescale 1ns/1ns
module top;
  logic clk = 1'b0;
  logic rst = 1'b1;
  int unsigned cyc = 0;
  int unsigned acc = 0;
  logic [31:0] mem [0:3];

  initial begin
    mem[0] = 32'h11;
    mem[1] = 32'h22;
    mem[2] = 32'h33;
    mem[3] = 32'h44;
  end

  always #5 clk = ~clk;

  wire [31:0] next_acc = acc + mem[cyc[1:0]] + {31'b0, rst};

  always_ff @(posedge clk) begin
    cyc <= cyc + 1;
    if (cyc == 2) rst <= 1'b0;
    acc <= next_acc;
    if (cyc == 120) $finish;
  end
endmodule"#;

        for four_state in [false, true] {
            let builder = Simulation::from_sv_sources(
                vec![(source, std::path::Path::new("fast-loop-test.sv"))],
                "top",
            )
            .four_state(four_state)
            .emit_triggers();
            let (mut program, _, _, _, _) = builder
                .into_laid_out_program(crate::MemoryLayoutMode::Packed, false, false)
                .unwrap();
            crate::scheduler::require_native_services(&mut program);
            let slots = &program
                .runtime
                .runtime_schema
                .scheduler
                .as_ref()
                .unwrap()
                .slots;
            let plan = crate::scheduler::Plan::new(&program, slots, false).unwrap();
            let generated = plan.generate_profiled(&program, slots, None, 0);
            assert!(
                generated
                    .block_roles
                    .iter()
                    .any(|(_, _, role)| role == "scheduler: fast loop"),
                "four_state={four_state}: expected single-delay-clock fast loop in generated roles: {:?}",
                generated.block_roles
            );

            // Differential validation across odd (negedge) and even (posedge)
            // stop times and `$finish`.
            let mut sim = Simulation::from_sv_sources(
                vec![(source, std::path::Path::new("fast-loop-test.sv"))],
                "top",
            )
            .four_state(four_state)
            .scheduler_mode(SchedulerMode::DifferentialRuns)
            .build_native()
            .unwrap();
            for stop in [7, 10, 15, 22, 65, 200, 2000] {
                sim.run_until(stop).unwrap();
            }
            let stats = sim.scheduler_stats();
            assert!(stats.compiled_slots > 0, "{stats:?}");
            assert!(stats.checked_steps > 0, "{stats:?}");
            assert!(stats.unchecked.is_none(), "{stats:?}");
            assert!(
                stats.kernels.iter().all(|k| *k == KernelSchedule::Compiled),
                "{stats:?}"
            );
        }
    }

    #[test]
    fn finite_delay_clock_fast_loop_handles_done_and_asymmetric_delays() {
        let source = r#"`timescale 1ns/1ns
module top;
  logic clk = 1'b0;
  int unsigned cyc = 0;
  int unsigned acc = 0;

  initial begin
    #3 clk = 1'b1;
    #7 clk = 1'b0;
    #3 clk = 1'b1;
    #7 clk = 1'b0;
    #3 clk = 1'b1;
  end

  wire [31:0] doubled = acc + cyc;

  always_ff @(posedge clk) begin
    cyc <= cyc + 1;
    acc <= doubled + 32'd1;
  end
endmodule"#;

        let mut sim = Simulation::from_sv_sources(
            vec![(source, std::path::Path::new("finite-fast-loop-test.sv"))],
            "top",
        )
        .scheduler_mode(SchedulerMode::DifferentialRuns)
        .build_native()
        .unwrap();
        for stop in [1, 3, 10, 13, 20, 23, 100] {
            sim.run_until(stop).unwrap();
        }
        let stats = sim.scheduler_stats();
        assert!(stats.compiled_slots > 0, "{stats:?}");
        assert!(stats.checked_steps > 0, "{stats:?}");
        assert!(stats.unchecked.is_none(), "{stats:?}");
        assert!(
            stats.kernels.iter().all(|k| *k == KernelSchedule::Compiled),
            "{stats:?}"
        );
    }
}
