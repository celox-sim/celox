//! Per-instance runtime controller for speculative per-object two-state JIT:
//! warmup/cooldown accounting, asynchronous background Tier 2 compilation,
//! zero-copy promotion, deoptimization trampolines, and quarantine tracking.

use std::sync::mpsc;
use std::sync::{Arc, OnceLock};
use std::thread::JoinHandle;

use celox_design::StateAddr as AbsoluteAddr;

use crate::backend::compile_cancel::CompileCancel;
use crate::backend::memory_image::MemoryImage;
#[cfg(not(all(target_arch = "x86_64", not(feature = "arm64-codegen"))))]
use crate::backend::native::backend::NativeSimFunc;
use crate::backend::native::backend::SharedNativeCode;
use crate::{HashMap, HashSet, SimulatorError};

use super::profile::{
    ExclusionInfo, accumulate_dirty_masks_from_ranges, build_fast_mask_ranges,
    capture_memory_snapshot, collect_monotonic_candidates, compute_exclusion_info,
    profile_from_snapshot,
};
use super::specialize::{
    CompiledTier2Bundle, DeoptKind, Tier2Entry, TrampolineEntry, build_tier2_bundle,
};
use super::{Speculative2sStats, SpeculativeConfig};

enum CompileOutcome {
    BelowMinRatio,
    NoSpecializedUnits,
    Bundle(Box<CompiledTier2Bundle>),
}

struct BackgroundCompileResult {
    exclusion_info: Arc<ExclusionInfo>,
    monotonic_candidates: Arc<Vec<AbsoluteAddr>>,
    outcome: Result<CompileOutcome, SimulatorError>,
}

/// Maximum number of simultaneously guarded Tier 2 RTL kernels dispatched via
/// fallback Rust trampolines on non-x86_64 targets. On x86_64, compact JIT
/// stubs are emitted directly into the Tier 2 image with no fixed limit.
#[cfg(not(all(target_arch = "x86_64", not(feature = "arm64-codegen"))))]
const MAX_SPECULATIVE_TRAMPOLINES: usize = 256;

struct InFlightCompileMeta {
    exclusion_info: Arc<ExclusionInfo>,
    monotonic_candidates: Arc<Vec<AbsoluteAddr>>,
    /// Map from `STABLE` mask-plane start byte offset to its object address
    /// for every object placed in `K` by the in-flight background compile.
    known_2s_masks: HashMap<usize, AbsoluteAddr>,
}

enum SpeculativePhase {
    Disabled,
    Warmup {
        remaining: u64,
    },
    Compiling {
        receiver: mpsc::Receiver<BackgroundCompileResult>,
        cancel: CompileCancel,
        worker: Option<JoinHandle<()>>,
        #[expect(
            clippy::disallowed_types,
            reason = "cross-thread: background Tier 2 worker publishes in-flight K mask set once for early stale detection"
        )]
        in_flight_meta: Arc<OnceLock<InFlightCompileMeta>>,
        stale_polls: u8,
        last_observed_dirty_len: usize,
    },
    Active(Box<CompiledTier2Bundle>),
    Cooldown {
        remaining: u64,
    },
}

/// Number of trailing slots in warmup/cooldown over which large designs collect
/// multi-sample mask snapshots to catch transiently-X signals before compiling.
const LARGE_SAMPLE_WINDOW: u64 = 4_096;
/// Slot stride between multi-sample mask snapshots on large designs.
const LARGE_SAMPLE_STRIDE: u64 = 256;
/// Final burst window at the end of warmup/cooldown on large designs where
/// dense sampling catches rare 1-cycle combinational X pulses (such as
/// uninitialized icache fetches or decoder default-X arms) before compiling.
const LARGE_BURST_WINDOW: u64 = 512;
/// Slot stride during the dense burst window (~128 samples, ~1-2 ms total).
const LARGE_BURST_STRIDE: u64 = 4;
/// Slot stride between background Tier 2 completion polls while compiling.
/// Keeping this much coarser than `LARGE_SAMPLE_STRIDE` avoids bouncing out of
/// `CompiledScheduler` every ~1ms during multi-second background compiles.
const COMPILING_POLL_STRIDE: u64 = 4_096;

/// Boxed per-[`crate::NativeBackend`] speculative two-state state machine.
///
/// Boxing keeps its address stable for `ExternFunctionTable`'s internal slot
/// `-4` (`speculative_context`) even when `NativeBackend` moves.
pub(crate) struct Speculative2sState {
    config: SpeculativeConfig,
    tier1: Arc<SharedNativeCode>,
    large_design: bool,
    scheduler_budget_offset: Option<usize>,
    exclusion_info: Option<Arc<ExclusionInfo>>,
    monotonic_candidates: Option<Arc<Vec<AbsoluteAddr>>>,
    fast_mask_ranges: Option<Vec<(usize, usize)>>,
    quarantined: HashSet<AbsoluteAddr>,
    observed_dirty_masks: HashSet<usize>,
    allow_speculative_div: bool,
    generation: u32,
    stale_retries: u32,
    below_min_ratio_retries: u32,
    layout_epoch: u64,
    deopt_pending: bool,
    phase: SpeculativePhase,
    active_trampolines: Vec<TrampolineEntry>,
    private_extern_table: Option<crate::dpi::ExternFunctionTable>,
    stats: Speculative2sStats,
    reported: bool,
    last_note: &'static str,
}

impl Speculative2sState {
    fn is_large_design(tier1: &SharedNativeCode) -> bool {
        tier1.layout().is_4states.values().filter(|&&b| b).count() >= 1_000
    }

    fn resolve_scheduler_budget_offset(tier1: &SharedNativeCode) -> Option<usize> {
        let source = tier1.speculative_source()?;
        let sched = source.program.runtime.runtime_schema.scheduler.as_ref()?;
        tier1.layout().offsets.get(&sched.slots.budget).copied()
    }

    fn effective_warmup_slots(config: &SpeculativeConfig, large_design: bool) -> u64 {
        if config.explicit_warmup {
            return config.warmup_slots;
        }
        // Large SoCs (e.g. RISC-V CPUs with thousands of 4-state objects)
        // spend the first few thousand cycles in reset/boot before reaching
        // steady-state execution. Waiting past reset avoids premature Tier 2
        // compilation and sequential boot-time deopts.
        if large_design {
            config.warmup_slots.max(16_000)
        } else {
            config.warmup_slots
        }
    }

    fn effective_cooldown_slots(config: &SpeculativeConfig, large_design: bool) -> u64 {
        if config.explicit_cooldown {
            return config.cooldown_slots;
        }
        if large_design {
            config.cooldown_slots.max(LARGE_SAMPLE_WINDOW)
        } else {
            config.cooldown_slots
        }
    }

    pub(crate) fn new(tier1: Arc<SharedNativeCode>) -> Self {
        let config = SpeculativeConfig::from_env();
        let large_design = Self::is_large_design(&tier1);
        let scheduler_budget_offset = Self::resolve_scheduler_budget_offset(&tier1);
        let phase = if config.enabled && tier1.speculative_source().is_some() {
            SpeculativePhase::Warmup {
                remaining: Self::effective_warmup_slots(&config, large_design),
            }
        } else {
            SpeculativePhase::Disabled
        };
        Self {
            config,
            tier1,
            large_design,
            scheduler_budget_offset,
            exclusion_info: None,
            monotonic_candidates: None,
            fast_mask_ranges: None,
            quarantined: HashSet::default(),
            observed_dirty_masks: HashSet::default(),
            allow_speculative_div: true,
            generation: 0,
            stale_retries: 0,
            below_min_ratio_retries: 0,
            layout_epoch: 0,
            deopt_pending: false,
            phase,
            active_trampolines: Vec::new(),
            private_extern_table: None,
            stats: Speculative2sStats::default(),
            reported: false,
            last_note: "init",
        }
    }

    /// Replace the underlying Tier 1 compiled code (e.g. when `TieredBackend`
    /// upgrades from baseline to optimizing native code).
    pub(crate) fn update_tier1(&mut self, tier1: Arc<SharedNativeCode>) {
        self.stop_worker();
        let was_active = matches!(self.phase, SpeculativePhase::Active(_));
        self.tier1 = tier1;
        self.large_design = Self::is_large_design(&self.tier1);
        self.scheduler_budget_offset = Self::resolve_scheduler_budget_offset(&self.tier1);
        self.exclusion_info = None;
        self.monotonic_candidates = None;
        self.fast_mask_ranges = None;
        self.observed_dirty_masks.clear();
        self.active_trampolines.clear();
        self.private_extern_table = None;
        self.deopt_pending = false;
        self.stats.tier2_active = false;
        if was_active {
            self.layout_epoch = self.layout_epoch.saturating_add(1);
        }
        self.below_min_ratio_retries = 0;
        self.phase = if self.config.enabled && self.tier1.speculative_source().is_some() {
            SpeculativePhase::Warmup {
                remaining: Self::effective_warmup_slots(&self.config, self.large_design),
            }
        } else {
            SpeculativePhase::Disabled
        };
    }

    #[inline]
    pub(crate) fn layout_epoch(&self) -> u64 {
        self.layout_epoch
    }

    #[inline]
    pub(crate) fn stats(&self) -> Speculative2sStats {
        self.stats
    }

    #[inline]
    pub(crate) fn is_active(&self) -> bool {
        matches!(self.phase, SpeculativePhase::Active(_)) && !self.deopt_pending
    }

    #[inline]
    pub(crate) fn is_known_2s(&self, addr: &AbsoluteAddr) -> bool {
        if self.deopt_pending {
            return false;
        }
        match &self.phase {
            SpeculativePhase::Active(bundle) => bundle.known_2s.contains(addr),
            _ => false,
        }
    }

    #[inline]
    pub(crate) fn known_2s_at_offset(&self, offset: usize) -> Option<AbsoluteAddr> {
        if self.deopt_pending {
            return None;
        }
        match &self.phase {
            SpeculativePhase::Active(bundle) => bundle.known_2s_offsets.get(&offset).copied(),
            _ => None,
        }
    }

    #[inline]
    pub(crate) fn active_comb(&self) -> Option<Tier2Entry> {
        if self.deopt_pending {
            return None;
        }
        match &self.phase {
            SpeculativePhase::Active(bundle) => bundle.comb,
            _ => None,
        }
    }

    #[inline]
    pub(crate) fn active_event(&self, event_id: usize) -> Option<Tier2Entry> {
        if self.deopt_pending {
            return None;
        }
        match &self.phase {
            SpeculativePhase::Active(bundle) => bundle.events.get(event_id).copied().flatten(),
            _ => None,
        }
    }

    #[inline]
    pub(crate) fn active_comb_apply(&self, event_id: usize) -> Option<Tier2Entry> {
        if self.deopt_pending {
            return None;
        }
        match &self.phase {
            SpeculativePhase::Active(bundle) => bundle.comb_apply.get(event_id).copied().flatten(),
            _ => None,
        }
    }

    #[inline]
    pub(crate) fn active_eval_only(&self, addr: &AbsoluteAddr) -> Option<Tier2Entry> {
        if self.deopt_pending {
            return None;
        }
        match &self.phase {
            SpeculativePhase::Active(bundle) => bundle.eval_only.get(addr).copied(),
            _ => None,
        }
    }

    #[inline]
    pub(crate) fn active_apply(&self, addr: &AbsoluteAddr) -> Option<Tier2Entry> {
        if self.deopt_pending {
            return None;
        }
        match &self.phase {
            SpeculativePhase::Active(bundle) => bundle.apply.get(addr).copied(),
            _ => None,
        }
    }

    /// Suggested maximum compiled-scheduler slot budget so warmup and
    /// background Tier 2 compilation adopt promptly without interrupting
    /// steady-state Active runs.
    #[inline]
    pub(crate) fn scheduler_budget(&self) -> u64 {
        match &self.phase {
            SpeculativePhase::Warmup { remaining } | SpeculativePhase::Cooldown { remaining } => {
                if self.large_design && *remaining <= LARGE_BURST_WINDOW {
                    (*remaining).clamp(1, LARGE_BURST_STRIDE)
                } else if self.large_design && *remaining <= LARGE_SAMPLE_WINDOW {
                    (*remaining).clamp(1, LARGE_SAMPLE_STRIDE)
                } else {
                    (*remaining).clamp(1, 4096)
                }
            }
            SpeculativePhase::Compiling { .. } => COMPILING_POLL_STRIDE,
            SpeculativePhase::Active(_) | SpeculativePhase::Disabled => u64::MAX,
        }
    }

    /// Extern function table pointer when Tier 2 is actively patched in.
    #[inline]
    pub(crate) fn active_extern_table_ptr(&self) -> Option<*const usize> {
        if self.deopt_pending || !matches!(self.phase, SpeculativePhase::Active(_)) {
            return None;
        }
        self.private_extern_table
            .as_ref()
            .map(crate::dpi::ExternFunctionTable::as_ptr)
    }

    fn sample_dirty_masks(&mut self, memory: &[u8]) {
        let ranges = self.fast_mask_ranges.get_or_insert_with(|| {
            let mut r = build_fast_mask_ranges(self.tier1.layout());
            if !self.observed_dirty_masks.is_empty() {
                r.retain(|(mask_start, _)| !self.observed_dirty_masks.contains(mask_start));
            }
            r
        });
        accumulate_dirty_masks_from_ranges(memory, ranges, &mut self.observed_dirty_masks);
    }

    /// Advance warmup/cooldown by `slots` and poll background Tier 2
    /// compilation. Returns `true` when Tier 2 was just adopted (so the
    /// caller must refresh the state header's extern function table pointer).
    pub(crate) fn poll_and_advance(&mut self, slots: u64, memory: &mut MemoryImage) -> bool {
        match &mut self.phase {
            SpeculativePhase::Disabled | SpeculativePhase::Active(_) => false,
            SpeculativePhase::Warmup { remaining } | SpeculativePhase::Cooldown { remaining } => {
                *remaining = remaining.saturating_sub(slots);
                let rem = *remaining;
                if rem > 0 {
                    if self.large_design && rem <= LARGE_SAMPLE_WINDOW {
                        let bytes = memory.as_mut_bytes();
                        self.sample_dirty_masks(bytes);
                    }
                    return false;
                }
                let bytes = memory.as_mut_bytes();
                self.try_start_compile(bytes);
                false
            }
            SpeculativePhase::Compiling {
                receiver,
                in_flight_meta,
                stale_polls,
                last_observed_dirty_len,
                ..
            } => match receiver.try_recv() {
                Ok(result) => {
                    self.join_compiling_worker();
                    self.exclusion_info = Some(result.exclusion_info);
                    self.monotonic_candidates = Some(result.monotonic_candidates);
                    match result.outcome {
                        Ok(CompileOutcome::Bundle(bundle)) => {
                            self.below_min_ratio_retries = 0;
                            self.adopt_bundle(*bundle, memory)
                        }
                        Ok(CompileOutcome::BelowMinRatio) => {
                            self.generation = self.generation.saturating_sub(1);
                            self.stats.compiles_started =
                                self.stats.compiles_started.saturating_sub(1);
                            self.last_note = "below_min_ratio";
                            self.below_min_ratio_retries += 1;
                            if self.below_min_ratio_retries >= 6 {
                                self.phase = SpeculativePhase::Disabled;
                            } else {
                                let base =
                                    Self::effective_cooldown_slots(&self.config, self.large_design);
                                let backoff = base.saturating_mul(
                                    1u64 << (self.below_min_ratio_retries - 1).min(10),
                                );
                                self.phase = SpeculativePhase::Cooldown { remaining: backoff };
                            }
                            false
                        }
                        Ok(CompileOutcome::NoSpecializedUnits) => {
                            self.last_note = "no_specialized_units";
                            self.enter_cooldown_or_disable();
                            false
                        }
                        Err(err) => {
                            tracing::warn!(%err, "speculative 2-state Tier 2 compilation failed; keeping Tier 1");
                            self.last_note = "compile_error";
                            self.phase = SpeculativePhase::Disabled;
                            false
                        }
                    }
                }
                Err(mpsc::TryRecvError::Empty) => {
                    if self.large_design {
                        let prev_len = *last_observed_dirty_len;
                        let in_flight_meta = Arc::clone(in_flight_meta);
                        let cur_stale_polls = *stale_polls;
                        let bytes = memory.as_mut_bytes();
                        self.sample_dirty_masks(bytes);
                        let cur_len = self.observed_dirty_masks.len();
                        let grew = cur_len > prev_len;
                        let mut early_cancel: Option<(
                            Arc<ExclusionInfo>,
                            Arc<Vec<AbsoluteAddr>>,
                            Vec<AbsoluteAddr>,
                        )> = None;
                        if self.stale_retries < 2
                            && (grew || cur_stale_polls > 0)
                            && let Some(meta) = in_flight_meta.get()
                        {
                            let stale_addrs: Vec<AbsoluteAddr> = self
                                .observed_dirty_masks
                                .iter()
                                .filter_map(|ms| meta.known_2s_masks.get(ms).copied())
                                .collect();
                            if !stale_addrs.is_empty() {
                                if grew && cur_stale_polls < 3 {
                                    if let SpeculativePhase::Compiling {
                                        stale_polls,
                                        last_observed_dirty_len,
                                        ..
                                    } = &mut self.phase
                                    {
                                        *stale_polls = cur_stale_polls.saturating_add(1);
                                        *last_observed_dirty_len = cur_len;
                                    }
                                } else {
                                    early_cancel = Some((
                                        Arc::clone(&meta.exclusion_info),
                                        Arc::clone(&meta.monotonic_candidates),
                                        stale_addrs,
                                    ));
                                }
                            } else if let SpeculativePhase::Compiling {
                                last_observed_dirty_len,
                                ..
                            } = &mut self.phase
                            {
                                *last_observed_dirty_len = cur_len;
                            }
                        } else if let SpeculativePhase::Compiling {
                            last_observed_dirty_len,
                            ..
                        } = &mut self.phase
                        {
                            *last_observed_dirty_len = cur_len;
                        }
                        if let Some((excl, mono, stale_addrs)) = early_cancel {
                            self.stop_worker();
                            self.exclusion_info = Some(excl);
                            self.monotonic_candidates = Some(mono);
                            let stale_count = stale_addrs.len();
                            for addr in stale_addrs {
                                self.quarantined.insert(addr);
                            }
                            self.stats.quarantined_objects = self.quarantined.len();
                            self.stale_retries += 1;
                            self.generation = self.generation.saturating_sub(1);
                            self.last_note = "stale_cancelled_early";
                            tracing::info!(
                                stale = stale_count,
                                quarantined = self.quarantined.len(),
                                "cancelling stale speculative two-state background compile early; batch-quarantining and recompiling"
                            );
                            let bytes = memory.as_mut_bytes();
                            self.try_start_compile(bytes);
                        }
                    }
                    false
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.join_compiling_worker();
                    self.phase = SpeculativePhase::Disabled;
                    false
                }
            },
        }
    }

    fn join_compiling_worker(&mut self) {
        if let SpeculativePhase::Compiling { worker, .. } = &mut self.phase
            && let Some(handle) = worker.take()
        {
            let _ = handle.join();
        }
    }

    pub(crate) fn stop_worker(&mut self) {
        if let SpeculativePhase::Compiling { cancel, worker, .. } = &mut self.phase {
            cancel.cancel();
            if let Some(handle) = worker.take() {
                let _ = handle.join();
            }
        }
    }

    fn enter_cooldown_or_disable(&mut self) {
        if self.generation >= self.config.max_recompiles {
            self.phase = SpeculativePhase::Disabled;
        } else {
            self.phase = SpeculativePhase::Cooldown {
                remaining: Self::effective_cooldown_slots(&self.config, self.large_design),
            };
        }
    }

    fn try_start_compile(&mut self, memory: &[u8]) {
        if self.generation >= self.config.max_recompiles {
            self.phase = SpeculativePhase::Disabled;
            return;
        }
        let Some(source) = self.tier1.speculative_source().cloned() else {
            self.phase = SpeculativePhase::Disabled;
            return;
        };

        let snapshot = capture_memory_snapshot(
            memory,
            self.tier1.layout(),
            &source.program,
            &self.observed_dirty_masks,
        );
        self.generation += 1;
        self.stats.compiles_started += 1;
        let (tx, rx) = mpsc::channel();
        let cancel = CompileCancel::new();
        let worker_cancel = cancel.clone();
        #[expect(
            clippy::disallowed_types,
            reason = "cross-thread: background Tier 2 worker publishes in-flight K mask set once for early stale detection"
        )]
        let in_flight_meta = Arc::new(OnceLock::new());
        let worker_meta = Arc::clone(&in_flight_meta);
        let initial_dirty_len = self.observed_dirty_masks.len();
        let tier1 = Arc::clone(&self.tier1);
        let allow_div = self.allow_speculative_div;
        let cached_exclusion = self.exclusion_info.clone();
        let cached_monotonic = self.monotonic_candidates.clone();
        let quarantined = self.quarantined.clone();
        let min_ratio_pct = self.config.min_ratio_pct;
        let compile_threads = self.config.compile_threads;

        match celox_frontend_core::tasks::compiler_thread()
            .name("celox-jit-spec2s".to_string())
            .spawn(move || {
                #[cfg(target_os = "linux")]
                unsafe {
                    let thread = libc::syscall(libc::SYS_gettid) as libc::id_t;
                    libc::setpriority(libc::PRIO_PROCESS, thread, 10);
                }
                let exclusion_info = cached_exclusion.unwrap_or_else(|| {
                    Arc::new(compute_exclusion_info(&source.program, &source.options))
                });
                let monotonic_candidates = cached_monotonic.unwrap_or_else(|| {
                    Arc::new(collect_monotonic_candidates(
                        &source.program,
                        &exclusion_info.always_excluded,
                    ))
                });
                let excluded = exclusion_info
                    .active_excluded_from_snapshot(&snapshot.done_process_offsets, tier1.layout());
                let outcome = match profile_from_snapshot(
                    &snapshot,
                    tier1.layout(),
                    &excluded,
                    &exclusion_info.rtl_referenced,
                    &quarantined,
                    &monotonic_candidates,
                    min_ratio_pct,
                ) {
                    None => Ok(CompileOutcome::BelowMinRatio),
                    Some(profile) => {
                        let layout = tier1.layout();
                        let mut known_2s_masks = HashMap::default();
                        known_2s_masks.reserve(profile.known_2s.len());
                        for &addr in &profile.known_2s {
                            if let Some(&off) = layout.offsets.get(&addr) {
                                let plane = layout.plane_size(&addr);
                                if plane > 0 {
                                    known_2s_masks.insert(off + plane, addr);
                                }
                            }
                        }
                        let _ = worker_meta.set(InFlightCompileMeta {
                            exclusion_info: Arc::clone(&exclusion_info),
                            monotonic_candidates: Arc::clone(&monotonic_candidates),
                            known_2s_masks,
                        });
                        build_tier2_bundle(
                            &source.program,
                            &source.options,
                            &tier1,
                            &profile,
                            allow_div,
                            compile_threads,
                            &worker_cancel,
                        )
                        .map(|opt| match opt {
                            Some(bundle) => CompileOutcome::Bundle(Box::new(bundle)),
                            None => CompileOutcome::NoSpecializedUnits,
                        })
                    }
                };
                let _ = tx.send(BackgroundCompileResult {
                    exclusion_info,
                    monotonic_candidates,
                    outcome,
                });
            }) {
            Ok(handle) => {
                self.phase = SpeculativePhase::Compiling {
                    receiver: rx,
                    cancel,
                    worker: Some(handle),
                    in_flight_meta,
                    stale_polls: 0,
                    last_observed_dirty_len: initial_dirty_len,
                };
            }
            Err(err) => {
                tracing::warn!("failed to spawn speculative 2-state compile thread: {err}");
                self.phase = SpeculativePhase::Disabled;
            }
        }
    }

    fn adopt_bundle(&mut self, bundle: CompiledTier2Bundle, memory: &mut MemoryImage) -> bool {
        let required_words = bundle.required_state_size.div_ceil(8) + 1;
        if required_words > memory.len_words() {
            if required_words <= memory.capacity_words() {
                memory.resize_zeroed_within_capacity(required_words);
            } else {
                tracing::debug!(
                    required_words,
                    capacity_words = memory.capacity_words(),
                    "speculative 2-state bundle exceeds reserved state capacity; keeping Tier 1"
                );
                self.last_note = "state_capacity_exceeded";
                self.phase = SpeculativePhase::Disabled;
                return false;
            }
        }

        // Re-verify live `STABLE` mask planes of `K` (and any transient `X`
        // captured during background compilation) at adoption time. If any
        // object turned `X`/`Z` while Tier 2 compiled in the background, batch-
        // quarantine all of them now and restart compilation cleanly instead of
        // installing a stale bundle that would suffer sequential deopts or read
        // stale `X` values without a mask check.
        let mem_bytes = memory.as_mut_bytes();
        let mut stale_addrs = Vec::new();
        for &(addr, mask_start, plane) in &bundle.stable_mask_checks {
            let dirty_now = mem_bytes
                .get(mask_start..mask_start + plane)
                .is_some_and(|slice| slice.iter().any(|&b| b != 0));
            if dirty_now || self.observed_dirty_masks.contains(&mask_start) {
                if dirty_now {
                    self.observed_dirty_masks.insert(mask_start);
                }
                stale_addrs.push(addr);
            }
        }
        if !stale_addrs.is_empty() {
            let stale_count = stale_addrs.len();
            if tracing::enabled!(tracing::Level::DEBUG)
                && let Some(source) = self.tier1.speculative_source()
            {
                let layout = self.tier1.layout();
                for addr in stale_addrs.iter().take(16) {
                    let w = layout.widths.get(addr).copied().unwrap_or(0);
                    let plane = layout.plane_size(addr);
                    let name = source.program.design.get_path(addr);
                    tracing::debug!(?addr, width = w, plane, ?name, "stale object at adopt");
                }
            }
            for addr in stale_addrs {
                self.quarantined.insert(addr);
            }
            self.stats.quarantined_objects = self.quarantined.len();
            tracing::info!(
                stale = stale_count,
                quarantined = self.quarantined.len(),
                "speculative two-state bundle became stale during background compile; batch-quarantining and recompiling"
            );
            if self.stale_retries < 2 {
                self.stale_retries += 1;
                self.generation = self.generation.saturating_sub(1);
            }
            self.last_note = "stale_at_adopt";
            self.try_start_compile(mem_bytes);
            return false;
        }

        // Zero `WORKING` and `SPARSE_WORKING` mask planes of all `K` objects
        // once at this clean slot boundary so `apply_ff` / `emit_wide_run`
        // never propagates stale `0xFF` startup mask bytes into `STABLE`.
        for &(offset, len) in &bundle.working_mask_zeros {
            if let Some(slice) = mem_bytes.get_mut(offset..offset + len) {
                slice.fill(0);
            }
        }

        let table = self.tier1.extern_functions().clone_private();
        table.set_speculative_context(std::ptr::from_mut(self) as usize);
        for &(slot, func_ptr) in &bundle.slot_patches {
            table.set_slot(slot, func_ptr);
        }
        self.active_trampolines = bundle.trampolines.clone();

        self.stats.tier2_active = true;
        self.stats.promotions += 1;
        self.stats.known_2s_objects = bundle.stats.known_2s_objects;
        self.stats.eligible_4s_objects = bundle.stats.eligible_4s_objects;
        self.stats.guard_sites = bundle.stats.guard_sites;
        self.stats.pure_2s_units = bundle.stats.pure_2s_units;
        self.stats.mixed_units = bundle.stats.mixed_units;
        self.stats.last_compile_ms = bundle.stats.compile_ms;

        tracing::info!(
            generation = self.generation,
            known_2s = bundle.stats.known_2s_objects,
            eligible_4s = bundle.stats.eligible_4s_objects,
            guards = bundle.stats.guard_sites,
            pure_2s_units = bundle.stats.pure_2s_units,
            mixed_units = bundle.stats.mixed_units,
            compile_ms = bundle.stats.compile_ms,
            "promoted to speculative two-state Tier 2"
        );

        self.private_extern_table = Some(table);
        self.deopt_pending = false;
        self.last_note = "promoted";
        self.phase = SpeculativePhase::Active(Box::new(bundle));
        self.layout_epoch = self.layout_epoch.saturating_add(1);
        true
    }

    /// Record quarantine metadata for a deoptimization guard trap.
    pub(crate) fn record_deopt_site(&mut self, site_id: u32) -> Option<usize> {
        self.stats.deopts += 1;
        let mut resume_partition = None;
        if let SpeculativePhase::Active(bundle) = &self.phase
            && let Some(site) = bundle.deopt_table.sites.get(site_id as usize)
        {
            resume_partition = site.resume_partition;
            match site.kind {
                DeoptKind::DivZero => {
                    self.allow_speculative_div = false;
                }
                DeoptKind::StoreX | DeoptKind::ColdUnknownImm => {
                    if tracing::enabled!(tracing::Level::DEBUG)
                        && let Some(source) = self.tier1.speculative_source()
                    {
                        let layout = self.tier1.layout();
                        for addr in site.objects.iter().take(16) {
                            let w = layout.widths.get(addr).copied().unwrap_or(0);
                            let plane = layout.plane_size(addr);
                            let name = source.program.design.get_path(addr);
                            tracing::debug!(
                                site_id,
                                ?addr,
                                width = w,
                                plane,
                                ?name,
                                "deopt target object"
                            );
                        }
                    }
                    for &addr in &site.objects {
                        self.quarantined.insert(addr);
                    }
                }
            }
            self.stats.quarantined_objects = self.quarantined.len();
            tracing::info!(
                site_id,
                kind = ?site.kind,
                resume_partition = ?site.resume_partition,
                quarantined = self.quarantined.len(),
                deopts = self.stats.deopts,
                "speculative two-state guard triggered deoptimization"
            );
        }
        resume_partition
    }

    /// Restore all RTL extern slots in the private table back to Tier 1 so
    /// subsequent calls within the same `CompiledScheduler` slot run Tier 1
    /// directly without re-entering Tier 2.
    fn restore_private_table_to_tier1(&self) {
        let Some(table) = &self.private_extern_table else {
            return;
        };
        for &(slot, _, tier1_func) in self.tier1.rtl_dispatch_slots() {
            table.set_slot(slot, tier1_func as usize);
        }
    }

    /// Finalize a deoptimization at a safe Rust boundary outside generated
    /// code: drop Tier 2, bump `layout_epoch`, and enter cooldown/disabled.
    pub(crate) fn finalize_deopt(&mut self) -> bool {
        let was_active = matches!(self.phase, SpeculativePhase::Active(_)) || self.deopt_pending;
        self.deopt_pending = false;
        self.active_trampolines.clear();
        self.private_extern_table = None;
        self.stats.tier2_active = false;
        if was_active {
            self.enter_cooldown_or_disable();
            self.layout_epoch = self.layout_epoch.saturating_add(1);
        }
        was_active
    }

    #[inline]
    pub(crate) fn take_deopt_pending(&mut self) -> bool {
        std::mem::take(&mut self.deopt_pending)
    }

    /// Handle an external host X/Z write into a `K` object.
    pub(crate) fn deopt_on_external_x(&mut self, addr: &AbsoluteAddr) -> bool {
        let in_k = self.is_known_2s(addr);
        self.quarantined.insert(*addr);
        self.stats.quarantined_objects = self.quarantined.len();
        if !in_k && !matches!(self.phase, SpeculativePhase::Active(_)) {
            return false;
        }
        self.stats.deopts += 1;
        tracing::info!(
            ?addr,
            quarantined = self.quarantined.len(),
            "external four-state X/Z write triggered deoptimization"
        );
        self.finalize_deopt()
    }

    /// Handle a raw mutable memory access (`memory_as_mut_ptr`, e.g. state
    /// restore / checkpoint load / mirror) which may write arbitrary X/Z bits
    /// directly into the state image.
    pub(crate) fn deopt_on_raw_memory_write(&mut self) -> bool {
        self.observed_dirty_masks.clear();
        self.fast_mask_ranges = None;
        let warmup = Self::effective_warmup_slots(&self.config, self.large_design);
        match &self.phase {
            SpeculativePhase::Active(_) => {
                self.deopt_pending = false;
                self.active_trampolines.clear();
                self.private_extern_table = None;
                self.stats.tier2_active = false;
                self.phase = SpeculativePhase::Warmup { remaining: warmup };
                self.layout_epoch = self.layout_epoch.saturating_add(1);
                true
            }
            SpeculativePhase::Compiling { .. } => {
                self.stop_worker();
                self.phase = SpeculativePhase::Warmup { remaining: warmup };
                false
            }
            _ => false,
        }
    }

    /// Invoked by fallback `SPECULATIVE_TRAMPOLINES[idx]` on non-x86_64 targets
    /// when `CompiledScheduler` or `split_comb` calls a guarded Tier 2 kernel.
    #[cfg(not(all(target_arch = "x86_64", not(feature = "arm64-codegen"))))]
    #[inline]
    fn run_trampoline(&mut self, idx: usize, state: *mut u8) -> i64 {
        let entry = self.active_trampolines[idx];
        let code = unsafe { (entry.tier2_func)(state) };
        if let Some(site_id) = celox_runtime::decode_deopt_site(code) {
            return self.handle_trampoline_deopt(entry, site_id, state);
        }
        code
    }

    #[cold]
    #[inline(never)]
    fn handle_trampoline_deopt(
        &mut self,
        entry: TrampolineEntry,
        site_id: u32,
        state: *mut u8,
    ) -> i64 {
        let resume_partition = self.record_deopt_site(site_id);
        self.restore_private_table_to_tier1();
        self.deopt_pending = true;
        // Force `CompiledScheduler` to return at the end of this slot so the
        // host calls `finalize_deopt()` and re-enters cooldown/recompilation
        // promptly instead of remaining on Tier 1 until the next host exit.
        if let Some(budget_off) = self.scheduler_budget_offset {
            // SAFETY: `state` points to the live state image described by
            // `tier1.layout()`, and `slots.budget` is an 8-byte `u64` slot.
            unsafe {
                std::ptr::write_unaligned(state.add(budget_off).cast::<u64>(), 0u64);
            }
        }
        if entry.is_comb
            && let Some(settle) = self.tier1.layout().settle.as_ref()
        {
            // SAFETY: `state` points to the live state image described by `tier1.layout()`.
            unsafe { settle.mark_partitions_from_and_waits(state, resume_partition.unwrap_or(0)) };
        }
        // Immediately re-execute the interrupted kernel on Tier 1 in place on
        // the exact same state image. Zero `$display` duplication!
        unsafe { (entry.tier1_func)(state) }
    }
    pub(crate) fn finish_run(&mut self) {
        self.stop_worker();
        if self.reported {
            return;
        }
        self.reported = true;
        if self.config.report && self.tier1.speculative_source().is_some() {
            let phase_name = match &self.phase {
                SpeculativePhase::Disabled => "disabled",
                SpeculativePhase::Warmup { .. } => "warmup",
                SpeculativePhase::Compiling { .. } => "compiling",
                SpeculativePhase::Active(_) => "active",
                SpeculativePhase::Cooldown { .. } => "cooldown",
            };
            use std::io::Write;
            let _ = writeln!(
                std::io::stderr(),
                "[speculative-2s] phase={} note={} active={} promotions={} deopts={} compiles={} known_2s={}/{} quarantined={} guards={} pure_2s_units={} mixed_units={} rtl_slots={} trampolines={} compile_ms={}",
                phase_name,
                self.last_note,
                self.stats.tier2_active,
                self.stats.promotions,
                self.stats.deopts,
                self.stats.compiles_started,
                self.stats.known_2s_objects,
                self.stats.eligible_4s_objects,
                self.stats.quarantined_objects,
                self.stats.guard_sites,
                self.stats.pure_2s_units,
                self.stats.mixed_units,
                self.tier1.rtl_dispatch_slots().len(),
                self.active_trampolines.len(),
                self.stats.last_compile_ms,
            );
        }
    }
}

impl Drop for Speculative2sState {
    fn drop(&mut self) {
        self.finish_run();
    }
}

/// Cold deoptimization handler tail-called by x86_64 JIT trampoline stubs
/// whenever a guarded Tier 2 kernel returns a negative status code (`rax < 0`).
#[cfg(all(target_arch = "x86_64", not(feature = "arm64-codegen")))]
pub(super) unsafe extern "sysv64" fn speculative_deopt_trampoline_cold(
    state: *mut u8,
    code: i64,
    idx: u32,
) -> i64 {
    let Some(site_id) = celox_runtime::decode_deopt_site(code) else {
        return code;
    };
    // SAFETY: installed only while the owning `Speculative2sState` is live and
    // exclusively invoked on the simulation thread.
    let ctx = unsafe { crate::dpi::ExternFunctionTable::speculative_context_from_state(state) };
    debug_assert!(
        ctx != 0,
        "speculative_deopt_trampoline_cold missing dispatch context"
    );
    let spec = unsafe { &mut *(ctx as *mut Speculative2sState) };
    let entry = spec.active_trampolines[idx as usize];
    spec.handle_trampoline_deopt(entry, site_id, state)
}

#[cfg(not(all(target_arch = "x86_64", not(feature = "arm64-codegen"))))]
pub(super) fn fallback_trampoline_fn(idx: usize) -> Option<NativeSimFunc> {
    SPECULATIVE_TRAMPOLINES.get(idx).copied()
}

#[cfg(not(all(target_arch = "x86_64", not(feature = "arm64-codegen"))))]
unsafe extern "C" fn speculative_trampoline<const IDX: usize>(state: *mut u8) -> i64 {
    // SAFETY: installed only while the owning `Speculative2sState` is live and
    // exclusively invoked on the simulation thread.
    let ctx = unsafe { crate::dpi::ExternFunctionTable::speculative_context_from_state(state) };
    debug_assert!(ctx != 0, "speculative_trampoline missing dispatch context");
    let spec = unsafe { &mut *(ctx as *mut Speculative2sState) };
    spec.run_trampoline(IDX, state)
}

#[cfg(not(all(target_arch = "x86_64", not(feature = "arm64-codegen"))))]
macro_rules! define_speculative_trampolines {
    ($($base:expr),* $(,)?) => {
        static SPECULATIVE_TRAMPOLINES: [NativeSimFunc; MAX_SPECULATIVE_TRAMPOLINES] = [
            $(
                speculative_trampoline::<{ $base }>,
                speculative_trampoline::<{ $base + 1 }>,
                speculative_trampoline::<{ $base + 2 }>,
                speculative_trampoline::<{ $base + 3 }>,
                speculative_trampoline::<{ $base + 4 }>,
                speculative_trampoline::<{ $base + 5 }>,
                speculative_trampoline::<{ $base + 6 }>,
                speculative_trampoline::<{ $base + 7 }>,
                speculative_trampoline::<{ $base + 8 }>,
                speculative_trampoline::<{ $base + 9 }>,
                speculative_trampoline::<{ $base + 10 }>,
                speculative_trampoline::<{ $base + 11 }>,
                speculative_trampoline::<{ $base + 12 }>,
                speculative_trampoline::<{ $base + 13 }>,
                speculative_trampoline::<{ $base + 14 }>,
                speculative_trampoline::<{ $base + 15 }>,
            )*
        ];
    };
}

#[cfg(not(all(target_arch = "x86_64", not(feature = "arm64-codegen"))))]
define_speculative_trampolines!(
    0, 16, 32, 48, 64, 80, 96, 112, 128, 144, 160, 176, 192, 208, 224, 240
);
