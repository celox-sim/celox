#![cfg_attr(
    test,
    allow(
        clippy::disallowed_macros,
        reason = "thread-local instrumentation exists only in unit tests; non-test library builds enforce the ban"
    )
)]
mod backend;
#[cfg(all(feature = "arm64-codegen", feature = "x86_64-codegen"))]
compile_error!("arm64-codegen and x86_64-codegen cannot be enabled together");
mod comb_activation;
#[cfg(feature = "host-runtime")]
mod component;
#[cfg(feature = "host-runtime")]
pub use component::{
    InjectedCall, InjectedComponentHandler, InjectedComponents, InjectedHook, InjectedNamedValue,
    InjectedPort, InjectedResult, InjectedValue, register_static_component,
    register_static_component_manifest,
};
mod debug;
#[cfg(feature = "host-runtime")]
mod derived_edge;
mod edge_plans;
pub use edge_plans::{
    EdgePlanDomain, EdgePlanEvent, EdgePlanSignal, EdgePlans, edge_plans, event_addresses,
};
mod diagnostics;
// Without a host runtime nothing builds simulators, so nothing links DPI-C.
#[cfg_attr(not(feature = "host-runtime"), allow(dead_code))]
mod dpi;
use celox_sir::interp as interpreter;
mod activation_profile;
mod ir;
mod memory_file_reader;
mod optimizer;
mod parser;
mod pgo_profile;
pub(crate) mod portable;
// Builds without the host runtime run every slot in the reference loop.
#[cfg(feature = "host-runtime")]
mod clock_aliases;
#[cfg(feature = "host-runtime")]
mod scheduler;
mod settle;
#[cfg(feature = "host-runtime")]
mod simulation;
mod simulator;
#[cfg(feature = "host-runtime")]
pub mod testbench;
mod testbench_compile;
pub(crate) mod timing;
#[cfg(feature = "host-runtime")]
mod value_change;
/// The IEEE VPI host of the `celox` command. It is public for the command and
/// its tests, not a stable API.
#[cfg(all(feature = "cli", any(target_arch = "x86_64", target_arch = "aarch64")))]
#[doc(hidden)]
pub mod vpi;
pub use activation_profile::{
    ActivationCount, ActivationKind, ActivationProfile, ActivationSite, DomainSchedulePath,
    SchedulerPlanReport, SettleScheduleMode,
};
pub use backend::SimulatorErrorCode as RuntimeErrorCode;
pub use backend::{
    EventHandle, LayoutRequirements, MemoryLayout, MemoryLayoutMode, SimBackend, get_byte_size,
};
pub use celox_backend_common::NativeTargetCpu;
pub use celox_design::{
    AssertionDeferral, AssertionDirective, AssertionOutcome, AssertionSite, DomainKind,
    ElaboratedDesign, EventTopology, ProcessOrigin, ReportLocation, RuntimeSchema, Severity,
};
pub use celox_frontend_core::FrontendArtifactError;
pub use celox_frontend_core::memory_file::{MemoryLoad, load_memory_file};
pub use celox_frontend_sdk as frontend_sdk;
pub use celox_frontend_sdk::FrontendArtifact;
/// Warnings of the SystemVerilog frontend, in [`CompilationWarning::SystemVerilog`].
pub use celox_frontend_sv::{
    FrontendWarning as SvFrontendWarning, FrontendWarningKind as SvFrontendWarningKind,
    PreprocessedSv, PreprocessedSvFile, SvPreprocessOptions, SvSourceEncoding,
    WarningLocation as SvWarningLocation,
};
pub use pgo_profile::{
    NativePgoFunctionProfile, NativePgoMode, NativePgoProfile, NativePgoProfileError,
    PGO_PROFILE_MAGIC, PGO_PROFILE_VERSION,
};

/// Preprocess SystemVerilog sources into reusable token-bearing compilation
/// units without rendering back to text. Pass the result directly to
/// [`Simulator::from_preprocessed_sv`], [`Simulator::from_mixed_preprocessed`],
/// [`Simulation::from_preprocessed_sv`], or [`Simulation::from_mixed_preprocessed`]
/// to avoid a second preprocessing or lexing pass.
pub fn preprocess_sv_sources(
    sources: &[(&str, &std::path::Path)],
    options: &SvPreprocessOptions,
) -> Result<PreprocessedSv, SimulatorError> {
    celox_frontend_sv::preprocess_sv_sources(sources, options).map_err(|error| {
        SimulatorError::from(parser::sv_analysis_error(
            error,
            parser::SvInput::Raw(sources),
        ))
    })
}

/// Report whether `code` contains any SystemVerilog preprocessor directive or
/// macro invocation token outside comments, string literals, and escaped
/// identifiers.
pub fn sv_has_directives(code: &str, path: &std::path::Path) -> Result<bool, SimulatorError> {
    celox_frontend_sv::sv_has_directives(code, path).map_err(|error| {
        SimulatorError::from(parser::sv_analysis_error(
            error,
            parser::SvInput::Raw(&[(code, path)]),
        ))
    })
}
pub use celox_frontend_veryl::{FrontendDiagnostic, LoweringPhase, ParserError};
/// The functional coverage of covergroups (IEEE 1800-2023 clause 19), as
/// [`Simulator::coverage`] and [`Simulation::coverage`] report it, and the
/// portable [`CoverageDatabase`] format for saving, loading and merging runs.
pub use celox_heap::coverage::{
    BinReport, BinReportKind, COVERAGE_DB_FORMAT_VERSION, CoverItemKind, CoverItemReport,
    CoverageDatabase, CoverageDbBin, CoverageDbCrossDim, CoverageDbCrossShape, CoverageDbDiff,
    CoverageDbError, CoverageDbGroup, CoverageDbGroupDiff, CoverageDbInstance, CoverageDbItem,
    CoverageDbItemDiff, CoverageDbRun, CoverageReport, CovergroupInstanceReport, CovergroupReport,
};
pub use celox_runtime::{
    BaselineRecord, DesignReflection, NbaRecord, ProcessRecord, ReflectionScope, ReflectionScopeId,
    ReflectionSignal, ReflectionSignalId, ScheduleRecord, ScheduledEvent, SignalDirection,
    StateDifference, StateFile, StateFileError, StateObject, StateRole, WaiterRecord,
    WaveformFormat, format_state_value,
};
#[doc(hidden)]
pub use celox_runtime::{KernelSchedule, SchedulerMode, SchedulerStats};
pub use celox_sir::{EventUpdate, StateUpdates, UpdateEntry};
pub use celox_slt::scheduler::SchedulerError;
pub use celox_state_layout::STATE_HEADER_SIZE;
pub use celox_state_layout::SettleProfile;
pub use debug::{CompilationTrace, NativeProfileBlock, TraceOptions};
#[doc(hidden)]
pub use diagnostics::FunctionUnitTier;
pub use diagnostics::RuntimeDiagnostics;
pub use dpi::{DpiError, DpiSymbols};
#[cfg(feature = "host-runtime")]
pub use dpi::{DpiLogicPartSelectAbi, DpiSourceOptions, DpiSources};
pub(crate) use fxhash::FxHashMap as HashMap;
pub(crate) use fxhash::FxHashSet as HashSet;
pub use interpreter::{
    InterpError, InterpMachine, ResolvedAccess, StoreSnapshot, UnitExit, execute_unit,
};
pub use ir::{
    AbsoluteAddr, AddrLookupError, FrontendLookup, InstancePath, LaidOutProgram, OptimizedSir,
    PortTypeKind, RuntimeDesign, RuntimeErrorInfo, RuntimeInstance, RuntimeProgram,
    RuntimeVariable, SignalRef, SignalSlot, SirProgram, SourceAddr, SourceVarId, UnoptimizedSir,
    VariableInfo, VariableKind,
};
pub use memory_file_reader::HostMemoryFileReader;
pub use num_bigint::BigUint;
pub use optimizer::OptLevel;
pub use optimizer::OptimizeOptions;
pub use optimizer::ParallelPartition;
pub use optimizer::SettlePartition;
pub use optimizer::SirDiagnostics;
pub use optimizer::SirPass;
pub use simulator::render_diagnostic;
pub use simulator::{
    CodegenError, CompilationWarning, Report, RuntimeEvent, RuntimeFormatContext, SimulatorError,
    SimulatorErrorKind, TimedInterpExecutor, collect_runtime_events_for_backend,
};
pub use veryl_metadata::{ClockType, ResetType};

/// Largest worker-thread count accepted by `SimulatorBuilder::threads`.
pub const MAX_SIMULATION_THREADS: u32 = 64;

#[cfg(feature = "host-runtime")]
mod host_api {
    use crate::SimBackend;
    #[cfg(hotspot_jit)]
    pub use crate::backend::HotspotStats;
    pub use crate::backend::tiered::TieredEventRef;
    #[cfg(feature = "wasm-runtime")]
    pub use crate::backend::wasm_runtime::WasmBackend;
    pub use crate::backend::{
        CraneliftDiagnostics, CraneliftOptLevel, CraneliftOptions, RegallocAlgorithm,
    };
    #[cfg(feature = "cranelift")]
    pub use crate::backend::{EventRef, JitBackend, SharedJitCode};
    pub use crate::backend::{
        InterpBackend, TierTransition, TieredBackend, TieredCompileKind, TieredCompileStage,
        TieredExecutionStats, TieredExecutionTier, TieredExecutionTiming, TieredPromotionStatus,
    };
    pub use crate::debug::CompilationTraceResult;
    pub use crate::diagnostics::DiagnosticsOptions;
    pub use crate::simulation::{
        CheckpointFileError, SdfCorner, Simulation, SimulationCheckpoint, SlotObserver,
        SourceWaveformState,
    };
    #[cfg(any(
        target_arch = "x86_64",
        feature = "arm64-codegen",
        target_arch = "aarch64"
    ))]
    pub use crate::simulator::NativeCompilation;
    pub use crate::simulator::{
        Checkpoint, CheckpointError, CoverageDbState, DeadStorePolicy, DumpError,
        InstanceHierarchy, NamedEvent, NamedSignal, RuntimeEventDrain, Simulator, SimulatorBuilder,
        SimulatorOptions, StateError, StateImage, StateMismatch, StateSchema, TierPromotion,
    };
    pub use crate::testbench::{AssertionResult, SourceLocation, TestResult, TestResultDetailed};
    pub use celox_macros::veryl_test;
    pub use celox_runtime::{
        BackendExecutor, DerivedTickPlan, DerivedTickPlans, DerivedTickScratch, Edge, EdgeOutcome,
        EventEdge, EventEdges, FstWriter, Halt, LogicLevel, ResolvedSignal, SignalSlotFlags,
        SignalTable, SignalWrite, VcdSignalDesc, VcdStatistics, VcdWriter, WaveformStatistics,
        WaveformWriter, move_signal, run_edge, run_edge_level, run_edges, run_edges_levels,
        run_tick, set_edge_level, set_level,
    };

    pub struct IOContext<'a, B: SimBackend = DefaultBackend> {
        pub(crate) backend: &'a mut B,
        /// Writes a timed simulation observes one at a time; empty
        /// otherwise.
        pub(crate) watch: &'a mut celox_runtime::HostWatch,
        pub(crate) signals: &'a mut celox_runtime::SignalTable,
    }

    impl<'a, B: SimBackend> IOContext<'a, B> {
        fn sync_signals(&mut self) {
            if self.backend.layout_epoch() != self.signals.epoch() {
                self.signals.rebind_same_program(&*self.backend);
            }
        }

        fn write(&mut self, slot: crate::SignalSlot, write: impl FnOnce(&mut B)) {
            if self.watch.is_empty() {
                write(self.backend);
            } else {
                self.watch.write(self.backend, slot, write);
            }
        }

        /// Read the current stored value without evaluating combinational logic.
        pub fn get(&self, signal: crate::SignalRef) -> crate::BigUint {
            let slot = self.signals.slot(signal);
            self.backend.get(slot)
        }

        /// Read the bytes of a string slot without evaluating the design.
        pub fn get_string(&self, signal: crate::SignalRef) -> Vec<u8> {
            let slot = self.signals.slot(signal);
            let handle = self.backend.get_as::<u32>(slot);
            self.backend.heap().string(handle).to_vec()
        }

        /// Store a SystemVerilog string, preserving host write tracking.
        pub fn set_string(&mut self, signal: crate::SignalRef, bytes: &[u8]) {
            let handle = self.backend.heap_mut().intern(bytes);
            self.set(signal, handle);
        }

        pub fn set<T: Copy>(&mut self, signal: crate::SignalRef, val: T) {
            self.sync_signals();
            let slot = self.signals.slot(signal);
            self.write(slot, |backend| backend.set(slot, val));
        }

        pub fn set_wide(&mut self, signal: crate::SignalRef, val: crate::BigUint) {
            self.sync_signals();
            let slot = self.signals.slot(signal);
            self.write(slot, |backend| backend.set_wide(slot, val));
        }

        /// Read the current stored payload and X/Z mask without evaluating
        /// combinational logic. Includes earlier writes in this `modify` call.
        pub fn get_four_state(&self, signal: crate::SignalRef) -> (crate::BigUint, crate::BigUint) {
            let slot = self.signals.slot(signal);
            self.backend.get_four_state(slot)
        }

        pub fn set_four_state(
            &mut self,
            signal: crate::SignalRef,
            val: crate::BigUint,
            mask: crate::BigUint,
        ) {
            self.sync_signals();
            let resolved = self.signals.resolve(signal);
            if resolved.flags.is_speculative_2s() && mask.bits() != 0 {
                if let Some(addr) = self.signals.addr(signal) {
                    self.backend.deopt_on_external_x(&addr);
                    self.sync_signals();
                }
            }
            let slot = self.signals.slot(signal);
            self.write(slot, |backend| backend.set_four_state(slot, val, mask));
        }

        #[cfg(all(feature = "cli", any(target_arch = "x86_64", target_arch = "aarch64")))]
        pub(crate) fn get_four_state_slot(
            &self,
            slot: crate::SignalSlot,
        ) -> (crate::BigUint, crate::BigUint) {
            self.backend.get_four_state(slot)
        }

        #[cfg(all(feature = "cli", any(target_arch = "x86_64", target_arch = "aarch64")))]
        pub(crate) fn set_four_state_slot(
            &mut self,
            slot: crate::SignalSlot,
            val: crate::BigUint,
            mask: crate::BigUint,
        ) {
            self.write(slot, |backend| backend.set_four_state(slot, val, mask));
        }

        #[cfg(all(feature = "cli", any(target_arch = "x86_64", target_arch = "aarch64")))]
        pub(crate) fn get_string_slot(&self, slot: crate::SignalSlot) -> Vec<u8> {
            let handle = self.backend.get_as::<u32>(slot);
            self.backend.heap().string(handle).to_vec()
        }

        #[cfg(all(feature = "cli", any(target_arch = "x86_64", target_arch = "aarch64")))]
        pub(crate) fn set_string_slot(&mut self, slot: crate::SignalSlot, bytes: &[u8]) {
            let handle = self.backend.heap_mut().intern(bytes);
            self.write(slot, |backend| backend.set(slot, handle));
        }
    }

    /// State access of a [`SlotObserver`] inside a time slot: reads see
    /// the slot's state so far, writes are blocking writes of the host at
    /// the slot's time.
    pub struct SlotIo<'a, B: SimBackend = DefaultBackend> {
        io: IOContext<'a, B>,
        wrote: bool,
        finish_requested: bool,
    }

    impl<'a, B: SimBackend> SlotIo<'a, B> {
        pub(crate) fn new(io: IOContext<'a, B>) -> Self {
            Self {
                io,
                wrote: false,
                finish_requested: false,
            }
        }

        /// Capture current HDL values without running any simulation regions.
        /// Use the schema obtained from this simulation before entering the slot.
        /// This diagnostic file has no schedule and is not a resumable checkpoint.
        pub fn capture_state(
            &self,
            schema: &crate::StateSchema,
        ) -> Result<crate::StateFile, crate::StateError> {
            schema.capture(self.io.backend)
        }

        /// End the simulation when this observer callback returns, before
        /// any further scheduled work runs. Earlier host writes remain in state.
        pub fn request_finish(&mut self) {
            self.finish_requested = true;
        }

        pub(crate) fn finish_requested(&self) -> bool {
            self.finish_requested
        }

        pub(crate) fn wrote(&self) -> bool {
            self.wrote
        }

        /// The stored value, with X/Z bits as their payload.
        pub fn get(&self, signal: crate::SignalRef) -> crate::BigUint {
            self.io.get(signal)
        }

        /// The stored payload and X/Z mask.
        pub fn get_four_state(&self, signal: crate::SignalRef) -> (crate::BigUint, crate::BigUint) {
            self.io.get_four_state(signal)
        }

        /// Read the bytes of a string slot without advancing simulation time.
        pub fn get_string(&self, signal: crate::SignalRef) -> Vec<u8> {
            self.io.get_string(signal)
        }

        /// Deposit a string in this slot; the observer's write is settled on return.
        pub fn set_string(&mut self, signal: crate::SignalRef, bytes: &[u8]) {
            self.wrote = true;
            self.io.set_string(signal, bytes);
        }

        pub fn set<T: Copy>(&mut self, signal: crate::SignalRef, val: T) {
            self.wrote = true;
            self.io.set(signal, val);
        }

        pub fn set_wide(&mut self, signal: crate::SignalRef, val: crate::BigUint) {
            self.wrote = true;
            self.io.set_wide(signal, val);
        }

        pub fn set_four_state(
            &mut self,
            signal: crate::SignalRef,
            val: crate::BigUint,
            mask: crate::BigUint,
        ) {
            self.wrote = true;
            self.io.set_four_state(signal, val, mask);
        }

        #[cfg(all(feature = "cli", any(target_arch = "x86_64", target_arch = "aarch64")))]
        pub(crate) fn get_four_state_slot(
            &self,
            slot: crate::SignalSlot,
        ) -> (crate::BigUint, crate::BigUint) {
            self.io.get_four_state_slot(slot)
        }

        #[cfg(all(feature = "cli", any(target_arch = "x86_64", target_arch = "aarch64")))]
        pub(crate) fn set_four_state_slot(
            &mut self,
            slot: crate::SignalSlot,
            val: crate::BigUint,
            mask: crate::BigUint,
        ) {
            self.wrote = true;
            self.io.set_four_state_slot(slot, val, mask);
        }

        #[cfg(all(feature = "cli", any(target_arch = "x86_64", target_arch = "aarch64")))]
        pub(crate) fn get_string_slot(&self, slot: crate::SignalSlot) -> Vec<u8> {
            self.io.get_string_slot(slot)
        }

        #[cfg(all(feature = "cli", any(target_arch = "x86_64", target_arch = "aarch64")))]
        pub(crate) fn set_string_slot(&mut self, slot: crate::SignalSlot, bytes: &[u8]) {
            self.wrote = true;
            self.io.set_string_slot(slot, bytes);
        }
    }

    #[cfg(any(
        target_arch = "x86_64",
        feature = "arm64-codegen",
        target_arch = "aarch64"
    ))]
    pub mod native_backend {
        //! Re-exports for the custom native backend (for testing/integration).
        pub use crate::backend::native::*;
    }

    #[cfg(any(
        target_arch = "x86_64",
        feature = "arm64-codegen",
        target_arch = "aarch64"
    ))]
    pub use crate::backend::native::backend::NativeEventRef;
    #[cfg(any(
        target_arch = "x86_64",
        feature = "arm64-codegen",
        target_arch = "aarch64"
    ))]
    pub use crate::backend::native::{
        AppendedNativeImage, InitialMemoryFileReport, NativeBackend, NativeCodeEntry,
        NativeImageArchitecture, NativeImageContainerError, NativeProgramImage,
        NativeProgramInstance, NativeProgramLoadError, NativeSignalIdentity, SharedNativeCode,
        Speculative2sStats,
    };
    #[cfg(any(
        target_arch = "x86_64",
        feature = "arm64-codegen",
        target_arch = "aarch64"
    ))]
    pub use crate::backend::{NativeDiagnostics, NativeDumpOptions};

    /// Default simulation backend: custom native when it matches the compilation
    /// target, and Cranelift when a host-side cross-codegen feature is enabled.
    #[cfg(any(
        all(target_arch = "x86_64", not(feature = "arm64-codegen")),
        all(target_arch = "aarch64", not(feature = "x86_64-codegen"))
    ))]
    pub type DefaultBackend = NativeBackend;
    #[cfg(not(any(
        all(target_arch = "x86_64", not(feature = "arm64-codegen")),
        all(target_arch = "aarch64", not(feature = "x86_64-codegen"))
    )))]
    pub type DefaultBackend = JitBackend;

    pub type DefaultEventRef = <DefaultBackend as SimBackend>::Event;
}

#[cfg(feature = "host-runtime")]
pub use host_api::*;

// Re-exports needed for wasm32 builds
#[cfg(not(feature = "host-runtime"))]
pub use backend::InterpBackend;
pub use backend::wasm_codegen;

// Public compilation API (available on all targets)
pub use simulator::{
    compile_frontend_to_sir, compile_to_sir, compile_to_sir_with_diagnostic_policy,
    compile_to_sir_with_latch_policy,
};
pub use simulator::{
    compile_mixed_to_sir, compile_mixed_to_sir_with_diagnostic_policy, compile_sv_to_sir,
    compile_sv_to_sir_with_diagnostic_policy,
};

#[cfg(test)]
mod flatting_tests;

mod diagnostic_policy;
pub use diagnostic_policy::{DiagnosticLevel, DiagnosticPolicy};

mod signal_access;
pub use signal_access::SignalAccessOptions;

mod timescale;
pub use timescale::SvTimescale;

/// Host-injected file I/O and snapshot contracts.
pub use celox_runtime::file_io_backend::{FileMode, FileSystem, FileSystemFactory, HostFileSystem};
