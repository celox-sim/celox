//! Bind IEEE 1800-2023 10.6.2 procedural overrides before scheduling.
use super::*;

#[derive(Default)]
struct Slots {
    enable: Option<usize>,
    value: Option<usize>,
    hold: Option<usize>,
    foreign: bool,
    stored: bool,
}

// Both execution paths use the target chosen when declaring the slots.
// Only the analyzer deals with the names of companion signals.
pub(super) fn collect(
    variables: &HashMap<SourceVarId, SvVariable>,
) -> Option<HashMap<usize, Force>> {
    let mut controls = HashMap::<usize, Slots>::default();
    for (&slot, variable) in variables {
        let Some(control) = variable.force_control else {
            continue;
        };
        let slot = slot.0 as usize;
        let slots = controls.entry(control.target.0 as usize).or_default();
        slots.foreign = control.foreign;
        slots.stored = control.stored;
        match control.role {
            ForceSlotRole::Enable => slots.enable = Some(slot),
            ForceSlotRole::Value => slots.value = Some(slot),
            ForceSlotRole::Hold => slots.hold = Some(slot),
        }
    }
    controls
        .into_iter()
        .map(|(target, s)| {
            Some((
                target,
                Force {
                    target,
                    enable: s.enable?,
                    value: s.value?,
                    hold: s.hold,
                    foreign: s.foreign,
                    stored: s.stored,
                },
            ))
        })
        .collect()
}

impl Context<'_> {
    /// Continuous drivers are resolved after connecting the whole hierarchy.
    /// A queued NBA uses the controls at publication, not at sampling.
    pub(super) fn force_mask(&self, i: usize, driver: Driver) -> Option<Force> {
        let mut control = *self.forces.get(&i)?;
        if driver == Driver::Continuous || driver == Driver::Ff && !self.clocked {
            return None;
        }
        if self.process_random.is_some() || control.foreign {
            control.hold = None;
        }
        Some(control)
    }
}

fn released(width: usize, four_state: bool) -> Expr {
    let z = if four_state {
        (BigUint::from(1u8) << width) - 1u8
    } else {
        BigUint::default()
    };
    Expr {
        width,
        signed: false,
        op: Op::Const(BigUint::default(), z),
    }
}

/// By this point net resolution has combined overlapping drivers. Restore
/// undriven parts to Z on release, also when no driver covers any part.
pub(in crate::lowering) fn bind_forces(plan: &mut Plan, four_state: bool) -> Option<()> {
    if plan.forces.is_empty() {
        return Some(());
    }
    plan.forces.retain(|f| !f.foreign);
    plan.forces.sort_unstable_by_key(|f| f.target);
    let mut drivers: HashMap<_, Vec<(usize, Expr)>> = plan
        .forces
        .iter()
        .filter(|f| f.hold.is_none())
        .map(|f| (f.target, Vec::new()))
        .collect();
    if drivers.is_empty() {
        return Some(());
    }
    let mut rest = Vec::with_capacity(plan.comb.len());
    for stmt in plan.comb.drain(..) {
        match stmt {
            Stmt::Assign(i, value) if drivers.contains_key(&i) => {
                drivers.get_mut(&i)?.push((0, value));
            }
            Stmt::Store(i, pos, _, value) if drivers.contains_key(&i) => {
                let Op::Const(bits, mask) = pos.op else {
                    return None;
                };
                if mask.bits() != 0 {
                    return None;
                }
                drivers
                    .get_mut(&i)?
                    .push((usize::try_from(bits).ok()?, value));
            }
            other => rest.push(other),
        }
    }
    for &control in &plan.forces {
        let target = control.target;
        let Some(mut parts) = drivers.remove(&target) else {
            continue;
        };
        if parts.is_empty() && control.stored {
            continue;
        }
        let width = plan.variables[target].width;
        parts.sort_unstable_by_key(|&(lo, _)| lo);
        let mut end = width;
        let mut pieces = Vec::new();
        for (lo, expr) in parts.into_iter().rev() {
            let gap = end.checked_sub(lo.checked_add(expr.width)?)?;
            if gap != 0 {
                pieces.push(released(gap, four_state));
            }
            pieces.push(expr);
            end = lo;
        }
        if end != 0 {
            pieces.push(released(end, four_state));
        }
        let value = if pieces.len() == 1 {
            pieces.pop()?
        } else {
            Expr {
                width,
                signed: false,
                op: Op::Concat(pieces),
            }
        };
        rest.push(Stmt::Assign(
            target,
            select(control, value, None, four_state),
        ));
    }
    plan.comb = rest;
    Some(())
}

// IEEE 1800-2023 10.6.2. Preserve both planes (including Z) and
// evaluate the original driver just once, even for a partial force.
pub(super) fn select(
    force: Force,
    original: Expr,
    slice: Option<(usize, &Expr)>,
    four_state: bool,
) -> Expr {
    let width = original.width;
    let signed = original.signed;
    let read = |id| {
        let input = Expr {
            width: slice.map_or(width, |(w, _)| w),
            signed: false,
            op: Op::Read(id),
        };
        if let Some((_, offset)) = slice {
            Expr {
                width,
                signed: false,
                op: Op::Slice(Box::new(input), Box::new(offset.clone())),
            }
        } else {
            input
        }
    };
    let binary = |op, a: Expr, b: Expr| Expr {
        width: a.width,
        signed: false,
        op: Op::Binary(op, Box::new(a), Box::new(b)),
    };
    let mut enable = read(force.enable);
    if let Some(hold) = force.hold {
        enable = binary(BinaryOp::Or, enable, read(hold));
    }
    if width == 1 {
        return Expr {
            width,
            signed,
            op: Op::Mux(
                Box::new(enable),
                Box::new(read(force.value)),
                Box::new(original),
            ),
        };
    }
    let planes = |value| {
        if four_state {
            Expr {
                width: width * 2,
                signed: false,
                op: Op::Unary(UnaryOp::ToPlanes, Box::new(value)),
            }
        } else {
            value
        }
    };
    let mask = if four_state {
        Expr {
            width: width * 2,
            signed: false,
            op: Op::Concat(vec![enable.clone(), enable]),
        }
    } else {
        enable
    };
    let keep = Expr {
        width: mask.width,
        signed: false,
        op: Op::Unary(UnaryOp::BitNot, Box::new(mask.clone())),
    };
    let value = binary(
        BinaryOp::Or,
        binary(BinaryOp::And, planes(original), keep),
        binary(BinaryOp::And, planes(read(force.value)), mask),
    );
    let op = if four_state {
        Op::Unary(UnaryOp::FromPlanes, Box::new(value))
    } else {
        value.op
    };
    Expr { width, signed, op }
}
