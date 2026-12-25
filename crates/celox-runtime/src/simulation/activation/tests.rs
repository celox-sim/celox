use super::*;
use crate::{AbsoluteAddr, MemoryLayout, backend::EventHandle};
use num_bigint::BigUint;

#[derive(Clone, Copy, Debug)]
struct NoEvent;
impl EventHandle for NoEvent {
    fn id(&self) -> usize {
        unreachable!()
    }
    fn addr(&self) -> AbsoluteAddr {
        unreachable!()
    }
}

/// A layout of no state objects, four-state: the probe backend places its
/// slots itself.
struct NoObjects;
impl celox_state_layout::LayoutSource<AbsoluteAddr> for NoObjects {
    fn layout_input(
        &self,
        _: celox_state_layout::MemoryLayoutMode,
    ) -> celox_state_layout::LayoutInput<AbsoluteAddr> {
        celox_state_layout::LayoutInput {
            state_objects: vec![],
            working_addresses: vec![],
            sparse_addresses: vec![],
            unpacked_arrays: Default::default(),
            requirements: Default::default(),
            ff_referenced_addresses: Default::default(),
            num_events: 0,
            runtime_event_sites: vec![],
            lane_writers: Default::default(),
            access_rank: Default::default(),
            call_stack: None,
        }
    }
}

/// The eight-bit four-state slot `index`: its value plane at byte `2 *
/// index`, its mask plane after it.
fn slot(index: usize) -> SignalSlot {
    SignalSlot {
        offset: 2 * index,
        width: 8,
        is_4state: true,
        array_layout: None,
    }
}

/// A deliberately destructive kernel: even a failing call overwrites all
/// rebound slots. This exercises cleanup after backend errors and after
/// an unexpected terminal status without relying on a particular JIT. Its
/// last two slots are outside the explicit entry (see [`slot`]).
struct ProbeBackend {
    explicit: bool,
    writes: usize,
    traced: Vec<(usize, usize)>,
    memory: Vec<u8>,
    layout: MemoryLayout,
    outcome: Option<celox_design::ProcessStatus>,
}
impl ProbeBackend {
    fn new(values: &[Value], outcome: Option<celox_design::ProcessStatus>) -> Self {
        let mut backend = Self {
            explicit: false,
            writes: 0,
            traced: Vec::new(),
            memory: vec![0; 2 * values.len()],
            layout: MemoryLayout::build(
                &NoObjects,
                true,
                celox_state_layout::MemoryLayoutMode::Packed,
            ),
            outcome,
        };
        for (index, value) in values.iter().enumerate() {
            backend.put(slot(index), value);
        }
        backend
    }
    fn value(&self, signal: SignalSlot) -> Value {
        (
            self.memory[signal.offset].into(),
            self.memory[signal.offset + 1].into(),
        )
    }
    fn put(&mut self, signal: SignalSlot, value: &Value) {
        let byte = |value: &BigUint| value.to_u64_digits().first().copied().unwrap_or(0) as u8;
        self.memory[signal.offset] = byte(&value.0);
        self.memory[signal.offset + 1] = byte(&value.1);
    }
    fn values(&self) -> Vec<Value> {
        (0..self.memory.len() / 2)
            .map(|index| self.value(slot(index)))
            .collect()
    }
}
impl SimBackend for ProbeBackend {
    type Event = NoEvent;
    fn event_probe_has_explicit_access(&self, kernel: usize, resume: u32) -> bool {
        self.explicit && kernel == 9 && resume == 12
    }
    fn run_process(&mut self, kernel: usize) -> Result<(), SimulatorErrorCode> {
        assert_eq!(kernel, 9);
        assert_eq!(self.value(slot(0)).0, 12u8.into());
        assert_eq!(self.value(slot(3)).0, 103u8.into());
        assert_eq!(self.value(slot(4)), (3u8.into(), 2u8.into()));
        if self.explicit {
            // Neither the unrelated private slot nor the unrelated local
            // should have been rebound for this entry.
            assert_eq!(self.value(slot(7)).0, 7u8.into());
            assert_eq!(self.value(slot(8)).0, 8u8.into());
            self.memory[..6].fill(255);
            self.memory[10..14].fill(255);
        } else {
            assert_eq!(self.value(slot(7)).0, 107u8.into());
            assert_eq!(self.value(slot(8)), (3u8.into(), 2u8.into()));
            self.memory.fill(255);
        }
        match self.outcome {
            Some(status) => {
                self.put(slot(1), &(status.code().into(), 0u8.into()));
                self.put(slot(5), &(42u8.into(), 4u8.into()));
                Ok(())
            }
            None => Err(SimulatorErrorCode::InternalError),
        }
    }
    fn set<T: Copy>(&mut self, signal: SignalSlot, val: T) {
        assert!(std::mem::size_of::<T>() <= 8);
        let mut bytes = [0u8; 8];
        // SAFETY: val is readable for size_of::<T>() bytes; the array is
        // eight bytes and the assertion bounds the copy.
        unsafe {
            std::ptr::copy_nonoverlapping(
                (&val as *const T).cast::<u8>(),
                bytes.as_mut_ptr(),
                std::mem::size_of::<T>(),
            );
        }
        self.put(signal, &(u64::from_ne_bytes(bytes).into(), 0u8.into()));
    }
    fn get_as<T: Default + Copy>(&self, signal: SignalSlot) -> T {
        assert!(std::mem::size_of::<T>() <= 8);
        let bytes = self
            .value(signal)
            .0
            .to_u64_digits()
            .first()
            .copied()
            .unwrap_or(0)
            .to_ne_bytes();
        // SAFETY: the probe requests only integer status/control types,
        // for which all bit patterns are valid, within the checked width.
        unsafe { std::ptr::read_unaligned(bytes.as_ptr().cast::<T>()) }
    }
    fn set_wide(&mut self, signal: SignalSlot, value: BigUint) {
        self.put(signal, &(value, 0u8.into()));
    }
    fn set_four_state(&mut self, signal: SignalSlot, value: BigUint, mask: BigUint) {
        self.put(signal, &(value, mask));
    }
    fn get(&self, signal: SignalSlot) -> BigUint {
        self.value(signal).0
    }
    fn get_four_state(&self, signal: SignalSlot) -> (BigUint, BigUint) {
        self.value(signal)
    }
    fn eval_comb(&mut self) -> Result<(), SimulatorErrorCode> {
        unreachable!()
    }
    fn eval_apply_ff_at(&mut self, _: NoEvent) -> Result<(), SimulatorErrorCode> {
        unreachable!()
    }
    fn eval_only_ff_at(&mut self, _: NoEvent) -> Result<(), SimulatorErrorCode> {
        unreachable!()
    }
    fn apply_ff_at(&mut self, _: NoEvent) -> Result<(), SimulatorErrorCode> {
        unreachable!()
    }
    fn resolve_signal(&self, _: &AbsoluteAddr) -> SignalSlot {
        unreachable!()
    }
    fn resolve_event(&self, _: &AbsoluteAddr) -> NoEvent {
        unreachable!()
    }
    fn resolve_event_opt(&self, _: &AbsoluteAddr) -> Option<NoEvent> {
        unreachable!()
    }
    fn resolve_eval_only_event(&self, _: &AbsoluteAddr) -> Option<NoEvent> {
        unreachable!()
    }
    fn resolve_apply_event(&self, _: &AbsoluteAddr) -> Option<NoEvent> {
        unreachable!()
    }
    fn memory_as_ptr(&self) -> (*const u8, usize) {
        (self.memory.as_ptr(), self.memory.len())
    }
    fn mark_vcd_range(&mut self, offset: usize, len: usize) {
        self.traced.push((offset, len));
    }
    fn memory_as_mut_ptr(&mut self) -> (*mut u8, usize) {
        self.writes += 1;
        (self.memory.as_mut_ptr(), self.memory.len())
    }
    fn runtime_event_buffer_as_ptr(&self) -> (*const u8, usize) {
        unreachable!()
    }
    fn stable_region_size(&self) -> usize {
        unreachable!()
    }
    fn layout(&self) -> &MemoryLayout {
        &self.layout
    }
    fn heap(&self) -> &celox_heap::Heap {
        unreachable!()
    }
    fn heap_mut(&mut self) -> &mut celox_heap::Heap {
        unreachable!()
    }
    fn id_to_addr_slice(&self) -> &[AbsoluteAddr] {
        unreachable!()
    }
    fn id_to_event_slice(&self) -> &[NoEvent] {
        unreachable!()
    }
    fn num_events(&self) -> usize {
        unreachable!()
    }
    fn clear_triggered_bits(&mut self) {
        unreachable!()
    }
    fn mark_triggered_bit(&mut self, _: usize) {
        unreachable!()
    }
    fn get_triggered_bits(&self) -> bit_set::BitSet {
        unreachable!()
    }
}

#[test]
fn restore_writes_and_traces_only_changed_private_runs() {
    let values: Vec<Value> = (0u8..7).map(|i| (i.into(), (i + 10).into())).collect();
    let mut backend = ProbeBackend::new(&values, None);
    let layout = Arc::new(ImageLayout::new(
        &[slot(0), slot(1), slot(3), slot(5)],
        true,
    ));
    let image = FrameImage::capture(&layout, &backend);
    image.restore(&mut backend);
    assert_eq!(backend.writes, 0);
    assert!(backend.traced.is_empty());

    backend.memory[3] ^= 1; // mask only, second slot of the first run
    backend.memory[4] ^= 1; // an unrelated slot between private runs
    backend.memory[10] ^= 1; // value only, last run
    image.restore(&mut backend);
    assert_eq!(backend.writes, 2);
    assert_eq!(backend.traced, [(0, 4), (10, 2)]);
    assert_eq!(backend.value(slot(1)), values[1]);
    assert_eq!(backend.value(slot(2)), (3u8.into(), 12u8.into()));
    assert_eq!(backend.value(slot(5)), values[5]);
    image.restore(&mut backend);
    assert_eq!(backend.writes, 2);
    assert_eq!(backend.traced.len(), 2);
}

#[test]
fn probe_restores_all_slots_on_success_backend_error_and_unexpected_status() {
    let private: Vec<_> = [0, 1, 2, 3, 5, 7].into_iter().map(slot).collect();
    let probe = celox_design::ProcessEventProbe {
        result: slot(5),
        resume: 12,
        inputs: vec![slot(4), slot(3), slot(4)],
        scratch: vec![slot(5), slot(6)],
    };
    let mut refs = crate::timing::ProcessRefs::new(slot(1), slot(2));
    refs.resume = slot(0);
    refs.frame = Some(celox_design::ProcessFrame {
        call_returns: Vec::new(),
        resume_count: 13,
        private: private.clone(),
        locals: vec![slot(4), slot(8)],
        random: slot(3),
        seed: 1,
        starts_with_event_wait: false,
        event_probes: vec![probe.clone()],
    });
    let mut activation = Activation::root(9);
    let layout = Arc::new(ImageLayout::new(&private, true));
    let values: Vec<Value> = [0u64, 1, 2, 3, 5, 7]
        .into_iter()
        .map(|index| ((100 + index).into(), 0u8.into()))
        .collect();
    activation.private = FrameImage::from_values(&layout, &values);
    activation.locals = vec![Some(0), Some(0)];
    let cells = vec![(3u8.into(), 2u8.into())];
    let activation_before = activation.clone();
    let mut storage = ProbeStorage::default();
    for explicit in [true, false] {
        for outcome in [
            Some(celox_design::ProcessStatus::EventProbe),
            None,
            Some(celox_design::ProcessStatus::Yield),
        ] {
            // Each probe observes a new resident image, even on a cache hit.
            let base = outcome.map_or(16, |s| s.code());
            let before: Vec<_> = (base..base + 7)
                .chain([7, 8])
                .map(|value| (value.into(), (value + 8).into()))
                .collect();
            let mut backend = ProbeBackend::new(&before, outcome);
            backend.explicit = explicit;
            let result = event_probe(
                &mut storage,
                &mut backend,
                &refs,
                &activation,
                &cells,
                &probe,
            );
            if outcome == Some(celox_design::ProcessStatus::EventProbe) {
                assert_eq!(result.unwrap(), (42u8.into(), 4u8.into()));
            } else {
                assert!(result.is_err());
            }
            assert_eq!(backend.values(), before);
            assert_eq!(activation, activation_before);
            assert_eq!(cells, [(3u8.into(), 2u8.into())]);
        }
        assert_eq!(storage.bytes.len(), if explicit { 14 } else { 18 });
    }
}

#[test]
fn probe_backup_spans_disjoint_array_planes_without_copying_neighbors() {
    let values = (0u8..8)
        .map(|i| (i.into(), (i + 16).into()))
        .collect::<Vec<Value>>();
    let mut backend = ProbeBackend::new(&values, None);
    let array = SignalSlot {
        offset: 0,
        width: 10,
        is_4state: true,
        array_layout: Some(crate::SignalArrayLayout {
            element_width: 5,
            element_count: 2,
            element_stride: 2,
            plane_size: 8,
        }),
    };
    let mut bytes = Vec::new();
    let before = backend.memory.clone();
    for four_state in [true, false] {
        backend.memory.copy_from_slice(&before);
        backend.traced.clear();
        // Layout order is independent of declaration order. Reuse the same
        // scratch bytes for a smaller backup without replaying the old mask.
        let runs = frame_image::ImageRuns::for_probe(vec![slot(7), array, slot(7)], four_state);
        runs.save(&backend, &mut bytes);
        backend.memory.fill(0xff);
        runs.restore(&mut backend, &bytes);
        let mut want = vec![0xff; before.len()];
        want[..4].copy_from_slice(&before[..4]);
        want[14] = before[14];
        if four_state {
            want[8..12].copy_from_slice(&before[8..12]);
            want[15] = before[15];
            assert_eq!(backend.traced, [(0, 4), (8, 4), (14, 2)]);
        } else {
            assert_eq!(backend.traced, [(0, 4), (14, 1)]);
        }
        assert_eq!(backend.memory, want);
    }
}

#[test]
fn wait_lookup_follows_rebinding_and_recycled_activations() {
    let mut refs = crate::timing::ProcessRefs::new(slot(0), slot(1));
    refs.frame = Some(celox_design::ProcessFrame {
        call_returns: Vec::new(),
        resume_count: 1,
        private: vec![slot(0), slot(1)],
        locals: vec![slot(3), slot(4)],
        random: slot(2),
        seed: 1,
        starts_with_event_wait: false,
        event_probes: Vec::new(),
    });
    let mut activation = Activation::root(6);
    activation.locals = vec![Some(0), None];
    let cells = vec![(7u8.into(), 2u8.into()), (9u8.into(), 1u8.into())];
    let mut cache = WaitLocals::default();
    let mut read = |refs: &crate::timing::ProcessRefs, activation: &Activation, slot| {
        activation_value(
            Some(&mut cache),
            std::slice::from_ref(activation),
            &cells,
            refs,
            0,
            slot,
        )
        .map(std::borrow::Cow::into_owned)
    };
    assert_eq!(read(&refs, &activation, slot(3)), Some(cells[0].clone()));
    assert_eq!(read(&refs, &activation, slot(4)), None);
    assert_eq!(read(&refs, &activation, slot(5)), None);
    activation.locals.swap(0, 1);
    assert_eq!(read(&refs, &activation, slot(3)), None);
    assert_eq!(read(&refs, &activation, slot(4)), Some(cells[0].clone()));
    activation.kernel = 8;
    activation.locals[0] = Some(1);
    refs.frame.as_mut().unwrap().locals = vec![slot(5), slot(3)];
    assert_eq!(read(&refs, &activation, slot(5)), Some(cells[1].clone()));
    assert_eq!(read(&refs, &activation, slot(3)), Some(cells[0].clone()));
}

#[test]
fn first_shadow_keeps_the_current_four_state_value() {
    // The prior save predates a side effect in an actual expression.
    let current: Value = (7u8.into(), 2u8.into());
    let mut backend = ProbeBackend::new(std::slice::from_ref(&current), None);
    let mut call = ActivationCall {
        resume: 11,
        shadowed: Vec::new(),
    };
    let mut cells = vec![Value::default(), Value::default()];
    call.shadow(&backend, &[slot(0)], 0, Some(0), &mut cells);
    backend.put(slot(0), &(9u8.into(), 0u8.into()));
    call.shadow(&backend, &[slot(0)], 0, Some(1), &mut cells);
    assert_eq!(cells[0], current);
    assert_eq!(call.shadowed, [(0, Some(0))]);
}

#[test]
fn borrowed_cells_can_move_and_swap_on_recursive_entry() {
    use celox_design::CallReference;
    let a: Value = (11u8.into(), 4u8.into());
    let b: Value = (39u8.into(), 8u8.into());
    let mut backend = ProbeBackend::new(&[a.clone(), b.clone(), Value::default()], None);
    let slots = [slot(0), slot(1), slot(2)];
    let mut cells = vec![Value::default(); 2];
    let mut locals = [Some(0), Some(1), None];
    let mut live = LiveLocals::from_slots(&locals);
    let mut call = ActivationCall {
        resume: 7,
        shadowed: Vec::new(),
    };
    call.bind_references(
        &mut backend,
        &slots,
        &mut locals,
        &mut live,
        &mut cells,
        &[
            CallReference {
                actual: 0,
                formal: 1,
            },
            CallReference {
                actual: 1,
                formal: 0,
            },
        ],
    )
    .unwrap();
    assert_eq!(locals, [Some(1), Some(0), None]);
    assert_eq!(live.bindings(&locals).collect::<Vec<_>>(), [(0, 1), (1, 0)]);
    assert_eq!(backend.value(slot(1)), a);
    assert_eq!(backend.value(slot(0)), b);

    let mut inner = ActivationCall {
        resume: 16,
        shadowed: Vec::new(),
    };
    inner
        .bind_references(
            &mut backend,
            &slots,
            &mut locals,
            &mut live,
            &mut cells,
            &[CallReference {
                actual: 1,
                formal: 2,
            }],
        )
        .unwrap();
    assert_eq!(locals, [Some(1), None, Some(0)]);
    assert_eq!(live.bindings(&locals).collect::<Vec<_>>(), [(0, 1), (2, 0)]);
    assert_eq!(backend.value(slot(2)), a);
    assert_eq!(inner.shadowed, [(1, Some(0)), (2, None)]);
}

#[test]
fn invalid_borrow_sets_leave_the_callers_bindings_intact() {
    use celox_design::CallReference;
    let values: [Value; 4] = [11u8, 19, 23, 37].map(|v| (v.into(), 0u8.into()));
    let slots = [0, 1, 2, 3].map(slot);
    let first = CallReference {
        actual: 0,
        formal: 2,
    };
    for (actual, formal, second) in [
        (0, 3, Some(1)), // Two formals for one source.
        (1, 3, Some(0)), // Distinct sources that name the same cell.
        (1, 2, Some(1)), // Two sources for one formal.
        (1, 3, None),    // Unbound actual.
        (1, 3, Some(2)), // Missing cell.
        (1, 4, Some(1)), // Missing formal.
    ] {
        let mut backend = ProbeBackend::new(&values, None);
        let before = [Some(0), second, None, None];
        let mut locals = before;
        let mut cells = vec![Value::default(); 2];
        let mut call = ActivationCall {
            resume: 7,
            shadowed: Vec::new(),
        };
        let mut live = LiveLocals::from_slots(&locals);
        let result = call.bind_references(
            &mut backend,
            &slots,
            &mut locals,
            &mut live,
            &mut cells,
            &[first, CallReference { actual, formal }],
        );
        assert!(result.is_err());
        assert!(call.shadowed.is_empty());
        assert_eq!(locals, before);
        assert_eq!(live.0, LiveLocals::from_slots(&before).0);
        assert_eq!(cells, vec![Value::default(); 2]);
        assert_eq!(backend.values(), values);
    }
}

#[test]
fn live_slots_keep_frame_order_after_collection_and_rebinding() {
    let mut slots = vec![None; 2049];
    slots[2048] = Some(131);
    slots[64] = Some(25);
    let mut live = LiveLocals::from_slots(&slots);
    live.bind(&mut slots, 63, Some(117));
    live.bind(&mut slots, 64, None);
    // Collection changes cell IDs in place. The order and the bindings of
    // a forked sibling must be independent of later changes in its parent.
    slots[2048] = Some(1);
    slots[63] = Some(0);
    let child = (live.clone(), slots.clone());
    live.bind(&mut slots, 0, Some(4));
    live.bind(&mut slots, 63, None);
    assert_eq!(
        live.bindings(&slots).collect::<Vec<_>>(),
        [(0, 4), (2048, 1)]
    );
    assert_eq!(
        child.0.bindings(&child.1).collect::<Vec<_>>(),
        [(63, 0), (2048, 1)]
    );
    let restored = LiveLocals::from_slots(&slots);
    assert!(restored.bindings(&slots).eq(live.bindings(&slots)));
}
