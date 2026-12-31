//! Real values use IEEE payload bits in storage and explicit floating operations.
use super::*;
use celox_sir::{FloatBinaryOp as FB, FloatPrecision as FP, FloatUnaryOp as FU};

mod wide;

type Value = (NodeId, HashSet<VarAtomBase<SourceVarId>>);

pub(super) fn precision(
    expr: &sv::ir::Expr,
    variables: &HashMap<SourceVarId, SvVariable>,
    names: &VariableNames,
) -> Option<FP> {
    precision_with(expr, variables, names, &|_| None)
}

pub(super) fn precision_with(
    expr: &sv::ir::Expr,
    variables: &HashMap<SourceVarId, SvVariable>,
    names: &VariableNames,
    result: &impl Fn(&str) -> Option<FP>,
) -> Option<FP> {
    let infer = |e| precision_with(e, variables, names, result);
    use sv::ir::{Expr as E, SystemFunction as F};
    match expr {
        E::Call {
            callee: sv::ir::Callee::Subroutine(name),
            ..
        } => result(name),
        E::Ident(name) => variables
            .get(names.get(name)?)
            .filter(|variable| variable.array_dims.is_empty())
            .and_then(|variable| variable.float),
        // An element of an unpacked array of `real` or `shortreal` values
        // is one; a real has no bits to select (6.12, 7.4).
        E::Select { expr, .. } => match &**expr {
            E::Call {
                callee: sv::ir::Callee::Subroutine(name),
                ..
            } => result(name),
            E::Ident(name) => variables
                .get(names.get(name)?)
                .filter(|v| !v.array_dims.is_empty())
                .and_then(|v| v.float),
            _ => None,
        },
        E::Literal(text)
            if text.contains(['.', 'e', 'E']) && text.replace('_', "").parse::<f64>().is_ok() =>
        {
            Some(FP::F64)
        }
        E::Call {
            callee:
                sv::ir::Callee::System(
                    F::Bitstoreal
                    | F::Itor
                    | F::Realtime
                    | F::Ln
                    | F::Log10
                    | F::Exp
                    | F::Sqrt
                    | F::Floor
                    | F::Ceil
                    | F::Sin
                    | F::Cos
                    | F::Tan
                    | F::Asin
                    | F::Acos
                    | F::Atan
                    | F::Sinh
                    | F::Cosh
                    | F::Tanh
                    | F::Asinh
                    | F::Acosh
                    | F::Atanh
                    | F::Pow
                    | F::Atan2
                    | F::Hypot,
                ),
            ..
        } => Some(FP::F64),
        E::Call {
            callee: sv::ir::Callee::System(F::Bitstoshortreal),
            ..
        } => Some(FP::F32),
        // `str.atoreal()` returns a `real` (6.16.10).
        E::Call {
            callee: sv::ir::Callee::String(sv::ir::StringOp::Atoreal),
            ..
        } => Some(FP::F64),
        E::Call {
            callee: sv::ir::Callee::Object(op),
            ..
        } => match &**op {
            sv::ir::ObjectOp::Load(field) => field_precision(field),
            sv::ir::ObjectOp::Container {
                op: sv::ir::ContainerOp::RefValue,
                layout,
            } if layout.real => Some(if layout.width == 32 { FP::F32 } else { FP::F64 }),
            // A coverage result, real_interval option, or real filter item (19.5, 19.7.1, 19.8, 19.9).
            sv::ir::ObjectOp::Coverage(op) => op.float_kind().map(|kind| match kind {
                celox_heap::coverage::RealKind::Real => FP::F64,
                celox_heap::coverage::RealKind::Shortreal => FP::F32,
            }),
            _ => None,
        },
        E::Unary {
            op: sv::ir::UnaryOp::Plus | sv::ir::UnaryOp::Minus | sv::ir::UnaryOp::ToTwoState,
            expr,
        } => infer(expr),
        E::Mux {
            then_expr,
            else_expr,
            ..
        } => match (infer(then_expr), infer(else_expr)) {
            (Some(FP::F64), _) | (_, Some(FP::F64)) => Some(FP::F64),
            (Some(FP::F32), _) | (_, Some(FP::F32)) => Some(FP::F32),
            _ => None,
        },
        E::Binary { left, op, right } if binary(*op).is_some_and(|(_, comparison)| !comparison) => {
            match (infer(left), infer(right)) {
                (Some(FP::F64), _) | (_, Some(FP::F64)) => Some(FP::F64),
                (Some(FP::F32), _) | (_, Some(FP::F32)) => Some(FP::F32),
                _ => None,
            }
        }
        _ => None,
    }
}

/// A real heap element is decoded on read. Recover its storage and the
/// inverse conversion for copy-out without changing the whole field's type.
pub(super) fn decoded_element(
    expr: &sv::ir::Expr,
) -> Option<(&sv::ir::Expr, sv::ir::SystemFunction)> {
    use sv::ir::{Callee, Expr, SystemFunction as F};
    let Expr::Call {
        callee: Callee::System(decode),
        args,
        ..
    } = expr
    else {
        return None;
    };
    let encode = match decode {
        F::Bitstoreal => F::Realtobits,
        F::Bitstoshortreal => F::Shortrealtobits,
        _ => return None,
    };
    Some((args.first()?.as_ref()?, encode))
}

/// The formal retains the precision of an array whose heap field holds bits.
pub(super) fn array_precision(var: &SvVariable) -> Option<FP> {
    var.float.filter(|_| !var.array_dims.is_empty())
}

/// Preserve the array marker when a row is captured for a later write.
pub(super) fn array_element_width(var: &SvVariable) -> Option<Box<sv::ir::ConstExpr>> {
    Some(Box::new(sv::ir::ConstExpr::Literal(
        array_precision(var)?.width().to_string(),
    )))
}

/// Recover the array storage wrapped by `expr_from_selection`. A one-element
/// row and a scalar have the same width but only the scalar converts on write.
pub(super) fn array_target(
    actual: &sv::ir::Expr,
    variables: &HashMap<SourceVarId, SvVariable>,
    names: &VariableNames,
) -> Option<sv::ir::LValue> {
    use sv::ir::{Expr, LValue};
    let Expr::Select { expr, msb, lsb, .. } = actual else {
        return None;
    };
    let Expr::Concat(storage) = &**expr else {
        return None;
    };
    let [Expr::Ident(name)] = storage.as_slice() else {
        return None;
    };
    let var = variables.get(names.get(name)?)?;
    Some(LValue::Select {
        name: name.clone(),
        msb: msb.clone(),
        lsb: lsb.clone(),
        array_slice_width: Some(array_element_width(var)?),
        array_slice_reversed: false,
        window: None,
    })
}

/// The storage of a whole unpacked array contains the payloads of all
/// its elements. Only a scalar real target needs a numeric conversion.
pub(super) fn target_precision(
    variable: &SvVariable,
    target: &sv::ir::LValue,
    width: usize,
) -> Option<FP> {
    let precision = variable.float?;
    if variable.array_dims.is_empty()
        || (matches!(
            target,
            sv::ir::LValue::Select {
                array_slice_width: None,
                ..
            }
        ) && width == precision.width())
    {
        Some(precision)
    } else {
        None
    }
}

/// The precision of a `real` or `shortreal` class property.
pub(super) fn field_precision(field: &sv::ir::ObjectField) -> Option<FP> {
    field
        .real
        .then_some(if field.width == 32 { FP::F32 } else { FP::F64 })
}

pub(super) fn binary(op: sv::ir::BinaryOp) -> Option<(FB, bool)> {
    use sv::ir::BinaryOp as B;
    Some(match op {
        B::Add => (FB::Add, false),
        B::Sub => (FB::Sub, false),
        B::Mul => (FB::Mul, false),
        B::Div => (FB::Div, false),
        B::Pow => (FB::Pow, false),
        B::Eq => (FB::Eq, true),
        B::Ne => (FB::Ne, true),
        // The comparisons of a `case` statement on a real value: a real has
        // no unknown bits, so they compare the values (IEEE 1800-2023 12.5,
        // 11.4.5). Table 11-1 keeps the operators themselves off reals.
        B::EqCase => (FB::Eq, true),
        B::NeCase => (FB::Ne, true),
        B::Lt => (FB::Lt, true),
        B::Le => (FB::Le, true),
        B::Gt => (FB::Gt, true),
        B::Ge => (FB::Ge, true),
        _ => return None,
    })
}

pub(super) fn handles(
    expr: &sv::ir::Expr,
    variables: &HashMap<SourceVarId, SvVariable>,
    names: &VariableNames,
) -> bool {
    use sv::ir::{Expr as E, SystemFunction as F};
    precision(expr, variables, names).is_some()
        || match expr {
            E::Binary { left, right, .. } => {
                precision(left, variables, names).is_some()
                    || precision(right, variables, names).is_some()
            }
            E::Unary { expr, .. } | E::Resize { expr, .. } => {
                precision(expr, variables, names).is_some()
            }
            E::Call {
                callee: sv::ir::Callee::System(F::Rtoi | F::Realtobits | F::Shortrealtobits),
                ..
            } => true,
            _ => false,
        }
}

pub(super) fn convert<A: std::hash::Hash + Eq + Clone>(
    arena: &mut SLTNodeArena<A>,
    node: NodeId,
    from: Option<FP>,
    to: Option<FP>,
    width: usize,
    signed: bool,
    round: bool,
) -> Option<NodeId> {
    let node = if from.is_none() && to.is_some() {
        arena
            .alloc(SLTNode::Unary(UnaryOp::ToTwoState, node))
            .ok()?
    } else {
        node
    };
    let (precision, op) = match (from, to) {
        (Some(a), Some(b)) if a == b => return Some(node),
        (Some(a), Some(b)) => (a, FU::Convert { to: b }),
        (None, Some(p)) => {
            let width = celox_slt::get_width(node, arena);
            if width > 64 {
                return wide::from_integer(arena, node, width, signed, p);
            }
            (
                p,
                if signed {
                    FU::FromSigned { width }
                } else {
                    FU::FromUnsigned { width }
                },
            )
        }
        (Some(p), None) if width > 64 => return wide::to_integer(arena, node, p, width, round),
        (Some(p), None) => (
            p,
            if signed {
                FU::ToSigned { width, round }
            } else {
                FU::ToUnsigned { width, round }
            },
        ),
        (None, None) => return Some(node),
    };
    arena
        .alloc(SLTNode::Unary(UnaryOp::Float { op, precision }, node))
        .ok()
}

pub(super) fn lower(
    expr: &sv::ir::Expr,
    variables: &HashMap<SourceVarId, SvVariable>,
    names: &VariableNames,
    constants: &HashMap<String, i128>,
    types: &HashMap<String, (usize, bool)>,
    arena: &mut SLTNodeArena<SourceVarId>,
) -> Option<Value> {
    use sv::ir::{Expr as E, SystemFunction as F};
    let recur = |expr: &E, arena: &mut SLTNodeArena<SourceVarId>| {
        lower_expr_with_context(expr, variables, names, constants, types, arena, None, None)
    };
    let operand = |expr: &E, to: FP, arena: &mut SLTNodeArena<SourceVarId>| -> Option<Value> {
        let (node, sources) = recur(expr, arena)?;
        let signed = sv_expr_is_signed_with_parameters(expr, variables, names, types);
        Some((
            convert(
                arena,
                node,
                precision(expr, variables, names),
                Some(to),
                0,
                signed,
                true,
            )?,
            sources,
        ))
    };
    match expr {
        E::Ident(name) => {
            let id = *names.get(name)?;
            let var = variables.get(&id)?;
            let node = arena
                .alloc(SLTNode::Input {
                    variable: id,
                    signed: false,
                    index: Vec::new(),
                    access: BitAccess::new(0, var.width - 1),
                })
                .ok()?;
            Some((
                node,
                [VarAtomBase::new(id, 0, var.width - 1)]
                    .into_iter()
                    .collect(),
            ))
        }
        // The payload of an element of an array of reals.
        E::Select { .. } => {
            lower_bits_with_context(expr, variables, names, constants, types, arena, None, None)
        }
        E::Literal(text) => {
            let bits = text.replace('_', "").parse::<f64>().ok()?.to_bits();
            Some((
                arena
                    .alloc(SLTNode::Constant(
                        BigUint::from(bits),
                        BigUint::default(),
                        64,
                        false,
                    ))
                    .ok()?,
                HashSet::default(),
            ))
        }
        E::Binary { left, op, right } => {
            if matches!(op, sv::ir::BinaryOp::LogicAnd | sv::ir::BinaryOp::LogicOr) {
                let (mut a, mut sources) = recur(left, arena)?;
                let (mut b, other) = recur(right, arena)?;
                sources.extend(other);
                if let Some(p) = precision(left, variables, names) {
                    a = arena
                        .alloc(SLTNode::Unary(
                            UnaryOp::Float {
                                op: FU::ToBool,
                                precision: p,
                            },
                            a,
                        ))
                        .ok()?;
                }
                if let Some(p) = precision(right, variables, names) {
                    b = arena
                        .alloc(SLTNode::Unary(
                            UnaryOp::Float {
                                op: FU::ToBool,
                                precision: p,
                            },
                            b,
                        ))
                        .ok()?;
                }
                let op = if *op == sv::ir::BinaryOp::LogicAnd {
                    BinaryOp::LogicAnd
                } else {
                    BinaryOp::LogicOr
                };
                return Some((arena.alloc(SLTNode::Binary(a, op, b)).ok()?, sources));
            }
            let (op, _) = binary(*op)?;
            let p = match (
                precision(left, variables, names),
                precision(right, variables, names),
            ) {
                (Some(FP::F64), _) | (_, Some(FP::F64)) => FP::F64,
                _ => FP::F32,
            };
            let (left, mut sources) = operand(left, p, arena)?;
            let (right, other) = operand(right, p, arena)?;
            sources.extend(other);
            Some((
                arena
                    .alloc(SLTNode::Binary(
                        left,
                        BinaryOp::Float { op, precision: p },
                        right,
                    ))
                    .ok()?,
                sources,
            ))
        }
        E::Mux {
            condition,
            then_expr,
            else_expr,
        } => {
            let p = precision(expr, variables, names)?;
            let (condition_node, mut sources) = recur(condition, arena)?;
            let float_condition = precision(condition, variables, names);
            let condition_node = if let Some(p) = float_condition {
                arena
                    .alloc(SLTNode::Unary(
                        UnaryOp::Float {
                            op: FU::ToBool,
                            precision: p,
                        },
                        condition_node,
                    ))
                    .ok()?
            } else {
                condition_node
            };
            let (then_expr, other) = operand(then_expr, p, arena)?;
            sources.extend(other);
            let (else_expr, other) = operand(else_expr, p, arena)?;
            sources.extend(other);
            // Non-integral conditional with an ambiguous predicate compares
            // numerically and defaults to 0.0 instead of bitwise X-merging
            // IEEE 754 payloads (IEEE 1800-2023 11.4.11, Table 7-1).
            let node = if float_condition.is_some() {
                arena
                    .alloc(SLTNode::Mux {
                        cond: condition_node,
                        then_expr,
                        else_expr,
                    })
                    .ok()?
            } else {
                let layout = sv::ir::ConditionalLayout {
                    width: p.width(),
                    element_width: p.width(),
                    element: sv::ir::ConditionalElement::Real(p),
                };
                lower_element_conditional(arena, condition_node, then_expr, else_expr, &layout)?
            };
            Some((node, sources))
        }
        E::Resize {
            expr,
            width,
            signed,
        } => {
            let p = precision(expr, variables, names)?;
            let (node, sources) = recur(expr, arena)?;
            Some((
                convert(arena, node, Some(p), None, *width, *signed, true)?,
                sources,
            ))
        }
        E::Unary { op, expr } => {
            let p = precision(expr, variables, names)?;
            let (node, sources) = recur(expr, arena)?;
            let node = match op {
                sv::ir::UnaryOp::Plus | sv::ir::UnaryOp::ToTwoState => node,
                sv::ir::UnaryOp::Minus => arena
                    .alloc(SLTNode::Unary(
                        UnaryOp::Float {
                            op: FU::Neg,
                            precision: p,
                        },
                        node,
                    ))
                    .ok()?,
                sv::ir::UnaryOp::LogicNot => {
                    let truth = arena
                        .alloc(SLTNode::Unary(
                            UnaryOp::Float {
                                op: FU::ToBool,
                                precision: p,
                            },
                            node,
                        ))
                        .ok()?;
                    arena.alloc(SLTNode::Unary(UnaryOp::LogicNot, truth)).ok()?
                }
                _ => return None,
            };
            Some((node, sources))
        }
        E::Call {
            callee: sv::ir::Callee::System(function),
            args,
            ..
        } => {
            let arg = args.first()?.as_ref()?;
            if function.is_real_math() {
                let (left, mut sources) = operand(arg, FP::F64, arena)?;
                let node = if let Some(op) = function.real_math_unary() {
                    arena
                        .alloc(SLTNode::Unary(
                            UnaryOp::Float {
                                op,
                                precision: FP::F64,
                            },
                            left,
                        ))
                        .ok()?
                } else {
                    let (right, other) = operand(args.get(1)?.as_ref()?, FP::F64, arena)?;
                    sources.extend(other);
                    arena
                        .alloc(SLTNode::Binary(
                            left,
                            BinaryOp::Float {
                                op: function.real_math_binary()?,
                                precision: FP::F64,
                            },
                            right,
                        ))
                        .ok()?
                };
                return Some((node, sources));
            }
            match function {
                F::Bitstoreal | F::Bitstoshortreal => {
                    let (node, sources) = recur(arg, arena)?;
                    let width = if *function == F::Bitstoreal { 64 } else { 32 };
                    Some((
                        coerce_node_width(arena, node, Some(width), false).ok()?,
                        sources,
                    ))
                }
                F::Realtobits | F::Shortrealtobits => operand(
                    arg,
                    if *function == F::Realtobits {
                        FP::F64
                    } else {
                        FP::F32
                    },
                    arena,
                ),
                F::Itor => {
                    let (node, sources) = recur(arg, arena)?;
                    let node = if let Some(p) = precision(arg, variables, names) {
                        convert(arena, node, Some(p), None, 32, true, true)?
                    } else {
                        coerce_node_width(
                            arena,
                            node,
                            Some(32),
                            sv_expr_is_signed_with_parameters(arg, variables, names, types),
                        )
                        .ok()?
                    };
                    Some((
                        convert(arena, node, None, Some(FP::F64), 32, true, true)?,
                        sources,
                    ))
                }
                F::Rtoi => {
                    let p = precision(arg, variables, names).unwrap_or(FP::F64);
                    let (node, sources) = operand(arg, p, arena)?;
                    Some((
                        convert(arena, node, Some(p), None, 32, true, false)?,
                        sources,
                    ))
                }
                _ => None,
            }
        }
        _ => None,
    }
}

/// Preserve floating zero semantics in conditions, including negative zero.
pub(super) fn condition(
    expr: &sv::ir::Expr,
    variables: &HashMap<SourceVarId, SvVariable>,
    names: &VariableNames,
) -> sv::ir::Expr {
    if precision(expr, variables, names).is_none() {
        return expr.clone();
    }
    sv::ir::Expr::Unary {
        op: sv::ir::UnaryOp::LogicNot,
        expr: Box::new(sv::ir::Expr::Unary {
            op: sv::ir::UnaryOp::LogicNot,
            expr: Box::new(expr.clone()),
        }),
    }
}
