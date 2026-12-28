//! Procedures whose state persists between combinational activations.
use super::*;
use celox_design::{EVENT_COUNTER_WIDTH, VariableMetadata};

// Hidden automatic variables are private to one activation. A branch
// need not initialize a local declared only inside that branch.
pub(super) fn mark_locals(stmt: &mut Stmt, vars: &HashMap<SourceVarId, SvVariable>) {
    match stmt {
        Stmt::Assign(i, _) | Stmt::Store(i, ..)
            if vars.get(&SourceVarId(*i as u32)).is_some_and(|v| v.hidden) =>
        {
            let store = std::mem::replace(stmt, Stmt::Break);
            *stmt = Stmt::Blocking(Box::new(store));
        }
        Stmt::Block(body) | Stmt::Call(body) => {
            for s in body {
                mark_locals(s, vars);
            }
        }
        Stmt::If(_, a, b) => {
            for s in a.iter_mut().chain(b) {
                mark_locals(s, vars);
            }
        }
        _ => {}
    }
}

pub(super) fn observed_comb(
    ctx: &mut Context<'_>,
    plan: &mut Plan,
    process: &sv::ir::CombProcess,
    body: Vec<Stmt>,
) -> Option<Stmt> {
    let tables = procedural::ModuleTables::new(ctx.module, SharedAlways::default());
    let mut warnings = Vec::new();
    let pm = procedural::ProcModule::new(
        ctx.module,
        &tables,
        ctx.variables,
        ctx.names,
        ctx.constants,
        ctx.parameters,
        ctx.four_state,
        &mut warnings,
    );
    let mut inputs: Vec<_> = pm
        .comb_reads(process)
        .into_iter()
        .map(|a| {
            (
                a.id.0 as usize,
                a.access.lsb,
                a.access.msb - a.access.lsb + 1,
            )
        })
        .collect();
    inputs.sort_unstable();
    observer(plan, inputs, body)
}

pub(super) fn pure(expr: &Expr) -> bool {
    match &expr.op {
        Op::Const(..) | Op::Read(_) => true,
        Op::Unary(_, a) | Op::Select(a, _) => pure(a),
        Op::Binary(_, a, b) | Op::Slice(a, b) => pure(a) && pure(b),
        Op::Mux(c, a, b) | Op::ElementMux(_, c, a, b) => pure(c) && pure(a) && pure(b),
        Op::Concat(parts) => parts.iter().all(pure),
        _ => false,
    }
}

pub(super) type Aliases = Vec<Vec<usize>>;

pub(super) fn bound_slots(len: usize, groups: &Aliases) -> Vec<usize> {
    let mut slots: Vec<_> = (0..len).collect();
    for group in groups {
        for &i in &group[1..] {
            slots[i] = group[0];
        }
    }
    slots
}

/// A conditional write retains state only if an actual instance still
/// needs the old bits after its port connections are applied.
pub(super) fn retains(stmt: &Stmt, vars: &[VariableInfo], aliases: &[Aliases]) -> bool {
    stmt.retains(vars)
        && (aliases.is_empty()
            || aliases.iter().any(|groups| {
                if groups.is_empty() {
                    return true;
                }
                let slots = bound_slots(vars.len(), groups);
                stmt.retains_after_binding(vars, &slots)
            }))
}

pub(super) fn writes_aliases(stmt: &Stmt, aliases: &[Aliases]) -> bool {
    if aliases.is_empty() {
        return false;
    }
    let mut writes = HashSet::default();
    stmt.visit(&mut |_| {}, &mut |v| {
        writes.insert(v);
    });
    aliases.iter().flatten().any(|group| {
        group
            .iter()
            .filter(|i| writes.contains(*i))
            .nth(1)
            .is_some()
    })
}

// Independent outputs can feed different points of the same combinational
// graph. Project only pure assignment trees, never duplicate calls or split
// a read after a procedural write.
pub(super) fn partition(stmt: &Stmt) -> Option<Vec<Stmt>> {
    fn project(body: &[Stmt], dest: usize) -> Option<Vec<Stmt>> {
        let mut result = Vec::new();
        for s in body {
            match s {
                Stmt::Assign(i, e) if pure(e) => {
                    if *i == dest {
                        result.push(s.clone());
                    }
                }
                Stmt::Block(b) => result.extend(project(b, dest)?),
                Stmt::If(c, a, b) if pure(c) => {
                    let a = project(a, dest)?;
                    let b = project(b, dest)?;
                    if !a.is_empty() || !b.is_empty() {
                        result.push(Stmt::If(c.clone(), a, b));
                    }
                }
                _ => return None,
            }
        }
        Some(result)
    }
    let mut reads = HashSet::default();
    let mut writes = std::collections::BTreeSet::new();
    stmt.visit(
        &mut |i| {
            reads.insert(i);
        },
        &mut |i| {
            writes.insert(i);
        },
    );
    if writes.len() < 2 || writes.iter().any(|v| reads.contains(v)) {
        return None;
    }
    writes
        .into_iter()
        .map(|dest| project(std::slice::from_ref(stmt), dest).map(Stmt::Block))
        .collect()
}

pub(super) fn observer(
    plan: &mut Plan,
    inputs: Vec<(usize, usize, usize)>,
    body: Vec<Stmt>,
) -> Option<Stmt> {
    // A persistent observer runs at startup in either state mode. Each
    // input has a snapshot and two counters to retain intermediate pulses.
    let base = slot(plan, "comb_ran", 1, false)?;
    for &(i, _, width) in &inputs {
        let logic = plan.variables[i].is_4state;
        slot(plan, "comb_input", width, logic)?;
        slot(plan, "comb_changes", EVENT_COUNTER_WIDTH, false)?;
        slot(plan, "comb_seen", EVENT_COUNTER_WIDTH, false)?;
    }
    Some(Stmt::OnChange(inputs, body, Some(base)))
}

pub(in crate::lowering) fn slot(
    plan: &mut Plan,
    name: &str,
    width: usize,
    is_4state: bool,
) -> Option<usize> {
    let index = plan.variables.len();
    plan.variables.push(VariableInfo {
        id: SourceVarId(index.try_into().ok()?),
        path: vec![format!("${name}[{index}]")],
        var_kind: VariableKind::Variable,
        signed: false,
        metadata: VariableMetadata {
            width,
            is_4state,
            kind: DomainKind::Other,
            type_kind: PortTypeKind::Logic,
            array_dims: Vec::new(),
            value_kind: celox_design::ValueKind::Bits,
        },
        packed_dims: vec![width],
        packed_ranges: vec![(width as i128 - 1, 0)],
        unpacked_ranges: Vec::new(),
    });
    Some(index)
}

/// A clocked or combinational process has no activation frame. Give it
/// one slot per stream it actually uses, just like a timed procedure.
pub(super) fn streams(
    ctx: &mut Context<'_>,
    plan: &mut Plan,
    process: sv::ir::ProcessId,
    mut body: Vec<Stmt>,
    seed: impl FnOnce() -> u32,
) -> Option<Vec<Stmt>> {
    use staging::StreamKind;
    let mut wrap = |kind, seed, body| {
        let (name, width) = match kind {
            StreamKind::Signed => ("random_seed", 32),
            StreamKind::Unsigned => ("urandom_state", 33),
        };
        let state = slot(plan, name, width, false)?;
        if ctx.diagnostic.staged {
            ctx.streams
                .insert((process, kind), plan.variables[state].id);
        }
        Some(vec![Stmt::RandomStream { state, seed, body }])
    };
    if std::mem::take(&mut ctx.rtl_random) {
        body = wrap(StreamKind::Unsigned, Some(seed()), body)?;
    }
    if std::mem::take(&mut ctx.signed_random) {
        body = wrap(StreamKind::Signed, None, body)?;
    }
    Some(body)
}

#[cfg(test)]
mod tests {
    use super::*;
    use celox_design::ProcessKind;

    fn plan(source: &str, four_state: bool) -> Option<Plan> {
        let ir = sv::analyze_source(source, Path::new("observed.sv")).unwrap();
        super::super::lower(&ir.modules()[0], four_state, Interpretation::Timed)?.schedule()
    }

    #[test]
    fn guarded_latch_retains_only_when_explicit_and_without_feedback() {
        let source = "module Top(input logic en, d, output logic q);
                      always_latch if (en) q = d;
                      endmodule";
        let latch = plan(source, true).unwrap();
        assert!(matches!(&latch.comb[..],
            [Stmt::OnChange(inputs, _, Some(_))] if inputs == &[(0, 0, 1), (1, 0, 1)]
        ));
        assert!(plan(&source.replace("always_latch", "always_comb"), true).is_none());
        assert!(plan(&source.replace("q = d", "q = ~q"), true).is_none());
    }

    #[test]
    fn final_does_not_change_the_startup_or_streams_of_level_procedures() {
        let source = "module Child(input int seed, input bit en, output int a, b, q);
                      always_comb a = seed + $urandom_range(0, 0);
                      always @(seed) b = seed + $urandom_range(0, 0);
                      always_latch if (en) q = seed + $urandom_range(0, 0);
                      final $display(\"final=%0d\", a);
                      endmodule";
        for four_state in [false, true] {
            let child = plan(source, four_state).unwrap();
            assert_eq!(child.processes.len(), 2);
            let waiter = child
                .processes
                .iter()
                .find(|p| p.kind == ProcessKind::Regular)
                .unwrap();
            assert_eq!(waiter.waits.len(), 1);
            assert!(child.processes.iter().any(|p| p.kind == ProcessKind::Final));
            assert_eq!(child.comb.len(), 2);
            let mut seeds = HashSet::default();
            seeds.insert(waiter.frame.as_ref().unwrap().seed);
            for stmt in &child.comb {
                let Stmt::OnChange(inputs, body, Some(_)) = stmt else {
                    panic!()
                };
                let [
                    Stmt::RandomStream {
                        state,
                        seed: Some(seed),
                        body,
                    },
                ] = body.as_slice()
                else {
                    panic!()
                };
                assert_eq!(
                    inputs.len(),
                    if matches!(body.as_slice(), [Stmt::If(..)]) {
                        2
                    } else {
                        1
                    }
                );
                assert_eq!(child.variables[*state].metadata.width, 33);
                seeds.insert(*seed);
            }
            assert_eq!(seeds.len(), 3);
        }
        for four in [false, true] {
            assert!(plan(&source.replace("(0, 0)", "(3, 0)"), four).is_some());
        }
    }
}
