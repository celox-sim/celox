use super::*;
use std::{fmt::Write, path::Path};

fn environment(count: usize) -> ConstEnv {
    let session = &mut Session::default();
    let syntax = crate::source_tree::SourceTree::empty();
    let tree = AnalysisContext::unspecialized(&syntax);
    let mut parameter = Parameter::new(
        "P".into(),
        Some(parameters::const_expr_from_i128(-2)),
        Some(8),
        Some(true),
        false,
        true,
        true,
    );
    parameter.packed_ranges.push(PackedRange::new(
        ConstExpr::Literal("7".into()),
        ConstExpr::Literal("0".into()),
    ));
    let mut env = const_env_from_parameters(&tree, session, &[parameter]);
    env.insert("W".into(), 3);
    env.insert("Q".into(), 9);
    for i in 0..count {
        let name = format!("unrelated{i}");
        env.insert(name.clone(), i as i128);
        insert_parameter_type_markers(
            &mut env,
            &name,
            ExprType {
                width: 32,
                signed: true,
            },
        );
    }
    env
}

#[test]
fn substitution_keeps_operand_storage_and_updates_constant_bounds() {
    let source = crate::source_tree::SourceTree::empty();
    let tree = AnalysisContext::unspecialized(&source);
    let mut session = Session::default();
    let env = environment(8);
    let values = HashMap::from_iter([
        ("W".into(), Expr::Literal("4'd2".into())),
        ("N".into(), Expr::Ident("Q".into())),
    ]);
    let base = Box::new(Expr::Ident("N".into()));
    let original_base = std::ptr::from_ref(&*base);
    let mut parts = Vec::with_capacity(32);
    parts.push(Expr::Select {
        expr: base,
        msb: ConstExpr::Ident("W".into()),
        lsb: ConstExpr::Ident("Q".into()),
        signed: true,
    });
    parts.push(Expr::Call {
        callee: Callee::Subroutine("f".into()),
        args: vec![None, Some(Expr::Ident("W".into()))],
        arg_order: vec![1, 0],
    });
    let buffer = parts.as_ptr();
    let capacity = parts.capacity();
    let expr = Expr::RepeatConcat {
        count: ConstExpr::Ident("W".into()),
        parts,
    };
    let result =
        substitute_expr_constants_with_parameter_literals(&tree, &mut session, expr, &env, &values);
    let Expr::RepeatConcat { count, parts } = result else {
        panic!()
    };
    assert_eq!(count, ConstExpr::Literal("4'd2".into()));
    let Expr::Select {
        expr,
        msb,
        lsb,
        signed: true,
    } = &parts[0]
    else {
        panic!()
    };
    // A replacement is not recursively expanded in this pass.
    assert_eq!(**expr, Expr::Ident("Q".into()));
    assert_eq!(*msb, ConstExpr::Literal("4'd2".into()));
    assert_eq!(*lsb, ConstExpr::Literal("9".into()));
    let Expr::Call {
        args, arg_order, ..
    } = &parts[1]
    else {
        panic!()
    };
    assert_eq!(args, &[None, Some(Expr::Literal("4'd2".into()))]);
    assert_eq!(arg_order, &[1, 0]);
    assert_eq!(original_base, std::ptr::from_ref(&**expr));
    assert_eq!(buffer, parts.as_ptr());
    assert_eq!(parts.capacity(), capacity);
}

#[test]
fn casts_read_only_the_types_their_operands_use() {
    let source = crate::source_tree::SourceTree::empty();
    let tree = AnalysisContext::unspecialized(&source);
    let mut session = Session::default();
    let env = environment(256);
    dimensions::PARAMETER_TYPE_SCAN_ENTRIES.set(0);
    for (operand, expected) in [
        (ConstExpr::Ident("P".into()), "12'sd4094"),
        (
            ConstExpr::Binary {
                left: Box::new(ConstExpr::Ident("P".into())),
                op: BinaryOp::Add,
                right: Box::new(ConstExpr::Literal("8'sd1".into())),
            },
            "12'sd4095",
        ),
        (ConstExpr::Literal("4'sbxz01".into()), "12'sbxxxxxxxxxz01"),
    ] {
        let cast = casts::cast_constant_target(
            &tree,
            &mut session,
            operand,
            casts::RuntimeCastTarget::Integral {
                target: ExprType {
                    width: 12,
                    signed: false,
                },
                numeric_size: true,
                two_state: false,
            },
            &env,
        );
        assert_eq!(cast, Some(ConstExpr::Literal(expected.into())));
    }
    assert_eq!(dimensions::PARAMETER_TYPE_SCAN_ENTRIES.get(), 0);
}

#[test]
fn native_scalar_parameter_calls_preserve_chained_values_through_ast_and_ir() {
    // Existing recursive parameter substitution requires more than the default
    // Rust test stack for large function-call chains on the baseline too.
    std::thread::Builder::new().stack_size(8 * 1024 * 1024).spawn(|| {
        for count in [16, 64, 256] {
            let mut code = String::from("module Top; function automatic int f(input int value); return value + 1; endfunction\n");
            for i in 0..count {
                let arg = if i == 0 { "0".into() } else { format!("P{} + 0", i-1) };
                writeln!(code, "localparam int P{i} = f({arg});").unwrap();
            }
            code.push_str("endmodule\n");
            let tree = crate::source_tree::parse_source(&code, Path::new("scalar_calls.sv")).unwrap();
            let tree = AnalysisContext::unspecialized(&tree);
            let source = Source::from_syntax(&tree).unwrap();
            let ir = crate::analyze::analyze_source(source).unwrap();
            assert_eq!(ir.modules()[0].parameters().len(), count);
            for (i, parameter) in ir.modules()[0].parameters().iter().enumerate() {
                assert_eq!(parameter.resolved_value(), Some(i as i128 + 1));
            }
        }
    }).unwrap().join().unwrap();
}

#[test]
fn nested_array_indices_keep_continuous_drivers_disjoint() {
    // A parser-level regression: the index must select an 8-bit element,
    // otherwise the analyzer incorrectly diagnoses overlapping net drivers.
    let code = r#"
    module Top(input logic [7:0] data, input logic [1:0] idx,
               output logic [7:0] y, output wire [3:0] bits);
        localparam logic [7:0] map [2] = '{1, 3};
        wire [7:0] mem [4];
        assign mem[map[1]] = data;
        assign mem[0] = 8'h10;
        assign mem[1] = 8'h21;
        assign mem[2] = 8'h32;
        assign y = mem[idx];
        assign bits[map[1]] = data[0];
        assign bits[2:0] = 3'b101;
    endmodule
  "#;
    let ir = crate::analyze_source(code, Path::new("nested_net_index.sv")).unwrap();
    let module = &ir.modules()[0];
    let assignment = module.assignments().iter().find(|assignment| {
        matches!(assignment.lhs_value(), crate::ir::LValue::Select { name, .. } if name == "mem")
    }).unwrap();
    let crate::ir::LValue::Select { msb, lsb, .. } = assignment.lhs_value() else {
        panic!("expected a selected net target");
    };
    let constants = module
        .parameters()
        .iter()
        .filter_map(|parameter| Some((parameter.name().to_owned(), parameter.resolved_value()?)))
        .collect();
    // The array localparam is retained as a constant driver in the IR, so
    // these bounds can remain symbolic. Its selected element is still 8 bits.
    assert_eq!(typecheck::select_range_width(msb, lsb, &constants), Some(8));
}

#[test]
fn concat_slice_indices_accept_dynamic_array_elements() {
    // The parser accepts standard concatenation selections independently
    // of Icarus, which does not parse that syntax.
    let code = r#"
        module Top(input logic idx, input logic signed [7:0] data,
                   output logic [7:0] joined);
            logic signed [7:0] map [2];
            logic [7:0] mem [-2:1];
            always_comb begin
                map[0] = data;
                map[1] = ~data;
                mem[-2] = 8'h10;
                mem[-1] = 8'h20;
                mem[0] = 8'h30;
                mem[1] = 8'h40;
            end
            assign joined = mem[$signed({2'b00, map[idx]}[1:0])];
        endmodule
    "#;
    let ir = crate::analyze_source(code, Path::new("nested_concat_index.sv")).unwrap();
    assert!(
        ir.modules()[0]
            .assignments()
            .iter()
            .any(|assignment| assignment.lhs() == "joined")
    );
}

#[test]
fn native_constant_calls_preserve_contextual_operand_shapes() {
    let session = &mut Session::default();
    let tree = crate::source_tree::parse_source(
        "module M;parameter N=f(P[0+:W],byte_t'(P),$bits(P));endmodule",
        Path::new("native-call-context.sv"),
    )
    .unwrap();
    let tree = AnalysisContext::unspecialized(&tree);
    let env = environment(4096);
    let mut alias = Type::new(TypeKind::Logic);
    alias.is_signed = true;
    alias.packed_ranges.push(PackedRange::new(
        ConstExpr::Literal("7".into()),
        ConstExpr::Literal("0".into()),
    ));
    let aliases = TypeAliases::from_iter([("byte_t".into(), alias)]);
    let mut context = PackedDimensions::new(HashMap::default(), &env, &aliases);
    context.constant_indexed_base = true;
    context.scope_types_complete = true;
    context.insert(
        "P".into(),
        procedural::dimensions_from_type(&aliases["byte_t"]),
    );
    let root = tree
        .declarations()
        .expression_nodes()
        .find_map(|(id, expr)| match expr.kind {
            celox_sv_syntax::ExprKind::Call { expression, .. }
                if expression_binding::native_name(&tree, expression, tree.declarations())
                    .as_deref()
                    == Some("f") =>
            {
                Some(id)
            }
            _ => None,
        })
        .unwrap();
    let value = constant_binding::bind(root, &tree, session, &context)
        .unwrap()
        .unwrap();
    let ConstExpr::Function { callee, args, .. } = value else {
        panic!()
    };
    assert_eq!(callee, Callee::Subroutine("f".into()));
    assert_eq!(args.len(), 3);
    assert_eq!(
        infer_const_expr_type(&args[0], &parameter_types_from_const_env(&env))
            .unwrap()
            .width,
        3
    );
    assert_eq!(
        infer_const_expr_type(&args[1], &parameter_types_from_const_env(&env))
            .unwrap()
            .width,
        8
    );
    assert_eq!(
        eval_ast_const_expr(&tree.functions, &args[2], &env),
        Some(8)
    );
}

/// The scan for unknown digits tells unknown bits exactly as parsing does:
/// for wide and narrow literals of every base, unbased literals, strings
/// holding the letters, and malformed text.
#[test]
fn unknown_bits_of_literals_are_those_their_parse_gives() {
    let wide_hex = format!("2496'h{}", "0123456789abcdef".repeat(39));
    let wide_decimal = format!("2496'd{}", "9876543210".repeat(70));
    let wide_unknown = format!("2496'h{}x", "f".repeat(623));
    let literals = [
        "8'h5a",
        "8'hx5",
        "8'hX5",
        "8'b1z0?",
        "8'o7z",
        "4'dx",
        "4'dZ",
        "4'd?",
        "16'shffff",
        "'x",
        "'Z",
        "'?",
        "'1",
        "'0",
        "42",
        "-3",
        "\"xyz\"",
        "\"no\"",
        "8'hxyz",
        "12'h_x_",
        "1.5",
        wide_hex.as_str(),
        wide_decimal.as_str(),
        wide_unknown.as_str(),
    ];
    for literal in literals {
        let parsed = crate::typecheck::parse_integral_literal(literal)
            .is_some_and(|parsed| parsed.mask != num_bigint::BigUint::default());
        assert_eq!(literal_has_unknown_bits(literal), parsed, "{literal}");
    }
    assert!(literal_has_unknown_bits(&wide_unknown));
    assert!(!literal_has_unknown_bits(&wide_hex));
}

#[test]
fn constant_evaluation_keeps_unbound_trees_and_resolves_unbounded_markers() {
    let mut env = ConstEnv::default();
    env.insert(unbounded_parameter_marker("limit"), 1);
    let plain = ConstExpr::SelectRange {
        expr: Box::new(ConstExpr::Ident("bus".into())),
        msb: Box::new(ConstExpr::Literal("4".into())),
        lsb: Box::new(ConstExpr::Literal("0".into())),
        signed: false,
    };
    assert!(!needs_literals(&plain, &env));
    assert!(plain.reads("bus"));
    assert!(!plain.calls_subroutine());
    let marker = ConstExpr::Function {
        callee: Callee::System(SystemFunction::Isunbounded),
        args: vec![ConstExpr::Ident("limit".into())],
        site: None,
    };
    let tagged = ConstExpr::Mux {
        condition: Box::new(marker),
        then_expr: Box::new(ConstExpr::Literal("5".into())),
        else_expr: Box::new(ConstExpr::Literal("0".into())),
    };
    assert!(needs_literals(&tagged, &env));
    assert_eq!(
        eval_ast_const_expr(&Default::default(), &tagged, &env),
        Some(5)
    );
    env.insert("bus".into(), 3);
    assert!(needs_literals(&plain, &env));
    let call = ConstExpr::Function {
        callee: Callee::Subroutine("work".into()),
        args: vec![plain],
        site: Some(0),
    };
    assert!(call.calls_subroutine());
    assert!(call.reads("bus"));
    assert!(!call.reads("work"));
}
