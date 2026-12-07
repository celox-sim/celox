//! Path-specific bindings in the default configuration library (IEEE 1800-2023 33.4).
use std::path::Path;

fn initial_displays(sim: &mut celox::Simulation) -> Vec<String> {
    sim.run_until(0).unwrap();
    let mut found: Vec<_> = sim
        .drain_runtime_events()
        .into_iter()
        .filter_map(|event| match event {
            celox::RuntimeEvent::Display { message } => Some(String::from_utf8(message).unwrap()),
            _ => None,
        })
        .collect();
    found.sort();
    found
}

#[test]
fn configuration_binds_a_child_of_one_shared_parent_before_its_arguments() {
    let design = r#"
        module Leaf #(parameter int Initial=1)(output int value);
            assign value = Initial;
        endmodule
        module Ordinary #(parameter int A=1)(output int a);
            assign a = A+A;
        endmodule
        module Selected #(parameter int B=1)(output int b);
            assign b = B+B+B;
        endmodule
        module Shared #(parameter int N=4)(output int x, y);
            Leaf #(N) first(x), second(y);
        endmodule
        module Top(output int a,b,c,d, observation);
            Shared #(5) left(a,b), right(c,d);
            assign observation = left.second.b + right.second.a;
        endmodule
    "#;
    for rules in [
        "cell Leaf use work.Ordinary; instance Top.left.second use Selected;",
        "instance Top.left.second use work.Selected; cell Leaf use Ordinary;",
    ] {
        let config = format!("config Run; design Top; {rules} endconfig");
        let mut sim = celox::Simulator::from_sv_sources(
            vec![
                (design, Path::new("design.sv")),
                (&config, Path::new("select.sv")),
            ],
            "Run:config",
        )
        .build_interpreter()
        .unwrap();
        sim.eval_comb().unwrap();
        for (output, expected) in [
            ("a", 10u8),
            ("b", 15),
            ("c", 10),
            ("d", 10),
            ("observation", 25),
        ] {
            assert_eq!(
                sim.get(sim.signal(output)),
                expected.into(),
                "{output} under {rules}"
            );
        }
    }
}

#[test]
fn configuration_descends_into_the_bound_parent_and_preserves_instance_paths() {
    let source = r#"
        module Red; initial $display("%m red"); endmodule
        module Blue; initial $display("%m blue"); endmodule
        module Old; Red old_child(); endmodule
        module New; Red new_child(); endmodule
        module Top; Old left(), right(); endmodule
        module Other; Top nested(); endmodule
        config Run;
            design Top Other;
            instance Top.left.new_child use Blue;
            instance Top.left use New;
        endconfig
    "#;
    let mut sim =
        celox::Simulation::from_sv_sources(vec![(source, Path::new("paths.sv"))], "Run:config")
            .build()
            .unwrap();
    let found = initial_displays(&mut sim);
    assert_eq!(
        found,
        [
            "Other.nested.left.old_child red",
            "Other.nested.right.old_child red",
            "Top.left.new_child blue",
            "Top.right.old_child red"
        ]
    );
}

#[test]
fn configuration_preserves_parameterized_types_and_constructors_in_parent_instances() {
    let source = r#"
        module A(output bit mark); assign mark=0; endmodule
        module B(output bit mark); assign mark=1; endmodule
        module Shared #(parameter type T=byte)(output bit mark);
            class Box #(type E=int);
                E value;
                function new(E value); this.value=value; endfunction
            endclass
            Box#(T) b;
            A child(mark);
            initial begin
                b = new(T'('1));
                $display("%m %0d %0h", $bits(T), b.value);
            end
        endmodule
        module Top(output bit narrow, wide);
            Shared#(bit [3:0]) a(narrow);
            Shared#(bit [11:0]) b(wide);
        endmodule
        config Run; design Top; instance Top.a.child use B; endconfig
    "#;
    let mut sim =
        celox::Simulation::from_sv_sources(vec![(source, Path::new("types.sv"))], "Run:config")
            .build()
            .unwrap();
    let found = initial_displays(&mut sim);
    assert_eq!(found, ["Top.a 4 f", "Top.b 12 fff"]);
    assert_eq!(sim.get(sim.signal("narrow")), 1u8.into());
    assert_eq!(sim.get(sim.signal("wide")), 0u8.into());
}

#[test]
fn configuration_timescale_queries_follow_the_selected_instance() {
    let source = r#"
        `timescale 1ns / 1ps
        module A; endmodule
        `timescale 1us / 1ns
        module B; endmodule
        `timescale 1ns / 1ps
        module Shared;
            A child();
            initial $printtimescale(child);
        endmodule
        module Top; Shared left(), right(); endmodule
        package Top;
            localparam UNIT = $timeunit($root.Top.left.child);
            function automatic int other_precision(); return $timeprecision($root.Top.right.child); endfunction
        endpackage
        module Observer;
            initial $display("observed %0d %0d", $timeunit($root.Top.left.child), $timeprecision(Top.right.child));
            initial $display("package %0d %0d", Top::UNIT, Top::other_precision());
        endmodule
        config Run; design Top Observer; instance Top.left.child use B; endconfig
    "#;
    let mut sim =
        celox::Simulation::from_sv_sources(vec![(source, Path::new("scales.sv"))], "Run:config")
            .build()
            .unwrap();
    let found = initial_displays(&mut sim);
    assert_eq!(
        found,
        [
            "Time scale of (Top.left.child) is 1us / 1ns",
            "Time scale of (Top.right.child) is 1ns / 1ps",
            "observed -6 -12",
            "package -6 -12"
        ]
    );
}

#[test]
fn configuration_keeps_the_authored_top_in_absolute_references() {
    let source = r#"
        module Old; endmodule
        module New;
          int value=7;
          function automatic int add(input int n); return value+n; endfunction
        endmodule
        module Reader;
          initial #1 $display("absolute %0d %0d", $root.Top.left.value, $root.Top.left.add(2));
        endmodule
        module Top; Old left(); Reader readout(); endmodule
        config Run; design work.Top; instance Top.left use New; endconfig
    "#;
    let mut sim =
        celox::Simulation::from_sv_sources(vec![(source, Path::new("root.sv"))], "Run:config")
            .build()
            .unwrap();
    sim.run_until(0).unwrap();
    sim.run_until(sim.next_event_time().unwrap()).unwrap();
    let messages: Vec<_> = sim
        .drain_runtime_events()
        .into_iter()
        .filter_map(|event| match event {
            celox::RuntimeEvent::Display { message } => Some(String::from_utf8(message).unwrap()),
            _ => None,
        })
        .collect();
    assert_eq!(messages, ["absolute 7 9"]);
}

#[test]
fn configuration_reads_wide_array_elements_and_packed_members_in_the_parent() {
    let design = r#"
        module Child #(parameter logic [159:0] P = 0, parameter int N = 0) ();
            initial $display("%h %0d", P, N);
        endmodule
        module Top;
            typedef struct packed { logic [3:0] width; } info_t;
            parameter info_t INFO = 4'ha;
            parameter logic [159:0] A[0:0] = '{160'habcdef0000000000000000000000000000000001};
            Child u();
        endmodule
    "#;
    let config =
        "config Run; design Top; instance Top.u use #(.P(A[0]), .N(INFO.width)); endconfig";
    let mut sim = celox::Simulation::from_sv_sources(
        vec![
            (design, Path::new("design.sv")),
            (config, Path::new("config.sv")),
        ],
        "Run:config",
    )
    .build()
    .unwrap();
    assert_eq!(
        initial_displays(&mut sim),
        ["abcdef0000000000000000000000000000000001 10"]
    );
}
