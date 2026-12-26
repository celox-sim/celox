//! Native timing payloads feed the existing process suspension semantics.
use super::*;
use celox_sv_syntax::{
    EventControl, ExprId, ExprKind, TimingControlId, TimingControlKind, TimingEdge,
};

/// An independent process registered before its issuer can trigger its event.
pub(super) fn arm(body: Vec<Stmt>) -> Stmt {
    Stmt::Fork {
        join: celox_design::ForkJoin::Arm,
        unseeded: true,
        branches: vec![body],
    }
}

impl BodyBuilder<'_, '_, '_> {
    /// A controlled ->> schedules work independent of the issuing activation (15.5.1).
    pub(super) fn controlled_event_trigger(
        &mut self,
        target: Expr,
        control: TimingControlId,
        repeat_count: Option<ExprId>,
    ) -> Converted<Vec<Stmt>> {
        use celox_design::ProcessOp;
        let native = self.syntax().declarations();
        let mut statements = Vec::new();
        let (op, arguments) = match &native.timing_control(control).kind {
            TimingControlKind::Delay { .. } => {
                self.delayed_nonblocking = true;
                let delay = self.native_timing_control(control);
                self.delayed_nonblocking = false;
                let Stmt::Delay {
                    amount,
                    ticks_per_unit,
                    ticks_per_precision,
                    precision_steps_per_tick,
                } = delay?
                else {
                    return Err(crate::ast::timing::disagreement());
                };
                let ticks = Expr::Call {
                    callee: system_functions::Callee::System(
                        system_functions::SystemFunction::DelayTicks {
                            unit_exponent: ticks_per_unit.ilog10() as u8,
                            precision_exponent: ticks_per_precision.ilog10() as u8,
                            subtick_exponent: precision_steps_per_tick.ilog10() as u8,
                        },
                    ),
                    args: vec![Some(amount)],
                    arg_order: Vec::new(),
                };
                (ProcessOp::TriggerNonblocking, vec![target, ticks])
            }
            TimingControlKind::Event(event) => {
                let mut named =
                    |id| events::is_handle(&self.tree, self.session, id, native, &self.dims);
                let handles = match event {
                    EventControl::Named(id) if named(*id) => Some(vec![*id]),
                    EventControl::Items(items)
                        if items.iter().all(|item| {
                            item.edge == TimingEdge::Any
                                && item.iff.is_none()
                                && named(item.expression)
                        }) =>
                    {
                        Some(items.iter().map(|item| item.expression).collect())
                    }
                    EventControl::Wildcard => {
                        return Err(unsupported("implicit nonblocking event trigger control"));
                    }
                    _ => None,
                };
                let Some(handles) = handles else {
                    let ty = classes::handle(&mut self.session.types, events::CLASS);
                    let (_, name) = self.hidden(ty);
                    statements.push(Stmt::Local {
                        name: name.clone(),
                        init: Some(target),
                    });
                    let mut body =
                        self.repeated_control(control, repeat_count, true, &mut statements)?;
                    body.push(Stmt::Eval(events::call(
                        ProcessOp::TriggerNonblocking,
                        vec![Expr::Ident(name)],
                    )));
                    statements.push(arm(body));
                    return Ok(statements);
                };
                let count = if let Some(id) = repeat_count {
                    self.control_repeat_count(id, &mut statements)?
                } else {
                    Expr::Literal("1'b1".into())
                };
                let mut arguments = vec![count, target];
                for handle in handles {
                    arguments.push(self.native_value(handle)?);
                }
                (ProcessOp::TriggerOnEvent, arguments)
            }
        };
        statements.push(Stmt::Eval(events::call(op, arguments)));
        Ok(statements)
    }

    fn control_repeat_count(&mut self, count: ExprId, output: &mut Vec<Stmt>) -> Converted<Expr> {
        output.extend(self.effects(&[count])?);
        let value = self.native_value(count)?;
        output.append(&mut self.pattern_prelude);
        let native = self.syntax().declarations();
        let ty = expression_types::type_of(&self.tree, self.session, count, native, &self.dims)?;
        if !matches!(
            self.session.types.data(ty),
            semantic_types::TyData::Packed(_)
                | semantic_types::TyData::Real
                | semantic_types::TyData::Shortreal
        ) {
            return Err(unsupported("nonnumeric intra-assignment repeat count"));
        }
        Ok(value)
    }

    /// Check the count for either form of cycle delay (14.11, 14.16).
    /// Constant counts need no run-time test for zero.
    pub(super) fn cycle_count(
        &mut self,
        count: ExprId,
        output: &mut Vec<Stmt>,
    ) -> Converted<(Expr, Option<i128>)> {
        let native = self.syntax().declarations();
        let ty = expression_types::type_of(&self.tree, self.session, count, native, &self.dims)?;
        const INVALID: &str =
            "a cycle delay requires a non-negative integer count (IEEE 1800-2023 14.11)";
        if !matches!(
            self.session.types.data(ty),
            semantic_types::TyData::Packed(_)
        ) {
            return Err(AnalyzerError::InvalidClocking(INVALID.into()));
        }
        output.extend(self.effects(&[count])?);
        let value = self.native_value(count)?;
        output.append(&mut self.pattern_prelude);
        if !inlining::calls_subroutine(&value)
            && let Some(constant) = expr_to_const(self.session, value.clone())
            && let Some(cycles) =
                eval_ast_const_expr(&self.tree.functions, &constant, &self.dims.const_env)
        {
            if cycles < 0 {
                return Err(AnalyzerError::InvalidClocking(INVALID.into()));
            }
            return Ok((value, Some(cycles)));
        }

        // Save the count once, including any side effects. An unknown
        // value also fails the non-negative test in four-state mode.
        let (_, name) = self.hidden_of(count)?;
        output.push(Stmt::Local {
            name: name.clone(),
            init: Some(value),
        });
        let value = Expr::Ident(name);
        output.push(Stmt::If {
            condition: Expr::Binary {
                left: Box::new(value.clone()),
                op: BinaryOp::Ge,
                right: Box::new(Expr::Literal("0".into())),
            },
            then_body: Vec::new(),
            else_body: vec![Stmt::SystemTask {
                task: system_functions::SystemTask::Fatal,
                args: vec![
                    SystemTaskArg::Expr(Expr::Literal("1".into())),
                    SystemTaskArg::Str(INVALID.into()),
                ],
                site: None,
                assertion: None,
                home: None,
            }],
        });
        Ok((value, None))
    }

    /// A positive count waits for that many future clocking block
    /// events. Zero accepts an event already observed in this time slot,
    /// just as a wait on the event's triggered property does (14.11).
    fn cycle_delay(&mut self, count: ExprId) -> Converted<Vec<Stmt>> {
        use celox_design::ProcessOp;
        self.allow_timing("cycle delay")?;
        let event = clocking::default_event(&self.tree)?;
        let mut output = Vec::new();
        let (value, cycles) = self.cycle_count(count, &mut output)?;
        let wait = |op| Stmt::Eval(events::call(op, vec![Expr::Ident(event.clone())]));
        let repeat = |value| Stmt::Loop {
            kind: LoopKind::Repeat(value),
            init: Vec::new(),
            condition: None,
            step: Vec::new(),
            body: vec![wait(ProcessOp::WaitEvent)],
        };
        if let Some(cycles) = cycles {
            output.push(match cycles {
                0 => wait(ProcessOp::WaitTriggered),
                1 => wait(ProcessOp::WaitEvent),
                _ => repeat(value),
            });
        } else {
            output.push(Stmt::If {
                condition: Expr::Binary {
                    left: Box::new(value.clone()),
                    op: BinaryOp::Eq,
                    right: Box::new(Expr::Literal("1'b0".into())),
                },
                then_body: vec![wait(ProcessOp::WaitTriggered)],
                else_body: vec![repeat(value)],
            });
        }
        Ok(output)
    }

    /// Capture the repeat count in the issuing activation. Independent
    /// controls keep their own count across later executions of this site.
    pub(super) fn repeated_control(
        &mut self,
        control: TimingControlId,
        repeat_count: Option<ExprId>,
        independent: bool,
        output: &mut Vec<Stmt>,
    ) -> Converted<Vec<Stmt>> {
        let waits = self.timing_control_statements(control)?;
        let Some(count) = repeat_count else {
            return Ok(waits);
        };
        let value = self.control_repeat_count(count, output)?;
        let value = if independent {
            let (_, name) = self.hidden_of(count)?;
            output.push(Stmt::Local {
                name: name.clone(),
                init: Some(value),
            });
            Expr::Ident(name)
        } else {
            value
        };
        Ok(vec![Stmt::Loop {
            kind: LoopKind::Repeat(value),
            init: Vec::new(),
            condition: None,
            step: Vec::new(),
            body: waits,
        }])
    }

    pub(super) fn native_timing_control(
        &mut self,
        id: TimingControlId,
    ) -> Result<Stmt, AnalyzerError> {
        let control = self.syntax().declarations().timing_control(id);
        match &control.kind {
            TimingControlKind::Delay {
                value,
                parenthesized,
            } => {
                self.allow_timing("delay control")?;
                let literal = expression_binding::ungroup(*value, self.syntax().declarations());
                let ticks = if self.delayed_nonblocking {
                    timescales::nba_ticks(literal, &self.tree, self.session, &self.dims)?
                } else if let ExprKind::Literal(text) =
                    &self.syntax().declarations().expression(literal).kind
                {
                    timescales::delay_literal(literal, text, &self.tree)?
                } else {
                    None
                };
                if let Some(ticks) = ticks {
                    return Ok(Stmt::Delay {
                        amount: Expr::Literal(format!("64'd{ticks}")),
                        ticks_per_unit: 1,
                        ticks_per_precision: 1,
                        precision_steps_per_tick: 1,
                    });
                }
                Ok(Stmt::Delay {
                    amount: self.native_delay(*value, *parenthesized)?,
                    ticks_per_unit: timescales::time_divisor(*value, &self.tree)?,
                    ticks_per_precision: timescales::precision_divisor(*value, &self.tree)?,
                    precision_steps_per_tick: timescales::precision_steps_per_tick(
                        *value, &self.tree,
                    )?,
                })
            }
            TimingControlKind::Event(event) => {
                self.allow_timing("event control")?;
                match event {
                    EventControl::Items(items)
                        if items.iter().all(|item| {
                            item.edge == TimingEdge::Any
                                && item.iff.is_none()
                                && events::is_handle(
                                    &self.tree,
                                    self.session,
                                    item.expression,
                                    self.syntax().declarations(),
                                    &self.dims,
                                )
                        }) =>
                    {
                        let handles = items
                            .iter()
                            .map(|item| self.native_value(item.expression))
                            .collect::<Converted<Vec<_>>>()?;
                        Ok(Stmt::Eval(events::call(
                            celox_design::ProcessOp::WaitEvent,
                            handles,
                        )))
                    }
                    EventControl::Items(items) => {
                        let mut result = Vec::with_capacity(items.len());
                        for item in items {
                            let edge = match item.edge {
                                TimingEdge::Any => EventEdge::Any,
                                TimingEdge::Pos => EventEdge::Pos,
                                TimingEdge::Neg => EventEdge::Neg,
                                TimingEdge::Both => EventEdge::Both,
                            };
                            self.check_edge_type(&edge, item.expression)?;
                            result.push(EventItemBase {
                                edge,
                                expr: self.event_item_value(item.expression, item.edge)?,
                                iff: item.iff.map(|iff| self.native_condition(iff)).transpose()?,
                            });
                        }
                        Ok(Stmt::WaitEvent(result))
                    }
                    EventControl::Named(id)
                        if events::is_handle(
                            &self.tree,
                            self.session,
                            *id,
                            self.syntax().declarations(),
                            &self.dims,
                        ) =>
                    {
                        let event = self.native_value(*id)?;
                        Ok(Stmt::Eval(events::call(
                            celox_design::ProcessOp::WaitEvent,
                            vec![event],
                        )))
                    }
                    // `@c` is `@(c)` (9.4.2).
                    EventControl::Named(id) => Ok(Stmt::WaitEvent(vec![EventItemBase {
                        edge: EventEdge::Any,
                        expr: self.event_item_value(*id, TimingEdge::Any)?,
                        iff: None,
                    }])),
                    // The statement it controls gives its event expression.
                    EventControl::Wildcard => Err(crate::ast::timing::disagreement()),
                }
            }
        }
    }

    /// A named item captures its event object when the wait begins (15.5.2).
    /// Keep the intrinsic on the item to distinguish its trigger from a
    /// change of the handle variable in a value expression.
    fn event_item_value(&mut self, id: ExprId, edge: TimingEdge) -> Converted<Expr> {
        let named = events::is_handle(
            &self.tree,
            self.session,
            id,
            self.syntax().declarations(),
            &self.dims,
        );
        let value = self.native_value(id)?;
        if !named
            && edge == TimingEdge::Any
            && let Some(container) = containers::native_type(
                id,
                self.tree.declarations(),
                &self.tree,
                self.session,
                &self.dims,
            )?
            && array_compatibility::native_unpacked_shape(id, &self.tree, self.session, &self.dims)
                .is_none()
            && container.contains_element_references()
        {
            return Ok(classes::object_call(
                system_functions::ObjectOp::ContainerValue,
                vec![value],
            ));
        }
        if named && edge != TimingEdge::Any {
            return Err(unsupported("edge qualifier on a named event"));
        }
        Ok(if named {
            events::call(celox_design::ProcessOp::WaitEvent, vec![value])
        } else {
            value
        })
    }

    /// An event control whose events are members of interface instances
    /// that virtual interfaces denote, `@(posedge vif.clk)` (IEEE 1800-2023
    /// 25.9). Each member item selects the member of the instance its
    /// handle denotes, so the handle is an operand of its event expression
    /// (9.4.2): retargeting the handle is an event when the selection changes
    /// as the item's edge requires. The items keep their own edges, counts
    /// and `iff` gates. The handle becoming `null` also wakes the process,
    /// which checks the handles after every wake and so reports the access
    /// through `null` rather than an edge of the selection it ends. A handle that an automatic
    /// variable, an argument or a class property holds is read when the wait begins.
    /// The statements that wait for the event control or delay `id` as a
    /// procedural timing control does: through
    /// [`Self::virtual_event_control`] when it reads members through virtual
    /// interfaces.
    pub(super) fn timing_control_statements(
        &mut self,
        id: TimingControlId,
    ) -> Result<Vec<Stmt>, AnalyzerError> {
        let native = self.syntax().declarations();
        if let Some(count) = native.timing_control(id).cycle_delay(native) {
            return self.cycle_delay(count);
        }
        if let Some(wait) = self.sequence_event(id)? {
            return Ok(vec![wait]);
        }
        if let Some(stmts) = self.virtual_event_control(id)? {
            return Ok(stmts);
        }
        let control = self.native_timing_control(id)?;
        let mut stmts = std::mem::take(&mut self.pattern_prelude);
        if !stmts.is_empty() && !matches!(control, Stmt::Delay { .. }) {
            return Err(unsupported("pattern matching in an event expression"));
        }
        stmts.push(control);
        Ok(stmts)
    }

    pub(super) fn virtual_event_control(
        &mut self,
        id: TimingControlId,
    ) -> Result<Option<Vec<Stmt>>, AnalyzerError> {
        let native = self.syntax().declarations();
        let control = native.timing_control(id);
        let TimingControlKind::Event(EventControl::Items(items)) = &control.kind else {
            return Ok(None);
        };
        if !items.iter().any(|item| {
            virtual_interfaces::native_member(
                &self.tree,
                self.session,
                item.expression,
                native,
                &self.dims,
            )
            .is_some()
        }) {
            return Ok(None);
        }
        // A named event through a virtual interface is the event of the
        // instance the handle denotes (15.5): a wait on it waits for a
        // trigger of that event, as one on any event handle does. The event
        // is the one the handle denotes when the wait begins: a later
        // retargeting of the handle no more changes what the process waits
        // for than assigning the event variable does (15.5.5.1).
        if items.iter().all(|item| {
            events::is_handle(
                &self.tree,
                self.session,
                item.expression,
                native,
                &self.dims,
            )
        }) {
            return Ok(None);
        }
        self.allow_timing("event control")?;
        let mut handles: Vec<Expr> = Vec::new();
        // The handles that no variable of the design holds, read once when
        // the wait begins: a local copy of each, with the copy.
        let mut copies: Vec<(Expr, Expr, Stmt)> = Vec::new();
        let mut events = Vec::with_capacity(items.len());
        for item in items {
            let edge = match item.edge {
                TimingEdge::Any => EventEdge::Any,
                TimingEdge::Pos => EventEdge::Pos,
                TimingEdge::Neg => EventEdge::Neg,
                TimingEdge::Both => EventEdge::Both,
            };
            self.check_edge_type(&edge, item.expression)?;
            // The member is read below without the binder.
            expression_binding::check_chandle_read(
                item.expression,
                &self.tree,
                native,
                &self.dims,
                self.session,
            )?;
            let iff = item.iff.map(|iff| self.native_condition(iff)).transpose()?;
            if events::is_handle(
                &self.tree,
                self.session,
                item.expression,
                native,
                &self.dims,
            ) {
                events.push(EventItemBase {
                    edge,
                    expr: self.event_item_value(item.expression, item.edge)?,
                    iff,
                });
                continue;
            }
            let expr = match virtual_interfaces::native_member(
                &self.tree,
                self.session,
                item.expression,
                native,
                &self.dims,
            )
            .transpose()?
            {
                Some((handle, ty, member)) => {
                    if virtual_interfaces::is_event_member(self.session, &ty, &member)? {
                        if item.edge != TimingEdge::Any {
                            return Err(unsupported("edge qualifier on a named event"));
                        }
                        let event = self.native_value(item.expression)?;
                        events.push(EventItemBase {
                            edge,
                            expr: events::call(celox_design::ProcessOp::WaitEvent, vec![event]),
                            iff,
                        });
                        continue;
                    }
                    let handle = self.native_value(handle)?;
                    if self.reads_reference_formal(&handle) {
                        return Err(unsupported(
                            "wait on a member through a virtual interface that a ref formal names",
                        ));
                    }
                    // A handle that an automatic variable or an argument
                    // holds is read when the wait begins (IEEE 1800-2023
                    // 9.4.2): the wait is on the member of the instance it
                    // denotes then. A handle a class property holds is
                    // watched instead: a store of the property retargets
                    // the wait to the member of the instance it denotes
                    // from the assignment on (9.4.2, 25.9), as a module
                    // variable's does.
                    let copied = !self.watched_handle(&handle) && !self.watched_property(&handle);
                    let handle = if !copied {
                        if !handles.contains(&handle) {
                            handles.push(handle.clone());
                        }
                        handle
                    } else if let Some((_, copy, _)) = copies.iter().find(|(source, _, _)| {
                        // A handle whose evaluation may have effects is read
                        // for each item.
                        *source == handle && virtual_interfaces::pure(&handle)
                    }) {
                        copy.clone()
                    } else {
                        let copy_type =
                            virtual_interfaces::value_type(&mut self.session.types, (*ty).clone());
                        let (_, unique) = self.hidden(copy_type);
                        let copy = Expr::Ident(unique.clone());
                        // Each activation of the wait has its own copy.
                        copies.push((
                            handle.clone(),
                            copy.clone(),
                            Stmt::Local {
                                name: unique,
                                init: Some(handle),
                            },
                        ));
                        copy
                    };
                    // A write of the selected member is an event at the
                    // write; a change of the selection, at the change.
                    for (signal, denotes) in
                        virtual_interfaces::watched_writes(self.session, &handle, &ty, &member)?
                    {
                        events.push(EventItemBase {
                            edge,
                            expr: signal,
                            iff: Some(match &iff {
                                Some(iff) => Expr::Binary {
                                    left: Box::new(denotes),
                                    op: BinaryOp::LogicAnd,
                                    right: Box::new(iff.clone()),
                                },
                                None => denotes,
                            }),
                        });
                    }
                    // A copy does not change during the wait, so its
                    // selection does not either.
                    if copied {
                        continue;
                    }
                    virtual_interfaces::watched(&self.tree, self.session, handle, &ty, &member)?
                }
                None => self.native_value(item.expression)?,
            };
            events.push(EventItemBase { edge, expr, iff });
        }
        events.extend(handles.iter().map(|handle| EventItemBase {
            edge: EventEdge::Pos,
            expr: virtual_interfaces::is_null(handle),
            iff: None,
        }));
        let checks = handles
            .iter()
            .map(|handle| Stmt::Eval(virtual_interfaces::null_check(handle)))
            .collect::<Vec<_>>();
        // A copy is `null` for the whole wait if it is at its start.
        let mut stmts = copies
            .iter()
            .flat_map(|(_, copy, assign)| {
                [
                    assign.clone(),
                    Stmt::Eval(virtual_interfaces::null_check(copy)),
                ]
            })
            .collect::<Vec<_>>();
        stmts.extend(checks.clone());
        stmts.push(Stmt::WaitEvent(events));
        stmts.extend(checks);
        Ok(Some(vec![virtual_interfaces::event_block(stmts)]))
    }

    /// `wait (condition)` (IEEE 1800-2023 9.4.3), whose condition may read
    /// members of interface instances that virtual interfaces denote; see
    /// [`Self::virtual_event_control`] for how it is sensitive to them.
    pub(super) fn wait_statements(&mut self, condition: Expr) -> Result<Vec<Stmt>, AnalyzerError> {
        let mut handles = Vec::new();
        virtual_interfaces::read_handles(&condition, &mut handles);
        if handles.is_empty() {
            return Ok(vec![Stmt::Wait(condition)]);
        }
        if !handles
            .iter()
            .all(|handle| self.watched_handle(handle) || self.watched_property(handle))
        {
            return Err(unsupported_watch());
        }
        // The process evaluates the condition, so a read through `null`
        // fails only where the condition's guards let it be evaluated.
        Ok(vec![Stmt::Wait(condition)])
    }

    /// Whether a level wait can watch handle `handle` that a class property
    /// holds, of the method's object (`this.p`, or `p` in a method) or of an
    /// object a watched variable holds: the wait evaluates its condition
    /// again after each store of the property, as it does for any property
    /// it reads, and after each change of the variable, so it follows a
    /// change of the handle as well as of the member it selects (IEEE
    /// 1800-2023 9.4.2, 9.4.3). `this` does not change during the
    /// activation.
    pub(super) fn watched_property(&self, handle: &Expr) -> bool {
        let Expr::Call {
            callee: Callee::Object(op),
            args,
            ..
        } = handle
        else {
            return false;
        };
        let mut this = Expr::Ident(classes::THIS.to_string());
        self.rename_expr(&mut this);
        matches!(**op, system_functions::ObjectOp::Load(_))
            && matches!(args.as_slice(), [Some(object)]
                if *object == this || self.watched_handle(object))
    }

    /// Whether a wait can watch handle `handle`, of a virtual interface or a
    /// named event, for changes: whether the variable it is read from is
    /// storage of the design (see [`Self::design_storage`]), whatever selects
    /// or container element reads read it there, and it calls no subroutine.
    /// An event expression on it follows changes of the variable and of the
    /// index operands (IEEE 1800-2023 9.4.2). A handle reached through an
    /// object, a class property, has no storage of the design.
    pub(super) fn watched_handle(&self, handle: &Expr) -> bool {
        virtual_interfaces::reads_storage_only(handle)
            && virtual_interfaces::base_variable(handle)
                .is_some_and(|name| self.design_storage(name))
    }

    /// Whether variable `name` is storage of the design by its declaration:
    /// a variable of the module, or a local with a static lifetime, which
    /// keeps its storage between activations (6.21). An automatic local or
    /// argument belongs to its activation.
    pub(super) fn design_storage(&self, name: &str) -> bool {
        !self.state.locals.iter().any(|local| local.name == name)
            || self.state.statics.iter().any(|(local, _)| local == name)
    }

    /// Whether handle expression `handle` reads a reference formal, which
    /// names the actual's storage (IEEE 1800-2023 13.5.2).
    fn reads_reference_formal(&self, handle: &Expr) -> bool {
        let mut handle = handle.clone();
        let mut found = false;
        rename_expr_idents(&mut handle, &mut |name| {
            found |= self.reference_formals.contains(name.as_str());
            None
        });
        found
    }

    /// Whether `id` is `@*` (or `@(*)`), whose event expression the
    /// statement it controls determines (see [`implicit_event`]).
    pub(super) fn implicit_event_control(
        &self,
        id: TimingControlId,
    ) -> Result<bool, AnalyzerError> {
        let control = self.syntax().declarations().timing_control(id);
        if !matches!(
            control.kind,
            TimingControlKind::Event(EventControl::Wildcard)
        ) {
            return Ok(false);
        }
        self.allow_timing("event control")?;
        Ok(true)
    }

    fn native_delay(
        &mut self,
        mut value: ExprId,
        parenthesized: bool,
    ) -> Result<Expr, AnalyzerError> {
        let native = self.syntax().declarations();
        if parenthesized {
            value = expression_binding::ungroup(value, native);
            if let ExprKind::MinTypMax { typical, .. } = native.expression(value).kind {
                value = typical;
            }
        }
        virtual_interfaces::check_operator(
            &self.tree,
            self.session,
            value,
            native,
            &self.dims,
            "delay",
        )?;
        expression_binding::check_chandle_array_operand(
            value,
            native,
            &self.tree,
            self.session,
            &self.dims,
        )?;
        if parenthesized {
            return self.native_value(value);
        }
        expression_binding::check_chandle_read(
            value,
            &self.tree,
            native,
            &self.dims,
            self.session,
        )?;
        match &native.expression(value).kind {
            ExprKind::Literal(text) if text.chars().all(|c| c.is_ascii_digit() || c == '_') => {
                Ok(Expr::Literal(text.replace('_', "")))
            }
            // A real_number delay value such as `#1.5` (A.2.2.3).
            ExprKind::Literal(text)
                if text.contains(['.', 'e', 'E'])
                    && text.replace('_', "").parse::<f64>().is_ok() =>
            {
                Ok(Expr::Literal(text.replace('_', "")))
            }
            ExprKind::Name(name) => {
                let mut result = Expr::Ident(instances::normalize_identifier(&name.spelling));
                self.rename_expr(&mut result);
                Ok(result)
            }
            ExprKind::Member { .. } => {
                let delay = value;
                let mut parts = Vec::new();
                loop {
                    match &native.expression(value).kind {
                        ExprKind::Member {
                            expression,
                            separator,
                            name,
                        } if separator == "." => {
                            parts.push(instances::normalize_identifier(&name.spelling));
                            value = *expression;
                        }
                        // A package-scoped identifier (A.6.5 delay_value,
                        // ps_identifier) is bound like any other value.
                        ExprKind::Member { separator, .. } if separator == "::" => {
                            return self.native_value(delay);
                        }
                        ExprKind::Name(name) => {
                            parts.push(instances::normalize_identifier(&name.spelling));
                            break;
                        }
                        _ => return Err(unsupported("delay value")),
                    }
                }
                parts.reverse();
                let mut result = Expr::Ident(parts.join("."));
                self.rename_expr(&mut result);
                Ok(result)
            }
            _ => Err(unsupported("delay value")),
        }
    }
}

/// The wait of an `@*` that controls the statement lowered to `body`, with
/// the branches constant folding removed from it in `removed`: an event of
/// any change of each variable the statement reads (IEEE 1800-2023
/// 9.4.2.2). The frontend reads the statements with the analysis that gives
/// a combinational `always @*` its sensitivity, so both count the same
/// reads, the defaults of omitted subroutine arguments included.
pub(super) fn implicit_event(body: &[Stmt], removed: &[Stmt]) -> Stmt {
    implicit_event_kind(body, removed, false)
}

pub(super) fn implicit_event_kind(body: &[Stmt], removed: &[Stmt], always_comb: bool) -> Stmt {
    // The reads of a nested event control through a virtual interface are
    // its timing, not reads of the statements.
    Stmt::WaitImplicit {
        reads: body
            .iter()
            .chain(removed)
            .map(virtual_interfaces::without_event_blocks)
            .collect(),
        always_comb,
    }
}

/// A wait through a virtual interface that neither a static variable nor a
/// class property of a watched object holds.
fn unsupported_watch() -> AnalyzerError {
    unsupported(
        "wait on a member through a virtual interface held by an automatic variable \
         or an argument, or by a class property of an object that one holds",
    )
}

impl BodyBuilder<'_, '_, '_> {
    /// An edge samples the low bit of an integral operand (9.4.2).
    /// Check even a body that is never called.
    fn check_edge_type(
        &mut self,
        edge: &EventEdge,
        expression: celox_sv_syntax::ExprId,
    ) -> Result<(), AnalyzerError> {
        let edge = match edge {
            EventEdge::Any => return Ok(()),
            EventEdge::Pos => "posedge",
            EventEdge::Neg => "negedge",
            EventEdge::Both => "edge",
        };
        let native = self.syntax().declarations();
        // An expression whose type the analyzer does not tell is checked
        // where it is lowered, as before.
        let Ok(ty) =
            expression_types::type_of(&self.tree, self.session, expression, native, &self.dims)
        else {
            return Ok(());
        };
        expression_binding::check_chandle_array_operand(
            expression,
            self.syntax().declarations(),
            &self.tree,
            self.session,
            &self.dims,
        )?;
        if matches!(
            self.session.types.data(ty),
            semantic_types::TyData::Real | semantic_types::TyData::Shortreal
        ) {
            return Err(AnalyzerError::RealEdgeEvent { edge });
        }
        Ok(())
    }
}
