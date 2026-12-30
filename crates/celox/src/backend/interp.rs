//! Tier-0 interpreting execution backend.
//!
//! [`InterpBackend`] runs frontend expression plans or executes laid-out SIR
//! on the Tier-0 interpreter ([`crate::interpreter::execute_unit`])
//! instead of generated machine code. It shares the exact memory image ABI
//! with `JitBackend` — little-endian byte packing, four-state value
//! and mask regions stored adjacently per object, the runtime-event-buffer
//! and comb-capture-enable pointers installed into the state header, and the
//! triggered-bits bitset region — so a simulation can migrate individual
//! execution units between the interpreter and compiled tiers without any
//! state translation.
//!
//! Trigger marking follows the compiled per-kind protocol: the first word
//! of every trigger-bearing object is snapshotted at group entry, and each
//! store or commit with triggers extracts its range's old and new values to
//! detect posedge/negedge edges and active reset levels. Marking only runs
//! when the backend is constructed with `emit_triggers`, like the compiled
//! codegen flag.

#[cfg(hotspot_jit)]
use super::hotspot::{EntryKey, HotspotRuntime, HotspotStats};
use celox_sir::UpdateEntry;
#[cfg(feature = "host-runtime")]
mod direct;
#[cfg(hotspot_jit)]
pub(crate) use direct::Projection;

use std::sync::Arc;
#[expect(
    clippy::disallowed_types,
    reason = "FFI/JIT: views of the runtime-event ring buffer that JIT-compiled code also writes and the host runtime-event drain reads, following the same seq protocol"
)]
use std::sync::atomic::AtomicU64;
use std::sync::atomic::Ordering;

use celox_design::RegionedAbsoluteAddrBase;
use celox_sir::{
    ExecutionUnit, FrameSlot, FunctionId, FunctionUnit, SIROffset, SIRValue, TriggerIdWithKind,
};
use num_bigint::BigUint;
use num_traits::{ToPrimitive, Zero};

use super::{
    EventHandle, MemoryLayout, RuntimeEventBuffer, SimBackend, SimulatorErrorCode, get_byte_size,
    memory_image::MemoryImage,
};
#[cfg(feature = "host-runtime")]
use crate::SimulatorOptions;
use crate::backend::memory_layout::{
    RUNTIME_EVENT_HEADER_SIZE, RUNTIME_EVENT_SLOT_ARG_COUNT_OFFSET,
    RUNTIME_EVENT_SLOT_PAYLOAD_OFFSET, RUNTIME_EVENT_SLOT_SEQ_OFFSET,
    RUNTIME_EVENT_SLOT_SITE_OFFSET, RUNTIME_EVENT_WRITING, STATE_HEADER_RUNTIME_EVENT_ADDR_OFFSET,
};
use crate::dpi::ExternFunctionTable;
use crate::interpreter::{
    InterpError, InterpMachine, Registers, ResolvedAccess, StoreSnapshot, execute_prepared_unit,
};
use crate::ir::{FRAME_REGION, SPARSE_WORKING_REGION, STABLE_REGION, WORKING_REGION};
use crate::{
    HashMap, SimulatorError,
    ir::{AbsoluteAddr, LaidOutProgram, RegionedAbsoluteAddr, SignalArrayLayout, SignalSlot},
};

/// Opaque handle to an interpreted event (clock / async-reset) group.
///
/// Mirrors `EventRef` minus the compiled function pointers: the
/// address selects the SIR execution-unit group and the id participates in
/// scheduler ordering and triggered-bit bookkeeping.
#[derive(Clone, Copy, Debug)]
pub struct InterpEventRef {
    addr: AbsoluteAddr,
    id: usize,
}

impl InterpEventRef {
    /// Rebuild a handle from its parts, e.g. when a tiered simulation
    /// translates its stable event ids back onto the interpreted tier.
    pub(crate) fn from_parts(addr: AbsoluteAddr, id: usize) -> Self {
        Self { addr, id }
    }
}

impl EventHandle for InterpEventRef {
    fn id(&self) -> usize {
        self.id
    }

    fn addr(&self) -> AbsoluteAddr {
        self.addr
    }
}

/// Map an interpreter failure onto the backend error code space.
///
/// Positive statuses identify loop/runtime errors; combinational fatal captures
/// use negative statuses that encode their event site. Preserve either raw
/// identity for the simulator to distinguish before rendering event records.
fn error_code(error: InterpError) -> SimulatorErrorCode {
    match error {
        InterpError::Fatal(code) => SimulatorErrorCode::DetectedTrueLoopCode(code),
        _ => SimulatorErrorCode::InternalError,
    }
}

fn low_mask(bits: usize) -> BigUint {
    if bits <= 64 {
        return BigUint::from(narrow_mask(bits));
    }
    let mut limit = BigUint::zero();
    limit.set_bit(bits as u64, true);
    limit - 1u8
}

fn narrow_mask(bits: usize) -> u64 {
    match bits {
        0 => 0,
        64.. => u64::MAX,
        bits => (1u64 << bits) - 1,
    }
}

/// Decode a little-endian slice covering the selected bits in one plane.
/// A partial last byte needs masking only if its padding is actually set.
fn unpack_bits(bytes: &[u8], shift: usize, bits: usize) -> BigUint {
    debug_assert!(shift < 8 && bytes.len() == (shift + bits).div_ceil(8));
    if bits == 0 {
        return BigUint::zero();
    }
    if bytes.len() <= 16 {
        let mut data = [0u8; 16];
        data[..bytes.len()].copy_from_slice(bytes);
        let mask = u128::MAX >> (128 - bits);
        return BigUint::from((u128::from_le_bytes(data) >> shift) & mask);
    }
    // The unknown plane of a wide but fully known signal is all zero.
    if bytes.iter().all(|&v| v == 0) {
        return BigUint::zero();
    }
    let mut raw = BigUint::from_bytes_le(bytes);
    if shift != 0 {
        raw >>= shift;
    }
    if raw.bits() > bits as u64 {
        raw &= low_mask(bits);
    }
    raw
}

fn unpack_u64(bytes: &[u8], shift: usize, bits: usize) -> u64 {
    let mut raw = 0u128;
    for (index, byte) in bytes.iter().enumerate() {
        raw |= u128::from(*byte) << (index * 8);
    }
    ((raw >> shift) as u64) & narrow_mask(bits)
}

fn pack_u64(bytes: &mut [u8], shift: usize, bits: usize, value: u64) {
    let mut current = 0u128;
    for (index, byte) in bytes.iter().enumerate() {
        current |= u128::from(*byte) << (index * 8);
    }
    let field_mask = u128::from(narrow_mask(bits)) << shift;
    current = (current & !field_mask) | ((u128::from(value) << shift) & field_mask);
    for (index, byte) in bytes.iter_mut().enumerate() {
        *byte = (current >> (index * 8)) as u8;
    }
}

/// The element bytes of an element-strided plane starting at `offset`.
///
/// # Safety
/// `offset + array.element_extent()` must lie inside the allocation `base`
/// points at, and the plane must not be aliased while the slice lives.
unsafe fn strided_plane<'a>(
    base: *mut u8,
    offset: usize,
    array: &SignalArrayLayout,
) -> &'a mut [u8] {
    unsafe { std::slice::from_raw_parts_mut(base.add(offset), array.element_extent()) }
}

/// Write `value` into element-strided storage: each element's low
/// `element_width` bits land at its stride slot, masked to the element width
/// so no padding bits leak inside or past the slot.
///
/// # Safety
/// See [`strided_plane`].
unsafe fn scatter_strided(
    base: *mut u8,
    offset: usize,
    array: &SignalArrayLayout,
    value: &BigUint,
) {
    array.scatter(unsafe { strided_plane(base, offset, array) }, value);
}

/// Read element-strided storage back into a packed logical value, gathering
/// every byte of each element and dropping per-element padding bits.
///
/// # Safety
/// See [`strided_plane`].
unsafe fn gather_strided(base: *const u8, offset: usize, array: &SignalArrayLayout) -> BigUint {
    array.gather(unsafe { strided_plane(base.cast_mut(), offset, array) })
}

/// Interpreter view over one backend's live memory image.
///
/// Holds split borrows of the backend's storage so execution-unit slices can
/// be borrowed immutably from the SIR program at the same time.
struct Machine<'a> {
    memory: &'a mut [u64],
    layout: &'a MemoryLayout,
    extern_functions: &'a ExternFunctionTable,
    four_state: bool,
    /// Per-site enable bytes for comb capture events.
    comb_capture_enabled: &'a mut [u8],
    /// The heap that heap helper calls operate on.
    heap: &'a mut celox_heap::Heap,
    /// First-word snapshots of trigger-bearing objects taken at group entry,
    /// used by per-kind trigger edge detection.
    trigger_snapshots: &'a [((AbsoluteAddr, u32), u64)],
    /// Whether trigger detection may mark bits; mirrors the compiled
    /// `emit_triggers` codegen flag.
    emit_triggers: bool,
    /// The frames of the function calls being run.
    frames: Frames<'a>,
    /// Where the frames are.
    stack: FrameStack<'a>,
    /// The scheduler's outlined bodies, which a compiled image calls
    /// through its extern table; the interpreter runs a body itself when
    /// a unit calls it.
    scheduler_callees: &'a [ExecutionUnit<RegionedAbsoluteAddr>],
    /// Runs the call of a function unit in its native code, given the unit
    /// and the address of its entered frame, or answers `None` for the
    /// interpreter to run it. The lazy native backend installs this callback.
    native_calls: Option<NativeCalls<'a>>,
}

/// The program's function units: its own, shared, or a copy of them.
enum Functions {
    Shared(Arc<crate::ir::LaidOutProgram>),
    Owned(Vec<FunctionUnit<RegionedAbsoluteAddr>>),
}

impl Default for Functions {
    fn default() -> Self {
        Self::Owned(Vec::new())
    }
}

impl std::ops::Deref for Functions {
    type Target = [FunctionUnit<RegionedAbsoluteAddr>];

    fn deref(&self) -> &Self::Target {
        match self {
            Self::Shared(program) => &program.sir.functions,
            Self::Owned(functions) => functions,
        }
    }
}

/// The program's function units and the stack their frames live on.
#[derive(Default)]
struct Calls {
    functions: Functions,
    /// Each frame slot, by its address.
    slots: HashMap<RegionedAbsoluteAddr, FrameSlot<RegionedAbsoluteAddr>>,
    stack: Vec<u8>,
}

impl Calls {
    fn new(functions: Functions) -> Self {
        let slots = functions
            .iter()
            .flat_map(|function| &function.frame.slots)
            .map(|slot| (slot.addr, slot.clone()))
            .collect();
        Self {
            functions,
            slots,
            stack: Vec::new(),
        }
    }
}

/// What running the function units of a native image in the interpreter
/// needs besides the image: the program, its frame slots, and the image's
/// extern function table and size. The units run on the image's own state,
/// call stack and call depth, as their generated code would: a frame is the
/// same bytes in both, and a call boundary is the same contract
/// (`celox_sir::FrameLayout`, the native function call ABI).
#[cfg(lazy_native_functions)]
pub(crate) struct ImageUnits {
    program: Arc<crate::ir::LaidOutProgram>,
    slots: HashMap<RegionedAbsoluteAddr, FrameSlot<RegionedAbsoluteAddr>>,
    extern_functions: ExternFunctionTable,
    /// The bytes of the image, its header included.
    image_bytes: usize,
}

#[cfg(lazy_native_functions)]
impl ImageUnits {
    pub(crate) fn new(
        program: Arc<crate::ir::LaidOutProgram>,
        extern_functions: ExternFunctionTable,
        image_bytes: usize,
    ) -> Self {
        let slots = program
            .sir
            .functions
            .iter()
            .flat_map(|function| &function.frame.slots)
            .map(|slot| (slot.addr, slot.clone()))
            .collect();
        Self {
            program,
            slots,
            extern_functions,
            image_bytes,
        }
    }

    /// Run function unit `index` of the image whose state starts at
    /// `state`, in its frame at `frame`, as its generated code would: the
    /// caller stored the arguments in the frame and loads the outputs from
    /// it, and counted the call in the image's call depth. A suspension
    /// leaves what resumes it in the frame, as generated code does.
    ///
    /// # Safety
    ///
    /// `state` is the state of a live image of this program, at least
    /// `image_bytes` long, whose header holds the image's heap and comb
    /// capture flags, and `frame` the address of the frame of a call of unit
    /// `index` in its call stack. Nothing else uses the image during the
    /// call, as for a call of the unit's generated code.
    pub(crate) unsafe fn run(
        &self,
        state: *mut u8,
        frame: *mut u8,
        index: usize,
        native_calls: Option<NativeCalls<'_>>,
    ) -> Result<(), InterpError> {
        use crate::backend::memory_layout::STATE_HEADER_COMB_CAPTURE_ENABLED_ADDR_OFFSET;
        let layout = self.program.layout();
        let functions = &self.program.sir.functions[..];
        let function = functions
            .get(index)
            .ok_or_else(|| InterpError::Machine(format!("no function unit {index}")))?;
        let call_stack = layout
            .call_stack
            .ok_or_else(|| InterpError::Machine("an image without a call stack".to_string()))?;
        let header = |offset: usize| {
            // SAFETY: the header words of a live image.
            unsafe { state.add(offset).cast::<u64>().read_unaligned() as usize }
        };
        let base = (frame as usize)
            .checked_sub(state as usize + call_stack.base_offset)
            .filter(|&base| base + function.frame.size <= call_stack.size)
            .ok_or_else(|| InterpError::Machine("a frame outside the call stack".to_string()))?;
        if call_stack.base_offset + call_stack.size > self.image_bytes
            || call_stack.depth_offset % 8 != 0
        {
            return Err(InterpError::Machine(
                "a call stack outside the image".to_string(),
            ));
        }
        // SAFETY: the image's state, the one view of it the machine accesses
        // the state, the frames and the call depth through, and the buffers
        // its header points at, outside the image, which the caller's
        // generated code would use the same way.
        let (memory, comb_capture_enabled, heap) = unsafe {
            (
                std::slice::from_raw_parts_mut(state.cast::<u64>(), self.image_bytes / 8),
                std::slice::from_raw_parts_mut(
                    header(STATE_HEADER_COMB_CAPTURE_ENABLED_ADDR_OFFSET) as *mut u8,
                    layout.runtime_event_site_layouts.len().max(1),
                ),
                &mut *(header(celox_state_layout::STATE_HEADER_HEAP_ADDR_OFFSET)
                    as *mut celox_heap::Heap),
            )
        };
        let mut machine = Machine {
            memory,
            layout,
            extern_functions: &self.extern_functions,
            four_state: layout.four_state,
            comb_capture_enabled,
            heap,
            trigger_snapshots: &[],
            // Generated function units mark no triggers (see
            // `LaidOutProgram::reject_unsupported_callee_stores`).
            emit_triggers: false,
            frames: Frames {
                functions,
                slots: &self.slots,
                // The caller entered the frame.
                bases: vec![base],
            },
            stack: FrameStack::Image {
                base: call_stack.base_offset,
                size: call_stack.size,
                depth: call_stack.depth_offset,
            },
            scheduler_callees: &[],
            native_calls,
        };
        crate::interpreter::execute_unit_with_functions(
            &function.unit,
            &mut machine,
            &[],
            layout.four_state,
            functions,
        )
        .map(|_| ())
    }
}

/// Runs function unit `index` in its native code, with the image's state
/// at `state` and the frame of the call at `frame`, and answers its status,
/// or `None` for the interpreter to run it.
///
/// Both pointers come from the interpreter's view of the image, which it
/// does not use until the call returns: the native code changes the image
/// as a call of an extern function may.
pub(crate) type NativeCalls<'a> = &'a dyn Fn(usize, *mut u8, *mut u8) -> Option<i64>;

/// Where the frames of function calls live.
enum FrameStack<'a> {
    /// The interpreter's own stack, grown as calls enter frames.
    Owned(&'a mut Vec<u8>),
    /// The call-stack region of the native image the machine's memory is:
    /// its byte offset and size, and the byte offset of its call-depth word,
    /// which a call keeps as the call guard of generated code does
    /// (`celox_sir::extern_abi::NATIVE_FUNCTION_GUARD_TAG`). The machine
    /// reaches all three through its memory, its one view of the image.
    Image {
        base: usize,
        size: usize,
        depth: usize,
    },
}

impl FrameStack<'_> {
    fn reborrow(&mut self) -> FrameStack<'_> {
        match self {
            Self::Owned(stack) => FrameStack::Owned(stack),
            &mut Self::Image { base, size, depth } => FrameStack::Image { base, size, depth },
        }
    }

    /// The bytes of the stack, in `memory` for an image's.
    fn bytes<'s>(&'s mut self, memory: &'s mut [u64]) -> &'s mut [u8] {
        match self {
            Self::Owned(stack) => stack,
            &mut Self::Image { base, size, .. } => &mut memory_bytes(memory)[base..base + size],
        }
    }

    /// Enter the frame of a call that ends at byte `end` of the stack.
    fn enter(&mut self, memory: &mut [u64], end: usize) -> Result<(), InterpError> {
        match self {
            Self::Owned(stack) => {
                if stack.len() < end {
                    stack.resize(end, 0);
                }
                Ok(())
            }
            &mut Self::Image { size, depth, .. } => {
                if end > size {
                    return Err(InterpError::Machine("stack overflow".to_string()));
                }
                let calls = &mut memory[depth / 8];
                if *calls >= celox_sir::MAX_CALL_DEPTH as u64 {
                    return Err(InterpError::Machine(format!(
                        "calls nested deeper than {}",
                        celox_sir::MAX_CALL_DEPTH
                    )));
                }
                *calls += 1;
                Ok(())
            }
        }
    }

    /// Leave the frame of a call that [`Self::enter`] entered.
    fn leave(&mut self, memory: &mut [u64]) {
        if let &mut Self::Image { depth, .. } = self {
            memory[depth / 8] -= 1;
        }
    }
}

/// The bytes of `memory`.
fn memory_bytes(memory: &mut [u64]) -> &mut [u8] {
    // SAFETY: the bytes of the words, which have no padding, and any byte
    // value is a valid `u8`; the slice borrows `memory`.
    unsafe { std::slice::from_raw_parts_mut(memory.as_mut_ptr().cast::<u8>(), memory.len() * 8) }
}

/// The frames entered by the calls a unit is running, innermost last; their
/// bytes are in the machine's [`FrameStack`].
struct Frames<'a> {
    functions: &'a [FunctionUnit<RegionedAbsoluteAddr>],
    slots: &'a HashMap<RegionedAbsoluteAddr, FrameSlot<RegionedAbsoluteAddr>>,
    bases: Vec<usize>,
}

impl Frames<'_> {
    /// The slot that `addr` names and the byte offset of its value plane in
    /// the stack, in the innermost frame.
    fn slot(
        &self,
        addr: &RegionedAbsoluteAddr,
    ) -> Result<(&FrameSlot<RegionedAbsoluteAddr>, usize), InterpError> {
        let slot = self.slots.get(addr).ok_or_else(|| {
            InterpError::Machine(format!("no frame slot {}", addr.absolute_addr()))
        })?;
        let base = self.bases.last().ok_or_else(|| {
            InterpError::Machine("frame slot accessed outside a function".to_string())
        })?;
        Ok((slot, base + slot.offset))
    }

    /// The bit offset of an access of `slot`, which must lie within the
    /// slot: static, or for a slot holding an unpacked array also computed
    /// at run time, in the array's logical packed layout.
    fn bit_offset(
        slot: &FrameSlot<RegionedAbsoluteAddr>,
        access: &ResolvedAccess<'_>,
        bits: usize,
    ) -> Result<usize, InterpError> {
        let dynamic =
            |position: usize| access.dynamics[position].and_then(|value| value.payload.to_usize());
        let offset = match (access.offset, slot.element_width) {
            (SIROffset::Static(offset), _)
            | (
                SIROffset::PackedElements {
                    bit_offset: offset, ..
                },
                Some(_),
            ) => Some(*offset),
            (SIROffset::Dynamic(_), Some(_)) => dynamic(0),
            (
                SIROffset::Element {
                    element_width,
                    bit_offset,
                    dynamic_bit_offset,
                    ..
                },
                Some(_),
            ) => {
                let extra = match dynamic_bit_offset {
                    Some(_) => dynamic(1),
                    None => Some(0),
                };
                dynamic(0)
                    .and_then(|index| index.checked_mul(*element_width))
                    .zip(extra)
                    .and_then(|(start, extra)| start.checked_add(bit_offset + extra))
            }
            _ => None,
        };
        match offset {
            Some(offset)
                if offset
                    .checked_add(bits)
                    .is_some_and(|end| end <= slot.width) =>
            {
                Ok(offset)
            }
            _ => Err(InterpError::Machine(format!(
                "{bits}-bit frame slot access at {} outside its {}-bit slot",
                access.offset, slot.width
            ))),
        }
    }

    fn read(stack: &[u8], start: usize, bit_offset: usize, bits: usize) -> BigUint {
        let first = start + bit_offset / 8;
        let last = (start + (bit_offset + bits).div_ceil(8)).min(stack.len());
        let bytes = stack.get(first..last.max(first)).unwrap_or(&[]);
        (BigUint::from_bytes_le(bytes) >> (bit_offset % 8)) & low_mask(bits)
    }

    fn write(stack: &mut [u8], start: usize, bit_offset: usize, bits: usize, value: &BigUint) {
        let first = start + bit_offset / 8;
        let last = start + (bit_offset + bits).div_ceil(8);
        let shift = bit_offset % 8;
        let bytes = &mut stack[first..last];
        let old = BigUint::from_bytes_le(bytes);
        let mask = low_mask(bits) << shift;
        let new = (&old ^ (&old & &mask)) | ((value & low_mask(bits)) << shift);
        let mut encoded = new.to_bytes_le();
        encoded.resize(bytes.len(), 0);
        bytes.copy_from_slice(&encoded);
    }

    /// Load from the frame slot `addr` names, in `stack`.
    fn load(
        &self,
        stack: &[u8],
        addr: &RegionedAbsoluteAddr,
        access: &ResolvedAccess<'_>,
        bits: usize,
    ) -> Result<SIRValue, InterpError> {
        let (slot, start) = self.slot(addr)?;
        let bit_offset = Self::bit_offset(slot, access, bits)?;
        let payload = Self::read(stack, start, bit_offset, bits);
        Ok(if slot.four_state {
            SIRValue::new_four_state(
                payload,
                Self::read(stack, start + slot.plane_size(), bit_offset, bits),
            )
        } else {
            SIRValue::new(payload)
        })
    }

    /// Store into the frame slot `addr` names, in `stack`.
    fn store(
        &self,
        stack: &mut [u8],
        addr: &RegionedAbsoluteAddr,
        access: &ResolvedAccess<'_>,
        bits: usize,
        value: &SIRValue,
    ) -> Result<(), InterpError> {
        let (slot, start) = self.slot(addr)?;
        let (four_state, plane) = (slot.four_state, slot.plane_size());
        let bit_offset = Self::bit_offset(slot, access, bits)?;
        Self::write(stack, start, bit_offset, bits, &value.payload);
        if four_state {
            Self::write(stack, start + plane, bit_offset, bits, &value.mask);
        }
        // The bits of a plane's last byte past the slot's width are zero, as
        // generated code keeps them and reads them: whatever an earlier
        // frame left in the stack there is gone once the slot is stored.
        let padding = slot.width % 8;
        if padding != 0 {
            let planes = if four_state { 2 } else { 1 };
            for plane_start in (0..planes).map(|index| start + index * plane) {
                stack[plane_start + plane - 1] &= (1u8 << padding) - 1;
            }
        }
        Ok(())
    }
}

impl Machine<'_> {
    /// The frames, and the bytes of the stack they are in.
    fn frames(&mut self) -> (&Frames<'_>, &mut [u8]) {
        (&self.frames, self.stack.bytes(self.memory))
    }

    fn trigger_snapshot(&self, key: (AbsoluteAddr, u32)) -> Option<u64> {
        self.trigger_snapshots
            .binary_search_by_key(&key, |&(entry, _)| entry)
            .ok()
            .map(|index| self.trigger_snapshots[index].1)
    }

    fn byte_slice(&self, start: usize, len: usize) -> &[u8] {
        // Safety: the layout guarantees every mapped object, its mask region,
        // and the trigger bitset fit inside the merged memory allocation.
        unsafe { std::slice::from_raw_parts((self.memory.as_ptr() as *const u8).add(start), len) }
    }

    /// Resolve a regioned SIR address to its byte offset in the merged image.
    ///
    /// Every region with a dedicated layout table is supported; anything
    /// else fails loudly rather than aliasing into unrelated storage.
    fn object_offset(&self, addr: &RegionedAbsoluteAddr) -> Result<usize, InterpError> {
        let absolute = addr.absolute_addr();
        let mapped = if addr.region == STABLE_REGION {
            self.layout.offsets.get(&absolute).copied()
        } else if addr.region == SPARSE_WORKING_REGION {
            self.layout
                .sparse_offsets
                .get(&absolute)
                .map(|relative| self.layout.sparse_base_offset + relative)
        } else if addr.region == WORKING_REGION {
            self.layout
                .working_offsets
                .get(&absolute)
                .map(|relative| self.layout.working_base_offset + relative)
        } else {
            None
        };
        mapped.ok_or_else(|| {
            InterpError::Machine(format!(
                "no interpreter storage mapped for {} in the addressed region",
                absolute
            ))
        })
    }

    /// Resolve a SIR access to its bit offset within the addressed object.
    ///
    /// `absolute` selects the object so element-strided layouts can convert
    /// an `Element` access's logical index into its physical word stride;
    /// packed layouts keep contiguous logical addressing.
    fn access_bit_offset(
        &self,
        absolute: &AbsoluteAddr,
        offset: &SIROffset,
        dynamics: &[Option<&SIRValue>; 2],
    ) -> Result<usize, InterpError> {
        fn dynamic(dynamics: &[Option<&SIRValue>; 2], slot: usize) -> Result<usize, InterpError> {
            dynamics[slot]
                .and_then(|value| value.payload.to_usize())
                .ok_or_else(|| {
                    InterpError::Machine(
                        "dynamic access offset is missing or unrepresentable".to_string(),
                    )
                })
        }

        match offset {
            SIROffset::Static(bit_offset) => {
                // Element-strided layouts remap static offsets from logical
                // packed positions to physical strided positions.
                if self.layout.unpacked_arrays.contains_key(absolute) {
                    let (byte, intra) = self.layout.map_static_bit_offset(absolute, *bit_offset);
                    Ok(byte * 8 + intra)
                } else {
                    Ok(*bit_offset)
                }
            }
            SIROffset::Dynamic(_) => dynamic(dynamics, 0),
            SIROffset::Element {
                element_width,
                bit_offset,
                ..
            } => {
                let index = dynamic(dynamics, 0)?;
                let extra = if dynamics[1].is_some() {
                    dynamic(dynamics, 1)?
                } else {
                    0
                };
                // Element-strided storage spaces elements by the layout's
                // byte stride (matching the native backend's addressing);
                // packed storage keeps elements logically contiguous.
                let stride_bits = match self.layout.unpacked_arrays.get(absolute) {
                    Some(array) => array.element_stride * 8,
                    None => *element_width,
                };
                Ok(index * stride_bits + bit_offset + extra)
            }
            SIROffset::ElementRun { element_width, .. } => {
                // A run crosses element boundaries, so the layout keeps every
                // array it reads packed.
                if self.layout.unpacked_arrays.contains_key(absolute) {
                    return Err(InterpError::Machine(
                        "element run addresses an element-strided array".to_string(),
                    ));
                }
                dynamic(dynamics, 0)?
                    .checked_mul(*element_width)
                    .ok_or_else(|| {
                        InterpError::Machine("element run offset overflows usize".to_string())
                    })
            }
            SIROffset::PackedElements { bit_offset, .. } => {
                if self.layout.unpacked_arrays.contains_key(absolute) {
                    let (byte, intra) = self.layout.map_static_bit_offset(absolute, *bit_offset);
                    Ok(byte * 8 + intra)
                } else {
                    Ok(*bit_offset)
                }
            }
        }
    }

    /// Byte size of one addressable plane (value or mask) of the object.
    ///
    /// Element-strided objects reserve a whole plane per state bit kind;
    /// packed objects store the value plane immediately followed by the mask
    /// plane of the same total byte width.
    fn plane_byte_size(&self, absolute: &AbsoluteAddr) -> usize {
        self.layout
            .unpacked_arrays
            .get(absolute)
            .map(|array| array.plane_size)
            .unwrap_or_else(|| get_byte_size(self.width_of(absolute)))
    }

    fn width_of(&self, absolute: &AbsoluteAddr) -> usize {
        self.layout.widths.get(absolute).copied().unwrap_or(0)
    }

    fn is_4state_object(&self, absolute: &AbsoluteAddr) -> bool {
        self.four_state
            && self
                .layout
                .is_4states
                .get(absolute)
                .copied()
                .unwrap_or(false)
    }

    /// The array layout when the access spans an entire element-strided
    /// object, whose elements must transfer per stride slot instead of one
    /// contiguous span across element padding.
    fn whole_strided_array(
        &self,
        absolute: &AbsoluteAddr,
        bit_offset: usize,
        bits: usize,
    ) -> Option<SignalArrayLayout> {
        let array = self.layout.unpacked_arrays.get(absolute)?;
        (bit_offset == 0 && bits == array.element_count * array.element_width).then_some({
            SignalArrayLayout {
                element_width: array.element_width,
                element_count: array.element_count,
                element_stride: array.element_stride,
                plane_size: array.plane_size,
            }
        })
    }

    /// Read `bits` starting at `bit_offset` within the object at
    /// `byte_offset`. Bits past the object's declared width are never
    /// produced because every caller passes layout-derived widths.
    fn read_bits(&self, byte_offset: usize, bit_offset: usize, bits: usize) -> BigUint {
        if bits == 0 {
            return BigUint::zero();
        }
        let shift = bit_offset % 8;
        let byte_len = (shift + bits).div_ceil(8);
        unpack_bits(
            self.byte_slice(byte_offset + bit_offset / 8, byte_len),
            shift,
            bits,
        )
    }

    fn read_bits_u64(&self, byte_offset: usize, bit_offset: usize, bits: usize) -> u64 {
        debug_assert!(bits <= 64);
        if bits == 0 {
            return 0;
        }
        let shift = bit_offset % 8;
        let byte_len = (shift + bits).div_ceil(8);
        let start = byte_offset + bit_offset / 8;
        unpack_u64(self.byte_slice(start, byte_len), shift, bits)
    }

    /// Read-modify-write `bits` starting at `bit_offset`, preserving every
    /// other bit in the covered bytes.
    fn write_bits(&mut self, byte_offset: usize, bit_offset: usize, bits: usize, value: &BigUint) {
        if bits == 0 {
            return;
        }
        let shift = bit_offset % 8;
        let byte_len = (shift + bits).div_ceil(8);
        let start = byte_offset + bit_offset / 8;
        let domain = low_mask(byte_len * 8);
        let field_mask = low_mask(bits) << shift;
        let mut current = BigUint::from_bytes_le(self.byte_slice(start, byte_len));
        current &= &domain ^ &field_mask;
        current |= (value & low_mask(bits)) << shift;
        let bytes = current.to_bytes_le();
        // Safety: `start + byte_len` stays inside the merged allocation for
        // every layout-mapped object, as with the compiled backends.
        let destination = unsafe { (self.memory.as_mut_ptr() as *mut u8).add(start) };
        for index in 0..byte_len {
            unsafe {
                *destination.add(index) = bytes.get(index).copied().unwrap_or(0);
            }
        }
    }

    fn write_bits_u64(&mut self, byte_offset: usize, bit_offset: usize, bits: usize, value: u64) {
        debug_assert!(bits <= 64);
        if bits == 0 {
            return;
        }
        let shift = bit_offset % 8;
        let byte_len = (shift + bits).div_ceil(8);
        let start = byte_offset + bit_offset / 8;
        // Safety: the same layout-derived range is used by `write_bits`.
        let bytes = unsafe {
            std::slice::from_raw_parts_mut(
                (self.memory.as_mut_ptr() as *mut u8).add(start),
                byte_len,
            )
        };
        pack_u64(bytes, shift, bits, value);
    }

    fn mark_trigger_bit(&mut self, id: usize) {
        let offset = self.layout.triggered_bits_offset + id / 8;
        let end = self.layout.triggered_bits_offset + self.layout.triggered_bits_total_size;
        if offset >= end {
            return;
        }
        // Safety: bounds-checked against the trigger bitset region above.
        unsafe {
            *self.byte_mut(offset) |= 1 << (id % 8);
        }
    }

    // Safety: callers bound `offset` inside the merged allocation.
    fn byte_mut(&mut self, offset: usize) -> *mut u8 {
        unsafe { (self.memory.as_mut_ptr() as *mut u8).add(offset) }
    }

    /// Read one unaligned little-endian `u64` bookkeeping word.
    ///
    /// # Safety
    /// Callers must bound `offset + 8` inside the merged allocation.
    unsafe fn read_u64(&self, offset: usize) -> u64 {
        unsafe {
            let ptr = (self.memory.as_ptr() as *const u8).add(offset) as *const u64;
            ptr.read_unaligned()
        }
    }

    /// Write one unaligned little-endian `u64` bookkeeping word.
    ///
    /// # Safety
    /// Callers must bound `offset + 8` inside the merged allocation.
    unsafe fn write_u64(&mut self, offset: usize, value: u64) {
        unsafe {
            let ptr = (self.memory.as_mut_ptr() as *mut u8).add(offset) as *mut u64;
            ptr.write_unaligned(value)
        }
    }

    /// Read one byte of the merged image.
    ///
    /// # Safety
    /// Callers must bound `offset` inside the merged allocation.
    unsafe fn read_u8(&self, offset: usize) -> u8 {
        unsafe { *(self.memory.as_ptr() as *const u8).add(offset) }
    }

    /// Write one byte of the merged image.
    ///
    /// # Safety
    /// Callers must bound `offset` inside the merged allocation.
    unsafe fn write_u8(&mut self, offset: usize, value: u8) {
        unsafe { *(self.memory.as_mut_ptr() as *mut u8).add(offset) = value }
    }

    /// Little-endian 64-bit words of `value`, as used by the runtime-event
    /// record payload ABI (short values pad with zero words implicitly).
    fn value_words(value: &BigUint) -> Vec<u64> {
        value.to_u64_digits()
    }

    /// Write one runtime event record into the shared ring buffer whose
    /// address is installed in the state header, following the compiled
    /// protocol: reserve the slot with a `WRITING` marker, fill site and
    /// payload fields plainly, then publish with release semantics.
    fn emit_event_record(&mut self, site_id: u32, args: &[SIRValue]) {
        unsafe {
            let ptr = self.read_u64(STATE_HEADER_RUNTIME_EVENT_ADDR_OFFSET) as *mut _;
            Self::write_event_record(self.layout, ptr, site_id, args);
        }
    }

    /// # Safety
    /// The buffer at `event_ptr` must be live and sized according to `layout`.
    #[expect(
        clippy::disallowed_types,
        reason = "FFI/JIT: views of the runtime-event ring buffer that JIT-compiled code also writes and the host runtime-event drain reads, following the same seq protocol"
    )]
    unsafe fn write_event_record(
        layout: &MemoryLayout,
        event_ptr: *mut AtomicU64,
        site_id: u32,
        args: &[SIRValue],
    ) {
        // Safety: the state header always holds a live buffer pointer that
        // outlives simulation, and the ring arithmetic stays inside the
        // buffer allocation because `seq` is masked by the capacity.
        unsafe {
            let seq = (*event_ptr).load(Ordering::Acquire);
            let capacity = layout.runtime_event_capacity as u64;
            if capacity == 0 {
                return;
            }
            let slot_index = (seq & (capacity - 1)) as usize;
            let slot_base = event_ptr
                .cast::<u8>()
                .add(RUNTIME_EVENT_HEADER_SIZE + slot_index * layout.runtime_event_slot_size);
            let slot_seq = slot_base.add(RUNTIME_EVENT_SLOT_SEQ_OFFSET) as *const AtomicU64;
            // Publish the writing marker with an RMW like the compiled
            // writer: the exchange orders it ahead of the plain payload
            // stores below, so a concurrent drain can never observe a torn
            // mix of the old committed record and the new one.
            (*slot_seq).swap(RUNTIME_EVENT_WRITING, Ordering::AcqRel);
            slot_base
                .add(RUNTIME_EVENT_SLOT_SITE_OFFSET)
                .cast::<u64>()
                .write_unaligned(site_id as u64);
            slot_base
                .add(RUNTIME_EVENT_SLOT_ARG_COUNT_OFFSET)
                .cast::<u64>()
                .write_unaligned(args.len() as u64);

            if let Some(site_layout) = layout.runtime_event_site_layouts.get(site_id as usize) {
                for (index, arg) in args.iter().enumerate() {
                    let Some(arg_layout) = site_layout.args.get(index) else {
                        continue;
                    };
                    let value_digits = Self::value_words(&arg.payload);
                    let mask_digits = Self::value_words(&arg.mask);
                    for word in 0..arg_layout.word_count {
                        let payload = slot_base.add(
                            RUNTIME_EVENT_SLOT_PAYLOAD_OFFSET
                                + (arg_layout.value_word_offset + word) * 8,
                        );
                        payload
                            .cast::<u64>()
                            .write_unaligned(value_digits.get(word).copied().unwrap_or(0));
                        let mask_payload = slot_base.add(
                            RUNTIME_EVENT_SLOT_PAYLOAD_OFFSET
                                + (arg_layout.mask_word_offset + word) * 8,
                        );
                        mask_payload
                            .cast::<u64>()
                            .write_unaligned(mask_digits.get(word).copied().unwrap_or(0));
                    }
                }
            }

            (*slot_seq).store(seq, Ordering::Release);
            (*event_ptr).store(seq.wrapping_add(1), Ordering::Release);
        }
    }

    /// Copy-on-write preparation for a store into the sparse working region:
    /// every 64-bit chunk touched by `[bit_offset, bit_offset + bits)` is
    /// copied from the stable region before it is overwritten, mirroring the
    /// compiled `prepare_sparse_store` lowering.
    fn prepare_sparse_store(
        &mut self,
        addr: &RegionedAbsoluteAddr,
        bit_offset: usize,
        bits: usize,
    ) -> Result<(), InterpError> {
        let absolute = addr.absolute_addr();
        let Some(sparse) = self.layout.sparse_layouts.get(&absolute) else {
            return Err(InterpError::Machine(format!(
                "sparse store to {absolute} without a sparse layout"
            )));
        };
        let stable_base = self.layout.offsets[&absolute];
        let sparse_base = self.layout.sparse_base_offset + self.layout.sparse_offsets[&absolute];
        let plane_size = self.plane_byte_size(&absolute);
        let plane_count = if self.four_state && self.is_4state_object(&absolute) {
            2
        } else {
            1
        };

        if bits == 0 {
            return Ok(());
        }
        let start_chunk = bit_offset / 64;
        let end_chunk = (bit_offset + bits - 1) / 64;
        for chunk in start_chunk..=end_chunk {
            let dirty_word_index = chunk / 64;
            let dirty_mask = 1u64 << (chunk % 64);
            let dirty_word_addr = sparse.dirty_words_offset + dirty_word_index * 8;
            // Safety: layout bounds the dirty-word region.
            let was_dirty = unsafe { self.read_u64(dirty_word_addr) } & dirty_mask != 0;
            if !was_dirty {
                for plane in 0..plane_count {
                    let delta = plane * plane_size + chunk * 8;
                    // A partial final chunk must not overwrite the next plane:
                    // its first mask byte may already hold an earlier write.
                    let len = (plane_size - chunk * 8).min(8);
                    if len == 8 {
                        // Safety: this complete chunk is inside its plane.
                        let stable_chunk = unsafe { self.read_u64(stable_base + delta) };
                        unsafe { self.write_u64(sparse_base + delta, stable_chunk) };
                    } else {
                        for byte in 0..len {
                            // Safety: len bounds both accesses to their planes.
                            let value = unsafe { self.read_u8(stable_base + delta + byte) };
                            unsafe { self.write_u8(sparse_base + delta + byte, value) };
                        }
                    }
                }
            }
            // Safety: bounded by the dirty-word region above.
            unsafe {
                let current = self.read_u64(dirty_word_addr);
                self.write_u64(dirty_word_addr, current | dirty_mask);
            }
            let summary_addr = sparse.summary_words_offset + (dirty_word_index / 64) * 8;
            // Safety: bounded by the summary region.
            unsafe {
                let current = self.read_u64(summary_addr);
                self.write_u64(summary_addr, current | (1u64 << (dirty_word_index % 64)));
            }
        }
        Ok(())
    }

    /// Flush every dirty sparse chunk of `src` back to its stable home and
    /// clear the dirty bookkeeping, matching the compiled sparse commit. The
    /// per-instruction access width is deliberately ignored: the compiled
    /// commit copies whole dirty chunks so partially written next-state data
    /// is never lost.
    fn commit_sparse_object(&mut self, src: &RegionedAbsoluteAddr) -> Result<(), InterpError> {
        let absolute = src.absolute_addr();
        let Some(sparse) = self.layout.sparse_layouts.get(&absolute) else {
            return Err(InterpError::Machine(format!(
                "sparse commit of {absolute} without a sparse layout"
            )));
        };
        let dst_base = self.layout.offsets[&absolute];
        let src_base = self.layout.sparse_base_offset + self.layout.sparse_offsets[&absolute];
        let plane_size = self.plane_byte_size(&absolute);
        let plane_count = if self.four_state && self.is_4state_object(&absolute) {
            2
        } else {
            1
        };
        let last_chunk = sparse.chunk_count.saturating_sub(1);
        let last_len = plane_size.saturating_sub(last_chunk * 8);

        for summary_index in 0..sparse.summary_word_count {
            let summary_addr = sparse.summary_words_offset + summary_index * 8;
            // Safety: summary words are part of the merged allocation.
            let mut summary_bits = unsafe { self.read_u64(summary_addr) };
            unsafe { self.write_u64(summary_addr, 0) };
            while summary_bits != 0 {
                let word_index = summary_bits.trailing_zeros() as usize + summary_index * 64;
                let dirty_addr = sparse.dirty_words_offset + word_index * 8;
                // Safety: dirty words are part of the merged allocation.
                let mut dirty_bits = unsafe { self.read_u64(dirty_addr) };
                unsafe { self.write_u64(dirty_addr, 0) };
                while dirty_bits != 0 {
                    let chunk = word_index * 64 + dirty_bits.trailing_zeros() as usize;
                    let len = if chunk == last_chunk { last_len } else { 8 };
                    for plane in 0..plane_count {
                        let delta = plane * plane_size + chunk * 8;
                        for byte in 0..len {
                            // Safety: both chunks live inside the merged
                            // allocation; `delta + byte` stays in bounds.
                            let value = unsafe { self.read_u8(src_base + delta + byte) };
                            unsafe { self.write_u8(dst_base + delta + byte, value) };
                        }
                    }
                    dirty_bits &= dirty_bits - 1;
                }
                summary_bits &= summary_bits - 1;
            }
        }
        Ok(())
    }
}

impl InterpMachine<RegionedAbsoluteAddr> for Machine<'_> {
    fn push_frame(&mut self, base: usize, function: FunctionId) -> Result<(), InterpError> {
        let size = self
            .frames
            .functions
            .get(function.0 as usize)
            .map(|function| function.frame.size)
            .ok_or_else(|| InterpError::Machine(format!("call of missing {function}")))?;
        let end = base
            .checked_add(size)
            .filter(|&end| end <= celox_sir::STACK_SIZE)
            .ok_or_else(|| InterpError::Machine("stack overflow".to_string()))?;
        self.stack.enter(self.memory, end)?;
        self.frames.bases.push(base);
        Ok(())
    }

    fn pop_frame(&mut self) {
        self.frames.bases.pop();
        self.stack.leave(self.memory);
    }

    fn call_function(&mut self, function: FunctionId) -> Option<Result<(), InterpError>> {
        let native_calls = self.native_calls?;
        let &FrameStack::Image { base: stack, .. } = &self.stack else {
            return None;
        };
        let frame = stack + *self.frames.bases.last()?;
        // The image and the frame the caller entered in its call stack,
        // from the machine's view of the image.
        let state = memory_bytes(self.memory).as_mut_ptr();
        // SAFETY: `push_frame` kept the frame inside the call stack, which
        // is inside the image.
        let frame = unsafe { state.add(frame) };
        match native_calls(function.0 as usize, state, frame)? {
            0 => Some(Ok(())),
            status => Some(Err(InterpError::Fatal(status))),
        }
    }

    fn load(
        &mut self,
        addr: &RegionedAbsoluteAddr,
        access: ResolvedAccess<'_>,
        bits: usize,
    ) -> Result<SIRValue, InterpError> {
        if addr.region == FRAME_REGION {
            let (frames, stack) = self.frames();
            return frames.load(stack, addr, &access, bits);
        }
        let object = self.object_offset(addr)?;
        let absolute_addr_ref = addr.absolute_addr();
        let bit_offset =
            self.access_bit_offset(&absolute_addr_ref, access.offset, &access.dynamics)?;
        let absolute = addr.absolute_addr();
        let payload = self.read_bits(object, bit_offset, bits);
        if self.is_4state_object(&absolute) {
            let mask_offset = object + self.plane_byte_size(&absolute);
            let mask = self.read_bits(mask_offset, bit_offset, bits);
            Ok(SIRValue::new_four_state(payload, mask))
        } else {
            Ok(SIRValue::new(payload))
        }
    }

    fn load_u64(
        &mut self,
        addr: &RegionedAbsoluteAddr,
        access: ResolvedAccess<'_>,
        bits: usize,
    ) -> Result<u64, InterpError> {
        debug_assert!(bits <= 64);
        if addr.region == FRAME_REGION {
            let (frames, stack) = self.frames();
            return frames
                .load(stack, addr, &access, bits)?
                .payload
                .to_u64()
                .ok_or_else(|| {
                    InterpError::Machine("narrow frame load did not fit in u64".to_string())
                });
        }
        let object = self.object_offset(addr)?;
        let absolute = addr.absolute_addr();
        debug_assert!(!self.is_4state_object(&absolute));
        let bit_offset = self.access_bit_offset(&absolute, access.offset, &access.dynamics)?;
        Ok(self.read_bits_u64(object, bit_offset, bits))
    }

    fn prepare_store(
        &mut self,
        addr: &RegionedAbsoluteAddr,
        access: ResolvedAccess<'_>,
        bits: usize,
    ) -> Result<(), InterpError> {
        if addr.region == SPARSE_WORKING_REGION {
            let absolute = addr.absolute_addr();
            let bit_offset = self.access_bit_offset(&absolute, access.offset, &access.dynamics)?;
            // A whole-object transfer on an element-strided array writes
            // every physical byte of its plane; mark dirty chunks across
            // that physical extent even when padding expands it past the
            // logical width.
            let marked_bits = match self.whole_strided_array(&absolute, bit_offset, bits) {
                Some(array) => array.plane_size * 8,
                None => bits,
            };
            self.prepare_sparse_store(addr, bit_offset, marked_bits)?;
        }
        Ok(())
    }

    fn store(
        &mut self,
        addr: &RegionedAbsoluteAddr,
        access: ResolvedAccess<'_>,
        bits: usize,
        value: &SIRValue,
    ) -> Result<(), InterpError> {
        if addr.region == FRAME_REGION {
            let (frames, stack) = self.frames();
            return frames.store(stack, addr, &access, bits, value);
        }
        if bits != 0
            && let Some(offsets) = self.layout.trace_notification_offsets(addr)
        {
            for offset in offsets {
                // SAFETY: notification offsets belong to the complete state image.
                unsafe {
                    *self.byte_mut(offset) = 1;
                }
            }
        }
        let object = self.object_offset(addr)?;
        let absolute_addr_ref = addr.absolute_addr();
        let bit_offset =
            self.access_bit_offset(&absolute_addr_ref, access.offset, &access.dynamics)?;
        let absolute = addr.absolute_addr();
        if let Some(array) = self.whole_strided_array(&absolute, bit_offset, bits) {
            let base = self.memory.as_mut_ptr() as *mut u8;
            unsafe {
                scatter_strided(base, object, &array, &value.payload);
                if self.is_4state_object(&absolute) {
                    scatter_strided(base, object + array.plane_size, &array, &value.mask);
                }
            }
            return Ok(());
        }
        self.write_bits(object, bit_offset, bits, &value.payload);
        if self.is_4state_object(&absolute) {
            let mask_offset = object + self.plane_byte_size(&absolute);
            self.write_bits(mask_offset, bit_offset, bits, &value.mask);
        }
        Ok(())
    }

    fn store_u64(
        &mut self,
        addr: &RegionedAbsoluteAddr,
        access: ResolvedAccess<'_>,
        bits: usize,
        value: u64,
    ) -> Result<(), InterpError> {
        if addr.region == FRAME_REGION {
            let (frames, stack) = self.frames();
            return frames.store(
                stack,
                addr,
                &access,
                bits,
                &SIRValue::new(BigUint::from(value)),
            );
        }
        if bits != 0
            && let Some(offsets) = self.layout.trace_notification_offsets(addr)
        {
            for offset in offsets {
                // SAFETY: notification offsets belong to the complete state image.
                unsafe {
                    *self.byte_mut(offset) = 1;
                }
            }
        }
        debug_assert!(bits <= 64);
        let object = self.object_offset(addr)?;
        let absolute = addr.absolute_addr();
        debug_assert!(!self.is_4state_object(&absolute));
        let bit_offset = self.access_bit_offset(&absolute, access.offset, &access.dynamics)?;
        if let Some(array) = self.whole_strided_array(&absolute, bit_offset, bits) {
            let value = BigUint::from(value);
            unsafe {
                scatter_strided(self.memory.as_mut_ptr().cast(), object, &array, &value);
            }
        } else {
            self.write_bits_u64(object, bit_offset, bits, value);
        }
        Ok(())
    }

    fn notify_trigger_only_store(
        &mut self,
        addr: &RegionedAbsoluteAddr,
        triggers: &[TriggerIdWithKind],
    ) -> Result<(), InterpError> {
        // Zero-width aliased stores detect a change on the aliased signal's
        // first byte, mirroring the compiled dedicated path.
        if !self.emit_triggers || triggers.is_empty() {
            return Ok(());
        }
        let absolute = addr.absolute_addr();
        let Some(snapshot) = self.trigger_snapshot((absolute, addr.region)) else {
            return Ok(());
        };
        let base = self.object_offset(addr)?;
        // Safety: layout-mapped objects fit inside the merged image.
        let current = unsafe { self.read_u64(base) } as u8;
        if current != snapshot as u8 {
            for trigger in triggers {
                self.mark_trigger_bit(trigger.id);
            }
        }
        Ok(())
    }

    fn commit(
        &mut self,
        src: &RegionedAbsoluteAddr,
        dst: &RegionedAbsoluteAddr,
        access: ResolvedAccess<'_>,
        bits: usize,
    ) -> Result<(), InterpError> {
        if bits != 0
            && let Some(offsets) = self.layout.trace_notification_offsets(dst)
        {
            for offset in offsets {
                // SAFETY: notification offsets belong to the complete state image.
                unsafe {
                    *self.byte_mut(offset) = 1;
                }
            }
        }
        if src.region == SPARSE_WORKING_REGION {
            return self.commit_sparse_object(src);
        }
        let src_absolute = src.absolute_addr();
        let bit_offset = self.access_bit_offset(&src_absolute, access.offset, &access.dynamics)?;
        let src_object = self.object_offset(src)?;
        let dst_object = self.object_offset(dst)?;

        if let Some(array) = self.whole_strided_array(&src_absolute, bit_offset, bits) {
            let base = self.memory.as_mut_ptr() as *mut u8;
            // Whole-object commits copy between distinct objects.
            unsafe {
                array.copy(
                    strided_plane(base, src_object, &array),
                    strided_plane(base, dst_object, &array),
                );
            }
            let dst_absolute = dst.absolute_addr();
            if self.is_4state_object(&dst_absolute) {
                let (src_mask, dst_mask) =
                    (src_object + array.plane_size, dst_object + array.plane_size);
                let src_4state = self
                    .layout
                    .is_4states
                    .get(&src_absolute)
                    .copied()
                    .unwrap_or(false);
                unsafe {
                    let dst_plane = strided_plane(base, dst_mask, &array);
                    if src_4state {
                        array.copy(strided_plane(base, src_mask, &array), dst_plane);
                    } else {
                        array.scatter(dst_plane, &BigUint::zero());
                    }
                }
            }
            return Ok(());
        }

        let payload = self.read_bits(src_object, bit_offset, bits);
        self.write_bits(dst_object, bit_offset, bits, &payload);

        let dst_absolute = dst.absolute_addr();
        if self.is_4state_object(&dst_absolute) {
            let src_absolute = src.absolute_addr();
            let mask = if self
                .layout
                .is_4states
                .get(&src_absolute)
                .copied()
                .unwrap_or(false)
            {
                self.read_bits(
                    src_object + self.plane_byte_size(&src_absolute),
                    bit_offset,
                    bits,
                )
            } else {
                BigUint::zero()
            };
            let dst_mask_offset = dst_object + self.plane_byte_size(&dst_absolute);
            self.write_bits(dst_mask_offset, bit_offset, bits, &mask);
        }
        Ok(())
    }

    fn notify_triggers(
        &mut self,
        addr: &RegionedAbsoluteAddr,
        access: ResolvedAccess<'_>,
        bits: usize,
        triggers: &[TriggerIdWithKind],
    ) -> Result<(), InterpError> {
        if !self.emit_triggers || triggers.is_empty() {
            return Ok(());
        }
        // Per-kind edge detection identical to the compiled lowering: the
        // stored range's old value comes from the group-entry snapshot and
        // its new value from live memory, both confined to the first word.
        let absolute = addr.absolute_addr();
        let Some(snapshot) = self.trigger_snapshot((absolute, addr.region)) else {
            return Ok(());
        };
        let base = self.object_offset(addr)?;
        let bit_offset = self.access_bit_offset(&absolute, access.offset, &access.dynamics)?;
        let range_mask = if bits >= 64 {
            u64::MAX
        } else {
            (1u64 << bits) - 1
        };
        let old = if bit_offset >= 64 {
            0
        } else {
            (snapshot >> bit_offset) & range_mask
        };
        let new = self
            .read_bits(base, bit_offset, bits.min(64))
            .to_u64()
            .unwrap_or(0);
        for trigger in triggers {
            let marked = match trigger.kind {
                celox_sir::DomainKind::ClockPosedge => old == 0 && new == 1,
                celox_sir::DomainKind::ClockNegedge => old == 1 && new == 0,
                celox_sir::DomainKind::ResetAsyncHigh => new == 1,
                celox_sir::DomainKind::ResetAsyncLow => new == 0,
                celox_sir::DomainKind::Other => old != new,
            };
            if marked {
                self.mark_trigger_bit(trigger.id);
            }
        }
        Ok(())
    }

    fn capture_store_range(
        &mut self,
        addr: &RegionedAbsoluteAddr,
        access: ResolvedAccess<'_>,
        bits: usize,
    ) -> Result<StoreSnapshot, InterpError> {
        let object = self.object_offset(addr)?;
        let absolute_addr_ref = addr.absolute_addr();
        let bit_offset =
            self.access_bit_offset(&absolute_addr_ref, access.offset, &access.dynamics)?;
        let absolute = addr.absolute_addr();
        let value_words = Self::value_words(&self.read_bits(object, bit_offset, bits));
        let mask_words = if self.is_4state_object(&absolute) {
            let mask_offset = object + self.plane_byte_size(&absolute);
            Self::value_words(&self.read_bits(mask_offset, bit_offset, bits))
        } else {
            Vec::new()
        };
        Ok(StoreSnapshot {
            value_words,
            mask_words,
        })
    }

    fn enable_comb_captures(
        &mut self,
        addr: &RegionedAbsoluteAddr,
        access: ResolvedAccess<'_>,
        bits: usize,
        before: &StoreSnapshot,
        sites: &[u32],
    ) -> Result<(), InterpError> {
        if sites.is_empty() {
            return Ok(());
        }
        let object = self.object_offset(addr)?;
        let absolute_addr_ref = addr.absolute_addr();
        let bit_offset =
            self.access_bit_offset(&absolute_addr_ref, access.offset, &access.dynamics)?;
        let absolute = addr.absolute_addr();
        let changed = Self::value_words(&self.read_bits(object, bit_offset, bits))
            != before.value_words
            || (self.is_4state_object(&absolute)
                && Self::value_words(&self.read_bits(
                    object + self.plane_byte_size(&absolute),
                    bit_offset,
                    bits,
                )) != before.mask_words);
        if changed {
            for &site in sites {
                let index = site as usize;
                if index < self.comb_capture_enabled.len() {
                    self.comb_capture_enabled[index] = 1;
                }
            }
        }
        Ok(())
    }

    fn emit_runtime_event(&mut self, site_id: u32, args: &[SIRValue]) -> Result<(), InterpError> {
        self.emit_event_record(site_id, args);
        Ok(())
    }

    fn call_extern(&mut self, func: u32, args: &[u64]) -> Result<u64, InterpError> {
        if celox_sir::extern_abi::is_heap_helper(func) {
            let &[code, a, b, c] = args else {
                unreachable!("the SIR verifier checks heap call arguments")
            };
            return Ok(self.heap.call(code, a, b, c));
        }
        // The settle instrumentation's wide FF commits address the state
        // image directly; compiled tiers lower them to plain loads and
        // stores, so the interpreter performs the same accesses here
        // instead of calling an extern function.
        if let Some(op) = celox_sir::native_memory::NativeMemoryOp::decode(func) {
            use celox_sir::native_memory::NativeMemoryOp as Op;
            let in_bounds = |offset: u64, bytes: usize| {
                offset
                    .checked_add(bytes as u64)
                    .is_some_and(|end| end <= (self.memory.len() as u64) * 8)
            };
            return match op {
                Op::ReadState if args.len() == 1 && in_bounds(args[0], 8) => {
                    // Safety: the bounds check above keeps the access
                    // inside the merged allocation.
                    Ok(unsafe { self.read_u64(args[0] as usize) })
                }
                op if let Some(bytes) = op.state_store_bytes()
                    && args.len() == 2
                    && in_bounds(args[0], bytes) =>
                {
                    // Safety: the checked range is inside the state image.
                    let target = unsafe {
                        std::slice::from_raw_parts_mut(self.byte_mut(args[0] as usize), bytes)
                    };
                    target.copy_from_slice(&args[1].to_le_bytes()[..bytes]);
                    Ok(0)
                }
                _ => Err(InterpError::UnsupportedOperation(format!(
                    "native memory operation {op:?} with {} arguments",
                    args.len()
                ))),
            };
        }
        // A compiled image calls the scheduler's outlined bodies through
        // its extern table; the interpreter runs the body itself, which
        // is what inlining it into the caller would do.
        #[cfg(feature = "host-runtime")]
        if let Some(index) = celox_sir::extern_abi::native_kernel_index(func)
            && let Some(index) = index.checked_sub(crate::scheduler::CALLEE_PLACEHOLDER)
        {
            let callee = self
                .scheduler_callees
                .get(index as usize)
                .ok_or_else(|| InterpError::Machine(format!("unbound scheduler callee {index}")))?;
            let mut registers = Registers::new(&callee.register_map, self.four_state);
            let mut child = Machine {
                memory: &mut *self.memory,
                layout: self.layout,
                extern_functions: self.extern_functions,
                four_state: self.four_state,
                comb_capture_enabled: &mut *self.comb_capture_enabled,
                heap: &mut *self.heap,
                trigger_snapshots: self.trigger_snapshots,
                emit_triggers: self.emit_triggers,
                frames: Frames {
                    functions: self.frames.functions,
                    slots: self.frames.slots,
                    bases: Vec::new(),
                },
                stack: self.stack.reborrow(),
                scheduler_callees: self.scheduler_callees,
                native_calls: self.native_calls,
            };
            execute_prepared_unit(
                callee,
                &mut child,
                &[],
                self.four_state,
                &mut registers,
                self.frames.functions,
            )?;
            return Ok(0);
        }
        // SAFETY: the frontend gives each call the argument count of the
        // DPI-C import it links to.
        Ok(unsafe { self.extern_functions.call(func, args) })
    }

    fn emit_comb_capture_event(
        &mut self,
        site_id: u32,
        args: &[SIRValue],
        fatal_error_code: Option<i64>,
        consume_enabled: bool,
    ) -> Result<(), InterpError> {
        let index = site_id as usize;
        if index >= self.comb_capture_enabled.len() || self.comb_capture_enabled[index] == 0 {
            return Ok(());
        }
        self.emit_event_record(site_id, args);
        if consume_enabled {
            self.comb_capture_enabled[index] = 0;
        }
        match fatal_error_code {
            Some(code) => Err(InterpError::Fatal(code)),
            None => Ok(()),
        }
    }

    fn enable_comb_capture_if_changed(
        &mut self,
        old: &SIRValue,
        new: &SIRValue,
        sites: &[u32],
    ) -> Result<(), InterpError> {
        if sites.is_empty() {
            return Ok(());
        }
        let mut changed = Self::value_words(&old.payload) != Self::value_words(&new.payload);
        if self.four_state {
            changed |= Self::value_words(&old.mask) != Self::value_words(&new.mask);
        }
        if changed {
            for &site in sites {
                let index = site as usize;
                if index < self.comb_capture_enabled.len() {
                    self.comb_capture_enabled[index] = 1;
                }
            }
        }
        Ok(())
    }
}

/// Collect the addresses of objects whose stores carry triggers. Their
/// first 64-bit word is snapshotted at group entry so trigger marking can
/// detect actual changes, mirroring the compiled backends.
/// The trigger-bearing addresses that `units` store, the functions they call
/// included (through the calls' effects).
fn collect_trigger_addrs(
    units: &[ExecutionUnit<RegionedAbsoluteAddr>],
) -> Vec<(AbsoluteAddr, u32)> {
    let mut addrs = crate::HashSet::<(AbsoluteAddr, u32)>::default();
    for unit in units {
        for block in unit.blocks.values() {
            for inst in &block.instructions {
                match inst {
                    celox_sir::SIRInstruction::Call { effects, .. } => {
                        addrs.extend(
                            effects
                                .triggers
                                .iter()
                                .map(|addr| (addr.absolute_addr(), addr.region)),
                        );
                    }
                    celox_sir::SIRInstruction::Store(addr, _, _, _, triggers, _)
                        if !triggers.is_empty() =>
                    {
                        addrs.insert((addr.absolute_addr(), addr.region));
                    }
                    celox_sir::SIRInstruction::Commit(_, dst, _, _, triggers)
                        if !triggers.is_empty() =>
                    {
                        addrs.insert((dst.absolute_addr(), dst.region));
                    }
                    _ => {}
                }
            }
        }
    }
    let mut addrs: Vec<_> = addrs.into_iter().collect();
    addrs.sort_unstable();
    addrs
}

/// The trigger-bearing addresses of a schedule group: the union of two
/// sorted lists, so a clock's group shares the combinational list instead of
/// holding a copy of it.
#[derive(Clone, Copy, Default)]
struct TriggerAddrs<'a> {
    first: &'a [(AbsoluteAddr, u32)],
    second: &'a [(AbsoluteAddr, u32)],
}

impl<'a> TriggerAddrs<'a> {
    fn len(&self) -> usize {
        self.first.len() + self.second.len()
    }

    /// The addresses of both lists in order, each once.
    fn iter(self) -> impl Iterator<Item = (AbsoluteAddr, u32)> + 'a {
        let (mut first, mut second) = (
            self.first.iter().copied().peekable(),
            self.second.iter().copied().peekable(),
        );
        std::iter::from_fn(move || match (first.peek(), second.peek()) {
            (Some(a), Some(b)) if a < b => first.next(),
            (Some(a), Some(b)) if b < a => second.next(),
            (Some(_), Some(_)) => {
                second.next();
                first.next()
            }
            (Some(_), None) => first.next(),
            (None, _) => second.next(),
        })
    }
}

/// The FF units of one clock in one schedule group, and the trigger-bearing
/// addresses they store. A group snapshots only those: a snapshot is read by
/// a trigger store the group runs, and a store without one marks nothing.
struct UnitGroup {
    units: Vec<PreparedUnit>,
    trigger_addrs: Vec<(AbsoluteAddr, u32)>,
}

impl UnitGroup {
    fn new(units: &[ExecutionUnit<RegionedAbsoluteAddr>], four_state: bool) -> Self {
        Self {
            units: prepare_units(units, four_state),
            trigger_addrs: collect_trigger_addrs(units),
        }
    }
}

/// One scheduled SIR unit with register metadata prepared once at backend
/// construction. Keeping register storage with the unit removes per-tick
/// HashMap walks and slot clearing from the interpreter dispatch path.
struct PreparedUnit {
    unit: Arc<ExecutionUnit<RegionedAbsoluteAddr>>,
    registers: Registers,
}

impl PreparedUnit {
    fn new(unit: ExecutionUnit<RegionedAbsoluteAddr>, four_state: bool) -> Self {
        let registers = Registers::new(&unit.register_map, four_state);
        let unit = Arc::new(unit);
        Self { unit, registers }
    }
}

fn prepare_units(
    units: &[ExecutionUnit<RegionedAbsoluteAddr>],
    four_state: bool,
) -> Vec<PreparedUnit> {
    units
        .iter()
        .cloned()
        .map(|unit| PreparedUnit::new(unit, four_state))
        .collect()
}

/// Execute every unit in `units` against the split backend storage.
#[allow(clippy::too_many_arguments)]
fn run_units<'u>(
    memory: &mut [u64],
    layout: &MemoryLayout,
    extern_functions: &ExternFunctionTable,
    four_state: bool,
    comb_capture_enabled: &mut [u8],
    heap: &mut celox_heap::Heap,
    units: impl IntoIterator<Item = &'u mut PreparedUnit>,
    trigger_addrs: TriggerAddrs<'_>,
    trigger_snapshots: &mut Vec<((AbsoluteAddr, u32), u64)>,
    emit_triggers: bool,
    calls: &mut Calls,
    scheduler_callees: &[ExecutionUnit<RegionedAbsoluteAddr>],
) -> Result<(), SimulatorErrorCode> {
    let Calls {
        functions,
        slots,
        stack,
    } = calls;
    let functions: &[FunctionUnit<RegionedAbsoluteAddr>] = functions;
    // Snapshot the first word of every trigger-bearing object at group
    // entry; trigger detection compares the stored range against it. The
    // trigger-bearing addresses are precomputed per group so a tick only
    // pays for the snapshot reads themselves.
    trigger_snapshots.clear();
    if emit_triggers {
        trigger_snapshots.reserve(trigger_addrs.len());
        for (absolute, region) in trigger_addrs.iter() {
            let addr = RegionedAbsoluteAddrBase::from_absolute_addr(region, absolute);
            let machine = Machine {
                memory: &mut *memory,
                layout,
                extern_functions,
                four_state,
                comb_capture_enabled: &mut *comb_capture_enabled,
                heap: &mut *heap,
                trigger_snapshots,
                emit_triggers,
                frames: Frames {
                    functions,
                    slots,
                    bases: Vec::new(),
                },
                stack: FrameStack::Owned(&mut *stack),
                scheduler_callees,
                native_calls: None,
            };
            if let Ok(base) = machine.object_offset(&addr) {
                // Snapshot the raw first word; trigger detection extracts the
                // stored range from it, so packed neighbors never leak in.
                // Safety: layout-mapped objects fit inside the merged image.
                trigger_snapshots.push(((absolute, region), unsafe { read_word(memory, base) }));
            }
        }
    }

    for prepared in units {
        let mut machine = Machine {
            // Reborrow through the mutable references so a fresh Machine can
            // be constructed for every execution unit in the loop.
            memory: &mut *memory,
            layout,
            extern_functions,
            four_state,
            comb_capture_enabled: &mut *comb_capture_enabled,
            heap: &mut *heap,
            trigger_snapshots,
            emit_triggers,
            frames: Frames {
                functions,
                slots,
                bases: Vec::new(),
            },
            stack: FrameStack::Owned(&mut *stack),
            scheduler_callees,
            native_calls: None,
        };
        // Entry blocks of top-level execution units take no parameters: the
        // compiled ABI passes only the memory pointer, so all inputs arrive
        // through loads.
        execute_prepared_unit(
            &prepared.unit,
            &mut machine,
            &[],
            four_state,
            &mut prepared.registers,
            functions,
        )
        .map_err(error_code)?;
    }
    Ok(())
}

/// Read one little-endian word from the merged image.
///
/// # Safety
/// Callers must bound `offset + 8` inside the allocation.
unsafe fn read_word(memory: &[u64], offset: usize) -> u64 {
    unsafe {
        (memory.as_ptr() as *const u8)
            .add(offset)
            .cast::<u64>()
            .read_unaligned()
    }
}

/// A [`SimBackend`] that interprets the laid-out SIR instead of executing
/// generated machine code.
///
/// Construction performs no code generation: the simulator is ready as soon
/// as the state layout is finalized, which is the property the tiered
/// startup path relies on.
pub struct InterpBackend {
    #[cfg(feature = "host-runtime")]
    direct: Option<Box<direct::Program>>,
    eval_comb_units: Vec<PreparedUnit>,
    updates: HashMap<AbsoluteAddr, celox_sir::EventEntries<UnitGroup>>,
    /// One unit per process kernel.
    process_units: Vec<PreparedUnit>,
    /// The scheduler's outlined bodies, run by the interpreter itself
    /// when a unit calls one.
    scheduler_callees: Vec<ExecutionUnit<RegionedAbsoluteAddr>>,
    layout: Arc<MemoryLayout>,
    four_state: bool,
    memory: MemoryImage,
    runtime_event_buffer: Arc<RuntimeEventBuffer>,
    comb_capture_enabled: Vec<u8>,
    /// Boxed so the address in the state header survives moves.
    heap: Box<celox_heap::Heap>,
    handles: HashMap<AbsoluteAddr, celox_sir::EventEntries<InterpEventRef>>,
    id_to_addr: Vec<AbsoluteAddr>,
    id_to_event: Vec<InterpEventRef>,
    four_state_inits: Vec<(usize, usize)>,
    /// Trigger-bearing addresses of the combinational units, precomputed so
    /// a group invocation only performs snapshot reads.
    comb_trigger_addrs: Vec<(AbsoluteAddr, u32)>,
    /// Reused group-entry trigger snapshots; sorted by address and region.
    trigger_snapshots: Vec<((AbsoluteAddr, u32), u64)>,
    /// The extern functions the units call.
    extern_functions: ExternFunctionTable,
    /// Whether trigger detection marks bits; matches the compiled
    /// `emit_triggers` codegen flag.
    emit_triggers: bool,
    /// The function units the units call.
    calls: Calls,
    // Direct calls complete synchronously. The vector is empty between
    // entries, including when execution is suspended for a checkpoint.
    #[cfg(feature = "host-runtime")]
    direct_values: Vec<Option<direct::CallValue>>,
    #[cfg(hotspot_jit)]
    hotspots: Option<HotspotRuntime>,
    #[cfg(hotspot_jit)]
    direct_units: Option<Box<direct::Compilation>>,
}

impl InterpBackend {
    /// The compiler needs the immutable source layout while the direct
    /// executor continues to modify its own state image.
    #[cfg(hotspot_jit)]
    pub(super) fn shared_layout(&self) -> Arc<MemoryLayout> {
        Arc::clone(&self.layout)
    }

    fn packed_plane(&self, offset: usize, width: usize) -> BigUint {
        let words = self.memory.as_slice();
        // SAFETY: the image consists of initialized u64 words without
        // padding. The byte view shares their borrow and length in bytes.
        let image = unsafe {
            std::slice::from_raw_parts(words.as_ptr().cast::<u8>(), std::mem::size_of_val(words))
        };
        unpack_bits(&image[offset..][..get_byte_size(width)], 0, width)
    }

    #[cfg(feature = "host-runtime")]
    pub fn new(
        laid_out: &LaidOutProgram,
        options: &SimulatorOptions,
    ) -> Result<Self, SimulatorError> {
        Self::build_with_functions(
            laid_out,
            Functions::Owned(laid_out.sir.functions.clone()),
            options.four_state,
            options.emit_triggers,
            &options.dpi,
        )
    }

    /// Build an interpreter backend with only the modes a host without a
    /// full `SimulatorOptions` can name (for example a WebAssembly host
    /// driving a timed testbench). All other options take their defaults.
    pub fn new_with_modes(
        laid_out: &LaidOutProgram,
        four_state: bool,
        emit_triggers: bool,
    ) -> Result<Self, SimulatorError> {
        Self::build_with_functions(
            laid_out,
            Functions::Owned(laid_out.sir.functions.clone()),
            four_state,
            emit_triggers,
            &crate::dpi::DpiSymbols::default(),
        )
    }

    /// The function units the backend runs.
    #[cfg(test)]
    pub(crate) fn function_units_for_test(&self) -> &[FunctionUnit<RegionedAbsoluteAddr>] {
        &self.calls.functions
    }

    /// [`Self::new`] for a program the caller shares: the backend runs its
    /// function units instead of a copy of them.
    #[cfg(feature = "host-runtime")]
    pub(crate) fn new_shared(
        laid_out: &Arc<LaidOutProgram>,
        options: &SimulatorOptions,
    ) -> Result<Self, SimulatorError> {
        Self::build_with_functions(
            laid_out,
            Functions::Shared(Arc::clone(laid_out)),
            options.four_state,
            options.emit_triggers,
            &options.dpi,
        )
    }

    fn build_with_functions(
        laid_out: &LaidOutProgram,
        functions: Functions,
        four_state: bool,
        emit_triggers: bool,
        dpi: &crate::dpi::DpiSymbols,
    ) -> Result<Self, SimulatorError> {
        let layout = laid_out.layout().clone();

        let (ids, id_to_addr) = super::event_ids(laid_out);
        let mut handles = HashMap::default();
        for (&addr, update) in &laid_out.sir.updates.events {
            let id = ids[&laid_out.design.events.canonical(addr)];
            handles.insert(addr, update.map_entries(|_| InterpEventRef { addr, id }));
        }
        for (alias, canonical) in &laid_out.design.events.aliases {
            if let Some(event) = handles.get(canonical).cloned() {
                let alias = handles.entry(*alias).or_default();
                for at in [
                    UpdateEntry::Transition,
                    UpdateEntry::Sample,
                    UpdateEntry::Publish,
                ] {
                    if let Some(handle) = event.entry(at) {
                        alias.set(at, *handle);
                    }
                }
            }
        }
        // Deferred testbench ticks require the scheduler's combined comb/FF
        // program; executing independently scheduled comb and FF units can
        // observe a different pre-edge snapshot around reset and NBA regions,
        // exactly as with the compiled backends.
        debug_assert!(
            laid_out.sir.calls_summarized(),
            "the program's call effects are stale"
        );
        let comb_trigger_addrs = collect_trigger_addrs(&laid_out.sir.updates.observe);
        let updates = laid_out
            .sir
            .updates
            .events
            .iter()
            .map(|(&event, entries)| {
                let mut groups = entries.map_entries(|units| UnitGroup::new(units, four_state));
                if let Some(mut standalone) = groups.take(UpdateEntry::FromInputs) {
                    standalone.trigger_addrs.retain(|addr| {
                        comb_trigger_addrs.binary_search(addr).is_ok()
                            || [
                                UpdateEntry::Transition,
                                UpdateEntry::Sample,
                                UpdateEntry::Publish,
                            ]
                            .into_iter()
                            .filter_map(|at| groups.entry(at))
                            .any(|group| group.trigger_addrs.binary_search(addr).is_ok())
                    });
                    groups.set(UpdateEntry::FromInputs, standalone);
                }
                (event, groups)
            })
            .collect();
        let eval_comb_units = prepare_units(&laid_out.sir.updates.observe, four_state);
        let process_units = prepare_units(&laid_out.sir.processes, four_state);

        let mut backend = Self::allocate_with_modes(
            layout,
            laid_out.runtime(),
            four_state,
            emit_triggers,
            dpi,
            functions,
            handles,
            id_to_addr,
            0,
        )?;
        backend.eval_comb_units = eval_comb_units;
        backend.updates = updates;
        backend.process_units = process_units;
        #[cfg(feature = "host-runtime")]
        {
            backend.scheduler_callees = laid_out.scheduler_callees.clone();
        }
        backend.comb_trigger_addrs = comb_trigger_addrs;
        Ok(backend)
    }

    /// Zero unused high padding bits in four-state value and mask planes after
    /// direct memory writes (such as loading initial state bytes).
    pub fn canonicalize_four_state_padding(&mut self) {
        if self.layout.four_state {
            crate::backend::canonicalize_four_state_padding(
                memory_bytes(self.memory.as_mut_slice()),
                &self.layout,
            );
        }
    }

    #[cfg(feature = "host-runtime")]
    fn allocate(
        layout: MemoryLayout,
        runtime: &crate::ir::RuntimeProgram,
        options: &SimulatorOptions,
        functions: Functions,
        handles: HashMap<AbsoluteAddr, celox_sir::EventEntries<InterpEventRef>>,
        id_to_addr: Vec<AbsoluteAddr>,
        spare_words: usize,
    ) -> Result<Self, SimulatorError> {
        Self::allocate_with_modes(
            layout,
            runtime,
            options.four_state,
            options.emit_triggers,
            &options.dpi,
            functions,
            handles,
            id_to_addr,
            spare_words,
        )
    }

    #[expect(clippy::too_many_arguments)]
    fn allocate_with_modes(
        layout: MemoryLayout,
        runtime: &crate::ir::RuntimeProgram,
        four_state: bool,
        emit_triggers: bool,
        dpi: &crate::dpi::DpiSymbols,
        functions: Functions,
        handles: HashMap<AbsoluteAddr, celox_sir::EventEntries<InterpEventRef>>,
        id_to_addr: Vec<AbsoluteAddr>,
        spare_words: usize,
    ) -> Result<Self, SimulatorError> {
        let id_to_event = id_to_addr
            .iter()
            .enumerate()
            .map(|(id, &addr)| {
                handles
                    .get(&addr)
                    .and_then(|event| {
                        [
                            UpdateEntry::Transition,
                            UpdateEntry::Sample,
                            UpdateEntry::Publish,
                        ]
                        .into_iter()
                        .find_map(|at| event.entry(at))
                    })
                    .copied()
                    .unwrap_or(InterpEventRef { addr, id })
            })
            .collect();
        // Pre-compute 4-state initialization regions (value and mask both
        // start as all-X), mirroring SharedJitCode.
        let mut four_state_inits = Vec::new();
        if four_state {
            // Element-strided objects reserve a whole plane per state bit
            // kind; both planes must be filled to their full plane size.
            let plane_size = |addr: &AbsoluteAddr| -> usize {
                match layout.unpacked_arrays.get(addr) {
                    Some(array) => array.plane_size,
                    None => get_byte_size(layout.widths[addr]),
                }
            };
            for (addr, &offset) in &layout.offsets {
                if runtime
                    .design
                    .state_objects
                    .get(addr)
                    .is_some_and(|metadata| metadata.is_4state)
                {
                    four_state_inits.push((offset, plane_size(addr)));
                }
            }
            for (addr, &relative) in &layout.working_offsets {
                if runtime
                    .design
                    .state_objects
                    .get(addr)
                    .is_some_and(|metadata| metadata.is_4state)
                {
                    four_state_inits
                        .push((layout.working_base_offset + relative, plane_size(addr)));
                }
            }
        }

        let num_u64 = layout.merged_total_size.div_ceil(8);
        let mut memory = MemoryImage::zeroed_with_spare(num_u64, spare_words);
        let runtime_event_buffer =
            Arc::new(RuntimeEventBuffer::new(layout.runtime_event_buffer_size));
        let comb_capture_enabled = vec![0u8; layout.runtime_event_site_layouts.len().max(1)];

        for &(offset, allocated_size) in &four_state_inits {
            unsafe {
                let base_ptr = (memory.as_mut_ptr() as *mut u8).add(offset);
                std::ptr::write_bytes(base_ptr, 0xFF, allocated_size);
                let mask_ptr = base_ptr.add(allocated_size);
                std::ptr::write_bytes(mask_ptr, 0xFF, allocated_size);
            }
        }
        if four_state {
            crate::backend::canonicalize_four_state_padding(
                memory_bytes(memory.as_mut_slice()),
                &layout,
            );
        }

        let mut backend = Self {
            #[cfg(feature = "host-runtime")]
            direct: None,
            eval_comb_units: Vec::new(),
            updates: HashMap::default(),
            process_units: Vec::new(),
            scheduler_callees: Vec::new(),
            layout: Arc::new(layout),
            four_state,
            memory,
            runtime_event_buffer,
            comb_capture_enabled,
            heap: Default::default(),
            handles,
            id_to_addr,
            id_to_event,
            four_state_inits,
            comb_trigger_addrs: Vec::new(),
            trigger_snapshots: Vec::new(),
            emit_triggers,
            calls: Calls::new(functions),
            #[cfg(feature = "host-runtime")]
            direct_values: Vec::new(),
            #[cfg(hotspot_jit)]
            hotspots: None,
            #[cfg(hotspot_jit)]
            direct_units: None,
            extern_functions: dpi.resolve(&runtime.runtime_schema.extern_functions)?,
        };
        backend.install_event_buffers();
        Ok(backend)
    }

    #[cfg(hotspot_jit)]
    pub(crate) fn direct_hotspot_words(&self) -> usize {
        self.memory.len_words()
            + if self.layout.embedded_scratch().is_some() {
                0
            } else {
                super::hotspot::SCRATCH_BYTES / 8
            }
    }

    #[cfg(all(
        test,
        feature = "host-runtime",
        target_arch = "x86_64",
        not(feature = "arm64-codegen")
    ))]
    pub(crate) fn enable_scheduler_for_test(
        &mut self,
        program: &LaidOutProgram,
        options: &SimulatorOptions,
    ) -> Result<(), SimulatorError> {
        let words = self.memory.len_words() + super::hotspot::SCRATCH_BYTES / 8;
        self.memory.reserve_total(words);
        self.memory.resize_zeroed_within_capacity(words);
        let mut runtime = HotspotRuntime::with_setup(&self.layout, options, |_, _, _| {})
            .map_err(|error| crate::CodegenError::message(format!("hotspot worker: {error}")))?;
        runtime.prepare_scheduler(program, None);
        self.hotspots = Some(runtime);
        Ok(())
    }

    #[cfg(all(test, hotspot_jit, target_arch = "x86_64"))]
    pub(super) fn linked_driver_calls(&self) -> usize {
        self.hotspots.as_ref().unwrap().linked_calls
    }

    #[cfg(all(test, hotspot_jit, target_arch = "x86_64"))]
    pub(super) fn scheduled_passes(&self) -> (usize, usize) {
        self.direct
            .as_ref()
            .map_or((0, 0), |p| p.cache.scheduled_passes())
    }

    #[cfg(all(test, hotspot_jit, target_arch = "x86_64"))]
    pub(super) fn scalar_driver_count(&self) -> usize {
        self.hotspots.as_ref().unwrap().scalar_drivers()
    }

    #[cfg(hotspot_jit)]
    pub(crate) fn hotspot_stats(&self) -> Option<HotspotStats> {
        self.hotspots.as_ref().map(HotspotRuntime::stats)
    }

    #[cfg(hotspot_jit)]
    pub(crate) fn cancel_hotspots(&mut self) -> bool {
        self.hotspots.as_mut().is_some_and(HotspotRuntime::cancel)
    }

    /// Publish the real Hotspot scheduler without executing HDL during test
    /// setup. Finite testbenches must not finish before compilation completes.
    // Scheduler tests that publish it need x86-64-only scheduler services.
    #[cfg(all(
        test,
        feature = "host-runtime",
        target_arch = "x86_64",
        not(feature = "arm64-codegen")
    ))]
    pub(crate) fn publish_scheduler_for_test(&mut self) {
        let runtime = self.hotspots.as_mut().expect("Hotspot must be enabled");
        assert!(runtime.scheduler_is_prepared_for_test());
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
        while !runtime.has_compiled_scheduler() {
            // Poll publication through an absent entry, without running HDL
            // or changing any simulation state.
            assert!(
                runtime
                    .try_run(EntryKey::Process(usize::MAX), self.memory.as_mut_slice())
                    .is_none()
            );
            let stats = runtime.stats();
            assert_eq!(stats.failed_entries, 0, "{stats:?}");
            assert_eq!(stats.rejected_entries, 0, "{stats:?}");
            assert!(
                std::time::Instant::now() < deadline,
                "scheduler not published: {stats:?}"
            );
            // The worker owns compilation. Let it use the CPU even on
            // runners where several tests share a single core.
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
    }

    #[cfg(all(
        test,
        feature = "host-runtime",
        target_os = "linux",
        target_arch = "x86_64",
        not(feature = "arm64-codegen")
    ))]
    pub(crate) fn scheduler_image_for_test(
        &self,
    ) -> std::sync::Weak<super::native::backend::HotspotCode> {
        self.hotspots.as_ref().unwrap().scheduler_image_for_test()
    }

    /// Generate the first scheduler stage with this inline budget.
    #[cfg(all(
        test,
        feature = "host-runtime",
        target_arch = "x86_64",
        not(feature = "arm64-codegen")
    ))]
    pub(crate) fn set_hotspot_inline_budget_for_test(&mut self, budget: usize) {
        self.hotspots
            .as_mut()
            .expect("Hotspot must be enabled")
            .set_inline_budget_for_test(budget);
    }

    /// Wait until `stages` scheduler stages are published, without running HDL.
    #[cfg(all(
        test,
        feature = "host-runtime",
        target_arch = "x86_64",
        not(feature = "arm64-codegen")
    ))]
    pub(crate) fn wait_for_scheduler_stages_for_test(&mut self, stages: usize) {
        let runtime = self.hotspots.as_mut().expect("Hotspot must be enabled");
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
        while runtime.scheduler_stages_for_test() < stages {
            runtime.trigger_scheduler_upgrade_for_test();
            assert!(
                runtime
                    .try_run(EntryKey::Process(usize::MAX), self.memory.as_mut_slice())
                    .is_none()
            );
            let stats = runtime.stats();
            assert_eq!(stats.failed_entries, 0, "{stats:?}");
            assert!(
                std::time::Instant::now() < deadline,
                "scheduler stage {stages} not published: {stats:?}"
            );
            std::thread::yield_now();
        }
    }

    fn install_event_buffers(&mut self) {
        use crate::backend::memory_layout::{
            STATE_HEADER_COMB_CAPTURE_ENABLED_ADDR_OFFSET, STATE_HEADER_RUNTIME_EVENT_ADDR_OFFSET,
        };

        self.memory.write_header_word(
            STATE_HEADER_RUNTIME_EVENT_ADDR_OFFSET,
            self.runtime_event_buffer.as_mut_ptr() as u64,
        );
        self.memory.write_header_word(
            STATE_HEADER_COMB_CAPTURE_ENABLED_ADDR_OFFSET,
            self.comb_capture_enabled.as_ptr() as u64,
        );
        // Interpreted units call extern functions directly, but a compiled
        // tier that adopts this state reads the table from the header.
        self.memory.write_header_word(
            celox_state_layout::STATE_HEADER_EXTERN_FUNCTIONS_ADDR_OFFSET,
            self.extern_functions.as_ptr() as u64,
        );
        self.memory.write_header_word(
            celox_state_layout::STATE_HEADER_HEAP_ADDR_OFFSET,
            std::ptr::from_mut(&mut *self.heap) as u64,
        );
    }

    /// Returns the pre-computed 4-state initialization regions
    /// `(offset, allocated_size)` for diagnostics and tests.
    pub fn four_state_regions(&self) -> &[(usize, usize)] {
        &self.four_state_inits
    }

    /// Hand the live simulation state to a successor backend during tier
    /// promotion. The returned memory image is byte-compatible with the
    /// compiled backends (same packed layout), and the event buffer `Arc`
    /// keeps its allocation so state-header pointers stay valid.
    pub(crate) fn tier_transfer(
        &mut self,
    ) -> (
        MemoryImage,
        Arc<RuntimeEventBuffer>,
        Vec<u8>,
        Box<celox_heap::Heap>,
    ) {
        // The interpreter keeps its frames apart from the image, where
        // compiled code finds them: the frames of a call running, or put
        // back for a process that runs next, move with the image.
        if let Some(stack) = self.layout.call_stack {
            let frames = &self.calls.stack[..self.calls.stack.len().min(stack.size)];
            if stack.base_offset + frames.len() <= self.memory.len_words() * 8 {
                self.memory.write_bytes(stack.base_offset, frames);
            }
        }
        (
            std::mem::take(&mut self.memory),
            Arc::clone(&self.runtime_event_buffer),
            std::mem::take(&mut self.comb_capture_enabled),
            std::mem::take(&mut self.heap),
        )
    }

    /// Whether this backend executes the analyzed frontend plan directly,
    /// without building symbolic logic trees or an SIR execution program.
    pub fn is_direct(&self) -> bool {
        #[cfg(feature = "host-runtime")]
        return self.direct.is_some();
        #[cfg(not(feature = "host-runtime"))]
        false
    }

    fn run_uncached_process(&mut self, index: usize) -> Result<(), SimulatorErrorCode> {
        #[cfg(feature = "host-runtime")]
        if let Some(result) = self.run_direct(|p, backend| p.process(backend, index)) {
            return result;
        }
        #[cfg(all(
            test,
            feature = "host-runtime",
            target_arch = "x86_64",
            not(feature = "arm64-codegen")
        ))]
        if let Some(result) = self.hotspots.as_mut().and_then(|runtime| {
            runtime.try_run(EntryKey::Process(index), self.memory.as_mut_slice())
        }) {
            return result;
        }
        let unit = self
            .process_units
            .get_mut(index)
            .ok_or(SimulatorErrorCode::InternalError)?;
        // Process kernels carry no trigger stores; the runtime finds the
        // edges they cause by comparing event values.
        run_units(
            self.memory.as_mut_slice(),
            &self.layout,
            &self.extern_functions,
            self.four_state,
            &mut self.comb_capture_enabled,
            &mut self.heap,
            std::iter::once(unit),
            TriggerAddrs::default(),
            &mut self.trigger_snapshots,
            false,
            &mut self.calls,
            &self.scheduler_callees,
        )
    }

    #[cfg(feature = "host-runtime")]
    fn run_direct(
        &mut self,
        run: impl FnOnce(&mut direct::Program, &mut Self) -> Result<(), SimulatorErrorCode>,
    ) -> Option<Result<(), SimulatorErrorCode>> {
        let mut program = self.direct.take()?;
        let result = run(&mut program, self);
        if result.is_err() {
            program.cache.invalidate();
        }
        self.direct = Some(program);
        Some(result)
    }

    /// Current image length in `u64` words.
    pub(crate) fn image_word_len(&self) -> usize {
        self.memory.len_words()
    }

    /// Current image allocation capacity in `u64` words.
    pub(crate) fn image_word_capacity(&self) -> usize {
        self.memory.capacity_words()
    }

    /// Reserve capacity so the image can grow to `total_words` words without
    /// reallocating. Tiered builds use this up front so a later promotion
    /// grows within the existing allocation and never moves the live image.
    pub(crate) fn reserve_image_capacity(&mut self, total_words: usize) {
        self.memory.reserve_total(total_words);
    }
}

impl SimBackend for InterpBackend {
    fn finish_background_work(&mut self) {
        #[cfg(hotspot_jit)]
        if let Some(hotspots) = &mut self.hotspots {
            hotspots.finish_run();
        }
    }

    /// Interpreting the scheduler unit costs more than the runtime's loop
    /// (sched_bench (d): about 9% more per cycle).
    fn runs_compiled_scheduler(&self) -> bool {
        #[cfg(hotspot_jit)]
        return self
            .hotspots
            .as_ref()
            .is_some_and(HotspotRuntime::has_compiled_scheduler);
        #[cfg(not(hotspot_jit))]
        false
    }

    fn compiled_scheduler_budget(&self) -> u64 {
        #[cfg(hotspot_jit)]
        if self
            .hotspots
            .as_ref()
            .is_some_and(HotspotRuntime::scheduler_upgrade_pending)
        {
            // Return to the host to account slots and publish a ready upgrade.
            return 4096;
        }
        u64::MAX
    }

    #[cfg(hotspot_jit)]
    fn account_compiled_slots(&mut self, count: u64) {
        if let Some(program) = &mut self.direct {
            program.cache.invalidate();
        }
        if let Some(runtime) = &mut self.hotspots {
            runtime.account_scheduler_slots(count);
        }
    }

    type Event = InterpEventRef;

    fn eval_comb(&mut self) -> Result<(), SimulatorErrorCode> {
        #[cfg(feature = "host-runtime")]
        if let Some(result) = self.run_direct(direct::Program::comb) {
            return result;
        }
        run_units(
            self.memory.as_mut_slice(),
            &self.layout,
            &self.extern_functions,
            self.four_state,
            &mut self.comb_capture_enabled,
            &mut self.heap,
            &mut self.eval_comb_units,
            TriggerAddrs {
                first: &self.comb_trigger_addrs,
                second: &[],
            },
            &mut self.trigger_snapshots,
            self.emit_triggers,
            &mut self.calls,
            &self.scheduler_callees,
        )
    }

    fn eval_apply_ff_at(&mut self, event: InterpEventRef) -> Result<(), SimulatorErrorCode> {
        #[cfg(feature = "host-runtime")]
        if let Some(result) = self.run_direct(|p, backend| p.transition(backend, event.id())) {
            return result;
        }
        let UnitGroup {
            units,
            trigger_addrs,
        } = self
            .updates
            .get_mut(&event.addr())
            .and_then(|update| update.entry_mut(UpdateEntry::Transition))
            .expect("scheduled event missing from SIR program");
        run_units(
            self.memory.as_mut_slice(),
            &self.layout,
            &self.extern_functions,
            self.four_state,
            &mut self.comb_capture_enabled,
            &mut self.heap,
            units,
            TriggerAddrs {
                first: trigger_addrs,
                second: &[],
            },
            &mut self.trigger_snapshots,
            self.emit_triggers,
            &mut self.calls,
            &self.scheduler_callees,
        )
    }

    fn eval_comb_apply_ff_at(&mut self, event: InterpEventRef) -> Result<(), SimulatorErrorCode> {
        #[cfg(feature = "host-runtime")]
        if let Some(result) = self.run_direct(|p, backend| {
            p.comb(backend)?;
            p.transition(backend, event.id())
        }) {
            return result;
        }
        let (first, second, trigger_addrs): (&mut [PreparedUnit], &mut [PreparedUnit], _) =
            if let Some(fused) = self
                .updates
                .get_mut(&event.addr())
                .and_then(|update| update.entry_mut(UpdateEntry::FromInputs))
            {
                (
                    &mut fused.units,
                    &mut [],
                    TriggerAddrs {
                        first: &fused.trigger_addrs,
                        second: &[],
                    },
                )
            } else if let Some(ffs) = self
                .updates
                .get_mut(&event.addr())
                .and_then(|update| update.entry_mut(UpdateEntry::Transition))
            {
                (
                    &mut self.eval_comb_units,
                    &mut ffs.units,
                    TriggerAddrs {
                        first: &self.comb_trigger_addrs,
                        second: &ffs.trigger_addrs,
                    },
                )
            } else {
                // Events outside the eval/apply map keep the default ordering.
                self.eval_comb()?;
                return self.eval_apply_ff_at(event);
            };
        run_units(
            self.memory.as_mut_slice(),
            &self.layout,
            &self.extern_functions,
            self.four_state,
            &mut self.comb_capture_enabled,
            &mut self.heap,
            first.iter_mut().chain(second),
            trigger_addrs,
            &mut self.trigger_snapshots,
            self.emit_triggers,
            &mut self.calls,
            &self.scheduler_callees,
        )
    }

    fn eval_only_ff_at(&mut self, event: InterpEventRef) -> Result<(), SimulatorErrorCode> {
        #[cfg(feature = "host-runtime")]
        if let Some(result) = self.run_direct(|p, backend| p.sample(backend, event.id())) {
            return result;
        }
        let UnitGroup {
            units,
            trigger_addrs,
        } = self
            .updates
            .get_mut(&event.addr())
            .and_then(|update| update.entry_mut(UpdateEntry::Sample))
            .expect("scheduled event missing from SIR program");
        run_units(
            self.memory.as_mut_slice(),
            &self.layout,
            &self.extern_functions,
            self.four_state,
            &mut self.comb_capture_enabled,
            &mut self.heap,
            units,
            TriggerAddrs {
                first: trigger_addrs,
                second: &[],
            },
            &mut self.trigger_snapshots,
            self.emit_triggers,
            &mut self.calls,
            &self.scheduler_callees,
        )
    }

    fn apply_ff_at(&mut self, event: InterpEventRef) -> Result<(), SimulatorErrorCode> {
        #[cfg(feature = "host-runtime")]
        if let Some(result) = self.run_direct(|p, backend| p.publish(backend, event.id())) {
            return result;
        }
        let UnitGroup {
            units,
            trigger_addrs,
        } = self
            .updates
            .get_mut(&event.addr())
            .and_then(|update| update.entry_mut(UpdateEntry::Publish))
            .expect("scheduled event missing from SIR program");
        run_units(
            self.memory.as_mut_slice(),
            &self.layout,
            &self.extern_functions,
            self.four_state,
            &mut self.comb_capture_enabled,
            &mut self.heap,
            units,
            TriggerAddrs {
                first: trigger_addrs,
                second: &[],
            },
            &mut self.trigger_snapshots,
            self.emit_triggers,
            &mut self.calls,
            &self.scheduler_callees,
        )
    }

    fn prepare_process(
        &mut self,
        _index: usize,
    ) -> Option<celox_runtime::backend::PreparedProcess> {
        #[cfg(hotspot_jit)]
        {
            if self.direct_needs_services(EntryKey::Process(_index)) {
                return None;
            }
            let size = self.memory.len_words() * 8;
            let code = self
                .hotspots
                .as_mut()?
                .prepare(EntryKey::Process(_index), size)?
                .clone();
            // The caller can retain this callable and mutate the image
            // outside run_process, just as with a writable memory view.
            if let Some(program) = &mut self.direct {
                program.cache.untracked = true;
            }
            Some(celox_runtime::backend::PreparedProcess::new(
                code,
                self.memory.owner(),
                _index,
                self.memory.as_mut_ptr().cast(),
                size,
                false,
            ))
        }
        #[cfg(not(hotspot_jit))]
        None
    }

    fn take_wait_changes(&mut self, _pending: &mut [u64], _processes: usize) -> bool {
        #[cfg(feature = "host-runtime")]
        return self.memory.vcd_tracking_enabled()
            && self
                .direct
                .as_mut()
                .is_some_and(|p| p.cache.take_wait_changes(_pending, _processes));
        #[cfg(not(feature = "host-runtime"))]
        false
    }

    fn wait_term_changes(&self) -> &[u64] {
        #[cfg(feature = "host-runtime")]
        {
            if !self.memory.vcd_tracking_enabled() {
                return &[];
            }
            self.direct
                .as_ref()
                .map_or(&[], |p| p.cache.wait_term_changes())
        }
        #[cfg(not(feature = "host-runtime"))]
        &[]
    }

    fn take_wait_terms(&mut self, _process: usize) -> u64 {
        #[cfg(feature = "host-runtime")]
        {
            if !self.memory.vcd_tracking_enabled() {
                return u64::MAX;
            }
            self.direct
                .as_mut()
                .map_or(u64::MAX, |p| p.cache.take_wait_terms(_process))
        }
        #[cfg(not(feature = "host-runtime"))]
        u64::MAX
    }

    #[cfg(all(hotspot_jit, target_arch = "x86_64"))]
    fn run_nba_batch(
        &mut self,
        index: usize,
        batch: &mut celox_runtime::timing::NbaBatch<'_>,
    ) -> Option<Result<(), SimulatorErrorCode>> {
        self.run_cached_batch(index, batch)
    }

    #[cfg(all(hotspot_jit, target_arch = "x86_64"))]
    fn stage_wait_updates(&mut self, index: usize) -> Option<Result<u64, SimulatorErrorCode>> {
        self.run_staged_updates(index)
    }

    #[cfg(all(hotspot_jit, target_arch = "x86_64"))]
    #[inline]
    fn stage_ready_group(
        &mut self,
        base: usize,
        bits: u64,
        sites: &mut [u64; 64],
    ) -> Result<u64, SimulatorErrorCode> {
        self.stage_group(base, bits, sites)
    }

    #[cfg(all(hotspot_jit, target_arch = "x86_64"))]
    #[inline]
    fn run_ready_group(&mut self, base: usize, bits: u64) -> Result<u64, SimulatorErrorCode> {
        self.run_group(base, bits)
    }

    fn process_rearms_first_wait(&self, _index: usize) -> bool {
        #[cfg(feature = "host-runtime")]
        return self
            .direct
            .as_ref()
            .is_some_and(|p| p.rearms_first_wait(_index));
        #[cfg(not(feature = "host-runtime"))]
        false
    }

    fn process_rearms_after_initial_delay(&self, _index: usize) -> bool {
        #[cfg(feature = "host-runtime")]
        return self
            .direct
            .as_ref()
            .is_some_and(|p| p.rearms_after_initial_delay(_index));
        #[cfg(not(feature = "host-runtime"))]
        false
    }

    fn event_probe_has_explicit_access(&self, _kernel: usize, _resume: u32) -> bool {
        #[cfg(feature = "host-runtime")]
        return self
            .direct
            .as_ref()
            .is_some_and(|p| p.explicit_probe(_kernel, _resume));
        #[cfg(not(feature = "host-runtime"))]
        false
    }

    fn process_active_writes(&self, _index: usize) -> Option<Vec<SignalSlot>> {
        #[cfg(feature = "host-runtime")]
        return self.direct.as_ref()?.active_writes(_index);
        #[cfg(not(feature = "host-runtime"))]
        None
    }

    #[inline]
    fn run_process(&mut self, index: usize) -> Result<(), SimulatorErrorCode> {
        #[cfg(hotspot_jit)]
        if let Some(result) = self.run_cached_process(index) {
            return result;
        }
        self.run_uncached_process(index)
    }

    fn resolve_signal(&self, addr: &AbsoluteAddr) -> SignalSlot {
        let offset = self.layout.offsets[addr];
        let width = self.layout.widths[addr];
        let is_4state = self.layout.is_4states[addr];
        let array_layout =
            self.layout
                .unpacked_arrays
                .get(addr)
                .map(|array| celox_runtime::SignalArrayLayout {
                    element_width: array.element_width,
                    element_count: array.element_count,
                    element_stride: array.element_stride,
                    plane_size: array.plane_size,
                });
        SignalSlot {
            offset,
            width,
            is_4state,
            array_layout,
        }
    }

    fn resolve_event(&self, addr: &AbsoluteAddr) -> InterpEventRef {
        self.resolve_event_opt(addr)
            .expect("event not registered in the interpreted program")
    }

    fn resolve_event_opt(&self, addr: &AbsoluteAddr) -> Option<InterpEventRef> {
        self.handles
            .get(addr)?
            .entry(UpdateEntry::Transition)
            .copied()
    }

    fn resolve_eval_only_event(&self, addr: &AbsoluteAddr) -> Option<InterpEventRef> {
        self.handles.get(addr)?.entry(UpdateEntry::Sample).copied()
    }

    fn resolve_apply_event(&self, addr: &AbsoluteAddr) -> Option<InterpEventRef> {
        self.handles.get(addr)?.entry(UpdateEntry::Publish).copied()
    }

    fn nba_force(&self, _target: SignalSlot) -> Option<(SignalSlot, SignalSlot)> {
        #[cfg(feature = "host-runtime")]
        return self.direct.as_ref()?.nba_forces.get(&_target).copied();
        #[cfg(not(feature = "host-runtime"))]
        None
    }

    fn set<T: Copy>(&mut self, signal: SignalSlot, value: T) {
        #[cfg(feature = "host-runtime")]
        if let Some(program) = &mut self.direct {
            program.cache.signal(signal);
        }
        celox_runtime::backend::SimBackend::mark_vcd_signal(self, signal);
        let allocated_size = get_byte_size(signal.width);
        let provided_size = std::mem::size_of::<T>();
        let clear_mask = self.four_state && signal.is_4state;

        let copy_size = provided_size.min(allocated_size);

        if signal.array_layout.is_some() {
            let mut bytes = vec![0u8; copy_size];
            unsafe {
                std::ptr::copy_nonoverlapping(
                    &value as *const T as *const u8,
                    bytes.as_mut_ptr(),
                    copy_size,
                );
            }
            let wide = BigUint::from_bytes_le(&bytes);
            self.set_wide(signal, wide);
            return;
        }

        unsafe {
            let base_ptr = (self.memory.as_mut_ptr() as *mut u8).add(signal.offset);
            if allocated_size == 1 {
                let raw = if copy_size == 0 {
                    0
                } else {
                    *(&value as *const T as *const u8)
                };
                let byte = if signal.width < 8 {
                    raw & ((1u8 << signal.width) - 1)
                } else {
                    raw
                };
                *base_ptr = byte;
                if clear_mask {
                    *base_ptr.add(1) = 0;
                }
                return;
            }

            std::ptr::write_bytes(base_ptr, 0, allocated_size);
            std::ptr::copy_nonoverlapping(&value as *const T as *const u8, base_ptr, copy_size);

            if !signal.width.is_multiple_of(8) && allocated_size != 0 {
                *base_ptr.add(allocated_size - 1) &= (1u8 << (signal.width % 8)) - 1;
            }

            if clear_mask {
                let mask_ptr = base_ptr.add(allocated_size);
                std::ptr::write_bytes(mask_ptr, 0, allocated_size);
            }
        }
    }

    fn set_wide(&mut self, signal: SignalSlot, value: BigUint) {
        #[cfg(feature = "host-runtime")]
        if let Some(program) = &mut self.direct {
            program.cache.signal(signal);
        }
        celox_runtime::backend::SimBackend::mark_vcd_signal(self, signal);
        if let Some(ref arr) = signal.array_layout {
            let base = self.memory.as_mut_ptr() as *mut u8;
            unsafe {
                scatter_strided(base, signal.offset, arr, &value);
                if self.four_state && signal.is_4state {
                    scatter_strided(base, signal.offset + arr.plane_size, arr, &BigUint::zero());
                }
            }
            return;
        }
        let allocated_size = get_byte_size(signal.width);
        let mut bytes = value.to_bytes_le();

        if bytes.len() > allocated_size {
            bytes.truncate(allocated_size);
        } else {
            bytes.resize(allocated_size, 0u8);
        }

        unsafe {
            let dst_ptr: *mut u8 = self.memory.as_mut_ptr().cast();
            let dst_ptr = dst_ptr.add(signal.offset);
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), dst_ptr, allocated_size);

            if self.four_state && signal.is_4state {
                let mask_ptr = dst_ptr.add(allocated_size);
                std::ptr::write_bytes(mask_ptr, 0, allocated_size);
            }
        }
    }

    fn set_four_state_word(&mut self, signal: SignalSlot, value: u64, mask: u64) {
        if signal.width > 64 || signal.array_layout.is_some() {
            self.set_four_state(signal, value.into(), mask.into());
            return;
        }
        #[cfg(feature = "host-runtime")]
        if let Some(program) = &mut self.direct {
            program.cache.signal(signal);
        }
        celox_runtime::backend::SimBackend::mark_vcd_signal(self, signal);
        let bytes = get_byte_size(signal.width);
        let keep = if signal.width >= 64 {
            u64::MAX
        } else {
            (1u64 << signal.width) - 1
        };
        let value = value & keep;
        let mask = mask & keep;
        let image = memory_bytes(self.memory.as_mut_slice());
        let offset = signal.offset;
        image[offset..offset + bytes].copy_from_slice(&value.to_le_bytes()[..bytes]);
        if self.four_state && signal.is_4state {
            let start = offset + bytes;
            image[start..start + bytes].copy_from_slice(&mask.to_le_bytes()[..bytes]);
        }
    }

    fn set_four_state(&mut self, signal: SignalSlot, value: BigUint, mask: BigUint) {
        if signal.width <= 64 && signal.array_layout.is_none() {
            return self.set_four_state_word(
                signal,
                value.iter_u64_digits().next().unwrap_or(0),
                mask.iter_u64_digits().next().unwrap_or(0),
            );
        }
        #[cfg(feature = "host-runtime")]
        if let Some(program) = &mut self.direct {
            program.cache.signal(signal);
        }
        celox_runtime::backend::SimBackend::mark_vcd_signal(self, signal);
        if let Some(ref arr) = signal.array_layout {
            let base = self.memory.as_mut_ptr() as *mut u8;
            unsafe {
                scatter_strided(base, signal.offset, arr, &value);
                // Two-state objects have no mask plane in strided storage;
                // only touch the mask plane when four-state storage is
                // enabled for this signal.
                if self.four_state && signal.is_4state {
                    scatter_strided(base, signal.offset + arr.plane_size, arr, &mask);
                }
            }
            return;
        }
        let allocated_size = get_byte_size(signal.width);

        let mut v_bytes = value.to_bytes_le();
        if v_bytes.len() > allocated_size {
            v_bytes.truncate(allocated_size);
        } else {
            v_bytes.resize(allocated_size, 0u8);
        }

        unsafe {
            let dst_ptr: *mut u8 = self.memory.as_mut_ptr().cast();
            std::ptr::copy_nonoverlapping(
                v_bytes.as_ptr(),
                dst_ptr.add(signal.offset),
                allocated_size,
            );

            if self.four_state && signal.is_4state {
                let mut m_bytes = mask.to_bytes_le();
                if m_bytes.len() > allocated_size {
                    m_bytes.truncate(allocated_size);
                } else {
                    m_bytes.resize(allocated_size, 0u8);
                }

                std::ptr::copy_nonoverlapping(
                    m_bytes.as_ptr(),
                    dst_ptr.add(signal.offset + allocated_size),
                    allocated_size,
                );
            }
        }
    }

    fn get(&self, signal: SignalSlot) -> BigUint {
        if let Some(ref arr) = signal.array_layout {
            let base = self.memory.as_ptr() as *const u8;
            return unsafe { gather_strided(base, signal.offset, arr) };
        }
        self.packed_plane(signal.offset, signal.width)
    }

    fn get_as<T: Default + Copy>(&self, signal: SignalSlot) -> T {
        if signal.array_layout.is_some() {
            // Gather through the wide path, then truncate into the requested
            // type; `T::default()` supplies zero bytes beyond the value.
            let byte_size = get_byte_size(signal.width);
            assert!(
                byte_size <= std::mem::size_of::<T>(),
                "Provided type is too small for signal width"
            );
            let bytes = self.get(signal).to_bytes_le();
            let mut val = T::default();
            unsafe {
                std::ptr::copy_nonoverlapping(
                    bytes.as_ptr(),
                    &mut val as *mut T as *mut u8,
                    byte_size.min(bytes.len()),
                );
            }
            return val;
        }
        let byte_size = get_byte_size(signal.width);
        let ptr: *const u8 = unsafe { (self.memory.as_ptr() as *const u8).add(signal.offset) };
        let byte_slice = unsafe { std::slice::from_raw_parts(ptr, byte_size) };

        let provided_size = std::mem::size_of::<T>();
        assert!(
            byte_size <= provided_size,
            "Provided type is too small for signal width"
        );

        let mut val = T::default();
        unsafe {
            let val_ptr = &mut val as *mut T as *mut u8;
            // Edge counters and scalar levels are sampled on every settle.
            // Keep these copies constant-sized even for wider requested types.
            match byte_size {
                1 => std::ptr::copy_nonoverlapping(byte_slice.as_ptr(), val_ptr, 1),
                4 => std::ptr::copy_nonoverlapping(byte_slice.as_ptr(), val_ptr, 4),
                _ => std::ptr::copy_nonoverlapping(byte_slice.as_ptr(), val_ptr, byte_size),
            }
        }

        let extra_bits = byte_size * 8 - signal.width;
        if extra_bits > 0 {
            if provided_size == 1 {
                let mask = (1u8 << (8 - extra_bits)) - 1;
                let v = unsafe { std::mem::transmute_copy::<T, u8>(&val) };
                val = unsafe { std::mem::transmute_copy::<u8, T>(&(v & mask)) };
            } else if provided_size == 8 {
                let mask = (1u64 << signal.width) - 1;
                let v = unsafe { std::mem::transmute_copy::<T, u64>(&val) };
                val = unsafe { std::mem::transmute_copy::<u64, T>(&(v & mask)) };
            }
        }
        val
    }

    fn get_four_state(&self, signal: SignalSlot) -> (BigUint, BigUint) {
        #[cfg(feature = "host-runtime")]
        if let Some((value, mask)) = direct::read_lane(self, signal, 0, signal.width) {
            return (value.into(), mask.into());
        }
        if let Some(ref arr) = signal.array_layout {
            let base = self.memory.as_ptr() as *const u8;
            let value = unsafe { gather_strided(base, signal.offset, arr) };
            let mask = if self.four_state && signal.is_4state {
                unsafe { gather_strided(base, signal.offset + arr.plane_size, arr) }
            } else {
                BigUint::zero()
            };
            return (value, mask);
        }
        let data = self.packed_plane(signal.offset, signal.width);
        let mask = if self.four_state && signal.is_4state {
            self.packed_plane(signal.offset + get_byte_size(signal.width), signal.width)
        } else {
            BigUint::zero()
        };
        (data, mask)
    }

    fn memory_as_ptr(&self) -> (*const u8, usize) {
        (
            self.memory.as_ptr() as *const u8,
            self.layout.merged_total_size,
        )
    }

    fn memory_as_mut_ptr(&mut self) -> (*mut u8, usize) {
        let view = (
            self.memory.expose_mut_ptr() as *mut u8,
            self.layout.merged_total_size,
        );
        self.mark_settle_untracked();
        view
    }

    fn memory_owner(&self) -> Option<Arc<dyn std::any::Any + Send + Sync>> {
        Some(self.memory.owner())
    }

    fn write_memory(&mut self, offset: usize, bytes: &[u8]) {
        #[cfg(feature = "host-runtime")]
        if let Some(program) = &mut self.direct {
            program.cache.written(offset, bytes.len());
        }
        self.memory.write_bytes(offset, bytes);
        self.mark_settle_range(offset, bytes.len());
        if !self.memory.vcd_tracking_enabled() {
            self.mark_settle_untracked();
        }
    }

    // The interpreter keeps its frames apart from the memory image.
    fn save_call_stack(&self, len: usize, into: &mut Vec<u8>) {
        let stack = &self.calls.stack;
        into.extend_from_slice(&stack[..len.min(stack.len())]);
        into.resize(len, 0);
    }

    fn restore_call_stack(&mut self, bytes: &[u8]) {
        let stack = &mut self.calls.stack;
        if stack.len() < bytes.len() {
            stack.resize(bytes.len(), 0);
        }
        stack[..bytes.len()].copy_from_slice(bytes);
    }

    fn vcd_tracking_enabled(&self) -> bool {
        self.memory.vcd_tracking_enabled()
    }

    fn runtime_event_buffer_as_ptr(&self) -> (*const u8, usize) {
        (
            self.runtime_event_buffer.as_ptr(),
            self.runtime_event_buffer.byte_size(),
        )
    }

    fn runtime_event_buffer(&self) -> Option<Arc<RuntimeEventBuffer>> {
        Some(Arc::clone(&self.runtime_event_buffer))
    }

    fn runtime_event_sequence(&self) -> Option<u64> {
        Some(
            self.runtime_event_buffer
                .load_atomic_u64(0, std::sync::atomic::Ordering::Acquire),
        )
    }

    fn set_comb_capture_event_enabled(&mut self, active_sites: &[bool]) {
        self.comb_capture_enabled.fill(0);
        for (idx, active) in active_sites.iter().copied().enumerate() {
            if active && idx < self.comb_capture_enabled.len() {
                self.comb_capture_enabled[idx] = 1;
            }
        }
    }

    fn comb_capture_event_enabled(&self) -> Vec<bool> {
        self.comb_capture_enabled
            .iter()
            .map(|&enabled| enabled != 0)
            .collect()
    }

    fn stable_region_size(&self) -> usize {
        self.layout.total_size
    }

    fn layout(&self) -> &MemoryLayout {
        &self.layout
    }

    fn heap(&self) -> &celox_heap::Heap {
        &self.heap
    }

    fn heap_mut(&mut self) -> &mut celox_heap::Heap {
        &mut self.heap
    }

    fn id_to_addr_slice(&self) -> &[AbsoluteAddr] {
        &self.id_to_addr
    }

    fn id_to_event_slice(&self) -> &[InterpEventRef] {
        &self.id_to_event
    }

    fn num_events(&self) -> usize {
        self.id_to_addr.len()
    }

    fn clear_triggered_bits(&mut self) {
        let base_ptr = self.memory.as_mut_ptr() as *mut u8;
        let triggered_bits_ptr = unsafe { base_ptr.add(self.layout.triggered_bits_offset) };
        let total_size = self.layout.triggered_bits_total_size;
        unsafe {
            std::ptr::write_bytes(triggered_bits_ptr, 0, total_size);
        }
    }

    fn mark_triggered_bit(&mut self, id: usize) {
        let byte_idx = id / 8;
        let bit_idx = id % 8;
        let base_ptr = self.memory.as_mut_ptr() as *mut u8;
        let triggered_bits_ptr = unsafe { base_ptr.add(self.layout.triggered_bits_offset) };
        unsafe {
            let byte_ptr = triggered_bits_ptr.add(byte_idx);
            *byte_ptr |= 1 << bit_idx;
        }
    }

    fn get_triggered_bits(&self) -> bit_set::BitSet {
        let base_ptr = self.memory.as_ptr() as *const u8;
        // Safety: the triggered bits lie within the memory image.
        let bytes = unsafe {
            std::slice::from_raw_parts(
                base_ptr.add(self.layout.triggered_bits_offset),
                self.layout.triggered_bits_total_size,
            )
        };
        celox_runtime::backend::triggered_bits_from_bytes(bytes)
    }
}

#[cfg(all(test, feature = "host-runtime"))]
mod tests;
