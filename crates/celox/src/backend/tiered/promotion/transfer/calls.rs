//! Translate the stack of a suspended direct activation into the
//! native call ABI. The linker supplies a layout for each return ID.
//! Each invocation reads the cells visible at its own depth.

use super::*;
use celox_design::ValueKind;
use celox_runtime::timing::Value;

struct Slot {
    signal: SignalSlot,
    offset: usize,
    four_state: bool,
    boxed: Option<ValueKind>,
}

impl Slot {
    /// The frame is zero-filled. A box stores property bytes instead of
    /// frame bytes, with both four-state planes complemented so that a
    /// zeroed property represents X. Keep padding bits zero in either ABI.
    fn write(&self, dst: &mut [u8], value: &Value, complement: bool) {
        let width = self.signal.width;
        let bytes = width.div_ceil(8);
        let write_plane = |dst: &mut [u8], bits: &BigUint| {
            for (word, digit) in dst.chunks_mut(8).zip(bits.iter_u64_digits()) {
                word.copy_from_slice(&digit.to_le_bytes()[..word.len()]);
            }
            if complement {
                for byte in dst.iter_mut() {
                    *byte = !*byte;
                }
            }
            if !width.is_multiple_of(8) {
                dst[bytes - 1] &= (1 << (width % 8)) - 1;
            }
        };
        write_plane(&mut dst[..bytes], &value.0);
        if self.four_state {
            write_plane(&mut dst[bytes..2 * bytes], &value.1);
        }
    }

    fn make_box(
        &self,
        heap: &mut celox_heap::Heap,
        value: &Value,
        kind: ValueKind,
        four_state: bool,
    ) -> celox_heap::Handle {
        let bytes = self.signal.width.div_ceil(8);
        let mut payload = vec![0; bytes << usize::from(self.four_state)];
        self.write(&mut payload, value, self.four_state && four_state);
        let kind = match kind {
            ValueKind::Bits => None,
            ValueKind::StrRef => Some(celox_heap::HandleKind::String),
            ValueKind::ObjRef => Some(celox_heap::HandleKind::Object),
        };
        heap.new_box(&payload, kind)
    }
}

pub(super) struct Call {
    point: u16,
    size: usize,
    resume: usize,
    slots: Vec<Slot>,
}

impl Call {
    pub(super) fn bind(
        direct: &Direct,
        owner: ProcedureId,
        target: &celox_frontend_sv::CallTarget,
    ) -> Result<Self, SimulatorError> {
        let mut slots = Vec::with_capacity(target.frame.slots.len());
        for slot in &target.frame.slots {
            let key = celox_frontend_core::SourceAddr {
                instance_id: owner.instance,
                var_id: slot.id,
            };
            let src = signal(&direct.layout, &direct.address(key)?)?;
            if src.width != slot.width {
                return Err(failure(&format!(
                    "call declaration {key:?} changed width: {} vs {}",
                    src.width, slot.width
                )));
            }
            slots.push(Slot {
                signal: src,
                offset: slot.offset,
                four_state: slot.four_state,
                boxed: slot.boxed,
            });
        }
        Ok(Self {
            point: target.point,
            size: target.frame.size,
            resume: target.frame.resume,
            slots,
        })
    }
}

impl Transfer {
    /// A disable can resume an enclosing caller even while its callee
    /// is parked at a different continuation. Translate that return
    /// point into the frame the caller now owns in the native stack.
    pub(in crate::backend::tiered::promotion) fn block_call(
        &self,
        kernel: usize,
        call: &mut celox_runtime::BlockCall,
        saved: Option<&celox_runtime::SavedCalls>,
        target: &RuntimeProgram,
    ) -> Result<(), SimulatorError> {
        let missing = || failure("missing entry for a watched task call");
        let point = self
            .kernels
            .get(kernel)
            .and_then(Option::as_ref)
            .and_then(|k| k.resume.get(call.resume as usize))
            .copied()
            .flatten()
            .filter(|next| matches!(next.target, Request(celox_design::ProcessOp::WatchBlock, _)))
            .ok_or_else(missing)?
            .pc;
        if call.depth == 0 {
            call.resume = u64::from(point);
            return Ok(());
        }
        let saved = saved.ok_or_else(missing)?;
        call.resume = saved.resume;
        let schema = &target.runtime_schema;
        let mut sites = schema
            .process_call_resumes
            .get(kernel)
            .ok_or_else(missing)?;
        let mut current = saved.resume;
        let mut base = 0;
        for _ in 0..call.depth {
            let frame = sites
                .iter()
                .find(|site| u64::from(site.point) == current)
                .and_then(|site| schema.function_frames.get(site.function as usize))
                .ok_or_else(missing)?;
            let (offset, width) = frame.resume.ok_or_else(missing)?;
            let slot = base + offset;
            let bytes = width.div_ceil(8);
            let mut resume = [0; 8];
            resume
                .get_mut(..bytes)
                .ok_or_else(missing)?
                .copy_from_slice(saved.stack.get(slot..slot + bytes).ok_or_else(missing)?);
            current = u64::from_le_bytes(resume);
            call.unit = Some((slot, u64::from(point)));
            sites = &frame.calls;
            base += frame.size;
        }
        call.top = base;
        call.depth = 0;
        Ok(())
    }

    /// Build the exact native stack through the same ABI used for an
    /// ordinary native suspension. The direct return PCs are unique within
    /// each source kernel, even if multiple sites share a callee.
    pub(in crate::backend::tiered::promotion) fn stacks(
        &self,
        old: &Run,
        entries: &[ProcessEntry],
        target: &RuntimeProgram,
        heap: &mut celox_heap::Heap,
    ) -> Result<std::collections::BTreeMap<usize, celox_runtime::SavedCalls>, SimulatorError> {
        let mut stacks = std::collections::BTreeMap::new();
        // A fork copies its stack but shares its captured automatic cells.
        // Turn a given direct cell into a native box only once across all
        // parents, children and depths.
        let mut boxes = HashMap::default();
        let four_state = old.simulator.backend.layout().four_state;
        let schema = &target.runtime_schema;
        for (index, entry) in entries.iter().enumerate() {
            let Some(src) = entry.source else { continue };
            let mut point = match entry.stop {
                // In a call the probe entry belongs to the innermost
                // frame. Its callers still use their normal return PCs.
                ProcessStop::Event {
                    sample: Some(probe),
                    ..
                } => probe,
                ProcessStop::Request { resume, .. }
                | ProcessStop::Join { resume }
                | ProcessStop::Timer { resume, .. }
                | ProcessStop::Event { resume, .. } => {
                    u16::try_from(resume).map_err(|_| failure("invalid entry in native call"))?
                }
                ProcessStop::Done | ProcessStop::Final => continue,
            };
            let mut frames = Vec::new();
            let mut size = 0;
            old.state.visit_calls(src, |pc, bindings| {
                let call = self.kernels[entry.kernel]
                    .as_ref()
                    .and_then(|k| k.calls.get(&pc))
                    .ok_or_else(|| failure(&format!("missing call {pc} of source kernel {src}")))?;
                size += call.size;
                if size > celox_sir::STACK_SIZE {
                    return Err(failure("suspended calls exceed the native stack"));
                }
                let mut frame = vec![0u8; call.size];
                frame[call.resume..call.resume + 2].copy_from_slice(&point.to_le_bytes());
                for slot in &call.slots {
                    let dst = &mut frame[slot.offset..];
                    if let Some(kind) = slot.boxed {
                        let Some((id, value)) = bindings.cell(slot.signal) else {
                            continue;
                        };
                        let handle = boxes
                            .entry(id)
                            .or_insert_with(|| slot.make_box(heap, value, kind, four_state));
                        dst[..celox_heap::HANDLE_BYTES].copy_from_slice(&handle.to_le_bytes());
                    } else if let Some(value) = bindings.value(slot.signal) {
                        slot.write(dst, &value, false);
                    } else {
                        let value = old.simulator.backend.get_four_state(slot.signal);
                        slot.write(dst, &value, false);
                    }
                }
                frames.push((call, frame));
                point = call.point;
                Ok(())
            })?;
            if frames.is_empty() {
                continue;
            }
            let mut stack = Vec::with_capacity(size);
            let mut sites = &schema.process_call_resumes[entry.kernel];
            for (call, frame) in frames.into_iter().rev() {
                let layout = sites
                    .iter()
                    .find(|c| c.point == u32::from(call.point))
                    .and_then(|c| schema.function_frames.get(c.function as usize))
                    .ok_or_else(|| failure("invalid call graph in native scheduler"))?;
                if layout.size != call.size
                    || layout.resume != Some((call.resume, celox_design::PROCESS_RESUME_WIDTH))
                {
                    return Err(failure("inconsistent native frame layout"));
                }
                stack.extend_from_slice(&frame);
                sites = &layout.calls;
            }
            stacks.insert(
                index,
                celox_runtime::SavedCalls {
                    resume: u64::from(point),
                    stack,
                },
            );
        }
        Ok(stacks)
    }
}
