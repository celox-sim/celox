//! Tier 3 lazy parallel JIT, Online PGO profiler, and Compiled Scheduler
//! parallel dispatch trampolines for [`super::backend::NativeBackend`].
//!
//! Instead of compiling every lane-partitioned kernel upfront during Tier 1/2
//! compilation, a [`Tier3ParallelSource`] can be attached to
//! [`super::backend::SharedNativeCode`]. At runtime, [`ParallelDispatchState`]
//! profiles sequential kernel durations, selects an effective lane count
//! `L <= max_lanes` only for kernels heavy enough to amortize synchronization,
//! compiles them asynchronously on a background worker thread, and installs
//! them into both direct backend calls and the compiled scheduler's extern
//! dispatch table without recompiling the scheduler.

use std::sync::Arc;
use std::sync::mpsc;
use std::thread::JoinHandle;
use std::time::Instant;

use celox_runtime::parallel::{KernelSelection, LanePool};

use super::backend::{NativeSimFunc, SharedNativeCode};
use super::lanes::{DynamicLaneKernel, NativeLaneKernel, NativeTaskRunner};
use crate::SimulatorOptions;
use crate::backend::compile_cancel::CompileCancel;
use crate::backend::lanes::{LaneKernelKind, LaneKernelSlot, LaneSelectors};
use crate::ir::LaidOutProgram;

/// Warmup sequential calls before sampling execution duration for Tier 3.
const TIER3_WARMUP_CALLS: u32 = 16;
/// Number of timed sequential samples used to estimate median cycle cost.
const TIER3_SAMPLE_COUNT: usize = 16;
/// Default minimum sequential duration (nanoseconds) required to trigger Tier 3
/// parallel compilation. Below ~1.5 us, cross-core synchronization cannot beat
/// sequential execution.
pub(crate) const DEFAULT_TIER3_TRIGGER_MIN_NS: u64 = 1_500;
/// Target work per lane (nanoseconds) used to auto-select `2..=max_lanes`.
const TARGET_PER_LANE_NS: u64 = 1_000;
/// Calls before a cold sequential slot is re-sampled in case workload phase shifts.
const COLD_RECHECK_CALLS: u64 = 1 << 18;

/// Maximum number of distinct event IDs backed by static compiled-scheduler
/// parallel trampolines.
pub(super) const MAX_PARALLEL_EVENT_TRAMPOLINES: usize = 64;

/// Immutable inputs retained by [`SharedNativeCode`] to compile hot kernels
/// lazily for Tier 3 parallel execution.
pub(crate) struct Tier3ParallelSource {
    pub(crate) program: Arc<LaidOutProgram>,
    pub(crate) options: SimulatorOptions,
    pub(crate) max_lanes: u32,
    pub(crate) trigger_min_ns: Option<u64>,
}

/// Deterministic diagnostics for Tier 3 lazy parallel JIT and compiled
/// scheduler parallel dispatch.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Tier3ParallelStats {
    pub compiles_requested: u64,
    pub compiles_succeeded: u64,
    pub compiles_declined: u64,
    pub cold_skips: u64,
    pub scheduler_parallel_dispatches: u64,
    pub last_effective_lanes: u32,
}

#[derive(Debug, Clone)]
enum Tier3SlotState {
    Warmup { calls: u32 },
    Sampling { samples: Vec<u64> },
    Cold { remaining: u64 },
    Compiling,
    Ready,
    Declined,
}

impl Default for Tier3SlotState {
    fn default() -> Self {
        Self::Warmup { calls: 0 }
    }
}

struct Tier3Request {
    slot: LaneKernelSlot,
    kind: LaneKernelKind,
    target_lanes: u32,
    min_arena_floor: usize,
    pgo_weights: Option<Vec<u64>>,
}

struct Tier3Completed {
    slot: LaneKernelSlot,
    kernel: Option<DynamicLaneKernel>,
}

/// Choose an effective lane count `2..=max_lanes` from the measured sequential
/// median duration so small/medium workloads are not oversharded across too
/// many threads, while preferring even divisors of `max_lanes` (e.g. 2, 4, 8)
/// so symmetric multi-core designs balance evenly across lanes.
pub(crate) fn select_effective_lanes(seq_median_ns: u64, max_lanes: u32) -> u32 {
    let max_lanes = max_lanes.max(1);
    if max_lanes <= 2 {
        return max_lanes;
    }
    let raw = (seq_median_ns / TARGET_PER_LANE_NS).clamp(2, u64::from(max_lanes)) as u32;
    if max_lanes.is_multiple_of(raw) {
        return raw;
    }
    // Round up to the nearest divisor of `max_lanes` (for example, raw=3 with
    // max_lanes=4 or 8 rounds to 4 so 16/32-core designs split cleanly).
    for candidate in raw..=max_lanes {
        if max_lanes.is_multiple_of(candidate) {
            return candidate;
        }
    }
    raw.min(max_lanes)
}

/// Per-simulator-instance parallel execution and Tier 3 JIT controller.
///
/// Owned behind a `Box` inside [`super::backend::NativeBackend`] so its
/// address remains stable for compiled-scheduler trampolines stored in the
/// private [`crate::dpi::ExternFunctionTable`].
pub(super) struct ParallelDispatchState {
    pub(super) compiled: Arc<SharedNativeCode>,
    pub(super) lane_pool: Option<LanePool>,
    pub(super) lane_selectors: LaneSelectors,
    /// Private extern function table installed when compiled-scheduler slots
    /// dispatch through this state.
    pub(super) extern_functions: Option<crate::dpi::ExternFunctionTable>,
    /// Current allocated byte length of the owning `NativeBackend`'s state
    /// image (usable immediately even during trampoline calls).
    pub(super) available_state_bytes: usize,
    /// Current capacity in bytes of the owning `NativeBackend`'s state image
    /// (zero-copy growable at host call boundaries).
    pub(super) capacity_state_bytes: usize,

    tier3_cancel: CompileCancel,
    tier3_requests: Option<mpsc::Sender<Tier3Request>>,
    tier3_completed: Option<mpsc::Receiver<Tier3Completed>>,
    tier3_worker: Option<JoinHandle<()>>,
    tier3_comb: Tier3SlotState,
    tier3_events: Vec<Tier3SlotState>,
    tier3_fused: Vec<Tier3SlotState>,

    pub(super) dynamic_comb: Option<Arc<DynamicLaneKernel>>,
    pub(super) dynamic_events: Vec<Option<Arc<DynamicLaneKernel>>>,
    pub(super) dynamic_fused: Vec<Option<Arc<DynamicLaneKernel>>>,
    /// Tier 3 kernels that finished compiling during a trampoline call and
    /// require the host to grow `memory` within capacity before activation.
    pending_memory: Vec<Tier3Completed>,
    pub(super) stats: Tier3ParallelStats,
}

impl ParallelDispatchState {
    pub(super) fn new(
        compiled: Arc<SharedNativeCode>,
        available_state_bytes: usize,
        capacity_state_bytes: usize,
    ) -> Self {
        let events = compiled.event_count();
        Self {
            compiled,
            lane_pool: None,
            lane_selectors: LaneSelectors::default(),
            extern_functions: None,
            available_state_bytes,
            capacity_state_bytes,
            tier3_cancel: CompileCancel::new(),
            tier3_requests: None,
            tier3_completed: None,
            tier3_worker: None,
            tier3_comb: Tier3SlotState::default(),
            tier3_events: vec![Tier3SlotState::default(); events],
            tier3_fused: vec![Tier3SlotState::default(); events],
            dynamic_comb: None,
            dynamic_events: vec![None; events],
            dynamic_fused: vec![None; events],
            pending_memory: Vec::new(),
            stats: Tier3ParallelStats::default(),
        }
    }

    pub(super) fn update_code(
        &mut self,
        compiled: Arc<SharedNativeCode>,
        available_state_bytes: usize,
        capacity_state_bytes: usize,
    ) {
        self.stop_tier3_worker();
        let events = compiled.event_count();
        self.compiled = compiled;
        self.available_state_bytes = available_state_bytes;
        self.capacity_state_bytes = capacity_state_bytes;
        self.tier3_cancel = CompileCancel::new();
        self.tier3_comb = Tier3SlotState::default();
        self.tier3_events = vec![Tier3SlotState::default(); events];
        self.tier3_fused = vec![Tier3SlotState::default(); events];
        self.dynamic_comb = None;
        self.dynamic_events = vec![None; events];
        self.dynamic_fused = vec![None; events];
        self.pending_memory.clear();
        self.lane_selectors = LaneSelectors::default();
    }

    pub(super) fn stop_tier3_worker(&mut self) {
        self.tier3_cancel.cancel();
        self.tier3_requests = None;
        self.tier3_completed = None;
        if let Some(worker) = self.tier3_worker.take() {
            let _ = worker.join();
        }
    }

    /// Largest `required_state_size` needed by any Tier 3 kernel waiting for
    /// the host to expand `memory` within its reserved capacity.
    pub(super) fn pending_required_state_bytes(&mut self) -> Option<usize> {
        self.drain_tier3_completed();
        self.pending_memory
            .iter()
            .filter_map(|item| item.kernel.as_ref().map(|k| k.required_state_size))
            .filter(|&req| req > self.available_state_bytes && req <= self.capacity_state_bytes)
            .max()
    }

    /// Inform the dispatcher after the host expanded `memory` within capacity
    /// and activate any parked Tier 3 kernels that now fit.
    pub(super) fn note_memory_grown(&mut self, available_bytes: usize, capacity_bytes: usize) {
        self.available_state_bytes = available_bytes;
        self.capacity_state_bytes = capacity_bytes;
        let parked = std::mem::take(&mut self.pending_memory);
        for item in parked {
            self.install_tier3_result(item);
        }
    }

    pub(super) fn has_tier3_source(&self) -> bool {
        self.compiled.tier3_parallel().is_some()
    }

    /// Maximum consecutive ticks that may run in a native sequential tick loop
    /// while Tier 3 is active on `slot`. Returns `None` while the Online PGO
    /// profiler is actively warming up or sampling individual cycles.
    pub(super) fn tier3_sequential_batch_budget(&self, slot: LaneKernelSlot) -> Option<u64> {
        let state = match slot {
            LaneKernelSlot::Comb => &self.tier3_comb,
            LaneKernelSlot::Event(id) => self.tier3_events.get(id)?,
            LaneKernelSlot::Fused(id) => self.tier3_fused.get(id)?,
        };
        match *state {
            Tier3SlotState::Warmup { .. } | Tier3SlotState::Sampling { .. } => None,
            Tier3SlotState::Cold { remaining } => Some(remaining.max(1)),
            Tier3SlotState::Compiling | Tier3SlotState::Declined | Tier3SlotState::Ready => {
                Some(u64::MAX)
            }
        }
    }

    /// Account for `calls` sequential ticks executed inside a native batch loop
    /// for a slot in the `Cold` state.
    pub(super) fn advance_tier3_cold(&mut self, slot: LaneKernelSlot, calls: u64) {
        if let Tier3SlotState::Cold { remaining } = self.slot_state_mut(slot) {
            *remaining = remaining.saturating_sub(calls);
            if *remaining == 0 {
                self.set_slot_state(
                    slot,
                    Tier3SlotState::Sampling {
                        samples: Vec::with_capacity(TIER3_SAMPLE_COUNT),
                    },
                );
            }
        }
    }

    /// Poll completed Tier 3 background compilations without blocking.
    pub(super) fn drain_tier3_completed(&mut self) {
        let mut ready = Vec::new();
        if let Some(rx) = &self.tier3_completed {
            while let Ok(item) = rx.try_recv() {
                ready.push(item);
            }
        }
        for item in ready {
            self.install_tier3_result(item);
        }
    }

    fn install_tier3_result(&mut self, item: Tier3Completed) {
        let Some(kernel) = item.kernel else {
            self.set_slot_state(item.slot, Tier3SlotState::Declined);
            self.stats.compiles_declined += 1;
            return;
        };
        if kernel.required_state_size > self.capacity_state_bytes {
            tracing::warn!(
                slot = ?item.slot,
                required = kernel.required_state_size,
                capacity = self.capacity_state_bytes,
                "tier3 parallel kernel exceeds reserved state capacity; keeping sequential"
            );
            self.set_slot_state(item.slot, Tier3SlotState::Declined);
            self.stats.compiles_declined += 1;
            return;
        }
        if kernel.required_state_size > self.available_state_bytes {
            // Park until the next host boundary expands `memory` within capacity.
            self.pending_memory.push(Tier3Completed {
                slot: item.slot,
                kernel: Some(kernel),
            });
            return;
        }
        let lanes = kernel.lanes;
        let kernel = Arc::new(kernel);
        match item.slot {
            LaneKernelSlot::Comb => self.dynamic_comb = Some(kernel),
            LaneKernelSlot::Event(id) => {
                if self.dynamic_events.len() <= id {
                    self.dynamic_events.resize_with(id + 1, || None);
                }
                self.dynamic_events[id] = Some(kernel);
            }
            LaneKernelSlot::Fused(id) => {
                if self.dynamic_fused.len() <= id {
                    self.dynamic_fused.resize_with(id + 1, || None);
                }
                self.dynamic_fused[id] = Some(kernel);
            }
        }
        self.set_slot_state(item.slot, Tier3SlotState::Ready);
        self.stats.compiles_succeeded += 1;
        self.stats.last_effective_lanes = lanes;
        tracing::debug!(
            slot = ?item.slot,
            lanes,
            "tier3 parallel JIT activated kernel"
        );
    }

    fn slot_state_mut(&mut self, slot: LaneKernelSlot) -> &mut Tier3SlotState {
        match slot {
            LaneKernelSlot::Comb => &mut self.tier3_comb,
            LaneKernelSlot::Event(id) => {
                if self.tier3_events.len() <= id {
                    self.tier3_events
                        .resize_with(id + 1, Tier3SlotState::default);
                }
                &mut self.tier3_events[id]
            }
            LaneKernelSlot::Fused(id) => {
                if self.tier3_fused.len() <= id {
                    self.tier3_fused
                        .resize_with(id + 1, Tier3SlotState::default);
                }
                &mut self.tier3_fused[id]
            }
        }
    }

    fn set_slot_state(&mut self, slot: LaneKernelSlot, state: Tier3SlotState) {
        *self.slot_state_mut(slot) = state;
    }

    /// Observe one sequential invocation of `slot` for Online PGO and
    /// asynchronously request Tier 3 compilation when the slot is hot and
    /// heavy enough to benefit from parallel lanes.
    pub(super) fn observe_sequential<R>(
        &mut self,
        slot: LaneKernelSlot,
        kind: LaneKernelKind,
        state_ptr: *const u8,
        run_seq: impl FnOnce() -> R,
    ) -> R {
        if self.tier3_completed.is_some() {
            self.drain_tier3_completed();
        }
        if self.compiled.tier3_parallel().is_none() {
            return run_seq();
        }
        let force_parallel = self.compiled.kernel_selection() == KernelSelection::Parallel;
        let should_time = match self.slot_state_mut(slot) {
            Tier3SlotState::Warmup { calls } => {
                if force_parallel {
                    true
                } else {
                    *calls += 1;
                    if *calls >= TIER3_WARMUP_CALLS {
                        self.set_slot_state(
                            slot,
                            Tier3SlotState::Sampling {
                                samples: Vec::with_capacity(TIER3_SAMPLE_COUNT),
                            },
                        );
                    }
                    false
                }
            }
            Tier3SlotState::Sampling { .. } => true,
            Tier3SlotState::Cold { remaining } => {
                *remaining = remaining.saturating_sub(1);
                if *remaining == 0 {
                    self.set_slot_state(
                        slot,
                        Tier3SlotState::Sampling {
                            samples: Vec::with_capacity(TIER3_SAMPLE_COUNT),
                        },
                    );
                }
                false
            }
            Tier3SlotState::Compiling | Tier3SlotState::Ready | Tier3SlotState::Declined => false,
        };

        if !should_time {
            return run_seq();
        }
        let Some(source) = self.compiled.tier3_parallel().cloned() else {
            return run_seq();
        };
        let start = Instant::now();
        let result = run_seq();
        let elapsed_ns = u64::try_from(start.elapsed().as_nanos()).unwrap_or(u64::MAX);

        if force_parallel {
            let weights = self.sample_settle_pgo_weights(kind, state_ptr);
            self.request_tier3(&source, slot, kind, source.max_lanes, weights);
            return result;
        }

        let trigger = {
            let Tier3SlotState::Sampling { samples } = self.slot_state_mut(slot) else {
                return result;
            };
            samples.push(elapsed_ns);
            if samples.len() < TIER3_SAMPLE_COUNT {
                None
            } else {
                samples.sort_unstable();
                Some(samples[samples.len() / 2])
            }
        };
        if let Some(median_ns) = trigger {
            let threshold = source
                .trigger_min_ns
                .unwrap_or(DEFAULT_TIER3_TRIGGER_MIN_NS);
            if median_ns >= threshold {
                let target_lanes = select_effective_lanes(median_ns, source.max_lanes);
                let weights = self.sample_settle_pgo_weights(kind, state_ptr);
                self.request_tier3(&source, slot, kind, target_lanes, weights);
            } else {
                self.set_slot_state(
                    slot,
                    Tier3SlotState::Cold {
                        remaining: COLD_RECHECK_CALLS,
                    },
                );
                self.stats.cold_skips += 1;
                tracing::debug!(
                    slot = ?slot,
                    median_ns,
                    threshold,
                    "tier3 parallel JIT skipped cold/fast kernel"
                );
            }
        }
        result
    }

    /// Sample live activity counts from partitioned settle profiling counters
    /// in `state_ptr` when available.
    fn sample_settle_pgo_weights(
        &self,
        kind: LaneKernelKind,
        state_ptr: *const u8,
    ) -> Option<Vec<u64>> {
        if !matches!(kind, LaneKernelKind::Comb | LaneKernelKind::Fused(_)) || state_ptr.is_null() {
            return None;
        }
        let settle = self.compiled.layout().settle.as_ref()?;
        if !settle.profile || settle.partitions == 0 {
            return None;
        }
        // SAFETY: `state_ptr` points to the live state image of length
        // `self.available_state_bytes`.
        let memory = unsafe { std::slice::from_raw_parts(state_ptr, self.available_state_bytes) };
        let profile = settle.profile(memory)?;
        profile
            .runs
            .iter()
            .any(|&runs| runs > 0)
            .then_some(profile.runs)
    }

    fn request_tier3(
        &mut self,
        source: &Arc<Tier3ParallelSource>,
        slot: LaneKernelSlot,
        kind: LaneKernelKind,
        target_lanes: u32,
        pgo_weights: Option<Vec<u64>>,
    ) {
        if self.tier3_requests.is_none() {
            let (tx, rx) = mpsc::channel::<Tier3Request>();
            let (done_tx, done_rx) = mpsc::channel::<Tier3Completed>();
            let worker_source = Arc::clone(source);
            let cancel = self.tier3_cancel.clone();
            match celox_frontend_core::tasks::compiler_thread()
                .name("celox-jit-parallel-t3".to_string())
                .spawn(move || {
                    #[cfg(target_os = "linux")]
                    unsafe {
                        let thread = libc::syscall(libc::SYS_gettid) as libc::id_t;
                        libc::setpriority(libc::PRIO_PROCESS, thread, 10);
                    }
                    while let Ok(request) = rx.recv() {
                        if cancel.is_cancelled() {
                            break;
                        }
                        let compiled = super::lanes::compile_single_lane_kernel(
                            &worker_source.program,
                            &worker_source.options,
                            request.kind,
                            request.target_lanes,
                            request.min_arena_floor,
                            request.pgo_weights.as_deref(),
                            &cancel,
                        )
                        .unwrap_or_else(|error| {
                            tracing::warn!(
                                slot = ?request.slot,
                                %error,
                                "tier3 parallel compilation failed; keeping sequential"
                            );
                            None
                        });
                        if cancel.is_cancelled() {
                            break;
                        }
                        if done_tx
                            .send(Tier3Completed {
                                slot: request.slot,
                                kernel: compiled,
                            })
                            .is_err()
                        {
                            break;
                        }
                    }
                }) {
                Ok(handle) => {
                    self.tier3_worker = Some(handle);
                    self.tier3_requests = Some(tx);
                    self.tier3_completed = Some(done_rx);
                }
                Err(error) => {
                    tracing::warn!("failed to spawn tier3 parallel worker: {error}");
                    self.set_slot_state(slot, Tier3SlotState::Declined);
                    self.stats.compiles_declined += 1;
                    return;
                }
            }
        }
        let min_arena_floor = self.compiled.native_memory_size;
        let request = Tier3Request {
            slot,
            kind,
            target_lanes: target_lanes.clamp(2, source.max_lanes),
            min_arena_floor,
            pgo_weights,
        };
        if let Some(tx) = &self.tier3_requests
            && tx.send(request).is_ok()
        {
            self.set_slot_state(slot, Tier3SlotState::Compiling);
            self.stats.compiles_requested += 1;
        } else {
            self.set_slot_state(slot, Tier3SlotState::Declined);
            self.stats.compiles_declined += 1;
        }
    }

    /// Execute one lane kernel against raw `state` and return its generated
    /// status code (`0` on success).
    pub(super) fn run_lane_kernel_raw(
        &mut self,
        state: *mut u8,
        lanes: u32,
        kernel: &NativeLaneKernel,
    ) -> i64 {
        if self
            .lane_pool
            .as_ref()
            .is_none_or(|pool| pool.lanes() < lanes)
        {
            match LanePool::new(lanes) {
                Ok(pool) => self.lane_pool = Some(pool),
                Err(error) => {
                    tracing::warn!("lane workers unavailable, running sequentially: {error}");
                }
            }
        }
        let runner = NativeTaskRunner {
            memory: state,
            functions: &kernel.functions,
        };
        let result = match &mut self.lane_pool {
            Some(pool) => pool.run(&kernel.schedule, &runner),
            None => kernel.schedule.run_sequential(&runner),
        };
        match result {
            Ok(()) => 0,
            Err(failure) => failure.code,
        }
    }

    /// Execute combinational settle when invoked from inside the compiled
    /// scheduler's extern dispatch table.
    pub(super) fn run_comb_trampoline(&mut self, state: *mut u8) -> i64 {
        if self.tier3_completed.is_some() {
            self.drain_tier3_completed();
        }
        let comb_func = self.compiled.comb_func();
        let selection = self.compiled.kernel_selection();
        if let Some(dynamic) = self.dynamic_comb.clone() {
            let compiled = Arc::clone(&self.compiled);
            return crate::backend::lanes::run_selected(
                self,
                |dispatch| &mut dispatch.lane_selectors,
                LaneKernelSlot::Comb,
                selection,
                |dispatch| {
                    dispatch.stats.scheduler_parallel_dispatches += 1;
                    let code = dispatch.run_lane_kernel_raw(state, dynamic.lanes, &dynamic.kernel);
                    compiled.mark_parallel_state_dirty(state, false);
                    code
                },
                |_| unsafe { comb_func(state) },
            );
        }
        if self
            .compiled
            .lane_kernels()
            .is_some_and(|kernels| kernels.comb.is_some())
        {
            let compiled = Arc::clone(&self.compiled);
            let kernels = compiled.lane_kernels().expect("checked");
            let kernel = kernels.comb.as_ref().expect("checked");
            return crate::backend::lanes::run_selected(
                self,
                |dispatch| &mut dispatch.lane_selectors,
                LaneKernelSlot::Comb,
                selection,
                |dispatch| {
                    dispatch.stats.scheduler_parallel_dispatches += 1;
                    let code = dispatch.run_lane_kernel_raw(state, kernels.lanes, kernel);
                    compiled.mark_parallel_state_dirty(state, false);
                    code
                },
                |_| unsafe { comb_func(state) },
            );
        }
        self.observe_sequential(
            LaneKernelSlot::Comb,
            LaneKernelKind::Comb,
            state,
            || unsafe { comb_func(state) },
        )
    }

    /// Execute single-domain FF `eval_apply` when invoked from inside the
    /// compiled scheduler's extern dispatch table.
    pub(super) fn run_event_trampoline(&mut self, event_id: usize, state: *mut u8) -> i64 {
        if self.tier3_completed.is_some() {
            self.drain_tier3_completed();
        }
        let Some(event) = self.compiled.event_by_id(event_id) else {
            return i64::MIN;
        };
        let selection = self.compiled.kernel_selection();
        if let Some(dynamic) = self
            .dynamic_events
            .get(event_id)
            .and_then(Option::as_ref)
            .cloned()
        {
            let compiled = Arc::clone(&self.compiled);
            return crate::backend::lanes::run_selected(
                self,
                |dispatch| &mut dispatch.lane_selectors,
                LaneKernelSlot::Event(event_id),
                selection,
                |dispatch| {
                    dispatch.stats.scheduler_parallel_dispatches += 1;
                    let code = dispatch.run_lane_kernel_raw(state, dynamic.lanes, &dynamic.kernel);
                    compiled.mark_parallel_state_dirty(state, true);
                    code
                },
                |_| unsafe { (event.func)(state) },
            );
        }
        if self
            .compiled
            .lane_kernels()
            .is_some_and(|kernels| kernels.events.get(event_id).is_some_and(Option::is_some))
        {
            let compiled = Arc::clone(&self.compiled);
            let kernels = compiled.lane_kernels().expect("checked");
            let kernel = kernels.events[event_id].as_ref().expect("checked");
            return crate::backend::lanes::run_selected(
                self,
                |dispatch| &mut dispatch.lane_selectors,
                LaneKernelSlot::Event(event_id),
                selection,
                |dispatch| {
                    dispatch.stats.scheduler_parallel_dispatches += 1;
                    let code = dispatch.run_lane_kernel_raw(state, kernels.lanes, kernel);
                    compiled.mark_parallel_state_dirty(state, true);
                    code
                },
                |_| unsafe { (event.func)(state) },
            );
        }
        self.observe_sequential(
            LaneKernelSlot::Event(event_id),
            LaneKernelKind::Event(event.addr),
            state,
            || unsafe { (event.func)(state) },
        )
    }

    /// Build and bind a private extern function table for compiled-scheduler
    /// parallel dispatch when either eager lane kernels or Tier 3 lazy
    /// parallelization can handle at least one scheduler slot.
    pub(super) fn install_private_table(&mut self) -> Option<*const usize> {
        let compiled = Arc::clone(&self.compiled);
        if compiled.layout().settle_check() {
            self.extern_functions = None;
            return None;
        }
        let has_tier3 = compiled.tier3_parallel().is_some();
        let has_eager_comb = compiled
            .lane_kernels()
            .is_some_and(|kernels| kernels.comb.is_some());
        let comb_slots = compiled.comb_dispatch_slots();
        let event_slots = compiled.event_dispatch_slots();

        let wants_comb = !comb_slots.is_empty() && (has_eager_comb || has_tier3);
        let wants_any_event = event_slots.iter().any(|&(event_id, _)| {
            event_id < MAX_PARALLEL_EVENT_TRAMPOLINES
                && (has_tier3
                    || compiled.lane_kernels().is_some_and(|kernels| {
                        kernels.events.get(event_id).is_some_and(Option::is_some)
                    }))
        });
        if !wants_comb && !wants_any_event {
            self.extern_functions = None;
            return None;
        }

        let table = compiled.extern_functions().clone_private();
        table.set_parallel_context(std::ptr::from_mut(self) as usize);
        if wants_comb {
            for &slot in comb_slots {
                table.set_slot(slot, parallel_comb_trampoline as *const () as usize);
            }
        }
        if wants_any_event {
            for &(event_id, slot) in event_slots {
                if event_id < MAX_PARALLEL_EVENT_TRAMPOLINES
                    && (has_tier3
                        || compiled.lane_kernels().is_some_and(|kernels| {
                            kernels.events.get(event_id).is_some_and(Option::is_some)
                        }))
                {
                    table.set_slot(slot, PARALLEL_EVENT_TRAMPOLINES[event_id] as usize);
                }
            }
        }
        let ptr = table.as_ptr();
        self.extern_functions = Some(table);
        Some(ptr)
    }

    /// Wait for any in-flight Tier 3 compilation to finish (test helper).
    #[cfg(test)]
    pub(super) fn wait_for_tier3_for_test(&mut self) {
        self.tier3_requests = None;
        if let Some(worker) = self.tier3_worker.take() {
            let _ = worker.join();
        }
        self.drain_tier3_completed();
    }
}

impl Drop for ParallelDispatchState {
    fn drop(&mut self) {
        self.stop_tier3_worker();
    }
}

#[cfg(all(target_arch = "x86_64", not(feature = "arm64-codegen")))]
unsafe extern "sysv64" fn parallel_comb_trampoline(state: *mut u8) -> i64 {
    // SAFETY: installed only while the owning `ParallelDispatchState` is live
    // and exclusively invoked on the simulation thread.
    let ctx = unsafe { crate::dpi::ExternFunctionTable::parallel_context_from_state(state) };
    debug_assert!(
        ctx != 0,
        "parallel_comb_trampoline missing dispatch context"
    );
    let dispatch = unsafe { &mut *(ctx as *mut ParallelDispatchState) };
    dispatch.run_comb_trampoline(state)
}

#[cfg(not(all(target_arch = "x86_64", not(feature = "arm64-codegen"))))]
unsafe extern "C" fn parallel_comb_trampoline(state: *mut u8) -> i64 {
    // SAFETY: installed only while the owning `ParallelDispatchState` is live
    // and exclusively invoked on the simulation thread.
    let ctx = unsafe { crate::dpi::ExternFunctionTable::parallel_context_from_state(state) };
    debug_assert!(
        ctx != 0,
        "parallel_comb_trampoline missing dispatch context"
    );
    let dispatch = unsafe { &mut *(ctx as *mut ParallelDispatchState) };
    dispatch.run_comb_trampoline(state)
}

#[cfg(all(target_arch = "x86_64", not(feature = "arm64-codegen")))]
unsafe extern "sysv64" fn parallel_event_trampoline<const ID: usize>(state: *mut u8) -> i64 {
    // SAFETY: installed only while the owning `ParallelDispatchState` is live
    // and exclusively invoked on the simulation thread.
    let ctx = unsafe { crate::dpi::ExternFunctionTable::parallel_context_from_state(state) };
    debug_assert!(
        ctx != 0,
        "parallel_event_trampoline missing dispatch context"
    );
    let dispatch = unsafe { &mut *(ctx as *mut ParallelDispatchState) };
    dispatch.run_event_trampoline(ID, state)
}

#[cfg(not(all(target_arch = "x86_64", not(feature = "arm64-codegen"))))]
unsafe extern "C" fn parallel_event_trampoline<const ID: usize>(state: *mut u8) -> i64 {
    // SAFETY: installed only while the owning `ParallelDispatchState` is live
    // and exclusively invoked on the simulation thread.
    let ctx = unsafe { crate::dpi::ExternFunctionTable::parallel_context_from_state(state) };
    debug_assert!(
        ctx != 0,
        "parallel_event_trampoline missing dispatch context"
    );
    let dispatch = unsafe { &mut *(ctx as *mut ParallelDispatchState) };
    dispatch.run_event_trampoline(ID, state)
}

macro_rules! event_trampoline_table {
    ($($id:literal),* $(,)?) => {
        [$(parallel_event_trampoline::<$id> as NativeSimFunc),*]
    };
}

const PARALLEL_EVENT_TRAMPOLINES: [NativeSimFunc; MAX_PARALLEL_EVENT_TRAMPOLINES] = event_trampoline_table!(
    0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25,
    26, 27, 28, 29, 30, 31, 32, 33, 34, 35, 36, 37, 38, 39, 40, 41, 42, 43, 44, 45, 46, 47, 48, 49,
    50, 51, 52, 53, 54, 55, 56, 57, 58, 59, 60, 61, 62, 63
);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::native::NativeBackend;
    use crate::{ParallelPartition, SchedulerMode, SettlePartition, Simulation, Simulator};
    use celox_runtime::backend::SimBackend;

    /// Independent multi-lane Veryl design with combinational + sequential work
    /// across 4 banks so parallel partitioning cleanly splits across lanes.
    fn multi_bank_veryl(with_display: bool) -> String {
        let mut decls = String::new();
        let mut ff = String::new();
        let mut comb = String::new();
        let mut sum_terms = Vec::new();
        for i in 0..4 {
            decls.push_str(&format!(
                "    var r{i}: logic<32>;\n    var c{i}: logic<32>;\n"
            ));
            comb.push_str(&format!(
                "    assign c{i} = ((r{i} ^ 32'h1357_9bdf) + 32'h0001_000{i}) ^ (r{i} >> 3);\n"
            ));
            ff.push_str(&format!("        r{i} = c{i} + 32'h0000_000{};\n", i + 1));
            sum_terms.push(format!("c{i}"));
        }
        let disp = if with_display {
            "        if r0[3:0] == 4'd5 { $display(\"hit %0d\", r0); }\n"
        } else {
            ""
        };
        format!(
            r#"module Top (
    clk: input clock,
    rst: input reset,
    out_sum: output logic<32>,
) {{
{decls}
{comb}
    always_ff (clk, rst) {{
        if_reset {{
            r0 = 0; r1 = 1; r2 = 2; r3 = 3;
        }} else {{
{ff}{disp}        }}
    }}
    assign out_sum = {};
}}"#,
            sum_terms.join(" ^ ")
        )
    }

    #[test]
    fn select_effective_lanes_scales_with_workload_cost() {
        assert_eq!(select_effective_lanes(500, 8), 2);
        assert_eq!(select_effective_lanes(2_000, 8), 2);
        assert_eq!(select_effective_lanes(3_500, 8), 4);
        assert_eq!(select_effective_lanes(6_000, 8), 8);
        assert_eq!(select_effective_lanes(100_000, 8), 8);
        assert_eq!(select_effective_lanes(100_000, 1), 1);
    }

    #[test]
    fn phase0_and_1a_tiered_promotion_and_fused_tick_many_match_sequential() {
        let src = multi_bank_veryl(true);

        // Sequential reference.
        let mut ref_sim = Simulator::builder(&src, "Top")
            .threads(1)
            .build_native()
            .unwrap();
        let ref_clk = ref_sim.event("clk");
        let ref_rst = ref_sim.signal("rst");
        let ref_out = ref_sim.signal("out_sum");
        ref_sim.modify(|io| io.set(ref_rst, 0u8)).unwrap();
        ref_sim.tick(ref_clk).unwrap();
        ref_sim.modify(|io| io.set(ref_rst, 1u8)).unwrap();
        for _ in 0..80 {
            ref_sim.tick(ref_clk).unwrap();
        }
        let expected_out = ref_sim.get_as::<u32>(ref_out);
        let expected_events = ref_sim.drain_runtime_events();

        // Two-stage tiered promotion with 4 threads + forced parallel partitioning.
        let mut tiered = Simulator::builder(&src, "Top")
            .direct_jit(false)
            .threads(4)
            .parallel_partition(ParallelPartition::Always)
            .build_tiered()
            .unwrap();
        let clk = tiered.event("clk");
        let rst = tiered.signal("rst");
        let out = tiered.signal("out_sum");
        tiered.modify(|io| io.set(rst, 0u8)).unwrap();
        tiered.tick(clk).unwrap();
        tiered.modify(|io| io.set(rst, 1u8)).unwrap();

        // Wait until promotion completes while advancing simulation with batched ticks.
        let mut remaining = 80u64;
        while remaining > 0 {
            let step = remaining.min(16);
            let (done, res) = tiered.tick_deferred_comb_many(clk, step);
            res.unwrap();
            assert!(done > 0);
            remaining -= done;
            if !tiered.is_compiled() {
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
        }
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
        while !tiered.is_compiled() && std::time::Instant::now() < deadline {
            std::thread::sleep(std::time::Duration::from_millis(5));
            tiered.eval_comb().unwrap();
        }
        assert!(tiered.is_compiled(), "tiered parallel build must promote");
        assert!(
            tiered.promotion_error().is_none(),
            "promotion error: {:?}",
            tiered.promotion_error()
        );
        tiered.eval_comb().unwrap();
        assert_eq!(tiered.get_as::<u32>(out), expected_out);
        assert_eq!(tiered.drain_runtime_events(), expected_events);

        // Additional multi-cycle batch on the promoted parallel native tier
        // (including `$display` runtime-event early-exit!).
        let mut ref_rem = 64u64;
        while ref_rem > 0 {
            let (d, r) = ref_sim.tick_deferred_comb_many(ref_clk, ref_rem);
            r.unwrap();
            ref_rem -= d;
        }
        ref_sim.eval_comb().unwrap();
        let mut tiered_rem = 64u64;
        while tiered_rem > 0 {
            let (d, r) = tiered.tick_deferred_comb_many(clk, tiered_rem);
            r.unwrap();
            tiered_rem -= d;
        }
        tiered.eval_comb().unwrap();
        assert_eq!(tiered.get_as::<u32>(out), ref_sim.get_as::<u32>(ref_out));
        assert_eq!(
            tiered.drain_runtime_events(),
            ref_sim.drain_runtime_events()
        );
    }

    #[test]
    fn phase1b_compiled_scheduler_dispatches_parallel_kernels_and_direct_jit_stages() {
        let sv = r#"`timescale 1ns/1ns
module Top;
    logic clk = 0;
    logic [31:0] r0 = 32'd1, r1 = 32'd2, r2 = 32'd3, r3 = 32'd4;
    logic [31:0] c0, c1, c2, c3, out_sum;
    assign c0 = ((r0 ^ 32'h1111_2222) + 32'd3) ^ (r0 >> 2);
    assign c1 = ((r1 ^ 32'h3333_4444) + 32'd5) ^ (r1 >> 2);
    assign c2 = ((r2 ^ 32'h5555_6666) + 32'd7) ^ (r2 >> 2);
    assign c3 = ((r3 ^ 32'h7777_8888) + 32'd9) ^ (r3 >> 2);
    assign out_sum = c0 ^ c1 ^ c2 ^ c3;
    always @(posedge clk) begin
        r0 <= c0 + 32'd1;
        r1 <= c1 + 32'd2;
        r2 <= c2 + 32'd3;
        r3 <= c3 + 32'd4;
    end
    initial begin
        repeat (40) begin
            #5 clk = 1;
            #5 clk = 0;
        end
        $finish;
    end
endmodule"#;

        let mut seq = Simulation::from_sv_sources(
            vec![(sv, std::path::Path::new("parallel-sched.sv"))],
            "Top",
        )
        .threads(1)
        .scheduler_mode(SchedulerMode::Compiled)
        .build_native()
        .unwrap();
        seq.run_until(500).unwrap();
        let expected = seq.get(seq.signal("out_sum"));

        // Compiled scheduler with eager parallel kernels.
        let mut par = Simulation::from_sv_sources(
            vec![(sv, std::path::Path::new("parallel-sched.sv"))],
            "Top",
        )
        .threads(4)
        .parallel_partition(ParallelPartition::Always)
        .scheduler_mode(SchedulerMode::Compiled)
        .build_native()
        .unwrap();
        par.run_until(500).unwrap();
        assert_eq!(par.get(par.signal("out_sum")), expected);
        assert!(par.scheduler_stats().compiled_slots > 0);
        let stats = par.simulator.backend.tier3_parallel_stats();
        assert!(
            stats.scheduler_parallel_dispatches > 0,
            "compiled scheduler must dispatch parallel comb/event kernels: {stats:?}"
        );

        // Staged Direct JIT run with threads(4) must succeed and match bit-for-bit.
        let mut staged = Simulation::from_sv_sources(
            vec![(sv, std::path::Path::new("parallel-sched-staged.sv"))],
            "Top",
        )
        .threads(4)
        .build_tiered_run()
        .unwrap();
        staged.run_until(500).unwrap();
        assert_eq!(staged.get(staged.signal("out_sum")), expected);
    }

    #[test]
    fn phase2_tier3_skips_cold_kernels_and_activates_hot_kernels() {
        let src = multi_bank_veryl(false);

        // 1. Fast/cold design with high threshold skips Tier 3 completely.
        let (laid_out, ..) = crate::SimulatorBuilder::<Simulator>::new(&src, "Top")
            .threads(4)
            .parallel_partition(ParallelPartition::Always)
            .into_laid_out_program(crate::MemoryLayoutMode::ElementStrided, true, true)
            .unwrap();
        let laid_out = Arc::new(laid_out);
        let mut seq_opts = SimulatorOptions {
            compile_lane_kernels: false,
            ..Default::default()
        };
        seq_opts.optimize_options.set_parallel_lanes(4);
        let image = NativeBackend::compile_image(&laid_out, &seq_opts).unwrap();
        let cold_shared = Arc::new(
            unsafe { SharedNativeCode::from_image(image).unwrap() }.with_tier3_parallel(Arc::new(
                Tier3ParallelSource {
                    program: Arc::clone(&laid_out),
                    options: {
                        let mut o = SimulatorOptions::default();
                        o.optimize_options.set_parallel_lanes(4);
                        o
                    },
                    max_lanes: 4,
                    // Unreachably high threshold guarantees cold classification.
                    trigger_min_ns: Some(u64::MAX / 2),
                },
            )),
        );
        let mut cold_backend = NativeBackend::from_shared(cold_shared);
        let clk_addr = cold_backend
            .id_to_addr_slice()
            .iter()
            .copied()
            .find(|addr| laid_out.runtime().design.get_path(addr).ends_with("clk"))
            .unwrap();
        let clk_ev = cold_backend.resolve_event(&clk_addr);
        for _ in 0..40 {
            cold_backend.eval_comb_apply_ff_at(clk_ev).unwrap();
        }
        let cold_stats = cold_backend.tier3_parallel_stats();
        assert!(
            cold_stats.cold_skips > 0 && cold_stats.compiles_requested == 0,
            "cold design must skip Tier 3 compilation: {cold_stats:?}"
        );

        // 2. Hot design (`trigger_min_ns = Some(0)`) triggers background Tier 3
        // compilation, activates dynamic parallel kernel, and matches sequential!
        let hot_image = NativeBackend::compile_image(&laid_out, &seq_opts).unwrap();
        let hot_shared = Arc::new(
            unsafe { SharedNativeCode::from_image(hot_image).unwrap() }.with_tier3_parallel(
                Arc::new(Tier3ParallelSource {
                    program: Arc::clone(&laid_out),
                    options: {
                        let mut o = SimulatorOptions::default();
                        o.optimize_options.set_parallel_lanes(4);
                        o
                    },
                    max_lanes: 4,
                    trigger_min_ns: Some(0),
                }),
            ),
        );
        let mut hot_backend = NativeBackend::from_shared(hot_shared);
        let hot_ev = hot_backend.resolve_event(&clk_addr);
        let mut ref_backend = NativeBackend::new(&laid_out, &seq_opts).unwrap();
        let ref_ev = ref_backend.resolve_event(&clk_addr);

        for _ in 0..40 {
            hot_backend.eval_comb_apply_ff_at(hot_ev).unwrap();
            ref_backend.eval_comb_apply_ff_at(ref_ev).unwrap();
        }
        hot_backend.wait_for_tier3_parallel_for_test();
        let hot_stats = hot_backend.tier3_parallel_stats();
        assert!(
            hot_stats.compiles_requested > 0 && hot_stats.compiles_succeeded > 0,
            "hot design must compile and activate Tier 3 parallel kernel: {hot_stats:?}"
        );

        // Continue running after Tier 3 activation (including multi-cycle batch)
        // and verify bit-exact agreement on every signal!
        for _ in 0..20 {
            hot_backend.eval_comb_apply_ff_at(hot_ev).unwrap();
            ref_backend.eval_comb_apply_ff_at(ref_ev).unwrap();
        }
        let (batch_done, batch_res) = hot_backend.eval_comb_apply_ff_many_at(hot_ev, 32);
        assert!(batch_res.is_ok());
        let mut rem = 32 - batch_done;
        while rem > 0 {
            let (d, r) = hot_backend.eval_comb_apply_ff_many_at(hot_ev, rem);
            assert!(r.is_ok());
            rem -= d;
        }
        let mut ref_rem = 32;
        while ref_rem > 0 {
            let (d, r) = ref_backend.eval_comb_apply_ff_many_at(ref_ev, ref_rem);
            assert!(r.is_ok());
            ref_rem -= d;
        }
        hot_backend.eval_comb().unwrap();
        ref_backend.eval_comb().unwrap();

        let out_addr = laid_out
            .runtime()
            .design
            .state_objects
            .keys()
            .copied()
            .find(|addr| {
                laid_out
                    .runtime()
                    .design
                    .get_path(addr)
                    .ends_with("out_sum")
            })
            .unwrap();
        let out_sig = hot_backend.resolve_signal(&out_addr);
        assert_eq!(
            hot_backend.get_as::<u32>(out_sig),
            ref_backend.get_as::<u32>(out_sig),
            "Tier 3 parallel kernel output must match sequential bit-for-bit"
        );
    }

    #[test]
    fn phase3_activity_aware_settle_coexists_with_parallel_execution() {
        let src = multi_bank_veryl(false);

        let mut seq = Simulator::builder(&src, "Top")
            .threads(1)
            .settle_partition(SettlePartition::Estimated)
            .build_native()
            .unwrap();
        let seq_clk = seq.event("clk");
        let seq_rst = seq.signal("rst");
        let seq_out = seq.signal("out_sum");

        let mut both = Simulator::builder(&src, "Top")
            .threads(4)
            .parallel_partition(ParallelPartition::Always)
            .settle_partition(SettlePartition::Always)
            .build_native()
            .unwrap();
        let both_clk = both.event("clk");
        let both_rst = both.signal("rst");
        let both_out = both.signal("out_sum");

        assert!(
            both.program().runtime_schema.settle_partitions.is_some(),
            "activity-aware settle partitions must coexist with threads(4)"
        );

        seq.modify(|io| io.set(seq_rst, 0u8)).unwrap();
        both.modify(|io| io.set(both_rst, 0u8)).unwrap();
        seq.tick(seq_clk).unwrap();
        both.tick(both_clk).unwrap();
        seq.modify(|io| io.set(seq_rst, 1u8)).unwrap();
        both.modify(|io| io.set(both_rst, 1u8)).unwrap();

        for cycle in 0..60 {
            seq.tick(seq_clk).unwrap();
            both.tick(both_clk).unwrap();
            assert_eq!(
                both.get_as::<u32>(both_out),
                seq.get_as::<u32>(seq_out),
                "mismatch at cycle {cycle}"
            );
        }
        let mut seq_rem = 40u64;
        while seq_rem > 0 {
            let (d, r) = seq.tick_deferred_comb_many(seq_clk, seq_rem);
            r.unwrap();
            seq_rem -= d;
        }
        seq.eval_comb().unwrap();
        let mut both_rem = 40u64;
        while both_rem > 0 {
            let (d, r) = both.tick_deferred_comb_many(both_clk, both_rem);
            r.unwrap();
            both_rem -= d;
        }
        both.eval_comb().unwrap();
        assert_eq!(both.get_as::<u32>(both_out), seq.get_as::<u32>(seq_out));

        // Also verify coexistence inside the compiled scheduler with SV edge waits!
        let sv = r#"`timescale 1ns/1ns
module Top;
    logic clk = 0;
    logic [31:0] r0 = 32'd1, r1 = 32'd2, r2 = 32'd3, r3 = 32'd4;
    logic [31:0] c0, c1, c2, c3, out_sum;
    int seen = 0;
    assign c0 = ((r0 ^ 32'h1111_2222) + 32'd3) ^ (r0 >> 2);
    assign c1 = ((r1 ^ 32'h3333_4444) + 32'd5) ^ (r1 >> 2);
    assign c2 = ((r2 ^ 32'h5555_6666) + 32'd7) ^ (r2 >> 2);
    assign c3 = ((r3 ^ 32'h7777_8888) + 32'd9) ^ (r3 >> 2);
    assign out_sum = c0 ^ c1 ^ c2 ^ c3;
    always @(posedge clk) begin
        r0 <= c0 + 32'd1;
        r1 <= c1 + 32'd2;
        r2 <= c2 + 32'd3;
        r3 <= c3 + 32'd4;
    end
    initial forever begin
        @(out_sum);
        seen = seen + 1;
    end
    initial begin
        repeat (30) begin
            #5 clk = 1;
            #5 clk = 0;
        end
        $finish;
    end
endmodule"#;

        let mut sv_seq = Simulation::from_sv_sources(
            vec![(sv, std::path::Path::new("settle-par-sv.sv"))],
            "Top",
        )
        .threads(1)
        .settle_partition(SettlePartition::Estimated)
        .scheduler_mode(SchedulerMode::Compiled)
        .build_native()
        .unwrap();
        sv_seq.run_until(400).unwrap();

        let mut sv_both = Simulation::from_sv_sources(
            vec![(sv, std::path::Path::new("settle-par-sv.sv"))],
            "Top",
        )
        .threads(4)
        .parallel_partition(ParallelPartition::Always)
        .settle_partition(SettlePartition::Always)
        .scheduler_mode(SchedulerMode::Compiled)
        .build_native()
        .unwrap();
        assert!(sv_both.program().runtime_schema.settle_partitions.is_some());
        sv_both.run_until(400).unwrap();
        assert_eq!(
            sv_both.get(sv_both.signal("out_sum")),
            sv_seq.get(sv_seq.signal("out_sum"))
        );
        assert_eq!(
            sv_both.get(sv_both.signal("seen")),
            sv_seq.get(sv_seq.signal("seen")),
            "edge waits watching combinational signals must wake accurately under parallel+settle"
        );
    }
}
