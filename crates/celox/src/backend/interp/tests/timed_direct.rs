//! Interactions between interpreted process continuations and the runtime scheduler.

use super::*;

fn simulation(source: &str) -> crate::Simulation<InterpBackend> {
    let sim = crate::Simulation::from_sv_sources(
        vec![(source, std::path::Path::new("process.sv"))],
        "tb",
    )
    .four_state(true)
    .build_interpreter()
    .unwrap();
    assert!(sim.simulator.backend.direct.is_some());
    sim
}

#[test]
fn direct_two_state_starts_with_zero_before_array_writes() {
    let source = "`timescale 1ns/1ns
        module tb;
            logic [64:0] mem[0:256];
            logic [7:0] init=8'hax;
            wire [64:0] first=mem[0], last=mem[256];
            logic [7:0] before_write;
            initial begin
              #2; before_write = mem[256][7:0];
              mem[256][7:0] = init | 8'h05;
              #2; $finish;
            end
        endmodule";
    let mut sim = crate::Simulation::from_sv_sources(
        vec![(source, std::path::Path::new("two-state.sv"))],
        "tb",
    )
    .four_state(false)
    .build_interpreter()
    .unwrap();
    sim.run_until(1).unwrap();
    let saved = sim.checkpoint().unwrap();
    for _ in 0..2 {
        assert_eq!(
            sim.get_four_state(sim.signal("last")),
            (0u8.into(), 0u8.into())
        );
        assert_eq!(
            sim.get_four_state(sim.signal("init")),
            (0xa0u8.into(), 0u8.into())
        );
        sim.run_until(3).unwrap();
        for (name, expected) in [("first", 0u8), ("last", 0xa5), ("before_write", 0)] {
            assert_eq!(
                sim.get_four_state(sim.signal(name)),
                (expected.into(), 0u8.into()),
                "{name}"
            );
        }
        sim.restore(&saved).unwrap();
    }
}

#[test]
fn direct_resident_x_preserves_strided_defaults_and_partial_writes() {
    let mut sim = simulation(
        "`timescale 1ns/1ns
        module tb;
            logic [64:0] mem[0:256];
            wire [64:0] first=mem[0], last=mem[256];
            wire [8:0] floating;
            logic [8:0] explicit_value=9'h155;
            initial begin
               #2; mem[256][7:0]=8'h35;
               #2; $finish;
            end
        endmodule",
    );
    sim.run_until(1).unwrap();
    let snapshot = sim.checkpoint().unwrap();
    let all = (1u128 << 65) - 1;
    for _ in 0..2 {
        assert_eq!(
            sim.get_four_state(sim.signal("last")),
            (all.into(), all.into())
        );
        assert_eq!(
            sim.get_four_state(sim.signal("floating")),
            (0u8.into(), 511u16.into())
        );
        assert_eq!(
            sim.get_four_state(sim.signal("explicit_value")),
            (0x155u16.into(), 0u8.into())
        );
        sim.run_until(3).unwrap();
        assert_eq!(
            sim.get_four_state(sim.signal("first")),
            (all.into(), all.into())
        );
        let mask = all & !255u128;
        assert_eq!(
            sim.get_four_state(sim.signal("last")),
            ((mask | 0x35).into(), mask.into())
        );
        sim.restore(&snapshot).unwrap();
    }
}

#[test]
fn direct_clock_skips_independent_lanes_and_restores_intervening_writes() {
    let mut src = String::from(
        "module tb(input bit clk, cold, input logic [7:0] a, b, c, d, output logic [31:0] q);
           always_ff @(posedge clk) begin
              q[7:0]   <= a;
              q[15:8]  <= b;
              q[23:16] <= c;
              q[31:24] <= d;
           end ",
    );
    for i in 0..4096 {
        src.push_str(&format!("wire w{i} = ~cold;"));
    }
    src.push_str("endmodule");
    let mut sim = simulation(&src);
    let clk = sim.simulator.event("clk");
    let q = sim.signal("q");
    let c = sim.signal("c");
    for (name, value) in [("a", 1u8), ("b", 2), ("c", 3), ("d", 4)] {
        sim.simulator.set(sim.signal(name), value);
    }
    sim.simulator.eval_comb().unwrap();
    for _ in 0..4 {
        sim.simulator.backend.eval_only_ff_at(clk).unwrap();
        sim.simulator.backend.apply_ff_at(clk).unwrap();
        assert_eq!(sim.get(q), 0x04030201u32.into());
    }
    let skipped = sim
        .simulator
        .backend
        .direct
        .as_ref()
        .unwrap()
        .cache
        .skipped_clock_words();
    assert!(skipped > 0);

    // A host write after an idle sample still needs every retained lane.
    sim.simulator.backend.eval_only_ff_at(clk).unwrap();
    sim.simulator.set(q, 0u32);
    sim.simulator
        .set_four_state(c, 0x56u8.into(), 0x50u8.into());
    sim.simulator.backend.apply_ff_at(clk).unwrap();
    assert_eq!(sim.get_four_state(q), (0x04030201u32.into(), 0u8.into()));
    sim.simulator.backend.eval_only_ff_at(clk).unwrap();
    sim.simulator.backend.apply_ff_at(clk).unwrap();
    assert_eq!(
        sim.get_four_state(q),
        (0x04560201u32.into(), 0x00500000u32.into())
    );
}

#[test]
fn direct_retained_clock_samples_keep_masks_and_publish_overlapping_edges_in_order() {
    let mut src = String::from("module tb(input bit clk, cold, input logic [7:0] d, other");
    for i in 0..131 {
        src.push_str(&format!(", output logic [7:0] q{i}"));
    }
    src.push_str("); always_ff @(posedge clk) begin ");
    for i in 0..130 {
        src.push_str(&format!("q{i} <= d; "));
    }
    src.push_str("q130 <= other; end ");
    for i in 0..4096 {
        src.push_str(&format!("wire w{i} = ~cold;"));
    }
    src.push_str("endmodule");
    let mut sim = simulation(&src);
    let clk = sim.simulator.event("clk");
    let (d, other, first, high, last) = (
        sim.signal("d"),
        sim.signal("other"),
        sim.signal("q0"),
        sim.signal("q127"),
        sim.signal("q130"),
    );
    let skipped = |sim: &crate::Simulation<InterpBackend>| {
        sim.simulator
            .backend
            .direct
            .as_ref()
            .unwrap()
            .cache
            .skipped_clock_words()
    };
    let value = (BigUint::from(0xefu8), BigUint::from(0x35u8));
    sim.simulator
        .set_four_state(d, value.0.clone(), value.1.clone());
    sim.simulator.eval_comb().unwrap();
    for i in 0..4u8 {
        sim.simulator.set(other, i);
        sim.simulator.backend.eval_only_ff_at(clk).unwrap();
        sim.simulator.backend.apply_ff_at(clk).unwrap();
        assert_eq!(sim.get(last), i.into());
    }
    assert!(skipped(&sim) > 0);
    let saved = sim.checkpoint().unwrap();
    for _ in 0..2 {
        // The first word remains unchanged while the last word runs.
        // Change the RHS and both ends of that idle word after sampling.
        sim.simulator.set(other, 7u8);
        sim.simulator.backend.eval_only_ff_at(clk).unwrap();
        sim.simulator.set(d, 0x48u8);
        sim.simulator.set(first, 0u8);
        sim.simulator.set(high, 0x93u8);
        sim.simulator.backend.apply_ff_at(clk).unwrap();
        for output in [first, high] {
            assert_eq!(sim.get_four_state(output), value);
        }
        assert_eq!(sim.get(last), 7u8.into());
        for _ in 0..3 {
            sim.simulator.backend.eval_apply_ff_at(clk).unwrap();
        }
        assert_eq!(sim.get(first), 0x48u8.into());
        sim.simulator.backend.eval_only_ff_at(clk).unwrap();
        sim.simulator.set(d, 0x98u8);
        sim.simulator.backend.eval_only_ff_at(clk).unwrap();
        sim.simulator.set(first, 0u8);
        sim.simulator.backend.apply_ff_at(clk).unwrap();
        assert_eq!(sim.get(first), 0x48u8.into());
        sim.simulator.backend.apply_ff_at(clk).unwrap();
        assert_eq!(sim.get(first), 0x98u8.into());
        sim.restore(&saved).unwrap();
    }
}

#[test]
fn direct_cached_scalar_copy_counts_four_state_edges_after_restore() {
    let wires = (0..80)
        .map(|n| format!("wire w{n}; assign w{n} = source;\n"))
        .collect::<String>();
    let mut sim = simulation(&format!(
        "`timescale 1ns/1ns
        module tb;
            logic source = 0;
            {wires}
            int changes = 0, rises = 0, falls = 0;
            initial begin #1; forever @(w40) changes = changes + 1; end
            initial begin #1; forever @(posedge w40) rises = rises + 1; end
            initial begin #1; forever @(negedge w40) falls = falls + 1; end
            initial begin
                #2; source = 1'bx;
                #1; source = 1'bz;
                #1; source = 1;
                #1; source = 1'bx;
                #1; source = 0;
            end
        endmodule"
    ));
    sim.run_until(1).unwrap();
    let snapshot = sim.checkpoint().unwrap();
    for _ in 0..2 {
        sim.run_until(7).unwrap();
        assert_eq!(sim.get(sim.signal("changes")), 5u8.into());
        assert_eq!(sim.get(sim.signal("rises")), 2u8.into());
        assert_eq!(sim.get(sim.signal("falls")), 2u8.into());
        sim.restore(&snapshot).unwrap();
    }
}

#[test]
fn direct_cached_wires_follow_data_and_mask_across_restore() {
    let wires = (0..80)
        .map(|n| format!("wire w{n}; assign w{n} = source;\n"))
        .collect::<String>();
    let mut sim = simulation(&format!(
        "`timescale 1ns/1ns
        module tb;
            logic source;
            logic [191:0] bus;
            logic [71:0] mem [0:63];
            wire [71:0] word_out;
            assign word_out = mem[57];
            wire [71:0] part;
            assign part = bus[130:59];
            {wires}
            initial begin
                source = 0; bus = '0; mem[57] = '0;
                #1; source = 1; bus[59] = 1; mem[57] = bus[130:59];
                #1; source = 1'bx; bus[130] = 1'bx; mem[57] = bus[130:59];
                #1; source = 1'bz; bus[130] = 1'bz; mem[57] = bus[130:59];
                #1; source = 0; bus[59] = 0; bus[130] = 0; mem[57] = bus[130:59];
            end
        endmodule"
    ));
    sim.run_until(1).unwrap();
    let snapshot = sim.checkpoint().unwrap();
    for _ in 0..2 {
        for time in 1..=4 {
            sim.run_until(time).unwrap();
            assert_eq!(
                sim.get_four_state(sim.signal("w79")),
                sim.get_four_state(sim.signal("source")),
            );
            assert_eq!(
                sim.get_four_state(sim.signal("word_out")),
                sim.get_four_state(sim.signal("part")),
            );
            let (data, mask) = sim.get_four_state(sim.signal("bus"));
            assert_eq!(
                sim.get_four_state(sim.signal("part")),
                (data >> 59usize, mask >> 59usize),
            );
        }
        sim.restore(&snapshot).unwrap();
    }
}

#[test]
fn direct_indexed_feedback_resettles_after_an_input_change_and_restore() {
    let wiring = (0..80)
        .map(|n| format!("assign bus[{n}] = b ^ noise;\n"))
        .collect::<String>();
    let mut sim = simulation(&format!(
        "`timescale 1ns/1ns
        module tb;
            bit select, noise;
            wire a, b;
            wire [79:0] bus;
            assign a = select ? b : 1'b0;
            assign b = select ? 1'b1 : a;
            {wiring}
            always #1 noise = ~noise;
            always #4 select = ~select;
        endmodule"
    ));
    sim.run_until(2).unwrap();
    let snapshot = sim.checkpoint().unwrap();
    let ones = (BigUint::from(1u8) << 80usize) - 1u8;
    for _ in 0..2 {
        for time in 3..=7 {
            sim.run_until(time).unwrap();
            let high = (time >= 4) ^ (time % 2 != 0);
            let expected = if high {
                ones.clone()
            } else {
                BigUint::default()
            };
            assert_eq!(
                sim.get_four_state(sim.signal("bus")),
                (expected, BigUint::default())
            );
        }
        sim.restore(&snapshot).unwrap();
    }
}

#[test]
fn direct_indexed_process_edges_preserve_pulses_across_runs_and_restore() {
    // Cross the static waiter indexing threshold. The two processes toggle
    // the same clock in one active region, with an unrelated writer between.
    let waiters = (0..40)
        .map(|n| format!("initial begin @(posedge idle); sink[{n}] = 1; end\n"))
        .collect::<String>();
    let mut sim = simulation(&format!(
        "`timescale 1ns/1ns
        module tb;
            bit clk, idle, other;
            bit [39:0] sink;
            bit [7:0] q;
            {waiters}
            initial begin #5; clk = 1; end
            initial begin #5; other = 1; end
            initial begin #5; clk = 0; end
            always_ff @(posedge clk) q <= q + 1;
        endmodule"
    ));
    sim.run_until(4).unwrap();
    let snapshot = sim.checkpoint().unwrap();
    for _ in 0..2 {
        sim.run_until(6).unwrap();
        assert_eq!(sim.get(sim.signal("clk")), 0u8.into());
        assert_eq!(sim.get(sim.signal("other")), 1u8.into());
        assert_eq!(sim.get(sim.signal("q")), 1u8.into());
        sim.restore(&snapshot).unwrap();
    }
}

#[test]
fn direct_selected_sensitivity_tracks_mask_changes_across_words() {
    let mut sim = simulation(
        "`timescale 1ns/1ns
        module tb;
            logic [129:0] bus;
            bit [7:0] hits;
            always @(bus[70:7]) hits = hits + 1;
            initial begin
                #1; bus = '0;
                #1; bus[6] = 1;
                #1; bus[70] = 1'bx;
                #1; bus[70] = 1'bz;
                #1; bus[71] = 1;
            end
        endmodule",
    );
    for (time, hits) in [(1, 1u8), (2, 1), (3, 2), (4, 3), (5, 3)] {
        sim.run_until(time).unwrap();
        assert_eq!(sim.get(sim.signal("hits")), hits.into(), "at {time}");
    }
}

#[test]
fn direct_pulse_wakes_waiter_and_register_between_delays() {
    let mut sim = simulation(
        "`timescale 1ns/1ns
        module tb;
            bit clk, seen;
            bit [7:0] q;
            always #5 begin clk = 1; clk = 0; end
            always_ff @(posedge clk) q <= q + 1;
            initial begin @(posedge clk); seen = 1; end
        endmodule",
    );
    sim.run_until(4).unwrap();
    assert_eq!(sim.get(sim.signal("seen")), 0u8.into());
    sim.run_until(6).unwrap();
    assert_eq!(sim.get(sim.signal("clk")), 0u8.into());
    assert_eq!(sim.get(sim.signal("seen")), 1u8.into());
    assert_eq!(sim.get(sim.signal("q")), 1u8.into());
}

#[test]
fn direct_checkpoint_restores_repeat_counter_and_edge_wait() {
    let mut sim = simulation(
        "`timescale 1ns/1ns
        module tb;
            bit clk;
            bit [7:0] q, saved;
            always #1 clk = ~clk;
            always_ff @(posedge clk) q <= q + 1;
            initial begin
                repeat (3) @(posedge clk);
                @(negedge clk);
                saved = q;
                wait (q == 4);
                $finish;
            end
        endmodule",
    );
    sim.run_until(3).unwrap();
    let checkpoint = sim.checkpoint().unwrap();
    for _ in 0..2 {
        sim.run_until(10).unwrap();
        assert!(sim.is_finished());
        assert_eq!(sim.time(), 7);
        assert_eq!(sim.get(sim.signal("saved")), 3u8.into());
        assert_eq!(sim.get(sim.signal("q")), 4u8.into());
        sim.restore(&checkpoint).unwrap();
    }
}

#[test]
fn direct_delayed_nonblocking_assignment_captures_rhs_at_issue() {
    let mut sim = simulation(
        "`timescale 1ns/1ns
        module tb;
            logic [7:0] d, q;
            initial begin
                d = 8'h5x;
                q <= #2 d;
                d = '0;
                #3;
                $finish;
            end
        endmodule",
    );
    sim.run_until(1).unwrap();
    let q = sim.signal("q");
    assert_eq!(sim.get_four_state(q).1, 255u8.into());
    sim.run_until(3).unwrap();
    assert_eq!(sim.get_four_state(q), (95u8.into(), 15u8.into()));
}

#[test]
fn direct_wildcard_tracks_pulses_through_port_and_net_copies() {
    let mut sim = simulation(
        "`timescale 1ns/1ns
        module Sink(input wire [1:0] a, output wire [7:0] q);
            logic [7:0] held = 0;
            assign q = held;
            always @* if (!a) held = held + 1;
        endmodule
        module tb;
            wire [7:0] q;
            logic [1:0] a = 0;
            wire [1:0] b;
            assign b = a;
            Sink dut(b, q);
            initial begin #2; a = 2; a = 0; #2; $finish; end
        endmodule",
    );
    sim.run_until(1).unwrap();
    assert_eq!(sim.get(sim.signal("q")), 0u8.into());
    sim.run_until(3).unwrap();
    assert_eq!(sim.get(sim.signal("q")), 1u8.into());
}

#[test]
fn direct_ff_part_publication_counts_edges_before_settle() {
    let mut sim = simulation(
        "`timescale 1ns/1ns
        module tb;
            bit clk, seen;
            bit [1:0] q = 1;
            always_ff @(posedge clk) q[1] <= 1;
            always_ff @(posedge clk) begin q[0] <= 0; q[0] <= 1; end
            initial begin @(negedge q); seen = 1; end
            initial #1 clk = 1;
        endmodule",
    );
    sim.run_until(2).unwrap();
    assert_eq!(sim.get(sim.signal("q")), 3u8.into());
    assert_eq!(sim.get(sim.signal("seen")), 1u8.into());
}

#[test]
fn direct_dynamic_nba_samples_a_new_position_and_delay_on_each_edge() {
    let mut sim = simulation(
        "`timescale 1ns/1ns
        module tb;
            bit clk;
            bit [7:0] q;
            logic [3:0] pos, ticks;
            always_ff @(posedge clk) q[pos] <= #(ticks) 1'b1;
            initial begin
                pos = 1; ticks = 4; #1; clk = 1;
                #1; clk = 0; pos = 3; ticks = 1;
                #1; clk = 1;
                #1; clk = 0; pos = 'x; ticks = 0;
                #1; clk = 1;
            end
        endmodule",
    );
    sim.run_until(3).unwrap();
    assert_eq!(sim.get(sim.signal("q")), 0u8.into());
    sim.run_until(4).unwrap();
    assert_eq!(sim.get(sim.signal("q")), 8u8.into());
    sim.run_until(6).unwrap();
    assert_eq!(sim.get(sim.signal("q")), 10u8.into());
}

#[test]
fn direct_program_exit_preserves_other_instances_and_their_deferred_reports() {
    let mut sim = simulation(
        r#"`timescale 1ns/1ns
        module tb;
            Stopper a();
            Other b();
        endmodule
        program Stopper;
            initial begin
                assert final (1) $display("discarded");
                #0; $exit;
            end
            initial begin #1; $display("cancelled"); end
        endprogram
        program Other;
            initial begin
                assert final (1) $display("kept");
                #2; $display("done");
            end
        endprogram"#,
    );
    sim.run_until(3).unwrap();
    let reports = sim.drain_runtime_events();
    assert!(
        matches!(reports.as_slice(), [
            crate::RuntimeEvent::Display { message: kept },
            crate::RuntimeEvent::Display { message: done },
        ] if kept == b"kept" && done == b"done"),
        "{reports:?}",
    );
}

#[test]
fn direct_structure_copy_captures_four_state_array_members_before_suspension() {
    let mut sim = simulation(
        r#"`timescale 1ns/1ns
        module tb(output logic [3:0] q);
            typedef struct { logic [3:0] data[2]; } packet_t;
            packet_t src, saved;
            initial begin
                src = '{'{4'b10xz, 4'bz001}};
                saved = src;
                src.data[1] = 4'b1111;
                #1 q = saved.data[1];
            end
        endmodule"#,
    );
    sim.run_until(1).unwrap();
    assert_eq!(
        sim.get_four_state(sim.signal("q")),
        (1u8.into(), 8u8.into())
    );
}

#[test]
fn direct_method_observes_changes_through_an_alias() {
    let mut sim = simulation(
        r#"`timescale 1ns/1ns
        module tb;
            class Counter;
                string label;
                int n;
                function new(string text);
                    label = text;
                endfunction
                function void bump(int by);
                    n += by;
                endfunction
                function int read_count();
                    return n;
                endfunction
            endclass
            Counter c, other;
            int at_tick, length;
            initial begin
                c = new("abc");
                other = c;
                #3 other.bump(7);
            end
            initial begin
                #1 wait (c.read_count() == 7);
                at_tick = $time;
                length = c.label.len();
            end
        endmodule"#,
    );
    sim.run_until(4).unwrap();
    assert_eq!(sim.get(sim.signal("at_tick")), 3u8.into());
    assert_eq!(sim.get(sim.signal("length")), 3u8.into());
}

#[test]
fn direct_queue_copy_and_random_stream_survive_restore() {
    let mut sim = simulation(
        "`timescale 1ns/1ns
        module tb;
            int values[$], saved[$];
            int first, last;
            bit [31:0] sample_value;
            initial begin
                values.push_back(5);
                saved = values;
                #2 values.push_front(8);
                sample_value = $urandom();
                first = values[0];
                last = saved[0];
            end
        endmodule",
    );
    sim.run_until(1).unwrap();
    let checkpoint = sim.checkpoint().unwrap();
    sim.run_until(3).unwrap();
    let sample = sim.get(sim.signal("sample_value"));
    sim.restore(&checkpoint).unwrap();
    sim.run_until(3).unwrap();
    assert_eq!(sim.get(sim.signal("first")), 8u8.into());
    assert_eq!(sim.get(sim.signal("last")), 5u8.into());
    assert_eq!(sim.get(sim.signal("sample_value")), sample);
}

#[test]
fn direct_constraint_solver_commits_only_satisfiable_results() {
    let mut sim = simulation(
        "module tb;
            class Packet;
                rand bit [3:0] x;
                int limit;
                constraint bounds { x == 3; x < limit; }
            endclass
            Packet p;
            bit sat, unsat;
            int result;
            initial begin
                p = new;
                p.limit = 4;
                sat = p.randomize();
                p.limit = 2;
                unsat = !p.randomize();
                result = p.x;
            end
        endmodule",
    );
    sim.run_until(0).unwrap();
    assert_eq!(sim.get(sim.signal("sat")), 1u8.into());
    assert_eq!(sim.get(sim.signal("unsat")), 1u8.into());
    assert_eq!(sim.get(sim.signal("result")), 3u8.into());
}

#[test]
fn direct_function_copies_output_and_inout_after_return() {
    let mut sim = simulation(
        "module tb;
            int a, b, result, total;
            function automatic int update(input int x, output int y, inout int z);
                y = x + 1;
                z = z + 3;
                total += y;
                return y + z;
            endfunction
            initial begin
                b = 10;
                result = update(5, a, b);
            end
        endmodule",
    );
    sim.run_until(0).unwrap();
    for (signal, expected) in [("a", 6u8), ("b", 13), ("total", 6), ("result", 19)] {
        assert_eq!(sim.get(sim.signal(signal)), expected.into(), "{signal}");
    }
}

#[test]
fn direct_process_and_format_requests_share_a_frame() {
    let mut sim = simulation(
        r#"module tb;
            event e;
            string message;
            int length;
            bit fired;
            initial begin
                -> e;
                message = $sformatf("event %0d", 25);
                fired = e.triggered;
                length = message.len();
            end
        endmodule"#,
    );
    sim.run_until(0).unwrap();
    assert_eq!(sim.get(sim.signal("length")), 8u8.into());
    assert_eq!(sim.get(sim.signal("fired")), 1u8.into());
}

#[test]
fn direct_nba_trigger_samples_a_signed_repeat_count_once() {
    let mut sim = simulation(
        "module tb;
            event tick, done;
            int calls;
            bit seen;
            function automatic int count();
                calls++;
                return -1;
            endfunction
            initial ->> repeat(count()) @tick done;
            initial begin @done; seen = 1; end
        endmodule",
    );
    sim.run_until(0).unwrap();
    assert_eq!(sim.get(sim.signal("seen")), 1u8.into());
    assert_eq!(sim.get(sim.signal("calls")), 1u8.into());
}

#[test]
fn direct_case_inside_keeps_the_string_selected_before_label_effects() {
    let mut sim = simulation(
        r#"module tb;
            string word = "m";
            bit matched;
            function automatic string update();
                word = "z";
                return "n";
            endfunction
            initial begin
                case (word) inside
                    [update():"o"]: matched = 0;
                    ["a":"p"]: matched = word == "z";
                    default: matched = 0;
                endcase
            end
        endmodule"#,
    );
    sim.run_until(0).unwrap();
    assert_eq!(sim.get(sim.signal("matched")), 1u8.into());
}

#[test]
fn direct_function_loop_distinguishes_continue_break_and_return() {
    let mut sim = simulation(
        "module tb;
            int result;
            function automatic int scan(input int stop);
                int total = 0;
                for (int i = 0; i < 8; i++) begin
                    case (i)
                        0: continue;
                        3: if (stop == i) return total;
                        4: break;
                    endcase
                    total += i;
                end
                return total;
            endfunction
            initial result = 10 * scan(3) + scan(5);
        endmodule",
    );
    sim.run_until(0).unwrap();
    assert_eq!(sim.get(sim.signal("result")), 36u8.into());
}

#[test]
fn direct_container_receiver_sees_mutations_by_its_argument() {
    let mut sim = simulation(
        r#"module tb;
            class Words;
                string q[$];
            endclass
            Words w;
            bit ok;
            initial begin
                w = new;
                w.q.push_back("left");
                w.q.push_back("right");
                w.q.push_back(w.q.pop_front());
                ok = w.q.size() == 2 && w.q[0] == "right" && w.q[1] == "left";
            end
        endmodule"#,
    );
    sim.run_until(0).unwrap();
    assert_eq!(sim.get(sim.signal("ok")), 1u8.into());
}

#[test]
fn direct_real_delay_and_repeat_sample_a_function_once() {
    let mut sim = simulation(
        "`timescale 1ns/1ns
        module tb;
            int calls, count;
            function automatic real duration();
                calls++;
                return 1.5;
            endfunction
            initial begin
                #(duration());
                repeat (duration()) count++;
            end
        endmodule",
    );
    sim.run_until(1).unwrap();
    assert_eq!(sim.get(sim.signal("calls")), 1u8.into());
    assert_eq!(sim.get(sim.signal("count")), 0u8.into());
    sim.run_until(2).unwrap();
    assert_eq!(sim.get(sim.signal("calls")), 2u8.into());
    assert_eq!(sim.get(sim.signal("count")), 2u8.into());
}

#[test]
fn direct_untimed_initializers_preserve_block_order_and_do_not_repeat() {
    let source = "module tb(input bit clk, output bit [7:0] q);
        bit [7:0] seed = 3;
        initial q = seed + 4;
        always_ff @(posedge clk) q <= q + 1;
    endmodule";
    let mut sim =
        crate::Simulator::from_sv_sources(vec![(source, std::path::Path::new("init.sv"))], "tb")
            .build_interpreter()
            .unwrap();
    assert!(sim.backend.direct.is_some());
    let q = sim.signal("q");
    assert_eq!(sim.get(q), 7u8.into());
    sim.tick(sim.event("clk")).unwrap();
    assert_eq!(sim.get(q), 8u8.into());
}

#[test]
fn direct_function_case_compares_both_planes_before_later_labels() {
    let mut sim = simulation(
        "module tb;
            int hits;
            logic [15:0] result;
            function automatic logic [1:0] next_label();
                hits++;
                return 2'bx1;
            endfunction
            function automatic logic [3:0] choose(input logic [1:0] v);
                case (v)
                    2'bz1: return 1;
                    2'b11: return 2;
                    next_label(): return 3;
                    default: return 4;
                endcase
            endfunction
            initial begin
                result[15:12] = choose(2'bz1);
                result[11:8] = choose(2'b11);
                result[7:4] = choose(2'bx1);
                result[3:0] = choose(2'b00);
            end
        endmodule",
    );
    sim.run_until(0).unwrap();
    assert_eq!(sim.get(sim.signal("hits")), 2u8.into());
    assert_eq!(sim.get(sim.signal("result")), 0x1234u16.into());
}

#[test]
fn direct_function_results_precede_output_copy_and_nba_commit() {
    let mut sim = simulation(
        "module tb;
            logic [3:0] data, immediate, delayed, saved;
            bit [3:0] binary;
            int calls;
            function automatic logic [3:0] capture(input logic [3:0] v, output logic [3:0] other);
                calls++;
                other = {v[1:0], v[3:2]};
                return v;
            endfunction
            initial begin
                data = 4'b0xz1;
                immediate = capture(data, data);
                delayed <= capture(data, data);
                binary = capture(data, saved);
            end
        endmodule",
    );
    sim.run_until(0).unwrap();
    for (name, bits, mask) in [
        ("immediate", 5u8, 6u8),
        ("data", 5, 6),
        ("saved", 5, 9),
        ("delayed", 5, 9),
        ("binary", 1, 0),
    ] {
        let signal = sim.signal(name);
        let (v, m) = sim.get_four_state(signal);
        assert_eq!((v, m), (BigUint::from(bits), BigUint::from(mask)), "{name}");
    }
    assert_eq!(sim.get(sim.signal("calls")), 3u8.into());
}

#[test]
fn direct_function_case_samples_a_reference_once() {
    let mut sim = simulation(
        "module tb;
            int count, result;
            function automatic int next_value(ref int n);
                n++;
                return n;
            endfunction
            function automatic int select_value(ref int n);
                case (next_value(n))
                    0: return 0;
                    1, 2: return n + 10;
                    default: return -1;
                endcase
            endfunction
            initial result = select_value(count);
        endmodule",
    );
    sim.run_until(0).unwrap();
    assert_eq!(sim.get(sim.signal("count")), 1u8.into());
    assert_eq!(sim.get(sim.signal("result")), 11u8.into());
}

#[test]
fn direct_hierarchical_clock_uses_the_owners_edge_and_storage() {
    let mut sim = simulation(
        "`timescale 1ns/1ns
        module Child;
            int ticks = 1;
            always @(posedge tb.clk) ticks <= ticks + 1;
        endmodule
        module tb;
            bit clk;
            Child a();
            Child b();
            int seen;
            initial a.ticks = 7;
            always #1 clk = ~clk;
            initial #4 seen = a.ticks * 10 + b.ticks;
        endmodule",
    );
    sim.run_until(4).unwrap();
    assert_eq!(sim.get(sim.signal("seen")), 93u8.into());
}

#[test]
fn direct_package_variables_are_shared_between_instances() {
    let mut sim = simulation(
        "`timescale 1ns/1ns
        package values;
            int count = 4;
        endpackage
        module Reader(output int seen);
            initial #2 seen = values::count;
        endmodule
        module tb;
            int observed;
            Reader child(.seen(observed));
            initial #1 values::count += 3;
        endmodule",
    );
    sim.run_until(2).unwrap();
    assert_eq!(sim.get(sim.signal("observed")), 7u8.into());
    assert_eq!(sim.get(sim.signal("values::count")), 7u8.into());
}

#[test]
fn direct_package_property_wakes_waiter_in_another_instance() {
    let mut sim = simulation(
        "`timescale 1ns/1ns
        package values;
            class Counter;
                int count;
            endclass
            Counter shared;
        endpackage
        module Writer;
            initial #7 values::shared.count = 3;
        endmodule
        module tb;
            Writer child();
            int observed;
            initial begin
                values::shared = new;
                wait (values::shared.count == 3);
                observed = int'($time);
            end
        endmodule",
    );
    sim.run_until(6).unwrap();
    assert_eq!(sim.get(sim.signal("observed")), 0u8.into());
    sim.run_until(8).unwrap();
    assert_eq!(sim.get(sim.signal("observed")), 7u8.into());
}

#[test]
fn direct_covergroup_counts_distinct_bins() {
    let mut sim = simulation(
        "module tb;
            bit value, ok;
            covergroup cg;
                coverpoint value;
            endgroup
            cg g = new;
            initial begin
                value = 0;
                g.sample();
                g.sample();
                ok = g.get_inst_coverage() == 50.0;
                value = 1;
                g.sample();
                ok = ok && g.get_inst_coverage() == 100.0;
            end
        endmodule",
    );
    sim.run_until(0).unwrap();
    assert_eq!(sim.get(sim.signal("ok")), 1u8.into());
}

#[test]
fn direct_function_reports_use_the_calling_instances_sites() {
    let mut sim = simulation(
        r#"`timescale 1ns/1ns
        module Child;
            int result;
            function automatic int checked(input int value);
                if (value == 0) $fatal(1, "zero");
                $display("input=%0d", value);
                return value + 1;
            endfunction
            initial begin
                #1 result = checked(7);
                #1 result = checked(0);
            end
        endmodule
        module tb;
            Child child();
            initial $display("start");
        endmodule"#,
    );
    sim.run_until(1).unwrap();
    let reports = sim.drain_runtime_events();
    assert!(
        matches!(reports.as_slice(), [
            crate::RuntimeEvent::Display { message: start },
            crate::RuntimeEvent::Display { message: argument },
        ] if start == b"start" && argument == b"input=7"),
        "{reports:?}",
    );
    let error = sim.run_until(2).unwrap_err();
    assert!(
        matches!(error, crate::RuntimeErrorCode::Fatal { .. }),
        "{error:?}"
    );
    assert_eq!(
        sim.get(sim.child_signal(&[("child", 0)], "result")),
        8u8.into()
    );
}

#[test]
fn direct_virtual_interface_selects_a_member_before_checking_null() {
    let mut sim = simulation(
        r#"`timescale 1ns/1ns
        interface Bus;
            int payload;
        endinterface
        module Reader;
            Bus first();
            Bus second();
            virtual Bus selected;
            int seen;
            initial begin
                selected = first;
                selected.payload = 4;
                selected = second;
                selected.payload = 7;
                #1 seen = selected.payload;
                selected = first;
                #1 seen = selected.payload;
                selected = null;
                #1 seen = selected.payload;
            end
        endmodule
        module tb;
            Reader reader();
            initial $display("start");
        endmodule"#,
    );
    let seen = sim.child_signal(&[("reader", 0)], "seen");
    sim.run_until(1).unwrap();
    assert_eq!(sim.get(seen), 7u8.into());
    sim.run_until(2).unwrap();
    assert_eq!(sim.get(seen), 4u8.into());
    let err = sim.run_until(3).unwrap_err();
    assert!(
        matches!(err, crate::RuntimeErrorCode::Fatal { ref message, .. }
        if message.contains("null virtual interface accessed")),
        "{err:?}"
    );
    assert_eq!(sim.get(seen), 4u8.into());
}

#[test]
fn direct_static_function_keeps_storage_across_named_calls() {
    let mut sim = simulation(
        r#"`timescale 1ns/1ns
        module tb;
            int first, second;
            function int accumulate(input int tens, input int ones);
                static int total = 1;
                total += tens * 10 + ones;
                return total;
            endfunction
            initial #1 first = accumulate(.ones(3), .tens(2));
            initial #2 second = accumulate(.tens(4), .ones(5));
        endmodule"#,
    );
    sim.run_until(2).unwrap();
    assert_eq!(sim.get(sim.signal("first")), 24u8.into());
    assert_eq!(sim.get(sim.signal("second")), 69u8.into());
}

#[test]
fn direct_array_methods_bind_each_instances_iterators() {
    let mut sim = simulation(
        r#"`timescale 1ns/1ns
        module Reader;
            int values[4:2] = '{5, 1, 5};
            int q[$], indices[$];
            int weighted, last, distinct;
            initial begin
                weighted = values.sum(v) with (v * v.index);
                q = values.find with (item > 0);
                #1;
                indices = q.find_last_index with (item == 5);
                last = indices[0];
                distinct = q.unique.sum;
            end
        endmodule
        module tb;
            Reader reader();
        endmodule"#,
    );
    sim.run_until(1).unwrap();
    for (name, expected) in [("weighted", 33u8), ("last", 2), ("distinct", 6)] {
        let signal = sim.child_signal(&[("reader", 0)], name);
        assert_eq!(sim.get(signal), expected.into(), "{name}");
    }
}

#[test]
fn direct_array_dimension_checks_only_the_selected_query() {
    let mut sim = simulation(
        r#"`timescale 1ns/1ns
        module tb;
            string rows[2];
            int dim, length;
            initial begin
                dim = 1;
                length = $size(rows, dim);
                #1 dim = 2;
                length = $size(rows, dim);
            end
        endmodule"#,
    );
    let length = sim.signal("length");
    sim.run_until(0).unwrap();
    assert_eq!(sim.get(length), 2u8.into());
    let err = sim.run_until(1).unwrap_err();
    assert!(
        matches!(err, crate::RuntimeErrorCode::Runtime { ref message, .. }
        if message.contains("inner variable-sized dimension")),
        "{err:?}"
    );
    assert_eq!(sim.get(length), 2u8.into());
}

#[test]
fn direct_scan_captures_indices_and_preserves_unmatched_aliases() {
    let mut sim = simulation(
        r#"`timescale 1ns/1ns
        module tb;
            int words[2], count, calls, result;
            function automatic int pick();
                calls++;
                return 1;
            endfunction
            initial begin
                words[1] = 8;
                count = $sscanf("42bad", "%d%d", words[pick()], words[1]);
                #1 result = words[1];
            end
        endmodule"#,
    );
    sim.run_until(1).unwrap();
    for (name, expected) in [("result", 42u8), ("count", 1), ("calls", 1)] {
        assert_eq!(sim.get(sim.signal(name)), expected.into(), "{name}");
    }
}

#[test]
fn direct_static_task_shares_formals_across_suspended_calls() {
    let mut sim = simulation(
        "`timescale 1ns/1ns
        module tb;
            int a, b;
            task pulse(input int ticks, input int value, output int result);
                #ticks;
                result = value;
            endtask
            initial pulse(.result(a), .value(10), .ticks(5));
            initial begin #1; pulse(2, 20, b); end
        endmodule",
    );
    sim.run_until(3).unwrap();
    assert_eq!(sim.get(sim.signal("a")), 0u8.into());
    assert_eq!(sim.get(sim.signal("b")), 20u8.into());
    sim.run_until(5).unwrap();
    assert_eq!(sim.get(sim.signal("a")), 20u8.into());
}

#[test]
fn direct_ref_ports_share_the_owners_clock_and_storage() {
    let mut sim = simulation(
        "`timescale 1ns/1ns
        module Leaf(const ref bit clk, ref int n);
            always_ff @(posedge clk) n <= n + 1;
        endmodule
        module Mid(const ref bit clk, ref int n);
            Leaf child(clk, n);
        endmodule
        module tb;
            bit clk;
            int count = 7;
            Mid child(clk, count);
            initial begin #2; clk = 1; end
        endmodule",
    );
    sim.run_until(1).unwrap();
    assert_eq!(sim.get(sim.signal("count")), 7u8.into());
    sim.run_until(2).unwrap();
    assert_eq!(sim.get(sim.signal("count")), 8u8.into());
}

#[test]
fn direct_port_patterns_keep_real_payloads_and_use_child_defaults() {
    let mut sim = simulation(
        "`timescale 1ns/1ns
        typedef struct { real f; int n; } item_t;
        module Cell #(parameter int V = 1)
            (input item_t item, input int delta = V, output wire [3:0] y);
            assign y = item.f == -0.125 ? item.n + delta : 0;
        endmodule
        module tb;
            wire [7:0] result;
            Cell #(.V(3)) a(.item('{f:-0.125,n:4}), .y(result[3:0]));
            Cell #(.V(6)) b(.item('{f:-0.125,n:5}), .delta(), .y(result[7:4]));
        endmodule",
    );
    sim.run_until(0).unwrap();
    // `a` omits `delta` and takes child default V=3 (4+3=7); `b` explicitly
    // leaves `.delta()` unconnected (0 for `int`, 5+0=5) per IEEE 1800-2023 23.2.2.4.
    assert_eq!(sim.get(sim.signal("result")), 0x57u8.into());
}

#[test]
fn direct_runtime_initializer_reads_before_a_later_literal_store() {
    let mut sim = simulation(
        "module tb;
            int n = 2, result;
            initial n = 9;
            initial begin
                static int before_update = n * 3;
                result = before_update;
            end
        endmodule",
    );
    sim.run_until(0).unwrap();
    assert_eq!(sim.get(sim.signal("result")), 6u8.into());
    assert_eq!(sim.get(sim.signal("n")), 9u8.into());
}

#[test]
fn direct_short_circuit_issues_only_required_requests() {
    let mut sim = simulation(
        "module tb;
            semaphore keys;
            bit gate, left, right, first, last;
            logic unknown, result;
            initial begin
                keys = new(2);
                left = gate && keys.try_get();
                right = !gate || keys.try_get();
                first = keys.try_get();
                result = unknown && keys.try_get();
                last = keys.try_get();
            end
        endmodule",
    );
    sim.run_until(0).unwrap();
    for (name, expected) in [("left", 0u8), ("right", 1), ("first", 1), ("last", 0)] {
        assert_eq!(sim.get(sim.signal(name)), expected.into(), "{name}");
    }
}

#[test]
fn direct_display_captures_values_before_nested_requests() {
    let mut sim = simulation(
        r#"module tb;
            int value;
            initial begin
                value = 9;
                $display("%0d %0d %0d", value, $sscanf("4", "%d", value), value);
            end
        endmodule"#,
    );
    sim.run_until(0).unwrap();
    assert_eq!(
        sim.drain_runtime_events(),
        vec![crate::RuntimeEvent::Display {
            message: b"9 1 4".to_vec()
        }]
    );
}

#[test]
fn direct_mailbox_captures_index_once_and_skips_failed_copy_out() {
    let mut sim = simulation(
        "`timescale 1ns/1ns
        module tb;
            mailbox #(int) m;
            int words[2], calls, result, status;
            function automatic int pick();
                calls++;
                return 1;
            endfunction
            initial begin
                m = new;
                fork
                    m.get(words[pick()]);
                    begin #2 m.put(42); end
                join
                status = m.try_get(words[1]);
                result = words[1];
            end
        endmodule",
    );
    sim.run_until(1).unwrap();
    assert_eq!(sim.get(sim.signal("calls")), 1u8.into());
    let checkpoint = sim.checkpoint().unwrap();
    for _ in 0..2 {
        sim.run_until(2).unwrap();
        for (name, expected) in [("result", 42u8), ("calls", 1), ("status", 0)] {
            assert_eq!(sim.get(sim.signal(name)), expected.into(), "{name}");
        }
        sim.restore(&checkpoint).unwrap();
    }
}

#[test]
fn direct_monitor_and_strobe_read_final_values_across_restore() {
    let mut sim = simulation(
        r#"`timescale 1ns/1ns
        module tb;
            int value;
            initial begin
                $monitor("m%0d", value);
                #1 $strobe("s%0d", value);
                value = 1;
                #1;
            end
        endmodule"#,
    );
    let display = |text: &str| crate::RuntimeEvent::Display {
        message: text.as_bytes().to_vec(),
    };
    sim.run_until(0).unwrap();
    assert_eq!(sim.drain_runtime_events(), vec![display("m0")]);
    let checkpoint = sim.checkpoint().unwrap();
    for _ in 0..2 {
        sim.run_until(2).unwrap();
        assert_eq!(
            sim.drain_runtime_events(),
            vec![display("s1"), display("m1")]
        );
        sim.restore(&checkpoint).unwrap();
    }
}

#[test]
fn direct_imported_format_calls_keep_their_interface_instance() {
    let mut sim = simulation(
        r#"interface Bus;
            function automatic string path();
                return $sformatf("%m");
            endfunction
            modport reader(import path);
        endinterface
        module Reader(Bus.reader port, output string name);
            initial name = port.path();
        endmodule
        module tb;
            Bus a(), b();
            string first, second;
            Reader left(a, first);
            Reader right(b, second);
            bit ok;
            initial begin
                #1 ok = first == "tb.a.path" && second == "tb.b.path";
            end
        endmodule"#,
    );
    sim.run_until(1000).unwrap();
    assert_eq!(sim.get(sim.signal("ok")), 1u8.into());
}

#[test]
fn direct_file_request_failure_preserves_the_destination() {
    let mut sim = simulation(
        r#"module tb;
            string line;
            bit ok;
            initial begin
                line = "unchanged";
                if ($fgets(line, 32'h8000ffff) == 0)
                    ok = line == "unchanged";
            end
        endmodule"#,
    );
    sim.run_until(0).unwrap();
    assert_eq!(sim.get(sim.signal("ok")), 1u8.into());
}

#[test]
fn direct_format_uses_the_chosen_branch_and_self_determined_time_width() {
    let mut sim = simulation(
        r#"`timescale 1ns/1ps
        module tb;
            int calls;
            logic [7:0] value;
            string message;
            function automatic string render(input int tag);
                calls++;
                return $sformatf("%0d %0t", tag, value + 8'd1);
            endfunction
            initial begin
                value = 8'hff;
                message = value == 0 ? render(1) : render(2);
                $display("%s", message);
            end
        endmodule"#,
    );
    sim.run_until(0).unwrap();
    assert_eq!(sim.get(sim.signal("calls")), 1u8.into());
    assert_eq!(
        sim.drain_runtime_events(),
        vec![crate::RuntimeEvent::Display {
            message: b"2 0".to_vec()
        }]
    );
}

#[test]
fn direct_associative_keys_keep_sign_order_and_high_bits_across_waits() {
    let mut sim = simulation(
        r#"`timescale 1ns/1ns
        module tb;
            typedef bit signed [72:0] key_t;
            int values[key_t], any_key[*];
            key_t cursor;
            logic [72:0] invalid;
            bit ok;
            initial begin
                values[-(73'sd1 <<< 69)] = 42;
                values[-1] = 43;
                values[0] = 44;
                any_key[73'h10000000000000005] = 1;
                any_key[5] = 2;
                invalid = {1'bx, 72'd5};
                any_key[invalid] = 3;
                #1;
                ok = values.first(cursor) && cursor == -(73'sd1 <<< 69)
                    && values[cursor] == 42;
                ok &= values.next(cursor) && cursor == -1;
                ok &= any_key.num() == 2 && any_key[65'h10000000000000005] == 1
                    && any_key[3'd5] == 2 && !any_key.exists(invalid);
            end
        endmodule"#,
    );
    sim.run_until(1).unwrap();
    assert_eq!(sim.get(sim.signal("ok")), 1u8.into());
}

#[test]
fn direct_countbits_evaluates_each_control_once_and_counts_unique_states() {
    let mut sim = simulation(
        r#"module tb;
            int calls, count;
            function automatic logic [1:0] control(input logic x);
                calls++;
                return {1'b1, x};
            endfunction
            initial begin
                count = $countbits(8'b11xx_00zz, control(1'bx), control(1'bz), control(1'bx));
            end
        endmodule"#,
    );
    sim.run_until(0).unwrap();
    assert_eq!(sim.get(sim.signal("calls")), 3u8.into());
    assert_eq!(sim.get(sim.signal("count")), 4u8.into());
}

#[test]
fn direct_wildcard_cases_capture_the_selector_once() {
    let mut sim = simulation(
        r#"module tb;
            int calls, result;
            function automatic logic [3:0] sample();
                calls++;
                return 4'b10x1;
            endfunction
            initial begin
                casez (sample())
                    4'b00??: result = 1;
                    4'b10??: result = 2;
                    default: result = 3;
                endcase
                casex (sample())
                    4'b11?1: result += 10;
                    4'b1001: result += 20;
                    4'b1011: result += 30;
                    default: result += 40;
                endcase
            end
        endmodule"#,
    );
    sim.run_until(0).unwrap();
    assert_eq!(sim.get(sim.signal("calls")), 2u8.into());
    assert_eq!(sim.get(sim.signal("result")), 22u8.into());
}

#[test]
fn direct_select_evaluates_an_effectful_actual_once_per_activation() {
    let mut sim = simulation(
        r#"`timescale 1ns/1ns
        module tb;
            bit en;
            logic [3:0] bits, calls;
            function automatic logic [1:0] tick(input logic [3:0] prior,
                                                output logic [3:0] after);
                after = prior + 1;
                return 1;
            endfunction
            function automatic logic [1:0] twice(input logic [1:0] x);
                return x + x;
            endfunction
            always_comb begin
                calls = 0;
                bits = 0;
                bits[en ? twice(tick(calls, calls)) : 0] = 1;
            end
            initial begin
                #1 en = 1;
                #1 en = 0;
            end
        endmodule"#,
    );
    for (time, count, bits) in [(0, 0u8, 1u8), (1, 1, 4), (2, 0, 1)] {
        sim.run_until(time).unwrap();
        assert_eq!(sim.get(sim.signal("calls")), count.into());
        assert_eq!(sim.get(sim.signal("bits")), bits.into());
    }
}

#[test]
fn direct_nested_queue_captures_the_key_before_mutating_arguments() {
    let mut sim = simulation(
        r#"module tb;
            int rows[int][$];
            int calls;
            bit ok;
            function automatic int key();
                calls++;
                return 2;
            endfunction
            initial begin
                rows[2] = {3, 7};
                rows[key()].push_back(rows[2].pop_front());
                ok = calls == 1 && rows[2].size() == 2 &&
                     rows[2][0] == 7 && rows[2][1] == 3;
            end
        endmodule"#,
    );
    sim.run_until(0).unwrap();
    assert_eq!(sim.get(sim.signal("ok")), 1u8.into());
}

#[test]
fn direct_missing_fixed_rows_keep_shape_and_copy_by_value() {
    let mut sim = simulation(
        r#"module tb;
            typedef bit [7:0] row_t[2];
            typedef row_t grid_t[3];
            grid_t grids[int];
            bit ok;
            initial begin
                grids[4][1][0] = 9;
                grids[5] = grids[4];
                grids[4][1][0] = 8;
                ok = grids[5][1][0] == 9 && grids[4][1][0] == 8 &&
                    grids[5][0][1] == 0 && grids[6][2][1] == 0 &&
                    !grids.exists(6);
            end
        endmodule"#,
    );
    sim.run_until(0).unwrap();
    assert_eq!(sim.get(sim.signal("ok")), 1u8.into());
}

#[test]
fn direct_stream_round_trips_wide_four_state_values_and_strings() {
    let mut sim = simulation(
        r#"module tb;
            logic [7:0] bytes_q[$];
            logic [95:0] data, restored;
            string s;
            byte chars[];
            bit ok;
            initial begin
                data = 96'h01xz456789abcdef0123zzxx;
                bytes_q = {<<8{data}};
                restored = {<<8{bytes_q}};
                chars = {>>{"abcdef"}};
                s = {>>{chars}};
                ok = bytes_q.size() == 12 && (restored === data) && s == "abcdef";
            end
        endmodule"#,
    );
    sim.run_until(0).unwrap();
    assert_eq!(sim.get(sim.signal("ok")), 1u8.into());
}

#[test]
fn direct_scope_solver_writes_only_successful_solutions() {
    let mut sim = simulation(
        r#"module tb;
            bit [7:0] a, b;
            bit ok;
            initial begin
                ok = std::randomize(a, b) with { a == 9; b == a + 1; };
                ok &= !std::randomize(a) with { a > 20; a < 10; };
                ok &= a == 9 && b == 10;
            end
        endmodule"#,
    );
    sim.run_until(0).unwrap();
    assert_eq!(sim.get(sim.signal("ok")), 1u8.into());
}

#[test]
fn direct_struct_member_aliases_survive_a_wait_and_preserve_string_handles() {
    let mut sim = simulation(
        r#"`timescale 1ns/1ns
        module tb;
            typedef struct { int count; string text; } row_t;
            class Boxed;
                row_t row;
                function bit matches_row(row_t value);
                    return row.text == value.text && row.count == value.count;
                endfunction
            endclass
            task automatic update(ref row_t row);
                #2 row.count++;
                row.text = {row.text, "!"};
            endtask
            row_t shared;
            Boxed holder;
            bit ok;
            initial begin
                shared = '{1, "one"};
                holder = new;
                holder.row = shared;
                ok = holder.matches_row(shared);
                fork
                    update(shared);
                    #1 shared.count = 9;
                join
                ok &= shared.count == 10 && shared.text == "one!" &&
                      holder.row.count == 1 && holder.row.text == "one";
            end
        endmodule"#,
    );
    sim.run_until(4).unwrap();
    assert_eq!(sim.get(sim.signal("ok")), 1u8.into());
}

#[test]
fn direct_recursive_default_is_evaluated_only_on_omission() {
    let mut sim = simulation(
        r#"`timescale 1ns/1ns
        module tb;
            int r;
            function int f(int a = g());
                return a + 1;
            endfunction
            function int g(int b = f());
                return b + 2;
            endfunction
            initial begin
                r = f(8);
                #2 r = f();
            end
        endmodule"#,
    );
    sim.run_until(1).unwrap();
    assert_eq!(sim.get(sim.signal("r")), 9u8.into());
    let error = sim.run_until(3).unwrap_err();
    assert!(error.to_string().contains("call depth exceeds"), "{error}");
}

#[test]
fn direct_property_references_bind_the_owner_and_share_later_writes() {
    let mut sim = simulation(
        r#"module tb;
            class Item;
                int count;
            endclass
            Item current, saved;
            function automatic void edit(ref int a, ref int b);
                current = new;
                a = 11;
                b = b + 1;
            endfunction
            bit ok;
            initial begin
                current = new;
                saved = current;
                edit(current.count, current.count);
                ok = saved.count == 12 && current.count == 0;
            end
        endmodule"#,
    );
    sim.run_until(0).unwrap();
    assert_eq!(sim.get(sim.signal("ok")), 1u8.into());
}

#[test]
fn direct_finish_releases_task_cells_only_after_the_last_resume() {
    let source = "`timescale 1ns/1ns
        module tb(output int seen);
            class Sample;
                int value = 7;
            endclass
            task automatic read_sample();
                Sample sample = new;
                #10 seen = sample.value;
            endtask
            initial read_sample();
        endmodule";
    let mut waiting = simulation(source);
    waiting.run_until(1).unwrap();
    assert!(matches!(
        waiting.save_state(),
        Err(crate::StateError::Objects(_))
    ));
    waiting.finish().unwrap();
    let file = waiting.save_state().unwrap();
    let mut restored = simulation(source);
    restored.load_state(&file).unwrap();
    assert!(restored.is_finished());
    assert_eq!(restored.get(restored.signal("seen")), 0u8.into());

    // A module variable outlives the task. Finishing must not erase it.
    let mut shared = simulation(&source.replace(
        "task automatic read_sample();\n                Sample sample = new;",
        "Sample sample = new; task automatic read_sample();",
    ));
    shared.run_until(1).unwrap();
    shared.finish().unwrap();
    assert!(matches!(
        shared.save_state(),
        Err(crate::StateError::Objects(_))
    ));
}

#[test]
fn direct_checkpoint_restores_clock_local_sampled_history() {
    let mut sim = simulation(
        "`timescale 1ns/1ns
        module tb(output bit [7:0] previous, gated);
            bit clk, enable;
            bit [7:0] data;
            always #1 clk = ~clk;
            always_ff @(posedge clk) begin
                previous <= $past(data);
                gated <= $past(data, 2, enable);
            end
            initial begin
                data = 5; enable = 1;
                #2 data = 7; enable = 0;
                #2 data = 9; enable = 1;
                #2 data = 11;
            end
        endmodule",
    );
    sim.run_until(3).unwrap();
    let checkpoint = sim.checkpoint().unwrap();
    for _ in 0..2 {
        sim.run_until(7).unwrap();
        assert_eq!(sim.get(sim.signal("previous")), 9u8.into());
        assert_eq!(sim.get(sim.signal("gated")), 5u8.into());
        sim.restore(&checkpoint).unwrap();
    }
}

#[test]
fn direct_guarded_positions_preserve_bounds_direction_and_unknowns() {
    let mut sim = simulation(
        "`timescale 1ns/1ns
        module tb;
            logic [15:0] source [0:3];
            logic [7:0] dest [3:0];
            integer i;
            logic [31:0] result;
            logic [3:0] known;
            initial begin
                source[0] = 16'h1256;
                source[1] = 16'hx1aa;
                source[2] = 16'h7zbb;
                source[3] = 16'h34xx;
                for (i = 0; i <= 3; i = i + 1) begin
                    dest[i][7:0] = (^source[i][15:8] === 1'bx) ? 8'hff : source[i][15:8];
                    known[i] = (^source[i][15:8] !== 1'bx);
                end
                i = -1; dest[i] = 0;
                i = 4; dest[i] = 0;
                i = 'x; dest[i] = 0;
                i = 'z; dest[i] = 0;
                result = {dest[0], dest[1], dest[2], dest[3]};
            end
        endmodule",
    );
    sim.run_until(1).unwrap();
    assert_eq!(sim.get(sim.signal("result")), 0x12ffff34u32.into());
    assert_eq!(sim.get(sim.signal("known")), 9u8.into());
}

#[test]
fn direct_strided_wait_tracks_both_planes_across_restore() {
    let mut sim = simulation(
        "`timescale 1ns/1ns
        module tb;
            logic [2:0] words [0:16];
            bit [7:0] hits;
            always @(words) hits = hits + 1;
            initial begin
                #1; words[0] = 3'b111;
                #1; words[0] = 3'b1x1;
                #1; words[0] = 3'b1z1;
                #1; words[0] = 3'b1z1;
                #1; words[16] = 3'b000;
            end
        endmodule",
    );
    sim.run_until(1).unwrap();
    let saved = sim.checkpoint().unwrap();
    for _ in 0..2 {
        for (time, hits) in [(2, 2u8), (3, 3), (4, 3), (5, 4)] {
            sim.run_until(time).unwrap();
            assert_eq!(sim.get(sim.signal("hits")), hits.into(), "at {time}");
        }
        sim.restore(&saved).unwrap();
    }
}

#[test]
fn direct_unaligned_wire_copy_keeps_both_planes_and_clears_unknowns_for_bit() {
    let mut sim = simulation(
        "`timescale 1ns/1ns
        module tb;
            logic [95:0] bus;
            wire [36:0] lane;
            wire [36:0] copied;
            bit [36:0] known;
            assign lane = bus[95:59];
            assign copied = lane;
            assign known = lane;
            initial begin
                bus = '1;
                #1; bus[70] = 1'bx; bus[63] = 1'bz;
                #1; bus[95:59] = '0;
            end
        endmodule",
    );
    for time in 0..=2 {
        sim.run_until(time).unwrap();
        let (data, mask) = sim.get_four_state(sim.signal("bus"));
        let expected = (data >> 59usize, mask >> 59usize);
        assert_eq!(sim.get_four_state(sim.signal("lane")), expected);
        assert_eq!(sim.get_four_state(sim.signal("copied")), expected);
        let known = &expected.0 ^ (&expected.0 & &expected.1);
        assert_eq!(sim.get(sim.signal("known")), known);
    }
}

#[test]
fn direct_cached_selections_follow_mask_only_changes_and_restored_memory() {
    let wires = (0..80)
        .map(|n| format!("wire w{n}; assign w{n} = bus[{n}];\n"))
        .collect::<String>();
    let mut sim = simulation(&format!(
        "`timescale 1ns/1ns
        module tb;
            logic [127:0] bus;
            logic [31:0] mem [0:2047];
            logic [11:0] addr;
            wire [31:0] value;
            wire [63:0] lane;
            wire [63:0] copy;
            wire nested;
            assign value = mem[addr];
            assign lane = bus[122:59];
            assign copy = lane;
            assign nested = bus[59] ^ bus[122];
            {wires}
            initial begin
                bus = '0; addr = 17; mem[17] = 1; mem[18] = 2;
                #1; bus[58] = 1; mem[18] = 3;
                #1; bus[59] = 1'bz; mem[17][0] = 1'bx;
                #1; bus[59] = 1'bx; mem[17][0] = 1'bz;
                #1; bus[59] = 1; bus[122] = 1; addr = 18;
                #1; bus[122] = 0; addr = 'x;
                #1; bus[59] = 0; addr = 2048;
                #1; addr = 17; mem[17] = 5;
            end
        endmodule"
    ));
    sim.run_until(1).unwrap();
    let saved = sim.checkpoint().unwrap();
    for _ in 0..2 {
        for (t, (payload, mask)) in [
            (1u32, 0u32),
            (1, 1),
            (0, 1),
            (3, 0),
            (u32::MAX, u32::MAX),
            (u32::MAX, u32::MAX),
            (5, 0),
        ]
        .into_iter()
        .enumerate()
        {
            sim.run_until((t + 1) as u64).unwrap();
            let (data, unknown) = sim.get_four_state(sim.signal("bus"));
            let lane = |bits: BigUint| (bits >> 59usize) & BigUint::from(u64::MAX);
            assert_eq!(
                sim.get_four_state(sim.signal("copy")),
                (lane(data.clone()), lane(unknown.clone()))
            );
            assert_eq!(
                sim.get_four_state(sim.signal("w59")),
                (
                    u8::from(data.bit(59)).into(),
                    u8::from(unknown.bit(59)).into()
                )
            );
            assert_eq!(
                sim.get_four_state(sim.signal("value")),
                (payload.into(), mask.into()),
                "step {t}"
            );
            let x = u8::from(matches!(t, 1 | 2));
            assert_eq!(
                sim.get_four_state(sim.signal("nested")),
                ((x | u8::from(t == 4)).into(), x.into())
            );
        }
        sim.restore(&saved).unwrap();
    }
}

#[test]
fn direct_scalar_conditional_preserves_z_and_dynamic_selections() {
    let mut sim = simulation(
        r#"`timescale 1ns/1ns
        module tb;
            logic [95:0] bus;
            logic [7:0] index;
            logic sel;
            wire [7:0] p = bus[index+:8];
            wire [7:0] q = sel ? p : {p[7:4], 4'b0011};
            wire signed [63:0] extended = $signed(p);
            initial begin
                bus = {24'b0, 8'bz1x0_0110, 64'b0};
                index = 64; sel = 1;
                #2 sel = 1'bx;
                #2 index = 92; sel = 1;
                #2 index = 'x;
            end
        endmodule"#,
    );
    let q = sim.signal("q");
    sim.run_until(1).unwrap();
    assert_eq!(sim.get_four_state(q), (0x66u8.into(), 0xa0u8.into()));
    assert_eq!(
        sim.get_four_state(sim.signal("extended")),
        (0x66u8.into(), (u64::MAX - 0x5f).into())
    );
    sim.run_until(3).unwrap();
    assert_eq!(sim.get_four_state(q), (0xe7u8.into(), 0xa5u8.into()));
    sim.run_until(5).unwrap();
    assert_eq!(sim.get_four_state(q), (0xf0u8.into(), 0xf0u8.into()));
    sim.run_until(7).unwrap();
    assert_eq!(sim.get_four_state(q), (0xffu8.into(), 0xffu8.into()));
}
