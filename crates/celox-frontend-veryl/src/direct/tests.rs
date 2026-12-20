use super::*;
use veryl_analyzer::{Analyzer, Context, attribute_table, symbol_table};
use veryl_metadata::Metadata;
use veryl_parser::Parser;

fn direct_plan(code: &str) -> Plan {
    make_plan(code, false)
}

fn make_plan(code: &str, timed: bool) -> Plan {
    symbol_table::clear();
    attribute_table::clear();
    let metadata = Metadata::create_default("prj").unwrap();
    let parser = Parser::parse(code, &"").unwrap();
    let analyzer = Analyzer::new(&metadata);
    let mut context = Context::default();
    let mut ir = ir::Ir::default();
    let mut errors = analyzer.analyze_pass1("prj", &parser.veryl);
    errors.extend(Analyzer::analyze_post_pass1());
    errors.extend(analyzer.analyze_pass2(&parser.veryl, &mut context, Some(&mut ir)));
    errors.extend(Analyzer::analyze_post_pass2(&ir));
    assert!(!errors.iter().any(|e| e.is_error()), "{errors:?}");
    crate::lower_interface_captures(&mut ir);
    crate::lower_constant_loops(&mut ir);
    let top = veryl_parser::resource_table::insert_str("Top");
    let build = if timed { lower } else { lower_rtl };
    build(&ir, &top, &BuildConfig::default(), true)
        .expect("direct lowering")
        .schedule()
        .expect("direct scheduling")
}

#[test]
fn modport_views_leave_member_connections_in_the_direct_plan() {
    let plan = direct_plan(
        "interface Bus {
             var data: logic<8>;
             modport producer { ..output }
             modport consumer { ..input }
         }
         module Producer (bus: modport Bus::producer) { assign bus.data = 8'hAA; }
         module Consumer (bus: modport Bus::consumer, q: output logic<8>) {
             assign q = bus.data;
         }
         module Top (q: output logic<8>) {
             inst bus: Bus;
             inst p: Producer (bus);
             inst c: Consumer (bus, q);
         }",
    );
    assert_eq!(plan.instances.len(), 2);
    assert_eq!(plan.comb.len(), 5);
    let mut previous = None;
    for stmt in &plan.comb {
        let Stmt::Assign(dst, rhs) = stmt else {
            panic!("expected a port or member assignment");
        };
        assert_eq!(plan.variables[*dst].width, 8);
        if let Some(src) = previous {
            assert!(matches!(rhs.op, Op::Read(i) if i == src));
        }
        previous = Some(*dst);
    }
}

#[test]
fn expression_calls_keep_their_guards_and_case_selectors_run_once() {
    let plan = direct_plan(
        "module Top (d: input logic, sel: input logic, q: output logic, y: output logic) {
             function f (x: input logic, o: output logic) -> logic {
                 o = x;
                 return ~x;
             }
             always_comb {
                 case f(d, y) {
                     1'b0: q = sel && f(d, y);
                     default: q = 1'b1;
                 }
             }
         }",
    );
    let [Stmt::Block(body)] = plan.comb.as_slice() else {
        panic!("expected a single ordered process");
    };
    let [Stmt::Call(_), Stmt::If(_, yes, _)] = body.as_slice() else {
        panic!("expected one call before the case");
    };
    let [Stmt::Call(assignment)] = yes.as_slice() else {
        panic!("expected the case arm to contain the effectful expression");
    };
    assert!(matches!(assignment.first(), Some(Stmt::If(..))));
}

#[test]
fn array_arguments_sample_items_in_source_order_at_the_formal_width() {
    let plan = direct_plan(
        "module Top (clk: input clock, a: input logic<4>, i: input logic, q: output logic<8>) {
             function pick (x: input logic<8>[2], j: input logic) -> logic<8> {
                 return x[j];
             }
             always_ff (clk) { q = pick('{default: a, a + a}, i); }
         }",
    );
    let [Stmt::Call(body)] = plan.ff[0].1.as_slice() else {
        panic!("expected one call");
    };
    let stores = body
        .iter()
        .filter_map(|stmt| {
            if let Stmt::Blocking(store) = stmt
                && let Stmt::Store(_, offset, 8, value) = store.as_ref()
                && let Op::Const(index, _) = &offset.op
            {
                return Some((index.clone(), value.width));
            }
            None
        })
        .collect::<Vec<_>>();
    assert_eq!(
        stores,
        [
            (num_bigint::BigUint::from(8u8), 8),
            (num_bigint::BigUint::default(), 8)
        ]
    );
}

#[test]
fn automatic_function_locals_are_reset_before_each_invocation() {
    let plan = direct_plan(
        "module Top (d: input bit<8>, q: output bit<8>, z: output bit<8>) {
             function snapshot (x: input bit<8>) -> bit<8> {
                 var t: bit<8>;
                 var prev: bit<8>;
                 prev = t;
                 t = x;
                 return prev;
             }
             always_comb { q = snapshot(d); z = snapshot(~d); }
         }",
    );
    let target = plan
        .variables
        .iter()
        .position(|v| v.path == ["snapshot", "t"])
        .unwrap();
    let [Stmt::Block(calls)] = plan.comb.as_slice() else {
        panic!("expected a single process");
    };
    assert_eq!(calls.len(), 2);
    for call in calls {
        let Stmt::Call(body) = call else {
            panic!("expected a call");
        };
        assert!(body.iter().any(|s| matches!(s, Stmt::Blocking(store)
            if matches!(store.as_ref(), Stmt::Assign(slot, value)
                if *slot == target && matches!(value.op, Op::Const(..))))));
    }
}

#[test]
fn timed_final_is_kept_separate_from_startup() {
    let plan = make_plan(
        r#"module Top {
        initial { $display("hello"); }
        final { $display("bye"); }
    }"#,
        true,
    );
    assert_eq!(plan.processes.len(), 2);
    for (kind, construct) in [
        (celox_design::ProcessKind::Regular, "initial"),
        (celox_design::ProcessKind::Final, "final"),
    ] {
        let process = plan.processes.iter().find(|p| p.kind == kind).unwrap();
        assert_eq!(process.origin.construct, construct);
        assert!(!process.actions.is_empty());
    }
}

#[test]
fn unrolled_branches_do_not_bind_an_index_past_the_last_element() {
    direct_plan(
        "module Top (data: input logic<8> [4], result: output logic [4]) {
             always_comb {
                 for i in 0..4 {
                     if i == 3 {
                         result[i] = data[i][7];
                     } else {
                         result[i] = data[i + 1][7];
                     }
                 }
             }
         }",
    );
}

#[test]
fn unrolled_branches_skip_unreachable_ternary_and_logical_operands() {
    direct_plan(
        "module Top (data: input logic [4], sel: output logic [4],
                     either: output logic [4], both: output logic [4]) {
             always_comb {
                 for i in 0..4 {
                     sel[i] = if i == 3 ? data[i] : data[i + 1];
                     either[i] = (i == 3) || data[i + 1];
                     both[i] = (i != 3) && data[i + 1];
                 }
             }
         }",
    );
}
