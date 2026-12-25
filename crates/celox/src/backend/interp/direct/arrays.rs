//! Iterate fixed arrays in declared order and heap arrays in snapshot order.
use super::*;
use crate::HashSet;
use crate::interpreter::{alu_binary, logic_truth};
use celox_frontend_core::direct::{ArrayCall, ArrayKey, ArrayMethod, ArraySource, Selection};
use celox_heap::{containers as heap, ops::encode};

fn word(n: &BigUint) -> Exec<u64> {
    n.to_u64().ok_or(SimulatorErrorCode::InternalError)
}

pub(super) fn identity(op: BinaryOp, width: usize, force_zero: bool) -> SIRValue {
    use celox_design::{FloatBinaryOp, FloatPrecision};
    SIRValue::new(match op {
        _ if force_zero => BigUint::default(),
        BinaryOp::Float {
            op: FloatBinaryOp::Mul,
            precision: FloatPrecision::F32,
        } => BigUint::from(1f32.to_bits()),
        BinaryOp::Float {
            op: FloatBinaryOp::Mul,
            precision: FloatPrecision::F64,
        } => BigUint::from(1f64.to_bits()),
        BinaryOp::Mul => BigUint::from(1u8),
        BinaryOp::And => low_mask(width),
        _ => BigUint::default(),
    })
}

/// The file reader takes a 64-bit address pattern. Check bounds against
/// the destination index type before narrowing, as the compiled memory
/// operand does. With a full-width unsigned key, a signed expression up
/// to one word wide contributes its sign-extended bit pattern.
fn memory_index(arg: &Expr, payload: BigUint, key: Option<(u32, bool)>) -> Option<i64> {
    let mut n = num_bigint::BigInt::from(payload);
    if arg.signed && n.bit((arg.width - 1) as u64) {
        n -= num_bigint::BigInt::from(1u8) << arg.width;
    }
    let Some((bits, signed)) = key else {
        return n.to_i64();
    };
    if bits == 64 && !signed && arg.signed && arg.width <= 64 {
        return n.to_i64();
    }
    let n = n.to_i128()?;
    if !(1..=64).contains(&bits) {
        return None;
    }
    let limit = 1i128 << (bits - u32::from(signed));
    let low = if signed { -limit } else { 0 };
    (low..limit).contains(&n).then_some(n as i64)
}

// A range load can have a run per word. Convert each plane once and
// patch in file order, including repeated addresses and partial loads.
fn merge_memory_runs(value: &mut SIRValue, runs: &[celox_design::InitialStateWriteRun]) {
    let mut payload = value.payload.to_bytes_le();
    let mut mask = value.mask.to_bytes_le();
    for run in runs {
        let start = run.bit_offset;
        let end = start + run.bit_width;
        for (dst, src) in [
            (&mut payload, &run.value_bytes),
            (&mut mask, &run.mask_bytes),
        ] {
            if dst.len() < end.div_ceil(8) {
                dst.resize(end.div_ceil(8), 0);
            }
            if start.is_multiple_of(8) && end.is_multiple_of(8) {
                dst[start / 8..end / 8].copy_from_slice(src);
            } else {
                for (i, bit) in (start..end).enumerate() {
                    let next = (src[i / 8] >> (i % 8)) & 1;
                    let byte = &mut dst[bit / 8];
                    *byte = (*byte & !(1 << (bit % 8))) | (next << (bit % 8));
                }
            }
        }
    }
    value.payload = BigUint::from_bytes_le(&payload);
    value.mask = BigUint::from_bytes_le(&mask);
}

fn apply_memory_runs(
    image: &mut [u8],
    signal: SignalSlot,
    four: bool,
    runs: &[celox_design::InitialStateWriteRun],
) {
    use crate::backend::memory_image::write_initial_run_to_plane as write;
    for run in runs {
        if four {
            write(image, signal, false, run, &run.value_bytes);
            write(image, signal, true, run, &run.mask_bytes);
        } else if run.mask_bytes.iter().all(|&byte| byte == 0) {
            write(image, signal, false, run, &run.value_bytes);
        } else {
            let known: Vec<_> = run
                .value_bytes
                .iter()
                .zip(&run.mask_bytes)
                .map(|(&v, &m)| v & !m)
                .collect();
            write(image, signal, false, run, &known);
        }
    }
}

impl Eval<'_> {
    fn memory_filename(&mut self, arg: &Expr) -> Exec<Vec<u8>> {
        let handle = self
            .expr(arg)?
            .payload
            .to_u32()
            .ok_or(SimulatorErrorCode::InternalError)?;
        Ok(self.backend.heap.string(handle).to_owned())
    }

    pub(super) fn read_sequence(
        &mut self,
        load: &celox_frontend_core::direct::SequenceLoad,
        args: &[Expr],
    ) -> Exec<SIRValue> {
        let dynamic = !load.inline && load.source.is_empty();
        let filename = dynamic
            .then(|| self.memory_filename(&args[1]))
            .transpose()?;
        let addressing =
            celox_frontend_core::memory_file::decode_descriptor(&load.descriptor, b"", None)
                .ok_or(SimulatorErrorCode::InternalError)?
                .addressing;
        let key = match addressing {
            celox_design::MemoryFileAddressing::Associative {
                address_bits,
                signed,
                ..
            } => Some((address_bits, signed)),
            _ => None,
        };
        let mut range = celox_heap::memory_files::MemoryFileRange {
            start: 0,
            finish: 0,
            unknown: false,
            unrepresentable: false,
            sequence_len: 0,
        };
        for (slot, arg) in [&mut range.start, &mut range.finish]
            .into_iter()
            .zip(&args[1 + usize::from(dynamic)..])
        {
            let value = self.expr(arg)?;
            range.unknown |= !value.mask.is_zero();
            if let Some(index) = memory_index(arg, value.payload, key) {
                *slot = index;
            } else {
                range.unrepresentable = true;
            }
        }
        // Evaluate the owner once, after the filename and both addresses.
        let receiver = &args[0];
        let place = self.capture_reference(receiver)?;
        let current = self.read_reference(&place, receiver.width);
        let mut handle = word(&current.payload)?;
        let heap = &mut self.backend.heap;
        if key.is_none() {
            range.sequence_len = heap.call(encode(heap::LEN, load.layout), handle, 0, 0);
        }
        let reader = heap
            .memory_file_reader_mut()
            .ok_or(SimulatorErrorCode::InternalError)?;
        let data = if load.inline {
            reader.load_text(&load.descriptor, load.source.as_bytes(), Some(range))
        } else {
            reader.load(
                &load.descriptor,
                filename.as_deref().unwrap_or(load.source.as_bytes()),
                Some(range),
            )
        };
        for ((index, value), mask) in data.positions.into_iter().zip(data.values).zip(data.masks) {
            let (value, mask) = if load.four_state {
                (value, mask)
            } else {
                (value & !mask, 0)
            };
            // Match the keys used by ordinary container reads and writes.
            // A wildcard key has a canonical byte representation. A signed
            // index narrower than a machine word needs sign extension.
            let index = match key {
                Some(_) if load.layout & heap::WIDE_KEY != 0 => {
                    self.integral_key(&SIRValue::new(index), 64, false, true)
                }
                Some((bits @ 1..=63, true)) => {
                    let shift = 64 - bits;
                    (((index << shift) as i64) >> shift) as u64
                }
                _ => index,
            };
            let heap = &mut self.backend.heap;
            handle = heap.call(encode(heap::SET, load.layout), handle, index, value);
            handle = heap.call(encode(heap::SET_MASK, load.layout), handle, index, mask);
        }
        for (site, message) in load.reports.into_iter().zip([data.warning, data.error]) {
            if let Some(bytes) = message {
                self.emit(
                    site,
                    &[Expr {
                        width: 32,
                        signed: false,
                        op: Op::String(bytes),
                    }],
                )?;
            }
        }
        let value = SIRValue::new(handle);
        if matches!(receiver.op, Op::Object(..)) {
            self.store_reference(place, value.clone());
        }
        Ok(value)
    }

    // A blocking file load reads its destination only to preserve
    // untouched words. With pure indices and a private slot, applying
    // the runs in file order has exactly those semantics, even for a
    // short file or several writes to the same address.
    pub(super) fn assign_memory(&mut self, dest: usize, expr: &Expr) -> Exec {
        let Op::ReadMemory(load, args) = &expr.op else {
            return Err(SimulatorErrorCode::InternalError);
        };
        let in_place = self.references.is_empty()
            && self.working.is_none()
            && !self.observer.observed(dest)
            && self.signals[dest].width == expr.width
            && args.first().is_some_and(|arg| {
                matches!(arg.op,Op::Read(i) if i==dest) && arg.width == expr.width
            });
        if let Some(value) = self.load_memory(load, args, in_place.then_some(dest))? {
            self.store(dest, value);
        }
        Ok(())
    }

    pub(super) fn read_memory(
        &mut self,
        load: &celox_frontend_core::direct::FixedLoad,
        args: &[Expr],
    ) -> Exec<SIRValue> {
        self.load_memory(load, args, None)?
            .ok_or(SimulatorErrorCode::InternalError)
    }

    fn load_memory(
        &mut self,
        load: &celox_frontend_core::direct::FixedLoad,
        args: &[Expr],
        dest: Option<usize>,
    ) -> Exec<Option<SIRValue>> {
        let mut descriptor = load.descriptor.clone();
        let dynamic = load.text.is_none() && descriptor.file.is_empty();
        if dynamic {
            descriptor.file = String::from_utf8(self.memory_filename(&args[1])?).map_err(|_| {
                SimulatorErrorCode::Runtime {
                    message: "memory file name is not UTF-8".into(),
                    signals: vec![],
                }
            })?;
        }
        use celox_design::MemoryFileAddressing::{EnumRange, Range};
        let bounds = match &mut descriptor.addressing {
            Range { start, finish, .. } | EnumRange { start, finish, .. } => Some([start, finish]),
            celox_design::MemoryFileAddressing::Offset { .. } => None,
            _ => return Err(SimulatorErrorCode::InternalError),
        };
        // A dynamic filename is evaluated before sampling the destination.
        // Its conversion to a string cannot invalidate that sample. Only
        // the bounds run between the read and the write of the array.
        let indices = &args[1 + usize::from(dynamic)..];
        let dest = dest.filter(|_| indices.iter().all(comb_cache::pure));
        let mut result = if dest.is_some() {
            None
        } else {
            Some(self.expr(&args[0])?)
        };
        for (address, arg) in bounds.into_iter().flatten().zip(indices) {
            let bits = self.expr(arg)?;
            if !bits.mask.is_zero() {
                return Err(SimulatorErrorCode::Runtime {
                    message: "unknown memory address".into(),
                    signals: vec![],
                });
            }
            let mut value = num_bigint::BigInt::from(bits.payload);
            if arg.signed && value.bit((arg.width - 1) as u64) {
                value -= num_bigint::BigInt::from(1u8) << arg.width;
            }
            *address = value.to_i128().ok_or(SimulatorErrorCode::InternalError)?;
        }
        let data = if let Some(text) = &load.text {
            let task = if descriptor.radix == 16 {
                "$sreadmemh"
            } else {
                "$sreadmemb"
            };
            celox_frontend_core::memory_file::load_memory_text(&descriptor, task, text)
        } else {
            let files = self
                .backend
                .heap
                .memory_file_reader_mut()
                .and_then(|reader| {
                    reader
                        .as_any_mut()
                        .downcast_mut::<crate::HostMemoryFileReader>()
                })
                .ok_or(SimulatorErrorCode::InternalError)?
                .file_io_mut();
            celox_frontend_core::memory_file::load_memory_file(&descriptor, |path| {
                files.read_to_string(path)
            })
        };
        for (site, message) in load.reports.into_iter().zip([data.warning, data.error]) {
            if let Some(message) = message {
                self.emit(
                    site,
                    &[Expr {
                        width: 32,
                        signed: false,
                        op: Op::String(message.into_bytes()),
                    }],
                )?;
            }
        }
        if !data.runs.is_empty() {
            if let Some(i) = dest {
                let signal = self.signals[i];
                if data.runs.iter().any(|r| {
                    r.bit_offset
                        .checked_add(r.bit_width)
                        .is_none_or(|end| end > signal.width)
                }) {
                    return Err(SimulatorErrorCode::InternalError);
                }
                if let Some(program) = &mut self.backend.direct {
                    program.cache.signal(signal);
                }
                celox_runtime::backend::SimBackend::mark_vcd_signal(self.backend, signal);
                let four = self.backend.four_state && signal.is_4state;
                apply_memory_runs(self.backend.memory.as_mut_bytes(), signal, four, &data.runs);
            } else if let Some(value) = &mut result {
                merge_memory_runs(value, &data.runs);
            }
        }
        Ok(result)
    }

    pub(super) fn array(&mut self, call: &ArrayCall, width: usize) -> Exec<SIRValue> {
        // A projection may re-enter the same function and iterator.
        let saved: Vec<_> = call.locals().map(|slot| (slot, self.read(slot))).collect();
        let result = self.walk_array(call, width);
        for (slot, value) in saved {
            self.store_signal(self.signals[slot], value);
        }
        result
    }

    fn walk_array(&mut self, call: &ArrayCall, width: usize) -> Exec<SIRValue> {
        for (slot, rhs) in &call.captures {
            let value = self.expr(rhs)?;
            self.store_signal(self.signals[*slot], value);
        }
        let backward = matches!(
            call.method,
            ArrayMethod::Locate {
                selection: Selection::Find { backward: true, .. },
                ..
            }
        );
        let mut source = 0;
        let (mut position, step, len) = match call.source {
            ArraySource::Fixed { left, right } => {
                let (start, end) = if backward {
                    (right, left)
                } else {
                    (left, right)
                };
                let len = start
                    .abs_diff(end)
                    .checked_add(1)
                    .ok_or(SimulatorErrorCode::InternalError)?;
                (start, if start <= end { 1 } else { -1 }, len)
            }
            ArraySource::Container {
                layout,
                associative,
                ..
            } => {
                source = word(&self.expr(&call.array)?.payload)?;
                let mut fetch = |op| self.backend.heap.call(encode(op, layout), source, 0, 0);
                let len = fetch(heap::LEN);
                let start = if associative {
                    fetch(if backward { heap::LAST } else { heap::FIRST })
                } else if backward {
                    len.saturating_sub(1)
                } else {
                    0
                };
                (
                    i128::from(start),
                    if backward { -1 } else { 1 },
                    u128::from(len),
                )
            }
        };
        let mut acc = match call.method {
            ArrayMethod::Reduce { op, empty_zero } => identity(op, width, empty_zero && len == 0),
            ArrayMethod::Locate { .. } => SIRValue::new(0u8),
        };
        let mut queue = 0;
        let mut matches = 0;
        let mut seen = HashSet::default();
        let mut best = None;
        for n in 0..len {
            // Traversal uses the heap key handle. SystemVerilog exposes
            // the original integral index in the predicate and result.
            let pos = if let ArraySource::Container {
                encoded_key: Some((bits, signed, wildcard)),
                ..
            } = call.source
            {
                SIRValue::new(self.read_integral_key(position as u64, bits, signed, wildcard))
            } else {
                SIRValue::new(position as u128)
            };
            self.store_signal(self.signals[call.position], pos);
            if call.position != call.index {
                let position = self.read(call.position);
                self.store_signal(self.signals[call.index], position);
            }
            let item = match call.source {
                ArraySource::Fixed { .. } => self.expr(&call.array)?,
                ArraySource::Container { layout, .. } => {
                    let mut get = |op| {
                        self.backend
                            .heap
                            .call(encode(op, layout), source, position as u64, 0)
                    };
                    SIRValue::new_four_state(get(heap::GET), get(heap::GET_MASK))
                }
            };
            self.store_signal(self.signals[call.item], item);
            let key = self.expr(&call.projection)?;
            match &call.method {
                ArrayMethod::Reduce { op, .. } => {
                    acc = alu_binary(
                        op,
                        &acc,
                        &key,
                        width,
                        width,
                        width,
                        call.projection.signed,
                        self.backend.four_state,
                    )
                    .map_err(error_code)?;
                }
                ArrayMethod::Locate {
                    selection,
                    queue: layout,
                    result,
                } => {
                    let take = match *selection {
                        Selection::Find { .. } => logic_truth(&key, call.projection.width),
                        Selection::Unique(kind) => {
                            let mut key = key;
                            if matches!(kind, ArrayKey::Real) {
                                let value = f64::from_bits(word(&key.payload)?);
                                if value == 0.0 {
                                    key.payload = BigUint::default();
                                }
                                value.is_nan() || seen.insert(key)
                            } else {
                                seen.insert(key)
                            }
                        }
                        Selection::Extremum { key: kind, minimum } => {
                            if let Some((previous, _)) = &best {
                                if self.better(kind, minimum, &call.projection, &key, previous)? {
                                    best = Some((key, self.expr(result)?));
                                }
                            } else {
                                best = Some((key, self.expr(result)?));
                            }
                            false
                        }
                    };
                    if take {
                        let value = self.expr(result)?;
                        queue = self.append_element(*layout, queue, matches, value)?;
                        matches += 1;
                        if matches!(selection, Selection::Find { first: true, .. }) {
                            break;
                        }
                    }
                }
            }
            if n + 1 < len {
                position = match call.source {
                    ArraySource::Container {
                        layout,
                        associative: true,
                        ..
                    } => {
                        let op = if backward { heap::PREV } else { heap::NEXT };
                        i128::from(self.backend.heap.call(
                            encode(op, layout),
                            source,
                            position as u64,
                            0,
                        ))
                    }
                    _ => position + step,
                };
            }
        }
        if let ArrayMethod::Locate { queue: layout, .. } = call.method {
            if let Some((_, value)) = best {
                queue = self.append_element(layout, queue, 0, value)?;
            }
            return Ok(SIRValue::new(queue));
        }
        Ok(acc)
    }

    fn append_element(
        &mut self,
        layout: u64,
        queue: u64,
        index: u64,
        value: SIRValue,
    ) -> Exec<u64> {
        let id = self.backend.heap.call(
            encode(heap::INSERT, layout),
            queue,
            index,
            word(&value.payload)?,
        );
        Ok(self.backend.heap.call(
            encode(heap::SET_MASK, layout),
            id,
            index,
            word(&value.mask)?,
        ))
    }

    fn better(
        &self,
        kind: ArrayKey,
        minimum: bool,
        expr: &Expr,
        value: &SIRValue,
        best: &SIRValue,
    ) -> Exec<bool> {
        let (a, b) = if minimum {
            (value, best)
        } else {
            (best, value)
        };
        Ok(match kind {
            ArrayKey::String => {
                self.backend.heap.string(word(&a.payload)? as u32)
                    < self.backend.heap.string(word(&b.payload)? as u32)
            }
            ArrayKey::Real => f64::from_bits(word(&a.payload)?) < f64::from_bits(word(&b.payload)?),
            ArrayKey::Integral => {
                let op = if expr.signed {
                    BinaryOp::LtS
                } else {
                    BinaryOp::LtU
                };
                let less = alu_binary(
                    &op,
                    a,
                    b,
                    expr.width,
                    expr.width,
                    1,
                    expr.signed,
                    self.backend.four_state,
                )
                .map_err(error_code)?;
                logic_truth(&less, 1)
            }
        })
    }
}

#[test]
fn loaded_runs_update_only_selected_bits_in_both_strided_planes() {
    use celox_design::InitialStateWriteRun;
    let test = |four| {
        let signal = SignalSlot {
            offset: 3,
            width: 39,
            is_4state: four,
            array_layout: Some(crate::ir::SignalArrayLayout {
                element_width: 13,
                element_stride: 2,
                element_count: 3,
                plane_size: 10,
            }),
        };
        let mut data = [0x5au8; 26];
        let runs = [
            (13, 0x1234u16, 0x0800u16),
            (0, 0x1fff, 0x0710),
            (13, 0x1f89, 0x0181),
        ]
        .map(|(bit_offset, v, m)| InitialStateWriteRun {
            bit_offset,
            bit_width: 13,
            value_bytes: v.to_le_bytes().to_vec(),
            mask_bytes: m.to_le_bytes().to_vec(),
        });
        apply_memory_runs(&mut data, signal, four, &runs);
        let mut expected = [0x5au8; 26];
        for (word, v, m) in [(0usize, 0x1fffu16, 0x0710u16), (1, 0x1f89, 0x0181)] {
            let index = 3 + word * 2;
            let payload = if four { v } else { v & !m };
            expected[index..index + 2].copy_from_slice(&(0x4000 | payload).to_le_bytes());
            if four {
                expected[index + 10..index + 12].copy_from_slice(&(0x4000 | m).to_le_bytes());
            }
        }
        assert_eq!(data, expected);
    };
    test(true);
    test(false);
}

#[test]
fn memory_runs_preserve_gaps_masks_and_file_order() {
    use celox_design::InitialStateWriteRun;
    for width in [1, 7, 8, 13, 24, 65] {
        let mut actual = SIRValue::new_four_state(low_mask(width * 4), 5u8);
        let mut expected = actual.clone();
        let mut runs = Vec::new();
        for (word, data, mask) in [(2, 0xffu8, 0), (0, 0x31, 0xa1), (6, 0xa3, 0x14), (2, 0, 3)] {
            let bytes = |n: u8| {
                let mut plane = vec![0; width.div_ceil(8)];
                plane[0] = n;
                plane
            };
            let offset = word * width;
            runs.push(InitialStateWriteRun {
                bit_offset: offset,
                bit_width: width,
                value_bytes: bytes(data),
                mask_bytes: bytes(mask),
            });
            expected = Eval::merge_bits(
                expected,
                width * 7,
                offset,
                width,
                SIRValue::new_four_state(data, mask),
            );
        }
        merge_memory_runs(&mut actual, &runs);
        assert_eq!(actual, expected, "word width {width}");
    }
}

#[test]
fn packed_file_names_and_runtime_bounds_preserve_untouched_words() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("image.hex");
    std::fs::write(&path, "3a\n4f\n").unwrap();
    let source = format!(
        r#"module Top(output wire [31:0] q);
        timeunit 1ps; timeprecision 1ps;
        logic [7:0] mem [0:3];
        logic [4095:0] filename;
        int first;
        assign q = {{mem[3], mem[2], mem[1], mem[0]}};
        initial begin
            filename="{}";
            first = 1;
            mem[0]=8'h11;
            mem[3]=8'h22;
            #2;
            $readmemh(filename, mem, first, first+1);
        end
    endmodule"#,
        path.to_string_lossy().replace('\\', "/")
    );
    for four in [false, true] {
        let mut sim = crate::Simulation::from_sv_sources(
            vec![(source.as_str(), std::path::Path::new("packed-path.sv"))],
            "Top",
        )
        .four_state(four)
        .build_interpreter()
        .unwrap();
        sim.run_until(3).unwrap();
        assert_eq!(
            sim.get_four_state(sim.signal("q")),
            (0x224f3a11u32.into(), 0u8.into())
        );
    }
}
