//! Clocking blocks (IEEE 1800-2023 clause 14): clocking block events, input
//! sampling and synchronous drives.
use super::*;

fn simulation(source: &str) -> celox::SimulatorBuilder<'_, celox::Simulation> {
    celox::Simulation::from_sv_sources(vec![(source, Path::new("clocking.sv"))], "Top")
}

#[test]
fn nested_clocking_output_does_not_declare_a_flattened_virtual_member() {
    let source = r#"
        interface Channel;
            bit data;
        endinterface
        interface Bus(input bit clk);
            Channel ch();
            clocking cb @(posedge clk);
                output tx = ch.data;
            endclocking
        endinterface
        module Top;
            bit clk;
            Bus b(clk);
            virtual Bus v;
            initial begin
                v = b;
                v.ch$data = 1;
            end
        endmodule
    "#;
    let Err(error) = simulation(source).build_interpreter() else {
        panic!("the internal name of a nested clocking target is not a declared member");
    };
    let error = error.to_string();
    assert!(error.contains("member `ch$data`"), "{error}");
}

#[test]
fn virtual_clockvars_check_directions_and_block_event_uses() {
    for (statement, issue) in [
        ("v.cb.d <= 1;", "no output clockvar"),
        (
            "b.cb.words[i].data = 1;",
            "other than by a synchronous drive",
        ),
        (
            "v.cb.words[i].data[0] <= 1;",
            "other than by a synchronous drive",
        ),
        (
            "v.cb.packet_in.data = 1;",
            "other than by a synchronous drive",
        ),
        (
            "v.cb.packet_in.data[1] <= 1;",
            "other than by a synchronous drive",
        ),
        (
            "v.cb.text.putc(0, 65);",
            "other than by a synchronous drive",
        ),
        ("$display(v.cb.reply.len());", "no input clockvar"),
        ("$display(v.cb.packet_out.data);", "no input clockvar"),
        ("v.cb.q = 1;", "other than by a synchronous drive"),
        ("v.cb.q <= #1 1;", "intra-assignment delay"),
        ("$display(v.cb.q);", "no input clockvar"),
        ("->v.cb;", "it can only be waited for"),
    ] {
        let source = format!(
            "interface bus(input bit clk);
                bit d, q;
                typedef struct packed {{ bit [1:0] data; }} packet_t;
                packet_t packet_in, packet_out;
                string text, reply;
                packet_t [1:0] words;
                clocking cb @(posedge clk);
                    input #0 text;
                    input d, packet_in, words;
                    output q, packet_out, reply;
                endclocking
            endinterface
            module Top;
                bit clk;
                bus b(clk);
                virtual bus v = b;
                int i;
                initial {statement}
            endmodule"
        );
        let Err(error) = simulation(&source).build_interpreter() else {
            panic!("accepted {statement}");
        };
        let error = error.to_string().replace('│', " ");
        let error = error.split_whitespace().collect::<Vec<_>>().join(" ");
        assert!(error.contains(issue), "{statement}: {error}");
    }
}

#[test]
fn history_needs_a_unique_named_event() {
    for (control, statement) in [
        ("cb", "#1;"),
        ("cb", "@other;"),
        ("tick", "wait_for_other();"),
        ("tick", "if (tick.triggered) q = 1;"),
        ("tick", "tick = other;"),
        ("tick or other", ""),
        ("clk ? tick : other", ""),
    ] {
        let source = format!(
            "module Top;
                bit clk, data, q;
                event tick, other;
                task automatic wait_for_other; @other; endtask
                clocking cb @(posedge clk); input data; endclocking
                always @({control}) begin
                    {statement}
                    q = $past(data);
                end
            endmodule"
        );
        let Err(error) = simulation(&source).build_interpreter() else {
            panic!("inferred a clock from @({control}) {statement}");
        };
        assert!(error.to_string().contains("$past"), "{error}");
    }
}

#[test]
fn sampled_clockvars_require_one_step_input_skew() {
    for skew in ["#0", "#1", "negedge"] {
        for block in ["b.cb", "v.cb"] {
            let source = format!(
                "interface Bus(input bit clk);
                    bit data;
                    clocking cb @(posedge clk);
                        input {skew} data;
                    endclocking
                    modport reader(clocking cb);
                endinterface
                module Top;
                    bit clk, q;
                    Bus b(clk);
                    virtual Bus.reader v = b;
                    initial begin
                        @({block});
                        q = $sampled({block}.data);
                    end
                endmodule"
            );
            let Err(error) = simulation(&source).build_interpreter() else {
                panic!("accepted sampling {block}.data with {skew}");
            };
            assert!(error.to_string().contains("#1step"), "{skew}: {error}");
        }
    }
}

#[test]
fn invalid_dynamic_cycle_counts_stop_the_process() {
    for count in ["-1", "32'hx", "32'hz"] {
        let source = format!(
            "module Top;
                bit clk;
                integer n;
                always #5 clk = ~clk;
                default clocking cb @(posedge clk); endclocking
                initial begin
                    #1 n = {count};
                    ##n $display(\"continued\");
                end
            endmodule"
        );
        let mut sim = simulation(&source)
            .four_state(true)
            .build_interpreter()
            .unwrap();
        let _ = sim.run_until(100_000);
        let events = sim.drain_runtime_events();
        assert!(events.iter().any(|event| matches!(event,
            celox::RuntimeEvent::Report(report)
                if report.severity == celox::Severity::Fatal
                && String::from_utf8_lossy(&report.message).contains("non-negative integer count")
        )), "{count}: {events:?}");
        assert!(
            !events
                .iter()
                .any(|event| matches!(event, celox::RuntimeEvent::Display { .. })),
            "{count}: {events:?}"
        );
    }
}

sv_backends! {
    fn future_and_ordinary_sampled_calls_use_their_own_ticks(sim) {
        @setup {
            let source = r#"`timescale 1ns/1ns
module Top(output int ones, edges, histories);
    bit clk, valid;
    logic [3:0] data;
    global clocking @(posedge clk); endclocking
    assert property (@(posedge clk) ($countones(data)==2) && $future_gclk(valid)) ones++; else;
    assert property (@(posedge clk) $rose(data) && $future_gclk(valid)) edges++; else;
    assert property (@(posedge clk) ($past(data)==3) && $future_gclk(valid)) histories++; else;
    task automatic tick(input bit [3:0] d, input bit v);
        data=d; valid=v; #1 clk=1; #1 clk=0;
    endtask
    initial begin tick(0,0); tick(3,0); tick(4,1); tick(0,1); end
endmodule"#;
        }
        @build simulation(source).four_state(true);
        sim.run_until(8).unwrap();
        for name in ["ones", "edges", "histories"] {
            assert_eq!(sim.get(sim.signal(name)), BigUint::from(1u8), "{name}");
        }
    }

    fn future_sample_arithmetic_preserves_operand_types(sim) {
        @setup {
            let source = r#"`timescale 1ns/1ns
module Top(output int wrapped, widened, negative);
    bit clk;
    logic [3:0] a = 8, b = 8;
    logic signed [3:0] n = 7, one = 1;
    logic [7:0] sixteen = 16;
    global clocking @(posedge clk); endclocking
    assert property (@(posedge clk) $future_gclk(a+b) != sixteen) wrapped++; else;
    assert property (@(posedge clk) a+b == $future_gclk(sixteen)) widened++; else;
    assert property (@(posedge clk) $future_gclk(n+one) == -8) negative++; else;
    initial repeat (3) begin #1 clk=1; #1 clk=0; end
endmodule
"#;
        }
        @build simulation(source).four_state(true);
        sim.run_until(6).unwrap();
        for name in ["wrapped", "widened", "negative"] {
            let signal = sim.signal(name);
            assert_eq!(sim.get(signal), BigUint::from(2u8), "{name}");
        }
    }

    /// 14.10, 14.13: a process waiting for the clocking block event runs
    /// after the NBA region of the clocking event's slot. An input of
    /// `#1step` skew holds the value of the end of the previous slot, one
    /// of `#0` skew the value in the Observed region.
    fn clocking_block_events_follow_the_nba_region(sim) {
        @setup {
            let source = r#"`timescale 1ns/1ns
module Top(output bit [15:0] raw, output bit [15:0] stepped, output bit [15:0] zero);
    bit clk;
    logic [3:0] d = 0, z = 0;
    always #5 clk = ~clk;
    always @(posedge clk) begin d <= d + 1; z = z + 1; end
    clocking cb @(posedge clk);
        input d;
        input #0 z;
    endclocking
    initial for (int i = 0; i < 4; i++) begin
        @(cb);
        raw[i*4 +: 4] = d;
        stepped[i*4 +: 4] = cb.d;
        zero[i*4 +: 4] = cb.z;
    end
endmodule
"#;
        }
        @build simulation(source).four_state(true);
        sim.run_until(40).unwrap();
        for (name, value) in [("raw", 0x4321u16), ("stepped", 0x3210), ("zero", 0x4321)] {
            let signal = sim.signal(name);
            assert_eq!(sim.get(signal), BigUint::from(value), "{name}");
        }
    }

    /// 14.4, 14.13: an input of a delay skew samples the value its signal
    /// had at the end of the time slot the skew before the clocking event,
    /// the last of the changes in that slot.
    fn delay_skews_sample_the_slot_the_skew_earlier(sim) {
        @setup {
            let source = r#"`timescale 1ns/1ns
module Top(output bit [7:0] early, output bit [7:0] late);
    bit clk;
    logic [3:0] d = 0;
    always #5 clk = ~clk;
    clocking cb @(posedge clk);
        input #2 d;
    endclocking
    initial begin
        #1 d = 1;
        #2 d = 2;
        #1 d = 3;
        #9 d = 4;
        d = 5;
        #1 d = 6;
    end
    initial begin
        @(cb) early = {4'h0, cb.d};
        @(cb) late = {4'h0, cb.d};
    end
endmodule
"#;
        }
        @build simulation(source).four_state(true);
        sim.run_until(20).unwrap();
        // At 5 the value at the end of 3, at 15 the value at the end of 13.
        for (name, value) in [("early", 2u32), ("late", 5)] {
            let signal = sim.signal(name);
            assert_eq!(sim.get(signal), BigUint::from(value), "{name}");
        }
    }

    /// 14.15: an event control on a clockvar waits for a change of the
    /// sampled value, which a `#0` input takes in the Observed region of the
    /// clocking event's slot. A clocking event may be a named event or have
    /// an `iff` guard, evaluated at the edge.
    fn clockvar_events_wake_in_the_clocking_event_slot(sim) {
        @setup {
            let source = r#"`timescale 1ns/1ns
module Top(output bit [23:0] rose_at, output bit [23:0] guarded_at, output bit [23:0] named_at);
    bit clk;
    event tick;
    logic [3:0] d = 0;
    always #5 clk = ~clk;
    always @(negedge clk) -> tick;
    always @(posedge clk) d <= d + 1;
    clocking guarded @(posedge clk iff d != 2);
        input #0 d;
    endclocking
    clocking named @(tick);
        input d;
    endclocking
    initial for (int i = 0; i < 3; i++) begin @(posedge guarded.d[0]); rose_at[i*8 +: 8] = $time; end
    initial for (int i = 0; i < 3; i++) begin @(guarded); guarded_at[i*8 +: 8] = $time; end
    initial for (int i = 0; i < 3; i++) begin @(named.d); named_at[i*8 +: 8] = $time; end
endmodule
"#;
        }
        @build simulation(source).four_state(true);
        sim.run_until(100).unwrap();
        // `guarded` samples 1, 2, 4, 5, 6, 7 at 5, 15, 35, 45, 55, 65.
        for (name, times) in [
            ("rose_at", 0x41_2d_05u32),
            ("guarded_at", 0x23_0f_05),
            ("named_at", 0x1e_14_0a),
        ] {
            let signal = sim.signal(name);
            assert_eq!(sim.get(signal), BigUint::from(times), "{name}");
        }
    }

    /// With only #1step inputs Celox publishes the samples before Observed.
    /// A monitor leaving reset on a sampled input can arm its block wait
    /// for that edge. The block event itself still follows the NBA update.
    fn monitor_sees_first_transfer_on_sampled_reset_release(sim) {
        @setup {
            let source = r#"`timescale 1ns/1ns
interface bus(input bit clk);
    bit reset_n, valid;
    int addr;
    clocking cb @(posedge clk);
        input reset_n, valid, addr;
    endclocking
endinterface
module Top(output int addresses, cycles);
    bit clk;
    int cycle;
    bus b(clk);
    virtual bus vif = b;
    always #5 clk = ~clk;
    always @(posedge clk) cycle <= cycle + 1;
    initial begin
        #10 b.reset_n = 1;
        b.valid = 1;
        b.addr = 3;
        #10 b.addr = 7;
        #10 b.valid = 0;
    end
    initial begin
        @(posedge vif.cb.reset_n);
        forever begin
            @(vif.cb);
            if (vif.cb.valid) begin
                addresses = 10 * addresses + vif.cb.addr;
                cycles = 10 * cycles + cycle;
            end
        end
    end
endmodule
"#;
        }
        @build simulation(source).four_state(true);
        sim.run_until(40).unwrap();
        for (name, value) in [("addresses", 37u32), ("cycles", 23)] {
            let signal = sim.signal(name);
            assert_eq!(sim.get(signal), BigUint::from(value), "{name}");
        }
    }

    /// IEEE 1800-2023 6.24.1, 14.3, 25.9. Bind casts in a package before
    /// the class has a concrete interface instance. Check extension and
    /// the four-state to two-state conversion in each scheduler.
    fn cast_clockvars_in_a_package_class(sim) {
        @setup {
            let source = r#"`timescale 1ns/1ns
interface bus(input bit clk);
    logic [4:0] count, bits_with_x;
    logic signed [4:0] delta;
    clocking mon_cb @(posedge clk);
        input count, delta, bits_with_x;
    endclocking
    modport monitor(clocking mon_cb);
endinterface
package observers;
    class watcher;
        virtual bus.monitor vif;
        task sample(output int raw, extended, resized, negative, converted);
            @(vif.mon_cb);
            raw = int'(vif.mon_cb.count);
            extended = int'(vif.mon_cb.delta);
            resized = 8'(vif.mon_cb.delta);
            negative = signed'(vif.mon_cb.count);
            converted = int'(vif.mon_cb.bits_with_x);
        endtask
    endclass
endpackage
module Top(output int raw, extended, resized, negative, converted);
    import observers::*;
    bit clk;
    bus b(clk);
    watcher w;
    initial begin
        b.count = 5'b10001;
        b.delta = -3;
        b.bits_with_x = 5'b1x0z1;
        #5 clk = 1;
    end
    initial begin
        w = new;
        w.vif = b;
        w.sample(raw, extended, resized, negative, converted);
    end
endmodule
"#;
        }
        @build simulation(source).four_state(true);
        sim.run_until(10).unwrap();
        for (name, value) in [
            ("raw", 17),
            ("extended", -3),
            ("resized", -3),
            ("negative", -15),
            ("converted", 17),
        ] {
            assert_eq!(sim.get(sim.signal(name)), BigUint::from(value as u32), "{name}");
        }
    }

    /// 14.13: a block with a #0 input publishes its samples together in
    /// Observed so a process woken by a change of a `#1step` input reads
    /// the `#0` inputs of the same clocking event.
    fn samples_are_published_together(sim) {
        @setup {
            let source = r#"`timescale 1ns/1ns
module Top(output logic [7:0] seen);
    bit clk;
    logic [3:0] d = 0, z = 0;
    always #5 clk = ~clk;
    always @(posedge clk) begin d <= d + 1; z <= z + 1; end
    clocking cb @(posedge clk);
        input d;
        input #0 z;
    endclocking
    initial for (int i = 0; i < 2; i++) begin @(cb.d); seen[i*4 +: 4] = cb.z; end
endmodule
"#;
        }
        @build simulation(source).four_state(true);
        sim.run_until(20).unwrap();
        let seen = sim.signal("seen");
        assert_eq!(sim.get(seen), BigUint::from(0x21u32));
    }

    /// 24.7: a program ends when its `initial` procedures end; the process
    /// of its clocking block, which never ends, is no part of it.
    fn programs_with_clocking_blocks_end(sim) {
        @setup {
            let source = r#"`timescale 1ns/1ns
module Top(output int done);
    bit clk;
    always #5 clk = ~clk;
    test t(clk, done);
endmodule
program test(input bit clk, output int done);
    clocking cb @(posedge clk);
        input clk;
    endclocking
    // The program ends at its end, after the port takes the value.
    initial begin @(cb); @(cb); done = $time; #1; end
endprogram
"#;
        }
        @build simulation(source).four_state(true);
        sim.run_until(100).unwrap();
        let done = sim.signal("done");
        assert_eq!(sim.get(done), BigUint::from(15u32));
        assert!(sim.is_finished());
    }

    /// 14.4: a skew is a delay in the time unit of the scope, rounded at
    /// its precision, also a fixed-point literal.
    fn fixed_point_skews_are_scaled_to_the_time_unit(sim) {
        @setup {
            let source = r#"`timescale 1ns/100ps
module Top(output logic [3:0] early, output logic [3:0] late);
    bit clk;
    logic [3:0] d = 0;
    always #5 clk = ~clk;
    clocking cb @(posedge clk);
        input #0.5 d;
    endclocking
    initial begin #4.4 d = 1; #0.2 d = 2; end
    initial begin @(cb) early = cb.d; @(cb) late = cb.d; end
endmodule
"#;
        }
        @build simulation(source).four_state(true);
        sim.run_until(200).unwrap();
        for (name, value) in [("early", 1u32), ("late", 2)] {
            let signal = sim.signal(name);
            assert_eq!(sim.get(signal), BigUint::from(value), "{name}");
        }
    }

    /// A real-parameter skew rounds at the declaring scope's precision,
    /// before scaling to the finer global tick (3.14.1, 14.4).
    fn real_skews_round_at_the_clocking_scope_precision(sim) {
        @setup {
            let source = r#"
module Top(output bit [3:0] sampled, before_drive, after_drive);
    timeunit 1ps / 1ps;
    Driver #(.SKEW(0.54)) dut(.*);
endmodule
module Driver #(parameter real SKEW = 1.0)(output bit [3:0] sampled, before_drive, after_drive);
    timeunit 1ns / 100ps;
    bit clk;
    bit [3:0] d, q;
    clocking cb @(posedge clk);
        default input #SKEW output #(SKEW + 0.04);
        input d;
        output q;
    endclocking
    initial #5 clk = 1;
    initial begin #4.5 d = 3; #0.1 d = 7; end
    initial begin @(cb); sampled = cb.d; cb.q <= 9; end
    initial begin #5.5 before_drive = q; #0.2 after_drive = q; end
endmodule
"#;
        }
        @build simulation(source);
        sim.run_until(6000).unwrap();
        for (name, value) in [("sampled", 3u32), ("before_drive", 0), ("after_drive", 9)] {
            assert_eq!(sim.get(sim.signal(name)), BigUint::from(value), "{name}");
        }
    }

    /// 14.16, 9.6: a synchronous drive executed between clocking events is
    /// scheduler work of its own, which neither `disable fork` cancels nor
    /// `wait fork` waits for.
    fn pending_drives_are_no_child_processes(sim) {
        @setup {
            let source = r#"`timescale 1ns/1ns
module Top(output logic [7:0] q, output int waited_at);
    bit clk;
    always #5 clk = ~clk;
    clocking cb @(posedge clk);
        output q;
    endclocking
    initial begin #2 cb.q[3:0] <= 4'h3; disable fork; end
    initial begin #3 cb.q[7:4] <= 4'h5; wait fork; waited_at = $time; end
endmodule
"#;
        }
        @build simulation(source).four_state(true);
        sim.run_until(10).unwrap();
        for (name, value) in [("q", 0x53u32), ("waited_at", 3)] {
            let signal = sim.signal(name);
            assert_eq!(sim.get(signal), BigUint::from(value), "{name}");
        }
    }

    /// 14.16: a synchronous drive updates its signal in the Re-NBA region
    /// of the clocking event's slot plus the output skew; one executed
    /// between clocking events matures at the next one. Of the drives of a
    /// clockvar that mature in one Re-NBA region only the last is driven
    /// (14.16.2): `a` never rises.
    fn synchronous_drives_mature_in_the_re_nba_region(sim) {
        @setup {
            let source = r#"`timescale 1ns/1ns
module Top(output bit [7:0] q5, output bit [7:0] q6, output bit [7:0] r6, output bit [7:0] r7,
           output bit [7:0] s6, output bit [7:0] s7, output bit [7:0] q16, output int rises);
    bit clk, a;
    bit [7:0] q, r, s;
    always #5 clk = ~clk;
    always @(posedge a) rises++;
    clocking cb @(posedge clk);
        output q, a;
        output #1step r;
        output #2 s;
    endclocking
    initial begin
        #3 cb.q <= 7; cb.a <= 1;
        @(cb);
        q5 = q;
        cb.q <= 9; cb.r <= 1; cb.s <= 2; cb.a <= 0;
        #1 q6 = q; r6 = r; s6 = s;
        #1 r7 = r; s7 = s;
        @(cb);
        cb.q[3:0] <= 4'hf;
        #1 q16 = q;
    end
endmodule
"#;
        }
        @build simulation(source).four_state(true);
        sim.run_until(30).unwrap();
        for (name, value) in [
            ("q5", 0u32),
            ("q6", 9),
            ("r6", 0),
            ("r7", 1),
            ("s6", 0),
            ("s7", 0),
            ("q16", 0x0f),
            ("rises", 0),
        ] {
            let signal = sim.signal(name);
            assert_eq!(sim.get(signal), BigUint::from(value), "{name}");
        }
    }

    /// 14.16.2: of the drives of a bit that mature together only the last
    /// one is driven, also when another drive covers more bits: `q[0]`
    /// never rises, `q` changes once, and the other bits of the wider drive
    /// are still driven.
    fn overlapping_drives_drive_the_last_value_of_each_bit(sim) {
        @setup {
            let source = r#"`timescale 1ns/1ns
module Top(output bit [3:0] q6, output int rises, output int waits, output int changes);
    bit clk;
    bit [3:0] q;
    always #5 clk = ~clk;
    // An edge of a vector is an edge of its least significant bit (9.4.2).
    always @(posedge q) rises++;
    initial forever begin @(posedge q); waits++; end
    initial forever begin @(q); changes++; end
    clocking cb @(posedge clk);
        output q;
    endclocking
    initial begin
        #3 cb.q <= 4'b0111; cb.q[1:0] <= 2'b10; cb.q[3] <= 1'b1;
        @(cb);
        #1 q6 = q;
    end
endmodule
"#;
        }
        @build simulation(source).four_state(true);
        sim.run_until(30).unwrap();
        for (name, value) in [("q6", 0b1110u32), ("rises", 0), ("waits", 0), ("changes", 1)] {
            let signal = sim.signal(name);
            assert_eq!(sim.get(signal), BigUint::from(value), "{name}");
        }
    }

    /// 14.16.2: of the drives that mature at one clocking event the last
    /// executed is driven, bit by bit: a drive executed at the event is
    /// later than one executed before it, whichever process runs first at
    /// the event. `r` takes its high bits from the later of two drives
    /// executed before the event and its low bits from the drive at it.
    fn drives_at_the_event_are_later_than_drives_before_it(sim) {
        @setup {
            let source = r#"`timescale 1ns/1ns
module Top(output bit [7:0] q6, output bit [7:0] r6);
    bit clk;
    bit [7:0] q, r;
    always #5 clk = ~clk;
    clocking cb @(posedge clk);
        output q, r;
    endclocking
    initial begin
        #2 cb.r[7:4] <= 4'ha;
        #1 cb.q <= 1; cb.r <= 8'h11;
    end
    initial begin
        @(posedge clk);
        cb.q <= 2;
        cb.r[3:0] <= 4'h5;
        #1 q6 = q; r6 = r;
    end
endmodule
"#;
        }
        @build simulation(source).four_state(true);
        sim.run_until(30).unwrap();
        for (name, value) in [("q6", 2u32), ("r6", 0x15)] {
            let signal = sim.signal(name);
            assert_eq!(sim.get(signal), BigUint::from(value), "{name}");
        }
    }

    /// 14.16.2: drives executed before a clocking event mature at it in
    /// the order they were executed, whatever processes the runtime runs
    /// them in: the drive through `fast` frees its process at 3, which the
    /// second drive of `cb.q` may take over from the first.
    fn drives_before_an_event_mature_in_their_order(sim) {
        @setup {
            let source = r#"`timescale 1ns/1ns
module Top(output bit [7:0] q6, output bit r4);
    bit clk, fclk, r;
    bit [7:0] q;
    always #5 clk = ~clk;
    always #1 fclk = ~fclk;
    clocking cb @(posedge clk);
        output q;
    endclocking
    clocking fast @(posedge fclk);
        output r;
    endclocking
    initial begin
        #2 fast.r <= 1;
        cb.q <= 1;
        #2 r4 = r;
        cb.q <= 2;
        #2 q6 = q;
    end
endmodule
"#;
        }
        @build simulation(source).four_state(true);
        sim.run_until(30).unwrap();
        for (name, value) in [("q6", 2u32), ("r4", 1)] {
            let signal = sim.signal(name);
            assert_eq!(sim.get(signal), BigUint::from(value), "{name}");
        }
    }

    /// 14.16.2: one drive statement executed twice before a clocking event
    /// matures as two drives, the later driven, and the drives after them
    /// mature at the next event (see the `clocking::drives_*` shared cases).
    fn one_drive_statement_executed_twice_before_an_event(sim) {
        @setup {
            let source = r#"`timescale 1ns/1ns
module Top(output bit [7:0] q6, output bit [7:0] q16);
    bit clk;
    bit [7:0] q;
    always #5 clk = ~clk;
    clocking cb @(posedge clk);
        output q;
    endclocking
    initial begin
        for (int i = 1; i <= 2; i++) begin #1; cb.q <= i; end
        #5 cb.q <= 7;
    end
    initial begin #6 q6 = q; #10 q16 = q; end
endmodule
"#;
        }
        @build simulation(source).four_state(true);
        sim.run_until(30).unwrap();
        for (name, value) in [("q6", 2u32), ("q16", 7)] {
            let signal = sim.signal(name);
            assert_eq!(sim.get(signal), BigUint::from(value), "{name}");
        }
    }

    /// 14.13, 25.3: the clocking block of an interface instance inside
    /// another interface belongs to each instance of the outer one: `m1.I`
    /// samples its own `d` (xezim 0.11.4 gives it `m0.I`'s samples, see the
    /// `interfaces::state_of_nested_interface_instances` shared case for
    /// the shape without a clocking block).
    fn clocking_blocks_of_nested_interface_instances(sim) {
        @setup {
            let source = r#"`timescale 1ns/1ns
interface inner(input bit clk, input bit [7:0] d);
    int calls, ticks;
    bit [7:0] seen;
    clocking cb @(posedge clk);
        input d;
    endclocking
    task automatic note();
        calls++;
    endtask
    always @(cb) seen = cb.d;
    always_ff @(posedge clk) ticks <= ticks + 1;
endinterface
interface mid(input bit clk, input bit [7:0] d);
    inner I(.clk(clk), .d(d));
    initial begin #3 I.note(); #10 I.note(); end
endinterface
module Top(output int calls0, output int ticks0, output bit [7:0] seen0,
           output int calls1, output bit [7:0] seen1);
    bit clk;
    bit [7:0] d = 1, e = 10;
    always #5 clk = ~clk;
    mid m0(.clk(clk), .d(d));
    mid m1(.clk(clk), .d(e));
    initial begin #7 d = 2; #10 d = 3; #20 e = 11; end
    initial begin
        #27 calls0 = m0.I.calls; ticks0 = m0.I.ticks; seen0 = m0.I.seen;
        calls1 = m1.I.calls; seen1 = m1.I.seen;
    end
endmodule
"#;
        }
        @build simulation(source).four_state(true);
        sim.run_until(40).unwrap();
        for (name, value) in [("calls0", 2u32), ("ticks0", 3), ("seen0", 3), ("calls1", 2), ("seen1", 10)] {
            let signal = sim.signal(name);
            assert_eq!(sim.get(signal), BigUint::from(value), "{name}");
        }
    }

    /// 14.3, 14.16.1: an inout clockvar reads the value sampled at the
    /// latest clocking event, not the value its drive puts on the signal;
    /// in a program the clocking block works alike (24.3).
    fn inout_clockvars_read_their_samples(sim) {
        @setup {
            let source = r#"`timescale 1ns/1ns
module Top(output bit [23:0] seen);
    bit clk;
    bit [7:0] q, d;
    always #5 clk = ~clk;
    always @(posedge clk) d <= d + 1;
    test t(clk, q, d, seen);
endmodule
program test(input bit clk, output bit [7:0] q, input bit [7:0] d, output bit [23:0] seen);
    clocking cb @(posedge clk);
        inout q;
        input d;
    endclocking
    initial for (int i = 0; i < 3; i++) begin
        @(cb);
        cb.q <= cb.d + 8'd10;
        #1 seen[i*8 +: 8] = cb.q;
        #1;
    end
endprogram
"#;
        }
        @build simulation(source).four_state(true);
        sim.run_until(30).unwrap();
        let seen = sim.signal("seen");
        assert_eq!(sim.get(seen), BigUint::from(0x0b_0a_00u32));
    }

    /// 14.13: what the Observed region samples settles in its time slot,
    /// also for a clocking block of a named event, which no process waits
    /// for through a signal: `q` follows `cb.d` at once.
    fn observed_samples_of_named_event_blocks_settle(sim) {
        @setup {
            let source = r#"`timescale 1ns/1ns
module Top(output bit [7:0] q, output bit [7:0] q3);
    event tick;
    bit [7:0] d;
    clocking cb @(tick);
        input #0 d;
    endclocking
    assign q = cb.d;
    initial begin
        d = 5;
        #1 -> tick;
        #2 q3 = q;
    end
endmodule
"#;
        }
        @build simulation(source).four_state(true);
        sim.run_until(2).unwrap();
        assert_eq!(sim.get(sim.signal("q")), BigUint::from(5u32), "q at 2");
        sim.run_until(10).unwrap();
        assert_eq!(sim.get(sim.signal("q3")), BigUint::from(5u32), "q3");
    }
}

#[test]
fn clocking_modports_only_expose_listed_blocks() {
    for (view, statement, issue) in [
        ("driver", "$display(v.d);", None),
        ("driver", "$display(v.observed);", None),
        ("driver", "$display(v.driven);", None),
        ("driver", "v.driven = 1;", None),
        ("driver", "v.cb.rx <= 1;", Some("no output clockvar")),
        ("driver", "$display(v.cb.tx);", Some("no input clockvar")),
        ("driver", "v.q = 1;", None),
        ("driver", "v.cb.d <= 1;", Some("no output clockvar")),
        ("driver", "$display(v.cb.q);", Some("no input clockvar")),
        (
            "driver",
            "v.cb.q = 1;",
            Some("other than by a synchronous drive"),
        ),
        ("driver", "->v.cb;", Some("it can only be waited for")),
        ("dual", "v.q = 1;", Some("an input of")),
        ("raw", "@(v.cb);", None),
        ("raw", "$display(v.cb.d);", None),
        ("raw", "v.cb.q <= 1;", None),
    ] {
        for (client, access) in [
            (format!("module client(bus.{view} v);"), "does not list"),
            (
                format!("module client(bus p); virtual bus.{view} v = p;"),
                "outside modport",
            ),
        ] {
            let source = format!(
                "interface bus(input bit clk);
                    bit d, q, observed, driven;
                    clocking cb @(posedge clk);
                        input d, rx = observed;
                        output q, tx = driven;
                    endclocking
                    modport driver(clocking cb), raw(input d, output q), dual(input q, clocking cb);
                endinterface
                {client}
                    initial {statement}
                endmodule
                module Top;
                    bit clk;
                    bus b(clk);
                    client c(b);
                endmodule"
            );
            let Err(error) = simulation(&source).build_interpreter() else {
                panic!("accepted {statement} through {client}");
            };
            let error = error.to_string().replace('│', " ");
            let error = error.split_whitespace().collect::<Vec<_>>().join(" ");
            assert!(
                error.contains(issue.unwrap_or(access)),
                "{client}: {statement}: {error}"
            );
        }
    }
}

#[test]
fn a_virtual_clocking_drive_checks_only_the_selected_port() {
    // Lowering expands both targets, even when one has its own driver.
    // The direct plan must bind before it knows the selected interface.
    let source = r#"
        `timescale 1fs/1fs
        interface bus(input bit clk);
            logic [7:0] data;
            clocking cb @(posedge clk);
                output #0 data;
            endclocking
        endinterface
        module Producer(bus lane, input logic [7:0] value);
            always @* lane.data = value;
        endmodule
        module Top(output bit [7:0] driven, other);
            bit clk;
            bus src(clk), snk(clk);
            logic [7:0] value;
            Producer p(snk,value);
            initial begin
                static virtual bus v = src;
                #1 value = 8'd91;
                v.cb.data <= 8'd43;
                #1 clk=1;
                #1 driven=src.data;
                other=snk.data;
            end
        endmodule"#;
    let mut sim = simulation(source)
        .four_state(true)
        .build_interpreter()
        .unwrap();
    sim.run_until(3).unwrap();
    assert_eq!(sim.get(sim.signal("driven")), 43u8.into());
    assert_eq!(sim.get(sim.signal("other")), 91u8.into());

    let conflict = source.replace("v = src", "v = snk");
    let mut sim = simulation(&conflict)
        .four_state(true)
        .build_interpreter()
        .unwrap();
    let error = sim.run_until(3).unwrap_err().to_string();
    assert!(
        error.contains("clocking drive selects a signal driven by another process"),
        "{error}"
    );
}
