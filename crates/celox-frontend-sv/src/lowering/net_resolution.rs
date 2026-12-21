//! Nets that several continuous assignments drive on the same bits.
//!
//! Each continuous assignment to a net is a driver of the bits it assigns,
//! and the net type resolves the values of the drivers of a bit (IEEE
//! 1800-2023 6.5, 6.6): Table 6-2 for `wire` and `tri`, Table 6-3 for `wand`
//! and `triand`, Table 6-4 for `wor` and `trior`. The scheduler wants one
//! definition per bit, so the drivers of such a net are joined into one
//! path per range of bits with the same drivers.
use super::procedural::slt_error;
use super::*;
use sv::ast::NetResolution;

/// The nets of a module that need driver resolution or strength reporting,
/// and the processes that drive them.
#[derive(Default)]
pub(super) struct ResolvedNets {
    nets: HashMap<String, NetResolution>,
    /// The continuous assignments that drive those nets.
    drivers: HashSet<usize>,
    /// Nets that need the actual strengths of their drivers (28.12).
    strengths: HashSet<String>,
    /// Drivers whose 0 and 1 strengths must be applied independently.
    split_drivers: HashMap<usize, SplitDriver>,
}

struct SplitDriver {
    zero: sv::ir::Stmt,
    /// Two-state continuous assignments already drive 0 in place of Z
    /// and use their original statement for this half.
    one: Option<Box<sv::ir::Stmt>>,
}

impl ResolvedNets {
    /// The nets of `module` whose drivers are joined, and those with a
    /// driver of high impedance for 0 or 1. A net stays with the
    /// single-driver rule (and its "multiple net drivers" error) when a
    /// driver is not a plain continuous assignment or assigns a bit twice
    /// by itself, or when one of several drivers of a `wand`, `wor`,
    /// `triand` or `trior` states a drive strength (10.3.4, 28.12.4).
    /// Separate the polarities of undelayed buffers, inverters and MOS
    /// switches, and of literal Z bits in two-state wire drivers.
    pub(super) fn of(
        module: &sv::ir::Module,
        drivers: &ModuleDrivers,
        four_state: bool,
        observed: impl Fn(&str) -> bool,
    ) -> Self {
        let mut resolved = Self::default();
        let processes = module.comb_processes();
        let nets = module
            .signals()
            .iter()
            .filter(|signal| signal.is_net() && signal.hierarchical().is_none())
            .map(|signal| {
                (
                    signal.name(),
                    signal.net_resolution(),
                    signal.is_unresolved_net(),
                )
            })
            .chain(
                module
                    .ports()
                    .iter()
                    .filter(|port| port.is_net())
                    .map(|port| (port.name(), port.net_resolution(), port.is_unresolved_net())),
            );
        for (name, resolution, unresolved) in nets {
            if (resolution == NetResolution::Single && !unresolved)
                || resolution == NetResolution::Interconnect
                || resolved.nets.contains_key(name)
            {
                continue;
            }
            let continuous = drivers.continuous(name);
            // Even one driver can have an explicit strength or produce
            // L or H. Those are lost once it is stored as a logic value.
            let wire = resolution == NetResolution::Wire || unresolved;
            let report = !continuous.is_empty() && observed(name);
            // A driver of high impedance for 0 or 1 drives z for it (28.11),
            // which its net resolves even when no other driver shares it.
            let high_impedance = continuous.iter().any(|driver| {
                processes[driver.0]
                    .drive_strength()
                    .is_some_and(|strength| strength.zero == 0 || strength.one == 0)
            });
            if unresolved && !(report || high_impedance) {
                continue;
            }
            let overlap = |same: bool| {
                continuous.iter().enumerate().any(|(index, left)| {
                    continuous[index + 1..].iter().any(|right| {
                        (left.0 == right.0) == same && net_driver_ranges_overlap(left.1, right.1)
                    })
                })
            };
            // A uwire keeps its driver's strength, but each bit must
            // still have at most one driver (6.6.2).
            let several = overlap(false);
            if (unresolved && several) || overlap(true) || !(several || high_impedance || report) {
                continue;
            }
            let participants: HashSet<usize> = continuous.iter().map(|driver| driver.0).collect();
            if drivers
                .local(name)
                .iter()
                .any(|driver| !participants.contains(&driver.0))
            {
                continue;
            }
            let mut split = Vec::new();
            let compatible =
                participants.iter().all(|&index| {
                    let process = &processes[index];
                    if several && process.has_drive_strength() && !wire {
                        return false;
                    }
                    if process.is_three_state_gate() {
                        if !(several || report) || !wire {
                            return false;
                        }
                        if delayed_gate_range(process).is_some() {
                            return true;
                        }
                        let Some(gate) = split_gate(process, four_state) else {
                            return false;
                        };
                        split.push((index, gate));
                        return true;
                    }
                    if four_state {
                        return true;
                    }
                    for statement in process.body() {
                        let (sv::ir::Stmt::Assign { rhs, .. }
                        | sv::ir::Stmt::AssignConcat { rhs, .. }) = statement
                        else {
                            return false;
                        };
                        if needs_state_mode_rewrite(rhs, false) {
                            if !wire || process.body().len() != 1 {
                                return false;
                            }
                            let Some(zero) = zero_driver(statement) else {
                                return false;
                            };
                            split.push((index, SplitDriver { zero, one: None }));
                        }
                    }
                    true
                });
            if !compatible {
                continue;
            }
            if report
                || !split.is_empty()
                || participants.iter().any(|&process| {
                    processes[process].has_drive_strength()
                        || processes[process].is_three_state_gate()
                })
            {
                resolved.strengths.insert(name.to_string());
            }
            resolved.split_drivers.extend(split);
            resolved.nets.insert(name.to_string(), resolution);
            resolved.drivers.extend(participants);
        }
        resolved
    }

    pub(super) fn zero_driver(&self, process: usize) -> Option<&sv::ir::Stmt> {
        self.split_drivers.get(&process).map(|driver| &driver.zero)
    }

    pub(super) fn one_driver(&self, process: usize) -> Option<&sv::ir::Stmt> {
        self.split_drivers.get(&process)?.one.as_deref()
    }

    /// Whether continuous assignment `process` drives a resolved net.
    pub(super) fn drives(&self, process: usize) -> bool {
        self.drivers.contains(&process)
    }

    /// The resolution of net `name`, if its drivers are joined.
    pub(super) fn net(&self, name: &str) -> Option<NetResolution> {
        self.nets.get(name).copied()
    }

    /// Whether the drivers of net `name` combine by strength.
    pub(super) fn by_strength(&self, name: &str) -> bool {
        self.strengths.contains(name)
    }

    pub(super) fn names(&self) -> impl Iterator<Item = &str> {
        self.nets.keys().map(String::as_str)
    }
}

/// Each delayed gate lane reads bit zero of the scheduled payload.
/// Its upper byte is the strength range captured before the delay by
/// continuous_delays::schedule_gate. Undelayed gates use a mux instead.
pub(super) fn delayed_gate_range(process: &sv::ir::CombProcess) -> Option<sv::ir::Expr> {
    use sv::ir::{ConstExpr, Expr, Stmt};
    if !process.is_three_state_gate() {
        return None;
    }
    let [Stmt::Assign { rhs, .. }] = process.body() else {
        return None;
    };
    let lane = |value: &Expr| {
        let Expr::Select { expr, msb, lsb, .. } = value else {
            return None;
        };
        if msb != lsb
            || !matches!(lsb, ConstExpr::Literal(index) if index == "0")
            || !matches!(&**expr, Expr::Ident(_))
        {
            return None;
        }
        Some(Expr::Select {
            expr: expr.clone(),
            msb: ConstExpr::Literal("8".into()),
            lsb: ConstExpr::Literal("1".into()),
            signed: false,
        })
    };
    match rhs {
        Expr::Concat(parts) => Some(Expr::Concat(parts.iter().map(lane).collect::<Option<_>>()?)),
        _ => lane(rhs),
    }
}

/// Undelayed MOS gates use switch_value to preserve floating data.
/// The outer case-equality guard releases Z even for an X/Z enable.
/// The inner mux carries the conducting condition and the data.
fn mos_lane(expr: &sv::ir::Expr) -> Option<(&sv::ir::Expr, &sv::ir::Expr)> {
    use sv::ir::Expr;
    if let Expr::Mux {
        then_expr: off,
        else_expr,
        ..
    } = expr
        && matches!(&**off, Expr::Literal(text) if text == "1'bz")
        && let Expr::Mux {
            condition,
            then_expr,
            else_expr,
        } = &**else_expr
        && else_expr == off
    {
        return Some((condition, then_expr));
    }
    None
}

pub(super) fn mos_inputs(
    process: &sv::ir::CombProcess,
) -> impl Iterator<Item = (&sv::ir::Expr, &sv::ir::Expr)> {
    use sv::ir::{Expr, Stmt};
    let lanes = match process.body() {
        [Stmt::Assign { rhs, .. }] if process.is_three_state_gate() => match rhs {
            Expr::Concat(parts) => parts.as_slice(),
            _ => std::slice::from_ref(rhs),
        },
        _ => &[],
    };
    lanes.iter().filter_map(mos_lane)
}

/// Table 28-5: an unknown enable with known data drives L (0 or Z)
/// or H (1 or Z), not both polarities of X. With highz1, the 0 driver
/// uses an inactive value of 1. With highz0, the 1 driver uses 0.
/// For example, an ambiguous enable with data 0 gives X on the first
/// driver and 0 on the second, the strength range of L (28.12.2).
fn split_gate(process: &sv::ir::CombProcess, four_state: bool) -> Option<SplitDriver> {
    use sv::ir::{Expr, Stmt};

    let [statement @ Stmt::Assign { rhs, .. }] = process.body() else {
        return None;
    };
    if procedural::expr_calls(rhs, &mut |_| true) {
        return None;
    }
    let half = |inactive: &str| {
        let mut copy = statement.clone();
        let Stmt::Assign { rhs, .. } = &mut copy else {
            return None;
        };
        let lanes = match rhs {
            Expr::Concat(lanes) => lanes.as_mut_slice(),
            lane => std::slice::from_mut(lane),
        };
        for lane in lanes {
            // A MOS passes floating data as Z. Turn off both polarity
            // drivers in this case, also when the enable is unknown.
            if let Some((enable, data)) = mos_lane(lane) {
                *lane = Expr::Mux {
                    condition: Box::new(Expr::Binary {
                        op: sv::ir::BinaryOp::BitAnd,
                        left: Box::new(enable.clone()),
                        right: Box::new(Expr::Binary {
                            op: sv::ir::BinaryOp::NeCase,
                            left: Box::new(data.clone()),
                            right: Box::new(Expr::Literal("1'bz".into())),
                        }),
                    }),
                    then_expr: Box::new(data.clone()),
                    else_expr: Box::new(Expr::Literal("1'bz".into())),
                };
            }
            let Expr::Mux {
                condition,
                then_expr,
                else_expr,
            } = lane
            else {
                return None;
            };
            if !matches!(&**else_expr, Expr::Literal(text) if text == "1'bz")
                || (!four_state
                    && (needs_state_mode_rewrite(condition, false)
                        || needs_state_mode_rewrite(then_expr, false)))
            {
                return None;
            }
            **else_expr = Expr::Literal(inactive.into());
        }
        Some(copy)
    };
    Some(SplitDriver {
        zero: half("1'b1")?,
        one: Some(Box::new(half("1'b0")?)),
    })
}

/// In a two-state build, keep the impedance of a literal until after
/// resolution (6.6.1, 28.11). The usual Z-to-0 conversion gives the driver
/// of ones, with highz0. Replacing Z by 1 instead gives the driver of
/// zeros, with highz1. Both release exactly the Z bits. Preserve sizing
/// and signedness through selections, concatenations and mux branches.
/// Do not distribute through arithmetic, or evaluate calls twice.
fn zero_driver(statement: &sv::ir::Stmt) -> Option<sv::ir::Stmt> {
    use sv::ir::{Expr, Stmt};

    fn replace_z(expr: &mut Expr) -> bool {
        match expr {
            Expr::Literal(text) => {
                let Some(literal) = sv::typecheck::parse_integral_literal(text) else {
                    return false;
                };
                if literal.mask == BigUint::default() {
                    return true;
                }
                if (&literal.mask & &literal.value) != BigUint::default() {
                    return false;
                }
                *text = if unbased_fill_literal(text).is_some() {
                    "'1".into()
                } else {
                    let signed = if literal.signed { "s" } else { "" };
                    format!(
                        "{}'{signed}h{:x}",
                        literal.width,
                        literal.value | literal.mask
                    )
                };
                true
            }
            Expr::Select { expr, .. } | Expr::Resize { expr, .. } => replace_z(expr),
            Expr::Concat(parts) | Expr::RepeatConcat { parts, .. } => {
                parts.iter_mut().all(replace_z)
            }
            Expr::Mux {
                condition,
                then_expr,
                else_expr,
            } => {
                !needs_state_mode_rewrite(condition, false)
                    && replace_z(then_expr)
                    && replace_z(else_expr)
            }
            _ => !needs_state_mode_rewrite(expr, false),
        }
    }

    let mut zero = statement.clone();
    let Stmt::Assign { rhs, .. } = &mut zero else {
        return None;
    };
    if procedural::expr_calls(rhs, &mut |_| true) || !replace_z(rhs) {
        return None;
    }
    Some(zero)
}

/// The error of a net whose drivers cannot be joined.
pub(super) fn multiple_drivers(name: &str) -> sv::AnalyzerError {
    sv::AnalyzerError::Unsupported(format!("multiple net drivers for `{name}`"))
}

pub(super) struct Observed<'a> {
    pub strength: SourceVarId,
    pub width: usize,
    pub ports: &'a [BitAccess],
}

/// Join the `drivers` of net `id` into one path per range of bits with the
/// same drivers. `planes` resolves four-state values; without it the drivers
/// hold no X or Z (a two-state build) and the tables reduce to a bitwise AND
/// or OR. `two_state` stores a four-state resolved value in a two-state net.
/// With `strengths`, one for each driver, the drivers combine by strength
/// (28.12) instead. An observed net supplies the id of the additional
/// packed strength signal and the width in bits of the original net.
pub(super) fn join(
    arena: &mut SLTNodeArena<SourceVarId>,
    id: SourceVarId,
    resolution: NetResolution,
    drivers: Vec<LogicPath<SourceVarId>>,
    strengths: Option<&[net_strength::Drive]>,
    planes: bool,
    two_state: bool,
    observed: Option<Observed<'_>>,
    local_ranges: &[Option<SourceVarId>],
) -> Result<Vec<LogicPath<SourceVarId>>, sv::AnalyzerError> {
    let range = |path: &LogicPath<SourceVarId>| match &path.target {
        LogicPathTarget::Var(target) => target.access,
        _ => unreachable!("net drivers are variable paths"),
    };
    let mut cuts: Vec<usize> = drivers
        .iter()
        .flat_map(|path| [range(path).lsb, range(path).msb + 1])
        .collect();
    if let Some(sample) = &observed {
        cuts.extend([0, sample.width]);
        cuts.extend(
            sample
                .ports
                .iter()
                .flat_map(|part| [part.lsb, part.msb + 1]),
        );
    }
    cuts.sort_unstable();
    cuts.dedup();
    let mut joined = Vec::new();
    for bounds in cuts.windows(2) {
        let (lsb, msb) = (bounds[0], bounds[1] - 1);
        let covering: Vec<_> = drivers
            .iter()
            .enumerate()
            .filter(|(_, path)| range(path).lsb <= lsb && msb <= range(path).msb)
            .collect();
        // A sole contribution may already be resolved from several
        // different drives. No fixed strength can recover that range.
        let local = match covering.as_slice() {
            [(index, _)] => local_ranges.get(*index).copied().flatten(),
            _ => None,
        };
        let covering_strengths: Option<Vec<_>> = strengths.map(|strengths| {
            covering
                .iter()
                .map(|&(index, driver)| match strengths[index] {
                    net_strength::Drive::Passed { node, .. } => net_strength::Drive::Passed {
                        node,
                        offset: lsb - range(driver).lsb,
                    },
                    fixed => fixed,
                })
                .collect()
        });
        let covering: Vec<_> = covering.into_iter().map(|(_, path)| path).collect();
        let path = |target, expr, transparent_copy| {
            let mut path = LogicPath {
                target: LogicPathTarget::Var(target),
                transparent_copy,
                sources: HashSet::default(),
                previous_sources: HashSet::default(),
                address_sources: HashSet::default(),
                local_inputs: Vec::new(),
                order_before: HashSet::default(),
                comb_capture_enable_sites: Vec::new(),
                comb_capture_enable_always: false,
                pre_lower_nodes: Vec::new(),
                expr,
            };
            for driver in &covering {
                path.sources.extend(driver.sources.iter().copied());
                path.previous_sources
                    .extend(driver.previous_sources.iter().copied());
                path.address_sources
                    .extend(driver.address_sources.iter().copied());
            }
            path
        };
        let width = msb - lsb + 1;
        let strength_target = observed
            .as_ref()
            .map(|s| VarAtomBase::new(s.strength, 8 * lsb, 8 * (msb + 1) - 1));
        let Some(first) = covering.first() else {
            // Child drivers contribute their own ranges at elaboration.
            // Only genuinely undriven bits get HiZ (levels 7..8).
            if let (Some(target), Some(sample)) = (strength_target, &observed)
                && !sample.ports.iter().any(|p| p.lsb <= lsb && lsb <= p.msb)
            {
                let value = BigUint::from_bytes_le(&vec![0x87; width]);
                let expr = arena
                    .alloc(SLTNode::Constant(
                        value,
                        BigUint::default(),
                        8 * width,
                        false,
                    ))
                    .map_err(slt_error)?;
                joined.push(path(target, expr, false));
            }
            continue;
        };
        if let (Some(source), Some(target)) = (local, strength_target) {
            strength_format::ports::copy(arena, &mut joined, target.id, lsb, source, lsb, width)
                .map_err(slt_error)?;
        }
        let mut values = Vec::with_capacity(covering.len());
        for path in &covering {
            let access = range(path);
            values.push(if access.lsb == lsb && access.msb == msb {
                path.expr
            } else {
                arena
                    .alloc(SLTNode::Slice {
                        expr: path.expr,
                        access: BitAccess::new(lsb - access.lsb, msb - access.lsb),
                    })
                    .map_err(slt_error)?
            });
        }
        // A driver of high impedance for 0 or 1 drives z for it, also alone.
        let mut expr = match (values.as_slice(), &covering_strengths) {
            ([value], _) if local.is_some() => *value,
            (_, Some(strengths))
                if strength_target.is_some()
                    || (strengths.len() > 1 && resolution == NetResolution::Wire)
                    || strengths.iter().any(|strength| strength.needs_resolution()) =>
            {
                let (value, ranges) = net_strength::resolve(
                    arena,
                    &values,
                    strengths,
                    width,
                    planes,
                    strength_target.is_some(),
                    resolution,
                )?;
                if let (Some(target), Some(expr)) = (strength_target, ranges) {
                    joined.push(path(target, expr, false));
                }
                value
            }
            ([value], _) => *value,
            _ if planes => resolve_planes(arena, resolution, &values, width)?,
            _ => {
                let op = if resolution == NetResolution::Or {
                    BinaryOp::Or
                } else {
                    BinaryOp::And
                };
                let mut resolved = values[0];
                for value in &values[1..] {
                    resolved = arena
                        .alloc(SLTNode::Binary(resolved, op, *value))
                        .map_err(slt_error)?;
                }
                resolved
            }
        };
        if two_state && planes {
            expr = arena
                .alloc(SLTNode::Unary(UnaryOp::ToTwoState, expr))
                .map_err(slt_error)?;
        }
        joined.push(path(
            VarAtomBase::new(id, lsb, msb),
            expr,
            covering.len() == 1 && first.transparent_copy && expr == first.expr,
        ));
    }
    Ok(joined)
}

/// Whether a driver path is one [`join`] can combine: a plain value of a
/// range of bits.
pub(super) fn joinable(path: &LogicPath<SourceVarId>) -> bool {
    matches!(path.target, LogicPathTarget::Var(_))
        && path.local_inputs.is_empty()
        && path.order_before.is_empty()
        && path.comb_capture_enable_sites.is_empty()
        && !path.comb_capture_enable_always
        && path.pre_lower_nodes.is_empty()
}

fn binary(
    arena: &mut SLTNodeArena<SourceVarId>,
    left: NodeId,
    op: BinaryOp,
    right: NodeId,
) -> Result<NodeId, sv::AnalyzerError> {
    arena
        .alloc(SLTNode::Binary(left, op, right))
        .map_err(slt_error)
}

fn complement(
    arena: &mut SLTNodeArena<SourceVarId>,
    node: NodeId,
) -> Result<NodeId, sv::AnalyzerError> {
    arena
        .alloc(SLTNode::Unary(UnaryOp::BitNot, node))
        .map_err(slt_error)
}

/// The resolved value of `values`, each `width` bits, on their value and
/// mask planes. A bit with mask 0 is known, mask 1 with value 1 is X and
/// mask 1 with value 0 is Z.
fn resolve_planes(
    arena: &mut SLTNodeArena<SourceVarId>,
    resolution: NetResolution,
    values: &[NodeId],
    width: usize,
) -> Result<NodeId, sv::AnalyzerError> {
    use BinaryOp::{And, Or, Xor};
    let padded = width.next_multiple_of(64);
    let mut planes = Vec::with_capacity(values.len());
    for value in values {
        let value = coerce_node_width(arena, *value, Some(padded), false).map_err(slt_error)?;
        let both = arena
            .alloc(SLTNode::Unary(UnaryOp::ToPlanes, value))
            .map_err(slt_error)?;
        let mut plane = |lsb| {
            arena
                .alloc(SLTNode::Slice {
                    expr: both,
                    access: BitAccess::new(lsb, lsb + padded - 1),
                })
                .map_err(slt_error)
        };
        planes.push((plane(0)?, plane(padded)?));
    }
    let (mut value, mut mask) = planes[0];
    for &(vb, mb) in &planes[1..] {
        let (va, ma) = (value, mask);
        let not_va = complement(arena, va)?;
        let not_vb = complement(arena, vb)?;
        // Z: mask without value.
        let za = binary(arena, ma, And, not_va)?;
        let zb = binary(arena, mb, And, not_vb)?;
        // Two drivers that are not Z conflict unless both are known and equal.
        let differ = binary(arena, va, Xor, vb)?;
        let unknown = binary(arena, ma, Or, mb)?;
        let unequal = binary(arena, unknown, Or, differ)?;
        let either_z = binary(arena, za, Or, zb)?;
        let both_drive = complement(arena, either_z)?;
        let conflict = binary(arena, both_drive, And, unequal)?;
        // A Z driver yields to the other one, whose mask the result takes.
        let from_b = binary(arena, za, And, mb)?;
        let from_a = binary(arena, zb, And, ma)?;
        let yielded = binary(arena, from_b, Or, from_a)?;
        mask = binary(arena, yielded, Or, conflict)?;
        // The value plane of a Z is 0, so `va | vb` is the other driver's
        // value when one is Z, and the common value of two equal ones.
        let either = binary(arena, va, Or, vb)?;
        value = binary(arena, either, Or, conflict)?;
        // A known 0 decides a wired AND (Table 6-3) and a known 1 a wired
        // OR (Table 6-4), whatever the other driver is.
        let decided = match resolution {
            NetResolution::And => {
                let known_a = binary(arena, ma, Or, va)?;
                let known_b = binary(arena, mb, Or, vb)?;
                let neither = binary(arena, known_a, And, known_b)?;
                Some((complement(arena, neither)?, false))
            }
            NetResolution::Or => {
                let not_ma = complement(arena, ma)?;
                let not_mb = complement(arena, mb)?;
                let one_a = binary(arena, not_ma, And, va)?;
                let one_b = binary(arena, not_mb, And, vb)?;
                Some((binary(arena, one_a, Or, one_b)?, true))
            }
            NetResolution::Wire | NetResolution::Single | NetResolution::Interconnect => None,
        };
        if let Some((decided, one)) = decided {
            let open = complement(arena, decided)?;
            mask = binary(arena, mask, And, open)?;
            value = if one {
                binary(arena, value, Or, decided)?
            } else {
                binary(arena, value, And, open)?
            };
        }
    }
    let both = arena
        .alloc(SLTNode::Concat(vec![(mask, padded), (value, padded)]))
        .map_err(slt_error)?;
    let resolved = arena
        .alloc(SLTNode::Unary(UnaryOp::FromPlanes, both))
        .map_err(slt_error)?;
    if padded == width {
        Ok(resolved)
    } else {
        arena
            .alloc(SLTNode::Slice {
                expr: resolved,
                access: BitAccess::new(0, width - 1),
            })
            .map_err(slt_error)
    }
}
