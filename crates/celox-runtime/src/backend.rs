use std::{any::Any, sync::Arc};

use num_bigint::BigUint;

pub use crate::SimulatorErrorCode;
use crate::{AbsoluteAddr, MemoryLayout, RuntimeEventBuffer, SignalSlot};

/// Executable storage retained by a detached native process invocation.
pub trait NativeProcessCode: Send + Sync {
    /// # Safety
    /// `state` must be the live, exclusively executed image this code was
    /// compiled for. All buffers referenced by its header must remain live.
    /// Host callbacks may access the image while generated code is suspended,
    /// but must not execute another kernel or replace its backing storage.
    unsafe fn invoke(
        &self,
        index: usize,
        state: *mut u8,
        size: usize,
    ) -> Result<(), SimulatorErrorCode>;
}

/// A native call prepared without retaining a Rust borrow of the backend or
/// its memory. This permits synchronous host callbacks to borrow the backend.
pub struct PreparedProcess {
    code: Arc<dyn NativeProcessCode>,
    _memory: Arc<dyn Any + Send + Sync>,
    index: usize,
    state: *mut u8,
    size: usize,
    measured: bool,
}

impl PreparedProcess {
    pub fn new(
        code: Arc<dyn NativeProcessCode>,
        memory: Arc<dyn Any + Send + Sync>,
        index: usize,
        state: *mut u8,
        size: usize,
        measured: bool,
    ) -> Self {
        Self {
            code,
            _memory: memory,
            index,
            state,
            size,
            measured,
        }
    }

    /// # Safety
    /// The originating backend must remain alive and exclusively owned by the
    /// caller, without any live borrow of its memory. No kernel, promotion, or
    /// collection may run concurrently or from a callback. Signal IO is allowed
    /// synchronously while native execution is suspended in the callback.
    pub unsafe fn invoke(self) -> (Result<(), SimulatorErrorCode>, Option<std::time::Duration>) {
        let start = self.measured.then(std::time::Instant::now);
        // SAFETY: the caller supplies the image and header lifetime contract.
        let result = unsafe { self.code.invoke(self.index, self.state, self.size) };
        (result, start.map(|start| start.elapsed()))
    }
}

/// The event IDs marked in a memory image's triggered bits, one bit per
/// event, least significant bit first. Read a word at a time: few bits are
/// set.
pub fn triggered_bits_from_bytes(bytes: &[u8]) -> bit_set::BitSet {
    let mut bits = None;
    for (index, chunk) in bytes.chunks(8).enumerate() {
        let mut word = [0u8; 8];
        word[..chunk.len()].copy_from_slice(chunk);
        let mut word = u64::from_le_bytes(word);
        if word == 0 {
            continue;
        }
        let bits = bits.get_or_insert_with(|| bit_set::BitSet::with_capacity(bytes.len() * 8));
        while word != 0 {
            bits.insert(index * 64 + word.trailing_zeros() as usize);
            word &= word - 1;
        }
    }
    bits.unwrap_or_default()
}

/// Marker trait for backend-specific event handles.
///
/// An event handle is an opaque reference to a compiled clock or
/// async-reset trigger. It is resolved once via
/// [`SimBackend::resolve_event`] and then passed to tick/eval methods
/// for zero-cost dispatch.
pub trait EventHandle: Copy + std::fmt::Debug {
    /// Numeric event identifier used for scheduling.
    fn id(&self) -> usize;

    /// The absolute address of the signal this event is bound to.
    fn addr(&self) -> AbsoluteAddr;
}

/// Abstraction over different simulation backends (JIT, WASM, etc.).
///
/// `Simulator<B>` is generic over this trait so that the same high-level
/// API works with any backend. `JitBackend` is the default.
pub trait SimBackend {
    /// The event handle type produced by this backend.
    type Event: EventHandle;

    /// Stop the background work of a backend whose simulation is done, and
    /// report it, as dropping the backend does: its compiles stop and their
    /// diagnostics are emitted. It does not wait for the compile threads,
    /// whose work in flight is abandoned; the drop waits for them, and
    /// repeats neither the stop nor the diagnostics.
    fn finish_background_work(&mut self) {}

    // ── evaluation ──────────────────────────────────────────────
    fn eval_comb(&mut self) -> Result<(), SimulatorErrorCode>;

    /// Publish all combinational effects of a single clock-level change when
    /// its cone is proven to contain only wiring. Called only from a settled
    /// state, immediately after the host writes the clock. `false` must leave
    /// state unchanged and requests the normal full settle.
    fn eval_clock_aliases(&mut self, _event: Self::Event) -> Result<bool, SimulatorErrorCode> {
        Ok(false)
    }

    /// Evaluate and apply a flip-flop domain for the given event.
    fn eval_apply_ff_at(&mut self, event: Self::Event) -> Result<(), SimulatorErrorCode>;

    /// Evaluate combinational logic and then evaluate/apply one flip-flop
    /// domain. Backends may override this to compile the two phases as one
    /// function; the default preserves the same ordering with two calls.
    fn eval_comb_apply_ff_at(&mut self, event: Self::Event) -> Result<(), SimulatorErrorCode> {
        self.eval_comb()?;
        self.eval_apply_ff_at(event)
    }

    /// Execute up to `count` identical fused ticks. The returned count is the
    /// number of iterations completed before a runtime event or error forced a
    /// return to the host. Backends without an in-function loop execute one
    /// iteration so the caller can preserve per-tick observation semantics.
    fn eval_comb_apply_ff_many_at(
        &mut self,
        event: Self::Event,
        count: u64,
    ) -> (u64, Result<(), SimulatorErrorCode>) {
        if count == 0 {
            return (0, Ok(()));
        }
        (1, self.eval_comb_apply_ff_at(event))
    }

    /// Evaluate FF domain without applying (for cascaded clocks).
    fn eval_only_ff_at(&mut self, event: Self::Event) -> Result<(), SimulatorErrorCode>;

    /// Apply (commit) an already-evaluated FF domain.
    fn apply_ff_at(&mut self, event: Self::Event) -> Result<(), SimulatorErrorCode>;

    /// Add the static waiters reached by writes since the last observation
    /// to this bit set, then start a new interval. Returning true promises
    /// coverage of every signal and counter in the schedule. The runtime
    /// checks the actual terms, including their edge direction and masks.
    #[doc(hidden)]
    fn take_wait_changes(&mut self, _pending: &mut [u64], _processes: usize) -> bool {
        false
    }

    /// For static single-site waits with 4..=64 terms, the bit set for
    /// each process covers writes to signals and counters since its last
    /// rearm. A process scan never clears these bits. An absent entry
    /// requests a check of every term.
    #[doc(hidden)]
    fn wait_term_changes(&self) -> &[u64] {
        &[]
    }

    /// Start a new term interval for one process and return the old mask.
    /// Called only while the backend provides complete write coverage.
    #[doc(hidden)]
    fn take_wait_terms(&mut self, _process: usize) -> u64 {
        u64::MAX
    }

    /// Run through repeated NBA suspensions up to the initial event
    /// control. Stop as soon as batch.issue returns false. None leaves
    /// the image and queue untouched.
    #[doc(hidden)]
    fn run_nba_batch(
        &mut self,
        _index: usize,
        _batch: &mut crate::timing::NbaBatch<'_>,
    ) -> Option<Result<(), SimulatorErrorCode>> {
        None
    }

    /// Run a static event loop from its sole wait back to the same wait.
    /// Only private samples and NBA operands may be written. Each set
    /// bit identifies one prepared update, in increasing issue order.
    /// None leaves the process and the image untouched.
    #[doc(hidden)]
    fn stage_wait_updates(&mut self, _process: usize) -> Option<Result<u64, SimulatorErrorCode>> {
        None
    }

    /// Stage an ordered prefix of independent single-wait roots.
    /// Return the bits consumed. For each bit i consumed, sites[i]
    /// is the ordered set of private values ready for the NBA queue.
    /// A plain wait or assertion can occur between producers. Return
    /// zero sites for it and preserve its ordinary status and yield.
    /// Stop before a report, host call or any other suspension.
    /// Leave every later process untouched, including its control slots.
    #[doc(hidden)]
    fn stage_ready_group(
        &mut self,
        _base: usize,
        _bits: u64,
        _sites: &mut [u64; 64],
    ) -> Result<u64, SimulatorErrorCode> {
        Ok(0)
    }

    /// Execute a prefix of the set bits, in ascending order from `base`.
    /// Return exactly the bits consumed. Stop before any host call, event
    /// report or suspension other than the first wait or an assertion yield.
    /// The scheduler has excluded inter-process wakes and observed updates.
    #[doc(hidden)]
    fn run_ready_group(&mut self, _base: usize, _bits: u64) -> Result<u64, SimulatorErrorCode> {
        Ok(0)
    }

    /// A successful invocation of this repeating root always returns at its
    /// only plain event wait. It has no frame, deferred reports, deadline or
    /// other suspension. Used when resolving the schedule, before tier changes.
    #[doc(hidden)]
    fn process_rearms_first_wait(&self, _index: usize) -> bool {
        false
    }

    /// The zero resume ID suspends at a single initial #0. All later
    /// resume IDs meet the same contract as process_rearms_first_wait.
    /// A ready group must stop before the initial suspension.
    #[doc(hidden)]
    fn process_rearms_after_initial_delay(&self, _index: usize) -> bool {
        false
    }

    /// All shared signals this kernel can write before NBA publication.
    /// Return None for unknown effects, including calls and host requests.
    /// The runtime asks once when indexing a static set of waits.
    #[doc(hidden)]
    fn process_active_writes(&self, _index: usize) -> Option<Vec<SignalSlot>> {
        None
    }

    /// Whether this event probe uses only its declared inputs, result and
    /// scratch plus the kernel's control slots. The guarantee must include
    /// errors and remain valid through the next dispatch. An opaque entry
    /// gets the complete waiting frame, including implicit callees.
    #[doc(hidden)]
    fn event_probe_has_explicit_access(&self, _kernel: usize, _resume: u32) -> bool {
        false
    }

    /// Run process kernel `index` until it suspends or ends. The kernel
    /// reports how it returned in its control slots. Backends without
    /// process kernels reject the call.
    fn run_process(&mut self, index: usize) -> Result<(), SimulatorErrorCode> {
        Err(SimulatorErrorCode::Runtime {
            message: format!("backend cannot run process kernel {index}"),
            signals: Vec::new(),
        })
    }

    /// Prepare a native process call that permits synchronous signal IO from
    /// a host callback. `None` means this backend has no such native entry.
    fn prepare_process(&mut self, _index: usize) -> Option<PreparedProcess> {
        None
    }

    /// Account for a detached invocation after all host callbacks have ended.
    fn complete_process(&mut self, _elapsed: Option<std::time::Duration>) {}

    // ── signal access ───────────────────────────────────────────
    fn resolve_signal(&self, addr: &AbsoluteAddr) -> SignalSlot;
    fn resolve_event(&self, addr: &AbsoluteAddr) -> Self::Event;
    fn resolve_event_opt(&self, addr: &AbsoluteAddr) -> Option<Self::Event>;
    fn resolve_eval_only_event(&self, addr: &AbsoluteAddr) -> Option<Self::Event>;
    fn resolve_apply_event(&self, addr: &AbsoluteAddr) -> Option<Self::Event>;

    // ── get / set ───────────────────────────────────────────────
    /// Live enable mask and value of an object whose queued writes are
    /// subject to procedural force at publication (IEEE 1800-2023 10.6.2).
    fn nba_force(&self, _target: SignalSlot) -> Option<(SignalSlot, SignalSlot)> {
        None
    }
    fn set<T: Copy>(&mut self, signal: SignalSlot, val: T);
    /// Write a slot of the compiled scheduler, which no waveform traces and
    /// no settle partition reads, so the write marks neither.
    fn set_scheduler_slot<T: Copy>(&mut self, signal: SignalSlot, val: T) {
        self.set(signal, val);
    }
    fn set_wide(&mut self, signal: SignalSlot, val: BigUint);
    fn set_four_state(&mut self, signal: SignalSlot, val: BigUint, mask: BigUint);

    /// Store the two planes of a value already sized to a scalar of at most 64 bits.
    #[doc(hidden)]
    fn set_four_state_word(&mut self, signal: SignalSlot, value: u64, mask: u64) {
        self.set_four_state(signal, value.into(), mask.into());
    }

    fn get(&self, signal: SignalSlot) -> BigUint;
    fn get_as<T: Default + Copy>(&self, signal: SignalSlot) -> T;
    /// Read a slot of the compiled scheduler ([`Self::set_scheduler_slot`]).
    fn get_scheduler_slot<T: Default + Copy>(&self, signal: SignalSlot) -> T {
        self.get_as(signal)
    }
    fn get_four_state(&self, signal: SignalSlot) -> (BigUint, BigUint);

    // ── memory / layout ─────────────────────────────────────────
    /// Monotonically incremented whenever this backend switches its active
    /// [`MemoryLayout`] (for example on tiered promotion or deoptimization).
    fn layout_epoch(&self) -> u64 {
        0
    }

    /// Whether `addr` is currently stored as a speculative single-plane
    /// two-state object inside a four-state simulation.
    fn is_speculative_two_state(&self, _addr: &AbsoluteAddr) -> bool {
        false
    }

    /// Deoptimize out of speculative two-state mode before an external write
    /// installs non-zero unknown (X/Z) bits into `addr`.
    fn deopt_on_external_x(&mut self, _addr: &AbsoluteAddr) {}

    fn memory_as_ptr(&self) -> (*const u8, usize);
    /// Exposing a retained writable view must permanently disable sparse VCD
    /// tracking in backend-owned state outside the returned memory range.
    fn memory_as_mut_ptr(&mut self) -> (*mut u8, usize);
    /// Overwrite `bytes.len()` bytes of the memory image at `offset`.
    ///
    /// Unlike [`Self::memory_as_mut_ptr`], this keeps VCD change tracking
    /// enabled. The write marks no VCD activity, so the caller must have the
    /// next dump scan every signal.
    fn write_memory(&mut self, offset: usize, bytes: &[u8]) {
        let (ptr, len) = self.memory_as_mut_ptr();
        assert!(offset + bytes.len() <= len, "write past the memory image");
        // Safety: the backend exposes `len` writable bytes at `ptr`.
        unsafe { std::ptr::copy_nonoverlapping(bytes.as_ptr(), ptr.add(offset), bytes.len()) };
        self.mark_settle_range(offset, bytes.len());
    }

    /// The next immediate continuation of the same process can reuse its
    /// live stack bytes. The guarantee covers backend changes at dispatch.
    /// The runtime still saves before another process or probe can run.
    #[doc(hidden)]
    fn retains_call_stack(&self) -> bool {
        false
    }

    /// Append the first `len` bytes of the call stack to `into`: the frames
    /// of the calls a process suspended inside (see
    /// [`celox_design::ProcessSlots::call_top`]).
    fn save_call_stack(&self, len: usize, into: &mut Vec<u8>) {
        let stack = self
            .layout()
            .call_stack
            .expect("a program with function units");
        assert!(len <= stack.size, "a frame past the call stack");
        let (ptr, size) = self.memory_as_ptr();
        assert!(
            stack.base_offset + len <= size,
            "a call stack past the image"
        );
        // Safety: the backend exposes `size` readable bytes at `ptr`.
        into.extend_from_slice(unsafe {
            std::slice::from_raw_parts(ptr.add(stack.base_offset), len)
        });
    }

    /// Put back the frames [`Self::save_call_stack`] saved.
    fn restore_call_stack(&mut self, bytes: &[u8]) {
        let stack = self
            .layout()
            .call_stack
            .expect("a program with function units");
        self.write_memory(stack.base_offset, bytes);
    }

    /// Set the flags of the settle partitions reading `offset..offset + len`,
    /// which the host wrote.
    fn mark_settle_range(&mut self, offset: usize, len: usize) {
        if let Some(settle) = self.layout().settle.as_ref() {
            let (ptr, _) = self.memory_as_ptr();
            // SAFETY: the settle layout describes this backend's state image.
            unsafe { settle.mark_range(ptr.cast_mut(), offset, len) };
        }
    }

    /// From now on run every settle partition on every settle: a raw view
    /// of the state can change it without reporting.
    fn mark_settle_untracked(&mut self) {
        if let Some(settle) = self.layout().settle.as_ref() {
            let (ptr, _) = self.memory_as_ptr();
            // SAFETY: the settle layout describes this backend's state image.
            unsafe { settle.mark_untracked(ptr.cast_mut()) };
        }
    }

    /// Return an opaque owner that keeps the memory allocation alive.
    ///
    /// Host integrations that expose the raw memory outside Rust can retain
    /// this value until their external view is finalized. Backends without a
    /// separately owned stable allocation may keep the default `None`.
    /// When returning `Some`, the allocation and address reported by
    /// [`Self::memory_as_ptr`] and [`Self::memory_as_mut_ptr`] must remain valid
    /// until every clone of the owner has been dropped.
    fn memory_owner(&self) -> Option<Arc<dyn Any + Send + Sync>> {
        None
    }
    fn runtime_event_buffer_as_ptr(&self) -> (*const u8, usize);
    fn runtime_event_buffer(&self) -> Option<Arc<RuntimeEventBuffer>> {
        None
    }
    /// Read the producer sequence without taking ownership of the event
    /// buffer. Backends exposing only raw storage leave this to the host.
    fn runtime_event_sequence(&self) -> Option<u64> {
        self.runtime_event_buffer()
            .map(|buffer| buffer.load_atomic_u64(0, std::sync::atomic::Ordering::Acquire))
    }
    fn set_comb_capture_event_enabled(&mut self, _active_sites: &[bool]) {}
    /// Which runtime event sites are enabled for combinational capture, by
    /// the host before an evaluation or by the evaluation for observers
    /// whose inputs it changed. Empty for a backend without capture.
    fn comb_capture_event_enabled(&self) -> Vec<bool> {
        Vec::new()
    }
    fn stable_region_size(&self) -> usize;
    fn layout(&self) -> &MemoryLayout;
    /// The heap that handle slots in this backend's state refer to.
    fn heap(&self) -> &celox_heap::Heap;
    /// The heap, for changes made while no compiled code runs.
    fn heap_mut(&mut self) -> &mut celox_heap::Heap;

    /// A direct tier can publish a scheduler after execution has started.
    /// Its addresses refer to the original, stable simulation image.
    fn published_schedule(&self) -> Option<&celox_design::schedule::ScheduleModel<AbsoluteAddr>> {
        None
    }

    /// Whether a compiled scheduler's unit runs time slots for less than
    /// the runtime's loop does. An interpreter executes the unit slower
    /// than the loop's native bookkeeping.
    fn runs_compiled_scheduler(&self) -> bool {
        true
    }

    /// Maximum slots in one native call before returning to a backend safe point.
    fn compiled_scheduler_budget(&self) -> u64 {
        u64::MAX
    }

    /// Credit slots from a successful compiled scheduler invocation, including
    /// a native entry prepared for synchronous host callbacks.
    fn account_compiled_slots(&mut self, _count: u64) {}

    /// Export serialized offline AOT PGO profile bytes (`CELOXPGO` container)
    /// when the backend was compiled in `--pgo-profile-generate` mode.
    fn pgo_profile_bytes(&self) -> Option<Vec<u8>> {
        None
    }

    /// Whether the code now running has the generated derived-edge units
    /// (`RuntimeSchema::derived_edges`); otherwise a host walks the
    /// derived-tick plans.
    fn runs_derived_edge_units(&self) -> bool {
        true
    }

    /// A host is about to run a derived edge: a backend that compiles the
    /// derived-edge units on demand starts doing so.
    fn request_derived_edge_units(&mut self) {}

    // ── event enumeration ───────────────────────────────────────
    fn id_to_addr_slice(&self) -> &[AbsoluteAddr];
    fn id_to_event_slice(&self) -> &[Self::Event];
    fn num_events(&self) -> usize;

    // ── trigger bits (for Simulation edge detection) ────────────
    fn clear_triggered_bits(&mut self);
    fn mark_triggered_bit(&mut self, id: usize);
    fn get_triggered_bits(&self) -> bit_set::BitSet;

    /// Opt into generated write notifications only while no raw mutable view
    /// has escaped. The default keeps other backend implementations correct.
    fn vcd_tracking_enabled(&self) -> bool {
        false
    }

    /// Consume waveform activity independently of clock trigger processing.
    /// Returns false when full scanning is required (including raw host views).
    fn take_vcd_activity(&mut self, groups: &mut Vec<usize>) -> bool {
        groups.clear();
        if !self.vcd_tracking_enabled() {
            return false;
        }
        let Some(trace) = self.layout().trace.as_ref() else {
            return false;
        };
        let (ptr, size) = self.memory_as_ptr();
        // SAFETY: &mut self excludes execution/host access during consumption;
        // the backend memory contract exposes this same writable state image.
        let memory = unsafe { std::slice::from_raw_parts_mut(ptr.cast_mut(), size) };
        trace.take(memory, groups);
        true
    }

    /// Called by host setters, which share the generated-store notification ABI.
    fn mark_vcd_signal(&mut self, signal: SignalSlot) {
        let len = signal.array_layout.map_or_else(
            || celox_state_layout::get_byte_size(signal.width),
            |array| array.element_count * array.element_stride,
        );
        self.mark_vcd_range(signal.offset, len);
    }

    /// Mark the bytes `offset..offset + len` of the state image as written,
    /// for the next VCD dump and the settle partitions reading them, as
    /// writing the signals they hold does.
    fn mark_vcd_range(&mut self, offset: usize, len: usize) {
        if let Some(trace) = self.layout().trace.as_ref() {
            let (ptr, _) = self.memory_as_ptr();
            // SAFETY: layout homes and metadata fit in the writable state image.
            unsafe {
                trace.mark_range(ptr.cast_mut(), offset, len);
            }
        }
        self.mark_settle_range(offset, len);
    }
}

#[cfg(test)]
mod tests {
    use super::triggered_bits_from_bytes;

    #[test]
    fn triggered_bits_follow_the_bytes_least_significant_bit_first() {
        let mut bytes = vec![0u8; 11];
        bytes[0] = 0b101;
        bytes[7] = 0x80;
        bytes[10] = 0x01;
        let bits: Vec<_> = triggered_bits_from_bytes(&bytes).iter().collect();
        assert_eq!(bits, [0, 2, 63, 80]);
        assert!(triggered_bits_from_bytes(&[0; 65]).is_empty());
        assert!(triggered_bits_from_bytes(&[]).is_empty());
    }
}
