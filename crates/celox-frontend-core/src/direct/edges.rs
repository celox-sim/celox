//! Event dependencies of an elaborated interpreter plan.

use std::collections::{BTreeMap, BTreeSet};
use std::hash::Hash;

use celox_design::{BinaryOp, CombDerivedClock, EventTopology, GateOp, UnaryOp, edges::polarity};

use super::{Expr, Op, Plan, Stmt};
use crate::{HashMap, HashSet};

type Links = BTreeMap<usize, BTreeSet<usize>>;

impl Plan {
    /// Top-level one-bit inputs that only feed process waits still need a
    /// host event so a scheduled clock can drive them. Follow simple port
    /// and net copies in evaluation order, preserving existing polarities.
    pub(super) fn declare_waited_inputs(&mut self, swapped: &mut dyn FnMut(usize, usize)) {
        use celox_design::{DomainKind, ValueKind};
        if self.processes.iter().all(|p| p.waits.is_empty())
            && !self.comb.iter().any(|s| {
                matches!(s, Stmt::OnChange(_, _, Some(_)))
                    || (!self.processes.is_empty() && matches!(s, Stmt::OnChange(..)))
            })
        {
            return;
        }
        let n = self.variables.len();
        let top = self.instances.first().map_or(n, |instance| instance.first);
        let mut procedural = vec![false; n];
        for &i in &self.procedural_outputs {
            procedural[i] = true;
        }
        let mut roots: Vec<_> = (0..n).collect();
        for stmt in &self.comb {
            if let Stmt::Assign(i, rhs) = stmt
                && !procedural[*i]
            {
                let width = self.variables[*i].width;
                let mut expr = rhs;
                while expr.width == width
                    && let Op::Unary(UnaryOp::Ident, inner) = &expr.op
                {
                    expr = inner;
                }
                if expr.width == width
                    && let Op::Read(source) = expr.op
                    && self.variables[source].width == width
                    && (!self.variables[source].is_4state || self.variables[*i].is_4state)
                {
                    roots[*i] = roots[source];
                }
            }
        }
        for stmt in &self.comb {
            stmt.visit(&mut |_| {}, &mut |i| procedural[i] = true);
        }
        // A retained process must observe a pulse even when its input
        // port has not yet settled from the parent process's last write.
        for stmt in &mut self.comb {
            if let Stmt::OnChange(terms, _, state) = stmt
                && (state.is_some() || !self.processes.is_empty())
            {
                for (i, _, _) in terms {
                    if !procedural[roots[*i]] {
                        *i = roots[*i];
                    }
                }
            }
        }
        let mut waited = vec![false; n];
        let mut aliases: Vec<_> = (0..n).collect();
        let mut copies = Vec::new();
        let mut listeners = HashMap::<_, Vec<(usize, bool)>>::default();
        for (id, process) in self.processes.iter_mut().enumerate() {
            // Collapsing a net copy must retain the source clock's priority
            // over its fanout. Group only ordinary single-edge listeners.
            if process.program.is_none()
                && process.kind == celox_design::ProcessKind::Regular
                && matches!(process.actions.first(), Some(super::Action::Wait(0)))
                && let [terms] = process.waits.as_slice()
                && let [(signal, edge)] = terms.as_slice()
                && *edge != celox_design::CounterKind::Changes
                // A collapsed input port already denotes the caller's net.
                // Only local continuous copies introduce another update.
                && (*signal == roots[*signal] || !self.variables[*signal].var_kind.is_port())
                && !procedural[roots[*signal]]
            {
                let root = roots[*signal];
                listeners
                    .entry((root, *edge))
                    .or_default()
                    .push((id, *signal != root));
            }
            let edge_waits: HashSet<_> = process
                .actions
                .iter()
                .filter_map(|a| match a {
                    super::Action::Wait(site) => Some(*site),
                    _ => None,
                })
                .collect();
            for (site, terms) in process.waits.iter_mut().enumerate() {
                for (signal, _) in terms {
                    // A net or port copy settles after the process yields. Watch
                    // the driver so a pulse ending before settle is still counted
                    // and the first copy of a declaration value is not an event.
                    // A procedural combinational output, on the other hand,
                    // publishes only its settled value through the port.
                    let root = roots[*signal];
                    // Level waits read the settled copy. Monitor registrations
                    // also need the counter on the variable passed to the host.
                    if !procedural[root] && edge_waits.contains(&site) {
                        if root != *signal {
                            copies.push(*signal);
                            aliases[*signal] = root;
                            *signal = root;
                        }
                    }
                    waited[root] = true;
                }
            }
            // Another ready process can wake this one before the next
            // settle copies the driver to the port. Its reads must see
            // the value that woke it, even for a pulse between settles.
            if !copies.is_empty() {
                process.bind_wait_sources(&aliases);
                for i in copies.drain(..) {
                    aliases[i] = i;
                }
            }
        }
        // Keep declaration order within each tier and leave all unrelated
        // slots (including program and callable indices) untouched.
        for group in listeners.values() {
            if !group.windows(2).any(|pair| pair[0].1 && !pair[1].1) {
                continue;
            }
            let mut source = 0;
            let mut copy = group.iter().filter(|(_, copied)| !copied).count();
            let mut dest: Vec<_> = group
                .iter()
                .map(|&(_, copied)| {
                    let next = if copied { &mut copy } else { &mut source };
                    let slot = *next;
                    *next += 1;
                    slot
                })
                .collect();
            for i in 0..group.len() {
                while dest[i] != i {
                    let j = dest[i];
                    self.processes.swap(group[i].0, group[j].0);
                    swapped(group[i].0, group[j].0);
                    dest.swap(i, j);
                }
            }
        }
        for (var, &root) in self.variables.iter().zip(&roots) {
            if polarity(var.kind).is_some() {
                waited[root] = false;
            }
        }
        for (var, waited) in self.variables[..top].iter_mut().zip(waited) {
            if waited
                && var.var_kind == crate::VariableKind::Input
                && var.kind == DomainKind::Other
                && var.value_kind == ValueKind::Bits
                && var.width == 1
                && var.array_dims.is_empty()
            {
                var.metadata.kind = DomainKind::ClockPosedge;
            }
        }
    }

    /// Populate the event order and edge relationships. The caller projects
    /// the alias and reset maps separately when consuming the plan.
    pub fn populate_edges<A: Copy + Ord + Hash>(
        &self,
        events: &mut EventTopology<A>,
        addr: impl Fn(usize) -> A + Copy,
    ) {
        let canonical = |i| self.aliases.get(&i).copied().unwrap_or(i);
        let mut sensed: HashMap<usize, usize> = HashMap::default();
        let mut sensed_by: HashMap<usize, Vec<usize>> = HashMap::default();
        for &(handle, signal) in &self.sensed_signals {
            let c_handle = canonical(handle);
            let mut target = signal;
            let mut seen = HashSet::default();
            while seen.insert(target) {
                let c = canonical(target);
                if let Some(&next) = sensed.get(&c) {
                    target = next;
                } else {
                    target = c;
                    break;
                }
            }
            if target != c_handle {
                sensed.insert(c_handle, target);
                sensed_by.entry(target).or_default().push(c_handle);
                events.sensed_signals.insert(addr(handle), addr(target));
                if c_handle != handle {
                    events.sensed_signals.insert(addr(c_handle), addr(target));
                }
            }
        }
        for handles in sensed_by.values_mut() {
            handles.sort_unstable();
            handles.dedup();
        }
        let physical = |i: usize| sensed.get(&i).copied().unwrap_or(i);
        let mut clocks: BTreeSet<_> = self.ff.iter().map(|(i, _)| canonical(*i)).collect();
        for (i, var) in self.variables.iter().enumerate() {
            if polarity(var.kind).is_some() {
                clocks.insert(canonical(i));
            }
        }
        if clocks.is_empty() {
            return;
        }

        // schedule() ensures a single combinational driver per variable.
        // Only trace its inputs when that variable actually feeds a clock.
        let mut drivers = vec![None; self.variables.len()];
        for stmt in &self.comb {
            stmt.visit(
                &mut |i| {
                    let source = canonical(i);
                    if clocks.contains(&source) {
                        events.combinationally_read.insert(addr(source));
                    }
                },
                &mut |i| drivers[i] = Some(stmt),
            );
        }

        let mut dependencies = Links::new();
        let mut gated = Links::new();
        let mut inputs = HashMap::default();
        // For a register feeding a clock through logic, find its downstream
        // clocks while visiting the register's writers below.
        let mut consumers: HashMap<usize, Vec<usize>> = HashMap::default();
        for &clock in &clocks {
            let root = physical(clock);
            if drivers[root].is_none() {
                continue;
            }
            let mut cone = BTreeSet::new();
            let mut pending = vec![root];
            while let Some(i) = pending.pop() {
                if !cone.insert(i) {
                    continue;
                }
                let source = canonical(i);
                if source != clock && source != root && clocks.contains(&source) {
                    gated.entry(source).or_default().insert(clock);
                    dependencies.entry(clock).or_default().insert(source);
                }
                if let Some(driver) = drivers[i] {
                    driver.visit(&mut |input| pending.push(input), &mut |_| {});
                } else {
                    consumers.entry(i).or_default().push(clock);
                }
            }
            inputs.insert(clock, cone);
        }

        // An edge on a gated signal is judged before the source commits.
        // A change to a register the source writes can cause a later edge.
        let mut triggers = gated.clone();
        let mut domains: HashMap<usize, Vec<&Stmt>> = HashMap::default();
        events
            .level_unread_by_domain
            .extend(clocks.iter().copied().map(addr));
        for (source, body) in &self.ff {
            let source = canonical(*source);
            let source_phys = physical(source);
            if !gated.is_empty() || !sensed.is_empty() {
                domains.entry(source).or_default().extend(body);
            }
            for stmt in body {
                stmt.visit(
                    &mut |i| {
                        let c = canonical(i);
                        if c == source || physical(c) == source_phys {
                            events.level_unread_by_domain.remove(&addr(source));
                        }
                    },
                    &mut |i| {
                        let target = canonical(i);
                        for t in std::iter::once(target)
                            .chain(sensed_by.get(&target).into_iter().flatten().copied())
                        {
                            if clocks.contains(&t) {
                                events.cascaded_events.insert(addr(t));
                                if source != t {
                                    dependencies.entry(t).or_default().insert(source);
                                    triggers.entry(source).or_default().insert(t);
                                }
                            }
                        }
                        for &clock in consumers.get(&i).into_iter().flatten() {
                            events.cascaded_events.insert(addr(clock));
                            if source != clock {
                                triggers.entry(source).or_default().insert(clock);
                            }
                        }
                    },
                );
            }
        }
        for (&clock, sources) in &dependencies {
            events.cascaded_events.insert(addr(clock));
            events
                .cascaded_events
                .extend(sources.iter().copied().map(addr));
        }

        let order = ordered(clocks, &dependencies);
        events
            .ordered_events
            .extend(order.iter().copied().map(addr));
        let siblings_of = |source: usize| -> Vec<usize> {
            let target = physical(source);
            order
                .iter()
                .copied()
                .filter(|&other| other != source && physical(other) == target)
                .collect()
        };
        for &source in &order {
            if !triggers.contains_key(&source) {
                let mut coincident = siblings_of(source);
                if !coincident.is_empty() {
                    coincident.push(source);
                    if independent(&coincident, &domains) {
                        events.independent_derived.insert(addr(source));
                    }
                }
            }
        }
        for &source in triggers.keys() {
            let mut reached = HashSet::default();
            let mut pending = vec![source];
            while let Some(i) = pending.pop() {
                for &next in triggers.get(&i).into_iter().flatten() {
                    if next != source && reached.insert(next) {
                        pending.push(next);
                    }
                }
            }
            let mut derived = Vec::new();
            let mut comb = Vec::new();
            let mut coincident = siblings_of(source);
            let source_phys = physical(source);
            for &clock in &order {
                if !reached.contains(&clock) {
                    continue;
                }
                if gated.get(&source).is_some_and(|set| set.contains(&clock)) {
                    coincident.push(clock);
                    comb.push(CombDerivedClock {
                        clock: addr(clock),
                        gate: gate(source_phys, physical(clock), &drivers, canonical, addr),
                        inputs: Some(inputs[&clock].iter().copied().map(addr).collect()),
                    });
                } else {
                    derived.push(addr(clock));
                }
            }
            if !derived.is_empty() {
                events.derived_events.insert(addr(source), derived);
            }
            if !comb.is_empty() || !coincident.is_empty() {
                coincident.push(source);
                if independent(&coincident, &domains) {
                    events.independent_derived.insert(addr(source));
                }
            }
            if !comb.is_empty() {
                events.combinational_derived.insert(addr(source), comb);
            }
        }
    }
}

/// Fused ticks can run in sequence if no domain can observe a previous
/// commit. The runtime runs the gated domains first and the source last.
fn independent(order: &[usize], domains: &HashMap<usize, Vec<&Stmt>>) -> bool {
    let mut committed = HashSet::default();
    let mut writes = Vec::new();
    for domain in order {
        for stmt in domains.get(domain).into_iter().flatten() {
            let mut reads_previous = false;
            stmt.visit(
                &mut |i| reads_previous |= committed.contains(&i),
                &mut |i| writes.push(i),
            );
            if reads_previous {
                return false;
            }
        }
        if writes.iter().any(|i| committed.contains(i)) {
            return false;
        }
        committed.extend(writes.drain(..));
    }
    true
}

/// Evaluate a small one-bit gate directly from the source edge and current
/// register values. Larger cones and procedural drivers use normal settling.
fn gate<A: Copy>(
    source: usize,
    clock: usize,
    drivers: &[Option<&Stmt>],
    canonical: impl Fn(usize) -> usize,
    addr: impl Fn(usize) -> A,
) -> Option<Vec<GateOp<A>>> {
    let Stmt::Assign(_, expr) = drivers[clock]? else {
        return None;
    };
    let mut program = Vec::new();
    let mut pending: Vec<Result<&Expr, GateOp<A>>> = vec![Ok(expr)];
    let mut remaining = 64usize;
    while let Some(task) = pending.pop() {
        remaining = remaining.checked_sub(1)?;
        let expr = match task {
            Ok(expr) if expr.width == 1 => expr,
            Ok(_) => return None,
            Err(op) => {
                program.push(op);
                continue;
            }
        };
        match &expr.op {
            Op::Read(i) if canonical(*i) == source => program.push(GateOp::Source),
            Op::Read(i) => match drivers[*i] {
                Some(Stmt::Assign(_, value)) => pending.push(Ok(value)),
                Some(_) => return None,
                None => program.push(GateOp::Load {
                    address: addr(*i),
                    lsb: 0,
                    width: 1,
                }),
            },
            Op::Const(v, mask) if mask.bits() == 0 => {
                program.push(GateOp::Const(u64::from(v.bit(0))));
            }
            Op::Unary(UnaryOp::Ident | UnaryOp::ToTwoState, a) => pending.push(Ok(a)),
            Op::Unary(UnaryOp::BitNot | UnaryOp::LogicNot, a) => {
                pending.push(Err(GateOp::LogicNot));
                pending.push(Ok(a));
            }
            Op::Binary(op, a, b) => {
                pending.push(Err(match op {
                    BinaryOp::And | BinaryOp::LogicAnd => GateOp::And,
                    BinaryOp::Or | BinaryOp::LogicOr => GateOp::Or,
                    BinaryOp::Xor | BinaryOp::Ne => GateOp::Xor,
                    BinaryOp::Eq => GateOp::Eq,
                    _ => return None,
                }));
                pending.push(Ok(b));
                pending.push(Ok(a));
            }
            Op::Mux(c, a, b) => {
                pending.push(Err(GateOp::Mux));
                pending.push(Ok(b));
                pending.push(Ok(a));
                pending.push(Ok(c));
            }
            _ => return None,
        }
    }
    Some(program)
}

/// Visit dependencies first, using declaration order for unrelated clocks.
/// A feedback edge back to an active ancestor is handled in cascade rounds.
fn ordered(clocks: BTreeSet<usize>, dependencies: &Links) -> Vec<usize> {
    if dependencies.is_empty() {
        return clocks.into_iter().collect();
    }
    let mut result = Vec::with_capacity(clocks.len());
    let mut visited = HashSet::default();
    let mut stack = Vec::new();
    for clock in clocks {
        stack.push((clock, false));
        while let Some((i, exiting)) = stack.pop() {
            if exiting {
                result.push(i);
            } else if visited.insert(i) {
                stack.push((i, true));
                if let Some(sources) = dependencies.get(&i) {
                    stack.extend(sources.iter().rev().map(|&source| (source, false)));
                }
            }
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{SourceVarId, VariableInfo, VariableKind};
    use celox_design::{DomainKind, PortTypeKind, VariableMetadata};

    fn plan(count: usize) -> Plan {
        Plan {
            variables: (0..count)
                .map(|i| VariableInfo {
                    id: SourceVarId(i as u32),
                    path: Vec::new(),
                    var_kind: VariableKind::Variable,
                    signed: false,
                    metadata: VariableMetadata {
                        width: 1,
                        is_4state: false,
                        kind: DomainKind::Other,
                        type_kind: PortTypeKind::Bit,
                        array_dims: Vec::new(),
                        value_kind: Default::default(),
                    },
                    packed_dims: Vec::new(),
                    packed_ranges: Vec::new(),
                    unpacked_ranges: Vec::new(),
                })
                .collect(),
            ..Default::default()
        }
    }

    fn read(i: usize) -> Expr {
        Expr {
            width: 1,
            signed: false,
            op: Op::Read(i),
        }
    }

    #[test]
    fn only_implicit_storage_defaults_can_precede_a_continuous_driver() {
        use super::super::{Action, Process};
        use celox_design::ProcessKind;

        let mut p = plan(3);
        p.comb.push(Stmt::Assign(1, read(0)));
        p.processes.push(Process {
            sv_index: Some(0),
            deadline: None,
            assertion: false,
            program: None,
            frame: None,
            origin: Default::default(),
            kind: ProcessKind::Initializer,
            repeats: false,
            arms_before_initial: false,
            actions: vec![Action::Assign(1, read(2))],
            waits: vec![],
        });
        p.processes[0].origin.construct = "declaration initializer".into();
        assert!(p.clone().try_schedule().is_err());
        p.processes[0].origin.construct = Process::STORAGE_INITIALIZER.into();
        let scheduled = p.try_schedule().unwrap();
        assert_eq!(scheduled.processes[0].actions.len(), 1);
        assert_eq!(scheduled.comb.len(), 1);
    }

    #[test]
    fn append_child_reuses_subtree_storage_in_declaration_order() {
        use celox_design::{InitialStateData, InitialStateValue};
        let init = |address| InitialStateValue {
            address,
            data: InitialStateData::Writes(Vec::new()),
        };
        let mut parent = plan(1);
        parent.variables[0].path.push("outer".into());
        parent.initial = vec![init(0)];
        parent.comb = vec![Stmt::Assign(0, read(0))];
        let mut child = plan(3);
        child.variables[0].path.push("inner".into());
        child.initial = vec![init(2), init(0)];
        child.comb = vec![Stmt::Assign(1, read(0)), Stmt::Assign(2, read(1))];
        child.variables.reserve(1);
        child.initial.reserve(1);
        child.comb.reserve(1);
        let vars = child.variables.as_ptr();
        let values = child.initial.as_ptr();
        let drivers = child.comb.as_ptr();

        assert_eq!(parent.append("u", child), 1);
        assert_eq!(parent.variables.as_ptr(), vars);
        assert_eq!(parent.initial.as_ptr(), values);
        assert_eq!(parent.comb.as_ptr(), drivers);
        assert_eq!(parent.variables[0].path, ["outer"]);
        assert_eq!(parent.variables[1].path, ["inner"]);
        assert_eq!(parent.initial, [init(0), init(3), init(1)]);
        let connections: Vec<_> = parent
            .comb
            .iter()
            .map(|s| {
                let Stmt::Assign(
                    dst,
                    Expr {
                        op: Op::Read(src), ..
                    },
                ) = s
                else {
                    panic!()
                };
                (*dst, *src)
            })
            .collect();
        assert_eq!(connections, [(0, 0), (2, 1), (3, 2)]);
    }

    #[test]
    fn append_child_keeps_parent_storage_when_both_plans_fit() {
        let mut parent = plan(2);
        parent.variables.reserve(3);
        let vars = parent.variables.as_ptr();
        let mut child = plan(3);
        child.variables.reserve(2);
        assert_eq!(parent.append("u", child), 2);
        assert_eq!(parent.variables.as_ptr(), vars);
        assert_eq!(parent.variables.len(), 5);
        assert_eq!(parent.instances[0].first, 2);
    }

    fn sampled_wait() -> Plan {
        use super::super::{Action, Process};
        use celox_design::CounterKind::Changes;
        let mut p = plan(10);
        for v in &mut p.variables {
            v.metadata.is_4state = true;
        }
        p.instances.push(super::super::Instance {
            path: vec![("child".into(), 0)],
            name: "child".into(),
            first: 2,
            indexed: false,
            scale: p.scale,
        });
        let select = |i| Expr {
            width: 1,
            signed: false,
            op: Op::Select(Box::new(read(i)), 0),
        };
        p.comb = vec![
            Stmt::Assign(2, read(0)),
            Stmt::Assign(3, select(2)),
            Stmt::Assign(4, read(1)),
            Stmt::Assign(5, select(4)),
        ];
        p.processes.push(Process {
            sv_index: Some(0),
            deadline: None,
            assertion: false,
            program: None,
            frame: None,
            origin: Default::default(),
            kind: Default::default(),
            repeats: true,
            arms_before_initial: false,
            actions: vec![
                Action::Sample(3, select(2)),
                Action::Sample(5, select(4)),
                Action::Wait(0),
                Action::IfFalse(read(2), 6),
                Action::Assign(6, read(4)),
                Action::Jump(7),
                Action::Assign(6, read(0)),
            ],
            waits: vec![vec![(5, Changes), (3, Changes)]],
        });
        p
    }

    fn sampled_edges() -> Plan {
        use super::super::{Action, Process, Sample};
        use celox_design::CounterKind::{Falls, Rises};
        let mut p = private_logic();
        for v in &mut p.variables {
            v.metadata.is_4state = true;
        }
        p.variables[0].metadata.width = 2;
        for j in 0..2 {
            let mut base = read(0);
            base.width = 2;
            let selected = Expr {
                width: 1,
                signed: false,
                op: Op::Select(Box::new(base), 0),
            };
            let slot = 2 + j;
            p.comb.push(Stmt::Assign(slot, selected.clone()));
            let write = |e| {
                Action::Nonblocking(4 + j, Sample::Fixed(0), 1, e, Sample::Fixed(0), None, None)
            };
            p.processes.push(Process {
                sv_index: Some(j),
                deadline: None,
                assertion: false,
                frame: None,
                program: None,
                origin: Default::default(),
                kind: Default::default(),
                repeats: true,
                arms_before_initial: false,
                waits: vec![vec![(slot, Rises), (1, Falls)]],
                actions: vec![
                    Action::Sample(slot, selected),
                    Action::Wait(0),
                    Action::IfFalse(read(1), 5),
                    write(read(6)),
                    Action::Jump(6),
                    write(read(7)),
                ],
            });
        }
        p
    }

    #[test]
    fn sampled_edge_joins_in_order_without_moving_the_first_wait() {
        use super::super::Action;
        let mut p = sampled_edges();
        let mut later = p.processes[0].clone();
        later.sv_index = Some(2);
        later.waits.clear();
        later.repeats = false;
        later.actions = vec![Action::Finish];
        p.processes.push(later);
        let mut shared = Vec::new();
        assert_eq!(
            p.simplify_with_shared_waits(false, |id, first| shared.push((id, first))),
            [3]
        );
        assert_eq!(shared, [(1, 0)]);
        assert_eq!(p.processes.len(), 3);
        let first = &p.processes[0];
        assert!(matches!(
            &first.actions[..],
            [
                Action::Sample(2, _),
                Action::Wait(0),
                Action::IfFalse(_, 5),
                Action::Nonblocking(4, ..),
                Action::Jump(6),
                Action::Nonblocking(4, ..),
                Action::IfFalse(_, 9),
                Action::Nonblocking(5, ..),
                Action::Jump(10),
                Action::Nonblocking(5, ..)
            ]
        ));
        let second = &p.processes[1];
        assert!(!second.repeats && second.waits.is_empty() && second.actions.is_empty());
        assert_eq!(p.processes[2].sv_index, Some(2));
    }

    #[test]
    fn sampled_edge_keeps_distinct_waits_and_observed_samples() {
        use super::super::{Action, Sample};
        for case in 0..16 {
            let mut p = sampled_edges();
            let next = &mut p.processes[1];
            match case {
                0 => next.waits[0][0].1 = celox_design::CounterKind::Falls,
                1 => next.waits[0][1].0 = 9,
                2 => next.origin.scope = Some("other".to_owned()),
                3 => next.actions[3] = Action::Assign(5, read(9)),
                4 => next.actions[4] = Action::Jump(2),
                5 => {
                    let Action::Nonblocking(_, _, _, _, delay, ..) = &mut next.actions[3] else {
                        unreachable!()
                    };
                    *delay = Sample::Fixed(1);
                }
                6 => p.comb.push(Stmt::Assign(1, invert(3))),
                7 => p.comb.insert(1, Stmt::Assign(0, read(8))),
                8 => p.comb[1] = Stmt::Assign(3, invert(1)),
                9 => {
                    p.aliases.insert(8, 2);
                }
                10 => p.processes.insert(1, p.processes[0].clone()),
                11 => p.feedback.push(super::super::Feedback {
                    range: 0..1,
                    signals: vec![2],
                }),
                12 => next.assertion = true,
                13 => p.initial.push(celox_design::InitialStateValue {
                    address: 3,
                    data: celox_design::InitialStateData::Packed {
                        value: 1u8.into(),
                        mask: 0u8.into(),
                        written_mask: 1u8.into(),
                    },
                }),
                14 => {
                    let mut other = next.clone();
                    other.repeats = false;
                    other.actions.clear();
                    other.waits.clear();
                    p.processes.insert(1, other);
                }
                _ => {
                    let Action::Sample(_, e) = &mut next.actions[0] else {
                        unreachable!()
                    };
                    let Op::Select(_, bit) = &mut e.op else {
                        unreachable!()
                    };
                    *bit = 1;
                }
            }
            p.simplify_private_drivers();
            assert!(
                p.processes
                    .iter()
                    .filter(|p| p.repeats && p.waits.len() == 1)
                    .count()
                    == if case == 10 { 3 } else { 2 },
                "{case}"
            );
        }
    }

    fn delayed_sampled_wait() -> Plan {
        use super::super::Action;
        let mut p = sampled_wait();
        let process = &mut p.processes[0];
        process.repeats = false;
        let samples = process.actions.drain(..2).collect::<Vec<_>>();
        process.actions = vec![
            Action::Delay(0),
            Action::IfFalse(read(2), 4),
            Action::Assign(6, read(4)),
            Action::Jump(5),
            Action::Assign(6, read(0)),
        ];
        process.actions.extend(samples);
        process.actions.extend([Action::Wait(0), Action::Jump(1)]);
        p
    }

    #[test]
    fn trailing_samples_preserve_startup_branches_and_wait_continuations() {
        use super::super::Action;
        use celox_design::CounterKind::Changes;
        for keep in [false, true] {
            let mut p = delayed_sampled_wait();
            if keep {
                p.processes[0].actions[4] = Action::Assign(6, read(5));
            }
            let removed = p.forward_private_wires();
            let process = &p.processes[0];
            assert_eq!(removed, if keep { vec![3] } else { vec![3, 5] });
            assert_eq!(
                process.waits[0],
                [(if keep { 5 } else { 4 }, Changes), (2, Changes)]
            );
            let [
                Action::Delay(0),
                Action::IfFalse(_, 4),
                Action::Assign(..),
                Action::Jump(5),
                Action::Assign(..),
                samples @ ..,
                Action::Wait(0),
                Action::Jump(1),
            ] = &process.actions[..]
            else {
                panic!("unexpected delayed loop {:?}", process.actions);
            };
            if keep {
                assert!(matches!(samples, [Action::Sample(5, _)]));
            } else {
                assert!(samples.is_empty());
            }
            assert!(!process.repeats);
            assert_eq!(
                process.continuations().collect::<Vec<_>>(),
                [0, 1, 6 + usize::from(keep)]
            );
        }
    }

    #[test]
    fn trailing_samples_cannot_be_skipped_or_aliased_by_the_body() {
        use super::super::Action;
        for (at, action) in [
            (0, Action::Delay(1)),
            (1, Action::IfFalse(read(2), 6)),
            (3, Action::Jump(7)),
            (4, Action::Wait(0)),
            (8, Action::Jump(2)),
        ] {
            let mut p = delayed_sampled_wait();
            p.processes[0].actions[at] = action;
            assert!(p.forward_private_wires().is_empty(), "at {at}");
        }
        let mut p = delayed_sampled_wait();
        p.processes[0].actions[2] = Action::Assign(2, read(1));
        assert_eq!(p.forward_private_wires(), [5]);
    }

    #[test]
    fn private_wait_samples_keep_term_order_and_branch_targets() {
        use super::super::Action;
        use celox_design::CounterKind::Changes;
        let mut p = sampled_wait();
        assert_eq!(p.forward_private_wires(), vec![3, 5]);
        let process = &p.processes[0];
        assert_eq!(process.waits[0], [(4, Changes), (2, Changes)]);
        assert!(matches!(
            process.actions.as_slice(),
            [
                Action::Wait(0),
                Action::IfFalse(_, 4),
                Action::Assign(..),
                Action::Jump(5),
                Action::Assign(..)
            ]
        ));
        assert!(matches!(
            p.comb.as_slice(),
            [Stmt::Assign(2, _), Stmt::Assign(4, _)]
        ));
        assert_eq!(process.continuations().collect::<Vec<_>>(), [0, 1]);
    }

    #[test]
    fn private_wait_samples_require_the_same_value_at_every_arm_and_settle() {
        use super::super::Action;
        let cases: &[fn(&mut Plan)] = &[
            |p| p.comb.swap(0, 1),
            |p| p.comb.push(Stmt::Assign(2, read(1))),
            |p| p.comb.push(Stmt::Assign(6, read(3))),
            |p| p.comb[1] = Stmt::Assign(3, read(1)),
            |p| p.processes[0].actions.push(Action::Assign(2, read(1))),
            |p| p.processes[0].actions.push(Action::Assign(6, read(3))),
            |p| p.processes[0].waits[0].push((3, celox_design::CounterKind::Changes)),
            |p| p.processes[0].waits[0][1].1 = celox_design::CounterKind::Rises,
            |p| p.variables[2].metadata.width = 2,
            |p| p.variables[2].metadata.is_4state = false,
            |p| p.variables[3].metadata.is_4state = false,
            |p| p.instances[0].first = 3,
            |p| p.ff.push((0, vec![Stmt::Assign(2, read(1))])),
            |p| p.call_writes.push(2),
            |p| p.procedural_outputs.push(2),
            |p| {
                p.feedback.push(super::super::Feedback {
                    range: 0..1,
                    signals: vec![2],
                })
            },
            |p| {
                p.bindings.insert(2, 0);
            },
            |p| p.sample_shadows.push((3, 7)),
        ];
        for (case, change) in cases.iter().enumerate() {
            let mut p = sampled_wait();
            change(&mut p);
            let removed = p.forward_private_wires();
            assert!(!removed.contains(&3), "{case}");
            assert!(removed.contains(&5), "{case}");
            assert!(
                matches!(
                    p.processes[0].actions.as_slice(),
                    [
                        Action::Sample(3, _),
                        Action::Wait(0),
                        Action::IfFalse(_, 5),
                        _,
                        Action::Jump(6),
                        ..
                    ]
                ),
                "{case}"
            );
        }
        let mut p = sampled_wait();
        p.processes[0].actions.push(Action::Jump(0));
        assert!(p.forward_private_wires().is_empty());
    }

    fn private_logic() -> Plan {
        let mut p = plan(16);
        p.instances.push(super::super::Instance {
            path: vec![("child".into(), 0)],
            name: "child".into(),
            first: 2,
            indexed: false,
            scale: p.scale,
        });
        p
    }

    fn invert(i: usize) -> Expr {
        Expr {
            width: 1,
            signed: false,
            op: Op::Unary(celox_design::UnaryOp::BitNot, Box::new(read(i))),
        }
    }

    fn four_state_chain() -> Plan {
        let mut p = private_logic();
        for v in &mut p.variables {
            v.metadata.is_4state = true;
        }
        p.comb = vec![Stmt::Assign(2, invert(0)), Stmt::Assign(1, invert(2))];
        p
    }

    #[test]
    fn private_expression_moves_to_one_later_consumer() {
        let mut p = four_state_chain();
        p.comb.push(Stmt::Assign(3, invert(0)));
        p.feedback.push(super::super::Feedback {
            range: 2..3,
            signals: vec![3],
        });
        assert_eq!(p.simplify_for_storage(true), [2]);
        assert_eq!(p.feedback[0].range, 1..2);
        let [Stmt::Assign(1, e), Stmt::Assign(3, _)] = p.comb.as_slice() else {
            panic!("expected the output and the component")
        };
        let Op::Unary(_, arg) = &e.op else {
            panic!("output expression")
        };
        let Op::Unary(_, arg) = &arg.op else {
            panic!("inlined expression")
        };
        assert!(matches!(arg.op, Op::Read(0)));
    }

    #[test]
    fn private_expression_keeps_storage_for_conversions_and_shared_uses() {
        for case in 0..8 {
            let mut p = four_state_chain();
            match case {
                0 => p.variables[2].metadata.is_4state = false,
                1 => p.variables[2].metadata.width = 2,
                2 => {
                    let Stmt::Assign(_, e) = &mut p.comb[0] else {
                        unreachable!()
                    };
                    e.signed = true;
                }
                3 => p.ff.push((0, vec![Stmt::Assign(3, read(2))])),
                4 => {
                    p.aliases.insert(3, 2);
                }
                5 => {
                    let mut e = invert(2);
                    e.op = Op::Mux(Box::new(read(2)), Box::new(read(0)), Box::new(read(2)));
                    p.comb[1] = Stmt::Assign(1, e);
                }
                6 => p.feedback.push(super::super::Feedback {
                    range: 0..1,
                    signals: vec![2],
                }),
                _ => {}
            }
            assert!(p.simplify_for_storage(case != 7).is_empty(), "{case}");
            assert_eq!(p.comb.len(), 2);
        }
    }

    #[test]
    fn private_expression_keeps_the_value_read_before_an_intervening_write() {
        let mut p = four_state_chain();
        p.comb.insert(1, Stmt::Assign(0, invert(3)));
        assert!(p.simplify_for_storage(true).is_empty());
        assert_eq!(p.comb.len(), 3);
        let mut p = four_state_chain();
        p.call_writes.push(0);
        assert!(p.simplify_for_storage(true).is_empty());
        let mut p = four_state_chain();
        p.comb.swap(0, 1);
        assert!(p.simplify_for_storage(true).is_empty());
    }

    #[test]
    fn private_expression_limits_substitution_to_one_layer() {
        let mut p = four_state_chain();
        p.comb = vec![
            Stmt::Assign(2, invert(0)),
            Stmt::Assign(3, invert(2)),
            Stmt::Assign(4, invert(3)),
            Stmt::Assign(1, invert(4)),
        ];
        let mut removed = p.simplify_for_storage(true);
        removed.sort_unstable();
        assert_eq!(removed, [2, 4]);
        assert!(matches!(
            p.comb.as_slice(),
            [Stmt::Assign(3, _), Stmt::Assign(1, _)]
        ));
    }

    #[test]
    fn private_logic_prunes_only_the_dead_branch_of_a_shared_input() {
        let mut p = private_logic();
        p.comb = vec![
            Stmt::Assign(2, invert(0)),
            Stmt::Assign(3, invert(2)),
            Stmt::Assign(4, invert(3)),
            Stmt::Assign(5, invert(2)),
            Stmt::Assign(1, invert(5)),
            Stmt::Assign(6, invert(0)),
            Stmt::Assign(7, invert(6)),
            Stmt::Assign(8, invert(7)),
        ];
        p.feedback.push(super::super::Feedback {
            range: 6..7,
            signals: vec![7],
        });
        let mut removed = p.simplify_private_drivers();
        removed.sort_unstable();
        assert_eq!(removed, [3, 4, 8]);
        assert_eq!(p.comb.len(), 5);
        assert_eq!(p.feedback[0].range, 4..5);
        assert!(matches!(p.comb[4], Stmt::Assign(7, _)));
    }

    #[test]
    fn private_logic_pins_prior_values_aliases_and_non_combinational_users() {
        let mut p = private_logic();
        p.comb = vec![
            Stmt::Assign(2, invert(3)),
            Stmt::Assign(3, invert(0)), // read before its driver
            Stmt::Assign(4, invert(4)), // reads its own previous value
            Stmt::Assign(5, invert(0)),
            Stmt::Assign(5, invert(1)),
            Stmt::Assign(6, invert(0)),
            Stmt::Assign(7, invert(0)),
            Stmt::Assign(8, invert(0)),
            Stmt::Assign(9, invert(0)),
            Stmt::Assign(10, invert(0)),
            Stmt::Assign(11, invert(0)),
            Stmt::Assign(12, invert(0)),
            Stmt::Eval(read(12)),
        ];
        p.aliases.insert(6, 7);
        p.ff.push((0, vec![Stmt::Assign(13, read(8))]));
        p.call_writes.push(9);
        p.sample_shadows.push((10, 14));
        p.bindings.insert(11, 15);
        assert_eq!(p.simplify_private_drivers(), [2]);
        assert_eq!(p.comb.len(), 12);
    }

    #[test]
    fn private_logic_follows_forwarded_inputs_and_excludes_startup_and_hidden_roots() {
        let mut p = private_logic();
        p.comb = vec![
            Stmt::Assign(2, invert(0)),
            Stmt::Assign(3, read(2)),
            Stmt::Assign(1, invert(3)),
            Stmt::Assign(4, invert(0)),
        ];
        p.hidden_root = true;
        assert!(p.simplify_private_drivers().is_empty());
        p.hidden_root = false;
        p.startup
            .push(vec![super::super::Action::Assign(0, read(4))]);
        assert!(p.simplify_private_drivers().is_empty());
        p.startup.clear();
        assert_eq!(p.simplify_private_drivers(), [3, 4]);
        assert_eq!(p.comb.len(), 2);
        assert!(matches!(p.comb[0], Stmt::Assign(2, _)));
        let mut reads = Vec::new();
        p.comb[1].visit(&mut |i| reads.push(i), &mut |_| {});
        assert_eq!(reads, [2]);
    }

    #[test]
    fn private_logic_preserves_effectful_assignments_and_their_inputs() {
        let mut p = private_logic();
        let mut expr = read(0);
        expr.op = Op::Checked(0, Box::new(read(2)), Box::new(read(3)));
        p.comb = vec![
            Stmt::Assign(2, invert(0)),
            Stmt::Assign(3, invert(1)),
            Stmt::Assign(4, expr),
        ];
        assert!(p.simplify_private_drivers().is_empty());
        assert_eq!(p.comb.len(), 3);
    }

    #[test]
    fn forward_only_private_wires_with_ordered_readers() {
        let mut plan = plan(13);
        plan.instances.push(super::super::Instance {
            path: vec![("child".into(), 0)],
            name: "child".into(),
            first: 2,
            indexed: false,
            scale: plan.scale,
        });
        plan.comb = vec![
            Stmt::Assign(2, read(0)),
            Stmt::Assign(3, read(2)),
            Stmt::Assign(1, read(3)), // root output
            Stmt::Assign(4, read(5)), // source changes later
            Stmt::Assign(5, read(0)), // has an earlier reader
            Stmt::Assign(6, read(0)), // sampled by a clocked process
            Stmt::Assign(7, read(0)), // event alias
            Stmt::Assign(8, read(0)), // feedback member
            Stmt::Assign(9, read(0)), // four-state conversion
            Stmt::Assign(10, read(0)),
            Stmt::Assign(10, read(1)),  // multiple writers
            Stmt::Assign(11, read(12)), // indirectly mutable source
        ];
        plan.ff.push((0, vec![Stmt::Assign(12, read(6))]));
        plan.aliases.insert(7, 0);
        plan.call_writes.push(12);
        plan.variables[9].metadata.is_4state = true;
        plan.feedback.push(super::super::Feedback {
            range: 7..8,
            signals: vec![8],
        });
        assert_eq!(plan.forward_private_wires(), vec![2, 3]);
        assert!(matches!(
            &plan.comb[0],
            Stmt::Assign(
                1,
                Expr {
                    op: Op::Read(0),
                    ..
                }
            )
        ));
        assert_eq!(plan.feedback[0].range, 5..6);
        assert!(matches!(plan.comb[5], Stmt::Assign(8, _)));
    }

    #[test]
    fn forward_only_same_width_packed_copies_without_intermediate_resizing() {
        for width in [9, 32, 65, 513] {
            let mut p = plan(15);
            p.instances.push(super::super::Instance {
                path: vec![("child".into(), 0)],
                name: "child".into(),
                first: 2,
                indexed: false,
                scale: p.scale,
            });
            for variable in &mut p.variables {
                variable.metadata.width = width;
                variable.metadata.is_4state = true;
            }
            p.variables[4].metadata.is_4state = false;
            p.variables[5].metadata.width = width - 1;
            p.variables[10].metadata.value_kind = celox_design::ValueKind::StrRef;
            p.variables[11].metadata.value_kind = celox_design::ValueKind::ObjRef;
            p.variables[14].metadata.width = width + 1;
            let bus = |i| Expr { width, ..read(i) };
            let cast = |rhs| Expr {
                width,
                signed: true,
                op: Op::Unary(UnaryOp::Ident, Box::new(rhs)),
            };
            p.comb = vec![
                Stmt::Assign(2, bus(0)),
                Stmt::Assign(3, cast(bus(2))),
                Stmt::Assign(1, bus(3)), // root output
                Stmt::Assign(4, bus(0)), // four-state conversion
                Stmt::Assign(5, bus(0)), // target size differs
                Stmt::Assign(
                    6,
                    Expr {
                        width: width - 1,
                        ..read(0)
                    },
                ),
                Stmt::Assign(
                    7,
                    cast(Expr {
                        width: width - 1,
                        op: Op::Unary(UnaryOp::Ident, Box::new(bus(0))),
                        signed: false,
                    }),
                ),
                Stmt::Assign(8, bus(0)), // second writer
                Stmt::Assign(8, bus(1)),
                Stmt::Assign(9, bus(0)), // clocked read
                Stmt::Assign(10, bus(0)),
                Stmt::Assign(12, bus(11)),
                Stmt::Assign(13, bus(14)),
            ];
            p.ff.push((0, vec![Stmt::Assign(8, bus(9))]));
            assert_eq!(p.forward_private_wires(), vec![2, 3]);
            assert!(
                matches!(&p.comb[0], Stmt::Assign(1,Expr{op:Op::Read(0),width:w,..}) if *w==width)
            );
        }
    }

    #[test]
    fn forwarded_output_clocks_cross_only_intervening_instance_boundaries() {
        for dst in 0..8 {
            for src in 0..8 {
                if src == dst {
                    continue;
                }
                let mut plan = plan(8);
                // A child with no storage can share its first address
                // with another instance. Preserve the hierarchy order.
                let starts = [2, 2, 5];
                for (id, first) in starts.into_iter().enumerate() {
                    plan.instances.push(super::super::Instance {
                        path: vec![("child".into(), id)],
                        name: "child".into(),
                        first,
                        indexed: true,
                        scale: plan.scale,
                    });
                }
                plan.variables[dst].metadata.kind = DomainKind::ClockPosedge;
                plan.variables[src].var_kind = VariableKind::Output;
                plan.comb.push(Stmt::Assign(dst, read(src)));
                plan.ff.push((dst, vec![]));
                plan.bind_events(false).unwrap();
                let forwarded = starts.iter().any(|&first| dst < first && first <= src);
                let expected = if forwarded { src } else { dst };
                assert_eq!(plan.ff[0].0, expected, "{dst} <- {src}");
                assert_eq!(plan.aliases.get(&dst).copied(), forwarded.then_some(src));
                assert_eq!(plan.variables[expected].kind, DomainKind::ClockPosedge);
            }
        }
    }

    #[test]
    fn private_event_aliases_preserve_clocked_reads_and_trigger_identity() {
        let mut plan = plan(8);
        plan.instances.push(super::super::Instance {
            path: vec![("child".into(), 0)],
            name: "child".into(),
            first: 2,
            indexed: false,
            scale: plan.scale,
        });
        for variable in &mut plan.variables[..5] {
            variable.metadata.kind = DomainKind::ClockPosedge;
        }
        plan.comb = vec![
            Stmt::Assign(2, read(0)),
            Stmt::Assign(3, read(2)),
            Stmt::Assign(4, read(0)),
            Stmt::Assign(1, read(3)),
        ];
        plan.ff.push((3, vec![Stmt::Assign(5, read(4))]));
        plan.ff.push((4, vec![Stmt::Assign(6, read(7))]));
        plan.bind_events(false).unwrap();
        assert_eq!(plan.forward_private_wires(), vec![2, 3]);
        assert_eq!(plan.aliases[&3], 0);
        assert_eq!(plan.aliases[&4], 0);
        assert!(plan.ff.iter().all(|(clock, _)| *clock == 0));
        assert!(matches!(plan.comb[0], Stmt::Assign(4, _)));
        assert!(matches!(
            plan.comb[1],
            Stmt::Assign(
                1,
                Expr {
                    op: Op::Read(0),
                    ..
                }
            )
        ));
    }

    #[test]
    fn sibling_clocks_share_a_settled_driver_only_for_identical_edges() {
        use celox_design::{InitialStateData, InitialStateValue};
        let mut plan = plan(24);
        plan.instances.push(super::super::Instance {
            path: vec![("child".into(), 0)],
            name: "child".into(),
            first: 2,
            indexed: false,
            scale: plan.scale,
        });
        for clock in 2..=9 {
            plan.variables[clock].metadata.kind = DomainKind::ClockPosedge;
            plan.comb.push(Stmt::Assign(clock, read(0)));
            plan.ff
                .push((clock, vec![Stmt::Assign(clock + 10, read(1))]));
        }
        plan.variables[4].metadata.kind = DomainKind::ClockNegedge;
        for clock in [2, 3, 4, 5, 6, 7, 8, 9] {
            plan.initial.push(InitialStateValue {
                address: clock,
                data: InitialStateData::Packed {
                    value: u8::from(clock == 5).into(),
                    mask: 0u8.into(),
                    written_mask: 1u8.into(),
                },
            });
        }
        plan.comb.push(Stmt::Assign(20, read(6)));
        plan.sample_shadows.push((20, 11));
        plan.ff
            .push((7, vec![Stmt::Active(Box::new(Stmt::Assign(21, read(1))))]));
        plan.ff.push((8, vec![Stmt::Assign(22, read(8))]));
        plan.reset_clock_map.insert(23, 9);
        // An input port further down the hierarchy already tracks clock 3.
        plan.variables[10].metadata.kind = DomainKind::ClockPosedge;
        plan.aliases.insert(10, 3);
        plan.comb.push(Stmt::Assign(10, read(3)));
        assert_eq!(plan.forward_private_wires(), vec![10, 3]);
        assert_eq!(plan.aliases[&10], 2);
        assert_eq!(plan.aliases[&3], 2);
        assert_eq!(
            plan.ff.iter().map(|(clock, _)| *clock).collect::<Vec<_>>(),
            [2, 2, 4, 5, 6, 7, 8, 9, 7, 8]
        );
        assert!(matches!(
            plan.comb[0],
            Stmt::Assign(
                2,
                Expr {
                    op: Op::Read(0),
                    ..
                }
            )
        ));
        let mut events = EventTopology::default();
        plan.populate_edges(&mut events, |i| i);
        assert_eq!(events.ordered_events, [2, 4, 5, 6, 7, 8, 9]);
    }

    #[test]
    fn private_clock_lanes_share_only_the_same_unconditional_broadcast() {
        for (extra, expected) in [(None, vec![3, 5]), (Some(1), vec![])] {
            let mut p = plan(18);
            p.instances.push(super::super::Instance {
                path: vec![("child".into(), 0)],
                name: "child".into(),
                first: 2,
                indexed: false,
                scale: p.scale,
            });
            p.variables[1].metadata.width = 6;
            p.variables[1].metadata.is_4state = true;
            let store = |start: u8, signed| {
                Stmt::Store(
                    1,
                    Expr {
                        op: Op::Const(start.into(), 0u8.into()),
                        width: 4,
                        signed: false,
                    },
                    2,
                    Expr {
                        width: 2,
                        signed,
                        op: Op::Unary(UnaryOp::Ident, Box::new(read(0))),
                    },
                )
            };
            let mut writes = vec![store(4, false), store(0, true), store(2, true)];
            if let Some(start) = extra {
                writes.push(store(start, true));
            }
            p.comb.push(Stmt::Parallel(writes));
            for clock in 2..8 {
                p.variables[clock].metadata.kind = DomainKind::ClockPosedge;
                p.variables[clock].metadata.is_4state = true;
                p.comb.push(Stmt::Assign(
                    clock,
                    Expr {
                        op: Op::Select(
                            Box::new(Expr {
                                width: 6,
                                ..read(1)
                            }),
                            clock - 2,
                        ),
                        ..read(0)
                    },
                ));
                p.ff.push((clock, vec![Stmt::Assign(clock + 6, read(0))]));
            }
            assert_eq!(p.forward_private_wires(), expected);
            let clocks = p.ff.iter().map(|(id, _)| *id).collect::<Vec<_>>();
            assert_eq!(
                clocks,
                if extra.is_none() {
                    [2, 2, 4, 4, 6, 7]
                } else {
                    [2, 3, 4, 5, 6, 7]
                }
            );
        }
    }

    #[test]
    fn clock_selects_share_the_same_lane_or_a_private_sign_extension() {
        for (signed, input_width, procedural, expected) in [
            (true, 1, false, [2, 2, 2, 2]),
            (false, 1, false, [2, 3, 3, 5]),
            (true, 2, false, [2, 3, 3, 5]),
            (true, 1, true, [2, 3, 3, 5]),
        ] {
            let mut p = plan(12);
            p.instances.push(super::super::Instance {
                path: vec![("child".into(), 0)],
                name: "child".into(),
                first: 1,
                indexed: false,
                scale: p.scale,
            });
            for var in &mut p.variables {
                var.metadata.is_4state = true;
            }
            p.variables[0].metadata.width = input_width;
            p.variables[1].metadata.width = 4;
            let extension = Expr {
                width: 4,
                signed,
                op: Op::Unary(
                    UnaryOp::Ident,
                    Box::new(Expr {
                        width: input_width,
                        ..read(0)
                    }),
                ),
            };
            p.comb.push(Stmt::Assign(
                1,
                Expr {
                    width: 4,
                    signed: false,
                    op: Op::Unary(UnaryOp::Ident, Box::new(extension)),
                },
            ));
            if procedural {
                p.procedural_outputs.push(1);
            }
            for (clock, bit) in (2..6).zip([2, 0, 0, 3]) {
                p.variables[clock].metadata.kind = DomainKind::ClockPosedge;
                p.comb.push(Stmt::Assign(
                    clock,
                    Expr {
                        op: Op::Select(
                            Box::new(Expr {
                                width: 4,
                                ..read(1)
                            }),
                            bit,
                        ),
                        ..read(0)
                    },
                ));
                p.ff.push((clock, vec![Stmt::Assign(clock + 4, read(11))]));
            }
            let removed = p.forward_private_wires();
            assert_eq!(p.ff.iter().map(|(id, _)| *id).collect::<Vec<_>>(), expected);
            assert_eq!(
                removed,
                if expected[1] == 2 {
                    vec![3, 4, 5]
                } else {
                    vec![4]
                }
            );
            assert_eq!(p.comb.len() + removed.len(), 5);
        }
    }

    #[test]
    fn clock_bus_copies_follow_complete_private_broadcasts() {
        let store = |bus, bit: u8, value: Expr| {
            Stmt::Store(
                bus,
                Expr {
                    op: Op::Const(bit.into(), 0u8.into()),
                    width: 4,
                    signed: false,
                },
                value.width,
                value,
            )
        };
        let select = |bus, width, bit| Expr {
            op: Op::Select(Box::new(Expr { width, ..read(bus) }), bit),
            ..read(0)
        };
        let repeat = |bit| Expr {
            op: Op::Unary(UnaryOp::Ident, Box::new(select(4, 2, bit))),
            signed: true,
            width: 2,
        };
        let make = |second| {
            let mut p = plan(15);
            p.instances.push(super::super::Instance {
                path: vec![("child".into(), 0)],
                name: "child".into(),
                first: 2,
                indexed: false,
                scale: p.scale,
            });
            for var in &mut p.variables {
                var.metadata.is_4state = true;
            }
            p.variables[4].metadata.width = 2;
            p.variables[5].metadata.width = 4;
            p.comb.extend([
                Stmt::Assign(2, read(0)),
                Stmt::Assign(3, read(second)),
                Stmt::Parallel(vec![store(4, 0, read(2)), store(4, 1, read(3))]),
                Stmt::Parallel(vec![store(5, 0, repeat(0)), store(5, 2, repeat(1))]),
            ]);
            for bit in 0..4 {
                let clk = 6 + bit;
                p.variables[clk].metadata.kind = DomainKind::ClockPosedge;
                p.comb.push(Stmt::Assign(clk, select(5, 4, bit)));
                p.ff.push((clk, vec![Stmt::Assign(10 + bit, read(14))]));
            }
            p
        };
        let clocks = |mut p: Plan| {
            p.forward_private_wires();
            p.ff.into_iter().map(|(clk, _)| clk).collect::<Vec<_>>()
        };
        assert_eq!(clocks(make(0)), [6, 6, 6, 6]);
        assert_eq!(clocks(make(1)), [6, 6, 8, 8]);
        let mut procedural = make(0);
        procedural.procedural_outputs.push(4);
        assert_eq!(clocks(procedural), [6, 6, 8, 8]);
        let mut overlap = make(0);
        overlap.comb[2] = Stmt::Parallel(vec![store(4, 0, read(2)), store(4, 0, read(3))]);
        assert_eq!(clocks(overlap), [6, 6, 8, 8]);
        let mut partial = make(0);
        partial.comb[2] = Stmt::Parallel(vec![store(4, 0, read(2))]);
        assert_eq!(clocks(partial), [6, 6, 8, 8]);
        let mut later = make(0);
        later.comb.push(Stmt::Assign(
            4,
            Expr {
                width: 2,
                ..read(1)
            },
        ));
        assert_eq!(clocks(later), [6, 6, 8, 8]);
        let mut array = make(1);
        array.variables[5].metadata.array_dims = vec![1];
        assert_eq!(clocks(array.clone()), [6, 6, 8, 8]);
        array.variables[5].metadata.array_dims = vec![2];
        assert_eq!(clocks(array), [6, 7, 8, 9]);
    }

    #[test]
    fn clock_batches_keep_their_own_settled_driver() {
        use crate::direct::{Action, Process};

        for (process_count, samples, expected, drivers) in [
            (1, 1024, [1; 9], 1),
            (64, 1, [1; 9], 1),
            (64, 256, [1; 9], 1),
            // Four siblings exactly fill the 4096-sample budget.
            (64, 1024, [1, 1, 1, 1, 5, 5, 5, 5, 9], 3),
            (64, 1025, [1, 1, 1, 4, 4, 4, 7, 7, 7], 3),
        ] {
            let mut plan = plan(20);
            plan.instances.push(super::super::Instance {
                path: vec![("child".into(), 0)],
                name: "child".into(),
                first: 1,
                indexed: false,
                scale: plan.scale,
            });
            for clock in 1..=9 {
                plan.variables[clock].metadata.kind = DomainKind::ClockPosedge;
                plan.comb.push(Stmt::Assign(clock, read(0)));
                plan.ff
                    .push((clock, vec![Stmt::Assign(clock + 9, read(19)); samples]));
            }
            plan.processes.extend((0..process_count).map(|id| Process {
                sv_index: Some(id),
                deadline: None,
                assertion: false,
                program: None,
                frame: None,
                origin: Default::default(),
                kind: Default::default(),
                actions: vec![Action::Finish],
                repeats: false,
                arms_before_initial: false,
                waits: vec![],
            }));
            plan.forward_private_wires();
            for (index, (clock, _)) in plan.ff.iter().enumerate() {
                assert_eq!(*clock, expected[index]);
                let signal = index + 1;
                assert_eq!(*plan.aliases.get(&signal).unwrap_or(&signal), *clock);
                assert!(
                    plan.comb
                        .iter()
                        .any(|s| matches!(s, Stmt::Assign(i, _) if i==clock))
                );
            }
            assert_eq!(plan.comb.len(), drivers);
        }
    }

    #[test]
    fn collapsing_clock_copies_keeps_port_listeners_in_place() {
        use crate::direct::{Action, Process};
        use celox_design::CounterKind;

        let mut plan = plan(3);
        plan.variables[1].var_kind = VariableKind::Input;
        plan.comb = vec![Stmt::Assign(1, read(0)), Stmt::Assign(2, read(0))];
        for signal in [1, 2, 0] {
            plan.processes.push(Process {
                sv_index: Some(signal),
                deadline: None,
                assertion: false,
                program: None,
                frame: None,
                origin: Default::default(),
                kind: Default::default(),
                actions: vec![Action::Wait(0)],
                repeats: true,
                arms_before_initial: false,
                waits: vec![vec![(signal, CounterKind::Rises)]],
            });
        }
        let mut origins = [1, 2, 0];
        let plan = plan
            .try_schedule_with_swaps(|i, j| origins.swap(i, j))
            .unwrap();
        let order: Vec<_> = plan.processes.iter().map(|p| p.sv_index.unwrap()).collect();
        assert_eq!(order, [1, 0, 2]);
        assert_eq!(origins, [1, 0, 2]);
        for process in &plan.processes {
            assert_eq!(process.waits[0], [(0, CounterKind::Rises)]);
        }
    }

    #[test]
    fn gated_and_divided_edges_follow_distinct_commit_phases() {
        let mut plan = plan(7);
        plan.comb.push(Stmt::Assign(
            0,
            Expr {
                width: 1,
                signed: false,
                op: Op::Binary(BinaryOp::And, Box::new(read(2)), Box::new(read(3))),
            },
        ));
        plan.ff.push((0, vec![Stmt::Assign(1, read(4))]));
        plan.ff.push((1, vec![Stmt::Assign(5, read(1))]));
        plan.ff.push((2, vec![Stmt::Assign(4, read(5))]));
        plan.variables[6].metadata.kind = DomainKind::ClockNegedge;
        let mut events = EventTopology::default();
        plan.populate_edges(&mut events, |i| i);
        assert_eq!(events.ordered_events, [2, 0, 1, 6]);
        assert_eq!(events.derived_events[&2], [1]);
        assert_eq!(events.derived_events[&0], [1]);
        let gate = &events.combinational_derived[&2][0];
        assert_eq!(gate.clock, 0);
        assert_eq!(gate.inputs.as_deref(), Some([0, 2, 3].as_slice()));
        assert_eq!(
            gate.gate,
            Some(vec![
                GateOp::Source,
                GateOp::Load {
                    address: 3,
                    lsb: 0,
                    width: 1
                },
                GateOp::And,
            ])
        );
        assert!(events.independent_derived.contains(&2));
        assert!(!events.level_unread_by_domain.contains(&1));
        assert!(events.combinationally_read.contains(&2));
    }

    #[test]
    fn aliased_clock_and_feedback_require_coincident_sampling() {
        let mut plan = plan(5);
        plan.aliases.insert(1, 0);
        plan.comb.push(Stmt::Assign(1, read(0)));
        plan.comb.push(Stmt::Assign(2, read(1)));
        plan.ff.push((2, vec![Stmt::Assign(3, read(4))]));
        plan.ff.push((0, vec![Stmt::Assign(4, read(3))]));
        let mut events = EventTopology::default();
        plan.populate_edges(&mut events, |i| i + 10);
        assert_eq!(events.ordered_events, [10, 12]);
        assert_eq!(events.combinational_derived[&10][0].clock, 12);
        assert!(events.independent_derived.is_empty());
        assert!(events.derived_events.is_empty());
    }
}
