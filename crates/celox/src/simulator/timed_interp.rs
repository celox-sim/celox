//! Host-runtime-free timed interpreter executor for `SimulationState`.
//!
//! Used by `celox-napi`'s `run_timed_testbench` on both native and `wasm32`
//! targets. Implements the scheduler's `UnitExecutor` and `HostBoundary`
//! contracts with full support for:
//! - combinational observer activation (`comb_capture_event_enabled`),
//! - deferred assertion queues (`assert #0` / `assert final`), flush points,
//!   and Observed/Final region maturity,
//! - declaration-startup ordering (resetting folded ordinary `initial` writes
//!   before runtime static declarations and replaying them afterwards),
//! - initial memory-file load diagnostics (`$readmemh`/`$readmemb`),
//! - pure host requests (`$sformatf`, `$sscanf`, `$dist_*`, plusargs, and
//!   stochastic queues),
//! - watched out-of-line task call continuations (`unit_continuation`),
//! - timed heap collection safepoints with live process/NBA/call-stack root
//!   retention,
//! - in-memory VCD recording (`enable_vcd`) and IEEE 1800-2023 21.7.1 VCD
//!   system tasks (`$dumpfile`, `$dumpvars`, `$dumpflush`, `$dumpon`,
//!   `$dumpoff`, `$dumpall`, `$dumplimit`),
//! - proactive, bounded runtime-event ring draining so events are preserved
//!   across units without unbounded in-step allocations, while preserving
//!   error/finish/missed status independently of discarded output.

use std::collections::VecDeque;
use std::io::Cursor;
use std::sync::Arc;

use celox_design::{
    AssertionDeferral, DeferredSite, DisplaySizing, HostRequestKind, HostRequestSite,
    InitialStateData, InitialStateValue, InitialStateWriteRun, MemoryFileLoad, ReportLocation,
    RuntimeEventKind, RuntimeEventSite, Severity, VarAtomBase,
};
use celox_runtime::{
    Halt, HostBoundary, UnitExecutor, VcdSignalDesc, WaveformFormat, WaveformWriter,
};
use num_bigint::BigUint;
use num_traits::{ToPrimitive, Zero};

use crate::backend::memory_image::{write_bits_to_memory, write_initial_run_to_plane};
use crate::backend::{InterpBackend, SimBackend, SimulatorErrorCode as RuntimeErrorCode};
use crate::comb_activation::{ObserverReads, ObserverSnapshot, active_sites};
use crate::ir::{AbsoluteAddr, LaidOutProgram, SignalSlot};
use crate::simulator::deferred_queues::{DeferredOwnerContext, DeferredQueues};
use crate::simulator::heap::{self, HeapRoots};
use crate::simulator::runtime_events::{
    RawRuntimeEvent, RuntimeEvent, RuntimeFormatContext, collect_raw_runtime_events_for_backend,
    render_raw_runtime_event, render_runtime_event_message,
};
use crate::simulator::stochastic::StochasticQueues;
use crate::simulator::{SimulatorError, message_diagnostic};

type MemoryFileKey = (AbsoluteAddr, MemoryFileLoad, usize);

#[derive(Default)]
struct TimedSvVcdState {
    filename: Option<String>,
    started: Option<u64>,
    pending: bool,
    selections: Vec<VcdSignalDesc>,
    source_writer: bool,
    limit: u64,
    suspended: bool,
}

fn estimate_raw_event_bytes(event: &RawRuntimeEvent, sites: &[RuntimeEventSite]) -> usize {
    match event {
        RawRuntimeEvent::Missed { .. } => 0,
        RawRuntimeEvent::Event { site_id, args } => {
            let template_bytes = sites
                .get(*site_id)
                .and_then(|site| site.template.as_ref())
                .map_or(0, String::len);
            let arg_bytes: usize = args
                .iter()
                .map(|arg| (arg.values.len() + arg.masks.len()) * std::mem::size_of::<u64>())
                .sum();
            (template_bytes + arg_bytes).max(16)
        }
        RawRuntimeEvent::Host { site, args } => {
            let template_bytes = site.template.as_ref().map_or(0, String::len);
            let arg_bytes: usize = args
                .iter()
                .map(|arg| (arg.values.len() + arg.masks.len()) * std::mem::size_of::<u64>())
                .sum();
            (template_bytes + arg_bytes).max(16)
        }
    }
}

/// Self-contained `UnitExecutor` + `HostBoundary` wrapping [`InterpBackend`]
/// without requiring the `host-runtime` feature.
pub struct TimedInterpExecutor<'a> {
    program: &'a LaidOutProgram,
    backend: InterpBackend,
    heap: HeapRoots,
    stochastic_queues: StochasticQueues,
    read_seq: u64,
    ready_events: VecDeque<RawRuntimeEvent>,
    event_cap: Option<(usize, usize)>,
    captured_events: usize,
    captured_bytes: usize,
    output_truncated: bool,
    had_error: bool,
    missed_events: u64,
    deferred: DeferredQueues,
    deferred_owners: DeferredOwnerContext,
    next_deferred_owner: u64,
    finish_seen: bool,
    ever_finished: bool,
    stop_seen: bool,
    ever_stopped: bool,
    frozen: bool,
    dirty: bool,
    declaration_phase: bool,
    timestamped_reports: bool,
    comb_reads: ObserverReads,
    comb_snapshots: Vec<ObserverSnapshot>,
    comb_scratch: Vec<ObserverSnapshot>,
    comb_initial_eval: bool,
    comb_deferred_groups: Vec<(u32, usize)>,
    sample_shadows: Vec<(SignalSlot, SignalSlot)>,
    loaded_memory_files: crate::HashMap<MemoryFileKey, Arc<[InitialStateWriteRun]>>,
    vcd_writer: Option<WaveformWriter<Cursor<Vec<u8>>>>,
    vcd_max_bytes: u64,
    sv_vcd: TimedSvVcdState,
}

impl<'a> TimedInterpExecutor<'a> {
    /// Construct a timed interpreter executor for `program` in 2-state or
    /// 4-state mode, applying initial state values and sampled-copy defaults.
    pub fn new(program: &'a LaidOutProgram, four_state: bool) -> Result<Self, SimulatorError> {
        let backend = InterpBackend::new_with_modes(program, four_state, true)?;
        let heap = HeapRoots::from_design(backend.layout(), &program.design);
        let schema = &program.runtime_schema;
        let sites = &schema.runtime_event_sites;
        let deferred = DeferredQueues::from_sites(sites);
        let comb_reads = ObserverReads::new(&backend, &schema.comb_observers);
        let mut comb_deferred_groups: Vec<(u32, usize)> = Vec::new();
        for observer in &schema.comb_observers {
            if matches!(
                sites[observer.site_id as usize].deferred,
                Some(DeferredSite::Action { .. })
            ) && !comb_deferred_groups
                .iter()
                .any(|&(group, _)| group == observer.activation_group)
            {
                comb_deferred_groups.push((observer.activation_group, observer.site_id as usize));
            }
        }
        let sample_shadows = schema
            .sample_shadows
            .iter()
            .map(|(variable, copy)| {
                (
                    backend.resolve_signal(variable),
                    backend.resolve_signal(copy),
                )
            })
            .collect();
        let timestamped_reports = sites.iter().any(|site| site.timestamp_arg);

        let mut executor = Self {
            program,
            backend,
            heap,
            stochastic_queues: StochasticQueues::default(),
            read_seq: 0,
            ready_events: VecDeque::new(),
            event_cap: None,
            captured_events: 0,
            captured_bytes: 0,
            output_truncated: false,
            had_error: false,
            missed_events: 0,
            deferred,
            deferred_owners: DeferredOwnerContext::default(),
            next_deferred_owner: 0,
            finish_seen: false,
            ever_finished: false,
            stop_seen: false,
            ever_stopped: false,
            frozen: false,
            dirty: false,
            declaration_phase: false,
            timestamped_reports,
            comb_reads,
            comb_snapshots: Vec::new(),
            comb_scratch: Vec::new(),
            comb_initial_eval: true,
            comb_deferred_groups,
            sample_shadows,
            loaded_memory_files: crate::HashMap::default(),
            vcd_writer: None,
            vcd_max_bytes: 0,
            sv_vcd: TimedSvVcdState::default(),
        };
        executor.apply_initial_records(&program.design.initial_state);
        executor.initialize_copies();
        Ok(executor)
    }

    /// Cap the cumulative number of buffered ready events and their estimated
    /// payload bytes so same-timestamp display floods cannot exhaust memory
    /// before a scheduler step returns. Error, fatal, finish, stop, and ring
    /// overflow status continue to be tracked even after the cap is reached.
    pub fn set_event_cap(&mut self, max_events: usize, max_bytes: usize) {
        self.event_cap = Some((max_events, max_bytes));
    }

    /// Set a host-enforced byte cap for VCD output (both auto-recorded and
    /// `$dumpvars`-recorded). Zero disables the host cap.
    pub fn set_vcd_max_bytes(&mut self, max_bytes: u64) {
        self.vcd_max_bytes = max_bytes;
        let limit = self.effective_vcd_limit();
        if let Some(writer) = self.vcd_writer.as_mut() {
            writer.set_byte_limit(limit);
        }
    }

    /// Enable automatic VCD recording of all dumpable design signals into an
    /// in-memory buffer. The program should be laid out with
    /// [`crate::MemoryLayoutMode::Packed`] and [`LaidOutProgram::enable_vcd_tracking`].
    ///
    /// If the design invokes `$dumpvars` during execution, the `$dumpvars`
    /// selection replaces this automatic writer at that simulation time.
    pub fn enable_vcd(&mut self, max_bytes: u64) {
        self.vcd_max_bytes = max_bytes;
        let descs = crate::simulator::vcd::build_design_vcd_descs(
            &self.program.design,
            &self.backend,
            self.backend.layout().four_state,
            None,
        );
        if descs.is_empty() {
            return;
        }
        let mut writer = WaveformWriter::from_writer_with_time_precision(
            Cursor::new(Vec::new()),
            WaveformFormat::Vcd,
            &descs,
            self.program.design.time_precision,
        );
        writer.set_byte_limit(self.effective_vcd_limit());
        self.vcd_writer = Some(writer);
    }

    /// Flush and consume the recorded VCD text, if any waveform data was
    /// emitted. Returns `(filename, vcd_text)` where `filename` is `Some(...)`
    /// when initiated by `$dumpvars` (default `"dump.vcd"` or the `$dumpfile`
    /// argument) and `None` when initiated by [`Self::enable_vcd`].
    pub fn finish_vcd(&mut self) -> std::io::Result<Option<(Option<String>, String)>> {
        let Some(writer) = self.vcd_writer.take() else {
            return Ok(None);
        };
        let cursor = writer.into_inner()?;
        let bytes = cursor.into_inner();
        if bytes.is_empty() {
            return Ok(None);
        }
        let text = String::from_utf8(bytes)
            .map_err(|err| std::io::Error::new(std::io::ErrorKind::InvalidData, err))?;
        let filename = if self.sv_vcd.source_writer {
            Some(
                self.sv_vcd
                    .filename
                    .clone()
                    .unwrap_or_else(|| "dump.vcd".to_string()),
            )
        } else {
            None
        };
        Ok(Some((filename, text)))
    }

    /// Access the underlying interpreter backend.
    pub fn backend(&self) -> &InterpBackend {
        &self.backend
    }

    /// Whether any `$error`, `$fatal`, or memory-file load error was observed
    /// (preserved even if later output was truncated).
    pub fn had_error(&self) -> bool {
        self.had_error
    }

    /// Total number of ring-buffer records lost to overflow (preserved even if
    /// later output was truncated).
    pub fn missed_events(&self) -> u64 {
        self.missed_events
    }

    /// Whether buffered runtime-event output hit its configured cap.
    pub fn output_truncated(&self) -> bool {
        self.output_truncated
    }

    /// Whether `$finish` was observed during execution.
    pub fn ever_finished(&self) -> bool {
        self.ever_finished
    }

    /// Whether `$stop` was observed during execution.
    pub fn ever_stopped(&self) -> bool {
        self.ever_stopped
    }

    /// Drain and render all ready (non-deferred or already-matured) runtime
    /// events, including any `RuntimeEvent::Missed` overflow markers.
    pub fn drain_runtime_events(&mut self, context: RuntimeFormatContext<'_>) -> Vec<RuntimeEvent> {
        let _ = self.stash_runtime_events();
        let sites = &self.program.runtime_schema.runtime_event_sites;
        self.ready_events
            .drain(..)
            .filter_map(|raw| render_raw_runtime_event(raw, sites, context))
            .collect()
    }

    fn process_scope(&self, process: usize) -> Option<String> {
        let process = &self.program.runtime_schema.processes[process];
        self.instance_scope(process.status.instance_id)
    }

    fn instance_scope(&self, instance: celox_design::InstanceId) -> Option<String> {
        self.program.design.instance(instance).map(|instance| {
            let top = self
                .program
                .design
                .root_instance()
                .map(|root| root.module_name.as_str())
                .filter(|_| !self.program.design.hidden_root)
                .unwrap_or("");
            std::iter::once(top)
                .chain(instance.display_path.iter().map(String::as_str))
                .filter(|part| !part.is_empty())
                .collect::<Vec<_>>()
                .join(".")
        })
    }

    fn heap_safepoint(&mut self) {
        if self.heap.process_roots_pending || !self.backend.heap().should_collect() {
            return;
        }
        let _ = self.stash_runtime_events();
        let roots = self.heap.handle_roots(&self.backend, 0..usize::MAX);
        self.backend.heap_mut().collect(
            roots
                .into_iter()
                .chain(self.heap.process_roots.iter().copied()),
        );
    }

    fn record_ready_event(&mut self, event: RawRuntimeEvent) {
        let sites = &self.program.runtime_schema.runtime_event_sites;
        match &event {
            RawRuntimeEvent::Missed { count } => {
                self.missed_events = self.missed_events.saturating_add(*count);
            }
            RawRuntimeEvent::Event { site_id, .. } => {
                if let Some(site) = sites.get(*site_id) {
                    match site.kind {
                        RuntimeEventKind::Finish => {
                            self.finish_seen = true;
                            self.ever_finished = true;
                        }
                        RuntimeEventKind::Stop => {
                            self.stop_seen = true;
                            self.ever_stopped = true;
                        }
                        RuntimeEventKind::Report(Severity::Error | Severity::Fatal) => {
                            self.had_error = true;
                        }
                        _ => {}
                    }
                }
            }
            RawRuntimeEvent::Host { site, .. } => {
                if matches!(
                    site.kind,
                    RuntimeEventKind::Report(Severity::Error | Severity::Fatal)
                ) {
                    self.had_error = true;
                }
            }
        }

        if let Some((max_events, max_bytes)) = self.event_cap {
            if self.output_truncated {
                return;
            }
            let bytes = estimate_raw_event_bytes(&event, sites);
            if self.captured_events >= max_events
                || self.captured_bytes.saturating_add(bytes) > max_bytes
            {
                self.output_truncated = true;
                return;
            }
            self.captured_events += 1;
            self.captured_bytes += bytes;
        }
        self.ready_events.push_back(event);
    }

    fn report_host_message(
        &mut self,
        severity: Severity,
        message: &str,
        scope: Option<String>,
        location: Option<ReportLocation>,
    ) {
        self.record_ready_event(RawRuntimeEvent::Host {
            site: Box::new(RuntimeEventSite {
                kind: RuntimeEventKind::Report(severity),
                template: Some(message.replace('%', "%%")),
                sizing: DisplaySizing::Ieee,
                scope,
                location,
                assertion: None,
                deferred: None,
                timestamp_arg: false,
                time_format_arg: false,
                arg_widths: Vec::new(),
                arg_signed: Vec::new(),
                arg_is_string: Vec::new(),
                arg_float_precision: Vec::new(),
                arg_is_handle: Vec::new(),
                home: None,
            }),
            args: Vec::new(),
        });
    }

    fn comb_fatal_site(&self, code: i64) -> Option<&RuntimeEventSite> {
        let site = self
            .program
            .runtime_schema
            .runtime_event_sites
            .get(celox_runtime::comb_fatal_site(code)? as usize)?;
        site.kind.is_fatal().then_some(site)
    }

    fn decorate_runtime_error(&mut self, err: RuntimeErrorCode) -> RuntimeErrorCode {
        match err {
            RuntimeErrorCode::DetectedTrueLoopCode(code) => {
                if self.comb_fatal_site(code).is_some() {
                    return RuntimeErrorCode::Fatal {
                        message: "Fatal assertion (runtime event record overwritten)".to_string(),
                        signals: Vec::new(),
                    };
                }
                let Some(info) = self.program.runtime_schema.runtime_errors.get(&code) else {
                    return RuntimeErrorCode::DetectedTrueLoop;
                };
                if info.message == celox_heap::ops::FAULT_MESSAGE
                    && let Err(fault) = crate::backend::take_heap_fault(self.backend.heap_mut())
                {
                    return fault;
                }
                let signals = info
                    .signals
                    .iter()
                    .map(|addr| self.program.get_path(addr))
                    .collect::<Vec<_>>();
                if info.message == "Detected True Loop" {
                    RuntimeErrorCode::DetectedTrueLoopAt { signals }
                } else {
                    RuntimeErrorCode::Runtime {
                        message: info.message.clone(),
                        signals,
                    }
                }
            }
            other => other,
        }
    }

    /// Move records from the backend ring buffer into the deferred/ready
    /// queues, resolving string handles when the record will be kept or can
    /// produce a fatal diagnostic. Returns a `Fatal` error if any non-deferred
    /// fatal report was drained in this batch.
    fn stash_runtime_events(&mut self) -> Option<RuntimeErrorCode> {
        let sites = &self.program.runtime_schema.runtime_event_sites;
        if sites.is_empty() {
            return None;
        }
        if self.backend.runtime_event_sequence().unwrap_or(0) == self.read_seq {
            return None;
        }
        let raw_events =
            collect_raw_runtime_events_for_backend(&self.backend, sites, &mut self.read_seq);
        let mut fatal_error: Option<RuntimeErrorCode> = None;
        for mut event in raw_events {
            let needs_resolve = match &event {
                RawRuntimeEvent::Event { site_id, .. } => sites.get(*site_id).is_some_and(|site| {
                    site.deferred.is_some() || site.kind.is_fatal() || !self.output_truncated
                }),
                RawRuntimeEvent::Host { .. } => !self.output_truncated,
                RawRuntimeEvent::Missed { .. } => false,
            };
            if needs_resolve {
                event.resolve_handles(self.backend.heap());
            }
            if let Some(ready) = self.deferred.intercept(event, &self.deferred_owners) {
                if let RawRuntimeEvent::Event { site_id, args } = &ready
                    && let Some(site) = sites.get(*site_id)
                    && site.kind.is_fatal()
                    && site.deferred.is_none()
                    && fatal_error.is_none()
                {
                    fatal_error = Some(RuntimeErrorCode::Fatal {
                        message: message_diagnostic(&render_runtime_event_message(
                            site,
                            args,
                            RuntimeFormatContext::default(),
                        )),
                        signals: Vec::new(),
                    });
                }
                self.record_ready_event(ready);
            }
        }
        self.deferred.resolve_handles(self.backend.heap());
        fatal_error
    }

    fn finish_checked_kernel(&mut self, result: Result<(), RuntimeErrorCode>) -> Result<(), Halt> {
        let fatal = self.stash_runtime_events();
        if let Err(err) = result {
            let is_fatal_status = matches!(
                err,
                RuntimeErrorCode::DetectedTrueLoopCode(code)
                    if self.comb_fatal_site(code).is_some()
            );
            if let Some(fatal) = fatal {
                return Err(Halt::Error(fatal));
            }
            if is_fatal_status {
                return Err(Halt::Error(RuntimeErrorCode::Fatal {
                    message: "Fatal assertion (runtime event record overwritten)".to_string(),
                    signals: Vec::new(),
                }));
            }
            return Err(Halt::Error(self.decorate_runtime_error(err)));
        }
        if let Some(fatal) = fatal {
            return Err(Halt::Error(fatal));
        }
        if !self.frozen {
            if std::mem::take(&mut self.finish_seen) {
                return Err(Halt::Finish);
            }
            if std::mem::take(&mut self.stop_seen) {
                return Err(Halt::Stop);
            }
        }
        Ok(())
    }

    fn apply_initial_memory_writes(&mut self, signal: SignalSlot, runs: &[InitialStateWriteRun]) {
        if runs.is_empty() {
            return;
        }
        let write_mask = self.backend.layout().four_state && signal.is_4state;
        let value_byte_size = crate::backend::get_byte_size(signal.width);
        let (ptr, mem_len) = self.backend.memory_as_mut_ptr();
        // Safety: `&mut self` grants exclusive access to the backend state memory
        // for the duration of these initial writes; no alias escapes.
        let mem = unsafe { std::slice::from_raw_parts_mut(ptr, mem_len) };
        for run in runs {
            if run.bit_width == 0 {
                continue;
            }
            let run = if write_mask {
                std::borrow::Cow::Borrowed(run)
            } else {
                run.two_state()
            };
            let run = &*run;
            if signal.array_layout.is_some() {
                write_initial_run_to_plane(mem, signal, false, run, &run.value_bytes);
                if write_mask {
                    write_initial_run_to_plane(mem, signal, true, run, &run.mask_bytes);
                }
                continue;
            }
            if run.bit_offset.is_multiple_of(8) && run.bit_width.is_multiple_of(8) {
                let byte_offset = run.bit_offset / 8;
                let byte_width = run.bit_width / 8;
                let value_offset = signal.offset + byte_offset;
                mem[value_offset..value_offset + byte_width]
                    .copy_from_slice(&run.value_bytes[..byte_width]);
                if write_mask {
                    let mask_offset = signal.offset + value_byte_size + byte_offset;
                    mem[mask_offset..mask_offset + byte_width]
                        .copy_from_slice(&run.mask_bytes[..byte_width]);
                }
                continue;
            }
            write_bits_to_memory(
                mem,
                signal.offset * 8 + run.bit_offset,
                run.bit_width,
                &run.value_bytes,
            );
            if write_mask {
                write_bits_to_memory(
                    mem,
                    (signal.offset + value_byte_size) * 8 + run.bit_offset,
                    run.bit_width,
                    &run.mask_bytes,
                );
            }
        }
        self.backend.mark_vcd_signal(signal);
    }

    fn load_initial_memory_file(
        &mut self,
        address: AbsoluteAddr,
        load: &MemoryFileLoad,
        occurrences: &mut crate::HashMap<(AbsoluteAddr, MemoryFileLoad), usize>,
    ) -> Arc<[InitialStateWriteRun]> {
        let occurrence = occurrences.entry((address, load.clone())).or_default();
        let key = (address, load.clone(), *occurrence);
        *occurrence += 1;
        if let Some(runs) = self.loaded_memory_files.get(&key) {
            return Arc::clone(runs);
        }
        let outcome = crate::load_memory_file(load, |path| std::fs::read_to_string(path));
        let scope = self.instance_scope(address.instance_id);
        for (severity, message) in [
            (Severity::Warning, outcome.warning.as_ref()),
            (Severity::Error, outcome.error.as_ref()),
        ] {
            if let Some(message) = message {
                self.report_host_message(severity, message, scope.clone(), load.location.clone());
            }
        }
        let runs: Arc<[InitialStateWriteRun]> = outcome.runs.into();
        self.loaded_memory_files.insert(key, Arc::clone(&runs));
        runs
    }

    fn apply_initial_records(&mut self, records: &[InitialStateValue<AbsoluteAddr>]) {
        if records.is_empty() {
            return;
        }
        let mut occurrences = crate::HashMap::default();
        for record in records {
            let signal = self.backend.resolve_signal(&record.address);
            match &record.data {
                InitialStateData::Packed {
                    value,
                    mask,
                    written_mask,
                } if signal.array_layout.is_some() => {
                    let runs = InitialStateData::packed_write_runs(
                        value,
                        mask,
                        written_mask,
                        signal.width,
                        self.backend.layout().four_state && signal.is_4state,
                    );
                    self.apply_initial_memory_writes(signal, &runs);
                }
                InitialStateData::Packed {
                    value,
                    mask,
                    written_mask,
                } => {
                    let all = if signal.width == 0 {
                        BigUint::default()
                    } else {
                        (BigUint::from(1u8) << signal.width) - 1u8
                    };
                    let written = written_mask & &all;
                    let keep = &all ^ &written;
                    let (previous, previous_mask) = self.backend.get_four_state(signal);
                    let value = (previous & &keep) | (value & &written);
                    let mask = (previous_mask & keep) | (mask & written);
                    if self.backend.layout().four_state && signal.is_4state {
                        self.backend.set_four_state(signal, value, mask);
                    } else {
                        self.backend
                            .set_wide(signal, value & (&all ^ (mask & &all)));
                    }
                }
                InitialStateData::Writes(runs) => self.apply_initial_memory_writes(signal, runs),
                InitialStateData::MemoryFile(load) => {
                    let runs =
                        self.load_initial_memory_file(record.address, load, &mut occurrences);
                    self.apply_initial_memory_writes(signal, &runs);
                }
                InitialStateData::String(bytes) => {
                    let handle = self.backend.heap_mut().intern(bytes);
                    self.backend.set(signal, u64::from(handle));
                }
            }
        }
        self.backend.canonicalize_four_state_padding();
        self.dirty = true;
    }

    fn declaration_range(&self, source: VarAtomBase<AbsoluteAddr>) -> (BigUint, BigUint) {
        let signal = self.backend.resolve_signal(&source.id);
        let (value, mask) = self.backend.get_four_state(signal);
        let width = source.access.msb - source.access.lsb + 1;
        let all = (BigUint::from(1u8) << width) - 1u8;
        (
            (value >> source.access.lsb) & &all,
            (mask >> source.access.lsb) & all,
        )
    }

    fn sample_values(&mut self) {
        for &(variable, copy) in &self.sample_shadows {
            celox_runtime::copy_signal(&mut self.backend, variable, copy);
        }
    }

    fn initialize_copies(&mut self) {
        for &(variable, copy) in &self.program.runtime_schema.initial_copies {
            let variable = self.backend.resolve_signal(&variable);
            let copy = self.backend.resolve_signal(&copy);
            celox_runtime::copy_signal(&mut self.backend, variable, copy);
        }
        self.sample_values();
    }

    fn new_deferred_owner(&mut self) -> u64 {
        self.next_deferred_owner = self
            .next_deferred_owner
            .checked_add(1)
            .expect("deferred assertion owner identity exhausted");
        self.next_deferred_owner
    }

    fn mature_deferred_assertion_region(
        &mut self,
        region: AssertionDeferral,
    ) -> Result<(), RuntimeErrorCode> {
        if self.frozen || !self.deferred.is_enabled() {
            return Ok(());
        }
        let _ = self.stash_runtime_events();
        let mut matured = Vec::new();
        let fatal = self.deferred.mature(region, |event| matured.push(event));
        for event in matured {
            self.record_ready_event(event);
        }
        if let Some(RawRuntimeEvent::Missed { count }) = fatal {
            return Err(RuntimeErrorCode::Runtime {
                message: format!(
                    "missed {count} runtime events, which may have held a deferred $fatal"
                ),
                signals: Vec::new(),
            });
        }
        let Some(RuntimeEvent::Report(report)) = fatal.and_then(|raw| {
            render_raw_runtime_event(
                raw,
                &self.program.runtime_schema.runtime_event_sites,
                RuntimeFormatContext::default(),
            )
        }) else {
            return Ok(());
        };
        Err(RuntimeErrorCode::Fatal {
            message: message_diagnostic(&report.message),
            signals: Vec::new(),
        })
    }

    fn effective_vcd_limit(&self) -> u64 {
        match (self.vcd_max_bytes, self.sv_vcd.limit) {
            (0, limit) => limit,
            (cap, 0) => cap,
            (cap, limit) => cap.min(limit),
        }
    }

    fn flush_vcd(&mut self) -> std::io::Result<()> {
        if let Some(writer) = self.vcd_writer.as_mut() {
            writer.flush()?;
        }
        Ok(())
    }

    fn start_sv_vcd(&mut self, timestamp: u64) -> std::io::Result<()> {
        if !self.sv_vcd.pending {
            return Ok(());
        }
        if let Some(old) = self.vcd_writer.as_mut() {
            old.flush()?;
        }
        self.vcd_writer = None;
        let mut writer = WaveformWriter::from_writer_with_time_precision(
            Cursor::new(Vec::new()),
            WaveformFormat::Vcd,
            &self.sv_vcd.selections,
            self.program.design.time_precision,
        );
        writer.set_byte_limit(self.effective_vcd_limit());
        if self.sv_vcd.suspended {
            writer.checkpoint_backend("dumpoff", timestamp, &self.backend, &[])?;
        }
        self.vcd_writer = Some(writer);
        self.sv_vcd.source_writer = true;
        self.sv_vcd.pending = false;
        Ok(())
    }

    fn try_dump_unless_rewound(&mut self, timestamp: u64) -> std::io::Result<()> {
        if self.frozen {
            return Ok(());
        }
        let Some(writer) = self.vcd_writer.as_mut() else {
            return Ok(());
        };
        if writer.last_timestamp().is_some_and(|last| timestamp < last) {
            return Ok(());
        }
        writer.dump_backend(timestamp, &mut self.backend, &[])
    }

    fn run_vcd_request(
        &mut self,
        site: &HostRequestSite<SignalSlot>,
        timestamp: u64,
    ) -> Result<(), Halt> {
        self.vcd_request(site, timestamp).map_err(|message| {
            Halt::Error(RuntimeErrorCode::Runtime {
                message,
                signals: Vec::new(),
            })
        })
    }

    fn vcd_request(
        &mut self,
        site: &HostRequestSite<SignalSlot>,
        timestamp: u64,
    ) -> Result<(), String> {
        let mut args = Vec::new();
        for arg in &site.args {
            let (value, mask) = self.backend.get_four_state(arg.id);
            if !mask.is_zero() {
                return Err("VCD task argument contains x or z".into());
            }
            if (matches!(site.operation, 1 | 6) || site.operation == 11 && args.is_empty())
                && arg.signed
                && arg.width > 0
                && value.bit((arg.width - 1) as u64)
            {
                return Err("VCD depth and size arguments must be nonnegative".into());
            }
            args.push(value);
        }
        let io_error = |error: std::io::Error| format!("VCD task failed: {error}");
        match site.operation {
            0 => {
                if self.sv_vcd.started.is_some() {
                    return Err("$dumpfile must execute before $dumpvars".into());
                }
                let filename = args
                    .first()
                    .map(|arg| {
                        crate::simulator::vcd::request_filename(&self.backend, &site.args[0], arg)
                    })
                    .transpose()?
                    .unwrap_or_else(|| "dump.vcd".into());
                self.sv_vcd.filename = Some(filename);
            }
            1 => {
                if self.sv_vcd.started.is_some_and(|time| time != timestamp) {
                    return Err(
                        "all $dumpvars calls must execute at the same simulation time".into(),
                    );
                }
                let selection = crate::simulator::vcd::select_dumpvars_descs(
                    &self.program.design,
                    &self.program.runtime_schema,
                    &self.backend,
                    site,
                    &args,
                    None,
                )?;
                if selection.descs.is_empty()
                    && !selection.names_instances
                    && !selection.excluded_by_max_array
                {
                    return Err("$dumpvars selection matches no dumpable variables".into());
                }
                for desc in selection.descs {
                    if !self
                        .sv_vcd
                        .selections
                        .iter()
                        .any(|old| old.scope == desc.scope && old.name == desc.name)
                    {
                        self.sv_vcd.selections.push(desc);
                    }
                }
                self.sv_vcd.started = Some(timestamp);
                self.sv_vcd.pending = true;
            }
            2 => self.flush_vcd().map_err(io_error)?,
            3..=5 => {
                let command = match site.operation {
                    3 => "dumpon",
                    4 => "dumpoff",
                    _ => "dumpall",
                };
                self.sv_vcd.suspended =
                    site.operation == 4 || (site.operation == 5 && self.sv_vcd.suspended);
                if !self.sv_vcd.pending
                    && let Some(writer) = self.vcd_writer.as_mut()
                {
                    writer
                        .checkpoint_backend(command, timestamp, &self.backend, &[])
                        .map_err(io_error)?;
                }
            }
            6 => {
                self.sv_vcd.limit = args
                    .first()
                    .and_then(ToPrimitive::to_u64)
                    .ok_or("$dumplimit requires a nonnegative 64-bit size")?;
                let limit = self.effective_vcd_limit();
                if let Some(writer) = self.vcd_writer.as_mut() {
                    writer.set_byte_limit(limit);
                }
            }
            7..=12 => return Err("$dumpports is not supported in this runtime".into()),
            _ => return Err("unknown VCD task operation".into()),
        }
        Ok(())
    }
}

impl UnitExecutor for TimedInterpExecutor<'_> {
    type Backend = InterpBackend;

    fn backend(&self) -> &Self::Backend {
        &self.backend
    }

    fn backend_mut(&mut self) -> &mut Self::Backend {
        &mut self.backend
    }

    fn eval_comb(&mut self) -> Result<(), Halt> {
        if self.frozen || self.declaration_phase {
            return Ok(());
        }
        let schema = &self.program.runtime_schema;
        let sites = &schema.runtime_event_sites;
        if sites.is_empty() {
            return self
                .backend
                .eval_comb()
                .map_err(|err| Halt::Error(self.decorate_runtime_error(err)));
        }
        if schema.comb_observers.is_empty() {
            let result = self.backend.eval_comb();
            return self.finish_checked_kernel(result);
        }

        let mut snapshots = std::mem::take(&mut self.comb_scratch);
        self.comb_reads.snapshot(&self.backend, &mut snapshots);
        let active = active_sites(
            &schema.comb_observers,
            sites.len(),
            &self.comb_reads,
            &snapshots,
            &self.comb_snapshots,
            self.comb_initial_eval,
        );
        if !self.comb_deferred_groups.is_empty() {
            let _ = self.stash_runtime_events();
            for &(group, site) in &self.comb_deferred_groups {
                if active[site] {
                    self.deferred.flush(group, &self.deferred_owners);
                }
            }
        }
        self.backend.set_comb_capture_event_enabled(&active);
        let eval_result = self.backend.eval_comb();
        if !self.comb_deferred_groups.is_empty() {
            let enabled = self.backend.comb_capture_event_enabled();
            for &(group, site) in &self.comb_deferred_groups {
                if !active[site] && enabled.get(site).copied().unwrap_or(false) {
                    self.deferred.flush(group, &self.deferred_owners);
                }
            }
        }
        self.comb_reads.snapshot(&self.backend, &mut snapshots);
        self.backend
            .set_comb_capture_event_enabled(&vec![false; sites.len()]);
        self.comb_scratch = std::mem::replace(&mut self.comb_snapshots, snapshots);
        self.comb_initial_eval = false;
        self.finish_checked_kernel(eval_result)
    }

    fn eval_apply_ff_at(
        &mut self,
        event: <Self::Backend as SimBackend>::Event,
    ) -> Result<(), Halt> {
        let result = self.backend.eval_apply_ff_at(event);
        self.dirty = true;
        self.finish_checked_kernel(result)
    }

    fn eval_only_ff_at(&mut self, event: <Self::Backend as SimBackend>::Event) -> Result<(), Halt> {
        let result = self.backend.eval_only_ff_at(event);
        self.dirty = true;
        self.finish_checked_kernel(result)
    }

    fn apply_ff_at(&mut self, event: <Self::Backend as SimBackend>::Event) -> Result<(), Halt> {
        let result = self.backend.apply_ff_at(event);
        self.dirty = true;
        self.finish_checked_kernel(result)
    }

    fn run_process(&mut self, index: usize) -> Result<(), Halt> {
        let result = self.backend.run_process(index);
        self.dirty = true;
        self.finish_checked_kernel(result)
    }

    fn disable_process(&mut self, process: usize, _now: u64) -> Result<(), Halt> {
        self.cancel_deferred_assertion_process(process);
        Ok(())
    }

    fn unit_continuation(&self, kernel: usize, resume: u64, top: usize) -> Option<(usize, u64)> {
        let mut stack = Vec::with_capacity(top);
        self.backend.save_call_stack(top, &mut stack);
        heap::saved_continuation(
            &self.program.runtime_schema,
            kernel,
            &celox_runtime::SavedCalls { resume, stack },
        )
    }

    fn enter_deferred_assertion_process(&mut self, process: usize) {
        if self.deferred.is_enabled() {
            let _ = self.stash_runtime_events();
            let owner = if let Some(&owner) = self.deferred_owners.processes.get(&process) {
                owner
            } else {
                let owner = self.new_deferred_owner();
                self.deferred_owners.processes.insert(process, owner);
                owner
            };
            self.deferred_owners.current = Some(owner);
        }
    }

    fn leave_deferred_assertion_process(&mut self) {
        if self.deferred.is_enabled() {
            let _ = self.stash_runtime_events();
            self.deferred_owners.current = None;
        }
    }

    fn finish_deferred_assertion_process(&mut self, process: usize) {
        if self.deferred.is_enabled() {
            self.deferred_owners.processes.remove(&process);
        }
    }

    fn cancel_deferred_assertion_process(&mut self, process: usize) {
        if self.deferred.is_enabled()
            && let Some(owner) = self.deferred_owners.processes.remove(&process)
        {
            self.deferred.waiting.retain(|report| report.owner != owner);
            self.deferred.missed.remove(&owner);
        }
    }

    fn reset_declaration_startup(&mut self) -> Result<(), Halt> {
        self.declaration_phase = true;
        if let Some(startup) = &self.program.runtime_schema.declaration_startup {
            self.apply_initial_records(&startup.reset);
        }
        Ok(())
    }

    fn prime_declaration_startup(&mut self) -> Result<(), Halt> {
        self.declaration_phase = false;
        self.dirty = true;
        let Some(startup) = &self.program.runtime_schema.declaration_startup else {
            return Ok(());
        };
        for &(source, saved) in &startup.snapshots {
            let (value, mask) = self.declaration_range(source);
            let saved = self.backend.resolve_signal(&saved);
            if self.backend.layout().four_state && saved.is_4state {
                self.backend.set_four_state(saved, value, mask);
            } else {
                let all = (BigUint::from(1u8) << saved.width) - 1u8;
                self.backend.set_wide(saved, value & (&all ^ mask));
            }
        }
        for &(counter, saved) in &startup.counter_snapshots {
            let value = self.backend.get(self.backend.resolve_signal(&counter));
            self.backend
                .set_wide(self.backend.resolve_signal(&saved), value);
        }
        Ok(())
    }

    fn apply_declaration_startup(&mut self) -> Result<(), Halt> {
        if let Some(startup) = &self.program.runtime_schema.declaration_startup {
            let watches = &self.program.runtime_schema.watches;
            for record in &startup.ordinary {
                let before: Vec<_> = startup
                    .probes
                    .iter()
                    .map(|(source, _)| self.declaration_range(*source))
                    .collect();
                let watched_before: Vec<_> = watches
                    .iter()
                    .map(|watch| {
                        self.backend
                            .get_four_state(self.backend.resolve_signal(&watch.signal))
                    })
                    .collect();
                self.apply_initial_records(std::slice::from_ref(record));
                let mut changed = crate::HashSet::default();
                for ((source, counter), before) in startup.probes.iter().zip(before) {
                    if before != self.declaration_range(*source) {
                        changed.insert(*counter);
                    }
                }
                for counter in changed {
                    let counter = self.backend.resolve_signal(&counter);
                    let value = self.backend.get_as::<u32>(counter).wrapping_add(1);
                    self.backend.set(counter, value);
                }
                for (watch, before) in watches.iter().zip(watched_before) {
                    let after = self
                        .backend
                        .get_four_state(self.backend.resolve_signal(&watch.signal));
                    for (kind, counter) in watch.counters() {
                        if celox_runtime::timing::occurs(kind, &before, &after) {
                            let counter = self.backend.resolve_signal(&counter);
                            let value = self.backend.get_as::<u32>(counter).wrapping_add(1);
                            self.backend.set(counter, value);
                        }
                    }
                }
            }
        }
        self.initialize_copies();
        Ok(())
    }

    fn host_request(
        &mut self,
        request: &HostRequestSite<SignalSlot>,
        timestamp: u64,
    ) -> Result<(), Halt> {
        match request.kind {
            HostRequestKind::Process | HostRequestKind::Testbench => {
                Err(RuntimeErrorCode::InternalError.into())
            }
            HostRequestKind::Format => {
                let process_scope = self.process_scope(request.process.index());
                crate::simulator::format::run_format_request(
                    &mut self.backend,
                    request,
                    process_scope,
                    timestamp,
                )?;
                self.dirty = true;
                Ok(())
            }
            HostRequestKind::Plusargs => {
                crate::simulator::pure_requests::run_plusargs_request(
                    &mut self.backend,
                    &celox_runtime::plusargs::Plusargs::default(),
                    request,
                )?;
                self.dirty = true;
                Ok(())
            }
            HostRequestKind::Distribution => {
                crate::simulator::pure_requests::run_distribution_request(
                    &mut self.backend,
                    request,
                )?;
                self.dirty = true;
                Ok(())
            }
            HostRequestKind::Scan => {
                let process_scope = self.process_scope(request.process.index());
                crate::simulator::pure_requests::run_scan_request(
                    &mut self.backend,
                    request,
                    || process_scope,
                    |_, _, _, _, _, _| Err("$fscanf is not supported in this runtime".into()),
                )?;
                self.dirty = true;
                Ok(())
            }
            HostRequestKind::StochasticQueue => {
                crate::simulator::stochastic::run_stochastic_request(
                    &mut self.backend,
                    &mut self.stochastic_queues,
                    request,
                    timestamp,
                )?;
                self.dirty = true;
                Ok(())
            }
            HostRequestKind::Vcd => self.run_vcd_request(request, timestamp),
            HostRequestKind::FileIo
            | HostRequestKind::Sdf
            | HostRequestKind::HdlRead
            | HostRequestKind::System
            | HostRequestKind::CoverageDb => Err(Halt::Error(RuntimeErrorCode::Runtime {
                message: format!(
                    "host request {:?} is not supported in this runtime",
                    request.kind
                ),
                signals: Vec::new(),
            })),
        }
    }
}

impl HostBoundary for TimedInterpExecutor<'_> {
    fn freeze(&mut self) {
        self.frozen = true;
    }

    fn flush_output(&mut self) -> Result<(), RuntimeErrorCode> {
        self.flush_vcd().map_err(|error| RuntimeErrorCode::Runtime {
            message: format!("VCD flush at finish failed: {error}"),
            signals: Vec::new(),
        })
    }

    fn try_freeze(&mut self) -> Result<(), RuntimeErrorCode> {
        let output = self.flush_output();
        self.freeze();
        output
    }

    fn observes_domains(&self) -> bool {
        false
    }

    fn await_runtime_event_room(&mut self) {
        let _ = self.stash_runtime_events();
    }

    fn needs_timed_process_roots(&mut self) -> bool {
        self.heap.process_roots_pending = !self.backend.heap().should_collect();
        !self.heap.process_roots_pending
    }

    fn needs_process_value(&self, signal: SignalSlot) -> bool {
        let start = signal.offset * 8;
        !heap::slots_within(&self.heap.handle_slots, start, start + signal.width).is_empty()
    }

    fn retain_process_values(&mut self, values: &[(SignalSlot, celox_runtime::timing::Value)]) {
        self.retain_live_process_values(|_, visit| {
            for (slot, value) in values {
                visit(*slot, std::borrow::Cow::Borrowed(value));
            }
        });
    }

    fn retain_live_process_values(
        &mut self,
        visit: impl FnOnce(
            &Self,
            &mut dyn FnMut(SignalSlot, std::borrow::Cow<'_, celox_runtime::timing::Value>),
        ),
    ) {
        let mut roots = std::mem::take(&mut self.heap.process_roots);
        roots.clear();
        let slots = &self.heap.handle_slots;
        visit(self, &mut |slot, value| {
            heap::retain_handle_slots(&mut roots, slots, slot.offset * 8, slot.width, &value.0);
        });
        self.heap.process_roots = roots;
        self.heap.process_roots_pending = false;
    }

    fn retain_queued_nbas<'a>(
        &mut self,
        updates: impl Iterator<Item = &'a celox_runtime::NbaUpdate>,
    ) {
        let HeapRoots {
            handle_slots,
            process_roots,
            ..
        } = &mut self.heap;
        if handle_slots.is_empty() {
            return;
        }
        for update in updates {
            if update.string_index.is_none() {
                heap::retain_handle_slots(
                    process_roots,
                    handle_slots,
                    update.target.offset * 8 + update.lsb,
                    update.width,
                    &update.value.0,
                );
            }
        }
    }

    fn retain_call_stacks(&mut self, stacks: &[(usize, &celox_runtime::SavedCalls)]) {
        heap::retain_call_stacks(
            &self.program.runtime_schema,
            &mut self.heap.process_roots,
            stacks,
        );
    }

    fn try_leave_time(&mut self, _timestamp: u64) -> Result<(), Halt> {
        if self.timestamped_reports && self.dirty {
            self.eval_comb()?;
            self.dirty = false;
        }
        Ok(())
    }

    fn try_observed_deferred_assertions(&mut self, _timestamp: u64) -> Result<(), Halt> {
        self.mature_deferred_assertion_region(AssertionDeferral::Observed)
            .map_err(Halt::Error)
    }

    fn try_end_time_slot(&mut self, _timestamp: u64) -> Result<(), Halt> {
        self.mature_deferred_assertion_region(AssertionDeferral::Final)
            .map_err(Halt::Error)?;
        Ok(())
    }

    fn try_finish_timed_step(&mut self, timestamp: u64) -> Result<(), Halt> {
        crate::backend::take_heap_fault(self.backend.heap_mut()).map_err(Halt::Error)?;
        self.heap_safepoint();
        self.start_sv_vcd(timestamp).map_err(|error| {
            Halt::Error(RuntimeErrorCode::Runtime {
                message: format!("VCD setup failed: {error}"),
                signals: Vec::new(),
            })
        })?;
        self.dirty = false;
        self.try_dump_unless_rewound(timestamp).map_err(|error| {
            Halt::Error(RuntimeErrorCode::Runtime {
                message: format!("VCD dump failed: {error}"),
                signals: Vec::new(),
            })
        })?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::simulator::runtime_events::RuntimeEvent;

    #[test]
    fn timed_interp_collects_unreachable_heap_strings_and_preserves_live_process_roots() {
        let source = r#"
module Tb;
    string current;
    int limit;
    initial begin
        limit = 1500;
        for (int i = 0; i < limit; i = i + 1) begin
            current = $sformatf("step_%0d", i);
            #1;
        end
    end
    initial begin
        automatic string held = $sformatf("held_%0d", 42);
        #1600;
        $display("done:%s:%s", held, current);
        $finish;
    end
endmodule
"#;
        let (sir, _) = crate::compile_sv_to_sir(
            &[(source, std::path::Path::new("gc_test.sv"))],
            "Tb",
            &[],
            &[],
            true,
            &crate::TraceOptions::default(),
            None,
            None,
            None,
            None,
            &[],
            &crate::OptimizeOptions::all(),
        )
        .unwrap();
        let laid_out = sir.into_laid_out(true);
        let mut executor = TimedInterpExecutor::new(&laid_out, true).unwrap();
        let schedule = celox_design::schedule::ScheduleModel::derive(
            &laid_out.design,
            &laid_out.runtime_schema,
        );
        let mut sim = celox_runtime::SimulationState::new(
            executor.backend(),
            celox_runtime::ResolvedSchedule::resolve(executor.backend(), &schedule),
        );
        let mut finished = false;
        for _ in 0..5000 {
            match sim.step(&mut executor).unwrap() {
                Some(_) => {
                    if executor.ever_finished() {
                        finished = true;
                        break;
                    }
                }
                None => {
                    finished = true;
                    break;
                }
            }
        }
        assert!(finished);
        let collections = executor.backend().heap().collections();
        let live_len = executor.backend().heap().len();
        assert!(
            collections > 0,
            "expected timed safepoint GC to run at least once"
        );
        assert!(
            live_len < 600,
            "expected unreachable strings to be collected, got {live_len} live entries (collections={collections}, handle_slots={}, process_roots={})",
            executor.heap.handle_slots.len(),
            executor.heap.process_roots.len()
        );
        let events = executor.drain_runtime_events(RuntimeFormatContext::default());
        assert!(
            events.iter().any(|event| matches!(
                event,
                RuntimeEvent::Display { message } if message == b"done:held_42:step_1499"
            )),
            "unexpected events: {events:?}"
        );
    }

    fn run_sv_timed_with_vcd(
        source: &str,
        top: &str,
        auto_vcd: bool,
        max_vcd_bytes: u64,
    ) -> Option<(Option<String>, String)> {
        let (sir, _) = crate::compile_sv_to_sir(
            &[(source, std::path::Path::new("vcd_test.sv"))],
            top,
            &[],
            &[],
            true,
            &crate::TraceOptions::default(),
            None,
            None,
            None,
            None,
            &[],
            &crate::OptimizeOptions::default(),
        )
        .unwrap();
        let mut laid_out = sir.into_laid_out_with_mode(true, crate::MemoryLayoutMode::Packed);
        laid_out.enable_vcd_tracking();
        let mut executor = TimedInterpExecutor::new(&laid_out, true).unwrap();
        if auto_vcd {
            executor.enable_vcd(max_vcd_bytes);
        } else {
            executor.set_vcd_max_bytes(max_vcd_bytes);
        }
        let schedule = celox_design::schedule::ScheduleModel::derive(
            &laid_out.design,
            &laid_out.runtime_schema,
        );
        let mut sim = celox_runtime::SimulationState::new(
            executor.backend(),
            celox_runtime::ResolvedSchedule::resolve(executor.backend(), &schedule),
        );
        for _ in 0..5000 {
            match sim.step(&mut executor).unwrap() {
                Some(_) if !sim.is_finished() && !executor.ever_finished() => {}
                _ => break,
            }
        }
        assert!(
            sim.is_finished() || executor.ever_finished(),
            "testbench did not reach $finish"
        );
        executor.finish_vcd().unwrap()
    }

    #[test]
    fn timed_interp_records_auto_vcd_with_four_state_hierarchy_and_timeprecision() {
        let source = r#"
module Top;
    timeunit 1ns;
    timeprecision 1ns;

    logic clk;
    logic [3:0] uninit_bus;
    logic hi_z;
    logic [3:0] count;

    Child dut (.clk(clk), .count(count));

    always #5 clk = ~clk;

    initial begin
        clk = 0;
        hi_z = 1'bz;
        #22 $finish;
    end
endmodule

module Child(input logic clk, output logic [3:0] count);
    timeunit 1ns;
    timeprecision 1ns;
    initial count = 4'd0;
    always_ff @(posedge clk) begin
        count <= count + 4'd1;
    end
endmodule
"#;
        let (filename, vcd) = run_sv_timed_with_vcd(source, "Top", true, 0).unwrap();
        assert_eq!(filename, None);
        assert!(vcd.contains("$timescale 1ns $end"), "{vcd}");
        assert!(vcd.contains("$scope module Top $end"), "{vcd}");
        assert!(vcd.contains("$scope module Top.dut $end"), "{vcd}");
        assert!(vcd.contains("bxxxx "), "{vcd}");
        assert!(vcd.contains("z"), "{vcd}");
        assert!(vcd.contains("#0\n"), "{vcd}");
        assert!(vcd.contains("#5\n"), "{vcd}");
        assert!(vcd.contains("#22\n"), "{vcd}");
    }

    #[test]
    fn timed_interp_supports_sv_dumpfile_dumpvars_and_controls() {
        let source = r#"
module Tb;
    timeunit 1ns;
    timeprecision 1ns;

    logic [3:0] a;
    logic [3:0] out;
    Sub dut (.a(a), .out(out));

    initial begin
        $dumpfile("custom.vcd");
        $dumpvars(1, Tb);
        a = 4'd1;
        #5;
        $dumpoff;
        a = 4'd2;
        #5;
        $dumpon;
        a = 4'd3;
        #5;
        $dumpall;
        $dumpflush;
        #5;
        $finish;
    end
endmodule

module Sub(input logic [3:0] a, output logic [3:0] out);
    logic [3:0] hidden_child;
    assign hidden_child = a ^ 4'hF;
    assign out = hidden_child;
endmodule
"#;
        let (filename, vcd) = run_sv_timed_with_vcd(source, "Tb", false, 0).unwrap();
        assert_eq!(filename.as_deref(), Some("custom.vcd"));
        assert!(vcd.contains("$scope module Tb $end"), "{vcd}");
        assert!(
            !vcd.contains("hidden_child"),
            "depth-1 $dumpvars(1, Tb) must exclude child signals:\n{vcd}"
        );
        assert!(vcd.contains("$dumpoff"), "{vcd}");
        assert!(vcd.contains("$dumpon"), "{vcd}");
        assert!(vcd.contains("$dumpall"), "{vcd}");
    }

    #[test]
    fn timed_interp_enforces_host_vcd_byte_cap_over_sv_dumplimit() {
        let source = r#"
module Tb;
    logic [31:0] ctr;
    initial begin
        $dumpvars(0, Tb);
        $dumplimit(0);
        ctr = 0;
        for (int i = 0; i < 200; i = i + 1) begin
            #1 ctr = i;
        end
        $finish;
    end
endmodule
"#;
        let (filename, vcd) = run_sv_timed_with_vcd(source, "Tb", false, 512).unwrap();
        assert_eq!(filename.as_deref(), Some("dump.vcd"));
        assert!(
            vcd.contains("$comment VCD dump limit reached $end"),
            "{vcd}"
        );
        assert!(
            vcd.len() < 4096,
            "expected capped VCD, got {} bytes",
            vcd.len()
        );
    }
}
