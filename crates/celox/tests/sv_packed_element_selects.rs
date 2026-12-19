//! An element of a packed array selected by a variable index lies at the
//! index times the element width (IEEE 1800-2023 7.4.5). The width may be
//! declared with a constant system function such as `$clog2`, which is a
//! constant of the declaration, not a call the select makes.
use celox::Simulation;
use std::path::Path;

/// Runs `source`, whose `initial` blocks print lines, and returns them.
fn display(source: &str, four_state: bool) -> Vec<String> {
    let mut sim =
        Simulation::from_sv_sources(vec![(source, Path::new("element_selects.sv"))], "Top")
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
fn selects_elements_whose_width_calls_a_constant_function() {
    let source = r#"
    `timescale 1ns/1ns
    module Top #(parameter int N = 512, parameter int THREADS = 2);
      logic [THREADS-1:0][$clog2(N)-1:0] a, comb_written, ff_written;
      logic [0:0][$clog2(N)-1:0] single;
      logic tid;
      logic clk = 0;
      logic [$clog2(N)-1:0] continuous, procedural, clocked, one;
      assign continuous = a[tid];
      assign one = single[tid];
      always_comb procedural = a[tid];
      always @(posedge clk) clocked <= a[tid];
      always_comb begin
        comb_written = '0;
        comb_written[tid] = 9'h0aa;
      end
      always @(posedge clk) ff_written[tid] <= 9'h0aa;
      initial begin
        a = '0;
        a[1] = 9'h155;
        a[0] = 9'h003;
        single = 9'h1fe;
        ff_written = '0;
        tid = 1;
        #1 clk = 1;
        #1 $display("%h %h %h %h %h", continuous, procedural, clocked, comb_written, ff_written);
        tid = 0;
        clk = 0;
        #1 clk = 1;
        #1 $display("%h %h %h %h %h one=%h", continuous, procedural, clocked, comb_written,
                    ff_written, one);
      end
    endmodule
    "#;
    for four_state in [false, true] {
        assert_eq!(
            display(source, four_state),
            ["155 155 155 15400 15400", "003 003 003 000aa 154aa one=1fe"],
            "four-state {four_state}"
        );
    }
}

// A case comparison sees the missing lanes of a logic expression before
// conversion to two-state storage (IEEE 1800-2023 11.5.1, 11.4.5). A
// selection of a bit vector has a two-state type even in that context.
#[test]
fn case_equality_observes_missing_lanes_before_storage() {
    let source = r#"
    module Top;
      logic [3:3] a;
      bit [3:3] b;
      integer i, j;
      bit [1:0] stored;
      initial begin
        a = 1;
        b = 1;
        i = 3;
        j = 2;
        stored = a[i -: 2];
        $display("dynamic %b%b%b%b", a[i -: 2] === 2'b1x,
                 a[j +: 2] !== 2'b10, a[i +: 2] === 2'bx1,
                 3'b01x === {1'b0, a[j +: 2]});
        $display("constant %b%b%b%b", a[3 -: 2] === 2'b1x,
                 a[2 +: 2] !== 2'b10, a[3 +: 2] === 2'bx1,
                 a[5 +: 2] === 2'bxx);
        $display("bit %b%b%b%b", b[i -: 2] === 2'b10, b[3 -: 2] !== 2'b1x,
                 stored === 2'b10, stored !== 2'b1x);
        $display("single %b%b%b%b", a[j] === 1'bx, 1'b0 !== a[j],
                 b[j] === 1'b0, a[i] === 1'b1);
        $display("unknown %b%b%b%b", $isunknown(a[j]), $isunknown(a[2]),
                 !$isunknown(b[j]), !$isunknown(b[2]));
      end
    endmodule
    "#;
    let expected = [
        "dynamic 1111",
        "constant 1111",
        "bit 1111",
        "single 1111",
        "unknown 1111",
    ];
    for four_state in [false, true] {
        let build = || {
            Simulation::from_sv_sources(vec![(source, Path::new("exact_select.sv"))], "Top")
                .four_state(four_state)
        };
        macro_rules! check {
            ($method:ident) => {{
                let mut sim = build().$method().unwrap();
                sim.run_until(100).unwrap();
                let actual = sim
                    .drain_runtime_events()
                    .into_iter()
                    .filter_map(|event| match event {
                        celox::RuntimeEvent::Display { message } => {
                            Some(String::from_utf8(message).unwrap())
                        }
                        _ => None,
                    })
                    .collect::<Vec<_>>();
                assert_eq!(
                    actual,
                    expected,
                    "{} four-state {four_state}",
                    stringify!($method)
                );
            }};
        }
        check!(build_interpreter);
        check!(build_tiered);
        check!(build_native);
    }
}
