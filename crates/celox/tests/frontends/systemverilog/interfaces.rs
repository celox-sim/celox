use super::*;

// Verilator 5.052 faults internally on this generic interface relay; keep the
// generic binding regression in the Celox harness and the concrete form shared.
sv_backends! {
    fn binds_implicit_named_generic_interface_ports(sim) {
        @setup {
            let source = r#"
    interface Bus;
      logic [7:0] data;
      modport writer(output data);
      modport reader(input data);
    endinterface
    module Writer(Bus.writer iface, input logic [7:0] x);
      assign iface.data = x;
    endmodule
    module Reader(interface iface, output logic [7:0] y);
      assign y = iface.data;
    endmodule
    module Relay(Bus iface, output logic [7:0] y);
      Reader r(.iface, .y);
    endmodule
    module Top(input logic [7:0] x, output logic [7:0] y);
      Bus iface();
      Writer w(.iface, .x);
      Relay r(.iface, .y);
    endmodule
  "#;
        }
        @build Simulator::from_sv_sources(vec![(source, Path::new("implicit_generic_interface.sv"))], "Top");
        let x = sim.signal("x");
        let y = sim.signal("y");
        for value in [0u8, 0x41, 0xff] {
            sim.modify(|io| io.set(x, value)).unwrap();
            assert_eq!(u64::try_from(sim.get(y)).unwrap(), u64::from(value));
        }
    }
}

// `.*` connects each port no connection names as `.name` does (IEEE
// 1800-2023 23.3.2.4), on a module with interface ports as on any other:
// beside interface ports connected by name, and the interface ports
// themselves.
sv_backends! {
    fn wildcard_connections_beside_named_interface_ports(sim) {
        @setup {
            let source = r#"
    interface Bus;
      logic [7:0] wdata, rdata;
      modport src(output wdata, input rdata);
    endinterface
    module Leaf(input logic [7:0] din, output logic [7:0] dout, Bus.src port);
      assign port.wdata = din;
      assign dout = port.rdata;
    endmodule
    module Top(input logic [7:0] din, output logic [7:0] dout);
      Bus bus();
      assign bus.rdata = bus.wdata + 8'd1;
      Leaf leaf(.port(bus), .*);
    endmodule
  "#;
        }
        @build Simulator::from_sv_sources(vec![(source, Path::new("wildcard_beside_interface.sv"))], "Top");
        let din = sim.signal("din");
        let dout = sim.signal("dout");
        for value in [0u8, 0x21, 0xff] {
            sim.modify(|io| io.set(din, value)).unwrap();
            assert_eq!(u64::try_from(sim.get(dout)).unwrap(), u64::from(value.wrapping_add(1)));
        }
    }
    fn wildcard_connections_bind_interface_ports(sim) {
        @setup {
            let source = r#"
    interface Bus;
      logic [7:0] data;
      modport writer(output data);
      modport reader(input data);
    endinterface
    module Writer(Bus.writer bus, input logic [7:0] x);
      assign bus.data = x;
    endmodule
    module Reader(Bus.reader bus, output logic [7:0] y, output logic [7:0] z);
      assign y = bus.data;
      assign z = ~bus.data;
    endmodule
    module Top(input logic [7:0] x, output logic [7:0] y, output logic [7:0] inverted);
      Bus bus();
      Writer w(.*);
      if (1) begin : inner
        Reader r(.z(inverted), .*);
      end
    endmodule
  "#;
        }
        @build Simulator::from_sv_sources(vec![(source, Path::new("wildcard_interface.sv"))], "Top");
        let x = sim.signal("x");
        let y = sim.signal("y");
        let inverted = sim.signal("inverted");
        for value in [0u8, 0x41, 0xff] {
            sim.modify(|io| io.set(x, value)).unwrap();
            assert_eq!(u64::try_from(sim.get(y)).unwrap(), u64::from(value));
            assert_eq!(u64::try_from(sim.get(inverted)).unwrap(), u64::from(!value));
        }
    }
}

#[test]
fn wildcard_connections_need_an_interface_of_the_port_name() {
    // An interface port cannot stay unconnected (23.3.3.4), `.name()` does
    // not fall back to the wildcard, and an implicit connection cannot bind a
    // generic interface port (25.3.3).
    let interface = "interface Bus; logic [7:0] data; endinterface\n";
    for (child, instance) in [
        (
            "module Child(Bus port); endmodule",
            "Bus other(); Child child(.*);",
        ),
        (
            "module Child(Bus bus); endmodule",
            "Bus bus(); Child child(.bus(), .*);",
        ),
        (
            "module Child(interface bus); endmodule",
            "Bus bus(); Child child(.*);",
        ),
    ] {
        let source = format!("{interface}{child}\nmodule Top; {instance} endmodule");
        assert!(
            Simulator::from_sv_sources(
                vec![(source.as_str(), Path::new("wildcard_rejections.sv"))],
                "Top"
            )
            .build_cranelift()
            .is_err(),
            "{source}"
        );
    }
}

// Interface objects are not IEEE 20.7 data arrays. This opt-in compatibility
// behavior belongs to Celox's harness rather than the portable language suite.
sv_backends! {
    fn queries_interface_array_sizes_as_an_explicit_extension(sim) {
        @setup {
            let source = r#"
                interface Lane; logic value; endinterface
                module Child #(parameter N=1)(output wire [7:0] y); assign y=N; endmodule
                module Reader(Lane ports[3:2], output wire [7:0] y);
                    assign y=$size(ports);
                endmodule
                module Top(output wire [7:0] local_count, param_count, formal_count,
                    first_count, second_count, selected_count, generated_count, shadow_count, member_shadow_count,
                    output wire [1:0] generated);
                    Lane lanes[3:2]();
                    Lane matrix[1:0][4:2]();
                    localparam N=$size(lanes);
                    assign local_count=N;
                    Child #(.N($size(lanes))) c(.y(param_count));
                    Reader r(.ports(lanes), .y(formal_count));
                    assign first_count=$size(matrix,1);
                    assign second_count=$size(matrix,2);
                    assign selected_count=$size(matrix[0]);
                    for(genvar i=0;i<$size(lanes);i=i+1) begin: bits_out
                        assign generated[i]=1'b1;
                    end
                    if(1) begin: bank
                        Lane local_lanes[5:7]();
                        assign generated_count=$size(local_lanes);
                    end
                    function automatic int shadow();
                        int lanes[5];
                        return $size(lanes);
                    endfunction
                    assign shadow_count=shadow();
                    function automatic int shadow_member();
                        struct packed {logic [4:0] local_lanes;} bank;
                        return $size(bank.local_lanes);
                    endfunction
                    assign member_shadow_count=shadow_member();
                endmodule
            "#;
            let mut policy=celox::DiagnosticPolicy::default();
            policy.set("interface_array_query",celox::DiagnosticLevel::Warn);
        }
        @build Simulator::from_sv_sources(vec![(source,Path::new("interface_array_size.sv"))],"Top")
            .diagnostic_policy(policy);
        for (name,expected) in [("local_count",2u8),("param_count",2),("formal_count",2),
            ("first_count",2),("second_count",3),("selected_count",3),
            ("generated_count",3),("shadow_count",5),("member_shadow_count",5),("generated",3)] {
            assert_eq!(sim.get(sim.signal(name)),BigUint::from(expected),"{name}");
        }
        assert!(!sim.warnings().is_empty());
    }
}

#[test]
fn rejects_invalid_interface_array_selections() {
    for (selection, expected) in [
        ("lanes[4:3]", "outside its declared range"),
        ("lanes[0:1]", "reversed interface array selection"),
        (
            "lanes[1 +: 0]",
            "nonpositive interface array selection width",
        ),
        ("lanes[index +: 2]", "nonconstant interface array selection"),
        ("lanes[0][0]", "too many interface array selections"),
        ("lanes[3:1]", "interface array dimension mismatch"),
        (
            "lanes[128'h7fffffffffffffffffffffffffffffff +: 2]",
            "selection bound overflow",
        ),
    ] {
        let source = format!(
            r#"
            interface Lane;
                logic value;
                modport reader(input value);
            endinterface
            module Reader(Lane.reader ports[2], output wire y);
                assign y=ports[0].value ^ ports[1].value;
            endmodule
            module Top(input int index, output wire y);
                Lane lanes[3:0]();
                for(genvar n=0;n<4;n++) begin: g
                    assign lanes[n].value=1'b0;
                end
                Reader r(.ports({selection}),.y(y));
            endmodule
        "#
        );
        let error = Simulator::from_sv_sources(
            vec![(source.as_str(), Path::new("invalid_interface_slice.sv"))],
            "Top",
        )
        .build_interpreter()
        .expect_err(selection)
        .to_string();
        assert!(error.contains(expected), "{selection}: {error}");
    }
}

#[test]
fn rejects_interface_array_slices_in_multiple_dimensions() {
    let source = r#"
        interface Lane; logic value; endinterface
        module Reader(Lane lanes[1][1], output wire y);
            assign y=lanes[0][0].value;
        endmodule
        module Top(output wire y);
            Lane lanes[2][2]();
            Reader r(.lanes(lanes[0:0][0:0]),.y(y));
        endmodule
    "#;
    let error =
        Simulator::from_sv_sources(vec![(source, Path::new("invalid_matrix_slice.sv"))], "Top")
            .build_interpreter()
            .err()
            .unwrap()
            .to_string();
    assert!(
        error.contains("interface array slices in multiple dimensions"),
        "{error}"
    );
}

// The unindexed value-parameter shorthand is an explicit compatibility mode.
sv_backends! {
    fn unindexed_interface_array_parameters_preserve_bound_values_and_types(sim) {
        @setup {
            let source = "interface Bus #(parameter int WIDTH=8, parameter logic signed [7:0] NEG=-3);
                    logic [WIDTH-1:0] data; modport sink(input data); endinterface
                module Child(Bus.sink bus[5:4], output wire [31:0] q, n);
                    function automatic int width_value(); return bus.WIDTH; endfunction
                    localparam W=width_value();
                    assign q=W;
                    assign n=bus.NEG;
                endmodule
                module Top(output wire [31:0] q,n);
                    Bus #(13,-5) buses[5:4](); Child dut(buses,q,n);
                endmodule";
            let mut policy=celox::DiagnosticPolicy::default();
            policy.set("interface_array_parameter",celox::DiagnosticLevel::Allow);
        }
        @build Simulator::from_sv_sources(vec![(source,Path::new("array_parameter_types.sv"))],"Top").diagnostic_policy(policy);
        assert_eq!(sim.get(sim.signal("q")),BigUint::from(13u8));
        assert_eq!(sim.get(sim.signal("n")),BigUint::from(0xfffffffbu32));
    }
}

#[test]
fn interface_array_parameter_shorthand_does_not_bind_runtime_members() {
    let source = "interface Bus #(parameter WIDTH=8); logic [WIDTH-1:0] data; endinterface
        module Top(output wire [7:0] q); Bus bus[2](); assign q=bus.data; endmodule";
    let mut policy = celox::DiagnosticPolicy::default();
    policy.set("interface_array_parameter", celox::DiagnosticLevel::Allow);
    let error = Simulator::from_sv_sources(vec![(source, Path::new("array_signal.sv"))], "Top")
        .diagnostic_policy(policy)
        .build_cranelift()
        .err()
        .unwrap();
    assert!(error.to_string().contains("bus.data"), "{error}");
}

// A module with a non-ANSI header beside an interface declaration, as
// OpenPiton's `monitor`: the declarations of its header ports are in its body
// (IEEE 1800-2023 23.2.2.1), and the interface does not change them.
#[test]
fn non_ansi_modules_beside_interfaces_keep_their_ports() {
    let source = r#"
        `timescale 1ns/1ns
        interface bus_if;
            logic v;
        endinterface
        module counter(/*AUTOARG*/
            // Inputs
            clk, n
            );
            input clk;
            output integer n;
            initial n = 0;
            always @(posedge clk) n = n + 1;
        endmodule
        module Top;
            logic clk = 0;
            integer n;
            bus_if b();
            always #5 clk = ~clk;
            counter c(.clk(clk), .n(n));
            initial #32 $display("%0d", n);
        endmodule
    "#;
    for four_state in [false, true] {
        let mut sim =
            celox::Simulation::from_sv_sources(vec![(source, Path::new("non_ansi.sv"))], "Top")
                .four_state(four_state)
                .build_cranelift()
                .unwrap();
        sim.run_until(40).unwrap();
        let displayed: Vec<_> = sim
            .drain_runtime_events()
            .into_iter()
            .filter_map(|event| match event {
                celox::RuntimeEvent::Display { message } => {
                    Some(String::from_utf8(message).unwrap())
                }
                _ => None,
            })
            .collect();
        assert_eq!(displayed, ["3"], "four_state={four_state}");
    }
}

// A select of a member of an element of an interface instance array has the
// type of that member (IEEE 1800-2023 25.3), here a structure member of a
// width that differs between the two buses.
#[test]
fn selects_of_interface_array_element_members_are_typed() {
    let source = r#"
        interface Bus #(parameter DATA_SIZE = 1, parameter TAG_WIDTH = 1) ();
            typedef struct packed {
                logic [DATA_SIZE*8-1:0] data;
                logic [TAG_WIDTH-1:0] tag;
            } rsp_data_t;
            rsp_data_t rsp_data;
        endinterface
        module Top(
            input logic [21:0] first, second,
            output logic [19:0] narrowed, output logic [1:0] low, output logic top
        );
            localparam TD = 6, TS = 4;
            Bus #(.DATA_SIZE(2), .TAG_WIDTH(TD)) wide[2]();
            Bus #(.DATA_SIZE(2), .TAG_WIDTH(TS)) narrow();
            assign wide[0].rsp_data = first;
            assign wide[1].rsp_data = second;
            assign narrow.rsp_data.data = wide[0].rsp_data.data;
            assign narrow.rsp_data.tag = wide[0].rsp_data.tag[TD-1 -: TS];
            assign narrowed = narrow.rsp_data;
            assign low = wide[1].rsp_data.tag[1:0];
            assign top = wide[1].rsp_data.tag[5];
        endmodule
    "#;
    let mut sim = Simulator::from_sv_sources(vec![(source, Path::new("array_member.sv"))], "Top")
        .build_cranelift()
        .unwrap();
    let (first, second) = (sim.signal("first"), sim.signal("second"));
    sim.modify(|io| {
        io.set(first, 0x2a_bcd5u32);
        io.set(second, 0x3f_ffe2u32);
    })
    .unwrap();
    assert_eq!(sim.get(sim.signal("narrowed")), BigUint::from(0xaaf35u32));
    assert_eq!(sim.get(sim.signal("low")), BigUint::from(2u8));
    assert_eq!(sim.get(sim.signal("top")), BigUint::from(1u8));
}

// A variable of a task, a generate block or a procedure hides an array of
// interface instances of its name (IEEE 1800-2023 23.9): a member select of
// its element has the type of the variable's member, here of an ascending
// range, not that of the interface signal.
#[test]
fn variables_hide_interface_arrays_of_their_name() {
    let source = r#"
        `timescale 1ns/1ns
        interface Bus ();
            logic [7:0] data;
        endinterface
        module Top;
            typedef struct packed { logic [0:3] data; } item_t;
            Bus bus[2]();
            logic [3:0] a = 4'b1000;
            logic [1:0] t, g_out, p_out;
            assign bus[0].data = 8'h81;
            assign bus[1].data = 8'h7e;
            task automatic run(input logic [3:0] v, output logic [1:0] r);
                item_t bus [2];
                bus[0].data = v;
                bus[1].data = ~v;
                r = {bus[0].data[0], bus[1].data[0 +: 1]};
            endtask
            if (1) begin : g
                item_t bus [2];
                assign bus[0].data = a;
                assign bus[1].data = ~a;
                assign g_out = {bus[0].data[0], bus[1].data[0]};
            end
            always_comb begin : p
                item_t bus [2];
                bus[0].data = a;
                bus[1].data = ~a;
                p_out = {bus[0].data[0], bus[1].data[0]};
            end
            initial begin
                #1 run(a, t);
                $display("%b %b %b %b%b", t, g_out, p_out, bus[0].data[0], bus[1].data[0]);
            end
        endmodule
    "#;
    let mut sim =
        celox::Simulation::from_sv_sources(vec![(source, Path::new("hidden_array.sv"))], "Top")
            .build_cranelift()
            .unwrap();
    sim.run_until(10).unwrap();
    let displayed: Vec<_> = sim
        .drain_runtime_events()
        .into_iter()
        .filter_map(|event| match event {
            celox::RuntimeEvent::Display { message } => Some(String::from_utf8(message).unwrap()),
            _ => None,
        })
        .collect();
    assert_eq!(displayed, ["10 10 10 10"]);
}

sv_backends! {
    // A task declared in an interface is called through the instance or a
    // port, also through an imported modport task (IEEE 1800-2023 25.7),
    // and its timing controls wait on the interface's signals.
    fn interface_tasks_wait_on_interface_signals(sim) {
        @setup {
            let source = r#"`timescale 1ns/1ns
            interface bus_if(input logic clk);
              logic [7:0] data;
              logic valid;
              task automatic send(input logic [7:0] value);
                @(posedge clk);
                data <= value;
                valid <= 1'b1;
                @(posedge clk);
                valid <= 1'b0;
              endtask
              task get(output logic [7:0] value);
                do @(posedge clk); while (!valid);
                value = data;
              endtask
              modport drv(output data, output valid, import send);
            endinterface
            module Driver(bus_if.drv b);
              initial begin
                b.send(8'h11);
                b.send(8'h22);
              end
            endmodule
            module Top(output logic [7:0] got, seen, output int got_at);
              logic clk = 0;
              always #5 clk = ~clk;
              bus_if bus(.clk(clk));
              bus_if loop(.clk(clk));
              Driver d(.b(bus));
              always @(posedge clk) if (bus.valid) seen <= bus.data;
              initial begin
                loop.valid = 0;
                fork
                  begin loop.send(8'h5a); loop.send(8'h3c); end
                  begin loop.get(got); got_at = $time; end
                join
              end
            endmodule"#;
        }
        @build celox::Simulation::from_sv_sources(vec![(source, Path::new("interface_tasks.sv"))], "Top");
        sim.run_until(60).unwrap();
        assert_eq!(sim.get(sim.signal("got")), BigUint::from(0x5au8));
        assert_eq!(sim.get(sim.signal("got_at")), BigUint::from(15u8));
        assert_eq!(sim.get(sim.signal("seen")), BigUint::from(0x22u8));
    }
}

sv_backends! {
    // The element types of the container formals of an interface function
    // are those of the instance it is called through (IEEE 1800-2023 25.7,
    // 7.6): through an instance, with named arguments, an instance of other
    // parameter values, an output formal, and an imported modport function
    // through a port, also where the caller declares a constant of the
    // parameter's name (Verilator: cf12 80 1000 2).
    fn interface_container_formals_take_instance_parameters(sim) {
        @setup {
            let source = r#"`timescale 1ns/1ns
            interface Bus #(parameter DW = 32);
              logic [DW-1:0] base;
              function automatic logic [DW-1:0] sum(input logic [DW-1:0] data [], input logic [DW/8-1:0] strb []);
                return base + data[data.size() - 1] + DW'(data.size() * 10 + strb.size()) + DW'(strb[0]);
              endfunction
              function automatic void fill(output logic [DW-1:0] data []);
                data = new[2];
                data[1] = base;
              endfunction
              modport rd(input base, import sum);
            endinterface
            module User(Bus.rd b, output logic [7:0] y);
              logic [7:0] bytes [];
              logic [0:0] strb [];
              initial begin
                #1;
                bytes = new[2];
                bytes[1] = 8'h5a;
                strb = new[1];
                strb[0] = 1'b1;
                y = b.sum(.strb(strb), .data(bytes));
              end
            endmodule
            module Top(output logic [15:0] wide, output logic [7:0] narrow, output logic [15:0] back, output int back_size);
              localparam DW = 4;
              Bus #(.DW(16)) wide_bus();
              Bus #(.DW(8)) narrow_bus();
              assign wide_bus.base = 16'h1000;
              assign narrow_bus.base = 8'h10;
              User u(.b(narrow_bus), .y(narrow));
              logic [15:0] blob [];
              logic [1:0] wstrb [];
              logic [15:0] got [];
              initial begin
                #1;
                blob = new[3];
                blob[2] = 16'hbeef;
                wstrb = new[2];
                wstrb[0] = 2'b11;
                wstrb[1] = 2'b01;
                wide = wide_bus.sum(.data(blob), .strb(wstrb));
                wide_bus.fill(got);
                back = got[1];
                back_size = got.size();
              end
            endmodule"#;
        }
        @build celox::Simulation::from_sv_sources(vec![(source, Path::new("interface_container_formals.sv"))], "Top");
        sim.run_until(2).unwrap();
        assert_eq!(sim.get(sim.signal("wide")), BigUint::from(0xcf12u16));
        assert_eq!(sim.get(sim.signal("narrow")), BigUint::from(0x80u8));
        assert_eq!(sim.get(sim.signal("back")), BigUint::from(0x1000u16));
        assert_eq!(sim.get(sim.signal("back_size")), BigUint::from(2u8));
    }
}

sv_backends! {
    // A module instantiates an interface with ports and connects members of
    // its own interface port, which has no modport, to them (IEEE 1800-2023
    // 25.3): the interface's port directions tell which connections write
    // the members, as a bus functional model's agent wires its driver.
    fn interface_instances_connect_members_of_interface_ports(sim) {
        @setup {
            let source = r#"`timescale 1ns/1ns
            interface bus_if(input logic clk);
              logic [7:0] data;
              logic valid;
            endinterface
            interface drv_bfm(input logic clk, output logic [7:0] data, output logic valid);
              task drive(input logic [7:0] v);
                @(posedge clk); data <= v; valid <= 1;
              endtask
            endinterface
            module agent(bus_if intf);
              drv_bfm drv(.clk(intf.clk), .data(intf.data), .valid(intf.valid));
              initial drv.drive(8'h5a);
            endmodule
            module Top(output logic [7:0] data, output logic valid);
              logic clk = 0;
              always #5 clk = ~clk;
              bus_if intf(.clk(clk));
              agent a(.intf(intf));
              assign data = intf.data;
              assign valid = intf.valid;
            endmodule"#;
        }
        @build celox::Simulation::from_sv_sources(vec![(source, Path::new("interface_instance_ports.sv"))], "Top");
        sim.run_until(30).unwrap();
        assert_eq!(sim.get(sim.signal("data")), BigUint::from(0x5au8));
        assert_eq!(sim.get(sim.signal("valid")), BigUint::from(1u8));
    }
}

// With one compilation unit per source (3.12.1), the two next functions
// and their counters belong to different units, also through a modport.
sv_backends! {
    fn interface_calls_retain_their_compilation_unit(sim) {
        @setup {
            let link = r#"`timescale 1ns/1ns
int count = 40;
function automatic int next();
    return ++count;
endfunction
interface Link;
    int first;
    initial #1 first = next();
    function automatic int advance();
        return $unit::next();
    endfunction
    modport reader(import advance);
endinterface
"#;
            let client = r#"`timescale 1ns/1ns
int count = 6;
function automatic int next();
    return ++count;
endfunction
module Client(Link.reader p, output int through_port);
    initial #2 through_port = p.advance();
endmodule
module Top(output int a, b, c, own);
    Link bus();
    Client client(bus, b);
    initial #3 begin
        a = bus.first;
        c = bus.advance();
        own = next();
    end
endmodule
"#;
        }
        @build celox::Simulation::from_sv_sources(
            vec![(link, Path::new("link.sv")), (client, Path::new("client.sv"))],
            "Top",
        );
        sim.run_until(4).unwrap();
        for (name, expected) in [("a", 41u8), ("b", 42), ("c", 43), ("own", 7)] {
            assert_eq!(sim.get(sim.signal(name)), BigUint::from(expected), "{name}");
        }
    }
}

/// The processes of an interface instance run in it, so their reports name
/// its scope (IEEE 1800-2023 20.10) as their `%m` does (21.2.1.5): an
/// element of an instance array, an instance in a generate block, and an
/// instance in an instance, and an assertion's report under the instance.
#[test]
fn reports_of_interface_instances_name_the_instance() {
    let source = "`timescale 1ns/1ns
        interface inner(input clk, input a);
            always @(posedge clk) if (a) $error(\"inner %m\");
        endinterface
        interface chk(input clk, input a);
            inner i(.*);
            A1: assert property (@(posedge clk) !a);
            initial $display(\"in %m\");
            always @(posedge clk) if (a) begin : blk $display(\"blk %m\"); end
        endinterface
        module Top;
            logic clk = 0, a = 0;
            always #10 clk = ~clk;
            chk c[2] (.*);
            for (genvar g = 0; g < 1; g++) begin : gen
                chk d(.*);
            end
            initial begin @(negedge clk); a = 1; @(negedge clk); a = 0; end
        endmodule";
    for four_state in [false, true] {
        let mut sim = celox::Simulation::from_sv_sources(
            vec![(source, std::path::Path::new("scopes.sv"))],
            "Top",
        )
        .four_state(four_state)
        .build()
        .unwrap();
        sim.run_until(50).unwrap();
        let mut reports = Vec::new();
        let mut displays = Vec::new();
        for event in sim.drain_runtime_events() {
            match event {
                celox::RuntimeEvent::Report(report) => reports.push((
                    String::from_utf8(report.message).unwrap(),
                    report.scope.unwrap_or_default(),
                    report.assertion.and_then(|assertion| assertion.label),
                )),
                celox::RuntimeEvent::Display { message } => {
                    displays.push(String::from_utf8(message).unwrap())
                }
                _ => {}
            }
        }
        reports.sort();
        displays.sort();
        let report = |message: &str, scope: &str, label: Option<&str>| {
            (
                message.to_owned(),
                scope.to_owned(),
                label.map(str::to_owned),
            )
        };
        let mut expected = vec![
            report("inner Top.c[0].i", "Top.c[0].i", None),
            report("inner Top.c[1].i", "Top.c[1].i", None),
            report("inner Top.gen[0].d.i", "Top.gen[0].d.i", None),
        ];
        for scope in ["Top.c[0]", "Top.c[1]", "Top.gen[0].d"] {
            let failure = reports
                .iter()
                .find(|(_, at, label)| at == scope && label.as_deref() == Some("A1"))
                .unwrap_or_else(|| panic!("{scope}: {reports:?}"));
            expected.push(failure.clone());
        }
        expected.sort();
        assert_eq!(reports, expected, "four-state {four_state}");
        assert_eq!(
            displays,
            [
                "blk Top.c[0].blk",
                "blk Top.c[1].blk",
                "blk Top.gen[0].d.blk",
                "in Top.c[0]",
                "in Top.c[1]",
                "in Top.gen[0].d",
            ],
            "four-state {four_state}"
        );
    }
}

#[test]
fn rejects_class_declared_in_interface_however_it_is_elaborated() {
    // A class declared in an interface belongs to each instance (IEEE
    // 1800-2023 25.3); Celox does not represent that, so it rejects the
    // declaration in every elaboration instead of letting its methods read
    // the first instance's members. This held only when a module port named
    // the interface; with nothing but instances naming it, both instances
    // printed `rd=3` for bases 3 and 11 (issue #4805).
    let interface = r#"
        interface ifc(input logic [3:0] base);
            class K;
                function int rd(); return base; endfunction
            endclass
            initial begin
                K k;
                k = new;
                #1 $display("%m rd=%0d", k.rd());
            end
        endinterface
    "#;
    for top in [
        // Nothing but instances names the interface.
        "module Top; ifc a(.base(4'd3)); ifc b(.base(4'd11)); endmodule",
        // A module port names the interface.
        "module M(ifc p); endmodule module Top; ifc a(.base(4'd3)); M m(.p(a)); endmodule",
        // A virtual interface names the interface.
        "module Top; virtual ifc v; ifc a(.base(4'd3)); endmodule",
    ] {
        let source = format!(
            "`timescale 1ns/1ns
{interface}{top}"
        );
        let error = Simulator::from_sv_sources(
            vec![(source.as_str(), Path::new("class_in_interface.sv"))],
            "Top",
        )
        .build_interpreter()
        .expect_err(top)
        .to_string();
        assert!(
            error.contains("task, class, or verification declaration in interface `ifc`"),
            "{top}: {error}"
        );
    }
}

#[test]
fn interface_ports_retain_distinct_enum_declarations() {
    for (ports, connection, assignment) in [
        ("I p, I q", "first, second", "p.s = q.s"),
        ("I p, I q", "first, second", "p.s = q.B"),
        ("I p", "first", "p.s = first.s"),
        ("I p[1:0]", "lanes", "p[0].s = p[1].s"),
    ] {
        let local = if ports == "I p" { "I first();" } else { "" };
        let source = format!(
            "interface I;
                typedef enum {{ A, B }} E;
                E s;
             endinterface
             module Consumer({ports});
                {local}
                initial {assignment};
             endmodule
             module Top;
                I first(), second(), lanes[2]();
                Consumer check_ports({connection});
             endmodule"
        );
        let error =
            Simulator::from_sv_sources(vec![(source.as_str(), Path::new("ports.sv"))], "Top")
                .build_cranelift()
                .expect_err("different interface instances declare distinct enums")
                .to_string();
        assert!(
            error.contains("distinct enum types"),
            "{assignment}: {error}"
        );
    }
}
