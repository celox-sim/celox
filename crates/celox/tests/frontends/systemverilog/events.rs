//! Named events (IEEE 1800-2023 15.5) in forms the external simulators do not
//! run alike; see the `events::*` shared cases for the portable ones.
use super::*;

fn simulation(source: &str) -> celox::SimulatorBuilder<'_, celox::Simulation> {
    celox::Simulation::from_sv_sources(vec![(source, Path::new("events.sv"))], "Top")
}

sv_backends! {
    fn wait_on_event_and_mailbox_survives_checkpoint(sim) {
        @setup {
            let source = r#"`timescale 1ns/1ns
module Top(output int got);
    mailbox m = new;
    event a, b, selected;
    function automatic bit ready();
        return selected.triggered && m.num() > 0;
    endfunction
    initial begin
        selected = a;
        wait (ready());
        m.get(got);
    end
    initial begin
        #1 selected = b;
        #1 -> b;
        #2 m.put(int'(42));
        #1 -> a;
        #2 ->> b;
    end
endmodule"#;
        }
        @build simulation(source);
        sim.run_until(3).unwrap();
        let saved = sim.checkpoint().unwrap();
        for _ in 0..2 {
            sim.restore(&saved).unwrap();
            sim.run_until(6).unwrap();
            assert_eq!(sim.get(sim.signal("got")), BigUint::from(0u8));
            sim.run_until(8).unwrap();
            assert_eq!(sim.get(sim.signal("got")), BigUint::from(42u8));
        }
    }

    // All initial and always procedures start before the first always_comb
    // run. Subsequent triggers follow each block's own reads (9.2.2.2).
    fn always_comb_triggers_named_events_after_waiters_start(sim) {
        @setup {
            let source = r#"`timescale 1ns/1ns
module Top(output int left, both, once);
    bit i, j, a, b, c;
    event changed_i, changed_either, startup;
    always_comb begin a = i; -> changed_i; end
    always_comb begin b = i; c = j; -> changed_either; end
    always_comb -> startup;
    always @(changed_i) left++;
    always @(changed_either) both++;
    always @(startup) once++;
    initial begin #1 i = 1; #1 j = 1; end
endmodule"#;
        }
        @build simulation(source);
        sim.run_until(3).unwrap();
        assert_eq!(sim.get(sim.signal("left")), BigUint::from(2u8));
        assert_eq!(sim.get(sim.signal("both")), BigUint::from(3u8));
        assert_eq!(sim.get(sim.signal("once")), BigUint::from(1u8));
    }

    fn always_latch_can_schedule_a_named_event_without_waiting(sim) {
        @setup {
            let source = r#"`timescale 1ns/1ns
module Top(output int count);
    bit enabled = 1, data, saved;
    event updated;
    always_latch if (enabled) begin saved <= data; ->> updated; end
    always @(updated) count++;
    initial begin #1 data = 1; #1 enabled = 0; #1 data = 0; end
endmodule"#;
        }
        @build simulation(source);
        sim.run_until(4).unwrap();
        assert_eq!(sim.get(sim.signal("count")), BigUint::from(2u8));
    }

    fn program_event_observer_rearms_before_the_next_nba_trigger(sim) {
        @setup {
            let source = r#"`timescale 1ns/1ns
module Top(output int q, sample, chained);
    Observer p(q, sample, chained);
endmodule
program Observer(output int q, sample, chained);
    event pulse, chain;
    initial begin
        chained=0; chained <= repeat(2) @chain 11;
        ->> @chain chain; #2 ->>chain; #2;
    end
    initial begin
        q=0; q <= repeat(2) @pulse 7;
        #1 ->>pulse; ->>pulse; #3;
    end
    initial begin sample=99; @pulse; sample=q; #3; end
endprogram"#;
        }
        @build simulation(source);
        sim.run_until(3).unwrap();
        assert_eq!(sim.get(sim.signal("chained")), BigUint::from(11u8));
        assert_eq!(sim.get(sim.signal("q")), BigUint::from(7u8));
        assert_eq!(sim.get(sim.signal("sample")), BigUint::from(0u8));
    }

    fn independent_controls_count_signal_writes_across_instances_and_regions(sim) {
        @setup {
            let source = r#"`timescale 1ns/1ns
module Driver(output bit clk);
    initial begin #1; clk=1; clk=0; clk=1; end
endmodule
program Observer(input wire clk, output int value, output bit drive);
    initial begin value <= repeat(2) @(posedge clk) 3; #5; end
    initial begin #2; drive=1; drive=0; drive=1; end
endprogram
module Top(output bit triggered, output int program_value, design_value);
    wire clk, program_drive;
    event e;
    Driver d(clk);
    Observer p(clk, program_value, program_drive);
    initial ->> repeat(2) @(posedge clk) e;
    initial begin @e; triggered=1; end
    initial design_value <= repeat(2) @(posedge program_drive) 6;
endmodule"#;
        }
        @build simulation(source);
        sim.run_until(3).unwrap();
        assert_eq!(sim.get(sim.signal("triggered")), BigUint::from(1u8));
        assert_eq!(sim.get(sim.signal("program_value")), BigUint::from(3u8));
        assert_eq!(sim.get(sim.signal("design_value")), BigUint::from(6u8));
    }

    fn independent_controls_count_each_edge_from_an_edge_sensitive_writer(sim) {
        @setup {
            let source = r#"`timescale 1ns/1ns
module Top(output int q, edges);
    bit kick, clk;
    event hit;
    initial q <= repeat(2) @(posedge clk) 7;
    initial ->> repeat(2) @(negedge clk) hit;
    initial begin @hit; edges++; end
    initial #1 kick=1;
    always @(posedge kick) begin clk=1; clk=0; clk=1; clk=0; end
endmodule"#;
        }
        @build simulation(source);
        sim.run_until(2).unwrap();
        assert_eq!(sim.get(sim.signal("q")), BigUint::from(7u8));
        assert_eq!(sim.get(sim.signal("edges")), BigUint::from(1u8));
    }

    fn independent_controls_rearm_between_property_stores(sim) {
        @setup {
            let source = r#"`timescale 1ns/1ns
module Top(output int q, from_edge);
    class Clock;
        bit clk;
    endclass
    Clock c = new, d = new;
    bit kick;
    initial begin
        q <= repeat(2) @(posedge c.clk) 7;
        from_edge <= repeat(2) @(posedge d.clk) 9;
        c.clk=1; c.clk=0; c.clk=1;
        #1 kick=1;
    end
    always @(posedge kick) begin d.clk=1; d.clk=0; d.clk=1; end
endmodule"#;
        }
        @build simulation(source);
        sim.run_until(2).unwrap();
        assert_eq!(sim.get(sim.signal("q")), BigUint::from(7u8));
        assert_eq!(sim.get(sim.signal("from_edge")), BigUint::from(9u8));
    }

    fn independent_controls_observe_inputs_read_inside_functions(sim) {
        @setup {
            let source = r#"`timescale 1ns/1ns
module Top(output int q);
    bit clk;
    function automatic bit sample(); return clk; endfunction
    function automatic bit read_clk(); return sample(); endfunction
    initial q <= repeat(2) @(posedge read_clk()) 7;
    initial begin #1; clk=1; clk=0; clk=1; end
endmodule"#;
        }
        @build simulation(source);
        sim.run_until(2).unwrap();
        assert_eq!(sim.get(sim.signal("q")), BigUint::from(7u8));
    }

    fn observers_rearm_during_nba_batches_in_both_regions(sim) {
        @setup {
            let source = r#"`timescale 1ns/1ns
program Reactive(output int observed);
    bit clk;
    int enable;
    initial begin
        enable=2;
        observed <= repeat(2) @(posedge clk iff (enable & 2)) 8;
        clk <= 1; clk <= 0; clk <= 1;
        #5;
    end
endprogram
module Top(output int before_event, re_nba, triggered);
    Reactive p(re_nba);
    event marker, hit;
    bit clk;
    initial begin
        before_event <= repeat(2) @(posedge clk) 7;
        ->> repeat(2) @(posedge clk) hit;
        clk <= 1; clk <= 0; clk <= 1; ->>marker;
    end
    initial begin @hit; triggered=1; end
endmodule"#;
        }
        @build simulation(source);
        sim.run_until(1).unwrap();
        assert_eq!(sim.get(sim.signal("before_event")), BigUint::from(7u8));
        assert_eq!(sim.get(sim.signal("re_nba")), BigUint::from(8u8));
        assert_eq!(sim.get(sim.signal("triggered")), BigUint::from(1u8));
    }

    /// 15.5.5: assignment merges events, a process blocked on a variable
    /// before the assignment stays blocked, and `null` breaks the link;
    /// triggering it has no effect. Events compare as handles, and
    /// `$typename` names their type.
    fn events_merge_by_assignment_and_compare_as_handles(sim) {
        @setup {
            let source = r#"`timescale 1ns/1ns
module Top(output int seen, output bit [7:0] checks);
    event a, b, c, E1, E2;
    task automatic count(event ev, int weight);
        forever begin @ev; seen = seen + weight; end
    endtask
    initial begin
        checks[0] = a != b && a && c != null;
        a = b;
        checks[1] = a == b && a === b;
        fork
            count(a, 1);
            count(b, 10);
            count(c, 100);
            T1: forever @ E2 seen = seen + 1000;
        join_none
        #1 -> a;             // also triggers b: 11
        #1 -> b;             // 22
        a = c;
        b = a;
        // The tasks wait for copies of the old handle: only the waiter of c
        // wakes (122).
        #1 -> a;
        E2 = E1;
        #1 -> E2;            // T1 waits for the old E2: 122
        c = null;
        checks[2] = !c && c == null && c !== a;
        #1 -> c;             // no effect
        checks[3] = !c.triggered;
        checks[4] = $typename(c) == "event";
    end
endmodule
"#;
        }
        @build simulation(source).four_state(true);
        sim.run_until(5).unwrap();
        let seen = sim.signal("seen");
        let checks = sim.signal("checks");
        assert_eq!(sim.get(seen), BigUint::from(122u32));
        assert_eq!(sim.get(checks), BigUint::from(0b1_1111u8));
    }

    /// 15.5.1: `->>` triggers in the NBA region, after the nonblocking
    /// assignments issued before it; a process `->` unblocks runs in the
    /// active region before them.
    fn events_nonblocking_trigger_runs_in_the_nba_region(sim) {
        @setup {
            let source = r#"`timescale 1ns/1ns
module Top(output int q, output int r);
    event e, f;
    int x;
    initial begin @e; q = x; end
    initial begin @f; r = x; end
    initial begin #1; x <= 5; ->> e; -> f; end
endmodule
"#;
        }
        @build simulation(source).four_state(true);
        sim.run_until(1).unwrap();
        let q = sim.signal("q");
        let r = sim.signal("r");
        assert_eq!(sim.get(q), BigUint::from(5u8));
        assert_eq!(sim.get(r), BigUint::from(0u8));
    }

    /// The example of 15.5.3: an alias and a task argument name the event
    /// they were assigned from.
    fn events_aliases_and_task_arguments_name_one_event(sim) {
        @setup {
            let source = r#"`timescale 1ns/1ns
module Top(output int done_at, output int blast_at);
    event done, blast;
    event done_too = done;
    task trigger(event ev);
        -> ev;
    endtask
    initial begin
        fork
            @ done_too;
            #1 trigger(done);
        join
        done_at = $time;
        fork
            -> blast;
            wait (blast.triggered);
        join
        blast_at = $time + 1;
    end
endmodule
"#;
        }
        @build simulation(source).four_state(true);
        sim.run_until(3).unwrap();
        let done_at = sim.signal("done_at");
        let blast_at = sim.signal("blast_at");
        assert_eq!(sim.get(done_at), BigUint::from(1u8));
        assert_eq!(sim.get(blast_at), BigUint::from(2u8));
    }

    /// The uses of `uvm_event`: a protected event property, `@` and
    /// `triggered` in tasks, a trigger in a function, and a reset that
    /// replaces the event with a new local one.
    fn events_of_a_uvm_event_like_class(sim) {
        @setup {
            let source = r#"`timescale 1ns/1ns
module Top(output int t1, output int t2, output int t3, output int waiters, output bit on);
    class my_event;
        protected event m_event;
        protected int num_waiters;
        protected bit on;
        virtual task wait_trigger();
            num_waiters++;
            @m_event;
            num_waiters--;
        endtask
        virtual task wait_ptrigger();
            if (m_event.triggered) return;
            num_waiters++;
            @m_event;
            num_waiters--;
        endtask
        virtual function void trigger();
            -> m_event;
            on = 1;
        endfunction
        virtual function void reset(bit wakeup = 0);
            event e;
            if (wakeup) -> m_event;
            else if (num_waiters == 0) m_event = e;
            on = 0;
        endfunction
        function int get_num_waiters(); return num_waiters; endfunction
        function bit is_on(); return on; endfunction
    endclass
    my_event ev = new;
    initial begin
        fork
            begin ev.wait_trigger(); t1 = $time; end
            begin #2 ev.trigger(); end
            // Whether it runs before or after the trigger.
            begin #2 ev.wait_ptrigger(); t2 = $time; end
        join
        on = ev.is_on();
        ev.reset();
        fork
            begin ev.wait_trigger(); t3 = $time; end
            begin #1 ev.reset(1); end
        join
        waiters = ev.get_num_waiters();
        on = on && !ev.is_on();
    end
endmodule
"#;
        }
        @build simulation(source).four_state(true);
        sim.run_until(4).unwrap();
        for (name, value) in [("t1", 2u8), ("t2", 2), ("t3", 3), ("waiters", 0), ("on", 1)] {
            let signal = sim.signal(name);
            assert_eq!(sim.get(signal), BigUint::from(value), "{name}");
        }
    }

    /// The uses of `uvm_objection`: events of objects held in an associative
    /// array, triggered and waited for through the array, and a static event.
    fn events_of_objects_in_an_associative_array(sim) {
        @setup {
            let source = r#"`timescale 1ns/1ns
module Top(output int log);
    class objection_events;
        int waiters;
        event raised;
        event dropped;
        static event all_dropped;
    endclass
    objection_events m_events[string];
    task automatic wait_for(string name);
        if (!m_events.exists(name)) m_events[name] = new;
        m_events[name].waiters++;
        @(m_events[name].raised or m_events[name].dropped);
        m_events[name].waiters--;
        log = log * 10 + m_events.size();
    endtask
    initial begin
        fork
            wait_for("a");
            wait_for("b");
            begin
                #1 -> m_events["a"].raised;
                #1 -> m_events["b"].dropped;
                #1 -> objection_events::all_dropped;
            end
            begin @(objection_events::all_dropped); log = log * 10 + 9; end
        join
    end
endmodule
"#;
        }
        @build simulation(source).four_state(true);
        sim.run_until(3).unwrap();
        let log = sim.signal("log");
        assert_eq!(sim.get(log), BigUint::from(229u32));
    }

    /// An event declared through a typedef is an event too; an event control
    /// on a conditional waits for the event it selects; and a process waiting
    /// for a null event stays blocked when it is suspended and resumed
    /// (15.5.5.2).
    fn events_through_typedefs_conditionals_and_null_waits(sim) {
        @setup {
            let source = r#"`timescale 1ns/1ns
module Top(output bit [2:0] q);
    typedef event event_t;
    event_t a, b, none;
    bit select = 1;
    process waiter;
    initial begin @a; q[0] = 1; end
    initial begin @(select ? b : a); @(select ? b : null); q[1] = 1; end
    initial begin
        none = null;
        waiter = process::self();
        @none;
        q[2] = 1;
    end
    initial begin
        #1 -> a;
        #1 -> b;
        #1 -> b;
        waiter.suspend();
        #1 waiter.resume();
    end
endmodule
"#;
        }
        @build simulation(source).four_state(true);
        let q = sim.signal("q");
        sim.run_until(1).unwrap();
        assert_eq!(sim.get(q), BigUint::from(0b001u8));
        sim.run_until(5).unwrap();
        assert_eq!(sim.get(q), BigUint::from(0b011u8));
    }

    /// A wildcard `always` and an `always_ff` that trigger an event, also
    /// through a function, run as processes; they do not block.
    fn events_triggered_by_always_procedures(sim) {
        @setup {
            let source = r#"`timescale 1ns/1ns
module Top(output int seen);
    event e, f, g;
    bit c, d, clk;
    function void fire(); -> g; endfunction
    always @* if (c) -> e;
    always @* if (d) fire();
    always_ff @(posedge clk) -> f;
    initial forever begin @e; seen = seen + 1; end
    initial forever begin @f; seen = seen + 10; end
    initial forever begin @g; seen = seen + 100; end
    initial begin #1 c = 1; #1 d = 1; #1 clk = 1; end
endmodule
"#;
        }
        @build simulation(source).four_state(true);
        sim.run_until(3).unwrap();
        let seen = sim.signal("seen");
        assert_eq!(sim.get(seen), BigUint::from(111u32));
    }

    /// 15.5.3: `triggered` is a one-bit value in a self-determined context.
    fn events_triggered_is_one_bit_wide(sim) {
        @setup {
            let source = r#"`timescale 1ns/1ns
module Top(output longint w);
    event e;
    initial begin #1 -> e; w = {1'b1, e.triggered}; end
endmodule
"#;
        }
        @build simulation(source).four_state(true);
        sim.run_until(1).unwrap();
        let w = sim.signal("w");
        assert_eq!(sim.get(w), BigUint::from(3u8));
    }

    /// A process suspended while it waits for an event misses a trigger
    /// during its suspension: after `resume` it waits for a later one.
    fn events_missed_while_suspended(sim) {
        @setup {
            let source = r#"`timescale 1ns/1ns
module Top(output int q, output int r);
    event e;
    process p;
    initial begin
        fork begin p = process::self(); @e; q = 1; end join_none
        #1 p.suspend();
        #1 -> e;
        #1 p.resume();
        #1 r = q + 10;
        -> e;
    end
endmodule
"#;
        }
        @build simulation(source).four_state(true);
        sim.run_until(5).unwrap();
        let q = sim.signal("q");
        let r = sim.signal("r");
        assert_eq!(sim.get(r), BigUint::from(10u8));
        assert_eq!(sim.get(q), BigUint::from(1u8));
    }

    /// 9.4.3: `wait (e.triggered)` checks its condition again when `e`
    /// names another event, here one triggered in the same time step.
    fn events_triggered_wait_follows_its_variable(sim) {
        @setup {
            let source = r#"`timescale 1ns/1ns
module Top(output int q);
    event a, b, e;
    initial e = a;
    initial begin #0 wait (e.triggered); q = 1; end
    initial begin #1 -> b; e = b; end
endmodule
"#;
        }
        @build simulation(source).four_state(true);
        sim.run_until(2).unwrap();
        let q = sim.signal("q");
        assert_eq!(sim.get(q), BigUint::from(1u8));
    }
}

/// A stopped consumer can leave the next NBA trigger in the same batch.
#[test]
fn resuming_a_partial_event_batch_preserves_each_occurrence() {
    let source = r#"`timescale 1ns/1ns
module Top(output bit twice, three);
    event pulse;
    initial begin
        twice <= repeat(2) @pulse 1;
        three <= repeat(3) @pulse 1;
        #1 ->>pulse; ->>pulse;
    end
    initial begin @pulse; $stop; end
endmodule"#;
    let mut sim = simulation(source).build().unwrap();
    sim.run_until(0).unwrap();
    let before = sim.checkpoint().unwrap();
    sim.run_until(2).unwrap();
    assert!(sim.is_stopped());
    sim.restore(&before).unwrap();
    sim.run_until(2).unwrap();
    assert!(sim.is_stopped());
    sim.run_until(2).unwrap();
    assert_eq!(sim.get(sim.signal("twice")), 1u8.into());
    assert_eq!(sim.get(sim.signal("three")), 0u8.into());
}

/// Pending event triggers keep their remaining count and captured handle across checkpoints.
#[test]
fn controlled_event_triggers_survive_checkpoint() {
    let source = r#"`timescale 1ns/1ns
module Top(output bit seen);
    event a,b;
    initial begin ->> repeat(2) @a b; ->> #1 a; ->> #4 a; end
    initial begin @b; seen=1; end
endmodule"#;
    let mut sim = simulation(source).build().unwrap();
    sim.run_until(1).unwrap();
    assert!(matches!(
        sim.save_state(),
        Err(celox::StateError::Objects(_))
    ));
    let saved = sim.checkpoint().unwrap();
    for _ in 0..2 {
        sim.restore(&saved).unwrap();
        sim.run_until(3).unwrap();
        assert_eq!(sim.get(sim.signal("seen")), 0u8.into());
        sim.run_until(5).unwrap();
        assert_eq!(sim.get(sim.signal("seen")), 1u8.into());
        sim.save_state().unwrap();
    }
}

/// A checkpoint taken between occurrences retains the captured target and
/// remaining repeat count of a trigger waiting on mixed sources.
#[test]
fn mixed_event_trigger_replays_from_checkpoint_bytes() {
    let source = r#"`timescale 1ns/1ns
module Top(output bit hit, wrong);
  event pulse, first, second, dest;
  bit clk;
  initial begin
    dest=first; ->> repeat(2) @(pulse or posedge clk) dest; dest=second;
    #1 ->pulse; #3 clk=1;
  end
  initial begin @first; hit=1; end
  initial begin @second; wrong=1; end
endmodule"#;
    let mut original = simulation(source).build().unwrap();
    original.run_until(2).unwrap();
    let bytes = original.checkpoint().unwrap().to_bytes().unwrap();
    let mut restored = simulation(source).build().unwrap();
    // SAFETY: the same build's checkpoint encoder produced these bytes.
    let checkpoint = unsafe { restored.checkpoint_from_bytes(&bytes) }.unwrap();
    restored.restore(&checkpoint).unwrap();
    for sim in [&mut original, &mut restored] {
        sim.run_until(3).unwrap();
        assert_eq!(sim.get(sim.signal("hit")), 0u8.into());
        sim.run_until(4).unwrap();
        assert_eq!(sim.get(sim.signal("hit")), 1u8.into());
        assert_eq!(sim.get(sim.signal("wrong")), 0u8.into());
    }
}

/// Interleaved future updates retain their place on both sides of the trigger.
#[test]
fn delayed_named_event_gate_restores_surrounding_assignments() {
    let source = r#"`timescale 1ns/1ns
module Top(output int observed, enable);
    event e;
    bit other;
    initial begin @(e iff (enable == 3 && !other) or posedge other); observed = 1; end
    initial begin #1; enable <= #3 3; ->> #3 e; enable <= #3 4; end
endmodule"#;
    let mut original = simulation(source).build().unwrap();
    original.run_until(2).unwrap();
    let bytes = original.checkpoint().unwrap().to_bytes().unwrap();
    let mut resumed = simulation(source).build().unwrap();
    // SAFETY: this test produced the bytes from the same design and backend.
    let checkpoint = unsafe { resumed.checkpoint_from_bytes(&bytes) }.unwrap();
    resumed.restore(&checkpoint).unwrap();
    for sim in [&mut original, &mut resumed] {
        sim.run_until(4).unwrap();
        assert_eq!(sim.get(sim.signal("enable")), 4u8.into());
        assert_eq!(sim.get(sim.signal("observed")), 1u8.into());
    }
}

/// Forms of named events that Celox does not implement are rejected.
/// An in-memory checkpoint preserves the next expected event, including
/// while the waiter is suspended. A missing failure action reports $error.
#[test]
fn wait_order_checkpoint_and_failure_report() {
    let source = r#"`timescale 1ns/1ns
module Top(output bit done);
    event a, b, c;
    process waiter;
    initial begin waiter = process::self(); wait_order(a,b,c) done=1; end
    initial begin #1 ->a; waiter.suspend(); #1 ->c; #1 waiter.resume(); #1 ->b; ->c; end
    initial begin #4; wait_order(c,a,b); end
    initial #5 ->b;
endmodule"#;
    let mut sim = simulation(source).build().unwrap();
    sim.set_fail_on(None);
    sim.run_until(2).unwrap();
    let saved = sim.checkpoint().unwrap();
    for _ in 0..2 {
        sim.restore(&saved).unwrap();
        sim.run_until(5).unwrap();
        assert_eq!(sim.get(sim.signal("done")), 1u8.into());
        let errors = sim
            .drain_runtime_events()
            .into_iter()
            .filter(|event| {
                matches!(event,
            celox::RuntimeEvent::Report(report) if report.severity == celox::Severity::Error
                && report.message == b"wait_order failed")
            })
            .count();
        assert_eq!(errors, 1);
    }
}

#[test]
fn unsupported_named_event_forms_are_rejected() {
    for (body, construct) in [
        (
            "event e; initial ->> @* e;",
            "implicit nonblocking event trigger control",
        ),
        (
            "event e; logic c; initial @(negedge e or posedge c);",
            "edge qualifier on a named event",
        ),
        (
            "bit e; initial wait_order(e);",
            "wait_order operand must name an event",
        ),
        ("event e[2];", "array of named events"),
        ("event e[]; initial e = new[2];", "array of named events"),
        ("event e[$];", "array of named events"),
        (
            "event e; function event f(); return e; endfunction",
            "function returning an event",
        ),
        ("typedef struct { event e; } S; S s;", "unpacked struct"),
        (
            "int x; initial -> x;",
            "event trigger of a value that is not a named event",
        ),
    ] {
        let source = format!("module Top; {body} endmodule");
        let error = simulation(&source)
            .build()
            .err()
            .unwrap_or_else(|| panic!("{body} must be rejected"));
        let error = format!("{error:?}");
        assert!(error.contains(construct), "{body}: {error}");
    }
    let error = simulation("module Top(output event e); endmodule")
        .build()
        .err()
        .unwrap_or_else(|| panic!("an event port must be rejected"));
    assert!(format!("{error:?}").contains("event port"), "{error:?}");
}

/// Named events stay out of state files: a save is refused while a process
/// waits for an event or a trigger is still visible to `triggered`.
#[test]
fn state_files_refuse_pending_named_events() {
    let source = r#"`timescale 1ns/1ns
module Top(output int q);
    event e;
    initial begin @e; q = 1; end
    initial #2 -> e;
endmodule
"#;
    let mut sim = simulation(source).build().unwrap();
    sim.run_until(1).unwrap();
    assert!(matches!(
        sim.save_state(),
        Err(celox::StateError::Objects(_))
    ));
    sim.run_until(2).unwrap();
    assert!(matches!(
        sim.save_state(),
        Err(celox::StateError::Objects(_))
    ));
    sim.run_until(3).unwrap();
    assert_eq!(sim.get(sim.signal("q")), BigUint::from(1u8));
    sim.save_state().unwrap();
}

/// A state file keeps the events it saves apart from those a loaded
/// simulation creates later.
#[test]
fn state_files_keep_loaded_events_distinct() {
    let source = r#"`timescale 1ns/1ns
module Top(output int q);
    event saved;
    task automatic make(); event e; saved = e; endtask
    // Without the saved heap state, `e` would get the handle of `saved`.
    task automatic fire(); event e; -> e; endtask
    initial begin
        #1 make();
        #2 fork begin @saved; q = q + 1; end join_none
        #1 fire();
    end
endmodule
"#;
    let mut sim = simulation(source).build().unwrap();
    sim.run_until(2).unwrap();
    let file = sim.save_state().unwrap();
    let mut loaded = simulation(source).build().unwrap();
    loaded.load_state(&file).unwrap();
    loaded.run_until(10).unwrap();
    assert_eq!(loaded.get(loaded.signal("q")), BigUint::from(0u8));
}

/// A completed `wait (e.triggered)` leaves nothing that keeps a later save
/// from succeeding.
#[test]
fn state_files_save_after_a_completed_triggered_wait() {
    let source = r#"`timescale 1ns/1ns
module Top(output int q);
    event e;
    initial begin wait (e.triggered); q = 1; #10; q = 2; end
    initial #1 -> e;
endmodule
"#;
    let mut sim = simulation(source).build().unwrap();
    sim.run_until(3).unwrap();
    assert_eq!(sim.get(sim.signal("q")), BigUint::from(1u8));
    sim.save_state().unwrap();
}

/// A write changes only the probed parts of a variable it overlaps: an event
/// control on a part (IEEE 1800-2023 9.4.2) waits for a write of its bits,
/// at a constant or a run-time offset, not for one of the variable's other
/// bits, nor for one that leaves them unchanged. The line is that of Icarus
/// Verilog 13.0.
#[test]
fn event_controls_on_parts_see_only_overlapping_writes() {
    let source = r#"`timescale 1ns/1ns
module top;
  logic [15:0] v = '0;
  logic [7:0] mem [4];
  int lo = 0, mid = 0, hi = 0, m1 = 0;
  int i;
  always @(v[3:0]) lo++;
  always @(v[7:4]) mid++;
  always @(v[15:12]) hi++;
  always @(mem[1]) m1++;
  initial begin
    for (int k = 0; k < 4; k++) mem[k] = '0;
    #1 v[11:8] = 4'hf;
    #1 v[5] = 1'b1;
    #1 v[1:0] = 2'b11;
    #1 v[13] = 1'b1;
    #1 v[13] = 1'b1;
    #1 i = 6; v[i] = 1'b1;
    #1 i = 9; v[i] = 1'b0;
    #1 mem[2] = 8'h5;
    #1 i = 1; mem[i] = 8'h7;
    #1 $display("lo=%0d mid=%0d hi=%0d m1=%0d", lo, mid, hi, m1);
    $finish;
  end
endmodule
"#;
    let mut sim =
        celox::Simulation::from_sv_sources(vec![(source, std::path::Path::new("parts.sv"))], "top")
            .four_state(true)
            .build()
            .unwrap();
    sim.run_until(100).unwrap();
    let lines: Vec<_> = sim
        .drain_runtime_events()
        .into_iter()
        .filter_map(|event| match event {
            celox::RuntimeEvent::Display { message } => {
                Some(String::from_utf8_lossy(&message).into_owned())
            }
            _ => None,
        })
        .collect();
    assert_eq!(lines, ["lo=1 mid=2 hi=1 m1=2"]);
}
