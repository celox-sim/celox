//! Inertial continuous drivers (IEEE 1800-2023 10.3.3), as one static
//! process that waits for a change of the assigned value or the time the
//! pending value is due ([`ir::InitialProcess::deadline`]).
use super::*;
use crate::procedural::LoopKind;

pub(super) fn ticks(
    delay: &celox_sv_syntax::AssignmentDelay,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dimensions: &PackedDimensions,
) -> Converted<u64> {
    let [id] = delay.values.as_slice() else {
        return Err(unsupported(
            "delayed continuous assignment with rise/fall/turn-off delays",
        ));
    };
    let native = tree.declarations();
    let mut id = expression_binding::ungroup(*id, native);
    if let celox_sv_syntax::ExprKind::MinTypMax { typical, .. } = native.expression(id).kind {
        id = typical;
    }
    if let celox_sv_syntax::ExprKind::Literal(text) = &native.expression(id).kind
        && let Some(ticks) = timescales::delay_literal(id, text, tree)?
    {
        return Ok(ticks);
    }
    let ticks = constant_binding::bind_in(id, native, tree, session, dimensions)?
        .and_then(|expr| eval_ast_const_expr(&tree.functions, &expr, &dimensions.const_env))
        .and_then(|value| u64::try_from(value).ok())
        .and_then(|value| value.checked_mul(timescales::time_divisor(id, tree).ok()?));
    ticks.ok_or_else(|| {
        unsupported("delayed continuous assignment with nonconstant, negative or overflowing delay")
    })
}

pub(super) fn lower(
    tree: &AnalysisContext<'_>,
    table: &semantic_types::TyTable,
    dimensions: &PackedDimensions,
    signals: &mut Vec<Signal>,
    processes: &mut [CombProcess],
    initial: &mut Vec<InitialProcess>,
) -> Converted<()> {
    for (index, process) in processes.iter_mut().enumerate() {
        let Some(ticks) = process.delay.take() else {
            continue;
        };
        // An explicit zero delay has ordinary continuous-assignment semantics.
        if ticks == 0 {
            continue;
        }
        let [
            Stmt::Assign {
                lhs,
                rhs,
                nonblocking: false,
            },
        ] = process.body.as_slice()
        else {
            return Err(unsupported(
                "delayed continuous assignment to an aggregate or concatenation",
            ));
        };
        if inlining::effectful(rhs) {
            return Err(unsupported("delayed continuous assignment with calls"));
        }
        let name = lhs.name();
        let shape = dimensions
            .get(name)
            .ok_or_else(|| unsupported("delayed continuous assignment target"))?;
        if shape.string
            || shape.real
            || shape.class_in(table).is_some()
            || shape.chandle
            || shape.container().is_some()
            || !shape.unpacked.is_empty()
            || shape.is_unpacked_struct_in(table)
        {
            return Err(unsupported(
                "nonintegral or unpacked delayed continuous assignment",
            ));
        }
        if let LValue::Select { msb, lsb, .. } = lhs
            && [msb, lsb].iter().any(|expr| {
                eval_ast_const_expr(&tree.functions, expr, &dimensions.const_env).is_none()
            })
        {
            return Err(unsupported("dynamic delayed continuous assignment target"));
        }
        let ty = lvalue_expr_type(&tree.functions, lhs, dimensions)
            .ok_or_else(|| unsupported("delayed continuous assignment width"))?;
        let mut storage = Type::new(if shape.is_2state {
            TypeKind::Bit
        } else {
            TypeKind::Logic
        });
        storage.is_signed = ty.signed;
        storage.packed_ranges.push(PackedRange::new(
            ConstExpr::Literal((ty.width - 1).to_string()),
            ConstExpr::Literal("0".into()),
        ));
        let mut serial = index;
        let (driven, sample, due) = loop {
            let name = |part: &str| format!("%continuous_delay{serial}_{part}");
            let names = [name("driven"), name("sample"), name("due")];
            if names.iter().all(|name| {
                dimensions.get(name).is_none()
                    && !signals.iter().any(|signal| signal.name() == *name)
            }) {
                let [driven, sample, due] = names;
                break (driven, sample, due);
            }
            serial += 1;
        };
        // Module storage survives checkpoints.
        signals.push(Signal::new(driven.clone(), storage.clone()));
        signals.push(Signal::new(sample.clone(), storage));
        // A time in ticks of the global precision, as `now` below reads it,
        // below the bit that arms it (`ProcessSlots::deadline`).
        signals.push(Signal::new(
            due.clone(),
            classes::unsigned_type(celox_design::PROCESS_DEADLINE_WIDTH),
        ));

        // A value the target has before the first delay ends, such as the
        // initial value of a sequential UDP (29.3.3), starts both.
        if let Some(value) = process.delay_initial.take() {
            initial.push(InitialProcess {
                creation_order: process.creation_order,
                site: None,
                condition: process.condition.clone(),
                body: [&driven, &sample]
                    .into_iter()
                    .map(|name| Stmt::Assign {
                        lhs: LValue::Ident(name.clone()),
                        rhs: value.clone(),
                        nonblocking: false,
                    })
                    .collect(),
                kind: celox_design::ProcessKind::Initializer,
                validation_body: Vec::new(),
                synthetic: true,
                repeats: false,
                assertion_actions: false,
                deadline: None,
            });
        }
        // Freeze the value after assignment conversion: widening uses the
        // RHS signedness before adopting the destination's signedness.
        let value = coerce_procedural_assignment_rhs(tree, rhs.clone(), lhs, dimensions);
        let binary = |left, op, right| Expr::Binary {
            left: Box::new(left),
            op,
            right: Box::new(right),
        };
        let ident = |name: &String| Expr::Ident(name.clone());
        let assign = |name: &String, rhs| Stmt::Assign {
            lhs: LValue::Ident(name.clone()),
            rhs,
            nonblocking: false,
        };
        let now = Expr::Call {
            callee: Callee::System(SystemFunction::Time),
            // In ticks of the global precision.
            args: vec![Some(Expr::Literal("64'd1".into()))],
            arg_order: Vec::new(),
        };
        let forever = |body| {
            vec![Stmt::Loop {
                kind: LoopKind::Forever,
                init: Vec::new(),
                condition: None,
                step: Vec::new(),
                body,
            }]
        };
        let site = process.process_site.clone().map(|mut site| {
            site.construct = "delayed continuous assignment";
            site
        });
        // `{1'b1, time}`: due at `time`; zero: nothing is due. The 64-bit
        // sum in a concatenation wraps past the end of simulation time.
        let never = Expr::Literal(format!("{}'d0", celox_design::PROCESS_DEADLINE_WIDTH));
        let armed = |time| Expr::Concat(vec![Expr::Literal("1'b1".into()), time]);
        // A change of the evaluated, sized value (a change of its inputs that
        // leaves it unchanged moves nothing) is due `ticks` later; one undoing
        // the pending one before then cancels it, and of several pending the
        // last is applied (inertial delay, 10.3.3). The process waits for the
        // next change or the time a value is due, whichever comes first: the
        // schedulers wake it at `due` too, and a new `due` replaces the time
        // they wait for, so a cancelled update leaves no event. A `due` past
        // the end of simulation time wraps to an earlier time, which the
        // wait does not take as due: the schedulers report the overflow.
        let body = forever(vec![
            Stmt::Wait(binary(
                binary(value.clone(), BinaryOp::NeCase, ident(&sample)),
                BinaryOp::LogicOr,
                binary(ident(&due), BinaryOp::Eq, armed(now.clone())),
            )),
            Stmt::If {
                condition: binary(value.clone(), BinaryOp::NeCase, ident(&sample)),
                then_body: vec![
                    assign(&sample, value),
                    assign(
                        &due,
                        Expr::Mux {
                            condition: Box::new(binary(
                                ident(&sample),
                                BinaryOp::NeCase,
                                ident(&driven),
                            )),
                            then_expr: Box::new(armed(binary(
                                now,
                                BinaryOp::Add,
                                Expr::Literal(format!("64'd{ticks}")),
                            ))),
                            else_expr: Box::new(never.clone()),
                        },
                    ),
                ],
                else_body: vec![assign(&driven, ident(&sample)), assign(&due, never)],
            },
        ]);
        // `due` starts at zero: the first wait finds it due, applies the
        // value the target already has and waits with nothing due.
        initial.push(InitialProcess {
            creation_order: process.creation_order,
            site,
            condition: process.condition.clone(),
            body,
            kind: celox_design::ProcessKind::Regular,
            validation_body: Vec::new(),
            synthetic: true,
            repeats: true,
            assertion_actions: false,
            deadline: Some(due),
        });
        let assignment = Assignment::new(lhs.clone(), Expr::Ident(driven));
        process.body = vec![Stmt::Assign {
            lhs: assignment.lhs.clone(),
            rhs: assignment.rhs.clone(),
            nonblocking: false,
        }];
        process.assignments = vec![assignment];
    }
    Ok(())
}
