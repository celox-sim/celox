//! Statements without a body: assignments, expressions, event triggers and `disable`.
use super::*;

impl BodyBuilder<'_, '_, '_> {
    pub(super) fn reject_tagged_integral_target(
        &mut self,
        root: celox_sv_syntax::ExprId,
    ) -> Converted<()> {
        if expression_binding::targets_tagged_union(
            root,
            self.syntax().declarations(),
            &self.tree,
            self.session,
            &self.dims,
        )? {
            return Err(unsupported("integral update of a tagged union"));
        }
        Ok(())
    }

    /// The statements of `id` used as a statement, when it is an increment
    /// or decrement.
    pub(super) fn update_statement(
        &mut self,
        id: celox_sv_syntax::ExprId,
    ) -> Converted<Option<Vec<Stmt>>> {
        let celox_sv_syntax::ExprKind::Unary {
            operator,
            expression,
            ..
        } = &self.syntax().declarations().expression(id).kind
        else {
            return Ok(None);
        };
        if !matches!(operator.as_str(), "++" | "--") {
            return Ok(None);
        }
        let increment = operator == "++";
        let mut stmts = self.effects(&[*expression])?;
        self.update(id, *expression, None, increment, &mut stmts)?;
        Ok(Some(stmts))
    }

    /// `assign target = value;` in a procedure (IEEE 1800-2023 10.6.1).
    /// A subsequent assign or deassign can replace each driver separately.
    pub(super) fn procedural_assign(
        &mut self,
        id: celox_sv_syntax::AssignId,
    ) -> Converted<Vec<Stmt>> {
        let assign = self.syntax().declarations().assign_statement(id);
        // A procedural continuous assignment is one `variable_assignment`
        // without a strength or a delay (A.6.2).
        let [assignment] = assign.assignments.as_slice() else {
            return Err(AnalyzerError::Parse(
                "a procedural continuous assignment assigns one variable".into(),
            ));
        };
        if assign.strength.is_some() || assign.delay.is_some() {
            return Err(AnalyzerError::Parse(
                "a procedural continuous assignment has no drive strength or delay".into(),
            ));
        }
        let (left, right) = (assignment.left, assignment.right);
        self.procedural_assign_targets(left)?;
        if !self.effects(&[left, right])?.is_empty() {
            return Err(unsupported(
                "procedural continuous assignment of an expression with side effects",
            ));
        }
        let stmts = self.assignment_value("=", false, (left, right))?;
        let (targets, rhs) = match stmts.as_slice() {
            [
                Stmt::Assign {
                    lhs: lhs @ LValue::Ident(_),
                    rhs,
                    ..
                },
            ] => (std::slice::from_ref(lhs), rhs),
            [Stmt::AssignConcat { parts, rhs, .. }] => (parts.as_slice(), rhs),
            _ => {
                return Err(unsupported(
                    "procedural continuous assignment to a variable that is not a numeric variable",
                ));
            }
        };
        // The driver waits on the expression, which no call may be part of
        // but one that only reads a string, an object or a container.
        if inlining::effectful(rhs) {
            return Err(unsupported(
                "procedural continuous assignment of an expression that calls a subroutine or a system function",
            ));
        }
        // A driver can outlive the call. Its operands must retain their
        // storage after the task returns (6.21).
        let mut local = false;
        procedural_assigns::reads(rhs, &mut |name| {
            local |= self.is_local(name) && !self.static_task_variable(name)
        });
        if local {
            return Err(unsupported(
                "procedural continuous assignment that reads a variable of a procedural block",
            ));
        }
        // Register the persistent drivers, then perform one initial write.
        // The RHS can read any of the targets, including the first one.
        let mut drivers = Vec::with_capacity(targets.len() + 1);
        if let [lhs] = targets {
            drivers.push(Stmt::ProceduralAssign {
                lhs: lhs.clone(),
                rhs: rhs.clone(),
            });
            drivers.extend(stmts);
            return Ok(drivers);
        }
        // Size the expression for the complete concatenation before taking
        // unsigned slices, so a signed source extends across target boundaries.
        let mut total = 0usize;
        let mut widths = Vec::with_capacity(targets.len());
        for target in targets {
            let width = statements::lvalue_expr_type(&self.tree.functions, target, &self.dims)
                .ok_or_else(|| unsupported("width of a procedural assignment target"))?
                .width;
            total = total
                .checked_add(width)
                .ok_or_else(|| unsupported("procedural assignment width"))?;
            widths.push(width);
        }
        let value = Expr::Resize {
            expr: Box::new(rhs.clone()),
            width: total,
            signed: dimensions::bound_bits_type(&self.tree, rhs, &self.dims)
                .is_some_and(|ty| ty.signed),
        };
        for (lhs, width) in targets.iter().zip(widths) {
            let msb = total - 1;
            total -= width;
            drivers.push(Stmt::ProceduralAssign {
                lhs: lhs.clone(),
                rhs: Expr::Select {
                    expr: Box::new(value.clone()),
                    msb: ConstExpr::Literal(msb.to_string()),
                    lsb: ConstExpr::Literal(total.to_string()),
                    signed: false,
                },
            });
        }
        drivers.push(Stmt::AssignConcat {
            parts: targets.to_vec(),
            rhs: value,
            nonblocking: false,
        });
        Ok(drivers)
    }

    fn procedural_assign_targets(
        &mut self,
        target: celox_sv_syntax::ExprId,
    ) -> Converted<Vec<LValue>> {
        let target = expression_binding::ungroup(target, self.syntax().declarations());
        if let Some(parts) = self.concat_lvalue(target)? {
            return parts
                .into_iter()
                .map(|(id, _)| self.procedural_assign_target(id))
                .collect();
        }
        Ok(vec![self.procedural_assign_target(target)?])
    }

    /// Formals and locals of a static task may have static storage (13.3.1).
    /// A nested automatic local has no entry in either static table.
    fn static_task_variable(&self, name: &str) -> bool {
        self.subroutine
            && self.task_timing
            && !self.automatic
            && !self.reference_formals.contains(name)
            && (self.state.statics.iter().any(|(local, _)| local == name)
                || self
                    .owner
                    .as_ref()
                    .and_then(|owner| self.state.subroutine_statics.get(owner))
                    .is_some_and(|locals| locals.values().any(|(local, _)| local == name)))
    }

    /// A procedural continuous assignment targets a whole variable (10.6.1).
    pub(super) fn procedural_assign_target(
        &mut self,
        target: celox_sv_syntax::ExprId,
    ) -> Converted<LValue> {
        // An `always` procedure with one runs as a process (see
        // `validation::always_kind`), whose body is a process body. A
        // detached fork can have an initial body inside a subroutine.
        if !(matches!(
            self.body,
            system_functions::Body::Initial | system_functions::Body::Process
        ) && !self.subroutine
            || self.subroutine && self.task_timing && !self.automatic)
        {
            return Err(unsupported(
                "procedural continuous assignment in a subroutine without static storage or a final procedure",
            ));
        }
        let native = self.syntax().declarations();
        let id = expression_binding::ungroup(target, native);
        if matches!(
            native.expression(id).kind,
            celox_sv_syntax::ExprKind::Select { .. }
        ) {
            return Err(AnalyzerError::Parse(
                "a procedural continuous assignment assigns a whole variable, not a bit-select or part-select".into(),
            ));
        }
        let (_, renamed) = self.native_lvalue(target, true)?;
        let LValue::Ident(name) = &renamed else {
            return Err(unsupported(
                "procedural continuous assignment to a member or an element of a variable",
            ));
        };
        if self.is_local(name) && !self.static_task_variable(name) {
            return Err(unsupported(
                "procedural continuous assignment to a variable of a procedural block",
            ));
        }
        Ok(renamed)
    }

    /// `force target = value;` (IEEE 1800-2023 10.6.2), kept as one
    /// statement for `procedural_forces::lower`.
    pub(super) fn procedural_force(
        &mut self,
        id: celox_sv_syntax::AssignId,
    ) -> Converted<Vec<Stmt>> {
        let assign = self.tree.declarations().assign_statement(id);
        // A force is one `variable_assignment` or `net_assignment`
        // without a strength or a delay (A.6.2).
        let [assignment] = assign.assignments.as_slice() else {
            return Err(AnalyzerError::Parse(
                "a force assigns one variable or net".into(),
            ));
        };
        if assign.strength.is_some() || assign.delay.is_some() {
            return Err(AnalyzerError::Parse(
                "a force has no drive strength or delay".into(),
            ));
        }
        let (left, right) = (assignment.left, assignment.right);
        let lhs = self.force_target(left)?;
        if !self.effects(&[left, right])?.is_empty() {
            return Err(unsupported("force of an expression with side effects"));
        }
        // The value converts to the target's type as in an assignment.
        let stmts = self.assignment_value("=", false, (left, right))?;
        let [
            Stmt::Assign {
                lhs: assigned,
                rhs,
                nonblocking: false,
            },
        ] = stmts.as_slice()
        else {
            return Err(unsupported(
                "force of a variable or net that is not of a numeric type",
            ));
        };
        if assigned.name() != lhs.name() {
            return Err(unsupported(
                "force of a variable or net that is not of a numeric type",
            ));
        }
        let rhs = rhs.clone();
        // The value follows the variables of the expression after the
        // statement has executed, which a variable of a block or of a
        // subroutine call does not outlive; an automatic one is illegal
        // here (6.21).
        // A static variable of a task, such as its argument, is read when
        // the force executes (see `procedural_forces`).
        let mut local = false;
        procedural_assigns::reads(&rhs, &mut |name| local |= self.is_local(name));
        if local && !(self.subroutine && self.task_timing && !self.automatic) {
            return Err(unsupported(
                "force of an expression that reads a variable of a procedural block or of an automatic task",
            ));
        }
        let site = super::source_span(self.tree.declarations().expression(left).tokens, &self.tree);
        Ok(vec![Stmt::Force { lhs, rhs, site }])
    }

    /// Bind the variable, net, or constant selection named by `force` or `release`.
    pub(super) fn force_target(&mut self, target: celox_sv_syntax::ExprId) -> Converted<LValue> {
        // An `always` procedure with one runs as a process (see
        // `validation::always_kind`), whose body is a process body.
        // A task may force too: the statements of its calls execute in the
        // processes that call it.
        if !(matches!(
            self.body,
            system_functions::Body::Initial | system_functions::Body::Process
        ) && !self.subroutine
            || self.subroutine && self.task_timing)
        {
            return Err(unsupported(
                "force or release in a function or a final procedure",
            ));
        }
        let native = self.tree.declarations();
        let id = expression_binding::ungroup(target, native);
        if let celox_sv_syntax::ExprKind::Concatenation(_) = &native.expression(id).kind {
            return Err(unsupported("force or release of a concatenation"));
        }
        let (_, renamed) = self.native_lvalue(target, false)?;
        // A constant bit-select or part-select of a vector net, and as an
        // extension a constant select or a member of a variable, and an
        // element of an unpacked array at constant indices or a constant
        // select of one, names a constant range of bits of the target
        // (10.6.2), whose elements are laid out one after the other.
        let renamed = match renamed {
            LValue::Ident(_) => renamed,
            LValue::Select {
                array_slice_width: Some(_),
                ..
            } => {
                return Err(unsupported(
                    "force or release of a slice of an unpacked array",
                ));
            }
            LValue::Select {
                name,
                msb,
                lsb,
                signed,
                array_slice_width: None,
                array_slice_reversed: false,
                window,
                is_2state,
            } => {
                let bound = |bound: &ConstExpr| {
                    eval_ast_const_expr(&self.tree.functions, bound, &self.dims.const_env)
                };
                let (Some(msb), Some(lsb)) = (bound(&msb), bound(&lsb)) else {
                    return Err(unsupported(
                        "force or release of a select whose bounds are not constant",
                    ));
                };
                LValue::Select {
                    name,
                    msb: ConstExpr::Literal(msb.to_string()),
                    lsb: ConstExpr::Literal(lsb.to_string()),
                    signed,
                    array_slice_width: None,
                    array_slice_reversed: false,
                    window,
                    is_2state,
                }
            }
            _ => {
                return Err(unsupported(
                    "force or release of a property or an element of an object",
                ));
            }
        };
        if self.is_local(renamed.name()) {
            return Err(unsupported(
                "force or release of a variable of a procedural block",
            ));
        }
        Ok(renamed)
    }

    /// Whether the assertions of this body check the assertion control
    /// state of the design (see [`assertion_control`]): those of a module of
    /// a design that calls an assertion control task. A constant function
    /// has no state to read.
    pub(super) fn controls_assertions(&self) -> bool {
        self.session.controls_assertions
            && self.tree.package.is_none()
            && !self.state.constant_evaluation
            && !self.dims.constant_function_bodies
    }

    /// Whether `name` is a variable a procedural block or a subroutine
    /// declares, by its module-unique name.
    pub(super) fn is_local(&self, name: &str) -> bool {
        self.state.locals.iter().any(|local| local.name == name)
            || self.state.statics.iter().any(|(local, _)| local == name)
    }

    pub(super) fn native_statement_leaf(
        &mut self,
        statement: &celox_sv_syntax::StatementKind,
    ) -> Result<Vec<Stmt>, AnalyzerError> {
        self.native_statement_leaf_kind(statement)
    }

    fn native_statement_leaf_kind(
        &mut self,
        statement: &celox_sv_syntax::StatementKind,
    ) -> Result<Vec<Stmt>, AnalyzerError> {
        use celox_sv_syntax::StatementKind;
        match statement {
            StatementKind::Assignment {
                left,
                operator,
                right,
                nonblocking,
                timing,
                timing_control,
                repeat_count,
            } => {
                if *nonblocking
                    && let Some(drive) =
                        self.synchronous_drive(*left, *right, *timing, *timing_control)?
                {
                    return Ok(drive);
                }
                if timing.is_some() {
                    return self.intra_assignment(
                        operator,
                        *nonblocking,
                        *left,
                        *right,
                        *timing_control,
                        *repeat_count,
                    );
                }
                if (operator == "<=") != *nonblocking {
                    return Err(AnalyzerError::Parse(
                        "native assignment operator mode disagrees".into(),
                    ));
                }
                let mut stmts = self.effects(&[*left, *right])?;
                // A pattern predicate in the value runs here, after the
                // statement's effects and before its conversion reads
                // the predicate's result (12.6.3).
                self.prepare_pattern_values(*left)?;
                self.prepare_pattern_values(*right)?;
                stmts.append(&mut self.pattern_prelude);
                if let Some(assignment) = self.stream_assignment(
                    if *nonblocking { "=" } else { operator },
                    *nonblocking,
                    *left,
                    *right,
                )? {
                    stmts.extend(assignment);
                    return Ok(stmts);
                }
                if let Some(assignment) =
                    self.aggregate_property_assignment(operator, *nonblocking, *left, *right)?
                {
                    stmts.extend(assignment);
                    return Ok(stmts);
                }
                stmts.extend(self.assignment_value(
                    if *nonblocking { "=" } else { operator },
                    *nonblocking,
                    (*left, *right),
                )?);
                Ok(stmts)
            }
            StatementKind::Expression(id) => {
                if let Some(stmts) = self.update_statement(*id)? {
                    return Ok(stmts);
                }
                if let celox_sv_syntax::ExprKind::ArrayMethodWith { predicate, .. } =
                    self.syntax().declarations().expression(*id).kind
                    && let Some(stmts) = self.ordering_statement(*id)?
                {
                    // The ordering receiver already captured its own effects.
                    // A key runs once per element, so an update in it cannot
                    // be hoisted outside the generated loop.
                    if !self.effects(&[predicate])?.is_empty() {
                        return Err(unsupported("update operator in an ordering key"));
                    }
                    return Ok(stmts);
                }
                let mut stmts = self.effects(&[*id])?;
                // A pattern predicate in an argument runs here, after
                // the statement's effects (12.6.3).
                self.prepare_pattern_values(*id)?;
                stmts.append(&mut self.pattern_prelude);
                stmts.extend(self.subroutine_call_statement(*id, true)?);
                Ok(stmts)
            }
            StatementKind::Assertion { .. } => Err(unsupported("concurrent assertion")),
            StatementKind::WaitFork => {
                self.allow_timing("wait fork statement")?;
                Ok(vec![Stmt::WaitFork])
            }
            StatementKind::EventTrigger {
                nonblocking,
                repeat_count,
                control,
                target,
            } => {
                clocking::reject_block_use(
                    *target,
                    self.syntax().declarations(),
                    &self.tree,
                    self.session,
                    &self.dims,
                )?;
                // Bind the target first so hierarchy discovery can resolve
                // a name in another instance before we check its type.
                let event = self.native_value(*target)?;
                if !events::is_handle(
                    &self.tree,
                    self.session,
                    *target,
                    self.syntax().declarations(),
                    &self.dims,
                ) {
                    return Err(unsupported(
                        "event trigger of a value that is not a named event",
                    ));
                }
                if let Some(control) = control {
                    return self.controlled_event_trigger(event, *control, *repeat_count);
                }
                let op = if *nonblocking {
                    celox_design::ProcessOp::TriggerNonblocking
                } else {
                    celox_design::ProcessOp::Trigger
                };
                Ok(vec![Stmt::Eval(events::call(op, vec![event]))])
            }
            StatementKind::ProceduralAssign(id) => self.procedural_assign(*id),
            StatementKind::ProceduralDeassign(target) => Ok(self
                .procedural_assign_targets(*target)?
                .into_iter()
                .map(|lhs| Stmt::Deassign { lhs })
                .collect()),
            StatementKind::ProceduralForce(id) => self.procedural_force(*id),
            StatementKind::ProceduralRelease(target) => {
                let lhs = self.force_target(*target)?;
                let site = super::source_span(
                    self.tree.declarations().expression(*target).tokens,
                    &self.tree,
                );
                Ok(vec![Stmt::Release { lhs, site }])
            }
            StatementKind::Disable(tokens) => {
                let target = disable_target::resolve(self.tree.declarations(), *tokens)?;
                let name = match target {
                    disable_target::Target::Name("fork") => return Ok(vec![Stmt::DisableFork]),
                    disable_target::Target::Name(name) => instances::normalize_identifier(name),
                    disable_target::Target::ModuleTask(name, id) => {
                        if let Some((_, _, targeted)) = self
                            .named_blocks
                            .iter_mut()
                            .find(|(_, block, _)| *block == id)
                        {
                            *targeted = true;
                            return Ok(vec![Stmt::DisableBlock(id)]);
                        }
                        return self.external_disable(
                            instances::normalize_identifier(name),
                            tokens.start,
                            true,
                        );
                    }
                };
                if let Some((_, id, targeted)) = self
                    .named_blocks
                    .iter_mut()
                    .rev()
                    .find(|(label, _, _)| *label == name)
                {
                    // Killing a sibling fork branch by this name
                    // while also inside a block of it is resolved
                    // for the enclosing block first.
                    *targeted = true;
                    Ok(vec![Stmt::DisableBlock(*id)])
                } else if let Some(position) = self
                    .fork_blocks
                    .iter()
                    .rposition(|(label, _, _, _)| *label == name)
                {
                    let queue_ty = self.fork_handle_queue_type()?;
                    let layout = queue_ty
                        .container()
                        .expect("a queue of process handles")
                        .layout
                        .clone();
                    let handles_var = if self.fork_blocks[position].1.is_empty() {
                        let queue = self.hidden(queue_ty).1;
                        self.fork_blocks[position].1 = queue.clone();
                        queue
                    } else {
                        self.fork_blocks[position].1.clone()
                    };
                    self.fork_blocks[position].3 = true;
                    let process_ty = classes::handle(&mut self.session.types, processes::CLASS);
                    let target_handle = self.hidden(process_ty).1;
                    Ok(vec![Stmt::Loop {
                        kind: LoopKind::While,
                        init: Vec::new(),
                        condition: Some(Expr::Binary {
                            left: Box::new(containers::call(
                                ContainerOp::Size,
                                layout.clone(),
                                vec![Expr::Ident(handles_var.clone())],
                            )),
                            op: BinaryOp::Gt,
                            right: Box::new(Expr::Literal("0".into())),
                        }),
                        step: Vec::new(),
                        body: vec![
                            Stmt::Local {
                                name: target_handle.clone(),
                                init: Some(containers::call(
                                    ContainerOp::PopBack,
                                    layout,
                                    vec![Expr::Ident(handles_var)],
                                )),
                            },
                            Stmt::If {
                                condition: Expr::Binary {
                                    left: Box::new(Expr::Ident(target_handle.clone())),
                                    op: BinaryOp::Ne,
                                    right: Box::new(Expr::Literal("32'b0".into())),
                                },
                                then_body: vec![
                                    Stmt::Eval(events::call(
                                        celox_design::ProcessOp::Kill,
                                        vec![Expr::Ident(target_handle.clone())],
                                    )),
                                    Stmt::Assign {
                                        lhs: LValue::Ident(target_handle),
                                        rhs: Expr::Literal("32'b0".into()),
                                        nonblocking: false,
                                    },
                                ],
                                else_body: Vec::new(),
                            },
                        ],
                    }])
                } else {
                    // A block outside the statement, which the
                    // scope checks it has (see `external_disables`).
                    self.external_disable(name, tokens.start, false)
                }
            }
            StatementKind::Parallel { .. } => Err(unsupported("fork-join block")),
            _ => Err(unsupported("procedural statement")),
        }
    }

    /// Timing controls suspend the process that executes them: an
    /// `initial` or `always` process. An `always_comb` or `always_ff` body
    /// and a function may not suspend. A task suspends its caller.
    pub(super) fn allow_timing(&self, construct: &'static str) -> Result<(), AnalyzerError> {
        // A delayed nonblocking assignment's delay does not suspend its
        // process (IEEE 1800-2023 9.4.5, 10.4.2).
        if self.delayed_nonblocking && construct == "delay control" {
            return Ok(());
        }
        match self.body {
            system_functions::Body::Initial | system_functions::Body::Process => Ok(()),
            system_functions::Body::Final => Err(AnalyzerError::TimingControlOutsideProcess {
                construct,
                context: "a final procedure",
            }),
            system_functions::Body::Always => Err(AnalyzerError::TimingControlOutsideProcess {
                construct,
                context: "an always_comb or always_ff body",
            }),
            system_functions::Body::Subroutine if self.task_timing => Ok(()),
            // IEEE 1800-2023 13.4: a function shall not contain a timing
            // control.
            system_functions::Body::Subroutine => Err(AnalyzerError::TimingControlOutsideProcess {
                construct,
                context: "a function",
            }),
        }
    }
}
