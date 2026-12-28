//! Output and inout actuals of system functions and host requests: an actual
//! is captured before the call and written after it.

use super::*;

/// A real element is read through a precision-specific decode around its
/// heap access. Preserve the underlying location for output and inout arguments.
pub(in crate::lowering) fn element_place(expr: &sv::ir::Expr) -> &sv::ir::Expr {
    use sv::ir::{Callee, ContainerOp, Expr, ObjectOp};
    let Some((value, _)) = floating::decoded_element(expr) else {
        return expr;
    };
    let base = match value {
        Expr::Select { expr, .. } if super::process::record_member(expr).is_some() => return value,
        Expr::Select { expr, .. } => &**expr,
        _ => value,
    };
    let Expr::Call {
        callee: Callee::Object(op),
        ..
    } = base
    else {
        return expr;
    };
    match op.as_ref() {
        ObjectOp::Container {
            op: ContainerOp::Get,
            layout,
        } if layout.real => value,
        ObjectOp::Load(_) if matches!(value, Expr::Select { .. }) => value,
        _ => expr,
    }
}

/// Storage of a real array row marked by the analyzer for raw copy-out.
/// Variable rows are handled by floating::array_target.
pub(in crate::lowering) fn row_place(actual: &sv::ir::Expr) -> Option<&sv::ir::Expr> {
    use sv::ir::{Callee, Expr, ObjectOp};
    let Expr::Select { expr, .. } = actual else {
        return None;
    };
    let Expr::Concat(parts) = &**expr else {
        return None;
    };
    let [place] = parts.as_slice() else {
        return None;
    };
    match place {
        Expr::Call {
            callee: Callee::Object(op),
            ..
        } if matches!(op.as_ref(), ObjectOp::Load(_)) => Some(place),
        _ if super::process::record_member(place).is_some() => Some(place),
        _ => None,
    }
}

pub(in crate::lowering) fn into_element_place(value: sv::ir::Expr) -> sv::ir::Expr {
    let place = element_place(&value);
    if std::ptr::eq(place, &value) {
        value
    } else {
        place.clone()
    }
}

impl Ff<'_, '_> {
    pub(super) fn check_tagged_guards(
        &mut self,
        guards: &[sv::ir::Expr],
    ) -> Result<(), sv::AnalyzerError> {
        for guard in guards {
            self.system_task(
                sv::ir::SystemTask::Assert,
                &[
                    sv::ir::SystemTaskArg::Expr(guard.clone()),
                    sv::ir::SystemTaskArg::Str(
                        "tagged union member does not match the active tag".into(),
                    ),
                ],
                None,
                None,
            )?;
        }
        Ok(())
    }

    // A tagged member uses the same subscript in the tag and in
    // the payload. All arms of a virtual access share that subscript.
    fn freeze_checked_positions<'a>(
        &mut self,
        actuals: impl IntoIterator<Item = &'a mut sv::ir::Expr>,
    ) -> Result<(), sv::AnalyzerError> {
        let mut calls = Vec::new();
        let mut copies = HashMap::default();
        for actual in actuals {
            procedural::checked_positions(actual, |position, _| {
                let value = self.hoist_const(position, &mut calls)?;
                *position = self.freeze_const(&value, &mut copies)?;
                Ok::<_, sv::AnalyzerError>(())
            })?;
        }
        Ok(())
    }

    /// Keep the selected location and the tag check together, including
    /// across a context callback that changes the original index.
    pub(super) fn capture_scalar_actual(
        &mut self,
        expr: &sv::ir::Expr,
        input: bool,
    ) -> Result<(SystemActual, sv::ir::Expr, Vec<sv::ir::Expr>), sv::AnalyzerError> {
        use sv::ir::{Callee, Expr};
        let (expr, decode) = scalar_selection(expr);
        let saved = std::mem::replace(&mut self.activation.frame_positions, true);
        let capture = (|| {
            let mut bound = expr.clone();
            self.freeze_checked_positions([&mut bound])?;
            let mut value = &bound;
            while let Expr::Call {
                callee: Callee::Checked { .. },
                args,
                ..
            } = value
                && let [Some(_), Some(payload)] = args.as_slice()
            {
                value = payload;
            }
            if let Expr::Select { expr, .. } = value
                && let Expr::Select { expr: base, .. } = &**expr
                && matches!(
                    &**base,
                    Expr::Call {
                        callee: Callee::Object(_),
                        ..
                    }
                )
            {
                let width = self
                    .m
                    .comparison_width(expr, expr)
                    .ok_or_else(|| unsupported("DPI-C record member width"))?;
                return self.capture_dpi_member_actual(value, width, &tagged_actual_guards(&bound));
            }
            self.capture_system_actual(&bound)
        })();
        self.activation.frame_positions = saved;
        let (mut target, mut read, guards) = capture?;
        if let Some((callee, ty)) = decode {
            target.encoded = Some(ty);
            // Reading the captured address bypasses the expression's
            // two-state conversion. An invalid index may produce X in
            // the storage plane, even for a real field (7.4.5).
            let bits = Expr::Unary {
                op: sv::ir::UnaryOp::ToTwoState,
                expr: Box::new(read),
            };
            read = Expr::Call {
                callee: callee.clone(),
                args: vec![Some(bits)],
                arg_order: Vec::new(),
            };
        }
        // The captured record is loaded again at copy-out to preserve
        // any changes a callback made to its other fields.
        if input
            && let Some(place) = &target.place
            && !place.guards.is_empty()
        {
            self.assign(&sv::ir::LValue::Ident(place.local.clone()), &place.load)?;
            self.check_tagged_guards(&place.guards)?;
        }
        Ok((target, read, guards))
    }

    /// Capture an inout/output actual's reference before reading or writing
    /// it, including selectors changed by the call or by other selectors.
    /// A class property or a container element, or a select of one, is
    /// captured as its place: the object or container and the index are
    /// evaluated now, and the value is written through a local of its type
    /// (see [`SystemActual`]).
    pub(super) fn capture_system_actual(
        &mut self,
        expr: &sv::ir::Expr,
    ) -> Result<(SystemActual, sv::ir::Expr, Vec<sv::ir::Expr>), sv::AnalyzerError> {
        if let Some((handle, arms)) = expr.virtual_member_read() {
            return self.capture_virtual_actual(handle, arms);
        }
        self.capture_request_actual(expr, false, None)
    }

    /// Capture the instance id once, before a later argument or a
    /// callback can change the handle. The arms are the same member
    /// selection with a different base signal (25.9).
    fn capture_virtual_actual(
        &mut self,
        handle: sv::ir::Expr,
        mut arms: Vec<(sv::ir::Expr, sv::ir::Expr)>,
    ) -> Result<(SystemActual, sv::ir::Expr, Vec<sv::ir::Expr>), sv::AnalyzerError> {
        use sv::ir::{BinaryOp, Expr, LValue, SystemTask, SystemTaskArg};
        let invalid = || unsupported("virtual interface output selection");
        let (_, handle_name) = self.request_temp(
            "actual_interface",
            32,
            false,
            false,
            celox_design::ValueKind::Bits,
        )?;
        self.assign(&LValue::Ident(handle_name.clone()), &handle)?;
        let handle = Expr::Ident(handle_name);
        self.system_task(
            SystemTask::Assert,
            &[
                SystemTaskArg::Expr(handle.clone()),
                SystemTaskArg::Str(sv::ir::AccessCheck::VirtualInterface.message().into()),
            ],
            None,
            None,
        )?;
        self.freeze_checked_positions(arms.iter_mut().map(|(_, arm)| arm))?;
        let first = &arms.first().ok_or_else(invalid)?.1;
        let two_state = two_state_member(first);
        let parts = lvalue_from_expr(first).ok_or_else(invalid)?;
        let [part] = parts.as_slice() else {
            return Err(invalid());
        };
        let part = self.hoist_lvalue(part)?;
        let frozen = self.freeze_lvalue(part)?;
        let variable = self.m.var(self.m.id(frozen.name()).ok_or_else(invalid)?);
        let kind = if matches!(frozen, LValue::Ident(_)) {
            variable.value_kind
        } else {
            celox_design::ValueKind::Bits
        };
        let signed = self.expr_signed(first);
        let width = self.lvalue_width(&frozen)?;
        let float = floating::target_precision(variable, &frozen, width);
        let (id, name) = self.request_temp(
            "actual_member",
            width,
            signed,
            variable.is_4state && !two_state,
            kind,
        )?;
        self.m.variables.get_mut(&id).expect("a temporary").float = float;
        let proxy = LValue::Ident(name.clone());
        let mut guards = Vec::new();
        let mut targets = Vec::with_capacity(arms.len());
        for (id, arm) in arms {
            let condition = Expr::Binary {
                op: BinaryOp::Eq,
                left: Box::new(handle.clone()),
                right: Box::new(id),
            };
            let parts = lvalue_from_expr(&arm).ok_or_else(invalid)?;
            let [part] = parts.as_slice() else {
                return Err(invalid());
            };
            let mut destination = frozen.clone();
            let signal = part.name().to_owned();
            let read = match &mut destination {
                LValue::Ident(member) => {
                    *member = signal.clone();
                    Expr::Ident(signal)
                }
                LValue::Select { name, msb, lsb, .. } => {
                    *name = signal.clone();
                    Expr::Select {
                        expr: Box::new(Expr::Ident(signal)),
                        msb: msb.clone(),
                        lsb: lsb.clone(),
                        signed,
                    }
                }
            };
            let selected = self.eval_truth(&condition)?.0;
            let checks = tagged_actual_guards(&arm);
            self.when(selected, |this| {
                this.check_tagged_guards(&checks)?;
                this.assign(&proxy, &read)
            })?;
            // Recheck the current tag at copy-out. The receiver and
            // indices are frozen, but a callback may replace the union.
            guards.extend(checks.into_iter().map(|guard| Expr::Mux {
                condition: Box::new(condition.clone()),
                then_expr: Box::new(guard),
                else_expr: Box::new(Expr::Literal("1'b1".into())),
            }));
            targets.push((condition, destination));
        }
        let mut target = SystemActual::variables(vec![proxy]);
        target.two_state = two_state;
        target.virtual_targets = targets.into_boxed_slice();
        Ok((target, Expr::Ident(name), guards))
    }

    pub(super) fn capture_request_actual(
        &mut self,
        expr: &sv::ir::Expr,
        by_ref: bool,
        slots: Option<&mut Vec<SourceVarId>>,
    ) -> Result<(SystemActual, sv::ir::Expr, Vec<sv::ir::Expr>), sv::AnalyzerError> {
        use sv::ir::{Callee, Expr, LValue};
        // A place comes with the checks of the tags its selection crosses,
        // which its write applies as a variable's does.
        let mut place = expr;
        while let Expr::Call {
            callee: Callee::Checked { .. },
            args,
            ..
        } = place
            && let [Some(_), Some(value)] = args.as_slice()
        {
            place = value;
        }
        let frozen = slots.is_some();
        if let Some((actual, read)) =
            self.capture_place_actual(place, &tagged_actual_guards(expr), by_ref, slots)?
        {
            return Ok((actual, read, Vec::new()));
        }
        let parts =
            lvalue_from_expr(expr).ok_or_else(|| unsupported("integral output/inout actual"))?;
        let guards = tagged_actual_guards(expr);
        self.check_tagged_guards(&guards)?;
        let signed = self.expr_signed(expr);
        let mut captured = Vec::new();
        for part in parts {
            // A staged mailbox has already captured each position at
            // the same source expression as the direct process.
            if frozen {
                captured.push(part);
            } else {
                let part = self.hoist_lvalue(&part)?;
                captured.push(self.freeze_lvalue(part)?);
            }
        }
        let reads = captured
            .iter()
            .map(|part| match part {
                LValue::Ident(name) => Expr::Ident(name.clone()),
                LValue::Select { name, msb, lsb, .. } => Expr::Select {
                    expr: Box::new(Expr::Ident(name.clone())),
                    msb: msb.clone(),
                    lsb: lsb.clone(),
                    signed,
                },
            })
            .collect::<Vec<_>>();
        let read = if reads.len() == 1 {
            reads.into_iter().next().unwrap()
        } else {
            Expr::Concat(reads)
        };
        Ok((
            SystemActual {
                parts: captured,
                place: None,
                two_state: two_state_member(place),
                encoded: None,
                sequence_slice: None,
                elements: Box::default(),
                virtual_targets: Box::default(),
            },
            read,
            guards,
        ))
    }

    /// A temporary that holds a value from before a host request to after
    /// it, kept by a forked activation of its own.
    pub(super) fn request_temp(
        &mut self,
        purpose: &str,
        width: usize,
        signed: bool,
        four_state: bool,
        kind: celox_design::ValueKind,
    ) -> Result<(SourceVarId, String), sv::AnalyzerError> {
        let (id, name) = self.m.temp(purpose, width, signed, four_state);
        self.m
            .variables
            .get_mut(&id)
            .expect("a temporary")
            .value_kind = kind;
        if self.activation.forked {
            let slot = self.activation.frame_locals.len();
            self.activation.frame_locals.push(id);
            self.with_kernel(|kernel| kernel.local(slot))
                .map_err(kernel_error)?;
        }
        Ok((id, name))
    }

    /// [`Self::capture_system_actual`] of a class property, `h.p`, or an
    /// element of a container, `q[i]`, of integral type or holding a handle
    /// (written whole), or a select of an integral one: its
    /// object, container and index are evaluated now, in that order, into
    /// temporaries, and its select positions frozen as a variable's are.
    fn capture_place_actual(
        &mut self,
        expr: &sv::ir::Expr,
        guards: &[sv::ir::Expr],
        by_ref: bool,
        slots: Option<&mut Vec<SourceVarId>>,
    ) -> Result<Option<(SystemActual, sv::ir::Expr)>, sv::AnalyzerError> {
        use sv::ir::{Callee, ContainerOp, Expr, LValue, ObjectOp};
        let (place, select) = match element_place(expr) {
            Expr::Select {
                expr: place,
                msb,
                lsb,
                ..
            } => (&**place, Some((msb, lsb))),
            place => (place, None),
        };
        // For q[i].gain[j], capture the container and i once. Keep j
        // relative to gain so an invalid j cannot select another member.
        let element_bits = select
            .and_then(|_| floating::decoded_element(expr))
            .map(|(_, encode)| encode);
        let row = row_place(expr);
        let place = row.unwrap_or(place);
        let (place, member) = if (row.is_some() || element_bits.is_some())
            && let Some((get, member)) = super::process::record_member(place)
        {
            (get, Some(member))
        } else {
            (place, None)
        };
        // Capture the container and index. Reload the current record
        // or fixed row before replacing its selected bits at copy-out.
        let (place, element) = match StoredElement::from_expr(place) {
            Some((get, access)) => (get, Some(access)),
            None => (place, None),
        };
        let Expr::Call {
            callee: Callee::Object(op),
            args,
            ..
        } = place
        else {
            return Ok(None);
        };
        let (store, args, width, four_state) = match (&**op, args.as_slice()) {
            // A fixed string array field can select one handle. Object
            // handles themselves are always written whole.
            (ObjectOp::Load(field), [Some(handle)])
                if field.handle != Some(sv::ir::HandleProperty::Object) || select.is_none() =>
            {
                let object = self.capture_request_handle(handle, slots)?;
                (
                    ObjectOp::Store(*field),
                    vec![object],
                    field.width as usize,
                    field.four_state && self.m.four_state,
                )
            }
            (
                ObjectOp::Container {
                    op: ContainerOp::Get,
                    layout,
                },
                [Some(container), Some(index)],
            ) if element.is_some()
                || member.is_some()
                || layout.handle.is_none()
                || select.is_none() =>
            {
                let (read, address) = self.capture_output_element(
                    container,
                    index,
                    layout,
                    by_ref && select.is_none(),
                    slots,
                )?;
                let op = if read == ContainerOp::RefValue {
                    ContainerOp::RefStore
                } else {
                    ContainerOp::Set
                };
                (
                    ObjectOp::Container {
                        op,
                        layout: layout.clone(),
                    },
                    address,
                    layout.width as usize,
                    !layout.two_state && self.m.four_state,
                )
            }
            (
                ObjectOp::Container {
                    op: ContainerOp::RefValue,
                    layout,
                },
                [Some(queue @ Expr::Ident(_)), Some(cell)],
            ) if member.is_some() || layout.handle.is_none() || select.is_none() => (
                ObjectOp::Container {
                    op: ContainerOp::RefStore,
                    layout: layout.clone(),
                },
                vec![queue.clone(), self.capture_handle(cell)?],
                layout.width as usize,
                !layout.two_state && self.m.four_state,
            ),
            _ => return Ok(None),
        };
        let load_op = match &store {
            ObjectOp::Container {
                op: ContainerOp::RefStore,
                layout,
            } => Box::new(ObjectOp::Container {
                op: ContainerOp::RefValue,
                layout: layout.clone(),
            }),
            _ => op.clone(),
        };
        let load = Expr::Call {
            callee: Callee::Object(load_op),
            args: args.iter().cloned().map(Some).collect(),
            arg_order: Vec::new(),
        };
        // RefValue and RefStore already use the element's decoded type.
        let layout = match &store {
            ObjectOp::Container {
                op: ContainerOp::Set,
                layout,
            } if element.is_none() => Some(layout),
            _ => None,
        };
        let (load, width, four_state) = if let Some(element) = element {
            (
                element.read(load),
                element.width(),
                self.m.four_state && element.four_state(),
            )
        } else {
            (load, width, four_state)
        };
        let load = match layout {
            Some(layout) => layout.decode_element(load, super::locators::system),
            None => load,
        };
        let (load, width, four_state, member) = if let Some(member) = member {
            let (field, width) = member
                .read_member(load.clone())
                .ok_or_else(|| unsupported("record member output actual"))?;
            (field, width, false, Some((member, load)))
        } else {
            (load, width, four_state, None)
        };
        // The local is written after the request, from its result.
        let (id, local) = self.m.temp("actual_value", width, false, four_state);
        let float = self.m.expr_float_precision(&load);
        let variable = self.m.variables.get_mut(&id).expect("a temporary");
        variable.float = float;
        // The local of a property or an element holding a handle keeps its
        // object, written whole.
        let handle = match &store {
            ObjectOp::Store(field) => field.handle,
            ObjectOp::Container { layout, .. } => layout.handle,
            _ => None,
        };
        if let Some(handle) = handle.filter(|_| element.is_none() && member.is_none()) {
            variable.value_kind = match handle {
                sv::ir::HandleProperty::Object => celox_design::ValueKind::ObjRef,
                sv::ir::HandleProperty::String => celox_design::ValueKind::StrRef,
            };
        }
        let part = match select {
            Some((msb, lsb)) => {
                let part = LValue::Select {
                    name: local.clone(),
                    msb: msb.clone(),
                    lsb: lsb.clone(),
                    array_slice_width: None,
                    array_slice_reversed: false,
                    window: None,
                };
                let part = self.hoist_lvalue(&part)?;
                self.freeze_lvalue(part)?
            }
            None => LValue::Ident(local.clone()),
        };
        let read = match &part {
            LValue::Select { msb, lsb, .. } => Expr::Select {
                expr: Box::new(load.clone()),
                msb: msb.clone(),
                lsb: lsb.clone(),
                signed: self.expr_signed(expr),
            },
            LValue::Ident(_) => load.clone(),
        };
        // The local still holds the entire field as bits. Convert just
        // the selected element on copy-in and copy-out.
        let read = match expr {
            Expr::Call {
                callee: Callee::System(decode),
                ..
            } if element_bits.is_some() => super::locators::system(*decode, read),
            _ => read,
        };
        let value = Expr::Ident(local.clone());
        let value = match member {
            Some((member, current)) => member
                .updated(Some(current), value, false)
                .ok_or_else(|| unsupported("record member output actual"))?,
            None => value,
        };
        let value = match (element, layout) {
            (Some(element), _) => element.store(value),
            (_, Some(layout)) => layout.encode_element(value, super::locators::system),
            _ => value,
        };
        let store = Expr::Call {
            callee: Callee::Object(Box::new(store)),
            args: args.into_iter().chain([value]).map(Some).collect(),
            arg_order: Vec::new(),
        };
        // The place's checks read the value at the place it captured, which
        // its local holds when it is written.
        let guards = guards
            .iter()
            .map(|guard| {
                guard
                    .substitute(sv::ir::PLACE_VALUE, &Expr::Ident(local.clone()))
                    .ok_or_else(|| unsupported("check of an output place"))
            })
            .collect::<Result<Vec<_>, _>>()?;
        Ok(Some((
            SystemActual {
                parts: vec![part],
                two_state: false,
                encoded: None,
                sequence_slice: None,
                elements: Box::default(),
                virtual_targets: Box::default(),
                place: Some(SystemPlace {
                    local,
                    load,
                    stores: vec![store],
                    element_bits,
                    guards,
                }),
            },
            read,
        )))
    }

    /// Capture the owner and every index now, keeping the storage location
    /// so that later changes to other elements survive the output write.
    fn capture_output_element(
        &mut self,
        receiver: &sv::ir::Expr,
        index: &sv::ir::Expr,
        layout: &sv::ir::ContainerLayout,
        by_ref: bool,
        mut slots: Option<&mut Vec<SourceVarId>>,
    ) -> Result<(sv::ir::ContainerOp, Vec<sv::ir::Expr>), sv::AnalyzerError> {
        use celox_design::ValueKind;
        use sv::ir::{Callee, ContainerKind, ContainerOp, Expr, ObjectOp};
        let receiver = match receiver {
            Expr::Ident(_) => receiver.clone(),
            Expr::Call {
                callee: Callee::Object(op),
                args,
                arg_order,
            } => {
                let (op, address) = match (op.as_ref(), args.as_slice()) {
                    (ObjectOp::Load(_), [Some(owner)]) => (
                        op.clone(),
                        vec![self.capture_request_handle(owner, slots.as_deref_mut())?],
                    ),
                    (
                        ObjectOp::Container {
                            op: ContainerOp::Get,
                            layout,
                        },
                        [Some(outer), Some(key)],
                    ) => {
                        let (read, address) = self.capture_output_element(
                            outer,
                            key,
                            layout,
                            by_ref,
                            slots.as_deref_mut(),
                        )?;
                        (
                            Box::new(ObjectOp::Container {
                                op: read,
                                layout: layout.clone(),
                            }),
                            address,
                        )
                    }
                    _ => return Err(unsupported("output actual of a selected container")),
                };
                Expr::Call {
                    callee: Callee::Object(op),
                    args: address.into_iter().map(Some).collect(),
                    arg_order: arg_order.clone(),
                }
            }
            _ => return Err(unsupported("output actual of a selected container")),
        };
        let bind = by_ref && super::process::mailbox_element_ref(layout, index);
        // The addresses of the owner and outer elements are frozen now.
        // Capture the key before a callback can change the queue length.
        let mut index = index.clone();
        super::containers::bind_queue_size(&mut index, &receiver);
        let index = self.hoist(&index)?;
        let context = super::containers::key_context(layout.kind, ContainerOp::Get);
        let (width, signed) = match context {
            Some(index_type) => index_type,
            None => (
                self.m
                    .comparison_width(&index, &index)
                    .ok_or_else(|| unsupported("container index output actual"))?,
                self.expr_signed(&index),
            ),
        };
        let kind = match layout.kind {
            ContainerKind::Associative { string: true, .. } => ValueKind::StrRef,
            ContainerKind::Associative { object: true, .. } => ValueKind::ObjRef,
            _ => ValueKind::Bits,
        };
        let (id, name) = self.request_temp(
            "actual_index",
            width,
            signed,
            self.m.four_state && kind == ValueKind::Bits,
            kind,
        )?;
        // Extend the original expression before storing the typed index.
        let value = self.eval(&index, Some((width, self.expr_signed(&index))))?;
        self.store(id, SIROffset::Static(0), width, value);
        if let Some(slots) = slots.as_deref_mut() {
            slots.push(id);
        }
        // Bind each variable-size dimension. An outer queue can move a
        // surviving row, or the caller can delete a whole associative row.
        if bind {
            let cell = self.capture_element_cell(&receiver, &Expr::Ident(name), layout)?;
            if let Some(slots) = slots {
                slots.push(self.m.id(&cell).expect("captured element"));
            }
            Ok((ContainerOp::RefValue, vec![receiver, Expr::Ident(cell)]))
        } else {
            Ok((ContainerOp::Get, vec![receiver, Expr::Ident(name)]))
        }
    }

    /// A class handle evaluated now into a temporary that keeps its object.
    pub(super) fn capture_handle(
        &mut self,
        handle: &sv::ir::Expr,
    ) -> Result<sv::ir::Expr, sv::AnalyzerError> {
        self.capture_request_handle(handle, None)
    }

    pub(super) fn capture_request_handle(
        &mut self,
        handle: &sv::ir::Expr,
        slots: Option<&mut Vec<SourceVarId>>,
    ) -> Result<sv::ir::Expr, sv::AnalyzerError> {
        if self.fork_box(handle).is_some() {
            return Ok(handle.clone());
        }
        let (id, name) = self.request_temp(
            "actual_object",
            32,
            false,
            false,
            celox_design::ValueKind::ObjRef,
        )?;
        let object = self.handle(handle)?;
        self.store(id, SIROffset::Static(0), 32, object);
        if let Some(slots) = slots {
            slots.push(id);
        }
        Ok(sv::ir::Expr::Ident(name))
    }

    /// Write `value` to output actual `actual`, as an assignment to it: a
    /// place takes its local, which a select of it writes into after the
    /// local reads the place's value.
    pub(super) fn write_system_actual(
        &mut self,
        actual: &SystemActual,
        value: &sv::ir::Expr,
    ) -> Result<(), sv::AnalyzerError> {
        if actual.elements.is_empty() {
            return self.write_single_actual(actual, value);
        }
        let widths = actual
            .elements
            .iter()
            .map(|element| {
                element
                    .parts
                    .iter()
                    .map(|part| self.lvalue_width(part))
                    .sum()
            })
            .collect::<Result<Vec<usize>, sv::AnalyzerError>>()?;
        let values = self.concat_values(widths, value)?;
        for (element, part) in actual.elements.iter().zip(values) {
            self.write_single_actual(element, &part)?;
        }
        Ok(())
    }

    fn write_single_actual(
        &mut self,
        actual: &SystemActual,
        value: &sv::ir::Expr,
    ) -> Result<(), sv::AnalyzerError> {
        let sequence;
        let value = if let Some(slice) = &actual.sequence_slice {
            sequence = self.write_dpi_sequence_slice(slice, value)?;
            &sequence
        } else {
            value
        };
        if let Some(place) = &actual.place
            && matches!(actual.parts.as_slice(), [sv::ir::LValue::Select { .. }])
        {
            // Restore the whole field as raw storage before replacing the
            // selected bits. Converting a row of string handles as one
            // scalar string would overwrite its other elements.
            self.assign_value(
                &sv::ir::LValue::Ident(place.local.clone()),
                &place.load,
                false,
            )?;
            self.check_tagged_guards(&place.guards)?;
        }
        // A selection in a flattened record stores the raw bits, even
        // when the formal has a different precision from the actual.
        let bits;
        let value = if let Some(ty) = actual.encoded {
            let scalar = self.dpi_input(value, ty)?;
            bits = self.sampled_value(scalar);
            &bits
        } else {
            value
        };
        let converted;
        let value = if let Some(encode) = actual.place.as_ref().and_then(|p| p.element_bits) {
            converted = super::locators::system(encode, value.clone());
            &converted
        } else if actual.two_state {
            converted = sv::ir::Expr::Unary {
                op: sv::ir::UnaryOp::ToTwoState,
                expr: Box::new(value.clone()),
            };
            &converted
        } else {
            value
        };
        match actual.parts.as_slice() {
            [one] => self.assign(one, value)?,
            parts => self.assign_concat(parts, value)?,
        }
        for (condition, target) in &actual.virtual_targets {
            let selected = self.eval_truth(condition)?.0;
            let value = sv::ir::Expr::Ident(actual.parts[0].name().to_owned());
            self.when(selected, |this| {
                this.assign(target, &value)?;
                this.observe_assignment(std::slice::from_ref(target))
            })?;
        }
        if let Some(place) = &actual.place {
            for store in &place.stores {
                self.store_place(store)?;
            }
        }
        Ok(())
    }

    pub(super) fn host_hidden(
        &mut self,
        purpose: &str,
        expr: &sv::ir::Expr,
        width: usize,
        signed: bool,
        four_state: bool,
    ) -> Result<(SourceVarId, sv::ir::Expr), sv::AnalyzerError> {
        let value = self.eval(expr, Some((width, signed)))?;
        let (id, name) = self.m.temp(purpose, width, signed, four_state);
        self.store(id, SIROffset::Static(0), width, value);
        Ok((id, sv::ir::Expr::Ident(name)))
    }
}

/// An output or inout actual of a system function, captured by
/// [`Ff::capture_system_actual`]: the variable parts it writes, or, for a
/// class property or container element, the part of the local that holds
/// its value, which the place then takes.
pub(in crate::lowering) struct SystemActual {
    pub(in crate::lowering) parts: Vec<sv::ir::LValue>,
    pub(super) place: Option<SystemPlace>,
    /// The actual is a two-state member of a four-state structure, read
    /// through a conversion to two states, which its writes apply too.
    pub(super) two_state: bool,
    /// Scalar type encoded by a selection of record or array storage.
    encoded: Option<sv::ir::DpiType>,
    /// Destinations of a DPI pattern containing properties or heap
    /// elements. The flat parts are also kept for observing writes.
    pub(super) elements: Box<[SystemActual]>,
    /// The condition uses the saved receiver, and each select uses the
    /// indices saved at entry to the call.
    virtual_targets: Box<[(sv::ir::Expr, sv::ir::LValue)]>,
    /// The queue and range selected before calling a DPI import.
    pub(super) sequence_slice: Option<Box<super::dpi_arrays::SequenceSlice>>,
}

impl SystemActual {
    /// Ordinary variable targets need no store through a property or element.
    pub(super) fn variables(parts: Vec<sv::ir::LValue>) -> Self {
        Self {
            parts,
            place: None,
            two_state: false,
            encoded: None,
            sequence_slice: None,
            elements: Box::default(),
            virtual_targets: Box::default(),
        }
    }
}

/// Separate the decoder from an addressable selection. A whole heap
/// element already carries its type through `capture_place_actual`.
pub(in crate::lowering) fn scalar_selection(
    expr: &sv::ir::Expr,
) -> (&sv::ir::Expr, Option<(&sv::ir::Callee, sv::ir::DpiType)>) {
    use sv::ir::{Callee, DpiType, Expr, StringOp, SystemFunction};
    if let Expr::Call { callee, args, .. } = expr
        && let [Some(bits)] = args.as_slice()
    {
        let ty = match callee {
            Callee::System(SystemFunction::Bitstoreal) => DpiType::Real,
            Callee::System(SystemFunction::Bitstoshortreal) => DpiType::Shortreal,
            Callee::String(StringOp::FromHandle) => DpiType::String,
            _ => return (expr, None),
        };
        // Peel the analyzer's implicit conversion for a two-state
        // member of a four-state record. The original source expression
        // must still have been a writable selection.
        let mut select = bits;
        while let Expr::Resize { expr, .. }
        | Expr::Unary {
            op: sv::ir::UnaryOp::ToTwoState,
            expr,
        } = select
        {
            select = expr;
        }
        if matches!(select, Expr::Select { .. }) {
            return (select, Some((callee, ty)));
        }
    }
    (expr, None)
}

/// Whether output actual `expr` is read through a conversion to two states,
/// as a two-state member of a four-state structure is.
fn two_state_member(expr: &sv::ir::Expr) -> bool {
    match expr {
        sv::ir::Expr::Unary {
            op: sv::ir::UnaryOp::ToTwoState,
            ..
        } => true,
        sv::ir::Expr::Call {
            callee: sv::ir::Callee::Checked { .. },
            args,
            ..
        } => matches!(args.as_slice(), [Some(_), Some(value)] if two_state_member(value)),
        sv::ir::Expr::Resize { expr, .. } | sv::ir::Expr::Select { expr, .. } => {
            two_state_member(expr)
        }
        _ => false,
    }
}

/// The local of a place an output actual writes, its read of the place,
/// its stores into it, and the checks of the tags its selection crosses,
/// which read the local.
pub(super) struct SystemPlace {
    pub(super) local: String,
    pub(super) load: sv::ir::Expr,
    stores: Vec<sv::ir::Expr>,
    element_bits: Option<sv::ir::SystemFunction>,
    pub(super) guards: Vec<sv::ir::Expr>,
}

/// A record or fixed row stored by handle in a container. Both kinds
/// expose their bits for a partial write and replace the whole element.
#[derive(Clone, Copy)]
pub(in crate::lowering) enum StoredElement<'a> {
    Record(&'a sv::system_functions::Record),
    Row(sv::ir::RecordArray<'a>),
}

impl<'a> StoredElement<'a> {
    pub(in crate::lowering) fn from_expr(
        expr: &'a sv::ir::Expr,
    ) -> Option<(&'a sv::ir::Expr, Self)> {
        use sv::ir::{Callee, ContainerOp, Expr, ObjectOp};
        if let Some((get, access)) = super::process::unboxed_element(expr) {
            return Some((get, Self::Record(access.record)));
        }
        let (get, array) = fixed_expansion(expr)?;
        matches!(get, Expr::Call { callee: Callee::Object(op), .. }
            if matches!(op.as_ref(), ObjectOp::Container { op: ContainerOp::Get, .. }))
        .then_some((get, Self::Row(array)))
    }

    pub(in crate::lowering) fn width(self) -> usize {
        match self {
            Self::Record(record) => record.width(),
            Self::Row(array) => array.width(),
        }
    }

    fn four_state(self) -> bool {
        match self {
            Self::Record(record) => record.fields.iter().any(|f| f.four_state),
            Self::Row(array) => array.four_state(),
        }
    }

    fn wrap(op: sv::ir::ObjectOp, value: sv::ir::Expr) -> sv::ir::Expr {
        sv::ir::Expr::Call {
            callee: sv::ir::Callee::Object(Box::new(op)),
            args: vec![Some(value)],
            arg_order: Vec::new(),
        }
    }

    pub(in crate::lowering) fn read(self, handle: sv::ir::Expr) -> sv::ir::Expr {
        match self {
            Self::Record(record) => Self::wrap(sv::ir::ObjectOp::Unbox(record.clone()), handle),
            Self::Row(array) => array.read(&handle),
        }
    }

    pub(in crate::lowering) fn store(self, value: sv::ir::Expr) -> sv::ir::Expr {
        match self {
            Self::Record(record) => Self::wrap(sv::ir::ObjectOp::Box(record.clone()), value),
            Self::Row(array) => array.store(&value, 0),
        }
    }
}

/// Real array selections can wrap the storage to keep its raw bits.
fn fixed_expansion(expr: &sv::ir::Expr) -> Option<(&sv::ir::Expr, sv::ir::RecordArray<'_>)> {
    let expr = match expr {
        sv::ir::Expr::Concat(parts) if parts.len() == 1 => &parts[0],
        _ => expr,
    };
    sv::ir::RecordArray::from_fixed(expr)
}

pub(in crate::lowering) fn fixed_slice(mut actual: &sv::ir::Expr) -> bool {
    use sv::ir::Expr;
    let Expr::Select { .. } = actual else {
        return false;
    };
    while let Expr::Select { expr, .. } = actual {
        // A fixed array member may be selected from a record
        // in a container. Update the member in the current record.
        if super::process::record_member(expr).is_some() {
            return true;
        }
        actual = expr;
    }
    fixed_expansion(actual).is_some()
}

/// An unpacked structure stored as the individual properties of one object.
/// Only use this for a structure formal. Equal receivers in an ordinary
/// concatenation need not be a single evaluation of the same expression.
pub(in crate::lowering) struct PropertyRecord<'a> {
    pub(in crate::lowering) owner: &'a sv::ir::Expr,
    fields: Vec<PropertyField<'a>>,
}

struct PropertyField<'a> {
    field: sv::ir::ObjectField,
    array: Option<sv::ir::RecordArray<'a>>,
}

impl<'a> PropertyField<'a> {
    fn from_part(part: &'a sv::ir::Expr) -> Option<(&'a sv::ir::Expr, Self)> {
        let (load, array) = match sv::ir::RecordArray::from_read(part) {
            Some((load, array)) => (load, Some(array)),
            None => (part, None),
        };
        let (owner, field) = super::process::property_load(load)?;
        Some((owner, Self { field, array }))
    }

    fn width(&self) -> usize {
        self.array.map_or(self.field.width as usize, |a| a.width())
    }

    fn four_state(&self) -> bool {
        self.array.map_or(self.field.four_state, |a| a.four_state())
    }
}

impl<'a> PropertyRecord<'a> {
    /// A flat array formal writes the entire record-array property.
    /// A structure formal can span several independent properties.
    pub(in crate::lowering) fn from_output(
        param: &sv::ir::SubroutineParam,
        expr: &'a sv::ir::Expr,
    ) -> Option<Self> {
        if param.leaves.is_empty() {
            Self::from_array(expr)
        } else {
            Self::from_actual(expr)
        }
    }

    pub(super) fn from_array(expr: &'a sv::ir::Expr) -> Option<Self> {
        Self::from_expansion(sv::ir::RecordArray::from_fixed(expr)?)
    }

    /// The base of a partial write is either a heap-backed array
    /// property or a flat array field of a record property.
    pub(in crate::lowering) fn array_base(expr: &'a sv::ir::Expr) -> Option<Self> {
        if let Some(expansion) = fixed_expansion(expr) {
            return Self::from_expansion(expansion);
        }
        let (owner, field) = super::process::property_load(expr)?;
        Some(Self {
            owner,
            fields: vec![PropertyField { field, array: None }],
        })
    }

    pub(super) fn from_expansion(
        (load, array): (&'a sv::ir::Expr, sv::ir::RecordArray<'a>),
    ) -> Option<Self> {
        let (owner, field) = super::process::property_load(load)?;
        Some(Self {
            owner,
            fields: vec![PropertyField {
                field,
                array: Some(array),
            }],
        })
    }

    pub(in crate::lowering) fn from_actual(expr: &'a sv::ir::Expr) -> Option<Self> {
        let sv::ir::Expr::Concat(parts) = expr else {
            return None;
        };
        let (first, rest) = parts.split_first()?;
        let (owner, field) = PropertyField::from_part(first)?;
        let mut fields = Vec::with_capacity(parts.len());
        fields.push(field);
        for part in rest {
            let (receiver, field) = PropertyField::from_part(part)?;
            if receiver != owner {
                return None;
            }
            fields.push(field);
        }
        Some(Self { owner, fields })
    }

    pub(in crate::lowering) fn read(&self, owner: &sv::ir::Expr) -> sv::ir::Expr {
        use sv::ir::{Callee, Expr, ObjectOp};
        Expr::Concat(
            self.fields
                .iter()
                .map(|member| {
                    let load = Expr::Call {
                        callee: Callee::Object(Box::new(ObjectOp::Load(member.field))),
                        args: vec![Some(owner.clone())],
                        arg_order: Vec::new(),
                    };
                    match member.array {
                        Some(array) => array.read(&load),
                        None => load,
                    }
                })
                .collect(),
        )
    }

    pub(in crate::lowering) fn stores(
        &self,
        owner: &sv::ir::Expr,
        value: &sv::ir::Expr,
    ) -> Vec<sv::ir::Expr> {
        use sv::ir::{Callee, Expr, ObjectOp};
        let mut lsb = self.width();
        self.fields
            .iter()
            .map(|member| {
                lsb -= member.width();
                let part = match member.array {
                    Some(array) => array.store(value, lsb),
                    None => property_member(value, lsb, &member.field),
                };
                Expr::Call {
                    callee: Callee::Object(Box::new(ObjectOp::Store(member.field))),
                    args: vec![Some(owner.clone()), Some(part)],
                    arg_order: Vec::new(),
                }
            })
            .collect()
    }

    pub(in crate::lowering) fn width(&self) -> usize {
        self.fields.iter().map(PropertyField::width).sum()
    }
}

/// A flat formal contains the IEEE representation of a floating-point
/// property. Store its typed value so the write doesn't convert bits to
/// a number a second time.
pub(super) fn property_member(
    value: &sv::ir::Expr,
    lsb: usize,
    field: &sv::ir::ObjectField,
) -> sv::ir::Expr {
    use sv::ir::{ConstExpr, Expr, SystemFunction};
    let bits = Expr::Select {
        expr: Box::new(value.clone()),
        msb: ConstExpr::Literal((lsb + field.width as usize - 1).to_string()),
        lsb: ConstExpr::Literal(lsb.to_string()),
        signed: false,
    };
    match floating::field_precision(field) {
        None => bits,
        Some(precision) => super::locators::system(
            match precision {
                celox_sir::FloatPrecision::F32 => SystemFunction::Bitstoshortreal,
                celox_sir::FloatPrecision::F64 => SystemFunction::Bitstoreal,
            },
            bits,
        ),
    }
}

impl Ff<'_, '_> {
    pub(super) fn capture_record_property(
        &mut self,
        record: PropertyRecord<'_>,
    ) -> Result<(SystemActual, sv::ir::Expr, Vec<sv::ir::Expr>), sv::AnalyzerError> {
        use sv::ir::{Expr, LValue};
        let owner = self.capture_handle(record.owner)?;
        let load = record.read(&owner);
        let four_state = self.m.four_state && record.fields.iter().any(PropertyField::four_state);
        let (_, local) = self
            .m
            .temp("actual_record", record.width(), false, four_state);
        let stores = record.stores(&owner, &Expr::Ident(local.clone()));
        let mut target = SystemActual::variables(vec![LValue::Ident(local.clone())]);
        target.place = Some(SystemPlace {
            local,
            load: load.clone(),
            stores,
            element_bits: None,
            guards: Vec::new(),
        });
        Ok((target, load, Vec::new()))
    }
}
