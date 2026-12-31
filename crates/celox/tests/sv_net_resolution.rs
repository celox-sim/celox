//! Several continuous assignments to a net are its drivers, and the net
//! type resolves their values bit by bit (IEEE 1800-2023 6.5, 6.6): Table
//! 6-2 for `wire` and `tri`, Table 6-3 for `wand` and `triand`, Table 6-4
//! for `wor` and `trior`. A two-state build stores the X of the resolved
//! value as 0, after resolving high impedance.
use celox::Simulation;
use num_bigint::BigUint;
use std::path::Path;

/// `kind`, `two-state value`, `four-state (value, mask)` of a 4-bit net
/// driven by `a = 4'b0011` and `b = 4'b0101`.
const KINDS: [(&str, u8, (u8, u8)); 6] = [
    ("wire", 0b0001, (0b0111, 0b0110)),
    ("tri", 0b0001, (0b0111, 0b0110)),
    ("wand", 0b0001, (0b0001, 0)),
    ("triand", 0b0001, (0b0001, 0)),
    ("wor", 0b0111, (0b0111, 0)),
    ("trior", 0b0111, (0b0111, 0)),
];

macro_rules! resolution_backend {
    ($name:ident, $backend:ident) => {
        #[test]
        fn $name() {
            for (kind, two_state, four_state) in KINDS {
                let source = format!(
                    "module Top(input logic [3:0] a, b, output {kind} [3:0] y);
                       assign y = a;
                       assign y = b;
                     endmodule"
                );
                for state in [false, true] {
                    let mut sim = Simulation::from_sv_sources(
                        vec![(source.as_str(), Path::new("net_resolution.sv"))],
                        "Top",
                    )
                    .four_state(state)
                    .$backend()
                    .unwrap();
                    let (a, b, y) = (sim.signal("a"), sim.signal("b"), sim.signal("y"));
                    sim.modify(|io| {
                        io.set(a, 0b0011u8);
                        io.set(b, 0b0101u8);
                    })
                    .unwrap();
                    let expected = if state { four_state } else { (two_state, 0) };
                    assert_eq!(
                        sim.get_four_state(y),
                        (BigUint::from(expected.0), BigUint::from(expected.1)),
                        "{kind}, four-state {state}"
                    );
                }
            }
        }
    };
}
resolution_backend!(resolves_two_drivers_interpreter, build_interpreter);
resolution_backend!(resolves_two_drivers_cranelift, build);
#[cfg(target_arch = "x86_64")]
resolution_backend!(resolves_two_drivers_native, build_native);
resolution_backend!(resolves_two_drivers_wasm, build_wasm);

/// Runs `source`, whose `initial` block prints lines, and returns them.
fn display(source: &str, four_state: bool) -> Vec<String> {
    let mut sim = Simulation::from_sv_sources(vec![(source, Path::new("net_drivers.sv"))], "Top")
        .four_state(four_state)
        .build()
        .unwrap();
    sim.run_until(100).unwrap();
    sim.drain_runtime_events()
        .into_iter()
        .filter_map(|event| match event {
            celox::RuntimeEvent::Display { message } => {
                Some(String::from_utf8_lossy(&message).into_owned())
            }
            _ => None,
        })
        .collect()
}

#[test]
fn idempotent_net_feedback() {
    let source = r#"`timescale 1ns/1ns
      module Top;
        reg [1:0] d;
        wire [1:0] sticky, clear;
        assign sticky = sticky | d;
        assign clear = d & clear;
        initial begin
          #1 d = 2'b01;
          #0 $display("%b %b", sticky, clear);
          #1 d = 2'b10;
          #0 $display("%b %b", sticky, clear);
          #1 d = 2'b01;
          #0 $display("%b %b", sticky, clear);
        end
      endmodule"#;
    assert_eq!(display(source, true), ["x1 0x", "11 00", "11 00"]);
    for expr in ["q ^ d", "~q", "q | (d ^ q)"] {
        let source =
            format!("module Top(input logic d, output wire q); assign q = {expr}; endmodule");
        assert!(
            Simulation::from_sv_sources(vec![(&source, Path::new("loop.sv"))], "Top")
                .four_state(true)
                .build()
                .is_err(),
            "{expr}"
        );
    }
}

/// An active strong driver can change both kinds of keeper. When it
/// releases the net, only the weaker feedback should remain.
#[test]
fn strength_format_bus_keepers() {
    let source = r#"`timescale 1ns/1ns
      module Top;
        wire a, b, up, down;
        reg en, d;
        assign (pull0, pull1) a = a;
        pullup (weak1) (up);
        pulldown (weak0) (down);
        tranif1 (b, up, b);
        tranif0 (b, down, b);
        bufif1 (a, d, en), (b, d, en);
        initial begin
          d = 0; en = 1; #1 $display("%v %v", a, b);
          en = 0; #1 $display("%v %v", a, b);
          d = 1; en = 1; #1 $display("%v %v", a, b);
          en = 0; #1 $display("%v %v", a, b);
        end
      endmodule"#;
    for state in [true, false] {
        assert_eq!(
            display(source, state),
            ["St0 St0", "Pu0 We0", "St1 St1", "Pu1 We1"]
        );
    }
}

/// StH combined with We1 retains the range from strong to weak (28.12.3).
/// The known value uses the maximum and minimum digits (21.2.1.4).
#[test]
fn strength_format_gate_on_switch() {
    let source = r#"`timescale 1ns/1ns
      module Top;
        wire [1:0] a;
        wire b;
        reg en;
        tran (b, a[1]);
        pullup (weak1) (b);
        bufif1 g[1:0](a, 2'b10, en);
        initial begin
          en = 0; #1 $display("%v %v %v", a[0], a[1], b);
          en = 1; #1 $display("%v %v %v", a[0], a[1], b);
          en = 'x; #1 $display("%v %v %v", a[0], a[1], b);
        end
      endmodule"#;
    assert_eq!(
        display(source, true),
        ["HiZ We1 We1", "St0 St1 St1", "StL 631 631"]
    );
}

/// A force in the middle of a chain replaces that terminal's local
/// drivers. It does not turn off either pass switch (28.8).
#[test]
fn strength_format_forced_bridge() {
    let source = r#"`timescale 1ns/1ns
      module Top;
        wire a, b, c;
        tran (a,b), (b,c);
        assign c = 0;
        initial begin
          #1 $display("%v %v %v", a,b,c);
          force b = 1'b1;
          #1 $display("%v %v %v", a,b,c);
          force b = 1'bz;
          #1 $display("%v %v %v", a,b,c);
          release b;
          #1 $display("%v %v %v", a,b,c);
        end
      endmodule"#;
    assert_eq!(
        display(source, true),
        ["St0 St0 St0", "StX St1 StX", "St0 HiZ St0", "St0 St0 St0"]
    );
}

/// A force replaces just the selected bits. On release, the underlying
/// drivers determine both the value and the range again (10.6.2).
#[test]
fn strength_format_respects_force_and_release() {
    let source = r#"`timescale 1ns/1ns
      module Top;
        wire [1:0] y;
        assign (weak0, weak1) y = 2'b11;
        initial begin
          #1 $display("%v %v", y[1], y[0]);
          force y[0] = 1'b0;
          #1 $display("%b %v %v", y, y[1], y[0]);
          force y[1] = 1'b1;
          #1 $display("%v %v", y[1], y[0]);
          release y[0];
          #1 $display("%v %v", y[1], y[0]);
          release y[1];
          #1 $display("%v %v", y[1], y[0]);
        end
      endmodule"#;
    for state in [false, true] {
        assert_eq!(
            display(source, state),
            ["We1 We1", "10 We1 St0", "St1 St0", "St1 We1", "We1 We1"]
        );
    }
}

#[test]
fn strength_format_overrides_captured_ranges() {
    let source = r#"`timescale 1ns/1ns
      module Top;
        wire #1 y;
        assign (weak0, weak1) y = 1'b1;
        initial begin
          #2 $display("%v", y);
          force y = 1'bx;
          #1 $display("%v", y);
          force y = 1'bz;
          #1 $display("%v", y);
          release y;
          #1 $display("%v", y);
        end
      endmodule"#;
    assert_eq!(display(source, true), ["We1", "StX", "HiZ", "We1"]);
}

#[test]
fn strength_format_overrides_incoming_net_strength() {
    let source = r#"`timescale 1ns/1ns
      module Child(input wire y);
        initial begin
          #1 $display("%v", y);
          force y = 1'b0;
          #1 $display("%b %v", y, y);
          release y;
          #1 $display("%v", y);
        end
      endmodule
      module Top;
        wire w;
        assign (weak0, weak1) w = 1'b1;
        Child c(w);
      endmodule"#;
    for state in [false, true] {
        assert_eq!(display(source, state), ["We1", "0 St0", "We1"]);
    }
}

/// A net delay applies to the resolved value and its strength (10.3.3).
/// The scalar transition still selects the rise or fall delay (28.16).
#[test]
fn strength_format_delays_resolved_ranges_per_bit() {
    let source = r#"`timescale 1ns/1ns
      module Top;
        bit enable, data;
        wire #1 y;
        wire [2:3] #(2,4) bus;
        assign (weak0,weak1) y = 1'b1;
        assign (weak0,weak1) bus = {data,1'b0};
        assign (highz0,pull1) bus[2] = enable;
        initial begin
          data = 1;
          #5 $display("%v %v %v", y, bus[2], bus[3]);
          enable = 1;
          #1 $display("%v", bus[2]);
          #2 $display("%v", bus[2]);
          enable = 0;
          data = 0;
          #3 $display("%b %v", bus[2], bus[2]);
          #2 $display("%b %v", bus[2], bus[2]);
        end
      endmodule"#;
    for state in [false, true] {
        assert_eq!(
            display(source, state),
            ["We1 We1 We0", "We1", "Pu1", "1 Pu1", "0 We0"]
        );
    }
}

/// Part-selects that overlap on some bits only: each range of bits has its
/// own set of drivers, and a bit with one driver takes its value.
#[test]
fn overlapping_part_selects_resolve_their_common_bits() {
    let source = r#"`timescale 1ns/1ns
      module Top;
        reg [39:0] vld;
        wire [143:0] pad;
        assign pad[39:0] = vld[39:0];
        assign pad[143:32] = 'h0;
        initial begin
          vld = 40'h00_1234_5678; #1 $display("%h", pad);
          vld = 40'hff_0000_0001; #1 $display("%h", pad);
        end
      endmodule"#;
    assert_eq!(
        display(source, false),
        [
            "000000000000000000000000000012345678",
            "000000000000000000000000000000000001"
        ]
    );
    assert_eq!(
        display(source, true),
        [
            "000000000000000000000000000012345678",
            "00000000000000000000000000xx00000001"
        ]
    );
}

/// A driver of high impedance yields to the other drivers.
#[test]
fn tri_state_drivers_share_a_net() {
    let source = r#"`timescale 1ns/1ns
      module Top;
        reg a, b, oa, ob;
        tri t;
        assign t = oa ? a : 1'bz;
        assign t = ob ? b : 1'bz;
        wire [2:0] p;
        assign p[1:0] = {oa ? a : 1'bz, 1'b1};
        assign p[2:1] = {2{ob ? b : 1'bz}};
        initial begin
          a = 1; b = 0;
          oa = 0; ob = 0; #1 $display("t=%b p=%b", t, p);
          oa = 1; ob = 0; #1 $display("t=%b p=%b", t, p);
          oa = 0; ob = 1; #1 $display("t=%b p=%b", t, p);
          oa = 1; ob = 1; #1 $display("t=%b p=%b", t, p);
        end
      endmodule"#;
    assert_eq!(
        display(source, true),
        ["t=z p=zz1", "t=1 p=z11", "t=0 p=001", "t=x p=0x1"]
    );
    assert_eq!(
        display(source, false),
        ["t=0 p=001", "t=1 p=011", "t=0 p=001", "t=0 p=001"]
    );
}

/// Three drivers, one of them a constant.
#[test]
fn more_than_two_drivers_resolve() {
    let design = |z: &str, x: &str| {
        format!(
            r#"`timescale 1ns/1ns
      module Top;
        reg a, b;
        wire w;  assign w = a;  assign w = b;  assign w = 1'b1;
        wand wa; assign wa = a; assign wa = b; assign wa = {z};
        wor wo;  assign wo = a; assign wo = b; assign wo = {x};
        initial begin
          a = 1; b = 1; #1 $display("%b%b%b", w, wa, wo);
          a = 1; b = 0; #1 $display("%b%b%b", w, wa, wo);
          a = 0; b = 0; #1 $display("%b%b%b", w, wa, wo);
        end
      endmodule"#
        )
    };
    assert_eq!(
        display(&design("1'bz", "1'bx"), true),
        ["111", "x01", "x0x"]
    );
    assert_eq!(
        display(&design("1'b1", "1'b0"), true),
        ["111", "x01", "x00"]
    );
    assert_eq!(
        display(&design("1'b1", "1'b0"), false),
        ["111", "001", "000"]
    );
}

/// The drivers of a net with a delay resolve as its net type does, before
/// the delay.
#[test]
fn delayed_nets_resolve_as_their_net_type() {
    let source = r#"`timescale 1ns/1ns
      module Top;
        reg a, b;
        wand #1 wa; assign wa = a; assign wa = b;
        wor #1 wo;  assign wo = a; assign wo = b;
        wire #1 w;  assign w = a;  assign w = b;
        initial begin
          a = 1; b = 0; #3 $display("%b%b%b", wa, wo, w);
          a = 1; b = 1; #3 $display("%b%b%b", wa, wo, w);
        end
      endmodule"#;
    assert_eq!(display(source, true), ["01x", "111"]);
    assert_eq!(display(source, false), ["010", "111"]);
}

/// Drivers of different strengths combine by strength (IEEE 1800-2023
/// 28.12), on nets wider than a word too, and a driver that repeats another
/// one with a different strength still drives.
#[test]
fn drivers_combine_by_strength() {
    let source = r#"`timescale 1ns/1ns
      module Top;
        reg [69:0] a, b;
        wire [69:0] w, r;
        assign (pull1, pull0) w = a;
        assign w = b;
        assign r = a;
        assign (supply1, supply0) r = a;
        assign r = b;
        initial begin
          a = '1; b = '0; #1 $display("%h %h", w, r);
          b = 'x; #1 $display("%h %h", w, r);
        end
      endmodule"#;
    assert_eq!(
        display(source, true),
        [
            "000000000000000000 3fffffffffffffffff",
            "xxxxxxxxxxxxxxxxxx 3fffffffffffffffff"
        ]
    );
    assert_eq!(
        display(source, false),
        [
            "000000000000000000 3fffffffffffffffff",
            "000000000000000000 3fffffffffffffffff"
        ]
    );
}

/// A driver of high impedance for a value drives z for it, also as the only
/// driver of its net (IEEE 1800-2023 28.11); a two-state net stores it as 0.
#[test]
fn a_lone_driver_of_high_impedance_drives_z() {
    let source = r#"`timescale 1ns/1ns
      module Top;
        reg [1:0] a;
        wire [1:0] y;
        assign (highz1, strong0) y = a;
        initial begin
          a = 2'b01; #1 $display("%b", y);
          a = 2'b10; #1 $display("%b", y);
        end
      endmodule"#;
    assert_eq!(display(source, true), ["0z", "z0"]);
    assert_eq!(display(source, false), ["00", "00"]);
}

/// The active gate wins over a pull. An ambiguous enable yields L or H
/// for known data, except where an explicit highz strength releases it.
#[test]
fn three_state_gates_share_a_wire() {
    let source = r#"`timescale 1ns/1ns
      module Top;
        reg d, en, b, off;
        wire y, down, up;
        bufif1 (y,d,en);
        notif0 (pull0,pull1) (y,b,off);
        bufif1 (strong0,highz1) (down,d,en);
        notif1 (highz0,strong1) (up,d,en);
        assign (pull0,pull1) down = 1'b1;
        assign (pull0,pull1) up = 1'b0;
        initial begin
          d=0; en=0; b=0; off=1; #1 $display("%b", {y,down,up});
          off=0;                 #1 $display("%b", {y,down,up});
          en=1;                  #1 $display("%b", {y,down,up});
          d=1; b=1;              #1 $display("%b", {y,down,up});
          en=1'bx; b=0;          #1 $display("%b", {y,down,up});
          en=1'bz; d=0; b=1;     #1 $display("%b", {y,down,up});
          en=1'bx; b=0;          #1 $display("%b", {y,down,up});
        end
      endmodule"#;
    assert_eq!(
        display(source, true),
        ["z10", "110", "001", "110", "110", "0xx", "xxx"]
    );
    assert_eq!(
        display(source, false),
        ["010", "110", "001", "110", "110", "010", "110"]
    );
}

/// A uwire can have a different driver on each bit (6.6.2).
#[test]
fn strength_format_preserves_uwire_drives_per_bit() {
    let source = r#"`timescale 1ns/1ns
      module Top(output uwire [3:1] bus);
        uwire y, released;
        assign (weak0, weak1) y = 1'b1;
        assign (strong0, highz1) released = 1'b1;
        assign (pull0, pull1) bus[3] = 1'b0;
        assign (weak0, weak1) bus[1] = 1'b1;
        initial #1 $display("%v %v %v %v %b", y, bus[3], bus[2], bus[1], released);
      endmodule"#;
    assert_eq!(display(source, true), ["We1 Pu0 HiZ We1 z"]);
    assert_eq!(display(source, false), ["We1 Pu0 HiZ We1 0"]);
}

#[test]
fn strength_format_rejects_overlapping_uwire_drives() {
    let source = r#"module Top;
        uwire [1:0] y;
        assign (weak0, weak1) y = 2'b11;
        assign y[0] = 1'b0;
        initial $display("%v", y[0]);
      endmodule"#;
    let Err(error) =
        Simulation::from_sv_sources(vec![(source, Path::new("uwire.sv"))], "Top").build()
    else {
        panic!("overlapping uwire drivers were accepted");
    };
    assert!(
        error.to_string().contains("multiple net drivers"),
        "{error}"
    );
}

/// Both spellings consume one scalar reference. Escaped percent signs
/// consume none (IEEE 1800-2023 21.2.1.1, 21.2.1.4).
#[test]
fn strength_format_displays_default_explicit_and_implicit_drives() {
    let source = r#"`timescale 1ns/1ns
      module Top;
        wire data, bias;
        tri1 up;
        supply0 ground;
        assign data = 1'b0;
        assign (weak1, weak0) bias = 1'b1;
        initial #1 $display("%%v %v %V %v %v %0d", data, bias, up, ground, 42);
      endmodule"#;
    for four_state in [false, true] {
        assert_eq!(display(source, four_state), ["%v St0 We1 Pu1 Su0 42"]);
    }
}

#[test]
fn strength_format_observes_a_guarded_output_driver() {
    let source = r#"`timescale 1ns/1ns
      module Driver(input wire a, output wire y);
        assign y = a + $time;
        initial #2 $display("%v", y);
      endmodule
      module Top;
        reg a;
        wire y;
        Driver d(a, y);
        initial begin
          a = 1;
          #1 a = 0;
          #2 $display("%v", y);
        end
      endmodule"#;
    for state in [false, true] {
        assert_eq!(display(source, state), ["St1", "St1"]);
    }
}

#[test]
fn strength_format_preserves_disjoint_port_and_local_drives() {
    let source = r#"`timescale 1ns/1ns
      module Driver(output wire y);
        assign (pull0, pull1) y = 1'b1;
      endmodule
      module Top;
        wire [3:0] w;
        Driver d(w[2]);
        assign w[0] = 1'b0;
        initial #1 $display("%v %v %v %v", w[3], w[2], w[1], w[0]);
      endmodule"#;
    for state in [false, true] {
        assert_eq!(display(source, state), ["HiZ Pu1 HiZ St0"]);
    }
}

#[test]
fn shared_wired_outputs_resolve_a_split_port_and_read_back_the_result() {
    let source = r#"`timescale 1ns/1ns
      module Source(input [7:0] d, output wire [7:0] pin, seen);
        assign pin = d;
        assign seen = pin;
      endmodule
      module Bus(input [3:0] a, b, input [7:0] d,
                 output wor [3:0] x, output wand [3:0] y, output wire [7:0] seen);
        assign x = a, x = b, y = a, y = b;
        Source src(d, {x, y}, seen);
      endmodule
      module Top;
        reg [3:0] a, b;
        reg [7:0] d;
        wire [3:0] x, y;
        wire [7:0] seen;
        Bus bus(a, b, d, x, y, seen);
        initial begin
          a = 9; b = 12; d = 8'h3e;
          #1 $display("%b %b %b", x, y, seen);
          a = 5; b = 7; d = 8'h25;
          #1 $display("%b %b %b", x, y, seen);
        end
      endmodule"#;
    for state in [false, true] {
        assert_eq!(
            display(source, state),
            ["1111 1000 11111000", "0111 0101 01110101"]
        );
    }
}

#[test]
fn shared_wired_outputs_preserve_unknown_and_floating_bits() {
    let source = r#"`timescale 1ns/1ns
      module Source(output wire [3:0] pin);
        assign pin = 4'b0x1z;
      endmodule
      module Top;
        trior [3:0] a;
        triand [3:0] b;
        Source first(a), second(b);
        assign a = 4'b11xz, b = 4'b11xz;
        initial #1 $display("%b %b %b %b", a, b, first.pin, second.pin);
      endmodule"#;
    assert_eq!(display(source, true), ["111z 0xxz 111z 0xxz"]);
}

#[test]
fn shared_wired_outputs_apply_strength_before_wired_logic() {
    let source = r#"`timescale 1ns/1ns
      module Source(output wire a, b);
        assign (weak0, weak1) a = 0, b = 1;
      endmodule
      module Top;
        wand a;
        wor b;
        Source src(a, b);
        assign a = 1, b = 0;
        initial #1 $display("%v %v %v %v", a, b, src.a, src.b);
      endmodule"#;
    for state in [false, true] {
        assert_eq!(display(source, state), ["St1 St0 St1 St0"]);
    }
}

#[test]
fn shared_wire_port_resolves_child_strength_per_instance() {
    let source = r#"`timescale 1ns/1ns
      module Source(input wire d, output wire y);
        assign (weak0, weak1) y = d;
      endmodule
      module Top;
        reg data, bias;
        wire shared_bus, lone;
        Source first(data, shared_bus), second(data, lone);
        assign (pull0, pull1) shared_bus = bias;
        initial begin
          data = 1; bias = 0;
          #1 $display("%b %v %b %v", shared_bus, shared_bus, lone, lone);
          data = 0; bias = 1;
          #1 $display("%b %v %b %v", shared_bus, shared_bus, lone, lone);
        end
      endmodule"#;
    for state in [false, true] {
        assert_eq!(display(source, state), ["0 Pu0 1 We1", "1 Pu1 0 We0"]);
    }
}

#[test]
fn shared_wire_port_reports_the_resolved_strength_on_both_sides() {
    let source = r#"`timescale 1ns/1ns
      module Driver(output wire a, b);
        assign (supply0, supply1) a = 0;
        assign b = 1;
        initial #2 $display("%v %v", a, b);
      endmodule
      module Top;
        wire a, b;
        Driver d(a,b);
        assign a = 1;
        assign (supply0, supply1) b = 0;
        initial #1 $display("%v %v", a, b);
      endmodule"#;
    for state in [false, true] {
        assert_eq!(display(source, state), ["Su0 Su0", "Su0 Su0"]);
    }
}

#[test]
fn shared_wire_port_maps_split_actuals_in_both_directions() {
    let source = r#"`timescale 1ns/1ns
      module Pad(inout wire [3:0] pin);
        assign pin[2:1] = 2'b10;
      endmodule
      module Top;
        tri [1:0] a, b;
        Pad p({b, a});
        assign (weak0, weak1) b = 2'b10;
        initial #1 $display("%b %b %b %v %v", a, b, p.pin, p.pin[3], p.pin[2]);
      endmodule"#;
    assert_eq!(display(source, true), ["0z 11 110z We1 St1"]);
}

#[test]
fn shared_wire_port_readback_through_nested_inouts() {
    let source = r#"`timescale 1ns/1ns
      module Pad(input wire enable, inout wire pin, output wire seen);
        assign pin = enable ? 1'b1 : 1'bz;
        assign seen = pin;
      endmodule
      module Relay(input wire enable, inout wire pin, output wire seen);
        Pad pad(enable, pin, seen);
      endmodule
      module Top;
        reg low, high;
        tri bus;
        wire seen;
        Relay relay(high, bus, seen);
        assign bus = low ? 1'b0 : 1'bz;
        initial begin
          low = 0; high = 0;
          #1 $display("%b %b", bus, seen);
          low = 1;
          #1 $display("%b %b", bus, seen);
          high = 1;
          #1 $display("%b %b", bus, seen);
          low = 0;
          #1 $display("%b %b", bus, seen);
        end
      endmodule"#;
    assert_eq!(display(source, true), ["z z", "0 0", "x x", "1 1"]);
}

#[test]
fn strength_format_resolves_hierarchical_drivers_at_each_instance() {
    let source = r#"`timescale 1ns/1ns
      module Child;
        wire w;
        initial #1 $display("%v", w);
      endmodule
      module Top;
        Child c();
        assign (weak0, weak1) c.w = 1'b1;
        initial #2 $display("%v", c.w);
      endmodule"#;
    for four_state in [false, true] {
        assert_eq!(display(source, four_state), ["We1", "We1"]);
    }
}

#[test]
fn strength_format_preserves_disjoint_locally_resolved_drives() {
    let source = r#"`timescale 1ns/1ns
      module Child;
        wire [1:0] w;
        assign (weak0, weak1) w[0] = 1'b1;
        assign (pull0, pull1) w[0] = 1'b1;
        initial #1 $display("%v %v", w[1], w[0]);
      endmodule
      module Top;
        Child c();
        assign (weak0, weak1) c.w[1] = 1'b0;
        assign (pull0, pull1) c.w[1] = 1'b0;
        initial #2 $display("%v %v", c.w[1], c.w[0]);
      endmodule"#;
    for state in [false, true] {
        assert_eq!(display(source, state), ["Pu0 Pu1", "Pu0 Pu1"]);
    }
}

#[test]
fn strength_format_keeps_hierarchical_driver_ranges_seen_only_in_child() {
    let source = r#"`timescale 1ns/1ns
      module Child;
        wire w;
        initial #1 $display("%v", w);
      endmodule
      module Top;
        Child c();
        assign (weak0, weak1) c.w = 1'b1;
        assign (pull0, pull1) c.w = 1'b1;
      endmodule"#;
    for state in [false, true] {
        assert_eq!(display(source, state), ["Pu1"]);
    }
}

#[test]
fn strength_format_keeps_local_and_foreign_ranges_per_instance() {
    let source = r#"`timescale 1ns/1ns
      module Child;
        wire [1:0] w;
        assign (weak0, weak1) w[0] = 1'b1;
      endmodule
      module Top;
        Child c(), d();
        assign (pull0, pull1) c.w = 2'b10;
        initial #1 $display("%v %v %v %v", c.w[1], c.w[0], d.w[1], d.w[0]);
      endmodule"#;
    assert_eq!(display(source, true), ["Pu1 Pu0 HiZ We1"]);
}

#[test]
fn strength_format_follows_hierarchical_references() {
    let source = r#"`timescale 1ns/1ns
      module Child(input wire x);
        wire y, a, b;
        assign a = x;
        rtran (a, b);
        assign (weak0, weak1) y = x;
      endmodule
      module Top;
        wire a;
        assign (pull0, pull1) a = 1'b1;
        Child c(a), d(1'b0);
        initial #1 $display("%v %V %v %v", c.y, d.y, c.x, d.b);
      endmodule"#;
    for four_state in [false, true] {
        assert_eq!(display(source, four_state), ["We1 We0 Pu1 Pu0"]);
    }
}

/// A direct net connection carries drive strength (23.3.3). A new
/// continuous assignment drives at its own default strength.
#[test]
fn strength_format_follows_nested_wire_ports() {
    let source = r#"`timescale 1ns/1ns
      module Source(output wire y);
        assign (weak0, weak1) y = 1'b1;
      endmodule
      module Relay(output wire y);
        Source source(.y(y));
      endmodule
      module Sink(input wire x);
        initial #2 $display("%v", x);
      endmodule
      module Top;
        wire y, copy;
        Relay relay(.y(y));
        Sink sink(.x(y));
        assign copy = y;
        initial #1 $display("%v %v", y, copy);
      endmodule"#;
    for four_state in [false, true] {
        assert_eq!(display(source, four_state), ["We1 St1", "We1"]);
    }
}

#[test]
fn strength_format_follows_inout_drives_in_both_directions() {
    let source = r#"`timescale 1ns/1ns
      module Source(inout wire y);
        assign (weak0, weak1) y = 1'b1;
      endmodule
      module Sink(inout wire x);
        initial #2 $display("%v", x);
      endmodule
      module Top;
        wire y;
        Source source(.y(y));
        Sink sink(.x(y));
        initial #1 $display("%v", y);
      endmodule"#;
    for four_state in [false, true] {
        assert_eq!(display(source, four_state), ["We1", "We1"]);
    }
}

#[test]
fn strength_format_unequal_inout_widths_preserve_connected_strengths() {
    let source = r#"`timescale 1ns/1ns
      module Source(inout wire [1:0] pin);
        assign (weak1, weak0) pin = 2'b10;
      endmodule
      module Sink(inout wire [2:0] pin);
        initial #2 $display("%v %v %v", pin[2], pin[1], pin[0]);
      endmodule
      module Top;
        wire [2:0] wide;
        wire [1:0] narrow;
        Source source(wide);
        assign (weak1, weak0) narrow = 2'b01;
        Sink sink(narrow);
        initial #1 $display("%v %v %v", wide[2], wide[1], wide[0]);
      endmodule"#;
    for state in [false, true] {
        assert_eq!(display(source, state), ["HiZ We1 We0", "HiZ We0 We1"]);
    }
}

#[test]
fn shared_inout_resolves_only_the_overlapping_low_bits() {
    let source = r#"`timescale 1ns/1ns
      module Source(inout wire [1:0] pin);
        assign (weak1, weak0) pin = 2'b10;
      endmodule
      module Top;
        wire [2:0] wide;
        wire narrow;
        Source a(wide), b(narrow);
        pullup (wide[0]), (narrow);
        initial #1 $display("%v %v %v %v %v %v %v", wide[2], wide[1], wide[0],
                            a.pin[0], narrow, b.pin[0], b.pin[1]);
      endmodule"#;
    for state in [false, true] {
        assert_eq!(display(source, state), ["HiZ We1 Pu1 Pu1 Pu1 Pu1 We1"]);
    }
}

#[test]
fn strength_format_monitors_child_port_strength_changes() {
    let source = r#"`timescale 1ns/1ns
      module Child(input logic en, output wire y);
        assign (weak0, weak1) y = 1'b0;
        bufif1 (y, 1'b0, en);
      endmodule
      module Top;
        wire y;
        reg en;
        Child c(en, y);
        initial begin
          en=0;
          $monitor("%v %b", y, y);
          #1 en = 1;
          #1 en = 0;
        end
      endmodule"#;
    assert_eq!(display(source, true), ["We0 0", "St0 0", "We0 0"]);
}

#[test]
fn strength_format_keeps_floating_bits_around_a_port() {
    let source = r#"`timescale 1ns/1ns
      module Child(output wire [1:0] y);
        assign (pull1,weak0) y = 2'b10;
      endmodule
      module Top;
        wire [3:0] y;
        Child c(y[2:1]);
        initial #1 $display("%v %v %v %v", y[3],y[2],y[1],y[0]);
      endmodule"#;
    assert_eq!(display(source, true), ["HiZ Pu1 We0 HiZ"]);
}

#[test]
fn strength_format_follows_selected_net_inputs() {
    let source = r#"`timescale 1ns/1ns
      module Sink(input wire x, input wire [1:0] pair);
        initial #1 $display("%v %v %v", x, pair[1], pair[0]);
      endmodule
      module Top;
        wire [0:3] y;
        assign (weak1, pull0) y = 4'b1100;
        Sink sink(.x(y[0]), .pair(y[1:2]));
      endmodule"#;
    for four in [false, true] {
        assert_eq!(display(source, four), ["We1 We1 Pu0"]);
    }
}

#[test]
fn strength_format_preserves_switch_outputs_observed_in_parent() {
    let source = r#"`timescale 1ns/1ns
      module Child(output wire y);
        wire a;
        assign a = 1'b1;
        rtran(y, a);
      endmodule
      module Top;
        wire y;
        Child c(y);
        initial #1 $display("%v", y);
      endmodule"#;
    for four in [false, true] {
        assert_eq!(display(source, four), ["Pu1"]);
    }
}

#[test]
fn strength_format_selects_mixed_switch_and_ordinary_drives() {
    let source = r#"`timescale 1ns/1ns
      module Top;
        wire [1:0] y;
        wire a;
        reg i;
        string fmt;
        assign a = 1'b1;
        assign y[0] = 1'b0;
        rtran(y[1], a);
        initial begin
          fmt = "%v"; i = 1;
          #1 $display("%v %s", y[i], $sformatf(fmt,y[i]));
          i=0;
          #1 $display("%v %s", y[i], $sformatf(fmt,y[i]));
        end
      endmodule"#;
    for four in [false, true] {
        assert_eq!(display(source, four), ["Pu1 Pu1", "St0 St0"]);
    }
}

#[test]
fn strength_format_selects_bits_of_multidimensional_packed_nets() {
    let source = r#"`timescale 1ns/1ns
      module Top;
        wire [1:0][1:0] y;
        assign (weak0, weak1) y = 4'b1010;
        initial #1 $display("%v %v",y[0][0],y[1][1]);
      endmodule"#;
    for four in [false, true] {
        assert_eq!(display(source, four), ["We0 We1"]);
    }
}

/// A bit-select reads the strength at its own position, including the
/// undriven bits on either side of a part-select.
#[test]
fn strength_format_reads_partially_driven_vector_bits() {
    let source = r#"`timescale 1ns/1ns
      module Top;
        wire [3:0] n;
        assign (pull1, pull0) n[2:1] = 2'b10;
        initial #1 $display("%v %v %v %v", n[3], n[2], n[1], n[0]);
      endmodule"#;
    assert_eq!(display(source, true), ["HiZ Pu1 Pu0 HiZ"]);
}

/// In the vector extension a byte of logic is eight separate drives.
#[test]
fn strength_format_distinguishes_raw_bytes_from_ranges() {
    let source = r#"`timescale 1ns/1ns
      module Top;
        reg [7:0] value;
        string fmt;
        initial begin
          value = 8'b0xz11001;
          fmt = "%v";
          #1 $display("%V", value);
          $display("%s", $sformatf(fmt, value));
        end
      endmodule"#;
    let expected = "St0_StX_HiZ_St1_St1_St0_St0_St1";
    assert_eq!(display(source, true), [expected, expected]);
}

/// A run-time format can swap the strength and logic arguments at the
/// same call site. Both must preserve the following time field (21.3.3).
#[test]
fn strength_format_in_literal_and_dynamic_sformatf() {
    let source = r#"`timescale 1ns/1ns
      module Top;
        reg data;
        wire y;
        assign (pull1, pull0) y = data;
        string fmt, text;
        initial begin
          $timeformat(-9, 0, "ns", 0);
          data = 0;
          repeat (2) begin
            #1;
            text = $sformatf("%v %b", y, y);
            $display("%s", text);
            if (data) fmt = "%V %b %t";
            else fmt = "%b %v %t";
            text = $sformatf(fmt, y, y, $time);
            $display("%s", text);
            data = 1;
          end
        end
      endmodule"#;
    assert_eq!(
        display(source, true),
        ["Pu0 0", "0 Pu0 1ns", "Pu1 1", "Pu1 1 2ns"]
    );
}

#[test]
fn strength_format_evaluates_dynamic_bit_select_once() {
    let source = r#"`timescale 1ns/1ns
      module Top;
        wire [3:0] y;
        assign (weak0, weak1) y = 4'b1001;
        int calls;
        string fmt, text;
        function automatic int next_index();
          next_index = calls;
          calls++;
        endfunction
        initial begin
          calls = 0;
          #1;
          repeat (4) begin
            if (calls[0]) fmt = "%b";
            else fmt = "%v";
            text = $sformatf(fmt, y[next_index()]);
            $display("%s %0d", text, calls);
          end
        end
      endmodule"#;
    for four_state in [false, true] {
        assert_eq!(
            display(source, four_state),
            ["We1 1", "0 2", "We0 3", "1 4"]
        );
    }
}

/// An uncertain enable preserves which side can drive the wire. Reading
/// the same signal as a logic value still gives X (28.12.2).
#[test]
fn strength_format_keeps_ambiguous_gate_outputs_and_following_arguments() {
    let source = r#"`timescale 1ns/1ns
      module Top;
        reg data, en, off;
        wire shared_bus, lone;
        bufif1 (shared_bus, data, en);
        bufif0 (shared_bus, data, off);
        bufif0 (lone, data, off);
        initial begin
          data=0; en=0; off=1'bx;
          $monitor("%b(%v) %b(%V) %b%b%b", shared_bus, shared_bus, lone, lone, data, en, off);
          #1 en=1'bx;
          #1 data=1;
        end
      endmodule"#;
    assert_eq!(
        display(source, true),
        [
            "x(StL) x(StL) 00x",
            "x(StL) x(StL) 0xx",
            "x(StH) x(StH) 1xx"
        ]
    );
}

/// A change of strength alone changes the monitored argument (21.2.3).
/// Changes to a masked driver leave the resolved strength unchanged.
/// Digits give max/min for a known value and the 0/1 strengths for X.
#[test]
fn strength_format_monitors_resolved_strength_ranges() {
    let source = r#"`timescale 1ns/1ns
      module Top;
        reg p, pe, s, se;
        wire y;
        bufif1 (pull0, pull1) (y, p, pe);
        bufif1 (y, s, se);
        initial begin
          {p,pe,s,se}=4'b0000;
          $monitor("%b %v", y, y);
          #1 {p,pe,s,se}=4'b0x00;
          #1 {p,pe,s,se}=4'b000x;
          #1 {p,pe,s,se}=4'b0100;
          #1 {p,pe,s,se}=4'b010x;
          #1 {p,pe,s,se}=4'b0101;
          #1 {p,pe,s,se}=4'b1101;
          #1 {p,pe,s,se}=4'bx10x;
          #1 {p,pe,s,se}=4'bx11x;
          #1 {p,pe,s,se}=4'b111x;
          #1 {p,pe,s,se}=4'b00x1;
        end
      endmodule"#;
    assert_eq!(
        display(source, true),
        [
            "z HiZ", "x PuL", "x StL", "0 Pu0", "0 650", "0 St0", "x 65X", "x 56X", "1 651",
            "x StX"
        ]
    );
}

#[test]
fn switch_supply_terminals_can_control_their_own_network() {
    let source = r#"`timescale 1ns/1ns
      module Top;
        supply0 gnd;
        supply1 vdd;
        wire a, b;
        tranif1 (gnd, a, vdd);
        tranif1 (a, b, vdd);
        tranif1 (b, vdd, gnd);
        initial #1 $display("%b %v %v %v %v", {a,b}, gnd, vdd, a, b);
      endmodule"#;
    for state in [false, true] {
        assert_eq!(display(source, state), ["00 Su0 Su1 St0 St0"]);
    }
}

#[test]
fn switch_supply_terminals_still_resolve_other_local_drivers() {
    let source = r#"`timescale 1ns/1ns
      module Top;
        supply1 vdd;
        wire a;
        assign (supply0, supply1) vdd = 1'b0;
        assign a = 1'b1;
        tranif1 (a, vdd, 1'b1);
        initial #1 $display("%b %v", vdd, vdd);
      endmodule"#;
    assert_eq!(display(source, true), ["x SuX"]);
}

/// A non-resistive switch reduces supply to strong. Resistive switches
/// attenuate the incoming drive, also when the enable is uncertain.
#[test]
fn strength_format_retains_switch_terminal_ranges() {
    let source = r#"`timescale 1ns/1ns
      module Top;
        reg en;
        supply1 a;
        wire b, c, d, x;
        tri1 y;
        tran (a, b);
        rtran (b, c);
        rtranif1 (d, c, en);
        assign x = 1'b0;
        tranif1 (x, y, en);
        initial begin
          en = 1;
          $monitor("%v %v %V %v %v %b", a, b, c, d, y, y);
          #1 en = 1'bx;
          #1 en = 0;
        end
      endmodule"#;
    assert_eq!(
        display(source, true),
        [
            "Su1 St1 Pu1 We1 St0 0",
            "Su1 St1 Pu1 WeH 65X x",
            "Su1 St1 Pu1 HiZ Pu1 1"
        ]
    );
}

/// A CMOS switch is the parallel NMOS and PMOS pair (28.7, 28.9).
/// Even an uncertain switch passes Z when its input is Z.
#[test]
fn strength_format_mos_pair_matches_cmos() {
    let source = r#"`timescale 1ns/1ns
      module Top;
        reg data, n, p;
        wire pair, single_out;
        nmos (pair, data, n);
        pmos (pair, data, p);
        cmos (single_out, data, n, p);
        initial begin
          {data,n,p} = 3'b001;
          $monitor("%v %v", pair, single_out);
          #1 {data,n,p} = 3'b011;
          #1 {data,n,p} = 3'b00x;
          #1 {data,n,p} = 3'b1xx;
          #1 {data,n,p} = 3'b1x0;
          #1 {data,n,p} = 3'bx00;
          #1 {data,n,p} = 3'bzxx;
        end
      endmodule"#;
    assert_eq!(
        display(source, true),
        [
            "HiZ HiZ", "St0 St0", "StL StL", "StH StH", "St1 St1", "StX StX", "HiZ HiZ"
        ]
    );
}

/// Resistive MOS switches attenuate a strong drive to pull (28.14).
/// A competing strong drive therefore decides both strength and logic.
#[test]
fn strength_format_resistive_mos_reduces_before_resolution() {
    let source = r#"`timescale 1ns/1ns
      module Top;
        reg data, drive;
        wire yn, yp, yc;
        rnmos (yn, data, 1'b1);
        rpmos (yp, data, 1'b0);
        rcmos (yc, data, 1'b1, 1'b0);
        assign yn = drive;
        assign yp = drive;
        assign yc = drive;
        initial begin
          data = 0; drive = 1'bz;
          $monitor("%v %v %v %b%b%b", yn, yp, yc, yn, yp, yc);
          #1 data = 1;
          #1 drive = 0;
          #1 data = 0; drive = 1;
        end
      endmodule"#;
    assert_eq!(
        display(source, true),
        [
            "Pu0 Pu0 Pu0 000",
            "Pu1 Pu1 Pu1 111",
            "St0 St0 St0 000",
            "St1 St1 St1 111"
        ]
    );
}

/// A conducting NMOS passes the resolved drive of its input (28.13).
/// Only the strength changes, and only the output is monitored.
#[test]
fn strength_format_nmos_follows_input_strength_changes() {
    let source = r#"`timescale 1ns/1ns
      module Top;
        reg en;
        wire n, y;
        bufif1 (weak0, weak1) (n, 1'b0, 1'b1);
        bufif1 (n, 1'b0, en);
        nmos (y, n, 1'b1);
        initial begin
          en = 0;
          $monitor("%b %v", y, y);
          #1 en = 1;
          #1 en = 0;
        end
      endmodule"#;
    assert_eq!(display(source, true), ["0 We0", "0 St0", "0 We0"]);
}

/// Resolve an overlapping bit against its own attenuated lane. An
/// ascending, nonzero input range still feeds the rightmost gate first.
#[test]
fn strength_format_resistive_array_preserves_input_ranges() {
    let source = r#"`timescale 1ns/1ns
      module Top;
        wire [5:8] i;
        wire [3:0] o;
        assign (pull1, weak0) i = 4'b1010;
        rnmos sw[3:0](o, i, 1'b1);
        assign (weak1, weak0) o[1] = 1'b0;
        initial #1 $display("%v %v %v %v %b", o[3], o[2], o[1], o[0], o);
      endmodule"#;
    assert_eq!(display(source, true), ["We1 Me0 WeX Me0 10x0"]);
}

/// A MOS array reads the strengths of the selected input bits.
#[test]
fn strength_format_mos_array_reads_part_selects() {
    let source = r#"`timescale 1ns/1ns
      module Top;
        wire [3:0] n;
        wire [4:7] a;
        wire [1:0] y, z, mixed;
        reg d;
        assign (weak0, weak1) n = '1;
        assign (weak0, pull1) a = 4'b0100;
        nmos sw[1:0](y, n[1:0], 1'b1);
        nmos other[1:0](z, a[5:6], 1'b1);
        assign (pull0,pull1) y = '0;
        nmos mix[1:0](mixed, {d,n[0]}, 1'b1);
        initial begin
          d = 1;
          #1 $display("%b %v %v %v %v %v %v",y,y[1],y[0],z[1],z[0],mixed[1],mixed[0]);
        end
      endmodule"#;
    for four in [false, true] {
        assert_eq!(display(source, four), ["00 Pu0 Pu0 Pu1 We0 St1 We1"]);
    }
}

/// An implicit one-bit input assignment takes the low bit of the
/// rounded integer, including on a switch control (4.9.6, 6.12.1).
#[test]
fn scalar_primitive_inputs_use_assignment_conversion() {
    let source = r#"`timescale 1ns/1ns
      module Top;
        logic [1:0] a;
        real data, ctrl;
        wire b, y, z, n, p, c;
        buf (b, a[1:0]);
        and (y, 1, a, 2'b01);
        not (z, data);
        bufif0 (n, data, ctrl);
        pmos (p, data, ctrl);
        cmos (c, data, ctrl, 2.49);
        initial begin
          a = 2'b10; data = 2.49; ctrl = 2.49;
          #1 $display("%b", {b,y,z,n,p,c});
          a = 2'b01; data = 2.5;
          #1 $display("%b", {b,y,z,n,p,c});
          data = -1.5;
          #1 $display("%b", {b,y,z,n,p,c});
        end
      endmodule"#;
    for state in [false, true] {
        assert_eq!(display(source, state), ["001000", "110111", "111000"]);
    }
}

#[test]
fn scalar_mos_wide_input_has_implicit_net_strength() {
    let source = r#"`timescale 1ns/1ns
      module Top;
        wire [1:0] data;
        wire direct, converted;
        assign (weak0, weak1) data = 2'b01;
        nmos (direct, data[0], 1'b1);
        nmos (converted, data, 1'b1);
        initial #1 $display("%v %v", direct, converted);
      endmodule"#;
    for state in [false, true] {
        assert_eq!(display(source, state), ["We1 St1"]);
    }
}

#[test]
fn scalar_mos_concatenations_preserve_the_drive_in_every_instance() {
    let source = r#"`timescale 1ns/1ns
      module Top;
        wire n, x, y;
        wire [1:0] z;
        assign (weak0, weak1) n = 1'b1;
        nmos direct(x, n, 1'b1);
        nmos single(y, {n}, 1'b1);
        nmos replicated[1:0](z, {{n}}, 1'b1);
        assign (pull0, pull1) x = 1'b0;
        assign (pull0, pull1) y = 1'b0;
        assign (pull0, pull1) z = 2'b00;
        initial #1 $display("%b%b%b %v %v %v %v", x, y, z, x, y, z[1], z[0]);
      endmodule"#;
    for state in [false, true] {
        assert_eq!(display(source, state), ["0000 Pu0 Pu0 Pu0 Pu0"]);
    }
}

#[test]
fn mos_array_keeps_weak_drives_beside_expression_inputs() {
    let source = r#"`timescale 1ns/1ns
      module Top;
        wire n;
        reg d;
        wire [3:0] y;
        assign (weak1,weak0) n = 1'b1;
        nmos sw[3:0](y, {1'b1, n, {~d,n}}, 1'b1);
        assign (pull0,pull1) y = '0;
        initial begin
          d = 0;
          #1 $display("%b %v %v",y,y[1],y[0]);
        end
      endmodule"#;
    for four in [false, true] {
        assert_eq!(display(source, four), ["1010 St1 Pu0"]);
    }
}

/// The scheduled strength changes even when the logic stays X (L to H),
/// or stays zero (strong to pull). A pulse shorter than the gate delay
/// cannot release the active driver.
#[test]
fn strength_format_delayed_gates() {
    let source = r#"`timescale 1ns/1ns
      module Top;
        reg en, d;
        wire x, y;
        supply1 vdd;
        supply0 gnd;
        nmos #2 (x, gnd, en);
        pmos #2 (x, vdd, en);
        bufif1 (pull0, pull1) #2 (y, d, en);
        bufif0 #2 (y, d, en);
        initial begin
          d = 0; en = 0; #3 $display("%b %v %v", x, x, y);
          en = 1; #1 $display("%b %v %v", x, x, y);
          #2 $display("%b %v %v", x, x, y);
          en = 0; #1 en = 1;
          #3 $display("%b %v %v", x, x, y);
          en = 1'bx; #3 $display("%b %v %v", x, x, y);
          d = 1; #3 $display("%b %v %v", x, x, y);
        end
      endmodule"#;
    assert_eq!(
        display(source, true),
        [
            "1 St1 St0",
            "1 St1 St0",
            "0 St0 Pu0",
            "0 St0 Pu0",
            "x StX StL",
            "x StX StH"
        ]
    );
}

#[test]
fn strength_format_delayed_gates_on_switch() {
    let source = r#"`timescale 1ns/1ns
      module Top;
        reg [1:0] en;
        wire [1:0] a;
        wire b;
        tran (b, a[1]);
        pullup (weak1) (b);
        bufif1 #2 g[1:0](a, 2'b00, en);
        initial begin
          en = 0; #3 $display("%v %v %v", a[0], a[1], b);
          en = 3; #1 en = 2;
          #3 $display("%v %v %v", a[0], a[1], b);
          en = 0; #3 $display("%v %v %v", a[0], a[1], b);
        end
      endmodule"#;
    for state in [true, false] {
        assert_eq!(
            display(source, state),
            ["HiZ We1 We1", "HiZ St0 St0", "HiZ We1 We1"]
        );
    }
}

/// Overlapping inout connections form one component. A weaker driver
/// remains visible after a stronger driver on another terminal releases.
#[test]
fn strength_format_passive_inout_links() {
    let source = r#"`timescale 1ns/1ns
      module Link(inout [2:3] p);
        tran (p[2], p[3]);
      endmodule
      module Pair(inout x, y);
        tran (x, y);
      endmodule
      module Top;
        tri [5:2] v;
        wire q;
        Link s(v[3:2]), t(v[4:3]);
        Pair u(v[4], v[5]), w(q, v[4]);
        reg a, b;
        assign (weak0, weak1) q = a ? 1'b0 : 1'bz;
        assign v[5] = b ? 1'b1 : 1'bz;
        initial begin
          a = 1; b = 0; #1 $display("%b %v %v", v, q, v[5]);
          b = 1; #1 $display("%b %v %v", v, q, v[5]);
          a = 0; #1 $display("%b %v %v", v, q, v[5]);
          b = 0; #1 $display("%b %v %v", v, q, v[5]);
        end
      endmodule"#;
    assert_eq!(
        display(source, true),
        [
            "0000 We0 We0",
            "1111 St1 St1",
            "1111 St1 St1",
            "zzzz HiZ HiZ"
        ]
    );
}

#[test]
fn strength_format_passive_inout_instance_array() {
    let source = r#"`timescale 1ns/1ns
      module Pair(inout x, y);
        tran (x, y);
      endmodule
      module Top;
        wire [1:0] a, b;
        Pair u[1:0](a,b);
        assign a[1] = 1'b1;
        assign b[0] = 1'b0;
        initial #1 $display("%b %b", a, b);
      endmodule"#;
    assert_eq!(display(source, true), ["10 10"]);
}

#[test]
fn strength_format_passive_inout_supply_suppresses_an_incoming_drive() {
    let source = r#"`timescale 1ns/1ns
      module Pair(inout x, y);
        tran (x, y);
      endmodule
      module Top;
        wire a, b, c;
        Pair u(a,b), v(b,c);
        bit enable;
        assign a = 1'b1;
        assign (supply0, supply1) b = enable ? 1'b0 : 1'bz;
        initial begin
          enable = 1; #1 $display("%v %v %v", a, b, c);
          enable = 0; #1 $display("%v %v %v", a, b, c);
        end
      endmodule"#;
    assert_eq!(display(source, true), ["StX Su0 St0", "St1 St1 St1"]);
}

#[test]
fn strength_format_passive_inout_links_with_aliased_constants() {
    let source = r#"`timescale 1ns/1ns
      module Link(inout [0:1] p);
        tran (p[0], p[1]);
      endmodule
      module Top;
        wire [7:4] a;
        Link s({a[4],a[6]}), t({a[5],a[6]}), u({a[4],a[4]});
        assign a[4] = 1;
        assign a[7] = 0;
        initial #1 $display("%b", a);
      endmodule"#;
    assert_eq!(display(source, true), ["0111"]);
}

#[test]
fn shared_variable_output_drives_the_whole_packed_value() {
    // The typed output is a variable (23.2.2.3). Even its unassigned
    // member drives the wire through the port assignment (23.3.3.2).
    let source = r#"`timescale 1ns/1ns
      typedef struct packed { logic b; } leaf_t;
      typedef struct packed { leaf_t b1, b2; } pair_t;
      module Source(input logic d, output pair_t y);
        assign y.b1.b = d;
      endmodule
      module Top;
        logic d;
        wire pair_t bus;
        Source source(d, bus);
        assign bus.b2.b = 1'b0;
        initial begin
          d = 1; #1 $display("%b", bus);
          d = 0; #1 $display("%b", bus);
        end
      endmodule"#;
    assert_eq!(display(source, true), ["1x", "0x"]);
    assert_eq!(display(source, false), ["10", "00"]);
}

#[test]
fn shared_variable_output_only_drives_outward() {
    let source = r#"`timescale 1ns/1ns
      module Source(output logic y, output wire seen);
        assign y = 1'b1;
        assign seen = y;
      endmodule
      module Top;
        wire y, seen;
        Source source(y, seen);
        assign y = 1'b0;
        initial #1 $display("%b %v %b", y, y, seen);
      endmodule"#;
    assert_eq!(display(source, true), ["x StX 1"]);
}

/// What the resolution does not cover keeps the single-driver rule.
#[test]
fn other_drivers_stay_rejected() {
    for (source, diagnostic) in [
        (r#"module Top; initial $display("%v", 1'b0); endmodule"#, "scalar reference"),
        // An unresolved net has one driver (6.6.2).
        (
            "module Top(input logic a, b, output uwire y); assign y = a; assign y = b; endmodule",
            "multiple net drivers",
        ),
        // Impedance is lost through arithmetic. Splitting that expression
        // would make a released driver out of an unknown result.
        (
            "module Top(input logic a, output wire y); assign y = a & 1'bz; assign y = 1; endmodule",
            "multiple net drivers",
        ),
        // Wired logic with drive strengths (28.12.4) is not modelled.
        (
            "module Top(input logic a, b, output wand y); assign (pull1, pull0) y = a; assign y = b; endmodule",
            "multiple net drivers",
        ),
        // Splitting a gate must not duplicate calls.
        (
            "module Top(input logic a, b, e, output wire y);
             function logic f(input logic d); return d; endfunction
             notif1 (y, f(a), e); assign y=b; endmodule",
            "multiple net drivers",
        ),
        // One assignment that drives a bit twice.
        (
            "module Top(output wire [7:0] q); assign {q[7:0], q[3:0]} = 12'habc; endmodule",
            "multiple net drivers",
        ),
        // A variable has one continuous driver (6.5).
        (
            "module Top(input logic a, b, output logic y); assign y = a; assign y = b; endmodule",
            "multiple variable drivers",
        ),
        // An unresolved net keeps the single-driver rule across ports.
        (
            "module Source(output wire y); assign y = 1'b1; endmodule
             module Top(output uwire y); Source first(y), second(y); endmodule",
            "multiple net drivers",
        ),
        // Hierarchical assignments must not replace the port resolution.
        (
            "module Source(output wire y); assign y = 1'b1; endmodule
             module Top(output wire y); Source first(y), second(y); assign first.y=0; endmodule",
            "hierarchical drive of shared port",
        ),
        // An output variable counts as a driver of an unresolved net.
        (
            "module Source(output logic y); assign y = 1'b1; endmodule
             module Top(input logic a, output uwire y); Source source(.y(y)); assign y = a; endmodule",
            "multiple net drivers",
        ),
    ] {
        let error = Simulation::from_sv_sources(vec![(source, Path::new("drivers.sv"))], "Top")
            .build()
            .err()
            .map(|error| error.to_string())
            .unwrap_or_default();
        assert!(error.contains(diagnostic), "{source}: {error}");
    }
}

/// A continuous driver on a `trireg` must evaluate its RHS once per update even
/// when lowered with separate visible and raw charge-storage paths, both for
/// inlined and out-of-line calls and for partial bit-select drivers.
#[test]
fn trireg_continuous_driver_evaluates_effectful_rhs_once() {
    let stateful_source = r#"`timescale 1ns/1ns
      module Top;
        int count;
        logic en = 1'b0;
        trireg [7:0] q;
        function automatic logic [7:0] next_val(input logic enable);
          count = count + 1;
          return enable ? count[7:0] : 8'bz;
        endfunction
        assign q = next_val(en);
        initial begin
          int c0, c1, c2;
          logic [7:0] v1, v2;
          #1;
          c0 = count;
          en = 1'b1;
          #1;
          c1 = count;
          v1 = q;
          en = 1'b0;
          #1;
          c2 = count;
          v2 = q;
          $display("dc1=%0d dc2=%0d match=%0d nonzero=%0d", c1 - c0, c2 - c1, v1 === v2, v1 === c1[7:0]);
        end
      endmodule"#;

    let observed_write_source = r#"`timescale 1ns/1ns
      module Top;
        logic d = 1'b0;
        logic side;
        trireg q;
        function automatic logic record(input logic x);
          side = !x;
          return x;
        endfunction
        assign q = record(d);
        initial begin
          #1;
          $display("t1:%b:%b", q, side);
          d = 1'b1;
          #1;
          $display("t2:%b:%b", q, side);
          d = 1'bz;
          #1;
          $display("t3:%b:%b", q, side);
        end
      endmodule"#;

    let partial_source = r#"`timescale 1ns/1ns
      module Top;
        int c0;
        int c1;
        logic [1:0] d = 2'b00;
        trireg [1:0] q;
        function automatic logic f0(input logic v);
          c0 = c0 + 1;
          return v;
        endfunction
        function automatic logic f1(input logic v);
          c1 = c1 + 1;
          return v;
        endfunction
        assign q[0] = f0(d[0]);
        assign q[1] = f1(d[1]);
        initial begin
          int b0, b1;
          #1;
          b0 = c0;
          b1 = c1;
          d = 2'b10;
          #1;
          $display("a:%b:%0d:%0d", q, c0 - b0, c1 - b1);
          d = 2'b11;
          #1;
          $display("b:%b", q);
          d = 2'bz0;
          #1;
          $display("c:%b", q);
        end
      endmodule"#;

    let display_call_source = r#"`timescale 1ns/1ns
      module Top(output logic q1, q2, q3);
        logic d = 1'b0;
        trireg q;
        function automatic logic log_drive(input logic x);
          $display("drv:%b", x);
          return x;
        endfunction
        assign q = log_drive(d);
        initial begin
          #1;
          q1 = q;
          d = 1'b1;
          #1;
          q2 = q;
          d = 1'bz;
          #1;
          q3 = q;
        end
      endmodule"#;

    let partial_observed_source = r#"`timescale 1ns/1ns
      module Top;
        logic [1:0] d = 2'b00;
        logic s0, s1;
        trireg [1:0] q;
        function automatic logic f0(input logic v);
          s0 = !v;
          return v;
        endfunction
        function automatic logic f1(input logic v);
          s1 = !v;
          return v;
        endfunction
        assign q[0] = f0(d[0]);
        assign q[1] = f1(d[1]);
        initial begin
          #1;
          d = 2'b10;
          #1;
          $display("a:%b:%b:%b", q, s0, s1);
          d = 2'b11;
          #1;
          $display("b:%b:%b:%b", q, s0, s1);
          d = 2'bz0;
          #1;
          $display("c:%b", q);
        end
      endmodule"#;

    let run = |source: &str,
               four_state: bool,
               out_of_line: bool,
               backend: &str,
               outputs: &[&str]|
     -> (Vec<String>, Vec<(BigUint, BigUint)>) {
        let builder =
            Simulation::from_sv_sources(vec![(source, Path::new("trireg_call.sv"))], "Top")
                .four_state(four_state);
        let builder = if out_of_line {
            builder.force_out_of_line_calls()
        } else {
            builder
        };
        macro_rules! finish {
            ($sim:expr) => {{
                let mut sim = $sim.unwrap();
                sim.run_until(100).unwrap();
                let values = outputs
                    .iter()
                    .map(|name| {
                        let sig = sim.signal(name);
                        sim.get_four_state(sig)
                    })
                    .collect();
                let lines = sim
                    .drain_runtime_events()
                    .into_iter()
                    .filter_map(|event| match event {
                        celox::RuntimeEvent::Display { message } => {
                            Some(String::from_utf8_lossy(&message).into_owned())
                        }
                        _ => None,
                    })
                    .collect();
                (lines, values)
            }};
        }
        match backend {
            "interpreter" => finish!(builder.build_interpreter()),
            "cranelift" => finish!(builder.build()),
            "wasm" => finish!(builder.build_wasm()),
            #[cfg(target_arch = "x86_64")]
            "native" => finish!(builder.build_native()),
            other => unreachable!("{other}"),
        }
    };

    // Stateful self-incrementing counters in continuous calls run on the
    // timed-direct interpreter; verify each update invokes the RHS once and
    // stores the exact driven value into charge retention.
    for out_of_line in [false, true] {
        assert_eq!(
            run(stateful_source, true, out_of_line, "interpreter", &[]).0,
            ["dc1=1 dc2=1 match=1 nonzero=1"],
            "stateful trireg, out_of_line={out_of_line}"
        );
        assert_eq!(
            run(partial_source, true, out_of_line, "interpreter", &[]).0,
            ["a:10:0:1", "b:11", "c:10"],
            "partial trireg 4-state, out_of_line={out_of_line}"
        );
        assert_eq!(
            run(partial_source, false, out_of_line, "interpreter", &[]).0,
            ["a:10:0:1", "b:11", "c:00"],
            "partial trireg 2-state, out_of_line={out_of_line}"
        );
    }

    let mut backends = vec!["interpreter", "cranelift", "wasm"];
    if cfg!(target_arch = "x86_64") {
        backends.push("native");
    }
    for &backend in &backends {
        for out_of_line in [false, true] {
            assert_eq!(
                run(observed_write_source, true, out_of_line, backend, &[]).0,
                ["t1:0:1", "t2:1:0", "t3:1:x"],
                "observed write trireg, backend={backend}, out_of_line={out_of_line}"
            );
            let (lines, values) = run(
                display_call_source,
                true,
                out_of_line,
                backend,
                &["q1", "q2", "q3"],
            );
            assert_eq!(
                lines,
                ["drv:0", "drv:1", "drv:z"],
                "display call trireg lines, backend={backend}, out_of_line={out_of_line}"
            );
            assert_eq!(
                values,
                vec![
                    (0u8.into(), 0u8.into()),
                    (1u8.into(), 0u8.into()),
                    (1u8.into(), 0u8.into()),
                ],
                "display call trireg values, backend={backend}, out_of_line={out_of_line}"
            );
            assert_eq!(
                run(partial_observed_source, true, out_of_line, backend, &[]).0,
                ["a:10:1:0", "b:11:0:0", "c:10"],
                "partial observed trireg 4-state, backend={backend}, out_of_line={out_of_line}"
            );
            assert_eq!(
                run(partial_observed_source, false, out_of_line, backend, &[]).0,
                ["a:10:1:0", "b:11:0:0", "c:00"],
                "partial observed trireg 2-state, backend={backend}, out_of_line={out_of_line}"
            );
        }
    }
}
