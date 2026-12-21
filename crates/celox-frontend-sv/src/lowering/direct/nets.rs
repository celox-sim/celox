//! Resolution of continuous net drivers, including overlapping static parts.
use super::*;
use std::collections::BTreeMap;
use sv::ast::NetResolution;
use sv::ir::DriveStrength;

/// Positive strengths do not change a lone driver's value. A highz
/// strength, on the other hand, may release a bit even with one driver.
pub(super) fn check_strength(
    context: &mut Context<'_>,
    process: &sv::ir::CombProcess,
) -> Option<()> {
    if process.kind() != CombProcessKind::ContinuousAssign {
        return None;
    }
    let [SourceStmt::Assign { lhs, .. }] = process.body() else {
        return None;
    };
    let name = lhs.name();
    let index = context.lookup(name)?;
    if let Some(port) = context.module.ports().get(index) {
        (port.is_net() && !port.is_unresolved_net()).then_some(())
    } else {
        let net = context
            .module
            .signals()
            .get(index - context.module.ports().len())?;
        // A UDP array drives one internal variable per element before
        // concatenating the outputs. A positive strength is transparent
        // for those single drivers. resolve() checks multiple drivers.
        (!net.is_unresolved_net()).then_some(())
    }
}

pub(super) fn resolve(
    context: &mut Context<'_>,
    plan: &mut Plan,
    strengths: &HashMap<usize, DriveStrength>,
    resolved: Option<&net_resolution::ResolvedNets>,
) -> Option<()> {
    if plan.comb.len() < 2 && strengths.is_empty() {
        return Some(());
    }
    // Resolve all drivers of a strength-qualified net together, including
    // selected lanes and assignments whose implicit strength is strong.
    let mut seen = vec![false; plan.variables.len()];
    let mut groups = BTreeMap::<usize, Vec<(usize, DriveStrength, Expr)>>::new();
    let mut ranges = Vec::new();
    for (index, stmt) in plan.comb.iter().enumerate() {
        if let Stmt::Assign(id, _) = stmt
            && std::mem::replace(&mut seen[*id], true)
        {
            groups.entry(*id).or_default();
        }
        if let Stmt::Store(id, pos, width, _) = stmt
            && let Op::Const(offset, mask) = &pos.op
            && mask.bits() == 0
            && let Ok(start) = usize::try_from(offset)
            && let Some(end) = start.checked_add(*width)
        {
            ranges.push((*id, start, end));
        }
        if strengths.contains_key(&index) {
            let (Stmt::Assign(id, _) | Stmt::Store(id, ..)) = stmt else {
                return None;
            };
            groups.entry(*id).or_default();
        }
    }
    // Disjoint slices stay as separate stores. A whole assignment
    // overlaps every slice. Sorted intervals first overlap at a pair
    // of neighbours, even when the first encloses several later ones.
    ranges.sort_unstable();
    let mut last = None;
    for (id, start, end) in ranges {
        if seen[id] || last.is_some_and(|(prev, hi)| prev == id && start < hi) {
            groups.entry(id).or_default();
        }
        last = Some((id, end));
    }
    if groups.is_empty() {
        return Some(());
    }
    let local;
    let nets = if let Some(nets) = resolved {
        nets
    } else {
        let module = context.module;
        let drivers = ModuleDrivers::new(module, context.constants, context.parameters);
        local = net_resolution::ResolvedNets::of(module, &drivers, context.four_state, |_| false);
        &local
    };
    let mut comb = Vec::with_capacity(plan.comb.len());
    for (index, stmt) in plan.comb.drain(..).enumerate() {
        let strength = strengths
            .get(&index)
            .copied()
            .unwrap_or(DriveStrength::STRONG);
        match stmt {
            Stmt::Assign(id, rhs) if groups.contains_key(&id) => {
                groups.get_mut(&id)?.push((0, strength, rhs))
            }
            Stmt::Store(id, pos, width, rhs) if groups.contains_key(&id) => {
                let Op::Const(offset, mask) = pos.op else {
                    return None;
                };
                let start = usize::try_from(&offset).ok()?;
                if mask.bits() != 0
                    || width != rhs.width
                    || start.checked_add(width)? > plan.variables[id].width
                {
                    return None;
                }
                groups.get_mut(&id)?.push((start, strength, rhs));
            }
            other => comb.push(other),
        }
    }
    for (id, parts) in groups {
        let var = &plan.variables[id];
        let name = var.path.first()?;
        if parts.len() == 1 && parts[0].1.zero > 0 && parts[0].1.one > 0 {
            let (offset, strength, value) = parts.into_iter().next()?;
            // Another driver can appear when a hierarchical connection
            // binds this slot. Keep the strength on the selected value too.
            let value = if strength == DriveStrength::STRONG {
                value
            } else {
                Expr {
                    width: value.width,
                    signed: false,
                    op: Op::Resolve(vec![(0, strength.zero, strength.one)], vec![value]),
                }
            };
            if value.width != var.width {
                comb.push(Stmt::Store(
                    id,
                    Expr {
                        width: 128,
                        signed: true,
                        op: Op::Const(offset.into(), 0u8.into()),
                    },
                    value.width,
                    value,
                ));
            } else {
                comb.push(Stmt::Assign(id, value));
            }
            continue;
        }
        let resolution = nets.net(name)?;
        if !nets.by_strength(name) && parts.iter().any(|(_, _, v)| v.width != var.width) {
            resolve_parts(
                &mut comb,
                id,
                var.width,
                parts,
                resolution,
                context.four_state,
            )?;
            continue;
        }
        let value = if nets.by_strength(name) {
            let (drives, values) = parts
                .into_iter()
                .map(|(offset, strength, value)| ((offset, strength.zero, strength.one), value))
                .unzip();
            Expr {
                width: var.width,
                signed: false,
                op: Op::Resolve(drives, values),
            }
        } else {
            let values = parts
                .into_iter()
                .map(|(_, _, v)| (v.width == var.width).then_some(v))
                .collect::<Option<Vec<_>>>()?;
            joined(&values, resolution, context.four_state)?
        };
        comb.push(Stmt::Assign(id, value));
    }
    plan.comb = comb;
    Some(())
}

// Join only intersecting spans. A hole is not a drive: a connection
// higher in the hierarchy can still write there. Within a span, pad
// each contribution with Z (Table 6-2) or the identity of the two-state
// reduction. The union of each such span contains no holes.
fn resolve_parts(
    comb: &mut Vec<Stmt>,
    id: usize,
    width: usize,
    mut parts: Vec<(usize, DriveStrength, Expr)>,
    resolution: NetResolution,
    four_state: bool,
) -> Option<()> {
    let released = |width: usize| {
        let bits = (BigUint::from(1u8) << width) - 1u8;
        let op = if four_state {
            Op::Const(0u8.into(), bits)
        } else if resolution == NetResolution::Or {
            Op::Const(0u8.into(), 0u8.into())
        } else {
            Op::Const(bits, 0u8.into())
        };
        Expr {
            width,
            signed: false,
            op,
        }
    };
    parts.sort_by_key(|p| p.0);
    let mut iter = parts.into_iter().peekable();
    while let Some((lo, _, first)) = iter.next() {
        let mut end = lo + first.width;
        let mut group = vec![(lo, first)];
        while let Some((start, _, value)) = iter.next_if(|(start, _, _)| *start < end) {
            end = end.max(start + value.width);
            group.push((start, value));
        }
        let value = if group.len() == 1 {
            group.pop()?.1
        } else {
            let values = group
                .into_iter()
                .map(|(start, value)| {
                    let high = end - start - value.width;
                    let low = start - lo;
                    if high == 0 && low == 0 {
                        return value;
                    }
                    let mut terms = Vec::with_capacity(3);
                    if high != 0 {
                        terms.push(released(high));
                    }
                    terms.push(value);
                    if low != 0 {
                        terms.push(released(low));
                    }
                    Expr {
                        width: end - lo,
                        signed: false,
                        op: Op::Concat(terms),
                    }
                })
                .collect::<Vec<_>>();
            joined(&values, resolution, four_state)?
        };
        if value.width == width {
            comb.push(Stmt::Assign(id, value));
        } else {
            let pos = Expr {
                width: 128,
                signed: true,
                op: Op::Const(lo.into(), 0u8.into()),
            };
            comb.push(Stmt::Store(id, pos, value.width, value));
        }
    }
    Some(())
}

fn binary(op: BinaryOp, a: Expr, b: Expr) -> Expr {
    Expr {
        width: a.width,
        signed: false,
        op: Op::Binary(op, Box::new(a), Box::new(b)),
    }
}

// Balance the expression even for a large gate array with a scalar output.
fn reduce(values: &[Expr], op: BinaryOp, leaf: impl Fn(&Expr) -> Expr + Copy) -> Expr {
    if let [value] = values {
        return leaf(value);
    }
    let (a, b) = values.split_at(values.len() / 2);
    binary(op, reduce(a, op, leaf), reduce(b, op, leaf))
}

/// Table 6-2, bit-parallel. A driver can drive one where its value bit
/// is set (1 or X). It cannot drive zero where value XOR mask is set
/// (1 or Z). If neither value is driven the result is Z, if both it is X.
fn wire(values: &[Expr], resolution: NetResolution) -> Option<Expr> {
    let width = values.first()?.width;
    let both = width.checked_mul(2)?;
    let plane = |value: &Expr, lsb| Expr {
        width,
        signed: false,
        op: Op::Select(
            Box::new(Expr {
                width: both,
                signed: false,
                op: Op::Unary(UnaryOp::ToPlanes, Box::new(value.clone())),
            }),
            lsb,
        ),
    };
    let one = reduce(values, BinaryOp::Or, |v| plane(v, 0));
    let no_zero = reduce(values, BinaryOp::And, |v| {
        binary(BinaryOp::Xor, plane(v, 0), plane(v, width))
    });
    // A known zero decides a wired AND. A known one decides a wired
    // OR. All-Z bits still have to remain undriven.
    let (one, no_zero) = match resolution {
        NetResolution::Wire => (one, no_zero),
        NetResolution::And => {
            let no_known_zero = reduce(values, BinaryOp::And, |v| {
                binary(BinaryOp::Or, plane(v, 0), plane(v, width))
            });
            (binary(BinaryOp::And, one, no_known_zero), no_zero)
        }
        NetResolution::Or => {
            let known_one = reduce(values, BinaryOp::Or, |v| {
                binary(
                    BinaryOp::And,
                    plane(v, 0),
                    binary(BinaryOp::Xor, plane(v, 0), plane(v, width)),
                )
            });
            (one, binary(BinaryOp::Or, no_zero, known_one))
        }
        _ => return None,
    };
    let mask = binary(BinaryOp::Xor, no_zero, one.clone());
    let planes = Expr {
        width: both,
        signed: false,
        op: Op::Concat(vec![mask, one]),
    };
    Some(Expr {
        width,
        signed: false,
        op: Op::Unary(UnaryOp::FromPlanes, Box::new(planes)),
    })
}

fn joined(values: &[Expr], resolution: NetResolution, four_state: bool) -> Option<Expr> {
    if four_state {
        wire(values, resolution)
    } else {
        let op = match resolution {
            NetResolution::Wire | NetResolution::And => BinaryOp::And,
            NetResolution::Or => BinaryOp::Or,
            _ => return None,
        };
        Some(reduce(values, op, Expr::clone))
    }
}

/// Resolve continuous drivers after the alias and the declared net have
/// been relocated to the same slot. Keep individual strength contributions.
pub(in crate::lowering) fn join_references(
    plan: &mut Plan,
    nets: &HashMap<usize, NetResolution>,
    four_state: bool,
) -> Option<()> {
    if nets.is_empty() {
        return Some(());
    }
    let mut groups = BTreeMap::<usize, Vec<Expr>>::new();
    let mut comb = Vec::with_capacity(plan.comb.len());
    for stmt in plan.comb.drain(..) {
        match stmt {
            Stmt::Assign(i, value) if nets.contains_key(&i) => {
                groups.entry(i).or_default().push(value)
            }
            other => comb.push(other),
        }
    }
    for (i, mut values) in groups {
        let value = if values.len() == 1 {
            values.pop()?
        } else if nets[&i] == NetResolution::Wire
            && values.iter().any(|v| matches!(v.op, Op::Resolve(..)))
        {
            let mut drives = Vec::new();
            let mut inputs = Vec::new();
            let strong = DriveStrength::STRONG;
            for value in values {
                if let Op::Resolve(d, v) = value.op {
                    drives.extend(d);
                    inputs.extend(v);
                } else {
                    drives.push((0, strong.zero, strong.one));
                    inputs.push(value);
                }
            }
            Expr {
                width: plan.variables[i].width,
                signed: false,
                op: Op::Resolve(drives, inputs),
            }
        } else {
            joined(&values, nets[&i], four_state)?
        };
        comb.push(Stmt::Assign(i, value));
    }
    plan.comb = comb;
    Some(())
}

// Resolve coincident drivers at the module where their ports meet. The
// hierarchy resolver already distinguished differently typed elements and
// separate instantiations of a module with generic interconnect ports.
pub(super) fn join_ports(
    plan: &mut Plan,
    first: usize,
    nets: &NetModule<ModuleId>,
    four_state: bool,
) -> Option<()> {
    let mut groups = BTreeMap::<_, Vec<usize>>::new();
    for (index, stmt) in plan.comb.iter().enumerate().skip(first) {
        let (slot, offset, width) = match stmt {
            Stmt::Assign(i, value) => (*i, 0, value.width),
            Stmt::Store(i, pos, width, _) => {
                let Op::Const(bit, mask) = &pos.op else {
                    continue;
                };
                if mask.bits() != 0 {
                    continue;
                }
                (*i, usize::try_from(bit).ok()?, *width)
            }
            _ => continue,
        };
        let Some(var) = nets.variables.get(&SourceVarId(slot as u32)) else {
            continue;
        };
        let Some(name) = var.path.first() else {
            continue;
        };
        if nets.interconnect_names.contains(name) {
            groups.entry((slot, offset, width)).or_default().push(index);
        }
    }
    let mut remove = HashSet::default();
    for ((slot, offset, width), drivers) in groups {
        if drivers.len() < 2 {
            continue;
        }
        let var = &plan.variables[slot];
        let name = var.path.first()?;
        let elements = var.array_dims.iter().product::<usize>().max(1);
        // Only unpacked arrays merge each element separately. For a
        // scalar, a port farther up the hierarchy can change the net type.
        let mut resolution = *nets.interconnect_resolutions.get(name)?;
        if elements > 1
            && let Some(per_element) = nets.interconnect_element_resolutions.get(name)
        {
            let bits = var.width / elements;
            let element = offset.checked_div(bits)?;
            if (offset + width - 1) / bits != element {
                return None;
            }
            if let Some(&kind) = per_element.get(&element) {
                resolution = kind;
            }
        }
        let values = drivers
            .iter()
            .map(|i| match &plan.comb[*i] {
                Stmt::Assign(_, value) | Stmt::Store(_, _, _, value) => value.clone(),
                _ => unreachable!(),
            })
            .collect::<Vec<_>>();
        let joined = joined(&values, resolution, four_state)?;
        match &mut plan.comb[drivers[0]] {
            Stmt::Assign(_, value) | Stmt::Store(_, _, _, value) => *value = joined,
            _ => unreachable!(),
        }
        remove.extend(drivers.into_iter().skip(1));
    }
    if !remove.is_empty() {
        let mut index = 0;
        plan.comb.retain(|_| {
            let keep = !remove.contains(&index);
            index += 1;
            keep
        });
    }
    Some(())
}

// Format operations consume the same 8-bit strength ranges as pass switches.
// Capture these from the driver expressions before ordinary signal coercion.
pub(super) fn observed_drives(
    pm: &procedural::ProcModule<'_>,
    module: &sv::ir::Module,
    drivers: &ModuleDrivers,
) -> Option<Vec<(usize, Vec<SourceExpr>)>> {
    if !pm
        .name_to_id
        .keys()
        .any(|name| strength_format::is_sample(name))
    {
        return Some(Vec::new());
    }
    let nets = net_resolution::ResolvedNets::of(module, drivers, pm.four_state, |name| {
        pm.id(&strength_format::sample(name)).is_some()
    });
    let mut ranges = Vec::new();
    for name in nets.names() {
        let Some(id) = pm.id(&strength_format::sample(name)) else {
            continue;
        };
        // The direct strength operator uses ordinary wire tie breaking.
        // Wired ties require the resolution-aware strength paths.
        if matches!(nets.net(name), Some(NetResolution::And | NetResolution::Or))
            && drivers.continuous(name).len() > 1
        {
            return None;
        }
        let mut terms = Vec::new();
        for (index, _) in drivers.continuous(name) {
            let process = &module.comb_processes()[index];
            let strength = process.drive_strength().unwrap_or(DriveStrength::STRONG);
            let encode = |s: &SourceStmt, zero, one| {
                let SourceStmt::Assign { rhs, .. } = s else {
                    return None;
                };
                Some(
                    sv::ast::driven_strength(&rhs.clone().into(), DriveStrength { zero, one })
                        .into(),
                )
            };
            if let Some(delayed) = net_resolution::delayed_gate_range(process) {
                terms.push(delayed);
            } else if let Some((enable, data)) = net_resolution::mos_inputs(process).next() {
                let range = strength_format::mos_range(pm, data)
                    .map(Into::into)
                    .unwrap_or_else(|| {
                        sv::ast::driven_strength(&data.clone().into(), DriveStrength::STRONG)
                    });
                terms.push(
                    sv::ast::mos_strength(
                        enable.clone().into(),
                        range,
                        strength == DriveStrength::PULL,
                    )
                    .into(),
                );
            } else if let Some(zero) = nets.zero_driver(index) {
                terms.push(encode(zero, strength.zero, 0)?);
                let one = nets.one_driver(index).unwrap_or(process.body().first()?);
                terms.push(encode(one, 0, strength.one)?);
            } else {
                terms.push(encode(
                    process.body().first()?,
                    strength.zero,
                    strength.one,
                )?);
            }
        }
        ranges.push((id.0 as usize, terms));
    }
    ranges.sort_unstable_by_key(|(id, _)| *id);
    Some(ranges)
}
