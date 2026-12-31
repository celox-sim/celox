//! Implicit continuous drivers of pull and supply nets (IEEE 1800-2023
//! 6.6.5–6). A net resolves its implicit and explicit drivers by strength.
use super::*;

pub(super) fn lower(ports: &mut [Port], signals: &mut [Signal], processes: &mut Vec<CombProcess>) {
    let mut push_driver = |name: String, value: bool, strength: crate::ir::DriveStrength| {
        let mut driver = CombProcess::new(
            CombProcessKind::ContinuousAssign,
            None,
            vec![Assignment::new(
                LValue::Ident(name),
                Expr::Literal(if value { "'1" } else { "'0" }.into()),
            )],
        );
        driver.drive_strength = Some(strength);
        processes.push(driver);
    };
    for port in ports.iter_mut() {
        let (value, strength) = match port.net_drive() {
            NetDrive::None | NetDrive::Charge(_) => continue,
            NetDrive::Pull(value) => (value, crate::ir::DriveStrength::PULL),
            NetDrive::Supply(value) => (value, crate::ir::DriveStrength::SUPPLY),
        };
        port.net_resolution = NetResolution::Wire;
        push_driver(port.name().to_owned(), value, strength);
    }
    for signal in signals {
        let (value, strength) = match signal.net_drive() {
            NetDrive::None | NetDrive::Charge(_) => continue,
            NetDrive::Pull(value) => (value, crate::ir::DriveStrength::PULL),
            NetDrive::Supply(value) => (value, crate::ir::DriveStrength::SUPPLY),
        };
        let name = signal.name().to_owned();
        // If the port declaration already carried this net drive, avoid
        // emitting a duplicate implicit driver; otherwise lower a non-ANSI
        // body pull/supply net declaration for the port here.
        if let Some(port) = ports.iter_mut().find(|port| port.name() == name) {
            if !matches!(port.net_drive(), NetDrive::None | NetDrive::Charge(_)) {
                continue;
            }
            port.net_resolution = NetResolution::Wire;
            port.net_kind = signal.net_kind;
        }
        // Keep the implicit driver even when the net connects to a child.
        // Collapsing an inout joins its drivers to this wire, so a child
        // releasing the bus exposes the pull again (23.3.3).
        signal.net_resolution = NetResolution::Wire;
        push_driver(name, value, strength);
    }
}

/// With stable external inputs, repeated bitwise OR or AND of a net
/// with the same operand cannot undo its own result (11.4.8). Exclude
/// inversions, XOR and other feedback that can keep oscillating.
fn feedback_operand<'a>(name: &str, rhs: &'a mut Expr) -> Option<&'a mut String> {
    let operand = match rhs {
        Expr::Binary {
            left,
            op: BinaryOp::BitOr | BinaryOp::BitAnd,
            right,
        } => {
            let (own, other) = if matches!(&**left, Expr::Ident(n) if n == name) {
                (left, right)
            } else if matches!(&**right, Expr::Ident(n) if n == name) {
                (right, left)
            } else {
                return None;
            };
            if lifetimes::expr_reads(other, name) || inlining::effectful(other) {
                return None;
            }
            &mut **own
        }
        value => value,
    };
    match operand {
        Expr::Ident(n) if n == name => Some(n),
        _ => None,
    }
}

/// A bus keeper drives a resolved net back onto itself, or uses that net
/// to control a switch. Evaluate the feedback on changes of the resolved
/// value (4.9.1, 4.9.5), so the next resolution can depend on the previous
/// value without a cycle in the combinational graph. Keep all strengths
/// and other drivers in the ordinary resolution path.
pub(super) fn feedback(
    switches: &mut [pass_switches::Switch],
    dimensions: &mut PackedDimensions,
    ports: &[Port],
    signals: &mut Vec<Signal>,
    processes: &mut [CombProcess],
    initial: &mut Vec<InitialProcess>,
) {
    let mut samples = HashMap::<String, String>::default();
    let mut sample = |name: &str| -> Option<String> {
        if let Some(previous) = samples.get(name) {
            return Some(previous.clone());
        }
        let ty = signals
            .iter()
            .find(|s| s.name() == name && s.is_net())
            .map(|s| s.r#type())
            .or_else(|| {
                ports
                    .iter()
                    .find(|p| p.name() == name && p.is_net())
                    .map(|p| p.r#type())
            })?;
        let shape = dimensions.get(name)?.clone();
        if !shape.unpacked.is_empty() || shape.real || shape.string || shape.container().is_some() {
            return None;
        }
        let mut previous = format!("%net_feedback@{name}");
        while dimensions.get(&previous).is_some() {
            previous.push('_');
        }
        signals.push(Signal::new(previous.clone(), ty.clone()));
        dimensions.insert(previous.clone(), shape);
        let store = |rhs| Stmt::Assign {
            lhs: LValue::Ident(previous.clone()),
            rhs,
            nonblocking: false,
        };
        let process = |kind, body| InitialProcess {
            creation_order: 0,
            site: None,
            condition: None,
            body,
            kind,
            validation_body: Vec::new(),
            synthetic: true,
            repeats: false,
            assertion_clock_uses: AssertionClockUses::default(),
            assertion_actions: false,
            arms_before_initial: false,
            deadline: None,
        };
        // A feedback wire without any other active drive starts floating.
        initial.push(process(
            celox_design::ProcessKind::Initializer,
            vec![store(Expr::Literal("'z".into()))],
        ));
        let value = Expr::Ident(name.into());
        initial.push(process(
            celox_design::ProcessKind::Regular,
            vec![Stmt::Loop {
                kind: crate::procedural::LoopKind::Forever,
                init: Vec::new(),
                condition: None,
                step: Vec::new(),
                body: vec![
                    Stmt::Wait(Expr::Binary {
                        left: Box::new(value.clone()),
                        op: BinaryOp::NeCase,
                        right: Box::new(Expr::Ident(previous.clone())),
                    }),
                    store(value),
                ],
            }],
        ));
        samples.insert(name.into(), previous.clone());
        Some(previous)
    };
    for process in processes {
        if process.kind == CombProcessKind::ContinuousAssign
            && process.delay.is_none()
            && !process.net_delay
            && let [
                Stmt::Assign {
                    lhs: LValue::Ident(name),
                    rhs,
                    ..
                },
            ] = process.body.as_mut_slice()
            && let Some(value) = feedback_operand(name, rhs)
            && let Some(previous) = sample(name)
        {
            *value = previous;
            if let [assignment] = process.assignments.as_mut_slice() {
                assignment.rhs = rhs.clone();
            }
        }
    }
    for switch in switches {
        switch.sample_feedback(&mut sample);
    }
}

/// Whether an instance connection in the module references `name`.
pub(super) fn connected(instances: &[Instance], name: &str) -> bool {
    fn mentions(expr: &Expr, name: &str) -> bool {
        match expr {
            Expr::Ident(ident) => ident == name,
            Expr::Select { expr, .. } | Expr::Resize { expr, .. } | Expr::Unary { expr, .. } => {
                mentions(expr, name)
            }
            Expr::Concat(parts) | Expr::RepeatConcat { parts, .. } => {
                parts.iter().any(|part| mentions(part, name))
            }
            _ => false,
        }
    }
    instances
        .iter()
        .flat_map(|instance| &instance.port_connections)
        .any(|connection| {
            connection.actual() == name
                || connection
                    .actual_expr()
                    .is_some_and(|expr| mentions(expr, name))
        })
}
