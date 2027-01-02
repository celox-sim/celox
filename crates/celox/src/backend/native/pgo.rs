//! Online JIT-PGO (Profile-Guided Optimization) controller for [`NativeBackend`].
//!
//! Works seamlessly for both fresh in-memory compilations and cached
//! [`NativeProgramImage`] loads without requiring external profile files:
//! 1. **Warmup**: Runs uninstrumented Tier 1 code (`DEFAULT_WARMUP_SLOTS`)
//!    while recording which dispatch entry points are actually active, so
//!    short tests incur zero PGO overhead.
//! 2. **Probing (~0.05 ms build, `DEFAULT_PROBE_SLOTS`)**: Installs tiny
//!    18-byte entry-counting trampolines (zero MIR decoding, zero full-function
//!    emission) on active dispatch slots to discover WHICH functions actually
//!    execute (`entry_count > 0`), eliminating dead/reset kernels upfront.
//! 3. **Instrumented Build (background)**: Zero-copy decodes ONLY the probed
//!    hot [`celox_backend_x86::native::pgo::PgoFunction`] blueprints and emits
//!    clobber-free `inc dword ptr [state + off]` block counters into a
//!    pre-reserved tail of `MemoryImage`.
//! 4. **Sampling**: Hot-swaps the instrumented pointers for a brief window
//!    (`DEFAULT_SAMPLE_SLOTS`, ~5 ms) to collect exact block/edge counts.
//! 5. **PGO Tier 2 Build (background)**: Immediately restores Tier 1 (zero
//!    instrumentation overhead during compilation), then re-emits the executed
//!    functions with 2-pass cold settle-guard coalescing (`S8->S64` and
//!    `S64->AVX MemoryRangeNonZero`) and topology-preserving 3-tier
//!    Hot/Warm/Cold ExtTSP layout + 64B L1i barrier.
//! 6. **Active**: Hot-swaps the PGO Tier 2 pointers into `ExternFunctionTable`,
//!    direct host entry hooks, and `PreparedProcess`, then frees all PGO
//!    blueprints and instrumented mappings.

#[cfg(all(target_arch = "x86_64", not(feature = "arm64-codegen")))]
mod imp {
    use std::sync::{Arc, mpsc};
    use std::thread::JoinHandle;
    use std::time::Instant;

    use celox_backend_x86::native::pgo::{
        DEFAULT_HOT_PCT, PgoEmitOptions, PgoEmitStats, PgoFunction, PgoInstrumentPlan,
        PgoProbeBase, emit_entry_probe_trampoline,
    };
    use celox_design::StateAddr as AbsoluteAddr;
    use serde::{Deserialize, Serialize};

    use crate::HashMap;
    use crate::backend::SimulatorErrorCode;
    use crate::backend::compile_cancel::{CompileCancel, cancelled};
    use crate::backend::memory_image::MemoryImage;
    use crate::backend::native::backend::{
        NativeEventImageRef, NativeSimFunc, SharedNativeCode, native_function_at,
    };
    use crate::backend::native::jit_mem::{JitCode, JitSymbol};

    /// Default scheduler slots / evaluations before starting PGO probing.
    const DEFAULT_WARMUP_SLOTS: u64 = 8_000;
    /// Minimum wall-clock runtime (ms) before triggering PGO probing so very
    /// short simulations (<25 ms, e.g. smoke tests) incur zero PGO overhead.
    /// Bypassed when `CELOX_PGO_WARMUP` is explicitly configured.
    const DEFAULT_MIN_WARMUP_MS: u64 = 25;
    /// Default scheduler slots spent running 18-byte entry-counting probes to
    /// identify which functions execute before decoding or instrumenting any.
    const DEFAULT_PROBE_SLOTS: u64 = 512;
    /// Default scheduler slots / evaluations spent collecting block counts.
    const DEFAULT_SAMPLE_SLOTS: u64 = 2_000;
    /// Slot stride between completion polls while background PGO compiles.
    const COMPILING_POLL_STRIDE: u64 = 4_096;

    /// Runtime configuration for online JIT-PGO.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub(crate) struct PgoConfig {
        pub enabled: bool,
        pub warmup_slots: u64,
        pub min_warmup_ms: u64,
        pub probe_slots: u64,
        pub sample_slots: u64,
        pub hot_pct: u64,
        pub report: bool,
    }

    impl Default for PgoConfig {
        fn default() -> Self {
            Self {
                enabled: true,
                warmup_slots: DEFAULT_WARMUP_SLOTS,
                min_warmup_ms: DEFAULT_MIN_WARMUP_MS,
                probe_slots: DEFAULT_PROBE_SLOTS,
                sample_slots: DEFAULT_SAMPLE_SLOTS,
                hot_pct: DEFAULT_HOT_PCT,
                report: false,
            }
        }
    }

    impl PgoConfig {
        #[expect(
            clippy::disallowed_methods,
            reason = "diagnostic/tuning env overrides for online JIT-PGO mirror CELOX_SPECULATIVE_2S_*"
        )]
        pub(crate) fn from_env() -> Self {
            let mut cfg = Self::default();
            if let Ok(val) = std::env::var("CELOX_PGO") {
                let trimmed = val.trim().to_ascii_lowercase();
                cfg.enabled = !matches!(trimmed.as_str(), "0" | "false" | "off" | "no");
            }
            if let Ok(val) = std::env::var("CELOX_PGO_WARMUP")
                && let Ok(parsed) = val.trim().parse::<u64>()
            {
                cfg.warmup_slots = parsed.max(1);
                cfg.min_warmup_ms = 0;
            }
            if let Ok(val) = std::env::var("CELOX_PGO_SAMPLE")
                && let Ok(parsed) = val.trim().parse::<u64>()
            {
                cfg.sample_slots = parsed.max(1);
            }
            if let Ok(val) = std::env::var("CELOX_PGO_HOT_PCT")
                && let Ok(parsed) = val.trim().parse::<u64>()
            {
                cfg.hot_pct = parsed.min(100);
            }
            if let Ok(val) = std::env::var("CELOX_PGO_REPORT") {
                let trimmed = val.trim().to_ascii_lowercase();
                cfg.report = !matches!(trimmed.as_str(), "" | "0" | "false" | "off" | "no");
            }
            cfg
        }
    }

    /// One extern-table kernel slot bound to a [`PgoEntry`].
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
    pub(in crate::backend::native) struct PgoKernelSlot {
        /// Index into `NativeRuntimeSchema::native_kernel_offsets`
        /// (`ExternFunctionTable` slot minus `extern_base`).
        pub kernel_index: usize,
        /// When true, the slot dispatches to `func_offset + region_entry_offset`.
        pub uses_region_entry: bool,
    }

    /// Dispatch metadata for one PGO-eligible function, stored in a compact
    /// index separate from the heavyweight [`PgoFunction`] MIR payload so
    /// unreachable or cold functions are never deserialized.
    #[derive(Clone, Serialize, Deserialize)]
    pub(in crate::backend::native) struct PgoEntryMeta {
        pub name: String,
        pub entry_offset: usize,
        pub region_entry_offset: Option<usize>,
        pub primary_entry_is_region: bool,
        pub probe_base: PgoProbeBase,
        pub kernel_slots: Vec<PgoKernelSlot>,
        pub is_comb: bool,
        pub process_indices: Vec<usize>,
        pub event_func_ids: Vec<usize>,
        pub event_comb_apply_ids: Vec<usize>,
        pub eval_only_addrs: Vec<AbsoluteAddr>,
        pub apply_addrs: Vec<AbsoluteAddr>,
    }

    impl PgoEntryMeta {
        fn is_reachable(&self, scheduler_unit: Option<usize>, usage: &PgoUsage) -> bool {
            if usage.scheduler
                && (!self.kernel_slots.is_empty()
                    || scheduler_unit.is_some_and(|su| self.process_indices.contains(&su)))
            {
                return true;
            }
            if usage.comb && self.is_comb {
                return true;
            }
            if self
                .event_func_ids
                .iter()
                .any(|id| usage.events.contains(id))
            {
                return true;
            }
            if self
                .event_comb_apply_ids
                .iter()
                .any(|id| usage.comb_applies.contains(id))
            {
                return true;
            }
            if self
                .process_indices
                .iter()
                .any(|id| usage.processes.contains(id))
            {
                return true;
            }
            if self
                .eval_only_addrs
                .iter()
                .any(|addr| usage.eval_onlies.contains(addr))
            {
                return true;
            }
            if self
                .apply_addrs
                .iter()
                .any(|addr| usage.applies.contains(addr))
            {
                return true;
            }
            false
        }
    }

    /// One decoded PGO-eligible function and its Tier 1 dispatch bindings.
    #[derive(Clone)]
    pub(in crate::backend::native) struct PgoEntry {
        pub meta: PgoEntryMeta,
        pub func: PgoFunction,
    }

    /// In-memory set of PGO-eligible functions for one compiled program.
    #[derive(Clone)]
    pub(in crate::backend::native) struct PgoProgram {
        pub scheduler_unit: Option<usize>,
        pub entries: Vec<PgoEntry>,
        pub total_counters: usize,
    }

    /// Zero-copy archive directory stored at the front of `pgo_archive`:
    /// `[index_len: u32 LE][postcard(PgoArchiveIndex)][concatenated func blobs]`.
    #[derive(Serialize, Deserialize)]
    struct PgoArchiveIndexEntry {
        meta: PgoEntryMeta,
        blob_start: usize,
        blob_len: usize,
    }

    #[derive(Serialize, Deserialize)]
    struct PgoArchiveIndex {
        scheduler_unit: Option<usize>,
        entries: Vec<PgoArchiveIndexEntry>,
    }

    /// Source of [`PgoProgram`] attached to [`SharedNativeCode`].
    #[derive(Clone)]
    pub(in crate::backend::native) enum PgoSource {
        InMemory(Arc<PgoProgram>),
        Archive(Arc<[u8]>),
    }

    /// Raw captured unit awaiting offset-based dispatch binding inside
    /// `assemble_program_image`.
    pub(in crate::backend::native) struct CapturedPgoUnit {
        pub name: String,
        pub offset: usize,
        pub region_entry_offset: Option<usize>,
        pub func: PgoFunction,
    }

    /// Execution-mode usage recorded during Warmup so probing and PGO only
    /// touch dispatch targets reachable from the active simulation mode.
    #[derive(Clone, Default)]
    struct PgoUsage {
        scheduler: bool,
        comb: bool,
        events: Vec<usize>,
        comb_applies: Vec<usize>,
        processes: Vec<usize>,
        eval_onlies: Vec<AbsoluteAddr>,
        applies: Vec<AbsoluteAddr>,
    }

    impl PgoUsage {
        fn is_empty(&self) -> bool {
            !self.scheduler
                && !self.comb
                && self.events.is_empty()
                && self.comb_applies.is_empty()
                && self.processes.is_empty()
                && self.eval_onlies.is_empty()
                && self.applies.is_empty()
        }
    }

    /// Bind captured Tier 1 [`PgoFunction`] units against the packed image's
    /// dispatch tables and compute the total counter reservation.
    #[allow(clippy::too_many_arguments)]
    pub(in crate::backend::native) fn build_pgo_program(
        captured: Vec<CapturedPgoUnit>,
        scheduler_unit: Option<usize>,
        comb_offset: usize,
        process_offsets: &[usize],
        id_to_event: &[NativeEventImageRef],
        eval_only_event_map: &HashMap<AbsoluteAddr, NativeEventImageRef>,
        apply_event_map: &HashMap<AbsoluteAddr, NativeEventImageRef>,
        native_kernel_offsets: &[usize],
    ) -> Option<PgoProgram> {
        let mut entries = Vec::with_capacity(captured.len());
        let mut total_counters = 0usize;

        for unit in captured {
            let entry_off = unit.offset;
            let region_off = unit.region_entry_offset.map(|r| entry_off + r);

            let mut kernel_slots = Vec::new();
            for (kernel_index, &koff) in native_kernel_offsets.iter().enumerate() {
                if Some(koff) == region_off {
                    kernel_slots.push(PgoKernelSlot {
                        kernel_index,
                        uses_region_entry: true,
                    });
                } else if koff == entry_off {
                    kernel_slots.push(PgoKernelSlot {
                        kernel_index,
                        uses_region_entry: false,
                    });
                }
            }

            let is_comb = comb_offset == entry_off;
            let process_indices: Vec<usize> = process_offsets
                .iter()
                .enumerate()
                .filter_map(|(i, &off)| (off == entry_off).then_some(i))
                .collect();
            let event_func_ids: Vec<usize> = id_to_event
                .iter()
                .filter_map(|ev| (ev.func_offset == entry_off).then_some(ev.id))
                .collect();
            let event_comb_apply_ids: Vec<usize> = id_to_event
                .iter()
                .filter_map(|ev| (ev.comb_apply_offset == Some(entry_off)).then_some(ev.id))
                .collect();
            let eval_only_addrs: Vec<AbsoluteAddr> = eval_only_event_map
                .iter()
                .filter_map(|(&addr, ev)| (ev.func_offset == entry_off).then_some(addr))
                .collect();
            let apply_addrs: Vec<AbsoluteAddr> = apply_event_map
                .iter()
                .filter_map(|(&addr, ev)| (ev.func_offset == entry_off).then_some(addr))
                .collect();

            if kernel_slots.is_empty()
                && !is_comb
                && process_indices.is_empty()
                && event_func_ids.is_empty()
                && event_comb_apply_ids.is_empty()
                && eval_only_addrs.is_empty()
                && apply_addrs.is_empty()
            {
                continue;
            }

            let plan = unit.func.plan_instrumentation();
            let primary_entry_is_region = unit.func.primary_entry_is_region();
            let probe_base = unit.func.probe_base();
            total_counters = total_counters.saturating_add(plan.num_counters());
            entries.push(PgoEntry {
                meta: PgoEntryMeta {
                    name: unit.name,
                    entry_offset: entry_off,
                    region_entry_offset: unit.region_entry_offset,
                    primary_entry_is_region,
                    probe_base,
                    kernel_slots,
                    is_comb,
                    process_indices,
                    event_func_ids,
                    event_comb_apply_ids,
                    eval_only_addrs,
                    apply_addrs,
                },
                func: unit.func,
            });
        }

        if entries.is_empty() || total_counters == 0 {
            return None;
        }
        Some(PgoProgram {
            scheduler_unit,
            entries,
            total_counters,
        })
    }

    /// Encode a [`PgoProgram`] into a zero-copy indexed archive:
    /// `[index_len: u32 LE][postcard(PgoArchiveIndex)][raw func blobs...]`.
    pub(in crate::backend::native) fn encode_pgo_program(program: &PgoProgram) -> Option<Vec<u8>> {
        let mut index_entries = Vec::with_capacity(program.entries.len());
        let mut blobs = Vec::new();
        for entry in &program.entries {
            let func_bytes = postcard::to_allocvec(&entry.func).ok()?;
            let blob_start = blobs.len();
            let blob_len = func_bytes.len();
            blobs.extend_from_slice(&func_bytes);
            index_entries.push(PgoArchiveIndexEntry {
                meta: entry.meta.clone(),
                blob_start,
                blob_len,
            });
        }
        let index = PgoArchiveIndex {
            scheduler_unit: program.scheduler_unit,
            entries: index_entries,
        };
        let index_bytes = postcard::to_allocvec(&index).ok()?;
        let index_len = u32::try_from(index_bytes.len()).ok()?;
        let mut out = Vec::with_capacity(4 + index_bytes.len() + blobs.len());
        out.extend_from_slice(&index_len.to_le_bytes());
        out.extend_from_slice(&index_bytes);
        out.extend_from_slice(&blobs);
        Some(out)
    }

    fn read_archive_index(bytes: &[u8]) -> Option<(PgoArchiveIndex, usize)> {
        if bytes.len() < 4 {
            return None;
        }
        let index_len = u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]) as usize;
        let payload_start = 4usize.checked_add(index_len)?;
        if payload_start > bytes.len() {
            return None;
        }
        let index = postcard::from_bytes::<PgoArchiveIndex>(&bytes[4..payload_start]).ok()?;
        Some((index, payload_start))
    }

    /// Read ONLY the compact metadata list (zero `PgoFunction` decoding!) and
    /// return `(scheduler_unit, metas, total_captured)`.
    fn read_metadata(source: &PgoSource) -> Option<(Option<usize>, Vec<PgoEntryMeta>)> {
        match source {
            PgoSource::InMemory(prog) => Some((
                prog.scheduler_unit,
                prog.entries.iter().map(|e| e.meta.clone()).collect(),
            )),
            PgoSource::Archive(bytes) => {
                let (index, _) = read_archive_index(bytes)?;
                Some((
                    index.scheduler_unit,
                    index.entries.into_iter().map(|e| e.meta).collect(),
                ))
            }
        }
    }

    /// Decode ONLY the entries at `selected_indices` (discovered hot by probing!).
    fn decode_selected_entries(
        source: &PgoSource,
        selected_indices: &[usize],
        cancel: &CompileCancel,
    ) -> Option<Vec<PgoEntry>> {
        match source {
            PgoSource::InMemory(prog) => {
                let mut out = Vec::with_capacity(selected_indices.len());
                for &idx in selected_indices {
                    out.push(prog.entries.get(idx)?.clone());
                }
                Some(out)
            }
            PgoSource::Archive(bytes) => {
                let (index, payload_start) = read_archive_index(bytes)?;
                let mut out = Vec::with_capacity(selected_indices.len());
                for &idx in selected_indices {
                    if cancelled(Some(cancel)) {
                        return None;
                    }
                    let item = index.entries.get(idx)?;
                    let start = payload_start.checked_add(item.blob_start)?;
                    let end = start.checked_add(item.blob_len)?;
                    let slice = bytes.get(start..end)?;
                    let func = postcard::from_bytes::<PgoFunction>(slice).ok()?;
                    out.push(PgoEntry {
                        meta: item.meta.clone(),
                        func,
                    });
                }
                Some(out)
            }
        }
    }

    /// Process-code handle passed to [`celox_runtime::backend::PreparedProcess`]
    /// so detached `CompiledScheduler` invocations retain the active PGO `JitCode`.
    pub(in crate::backend::native) struct PgoProcessCode {
        tier1: Arc<SharedNativeCode>,
        _jit: Arc<JitCode>,
        process_funcs: Vec<NativeSimFunc>,
    }

    // Safety: `JitCode` and `SharedNativeCode` are `Send + Sync`, and all
    // `process_funcs` point strictly into either `_jit` or `tier1`.
    unsafe impl Send for PgoProcessCode {}
    unsafe impl Sync for PgoProcessCode {}

    impl celox_runtime::backend::NativeProcessCode for PgoProcessCode {
        unsafe fn invoke(
            &self,
            index: usize,
            state: *mut u8,
            size: usize,
        ) -> Result<(), SimulatorErrorCode> {
            if size < self.tier1.layout().total_size {
                return Err(SimulatorErrorCode::InternalError);
            }
            let func = *self
                .process_funcs
                .get(index)
                .ok_or(SimulatorErrorCode::InternalError)?;
            // SAFETY: `_jit` and `tier1` remain alive for the entire invocation.
            unsafe { crate::backend::native::NativeBackend::call_raw(state, func) }
                .map_err(|error| self.tier1.lazy_error(error))
        }
    }

    /// Executable bundle produced by probing, instrumented emission, or PGO Tier 2.
    struct CompiledPgoBundle {
        _jit: Arc<JitCode>,
        extern_table: Option<crate::dpi::ExternFunctionTable>,
        process_code: Option<Arc<PgoProcessCode>>,
        comb: Option<NativeSimFunc>,
        events: Vec<Option<NativeSimFunc>>,
        comb_apply: Vec<Option<NativeSimFunc>>,
        eval_only: HashMap<AbsoluteAddr, NativeSimFunc>,
        apply: HashMap<AbsoluteAddr, NativeSimFunc>,
    }

    // Safety: All `NativeSimFunc` pointers refer strictly into `_jit`.
    unsafe impl Send for CompiledPgoBundle {}
    unsafe impl Sync for CompiledPgoBundle {}

    #[derive(Clone, Copy, Default)]
    struct InstTiming {
        probe_us: u64,
        total_ms: u64,
        decode_ms: u64,
        emit_ms: u64,
        jit_ms: u64,
        captured_funcs: usize,
        active_funcs: usize,
        probed_hot_funcs: usize,
    }

    struct InstrumentedBuild {
        entries: Vec<PgoEntry>,
        plans: Vec<PgoInstrumentPlan>,
        counter_slices: Vec<(usize, usize)>,
        bundle: CompiledPgoBundle,
        timing: InstTiming,
    }

    struct OptimizedBuild {
        bundle: CompiledPgoBundle,
        stats: Vec<(String, PgoEmitStats)>,
        total_ms: u64,
        emit_ms: u64,
        jit_ms: u64,
    }

    /// Wire dispatch patches (`ExternFunctionTable`, `PgoProcessCode`, direct
    /// host entries) from `(meta, host_fn, region_fn)` pairs sharing `jit`.
    fn wire_bundle(
        tier1: &Arc<SharedNativeCode>,
        jit: Arc<JitCode>,
        bound: &[(&PgoEntryMeta, NativeSimFunc, NativeSimFunc)],
    ) -> CompiledPgoBundle {
        let extern_base = tier1
            .program_image()
            .runtime_schema()
            .extern_functions
            .len();
        let mut slot_patches: Vec<(usize, usize)> = Vec::new();
        let mut comb = None;
        let mut events = vec![None; tier1.num_events()];
        let mut comb_apply = vec![None; tier1.num_events()];
        let mut eval_only = HashMap::default();
        let mut apply = HashMap::default();
        let mut process_funcs: Option<Vec<NativeSimFunc>> = None;

        for &(meta, host_fn, region_fn) in bound {
            for &slot in &meta.kernel_slots {
                let target_ptr = if slot.uses_region_entry {
                    region_fn as usize
                } else {
                    host_fn as usize
                };
                slot_patches.push((extern_base + slot.kernel_index, target_ptr));
            }
            if meta.is_comb {
                comb = Some(host_fn);
            }
            for &pid in &meta.process_indices {
                let funcs =
                    process_funcs.get_or_insert_with(|| tier1.process_funcs_slice().to_vec());
                if let Some(slot) = funcs.get_mut(pid) {
                    *slot = host_fn;
                }
            }
            for &eid in &meta.event_func_ids {
                if let Some(slot) = events.get_mut(eid) {
                    *slot = Some(host_fn);
                }
            }
            for &eid in &meta.event_comb_apply_ids {
                if let Some(slot) = comb_apply.get_mut(eid) {
                    *slot = Some(host_fn);
                }
            }
            for &addr in &meta.eval_only_addrs {
                eval_only.insert(addr, host_fn);
            }
            for &addr in &meta.apply_addrs {
                apply.insert(addr, host_fn);
            }
        }

        let extern_table = if slot_patches.is_empty() {
            None
        } else {
            let table = tier1.extern_functions().clone_private();
            for (slot, ptr) in slot_patches {
                table.set_slot(slot, ptr);
            }
            Some(table)
        };

        let process_code = process_funcs.map(|funcs| {
            Arc::new(PgoProcessCode {
                tier1: Arc::clone(tier1),
                _jit: Arc::clone(&jit),
                process_funcs: funcs,
            })
        });

        CompiledPgoBundle {
            _jit: jit,
            extern_table,
            process_code,
            comb,
            events,
            comb_apply,
            eval_only,
            apply,
        }
    }

    /// Build tiny 18-byte entry-counting trampolines for the reachable entries
    /// (zero MIR decoding, zero full-function assembly — typically < 100 us).
    fn build_probe_bundle(
        tier1: &Arc<SharedNativeCode>,
        metas: &[PgoEntryMeta],
        reachable_indices: &[usize],
        counter_base: i32,
    ) -> Option<CompiledPgoBundle> {
        if reachable_indices.is_empty() {
            return None;
        }
        let mut packed = Vec::with_capacity(reachable_indices.len() * 48);
        let mut offsets: Vec<(usize, usize, Option<usize>)> =
            Vec::with_capacity(reachable_indices.len());

        for (slot_idx, &meta_idx) in reachable_indices.iter().enumerate() {
            let meta = &metas[meta_idx];
            let counter_off = counter_base.checked_add(i32::try_from(slot_idx * 4).ok()?)?;

            let host_target = tier1.tier1_code_addr(meta.entry_offset)?;
            let host_stub = emit_entry_probe_trampoline(
                counter_off,
                host_target,
                meta.primary_entry_is_region,
                meta.probe_base,
            )
            .ok()?;
            let align_pad = (16 - (packed.len() % 16)) % 16;
            packed.resize(packed.len() + align_pad, 0xCC);
            let host_off = packed.len();
            packed.extend_from_slice(&host_stub);

            let region_off = if meta.kernel_slots.iter().any(|s| s.uses_region_entry) {
                let target_off = meta.entry_offset + meta.region_entry_offset.unwrap_or(0);
                let region_target = tier1.tier1_code_addr(target_off)?;
                let region_stub =
                    emit_entry_probe_trampoline(counter_off, region_target, true, meta.probe_base)
                        .ok()?;
                let pad = (16 - (packed.len() % 16)) % 16;
                packed.resize(packed.len() + pad, 0xCC);
                let off = packed.len();
                packed.extend_from_slice(&region_stub);
                Some(off)
            } else {
                None
            };

            offsets.push((meta_idx, host_off, region_off));
        }

        let jit = Arc::new(
            JitCode::new_named_with_symbols_profiled(&packed, "celox_pgo_probe", &[], false)
                .ok()?,
        );
        let mut bound = Vec::with_capacity(offsets.len());
        for &(meta_idx, host_off, region_off) in &offsets {
            let host_fn = native_function_at(&jit, host_off).ok()?;
            let region_fn = match region_off {
                Some(off) => native_function_at(&jit, off).ok()?,
                None => host_fn,
            };
            bound.push((&metas[meta_idx], host_fn, region_fn));
        }
        Some(wire_bundle(tier1, jit, &bound))
    }

    fn all_features_supported(
        emitted: &[(
            &PgoEntryMeta,
            celox_backend_x86::native::emit::EmitResult,
            String,
        )],
        supported_features: u8,
    ) -> bool {
        emitted
            .iter()
            .all(|(_, res, _)| res.required_image_features & !supported_features == 0)
    }

    /// Pack emitted functions into one executable `JitCode` mapping and wire
    /// all dispatch patches. When `color_l1i` is true, each function's entry
    /// is placed at the next unused 64-byte L1i cache set (`% 4096`, matching
    /// 4 KiB VIPT L1i page indexing) so intervening cold tails cannot pile
    /// multiple hot functions onto the same L1i sets.
    fn materialize_bundle(
        tier1: &Arc<SharedNativeCode>,
        emitted: &[(
            &PgoEntryMeta,
            celox_backend_x86::native::emit::EmitResult,
            String,
        )],
        bundle_name: &str,
        perf_map: bool,
        color_l1i: bool,
    ) -> Option<CompiledPgoBundle> {
        if emitted.is_empty() {
            return None;
        }
        let supported_features = celox_backend_x86::native::features::detected_image_feature_bits();
        if !all_features_supported(emitted, supported_features) {
            return None;
        }
        let mut packed = Vec::new();
        let mut symbols = Vec::new();
        let mut offsets = Vec::with_capacity(emitted.len());
        let mut hot_cursor = 0usize;

        for (_, res, sym_name) in emitted {
            let align_pad = if color_l1i {
                let target_mod = hot_cursor % 4096;
                let cur_mod = packed.len() % 4096;
                if target_mod >= cur_mod {
                    target_mod - cur_mod
                } else {
                    4096 - cur_mod + target_mod
                }
            } else {
                (64 - (packed.len() % 64)) % 64
            };
            packed.resize(packed.len() + align_pad, 0xCC);
            let base_offset = packed.len();
            packed.extend_from_slice(&res.code);
            offsets.push(base_offset);
            hot_cursor += res.hot_text_size.next_multiple_of(64);

            if perf_map {
                let text_end = res.text_size;
                let mut bbs = res.block_offsets.clone();
                bbs.sort_unstable_by_key(|&(_, off)| off);
                if bbs.is_empty() {
                    symbols.push(JitSymbol {
                        offset: base_offset,
                        size: text_end,
                        name: sym_name.clone(),
                    });
                } else {
                    for (idx, &(bid, start)) in bbs.iter().enumerate() {
                        let start = start as usize;
                        let end = bbs
                            .get(idx + 1)
                            .map(|&(_, next)| next as usize)
                            .unwrap_or(text_end);
                        if end > start {
                            symbols.push(JitSymbol {
                                offset: base_offset + start,
                                size: end - start,
                                name: format!("{sym_name}.bb{}", bid.0),
                            });
                        }
                    }
                }
            }
        }

        let jit = Arc::new(
            JitCode::new_named_with_symbols_profiled(&packed, bundle_name, &symbols, perf_map)
                .ok()?,
        );
        let mut bound = Vec::with_capacity(emitted.len());
        for ((meta, res, _), &base_off) in emitted.iter().zip(&offsets) {
            let host_fn = native_function_at(&jit, base_off).ok()?;
            let region_off = base_off + res.region_entry_offset.unwrap_or(0);
            let region_fn = native_function_at(&jit, region_off).ok()?;
            bound.push((*meta, host_fn, region_fn));
        }
        Some(wire_bundle(tier1, jit, &bound))
    }

    #[allow(clippy::too_many_arguments)]
    fn build_instrumented_worker(
        tier1: Arc<SharedNativeCode>,
        source: PgoSource,
        selected_indices: Vec<usize>,
        captured_funcs: usize,
        active_funcs: usize,
        probe_us: u64,
        counter_base: i32,
        cancel: CompileCancel,
    ) -> Option<InstrumentedBuild> {
        let total_start = Instant::now();
        if cancelled(Some(&cancel)) || selected_indices.is_empty() {
            return None;
        }
        let decode_start = Instant::now();
        let entries = decode_selected_entries(&source, &selected_indices, &cancel)?;
        let decode_ms = decode_start.elapsed().as_millis() as u64;

        let emit_start = Instant::now();
        let mut plans = Vec::with_capacity(entries.len());
        let mut counter_slices = Vec::with_capacity(entries.len());
        let mut emitted = Vec::with_capacity(entries.len());

        let mut next_counter = 0usize;
        for entry in &entries {
            if cancelled(Some(&cancel)) {
                return None;
            }
            let plan = entry.func.plan_instrumentation();
            let count = plan.num_counters();
            let base_off = counter_base.checked_add(i32::try_from(next_counter * 4).ok()?)?;
            let emission = entry
                .func
                .emit_instrumented(&plan, base_off, || cancelled(Some(&cancel)))
                .ok()?;
            counter_slices.push((next_counter, count));
            next_counter += count;
            plans.push(plan);
            emitted.push((
                &entry.meta,
                emission.native,
                format!("pgo_inst::{}", entry.meta.name),
            ));
        }
        let emit_ms = emit_start.elapsed().as_millis() as u64;

        let jit_start = Instant::now();
        let bundle = materialize_bundle(&tier1, &emitted, "celox_pgo_inst", false, false)?;
        let jit_ms = jit_start.elapsed().as_millis() as u64;
        let probed_hot_funcs = entries.len();
        Some(InstrumentedBuild {
            entries,
            plans,
            counter_slices,
            bundle,
            timing: InstTiming {
                probe_us,
                total_ms: total_start.elapsed().as_millis() as u64,
                decode_ms,
                emit_ms,
                jit_ms,
                captured_funcs,
                active_funcs,
                probed_hot_funcs,
            },
        })
    }

    #[allow(clippy::too_many_arguments)]
    fn build_optimized_worker(
        tier1: Arc<SharedNativeCode>,
        entries: Vec<PgoEntry>,
        plans: Vec<PgoInstrumentPlan>,
        counter_slices: Vec<(usize, usize)>,
        counters: Vec<u32>,
        options: PgoEmitOptions,
        perf_map: bool,
        cancel: CompileCancel,
    ) -> Option<OptimizedBuild> {
        let total_start = Instant::now();
        if cancelled(Some(&cancel)) {
            return None;
        }

        let mut hot_indices: Vec<(u64, usize)> = Vec::new();
        for (idx, &(start_idx, len)) in counter_slices.iter().enumerate() {
            let entry_cnt = u64::from(counters.get(start_idx).copied().unwrap_or(0));
            if entry_cnt > 0 && len > 0 {
                hot_indices.push((entry_cnt, idx));
            }
        }
        if hot_indices.is_empty() {
            return None;
        }
        hot_indices.sort_unstable_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));

        let emit_start = Instant::now();
        let mut emitted = Vec::with_capacity(hot_indices.len());
        let mut stats = Vec::with_capacity(hot_indices.len());
        for (_, idx) in hot_indices {
            if cancelled(Some(&cancel)) {
                return None;
            }
            let entry = &entries[idx];
            let (start_idx, len) = counter_slices[idx];
            let slice = &counters[start_idx..start_idx + len];
            let Some((emission, fn_stats)) = entry
                .func
                .emit_pgo(&plans[idx], slice, options, || cancelled(Some(&cancel)))
                .ok()?
            else {
                continue;
            };
            stats.push((entry.meta.name.clone(), fn_stats));
            emitted.push((
                &entry.meta,
                emission.native,
                format!("pgo::{}", entry.meta.name),
            ));
        }
        let emit_ms = emit_start.elapsed().as_millis() as u64;
        if emitted.is_empty() {
            return None;
        }

        let jit_start = Instant::now();
        let bundle = materialize_bundle(&tier1, &emitted, "celox_pgo_tier2", perf_map, true)?;
        let jit_ms = jit_start.elapsed().as_millis() as u64;
        Some(OptimizedBuild {
            bundle,
            stats,
            total_ms: total_start.elapsed().as_millis() as u64,
            emit_ms,
            jit_ms,
        })
    }

    enum PgoPhase {
        Disabled,
        Warmup {
            remaining: u64,
            started: Instant,
        },
        Probing {
            remaining: u64,
            reachable_indices: Vec<usize>,
            captured_funcs: usize,
            probe_us: u64,
            bundle: Box<CompiledPgoBundle>,
        },
        BuildingInstrumented {
            receiver: mpsc::Receiver<Option<InstrumentedBuild>>,
            cancel: CompileCancel,
            worker: Option<JoinHandle<()>>,
        },
        Sampling {
            remaining: u64,
            entries: Vec<PgoEntry>,
            plans: Vec<PgoInstrumentPlan>,
            counter_slices: Vec<(usize, usize)>,
            bundle: Box<CompiledPgoBundle>,
            inst_timing: InstTiming,
        },
        BuildingOptimized {
            receiver: mpsc::Receiver<Option<OptimizedBuild>>,
            cancel: CompileCancel,
            worker: Option<JoinHandle<()>>,
            inst_timing: InstTiming,
        },
        Active(Box<CompiledPgoBundle>),
    }

    /// Holds a detached transient PGO bundle (`Probing`/`Sampling`) alive until
    /// the caller restores the Tier 1 extern function table pointer in the
    /// state header, preventing any dangling extern-table reference on teardown.
    pub(crate) struct RetiredPgoBundle(#[allow(dead_code)] Box<CompiledPgoBundle>);

    /// Per-instance online JIT-PGO state machine owned by [`NativeBackend`].
    pub(crate) struct PgoState {
        config: PgoConfig,
        tier1: Arc<SharedNativeCode>,
        counter_base: usize,
        counter_bytes: usize,
        usage: PgoUsage,
        phase: PgoPhase,
    }

    impl Drop for PgoState {
        fn drop(&mut self) {
            self.stop_worker();
        }
    }

    impl PgoState {
        pub(crate) fn new(tier1: Arc<SharedNativeCode>, capacity_bytes: usize) -> Self {
            let config = PgoConfig::from_env();
            let counter_base = tier1.native_memory_size.next_multiple_of(64);
            let counter_bytes = tier1.pgo_counter_bytes();
            let counter_end = counter_base.checked_add(counter_bytes);
            let fits_i32 = counter_end.is_some_and(|end| i32::try_from(end).is_ok());
            let fits_cap = counter_end.is_some_and(|end| end <= capacity_bytes);

            let can_run = config.enabled
                && counter_bytes > 0
                && fits_i32
                && fits_cap
                && tier1.pgo_source().is_some()
                && tier1.speculative_source().is_none()
                && !tier1.has_parallel_lanes();

            let phase = if can_run {
                PgoPhase::Warmup {
                    remaining: config.warmup_slots,
                    started: Instant::now(),
                }
            } else {
                PgoPhase::Disabled
            };

            Self {
                config,
                tier1,
                counter_base,
                counter_bytes,
                usage: PgoUsage::default(),
                phase,
            }
        }

        pub(crate) fn update_tier1(&mut self, tier1: Arc<SharedNativeCode>, capacity_bytes: usize) {
            self.stop_worker();
            *self = Self::new(tier1, capacity_bytes);
        }

        /// Stop any background PGO worker and retire transient Probing/Sampling
        /// bundles. Returns the retired bundle when one was actively installed
        /// so the caller can reinstall the Tier 1 extern table before dropping
        /// its executable mapping and extern table storage.
        pub(crate) fn finish_run(&mut self) -> Option<RetiredPgoBundle> {
            self.stop_worker();
            match self.phase {
                PgoPhase::Probing { .. } | PgoPhase::Sampling { .. } => {
                    let old = std::mem::replace(&mut self.phase, PgoPhase::Disabled);
                    let bundle = match old {
                        PgoPhase::Probing { bundle, .. } | PgoPhase::Sampling { bundle, .. } => {
                            bundle
                        }
                        _ => unreachable!(),
                    };
                    Some(RetiredPgoBundle(bundle))
                }
                PgoPhase::BuildingInstrumented { .. } | PgoPhase::BuildingOptimized { .. } => {
                    self.phase = PgoPhase::Disabled;
                    None
                }
                PgoPhase::Disabled | PgoPhase::Warmup { .. } | PgoPhase::Active(_) => None,
            }
        }

        #[cfg(test)]
        pub(crate) fn force_enter_probing_for_test(&mut self, memory: &mut MemoryImage) -> bool {
            self.enter_probing(memory)
        }

        #[inline]
        fn in_warmup(&self) -> bool {
            matches!(self.phase, PgoPhase::Warmup { .. })
        }

        #[inline]
        pub(crate) fn note_compiled_scheduler(&mut self) {
            if self.in_warmup() {
                self.usage.scheduler = true;
            }
        }

        #[inline]
        pub(crate) fn note_comb(&mut self) {
            if self.in_warmup() {
                self.usage.comb = true;
            }
        }

        #[inline]
        pub(crate) fn note_event(&mut self, id: usize) {
            if self.in_warmup() && !self.usage.events.contains(&id) {
                self.usage.events.push(id);
            }
        }

        #[inline]
        pub(crate) fn note_comb_apply(&mut self, id: usize) {
            if self.in_warmup() && !self.usage.comb_applies.contains(&id) {
                self.usage.comb_applies.push(id);
            }
        }

        #[inline]
        pub(crate) fn note_process(&mut self, id: usize) {
            if self.in_warmup() && !self.usage.processes.contains(&id) {
                self.usage.processes.push(id);
            }
        }

        #[inline]
        pub(crate) fn note_eval_only(&mut self, addr: AbsoluteAddr) {
            if self.in_warmup() && !self.usage.eval_onlies.contains(&addr) {
                self.usage.eval_onlies.push(addr);
            }
        }

        #[inline]
        pub(crate) fn note_apply(&mut self, addr: AbsoluteAddr) {
            if self.in_warmup() && !self.usage.applies.contains(&addr) {
                self.usage.applies.push(addr);
            }
        }

        fn stop_worker(&mut self) {
            match &mut self.phase {
                PgoPhase::BuildingInstrumented { cancel, worker, .. }
                | PgoPhase::BuildingOptimized { cancel, worker, .. } => {
                    cancel.cancel();
                    if let Some(handle) = worker.take() {
                        let _ = handle.join();
                    }
                }
                _ => {}
            }
        }

        /// Compiled-scheduler batch budget requested by the PGO state machine.
        pub(crate) fn scheduler_budget(&self) -> u64 {
            match &self.phase {
                PgoPhase::Disabled | PgoPhase::Active(_) => u64::MAX,
                PgoPhase::Warmup { remaining, .. }
                | PgoPhase::Probing { remaining, .. }
                | PgoPhase::Sampling { remaining, .. } => (*remaining).max(1),
                PgoPhase::BuildingInstrumented { .. } | PgoPhase::BuildingOptimized { .. } => {
                    COMPILING_POLL_STRIDE
                }
            }
        }

        /// Advance PGO warmup/probing/sampling/promotion after `slots`
        /// scheduler slots (or direct invocations). Returns `true` when the
        /// active extern table changed and the caller must call
        /// `install_extern_functions()`.
        pub(crate) fn poll_and_advance(&mut self, slots: u64, memory: &mut MemoryImage) -> bool {
            match &mut self.phase {
                PgoPhase::Disabled | PgoPhase::Active(_) => false,
                PgoPhase::Warmup { remaining, started } => {
                    *remaining = remaining.saturating_sub(slots);
                    if *remaining == 0 {
                        if self.config.min_warmup_ms > 0
                            && (started.elapsed().as_millis() as u64) < self.config.min_warmup_ms
                        {
                            *remaining = COMPILING_POLL_STRIDE;
                            return false;
                        }
                        return self.enter_probing(memory);
                    }
                    false
                }
                PgoPhase::Probing { remaining, .. } => {
                    *remaining = remaining.saturating_sub(slots);
                    if *remaining == 0 {
                        self.finish_probing_and_build_instrumented(memory);
                        // Restored Tier 1 extern table while instrumented code builds.
                        return true;
                    }
                    false
                }
                PgoPhase::BuildingInstrumented { receiver, .. } => match receiver.try_recv() {
                    Ok(Some(built)) => {
                        self.stop_worker();
                        self.enter_sampling(built, memory)
                    }
                    Ok(None) | Err(mpsc::TryRecvError::Disconnected) => {
                        self.stop_worker();
                        self.phase = PgoPhase::Disabled;
                        false
                    }
                    Err(mpsc::TryRecvError::Empty) => false,
                },
                PgoPhase::Sampling { remaining, .. } => {
                    *remaining = remaining.saturating_sub(slots);
                    if *remaining == 0 {
                        self.finish_sampling_and_build_pgo(memory);
                        // Restored Tier 1 extern table while Tier 2 compiles.
                        return true;
                    }
                    false
                }
                PgoPhase::BuildingOptimized {
                    receiver,
                    inst_timing,
                    ..
                } => {
                    let timing = *inst_timing;
                    match receiver.try_recv() {
                        Ok(Some(built)) => {
                            self.stop_worker();
                            if self.config.report {
                                self.print_report(timing, &built);
                            }
                            self.phase = PgoPhase::Active(Box::new(built.bundle));
                            true
                        }
                        Ok(None) | Err(mpsc::TryRecvError::Disconnected) => {
                            self.stop_worker();
                            self.phase = PgoPhase::Disabled;
                            false
                        }
                        Err(mpsc::TryRecvError::Empty) => false,
                    }
                }
            }
        }

        fn ensure_counter_region(&self, memory: &mut MemoryImage, num_u32: usize) -> bool {
            let bytes_needed = num_u32.saturating_mul(4);
            if bytes_needed > self.counter_bytes {
                return false;
            }
            let needed_end = self.counter_base + bytes_needed;
            let needed_words = needed_end.div_ceil(8) + 1;
            if needed_words > memory.capacity_words() {
                return false;
            }
            if needed_words > memory.len_words() {
                memory.resize_zeroed_within_capacity(needed_words);
            }
            let raw = memory.as_mut_bytes();
            if raw.len() < needed_end {
                return false;
            }
            raw[self.counter_base..needed_end].fill(0);
            true
        }

        fn enter_probing(&mut self, memory: &mut MemoryImage) -> bool {
            let t0 = Instant::now();
            let Some(source) = self.tier1.pgo_source() else {
                self.phase = PgoPhase::Disabled;
                return false;
            };
            let Ok(counter_base) = i32::try_from(self.counter_base) else {
                self.phase = PgoPhase::Disabled;
                return false;
            };
            let Some((scheduler_unit, metas)) = read_metadata(source) else {
                self.phase = PgoPhase::Disabled;
                return false;
            };
            let captured_funcs = metas.len();
            let filter_all = self.usage.is_empty();
            let mut reachable_indices: Vec<usize> = metas
                .iter()
                .enumerate()
                .filter_map(|(i, m)| {
                    (filter_all || m.is_reachable(scheduler_unit, &self.usage)).then_some(i)
                })
                .collect();
            if reachable_indices.is_empty() {
                reachable_indices = (0..captured_funcs).collect();
            }
            if !self.ensure_counter_region(memory, reachable_indices.len()) {
                self.phase = PgoPhase::Disabled;
                return false;
            }
            let Some(bundle) =
                build_probe_bundle(&self.tier1, &metas, &reachable_indices, counter_base)
            else {
                self.phase = PgoPhase::Disabled;
                return false;
            };
            self.usage = PgoUsage::default();
            let probe_us = t0.elapsed().as_micros() as u64;
            self.phase = PgoPhase::Probing {
                remaining: self.config.probe_slots,
                reachable_indices,
                captured_funcs,
                probe_us,
                bundle: Box::new(bundle),
            };
            true
        }

        fn finish_probing_and_build_instrumented(&mut self, memory: &mut MemoryImage) {
            let old = std::mem::replace(&mut self.phase, PgoPhase::Disabled);
            let PgoPhase::Probing {
                reachable_indices,
                captured_funcs,
                probe_us,
                ..
            } = old
            else {
                return;
            };

            let active_funcs = reachable_indices.len();
            let raw = memory.as_mut_bytes();
            let mut selected_indices = Vec::new();
            for (slot_idx, &meta_idx) in reachable_indices.iter().enumerate() {
                let off = self.counter_base + slot_idx * 4;
                let count = raw
                    .get(off..off + 4)
                    .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
                    .unwrap_or(0);
                if count > 0 {
                    selected_indices.push(meta_idx);
                }
            }
            if selected_indices.is_empty() {
                return;
            }

            let Some(source) = self.tier1.pgo_source().cloned() else {
                return;
            };
            let Ok(counter_base) = i32::try_from(self.counter_base) else {
                return;
            };
            let tier1 = Arc::clone(&self.tier1);
            let cancel = CompileCancel::new();
            let worker_cancel = cancel.clone();
            let (tx, rx) = mpsc::channel();
            let handle = std::thread::Builder::new()
                .name("celox-pgo-inst".into())
                .spawn(move || {
                    let res = build_instrumented_worker(
                        tier1,
                        source,
                        selected_indices,
                        captured_funcs,
                        active_funcs,
                        probe_us,
                        counter_base,
                        worker_cancel,
                    );
                    let _ = tx.send(res);
                });
            if let Ok(worker) = handle {
                self.phase = PgoPhase::BuildingInstrumented {
                    receiver: rx,
                    cancel,
                    worker: Some(worker),
                };
            }
        }

        fn enter_sampling(&mut self, built: InstrumentedBuild, memory: &mut MemoryImage) -> bool {
            let num_counters = built
                .counter_slices
                .last()
                .map_or(0, |&(start, len)| start + len);
            if !self.ensure_counter_region(memory, num_counters) {
                self.phase = PgoPhase::Disabled;
                return false;
            }

            self.phase = PgoPhase::Sampling {
                remaining: self.config.sample_slots,
                entries: built.entries,
                plans: built.plans,
                counter_slices: built.counter_slices,
                bundle: Box::new(built.bundle),
                inst_timing: built.timing,
            };
            true
        }

        fn finish_sampling_and_build_pgo(&mut self, memory: &mut MemoryImage) {
            let old = std::mem::replace(&mut self.phase, PgoPhase::Disabled);
            let PgoPhase::Sampling {
                entries,
                plans,
                counter_slices,
                inst_timing,
                ..
            } = old
            else {
                return;
            };

            let num_counters = counter_slices.last().map_or(0, |&(start, len)| start + len);
            let raw = memory.as_mut_bytes();
            let mut counters = Vec::with_capacity(num_counters);
            for i in 0..num_counters {
                let off = self.counter_base + i * 4;
                let val = raw
                    .get(off..off + 4)
                    .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
                    .unwrap_or(0);
                counters.push(val);
            }

            let tier1 = Arc::clone(&self.tier1);
            let perf_map = tier1.perf_map_enabled();
            let options = PgoEmitOptions {
                hot_pct: self.config.hot_pct,
                need_block_offsets: perf_map || self.config.report,
            };
            let cancel = CompileCancel::new();
            let worker_cancel = cancel.clone();
            let (tx, rx) = mpsc::channel();
            let handle = std::thread::Builder::new()
                .name("celox-pgo-opt".into())
                .spawn(move || {
                    let res = build_optimized_worker(
                        tier1,
                        entries,
                        plans,
                        counter_slices,
                        counters,
                        options,
                        perf_map,
                        worker_cancel,
                    );
                    let _ = tx.send(res);
                });
            if let Ok(worker) = handle {
                self.phase = PgoPhase::BuildingOptimized {
                    receiver: rx,
                    cancel,
                    worker: Some(worker),
                    inst_timing,
                };
            }
        }

        fn print_report(&self, inst: InstTiming, built: &OptimizedBuild) {
            let total_hot_bytes: usize = built.stats.iter().map(|(_, s)| s.hot_text_bytes).sum();
            let total_bytes: usize = built.stats.iter().map(|(_, s)| s.total_text_bytes).sum();
            let total_hot_bbs: usize = built.stats.iter().map(|(_, s)| s.hot_blocks).sum();
            let total_warm_bbs: usize = built.stats.iter().map(|(_, s)| s.warm_blocks).sum();
            let total_cold_bbs: usize = built.stats.iter().map(|(_, s)| s.cold_blocks).sum();
            let total_bbs: usize = built.stats.iter().map(|(_, s)| s.total_blocks).sum();
            let total_s8: usize = built.stats.iter().map(|(_, s)| s.coalesced_s8_guards).sum();
            let total_s64: usize = built
                .stats
                .iter()
                .map(|(_, s)| s.coalesced_s64_guards)
                .sum();
            let total_elim_pub: usize = built
                .stats
                .iter()
                .map(|(_, s)| s.eliminated_pub_branches)
                .sum();
            let total_elim_cmov: usize = built
                .stats
                .iter()
                .map(|(_, s)| s.eliminated_cmov_branches)
                .sum();
            let total_unpred: usize = built
                .stats
                .iter()
                .map(|(_, s)| s.unpredictable_branches)
                .sum();
            let total_cmov: usize = built
                .stats
                .iter()
                .map(|(_, s)| s.cmov_candidate_diamonds)
                .sum();
            let total_pub: usize = built.stats.iter().map(|(_, s)| s.unpred_pub_only).sum();
            let total_spub: usize = built
                .stats
                .iter()
                .map(|(_, s)| s.unpred_store_and_pub)
                .sum();
            let total_st: usize = built.stats.iter().map(|(_, s)| s.unpred_single_store).sum();
            let total_guard: usize = built.stats.iter().map(|(_, s)| s.unpred_settle_guard).sum();
            use std::io::Write;
            let mut err = std::io::stderr();
            let _ = writeln!(
                err,
                "CELOX_PGO_REPORT funcs={}/{}/{}/{} hot_pct={}% probe_us={} inst_ms={}(dec={},emit={},jit={}) opt_ms={}(emit={},jit={}) bbs=H{}/W{}/C{}/{} ({:.1}% hot) hot_bytes={:.1}KiB/{:.1}KiB ({:.1}%) coal=s8:{}+s64:{} elim=pub:{}+cmov:{} unpred={}(pub={},st+pub={},st={},guard={},cmov={})",
                built.stats.len(),
                inst.probed_hot_funcs,
                inst.active_funcs,
                inst.captured_funcs,
                self.config.hot_pct,
                inst.probe_us,
                inst.total_ms,
                inst.decode_ms,
                inst.emit_ms,
                inst.jit_ms,
                built.total_ms,
                built.emit_ms,
                built.jit_ms,
                total_hot_bbs,
                total_warm_bbs,
                total_cold_bbs,
                total_bbs,
                100.0 * total_hot_bbs as f64 / total_bbs.max(1) as f64,
                total_hot_bytes as f64 / 1024.0,
                total_bytes as f64 / 1024.0,
                100.0 * total_hot_bytes as f64 / total_bytes.max(1) as f64,
                total_s8,
                total_s64,
                total_elim_pub,
                total_elim_cmov,
                total_unpred,
                total_pub,
                total_spub,
                total_st,
                total_guard,
                total_cmov,
            );
            for (name, s) in &built.stats {
                let _ = writeln!(
                    err,
                    "  PGO_FN {:40} entries={:6} H/W/C={:4}/{:4}/{:4} ({:4.1}%) hot={:6.1}KiB/{:6.1}KiB ({:4.1}%) coal=s8:{}+s64:{} unpred={}({})",
                    name,
                    s.entry_count,
                    s.hot_blocks,
                    s.warm_blocks,
                    s.cold_blocks,
                    100.0 * s.hot_blocks as f64 / s.total_blocks.max(1) as f64,
                    s.hot_text_bytes as f64 / 1024.0,
                    s.total_text_bytes as f64 / 1024.0,
                    100.0 * s.hot_text_bytes as f64 / s.total_text_bytes.max(1) as f64,
                    s.coalesced_s8_guards,
                    s.coalesced_s64_guards,
                    s.unpredictable_branches,
                    s.cmov_candidate_diamonds,
                );
            }
        }

        #[inline]
        fn active_bundle(&self) -> Option<&CompiledPgoBundle> {
            match &self.phase {
                PgoPhase::Probing { bundle, .. }
                | PgoPhase::Sampling { bundle, .. }
                | PgoPhase::Active(bundle) => Some(bundle),
                _ => None,
            }
        }

        #[inline]
        pub(crate) fn active_extern_table_ptr(&self) -> Option<*const usize> {
            self.active_bundle()?
                .extern_table
                .as_ref()
                .map(|table| table.as_ptr())
        }

        #[inline]
        pub(crate) fn active_process_code(
            &self,
        ) -> Option<Arc<dyn celox_runtime::backend::NativeProcessCode>> {
            self.active_bundle()?
                .process_code
                .as_ref()
                .map(|code| Arc::clone(code) as Arc<dyn celox_runtime::backend::NativeProcessCode>)
        }

        #[inline]
        pub(crate) fn active_process(&self, index: usize) -> Option<NativeSimFunc> {
            self.active_bundle()?
                .process_code
                .as_ref()?
                .process_funcs
                .get(index)
                .copied()
        }

        #[inline]
        pub(crate) fn active_comb(&self) -> Option<NativeSimFunc> {
            self.active_bundle()?.comb
        }

        #[inline]
        pub(crate) fn active_event(&self, event_id: usize) -> Option<NativeSimFunc> {
            self.active_bundle()?
                .events
                .get(event_id)
                .copied()
                .flatten()
        }

        #[inline]
        pub(crate) fn active_comb_apply(&self, event_id: usize) -> Option<NativeSimFunc> {
            self.active_bundle()?
                .comb_apply
                .get(event_id)
                .copied()
                .flatten()
        }

        #[inline]
        pub(crate) fn active_eval_only(&self, addr: &AbsoluteAddr) -> Option<NativeSimFunc> {
            self.active_bundle()?.eval_only.get(addr).copied()
        }

        #[inline]
        pub(crate) fn active_apply(&self, addr: &AbsoluteAddr) -> Option<NativeSimFunc> {
            self.active_bundle()?.apply.get(addr).copied()
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn zero_copy_archive_roundtrips_metadata_and_selected_entries() {
            let meta0 = PgoEntryMeta {
                name: "eval_comb".to_string(),
                entry_offset: 64,
                region_entry_offset: Some(32),
                primary_entry_is_region: false,
                probe_base: PgoProbeBase::Rbp,
                kernel_slots: vec![PgoKernelSlot {
                    kernel_index: 0,
                    uses_region_entry: true,
                }],
                is_comb: true,
                process_indices: Vec::new(),
                event_func_ids: Vec::new(),
                event_comb_apply_ids: Vec::new(),
                eval_only_addrs: Vec::new(),
                apply_addrs: Vec::new(),
            };
            let meta1 = PgoEntryMeta {
                name: "process[1]".to_string(),
                entry_offset: 4096,
                region_entry_offset: None,
                primary_entry_is_region: false,
                probe_base: PgoProbeBase::Rbp,
                kernel_slots: Vec::new(),
                is_comb: false,
                process_indices: vec![1],
                event_func_ids: Vec::new(),
                event_comb_apply_ids: Vec::new(),
                eval_only_addrs: Vec::new(),
                apply_addrs: Vec::new(),
            };
            let index = PgoArchiveIndex {
                scheduler_unit: Some(1),
                entries: vec![
                    PgoArchiveIndexEntry {
                        meta: meta0.clone(),
                        blob_start: 0,
                        blob_len: 3,
                    },
                    PgoArchiveIndexEntry {
                        meta: meta1.clone(),
                        blob_start: 3,
                        blob_len: 2,
                    },
                ],
            };
            let index_bytes = postcard::to_allocvec(&index).expect("encode index");
            let mut raw = Vec::new();
            raw.extend_from_slice(&(index_bytes.len() as u32).to_le_bytes());
            raw.extend_from_slice(&index_bytes);
            raw.extend_from_slice(&[1, 2, 3, 4, 5]);

            let source = PgoSource::Archive(Arc::from(raw.as_slice()));
            let (sched_unit, metas) = read_metadata(&source).expect("read metadata");
            assert_eq!(sched_unit, Some(1));
            assert_eq!(metas.len(), 2);
            assert_eq!(metas[0].name, "eval_comb");
            assert_eq!(metas[1].name, "process[1]");

            let sched_usage = PgoUsage {
                scheduler: true,
                ..PgoUsage::default()
            };
            assert!(metas[0].is_reachable(sched_unit, &sched_usage));
            assert!(metas[1].is_reachable(sched_unit, &sched_usage));

            let comb_only_usage = PgoUsage {
                comb: true,
                ..PgoUsage::default()
            };
            assert!(metas[0].is_reachable(sched_unit, &comb_only_usage));
            assert!(!metas[1].is_reachable(sched_unit, &comb_only_usage));
        }

        #[test]
        fn rejects_reemitted_bundle_requiring_unsupported_host_isa_features() {
            let meta = PgoEntryMeta {
                name: "eval_comb".to_string(),
                entry_offset: 0,
                region_entry_offset: None,
                primary_entry_is_region: false,
                probe_base: PgoProbeBase::Rbp,
                kernel_slots: Vec::new(),
                is_comb: true,
                process_indices: Vec::new(),
                event_func_ids: Vec::new(),
                event_comb_apply_ids: Vec::new(),
                eval_only_addrs: Vec::new(),
                apply_addrs: Vec::new(),
            };
            let avx_bit = 1u8 << 1;
            let bmi2_bit = 1u8 << 0;
            let emit_res = celox_backend_x86::native::emit::EmitResult {
                code: vec![0xC3],
                text_size: 1,
                hot_text_size: 1,
                region_entry_offset: None,
                block_offsets: Vec::new(),
                required_state_size: 0,
                frame_size: 0,
                required_image_features: avx_bit,
            };
            let emitted = [(&meta, emit_res, "pgo::eval_comb".to_string())];

            assert!(!all_features_supported(&emitted, 0));
            assert!(!all_features_supported(&emitted, bmi2_bit));
            assert!(all_features_supported(&emitted, avx_bit));
            assert!(all_features_supported(&emitted, avx_bit | bmi2_bit));
        }
    }
}

#[cfg(not(all(target_arch = "x86_64", not(feature = "arm64-codegen"))))]
mod imp {
    use std::sync::Arc;

    use celox_design::StateAddr as AbsoluteAddr;

    use crate::backend::memory_image::MemoryImage;
    use crate::backend::native::backend::{NativeSimFunc, SharedNativeCode};

    pub(crate) struct RetiredPgoBundle;

    pub(crate) struct PgoState;

    impl PgoState {
        pub(crate) fn new(_tier1: Arc<SharedNativeCode>, _capacity_bytes: usize) -> Self {
            Self
        }

        pub(crate) fn update_tier1(
            &mut self,
            _tier1: Arc<SharedNativeCode>,
            _capacity_bytes: usize,
        ) {
        }

        pub(crate) fn finish_run(&mut self) -> Option<RetiredPgoBundle> {
            None
        }

        #[inline]
        pub(crate) fn note_compiled_scheduler(&mut self) {}

        #[inline]
        pub(crate) fn note_comb(&mut self) {}

        #[inline]
        pub(crate) fn note_event(&mut self, _id: usize) {}

        #[inline]
        pub(crate) fn note_comb_apply(&mut self, _id: usize) {}

        #[inline]
        pub(crate) fn note_process(&mut self, _id: usize) {}

        #[inline]
        pub(crate) fn note_eval_only(&mut self, _addr: AbsoluteAddr) {}

        #[inline]
        pub(crate) fn note_apply(&mut self, _addr: AbsoluteAddr) {}

        #[inline]
        pub(crate) fn scheduler_budget(&self) -> u64 {
            u64::MAX
        }

        #[inline]
        pub(crate) fn poll_and_advance(&mut self, _slots: u64, _memory: &mut MemoryImage) -> bool {
            false
        }

        #[inline]
        pub(crate) fn active_extern_table_ptr(&self) -> Option<*const usize> {
            None
        }

        #[inline]
        pub(crate) fn active_process_code(
            &self,
        ) -> Option<Arc<dyn celox_runtime::backend::NativeProcessCode>> {
            None
        }

        #[inline]
        pub(crate) fn active_process(&self, _index: usize) -> Option<NativeSimFunc> {
            None
        }

        #[inline]
        pub(crate) fn active_comb(&self) -> Option<NativeSimFunc> {
            None
        }

        #[inline]
        pub(crate) fn active_event(&self, _event_id: usize) -> Option<NativeSimFunc> {
            None
        }

        #[inline]
        pub(crate) fn active_comb_apply(&self, _event_id: usize) -> Option<NativeSimFunc> {
            None
        }

        #[inline]
        pub(crate) fn active_eval_only(&self, _addr: &AbsoluteAddr) -> Option<NativeSimFunc> {
            None
        }

        #[inline]
        pub(crate) fn active_apply(&self, _addr: &AbsoluteAddr) -> Option<NativeSimFunc> {
            None
        }
    }
}

pub(crate) use imp::*;

#[cfg(any(
    feature = "x86_64-codegen",
    all(target_arch = "x86_64", not(feature = "arm64-codegen"))
))]
pub(in crate::backend::native) mod aot {
    use celox_backend_x86::native::pgo::{AotPgoInstrumentMeta, DEFAULT_HOT_PCT, PgoEmitStats};
    use serde::{Deserialize, Serialize};

    /// One instrumented function recorded in a `--pgo-profile-generate` image.
    #[derive(Clone, Debug, Serialize, Deserialize)]
    pub(in crate::backend::native) struct AotPgoGenerateImageEntry {
        pub meta: AotPgoInstrumentMeta,
        /// Start index (in `u64` elements) within the shared counter buffer.
        pub counter_start: usize,
    }

    /// Compact metadata serialized into `NativeProgramImage::aot_pgo_generate_meta`
    /// so `NativeBackend::export_pgo_profile` can reconstruct exact `u64` block
    /// counts without retaining MIR blueprints.
    #[derive(Clone, Debug, Serialize, Deserialize)]
    pub(in crate::backend::native) struct AotPgoGenerateImageMeta {
        pub total_counters: usize,
        pub entries: Vec<AotPgoGenerateImageEntry>,
    }

    pub(in crate::backend::native) fn encode_generate_meta(
        meta: &AotPgoGenerateImageMeta,
    ) -> Option<Vec<u8>> {
        postcard::to_allocvec(meta).ok()
    }

    #[cfg(all(target_arch = "x86_64", not(feature = "arm64-codegen")))]
    pub(in crate::backend::native) fn decode_generate_meta(
        bytes: &[u8],
    ) -> Option<AotPgoGenerateImageMeta> {
        postcard::from_bytes(bytes).ok()
    }

    /// Read `CELOX_PGO_HOT_PCT` (defaults to `DEFAULT_HOT_PCT`).
    #[expect(
        clippy::disallowed_methods,
        reason = "diagnostic/tuning env override shared with online JIT-PGO"
    )]
    pub(in crate::backend::native) fn hot_pct_from_env() -> u64 {
        std::env::var("CELOX_PGO_HOT_PCT")
            .ok()
            .and_then(|val| val.trim().parse::<u64>().ok())
            .map_or(DEFAULT_HOT_PCT, |parsed| parsed.min(100))
    }

    /// Read `CELOX_PGO_REPORT` (defaults to `false`).
    #[expect(
        clippy::disallowed_methods,
        reason = "diagnostic reporting env override shared with online JIT-PGO"
    )]
    pub(in crate::backend::native) fn report_enabled_from_env() -> bool {
        std::env::var("CELOX_PGO_REPORT").ok().is_some_and(|val| {
            let trimmed = val.trim().to_ascii_lowercase();
            !matches!(trimmed.as_str(), "" | "0" | "false" | "off" | "no")
        })
    }

    /// Emit a summary of AOT PGO compilation statistics to stderr when
    /// `CELOX_PGO_REPORT=1` is active.
    pub(in crate::backend::native) fn print_aot_report(
        hot_pct: u64,
        total_funcs: usize,
        stats: &[(String, PgoEmitStats)],
    ) {
        let total_hot_bytes: usize = stats.iter().map(|(_, s)| s.hot_text_bytes).sum();
        let total_bytes: usize = stats.iter().map(|(_, s)| s.total_text_bytes).sum();
        let total_hot_bbs: usize = stats.iter().map(|(_, s)| s.hot_blocks).sum();
        let total_warm_bbs: usize = stats.iter().map(|(_, s)| s.warm_blocks).sum();
        let total_cold_bbs: usize = stats.iter().map(|(_, s)| s.cold_blocks).sum();
        let total_bbs: usize = stats.iter().map(|(_, s)| s.total_blocks).sum();
        let total_s8: usize = stats.iter().map(|(_, s)| s.coalesced_s8_guards).sum();
        let total_s64: usize = stats.iter().map(|(_, s)| s.coalesced_s64_guards).sum();
        let total_elim_pub: usize = stats.iter().map(|(_, s)| s.eliminated_pub_branches).sum();
        let total_elim_cmov: usize = stats.iter().map(|(_, s)| s.eliminated_cmov_branches).sum();
        let total_unpred: usize = stats.iter().map(|(_, s)| s.unpredictable_branches).sum();
        let total_cmov: usize = stats.iter().map(|(_, s)| s.cmov_candidate_diamonds).sum();
        let total_pub: usize = stats.iter().map(|(_, s)| s.unpred_pub_only).sum();
        let total_spub: usize = stats.iter().map(|(_, s)| s.unpred_store_and_pub).sum();
        let total_st: usize = stats.iter().map(|(_, s)| s.unpred_single_store).sum();
        let total_guard: usize = stats.iter().map(|(_, s)| s.unpred_settle_guard).sum();
        use std::io::Write;
        let mut err = std::io::stderr();
        let _ = writeln!(
            err,
            "CELOX_AOT_PGO_REPORT funcs={}/{} hot_pct={}% bbs=H{}/W{}/C{}/{} ({:.1}% hot) hot_bytes={:.1}KiB/{:.1}KiB ({:.1}%) coal=s8:{}+s64:{} elim=pub:{}+cmov:{} unpred={}(pub={},st+pub={},st={},guard={},cmov={})",
            stats.len(),
            total_funcs,
            hot_pct,
            total_hot_bbs,
            total_warm_bbs,
            total_cold_bbs,
            total_bbs,
            100.0 * total_hot_bbs as f64 / total_bbs.max(1) as f64,
            total_hot_bytes as f64 / 1024.0,
            total_bytes as f64 / 1024.0,
            100.0 * total_hot_bytes as f64 / total_bytes.max(1) as f64,
            total_s8,
            total_s64,
            total_elim_pub,
            total_elim_cmov,
            total_unpred,
            total_pub,
            total_spub,
            total_st,
            total_guard,
            total_cmov,
        );
        for (name, s) in stats {
            let _ = writeln!(
                err,
                "  AOT_PGO_FN {:40} entries={:10} H/W/C={:4}/{:4}/{:4} ({:4.1}%) hot={:6.1}KiB/{:6.1}KiB ({:4.1}%) coal=s8:{}+s64:{} unpred={}({})",
                name,
                s.entry_count,
                s.hot_blocks,
                s.warm_blocks,
                s.cold_blocks,
                100.0 * s.hot_blocks as f64 / s.total_blocks.max(1) as f64,
                s.hot_text_bytes as f64 / 1024.0,
                s.total_text_bytes as f64 / 1024.0,
                100.0 * s.hot_text_bytes as f64 / s.total_text_bytes.max(1) as f64,
                s.coalesced_s8_guards,
                s.coalesced_s64_guards,
                s.unpredictable_branches,
                s.cmov_candidate_diamonds,
            );
        }
    }
}
