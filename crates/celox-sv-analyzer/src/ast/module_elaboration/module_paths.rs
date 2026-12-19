//! Scalar simple module paths driven directly by one combinational assignment.
//! With an immediate combinational driver whose inputs all have the same
//! path delay to the output, every active path selects that delay (30.5.3).
//! Default error/reject limits then give the scalar driver full inertial
//! behavior (30.7). Other sources or distributed delays break this equivalence.
use super::*;
use celox_sv_syntax::{DimensionKind, ExprKind, ModulePathCondition};
use continuous_delays::{PathChoices, PathDelay};
use std::collections::{BTreeMap, BTreeSet};

struct PathGroup<'a> {
    sources: BTreeSet<&'a str>,
    condition: Condition,
    ticks: PathDelay,
}

enum Condition {
    Unconditional,
    If(Expr),
    IfNone,
}

pub(super) fn collect(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dimensions: &PackedDimensions,
    ports: &[Port],
    implicit_nets: &[String],
    instances: &[Instance],
    subroutines: &[Subroutine],
    initial: &[InitialProcess],
    ff: &[FfProcess],
    processes: &[CombProcess],
) -> Converted<HashMap<usize, PathChoices>> {
    if !validation::Facts::has_specify_blocks(tree) {
        return Ok(HashMap::default());
    }
    let native = tree.declarations();
    let mut groups = Vec::new();
    let mut outputs: BTreeMap<&str, BTreeSet<usize>> = BTreeMap::new();
    let mut guard_signals = None;
    let mut pending = tree.body_membership()?;
    while let Some(id) = pending.pop() {
        let block = match &native.body_item(id).kind {
            celox_sv_syntax::BodyItemKind::Specify(block) if !block.paths.is_empty() => block,
            celox_sv_syntax::BodyItemKind::Region(items) => {
                pending.extend(items);
                continue;
            }
            _ => continue,
        };
        let block_paths = parameters::specify_block_paths(block, tree, session, dimensions)?;
        for (path, ticks) in block_paths.paths {
            let sources = path
                .sources
                .iter()
                .map(|name| terminal(name, true, ports, tree, dimensions))
                .collect::<Converted<_>>()?;
            for name in &path.destinations {
                let destination = terminal(name, false, ports, tree, dimensions)?;
                outputs.entry(destination).or_default().insert(groups.len());
            }
            let condition = match path.condition {
                ModulePathCondition::If(id) => Condition::If(bind_guard(
                    id,
                    &block_paths.specparam_ends,
                    guard_signals
                        .get_or_insert_with(|| guard_signal_names(tree, ports, implicit_nets)),
                    tree,
                    session,
                    &block_paths.dimensions,
                )?),
                ModulePathCondition::Unconditional => Condition::Unconditional,
                ModulePathCondition::IfNone => Condition::IfNone,
            };
            groups.push(PathGroup {
                sources,
                condition,
                ticks,
            });
        }
    }
    let mut by_driver = HashMap::default();
    for (destination, incoming) in outputs {
        // Full paths connect every input to every output (30.4.6). Expand
        // only the current output, sharing the bound guards and delay tables.
        let mut paths = BTreeMap::<_, Vec<_>>::new();
        for index in incoming {
            let group = &groups[index];
            for &source in &group.sources {
                paths.entry(source).or_default().push(group);
            }
        }
        let sources: HashSet<_> = paths.keys().copied().collect();
        let mut paths = paths
            .into_iter()
            .map(|(source, groups)| choices(source, destination, groups));
        let ticks = paths.next().expect("at least one declared path")?;
        // The most recent source, or any tie between sources, selects
        // the same delay if every source has the same choices (30.5.3).
        // Guards are unique per source above, and their order is immaterial.
        for other in paths {
            let other = other?;
            if ticks.conditions.is_empty() && other.conditions.is_empty() {
                // Without conditions, ifnone is unconditional (30.4.4.4).
                if ticks.unconditional.as_ref().or(ticks.ifnone.as_ref())
                    != other.unconditional.as_ref().or(other.ifnone.as_ref())
                {
                    return Err(unsupported(
                        "module paths with unequal delays to the same output",
                    ));
                }
            } else if ticks.unconditional != other.unconditional
                || ticks.ifnone != other.ifnone
                || ticks.conditions.len() != other.conditions.len()
                || !ticks
                    .conditions
                    .iter()
                    .all(|pair| other.conditions.contains(pair))
            {
                return Err(unsupported(
                    "conditional module paths from multiple sources with different guards or delays",
                ));
            }
        }
        let mut drivers = processes.iter().enumerate().filter(|(_, process)| {
            process
                .assignments
                .iter()
                .any(|a| a.lhs.name() == destination)
        });
        let direct = drivers.next();
        if drivers.next().is_some() {
            return Err(unsupported(
                "module path destination with multiple drivers or a net delay",
            ));
        }
        // Hierarchy link directions are established later. A connected port
        // could act as an additional driver of the path destination.
        if instances
            .iter()
            .flat_map(|instance| &instance.port_connections)
            .any(|c| {
                let mut connected = false;
                let mut consider = |expr: &Expr| {
                    procedural_assigns::reads(expr, &mut |name| connected |= name == destination);
                };
                if let Some(actual) = c.actual_expr() {
                    consider(actual);
                }
                if let Some(pattern) = c.bound_pattern() {
                    pattern.expressions(&mut consider);
                }
                connected
            })
        {
            return Err(unsupported(
                "module path destination in an instance connection",
            ));
        }
        for body in initial
            .iter()
            .map(|p| &p.body)
            .chain(ff.iter().map(|p| &p.body))
            .chain(
                processes
                    .iter()
                    .enumerate()
                    .filter(|(i, _)| Some(*i) != direct.map(|(index, _)| index))
                    .map(|(_, p)| &p.body),
            )
        {
            let mut writes = false;
            for stmt in body {
                stmt.visit(
                    &mut |_| {},
                    &mut |lhs| writes |= lhs.name() == destination,
                    &mut |_| {},
                );
            }
            if writes || procedural_forces::assigns(body, destination, subroutines, false) {
                return Err(unsupported(
                    "module path destination with a procedural or additional driver",
                ));
            }
        }
        let Some((index, driver)) = direct else {
            // No instance, procedural or continuous driver can change
            // this output. A specify path delays transitions, it never
            // generates one (30.4, 30.5.3).
            continue;
        };
        let [
            Stmt::Assign {
                lhs: LValue::Ident(name),
                rhs,
                nonblocking: false,
            },
        ] = driver.body.as_slice()
        else {
            return Err(unsupported(
                "module path destination without a whole continuous assignment",
            ));
        };
        if driver.kind != CombProcessKind::ContinuousAssign
            || name != destination
            || driver.condition.is_some()
        {
            return Err(unsupported(
                "module path destination without an unconditional continuous driver",
            ));
        }
        if driver.delay.is_some() || driver.net_delay || driver.delay_initial.is_some() {
            return Err(unsupported(
                "module path combined with a distributed driver delay",
            ));
        }
        let mut dependencies = HashSet::default();
        procedural_assigns::reads(rhs, &mut |name| {
            dependencies.insert(name.to_owned());
        });
        let mut uncovered = dependencies.is_empty()
            || dependencies
                .iter()
                .any(|name| !sources.contains(name.as_str()));
        lifetimes::visit_calls(rhs, &mut |_, _| uncovered = true);
        if uncovered {
            return Err(unsupported(
                "module path output driver with inputs outside its declared paths or a function call",
            ));
        }
        by_driver.insert(index, ticks);
    }
    Ok(by_driver)
}

fn choices(source: &str, destination: &str, groups: Vec<&PathGroup<'_>>) -> Converted<PathChoices> {
    let mut choices = PathChoices::default();
    for group in groups {
        match &group.condition {
            Condition::If(guard) => {
                if choices
                    .conditions
                    .iter()
                    .any(|(previous, _)| previous == guard)
                {
                    return Err(unsupported("module path with a repeated condition"));
                }
                choices
                    .conditions
                    .push((guard.clone(), group.ticks.clone()));
            }
            Condition::Unconditional | Condition::IfNone => {
                let slot = if matches!(group.condition, Condition::IfNone) {
                    &mut choices.ifnone
                } else {
                    &mut choices.unconditional
                };
                // These paths have the same source, destination and
                // activation condition. They always compete (30.5.3).
                if let Some(previous) = slot {
                    previous.minimize(&group.ticks);
                } else {
                    *slot = Some(group.ticks.clone());
                }
                if choices.ifnone.is_some() && choices.unconditional.is_some() {
                    return Err(AnalyzerError::Parse(format!(
                        "both ifnone and unconditional paths from {source} to {destination}"
                    )));
                }
            }
        }
    }
    Ok(choices)
}

fn guard_signal_names(
    tree: &AnalysisContext<'_>,
    ports: &[Port],
    implicit_nets: &[String],
) -> HashSet<String> {
    // Only declarations in this module and its eligible ports can supply
    // signal operands (30.4.4.1). An imported package variable cannot.
    let mut names: HashSet<_> = validation::element_variables(tree).into_keys().collect();
    names.extend(implicit_nets.iter().cloned());
    for port in ports {
        if port.expression.is_none()
            && matches!(port.direction, PortDirection::Input | PortDirection::Inout)
        {
            names.insert(port.name().to_owned());
        } else {
            names.remove(port.name());
        }
    }
    names
}

/// Validate the supported Table 30-1 operands and operators before binding
/// the expression at its own width (30.4.4.1).
fn bind_guard(
    id: celox_sv_syntax::ExprId,
    specparam_ends: &HashMap<String, usize>,
    signals: &HashSet<String>,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dimensions: &PackedDimensions,
) -> Converted<Expr> {
    let native = tree.declarations();
    let expressions = tree
        .spans()
        .expressions
        .within(&[native.expression(id).tokens]);
    validation::validate_zero_replications(&expressions, tree, session, dimensions)?;
    let mut literals = HashMap::default();
    for node in expressions {
        let supported = match &native.expression(node).kind {
            ExprKind::Name(name) => {
                if let Some(&end) = specparam_ends.get(name.value()) {
                    if native.expression(node).tokens.start < end {
                        return Err(AnalyzerError::InvalidSpecparamUse {
                            name: name.value().to_owned(),
                            reason: "referenced before its declaration",
                        });
                    }
                    let key = instances::normalize_identifier(&name.spelling);
                    if let Some(value) = integral_specparam_literal(&key, dimensions) {
                        literals.insert(key, value);
                        true
                    } else {
                        false
                    }
                } else {
                    let key = instances::normalize_identifier(&name.spelling);
                    signals.contains(&key) && {
                        let ty =
                            expression_types::type_of(tree, session, node, native, dimensions)?;
                        session.types.is_integral(ty)
                    }
                }
            }
            ExprKind::Literal(value) => crate::typecheck::parse_integral_literal(value).is_some(),
            ExprKind::Unary {
                operator,
                postfix: false,
                ..
            } => matches!(
                &**operator,
                "~" | "!" | "&" | "~&" | "|" | "~|" | "^" | "^~" | "~^"
            ),
            ExprKind::Binary { operator, .. } => matches!(
                &**operator,
                "&" | "|" | "^" | "^~" | "~^" | "==" | "!=" | "&&" | "||"
            ),
            ExprKind::Select {
                expression,
                dimension,
            } => {
                // The selected name and any indices are checked by this same walk.
                matches!(
                    native.expression(*expression).kind,
                    ExprKind::Name(_) | ExprKind::Select { .. }
                ) && matches!(
                    dimension.kind,
                    DimensionKind::Index(_)
                        | DimensionKind::Range { .. }
                        | DimensionKind::Indexed { .. }
                )
            }
            ExprKind::Replication { count, .. } => {
                constant_binding::bind(*count, tree, session, dimensions)?
                    .and_then(|count| {
                        eval_ast_const_expr(&tree.functions, &count, &dimensions.const_env)
                    })
                    .is_some_and(|count| count >= 0)
            }
            ExprKind::Group(_) | ExprKind::Conditional { .. } | ExprKind::Concatenation(_) => true,
            _ => false,
        };
        if !supported {
            return Err(unsupported(
                "conditional module path guard requires integral input or inout ports, local nets or variables, integral specparams, integer literals and supported Table 30-1 operators",
            ));
        }
    }
    let value = expression_binding::bind_value(id, native, tree, session, dimensions, None)?;
    let value = if literals.is_empty() {
        value
    } else {
        substitute_expr_constants_with_parameter_literals(
            tree,
            session,
            value,
            &ConstEnv::default(),
            &literals,
        )
    };
    // A vector contributes its LSB, and X and Z both enable the path.
    Ok(Expr::Binary {
        left: Box::new(Expr::Resize {
            expr: Box::new(value),
            width: 1,
            signed: false,
        }),
        op: BinaryOp::NeCase,
        right: Box::new(Expr::Literal("1'b0".into())),
    })
}

/// Numeric specparams carry their type separately. Wide and four-state
/// constants retain a typed literal, including their unknown bits.
fn integral_specparam_literal(name: &str, dimensions: &PackedDimensions) -> Option<Expr> {
    if let Some(value) = dimensions.parameter_values.get(name) {
        return match value {
            Expr::Literal(text) if crate::typecheck::parse_integral_literal(text).is_some() => {
                Some(value.clone())
            }
            _ => None,
        };
    }
    let value = *dimensions.const_env.get(name)?;
    let ty = parameter_type_from_const_env(&dimensions.const_env, name)?;
    Some(Expr::Literal(format_typed_parameter_literal(
        value, ty.width, ty.signed,
    )))
}

/// Resolve the authored identifier to the same canonical name as its port
/// declaration and its continuous driver (IEEE 1800-2023 5.6.1).
fn terminal<'a>(
    ident: &celox_sv_syntax::Name,
    input: bool,
    ports: &'a [Port],
    tree: &AnalysisContext<'_>,
    dimensions: &PackedDimensions,
) -> Converted<&'a str> {
    let spelling = instances::normalize_identifier(&ident.spelling);
    let name = spelling.as_str();
    let invalid = |reason| AnalyzerError::InvalidModulePathTerminal {
        name: name.into(),
        reason,
    };
    let port = ports
        .iter()
        .find(|port| port.name() == name)
        .ok_or_else(|| invalid("does not name a module port"))?;
    if port.direction == PortDirection::Inout || port.expression.is_some() {
        return Err(unsupported(
            "module path with an inout or port-expression terminal",
        ));
    }
    if input && (port.direction != PortDirection::Input || !port.is_net) {
        return Err(invalid("source must be an input net"));
    }
    if !input && port.direction != PortDirection::Output {
        return Err(invalid("destination must be an output"));
    }
    if !dimensions.get(name).is_some_and(|shape| {
        shape.packed.is_empty()
            && shape.unpacked.is_empty()
            && !shape.real
            && !shape.string
            && shape.container().is_none()
            && lvalue_expr_type(&tree.functions, &LValue::Ident(name.into()), dimensions)
                .is_some_and(|ty| ty.width == 1)
    }) {
        return Err(unsupported("module path with a nonscalar terminal"));
    }
    Ok(port.name())
}
