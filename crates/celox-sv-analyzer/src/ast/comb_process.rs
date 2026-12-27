//! Combinational process collection: `always_comb`, `always @*`, and continuous assignments.

use super::*;

mod fixed_copy;

pub(super) fn comb_processes_from_scope(
    syntax_tree: &AnalysisContext<'_>,
    session: &mut Session,
    const_env: &ConstEnv,
    packed_dimensions: &PackedDimensions,
    parameter_literals: &HashMap<String, Expr>,
    state: &mut procedural::BodyState<'_>,
    switches: &mut Vec<pass_switches::Switch>,
) -> Result<Vec<CombProcess>, AnalyzerError> {
    let mut processes = Vec::new();
    let active = generate::items(
        syntax_tree,
        session,
        const_env,
        &packed_dimensions.type_aliases,
    )?;
    // The caller substitutes these same literals in the finished processes.
    // Make them available before a generate loop expands an array selection
    // into a tree of guards, directions and strides for each iteration.
    let mut bound;
    let dimensions = if syntax_tree.parameter_overrides.is_empty()
        || parameter_literals.is_empty()
        || !active.iter().any(|item| !item.blocks().is_empty())
    {
        packed_dimensions
    } else {
        bound = packed_dimensions.clone();
        bound.bound_ints = Some(
            parameter_literals
                .iter()
                .filter_map(|(name, expr)| {
                    let Expr::Literal(text) = expr else {
                        return None;
                    };
                    let value = selects::fixed_int_text(text)?;
                    Some((name.clone(), value))
                })
                .collect(),
        );
        &bound
    };
    let mut views = generate::ScopeViews::with_literals(dimensions, parameter_literals);
    use fixed_copy::Template;
    let mut copies = HashMap::default();
    for (creation_order, item) in active.iter().enumerate() {
        // The same native item always has the same source range.
        // A fully selected bit copy only needs the new coordinates.
        let template = if item.indices_only {
            copies.get(&item.id).and_then(Option::as_ref)
        } else {
            None
        };
        if let Some(Template::Bits { copy, first }) = template
            && let Some(mut process) = copy.instantiate(item)
        {
            #[cfg(test)]
            {
                fixed_copy::REUSED.set(fixed_copy::REUSED.get() + 1);
                fixed_copy::BIT_COPIES.set(fixed_copy::BIT_COPIES.get() + 1);
            }
            process.creation_order = creation_order;
            let original: &CombProcess = &processes[*first];
            process.site = original.site.clone();
            process.process_site = original.process_site.clone();
            processes.push(process);
            continue;
        }
        let syntax_tree = &item.scoped(syntax_tree);
        if !matches!(
            &syntax_tree.declarations().body_item(item.id).kind,
            celox_sv_syntax::BodyItemKind::Assign(_)
                | celox_sv_syntax::BodyItemKind::Clocking(_)
                | celox_sv_syntax::BodyItemKind::LogicGate(_)
                | celox_sv_syntax::BodyItemKind::Procedure(_)
                | celox_sv_syntax::BodyItemKind::Net(_)
                | celox_sv_syntax::BodyItemKind::Unconverted { .. }
        ) {
            continue;
        }
        let syntax_tree = &item.enter(syntax_tree);
        let start = processes.len();
        let (dimensions, literals) = views.get(item);
        if let celox_sv_syntax::BodyItemKind::LogicGate(gate) =
            &syntax_tree.declarations().body_item(item.id).kind
            && !gate.user_defined
            && matches!(
                gate.kind.as_str(),
                "tran" | "rtran" | "tranif0" | "tranif1" | "rtranif0" | "rtranif1"
            )
        {
            let item_tokens = syntax_tree.declarations().body_item(item.id).tokens;
            pass_switches::collect(
                gate,
                item,
                syntax_tree,
                session,
                dimensions,
                literals,
                switches,
            )
            .map_err(|error| {
                error.with_location(procedural::source_span(item_tokens, syntax_tree))
            })?;
            continue;
        }
        if template.is_some()
            && let Some(process) = fixed_copy::assignment(item, syntax_tree, session, dimensions)
        {
            #[cfg(test)]
            fixed_copy::REUSED.set(fixed_copy::REUSED.get() + 1);
            processes.push(process);
        } else {
            let item_tokens = syntax_tree.declarations().body_item(item.id).tokens;
            comb_processes_from_item(
                item,
                None,
                syntax_tree,
                session,
                &item.env,
                dimensions,
                literals,
                &mut processes,
                state,
            )
            .map_err(|error| {
                error.with_location(procedural::source_span(item_tokens, syntax_tree))
            })?;
            if item.indices_only {
                copies.entry(item.id).or_insert_with(|| {
                    let process = fixed_copy::assignment(item, syntax_tree, session, dimensions)?;
                    if processes[start..] != [process] {
                        return None;
                    }
                    Some(
                        match fixed_copy::BitCopy::bind(
                            item,
                            syntax_tree,
                            dimensions,
                            &processes[start],
                        ) {
                            Some(copy) => Template::Bits {
                                copy: Box::new(copy),
                                first: start,
                            },
                            None => Template::General,
                        },
                    )
                });
            }
        }
        for process in &mut processes[start..] {
            process.creation_order = creation_order;
            let tokens = syntax_tree.declarations().body_item(item.id).tokens;
            process.site = procedural::source_span(tokens, syntax_tree);
            let construct = match process.kind {
                CombProcessKind::AlwaysComb => "always_comb",
                CombProcessKind::AlwaysLatch => "always_latch",
                _ => "always",
            };
            process.process_site = procedural::process_site(construct, tokens, syntax_tree);
            if let Some(delay) = &mut process.delay {
                delay.qualify(item);
            }
            for assignment in &mut process.assignments {
                item.assignment(assignment);
            }
            for stmt in process.body.iter_mut().chain(&mut process.sensitivity_body) {
                procedural::qualify_stmt(item, stmt);
            }
        }
    }
    Ok(processes)
}

fn comb_processes_from_item(
    item: &generate::Item,
    condition: Option<ConstExpr>,
    syntax_tree: &AnalysisContext<'_>,
    session: &mut Session,
    const_env: &SharedEnv,
    packed_dimensions: &PackedDimensions,
    parameter_literals: &SharedMap<Expr>,
    processes: &mut Vec<CombProcess>,
    state: &mut procedural::BodyState<'_>,
) -> Result<(), AnalyzerError> {
    match &syntax_tree.declarations().body_item(item.id).kind {
        celox_sv_syntax::BodyItemKind::Clocking(id) => {
            if let Some(mut block) = clocking::block(syntax_tree.declarations(), *id)? {
                block.bind_drivers(|name| packed_dimensions.get(name).is_some());
                for var in block.vars {
                    // A private variable contributes a strong continuous
                    // drive of each net connected to a clocking output.
                    for leaf in var.drivers() {
                        let process = CombProcess::new(
                            CombProcessKind::ContinuousAssign,
                            condition.clone(),
                            vec![leaf.net_assignment(syntax_tree, session, packed_dimensions)?],
                        );
                        processes.push(substitute_process_constants_with_parameter_literals(
                            syntax_tree,
                            session,
                            process,
                            const_env,
                            parameter_literals,
                        ));
                    }
                    if var.input.is_none() {
                        continue;
                    }
                    let Some(id) = var.expression else { continue };
                    let value = locators::with_locals(
                        session,
                        state.counter,
                        state.locals,
                        packed_dimensions,
                        |session, scope| expression_binding::bind(id, syntax_tree, session, scope),
                    )?;
                    let process = CombProcess::new(
                        CombProcessKind::ContinuousAssign,
                        condition.clone(),
                        vec![Assignment::new(LValue::Ident(var.signal), value)],
                    );
                    processes.push(substitute_process_constants_with_parameter_literals(
                        syntax_tree,
                        session,
                        process,
                        const_env,
                        parameter_literals,
                    ));
                }
            }
        }
        celox_sv_syntax::BodyItemKind::Assign(id) => {
            let assign = syntax_tree.declarations().assign_statement(*id);
            for mut process in locators::with_locals(
                session,
                state.counter,
                state.locals,
                packed_dimensions,
                |session, scope| continuous_assignments(assign, syntax_tree, session, scope),
            )? {
                process.condition = condition.clone();
                process.drive_strength = drive_strength(assign.strength.as_ref())?;
                processes.push(substitute_process_constants_with_parameter_literals(
                    syntax_tree,
                    session,
                    process,
                    const_env,
                    parameter_literals,
                ));
            }
        }
        celox_sv_syntax::BodyItemKind::LogicGate(gate) => {
            for mut process in logic_gate_processes(gate, syntax_tree, session, packed_dimensions)?
            {
                process.condition = condition.clone();
                process.drive_strength = process
                    .drive_strength
                    .or(drive_strength(gate.strength.as_ref())?)
                    .or_else(|| {
                        // A resistive MOS with ordinary logic data passes a
                        // strong input at pull strength (28.14, Table 28-8).
                        (!gate.user_defined
                            && matches!(
                                gate.kind.as_str(),
                                "pullup" | "pulldown" | "rnmos" | "rpmos" | "rcmos"
                            ))
                        .then_some(crate::ir::DriveStrength::PULL)
                    });
                process.three_state_gate = is_three_state_gate(gate);
                processes.push(substitute_process_constants_with_parameter_literals(
                    syntax_tree,
                    session,
                    process,
                    const_env,
                    parameter_literals,
                ));
            }
        }
        celox_sv_syntax::BodyItemKind::Procedure(id) => {
            let local_packed_dimensions =
                always_dimensions(packed_dimensions, const_env, parameter_literals);
            let procedure = syntax_tree.declarations().procedure(*id);
            if let Some(process) = comb_process_from_procedure(
                procedure,
                condition,
                syntax_tree,
                session,
                &local_packed_dimensions,
                item,
                state,
            )? {
                processes.push(substitute_process_constants(
                    syntax_tree,
                    session,
                    process,
                    const_env,
                ));
            }
        }
        celox_sv_syntax::BodyItemKind::Net(id) => {
            // `wire [7:0] w = expr;` declares a net and drives it continuously.
            let declaration = syntax_tree.declarations().net_declaration(*id);
            let delay = declaration
                .delay
                .as_ref()
                .map(|delay| {
                    continuous_delays::ticks(delay, syntax_tree, session, packed_dimensions)
                })
                .transpose()?;
            for assignment in locators::with_locals(
                session,
                state.counter,
                state.locals,
                packed_dimensions,
                |session, scope| {
                    net_declaration_assignments(declaration, syntax_tree, session, scope)
                },
            )? {
                let assignment = substitute_assignment_constants_with_parameter_literals(
                    syntax_tree,
                    session,
                    assignment,
                    const_env,
                    parameter_literals,
                );
                let mut process = CombProcess::new(
                    CombProcessKind::ContinuousAssign,
                    condition
                        .clone()
                        .map(|condition| substitute_const_expr_constants(condition, const_env)),
                    vec![assignment],
                );
                process.delay = delay.clone();
                // A charge strength describes stored charge, not an active driver.
                process.drive_strength = drive_strength(match &declaration.strength {
                    Some(celox_sv_syntax::NetStrength::Drive(strength)) => Some(strength),
                    _ => None,
                })?;
                processes.push(process);
            }
            if delay.as_ref().is_some_and(|ticks| !ticks.is_zero()) {
                // An uninitialized declarator delays the net, rather than
                // declaring a driver. Resolve this private marker once the
                // module's complete set of local drivers has been collected.
                for variable in declaration
                    .variables
                    .iter()
                    .filter(|variable| variable.value.is_none())
                {
                    let name = instances::normalize_identifier(&variable.name.spelling);
                    let mut process = CombProcess::new(
                        CombProcessKind::ContinuousAssign,
                        condition
                            .clone()
                            .map(|value| substitute_const_expr_constants(value, const_env)),
                        vec![Assignment::new(
                            LValue::Ident(name.clone()),
                            Expr::Ident(name),
                        )],
                    );
                    process.delay = delay.clone();
                    process.net_delay = true;
                    processes.push(process);
                }
            }
        }
        celox_sv_syntax::BodyItemKind::Unconverted { category, .. } if category == "alias" => {
            return Err(AnalyzerError::Unsupported(
                "module-level net alias".to_string(),
            ));
        }
        _ => {}
    }
    Ok(())
}

/// The strengths a drive strength states for 0 and 1 (IEEE 1800-2023
/// 28.11, Table 28-7). One keyword names the strength of 0 and the other
/// that of 1, and they are not both high impedance (A.2.2.2).
fn drive_strength(
    syntax: Option<&celox_sv_syntax::DriveStrength>,
) -> Converted<Option<crate::ir::DriveStrength>> {
    let Some(syntax) = syntax else {
        return Ok(None);
    };
    let level = |keyword: &str| {
        let (name, side) = keyword.split_at(keyword.len().saturating_sub(1));
        let level = match name {
            "supply" => 7,
            "strong" => 6,
            "pull" => 5,
            "weak" => 3,
            "highz" => 0,
            _ => return None,
        };
        Some((level, side == "1"))
    };
    let invalid = || {
        AnalyzerError::Parse(format!(
            "drive strength ({}, {}) needs one strength for 0 and one for 1, not both highz (IEEE 1800-2023 28.11)",
            syntax.first, syntax.second
        ))
    };
    let (Some(first), Some(second)) = (level(&syntax.first), level(&syntax.second)) else {
        return Err(invalid());
    };
    let (zero, one) = match (first, second) {
        ((zero, false), (one, true)) | ((one, true), (zero, false)) => (zero, one),
        _ => return Err(invalid()),
    };
    if zero == 0 && one == 0 {
        return Err(invalid());
    }
    Ok(Some(crate::ir::DriveStrength { zero, one }))
}

/// Scalar n-input and n-output truth tables (IEEE 1800-2023 28.4, 28.5): a
/// one-input gate, and `buf` and `not`, must also turn Z into X, which the
/// identity operand does.
///
/// An array of `n` instances (28.3.5) is one bitwise operation on `n` bits: a
/// one-bit terminal connects to every instance and an `n`-bit one gives each
/// instance one bit of it, the instance of the right-hand index its LSB
/// (28.3.6).
fn logic_gate_processes(
    gate: &celox_sv_syntax::LogicGate,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dimensions: &PackedDimensions,
) -> Converted<Vec<CombProcess>> {
    if gate.user_defined
        && let Some(primitive) = primitives::primitive(tree.declarations(), &gate.kind)
    {
        return primitive_processes(primitive, gate, tree, session, dimensions);
    }
    let delay = gate
        .delay
        .as_ref()
        .map(|delay| continuous_delays::ticks(delay, tree, session, dimensions))
        .transpose()?;
    let n_output = matches!(gate.kind.as_str(), "buf" | "not");
    let mut processes = Vec::new();
    for instance in &gate.instances {
        let count = gate_instance_count(instance, tree, session, dimensions)?;
        let replicate = |expr: Expr| {
            if count == 1 {
                expr
            } else {
                Expr::RepeatConcat {
                    count: ConstExpr::Literal(count.to_string()),
                    parts: vec![expr],
                }
            }
        };
        let outputs = if n_output {
            instance.terminals.len() - 1
        } else {
            1
        };
        let (outputs, inputs) = instance.terminals.split_at(outputs);
        let mut inputs = inputs.iter().map(|&id| {
            let expr =
                expression_binding::value(id, tree.declarations(), tree, session, dimensions)?;
            let width = expr_static_width(tree, &expr, dimensions);
            if width == Some(1) {
                return Ok(replicate(expr));
            }
            // A single primitive takes other inputs through an implicit
            // continuous assignment to a one-bit net (IEEE 1800-2023 4.9.6).
            // Keep the expression's signing until truncation. Resize rounds
            // real operands before taking the low bit (6.12.1).
            let signed = if instance.dimensions.is_empty() {
                use semantic_types::TyData;
                let ty =
                    expression_types::type_of(tree, session, id, tree.declarations(), dimensions)?;
                match session.types.data(ty) {
                    TyData::Packed(packed) => packed.signed,
                    TyData::Real | TyData::Shortreal => false,
                    _ => return Err(gate_width_error(gate, count, width)),
                }
            } else if width == Some(count) {
                false
            } else {
                return Err(gate_width_error(gate, count, width));
            };
            Ok(Expr::Resize {
                expr: Box::new(expr),
                width: count,
                signed,
            })
        });
        let not = |expr| Expr::Unary {
            op: UnaryOp::BitNot,
            expr: Box::new(expr),
        };
        let binary = |op, left, right| Expr::Binary {
            op,
            left: Box::new(left),
            right: Box::new(right),
        };
        let (mut rhs, control) = if is_three_state_gate(gate) {
            // Switches pass Z. A logic buffer maps it to X (Tables 28-5 and 28-6).
            let mut next = || {
                inputs
                    .next()
                    .ok_or_else(|| unsupported("missing gate input"))?
            };
            let data = next()?;
            let control = next()?;
            let data = match gate.kind.as_str() {
                "bufif0" | "bufif1" => binary(
                    BinaryOp::BitAnd,
                    replicate(Expr::Literal("1'b1".into())),
                    data,
                ),
                "notif0" | "notif1" => not(data),
                _ => data,
            };
            let control = match gate.kind.as_str() {
                "bufif0" | "notif0" | "pmos" | "rpmos" => not(control),
                // Parallel N and P channels pass the same data (28.9).
                "cmos" | "rcmos" => binary(BinaryOp::BitOr, control, not(next()?)),
                _ => control,
            };
            (data, Some(control))
        } else {
            let (op, identity, invert) = match gate.kind.as_str() {
                "and" | "buf" | "pullup" => (BinaryOp::BitAnd, "1'b1", false),
                "nand" | "not" => (BinaryOp::BitAnd, "1'b1", true),
                "or" | "pulldown" => (BinaryOp::BitOr, "1'b0", false),
                "nor" => (BinaryOp::BitOr, "1'b0", true),
                "xor" => (BinaryOp::BitXor, "1'b0", false),
                "xnor" => (BinaryOp::BitXor, "1'b0", true),
                _ => return Err(unsupported("gate primitive instantiation")),
            };
            let rhs = inputs
                .try_fold(replicate(Expr::Literal(identity.into())), |rhs, input| {
                    input.map(|input| binary(op, rhs, input))
                })?;
            (if invert { not(rhs) } else { rhs }, None)
        };
        // An unknown enable merges the driven value with high impedance:
        // L/H read X on a single-driver net, while Z remains Z.
        if let Some(control) = control {
            let bit = |expr: &Expr, bit: usize| {
                if count == 1 {
                    expr.clone()
                } else {
                    Expr::Select {
                        expr: Box::new(expr.clone()),
                        msb: ConstExpr::Literal(bit.to_string()),
                        lsb: ConstExpr::Literal(bit.to_string()),
                        signed: false,
                    }
                }
            };
            let high_z = drive_strength(gate.strength.as_ref())?.and_then(|strength| {
                if strength.zero == 0 {
                    Some("1'b0")
                } else if strength.one == 0 {
                    Some("1'b1")
                } else {
                    None
                }
            });
            let mut lanes = Vec::new();
            instances::reserve_instances(&mut lanes, count)?;
            for index in (0..count).rev() {
                let data = bit(&rhs, index);
                // A high-impedance drive strength releases this data level
                // even when the enable is unknown (28.6, 28.11).
                let enable = bit(&control, index);
                let enable = match high_z {
                    Some(level) => binary(
                        BinaryOp::BitAnd,
                        enable,
                        binary(BinaryOp::NeCase, data.clone(), Expr::Literal(level.into())),
                    ),
                    None => enable,
                };
                let off = Expr::Literal("1'bz".into());
                // A buffer or inverter already maps Z data to X. Keep its
                // enable visible to net resolution so it can distinguish
                // H and L before any delay. A MOS switch can pass Z.
                lanes.push(
                    if matches!(
                        gate.kind.as_str(),
                        "bufif0" | "bufif1" | "notif0" | "notif1"
                    ) {
                        Expr::Mux {
                            condition: Box::new(enable),
                            then_expr: Box::new(data),
                            else_expr: Box::new(off),
                        }
                    } else {
                        pass_switches::switch_value(enable, data, off)
                    },
                );
            }
            rhs = if count == 1 {
                lanes.pop().unwrap()
            } else {
                Expr::Concat(lanes)
            };
        }
        for &output in outputs {
            connect_gate_output(
                gate,
                output,
                count,
                rhs.clone(),
                tree,
                session,
                dimensions,
                &mut processes,
            )?;
        }
    }
    for process in &mut processes {
        process.delay = delay.clone().map(|delay| delay.per_bit());
    }
    Ok(processes)
}

pub(super) fn gate_width_error(
    gate: &celox_sv_syntax::LogicGate,
    count: usize,
    width: Option<usize>,
) -> AnalyzerError {
    match width {
        // Too many or too few bits for the instances are an error.
        Some(width) if count > 1 => AnalyzerError::Parse(format!(
            "{} gate instance array: a {width}-bit terminal, where {count} instances need 1 or {count} bits (IEEE 1800-2023 28.3.6)",
            gate.kind
        )),
        _ => unsupported("non-scalar gate terminal"),
    }
}

fn connect_gate_output(
    gate: &celox_sv_syntax::LogicGate,
    output: celox_sv_syntax::ExprId,
    count: usize,
    rhs: Expr,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dimensions: &PackedDimensions,
    processes: &mut Vec<CombProcess>,
) -> Converted<()> {
    // An output is a net lvalue or a concatenation of them, nested
    // to any depth.
    let mut pending = vec![output];
    let mut parts = Vec::new();
    while let Some(id) = pending.pop() {
        if let celox_sv_syntax::ExprKind::Concatenation(items) =
            &tree.declarations().expression(id).kind
        {
            pending.extend(items.iter().rev().copied());
        } else {
            parts.push(expression_binding::integral_net_lvalue(
                id,
                tree.declarations(),
                tree,
                session,
                dimensions,
            )?);
        }
    }
    let width = parts.iter().try_fold(0, |total, part| {
        Some(total + lvalue_expr_type(&tree.functions, part, dimensions)?.width)
    });
    if width == Some(count) {
        processes.push(gate_output_process(tree, parts, rhs, dimensions));
    } else if width == Some(1) {
        // Every instance drives the one-bit output.
        instances::reserve_instances(processes, count)?;
        // A UDP or controlled gate already produced one scalar expression
        // per lane. Move them to the drivers without cloning the entire vector.
        if let Expr::Concat(lanes) = rhs {
            for lane in lanes.into_iter().rev() {
                processes.push(gate_output_process(tree, parts.clone(), lane, dimensions));
            }
            return Ok(());
        }
        for bit in 0..count {
            let rhs = if count == 1 {
                rhs.clone()
            } else {
                Expr::Select {
                    expr: Box::new(rhs.clone()),
                    msb: ConstExpr::Literal(bit.to_string()),
                    lsb: ConstExpr::Literal(bit.to_string()),
                    signed: false,
                }
            };
            processes.push(gate_output_process(tree, parts.clone(), rhs, dimensions));
        }
    } else {
        return Err(gate_width_error(gate, count, width));
    }
    Ok(())
}

/// Three-state logic gates and MOS switches have a control terminal and
/// can release their output (IEEE 1800-2023 28.6, 28.7, 28.9).
fn is_three_state_gate(gate: &celox_sv_syntax::LogicGate) -> bool {
    !gate.user_defined
        && matches!(
            gate.kind.as_str(),
            "bufif0"
                | "bufif1"
                | "notif0"
                | "notif1"
                | "nmos"
                | "pmos"
                | "rnmos"
                | "rpmos"
                | "cmos"
                | "rcmos"
        )
}

/// The number of instances that a gate instance declares (IEEE 1800-2023
/// 28.3.5): `abs(lhi - rhi) + 1` for a range, one without.
pub(super) fn gate_instance_count(
    instance: &celox_sv_syntax::LogicGateInstance,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dimensions: &PackedDimensions,
) -> Converted<usize> {
    match instance.dimensions.as_slice() {
        [] => Ok(1),
        [dimension] => {
            let range =
                constant_binding::bind_unpacked_dimension(dimension, tree, session, dimensions)?;
            let bound = |expr| eval_ast_const_expr(&tree.functions, expr, &dimensions.const_env);
            let (left, right) = bound(range.left())
                .zip(bound(range.right()))
                .ok_or_else(|| {
                    unsupported(
                        "gate primitive instantiation with nonconstant instance array bounds",
                    )
                })?;
            instances::instance_count(left, right)
        }
        _ => Err(AnalyzerError::Parse(
            "a primitive instance array may have only one range (IEEE 1800-2023 28.3.5, 29.8)"
                .into(),
        )),
    }
}

/// The continuous assignment of a gate output: one net lvalue, or the parts
/// of a concatenation.
fn gate_output_process(
    tree: &AnalysisContext<'_>,
    mut parts: Vec<LValue>,
    rhs: Expr,
    dimensions: &PackedDimensions,
) -> CombProcess {
    if parts.len() == 1 {
        let lhs = parts.pop().unwrap();
        let rhs = if matches!(
            lhs,
            LValue::Select {
                is_2state: true,
                ..
            }
        ) {
            coerce_procedural_assignment_rhs(tree, rhs, &lhs, dimensions)
        } else {
            rhs
        };
        return CombProcess::new(
            CombProcessKind::ContinuousAssign,
            None,
            vec![Assignment::new(lhs, rhs)],
        );
    }
    CombProcess::procedural(
        CombProcessKind::ContinuousAssign,
        None,
        vec![Stmt::AssignConcat {
            parts,
            rhs,
            nonblocking: false,
        }],
    )
}

fn always_dimensions(
    dimensions: &PackedDimensions,
    const_env: &SharedEnv,
    literals: &SharedMap<Expr>,
) -> PackedDimensions {
    let mut local = dimensions.clone();
    // Preserve the same replacements while sharing their immutable contents.
    // Body-local constant declarations detach their own tables on mutation.
    local.const_env = const_env.clone();
    local.parameter_values = literals.clone();
    local
}

fn net_declaration_assignments(
    native: &celox_sv_syntax::NetDeclaration,
    syntax_tree: &AnalysisContext<'_>,
    session: &mut Session,
    packed_dimensions: &PackedDimensions,
) -> Result<Vec<Assignment>, AnalyzerError> {
    let mut assignments = Vec::new();
    for variable in &native.variables {
        let Some(value) = variable.value else {
            continue;
        };
        let name = instances::normalize_identifier(&variable.name.spelling);
        if let Some(target) = packed_dimensions.get(&name) {
            array_compatibility::check_native_unpacked_assignment(
                syntax_tree,
                session,
                value,
                target,
                || "net declaration assignment".to_string(),
                packed_dimensions,
            )?;
        }
        let lhs = LValue::Ident(name);
        let rhs = expression_binding::expression(
            value,
            syntax_tree.declarations(),
            &lhs,
            syntax_tree,
            session,
            packed_dimensions,
        )?;
        assignments.push(Assignment::new(lhs, rhs));
    }
    Ok(assignments)
}

/// The continuous assignments of the outputs of the instances `gate` of
/// combinational user-defined primitive `primitive` (IEEE 1800-2023 29.3):
/// the output of the first table entry whose input symbols match the
/// inputs, or x when none does. An input matches `0` or `1` when it has
/// that value, `b` when it has either, `x` when it has neither (z counts as
/// x, 29.3.5), and `?` always.
fn primitive_processes(
    primitive: &celox_sv_syntax::Primitive,
    gate: &celox_sv_syntax::LogicGate,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dimensions: &PackedDimensions,
) -> Converted<Vec<CombProcess>> {
    let name = primitive.name.value();
    let delay = gate
        .delay
        .as_ref()
        .map(|delay| continuous_delays::ticks(delay, tree, session, dimensions))
        .transpose()?;
    let native = tree.declarations();
    let mut processes = Vec::new();
    for instance in &gate.instances {
        if instance.terminals.len() != primitive.ports.len() {
            return Err(AnalyzerError::Parse(format!(
                "instance of user-defined primitive `{name}` with {} terminals for its {} ports",
                instance.terminals.len(),
                primitive.ports.len()
            )));
        }
        let count = gate_instance_count(instance, tree, session, dimensions)?;
        let inputs = primitives::inputs(gate, instance, count, tree, session, dimensions)?;
        let initial = primitive
            .initial
            .map(|value| expression_binding::value(value, native, tree, session, dimensions))
            .transpose()?;
        let mut values = Vec::new();
        instances::reserve_instances(&mut values, count)?;
        for (index, inputs) in inputs.iter().enumerate().rev() {
            let base = primitives::base(gate, instance, index);
            let mut value = if primitive.sequential {
                Expr::Ident(primitives::state_name(&base))
            } else {
                primitive_table(primitive, inputs)
            };
            // Each instance has its own pending output update (29.8).
            // Schedule scalar lanes before joining them into the output.
            if count > 1 && delay.is_some() {
                let delayed = primitives::delayed_name(&base);
                let mut driver = CombProcess::new(
                    CombProcessKind::ContinuousAssign,
                    None,
                    vec![Assignment::new(LValue::Ident(delayed.clone()), value)],
                );
                driver.delay = delay.clone();
                driver.delay_initial = initial.clone();
                driver.drive_strength = Some(crate::ir::DriveStrength::STRONG);
                processes.push(driver);
                value = Expr::Ident(delayed);
            }
            values.push(value);
        }
        let rhs = if count == 1 {
            values.pop().unwrap()
        } else {
            Expr::Concat(values)
        };
        let start = processes.len();
        connect_gate_output(
            gate,
            instance.terminals[0],
            count,
            rhs,
            tree,
            session,
            dimensions,
            &mut processes,
        )?;
        if count == 1 {
            for process in &mut processes[start..] {
                process.delay = delay.clone();
                process.delay_initial = initial.clone();
            }
        }
    }
    Ok(processes)
}

fn primitive_table(primitive: &celox_sv_syntax::Primitive, inputs: &[Expr]) -> Expr {
    let mut rhs = Expr::Literal("1'bx".into());
    for row in primitive.rows.iter().rev() {
        let condition = row
            .inputs
            .iter()
            .zip(inputs)
            .filter_map(|(symbol, value)| primitives::level(symbol, value))
            .reduce(|left, right| Expr::Binary {
                left: Box::new(left),
                op: BinaryOp::LogicAnd,
                right: Box::new(right),
            });
        let value = Expr::Literal(
            match row.output.as_str() {
                "0" => "1'b0",
                "1" => "1'b1",
                _ => "1'bx",
            }
            .into(),
        );
        rhs = match condition {
            Some(condition) => Expr::Mux {
                condition: Box::new(condition),
                then_expr: Box::new(value),
                else_expr: Box::new(rhs),
            },
            None => value,
        };
    }
    rhs
}

/// The continuous connections of explicitly named ports to their
/// expressions (IEEE 1800-2023 23.2.2.2): an input port drives its
/// expression, and the expression of an output port drives the port.
pub(super) fn port_connections(
    ports: &[Port],
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dimensions: &PackedDimensions,
) -> Converted<Vec<CombProcess>> {
    let native = tree.declarations();
    let mut processes = Vec::new();
    for port in ports {
        let Some(expression) = port.expression() else {
            continue;
        };
        let value = Expr::Ident(port.name().to_string());
        let stmt = match port.direction() {
            PortDirection::Input => match &native.expression(expression).kind {
                celox_sv_syntax::ExprKind::Concatenation(parts) => Stmt::AssignConcat {
                    parts: parts
                        .iter()
                        .map(|&part| {
                            expression_binding::integral_net_lvalue(
                                part, native, tree, session, dimensions,
                            )
                        })
                        .collect::<Converted<_>>()?,
                    rhs: value,
                    nonblocking: false,
                },
                _ => Stmt::Assign {
                    lhs: expression_binding::net_lvalue(
                        expression, native, tree, session, dimensions,
                    )?,
                    rhs: value,
                    nonblocking: false,
                },
            },
            PortDirection::Output => Stmt::Assign {
                lhs: LValue::Ident(port.name().to_string()),
                rhs: expression_binding::value(expression, native, tree, session, dimensions)?,
                nonblocking: false,
            },
            _ => {
                return Err(unsupported(
                    "explicitly named port that is not an input or an output",
                ));
            }
        };
        processes.push(CombProcess::procedural(
            CombProcessKind::ContinuousAssign,
            None,
            vec![stmt],
        ));
    }
    Ok(processes)
}

/// Native continuous assignment membership and values drive lowering.
fn continuous_assignments(
    native: &celox_sv_syntax::AssignSyntax,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dimensions: &PackedDimensions,
) -> Converted<Vec<CombProcess>> {
    if native.assignments.is_empty() {
        return Err(AnalyzerError::Parse(
            "native continuous assignment has no operands".into(),
        ));
    }
    let mut ranges = native
        .assignments
        .iter()
        .map(|assignment| assignment.tokens)
        .collect::<Vec<_>>();
    ranges.sort_unstable_by_key(|range| range.start);
    if ranges.iter().any(|range| range.start >= range.end)
        || ranges.windows(2).any(|pair| pair[0].end > pair[1].start)
    {
        return Err(AnalyzerError::Parse(
            "invalid native continuous assignment membership".into(),
        ));
    }
    let delay = native
        .delay
        .as_ref()
        .map(|delay| continuous_delays::ticks(delay, tree, session, dimensions))
        .transpose()?;
    native
        .assignments
        .iter()
        .map(|assignment| {
            let native_tree = tree.declarations();
            if matches!(
                native_tree.expression(assignment.left).kind,
                celox_sv_syntax::ExprKind::Concatenation(_)
            ) {
                let mut pending = vec![assignment.left];
                let mut parts = Vec::new();
                while let Some(id) = pending.pop() {
                    if let celox_sv_syntax::ExprKind::Concatenation(items) =
                        &native_tree.expression(id).kind
                    {
                        pending.extend(items.iter().rev().copied());
                    } else {
                        parts.push(expression_binding::integral_net_lvalue(
                            id,
                            native_tree,
                            tree,
                            session,
                            dimensions,
                        )?);
                    }
                }
                expression_binding::check_chandle_array_operand(
                    assignment.right,
                    native_tree,
                    tree,
                    session,
                    dimensions,
                )?;
                let rhs = expression_binding::value(
                    assignment.right,
                    native_tree,
                    tree,
                    session,
                    dimensions,
                )?;
                return Ok(CombProcess::procedural(
                    CombProcessKind::ContinuousAssign,
                    None,
                    vec![Stmt::AssignConcat {
                        parts,
                        rhs,
                        nonblocking: false,
                    }],
                ));
            }
            if let Some(shape) = array_compatibility::native_unpacked_shape(
                assignment.left,
                tree,
                session,
                dimensions,
            ) {
                array_compatibility::check_native_unpacked_assignment(
                    tree,
                    session,
                    assignment.right,
                    &shape,
                    || "continuous assignment".into(),
                    dimensions,
                )?;
            }
            let lhs = expression_binding::net_lvalue(
                assignment.left,
                tree.declarations(),
                tree,
                session,
                dimensions,
            )?;
            let rhs = match expression_binding::selected_assignment(
                assignment.left,
                assignment.right,
                &lhs,
                tree,
                session,
                dimensions,
            )? {
                Some(rhs) => rhs,
                None => expression_binding::assigned(
                    assignment.left,
                    assignment.right,
                    tree.declarations(),
                    &lhs,
                    tree,
                    session,
                    dimensions,
                )?,
            };
            // A selected string-array element receives text as a heap handle,
            // just as an identifier does; the flattened lvalue has no scalar shape.
            let rhs = if expression_binding::native_string(
                tree,
                session,
                assignment.left,
                native_tree,
                dimensions,
            ) {
                expression_binding::string_operand(rhs, dimensions)
            } else {
                rhs
            };
            // A variable of unpacked structure type: drive its leaves.
            if let LValue::Ident(name) = &lhs
                && let Some(parts) = unpacked_structs::targets(name, dimensions)
            {
                unpacked_structs::check_assignment(
                    name,
                    assignment.right,
                    tree,
                    session,
                    dimensions,
                )?;
                return Ok(CombProcess::procedural(
                    CombProcessKind::ContinuousAssign,
                    None,
                    vec![Stmt::AssignConcat {
                        parts,
                        rhs,
                        nonblocking: false,
                    }],
                ));
            }
            let rhs = if matches!(
                lhs,
                LValue::Select {
                    is_2state: true,
                    ..
                }
            ) {
                coerce_procedural_assignment_rhs(tree, rhs, &lhs, dimensions)
            } else {
                rhs
            };
            Ok(CombProcess::new(
                CombProcessKind::ContinuousAssign,
                None,
                vec![Assignment::new(lhs, rhs)],
            ))
        })
        .map(|process: Converted<CombProcess>| {
            process.map(|mut process| {
                process.delay = delay.clone();
                process
            })
        })
        .collect()
}

fn comb_process_from_procedure(
    procedure: &celox_sv_syntax::Procedure,
    condition: Option<ConstExpr>,
    syntax_tree: &AnalysisContext<'_>,
    session: &mut Session,
    packed_dimensions: &PackedDimensions,
    item: &generate::Item,
    state: &mut procedural::BodyState<'_>,
) -> Result<Option<CombProcess>, AnalyzerError> {
    if matches!(
        procedure.kind,
        celox_sv_syntax::ProcedureKind::Initial | celox_sv_syntax::ProcedureKind::Final
    ) {
        return Ok(None);
    }
    let Some(body) = always_comb_body(procedure, syntax_tree.declarations())? else {
        return Ok(None);
    };
    let mut builder = procedural::BodyBuilder::new(
        syntax_tree,
        session,
        packed_dimensions,
        state,
        system_functions::Body::Always,
    );
    let parameter_literals = &packed_dimensions.parameter_values;
    let mut body = builder.process_body(body, procedure, item, parameter_literals)?;
    for stmt in &mut body {
        procedural::substitute_stmt_constants(
            syntax_tree,
            builder.session,
            stmt,
            &ConstEnv::default(),
            parameter_literals,
        );
    }
    let sensitivity_body = std::mem::take(&mut builder.sensitivity_body);
    Ok(Some(CombProcess {
        sensitivity_body,
        ..CombProcess::procedural(
            match procedure.kind {
                celox_sv_syntax::ProcedureKind::AlwaysComb => CombProcessKind::AlwaysComb,
                celox_sv_syntax::ProcedureKind::AlwaysLatch => CombProcessKind::AlwaysLatch,
                _ => CombProcessKind::AlwaysStar,
            },
            condition,
            body,
        )
    }))
}

#[cfg(test)]
mod snapshot_tests {
    use super::*;

    #[test]
    fn always_context_shares_large_inputs_and_detaches_body_local_mutations() {
        let env: SharedEnv = (0..4096).map(|i| (format!("P{i}"), i)).collect();
        let literals: SharedMap<Expr> = (0..4096)
            .map(|i| (format!("P{i}"), Expr::Literal(i.to_string())))
            .collect::<HashMap<_, _>>()
            .into();
        let mut dimensions = PackedDimensions {
            scope_types_complete: true,
            ..PackedDimensions::default()
        };
        dimensions.const_env.insert("inherited".into(), 99);
        dimensions
            .parameter_values
            .insert("inherited".into(), Expr::Literal("99".into()));
        let mut local = always_dimensions(&dimensions, &env, &literals);
        assert_eq!(local.const_env.identity(), env.identity());
        assert_eq!(local.parameter_values.identity(), literals.identity());
        assert!(!local.const_env.contains_key("inherited"));
        assert!(!local.parameter_values.contains_key("inherited"));
        assert!(local.scope_types_complete);
        local.const_env.insert("P0".into(), 7);
        local
            .parameter_values
            .insert("P0".into(), Expr::Literal("7".into()));
        assert_eq!(env["P0"], 0);
        assert_eq!(literals["P0"], Expr::Literal("0".into()));
        assert_eq!(dimensions.const_env["inherited"], 99);
    }
}
