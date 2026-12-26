//! Saving and loading layout-independent state files.
//!
//! Unlike a [`super::Checkpoint`], a [`StateFile`] identifies every state
//! object by its path, so it can move between simulators built with different
//! backends, optimization levels or memory layouts. Only objects that hold
//! state across evaluations must match; combinational objects are recomputed
//! after loading.

use std::collections::BTreeMap;
use std::sync::Arc;

use crate::HashMap;

use celox_runtime::scheduler::SimEvent;
use celox_runtime::timing::Baseline;
use celox_runtime::{
    BaselineRecord, NbaRecord, ProcessRecord, ProcessRef, ProcessState, ScheduleParts,
    ScheduleRecord, ScheduledEvent, StateFile, StateObject, StateRole, WaiterRecord,
};
use num_bigint::BigUint;

mod activations;

use super::checkpoint::CheckpointError;
use super::heap::{read_handle, write_handle};
use super::host::Simulator;
use crate::RuntimeErrorCode;
use crate::backend::{EventHandle, SimBackend};
use crate::ir::SignalSlot;

/// Why a state file could not be saved or loaded.
#[derive(Debug, thiserror::Error)]
pub enum StateError {
    #[error(transparent)]
    Checkpoint(#[from] CheckpointError),
    #[error("the state file does not match the design: {0}")]
    Mismatch(StateMismatch),
    #[error("the state file has no simulation schedule; it was saved from a Simulator")]
    MissingSchedule,
    #[error("evaluating combinational logic failed: {0}")]
    Runtime(RuntimeErrorCode),
    /// No longer returned: portable state files include dynamic activations.
    #[error("state files do not record dynamic fork activations; use a checkpoint instead")]
    Processes,
    /// Not returned: state files record strings by their contents. Kept so
    /// that matching code keeps compiling.
    #[error("state files do not support dynamic testbench strings; use a checkpoint instead")]
    TestbenchStrings,
    /// A variable holds a class object, which state files cannot record.
    #[error(
        "state files do not record class objects or dynamic containers; `{0}` holds one, use a checkpoint instead"
    )]
    Objects(String),
    /// The design constructed a covergroup, whose coverage state files do
    /// not record: saving would lose it, and loading would leave the
    /// coverage of the abandoned run beside the loaded state.
    #[error("state files do not record covergroup coverage; use a checkpoint instead")]
    Coverage,
    #[error("state files do not record stochastic queues; use a checkpoint instead")]
    StochasticQueues,
}

/// Differences between a state file and the design it is loaded into.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct StateMismatch {
    /// State objects of the design that the file does not contain.
    pub missing_in_file: Vec<String>,
    /// State objects of the file that the design does not declare.
    pub missing_in_design: Vec<String>,
    /// Objects declared with another width, as (path, file width, design width).
    pub width_mismatches: Vec<(String, usize, usize)>,
    /// Event or signal names of the schedule that the design does not declare.
    pub unknown_names: Vec<String>,
}

impl StateMismatch {
    fn is_empty(&self) -> bool {
        self.missing_in_file.is_empty()
            && self.missing_in_design.is_empty()
            && self.width_mismatches.is_empty()
            && self.unknown_names.is_empty()
    }
}

impl std::fmt::Display for StateMismatch {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        fn list(
            f: &mut std::fmt::Formatter<'_>,
            label: &str,
            items: &[String],
        ) -> std::fmt::Result {
            const SHOWN: usize = 10;
            if items.is_empty() {
                return Ok(());
            }
            write!(
                f,
                "\n  {label}: {}",
                items[..items.len().min(SHOWN)].join(", ")
            )?;
            if items.len() > SHOWN {
                write!(f, " and {} more", items.len() - SHOWN)?;
            }
            Ok(())
        }
        list(f, "missing in file", &self.missing_in_file)?;
        list(f, "missing in design", &self.missing_in_design)?;
        let widths: Vec<_> = self
            .width_mismatches
            .iter()
            .map(|(path, file, design)| format!("{path} (file {file}, design {design})"))
            .collect();
        list(f, "width differs", &widths)?;
        list(f, "unknown in schedule", &self.unknown_names)
    }
}

/// A state object of the design, by the path a state file uses for it.
#[derive(Debug, Clone)]
struct NamedObject {
    path: String,
    signal: SignalSlot,
    role: StateRole,
    /// Whether the elements are string handles, which a file records as
    /// references to its strings section.
    strings: bool,
    /// String fields of a mixed record, in logical bit order.
    embedded_strings: Vec<usize>,
    /// Whether the elements are object handles, which a file cannot record.
    objects: bool,
}

impl NamedObject {
    /// The rest of a mixed record, including its four-state mask, is
    /// ordinary data. Replace just the handle bits when crossing heaps.
    fn string_slots(&self) -> impl Iterator<Item = usize> + '_ {
        let end = if self.strings { self.signal.width } else { 0 };
        (0..end)
            .step_by(celox_design::HANDLE_WIDTH)
            .chain(self.embedded_strings.iter().copied())
    }

    /// Return offsets within the signal. A scheduled update may cover any
    /// number of neighboring fields, but never part of a string handle.
    fn embedded_range(&self, start: usize, width: usize) -> Option<&[usize]> {
        let end = start.checked_add(width)?;
        if end > self.signal.width {
            return None;
        }
        let bits = &self.embedded_strings;
        let first = bits.partition_point(|&bit| bit + celox_design::HANDLE_WIDTH <= start);
        let last = bits.partition_point(|&bit| bit < end);
        let fields = bits.get(first..last)?;
        if fields.first().is_some_and(|&bit| bit < start)
            || fields
                .last()
                .is_some_and(|&bit| bit + celox_design::HANDLE_WIDTH > end)
        {
            return None;
        }
        Some(fields)
    }

    fn has_strings(&self) -> bool {
        self.strings || !self.embedded_strings.is_empty()
    }
}

/// The state objects of a built design, with the paths and roles that state
/// files use for them.
///
/// [`Simulator::save_state`] and [`Simulator::load_state`] use it internally.
/// Hosts that keep only the backend of a simulator take its schema with
/// [`Simulator::state_schema`] first.
#[derive(Debug, Clone)]
pub struct StateSchema {
    four_state: bool,
    objects: Vec<NamedObject>,
}

impl StateSchema {
    pub(crate) fn from_design<'a, B: SimBackend>(
        backend: &B,
        design: &crate::ir::RuntimeDesign,
        is_comb: impl Fn(&crate::AbsoluteAddr) -> bool,
        time_slots: impl Iterator<Item = &'a crate::AbsoluteAddr>,
    ) -> Self {
        let time_slots: crate::HashSet<_> = time_slots.collect();
        // Build-specific partitioned-settle flags are recomputed on load.
        let settle_flags = backend
            .layout()
            .settle
            .as_ref()
            .map(|settle| settle.flags_offset);
        let mut objects: Vec<_> = backend
            .layout()
            .offsets
            .keys()
            .filter(|address| !time_slots.contains(address))
            .filter(|address| !design.events.sensed_signals.contains_key(address))
            .filter(|address| Some(backend.layout().offsets[*address]) != settle_flags)
            .map(|&address| (design.get_path(&address), address))
            .collect();
        objects.sort_unstable();
        let mut named = Vec::with_capacity(objects.len());
        let mut index = 0;
        while index < objects.len() {
            let path = &objects[index].0;
            let end = objects[index..]
                .iter()
                .position(|(other, _)| other != path)
                .map_or(objects.len(), |offset| index + offset);
            for (ordinal, (path, address)) in objects[index..end].iter().enumerate() {
                named.push(NamedObject {
                    path: if end - index == 1 {
                        path.clone()
                    } else {
                        format!("{path}#{ordinal}")
                    },
                    signal: backend.resolve_signal(address),
                    role: if is_comb(address) {
                        StateRole::Comb
                    } else {
                        StateRole::State
                    },
                    embedded_strings: design
                        .embedded_strings
                        .get(address)
                        .cloned()
                        .unwrap_or_default(),
                    strings: design.state_objects.get(address).is_some_and(|metadata| {
                        metadata.value_kind == celox_design::ValueKind::StrRef
                    }),
                    objects: design.state_objects.get(address).is_some_and(|metadata| {
                        metadata.value_kind == celox_design::ValueKind::ObjRef
                    }),
                });
            }
            index = end;
        }
        StateSchema {
            four_state: backend.layout().four_state,
            objects: named,
        }
    }

    /// Save the value of every state object of `backend` as last evaluated.
    ///
    /// Fails if a variable holds a class object.
    pub fn capture<B: SimBackend>(&self, backend: &B) -> Result<StateFile, StateError> {
        let heap = backend.heap();
        let mut strings = Vec::new();
        let mut file_ids: HashMap<celox_heap::Handle, u32> = HashMap::default();
        let mut objects: Vec<StateObject> = self
            .objects
            .iter()
            .map(|object| {
                let width = object.signal.width;
                let size = width.div_ceil(8);
                let bytes = |value: BigUint| {
                    let mut bytes = value.to_bytes_le();
                    bytes.resize(size, 0);
                    bytes
                };
                let (value, mask) = if self.four_state && object.signal.is_4state {
                    let (value, mask) = backend.get_four_state(object.signal);
                    (bytes(value), Some(bytes(mask)))
                } else {
                    (bytes(backend.get(object.signal)), None)
                };
                StateObject {
                    path: object.path.clone(),
                    width,
                    role: object.role,
                    is_4state: object.signal.is_4state,
                    value,
                    mask,
                }
            })
            .collect();
        // Number strings by first use in path order, so equal states save
        // equal files.
        for (object, named) in objects.iter_mut().zip(&self.objects) {
            if named.objects && object.value.iter().any(|&byte| byte != 0) {
                return Err(StateError::Objects(named.path.clone()));
            }
            for bit in named.string_slots() {
                let handle = read_handle(&object.value, bit);
                let contents = heap.string(handle);
                let id = if contents.is_empty() {
                    0
                } else {
                    // Interning gives each contents one handle.
                    *file_ids.entry(handle).or_insert_with(|| {
                        strings.push(contents.to_vec());
                        strings.len() as u32
                    })
                };
                write_handle(&mut object.value, bit, id);
            }
        }
        Ok(StateFile {
            four_state: self.four_state,
            objects,
            schedule: None,
            strings,
            next_object: heap.event_watermark().map(u64::from),
        })
    }

    /// Write the state saved in `file` into `backend`, matching objects by
    /// path. Every object that holds state in this design must be present
    /// with the same width; otherwise nothing is written and the differences
    /// are returned. Saved combinational values are written too, as starting
    /// points for combinational loops. The caller must re-evaluate
    /// combinational logic.
    pub fn load<B: SimBackend>(
        &self,
        backend: &mut B,
        file: &StateFile,
    ) -> Result<(), StateMismatch> {
        let saved: BTreeMap<&str, &StateObject> = file
            .objects
            .iter()
            .map(|object| (object.path.as_str(), object))
            .collect();
        let mut mismatch = StateMismatch::default();
        // Combinational values are recomputed, but a combinational loop (a
        // latch made of gates) settles from its current value, so it starts
        // from the saved one. They are written before the state, which wins
        // where a combinational alias shares a register's storage.
        let mut seeds = Vec::new();
        let mut writes = Vec::new();
        for object in &self.objects {
            if object.role == StateRole::Comb {
                if let Some(saved) = saved.get(object.path.as_str())
                    && saved.width == object.signal.width
                {
                    seeds.push((object, *saved));
                }
                continue;
            }
            match saved.get(object.path.as_str()) {
                None => mismatch.missing_in_file.push(object.path.clone()),
                Some(saved) if saved.width != object.signal.width => {
                    mismatch.width_mismatches.push((
                        object.path.clone(),
                        saved.width,
                        object.signal.width,
                    ));
                }
                Some(saved) => writes.push((object, *saved)),
            }
        }
        let declared: std::collections::BTreeSet<&str> = self
            .objects
            .iter()
            .map(|object| object.path.as_str())
            .collect();
        for object in &file.objects {
            if object.role == StateRole::State && !declared.contains(object.path.as_str()) {
                mismatch.missing_in_design.push(object.path.clone());
            }
        }
        for (object, saved) in seeds.iter().chain(&writes) {
            if object.has_strings()
                && (saved.value.len() != object.signal.width.div_ceil(8)
                    || object
                        .string_slots()
                        .any(|bit| read_handle(&saved.value, bit) as usize > file.strings.len()))
            {
                mismatch
                    .unknown_names
                    .push(format!("invalid string reference in {}", object.path));
            }
        }
        if !mismatch.is_empty() {
            return Err(mismatch);
        }
        // Later named events must not get the handles of loaded ones.
        if let Some(next) = file.next_object {
            backend.heap_mut().reserve_objects(
                celox_heap::Handle::try_from(next).unwrap_or(celox_heap::Handle::MAX),
            );
        }
        for (named, object) in seeds.into_iter().chain(writes) {
            let signal = named.signal;
            let value = if named.has_strings() {
                let mut value = object.value.clone();
                for bit in named.string_slots() {
                    let id = read_handle(&value, bit) as usize;
                    let contents = id
                        .checked_sub(1)
                        .and_then(|index| file.strings.get(index))
                        .map_or(&[][..], Vec::as_slice);
                    write_handle(&mut value, bit, backend.heap_mut().intern(contents));
                }
                BigUint::from_bytes_le(&value)
            } else {
                BigUint::from_bytes_le(&object.value)
            };
            let mask = object
                .mask
                .as_deref()
                .map(BigUint::from_bytes_le)
                .unwrap_or_default();
            if self.four_state && signal.is_4state {
                backend.set_four_state(signal, value, mask);
            } else {
                // A two-state simulation reads unknown bits as zero.
                let unknown = &value & &mask;
                backend.set_wide(signal, value - unknown);
            }
        }
        Ok(())
    }
}

impl<B: SimBackend> Simulator<B> {
    /// The state objects of this design as state files name them.
    pub fn state_schema(&self) -> Arc<StateSchema> {
        self.state_schema
            .clone()
            .unwrap_or_else(|| Arc::new(Self::build_state_schema(&self.backend, &self.program)))
    }

    /// Build the state tables that saving and loading state read several
    /// times, once: the schema and the fingerprint (see
    /// [`Self::state_schema`], [`Self::state_fingerprint`]).
    pub(crate) fn prepare_state_tables(&mut self) {
        if self.state_schema.is_none() {
            self.state_schema = Some(self.state_schema());
        }
        self.prepare_fingerprint();
    }

    /// Save the value of every state object, by path.
    ///
    /// Combinational values are settled first, so the file shows the values
    /// a read would return. Unlike [`Self::checkpoint`], this portable format
    /// does not include a host filesystem snapshot. File/VCD designs can be
    /// saved for inspection, but loading them is rejected.
    pub fn save_state(&mut self) -> Result<StateFile, StateError> {
        self.prepare_state_tables();
        self.prepare_save_state()?;
        self.state_schema().capture(&self.backend)
    }

    /// Validate support and settle before a timed owner synchronizes termination.
    /// Capture must follow that synchronization, since final procedures can write state.
    pub(crate) fn prepare_save_state(&mut self) -> Result<(), StateError> {
        self.check_dpi_stack()?;
        if !self.components.is_empty() {
            return Err(CheckpointError::ExternalComponents.into());
        }
        // The coverage of a covergroup is cumulative (IEEE 1800-2023
        // 19.11): a state without it would report other numbers.
        if self.backend.heap().has_coverage() {
            return Err(StateError::Coverage);
        }
        if !self.stochastic_queues.is_empty() {
            return Err(StateError::StochasticQueues);
        }
        if self.dirty {
            self.eval_comb_checked().map_err(StateError::Runtime)?;
            self.dirty = false;
        }
        Ok(())
    }

    /// Load the state saved in `file`, matching objects by path.
    ///
    /// Every object that holds state in this design must be present with the
    /// same width; otherwise nothing is changed and the differences are
    /// returned. If evaluating the loaded state fails, the previous state is
    /// put back and the error returned. Combinational objects are recomputed. Runtime events do not
    /// fire for the jump to the loaded state. A schedule in the file is
    /// ignored. An attached VCD writer records the loaded values as changes
    /// at the next dump.
    ///
    /// Fails with [`StateError::Coverage`] once a covergroup was
    /// constructed: the file has no coverage to put in its place.
    pub fn load_state(&mut self, file: &StateFile) -> Result<(), StateError> {
        self.load_state_at_time(file, 0)
    }

    /// Publish time after validating the objects and before settling them.
    /// The checkpoint also rolls this publication back if evaluation fails.
    pub(crate) fn load_state_at_time(
        &mut self,
        file: &StateFile,
        time: u64,
    ) -> Result<(), StateError> {
        self.prepare_state_tables();
        if !self.components.is_empty() {
            return Err(CheckpointError::ExternalComponents.into());
        }
        // The file was saved without coverage (`Self::prepare_save_state`),
        // and the instances and samples of this run would stay beside its
        // state.
        if self.backend.heap().has_coverage() {
            return Err(StateError::Coverage);
        }
        if !self.stochastic_queues.is_empty() {
            return Err(StateError::StochasticQueues);
        }
        self.check_host_restore_support()?;
        // Evaluating the loaded state can still fail (an oscillating
        // combinational loop), so keep the current state to return to.
        let previous = self.checkpoint()?;
        let previous_deferred_owners = self.deferred_owner_context();
        self.stash_runtime_events();
        self.state_schema()
            .load(&mut self.backend, file)
            .map_err(StateError::Mismatch)?;
        for init in self.program.design.initial_state() {
            if let celox_design::InitialStateData::String(bytes) = &init.data {
                let signal = self.backend.resolve_signal(&init.address);
                let handle = self.backend.heap_mut().intern(bytes);
                self.backend.set(signal, u64::from(handle));
            }
        }
        self.replace_deferred_execution();
        for address in &self.program.runtime_schema.time_slots {
            self.backend.set(
                SignalSlot {
                    offset: self.backend.layout().offsets[address],
                    width: celox_design::TIME_SLOT_WIDTH,
                    is_4state: false,
                    array_layout: None,
                },
                time,
            );
        }
        if let Err(error) = self.settle_imported_state() {
            let restored = self.restore(&previous);
            self.restore_deferred_owner_context(previous_deferred_owners);
            restored?;
            return Err(StateError::Runtime(error));
        }
        if let Some(writer) = &mut self.vcd_writer {
            writer.rescan();
        }
        Ok(())
    }

    /// Name the state objects: the hierarchical path, followed by `#n` when
    /// several objects share it.
    pub(super) fn build_state_schema(
        backend: &B,
        program: &crate::ir::RuntimeProgram,
    ) -> StateSchema {
        let schema = &program.runtime_schema;
        StateSchema::from_design(
            backend,
            &program.design,
            |address| schema.comb_writes.contains(address),
            schema
                .time_slots
                .iter()
                .chain(schema.scheduler.iter().flat_map(|s| s.slots.iter()))
                .chain(program.design.initial_state().iter().filter_map(|init| {
                    matches!(init.data, celox_design::InitialStateData::String(_))
                        .then_some(&init.address)
                })),
        )
    }

    /// Express a schedule by event and signal names.
    pub(crate) fn name_schedule(
        &self,
        parts: ScheduleParts<B>,
        strings: &mut Vec<Vec<u8>>,
    ) -> Result<ScheduleRecord, StateError> {
        let schema = self.state_schema();
        let signal_objects: HashMap<_, _> = schema
            .objects
            .iter()
            .rev()
            .map(|object| (object.signal.offset, object))
            .collect();
        let event_path = |event: B::Event| self.program.get_path(&event.addr());
        // An event normally drives its own signal. Name that signal by the
        // event's path: other objects may share its storage under paths that
        // another build keeps separate.
        let signal_path = |event: &SimEvent<B>| {
            let own = self.backend.resolve_signal(&event.event_ref.addr());
            if own.offset == event.signal.offset {
                event_path(event.event_ref)
            } else {
                signal_objects
                    .get(&event.signal.offset)
                    .map(|o| o.path.clone())
                    .unwrap_or_default()
            }
        };
        let named = |event: &SimEvent<B>| ScheduledEvent {
            time: event.time,
            event: event_path(event.event_ref),
            signal: signal_path(event),
            value: event.next_val,
        };
        let processes = self.name_processes(&parts, &signal_objects, strings)?;
        Ok(ScheduleRecord {
            time: parts.time,
            clocks: parts
                .clocks
                .into_iter()
                .map(|(event, period)| (event_path(event), period))
                .collect(),
            events: parts.events.iter().map(named).collect(),
            periodic: parts
                .periodic
                .iter()
                .map(|(event, count)| (named(event), *count))
                .collect(),
            high_events: parts.high_events.into_iter().map(event_path).collect(),
            unknown_events: parts.unknown_events.into_iter().map(event_path).collect(),
            processes,
        })
    }

    /// The status slot of each process, by which a state file names it.
    fn process_statuses(&self) -> Vec<SignalSlot> {
        self.program
            .runtime_schema
            .processes
            .iter()
            .map(|slots| self.backend.resolve_signal(&slots.status))
            .collect()
    }

    /// The signal of each counted signal, in counter order.
    fn counted_signals(&self) -> Vec<SignalSlot> {
        self.program
            .runtime_schema
            .watches
            .iter()
            .map(|watch| self.backend.resolve_signal(&watch.signal))
            .collect()
    }

    fn name_processes(
        &self,
        parts: &ScheduleParts<B>,
        objects: &HashMap<usize, &NamedObject>,
        strings: &mut Vec<Vec<u8>>,
    ) -> Result<ProcessRecord, StateError> {
        let path = |signal: SignalSlot| {
            objects
                .get(&signal.offset)
                .map(|o| o.path.clone())
                .unwrap_or_default()
        };
        let statuses = self.process_statuses();
        let state = &parts.process_state;
        // Named events stay out of state files: refuse a save that a load
        // could not resume, with a process waiting for an event, a pending
        // `->>`, or a trigger that `triggered` still sees.
        if !state.nba_events.is_empty()
            || !state.delayed_events.is_empty()
            || !state.armed_triggers.is_empty()
            || state
                .events
                .values()
                .any(|event| event.triggered == Some(parts.time))
            || state.activations.iter().any(|activation| {
                let control = &activation.control;
                activation.live
                    && (control.ordered_result.is_some()
                        || !control.events.is_empty()
                        || (control.level_wait && !control.observed_events.is_empty()))
            })
        {
            return Err(StateError::Objects("named events".into()));
        }
        let process = |index: usize| {
            if state.activations.is_empty() {
                ProcessRef::Kernel(path(statuses[index]))
            } else {
                ProcessRef::Activation(index as u64)
            }
        };
        let kernel = |index: usize| state.activations.get(index).map_or(index, |a| a.kernel);
        let mut name_nba = |update: &celox_runtime::NbaUpdate| -> Result<NbaRecord, StateError> {
            let target = path(update.target);
            let object = objects.get(&update.target.offset);
            let embedded = if let Some(object) = object.filter(|o| !o.embedded_strings.is_empty()) {
                object
                    .embedded_range(update.lsb, update.width)
                    .ok_or_else(|| {
                        activations::mismatch(format!("partial string update to {target}"))
                    })?
            } else {
                &[]
            };
            let string_ids = update.string_index.is_none()
                && (object.is_some_and(|o| o.strings) || !embedded.is_empty());
            let mut value = update.value.0.to_bytes_le();
            if string_ids && !embedded.is_empty() {
                value.resize(update.width.div_ceil(8), 0);
                for &bit in embedded {
                    self.capture_string_at(&mut value, bit - update.lsb, strings)?;
                }
            } else if string_ids {
                if !update.lsb.is_multiple_of(celox_design::HANDLE_WIDTH)
                    || !update.width.is_multiple_of(celox_design::HANDLE_WIDTH)
                    || value.len() > update.width / 8
                    || update.value.1 != BigUint::default()
                {
                    return Err(activations::mismatch(format!(
                        "invalid queued string assignment to {target}"
                    )));
                }
                value.resize(update.width / 8, 0);
                for element in value.as_chunks_mut::<{ celox_heap::HANDLE_BYTES }>().0 {
                    self.capture_string(element, strings)?;
                }
            }
            Ok(NbaRecord {
                target,
                string_ids,
                lsb: update.lsb as u64,
                width: update.width as u64,
                value,
                mask: update.value.1.to_bytes_le(),
                string_index: update.string_index,
                drive: update.drive,
            })
        };
        let mut delayed_nba = Vec::new();
        for (&time, updates) in &state.delayed_nba {
            for (program, update) in updates {
                delayed_nba.push((time, *program, name_nba(update)?));
            }
        }
        let mut record = ProcessRecord {
            wakeups: parts
                .process_wakeups
                .iter()
                .map(|&(index, time)| (process(index), time))
                .collect(),
            waiters: state
                .waiters
                .iter()
                .map(|(index, waiter)| {
                    // The widths of the site's term signals split a plane
                    // image into its value and mask.
                    let widths: Vec<usize> = self
                        .program
                        .runtime_schema
                        .wait_sites
                        .iter()
                        .filter(|site| site.process == kernel(index))
                        .nth(waiter.site)
                        .map(|site| {
                            site.terms
                                .iter()
                                .map(|(signal, _)| self.backend.resolve_signal(signal).width)
                                .collect()
                        })
                        .unwrap_or_default();
                    let split = |term: usize, image: &[u8]| {
                        let bytes = widths
                            .get(term)
                            .map_or(image.len(), |width| width.div_ceil(8).max(1))
                            .min(image.len());
                        (image[..bytes].to_vec(), image[bytes..].to_vec())
                    };
                    WaiterRecord {
                        process: process(index),
                        site: waiter.site as u64,
                        baselines: waiter
                            .baselines
                            .iter()
                            .enumerate()
                            .map(|(term, baseline)| match baseline {
                                Baseline::Counter {
                                    seen,
                                    value: (value, mask),
                                } => BaselineRecord::Counter {
                                    seen: *seen,
                                    value: value.to_bytes_le(),
                                    mask: mask.to_bytes_le(),
                                },
                                Baseline::Value((value, mask)) => BaselineRecord::Value {
                                    value: value.to_bytes_le(),
                                    mask: mask.to_bytes_le(),
                                },
                                Baseline::Raw(image) => {
                                    let (value, mask) = split(term, image);
                                    BaselineRecord::Value { value, mask }
                                }
                                Baseline::Gated { gated, all, raw } => {
                                    let (value, mask) = split(term, raw);
                                    BaselineRecord::Gated {
                                        gated: *gated,
                                        all: *all,
                                        value,
                                        mask,
                                    }
                                }
                                Baseline::RawCounter { seen, raw } => {
                                    // The bytes a `Counter` baseline's value saves as.
                                    let (value, mask) = split(term, raw);
                                    let number =
                                        |bytes: &[u8]| BigUint::from_bytes_le(bytes).to_bytes_le();
                                    BaselineRecord::Counter {
                                        seen: *seen,
                                        value: number(&value),
                                        mask: number(&mask),
                                    }
                                }
                            })
                            .collect(),
                    }
                })
                .collect(),
            ready: state.ready.iter().map(|&index| process(index)).collect(),
            nba_observers: state.nba_observers.iter().map(|&id| process(id)).collect(),
            deferred_ready: state
                .deferred_ready
                .iter()
                .map(|&index| process(index))
                .collect(),
            inactive: state.inactive.iter().map(|&index| process(index)).collect(),
            delayed_nba,
            nba_queue: state
                .nba_queue
                .iter()
                .map(&mut name_nba)
                .collect::<Result<_, _>>()?,
            domain_counters: self
                .counted_signals()
                .into_iter()
                .zip(&state.domain_counters)
                .map(|(signal, counters)| (path(signal), *counters))
                .collect(),
            host_writes: Vec::new(),
            host_pending: parts.host_pending,
            finished: parts.finished,
            reactive: state.reactive.iter().map(|&index| process(index)).collect(),
            observed: state.observed.iter().map(|&index| process(index)).collect(),
            re_inactive: state
                .re_inactive
                .iter()
                .map(|&index| process(index))
                .collect(),
            re_nba_queue: state
                .re_nba_queue
                .iter()
                .map(name_nba)
                .collect::<Result<_, _>>()?,
            ..ProcessRecord::default()
        };
        self.capture_activation_values(state, &mut record, strings)?;
        let mut boxes = Vec::new();
        record.call_stacks = self.capture_call_stacks(state, process, strings, &mut boxes)?;
        record.boxes = boxes;
        Ok(record)
    }

    /// The host writes a timed simulation has yet to show its waits, by
    /// signal path.
    pub(crate) fn name_host_writes(&self) -> Vec<(String, Vec<u8>, Vec<u8>)> {
        let schema = self.state_schema();
        self.host_watch
            .log()
            .iter()
            .filter_map(|(signal, (value, mask))| {
                let object = schema
                    .objects
                    .iter()
                    .find(|object| object.signal.offset == signal.offset)?;
                Some((object.path.clone(), value.to_bytes_le(), mask.to_bytes_le()))
            })
            .collect()
    }

    /// Resolve logged host writes, or the signal names this design does not
    /// declare.
    pub(crate) fn resolve_host_writes(
        &self,
        writes: &[(String, Vec<u8>, Vec<u8>)],
    ) -> Result<Vec<(SignalSlot, celox_runtime::timing::Value)>, StateError> {
        let schema = self.state_schema();
        let mut unknown = Vec::new();
        let resolved = writes
            .iter()
            .filter_map(|(path, value, mask)| {
                let object = schema.objects.iter().find(|object| &object.path == path);
                if object.is_none() {
                    unknown.push(path.clone());
                }
                Some((
                    object?.signal,
                    (BigUint::from_bytes_le(value), BigUint::from_bytes_le(mask)),
                ))
            })
            .collect();
        if unknown.is_empty() {
            Ok(resolved)
        } else {
            Err(StateError::Mismatch(StateMismatch {
                unknown_names: unknown,
                ..Default::default()
            }))
        }
    }

    /// Resolve the process section of a schedule, or the names and sites
    /// this design does not declare.
    fn resolve_processes(
        &self,
        record: &ProcessRecord,
        signals: &HashMap<String, SignalSlot>,
        file: &celox_runtime::StateFile,
    ) -> Result<(Vec<(usize, u64)>, ProcessState), Vec<String>> {
        let statuses = self.process_statuses();
        let mut processes: HashMap<ProcessRef, usize> = statuses
            .iter()
            .enumerate()
            .filter_map(|(index, status)| {
                let path = signals
                    .iter()
                    .find(|(_, signal)| signal.offset == status.offset)?
                    .0;
                Some((ProcessRef::Kernel(path.clone()), index))
            })
            .collect();
        let (activations, cells) =
            self.resolve_activation_values(record, &file.strings, &mut processes)?;
        let kernel = |index: usize| activations.get(index).map_or(index, |a| a.kernel);
        let mut unknown: Vec<String> = record
            .wakeups
            .iter()
            .map(|(name, _)| name)
            .chain(&record.ready)
            .chain(&record.nba_observers)
            .chain(&record.inactive)
            .chain(&record.reactive)
            .chain(&record.observed)
            .chain(&record.re_inactive)
            .chain(record.waiters.iter().map(|waiter| &waiter.process))
            .filter(|name| !processes.contains_key(*name))
            .map(ToString::to_string)
            .collect();
        let process = |name: &ProcessRef| processes.get(name).copied();
        let mut nba_observers = Vec::with_capacity(record.nba_observers.len());
        let mut seen_observers = crate::HashSet::default();
        for name in &record.nba_observers {
            if let Some(id) = process(name) {
                if seen_observers.insert(id)
                    && activations.get(id).is_some_and(|activation| {
                        id >= self.program.runtime_schema.processes.len()
                            && activation.live
                            && activation.parent.is_none()
                    })
                {
                    nba_observers.push(id);
                } else {
                    unknown.push(format!("{name} invalid event-controlled update"));
                }
            }
        }
        let wakeups: Vec<_> = record
            .wakeups
            .iter()
            .filter_map(|(name, time)| Some((process(name)?, *time)))
            .collect();
        let ready = record.ready.iter().filter_map(process).collect();
        let deferred_ready = record.deferred_ready.iter().filter_map(process).collect();
        let inactive = record.inactive.iter().filter_map(process).collect();
        let reactive = record.reactive.iter().filter_map(process).collect();
        let observed = record.observed.iter().filter_map(process).collect();
        let re_inactive = record.re_inactive.iter().filter_map(process).collect();
        let mut waiters = celox_runtime::timing::Waiters::default();
        for waiter in &record.waiters {
            let Some(index) = process(&waiter.process) else {
                continue;
            };
            let sites = self
                .program
                .runtime_schema
                .wait_sites
                .iter()
                .filter(|site| site.process == kernel(index))
                .collect::<Vec<_>>();
            let site = usize::try_from(waiter.site).ok();
            // Each baseline has the kind of its term: a counter for a
            // counted signal or a gate with counters, a value otherwise.
            let counted = |signal: &crate::AbsoluteAddr| {
                if self
                    .program
                    .runtime_schema
                    .process_frames
                    .get(kernel(index))
                    .and_then(Option::as_ref)
                    .is_some_and(|frame| {
                        frame.locals.contains(signal) || frame.private.contains(signal)
                    })
                {
                    return false;
                }
                self.program
                    .runtime_schema
                    .watches
                    .iter()
                    .any(|watch| watch.signal == *signal)
            };
            if !site.and_then(|site| sites.get(site)).is_some_and(|site| {
                site.terms.len() == waiter.baselines.len()
                    && site.terms.iter().zip(&waiter.baselines).enumerate().all(
                        |(index, ((signal, _), baseline))| {
                            if site.named.contains(&index) {
                                return matches!(baseline, BaselineRecord::Value { .. });
                            }
                            let gated =
                                site.gate(index).is_some_and(|gate| gate.counters.is_some());
                            match baseline {
                                BaselineRecord::Gated { .. } => gated,
                                BaselineRecord::Counter { .. } => counted(signal) || gated,
                                BaselineRecord::Value { .. } => !counted(signal) && !gated,
                            }
                        },
                    )
            }) {
                unknown.push(format!("{} wait site {}", waiter.process, waiter.site));
                continue;
            }
            let driven = self
                .program
                .runtime_schema
                .wait_sites
                .iter()
                .filter(|site| site.process == kernel(index))
                .nth(site.unwrap_or_default())
                .is_some_and(|site| {
                    // A gate without counters counts as driven
                    // (`TermModel::driven`).
                    site.gates
                        .iter()
                        .flatten()
                        .any(|gate| gate.counters.is_none())
                        || site.terms.iter().any(|(signal, _)| {
                            self.program
                                .runtime_schema
                                .rtl_writes
                                .iter()
                                .any(|atom| atom.id == *signal)
                        })
                });
            waiters.insert(
                index,
                driven,
                celox_runtime::timing::Waiter {
                    site: site.unwrap_or_default(),
                    baselines: waiter
                        .baselines
                        .iter()
                        .enumerate()
                        .map(|(term, baseline)| match baseline {
                            BaselineRecord::Gated {
                                gated,
                                all,
                                value,
                                mask,
                            } => {
                                let signal = sites[site.unwrap_or_default()].terms[term].0;
                                let signal = self.backend.resolve_signal(&signal);
                                let len = celox_runtime::timing::planes(&self.backend, signal)
                                    .map_or(0, <[u8]>::len);
                                Baseline::Gated {
                                    gated: *gated,
                                    all: *all,
                                    raw: celox_runtime::timing::encode_planes(
                                        &(
                                            BigUint::from_bytes_le(value),
                                            BigUint::from_bytes_le(mask),
                                        ),
                                        signal.width,
                                        len,
                                    ),
                                }
                            }
                            BaselineRecord::Counter { seen, value, mask } => Baseline::Counter {
                                seen: *seen,
                                value: (
                                    BigUint::from_bytes_le(value),
                                    BigUint::from_bytes_le(mask),
                                ),
                            },
                            BaselineRecord::Value { value, mask } => Baseline::Value((
                                BigUint::from_bytes_le(value),
                                BigUint::from_bytes_le(mask),
                            )),
                        })
                        .collect(),
                },
            );
        }
        let mut nba_queue = Vec::new();
        for update in record.queued_nbas() {
            match signals.get(&update.target) {
                // A queued assignment covers a nonempty range of its target.
                Some(&target)
                    if update.width == 0
                        || update
                            .lsb
                            .checked_add(update.width)
                            .is_none_or(|end| end > target.width as u64) =>
                {
                    unknown.push(format!(
                        "{} [{} +: {}]",
                        update.target, update.lsb, update.width
                    ));
                }
                Some(&target) => nba_queue.push(celox_runtime::NbaUpdate {
                    target,
                    lsb: update.lsb as usize,
                    width: update.width as usize,
                    value: (
                        BigUint::from_bytes_le(&update.value),
                        BigUint::from_bytes_le(&update.mask),
                    ),
                    string_index: update.string_index,
                    drive: update.drive,
                    at_event: Default::default(),
                }),
                None => unknown.push(update.target.clone()),
            }
        }
        let mut re_nba_queue = nba_queue.split_off(record.nba_queue.len().min(nba_queue.len()));
        let delayed = re_nba_queue.split_off(record.re_nba_queue.len().min(re_nba_queue.len()));
        let mut delayed_nba = BTreeMap::<_, Vec<_>>::new();
        for ((time, program, _), update) in record.delayed_nba.iter().zip(delayed) {
            if *time <= file.schedule.as_ref().map_or(0, |schedule| schedule.time) {
                unknown.push("nonblocking assignment is not in the future".into());
            }
            delayed_nba
                .entry(*time)
                .or_default()
                .push((*program, update));
        }
        let counted = self.counted_signals();
        let mut domain_counters = vec![[0; 3]; counted.len()];
        for (name, counters) in &record.domain_counters {
            let index = signals
                .get(name)
                .and_then(|signal| counted.iter().position(|counted| counted == signal));
            match index {
                Some(index) => domain_counters[index] = *counters,
                None => unknown.push(name.clone()),
            }
        }
        // Static assertion kernels have no activation frame: validate their
        // queued region against the file's global status, not the live backend.
        let schema = self.state_schema();
        for (ids, observed) in [(&record.observed, true), (&record.reactive, false)] {
            for id in ids {
                let Some(&index) = processes.get(id) else {
                    continue;
                };
                let slots = &self.program.runtime_schema.processes[kernel(index)];
                if !observed && slots.program.is_some() {
                    continue;
                }
                let expected = if observed {
                    celox_design::ProcessStatus::AssertionObserved
                } else {
                    celox_design::ProcessStatus::AssertionReactive
                }
                .code();
                let status = if let Some(frame) =
                    &self.program.runtime_schema.process_frames[kernel(index)]
                {
                    frame
                        .private
                        .iter()
                        .position(|slot| slot == &slots.status)
                        .and_then(|slot| activations.get(index)?.private.get(slot))
                        .map(|value| {
                            value.1 == BigUint::default() && value.0 == BigUint::from(expected)
                        })
                } else {
                    let signal = self.backend.resolve_signal(&slots.status);
                    schema
                        .objects
                        .iter()
                        .find(|object| object.signal == signal)
                        .and_then(|object| {
                            file.objects.iter().find(|saved| saved.path == object.path)
                        })
                        .map(|saved| {
                            saved.mask.iter().flatten().all(|&byte| byte == 0)
                                && BigUint::from_bytes_le(&saved.value) == BigUint::from(expected)
                        })
                };
                if status != Some(true) {
                    unknown.push(format!("wrong assertion region for {id}"));
                }
            }
        }
        self.validate_activation_schedule(record, &processes, &activations, &mut unknown);
        // The string IDs of the frames stay until the load binds them.
        let mut call_stacks = std::collections::BTreeMap::new();
        let schema = self.state_schema();
        // The resume point the process continues at, as the file restores
        // it: in its activation's frame or in its kernel's slot.
        let resume_point = |index: usize| -> Option<u64> {
            let slot = &self.program.runtime_schema.processes[kernel(index)].resume;
            let (value, mask) = match &self.program.runtime_schema.process_frames[kernel(index)] {
                Some(frame) => {
                    let position = frame.private.iter().position(|private| private == slot)?;
                    let value = activations.get(index)?.private.get(position)?;
                    (value.0.clone(), value.1.clone())
                }
                None => {
                    let signal = self.backend.resolve_signal(slot);
                    let object = schema.objects.iter().find(|o| o.signal == signal)?;
                    let saved = file
                        .objects
                        .iter()
                        .find(|saved| saved.path == object.path)?;
                    let mask = saved.mask.as_deref().unwrap_or_default();
                    (
                        BigUint::from_bytes_le(&saved.value),
                        BigUint::from_bytes_le(mask),
                    )
                }
            };
            (mask == BigUint::default())
                .then(|| u64::try_from(&value).ok())
                .flatten()
        };
        for saved in &record.call_stacks {
            let Some(index) = process(&saved.process) else {
                unknown.push(saved.process.to_string());
                continue;
            };
            // One stack per process, which continues where the process does.
            if call_stacks.contains_key(&index) || resume_point(index) != Some(saved.resume) {
                unknown.push(format!("call stack of {}", saved.process));
                continue;
            }
            let calls = celox_runtime::SavedCalls {
                resume: saved.resume,
                stack: saved.stack.clone(),
            };
            // As on capture, no class handle is saved in a frame, but boxes,
            // each one of the file's, and each string is one of the file's.
            let valid = self
                .saved_frame_handles(kernel(index), &calls)
                .is_some_and(|handles| {
                    handles.iter().all(|&(offset, kind)| {
                        let word = read_handle(&calls.stack, offset) as usize;
                        match kind {
                            celox_design::ValueKind::ObjRef => word <= record.boxes.len(),
                            celox_design::ValueKind::StrRef => word <= file.strings.len(),
                            celox_design::ValueKind::Bits => true,
                        }
                    })
                });
            if !valid {
                unknown.push(format!("call stack of {}", saved.process));
                continue;
            }
            call_stacks.insert(index, calls);
        }
        for (index, activation) in activations.iter().enumerate() {
            if !self.valid_block_calls(
                kernel(index),
                &activation.control.block_calls,
                call_stacks.get(&index),
            ) {
                unknown.push(format!("watched call of activation {index}"));
            }
        }
        // A string box holds one of the file's strings.
        for (index, saved) in record.boxes.iter().enumerate() {
            let valid = match saved.kind {
                celox_runtime::FrameValueKind::String => saved
                    .bytes
                    .get(..celox_heap::HANDLE_BYTES)
                    .is_some_and(|word| {
                        u32::from_le_bytes(word.try_into().expect("one handle")) as usize
                            <= file.strings.len()
                    }),
                celox_runtime::FrameValueKind::Bits => true,
                celox_runtime::FrameValueKind::Object => false,
            };
            if !valid {
                unknown.push(format!("box {index}"));
            }
        }
        if !unknown.is_empty() {
            return Err(unknown);
        }
        Ok((
            wakeups,
            ProcessState {
                activations,
                call_stacks,
                cells,
                waiters,
                ready,
                deferred_ready,
                nba_observers,
                inactive,
                nba_queue,
                delayed_nba,
                reactive,
                observed,
                re_inactive,
                re_nba_queue,
                domain_counters,
                // Like process control, named events stay out of state files.
                events: Default::default(),
                nba_events: Vec::new(),
                delivered_nba_events: 0,
                delayed_events: Default::default(),
                armed_triggers: Default::default(),
                next_trigger_id: 0,
                event_time: 0,
                semaphores: Default::default(),
                semaphore_limit: 0,
                mailboxes: Default::default(),
                mailbox_limit: 0,
                // A state file holds no exposed process (see `capture`).
                process_handles: Default::default(),
                process_handle_collection: 0,
            },
        ))
    }

    /// Resolve a named schedule into this design's handles. Fails with the
    /// names the design does not declare.
    pub(crate) fn resolve_schedule(
        &self,
        record: &ScheduleRecord,
        file: &celox_runtime::StateFile,
    ) -> Result<ScheduleParts<B>, StateError> {
        let events: HashMap<String, B::Event> = self
            .backend
            .id_to_event_slice()
            .iter()
            .map(|&event| (self.program.get_path(&event.addr()), event))
            .collect();
        let signals: HashMap<String, SignalSlot> = self
            .state_schema()
            .objects
            .iter()
            .map(|object| (object.path.clone(), object.signal))
            .collect();
        let scheduled = record
            .events
            .iter()
            .chain(record.periodic.iter().map(|(event, _)| event));
        let mut unknown: Vec<String> = record
            .clocks
            .iter()
            .map(|(name, _)| name)
            .chain(&record.high_events)
            .chain(&record.unknown_events)
            .chain(scheduled.clone().map(|event| &event.event))
            .filter(|name| !events.contains_key(*name))
            .chain(
                scheduled
                    .map(|event| &event.signal)
                    .filter(|name| !signals.contains_key(*name)),
            )
            .cloned()
            .collect();
        let processes = self.resolve_processes(&record.processes, &signals, file);
        if let Err(names) = &processes {
            unknown.extend(names.iter().cloned());
        }
        if !unknown.is_empty() {
            unknown.sort();
            unknown.dedup();
            return Err(StateError::Mismatch(StateMismatch {
                unknown_names: unknown,
                ..Default::default()
            }));
        }
        let (process_wakeups, process_state) = processes.expect("checked above");
        let resolve = |event: &ScheduledEvent| SimEvent {
            time: event.time,
            event_ref: events[&event.event],
            signal: signals[&event.signal],
            next_val: event.value,
            // `import_schedule` marks the periodic events.
            periodic: false,
        };
        Ok(ScheduleParts {
            time: record.time,
            clocks: record
                .clocks
                .iter()
                .map(|(name, period)| (events[name], *period))
                .collect(),
            events: record.events.iter().map(resolve).collect(),
            periodic: record
                .periodic
                .iter()
                .map(|(event, count)| (resolve(event), *count))
                .collect(),
            high_events: record.high_events.iter().map(|name| events[name]).collect(),
            unknown_events: record
                .unknown_events
                .iter()
                .map(|name| events[name])
                .collect(),
            process_wakeups,
            process_state,
            host_pending: record.processes.host_pending,
            finished: record.processes.finished,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn queued_record_writes_must_cover_whole_string_slots() {
        let packet = NamedObject {
            path: "packet".into(),
            signal: SignalSlot {
                offset: 0,
                width: 138,
                is_4state: true,
                array_layout: None,
            },
            role: StateRole::State,
            strings: false,
            embedded_strings: vec![5, 74],
            objects: false,
        };
        assert_eq!(packet.embedded_range(0, 138), Some(&[5, 74][..]));
        assert_eq!(packet.embedded_range(5, 32), Some(&[5][..]));
        assert_eq!(packet.embedded_range(69, 69), Some(&[74][..]));
        assert_eq!(packet.embedded_range(37, 37), Some(&[][..]));
        assert_eq!(packet.embedded_range(6, 32), None);
        assert_eq!(packet.embedded_range(37, 38), None);
        assert_eq!(packet.embedded_range(106, 33), None);
        assert_eq!(packet.embedded_range(74, usize::MAX), None);
    }
}
