//! Bind directives (IEEE 1800-2023 23.11): the instances they make are in
//! the hierarchy of their targets.
use super::*;

sv_backends! {
    /// A bound instance is a scope of each target instance: `%m` and the
    /// signal paths name it under the target, not under the module that
    /// holds the directive.
    fn bound_instances_are_scopes_of_their_targets(sim) {
        @setup {
            let source = r#"`timescale 1ns/1ns
module probe(input logic [7:0] in, output logic [7:0] out);
    assign out = in + 8'd1;
    initial #1 $display("%m %0d", out);
endmodule
module unit(input logic [7:0] x);
    logic [7:0] y;
    assign y = x * 2;
endmodule
module Top;
    unit ua(.x(8'd3));
    unit ub(.x(8'd5));
    bind unit probe d(.in(y), .out());
endmodule
"#;
        }
        @build celox::Simulation::from_sv_sources(vec![(source, Path::new("binds.sv"))], "Top");
        sim.run_until(1).unwrap();
        for (unit, value) in [("ua", 7u32), ("ub", 11)] {
            let signal = sim.child_signal(&[(unit, 0), ("d", 0)], "out");
            assert_eq!(sim.get(signal), BigUint::from(value), "{unit}");
        }
        let mut displays = sim.drain_runtime_events();
        displays.sort_by_key(|event| format!("{event:?}"));
        assert_eq!(displays, vec![
            celox::RuntimeEvent::Display { message: b"Top.ua.d 7".to_vec() },
            celox::RuntimeEvent::Display { message: b"Top.ub.d 11".to_vec() },
        ]);
    }

    /// A module may bind into itself: its bound instance drives its net
    /// output port like one it declares.
    fn modules_bind_into_themselves(sim) {
        @setup {
            let source = r#"
module Driver(output logic y);
    assign y = 1'b1;
endmodule
module Top(output wire y);
    bind Top Driver driver(.y(y));
endmodule
"#;
        }
        @build celox::Simulation::from_sv_sources(vec![(source, Path::new("binds.sv"))], "Top");
        sim.run_until(0).unwrap();
        let y = sim.signal("y");
        assert_eq!(sim.get(y), BigUint::from(1u32));
    }
}

/// A bind directive sees design element names across compilation units.
#[test]
fn binds_across_compilation_units_preserve_each_units_macros() {
    let directive = r#"`timescale 1ps/1ps
        `define PORT_VALUE 1
        module Top; unit u(); bind unit probe d(.in(x)); endmodule"#;
    let target = r#"`timescale 1ps/1ps
        `ifdef PORT_VALUE
        invalid syntax
        `endif
        module unit; int x = 7; endmodule"#;
    let probe = r#"`timescale 1ps/1ps
        module probe(input int in); initial #1 $display("%0d", in); endmodule"#;
    for reverse in [false, true] {
        let mut sources = vec![
            (directive, Path::new("bind.sv")),
            (target, Path::new("unit.sv")),
            (probe, Path::new("probe.sv")),
        ];
        if reverse {
            sources.reverse();
        }
        let mut sim = celox::Simulation::from_sv_sources(sources, "Top")
            .build()
            .unwrap();
        sim.run_until(1).unwrap();
        assert_eq!(
            sim.drain_runtime_events(),
            vec![celox::RuntimeEvent::Display {
                message: b"7".to_vec()
            }]
        );
    }
}

#[test]
fn a_foreign_bind_output_does_not_write_a_local_input_modport() {
    let target = "interface bus; logic value; modport reader(input value); endinterface
        module unit(bus.reader b, output logic result); wire driven; assign result = b.value; endmodule
        module Top(output logic result); bus i(); assign i.value=1; unit u(i,result); endmodule";
    let prefix = "bind unit probe bound(.out(";
    let offset = target.find("b.value").unwrap();
    let directive = format!(
        "{}{prefix}driven)); module probe(output wire out); assign out=0; endmodule",
        " ".repeat(offset - prefix.len())
    );
    let mut sim = celox::Simulation::from_sv_sources(
        vec![
            (target, Path::new("target.sv")),
            (&directive, Path::new("bind.sv")),
        ],
        "Top",
    )
    .build()
    .unwrap();
    sim.run_until(0).unwrap();
    assert_eq!(sim.get(sim.signal("result")), 1u8.into());
}

#[test]
fn a_bound_interface_lives_in_the_target_module_outside_its_generate_blocks() {
    let target = "interface bus; logic value; endinterface
        module unit(output wire result);
          if (1) begin : nested wire unrelated_wire_inside_the_generate_block; end
          assign b.value = 1; assign result = b.value;
        endmodule
        module Top(output wire result); unit u(result); endmodule";
    let prefix = "bind unit ";
    let offset = target.find("unrelated_wire_inside").unwrap();
    let bind = format!("{}{prefix}bus b();", " ".repeat(offset - prefix.len()));
    let mut sim = celox::Simulation::from_sv_sources(
        vec![
            (target, Path::new("target.sv")),
            (&bind, Path::new("bind.sv")),
        ],
        "Top",
    )
    .build()
    .unwrap();
    sim.run_until(0).unwrap();
    assert_eq!(sim.get(sim.signal("result")), 1u8.into());
}
