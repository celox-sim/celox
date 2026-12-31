//! The driven and capacitive states of a local trireg (IEEE 1800-2023 6.6.4).
use super::*;

/// Whether an lvalue targets `name` (whole or selected).
fn targets(lhs: &LValue, name: &str) -> bool {
    matches!(lhs, LValue::Ident(base) | LValue::Select { name: base, .. } if base == name)
}

/// Retarget only a continuous driver's destination. A driver may still read the
/// visible trireg, for example in its own enable expression.
fn retarget(lhs: &mut LValue, name: &str, raw: &str) {
    if let LValue::Ident(base) | LValue::Select { name: base, .. } = lhs
        && base == name
    {
        *base = raw.into();
    }
}

fn retarget_process(process: &mut CombProcess, name: &str, raw: &str) {
    for assignment in &mut process.assignments {
        retarget(&mut assignment.lhs, name, raw);
    }
    for stmt in &mut process.body {
        match stmt {
            Stmt::Assign { lhs, .. } => retarget(lhs, name, raw),
            Stmt::AssignConcat { parts, .. } => {
                for lhs in parts {
                    retarget(lhs, name, raw);
                }
            }
            _ => {}
        }
    }
}

fn process_target_summary(process: &CombProcess, name: &str) -> (bool, bool) {
    let mut hits_name = false;
    let mut hits_other = false;
    let mut visit = |lhs: &LValue| {
        if targets(lhs, name) {
            hits_name = true;
        } else {
            hits_other = true;
        }
    };
    for assignment in &process.assignments {
        visit(&assignment.lhs);
    }
    for stmt in &process.body {
        match stmt {
            Stmt::Assign { lhs, .. } => visit(lhs),
            Stmt::AssignConcat { parts, .. } => {
                for lhs in parts {
                    visit(lhs);
                }
            }
            _ => {}
        }
    }
    (hits_name, hits_other)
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
        .filter_map(|s| match s.net_drive {
            NetDrive::Charge(charge) => {
                s.net_drive = NetDrive::None;
                s.net_resolution = NetResolution::Wire;
                Some((s.name.clone(), s.r#type.clone(), charge))
            }
            _ => None,
        })
        .collect();
    for (name, ty, charge) in charges {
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
        let mut cap = format!("%trireg_cap@{name}");
        for hidden in [&mut raw, &mut held, &mut cap] {
            while dimensions.get(hidden).is_some() {
                hidden.push('_');
            }
        }
        // Keep the original continuous drivers on the visible trireg so active
        // drives retain their true strengths (including MOS/gate resolution),
        // and mirror them onto `raw` so `held` latches resolved driven values
        // and `cap` detects when all drivers release to Z (IEEE 1800-2023
        // 6.6.4, 28.12).
        let mut extra_drivers = Vec::new();
        let mut extra_signals = Vec::new();
        let mut extra_dims = Vec::new();
        for process in processes
            .iter_mut()
            .filter(|p| p.kind == CombProcessKind::ContinuousAssign)
        {
            let (hits_name, hits_other) = process_target_summary(process, &name);
            if !hits_name {
                continue;
            }
            if !hits_other {
                let mut mirrored = process.clone();
                retarget_process(&mut mirrored, &name, &raw);
                extra_drivers.push(mirrored);
            } else {
                // Mixed concatenation LHS: redirect only the trireg target to a
                // dedicated net so sibling targets are not driven twice and no
                // other driver's contribution on `raw` leaks through this
                // driver's strength.
                let mut mix = format!("%trireg_mix@{name}@{}", extra_signals.len());
                while dimensions.get(&mix).is_some()
                    || extra_signals.iter().any(|s: &Signal| s.name == mix)
                {
                    mix.push('_');
                }
                retarget_process(process, &name, &mix);
                for dest in [&name, &raw] {
                    let mut forward = CombProcess::new(
                        CombProcessKind::ContinuousAssign,
                        process.condition.clone(),
                        vec![Assignment::new(
                            LValue::Ident(dest.clone()),
                            Expr::Ident(mix.clone()),
                        )],
                    );
                    forward.drive_strength = process.drive_strength;
                    extra_drivers.push(forward);
                }
                extra_signals.push(Signal::new_net(mix.clone(), ty.clone()));
                extra_dims.push(mix);
            }
        }
        processes.extend(extra_drivers);
        signals.extend(extra_signals);
        for mix in extra_dims {
            dimensions
                .expression_signedness
                .insert(mix.clone(), shape.signed);
            dimensions.insert(mix, shape.clone());
        }
        signals.push(Signal::new_net(raw.clone(), ty));
        dimensions
            .expression_signedness
            .insert(raw.clone(), shape.signed);
        dimensions.insert(raw.clone(), shape);
        let held_ty = procedural::vector_type(width, false);
        dimensions.insert(held.clone(), procedural::dimensions_from_type(&held_ty));
        signals.push(Signal::new(held.clone(), held_ty));
        let mut cap_ty = Type::new(TypeKind::Bit);
        if width > 1 {
            cap_ty.packed_ranges = vec![PackedRange::new(
                ConstExpr::Literal((width - 1).to_string()),
                ConstExpr::Literal("0".into()),
            )];
        }
        dimensions.insert(cap.clone(), procedural::dimensions_from_type(&cap_ty));
        signals.push(Signal::new(cap.clone(), cap_ty));
        let mut bits = Vec::new();
        let mut cap_bits = Vec::with_capacity(width);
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
            cap_bits.push(Expr::Binary {
                left: Box::new(value.clone()),
                op: BinaryOp::EqCase,
                right: Box::new(Expr::Literal("1'bz".into())),
            });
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
        let cap_rhs = if width == 1 {
            cap_bits.pop().unwrap()
        } else {
            Expr::Concat(cap_bits.into_iter().rev().collect())
        };
        processes.push(CombProcess::new(
            CombProcessKind::ContinuousAssign,
            None,
            vec![Assignment::new(LValue::Ident(cap.clone()), cap_rhs)],
        ));
        let capacitive_rhs = if width == 1 {
            Expr::Mux {
                condition: Box::new(Expr::Ident(cap)),
                then_expr: Box::new(Expr::Ident(held)),
                else_expr: Box::new(Expr::Literal("1'bz".into())),
            }
        } else {
            Expr::Concat(
                (0..width)
                    .rev()
                    .map(|offset| {
                        let index = ConstExpr::Literal(offset.to_string());
                        Expr::Mux {
                            condition: Box::new(Expr::Select {
                                expr: Box::new(Expr::Ident(cap.clone())),
                                msb: index.clone(),
                                lsb: index.clone(),
                                signed: false,
                            }),
                            then_expr: Box::new(Expr::Select {
                                expr: Box::new(Expr::Ident(held.clone())),
                                msb: index.clone(),
                                lsb: index,
                                signed: false,
                            }),
                            else_expr: Box::new(Expr::Literal("1'bz".into())),
                        }
                    })
                    .collect(),
            )
        };
        let mut capacitive = CombProcess::new(
            CombProcessKind::ContinuousAssign,
            None,
            vec![Assignment::new(LValue::Ident(name), capacitive_rhs)],
        );
        capacitive.drive_strength = Some(charge.drive_strength());
        processes.push(capacitive);
    }
    Ok(())
}
