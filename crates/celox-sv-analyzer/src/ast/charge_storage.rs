//! The driven and capacitive states of a local trireg (IEEE 1800-2023 6.6.4).
use super::*;

/// Retarget only a continuous driver's destination. A driver may still read the
/// visible trireg, for example in its own enable expression.
fn retarget(lhs: &mut LValue, name: &str, raw: &str) {
    if let LValue::Ident(base) | LValue::Select { name: base, .. } = lhs
        && base == name
    {
        *base = raw.into();
    }
}

pub(super) fn lower(
    tree: &AnalysisContext<'_>,
    dimensions: &mut PackedDimensions,
    ports: &[Port],
    instances: &[Instance],
    signals: &mut Vec<Signal>,
    processes: &mut Vec<CombProcess>,
) -> Converted<()> {
    let charges: Vec<_> = signals
        .iter_mut()
        .filter(|s| s.net_drive == NetDrive::Charge)
        .map(|s| {
            s.net_drive = NetDrive::None;
            (s.name.clone(), s.r#type.clone())
        })
        .collect();
    for (name, ty) in charges {
        if ports.iter().any(|p| p.name() == name) || net_drives::connected(instances, &name) {
            return Err(unsupported(
                "trireg charge sharing through an instance port",
            ));
        }
        let shape = dimensions
            .get(&name)
            .cloned()
            .ok_or_else(|| unsupported("trireg dimensions"))?;
        if !shape.unpacked.is_empty()
            || shape.real
            || shape.string
            || shape.container().is_some()
            || shape.is_2state
        {
            return Err(unsupported("non-four-state packed trireg"));
        }
        let width = lvalue_expr_type(&tree.functions, &LValue::Ident(name.clone()), dimensions)
            .ok_or_else(|| unsupported("trireg packed width"))?
            .width;
        let mut raw = format!("%trireg_drive@{name}");
        let mut held = format!("%trireg_charge@{name}");
        for hidden in [&mut raw, &mut held] {
            while dimensions.get(hidden).is_some() {
                hidden.push('_');
            }
        }
        for process in processes
            .iter_mut()
            .filter(|p| p.kind == CombProcessKind::ContinuousAssign)
        {
            for assignment in &mut process.assignments {
                retarget(&mut assignment.lhs, &name, &raw);
            }
            for stmt in &mut process.body {
                match stmt {
                    Stmt::Assign { lhs, .. } => retarget(lhs, &name, &raw),
                    Stmt::AssignConcat { parts, .. } => {
                        for lhs in parts {
                            retarget(lhs, &name, &raw);
                        }
                    }
                    _ => {}
                }
            }
        }
        signals.push(Signal::new_net(raw.clone(), ty));
        dimensions
            .expression_signedness
            .insert(raw.clone(), shape.signed);
        dimensions.insert(raw.clone(), shape);
        let held_ty = procedural::vector_type(width, false);
        dimensions.insert(held.clone(), procedural::dimensions_from_type(&held_ty));
        signals.push(Signal::new(held.clone(), held_ty));
        let mut bits = Vec::new();
        for offset in 0..width {
            let index = ConstExpr::Literal(offset.to_string());
            // The concatenation gives the resolved data zero-based bit offsets
            // for every original packed range and direction.
            let value = Expr::Select {
                expr: Box::new(Expr::Concat(vec![Expr::Ident(raw.clone())])),
                msb: index.clone(),
                lsb: index.clone(),
                signed: false,
            };
            let lhs = LValue::Select {
                name: held.clone(),
                msb: index.clone(),
                lsb: index,
                signed: false,
                array_slice_width: None,
                array_slice_reversed: false,
                window: None,
                is_2state: false,
            };
            bits.push(Stmt::If {
                condition: Expr::Binary {
                    left: Box::new(value.clone()),
                    op: BinaryOp::NeCase,
                    right: Box::new(Expr::Literal("1'bz".into())),
                },
                then_body: vec![Stmt::Assign {
                    lhs,
                    rhs: value,
                    nonblocking: false,
                }],
                else_body: Vec::new(),
            });
        }
        processes.push(CombProcess::procedural(
            CombProcessKind::AlwaysLatch,
            None,
            bits,
        ));
        processes.push(CombProcess::new(
            CombProcessKind::ContinuousAssign,
            None,
            vec![Assignment::new(LValue::Ident(name), Expr::Ident(held))],
        ));
    }
    Ok(())
}
