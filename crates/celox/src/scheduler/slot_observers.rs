//! Host observation at a native domain-wave boundary. Only signal IO crosses
//! the service ABI; wait activation, settling and domain dispatch stay native.
use super::*;
use crate::simulator::native_io::{self, ArenaHeader};
use std::mem::offset_of;

impl Plan<'_> {
    pub(super) fn observe_slot(
        &self,
        g: &mut Generator<'_>,
        tracked: &[usize],
        checks: &[WaitCheck<'_>],
        finish: celox_sir::BlockId,
        first: bool,
    ) {
        let Some(service) = self.service_function else {
            return;
        };
        let enabled = g.arena_header_load(offset_of!(ArenaHeader, slot_observer));
        let enabled = g.equals(enabled, 1);
        let begin = g.b.new_block();
        let notify = g.b.new_block();
        let done = g.b.new_block();
        g.b.seal_block(SIRTerminator::Branch {
            cond: enabled,
            true_block: (begin, Vec::new()),
            false_block: (done, Vec::new()),
        });
        g.b.switch_to_block(begin);
        g.count(ActivationKind::Observer, "notified", |_| {
            "slot observer".into()
        });
        g.settle_then("slot observer: before notifying", notify);
        g.b.switch_to_block(notify);
        g.sync_event_copies();
        let before: Vec<_> = if first {
            self.events.iter().map(|event| g.level(event)).collect()
        } else {
            Vec::new()
        };
        let context = g.load_at(
            g.slots.defer_limit_settle,
            celox_design::SCHEDULER_HOST_CONTEXT_BIT,
            64,
        );
        let zero = g.constant(0, 64);
        let request = g.constant(native_io::BEFORE_DOMAINS, 64);
        let time = g.load(g.slots.now, 64);
        let result = g.b.alloc_bit(64, false);
        g.b.emit(SIRInstruction::ExternCall {
            dst: Some(result),
            func: service,
            args: vec![context, zero, request, time, zero],
        });
        let error = g.mask_bit(result, 0);
        let failed = g.exit_block(SchedulerExit::Internal);
        let success = g.b.new_block();
        g.b.seal_block(SIRTerminator::Branch {
            cond: error,
            true_block: (failed, Vec::new()),
            false_block: (success, Vec::new()),
        });
        g.b.switch_to_block(success);
        let stopped = g.mask_bit(result, 2);
        let continued = g.b.new_block();
        g.b.seal_block(SIRTerminator::Branch {
            cond: stopped,
            true_block: (finish, Vec::new()),
            false_block: (continued, Vec::new()),
        });
        g.b.switch_to_block(continued);
        let wrote = g.mask_bit(result, 1);
        let writes = g.b.new_block();
        g.b.seal_block(SIRTerminator::Branch {
            cond: wrote,
            true_block: (writes, Vec::new()),
            false_block: (done, Vec::new()),
        });
        g.b.switch_to_block(writes);
        g.mark_dirty();
        host_inputs::replay(g.program, g, checks);
        let mut edges = g.load(g.slots.exit_arg, self.event_bits);
        for (index, (event, was)) in self.events.iter().zip(before).enumerate() {
            let is = g.level(event);
            let edge = g.settled_edge(event, was, is);
            let bit = g.event_bit(edge, index);
            edges = g.binary(self.event_bits, edges, BinaryOp::Or, bit);
        }
        g.store(g.slots.exit_arg, self.event_bits, edges);
        let settled = g.b.new_block();
        g.settle_then("slot observer: after notifying", settled);
        g.b.switch_to_block(settled);
        g.check_waits(checks);
        self.judge_gates(g, tracked);
        g.b.seal_block(SIRTerminator::Jump(done, Vec::new()));
        g.b.switch_to_block(done);
    }
}

/// Where the code goes on after the host wrote at an update point.
#[derive(Clone, Copy)]
pub(super) enum AfterWrites {
    /// The settle that follows settles them.
    Settle,
    /// The settle starting at this block runs again.
    Again(celox_sir::BlockId),
    /// They settle here, and the waits see them, before the scheduler goes
    /// on: a kernel that runs next reads what they drive.
    Settled,
    /// The simulation ends: nothing reads them.
    Ended,
}

impl Generator<'_> {
    /// The host service called at generated update points.
    pub(super) fn update_service(&self) -> Option<u32> {
        self.observer_service.filter(|_| {
            self.program
                .runtime
                .runtime_schema
                .scheduler
                .as_ref()
                .is_some_and(|s| s.update_points)
        })
    }

    /// The host that watches every update sees the one just made
    /// (`AFTER_UPDATE`) when the observer flag of the arena is set. Its
    /// writes are host inputs of the slot, settled as `after` says; the
    /// settle shows the host its update in turn. The edges they give
    /// `events` are the slot's, as those of the writes before the domains.
    pub(super) fn report_update(
        &mut self,
        service: u32,
        checks: &[WaitCheck<'_>],
        events: &[Event],
        finish: celox_sir::BlockId,
        after: AfterWrites,
    ) {
        let enabled = self.arena_header_load(offset_of!(ArenaHeader, observes_updates));
        let enabled = self.equals(enabled, 1);
        let notify = self.b.new_block();
        let done = self.b.new_block();
        self.b.seal_block(SIRTerminator::Branch {
            cond: enabled,
            true_block: (notify, Vec::new()),
            false_block: (done, Vec::new()),
        });
        self.b.switch_to_block(notify);
        let before: Vec<_> = events.iter().map(|event| self.level(event)).collect();
        let context = self.load_at(
            self.slots.defer_limit_settle,
            celox_design::SCHEDULER_HOST_CONTEXT_BIT,
            64,
        );
        let zero = self.constant(0, 64);
        let request = self.constant(native_io::AFTER_UPDATE, 64);
        let time = self.load(self.slots.now, 64);
        let result = self.b.alloc_bit(64, false);
        self.b.emit(SIRInstruction::ExternCall {
            dst: Some(result),
            func: service,
            args: vec![context, zero, request, time, zero],
        });
        let error = self.mask_bit(result, 0);
        let failed = self.exit_block(SchedulerExit::Internal);
        let success = self.b.new_block();
        self.b.seal_block(SIRTerminator::Branch {
            cond: error,
            true_block: (failed, Vec::new()),
            false_block: (success, Vec::new()),
        });
        self.b.switch_to_block(success);
        let stopped = self.mask_bit(result, 2);
        let continued = self.b.new_block();
        self.b.seal_block(SIRTerminator::Branch {
            cond: stopped,
            true_block: (finish, Vec::new()),
            false_block: (continued, Vec::new()),
        });
        self.b.switch_to_block(continued);
        let wrote = self.mask_bit(result, 1);
        let writes = self.b.new_block();
        self.b.seal_block(SIRTerminator::Branch {
            cond: wrote,
            true_block: (writes, Vec::new()),
            false_block: (done, Vec::new()),
        });
        self.b.switch_to_block(writes);
        // Each settle of the host's writes is a pass, which the round
        // budget bounds (as `show_update` charges them).
        self.service_call(service, u64::MAX, native_io::SCHEDULER_PASS, time, failed);
        self.mark_dirty();
        host_inputs::replay(self.program, self, checks);
        if !events.is_empty() {
            let mut edges = self.load(self.slots.exit_arg, self.event_bits);
            for (index, (event, was)) in events.iter().zip(before).enumerate() {
                let is = self.level(event);
                let edge = self.settled_edge(event, was, is);
                let bit = self.event_bit(edge, index);
                edges = self.binary(self.event_bits, edges, BinaryOp::Or, bit);
            }
            self.store(self.slots.exit_arg, self.event_bits, edges);
        }
        match after {
            AfterWrites::Settle | AfterWrites::Ended => {
                self.b.seal_block(SIRTerminator::Jump(done, Vec::new()));
            }
            AfterWrites::Again(block) => {
                self.b.seal_block(SIRTerminator::Jump(block, Vec::new()));
            }
            AfterWrites::Settled => {
                let settled = self.b.new_block();
                self.settle_then("update point: report", settled);
                self.b.switch_to_block(settled);
                self.check_waits(checks);
                self.b.seal_block(SIRTerminator::Jump(done, Vec::new()));
            }
        }
        self.b.switch_to_block(done);
    }
}

#[cfg(all(test, target_arch = "x86_64", not(feature = "arm64-codegen")))]
#[allow(
    clippy::disallowed_types,
    reason = "test-only: the tests read back what the observers they hand to the simulation record"
)]
mod tests {
    use crate::{SchedulerMode, SignalRef, SimBackend, Simulation, SlotIo, SlotObserver};
    use std::sync::{Arc, Mutex};

    struct Drive {
        clk: SignalRef,
        data: SignalRef,
        q: SignalRef,
        last: bool,
        finish: bool,
        seen: Arc<Mutex<Vec<(u64, u64)>>>,
    }

    impl<B: SimBackend> SlotObserver<B> for Drive {
        fn before_domains(&mut self, io: &mut SlotIo<'_, B>, time: u64) {
            let high = io.get(self.clk) == 1u8.into();
            if high && !self.last {
                self.seen
                    .lock()
                    .unwrap()
                    .push((time, u64::try_from(io.get(self.q)).unwrap()));
                io.set(self.data, 17u32);
                if self.finish {
                    io.request_finish();
                }
            }
            self.last = high;
        }
        fn end_of_slot(&mut self, _: &mut SlotIo<'_, B>, _: u64) {}
    }

    fn check<B: SimBackend + 'static>(
        mut sim: Simulation<B>,
        mode: SchedulerMode,
        finish: bool,
        expected: u8,
        prepare: impl FnOnce(&mut B),
    ) {
        let clk = sim.signal("clk");
        let seen = Arc::new(Mutex::new(Vec::new()));
        sim.observe_slots(
            Box::new(Drive {
                clk,
                data: sim.signal("d"),
                q: sim.signal("q"),
                last: false,
                finish,
                seen: seen.clone(),
            }),
            &[clk],
        );
        sim.run_until(1).unwrap();
        prepare(&mut sim.simulator.backend);
        let before = sim.scheduler_stats();
        sim.run_until(6).unwrap();
        assert_eq!(*seen.lock().unwrap(), vec![(5, 0)], "{mode:?}");
        assert_eq!(
            sim.get(sim.signal("q")),
            if finish { 0u8 } else { expected }.into()
        );
        assert_eq!(
            sim.get(sim.signal("wakes")),
            if finish { 0u8 } else { 1u8 }.into(),
            "backend={} mode={mode:?} finish={finish} expected={expected} stats={:?}",
            std::any::type_name::<B>(),
            sim.scheduler_stats()
        );
        if finish {
            assert!(
                sim.simulator.host_watch.has_log(),
                "finished callback writes remain pending"
            );
        }
        if mode == SchedulerMode::Compiled {
            let after = sim.scheduler_stats();
            assert_eq!(after.reference_steps, before.reference_steps, "{after:?}");
            assert!(after.compiled_slots > before.compiled_slots);
        }
    }

    /// Writes a new value to `a` at each rising edge of `clk`, counting them.
    struct WriteAtEdges {
        clk: SignalRef,
        a: SignalRef,
        last: bool,
        value: u32,
        writes: Arc<Mutex<u32>>,
    }

    impl<B: SimBackend> SlotObserver<B> for WriteAtEdges {
        fn before_domains(&mut self, io: &mut SlotIo<'_, B>, _: u64) {
            let high = io.get(self.clk) == 1u8.into();
            if high && !self.last {
                self.value = self.value.wrapping_mul(2_654_435_761).wrapping_add(1);
                io.set(self.a, self.value);
                *self.writes.lock().unwrap() += 1;
            }
            self.last = high;
        }
        fn end_of_slot(&mut self, _: &mut SlotIo<'_, B>, _: u64) {}
    }

    #[test]
    fn a_large_replay_of_observer_writes_is_a_callee() {
        check_shared_replay(1100);
    }

    #[test]
    fn host_entry_and_slot_observers_share_a_replay() {
        check_shared_replay(24);
    }

    fn check_shared_replay(waits: usize) {
        let mut source = String::from(
            "`timescale 1ns/1ns\nmodule Top;\n  bit clk = 0;\n  always #1 clk = ~clk;\n  logic [31:0] a = 0;\n  int wakes = 0;\n",
        );
        for index in 0..waits {
            source += &format!(
                "  int seen{index} = 0;\n  initial forever begin @(a); seen{index} = a + {index}; wakes++; end\n"
            );
        }
        source += "endmodule\n";
        let options = crate::SimulatorOptions {
            emit_triggers: true,
            scheduler: SchedulerMode::Compiled,
            ..Default::default()
        };
        let (program, _) = crate::compile_sv_to_sir(
            &[(source.as_str(), std::path::Path::new("replay-callee.sv"))],
            "Top",
            &[],
            &[],
            false,
            &Default::default(),
            None,
            None,
            None,
            None,
            &[],
            &options.optimize_options,
        )
        .unwrap();
        let mut program = program.into_laid_out(false);
        crate::scheduler::enable_native_services(&mut program);
        let schema = program.runtime.runtime_schema.scheduler.clone().unwrap();
        let plan = crate::scheduler::Plan::new(&program, &schema.slots, false).unwrap();
        let (mut callees, mut roles) = (Vec::new(), Vec::new());
        let generated = crate::scheduler::generate_unit(
            &plan,
            &program,
            &schema.slots,
            true,
            &mut callees,
            &mut roles,
        );
        let replays = roles
            .iter()
            .filter(|role| role.as_str() == "host-input replay")
            .count();
        assert_eq!(replays, 1, "one replay callee: {roles:?}");
        let index = roles
            .iter()
            .position(|role| role == "host-input replay")
            .unwrap();
        let slot = crate::scheduler::CALLEE_PLACEHOLDER + index as u32;
        for phase in ["scheduler: slot start", "scheduler: domain waves"] {
            let calls_replay = generated.unit.blocks.iter().any(|(id, block)| {
                let in_phase = generated
                    .block_roles
                    .iter()
                    .any(|(begin, end, role)| role == phase && (*begin..*end).contains(&id.0));
                in_phase
                    && block.instructions.iter().any(|i| {
                        matches!(i, celox_sir::SIRInstruction::ExternCall { func, .. }
                        if celox_sir::extern_abi::native_kernel_index(*func) == Some(slot))
                    })
            });
            assert!(calls_replay, "missing call from {phase}");
        }

        let mut sim = Simulation::from_sv_sources(
            vec![(source.as_str(), std::path::Path::new("replay-callee.sv"))],
            "Top",
        )
        .scheduler_mode(SchedulerMode::Compiled)
        .build_native()
        .unwrap();
        let (clk, a) = (sim.signal("clk"), sim.signal("a"));
        let writes = Arc::new(Mutex::new(0));
        sim.observe_slots(
            Box::new(WriteAtEdges {
                clk,
                a,
                last: false,
                value: 0,
                writes: writes.clone(),
            }),
            &[clk],
        );
        sim.run_until(1).unwrap();
        let before = sim.scheduler_stats();
        // A host write before entry must wake the same waits as the
        // observer's writes at rising clock edges.
        sim.modify(|io| io.set(a, 1234u32)).unwrap();
        sim.run_until(40).unwrap();
        let after = sim.scheduler_stats();
        let writes = *writes.lock().unwrap();
        assert!(writes >= 19, "{writes}");
        let value = u32::try_from(sim.get(a)).unwrap();
        for index in 0..waits {
            let seen = sim.signal(&format!("seen{index}"));
            assert_eq!(
                sim.get(seen),
                value.wrapping_add(index as u32).into(),
                "seen{index}"
            );
        }
        let wakes = sim.signal("wakes");
        assert_eq!(sim.get(wakes), ((writes + 1) * waits as u32).into());
        assert_eq!(after.reference_steps, before.reference_steps, "{after:?}");
        assert!(after.compiled_slots > before.compiled_slots);
    }

    /// The writes of a replay callee mark the partitions of a partitioned
    /// settle that read them, as an inline replay's do: a combinational
    /// reader of an observer-written signal settles.
    #[test]
    fn a_replay_callee_marks_the_settle_partitions_it_writes() {
        // Enough waits on `a` that the replay of its writes is a callee.
        let waits = 1100;
        let mut source = String::from(
            "`timescale 1ns/1ns\nmodule Top;\n  bit clk = 0;\n  always #1 clk = ~clk;\n  logic [31:0] a = 0;\n  wire [31:0] b = a * 32'd3 + 32'd1;\n  int wakes = 0;\n",
        );
        for index in 0..waits {
            source += &format!(
                "  int seen{index} = 0;\n  initial forever begin @(a); seen{index} = a + {index}; wakes++; end\n"
            );
        }
        // Other cones of the settle, which its partitions keep apart.
        for index in 0..16 {
            source += &format!(
                "  logic [31:0] r{index} = {index};\n  wire [31:0] c{index} = (r{index} ^ (r{index} >> 3)) * 32'd5 + 32'd{index};\n  always @(posedge clk) r{index} <= c{index};\n"
            );
        }
        source += "  logic [31:0] last = 0;\n  always @(posedge clk) last <= b;\nendmodule\n";
        let run = |mode| {
            let mut sim = Simulation::from_sv_sources(
                vec![(
                    source.as_str(),
                    std::path::Path::new("replay-partitions.sv"),
                )],
                "Top",
            )
            .scheduler_mode(mode)
            .enable_pass(crate::SirPass::PartitionedSettle)
            .settle_partition(crate::SettlePartition::Always)
            .settle_check(true)
            .build_native()
            .unwrap();
            let (clk, a) = (sim.signal("clk"), sim.signal("a"));
            sim.observe_slots(
                Box::new(WriteAtEdges {
                    clk,
                    a,
                    last: false,
                    value: 0,
                    writes: Arc::new(Mutex::new(0)),
                }),
                &[clk],
            );
            sim.run_until(40).unwrap();
            let (b, last) = (sim.signal("b"), sim.signal("last"));
            (sim.get(a), sim.get(b), sim.get(last))
        };
        let reference = run(SchedulerMode::Reference);
        let (a, b, last) = run(SchedulerMode::Compiled);
        let three = num_bigint::BigUint::from(3u8);
        let expected = (&a * &three + 1u8) % (num_bigint::BigUint::from(1u8) << 32);
        assert_eq!(b, expected);
        assert_eq!((a, b, last), reference);
    }

    #[test]
    fn delayed_nba_observer_writes_precede_native_domains() {
        for expression in ["d", "d * 3 + 1"] {
            let source = format!(
                r#"`timescale 1ns/1ns
module Top;
    bit clk = 0;
    int d = 0, q = 0, wakes = 0;
    wire [31:0] input_value = {expression};
    initial begin #1; clk = 0; clk <= #4 1; end
    always_ff @(posedge clk) q <= input_value;
    initial forever begin @(d); wakes++; end
endmodule"#
            );
            let expected = if expression == "d" { 17 } else { 52 };
            for four_state in [false, true] {
                for finish in [false, true] {
                    for mode in [SchedulerMode::Reference, SchedulerMode::Compiled] {
                        let make = || {
                            Simulation::from_sv_sources(
                                vec![(
                                    source.as_str(),
                                    std::path::Path::new("native-slot-observer.sv"),
                                )],
                                "Top",
                            )
                            .four_state(four_state)
                            .scheduler_mode(mode)
                        };
                        check(
                            make().build_native().unwrap(),
                            mode,
                            finish,
                            expected,
                            |_| {},
                        );
                        let sim = make().build_unpublished_scheduler_test().unwrap();
                        check(sim, mode, finish, expected, |backend| {
                            if mode == SchedulerMode::Compiled {
                                backend.publish_scheduler_for_test();
                            }
                        });
                    }
                }
            }
        }
    }
    struct Feedback {
        data: SignalRef,
        calls: usize,
    }

    impl<B: SimBackend> SlotObserver<B> for Feedback {
        fn before_domains(&mut self, io: &mut SlotIo<'_, B>, time: u64) {
            if time == 5 {
                self.calls += 1;
                assert!(self.calls < 16, "callback loop escaped the native budget");
                io.set(self.data, self.calls as u32);
            }
        }
        fn end_of_slot(&mut self, _: &mut SlotIo<'_, B>, _: u64) {}
    }

    #[test]
    fn callback_feedback_obeys_the_native_round_budget() {
        let source = r#"`timescale 1ns/1ns
module Top;
    bit clk = 0;
    int d = 0, q = 0, wakes = 0;
    initial begin #1; clk = 0; clk <= #4 1; end
    always_ff @(posedge clk) q <= d;
    initial forever begin @(d); wakes++; end
endmodule"#;
        let mut sim = Simulation::from_sv_sources(
            vec![(source, std::path::Path::new("native-observer-budget.sv"))],
            "Top",
        )
        .scheduler_mode(SchedulerMode::Compiled)
        .build_native()
        .unwrap();
        let clk = sim.signal("clk");
        sim.observe_slots(
            Box::new(Feedback {
                data: sim.signal("d"),
                calls: 0,
            }),
            &[clk],
        );
        sim.run_until(1).unwrap();
        sim.state.set_slot_budgets(3, 64);
        let before = sim.scheduler_stats().reference_steps;
        let error = sim.run_until(6).unwrap_err().to_string();
        assert!(error.contains("does not settle"), "{error}");
        assert_eq!(sim.scheduler_stats().reference_steps, before);
    }
    /// Writes `data` anew at every update of time 5.
    struct UpdateFeedback {
        data: SignalRef,
        calls: usize,
    }

    impl<B: SimBackend> SlotObserver<B> for UpdateFeedback {
        fn before_domains(&mut self, _: &mut SlotIo<'_, B>, _: u64) {}
        fn end_of_slot(&mut self, _: &mut SlotIo<'_, B>, _: u64) {}
        fn observes_updates(&self) -> bool {
            true
        }
        fn after_update(&mut self, io: &mut SlotIo<'_, B>, time: u64) {
            if time == 5 {
                self.calls += 1;
                assert!(self.calls < 64, "callback loop escaped the native budget");
                io.set(self.data, self.calls as u32);
            }
        }
    }

    #[test]
    fn update_callback_feedback_obeys_the_native_round_budget() {
        let source = r#"`timescale 1ns/1ns
module Top;
    int d = 0, x = 0;
    wire [31:0] e = d + 1;
    initial #5 x = 1;
endmodule"#;
        for mode in [SchedulerMode::Reference, SchedulerMode::Compiled] {
            let mut sim = Simulation::from_sv_sources(
                vec![(source, std::path::Path::new("native-update-budget.sv"))],
                "Top",
            )
            .scheduler_mode(mode)
            .observable_updates(true)
            .build_native()
            .unwrap();
            let data = sim.signal("d");
            sim.observe_slots(Box::new(UpdateFeedback { data, calls: 0 }), &[data]);
            sim.run_until(1).unwrap();
            sim.state.set_slot_budgets(3, 16);
            let error = sim.run_until(6).unwrap_err().to_string();
            assert!(error.contains("does not settle"), "{mode:?}: {error}");
        }
    }

    fn host_clock<B: SimBackend + 'static>(
        mut sim: Simulation<B>,
        mode: SchedulerMode,
        finish: bool,
        prepare: impl FnOnce(&mut B),
    ) {
        let clk = sim.signal("clk");
        let seen = Arc::new(Mutex::new(Vec::new()));
        sim.modify(|io| io.set(clk, 0u8)).unwrap();
        sim.observe_slots(
            Box::new(Drive {
                clk,
                data: sim.signal("d"),
                q: sim.signal("q"),
                last: false,
                finish,
                seen: seen.clone(),
            }),
            &[clk],
        );
        sim.run_until(1).unwrap();
        prepare(&mut sim.simulator.backend);
        let before = sim.scheduler_stats();
        sim.modify(|io| io.set(clk, 1u8)).unwrap();
        sim.run_until(5).unwrap();
        assert_eq!(*seen.lock().unwrap(), vec![(1, 0)]);
        assert_eq!(
            sim.get(sim.signal("q")),
            if finish { 0u8 } else { 52u8 }.into()
        );
        assert_eq!(
            sim.get(sim.signal("wakes")),
            if finish { 0u8 } else { 1u8 }.into()
        );
        if finish {
            assert!(sim.simulator.host_watch.has_log());
        }
        if mode == SchedulerMode::Compiled {
            let after = sim.scheduler_stats();
            assert_eq!(after.reference_steps, before.reference_steps, "{after:?}");
            assert!(after.compiled_slots > before.compiled_slots);
        }
    }

    #[test]
    fn host_observed_clock_writes_precede_native_domains() {
        let source = r#"`timescale 1ns/1ns
module Top(input bit clk);
    int d = 0, q = 0, wakes = 0;
    wire [31:0] input_value = d * 3 + 1;
    always_ff @(posedge clk) q <= input_value;
    initial forever begin @(d); wakes++; end
endmodule"#;
        for four_state in [false, true] {
            for finish in [false, true] {
                for mode in [SchedulerMode::Reference, SchedulerMode::Compiled] {
                    let make = || {
                        Simulation::from_sv_sources(
                            vec![(source, std::path::Path::new("native-host-observer.sv"))],
                            "Top",
                        )
                        .four_state(four_state)
                        .scheduler_mode(mode)
                    };
                    host_clock(make().build_native().unwrap(), mode, finish, |_| {});
                    host_clock(
                        make().build_unpublished_scheduler_test().unwrap(),
                        mode,
                        finish,
                        |backend| {
                            if mode == SchedulerMode::Compiled {
                                backend.publish_scheduler_for_test();
                            }
                        },
                    );
                }
            }
        }
    }
}
