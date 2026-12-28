//! Private argument and result cells shared by resumable host requests.
use super::*;
use celox_design::{HostRequestKind, HostRequestSite, HostRequestValue, SiteProcess, ValueKind};
use celox_frontend_core::direct::{ContainerMethod, ObjectMethod};
use sv::ir::{Callee, Expr as SourceExpr, ObjectOp};
use sv::system_functions::ScanByteArray;

pub(super) fn cell(
    plan: &mut Plan,
    process: &mut Process,
    name: &str,
    value: &Expr,
    kind: ValueKind,
) -> Option<(HostRequestValue<usize>, Expr)> {
    let (id, read) = control::slot(plan, value, name)?;
    process.frame.as_mut()?.private.push(id);
    let meta = &mut plan.variables[id].metadata;
    meta.value_kind = kind;
    meta.is_4state = kind == ValueKind::Bits;
    Some((
        HostRequestValue {
            id,
            width: value.width,
            signed: value.signed,
            value_kind: kind,
            float_precision: None,
            is_string: false,
        },
        read,
    ))
}

pub(super) fn issue(process: &mut Process, request: HostRequestSite<usize>) -> Option<()> {
    let frame = process.frame.as_mut()?;
    let kind = request.kind;
    let index = frame.requests.iter().filter(|r| r.kind == kind).count();
    process
        .actions
        .push(Action::Host(kind.encode(index.try_into().ok()?)));
    frame.requests.push(request);
    Some(())
}

pub(super) fn call(
    process: &mut Process,
    kind: HostRequestKind,
    operation: u32,
    args: Vec<HostRequestValue<usize>>,
    results: Vec<HostRequestValue<usize>>,
    strings: Vec<String>,
) -> Option<()> {
    issue(
        process,
        HostRequestSite {
            process: SiteProcess::own(0),
            kind,
            operation,
            args,
            results,
            strings,
            scope: None,
            home: None,
        },
    )
}

/// The output of a mailbox is sized by its message type. Text and
/// scanning operations use the shape of the destination itself.
pub(super) struct Message {
    pub width: usize,
    pub signed: bool,
    pub kind: ValueKind,
    pub four_state: bool,
}

fn capture_owner(
    plan: &mut Plan,
    process: &mut Process,
    args: &mut [Expr],
    slots: Option<&mut Vec<SourceVarId>>,
) -> Option<()> {
    let owner = args.first_mut()?;
    let (param, read) = cell(plan, process, "host_owner", owner, ValueKind::ObjRef)?;
    process
        .actions
        .push(Action::Assign(param.id, std::mem::replace(owner, read)));
    if let Some(slots) = slots {
        slots.push(plan.variables[param.id].id);
    }
    Some(())
}

/// Capture the owner and keys from the inside out. A reader of a
/// mailbox must bind every variable-size element, including an outer
/// row that can move or disappear while the caller is blocked.
fn capture_element(
    plan: &mut Plan,
    process: &mut Process,
    source: &SourceExpr,
    place: &mut Expr,
    by_ref: bool,
    counter: Option<&Expr>,
    mut slots: Option<&mut Vec<SourceVarId>>,
) -> Option<()> {
    let SourceExpr::Call {
        callee: Callee::Object(op),
        args: source_args,
        ..
    } = source
    else {
        return None;
    };
    let ObjectOp::Container {
        op: sv::ir::ContainerOp::Get,
        layout: source,
    } = op.as_ref()
    else {
        return None;
    };
    let Op::Container(ContainerMethod::Element { fixed_row }, layout, args) = &mut place.op else {
        return None;
    };
    let [receiver, key, ..] = args.as_mut_slice() else {
        return None;
    };
    match &mut receiver.op {
        Op::Read(slot) if plan.variables[*slot].var_kind != VariableKind::Input => {}
        Op::Object(method, fields) if matches!(**method, ObjectMethod::Load(_)) => {
            capture_owner(plan, process, fields, slots.as_deref_mut())?;
        }
        Op::Container(ContainerMethod::Element { .. }, ..) => {
            capture_element(
                plan,
                process,
                source_args.first()?.as_ref()?,
                receiver,
                by_ref,
                counter,
                slots.as_deref_mut(),
            )?;
        }
        Op::Container(ContainerMethod::Reference, ..) => {}
        _ => return None,
    }
    if let Op::Container(ContainerMethod::QueueIndex, _, parts) = &mut key.op {
        // The detached key is evaluated outside its element read. Its
        // receiver now contains just captured owners and outer indices.
        parts.push(receiver.clone());
    }
    capture_key(plan, process, source, *layout, key, slots.as_deref_mut())?;
    if by_ref && !*fixed_row {
        let bound = Expr {
            width: 32,
            signed: false,
            op: Op::Container(
                ContainerMethod::Capture,
                *layout,
                vec![receiver.clone(), key.clone()],
            ),
        };
        let (handle, read) = cell(plan, process, "mailbox_element", &bound, ValueKind::ObjRef)?;
        process.actions.push(Action::Assign(handle.id, bound));
        if let Some(slots) = slots {
            slots.push(plan.variables[handle.id].id);
        }
        let mut operands = vec![receiver.clone(), read];
        operands.extend(counter.cloned());
        place.op = Op::Container(ContainerMethod::Reference, *layout, operands);
    }
    Some(())
}

fn capture_key(
    plan: &mut Plan,
    process: &mut Process,
    source: &sv::ir::ContainerLayout,
    layout: u64,
    key: &mut Expr,
    slots: Option<&mut Vec<SourceVarId>>,
) -> Option<()> {
    if let Some(slots) = slots {
        // The compiled request keeps the declared index, before the heap
        // extends it to a word or encodes it as a byte string. Carry the
        // same bits across promotion, including for constant indices.
        use sv::ir::ContainerKind::Associative;
        let kind = match source.kind {
            Associative { string: true, .. } => ValueKind::StrRef,
            Associative { object: true, .. } => ValueKind::ObjRef,
            _ => ValueKind::Bits,
        };
        let key = match key {
            Expr {
                op: Op::Container(ContainerMethod::IntegralKey { .. }, _, parts),
                ..
            } => parts.first_mut()?,
            key => key,
        };
        let (width, signed) = ff::containers::key_context(source.kind, sv::ir::ContainerOp::Get)
            .unwrap_or((key.width, key.signed));
        let value = direct::resize(key.clone(), width, signed);
        let (slot, read) = cell(plan, process, "mailbox_key", &value, kind)?;
        slots.push(plan.variables[slot.id].id);
        process.actions.push(Action::Assign(slot.id, value));
        *key = direct::resize(read, key.width, key.signed);
        return Some(());
    }
    detached::capture(plan, process, key)?;
    // Keep a computed handle live across a blocking request. Encoded
    // integral keys also carry a mask when their index is unknown.
    if let Op::Read(id) = key.op {
        use sv::ir::ContainerKind::Associative;
        let meta = &mut plan.variables[id].metadata;
        if layout & celox_heap::containers::WIDE_KEY != 0
            || matches!(source.kind, Associative { string: true, .. })
        {
            meta.value_kind = ValueKind::StrRef;
        } else if matches!(source.kind, Associative { object: true, .. }) {
            meta.value_kind = ValueKind::ObjRef;
        }
    }
    Some(())
}

/// Resolve the writable receiver and its indices before a host call
/// that may block. Commit the write only if the operation succeeds.
pub(super) fn destination(
    plan: &mut Plan,
    context: &mut Context<'_>,
    process: &mut Process,
    arg: &SourceExpr,
    message: Option<Message>,
) -> Option<(HostRequestValue<usize>, DirectStmt)> {
    capture_destination(plan, context, process, arg, message, false, None)
}

pub(super) fn capture_destination(
    plan: &mut Plan,
    context: &mut Context<'_>,
    process: &mut Process,
    arg: &SourceExpr,
    message: Option<Message>,
    by_ref: bool,
    slots: Option<&mut Vec<SourceVarId>>,
) -> Option<(HostRequestValue<usize>, DirectStmt)> {
    let (target, array) = match arg {
        SourceExpr::Call {
            callee: Callee::Object(op),
            args,
            ..
        } if let ObjectOp::ScanByteArray(kind) = op.as_ref() => {
            (args.first()?.as_ref()?, Some(kind))
        }
        _ => (arg, None),
    };
    // Real array elements are read through a bit conversion. The
    // mailbox already transfers their IEEE payload. Capture the place
    // inside the conversion and keep the precision for the result.
    let message_precision = message.as_ref().and_then(|_| context.precision(target));
    let target = if message.is_some() {
        ff::element_place(target)
    } else {
        target
    };
    let (target, boxed) = if by_ref {
        ff::process::record_element(target)
    } else {
        (target, None)
    };
    // Capture the owner once. A selected property is merged with
    // the current field on return, after earlier scan destinations.
    let mut slice = None;
    let target = if let SourceExpr::Select { expr, msb, lsb, .. } = target
        && matches!(expr.as_ref(),SourceExpr::Call{callee:Callee::Object(op),..} if matches!(op.as_ref(),ObjectOp::Load(_)))
    {
        let low = usize::try_from(context.constant(lsb)?).ok()?;
        let high = usize::try_from(context.constant(msb)?).ok()?;
        slice = Some((low, high.checked_sub(low)?.checked_add(1)?));
        expr.as_ref()
    } else {
        target
    };
    // An index function can itself issue a request. Capture its
    // result without replacing a writable container with a copy.
    let mut staged;
    let target = if matches!(
        target,
        SourceExpr::Call {
            callee: Callee::Object(_),
            ..
        }
    ) && requests::host_expression(context, target)
    {
        staged = target.clone();
        requests::capture_receiver(plan, context, process, &mut staged)?;
        &staged
    } else {
        target
    };
    let mut property = None;
    let mut reference = None;
    let mut element_load = None;
    let mut element = None;
    let mut variable = None;
    let width = if let SourceExpr::Call {
        callee: Callee::Object(op),
        args,
        ..
    } = target
        && matches!(
            op.as_ref(),
            ObjectOp::Container {
                op: sv::ir::ContainerOp::RefValue,
                ..
            }
        ) {
        let place = context.object(op, args)?;
        let width = place.width;
        reference = Some(place);
        width
    } else if let SourceExpr::Call {
        callee: Callee::Object(op),
        args,
        ..
    } = target
        && matches!(op.as_ref(), ObjectOp::Load(_))
    {
        let value = context.object(op, args)?;
        let Op::Object(method, mut args) = value.op else {
            return None;
        };
        let ObjectMethod::Load(field) = *method else {
            return None;
        };
        capture_owner(plan, process, &mut args, slots)?;
        property = Some((field, args));
        slice.map_or(value.width, |(_, n)| n)
    } else if let SourceExpr::Call {
        callee: Callee::Object(op),
        args,
        ..
    } = target
        && matches!(
            op.as_ref(),
            ObjectOp::Container {
                op: sv::ir::ContainerOp::Get,
                ..
            }
        )
    {
        let mut place = context.object(op, args)?;
        if by_ref {
            context.container_receiver(&place, target)?;
        }
        capture_element(
            plan,
            process,
            target,
            &mut place,
            by_ref,
            context.cell_counter(),
            slots,
        )?;
        let width = place.width;
        if boxed.as_ref().is_some_and(|e| e.is_member())
            && matches!(place.op, Op::Container(ContainerMethod::Element { .. }, ..))
        {
            element_load = Some(place.clone());
        }
        match place.op {
            Op::Container(ContainerMethod::Reference, ..) => reference = Some(place),
            Op::Container(ContainerMethod::Element { .. }, layout, mut args) => {
                args.truncate(2);
                element = Some((layout, args, context.cell_counter().cloned()));
            }
            _ => return None,
        }
        width
    } else {
        // Checked union members require checking the tag again on copy-out.

        let mut parts = procedural::lvalue_from_expr(target)?;
        let [lhs] = parts.as_mut_slice() else {
            return None;
        };
        positions::write(plan, context, process, lhs)?;
        let width = context.target_width(lhs)?;
        variable = Some(lhs.clone());
        width
    };
    let mut kind = if matches!(array, Some(ScanByteArray::Sequence { .. })) {
        ValueKind::ObjRef
    } else if context.is_string(target) {
        ValueKind::StrRef
    } else {
        ValueKind::Bits
    };
    let mut shape = control::integer(width, 0);
    if let Some(msg) = &message {
        shape.width = msg.width;
        shape.signed = msg.signed;
        kind = msg.kind;
    }
    let (mut output, mut value) = cell(plan, process, "host_value", &shape, kind)?;
    let mut read_record = None;
    if let Some(msg) = message {
        plan.variables[output.id].metadata.is_4state = msg.four_state;
        output.signed = false;
        value = if let Some(record) = boxed {
            let raw = context.temporary(plan, value, None)?;
            let current = if record.is_member() {
                let load = reference.as_ref().or(element_load.as_ref())?;
                let (slot, read) = cell(
                    plan,
                    process,
                    "mailbox_element_value",
                    load,
                    ValueKind::ObjRef,
                )?;
                // This read belongs to the conditional copy-out, after the wait.
                read_record = Some(DirectStmt::Assign(slot.id, load.clone()));
                Some(context.temporary(plan, read, None)?)
            } else {
                None
            };
            context.expr(&record.updated(current, raw, msg.signed)?, Some(32))?
        } else {
            direct::resize(value, width, msg.signed)
        };
    }
    output.is_string = matches!(array, Some(ScanByteArray::Fixed { .. }));
    output.float_precision = context.precision(target).or(message_precision);
    if output.float_precision.is_some() {
        plan.variables[output.id].metadata.is_4state = false;
    }
    if let Some(ScanByteArray::Sequence { layout, size }) = array {
        let (method, args) = if let Some(count) = size {
            let n = Expr {
                width: 64,
                signed: false,
                op: Op::Const((*count).into(), BigUint::default()),
            };
            (
                ContainerMethod::Call(celox_heap::containers::NEW),
                vec![n, value],
            )
        } else {
            (ContainerMethod::Convert, vec![value])
        };
        value = Expr {
            width,
            signed: false,
            op: Op::Container(
                method,
                ff::containers::parameter(layout, context.four_state),
                args,
            ),
        };
    }
    let write = if let Some(place) = reference {
        DirectStmt::Eval(Expr {
            width: 32,
            signed: false,
            op: Op::Container(ContainerMethod::StoreReference, 0, vec![place, value]),
        })
    } else if let Some((field, mut args)) = property {
        if let Some((start, bits)) = slice {
            let full = field.width;
            let end = start.checked_add(bits)?;
            if end > full {
                return None;
            }
            let old = Expr {
                width: full,
                signed: false,
                op: Op::Object(Box::new(ObjectMethod::Load(field)), args.clone()),
            };
            let part = |offset, width| Expr {
                width,
                signed: false,
                op: Op::Select(Box::new(old.clone()), offset),
            };
            let mut parts = Vec::new();
            if end < full {
                parts.push(part(end, full - end));
            }
            parts.push(value);
            if start > 0 {
                parts.push(part(0, start));
            }
            value = Expr {
                width: full,
                signed: false,
                op: Op::Concat(parts),
            };
        }
        args.insert(1, value);
        DirectStmt::Eval(Expr {
            width: 32,
            signed: false,
            op: Op::Object(Box::new(ObjectMethod::Store(field)), args),
        })
    } else if let Some((layout, mut args, counter)) = element {
        args.push(value);
        args.extend(counter);
        DirectStmt::Eval(Expr {
            width: 32,
            signed: false,
            op: Op::Container(
                ContainerMethod::Update {
                    opcode: celox_heap::containers::SET,
                    back: false,
                    pop: false,
                },
                layout,
                args,
            ),
        })
    } else {
        context.write_selected(&variable?, value, Driver::Comb, |e| {
            detached::capture(plan, process, e)
        })?
    };
    let write = if procedural::tagged_actual_guards(target).is_empty() {
        write
    } else {
        DirectStmt::Block(vec![DirectStmt::Eval(context.expr(target, None)?), write])
    };
    let write = match read_record {
        Some(read) => DirectStmt::Block(vec![read, write]),
        None => write,
    };
    Some((output, write))
}
