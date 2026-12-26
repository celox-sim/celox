//! Named activation storage and graph validation for portable state files.
use super::*;
use celox_runtime::Activation;
use celox_runtime::timing::Value;
use celox_runtime::{ActivationRecord, CallStackRecord, FrameValueKind, FrameValueRecord};
use std::collections::BTreeSet;

fn kind(object: &NamedObject) -> FrameValueKind {
    if object.strings {
        FrameValueKind::String
    } else if object.objects {
        FrameValueKind::Object
    } else {
        FrameValueKind::Bits
    }
}
pub(super) fn mismatch(message: impl Into<String>) -> StateError {
    StateError::Mismatch(StateMismatch {
        unknown_names: vec![message.into()],
        ..Default::default()
    })
}
fn frame_value_matches(
    value: &FrameValueRecord,
    object: &NamedObject,
    strings: &[Vec<u8>],
) -> bool {
    let bytes = object.signal.width.div_ceil(8);
    if value.width != object.signal.width as u64
        || value.is_4state != object.signal.is_4state
        || value.kind != kind(object)
        || value.value.len() != bytes
        || value.mask.len() != bytes
    {
        return false;
    }
    if !object.signal.width.is_multiple_of(8) {
        let high = !((1u8 << (object.signal.width % 8)) - 1);
        if value.value.last().is_some_and(|b| b & high != 0)
            || value.mask.last().is_some_and(|b| b & high != 0)
        {
            return false;
        }
    }
    match value.kind {
        FrameValueKind::Bits => {
            (object.signal.is_4state || value.mask.iter().all(|&b| b == 0))
                && object
                    .embedded_strings
                    .iter()
                    .all(|&bit| read_handle(&value.value, bit) as usize <= strings.len())
        }
        FrameValueKind::Object => value.value.iter().chain(&value.mask).all(|&b| b == 0),
        FrameValueKind::String => {
            value.mask.iter().all(|&b| b == 0)
                && value.value.len().is_multiple_of(celox_heap::HANDLE_BYTES)
                && value
                    .value
                    .as_chunks::<{ celox_heap::HANDLE_BYTES }>()
                    .0
                    .iter()
                    .all(|v| u32::from_le_bytes(*v) as usize <= strings.len())
        }
    }
}
fn decode_value(value: &FrameValueRecord, four_state: bool) -> Value {
    let bits = BigUint::from_bytes_le(&value.value);
    let mask = BigUint::from_bytes_le(&value.mask);
    if four_state && value.is_4state {
        (bits, mask)
    } else {
        let unknown = &bits & &mask;
        (bits - unknown, 0u8.into())
    }
}

impl<B: SimBackend> Simulator<B> {
    fn capture_frame_value(
        &self,
        object: &NamedObject,
        value: &Value,
        strings: &mut Vec<Vec<u8>>,
    ) -> Result<FrameValueRecord, StateError> {
        if object.objects && value.0 != BigUint::default() {
            return Err(StateError::Objects(object.path.clone()));
        }
        let bytes = object.signal.width.div_ceil(8);
        let encode = |value: &BigUint| {
            let mut bytes_value = value.to_bytes_le();
            bytes_value.resize(bytes, 0);
            bytes_value
        };
        let mut bits = encode(&value.0);
        for bit in object.string_slots() {
            self.capture_string_at(&mut bits, bit, strings)?;
        }
        Ok(FrameValueRecord {
            width: object.signal.width as u64,
            is_4state: object.signal.is_4state,
            kind: kind(object),
            value: bits,
            mask: encode(&value.1),
        })
    }

    pub(super) fn capture_string_at(
        &self,
        value: &mut [u8],
        bit: usize,
        strings: &mut Vec<Vec<u8>>,
    ) -> Result<(), StateError> {
        let mut bytes = read_handle(value, bit).to_le_bytes();
        self.capture_string(&mut bytes, strings)?;
        write_handle(value, bit, u32::from_le_bytes(bytes));
        Ok(())
    }

    /// Replace the string handle `element` by its portable ID: 0 for `""`,
    /// otherwise one more than the index of its contents in `strings`.
    pub(super) fn capture_string(
        &self,
        element: &mut [u8; celox_heap::HANDLE_BYTES],
        strings: &mut Vec<Vec<u8>>,
    ) -> Result<(), StateError> {
        let contents = self
            .backend
            .heap()
            .string(celox_heap::Handle::from_le_bytes(*element));
        let id = if contents.is_empty() {
            0
        } else {
            let index = strings
                .iter()
                .position(|s| s == contents)
                .unwrap_or_else(|| {
                    strings.push(contents.to_vec());
                    strings.len() - 1
                });
            u32::try_from(index + 1).map_err(|_| mismatch("too many strings"))?
        };
        *element = id.to_le_bytes();
        Ok(())
    }

    /// The frames of the calls processes are suspended inside, with their
    /// string handles as portable IDs. Class handles stay out of state
    /// files, as they do in state objects.
    pub(super) fn capture_call_stacks(
        &self,
        state: &ProcessState,
        process: impl Fn(usize) -> ProcessRef,
        strings: &mut Vec<Vec<u8>>,
        boxes: &mut Vec<celox_runtime::BoxRecord>,
    ) -> Result<Vec<CallStackRecord>, StateError> {
        let kernel = |index: usize| state.activations.get(index).map_or(index, |a| a.kernel);
        let mut records = Vec::new();
        // Each box once, whatever frames share it.
        let mut numbered: fxhash::FxHashMap<celox_heap::Handle, u32> = fxhash::FxHashMap::default();
        for (&index, saved) in &state.call_stacks {
            let handles = self
                .saved_frame_handles(kernel(index), saved)
                .ok_or_else(|| mismatch("a call stack the design did not save"))?;
            let mut stack = saved.stack.clone();
            for (offset, kind) in handles {
                let handle = read_handle(&stack, offset);
                match kind {
                    celox_design::ValueKind::ObjRef => {
                        if handle == celox_heap::NULL {
                            continue;
                        }
                        // A box a fork shares is saved by its value, a
                        // string by its contents; a class object is not.
                        let id = match numbered.get(&handle) {
                            Some(&id) => id,
                            None => {
                                let (bytes, kind) = match self.backend.heap().box_contents(handle) {
                                    Some((bytes, None)) => (bytes.to_vec(), FrameValueKind::Bits),
                                    Some((bytes, Some(celox_heap::HandleKind::String))) => {
                                        let mut bytes = bytes.to_vec();
                                        let element: &mut [u8; celox_heap::HANDLE_BYTES] =
                                            (&mut bytes[..celox_heap::HANDLE_BYTES])
                                                .try_into()
                                                .expect("one handle");
                                        self.capture_string(element, strings)?;
                                        (bytes, FrameValueKind::String)
                                    }
                                    _ => {
                                        return Err(StateError::Objects(
                                            "class handles in call frames".into(),
                                        ));
                                    }
                                };
                                boxes.push(celox_runtime::BoxRecord { kind, bytes });
                                let id = u32::try_from(boxes.len())
                                    .map_err(|_| mismatch("too many boxes"))?;
                                numbered.insert(handle, id);
                                id
                            }
                        };
                        write_handle(&mut stack, offset, id);
                    }
                    celox_design::ValueKind::StrRef => {
                        self.capture_string_at(&mut stack, offset, strings)?;
                    }
                    celox_design::ValueKind::Bits => {}
                }
            }
            records.push(CallStackRecord {
                process: process(index),
                resume: saved.resume,
                stack,
            });
        }
        Ok(records)
    }

    /// Validate queued payloads before a load can change the destination heap.
    pub(crate) fn validate_queue_values(
        &self,
        record: &ProcessRecord,
        strings: &[Vec<u8>],
    ) -> Result<(), StateError> {
        if record.queued_nbas().next().is_none()
            && record.host_writes.is_empty()
            && record.waiters.is_empty()
        {
            return Ok(());
        }
        let schema = self.state_schema();
        let heap_objects: HashMap<_, _> = schema
            .objects
            .iter()
            .filter(|object| object.has_strings() || object.objects)
            .map(|object| (object.path.as_str(), object))
            .collect();
        let nonzero = |value: &[u8], mask: &[u8]| value.iter().chain(mask).any(|b| *b != 0);
        for update in record.queued_nbas() {
            let heap = heap_objects.get(update.target.as_str());
            if heap.is_none() && !update.string_ids && update.string_index.is_none() {
                continue;
            }
            if let Some(object) = heap.filter(|object| !object.embedded_strings.is_empty()) {
                let fields = usize::try_from(update.lsb)
                    .ok()
                    .zip(usize::try_from(update.width).ok())
                    .and_then(|(start, width)| object.embedded_range(start, width));
                let valid = fields.is_some_and(|bits| {
                    if update.string_index.is_some() {
                        return bits.len() == 1
                            && update.width == celox_design::HANDLE_WIDTH as u64
                            && !update.string_ids
                            && !update.drive
                            && update.value.iter().skip(1).all(|byte| *byte == 0)
                            && update.mask.iter().all(|byte| *byte == 0);
                    }
                    if bits.is_empty() {
                        return !update.string_ids;
                    }
                    update.string_ids
                        && update.value.len() as u64 == update.width.div_ceil(8)
                        && bits.iter().all(|&bit| {
                            read_handle(&update.value, bit - update.lsb as usize) as usize
                                <= strings.len()
                        })
                });
                if !valid {
                    return Err(mismatch(format!(
                        "invalid queued record write to {}",
                        update.target
                    )));
                }
                continue;
            }
            let aligned = update.lsb.is_multiple_of(celox_design::HANDLE_WIDTH as u64)
                && update
                    .width
                    .is_multiple_of(celox_design::HANDLE_WIDTH as u64);
            let valid = if update.string_index.is_some() {
                heap.is_some_and(|object| object.strings)
                    && !update.string_ids
                    && !update.drive
                    && update.width == celox_design::HANDLE_WIDTH as u64
                    && update.value.iter().skip(1).all(|byte| *byte == 0)
                    && update.mask.iter().all(|byte| *byte == 0)
            } else if update.string_ids {
                heap.is_some_and(|object| object.strings)
                    && update.value.len() as u64 == update.width / 8
                    && update.mask.iter().all(|&byte| byte == 0)
                    && update
                        .value
                        .as_chunks::<{ celox_heap::HANDLE_BYTES }>()
                        .0
                        .iter()
                        .all(|id| u32::from_le_bytes(*id) as usize <= strings.len())
            } else {
                // Old formats saved raw handles. Only the null/empty handle is portable.
                !nonzero(&update.value, &update.mask)
            };
            if !aligned || !valid {
                return Err(mismatch(format!(
                    "invalid heap-bearing queued writes to {}",
                    update.target
                )));
            }
        }
        if record.activations.is_empty()
            && record.reactive.is_empty()
            && record.observed.is_empty()
            && record.re_inactive.is_empty()
            && record.re_nba_queue.is_empty()
        {
            return Ok(());
        }
        if record.host_writes.iter().any(|(name, value, mask)| {
            heap_objects.contains_key(name.as_str()) && nonzero(value, mask)
        }) {
            return Err(mismatch(
                "activation state has unsupported heap-bearing queued writes",
            ));
        }
        for waiter in &record.waiters {
            let kernel_name = match &waiter.process {
                ProcessRef::Kernel(name) => Some(name.as_str()),
                ProcessRef::Activation(id) => record
                    .activations
                    .iter()
                    .find(|a| a.id == *id)
                    .map(|a| a.kernel.as_str()),
            };
            let kernel = self.process_statuses().iter().position(|status| {
                schema
                    .objects
                    .iter()
                    .any(|o| o.signal == *status && Some(o.path.as_str()) == kernel_name)
            });
            if let Some(site) = kernel.and_then(|kernel| {
                self.program
                    .runtime_schema
                    .wait_sites
                    .iter()
                    .filter(|s| s.process == kernel)
                    .nth(waiter.site as usize)
            }) {
                if site
                    .terms
                    .iter()
                    .zip(&waiter.baselines)
                    .any(|((slot, _), baseline)| {
                        let (BaselineRecord::Value { value, mask }
                        | BaselineRecord::Counter { value, mask, .. }
                        | BaselineRecord::Gated { value, mask, .. }) = baseline;
                        nonzero(value, mask)
                            && self
                                .program
                                .design
                                .state_objects
                                .get(slot)
                                .is_some_and(|m| m.value_kind != celox_design::ValueKind::Bits)
                    })
                {
                    return Err(mismatch(
                        "activation state has unsupported heap-bearing wait baselines",
                    ));
                }
            }
        }
        Ok(())
    }

    pub(super) fn capture_activation_values(
        &self,
        state: &ProcessState,
        record: &mut ProcessRecord,
        strings: &mut Vec<Vec<u8>>,
    ) -> Result<(), StateError> {
        if state.activations.is_empty() {
            return Ok(());
        }
        let schema = self.state_schema();
        let named = |slot: &crate::AbsoluteAddr| {
            let signal = self.backend.resolve_signal(slot);
            schema
                .objects
                .iter()
                .find(|o| o.signal == signal)
                .ok_or_else(|| mismatch("unnamed activation slot"))
        };
        let statuses = self.process_statuses();
        let mut cells: HashMap<usize, u64> = HashMap::default();
        for (index, activation) in state.activations.iter().enumerate() {
            if activation.control.exposed {
                return Err(StateError::Objects("built-in process handles".into()));
            }
            if activation.live
                && activation
                    .control
                    .block_calls
                    .iter()
                    .any(|call| call.host_call != 0)
            {
                return Err(StateError::Objects("suspended host calls".into()));
            }

            let status = statuses
                .get(activation.kernel)
                .ok_or_else(|| mismatch("unknown activation kernel"))?;
            let kernel = schema
                .objects
                .iter()
                .find(|o| o.signal == *status)
                .ok_or_else(|| mismatch("unnamed activation kernel"))?
                .path
                .clone();
            let mut private = Vec::new();
            let mut locals = Vec::new();
            let mut calls = Vec::new();
            // Program exit may leave storage on dead activations. Preserve
            // their graph identities, but only live nodes own execution state.
            if activation.live
                && let Some(frame) = self
                    .program
                    .runtime_schema
                    .process_frames
                    .get(activation.kernel)
                    .and_then(Option::as_ref)
            {
                // A kernel not yet dispatched still keeps its initial frame in
                // backend memory. Materialize it so v3 validates every live
                // continuation, including roots not started at capture time.
                let initial;
                let (values, bindings) = if activation.private.is_empty() {
                    initial = frame
                        .private
                        .iter()
                        .map(|slot| {
                            let signal = self.backend.resolve_signal(slot);
                            if signal.is_4state {
                                self.backend.get_four_state(signal)
                            } else {
                                (self.backend.get(signal), BigUint::default())
                            }
                        })
                        .collect::<Vec<_>>();
                    (initial.as_slice(), vec![None; frame.locals.len()])
                } else {
                    let decoded = activation.private.values().collect::<Vec<_>>();
                    initial = decoded;
                    (initial.as_slice(), activation.locals.clone())
                };
                for (slot, value) in frame.private.iter().zip(values) {
                    let object = named(slot)?;
                    private.push((
                        object.path.clone(),
                        self.capture_frame_value(object, value, strings)?,
                    ));
                }
                let mut save =
                    |slot: usize, cell: &Option<usize>| -> Result<Option<u64>, StateError> {
                        let slot = frame
                            .locals
                            .get(slot)
                            .ok_or_else(|| mismatch("unknown activation local"))?;
                        let object = named(slot)?;
                        let cell = match cell {
                            None => None,
                            Some(cell) => Some(match cells.get(cell) {
                                Some(&id) => id,
                                None => {
                                    let id = record.cells.len() as u64;
                                    let value = state
                                        .cells
                                        .get(*cell)
                                        .ok_or_else(|| mismatch("unknown activation cell"))?;
                                    record
                                        .cells
                                        .push(self.capture_frame_value(object, value, strings)?);
                                    cells.insert(*cell, id);
                                    id
                                }
                            }),
                        };
                        Ok(cell)
                    };
                for (index, (slot, cell)) in frame.locals.iter().zip(&bindings).enumerate() {
                    locals.push((named(slot)?.path.clone(), save(index, cell)?));
                }
                for call in &activation.calls {
                    let mut shadowed = Vec::with_capacity(call.shadowed.len());
                    for (slot, cell) in &call.shadowed {
                        shadowed.push((*slot as u64, save(*slot, cell)?));
                    }
                    calls.push(celox_runtime::ActivationCallRecord {
                        resume: call.resume,
                        shadowed,
                    });
                }
            }
            record.activations.push(ActivationRecord {
                block_calls: if activation.live {
                    activation.control.block_calls.clone()
                } else {
                    Vec::new()
                },
                watching_blocks: if activation.live {
                    activation.control.watching_blocks.clone()
                } else {
                    Vec::new()
                },
                calls,
                id: index as u64,
                root: index < statuses.len(),
                kernel,
                parent: activation.parent.map(|p| p as u64),
                live: activation.live,
                private,
                locals,
                pending: activation.pending.iter().map(|&id| id as u64).collect(),
                join: activation
                    .join
                    .as_ref()
                    .map(|(kind, ids)| (*kind, ids.iter().map(|&id| id as u64).collect())),
            });
        }
        // Edges name explicit IDs, so the order of the child records
        // can carry their relative priority without storing an epoch.
        record
            .activations
            .sort_unstable_by_key(|a| (state.activations[a.id as usize].control.spawn_order, a.id));
        Ok(())
    }

    pub(super) fn resolve_activation_values(
        &self,
        record: &ProcessRecord,
        strings: &[Vec<u8>],
        processes: &mut HashMap<ProcessRef, usize>,
    ) -> Result<(Vec<Activation>, Vec<Value>), Vec<String>> {
        let bad = |message: &str| vec![format!("activation state: {message}")];
        if record.activations.is_empty() {
            return if record.cells.is_empty() {
                Ok((Vec::new(), Vec::new()))
            } else {
                Err(bad("cells without activations"))
            };
        }
        let kernel_count = processes.len();
        let by_id: HashMap<_, _> = record.activations.iter().map(|a| (a.id, a)).collect();
        if by_id.len() != record.activations.len() {
            return Err(bad("duplicate activation ID"));
        }
        let mut roots = BTreeSet::new();
        let mut next = kernel_count;
        let mut mapping = HashMap::default();
        for a in &record.activations {
            let Some(&kernel) = processes.get(&ProcessRef::Kernel(a.kernel.clone())) else {
                return Err(bad("unknown kernel"));
            };
            if a.root && a.parent.is_some() {
                return Err(bad("root has a parent"));
            }
            let index = if a.parent.is_none() {
                // Retired child slots may be reusable tombstones. The explicit
                // root marker distinguishes these from named static kernels.
                if a.root {
                    if !roots.insert(kernel) {
                        return Err(bad("duplicate root kernel"));
                    }
                    kernel
                } else {
                    // A retired child slot, or a detached activation (the
                    // pending synchronous drive of a clocking block), whose
                    // ancestry reaches no root, so it may start no children.
                    if !a.pending.is_empty() || a.join.is_some() {
                        return Err(bad("detached activation with children"));
                    }
                    let id = next;
                    next += 1;
                    id
                }
            } else {
                let id = next;
                next += 1;
                id
            };
            mapping.insert(a.id, (index, kernel));
        }
        if roots.len() != kernel_count {
            return Err(bad("missing root kernel"));
        }
        let schema = self.state_schema();
        let named = |slot: &crate::AbsoluteAddr| {
            let signal = self.backend.resolve_signal(slot);
            schema.objects.iter().find(|o| o.signal == signal)
        };
        let mut decoded: Vec<Option<Activation>> = vec![None; next];
        let mut cell_slots = BTreeMap::new();
        for a in &record.activations {
            let (index, kernel) = mapping[&a.id];
            let mut ancestry = BTreeSet::new();
            ancestry.insert(a.id);
            let mut parent = a.parent;
            while let Some(id) = parent {
                if !ancestry.insert(id) {
                    return Err(bad("parent cycle"));
                }
                let ancestor = by_id.get(&id).ok_or_else(|| bad("unknown parent"))?;
                if ancestor.kernel != a.kernel {
                    return Err(bad("parent kernel differs"));
                }
                if ancestor.parent.is_none() && !ancestor.root {
                    return Err(bad("child ancestry does not reach a kernel root"));
                }
                parent = ancestor.parent;
            }
            let child_ids = |ids: &[u64]| -> Result<Vec<usize>, Vec<String>> {
                let mut unique = BTreeSet::new();
                ids.iter()
                    .map(|id| {
                        let child = by_id.get(id).ok_or_else(|| bad("unknown child"))?;
                        if !unique.insert(*id) || child.parent != Some(a.id) || !child.live {
                            return Err(bad("invalid child membership"));
                        }
                        Ok(mapping[id].0)
                    })
                    .collect()
            };
            if !a.live
                && (!a.private.is_empty()
                    || !a.locals.is_empty()
                    || !a.watching_blocks.is_empty()
                    || !a.block_calls.is_empty()
                    || !a.calls.is_empty()
                    || !a.pending.is_empty()
                    || a.join.is_some())
            {
                return Err(bad("retired activation owns execution state"));
            }
            let frame = self
                .program
                .runtime_schema
                .process_frames
                .get(kernel)
                .and_then(Option::as_ref);
            let mut private = Vec::new();
            let mut locals = Vec::new();
            let mut calls = Vec::new();
            if !a.private.is_empty() || !a.locals.is_empty() || !a.calls.is_empty() {
                let frame = frame.ok_or_else(|| bad("kernel has no frame"))?;
                if a.private.len() != frame.private.len() || a.locals.len() != frame.locals.len() {
                    return Err(bad("frame shape differs"));
                }
                let values: HashMap<_, _> = a
                    .private
                    .iter()
                    .map(|(name, value)| (name.as_str(), value))
                    .collect();
                let bindings: HashMap<_, _> = a
                    .locals
                    .iter()
                    .map(|(name, value)| (name.as_str(), value))
                    .collect();
                if values.len() != a.private.len() || bindings.len() != a.locals.len() {
                    return Err(bad("duplicate frame slot"));
                }
                for slot in &frame.private {
                    let object = named(slot).ok_or_else(|| bad("unnamed frame slot"))?;
                    let value = values
                        .get(object.path.as_str())
                        .ok_or_else(|| bad("missing private slot"))?;
                    if !frame_value_matches(value, object, strings) {
                        return Err(bad("private value shape or handle differs"));
                    }
                    private.push(decode_value(value, self.backend.layout().four_state));
                }
                // Only continuation entries emitted for this kernel are valid.
                // Legacy v2 loads retain their existing guarantees; this checks
                // the new portable activation graph before it can be imported.
                let slots = &self.program.runtime_schema.processes[kernel];
                let control = |slot: &crate::AbsoluteAddr| -> Result<u64, Vec<String>> {
                    let object = named(slot).ok_or_else(|| bad("missing control slot"))?;
                    let value = values
                        .get(object.path.as_str())
                        .ok_or_else(|| bad("missing private control slot"))?;
                    let bits = BigUint::from_bytes_le(&value.value);
                    if value.mask.iter().any(|&byte| byte != 0) || bits.bits() > 64 {
                        return Err(bad("invalid control value"));
                    }
                    Ok(bits.to_u64_digits().first().copied().unwrap_or(0))
                };
                let resume = control(&slots.resume)?;
                let status = control(&slots.status)?;
                let delay = control(&slots.delay)?;
                let is_probe = |entry: u64| {
                    frame
                        .event_probes
                        .iter()
                        .any(|probe| u64::from(probe.resume) == entry)
                };
                if resume >= frame.resume_count as u64
                    || is_probe(resume)
                    || status > u8::MAX as u64
                {
                    return Err(bad("invalid continuation or status"));
                }
                use celox_design::ProcessStatus;
                let status = ProcessStatus::from_code(status as u8);
                for (i, call) in a.block_calls.iter().enumerate() {
                    if call.outer >= a.watching_blocks.len()
                        || (call.outer != 0 && a.watching_blocks[call.outer] != 0)
                        || (i > 0
                            && (a.block_calls[i - 1].outer >= call.outer
                                || a.block_calls[i - 1].depth > call.depth
                                || a.block_calls[i - 1].top > call.top))
                        || call.host_call != 0
                        || call.depth > a.calls.len()
                        || (call.top == 0) != call.unit.is_none()
                        || call.resume >= frame.resume_count as u64
                        || is_probe(call.resume)
                    {
                        return Err(bad("invalid watched call"));
                    }
                }
                let valid = match status {
                    None => control(&slots.status)? == 0,
                    Some(ProcessStatus::EventProbe) => false,
                    Some(ProcessStatus::Local) => delay < frame.locals.len() as u64,
                    Some(status @ (ProcessStatus::Arm | ProcessStatus::Fork)) => {
                        let first = celox_design::process_fork_first(
                            delay,
                            resume,
                            named(&slots.resume)
                                .ok_or_else(|| bad("missing resume slot"))?
                                .signal
                                .width,
                        )
                        .ok_or_else(|| bad("invalid fork continuation"))?;
                        let count = (delay >> 16) & 0xffff;
                        // The entries of a unit's fork are resume points of
                        // the unit, not of the kernel.
                        let in_unit = delay >> celox_design::PROCESS_FORK_RESUME_SHIFT != 0;
                        (if status == ProcessStatus::Arm {
                            (delay >> 32) & 0b11 == 3 && count == 1
                        } else {
                            (delay >> 32) & 0b11 <= 2
                        }) && first > 0
                            && count > 0
                            && (in_unit
                                || first + count <= frame.resume_count as u64
                                    && !(first..first + count).any(is_probe))
                    }
                    Some(ProcessStatus::Wait | ProcessStatus::Pending) => {
                        (delay & !celox_design::PROCESS_LEVEL_WAIT)
                            < self
                                .program
                                .runtime_schema
                                .wait_sites
                                .iter()
                                .filter(|s| s.process == kernel)
                                .count() as u64
                    }
                    Some(ProcessStatus::HostRequest) => {
                        celox_design::HostRequestKind::decode(delay).is_some_and(|(kind, index)| {
                            celox_design::host_request_site(
                                self.program
                                    .runtime_schema
                                    .host_request_sites
                                    .iter()
                                    .filter(|site| site.process.index() == kernel),
                                kind,
                                index,
                            )
                            .is_some()
                        })
                    }
                    Some(ProcessStatus::Nba) => {
                        delay
                            < self
                                .program
                                .runtime_schema
                                .nba_sites
                                .iter()
                                .filter(|s| s.process == kernel)
                                .count() as u64
                    }
                    _ => true,
                };
                if !valid {
                    return Err(bad("invalid control payload"));
                }
                let resolve = |slot: usize,
                               cell: Option<u64>|
                 -> Result<Option<usize>, Vec<String>> {
                    let object =
                        named(&frame.locals[slot]).ok_or_else(|| bad("unnamed local slot"))?;
                    let cell = cell
                        .map(|id| {
                            let id = usize::try_from(id).map_err(|_| bad("cell ID overflow"))?;
                            let value = record
                                .cells
                                .get(id)
                                .ok_or_else(|| bad("unknown shared cell"))?;
                            if !frame_value_matches(value, object, strings) {
                                return Err(bad("shared cell shape or handle differs"));
                            }
                            Ok(id)
                        })
                        .transpose()?;
                    Ok(cell)
                };
                let mut slots = HashMap::default();
                for (index, slot) in frame.locals.iter().enumerate() {
                    let object = named(slot).ok_or_else(|| bad("unnamed local slot"))?;
                    let cell = bindings
                        .get(object.path.as_str())
                        .ok_or_else(|| bad("missing local slot"))?;
                    locals.push(resolve(index, **cell)?);
                    if !a.calls.is_empty() {
                        slots.insert(object.path.as_str(), index);
                    }
                }
                if a.calls.len() > celox_design::MAX_CALL_DEPTH {
                    return Err(bad("activation call depth"));
                }
                // Check each frame against the bindings visible at that
                // depth. A borrowed local is in its formal's slot until
                // that call returns, even across further nested borrows.
                // Validate the declaration that owns each cell. A borrowed
                // binding is checked against its source below. Following
                // the stack outwards eventually reaches that source, even
                // when several calls have forwarded the same reference.
                let mut owner = |slot: usize, cell: Option<usize>| -> Result<(), Vec<String>> {
                    if let Some(id) = cell {
                        let addr = frame.locals[slot];
                        if cell_slots
                            .insert(id, addr)
                            .is_some_and(|previous| previous != addr)
                        {
                            return Err(bad("shared cell aliases different lexical slots"));
                        }
                    }
                    Ok(())
                };
                let mut visible = std::borrow::Cow::Borrowed(locals.as_slice());
                for call in a.calls.iter().rev() {
                    let site = frame
                        .call_returns
                        .binary_search_by_key(&call.resume, |site| site.resume)
                        .map_err(|_| bad("invalid call return continuation"))?;
                    let bindings = &frame.call_returns[site].references;
                    let mut shadowed = Vec::new();
                    let mut seen = BTreeSet::new();
                    for &(index, cell) in &call.shadowed {
                        let (name, _) = usize::try_from(index)
                            .ok()
                            .and_then(|i| a.locals.get(i))
                            .ok_or_else(|| bad("unknown shadowed local"))?;
                        let &slot = slots
                            .get(name.as_str())
                            .ok_or_else(|| bad("missing shadowed local"))?;
                        if !seen.insert(slot)
                            || visible[slot].is_none() && !bindings.iter().any(|r| r.actual == slot)
                        {
                            return Err(bad("invalid shadowed local"));
                        }
                        shadowed.push((slot, resolve(slot, cell)?));
                    }
                    for binding in bindings {
                        let source = shadowed
                            .iter()
                            .find(|(i, _)| *i == binding.actual)
                            .and_then(|(_, id)| *id);
                        if source.is_none()
                            || !seen.contains(&binding.formal)
                            || visible.get(binding.formal) != Some(&source)
                        {
                            return Err(bad("invalid borrowed local"));
                        }
                    }
                    for &(slot, previous) in &shadowed {
                        if !bindings.iter().any(|r| r.formal == slot) {
                            owner(slot, visible[slot])?;
                        }
                        visible.to_mut()[slot] = previous;
                    }
                    calls.push(celox_runtime::ActivationCall {
                        resume: call.resume,
                        shadowed,
                    });
                }
                for (slot, &cell) in visible.iter().enumerate() {
                    owner(slot, cell)?;
                }
                calls.reverse();
            } else if a.live && (a.parent.is_some() || frame.is_some()) {
                return Err(bad("live activation has no private frame"));
            }
            let pending = child_ids(&a.pending)?;
            let join = a
                .join
                .as_ref()
                .map(|(kind, ids)| {
                    if *kind == celox_design::ForkJoin::None || ids.is_empty() || !a.live {
                        return Err(bad("invalid pending join"));
                    }
                    Ok((*kind, child_ids(ids)?))
                })
                .transpose()?;
            let private = match frame {
                Some(frame) if !private.is_empty() => {
                    let signals: Vec<_> = frame
                        .private
                        .iter()
                        .map(|slot| self.backend.resolve_signal(slot))
                        .collect();
                    let layout = std::sync::Arc::new(celox_runtime::ImageLayout::new(
                        &signals,
                        self.backend.layout().four_state,
                    ));
                    celox_runtime::FrameImage::from_values(&layout, &private)
                }
                _ => Default::default(),
            };
            let groups = if let Some(inherited) = a.watching_blocks.strip_prefix(&[0]) {
                if a.parent.is_none() || inherited.is_empty() {
                    return Err(bad("invalid inherited blocks"));
                }
                inherited
            } else {
                &a.watching_blocks[..]
            };
            if !groups.is_empty()
                && (groups.split(|&id| id == 0).any(|group| group.is_empty())
                    || groups.iter().any(|&id| id != 0 && id >> 63 == 0))
            {
                return Err(bad("invalid watched blocks"));
            }
            decoded[index] = Some(Activation {
                calls,
                control: celox_runtime::ProcessControl {
                    block_calls: a.block_calls.clone(),
                    watching_blocks: a.watching_blocks.clone(),
                    ..Default::default()
                },
                kernel,
                parent: a.parent.map(|id| mapping[&id].0),
                private,
                locals,
                live: a.live,
                pending,
                join,
            });
            processes.insert(ProcessRef::Activation(a.id), index);
        }
        if cell_slots.len() != record.cells.len() {
            return Err(bad("unreferenced shared cell"));
        }
        let mut activations = decoded
            .into_iter()
            .collect::<Option<Vec<_>>>()
            .ok_or_else(|| bad("incomplete activation map"))?;
        // The decoder assigns non-root indices in record order.
        for (index, child) in activations[kernel_count..].iter_mut().enumerate() {
            child.control.spawn_order = index as u64 + 1;
        }
        let cells = record
            .cells
            .iter()
            .map(|v| decode_value(v, self.backend.layout().four_state))
            .collect();
        Ok((activations, cells))
    }

    pub(super) fn validate_activation_schedule(
        &self,
        record: &ProcessRecord,
        processes: &HashMap<ProcessRef, usize>,
        activations: &[Activation],
        errors: &mut Vec<String>,
    ) {
        if activations.is_empty() {
            return;
        }
        let mut scheduled = BTreeSet::new();
        // A process waiting until a deadline (`ProcessSlots::deadline`) has
        // a wakeup at that time besides its waiter entry.
        let waiting: BTreeSet<usize> = record
            .waiters
            .iter()
            .filter_map(|waiter| processes.get(&waiter.process).copied())
            .collect();
        let mut deadlines = BTreeSet::new();
        for (id, _) in &record.wakeups {
            if let Some(&index) = processes.get(id) {
                let kernel = activations[index].kernel;
                if self.program.runtime_schema.processes[kernel]
                    .deadline
                    .is_some()
                    && waiting.contains(&index)
                    && !deadlines.insert(index)
                {
                    errors.push(format!("invalid scheduled {id}"));
                }
            }
        }
        for id in record
            .wakeups
            .iter()
            .map(|(id, _)| id)
            .filter(|id| {
                processes
                    .get(id)
                    .is_none_or(|index| !deadlines.contains(index))
            })
            .chain(record.waiters.iter().map(|w| &w.process))
            .chain(&record.ready)
            .chain(&record.deferred_ready)
            .chain(&record.inactive)
            .chain(&record.reactive)
            .chain(&record.observed)
            .chain(&record.re_inactive)
        {
            if let Some(&index) = processes.get(id) {
                if !scheduled.insert(index)
                    || !activations[index].live
                    || activations[index].join.is_some()
                {
                    errors.push(format!("invalid scheduled {id}"));
                }
            }
        }
        for (ids, reactive) in [
            (&record.ready, false),
            (&record.inactive, false),
            (&record.re_inactive, true),
        ] {
            for id in ids {
                if let Some(&index) = processes.get(id) {
                    let kernel = activations[index].kernel;
                    if self.program.runtime_schema.processes[kernel]
                        .program
                        .is_some()
                        != reactive
                    {
                        errors.push(format!("wrong region for {id}"));
                    }
                }
            }
        }
        let control = |index: usize| -> Option<(u64, u64)> {
            let a = &activations[index];
            let frame = self.program.runtime_schema.process_frames[a.kernel].as_ref()?;
            let slots = &self.program.runtime_schema.processes[a.kernel];
            let value = |slot| {
                let index = frame.private.iter().position(|s| s == slot)?;
                Some(
                    a.private
                        .get(index)?
                        .0
                        .to_u64_digits()
                        .first()
                        .copied()
                        .unwrap_or(0),
                )
            };
            Some((value(&slots.status)?, value(&slots.delay)?))
        };
        for (id, _) in &record.wakeups {
            if let Some(&index) = processes.get(id) {
                // The waiter entry checks a deadline's control.
                if !deadlines.contains(&index)
                    && control(index).is_some_and(|(status, _)| {
                        !matches!(
                            celox_design::ProcessStatus::from_code(status as u8),
                            Some(
                                celox_design::ProcessStatus::Delay
                                    | celox_design::ProcessStatus::InactiveDelay
                            )
                        )
                    })
                {
                    errors.push(format!("wakeup control differs for {id}"));
                }
            }
        }
        for waiter in &record.waiters {
            if let Some(&index) = processes.get(&waiter.process) {
                if control(index).is_some_and(|(status, site)| {
                    (site & !celox_design::PROCESS_LEVEL_WAIT) != waiter.site
                        || !matches!(
                            celox_design::ProcessStatus::from_code(status as u8),
                            Some(
                                celox_design::ProcessStatus::Wait
                                    | celox_design::ProcessStatus::Pending
                            )
                        )
                }) {
                    errors.push(format!("waiter control differs for {}", waiter.process));
                }
            }
        }
        for id in record.inactive.iter().chain(&record.re_inactive) {
            if let Some(&index) = processes.get(id) {
                if control(index).is_some_and(|(status, delay)| {
                    delay != 0
                        || celox_design::ProcessStatus::from_code(status as u8)
                            != Some(celox_design::ProcessStatus::InactiveDelay)
                }) {
                    errors.push(format!("inactive control differs for {id}"));
                }
            }
        }
        for a in activations {
            for child in &a.pending {
                if scheduled.contains(child) {
                    errors.push("pending child already scheduled".into());
                }
            }
        }
    }

    /// Resolve validated portable string IDs only after the ordinary state load
    /// succeeds. No fallible operation follows before importing the new schedule.
    pub(crate) fn bind_schedule_strings(
        &mut self,
        state: &mut ProcessState,
        record: &ProcessRecord,
        strings: &[Vec<u8>],
    ) {
        let schema = record
            .queued_nbas()
            .any(|n| n.string_ids)
            .then(|| self.state_schema());
        let string_slots: HashMap<_, _> = if let Some(schema) = &schema {
            schema
                .objects
                .iter()
                .filter(|object| object.has_strings())
                .map(|object| (object.signal.offset, object))
                .collect()
        } else {
            Default::default()
        };
        // An empty list denotes a homogeneous array of string handles.
        let mut bind = |value: &mut Value, members: &[usize], start: usize| {
            let mut bytes = value.0.to_bytes_le();
            let mut resolve = |bit: usize| {
                let end = (bit + celox_design::HANDLE_WIDTH).div_ceil(8);
                if bytes.len() < end {
                    bytes.resize(end, 0);
                }
                let id = read_handle(&bytes, bit) as usize;
                let content = id
                    .checked_sub(1)
                    .and_then(|i| strings.get(i))
                    .map_or(&[][..], Vec::as_slice);
                write_handle(&mut bytes, bit, self.backend.heap_mut().intern(content));
            };
            if members.is_empty() {
                for bit in (0..value.0.bits() as usize).step_by(celox_design::HANDLE_WIDTH) {
                    resolve(bit);
                }
            } else {
                for &bit in members {
                    resolve(bit - start);
                }
            }
            value.0 = BigUint::from_bytes_le(&bytes);
        };
        for update in state
            .nba_queue
            .iter_mut()
            .chain(&mut state.re_nba_queue)
            .chain(
                state
                    .delayed_nba
                    .values_mut()
                    .flatten()
                    .map(|(_, update)| update),
            )
        {
            if update.string_index.is_none()
                && let Some(object) = string_slots.get(&update.target.offset)
            {
                if object.strings {
                    bind(&mut update.value, &[], 0);
                } else if let Some(bits) = object.embedded_range(update.lsb, update.width)
                    && !bits.is_empty()
                {
                    bind(&mut update.value, bits, update.lsb);
                }
            }
        }
        let design = &self.program.design;
        let mut mixed_cells = HashMap::default();
        for activation in &mut state.activations {
            if let Some(frame) = self
                .program
                .runtime_schema
                .process_frames
                .get(activation.kernel)
                .and_then(Option::as_ref)
            {
                for (index, slot) in frame.private.iter().enumerate() {
                    let fields = design.embedded_strings.get(slot);
                    if (fields.is_some()
                        || design
                            .state_objects
                            .get(slot)
                            .is_some_and(|m| m.value_kind == celox_design::ValueKind::StrRef))
                        && let Some(mut value) = activation.private.get(index)
                    {
                        bind(&mut value, fields.map_or(&[][..], Vec::as_slice), 0);
                        activation.private.set(index, &value);
                    }
                }
                // A cell can be shared by several forks or shadowed by a
                // call. Bind each portable ID only once, in file order.
                let shadowed = activation
                    .calls
                    .iter()
                    .flat_map(|call| call.shadowed.iter().copied());
                for (local, cell) in activation
                    .locals
                    .iter()
                    .copied()
                    .enumerate()
                    .chain(shadowed)
                {
                    if let Some(cell) = cell
                        && let Some(slot) = frame.locals.get(local)
                        && let Some(bits) = design.embedded_strings.get(slot)
                    {
                        mixed_cells.insert(cell, bits);
                    }
                }
            }
        }
        for (index, (value, saved)) in state.cells.iter_mut().zip(&record.cells).enumerate() {
            if saved.kind == FrameValueKind::String {
                bind(value, &[], 0);
            } else if let Some(bits) = mixed_cells.get(&index) {
                bind(value, bits, 0);
            }
        }
        // The string and box slots of saved frames, which the load
        // validated; each saved box becomes one new box, which the frames
        // that held it share again.
        let boxes = &record.boxes;
        let mut made: Vec<Option<celox_heap::Handle>> = vec![None; boxes.len()];
        let mut stacks = std::mem::take(&mut state.call_stacks);
        for (&index, saved) in &mut stacks {
            let kernel = state.activations.get(index).map_or(index, |a| a.kernel);
            for (offset, kind) in self.saved_frame_handles(kernel, saved).unwrap_or_default() {
                let id = read_handle(&saved.stack, offset) as usize;
                if kind == celox_design::ValueKind::ObjRef {
                    let Some(position) = id.checked_sub(1) else {
                        continue;
                    };
                    let handle = match made[position] {
                        Some(handle) => handle,
                        None => {
                            let saved = &boxes[position];
                            let mut bytes = saved.bytes.clone();
                            let kind = (saved.kind == FrameValueKind::String).then(|| {
                                let element = &mut bytes[..celox_heap::HANDLE_BYTES];
                                let id =
                                    u32::from_le_bytes((&*element).try_into().expect("one handle"))
                                        as usize;
                                let content = id
                                    .checked_sub(1)
                                    .and_then(|i| strings.get(i))
                                    .map_or(&[][..], Vec::as_slice);
                                element.copy_from_slice(
                                    &self.backend.heap_mut().intern(content).to_le_bytes(),
                                );
                                celox_heap::HandleKind::String
                            });
                            let handle = self.backend.heap_mut().new_box(&bytes, kind);
                            made[position] = Some(handle);
                            handle
                        }
                    };
                    write_handle(&mut saved.stack, offset, handle);
                    continue;
                }
                if kind != celox_design::ValueKind::StrRef {
                    continue;
                }
                let content = id
                    .checked_sub(1)
                    .and_then(|i| strings.get(i))
                    .map_or(&[][..], Vec::as_slice);
                write_handle(
                    &mut saved.stack,
                    offset,
                    self.backend.heap_mut().intern(content),
                );
            }
        }
        state.call_stacks = stacks;
    }
}
