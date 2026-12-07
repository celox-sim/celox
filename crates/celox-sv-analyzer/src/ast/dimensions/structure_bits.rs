use super::query_binding::bound_type_operand;
use super::*;
use celox_sv_syntax::{ExprId, ExprKind};

/// Sum the current bit-stream sizes of an unpacked structure's members
/// (6.24.3, 20.6.2). Strings and containers occupy handles in flat storage.
pub(in crate::ast) fn structure_bit_size(
    aggregate: &unpacked_structs::UnpackedStruct,
    argument: ExprId,
    value: Option<&Expr>,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dims: &PackedDimensions,
) -> Converted<Option<Expr>> {
    let leaves = aggregate.leaves();
    if !leaves
        .iter()
        .any(|leaf| leaf.r#type.container().is_some() || leaf.r#type.kind() == TypeKind::String)
    {
        return Ok(None);
    }
    let native = tree.declarations();
    if bound_type_operand(argument, tree, dims)?
        || matches!(
            native
                .expression(expression_binding::ungroup(argument, native))
                .kind,
            ExprKind::Type(_)
        )
    {
        return Err(AnalyzerError::InvalidSystemTfCall {
            name: "$bits".into(),
            detail: "a dynamically sized structure type identifier has no bit-stream size".into(),
        });
    }
    expression_binding::reject_dynamic_size_calls(argument, tree, session, dims)?;
    let mut value = match value {
        Some(value) => value.clone(),
        None => expression_binding::bind(argument, tree, session, dims)?,
    };
    if !expression_binding::rereadable(&value) {
        return Err(unsupported(
            "$bits of a dynamically sized structure expression with side effects",
        ));
    }
    normalize_pattern_members(aggregate, &mut value);
    let value = &value;
    let selected = matches!(value, Expr::Mux { .. }).then(|| representative(value));
    let all_equal = selected
        .as_ref()
        .map(|candidate| agrees(aggregate, value, candidate));
    let value = selected.as_ref().unwrap_or(value);
    let parts = unpacked_structs::leaf_parts(aggregate, value);
    let mut fixed = 0u32;
    let mut dynamic = Vec::new();
    for (index, leaf) in leaves.into_iter().enumerate() {
        let id = semantic_types::of_type(
            &mut session.types,
            &tree.functions,
            &leaf.r#type,
            &dims.const_env,
        )
        .ok_or_else(|| unsupported("$bits of a structure member of unknown type"))?;
        match session.types.bit_stream(id) {
            Some(Some(bits)) => {
                fixed = fixed.wrapping_add(bits as u32);
                continue;
            }
            Some(None) => {}
            None => {
                return Err(unsupported(
                    "$bits of a structure member without a bit-stream type",
                ));
            }
        }
        let member = member_value(&leaf, value, parts.as_deref(), index);
        dynamic.push(if let Some(container) = leaf.r#type.container() {
            containers::bit_size(container, member, &session.types)?
        } else if leaf.r#type.kind() == TypeKind::String {
            expression_binding::string_call(
                StringOp::BitSize {
                    elements: leaf.width / celox_design::HANDLE_WIDTH,
                },
                vec![member],
            )
        } else {
            return Err(unsupported("$bits of a dynamically sized structure member"));
        });
    }
    let default_bits = Expr::Literal(format!("32'sh{fixed:x}"));
    let size = dynamic.into_iter().fold(default_bits.clone(), |sum, next| {
        binary(sum, BinaryOp::Add, next)
    });
    Ok(Some(match all_equal {
        Some(condition) => Expr::Mux {
            condition: Box::new(condition),
            then_expr: Box::new(size),
            else_expr: Box::new(default_bits),
        },
        None => size,
    }))
}

fn member_value(
    leaf: &unpacked_structs::Leaf,
    value: &Expr,
    parts: Option<&[Expr]>,
    index: usize,
) -> Expr {
    if let Some(parts) = parts {
        return parts[index].clone();
    }
    Expr::Select {
        expr: Box::new(value.clone()),
        msb: ConstExpr::Literal((leaf.offset + leaf.width - 1).to_string()),
        lsb: ConstExpr::Literal(leaf.offset.to_string()),
        signed: false,
    }
}

fn binary(left: Expr, op: BinaryOp, right: Expr) -> Expr {
    Expr::Binary {
        left: Box::new(left),
        op,
        right: Box::new(right),
    }
}

/// Resolve a structure-valued choice at its member boundary. A differing
/// member defaults just that nested structure, preserving its siblings.
fn normalize_pattern_members(aggregate: &unpacked_structs::UnpackedStruct, value: &mut Expr) {
    match value {
        Expr::Mux {
            then_expr,
            else_expr,
            ..
        } => {
            normalize_pattern_members(aggregate, then_expr);
            normalize_pattern_members(aggregate, else_expr);
        }
        Expr::Concat(parts) if parts.len() == aggregate.members().len() => {
            for (member, part) in aggregate.members().iter().zip(parts) {
                let Some(inner) = member.r#type.unpacked_struct() else {
                    continue;
                };
                normalize_pattern_members(inner, part);
                if matches!(part, Expr::Mux { .. }) {
                    let selected = representative(part);
                    let equal = agrees(inner, part, &selected);
                    let defaults = inner
                        .leaves()
                        .into_iter()
                        .map(|leaf| {
                            leaf.default.unwrap_or_else(|| {
                                let digit = if matches!(
                                    leaf.r#type.kind(),
                                    TypeKind::Logic | TypeKind::Reg | TypeKind::Implicit
                                ) {
                                    'x'
                                } else {
                                    '0'
                                };
                                Expr::Literal(format!("{}'b{digit}", leaf.width))
                            })
                        })
                        .collect();
                    *part = Expr::Mux {
                        condition: Box::new(equal),
                        then_expr: Box::new(selected),
                        else_expr: Box::new(Expr::Concat(defaults)),
                    };
                }
            }
        }
        _ => {}
    }
}

/// Choose one of the possible structure values. An ambiguous predicate
/// can select either branch, so taking its false branch gives a candidate.
fn representative(value: &Expr) -> Expr {
    match value {
        Expr::Mux {
            condition,
            then_expr,
            else_expr,
        } => Expr::Mux {
            condition: Box::new(functions::procedural_truth_condition(*condition.clone())),
            then_expr: Box::new(representative(then_expr)),
            else_expr: Box::new(representative(else_expr)),
        },
        _ => value.clone(),
    }
}

/// An ambiguous choice of unequal structures gives the default structure
/// (11.4.11). For nested choices, every reachable branch must agree with
/// the candidate. This visits each branch once, including both arms of X.
fn agrees(aggregate: &unpacked_structs::UnpackedStruct, value: &Expr, candidate: &Expr) -> Expr {
    if let Expr::Mux {
        condition,
        then_expr,
        else_expr,
    } = value
    {
        let predicate = Expr::Unary {
            op: UnaryOp::RedOr,
            expr: condition.clone(),
        };
        let is_false =
            functions::case_item_condition(predicate.clone(), Expr::Literal("1'b0".into()), false);
        let is_true =
            functions::case_item_condition(predicate, Expr::Literal("1'b1".into()), false);
        let left = binary(
            is_false,
            BinaryOp::LogicOr,
            agrees(aggregate, then_expr, candidate),
        );
        let right = binary(
            is_true,
            BinaryOp::LogicOr,
            agrees(aggregate, else_expr, candidate),
        );
        return binary(left, BinaryOp::LogicAnd, right);
    }
    let parts = unpacked_structs::leaf_parts(aggregate, value);
    let selected = unpacked_structs::leaf_parts(aggregate, candidate);
    aggregate.leaves().into_iter().enumerate().fold(
        Expr::Literal("1'b1".into()),
        |equal, (index, leaf)| {
            let a = member_value(&leaf, value, parts.as_deref(), index);
            let b = member_value(&leaf, candidate, selected.as_deref(), index);
            let same = if let Some(container) = leaf.r#type.container() {
                containers::call(ContainerOp::CaseEqual, container.layout.clone(), vec![a, b])
            } else {
                functions::case_item_condition(a, b, false)
            };
            binary(equal, BinaryOp::BitAnd, same)
        },
    )
}
