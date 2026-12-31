use std::{cell::Cell, fmt::Write, path::Path};

use super::*;

#[test]
fn constant_streams_place_fields_masks_and_padding_in_array_order() {
    use crate::ir::{Stream, StreamArg, StreamField};
    let literal = |text| typecheck::parse_integral_literal(text).unwrap();
    let mut stream = Stream {
        args: vec![StreamArg {
            width: 4,
            ranges: vec![
                StreamField {
                    lsb: Some(0),
                    width: 4,
                    two_state: true,
                },
                StreamField::bits(0, 4),
                StreamField {
                    lsb: None,
                    width: 4,
                    two_state: false,
                },
            ],
            element: None,
        }],
        slice: None,
        unpack: false,
        targets: vec![StreamArg {
            width: 16,
            ranges: Vec::new(),
            element: Some(4),
        }],
    };
    let args = [literal("4'b1xz1")];
    assert_eq!(
        packed_stream_literal(&stream, &args),
        Some(literal("16'b0000_xxxx_1xz1_1001"))
    );
    stream.targets[0].width = MAX_CONSTANT_VALUE_BITS + 1;
    assert!(packed_stream_literal(&stream, &args).is_none());
}

#[test]
fn constant_stream_blocks_agree_with_integer_evaluation() {
    use crate::ir::{Stream, StreamArg};
    for slice in [None, Some(1), Some(3), Some(7), Some(16)] {
        let stream = Stream {
            args: vec![StreamArg::packed(6), StreamArg::packed(4)],
            slice,
            unpack: false,
            targets: vec![StreamArg::packed(12)],
        };
        let args = ["6'b100101", "4'b1001"].map(|s| typecheck::parse_integral_literal(s).unwrap());
        let result = packed_stream_literal(&stream, &args).unwrap();
        assert_eq!(result.width, 12);
        assert_eq!(
            typecheck::integral_literal_as_i128(&result, false),
            stream.evaluate(&[0b100101, 0b1001])
        );
    }
}

#[test]
fn nested_resizes_do_not_retry_an_unresolved_operand_at_every_level() {
    let syntax = crate::source_tree::SourceTree::empty();
    let tree = AnalysisContext::unspecialized(&syntax);
    let lookups = Cell::new(0);
    let expr = (0..12).fold(Expr::Ident("unbound".into()), |expr, _| Expr::Resize {
        expr: Box::new(expr),
        width: 32,
        signed: false,
    });
    let result = eval_const_integral_expr_preserving_mask(
        &tree,
        &mut Session::default(),
        &expr,
        &ConstEnv::default(),
        &|name| {
            assert_eq!(name, "unbound");
            lookups.set(lookups.get() + 1);
            None
        },
    );
    assert!(result.is_none());
    // One contextual and one self-determined attempt at the innermost cast.
    assert!(lookups.get() <= 2, "{} type lookups", lookups.get());
}

#[test]
fn lazy_types_preserve_width_signedness_and_masks_across_expression_shapes() {
    let session = &mut Session::default();
    let syntax = crate::source_tree::SourceTree::empty();
    let tree = AnalysisContext::unspecialized(&syntax);
    let mut env = ConstEnv::from_iter([
        ("A".into(), -2),
        ("B".into(), 1),
        ("W".into(), -1),
        ("index".into(), 3),
    ]);
    for (name, width, signed) in [("A", 8, true), ("B", 4, false), ("W", 129, true)] {
        insert_parameter_type_markers(&mut env, name, ExprType { width, signed });
    }
    // Negative widths are ignored by both the old table and direct lookup.
    env.insert(parameter_width_marker("invalid"), -1);
    for index in 0..4096 {
        insert_parameter_type_markers(
            &mut env,
            &format!("unrelated{index}"),
            ExprType {
                width: 32,
                signed: false,
            },
        );
    }
    let types: HashMap<_, _> = parameter_types_from_const_env(&env)
        .into_iter()
        .map(|(name, ty)| (name, (ty.width, ty.signed)))
        .collect();
    let ident = |name: &str| Expr::Ident(name.into());
    let literal = |value: &str| Expr::Literal(value.into());
    let boxed_a = || Box::new(ident("A"));
    let cases = [
        (ident("A"), 1),
        (ident("W"), 1),
        (ident("unknown"), 1),
        (ident("invalid"), 1),
        (literal("'z"), 0),
        (
            Expr::Unary {
                op: UnaryOp::ToTwoState,
                expr: Box::new(literal("8'b1xz001xz")),
            },
            0,
        ),
        (
            Expr::Unary {
                op: UnaryOp::Minus,
                expr: boxed_a(),
            },
            1,
        ),
        (
            Expr::Binary {
                left: boxed_a(),
                op: BinaryOp::Shr,
                right: Box::new(literal("1")),
            },
            1,
        ),
        (
            Expr::Binary {
                left: boxed_a(),
                op: BinaryOp::Sar,
                right: Box::new(literal("1")),
            },
            1,
        ),
        (
            Expr::Binary {
                left: boxed_a(),
                op: BinaryOp::Add,
                right: Box::new(ident("B")),
            },
            2,
        ),
        (
            Expr::Binary {
                left: Box::new(literal("8'bx1z00000")),
                op: BinaryOp::BitAnd,
                right: Box::new(literal("8'h0f")),
            },
            0,
        ),
        (
            Expr::Resize {
                expr: boxed_a(),
                width: 129,
                signed: true,
            },
            1,
        ),
        (
            Expr::Select {
                expr: boxed_a(),
                msb: ConstExpr::Ident("index".into()),
                lsb: ConstExpr::Literal("0".into()),
                signed: false,
            },
            1,
        ),
        (
            Expr::Select {
                expr: boxed_a(),
                msb: ConstExpr::Literal("9".into()),
                lsb: ConstExpr::Literal("7".into()),
                signed: false,
            },
            1,
        ),
        (Expr::Concat(vec![ident("A"), literal("4'bxz01")]), 1),
        (
            Expr::RepeatConcat {
                count: ConstExpr::Ident("index".into()),
                parts: vec![ident("B"), literal("1'bz")],
            },
            1,
        ),
        (
            Expr::Mux {
                condition: Box::new(literal("1'bx")),
                then_expr: boxed_a(),
                else_expr: Box::new(literal("8'b1111xxxx")),
            },
            1,
        ),
        (
            Expr::Call {
                arg_order: Vec::new(),
                callee: Callee::System(SystemFunction::Countones),
                args: vec![Some(ident("A"))],
            },
            1,
        ),
        (
            Expr::Call {
                arg_order: Vec::new(),
                callee: Callee::Subroutine("unresolved_function".into()),
                args: vec![Some(ident("B"))],
            },
            1,
        ),
        (
            Expr::Inside {
                expr: boxed_a(),
                items: vec![InsideItem::Value(ident("B"))],
            },
            0,
        ),
    ];
    for (expr, expected_lookups) in cases {
        let lookups = Cell::new(0);
        let direct =
            eval_const_integral_expr_preserving_mask(&tree, session, &expr, &env, &|name| {
                lookups.set(lookups.get() + 1);
                parameter_type_from_const_env(&env, name).map(|ty| (ty.width, ty.signed))
            });
        let rebuilt =
            eval_const_integral_expr_preserving_mask(&tree, session, &expr, &env, &|name| {
                types.get(name).copied()
            });
        assert_eq!(direct, rebuilt, "{expr:?}");
        assert_eq!(lookups.get(), expected_lookups, "{expr:?}");
        let expected = rebuilt
            .map(|value| Expr::Literal(typecheck::format_integral_literal_binary(&value)))
            .unwrap_or_else(|| expr.clone());
        // Bare literals deliberately bypass folding to retain unbased fills.
        let expected = if matches!(expr, Expr::Literal(_)) {
            expr.clone()
        } else {
            expected
        };
        assert_eq!(
            fold_const_integral_expr_preserving_mask(&tree, session, expr.clone(), &env),
            expected
        );
    }
    // Fixed expected results also guard against losing typed signed shifts.
    let shifted = fold_const_integral_expr_preserving_mask(
        &tree,
        session,
        Expr::Binary {
            left: boxed_a(),
            op: BinaryOp::Shr,
            right: Box::new(literal("1")),
        },
        &env,
    );
    let Expr::Literal(shifted) = shifted else {
        panic!("constant shift must fold")
    };
    let shifted = typecheck::parse_integral_literal(&shifted).unwrap();
    assert_eq!(shifted.width, 8);
    assert!(shifted.signed);
    assert_eq!(shifted.value, num_bigint::BigUint::from(127u8));
    let two_state = fold_const_integral_expr_preserving_mask(
        &tree,
        session,
        Expr::Unary {
            op: UnaryOp::ToTwoState,
            expr: Box::new(literal("8'b1xz001xz")),
        },
        &env,
    );
    let Expr::Literal(two_state) = two_state else {
        panic!("two-state value must fold")
    };
    assert_eq!(
        typecheck::parse_integral_literal(&two_state),
        typecheck::parse_integral_literal("8'h84")
    );
    let wide = fold_const_integral_expr_preserving_mask(&tree, session, ident("W"), &env);
    let Expr::Literal(wide) = wide else {
        panic!("wide typed parameter must fold")
    };
    let wide = typecheck::parse_integral_literal(&wide).unwrap();
    assert_eq!(wide.width, 129);
    assert!(wide.signed);
    assert_eq!(
        wide.value,
        (num_bigint::BigUint::from(1u8) << 129) - num_bigint::BigUint::from(1u8)
    );
}

#[test]
fn numeric_two_state_parameter_values_do_not_scan_visible_type_tables() {
    let session = &mut Session::default();
    for count in [16, 64, 256] {
        let mut code = String::from("module Top;\n");
        for index in 0..count {
            let value = if index == 0 {
                "1".into()
            } else {
                format!("P{} + 1", index - 1)
            };
            writeln!(code, "localparam int P{index} = {value};").unwrap();
        }
        code.push_str("endmodule\n");
        let tree =
            crate::source_tree::parse_source(&code, Path::new("two_state_parameter_scaling.sv"))
                .unwrap();
        let source = Source::from_syntax(&tree).unwrap();
        let parameters = source.modules()[0].parameters();
        let context = AnalysisContext::unspecialized(&tree);
        let env = const_env_from_parameters(&context, session, parameters);
        dimensions::PARAMETER_TYPE_SCAN_ENTRIES.with(|counter| counter.set(0));
        let values = parameter_value_env(&context, session, parameters, &env);
        assert_eq!(
            dimensions::PARAMETER_TYPE_SCAN_ENTRIES.with(|counter| counter.get()),
            0
        );
        assert_eq!(values.len(), count);
        for (index, parameter) in parameters.iter().enumerate() {
            let Expr::Literal(value) = &values[parameter.name()] else {
                panic!("parameter must fold")
            };
            let value = typecheck::parse_integral_literal(value).unwrap();
            assert_eq!(value.width, 32);
            assert!(value.signed);
            assert_eq!(value.value, num_bigint::BigUint::from(index + 1));
        }
        dimensions::PARAMETER_TYPE_SCAN_ENTRIES.with(|counter| counter.set(0));
        let source = Source::from_syntax(&tree).unwrap();
        let scanned = dimensions::PARAMETER_TYPE_SCAN_ENTRIES.with(|counter| counter.get());
        assert!(
            scanned <= 256 * count,
            "{count} parameters scanned {scanned} type entries"
        );
        let ir = crate::analyze::analyze_source(source).unwrap();
        assert_eq!(
            ir.modules()[0].parameters()[count - 1].resolved_value(),
            Some(count as i128)
        );
    }
}

#[test]
fn constant_inside_range_uses_selector_context_for_empty_range_check() {
    let env = ConstEnv::default();
    let eval_lit = |sel: &str, lo: &str, hi: &str| {
        let expr = inside_range(
            &ConstExpr::Literal(sel.into()),
            Some(ConstExpr::Literal(lo.into())),
            Some(ConstExpr::Literal(hi.into())),
        );
        typecheck::eval_const_integral_literal_in_env(&expr, &env, &|_| None)
            .and_then(|lit| typecheck::integral_literal_truth(&lit))
    };
    // Unsigned selector makes signed endpoints compare unsigned: 4'd7 <= 4'd8.
    assert_eq!(eval_lit("4'd7", "4'sd7", "4'sh8"), Some(true));
    assert_eq!(eval_lit("4'bx", "4'sd7", "4'sh8"), None);
    // Signed selector compares signed: +7 <= -8 is empty -> 1'b0 even for x.
    assert_eq!(eval_lit("4'sd7", "4'sd7", "4'sh8"), Some(false));
    assert_eq!(eval_lit("4'sbx", "4'sd7", "4'sh8"), Some(false));
    // Wider unsigned selector zero-extends signed endpoints (7 <= 8).
    assert_eq!(eval_lit("8'd7", "4'sd7", "4'sh8"), Some(true));
    // Wider signed selector sign-extends signed endpoints (+7 <= -8).
    assert_eq!(eval_lit("8'sd7", "4'sd7", "4'sh8"), Some(false));
    // Mixed endpoint signedness preserves per-bound comparison context:
    // 8'sd7 >= 4'd5 (unsigned, true) && 8'sd7 <= 4'sh8 (signed +7 <= -8, false).
    assert_eq!(eval_lit("8'sd7", "4'd5", "4'sh8"), Some(false));
    // Empty reversed range with x selector yields 1'b0.
    assert_eq!(eval_lit("4'bx", "4'd10", "4'd5"), Some(false));
    // Real selector converts endpoints as real (+7.0 <= -8.0 -> 0; 1.0 <= 2.0 -> 1).
    let real_empty = inside_range(
        &ConstExpr::Literal("1.5".into()),
        Some(ConstExpr::Literal("4'sd7".into())),
        Some(ConstExpr::Literal("4'sh8".into())),
    );
    assert_eq!(
        typecheck::eval_const_expr_in_env(&real_empty, &env),
        Some(0)
    );
    let real_hit = inside_range(
        &ConstExpr::Literal("1.5".into()),
        Some(ConstExpr::Literal("4'd1".into())),
        Some(ConstExpr::Literal("4'd2".into())),
    );
    assert_eq!(typecheck::eval_const_expr_in_env(&real_hit, &env), Some(1));
}
