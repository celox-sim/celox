//! IEEE 1800-2023 31.3. Observe both terminals in one process per window
//! so simultaneous transitions cannot race two timestamp updates.
use super::*;
use crate::procedural::{LoopKind, SystemTaskArg};
use celox_sv_syntax::{
    BodyItemKind, DimensionKind, EdgeDescriptor, ExprKind, SetupCheck, TimingCheckEvent,
};

pub(super) fn lower(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dimensions: &PackedDimensions,
    ports: &[Port],
    signals: &mut Vec<Signal>,
    initial: &mut Vec<InitialProcess>,
) -> Converted<()> {
    if !validation::Facts::has_specify_blocks(tree) {
        return Ok(());
    }
    let native = tree.declarations();
    let mut pending = tree.body_membership()?;
    while let Some(id) = pending.pop() {
        let block = match &native.body_item(id).kind {
            BodyItemKind::Specify(block) if !block.setup_checks.is_empty() => block,
            BodyItemKind::Region(items) => {
                pending.extend(items);
                continue;
            }
            _ => continue,
        };
        let scope = parameters::specify_block_paths(block, tree, session, dimensions)?;
        for (index, check) in block.setup_checks.iter().enumerate() {
            let name = check.name(native);
            let limit =
                timescales::constant_delay(check.limit, tree, session, &scope.dimensions, || {
                    if matches!(name, "$setuphold" | "$recrem") {
                        unsupported(format!("{name} with a negative or unrepresentable limit"))
                    } else {
                        AnalyzerError::Parse(format!(
                            "{name} requires a nonnegative constant limit in simulation ticks"
                        ))
                    }
                })?;
            let notifier = check
                .notifier
                .as_ref()
                .map(|notifier| {
                    let key = instances::normalize_identifier(&notifier.spelling);
                    if !signals.iter().any(|s| {
                        s.name() == key
                            && !s.is_net()
                            && !s.is_const()
                            && s.package_variable().is_none()
                            && s.hierarchical().is_none()
                    }) && !ports.iter().any(|p| {
                        p.name() == key
                            && !p.is_net()
                            && !p.is_const()
                            && p.direction() == PortDirection::Output
                    }) {
                        return Err(AnalyzerError::Parse(format!(
                            "{name} notifier `{key}` must be a variable declared in this module"
                        )));
                    }
                    let ty =
                        lvalue_expr_type(&tree.functions, &LValue::Ident(key.clone()), dimensions);
                    if ty.is_none_or(|ty| ty.width != 1)
                        || dimensions.get(&key).is_none_or(|shape| {
                            shape.string || shape.real || !shape.unpacked.is_empty()
                        })
                    {
                        return Err(unsupported(format!("non-scalar {name} notifier")));
                    }
                    Ok(key)
                })
                .transpose()?;
            let data = Event::bind(&check.data, tree, session, &scope.dimensions)?;
            let reference = Event::bind(&check.reference, tree, session, &scope.dimensions)?;
            // The interval is empty for a zero limit. Validate even then.
            if limit != 0 {
                // For nonnegative limits each combined check is equivalent
                // to two independent windows (31.3.3, 31.3.6). Their order
                // differs: setup precedes hold, recovery precedes removal.
                let second = index > 0 && block.setup_checks[index - 1].tokens == check.tokens;
                let after_reference = match name {
                    "$setuphold" => second,
                    "$recrem" => !second,
                    _ => matches!(name, "$hold" | "$recovery"),
                };
                let window = Window {
                    limit,
                    after_reference,
                };
                initial.push(process(
                    check, tree, signals, data, reference, window, notifier,
                ));
            }
        }
    }
    Ok(())
}

fn binary(left: Expr, op: BinaryOp, right: Expr) -> Expr {
    Expr::Binary {
        left: Box::new(left),
        op,
        right: Box::new(right),
    }
}

fn unary(op: UnaryOp, expr: Expr) -> Expr {
    Expr::Unary {
        op,
        expr: Box::new(expr),
    }
}

fn assign(name: &str, rhs: Expr) -> Stmt {
    Stmt::Assign {
        lhs: LValue::Ident(name.into()),
        rhs,
        nonblocking: false,
    }
}

fn literal(value: &str) -> Expr {
    Expr::Literal(value.into())
}

fn ident(name: &str) -> Expr {
    Expr::Ident(name.into())
}

struct Event<'a> {
    terminal: Expr,
    storage: Type,
    edges: &'a [EdgeDescriptor],
    condition: Option<Expr>,
}

impl<'a> Event<'a> {
    fn bind(
        event: &'a TimingCheckEvent,
        tree: &AnalysisContext<'_>,
        session: &mut Session,
        dimensions: &PackedDimensions,
    ) -> Converted<Self> {
        let native = tree.declarations();
        let id = event.terminal;
        let base = if let ExprKind::Select {
            expression,
            dimension,
        } = &native.expression(id).kind
        {
            let indices = match dimension.kind {
                DimensionKind::Index(index) => [Some(index), None],
                DimensionKind::Range { left, right } => [Some(left), Some(right)],
                _ => return Err(unsupported("timing check terminal select")),
            };
            for index in indices.into_iter().flatten() {
                if constant_binding::bind(index, tree, session, dimensions)?
                    .and_then(|e| eval_ast_const_expr(&tree.functions, &e, &dimensions.const_env))
                    .is_none()
                {
                    return Err(AnalyzerError::Parse(
                        "timing check terminal requires a constant select".into(),
                    ));
                }
            }
            *expression
        } else {
            id
        };
        let ExprKind::Name(name) = &native.expression(base).kind else {
            return Err(unsupported("timing check terminal"));
        };
        let key = instances::normalize_identifier(&name.spelling);
        if dimensions.get(&key).is_none()
            || dimensions.parameter_values.contains_key(&key)
            || dimensions.const_env.contains_key(&key)
        {
            return Err(AnalyzerError::Parse(format!(
                "expected a signal for timing check terminal `{key}`"
            )));
        }
        let ty = expression_types::type_of(tree, session, id, native, dimensions)?;
        let semantic_types::TyData::Packed(packed) = session.types.data(ty) else {
            return Err(unsupported("nonintegral timing check terminal"));
        };
        let mut storage = Type::new(if packed.four_state {
            TypeKind::Logic
        } else {
            TypeKind::Bit
        });
        storage.packed_ranges.push(PackedRange::new(
            ConstExpr::Literal((packed.bits() - 1).to_string()),
            ConstExpr::Literal("0".into()),
        ));
        let condition = event.condition.map(|condition| {
            let id = expression_binding::ungroup(condition, native);
            let ty = expression_types::type_of(tree, session, id, native, dimensions)?;
            if !session.types.is_integral(ty) {
                return Err(unsupported("nonintegral timing check condition"));
            }
            let value = expression_binding::bind(id, tree, session, dimensions)?;
            let value = substitute_expr_constants_with_parameter_literals(
                tree, session, value, &dimensions.const_env, &dimensions.parameter_values,
            );
            // 31.7: only == and != enable a check on an indeterminate
            // result. All other conditions require a known one in the LSB.
            let lsb = Expr::Resize { expr: Box::new(value), width: 1, signed: false };
            Ok(if matches!(&native.expression(id).kind, ExprKind::Binary { operator, .. } if matches!(&**operator, "==" | "!=")) {
                binary(lsb, BinaryOp::NeCase, literal("1'b0"))
            } else {
                binary(lsb, BinaryOp::EqCase, literal("1'b1"))
            })
        }).transpose()?;
        Ok(Self {
            terminal: expression_binding::bind(id, tree, session, dimensions)?,
            storage,
            edges: &event.edges,
            condition,
        })
    }

    fn changed(&self, old: &str) -> Expr {
        binary(ident(old), BinaryOp::NeCase, self.terminal.clone())
    }

    fn triggered(&self, old: &str) -> Expr {
        use EdgeDescriptor::*;
        // A vector has one event when any bit makes a matching transition
        // (31.8). The masks keep X and Z together (31.5), and compare the
        // old and new values of the same bit before the reduction.
        let high = |v| unary(UnaryOp::ToTwoState, v);
        let low = |v| high(unary(UnaryOp::BitNot, v));
        let unknown = |v: Expr| {
            unary(
                UnaryOp::BitNot,
                binary(high(v.clone()), BinaryOp::BitOr, low(v)),
            )
        };
        let edge = self
            .edges
            .iter()
            .map(|edge| {
                let before = ident(old);
                let after = self.terminal.clone();
                let (from, to) = match edge {
                    ZeroOne => (low(before), high(after)),
                    ZeroX => (low(before), unknown(after)),
                    XOne => (unknown(before), high(after)),
                    OneZero => (high(before), low(after)),
                    OneX => (high(before), unknown(after)),
                    XZero => (unknown(before), low(after)),
                };
                binary(from, BinaryOp::BitAnd, to)
            })
            .reduce(|a, b| binary(a, BinaryOp::BitOr, b));
        let transition = edge.map_or_else(|| self.changed(old), |bits| unary(UnaryOp::RedOr, bits));
        if let Some(enabled) = &self.condition {
            binary(transition, BinaryOp::LogicAnd, enabled.clone())
        } else {
            transition
        }
    }
}

struct Window {
    limit: u64,
    after_reference: bool,
}

fn process(
    check: &SetupCheck,
    tree: &AnalysisContext<'_>,
    signals: &mut Vec<Signal>,
    data: Event<'_>,
    reference: Event<'_>,
    window: Window,
    notifier: Option<String>,
) -> InitialProcess {
    let name = check.name(tree.declarations());
    let Window {
        limit,
        after_reference,
    } = window;
    let relation = if after_reference { "after" } else { "before" };
    let mut signal = |suffix, ty| {
        let prefix = name.trim_start_matches('$');
        let mut name = format!("%{prefix}_{}:{suffix}", check.tokens.start);
        while signals.iter().any(|signal| signal.name() == name) {
            name.push('_');
        }
        signals.push(Signal::new(name.clone(), ty));
        name
    };
    let previous_data = signal("data", data.storage.clone());
    let previous_reference = signal("reference", reference.storage.clone());
    let time_type = classes::unsigned_type(celox_design::PROCESS_DELAY_WIDTH);
    let valid = signal("valid", Type::new(TypeKind::Bit));
    let stamp = signal("stamp", time_type.clone());
    let now = Expr::Call {
        callee: Callee::System(SystemFunction::Time),
        args: vec![Some(literal("64'd1"))],
        arg_order: Vec::new(),
    };
    let elapsed = binary(now.clone(), BinaryOp::Sub, ident(&stamp));
    let within = binary(
        elapsed.clone(),
        BinaryOp::Lt,
        Expr::Literal(format!("64'd{limit}")),
    );
    let mut violation = vec![Stmt::SystemTask {
        task: SystemTask::Severity(system_functions::Severity::Warning),
        args: vec![
            SystemTaskArg::Str(format!(
                "{name} violation: %0d ticks {relation} reference, required {limit}"
            )),
            SystemTaskArg::Expr(elapsed),
        ],
        site: procedural::source_span(check.tokens, tree),
        assertion: None,
        home: None,
    }];
    if let Some(name) = notifier {
        // Table 31-13 allows either known value from X. Choose zero.
        violation.push(assign(
            &name,
            Expr::Mux {
                condition: Box::new(binary(ident(&name), BinaryOp::EqCase, literal("1'b0"))),
                then_expr: Box::new(literal("1'b1")),
                else_expr: Box::new(Expr::Mux {
                    condition: Box::new(binary(ident(&name), BinaryOp::EqCase, literal("1'bz"))),
                    then_expr: Box::new(ident(&name)),
                    else_expr: Box::new(literal("1'b0")),
                }),
            },
        ));
    }
    let mut cycle = vec![Stmt::Wait(binary(
        data.changed(&previous_data),
        BinaryOp::LogicOr,
        reference.changed(&previous_reference),
    ))];
    let check_window = |event| Stmt::If {
        condition: binary(
            event,
            BinaryOp::LogicAnd,
            binary(ident(&valid), BinaryOp::LogicAnd, within),
        ),
        then_body: violation,
        else_body: Vec::new(),
    };
    let data_event = data.triggered(&previous_data);
    let reference_event = reference.triggered(&previous_reference);
    if after_reference {
        // Hold and recovery include the reference tick. Commit it before
        // testing the data event, including a simultaneous transition.
        cycle.push(Stmt::If {
            condition: reference_event,
            then_body: vec![assign(&stamp, now), assign(&valid, literal("1'b1"))],
            else_body: Vec::new(),
        });
        cycle.push(check_window(data_event));
    } else {
        // Setup and removal exclude the reference tick, even across deltas.
        // Only promote the pending timestamp on a later tick.
        let pending = signal("pending", Type::new(TypeKind::Bit));
        let pending_time = signal("pending_time", time_type);
        cycle.push(Stmt::If {
            condition: binary(
                ident(&pending),
                BinaryOp::LogicAnd,
                binary(now.clone(), BinaryOp::Gt, ident(&pending_time)),
            ),
            then_body: vec![
                assign(&stamp, ident(&pending_time)),
                assign(&valid, literal("1'b1")),
                assign(&pending, literal("1'b0")),
            ],
            else_body: Vec::new(),
        });
        cycle.push(check_window(reference_event));
        cycle.push(Stmt::If {
            condition: data_event,
            then_body: vec![
                assign(&pending_time, now),
                assign(&pending, literal("1'b1")),
            ],
            else_body: Vec::new(),
        });
    }
    cycle.push(assign(&previous_data, data.terminal.clone()));
    cycle.push(assign(&previous_reference, reference.terminal.clone()));
    InitialProcess {
        creation_order: check.tokens.start,
        site: None,
        condition: None,
        body: vec![
            // Snapshot declaration-initialized terminal values and arm the
            // monitor before any ordinary time-0 `initial` procedure runs so
            // declaration initialization never synthesizes spurious x->0/x->1
            // edges while real procedural transitions at time 0 are observed
            // (IEEE 1800-2023 6.8, 10.5, 31.3).
            assign(&previous_data, data.terminal),
            assign(&previous_reference, reference.terminal),
            Stmt::Loop {
                kind: LoopKind::Forever,
                init: Vec::new(),
                condition: None,
                step: Vec::new(),
                body: cycle,
            },
        ],
        kind: celox_design::ProcessKind::Regular,
        validation_body: Vec::new(),
        synthetic: true,
        repeats: true,
        assertion_clock_uses: AssertionClockUses::default(),
        assertion_actions: false,
        arms_before_initial: true,
        deadline: None,
    }
}
