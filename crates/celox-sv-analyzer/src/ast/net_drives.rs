//! Implicit continuous drivers of pull and supply nets (IEEE 1800-2023
//! 6.6.5–6). A local net resolves its implicit and explicit drivers by strength.
use super::*;

pub(super) fn lower(
    ports: &[Port],
    instances: &[Instance],
    signals: &mut [Signal],
    processes: &mut Vec<CombProcess>,
) {
    for signal in signals {
        let (value, strength) = match signal.net_drive() {
            NetDrive::None | NetDrive::Charge => continue,
            NetDrive::Pull(value) => (value, crate::ir::DriveStrength::PULL),
            NetDrive::Supply(value) => (value, crate::ir::DriveStrength::SUPPLY),
        };
        let name = signal.name().to_owned();
        // A net that is also a port is driven across the hierarchy;
        // its implicit driver belongs to that resolution, which is not
        // modeled.
        if ports.iter().any(|port| port.name() == name) {
            continue;
        }
        if connected(instances, &name) {
            if matches!(signal.net_drive(), NetDrive::Pull(_)) {
                continue;
            }
        } else {
            signal.net_resolution = NetResolution::Wire;
        }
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
