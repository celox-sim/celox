//! Calls of methods, system functions and subroutines: the operands they
//! enter and the calls that finish them.
use super::*;

/// Enter a call of a class method with actuals `args`.
pub(super) fn enter_method_call(
    id: ExprId,
    args: &[celox_sv_syntax::Argument],
    permits: &mut chandles::Permits,
    native: &Declarations,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dimensions: &PackedDimensions,
) -> Converted<Operands> {
    let (name, formals, receiver) =
        objects::call_method(tree, session, id, native, dimensions)?.expect("checked by the guard");
    let selection = name
        .ends_with("::randomize")
        .then(|| objects::random_selection(tree, session, dimensions, &name, args, native, false))
        .transpose()?;
    if name.ends_with("::srandom") && (args.len() != 1 || args[0].name.is_some()) {
        return Err(unsupported(format!("arguments of method `{name}`")));
    }
    let (actuals, order) = match selection {
        Some(_) => (Vec::new(), Vec::new()),
        None => formal_arguments(
            name.strip_suffix("$virtual").unwrap_or(&name),
            args,
            &formals,
        )?,
    };
    let shapes = dimensions.subroutine_param_shapes.get(&name);
    if let objects::Receiver::Handle(handle) = receiver
        && let Some(params) = shapes
        && (params.iter().any(|param| param.dpi != DpiFormal::default())
            || (dimensions.type_query
                && virtual_interfaces::native_type(tree, session, handle, native, dimensions)
                    .is_some()))
    {
        // A virtual interface dispatches an import with its handle
        // first. The other actuals need DPI array and output binding,
        // and a context wrapper receives this call's source location.
        // A type query checks the dispatcher's entire signature, even
        // for a scalar input without special DPI argument handling.
        let actuals: Vec<_> = std::iter::once(Some(handle)).chain(actuals).collect();
        expressions::check_query_omissions(&name, &actuals, dimensions)?;
        let mut order = method_order(order, 1);
        // The caller's location follows the authored arguments, even
        // when named arguments are evaluated out of formal order.
        if !order.is_empty() {
            order.extend(order.len()..params.len());
        }
        return enter_subroutine_call(
            id, name, actuals, order, 1, permits, native, tree, session, dimensions,
        );
    }
    let mut children = Vec::new();
    if let objects::Receiver::Handle(handle) = receiver {
        children.push((handle, None));
    }
    // The shapes of the formals, after `this` of a method
    // that is not static, receive assignment patterns.
    let first = usize::from(receiver != objects::Receiver::Static);
    for (position, value) in actuals.iter().enumerate() {
        let Some(value) = *value else { continue };
        references::check_actual(
            &name,
            first + position,
            value,
            native,
            tree,
            session,
            dimensions,
        )?;
        check_argument(
            &name,
            first + position,
            position + 1,
            value,
            native,
            tree,
            dimensions,
            session,
        )?;
        check_written_container(&name, first + position, value, tree, session, dimensions)?;
        let shape = shapes.and_then(|shapes| shapes.get(first + position));
        // The formal of an output or inout argument is copied out to the
        // actual; a method whose directions are not known copies none out.
        let direction = dimensions
            .subroutine_directions
            .get(&name)
            .and_then(|directions| directions.get(first + position))
            .copied();
        if let Some(shape) = shape.filter(|_| direction.is_some_and(ParamDirection::is_written)) {
            virtual_interfaces::check_output(tree, session, value, native, dimensions)?;
            check_copy_out(&name, shape, value, native, tree, session, dimensions)?;
        }
        let shape = shape
            .filter(|shape| {
                (shape.chandle && !shape.unpacked.is_empty())
                    || unpacked_structs::holds_struct(shape, tree, session, dimensions)
            })
            .or_else(|| copied_in_target(dimensions, &name, first + position))
            .cloned()
            .map(Arc::new)
            .map(|shape| Destination::argument(shape, ungroup(value, native), direction));
        children.push((value, shape));
    }
    Ok((
        Finish::MethodCall(Box::new(MethodCall {
            name,
            given: actuals.iter().map(Option::is_some).collect(),
            order,
            formals: formals.len(),
            receiver,
            selection,
        })),
        children,
    ))
}

/// Enter a call of a string method that is a value.
pub(super) fn enter_string_method(
    expression: &ExprId,
    args: &[celox_sv_syntax::Argument],
    native: &Declarations,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dimensions: &PackedDimensions,
) -> Converted<Operands> {
    let (op, base) = strings::method(tree, session, *expression, native, dimensions)
        .expect("checked by the guard");
    if op.updates_receiver() {
        return Err(unsupported(format!("string method `{op}` used as a value")));
    }
    let values = strings::method_arguments(&op, args, native, tree, session, dimensions)?;
    Ok((
        Finish::StringCall(op),
        std::iter::once(base)
            .chain(values)
            .map(|id| (id, None))
            .collect(),
    ))
}

/// Enter a call of `expression` with actuals `args` that is none of a class
/// or string method: `None` when its value or its jobs are pushed.
pub(super) fn enter_call(
    id: ExprId,
    expression: &ExprId,
    args: &[celox_sv_syntax::Argument],
    scope: &Option<Arc<PackedDimensions>>,
    permits: &mut chandles::Permits,
    jobs: &mut Vec<Job>,
    values: &mut Vec<Expr>,
    native: &Declarations,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dimensions: &PackedDimensions,
) -> Converted<Option<Operands>> {
    if matches!(
        call_name(tree, *expression, native).as_deref(),
        Some("randomize" | "std::randomize")
    ) {
        if args
            .iter()
            .any(|arg| arg.name.is_some() || arg.value.is_none())
        {
            return Err(unsupported(
                "scope randomize requires positional variable identifiers",
            ));
        }
        let actuals = args.iter().filter_map(|arg| arg.value).collect::<Vec<_>>();
        let mut domains = Vec::with_capacity(actuals.len());
        for &actual in &actuals {
            let ExprKind::Name(name) = &native.expression(actual).kind else {
                return Err(unsupported(
                    "scope randomize requires whole packed variable identifiers",
                ));
            };
            let name = instances::normalize_identifier(&name.spelling);
            let shape = dimensions
                .get(&name)
                .ok_or_else(|| unsupported("scope randomize variable"))?;
            if !shape.unpacked.is_empty()
                || !shape.randomizable
                || shape.enumeration_in(&session.types).unresolved()
                || shape.real
                || shape.string
                || objects::shape_class(shape, tree, session, dimensions).is_some()
            {
                return Err(unsupported(
                    "scope randomize requires a packed variable with a supported enum domain",
                ));
            }
            domains.push(shape.enumeration_in(&session.types).domain);
            if !expressions::query_actual_is_writable(&Expr::Ident(name), dimensions) {
                return Err(unsupported("scope randomize argument is not writable"));
            }
        }
        jobs.push(Job::Finish(
            Finish::ScopeRandomize(domains),
            actuals.len(),
            scope.clone(),
        ));
        jobs.extend(
            actuals
                .into_iter()
                .rev()
                .map(|id| Job::Enter(id, None, scope.clone())),
        );
        return Ok(None);
    }
    let Some(name) = bound_callable_name(tree, session, *expression, native, dimensions)? else {
        // `h.m()` of a class that declares no `m` (8.5).
        objects::check_member_declared(tree, session, *expression, native, dimensions)?;
        // A dotted name that calls nothing of the scope is a hierarchical
        // name of a subroutine of another instance (IEEE 1800-2023 23.8),
        // which the caller resolves.
        if let Some(components) =
            hierarchical_callee(tree, session, *expression, native, dimensions)
        {
            return Err(interface_binding::unresolved_call(tree, components));
        }
        return Err(unsupported("method or randomize call"));
    };
    let cast = match name.as_str() {
        "$cast" => objects::cast(tree, session, args, native, dimensions)?,
        _ => None,
    };
    Ok(Some(if let Some(cast) = cast {
        let objects::Cast::Call {
            name,
            destination,
            source,
        } = cast
        else {
            values.push(Expr::Literal("0".into()));
            return Ok(None);
        };
        (
            Finish::Call {
                id,
                name,
                args: vec![Some(destination), Some(source)],
                order: Vec::new(),
                system: None,
            },
            vec![(destination, None), (source, None)],
        )
    } else if name == "$sformatf" {
        let actuals = format_arguments(&name, args)?;
        (
            Finish::Format {
                ticks_per_unit: timescales::time_divisor(id, tree)?,
                ids: actuals.clone(),
            },
            actuals.into_iter().map(|id| (id, None)).collect(),
        )
    } else if is_system_callee(*expression, native) {
        return enter_system_call(
            id, name, args, scope, permits, jobs, values, native, tree, session, dimensions,
        );
    } else {
        let (actuals, order) = arguments(&name, args, dimensions)?;
        enter_subroutine_call(
            id, name, actuals, order, 0, permits, native, tree, session, dimensions,
        )?
    }))
}

/// Enter a call of system function `name`: `None` when its value or its
/// jobs are pushed.
fn enter_system_call(
    id: ExprId,
    name: String,
    args: &[celox_sv_syntax::Argument],
    scope: &Option<Arc<PackedDimensions>>,
    permits: &mut chandles::Permits,
    jobs: &mut Vec<Job>,
    values: &mut Vec<Expr>,
    native: &Declarations,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dimensions: &PackedDimensions,
) -> Converted<Option<Operands>> {
    let presence = args
        .iter()
        .map(|arg| {
            if arg.value.is_some() {
                system_functions::Arg::Given
            } else {
                system_functions::Arg::Omitted
            }
        })
        .collect::<Vec<_>>();
    let function = system_functions::check_sampled_function_call(
        &name,
        (!args.iter().any(|arg| arg.name.is_some())).then_some(presence.as_slice()),
        dimensions.sampling_global_clock,
    )?;
    if function == SystemFunction::Typename {
        let argument = args[0]
            .value
            .ok_or_else(|| unsupported(format!("operand of `{name}`")))?;
        values.push(type_names::query_value(
            argument,
            tree,
            session,
            scope.as_deref().unwrap_or(dimensions),
        )?);
        return Ok(None);
    }
    if function == SystemFunction::Bits
        && let Some(argument) = args.first().and_then(|a| a.value)
    {
        let argument = ungroup(argument, native);
        let ordinary = matches!(
            native.expression(argument).kind,
            ExprKind::Unary { .. }
                | ExprKind::Binary { .. }
                | ExprKind::Conditional { .. }
                | ExprKind::Concatenation(_)
                | ExprKind::Replication { .. }
                | ExprKind::Cast { .. }
                | ExprKind::Call { .. }
        );
        if ordinary
            || matches!(
                native.expression(argument).kind,
                ExprKind::Pattern {
                    target: Some(_),
                    ..
                }
            ) && unpacked_structs::value_struct(argument, native, tree, session, dimensions)
                .is_some()
        {
            let context = match &scope {
                Some(scope) => scope.clone(),
                None => Arc::new(dimensions::query_context_for_operand(
                    argument, tree, session, dimensions,
                )?),
            };
            if scope.is_none() {
                dimensions::validate_data_operand(argument, function, tree, session, &context)?;
            }
            jobs.push(Job::Finish(
                Finish::Bits(argument),
                1,
                Some(context.clone()),
            ));
            jobs.push(Job::Enter(argument, None, Some(context)));
            return Ok(None);
        }
    }
    if matches!(
        function,
        SystemFunction::Bits
            | SystemFunction::Size
            | SystemFunction::Dimensions
            | SystemFunction::UnpackedDimensions
            | SystemFunction::ArrayQuery(_)
    ) {
        values.push(
            dimensions::query_value(id, tree, session, dimensions)?
                .ok_or_else(|| unsupported(format!("operand of `{name}`")))?,
        );
        return Ok(None);
    }
    if function == SystemFunction::Isunbounded {
        let value = parameters::isunbounded_operand(
            tree,
            args.first().and_then(|arg| arg.value),
            native,
            &dimensions.const_env,
        )?
        .ok_or_else(|| AnalyzerError::InvalidSystemTfCall {
            name,
            detail: "argument must name a value parameter".into(),
        })?;
        values.push(Expr::Literal(format!("1'b{}", usize::from(value))));
        return Ok(None);
    }
    if function.is_coverage() {
        // A constant function calls constant
        // system functions only (13.4.3), and a
        // coverage function is none (11.2.1).
        if dimensions.constant_function_bodies {
            return Err(AnalyzerError::InvalidSystemTfCall {
                name,
                detail: "a coverage function is not a constant system function".into(),
            });
        }
        // Celox collects no code coverage, so the
        // Clause 40 functions fold to their
        // no-coverage results (40.3.2): `SV_COV_NOCOV
        // (0), `SV_COV_ERROR (-1) for bad arguments,
        // and `SV_COV_OK (1) for operations with
        // nothing to do. $get_coverage is the coverage
        // of the covergroups of the design (19.9),
        // bound below. The scope and name arguments
        // name a hierarchy or a database, not a
        // value, so they are not bound; the
        // selectors before them are constant
        // expressions.
        let mut selectors = [None::<i128>; 3];
        let count = match function {
            SystemFunction::CoverageControl => 3,
            SystemFunction::CoverageGetMax | SystemFunction::CoverageGet => 2,
            SystemFunction::CoverageMerge | SystemFunction::CoverageSave => 1,
            _ => 0,
        };
        for (position, selector) in selectors.iter_mut().enumerate().take(count) {
            let Some(id) = args.get(position).and_then(|arg| arg.value) else {
                continue;
            };
            let value = match crate::ast::constant_binding::bind_in(
                id, native, tree, session, dimensions,
            ) {
                Ok(value) => value,
                Err(error) if error.is_unsupported() => None,
                Err(error) => return Err(error),
            };
            *selector = value.and_then(|value| {
                eval_ast_const_expr(&tree.functions, &value, &dimensions.const_env)
            });
        }
        let constant = |position: usize| selectors[position];
        let valid_type = |v: i128| (20..=23).contains(&v);
        let valid_scope = |v: i128| v == 10 || v == 11;
        let result: Option<i128> = match function {
            SystemFunction::CoverageControl => {
                match (constant(0), constant(1), constant(2)) {
                    (Some(control), Some(ty), Some(scope))
                        if valid_type(ty) && valid_scope(scope) =>
                    {
                        Some(match control {
                            // START and CHECK find no
                            // coverage; STOP and RESET
                            // have nothing to do.
                            0 | 3 => 0,
                            1 | 2 => 1,
                            _ => -1,
                        })
                    }
                    (Some(_), Some(_), Some(_)) => Some(-1),
                    _ => None,
                }
            }
            SystemFunction::CoverageGetMax | SystemFunction::CoverageGet => {
                match (constant(0), constant(1)) {
                    (Some(ty), Some(scope)) if valid_type(ty) && valid_scope(scope) => Some(0),
                    (Some(_), Some(_)) => Some(-1),
                    _ => None,
                }
            }
            SystemFunction::CoverageMerge => {
                // No database was ever saved.
                constant(0).map(|_| -1)
            }
            // Without coverage nothing is saved
            // (40.3.2.5).
            SystemFunction::CoverageSave => match constant(0) {
                Some(ty) if valid_type(ty) => Some(0),
                Some(_) => Some(-1),
                None => None,
            },
            _ => None,
        };
        // The scope and database name arguments are
        // not evaluated, so one that could do more
        // than name something is not dropped.
        if let Some(id) = args
            .iter()
            .skip(count)
            .filter_map(|arg| arg.value)
            .find(|id| {
                !matches!(
                    native.expression(ungroup(*id, native)).kind,
                    ExprKind::Literal(_) | ExprKind::Name(_) | ExprKind::Member { .. }
                )
            })
        {
            return Err(unsupported(format!(
                "argument `{}` of `{name}`, which is not a literal or a name",
                native.token_text(native.expression(id).tokens).trim()
            )));
        }
        if function == SystemFunction::GetCoverage {
            // The coverage of every covergroup type of the
            // design (19.9), which the heap computes: 100
            // without any (19.11).
            values.push(crate::ast::covergroups::overall());
            return Ok(None);
        }
        let Some(result) = result else {
            return Err(AnalyzerError::InvalidSystemTfCall {
                name,
                detail: "coverage selector arguments must be constant".into(),
            });
        };
        values.push(Expr::Literal(match result {
            -1 => "32'shffffffff".into(),
            0 => "32'sh0".into(),
            _ => "32'sh1".into(),
        }));
        return Ok(None);
    }
    if args.iter().filter_map(|arg| arg.value).any(|id| {
        matches!(
            native.expression(ungroup(id, native)).kind,
            ExprKind::Type(_)
        )
    }) {
        return Err(unsupported(format!("operand of `{name}`")));
    }
    if function.is_effectful() && args.iter().filter_map(|arg| arg.value).any(|id| {
    matches!(&native.expression(ungroup(id, native)).kind, ExprKind::Literal(text)
        if typecheck::integral_literal_type_metadata(text).is_none() && packed_string_literal(text).is_none())
}) {
    return Err(unsupported(format!("integral argument of `{name}`")));
}
    let actuals = args.iter().map(|arg| arg.value).collect::<Vec<_>>();
    // Bind the clock's signal as a normal expression. Keep the event node
    // for finish_system_call to recover the edge.
    let mut operands = actuals.clone();
    if matches!(
        function,
        SystemFunction::Rose
            | SystemFunction::Fell
            | SystemFunction::Stable
            | SystemFunction::Changed
    ) && let Some(Some(event)) = actuals.get(1)
    {
        let clock = match &native.expression(*event).kind {
            ExprKind::Unary {
                operator,
                expression,
                postfix: false,
            } if matches!(operator.as_str(), "posedge" | "negedge") => *expression,
            _ => {
                return Err(AnalyzerError::InvalidSystemTfCall {
                    name,
                    detail: "second argument must be a clocking event (IEEE 1800-2023 16.9.3)"
                        .into(),
                });
            }
        };
        operands[1] = Some(clock);
    }
    for (position, id) in operands.iter().enumerate() {
        let Some(id) = id else { continue };
        if function == SystemFunction::QFull {
            check_queue_argument(
                celox_design::StochasticQueueOp::Full,
                position,
                *id,
                tree,
                session,
                dimensions,
            )?;
            continue;
        }
        // Type and array queries have already consumed their operands. The
        // sampled-value functions can inspect an entire value (16.9.3).
        if position == 0
            && matches!(
                function,
                SystemFunction::Sampled
                    | SystemFunction::Past
                    | SystemFunction::Stable
                    | SystemFunction::Changed
            )
        {
            if session.types.has_chandle() {
                permits.grant_array(*id, native);
            }
        } else if position != 0 || function != SystemFunction::Fread {
            chandles::check_scalar(*id, native, tree, session, dimensions)?;
            virtual_interfaces::check_operator(tree, session, *id, native, dimensions, &name)?;
        }
        if function.writes_argument(position) {
            // Such as `$fread` into a memory.
            chandles::check_memory(*id, tree, dimensions, session)?;
            // A whole container is not a tagged union. The scan checks its
            // element type when binding the destination, without asking a
            // run-time-sized row for a packed shape.
            if matches!(function, SystemFunction::Sscanf | SystemFunction::Fscanf)
                && position >= 2
                && containers::native_type(*id, native, tree, session, dimensions)?.is_some()
            {
                continue;
            }
            check_tagged_copyout(*id, None, tree, session, dimensions)?;
        }
    }
    Ok(Some((
        Finish::Call {
            name,
            args: actuals,
            order: Vec::new(),
            id,
            system: Some(function),
        },
        operands
            .into_iter()
            .flatten()
            .map(|id| (id, None))
            .collect(),
    )))
}

/// Enter a call of subroutine `name`.
fn enter_subroutine_call(
    id: ExprId,
    name: String,
    actuals: Vec<Option<ExprId>>,
    order: Vec<usize>,
    first: usize,
    permits: &mut chandles::Permits,
    native: &Declarations,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dimensions: &PackedDimensions,
) -> Converted<Operands> {
    // A modport restricts method selection. Pass the receiver as is,
    // without assigning it to an unrestricted virtual interface (25.9).
    let mut sequences = Vec::new();
    for (position, id) in actuals.iter().enumerate().skip(first) {
        if let Some(id) = id {
            if dimensions.type_query {
                dimensions::validate_query_actual(*id, tree, session, dimensions)?;
            }
            if dimensions
                .subroutine_directions
                .get(&name)
                .and_then(|directions| directions.get(position))
                .is_some_and(|direction| direction.is_written())
            {
                virtual_interfaces::check_output(tree, session, *id, native, dimensions)?;
            }
            if let Some(shape) = dimensions
                .subroutine_param_shapes
                .get(&name)
                .and_then(|shapes| shapes.get(position))
            {
                if let Some(open) = shape.dpi.open {
                    // An open-array actual is an aggregate. Let the DPI
                    // shape check diagnose incompatible chandle arrays
                    // after binding, before any scalar use of the value.
                    if open.rank > 0 && session.types.has_chandle() {
                        permits.grant_array(*id, native);
                    }
                    // A generated adapter forwards the element itself.
                    permits.grant_if(shape.chandle, *id);
                    continue;
                }
                // Keep the heap storage of a sequence variable or a
                // writable property/row through a sized DPI adapter.
                // An input pattern still needs the formal's context (10.9).
                if shape.dpi.sized
                    && (!copied_in(dimensions, &name, position)
                        || call_name(tree, *id, native).is_some())
                    && let Some(from) =
                        containers::held_array(*id, native, tree, session, dimensions)
                {
                    let mismatch = || {
                        unsupported(format!(
                            "DPI-C sized array shape mismatch for argument {} of `{name}`",
                            position + 1 - first
                        ))
                    };
                    let to = shape
                        .type_id(&mut session.types, &tree.functions, &dimensions.const_env)
                        .ok_or_else(mismatch)?;
                    session
                        .types
                        .assignable_array(from, to)
                        .map_err(|_| mismatch())?;
                    sequences.push(position);
                    continue;
                }
                // A fixed array of records in a structure member can be
                // stored as bits even when the generated wrapper's formal
                // uses a container. Keep its writable SV location and the
                // array shape. Patterns still take the formal's context.
                if shape.dpi.sized
                    && let Some(storage) = shape.container().filter(|ty| ty.fixed.is_some())
                    && matches!(
                        native.expression(ungroup(*id, native)).kind,
                        ExprKind::Name(_) | ExprKind::Member { .. } | ExprKind::Select { .. }
                    )
                    && containers::native_type(*id, native, tree, session, dimensions)?.is_none()
                {
                    containers::check_fixed_compatible(
                        *id,
                        tree,
                        session,
                        dimensions,
                        storage,
                        "DPI-C sized array argument",
                    )?;
                    sequences.push(position);
                }
            }
            references::check_actual(&name, position, *id, native, tree, session, dimensions)?;
            check_argument(
                &name,
                position,
                position + 1 - first,
                *id,
                native,
                tree,
                dimensions,
                session,
            )?;
            if !sequences.contains(&position) {
                check_written_container(&name, position, *id, tree, session, dimensions)?;
            }
        }
        if let Some(id) = id
            && let Some(shape) = dimensions
                .subroutine_param_shapes
                .get(&name)
                .and_then(|shapes| shapes.get(position))
        {
            if dimensions
                .subroutine_directions
                .get(&name)
                .and_then(|directions| directions.get(position))
                .is_some_and(|direction| {
                    matches!(direction, ParamDirection::Output | ParamDirection::Inout)
                })
            {
                check_tagged_copyout(*id, Some(shape), tree, session, dimensions)?;
                // Only value-result formals copy out. Reference actuals
                // already passed the type-equivalence check above.
                check_copy_out(&name, shape, *id, native, tree, session, dimensions)?;
            }
        }
    }
    let children = actuals
        .iter()
        .enumerate()
        .filter_map(|(position, id)| {
            id.map(|id| {
                if position < first {
                    return (id, None);
                }
                let direction = dimensions
                    .subroutine_directions
                    .get(&name)
                    .and_then(|directions| directions.get(position))
                    .copied();
                (
                    id,
                    dimensions
                        .subroutine_param_shapes
                        .get(&name)
                        .and_then(|shapes| shapes.get(position))
                        .filter(|shape| shape.dpi.open.is_none() && !sequences.contains(&position))
                        .filter(|shape| {
                            !containers::holds_container(shape, tree, session, dimensions)
                                || copied_in(dimensions, &name, position)
                        })
                        .cloned()
                        .map(Arc::new)
                        // An output actual is not a value
                        // assigned to the formal.
                        .map(|shape| Destination::argument(shape, ungroup(id, native), direction)),
                )
            })
        })
        .collect();
    Ok((
        Finish::Call {
            id,
            name,
            args: actuals,
            order,
            system: None,
        },
        children,
    ))
}

/// Evaluate the receiver before the actuals. Preserve an explicit
/// order only for reordered arguments so a positional call can also
/// serve as a runtime select index.
fn method_order(order: Vec<usize>, handles: usize) -> Vec<usize> {
    if order.iter().enumerate().all(|(at, index)| at == *index) {
        Vec::new()
    } else {
        (0..handles)
            .chain(order.into_iter().map(|index| index + handles))
            .collect()
    }
}

/// The call of a class method, of its bound receiver and actuals.
pub(super) fn finish_method_call(call: Box<MethodCall>, operands: Vec<Expr>) -> Converted<Expr> {
    let MethodCall {
        name,
        given,
        order,
        formals,
        receiver,
        selection,
    } = *call;
    let mut args: Vec<Option<Expr>> = Vec::with_capacity(formals + 1);
    let mut operands = operands.into_iter();
    if receiver != objects::Receiver::Static {
        args.push(Some(match receiver {
            objects::Receiver::This => objects::this(),
            _ => operands.next().ok_or_else(disagreement)?,
        }));
    }
    let handles = args.len();
    for given in given {
        args.push(if given {
            Some(operands.next().ok_or_else(disagreement)?)
        } else {
            None
        });
    }
    args.extend(selection.map(Some));
    // Omitted arguments take their defaults (13.5.3).
    args.resize(formals + handles, None);
    let arg_order = method_order(order, handles);
    Ok(Expr::Call {
        callee: Callee::Subroutine(name),
        args,
        arg_order,
    })
}

/// Preserve the storage location of a text output, including a selected row
/// index. Reading the variable here would apply read conversions to its value.
fn text_output_variable(place: LValue) -> Option<Expr> {
    match place {
        LValue::Ident(name) => Some(Expr::Ident(name)),
        LValue::Select {
            name,
            msb,
            lsb,
            signed,
            ..
        } => Some(Expr::Select {
            expr: Box::new(Expr::Ident(name)),
            msb,
            lsb,
            signed,
        }),
        LValue::Object { .. } => None,
    }
}

/// The call of system function `function`, named `name`, of its bound
/// actuals, whose native expressions are `args`.
pub(super) fn finish_system_call(
    call: ExprId,
    function: SystemFunction,
    name: String,
    args: Vec<Option<ExprId>>,
    operands: Vec<Expr>,
    native: &Declarations,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dimensions: &PackedDimensions,
) -> Converted<Expr> {
    if function == SystemFunction::GetInitialRandomSeed {
        return Ok(Expr::Literal(format_typed_parameter_literal(
            i128::from(system_functions::INITIAL_RANDOM_SEED),
            32,
            false,
        )));
    }
    let mut operands = operands;
    // Bind selected string outputs as targets: the read path
    // wraps handles and folds invalid indices to empty strings.
    if matches!(
        function,
        SystemFunction::Fgets
            | SystemFunction::Ferror
            | SystemFunction::Sscanf
            | SystemFunction::Fscanf
    ) {
        for (position, (id, operand)) in args.iter().zip(&mut operands).enumerate() {
            let Some(destination) = *id else { continue };
            if !function.writes_argument(position)
                || !strings::fixed_array_element(tree, session, destination, native, dimensions)
            {
                continue;
            }
            let place =
                lvalues::variable_lvalue(destination, native, tree, session, dimensions, false)?;
            *operand = text_output_variable(place).ok_or_else(|| {
                unsupported("string output to a class property or container element")
            })?;
        }
    }
    Ok(if function == SystemFunction::Fread {
        let mut operands = operands.into_iter();
        let mut values = Vec::new();
        for (position, id) in args.into_iter().enumerate() {
            let value = if id.is_some() {
                Some(operands.next().ok_or_else(disagreement)?)
            } else {
                None
            };
            if position < 2 && value.is_none() {
                return Err(unsupported("omitted $fread destination or descriptor"));
            }
            if let Some(value) = &value {
                if position == 0 {
                    if !expressions::query_actual_is_writable(value, dimensions) {
                        return Err(unsupported("writable $fread destination"));
                    }
                } else if expr_static_width(tree, value, dimensions).is_none() {
                    return Err(unsupported("integral $fread argument"));
                }
            }
            values.push(value);
        }
        Expr::Call {
            callee: Callee::System(function),
            args: values,
            arg_order: Vec::new(),
        }
    } else if matches!(
        function,
        SystemFunction::Urandom
            | SystemFunction::Random
            | SystemFunction::DistUniform
            | SystemFunction::DistNormal
            | SystemFunction::DistExponential
            | SystemFunction::DistPoisson
            | SystemFunction::DistChiSquare
            | SystemFunction::DistT
            | SystemFunction::DistErlang
            | SystemFunction::TestPlusargs
            | SystemFunction::QFull
            | SystemFunction::ValuePlusargs
            | SystemFunction::System
            | SystemFunction::Fopen
            | SystemFunction::Fgets
            | SystemFunction::Ferror
            | SystemFunction::Ftell
            | SystemFunction::Fseek
            | SystemFunction::Rewind
            | SystemFunction::Fgetc
            | SystemFunction::Ungetc
            | SystemFunction::Feof
            | SystemFunction::Sscanf
            | SystemFunction::Fscanf
            | SystemFunction::UrandomRange
            | SystemFunction::ScopeRandomize
    ) {
        for (position, arg) in operands.iter_mut().enumerate() {
            if position == 0
                && function == SystemFunction::Sscanf
                && let Some(id) = args.first().copied().flatten()
                && let Some(stream) =
                    streams::byte_array_stream(id, arg, tree, session, native, dimensions)?
            {
                *arg = streams::scan_bytes(stream);
                continue;
            }
            if matches!(function, SystemFunction::Sscanf | SystemFunction::Fscanf)
                && position >= 2
                && let Some(id) = args.get(position).copied().flatten()
                && let Some(sequence) =
                    containers::native_type(id, native, tree, session, dimensions)?
            {
                if !matches!(
                    sequence.layout.kind,
                    system_functions::ContainerKind::Dynamic
                        | system_functions::ContainerKind::Queue { .. }
                ) || sequence.element.keyword.get() != Some("byte")
                    || sequence.layout.width != 8
                {
                    return Err(unsupported(
                        "scan output requires a one-dimensional byte sequence",
                    ));
                }
                let target = if let Some((property, receiver)) =
                    objects::property(tree, session, id, native, dimensions)?
                {
                    property_place(property, receiver, native, tree, session, dimensions)?.load()
                } else if std::ptr::eq(native, tree.declarations())
                    && let Some((outer, receiver, index)) =
                        containers::element_slot(id, tree, session, dimensions)?
                {
                    // A row held by another container is a handle in that container.
                    // Capture its receiver and index for copy-out after the scan.
                    containers::check_written_storage(id, tree, session, dimensions)?;
                    containers::call(
                        ContainerOp::Get,
                        outer.layout.clone(),
                        vec![receiver, index],
                    )
                } else {
                    containers::check_written_storage(id, tree, session, dimensions)?;
                    let place =
                        lvalues::variable_lvalue(id, native, tree, session, dimensions, false)?;
                    let target = text_output_variable(place).ok_or_else(|| {
                        unsupported("scan output requires a byte sequence variable")
                    })?;
                    if !expressions::query_actual_is_writable(&target, dimensions) {
                        return Err(unsupported("scan output must be a writable byte sequence"));
                    }
                    target
                };
                let kind = system_functions::ScanByteArray::Sequence {
                    size: sequence.fixed_size(),
                    layout: sequence.layout.clone(),
                };
                *arg = classes::object_call(ObjectOp::ScanByteArray(kind), vec![target]);
                continue;
            }
            if matches!(function, SystemFunction::Sscanf | SystemFunction::Fscanf)
                && position >= 2
                && let Some(id) = args.get(position).copied().flatten()
                && let Ok(ty) = expression_types::type_of(tree, session, id, native, dimensions)
                && let semantic_types::TyData::Array {
                    kind: semantic_types::ArrayKind::Fixed(range),
                    element,
                } = session.types.data(ty)
                && matches!(session.types.data(*element), semantic_types::TyData::Packed(packed) if packed.keyword == Some("byte") && packed.bits() == 8)
            {
                let width = usize::try_from(range.size())
                    .ok()
                    .and_then(|n| n.checked_mul(8))
                    .ok_or_else(|| unsupported("fixed scan byte array width"))?;
                let target =
                    lvalues::variable_lvalue(id, native, tree, session, dimensions, false)?;
                if dimensions
                    .array_parameter_values
                    .contains_key(target.name())
                {
                    return Err(unsupported("scan output must be a writable byte array"));
                }
                let target = text_output_variable(target)
                    .ok_or_else(|| unsupported("scan output to this byte array place"))?;
                if !expressions::query_actual_is_writable(&target, dimensions) {
                    return Err(unsupported("scan output must be a writable byte array"));
                }
                *arg = classes::object_call(
                    ObjectOp::ScanByteArray(system_functions::ScanByteArray::Fixed { width }),
                    vec![target],
                );
                continue;
            }
            let real_output = matches!(function, SystemFunction::Sscanf | SystemFunction::Fscanf)
                && position >= 2
                && real_value(arg, dimensions);
            let width = expr_static_width(tree, arg, dimensions);
            if (!real_output && width.is_none())
                || args
                    .get(position)
                    .copied()
                    .flatten()
                    .and_then(|id| {
                        array_compatibility::native_unpacked_shape(id, tree, session, dimensions)
                    })
                    .is_some()
            {
                return Err(unsupported(format!("integral argument of `{name}`")));
            }
            if position == 1 && matches!(function, SystemFunction::Sscanf | SystemFunction::Fscanf)
            {
                *arg = classes::object_call(
                    ObjectOp::ScanFormat {
                        width: width.expect("validated scan format width"),
                        time_unit_exponent: timescales::time_unit_exponent(
                            args[position].ok_or_else(disagreement)?,
                            tree,
                        )?,
                        options: Box::new(system_functions::FormatOptions {
                            scope: dimensions
                                .scope_name
                                .as_deref()
                                .map(ScopeName::format_scope),
                            home: None,
                            ticks_per_unit: 1,
                            byte_result: false,
                        }),
                    },
                    vec![arg.clone()],
                );
                continue;
            }
            // An output of a scan may be a class property or
            // a container element, a place that the scan
            // writes as an assignment does (21.3.4.3).
            // The scan writes it through the place, with the
            // place's checks (see `place_output`).
            // File and scan outputs use the same checked places as assignments.
            if matches!(
                function,
                SystemFunction::Sscanf
                    | SystemFunction::Fscanf
                    | SystemFunction::QFull
                    | SystemFunction::Fgets
                    | SystemFunction::Ferror
            ) && function.writes_argument(position)
                && let Some(id) = args.get(position).copied().flatten()
            {
                if function != SystemFunction::QFull
                    && writable_string_place(id, arg, tree, session, native, dimensions)?
                {
                    continue;
                }
                if let Some(place) = object_place(id, native, tree, session, dimensions)? {
                    *arg = place_output(&place, tree, dimensions)?;
                    continue;
                }
            }
            // A member, or a select of one, such as `v.low[3:0]`.
            if function.writes_argument(position)
                && !args
                    .get(position)
                    .copied()
                    .flatten()
                    .is_some_and(|id| writable_system_actual(id, native, arg, dimensions))
            {
                return Err(AnalyzerError::InvalidSystemTfCall {
                    name: name.clone(),
                    detail: if function == SystemFunction::Ferror {
                        "output argument must be a writable text variable".into()
                    } else if function == SystemFunction::Fgets {
                        "output argument must be a writable string or packed integral variable"
                            .into()
                    } else if matches!(function, SystemFunction::Sscanf | SystemFunction::Fscanf) {
                        "output argument must be a writable integral, string, real or shortreal variable"
                            .into()
                    } else {
                        "output/inout argument must be an integral variable".into()
                    },
                });
            }
        }
        let function = if matches!(function, SystemFunction::Sscanf | SystemFunction::Fscanf) {
            let unit_power = timescales::scope_unit_power(call, tree)?;
            if unit_power == 0 {
                function
            } else {
                SystemFunction::ScopedScan {
                    file: function == SystemFunction::Fscanf,
                    unit_power,
                }
            }
        } else {
            function
        };
        Expr::Call {
            callee: Callee::System(function),
            args: operands.into_iter().map(Some).collect(),
            arg_order: Vec::new(),
        }
    } else {
        let mut operands = operands;
        // Normalize the explicit clock to a positive edge. The negative
        // edge of a signal is the positive edge of its complement (9.4.2).
        if matches!(
            function,
            SystemFunction::Rose
                | SystemFunction::Fell
                | SystemFunction::Stable
                | SystemFunction::Changed
        ) && let Some(Some(event)) = args.get(1)
            && matches!(&native.expression(*event).kind, ExprKind::Unary { operator, .. } if operator == "negedge")
        {
            let signal = operands.pop().ok_or_else(disagreement)?;
            operands.push(Expr::Unary {
                op: UnaryOp::BitNot,
                expr: Box::new(signal),
            });
        }
        // An omitted number of ticks of `$past` is
        // one (IEEE 1800-2023 16.9.3); the gate stays
        // the third argument.
        if function == SystemFunction::Past && args.get(1).is_some_and(Option::is_none) {
            operands.insert(1, Expr::Literal("1".into()));
        }
        expressions::numeric_system_function(tree, session, function, operands, dimensions)?
    })
}

/// The call of subroutine `name` of its bound actuals, whose native
/// expressions are `args`, evaluated in `order`.
pub(super) fn finish_subroutine_call(
    call: ExprId,
    name: String,
    args: Vec<Option<ExprId>>,
    order: Vec<usize>,
    operands: Vec<Expr>,
    native: &Declarations,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dimensions: &PackedDimensions,
) -> Converted<Expr> {
    let mut operands = operands.into_iter();
    let mut values = Vec::new();
    for (position, id) in args.into_iter().enumerate() {
        let mut value = if id.is_some() {
            Some(operands.next().ok_or_else(disagreement)?)
        } else {
            None
        };
        // An output or inout actual is the target of the
        // assignment the return makes (IEEE 1800-2023
        // 13.5): a class property, a select or member of
        // one, or a container element is bound as the
        // place an assignment to it writes (see
        // `place_output`).
        let formal = dimensions
            .subroutine_param_shapes
            .get(&name)
            .and_then(|params| params.get(position));
        // Bind hierarchical actuals before checking their element type.
        // Use the original expression, as the bound value may already
        // represent the array by its heap handle.
        if let (Some(id), Some(shape)) = (id, formal)
            && let Some(open) = shape.dpi.open
        {
            open.check(shape, id, native, tree, session, dimensions)?;
        }
        let array = formal.is_some_and(|shape| {
            shape.dpi.sized || shape.dpi.open.is_some_and(|open| open.rank > 0)
        });
        let written = dimensions
            .subroutine_directions
            .get(&name)
            .and_then(|directions| directions.get(position))
            .is_some_and(|direction| {
                matches!(direction, ParamDirection::Output | ParamDirection::Inout)
                    || *direction == ParamDirection::Ref
                        && formal.is_some_and(|shape| shape.dpi.open.is_some())
            });
        // A conversion written by the caller is never a writable selection.
        // Reject it before introducing the same decoder for a real member.
        let scalar_output = formal.is_some_and(|shape| shape.dpi.scalar_output);
        let encoded = scalar_output
            || written
                && matches!(
                    &value,
                    Some(Expr::Call {
                        callee: Callee::System(
                            SystemFunction::Bitstoreal | SystemFunction::Bitstoshortreal
                        ) | Callee::String(StringOp::FromHandle),
                        ..
                    })
                );
        if let Some(id) = id
            && written
            && matches!(
                native.expression(ungroup(id, native)).kind,
                ExprKind::Cast { .. }
            )
            && formal.is_some_and(|shape| array || !shape.unpacked.is_empty())
        {
            return Err(unsupported(format!(
                "non-writable argument {} of `{name}`",
                position + 1
            )));
        }
        if let Some(id) = id
            && encoded
            && matches!(
                native.expression(ungroup(id, native)).kind,
                ExprKind::Call { .. } | ExprKind::Cast { .. }
            )
        {
            let kind = if scalar_output { "DPI-C " } else { "" };
            return Err(unsupported(format!(
                "non-writable {kind}argument {} of `{name}`",
                position + 1
            )));
        }
        let slice = id.is_some_and(|id| {
            matches!(&native.expression(ungroup(id, native)).kind,
                ExprKind::Select { dimension, .. }
                if matches!(dimension.kind,
                    DimensionKind::Range { .. } | DimensionKind::Indexed { .. }))
        });
        let output_slice =
            written && slice && formal.is_some_and(|shape| !shape.unpacked.is_empty());
        // A selection of a function result already reads the returned
        // value. Its type supplies the array bounds for C.
        let returned_array =
            array && !written && id.is_some_and(|id| selected_call(id, native).is_some());
        if let Some(id) = id
            && !returned_array
            && (array || output_slice)
            && let Some(selected) =
                array_member_select(id, written, native, tree, session, dimensions)?
        {
            value = Some(selected);
        } else if let Some(id) = id
            && written
            && let Some(place) = object_place(id, native, tree, session, dimensions)?
        {
            let target = place_output(&place, tree, dimensions)?;
            // A scalar string field can be a typed property load with
            // no explicit decoder. Keep its type when rebinding it to
            // the selection of the enclosing record for copy-out.
            value = Some(member_output(target, value));
        }
        // An unpacked slice is an anonymous array starting at zero, even
        // if the slice covers the entire dimension. Keep the selected
        // elements as one array concatenation so flattening cannot turn
        // it back into a row with the original bounds (7.4.5, H.12.1).
        let selected = matches!(
            value,
            Some(
                Expr::Select { .. }
                    | Expr::Ident(_)
                    | Expr::Resize { .. }
                    | Expr::Unary {
                        op: UnaryOp::ToTwoState,
                        ..
                    }
            )
        );
        if array && slice && selected {
            value = value.map(|part| Expr::Concat(vec![part]));
        }
        if let Some(value) = &value {
            expressions::validate_call_argument(&name, position, value, dimensions)?;
        }
        if array && let (Some(id), Some(formal)) = (id, formal) {
            let id = ungroup(id, native);
            let kind = &native.expression(id).kind;
            let pattern = matches!(kind, ExprKind::Pattern { .. });
            if written && pattern {
                patterns::check_output_pattern(id, formal, tree, session, dimensions)?;
            }
            if let Some(open) = formal.dpi.open
                && (pattern
                    || returned_array
                    || !written
                        && matches!(kind, ExprKind::Conditional { .. } | ExprKind::Cast { .. }))
                && let Some(actual) = value.take()
            {
                value = Some(preserve_dpi_array_type(
                    actual, id, open, slice, tree, session, dimensions,
                )?);
            }
        }
        values.push(value);
    }
    calls::subroutine(call, name, values, order, native, dimensions)
}

/// A typed pattern or cast can lose its declaration when converted to
/// bits. Preserve its fixed ranges for C, including when it supplies the
/// type of a conditional expression (7.7, 10.9, 35.5.6.1 and H.7.6).
fn preserve_dpi_array_type(
    value: Expr,
    id: ExprId,
    open: dpi::OpenArray,
    slice: bool,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dimensions: &PackedDimensions,
) -> Converted<Expr> {
    use semantic_types::{ArrayKind, TyData};
    let rank = open.rank;
    // A fixed record array can mix a flat member with a stored sequence.
    // The sequence may come from the second arm, whose bounds can differ.
    // Capture the elements once and apply the expression's own bounds.
    let value = match containers::native_type(id, tree.declarations(), tree, session, dimensions)? {
        Some(storage) if storage.fixed.is_some() && storage.stores_structs() => {
            containers::fixed_bits(value, &storage)?
        }
        // A computed sequence has its own zero-based bounds, even
        // when a cast in one conditional arm reads a fixed array.
        // Pass its value without queue references (7.6, 7.10.3).
        Some(storage) if rank == 1 && storage.is_dynamic_sequence() => {
            let value = classes::object_call(ObjectOp::ContainerValue, vec![value]);
            if !open.open_packed {
                return Ok(value);
            }
            // A null handle has no element width. For a wide packed
            // element the heap slot holds a record handle, not its bits.
            let (width, four_state) = containers::of((*storage).clone())
                .sequence_element_layout()
                .ok_or_else(|| unsupported("DPI-C computed sequence element type"))?;
            let op = ObjectOp::DpiArrayValue {
                width: celox_design::HANDLE_WIDTH,
                bounds: Vec::new(),
                strings: false,
            };
            return Ok(classes::object_call(
                op,
                vec![
                    value,
                    Expr::Literal(width.to_string()),
                    Expr::Literal(u8::from(four_state).to_string()),
                ],
            ));
        }
        Some(_) => return Ok(value),
        None => value,
    };
    let mut ty = expression_types::type_of(tree, session, id, tree.declarations(), dimensions)?;
    let mut bounds = Vec::with_capacity(rank);
    for _ in 0..rank {
        let TyData::Array {
            kind: ArrayKind::Fixed(range),
            element,
        } = session.types.data(ty)
        else {
            // The heap supplies the runtime shape of a sequence.
            return Ok(value);
        };
        bounds.push((range.left, range.right));
        ty = *element;
    }
    // A slice has an anonymous outer dimension. Keep the trailing
    // bounds of a row even when the source is a function result.
    if slice && let Some((left, right)) = bounds.first_mut() {
        *right = i128::try_from(left.abs_diff(*right))
            .map_err(|_| unsupported("DPI-C array slice width"))?;
        *left = 0;
    }
    // An array-valued function can lack a scalar return width. Compute
    // the layout from the checked element and all of its dimensions.
    let element_width = match session.types.data(ty) {
        TyData::Packed(packed) => usize::try_from(packed.bits()).ok(),
        TyData::String => Some(celox_design::HANDLE_WIDTH),
        TyData::Chandle | TyData::Real => Some(64),
        TyData::Shortreal => Some(32),
        _ => session
            .types
            .unpacked_struct(ty)
            .map(|record| record.width()),
    };
    let width = element_width
        .and_then(|width| width.checked_mul(parameters::packed_width(&bounds)?))
        .ok_or_else(|| unsupported("DPI-C computed array width"))?;
    let op = ObjectOp::DpiArrayValue {
        width,
        bounds,
        strings: matches!(session.types.data(ty), TyData::String),
    };
    Ok(classes::object_call(op, vec![value]))
}

/// A writable record member uses a selection of the whole record instead
/// of the original field load. Keep the scalar decoder of that load so the
/// adapter can convert the selected value in both directions.
fn member_output(target: Expr, read: Option<Expr>) -> Expr {
    if !matches!(target, Expr::Select { .. }) {
        return target;
    }
    let callee = match read {
        Some(Expr::Call {
            callee:
                callee @ (Callee::System(SystemFunction::Bitstoreal | SystemFunction::Bitstoshortreal)
                | Callee::String(StringOp::FromHandle)),
            ..
        }) => callee,
        Some(Expr::Call {
            callee: Callee::Object(op),
            ..
        }) if matches!(*op, ObjectOp::Load(field) if field.single_string_handle()) => {
            Callee::String(StringOp::FromHandle)
        }
        _ => return target,
    };
    Expr::Call {
        callee,
        args: vec![Some(target)],
        arg_order: Vec::new(),
    }
}

/// Keep the field and its local selection separate. Flattening both into
/// one run-time offset would lose the declaration that supplies the row
/// bounds, and an invalid row must never address a neighbouring field.
fn array_member_select(
    id: ExprId,
    written: bool,
    native: &Declarations,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dimensions: &PackedDimensions,
) -> Converted<Option<Expr>> {
    // A fixed array in a heap sequence or a class property holds
    // each row separately. Preserve both slice operations and row
    // loads instead of selecting bits of the container handle.
    if let ExprKind::Select {
        expression,
        dimension,
    } = &native.expression(ungroup(id, native)).kind
        && let Some(container) =
            containers::native_type(*expression, native, tree, session, dimensions)?
        && container.fixed.is_some()
        && (container.layout.fixed_elements.is_some()
            || matches!(
                dimension.kind,
                DimensionKind::Range { .. } | DimensionKind::Indexed { .. }
            ))
    {
        if written {
            containers::check_written_storage(*expression, tree, session, dimensions)?;
        }
        return Ok(None);
    }
    let mut base = ungroup(id, native);
    while let ExprKind::Select { expression, .. } = native.expression(base).kind {
        base = ungroup(expression, native);
    }
    if base == ungroup(id, native)
        || !matches!(native.expression(base).kind, ExprKind::Member { .. })
        || unpacked_structs::native_member(base, native, &session.types, dimensions).is_some()
    {
        return Ok(None);
    }
    // A flat array can be a property of an unpacked class record.
    let Some(ty) = target_type(base, native, tree, session, dimensions)? else {
        return Ok(None);
    };
    if ty.unpacked_ranges().is_empty() {
        return Ok(None);
    }
    let member =
        if written && let Some(place) = object_place(base, native, tree, session, dimensions)? {
            place_output(&place, tree, dimensions)?
        } else {
            bind_value(base, native, tree, session, dimensions, None)?
        };
    let steps = value_selects::steps(id, base, native).ok_or_else(disagreement)?;
    let selection = value_selects::selection(
        OBJECT_VALUE,
        Expr::Ident(OBJECT_VALUE.into()),
        &ty,
        &steps,
        native,
        tree,
        session,
        dimensions,
    )?;
    if matches!(&selection.lvalue, LValue::Select {
        array_slice_width: Some(_), window: Some(window), ..
    } if window.at.is_some())
        || matches!(
            &selection.lvalue,
            LValue::Select {
                array_slice_reversed: true,
                ..
            }
        )
    {
        return Ok(Some(crate::ast::statements::expr_from_selection(
            tree,
            &session.types,
            member,
            &selection.lvalue,
            &selection.scope,
        )));
    }
    let LValue::Select {
        msb,
        lsb,
        signed,
        array_slice_reversed: false,
        ..
    } = selection.lvalue
    else {
        return Ok(None);
    };
    Ok(Some(Expr::Select {
        expr: Box::new(member),
        msb,
        lsb,
        signed,
    }))
}

/// Check that the formal of shape `formal` of an output or inout argument
/// may be copied out to actual `id` (IEEE 1800-2023 13.5.1): the formal's
/// type is assignment compatible with the actual's (6.22.3), whatever type
/// it is, an array of virtual interfaces included. An actual whose type is
/// not known is checked where it is bound as a target.
fn check_copy_out(
    name: &str,
    formal: &VariableDimensions,
    id: ExprId,
    native: &Declarations,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dimensions: &PackedDimensions,
) -> Converted<()> {
    crate::ast::covergroups::check_place(tree, session, id, native, dimensions)?;
    let Some(source) = formal.type_id(&mut session.types, &tree.functions, &dimensions.const_env)
    else {
        return Ok(());
    };
    let Ok(target) = expression_types::type_of(tree, session, id, native, dimensions) else {
        return Ok(());
    };
    assignments::check_types(tree, session, dimensions, source, target, &|| {
        format!("output argument of `{name}`")
    })
}
