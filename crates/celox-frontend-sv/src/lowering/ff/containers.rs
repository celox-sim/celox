//! Procedural container operations use the same heap ABI on every backend.
use super::*;
use celox_heap::{containers as heap, ops::encode};
use sv::ir::{ContainerKind, ContainerLayout, ContainerOp, HandleProperty};

/// Box the declared defaults once for all missing records at this level.
pub(in crate::lowering) fn default_record(layout: &ContainerLayout) -> Option<sv::ir::Expr> {
    use sv::ir::{Callee, Expr, ObjectOp};
    let default = layout.record_default.as_deref()?;
    Some(Expr::Call {
        callee: Callee::Object(Box::new(ObjectOp::Box(default.record.clone()))),
        args: vec![Some(Expr::Literal(default.literal.clone()))],
        arg_order: Vec::new(),
    })
}

/// A subroutine taking a reference can read an updated cell without
/// an event control, e.g. after a delay. Mailbox receive methods also
/// bind their destinations by reference (IEEE 1800-2023 15.4).
pub(in crate::lowering) fn binds_element(module: &sv::ir::Module) -> bool {
    fn receives(callee: &sv::ir::Callee) -> bool {
        use celox_design::ProcessOp::*;
        matches!(
            callee,
            sv::ir::Callee::System(sv::ir::SystemFunction::Process(
                MailboxGet | MailboxTryGet | MailboxPeek | MailboxTryPeek
            ))
        )
    }
    let subroutines = || {
        module
            .subroutines()
            .iter()
            .map(AsRef::as_ref)
            .chain(module.declaration_subroutines())
    };
    if subroutines().any(|sub| {
        sub.params.iter().any(|p| {
            p.direction.is_reference()
                || p.default
                    .as_ref()
                    .is_some_and(|expr| procedural::expr_calls(expr, &mut receives))
        })
    }) {
        return true;
    }
    module
        .initial_processes()
        .iter()
        .flat_map(|p| p.body())
        .chain(module.ff_processes().iter().flat_map(|p| p.body()))
        .chain(module.comb_processes().iter().flat_map(|p| p.body()))
        .chain(subroutines().flat_map(|sub| &sub.body))
        .any(|stmt| {
            let mut value = false;
            let mut position = false;
            stmt.visit(
                &mut |expr| value = value || procedural::expr_calls(expr, &mut receives),
                &mut |lhs| position = position || procedural::lvalue_calls(lhs, &mut receives),
                &mut |_| {},
            );
            value || position
        })
}

pub(in crate::lowering) fn cell_field(layout: &ContainerLayout) -> sv::ir::ObjectField {
    sv::ir::ObjectField {
        offset: 0,
        width: layout.width,
        signed: layout.signed,
        handle: layout.handle,
        four_state: !layout.two_state,
        nullable: false,
        real: layout.real,
        key: sv::ir::ChangeKey::Property(super::waits::QUEUE_CELL_CHANGES),
    }
}

/// The low bit gives the source signedness. Each optional field
/// describes a wide element, held in a record instead of a heap word.
pub(in crate::lowering) fn conversion_parameters(
    signed: bool,
    source: Option<(u32, bool)>,
    target: Option<(u32, bool)>,
    four_state: bool,
) -> [u64; 2] {
    let encode = |(width, logic)| celox_heap::streams::wide_destination(width, logic, four_state);
    [
        source.map_or(0, encode) << 1 | u64::from(signed),
        target.map_or(0, encode),
    ]
}

/// Shared heap layout for direct evaluation and compiled kernels.
pub(in crate::lowering) fn parameter(layout: &ContainerLayout, four_state: bool) -> u64 {
    let encoded_key = layout.kind.wildcard_index() || wide_key(layout).is_some();
    let (kind, capacity, signed_key, string_key, object_key) = match layout.kind {
        ContainerKind::Dynamic => (0, 0, false, false, false),
        ContainerKind::Queue { capacity } => (1, capacity, false, false, false),
        ContainerKind::Associative {
            signed,
            string,
            object,
            ..
        } => (2, 0, signed, string || encoded_key, object),
    };
    let wide = if encoded_key { heap::WIDE_KEY } else { 0 };
    let real = if layout.real { heap::REAL_ELEMENTS } else { 0 };
    real | wide
        | heap::parameter(
            layout.width,
            layout.two_state || !four_state,
            match layout.handle {
                None => 0,
                Some(HandleProperty::String) => 1,
                Some(HandleProperty::Object) => 2,
            },
            kind,
            capacity,
            signed_key,
            string_key,
            object_key,
        )
}

impl Ff<'_, '_> {
    pub(super) fn capture_element_cell(
        &mut self,
        queue: &sv::ir::Expr,
        index: &sv::ir::Expr,
        layout: &ContainerLayout,
    ) -> Result<String, sv::AnalyzerError> {
        let (id, name) = self.m.temp(references::OBJECT_TEMP, 32, false, false);
        self.m.variables.get_mut(&id).unwrap().value_kind = celox_design::ValueKind::ObjRef;
        if self.activation.forked {
            let slot = self.activation.frame_locals.len();
            self.activation.frame_locals.push(id);
            self.with_kernel(|kernel| kernel.local(slot))
                .map_err(kernel_error)?;
        }
        let (index, mask) = self.container_index(index, layout, ContainerOp::Get)?;
        let source = self.handle(queue)?;
        let parameter = self.container_parameter(layout);
        let cell = self.heap_call(encode(heap::REF_CELL, parameter), &[source, index, mask]);
        let narrow = self.b.alloc_bit(32, false);
        self.b.emit(SIRInstruction::Slice(narrow, cell, 0, 32));
        self.store(id, SIROffset::Static(0), 32, narrow);
        let zero = self.constant64(0);
        let valid = self.b.alloc_bit(1, false);
        self.b
            .emit(SIRInstruction::Binary(valid, mask, BinaryOp::Eq, zero));
        self.when(valid, |this| {
            let updated =
                this.heap_call(encode(heap::REF_ATTACH, parameter), &[source, index, cell]);
            this.store_referenced_container(queue, updated)?;
            Ok(())
        })?;
        Ok(name)
    }

    fn store_referenced_container(
        &mut self,
        queue: &sv::ir::Expr,
        updated: RegisterId,
    ) -> Result<(), sv::AnalyzerError> {
        let narrow = self.b.alloc_bit(32, false);
        self.b.emit(SIRInstruction::Slice(narrow, updated, 0, 32));
        if let sv::ir::Expr::Ident(name) = queue {
            let id = self
                .m
                .id(name)
                .ok_or_else(|| unsupported("container reference receiver"))?;
            self.store(id, SIROffset::Static(0), 32, narrow);
        } else {
            let (id, name) = self.m.temp("referenced_container", 32, false, false);
            self.m.variables.get_mut(&id).unwrap().value_kind = celox_design::ValueKind::ObjRef;
            self.store(id, SIROffset::Static(0), 32, narrow);
            self.container_write_back(queue, sv::ir::Expr::Ident(name))?;
        }
        Ok(())
    }

    /// The heap's parameter for a container of `layout`.
    pub(super) fn container_parameter(&self, layout: &ContainerLayout) -> u64 {
        parameter(layout, self.m.four_state)
    }

    /// Clamp arbitrary integral bounds before the signed 64-bit heap ABI.
    /// Preserve negative bases for indexed slices. Overflow on either
    /// side remains out of range. Unknown bounds select no valid indices.
    pub(super) fn slice_bound(
        &mut self,
        expr: &sv::ir::Expr,
        lower: bool,
    ) -> Result<RegisterId, sv::AnalyzerError> {
        use sv::ir::{BinaryOp as B, Expr as E, UnaryOp as U};
        let value = self.heap_operand(expr, None, None)?;
        let literal = |text: &str| E::Literal(text.into());
        let binary = |left: E, op, right: E| E::Binary {
            left: Box::new(left),
            op,
            right: Box::new(right),
        };
        let mux = |condition: E, then_expr: E, else_expr: E| E::Mux {
            condition: Box::new(condition),
            then_expr: Box::new(then_expr),
            else_expr: Box::new(else_expr),
        };
        let max = literal("64'sh7fffffffffffffff");
        let min = literal("64'sh8000000000000000");
        let mut normalized = mux(
            binary(value.clone(), B::Gt, max.clone()),
            max.clone(),
            E::Resize {
                expr: Box::new(value.clone()),
                width: 64,
                signed: self.expr_signed(&value),
            },
        );
        if self.expr_signed(&value) {
            normalized = mux(
                binary(value.clone(), B::Lt, min.clone()),
                min.clone(),
                normalized,
            );
        }
        let unknown = binary(
            E::Unary {
                op: U::RedXor,
                expr: Box::new(value),
            },
            B::EqCase,
            literal("1'bx"),
        );
        self.integer_of_width(
            &mux(unknown, if lower { max } else { min }, normalized),
            64,
            true,
        )
    }

    /// Map an index to its position in declaration order. Check the
    /// original width and signedness before narrowing it to the heap ABI.
    fn fixed_array_position(
        &mut self,
        index: &sv::ir::Expr,
        left: i128,
        right: i128,
    ) -> Result<sv::ir::Expr, sv::AnalyzerError> {
        use sv::ir::{BinaryOp as B, Expr as E};
        let value = self.heap_operand(index, None, None)?;
        let signed = self.expr_signed(&value);
        let width = sv::ir::LocatorSource::fixed_index_width(left, right).max(64);
        let bound = |n: i128| E::Literal(format!("{width}'sh{:x}", n as u128));
        let word = |n: i128| E::Literal(format!("64'sh{:016x}", n as u64));
        let binary = |left: E, op, right: E| E::Binary {
            left: Box::new(left),
            op,
            right: Box::new(right),
        };
        let low = left.min(right);
        let high = left.max(right);
        let invalid = word(-1);
        if !signed && high < 0 {
            return Ok(invalid);
        }
        let upper = binary(value.clone(), B::Le, bound(high));
        let in_range = if signed || low > 0 {
            binary(binary(value.clone(), B::Ge, bound(low)), B::LogicAnd, upper)
        } else {
            upper
        };
        let known_valid = binary(in_range, B::EqCase, E::Literal("1'b1".into()));
        let index = E::Resize {
            expr: Box::new(value),
            width: 64,
            signed,
        };
        let offset = if left <= right {
            binary(index, B::Sub, word(left))
        } else {
            binary(word(left), B::Sub, index)
        };
        Ok(E::Mux {
            condition: Box::new(known_valid),
            then_expr: Box::new(offset),
            else_expr: Box::new(invalid),
        })
    }

    pub(super) fn container_call(
        &mut self,
        op: ContainerOp,
        layout: ContainerLayout,
        args: &[Option<sv::ir::Expr>],
    ) -> Result<sv::ir::Expr, sv::AnalyzerError> {
        use ContainerOp::*;
        if matches!(op, RefValue | RefStore) {
            let field = cell_field(&layout);
            let [Some(queue), Some(cell), tail @ ..] = args else {
                return Err(unsupported("queue reference operands"));
            };
            if op == RefValue {
                return self.object_call(&sv::ir::ObjectOp::Load(field), &[Some(cell.clone())]);
            }
            let [Some(value)] = tail else {
                return Err(unsupported("queue reference store"));
            };
            self.object_call(
                &sv::ir::ObjectOp::Store(field),
                &[Some(cell.clone()), Some(value.clone())],
            )?;
            let current = self.handle(queue)?;
            let handle = self.handle(cell)?;
            if matches!(layout.kind, ContainerKind::Associative { .. }) {
                let updated = self.heap_call(
                    encode(heap::REF_COMMIT, self.container_parameter(&layout)),
                    &[current, handle],
                );
                self.store_referenced_container(queue, updated)?;
                return Ok(sv::ir::Expr::Literal("0".into()));
            }
            let index = self.heap_call(
                encode(heap::REF_INDEX, self.container_parameter(&layout)),
                &[current, handle],
            );
            let (id, name) = self.m.temp("queue_ref_index", 64, true, false);
            self.store(id, SIROffset::Static(0), 64, index);
            let value = self.object_call(&sv::ir::ObjectOp::Load(field), &[Some(cell.clone())])?;
            let value = layout.encode_element(value, |function, value| sv::ir::Expr::Call {
                callee: sv::ir::Callee::System(function),
                args: vec![Some(value)],
                arg_order: Vec::new(),
            });
            return self.container_call(
                Set,
                layout,
                &[
                    Some(queue.clone()),
                    Some(sv::ir::Expr::Ident(name)),
                    Some(value),
                ],
            );
        }
        if let Position { left, right } = op {
            let [Some(index)] = args else {
                return Err(unsupported("fixed array index operand"));
            };
            return self.fixed_array_position(index, left, right);
        }
        if op == Conditional {
            return self.container_conditional(layout, args);
        }
        if op == Convert
            && let [Some(source), Some(elements)] = args
        {
            let value = self.heap_operand(source, None, None)?;
            return self.hoist(&replace_expr(elements, source, &value));
        }
        if let Fixed { count } = op {
            return self.container_fixed(layout, count, args);
        }
        let mut args = args
            .iter()
            .enumerate()
            .map(|(index, arg)| {
                let value = arg
                    .clone()
                    .ok_or_else(|| unsupported("omitted container operand"))?;
                // A real assigned to an integral element rounds before its
                // bits are stored (6.12.1). Apply the conversion before a
                // later argument can force a snapshot at the element width.
                if !layout.real
                    && layout.handle.is_none()
                    && matches!(operand(op, index, args.len()), Operand::Element)
                    && self.m.expr_float_precision(&value).is_some()
                {
                    return Ok(sv::ir::Expr::Resize {
                        expr: Box::new(value),
                        width: layout.width as usize,
                        signed: layout.signed,
                    });
                }
                Ok(value)
            })
            .collect::<Result<Vec<_>, _>>()?;
        // An update of an element of an outer container reads that element
        // and writes it back: evaluate the indices on the way once.
        if op.mutates()
            && let Some(receiver) = args.first_mut()
        {
            *receiver = self.freeze_receiver(receiver)?;
        }
        // A read of rows[next()][$] needs the selected queue both for
        // the size and for the element. Freeze that value before the key.
        let count_for_key = args.len();
        if matches!(layout.kind, ContainerKind::Queue { .. })
            && let [receiver, index, ..] = args.as_mut_slice()
            && operand(op, 1, count_for_key) == Operand::Key
            && implicit_queue_size(index)
        {
            if op == Get {
                *receiver = self.heap_operand(
                    receiver,
                    Some((32, false)),
                    Some(celox_design::ValueKind::ObjRef),
                )?;
            }
            bind_queue_size(index, receiver);
        }
        let original_key_width = args
            .get(1)
            .and_then(|key| self.m.comparison_width(key, key));
        if op.reduction().is_none() && args.iter().any(|arg| self.m.calls(arg)) {
            let count = args.len();
            // An operation that makes a value reads its operands as values; any
            // other updates or reads the container of its first operand in place.
            let value_receiver = operand(op, 0, count) != Operand::Receiver;
            if !value_receiver {
                // Preserve the receiver's location, not an old immutable copy
                // of its contents: arguments may mutate this same container.
                if let sv::ir::Expr::Call {
                    callee: sv::ir::Callee::Object(object),
                    args: operands,
                    ..
                } = &mut args[0]
                    && matches!(**object, sv::ir::ObjectOp::Load(_))
                    && let Some(owner) = operands.first_mut().and_then(Option::as_mut)
                {
                    *owner = self.heap_operand(
                        owner,
                        Some((32, false)),
                        Some(celox_design::ValueKind::ObjRef),
                    )?;
                }
            }
            // An element of an outer container is written back through its
            // read, whose indices `freeze_receiver` has evaluated.
            if !value_receiver
                && self.m.calls(&args[0])
                && !matches!(&args[0], sv::ir::Expr::Call { callee: sv::ir::Callee::Object(op), .. } if matches!(**op, sv::ir::ObjectOp::Load(_) | sv::ir::ObjectOp::Container { op: Get | RefValue, .. }))
            {
                args[0] = self.heap_operand(
                    &args[0],
                    Some((32, false)),
                    Some(celox_design::ValueKind::ObjRef),
                )?;
            }
            for index in 0..count {
                let (previous, current) = args.split_at_mut(index);
                let arg = &mut current[0];
                let (context, kind) = match operand(op, index, count) {
                    Operand::Receiver => continue,
                    // Assignment to an element or a typed index uses
                    // the expression's own signedness to extend it, even
                    // when we freeze it before a later argument can run.
                    Operand::Element => (
                        Some((layout.width as usize, self.expr_signed(arg))),
                        layout.handle.map(|h| match h {
                            HandleProperty::String => celox_design::ValueKind::StrRef,
                            HandleProperty::Object => celox_design::ValueKind::ObjRef,
                        }),
                    ),
                    Operand::Container => {
                        (Some((32, false)), Some(celox_design::ValueKind::ObjRef))
                    }
                    Operand::Comparison => (Some((64, false)), None),
                    Operand::Size => (Some((64, true)), None),
                    Operand::Bound => {
                        // The first operand is now a snapshot of the queue.
                        bind_queue_size(arg, &previous[0]);
                        (None, None)
                    }
                    Operand::Key => (
                        key_context(layout.kind, op)
                            .map(|(width, _)| (width, self.expr_signed(arg))),
                        matches!(layout.kind, ContainerKind::Associative { string: true, .. })
                            .then_some(celox_design::ValueKind::StrRef),
                    ),
                };
                *arg = self.heap_operand(arg, context, kind)?;
            }
        }
        let (signed_key, string_key) = match layout.kind {
            ContainerKind::Associative { signed, string, .. } => (signed, string),
            ContainerKind::Dynamic | ContainerKind::Queue { .. } => (false, false),
        };
        let wide = wide_key(&layout);
        let parameter = self.container_parameter(&layout);
        let code = |opcode| encode(opcode, parameter);
        if op.reduction().is_some() {
            return self.container_reduction(op, layout, &args[0], parameter);
        }
        // Evaluate the owning object once, before argument side effects. Read
        // its current container after the arguments, so a nested pop is kept.
        let property = if !matches!(
            op,
            New | Literal
                | LowestKey
                | HighestKey
                | WithDefault
                | Convert
                | ConvertElements { .. }
                | Concat
                | Slice
                | IndexedSlice { .. }
                | Bound { .. }
                | BitSize { .. }
                | Equal
                | CaseEqual
        ) && let sv::ir::Expr::Call {
            callee: sv::ir::Callee::Object(object),
            args,
            ..
        } = &args[0]
            && let sv::ir::ObjectOp::Load(field) = **object
        {
            let owner = args[0]
                .as_ref()
                .ok_or_else(|| unsupported("container property owner"))?;
            Some((field, self.handle(owner)?))
        } else {
            None
        };
        let zero = self.constant64(0);
        let (width, signed) = op.result_type(&layout);
        let element_result = matches!(op, Get | PopFront | PopBack);
        // Elements that are handles may be inner containers, whose own
        // elements can make an equality unknown (IEEE 1800-2023 11.4.5).
        let four_state = (matches!(op, LowestKey | HighestKey)
            || element_result && !layout.two_state
            || op == Equal && (!layout.two_state || layout.handle == Some(HandleProperty::Object)))
            && self.m.four_state;
        let (temp, name) = self.m.temp("container", width, signed, four_state);
        if matches!(
            op,
            New | Literal
                | Keyed { .. }
                | WithDefault
                | Convert
                | ConvertElements { .. }
                | Concat
                | Slice
                | IndexedSlice { .. }
                | Bound { .. }
                | Merge
        ) || element_result && layout.handle == Some(HandleProperty::Object)
        {
            self.m.variables.get_mut(&temp).unwrap().value_kind = celox_design::ValueKind::ObjRef;
        } else if element_result && layout.handle == Some(HandleProperty::String) {
            self.m.variables.get_mut(&temp).unwrap().value_kind = celox_design::ValueKind::StrRef;
        }
        let result = match op {
            LowestKey | HighestKey => {
                let handle = self.handle(&args[0])?;
                let traversal = if op == LowestKey {
                    heap::FIRST
                } else {
                    heap::LAST
                };
                let mut key = self.heap_call(code(traversal), &[handle, zero]);
                if let Some((key_width, _)) = wide {
                    // Wide keys are stored most significant byte first. The
                    // integer query takes their last four bytes, beneath
                    // the sign-ordering bit even for a signed index.
                    let offset = self.constant64((key_width.div_ceil(8) - 4) as u64);
                    let bytes = self.constant64(4);
                    key = self.heap_call(celox_heap::ops::KEY_BYTES, &[key, offset, bytes]);
                }
                let word = self.b.alloc_bit(width, signed);
                self.b.emit(SIRInstruction::Slice(word, key, 0, width));
                let value = if four_state {
                    let len = self.heap_call(code(heap::LEN), &[handle]);
                    let exists = self.b.alloc_bit(1, false);
                    self.b
                        .emit(SIRInstruction::Binary(exists, len, BinaryOp::Ne, zero));
                    let unknown = self.b.alloc_logic(width);
                    let ones = BigUint::from(u32::MAX);
                    self.b.emit(SIRInstruction::Imm(
                        unknown,
                        SIRValue::new_four_state(ones.clone(), ones),
                    ));
                    let selected = self.b.alloc_logic(width);
                    self.b
                        .emit(SIRInstruction::Mux(selected, exists, word, unknown));
                    selected
                } else {
                    word
                };
                self.store(temp, SIROffset::Static(0), width, value);
                return Ok(sv::ir::Expr::Ident(name));
            }
            Equal | CaseEqual => {
                let left = self.handle(&args[0])?;
                let right = self.handle(&args[1])?;
                // Floating fields require numeric equality in both modes.
                // A two-state simulation can compare logic fields exactly.
                let records = match args.get(2) {
                    Some(records) => self.integer_of_width(records, 64, false)?,
                    None => zero,
                };
                let raw = self.heap_call(
                    code(if op == Equal && self.m.four_state {
                        heap::EQUAL
                    } else {
                        heap::CASE_EQUAL
                    }),
                    &[left, right, records],
                );
                let one = self.constant64(1);
                let mask = self.b.alloc_bit(64, false);
                self.b
                    .emit(SIRInstruction::Binary(mask, raw, BinaryOp::Shr, one));
                let value = self.container_join(raw, mask, 1, four_state);
                self.store(temp, SIROffset::Static(0), 1, value);
                return Ok(sv::ir::Expr::Ident(name));
            }
            New => {
                let size = self.integer_of_width(&args[0], 64, true)?;
                let source = self.handle(&args[1])?;
                let new = self.heap_call(code(heap::NEW), &[size, source]);
                self.fill_null_elements(&layout, new)?
            }
            Convert if matches!(layout.kind, ContainerKind::Associative { .. }) => {
                let source = self.handle(&args[0])?;
                self.heap_call(code(heap::REF_VALUE), &[source])
            }
            IndexedSlice { span, reverse } => {
                let source = self.handle(&args[0])?;
                let base = self.slice_bound(&args[1], true)?;
                let count = self.constant64(span as u64);
                let opcode = if reverse {
                    heap::REVERSED_SLICE
                } else {
                    heap::INDEXED_SLICE
                };
                let result = self.heap_call(code(opcode), &[source, base, count]);
                if layout.kind == ContainerKind::Dynamic {
                    self.fill_null_elements(&layout, result)?
                } else {
                    result
                }
            }
            Slice => {
                let source = self.handle(&args[0])?;
                let lo = self.slice_bound(&args[1], true)?;
                let hi = self.slice_bound(&args[2], false)?;
                self.heap_call(code(heap::SLICE), &[source, lo, hi])
            }
            Keyed { default } => {
                // An associative array pattern: its default, then each key
                // with its value, a later key replacing an earlier one
                // (IEEE 1800-2023 10.9.1). A key with X or Z bits names no
                // entry, so its write is ignored (7.8.6).
                let (pairs, mut handle) = if default {
                    let (value, mask) = self.container_element(&args[0], &layout)?;
                    (
                        &args[1..],
                        self.heap_call(code(heap::WITH_DEFAULT), &[zero, value, mask]),
                    )
                } else {
                    (&args[..], zero)
                };
                for pair in pairs.chunks(2) {
                    let (index, index_mask) = self.container_index(&pair[0], &layout, Set)?;
                    let (value, mask) = self.container_element(&pair[1], &layout)?;
                    let set = if !self.m.four_state || layout.two_state {
                        self.heap_call(code(heap::SET_KNOWN), &[handle, index, value])
                    } else {
                        let set = self.heap_call(code(heap::SET), &[handle, index, value]);
                        self.heap_call(code(heap::SET_MASK), &[set, index, mask])
                    };
                    let valid = self.b.alloc_bit(1, false);
                    self.b.emit(SIRInstruction::Binary(
                        valid,
                        index_mask,
                        BinaryOp::Eq,
                        zero,
                    ));
                    let next = self.b.alloc_bit(64, false);
                    self.b.emit(SIRInstruction::Mux(next, valid, set, handle));
                    handle = next;
                }
                handle
            }
            Merge => {
                let first = self.handle(&args[0])?;
                let second = self.handle(&args[1])?;
                let merged = self.heap_call(code(heap::MERGE), &[first, second]);
                self.fill_null_elements(&layout, merged)?
            }
            BitSize {
                depth,
                element_bits,
            } => {
                let source = self.handle(&args[0])?;
                let depth = self.constant64(u64::from(depth));
                let width = self.constant64(element_bits.map_or(heap::STRING_BITS, u64::from));
                self.heap_call(code(heap::BIT_SIZE), &[source, depth, width])
            }
            Bound { depth } => {
                let source = self.handle(&args[0])?;
                let depth = self.constant64(u64::from(depth));
                self.heap_call(code(heap::BOUND), &[source, depth])
            }
            Concat => {
                let first = self.handle(&args[0])?;
                let second = self.handle(&args[1])?;
                self.heap_call(code(heap::CONCAT), &[first, second])
            }
            ConvertElements {
                signed,
                wide_source,
                wide_target,
            } => {
                let source = self.handle(&args[0])?;
                let [from, to] =
                    conversion_parameters(signed, wide_source, wide_target, self.m.four_state)
                        .map(|p| self.constant64(p));
                self.heap_call(code(heap::CONVERT_ELEMENTS), &[source, from, to])
            }
            Convert => {
                let source = self.handle(&args[0])?;
                let size = self.heap_call(code(heap::LEN), &[source]);
                self.heap_call(code(heap::NEW), &[size, source])
            }
            WithDefault => {
                let (value, mask) = self.container_element(&args[0], &layout)?;
                self.heap_call(code(heap::WITH_DEFAULT), &[zero, value, mask])
            }
            Literal => {
                let size = self.constant64(args.len() as u64);
                let mut handle = self.heap_call(code(heap::NEW), &[size, zero]);
                for (i, arg) in args.iter().enumerate() {
                    let (value, mask) = self.container_element(arg, &layout)?;
                    let index = self.constant64(i as u64);
                    handle = if !self.m.four_state || layout.two_state {
                        self.heap_call(code(heap::SET_KNOWN), &[handle, index, value])
                    } else {
                        let set = self.heap_call(code(heap::SET), &[handle, index, value]);
                        self.heap_call(code(heap::SET_MASK), &[set, index, mask])
                    };
                }
                handle
            }
            _ => {
                let mut index_mask = zero;
                let index = match op {
                    Size | Clear | PushFront | PopFront | PushBack | PopBack | Reverse => zero,
                    Shuffle => {
                        let seed = self.randomize_word()?;
                        self.integer_of_width(&seed, 64, false)?
                    }
                    Sort | Rsort => self.constant64(u64::from(layout.signed)),
                    _ => {
                        let (index, mask) = self.container_index(&args[1], &layout, op)?;
                        index_mask = mask;
                        index
                    }
                };
                let (value, mask) = if matches!(op, Set | Insert | PushFront | PushBack) {
                    self.container_element(args.last().unwrap(), &layout)?
                } else {
                    (zero, zero)
                };
                // Arguments can mutate the receiver (e.g. q.push_back(q.pop_front())).
                // Read its current contents and derive positions only after evaluating them.
                let handle = if let Some((field, owner)) = property {
                    let offset = self.constant64(u64::from(field.offset));
                    let count = self.constant64(u64::from(field.bytes()));
                    self.heap_call(celox_heap::ops::OBJECT_LOAD, &[owner, offset, count])
                } else {
                    self.handle(&args[0])?
                };
                let index = match op {
                    PushBack => self.heap_call(code(heap::LEN), &[handle]),
                    PopBack => {
                        let size = self.heap_call(code(heap::LEN), &[handle]);
                        let one = self.constant64(1);
                        let index = self.b.alloc_bit(64, false);
                        self.b
                            .emit(SIRInstruction::Binary(index, size, BinaryOp::Sub, one));
                        index
                    }
                    _ => index,
                };
                if matches!(op, First | Last | Next | Prev) {
                    let traversal = match op {
                        First => heap::FIRST,
                        Last => heap::LAST,
                        Next => heap::NEXT,
                        _ => heap::PREV,
                    };
                    // A wildcard key has the width of the selected numerical value.
                    let wildcard_width =
                        if layout.kind.wildcard_index() {
                            Some(original_key_width.ok_or_else(|| {
                                unsupported("width of a wildcard traversal output")
                            })?)
                        } else {
                            None
                        };
                    let traversal_reg =
                        self.constant64(traversal | (wildcard_width.unwrap_or(0) as u64) << 8);
                    let exists =
                        self.heap_call(code(heap::ITER_VALID), &[handle, index, traversal_reg]);
                    let exists = if matches!(op, Next | Prev) {
                        let valid = self.b.alloc_bit(1, false);
                        self.b.emit(SIRInstruction::Binary(
                            valid,
                            index_mask,
                            BinaryOp::Eq,
                            zero,
                        ));
                        let known = self.b.alloc_bit(64, false);
                        self.b.emit(SIRInstruction::Mux(known, valid, exists, zero));
                        known
                    } else {
                        exists
                    };
                    let target = args[1].clone();
                    self.when(exists, |this| {
                        let mut key = this.heap_call(code(traversal), &[handle, index]);
                        let key_width = if string_key {
                            celox_design::HANDLE_WIDTH
                        } else if let Some(width) = wildcard_width {
                            key = this.wide_key_value(key, width, false, true);
                            width
                        } else if let Some((width, signed)) = wide {
                            key = this.wide_key_value(key, width, signed, false);
                            width
                        } else {
                            64
                        };
                        let (id, key_name) =
                            this.m.temp("container_key", key_width, signed_key, false);
                        if string_key {
                            this.m.variables.get_mut(&id).unwrap().value_kind =
                                celox_design::ValueKind::StrRef;
                        }
                        let value = this.b.alloc_bit(key_width, signed_key);
                        this.b.emit(SIRInstruction::Slice(value, key, 0, key_width));
                        this.store(id, SIROffset::Static(0), key_width, value);
                        let sv::ir::Expr::Ident(target) = target else {
                            return Err(unsupported("associative index output"));
                        };
                        this.assign(
                            &sv::ir::LValue::Ident(target),
                            &sv::ir::Expr::Ident(key_name),
                        )
                    })?;
                    let narrow = match layout.kind {
                        ContainerKind::Associative {
                            key_width: Some(key_width),
                            string: false,
                            ..
                        } => original_key_width.is_some_and(|width| width < key_width as usize),
                        _ => false,
                    };
                    if narrow {
                        let minus_one = self.constant64(u64::MAX);
                        let status = self.b.alloc_bit(64, false);
                        self.b
                            .emit(SIRInstruction::Mux(status, exists, minus_one, zero));
                        status
                    } else {
                        exists
                    }
                } else if op == Size {
                    self.heap_call(code(heap::LEN), &[handle])
                } else if op == Exists {
                    let exists = self.heap_call(code(heap::EXISTS), &[handle, index]);
                    let valid = self.b.alloc_bit(1, false);
                    self.b.emit(SIRInstruction::Binary(
                        valid,
                        index_mask,
                        BinaryOp::Eq,
                        zero,
                    ));
                    let result = self.b.alloc_bit(64, false);
                    self.b
                        .emit(SIRInstruction::Mux(result, valid, exists, zero));
                    result
                } else {
                    if element_result {
                        let value = self.heap_call(code(heap::GET), &[handle, index, index_mask]);
                        let value = self.filled_element(&layout, value)?;
                        let mask = if four_state {
                            self.heap_call(code(heap::GET_MASK), &[handle, index, index_mask])
                        } else {
                            zero
                        };
                        let result = self.container_join(value, mask, width, four_state);
                        self.store(temp, SIROffset::Static(0), width, result);
                    }
                    if op.mutates() {
                        let valid = self.b.alloc_bit(1, false);
                        self.b.emit(SIRInstruction::Binary(
                            valid,
                            index_mask,
                            BinaryOp::Eq,
                            zero,
                        ));
                        let receiver = args[0].clone();
                        self.when(valid, |this| {
                            let opcode = match op {
                                Set => heap::SET,
                                Insert | PushFront | PushBack => heap::INSERT,
                                Clear => heap::CLEAR,
                                Shuffle => heap::SHUFFLE,
                                Reverse => heap::REVERSE,
                                SwapNext => heap::SWAP_NEXT,
                                Sort => heap::SORT,
                                Rsort => heap::RSORT,
                                _ => heap::DELETE,
                            };
                            let mut updated = if op == Set
                                && (!this.m.four_state || layout.two_state)
                            {
                                this.heap_call(code(heap::SET_KNOWN), &[handle, index, value])
                            } else {
                                let updated = this.heap_call(code(opcode), &[handle, index, value]);
                                if matches!(op, Set | Insert | PushFront | PushBack) {
                                    this.heap_call(code(heap::SET_MASK), &[updated, index, mask])
                                } else {
                                    updated
                                }
                            };
                            // REF_REFRESH can mutate a cell independently of
                            // the stored handle. With no possible aliases, keep
                            // ordinary memory writes visible as value operations
                            // to the scheduler (no extra Active-region settle).
                            if op == Set
                                && (!this.m.no_element_references
                                    || !matches!(layout.kind, ContainerKind::Associative { .. }))
                            {
                                updated =
                                    this.heap_call(code(heap::REF_REFRESH), &[updated, index]);
                                this.property_stored(&cell_field(&layout));
                            } else if layout.kind == ContainerKind::Dynamic
                                && matches!(op, Reverse | Sort | Rsort | Shuffle | SwapNext)
                            {
                                // Reordering can change a live element reference.
                                this.property_stored(&cell_field(&layout));
                            }
                            if let Some((field, owner)) = property {
                                let place = this.constant64(
                                    u64::from(field.offset) | u64::from(field.bytes()) << 32,
                                );
                                this.heap_call(
                                    celox_heap::ops::OBJECT_STORE,
                                    &[owner, place, updated],
                                );
                                this.property_stored(&field);
                                return Ok(());
                            }
                            let (id, updated_name) =
                                this.m.temp("container_update", 32, false, false);
                            this.m.variables.get_mut(&id).unwrap().value_kind =
                                celox_design::ValueKind::ObjRef;
                            let narrow = this.b.alloc_bit(32, false);
                            this.b.emit(SIRInstruction::Slice(narrow, updated, 0, 32));
                            this.store(id, SIROffset::Static(0), 32, narrow);
                            this.container_write_back(&receiver, sv::ir::Expr::Ident(updated_name))
                        })?;
                    }
                    zero
                }
            }
        };
        if !element_result {
            let narrow = self.b.alloc_bit(width, signed);
            self.b.emit(SIRInstruction::Slice(narrow, result, 0, width));
            self.store(temp, SIROffset::Static(0), width, narrow);
        }
        Ok(sv::ir::Expr::Ident(name))
    }

    /// Evaluate the selector once at its full width. Only an outer dimension
    /// that needs the current container evaluates its operand (20.7).
    pub(super) fn array_dimension(
        &mut self,
        args: &[Option<sv::ir::Expr>],
    ) -> Result<sv::ir::Expr, sv::AnalyzerError> {
        let [Some(selector), values @ ..] = args else {
            return Err(unsupported("array dimension selector"));
        };
        let selector = self.heap_operand(selector, None, None)?;
        let (result, name) = self.m.temp("array_query", 32, true, self.m.four_state);
        let done = self.b.new_block();
        for (index, value) in values.iter().enumerate() {
            let matches = sv::ir::Expr::Binary {
                left: Box::new(selector.clone()),
                op: sv::ir::BinaryOp::EqCase,
                right: Box::new(sv::ir::Expr::Literal((index + 1).to_string())),
            };
            let cond = self.eval_truth(&matches)?.0;
            let selected = self.b.new_block();
            let next = self.b.new_block();
            self.b.seal_block(SIRTerminator::Branch {
                cond,
                true_block: (selected, vec![]),
                false_block: (next, vec![]),
            });
            self.b.switch_to_block(selected);
            if let Some(value) = value {
                let value = self.hoist(value)?;
                let word = self.eval(&value, Some((32, true)))?;
                self.store(result, SIROffset::Static(0), 32, word);
                self.b.seal_block(SIRTerminator::Jump(done, vec![]));
            } else {
                let message = if index == 0 {
                    "an associative dimension requires an integral index for an array query"
                } else {
                    "an inner variable-sized dimension cannot be queried"
                };
                let code = self.m.runtime_error(message.into());
                self.b.seal_block(SIRTerminator::Error(code));
            }
            self.b.switch_to_block(next);
        }
        let unknown = self.eval(&sv::ir::Expr::Literal("32'sbx".into()), Some((32, true)))?;
        self.store(result, SIROffset::Static(0), 32, unknown);
        self.b.seal_block(SIRTerminator::Jump(done, vec![]));
        self.b.switch_to_block(done);
        Ok(sv::ir::Expr::Ident(name))
    }

    /// The fixed-size unpacked array of `count` elements that the container
    /// in `args[0]` is assigned, read by `args[1]` (see
    /// [`ContainerOp::Fixed`]): the container is evaluated once and checked
    /// to have `count` elements, and the reads take the checked handle.
    fn container_fixed(
        &mut self,
        layout: ContainerLayout,
        count: u32,
        args: &[Option<sv::ir::Expr>],
    ) -> Result<sv::ir::Expr, sv::AnalyzerError> {
        let [Some(source), Some(elements)] = args else {
            return Err(unsupported("fixed-size array of a container"));
        };
        let hoisted = self.hoist(source)?;
        let handle = self.handle(&hoisted)?;
        let count = self.constant64(u64::from(count));
        let parameter = self.container_parameter(&layout);
        let checked = if matches!(elements, sv::ir::Expr::Concat(_)) {
            // A fixed array expansion reads each element immediately. A
            // deferred heap fault would still let a DPI call see the
            // truncated or padded array before this process yields.
            let len = self.heap_call(encode(heap::LEN, parameter), &[handle]);
            let mismatch = self.b.alloc_bit(1, false);
            self.b
                .emit(SIRInstruction::Binary(mismatch, len, BinaryOp::Ne, count));
            self.fail_if(mismatch, celox_heap::Fault::ArraySize.to_string());
            handle
        } else {
            // A handle-only check may have caller-specific recovery.
            self.heap_call(encode(heap::SIZED, parameter), &[handle, count])
        };
        let (temp, name) = self.m.temp("fixed_source", 32, false, false);
        self.m.variables.get_mut(&temp).unwrap().value_kind = celox_design::ValueKind::ObjRef;
        let narrow = self.b.alloc_bit(32, false);
        self.b.emit(SIRInstruction::Slice(narrow, checked, 0, 32));
        self.store(temp, SIROffset::Static(0), 32, narrow);
        let elements = replace_expr(elements, source, &sv::ir::Expr::Ident(name));
        self.hoist(&elements)
    }

    /// A null handle can stand for a missing fixed row or a structure
    /// with declared member defaults. Only build it on the missing path.
    fn filled_element(
        &mut self,
        layout: &ContainerLayout,
        element: RegisterId,
    ) -> Result<RegisterId, sv::AnalyzerError> {
        if !layout.needs_element_default() {
            return Ok(element);
        }
        if let Some(fixed) = &layout.fixed_elements
            && !fixed.layout.needs_element_default()
        {
            let code = encode(heap::FILLED, self.container_parameter(&fixed.layout));
            let count = self.constant64(u64::from(fixed.count));
            return Ok(self.heap_call(code, &[element, count]));
        }
        let zero = self.constant64(0);
        let present = self.b.alloc_bit(1, false);
        self.b
            .emit(SIRInstruction::Binary(present, element, BinaryOp::Ne, zero));
        let missing = self.b.new_block();
        let result = self.b.alloc_bit(64, false);
        let join = self.b.new_block_with(vec![result]);
        self.b.seal_block(SIRTerminator::Branch {
            cond: present,
            true_block: (join, vec![element]),
            false_block: (missing, Vec::new()),
        });
        self.b.switch_to_block(missing);
        let full = self.default_element(layout)?;
        self.b.seal_block(SIRTerminator::Jump(join, vec![full]));
        self.b.switch_to_block(join);
        Ok(result)
    }

    /// Rows and boxed records are immutable values. All the missing
    /// elements at one level can share a single handle.
    fn default_element(
        &mut self,
        layout: &ContainerLayout,
    ) -> Result<RegisterId, sv::AnalyzerError> {
        if let Some(record) = default_record(layout) {
            return self.handle(&record);
        }
        let fixed = layout.fixed_elements.as_ref().expect("fixed row default");
        let code = encode(heap::FILLED, self.container_parameter(&fixed.layout));
        let count = self.constant64(u64::from(fixed.count));
        let zero = self.constant64(0);
        let row = self.heap_call(code, &[zero, count]);
        self.fill_null_elements(&fixed.layout, row)
    }

    fn fill_null_elements(
        &mut self,
        layout: &ContainerLayout,
        container: RegisterId,
    ) -> Result<RegisterId, sv::AnalyzerError> {
        if !layout.needs_element_default() {
            return Ok(container);
        }
        let default = self.default_element(layout)?;
        let code = encode(heap::FILL_NULL, self.container_parameter(layout));
        Ok(self.heap_call(code, &[container, default]))
    }

    /// `receiver` with the indices of the outer containers it reads, and the
    /// objects of their properties, evaluated into temporaries.
    fn freeze_receiver(
        &mut self,
        receiver: &sv::ir::Expr,
    ) -> Result<sv::ir::Expr, sv::AnalyzerError> {
        if let sv::ir::Expr::Call {
            callee: sv::ir::Callee::Checked { check, .. },
            args,
            ..
        } = receiver
            && let [Some(condition), Some(place)] = args.as_slice()
        {
            self.system_task(
                sv::ir::SystemTask::Assert,
                &[
                    sv::ir::SystemTaskArg::Expr(condition.clone()),
                    sv::ir::SystemTaskArg::Str(check.message().into()),
                ],
                None,
                None,
            )?;
            return self.freeze_receiver(place);
        }
        let sv::ir::Expr::Call {
            callee: sv::ir::Callee::Object(op),
            args,
            arg_order,
        } = receiver
        else {
            return Ok(receiver.clone());
        };
        let frozen = match **op {
            sv::ir::ObjectOp::Container {
                op: ContainerOp::Get,
                ..
            } => {
                let [Some(outer), Some(index)] = args.as_slice() else {
                    return Ok(receiver.clone());
                };
                let outer = self.freeze_receiver(outer)?;
                let mut index = index.clone();
                bind_queue_size(&mut index, &outer);
                let index = self.hoist(&index)?;
                vec![Some(outer), Some(index)]
            }
            sv::ir::ObjectOp::Load(_) => {
                let [Some(owner)] = args.as_slice() else {
                    return Ok(receiver.clone());
                };
                vec![Some(self.hoist(owner)?)]
            }
            _ => return Ok(receiver.clone()),
        };
        Ok(sv::ir::Expr::Call {
            callee: sv::ir::Callee::Object(op.clone()),
            args: frozen,
            arg_order: arg_order.clone(),
        })
    }

    /// Store the updated container `updated` where `receiver` read it: a
    /// variable, or an element of an outer container (`m[a]` of `m[a][b]`),
    /// which is set in turn (IEEE 1800-2023 7.4.5).
    fn container_write_back(
        &mut self,
        receiver: &sv::ir::Expr,
        updated: sv::ir::Expr,
    ) -> Result<(), sv::AnalyzerError> {
        match receiver {
            sv::ir::Expr::Ident(name) => {
                self.assign(&sv::ir::LValue::Ident(name.clone()), &updated)
            }
            sv::ir::Expr::Call {
                callee: sv::ir::Callee::Object(op),
                args,
                ..
            } if let sv::ir::ObjectOp::Load(field) = **op => {
                let [Some(owner)] = args.as_slice() else {
                    return Err(unsupported("array property receiver"));
                };
                self.object_call(
                    &sv::ir::ObjectOp::Store(field),
                    &[Some(owner.clone()), Some(updated)],
                )?;
                Ok(())
            }
            sv::ir::Expr::Call {
                callee: sv::ir::Callee::Object(op),
                args,
                ..
            } if matches!(
                **op,
                sv::ir::ObjectOp::Container {
                    op: ContainerOp::Get | ContainerOp::RefValue,
                    ..
                }
            ) =>
            {
                let sv::ir::ObjectOp::Container {
                    op: read,
                    ref layout,
                } = **op
                else {
                    unreachable!("matched a container read")
                };
                let [Some(outer), Some(index)] = args.as_slice() else {
                    return Err(unsupported("container element receiver"));
                };
                self.container_call(
                    if read == ContainerOp::RefValue {
                        ContainerOp::RefStore
                    } else {
                        ContainerOp::Set
                    },
                    layout.clone(),
                    &[Some(outer.clone()), Some(index.clone()), Some(updated)],
                )?;
                Ok(())
            }
            _ => Err(unsupported("container receiver must be a variable")),
        }
    }

    fn container_reduction(
        &mut self,
        op: ContainerOp,
        layout: ContainerLayout,
        receiver: &sv::ir::Expr,
        parameter: u64,
    ) -> Result<sv::ir::Expr, sv::AnalyzerError> {
        let field = match op {
            ContainerOp::WideReduction { field, .. } => Some(field),
            _ => None,
        };
        let (width, signed) = op.result_type(&layout);
        let four_state = self.m.four_state && field.map_or(!layout.two_state, |f| f.four_state);
        let operator = op.reduction().expect("a reduction method");
        let binary = binary_op_from_sv(operator, signed).expect("a reduction operator");
        let alloc = |b: &mut SIRBuilder<Addr>| {
            if four_state {
                b.alloc_logic(width)
            } else {
                b.alloc_bit(width, signed)
            }
        };
        let code = |opcode| encode(opcode, parameter);
        // Keep one immutable snapshot of the receiver throughout the traversal.
        let handle = self.handle(receiver)?;
        let zero = self.constant64(0);
        let one = self.constant64(1);
        let length = self.heap_call(code(heap::LEN), &[handle]);
        let associative = matches!(layout.kind, ContainerKind::Associative { .. });
        let first = if associative {
            self.heap_call(code(heap::FIRST), &[handle, zero])
        } else {
            zero
        };
        let seed = alloc(&mut self.b);
        let identity = match binary {
            BinaryOp::Mul => BigUint::from(1u8),
            BinaryOp::And => (BigUint::from(1u8) << width) - BigUint::from(1u8),
            _ => BigUint::zero(),
        };
        self.b
            .emit(SIRInstruction::Imm(seed, SIRValue::new(identity)));
        let remaining = self.b.alloc_bit(64, false);
        let key = self.b.alloc_bit(64, false);
        let accumulator = alloc(&mut self.b);
        let header = self.b.new_block_with(vec![remaining, key, accumulator]);
        let body = self.b.new_block();
        let result = alloc(&mut self.b);
        let exit = self.b.new_block_with(vec![result]);
        self.b
            .seal_block(SIRTerminator::Jump(header, vec![length, first, seed]));
        self.b.switch_to_block(header);
        let more = self.b.alloc_bit(1, false);
        self.b
            .emit(SIRInstruction::Binary(more, remaining, BinaryOp::Ne, zero));
        self.b.seal_block(SIRTerminator::Branch {
            cond: more,
            true_block: (body, Vec::new()),
            false_block: (exit, vec![accumulator]),
        });
        self.b.switch_to_block(body);
        let raw = self.heap_call(code(heap::GET), &[handle, key, zero]);
        let element = match field {
            Some(field) => self.load_field(raw, field),
            None => {
                let mask = if four_state {
                    self.heap_call(code(heap::GET_MASK), &[handle, key, zero])
                } else {
                    zero
                };
                self.container_join(raw, mask, width, four_state)
            }
        };
        let combined = alloc(&mut self.b);
        self.b.emit(SIRInstruction::Binary(
            combined,
            accumulator,
            binary,
            element,
        ));
        let next = if associative {
            self.heap_call(code(heap::NEXT), &[handle, key])
        } else {
            let next = self.b.alloc_bit(64, false);
            self.b
                .emit(SIRInstruction::Binary(next, key, BinaryOp::Add, one));
            next
        };
        let fewer = self.b.alloc_bit(64, false);
        self.b
            .emit(SIRInstruction::Binary(fewer, remaining, BinaryOp::Sub, one));
        self.b
            .seal_block(SIRTerminator::Jump(header, vec![fewer, next, combined]));
        self.b.switch_to_block(exit);
        // The accumulator starts at the operation's identity. Only explicit
        // legacy compatibility replaces an empty product/AND with zero.
        let value = if matches!(
            op,
            ContainerOp::LegacyReduceProduct
                | ContainerOp::LegacyReduceAnd
                | ContainerOp::WideReduction {
                    legacy_empty_zero: true,
                    ..
                }
        ) {
            let empty = self.b.alloc_bit(1, false);
            self.b
                .emit(SIRInstruction::Binary(empty, length, BinaryOp::Eq, zero));
            let empty_value = alloc(&mut self.b);
            self.b
                .emit(SIRInstruction::Imm(empty_value, SIRValue::new(0u8)));
            let value = alloc(&mut self.b);
            self.b
                .emit(SIRInstruction::Mux(value, empty, empty_value, result));
            value
        } else {
            result
        };
        let (temp, name) = self.m.temp("array_reduction", width, signed, four_state);
        self.store(temp, SIROffset::Static(0), width, value);
        Ok(sv::ir::Expr::Ident(name))
    }

    /// A conditional operator of container operands, [`ContainerOp::Conditional`]:
    /// a known condition selects the operand it evaluates; an ambiguous one
    /// evaluates both and takes their merge (IEEE 1800-2023 11.4.11).
    fn container_conditional(
        &mut self,
        layout: ContainerLayout,
        args: &[Option<sv::ir::Expr>],
    ) -> Result<sv::ir::Expr, sv::AnalyzerError> {
        let [
            Some(sv::ir::Expr::Mux {
                condition,
                then_expr,
                else_expr,
            }),
            comparison @ ..,
        ] = args
        else {
            return Err(unsupported("container conditional operand"));
        };
        let condition = self.hoist(condition)?;
        let condition = if procedural::may_write(then_expr) || procedural::may_write(else_expr) {
            sv::ir::Expr::Ident(self.save_truth(&condition)?)
        } else {
            condition
        };
        let (then_value, else_value) = self.mux_arms(
            &condition,
            &mut (),
            |this, ()| this.hoist(then_expr),
            |this, ()| this.hoist(else_expr),
        )?;
        let (temp, name) = self.m.temp("container", 32, false, false);
        self.m.variables.get_mut(&temp).unwrap().value_kind = celox_design::ValueKind::ObjRef;
        let (truth, unknown) = if self.m.four_state {
            let mut arena = SLTNodeArena::new();
            let mut consts = ConstCache::default();
            let node = self.expr_slt(&condition, None, &mut arena)?;
            let truth = slt_truth(&mut arena, node)?;
            let unknown = slt_truth_unknown(&mut arena, &mut consts, node)?;
            (
                self.lower_slt(&arena, truth)?,
                Some(self.lower_slt(&arena, unknown)?),
            )
        } else {
            (self.eval_truth(&condition)?.0, None)
        };
        let then_handle = self.handle(&then_value)?;
        let else_handle = self.handle(&else_value)?;
        let picked = self.b.alloc_bit(64, false);
        self.b
            .emit(SIRInstruction::Mux(picked, truth, then_handle, else_handle));
        self.store(temp, SIROffset::Static(0), 32, picked);
        if let Some(unknown) = unknown {
            let code = encode(heap::MERGE, self.container_parameter(&layout));
            self.when(unknown, |this| {
                let records = match comparison {
                    [] => this.constant64(0),
                    [Some(fields)] => this.integer_of_width(fields, 64, false)?,
                    _ => return Err(unsupported("container conditional comparison")),
                };
                let merged = this.heap_call(code, &[then_handle, else_handle, records]);
                let merged = this.fill_null_elements(&layout, merged)?;
                this.store(temp, SIROffset::Static(0), 32, merged);
                Ok(())
            })?;
        }
        Ok(sv::ir::Expr::Ident(name))
    }

    /// The heap index of key or position `key` of container `layout` for
    /// operation `op`, with the X/Z mask of its value.
    fn container_index(
        &mut self,
        key: &sv::ir::Expr,
        layout: &ContainerLayout,
        op: ContainerOp,
    ) -> Result<(RegisterId, RegisterId), sv::AnalyzerError> {
        let zero = self.constant64(0);
        if let ContainerKind::Associative { string: true, .. } = layout.kind {
            return Ok((self.handle(key)?, zero));
        }
        if layout.kind.wildcard_index() {
            return self.wide_key(key, None);
        }
        if let Some(index_type) = wide_key(layout) {
            return self.wide_key(key, Some(index_type));
        }
        let (width, signed) = key_context(layout.kind, op).expect("a typed index or position");
        let value = self.hoist(key)?;
        // Cast to the index type as for an assignment (7.8.4, 6.24.1).
        // Only the resulting key uses the index type's signedness.
        let reg = self.eval(&value, Some((width, self.expr_signed(&value))))?;
        let (raw, mask) = self.container_split(reg);
        let narrow = self.b.alloc_bit(width, signed);
        self.b.emit(SIRInstruction::Slice(narrow, raw, 0, width));
        let index = self.b.alloc_bit(64, false);
        self.b
            .emit(SIRInstruction::Unary(index, UnaryOp::Ident, narrow));
        if signed && width < 64 {
            let shift = self.constant64((64 - width) as u64);
            let shifted = self.b.alloc_bit(64, false);
            self.b
                .emit(SIRInstruction::Binary(shifted, index, BinaryOp::Shl, shift));
            let extended = self.b.alloc_bit(64, false);
            self.b.emit(SIRInstruction::Binary(
                extended,
                shifted,
                BinaryOp::Sar,
                shift,
            ));
            return Ok((extended, mask));
        }
        Ok((index, mask))
    }

    /// Encode the integral index, checking all four-state bits. A declared key
    /// supplies the evaluation context. A wildcard index evaluates at its own
    /// width and signedness before its bits become unsigned (7.8.1).
    fn wide_key(
        &mut self,
        expr: &sv::ir::Expr,
        index_type: Option<(usize, bool)>,
    ) -> Result<(RegisterId, RegisterId), sv::AnalyzerError> {
        let expr = self.hoist(expr)?;
        let context = index_type.map(|(width, _)| (width, self.expr_signed(&expr)));
        let reg = self.eval(&expr, context)?;
        let (width, signed) = index_type.unwrap_or_else(|| (self.b.register(&reg).width(), false));
        let logic = matches!(self.b.register(&reg), celox_sir::RegisterType::Logic { .. });
        let index = if logic {
            self.b.alloc_logic(width)
        } else {
            self.b.alloc_bit(width, signed)
        };
        self.b.emit(SIRInstruction::Slice(index, reg, 0, width));
        let (bits, unknown) = if logic {
            let bits = self.b.alloc_bit(width, signed);
            self.b
                .emit(SIRInstruction::Unary(bits, UnaryOp::ToTwoState, index));
            let known = self.b.alloc_bit(1, false);
            self.b
                .emit(SIRInstruction::Binary(known, index, BinaryOp::EqCase, bits));
            let unknown = self.b.alloc_bit(1, false);
            self.b
                .emit(SIRInstruction::Unary(unknown, UnaryOp::LogicNot, known));
            let wide = self.b.alloc_bit(64, false);
            self.b
                .emit(SIRInstruction::Unary(wide, UnaryOp::Ident, unknown));
            (bits, wide)
        } else {
            (index, self.constant64(0))
        };
        let mut buffer = self.heap_call(celox_heap::ops::NEW, &[]);
        for (low, high, bytes) in wide_key_chunks(width) {
            let part = self.b.alloc_bit(high - low, signed && high == width);
            self.b
                .emit(SIRInstruction::Slice(part, bits, low, high - low));
            let mut word = self.b.alloc_bit(64, false);
            self.b
                .emit(SIRInstruction::Unary(word, UnaryOp::Ident, part));
            if signed && high == width {
                if high - low < 64 {
                    let shift = self.constant64((64 - (high - low)) as u64);
                    let shifted = self.b.alloc_bit(64, false);
                    self.b
                        .emit(SIRInstruction::Binary(shifted, word, BinaryOp::Shl, shift));
                    word = self.b.alloc_bit(64, false);
                    self.b
                        .emit(SIRInstruction::Binary(word, shifted, BinaryOp::Sar, shift));
                }
                let top = self.constant64(1 << (bytes * 8 - 1));
                let flipped = self.b.alloc_bit(64, false);
                self.b
                    .emit(SIRInstruction::Binary(flipped, word, BinaryOp::Xor, top));
                word = flipped;
            }
            let count = self.constant64(bytes as u64);
            buffer = self.heap_call(celox_heap::ops::APPEND_BYTES, &[buffer, word, count]);
        }
        let code = encode(celox_heap::ops::KEY, u64::from(index_type.is_none()));
        Ok((self.heap_call(code, &[buffer]), unknown))
    }

    /// The `width`-bit index that [`heap::WIDE_KEY`] key `key` holds.
    fn wide_key_value(
        &mut self,
        key: RegisterId,
        width: usize,
        signed: bool,
        wildcard: bool,
    ) -> RegisterId {
        let mut offset = 0;
        let mut parts = Vec::new();
        for (low, high, bytes) in wide_key_chunks(width) {
            let start = self.constant64(if wildcard { (low / 8) as u64 } else { offset });
            let count = self.constant64(bytes as u64);
            offset += bytes as u64;
            let mut word = self.heap_call(
                encode(celox_heap::ops::KEY_BYTES, u64::from(wildcard)),
                &[key, start, count],
            );
            if signed && high == width {
                let top = self.constant64(1 << (bytes * 8 - 1));
                let unflipped = self.b.alloc_bit(64, false);
                self.b
                    .emit(SIRInstruction::Binary(unflipped, word, BinaryOp::Xor, top));
                word = unflipped;
            }
            let part = self.b.alloc_bit(high - low, false);
            self.b
                .emit(SIRInstruction::Slice(part, word, 0, high - low));
            parts.push(part);
        }
        let value = self.b.alloc_bit(width, signed);
        self.b.emit(SIRInstruction::Concat(value, parts));
        value
    }

    fn container_element(
        &mut self,
        expr: &sv::ir::Expr,
        layout: &ContainerLayout,
    ) -> Result<(RegisterId, RegisterId), sv::AnalyzerError> {
        let expr = self.hoist(expr)?;
        let value = self.eval(
            &expr,
            Some((layout.width as usize, self.expr_signed(&expr))),
        )?;
        if layout.two_state {
            let known = self.b.alloc_bit(layout.width as usize, layout.signed);
            self.b
                .emit(SIRInstruction::Unary(known, UnaryOp::ToTwoState, value));
            return Ok(self.container_split(known));
        }
        Ok(self.container_split(value))
    }

    // The heap uses one 64-bit word per plane. Zero-extend the whole
    // four-state value first so the unused high bits of both words are
    // clear, including for signed indices.
    pub(super) fn container_split(&mut self, reg: RegisterId) -> (RegisterId, RegisterId) {
        if !self.m.four_state
            || !matches!(self.b.register(&reg), celox_sir::RegisterType::Logic { .. })
        {
            return (self.heap_word(reg), self.constant64(0));
        }
        self.split_wide_planes(reg, 64)
    }

    pub(super) fn container_join(
        &mut self,
        value: RegisterId,
        mask: RegisterId,
        width: usize,
        four_state: bool,
    ) -> RegisterId {
        if !four_state {
            let reg = self.b.alloc_bit(width, false);
            self.b.emit(SIRInstruction::Slice(reg, value, 0, width));
            return reg;
        }
        let word = self.join_wide_planes(value, mask, 64);
        if width == 64 {
            return word;
        }
        let result = self.b.alloc_logic(width);
        self.b.emit(SIRInstruction::Slice(result, word, 0, width));
        result
    }
}

/// A nested queue select supplies its own implicit index. Its receiver,
/// like a function argument or cast, may still read the enclosing index.
fn queue_operands(callee: &sv::ir::Callee, count: usize) -> usize {
    use sv::ir::{Callee, ObjectOp};
    if let Callee::Object(op) = callee
        && matches!(
            op.as_ref(),
            ObjectOp::Container {
                op: ContainerOp::Get | ContainerOp::Slice | ContainerOp::IndexedSlice { .. },
                ..
            }
        )
    {
        count.min(1)
    } else {
        count
    }
}

pub(in crate::lowering) fn implicit_queue_size(index: &sv::ir::Expr) -> bool {
    use sv::ir::{Callee, Expr, ObjectOp};
    match index {
        Expr::Select { expr, .. } | Expr::Unary { expr, .. } | Expr::Resize { expr, .. } => {
            implicit_queue_size(expr)
        }
        Expr::Inside { expr, items } => {
            implicit_queue_size(expr)
                || items
                    .iter()
                    .flat_map(sv::ir::InsideItem::exprs)
                    .any(implicit_queue_size)
        }
        Expr::Concat(parts) | Expr::RepeatConcat { parts, .. } => {
            parts.iter().any(implicit_queue_size)
        }
        Expr::Binary { left, right, .. } => implicit_queue_size(left) || implicit_queue_size(right),
        Expr::Mux {
            condition,
            then_expr,
            else_expr,
        } => {
            implicit_queue_size(condition)
                || implicit_queue_size(then_expr)
                || implicit_queue_size(else_expr)
        }
        Expr::Call {
            callee: Callee::Object(op),
            args,
            ..
        } if args.is_empty()
            && matches!(
                op.as_ref(),
                ObjectOp::Container {
                    op: ContainerOp::Size,
                    ..
                }
            ) =>
        {
            true
        }
        Expr::Call { callee, args, .. } => args[..queue_operands(callee, args.len())]
            .iter()
            .flatten()
            .any(implicit_queue_size),
        Expr::Literal(_) | Expr::Ident(_) => false,
    }
}

/// Bind only the implicit uses of the enclosing queue. An explicit
/// .size() still evaluates its own receiver (6.20.7, 7.10).
pub(super) fn bind_queue_size(bound: &mut sv::ir::Expr, source: &sv::ir::Expr) {
    use sv::ir::{Callee, Expr, ObjectOp};
    let mut pending = vec![bound];
    while let Some(term) = pending.pop() {
        match term {
            Expr::Select { expr, .. } | Expr::Unary { expr, .. } | Expr::Resize { expr, .. } => {
                pending.push(expr)
            }
            Expr::Inside { expr, items } => {
                pending.push(expr);
                for item in items {
                    match item {
                        sv::ir::InsideItem::Value(value) => pending.push(value),
                        sv::ir::InsideItem::Range { low, high } => pending.extend([low, high]),
                    }
                }
            }
            Expr::Concat(parts) | Expr::RepeatConcat { parts, .. } => pending.extend(parts),
            Expr::Binary { left, right, .. } => {
                pending.push(left);
                pending.push(right);
            }
            Expr::Mux {
                condition,
                then_expr,
                else_expr,
            } => {
                pending.push(condition);
                pending.push(then_expr);
                pending.push(else_expr);
            }
            Expr::Call {
                callee: Callee::Object(op),
                args,
                ..
            } if args.is_empty()
                && matches!(
                    op.as_ref(),
                    ObjectOp::Container {
                        op: ContainerOp::Size,
                        ..
                    }
                ) =>
            {
                args.push(Some(source.clone()));
            }
            Expr::Call { callee, args, .. } => {
                let count = queue_operands(callee, args.len());
                pending.extend(args[..count].iter_mut().flatten());
            }
            Expr::Literal(_) | Expr::Ident(_) => {}
        }
    }
}

/// How a container operation reads its operand `index` of `count`, for the
/// hoisting of calls in its operands: every operation is classified here, so
/// that a new one states how it reads each operand.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::lowering) enum Operand {
    /// The container the operation updates or reads in place, or an output.
    Receiver,
    /// A container value.
    Container,
    /// The 64-bit record layout argument of an equality operation.
    Comparison,
    /// An element value.
    Element,
    /// A key or a position.
    Key,
    /// The size of a new dynamic array.
    Size,
    /// A bound of a slice, in its own context.
    Bound,
}

pub(in crate::lowering) fn operand(op: ContainerOp, index: usize, count: usize) -> Operand {
    use ContainerOp::*;
    match op {
        RefValue | RefStore => unreachable!("handled before operand conversion"),
        Equal | CaseEqual if index == 2 => Operand::Comparison,
        Literal | WithDefault => Operand::Element,
        // A keyed pattern's default comes first, then its keys and their
        // values in turn.
        Keyed { default } => {
            if default && index == 0 || (index + usize::from(default)) % 2 == 1 {
                Operand::Element
            } else {
                Operand::Key
            }
        }
        Merge
        | Conditional
        | Convert
        | ConvertElements { .. }
        | Concat
        | Bound { .. }
        | BitSize { .. }
        | Equal
        | CaseEqual
        | Fixed { .. }
        | LowestKey
        | HighestKey => Operand::Container,
        Position { .. } => Operand::Key,
        New if index == 0 => Operand::Size,
        New => Operand::Container,
        Slice | IndexedSlice { .. } if index == 0 => Operand::Container,
        Slice | IndexedSlice { .. } => Operand::Bound,
        First | Last | Next | Prev => Operand::Receiver,
        _ if index == 0 => Operand::Receiver,
        Set | Insert | PushFront | PushBack if index + 1 == count => Operand::Element,
        Shuffle
        | Reverse
        | SwapNext
        | Sort
        | Rsort
        | ReduceSum
        | ReduceProduct
        | ReduceAnd
        | LegacyReduceProduct
        | LegacyReduceAnd
        | ReduceOr
        | ReduceXor
        | WideReduction { .. }
        | Size
        | Get
        | Set
        | Clear
        | Delete
        | Insert
        | PushFront
        | PushBack
        | PopFront
        | PopBack
        | Exists => Operand::Key,
    }
}

/// `expr` with each occurrence of `from` replaced by `to`.
pub(in crate::lowering) fn replace_expr(
    expr: &sv::ir::Expr,
    from: &sv::ir::Expr,
    to: &sv::ir::Expr,
) -> sv::ir::Expr {
    use sv::ir::Expr;
    if expr == from {
        return to.clone();
    }
    let go = |expr: &Expr| Box::new(replace_expr(expr, from, to));
    match expr {
        Expr::Select {
            expr,
            msb,
            lsb,
            signed,
        } => Expr::Select {
            expr: go(expr),
            msb: msb.clone(),
            lsb: lsb.clone(),
            signed: *signed,
        },
        Expr::Concat(parts) => Expr::Concat(
            parts
                .iter()
                .map(|part| replace_expr(part, from, to))
                .collect(),
        ),
        Expr::Resize {
            expr,
            width,
            signed,
        } => Expr::Resize {
            expr: go(expr),
            width: *width,
            signed: *signed,
        },
        Expr::Unary { op, expr } => Expr::Unary {
            op: *op,
            expr: go(expr),
        },
        Expr::Binary { left, op, right } => Expr::Binary {
            left: go(left),
            op: *op,
            right: go(right),
        },
        Expr::Mux {
            condition,
            then_expr,
            else_expr,
        } => Expr::Mux {
            condition: go(condition),
            then_expr: go(then_expr),
            else_expr: go(else_expr),
        },
        Expr::Call {
            callee,
            args,
            arg_order,
        } => Expr::Call {
            callee: callee.clone(),
            args: args
                .iter()
                .map(|arg| arg.as_ref().map(|arg| replace_expr(arg, from, to)))
                .collect(),
            arg_order: arg_order.clone(),
        },
        _ => expr.clone(),
    }
}

/// Evaluation context for an index operand. Wildcard associative indices keep
/// their expression type. Typed associative indices are cast to the declared
/// key type (IEEE 1800-2023 7.8.4).
pub(in crate::lowering) fn key_context(
    kind: ContainerKind,
    op: ContainerOp,
) -> Option<(usize, bool)> {
    match kind {
        ContainerKind::Associative { string: true, .. } => Some((32, false)),
        ContainerKind::Associative {
            key_width, signed, ..
        } => key_width.map(|width| (width as usize, signed)),
        _ if matches!(op, ContainerOp::Get | ContainerOp::Set) => Some((64, true)),
        _ => Some((32, true)),
    }
}

/// The index type of an associative array of `layout` that is integral and
/// wider than 64 bits: its width and signedness.
pub(in crate::lowering) fn wide_key(layout: &ContainerLayout) -> Option<(usize, bool)> {
    match layout.kind {
        ContainerKind::Associative {
            key_width: Some(key_width),
            signed,
            string: false,
            object: false,
        } if key_width > 64 => Some((key_width as usize, signed)),
        _ => None,
    }
}

/// The parts of a `width`-bit index in the bytes of its [`heap::WIDE_KEY`]
/// key, most significant first: the bits `low..high` of the index that each
/// part holds in its `bytes` bytes. The first part holds the bytes that the
/// index does not fill, so it extends the index to whole bytes.
fn wide_key_chunks(width: usize) -> Vec<(usize, usize, usize)> {
    let bytes = width.div_ceil(8);
    let mut chunks = Vec::new();
    let mut high = bytes * 8;
    let mut count = bytes - (bytes - 1) / 8 * 8;
    while high > 0 {
        let low = high - count * 8;
        chunks.push((low, high.min(width), count));
        high = low;
        count = 8;
    }
    chunks
}
