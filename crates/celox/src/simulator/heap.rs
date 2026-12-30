//! Collecting the heap that handle slots in state memory refer to.

use std::sync::Arc;

use celox_heap::{HANDLE_BYTES, Handle, HandleKind, Root};

#[cfg(feature = "host-runtime")]
use super::host::Simulator;
use crate::backend::{MemoryLayout, SimBackend};

/// Handles in a flattened record may start partway through a byte. The
/// five-byte window includes at most seven bits on either side of the ID.
pub(crate) fn read_handle(bytes: &[u8], bit: usize) -> Handle {
    let shift = bit % 8;
    let len = HANDLE_BYTES + usize::from(shift != 0);
    let mut word = [0u8; 8];
    word[..len].copy_from_slice(&bytes[bit / 8..][..len]);
    (u64::from_le_bytes(word) >> shift) as Handle
}

#[cfg(any(feature = "host-runtime", test))]
pub(crate) fn write_handle(bytes: &mut [u8], bit: usize, handle: Handle) {
    let shift = bit % 8;
    let len = HANDLE_BYTES + usize::from(shift != 0);
    let dest = &mut bytes[bit / 8..][..len];
    let mut word = [0u8; 8];
    word[..len].copy_from_slice(dest);
    let keep = u64::from_le_bytes(word) & !(u64::from(Handle::MAX) << shift);
    let merged = keep | (u64::from(handle) << shift);
    dest.copy_from_slice(&merged.to_le_bytes()[..len]);
}

/// The slots and the start of this value are both measured in bits.
pub(crate) fn retain_handle_slots(
    roots: &mut Vec<Root>,
    slots: &[(usize, HandleKind)],
    start: usize,
    width: usize,
    value: &num_bigint::BigUint,
) {
    // The slots are sorted. Walk the little-endian digits once, including
    // for unaligned packed handles that straddle two digits. Zero is both
    // the null object and the empty string, neither of which needs a root.
    let mut digits = value.iter_u32_digits().peekable();
    let Some(mut word) = digits.next() else {
        return;
    };
    let mut base = start;
    let end = start + width;
    for &(offset, kind) in slots_within(slots, start, end) {
        while offset - base >= celox_design::HANDLE_WIDTH {
            let Some(next) = digits.next() else { return };
            word = next;
            base += celox_design::HANDLE_WIDTH;
        }
        let shift = offset - base;
        let mut handle = word >> shift;
        if shift != 0 {
            handle |= digits.peek().copied().unwrap_or(0) << (u32::BITS as usize - shift);
        }
        if handle != 0 {
            roots.push(Root { kind, handle });
        }
    }
}

/// The handle slots of `slots`, which are sorted by offset, whose offsets lie
/// in `start..end`: a range of them, found by bisection rather than by a scan
/// of every slot for every value.
pub(crate) fn slots_within(
    slots: &[(usize, HandleKind)],
    start: usize,
    end: usize,
) -> &[(usize, HandleKind)] {
    let first = slots.partition_point(|&(offset, _)| offset < start);
    let last = slots.partition_point(|&(offset, _)| offset < end);
    &slots[first..last.max(first)]
}

/// The heap handle slots of the frames an activation of `kernel` is suspended
/// inside, by bit offset in `saved`'s stack, with what each holds. The first
/// frame is the callee of the kernel's call at its resume point, each next one
/// the callee of the call its caller is suspended in (see
/// [`celox_design::FunctionFrame`]). `None` when the chain does not fit the
/// stack exactly: it is not one this design saved.
pub(crate) fn saved_frame_handles<A>(
    schema: &celox_design::RuntimeSchema<A>,
    kernel: usize,
    saved: &celox_runtime::SavedCalls,
) -> Option<Vec<(usize, celox_design::ValueKind)>> {
    let mut handles = Vec::new();
    visit_saved_frames(schema, kernel, saved, |base, frame| {
        handles.extend(
            frame
                .handles
                .iter()
                .map(|&(offset, kind)| ((base + offset) * 8, kind)),
        );
        handles.extend(
            frame
                .embedded_strings
                .iter()
                .map(|&bit| (base * 8 + bit, celox_design::ValueKind::StrRef)),
        );
    })?;
    Some(handles)
}

/// Only the continuation is rolled back on disable. Keep all writes
/// through references made since the caller entered the block.
pub(crate) fn saved_continuation<A>(
    schema: &celox_design::RuntimeSchema<A>,
    kernel: usize,
    saved: &celox_runtime::SavedCalls,
) -> Option<(usize, u64)> {
    let mut point = None;
    visit_saved_frames(schema, kernel, saved, |base, frame| {
        point = frame.resume.map(|(offset, width)| {
            let pos = base + offset;
            let mut raw = [0; 8];
            let len = width.div_ceil(8);
            raw[..len].copy_from_slice(&saved.stack[pos..pos + len]);
            (pos, u64::from_le_bytes(raw))
        });
    })?;
    point
}

pub(crate) fn visit_saved_frames<A>(
    schema: &celox_design::RuntimeSchema<A>,
    kernel: usize,
    saved: &celox_runtime::SavedCalls,
    mut visit: impl FnMut(usize, &celox_design::FunctionFrame),
) -> Option<()> {
    let stack = saved.stack.as_slice();
    let find = |calls: &[celox_design::CallResume], point: u64| {
        calls
            .iter()
            .find(|call| u64::from(call.point) == point)
            .map(|call| call.function as usize)
    };
    let mut next = schema
        .process_call_resumes
        .get(kernel)
        .and_then(|calls| find(calls, saved.resume));
    let mut base = 0;
    while let Some(function) = next {
        // A frame the chain names must be there whole.
        let frame = schema.function_frames.get(function)?;
        if base + frame.size > stack.len() {
            return None;
        }
        visit(base, frame);
        next = frame.resume.and_then(|(offset, width)| {
            let bytes = width.div_ceil(8);
            let mut raw = [0; 8];
            raw[..bytes].copy_from_slice(&stack[base + offset..base + offset + bytes]);
            find(&frame.calls, u64::from_le_bytes(raw))
        });
        base += frame.size;
    }
    (base == stack.len()).then_some(())
}

pub(crate) fn retain_call_stacks<A>(
    schema: &celox_design::RuntimeSchema<A>,
    process_roots: &mut Vec<Root>,
    stacks: &[(usize, &celox_runtime::SavedCalls)],
) {
    for &(kernel, saved) in stacks {
        let handles = saved_frame_handles(schema, kernel, saved);
        debug_assert!(handles.is_some(), "the saved frames end with the stack");
        for (offset, kind) in handles.unwrap_or_default() {
            let kind = match kind {
                celox_design::ValueKind::StrRef => HandleKind::String,
                celox_design::ValueKind::ObjRef => HandleKind::Object,
                celox_design::ValueKind::Bits => continue,
            };
            let handle = read_handle(&saved.stack, offset);
            if handle != 0 {
                process_roots.push(Root { kind, handle });
            }
        }
    }
}

/// The heap handles of the design state and of running processes.
#[derive(Default)]
pub(crate) struct HeapRoots {
    /// Bit offsets of every handle slot in the stable and working
    /// regions, with what its handles refer to, sorted by offset.
    pub(super) handle_slots: Arc<[(usize, HandleKind)]>,
    /// Saved values are dense even when state memory pads array elements.
    /// Only those layouts need a second set of physical positions.
    memory_slots: Arc<[(usize, HandleKind)]>,
    /// Set while handles live outside state memory, where no collection
    /// may run: between the polls of concurrent testbench processes.
    #[cfg(feature = "host-runtime")]
    pub(crate) safepoints_blocked: bool,
    /// The merged byte ranges of state the hardware accesses, which a
    /// testbench write outside of is private to the testbench.
    #[cfg(feature = "host-runtime")]
    pub(crate) testbench_hardware_ranges: Vec<std::ops::Range<usize>>,
    pub(crate) process_roots: Vec<Root>,
    /// The timed schedule holds newer values than the last root snapshot.
    pub(crate) process_roots_pending: bool,
    /// A differential comparison inspects live handles even between collections.
    #[cfg(feature = "host-runtime")]
    pub(crate) compare_process_roots: bool,
}

impl HeapRoots {
    /// Build the handle-slot tables for `design` on `layout`.
    pub(super) fn from_design(
        layout: &MemoryLayout,
        design: &celox_design::ElaboratedDesign<crate::ir::AbsoluteAddr>,
    ) -> Self {
        let slots = handle_slots(layout, design, false);
        let strided = design.embedded_strings.keys().any(|id| {
            layout
                .unpacked_arrays
                .get(id)
                .is_some_and(|array| array.element_width != array.element_stride * 8)
        });
        let memory_slots = if strided {
            handle_slots(layout, design, true)
        } else {
            slots.clone()
        };
        Self {
            handle_slots: slots,
            memory_slots,
            ..Self::default()
        }
    }

    /// The heap roots of a simulator of `program` on `backend`, with the
    /// tables of its state layout computed once, at build.
    #[cfg(feature = "host-runtime")]
    pub(super) fn new<B: SimBackend>(backend: &B, program: &crate::ir::RuntimeProgram) -> Self {
        let mut roots = Self::from_design(backend.layout(), &program.design);
        roots.testbench_hardware_ranges = testbench_hardware_ranges(backend, program);
        roots
    }

    /// Trace the handles in `backend`'s state memory. Differential comparison
    /// limits this to stable data, so select slots before discarding null handles.
    pub(super) fn handle_roots<B: SimBackend>(
        &self,
        backend: &B,
        bytes: std::ops::Range<usize>,
    ) -> Vec<Root> {
        let (memory, len) = backend.memory_as_ptr();
        self.memory_slots
            .iter()
            .filter_map(|&(bit, kind)| {
                let start = bit / 8;
                let width = HANDLE_BYTES + usize::from(!bit.is_multiple_of(8));
                if !bytes.contains(&start) || start + width > len {
                    return None;
                }
                // SAFETY: only the bytes covering this slot are read, and the
                // bounds check above includes any partial trailing byte.
                let window = unsafe { std::slice::from_raw_parts(memory.add(start), width) };
                let handle = read_handle(window, bit % 8);
                (handle != 0).then_some(Root { kind, handle })
            })
            .collect()
    }
}

/// See [`HeapRoots::handle_slots`].
fn handle_slots(
    layout: &MemoryLayout,
    design: &celox_design::ElaboratedDesign<crate::ir::AbsoluteAddr>,
    physical: bool,
) -> Arc<[(usize, HandleKind)]> {
    let mut slots = Vec::new();
    for (address, metadata) in &design.state_objects {
        let (kind, fields) = match metadata.value_kind {
            celox_design::ValueKind::Bits => {
                let Some(fields) = design.embedded_strings.get(address) else {
                    continue;
                };
                (HandleKind::String, Some(fields))
            }
            celox_design::ValueKind::StrRef => (HandleKind::String, None),
            celox_design::ValueKind::ObjRef => (HandleKind::Object, None),
        };
        // A sparse edge store may copy a whole record containing strings.
        // Its dirty chunks publish to stable state before a heap safepoint.
        // Unmarked chunks can hold stale parts of a handle and are never roots.
        let elements = fields.map_or(metadata.width / celox_design::HANDLE_WIDTH, Vec::len);
        let bases = layout.offsets.get(address).copied().into_iter().chain(
            layout
                .working_offsets
                .get(address)
                .map(|offset| layout.working_base_offset + offset),
        );
        for base in bases {
            slots.extend((0..elements).map(|index| {
                let bit = fields.map_or(index * celox_design::HANDLE_WIDTH, |v| v[index]);
                let bit = if physical {
                    let (byte, intra) = layout.map_static_bit_offset(address, bit);
                    8 * byte + intra
                } else {
                    bit
                };
                (base * 8 + bit, kind)
            }));
        }
    }
    slots.sort_unstable_by_key(|&(offset, _)| offset);
    slots.into()
}

/// See [`HeapRoots::testbench_hardware_ranges`].
#[cfg(feature = "host-runtime")]
fn testbench_hardware_ranges<B: SimBackend>(
    backend: &B,
    program: &crate::ir::RuntimeProgram,
) -> Vec<std::ops::Range<usize>> {
    let layout = backend.layout();
    let mut ranges: Vec<_> = program
        .rtl_accesses
        .iter()
        .chain(backend.id_to_addr_slice())
        .filter_map(|addr| {
            let start = *layout.offsets.get(addr)?;
            let planes =
                if layout.four_state && layout.is_4states.get(addr).copied().unwrap_or(false) {
                    2
                } else {
                    1
                };
            Some(start..start + layout.plane_size(addr) * planes)
        })
        .collect();
    ranges.sort_unstable_by_key(|range| (range.start, range.end));
    let mut merged: Vec<std::ops::Range<usize>> = Vec::new();
    for range in ranges {
        if let Some(last) = merged.last_mut()
            && range.start <= last.end
        {
            last.end = last.end.max(range.end);
        } else {
            merged.push(range);
        }
    }
    merged
}

#[cfg(feature = "host-runtime")]
impl<B: SimBackend> Simulator<B> {
    pub(crate) fn handle_slot_slice(&self) -> &[(usize, HandleKind)] {
        &self.heap.handle_slots
    }

    /// Bit offsets of every handle slot in the stable and working regions,
    /// with what its handles refer to, sorted by offset.
    pub(crate) fn handle_slots(&self) -> Arc<[(usize, HandleKind)]> {
        self.heap.handle_slots.clone()
    }

    pub(crate) fn saved_frame_handles(
        &self,
        kernel: usize,
        saved: &celox_runtime::SavedCalls,
    ) -> Option<Vec<(usize, celox_design::ValueKind)>> {
        saved_frame_handles(&self.program.runtime_schema, kernel, saved)
    }

    pub(crate) fn saved_continuation(
        &self,
        kernel: usize,
        saved: &celox_runtime::SavedCalls,
    ) -> Option<(usize, u64)> {
        saved_continuation(&self.program.runtime_schema, kernel, saved)
    }

    /// Validate the continuations of interrupted calls against the enclosing
    /// compiled frames. Several inlined callers can share the same frame.
    pub(super) fn valid_block_calls(
        &self,
        kernel: usize,
        calls: &[celox_runtime::BlockCall],
        saved: Option<&celox_runtime::SavedCalls>,
    ) -> bool {
        let mut units = calls.iter().filter(|call| call.unit.is_some()).peekable();
        if units.peek().is_none() {
            return true;
        }
        let Some(saved) = saved else { return false };
        let mut valid = true;
        let visited = visit_saved_frames(
            &self.program.runtime_schema,
            kernel,
            saved,
            |base, frame| {
                while let Some(call) = units.next_if(|call| call.top == base + frame.size) {
                    let (offset, point) = call.unit.expect("a watched unit");
                    valid &= saved.resume == call.resume
                        && u16::try_from(point).is_ok()
                        && frame.resume.is_some_and(|(slot, width)| {
                            offset == base + slot && width == celox_design::PROCESS_RESUME_WIDTH
                        })
                        && frame.calls.iter().all(|c| u64::from(c.point) != point);
                }
            },
        );
        visited.is_some() && valid && units.next().is_none()
    }

    /// Trace the handles in state memory. Differential comparison limits
    /// this to stable data, so select slots before discarding null handles.
    pub(crate) fn handle_roots(&self, bytes: std::ops::Range<usize>) -> Vec<Root> {
        self.heap.handle_roots(&self.backend, bytes)
    }

    /// The fault a heap operation of compiled code recorded since the last
    /// check, as a runtime error.
    pub(crate) fn take_heap_fault(&mut self) -> Result<(), crate::RuntimeErrorCode> {
        crate::backend::take_heap_fault(self.backend.heap_mut())
    }

    /// Collect the heap between time slots, if enough was allocated. Runtime
    /// events still in the backend's buffer are taken first, which reads
    /// their string arguments.
    pub(crate) fn heap_safepoint(&mut self) {
        if self.heap.safepoints_blocked
            || self.heap.process_roots_pending
            || !self.backend.heap().should_collect()
        {
            return;
        }
        self.stash_runtime_events();
        self.maybe_collect_heap([]);
    }

    /// Collect the heap if enough was allocated since the last collection.
    /// State memory and `extra_roots` must hold every live handle: the
    /// caller runs this only where no copy of a handle is anywhere else.
    pub(crate) fn maybe_collect_heap(&mut self, extra_roots: impl IntoIterator<Item = Root>) {
        // A host-side allocation after a timed step may cross the threshold.
        // Never collect against an earlier step's roots.
        if self.heap.process_roots_pending || !self.backend.heap().should_collect() {
            return;
        }
        let roots = self.handle_roots(0..usize::MAX);
        self.backend.heap_mut().collect(
            roots
                .into_iter()
                .chain(self.heap.process_roots.iter().copied())
                .chain(extra_roots),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unaligned_handle_updates_preserve_surrounding_bits() {
        for bit in 0..=32 {
            let initial = 0x51cc_fad0_97a0_12edu64;
            let mut bytes = initial.to_le_bytes();
            assert_eq!(read_handle(&bytes, bit), (initial >> bit) as Handle);
            for id in [0xdead_beef, 0, Handle::MAX] {
                write_handle(&mut bytes, bit, id);
                assert_eq!(read_handle(&bytes, bit), id);
                let mask = u64::from(Handle::MAX) << bit;
                assert_eq!(u64::from_le_bytes(bytes) & !mask, initial & !mask);
            }
        }
    }

    #[test]
    fn handle_words_preserve_unaligned_slots_aliases_and_partial_last_word() {
        use celox_heap::HandleKind::*;
        let bytes = [0x7c, 0x95, 0, 0, 0, 0, 0x4b, 0x39, 0xda];
        let slots = [
            (0, String),
            (11, String),
            (12, Object),
            (13, String),
            (14, String),
            (14, Object),
            (17, String),
            (19, Object),
            (20, String),
            (26, Object),
        ];
        for len in 0..=bytes.len() {
            let value = num_bigint::BigUint::from_bytes_le(&bytes[..len]);
            let mut roots = Vec::new();
            let bits = slots.map(|(offset, kind)| (offset * 8, kind));
            retain_handle_slots(&mut roots, &bits, 11 * 8, 96, &value);
            let expected: Vec<_> = slots
                .iter()
                .filter_map(|&(offset, kind)| {
                    let start = offset.checked_sub(11)?;
                    let mut raw = [0; 4];
                    for (out, byte) in raw.iter_mut().zip(bytes[..len].get(start..)?) {
                        *out = *byte;
                    }
                    let handle = u32::from_le_bytes(raw);
                    (handle != 0).then_some(Root { kind, handle })
                })
                .collect();
            assert_eq!(roots, expected, "input bytes: {len}");
        }
    }

    #[test]
    fn unaligned_nba_retains_only_the_selected_handles() {
        let slots = [
            (6, HandleKind::String),
            (41, HandleKind::String),
            (75, HandleKind::String),
        ];
        let value = num_bigint::BigUint::from(0xdead_beefu32) << 5usize;
        let mut roots = Vec::new();
        retain_handle_slots(&mut roots, &slots, 36, 37, &value);
        assert_eq!(roots, [Root::string(0xdead_beef)]);
    }

    #[test]
    fn slots_within_are_those_a_scan_finds() {
        // Sorted, gapped and adjacent offsets of both kinds; ranges inside,
        // across, before, after and between them, and empty ones.
        let slots: Vec<(usize, HandleKind)> = [0, 8, 16, 40, 48, 49, 100, 108]
            .into_iter()
            .enumerate()
            .map(|(index, offset)| {
                let kind = if index % 3 == 0 {
                    HandleKind::String
                } else {
                    HandleKind::Object
                };
                (offset, kind)
            })
            .collect();
        for start in 0..120 {
            for end in 0..120 {
                let scanned: Vec<_> = slots
                    .iter()
                    .filter(|&&(offset, _)| offset >= start && offset < end)
                    .copied()
                    .collect();
                assert_eq!(
                    slots_within(&slots, start, end),
                    &scanned[..],
                    "{start}..{end}"
                );
            }
        }
        assert!(slots_within(&[], 0, 8).is_empty());
    }
}
