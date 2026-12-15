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

pub(super) fn observed(process: &sv::ir::CombProcess) -> bool {
    process.kind() == CombProcessKind::AlwaysLatch
        || (process.kind() == CombProcessKind::AlwaysComb
            || process.explicit_sensitivity().is_some())
            && has_draw(process.body())
}

pub(super) fn lower(
    ctx: &mut Context<'_>,
    plan: &mut Plan,
    process: &sv::ir::CombProcess,
    mut inputs: Vec<(usize, usize, usize)>,
    feedback: bool,
    seed: impl FnOnce() -> Option<u32>,
) -> Option<Stmt> {
    // A charge-storage net has a separate conditional store for
    // each bit. All stores run on the same input transition.
    if process.kind() == CombProcessKind::AlwaysLatch
        && !has_draw(process.body())
        && !matches!(process.body(),[SourceStmt::If{then_body,..}] if has_draw(then_body))
    {
        let body = Stmt::Block(ctx.ordered_body(process.body(), Driver::Comb)?);
        let mut self_read = false;
        body.visit(&mut |_| {}, &mut |v| {
            let before = inputs.len();
            inputs.retain(|&(i, _, _)| i != v);
            self_read |= before != inputs.len();
        });
        if self_read && !feedback {
            return None;
        }
        return observer(plan, inputs, body);
    }
    let (enable, body) = if process.kind() == CombProcessKind::AlwaysLatch {
        let [
            SourceStmt::If {
                condition,
                then_body,
                else_body,
            },
        ] = process.body()
        else {
            return None;
        };
        if !else_body.is_empty() {
            return None;
        }
        (Some(ctx.condition(condition)?), then_body.as_slice())
    } else {
        (None, process.body())
    };
    let (name, _) = single_store(body)?;
    let (target, _) = ctx.target(name, Driver::Comb)?;
    if feedback && process.kind() == CombProcessKind::AlwaysLatch {
        // The implicit event expression excludes variables written here.
        inputs.retain(|&(id, _, _)| id != target);
    } else if inputs.iter().any(|&(id, _, _)| id == target) {
        return None;
    }
    let store = if has_draw(body) {
        assignment(ctx, plan, body, seed()?)?
    } else {
        ctx.statement(&body[0], Driver::Comb)?
    };
    let body = match enable {
        Some(cond) => Stmt::If(cond, vec![store], Vec::new()),
        None => store,
    };
    if process.explicit_sensitivity().is_some() {
        // The interpreter arms four-state @(...) at declaration values.
        // Two-state mode runs it once at time zero.
        return Some(Stmt::OnChange(inputs, vec![body], None));
    }
    observer(plan, inputs, body)
}

pub(super) fn observed_comb(
    ctx: &mut Context<'_>,
    plan: &mut Plan,
    process: &sv::ir::CombProcess,
    body: Stmt,
    seed: Option<u32>,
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
    let body = if seed.is_some() {
        Stmt::RandomStream {
            state: slot(plan, "urandom_state", 33, false)?,
            seed,
            body: vec![body],
        }
    } else {
        body
    };
    observer(plan, inputs, body)
}

// Independent outputs can feed different points of the same combinational
// graph. Project only pure assignment trees, never duplicate calls or split
// a read after a procedural write.
pub(super) fn partition(stmt: &Stmt) -> Option<Vec<Stmt>> {
    fn pure(expr: &Expr) -> bool {
        match &expr.op {
            Op::Const(..) | Op::Read(_) => true,
            Op::Unary(_, a) | Op::Select(a, _) => pure(a),
            Op::Binary(_, a, b) | Op::Slice(a, b) => pure(a) && pure(b),
            Op::Mux(c, a, b) => pure(c) && pure(a) && pure(b),
            Op::Concat(parts) => parts.iter().all(pure),
            _ => false,
        }
    }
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
    body: Stmt,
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
    Some(Stmt::OnChange(inputs, vec![body], Some(base)))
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

fn single_store(body: &[SourceStmt]) -> Option<(&str, &SourceExpr)> {
    match body {
        [
            SourceStmt::Assign {
                lhs: sv::ir::LValue::Ident(name),
                rhs,
                nonblocking: false,
            },
        ] => Some((name, rhs)),
        _ => None,
    }
}

// A single unconditional call per assignment, optionally added to one
// identifier. Neither operand can short circuit or draw from the same stream.
fn draw(rhs: &SourceExpr) -> Option<(&[Option<SourceExpr>], Option<&SourceExpr>)> {
    let (call, addend) = match rhs {
        SourceExpr::Binary {
            left,
            op: sv::ir::BinaryOp::Add,
            right,
        } => match (&**left, &**right) {
            (id @ SourceExpr::Ident(_), call) | (call, id @ SourceExpr::Ident(_)) => {
                (call, Some(id))
            }
            _ => return None,
        },
        _ => (rhs, None),
    };
    match call {
        SourceExpr::Call {
            callee: sv::ir::Callee::System(sv::ir::SystemFunction::UrandomRange),
            args,
            ..
        } => Some((args, addend)),
        _ => None,
    }
}

pub(super) fn has_draw(body: &[SourceStmt]) -> bool {
    single_store(body).is_some_and(|(_, rhs)| draw(rhs).is_some())
}

fn assignment(
    ctx: &mut Context<'_>,
    plan: &mut Plan,
    body: &[SourceStmt],
    seed: u32,
) -> Option<Stmt> {
    let (name, rhs) = single_store(body)?;
    let (dest, width) = ctx.target(name, Driver::Comb)?;
    let (args, addend) = draw(rhs)?;
    let bound = |arg: &SourceExpr| {
        let SourceExpr::Literal(literal) = arg else {
            return None;
        };
        let value = sv::typecheck::parse_integral_literal(literal)?;
        if value.width != 32 || value.mask != BigUint::default() {
            return None;
        }
        u32::try_from(value.value).ok()
    };
    let (max, min) = match args {
        [Some(max)] => (bound(max)?, 0),
        [Some(max), Some(min)] => (bound(max)?, bound(min)?),
        _ => return None,
    };
    // An extra time-zero settle can change the visible sequence of a
    // non-singleton range. Keep those calls on the full process scheduler.
    if max != min {
        return None;
    }
    let state = slot(plan, "urandom_state", 32, false)?;
    plan.initial.push(InitialStateValue {
        address: state,
        data: InitialStateData::Packed {
            value: seed.into(),
            mask: BigUint::default(),
            written_mask: u32::MAX.into(),
        },
    });
    // As in ff/random.rs, advance the stream even for a singleton. Install
    // the seed explicitly so that a draw of zero is never mistaken for it.
    let read = Expr {
        width: 32,
        signed: false,
        op: Op::Read(state),
    };
    let literal = |n: u64, width| Expr {
        width,
        signed: false,
        op: Op::Const(n.into(), BigUint::default()),
    };
    let binary = |op, a: Expr, b: Expr| Expr {
        width: a.width,
        signed: false,
        op: Op::Binary(op, Box::new(a), Box::new(b)),
    };
    let next = binary(
        BinaryOp::Add,
        binary(
            BinaryOp::Mul,
            read.clone(),
            literal(URANDOM_MULTIPLIER.into(), 32),
        ),
        literal(URANDOM_INCREMENT.into(), 32),
    );
    let span = u64::from(max - min) + 1;
    let scaled = binary(BinaryOp::Mul, resize(read, 64, false), literal(span, 64));
    let offset = Expr {
        width: 32,
        signed: false,
        op: Op::Select(Box::new(scaled), 32),
    };
    let mut result = binary(BinaryOp::Add, offset, literal(min.into(), 32));
    if let Some(id) = addend {
        let common = 32.max(width).max(ctx.natural(id)?.0);
        result = binary(
            BinaryOp::Add,
            ctx.sized(id, common, false)?,
            resize(result, common, false),
        );
    }
    Some(Stmt::Block(vec![
        Stmt::Assign(state, next),
        Stmt::Assign(dest, resize(result, width, false)),
    ]))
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
            assert_eq!(child.processes.len(), 1);
            assert_eq!(child.processes[0].kind, ProcessKind::Final);
            assert_eq!(child.comb.len(), 3);
            let mut seeds = HashSet::default();
            for stmt in &child.comb {
                let Stmt::OnChange(inputs, body, observer) = stmt else {
                    panic!()
                };
                let assignment = match body.as_slice() {
                    [Stmt::If(_, yes, no)] if no.is_empty() => &yes[0],
                    [store] => store,
                    _ => panic!(),
                };
                let Stmt::Block(stores) = assignment else {
                    panic!()
                };
                let [Stmt::Assign(slot, next), Stmt::Assign(target, _)] = stores.as_slice() else {
                    panic!()
                };
                assert_eq!(observer.is_none(), *target == 3);
                assert_eq!(inputs.len(), if *target == 4 { 2 } else { 1 });
                let mut reads = Vec::new();
                next.reads(&mut |i| reads.push(i));
                assert_eq!(reads, [*slot]);
                let value = child.initial.iter().find(|v| v.address == *slot).unwrap();
                let InitialStateData::Packed { value, .. } = &value.data else {
                    panic!()
                };
                seeds.insert(value);
            }
            assert_eq!(seeds.len(), 3);
        }
        assert!(plan(&source.replace("(0, 0)", "(3, 0)"), false).is_none());
    }
}
