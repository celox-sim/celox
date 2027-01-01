//! Constant values bind native expression IDs without original primary pairing.
use super::*;
use celox_sv_syntax::{Declarations, Dimension, DimensionKind, ExprId, ExprKind};
fn disagreement() -> AnalyzerError {
    AnalyzerError::Parse("invalid native constant ownership".into())
}

fn constant_literal(
    id: ExprId,
    text: &str,
    tree: &AnalysisContext<'_>,
) -> Converted<Option<ConstExpr>> {
    if typecheck::integral_literal_type_metadata(text).is_some()
        || (text.contains(['.', 'e', 'E']) && text.replace('_', "").parse::<f64>().is_ok())
    {
        return Ok(Some(ConstExpr::Literal(text.to_owned())));
    }
    // The real value of a time literal depends on the scope where
    // the constant is declared (5.8), even inside a larger expression.
    Ok(timescales::real_literal(id, text, tree)?.map(ConstExpr::Literal))
}

pub(super) fn expression(
    root: ExprId,
    native: &Declarations,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    env: impl ToShared<i128, ConstEnv>,
    aliases: impl ToShared<Type, TypeAliases>,
) -> Converted<Option<ConstExpr>> {
    // A literal packed bound such as either end of [31:0] needs no
    // environment. Use the same check as the general expression binder.
    if let ExprKind::Literal(text) = &native.expression(root).kind {
        return constant_literal(root, text, tree);
    }
    bind_in(
        root,
        native,
        tree,
        session,
        &PackedDimensions::new(HashMap::default(), env, aliases),
    )
}

pub(super) fn value_expression(
    root: ExprId,
    native: &Declarations,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dimensions: &PackedDimensions,
) -> Converted<Option<ConstExpr>> {
    let mut context = dimensions.clone();
    context.const_env = SharedEnv::default();
    context.type_aliases = SharedMap::default();
    bind_in_context(
        root,
        native,
        tree,
        BindingSession::Active(session),
        &context,
        dimensions,
    )
}
pub(super) fn bind(
    root: ExprId,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dimensions: &PackedDimensions,
) -> Converted<Option<ConstExpr>> {
    bind_in(root, tree.declarations(), tree, session, dimensions)
}
pub(super) fn indexed_expression(
    root: ExprId,
    native: &Declarations,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dimensions: &PackedDimensions,
) -> Converted<Expr> {
    {
        let mut context = dimensions.clone();
        context.constant_indexed_base = true;
        expression_binding::bind_value(root, native, tree, session, &context, None)
    }
}
pub(super) fn bind_in(
    root: ExprId,
    native: &Declarations,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dimensions: &PackedDimensions,
) -> Converted<Option<ConstExpr>> {
    bind_in_context(
        root,
        native,
        tree,
        BindingSession::Active(session),
        dimensions,
        dimensions,
    )
    .map_err(|error| {
        error.with_location(procedural::source_span_in(
            native.expression(root).tokens,
            native,
        ))
    })
}
/// `value` with each name of a constant that only its literal holds, one
/// too wide for the numeric environment such as a wide enumeration member,
/// replaced by that literal: a cast folds its operand's value (IEEE
/// 1800-2023 6.24.1), which the name alone does not give.
pub(super) fn with_wide_literals(value: ConstExpr, dimensions: &PackedDimensions) -> ConstExpr {
    let wide = |value: Box<ConstExpr>| Box::new(with_wide_literals(*value, dimensions));
    match value {
        ConstExpr::Ident(name) if !dimensions.const_env.contains_key(&name) => {
            match dimensions.parameter_values.get(&name) {
                Some(Expr::Literal(text)) if typecheck::parse_integral_literal(text).is_some() => {
                    ConstExpr::Literal(text.clone())
                }
                _ => ConstExpr::Ident(name),
            }
        }
        ConstExpr::Literal(_) | ConstExpr::Ident(_) => value,
        ConstExpr::Select { expr, bit } => ConstExpr::Select {
            expr: wide(expr),
            bit: wide(bit),
        },
        ConstExpr::SelectRange {
            expr,
            msb,
            lsb,
            signed,
        } => ConstExpr::SelectRange {
            expr: wide(expr),
            msb: wide(msb),
            lsb: wide(lsb),
            signed,
        },
        ConstExpr::Resize {
            expr,
            width,
            signed,
        } => ConstExpr::Resize {
            expr: wide(expr),
            width,
            signed,
        },
        ConstExpr::Function { callee, args, site } => ConstExpr::Function {
            callee,
            args: args
                .into_iter()
                .map(|arg| with_wide_literals(arg, dimensions))
                .collect(),
            site,
        },
        ConstExpr::Unary { op, expr } => ConstExpr::Unary {
            op,
            expr: wide(expr),
        },
        ConstExpr::Binary { left, op, right } => ConstExpr::Binary {
            left: wide(left),
            op,
            right: wide(right),
        },
        ConstExpr::Mux {
            condition,
            then_expr,
            else_expr,
        } => ConstExpr::Mux {
            condition: wide(condition),
            then_expr: wide(then_expr),
            else_expr: wide(else_expr),
        },
    }
}

// A bound such as P-1 only needs the supplied dimensions. Allocate a
// private session on the first semantic operation (for example a type
// query or a call) and share it across the bounds of the same query.
enum BindingSession<'a> {
    Active(&'a mut Session),
    Query(&'a Session, &'a mut Option<Box<Session>>),
}

impl BindingSession<'_> {
    fn get(&mut self) -> &mut Session {
        match self {
            Self::Active(session) => session,
            Self::Query(parent, local) => {
                local.get_or_insert_with(|| Box::new(expression_types::constant_session(parent)))
            }
        }
    }
}

pub(super) fn bind_query(
    root: ExprId,
    native: &Declarations,
    tree: &AnalysisContext<'_>,
    parent: &Session,
    dimensions: &PackedDimensions,
    local: &mut Option<Box<Session>>,
) -> Converted<Option<ConstExpr>> {
    bind_in_context(
        root,
        native,
        tree,
        BindingSession::Query(parent, local),
        dimensions,
        dimensions,
    )
}

fn bind_in_context(
    root: ExprId,
    native: &Declarations,
    tree: &AnalysisContext<'_>,
    mut session: BindingSession<'_>,
    dimensions: &PackedDimensions,
    query_dimensions: &PackedDimensions,
) -> Converted<Option<ConstExpr>> {
    enum Job {
        Enter(ExprId),
        Unary(String),
        Binary(String),
        Mux,
        System(SystemFunction, usize),
        Cast(casts::RuntimeCastTarget),
        Select(String, usize),
        /// `left inside {items}`: whether each item is a range.
        Inside(Vec<bool>),
        /// A value to push as it is.
        Value(ConstExpr),
    }
    let mut jobs = vec![Job::Enter(root)];
    let mut values = Vec::new();
    while let Some(job) = jobs.pop() {
        match job {
            Job::Enter(id)
                if matches!(
                    native.expression(id).kind,
                    ExprKind::ArrayMethodWith { .. }
                        | ExprKind::Member { .. }
                        | ExprKind::Call { .. }
                ) && let Some(value) = array_reductions::constant(
                    id,
                    native,
                    tree,
                    session.get(),
                    query_dimensions,
                )? =>
            {
                values.push(value);
            }
            Job::Enter(id) if timescales::is_query(id, native) => {
                values.push(ConstExpr::Literal(
                    parameters::format_typed_parameter_literal(
                        i128::from(timescales::query(id, tree)?),
                        32,
                        true,
                    ),
                ));
            }
            // A comparison of type references is a constant (6.23).
            Job::Enter(id) if expression_binding::type_references::compares(id, native) => {
                let Expr::Literal(value) = expression_binding::type_references::comparison(
                    tree,
                    session.get(),
                    id,
                    native,
                    dimensions,
                )?
                else {
                    unreachable!("a type comparison folds to a literal")
                };
                values.push(ConstExpr::Literal(value));
            }
            Job::Enter(id) if dimensions.effect_values.contains_key(&id) => {
                let Some(value) = selects::indexed_expression_value(
                    tree,
                    session.get(),
                    dimensions.effect_values[&id].clone(),
                    query_dimensions,
                ) else {
                    return Ok(None);
                };
                values.push(value);
            }
            Job::Enter(id) => match &native.expression(id).kind {
                ExprKind::Group(inner) | ExprKind::MinTypMax { typical: inner, .. } => {
                    jobs.push(Job::Enter(*inner));
                }
                ExprKind::Literal(text) => {
                    let Some(value) = constant_literal(id, text, tree)? else {
                        return Ok(None);
                    };
                    values.push(value);
                }
                ExprKind::Name(name) if name.spelling == "$" => {
                    values.push(ConstExpr::Literal("$".into()))
                }
                ExprKind::Name(name) if !name.spelling.starts_with('$') => {
                    let name = instances::normalize_identifier(&name.spelling);
                    let literal = dimensions.parameter_values.get(&name).and_then(|value| {
                        let Expr::Literal(text) = value else {
                            return None;
                        };
                        (text.contains(['.', 'e', 'E']) && text.parse::<f64>().is_ok())
                            .then(|| ConstExpr::Literal(text.clone()))
                    });
                    values.push(literal.unwrap_or(ConstExpr::Ident(name)));
                }
                ExprKind::Unary {
                    operator,
                    expression,
                    postfix: false,
                } => {
                    if constants::unary_op_from_text(operator).is_none()
                        && constants::negated_reduction_from_text(operator).is_none()
                    {
                        return Ok(None);
                    }
                    jobs.push(Job::Unary(operator.clone()));
                    jobs.push(Job::Enter(*expression));
                }
                ExprKind::Binary {
                    left,
                    operator,
                    right,
                } if operator == "inside" => {
                    // A set membership test of constants is a constant
                    // (IEEE 1800-2023 11.4.13).
                    let ExprKind::Set(items) = &native.expression(*right).kind else {
                        return Ok(None);
                    };
                    // The left operand must be singular. On the right, each
                    // published array parameter element is a member (11.4.13).
                    let unpacked = |id: ExprId| {
                        let ExprKind::Name(name) = &native
                            .expression(expression_binding::ungroup(id, native))
                            .kind
                        else {
                            return false;
                        };
                        let name = instances::normalize_identifier(&name.spelling);
                        array_parameters::names_array_parameter(tree, &name)
                            || [dimensions, query_dimensions].iter().any(|scope| {
                                scope.array_parameter_values.contains_key(&name)
                                    || scope
                                        .get(&name)
                                        .is_some_and(|shape| !shape.unpacked.is_empty())
                            })
                    };
                    if unpacked(*left) {
                        return Ok(None);
                    }
                    let operand = |id| match &native
                        .expression(expression_binding::ungroup(id, native))
                        .kind
                    {
                        // Preserve unbased fills until the comparison width is known.
                        ExprKind::Literal(text)
                            if casts::resize_unbased_fill_literal_for_cast(text, 1, false)
                                .is_some() =>
                        {
                            Job::Value(ConstExpr::Literal(text.clone()))
                        }
                        _ => Job::Enter(id),
                    };
                    let mut ranges = Vec::new();
                    let mut operands = vec![operand(*left)];
                    for item in items {
                        match item.kind {
                            DimensionKind::Index(id) if unpacked(id) => {
                                let ExprKind::Name(name) = &native
                                    .expression(expression_binding::ungroup(id, native))
                                    .kind
                                else {
                                    return Ok(None);
                                };
                                let name = instances::normalize_identifier(&name.spelling);
                                let env = &dimensions.const_env;
                                let bound = |side| {
                                    env.get(&dimensions::parameter_element_marker(&name, side))
                                };
                                let (Some(&left), Some(&right)) = (bound("left"), bound("right"))
                                else {
                                    return Ok(None);
                                };
                                for index in left.min(right)..=left.max(right) {
                                    let Some(text) =
                                        parameters::array_element_value(&name, index, env)
                                            .and_then(|value| expr_to_const(session.get(), value))
                                    else {
                                        return Ok(None);
                                    };
                                    ranges.push(false);
                                    operands.push(Job::Value(text));
                                }
                            }
                            DimensionKind::Index(id) => {
                                ranges.push(false);
                                operands.push(operand(id));
                            }
                            DimensionKind::Range { left, right } => {
                                ranges.push(true);
                                operands.extend([operand(left), operand(right)]);
                            }
                            _ => return Ok(None),
                        }
                    }
                    jobs.push(Job::Inside(ranges));
                    jobs.extend(operands.into_iter().rev());
                }
                ExprKind::Binary {
                    left,
                    operator,
                    right,
                } => {
                    if !matches!(operator.as_str(), "->" | "<->")
                        && constants::binary_op_from_text(operator).is_none()
                    {
                        return Ok(None);
                    }
                    // A string operand orders the operands as strings
                    // (11.4.4), not as the integral values of their bytes.
                    if matches!(operator.as_str(), "<" | "<=" | ">" | ">=")
                        && (typename_operand(*left, native).is_some()
                            || typename_operand(*right, native).is_some())
                    {
                        let mut text = |id| -> Converted<Option<Vec<u8>>> {
                            let id = expression_binding::ungroup(id, native);
                            if let Some(argument) = typename_operand(id, native) {
                                return Ok(Some(
                                    type_names::query_string(
                                        argument,
                                        tree,
                                        session.get(),
                                        query_dimensions,
                                    )?
                                    .into_bytes(),
                                ));
                            }
                            Ok(match &native.expression(id).kind {
                                ExprKind::Literal(text) => {
                                    expression_binding::string_literal_bytes(text)
                                }
                                _ => None,
                            })
                        };
                        let (Some(left), Some(right)) = (text(*left)?, text(*right)?) else {
                            return Ok(None);
                        };
                        let ordering = left.cmp(&right);
                        let holds = match operator.as_str() {
                            "<" => ordering.is_lt(),
                            "<=" => ordering.is_le(),
                            ">" => ordering.is_gt(),
                            _ => ordering.is_ge(),
                        };
                        values.push(ConstExpr::Literal(
                            if holds { "1'b1" } else { "1'b0" }.into(),
                        ));
                        continue;
                    }
                    jobs.push(Job::Binary(operator.clone()));
                    jobs.push(Job::Enter(*right));
                    jobs.push(Job::Enter(*left));
                }
                ExprKind::Conditional {
                    condition,
                    then_expression,
                    else_expression,
                } => {
                    jobs.push(Job::Mux);
                    jobs.push(Job::Enter(*else_expression));
                    jobs.push(Job::Enter(*then_expression));
                    jobs.push(Job::Enter(*condition));
                }
                ExprKind::Cast { target, expression } => {
                    let target = match expression_binding::cast_target_native(
                        *target,
                        *expression,
                        native,
                        tree,
                        session.get(),
                        query_dimensions,
                    ) {
                        Ok(target) => target,
                        Err(error) if error.is_unsupported() => return Ok(None),
                        Err(error) => return Err(error),
                    };
                    jobs.push(Job::Cast(target));
                    jobs.push(Job::Enter(*expression));
                }
                ExprKind::Concatenation(_) | ExprKind::Replication { .. } => {
                    // Actual values retain the parent's specialization context.
                    // The symbolic context deliberately omits its numeric env,
                    // but a concat must be folded to a typed literal here.
                    let expr = expression_binding::bind_value(
                        id,
                        native,
                        tree,
                        session.get(),
                        query_dimensions,
                        None,
                    )?;
                    let Some(value) = selects::indexed_expression_value(
                        tree,
                        session.get(),
                        expr,
                        query_dimensions,
                    ) else {
                        return Ok(None);
                    };
                    values.push(value);
                }

                ExprKind::Call {
                    expression,
                    arguments,
                } if matches!(&native.expression(*expression).kind,ExprKind::Name(name) if name.spelling=="$isunbounded") =>
                {
                    let presence = arguments
                        .iter()
                        .map(|a| {
                            if a.value.is_some() {
                                system_functions::Arg::Given
                            } else {
                                system_functions::Arg::Omitted
                            }
                        })
                        .collect::<Vec<_>>();
                    system_functions::check_function_call(
                        "$isunbounded",
                        (!arguments.iter().any(|a| a.name.is_some()))
                            .then_some(presence.as_slice()),
                    )?;
                    let Some(value) = parameters::isunbounded_operand(
                        tree,
                        arguments.first().and_then(|arg| arg.value),
                        native,
                        &query_dimensions.const_env,
                    )?
                    else {
                        return Ok(None);
                    };
                    values.push(ConstExpr::Literal(format!("1'b{}", usize::from(value))));
                }
                ExprKind::Call {
                    expression,
                    arguments,
                } if matches!(&native.expression(*expression).kind,ExprKind::Name(name) if matches!(name.spelling.as_str(),"$clog2"|"$signed"|"$unsigned")) =>
                {
                    let ExprKind::Name(name) = &native.expression(*expression).kind else {
                        unreachable!()
                    };
                    let presence = arguments
                        .iter()
                        .map(|a| {
                            if a.value.is_some() {
                                system_functions::Arg::Given
                            } else {
                                system_functions::Arg::Omitted
                            }
                        })
                        .collect::<Vec<_>>();
                    let function = system_functions::check_function_call(
                        &name.spelling,
                        (!arguments.iter().any(|a| a.name.is_some()))
                            .then_some(presence.as_slice()),
                    )?;
                    jobs.push(Job::System(function, arguments.len()));
                    jobs.extend(
                        arguments
                            .iter()
                            .rev()
                            .filter_map(|a| a.value)
                            .map(Job::Enter),
                    );
                }
                ExprKind::Select { .. } => {
                    let mut base = id;
                    let mut indices = Vec::new();
                    while let ExprKind::Select {
                        expression,
                        dimension,
                    } = &native.expression(base).kind
                    {
                        let DimensionKind::Index(index) = dimension.kind else {
                            break;
                        };
                        indices.push(index);
                        base = *expression;
                    }
                    if let ExprKind::Name(name) = &native.expression(base).kind {
                        // Override expressions retain symbolic values, but a packed
                        // element still has its declared width and coordinates.
                        // The symbolic context deliberately has no numeric env.
                        let name_key = instances::normalize_identifier(&name.spelling);
                        if dimensions.const_env.is_empty()
                            && query_dimensions.get(&name_key).is_some_and(|shape| {
                                shape.packed.len() > 1 || !shape.unpacked.is_empty()
                            })
                        {
                            let value = indexed_expression(
                                id,
                                native,
                                tree,
                                session.get(),
                                query_dimensions,
                            )?;
                            let value = if query_dimensions
                                .array_parameter_values
                                .contains_key(&name_key)
                            {
                                selects::indexed_expression_value(
                                    tree,
                                    session.get(),
                                    value,
                                    query_dimensions,
                                )
                            } else {
                                expr_to_index_const(tree, session.get(), value, query_dimensions)
                            };
                            values.push(
                                value.ok_or_else(|| unsupported("parameter selection shape"))?,
                            );
                            continue;
                        }
                        indices.reverse();
                        jobs.push(Job::Select(
                            instances::normalize_identifier(&name.spelling),
                            indices.len(),
                        ));
                        jobs.extend(indices.into_iter().rev().map(Job::Enter));
                    } else {
                        let value = match indexed_expression(
                            id,
                            native,
                            tree,
                            session.get(),
                            query_dimensions,
                        ) {
                            Ok(value) => value,
                            Err(error) if error.is_unsupported() => return Ok(None),
                            Err(error) => return Err(error),
                        };
                        let Some(value) = selects::indexed_expression_value(
                            tree,
                            session.get(),
                            value,
                            query_dimensions,
                        ) else {
                            return Ok(None);
                        };
                        values.push(value);
                    }
                }
                // A coverage function is no constant system function
                // (11.2.1), although its call folds to a literal.
                ExprKind::Call { expression, .. }
                    if matches!(&native.expression(*expression).kind, ExprKind::Name(name)
                        if SystemFunction::from_name(&name.spelling)
                            .is_some_and(SystemFunction::is_coverage)) =>
                {
                    let ExprKind::Name(name) = &native.expression(*expression).kind else {
                        unreachable!()
                    };
                    return Err(AnalyzerError::InvalidSystemTfCall {
                        name: name.spelling.clone(),
                        detail: "a coverage function is not a constant system function".into(),
                    });
                }
                ExprKind::Call { .. } | ExprKind::Member { .. } => {
                    // A member of a packed structure parameter is a constant
                    // of the member's type (11.2.1, 7.2.1). Fold it here: a
                    // dimension or a generate condition has no layout to
                    // select from, and an override is evaluated before the
                    // instance that receives it exists.
                    if let Some((root, index, path)) = parameter_member(id, native, tree) {
                        let literal = match index {
                            None => parameters::member_literal(
                                &root,
                                &path,
                                &query_dimensions.const_env,
                            ),
                            // A member of an element of an array parameter,
                            // whose index is a constant (11.2.1).
                            Some(index) => element_member_literal(
                                &root,
                                index,
                                &path,
                                native,
                                tree,
                                session.get(),
                                query_dimensions,
                            ),
                        };
                        if let Some(literal) = literal {
                            values.push(ConstExpr::Literal(literal));
                            continue;
                        }
                    }
                    let is_query = matches!(&native.expression(id).kind,ExprKind::Call{expression,..} if matches!(&native.expression(*expression).kind,ExprKind::Name(name) if SystemFunction::from_name(&name.spelling).is_some_and(|f|f.is_data_query()||matches!(f,SystemFunction::Isunbounded|SystemFunction::Typename))));
                    let mut context = if is_query {
                        query_dimensions.clone()
                    } else {
                        dimensions.clone()
                    };
                    context.subroutine_param_names =
                        Arc::new(const_functions::argument_names(&tree.functions));
                    let outer_query = std::mem::replace(
                        &mut session.get().constant_query,
                        is_query.then_some(id),
                    );
                    let bound = expression_binding::bind_value(
                        id,
                        native,
                        tree,
                        session.get(),
                        &context,
                        None,
                    );
                    session.get().constant_query = outer_query;
                    let value = match bound {
                        Ok(value) => value,
                        Err(error) if error.is_unsupported() => return Ok(None),
                        Err(error) => return Err(error),
                    };
                    let mut runtime_size = false;
                    if is_query {
                        lifetimes::visit_calls(&value, &mut |callee, _| {
                            runtime_size |= matches!(callee, Callee::Object(op)
                                if matches!(**op, ObjectOp::RecordArrayBits(_) | ObjectOp::Container { op: ContainerOp::BitSize { .. }, .. }))
                                || matches!(callee, Callee::String(StringOp::BitSize { .. }));
                        });
                    }
                    if runtime_size {
                        return Err(AnalyzerError::InvalidSystemTfCall {
                            name: "$bits".into(),
                            detail:
                                "a dynamically sized value has no elaboration-time bit-stream size"
                                    .into(),
                        });
                    }
                    // A `$typename` string is the constant of its bytes, as a
                    // string literal is (5.9).
                    let value = match value {
                        Expr::Call {
                            callee: Callee::String(StringOp::FromBits),
                            mut args,
                            ..
                        } if is_query && matches!(args.as_slice(), [Some(Expr::Literal(_))]) => {
                            args.pop().flatten().unwrap()
                        }
                        value => value,
                    };
                    // A member of a constant function result can select a
                    // signed range or convert a field to two states.
                    let selected_member =
                        matches!(&native.expression(id).kind, ExprKind::Member { .. })
                            && matches!(value, Expr::Select { .. } | Expr::Resize { .. });
                    // `$sformatf` of constants is a constant (11.2.1): the
                    // string it makes, once the values of its operands are
                    // known. Parameters whose values are literals, as those
                    // of strings are, are known here.
                    if selected_member
                        || matches!(
                            &value,
                            Expr::Call {
                                callee: Callee::String(StringOp::Format { .. }),
                                ..
                            }
                        )
                    {
                        let Some(value) = selects::indexed_expression_value(
                            tree,
                            session.get(),
                            value,
                            dimensions,
                        ) else {
                            return Ok(None);
                        };
                        values.push(value);
                        continue;
                    }
                    let countbits = matches!(
                        &value,
                        Expr::Call {
                            callee: Callee::System(SystemFunction::Countbits),
                            ..
                        }
                    );
                    let Some(value) = (if countbits {
                        constants::countbits_constant_call(
                            tree,
                            session.get(),
                            value,
                            &dimensions.const_env,
                        )
                    } else {
                        constants::user_call_value(
                            tree,
                            session.get(),
                            value,
                            &dimensions.const_env,
                        )
                    }) else {
                        return Ok(None);
                    };
                    values.push(value);
                }
                ExprKind::ArrayMethodWith { .. } => {
                    return Err(unsupported("array method with expression"));
                }
                _ => return Ok(None),
            },
            Job::Cast(target) => {
                let value = values.pop().ok_or_else(disagreement)?;
                let value = with_wide_literals(value, dimensions);
                let Some(value) = casts::cast_constant_target(
                    tree,
                    session.get(),
                    value,
                    target,
                    &query_dimensions.const_env,
                ) else {
                    return Ok(None);
                };
                values.push(value);
            }
            Job::Unary(op) => {
                let expr = values.pop().ok_or_else(disagreement)?;
                values.push(
                    constants::unary_const_expr_from_text(&op, expr).ok_or_else(disagreement)?,
                );
            }
            Job::Binary(op) => {
                let right = values.pop().ok_or_else(disagreement)?;
                let left = values.pop().ok_or_else(disagreement)?;
                let left = if op == "->" || op == "<->" {
                    ConstExpr::Unary {
                        op: UnaryOp::LogicNot,
                        expr: Box::new(left),
                    }
                } else {
                    left
                };
                let right = if op == "<->" {
                    ConstExpr::Unary {
                        op: UnaryOp::LogicNot,
                        expr: Box::new(right),
                    }
                } else {
                    right
                };
                values.push(ConstExpr::Binary {
                    left: Box::new(left),
                    op: if op == "<->" {
                        BinaryOp::Eq
                    } else if op == "->" {
                        BinaryOp::LogicOr
                    } else {
                        constants::binary_op_from_text(&op).ok_or_else(disagreement)?
                    },
                    right: Box::new(right),
                });
            }
            Job::Value(value) => values.push(value),
            Job::Inside(ranges) => {
                let count = ranges
                    .iter()
                    .map(|range| if *range { 2 } else { 1 })
                    .sum::<usize>();
                let start = values
                    .len()
                    .checked_sub(count + 1)
                    .ok_or_else(disagreement)?;
                let mut operands = values.split_off(start);
                // The operands are compared at the width of the widest
                // (11.4.13), which an unbased unsized literal fills.
                let is_fill = |operand: &ConstExpr| {
                    matches!(operand, ConstExpr::Literal(text)
                        if casts::resize_unbased_fill_literal_for_cast(text, 1, false).is_some())
                };
                // A function's declared result width also sizes a fill, even
                // when another member of the set matches first (11.4.13).
                if operands.iter().any(is_fill) {
                    let env = &query_dimensions.const_env;
                    let mut width = 1;
                    for operand in &operands {
                        if is_fill(operand) || parameters::is_unbounded(operand, env) {
                            continue;
                        }
                        let Some(bits) = parameters::infer_const_expr_type_with_functions(
                            &tree.functions,
                            operand,
                            env,
                        )
                        .map(|ty| ty.width)
                        .or_else(|| {
                            const_functions::eval_expression_literal(
                                &tree.functions,
                                &parameters::const_expr_to_expr(operand.clone()),
                                env,
                            )
                            .map(|literal| literal.width)
                        }) else {
                            return Ok(None);
                        };
                        width = width.max(bits);
                    }
                    for operand in &mut operands {
                        if let ConstExpr::Literal(text) = operand
                            && let Some(filled) =
                                casts::resize_unbased_fill_literal_for_cast(text, width, false)
                        {
                            *text = filled;
                        }
                    }
                }
                let mut operands = operands.into_iter();
                let left = operands.next().ok_or_else(disagreement)?;
                let binary = |left: ConstExpr, op, right: ConstExpr| ConstExpr::Binary {
                    left: Box::new(left),
                    op,
                    right: Box::new(right),
                };
                // Combine value and range comparisons with logical or (11.4.13).
                let mut tests = Vec::new();
                for range in ranges {
                    let first = operands.next().ok_or_else(disagreement)?;
                    tests.push(if range {
                        let last = operands.next().ok_or_else(disagreement)?;
                        let bound = |expr| {
                            (!parameters::is_unbounded(&expr, &query_dimensions.const_env))
                                .then_some(expr)
                        };
                        constant_folding::inside_range(&left, bound(first), bound(last))
                    } else {
                        constant_folding::inside_value(&left, first, Some(&tree.functions))
                    });
                }
                // Parameter arrays can publish thousands of elements; keep
                // the constant evaluator's recursion logarithmic in their count.
                while tests.len() > 1 {
                    let mut next = Vec::with_capacity(tests.len().div_ceil(2));
                    let mut terms = tests.into_iter();
                    while let Some(left) = terms.next() {
                        next.push(match terms.next() {
                            Some(right) => binary(left, BinaryOp::LogicOr, right),
                            None => left,
                        });
                    }
                    tests = next;
                }
                values.push(tests.pop().ok_or_else(disagreement)?);
            }
            Job::Mux => {
                let else_expr = values.pop().ok_or_else(disagreement)?;
                let then_expr = values.pop().ok_or_else(disagreement)?;
                let condition = values.pop().ok_or_else(disagreement)?;
                values.push(ConstExpr::Mux {
                    condition: Box::new(condition),
                    then_expr: Box::new(then_expr),
                    else_expr: Box::new(else_expr),
                });
            }
            Job::System(function, count) => {
                let start = values.len().checked_sub(count).ok_or_else(disagreement)?;
                let args = values.split_off(start);
                values.push(ConstExpr::call(
                    Callee::System(function),
                    args,
                    session.get(),
                ));
            }
            Job::Select(name, count) => {
                let start = values.len().checked_sub(count).ok_or_else(disagreement)?;
                let mut indices = values.split_off(start);
                let constant_indices = indices
                    .iter()
                    .map(|index| eval_ast_const_expr(&tree.functions, index, &dimensions.const_env))
                    .collect::<Option<Vec<_>>>();
                if let Some([index]) = constant_indices.as_deref()
                    && let Some(literal) =
                        parameters::array_element_value(&name, *index, &dimensions.const_env)
                            .and_then(|value| expr_to_const(session.get(), value))
                {
                    values.push(literal);
                } else if let Some([index, selects @ ..]) = constant_indices.as_deref()
                    && let Some(literal) = parameters::array_element_select_literal(
                        &name,
                        *index,
                        selects,
                        &dimensions.const_env,
                    )
                {
                    // A select of the element's packed dimensions, such as
                    // `table_p[0][1]`.
                    values.push(ConstExpr::Literal(literal));
                } else if dimensions
                    .get(&name)
                    .is_some_and(|shape| !shape.unpacked.is_empty())
                {
                    // An element of an unpacked array whose elements are not
                    // constants here; a bit-select of the name would select
                    // from another value.
                    return Ok(None);
                } else if let Some(constant) = &constant_indices
                    && let Some(literal) =
                        parameter_element_literal(&name, constant, &dimensions.const_env)
                {
                    values.push(ConstExpr::Literal(literal));
                } else if let Some(constant) = &constant_indices
                    && let Some((window, signed)) =
                        parameters::parameter_element_window(&name, constant, &dimensions.const_env)
                {
                    // An element of a parameter wider than the numeric
                    // environment holds: a select of its value, which folds
                    // where the value is known (IEEE 1800-2023 7.4.1).
                    values.push(match window {
                        Ok((offset, width)) => ConstExpr::SelectRange {
                            expr: Box::new(ConstExpr::Ident(name)),
                            msb: Box::new(ConstExpr::Literal((offset + width - 1).to_string())),
                            lsb: Box::new(ConstExpr::Literal(offset.to_string())),
                            signed,
                        },
                        // An index out of range reads 0 for two-state or X for four-state (11.5.1).
                        Err(width) => {
                            let fill = if dimensions::parameter_is_two_state_in_const_env(
                                &dimensions.const_env,
                                &name,
                            ) {
                                "0"
                            } else {
                                "x"
                            };
                            ConstExpr::Literal(format!(
                                "{width}'{}b{}",
                                if signed { "s" } else { "" },
                                fill.repeat(width)
                            ))
                        }
                    });
                } else if indices.len() == 1
                    && parameters::parameter_rank(&name, &dimensions.const_env)
                        .is_none_or(|rank| rank <= 1)
                {
                    // A bit of a vector; an element of a parameter of more
                    // packed dimensions is no bit of it.
                    values.push(ConstExpr::Select {
                        expr: Box::new(ConstExpr::Ident(name)),
                        bit: Box::new(indices.pop().unwrap()),
                    });
                } else {
                    return Ok(None);
                }
            }
        }
    }
    if values.len() != 1 {
        return Err(disagreement());
    }
    Ok(values.pop())
}
pub(super) fn packed_ranges(
    dimensions: &[Dimension],
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    env: &ConstEnv,
    aliases: &TypeAliases,
) -> Converted<Vec<PackedRange>> {
    let context = PackedDimensions::new(HashMap::default(), env, aliases);
    type_binding::binding::packed_ranges(dimensions, tree, session, &context)
}

pub(super) fn unpacked_ranges(
    dimensions: &[Dimension],
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    env: &ConstEnv,
    aliases: &TypeAliases,
) -> Converted<Vec<UnpackedRange>> {
    let context = PackedDimensions::new(HashMap::default(), env, aliases);
    dimensions
        .iter()
        .map(|dimension| bind_unpacked_dimension(dimension, tree, session, &context))
        .collect()
}

pub(super) fn unpacked_dimension(
    dimension: &Dimension,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    env: &ConstEnv,
    aliases: &TypeAliases,
) -> Converted<UnpackedRange> {
    let context = PackedDimensions::new(HashMap::default(), env, aliases);
    bind_unpacked_dimension(dimension, tree, session, &context)
}

/// Native array dimensions retain their authored bound handles.
pub(super) fn bind_unpacked_ranges(
    dimensions: &[Dimension],
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    context: &PackedDimensions,
) -> Converted<Vec<UnpackedRange>> {
    dimensions
        .iter()
        .map(|dimension| bind_unpacked_dimension(dimension, tree, session, context))
        .collect()
}
pub(super) fn bind_unpacked_dimension(
    dimension: &Dimension,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    context: &PackedDimensions,
) -> Converted<UnpackedRange> {
    let range = match dimension.kind {
        DimensionKind::Range { left, right } => bind(left, tree, session, context)?
            .zip(bind(right, tree, session, context)?)
            .map(|(left, right)| UnpackedRange::new(left, right)),
        DimensionKind::Index(size) => bind(size, tree, session, context)?.map(UnpackedRange::sized),
        DimensionKind::Unsized => return Err(unsupported("unsized unpacked array dimension")),
        DimensionKind::Queue(_) => return Err(unsupported("queue array dimension")),
        DimensionKind::Wildcard => return Err(unsupported("associative array dimension")),
        DimensionKind::Indexed { .. } => {
            return Err(unsupported("indexed array declaration dimension"));
        }
    };
    range.ok_or_else(|| unsupported("unresolved unpacked array dimension"))
}

/// The typed literal of member `path` of the element that native index
/// expression `index` selects in the array parameter `root`, when the index
/// is a constant in `dimensions` (IEEE 1800-2023 11.2.1).
fn element_member_literal(
    root: &str,
    index: ExprId,
    path: &str,
    native: &Declarations,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dimensions: &PackedDimensions,
) -> Option<String> {
    let env = &dimensions.const_env;
    let index = bind_in(index, native, tree, session, dimensions)
        .ok()
        .flatten()
        .and_then(|index| eval_ast_const_expr(&tree.functions, &index, env))?;
    parameters::array_element_member_literal(root, index, path, env)
}

/// The typed literal of native expression `id` if it selects, with a
/// constant index, a member of an element of an array parameter that is no
/// variable in `dimensions`, as in the initializer of another parameter.
pub(super) fn array_parameter_member(
    id: ExprId,
    native: &Declarations,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dimensions: &PackedDimensions,
) -> Option<String> {
    if !matches!(native.expression(id).kind, ExprKind::Member { .. }) {
        return None;
    }
    let (root, Some(index), path) = parameter_member(id, native, tree)? else {
        return None;
    };
    if dimensions.get(&root).is_some() {
        return None;
    }
    element_member_literal(&root, index, &path, native, tree, session, dimensions)
}

/// The parameter, the index of its element and the member path that native
/// expression `id` selects, if it selects a member, or a member of a member,
/// of a packed structure parameter or of an element of an unpacked array
/// parameter: `p.m`, `p.m.n`, `pkg::p.m` or `p[k].m`.
pub(super) fn parameter_member(
    mut id: ExprId,
    native: &Declarations,
    tree: &AnalysisContext<'_>,
) -> Option<(String, Option<ExprId>, String)> {
    let mut path = Vec::new();
    let mut index = None;
    let root = loop {
        match &native.expression(id).kind {
            ExprKind::Member {
                expression,
                separator,
                name,
            } if separator == "." && index.is_none() => {
                path.push(instances::normalize_identifier(&name.spelling));
                id = *expression;
            }
            ExprKind::Select {
                expression,
                dimension,
            } if index.is_none() && !path.is_empty() => {
                let DimensionKind::Index(selected) = dimension.kind else {
                    return None;
                };
                index = Some(selected);
                id = *expression;
            }
            ExprKind::Member {
                expression,
                separator,
                name,
            } if separator == "::" => {
                let ExprKind::Name(package) = &native.expression(*expression).kind else {
                    return None;
                };
                break scope::qualified_name(
                    tree,
                    &instances::normalize_identifier(&package.spelling),
                    &instances::normalize_identifier(&name.spelling),
                );
            }
            ExprKind::Name(name) => break instances::normalize_identifier(&name.spelling),
            _ => return None,
        }
    };
    if path.is_empty() {
        return None;
    }
    path.reverse();
    Some((root, index, path.join(".")))
}

/// The operand of native expression `id` if it is a `$typename` call.
fn typename_operand(id: ExprId, native: &Declarations) -> Option<ExprId> {
    let ExprKind::Call {
        expression,
        arguments,
    } = &native
        .expression(expression_binding::ungroup(id, native))
        .kind
    else {
        return None;
    };
    let ExprKind::Name(name) = &native.expression(*expression).kind else {
        return None;
    };
    match arguments.as_slice() {
        [argument]
            if SystemFunction::from_name(&name.spelling) == Some(SystemFunction::Typename) =>
        {
            argument.value
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn literal_binding_matches_general_binding() {
        let path = Path::new("literal.sv");
        for text in ["0", "31", "8'sh7f", "4'b1x0z", "1.25", "\"abc\""] {
            let tree = crate::source_tree::parse_source(
                &format!("module M #(parameter P={text});endmodule"),
                path,
            )
            .unwrap();
            let tree = AnalysisContext::unspecialized(&tree);
            let native = tree.declarations();
            let celox_sv_syntax::ParameterKind::Value {
                default: Some(id), ..
            } = native.units[0].parameters.as_ref().unwrap()[0].kind
            else {
                panic!()
            };
            let dims = PackedDimensions::default();
            let session = &mut Session::default();
            assert_eq!(
                expression(
                    id,
                    native,
                    &tree,
                    session,
                    &dims.const_env,
                    &dims.type_aliases
                )
                .unwrap(),
                bind(id, &tree, session, &dims).unwrap(),
                "{text}"
            );
        }
    }

    #[test]
    fn constant_bounds_materialize_a_private_session_only_for_semantic_queries() {
        let parent = Session::default();
        let mut dims = PackedDimensions::default();
        dims.const_env.insert("WIDTH".into(), 9);
        for (text, expected, private) in [
            ("3", 3, false),
            ("(WIDTH - 1) * 4", 32, false),
            ("$bits(logic)", 1, true),
        ] {
            let tree = crate::source_tree::parse_source(
                &format!("module M #(parameter P={text});endmodule"),
                Path::new("constant-query.sv"),
            )
            .unwrap();
            let tree = AnalysisContext::unspecialized(&tree);
            let native = tree.declarations();
            let celox_sv_syntax::ParameterKind::Value {
                default: Some(id), ..
            } = native.units[0].parameters.as_ref().unwrap()[0].kind
            else {
                panic!()
            };
            let mut local = None;
            let value = bind_query(id, native, &tree, &parent, &dims, &mut local)
                .unwrap()
                .unwrap();
            assert_eq!(
                eval_ast_const_expr(&tree.functions, &value, &dims.const_env),
                Some(expected),
                "{text}"
            );
            assert_eq!(local.is_some(), private, "{text}");
            if let Some(local) = local {
                assert!(local.class_specializations_frozen);
                assert!(!parent.class_specializations_frozen);
            }
        }
    }

    #[test]
    fn native_constant_literals_and_operators_supply_values() {
        let session = &mut Session::default();
        for (text, expected) in [("8", 8), ("7+8", 15), ("$bits(logic)", 1)] {
            let tree = crate::source_tree::parse_source(
                &format!("module M #(parameter P={text});endmodule"),
                Path::new("native-constant-values.sv"),
            )
            .unwrap();
            let tree = AnalysisContext::unspecialized(&tree);
            let celox_sv_syntax::ParameterKind::Value {
                default: Some(id), ..
            } = tree.declarations().units[0].parameters.as_ref().unwrap()[0].kind
            else {
                panic!()
            };
            let value = bind(id, &tree, session, &PackedDimensions::default())
                .unwrap()
                .unwrap();
            assert_eq!(
                eval_ast_const_expr(&tree.functions, &value, &ConstEnv::default()),
                Some(expected)
            );
        }
    }
    #[test]
    fn deeply_grouped_native_binding_uses_no_recursive_walk() {
        let session = &mut Session::default();
        let path = Path::new("deep-native-constant.sv");
        let tree =
            crate::source_tree::parse_source("module M #(parameter P=7);endmodule", path).unwrap();
        let tree = AnalysisContext::unspecialized(&tree);
        let native = Declarations::parse(
            &format!(
                "module M #(parameter P={}7{});endmodule",
                "(".repeat(10000),
                ")".repeat(10000)
            ),
            path,
        )
        .unwrap();
        let celox_sv_syntax::ParameterKind::Value {
            default: Some(id), ..
        } = native.units[0].parameters.as_ref().unwrap()[0].kind
        else {
            panic!()
        };
        assert_eq!(
            bind_in(id, &native, &tree, session, &PackedDimensions::default()).unwrap(),
            Some(ConstExpr::Literal("7".into()))
        );
    }
}
