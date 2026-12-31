//! Bidirectional switch networks (IEEE 1800-2023 4.9.5, 28.8).
//! Resolve the original continuous drivers at each terminal, without feeding
//! the visible value of either terminal back into the other.
use super::*;
use crate::ir::DriveStrength;
mod strength;

#[derive(Clone, PartialEq, Eq, Hash)]
struct Terminal {
    name: String,
    index: i128,
}

pub(super) struct Switch {
    terminals: [Terminal; 2],
    resistive: bool,
    enable: Option<Expr>,
    delay: Option<continuous_delays::PropagationDelay>,
}

impl Switch {
    pub(super) fn sample_feedback(&mut self, sample: &mut impl FnMut(&str) -> Option<String>) {
        if self.delay.is_some() {
            return;
        }
        let Some(enable) = self.enable.as_mut() else {
            return;
        };
        let mut value = enable;
        while let Expr::Select { expr, .. } | Expr::Resize { expr, .. } | Expr::Unary { expr, .. } =
            value
        {
            value = expr;
        }
        if let Expr::Ident(name) = value
            && self.terminals.iter().any(|t| t.name == *name)
            && let Some(previous) = sample(name)
        {
            *name = previous;
        }
    }
}

fn bounds(
    lhs: &LValue,
    tree: &AnalysisContext<'_>,
    dims: &PackedDimensions,
) -> Converted<(i128, i128)> {
    let name = lhs.name();
    let shape = dims
        .get(name)
        .ok_or_else(|| unsupported("bidirectional switch terminal shape"))?;
    let value = |expr: &ConstExpr| {
        eval_ast_const_expr(&tree.functions, expr, &dims.const_env).ok_or_else(|| {
            unsupported("nonconstant bidirectional switch terminal or driver select")
        })
    };
    if !shape.unpacked.is_empty()
        || shape.packed.len() > 1
        || shape.real
        || shape.string
        || shape.container().is_some()
    {
        return Err(unsupported(
            "bidirectional switch terminal on a non-vector net",
        ));
    }
    match lhs {
        LValue::Ident(_) => match shape.packed.first() {
            Some(range) => Ok((value(&range.left)?, value(&range.right)?)),
            None => Ok((0, 0)),
        },
        LValue::Select { msb, lsb, .. } => Ok((value(msb)?, value(lsb)?)),
        _ => Err(unsupported("bidirectional switch terminal or driver")),
    }
}

fn at(left: i128, right: i128, bit: usize) -> i128 {
    if left >= right {
        right + bit as i128
    } else {
        right - bit as i128
    }
}

fn bit_expr(expr: Expr, offset: usize) -> Expr {
    Expr::Select {
        expr: Box::new(expr),
        msb: ConstExpr::Literal(offset.to_string()),
        lsb: ConstExpr::Literal(offset.to_string()),
        signed: false,
    }
}

impl Terminal {
    fn lvalue(&self) -> LValue {
        LValue::Select {
            name: self.name.clone(),
            msb: ConstExpr::Literal(self.index.to_string()),
            lsb: ConstExpr::Literal(self.index.to_string()),
            signed: false,
            array_slice_width: None,
            array_slice_reversed: false,
            window: None,
            is_2state: false,
        }
    }
}

pub(super) fn collect(
    gate: &celox_sv_syntax::LogicGate,
    item: &generate::Item,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dims: &PackedDimensions,
    literals: &HashMap<String, Expr>,
    switches: &mut Vec<Switch>,
) -> Converted<()> {
    let mut delay = gate
        .delay
        .as_ref()
        .map(|delay| continuous_delays::ticks(delay, tree, session, dims))
        .transpose()?;
    if let Some(delay) = &mut delay {
        delay.qualify(item);
    }
    for instance in &gate.instances {
        let count = comb_process::gate_instance_count(instance, tree, session, dims)?;
        let mut terminals = Vec::new();
        for &id in &instance.terminals[..2] {
            let lhs = expression_binding::net_lvalue(id, tree.declarations(), tree, session, dims)?;
            let lhs = constants::substitute_lvalue_constants(lhs, &item.env, literals);
            let (left, right) = bounds(&lhs, tree, dims)?;
            let (hi, lo) = bounds(&LValue::Ident(lhs.name().to_owned()), tree, dims)?;
            if [left, right]
                .iter()
                .any(|&index| index < hi.min(lo) || index > hi.max(lo))
            {
                return Err(unsupported("out-of-bounds bidirectional switch terminal"));
            }
            if left != right && left.abs_diff(right) != (count - 1) as u128 {
                return Err(comb_process::gate_width_error(
                    gate,
                    count,
                    usize::try_from(left.abs_diff(right))
                        .ok()
                        .and_then(|n| n.checked_add(1)),
                ));
            }
            terminals.push((item.name(lhs.name()), left, right));
        }
        let control = if let Some(&id) = instance.terminals.get(2) {
            let expr = expression_binding::value(id, tree.declarations(), tree, session, dims)?;
            let width = expr_static_width(tree, &expr, dims);
            if width != Some(1) && width != Some(count) {
                return Err(comb_process::gate_width_error(gate, count, width));
            }
            let mut expr = constants::substitute_expr_constants_with_parameter_literals(
                tree, session, expr, &item.env, literals,
            );
            item.expr(&mut expr);
            Some((expr, width))
        } else {
            None
        };
        instances::reserve_instances(switches, count)?;
        for bit in 0..count {
            let endpoint = |(name, left, right): &(String, i128, i128)| Terminal {
                name: name.clone(),
                index: at(*left, *right, if left == right { 0 } else { bit }),
            };
            let enable = control.as_ref().map(|(expr, width)| {
                let expr = if *width == Some(1) {
                    expr.clone()
                } else {
                    bit_expr(
                        Expr::Resize {
                            expr: Box::new(expr.clone()),
                            width: count,
                            signed: false,
                        },
                        bit,
                    )
                };
                if gate.kind.ends_with('0') {
                    Expr::Unary {
                        op: UnaryOp::BitNot,
                        expr: Box::new(expr),
                    }
                } else {
                    expr
                }
            });
            switches.push(Switch {
                terminals: [endpoint(&terminals[0]), endpoint(&terminals[1])],
                resistive: gate.kind.starts_with('r'),
                enable,
                delay: delay.clone(),
            });
        }
    }
    Ok(())
}

struct Circuit<'a> {
    signals: &'a mut Vec<Signal>,
    dims: &'a mut PackedDimensions,
    processes: Vec<CombProcess>,
    serial: usize,
}

impl Circuit<'_> {
    fn wire(&mut self, width: usize) -> String {
        let name = loop {
            let name = format!("%pass_switch{}", self.serial);
            self.serial += 1;
            if self.dims.get(&name).is_none() {
                break name;
            }
        };
        self.named_wire(name, width)
    }

    fn named_wire(&mut self, name: String, width: usize) -> String {
        let ty = procedural::vector_type(width, false);
        self.dims
            .insert(name.clone(), procedural::dimensions_from_type(&ty));
        self.signals.push(Signal::new_net(name.clone(), ty));
        name
    }

    fn drive(&mut self, lhs: LValue, rhs: Expr, strength: Option<DriveStrength>) {
        let mut process = CombProcess::new(
            CombProcessKind::ContinuousAssign,
            None,
            vec![Assignment::new(lhs, rhs)],
        );
        process.drive_strength = strength;
        self.processes.push(process);
    }
}

fn mux(condition: Expr, then_expr: Expr, else_expr: Expr) -> Expr {
    Expr::Mux {
        condition: Box::new(condition),
        then_expr: Box::new(then_expr),
        else_expr: Box::new(else_expr),
    }
}

/// Switches merge possible network states (IEEE 1800-2023 4.9.5, 28.7–9).
/// Unlike the conditional operator, two floating outcomes still float.
pub(super) fn switch_value(enable: Expr, on: Expr, off: Expr) -> Expr {
    mux(
        compare(on.clone(), BinaryOp::EqCase, off.clone()),
        off.clone(),
        mux(enable, on, off),
    )
}

fn compare(left: Expr, op: BinaryOp, right: Expr) -> Expr {
    Expr::Binary {
        left: Box::new(left),
        op,
        right: Box::new(right),
    }
}

fn literal(text: &str) -> Expr {
    Expr::Literal(text.to_owned())
}

fn encoded(low: u8, high: u8) -> Expr {
    Expr::Literal(format!("8'd{}", (high << 4) | low))
}

/// Encode a scalar driver on the strength continuum (28.12). The
/// expression must be safe to read more than once.
pub fn driven(value: &Expr, strength: DriveStrength) -> Expr {
    let (lo, hi) = (7 - strength.zero, 8 + strength.one);
    let eq = |v: &str| compare(value.clone(), BinaryOp::EqCase, literal(v));
    mux(
        eq("1'b0"),
        encoded(lo, lo),
        mux(
            eq("1'b1"),
            encoded(hi, hi),
            mux(eq("1'bz"), encoded(7, 8), encoded(lo, hi)),
        ),
    )
}

fn field(range: &Expr, high: bool) -> Expr {
    let (msb, lsb) = if high { ("7", "4") } else { ("3", "0") };
    Expr::Select {
        expr: Box::new(range.clone()),
        msb: ConstExpr::Literal(msb.into()),
        lsb: ConstExpr::Literal(lsb.into()),
        signed: false,
    }
}

fn decode(range: Expr) -> Expr {
    let (low, high) = (field(&range, false), field(&range, true));
    let zero = compare(high.clone(), BinaryOp::Lt, literal("4'd7"));
    let one = compare(low.clone(), BinaryOp::Gt, literal("4'd8"));
    let z = compare(
        compare(low, BinaryOp::Ge, literal("4'd7")),
        BinaryOp::BitAnd,
        compare(high, BinaryOp::Le, literal("4'd8")),
    );
    mux(
        zero,
        literal("1'b0"),
        mux(
            one,
            literal("1'b1"),
            mux(z, literal("1'bz"), literal("1'bx")),
        ),
    )
}

impl Circuit<'_> {
    fn value(&mut self, width: usize, value: Expr) -> Expr {
        let name = self.wire(width);
        self.drive(LValue::Ident(name.clone()), value, None);
        Expr::Ident(name)
    }
    fn combine(&mut self, left: Option<Expr>, right: Option<Expr>) -> Option<Expr> {
        match (left, right) {
            (Some(left), Some(right)) if left != right => Some(self.value(
                8,
                strength_call(SystemFunction::ResolveStrength, vec![left, right]),
            )),
            (Some(left), _) => Some(left),
            (_, right) => right,
        }
    }

    fn pass(&mut self, range: Expr, resistive: bool) -> Expr {
        self.value(
            8,
            strength_call(SystemFunction::PassStrength { resistive }, vec![range]),
        )
    }
}

/// Pass a resolved strength through a MOS switch, merging both
/// possibilities for an uncertain enable (28.7, 28.9, 28.13, 28.14).
pub fn mos_strength(enable: Expr, data: Expr, resistive: bool) -> Expr {
    let passed = strength_call(SystemFunction::PassStrength { resistive }, vec![data]);
    strength::select(enable, passed, encoded(7, 8))
}

fn strength_call(function: SystemFunction, args: Vec<Expr>) -> Expr {
    Expr::Call {
        callee: Callee::System(function),
        args: args.into_iter().map(Some).collect(),
        arg_order: Vec::new(),
    }
}

type Edge = (usize, bool, Option<usize>);

/// Solve inward from each terminal. A branch delivers its resolved strength
/// before the switch attenuates it; a strong local driver can thus suppress
/// a weak one even if both would be weakened to the same outgoing strength.
/// Each path ends on revisiting a terminal. Trees share each directed message.
fn solve(
    circuit: &mut Circuit<'_>,
    graph: &[Vec<Edge>],
    locals: &[Option<Expr>],
    state: usize,
    budget: &mut usize,
) -> Converted<Vec<Expr>> {
    struct Branch {
        node: usize,
        parent: usize,
        resistive: bool,
        edge: usize,
        value: Option<Expr>,
    }
    let tree = graph.iter().map(Vec::len).sum::<usize>() / 2 < graph.len();
    let mut messages = HashMap::default();
    let mut solutions = Vec::new();
    let mut visited = vec![false; graph.len()];
    for start in 0..graph.len() {
        visited[start] = true;
        let mut stack = vec![Branch {
            node: start,
            parent: usize::MAX,
            resistive: false,
            edge: 0,
            value: locals[start].clone(),
        }];
        while let Some(branch) = stack.last_mut() {
            let node = branch.node;
            if let Some(&(next, resistive, control)) = graph[node].get(branch.edge) {
                branch.edge += 1;
                if visited[next] || control.is_some_and(|bit| state & (1 << bit) == 0) {
                    continue;
                }
                if tree && let Some(value) = messages.get(&(next, node)).cloned() {
                    branch.value = circuit.combine(branch.value.take(), value);
                    continue;
                }
                *budget = budget.checked_sub(1).ok_or_else(|| {
                    unsupported(
                        "bidirectional switch network exceeds the topology elaboration limit",
                    )
                })?;
                visited[next] = true;
                stack.push(Branch {
                    node: next,
                    parent: node,
                    resistive,
                    edge: 0,
                    value: locals[next].clone(),
                });
            } else {
                let finished = stack.pop().unwrap();
                visited[node] = false;
                if let Some(parent) = stack.last_mut() {
                    let value = finished.value.map(|v| circuit.pass(v, finished.resistive));
                    if tree {
                        messages.insert((node, finished.parent), value.clone());
                    }
                    parent.value = circuit.combine(parent.value.take(), value);
                } else {
                    solutions.push(finished.value.unwrap_or_else(|| encoded(7, 8)));
                }
            }
        }
    }
    Ok(solutions)
}

pub(super) fn lower(
    switches: Vec<Switch>,
    tree: &AnalysisContext<'_>,
    dims: &mut PackedDimensions,
    ports: &mut [Port],
    instances: &[Instance],
    signals: &mut Vec<Signal>,
    processes: &mut Vec<CombProcess>,
    forced: &HashSet<String>,
) -> Converted<()> {
    let mut ids = HashMap::default();
    let mut terminals = Vec::new();
    let mut names = HashSet::default();
    let mut supplies = HashSet::default();
    let mut edges = Vec::new();
    let mut circuit = Circuit {
        signals,
        dims,
        processes: Vec::new(),
        serial: 0,
    };
    for switch in switches {
        // A passive tran between two inout ports must be solved with the
        // actual drivers in the caller, including links in other instances.
        // The child's port remains a reader of the resulting value.
        let passive = |terminal: &Terminal| {
            let name = &terminal.name;
            ports.iter().position(|p| {
                p.name() == name
                    && p.direction() == PortDirection::Inout
                    && p.is_net()
                    && !p.is_unresolved_net()
                    && p.net_resolution() == NetResolution::Wire
                    && !forced.contains(name)
                    && !net_drives::connected(instances, name)
                    && !processes
                        .iter()
                        .flat_map(|p| &p.body)
                        .any(|stmt| match stmt {
                            Stmt::Assign { lhs, .. } => lhs.name() == name,
                            Stmt::AssignConcat { parts, .. } => {
                                parts.iter().any(|part| part.name() == name)
                            }
                            _ => false,
                        })
            })
        };
        let [a, b] = &switch.terminals;
        if !switch.resistive
            && switch.enable.is_none()
            && let Some(first) = passive(a)
            && passive(b).is_some()
        {
            let offset = |terminal: &Terminal| {
                let (_, right) = bounds(&LValue::Ident(terminal.name.clone()), tree, circuit.dims)?;
                usize::try_from(terminal.index.abs_diff(right))
                    .map_err(|_| unsupported("switch port offset"))
            };
            ports[first].tran_links.push(crate::ir::TranLink {
                bit: offset(a)?,
                other_port: b.name.clone(),
                other_bit: offset(b)?,
            });
            continue;
        }
        let mut pair = [0; 2];
        for (pos, terminal) in switch.terminals.into_iter().enumerate() {
            if names.insert(terminal.name.clone()) {
                let name = &terminal.name;
                let port = ports.iter().find(|p| p.name() == name);
                let signal = circuit.signals.iter().find(|s| s.name() == name);
                if port.is_none()
                    && signal.is_some_and(|s| matches!(s.net_drive(), NetDrive::Supply(_)))
                {
                    supplies.insert(name.clone());
                }
                if signal.is_some_and(|s| matches!(s.net_drive(), NetDrive::Charge(_))) {
                    return Err(unsupported(
                        "trireg charge sharing through a bidirectional switch",
                    ));
                }
                let valid = signal
                    .map(|s| {
                        s.is_net()
                            && !s.is_unresolved_net()
                            && s.net_resolution() == NetResolution::Wire
                            && s.hierarchical().is_none()
                    })
                    .or_else(|| {
                        port.map(|p| {
                            p.is_net()
                                && !p.is_unresolved_net()
                                && p.net_resolution() == NetResolution::Wire
                        })
                    });
                if valid != Some(true)
                    || port.is_some_and(|p| p.direction() != PortDirection::Output)
                    || net_drives::connected(instances, name)
                {
                    let span = signal
                        .and_then(|s| s.site().cloned())
                        .or_else(|| port.and_then(|p| p.site().cloned()));
                    return Err(unsupported(format!(
                        "gate primitive instantiation: bidirectional switch terminal `{name}` requires a locally driven wire or tri net"
                    ))
                    .with_location(span));
                }
            }
            pair[pos] = *ids.entry(terminal.clone()).or_insert_with(|| {
                terminals.push(terminal);
                terminals.len() - 1
            });
        }
        let control = switch.enable.map(|value| {
            let name = circuit.wire(1);
            circuit.drive(LValue::Ident(name.clone()), value, None);
            circuit.processes.last_mut().unwrap().delay = switch.delay;
            name
        });
        edges.push((pair, switch.resistive, control));
    }

    // Preserve every lane of a three-state gate array, even when only
    // some of its bits touch a switch. Isolated bits are one-node networks.
    for process in processes.iter().filter(|p| p.three_state_gate) {
        if let [Stmt::Assign { lhs, .. }] = process.body.as_slice()
            && names.contains(lhs.name())
        {
            let (left, right) = bounds(lhs, tree, circuit.dims)?;
            for index in left.min(right)..=left.max(right) {
                let terminal = Terminal {
                    name: lhs.name().to_owned(),
                    index,
                };
                ids.entry(terminal.clone()).or_insert_with(|| {
                    terminals.push(terminal);
                    terminals.len() - 1
                });
            }
        }
    }
    // A terminal can be read through a hierarchical name (23.6) even
    // without an output port or local %v. Keep each resolved range until
    // elaboration can see all readers and discard unused samples.
    let mut drivers = vec![Vec::new(); terminals.len()];
    for mut process in std::mem::take(processes) {
        if process.kind == CombProcessKind::ContinuousAssign {
            let strength = process.drive_strength.unwrap_or(DriveStrength::STRONG);
            // Capture a driver's own value only once, including a concatenated
            // or delayed assignment. Keep driving any bits outside the channel.
            let mut capture = |lhs: &mut LValue| -> Converted<()> {
                if !names.contains(lhs.name()) {
                    return Ok(());
                }
                if process.net_delay {
                    return Err(unsupported(
                        "bidirectional switch on an independently delayed net",
                    ));
                }
                let (left, right) = bounds(lhs, tree, circuit.dims)?;
                let width = lvalue_expr_type(&tree.functions, lhs, circuit.dims)
                    .ok_or_else(|| unsupported("switch driver width"))?
                    .width;
                if left.abs_diff(right) != (width - 1) as u128 {
                    return Err(unsupported("switch driver range"));
                }
                let raw = circuit.wire(width);
                // Ask continuous driver resolution for the actual strength
                // range of an enabled gate, including H, L and MOS input
                // attenuation. A stored logic X alone loses this distinction.
                let sample = if process.three_state_gate {
                    let name = format!("@strength:{raw}");
                    let ty = classes::unsigned_type(width.checked_mul(8).ok_or_else(|| {
                        unsupported("net strength storage exceeds addressable memory")
                    })?);
                    circuit
                        .dims
                        .insert(name.clone(), procedural::dimensions_from_type(&ty));
                    circuit.signals.push(Signal::new(name.clone(), ty));
                    Some(name)
                } else {
                    None
                };
                for bit in 0..width {
                    let terminal = Terminal {
                        name: lhs.name().to_owned(),
                        index: at(left, right, bit),
                    };
                    let value = if width == 1 {
                        Expr::Ident(raw.clone())
                    } else {
                        bit_expr(Expr::Ident(raw.clone()), bit)
                    };
                    if let Some(&id) = ids.get(&terminal) {
                        let range = if let Some(name) = &sample {
                            Expr::Select {
                                expr: Box::new(Expr::Ident(name.clone())),
                                msb: ConstExpr::Literal((bit * 8 + 7).to_string()),
                                lsb: ConstExpr::Literal((bit * 8).to_string()),
                                signed: false,
                            }
                        } else {
                            driven(&value, strength)
                        };
                        drivers[id].push(range);
                    } else {
                        if sample.is_some() {
                            return Err(unsupported(
                                "concatenated three-state gate output on a bidirectional switch",
                            ));
                        }
                        circuit.drive(terminal.lvalue(), value, process.drive_strength);
                    }
                }
                *lhs = LValue::Ident(raw);
                Ok(())
            };
            match process.body.as_mut_slice() {
                [Stmt::Assign { lhs, .. }] => {
                    capture(lhs)?;
                    if let [assignment] = process.assignments.as_mut_slice() {
                        assignment.lhs = lhs.clone();
                    }
                }
                [Stmt::AssignConcat { parts, .. }] => {
                    for part in parts {
                        capture(part)?;
                    }
                }
                _ => {}
            }
        }
        circuit.processes.push(process);
    }
    // Separate components before enumerating their switched topologies.
    let mut incident = vec![Vec::new(); terminals.len()];
    for (id, (pair, _, _)) in edges.iter().enumerate() {
        for &terminal in pair {
            incident[terminal].push(id);
        }
    }
    let mut seen = vec![false; terminals.len()];
    for root in 0..terminals.len() {
        if seen[root] {
            continue;
        }
        let mut nodes = vec![root];
        seen[root] = true;
        let mut index = 0;
        let mut component = Vec::new();
        while index < nodes.len() {
            let node = nodes[index];
            index += 1;
            for &edge in &incident[node] {
                let pair = edges[edge].0;
                if pair[0] == node && pair[1] != node {
                    component.push(edge);
                }
                let next = if pair[0] == node { pair[1] } else { pair[0] };
                if !seen[next] {
                    seen[next] = true;
                    nodes.push(next);
                }
            }
        }
        let local: HashMap<_, _> = nodes.iter().enumerate().map(|(i, &n)| (n, i)).collect();
        let mut controls = Vec::new();
        let mut graph = vec![Vec::new(); nodes.len()];
        for edge in component {
            let (pair, resistive, control) = &edges[edge];
            let control = control.as_ref().map(|name| {
                controls.push(name.clone());
                controls.len() - 1
            });
            let (a, b) = (local[&pair[0]], local[&pair[1]]);
            graph[a].push((b, *resistive, control));
            graph[b].push((a, *resistive, control));
        }
        let mut locals = Vec::new();
        for &node in &nodes {
            let mut local = None;
            for range in &drivers[node] {
                let source = circuit.value(8, range.clone());
                local = circuit.combine(local, Some(source));
            }
            let terminal = &terminals[node];
            // A force replaces this terminal's own drivers (10.6.2).
            // Other drivers can still propagate through an enabled switch
            // to the rest of the network (28.8). The normal force overlay
            // separately overrides the value visible at the terminal.
            if forced.contains(&terminal.name) {
                use crate::ir::{ForceRole, force_control_name};
                // The mask and the value have the net's declared indices.
                let control = |role| Expr::Select {
                    expr: Box::new(Expr::Ident(force_control_name(&role, &terminal.name))),
                    msb: ConstExpr::Literal(terminal.index.to_string()),
                    lsb: ConstExpr::Literal(terminal.index.to_string()),
                    signed: false,
                };
                let range = driven(&control(ForceRole::Value), DriveStrength::STRONG);
                let normal = local.unwrap_or_else(|| encoded(7, 8));
                local = Some(circuit.value(8, mux(control(ForceRole::Enable), range, normal)));
            }
            locals.push(local);
        }
        let sources: Vec<_> = locals
            .iter()
            .enumerate()
            .filter_map(|(n, value)| value.as_ref().map(|v| (n, v)))
            .collect();
        if sources.is_empty() {
            for &node in &nodes {
                circuit.capture(&terminals[node], encoded(7, 8));
                circuit.drive(terminals[node].lvalue(), literal("1'bz"), None);
            }
            continue;
        }
        if let [(start, value)] = sources.as_slice()
            && graph.iter().map(Vec::len).sum::<usize>() / 2 < nodes.len()
        {
            // With all drivers at one terminal, attenuation cannot change its
            // resolved logic level. A tree has just one path to each leaf;
            // collect the conducting enables along that path.
            let source = circuit.value(1, decode((*value).clone()));
            // Reuse the tree walk, applying the accumulated enable once
            // at each terminal and sharing the attenuated ranges.
            let mut pending = vec![(*start, usize::MAX, None::<Expr>, (*value).clone())];
            while let Some((here, parent, enabled, range)) = pending.pop() {
                let output = match &enabled {
                    Some(en) => strength::select(en.clone(), range.clone(), encoded(7, 8)),
                    None => range.clone(),
                };
                circuit.capture(&terminals[nodes[here]], output);
                let value = enabled.as_ref().map_or_else(
                    || source.clone(),
                    |en| switch_value(en.clone(), source.clone(), literal("1'bz")),
                );
                circuit.drive(terminals[nodes[here]].lvalue(), value, None);
                for &(next, resistive, control) in &graph[here] {
                    if next == parent {
                        continue;
                    }
                    let path = match (control, &enabled) {
                        (Some(i), Some(previous)) => Some(circuit.value(
                            1,
                            compare(
                                previous.clone(),
                                BinaryOp::BitAnd,
                                Expr::Ident(controls[i].clone()),
                            ),
                        )),
                        (Some(i), None) => Some(Expr::Ident(controls[i].clone())),
                        (None, _) => enabled.clone(),
                    };
                    let passed = circuit.pass(range.clone(), resistive);
                    pending.push((next, here, path, passed));
                }
            }
            continue;
        }
        let count = 1usize
            .checked_shl(controls.len() as u32)
            .filter(|n| {
                n.checked_mul(nodes.len())
                    .is_some_and(|n| n <= MAX_GENERATE_LOOP_EXPANSION)
            })
            .ok_or_else(|| {
                unsupported("bidirectional switch network exceeds the topology elaboration limit")
            })?;
        let mut outcomes = vec![Vec::with_capacity(count); nodes.len()];
        let mut budget = MAX_GENERATE_LOOP_EXPANSION;
        for state in 0..count {
            for (values, value) in
                outcomes
                    .iter_mut()
                    .zip(solve(&mut circuit, &graph, &locals, state, &mut budget)?)
            {
                values.push(value);
            }
        }
        for ((&node, mut results), local) in nodes.iter().zip(outcomes).zip(locals) {
            // A local supply's implicit driver cannot be overridden through
            // a switch (28.13–28.15). Resolve all its direct drivers but do
            // not feed the enables back into a rail that may control them.
            if supplies.contains(&terminals[node].name)
                && let Some(range) = local
            {
                let value = decode(circuit.capture(&terminals[node], range));
                circuit.drive(terminals[node].lvalue(), value, None);
                continue;
            }
            // For X/Z enables, merge the on and off solutions (4.9.5).
            for control in &controls {
                results = results
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .map(|[off, on]| {
                        circuit.value(
                            8,
                            strength::select(Expr::Ident(control.clone()), on.clone(), off.clone()),
                        )
                    })
                    .collect();
            }
            let result = results.pop().unwrap();
            let value = decode(circuit.capture(&terminals[node], result));
            circuit.drive(terminals[node].lvalue(), value, None);
        }
    }
    *processes = circuit.processes;
    Ok(())
}
