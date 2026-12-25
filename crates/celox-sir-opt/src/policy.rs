use crate::HashSet;
use std::sync::Arc;

// ── OptLevel / SirPass / OptimizeOptions ────────────────────────────

/// Optimization level presets, analogous to GCC's `-O` flags.
///
/// Each level sets defaults for SIR passes, Cranelift backend options,
/// and dead store elimination policy. Individual passes can be overridden
/// via [`OptimizeOptions::enable`] / [`OptimizeOptions::disable`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum OptLevel {
    /// No semantic SIR optimizations. The compatibility
    /// [`SirPass::TailCallSplit`] selector is consumed only by Cranelift;
    /// [`SirPass::SchedulerCallees`], which only shortens native builds,
    /// stays on. Cranelift: `fast_compile()`. DSE: Off.
    O0,
    /// Production-default SIR optimizations enabled, including conservative
    /// two-state control-flow recovery for profitable Mux regions.
    /// Cranelift: Speed / Backtracking. DSE: Off.
    #[default]
    O1,
    /// Production-default SIR optimizations + DSE(`PreserveTopPorts`),
    /// including conservative two-state control-flow recovery for profitable
    /// Mux regions, and selective settling of large combinational schedules.
    /// Cranelift: Speed / Backtracking.
    O2,
}

impl OptLevel {
    /// Returns whether a given SIR pass is enabled by default at this level.
    pub fn default_enabled(self, pass: SirPass) -> bool {
        match self {
            OptLevel::O0 => matches!(pass, SirPass::TailCallSplit | SirPass::SchedulerCallees),
            OptLevel::O1 => !matches!(pass, SirPass::PartitionedSettle | SirPass::NextStateDag),
            // The frontend keeps small and lane-parallel schedules whole.
            OptLevel::O2 => true,
        }
    }

    /// Parse from string (for NAPI/CLI).
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "O0" | "o0" => Some(Self::O0),
            "O1" | "o1" => Some(Self::O1),
            "O2" | "o2" => Some(Self::O2),
            _ => None,
        }
    }

    /// String representation.
    pub fn as_str(self) -> &'static str {
        match self {
            OptLevel::O0 => "O0",
            OptLevel::O1 => "O1",
            OptLevel::O2 => "O2",
        }
    }
}

// Keep the public selector, its serialized spelling, and `ALL` in one source
// of truth. A pass added here is automatically visible to CLI/NAPI parsing.
macro_rules! define_sir_passes {
    ($( $(#[$meta:meta])* $variant:ident => $name:literal ),+ $(,)?) => {
        /// Individual SIR optimization passes that can be toggled.
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
        pub enum SirPass {
            $( $(#[$meta])* $variant, )+
        }

        impl SirPass {
            /// All pass variants in definition order.
            pub const ALL: &'static [Self] = &[$(Self::$variant),+];

            /// Snake_case string representation (for NAPI/TS serialization).
            pub fn as_str(self) -> &'static str {
                match self {
                    $(Self::$variant => $name),+
                }
            }

            /// Parse from snake_case string (for NAPI/CLI).
            pub fn parse(value: &str) -> Option<Self> {
                match value {
                    $($name => Some(Self::$variant),)+
                    _ => None,
                }
            }
        }
    };
}

define_sir_passes! {
    StoreLoadForwarding => "store_load_forwarding",
    ControlFlowSimplify => "control_flow_simplify",
    HoistCommonBranchLoads => "hoist_common_branch_loads",
    BitExtractPeephole => "bit_extract_peephole",
    OptimizeBlocks => "optimize_blocks",
    SplitWideCommits => "split_wide_commits",
    CommitSinking => "commit_sinking",
    InlineCommitForwarding => "inline_commit_forwarding",
    EliminateDeadWorkingStores => "eliminate_dead_working_stores",
    Reschedule => "reschedule",
    CoalesceStores => "coalesce_stores",
    Gvn => "gvn",
    ConcatFolding => "concat_folding",
    XorChainFolding => "xor_chain_folding",
    VectorizeConcat => "vectorize_concat",
    MaskedArrayAny => "masked_array_any",
    CircularPriority => "circular_priority",
    IndexedStoreRecovery => "indexed_store_recovery",
    GuardedRegionSinking => "guarded_region_sinking",
    LoopIdiom => "loop_idiom",
    PackedScatterStore => "packed_scatter_store",
    SparseCaseDispatch => "sparse_case_dispatch",
    BranchifyMux => "branchify_mux",
    /// Replace small pure `if`/`else` diamonds of clocked processes by
    /// `Mux`es, so reset and enable chains become straight-line code.
    IfConversion => "if_conversion",
    SplitCoalescedStores => "split_coalesced_stores",
    PartialForward => "partial_forward",
    IdentityStoreBypass => "identity_store_bypass",
    /// Compatibility selector for Cranelift oversized-function planning.
    /// This is not a SIR transform and is consumed at the backend boundary.
    TailCallSplit => "tail_call_split",
    /// Run the edges of events with derived clock domains (gated clocks,
    /// dividers) in generated units instead of walking their plans in Rust.
    /// Not a SIR transform: the builder consumes it. The units compile the
    /// clock's domain once more, so disabling it trades tick speed for build
    /// time.
    DerivedEdgeUnits => "derived_edge_units",
    /// Split the combinational settle of designs with many event domains
    /// into partitions that run only when state they read changed. Not a
    /// SIR transform: the frontend consumes it. Enabled by O2; the frontend
    /// keeps small and lane-parallel schedules whole.
    PartitionedSettle => "partitioned_settle",
    /// Substitute the combinational nets the host does not observe into
    /// the paths that read them, and drop the ones nothing reads, before
    /// the settle is scheduled. Not a SIR transform: the frontend consumes
    /// it, and only for a design whose dead-store policy lets signals go.
    NetInlining => "net_inlining",
    /// Compile the larger bodies a native image's compiled scheduler runs
    /// (the settle, FF domains, kernels) as functions of their own that it
    /// calls, instead of inlining them all into one function, whose
    /// compilation time and memory grow faster than its size. Not a SIR
    /// transform: the builder consumes it. Enabled at every level.
    SchedulerCallees => "scheduler_callees",
    /// Schedule eligible two-state SystemVerilog register updates from the
    /// combinational dataflow graph. The frontend consumes this O2 selector.
    NextStateDag => "next_state_dag",
}
/// Diagnostics and additional verification for the SIR optimizer.
///
/// These switches are explicit so optimizer behavior is independent of the
/// process environment and multiple compilations can use different settings.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SirDiagnostics {
    pub pass_timing: bool,
    pub branchify_stats: bool,
    pub mux_chain_stats: bool,
    pub verify_boundaries: bool,
    pub verify_passes: bool,
    pub branchify_verify: bool,
    pub branchify_trace_reg: Option<usize>,
    pub effect_case_dispatch: bool,
}

/// Controls which SIR optimization passes are enabled.
///
/// Built from an [`OptLevel`] preset, with optional per-pass overrides.
///
/// # Examples
///
/// ```
/// use celox_sir_opt::{OptLevel, SirPass, OptimizeOptions};
///
/// // Production defaults enabled, including BranchifyMux.
/// let opts = OptimizeOptions::default();
/// assert!(opts.is_enabled(SirPass::Gvn));
/// assert!(opts.is_enabled(SirPass::BranchifyMux));
///
/// // O0 with one pass selectively enabled
/// let opts = OptimizeOptions::new(OptLevel::O0)
///     .enable(SirPass::Gvn);
/// assert!(opts.is_enabled(SirPass::Gvn));
/// assert!(!opts.is_enabled(SirPass::Reschedule));
/// ```
#[derive(Debug, Clone)]
pub struct OptimizeOptions {
    opt_level: OptLevel,
    enabled: HashSet<SirPass>,
    disabled: HashSet<SirPass>,
    max_native_memory_width: usize,
    parallel_lanes: u32,
    /// See [`Self::compile_threads`]; `None` takes the available
    /// parallelism.
    compile_threads: Option<usize>,
    parallel_partition: ParallelPartition,
    settle_partition: SettlePartition,
    settle_profile: bool,
    unobserved_nets: celox_design::DeadStorePolicy,
    value_change_objects: Vec<String>,
    pub diagnostics: SirDiagnostics,
}

/// How the compiler decides whether to partition the combinational settle
/// ([`SirPass::PartitionedSettle`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SettlePartition {
    /// Partition designs with many event domains and a large program.
    #[default]
    Estimated,
    /// Partition every program as finely as possible. For tests.
    Always,
}

/// How the compiler decides whether a phase gets a lane-partitioned kernel.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ParallelPartition {
    /// Partition a phase only when its estimated speedup outweighs the cost
    /// of dispatching and synchronizing lanes.
    #[default]
    Estimated,
    /// Partition every phase that has independent work, regardless of the
    /// estimate. Intended for testing and experiments.
    Always,
}

impl Default for OptimizeOptions {
    fn default() -> Self {
        Self::new(OptLevel::default())
    }
}

impl OptimizeOptions {
    /// Create options from an optimization level preset.
    pub fn new(level: OptLevel) -> Self {
        Self {
            opt_level: level,
            enabled: HashSet::default(),
            disabled: HashSet::default(),
            max_native_memory_width: if cfg!(feature = "wide-native-memory") {
                128
            } else {
                64
            },
            parallel_lanes: 1,
            compile_threads: None,
            parallel_partition: ParallelPartition::Estimated,
            settle_partition: SettlePartition::Estimated,
            settle_profile: false,
            unobserved_nets: celox_design::DeadStorePolicy::Off,
            value_change_objects: Vec::new(),
            diagnostics: SirDiagnostics::default(),
        }
    }

    /// All production-default passes enabled (equivalent to `OptLevel::O1`).
    pub fn all() -> Self {
        Self::new(OptLevel::O1)
    }

    /// All passes disabled except the TailCallSplit and SchedulerCallees
    /// selectors (equivalent to `OptLevel::O0`).
    pub fn none() -> Self {
        Self::new(OptLevel::O0)
    }

    /// Enable a pass regardless of the OptLevel default.
    pub fn enable(mut self, pass: SirPass) -> Self {
        self.disabled.remove(&pass);
        self.enabled.insert(pass);
        self
    }

    /// Disable a pass regardless of the OptLevel default.
    pub fn disable(mut self, pass: SirPass) -> Self {
        self.enabled.remove(&pass);
        self.disabled.insert(pass);
        self
    }

    /// Set the largest contiguous Store represented as one SIR value.
    ///
    /// 64 preserves scalar word-sized placement. 128 exposes one x86 vector
    /// to target SLP while wider stores are still split before lowering.
    pub fn with_max_native_memory_width(mut self, width: usize) -> Self {
        assert!(
            matches!(width, 64 | 128),
            "coalesced Store width must be 64 or 128 bits"
        );
        self.max_native_memory_width = width;
        self
    }

    pub fn max_native_memory_width(&self) -> usize {
        self.max_native_memory_width
    }

    /// Request lane-partitioned alternatives of the hot simulation phases for
    /// `lanes` concurrent workers. One lane (the default) compiles only the
    /// sequential kernels.
    pub fn with_parallel_lanes(mut self, lanes: u32) -> Self {
        self.set_parallel_lanes(lanes);
        self
    }

    pub fn set_parallel_lanes(&mut self, lanes: u32) {
        self.parallel_lanes = lanes.max(1);
    }

    /// Number of simulation lanes requested for partitioned execution.
    pub fn parallel_lanes(&self) -> u32 {
        self.parallel_lanes.max(1)
    }

    /// Compile with at most `threads` threads (at least one): the frontend
    /// lowers independent modules on them, the optimizer optimizes
    /// independent units on them, and native code generation compiles
    /// independent units on as many of them as its memory budget allows. One compiles everything on the calling thread. They are not
    /// simulation lanes (see [`Self::set_parallel_lanes`]); the result is the
    /// same for every count. The default is the available parallelism of
    /// the host.
    pub fn with_compile_threads(mut self, threads: usize) -> Self {
        self.set_compile_threads(threads);
        self
    }

    pub fn set_compile_threads(&mut self, threads: usize) {
        self.compile_threads = Some(threads.max(1));
    }

    /// The compile threads set with [`Self::with_compile_threads`], if any.
    pub fn requested_compile_threads(&self) -> Option<usize> {
        self.compile_threads
    }

    /// The threads compiling may use (see [`Self::with_compile_threads`]).
    pub fn compile_threads(&self) -> usize {
        self.compile_threads.unwrap_or_else(|| {
            std::thread::available_parallelism().map_or(1, std::num::NonZeroUsize::get)
        })
    }

    pub fn with_parallel_partition(mut self, partition: ParallelPartition) -> Self {
        self.parallel_partition = partition;
        self
    }

    pub fn parallel_partition(&self) -> ParallelPartition {
        self.parallel_partition
    }

    pub fn with_settle_partition(mut self, partition: SettlePartition) -> Self {
        self.settle_partition = partition;
        self
    }

    pub fn settle_partition(&self) -> SettlePartition {
        self.settle_partition
    }

    /// Count each settle partition's runs and the runs that changed
    /// something it compares, for finding wasted work.
    pub fn with_settle_profile(mut self, enable: bool) -> Self {
        self.settle_profile = enable;
        self
    }

    pub fn settle_profile(&self) -> bool {
        self.settle_profile
    }

    /// Tell the frontend which state the host observes of the design, by
    /// the dead-store policy that guarantees it. With anything but
    /// [`celox_design::DeadStorePolicy::Off`], [`SirPass::NetInlining`]
    /// may take the combinational nets outside it out of the program.
    pub fn with_unobserved_nets(mut self, policy: celox_design::DeadStorePolicy) -> Self {
        self.unobserved_nets = policy;
        self
    }

    /// The policy given to [`Self::with_unobserved_nets`], or
    /// [`celox_design::DeadStorePolicy::Off`] with [`SirPass::NetInlining`]
    /// disabled.
    pub fn unobserved_nets(&self) -> celox_design::DeadStorePolicy {
        if self.is_enabled(SirPass::NetInlining) {
            self.unobserved_nets
        } else {
            celox_design::DeadStorePolicy::Off
        }
    }

    /// Show the host each blocking update of the objects at these
    /// hierarchical paths that a process makes, right after it is made: the
    /// build puts a value change point after each such write before any pass
    /// runs, and no pass moves a store across it.
    pub fn with_value_change_objects(mut self, paths: Vec<String>) -> Self {
        self.value_change_objects = paths;
        self
    }

    /// The paths given to [`Self::with_value_change_objects`].
    pub fn value_change_objects(&self) -> &[String] {
        &self.value_change_objects
    }

    /// Query whether a specific pass is active.
    pub fn is_enabled(&self, pass: SirPass) -> bool {
        if self.enabled.contains(&pass) {
            return true;
        }
        if self.disabled.contains(&pass) {
            return false;
        }
        self.opt_level.default_enabled(pass)
    }

    /// Returns true if any SIR transform is enabled: any pass other than
    /// the TailCallSplit, DerivedEdgeUnits, PartitionedSettle, NetInlining,
    /// SchedulerCallees and NextStateDag selectors.
    pub fn any_enabled(&self) -> bool {
        SirPass::ALL.iter().any(|&p| {
            !matches!(
                p,
                SirPass::TailCallSplit
                    | SirPass::DerivedEdgeUnits
                    | SirPass::PartitionedSettle
                    | SirPass::NetInlining
                    | SirPass::SchedulerCallees
                    | SirPass::NextStateDag
            ) && self.is_enabled(p)
        })
    }

    /// The base optimization level.
    pub fn opt_level(&self) -> OptLevel {
        self.opt_level
    }
}

#[derive(Debug, Clone)]
pub struct PassOptions {
    pub max_inflight_loads: usize,
    pub four_state: bool,
    pub optimize_options: OptimizeOptions,
    /// Preserve source array element boundaries for a backend layout that
    /// stores each element in its own naturally sized scalar slot.
    pub preserve_element_storage_layout: bool,
    /// Objects known to store only two-state values (zero mask plane) when
    /// `four_state` is true. `None` treats all `Load`s conservatively as
    /// potentially four-state.
    pub known_two_state_objects: Option<Arc<HashSet<crate::ir::AbsoluteAddr>>>,
}

impl Default for PassOptions {
    fn default() -> Self {
        Self {
            max_inflight_loads: 8,
            four_state: false,
            optimize_options: OptimizeOptions::default(),
            preserve_element_storage_layout: false,
            known_two_state_objects: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{OptLevel, OptimizeOptions, SirPass};
    use crate::HashSet;

    #[test]
    fn every_pass_name_round_trips_and_is_unique() {
        let names = SirPass::ALL
            .iter()
            .map(|&pass| {
                let name = pass.as_str();
                assert_eq!(SirPass::parse(name), Some(pass));
                name
            })
            .collect::<HashSet<_>>();

        assert_eq!(names.len(), SirPass::ALL.len());
    }

    #[test]
    fn o0_only_enables_the_backend_compatibility_selectors() {
        let options = OptimizeOptions::new(OptLevel::O0);
        for &pass in SirPass::ALL {
            assert_eq!(
                options.is_enabled(pass),
                matches!(pass, SirPass::TailCallSplit | SirPass::SchedulerCallees)
            );
        }
        assert!(!options.any_enabled());
    }

    #[test]
    fn explicit_overrides_take_precedence_over_the_level() {
        let options = OptimizeOptions::new(OptLevel::O0)
            .enable(SirPass::Gvn)
            .disable(SirPass::TailCallSplit);
        assert!(options.is_enabled(SirPass::Gvn));
        assert!(!options.is_enabled(SirPass::TailCallSplit));
        assert!(options.any_enabled());
    }

    #[test]
    fn selective_settling_is_an_o2_default_and_remains_overridable() {
        assert!(!OptimizeOptions::new(OptLevel::O0).is_enabled(SirPass::PartitionedSettle));
        assert!(!OptimizeOptions::new(OptLevel::O1).is_enabled(SirPass::PartitionedSettle));
        assert!(OptimizeOptions::new(OptLevel::O2).is_enabled(SirPass::PartitionedSettle));
        assert!(
            !OptimizeOptions::new(OptLevel::O2)
                .disable(SirPass::PartitionedSettle)
                .is_enabled(SirPass::PartitionedSettle)
        );
    }

    #[test]
    fn branchify_is_enabled_by_optimization_presets() {
        assert!(OptimizeOptions::new(OptLevel::O1).is_enabled(SirPass::BranchifyMux));
        assert!(OptimizeOptions::new(OptLevel::O2).is_enabled(SirPass::BranchifyMux));
        assert!(OptimizeOptions::all().is_enabled(SirPass::BranchifyMux));
    }

    #[test]
    fn control_flow_simplify_is_a_production_default() {
        assert!(OptimizeOptions::new(OptLevel::O1).is_enabled(SirPass::ControlFlowSimplify));
        assert!(OptimizeOptions::new(OptLevel::O2).is_enabled(SirPass::ControlFlowSimplify));
        assert!(!OptimizeOptions::new(OptLevel::O0).is_enabled(SirPass::ControlFlowSimplify));
    }

    #[test]
    fn masked_array_any_is_cli_addressable_and_a_production_default() {
        assert_eq!(
            SirPass::parse("masked_array_any"),
            Some(SirPass::MaskedArrayAny)
        );
        assert_eq!(SirPass::MaskedArrayAny.as_str(), "masked_array_any");
        assert!(OptimizeOptions::new(OptLevel::O1).is_enabled(SirPass::MaskedArrayAny));
        assert!(OptimizeOptions::new(OptLevel::O2).is_enabled(SirPass::MaskedArrayAny));
        assert!(!OptimizeOptions::new(OptLevel::O0).is_enabled(SirPass::MaskedArrayAny));
    }

    #[test]
    fn circular_priority_is_cli_addressable_and_a_production_default() {
        assert_eq!(
            SirPass::parse("circular_priority"),
            Some(SirPass::CircularPriority)
        );
        assert_eq!(SirPass::CircularPriority.as_str(), "circular_priority");
        assert!(OptimizeOptions::new(OptLevel::O1).is_enabled(SirPass::CircularPriority));
        assert!(OptimizeOptions::new(OptLevel::O2).is_enabled(SirPass::CircularPriority));
        assert!(!OptimizeOptions::new(OptLevel::O0).is_enabled(SirPass::CircularPriority));
    }

    #[test]
    fn indexed_store_recovery_is_cli_addressable_and_a_production_default() {
        assert_eq!(
            SirPass::parse("indexed_store_recovery"),
            Some(SirPass::IndexedStoreRecovery)
        );
        assert_eq!(
            SirPass::IndexedStoreRecovery.as_str(),
            "indexed_store_recovery"
        );
        assert!(OptimizeOptions::new(OptLevel::O1).is_enabled(SirPass::IndexedStoreRecovery));
        assert!(OptimizeOptions::new(OptLevel::O2).is_enabled(SirPass::IndexedStoreRecovery));
        assert!(!OptimizeOptions::new(OptLevel::O0).is_enabled(SirPass::IndexedStoreRecovery));
        assert!(
            !OptimizeOptions::new(OptLevel::O2)
                .disable(SirPass::IndexedStoreRecovery)
                .is_enabled(SirPass::IndexedStoreRecovery)
        );
    }
}
