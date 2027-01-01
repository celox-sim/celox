//! Evaluate heap container methods, including copy-on-write updates.
use super::*;
use celox_frontend_core::direct::{ContainerMethod, ObjectMethod};
use celox_heap::{
    containers as heap,
    ops::{self, encode},
};

/// Watched element writes carry a final change counter after the heap
/// arguments. Pop methods can instead have a lazy third (default row) operand.
pub(super) fn update_args(method: ContainerMethod, args: &[Expr]) -> (&[Expr], Option<&Expr>) {
    let ContainerMethod::Update { opcode, .. } = method else {
        return (args, None);
    };
    match (opcode, args) {
        (heap::SET, [_, _, _, counter]) => (&args[..3], Some(counter)),
        (
            heap::REVERSE | heap::SORT | heap::RSORT | heap::SHUFFLE | heap::SWAP_NEXT,
            [_, _, counter],
        ) => (&args[..2], Some(counter)),
        _ => (args, None),
    }
}

/// The object and index are evaluated once. The heap tracks a queue
/// element across moves, and a dynamic array position across reordering.
/// Replacing the sequence detaches the cell without destroying its value.
pub(super) struct Cell {
    receiver: Reference,
    layout: u64,
    counter: Option<usize>,
    pub(super) id: u32,
    pub(super) field: celox_frontend_core::direct::Field,
}

fn cell_field(layout: u64, width: usize) -> celox_frontend_core::direct::Field {
    celox_frontend_core::direct::Field {
        offset: 0,
        width,
        four_state: layout & heap::TWO_STATE == 0,
        nullable: false,
    }
}

/// A fixed array row retains its position in the array variable, even
/// when a whole-array assignment replaces the backing sequence.
pub(super) struct Row {
    receiver: Reference,
    layout: u64,
    position: u64,
}

/// Layout, captured key and mask, current parent handle, default row.
type Parent<'a> = (u64, u64, u64, u64, Option<&'a Expr>);

fn queue_index(expr: &Expr) -> bool {
    matches!(expr.op, Op::Container(ContainerMethod::QueueIndex, ..))
}

impl Eval<'_> {
    fn with_source(&mut self, source: u64, expr: &Expr) -> Exec<SIRValue> {
        self.with_array_source(SIRValue::new(source), expr)
    }

    fn with_array_source(&mut self, source: SIRValue, expr: &Expr) -> Exec<SIRValue> {
        let previous = self.fixed_source.replace(source);
        let value = self.expr(expr);
        self.fixed_source = previous;
        value
    }

    /// Read the current container at the captured position. A queue
    /// index may need this before the method arguments are evaluated.
    /// The update still reads it again afterwards.
    fn container_at(&mut self, mut id: u64, parents: &mut [Parent<'_>]) -> Exec<u64> {
        for (param, key, mask, parent, row) in parents {
            *parent = id;
            id = self
                .backend
                .heap
                .call(encode(heap::GET, *param), id, *key, *mask);
            if id == 0
                && let Some(row) = row
            {
                id = self
                    .expr(row)?
                    .payload
                    .to_u64()
                    .ok_or(SimulatorErrorCode::InternalError)?;
            }
        }
        Ok(id)
    }

    fn captured_key(
        &mut self,
        index: &Expr,
        receiver: &Reference,
        parents: &mut [Parent<'_>],
    ) -> Exec<SIRValue> {
        if !queue_index(index) {
            return self.expr(index);
        }
        let root = u64::from(objects::known(&self.read_reference(receiver, 32)));
        let queue = self.container_at(root, parents)?;
        self.with_source(queue, index)
    }

    pub(super) fn capture_element(
        &mut self,
        width: usize,
        layout: u64,
        fixed_row: bool,
        args: &[Expr],
    ) -> Exec<Reference> {
        let receiver = self.capture_reference(&args[0])?;
        let index = &args[1];
        if fixed_row {
            let position = self
                .expr(index)?
                .payload
                .to_u64()
                .ok_or(SimulatorErrorCode::InternalError)?;
            return Ok(Reference::Row(std::rc::Rc::new(Row {
                receiver,
                layout,
                position,
            })));
        }
        let id = self.attach_cell(&receiver, layout, index)?;
        Ok(Self::element_reference(receiver, layout, width, id, args))
    }

    pub(super) fn bound_cell(
        &mut self,
        width: usize,
        layout: u64,
        args: &[Expr],
    ) -> Exec<Reference> {
        let receiver = self.capture_reference(&args[0])?;
        let id = objects::known(&self.expr(&args[1])?);
        Ok(Self::element_reference(receiver, layout, width, id, args))
    }

    fn element_reference(
        receiver: Reference,
        layout: u64,
        width: usize,
        id: u32,
        args: &[Expr],
    ) -> Reference {
        let counter = args.get(2).and_then(|arg| match arg.op {
            Op::Read(slot) => Some(slot),
            _ => None,
        });
        Reference::Cell(std::rc::Rc::new(Cell {
            receiver,
            layout,
            id,
            counter,
            field: cell_field(layout, width),
        }))
    }

    fn attach_cell(&mut self, receiver: &Reference, layout: u64, index: &Expr) -> Exec<u32> {
        let index = self.captured_key(index, receiver, &mut [])?;
        let key = index
            .payload
            .to_u64()
            .ok_or(SimulatorErrorCode::InternalError)?;
        let invalid = u64::from(!index.mask.is_zero());
        let source = u64::from(objects::known(&self.read_reference(receiver, 32)));
        let id = self
            .backend
            .heap
            .call(encode(heap::REF_CELL, layout), source, key, invalid);
        if invalid == 0 {
            let updated = self
                .backend
                .heap
                .call(encode(heap::REF_ATTACH, layout), source, key, id);
            if updated != source {
                // An associative array can gain a new element during binding.
                self.write_reference(
                    receiver.clone(),
                    SIRValue::new(updated),
                    heap::associative(layout),
                );
            }
        }
        Ok(id as u32)
    }

    pub(super) fn write_cell(&mut self, cell: &Cell, value: SIRValue, notify: bool) {
        self.store_field(cell.id, &cell.field, &value);
        if notify && let Some(slot) = cell.counter {
            self.bump_property(slot);
        }
        let current = self.read_reference(&cell.receiver, 32);
        let source = u64::from(objects::known(&current));
        if heap::associative(cell.layout) {
            let updated = self.backend.heap.call(
                encode(heap::REF_COMMIT, cell.layout),
                source,
                u64::from(cell.id),
                0,
            );
            if updated != source {
                self.write_reference(cell.receiver.clone(), SIRValue::new(updated), notify);
            }
            return;
        }
        let index = self.backend.heap.call(
            encode(heap::REF_INDEX, cell.layout),
            source,
            u64::from(cell.id),
            0,
        );
        if index == u64::MAX {
            return;
        }
        // Read back the value converted to the element's two or four states.
        let value = self.load_field(cell.id, &cell.field);
        self.store_element(&cell.receiver, cell.layout, source, index, value, notify);
    }

    pub(super) fn read_row(&mut self, row: &Row) -> SIRValue {
        let source = u64::from(objects::known(&self.read_reference(&row.receiver, 32)));
        let mut get = |op| {
            self.backend
                .heap
                .call(encode(op, row.layout), source, row.position, 0)
        };
        SIRValue::new_four_state(get(heap::GET), get(heap::GET_MASK))
    }

    pub(super) fn write_row(&mut self, row: &Row, value: SIRValue, notify: bool) {
        if row.position != u64::MAX {
            let source = u64::from(objects::known(&self.read_reference(&row.receiver, 32)));
            self.store_element(
                &row.receiver,
                row.layout,
                source,
                row.position,
                value,
                notify,
            );
        }
    }

    fn store_element(
        &mut self,
        receiver: &Reference,
        layout: u64,
        source: u64,
        index: u64,
        value: SIRValue,
        notify: bool,
    ) {
        let word = |v: &BigUint| v.iter_u64_digits().next().unwrap_or_default();
        let updated = self.backend.heap.call(
            encode(heap::SET, layout),
            source,
            index,
            word(&value.payload),
        );
        let updated = self.backend.heap.call(
            encode(heap::SET_MASK, layout),
            updated,
            index,
            word(&value.mask),
        );
        self.write_reference(receiver.clone(), SIRValue::new(updated), notify);
    }

    // Convert the key to big-endian bytes. Sign extension fills the
    // unused bits of the high byte, then flipping its sign bit makes
    // lexical and signed numerical order agree.
    pub(super) fn integral_key(
        &mut self,
        value: &SIRValue,
        width: usize,
        signed: bool,
        wildcard: bool,
    ) -> u64 {
        let n = width.div_ceil(8);
        let mut bits = &value.payload & low_mask(width);
        if signed {
            if bits.bit((width - 1) as u64) {
                bits |= low_mask(n * 8) ^ low_mask(width);
            }
            bits ^= BigUint::from(1u8) << (n * 8 - 1);
        }
        let words = bits.to_u64_digits();
        let heap = &mut self.backend.heap;
        let buf = heap.call(ops::NEW, 0, 0, 0);
        for i in (0..n.div_ceil(8)).rev() {
            let word = words.get(i).copied().unwrap_or(0);
            heap.call(ops::APPEND_BYTES, buf, word, (n - i * 8).min(8) as u64);
        }
        heap.call(encode(ops::KEY, u64::from(wildcard)), buf, 0, 0)
    }

    pub(super) fn read_integral_key(
        &mut self,
        handle: u64,
        width: usize,
        signed: bool,
        wildcard: bool,
    ) -> BigUint {
        let n = width.div_ceil(8);
        let mut bits = BigUint::default();
        for i in (0..n).step_by(8) {
            let count = (n - i).min(8);
            let offset = if wildcard { i } else { n - i - count };
            let word = self.backend.heap.call(
                encode(ops::KEY_BYTES, u64::from(wildcard)),
                handle,
                offset as u64,
                count as u64,
            );
            bits |= BigUint::from(word) << (i * 8);
        }
        if signed {
            bits ^= BigUint::from(1u8) << (n * 8 - 1);
        }
        bits & low_mask(width)
    }

    fn traverse(
        &mut self,
        layout: u64,
        args: &[Expr],
        opcode: u64,
        key_width: Option<usize>,
        signed: bool,
    ) -> Exec<u64> {
        let target = &args[1];
        let Op::Read(slot) = target.op else {
            return Err(SimulatorErrorCode::InternalError);
        };
        let handle = self
            .expr(&args[0])?
            .payload
            .to_u64()
            .ok_or(SimulatorErrorCode::InternalError)?;
        let bits = key_width.unwrap_or(target.width);
        let wildcard = key_width.is_none();
        let encoded = layout & heap::WIDE_KEY != 0;
        let index = if matches!(opcode, heap::NEXT | heap::PREV) {
            let mut cursor = self.expr(target)?;
            if !cursor.mask.is_zero() {
                return Ok(0);
            }
            let width = if encoded { bits } else { 64 };
            if target.signed
                && target.width < width
                && cursor.payload.bit((target.width - 1) as u64)
            {
                cursor.payload |= low_mask(width) ^ low_mask(target.width);
            }
            if encoded {
                self.integral_key(&cursor, width, signed, wildcard)
            } else {
                cursor.payload.to_u64_digits().first().copied().unwrap_or(0)
            }
        } else {
            0
        };
        let check = if wildcard {
            opcode | (target.width as u64) << 8
        } else {
            opcode
        };
        let valid = self
            .backend
            .heap
            .call(encode(heap::ITER_VALID, layout), handle, index, check);
        if valid == 0 {
            return Ok(0);
        }
        let key = self
            .backend
            .heap
            .call(encode(opcode, layout), handle, index, 0);
        let mut value = if encoded {
            self.read_integral_key(key, bits, signed, wildcard)
        } else {
            BigUint::from(key)
        };
        let from = if encoded { bits } else { 64 };
        if signed && target.width > from && value.bit((from - 1) as u64) {
            value |= low_mask(target.width) ^ low_mask(from);
        }
        self.store(slot, SIRValue::new(value));
        Ok(if target.width < bits { u64::MAX } else { valid })
    }

    pub(super) fn container(
        &mut self,
        method: ContainerMethod,
        layout: u64,
        args: &[Expr],
        width: usize,
    ) -> Exec<SIRValue> {
        match method {
            ContainerMethod::Capture => {
                let receiver = self.capture_reference(&args[0])?;
                let id = self.attach_cell(&receiver, layout, &args[1])?;
                return Ok(SIRValue::new(id));
            }
            ContainerMethod::Reference => {
                // A read needs only the bound cell. Resolving its receiver
                // again can repeat selectors and attach new parent cells.
                let id = objects::known(&self.expr(&args[1])?);
                return Ok(self.load_field(id, &cell_field(layout, width)));
            }
            ContainerMethod::StoreReference => {
                let reference = self.capture_reference(&args[0])?;
                let value = self.expr(&args[1])?;
                self.store_reference(reference, value);
                return Ok(SIRValue::new(0u32));
            }
            _ => {}
        }
        if matches!(method, ContainerMethod::Convert)
            && let [source, elements] = args
        {
            let bits = self.expr(source)?;
            return self.with_array_source(bits, elements);
        }
        if let ContainerMethod::Fixed(count) = method {
            let handle = self.expr(&args[0])?;
            let handle = (&handle.payload ^ (&handle.payload & handle.mask))
                .to_u64()
                .ok_or(SimulatorErrorCode::InternalError)?;
            let checked =
                self.backend
                    .heap
                    .call(encode(heap::SIZED, layout), handle, u64::from(count), 0);
            return self.with_source(checked, &args[1]);
        }
        if matches!(method, ContainerMethod::QueueIndex) {
            if let [index, receiver] = args {
                let queue = u64::from(objects::known(&self.expr(receiver)?));
                return self.with_source(queue, index);
            }
            return self.expr(&args[0]);
        }
        if matches!(method, ContainerMethod::FixedSource) {
            return self
                .fixed_source
                .clone()
                .ok_or(SimulatorErrorCode::InternalError);
        }
        if let ContainerMethod::Position { left, right } = method {
            let index = self.expr(&args[0])?;
            let mut value = num_bigint::BigInt::from(index.payload);
            if args[0].signed && value.bit(args[0].width as u64 - 1) {
                value -= num_bigint::BigInt::from(1u8) << args[0].width;
            }
            let position = value
                .to_i128()
                .filter(|i| index.mask.is_zero() && (left.min(right)..=left.max(right)).contains(i))
                .map_or(u64::MAX, |i| i.abs_diff(left) as u64);
            return Ok(SIRValue::new(position));
        }
        if let ContainerMethod::IntegralKey { signed, wildcard } = method {
            let value = self.expr(&args[0])?;
            if !value.mask.is_zero() {
                return Ok(SIRValue::new_four_state(0u64, 1u64));
            }
            return Ok(SIRValue::new(self.integral_key(
                &value,
                args[0].width,
                signed,
                wildcard,
            )));
        }
        if let ContainerMethod::Traverse {
            opcode,
            signed,
            key_width,
        } = method
        {
            let status = self.traverse(layout, args, opcode, key_width, signed)?;
            return Ok(SIRValue::new(BigUint::from(status) & low_mask(width)));
        }
        if let ContainerMethod::Conditional = method {
            let [test, yes, no, comparison @ ..] = args else {
                return Err(SimulatorErrorCode::InternalError);
            };
            let value = self.expr(test)?;
            if crate::interpreter::logic_truth(&value, test.width) {
                return self.expr(yes);
            }
            if value.mask.is_zero() {
                return self.expr(no);
            }
            let a = self
                .expr(yes)?
                .payload
                .to_u64()
                .ok_or(SimulatorErrorCode::InternalError)?;
            let b = self
                .expr(no)?
                .payload
                .to_u64()
                .ok_or(SimulatorErrorCode::InternalError)?;
            let records = match comparison {
                [] => 0,
                [fields] => self
                    .expr(fields)?
                    .payload
                    .to_u64()
                    .ok_or(SimulatorErrorCode::InternalError)?,
                _ => return Err(SimulatorErrorCode::InternalError),
            };
            return Ok(SIRValue::new(self.backend.heap.call(
                encode(heap::MERGE, layout),
                a,
                b,
                records,
            )));
        }
        // Resolve the receiver's owner once before the arguments. Read
        // the current handle afterwards, e.g. for q.push_back(q.pop_front()).
        // A read through `$` takes the receiver as a value, as a
        // slice does. Use that same value for both size and element.
        let read_queue = matches!(method, ContainerMethod::Element { .. })
            && args.get(1).is_some_and(queue_index);
        let update = !read_queue
            && matches!(
                method,
                ContainerMethod::Update { .. }
                    | ContainerMethod::Element { .. }
                    | ContainerMethod::Call(heap::EXISTS)
            );
        let (args, counter) = update_args(method, args);
        let (args, default_row) = match (method, args) {
            (
                ContainerMethod::Element { .. } | ContainerMethod::Update { pop: true, .. },
                [_, _, row],
            ) => (&args[..2], Some(row)),
            _ => (args, None),
        };
        let mut receiver = args.first();
        let mut path = Vec::new();
        if matches!(method, ContainerMethod::Update { .. }) {
            while let Some(place) = receiver {
                match &place.op {
                    Op::Checked(site, test, inner) => {
                        if !self.test(test)? {
                            self.emit(*site, &[])?;
                        }
                        receiver = Some(inner);
                    }
                    Op::Container(ContainerMethod::Element { .. }, parent, parts) => {
                        path.push((*parent, &parts[1], parts.get(2)));
                        receiver = parts.first();
                    }
                    _ => break,
                }
            }
        }
        let destination = if update
            && let Some(place) = receiver
            && (matches!(method, ContainerMethod::Update { .. })
                || matches!(&place.op, Op::Object(op, _) if matches!(op.as_ref(), ObjectMethod::Load(_)))
                || matches!(place.op, Op::Container(ContainerMethod::Reference, ..)))
        {
            Some(self.capture_reference(place)?)
        } else {
            None
        };
        // Capture indices from the outermost container in source order.
        // The parent handles are read after the method arguments.
        let word = |v: &BigUint| v.to_u64().ok_or(SimulatorErrorCode::InternalError);
        let mut parents = Vec::with_capacity(path.len());
        for (param, key, row) in path.into_iter().rev() {
            let key = self.captured_key(
                key,
                destination
                    .as_ref()
                    .ok_or(SimulatorErrorCode::InternalError)?,
                &mut parents,
            )?;
            parents.push((param, word(&key.payload)?, word(&key.mask)?, 0, row));
        }
        let mut values = Vec::with_capacity(args.len());
        if update {
            values.push((0, 0));
        }
        for (i, arg) in args.iter().enumerate().skip(usize::from(update)) {
            if matches!(method, ContainerMethod::Slice) && i > 0
                || matches!(
                    method,
                    ContainerMethod::Call(heap::INDEXED_SLICE | heap::REVERSED_SLICE)
                ) && i == 1
            {
                // Use the source evaluated at position zero for `$`. An
                // inner slice or fixed conversion temporarily shadows it.
                let v = self.with_source(values[0].0, arg)?;
                // Keep the distance below zero when a slice starts
                // before the queue, e.g. q[-2 +: 3] selects q[0].
                let bound = if arg.signed && v.payload.bit(arg.width as u64 - 1) {
                    let signed = num_bigint::BigInt::from(v.payload)
                        - (num_bigint::BigInt::from(1u8) << arg.width);
                    signed.to_i64().unwrap_or(i64::MIN) as u64
                } else {
                    v.payload.to_u64().unwrap_or(u64::MAX).min(i64::MAX as u64)
                };
                values.push((bound, u64::from(!v.mask.is_zero())));
            } else {
                let v = if read_queue && i == 1 {
                    self.with_source(values[0].0, arg)?
                } else if update && i == 1 && queue_index(arg) {
                    self.captured_key(
                        arg,
                        destination
                            .as_ref()
                            .ok_or(SimulatorErrorCode::InternalError)?,
                        &mut parents,
                    )?
                } else {
                    self.expr(arg)?
                };
                values.push((word(&v.payload)?, word(&v.mask)?));
            }
        }
        if update {
            let handle = match &destination {
                Some(reference) => self.read_reference(reference, 32),
                None => self.expr(receiver.ok_or(SimulatorErrorCode::InternalError)?)?,
            };
            let id = self.container_at(word(&handle.payload)?, &mut parents)?;
            values[0].0 = id;
        }
        // A wide element is boxed. Read its full field before applying
        // the reduction, without narrowing the accumulator to a heap word.
        if let ContainerMethod::Reduce {
            op,
            empty_zero,
            associative,
            field,
        } = method
        {
            let source = values[0].0;
            let get = |this: &mut Self, op, index| {
                this.backend.heap.call(encode(op, layout), source, index, 0)
            };
            let len = get(self, heap::LEN, 0);
            let mut key = if associative {
                get(self, heap::FIRST, 0)
            } else {
                0
            };
            let mut acc = arrays::identity(op, width, empty_zero && len == 0);
            for _ in 0..len {
                let payload = get(self, heap::GET, key);
                let value = match field {
                    Some(field) => self.load_field(payload as u32, &field),
                    None => SIRValue::new_four_state(payload, get(self, heap::GET_MASK, key)),
                };
                acc = crate::interpreter::alu_binary(
                    &op,
                    &acc,
                    &value,
                    width,
                    width,
                    width,
                    false,
                    self.backend.four_state,
                )
                .map_err(error_code)?;
                key = if associative {
                    get(self, heap::NEXT, key)
                } else {
                    key + 1
                };
            }
            return Ok(acc);
        }
        let mut call = |op, a, b, c| self.backend.heap.call(encode(op, layout), a, b, c);
        let bits = u64::MAX >> (64 - width);
        let element = |value: u64, mask: u64| SIRValue::new_four_state(value & bits, mask & bits);
        let arg = |i: usize| values.get(i).copied().unwrap_or_default();
        let (a, am) = arg(0);
        let (b, bm) = arg(1);
        let (c, cm) = arg(2);
        let result = match method {
            ContainerMethod::Call(heap::EXISTS) if bm != 0 => 0,
            // An unknown position leaves every slot invalid. A queue
            // clips those slots, but a dynamic array must keep them.
            ContainerMethod::Call(op @ (heap::INDEXED_SLICE | heap::REVERSED_SLICE)) if bm != 0 => {
                call(op, a, i64::MAX as u64, c)
            }
            ContainerMethod::Call(heap::FIRST | heap::LAST)
                if self.backend.four_state && call(heap::LEN, a, 0, 0) == 0 =>
            {
                return Ok(element(bits, bits));
            }
            ContainerMethod::Call(op) => call(op, a & !am, b & !bm, c & !cm),
            ContainerMethod::Element { .. } => {
                let id = call(heap::GET, a, b, bm);
                if id == 0
                    && let Some(row) = default_row
                {
                    return self.expr(row);
                }
                return Ok(element(id, call(heap::GET_MASK, a, b, bm)));
            }
            ContainerMethod::Literal => {
                let mut id = call(heap::NEW, values.len() as u64, 0, 0);
                for (i, &(value, mask)) in values.iter().enumerate() {
                    let index = i as u64;
                    id = call(heap::SET, id, index, value);
                    id = call(heap::SET_MASK, id, index, mask);
                }
                id
            }
            ContainerMethod::Keyed { default } => {
                let mut id = if default {
                    call(heap::WITH_DEFAULT, 0, a, am)
                } else {
                    0
                };
                for pair in values[usize::from(default)..].as_chunks::<2>().0 {
                    let (index, unknown) = pair[0];
                    if unknown == 0 {
                        let (value, mask) = pair[1];
                        id = call(heap::SET, id, index, value);
                        id = call(heap::SET_MASK, id, index, mask);
                    }
                }
                id
            }
            ContainerMethod::Equal { case } => {
                let raw = call(
                    if case || !self.backend.four_state {
                        heap::CASE_EQUAL
                    } else {
                        heap::EQUAL
                    },
                    a,
                    b,
                    c,
                );
                return Ok(element(raw, raw >> 1));
            }
            ContainerMethod::Convert => {
                let len = call(heap::LEN, a, 0, 0);
                call(heap::NEW, len, a, 0)
            }
            ContainerMethod::Slice if bm | cm != 0 => 0,
            ContainerMethod::Slice => call(heap::SLICE, a, b, c),
            ContainerMethod::Capture
            | ContainerMethod::Reference
            | ContainerMethod::StoreReference
            | ContainerMethod::Conditional
            | ContainerMethod::Position { .. }
            | ContainerMethod::Fixed(_)
            | ContainerMethod::FixedSource
            | ContainerMethod::QueueIndex => unreachable!(),
            ContainerMethod::IntegralKey { .. } | ContainerMethod::Traverse { .. } => {
                unreachable!()
            }
            ContainerMethod::KeyBound { opcode, key_width } => {
                if self.backend.four_state && call(heap::LEN, a, 0, 0) == 0 {
                    return Ok(element(bits, bits));
                }
                let handle = call(opcode, a, 0, 0);
                // $low/$high return the low 32 bits, below the ordering bit.
                self.backend.heap.call(
                    ops::KEY_BYTES,
                    handle,
                    (key_width.div_ceil(8) - 4) as u64,
                    4,
                )
            }
            ContainerMethod::Update { opcode, back, pop } => {
                if bm != 0 {
                    return Ok(SIRValue::new(a));
                }
                let key = if opcode == heap::SHUFFLE {
                    u64::from(super::objects::mix(b as u32))
                } else if back {
                    let n = call(heap::LEN, a, 0, 0);
                    n.wrapping_sub(u64::from(opcode == heap::DELETE))
                } else {
                    b
                };
                let popped = pop
                    .then(|| element(call(heap::GET, a, key, 0), call(heap::GET_MASK, a, key, 0)));
                let mut id = call(opcode, a, key, c);
                if matches!(opcode, heap::SET | heap::INSERT) {
                    id = call(heap::SET_MASK, id, key, cm);
                }
                if opcode == heap::SET {
                    id = call(heap::REF_REFRESH, id, key, 0);
                }
                let mut updated = id;
                for (param, key, mask, parent, _) in parents.into_iter().rev() {
                    if mask != 0 {
                        return Ok(popped.unwrap_or_else(|| SIRValue::new(id)));
                    }
                    updated =
                        self.backend
                            .heap
                            .call(encode(heap::SET, param), parent, key, updated);
                    updated =
                        self.backend
                            .heap
                            .call(encode(heap::SET_MASK, param), updated, key, 0);
                    updated =
                        self.backend
                            .heap
                            .call(encode(heap::REF_REFRESH, param), updated, key, 0);
                }
                let handle = SIRValue::new(updated);
                self.store_reference(
                    destination.ok_or(SimulatorErrorCode::InternalError)?,
                    handle,
                );
                if let Some(counter) = counter {
                    self.property_changed(counter);
                }
                if let Some(value) = popped {
                    if value.payload.is_zero()
                        && let Some(row) = default_row
                    {
                        return self.expr(row);
                    }
                    return Ok(value);
                }
                id
            }
            ContainerMethod::Reduce { .. } => unreachable!(),
        };
        Ok(SIRValue::new(result & bits))
    }
}
