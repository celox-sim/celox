//! System task statements, and the system functions that read the
//! simulation's time or its command line.

use super::*;

impl Ff<'_, '_> {
    fn sdf_task(
        &mut self,
        task: sv::ir::SystemTask,
        args: &[sv::ir::SystemTaskArg<sv::ir::Expr>],
    ) -> Result<(), sv::AnalyzerError> {
        use celox_design::{HostRequestKind, HostRequestSite, SiteProcess};
        if !self.can_request() {
            return Err(unsupported("SDF annotation outside a scheduled process"));
        }
        let (first, strings) = sdf_arguments(args).ok_or_else(|| unsupported("SDF arguments"))?;
        if task == sv::ir::SystemTask::SdfPath {
            let sv::ir::SystemTaskArg::Expr(sv::ir::Expr::Ident(name)) = first else {
                return Err(unsupported("SDF path delay table"));
            };
            let id = self
                .m
                .id(name)
                .ok_or_else(|| unsupported("SDF path delay table"))?;
            let site = sdf_path_site(self.sites.process, id, self.m.var(id).width, strings);
            self.sites.host_request.push(site);
            return Ok(());
        }
        let file = self.file_io_arg(first)?;
        let site = self
            .sites
            .host_request
            .iter()
            .filter(|site| site.kind == HostRequestKind::Sdf)
            .count() as u32;
        self.sites.host_request.push(HostRequestSite {
            process: SiteProcess::own(self.sites.process),
            kind: HostRequestKind::Sdf,
            operation: 0,
            args: vec![file],
            results: Vec::new(),
            strings,
            scope: None,
            home: self.m.site_home.clone(),
        });
        self.request_host(HostRequestKind::Sdf, site)
    }

    fn coverage_db_task(
        &mut self,
        task: sv::ir::SystemTask,
        args: &[sv::ir::SystemTaskArg<sv::ir::Expr>],
    ) -> Result<(), sv::AnalyzerError> {
        use celox_design::{HostRequestKind, HostRequestSite, SiteProcess};
        if !self.can_request() {
            return Err(unsupported(format!("`{task}` outside a scheduled process")));
        }
        let first = args
            .first()
            .ok_or_else(|| unsupported(format!("`{task}` requires a filename argument")))?;
        let file = self.file_io_arg(first)?;
        let operation = if task == sv::ir::SystemTask::SetCoverageDbName {
            0
        } else {
            1
        };
        let site = self
            .sites
            .host_request
            .iter()
            .filter(|site| site.kind == HostRequestKind::CoverageDb)
            .count() as u32;
        self.sites.host_request.push(HostRequestSite {
            process: SiteProcess::own(self.sites.process),
            kind: HostRequestKind::CoverageDb,
            operation,
            args: vec![file],
            results: Vec::new(),
            strings: Vec::new(),
            scope: None,
            home: self.m.site_home.clone(),
        });
        self.request_host(HostRequestKind::CoverageDb, site)
    }

    pub(super) fn vcd_task(
        &mut self,
        operation: sv::ir::VcdTask,
        args: &[sv::ir::SystemTaskArg<sv::ir::Expr>],
    ) -> Result<(), sv::AnalyzerError> {
        use celox_design::{HostRequestKind, HostRequestSite, HostRequestValue};
        use sv::ir::VcdTask;
        if self.kernel.is_none() {
            return Err(unsupported("VCD tasks require a timed process"));
        }
        let mut values = Vec::new();
        let mut strings = Vec::new();
        for (index, arg) in args.iter().enumerate() {
            if matches!(arg, sv::ir::SystemTaskArg::Empty)
                && (operation == VcdTask::Vars && index == 0
                    || operation == VcdTask::Ports && (index == 0 || index + 1 == args.len()))
            {
                continue;
            }
            if let sv::ir::SystemTaskArg::Str(name) = arg
                && (operation == VcdTask::Vars && index > 0 || operation == VcdTask::Ports)
            {
                strings.push(name.clone());
                continue;
            }
            let handle =
                matches!(arg, sv::ir::SystemTaskArg::Expr(expr) if self.m.expr_is_string(expr));
            let value_kind = if handle {
                celox_design::ValueKind::StrRef
            } else {
                celox_design::ValueKind::Bits
            };
            let (reg, signed, is_string) = match arg {
                sv::ir::SystemTaskArg::Expr(expr) => {
                    (self.eval(expr, None)?, self.expr_signed(expr), false)
                }
                sv::ir::SystemTaskArg::Str(text) if operation == VcdTask::File => {
                    let bytes = unescape(text)?;
                    let width = (bytes.len() * 8).max(8);
                    let value = bytes.iter().fold(BigUint::zero(), |value, byte| {
                        (value << 8u32) | BigUint::from(*byte)
                    });
                    let reg = self.b.alloc_bit(width, false);
                    self.b.emit(SIRInstruction::Imm(reg, SIRValue::new(value)));
                    (reg, false, true)
                }
                _ => {
                    return Err(unsupported(
                        "VCD argument must be an integral value or filename string",
                    ));
                }
            };
            let width = self.b.register(&reg).width();
            let is_4state = matches!(self.b.register(&reg), RegisterType::Logic { .. });
            let (id, _) = self.m.temp("vcd_argument", width, signed, is_4state);
            self.m
                .variables
                .get_mut(&id)
                .expect("VCD argument")
                .value_kind = value_kind;
            self.store(id, SIROffset::Static(0), width, reg);
            values.push(HostRequestValue {
                value_kind,
                float_precision: None,
                id,
                width,
                signed,
                is_string,
            });
        }
        let local_site = self
            .sites
            .host_request
            .iter()
            .filter(|site| site.kind == HostRequestKind::Vcd)
            .count() as u32;
        self.sites.host_request.push(HostRequestSite {
            process: celox_design::SiteProcess::own(self.sites.process),
            kind: HostRequestKind::Vcd,
            operation: operation as u32,
            args: values,
            results: Vec::new(),
            strings,
            scope: None,
            home: None,
        });
        self.with_kernel(|kernel| kernel.host_request(HostRequestKind::Vcd, local_site))
            .map_err(|error| unsupported(error.to_string()))?;
        Ok(())
    }

    /// IEEE 1800-2023 20.3.1: `$time` is the simulation time, which counts
    /// the global time precision, in the time unit of the calling scope,
    /// rounded to an integer; halves round up. The analyzer passes the
    /// precision's units per time unit as the operand. `$stime` (20.3.2) is
    /// its low 32 bits.
    pub(super) fn time(
        &mut self,
        function: sv::ir::SystemFunction,
        args: &[Option<sv::ir::Expr>],
    ) -> Result<sv::ir::Expr, sv::AnalyzerError> {
        use sv::ir::{BinaryOp, Expr};
        let divisor = args
            .first()
            .and_then(Option::as_ref)
            .ok_or_else(|| unsupported(format!("operand of `{function}`")))?
            .clone();
        let binary = |left, op, right| Expr::Binary {
            left: Box::new(left),
            op,
            right: Box::new(right),
        };
        let time = Expr::Ident(self.m.time_slot());
        if function == sv::ir::SystemFunction::Realtime {
            // 20.3.3 returns the fractional scope time. Convert the entire
            // unsigned 64-bit tick counter, rather than the 32-bit $itor formal.
            let real = |value| {
                let call = |function, value| Expr::Call {
                    callee: sv::ir::Callee::System(function),
                    args: vec![Some(value)],
                    arg_order: Vec::new(),
                };
                call(
                    sv::ir::SystemFunction::Bitstoreal,
                    call(sv::ir::SystemFunction::Realtobits, value),
                )
            };
            return Ok(binary(real(time), BinaryOp::Div, real(divisor)));
        }
        let time = if divisor == Expr::Literal("64'd1".into()) {
            time
        } else {
            let half = binary(
                divisor.clone(),
                BinaryOp::Shr,
                Expr::Literal("64'd1".into()),
            );
            let rounds_up = binary(
                binary(time.clone(), BinaryOp::Mod, divisor.clone()),
                BinaryOp::Ge,
                half,
            );
            binary(
                binary(time, BinaryOp::Div, divisor),
                BinaryOp::Add,
                Expr::Resize {
                    expr: Box::new(rounds_up),
                    width: 64,
                    signed: false,
                },
            )
        };
        Ok(match function {
            sv::ir::SystemFunction::Stime => Expr::Resize {
                expr: Box::new(time),
                width: 32,
                signed: false,
            },
            _ => time,
        })
    }

    /// The value of `expr` now, in a temporary of its type.
    pub(super) fn keep_argument(
        &mut self,
        expr: &sv::ir::Expr,
    ) -> Result<sv::ir::Expr, sv::AnalyzerError> {
        let signed = self.expr_signed(expr);
        let float = floating::precision(expr, self.m.variables, self.m.name_to_id);
        let handle = self.m.expr_is_string(expr);
        let value = self.eval(expr, None)?;
        let register = self.b.register(&value).clone();
        let width = register.width();
        let four_state = matches!(register, celox_sir::RegisterType::Logic { .. });
        let (temp, name) = self.m.temp("task_argument", width, signed, four_state);
        let variable = self.m.variables.get_mut(&temp).unwrap();
        variable.float = float;
        if handle {
            variable.value_kind = celox_design::ValueKind::StrRef;
        }
        self.store(temp, SIROffset::Static(0), width, value);
        Ok(sv::ir::Expr::Ident(name))
    }

    pub(super) fn plusargs(
        &mut self,
        function: sv::ir::SystemFunction,
        args: &[Option<sv::ir::Expr>],
    ) -> Result<sv::ir::Expr, sv::AnalyzerError> {
        use celox_design::{HostRequestKind, HostRequestSite, HostRequestValue};
        use sv::ir::Expr;
        if !self.can_request() {
            return Err(unsupported(format!(
                "{} outside a timed process",
                function.name()
            )));
        }
        let query = self.hoist(
            args.first()
                .and_then(Option::as_ref)
                .ok_or_else(|| unsupported("plusargs query"))?,
        )?;
        let width = self
            .m
            .comparison_width(&query, &query)
            .ok_or_else(|| unsupported("packed integral or string plusargs query"))?;
        let query_kind = if self.m.expr_is_string(&query) {
            celox_design::ValueKind::StrRef
        } else {
            celox_design::ValueKind::Bits
        };
        let (query_id, _) = self.host_hidden(
            "plusargs_query",
            &query,
            width,
            false,
            query_kind == celox_design::ValueKind::Bits,
        )?;
        self.m
            .variables
            .get_mut(&query_id)
            .expect("plusargs query")
            .value_kind = query_kind;
        let value_query = function == sv::ir::SystemFunction::ValuePlusargs;
        let mut results = Vec::new();
        let (ret_id, ret_name) = self.m.temp("plusargs_result", 32, true, false);
        results.push(HostRequestValue {
            value_kind: celox_design::ValueKind::Bits,
            float_precision: None,
            id: ret_id,
            width: 32,
            signed: true,
            is_string: false,
        });
        let target = if value_query {
            let expr = args
                .get(1)
                .and_then(Option::as_ref)
                .ok_or_else(|| unsupported("plusargs destination"))?;
            // A string destination receives the argument's text (21.6); it
            // is a heap handle, which the request replaces on a match.
            let string_target = self.m.expr_is_string(expr);
            let (lvalues, captured, guards) = self.capture_system_actual(expr)?;
            let precision = floating::precision(&captured, self.m.variables, self.m.name_to_id);
            let value_kind = if string_target {
                celox_design::ValueKind::StrRef
            } else {
                celox_design::ValueKind::Bits
            };
            let width = if string_target {
                celox_design::HANDLE_WIDTH
            } else if let Some(precision) = precision {
                precision.width()
            } else {
                self.m
                    .comparison_width(expr, expr)
                    .ok_or_else(|| unsupported("numeric plusargs destination"))?
            };
            let value = self.eval(&captured, None)?;
            let (id, name) = self.m.temp(
                "plusargs_value",
                width,
                false,
                !string_target && precision.is_none(),
            );
            let variable = self.m.variables.get_mut(&id).expect("plusargs destination");
            variable.float = precision;
            variable.value_kind = value_kind;
            self.store(id, SIROffset::Static(0), width, value);
            let result = Expr::Ident(name);
            results.push(HostRequestValue {
                value_kind,
                float_precision: precision,
                id,
                width,
                signed: false,
                is_string: false,
            });
            Some((lvalues, result, guards))
        } else {
            None
        };
        let site = self
            .sites
            .host_request
            .iter()
            .filter(|site| site.kind == HostRequestKind::Plusargs)
            .count() as u32;
        self.sites.host_request.push(HostRequestSite {
            process: celox_design::SiteProcess::own(0),
            kind: HostRequestKind::Plusargs,
            operation: u32::from(value_query),
            args: vec![HostRequestValue {
                value_kind: query_kind,
                float_precision: None,
                id: query_id,
                width,
                signed: false,
                is_string: true,
            }],
            results,
            strings: Vec::new(),
            scope: None,
            home: None,
        });
        self.request_host(HostRequestKind::Plusargs, site)?;
        if let Some((lvalues, result, guards)) = target {
            self.check_tagged_guards(&guards)?;
            self.write_system_actual(&lvalues, &result)?;
        }
        Ok(Expr::Ident(ret_name))
    }

    /// A system task statement: a runtime event, and for `$fatal` the end of
    /// simulation with an error.
    pub(super) fn system_task(
        &mut self,
        task: sv::ir::SystemTask,
        args: &[sv::ir::SystemTaskArg<sv::ir::Expr>],
        site: Option<&sv::ir::SourceSpan>,
        assertion_site: Option<&celox_design::AssertionSite>,
    ) -> Result<bool, sv::AnalyzerError> {
        if matches!(
            task,
            sv::ir::SystemTask::Strobe(_)
                | sv::ir::SystemTask::Fstrobe(_)
                | sv::ir::SystemTask::Monitor(_)
                | sv::ir::SystemTask::Fmonitor(_)
                | sv::ir::SystemTask::MonitorOn
                | sv::ir::SystemTask::MonitorOff
        ) {
            return self.strobe(task, args, site);
        }
        if let sv::ir::SystemTask::Queue(operation) = task {
            let exprs = args
                .iter()
                .map(|arg| match arg {
                    sv::ir::SystemTaskArg::Expr(expr) => Ok(Some(expr.clone())),
                    _ => Err(unsupported(format!("integral argument of `{task}`"))),
                })
                .collect::<Result<Vec<_>, _>>()?;
            self.stochastic_queue(operation, &exprs)?;
            return Ok(true);
        }
        if let sv::ir::SystemTask::Vcd(operation) = task {
            self.vcd_task(operation, args)?;
            return Ok(true);
        }
        if matches!(
            task,
            sv::ir::SystemTask::SdfAnnotate | sv::ir::SystemTask::SdfPath
        ) {
            self.sdf_task(task, args)?;
            return Ok(true);
        }
        if matches!(
            task,
            sv::ir::SystemTask::SetCoverageDbName | sv::ir::SystemTask::LoadCoverageDb
        ) {
            self.coverage_db_task(task, args)?;
            return Ok(true);
        }
        if matches!(
            task,
            sv::ir::SystemTask::Fclose
                | sv::ir::SystemTask::Fflush
                | sv::ir::SystemTask::Fdisplay(_)
                | sv::ir::SystemTask::Fwrite(_)
                | sv::ir::SystemTask::Writemem(_)
                | sv::ir::SystemTask::WritememContainer(..)
        ) {
            return self.file_task(task, args, site);
        }
        if let sv::ir::SystemTask::Sreadmem(format) = task {
            let source = StringMemoryLoad::from_args(task, args)?;
            self.readmem(format, &source.args, Some(&source.text), site)?;
            return Ok(true);
        }
        if let sv::ir::SystemTask::Readmem(format) = task {
            self.readmem(format, args, None, site)?;
            return Ok(true);
        }
        // IEEE 1800-2023 24.7: `$exit` in a thread of a program's `initial`
        // procedure ends the program's initial procedures; elsewhere it is
        // ignored, with a warning.
        if task == sv::ir::SystemTask::Exit {
            if self.m.program && self.kernel.is_some() {
                self.with_kernel(ProcessKernelBuilder::exit);
                return Ok(false);
            }
            self.m
                .warn(crate::FrontendWarningKind::ExitOutsideProgram, site);
            return Ok(true);
        }
        if task == sv::ir::SystemTask::Timeformat {
            self.time_format(args)?;
            return Ok(true);
        }
        let kind =
            system_task_kind(task).ok_or_else(|| unsupported(format!("system task `{task}`")))?;
        // A process ends the simulation itself; the rest of its body does not
        // run. A stop suspends the process with the simulation, which then
        // continues after the call.
        match kind {
            SystemTaskKind::Control(RuntimeEventKind::Finish) if self.kernel.is_some() => {
                self.with_kernel(ProcessKernelBuilder::finish);
                return Ok(false);
            }
            SystemTaskKind::Control(RuntimeEventKind::Stop) if self.kernel.is_some() => {
                self.with_kernel(ProcessKernelBuilder::stop)
                    .map_err(|error| unsupported(error.to_string()))?;
                return Ok(true);
            }
            // A unit suspends the process with its frames. After `$finish`
            // the process never resumes, so the code after its resume point
            // is dead.
            SystemTaskKind::Control(
                event @ (RuntimeEventKind::Finish | RuntimeEventKind::Stop),
            ) if self.can_request() => {
                let status = if event == RuntimeEventKind::Finish {
                    celox_design::ProcessStatus::Finish
                } else {
                    celox_design::ProcessStatus::Stop
                };
                let request = self.b.alloc_bit(celox_design::PROCESS_DELAY_WIDTH, false);
                self.b
                    .emit(SIRInstruction::Imm(request, SIRValue::new(0u64)));
                self.suspend_unit_with(status, request)?;
                return Ok(true);
            }
            _ => {}
        }
        let assertion = if matches!(kind, SystemTaskKind::Assertion(_)) {
            let Some(sv::ir::SystemTaskArg::Expr(condition)) = args.first() else {
                return Err(unsupported(format!("condition of `{task}`")));
            };
            Some(self.eval_truth(condition)?)
        } else {
            None
        };
        let (template, mut values) = system_task_template(self.m, &kind, args)?;
        prepare_format_operands(self.m, template.as_deref(), &mut values, site)?;
        // Arguments are evaluated left to right. A later argument's call can
        // change what an earlier one reads, or suspend the process (a host
        // request) so that a value read before it would not survive the
        // resume. So every argument before the last one with a call is
        // evaluated whole into a temporary at its place; that one only has
        // its calls run before its own reads, as any expression does.
        let last_call = values.iter().rposition(
            |value| matches!(value, sv::ir::SystemTaskArg::Expr(expr) if self.m.calls(expr)),
        );
        if let Some(last_call) = last_call {
            for (index, value) in values[..=last_call].iter_mut().enumerate() {
                let sv::ir::SystemTaskArg::Expr(expr) = value else {
                    continue;
                };
                let hoisted = if self.m.calls(expr) {
                    self.hoist(expr)?
                } else {
                    expr.clone()
                };
                *expr = if index == last_call || matches!(hoisted, sv::ir::Expr::Literal(_)) {
                    hoisted
                } else {
                    self.keep_argument(&hoisted)?
                };
            }
        }
        let mut regs = Vec::with_capacity(values.len());
        let mut arg_widths = Vec::with_capacity(values.len());
        let mut arg_signed = Vec::with_capacity(values.len());
        let mut arg_is_string = Vec::with_capacity(values.len());
        let mut arg_float_precision = Vec::with_capacity(values.len());
        let mut arg_is_handle = Vec::with_capacity(values.len());
        for value in &values {
            match value {
                sv::ir::SystemTaskArg::Expr(expr) => {
                    let expr = expr.clone();
                    let signed = self.expr_signed(&expr);
                    arg_is_handle.push(self.m.expr_is_string(&expr));
                    arg_float_precision.push(floating::precision(
                        &expr,
                        self.m.variables,
                        self.m.name_to_id,
                    ));
                    let reg = self.eval(&expr, None)?;
                    arg_widths.push(self.b.register(&reg).width());
                    arg_signed.push(signed);
                    arg_is_string.push(false);
                    regs.push(reg);
                }
                sv::ir::SystemTaskArg::Str(text) => {
                    let bytes = unescape(text)?;
                    let width = (bytes.len() * 8).max(8);
                    let value = bytes.iter().fold(BigUint::zero(), |value, byte| {
                        (value << 8u32) | BigUint::from(*byte)
                    });
                    let reg = self.b.alloc_bit(width, false);
                    self.b.emit(SIRInstruction::Imm(reg, SIRValue::new(value)));
                    arg_widths.push(width);
                    arg_signed.push(false);
                    arg_is_string.push(true);
                    arg_float_precision.push(None);
                    arg_is_handle.push(false);
                    regs.push(reg);
                }
                sv::ir::SystemTaskArg::Empty => {
                    return Err(unsupported(format!("empty argument of `{task}`")));
                }
            }
        }
        // A `%t` reports in the format the design's `$timeformat` calls set
        // when the site runs (IEEE 1800-2023 20.4.3).
        let time_format_arg =
            match time_format_operand(self.m, template.as_deref().is_some_and(converts_time)) {
                Some(format) => {
                    let reg = self.eval(&format, None)?;
                    arg_widths.push(self.b.register(&reg).width());
                    arg_signed.push(false);
                    arg_is_string.push(false);
                    arg_float_precision.push(None);
                    arg_is_handle.push(false);
                    regs.push(reg);
                    true
                }
                None => false,
            };
        // A report carries the time it is issued at (IEEE 1800-2023 20.10).
        let timestamp_arg = matches!(kind, SystemTaskKind::Message(_) | SystemTaskKind::Fatal);
        if timestamp_arg {
            let time = sv::ir::Expr::Ident(self.m.time_slot());
            let reg = self.eval(&time, None)?;
            arg_widths.push(self.b.register(&reg).width());
            arg_signed.push(false);
            arg_is_string.push(false);
            arg_float_precision.push(None);
            arg_is_handle.push(false);
            regs.push(reg);
        }
        // Argument effects happen before branching, and the condition register
        // retains the value it had before those effects.
        let resume = match assertion {
            Some((_, Some(true))) => return Ok(true),
            Some((truth, None)) => {
                let resume = self.b.new_block();
                let fail = self.b.new_block();
                self.b.seal_block(SIRTerminator::Branch {
                    cond: truth,
                    true_block: (resume, Vec::new()),
                    false_block: (fail, Vec::new()),
                });
                self.b.switch_to_block(fail);
                Some(resume)
            }
            _ => None,
        };
        let event_kind = kind.event_kind();
        // The action of a deferred assertion waits in its process's queue
        // until the assertion matures (IEEE 1800-2023 16.4.1); in a unit,
        // which serves every process, in that of the process it runs in.
        let deferred = assertion_site
            .map(|assertion| assertion.deferral)
            .filter(|&region| region != celox_design::AssertionDeferral::None)
            .and_then(|region| match self.assertions.flush_site {
                _ if self.frame.is_some() => Some(DeferredSite::ProcessAction { region }),
                Some(queue) => Some(DeferredSite::Action { queue, region }),
                None => None,
            });
        let site = RuntimeEventSite {
            kind: event_kind,
            template: template.clone(),
            sizing: DisplaySizing::Ieee,
            scope: None,
            location: report_location(site),
            assertion: assertion_site.cloned(),
            deferred,
            timestamp_arg,
            time_format_arg,
            arg_widths,
            arg_signed,
            arg_is_string,
            arg_float_precision,
            arg_is_handle,
            home: None,
        };
        self.emit_scoped_event(site, regs);
        // A deferred `$fatal` ends the simulation when it matures.
        if kind.is_fatal() && deferred.is_none() {
            let code = self
                .m
                .runtime_error(template.unwrap_or_else(|| sv::ir::SystemTask::Fatal.to_string()));
            self.b.seal_block(SIRTerminator::Error(code));
            if resume.is_none() {
                return Ok(false);
            }
        } else if let Some(resume) = resume {
            self.jump(resume);
        }
        if let Some(resume) = resume {
            self.b.switch_to_block(resume);
        }
        Ok(true)
    }
}

impl Ff<'_, '_> {
    /// Raise the runtime event of `site` with `args`. In a unit of the root
    /// that receives the caller's scope token (see
    /// `out_of_line::Function::scope`), a site whose output names its scope
    /// reports in the scope of the caller: a copy of the site for each
    /// package whose state module may call the unit names the package's
    /// instance, and the token selects the copy, as each module's own unit
    /// would report. The report of a class dispatch's default names the
    /// dispatching module either way (see
    /// `out_of_line::unknown_class_report`).
    pub(super) fn emit_scoped_event(&mut self, site: RuntimeEventSite, args: Vec<RegisterId>) {
        let token = self
            .frame
            .as_ref()
            .and_then(|frame| frame.scope)
            .filter(|_| {
                self.m.site_home.is_none()
                    && crate::lowering::out_of_line::site_names_scope(&site)
                    && !crate::lowering::out_of_line::unknown_class_report(&site)
            });
        let callers = match (token, self.m.out_of_line()) {
            (Some(_), Some(functions)) => functions.scope_callers.clone(),
            _ => Vec::new(),
        };
        let Some(token) = token.filter(|_| !callers.is_empty()) else {
            let site_id = self.m.event_site(site);
            self.b.emit(SIRInstruction::RuntimeEvent { site_id, args });
            return;
        };
        let width = crate::lowering::out_of_line::SCOPE_TOKEN_WIDTH;
        let caller = self.b.alloc_bit(width, false);
        self.b.emit(SIRInstruction::Load(
            caller,
            stable(token),
            SIROffset::Static(0),
            width,
        ));
        let done = self.b.new_block();
        let mut scoped = Vec::new();
        for (position, package) in callers.iter().enumerate() {
            let site_id = self.m.event_site(RuntimeEventSite {
                home: Some(celox_design::SiteHome::Path {
                    up: None,
                    down: vec![(format!("{package}::"), 0)],
                    within: None,
                }),
                ..site.clone()
            });
            scoped.push(site_id);
            let key = self.b.alloc_bit(width, false);
            self.b
                .emit(SIRInstruction::Imm(key, SIRValue::new(position as u64 + 1)));
            let hit = self.b.alloc_bit(1, false);
            self.b
                .emit(SIRInstruction::Binary(hit, caller, BinaryOp::Eq, key));
            let arm = self.b.new_block();
            let next = self.b.new_block();
            self.b.seal_block(SIRTerminator::Branch {
                cond: hit,
                true_block: (arm, Vec::new()),
                false_block: (next, Vec::new()),
            });
            self.b.switch_to_block(arm);
            self.b.emit(SIRInstruction::RuntimeEvent {
                site_id,
                args: args.clone(),
            });
            self.jump(done);
            self.b.switch_to_block(next);
        }
        let site_id = self.m.event_site(site);
        scoped.push(site_id);
        self.b.emit(SIRInstruction::RuntimeEvent { site_id, args });
        self.jump(done);
        self.b.switch_to_block(done);
        if let Some(functions) = self.m.out_of_line() {
            functions.scoped_sites.extend(scoped);
        }
    }
}
