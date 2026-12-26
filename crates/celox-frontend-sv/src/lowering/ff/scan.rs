use super::*;
use celox_design::{HostRequestKind, HostRequestSite, HostRequestValue, ValueKind};

impl Ff<'_, '_> {
    pub(super) fn scan_function(
        &mut self,
        function: sv::ir::SystemFunction,
        args: &[Option<sv::ir::Expr>],
    ) -> Result<sv::ir::Expr, sv::AnalyzerError> {
        use sv::ir::Expr;
        use sv::system_functions::ScanByteArray;
        if !self.can_request() {
            return Err(unsupported(format!(
                "{} requires Simulation scheduled execution",
                function.name()
            )));
        }
        let (file, unit_power) = match function {
            sv::ir::SystemFunction::Sscanf => (false, 0),
            sv::ir::SystemFunction::Fscanf => (true, 0),
            sv::ir::SystemFunction::ScopedScan { file, unit_power } => (file, unit_power),
            _ => unreachable!("scan function"),
        };
        let mut options = None;
        let mut can_read_time = true;
        let mut inputs = Vec::new();
        for (position, argument) in args.iter().take(2).enumerate() {
            let argument = argument
                .as_ref()
                .ok_or_else(|| unsupported("omitted scan source/format"))?;
            let argument = match argument {
                Expr::Call {
                    callee: sv::ir::Callee::Object(op),
                    args,
                    ..
                } if position == 1
                    && let sv::ir::ObjectOp::ScanFormat {
                        options: context, ..
                    } = op.as_ref() =>
                {
                    let [Some(format)] = args.as_slice() else {
                        return Err(unsupported("scan format operand"));
                    };
                    options = Some(context);
                    format
                }
                argument => argument,
            };
            if position == 1 {
                can_read_time = super::format::literal_text(argument)
                    .as_deref()
                    .is_none_or(converts_time);
            }
            let byte_source = position == 0
                && !file
                && matches!(argument,
                    Expr::Call { callee: sv::ir::Callee::Object(op), .. }
                        if matches!(op.as_ref(), sv::ir::ObjectOp::Stream(sv::ir::StreamOp::ToContainer(_)))
                );
            let argument = self.hoist(argument)?;
            let width = self
                .m
                .comparison_width(&argument, &argument)
                .ok_or_else(|| {
                    unsupported("scan source/format must be a packed integral or string")
                })?;
            // File descriptors are 32-bit packed values (21.3.1), even when
            // the actual expression has a wider integral type.
            let width = if file && position == 0 { 32 } else { width };
            let value_kind = if byte_source {
                ValueKind::ObjRef
            } else if self.m.expr_is_string(&argument) {
                ValueKind::StrRef
            } else {
                ValueKind::Bits
            };
            let (id, _) = self.host_hidden(
                "scan_input",
                &argument,
                width,
                false,
                value_kind == ValueKind::Bits,
            )?;
            // Keep captured byte sequences and strings rooted across the host-request suspension.
            self.m
                .variables
                .get_mut(&id)
                .expect("scan input")
                .value_kind = value_kind;
            inputs.push(HostRequestValue {
                value_kind,
                float_precision: None,
                id,
                width,
                signed: false,
                is_string: !file || position != 0,
            });
        }
        let (result_id, result_name) = self.m.temp("scan_count", 32, true, false);
        let mut results = vec![HostRequestValue {
            value_kind: ValueKind::Bits,
            float_precision: None,
            id: result_id,
            width: 32,
            signed: true,
            is_string: false,
        }];
        let mut destinations = Vec::new();
        for argument in args.iter().skip(2) {
            let argument = argument
                .as_ref()
                .ok_or_else(|| unsupported("omitted scan destination"))?;
            let (argument, array) = match argument {
                Expr::Call {
                    callee: sv::ir::Callee::Object(op),
                    args,
                    ..
                } if let sv::ir::ObjectOp::ScanByteArray(kind) = op.as_ref() => {
                    let [Some(place)] = args.as_slice() else {
                        return Err(unsupported("scan byte array destination"));
                    };
                    (place, Some(kind))
                }
                argument => (argument, None),
            };
            let (lvalues, read, guards) = self.capture_system_actual(argument)?;
            // A selected real or shortreal can share its raw storage with
            // other elements. Only the captured read has its scalar type.
            let precision = self.m.expr_float_precision(&read);
            let width = if let Some(ScanByteArray::Fixed { width }) = array {
                *width
            } else if matches!(array, Some(ScanByteArray::Sequence { .. })) {
                celox_design::HANDLE_WIDTH
            } else if let Some(precision) = precision {
                precision.width()
            } else {
                self.m.comparison_width(argument, argument).ok_or_else(|| {
                    unsupported("scan destination must be an integral, real or shortreal variable")
                })?
            };
            let value_kind = match lvalues.parts.as_slice() {
                _ if matches!(array, Some(ScanByteArray::Sequence { .. })) => ValueKind::ObjRef,
                [one]
                    if self
                        .m
                        .id(one.name())
                        .is_some_and(|id| self.m.var(id).value_kind == ValueKind::StrRef) =>
                {
                    ValueKind::StrRef
                }
                _ => ValueKind::Bits,
            };
            let (id, name) = self.m.temp(
                "scan_value",
                width,
                false,
                precision.is_none() && value_kind == ValueKind::Bits,
            );
            let variable = self.m.variables.get_mut(&id).expect("scan temporary");
            variable.float = precision;
            variable.value_kind = value_kind;
            results.push(HostRequestValue {
                value_kind,
                float_precision: precision,
                id,
                width,
                signed: false,
                // A bits result marked as text receives characters in unpacked element order.
                is_string: matches!(array, Some(ScanByteArray::Fixed { .. })),
            });
            let mut output = Expr::Ident(name);
            if let Some(ScanByteArray::Sequence { layout, size }) = array {
                let (op, args) = match size {
                    Some(n) => (
                        sv::ir::ContainerOp::New,
                        vec![Some(Expr::Literal(n.to_string())), Some(output)],
                    ),
                    None => (sv::ir::ContainerOp::Convert, vec![Some(output)]),
                };
                output = Expr::Call {
                    callee: sv::ir::Callee::Object(Box::new(sv::ir::ObjectOp::Container {
                        op,
                        layout: layout.clone(),
                    })),
                    args,
                    arg_order: Vec::new(),
                };
            }
            destinations.push((lvalues, output, guards));
        }
        // Capture the global format after evaluating all explicit arguments.
        if let Some(format) = time_format_operand(self.m, can_read_time) {
            inputs.push(self.format_input(&format)?);
        }
        let site = self
            .sites
            .host_request
            .iter()
            .filter(|site| site.kind == HostRequestKind::Scan)
            .count() as u32;
        self.sites.host_request.push(HostRequestSite {
            process: celox_design::SiteProcess::own(0),
            kind: HostRequestKind::Scan,
            operation: u32::from(file),
            args: inputs,
            results,
            strings: vec![unit_power.to_string()],
            scope: options.and_then(|options| options.scope.clone()),
            home: options
                .and_then(|options| options.home.clone())
                .or_else(|| self.m.site_home.clone()),
        });
        self.request_host(HostRequestKind::Scan, site)?;
        // A failed or ignored output must not overwrite a previously assigned
        // alias. Scan assignments are contiguous even with suppressed fields.
        for (index, (lvalues, value, guards)) in destinations.into_iter().enumerate() {
            let condition = Expr::Binary {
                left: Box::new(Expr::Ident(result_name.clone())),
                op: sv::ir::BinaryOp::Gt,
                right: Box::new(Expr::Literal(format!("32'sd{index}"))),
            };
            let (condition, _) = self.eval_truth(&condition)?;
            let write = self.b.new_block();
            let join = self.b.new_block();
            self.b.seal_block(SIRTerminator::Branch {
                cond: condition,
                true_block: (write, Vec::new()),
                false_block: (join, Vec::new()),
            });
            self.b.switch_to_block(write);
            self.check_tagged_guards(&guards)?;
            self.write_system_actual(&lvalues, &value)?;
            self.jump(join);
            self.b.switch_to_block(join);
        }
        Ok(Expr::Ident(result_name))
    }
}
