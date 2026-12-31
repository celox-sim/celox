//! Module paths with an immediate combinational or edge-triggered driver.
//! Each input can have its own delay. With default error/reject limits
//! these drivers have full inertial behavior (30.7).
mod driver;
mod edge;
mod terminal;
use super::*;
use celox_sv_syntax::{DimensionKind, ExprKind, ModulePathCondition, TimingEdge};
use continuous_delays::{DriverPaths, PathChoices, PathDelay, PathInput, Paths};
use std::collections::{BTreeMap, BTreeSet};
use terminal::Terminal;

struct PathGroup<'a> {
    sources: BTreeSet<Terminal<'a>>,
    first_pair: (&'a str, &'a str),
    parallel: bool,
    condition: Condition,
    edge: Option<TimingEdge>,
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
    dimensions: &mut PackedDimensions,
    ports: &[Port],
    implicit_nets: &[String],
    instances: &[Instance],
    subroutines: &[Subroutine],
    initial: &[InitialProcess],
    signals: &mut Vec<Signal>,
    ff: &mut [FfProcess],
    processes: &mut Vec<CombProcess>,
) -> Converted<HashMap<usize, DriverPaths>> {
    if !validation::Facts::has_specify_blocks(tree) {
        return Ok(HashMap::default());
    }
    let native = tree.declarations();
    let mut groups = Vec::new();
    let mut pulse_limits = HashMap::default();
    let mut styles = HashMap::default();
    let mut cancellations = HashMap::default();
    let mut first_use = HashMap::default();
    let mut outputs: BTreeMap<&str, BTreeSet<(Terminal, usize)>> = BTreeMap::new();
    let mut guard_signals = None;
    let mut sdf_scale = None;
    let mut pending = tree.body_membership()?;
    while let Some(id) = pending.pop() {
        let block = match &native.body_item(id).kind {
            celox_sv_syntax::BodyItemKind::Specify(block)
                if !block.paths.is_empty()
                    || !block.pulse_controls.is_empty()
                    || block.declarations.iter().any(|id| {
                        native
                            .parameter_declaration(*id)
                            .parameters
                            .iter()
                            .any(|p| p.name.value().starts_with("PATHPULSE$"))
                    }) =>
            {
                block
            }
            celox_sv_syntax::BodyItemKind::Region(items) => {
                pending.extend(items);
                continue;
            }
            _ => continue,
        };
        let block_paths = parameters::specify_block_paths(block, tree, session, dimensions)?;
        for control in &block.pulse_controls {
            use celox_sv_syntax::PulseControl;
            let (map, setting, outputs, tokens) = match control {
                PulseControl::Style {
                    on_detect,
                    outputs,
                    tokens,
                } => (&mut styles, *on_detect, outputs, tokens),
                PulseControl::Cancellation {
                    show,
                    outputs,
                    tokens,
                } => (&mut cancellations, *show, outputs, tokens),
                _ => continue,
            };
            for output in outputs {
                let name = output.name.value();
                terminal::port(name, false, ports)?;
                if output.select.is_some() {
                    return Err(unsupported(
                        "pulse control on a selected module path output",
                    ));
                }
                if map.insert(name, (setting, tokens.start)).is_some() {
                    return Err(unsupported(
                        "repeated pulse control of the same kind for an output",
                    ));
                }
            }
        }
        for (name, limit) in block_paths.pulse_limits {
            let terminals = &name["PATHPULSE$".len()..];
            if !terminals.is_empty() {
                let Some((input, output)) = terminals.split_once('$') else {
                    return Err(AnalyzerError::Parse(format!(
                        "incomplete PATHPULSE$ terminal pair `{name}`"
                    )));
                };
                if output.contains('$') {
                    return Err(unsupported("PATHPULSE$ terminal names containing $"));
                }
                terminal::port(input, true, ports)?;
                terminal::port(output, false, ports)?;
            }
            if pulse_limits.insert(name, limit).is_some() {
                return Err(unsupported("duplicate PATHPULSE$ across specify blocks"));
            }
        }
        for (path, ticks) in block_paths.paths {
            let at = native.expression(path.delays[0]).tokens.start;
            for dst in &path.destinations {
                let first = first_use.entry(dst.name.value()).or_insert(at);
                *first = (*first).min(at);
            }
            if session.annotates_paths && sdf_scale.is_none() {
                let at = path.delays[0];
                let tick_fs = 10u64.pow((15 + timescales::tick_exponent(at, tree)?) as u32);
                let precision_fs = tick_fs * timescales::precision_divisor(at, tree)?
                    / timescales::precision_steps_per_tick(at, tree)?;
                sdf_scale = Some((precision_fs, tick_fs));
            }
            // Validate the description, but let the module logic itself
            // compute the value that propagates to the output (30.4.3).
            if let Some(data) = path.data_source {
                expression_types::type_of(tree, session, data, native, &block_paths.dimensions)?;
            }
            let sources = path
                .sources
                .iter()
                .map(|t| terminal::bind(t, true, ports, tree, session, &block_paths.dimensions))
                .collect::<Converted<BTreeSet<_>>>()?;
            for name in &path.destinations {
                let dest =
                    terminal::bind(name, false, ports, tree, session, &block_paths.dimensions)?;
                if path.parallel && (path.edge != TimingEdge::Any || path.data_source.is_some()) {
                    let scalar = match &name.select {
                        None => dimensions
                            .get(dest.name)
                            .is_some_and(|s| s.packed.is_empty()),
                        Some(d) => matches!(d.kind, DimensionKind::Index(_)),
                    };
                    if !scalar || dest.len() != 1 {
                        return Err(AnalyzerError::InvalidModulePathTerminal {
                            name: dest.name.into(),
                            reason: "parallel edge-sensitive paths require a scalar or bit-select destination",
                        });
                    }
                }
                if path.parallel && sources.first().unwrap().len() != dest.len() {
                    return Err(AnalyzerError::Parse(
                        "parallel module path terminals must have equal widths".into(),
                    ));
                }
                outputs
                    .entry(dest.name)
                    .or_default()
                    .insert((dest, groups.len()));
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
                first_pair: (
                    path.sources[0].name.value(),
                    path.destinations[0].name.value(),
                ),
                parallel: path.parallel,
                sources,
                condition,
                edge: (path.edge != TimingEdge::Any || path.data_source.is_some())
                    .then_some(path.edge),
                ticks,
            });
        }
    }
    let mut by_driver = HashMap::default();
    for (destination, incoming) in outputs {
        let setting = |declaration: &str, setting: Option<&(bool, usize)>| {
            let Some(&(enabled, at)) = setting else {
                return Ok(false);
            };
            if first_use.get(destination).is_some_and(|&first| at > first) {
                return Err(AnalyzerError::Parse(format!(
                    "{declaration} for `{destination}` must precede its module path declaration"
                )));
            }
            Ok(enabled)
        };
        let on_detect = setting("pulse style", styles.get(destination))?;
        let show = setting(
            "pulse cancellation declaration",
            cancellations.get(destination),
        )?;
        // 30.7.1: the first pair in source order (not the sorted set)
        // selects one override for the entire multiple path declaration.
        let pulse_limit = if pulse_limits.is_empty() {
            None
        } else {
            let mut limits = incoming.iter().map(|&(_, index)| {
                let (input, output) = groups[index].first_pair;
                pulse_limits
                    .get(&format!("PATHPULSE${input}${output}"))
                    .or_else(|| pulse_limits.get("PATHPULSE$"))
                    .copied()
            });
            let first = limits.next().flatten();
            if limits.any(|limit| limit != first) {
                return Err(unsupported(
                    "different PATHPULSE$ limits for the same destination",
                ));
            }
            first
        };
        let mut sources = HashSet::default();
        let mut edges = Vec::new();
        for &(_, index) in &incoming {
            let group = &groups[index];
            for source in &group.sources {
                sources.insert(source.name);
                if let Some(edge) = group.edge {
                    edges.push((source.name.to_owned(), edge));
                }
            }
        }
        let drives = |p: &CombProcess| p.assignments.iter().any(|a| a.lhs.name() == destination);
        // A path on an undriven port is legal. It cannot generate a transition.
        let edge_driven = !edges.is_empty()
            && !processes.iter().any(drives)
            && ff
                .iter()
                .any(|p| procedural_forces::assigns(&p.body, destination, subroutines, false));
        if edge_driven {
            edge::prepare(
                destination,
                &edges,
                ports,
                subroutines,
                initial,
                dimensions,
                signals,
                ff,
                processes,
            )?;
        }
        // Hierarchy link directions are established later. A connected port
        // could act as an additional driver of the path destination.
        if driver::connected(instances, destination) {
            return Err(unsupported(
                "module path destination in an instance connection",
            ));
        }
        for body in initial
            .iter()
            .map(|p| &p.body)
            .chain(ff.iter().map(|p| &p.body))
            .chain(processes.iter().filter(|p| !drives(p)).map(|p| &p.body))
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
        let mut driven = BTreeSet::new();
        let port = incoming.first().unwrap().0;
        for (index, driver) in processes.iter().enumerate().filter(|(_, p)| drives(p)) {
            let [
                Stmt::Assign {
                    lhs,
                    rhs,
                    nonblocking: false,
                },
            ] = driver.body.as_slice()
            else {
                return Err(unsupported(
                    "module path destination without a single continuous assignment",
                ));
            };
            if driver.kind != CombProcessKind::ContinuousAssign
                || lhs.name() != destination
                || driver.condition.is_some()
            {
                return Err(unsupported(
                    "module path destination without an unconditional continuous driver",
                ));
            }
            let range = terminal::driver_range(lhs, port, tree, dimensions)?;
            if !range.clone().all(|bit| driven.insert(bit)) {
                return Err(unsupported(
                    "module path destination with overlapping drivers",
                ));
            }
            if !incoming
                .iter()
                .any(|(d, _)| d.start < range.end && range.start < d.end)
            {
                continue;
            }
            if driver.delay.is_some() || driver.net_delay || driver.delay_initial.is_some() {
                return Err(unsupported(
                    "module path combined with a distributed driver delay",
                ));
            }
            let covered = edge_driven
                || driver::validate(
                    rhs,
                    &sources,
                    &edges,
                    ports,
                    subroutines,
                    initial,
                    ff,
                    processes,
                    instances,
                )?;
            let paths = range
                .map(|bit| {
                    let mut path = per_bit(bit, &incoming, &groups, port, sdf_scale, covered)?;
                    if let Some(path) = &mut path {
                        if let Some(limit) = pulse_limit {
                            path.set_pulse_limit(limit, on_detect)?;
                        } else if show && (on_detect || path.uniform().is_none()) {
                            // A uniform delay cannot reverse two edges, but a
                            // #0 pulse can put both at the same deadline. Only
                            // on-detect shows X for this tie (Figure 30-9).
                            path.show_cancelled = Some(on_detect);
                        }
                    }
                    Ok(path)
                })
                .collect::<Converted<_>>()?;
            by_driver.insert(index, paths);
        }
    }
    Ok(by_driver)
}

/// Group overlapping source ranges before choosing delays. Full connections
/// can share a change detector across inputs with the same paths (30.4.5)
/// unless SDF can change the delay of a single connection at run time.
fn per_bit(
    bit: usize,
    incoming: &BTreeSet<(Terminal<'_>, usize)>,
    groups: &[PathGroup<'_>],
    destination: Terminal<'_>,
    sdf_scale: Option<(u64, u64)>,
    mut covered: bool,
) -> Converted<Option<Paths>> {
    let mut boundaries = BTreeMap::<_, BTreeSet<_>>::new();
    let mut inputs = Vec::new();
    for &(dest, index) in incoming {
        // A different part of the output can have different source ports.
        covered &= dest.width == 1;
        if !(dest.start..dest.end).contains(&bit) {
            continue;
        }
        let group = &groups[index];
        for &source in &group.sources {
            let range = if matches!(
                group.edge,
                Some(TimingEdge::Pos | TimingEdge::Neg | TimingEdge::Both)
            ) {
                // Edge detection on a vector uses its least significant
                // bit, even with a full connection (30.4.3).
                source.slice(source.start, source.start + 1)
            } else if group.parallel {
                let offset = source.start + (bit - dest.start);
                source.slice(offset, offset + 1)
            } else {
                source
            };
            covered &= range.len() == range.width;
            let cuts = boundaries.entry(range.name).or_default();
            if sdf_scale.is_some() && range.sdf_index(range.start).is_some() {
                // Each addressable input can be annotated independently
                // for this destination bit, including on a full path.
                cuts.extend(range.start..=range.end);
            } else {
                cuts.extend([range.start, range.end]);
            }
            inputs.push((range, index));
        }
    }
    if inputs.is_empty() {
        return Ok(None);
    }
    let mut paths = BTreeMap::<_, BTreeSet<_>>::new();
    for (source, index) in inputs {
        let mut start = source.start;
        for &end in boundaries[source.name].range(source.start + 1..=source.end) {
            paths
                .entry((source.slice(start, end), groups[index].edge))
                .or_default()
                .insert(index);
            start = end;
        }
    }
    let paths = paths
        .into_iter()
        .map(|((source, _), indices)| {
            let groups = indices.into_iter().map(|i| &groups[i]).collect();
            Ok((
                source.input(),
                choices(source.name, destination.name, groups)?,
            ))
        })
        .collect::<Converted<Vec<_>>>()?;
    Ok(Some(Paths::new(
        paths,
        destination.name,
        destination.sdf_index(bit),
        sdf_scale,
        covered,
    )))
}

fn choices(source: &str, destination: &str, groups: Vec<&PathGroup<'_>>) -> Converted<PathChoices> {
    let mut choices = PathChoices {
        edge: groups[0].edge,
        ..PathChoices::default()
    };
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
