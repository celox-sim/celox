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

fn process_is_effectful(process: &CombProcess) -> bool {
    process
        .condition
        .as_ref()
        .is_some_and(inlining::effectful_position)
        || process
            .assignments
            .iter()
            .any(|assignment| inlining::effectful(&assignment.rhs))
        || process.body.iter().any(|stmt| match stmt {
            Stmt::Assign { rhs, .. } | Stmt::AssignConcat { rhs, .. } => inlining::effectful(rhs),
            _ => false,
        })
}

fn retarget_lvals_with_drvs(process: &mut CombProcess, name: &str, drvs: &[Option<String>]) {
    let mut assign_idx = 0usize;
    for assignment in &mut process.assignments {
        if targets(&assignment.lhs, name) {
            if let Some(Some(drv)) = drvs.get(assign_idx) {
                assignment.lhs = LValue::Ident(drv.clone());
            }
            assign_idx += 1;
        }
    }
    let mut body_idx = 0usize;
    for stmt in &mut process.body {
        match stmt {
            Stmt::Assign { lhs, .. } => {
                if targets(lhs, name) {
                    if let Some(Some(drv)) = drvs.get(body_idx) {
                        *lhs = LValue::Ident(drv.clone());
                    }
                    body_idx += 1;
                }
            }
            Stmt::AssignConcat { parts, .. } => {
                for lhs in parts {
                    if targets(lhs, name) {
                        if let Some(Some(drv)) = drvs.get(body_idx) {
                            *lhs = LValue::Ident(drv.clone());
                        }
                        body_idx += 1;
                    }
                }
            }
            _ => {}
        }
    }
}

fn collect_target_lvals(process: &CombProcess, name: &str) -> (Vec<LValue>, bool) {
    let mut matched = Vec::new();
    let mut hits_other = false;
    let mut visit = |lhs: &LValue| {
        if targets(lhs, name) {
            matched.push(lhs.clone());
        } else {
            hits_other = true;
        }
    };
    if !process.body.is_empty() {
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
    } else {
        for assignment in &process.assignments {
            visit(&assignment.lhs);
        }
    }
    (matched, hits_other)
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
        // Keep active drivers on the visible trireg at their true strengths
        // while mirroring resolved driven values onto `raw` so `held` latches
        // driven values and `cap` detects when all drivers release to Z
        // (IEEE 1800-2023 6.6.4, 28.12). Evaluate continuous assignment RHSs
        // once into dedicated exact-width nets and forward them to both `name`
        // and `raw` so side-effecting calls never run twice, sibling driver
        // strengths cannot leak, and partial slices never retain undriven bits.
        let mut extra_drivers = Vec::new();
        let mut extra_signals = Vec::new();
        for process in processes
            .iter_mut()
            .filter(|p| p.kind == CombProcessKind::ContinuousAssign)
        {
            let (targeted_lvals, hits_other) = collect_target_lvals(process, &name);
            if targeted_lvals.is_empty() {
                continue;
            }
            if process.three_state_gate && !hits_other && !process_is_effectful(process) {
                let mut mirrored = process.clone();
                retarget_process(&mut mirrored, &name, &raw);
                extra_drivers.push(mirrored);
            } else {
                let drv_specs: Option<Vec<_>> = targeted_lvals
                    .iter()
                    .map(|lhs| match lhs {
                        LValue::Ident(_) => Some((lhs.clone(), ty.clone(), shape.clone())),
                        _ => {
                            let expr_ty = lvalue_expr_type(&tree.functions, lhs, dimensions)?;
                            let slice_ty = procedural::vector_type(expr_ty.width, expr_ty.signed);
                            let slice_shape = procedural::dimensions_from_type(&slice_ty);
                            Some((lhs.clone(), slice_ty, slice_shape))
                        }
                    })
                    .collect();
                let Some(drv_specs) = drv_specs else {
                    let mut mirrored = process.clone();
                    retarget_process(&mut mirrored, &name, &raw);
                    extra_drivers.push(mirrored);
                    continue;
                };
                let mut drvs = Vec::with_capacity(drv_specs.len());
                let mut forwarded = Vec::with_capacity(drv_specs.len());
                for (lhs, drv_ty, drv_shape) in drv_specs {
                    let mut drv = format!("%trireg_drv@{name}@{}", extra_signals.len());
                    while dimensions.get(&drv).is_some()
                        || extra_signals.iter().any(|s: &Signal| s.name == drv)
                    {
                        drv.push('_');
                    }
                    dimensions
                        .expression_signedness
                        .insert(drv.clone(), drv_shape.signed);
                    dimensions.insert(drv.clone(), drv_shape);
                    extra_signals.push(Signal::new_net(drv.clone(), drv_ty));
                    drvs.push(Some(drv.clone()));
                    forwarded.push((lhs, drv));
                }
                let strength = process.drive_strength;
                retarget_lvals_with_drvs(process, &name, &drvs);
                if !hits_other {
                    process.drive_strength = None;
                }
                for dest in [&name, &raw] {
                    for (orig_lhs, drv) in &forwarded {
                        let mut dst_lhs = orig_lhs.clone();
                        retarget(&mut dst_lhs, &name, dest);
                        let mut forward = CombProcess::new(
                            CombProcessKind::ContinuousAssign,
                            process.condition.clone(),
                            vec![Assignment::new(dst_lhs, Expr::Ident(drv.clone()))],
                        );
                        forward.drive_strength = strength;
                        extra_drivers.push(forward);
                    }
                }
            }
        }
        processes.extend(extra_drivers);
        signals.extend(extra_signals);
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
