//! Several top-level modules simulated together (IEEE 1800-2023 23.3.1).

use std::path::Path;

/// A UVM-style testbench: `hdl_top` holds the clock and an interface,
/// hands the interface to `hvl_top` through a package, and `hvl_top` waits
/// on it. Each top is an instance of its own name under `$root`.
const TESTBENCH: &str = r#"
interface bus_if(input logic clk);
  int data = 0;
endinterface
package shared;
  virtual bus_if bus;
endpackage
module counter(input logic clk, output int count);
  initial count = 0;
  always @(posedge clk) count <= count + 1;
endmodule
module hdl_top;
  logic clk = 0;
  int count;
  bus_if bus(clk);
  counter c(clk, count);
  initial forever #5 clk = ~clk;
  always @(posedge clk) bus.data <= bus.data + 10;
  initial begin
    shared::bus = bus;
    $display("%m handed over");
  end
endmodule
module hvl_top;
  initial begin
    #1 $display("%m starts");
    repeat (3) @(posedge shared::bus.clk);
    #1 $display("%m saw %0d %0d %0d", shared::bus.data, hdl_top.count, $root.hdl_top.c.count);
    $finish;
  end
endmodule
"#;

fn displays<B: celox::SimBackend>(sim: &mut celox::Simulation<B>) -> Vec<String> {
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
fn format_requests_and_reports_share_the_visible_top() {
    // The explicit top named like the generated root must remain visible.
    let source = r#"`timescale 1ns / 1ns
interface Bus;
    function automatic string path();
        return $sformatf("%m");
    endfunction
    modport reader(import path);
endinterface
module Reader(Bus.reader port);
    initial #1 $display("%m %s", port.path());
endmodule
module hdl_top;
    Bus bus();
    Reader r(bus);
    initial $display("%m %s", $psprintf("%m.driver"));
endmodule
module \$root ;
    initial #2 $display("%m %s", $sformatf("%m"));
endmodule
"#;
    let build = || {
        celox::Simulation::from_sv_sources(vec![(source, Path::new("format.sv"))], "")
            .tops(["hdl_top", r"\$root"])
    };
    fn check<B: celox::SimBackend>(mut sim: celox::Simulation<B>) {
        sim.run_until(3).unwrap();
        assert_eq!(
            displays(&mut sim),
            [
                "hdl_top hdl_top.driver",
                "hdl_top.r hdl_top.bus.path",
                r"\$root \$root"
            ]
        );
    }
    check(build().build().unwrap());
    check(build().build_interpreter().unwrap());
    check(build().build_tiered().unwrap());
}

#[test]
fn top_level_modules_hand_over_virtual_interfaces_through_packages() {
    for four_state in [false, true] {
        let mut sim =
            celox::Simulation::from_sv_sources(vec![(TESTBENCH, Path::new("tb.sv"))], "hdl_top")
                .tops(["hdl_top", "hvl_top"])
                .four_state(four_state)
                .build()
                .unwrap_or_else(|error| panic!("{error}"));
        sim.run_until(100_000).unwrap();
        assert_eq!(
            displays(&mut sim),
            [
                "hdl_top handed over",
                "hvl_top starts",
                "hvl_top saw 30 3 3"
            ],
            "four_state={four_state}"
        );
    }
}

/// Each top is a waveform scope of its own, and a `$dumpvars` argument that
/// names a top, written in another top or after `$root.`, selects it.
#[test]
fn top_level_modules_are_waveform_scopes_of_their_own() {
    fn check<B: celox::SimBackend>(
        mut sim: celox::Simulation<B>,
        path: &Path,
        selection: &str,
        dumped: &[&str],
        left_out: &[&str],
    ) {
        sim.run_until(30_000).unwrap();
        sim.flush_vcd().unwrap();
        let text = std::fs::read_to_string(path).unwrap();
        drop(sim);
        std::fs::remove_file(path).unwrap();
        assert!(!text.contains("$root"), "{selection}: {text}");
        let scopes: Vec<_> = text
            .lines()
            .filter_map(|line| line.strip_prefix("$scope module "))
            .filter_map(|line| line.strip_suffix(" $end"))
            .collect();
        for scope in dumped {
            assert!(scopes.contains(scope), "{selection}: {scope} in {text}");
        }
        for scope in left_out {
            assert!(!scopes.contains(scope), "{selection}: {scope} in {text}");
        }
    }
    for (selection, dumped, left_out) in [
        ("", &["hdl_top", "hdl_top.c", "hvl_top"][..], &[][..]),
        ("0, hdl_top", &["hdl_top", "hdl_top.c"], &["hvl_top"]),
        (
            "0, $root.hdl_top.c",
            &["hdl_top.c"],
            &["hdl_top", "hvl_top"],
        ),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("tops.vcd");
        let source = format!(
            r#"
module counter(input logic clk, output int count);
  initial count = 0;
  always @(posedge clk) count <= count + 1;
endmodule
module hdl_top;
  logic clk = 0;
  int count;
  counter c(clk, count);
  initial repeat (4) #5 clk = ~clk;
endmodule
module hvl_top;
  int ticks = 7;
  initial begin
    $dumpfile("{}");
    $dumpvars({selection});
  end
endmodule
"#,
            path.display()
        );
        let build = || {
            celox::Simulation::from_sv_sources(vec![(source.as_str(), Path::new("vcd.sv"))], "")
                .tops(["hdl_top", "hvl_top"])
        };
        check(build().build().unwrap(), &path, selection, dumped, left_out);
        check(
            build().build_interpreter().unwrap(),
            &path,
            selection,
            dumped,
            left_out,
        );
        check(
            build().build_tiered().unwrap(),
            &path,
            selection,
            dumped,
            left_out,
        );
    }
}

/// Each top keeps its own time unit; `$root` has the finest (3.14.2.3).
#[test]
fn top_level_modules_keep_their_time_units() {
    let source = r#"
module hdl_top;
  timeunit 1ns / 1ps;
  int at = 0;
  initial #3 at = 1;
endmodule
module hvl_top;
  timeunit 10ns / 1ps;
  int at = 0;
  initial #3 at = 1;
endmodule
"#;
    let mut sim = celox::Simulation::from_sv_sources(vec![(source, Path::new("units.sv"))], "")
        .tops(["hdl_top", "hvl_top"])
        .build()
        .unwrap_or_else(|error| panic!("{error}"));
    let hdl = sim.signal("hdl_top.at");
    let hvl = sim.child_signal(&[("hvl_top", 0)], "at");
    assert_eq!(hvl, sim.signal("hvl_top.at"));
    sim.run_until(3_000).unwrap();
    assert_eq!(sim.get(hdl), 1u32.into());
    assert_eq!(sim.get(hvl), 0u32.into());
    sim.run_until(30_000).unwrap();
    assert_eq!(sim.get(hvl), 1u32.into());
}

/// VPI and the reflection see each top as a root scope (37.10).
#[cfg(target_arch = "x86_64")]
#[test]
fn top_level_modules_are_reflection_roots() {
    let image = celox::Simulation::from_sv_sources(vec![(TESTBENCH, Path::new("tb.sv"))], "")
        .tops(["hdl_top", "hvl_top"])
        .compile_native()
        .unwrap_or_else(|error| panic!("{error}"))
        .into_program_image();
    let reflection = image.reflection();
    reflection.validate().unwrap();
    let roots: Vec<_> = reflection
        .scopes()
        .iter()
        .filter(|scope| scope.parent.is_none())
        .map(|scope| scope.full_name.as_str())
        .collect();
    // A package is a scope outside the hierarchy.
    assert_eq!(roots, ["hdl_top", "hvl_top", "shared::"]);
    // A package is no module, whatever its name ends with.
    assert!(
        reflection
            .scopes()
            .iter()
            .all(|scope| scope.package == (scope.full_name == "shared::"))
    );
    assert!(
        reflection
            .scope_by_name("hdl_top.c")
            .is_some_and(|(_, scope)| scope.module_name == "counter")
    );
    assert!(reflection.signal_by_name("hdl_top.c.count").is_some());
    assert!(
        reflection
            .scopes()
            .iter()
            .all(|scope| !scope.full_name.contains("$root"))
    );
}

/// A forced signal of a design of several tops is named from a top, as the
/// reflection names it.
#[cfg(target_arch = "x86_64")]
#[test]
fn top_level_modules_force_signals_named_from_a_top() {
    let source = "module a(output logic [7:0] y); logic [7:0] v; always_comb v = 8'd5; assign y = v + 1; endmodule module b; endmodule";
    let simulator = celox::Simulator::from_sv_sources(vec![(source, Path::new("force.sv"))], "")
        .tops(["a", "b"])
        .signal_access(celox::SignalAccessOptions {
            force_signals: vec!["a.v".into()],
            ..Default::default()
        })
        .build()
        .unwrap_or_else(|error| panic!("{error}"));
    let bytes = simulator
        .shared_code()
        .program_image()
        .to_container_bytes()
        .unwrap();
    // Safety: execute only the compiler artifact created by this test.
    let mut sim = unsafe { celox::NativeProgramInstance::from_attached_bytes(&bytes) }.unwrap();
    let id = |sim: &celox::NativeProgramInstance, name: &str| {
        celox::ReflectionSignalId(
            sim.reflection()
                .signals()
                .iter()
                .position(|signal| signal.full_name == name)
                .unwrap_or_else(|| panic!("no {name}")) as u32,
        )
    };
    let v = id(&sim, "a.v");
    assert!(sim.force_signal(v, 9u8.into(), 0u8.into()));
    sim.eval_comb().unwrap();
    let y = sim.reflection().signal(id(&sim, "a.y")).unwrap().signal;
    use celox::SimBackend;
    assert_eq!(sim.backend().get_four_state(y).0, 10u8.into());
}

/// Parameter overrides name the parameters of one top.
#[test]
fn top_level_modules_take_no_parameter_overrides() {
    let source = "module a #(parameter N = 1); endmodule module b; endmodule";
    let error = celox::Simulation::from_sv_sources(vec![(source, Path::new("params.sv"))], "")
        .tops(["a", "b"])
        .param("N", 2)
        .build()
        .err()
        .unwrap()
        .to_string();
    assert!(error.contains("parameter overrides"), "{error}");
}

/// The generated root is marked as generated, never told by its name: a
/// module legally named `\$root` is an ordinary top, alone or among several,
/// and the generated root takes a name no module has.
#[test]
fn modules_named_like_the_generated_root_are_ordinary_tops() {
    let source = r#"`timescale 1ns / 1ns
module \$root ; initial #1 $display("%m root"); endmodule
module b; initial #1 $display("%m b"); endmodule
"#;
    let run = |tops: &[&str]| {
        let mut sim = celox::Simulation::from_sv_sources(vec![(source, Path::new("root.sv"))], "")
            .tops(tops.iter().copied())
            .build()
            .unwrap_or_else(|error| panic!("{tops:?}: {error}"));
        sim.run_until(2).unwrap();
        let mut lines = displays(&mut sim);
        lines.sort();
        lines
    };
    let alone = run(&["\\$root"]);
    assert_eq!(alone.len(), 1);
    assert!(
        alone[0].contains("$root") && alone[0].ends_with(" root"),
        "{alone:?}"
    );
    let together = run(&["\\$root", "b"]);
    assert_eq!(together.len(), 2);
    assert!(together.contains(&"b b".to_string()), "{together:?}");
    assert!(
        together
            .iter()
            .any(|line| line.contains("$root") && line.ends_with(" root")),
        "{together:?}"
    );
}

/// The top-level modules are those no source instantiates, an escaped
/// declaration or instantiation naming a module as its simple name does
/// (IEEE 1800-2023 5.6.1, 23.3.1).
#[test]
fn top_level_modules_match_escaped_names() {
    let source = "module \\leaf ; endmodule module mid; leaf u(); endmodule module top; \\mid m(); endmodule";
    assert_eq!(
        celox_frontend_sv::top_level_modules(&[(source, Path::new("escaped.sv"))], false).unwrap(),
        ["top"]
    );
}

/// One top named with `tops` replaces the builder's top in a design of
/// Veryl and SystemVerilog too.
#[test]
fn one_top_named_with_tops_replaces_the_builders_in_mixed_designs() {
    let veryl = "module Top(a: input logic<8>, y: output logic<8>) { inst bus: $sv::Bus; assign bus.req = a; assign y = bus.rsp; }";
    let bus = "interface Bus; logic [7:0] req, rsp; assign rsp = req + 1; endinterface";
    let mut sim = celox::Simulator::from_mixed_sources(
        vec![(veryl, Path::new("top.veryl"))],
        vec![(bus, Path::new("bus.sv"))],
        "Missing",
    )
    .tops(["Top"])
    .build()
    .unwrap_or_else(|error| panic!("{error}"));
    let a = sim.signal("a");
    sim.modify(|io| io.set(a, 41u8)).unwrap();
    assert_eq!(sim.get(sim.signal("y")), 42u8.into());
}

/// The design's tops are the selected top-level modules: `PreserveTopPorts`
/// keeps the ports of each, and the host's view of the hierarchy starts at
/// them, never at the root generated for them.
#[test]
fn top_level_modules_are_the_designs_tops_for_the_host() {
    let source = r#"
module a(output logic [7:0] y);
  logic [7:0] r = 8'd6;
  assign y = r + 8'd1;
endmodule
module b(output logic [7:0] z);
  assign z = 8'd9;
endmodule
"#;
    let mut sim = celox::Simulator::from_sv_sources(vec![(source, Path::new("ports.sv"))], "")
        .tops(["a", "b"])
        .opt_level(celox::OptLevel::O2)
        .build()
        .unwrap_or_else(|error| panic!("{error}"));
    let y = sim
        .try_child_signal(&[("a", 0)], "y")
        .unwrap_or_else(|error| panic!("{error}"));
    let z = sim
        .try_child_signal(&[("b", 0)], "z")
        .unwrap_or_else(|error| panic!("{error}"));
    sim.eval_comb().unwrap();
    assert_eq!(sim.get(y), 7u8.into());
    assert_eq!(sim.get(z), 9u8.into());
    let names: Vec<_> = sim
        .named_signals()
        .into_iter()
        .map(|signal| signal.name)
        .collect();
    assert!(
        names.contains(&"a.y".to_string()) && names.contains(&"b.z".to_string()),
        "{names:?}"
    );
    assert!(names.iter().all(|name| name.contains('.')), "{names:?}");
    let hierarchy = sim.named_hierarchy();
    assert_eq!(hierarchy.module_name, "$root");
    assert!(hierarchy.signals.is_empty());
    let children: Vec<_> = hierarchy
        .children
        .iter()
        .map(|(name, _)| name.as_str())
        .collect();
    assert_eq!(children, ["a", "b"]);
    let tops: Vec<_> = sim
        .named_hierarchies()
        .into_iter()
        .map(|(name, hierarchy)| (name, hierarchy.module_name))
        .collect();
    assert_eq!(
        tops,
        [
            ("a".to_string(), "a".to_string()),
            ("b".to_string(), "b".to_string())
        ]
    );
}

/// A time scale query names an instance below another top (20.4.1).
#[test]
fn top_level_modules_answer_time_scale_queries_of_other_tops() {
    let source = r#"
`timescale 1ms / 1us
module top; initial $printtimescale(mod0.m); endmodule
`timescale 1us / 1ns
module mod0; mod1 m(); endmodule
`timescale 1ns / 1ps
module mod1; endmodule
"#;
    let mut sim = celox::Simulation::from_sv_sources(vec![(source, Path::new("scale.sv"))], "")
        .tops(["mod0", "top"])
        .build()
        .unwrap_or_else(|error| panic!("{error}"));
    sim.run_until(1).unwrap();
    assert_eq!(displays(&mut sim), ["Time scale of (mod0.m) is 1ns / 1ps"]);
}

/// A top whose name is a keyword, declared by its escaped spelling
/// (`\module `, 5.6.1), is found and instantiated as any top.
#[test]
fn tops_named_by_escaped_keywords_are_found_and_run() {
    let source = "`timescale 1ns / 1ns
module \\module ; initial #1 $display(\"%m keyword\"); endmodule
module b; initial #1 $display(\"%m b\"); endmodule";
    let path = Path::new("keyword.sv");
    let tops = celox_frontend_sv::top_level_modules(&[(source, path)], false).unwrap();
    // `\\module` names `module` (5.6.1); the generated root escapes it.
    assert_eq!(tops, ["b", "module"]);
    let mut sim = celox::Simulation::from_sv_sources(vec![(source, path)], "")
        .tops(tops)
        .build()
        .unwrap_or_else(|error| panic!("{error}"));
    sim.run_until(2).unwrap();
    let mut lines = displays(&mut sim);
    lines.sort();
    assert_eq!(lines, ["b b", "module keyword"]);
}

/// An escaped reference names the module a `begin_keywords` region declares
/// without escaping (5.6.1, 22.14): under 1364-2005 `checker` is not a
/// keyword, so `\checker` instantiates it and it is no top.
#[test]
fn escaped_references_name_modules_of_older_keyword_versions() {
    let source = "`timescale 1ns / 1ns
`begin_keywords \"1364-2005\"
module checker; initial #1 $display(\"%m checker\"); endmodule
`end_keywords
module a; \\checker c (); endmodule
module b; initial #1 $display(\"%m b\"); endmodule";
    let path = Path::new("keywords.sv");
    let tops = celox_frontend_sv::top_level_modules(&[(source, path)], false).unwrap();
    assert_eq!(tops, ["a", "b"]);
    let mut sim = celox::Simulation::from_sv_sources(vec![(source, path)], "")
        .tops(tops)
        .build()
        .unwrap_or_else(|error| panic!("{error}"));
    sim.run_until(2).unwrap();
    let mut lines = displays(&mut sim);
    lines.sort();
    assert_eq!(lines, ["a.c checker", "b b"]);
}

/// A module declared by an escaped name is the module of its simple name
/// (5.6.1), as a top and as an instance.
#[test]
fn escaped_module_declarations_are_named_by_their_simple_spelling() {
    let source = "`timescale 1ns / 1ns
module \\foo ; initial #1 $display(\"%m foo\"); endmodule
module top; foo f (); endmodule";
    let path = Path::new("escaped.sv");
    let tops = celox_frontend_sv::top_level_modules(&[(source, path)], false).unwrap();
    assert_eq!(tops, ["top"]);
    let mut sim = celox::Simulation::from_sv_sources(vec![(source, path)], "top")
        .build()
        .unwrap_or_else(|error| panic!("{error}"));
    sim.run_until(2).unwrap();
    assert_eq!(displays(&mut sim), ["top.f foo"]);
}

/// A path names a signal from a top only when it starts with a top's name; a
/// package variable whose escaped package name holds a dot is found whole.
#[test]
fn signal_paths_split_only_at_a_top() {
    let source = "package \\p.q ; logic [7:0] v = 8'd5; endpackage
module a; logic [7:0] x; initial x = \\p.q ::v; endmodule
module b; logic [7:0] y = 8'd7; endmodule";
    let mut sim = celox::Simulation::from_sv_sources(vec![(source, Path::new("paths.sv"))], "")
        .tops(["a", "b"])
        .build()
        .unwrap_or_else(|error| panic!("{error}"));
    sim.run_until(1).unwrap();
    let v = sim.signal("\\p.q::v");
    assert_eq!(sim.get(v), 5u8.into());
    let y = sim.signal("b.y");
    assert_eq!(sim.get(y), 7u8.into());
}

/// The packages of the classes the interface instance of the next tests
/// handles, and the interface, whose file imports them where `hdl_top`'s
/// file does not (IEEE 1800-2023 26.3).
const CLASS_PACKAGES: &str = r#"
package base_pkg;
  virtual class obj;
    string m_name;
    function new(string name); m_name = name; endfunction
    virtual function string get_name(); return m_name; endfunction
    virtual function string get_type_name(); return "obj"; endfunction
  endclass
  class seq #(type T = int) extends obj;
    function new(string name); super.new(name); endfunction
  endclass
  class sequencer;
    obj seqs[$];
    function void report();
      $display("name '%s' type '%s'", seqs[0].get_name(), seqs[0].get_type_name());
    endfunction
  endclass
endpackage
package agent_pkg;
  import base_pkg::*;
  class item; endclass
  class my_seq extends seq #(item);
    function new(string name = "my_seq"); super.new(name); endfunction
    virtual function string get_type_name(); return "my_seq"; endfunction
  endclass
  class driver; sequencer s; function void end_transfer(); s.report(); endfunction endclass
endpackage
"#;
const CLASS_BFM: &str = r#"
import agent_pkg::*;
interface bfm(input logic clk);
  driver proxy;
  bit start;
  always @(posedge clk) if (start) begin start = 0; proxy.end_transfer(); end
endinterface
package config_pkg; virtual bfm h; endpackage
package env_pkg;
  import base_pkg::*;
  import agent_pkg::*;
  function automatic void make();
    my_seq q;
    driver d;
    sequencer s;
    q = new("q1"); d = new; s = new;
    s.seqs.push_back(q);
    d.s = s;
    config_pkg::h.proxy = d;
  endfunction
endpackage
"#;

/// The processes of an interface instance run in the scope that binds it:
/// a virtual method they call on an object of a class that only the
/// interface's imports name dispatches to that class's override, also
/// when the binding scope uses the package of the base class (8.20).
#[test]
fn interface_instances_dispatch_to_the_classes_they_see() {
    let tops = r#"
module hdl_top;
  logic clk = 0;
  base_pkg::obj keep;
  bfm b(clk);
  initial forever #10 clk = ~clk;
  initial config_pkg::h = b;
endmodule
module hvl_top;
  initial begin
    #1 env_pkg::make();
    config_pkg::h.start = 1;
    #50 $finish;
  end
endmodule
"#;
    for four_state in [false, true] {
        let mut sim = celox::Simulation::from_sv_sources(
            vec![
                (CLASS_PACKAGES, Path::new("packages.sv")),
                (CLASS_BFM, Path::new("bfm.sv")),
                (tops, Path::new("tops.sv")),
            ],
            "hdl_top",
        )
        .tops(["hdl_top", "hvl_top"])
        .four_state(four_state)
        .build()
        .unwrap_or_else(|error| panic!("{error}"));
        sim.run_until(100_000).unwrap();
        assert_eq!(
            displays(&mut sim),
            ["name 'q1' type 'my_seq'"],
            "four_state={four_state}"
        );
    }
}

/// The classes an interface instance sees are not names of the scope that
/// binds it (26.3).
#[test]
fn classes_an_interface_instance_sees_stay_hidden_from_its_binding_scope() {
    let tops = r#"
module hdl_top;
  logic clk = 0;
  my_seq hidden;
  bfm b(clk);
endmodule
"#;
    let built = celox::Simulation::from_sv_sources(
        vec![
            (CLASS_PACKAGES, Path::new("packages.sv")),
            (CLASS_BFM, Path::new("bfm.sv")),
            (tops, Path::new("tops.sv")),
        ],
        "hdl_top",
    )
    .build();
    let error = match built {
        Ok(_) => panic!("`my_seq` is not a name of `hdl_top`"),
        Err(error) => error.to_string(),
    };
    assert!(error.contains("my_seq"), "{error}");
}

/// A virtual method call dispatches on the class of the object, whatever
/// scope calls it: here `hdl_top`, which uses only the package of the base
/// classes, calls the methods of an object of a class of another package,
/// and casts it to one of its bases (IEEE 1800-2023 8.20, 8.16).
#[test]
fn virtual_calls_dispatch_to_classes_the_calling_scope_does_not_see() {
    let source = r#"
package base_pkg;
  virtual class obj;
    string m_name;
    function new(string name); m_name = name; endfunction
    virtual function string get_name(); return m_name; endfunction
    virtual function string get_type_name(); return "obj"; endfunction
  endclass
  class mid extends obj;
    function new(string name); super.new(name); endfunction
  endclass
  obj made;
endpackage
package agent_pkg;
  import base_pkg::*;
  class my_seq extends mid;
    function new(string name = "my_seq"); super.new(name); endfunction
    virtual function string get_type_name(); return "my_seq"; endfunction
  endclass
  function automatic void make(); my_seq q = new("q1"); made = q; endfunction
endpackage
module hdl_top;
  base_pkg::obj keep;
  base_pkg::mid m;
  bit cast;
  initial begin
    #5 keep = base_pkg::made;
    cast = $cast(m, keep);
    $display("name '%s' type '%s' cast %0d", keep.get_name(), keep.get_type_name(), cast);
  end
endmodule
module hvl_top;
  initial begin #1 agent_pkg::make(); #50 $finish; end
endmodule
"#;
    for four_state in [false, true] {
        let mut sim =
            celox::Simulation::from_sv_sources(vec![(source, Path::new("tb.sv"))], "hdl_top")
                .tops(["hdl_top", "hvl_top"])
                .four_state(four_state)
                .build()
                .unwrap_or_else(|error| panic!("{error}"));
        sim.run_until(100_000).unwrap();
        assert_eq!(
            displays(&mut sim),
            ["name 'q1' type 'my_seq' cast 1"],
            "four_state={four_state}"
        );
    }
}

/// The classes a module declares are its own: a virtual method another
/// module calls on an object of one of them finds no override there, which
/// is a fatal error naming the method rather than a call of none (IEEE
/// 1800-2023 8.20).
#[test]
fn dispatch_without_an_override_for_the_class_is_fatal() {
    let source = r#"
package base_pkg;
  virtual class obj;
    string m_name;
    function new(string name); m_name = name; endfunction
    virtual function string get_name(); return m_name; endfunction
  endclass
  obj made;
endpackage
module hdl_top;
  base_pkg::obj keep;
  initial begin #5 keep = base_pkg::made; $display("name '%s'", keep.get_name()); end
endmodule
module hvl_top;
  class local_seq extends base_pkg::obj;
    function new(string name = "local_seq"); super.new(name); endfunction
  endclass
  initial begin
    local_seq q;
    #1 q = new("q1");
    base_pkg::made = q;
    #50 $finish;
  end
endmodule
"#;
    for four_state in [false, true] {
        let mut sim =
            celox::Simulation::from_sv_sources(vec![(source, Path::new("tb.sv"))], "hdl_top")
                .tops(["hdl_top", "hvl_top"])
                .four_state(four_state)
                .build()
                .unwrap_or_else(|error| panic!("{error}"));
        let _ = sim.run_until(100_000);
        let events = sim.drain_runtime_events();
        assert!(
            events.iter().any(|event| matches!(event,
                celox::RuntimeEvent::Report(report)
                    if report.severity == celox::Severity::Fatal
                        && String::from_utf8_lossy(&report.message).contains("base_pkg::obj::get_name"))),
            "four_state={four_state}: {events:?}"
        );
        assert!(
            !events
                .iter()
                .any(|event| matches!(event, celox::RuntimeEvent::Display { .. })),
            "four_state={four_state}: {events:?}"
        );
    }
}

/// So does one an interface instance calls when the scope that binds it
/// does not use the package of the base class at all (8.20, 25.3).
#[test]
fn interface_instances_dispatch_in_scopes_without_the_base_package() {
    let tops = r#"
module hdl_top;
  logic clk = 0;
  bfm b(clk);
  initial forever #10 clk = ~clk;
  initial config_pkg::h = b;
endmodule
module hvl_top;
  initial begin
    #1 env_pkg::make();
    config_pkg::h.start = 1;
    #50 $finish;
  end
endmodule
"#;
    for four_state in [false, true] {
        let mut sim = celox::Simulation::from_sv_sources(
            vec![
                (CLASS_PACKAGES, Path::new("packages.sv")),
                (CLASS_BFM, Path::new("bfm.sv")),
                (tops, Path::new("tops.sv")),
            ],
            "hdl_top",
        )
        .tops(["hdl_top", "hvl_top"])
        .four_state(four_state)
        .build()
        .unwrap_or_else(|error| panic!("{error}"));
        sim.run_until(100_000).unwrap();
        assert_eq!(
            displays(&mut sim),
            ["name 'q1' type 'my_seq'"],
            "four_state={four_state}"
        );
    }
}

/// A config may share its name with a module (33.4.1.1). Selecting it binds
/// the named cell before elaborating its parameters, ports and children.
#[test]
fn configuration_binds_cells_in_work() {
    let rtl = r#"
        module Base #(parameter int N=1)(output int y); assign y=N; endmodule
        module Override #(parameter int N=2)(output int y); assign y=N+N; endmodule
        module Top(output int y); Base #(.N(5)) u(y); endmodule
        module Chosen(output int y); assign y=17; endmodule
    "#;
    let config = r#"
        config Chosen;
            design work.Top;
            default liblist work;
            cell work.Base use Override;
        endconfig : Chosen
    "#;
    for (top, expected) in [("work.Chosen:config", 10u8), ("Top", 5), ("Chosen", 17)] {
        let mut sim = celox::Simulator::from_sv_sources(
            vec![(config, Path::new("select.sv")), (rtl, Path::new("rtl.sv"))],
            top,
        )
        .build_interpreter()
        .unwrap();
        sim.eval_comb().unwrap();
        assert_eq!(sim.get(sim.signal("y")), expected.into(), "{top}");
    }
}

#[test]
fn configuration_work_search_binds_the_written_cell_of_the_selected_instance() {
    let rtl = "
        module Base #(parameter int P=1)(output int y); assign y=P; endmodule
        module Replacement #(parameter int P=2)(output int y); assign y=10+P; endmodule
        module Pair(output int a,b,c); Base u(a), v(b), w(c); endmodule
        module Top(output int a,b,c,d,e,f); Pair left(a,b,c), right(d,e,f); endmodule";
    for search in ["liblist work", "liblist"] {
        let cell = "cell Base use Replacement #(.P(5));";
        let clauses = [
            cell.to_owned(),
            format!("instance Top.left.u {search};"),
            "instance Top.left.v use #(.P(3));".into(),
            format!("instance Top.left.w {search};"),
            "instance Top.left.w use Replacement #(.P(7));".into(),
        ];
        for rules in [
            clauses.join(" "),
            clauses.into_iter().rev().collect::<Vec<_>>().join(" "),
        ] {
            let config = format!("config Run; design Top; {rules} endconfig");
            let mut sim = celox::Simulator::from_sv_sources(
                vec![
                    (rtl, Path::new("cells.sv")),
                    (&config, Path::new("bindings.sv")),
                ],
                "Run:config",
            )
            .build_interpreter()
            .unwrap();
            sim.eval_comb().unwrap();
            for (signal, expected) in [
                ("a", 1u32),
                ("b", 3),
                ("c", 17),
                ("d", 15),
                ("e", 15),
                ("f", 15),
            ] {
                assert_eq!(sim.get(sim.signal(signal)), expected.into(), "{signal}");
            }
        }
    }
}

#[test]
fn configuration_validates_work_search_selectors() {
    for (rules, message) in [
        (
            "instance Top.missing liblist work;",
            "does not name an instance",
        ),
        (
            "instance Other.u liblist work;",
            "must start at a design top",
        ),
        (
            "instance Top.u liblist work; instance Top.u liblist;",
            "duplicate configuration liblist",
        ),
        (
            "default liblist work; default liblist;",
            "duplicate default liblist",
        ),
        (
            "cell Base liblist work; cell Base liblist;",
            "duplicate configuration liblist",
        ),
        ("cell work.Base liblist work;", "cannot qualify the cell"),
        (
            "instance Top.u liblist external_lib;",
            "outside the work library",
        ),
    ] {
        let source = format!(
            "module Base; endmodule module Top; Base u(); endmodule config Run; design Top; {rules} endconfig"
        );
        let error =
            celox::Simulator::from_sv_sources(vec![(&source, Path::new("rules.sv"))], "Run:config")
                .build_interpreter()
                .expect_err("invalid library search");
        let diagnostic = error.to_string().replace('│', " ");
        let words = diagnostic.split_whitespace().collect::<Vec<_>>().join(" ");
        assert!(words.contains(message), "{rules}: {error}");
    }
}

#[test]
fn configuration_cell_rules_preserve_lexically_visible_modules() {
    let source = "
        module Replacement #(parameter P=0)(output int y); assign y=P; endmodule
        module LibraryUser(output int y); Base u(y); endmodule
        module Top(output int local_y, library_y);
            module Base #(parameter P=1)(output int y); assign y=P; endmodule
            Base u(local_y);
            LibraryUser other(library_y);
        endmodule
        config Run; design Top; cell Base use Replacement #(.P(5)); endconfig";
    let mut sim = celox::Simulator::from_sv_sources(
        vec![(source, Path::new("lexical-cells.sv"))],
        "Run:config",
    )
    .build_interpreter()
    .unwrap();
    sim.eval_comb().unwrap();
    assert_eq!(sim.get(sim.signal("local_y")), 1u32.into());
    assert_eq!(sim.get(sim.signal("library_y")), 5u32.into());
}

#[test]
fn configuration_library_cells_must_be_compilation_unit_declarations() {
    let rtl = "module Container;
                   module Hidden(output int y); assign y=2; endmodule
               endmodule
               module Base(output int y); assign y=1; endmodule
               module Top(output int y); Base u(y); endmodule";
    for design in [
        "design work.Hidden;",
        "design Top; cell Base use work.Hidden;",
    ] {
        let config = format!("config Run; {design} endconfig");
        let error = celox::Simulator::from_sv_sources(
            vec![
                (rtl, Path::new("cells.sv")),
                (&config, Path::new("config.sv")),
            ],
            "Run:config",
        )
        .build_interpreter()
        .expect_err("a nested module has no library cell of its own");
        assert!(error.to_string().contains("Hidden"), "{error}");
    }
    for rule in ["default liblist;", "cell Base liblist;"] {
        let config = format!("config Run; design Top; {rule} endconfig");
        let mut sim = celox::Simulator::from_sv_sources(
            vec![
                (rtl, Path::new("cells.sv")),
                (&config, Path::new("config.sv")),
            ],
            "Run:config",
        )
        .build_interpreter()
        .unwrap();
        sim.eval_comb().unwrap();
        assert_eq!(sim.get(sim.signal("y")), 1u32.into(), "{rule}");
    }
}

#[test]
fn configuration_interface_planning_uses_the_selected_cell_ports() {
    let cells = r#"
        interface Bus; logic v; endinterface
        module WithBus(Bus p, output logic y); assign y=p.v; endmodule
        module WithBit(input logic p, output logic y); assign y=p; endmodule
    "#;
    for (original, replacement, connection) in [
        ("WithBus", "WithBit", "1'b1"),
        ("WithBit", "WithBus", "bus"),
    ] {
        let top = format!(
            "module Top(output logic y); Bus bus(); assign bus.v=1;
             {original} u({connection}, y); endmodule
             config Run; design work.Top; cell {original} use {replacement}; endconfig"
        );
        let mut sim = celox::Simulator::from_sv_sources(
            vec![(cells, Path::new("cells.sv")), (&top, Path::new("top.sv"))],
            "Run:config",
        )
        .build_interpreter()
        .unwrap();
        sim.eval_comb().unwrap();
        assert_eq!(sim.get(sim.signal("y")), 1u8.into(), "{replacement}");
    }
}

#[test]
fn configuration_selects_multiple_roots() {
    let source = r#"
        config Run; design first work.second; endconfig
        module first; initial $display("%m"); endmodule
        module second; initial $display("%m"); endmodule
        module other; initial $display("%m"); endmodule
    "#;
    let mut sim =
        celox::Simulation::from_sv_sources(vec![(source, Path::new("roots.sv"))], "Run:config")
            .build()
            .unwrap();
    sim.run_until(0).unwrap();
    let mut found = displays(&mut sim);
    found.sort();
    assert_eq!(found, ["first", "second"]);
}

#[test]
fn configuration_parameters_follow_parent_scope_and_override_defparam() {
    let config = r#"
        config Run;
            localparam bit [3:0] WIDTH = 31;
            design Top;
            instance Top use #(.WIDTH(9));
            instance Top.a use #(.P(Top.WIDTH), .Q(WIDTH));
            instance Top.b use #(.P());
            instance Top.c use #();
            cell Leaf use #(.Q(2*WIDTH));
        endconfig
    "#;
    let rtl = r#"
        module Leaf #(parameter int P=1, Q=2)(output int y); assign y={P[15:0],Q[15:0]}; endmodule
        module Top #(parameter int WIDTH=6)(output int a_y, b_y, c_y, d_y);
            Leaf #(.P(3), .Q(4)) a(a_y), b(b_y), c(c_y), d(d_y);
            defparam a.Q = 7, b.P = 8, c.Q = 9, d.P = 10;
        endmodule
    "#;
    for (command_width, expected_width) in [(None, 9u32), (Some(11), 11)] {
        let builder = celox::Simulator::from_sv_sources(
            vec![
                (config, Path::new("overrides.sv")),
                (rtl, Path::new("rtl.sv")),
            ],
            "Run:config",
        );
        let builder = if let Some(width) = command_width {
            builder.param("WIDTH", width)
        } else {
            builder
        };
        let mut sim = builder.build_interpreter().unwrap();
        sim.eval_comb().unwrap();
        for (output, p, q) in [
            ("a_y", expected_width, 15u32),
            ("b_y", 1, 4),
            ("c_y", 1, 2),
            ("d_y", 10, 30),
        ] {
            let value = (p << 16) | q;
            assert_eq!(sim.get(sim.signal(output)), value.into(), "{output}");
        }
    }
}

#[test]
fn configuration_selects_use_each_parents_declared_coordinates() {
    let config = "
        config Run;
            localparam bit [3:0] SHADOW = 4'b0001;
            design Top;
            cell Leaf use #(.P({N[B], D[7:6], SHADOW[0]}));
        endconfig";
    let rtl = "
        module Leaf #(parameter logic [3:0] P=0)(output logic [3:0] y); assign y=P; endmodule
        module Parent #(parameter int B=0, parameter bit [B:B+3] N=4'b1000,
                        parameter bit [9:6] D=4'b1011, parameter bit [0:3] SHADOW=0)
                       (output logic [3:0] y); Leaf u(y); endmodule
        module Top(output logic [3:0] a,b);
            Parent p(a); Parent #(.B(4), .N(4'b0001), .D(4'b1101)) q(b);
        endmodule";
    let mut sim = celox::Simulator::from_sv_sources(
        vec![
            (config, Path::new("config.sv")),
            (rtl, Path::new("design.sv")),
        ],
        "Run:config",
    )
    .build_interpreter()
    .unwrap();
    sim.eval_comb().unwrap();
    assert_eq!(sim.get(sim.signal("a")), 15u32.into());
    assert_eq!(sim.get(sim.signal("b")), 3u32.into());
}

#[test]
fn configuration_qualified_selects_use_parent_values_and_configuration_indices() {
    let rtl = "
        module Leaf #(parameter int P=0, Q=0, R=0)(output int y); assign y=P*100+Q*10+R; endmodule
        module Middle #(parameter bit [0:3] N=4'b1011, parameter int I=3)(output int y);
            Leaf u(y);
        endmodule
        module Top(output int a,b); Middle m(a); Middle #(.N(4'b0100)) n(b); endmodule";
    let config = "config Run; localparam int I=0; localparam int N=0; design Top;
        instance Top.m.u use #(.P(Top.m.N[I]), .Q(Top.m.N[I+:2]), .R(Top.m.N[2:3]));
        instance Top.n.u use #(.P($root.Top.n.N[I]), .Q($root.Top.n.N[I+:2]), .R($root.Top.n.N[2:3]));
        endconfig";
    let mut sim = celox::Simulator::from_sv_sources(
        vec![
            (rtl, Path::new("design.sv")),
            (config, Path::new("config.sv")),
        ],
        "Run:config",
    )
    .build_interpreter()
    .unwrap();
    sim.eval_comb().unwrap();
    assert_eq!(sim.get(sim.signal("a")), 123u32.into());
    assert_eq!(sim.get(sim.signal("b")), 10u32.into());
    let invalid = config.replace("localparam int I=0;", "");
    let error = celox::Simulator::from_sv_sources(
        vec![
            (rtl, Path::new("design.sv")),
            (&invalid, Path::new("config.sv")),
        ],
        "Run:config",
    )
    .build_interpreter()
    .expect_err("a parent parameter is not a configuration index");
    assert!(
        error.to_string().contains("configuration path index"),
        "{error}"
    );
}

#[test]
fn configuration_qualified_selects_follow_inferred_parameter_widths() {
    let rtl = "
        module Leaf #(parameter P=0, Q=0)(output int y);
            assign y=10*P+Q;
        endmodule
        module Middle #(parameter N=4'b1011)(output int y); Leaf u(y); endmodule
        module Top(output int a,b);
            Middle m(a); Middle #(.N(8'b1000_0100)) n(b);
        endmodule";
    let config = "config Run; design Top;
        instance Top.m.u use #(.P(Top.m.N[0]), .Q(Top.m.N[3-:2]));
        instance Top.n.u use #(.P($root.Top.n.N[7]), .Q(Top.n.N[2+:2]));
        endconfig";
    let mut sim = celox::Simulator::from_sv_sources(
        vec![
            (rtl, Path::new("design.sv")),
            (config, Path::new("config.sv")),
        ],
        "Run:config",
    )
    .build_interpreter()
    .unwrap();
    sim.eval_comb().unwrap();
    assert_eq!(sim.get(sim.signal("a")), 12u32.into());
    assert_eq!(sim.get(sim.signal("b")), 11u32.into());
    for (target, select) in [
        (rtl.to_owned(), "Top.m.N[0][0]"),
        (
            rtl.replace("parameter N=4'b1011", "parameter real N=1.0"),
            "Top.m.N[1:0]",
        ),
    ] {
        let config =
            format!("config Run; design Top; instance Top.m.u use #(.P({select})); endconfig");
        let error = celox::Simulator::from_sv_sources(
            vec![
                (&target, Path::new("design.sv")),
                (&config, Path::new("config.sv")),
            ],
            "Run:config",
        )
        .build_interpreter()
        .expect_err("the selection exceeds the packed rank");
        assert!(
            error.to_string().contains("parent parameter"),
            "{select}: {error}"
        );
    }
}

#[test]
fn configuration_qualified_selects_keep_packed_rows_and_reject_variables() {
    let rtl = "
        module Leaf #(parameter int P=0)(output int y); assign y=P; endmodule
        module Top #(parameter logic [0:1][5:2] Rows=8'hb6)(output int y);
            logic [7:0] signal;
            Leaf u(y);
        endmodule";
    let config = "config Run; localparam int I=0; design Top;
        instance Top.u use #(.P(Top.Rows[I][4+:2])); endconfig";
    let sources = |config| {
        vec![
            (rtl, Path::new("design.sv")),
            (config, Path::new("config.sv")),
        ]
    };
    let mut sim = celox::Simulator::from_sv_sources(sources(config), "Run:config")
        .build_interpreter()
        .unwrap();
    sim.eval_comb().unwrap();
    assert_eq!(sim.get(sim.signal("y")), 2u32.into());
    let invalid = config.replace("Top.Rows[I][4+:2]", "Top.signal[99]");
    let error = celox::Simulator::from_sv_sources(sources(&invalid), "Run:config")
        .build_interpreter()
        .expect_err("a variable is not a parent parameter");
    assert!(error.to_string().contains("parent parameter"), "{error}");
}

#[test]
fn configuration_parameter_overrides_select_typical_values() {
    let source = "
        module Leaf #(parameter int P=0)(output int y); assign y=P; endmodule
        module Top #(parameter int Width=0)(output int width, child);
            assign width=Width; Leaf u(child);
        endmodule
        config Run;
            localparam int Base=10;
            design Top;
            instance Top use #(.Width(1:2:3));
            cell Leaf use Leaf.P(Base + (4:5:6));
        endconfig";
    let mut sim =
        celox::Simulator::from_sv_sources(vec![(source, Path::new("delays.sv"))], "Run:config")
            .build_interpreter()
            .unwrap();
    sim.eval_comb().unwrap();
    assert_eq!(sim.get(sim.signal("width")), 2u32.into());
    assert_eq!(sim.get(sim.signal("child")), 15u32.into());
}

#[test]
fn configuration_binds_nested_timing_values_and_parent_selects() {
    use celox::BigUint;
    let design = r#"
        module Leaf #(parameter logic [79:0] P = 0)(output wire [79:0] y); assign y=P; endmodule
        module Top #(parameter logic [1:0][79:0] W = 160'h80000000000000000001_80000000000000000005)
            (output wire [79:0] y);
            typedef logic [7:0] T;
            Leaf u(y);
        endmodule
    "#;
    for (value, expected) in [
        ("{(4'd1:4'd2:4'd3), 4'd0}", BigUint::from(0x20u8)),
        ("{2{(4'd1:4'd2:4'd3)}}", 0x22u8.into()),
        ("W[0]", (BigUint::from(1u8) << 79usize) + 5u8),
        ("T'(8'hff)", 15u8.into()),
    ] {
        let config = format!(
            "config Run; localparam int T = 4; design Top; instance Top.u use #(.P({value})); endconfig"
        );
        let mut sim = celox::Simulator::from_sv_sources(
            vec![
                (design, Path::new("design.sv")),
                (&config, Path::new("rules.sv")),
            ],
            "Run:config",
        )
        .build_interpreter()
        .unwrap_or_else(|error| panic!("{value}: {error}"));
        sim.eval_comb().unwrap();
        assert_eq!(sim.get(sim.signal("y")), expected, "{value}");
    }
}

#[test]
fn configuration_rejects_invalid_parameter_sources() {
    let rtl = "module Child #(parameter int P=2)(); endmodule
               module Top #(parameter int N=3)(); Child u(); endmodule";
    for (declarations, assignment, message) in [
        ("localparam int F=1+1;", "1", "requires a literal"),
        (
            "localparam int F=1, F=2;",
            "1",
            "duplicate configuration localparam",
        ),
        ("", "Top.N + 1", "must be the whole expression"),
        ("", "$root.Child.N", "outside the immediate parent"),
        ("", "f()", "user-defined function"),
        ("", "P", "unresolved parent constant"),
    ] {
        let config = format!(
            "config Run; {declarations} design Top; instance Top.u use #(.P({assignment})); endconfig"
        );
        let result = celox::Simulator::from_sv_sources(
            vec![
                (rtl, Path::new("top.sv")),
                (&config, Path::new("invalid.sv")),
            ],
            "Run:config",
        )
        .build_interpreter();
        let error = result.expect_err("invalid configuration must be diagnosed");
        assert!(
            format!("{:?}", error.kind()).contains(message),
            "{config}\n{error}"
        );
    }
}
