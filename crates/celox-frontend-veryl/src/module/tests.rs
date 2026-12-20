use num_bigint::{BigInt, BigUint};
use veryl_analyzer::{
    Analyzer, Context, attribute_table,
    ir::{Component, Declaration, Expression, Factor, Ir, Op, Statement, VarId},
    symbol_table,
};
use veryl_metadata::Metadata;
use veryl_parser::Parser;

use super::SLTNodeArena;
use super::{
    collect_parent_output_address_sources, collect_port_sources,
    uses_named_external_port_associations,
};
use crate::HashMap;
use celox_design::{BinaryOp, BitAccess, VarAtomBase};
use celox_slt::{SLTForFoldGroupState, SLTNode};

#[test]
fn selected_positional_external_ports_are_not_treated_as_formal_names() {
    assert!(!uses_named_external_port_associations(&["a[7:0]", "y"]));
}

#[test]
fn positional_ternary_external_ports_are_not_treated_as_formal_names() {
    assert!(!uses_named_external_port_associations(&[
        "if sel ? a : b",
        "y",
    ]));
}

fn parse_top_module(code: &str) -> veryl_analyzer::ir::Module {
    symbol_table::clear();
    attribute_table::clear();

    let metadata = Metadata::create_default("prj").unwrap();
    let parser = Parser::parse(code, &"").unwrap();
    let analyzer = Analyzer::new(&metadata);
    let mut context = Context::default();
    let mut ir = Ir::default();
    assert!(analyzer.analyze_pass1("prj", &parser.veryl).is_empty());
    assert!(Analyzer::analyze_post_pass1().is_empty());
    assert!(
        analyzer
            .analyze_pass2(&parser.veryl, &mut context, Some(&mut ir))
            .is_empty()
    );
    assert!(Analyzer::analyze_post_pass2(&ir).is_empty());

    let top = veryl_parser::resource_table::insert_str("Top");
    ir.components
        .into_iter()
        .find_map(|component| match component {
            Component::Module(module) if module.name == top => Some(module),
            _ => None,
        })
        .expect("Top module not found")
}

#[test]
fn memory_extraction_does_not_execute_testbench_only_loops() {
    let module = parse_top_module(
        "#[test(Top)] module Top { var x: u32; initial {
                for i in 0..32 { if i <: 16 { x = i; } }
                $assert(x == 15);
            } }",
    );
    let mut context = Context::default();
    context.variables = module.variables.clone();
    let before: Vec<_> = context
        .variables
        .iter()
        .map(|(id, var)| (*id, var.get_value(&[]).cloned()))
        .collect();
    for declaration in &module.declarations {
        if let Declaration::Initial(initial) = declaration {
            for stmt in &initial.statements {
                super::visit_initial_statement(stmt, &mut context, &mut |_, _, _| {
                    panic!("no memory initialization in this testbench")
                })
                .unwrap();
            }
        }
    }
    // Walking a runtime loop used to overwrite its induction variable
    // during memory extraction, even though it contained no readmemh.
    for (id, value) in before {
        assert_eq!(context.variables[&id].get_value(&[]), value.as_ref());
    }
}

#[test]
fn value_type_check_handles_deep_statement_chains() {
    // Exercise only the checker: parsing and dropping deeply recursive IR
    // have their own traversal constraints.
    std::thread::Builder::new()
        .stack_size(2 * 1024 * 1024)
        .spawn(|| {
            use veryl_analyzer::ir::{Expression, IfStatement, Statement};
            use veryl_analyzer::value::Value;
            let mut module =
                parse_top_module("module Top(a: input logic, q: output logic) { assign q = a; }");
            let Declaration::Comb(comb) = &mut module.declarations[0] else {
                panic!("expected combinational declaration");
            };
            let mut body = std::mem::take(&mut comb.statements);
            for depth in 0..4096 {
                let (true_side, false_side) = if depth % 2 == 0 {
                    (body, Vec::new())
                } else {
                    (Vec::new(), body)
                };
                body = vec![Statement::If(IfStatement {
                    cond: Expression::create_value(Value::new(1, 1, false), Default::default()),
                    true_side,
                    false_side,
                    token: Default::default(),
                })];
            }
            comb.statements = body;
            let result = crate::value_type_check::check_module(&module);
            let Declaration::Comb(comb) = &mut module.declarations[0] else {
                unreachable!()
            };
            let mut pending = std::mem::take(&mut comb.statements);
            while let Some(statement) = pending.pop() {
                if let Statement::If(branch) = statement {
                    pending.extend(branch.true_side);
                    pending.extend(branch.false_side);
                }
            }
            result.unwrap();
        })
        .unwrap()
        .join()
        .unwrap();
}

#[test]
fn output_address_sources_include_runtime_power_exponent() {
    let mut module = parse_top_module(
        r#"
module Top (
    base: input logic<2>,
    idx: input logic,
    q: output logic<4>,
    data: output logic<2>,
) {
    function exponent (x: input logic, y: output logic) -> logic {
        y = x;
        return 1'b1;
    }
    always_comb {
        data = 2'b0;
        q = exponent(idx, data[idx]);
        q = base ** 2;
    }
}
"#,
    );
    let comb = module
        .declarations
        .iter_mut()
        .find_map(|declaration| match declaration {
            Declaration::Comb(comb) => Some(comb),
            _ => None,
        })
        .expect("No always_comb found in Top");
    let Statement::Assign(seed) = &comb.statements[1] else {
        panic!("expected seed assignment");
    };
    let seed = seed.expr.clone();
    let Expression::Term(seed_factor) = &seed else {
        panic!("expected function call expression");
    };
    let Factor::FunctionCall(call) = seed_factor.as_ref() else {
        panic!("expected function call expression");
    };
    let data_id = call
        .outputs
        .values()
        .flatten()
        .next()
        .expect("missing output actual")
        .id;
    let Statement::Assign(pow_assign) = &mut comb.statements[2] else {
        panic!("expected power assignment");
    };
    let Expression::Binary(_, Op::Pow, exponent, _) = &mut pow_assign.expr else {
        panic!("expected power expression");
    };
    **exponent = seed;
    let expression = pow_assign.expr.clone();

    let mut arena = SLTNodeArena::new();
    let mut sources = HashMap::default();
    collect_parent_output_address_sources(
        &module,
        &Default::default(),
        &expression,
        &mut arena,
        &mut sources,
    )
    .unwrap();
    assert!(sources.contains_key(&data_id));
}

#[test]
fn for_fold_group_port_sources_keep_initial_but_hide_scoped_updates() {
    let loop_id = VarId::default();
    let mut state_id = loop_id;
    state_id.inc();
    let mut external_id = state_id;
    external_id.inc();
    let loop_addr = loop_id;
    let state_addr = state_id;
    let external_addr = external_id;

    let mut arena = SLTNodeArena::new();
    let input = |arena: &mut SLTNodeArena<VarId>, variable| {
        arena
            .alloc(SLTNode::Input {
                variable,
                signed: false,
                index: Vec::new(),
                access: BitAccess::new(0, 7),
            })
            .unwrap()
    };
    let guard = arena
        .alloc(SLTNode::Constant(
            BigUint::from(1u8),
            BigUint::from(0u8),
            1,
            false,
        ))
        .unwrap();
    let initial = input(&mut arena, state_addr);
    let state_input = input(&mut arena, state_addr);
    let loop_input = input(&mut arena, loop_addr);
    let external_input = input(&mut arena, external_addr);
    let uncovered_state_input = arena
        .alloc(SLTNode::Input {
            variable: state_addr,
            signed: false,
            index: Vec::new(),
            access: BitAccess::new(8, 15),
        })
        .unwrap();
    let scoped_sum = arena
        .alloc(SLTNode::Binary(state_input, BinaryOp::Add, loop_input))
        .unwrap();
    let update = arena
        .alloc(SLTNode::Binary(scoped_sum, BinaryOp::Add, external_input))
        .unwrap();
    let update = arena
        .alloc(SLTNode::Binary(
            update,
            BinaryOp::Add,
            uncovered_state_input,
        ))
        .unwrap();
    let group = arena
        .alloc(SLTNode::ForFoldGroup {
            loop_var: loop_addr,
            loop_width: 8,
            loop_signed: false,
            start: BigInt::from(0),
            step: BigInt::from(1),
            trip_count: 2,
            entry_guard: guard,
            states: vec![SLTForFoldGroupState {
                target: VarAtomBase::new(state_addr, 0, 7),
                initial,
                update,
            }],
        })
        .unwrap();

    let sources = collect_port_sources(group, &arena);

    assert!(sources.contains(&VarAtomBase::new(state_addr, 0, 7)));
    assert!(sources.contains(&VarAtomBase::new(state_addr, 8, 15)));
    assert!(sources.contains(&VarAtomBase::new(external_addr, 0, 7)));
    assert!(!sources.iter().any(|atom| atom.id == loop_addr));
}

#[test]
fn direct_interpreter_preserves_veryl_reset_and_clock_configuration() {
    use celox_design::{DomainKind, PortTypeKind};
    use celox_frontend_core::direct::{Op, Stmt};
    use veryl_metadata::{ClockType, ResetType};

    let module = parse_top_module(
        "module Top (clk: input clock, rst: input reset, q: output logic<8>, y: output logic<8>) {
            always_ff { if_reset { q = '0; } else { q = q + 1; } }
            assign y = {q[3:0], q[7:4]};
        }",
    );
    let top = module.name;
    let ir = Ir {
        components: vec![Component::Module(module)],
    };
    for (reset_type, kind, edge_count) in [
        (ResetType::AsyncLow, PortTypeKind::ResetAsyncLow, 2),
        (ResetType::SyncHigh, PortTypeKind::ResetSyncHigh, 1),
    ] {
        let config = crate::BuildConfig {
            clock_type: ClockType::NegEdge,
            reset_type,
            ..Default::default()
        };
        let plan = crate::direct::lower(&ir, &top, &config, true)
            .unwrap()
            .schedule()
            .unwrap();
        let (&reset, &clock) = plan.reset_clock_map.iter().next().unwrap();
        assert_eq!(plan.variables[clock].kind, DomainKind::ClockNegedge);
        assert_eq!(plan.variables[reset].type_kind, kind);
        assert_eq!(plan.ff.len(), edge_count);
        let [Stmt::Assign(_, value)] = plan.comb.as_slice() else {
            panic!("expected a single combinational assignment");
        };
        assert!(matches!(&value.op, Op::Concat(parts) if parts.len() == 2));
    }
}

#[test]
fn direct_interpreter_reads_a_dynamic_bit_after_a_comb_dependency() {
    use celox_frontend_core::direct::{Op, Stmt};

    let module = parse_top_module(
        "module Top (a: input logic<8>, i: input logic<3>, b: output logic<8>, q: output logic) {
            assign b = ~a;
            assign q = b[i];
        }",
    );
    let top = module.name;
    let ir = Ir {
        components: vec![Component::Module(module)],
    };
    let plan = crate::direct::lower(&ir, &top, &crate::BuildConfig::default(), true)
        .unwrap()
        .schedule()
        .unwrap();
    let [Stmt::Assign(source, _), Stmt::Assign(_, value)] = plan.comb.as_slice() else {
        panic!("expected two assignments");
    };
    assert!(
        matches!(&value.op, Op::Slice(src, _) if matches!(src.op, Op::Read(v) if v == *source))
    );
}

#[test]
fn direct_interpreter_keeps_wide_array_elements_and_nested_selects_separate() {
    use celox_frontend_core::direct::{Op, Stmt};

    let module = parse_top_module(
        "module Top (clk: input clock, d: input logic<70>[3], i: input logic<2>,
                j: input logic<7>, q: output logic<70>[3], y: output logic<4>) {
            always_ff (clk) { q[i] = d[i]; }
            assign y = q[i][j-:4];
        }",
    );
    let top = module.name;
    let ir = Ir {
        components: vec![Component::Module(module)],
    };
    let plan = crate::direct::lower(&ir, &top, &crate::BuildConfig::default(), true)
        .unwrap()
        .schedule()
        .unwrap();
    let [Stmt::Store(target, _, 70, rhs)] = plan.ff[0].1.as_slice() else {
        panic!("expected one element write");
    };
    assert_eq!(plan.variables[*target].width, 210);
    assert_eq!(plan.variables[*target].array_dims, [3]);
    assert!(matches!(rhs.op, Op::Slice(..)));
    let [Stmt::Assign(_, value)] = plan.comb.as_slice() else {
        panic!("expected one indexed read");
    };
    assert!(matches!(&value.op, Op::Concat(parts) if parts.len() == 4
        && parts.iter().all(|part| matches!(part.op, Op::Slice(..)))));
}

#[test]
fn direct_interpreter_orders_blocking_assignments_and_static_part_writes() {
    use celox_frontend_core::direct::Stmt;

    let module = parse_top_module(
        "module Top (d: input logic<8>, i: input logic<3>, q: output logic<8>, y: output logic) {
            always_comb {
                q[7:4] = d[3:0];
                q[3:0] = d[7:4];
                q[i] = 1'b1;
                y = q[0];
            }
        }",
    );
    let top = module.name;
    let ir = Ir {
        components: vec![Component::Module(module)],
    };
    let plan = crate::direct::lower(&ir, &top, &crate::BuildConfig::default(), true)
        .unwrap()
        .schedule()
        .unwrap();
    let [Stmt::Block(body)] = plan.comb.as_slice() else {
        panic!("expected a sequential block");
    };
    assert!(matches!(
        body.as_slice(),
        [
            Stmt::Store(_, _, 4, _),
            Stmt::Store(_, _, 4, _),
            Stmt::Store(_, _, 1, _),
            Stmt::Assign(..)
        ]
    ));
}

#[test]
fn direct_interpreter_keeps_local_ff_assignments_visible_within_the_edge() {
    use celox_frontend_core::direct::Stmt;
    let module = parse_top_module(
        "module Top (clk: input clock, d: input logic<8>, q: output logic<8>) {
            always_ff (clk) {
                let next_value: logic<8> = d + 1;
                q = next_value;
            }
        }",
    );
    let top = module.name;
    let ir = Ir {
        components: vec![Component::Module(module)],
    };
    let plan = crate::direct::lower(&ir, &top, &crate::BuildConfig::default(), true)
        .unwrap()
        .schedule()
        .unwrap();
    assert!(matches!(
        plan.ff[0].1.as_slice(),
        [Stmt::Blocking(_), Stmt::Assign(..)]
    ));
}

#[test]
fn direct_interpreter_supports_constant_loop_induction_variables() {
    use celox_frontend_core::direct::Stmt;
    let module = parse_top_module(
        "module Top (d: input logic<8>[4], q: output logic<8>[4]) {
            always_comb {
                for i in 0..4 {
                    q[i] = ~d[i];
                }
            }
        }",
    );
    let top = module.name;
    let mut ir = Ir {
        components: vec![Component::Module(module)],
    };
    crate::lower_constant_loops(&mut ir);
    let plan = crate::direct::lower(&ir, &top, &crate::BuildConfig::default(), true)
        .unwrap()
        .schedule()
        .unwrap();
    assert!(matches!(plan.comb.as_slice(), [Stmt::Block(body)] if body.len() == 4));
}

#[test]
fn direct_interpreter_binds_clock_fanout_and_cross_instance_dependencies() {
    use celox_frontend_core::direct::Stmt;
    let module = parse_top_module(
        "module Stage (clk: input clock, d: input logic<8>, q: output logic<8>) {
            always_ff (clk) { q = d; }
        }
        module Top (clk: input clock, d: input logic<8>, q: output logic<8>) {
            var middle: logic<8>;
            inst first: Stage (clk, d: d + 1, q: middle);
            inst second: Stage (clk, d: middle, q);
        }",
    );
    let top = module.name;
    let ir = Ir {
        components: vec![Component::Module(module)],
    };
    let plan = crate::direct::lower(&ir, &top, &crate::BuildConfig::default(), true)
        .unwrap()
        .schedule()
        .unwrap();
    assert_eq!(plan.instances.len(), 2);
    assert_eq!(plan.ff.len(), 2);
    assert_eq!(plan.ff[0].0, plan.ff[1].0);
    assert_eq!(plan.aliases.len(), 2);
    assert!(plan.ff[0].0 < plan.instances[0].first);
    assert!(
        plan.comb
            .iter()
            .all(|stmt| matches!(stmt, Stmt::Assign(..)))
    );
}

#[test]
fn direct_interpreter_compiles_clock_waits_without_expanding_the_cycles() {
    use celox_design::RuntimeEventKind;
    use celox_frontend_core::direct::Action;
    let module = parse_top_module(
        "module Counter (clk: input clock, rst: input reset, count: output logic<8>) {
            always_ff {
                if_reset { count = 0; }
                else { count += 1; }
            }
        }
        #[test(Top)]
        module Top {
            inst clk: $tb::clock_gen;
            inst rst: $tb::reset_gen(clk);
            var count: logic<8>;
            inst dut: Counter (clk, rst, count);
            initial {
                rst.assert(2);
                clk.next(1000000);
                $assert(count == 8'd64);
                $finish();
            }
        }",
    );
    let top = module.name;
    let ir = Ir {
        components: vec![Component::Module(module)],
    };
    let plan = crate::direct::lower(&ir, &top, &crate::BuildConfig::default(), true)
        .unwrap()
        .schedule()
        .unwrap();
    assert_eq!(plan.processes.len(), 1);
    assert!(plan.processes[0].actions.len() < 32);
    assert!(
        plan.processes[0]
            .actions
            .iter()
            .any(|action| matches!(action, Action::Jump(_)))
    );
    assert_eq!(plan.sites.len(), 2);
    assert!(plan.sites[0].kind.is_fatal());
    assert_eq!(plan.sites[1].kind, RuntimeEventKind::Finish);

    use celox_frontend_core::direct::Request;
    let host = crate::direct::lower_rtl(&ir, &top, &crate::BuildConfig::default(), true)
        .unwrap()
        .schedule()
        .unwrap();
    assert_eq!(host.processes[0].kind, celox_design::ProcessKind::Callable);
    assert_eq!(host.sites.len(), 1);
    assert!(host.sites[0].kind.is_fatal());
    assert!(matches!(
        host.processes[0].actions.as_slice(),
        [
            Action::Testbench(Request::Reset {
                cycles: celox_testbench::ClockCount::Static(2),
                ..
            }),
            Action::Testbench(Request::Next {
                cycles: celox_testbench::ClockCount::Static(1_000_000),
                ..
            }),
            Action::Testbench(Request::Settle),
            Action::Testbench(Request::Assert {
                keep_going: false,
                ..
            }),
            Action::Testbench(Request::Finish)
        ]
    ));
}

#[test]
fn direct_interpreter_function_returns_do_not_retain_local_values() {
    let module = parse_top_module(
        "module Top (a: input logic<8>, y: output logic<8>) {
            function add (x: input logic<8>) -> logic<8> {
                if x == 8'd255 { return 0; }
                return x + 1;
            }
            always_comb { y = add(a); }
        }",
    );
    let top = module.name;
    let ir = Ir {
        components: vec![Component::Module(module)],
    };
    let plan = crate::direct::lower_rtl(&ir, &top, &crate::BuildConfig::default(), true)
        .expect("function binding");
    assert!(plan.schedule().is_some());
}

#[test]
fn testbench_scheduling_imports_the_direct_declaration_ids() {
    let module = parse_top_module(
        r#"#[test(Top)] module Top {
            inst clk: $tb::clock_gen;
            var n: u32;
            initial { n = 0; clk.next(1); n += 1; clk.next(2); $assert(n == 1); $finish(); }
        }"#,
    );
    let top = module.name;
    let ir = Ir {
        components: vec![Component::Module(module)],
    };
    let config = crate::BuildConfig::default();
    let mut instances = Vec::new();
    let (plan, _) = crate::direct::interpret_testbench(&ir, &top, &config, &mut instances).unwrap();
    let mut instances = crate::direct::InstanceBindings::bind(
        instances,
        plan.processes
            .iter()
            .enumerate()
            .map(|(i, kernel)| crate::direct::Dispatch {
                id: crate::direct::InitialId(i),
                resume: kernel
                    .continuations()
                    .enumerate()
                    .skip(1)
                    .map(|(label, pc)| (pc, crate::direct::ResumeId(label as u16)))
                    .collect(),
            }),
    );

    // Give the same source a different bijection of dense IDs. Repeating
    // the frontend's normal numbering would pass a declaration-count test.
    let declarations = &mut instances[0].declarations;
    let count = declarations.len() as u32;
    assert!(count >= 2);
    for (_, id) in declarations {
        id.0 = count - 1 - id.0;
    }
    let parse = |entries: &[crate::direct::BoundInstance]| {
        crate::hierarchy::parse_testbench(&ir, &Default::default(), &config, &top, entries)
    };
    let scheduled = parse(&instances).unwrap();
    let map = &scheduled.source_id_maps[&celox_design::ModuleId(0)];
    for &(analyzed, id) in &instances[0].declarations {
        assert_eq!(map[&analyzed], id);
    }
    assert!(parse(&[]).is_err());
}

#[test]
fn testbench_schedule_keeps_interleaved_children_of_reused_modules() {
    use celox_design::InstanceId;

    let module = parse_top_module(
        r#"#[test(Leaf)] module Leaf {
            initial { $assert(1 == 1); }
        }
        #[test(Group)] module Group {
            for i in 0..3: copies {
                inst left: Leaf;
                inst right: Leaf;
            }
        }
        #[test(Top)] module Top {
            inst first: Group;
            inst second: Group;
        }"#,
    );
    let top = module.name;
    let ir = Ir {
        components: vec![Component::Module(module)],
    };
    let config = crate::BuildConfig::default();
    let mut instances = Vec::new();
    let (plan, _) = crate::direct::interpret_testbench(&ir, &top, &config, &mut instances).unwrap();
    let mut instances = crate::direct::InstanceBindings::bind(
        instances,
        (0..plan.processes.len()).map(|id| crate::direct::Dispatch {
            id: crate::direct::InitialId(id),
            resume: Default::default(),
        }),
    );
    assert_eq!(instances.len(), 15);
    let schedule = |source, hierarchy| {
        crate::schedule_with_hierarchy(
            source,
            hierarchy,
            &config,
            &[],
            &[],
            false,
            &Default::default(),
            &Default::default(),
            None,
        )
        .unwrap()
    };

    // A standalone compilation and the direct plan assign the same IDs,
    // even for interleaved unconnected children in reused modules.
    let standalone = schedule(
        crate::hierarchy::parse_ir(&ir, &config, &top).unwrap(),
        None,
    );
    for (i, child) in plan.instances.iter().enumerate() {
        let path = crate::InstancePath(child.path.clone());
        assert_eq!(
            standalone.scheduled.frontend_lookup.instance_ids[&path],
            InstanceId(i + 1),
            "{path:?}"
        );
    }

    // Child procedures must also follow the order of the direct kernels.
    // Sorting by path would group all the left blocks before the right ones.
    let ids: Vec<_> = standalone
        .testbench_source
        .child_sources
        .iter()
        .map(|child| child.instance.unwrap().0)
        .collect();
    assert_eq!(ids, [2, 3, 4, 5, 6, 7, 9, 10, 11, 12, 13, 14]);

    // Use a different valid ID assignment, so a second traversal in
    // declaration order could not accidentally satisfy the test.
    instances.swap(2, 7);
    instances[1].children.swap(0, 5);
    let (source, hierarchy) = crate::hierarchy::parse_bound_testbench(
        &ir,
        &Default::default(),
        &config,
        &top,
        &instances,
    )
    .unwrap();
    let lookup = schedule(source, Some(hierarchy)).scheduled.frontend_lookup;
    assert_eq!(lookup.instance_ids.len(), instances.len());
    for (i, child) in plan.instances.iter().enumerate() {
        let id = InstanceId(match i + 1 {
            2 => 7,
            7 => 2,
            j => j,
        });
        assert_eq!(
            lookup.instance_ids[&crate::InstancePath(child.path.clone())],
            id
        );
        assert_eq!(lookup.indexed_instances.contains(&id), child.indexed);
    }
}
