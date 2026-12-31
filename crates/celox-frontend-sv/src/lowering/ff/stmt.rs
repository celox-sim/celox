//! Statements: sequencing, branches, named blocks and `disable`.

use super::*;

/// The constructs the statement being lowered is nested in, innermost
/// last. The branches of a fork are lowered outside those of the parent:
/// the `Fork` arm of [`Ff::exec`] and [`Ff::fork_in_unit`] each set aside
/// the ones they do and put them back after the branches.
#[derive(Default)]
pub(super) struct Scope {
    pub(super) loops: Vec<LoopBlocks>,
    /// Named blocks a `disable` can leave: their ids and exit blocks.
    pub(super) blocks: Vec<BlockEntry>,
    pub(super) functions: Vec<FunctionBlocks>,
    /// Loop variables of unrolled loops and their literal values.
    pub(super) overlay: HashMap<String, (String, i128)>,
}

impl Ff<'_, '_> {
    pub(super) fn open_cell(&mut self, id: SourceVarId) -> Result<(), sv::AnalyzerError> {
        let slot = match self
            .activation
            .frame_locals
            .iter()
            .position(|&local| local == id)
        {
            Some(slot) => slot,
            None => {
                self.activation.frame_locals.push(id);
                self.activation.frame_locals.len() - 1
            }
        };
        self.with_kernel(|kernel| kernel.local(slot))
            .map_err(kernel_error)?;
        Ok(())
    }

    /// Leave every named block an earlier `disable` ended while this
    /// activation was suspended: at a statement boundary, an activation
    /// whose snapshot no longer matches the block's generation jumps to
    /// the block's exit instead of executing the statement.
    pub(super) fn check_disabled_blocks(&mut self) -> Result<(), sv::AnalyzerError> {
        let epochs: Vec<(BlockId, String, String)> = self
            .scope
            .blocks
            .iter()
            .filter_map(|entry| {
                entry
                    .epoch
                    .as_ref()
                    .map(|(epoch, snapshot)| (entry.exit, epoch.clone(), snapshot.clone()))
            })
            .collect();
        for (exit, epoch, snapshot) in epochs {
            let changed = sv::ir::Expr::Binary {
                left: Box::new(sv::ir::Expr::Ident(snapshot)),
                op: sv::ir::BinaryOp::Ne,
                right: Box::new(sv::ir::Expr::Ident(epoch)),
            };
            let (truth, _) = self.eval_truth(&changed)?;
            let next = self.b.new_block();
            self.b.seal_block(SIRTerminator::Branch {
                cond: truth,
                true_block: (exit, Vec::new()),
                false_block: (next, Vec::new()),
            });
            self.b.switch_to_block(next);
        }
        Ok(())
    }

    /// Lower a statement list; `false` when control cannot fall off its end.
    pub(super) fn exec_block(&mut self, stmts: &[sv::ir::Stmt]) -> Result<bool, sv::AnalyzerError> {
        for stmt in stmts {
            if self.scope.blocks.iter().any(|entry| entry.epoch.is_some()) {
                self.check_disabled_blocks()?;
            }
            if !self.exec(stmt)? {
                return Ok(false);
            }
        }
        Ok(true)
    }

    pub(super) fn jump(&mut self, target: BlockId) {
        self.b.seal_block(SIRTerminator::Jump(target, Vec::new()));
    }

    pub(super) fn exec(&mut self, stmt: &sv::ir::Stmt) -> Result<bool, sv::AnalyzerError> {
        let enclosing = self.sites.locations.statement();
        self.sites.locations.select(stmt);
        let result = self.exec_statement(stmt);
        self.sites.locations.restore(enclosing);
        result
    }

    fn exec_statement(&mut self, stmt: &sv::ir::Stmt) -> Result<bool, sv::AnalyzerError> {
        if matches!(
            stmt,
            sv::ir::Stmt::Delay { .. }
                | sv::ir::Stmt::WaitEvent(_)
                | sv::ir::Stmt::WaitImplicit { .. }
                | sv::ir::Stmt::Wait(_)
        ) && (self.kernel.is_none()
            && !(matches!(
                stmt,
                sv::ir::Stmt::Delay { .. } | sv::ir::Stmt::WaitEvent(_) | sv::ir::Stmt::Wait(_)
            ) && self.can_request())
            || self
                .call_stack
                .active_calls
                .iter()
                .skip(self.call_stack.timing_call_boundary)
                .any(|name| {
                    self.m
                        .subroutine(name)
                        .is_some_and(|subroutine| !subroutine.is_task)
                }))
        {
            return Err(unsupported("timed task call outside a suspendable process"));
        }
        match stmt {
            sv::ir::Stmt::ProceduralAssign { .. }
            | sv::ir::Stmt::Deassign { .. }
            | sv::ir::Stmt::Force { .. }
            | sv::ir::Stmt::Release { .. } => {
                unreachable!("the analyzer lowers procedural continuous assignments and forces")
            }
            // The store follows the force controls, which the force set
            // before it, and the release cleared (see
            // `procedural_forces`).
            sv::ir::Stmt::ForceStore { lhs, rhs } => {
                self.assign(lhs, rhs)?;
                self.observe_assignment(std::slice::from_ref(lhs))?;
                Ok(true)
            }
            sv::ir::Stmt::DeferActive => {
                self.with_kernel(ProcessKernelBuilder::defer_active)
                    .map_err(kernel_error)?;
                Ok(true)
            }
            sv::ir::Stmt::DelayedNonblocking {
                control,
                assignment,
                drive,
            } => {
                let sv::ir::Stmt::Delay {
                    amount,
                    ticks_per_unit,
                    ticks_per_precision,
                    precision_steps_per_tick,
                } = control.as_ref()
                else {
                    return Err(unsupported("nonblocking intra-assignment event control"));
                };
                let constant = if self.m.expr_float_precision(amount).is_some() {
                    None
                } else {
                    self.eval_const_with_width(amount, Some(PROCESS_DELAY_WIDTH))?
                        .and_then(|(value, _)| u64::try_from(value).ok())
                };
                let delay = if let Some(value) = constant {
                    let ticks = value
                        .checked_mul(*ticks_per_unit)
                        .ok_or_else(|| unsupported("overflowing nonblocking assignment delay"))?;
                    (ticks, None)
                } else {
                    let amount = self.hoist(amount)?;
                    let (ticks, _) = self.delay_ticks(
                        &amount,
                        *ticks_per_unit,
                        *ticks_per_precision,
                        *precision_steps_per_tick,
                    )?;
                    let (slot, _) = self.m.temp("nba_delay", PROCESS_DELAY_WIDTH, false, false);
                    self.store(slot, SIROffset::Static(0), PROCESS_DELAY_WIDTH, ticks);
                    (0, Some(slot))
                };
                self.nonblocking(assignment, delay, drive.is_some())?;
                Ok(true)
            }
            // A unit stages the update at a function NBA site.
            sv::ir::Stmt::Assign {
                nonblocking: true, ..
            }
            | sv::ir::Stmt::AssignConcat {
                nonblocking: true, ..
            } if self.kernel.is_some() || self.frame.is_some() => {
                self.nonblocking(stmt, (0, None), false)?;
                Ok(true)
            }
            sv::ir::Stmt::Assign { lhs, rhs, .. } => {
                self.assign(lhs, rhs)?;
                self.observe_assignment(std::slice::from_ref(lhs))?;
                Ok(true)
            }
            sv::ir::Stmt::AssignConcat { parts, rhs, .. } => {
                self.assign_concat(parts, rhs)?;
                self.observe_assignment(parts)?;
                Ok(true)
            }
            sv::ir::Stmt::Delay {
                amount,
                ticks_per_unit,
                ticks_per_precision,
                precision_steps_per_tick,
            } => {
                self.delay(
                    amount,
                    *ticks_per_unit,
                    *ticks_per_precision,
                    *precision_steps_per_tick,
                )?;
                if let Some(kernel) = self.kernel.as_ref() {
                    self.sites.locations.timer(stmt, kernel.resume_count() - 1);
                } else if let Some(point) = self.unit_resume() {
                    self.sites.locations.timer(stmt, point);
                }
                Ok(true)
            }
            sv::ir::Stmt::WaitEvent(_)
            | sv::ir::Stmt::WaitImplicit { .. }
            | sv::ir::Stmt::Wait(_) => {
                self.sites.event_entry = None;
                match stmt {
                    sv::ir::Stmt::WaitEvent(items) => self.wait_event(items)?,
                    sv::ir::Stmt::Wait(condition) => self.wait_level(condition)?,
                    sv::ir::Stmt::WaitImplicit { reads, always_comb } => {
                        self.wait_implicit(reads, *always_comb)?
                    }
                    _ => unreachable!(),
                }
                if let Some((pc, site, level)) = self.sites.event_entry.take() {
                    self.sites.locations.event(stmt, pc, site, level);
                }
                Ok(true)
            }
            sv::ir::Stmt::AssertionRegion { reactive } => {
                self.with_kernel(|kernel| kernel.assertion_region(*reactive))
                    .map_err(kernel_error)?;
                Ok(true)
            }
            sv::ir::Stmt::Postponed(body) => {
                if self.kernel.is_none() || !self.call_stack.active_calls.is_empty() {
                    return Err(unsupported(
                        "postponed covergroup sampling requires a scheduled process",
                    ));
                }
                let (continuation, resume) = self
                    .with_kernel(ProcessKernelBuilder::begin_event_probe)
                    .map_err(kernel_error)?;
                self.exec_block(body)?;
                self.with_kernel(|kernel| kernel.end_event_probe(continuation));
                self.file_io_request(
                    16,
                    Vec::new(),
                    Vec::new(),
                    vec![resume.to_string(), "coalesce".to_string()],
                )?;
                Ok(true)
            }
            sv::ir::Stmt::WaitFork | sv::ir::Stmt::DisableFork
                if self.kernel.is_none() && self.can_suspend_unit() =>
            {
                // A unit acts on the children of the process it runs in.
                let status = if matches!(stmt, sv::ir::Stmt::WaitFork) {
                    celox_design::ProcessStatus::WaitFork
                } else {
                    celox_design::ProcessStatus::DisableFork
                };
                let request = self.b.alloc_bit(PROCESS_DELAY_WIDTH, false);
                self.b
                    .emit(SIRInstruction::Imm(request, SIRValue::new(0u64)));
                self.suspend_unit_with(status, request)?;
                if matches!(stmt, sv::ir::Stmt::WaitFork)
                    && let Some(point) = self.unit_resume()
                {
                    self.sites.locations.join(stmt, point);
                }
                Ok(true)
            }
            sv::ir::Stmt::WaitFork | sv::ir::Stmt::DisableFork => {
                if self.kernel.is_none() {
                    return if matches!(stmt, sv::ir::Stmt::DisableFork) {
                        Ok(true)
                    } else {
                        Err(unsupported("fork control outside a timed process"))
                    };
                }
                if matches!(stmt, sv::ir::Stmt::WaitFork) {
                    self.with_kernel(ProcessKernelBuilder::wait_fork)
                        .map_err(kernel_error)?;
                    self.sites
                        .locations
                        .join(stmt, self.kernel.as_ref().unwrap().resume_count() - 1);
                } else {
                    self.with_kernel(ProcessKernelBuilder::disable_fork)
                        .map_err(kernel_error)?;
                }
                Ok(true)
            }
            sv::ir::Stmt::Fork {
                join,
                unseeded,
                branches,
            } if self.kernel.is_none() && self.can_suspend_unit() => {
                self.fork_in_unit(stmt, *join, *unseeded, branches)?;
                Ok(true)
            }
            sv::ir::Stmt::Fork {
                join,
                unseeded,
                branches,
            } => {
                if self.kernel.is_none() {
                    return Err(unsupported("fork outside a timed process"));
                }
                self.activation.forked = true;
                let (entries, continuation) = self
                    .with_kernel(|kernel| {
                        if *unseeded && *join != celox_design::ForkJoin::Arm {
                            kernel.fork_unseeded(branches.len())
                        } else {
                            kernel.fork(branches.len(), *join)
                        }
                    })
                    .map_err(kernel_error)?;
                self.sites
                    .locations
                    .join(stmt, self.kernel.as_ref().unwrap().resume_count() - 1);
                self.b.seal_block(SIRTerminator::Return);
                let loops = std::mem::take(&mut self.scope.loops);
                let blocks = std::mem::take(&mut self.scope.blocks);
                let functions = std::mem::take(&mut self.scope.functions);
                let overlay = std::mem::take(&mut self.scope.overlay);
                let timing_boundary = self.call_stack.timing_call_boundary;
                self.call_stack.timing_call_boundary = self.call_stack.active_calls.len();
                for (entry, branch) in entries.into_iter().zip(branches) {
                    self.b.switch_to_block(entry);
                    if self.exec_block(branch)? {
                        self.with_kernel(ProcessKernelBuilder::complete);
                    }
                }
                self.call_stack.timing_call_boundary = timing_boundary;
                self.scope.loops = loops;
                self.scope.blocks = blocks;
                self.scope.functions = functions;
                self.scope.overlay = overlay;
                self.b.switch_to_block(continuation);
                Ok(true)
            }
            sv::ir::Stmt::Local { name, init } => {
                let id = self
                    .m
                    .id(name)
                    .ok_or_else(|| unsupported(format!("local `{name}`")))?;
                self.postponed_locals.insert(id);
                if self.activation.forked && self.kernel.is_some() {
                    self.open_cell(id)?;
                }
                match init {
                    Some(init) => self.assign(&sv::ir::LValue::Ident(name.clone()), init)?,
                    None => self.init_default(id),
                }
                // Each execution of the declaration makes a new variable,
                // in a new box when a fork shares it.
                if let Some(shared) = self
                    .call_stack
                    .shared_boxes
                    .iter()
                    .rev()
                    .find(|shared| shared.var == *name)
                    .cloned()
                {
                    self.open_box(&shared)?;
                }
                Ok(true)
            }
            sv::ir::Stmt::If {
                condition,
                then_body,
                else_body,
            } => {
                let (truth, constant) = self.eval_truth(condition)?;
                match constant {
                    Some(true) => return self.exec_block(then_body),
                    Some(false) => return self.exec_block(else_body),
                    None => {}
                }
                let then_block = self.b.new_block();
                let else_block = self.b.new_block();
                let join = self.b.new_block();
                self.b.seal_block(SIRTerminator::Branch {
                    cond: truth,
                    true_block: (then_block, Vec::new()),
                    false_block: (else_block, Vec::new()),
                });
                self.b.switch_to_block(then_block);
                let then_falls = self.exec_block(then_body)?;
                if then_falls {
                    self.jump(join);
                }
                self.b.switch_to_block(else_block);
                let else_falls = self.exec_block(else_body)?;
                if else_falls {
                    self.jump(join);
                }
                self.b.switch_to_block(join);
                if !then_falls && !else_falls {
                    // The join block is unreachable; give it a terminator.
                    self.b.seal_block(SIRTerminator::Return);
                    return Ok(false);
                }
                Ok(true)
            }
            sv::ir::Stmt::Case {
                kind,
                selector,
                items,
                default,
            } => self.exec_case(*kind, selector, items, default.as_deref()),
            sv::ir::Stmt::Loop {
                kind,
                init,
                condition,
                step,
                body,
            } => self.exec_loop(kind, init, condition.as_ref(), step, body),
            sv::ir::Stmt::Break | sv::ir::Stmt::Continue => {
                let blocks = self
                    .scope
                    .loops
                    .last()
                    .ok_or_else(|| unsupported("break or continue outside a loop"))?;
                if self
                    .scope
                    .functions
                    .last()
                    .is_some_and(|function| function.loop_depth == self.scope.loops.len())
                {
                    return Err(unsupported("break or continue outside a loop"));
                }
                let target = if matches!(stmt, sv::ir::Stmt::Break) {
                    blocks.break_block
                } else {
                    blocks.continue_block
                };
                self.jump(target);
                Ok(false)
            }
            sv::ir::Stmt::Block { id, body } => {
                let exit = self.b.new_block();
                let disabled = procedural::disable_epoch(*id, body, true);
                let epoch = if let Some(binding) = disabled
                    && (self.kernel.is_some() || self.can_suspend_unit())
                {
                    let epoch = binding.counter.unwrap_or_else(|| self.m.disable_epoch(*id));
                    let (slot, snapshot) = self.m.temp("disable_snapshot", 64, false, false);
                    // All invocations share the generation. Only the snapshot
                    // belongs to this frame and moves with a suspended call.
                    let counter = self.m.id(&epoch).expect("an allocated epoch");
                    self.stage(counter);
                    self.sites.locations.disable(*id, counter, slot);
                    self.assign(
                        &sv::ir::LValue::Ident(snapshot.clone()),
                        &sv::ir::Expr::Ident(epoch.clone()),
                    )?;
                    Some((epoch, snapshot))
                } else {
                    None
                };
                self.scope.blocks.push(BlockEntry {
                    id: *id,
                    exit,
                    epoch,
                });
                let falls_through = self.exec_block(body);
                self.scope.blocks.pop();
                if falls_through? {
                    self.jump(exit);
                }
                self.b.switch_to_block(exit);
                Ok(true)
            }
            sv::ir::Stmt::DisableBlock(id) => {
                // The block must be executing in this process, in this
                // subroutine inlining: a target outside them (an outer
                // block of a fork parent, say) is not lowered.
                let depth = self
                    .scope
                    .functions
                    .last()
                    .map_or(0, |function| function.block_depth);
                let entry = self.scope.blocks[depth..]
                    .iter()
                    .rev()
                    .find(|entry| entry.id == *id)
                    .ok_or_else(|| {
                        unsupported("disable of a block that is not executing in this process")
                    })?;
                let (exit, epoch) = (entry.exit, entry.epoch.clone());
                // End every other active activation too: they find the
                // generation advanced at their next statement.
                if let Some((epoch, _)) = epoch {
                    let advanced = sv::ir::Expr::Binary {
                        left: Box::new(sv::ir::Expr::Ident(epoch.clone())),
                        op: sv::ir::BinaryOp::Add,
                        right: Box::new(sv::ir::Expr::Literal("1".into())),
                    };
                    self.assign(&sv::ir::LValue::Ident(epoch), &advanced)?;
                }
                self.jump(exit);
                Ok(false)
            }
            sv::ir::Stmt::Return(value) => {
                let function = self
                    .scope
                    .functions
                    .last()
                    .ok_or_else(|| unsupported("return outside a subroutine"))?;
                let (return_block, return_var) =
                    (function.return_block, function.return_var.clone());
                if let (Some(value), Some(return_var)) = (value, return_var) {
                    self.assign(&sv::ir::LValue::Ident(return_var), value)?;
                }
                self.jump(return_block);
                Ok(false)
            }
            sv::ir::Stmt::Call {
                name,
                args,
                arg_order,
            } => {
                if let Some(import) = self.m.dpi_imports.get(name).cloned() {
                    self.dpi_call(&import, args, arg_order)?;
                    return Ok(true);
                }
                if !self.m.subroutines.contains_key(name) {
                    return Err(unsupported(format!("call of `{name}`")));
                }
                self.call(name, args, arg_order)?;
                Ok(true)
            }
            sv::ir::Stmt::Eval(expr) => {
                if place_store_target(expr).is_some() {
                    self.store_place(expr)?;
                } else {
                    self.eval(expr, None)?;
                }
                if let sv::ir::Expr::Call {
                    callee: sv::ir::Callee::Object(op),
                    args,
                    ..
                } = expr
                    && let Some(counter) = property_store_counter(op, args)
                    && self.m.armed_inputs.contains(&counter)
                {
                    self.observe_assignment(&[sv::ir::LValue::Ident(counter)])?;
                }
                Ok(true)
            }
            sv::ir::Stmt::SystemTask {
                task,
                args,
                site,
                assertion,
                home,
            } => {
                // System-task output writes (including readmem) have their own
                // lowering. Until they expose safe per-update boundaries, a
                // watched automatic destination is rejected like expression
                // copy-out rather than losing intermediate changes.
                self.observation.implicit_write_depth += 1;
                // Every site the task makes names its home.
                let inner = home.clone().or_else(|| self.m.site_home.clone());
                let outer = std::mem::replace(&mut self.m.site_home, inner);
                let result = self.system_task(*task, args, site.as_ref(), assertion.as_ref());
                self.m.site_home = outer;
                self.observation.implicit_write_depth -= 1;
                result
            }
        }
    }

    pub(super) fn exec_case(
        &mut self,
        kind: sv::ir::CaseKind,
        selector: &sv::ir::Expr,
        items: &[sv::ir::CaseItem],
        default: Option<&[sv::ir::Stmt]>,
    ) -> Result<bool, sv::AnalyzerError> {
        if let Some(body) = procedural::literal_case(kind, selector, items, default) {
            return self.exec_block(body);
        }
        // A label can call a function that assigns to the selector. Keep
        // the original string handle for every comparison in this case.
        let capture_string = kind == sv::ir::CaseKind::Inside
            && self.m.expr_is_string(selector)
            && items
                .iter()
                .flat_map(|item| &item.labels)
                .any(|label| match label {
                    sv::ir::CaseLabel::Value(value) => self.m.calls(value),
                    sv::ir::CaseLabel::Range { low, high } => {
                        self.m.calls(low) || self.m.calls(high)
                    }
                });
        let selector = if capture_string {
            self.heap_operand(
                selector,
                Some((32, false)),
                Some(celox_design::ValueKind::StrRef),
            )?
        } else if self.m.calls(selector) {
            self.hoist(selector)?
        } else {
            selector.clone()
        };
        // The wildcard bits of `casez` and `casex` (12.5.1) have no meaning
        // for a real value.
        if matches!(kind, sv::ir::CaseKind::Z | sv::ir::CaseKind::X)
            && (self.m.expr_float_precision(&selector).is_some()
                || items.iter().flat_map(|item| &item.labels).any(|label| {
                    matches!(label, sv::ir::CaseLabel::Value(value)
                        if self.m.expr_float_precision(value).is_some())
                }))
        {
            return Err(unsupported("casez or casex on a real value"));
        }
        if let Some(falls) = self.try_exec_case_decision_tree(kind, &selector, items, default)? {
            return Ok(falls);
        }
        let exhaustive = default.is_none()
            && kind == sv::ir::CaseKind::Exact
            && self.m.four_state
            && self.m.expr_float_precision(&selector).is_none()
            && !self.m.expr_is_string(&selector)
            && self
                .m
                .comparison_width(&selector, &selector)
                .is_some_and(|width| procedural::covers_four_state_domain(items, width));
        let casez_shape = if kind == sv::ir::CaseKind::Z {
            let mut all_signed = self.m.expr_signed(&selector);
            let mut width = self.m.comparison_width(&selector, &selector);
            for item in items {
                for label in &item.labels {
                    let sv::ir::CaseLabel::Value(value) = label else {
                        return Err(unsupported("range label outside case inside"));
                    };
                    all_signed &= self.m.expr_signed(value);
                    if let Some(w) = self.m.comparison_width(&selector, value) {
                        width = Some(width.map_or(w, |prev| prev.max(w)));
                    }
                }
            }
            Some((width, all_signed))
        } else {
            None
        };
        let join = self.b.new_block();
        let mut any_falls = false;
        for (index, item) in items.iter().enumerate() {
            let (truth, constant) = if let Some((case_width, all_signed)) = casez_shape {
                self.eval_casez_item(&selector, &item.labels, case_width, all_signed)?
            } else {
                let mut terms = Vec::new();
                for label in &item.labels {
                    terms.push(match (kind, label) {
                        (sv::ir::CaseKind::Inside, label) => sv::ir::Expr::Inside {
                            expr: Box::new(selector.clone()),
                            items: vec![match label {
                                sv::ir::CaseLabel::Value(value) => {
                                    sv::ir::InsideItem::Value(value.clone())
                                }
                                sv::ir::CaseLabel::Range { low, high } => {
                                    sv::ir::InsideItem::Range {
                                        low: low.clone(),
                                        high: high.clone(),
                                    }
                                }
                            }],
                        },
                        (sv::ir::CaseKind::X, sv::ir::CaseLabel::Value(value)) => {
                            sv::ir::Expr::Binary {
                                left: Box::new(sv::ir::Expr::Binary {
                                    left: Box::new(selector.clone()),
                                    op: sv::ir::BinaryOp::EqWildcard,
                                    right: Box::new(value.clone()),
                                }),
                                op: sv::ir::BinaryOp::NeCase,
                                right: Box::new(sv::ir::Expr::Literal("1'b0".to_string())),
                            }
                        }
                        (_, sv::ir::CaseLabel::Value(value)) => sv::ir::Expr::Binary {
                            left: Box::new(selector.clone()),
                            op: if kind == sv::ir::CaseKind::Exact {
                                sv::ir::BinaryOp::EqCase
                            } else {
                                sv::ir::BinaryOp::EqWildcard
                            },
                            right: Box::new(value.clone()),
                        },
                        (_, sv::ir::CaseLabel::Range { .. }) => {
                            return Err(unsupported("range label outside case inside"));
                        }
                    });
                }
                let condition = any_match(terms.into_iter());
                self.eval_truth(&condition)?
            };
            // The direct selector is captured before its labels are
            // evaluated. Keep their continuation entries even if the
            // scheduled expression folds. The branch itself still folds
            // during ordinary optimization.
            // A final exhaustive arm is unconditional even with staged
            // locations. There is no default or later arm to skip.
            let guaranteed = exhaustive && index + 1 == items.len();
            match constant
                .filter(|_| !self.sites.locations.enabled())
                .or(guaranteed.then_some(true))
            {
                Some(false) => continue,
                Some(true) => {
                    let falls = self.exec_block(&item.body)?;
                    if falls {
                        self.jump(join);
                    } else {
                        // Control left through a jump; continue in a dead block.
                    }
                    self.b.switch_to_block(join);
                    if !falls && !any_falls {
                        self.b.seal_block(SIRTerminator::Return);
                        return Ok(false);
                    }
                    return Ok(true);
                }
                None => {}
            }
            let item_block = self.b.new_block();
            let next = self.b.new_block();
            self.b.seal_block(SIRTerminator::Branch {
                cond: truth,
                true_block: (item_block, Vec::new()),
                false_block: (next, Vec::new()),
            });
            self.b.switch_to_block(item_block);
            if self.exec_block(&item.body)? {
                any_falls = true;
                self.jump(join);
            }
            self.b.switch_to_block(next);
        }
        let default_falls = match default {
            Some(default) => self.exec_block(default)?,
            None => true,
        };
        if default_falls {
            any_falls = true;
            self.jump(join);
        }
        self.b.switch_to_block(join);
        if !any_falls {
            self.b.seal_block(SIRTerminator::Return);
            return Ok(false);
        }
        Ok(true)
    }

    /// Lower an operand for `casez` while preserving literal `x`/`z` bits even
    /// in two-state simulations (IEEE 1800-2023 12.5.1).
    fn expr_slt_preserve_literals(
        &mut self,
        expr: &sv::ir::Expr,
        context: Option<(usize, bool)>,
        arena: &mut SLTNodeArena<SourceVarId>,
    ) -> Result<NodeId, sv::AnalyzerError> {
        let expr = expr_for_state_mode(expr, true);
        let expr = if self.m.calls(&expr) {
            std::borrow::Cow::Owned(self.hoist(&expr)?)
        } else {
            expr
        };
        let expr = if self.scope.overlay.is_empty() {
            expr
        } else {
            std::borrow::Cow::Owned(self.propagate(&expr))
        };
        let expr = match out_of_range_constant_selects(
            &expr,
            self.m.variables,
            self.m.name_to_id,
            self.m.constants,
            self.m.parameter_types,
            self.m.four_state,
            false,
        ) {
            Some(rewritten) => std::borrow::Cow::Owned(rewritten),
            None => expr,
        };
        let expr = if !self.m.forces_reads() {
            expr
        } else {
            std::borrow::Cow::Owned(force_reads(&expr, self.m))
        };
        if let (sv::ir::Expr::Literal(literal), Some((width, _))) = (expr.as_ref(), context)
            && let Some(fill) = unbased_fill_literal(literal)
        {
            return lower_unbased_fill_literal_slt(arena, fill, width)
                .ok_or_else(|| unsupported(format!("expression `{literal}`")));
        }
        let (node, _) = lower_expr_with_context(
            &expr,
            self.m.variables,
            self.m.name_to_id,
            self.m.constants,
            self.m.parameter_types,
            arena,
            context.map(|(width, _)| width),
            context.map(|(_, signed)| signed),
        )
        .ok_or_else(|| unsupported("always_ff expression"))?;
        Ok(node)
    }

    fn eval_casez_label(
        &mut self,
        selector: &sv::ir::Expr,
        label: &sv::ir::Expr,
        case_width: Option<usize>,
        all_signed: bool,
    ) -> Result<(RegisterId, Option<bool>), sv::AnalyzerError> {
        let mut arena = SLTNodeArena::new();
        let mut consts = ConstCache::default();
        let context = case_width.map(|width| (width, all_signed));
        let sel_node = self.expr_slt_preserve_literals(selector, context, &mut arena)?;
        let lbl_node = self.expr_slt_preserve_literals(label, context, &mut arena)?;
        let width = case_width.unwrap_or_else(|| {
            celox_slt::get_width(sel_node, &arena).max(celox_slt::get_width(lbl_node, &arena))
        });
        let sel_node =
            coerce_node_width(&mut arena, sel_node, Some(width), all_signed).map_err(slt_error)?;
        let lbl_node =
            coerce_node_width(&mut arena, lbl_node, Some(width), all_signed).map_err(slt_error)?;
        let matched = casez_match_slt(
            &mut arena,
            &mut consts,
            sel_node,
            lbl_node,
            self.m.four_state,
        )
        .map_err(slt_error)?;
        let truth = slt_truth(&mut arena, matched)?;
        let constant = slt_bool(&arena, &mut consts, truth);
        Ok((self.lower_slt(&arena, truth)?, constant))
    }

    fn eval_casez_item(
        &mut self,
        selector: &sv::ir::Expr,
        labels: &[sv::ir::CaseLabel<sv::ir::Expr>],
        case_width: Option<usize>,
        all_signed: bool,
    ) -> Result<(RegisterId, Option<bool>), sv::AnalyzerError> {
        if labels.is_empty() {
            let zero = self.b.alloc_bit(1, false);
            self.b.emit(SIRInstruction::Imm(zero, SIRValue::new(0u8)));
            return Ok((zero, Some(false)));
        }
        let any_later_calls = labels
            .iter()
            .skip(1)
            .any(|label| matches!(label, sv::ir::CaseLabel::Value(value) if self.m.calls(value)));
        if !any_later_calls {
            let mut arena = SLTNodeArena::new();
            let mut consts = ConstCache::default();
            let context = case_width.map(|width| (width, all_signed));
            let sel_node = self.expr_slt_preserve_literals(selector, context, &mut arena)?;
            let mut combined: Option<NodeId> = None;
            for label in labels {
                let sv::ir::CaseLabel::Value(value) = label else {
                    return Err(unsupported("range label outside case inside"));
                };
                let lbl_node = self.expr_slt_preserve_literals(value, context, &mut arena)?;
                let width = case_width.unwrap_or_else(|| {
                    celox_slt::get_width(sel_node, &arena)
                        .max(celox_slt::get_width(lbl_node, &arena))
                });
                let sel_w = coerce_node_width(&mut arena, sel_node, Some(width), all_signed)
                    .map_err(slt_error)?;
                let lbl_w = coerce_node_width(&mut arena, lbl_node, Some(width), all_signed)
                    .map_err(slt_error)?;
                let matched =
                    casez_match_slt(&mut arena, &mut consts, sel_w, lbl_w, self.m.four_state)
                        .map_err(slt_error)?;
                combined = Some(match combined {
                    None => matched,
                    Some(prev) => slt_or(&mut arena, &mut consts, prev, matched)?,
                });
            }
            let truth = slt_truth(&mut arena, combined.expect("nonempty labels"))?;
            let constant = slt_bool(&arena, &mut consts, truth);
            return Ok((self.lower_slt(&arena, truth)?, constant));
        }
        // Multiple labels where a later label has calls: short-circuit left to
        // right so later labels are skipped if an earlier one matches (12.5).
        let (matched_slot, matched_name) = self.m.temp("casez_match", 1, false, false);
        let init = self.b.alloc_bit(1, false);
        self.b.emit(SIRInstruction::Imm(init, SIRValue::new(0u8)));
        self.store(matched_slot, SIROffset::Static(0), 1, init);
        let done = self.b.new_block();
        for (idx, label) in labels.iter().enumerate() {
            let sv::ir::CaseLabel::Value(value) = label else {
                return Err(unsupported("range label outside case inside"));
            };
            let (hit, _) = self.eval_casez_label(selector, value, case_width, all_signed)?;
            self.store(matched_slot, SIROffset::Static(0), 1, hit);
            if idx + 1 < labels.len() {
                let next = self.b.new_block();
                self.b.seal_block(SIRTerminator::Branch {
                    cond: hit,
                    true_block: (done, Vec::new()),
                    false_block: (next, Vec::new()),
                });
                self.b.switch_to_block(next);
            }
        }
        self.jump(done);
        self.b.switch_to_block(done);
        let (result, _) = self.eval_truth(&sv::ir::Expr::Ident(matched_name))?;
        Ok((result, None))
    }
}
