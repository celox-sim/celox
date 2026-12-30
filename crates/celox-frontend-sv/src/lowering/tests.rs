use super::*;
use std::sync::Arc;

#[test]
fn locator_locals_take_their_dimensions_from_the_type_table() {
    // The iterator of `find` is a local the analyzer makes for the call
    // (a locator local), of the element type `logic [W-1:0]`, whose range
    // stays as written: it is typed through the type table as every
    // declared local is.
    let source = "module Top #(parameter int W = 8)(output int y);
                      logic [W-1:0] q[$];
                      initial begin
                          int k = 2;
                          q.push_back(8'h04);
                          y = q.find(x) with (x[k] == 1'b1).size();
                      end
                      endmodule";
    let ir = sv::analyze_source(source, Path::new("locator.sv")).unwrap();
    let local = ir.modules()[0]
        .locals()
        .iter()
        .find(|local| local.source_name == "x")
        .expect("the iterator `x`");
    let info =
        signal_type_from_sv(&local.r#type, &HashMap::default(), &HashMap::default()).unwrap();
    assert_eq!(info.packed_ranges, vec![(7, 0)]);
}

#[test]
fn packed_dimensions_come_from_the_type_table() {
    // `W` is a parameter, not a local parameter, so the analyzer keeps
    // the local's range `[W-1:0]` as written: the frontend takes its
    // bounds from the analysis's type table, whatever its own constants
    // hold. UVM's `uvm_hdl_data_t` (`logic [UVM_HDL_MAX_WIDTH-1:0]`)
    // reached the frontend so, whose constants held the parameter only
    // by its qualified name: the dimension was left out.
    let source = "module Top #(parameter int W = 8)(output int y); \
                      initial begin logic [W-1:0] v; v = '1; y = v; end endmodule";
    let ir = sv::analyze_source(source, Path::new("bounds.sv")).unwrap();
    let module = &ir.modules()[0];
    let local = module
        .locals()
        .iter()
        .find(|local| local.source_name == "v")
        .expect("the local `v`");
    let range = &local.r#type.packed_ranges()[0];
    assert!(
        !matches!(range.left(), sv::ir::ConstExpr::Literal(_)),
        "the range stays as written: {:?}",
        range.left()
    );
    let info =
        signal_type_from_sv(&local.r#type, &HashMap::default(), &HashMap::default()).unwrap();
    assert_eq!(info.packed_ranges, vec![(7, 0)]);
    assert_eq!(info.width, 8);
}

#[test]
fn shared_always_temporaries_exclude_queued_writes() {
    // The syntax frontend currently rejects untimed wildcard NBAs before
    // lowering. Exercise the IR transformation directly so it remains safe
    // when such a process reaches this pass.
    for (left, right) in [
        ("j=a; x=j;", "j=b; y=j;"),
        ("{j}=a; x=j;", "{j}=b; y=j;"),
        (
            "j=0; case(a) default:j=a; endcase x=j;",
            "j=0; case(b) default:{j}=b; endcase y=j;",
        ),
    ] {
        let source = format!(
            "module Top(input bit a,b, output bit x,y); bit j; \
                 always @* begin {left} end always @* begin {right} end endmodule"
        );
        let ir = sv::analyze_source(&source, Path::new("shared_nba.sv")).unwrap();
        let module = ir.modules()[0]
            .clone()
            .map_comb_process_bodies(|_, mut body, sensitivity| {
                if !sensitivity {
                    for stmt in &mut body {
                        stmt.walk_mut(&mut |stmt| match stmt {
                            sv::ir::Stmt::Assign {
                                lhs,
                                rhs: sv::ir::Expr::Ident(_),
                                nonblocking,
                            } if lhs.name() == "j" => *nonblocking = true,
                            sv::ir::Stmt::AssignConcat {
                                parts, nonblocking, ..
                            } if parts.iter().any(|part| part.name() == "j") => *nonblocking = true,
                            _ => {}
                        });
                    }
                }
                body
            });
        let mut warnings = Vec::new();
        let (converted, shared) = share_always_variables(
            &module,
            &module_constants_with_overrides(&module, &[]),
            &module_parameter_types(&module),
            false,
            SharedAlways {
                continuation: None,
                temporaries: true,
                foreign_references: &HashSet::default(),
                no_covergroups: false,
                no_element_references: false,
                event_inputs: event_inputs::Shared::Local,
            },
            &mut warnings,
        )
        .unwrap();
        assert!(shared.contains("j"), "{source}");
        assert!(warnings.is_empty(), "{source}");
        assert!(converted.comb_processes().is_empty(), "{source}");
        assert_eq!(converted.initial_processes().len(), 2, "{source}");
    }
}

std::thread_local! {
    // Observe the real compilation path without sharing counters between
    // concurrently running tests or adding instrumentation to release builds.
    #[allow(clippy::disallowed_types, reason = "test-local specialization observations")]
    static SPECIALIZATIONS: std::cell::RefCell<Option<Vec<(LoweredSvModuleKey, bool)>>> = const {
        std::cell::RefCell::new(None)
    };
    #[allow(clippy::disallowed_types, reason = "test-local analysis observations")]
    static ANALYSES: std::cell::RefCell<Option<Vec<LoweredSvModuleKey>>> = const {
        std::cell::RefCell::new(None)
    };
    #[allow(clippy::disallowed_types, reason = "test-local observation of ordered discovery")]
    static INDEPENDENT: std::cell::RefCell<Option<Vec<String>>> = const {
        std::cell::RefCell::new(None)
    };
}

pub(super) fn record_discovery(key: &LoweredSvModuleKey) {
    INDEPENDENT.with_borrow_mut(|records| {
        if let Some(records) = records {
            records.push(key.name.clone());
        }
    });
}

pub(super) fn record_analysis(key: &LoweredSvModuleKey) {
    ANALYSES.with_borrow_mut(|records| {
        if let Some(records) = records {
            records.push(key.clone());
        }
    });
}

pub(super) fn record_specialization(key: &LoweredSvModuleKey, lists: LevelLists<'_>) {
    SPECIALIZATIONS.with_borrow_mut(|records| {
        if let Some(records) = records {
            records.push((key.clone(), matches!(lists, LevelLists::Lowered { .. })));
        }
    });
}

#[test]
fn stateless_function_scratch_loops_do_not_become_runtime_loops() {
    // The second result keeps bit 15 of every row between calls; nothing
    // reads it, so each call still returns the same constant.
    let sources = [16, 15].map(|columns| {
        format!(
            r#"module Top(input wire [255:0] d, output wire [255:0] q);
            function [15:0][15:0] pattern();
                logic [15:0] words [15:0];
                for (int i=0; i<16; i++) words[i] = 16'b1 << i;
                for (int i=0; i<16; i++) for (int j=0; j<{columns}; j++) pattern[i][j] = words[i][j];
            endfunction
            assign q = d ^ pattern();
        endmodule"#
        )
    });
    for (source, four_state) in sources
        .iter()
        .flat_map(|source| [(source, false), (source, true)])
    {
        let output = schedule_sources(
            &[(source.as_str(), Path::new("top.sv"))],
            "Top",
            &[],
            &[],
            &[],
            four_state,
            &celox_frontend_core::ParallelScheduleOptions::default(),
            &FrontendTraceOptions::default(),
            None,
            &mut Vec::new(),
        )
        .unwrap();
        let instructions: usize = output
            .scheduled
            .sir
            .updates
            .observe
            .iter()
            .flat_map(|unit| unit.blocks.values())
            .map(|block| block.instructions.len())
            .sum();
        assert!(
            instructions < 32,
            "constant scratch loops produced {instructions} runtime instructions"
        );
    }
}

#[test]
fn recursive_call_temps_grow_only_the_function_frame() {
    let storage = |count| {
        let calls = "sum += f(n - 1); ".repeat(count);
        let source = format!(
            "module Top(input int d, output int q);
                function automatic int f(input int n);
                    int sum;
                    if (n <= 0) return 1;
                    sum = 0;
                    {calls}
                    return sum;
                endfunction
                initial #1 q = f(d);
             endmodule"
        );
        let rtl = schedule_sources(
            &[(&source, Path::new("frames.sv"))],
            "Top",
            &[],
            &[],
            &[],
            true,
            &celox_frontend_core::ParallelScheduleOptions::default(),
            &FrontendTraceOptions::default(),
            None,
            &mut Vec::new(),
        )
        .unwrap()
        .scheduled;
        assert_eq!(rtl.sir.functions.len(), 1);
        // Every recursive call checks both limits. The identical
        // stack and depth errors need only two shared diagnostics.
        let errors = &rtl.runtime_schema.runtime_errors;
        let guards = rtl.sir.functions[0]
            .unit
            .blocks
            .values()
            .filter_map(|block| match block.terminator {
                celox_sir::SIRTerminator::Error(code) => Some(&errors[&code].message),
                _ => None,
            });
        for message in ["stack overflow", "call depth exceeds"] {
            assert_eq!(
                guards.clone().filter(|m| m.starts_with(message)).count(),
                count
            );
            assert_eq!(
                errors
                    .values()
                    .filter(|info| info.message.starts_with(message))
                    .count(),
                1
            );
        }
        (
            rtl.design.state_objects.len(),
            rtl.sir.functions[0].frame.size,
        )
    };
    let (few_objects, small_frame) = storage(1);
    let (many_objects, large_frame) = storage(32);
    assert!(large_frame > small_frame);
    assert_eq!(many_objects, few_objects);
}

#[test]
fn four_state_queue_uses_word_operations_for_both_planes() {
    // Heap elements up to a word wide have the same two-word ABI. The
    // number of unpacking operations must not scale with the bit width.
    for width in [1, 7, 33, 64] {
        let source = format!(
            "module Top(input logic [{width}-1:0] d, output logic [{width}-1:0] q);
                logic [{width}-1:0] items[$];
                initial begin items.push_back(d); q = items.pop_front(); end
             endmodule"
        );
        let output = schedule_sources(
            &[(&source, Path::new("queue.sv"))],
            "Top",
            &[],
            &[],
            &[],
            true,
            &celox_frontend_core::ParallelScheduleOptions::default(),
            &FrontendTraceOptions::default(),
            None,
            &mut Vec::new(),
        )
        .unwrap();
        let mut split = 0;
        let mut join = 0;
        for instruction in output
            .scheduled
            .sir
            .processes
            .iter()
            .flat_map(|unit| unit.blocks.values())
            .flat_map(|block| &block.instructions)
        {
            match instruction {
                SIRInstruction::Unary(_, UnaryOp::ToPlanes, _) => split += 1,
                SIRInstruction::Unary(_, UnaryOp::FromPlanes, _) => join += 1,
                _ => {}
            }
        }
        assert_eq!((split, join), (1, 1), "queue element width {width}");
    }
}

#[test]
fn bit_select_width_does_not_evaluate_a_runtime_zero_sample() {
    let index = sv::ir::ConstExpr::Ident("index".into());
    let bound = sv::ir::ConstExpr::Binary {
        left: Box::new(sv::ir::ConstExpr::Literal("255".into())),
        op: sv::ir::BinaryOp::Div,
        right: Box::new(index.clone()),
    };
    let names = VariableNames::from_iter([("index".into(), SourceVarId(0))]);
    let constants = HashMap::default();
    let types = HashMap::default();
    assert_eq!(
        runtime_select_width(&bound, &bound, &names, &constants, &types),
        Some(1)
    );
    let high = sv::ir::ConstExpr::Binary {
        left: Box::new(index.clone()),
        op: sv::ir::BinaryOp::Add,
        right: Box::new(sv::ir::ConstExpr::Literal("7".into())),
    };
    assert_eq!(
        runtime_select_width(&high, &index, &names, &constants, &types),
        Some(8)
    );
    let column = |n: usize| sv::ir::ConstExpr::Binary {
        left: Box::new(bound.clone()),
        op: sv::ir::BinaryOp::Add,
        right: Box::new(sv::ir::ConstExpr::Literal(n.to_string())),
    };
    assert_eq!(
        runtime_select_width(&column(31), &column(8), &names, &constants, &types),
        Some(24)
    );
    let constant = sv::ir::ConstExpr::Literal("3".into());
    assert_eq!(
        runtime_select_width(&constant, &constant, &names, &constants, &types),
        None
    );
}

/// The per-name driver scan [`ModuleDrivers`] replaced, which walks every
/// process for each name.
mod per_name_scan;

/// [`ModuleDrivers`] finds the drivers the per-name scan finds, in the
/// same order, for every variable and port.
#[test]
fn module_drivers_match_per_name_scan() {
    let source = r#"
module Child(input logic [7:0] i, output logic [7:0] o);
  assign o = i;
endmodule

module Top(input logic clk, input logic [3:0] idx, input logic [7:0] d,
           output logic [7:0] q, output logic [15:0] w, inout wire [3:0] io);
  logic [7:0] mem [0:15];
  logic [7:0] a, b, c;
  logic [3:0] wide [0:3][0:1];
  logic [7:0] f_out, t_out;
  integer plus;
  wire [7:0] n0, n1;
  wire [15:0] cat;
  localparam bit EN = 1'b1;

  function automatic void set_f(output logic [7:0] r, input logic [7:0] v);
    r = v;
  endfunction

  task automatic set_t(output logic [7:0] r);
    r = 8'h5;
  endtask

  assign w[7:0] = a;
  assign w[15:8] = b;
  assign {n0, n1} = cat;
  assign cat = {a, b};
  assign io[1:0] = 2'b01;

  always_comb begin
    c = a;
    c[3:0] = b[3:0];
    set_f(f_out, d);
  end

  always_ff @(posedge clk) begin
    mem[idx] <= d;
    mem[idx][3:0] <= d[3:0];
    mem[3][idx[2:0]] <= d[0];
    wide[idx[1:0]][0] <= d[3:0];
    q <= mem[idx];
  end

  always @(posedge clk) a = d;
  always @(posedge clk) b = a;

  always begin
    #1 set_t(t_out);
  end

  initial begin
    a = 8'h0;
    if ($value$plusargs("p=%d", plus)) b = 8'h1;
  end

  generate
    if (EN) begin : g
      always_comb t_out = d;
    end
  endgenerate

  Child u (.i(d), .o(n0));
endmodule
"#;
    let ir =
        sv::analyze_source(source, Path::new("top.sv")).unwrap_or_else(|error| panic!("{error}"));
    let constants = HashMap::default();
    let parameter_types = HashMap::default();
    let mut checked = 0;
    for module in ir.modules() {
        let drivers = ModuleDrivers::new(module, &constants, &parameter_types);
        let names = module
            .signals()
            .iter()
            .map(|signal| signal.name())
            .chain(module.ports().iter().map(|port| port.name()));
        for name in names {
            assert_eq!(
                drivers.local(name),
                per_name_scan::local_driver_ranges(module, name, &constants, &parameter_types),
                "local drivers of `{name}` in `{}`",
                module.name()
            );
            assert_eq!(
                drivers.continuous(name),
                per_name_scan::continuous_driver_ranges(module, name, &constants, &parameter_types),
                "continuous drivers of `{name}` in `{}`",
                module.name()
            );
            assert_eq!(
                drivers.initial(name),
                per_name_scan::initial_driver_ranges(module, name, &constants, &parameter_types),
                "initial drivers of `{name}` in `{}`",
                module.name()
            );
            checked += usize::from(!drivers.local(name).is_empty())
                + usize::from(!drivers.initial(name).is_empty());
        }
    }
    assert!(
        checked > 10,
        "the source has drivers to compare ({checked})"
    );
}

#[test]
fn parameter_override_validation_rejects_unresolved_values() {
    let overrides = [LoweredSvParameterOverride {
        name: "P".into(),
        value: Some(sv::ir::ConstExpr::Ident("unresolved".into())),
        bound_type: None,
        bound_pattern: None,
    }];
    let error = evaluated_parameter_overrides(&overrides).unwrap_err();
    assert_eq!(error.tracking_issue(), 461);
    assert!(
        error
            .to_string()
            .contains("nonconstant module parameter override `P`"),
        "{error}"
    );
}

#[test]
fn derived_long_string_parameters_give_format_overrides_their_value() {
    let source = "\
        module Leaf #(parameter string ID = \"\") (); endmodule \
        module Mid #(parameter string ID = \"a-very-long-instance-name\", \
                     parameter string TAG = ID) (); \
            Leaf #(.ID($sformatf(\"%s-alu\", TAG))) alu(); \
        endmodule";
    let ir = sv::analyze_source(source, Path::new("derived.sv")).unwrap();
    let module = ir
        .modules()
        .iter()
        .find(|module| module.name() == "Mid")
        .unwrap();
    let instances = lower_instances(
        module,
        &module_constants_with_overrides(module, &[]),
        &module_parameter_types(module),
        &[],
    )
    .unwrap();
    assert_eq!(instances.len(), 1);
    let evaluated = evaluated_parameter_overrides(&instances[0].parameter_overrides)
        .expect("the derived string parameter is a constant override value");
    assert!(matches!(evaluated["ID"], sv::ir::ConstExpr::Literal(_)));
}

/// The process kernels of `source`, other than declaration initializers.
fn procedure_kernels(source: &str) -> usize {
    let scheduled = schedule_sources(
        &[(source, Path::new("top.sv"))],
        "Top",
        &[],
        &[],
        &[],
        false,
        &celox_frontend_core::ParallelScheduleOptions::default(),
        &FrontendTraceOptions::default(),
        None,
        &mut Vec::new(),
    )
    .unwrap_or_else(|error| panic!("{error}"));
    scheduled
        .scheduled
        .runtime_schema
        .processes
        .iter()
        .filter(|process| process.kind != celox_design::ProcessKind::Initializer)
        .count()
}

/// The targets of the `always_comb` alternatives the modules of `source`
/// lowered, by name.
fn comb_alternatives(source: &str) -> BTreeSet<String> {
    try_comb_alternatives(source, false).unwrap_or_else(|error| panic!("{error}"))
}

fn try_comb_alternatives(
    source: &str,
    four_state: bool,
) -> Result<BTreeSet<String>, FrontendError> {
    let mut trace = FrontendTrace::default();
    schedule_sources(
        &[(source, Path::new("top.sv"))],
        "Top",
        &[],
        &[],
        &[],
        four_state,
        &celox_frontend_core::ParallelScheduleOptions::default(),
        &FrontendTraceOptions {
            sim_modules: true,
            ..Default::default()
        },
        Some(&mut trace),
        &mut Vec::new(),
    )?;
    Ok(trace
        .sim_modules
        .expect("traced modules")
        .values()
        .flat_map(|module| {
            module.comb_alternatives.iter().flat_map(|alternative| {
                alternative
                    .targets
                    .iter()
                    .map(|target| module.variables[&target.id].path.join("."))
            })
        })
        .collect())
}

/// In two-state mode an `always @*` whose variables it alone drives is
/// lowered symbolically like an `always_comb`, with the imperative
/// alternative for a watched target; in four-state mode it also lowers
/// symbolically behind a sticky startup gate (preserving IEEE 1800-2023
/// 9.2.2.2 first-event startup) and keeps the imperative alternative for a
/// watched target, while latching processes stay guarded.
#[test]
fn wildcard_always_is_combinational_in_two_state() {
    let watched = |process: &str| {
        format!(
            "module Top(input bit [7:0] s);
                   bit [7:0] y;
                   {process}
                   initial forever @(y) ;
                 endmodule"
        )
    };
    let wildcard = watched("always @* begin y = 0; if (s[0]) y = s; end");
    assert!(
        try_comb_alternatives(&wildcard, false)
            .unwrap()
            .contains("y")
    );
    assert!(
        try_comb_alternatives(&wildcard, true)
            .unwrap()
            .contains("y")
    );
    let list = watched("always @(s) begin y = 0; if (s[0]) y = s; end");
    assert!(try_comb_alternatives(&list, false).unwrap().contains("y"));
    let latching = watched("always @* if (s[0]) y = s;");
    assert!(
        !try_comb_alternatives(&latching, false)
            .unwrap()
            .contains("y")
    );
    let wildcard_labels = watched(
        "always @* begin y = 0; casez (s) 8'b1???????: y = 1; 8'b01??????: y = 2; endcase end",
    );
    assert!(
        try_comb_alternatives(&wildcard_labels, false)
            .unwrap()
            .contains("y")
    );
    let parts = watched(
        "always @* begin y[3:0] = 0; if (s[0]) y[3:0] = s[3:0]; end
             always @(s) y[7:4] = s[7:4];",
    );
    assert!(try_comb_alternatives(&parts, false).unwrap().contains("y"));
}

/// An `always_comb` that stores a variable twice gets its imperative
/// alternative only where a wait or a flip-flop domain may watch it,
/// directly or through any expression of combinational logic or a port.
#[test]
fn comb_alternatives_only_for_watchable_targets() {
    let multi_store = "always_comb begin y = 0; if (s[0]) y = s; end";
    for (case, body, keeps) in [
        ("unwatched", "bit u; initial forever @(u) ;", false),
        ("source waited", "initial forever @(s) ;", true),
        ("waited", "initial forever @(y) ;", true),
        (
            "part-select",
            "bit [3:0] w; assign w = y[3:0]; initial forever @(w) ;",
            true,
        ),
        (
            "concatenation",
            "bit [15:0] w; assign w = {y, s}; initial forever @(w) ;",
            true,
        ),
        (
            "arithmetic",
            "bit [8:0] w; assign w = y + 9'd1; initial forever @(w) ;",
            true,
        ),
        (
            "aliased clock",
            "bit c; assign c = y[0]; bit q; always_ff @(posedge c) q <= ~q;
                 bit u; initial forever @(u) ;",
            true,
        ),
        (
            "output argument of an expression call",
            "function automatic bit copy(input bit v, output bit o);
                   o = v; return 1;
                 endfunction
                 bit w; always_comb if (copy(y[0], w)) begin end
                 bit q; always_ff @(posedge w) q <= ~q;
                 bit t; initial forever @(t) ;",
            true,
        ),
        (
            "output argument of a nested call",
            "function automatic bit draw(output int o);
                   return $random(o) == 0;
                 endfunction
                 int w; always @* if (draw(w) && y[0]) begin end
                 initial forever @(w) ;",
            true,
        ),
        (
            "argument a system function writes",
            "int w; always @* if ($random(w) == 0 && y[0]) begin end
                 initial forever @(w) ;",
            true,
        ),
        (
            "nonblocking switch",
            "bit [7:0] t; bit u; initial forever @(u) t <= u;",
            true,
        ),
    ] {
        let source = format!(
            "module Top(input bit [7:0] s);
                   bit [7:0] y;
                   {multi_store}
                   {body}
                 endmodule"
        );
        assert_eq!(comb_alternatives(&source).contains("y"), keeps, "{case}");
    }
    let child = "module Child(input bit [7:0] s, output bit [7:0] y);
               always_comb begin y = 0; if (s[0]) y = s; end
             endmodule";
    let port = "module Top(input bit [7:0] s);
               bit [7:0] y;
               Child child(.s(s), .y(y));
               initial forever @(y) ;
             endmodule";
    assert!(
        comb_alternatives(&format!("{child}\n{port}")).contains("y"),
        "child output port"
    );
    // A hierarchical name reaches the variables of another module too.
    let hierarchical = "module Top(input bit [7:0] s);
               Child child(.s(s), .y());
               initial forever @(child.y) ;
             endmodule";
    assert!(
        comb_alternatives(&format!("{child}\n{hierarchical}")).contains("y"),
        "hierarchical name"
    );
}

/// A level list naming the bits of the implicit event expression in
/// other pieces is that expression, whatever the body does with its
/// targets; a list of more bits than the body reads is not, once the
/// body reads a variable it writes.
#[test]
fn level_lists_equal_to_the_implicit_reads_bitwise_are_combinational() {
    let same_bits = "module Top(input bit [31:0] w, input bit [1:0] a, output bit [7:0] y);
               always @(w[7:0] or w[31:8] or a) begin
                 y = 8'd0;
                 case (a)
                   2'd0: y = w[7:0];
                   2'd1: y = w[15:8];
                   2'd2: y = w[23:16];
                   2'd3: y = w[31:24];
                 endcase
               end
               initial begin #1; end
             endmodule";
    assert_eq!(procedure_kernels(same_bits), 1);
    let more_bits = "module Top(input bit [31:0] w, input bit [1:0] a, output bit [7:0] y);
               always @(w[7:0] or w[31:8] or a) y = y ^ w[15:8] ^ {6'd0, a};
               initial begin #1; end
             endmodule";
    assert_eq!(procedure_kernels(more_bits), 2);
}

/// The optimizer may replace the exact decoder only when the selector, labels,
/// physical bit positions and incoming word prove the shift equivalent.
#[test]
fn exact_one_hot_case_builds_a_single_shift() {
    for (selector, range, clear, last, four_state, shifts) in [
        ("s", "3:0", "0", "2'd2", false, 1),
        ("s", "0:3", "0", "2'd2", false, 0),
        ("s", "3:0", "2", "2'd2", false, 0),
        ("s", "3:0", "0", "2'd1", false, 0),
        ("s", "3:0", "0", "2'd2", true, 0),
        ("{1'bx, s[0]}", "3:0", "0", "2'd2", false, 0),
    ] {
        let source = format!(
            "module Top(input logic [1:0] s, output logic [{range}] y);
            always_comb begin y = {clear}; case ({selector})
                2'd3: y[3] = 1; 2'd0: y[0] = 1;
                2'd1: y[1] = 1; {last}: y[2] = 1;
            endcase end endmodule"
        );
        let mut trace = FrontendTrace::default();
        schedule_sources(
            &[(&source, Path::new("one_hot.sv"))],
            "Top",
            &[],
            &[],
            &[],
            four_state,
            &Default::default(),
            &FrontendTraceOptions {
                sim_modules: true,
                ..Default::default()
            },
            Some(&mut trace),
            &mut Vec::new(),
        )
        .unwrap();
        let modules = trace.sim_modules.unwrap();
        let found = modules
            .values()
            .flat_map(|m| m.arena.iter())
            .filter(|n| matches!(n, SLTNode::Binary(_, BinaryOp::Shl, _)))
            .count();
        assert_eq!(found, shifts, "{source} (four_state={four_state})");
    }
}

/// A decoder with a default and an override can join the graph even when
/// its sensitivity covers only part of a word. Omitting a read must still
/// leave it as an event process.
#[test]
fn multi_store_decoder_with_an_exact_level_list_joins_the_graph() {
    for (list, kernels) in [("s[5:4], s[1:0]", 1), ("s[5:4], s[0]", 2)] {
        let source = format!(
            "module Top(input bit [7:0] s, output bit [1:0] y);
            always @({list}) begin
                y = 0;
                if (s[1:0] == 2'b01) y = s[5:4];
            end
            initial #1 $finish;
        endmodule"
        );
        assert_eq!(procedure_kernels(&source), kernels, "{list}");
    }
}

#[test]
fn a_delayed_update_on_selected_bits_remains_an_event_process() {
    let source = "module Top(input bit [7:0] s, output bit [1:0] y);
        always @(s[1:0]) y <= #1 s[1:0];
        initial #2 $finish;
    endmodule";
    assert_eq!(procedure_kernels(source), 2);
}

/// Only the `always @(list)` processes of a combinational loop stay
/// processes; one `initial` block drives each design.
#[test]
fn level_lists_in_a_combinational_loop_stay_processes() {
    for (source, kernels) in [
        (
            "module Top(output bit [7:0] a, b, c);
                   bit [7:0] s;
                   initial begin #1; s = 1; end
                   always @(s, b) a = b + s;
                   always @(a) c = a;
                 endmodule",
            1,
        ),
        (
            "module Top(output bit [7:0] a, b);
                   initial begin #1; a = 1; end
                   always @(a) if (a < 4) b = a;
                   always @(b) if (b < 4) a = b + 1;
                 endmodule",
            3,
        ),
        (
            "module Top(output bit [7:0] a, b);
                   bit [7:0] s;
                   initial begin #1; s = 1; end
                   always @(s or b) a = (b < 4) ? b + s : b;
                   always_comb b = (a < 4) ? a : 8'd3;
                 endmodule",
            2,
        ),
        (
            "module Top(output bit [7:0] a, b, c);
                   bit [7:0] s;
                   initial begin #1; s = 1; end
                   always @(s or b) a = (b < 4) ? b + s : b;
                   assign b = (a < 4) ? a : 8'd3;
                   always @(b) c = b + 8'd10;
                 endmodule",
            2,
        ),
    ] {
        assert_eq!(procedure_kernels(source), kernels, "{source}");
    }
}

#[test]
fn disjoint_level_list_cycles_require_only_one_retry() {
    let source = "module Top(output bit [7:0] a, b, c, d, e);
        bit start;
        initial begin #1; start = 1; end
        always @(start, b) a = b + start;
        assign b = (a < 4) ? a : 8'd3;
        always @(start, d) c = d + start;
        assign d = (c < 6) ? c : 8'd5;
        always @(a, c) e = a + c;
    endmodule";
    SPECIALIZATIONS.set(Some(Vec::new()));
    let kernels = procedure_kernels(source);
    let observations = SPECIALIZATIONS.take().unwrap();
    assert_eq!(kernels, 3, "the acyclic list must stay combinational");
    let lowerings = observations
        .iter()
        .filter(|(_, final_lowering)| *final_lowering)
        .count();
    assert_eq!(lowerings, 2, "one initial schedule and one retry");
}

#[test]
fn level_list_retry_lowers_every_specialization_again() {
    let source = "module Leaf #(parameter N = 8)
                        (input bit [N-1:0] d, output wire [N-1:0] q);
                        for (genvar i = 0; i < N; i++) assign q[i] = ~d[i];
                      endmodule
                      module Top(output bit [7:0] a, b, output wire [7:0] y,
                                 output wire [15:0] z);
                        initial begin #1; a = 1; end
                        always @(a) if (a < 4) b = a;
                        always @(b) if (b < 4) a = b + 1;
                        Leaf #(8) byte_leaf(.d(a), .q(y));
                        Leaf #(16) word_leaf(.d({a, b}), .q(z));
                      endmodule";
    SPECIALIZATIONS.set(Some(Vec::new()));
    let kernels = procedure_kernels(source);
    let observations = SPECIALIZATIONS.take().unwrap();
    assert_eq!(kernels, 3, "the affected level lists remain processes");
    let mut lowered = HashMap::<LoweredSvModuleKey, usize>::default();
    for (key, final_lowering) in observations {
        if final_lowering {
            *lowered.entry(key).or_default() += 1;
        }
    }
    // Scheduling runs without the lowered modules, so the retry lowers the
    // unaffected specializations again too: once per attempt each.
    assert_eq!(lowered.len(), 3, "Top and two distinct Leaf parameters");
    assert!(lowered.values().all(|&count| count == 2), "{lowered:?}");
}

#[test]
fn level_list_retry_demotes_a_split_interconnect_clone() {
    // `Mid` has an interconnect port, so its second instance elaborates a
    // clone of its specialization (`split_shared_interconnect_specializations`).
    // Only that instance closes a loop, through its level list and an
    // assignment that cannot be demoted: the retry demotes the clone alone.
    let source = "module Leaf(output logic [3:0] y);
                        assign y = 4'd5;
                      endmodule
                      module Sink(input logic [3:0] x);
                      endmodule
                      module Mid(input interconnect bus, input bit [7:0] s, b,
                                 output bit [7:0] a);
                        Sink sink(.x(bus));
                        always @(s or b) a = (b < 4) ? b + s : b;
                      endmodule
                      module Top(output bit [7:0] a0, a1, b1);
                        bit [7:0] s;
                        interconnect bus0, bus1;
                        initial begin #1; s = 1; end
                        Leaf l0(.y(bus0));
                        Leaf l1(.y(bus1));
                        Mid m0(.bus(bus0), .s(s), .b(8'd0), .a(a0));
                        Mid m1(.bus(bus1), .s(s), .b(b1), .a(a1));
                        assign b1 = (a1 < 4) ? a1 : 8'd3;
                      endmodule";
    assert_eq!(
        procedure_kernels(source),
        2,
        "the initial block and the clone's list"
    );
}

#[test]
fn only_writers_feeding_a_sampled_event_publish_each_update() {
    use celox_frontend_core::direct::{Action, Interpretation, Lowered};
    let source = r#"
        module Watch(input wire sample, input wire unused, output int seen);
            task automatic run(input bit mask);
                @(posedge (sample ^ mask)) seen++;
            endtask
            initial run(0);
        endmodule
        module Top(output int seen);
            bit pulse, noise;
            wire forwarded;
            assign forwarded = pulse;
            Watch receiver(.sample(forwarded), .unused(noise), .seen(seen));
            initial begin
                #5; noise = 1; pulse = 1; pulse = 0; noise = 0;
            end
        endmodule"#;
    for four_state in [false, true] {
        let Lowered::Direct(plan) = lower_sources(
            &[(source, Path::new("publish.sv"))],
            "Top",
            &[],
            &[],
            &[],
            four_state,
            Default::default,
            &FrontendTraceOptions::default(),
            None,
            false,
            &mut Vec::new(),
            Default::default(),
            &[],
            Interpretation::Timed,
        )
        .unwrap() else {
            panic!("expected direct execution");
        };
        let writers: Vec<_> = plan
            .processes
            .iter()
            .flat_map(|p| p.actions.windows(2))
            .filter(|pair| matches!(pair[1], Action::PublishOutput))
            .map(|pair| {
                let Action::Assign(slot, _) = pair[0] else {
                    panic!("expected a writer")
                };
                plan.variables[slot].path.last().unwrap().as_str()
            })
            .collect();
        assert_eq!(writers, ["pulse", "pulse"]);
    }
}

#[test]
fn timed_edges_sharing_writes_keep_process_waits() {
    use celox_frontend_core::direct::{Interpretation, Lowered};
    for (body, count) in [
        (
            "always @(posedge c) q <= d; always @(negedge c) q <= ~d;",
            2,
        ),
        ("always @* q = d; always @(negedge c) q <= 1;", 2),
        (
            "logic p;
          function pick(input a); reg v; begin if (a) v=a; pick=v; end endfunction
          always @(posedge c) p <= pick(d); always @(posedge c) q <= pick(p);",
            2,
        ),
        (
            "logic p;
          function pick(input a); reg v; begin v=a; pick=v; end endfunction
          always @(posedge c) p <= pick(d); always @(posedge c) q <= pick(p);",
            0,
        ),
        (
            "logic [3:0] a; always @(posedge c) a[0] <= d;
          always @(negedge c) a[3] <= d; assign q = a[3];",
            0,
        ),
    ] {
        let source = format!("module Top(input logic c,d, output logic q); {body} endmodule");
        for four_state in [false, true] {
            let plan = lower_sources(
                &[(&source, Path::new("writers.sv"))],
                "Top",
                &[],
                &[],
                &[],
                four_state,
                Default::default,
                &FrontendTraceOptions::default(),
                None,
                false,
                &mut Vec::new(),
                Default::default(),
                &[],
                Interpretation::Timed,
            )
            .unwrap();
            let Lowered::Direct(plan) = plan else {
                panic!("expected a direct plan");
            };
            let waiting = plan
                .processes
                .iter()
                .filter(|p| !p.waits.is_empty())
                .count();
            assert_eq!(waiting, count, "{body} (four_state={four_state})");
            assert_eq!(
                plan.ff.is_empty(),
                count != 0,
                "{body} (four_state={four_state})"
            );
        }
    }
}

#[test]
fn independent_discovery_publishes_the_same_timed_plan_in_source_order() {
    use celox_frontend_core::direct::{Interpretation, Lowered};
    use std::fmt::Write;
    let mut modules = String::new();
    let mut source = String::from("module Top(input logic clk);");
    let mut names = Vec::new();
    for n in 0..11 {
        let width = if n % 3 == 0 { 6 } else { n + 1 };
        let generated = match n {
            7 => "for (genvar i=0; i<2; ++i) begin: g wire local_clk = clk; end",
            10 => {
                "generate for (genvar i=0; i<3; ++i) begin: g wire local_clk = clk; end endgenerate"
            }
            _ => "",
        };
        write!(
            modules,
            "module M{n}(input logic clk, output logic [{width}:0] q);
            logic [{width}:0] r[0:3]; always @(posedge clk) begin
              r[0] <= q; q <= r[0] + 1; end {generated} endmodule "
        )
        .unwrap();
        write!(
            source,
            "wire [{width}:0] a{n}; M{n} u{n} (.clk(clk),.q(a{n})); "
        )
        .unwrap();
        names.push(format!("M{n}"));
    }
    source.push_str("endmodule ");
    source.push_str(&modules);
    let parsed = sv::ParsedSource::parse(&source, Path::new("siblings.sv")).unwrap();
    assert_eq!(parsed.module_workload("M0").0, 0);
    assert_eq!(parsed.module_workload("M7").0, 1);
    assert_eq!(parsed.module_workload("M10").0, 1);
    assert_eq!(parsed.module_workload("Missing"), (0, 0));
    let compile = |source: &str, workers| {
        INDEPENDENT.set(Some(Vec::new()));
        let mut warnings = Vec::new();
        let plan = lower_sources(
            &[(source, Path::new("siblings.sv"))],
            "Top",
            &[],
            &[],
            &[],
            true,
            || celox_frontend_core::ParallelScheduleOptions {
                compile_workers: workers,
                ..Default::default()
            },
            &FrontendTraceOptions::default(),
            None,
            false,
            &mut warnings,
            Default::default(),
            &[],
            Interpretation::Timed,
        );
        let result = match plan {
            Ok(Lowered::Direct(plan)) => Ok(format!(
                "{:?} {:?} {:?} {:?} {:?}",
                plan.instances, plan.variables, plan.comb, plan.ff, plan.processes
            )),
            Ok(Lowered::Scheduled(_)) => panic!("expected a direct plan"),
            Err(error) => Err(error.to_string()),
        };
        (result, format!("{warnings:?}"), INDEPENDENT.take().unwrap())
    };
    let (serial, warnings, single) = compile(&source, 1);
    assert!(single.is_empty());
    assert!(serial.is_ok(), "{serial:?}");
    for workers in [2, 5] {
        let (result, found, used) = compile(&source, workers);
        assert_eq!(used, names);
        assert_eq!(result, serial);
        assert_eq!(found, warnings);
    }

    // Discovery may complete siblings in either order. The first error
    // must still name the first undeclared child.
    let invalid = source
        .replace("M1 u1", "MissingEarly u1")
        .replace("M4 u4", "MissingLate u4");
    let error = compile(&invalid, 1).0.unwrap_err();
    assert!(error.contains("MissingEarly"), "{error}");
    assert_eq!(compile(&invalid, 4).0.unwrap_err(), error);
}

#[test]
fn hierarchy_discovery_analyses_are_reused_by_parameter_identity() {
    let source = "module Leaf #(parameter N = 8)
                        (input bit [N-1:0] d, output wire [N-1:0] q);
                        for (genvar i = 0; i < N; i++) assign q[i] = ~d[i];
                      endmodule
                      module Top(input bit [15:0] d, output wire [7:0] y,
                                 output wire [15:0] z);
                        Leaf #(8) byte_leaf(.d(d[7:0]), .q(y));
                        Leaf #(16) word_leaf(.d(d), .q(z));
                      endmodule";
    for four_state in [false, true] {
        ANALYSES.set(Some(Vec::new()));
        SPECIALIZATIONS.set(Some(Vec::new()));
        let result = schedule_sources(
            &[(source, Path::new("discovery.sv"))],
            "Top",
            &[],
            &[],
            &[],
            four_state,
            &celox_frontend_core::ParallelScheduleOptions::default(),
            &FrontendTraceOptions::default(),
            None,
            &mut Vec::new(),
        );
        let observations = ANALYSES.take().unwrap();
        let lowerings = SPECIALIZATIONS.take().unwrap();
        result.unwrap_or_else(|error| panic!("{error}"));
        let mut counts = HashMap::<LoweredSvModuleKey, usize>::default();
        for key in observations {
            *counts.entry(key).or_default() += 1;
        }
        assert_eq!(
            lowerings.len(),
            3,
            "lower each specialization only for execution"
        );
        assert!(
            lowerings.iter().all(|(_, final_lowering)| *final_lowering),
            "hierarchy discovery must not lower executable bodies: {lowerings:?}"
        );
        assert_eq!(counts.len(), 3, "Top and two Leaf parameterizations");
        assert!(counts.values().all(|&count| count == 1), "{counts:?}");
    }
}

#[test]
fn discovery_reuse_keeps_hierarchical_resolution_separate() {
    let source = "module Leaf(input bit [7:0] d, output wire [7:0] q);
                        assign q = d + 1;
                      endmodule
                      module Top(input bit [7:0] d, output wire [7:0] y);
                        Leaf leaf(.d(d), .q());
                        assign y = leaf.q;
                      endmodule";
    for four_state in [false, true] {
        ANALYSES.set(Some(Vec::new()));
        let result = schedule_sources(
            &[(source, Path::new("hierarchical-discovery.sv"))],
            "Top",
            &[],
            &[],
            &[],
            four_state,
            &celox_frontend_core::ParallelScheduleOptions::default(),
            &FrontendTraceOptions::default(),
            None,
            &mut Vec::new(),
        );
        let observations = ANALYSES.take().unwrap();
        result.unwrap_or_else(|error| panic!("{error}"));
        let count = |name: &str| observations.iter().filter(|key| key.name == name).count();
        assert_eq!(count("Leaf"), 1, "reuse the independent child analysis");
        assert!(count("Top") >= 2, "resolve the parent's hierarchical names");
    }
}

#[test]
fn power_signedness_follows_base_with_self_determined_exponent() {
    let variables = HashMap::default();
    let names = VariableNames::default();
    let parameters = HashMap::default();
    for (base, exponent, signed) in [
        ("2", "4'd2", true),
        ("8'shfd", "4'd3", true),
        ("8'd2", "2", false),
    ] {
        let expression = sv::ir::Expr::Binary {
            left: Box::new(sv::ir::Expr::Literal(base.into())),
            op: sv::ir::BinaryOp::Pow,
            right: Box::new(sv::ir::Expr::Literal(exponent.into())),
        };
        assert_eq!(
            sv_expr_is_signed_with_parameters(&expression, &variables, &names, &parameters),
            signed,
            "expression: {base} ** {exponent}"
        );
    }
}

#[test]
fn select_sources_adds_nested_offsets_and_keeps_computed_dependencies() {
    let nested = sv::ir::Expr::Select {
        expr: Box::new(sv::ir::Expr::Ident("a".to_string())),
        msb: sv::ir::ConstExpr::Literal("15".to_string()),
        lsb: sv::ir::ConstExpr::Literal("8".to_string()),
        signed: false,
    };
    let nested_sources = HashSet::from_iter([VarAtomBase::new(1u8, 8, 15)]);
    let narrowed = select_sources(&nested, nested_sources, BitAccess::new(0, 0)).unwrap();
    assert_eq!(narrowed, HashSet::from_iter([VarAtomBase::new(1u8, 8, 8)]));

    let computed = sv::ir::Expr::Binary {
        left: Box::new(sv::ir::Expr::Ident("a".to_string())),
        op: sv::ir::BinaryOp::Add,
        right: Box::new(sv::ir::Expr::Ident("b".to_string())),
    };
    let computed_sources =
        HashSet::from_iter([VarAtomBase::new(1u8, 0, 7), VarAtomBase::new(2u8, 0, 7)]);
    assert_eq!(
        select_sources(&computed, computed_sources.clone(), BitAccess::new(7, 7)).unwrap(),
        computed_sources
    );
}

/// The names the subroutines of a long chain of calls write are kept once
/// for each subroutine, not once for each subroutine that reaches them, and
/// a subroutine writes what its callees do.
#[test]
fn written_names_of_a_call_chain_grow_with_the_chain() {
    const LENGTH: usize = 300;
    let mut source = String::from("module top;\n");
    for index in 0..LENGTH {
        source.push_str(&format!("  int g{index};\n"));
    }
    for index in (0..LENGTH).rev() {
        let call = if index + 1 < LENGTH {
            format!(" f{}();", index + 1)
        } else {
            String::new()
        };
        source.push_str(&format!(
            "  function automatic void f{index}(); g{index} = 1;{call} endfunction\n"
        ));
    }
    source.push_str("  initial f0();\nendmodule\n");
    let ir = sv::analyze_source(&source, Path::new("chain.sv")).unwrap();
    let module = &ir.modules()[0];
    let scan = DriverScan::of(module);
    let names = WrittenNames::of(&scan, module.subroutines().iter().map(Arc::as_ref));
    let find = |name: &str| {
        module
            .subroutines()
            .iter()
            .find(|subroutine| subroutine.name.ends_with(name))
            .map(|subroutine| subroutine.name.clone())
            .unwrap_or_else(|| panic!("subroutine {name}"))
    };
    let variable = |index: usize| {
        let mut written = HashSet::default();
        kernel_written_names(
            &scan,
            &module
                .subroutines()
                .iter()
                .find(|subroutine| subroutine.name == find(&format!("f{index}")))
                .unwrap()
                .body,
            &mut written,
            &mut HashSet::default(),
            0,
            &mut None,
        );
        written
            .into_iter()
            .find(|name| name.ends_with(&format!("g{index}")))
            .unwrap_or_else(|| panic!("the variable g{index}"))
    };
    let (first, last) = (variable(0), variable(LENGTH - 1));
    assert_eq!(names.writes(&find("f0"), &last), Some(true));
    assert_eq!(
        names.writes(&find(&format!("f{}", LENGTH - 1)), &first),
        Some(false)
    );
    // One written name and at most one call for each subroutine.
    assert!(names.entries() <= 2 * LENGTH, "{} entries", names.entries());
}

#[test]
#[should_panic(expected = "internal error: the lowering of `p` names `count%1%ab@0`")]
fn a_lookup_of_a_local_the_state_module_does_not_carry_stops() {
    let names = VariableNames {
        names: HashMap::default(),
        module: "p".into(),
        pruned: vec!["count%1%ab@0".to_owned()].into(),
    };
    names.get("count%1%ab@0");
}

#[test]
fn a_lookup_of_a_name_no_module_carries_misses() {
    let names = VariableNames {
        names: HashMap::default(),
        module: "p".into(),
        pruned: vec!["count%1%ab@0".to_owned()].into(),
    };
    assert!(names.get("other").is_none());
}

/// Schedule `source` with the scan of constant calls leaving out the
/// functions named `missed`, as if it had missed them, and with misses
/// failing the analysis as in a release build.
fn schedule_missing(
    source: &str,
    missed: &str,
) -> (
    Result<ScheduledRtlOutput, FrontendError>,
    Vec<crate::FrontendWarning>,
) {
    let mut warnings = Vec::new();
    let scheduled = schedule_sources_with_options(
        &[(source, Path::new("top.sv"))],
        "Top",
        &[],
        &[],
        &[],
        false,
        &celox_frontend_core::ParallelScheduleOptions::default(),
        &FrontendTraceOptions::default(),
        None,
        &mut warnings,
        sv::AnalysisOptions {
            constant_call_scan_miss: Some(Arc::from(missed)),
            ..sv::AnalysisOptions::default()
        },
    );
    (scheduled, warnings)
}

#[test]
fn a_constant_call_the_scan_missed_costs_a_second_analysis() {
    // The scan misses `width`, which a constant expression calls: the
    // analysis with the scan fails, and the design is analyzed again with
    // every function lowered, which compiles it, with a warning.
    let (scheduled, warnings) = schedule_missing(
        "module Top(output logic [width()-1:0] x);
            function automatic int width(); return 4; endfunction
            localparam int W = width();
            assign x = '1;
        endmodule",
        "width",
    );
    assert!(scheduled.is_ok(), "{:?}", scheduled.err());
    let missed: Vec<_> = warnings
        .iter()
        .filter_map(|warning| match &warning.kind {
            crate::FrontendWarningKind::ConstantCallScanMiss { error } => Some(error.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(missed.len(), 1, "{warnings:?}");
    assert!(missed[0].contains("width"), "{}", missed[0]);
    assert!(warnings[0].to_string().contains("please report"));
}

#[test]
fn a_design_that_fails_without_the_scan_too_keeps_its_error() {
    // An error the scan does not cause is the error of the analysis with
    // every function lowered, and warns of no miss.
    let (scheduled, warnings) = schedule_missing(
        "module Top(output int x);
            assign x = missing;
        endmodule",
        "width",
    );
    assert!(scheduled.is_err());
    assert!(
        !warnings.iter().any(|warning| matches!(
            warning.kind,
            crate::FrontendWarningKind::ConstantCallScanMiss { .. }
        )),
        "{warnings:?}"
    );
}

/// Schedule `sources` with top `Top` and override `W = call()`.
fn schedule_overriding(
    sources: &[(&str, &Path)],
    call: &str,
    analysis_options: sv::AnalysisOptions,
) -> (
    Result<ScheduledRtlOutput, FrontendError>,
    Vec<crate::FrontendWarning>,
) {
    let mut warnings = Vec::new();
    let scheduled = schedule_sources_with_parameter_expressions(
        sources,
        "Top",
        &[(
            "W".to_owned(),
            sv::ir::ConstExpr::Function {
                callee: sv::ir::Callee::Subroutine(call.into()),
                args: Vec::new(),
                site: None,
            },
        )],
        &[],
        &[],
        false,
        &celox_frontend_core::ParallelScheduleOptions::default(),
        &FrontendTraceOptions::default(),
        None,
        &mut warnings,
        analysis_options,
        &[],
    );
    (scheduled, warnings)
}

#[test]
fn parameter_overrides_that_call_functions_lower_them_all() {
    // The scan of the constant calls does not see the overrides a caller
    // supplies; an override that calls a function lowers every function for
    // constant evaluation, without a miss, so that it is analyzed as with
    // every function lowered. (Such an override is rejected either way.)
    let sources = [
        (
            "package p;
                function automatic int w(); int r = 0; for (int i = 0; i < 3; i++) r++; return r; endfunction
            endpackage",
            Path::new("p.sv"),
        ),
        (
            "module Top #(parameter int W = 1)(output logic [W-1:0] x);
                assign x = '1;
            endmodule",
            Path::new("top.sv"),
        ),
    ];
    let (scheduled, warnings) =
        schedule_overriding(&sources, "p::w", sv::AnalysisOptions::default());
    let (lowered, _) = schedule_overriding(
        &sources,
        "p::w",
        sv::AnalysisOptions {
            lower_all_constant_functions: true,
            ..sv::AnalysisOptions::default()
        },
    );
    assert_eq!(
        scheduled.as_ref().err().map(ToString::to_string),
        lowered.as_ref().err().map(ToString::to_string)
    );
    assert!(
        !warnings.iter().any(|warning| matches!(
            warning.kind,
            crate::FrontendWarningKind::ConstantCallScanMiss { .. }
        )),
        "{warnings:?}"
    );
}

#[test]
fn timed_descendants_share_one_body_per_process() {
    use celox_frontend_core::direct::{Action, Interpretation, Lowered};
    let source = r#"`timescale 1fs/1fs
module Top(output int a, b);
    task automatic wait_value(input int x, output int y);
        int held = x;
        #11;
        y = held;
    endtask
    task automatic store(input int x, output int y);
        wait_value(x, y);
    endtask
    task automatic recurse(input int depth);
        if (depth > 0) begin
            recurse(depth - 1);
            #1;
        end else begin
            store(11, a);
            store(21, a);
        end
    endtask
    int n = 2;
    initial recurse(n);
    initial begin
        #1;
        store(12, b);
        store(22, b);
    end
endmodule"#;
    let Lowered::Direct(plan) = lower_sources(
        &[(source, Path::new("nested.sv"))],
        "Top",
        &[],
        &[],
        &[],
        false,
        Default::default,
        &FrontendTraceOptions::default(),
        None,
        false,
        &mut Vec::new(),
        Default::default(),
        &[],
        Interpretation::Timed,
    )
    .unwrap() else {
        panic!("expected direct execution")
    };
    // One caller recurses and the other doesn't. Both must share the
    // timed body at their two call sites, including the indirect wait.
    let copies: Vec<_> = plan
        .processes
        .iter()
        .map(|p| {
            p.actions
                .iter()
                .filter(|a| matches!(a, Action::Delay(11)))
                .count()
        })
        .filter(|&count| count != 0)
        .collect();
    assert_eq!(copies, [1, 1]);
}

#[test]
fn wide_packed_2d_array_uses_indexed_loads_and_element_stores() {
    let source = r#"
module Top(
    input logic clk,
    input logic we,
    input logic [3:0] widx,
    input logic [3:0] ridx,
    input logic [31:0] wdata,
    input logic [25:0] wtag,
    output logic [31:0] rdata,
    output logic [25:0] rtag
);
    logic [15:0][31:0] targets;
    logic [15:0][25:0] tags;

    always_ff @(posedge clk) begin
        if (we) begin
            targets[widx] <= wdata;
            tags[widx] <= wtag;
        end
    end

    assign rdata = targets[ridx];
    assign rtag = tags[ridx];
endmodule
"#;
    use celox_frontend_core::direct::{Interpretation, Lowered};
    for four_state in [false, true] {
        let Lowered::Scheduled(lowered) = lower_sources(
            &[(source, Path::new("packed_2d.sv"))],
            "Top",
            &[],
            &[],
            &[],
            four_state,
            Default::default,
            &FrontendTraceOptions::default(),
            None,
            false,
            &mut Vec::new(),
            Default::default(),
            &[],
            Interpretation::Disabled,
        )
        .unwrap() else {
            panic!("expected scheduled RTL")
        };
        let mut element_stores = 0usize;
        for (_, units) in lowered
            .scheduled
            .sir
            .updates
            .groups(celox_sir::UpdateEntry::Transition)
            .chain(
                lowered
                    .scheduled
                    .sir
                    .updates
                    .groups(celox_sir::UpdateEntry::Sample),
            )
        {
            for eu in units {
                for block in eu.blocks.values() {
                    for inst in &block.instructions {
                        if matches!(
                            inst,
                            celox_sir::SIRInstruction::Store(
                                _,
                                celox_sir::SIROffset::Element {
                                    element_width: 32 | 26,
                                    ..
                                },
                                32 | 26,
                                ..
                            )
                        ) {
                            element_stores += 1;
                        }
                    }
                }
            }
        }
        assert!(
            element_stores >= 2,
            "four_state={four_state}: expected wide packed 2D array writes to lower to SIROffset::Element stores, got {element_stores}"
        );
        let indexed_loads = lowered
            .scheduled
            .sir
            .updates
            .observe
            .iter()
            .flat_map(|eu| eu.blocks.values())
            .flat_map(|block| &block.instructions)
            .filter(|inst| {
                matches!(
                    inst,
                    celox_sir::SIRInstruction::Load(
                        _,
                        _,
                        celox_sir::SIROffset::Dynamic(_),
                        32 | 26
                    )
                )
            })
            .count();
        assert!(
            indexed_loads >= 2,
            "four_state={four_state}: expected wide packed 2D array reads to lower to SIROffset::Dynamic loads, got {indexed_loads}"
        );
    }
}

#[test]
fn two_state_casez_lowers_to_multilevel_switch_and_deduplicates_default_arms() {
    // Models a RISC-V style decoder where all arms share opcode [6:0],
    // OP-IMM arms further dispatch on funct3 [14:12], an illegal shamt[5]=1
    // arm shadows a later wildcard slli arm, and many unsupported opcodes
    // share the exact same default handler.
    let source = r#"
module Top(
    input  logic        clk,
    input  logic [31:0] icode,
    output logic [7:0]  kind
);
    always_ff @(posedge clk) begin
        casez (icode)
            32'b???????_?????_?????_???_?????_0110111: kind <= 8'h01; // LUI
            32'b???????_?????_?????_???_?????_0010111: kind <= 8'h02; // AUIPC
            32'b???????_?????_?????_???_?????_1101111: kind <= 8'h03; // JAL
            32'b???????_?????_?????_000_?????_1100111: kind <= 8'h04; // JALR
            32'b???????_?????_?????_000_?????_0010011: kind <= 8'h10; // ADDI
            32'b???????_?????_?????_010_?????_0010011: kind <= 8'h12; // SLTI
            32'b???????_?????_?????_011_?????_0010011: kind <= 8'h13; // SLTIU
            32'b???????_?????_?????_100_?????_0010011: kind <= 8'h14; // XORI
            32'b???????_?????_?????_110_?????_0010011: kind <= 8'h16; // ORI
            32'b???????_?????_?????_111_?????_0010011: kind <= 8'h17; // ANDI
            32'b0000001_?????_?????_001_?????_0010011: kind <= 8'hff; // illegal SLLI (shadows wildcard)
            32'b000000?_?????_?????_001_?????_0010011: kind <= 8'h11; // SLLI
            32'b???????_?????_?????_000_?????_0000011: kind <= 8'h20; // LB
            32'b???????_?????_?????_001_?????_0000011: kind <= 8'h21; // LH
            32'b???????_?????_?????_010_?????_0000011: kind <= 8'h22; // LW
            // Unsupported opcodes sharing the default body:
            32'b???????_?????_?????_???_?????_0011011: kind <= 8'hff;
            32'b???????_?????_?????_???_?????_0111011: kind <= 8'hff;
            32'b???????_?????_?????_???_?????_0000111: kind <= 8'hff;
            32'b???????_?????_?????_???_?????_0100111: kind <= 8'hff;
            default:                                   kind <= 8'hff;
        endcase
    end
endmodule
"#;
    let output = schedule_sources(
        &[(source, Path::new("decoder.sv"))],
        "Top",
        &[],
        &[],
        &[],
        false,
        &celox_frontend_core::ParallelScheduleOptions::default(),
        &FrontendTraceOptions::default(),
        None,
        &mut Vec::new(),
    )
    .unwrap();

    let mut switches = 0usize;
    let mut default_stores = 0usize;
    for (_, units) in output
        .scheduled
        .sir
        .updates
        .groups(celox_sir::UpdateEntry::Transition)
        .chain(
            output
                .scheduled
                .sir
                .updates
                .groups(celox_sir::UpdateEntry::Sample),
        )
    {
        for eu in units {
            eu.verify();
            for block in eu.blocks.values() {
                if matches!(block.terminator, celox_sir::SIRTerminator::Switch { .. }) {
                    switches += 1;
                }
                for inst in &block.instructions {
                    if let celox_sir::SIRInstruction::Imm(_, val) = inst
                        && val.payload == BigUint::from(0xffu8)
                        && val.mask == BigUint::default()
                    {
                        default_stores += 1;
                    }
                }
            }
        }
    }
    assert!(
        switches >= 2,
        "expected multi-level Switch terminators (opcode + funct3), got {switches}"
    );
    assert_eq!(
        default_stores, 1,
        "expected duplicate default arms to share one lowered default block"
    );
}

#[test]
fn two_state_casez_merges_tasks_with_unused_string_formals_and_cubes() {
    // Models rvdasm.sv under `-D SYNTHESIS`: tasks accept an unused `input
    // string` mnemonic formal. All 8 funct3 encodings for funct7=0 share one
    // effective body and merge into a single funct7 check with no funct3 switch.
    let source = r#"
module Top(
    input  logic        clk,
    input  logic [31:0] icode,
    output logic [3:0]  kind
);
    task automatic t_alu_r(input string name, input logic sub);
        kind <= sub ? 4'h2 : 4'h1;
    endtask
    task automatic t_branch(input string name);
        kind <= 4'h3;
    endtask
    task automatic t_udef;
        kind <= 4'hf;
    endtask

    always_ff @(posedge clk) begin
        casez (icode)
            32'b0000000??????????000?????0110011: t_alu_r("add", 1'b0);
            32'b0000000??????????001?????0110011: t_alu_r("sll", 1'b0);
            32'b0000000??????????010?????0110011: t_alu_r("slt", 1'b0);
            32'b0000000??????????011?????0110011: t_alu_r("sltu", 1'b0);
            32'b0000000??????????100?????0110011: t_alu_r("xor", 1'b0);
            32'b0000000??????????101?????0110011: t_alu_r("srl", 1'b0);
            32'b0000000??????????110?????0110011: t_alu_r("or", 1'b0);
            32'b0000000??????????111?????0110011: t_alu_r("and", 1'b0);
            32'b0100000??????????000?????0110011: t_alu_r("sub", 1'b1);
            32'b0100000??????????101?????0110011: t_alu_r("sra", 1'b1);
            32'b?????????????????000?????1100011: t_branch("beq");
            32'b?????????????????001?????1100011: t_branch("bne");
            32'b?????????????????100?????1100011: t_branch("blt");
            32'b?????????????????101?????1100011: t_branch("bge");
            32'b?????????????????110?????1100011: t_branch("bltu");
            32'b?????????????????111?????1100011: t_branch("bgeu");
            default:                              t_udef;
        endcase
    end
endmodule
"#;
    let output = schedule_sources(
        &[(source, Path::new("rvdasm_mini.sv"))],
        "Top",
        &[],
        &[],
        &[],
        false,
        &celox_frontend_core::ParallelScheduleOptions::default(),
        &FrontendTraceOptions::default(),
        None,
        &mut Vec::new(),
    )
    .unwrap();

    let mut total_blocks = 0usize;
    let mut switches = 0usize;
    for (_, units) in output
        .scheduled
        .sir
        .updates
        .groups(celox_sir::UpdateEntry::Transition)
        .chain(
            output
                .scheduled
                .sir
                .updates
                .groups(celox_sir::UpdateEntry::Sample),
        )
    {
        for eu in units {
            eu.verify();
            total_blocks += eu.blocks.len();
            for block in eu.blocks.values() {
                if matches!(block.terminator, celox_sir::SIRTerminator::Switch { .. }) {
                    switches += 1;
                }
            }
        }
    }
    assert_eq!(
        switches, 0,
        "after merging unused string formals and cubes, 2 opcodes should need no funct3 Switch"
    );
    assert!(
        total_blocks <= 16,
        "expected merged 16-arm decoder to collapse to <= 16 SIR blocks, got {total_blocks}"
    );
}
