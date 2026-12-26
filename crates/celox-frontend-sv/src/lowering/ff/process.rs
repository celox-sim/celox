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
                    | ProcessOp::WatchBlock
                    | ProcessOp::DisableBlock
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
                let width = if op == ProcessOp::TriggerNonblocking && index == 1
                    || matches!(op, ProcessOp::WatchBlock | ProcessOp::DisableBlock)
                {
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

    /// A mailbox method (IEEE 1800-2023 15.4). A blocking method that
    /// cannot complete parks the process and is called again when it wakes.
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
        let mut strings = Vec::new();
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
                let MailboxPayload {
                    width,
                    signed,
                    four_state,
                    kind,
                    float,
                    tag,
                } = mailbox_payload(args, self.m.four_state)
                    .ok_or_else(|| unsupported("mailbox message type"))?;
                strings.extend(tag.map(str::to_owned));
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
                    let (id, name) = self.m.temp("mailbox_message", width, signed, four_state);
                    // A mailbox transports a real as its IEEE bits. Mark
                    // its precision before assigning to the destination.
                    let slot = self.m.variables.get_mut(&id).unwrap();
                    slot.value_kind = kind;
                    slot.float = float;
                    results.push(value(id, width, kind));
                    let (message, conversion) = mailbox_target(message);
                    let message_value = mailbox_value(conversion, Expr::Ident(name), width);
                    destination = Some(
                        if let Some(properties) = mailbox_properties(message, args) {
                            Destination::Properties {
                                fields: properties.capture(|index, object| {
                                    let owner = self.capture_handle(object)?;
                                    if let Expr::Ident(name) = &owner
                                        && self.fork_box(object).is_none()
                                        && let Some(id) = self.m.id(name)
                                    {
                                        self.sites.locations.mailbox_owner(op, index, id);
                                    }
                                    Ok::<_, sv::AnalyzerError>(owner)
                                })?,
                                message: message_value,
                                signed,
                            }
                        } else {
                            let saved =
                                std::mem::replace(&mut self.activation.frame_positions, true);
                            let target = mailbox_indices(message, |index| {
                                let index = self.hoist_const(index, &mut Vec::new())?;
                                self.freeze_const(&index, &mut HashMap::default())
                            })
                            .and_then(|target| self.capture_system_actual(&target));
                            self.activation.frame_positions = saved;
                            let (lvalues, _, guards) = target?;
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
            strings,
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
            // A disabled activation must not retry the request or commit
            // a result to the destination after its wait was cancelled.
            self.check_disabled_blocks()?;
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
                    fields,
                    message,
                    signed,
                } => {
                    // Unbox once. The first leaf of an unpacked structure
                    // occupies the most significant bits of its flat value.
                    let message = self.hoist(&message)?;
                    for store in mailbox_stores(fields, message, signed) {
                        self.eval(&store, None)?;
                    }
                }
            }
            self.jump(join);
            self.b.switch_to_block(join);
        }
        Ok(Expr::Ident(status))
    }
}

/// The shape of the message slot is shared by direct processes and
/// process kernels. Boxed messages carry a tag, empty when statically typed.
pub(in crate::lowering) struct MailboxPayload<'a> {
    pub width: usize,
    pub signed: bool,
    pub kind: ValueKind,
    pub four_state: bool,
    pub float: Option<celox_sir::FloatPrecision>,
    pub tag: Option<&'a str>,
}

pub(in crate::lowering) fn mailbox_payload(
    args: &[Option<sv::ir::Expr>],
    four_state: bool,
) -> Option<MailboxPayload<'_>> {
    let literal = |index: usize| match args.get(index)?.as_ref()? {
        sv::ir::Expr::Literal(text) => Some(text.as_str()),
        _ => None,
    };
    let width = literal(2)?.strip_prefix("32'd")?.parse().ok()?;
    let signed = literal(3)? == "1'd1";
    use celox_sir::FloatPrecision;
    let (kind, four_state, float) = match literal(5)? {
        "2'd0" => (ValueKind::Bits, four_state, None),
        "2'd1" => (ValueKind::Bits, false, None),
        "2'd2" => (ValueKind::StrRef, false, None),
        "2'd3" => (ValueKind::ObjRef, false, None),
        "3'd4" => (ValueKind::Bits, false, Some(FloatPrecision::F64)),
        "3'd5" => (ValueKind::Bits, false, Some(FloatPrecision::F32)),
        _ => return None,
    };
    let tag = match args.len() {
        6 => None,
        7 => Some(literal(6)?.strip_prefix('"')?.strip_suffix('"')?),
        _ => return None,
    };
    Some(MailboxPayload {
        width,
        signed,
        kind,
        four_state,
        float,
        tag,
    })
}

/// Where a mailbox method copies a message out to.
enum Destination {
    /// Variables, as an output actual of a system function: the parts, the
    /// message and the guards of tagged members.
    Variable(Box<SystemActual>, sv::ir::Expr, Vec<sv::ir::Expr>),
    /// A class property or the leaf properties of an unpacked structure.
    Properties {
        fields: CapturedProperties,
        message: sv::ir::Expr,
        signed: bool,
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

/// Conversion from the host slot to the destination on a successful
/// get or peek. An ordinary fixed array already uses the slot's bit layout.
#[derive(Clone, Copy)]
pub(in crate::lowering) enum MailboxConversion<'a> {
    Record(&'a sv::system_functions::Record),
    FixedArray {
        layout: &'a sv::ir::ContainerLayout,
        record: Option<&'a sv::system_functions::Record>,
    },
}

/// Peel the storage operation, leaving a destination whose receiver
/// and selectors can be captured before the mailbox request.
pub(in crate::lowering) fn mailbox_target(
    message: &sv::ir::Expr,
) -> (&sv::ir::Expr, Option<MailboxConversion<'_>>) {
    use sv::ir::{ContainerOp, ObjectOp};
    match unary_object(message) {
        Some((
            ObjectOp::Container {
                op: ContainerOp::Literal,
                layout,
            },
            element,
        )) => {
            let (target, record) = match unary_object(element) {
                Some((ObjectOp::Box(record), target)) => (target, Some(record)),
                _ => (element, None),
            };
            (
                target,
                Some(MailboxConversion::FixedArray { layout, record }),
            )
        }
        Some((ObjectOp::Box(record), target)) => {
            // A container element holds the same immutable record as the
            // mailbox. Copy that handle directly.
            if let Some((ObjectOp::Unbox(element_record), element)) = unary_object(target)
                && record == element_record
            {
                return (element, None);
            }
            (target, Some(MailboxConversion::Record(record)))
        }
        _ => (message, None),
    }
}

/// A checked member repeats the element index in its tag test and its
/// payload. Bind the index once per destination, leaving the tag and
/// payload themselves live across a blocking transfer.
pub(in crate::lowering) fn mailbox_indices<E>(
    target: &sv::ir::Expr,
    mut capture: impl FnMut(&sv::ir::ConstExpr) -> Result<sv::ir::ConstExpr, E>,
) -> Result<std::borrow::Cow<'_, sv::ir::Expr>, E> {
    use sv::ir::{Callee, Expr};
    if tagged_actual_guards(target).is_empty() {
        return Ok(std::borrow::Cow::Borrowed(target));
    }
    let mut bound = target.clone();
    let mut pending = vec![(&mut bound, false)];
    let mut copies = HashMap::default();
    while let Some((expr, checked)) = pending.pop() {
        match expr {
            Expr::Concat(parts) => pending.extend(parts.iter_mut().rev().map(|p| (p, checked))),
            Expr::Resize { expr, .. } | Expr::Unary { expr, .. } => pending.push((expr, checked)),
            Expr::Call {
                callee: Callee::Checked { .. },
                args,
                ..
            } => {
                // A second destination may call the same selector again.
                // Nested checks of one member share a single evaluation.
                if !checked {
                    copies.clear();
                }
                pending.extend(args.iter_mut().rev().flatten().map(|a| (a, true)));
            }
            Expr::Binary { left, right, .. } if checked => {
                pending.push((right, true));
                pending.push((left, true));
            }
            Expr::Select { expr, lsb, msb, .. } => {
                if checked {
                    bind_position(lsb, &mut copies, &mut capture)?;
                    bind_position(msb, &mut copies, &mut capture)?;
                }
                pending.push((expr, checked));
            }
            _ => {}
        }
    }
    Ok(std::borrow::Cow::Owned(bound))
}

/// Keep the layout arithmetic intact so the high and low bounds still
/// describe a fixed width. Only their run-time inputs need a temporary.
fn bind_position<E>(
    position: &mut sv::ir::ConstExpr,
    copies: &mut HashMap<sv::ir::ConstExpr, sv::ir::ConstExpr>,
    capture: &mut impl FnMut(&sv::ir::ConstExpr) -> Result<sv::ir::ConstExpr, E>,
) -> Result<(), E> {
    use sv::ir::ConstExpr::*;
    let mut result = Ok(());
    position.rewrite(&mut |node| {
        if !matches!(
            node,
            Ident(_) | Function { .. } | Select { .. } | SelectRange { .. }
        ) {
            return false;
        }
        if let Some(copy) = copies.get(node) {
            *node = copy.clone();
        } else if result.is_ok() {
            match capture(node) {
                Ok(copy) => {
                    copies.insert(node.clone(), copy.clone());
                    *node = copy;
                }
                Err(e) => result = Err(e),
            }
        }
        true
    });
    result
}

pub(in crate::lowering) fn mailbox_value(
    conversion: Option<MailboxConversion<'_>>,
    value: sv::ir::Expr,
    width: usize,
) -> sv::ir::Expr {
    use sv::ir::{Callee, ConstExpr, ContainerOp, Expr, ObjectOp};
    let call = |op, args| Expr::Call {
        callee: Callee::Object(Box::new(op)),
        args,
        arg_order: Vec::new(),
    };
    match conversion {
        None => value,
        Some(MailboxConversion::Record(record)) => {
            call(ObjectOp::Unbox(record.clone()), vec![Some(value)])
        }
        Some(MailboxConversion::FixedArray { layout, record }) => {
            // The first declared element occupies the low bits of a
            // fixed array. Wide elements have a record of their own.
            let bits = record.map_or(layout.width as usize, |r| r.width());
            let elements = (0..width)
                .step_by(bits)
                .map(|lsb| {
                    let element = Expr::Select {
                        expr: Box::new(value.clone()),
                        lsb: ConstExpr::Literal(lsb.to_string()),
                        msb: ConstExpr::Literal((lsb + bits - 1).to_string()),
                        signed: layout.signed,
                    };
                    Some(match record {
                        Some(record) => call(ObjectOp::Box(record.clone()), vec![Some(element)]),
                        None => element,
                    })
                })
                .collect();
            call(
                ObjectOp::Container {
                    op: ContainerOp::Literal,
                    layout: layout.clone(),
                },
                elements,
            )
        }
    }
}

type CapturedProperties = Vec<(sv::ir::Expr, sv::ir::ObjectField)>;

/// Copy the already evaluated payload into the captured fields, most
/// significant field first. Size the entire value before taking slices.
pub(in crate::lowering) fn mailbox_stores(
    fields: CapturedProperties,
    message: sv::ir::Expr,
    signed: bool,
) -> impl Iterator<Item = sv::ir::Expr> {
    use sv::ir::{Callee, ConstExpr, Expr, ObjectOp};
    let mut lsb = fields
        .iter()
        .map(|(_, field)| field.width as usize)
        .sum::<usize>();
    let single = fields.len() == 1;
    let message = if single {
        message
    } else {
        Expr::Resize {
            expr: Box::new(message),
            width: lsb,
            signed,
        }
    };
    fields.into_iter().map(move |(object, field)| {
        let width = field.width as usize;
        lsb -= width;
        let value = if single {
            message.clone()
        } else {
            Expr::Select {
                expr: Box::new(message.clone()),
                msb: ConstExpr::Literal((lsb + width - 1).to_string()),
                lsb: ConstExpr::Literal(lsb.to_string()),
                signed: false,
            }
        };
        Expr::Call {
            callee: Callee::Object(Box::new(ObjectOp::Store(field))),
            args: vec![Some(object), Some(value)],
            arg_order: Vec::new(),
        }
    })
}

pub(in crate::lowering) struct MailboxProperties<'a> {
    first: (&'a sv::ir::Expr, sv::ir::ObjectField),
    rest: Vec<(&'a sv::ir::Expr, sv::ir::ObjectField)>,
    structure: bool,
}

impl MailboxProperties<'_> {
    /// Evaluate one receiver per source occurrence, before waiting. Only
    /// the expansion of a single structure property shares a receiver.
    pub(in crate::lowering) fn capture<E>(
        self,
        mut capture: impl FnMut(usize, &sv::ir::Expr) -> Result<sv::ir::Expr, E>,
    ) -> Result<CapturedProperties, E> {
        let (receiver, field) = self.first;
        let object = capture(0, receiver)?;
        let mut fields = Vec::with_capacity(1 + self.rest.len());
        fields.push((object.clone(), field));
        for (receiver, field) in self.rest {
            let owner = if self.structure {
                object.clone()
            } else {
                capture(fields.len(), receiver)?
            };
            fields.push((owner, field));
        }
        Ok(fields)
    }
}

pub(in crate::lowering) fn mailbox_properties<'a>(
    message: &'a sv::ir::Expr,
    args: &[Option<sv::ir::Expr>],
) -> Option<MailboxProperties<'a>> {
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
    Some(MailboxProperties {
        first: property(first)?,
        rest: rest.iter().map(property).collect::<Option<_>>()?,
        structure: matches!(args.get(4), Some(Some(Expr::Literal(v))) if v == "1'd1"),
    })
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
