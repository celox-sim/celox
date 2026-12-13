//! Capture the strength of a scalar net before resolution discards its
//! strength range (IEEE 1800-2023 21.2.1.4, 28.12).
use super::*;
use procedural::{ProcModule, format_conversions};
use sv::ir::{BinaryOp, ConstExpr, Expr, SystemTaskArg};

pub(super) mod ports;

const PREFIX: &str = "@strength:";
const PASS_PREFIX: &str = "%pass_strength:";

pub(super) fn sample(name: &str) -> String {
    format!("{PREFIX}{name}")
}

pub(super) fn is_sample(name: &str) -> bool {
    name.starts_with(PREFIX)
}

/// Net name and declared index of a switch terminal or delayed bit.
pub(super) fn terminal(signal: &str) -> Option<(&str, i128)> {
    let (index, name) = signal.strip_prefix(PASS_PREFIX)?.split_once(':')?;
    Some((name, index.parse().ok()?))
}

/// Argument indices in a display-family statement. The analyzer merged
/// subsequent format literals, but a file descriptor or severity argument
/// can still precede the template.
pub(super) fn indices(args: &[SystemTaskArg<Expr>]) -> Vec<usize> {
    let Some((start, text)) = args.iter().enumerate().find_map(|(i, arg)| {
        if let SystemTaskArg::Str(text) = arg {
            Some((i, text))
        } else {
            None
        }
    }) else {
        return Vec::new();
    };
    let Some(bytes) = sv::typecheck::unescape_string_literal(text) else {
        return Vec::new();
    };
    format_conversions(&String::from_utf8_lossy(&bytes))
        .into_iter()
        .enumerate()
        .filter_map(|(i, spec)| matches!(spec, 'v' | 'V').then_some(start + 1 + i))
        .collect()
}

fn reference(expr: &Expr) -> Option<(&str, Option<&ConstExpr>)> {
    match expr {
        Expr::Ident(name) => Some((name, None)),
        Expr::Select { expr, msb, lsb, .. } if msb == lsb => {
            let Expr::Ident(name) = expr.as_ref() else {
                return None;
            };
            Some((name, Some(lsb)))
        }
        _ => None,
    }
}

/// Reserve one byte per bit only for nets whose strength may be read.
/// Ordinary strong drives need no extra storage. Registration precedes
/// procedural lowering, whereas the driver paths are built at elaboration.
pub(super) fn register(
    pm: &mut ProcModule<'_>,
    module: &sv::ir::Module,
    drivers: &ModuleDrivers,
    foreign_writes: &HashMap<String, hierarchy::ForeignWrites>,
) -> Result<(), sv::AnalyzerError> {
    let special = |p: &sv::ir::CombProcess| p.has_drive_strength() || p.is_three_state_gate();
    // The driver of an observed wire may be in another module.
    let mut connected = None;
    let connection_names = || {
        let mut names = HashSet::default();
        for instance in module.instances() {
            for port in instance.port_connections() {
                if let Some(expr) = port.actual_expr() {
                    procedural::expr_idents(expr, &mut names);
                }
            }
        }
        names.extend(
            module
                .ports()
                .iter()
                .filter(|p| {
                    p.is_net()
                        && matches!(
                            p.direction(),
                            sv::ir::PortDirection::Input | sv::ir::PortDirection::Inout
                        )
                })
                .map(|p| p.name().to_owned()),
        );
        let nets = ports::net_names(module);
        names.retain(|n| nets.contains(n.as_str()));
        names
    };
    // A hierarchical assignment may drive a net that has no local
    // writers or ports. Both sides of the alias see the final range,
    // even when local drivers also contribute to it.
    let mut hierarchical = None;
    let mut is_hierarchical =
        |name: &str| {
            hierarchical
                .get_or_insert_with(|| {
                    module
                        .signals()
                        .iter()
                        .filter(|s| s.is_net() && s.hierarchical().is_some())
                        .map(|s| s.name())
                        .chain(ports::net_names(module).into_iter().filter(|name| {
                            foreign_writes.get(*name).is_some_and(|w| w.combinational)
                        }))
                        .collect::<HashSet<_>>()
                })
                .contains(name)
        };
    let mut switches = None;
    let switch_names = || {
        module
            .signals()
            .iter()
            .filter_map(|s| terminal(s.name()).map(|(name, _)| name))
            .collect::<HashSet<_>>()
    };
    let mut names = HashSet::default();
    let mut record = |expr: &Expr| {
        let Some((name, index)) = reference(expr) else {
            return;
        };
        let Some(id) = pm.id(name) else {
            return;
        };
        // A force can override even a statically selected terminal.
        // Use the completed range in that case, as with a run-time
        // select or a whole vector mixing terminals and ordinary drives.
        let mixed = (pm.force_controls(id).is_some()
            || (index.is_some() || pm.var(id).width > 1)
                && index.is_none_or(|i| {
                    sv::typecheck::eval_const_expr_with_types(i, pm.constants, pm.parameter_types)
                        .is_none()
                }))
            && switches.get_or_insert_with(switch_names).contains(name);
        let continuous = drivers.continuous(name);
        if mixed
            || is_hierarchical(name)
            || continuous.is_empty()
                && connected
                    .get_or_insert_with(connection_names)
                    .contains(name)
            || continuous
                .iter()
                .any(|(i, _)| special(&module.comb_processes()[*i]))
        {
            names.insert(name.to_string());
        }
    };
    // A MOS transmits the resolved input drive, including a change of
    // strength alone. Keep those ranges for the downstream resolution.
    for process in module.comb_processes() {
        for (_, data) in net_resolution::mos_inputs(process) {
            if let Some(bit) = mos_bit(pm, data) {
                record(&bit);
            }
        }
    }
    let mut calls = Vec::new();
    for stmt in module
        .initial_processes()
        .iter()
        .flat_map(|p| p.body())
        .chain(module.ff_processes().iter().flat_map(|p| p.body()))
        .chain(module.comb_processes().iter().flat_map(|p| p.body()))
        .chain(module.subroutines().iter().flat_map(|sub| &sub.body))
    {
        stmt.walk(&mut |stmt| {
            if let sv::ir::Stmt::SystemTask { args, .. } = stmt {
                for i in indices(args) {
                    if let Some(SystemTaskArg::Expr(value)) = args.get(i) {
                        record(value);
                    }
                }
            }
        });
        // Ignore ordinary calls without cloning their argument trees.
        stmt.visit(
            &mut |expr| {
                if !procedural::expr_calls(expr, &mut |callee| {
                    matches!(
                        callee,
                        sv::ir::Callee::String(sv::ir::StringOp::Format { .. })
                    )
                }) {
                    return;
                }
                procedural::collect_calls(expr, &mut calls);
                for (callee, args) in calls.drain(..) {
                    if !matches!(
                        callee,
                        sv::ir::Callee::String(sv::ir::StringOp::Format { .. })
                    ) {
                        continue;
                    }
                    let Some((Some(format), values)) = args.split_first() else {
                        continue;
                    };
                    let specs = ff::literal_text(format).map(|s| format_conversions(&s));
                    for (i, value) in values.iter().enumerate() {
                        if let Some(expr) = value
                            && specs
                                .as_ref()
                                .is_none_or(|s| matches!(s.get(i), Some('v' | 'V')))
                        {
                            record(expr);
                        }
                    }
                }
            },
            &mut |_| {},
            &mut |_| {},
        );
    }
    if names.is_empty() {
        return Ok(());
    }
    let nets = net_resolution::ResolvedNets::of(module, drivers, pm.four_state, |name| {
        names.contains(name)
    });
    let mut names: Vec<_> = names.into_iter().collect();
    names.sort_unstable();
    for name in names {
        if nets.by_strength(&name)
            || is_hierarchical(&name)
            || drivers.continuous(&name).is_empty()
            || switches
                .as_ref()
                .is_some_and(|nets| nets.contains(name.as_str()))
        {
            let id = pm.id(&name).expect("observed net");
            let width = pm.var(id).width.checked_mul(8).ok_or_else(|| {
                procedural::unsupported("net strength storage exceeds addressable memory")
            })?;
            // This is continuously driven module state, like the net.
            // A process-local temporary would only be sampled once at
            // monitor registration, losing strength-only changes.
            let id = pm.hidden(sample(&name), width, false, false);
            pm.variables.get_mut(&id).expect("strength signal").hidden = false;
        }
    }
    Ok(())
}

/// The gate binder widens a vector to the array width or replicates
/// a scalar, then selects one zero-based lane per instance (28.3.6).
fn mos_source(data: &Expr) -> (&Expr, Option<&ConstExpr>) {
    if let Expr::Select { expr, msb, lsb, .. } = data
        && msb == lsb
    {
        match &**expr {
            Expr::Resize { expr, .. } => return (expr, Some(lsb)),
            Expr::RepeatConcat { parts, .. } if parts.len() == 1 => return (&parts[0], None),
            _ => {}
        }
    }
    (data, None)
}

/// Select one source bit before deciding if the lane transmits a net
/// strength. Expressions in other concatenation members have no effect
/// on a direct net connection (28.3.6, 28.13).
fn mos_bit(pm: &ProcModule<'_>, data: &Expr) -> Option<Expr> {
    let (mut source, offset) = mos_source(data);
    let Some(offset) = offset else {
        // A one-bit data terminal is shared by all instances. Peel its
        // concatenations without converting a dynamic select to a
        // static part-select.
        while let Expr::Concat(parts) | Expr::RepeatConcat { parts, .. } = source
            && let [part] = parts.as_slice()
        {
            source = part;
        }
        return Some(source.clone());
    };
    let mut pos = usize::try_from(sv::typecheck::eval_const_expr_with_types(
        offset,
        pm.constants,
        pm.parameter_types,
    )?)
    .ok()?;
    while let Expr::Concat(parts) | Expr::RepeatConcat { parts, .. } = source {
        let mut selected = None;
        let mut width = 0;
        for part in parts.iter().rev() {
            let size = sv_expr_natural_width(
                part,
                pm.variables,
                pm.name_to_id,
                pm.constants,
                pm.parameter_types,
            )?;
            width += size;
            if pos < size {
                selected = Some(part);
                break;
            }
            pos -= size;
        }
        if let Some(part) = selected {
            source = part;
        } else if matches!(source, Expr::RepeatConcat { .. }) && width != 0 {
            pos %= width;
        } else {
            return None;
        }
    }
    let parts = ports::input_parts(
        source,
        pm.variables,
        pm.name_to_id,
        pm.constants,
        pm.parameter_types,
    )?;
    let [part] = parts.as_slice() else {
        return None;
    };
    let var = pm.var(part.signal);
    let bit = (part.access.lsb + pos) as i128;
    let index = match var.packed_ranges.as_slice() {
        [(left, right)] if left < right => right.checked_sub(bit)?,
        [(_, right)] => right.checked_add(bit)?,
        _ => bit,
    };
    let index = const_expr_from_i128(index);
    Some(Expr::Select {
        expr: Box::new(Expr::Ident(var.path[0].clone())),
        msb: index.clone(),
        lsb: index,
        signed: false,
    })
}

pub(super) fn mos_range(pm: &ProcModule<'_>, data: &Expr) -> Option<Expr> {
    operand(pm, &mos_bit(pm, data)?, false)
}

/// The packed strength range of a scalar or one selected bit. Its low
/// endpoint occupies bits 3:0 and its high endpoint bits 7:4.
pub(super) fn operand(pm: &ProcModule<'_>, value: &Expr, dynamic_format: bool) -> Option<Expr> {
    let (name, index) = reference(value)?;
    let id = pm.id(name)?;
    let var = pm.var(id);
    if !var.array_dims.is_empty() {
        return None;
    }
    // The analyzer flattens multidimensional packed selections into
    // offsets from bit 0, as in packed_index_offset.
    let (left, right) = match var.packed_ranges.as_slice() {
        [range] => *range,
        _ => (var.width as i128 - 1, 0),
    };
    let captured = |bit| {
        if pm.force_controls(id).is_some() {
            return None;
        }
        let signal = format!("{PASS_PREFIX}{bit}:{name}");
        pm.id(&signal).map(|_| Expr::Ident(signal))
    };
    let constant = index.and_then(|i| {
        sv::typecheck::eval_const_expr_with_types(i, pm.constants, pm.parameter_types)
    });
    if let Some(i) = constant {
        if let Some(range) = captured(i) {
            return Some(range);
        }
    } else if var.width == 1 && index.is_none() {
        if let Some(range) = captured(right) {
            return Some(range);
        }
    }
    let hidden = sample(name);
    let ranges = if pm.id(&hidden).is_some() {
        Expr::Ident(hidden)
    } else {
        // Only the literal vector extension needs an explicit conversion
        // of ordinary logic. A dynamic format can use the raw value.
        if index.is_some() || var.width == 1 || dynamic_format {
            return None;
        }
        let mut parts = Vec::with_capacity(var.width);
        for offset in 0..var.width as i128 {
            let i = if left >= right {
                left - offset
            } else {
                left + offset
            };
            let bit = Expr::Select {
                expr: Box::new(value.clone()),
                msb: const_expr_from_i128(i),
                lsb: const_expr_from_i128(i),
                signed: false,
            };
            parts.push(sv::ast::driven_strength(&bit.into(), sv::ir::DriveStrength::STRONG).into());
        }
        Expr::Concat(parts)
    };
    let Some(index) = index else {
        return Some(ranges);
    };
    let binary = |op, left, right| ConstExpr::Binary {
        op,
        left: Box::new(left),
        right: Box::new(right),
    };
    let low = if let Some(index) = constant {
        const_expr_from_i128((packed_index_offset(var, index)? as i128) * 8)
    } else {
        let position = match var.packed_ranges.as_slice() {
            [(left, right)] if left < right => {
                binary(BinaryOp::Sub, const_expr_from_i128(*right), index.clone())
            }
            [(_, right)] if *right != 0 => {
                binary(BinaryOp::Sub, index.clone(), const_expr_from_i128(*right))
            }
            _ => index.clone(),
        };
        binary(BinaryOp::Mul, position, const_expr_from_i128(8))
    };
    Some(Expr::Select {
        expr: Box::new(ranges),
        msb: binary(BinaryOp::Add, low.clone(), const_expr_from_i128(7)),
        lsb: low,
        signed: false,
    })
}
