//! Host services called through the native scheduler's extern-function ABI.
//! Signal callbacks use a prepared invocation, with no backend method or state
//! slice borrowed across generated execution. They never re-enter simulation
//! scheduling; the generated caller settles their writes and resumes its waves.
pub(crate) use super::native_arena::Header as ArenaHeader;
pub(crate) use super::native_nba::Header as NbaHeader;
use super::*;
use celox_design::{HostRequestKind, HostRequestSite};

pub(crate) const SYMBOL: &str = "__celox_native_services_v11";

pub(crate) const BEFORE_DOMAINS: u64 = u64::MAX - 14;
/// A watched value may have changed (`SlotObserver::after_update`).
pub(crate) const AFTER_UPDATE: u64 = u64::MAX - 15;
/// A unit wrote a watched object (`celox_sir::extern_abi::VALUE_CHANGE_ID`):
/// show the observer the update now. What it does in return takes effect at
/// the next `AFTER_UPDATE`, which follows the unit.
pub(crate) const VALUE_CHANGE: u64 = u64::MAX - 16;
/// The bit of an `AFTER_UPDATE` result that requests a finish.
pub(crate) const FINISHED: u64 = 4;

pub(crate) const CHECKPOINT: u64 = u64::MAX;
pub(crate) const SCHEDULER_RUN: u64 = u64::MAX - 1;
pub(crate) const SCHEDULER_PASS: u64 = u64::MAX - 2;
pub(crate) const NBA_PUBLISH: u64 = u64::MAX - 3;
pub(crate) const PROCESS_PHASE: u64 = u64::MAX - 4;
pub(crate) const NBA_REQUEST: u64 = 1 << 63;
pub(crate) const ARENA_RESERVE_RECORDS: u64 = u64::MAX - 5;
pub(crate) const ARENA_RESERVE_IMAGES: u64 = u64::MAX - 6;
pub(crate) const ARENA_WAVE_LIMIT: u64 = u64::MAX - 7;
pub(crate) const GUARD_FAULT: u64 = u64::MAX - 8;
pub(crate) const COMB_BEFORE: u64 = u64::MAX - 9;
pub(crate) const COMB_AFTER: u64 = u64::MAX - 10;
pub(crate) const ARENA_RESERVE_NBA: u64 = u64::MAX - 11;
pub(crate) const NBA_TIME_OVERFLOW: u64 = u64::MAX - 13;
pub(crate) const ARENA_RESERVE_DELAYED_NBA: u64 = u64::MAX - 12;
/// The end of a slot of a run spanning several (`scheduler::native_slot_end`):
/// its deferred assertion reports mature; the result is 2 when the heap
/// wants the host before the next slot.
pub(crate) const SLOT_END: u64 = u64::MAX - 17;

pub(crate) fn signature() -> celox_design::ExternSignature {
    let integer = celox_design::ExternType::Integer {
        width: 64,
        signed: false,
    };
    celox_design::ExternSignature {
        pure: false,
        result: Some(integer),
        arguments: vec![integer; 5],
        directions: Vec::new(),
    }
}

pub(super) struct WriteSite {
    pub request: HostRequestSite<SignalSlot>,
    pub format: RuntimeEventSite,
}

pub(super) struct Metadata {
    pub layout: MemoryLayout,
    pub context: SignalSlot,
    pub events: SignalSlot,
    /// Per process, indexed by that process's FileIo request index.
    pub sites: Vec<Vec<Option<WriteSite>>>,
    /// Per process, the FileIo sites of the function units it calls, by
    /// their index among those (see [`celox_design::SiteProcess`]).
    pub function_sites: Vec<Vec<Option<WriteSite>>>,
    /// Per process, its and its function units' file I/O and plusargs
    /// requests, in their declaration order, which
    /// [`celox_design::host_request_site`] numbers: the native service
    /// serves those [`supported`] passes other than formatted writes.
    pub requests: Vec<Vec<HostRequestSite<SignalSlot>>>,
    /// Per process, the name `%m` prints for its instance, which a
    /// `$sformatf` of it formats with ([`super::format::format_message`]).
    pub process_scopes: Vec<Option<String>>,
    pub runtime_sites: Vec<RuntimeEventSite>,
    pub process_names: Vec<String>,
    pub nbas: Vec<Vec<celox_design::NbaSite<SignalSlot>>>,
    pub native_nbas: Vec<celox_design::NbaSite<SignalSlot>>,
    pub host_inputs: crate::HashMap<SignalSlot, Vec<usize>>,
    pub flagged: Vec<(usize, usize)>,
    pub deferred_groups: Vec<(u32, usize)>,
    pub has_deferred: bool,
}

pub(crate) fn supported<A>(site: &HostRequestSite<A>) -> bool {
    match (site.kind, site.operation) {
        // `$fwrite`, `$fdisplay` and their relatives.
        (HostRequestKind::FileIo, 2 | 3) => site.results.is_empty() && !site.args.is_empty(),
        // `$fopen`, which returns the descriptor.
        (HostRequestKind::FileIo, 0) => site.results.len() == 1 && !site.args.is_empty(),
        // `$fclose`.
        (HostRequestKind::FileIo, 1) => site.results.is_empty() && site.args.len() == 1,
        // `$writememh` and `$writememb` capture the path and optional bounds.
        (HostRequestKind::FileIo, 4 | 5) => {
            site.results.is_empty() && (2..=4).contains(&site.args.len())
        }
        // `$fflush`, of one file or of all.
        (HostRequestKind::FileIo, 6) => site.results.is_empty() && site.args.len() <= 1,
        // `$fread` into an integral variable; a memory keeps the reference
        // loop's service.
        (HostRequestKind::FileIo, 13) => {
            site.results.len() == 2
                && !site.args.is_empty()
                && site.strings.get(3).is_some_and(|memory| memory == "0")
        }
        // `$test$plusargs` and `$value$plusargs`, whose arguments the run
        // fixes.
        (HostRequestKind::Plusargs, 0) => site.args.len() == 1 && site.results.len() == 1,
        (HostRequestKind::Plusargs, 1) => site.args.len() == 1 && site.results.len() == 2,
        // `$sformatf`, of a constant or a run-time format.
        (HostRequestKind::Format, _) => site.results.len() == 1,
        _ => false,
    }
}

/// Whether the native service writes `site`'s output with a format
/// ([`WriteSite`]) rather than serving it as [`Metadata::requests`] holds it.
fn formatted(site: &HostRequestSite<SignalSlot>) -> bool {
    site.kind == HostRequestKind::FileIo && matches!(site.operation, 2 | 3)
}

/// The name `%m` prints for the instance of `process`, as the reference
/// loop's `process_scope` makes it.
fn process_scope(program: &RuntimeProgram, process: usize) -> Option<String> {
    let process = &program.runtime_schema.processes[process];
    program
        .design
        .instance(process.status.instance_id)
        .map(|instance| {
            let top = program
                .design
                .root_instance()
                .map(|root| root.module_name.as_str())
                // The root of several tops is not part of a name.
                .filter(|_| !program.design.hidden_root)
                .unwrap_or("");
            std::iter::once(top)
                .chain(instance.display_path.iter().map(String::as_str))
                .filter(|part| !part.is_empty())
                .collect::<Vec<_>>()
                .join(".")
        })
}

impl Metadata {
    pub(super) fn new<B: SimBackend>(backend: &B, program: &RuntimeProgram) -> Option<Arc<Self>> {
        if !program
            .runtime_schema
            .extern_functions
            .iter()
            .any(|function| function.name == SYMBOL)
        {
            return None;
        }
        let mut sites: Vec<Vec<Option<WriteSite>>> = program
            .runtime_schema
            .processes
            .iter()
            .map(|_| Vec::new())
            .collect();
        let mut function_sites: Vec<Vec<Option<WriteSite>>> =
            sites.iter().map(|_| Vec::new()).collect();
        let mut requests: Vec<Vec<HostRequestSite<SignalSlot>>> =
            sites.iter().map(|_| Vec::new()).collect();
        for request in &program.runtime_schema.host_request_sites {
            if !matches!(
                request.kind,
                HostRequestKind::FileIo | HostRequestKind::Plusargs | HostRequestKind::Format
            ) {
                continue;
            }
            let resolved = request.map(&mut |address| backend.resolve_signal(&address));
            requests[request.process.index()].push(resolved.clone());
            if request.kind != HostRequestKind::FileIo {
                continue;
            }
            let supported = supported(&resolved)
                && formatted(&resolved)
                && resolved
                    .args
                    .iter()
                    .all(|arg| arg.id.array_layout.is_none());
            let site = if supported {
                // See `run_file_io_request`: a resolved home names the scope.
                let scope = match &request.scope {
                    Some(celox_design::FormatScope::Absolute(name)) => Some(name.clone()),
                    _ => process_scope(program, request.process.index()),
                };
                let format = RuntimeEventSite {
                    kind: RuntimeEventKind::Write,
                    template: request.strings.first().cloned(),
                    sizing: DisplaySizing::Ieee,
                    scope,
                    location: None,
                    assertion: None,
                    deferred: None,
                    timestamp_arg: false,
                    // The last value is the format of `%t` when the call
                    // ran.
                    time_format_arg: request
                        .strings
                        .get(1)
                        .is_some_and(|text| text == celox_design::TIME_FORMAT_ARGUMENT),
                    arg_widths: Vec::new(),
                    arg_signed: Vec::new(),
                    arg_is_string: Vec::new(),
                    arg_float_precision: Vec::new(),
                    arg_is_handle: Vec::new(),
                    home: None,
                };
                Some(WriteSite {
                    request: resolved,
                    format,
                })
            } else {
                None
            };
            let listed = if request.process.is_function_site() {
                &mut function_sites
            } else {
                &mut sites
            };
            listed[request.process.index()].push(site);
        }
        let scheduler = program.runtime_schema.scheduler.as_ref()?;
        let mut nbas: Vec<Vec<_>> = program
            .runtime_schema
            .processes
            .iter()
            .map(|_| Vec::new())
            .collect();
        for site in &program.runtime_schema.nba_sites {
            if scheduler
                .fallback
                .get(site.process)
                .is_some_and(Option::is_none)
            {
                nbas[site.process].push(site.map(|address| backend.resolve_signal(&address)));
            }
        }
        let flagged = nbas
            .iter()
            .enumerate()
            .flat_map(|(process, sites)| {
                sites
                    .iter()
                    .enumerate()
                    .filter(|(_, site)| site.pending.is_some())
                    .map(move |(site, _)| (process, site))
            })
            .collect();
        let mut deferred_groups = Vec::new();
        for observer in &program.runtime_schema.comb_observers {
            if matches!(
                program.runtime_schema.runtime_event_sites[observer.site_id as usize].deferred,
                Some(celox_design::DeferredSite::Action { .. })
            ) && !deferred_groups
                .iter()
                .any(|&(group, _)| group == observer.activation_group)
            {
                deferred_groups.push((observer.activation_group, observer.site_id as usize));
            }
        }
        let mut host_inputs: crate::HashMap<SignalSlot, Vec<usize>> = crate::HashMap::default();
        for (id, signal) in crate::scheduler::host_inputs::signals(&program.runtime_schema)
            .into_iter()
            .enumerate()
        {
            host_inputs
                .entry(backend.resolve_signal(&signal))
                .or_default()
                .push(id);
        }
        let has_deferred = !deferred_groups.is_empty()
            || program
                .runtime_schema
                .runtime_event_sites
                .iter()
                .any(|site| site.deferred.is_some());
        Some(Arc::new(Self {
            host_inputs,
            native_nbas: program
                .runtime_schema
                .nba_sites
                .iter()
                .map(|site| site.map(|address| backend.resolve_signal(&address)))
                .collect(),
            deferred_groups,
            has_deferred,
            nbas,
            flagged,
            layout: backend.layout().clone(),
            context: {
                let mut context = backend.resolve_signal(&scheduler.slots.defer_limit_settle);
                context.offset += celox_design::SCHEDULER_HOST_CONTEXT_BIT / 8;
                context.width = 64;
                context
            },
            events: backend.resolve_signal(&scheduler.slots.events),
            sites,
            function_sites,
            requests,
            process_scopes: (0..program.runtime_schema.processes.len())
                .map(|process| process_scope(program, process))
                .collect(),
            runtime_sites: program.runtime_schema.runtime_event_sites.clone(),
            process_names: program
                .runtime_schema
                .process_origins
                .iter()
                .map(ToString::to_string)
                .collect(),
        }))
    }
}

pub(super) trait ObserverService {
    fn before_domains(
        &mut self,
        time: u64,
        metadata: &Metadata,
        arena: &mut super::native_arena::Arena,
    ) -> u64;

    fn after_update(
        &mut self,
        time: u64,
        metadata: &Metadata,
        arena: &mut super::native_arena::Arena,
    ) -> u64;

    /// [`Self::after_update`] inside a unit: what the observer does takes
    /// effect at the next update point, and the host inputs it writes stay
    /// logged until then.
    fn value_change(&mut self, time: u64);
}

pub(super) struct SlotService<'a, B: SimBackend> {
    pub backend: &'a mut B,
    pub observer: Option<&'a mut (dyn crate::SlotObserver<B> + 'static)>,
    pub watch: &'a mut celox_runtime::HostWatch,
    pub signals: &'a mut celox_runtime::SignalTable,
    pub dirty: &'a mut bool,
    /// What the observer did at value change points since the last update
    /// point, encoded as the result of `AFTER_UPDATE`.
    pub changed: &'a mut u64,
}

impl<B: SimBackend> ObserverService for SlotService<'_, B> {
    fn before_domains(
        &mut self,
        time: u64,
        metadata: &Metadata,
        arena: &mut super::native_arena::Arena,
    ) -> u64 {
        self.show(time, Some((metadata, arena)), |observer, io, time| {
            observer.before_domains(io, time)
        })
    }

    fn after_update(
        &mut self,
        time: u64,
        metadata: &Metadata,
        arena: &mut super::native_arena::Arena,
    ) -> u64 {
        let changed = std::mem::take(self.changed);
        // A finish requested at a value change point ends the run before
        // the observer sees another update, as in the reference loop.
        if changed & FINISHED != 0 {
            return changed;
        }
        self.show(time, Some((metadata, arena)), |observer, io, time| {
            observer.after_update(io, time)
        }) | changed
    }

    fn value_change(&mut self, time: u64) {
        if *self.changed & FINISHED != 0 {
            return;
        }
        *self.changed |= self.show(time, None, |observer, io, time| {
            observer.after_update(io, time)
        });
    }
}

impl<B: SimBackend> SlotService<'_, B> {
    /// Show the observer the state at `time`; the result encodes whether it
    /// wrote (bit 1) and requested a finish (bit 2). The host inputs it
    /// writes are packed into `inputs`, or stay logged without one.
    fn show(
        &mut self,
        time: u64,
        inputs: Option<(&Metadata, &mut super::native_arena::Arena)>,
        show: impl FnOnce(&mut dyn crate::SlotObserver<B>, &mut crate::SlotIo<'_, B>, u64),
    ) -> u64 {
        let mut io = crate::SlotIo::new(crate::IOContext {
            backend: self.backend,
            watch: self.watch,
            signals: self.signals,
        });
        if let Some(observer) = self.observer.as_deref_mut() {
            show(observer, &mut io, time);
        }
        let wrote = io.wrote();
        let finish = io.finish_requested();
        *self.dirty |= wrote;
        if !finish && let Some((metadata, arena)) = inputs {
            pack_host_inputs(self.backend, metadata, arena, self.watch.take_log());
        }
        // A finish precedes host-write observation in the reference round.
        // Keep its pending log in the saved state rather than a transient arena.
        (u64::from(wrote) * 2) | (u64::from(finish) * FINISHED)
    }
}

pub(super) fn pack_host_inputs<B: SimBackend>(
    backend: &B,
    metadata: &Metadata,
    arena: &mut super::native_arena::Arena,
    writes: Vec<(SignalSlot, (BigUint, BigUint))>,
) {
    arena.host_values.clear();
    for (signal, value) in writes {
        let Some(ids) = metadata.host_inputs.get(&signal) else {
            continue;
        };
        let final_value = backend.get_four_state(signal);
        let words = signal.width.div_ceil(64);
        let masks = backend.layout().four_state && signal.is_4state;
        let planes = if masks { 2 } else { 1 };
        for &id in ids {
            for (header_id, (value, mask)) in [(id as u64, &value), (0, &final_value)] {
                let start = arena.host_values.len();
                arena.host_values.resize(start + 8 + words * planes, 0);
                arena.host_values[start] = header_id;
                for (word, value) in value.iter_u64_digits().take(words).enumerate() {
                    arena.host_values[start + 8 + word] = value;
                }
                if masks {
                    for (word, value) in mask.iter_u64_digits().take(words).enumerate() {
                        arena.host_values[start + 8 + words + word] = value;
                    }
                }
            }
        }
    }
    arena.header.host_values = arena.host_values.as_mut_ptr();
    arena.header.host_words = arena.host_values.len() as u64;
}

#[repr(C)]
pub(super) struct Scope<'a> {
    // Generated code reads this first pointer; Arena's first member is Header.
    pub arena: &'a mut super::native_arena::Arena,
    pub metadata: &'a Metadata,
    pub state: *const u8,
    pub state_size: usize,
    #[expect(
        clippy::disallowed_types,
        reason = "cross-thread: the simulator's pending runtime events, which a RuntimeEventDrain handle on another thread also locks"
    )]
    pub pending: &'a Arc<std::sync::Mutex<PendingRuntimeEvents>>,
    #[expect(
        clippy::disallowed_types,
        reason = "cross-thread: the runtime-event read sequence, which a RuntimeEventDrain handle on another thread also advances"
    )]
    pub read_seq: &'a AtomicU64,
    pub error: Option<RuntimeErrorCode>,
    pub calls: u64,
    pub return_budget: u64,
    pub round_budget: u64,
    pub nbas: &'a mut std::collections::VecDeque<celox_runtime::NbaUpdate>,
    pub delayed: &'a mut std::collections::VecDeque<(u64, celox_runtime::NbaUpdate)>,
    pub pending_scan: usize,
    pub comb_before: Vec<bool>,
    pub observer: Option<&'a mut dyn ObserverService>,
    /// The observer watches every update (`AFTER_UPDATE`).
    pub updates: bool,
    /// The run's plusargs, which `$test$plusargs` and `$value$plusargs` read.
    pub plusargs: &'a celox_runtime::plusargs::Plusargs,
}

impl Scope<'_> {
    /// Pass this separately borrowed host context through a private state slot.
    /// Generated code loads it as the first argument of the ordinary C call.
    pub(super) fn run<B: SimBackend>(
        &mut self,
        backend: &mut B,
        index: usize,
    ) -> (Result<(), RuntimeErrorCode>, Option<RuntimeErrorCode>) {
        self.run_call(|| (backend.run_process(index), None)).0
    }

    pub(super) fn run_prepared(
        &mut self,
        call: celox_runtime::backend::PreparedProcess,
    ) -> (
        (Result<(), RuntimeErrorCode>, Option<RuntimeErrorCode>),
        Option<std::time::Duration>,
    ) {
        self.run_call(|| {
            // SAFETY: the owner retains the backend exclusively. Only SlotIo
            // may borrow it synchronously; it cannot execute or promote code.
            unsafe { call.invoke() }
        })
    }

    fn run_call(
        &mut self,
        run: impl FnOnce() -> (Result<(), RuntimeErrorCode>, Option<std::time::Duration>),
    ) -> (
        (Result<(), RuntimeErrorCode>, Option<RuntimeErrorCode>),
        Option<std::time::Duration>,
    ) {
        self.arena.header.wave_limit = self.round_budget;
        self.arena.header.guard_valid = 0;
        self.arena.header.work_limit = self
            .round_budget
            .saturating_mul(self.metadata.process_names.len().max(1) as u64);
        self.arena.header.return_limit = self.return_budget;
        if let Err(error) = self.import_nbas() {
            let _ = self.export_nbas();
            return ((Err(error), self.error.take()), None);
        }
        self.arena.header.slot_observer = u64::from(self.observer.is_some());
        self.arena.header.observes_updates = u64::from(self.observer.is_some() && self.updates);
        let pointer = std::ptr::from_mut(self) as u64;
        let offset = self.metadata.context.offset;
        if offset
            .checked_add(8)
            .is_none_or(|end| end > self.state_size)
        {
            return (
                (
                    Err(Self::fault("native service context exceeds state image")),
                    None,
                ),
                None,
            );
        }
        // SAFETY: the image is interior mutable and exclusively executed. The
        // slot is validated above and no Rust reference into it is retained.
        let slot = unsafe { self.state.add(offset).cast_mut().cast::<u64>() };
        let previous = unsafe { slot.read_unaligned() };
        unsafe { slot.write_unaligned(pointer) };
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(run));
        unsafe { slot.write_unaligned(previous) };
        self.arena.header.slot_observer = 0;
        self.arena.header.observes_updates = 0;
        let (result, elapsed) = match result {
            Ok(result) => result,
            Err(panic) => std::panic::resume_unwind(panic),
        };
        let exported = self.export_nbas();
        ((result.and(exported), self.error.take()), elapsed)
    }

    fn store_value(
        &mut self,
        signal: SignalSlot,
        value: &(BigUint, BigUint),
    ) -> Result<(), RuntimeErrorCode> {
        // The same bounds used for reads cover the planes written below.
        let before = self.value(signal)?;
        let plane = celox_state_layout::get_byte_size(signal.width);
        let count = if self.metadata.layout.four_state && signal.is_4state {
            2
        } else {
            1
        };
        for (index, value) in [&value.0, &value.1].into_iter().take(count).enumerate() {
            let bytes = value.to_bytes_le();
            if bytes.len() > plane {
                return Err(Self::fault("native NBA value exceeds its state plane"));
            }
            // SAFETY: native state uses interior-mutable storage, remains live
            // for the synchronous call, and the validated range covers this
            // plane. Generated code is paused and holds no Rust reference to it.
            unsafe {
                let target = self.state.add(signal.offset + index * plane).cast_mut();
                std::ptr::write_bytes(target, 0, plane);
                std::ptr::copy_nonoverlapping(bytes.as_ptr(), target, bytes.len());
            }
        }
        if let Some(settle) = &self.metadata.layout.settle
            && self.value(signal)? != before
        {
            // SAFETY: this scope owns synchronous access to the state image
            // described by the same layout. These writes bypass backend.set.
            unsafe { settle.mark_range(self.state.cast_mut(), signal.offset, plane * count) };
        }
        Ok(())
    }

    fn import_record(
        &mut self,
        update: &celox_runtime::NbaUpdate,
        due: Option<u64>,
    ) -> Result<(), RuntimeErrorCode> {
        // Snapshots identify logical targets, not generated site numbers.
        // All static NBA destinations have a publication descriptor, including
        // values staged by a cold initializer before the first native run.
        let (id, site) = self
            .metadata
            .native_nbas
            .iter()
            .enumerate()
            .filter(|(_, site)| {
                site.target == update.target
                    && site.width >= update.width
                    && (update.value.1 == BigUint::default()
                        || (self.metadata.layout.four_state && site.value.is_4state))
            })
            .max_by_key(|(_, site)| site.width)
            .ok_or_else(|| Self::fault("queued NBA target has no native publication descriptor"))?;
        let masks = self.metadata.layout.four_state && site.value.is_4state;
        let words = site.width.div_ceil(64);
        if update.value.0.bits() > (words * 64) as u64
            || update.value.1.bits() > (words * 64) as u64
        {
            return Err(Self::fault("queued NBA exceeds its native staging format"));
        }
        let mut record = vec![0u64; 8 + words * if masks { 2 } else { 1 }];
        record[1] = due.unwrap_or_default();
        record[2] = id as u64;
        record[3] = update.lsb as u64;
        record[4] = update.width as u64;
        record[6] = self.arena.header.nba.sequence;
        record[7] = 1;
        for (index, value) in update.value.0.iter_u64_digits().enumerate() {
            record[8 + index] = value;
        }
        if masks {
            for (index, mask) in update.value.1.iter_u64_digits().enumerate() {
                record[8 + words + index] = mask;
            }
        }
        if due.is_some() {
            let required = self.arena.header.nba.delayed_len + 1;
            self.arena
                .nba
                .reserve_delayed(&mut self.arena.header.nba, required)?;
        }
        let pointer = self.arena.nba.import(&mut self.arena.header.nba, &record)?;
        if due.is_some() {
            // Input is ordered by (time, issue order). A sorted array is also
            // a min-heap; generated code owns all subsequent heap operations.
            self.arena
                .nba
                .append_delayed(&mut self.arena.header.nba, pointer)?;
            self.arena.header.nba.sequence += 1;
        } else {
            self.arena
                .nba
                .append_imported(&mut self.arena.header.nba, pointer)?;
        }
        Ok(())
    }

    fn import_nbas(&mut self) -> Result<(), RuntimeErrorCode> {
        while let Some(update) = self.nbas.front().cloned() {
            self.import_record(&update, None)?;
            self.nbas.pop_front();
        }
        while let Some((time, update)) = self.delayed.front().cloned() {
            self.import_record(&update, Some(time))?;
            self.delayed.pop_front();
        }
        Ok(())
    }

    fn decode_nba(&self, pointer: u64) -> Result<celox_runtime::NbaUpdate, RuntimeErrorCode> {
        let header = self
            .arena
            .nba
            .record(pointer, 8)
            .ok_or_else(|| Self::fault("invalid native NBA record"))?;
        let site = usize::try_from(header[2])
            .ok()
            .and_then(|site| self.metadata.native_nbas.get(site))
            .ok_or_else(|| Self::fault("invalid native NBA site"))?;
        let lsb =
            usize::try_from(header[3]).map_err(|_| Self::fault("invalid native NBA range"))?;
        let width =
            usize::try_from(header[4]).map_err(|_| Self::fault("invalid native NBA range"))?;
        let words = site.width.div_ceil(64);
        let masks = self.metadata.layout.four_state && site.value.is_4state;
        let record = self
            .arena
            .nba
            .record(pointer, 8 + words * if masks { 2 } else { 1 })
            .ok_or_else(|| Self::fault("invalid native NBA value"))?;
        let plane = |slice: &[u64]| {
            BigUint::new(
                slice
                    .iter()
                    .flat_map(|&word| [word as u32, (word >> 32) as u32])
                    .collect(),
            )
        };
        let value = plane(&record[8..8 + words]);
        let mask = if masks {
            plane(&record[8 + words..8 + words * 2])
        } else {
            BigUint::default()
        };
        Ok(celox_runtime::NbaUpdate {
            target: site.target,
            lsb,
            width,
            value: (value, mask),
            string_index: None,
            drive: false,
            at_event: Default::default(),
        })
    }

    /// Portable serialization at invocation boundaries; the generated scheduler
    /// owns both queues throughout the run.
    fn export_nbas(&mut self) -> Result<(), RuntimeErrorCode> {
        while self.arena.header.nba.head != 0 {
            let pointer = self.arena.header.nba.head;
            let header = self
                .arena
                .nba
                .record(pointer, 8)
                .ok_or_else(|| Self::fault("invalid native NBA record"))?;
            let (next, class) = (header[0], header[5]);
            let update = self.decode_nba(pointer)?;
            self.nbas.push_back(update);
            self.arena
                .nba
                .release(&mut self.arena.header.nba, pointer, class)?;
            self.arena.header.nba.head = next;
        }
        self.arena.header.nba.tail = 0;
        let mut pending = Vec::new();
        for &pointer in self.arena.nba.delayed_records(&self.arena.header.nba)? {
            let record = self
                .arena
                .nba
                .record(pointer, 8)
                .ok_or_else(|| Self::fault("invalid native delayed NBA record"))?;
            pending.push((record[1], record[6], pointer, record[5]));
        }
        pending.sort_unstable_by_key(|&(time, sequence, _, _)| (time, sequence));
        // Decode before releasing any record, so malformed state cannot cause
        // an exported queue to retain freed native pointers.
        let updates: Result<Vec<_>, _> = pending
            .iter()
            .map(|&(time, _, pointer, _)| self.decode_nba(pointer).map(|update| (time, update)))
            .collect();
        let updates = updates?;
        for (_, _, pointer, class) in pending {
            self.arena
                .nba
                .release(&mut self.arena.header.nba, pointer, class)?;
        }
        self.delayed.extend(updates);
        self.arena.header.nba.delayed_len = 0;
        self.arena.header.nba.sequence = 0;
        Ok(())
    }

    fn queue_nba(&mut self, process: u64, index: u64) -> Result<(), RuntimeErrorCode> {
        let site = self
            .metadata
            .nbas
            .get(process as usize)
            .and_then(|sites| sites.get(index as usize))
            .cloned()
            .ok_or_else(|| Self::fault("invalid native NBA site"))?;
        if let Some(pending) = site.pending {
            self.store_value(pending, &(BigUint::default(), BigUint::default()))?;
        }
        if site.width == 0 || site.lsb >= site.target.width {
            return Ok(());
        }
        self.nbas.push_back(celox_runtime::NbaUpdate {
            target: site.target,
            lsb: site.lsb,
            width: site.width,
            value: self.value(site.value)?,
            string_index: None,
            drive: false,
            at_event: Default::default(),
        });
        Ok(())
    }

    /// Publish the queued and flagged nonblocking updates at `timestamp`,
    /// one at a time. A flagged site with a delay, such as a fused
    /// flip-flop's `q <= #1 d`, is queued for its due time instead (IEEE
    /// 1800-2023 9.4.5, 10.4.2), as the generated queues do where they
    /// hold the updates.
    fn publish_nba(&mut self, timestamp: u64) -> Result<u64, RuntimeErrorCode> {
        loop {
            let update = if let Some(update) = self.nbas.pop_front() {
                Some(update)
            } else {
                let mut update = None;
                while let Some(&(process, index)) = self.metadata.flagged.get(self.pending_scan) {
                    self.pending_scan += 1;
                    let site = self.metadata.nbas[process][index].clone();
                    let pending = site.pending.expect("flagged NBA site");
                    if self.value(pending)?.0.bit(0) {
                        self.store_value(pending, &(BigUint::default(), BigUint::default()))?;
                        if site.width == 0 || site.lsb >= site.target.width {
                            continue;
                        }
                        let flagged = celox_runtime::NbaUpdate {
                            target: site.target,
                            lsb: site.lsb,
                            width: site.width,
                            value: self.value(site.value)?,
                            string_index: None,
                            drive: false,
                            at_event: Default::default(),
                        };
                        if site.delay > 0 {
                            let due = timestamp.checked_add(site.delay).ok_or_else(|| {
                                RuntimeErrorCode::Runtime {
                                    message: "nonblocking assignment delay overflows simulation \
                                              time"
                                        .into(),
                                    signals: Vec::new(),
                                }
                            })?;
                            self.delayed.push_back((due, flagged));
                            continue;
                        }
                        update = Some(flagged);
                        break;
                    }
                }
                update
            };
            let Some(update) = update else {
                self.pending_scan = 0;
                return Ok(0);
            };
            let before = self.value(update.target)?;
            let value = update.merge_into(&before);
            self.store_value(update.target, &value)?;
            // The compiled caller marks comb dirty and checks its waiters for a
            // changed publication. Identical writes cannot wake value-change or
            // edge waiters; consume them here without requesting another settle.
            // Compare the stored representation, including partial writes
            // and targets which do not keep an unknown-mask plane.
            if self.value(update.target)? != before {
                return Ok(2);
            }
        }
    }

    fn charge_scheduler(
        &mut self,
        process: u64,
        request: u64,
        timestamp: u64,
    ) -> Result<(), RuntimeErrorCode> {
        let header = &mut self.arena.header;
        header.guard_timestamp(timestamp);
        if request == SCHEDULER_RUN {
            header.recent[(header.recent_next % header.recent.len() as u64) as usize] = process;
            header.recent_next = header.recent_next.saturating_add(1);
            header.work = header.work.saturating_add(1);
            // Ordinary suspensions do not consume the process-return budget.
            // This separate bound covers cycling through the native work list.
            if header.work > header.work_limit {
                return Err(self.scheduler_fault(timestamp, "work-list"));
            }
        } else {
            header.passes = header.passes.saturating_add(1);
            header.work = 0;
            if header.passes > header.wave_limit {
                return Err(self.scheduler_fault(timestamp, "round"));
            }
        }
        Ok(())
    }

    fn scheduler_fault(&self, timestamp: u64, budget: &str) -> RuntimeErrorCode {
        let header = &self.arena.header;
        let used = header.recent_next.min(header.recent.len() as u64) as usize;
        let mut processes = header.recent[..used].to_vec();
        processes.retain(|&process| process != u64::MAX);
        processes.sort_unstable();
        processes.dedup();
        let names: Vec<_> = processes
            .into_iter()
            .map(|process| {
                self.metadata
                    .process_names
                    .get(process as usize)
                    .cloned()
                    .unwrap_or_else(|| format!("process {process}"))
            })
            .collect();
        let origins = if names.is_empty() {
            String::new()
        } else {
            format!(": processes keep resuming: {}", names.join(", "))
        };
        Self::fault(format!(
            "time slot at {timestamp} does not settle within its {budget} budget{origins}"
        ))
    }

    fn charge_return(&mut self, process: u64, timestamp: u64) -> Result<(), RuntimeErrorCode> {
        let header = &mut self.arena.header;
        header.guard_timestamp(timestamp);
        header.returns = header.returns.saturating_add(1);
        if header.returns > header.return_limit {
            return Err(self.return_fault(process));
        }
        Ok(())
    }

    fn return_fault(&self, process: u64) -> RuntimeErrorCode {
        let name = self
            .metadata
            .process_names
            .get(process as usize)
            .cloned()
            .unwrap_or_else(|| format!("process {process}"));
        Self::fault(format!("{name} does not suspend within one time slot"))
    }

    fn fault(message: impl Into<String>) -> RuntimeErrorCode {
        RuntimeErrorCode::Runtime {
            message: message.into(),
            signals: Vec::new(),
        }
    }

    fn state_bytes(&self, offset: usize, len: usize) -> Option<&[u8]> {
        if offset.checked_add(len)? > self.state_size {
            return None;
        }
        // SAFETY: The caller keeps the state alive and native code is paused
        // for this synchronous service. The range above is inside the image.
        Some(unsafe { std::slice::from_raw_parts(self.state.add(offset), len) })
    }

    fn packed(&self, signal: SignalSlot) -> Option<&[u8]> {
        let count = if self.metadata.layout.four_state && signal.is_4state {
            2
        } else {
            1
        };
        self.state_bytes(signal.offset, signal.width.div_ceil(8).checked_mul(count)?)
    }

    fn value(&self, signal: SignalSlot) -> Result<(BigUint, BigUint), RuntimeErrorCode> {
        let bounds = || Self::fault("native file-write argument is outside simulation state");
        let unknowns = self.metadata.layout.four_state && signal.is_4state;
        if let Some(array) = signal.array_layout {
            // A dump reads a narrowed view. Its mask remains one full
            // plane after its value, even for a single element.
            let size = array
                .element_count
                .checked_mul(array.element_stride)
                .ok_or_else(bounds)?;
            let read = |offset| {
                self.state_bytes(offset, size)
                    .map(|bytes| array.gather(bytes))
                    .ok_or_else(bounds)
            };
            let value = read(signal.offset)?;
            let mask = if unknowns {
                read(
                    signal
                        .offset
                        .checked_add(array.plane_size)
                        .ok_or_else(bounds)?,
                )?
            } else {
                BigUint::default()
            };
            return Ok((value, mask));
        }
        let plane = celox_state_layout::get_byte_size(signal.width);
        let bytes = self.packed(signal).ok_or_else(bounds)?;
        let bits = (BigUint::from(1u8) << signal.width) - 1u8;
        let value = BigUint::from_bytes_le(&bytes[..plane]) & &bits;
        let mask = if unknowns {
            BigUint::from_bytes_le(&bytes[plane..]) & bits
        } else {
            BigUint::default()
        };
        Ok((value, mask))
    }

    fn drain_events(&self, pending: &mut PendingRuntimeEvents) -> Result<(), RuntimeErrorCode> {
        let offset = celox_state_layout::STATE_HEADER_RUNTIME_EVENT_ADDR_OFFSET;
        if offset + 8 > self.state_size {
            return Err(Self::fault("native state has no runtime-event header"));
        }
        // SAFETY: the native ABI installs this live event-buffer pointer before
        // entering compiled code; this callback executes synchronously after
        // earlier records have been committed.
        let pointer = unsafe { self.state.add(offset).cast::<*const u8>().read_unaligned() };
        let layout = &self.metadata.layout;
        let initial_read_seq = self.read_seq.load(Ordering::Acquire);
        let mut read_seq = initial_read_seq;
        #[expect(
            clippy::disallowed_types,
            reason = "FFI/JIT: loads sequence words of the runtime-event ring buffer that JIT-compiled code publishes with release stores"
        )]
        let mut events = if pointer.is_null() {
            Vec::new()
        } else {
            let size = celox_state_layout::RUNTIME_EVENT_HEADER_SIZE
                + layout.runtime_event_capacity * layout.runtime_event_slot_size;
            collect_runtime_events(
                layout,
                &self.metadata.runtime_sites,
                &mut read_seq,
                size,
                |offset| unsafe { pointer.add(offset).cast::<u64>().read_volatile() },
                |offset| unsafe {
                    (&*pointer.add(offset).cast::<AtomicU64>()).load(Ordering::Acquire)
                },
            )
        };
        if read_seq != initial_read_seq {
            self.read_seq.store(read_seq, Ordering::Release);
        }
        if !events.is_empty() {
            let heap = self.heap()?;
            for event in &mut events {
                event.resolve_handles(heap);
            }
            pending.extend(events, layout.runtime_event_capacity);
            pending.resolve_deferred_handles(heap);
        }
        Ok(())
    }

    /// The heap of the active native backend. It installs its heap after
    /// code adoption, so the current pointer is read rather than retaining
    /// the earlier tier's.
    /// The design's file I/O, which the heap holds with its memory-file
    /// reader (see `Simulator::files`).
    fn files(&mut self) -> Result<&mut celox_runtime::file_io::FileIo, RuntimeErrorCode> {
        // SAFETY: the backend keeps the heap it installs in this state
        // image alive while the image runs, and no heap call of the code is
        // active while it calls the host.
        let heap = unsafe {
            self.state
                .add(celox_state_layout::STATE_HEADER_HEAP_ADDR_OFFSET)
                .cast::<*mut celox_heap::Heap>()
                .read_unaligned()
                .as_mut()
        }
        .ok_or_else(|| Self::fault("native state has no active heap"))?;
        heap.memory_file_reader_mut()
            .and_then(|reader| {
                reader
                    .as_any_mut()
                    .downcast_mut::<crate::HostMemoryFileReader>()
            })
            .map(crate::HostMemoryFileReader::file_io_mut)
            .ok_or_else(|| Self::fault("native state has no file I/O"))
    }

    /// [`Self::heap`], for interning a string result.
    fn heap_mut(&mut self) -> Result<&mut celox_heap::Heap, RuntimeErrorCode> {
        // SAFETY: as in `files`.
        unsafe {
            self.state
                .add(celox_state_layout::STATE_HEADER_HEAP_ADDR_OFFSET)
                .cast::<*mut celox_heap::Heap>()
                .read_unaligned()
                .as_mut()
        }
        .ok_or_else(|| Self::fault("native state has no active heap"))
    }

    fn heap(&self) -> Result<&celox_heap::Heap, RuntimeErrorCode> {
        // SAFETY: the backend keeps the heap it installs in this state
        // image alive while the image runs.
        unsafe {
            self.state
                .add(celox_state_layout::STATE_HEADER_HEAP_ADDR_OFFSET)
                .cast::<*const celox_heap::Heap>()
                .read_unaligned()
                .as_ref()
        }
        .ok_or_else(|| Self::fault("native state has no active heap"))
    }

    fn capture_enabled(&self, site: usize) -> bool {
        // SAFETY: the backend installs a live flags array for every event site;
        // this scope and its metadata belong to that same state image.
        unsafe {
            let pointer = self
                .state
                .add(celox_state_layout::STATE_HEADER_COMB_CAPTURE_ENABLED_ADDR_OFFSET)
                .cast::<*const u8>()
                .read_unaligned();
            *pointer.add(site) != 0
        }
    }

    fn before_comb(&mut self) -> Result<(), RuntimeErrorCode> {
        self.comb_before = self
            .metadata
            .deferred_groups
            .iter()
            .map(|&(_, site)| self.capture_enabled(site))
            .collect();
        let mut pending = self.pending.lock().unwrap();
        self.drain_events(&mut pending)?;
        for (&(group, _), &active) in self.metadata.deferred_groups.iter().zip(&self.comb_before) {
            if active {
                pending.flush(group);
            }
        }
        Ok(())
    }

    /// Mature the slot's deferred assertion reports, the Observed region's
    /// then the Postponed region's, as the host does at the end of a slot
    /// (`Simulator::mature_deferred_assertions`), and ask for the host when
    /// the heap holds a fault or wants a collection, both of which the host
    /// takes between slots.
    fn end_slot(&mut self) -> Result<u64, RuntimeErrorCode> {
        if self.metadata.has_deferred {
            let mut pending = self.pending.lock().unwrap();
            self.drain_events(&mut pending)?;
            let capacity = self.metadata.layout.runtime_event_capacity;
            for region in [
                celox_design::AssertionDeferral::Observed,
                celox_design::AssertionDeferral::Final,
            ] {
                match pending.mature(region, capacity) {
                    None => {}
                    Some(RawRuntimeEvent::Missed { count }) => {
                        return Err(RuntimeErrorCode::Runtime {
                            message: format!(
                                "missed {count} runtime events, which may have held a deferred $fatal"
                            ),
                            signals: Vec::new(),
                        });
                    }
                    // `native_slot_end` admits no fatal deferred action.
                    Some(_) => return Err(Self::fault("a fatal deferred action in a native slot")),
                }
            }
        }
        let heap = self.heap()?;
        Ok(if heap.has_fault() || heap.should_collect() {
            2
        } else {
            0
        })
    }

    fn after_comb(&self) {
        let mut pending = self.pending.lock().unwrap();
        // Do not collect the new records before cancelling the prior activation.
        for (&(group, site), &active) in self.metadata.deferred_groups.iter().zip(&self.comb_before)
        {
            if !active && self.capture_enabled(site) {
                pending.flush(group);
            }
        }
    }

    fn write(
        &mut self,
        process: u64,
        encoded: u64,
        timestamp: u64,
    ) -> Result<(), RuntimeErrorCode> {
        let (kind, index) = HostRequestKind::decode(encoded)
            .ok_or_else(|| Self::fault("invalid native host request"))?;
        if kind != HostRequestKind::FileIo {
            return self.serve_request(process, kind, index, timestamp);
        }
        let listed = if index & celox_design::FUNCTION_SITE_NUMBER != 0 {
            &self.metadata.function_sites
        } else {
            &self.metadata.sites
        };
        let Some(site) = listed
            .get(usize::try_from(process).unwrap_or(usize::MAX))
            .and_then(|sites| sites.get((index & !celox_design::FUNCTION_SITE_NUMBER) as usize))
            .and_then(Option::as_ref)
        else {
            // Another file request than a formatted write.
            return self.serve_request(process, kind, index, timestamp);
        };
        let values = site
            .request
            .args
            .iter()
            .map(|arg| self.value(arg.id))
            .collect::<Result<Vec<_>, _>>()?;
        let Some((descriptor, mask)) = values.first() else {
            return Err(Self::fault("file output has no descriptor"));
        };
        if *mask != BigUint::default() {
            return Err(Self::fault("file I/O descriptor/address contains X or Z"));
        }
        let descriptor = descriptor.to_u32_digits().first().copied().unwrap_or(0);
        let (args, message) = super::file_io::formatted_file_write(
            &site.request,
            &values,
            &site.format,
            timestamp,
            self.heap()?,
        );
        let (stdout, result) = self.files()?.write_with_stdout(descriptor, &message);
        if stdout {
            let mut format = site.format.clone();
            format.kind = if site.request.operation == 3 {
                RuntimeEventKind::Display
            } else {
                RuntimeEventKind::Write
            };
            self.queue_output(format, args)?;
        }
        result.map_err(|error| Self::fault(format!("file output: {error}")))
    }

    /// Serve host request `index` of `kind` of `process` other than a
    /// formatted write, as the reference loop's file I/O and plusargs
    /// services do (`run_file_io_request`, `run_plusargs_request`).
    fn serve_request(
        &mut self,
        process: u64,
        kind: HostRequestKind,
        index: u32,
        timestamp: u64,
    ) -> Result<(), RuntimeErrorCode> {
        let site = self
            .metadata
            .requests
            .get(usize::try_from(process).unwrap_or(usize::MAX))
            .and_then(|requests| celox_design::host_request_site(requests, kind, index))
            .filter(|site| supported(site))
            .cloned()
            .ok_or_else(|| Self::fault("native host request is not registered"))?;
        // The array can be much larger than the range to write. Only the
        // path is a scalar file argument, the dump reader handles the rest.
        let args = if matches!((kind, site.operation), (HostRequestKind::FileIo, 4 | 5)) {
            &site.args[..1]
        } else {
            &site.args
        };
        let values = args
            .iter()
            .map(|arg| self.value(arg.id))
            .collect::<Result<Vec<_>, _>>()?;
        let known = |index: usize, what: &str| -> Result<&BigUint, RuntimeErrorCode> {
            let (value, mask) = &values[index];
            if *mask != BigUint::default() {
                return Err(Self::fault(format!("{what} contains X or Z")));
            }
            Ok(value)
        };
        let number = |index: usize| -> Result<u32, RuntimeErrorCode> {
            Ok(known(index, "file I/O descriptor")?
                .to_u32_digits()
                .first()
                .copied()
                .unwrap_or(0))
        };
        // A string's bytes without the leading zeros of its packed form.
        let bytes = |this: &Self, index: usize, what: &str| -> Result<Vec<u8>, RuntimeErrorCode> {
            let value = known(index, what)?;
            let bytes = if site.args[index].value_kind == celox_design::ValueKind::StrRef {
                let handle = value.to_u64_digits().first().copied().unwrap_or(0);
                this.heap()?.string(handle as celox_heap::Handle).to_vec()
            } else {
                value.to_bytes_be()
            };
            Ok(bytes.into_iter().skip_while(|byte| *byte == 0).collect())
        };
        let text = |this: &Self, index: usize| -> Result<String, RuntimeErrorCode> {
            String::from_utf8(bytes(this, index, "file I/O string")?)
                .map_err(|_| Self::fault("file I/O path or mode is not UTF-8"))
        };
        let zero = BigUint::default();
        match (kind, site.operation) {
            (HostRequestKind::FileIo, 0) => {
                let path = text(self, 0)?;
                let mode = if site.args.len() > 1 {
                    Some(text(self, 1)?)
                } else {
                    None
                };
                let descriptor = self.files()?.open(path, mode.as_deref());
                self.store_value(site.results[0].id, &(BigUint::from(descriptor), zero))
            }
            (HostRequestKind::FileIo, 1) => {
                let descriptor = number(0)?;
                if let Some(warning) = super::file_io::close_selected(self.files()?, descriptor)
                    .map_err(|error| Self::fault(format!("$fclose: {error}")))?
                {
                    self.queue_output(warning, Vec::new())?;
                }
                // What a closed file would still receive is dropped, as in
                // `cancel_file_strobes`.
                let mut pending = self.pending.lock().unwrap();
                pending
                    .strobes
                    .retain_mut(|call| call.cancel_file(descriptor));
                pending
                    .monitors
                    .files
                    .retain_mut(|monitor| monitor.call.cancel_file(descriptor));
                Ok(())
            }
            (HostRequestKind::FileIo, 4 | 5) => {
                let path = text(self, 0)?;
                let dump = super::file_io::MemoryDump::read(
                    &site,
                    self.heap()?,
                    |signal| self.value(signal),
                    |signal| self.packed(signal),
                )?;
                dump.write(self.files()?, path)
            }
            (HostRequestKind::FileIo, 6) => {
                let descriptor = if site.args.is_empty() {
                    None
                } else {
                    Some(number(0)?)
                };
                self.files()?
                    .flush(descriptor)
                    .map_err(|error| Self::fault(format!("$fflush: {error}")))
            }
            (HostRequestKind::FileIo, 13) => {
                let target = site.results[1].id;
                let before = self.value(target)?;
                let four_state = self.metadata.layout.four_state && target.is_4state;
                let (value, read) =
                    super::fread::fread(&site, &values, before, self.files()?, four_state)
                        .map_err(Self::fault)?;
                self.store_value(target, &value)?;
                self.store_value(site.results[0].id, &(BigUint::from(read), zero))
            }
            (HostRequestKind::Plusargs, operation) => {
                let query = bytes(self, 0, "plusargs query")?;
                let plusargs = self.plusargs;
                let matched = if operation == 0 {
                    plusargs.test(&query)
                } else if site.results[1].value_kind == celox_design::ValueKind::StrRef {
                    match plusargs.text(&query).map_err(Self::fault)? {
                        Some(found) => {
                            let found = found.to_vec();
                            let handle = self.heap_mut()?.intern(&found);
                            self.store_value(
                                site.results[1].id,
                                &(BigUint::from(handle), zero.clone()),
                            )?;
                            true
                        }
                        None => false,
                    }
                } else {
                    let target = site.results[1].id;
                    match plusargs
                        .numeric_value(&query, target.width, site.results[1].float_precision)
                        .map_err(Self::fault)?
                    {
                        Some((value, mask)) => {
                            // A two-state run reads the unknown bits as zero,
                            // as the reference loop's `set_wide` does.
                            let value = if self.metadata.layout.four_state && target.is_4state {
                                (value, mask)
                            } else {
                                let width = (BigUint::from(1u8) << target.width) - 1u8;
                                (value & (&width ^ (mask & &width)), zero.clone())
                            };
                            self.store_value(target, &value)?;
                            true
                        }
                        None => false,
                    }
                };
                self.store_value(
                    site.results[0].id,
                    &(BigUint::from(u8::from(matched)), zero),
                )
            }
            (HostRequestKind::Format, _) => {
                let scope = self
                    .metadata
                    .process_scopes
                    .get(usize::try_from(process).unwrap_or(usize::MAX))
                    .cloned()
                    .flatten();
                let message =
                    super::format::format_message(&site, &values, scope, timestamp, self.heap()?);
                let handle = super::format::format_result(
                    self.heap_mut()?,
                    site.results[0].value_kind,
                    &message,
                );
                self.store_value(site.results[0].id, &(BigUint::from(handle), zero))
            }
            _ => Err(Self::fault("native host request is not served")),
        }
    }

    fn queue_output(
        &mut self,
        site: RuntimeEventSite,
        args: Vec<RuntimeEventArgValue>,
    ) -> Result<(), RuntimeErrorCode> {
        let mut pending = self.pending.lock().unwrap();
        self.drain_events(&mut pending)?;
        let layout = &self.metadata.layout;
        pending.push(
            RawRuntimeEvent::Host {
                site: Box::new(site),
                args,
            },
            layout.runtime_event_capacity,
        );
        drop(pending);
        // Host stdout records share the ring's bounded pending queue. Count
        // them in the same batch as RuntimeEvent instructions so the host can
        // honor a paced drain before the next run overflows that queue.
        let events = self.value(self.metadata.events)?.0 + 1u8;
        self.store_value(self.metadata.events, &(events, BigUint::default()))?;
        Ok(())
    }
}

pub(crate) extern "C" fn call(
    context: u64,
    process: u64,
    encoded: u64,
    timestamp: u64,
    detail: u64,
) -> u64 {
    if context == 0 {
        // A kernel run outside a scope has no observer to show its value
        // changes to.
        return u64::from(encoded != VALUE_CHANGE);
    }
    // SAFETY: Scope::run passes its exclusively borrowed scope through the
    // private context slot for this synchronous call and restores the slot
    // before returning or unwinding. No simulation-global state is used.
    let scope = unsafe { &mut *(context as *mut Scope<'_>) };
    scope.calls = scope.calls.saturating_add(1);
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        if encoded == BEFORE_DOMAINS {
            return match scope.observer.as_deref_mut() {
                Some(observer) => {
                    Ok(observer.before_domains(timestamp, scope.metadata, scope.arena))
                }
                None => Ok(0),
            };
        } else if encoded == AFTER_UPDATE {
            return match scope.observer.as_deref_mut() {
                Some(observer) => Ok(observer.after_update(timestamp, scope.metadata, scope.arena)),
                None => Ok(0),
            };
        } else if encoded == VALUE_CHANGE {
            if scope.updates
                && let Some(observer) = scope.observer.as_deref_mut()
            {
                observer.value_change(timestamp);
            }
            return Ok(0);
        } else if matches!(encoded, ARENA_RESERVE_RECORDS | ARENA_RESERVE_IMAGES) {
            scope
                .arena
                .reserve(encoded == ARENA_RESERVE_IMAGES, process)?;
        } else if encoded == ARENA_RESERVE_NBA {
            scope
                .arena
                .nba
                .reserve_class(&mut scope.arena.header.nba, process)?;
        } else if encoded == ARENA_RESERVE_DELAYED_NBA {
            scope
                .arena
                .nba
                .reserve_delayed(&mut scope.arena.header.nba, process)?;
        } else if encoded == NBA_TIME_OVERFLOW {
            return Err(Scope::fault(
                "nonblocking assignment delay overflows simulation time",
            ));
        } else if encoded == ARENA_WAVE_LIMIT {
            return Err(Scope::fault(
                "native ordered domain waves exceeded the round budget",
            ));
        } else if encoded == GUARD_FAULT {
            return Err(match detail {
                SCHEDULER_RUN => scope.scheduler_fault(timestamp, "work-list"),
                SCHEDULER_PASS => scope.scheduler_fault(timestamp, "round"),
                CHECKPOINT => scope.return_fault(process),
                _ => Scope::fault("invalid native budget guard"),
            });
        } else if matches!(encoded, SCHEDULER_RUN | SCHEDULER_PASS) {
            scope.charge_scheduler(process, encoded, timestamp)?;
        } else if encoded == PROCESS_PHASE {
            // One counter spans every activation/pass of process_phase.
            // A new phase after NBA publication starts a fresh counter.
            scope.arena.header.returns = 0;
        } else if encoded == SLOT_END {
            return scope.end_slot();
        } else if encoded == COMB_BEFORE {
            scope.before_comb()?;
        } else if encoded == COMB_AFTER {
            scope.after_comb();
        } else if encoded == NBA_PUBLISH {
            return scope.publish_nba(timestamp);
        } else {
            if encoded != CHECKPOINT {
                if encoded & NBA_REQUEST != 0 {
                    scope.queue_nba(process, encoded & !NBA_REQUEST)?;
                } else {
                    scope.write(process, encoded, timestamp)?;
                }
            }
            scope.charge_return(process, timestamp)?;
        }
        Ok(0)
    }))
    .unwrap_or_else(|_| Err(Scope::fault("native host callback panicked")));
    match result {
        Ok(result) => result,
        Err(error) => {
            scope.error = Some(error);
            1
        }
    }
}

#[cfg(test)]
#[allow(
    clippy::disallowed_types,
    reason = "test-only: the tests build the runtime-event queues the simulator shares with a drain thread"
)]
mod tests {
    use super::*;

    #[test]
    fn native_nba_publication_skips_identical_queue_and_flagged_updates() {
        let simulation = crate::Simulator::builder("module Top (a: input logic<8>) {}", "Top")
            .four_state(true)
            .build_interpreter()
            .unwrap();
        let signal = |offset, width, is_4state| SignalSlot {
            offset,
            width,
            is_4state,
            array_layout: None,
        };
        let target = signal(0, 8, true);
        let staged = [signal(4, 8, true), signal(6, 8, true)];
        let flags = [signal(8, 1, false), signal(9, 1, false)];
        let mut layout = simulation.layout().clone();
        layout.settle = Some(celox_state_layout::SettleLayout::new(
            12,
            1,
            vec![celox_state_layout::SettleObject {
                start: 0,
                end: 2,
                partitions: vec![0],
                read_bits: Vec::new(),
            }],
        ));
        let dirty = signal(12, 8, false);
        let metadata = Metadata {
            layout,
            context: target,
            events: signal(0, 64, false),
            sites: vec![],
            function_sites: vec![],
            requests: vec![],
            process_scopes: vec![],
            runtime_sites: vec![],
            process_names: vec![],
            flagged: vec![(0, 0), (0, 1)],
            deferred_groups: Vec::new(),
            has_deferred: false,
            native_nbas: Vec::new(),
            host_inputs: crate::HashMap::default(),
            nbas: vec![
                staged
                    .iter()
                    .zip(flags)
                    .map(|(&value, pending)| celox_design::NbaSite {
                        delay: 0,
                        delay_slot: None,
                        string_index: None,
                        process: 0,
                        target,
                        lsb: 0,
                        width: 8,
                        value,
                        position: None,
                        pending: Some(pending),
                        unit: false,
                        re_nba: false,
                    })
                    .collect(),
            ],
        };
        let mut state = [0u8; 16];
        let pending = Arc::default();
        let read_seq = AtomicU64::new(0);
        let mut queue = std::collections::VecDeque::new();
        let mut arena = super::super::native_arena::Arena::default();
        let mut scope = Scope {
            arena: &mut arena,
            metadata: &metadata,
            state: state.as_mut_ptr().cast_const(),
            state_size: state.len(),
            pending: &pending,
            read_seq: &read_seq,
            error: None,
            calls: 0,
            return_budget: u64::MAX,
            round_budget: u64::MAX,
            nbas: &mut queue,
            delayed: &mut std::collections::VecDeque::new(),
            pending_scan: 0,
            comb_before: Vec::new(),
            observer: None,
            updates: false,
            plusargs: &celox_runtime::plusargs::Plusargs::default(),
        };
        let value = |bits: u8, mask: u8| (BigUint::from(bits), BigUint::from(mask));
        let update = |target, lsb, width, bits, mask| celox_runtime::NbaUpdate {
            target,
            lsb,
            width,
            value: value(bits, mask),
            string_index: None,
            drive: false,
            at_event: Default::default(),
        };
        scope.store_value(target, &value(0x55, 0)).unwrap();
        scope.store_value(staged[0], &value(0x55, 0)).unwrap();
        scope.store_value(staged[1], &value(0xa5, 0)).unwrap();
        for flag in flags {
            scope.store_value(flag, &value(1, 0)).unwrap();
        }
        scope.store_value(dirty, &value(0, 0)).unwrap();
        scope.nbas.push_back(update(target, 0, 8, 0x55, 0));
        assert_eq!(scope.publish_nba(0).unwrap(), 2);
        assert_eq!(scope.value(target).unwrap(), value(0xa5, 0));
        assert_eq!(scope.value(dirty).unwrap(), value(1, 0));
        for flag in flags {
            assert_eq!(scope.value(flag).unwrap(), value(0, 0));
        }
        assert_eq!(scope.publish_nba(0).unwrap(), 0);
        assert!(scope.nbas.is_empty());

        scope.store_value(target, &value(0x55, 0)).unwrap();
        scope.store_value(dirty, &value(0, 0)).unwrap();
        scope.nbas.extend([
            update(target, 0, 4, 5, 0),
            update(target, 4, 4, 15, 15),
            update(target, 4, 4, 0, 15),
            update(target, 4, 4, 0, 15),
        ]);
        assert_eq!(scope.publish_nba(0).unwrap(), 2);
        assert_eq!(scope.value(target).unwrap(), value(0xf5, 0xf0));
        assert_eq!(scope.value(dirty).unwrap(), value(1, 0));
        scope.store_value(dirty, &value(0, 0)).unwrap();
        assert_eq!(scope.publish_nba(0).unwrap(), 2);
        assert_eq!(scope.value(target).unwrap(), value(5, 0xf0));
        assert_eq!(scope.value(dirty).unwrap(), value(1, 0));
        scope.store_value(dirty, &value(0, 0)).unwrap();
        assert_eq!(scope.publish_nba(0).unwrap(), 0);
        assert!(scope.nbas.is_empty());

        assert_eq!(scope.value(dirty).unwrap(), value(0, 0));

        // A target without a mask plane compares its stored representation.
        let bit_target = signal(10, 8, false);
        scope.nbas.push_back(update(bit_target, 0, 8, 0, 255));
        assert_eq!(scope.publish_nba(0).unwrap(), 0);
    }
}
