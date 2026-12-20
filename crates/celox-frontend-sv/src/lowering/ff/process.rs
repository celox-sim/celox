//! Process methods use the shared scheduler on every execution backend.
use super::*;
use celox_design::{HostRequestKind, HostRequestSite, HostRequestValue, ProcessOp, ValueKind};
impl Ff<'_, '_> {
    pub(super) fn process_call(
        &mut self,
        op: ProcessOp,
        args: &[Option<sv::ir::Expr>],
    ) -> Result<sv::ir::Expr, sv::AnalyzerError> {
        if self.kernel.is_some() {
            // The pre-scan classifies earlier waits. Keep the frame invariant
            // here too, including calls materialized while binding argument
            // defaults.
            self.activation.process_control = true;
            self.activation.forked = true;
            self.urandom_state();
        } else if !(self.can_request()
            && matches!(
                op,
                ProcessOp::SelfHandle
                    | ProcessOp::SelfHandleInternal
                    | ProcessOp::Srandom
                    | ProcessOp::GetRandstate
                    | ProcessOp::SetRandstate
                    | ProcessOp::SemaphoreNew
                    | ProcessOp::Trigger
                    | ProcessOp::TriggerOnEvent
                    | ProcessOp::TriggerNonblocking
                    | ProcessOp::Triggered
                    | ProcessOp::Kill
                    | ProcessOp::Status
                    | ProcessOp::Resume
                    | ProcessOp::Suspend
                    | ProcessOp::SemaphorePut
                    | ProcessOp::SemaphoreTryGet
                    | ProcessOp::SemaphoreGet
                    | ProcessOp::Await
                    | ProcessOp::NamedWaitMatched
                    | ProcessOp::Observe
                    | ProcessOp::WaitOrder
                    | ProcessOp::WaitOrderSucceeded
                    | ProcessOp::WaitEvent
                    | ProcessOp::WaitTriggered
            ))
        {
            // A function unit suspends the process for the methods that
            // neither park it nor control it (see `out_of_line`); the kernel
            // that calls it keeps the frame these need.
            return Err(unsupported("process method outside a process kernel"));
        }
        let function = self
            .call_stack
            .active_calls
            .iter()
            .skip(self.call_stack.timing_call_boundary)
            .any(|name| self.m.subroutine(name).is_some_and(|s| !s.is_task));
        if op == ProcessOp::Await && function {
            return Err(unsupported("process.await task called from a function"));
        }
        let mut values = Vec::new();
        for (index, arg) in args.iter().enumerate() {
            let arg = self.hoist(
                arg.as_ref()
                    .ok_or_else(|| unsupported("missing process argument"))?,
            )?;
            // Key counts are `int` formals (IEEE 1800-2023 15.3).
            let int = match op {
                ProcessOp::Srandom
                | ProcessOp::SemaphorePut
                | ProcessOp::SemaphoreGet
                | ProcessOp::SemaphoreTryGet => index == 1,
                ProcessOp::SemaphoreNew => true,
                _ => false,
            };
            let arg = if int { self.int_formal(arg) } else { arg };
            let string = op == ProcessOp::SetRandstate && index == 1;
            // A string formal converts packed values before the handle is
            // materialized, just like an ordinary subroutine string argument.
            let arg = if string && !self.m.expr_is_string(&arg) {
                self.string_call(sv::ir::StringOp::FromBits, &[Some(arg)])?
            } else {
                arg
            };
            let value = if op == ProcessOp::TriggerOnEvent && index == 0 {
                self.repeat_count(&arg)?
            } else {
                let width = if op == ProcessOp::TriggerNonblocking && index == 1 {
                    64
                } else {
                    32
                };
                self.eval(&arg, Some((width, false)))?
            };
            let width = self.b.register(&value).width();
            let (id, _) = self.m.temp("process_argument", width, false, !string);
            self.store(id, SIROffset::Static(0), width, value);
            // The receiver of a process method is a process handle, which a
            // process blocked in `await` holds while it waits.
            let process = index == 0 && is_process_method(op);
            let value_kind = if string {
                ValueKind::StrRef
            } else if process {
                ValueKind::ObjRef
            } else {
                ValueKind::Bits
            };
            self.m.variables.get_mut(&id).unwrap().value_kind = value_kind;
            values.push(HostRequestValue {
                id,
                width,
                signed: false,
                is_string: false,
                value_kind,
                float_precision: None,
            });
        }
        let signed = matches!(op, ProcessOp::Status | ProcessOp::SemaphoreTryGet);
        let (id, name) = self.m.temp("process_result", 32, signed, false);
        let string = op == ProcessOp::GetRandstate;
        let value_kind = if string {
            ValueKind::StrRef
        } else if op == ProcessOp::SelfHandle {
            ValueKind::ObjRef
        } else {
            ValueKind::Bits
        };
        self.m.variables.get_mut(&id).unwrap().value_kind = value_kind;
        let index = self
            .sites
            .host_request
            .iter()
            .filter(|s| s.kind == HostRequestKind::Process)
            .count() as u32;
        self.sites.host_request.push(HostRequestSite {
            process: celox_design::SiteProcess::own(0),
            kind: HostRequestKind::Process,
            operation: op as u32
                | if self.process_predicate { 0x100 } else { 0 }
                | if function { 0x200 } else { 0 },
            args: values,
            results: vec![HostRequestValue {
                id,
                width: 32,
                signed,
                is_string: false,
                value_kind,
                float_precision: None,
            }],
            strings: Vec::new(),
            scope: None,
            home: None,
        });
        self.request_host(HostRequestKind::Process, index)?;
        if let Some(kernel) = self.kernel.as_ref() {
            self.sites
                .locations
                .request(op, kernel.resume_count() - 1, index);
        }
        // A process that resumes from an event control or a wait for a
        // trigger, which the host reports with a nonzero result, reaches a
        // flush point of its deferred assertions (IEEE 1800-2023 16.4.2), in
        // a kernel and in a unit alike.
        if matches!(
            op,
            ProcessOp::WaitEvent | ProcessOp::WaitTriggered | ProcessOp::WaitOrder
        ) {
            self.flush_if_suspended(id);
        }
        Ok(result_expression(op, sv::ir::Expr::Ident(name)))
    }

    /// Reach a flush point of the process's deferred assertions when
    /// variable `suspended`, a 32-bit result of a wait request, is nonzero:
    /// the kernel's own flush site, or a unit's (see `Ff::unit_flush_point`).
    fn flush_if_suspended(&mut self, suspended: SourceVarId) {
        if self.kernel.is_some() && self.assertions.flush_site.is_none() {
            return;
        }
        let value = self.b.alloc_bit(32, false);
        self.b.emit(SIRInstruction::Load(
            value,
            stable(suspended),
            SIROffset::Static(0),
            32,
        ));
        let zero = self.b.alloc_bit(32, false);
        self.b.emit(SIRInstruction::Imm(zero, SIRValue::new(0u8)));
        let resumed = self.b.alloc_bit(1, false);
        self.b
            .emit(SIRInstruction::Binary(resumed, value, BinaryOp::Ne, zero));
        let flush = self.b.new_block();
        let join = self.b.new_block();
        self.b.seal_block(SIRTerminator::Branch {
            cond: resumed,
            true_block: (flush, Vec::new()),
            false_block: (join, Vec::new()),
        });
        self.b.switch_to_block(flush);
        match self.assertions.flush_site {
            Some(site_id) if self.kernel.is_some() => {
                self.b.emit(SIRInstruction::RuntimeEvent {
                    site_id,
                    args: Vec::new(),
                });
            }
            _ => self.unit_flush_point(),
        }
        self.b.seal_block(SIRTerminator::Jump(join, Vec::new()));
        self.b.switch_to_block(join);
    }

    /// A mailbox method (IEEE 1800-2023 15.4). The analyzer passes the heap
    /// layout of the messages last, which gives the shape of their slots. A
    /// blocking method that cannot complete parks the process and is called
    /// again when the process is woken.
    pub(super) fn mailbox_call(
        &mut self,
        op: ProcessOp,
        args: &[Option<sv::ir::Expr>],
    ) -> Result<sv::ir::Expr, sv::AnalyzerError> {
        use sv::ir::Expr;
        if self.kernel.is_some() {
            self.activation.process_control = true;
            self.activation.forked = true;
        } else if !self.can_request() {
            // A function unit makes the requests by suspending (see
            // `out_of_line`); a blocking one retries when it continues.
            return Err(unsupported("mailbox method outside a process kernel"));
        }
        let layout = |arg: &Option<Expr>| match arg {
            Some(Expr::Literal(literal)) => literal
                .strip_prefix("64'd")
                .and_then(|value| value.parse::<u64>().ok())
                .ok_or_else(|| unsupported("mailbox message layout")),
            _ => Err(unsupported("mailbox message layout")),
        };
        let value = |id, width, value_kind| HostRequestValue {
            id,
            width,
            signed: false,
            is_string: false,
            value_kind,
            float_precision: None,
        };
        let mut values = Vec::new();
        let mut results = Vec::new();
        let (status_id, status) = self.m.temp("mailbox_status", 32, true, false);
        let mut destination = None;
        if op == ProcessOp::MailboxNew {
            let bound = args[0]
                .as_ref()
                .ok_or_else(|| unsupported("missing mailbox bound"))?;
            // The bound is an `int` formal (IEEE 1800-2023 15.4.1).
            let bound = self.hoist(bound)?;
            let bound = self.int_formal(bound);
            let (bound, _) = self.host_hidden("mailbox_bound", &bound, 32, true, false)?;
            values.push(value(bound, 32, ValueKind::Bits));
            let parameter = self.constant64(layout(&args[1])?);
            let (id, _) = self.m.temp("mailbox_layout", 64, false, false);
            self.store(id, SIROffset::Static(0), 64, parameter);
            values.push(value(id, 64, ValueKind::Bits));
            self.m.variables.get_mut(&status_id).unwrap().value_kind = ValueKind::ObjRef;
            results.push(value(status_id, 32, ValueKind::ObjRef));
        } else {
            let mailbox = args[0]
                .as_ref()
                .ok_or_else(|| unsupported("missing mailbox"))?;
            let (mailbox, _) = self.host_hidden("mailbox", mailbox, 32, false, false)?;
            self.m.variables.get_mut(&mailbox).unwrap().value_kind = ValueKind::ObjRef;
            values.push(value(mailbox, 32, ValueKind::ObjRef));
            results.push(HostRequestValue {
                signed: true,
                ..value(status_id, 32, ValueKind::Bits)
            });
            if op != ProcessOp::MailboxNum {
                let layout = layout(&args[2])?;
                let width = (layout & 127) as usize;
                let four_state = layout & 128 == 0 && self.m.four_state;
                let kind = match (layout >> 8) & 3 {
                    1 => ValueKind::StrRef,
                    2 => ValueKind::ObjRef,
                    _ => ValueKind::Bits,
                };
                let message = args[1]
                    .as_ref()
                    .ok_or_else(|| unsupported("missing mailbox message"))?;
                if matches!(op, ProcessOp::MailboxPut | ProcessOp::MailboxTryPut) {
                    // An integral message is assigned to the message type,
                    // extended as its own signedness says.
                    let message = match kind {
                        ValueKind::Bits => Expr::Resize {
                            expr: Box::new(message.clone()),
                            width,
                            signed: self.expr_signed(message),
                        },
                        _ => message.clone(),
                    };
                    let (id, _) =
                        self.host_hidden("mailbox_message", &message, width, false, four_state)?;
                    // Keep a handle in a waiting message alive.
                    self.m.variables.get_mut(&id).unwrap().value_kind = kind;
                    values.push(value(id, width, kind));
                } else {
                    let signed = matches!(args.get(3), Some(Some(Expr::Literal(signed))) if signed == "1'd1");
                    let (id, name) = self.m.temp("mailbox_message", width, signed, four_state);
                    self.m.variables.get_mut(&id).unwrap().value_kind = kind;
                    results.push(value(id, width, kind));
                    let (message, message_value) = mailbox_target(message, Expr::Ident(name));
                    destination = Some(
                        if let Some((object, fields)) = mailbox_properties(message) {
                            // The receiver belongs to this call, even if the process
                            // waits and the handle variable changes before it wakes.
                            Destination::Properties {
                                object: self.capture_handle(object)?,
                                fields,
                                message: message_value,
                            }
                        } else {
                            let (lvalues, _, guards) = self.capture_system_actual(message)?;
                            Destination::Variable(Box::new(lvalues), message_value, guards)
                        },
                    );
                }
            }
        }
        let index = self
            .sites
            .host_request
            .iter()
            .filter(|s| s.kind == HostRequestKind::Process)
            .count() as u32;
        self.sites.host_request.push(HostRequestSite {
            process: celox_design::SiteProcess::own(0),
            kind: HostRequestKind::Process,
            operation: op as u32,
            args: values,
            results,
            strings: Vec::new(),
            scope: None,
            home: None,
        });
        let blocking = matches!(
            op,
            ProcessOp::MailboxPut | ProcessOp::MailboxGet | ProcessOp::MailboxPeek
        );
        let retry = self.b.new_block();
        self.jump(retry);
        self.b.switch_to_block(retry);
        self.request_host(HostRequestKind::Process, index)?;
        if let Some(kernel) = self.kernel.as_ref() {
            self.sites
                .locations
                .request(op, kernel.resume_count() - 1, index);
        }
        let success = Expr::Binary {
            left: Box::new(Expr::Ident(status.clone())),
            op: sv::ir::BinaryOp::Gt,
            right: Box::new(Expr::Literal("32'sd0".into())),
        };
        if blocking {
            let (done, _) = self.eval_truth(&success)?;
            let next = self.b.new_block();
            self.b.seal_block(SIRTerminator::Branch {
                cond: done,
                true_block: (next, Vec::new()),
                false_block: (retry, Vec::new()),
            });
            self.b.switch_to_block(next);
        }
        if let Some(destination) = destination {
            let (received, _) = self.eval_truth(&success)?;
            let write = self.b.new_block();
            let join = self.b.new_block();
            self.b.seal_block(SIRTerminator::Branch {
                cond: received,
                true_block: (write, Vec::new()),
                false_block: (join, Vec::new()),
            });
            self.b.switch_to_block(write);
            match destination {
                Destination::Variable(lvalues, message, guards) => {
                    self.check_tagged_guards(&guards)?;
                    self.write_system_actual(&lvalues, &message)?;
                }
                Destination::Properties {
                    object,
                    fields,
                    message,
                } => {
                    // Unbox once. The first leaf of an unpacked structure
                    // occupies the most significant bits of its flat value.
                    let message = self.hoist(&message)?;
                    let mut lsb = fields
                        .iter()
                        .map(|field| field.width as usize)
                        .sum::<usize>();
                    let single = fields.len() == 1;
                    for field in fields {
                        let width = field.width as usize;
                        lsb -= width;
                        let value = if single {
                            message.clone()
                        } else {
                            Expr::Select {
                                expr: Box::new(message.clone()),
                                msb: sv::ir::ConstExpr::Literal((lsb + width - 1).to_string()),
                                lsb: sv::ir::ConstExpr::Literal(lsb.to_string()),
                                signed: false,
                            }
                        };
                        self.eval(
                            &Expr::Call {
                                callee: sv::ir::Callee::Object(Box::new(sv::ir::ObjectOp::Store(
                                    field,
                                ))),
                                args: vec![Some(object.clone()), Some(value)],
                                arg_order: Vec::new(),
                            },
                            None,
                        )?;
                    }
                }
            }
            self.jump(join);
            self.b.switch_to_block(join);
        }
        Ok(Expr::Ident(status))
    }
}

/// Where a mailbox method copies a message out to.
enum Destination {
    /// Variables, as an output actual of a system function: the parts, the
    /// message and the guards of tagged members.
    Variable(Box<SystemActual>, sv::ir::Expr, Vec<sv::ir::Expr>),
    /// A class property or the leaf properties of an unpacked structure.
    Properties {
        object: sv::ir::Expr,
        fields: Vec<sv::ir::ObjectField>,
        message: sv::ir::Expr,
    },
}

fn unary_object(expr: &sv::ir::Expr) -> Option<(&sv::ir::ObjectOp, &sv::ir::Expr)> {
    let sv::ir::Expr::Call {
        callee: sv::ir::Callee::Object(op),
        args,
        ..
    } = expr
    else {
        return None;
    };
    let [Some(arg)] = args.as_slice() else {
        return None;
    };
    Some((op, arg))
}

/// The destination to capture before a mailbox request and the value to
/// assign only when it succeeds.
fn mailbox_target(message: &sv::ir::Expr, value: sv::ir::Expr) -> (&sv::ir::Expr, sv::ir::Expr) {
    use sv::ir::{Callee, Expr, ObjectOp};
    let Some((ObjectOp::Box(record), target)) = unary_object(message) else {
        return (message, value);
    };
    // A container element holds the same immutable record as the mailbox.
    // Capture the underlying element and copy the record handle directly.
    if let Some((ObjectOp::Unbox(element_record), element)) = unary_object(target)
        && record == element_record
    {
        return (element, value);
    }
    (
        target,
        Expr::Call {
            callee: Callee::Object(Box::new(ObjectOp::Unbox(record.clone()))),
            args: vec![Some(value)],
            arg_order: Vec::new(),
        },
    )
}

/// The analyzer represents an unpacked structure property as a concatenation
/// of reads of its leaves, all through the same receiver.
fn mailbox_properties(message: &sv::ir::Expr) -> Option<(&sv::ir::Expr, Vec<sv::ir::ObjectField>)> {
    use sv::ir::{Expr, ObjectOp};
    fn property(expr: &Expr) -> Option<(&Expr, sv::ir::ObjectField)> {
        let (ObjectOp::Load(field), object) = unary_object(expr)? else {
            return None;
        };
        Some((object, *field))
    }
    let parts = match message {
        Expr::Concat(parts) => parts.as_slice(),
        _ => std::slice::from_ref(message),
    };
    let (first, rest) = parts.split_first()?;
    let (object, first) = property(first)?;
    let mut fields = vec![first];
    for part in rest {
        let (receiver, field) = property(part)?;
        if receiver != object {
            return None;
        }
        fields.push(field);
    }
    Some((object, fields))
}

/// The scheduler writes a full word, but `triggered` occupies one bit
/// in the surrounding expression (IEEE 1800-2023 15.5.3).
pub(in crate::lowering) fn result_expression(op: ProcessOp, result: sv::ir::Expr) -> sv::ir::Expr {
    if op == ProcessOp::Triggered {
        sv::ir::Expr::Resize {
            expr: Box::new(result),
            width: 1,
            signed: false,
        }
    } else {
        result
    }
}

/// Whether `op` is a method of a process handle, its first argument (IEEE
/// 1800-2023 9.7).
pub(in crate::lowering) fn is_process_method(op: ProcessOp) -> bool {
    matches!(
        op,
        ProcessOp::Status
            | ProcessOp::Kill
            | ProcessOp::Await
            | ProcessOp::Suspend
            | ProcessOp::Resume
            | ProcessOp::Srandom
            | ProcessOp::GetRandstate
            | ProcessOp::SetRandstate
    )
}
