use super::*;

impl Ff<'_, '_> {
    /// A static sampler reads its scope in Postponed. A detached sampler
    /// (19.3) also needs the receiver of this fork activation: the object
    /// of an embedded group or the group itself. Capture only that handle,
    /// evaluating coverpoints and guards at the end of the slot.
    pub(super) fn postpone_sample(
        &mut self,
        body: &[sv::ir::Stmt],
    ) -> Result<(), sv::AnalyzerError> {
        use sv::ir::{Expr, Stmt, SystemTaskArg};
        let boundary = self.call_stack.timing_call_boundary;
        if self.kernel.is_none() || self.call_stack.active_calls.len() > boundary {
            return Err(unsupported(
                "postponed covergroup sampling requires a scheduled process",
            ));
        }
        let mut args = Vec::new();
        let call;
        let sample = if boundary == 0 {
            body
        } else {
            let [
                Stmt::Call {
                    name, args: inputs, ..
                },
            ] = body
            else {
                return Err(unsupported("postponed covergroup sampler without a call"));
            };
            let [Some(receiver)] = inputs.as_slice() else {
                return Err(unsupported(
                    "postponed covergroup sampler without a receiver",
                ));
            };
            // The host copies the saved receiver into this slot before
            // dispatch. No fork activation is live in that entry.
            let captured = self.file_io_arg(&SystemTaskArg::Expr(receiver.clone()))?;
            let slot = self.m.var(captured.id).path[0].clone();
            args.push(captured);
            call = Stmt::Call {
                name: name.clone(),
                args: vec![Some(Expr::Ident(slot))],
                arg_order: vec![0],
            };
            std::slice::from_ref(&call)
        };
        let (continuation, resume) = self
            .with_kernel(ProcessKernelBuilder::begin_event_probe)
            .map_err(kernel_error)?;
        // The entry runs synchronously. The automatic locals of the
        // sample call need no suspension to allocate fork-shared cells.
        let forked = std::mem::take(&mut self.activation.forked);
        let lowered = self.exec_block(sample);
        self.activation.forked = forked;
        lowered?;
        self.with_kernel(|kernel| kernel.end_event_probe(continuation));
        self.file_io_request(
            16,
            args,
            Vec::new(),
            vec![resume.to_string(), "coalesce".to_string()],
        )
    }

    /// Count the changes of the whole static variable `id` for a monitor,
    /// once, and pass its value to the host request that registers it.
    fn watch_monitor_variable(
        &mut self,
        task: sv::ir::SystemTask,
        id: SourceVarId,
        watched: &mut Vec<SourceVarId>,
        registration: &mut Vec<celox_design::HostRequestValue<SourceVarId>>,
    ) -> Result<(), sv::AnalyzerError> {
        let variable = self.m.var(id);
        if !variable.array_dims.is_empty()
            || !matches!(
                variable.value_kind,
                celox_design::ValueKind::Bits | celox_design::ValueKind::StrRef
            )
        {
            return Err(unsupported(format!(
                "`{task}` requires whole static scalar variables"
            )));
        }
        if !watched.contains(&id) {
            watched.push(id);
            registration.push(celox_design::HostRequestValue {
                value_kind: variable.value_kind,
                id,
                width: variable.width,
                signed: variable.signed,
                is_string: false,
                float_precision: variable.float,
            });
        }
        Ok(())
    }

    pub(super) fn strobe(
        &mut self,
        task: sv::ir::SystemTask,
        args: &[sv::ir::SystemTaskArg<sv::ir::Expr>],
        site: Option<&sv::ir::SourceSpan>,
    ) -> Result<bool, sv::AnalyzerError> {
        use sv::ir::{Callee, Expr, SystemTask, SystemTaskArg};
        if matches!(task, SystemTask::MonitorOn | SystemTask::MonitorOff) {
            self.file_io_request(
                if task == SystemTask::MonitorOn {
                    19
                } else {
                    20
                },
                Vec::new(),
                Vec::new(),
                Vec::new(),
            )?;
            return Ok(true);
        }
        let monitor = matches!(task, SystemTask::Monitor(_) | SystemTask::Fmonitor(_));
        if self.kernel.is_none() || !self.call_stack.active_calls.is_empty() {
            return Err(unsupported(format!(
                "`{task}` requires a scheduled process outside subroutines"
            )));
        }
        for arg in args {
            let SystemTaskArg::Expr(expr) = arg else {
                continue;
            };
            let mut names = HashSet::default();
            expr_idents(expr, &mut names);
            if names
                .iter()
                .any(|name| self.scope.overlay.contains_key(name))
            {
                return Err(unsupported(format!(
                    "`{task}` with an unrolled loop variable"
                )));
            }
            if names
                .iter()
                .filter_map(|name| self.m.id(name))
                .any(|id| self.postponed_locals.contains(&id))
            {
                return Err(unsupported(format!("`{task}` with a procedural local")));
            }
            let mut calls = Vec::new();
            collect_calls(expr, &mut calls);
            if calls.iter().any(|(callee, _)| match callee {
                Callee::System(function) => function.is_effectful(),
                Callee::String(
                    sv::ir::StringOp::Format { .. }
                    | sv::ir::StringOp::Putc
                    | sv::ir::StringOp::Itoa(_),
                ) => true,
                Callee::String(_)
                | Callee::ElementConditional(_)
                | Callee::Lookup { .. }
                | Callee::Stream(_) => false,
                _ => true,
            }) {
                return Err(unsupported(format!(
                    "`{task}` with a side-effecting or user call"
                )));
            }
        }
        let (immediate, file) = match task {
            SystemTask::Strobe(radix) => (SystemTask::Display(radix), false),
            SystemTask::Fstrobe(radix) => (SystemTask::Fdisplay(radix), true),
            SystemTask::Monitor(radix) => (SystemTask::Display(radix), false),
            SystemTask::Fmonitor(radix) => (SystemTask::Fdisplay(radix), true),
            _ => unreachable!(),
        };
        let mut args = args.to_vec();
        // The file selection is registered now; all displayed values are read
        // by the separate dispatch entry in Postponed.
        let mut registration = Vec::new();
        if file {
            let descriptor = self.file_descriptor_arg(&args[0])?;
            let name = self.m.var(descriptor.id).path[0].clone();
            args[0] = SystemTaskArg::Expr(Expr::Ident(name));
            registration.push(descriptor);
        }
        if monitor {
            // Whole static variables use the existing occurrence counters.
            // Thus a transient write still triggers output when its final
            // value returns to the preceding slot's value.
            let mut watched = Vec::new();
            let strength_args = strength_format::indices(&args);
            for (i, arg) in args.iter_mut().enumerate().skip(usize::from(file)) {
                let SystemTaskArg::Expr(expr) = arg else {
                    continue;
                };
                // A strength change can leave the logic value unchanged
                // (21.2.3). Watch the same range the postponed print reads.
                let mut sample = strength_args
                    .binary_search(&i)
                    .ok()
                    .and_then(|_| strength_format::operand(self.m, expr, false));
                let expr = sample.as_mut().unwrap_or(expr);
                // A time query, also as a `%t` argument scaled to the time
                // unit or the operand of a pure call, changes in every slot
                // without triggering the monitor (IEEE 1800-2023 21.2.3).
                // Whether an argument that mixes one with other values
                // changed apart from time has no exact answer here, so it
                // stays unsupported.
                if reads_time_query(expr) {
                    let mut names = HashSet::default();
                    expr_idents(expr, &mut names);
                    if !names.is_empty() {
                        return Err(unsupported(format!(
                            "`{task}` argument that mixes a time query with other values"
                        )));
                    }
                    continue;
                }
                // Any other expression is watched through a continuous
                // assignment of it to a hidden variable, which the monitor
                // then displays: it reports when the value of the
                // expression changes, not each write of an operand
                // (IEEE 1800-2023 21.2.3).
                if !matches!(
                    expr,
                    Expr::Ident(_)
                        | Expr::Literal(_)
                        | Expr::Call {
                            callee: Callee::System(
                                sv::ir::SystemFunction::Time
                                    | sv::ir::SystemFunction::Stime
                                    | sv::ir::SystemFunction::Realtime,
                            ),
                            ..
                        }
                ) && !self.m.expr_is_string(expr)
                {
                    let mut samples = Vec::new();
                    let event = self.event_expression(expr, &mut samples)?;
                    // Operands copied for the wait of a suspending process
                    // would not follow later writes.
                    let [(name, value)] = samples.as_slice() else {
                        return Err(unsupported(format!(
                            "`{task}` expression reading a process-local variable"
                        )));
                    };
                    self.assign(&sv::ir::LValue::Ident(name.clone()), value)?;
                    *expr = Expr::Ident(self.m.var(event).path.join("."));
                }
                match expr {
                    Expr::Ident(name) => {
                        let id = self
                            .m
                            .id(name)
                            .ok_or_else(|| unsupported(format!("`{task}` argument")))?;
                        if watched.contains(&id) {
                            continue;
                        }
                        self.watch_monitor_variable(task, id, &mut watched, &mut registration)?;
                        // Continuous drivers and instance ports can change a
                        // signal without a procedural store to it. Watch its
                        // settled value as well as transient writes. Expression
                        // buffers already have a continuous sample.
                        if !self.m.is_hidden(id)
                            && self.m.var(id).value_kind == celox_design::ValueKind::Bits
                        {
                            let sample = self.event_expression(expr, &mut Vec::new())?;
                            self.watch_monitor_variable(
                                task,
                                sample,
                                &mut watched,
                                &mut registration,
                            )?;
                        }
                    }
                    Expr::Literal(_) => {}
                    Expr::Call {
                        callee:
                            Callee::System(
                                sv::ir::SystemFunction::Time
                                | sv::ir::SystemFunction::Stime
                                | sv::ir::SystemFunction::Realtime,
                            ),
                        ..
                    } => {}
                    _ => {
                        return Err(unsupported(format!(
                            "`{task}` currently requires variables, constants or direct time queries"
                        )));
                    }
                }
            }
            if !watched.is_empty() {
                self.sites.wait.push(WaitSite {
                    sampled: false,
                    named: Vec::new(),
                    process: self.sites.process,
                    terms: watched
                        .into_iter()
                        .map(|id| (id, CounterKind::Changes))
                        .collect(),
                    gates: Vec::new(),
                });
            }
        }
        let (continuation, resume) = self
            .with_kernel(ProcessKernelBuilder::begin_event_probe)
            .map_err(kernel_error)?;
        self.system_task(immediate, &args, site, None)?;
        self.with_kernel(|kernel| kernel.end_event_probe(continuation));
        self.file_io_request(
            if monitor {
                if file { 18 } else { 17 }
            } else {
                16
            },
            registration,
            Vec::new(),
            vec![resume.to_string()],
        )?;
        Ok(true)
    }
}

/// Whether `expr` calls `$time`, `$stime` or `$realtime`.
fn reads_time_query(expr: &sv::ir::Expr) -> bool {
    let mut calls = Vec::new();
    collect_calls(expr, &mut calls);
    calls.iter().any(|(callee, _)| {
        matches!(
            callee,
            sv::ir::Callee::System(
                sv::ir::SystemFunction::Time
                    | sv::ir::SystemFunction::Stime
                    | sv::ir::SystemFunction::Realtime
            )
        )
    })
}
