//! IEEE 1800-2023 31.3 and 31.4. Observe each check in one process
//! so simultaneous transitions cannot race two timestamp updates.
use super::*;
use crate::procedural::{LoopKind, SystemTaskArg};
use celox_sv_syntax::{
    BodyItemKind, DimensionKind, EdgeDescriptor, ExprKind, SetupCheck, TimingCheckEvent,
    TimingCheckOptions,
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
            let threshold = if let Some(TimingCheckOptions::WidthThreshold(id)) = check.options {
                timescales::constant_delay(id, tree, session, &scope.dimensions, || {
                    AnalyzerError::Parse("$width requires a nonnegative constant threshold".into())
                })?
            } else {
                0
            };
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
            // At zero, only $skew can report a violation. Validate all
            // arguments even when we can omit the monitor.
            if limit != 0 || name == "$skew" {
                // For nonnegative limits each combined check is equivalent
                // to two independent windows (31.3.3, 31.3.6). Their order
                // differs: setup precedes hold, recovery precedes removal.
                let second = index > 0 && block.setup_checks[index - 1].tokens == check.tokens;
                let window = match name {
                    "$skew" => Window::Skew(limit),
                    "$period" => Window::Period(limit),
                    "$width" => Window::Width { limit, threshold },
                    "$hold" | "$recovery" => Window::After(limit),
                    "$setuphold" if second => Window::After(limit),
                    "$recrem" if !second => Window::After(limit),
                    _ => Window::Before(limit),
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

enum Window {
    Before(u64),
    After(u64),
    Skew(u64),
    Period(u64),
    Width { limit: u64, threshold: u64 },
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
    let (limit, relation, comparison) = match window {
        Window::Before(limit) => (limit, "before reference", BinaryOp::Lt),
        Window::After(limit) | Window::Width { limit, .. } => {
            (limit, "after reference", BinaryOp::Lt)
        }
        Window::Skew(limit) => (limit, "after reference", BinaryOp::Gt),
        Window::Period(limit) => (limit, "since previous edge", BinaryOp::Lt),
    };
    let mut signal = |suffix, ty| {
        let prefix = name.trim_start_matches('$');
        let mut name = format!("%{prefix}_{}:{suffix}", check.tokens.start);
        while signals.iter().any(|signal| signal.name() == name) {
            name.push('_');
        }
        signals.push(Signal::new(name.clone(), ty));
        name
    };
    let previous_data = (check.data.terminal != check.reference.terminal)
        .then(|| signal("data", data.storage.clone()));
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
    let violated = binary(
        elapsed.clone(),
        comparison,
        Expr::Literal(format!("64'd{limit}")),
    );
    // A width at or below the glitch threshold (zero by default)
    // or at or above the limit does not violate the check (31.4.4).
    let violated = if let Window::Width { threshold, .. } = window {
        binary(
            violated,
            BinaryOp::LogicAnd,
            binary(
                elapsed.clone(),
                BinaryOp::Gt,
                Expr::Literal(format!("64'd{threshold}")),
            ),
        )
    } else {
        violated
    };
    let mut violation = vec![Stmt::SystemTask {
        task: SystemTask::Severity(system_functions::Severity::Warning),
        args: vec![
            SystemTaskArg::Str(format!(
                "{name} violation: %0d ticks {relation}, required {limit}"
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
    let mut changed = reference.changed(&previous_reference);
    if let Some(old) = &previous_data {
        changed = binary(data.changed(old), BinaryOp::LogicOr, changed);
    }
    let mut cycle = vec![Stmt::Wait(changed)];
    let check_window = |event| Stmt::If {
        condition: binary(
            event,
            BinaryOp::LogicAnd,
            binary(ident(&valid), BinaryOp::LogicAnd, violated),
        ),
        then_body: violation,
        else_body: Vec::new(),
    };
    let reference_event = reference.triggered(&previous_reference);
    let data_event = data.triggered(previous_data.as_deref().unwrap_or(&previous_reference));
    if matches!(window, Window::Before(_)) {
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
    } else {
        let record = Stmt::If {
            condition: reference_event,
            then_body: vec![assign(&stamp, now), assign(&valid, literal("1'b1"))],
            else_body: Vec::new(),
        };
        let check = check_window(data_event);
        if matches!(window, Window::Period(_) | Window::Width { .. }) {
            // End the previous interval before starting another on this
            // edge. The two events share one terminal and one snapshot.
            cycle.extend([check, record]);
        } else {
            // A new stamp takes precedence for simultaneous data.
            // $skew stays active even after a violation (31.4.1).
            cycle.extend([record, check]);
        }
    }
    if let Some(old) = &previous_data {
        cycle.push(assign(old, data.terminal.clone()));
    }
    cycle.push(assign(&previous_reference, reference.terminal.clone()));
    // Snapshot declaration-initialized terminals before ordinary time-0
    // `initial` procedures. Declaration initializers must not fabricate edges
    // but procedural transitions at time 0 count (6.8, 10.5, 31.3 and 31.4).
    let mut body = Vec::new();
    if let Some(old) = previous_data {
        body.push(assign(&old, data.terminal));
    }
    body.push(assign(&previous_reference, reference.terminal));
    body.push(Stmt::Loop {
        kind: LoopKind::Forever,
        init: Vec::new(),
        condition: None,
        step: Vec::new(),
        body: cycle,
    });
    InitialProcess {
        creation_order: check.tokens.start,
        site: None,
        condition: None,
        body,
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
