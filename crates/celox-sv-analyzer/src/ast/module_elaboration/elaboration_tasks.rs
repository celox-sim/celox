//! IEEE 1800-2023 §20.11 elaboration system tasks (`$fatal`, `$error`, `$warning`, `$info`).
//!
//! Elaboration tasks run in elaboration order across active module, interface,
//! program, generate, and static-checker items. Each task whose arguments
//! resolve from constants executes right after constant elaboration so `$fatal`
//! terminates before later declarations fail on invalid parameters. Tasks whose
//! arguments inspect declared port or signal types (such as `$bits(sig)`) defer
//! until declared shapes are bound.

use super::*;
use crate::ir::{ElaborationDiagnostic, ElaborationSeverity, ElaborationTextPart};
use celox_design::FloatPrecision;
use celox_design::format::{DisplayFormatArg, FieldSpec, format_sv_display_arg, pad_veryl_field};
use celox_sv_syntax::{BodyItemKind, ElaborationTask, ElaborationTaskKind, ExprId, ExprKind};
use num_bigint::BigUint;

/// A task deferred from the early pass because one of its arguments could not
/// yet be bound or evaluated before port/signal shapes were declared.
pub(super) struct DeferredElaborationTask {
    item: generate::Item,
}

enum EvaluatedArg {
    Empty,
    /// Authored string literal (format template when unconsumed; packed/string
    /// value when consumed by a format specifier).
    StringLiteral(Vec<u8>),
    Value(ConstValue),
}

enum ConstValue {
    Integral {
        literal: typecheck::IntegralLiteral,
        is_string: bool,
        enum_name: Option<String>,
        pattern_text: Option<String>,
    },
    Real {
        value: f64,
        precision: FloatPrecision,
    },
    AggregateText(String),
}

enum EvalOutcome<T> {
    Ready(T),
    Defer,
}

impl ScopeElaboration<'_> {
    /// Early elaboration-task pass, right after constant elaboration and
    /// ignored-construct validation. Evaluates tasks whose arguments are
    /// already resolvable so `$fatal` terminates before later declarations fail.
    pub(super) fn elaboration_tasks_early(
        &mut self,
        syntax_tree: &AnalysisContext<'_>,
        session: &mut Session,
    ) -> Result<(), AnalyzerError> {
        if !should_run(self, syntax_tree) {
            return Ok(());
        }
        let active = generate::items(syntax_tree, session, &self.const_env, &self.type_aliases)?;
        let native = syntax_tree.declarations();
        let tasks: Vec<generate::Item> = active
            .iter()
            .filter(|item| {
                matches!(
                    native.body_item(item.id).kind,
                    BodyItemKind::ElaborationTask(_)
                )
            })
            .cloned()
            .collect();
        if tasks.is_empty() {
            return Ok(());
        }

        let dims = self.early_task_dimensions(syntax_tree, session);
        let parameter_values = dims.parameter_values.clone();
        let mut views = generate::ScopeViews::with_literals(&dims, &parameter_values);

        for item in &tasks {
            if !self.deferred_elaboration_tasks.is_empty() {
                self.deferred_elaboration_tasks
                    .push(DeferredElaborationTask { item: item.clone() });
                continue;
            }
            let (view_dims, view_literals) = views.get(item);
            match evaluate_item(
                item,
                syntax_tree,
                session,
                view_dims,
                view_literals,
                &self.name,
                false,
            )? {
                EvalOutcome::Ready(diagnostic) => {
                    if self.record_elaboration_diagnostic(diagnostic) {
                        return Err(self.take_elaboration_failure(session));
                    }
                }
                EvalOutcome::Defer => {
                    self.deferred_elaboration_tasks
                        .push(DeferredElaborationTask { item: item.clone() });
                }
            }
        }

        if self.deferred_elaboration_tasks.is_empty() && !self.elaboration_errors.is_empty() {
            return Err(self.take_elaboration_failure(session));
        }
        Ok(())
    }

    /// Late elaboration-task pass, after port/signal shapes and array parameter
    /// values have been bound. Evaluates any tasks deferred from the early pass
    /// and rejects non-constant arguments.
    pub(super) fn elaboration_tasks_late(
        &mut self,
        syntax_tree: &AnalysisContext<'_>,
        session: &mut Session,
    ) -> Result<(), AnalyzerError> {
        let deferred = std::mem::take(&mut self.deferred_elaboration_tasks);
        if deferred.is_empty() {
            return Ok(());
        }
        let base_dims = self.packed_dimensions.clone();
        let parameter_values = self.parameter_values.clone();
        let mut views = generate::ScopeViews::with_literals(&base_dims, &parameter_values);

        for DeferredElaborationTask { item } in &deferred {
            let (view_dims, view_literals) = views.get(item);
            match evaluate_item(
                item,
                syntax_tree,
                session,
                view_dims,
                view_literals,
                &self.name,
                true,
            )? {
                EvalOutcome::Ready(diagnostic) => {
                    if self.record_elaboration_diagnostic(diagnostic) {
                        return Err(self.take_elaboration_failure(session));
                    }
                }
                EvalOutcome::Defer => {
                    unreachable!("strict elaboration task evaluation never defers");
                }
            }
        }

        if !self.elaboration_errors.is_empty() {
            return Err(self.take_elaboration_failure(session));
        }
        Ok(())
    }

    /// Record an evaluated elaboration diagnostic. Returns `true` if `$fatal`
    /// must terminate elaboration immediately.
    fn record_elaboration_diagnostic(&mut self, diagnostic: ElaborationDiagnostic) -> bool {
        match diagnostic.severity {
            ElaborationSeverity::Fatal => {
                self.elaboration_errors.push(diagnostic);
                true
            }
            ElaborationSeverity::Error => {
                self.elaboration_errors.push(diagnostic);
                false
            }
            ElaborationSeverity::Warning | ElaborationSeverity::Info => {
                self.elaboration_messages.push(diagnostic);
                false
            }
        }
    }

    fn take_elaboration_failure(&mut self, session: &mut Session) -> AnalyzerError {
        for message in self
            .imported
            .elaboration_messages
            .iter()
            .cloned()
            .chain(std::mem::take(&mut self.elaboration_messages))
        {
            let warning = match message.severity {
                ElaborationSeverity::Warning => {
                    warnings::AnalyzerWarning::ElaborationWarning(message)
                }
                ElaborationSeverity::Info => warnings::AnalyzerWarning::ElaborationInfo(message),
                ElaborationSeverity::Fatal | ElaborationSeverity::Error => continue,
            };
            warnings::append(&mut session.diagnostics, [warning]);
        }
        let mut errors = std::mem::take(&mut self.elaboration_errors);
        let first = errors.remove(0);
        let site = first.site.clone();
        AnalyzerError::Elaboration {
            diagnostic: Box::new(first),
            additional: errors,
        }
        .with_location(site)
    }

    fn early_task_dimensions(
        &self,
        syntax_tree: &AnalysisContext<'_>,
        session: &mut Session,
    ) -> PackedDimensions {
        let mut dims: ScopedMap<VariableDimensions> =
            parameter_packed_dimensions_with_imported(&self.parameters, self.imported).into();
        for signal in self.imported.signals.iter().chain(
            self.array_parameters
                .iter()
                .map(|parameter| &parameter.signal),
        ) {
            if dims.get(signal.name()).is_none() {
                dims.insert(
                    signal.name().to_string(),
                    procedural::dimensions_from_type(signal.r#type()),
                );
            }
        }
        let parameter_values = parameter_value_env_with_imported(
            syntax_tree,
            session,
            &self.parameters,
            &self.const_env,
            self.imported,
        );
        let mut packed = PackedDimensions::new(dims, &self.const_env, &self.type_aliases);
        packed.parameter_values = parameter_values.into();
        let mut array_values: HashMap<String, Expr> = scope::imported(syntax_tree)
            .array_parameter_values()
            .collect();
        for parameter in &self.array_parameters {
            let name = parameter.signal.name();
            if !array_values.contains_key(name)
                && let Some(text) = parameters::array_parameter_literal(name, &self.const_env)
            {
                array_values.insert(name.to_string(), Expr::Literal(text));
            }
        }
        packed.array_parameter_values = array_values.into();
        packed.constant_types = self.constant_types();
        packed
    }
}

fn should_run(scope: &ScopeElaboration<'_>, syntax_tree: &AnalysisContext<'_>) -> bool {
    if scope.imported.declarations_only || scope.is_package || syntax_tree.interface_port_view {
        return false;
    }
    syntax_tree.root_unit().is_ok_and(|unit| {
        unit.kind.is_module_like() || unit.kind == celox_sv_syntax::UnitKind::Interface
    })
}

fn evaluate_item(
    item: &generate::Item,
    syntax_tree: &AnalysisContext<'_>,
    session: &mut Session,
    dims: &PackedDimensions,
    literals: &HashMap<String, Expr>,
    module_name: &str,
    strict: bool,
) -> Result<EvalOutcome<ElaborationDiagnostic>, AnalyzerError> {
    let native = syntax_tree.declarations();
    let BodyItemKind::ElaborationTask(task) = &native.body_item(item.id).kind else {
        unreachable!("filtered to elaboration tasks");
    };
    let site = procedural::source_span(task.site_tokens, syntax_tree);
    let entered = item.enter(syntax_tree);
    let item_tree = item.scoped(&entered);

    let (finish_number, message_args) = match evaluate_finish_number(
        task,
        &item_tree,
        session,
        dims,
        literals,
        site.as_ref(),
        strict,
    )? {
        EvalOutcome::Ready(result) => result,
        EvalOutcome::Defer => return Ok(EvalOutcome::Defer),
    };

    let mut evaluated = Vec::with_capacity(message_args.len());
    for arg in message_args {
        let Some(expr_id) = *arg else {
            evaluated.push(EvaluatedArg::Empty);
            continue;
        };
        match evaluate_argument(
            task.kind,
            expr_id,
            &item_tree,
            session,
            dims,
            literals,
            site.as_ref(),
            strict,
        )? {
            EvalOutcome::Ready(value) => evaluated.push(value),
            EvalOutcome::Defer => return Ok(EvalOutcome::Defer),
        }
    }

    let parts = format_message(&evaluated, module_name);
    let scope = match (syntax_tree.instance_scope.as_deref(), item.scope_name()) {
        (Some(inst), "") => inst.to_string(),
        (Some(inst), gen_scope) => format!("{inst}.{gen_scope}"),
        (None, gen_scope) => gen_scope.to_string(),
    };
    let severity = match task.kind {
        ElaborationTaskKind::Fatal => ElaborationSeverity::Fatal,
        ElaborationTaskKind::Error => ElaborationSeverity::Error,
        ElaborationTaskKind::Warning => ElaborationSeverity::Warning,
        ElaborationTaskKind::Info => ElaborationSeverity::Info,
    };

    Ok(EvalOutcome::Ready(ElaborationDiagnostic {
        severity,
        finish_number,
        parts,
        scope,
        module: module_name.to_string(),
        site,
    }))
}

fn evaluate_finish_number<'a>(
    task: &'a ElaborationTask,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dims: &PackedDimensions,
    literals: &HashMap<String, Expr>,
    site: Option<&crate::ir::SourceSpan>,
    strict: bool,
) -> Result<EvalOutcome<(Option<u8>, &'a [Option<ExprId>])>, AnalyzerError> {
    if task.kind != ElaborationTaskKind::Fatal {
        return Ok(EvalOutcome::Ready((None, &task.arguments)));
    }
    let Some(first) = task.arguments.first() else {
        return Ok(EvalOutcome::Ready((Some(1), &[])));
    };
    let Some(expr_id) = *first else {
        return Ok(EvalOutcome::Ready((Some(1), &task.arguments[1..])));
    };
    let native = tree.declarations();
    let inner = expression_binding::ungroup(expr_id, native);
    if matches!(&native.expression(inner).kind, ExprKind::Literal(text) if text.starts_with('"')) {
        return Err(invalid_task(
            task.kind,
            "finish_number must be 0, 1, or 2, not a string literal (IEEE 1800-2023 20.11)",
            site,
        ));
    }
    let value = match evaluate_argument(
        task.kind, expr_id, tree, session, dims, literals, site, strict,
    )? {
        EvalOutcome::Ready(val) => val,
        EvalOutcome::Defer => return Ok(EvalOutcome::Defer),
    };
    let finish = match value {
        EvaluatedArg::Value(ConstValue::Integral {
            literal,
            is_string: false,
            ..
        }) => {
            if literal.mask.bits() != 0 {
                return Err(invalid_task(
                    task.kind,
                    "finish_number must be a known 2-state constant 0, 1, or 2 (IEEE 1800-2023 20.11)",
                    site,
                ));
            }
            let signed_val = typecheck::integral_literal_as_i128(&literal, literal.signed);
            match signed_val {
                Some(0) => 0u8,
                Some(1) => 1u8,
                Some(2) => 2u8,
                Some(other) => {
                    return Err(invalid_task(
                        task.kind,
                        format!(
                            "finish_number must be 0, 1, or 2, got {other} (IEEE 1800-2023 20.11)"
                        ),
                        site,
                    ));
                }
                None => {
                    return Err(invalid_task(
                        task.kind,
                        "finish_number must be 0, 1, or 2 (IEEE 1800-2023 20.11)",
                        site,
                    ));
                }
            }
        }
        _ => {
            return Err(invalid_task(
                task.kind,
                "finish_number must be an integer constant 0, 1, or 2 (IEEE 1800-2023 20.11)",
                site,
            ));
        }
    };
    Ok(EvalOutcome::Ready((Some(finish), &task.arguments[1..])))
}

#[allow(clippy::too_many_arguments)]
fn evaluate_argument(
    task: ElaborationTaskKind,
    expr_id: ExprId,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dims: &PackedDimensions,
    literals: &HashMap<String, Expr>,
    site: Option<&crate::ir::SourceSpan>,
    strict: bool,
) -> Result<EvalOutcome<EvaluatedArg>, AnalyzerError> {
    let native = tree.declarations();
    let inner = expression_binding::ungroup(expr_id, native);
    if let ExprKind::Literal(text) = &native.expression(inner).kind
        && text.starts_with('"')
    {
        let bytes = expression_binding::string_literal_bytes(text).ok_or_else(|| {
            invalid_task(task, format!("malformed string literal `{text}`"), site)
        })?;
        return Ok(EvalOutcome::Ready(EvaluatedArg::StringLiteral(bytes)));
    }

    let bound = match expression_binding::bind_value(expr_id, native, tree, session, dims, None) {
        Ok(expr) => expr,
        Err(error) => {
            if !strict {
                return Ok(EvalOutcome::Defer);
            }
            return Err(error.with_location(site.cloned()));
        }
    };

    let semantic_ty = expression_types::type_of(tree, session, expr_id, native, dims).ok();
    let is_string = semantic_ty
        .is_some_and(|ty| matches!(session.types.data(ty), semantic_types::TyData::String))
        || expression_binding::native_string(tree, session, expr_id, native, dims)
        || expression_binding::string_value(&bound, dims);

    let float_precision = match semantic_ty {
        Some(ty) => match session.types.data(ty) {
            semantic_types::TyData::Real => Some(FloatPrecision::F64),
            semantic_types::TyData::Shortreal => Some(FloatPrecision::F32),
            _ => None,
        },
        None => expression_binding::real_value(&bound, dims).then_some(FloatPrecision::F64),
    };

    let substituted = substitute_expr_constants_with_parameter_literals(
        tree,
        session,
        bound.clone(),
        &dims.const_env,
        literals,
    );

    let parameter_types = parameter_types_from_const_env(&dims.const_env);
    let lookup_param_type = |name: &str| parameter_types.get(name).map(|ty| (ty.width, ty.signed));

    let aggregate_text = eval_aggregate_pattern_text(
        tree,
        session,
        expr_id,
        &bound,
        native,
        dims,
        literals,
        &lookup_param_type,
    )
    .or_else(|| eval_unpacked_array_param_pattern_text(tree, expr_id, native, dims));

    if let Some(precision) = float_precision {
        if let Some(value) = eval_real_const(tree, session, &substituted, &dims.const_env) {
            let value = if precision == FloatPrecision::F32 {
                (value as f32) as f64
            } else {
                value
            };
            return Ok(EvalOutcome::Ready(EvaluatedArg::Value(ConstValue::Real {
                value,
                precision,
            })));
        }
        return if !strict {
            Ok(EvalOutcome::Defer)
        } else {
            Err(non_constant_error(task, site))
        };
    }

    if let Some(literal) =
        eval_integral_const(tree, session, &substituted, dims, &lookup_param_type)
    {
        let enum_name = expression_binding::enum_domain(tree, session, expr_id, native, dims)
            .ok()
            .flatten()
            .and_then(|domain| enum_member_name(&domain, &literal));
        return Ok(EvalOutcome::Ready(EvaluatedArg::Value(
            ConstValue::Integral {
                literal,
                is_string,
                enum_name,
                pattern_text: aggregate_text,
            },
        )));
    }

    if let Some(text) = aggregate_text {
        return Ok(EvalOutcome::Ready(EvaluatedArg::Value(
            ConstValue::AggregateText(text),
        )));
    }

    if !strict {
        Ok(EvalOutcome::Defer)
    } else {
        Err(non_constant_error(task, site))
    }
}

fn eval_real_const(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    expr: &Expr,
    const_env: &ConstEnv,
) -> Option<f64> {
    if let Some(value) = tree.functions.eval_real_expression(expr, const_env) {
        return Some(value);
    }
    let constant = expr_to_const(session, expr.clone())?;
    typecheck::eval_const_real_expr(&constant, const_env)
}

fn eval_integral_const(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    expr: &Expr,
    dims: &PackedDimensions,
    lookup_param_type: &impl Fn(&str) -> Option<(usize, bool)>,
) -> Option<typecheck::IntegralLiteral> {
    if let Expr::Literal(text) = expr
        && text.starts_with('"')
    {
        let bytes = expression_binding::string_literal_bytes(text)?;
        return Some(integral_from_bytes(&bytes));
    }
    if let Some(literal) = constant_folding::eval_const_integral_expr_preserving_mask(
        tree,
        session,
        expr,
        &dims.const_env,
        lookup_param_type,
    ) {
        return Some(literal);
    }
    if let Some(constant) = expr_to_const(session, expr.clone()) {
        if let Some(literal) = typecheck::eval_const_integral_literal_with_lookup(
            &constant,
            &*dims.const_env,
            lookup_param_type,
        ) {
            return Some(literal);
        }
        if let Some(value) = eval_ast_const_expr(&tree.functions, &constant, &dims.const_env) {
            let (width, signed) = expr_type_for_constant(tree, &constant, dims);
            return typecheck::parse_integral_literal(&format_typed_parameter_literal(
                value, width, signed,
            ));
        }
    }
    None
}

fn expr_type_for_constant(
    tree: &AnalysisContext<'_>,
    constant: &ConstExpr,
    dims: &PackedDimensions,
) -> (usize, bool) {
    if let Some(ty) =
        parameters::infer_const_expr_type_with_functions(&tree.functions, constant, &dims.const_env)
    {
        return (ty.width.max(1), ty.signed);
    }
    (32, true)
}

#[allow(clippy::too_many_arguments)]
fn eval_aggregate_pattern_text(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    expr_id: ExprId,
    bound: &Expr,
    native: &celox_sv_syntax::Declarations,
    dims: &PackedDimensions,
    literals: &HashMap<String, Expr>,
    lookup_param_type: &impl Fn(&str) -> Option<(usize, bool)>,
) -> Option<String> {
    let agg_expr =
        expression_binding::format_aggregate_text(tree, session, expr_id, bound, native, dims)
            .ok()??;
    let substituted = substitute_expr_constants_with_parameter_literals(
        tree,
        session,
        agg_expr,
        &dims.const_env,
        literals,
    );
    let literal = eval_integral_const(tree, session, &substituted, dims, lookup_param_type)?;
    let bytes = string_bytes_from_integral(&literal);
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

/// Format a constant fixed-size unpacked array parameter (such as
/// `localparam int ARR[2] = '{10, 20};`) as IEEE 1800-2023 §21.2.1.6 `%p` text.
fn eval_unpacked_array_param_pattern_text(
    tree: &AnalysisContext<'_>,
    expr_id: ExprId,
    native: &celox_sv_syntax::Declarations,
    dims: &PackedDimensions,
) -> Option<String> {
    let inner = expression_binding::ungroup(expr_id, native);
    let ExprKind::Name(name) = &native.expression(inner).kind else {
        return None;
    };
    let key = instances::normalize_identifier(&name.spelling);
    let raw_literal = parameters::array_parameter_literal(&key, &dims.const_env)?;
    let packed = typecheck::parse_integral_literal(&raw_literal)?;
    let count = usize::try_from(
        *dims
            .const_env
            .get(&dimensions::parameter_elements_marker(&key))?,
    )
    .ok()?;
    let ty_marker = *dims
        .const_env
        .get(&dimensions::parameter_element_marker(&key, "type"))?;
    let elem_width = usize::try_from(ty_marker >> 2).ok()?;
    if elem_width == 0 || count == 0 {
        return Some("'{}".to_string());
    }
    let elem_signed = (ty_marker & 1) != 0;
    let elem_real = dims
        .const_env
        .get(&dimensions::parameter_element_marker(&key, "real"))
        .copied();
    let mask_one = (BigUint::from(1u8) << elem_width) - BigUint::from(1u8);
    let mut elements = Vec::with_capacity(count);
    for idx in 0..count {
        let shift = idx * elem_width;
        let val = (&packed.value >> shift) & &mask_one;
        let mask = (&packed.mask >> shift) & &mask_one;
        let text = if let Some(real_kind) = elem_real {
            let precision = if real_kind == 2 {
                FloatPrecision::F32
            } else {
                FloatPrecision::F64
            };
            let arg = DisplayFormatArg {
                value: &val,
                mask: None,
                width: elem_width,
                signed: false,
                is_string: false,
                float_precision: Some(precision),
            };
            let bytes = format_sv_display_arg(
                &arg,
                'g',
                FieldSpec {
                    alternate: true,
                    ..FieldSpec::default()
                },
            );
            String::from_utf8_lossy(&bytes).into_owned()
        } else {
            let arg = DisplayFormatArg {
                value: &val,
                mask: Some(&mask),
                width: elem_width,
                signed: elem_signed,
                is_string: false,
                float_precision: None,
            };
            let bytes = format_sv_display_arg(
                &arg,
                'd',
                FieldSpec {
                    width: Some(0),
                    ..FieldSpec::default()
                },
            );
            String::from_utf8_lossy(&bytes).into_owned()
        };
        elements.push(text);
    }
    let shape: Vec<usize> = dims
        .get(&key)
        .map(|d| {
            d.unpacked
                .iter()
                .filter_map(|r| {
                    eval_ast_const_expr(&tree.functions, &r.width, &dims.const_env)
                        .and_then(|v| usize::try_from(v).ok())
                })
                .collect()
        })
        .unwrap_or_default();
    if shape.len() > 1 && shape.iter().product::<usize>() == elements.len() {
        Some(format_nested_pattern(&elements, &shape))
    } else {
        Some(format!("'{{{}}}", elements.join(", ")))
    }
}

fn format_nested_pattern(elements: &[String], shape: &[usize]) -> String {
    match shape {
        [] => elements.first().cloned().unwrap_or_default(),
        [_] => format!("'{{{}}}", elements.join(", ")),
        [outer, rest @ ..] => {
            let stride: usize = rest.iter().product();
            let parts: Vec<String> = (0..*outer)
                .map(|i| format_nested_pattern(&elements[i * stride..(i + 1) * stride], rest))
                .collect();
            format!("'{{{}}}", parts.join(", "))
        }
    }
}

fn enum_member_name(
    domain: &enums::EnumDomain,
    literal: &typecheck::IntegralLiteral,
) -> Option<String> {
    let width = domain.width.clamp(1, 128);
    let keep = if width == 128 {
        u128::MAX
    } else {
        (1u128 << width) - 1
    };
    let val_u128 = biguint_to_u128_masked(&literal.value, width)?;
    let mask_u128 = biguint_to_u128_masked(&literal.mask, width)?;
    domain.members.iter().find_map(|member| {
        let member_bits = (member.value as u128) & keep;
        let member_mask = member.mask & keep;
        (member_bits == val_u128 && member_mask == mask_u128).then(|| member.name.clone())
    })
}

fn biguint_to_u128_masked(value: &BigUint, width: usize) -> Option<u128> {
    let digits = value.to_u64_digits();
    let low = digits.first().copied().unwrap_or(0) as u128;
    let high = digits.get(1).copied().unwrap_or(0) as u128;
    if digits.len() > 2 && digits[2..].iter().any(|&d| d != 0) && width > 128 {
        return None;
    }
    let combined = low | (high << 64);
    let keep = if width >= 128 {
        u128::MAX
    } else {
        (1u128 << width) - 1
    };
    Some(combined & keep)
}

fn integral_from_bytes(bytes: &[u8]) -> typecheck::IntegralLiteral {
    typecheck::IntegralLiteral {
        width: (bytes.len() * 8).max(8),
        signed: false,
        value: BigUint::from_bytes_be(bytes),
        mask: BigUint::default(),
    }
}

fn string_bytes_from_integral(literal: &typecheck::IntegralLiteral) -> Vec<u8> {
    let raw = literal.value.to_bytes_be();
    let byte_len = literal.width.div_ceil(8);
    let mut padded = vec![0u8; byte_len.saturating_sub(raw.len())];
    padded.extend_from_slice(&raw[raw.len().saturating_sub(byte_len)..]);
    padded.retain(|&b| b != 0);
    padded
}

fn format_message(args: &[EvaluatedArg], module_name: &str) -> Vec<ElaborationTextPart> {
    let mut parts: Vec<ElaborationTextPart> = Vec::new();
    let mut buf = String::new();
    let flush = |parts: &mut Vec<ElaborationTextPart>, buf: &mut String| {
        if !buf.is_empty() {
            parts.push(ElaborationTextPart::Literal(std::mem::take(buf)));
        }
    };

    let mut idx = 0usize;
    while idx < args.len() {
        match &args[idx] {
            EvaluatedArg::Empty => {
                buf.push(' ');
                idx += 1;
            }
            EvaluatedArg::Value(val) => {
                buf.push_str(&format_default_value(val));
                idx += 1;
            }
            EvaluatedArg::StringLiteral(raw_bytes) => {
                idx += 1;
                let cleaned: Vec<u8> = raw_bytes.iter().copied().filter(|&b| b != 0).collect();
                let template = String::from_utf8_lossy(&cleaned);
                let mut chars = template.chars().peekable();
                while let Some(ch) = chars.next() {
                    if ch != '%' {
                        buf.push(ch);
                        continue;
                    }
                    if matches!(chars.peek(), Some('%')) {
                        chars.next();
                        buf.push('%');
                        continue;
                    }
                    let field = FieldSpec::parse(&mut chars, true);
                    let Some(spec) = chars.next() else {
                        buf.push('%');
                        break;
                    };
                    match spec {
                        'm' | 'M' => {
                            flush(&mut parts, &mut buf);
                            parts.push(ElaborationTextPart::ScopeName);
                        }
                        'l' | 'L' => {
                            buf.push_str(&format!("work.{module_name}"));
                        }
                        't' | 'T' => {
                            let arg = args.get(idx);
                            idx += 1;
                            if let Some(arg) = arg {
                                buf.push_str(&format_arg_with_spec(arg, 'd', field));
                            }
                        }
                        'p' | 'P' => {
                            let arg = args.get(idx);
                            idx += 1;
                            if let Some(arg) = arg {
                                buf.push_str(&format_pattern_arg(arg));
                            }
                        }
                        'd' | 'D' | 'i' | 'I' | 'h' | 'H' | 'x' | 'X' | 'o' | 'O' | 'b' | 'B'
                        | 'c' | 'C' | 's' | 'S' | 'f' | 'F' | 'e' | 'E' | 'g' | 'G' | 'u' | 'U'
                        | 'z' | 'Z' | 'v' | 'V' => {
                            let arg = args.get(idx);
                            idx += 1;
                            if let Some(arg) = arg {
                                buf.push_str(&format_arg_with_spec(arg, spec, field));
                            }
                        }
                        other => {
                            buf.push('%');
                            buf.push(other);
                        }
                    }
                }
            }
        }
    }

    flush(&mut parts, &mut buf);
    parts
}

fn format_default_value(val: &ConstValue) -> String {
    match val {
        ConstValue::Real { value, precision } => {
            let bits = float_bits(*value, *precision);
            let width = if *precision == FloatPrecision::F32 {
                32
            } else {
                64
            };
            let arg = DisplayFormatArg {
                value: &bits,
                mask: None,
                width,
                signed: false,
                is_string: false,
                float_precision: Some(*precision),
            };
            let bytes = format_sv_display_arg(
                &arg,
                'g',
                FieldSpec {
                    alternate: true,
                    ..FieldSpec::default()
                },
            );
            String::from_utf8_lossy(&bytes).into_owned()
        }
        ConstValue::Integral {
            literal,
            is_string: true,
            ..
        } => {
            let bytes = string_bytes_from_integral(literal);
            String::from_utf8_lossy(&bytes).into_owned()
        }
        ConstValue::Integral {
            literal,
            is_string: false,
            ..
        } => {
            let arg = DisplayFormatArg {
                value: &literal.value,
                mask: Some(&literal.mask),
                width: literal.width,
                signed: literal.signed,
                is_string: false,
                float_precision: None,
            };
            let bytes = format_sv_display_arg(&arg, 'd', FieldSpec::default());
            String::from_utf8_lossy(&bytes).into_owned()
        }
        ConstValue::AggregateText(text) => text.clone(),
    }
}

fn format_pattern_arg(arg: &EvaluatedArg) -> String {
    match arg {
        EvaluatedArg::Empty => "0".to_string(),
        EvaluatedArg::StringLiteral(bytes) => {
            let cleaned: Vec<u8> = bytes.iter().copied().filter(|&b| b != 0).collect();
            format!("\"{}\"", String::from_utf8_lossy(&cleaned))
        }
        EvaluatedArg::Value(ConstValue::AggregateText(text)) => text.clone(),
        EvaluatedArg::Value(ConstValue::Integral {
            pattern_text: Some(text),
            ..
        }) => text.clone(),
        EvaluatedArg::Value(ConstValue::Integral {
            enum_name: Some(name),
            ..
        }) => name.clone(),
        EvaluatedArg::Value(ConstValue::Integral {
            literal,
            is_string: true,
            ..
        }) => {
            let bytes = string_bytes_from_integral(literal);
            format!("\"{}\"", String::from_utf8_lossy(&bytes))
        }
        EvaluatedArg::Value(ConstValue::Integral {
            literal,
            is_string: false,
            ..
        }) => {
            let fmt_arg = DisplayFormatArg {
                value: &literal.value,
                mask: Some(&literal.mask),
                width: literal.width,
                signed: literal.signed,
                is_string: false,
                float_precision: None,
            };
            let bytes = format_sv_display_arg(
                &fmt_arg,
                'd',
                FieldSpec {
                    width: Some(0),
                    ..FieldSpec::default()
                },
            );
            String::from_utf8_lossy(&bytes).into_owned()
        }
        EvaluatedArg::Value(ConstValue::Real { value, precision }) => {
            format_default_value(&ConstValue::Real {
                value: *value,
                precision: *precision,
            })
        }
    }
}

fn format_arg_with_spec(arg: &EvaluatedArg, spec: char, field: FieldSpec) -> String {
    let lower = spec.to_ascii_lowercase();
    match arg {
        EvaluatedArg::Empty => String::new(),
        EvaluatedArg::StringLiteral(raw_bytes) => {
            if lower == 's' {
                let bytes: Vec<u8> = raw_bytes.iter().copied().filter(|&b| b != 0).collect();
                let padded = pad_veryl_field(bytes, 's', field);
                return String::from_utf8_lossy(&padded).into_owned();
            }
            let value = BigUint::from_bytes_be(raw_bytes);
            let width = (raw_bytes.len() * 8).max(8);
            let fmt_arg = DisplayFormatArg {
                value: &value,
                mask: None,
                width,
                signed: false,
                is_string: false,
                float_precision: None,
            };
            let bytes = format_sv_display_arg(&fmt_arg, spec, field);
            String::from_utf8_lossy(&bytes).into_owned()
        }
        EvaluatedArg::Value(ConstValue::Integral {
            literal, is_string, ..
        }) => {
            if *is_string && lower == 's' {
                let bytes = string_bytes_from_integral(literal);
                let padded = pad_veryl_field(bytes, 's', field);
                return String::from_utf8_lossy(&padded).into_owned();
            }
            let fmt_arg = DisplayFormatArg {
                value: &literal.value,
                mask: Some(&literal.mask),
                width: literal.width,
                signed: literal.signed,
                is_string: *is_string,
                float_precision: None,
            };
            let bytes = format_sv_display_arg(&fmt_arg, spec, field);
            String::from_utf8_lossy(&bytes).into_owned()
        }
        EvaluatedArg::Value(ConstValue::Real { value, precision }) => {
            let bits = float_bits(*value, *precision);
            let width = if *precision == FloatPrecision::F32 {
                32
            } else {
                64
            };
            let fmt_arg = DisplayFormatArg {
                value: &bits,
                mask: None,
                width,
                signed: false,
                is_string: false,
                float_precision: Some(*precision),
            };
            let bytes = format_sv_display_arg(&fmt_arg, spec, field);
            String::from_utf8_lossy(&bytes).into_owned()
        }
        EvaluatedArg::Value(ConstValue::AggregateText(text)) => {
            if lower == 's' {
                let padded = pad_veryl_field(text.as_bytes().to_vec(), 's', field);
                String::from_utf8_lossy(&padded).into_owned()
            } else {
                text.clone()
            }
        }
    }
}

fn float_bits(value: f64, precision: FloatPrecision) -> BigUint {
    match precision {
        FloatPrecision::F32 => BigUint::from((value as f32).to_bits()),
        FloatPrecision::F64 => BigUint::from(value.to_bits()),
    }
}

fn invalid_task(
    task: ElaborationTaskKind,
    detail: impl Into<String>,
    site: Option<&crate::ir::SourceSpan>,
) -> AnalyzerError {
    AnalyzerError::InvalidElaborationTask {
        task: task.as_str(),
        detail: detail.into(),
    }
    .with_location(site.cloned())
}

fn non_constant_error(
    task: ElaborationTaskKind,
    site: Option<&crate::ir::SourceSpan>,
) -> AnalyzerError {
    invalid_task(
        task,
        "arguments must be constant expressions (IEEE 1800-2023 20.11)",
        site,
    )
}
