//! Synchronous drives of clocking block outputs (IEEE 1800-2023 14.16).
//!
//! `cb.x <= e` evaluates `e` now and updates the clocking signal `x` in the
//! Re-NBA region of the time slot of a clocking event of `cb`, plus the
//! output skew of `x`. A drive executed in a time slot in which the
//! clocking event occurred matures at that event; any other drive matures
//! at the next one, as if it had executed then: a detached process waits for
//! the clocking block to record that event. An intra-assignment cycle
//! delay counts further events of that block before the saved value is driven.
use super::*;
use crate::procedural::{EventEdge, EventItemBase};
use celox_sv_syntax::{ExprId, ExprKind, TimingControlId, TokenRange};

impl BodyBuilder<'_, '_, '_> {
    /// The statements of the synchronous drive `left <= right`, or `None`
    /// if `left` is no clockvar.
    pub(super) fn synchronous_drive(
        &mut self,
        left: ExprId,
        right: ExprId,
        timing: Option<TokenRange>,
        control: Option<TimingControlId>,
    ) -> Converted<Option<Vec<Stmt>>> {
        let native = self.syntax().declarations();
        let mut root = expression_binding::ungroup(left, native);
        while let ExprKind::Select { expression, .. } = &native.expression(root).kind {
            root = expression_binding::ungroup(*expression, native);
        }
        let mut virtual_target = None;
        let mut interface_target = None;
        let (block, var, members) = if let Some(var) =
            clocking::virtual_clockvar(root, native, &self.tree, self.session, &self.dims)
        {
            let var = var?;
            virtual_target = Some((var.interface, var.output));
            (var.block, var.var, Vec::new())
        } else if let Some(path) =
            clocking::clockvar_path(root, native, &self.tree, self.session, &self.dims)
        {
            interface_target = path.interface;
            (path.block, path.var, path.members)
        } else {
            return Ok(None);
        };
        let invalid = |text: String| AnalyzerError::InvalidClocking(text);
        if !members.is_empty() {
            return Err(invalid(format!(
                "a synchronous drive drives a clockvar or a select of one, not a member of `{block}.{var}` (IEEE 1800-2023 14.16)"
            )));
        }
        let delay = control.and_then(|id| native.timing_control(id).cycle_delay(native));
        if timing.is_some() && delay.is_none() {
            return Err(invalid(format!(
                "intra-assignment delay in the synchronous drive of `{block}.{var}` (IEEE 1800-2023 14.16)"
            )));
        }
        let no_output = || clocking::no_output(&block, &var);
        let connection_info = if let Some((_, output)) = &virtual_target {
            output.clone().ok_or_else(no_output)?
        } else if let Some(handle) = &interface_target {
            let imported = scope::imported(&self.tree);
            let event = clocking::interface_signal(&imported, handle, block.clone())?;
            imported
                .clocking_outputs
                .get(&event)
                .and_then(|outputs| outputs.get(&var))
                .cloned()
                .ok_or_else(no_output)?
        } else {
            let mut declaration = clocking::declared(&self.tree, &block)?
                .ok_or_else(|| unsupported(format!("clocking block `{block}` of another scope")))?;
            declaration.bind_drivers(|name| self.dims.get(name).is_some());
            let variable = declaration
                .vars
                .iter()
                .find(|clockvar| clockvar.name == var)
                .ok_or_else(no_output)?;
            let output = variable.output.ok_or_else(no_output)?;
            let bind = |this: &mut Self| -> Converted<clocking::InterfaceOutput> {
                Ok(clocking::InterfaceOutput {
                    signal: variable.driven_signal().to_owned(),
                    parts: clocking::output_parts(variable, &this.tree, this.session, &this.dims)?,
                    timing: clocking::output_timing(output, &this.tree, this.session, &this.dims)?,
                })
            };
            if output.delay.is_some() || variable.expression.is_some() {
                self.in_declaration_scope(bind)?
            } else {
                bind(self)?
            }
        };
        array_compatibility::check_clockvar_drive(
            &self.tree,
            self.session,
            left,
            right,
            &self.dims,
        )?;
        // Count cycles of the target block, independently of the
        // default clocking (14.16). Capture the count before dispatch.
        let mut output = Vec::new();
        let cycles = if let Some(delay) = delay {
            let (value, count) = self.cycle_count(delay, &mut output)?;
            if count == Some(0) {
                None
            } else {
                let (_, name) = self.hidden_of(delay)?;
                output.push(Stmt::Local {
                    name: name.clone(),
                    init: Some(value),
                });
                Some(name)
            }
        } else {
            None
        };
        output.extend(self.effects(&[left, right])?);
        self.prepare_pattern_values(left)?;
        self.prepare_pattern_values(right)?;
        output.append(&mut self.pattern_prelude);
        // A synchronous drive remembers the selected bits across the
        // wait for the clocking event and any cycle delay (14.16).
        self.capture_pending_indices(left, &mut output)?;
        // The target names the clocking signal.
        self.session.clockvar_drive = Some(root);
        let assignment = self.assignment_value("=", true, (left, right));
        self.session.clockvar_drive = None;
        let mut assignment = assignment?;
        if let Some((interface, connection)) = virtual_target {
            // Choose the instance now, before waiting for the event. The
            // dispatch arm and its detached drive then refer only to that
            // instance's signal, marker and counters, even if the handle
            // is subsequently assigned a different instance (25.9.1).
            let [Stmt::Case { items, .. }] = assignment.as_mut_slice() else {
                return Err(unsupported("synchronous drive through a virtual interface"));
            };
            let signal = connection.ok_or_else(no_output)?.signal;
            let (member, _) = virtual_interfaces::member(self.session, &interface, &signal)?;
            let target = member.clone().type_in(&mut self.session.types);
            for item in items {
                item.body = self.schedule_drive(
                    std::mem::take(&mut item.body),
                    &connection_info,
                    &block,
                    cycles.as_deref(),
                    Some(&target),
                    |name| Ok(virtual_interfaces::placeholder(&interface, name)),
                )?;
            }
            output.extend(assignment);
        } else {
            let imported = scope::imported(&self.tree);
            output.extend(self.schedule_drive(
                assignment,
                &connection_info,
                &block,
                cycles.as_deref(),
                None,
                |name| match &interface_target {
                    Some(handle) => clocking::interface_signal(&imported, handle, name),
                    None => Ok(name),
                },
            )?);
        }
        Ok(Some(output))
    }

    fn schedule_drive(
        &mut self,
        assignment: Vec<Stmt>,
        connection: &clocking::InterfaceOutput,
        block: &str,
        cycles: Option<&str>,
        target: Option<&Type>,
        signal: impl Fn(String) -> Converted<String>,
    ) -> Converted<Vec<Stmt>> {
        let Ok([Stmt::Assign { lhs, rhs, .. }]) = <[Stmt; 1]>::try_from(assignment) else {
            return Err(unsupported(
                "synchronous drive of an aggregate clocking signal",
            ));
        };
        // In a package, the signal of the instance has no local shape.
        // Its declaration supplies the full width, a select its own width.
        // A qualified module signal is already renamed to its
        // output storage here. Recover the declaration's shape for the
        // saved payload, while retaining the select's own width.
        let qualified = format!("{}{}", scope::QUALIFIED_MODULE_SIGNAL, lhs.name());
        let shadowed = target.is_none() && self.dims.get(&qualified).is_some();
        let target_shape = target.map(dimensions_from_type);
        let ty = match (target_shape.as_ref(), &lhs) {
            (Some(shape), LValue::Ident(_)) => {
                statements::variable_expr_type(&self.tree.functions, shape, &self.dims.const_env)
            }
            (None, LValue::Ident(_)) if shadowed => lvalue_expr_type(
                &self.tree.functions,
                &LValue::Ident(qualified.clone()),
                &self.dims,
            ),
            _ => lvalue_expr_type(&self.tree.functions, &lhs, &self.dims),
        }
        .ok_or_else(|| unsupported("synchronous drive width"))?;
        let shape = target_shape.as_ref().or_else(|| {
            self.dims
                .get(if shadowed { &qualified } else { lhs.name() })
        });
        let two_state = shape.is_some_and(|shape| shape.is_2state);
        // A whole drive starts at bit zero. A select is expressed in the
        // clockvar's own range, which can differ from the connected signal.
        let origin = if !connection.parts.is_empty() && matches!(lhs, LValue::Select { .. }) {
            let shape = shape.ok_or_else(|| unsupported("clocking output select range"))?;
            clocking::select_origin(shape, &self.tree, &self.dims)?
        } else {
            (0, false)
        };
        // The saved value undergoes assignment conversion when the
        // drive is issued (14.16). An integral temporary would round a
        // real value or convert the contents of a string into bits.
        let scalar =
            shape.filter(|shape| shape.unpacked.is_empty() && matches!(lhs, LValue::Ident(_)));
        let storage =
            if let Some(class) = scalar.and_then(|shape| shape.class_in(&self.session.types)) {
                // The pending drive can be the only reference left to the
                // object. Its saved handle must remain visible to collection.
                classes::handle(&mut self.session.types, &class)
            } else {
                let mut storage = Type::new(match scalar {
                    Some(shape) if shape.shortreal => TypeKind::Shortreal,
                    Some(shape) if shape.real => TypeKind::Real,
                    Some(shape) if shape.string => TypeKind::String,
                    _ if two_state => TypeKind::Bit,
                    _ => TypeKind::Logic,
                });
                storage.is_signed = ty.signed;
                storage.packed_ranges.push(PackedRange::new(
                    ConstExpr::Literal((ty.width - 1).to_string()),
                    ConstExpr::Literal("0".into()),
                ));
                storage
            };
        // The value is evaluated now, whenever the drive matures (14.16).
        // Each execution declares its own value and turn: the process of a
        // drive that matures later keeps those of its execution, as a fork
        // keeps the locals of the scope it forks from (see `Stmt::Local`).
        let mut output = Vec::new();
        let (_, saved) = self.hidden(storage);
        output.push(Stmt::Local {
            name: saved.clone(),
            init: None,
        });
        output.push(Stmt::Assign {
            lhs: LValue::Ident(saved.clone()),
            rhs,
            nonblocking: false,
        });
        let timing = connection.timing;
        let ticks = timing.ticks;
        let writes =
            self.connection_writes(lhs, origin, saved, ty.width, &connection.parts, &signal)?;
        let drives = writes
            .into_iter()
            .map(|(lhs, rhs)| Stmt::DelayedNonblocking {
                control: Box::new(Stmt::Delay {
                    amount: Expr::Literal(format!("64'd{ticks}")),
                    ticks_per_unit: 1,
                    ticks_per_precision: 1,
                    precision_steps_per_tick: 1,
                }),
                assignment: Box::new(Stmt::Assign {
                    lhs,
                    rhs,
                    nonblocking: true,
                }),
                drive: Some(if target.is_some() {
                    celox_design::ClockingDrive::Virtual
                } else {
                    celox_design::ClockingDrive::Static
                }),
            })
            .collect::<Vec<_>>();
        let wait = |name: String| {
            Stmt::WaitEvent(vec![EventItemBase {
                edge: EventEdge::Any,
                expr: Expr::Ident(name),
                iff: None,
            }])
        };
        let increment = |name: String| Stmt::Assign {
            lhs: LValue::Ident(name.clone()),
            rhs: Expr::Binary {
                left: Box::new(Expr::Ident(name)),
                op: BinaryOp::Add,
                right: Box::new(Expr::Literal("64'd1".into())),
            },
            nonblocking: false,
        };
        // The drives executed before an event all mature at it, in the
        // order they were executed (14.16.2): each takes a turn now, and
        // drives when the drives of the turns before it have.
        let mut count = Type::new(TypeKind::Bit);
        count.packed_ranges.push(PackedRange::new(
            ConstExpr::Literal("63".into()),
            ConstExpr::Literal("0".into()),
        ));
        let (_, turn) = self.hidden(count);
        let (issued, matured) = (
            signal(clocking::drives_issued(block))?,
            signal(clocking::drives_matured(block))?,
        );
        let marker = signal(clocking::marker(block))?;
        // Edge skews run after the drive matures. Release its turn
        // immediately so outputs on other edges and later cycles can
        // proceed. Even a skew specifying the clocking edge itself must
        // wait for a later occurrence (14.3). A subsequent edge may
        // have the same timestamp, so wait for the toggle itself.
        let drives = if let Some(edge) = timing.edge {
            let mut branch = vec![wait(signal(clocking::edge_marker(block, edge))?)];
            branch.extend(drives);
            vec![Stmt::Fork {
                join: celox_design::ForkJoin::None,
                unseeded: true,
                branches: vec![branch],
            }]
        } else {
            drives
        };
        let occurred = clocking::occurred(marker.clone());
        let wait_marker = wait(marker);
        let wait_turn = Stmt::Loop {
            kind: LoopKind::While,
            init: Vec::new(),
            condition: Some(Expr::Binary {
                left: Box::new(Expr::Ident(matured.clone())),
                op: BinaryOp::Ne,
                right: Box::new(Expr::Ident(turn.clone())),
            }),
            step: Vec::new(),
            body: vec![wait(matured.clone())],
        };
        let mut issue = vec![
            Stmt::Local {
                name: turn.clone(),
                init: Some(Expr::Ident(issued.clone())),
            },
            increment(issued.clone()),
        ];
        let mut pending = Vec::new();
        let immediate = if let Some(cycles) = cycles {
            // Between events, start counting at the next event. At an
            // event, the first wait already counts for one cycle.
            let name = cycles.to_owned();
            issue.push(Stmt::If {
                condition: occurred.clone(),
                then_body: vec![Stmt::Assign {
                    lhs: LValue::Ident(name.clone()),
                    rhs: Expr::Binary {
                        left: Box::new(Expr::Ident(name.clone())),
                        op: BinaryOp::Sub,
                        right: Box::new(Expr::Literal("1'b1".into())),
                    },
                    nonblocking: false,
                }],
                else_body: Vec::new(),
            });
            // Take a fresh turn for each future event, in issue order.
            // A long drive must not block a later, shorter one (14.16.2).
            pending.push(Stmt::Loop {
                kind: LoopKind::Repeat(Expr::Ident(name.clone())),
                init: Vec::new(),
                condition: None,
                step: Vec::new(),
                body: vec![
                    wait_marker.clone(),
                    wait_turn.clone(),
                    increment(matured.clone()),
                    Stmt::Assign {
                        lhs: LValue::Ident(turn),
                        rhs: Expr::Ident(issued.clone()),
                        nonblocking: false,
                    },
                    increment(issued),
                ],
            });
            Expr::Binary {
                left: Box::new(occurred),
                op: BinaryOp::LogicAnd,
                right: Box::new(Expr::Binary {
                    left: Box::new(Expr::Ident(name)),
                    op: BinaryOp::Eq,
                    right: Box::new(Expr::Literal("1'b0".into())),
                }),
            }
        } else {
            occurred
        };
        pending.extend([wait_marker, wait_turn]);
        pending.extend(drives.iter().cloned());
        pending.push(increment(matured));
        // A process of the analysis, no child of the process:
        // `disable fork` and `wait fork` do not reach the drive.
        issue.push(Stmt::Fork {
            join: celox_design::ForkJoin::None,
            unseeded: true,
            branches: vec![pending],
        });
        output.push(Stmt::If {
            condition: immediate,
            then_body: drives,
            else_body: issue,
        });
        Ok(output)
    }

    /// Distribute a single saved drive over the overlapping bits of an
    /// output connection. A slice of a clockvar may straddle the boundary
    /// of two concatenation operands. Unselected bits retain whatever
    /// value they have when the drive matures.
    fn connection_writes(
        &self,
        lhs: LValue,
        (origin, ascending): (i128, bool),
        saved: String,
        width: usize,
        parts: &[clocking::OutputPart],
        signal: &impl Fn(String) -> Converted<String>,
    ) -> Converted<Vec<(LValue, Expr)>> {
        if parts.is_empty() {
            return Ok(vec![(lhs, Expr::Ident(saved))]);
        }
        let literal = parameters::const_expr_from_i128;
        let (start, window) = match lhs {
            LValue::Ident(_) => (literal(0), None),
            LValue::Select { lsb, window, .. } => (lsb, window),
            _ => return Err(unsupported("clocking output target")),
        };
        // Split the base from the constant adjustment for an
        // indexed part-select. Widen the captured index with its own sign
        // before translating it to possibly negative declared coordinates.
        let (base, adjustment) =
            statements::offset_from_base(&self.tree.functions, &start, &self.dims)
                .ok_or_else(|| unsupported("clocking output select position"))?;
        let overflow = || unsupported("clocking output select bounds");
        // For a run-time element index both the drive and the element
        // move by the same amount. Clip the saved value relative to that
        // element first. The leaf window still excludes invalid indices
        // even when the connection itself is inside a larger structure.
        let mut first = 0;
        let mut last = width as i128 - 1;
        if let Some(window) = &window
            && let Some(at) = &window.at
        {
            let (element, bottom) =
                statements::offset_from_base(&self.tree.functions, at, &self.dims)
                    .ok_or_else(overflow)?;
            if element != base {
                return Err(unsupported("clocking output element offset"));
            }
            let shift = bottom.checked_sub(adjustment).ok_or_else(overflow)?;
            first = first.max(shift.checked_add(window.lsb.into()).ok_or_else(overflow)?);
            last = last.min(shift.checked_add(window.msb.into()).ok_or_else(overflow)?);
            if first > last {
                return Ok(Vec::new());
            }
        }
        let mut payload = Expr::Ident(saved);
        if first != 0 || last != width as i128 - 1 {
            payload = Expr::Select {
                expr: Box::new(payload),
                msb: literal(last),
                lsb: literal(first),
                signed: false,
            };
        }
        let adjustment = if ascending {
            origin.checked_sub(adjustment)
        } else {
            adjustment.checked_sub(origin)
        }
        .ok_or_else(overflow)?;
        let start = match base {
            None => literal(0),
            Some(ConstExpr::Ident(name)) => {
                let local = self.state.locals.iter().rev().find(|v| v.name == *name);
                let source = local.map_or(name, |v| &v.source_name);
                let ty = lvalue_expr_type(
                    &self.tree.functions,
                    &LValue::Ident(source.clone()),
                    &self.dims,
                )
                .ok_or_else(|| unsupported("clocking output select index type"))?;
                let width = ty.width.saturating_add(2).max(64);
                ConstExpr::Resize {
                    expr: Box::new(ConstExpr::Resize {
                        expr: Box::new(ConstExpr::Ident(name.clone())),
                        width,
                        signed: ty.signed,
                    }),
                    width,
                    signed: true,
                }
            }
            Some(expr) => expr.clone(),
        };
        // Translate the original drive to each target's coordinates. The
        // select window clips the same saved payload to each part even if
        // the issuing process selected the bits with a run-time index.
        let mut writes = Vec::new();
        for part in parts {
            let Some(mut bounds) = part.window.clone() else {
                continue;
            };
            let offset = part.offset;
            let index = |bit: i128| -> Converted<ConstExpr> {
                let delta = adjustment.checked_add(bit - offset).ok_or_else(overflow)?;
                let right = if part.ascending {
                    part.right.checked_sub(delta)
                } else {
                    part.right.checked_add(delta)
                }
                .ok_or_else(overflow)?;
                if base.is_none() {
                    return Ok(literal(right));
                }
                // The dynamic term changes sign when exactly one of
                // the two ranges counts up toward its right bound.
                let position = if ascending != part.ascending {
                    ConstExpr::Binary {
                        left: Box::new(literal(0)),
                        op: BinaryOp::Sub,
                        right: Box::new(start.clone()),
                    }
                } else {
                    start.clone()
                };
                Ok(ConstExpr::Binary {
                    left: Box::new(position),
                    op: BinaryOp::Add,
                    right: Box::new(literal(right)),
                })
            };
            // A fixed element window counts from bit zero of the
            // clockvar. Intersect it with this operand before translating
            // to the physical bits of the connected signal (11.5.1).
            if let Some(window) = window.as_ref().filter(|w| w.at.is_none()) {
                let span = i128::from(bounds.msb - bounds.lsb) + 1;
                let low = (i128::from(window.lsb) - offset).max(0);
                let high = (i128::from(window.msb) - offset).min(span - 1);
                if low > high {
                    continue;
                }
                bounds.msb = bounds.lsb + high as u32;
                bounds.lsb += low as u32;
            }
            let lhs = LValue::Select {
                name: signal(part.name.clone())?,
                msb: index(last)?,
                lsb: index(first)?,
                signed: false,
                array_slice_width: None,
                array_slice_reversed: false,
                window: Some(bounds),
                is_2state: part.is_2state,
            };
            // The saved payload is already sized. Each connection
            // leaf has its own state conversion, even when the packed
            // structure containing the leaf is four-state (7.2.1).
            let mut rhs = payload.clone();
            if part.is_2state {
                rhs = Expr::Unary {
                    op: UnaryOp::ToTwoState,
                    expr: Box::new(rhs),
                };
            }
            writes.push((lhs, rhs));
        }
        // Offsets are computed from the least significant end. Schedule
        // in source order, as for an ordinary nonblocking concatenation,
        // so the rightmost operand updates overlapping bits last.
        writes.reverse();
        Ok(writes)
    }
}
