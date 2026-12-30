//! Object fields use little-endian words in the simulator heap. Four-state
//! planes are complemented there so zeroed storage represents X.
use super::*;
use celox_frontend_core::direct::{Field, ObjectMethod, URANDOM_INCREMENT, URANDOM_MULTIPLIER};

pub(super) fn known(value: &SIRValue) -> u32 {
    let word = |v: &BigUint| v.iter_u32_digits().next().unwrap_or_default();
    word(&value.payload) & !word(&value.mask)
}

/// Permute a process draw before using its low bits for randomization
/// or shuffling. This matches the compiled frontend's randomize_word.
pub(super) fn mix(mut word: u32) -> u32 {
    for (shift, multiplier) in [(16, 0x7feb352du32), (15, 0x846ca68bu32)] {
        word = (word ^ (word >> shift)).wrapping_mul(multiplier);
    }
    word ^ (word >> 16)
}

impl Eval<'_> {
    pub(super) fn property_changed(&mut self, counter: &Expr) {
        if let Op::Read(i) = counter.op {
            self.bump_property(i);
        }
    }

    pub(super) fn bump_property(&mut self, i: usize) {
        let changes = known(&self.read(i)).wrapping_add(1);
        self.store(i, SIRValue::new(changes));
    }

    fn draw(&mut self, seed: Option<u32>) -> Exec<u32> {
        let (state, initial) = self.random.ok_or(SimulatorErrorCode::InternalError)?;
        let saved = self.backend.get_as::<u64>(state);
        let seed = seed.unwrap_or(if saved == 0 { initial } else { saved as u32 });
        let next = seed
            .wrapping_mul(URANDOM_MULTIPLIER)
            .wrapping_add(URANDOM_INCREMENT);
        // A seeded zero is distinct from an untouched stream.
        self.backend.set(state, (1u64 << 32) | u64::from(next));
        Ok(next)
    }

    fn uniform(&mut self, args: &[Expr]) -> Exec<SIRValue> {
        use celox_runtime::distribution::uniform_int;
        let Some(target) = args.first() else {
            let state = self
                .signed_random
                .ok_or(SimulatorErrorCode::InternalError)?;
            let mut seed = self.backend.get_as::<u64>(state) as i32;
            let value = uniform_int(&mut seed, i32::MIN, i32::MAX);
            self.backend.set(state, u64::from(seed as u32));
            return Ok(SIRValue::new(value as u32));
        };
        let dest = self.capture_reference(target)?;
        let original = self.read_reference(&dest, target.width);
        let mut word = known(&original);
        let width = target.width;
        if target.signed && width < 32 && word & (1 << (width - 1)) != 0 {
            word |= u32::MAX << width;
        }
        let mut seed = word as i32;
        let (low, high) = match args {
            [_, a, b] => (known(&self.expr(a)?) as i32, known(&self.expr(b)?) as i32),
            [_] => (i32::MIN, i32::MAX),
            _ => return Err(SimulatorErrorCode::InternalError),
        };
        let value = uniform_int(&mut seed, low, high);
        if low < high {
            let mut bits = BigUint::from(seed as u32);
            if width > 32 && seed < 0 {
                bits |= low_mask(width) ^ low_mask(32);
            }
            self.store_reference(dest, SIRValue::new(bits));
        } else {
            // Bounds can themselves write the seed. Copy out the input
            // captured before either bound, including any high bits.
            self.store_reference(dest, original);
        }
        Ok(SIRValue::new(value as u32))
    }

    fn solve_inputs<'a>(&mut self, args: impl Iterator<Item = &'a Expr>) -> Exec<Vec<u64>> {
        args.map(|arg| {
            let v = self.expr(arg)?;
            (&v.payload ^ (&v.payload & &v.mask))
                .to_u64()
                .ok_or(SimulatorErrorCode::InternalError)
        })
        .collect()
    }

    fn scope_solve(
        &mut self,
        program: &celox_heap::randomization::Program,
        args: &[Expr],
    ) -> Exec<SIRValue> {
        let (targets, inputs) = args.split_at(program.fields.len());
        // Each call seeds a separate solver object from the calling process,
        // including check-only calls and unsuccessful solves.
        let id = self
            .backend
            .heap
            .new_object(celox_heap::SCOPE_RANDOMIZE_CLASS, targets.len() * 8);
        let seed = self.draw(None)?;
        self.backend.heap.seed_object(id, seed);
        let values = self.solve_inputs(inputs.iter())?;
        let success = self
            .backend
            .heap
            .randomize_object_with_inputs(id, program, false, &values);
        crate::backend::take_heap_fault(&mut self.backend.heap)?;
        if !success {
            return Ok(SIRValue::new(0u32));
        }
        for (target, field) in targets.iter().zip(&program.fields) {
            let value = self.load_field(
                id,
                &Field {
                    offset: field.offset as usize,
                    width: field.width as usize,
                    nullable: false,
                    four_state: false,
                },
            );
            match &target.op {
                Op::Read(slot) => self.store(*slot, value),
                Op::Object(method, args) => {
                    let ObjectMethod::Load(property) = &**method else {
                        return Err(SimulatorErrorCode::InternalError);
                    };
                    let owner = known(&self.expr(&args[0])?);
                    self.store_field(owner, property, &value);
                    if let Some(counter) = args.get(1) {
                        self.property_changed(counter);
                    }
                }
                _ => return Err(SimulatorErrorCode::InternalError),
            }
        }
        Ok(SIRValue::new(1u32))
    }

    fn randomize(&mut self, args: &[Expr], enumeration: bool) -> Exec<SIRValue> {
        let (targets, members) = args.split_at(if enumeration { 1 } else { args.len() });
        for target in targets {
            let Op::Read(dest) = target.op else {
                return Err(SimulatorErrorCode::InternalError);
            };
            let value = if enumeration {
                let count = members.len() as u32;
                // Reject the short remainder of the 32-bit domain so every
                // member corresponds to the same number of accepted draws.
                let threshold = count.wrapping_neg() % count;
                let index = loop {
                    let word = mix(self.draw(None)?);
                    if word >= threshold {
                        break (word % count) as usize;
                    }
                };
                self.expr(&members[index])?
            } else {
                let words = (0..target.width.div_ceil(32))
                    .map(|_| self.draw(None).map(mix))
                    .collect::<Exec<Vec<_>>>()?;
                SIRValue::new(BigUint::new(words))
            };
            self.store(dest, value);
        }
        Ok(SIRValue::new(1u8))
    }

    pub(super) fn object(&mut self, method: &ObjectMethod, args: &[Expr]) -> Exec<SIRValue> {
        use ObjectMethod::*;
        if let Extern {
            function,
            actuals,
            result,
        } = method
        {
            use celox_frontend_core::direct::DpiValue;
            use celox_sir::extern_abi::ExternValue;
            let mut strings = Vec::new();
            let mut words = [0u64; celox_sir::MAX_EXTERN_CALL_ARGUMENTS];
            for ((position, ty), expr) in actuals.iter().zip(args) {
                let value = self.expr(expr)?;
                let payload = value.payload.iter_u64_digits().next().unwrap_or(0);
                let mask = value.mask.iter_u64_digits().next().unwrap_or(0);
                words[*position] = match ty {
                    DpiValue::Scalar(ty) => {
                        let raw = if *ty == ExternValue::Logic {
                            payload
                        } else {
                            payload & !mask
                        };
                        ty.encode(raw, mask)
                    }
                    DpiValue::String => {
                        let c = std::ffi::CString::new(self.backend.heap.string(payload as u32))
                            .unwrap_or_default();
                        let ptr = c.as_ptr() as u64;
                        strings.push(c);
                        ptr
                    }
                };
            }
            // SAFETY: the analyzer supplies an integer-only signature.
            // The binding limits the arity and excludes adapter arguments.
            // Each string argument owns its bytes through the call and
            // result copy. The builder links this instance's table.
            let raw = unsafe {
                self.backend
                    .extern_functions
                    .call(*function, &words[..args.len()])
            };
            let (value, mask) = match result {
                None => (0, 0),
                Some(DpiValue::Scalar(ty)) => ty.decode(raw),
                Some(DpiValue::String) => {
                    let handle =
                        self.backend
                            .heap
                            .call(celox_heap::ops::DPI_FROM_C_STRING, raw, 0, 0);
                    (handle, 0)
                }
            };
            return Ok(SIRValue::new_four_state(value, mask));
        }
        if let Stream(op) = method {
            return self.heap_stream(op, args);
        }
        if matches!(method, Uniform) {
            return self.uniform(args);
        }
        if let Randomize { enumeration } = method {
            return self.randomize(args, *enumeration);
        }
        if let ScopeSolve(program) = method {
            return self.scope_solve(program, args);
        }
        let seeded = !args.is_empty();
        let mut args = args.iter();
        let a = args
            .next()
            .map(|e| self.expr(e))
            .transpose()?
            .unwrap_or_else(|| SIRValue::new(0u8));
        let id = known(&a);
        let result = match method {
            Coverage(operation) => {
                let mut operands = Vec::with_capacity(args.len());
                for arg in args {
                    operands.push(self.expr(arg)?);
                }
                return Ok(coverage(&mut self.backend.heap, operation, a, &operands));
            }
            Heap(op) => {
                let word = |v: SIRValue| {
                    (&v.payload ^ (&v.payload & &v.mask))
                        .to_u64()
                        .ok_or(SimulatorErrorCode::InternalError)
                };
                let b = match args.next() {
                    Some(e) => word(self.expr(e)?)?,
                    None => 0,
                };
                let c = match args.next() {
                    Some(e) => word(self.expr(e)?)?,
                    None => 0,
                };
                let result = self.backend.heap.call(*op, word(a)?, b, c);
                if let Some(out) = args.next() {
                    let dest = self.capture_reference(out)?;
                    let status = self
                        .backend
                        .heap
                        .call(celox_heap::ops::UVM_RE_LAST_EXEC, 0, 0, 0);
                    self.store_reference(dest, SIRValue::new(status as u32));
                }
                return Ok(SIRValue::new(result));
            }
            Register(class, reg) => {
                self.backend.heap.register_program(*class, reg.clone());
                0
            }
            StaticBlocks(class, blocks) => {
                self.backend
                    .heap
                    .register_static_blocks(*class, blocks.clone());
                0
            }
            ScopeSolve(_) => unreachable!(),
            Solve {
                inputs,
                program,
                arguments,
            } => {
                let check =
                    known(&self.expr(args.next().ok_or(SimulatorErrorCode::InternalError)?)?) != 0;
                let values = self.solve_inputs(args.by_ref().take(*inputs))?;
                let success = if *arguments {
                    self.backend
                        .heap
                        .solve_arguments(id, program, check, &values)
                } else {
                    self.backend
                        .heap
                        .randomize_object_with_inputs(id, program, check, &values)
                };
                crate::backend::take_heap_fault(&mut self.backend.heap)?;
                if !arguments {
                    for counter in args {
                        self.property_changed(counter);
                    }
                }
                u32::from(success)
            }
            Extern { .. } | Stream(_) | Uniform | Randomize { .. } => unreachable!(),
            Random { range: false } => self.draw(seeded.then_some(id))?,
            Random { range: true } => {
                let b = match args.next() {
                    Some(e) => known(&self.expr(e)?),
                    None => 0,
                };
                let low = id.min(b);
                let span = u64::from(id.max(b) - low) + 1;
                low + ((u64::from(self.draw(None)?) * span) >> 32) as u32
            }
            New {
                class,
                size,
                handles,
            } => {
                let object = self.backend.heap.new_object(*class, *size);
                let seed = self.draw(None)?;
                self.backend.heap.seed_object(object, seed);
                for &(offset, kind) in handles {
                    self.backend.heap.declare_handle(object, offset, kind);
                }
                object
            }
            Copy => self.backend.heap.copy_object(id),
            ClassOf => self.backend.heap.class_of(id),
            Load(field) => return Ok(self.load_field(id, field)),
            Store(field) => {
                let value = self.expr(args.next().ok_or(SimulatorErrorCode::InternalError)?)?;
                self.store_field(id, field, &value);
                if let Some(counter) = args.next() {
                    self.property_changed(counter);
                }
                0
            }
            Box { size, fields } => {
                let object = self
                    .backend
                    .heap
                    .new_object(celox_heap::RECORD_CLASS, *size);
                let mut shift = 0;
                for (f, h) in fields.iter().rev() {
                    if let Some(kind) = h {
                        // An array of strings occupies one field, but each
                        // handle in its payload is a separate edge for GC.
                        for bit in (0..f.width).step_by(celox_design::HANDLE_WIDTH) {
                            let offset = f.offset + bit / 8;
                            self.backend
                                .heap
                                .declare_handle(object, offset as u32, *kind);
                        }
                    }
                    let part = SIRValue::new_four_state(&a.payload >> shift, &a.mask >> shift);
                    self.store_field(object, f, &part);
                    shift += f.width;
                }
                self.backend.heap.finish_record(object)
            }
            Unbox(fields) => {
                let mut result = SIRValue::new(0u8);
                for field in fields {
                    let v = self.load_field(id, field);
                    result.payload = (result.payload << field.width) | v.payload;
                    result.mask = (result.mask << field.width) | v.mask;
                }
                return Ok(result);
            }
        };
        Ok(SIRValue::new(result))
    }

    pub(super) fn load_field(&mut self, id: u32, field: &Field) -> SIRValue {
        let bytes = field.width.div_ceil(8);
        let bits = low_mask(field.width);
        let mut plane = |base: usize| {
            let mut value = BigUint::zero();
            if id != 0 || !field.nullable {
                for i in (0..bytes).step_by(8) {
                    let word = self.backend.heap.load(id, base + i, 8.min(bytes - i));
                    value |= BigUint::from(word) << (i * 8);
                }
            }
            value &= &bits;
            if field.four_state {
                value ^ &bits
            } else {
                value
            }
        };
        let payload = plane(field.offset);
        let mask = if field.four_state {
            plane(field.offset + bytes)
        } else {
            BigUint::zero()
        };
        SIRValue::new_four_state(payload, mask)
    }

    pub(super) fn store_field(&mut self, id: u32, field: &Field, value: &SIRValue) {
        let bytes = field.width.div_ceil(8);
        let bits = low_mask(field.width);
        let mut plane = |base: usize, word: BigUint| {
            let mut words = word.iter_u64_digits();
            for i in (0..bytes).step_by(8) {
                self.backend.heap.store(
                    id,
                    base + i,
                    8.min(bytes - i),
                    words.next().unwrap_or_default(),
                );
            }
        };
        if field.four_state {
            plane(field.offset, (&value.payload & &bits) ^ &bits);
            plane(field.offset + bytes, (&value.mask & &bits) ^ &bits);
        } else {
            plane(
                field.offset,
                &value.payload & (&bits ^ (&value.mask & &bits)),
            );
        }
    }
}

fn coverage(
    heap: &mut celox_heap::Heap,
    operation: &celox_frontend_core::direct::Coverage,
    owner: SIRValue,
    args: &[SIRValue],
) -> SIRValue {
    use celox_frontend_core::direct::Coverage::*;
    use celox_heap::coverage::{code, op};
    let word = |v: &BigUint| v.iter_u64_digits().next().unwrap_or_default();
    let bits = |v: &SIRValue| word(&v.payload) & !word(&v.mask);
    let key = bits(&owner);
    let value = match operation {
        Register(descriptor) => {
            heap.register_cover_type(key, descriptor.clone());
            0
        }
        New {
            class,
            size,
            handles,
        } => {
            let object = heap.new_cover_instance(key, *size, *class);
            for &(offset, kind) in handles {
                heap.declare_handle(object, offset, kind);
            }
            u64::from(object)
        }
        Call(opcode) => heap.call(*opcode, key, args.first().map_or(0, bits), 0),
        Write {
            operation,
            slot,
            width,
        } => {
            let mut values = args[0].payload.iter_u64_digits();
            let mut masks = args[0].mask.iter_u64_digits();
            for n in 0..width.div_ceil(64) {
                heap.call(
                    code(*operation, (*slot).into(), n as u64),
                    key,
                    values.next().unwrap_or_default(),
                    masks.next().unwrap_or_default(),
                );
            }
            0
        }
        Points { first, count } => {
            let call = |op| code(op, (*first).into(), (*count).into());
            if let Some(present) = args.get(1) {
                heap.call(call(op::PRESENT), key, bits(present), 0);
            }
            heap.call(
                call(op::POINTS),
                key,
                word(&args[0].payload),
                word(&args[0].mask),
            );
            0
        }
        Read {
            filter,
            slot,
            component,
            width,
            four_state,
        } => {
            let mut read = |plane: u64| {
                let mut data = BigUint::default();
                for n in 0..width.div_ceil(64) {
                    let (sub, selector) = if *filter {
                        (
                            op::FILTER_ITEM,
                            (u64::from(*component) & 0xff) | (n as u64) << 8 | plane << 23,
                        )
                    } else {
                        (op::FORMAL, 2 * n as u64 + plane)
                    };
                    let part = heap.call(code(sub, (*slot).into(), selector), key, 0, 0);
                    data |= BigUint::from(part) << (64 * n);
                }
                data & low_mask(*width)
            };
            return SIRValue::new_four_state(
                read(0),
                if *four_state {
                    read(1)
                } else {
                    BigUint::default()
                },
            );
        }
    };
    SIRValue::new(value)
}
