//! Capturing and restoring the state of a running simulation.
//!
//! Between public calls, the stable region of the memory image holds all
//! design state: flip-flop evaluation re-seeds the working region from the
//! stable region, and the sparse, triggered-bit and scratch regions are
//! cleared before control returns to the host. A checkpoint therefore copies
//! only the stable region, which is laid out identically in every tier of a
//! tiered simulation, together with the heap its handle slots refer to. Neither
//! the header with host pointers nor any private workspace before the
//! stable objects is part of a checkpoint.

use super::host::Simulator;
use crate::backend::SimBackend;

/// The design state of a memory image: the stable region after the state
/// header and the heap it refers to, tagged with the layout fingerprint it
/// belongs to.
///
/// This is the backend-level building block of [`Checkpoint`]. Hosts that
/// drive a bare backend use it directly.
#[derive(Clone)]
pub struct StateImage {
    fingerprint: u64,
    bytes: Box<[u8]>,
    /// Strings are immutable and shared, so this copies only the tables.
    heap: celox_heap::Heap,
}

impl StateImage {
    /// Copy the design state out of `backend`, whose layout has `fingerprint`
    /// (see [`Simulator::state_fingerprint`]).
    pub fn capture<B: SimBackend>(backend: &B, fingerprint: u64) -> Self {
        let range = state_range(backend);
        let (ptr, len) = backend.memory_as_ptr();
        assert!(range.end <= len, "stable region exceeds the memory image");
        // Safety: the backend exposes `len` readable bytes at `ptr`.
        let memory = unsafe { std::slice::from_raw_parts(ptr, len) };
        Self {
            fingerprint,
            bytes: memory[range].into(),
            heap: backend.heap().clone(),
        }
    }

    /// Whether this image can be written into a backend whose layout has
    /// `fingerprint`.
    pub fn matches(&self, fingerprint: u64) -> bool {
        self.fingerprint == fingerprint
    }

    /// Write the design state into `backend`, whose layout has `fingerprint`.
    /// The caller must re-evaluate combinational logic afterwards, and have a
    /// VCD writer rescan, since the write marks no VCD activity.
    pub fn restore_into<B: SimBackend>(
        &self,
        backend: &mut B,
        fingerprint: u64,
    ) -> Result<(), CheckpointError> {
        if !self.matches(fingerprint) {
            return Err(CheckpointError::DesignMismatch);
        }
        let range = state_range(backend);
        assert_eq!(range.len(), self.bytes.len());
        backend.write_memory(range.start, &self.bytes);
        // The heap's memory-file reader belongs to the simulator, not to
        // the state.
        let reader = backend.heap_mut().take_memory_file_reader();
        backend.heap_mut().clone_from(&self.heap);
        backend.heap_mut().refresh_attention();
        if let Some(reader) = reader {
            backend.heap_mut().set_memory_file_reader(reader);
        }
        Ok(())
    }

    /// Size of the saved design state in bytes, including string contents
    /// and excluding allocator overhead.
    pub fn len(&self) -> usize {
        self.bytes.len() + self.heap.content_size()
    }

    pub fn is_empty(&self) -> bool {
        self.bytes.is_empty()
    }
}

impl std::fmt::Debug for StateImage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("StateImage")
            .field("len", &self.bytes.len())
            .finish_non_exhaustive()
    }
}

fn state_range<B: SimBackend>(backend: &B) -> std::ops::Range<usize> {
    backend.layout().stable_data_range()
}

/// Saved state of a [`Simulator`], created by [`Simulator::checkpoint`].
///
/// A checkpoint can be restored any number of times, into the simulator that
/// created it or into another simulator built from the same design.
#[derive(Clone)]
pub struct Checkpoint {
    image: StateImage,
    comb_observer_snapshots: Vec<crate::comb_activation::ObserverSnapshot>,
    comb_observer_initial_eval: bool,
    /// Whether the design had finished a timed simulation.
    pub(crate) stochastic_queues: super::host::StochasticQueues,
    frozen: bool,
    strobes: Vec<super::host::StrobeCall>,
    monitors: super::host::MonitorState,
}

impl Checkpoint {
    /// Bytes in the saved memory image and string contents, excluding allocator overhead.
    pub fn state_size(&self) -> usize {
        self.image.len()
    }
}

impl std::fmt::Debug for Checkpoint {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Checkpoint")
            .field("state_size", &self.state_size())
            .finish_non_exhaustive()
    }
}

/// Reasons a checkpoint cannot be taken or restored.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum CheckpointError {
    /// Portable state-file APIs exclude opaque external component instances.
    /// Core checkpoint capture and restore do not depend on their state.
    #[error("portable state files do not capture opaque external component state")]
    ExternalComponents,
    /// Source-driven files, waveform controls and shell commands have host
    /// effects that are not represented in the saved HDL memory image.
    /// Portable state files also cannot preserve pending postponed output.
    /// Neither checkpoints nor state files can resume a C worker suspended
    /// in an exported SystemVerilog task.
    #[error(
        "the saved state cannot restore external file I/O, VCD, shell commands, pending postponed output or a suspended DPI import"
    )]
    ExternalSystemTasks,
    #[error("the checkpoint was taken from a different design")]
    DesignMismatch,
    /// A time-based simulation dumps VCD output at every step, so it cannot
    /// return to a time its VCD file has already passed.
    #[error(
        "returning to time {time} would rewind the VCD output, which reached time {last_dumped}; \
         switch to a new VCD file first"
    )]
    VcdRewind { time: u64, last_dumped: u64 },
    /// A `$stop` suspended the simulation in the middle of a time slot,
    /// whose progress a checkpoint does not capture.
    #[error(
        "the simulation is suspended at `$stop` in the middle of a time step; \
         continue it before taking a checkpoint"
    )]
    Stopped,
}

impl<B: SimBackend> Simulator<B> {
    /// Save the current design state.
    ///
    /// This captures only core execution state. Effect handlers, including file
    /// I/O and VPI, retain their own state. The embedding system coordinates
    /// their checkpoints with this one at a quiescent execution boundary.
    ///
    /// Inputs written since the last evaluation are part of the saved state;
    /// combinational logic is settled again after a restore.
    pub fn checkpoint(&self) -> Result<Checkpoint, CheckpointError> {
        self.check_dpi_stack()?;
        Ok(Checkpoint {
            image: StateImage::capture(&self.backend, self.state_fingerprint()),
            comb_observer_snapshots: self.comb_observers.snapshots.clone(),
            comb_observer_initial_eval: self.comb_observers.initial_eval,
            frozen: self.frozen,
            strobes: self.strobe_calls(),
            stochastic_queues: self.stochastic_queues.clone(),
            monitors: self.monitor_state(),
        })
    }

    /// Return to the state saved in `checkpoint`.
    ///
    /// Runtime events (`$display`, assertions) emitted after the checkpoint
    /// are not withdrawn. An attached VCD writer keeps its file and records
    /// the restored values as changes at the next dump; to record a rewound
    /// simulation, continue in a new file with [`Self::switch_vcd`].
    pub fn restore(&mut self, checkpoint: &Checkpoint) -> Result<(), CheckpointError> {
        self.validate_restore(checkpoint)?;
        self.restore_checkpoint_prepared(checkpoint)
    }

    pub(crate) fn restore_checkpoint_prepared(
        &mut self,
        checkpoint: &Checkpoint,
    ) -> Result<(), CheckpointError> {
        let fingerprint = self.state_fingerprint();
        self.stash_runtime_events();
        self.frozen = checkpoint.frozen;
        self.stochastic_queues
            .clone_from(&checkpoint.stochastic_queues);
        checkpoint
            .image
            .restore_into(&mut self.backend, fingerprint)?;
        self.replace_deferred_execution();
        self.restore_strobe_calls(&checkpoint.strobes);
        self.restore_monitor_state(&checkpoint.monitors);
        self.comb_observers
            .snapshots
            .clone_from(&checkpoint.comb_observer_snapshots);
        self.comb_observers.initial_eval = checkpoint.comb_observer_initial_eval;
        if let Some(writer) = &mut self.vcd_writer {
            writer.rescan();
        }
        self.dirty = true;
        self.settle_dirty_for_runtime_event_drain();
        Ok(())
    }

    /// Check every precondition of [`Self::restore`] without changing state.
    pub(crate) fn validate_restore(&self, checkpoint: &Checkpoint) -> Result<(), CheckpointError> {
        self.check_dpi_stack()?;
        if !checkpoint.image.matches(self.state_fingerprint()) {
            return Err(CheckpointError::DesignMismatch);
        }
        Ok(())
    }

    /// The file-I/O effect handler. Its state is deliberately outside core
    /// checkpoints; an embedding system may snapshot it separately.
    pub fn file_io(&self) -> &celox_runtime::file_io::FileIo {
        self.files()
    }

    /// Replace the file-I/O effect handler at a host execution boundary,
    /// through which the memory files the code loads are read too.
    pub fn replace_file_io(&mut self, file_io: celox_runtime::file_io::FileIo) {
        *self.files_mut() = file_io;
    }

    pub(crate) fn check_dpi_stack(&self) -> Result<(), CheckpointError> {
        if self.dpi.as_ref().is_some_and(|dpi| dpi.has_calls()) {
            return Err(CheckpointError::ExternalSystemTasks);
        }
        Ok(())
    }

    pub(crate) fn check_host_restore_support(&self) -> Result<(), CheckpointError> {
        if self.monitor_state().active()
            || !self.strobe_calls().is_empty()
            || self
                .program
                .runtime_schema
                .host_request_sites
                .iter()
                .any(|site| {
                    (site.kind == celox_design::HostRequestKind::FileIo
                        && !(site.operation == 16 && site.args.is_empty()))
                        || matches!(
                            site.kind,
                            celox_design::HostRequestKind::Vcd
                                | celox_design::HostRequestKind::System
                        )
                        || (site.kind == celox_design::HostRequestKind::Scan && site.operation == 1)
                })
        {
            return Err(CheckpointError::ExternalSystemTasks);
        }
        Ok(())
    }

    /// Identity of the checkpointable state layout. Simulators with equal
    /// fingerprints can exchange checkpoints.
    pub fn state_fingerprint(&self) -> u64 {
        self.checkpoint_fingerprint
            .unwrap_or_else(|| crate::ir::state_fingerprint(self.backend.layout(), &self.program))
    }

    /// [`Self::state_fingerprint`], kept for the next calls: a differential
    /// simulation mirrors its shadow at every step.
    pub(crate) fn prepare_fingerprint(&mut self) -> u64 {
        let fingerprint = self.state_fingerprint();
        self.checkpoint_fingerprint = Some(fingerprint);
        fingerprint
    }
}

// Only this private wire type implements Deserialize: a safe API must not be
// able to construct a Checkpoint containing arbitrary memory offsets.
#[derive(serde::Serialize, serde::Deserialize)]
pub(crate) struct PersistedCheckpoint {
    fingerprint: u64,
    bytes: Box<[u8]>,
    heap: celox_heap::Heap,
    observers: Vec<crate::comb_activation::ObserverSnapshot>,
    initial_eval: bool,
    frozen: bool,
    #[serde(default)]
    strobes: Vec<super::host::StrobeCall>,
    #[serde(default)]
    monitors: super::host::MonitorState,
}
impl Checkpoint {
    pub(crate) fn persisted(&self) -> PersistedCheckpoint {
        PersistedCheckpoint {
            fingerprint: self.image.fingerprint,
            bytes: self.image.bytes.clone(),
            heap: self.image.heap.clone(),
            observers: self.comb_observer_snapshots.clone(),
            initial_eval: self.comb_observer_initial_eval,
            frozen: self.frozen,
            strobes: self.strobes.clone(),
            monitors: self.monitors.clone(),
        }
    }
}
impl PersistedCheckpoint {
    pub(crate) fn bind<B: SimBackend>(
        self,
        simulator: &Simulator<B>,
    ) -> Result<Checkpoint, CheckpointError> {
        if !simulator.valid_monitor_state(&self.monitors)
            || !simulator.valid_strobe_calls(&self.strobes)
            || self.fingerprint != simulator.state_fingerprint()
            || self.bytes.len() != state_range(&simulator.backend).len()
            || self.observers.len() != simulator.comb_observers.snapshots.len()
        {
            return Err(CheckpointError::DesignMismatch);
        }
        Ok(Checkpoint {
            image: StateImage {
                fingerprint: self.fingerprint,
                bytes: self.bytes,
                heap: self.heap,
            },
            comb_observer_snapshots: self.observers,
            comb_observer_initial_eval: self.initial_eval,
            frozen: self.frozen,
            strobes: self.strobes,
            stochastic_queues: Default::default(),
            monitors: self.monitors,
        })
    }
}
