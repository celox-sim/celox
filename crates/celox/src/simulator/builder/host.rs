use super::super::Simulator;
use super::*;
#[cfg(feature = "cranelift")]
use crate::backend::JitBackend;
use crate::ir::LaidOutProgram;

pub use celox_design::DeadStorePolicy;

mod bit_pack;
mod build;
mod native_compilation;
mod options;
mod simulation;
#[cfg(test)]
mod tests;
mod word_pack;
pub use native_compilation::*;
pub use options::*;

/// A fluent builder for configuring and initializing a [`Simulator`] or
/// [`Simulation`](crate::Simulation).
///
/// Use [`Simulator::builder()`] or [`Simulation::builder()`](crate::Simulation::builder)
/// to obtain the appropriate variant. Both share the same configuration methods;
/// their build methods return the corresponding simulator or timed simulation.
pub struct SimulatorBuilder<'a, Target = Simulator> {
    sources: Vec<(&'a str, &'a Path)>,
    sv_sources: Vec<(&'a str, &'a Path)>,
    preprocessed_sv: Option<crate::PreprocessedSv>,
    sv_preprocess: Option<crate::SvPreprocessOptions>,
    top: &'a str,
    ignored_loops: Vec<(
        (Vec<(String, usize)>, Vec<String>),
        (Vec<(String, usize)>, Vec<String>),
    )>,
    true_loops: Vec<(
        (Vec<(String, usize)>, Vec<String>),
        (Vec<(String, usize)>, Vec<String>),
        usize,
    )>,
    options: SimulatorOptions,
    vcd_path: Option<(std::path::PathBuf, crate::WaveformFormat)>,
    metadata: Option<Metadata>,
    clock_type: Option<ClockType>,
    reset_type: Option<ResetType>,
    param_overrides: Vec<(String, u64)>,
    sv_param_literals: Vec<(String, String)>,
    live_signals: Vec<(Vec<(String, usize)>, Vec<String>)>,
    injected_components: crate::InjectedComponents,
    frontend_artifact: Option<celox_frontend_sdk::FrontendArtifact>,
    native_file_calls: bool,
    /// Whether the build keeps the value change points of
    /// [`Self::value_change_signals`]: not one that starts interpreted,
    /// whose units have no host context until compiled.
    value_change_points: bool,
    _marker: std::marker::PhantomData<Target>,
}

/// Configuration methods shared by all builder variants.
impl<'a, Target> SimulatorBuilder<'a, Target> {
    /// Returns the source files passed to this builder.
    pub fn sources(&self) -> &[(&'a str, &'a Path)] {
        &self.sources
    }

    /// Returns the SystemVerilog source files passed to this builder.
    pub fn sv_sources(&self) -> &[(&'a str, &'a Path)] {
        &self.sv_sources
    }

    /// Replace the builder's SystemVerilog source set.
    pub fn with_sv_sources(mut self, sources: Vec<(&'a str, &'a Path)>) -> Self {
        self.sv_sources = sources;
        self.preprocessed_sv = None;
        self
    }

    /// Replace the builder's Veryl sources with SystemVerilog sources,
    /// keeping its configuration.
    pub fn into_sv_sources(mut self, sources: Vec<(&'a str, &'a Path)>) -> Self {
        self.sources.clear();
        self.sv_sources = sources;
        self.preprocessed_sv = None;
        self
    }

    /// Replace the builder's SystemVerilog sources with already-preprocessed
    /// compilation units from [`crate::preprocess_sv_sources`], keeping its
    /// configuration and avoiding a second preprocessing pass.
    pub fn with_preprocessed_sv(mut self, preprocessed: crate::PreprocessedSv) -> Self {
        self.sv_sources.clear();
        self.preprocessed_sv = Some(preprocessed);
        self
    }

    /// Replace the builder's Veryl sources with already-preprocessed
    /// SystemVerilog compilation units, keeping its configuration.
    pub fn into_preprocessed_sv(mut self, preprocessed: crate::PreprocessedSv) -> Self {
        self.sources.clear();
        self.sv_sources.clear();
        self.preprocessed_sv = Some(preprocessed);
        self
    }

    /// Append a SystemVerilog include search directory (`-I`).
    ///
    /// When any preprocessing option is configured on the builder, raw SV
    /// sources are preprocessed once into token units before parsing.
    pub fn sv_include_dir(mut self, path: impl Into<PathBuf>) -> Self {
        let options = self.sv_preprocess.take().unwrap_or_default();
        self.sv_preprocess = Some(options.include_dir(path));
        self
    }

    /// Append SystemVerilog include search directories (`-I`), in order.
    pub fn sv_include_dirs(mut self, paths: impl IntoIterator<Item = impl Into<PathBuf>>) -> Self {
        let options = self.sv_preprocess.take().unwrap_or_default();
        self.sv_preprocess = Some(options.include_dirs(paths));
        self
    }

    /// Define a SystemVerilog command-line macro (`-D NAME` or `-D NAME=VALUE`).
    /// When `value` is `None`, the macro expands to `1`.
    pub fn sv_define(mut self, name: impl Into<String>, value: Option<impl Into<String>>) -> Self {
        let options = self.sv_preprocess.take().unwrap_or_default();
        self.sv_preprocess = Some(options.define(name, value));
        self
    }

    /// Define a SystemVerilog command-line macro with no explicit value
    /// (expands to `1`).
    pub fn sv_define_flag(mut self, name: impl Into<String>) -> Self {
        let options = self.sv_preprocess.take().unwrap_or_default();
        self.sv_preprocess = Some(options.define_flag(name));
        self
    }

    /// Select the encoding policy used when reading included SystemVerilog
    /// header files during preprocessing.
    pub fn sv_source_encoding(mut self, encoding: crate::SvSourceEncoding) -> Self {
        let options = self.sv_preprocess.take().unwrap_or_default();
        self.sv_preprocess = Some(options.source_encoding(encoding));
        self
    }

    /// Control whether raw SystemVerilog sources share one compilation unit
    /// (`true`, the default) or each file is preprocessed independently.
    pub fn sv_single_unit(mut self, single_unit: bool) -> Self {
        let options = self.sv_preprocess.take().unwrap_or_default();
        self.sv_preprocess = Some(options.single_unit(single_unit));
        self
    }

    /// Configure SystemVerilog preprocessing from a complete
    /// [`crate::SvPreprocessOptions`].
    pub fn sv_preprocess(mut self, options: crate::SvPreprocessOptions) -> Self {
        self.sv_preprocess = Some(options);
        self
    }

    pub(super) fn has_sv_sources(&self) -> bool {
        !self.sv_sources.is_empty()
            || self
                .preprocessed_sv
                .as_ref()
                .is_some_and(|preprocessed| !preprocessed.is_empty())
    }

    /// Resolve raw or pre-preprocessed SystemVerilog sources into a single-pass
    /// preprocessed handle (when preprocessing is configured or already done)
    /// and any preprocessor warnings.
    pub(super) fn resolve_sv_input(
        &self,
    ) -> Result<(Option<crate::PreprocessedSv>, Vec<CompilationWarning>), SimulatorError> {
        if self.preprocessed_sv.is_some() && self.sv_preprocess.is_some() {
            return Err(crate::CodegenError::message(
                "sv_preprocess options cannot be combined with already-preprocessed SV sources",
            )
            .into());
        }
        if let Some(preprocessed) = &self.preprocessed_sv {
            let warnings = sv_compilation_warnings(preprocessed.warnings().to_vec());
            return Ok((Some(preprocessed.clone()), warnings));
        }
        if let Some(options) = &self.sv_preprocess
            && !self.sv_sources.is_empty()
        {
            let preprocessed = crate::preprocess_sv_sources(&self.sv_sources, options)?;
            let warnings = sv_compilation_warnings(preprocessed.warnings().to_vec());
            return Ok((Some(preprocessed), warnings));
        }
        Ok((None, Vec::new()))
    }

    /// Returns the top module name.
    pub fn top(&self) -> &str {
        if !self.sources.is_empty() {
            self.top
        } else {
            self.frontend_artifact
                .as_ref()
                .map_or(self.top, celox_frontend_sdk::FrontendArtifact::module_name)
        }
    }

    /// Returns whether four-state simulation is enabled for this builder.
    pub fn four_state_enabled(&self) -> bool {
        self.options.four_state
    }

    /// Supply project metadata (clock/reset settings, etc.) instead of defaults.
    pub fn with_metadata(mut self, metadata: Metadata) -> Self {
        self.metadata = Some(metadata);
        self
    }

    /// Override the clock type (posedge/negedge) from metadata or defaults.
    pub fn clock_type(mut self, clock_type: ClockType) -> Self {
        self.clock_type = Some(clock_type);
        self
    }

    /// Override the reset type (async_high/async_low/sync_high/sync_low) from metadata or defaults.
    pub fn reset_type(mut self, reset_type: ResetType) -> Self {
        self.reset_type = Some(reset_type);
        self
    }

    /// Override a top-level module parameter value.
    pub fn param(mut self, name: &str, value: u64) -> Self {
        self.sv_param_literals.retain(|(key, _)| key != name);
        self.param_overrides.push((name.to_string(), value));
        self
    }

    /// Override a pure SV top parameter with a literal, such as `-8`,
    /// `8'hff`, `'1`, or `"XILINX"`. The literal's width and signedness
    /// are preserved. Invalid literals are reported when building.
    pub fn param_literal(mut self, name: &str, literal: &str) -> Self {
        self.param_overrides.retain(|(key, _)| key != name);
        self.sv_param_literals.retain(|(key, _)| key != name);
        self.sv_param_literals
            .push((name.to_string(), literal.to_string()));
        self
    }

    /// Make in-process component implementations available as `$comp::<name>`.
    pub fn with_injected_components(mut self, components: crate::InjectedComponents) -> Self {
        self.injected_components = components;
        self
    }

    /// Enable VCD dumping to the specified file.
    pub fn vcd<P: AsRef<std::path::Path>>(mut self, path: P) -> Self {
        self.vcd_path = Some((path.as_ref().to_path_buf(), crate::WaveformFormat::Vcd));
        self
    }

    /// Enable FST dumping to the specified file. FST is the compressed
    /// binary waveform format read natively by GTKWave and Surfer; it
    /// records the same signals and timestamps as [`Self::vcd`].
    pub fn fst<P: AsRef<std::path::Path>>(mut self, path: P) -> Self {
        self.vcd_path = Some((path.as_ref().to_path_buf(), crate::WaveformFormat::Fst));
        self
    }

    /// Exclude unpacked arrays with more than `max_elements` elements from
    /// waveform dumps (VCD, FST, and `$dumpvars`).
    ///
    /// By default (`None`) every dumpable array is recorded. Passing `Some(0)`
    /// excludes all unpacked arrays while keeping scalar and packed variables.
    pub fn trace_max_array(mut self, max_elements: Option<usize>) -> Self {
        self.options.trace_max_array = max_elements;
        self
    }

    /// Enable 4-state (0, 1, X, Z) simulation mode.
    /// Generate the trigger stores a timed [`crate::Simulation`] relies on.
    #[cfg(test)]
    pub(crate) fn emit_triggers(mut self) -> Self {
        self.options.emit_triggers = true;
        self
    }

    /// Append the generated derived-edge units of every event and record
    /// them in `sink`.
    #[cfg(all(test, feature = "cranelift"))]
    pub(crate) fn derived_edge_units(mut self, sink: crate::derived_edge::TestEdgeUnits) -> Self {
        self.options.derived_edge_units = Some(sink);
        self
    }

    /// Rewrite the optimized SIR with `transform` before layout.
    #[cfg(test)]
    pub(crate) fn transform_sir(mut self, transform: fn(&mut crate::ir::SirProgram)) -> Self {
        self.options.sir_transform = Some(transform);
        self
    }

    /// Supply the host filesystem for runtime file tasks. The factory is
    /// invoked before declaration initialization for each simulator.
    /// Snapshot behavior is defined by the returned [`crate::FileSystem`].
    pub fn file_system(
        mut self,
        factory: impl Fn() -> Box<dyn celox_runtime::file_io_backend::FileSystem>
        + Send
        + Sync
        + 'static,
    ) -> Self {
        self.options.file_system = celox_runtime::file_io_backend::FileSystemFactory::new(factory);
        self
    }

    /// Set the ordered arguments for Veryl `$tb::runtime_args`, components,
    /// and SystemVerilog `$test$plusargs` and `$value$plusargs`. A leading
    /// `+` is optional. Veryl uses the last argument with the requested name.
    /// SystemVerilog queries require a timed procedural process, such as an
    /// `initial` block executed by [`crate::Simulation`]. Value queries
    /// support integral conversions and `%s` into packed integral targets;
    /// real conversions and dynamic strings are unsupported.
    pub fn plusargs(mut self, arguments: impl IntoIterator<Item = impl Into<String>>) -> Self {
        self.options.plusargs = arguments.into_iter().map(Into::into).collect();
        self
    }

    /// Simulate the SystemVerilog top-level modules `tops` together, each as
    /// an instance of its own name under `$root` (IEEE 1800-2023 23.3.1), as
    /// a testbench's `hdl_top` and `hvl_top`; this replaces the builder's
    /// top. [`celox_frontend_sv::top_level_modules`] lists the modules no
    /// source instantiates. With several tops, names and `%m` paths start
    /// at a top (`hdl_top.dut`), and signals are reached through it, as
    /// [`crate::Simulator::child_signal`] does. One top is the same as
    /// naming it as the builder's top.
    pub fn tops(mut self, tops: impl IntoIterator<Item = impl Into<String>>) -> Self {
        self.options.top_level_modules = tops.into_iter().map(Into::into).collect();
        self
    }

    pub fn four_state(mut self, enable: bool) -> Self {
        self.options.four_state = enable;
        self
    }

    /// Allow incomplete assignments and retained values in `always_comb`.
    ///
    /// Inferred latches compile with a warning by default; this option
    /// silences that diagnostic when it has no explicit level. When
    /// enabled, inferred latches retain their value while closed and
    /// follow their inputs while open. Explicit SystemVerilog
    /// `always_latch` and ordinary `always @*` processes do not require
    /// this option.
    pub fn allow_inferred_latches(mut self, enable: bool) -> Self {
        self.options.allow_inferred_latches = enable;
        self
    }

    /// Allow function effects in `always_ff` and function outputs in port
    /// connections.
    ///
    /// This opts into Celox-specific lowering for constructs rejected by
    /// Veryl's SystemVerilog compatibility checks. It is primarily useful
    /// for semantic regression tests.
    pub fn allow_always_ff_function_effects(mut self, enable: bool) -> Self {
        self.options.allow_always_ff_function_effects = enable;
        self
    }

    /// Enable native-image support for foreign force/release operations.
    ///
    /// This emits extra combinational entry points, so ordinary simulator
    /// builds leave it disabled. Enabling it forces SIR O0 at build time so
    /// every store boundary needed to reapply a force remains intact.
    pub fn native_force_support(mut self, enable: bool) -> Self {
        self.options.native_force_support = enable;
        self.enforce_native_force_optimizer();
        self.declare_unobserved_nets();
        self
    }

    /// Generate the compiled scheduler so that a slot observer that
    /// watches every update ([`crate::SlotObserver::observes_updates`]),
    /// such as VPI value change callbacks, sees each of them inside
    /// compiled slots. Without it, such an observer's slots run in the
    /// reference loop. The points cost a test of the observer flag each
    /// and keep combinational settles from being deferred.
    pub fn observable_updates(mut self, enable: bool) -> Self {
        self.options.observable_updates = enable;
        self
    }

    /// Show a slot observer that watches every update each blocking
    /// update a process makes of the signals at these hierarchical paths,
    /// right after it is made, as VPI value change callbacks see them
    /// (IEEE 1800-2023 38.36.1). Other updates of them are shown when the
    /// unit that makes them ends. Only processes that write such a signal
    /// change, and only around those writes. Needs the native backend
    /// and [`Self::observable_updates`]; elsewhere, and in a tiered
    /// build, whose interpreted tier has no host context in its units,
    /// the points are dropped.
    pub fn value_change_signals<S: Into<String>>(
        mut self,
        paths: impl IntoIterator<Item = S>,
    ) -> Self {
        self.options.optimize_options = self
            .options
            .optimize_options
            .clone()
            .with_value_change_objects(paths.into_iter().map(Into::into).collect());
        self
    }

    /// The paths given to [`Self::value_change_signals`], which a new
    /// optimizer profile keeps.
    fn watched_objects(&self) -> Vec<String> {
        self.options
            .optimize_options
            .value_change_objects()
            .to_vec()
    }

    fn enforce_native_force_optimizer(&mut self) {
        if !self.options.native_force_support {
            return;
        }
        let diagnostics = self.options.optimize_options.diagnostics.clone();
        let watched = self.watched_objects();
        self.options.optimize_options =
            crate::optimizer::OptimizeOptions::none().with_value_change_objects(watched);
        self.options.optimize_options.diagnostics = diagnostics;
        self.options.dead_store_policy = DeadStorePolicy::Off;
    }

    /// Tell the frontend which state the host observes, so it can take
    /// the other combinational nets out of the program
    /// ([`crate::SirPass::NetInlining`]). The dead-store policy names
    /// that state, unless something else selects signals by name or at
    /// run time: a waveform, a live or forced signal, a watched object.
    fn declare_unobserved_nets(&mut self) {
        let named = self.vcd_path.is_some()
            || !self.live_signals.is_empty()
            || !self.options.signal_access.live_signals.is_empty()
            || !self.options.signal_access.force_signals.is_empty()
            || !self
                .options
                .optimize_options
                .value_change_objects()
                .is_empty();
        let policy = if named {
            DeadStorePolicy::Off
        } else {
            self.options.dead_store_policy
        };
        self.options.optimize_options = self
            .options
            .optimize_options
            .clone()
            .with_unobserved_nets(policy);
    }

    /// Set the overall optimization level. Sets defaults for SIR passes,
    /// Cranelift options, and DSE policy. Per-pass overrides can be applied after.
    pub fn opt_level(mut self, level: crate::optimizer::OptLevel) -> Self {
        let lanes = self.options.optimize_options.parallel_lanes();
        let partition = self.options.optimize_options.parallel_partition();
        let settle = self.options.optimize_options.settle_partition();
        let watched = self.watched_objects();
        let compile_threads = self.options.optimize_options.requested_compile_threads();
        self.options.optimize_options = crate::optimizer::OptimizeOptions::new(level)
            .with_parallel_lanes(lanes)
            .with_parallel_partition(partition)
            .with_settle_partition(settle)
            .with_value_change_objects(watched);
        if let Some(threads) = compile_threads {
            self.options.optimize_options.set_compile_threads(threads);
        }
        self.options.cranelift_options = crate::backend::CraneliftOptions::for_speed_optimization(
            level != crate::optimizer::OptLevel::O0,
        );
        self.options.dead_store_policy = match level {
            crate::optimizer::OptLevel::O2 => DeadStorePolicy::PreserveTopPorts,
            _ => DeadStorePolicy::Off,
        };
        self
    }

    /// Enable a specific SIR pass, overriding the OptLevel default.
    pub fn enable_pass(mut self, pass: crate::optimizer::SirPass) -> Self {
        if pass == crate::optimizer::SirPass::TailCallSplit {
            self.options.cranelift_options.tail_call_split = true;
        }
        self.options.optimize_options = self.options.optimize_options.enable(pass);
        self
    }

    /// Disable a specific SIR pass, overriding the OptLevel default.
    pub fn disable_pass(mut self, pass: crate::optimizer::SirPass) -> Self {
        if pass == crate::optimizer::SirPass::TailCallSplit {
            self.options.cranelift_options.tail_call_split = false;
        }
        self.options.optimize_options = self.options.optimize_options.disable(pass);
        self
    }

    /// Enable or disable all SIRT optimization passes at once.
    /// Shorthand: `true` → `OptLevel::O1`, `false` → `OptLevel::O0`.
    pub fn optimize(mut self, enable: bool) -> Self {
        let lanes = self.options.optimize_options.parallel_lanes();
        let partition = self.options.optimize_options.parallel_partition();
        let settle = self.options.optimize_options.settle_partition();
        let watched = self.watched_objects();
        let compile_threads = self.options.optimize_options.requested_compile_threads();
        self.options.optimize_options = if enable {
            crate::optimizer::OptimizeOptions::all()
        } else {
            crate::optimizer::OptimizeOptions::none()
        }
        .with_parallel_lanes(lanes)
        .with_parallel_partition(partition)
        .with_settle_partition(settle)
        .with_value_change_objects(watched);
        if let Some(threads) = compile_threads {
            self.options.optimize_options.set_compile_threads(threads);
        }
        self
    }

    /// Select the loop that runs time slots. A test option:
    /// For timed simulations, [`crate::SchedulerMode::Differential`]
    /// checks every step against a shadow simulation. Veryl TB execution
    /// uses this option to select compiled or reference clock batches.
    #[doc(hidden)]
    pub fn scheduler_mode(mut self, mode: crate::SchedulerMode) -> Self {
        self.options.scheduler = mode;
        self
    }

    /// Set per-pass optimizer flags directly.
    pub fn optimize_options(mut self, options: crate::optimizer::OptimizeOptions) -> Self {
        self.options.cranelift_options.tail_call_split =
            options.is_enabled(crate::optimizer::SirPass::TailCallSplit);
        // A thread count or partition mode requested separately survives
        // an options reset.
        let lanes = if options.parallel_lanes() > 1 {
            options.parallel_lanes()
        } else {
            self.options.optimize_options.parallel_lanes()
        };
        let partition = if options.parallel_partition() == crate::ParallelPartition::Always {
            crate::ParallelPartition::Always
        } else {
            self.options.optimize_options.parallel_partition()
        };
        let settle = if options.settle_partition() == crate::SettlePartition::Always {
            crate::SettlePartition::Always
        } else {
            self.options.optimize_options.settle_partition()
        };
        let watched = if options.value_change_objects().is_empty() {
            self.watched_objects()
        } else {
            options.value_change_objects().to_vec()
        };
        let compile_threads = options
            .requested_compile_threads()
            .or_else(|| self.options.optimize_options.requested_compile_threads());
        self.options.optimize_options = options
            .with_parallel_lanes(lanes)
            .with_parallel_partition(partition)
            .with_settle_partition(settle)
            .with_value_change_objects(watched);
        if let Some(threads) = compile_threads {
            self.options.optimize_options.set_compile_threads(threads);
        }
        self
    }

    /// Evaluate the design on up to `threads` worker threads, the calling
    /// thread included.
    ///
    /// Compilation partitions the combinational settle and the sequential
    /// update of each clock event into one lane per thread, using the
    /// scheduler's dependency graph. Every state object written by a lane
    /// lives in that lane's own memory segment. A phase whose estimated
    /// speedup is too small keeps its sequential kernel, and so does every
    /// phase on backends without parallel execution. `1` (the default)
    /// compiles only the sequential kernels. Native force support keeps
    /// sequential execution.
    pub fn threads(mut self, threads: usize) -> Self {
        let lanes = if self.options.native_force_support {
            1
        } else {
            u32::try_from(threads)
                .unwrap_or(u32::MAX)
                .clamp(1, crate::MAX_SIMULATION_THREADS)
        };
        self.options.optimize_options.set_parallel_lanes(lanes);
        self
    }

    /// Compile with at most `threads` host threads (at least one). The
    /// SystemVerilog frontend lowers independent modules on them, the SIR
    /// optimizer optimizes independent units on them, and native code
    /// generation compiles independent units on as many as its memory
    /// budget allows. One compiles on the calling thread only. The
    /// compiled program is the same for every count; these are not the
    /// simulation threads of [`Self::threads`]. The default is the
    /// available parallelism of the host.
    pub fn compile_threads(mut self, threads: usize) -> Self {
        self.options.optimize_options.set_compile_threads(threads);
        self
    }

    /// Choose how [`Self::threads`] decides which phases to partition.
    ///
    /// The default partitions a phase only when its estimated speedup
    /// outweighs lane synchronization. [`crate::ParallelPartition::Always`]
    /// partitions every phase with independent work; it exists for
    /// testing and measurement.
    pub fn parallel_partition(mut self, partition: crate::ParallelPartition) -> Self {
        self.options.optimize_options = self
            .options
            .optimize_options
            .clone()
            .with_parallel_partition(partition);
        self
    }

    /// Debug cross-check of a partitioned settle: the native and
    /// Cranelift backends run each settle a second time from the same
    /// state with every partition flagged, and panic at the first state
    /// byte the two runs leave differently. Slow; for testing the
    /// partitioning. Effects of the partitions that run in both passes,
    /// such as runtime events, happen twice.
    pub fn settle_check(mut self, enable: bool) -> Self {
        self.options.settle_check = enable;
        self
    }

    /// Count the activations of the compiled scheduler of a native build:
    /// its slots, each host clock's due slots and edges, each kernel's runs,
    /// each domain judgment and how often it found no edge, each domain's
    /// units, each request of the settle by what requested it, and the
    /// settle's runs and skips. Read the counts with `activation_profile`
    /// on the simulation. The counters cost a few instructions each where
    /// they count; compare totals with a build without them.
    pub fn activation_profile(mut self, enable: bool) -> Self {
        self.options.activation_profile = enable;
        self
    }

    /// Count the work of a partitioned settle: each partition's runs,
    /// the runs that changed something it compares, and the settles.
    /// The counters live at the end of the settle's flags; read them
    /// with `settle_profile` on the simulation. A run changing nothing
    /// is work the settle could have skipped.
    pub fn settle_profile(mut self, enable: bool) -> Self {
        self.options.optimize_options = self
            .options
            .optimize_options
            .clone()
            .with_settle_profile(enable);
        self
    }

    /// Enable offline AOT PGO instrumentation (`--pgo-profile-generate`) for
    /// native compilation. After running a training simulation, call
    /// `pgo_profile()` to extract the collected [`crate::NativePgoProfile`].
    pub fn pgo_profile_generate(mut self, enable: bool) -> Self {
        if enable {
            self.options.native_pgo = crate::NativePgoMode::Generate;
        } else if matches!(self.options.native_pgo, crate::NativePgoMode::Generate) {
            self.options.native_pgo = crate::NativePgoMode::Auto;
        }
        self
    }

    /// Supply an offline AOT PGO profile (`--pgo-profile-use`) to guide native
    /// register allocation, MIR PGO passes, and whole-image hot/cold function
    /// placement at compile time.
    pub fn pgo_profile_use(mut self, profile: std::sync::Arc<crate::NativePgoProfile>) -> Self {
        self.options.native_pgo = crate::NativePgoMode::Use(profile);
        self
    }

    /// Set the offline AOT PGO mode for native compilation explicitly.
    pub fn native_pgo_mode(mut self, mode: crate::NativePgoMode) -> Self {
        self.options.native_pgo = mode;
        self
    }

    /// Cut the combinational settle into partitions that run only when
    /// state they read changed ([`crate::SirPass::PartitionedSettle`]).
    ///
    /// [`crate::SettlePartition::Estimated`] partitions a large settle of
    /// a design with several clock events;
    /// [`crate::SettlePartition::Always`] partitions every settle it can,
    /// for testing.
    pub fn settle_partition(mut self, partition: crate::SettlePartition) -> Self {
        self.options.optimize_options = self
            .options
            .optimize_options
            .clone()
            .enable(crate::optimizer::SirPass::PartitionedSettle)
            .with_settle_partition(partition);
        self
    }

    #[cfg(any(
        target_arch = "x86_64",
        feature = "arm64-codegen",
        target_arch = "aarch64"
    ))]
    pub fn x86_slp(mut self, enable: bool) -> Self {
        self.options.x86_options.slp = enable;
        self
    }

    #[cfg(not(any(
        target_arch = "x86_64",
        feature = "arm64-codegen",
        target_arch = "aarch64"
    )))]
    pub fn x86_slp(self, enable: bool) -> Self {
        let _ = enable;
        self
    }

    /// Compile native code with the baseline pipeline that tiered
    /// execution uses for its first native image: lighter MIR
    /// optimization and the linear register allocator.
    #[cfg(any(
        target_arch = "x86_64",
        feature = "arm64-codegen",
        target_arch = "aarch64"
    ))]
    pub fn x86_baseline(mut self, enable: bool) -> Self {
        self.options.x86_options.baseline = enable;
        self
    }

    #[cfg(not(any(
        target_arch = "x86_64",
        feature = "arm64-codegen",
        target_arch = "aarch64"
    )))]
    pub fn x86_baseline(self, enable: bool) -> Self {
        let _ = enable;
        self
    }

    /// Select the target CPU ISA profile for native code generation.
    ///
    /// Use [`crate::NativeTargetCpu::Portable`] or
    /// [`crate::NativeTargetCpu::X86_64V3`] when sharing compiled native images
    /// or build-cache entries across heterogeneous CI runner pools.
    #[cfg(any(
        target_arch = "x86_64",
        feature = "arm64-codegen",
        target_arch = "aarch64"
    ))]
    pub fn target_cpu(mut self, cpu: crate::NativeTargetCpu) -> Self {
        self.options.x86_options.target_cpu = cpu;
        self
    }

    #[cfg(not(any(
        target_arch = "x86_64",
        feature = "arm64-codegen",
        target_arch = "aarch64"
    )))]
    pub fn target_cpu(self, cpu: crate::NativeTargetCpu) -> Self {
        let _ = cpu;
        self
    }

    /// Set fine-grained Cranelift backend options.
    pub fn cranelift_options(mut self, options: crate::backend::CraneliftOptions) -> Self {
        self.options.cranelift_options = options;
        self
    }

    /// Set the register allocator algorithm.
    pub fn regalloc_algorithm(mut self, algo: crate::backend::RegallocAlgorithm) -> Self {
        self.options.cranelift_options.regalloc_algorithm = algo;
        self
    }

    /// Enable or disable alias analysis in the Cranelift egraph pass.
    pub fn enable_alias_analysis(mut self, enable: bool) -> Self {
        self.options.cranelift_options.enable_alias_analysis = enable;
        self
    }

    /// Enable or disable the Cranelift IR verifier.
    pub fn enable_verifier(mut self, enable: bool) -> Self {
        self.options.cranelift_options.enable_verifier = enable;
        self
    }

    /// Link a model prepared by [`crate::DpiSources::prepare`]. Each
    /// builder gets a fresh instance, including its own callback scopes.
    /// A native instance disables differential scheduler checks because
    /// the shadow cannot restore C globals or suspended callback frames.
    /// [`crate::Simulation::scheduler_stats`] reports the reason in `unchecked`.
    ///
    /// # Safety
    ///
    /// This loads the supplied native code and runs its initializers.
    /// The sources supplied to the builder must be the prepared SV sources
    /// (or their compiled image). All C functions must match their DPI-C
    /// prototypes. Calls to `svPutPartSelectLogic` must use the model's
    /// [`crate::DpiLogicPartSelectAbi`].
    /// On Linux without glibc, use a separate process for
    /// each simulation using the same precompiled callback library, since
    /// the loader can reuse its callback bindings. Run and drop the
    /// simulation on the same host thread while a C task is suspended.
    pub unsafe fn dpi_sources(
        mut self,
        model: &crate::DpiSources,
    ) -> Result<Self, crate::DpiError> {
        // SAFETY: the caller vouches for the model and its bindings.
        unsafe { self.options.dpi.add_sources(model)? };
        Ok(self)
    }

    /// Link DPI-C imports directly to C functions in a shared library.
    ///
    /// This method does not install the runtime for tasks or callbacks.
    /// On Linux, pass libraries that use `svGetScope` or call exported SV
    /// code to [`crate::DpiSources::prepare`] and link the prepared model
    /// with [`Self::dpi_sources`].
    ///
    /// Libraries are searched in the order they are added, after the
    /// functions registered with [`Self::dpi_function`]. A library stays
    /// loaded for the rest of the process. Signatures with floating-point
    /// parameters or results, or more than 16 parameters, use the host C
    /// compiler (`cc` or MSVC `cl`) to build ABI adapters at link time.
    ///
    /// # Safety
    ///
    /// Loading the library runs its initializers. Every C function a
    /// DPI-C import is linked to must have the signature that import
    /// declares (IEEE 1800-2023 35.5.6). Celox's `svPutPartSelectLogic`
    /// takes a pointer here. For the by-value signature, use
    /// [`crate::DpiSources::prepare_with_logic_part_select_abi`] and
    /// [`Self::dpi_sources`].
    pub unsafe fn dpi_library(mut self, path: impl Into<std::path::PathBuf>) -> Self {
        self.options.dpi.add_library(path.into());
        self
    }

    /// Link the DPI-C import whose C name is `name` to `function`.
    ///
    /// Registering `name` again replaces the earlier function. The host C
    /// compiler requirements of [`Self::dpi_library`] apply here too.
    ///
    /// # Safety
    ///
    /// `function` must be a C function with the signature its DPI-C
    /// import declares (IEEE 1800-2023 35.5.6), and must stay valid while
    /// any simulator built from this builder exists.
    pub unsafe fn dpi_function(mut self, name: impl Into<String>, function: *const ()) -> Self {
        self.options
            .dpi
            .add_function(name.into(), function as usize);
        self
    }

    /// Build a design whose DPI-C imports no registered function or library
    /// provides, for an elaboration that never runs it.
    ///
    /// Each call of such an import is a run-time error naming the import,
    /// which says it was elaborated without its C body; no C function is
    /// called. Without this, which is the
    /// default, an import nothing provides fails the build with a `Dpi`
    /// error. Only a caller that elaborates a design to check it, as the
    /// elaboration mode of a conformance runner does without linking C code,
    /// should allow it.
    pub fn allow_unlinked_dpi_for_elaboration(mut self) -> Self {
        self.options.dpi.allow_unlinked();
        self
    }

    /// Set the dead store elimination policy.
    pub fn dead_store_policy(mut self, policy: DeadStorePolicy) -> Self {
        self.options.dead_store_policy = policy;
        self
    }

    /// Set when the tiered backend adopts background-compiled code.
    pub fn tier_promotion(mut self, policy: TierPromotion) -> Self {
        self.options.tier_promotion = policy;
        self
    }

    /// Start tiered execution on the direct interpreter and compile hot
    /// RTL on its live image, or select whole-image tiered compilation with
    /// `false`. On eligible timed designs, the worker compiles the scheduler
    /// and its kernels together. Unsupported configurations retain whole-image
    /// tiering.
    pub fn direct_jit(mut self, enabled: bool) -> Self {
        self.options.direct_jit = enabled;
        self
    }

    /// Declare hierarchical observation and native force targets.
    /// This preserves the requested optimization level. Force targets currently
    /// require a pure SystemVerilog design and the native backend.
    pub fn signal_access(mut self, options: crate::SignalAccessOptions) -> Self {
        self.options.signal_access = options;
        self
    }

    /// Mark a signal as externally observable (live) for dead store elimination.
    pub fn live_signal(
        mut self,
        instance_path: Vec<(String, usize)>,
        var_path: Vec<String>,
    ) -> Self {
        self.live_signals.push((instance_path, var_path));
        self
    }

    /// Configure compilation tracing options.
    pub fn trace(mut self, trace: crate::debug::TraceOptions) -> Self {
        self.options.trace = trace;
        self
    }

    /// Use legacy zero results for all empty SV array reductions.
    /// By default product returns one and bitwise AND returns all ones.
    pub fn legacy_empty_reductions(mut self, enable: bool) -> Self {
        self.options.legacy_empty_reductions = enable;
        self
    }

    /// Set default SV timing and contribute its precision to the scheduler.
    /// Explicit source time declarations retain their units and rounding.
    pub fn sv_timescale(mut self, timescale: Option<crate::SvTimescale>) -> Self {
        self.options.sv_timescale = timescale;
        self
    }

    /// Override recoverable compilation diagnostic severities.
    ///
    /// The strict and shared-temporary settings are kept, whichever
    /// order the setters are called in: this replaces the per-code
    /// overrides only. Use [`strict`](Self::strict) and
    /// [`shared_always_temporary`](Self::shared_always_temporary) to
    /// change those themselves.
    pub fn diagnostic_policy(mut self, policy: crate::DiagnosticPolicy) -> Self {
        let strict = self.options.diagnostic_policy.strict || policy.strict;
        let shared = self.options.diagnostic_policy.shared_always_temporary
            || policy.shared_always_temporary;
        self.options.diagnostic_policy = policy.strict(strict).with_shared_always_temporary(shared);
        self
    }

    /// Compatibility: treat a variable written by several `always @*`
    /// blocks as a temporary of each block, so its writes do not wake
    /// the other blocks. This changes simulation behavior (it deviates
    /// from IEEE 1800-2023 9.4.2.2), so it is off by default and always
    /// reported as a warning when it applies. It is not a diagnostic
    /// level and cannot be set through
    /// [`diagnostic_policy`](Self::diagnostic_policy).
    pub fn shared_always_temporary(mut self, enable: bool) -> Self {
        self.options.diagnostic_policy.shared_always_temporary = enable;
        self
    }

    /// Promote recoverable compilation diagnostics to errors.
    ///
    /// By default diagnostics such as inferred latches are warnings and
    /// the design compiles with the documented fallback semantics.
    /// Strict mode restores the previous error behavior. An explicit
    /// per-code [`diagnostic_policy`](Self::diagnostic_policy) override
    /// wins over strict mode for its code.
    pub fn strict(mut self, enable: bool) -> Self {
        self.options.diagnostic_policy.strict = enable;
        self
    }

    /// Configure runtime and optimizer diagnostics explicitly for this build.
    pub fn diagnostics(mut self, diagnostics: crate::DiagnosticsOptions) -> Self {
        // A switch the builder set stays set, whatever order the calls
        // come in.
        let force_out_of_line = self.options.diagnostics.sv_force_out_of_line;
        let unit_tier = self.options.diagnostics.function_unit_tier;
        self.options.diagnostics = diagnostics.runtime;
        self.options.diagnostics.sv_force_out_of_line |= force_out_of_line;
        if unit_tier != crate::FunctionUnitTier::default() {
            self.options.diagnostics.function_unit_tier = unit_tier;
        }
        self.options.optimize_options.diagnostics = diagnostics.sir;
        self.options.cranelift_options.diagnostics = diagnostics.cranelift;
        #[cfg(any(
            target_arch = "x86_64",
            feature = "arm64-codegen",
            target_arch = "aarch64"
        ))]
        {
            self.options.x86_options.diagnostics = diagnostics.native;
            if let Some(enabled) = diagnostics.native_tick_loop {
                self.options.x86_options.native_tick_loop = enabled;
            }
        }
        self
    }

    /// Lower every SystemVerilog subroutine that can be into a function
    /// unit and call it, instead of inlining it at each call: a test
    /// switch for the out-of-line call path, which leaves the
    /// subroutines that cannot be lowered so inlined (see
    /// `RuntimeDiagnostics::sv_force_out_of_line`).
    #[doc(hidden)]
    pub fn force_out_of_line_calls(mut self) -> Self {
        self.options.diagnostics.sv_force_out_of_line = true;
        self
    }

    /// Run the function units of a native image that compile at their first
    /// call in `tier`: a test switch for the tiers of function units, which
    /// leaves the simulated behavior unchanged (see
    /// `RuntimeDiagnostics::function_unit_tier`).
    #[doc(hidden)]
    pub fn function_unit_tier(mut self, tier: crate::FunctionUnitTier) -> Self {
        self.options.diagnostics.function_unit_tier = tier;
        self
    }

    /// Combine repeated Boolean functions in two-state native images.
    fn native_word_pack(mut self, enabled: bool) -> Self {
        self.options.native_word_pack = enabled;
        self
    }

    /// Import legacy `CELOX_*` diagnostics switches once at the API boundary.
    pub fn diagnostics_from_env(mut self) -> Self {
        self.options.native_bit_pack = crate::DiagnosticsOptions::native_bit_pack_from_env();
        self.diagnostics(crate::DiagnosticsOptions::from_env())
            .native_word_pack(crate::DiagnosticsOptions::native_word_pack_from_env())
    }

    pub fn trace_sim_modules(mut self) -> Self {
        self.options.trace.sim_modules = true;
        self
    }

    pub fn trace_pre_atomized_comb_blocks(mut self) -> Self {
        self.options.trace.pre_atomized_comb_blocks = true;
        self
    }

    pub fn trace_atomized_comb_blocks(mut self) -> Self {
        self.options.trace.atomized_comb_blocks = true;
        self
    }

    pub fn trace_flattened_comb_blocks(mut self) -> Self {
        self.options.trace.flattened_comb_blocks = true;
        self
    }

    pub fn trace_scheduled_units(mut self) -> Self {
        self.options.trace.scheduled_units = true;
        self
    }

    /// Record the partitioned settle's plan with a lint of its
    /// dependencies ([`crate::CompilationTrace::settle_plan`]).
    pub fn trace_settle_plan(mut self) -> Self {
        self.options.trace.settle_plan = true;
        self
    }

    /// Write the partitioned settle's plan, with a lint of its
    /// dependencies ([`crate::CompilationTrace::settle_plan`]), to
    /// `path` while building. Nothing is written without a partitioned
    /// settle.
    pub fn settle_plan_output(mut self, path: impl Into<std::path::PathBuf>) -> Self {
        self.options.trace.settle_plan_output = Some(path.into());
        self
    }

    pub fn trace_pre_optimized_sir(mut self) -> Self {
        self.options.trace.pre_optimized_sir = true;
        self
    }

    pub fn trace_post_optimized_sir(mut self) -> Self {
        self.options.trace.post_optimized_sir = true;
        self
    }

    pub fn trace_analyzer_ir(mut self) -> Self {
        self.options.trace.analyzer_ir = true;
        self
    }

    pub fn trace_pre_optimized_clif(mut self) -> Self {
        self.options.trace.pre_optimized_clif = true;
        self
    }

    pub fn trace_post_optimized_clif(mut self) -> Self {
        self.options.trace.post_optimized_clif = true;
        self
    }

    pub fn trace_native(mut self) -> Self {
        self.options.trace.native = true;
        self
    }

    pub fn trace_mir(mut self) -> Self {
        self.options.trace.mir = true;
        self
    }

    /// Add one profile-selected native JIT block to state-layout feasibility
    /// analysis. The analysis is captured by [`Self::build_with_trace`] or
    /// [`Self::compile_native_with_trace`] from the exact merged SIR passed
    /// to native instruction selection.
    pub fn trace_native_profile_block(
        mut self,
        function: impl Into<String>,
        block: u32,
        samples: u64,
    ) -> Self {
        self.options
            .trace
            .native_profile_blocks
            .push(crate::debug::NativeProfileBlock {
                function: function.into(),
                block,
                samples,
            });
        self
    }

    pub fn trace_on_build(mut self) -> Self {
        self.options.trace.output_to_stdout = true;
        self
    }

    /// Explicitly ignore a dependency between two signals.
    pub fn false_loop(
        mut self,
        from: (Vec<(String, usize)>, Vec<String>),
        to: (Vec<(String, usize)>, Vec<String>),
    ) -> Self {
        self.ignored_loops.push((from, to));
        self
    }

    /// Mark a dependency as a "true loop" and specify its convergence limit.
    pub fn true_loop(
        mut self,
        from: (Vec<(String, usize)>, Vec<String>),
        to: (Vec<(String, usize)>, Vec<String>),
        max_iter: usize,
    ) -> Self {
        self.true_loops.push((from, to, max_iter));
        self
    }
}

/// The stages after the frontend on programs whose units call function
/// units. No frontend makes calls yet, so the tests inject them into the
/// SIR of ordinary designs: each design gives the objects it involves
/// distinct widths, by which the injection finds them.
#[cfg(test)]
mod call_consumer_tests;
#[cfg(test)]
mod covergroup_tests;
/// The compiled scheduler's skipped settles in designs whose domains make
/// opaque calls or whose combinational processes capture.
#[cfg(test)]
mod settle_skip_tests;
/// Function units a native image interprets instead of compiling.
#[cfg(all(test, lazy_native_functions))]
mod unit_tier_tests;
