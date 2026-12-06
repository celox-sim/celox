//! Simple module paths with the same transition delays for every source of an output.
//! With an immediate combinational driver whose inputs all have the same
//! path delay to the output, every active path selects that delay (30.5.3).
//! Default error/reject limits then give the scalar driver full inertial
//! behavior (30.7). Other sources or distributed delays break this equivalence.
use super::*;

pub(super) fn collect(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dimensions: &PackedDimensions,
    ports: &[Port],
    instances: &[Instance],
    subroutines: &[Subroutine],
    initial: &[InitialProcess],
    ff: &[FfProcess],
    processes: &[CombProcess],
) -> Converted<HashMap<usize, continuous_delays::PathDelay>> {
    if !validation::Facts::has_specify_blocks(tree) {
        return Ok(HashMap::default());
    }
    let native = tree.declarations();
    let mut outputs: std::collections::BTreeMap<
        &str,
        (continuous_delays::PathDelay, HashSet<&str>),
    > = Default::default();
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
        for (path, ticks) in parameters::specify_block_paths(block, tree, session, dimensions)? {
            let source = terminal(&path.source, true, ports, tree, dimensions)?;
            let destination = terminal(&path.destination, false, ports, tree, dimensions)?;
            let (delay, sources) = outputs
                .entry(destination)
                .or_insert_with(|| (ticks.clone(), HashSet::default()));
            if *delay != ticks {
                return Err(unsupported(
                    "module paths with unequal delays to the same output",
                ));
            }
            sources.insert(source);
        }
    }
    let mut by_driver = HashMap::default();
    for (destination, (ticks, sources)) in outputs {
        let mut drivers = processes.iter().enumerate().filter(|(_, process)| {
            process
                .assignments
                .iter()
                .any(|a| a.lhs.name() == destination)
        });
        let Some((index, driver)) = drivers.next() else {
            return Err(unsupported(
                "module path destination without a direct continuous driver",
            ));
        };
        if drivers.next().is_some() {
            return Err(unsupported(
                "module path destination with multiple drivers or a net delay",
            ));
        }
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
                    .filter(|(i, _)| *i != index)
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
        by_driver.insert(index, ticks);
    }
    Ok(by_driver)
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
