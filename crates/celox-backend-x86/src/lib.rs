#![cfg_attr(
    test,
    allow(
        clippy::disallowed_macros,
        reason = "thread-local instrumentation exists only in unit tests; non-test library builds enforce the ban"
    )
)]
//! Self-contained x86-64 code-generation kernel.
//!
//! The crate consumes source-independent SIR plus a finalized physical state
//! layout. It does not know about the Veryl frontend, simulator facade, or
//! testbench runtime.

pub use celox_backend_common::NativeTargetCpu;

pub type HashMap<K, V> = fxhash::FxHashMap<K, V>;
pub type HashSet<K> = fxhash::FxHashSet<K>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NativeDumpOptions {
    pub block: usize,
    pub label: Option<String>,
    pub stage: Option<String>,
    pub dump_sir: bool,
    pub mir_limit: usize,
}

impl Default for NativeDumpOptions {
    fn default() -> Self {
        Self {
            block: 0,
            label: None,
            stage: None,
            dump_sir: true,
            mir_limit: 64,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NativeDiagnostics {
    pub phase_timing: bool,
    pub regalloc_timing: bool,
    pub regalloc_stats: bool,
    pub mir_stats: bool,
    pub mir_block_stats: bool,
    pub verify_sir: bool,
    pub verify_mir: bool,
    pub verify_mir_passes: bool,
    pub verify_regalloc: bool,
    pub isel_trace_regs: Vec<usize>,
    pub dump: Option<NativeDumpOptions>,
    /// Write `/tmp/perf-<pid>.map` (`CELOX_PERF_MAP`), naming each function
    /// and block of the mapped code, and save that code beside it as
    /// `/tmp/perf-<pid>-<address>.bin`.
    pub perf_map: bool,
}

#[derive(Debug, Clone)]
pub struct X86BackendOptions {
    /// Prefer low compilation latency for the first native execution tier.
    pub baseline: bool,
    pub slp: bool,
    pub native_tick_loop: bool,
    /// Physical state offset where the function's private spill, scratch,
    /// and save arena begins. `None` places it directly after the semantic
    /// state. Functions that may run concurrently or call generated kernels
    /// need disjoint arenas. Kernel callers must reserve at least every
    /// callee's complete `required_state_size`; use `with_native_callees`.
    pub arena_base: Option<usize>,
    /// The function units of the program, which `SIRInstruction::Call`s
    /// call; `None` when the program has none.
    pub functions: Option<std::sync::Arc<NativeFunctions>>,
    /// The function unit being compiled, when it is one: its frame slots are
    /// addressed from the frame its caller passes, and its spills and
    /// scratch live on the machine stack, one copy per activation.
    pub function: Option<FunctionId>,
    pub diagnostics: NativeDiagnostics,
    /// Target CPU ISA profile (`native` detects host features, `portable`
    /// restricts to baseline x86-64 with `R15` state base, `x86-64-v3` enables
    /// BMI1/BMI2/AVX/POPCNT with `R15` state base).
    pub target_cpu: NativeTargetCpu,
    /// The target features to compile for instead of the host's, so a test
    /// can compile through the whole pipeline for a host it does not run on.
    #[cfg(test)]
    pub(crate) target_features: Option<crate::native::features::X86Features>,
}

/// The function units a native image holds, as their callers see them.
#[derive(Debug, Clone)]
pub struct NativeFunctions {
    /// Each function's frame, by [`FunctionId`].
    pub frames: Vec<FrameLayout<RegionedAbsoluteAddr>>,
    /// The extern address table slot of function 0; function `n` is in slot
    /// `first_slot + n`.
    pub first_slot: u32,
}

impl X86BackendOptions {
    /// Place this function's private arena above all generated callees.
    /// Sizes must be their complete emitted `required_state_size`, including
    /// reservations for nested callees, rather than the semantic state size.
    pub fn with_native_callees(mut self, sizes: impl IntoIterator<Item = usize>) -> Self {
        if let Some(end) = sizes.into_iter().max() {
            self.arena_base = Some(self.arena_base.map_or(end, |base| base.max(end)));
        }
        self
    }
}

impl Default for X86BackendOptions {
    fn default() -> Self {
        Self {
            slp: true,
            native_tick_loop: true,
            baseline: false,
            arena_base: None,
            functions: None,
            function: None,
            diagnostics: NativeDiagnostics::default(),
            target_cpu: NativeTargetCpu::Native,
            #[cfg(test)]
            target_features: None,
        }
    }
}

pub use celox_design::{
    AbsoluteAddrBase, BinaryOp, DomainKind, InstanceId, RegionedAbsoluteAddrBase, RuntimeEventKind,
    SPARSE_WORKING_REGION, STABLE_REGION, StateAddr, TriggerIdWithKind, UnaryOp, WORKING_REGION,
};
pub use celox_sir::*;

pub type AbsoluteAddr = celox_design::StateAddr;
pub type RegionedAbsoluteAddr = celox_design::RegionedStateAddr;
pub type SirProgram = celox_sir::SirProgram<AbsoluteAddr, RegionedAbsoluteAddr>;
pub type MemoryLayout = celox_state_layout::MemoryLayout<AbsoluteAddr>;

/// Remaining iterations for an in-function native tick loop.
pub const STATE_HEADER_NATIVE_LOOP_REMAINING_OFFSET: usize = 8;
/// Runtime-event sequence observed when a native tick batch starts.
pub const STATE_HEADER_NATIVE_LOOP_EVENT_SEQ_OFFSET: usize = 24;

const _: () = {
    assert!(
        celox_state_layout::STATE_HEADER_RUNTIME_EVENT_ADDR_OFFSET + 8
            <= STATE_HEADER_NATIVE_LOOP_REMAINING_OFFSET
    );
    assert!(
        STATE_HEADER_NATIVE_LOOP_REMAINING_OFFSET + 8
            <= celox_state_layout::STATE_HEADER_COMB_CAPTURE_ENABLED_ADDR_OFFSET
    );
    assert!(
        celox_state_layout::STATE_HEADER_COMB_CAPTURE_ENABLED_ADDR_OFFSET + 8
            <= STATE_HEADER_NATIVE_LOOP_EVENT_SEQ_OFFSET
    );
    assert!(
        STATE_HEADER_NATIVE_LOOP_EVENT_SEQ_OFFSET + 8
            <= celox_state_layout::STATE_HEADER_EXTERN_FUNCTIONS_ADDR_OFFSET
    );
    assert!(
        celox_state_layout::STATE_HEADER_EXTERN_FUNCTIONS_ADDR_OFFSET + 8
            <= celox_state_layout::STATE_HEADER_HEAP_ADDR_OFFSET
    );
    assert!(
        celox_state_layout::STATE_HEADER_HEAP_ADDR_OFFSET + 8
            <= celox_state_layout::STATE_HEADER_SIZE
    );
};

pub mod timing {
    pub fn now() -> std::time::Instant {
        std::time::Instant::now()
    }
}

#[path = "backend/native/mod.rs"]
pub mod native;

pub use native::*;
