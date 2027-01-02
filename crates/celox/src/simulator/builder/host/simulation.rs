//! Building a timed [`crate::Simulation`] from a configured [`SimulatorBuilder`].

use super::*;

impl<'a> SimulatorBuilder<'a, crate::Simulation> {
    /// Build without executing declaration or combinational initialization.
    /// Use when preparing a checkpoint restore target. Without a restore,
    /// the first simulation step performs the pending initialization.
    pub fn defer_initialization(mut self, defer: bool) -> Self {
        self.options.defer_initialization = defer;
        self
    }

    pub(crate) fn new(code: &'a str, top: &'a str) -> Self {
        Self {
            sources: vec![(code, Path::new(""))],
            sv_sources: Vec::new(),
            preprocessed_sv: None,
            sv_preprocess: None,
            top,
            ignored_loops: Vec::new(),
            true_loops: Vec::new(),
            options: SimulatorOptions::default(),
            vcd_path: None,
            metadata: None,
            clock_type: None,
            reset_type: None,
            param_overrides: Vec::new(),
            sv_param_literals: Vec::new(),
            live_signals: Vec::new(),
            injected_components: Default::default(),
            frontend_artifact: None,
            native_file_calls: false,
            value_change_points: true,
            _marker: std::marker::PhantomData,
        }
    }

    pub(crate) fn from_sources(sources: Vec<(&'a str, &'a Path)>, top: &'a str) -> Self {
        Self {
            sources,
            sv_sources: Vec::new(),
            preprocessed_sv: None,
            sv_preprocess: None,
            top,
            ignored_loops: Vec::new(),
            true_loops: Vec::new(),
            options: SimulatorOptions::default(),
            vcd_path: None,
            metadata: None,
            clock_type: None,
            reset_type: None,
            param_overrides: Vec::new(),
            sv_param_literals: Vec::new(),
            live_signals: Vec::new(),
            injected_components: Default::default(),
            frontend_artifact: None,
            native_file_calls: false,
            value_change_points: true,
            _marker: std::marker::PhantomData,
        }
    }

    pub(crate) fn from_frontend(
        artifact: celox_frontend_sdk::FrontendArtifact,
    ) -> SimulatorBuilder<'static, crate::Simulation> {
        SimulatorBuilder {
            sources: Vec::new(),
            sv_sources: Vec::new(),
            preprocessed_sv: None,
            sv_preprocess: None,
            top: "",
            ignored_loops: Vec::new(),
            true_loops: Vec::new(),
            options: SimulatorOptions::default(),
            vcd_path: None,
            metadata: None,
            clock_type: None,
            reset_type: None,
            param_overrides: Vec::new(),
            sv_param_literals: Vec::new(),
            live_signals: Vec::new(),
            injected_components: Default::default(),
            frontend_artifact: Some(artifact),
            native_file_calls: false,
            value_change_points: true,
            _marker: std::marker::PhantomData,
        }
    }

    /// Compiles the design using the host's default backend.
    pub fn build(self) -> Result<crate::Simulation, SimulatorError> {
        #[cfg(any(
            all(target_arch = "x86_64", not(feature = "arm64-codegen")),
            all(target_arch = "aarch64", not(feature = "x86_64-codegen"))
        ))]
        {
            self.build_native()
        }
        #[cfg(not(any(
            all(target_arch = "x86_64", not(feature = "arm64-codegen")),
            all(target_arch = "aarch64", not(feature = "x86_64-codegen"))
        )))]
        {
            self.build_cranelift()
        }
    }

    /// Compiles a timed simulation using the Cranelift JIT backend.
    #[cfg(feature = "cranelift")]
    pub fn build_cranelift(self) -> Result<crate::Simulation<JitBackend>, SimulatorError> {
        self.build_with_backend(
            crate::backend::memory_layout::MemoryLayoutMode::ElementStrided,
            false,
            false,
            |program, options| {
                let mut trace = crate::debug::CompilationTrace::default();
                let wants_trace = options.trace.pre_optimized_clif
                    || options.trace.post_optimized_clif
                    || options.trace.native;
                let backend = JitBackend::new(program, options, wants_trace.then_some(&mut trace))?;
                if options.trace.output_to_stdout {
                    trace.print();
                }
                Ok(backend)
            },
        )
    }

    /// Compiles a timed simulation using the host's native backend.
    #[cfg(any(
        all(target_arch = "x86_64", not(feature = "arm64-codegen")),
        all(target_arch = "aarch64", not(feature = "x86_64-codegen"))
    ))]
    pub fn build_native(
        mut self,
    ) -> Result<crate::Simulation<crate::backend::native::NativeBackend>, SimulatorError> {
        self.native_file_calls = true;
        // The backend keeps a program with function units, which compile at
        // their first call.
        self.build_with_shared_backend(
            crate::backend::memory_layout::MemoryLayoutMode::ElementStrided,
            true,
            true,
            |program, options| {
                if !(options.trace.mir || options.trace.native) {
                    return crate::backend::native::NativeBackend::new_shared(program, options);
                }
                let (backend, native_trace) =
                    crate::backend::native::NativeBackend::new_with_codegen_trace(
                        program, options,
                    )?;
                if options.trace.output_to_stdout {
                    crate::debug::CompilationTrace {
                        native_optimized_sir: Some(native_trace.optimized_sir),
                        mir: options.trace.mir.then_some(native_trace.mir),
                        ..crate::debug::CompilationTrace::default()
                    }
                    .print();
                }
                Ok(backend)
            },
        )
    }

    /// Compiles a timed simulation into a native image without loading
    /// it. The image carries the process kernels and the compiled
    /// scheduler; [`NativeCompilation::initialize`] or
    /// [`Self::build_native_from_image`] starts a simulation of it.
    #[cfg(any(
        target_arch = "x86_64",
        feature = "arm64-codegen",
        target_arch = "aarch64"
    ))]
    pub fn compile_native(
        mut self,
    ) -> Result<NativeCompilation<crate::Simulation>, SimulatorError> {
        self.native_file_calls = true;
        self.options.emit_triggers = true;
        self.options.host_edges = false;
        let (laid_out, mut warnings, options, vcd_path, injected_components) = self
            .into_laid_out_program(
                crate::backend::memory_layout::MemoryLayoutMode::ElementStrided,
                true,
                true,
            )?;
        let image = crate::backend::native::NativeBackend::compile_image(&laid_out, &options)
            .map_err(|error| error.with_warnings(std::mem::take(&mut warnings)))?;
        Ok(NativeCompilation {
            image,
            program: laid_out,
            warnings,
            options,
            vcd_path,
            injected_components,
            _target: std::marker::PhantomData,
        })
    }

    /// Starts a timed simulation of a native image from
    /// [`Self::compile_native`], without code generation. The design's
    /// runtime metadata comes from `image`; the sources of this builder
    /// are not used, its runtime options (scheduler, DPI symbols,
    /// plusargs, VCD output) are.
    ///
    /// An untimed RTL image without a native testbench has no compiled
    /// scheduler, so its time slots run in the reference loop.
    #[cfg(any(
        target_arch = "x86_64",
        feature = "arm64-codegen",
        target_arch = "aarch64"
    ))]
    pub fn build_native_from_image(
        self,
        image: crate::backend::native::NativeProgramImage,
    ) -> Result<crate::Simulation<crate::backend::native::NativeBackend>, SimulatorError> {
        let mut options = self.options;
        options.four_state = image.four_state();
        options.emit_triggers = true;
        let program = image.runtime_program();
        Self::start_native_image(
            image,
            program,
            Vec::new(),
            options,
            self.vcd_path,
            self.injected_components,
        )
    }

    /// Compiles a timed simulation using the Wasmtime WASM backend.
    #[cfg(feature = "wasm-runtime")]
    pub fn build_wasm(
        self,
    ) -> Result<crate::Simulation<crate::backend::wasm_runtime::WasmBackend>, SimulatorError> {
        self.build_with_backend(
            crate::backend::memory_layout::MemoryLayoutMode::ElementStrided,
            false,
            false,
            crate::backend::wasm_runtime::WasmBackend::new,
        )
    }

    /// Builds a timed simulation using the interpreter backend.
    pub fn build_interpreter(
        mut self,
    ) -> Result<crate::Simulation<crate::backend::InterpBackend>, SimulatorError> {
        if !matches!(
            self.options.scheduler,
            crate::SchedulerMode::Differential | crate::SchedulerMode::DifferentialRuns
        ) {
            self.options.emit_triggers = true;
            self.options.host_edges = false;
            let (backend, runtime, warnings, options, path, components) = self.interpreter(true)?;
            return Self::start_simulation(backend, runtime, warnings, &options, path, components);
        }
        self.build_sir_interpreter()
    }

    /// Differential scheduling and hotspot tests need the compiled SIR units.
    pub(crate) fn build_sir_interpreter(
        self,
    ) -> Result<crate::Simulation<crate::backend::InterpBackend>, SimulatorError> {
        self.build_with_backend(
            crate::backend::memory_layout::MemoryLayoutMode::ElementStrided,
            false,
            false,
            crate::backend::InterpBackend::new,
        )
    }

    /// Whether the standalone runner will create a native compiler.
    /// The test executor uses this same decision to request a deterministic
    /// switch only in runs that own a compiler.
    #[doc(hidden)]
    #[cfg(hotspot_jit)]
    pub fn stages_native_run(&self) -> bool {
        self.sources.is_empty()
            && self.has_sv_sources()
            && self.frontend_artifact.is_none()
            && self.direct_execution_staged()
            && self.options.tier_promotion != crate::TierPromotion::Never
            && self.metadata.is_none()
            && self.clock_type.is_none()
            && self.reset_type.is_none()
    }

    /// The CLI owns every handle for this run. Only this entry point
    /// allows replacing the storage layout at a time-slot boundary.
    #[doc(hidden)]
    pub fn build_tiered_run(
        self,
    ) -> Result<crate::Simulation<crate::backend::TieredBackend>, SimulatorError> {
        #[cfg(hotspot_jit)]
        if self.stages_native_run() {
            return self.start_tiered_run();
        }
        self.build_tiered()
    }

    #[cfg(hotspot_jit)]
    fn start_tiered_run(
        mut self,
    ) -> Result<crate::Simulation<crate::backend::TieredBackend>, SimulatorError> {
        use crate::backend::{memory_layout::MemoryLayoutMode, tiered::promotion::Worker};
        self.options.emit_triggers = true;
        self.options.host_edges = false;
        self.options.diagnostic_policy = self
            .options
            .diagnostic_policy
            .clone()
            .with_inferred_latches(self.options.allow_inferred_latches);
        self.declare_unobserved_nets();
        let options = self.options;
        let top = self.top.to_owned();
        let params = self.param_overrides;
        let literals = self.sv_param_literals;
        let preprocessed_sv = self.preprocessed_sv;
        let sv_preprocess = self.sv_preprocess;
        let sources: Vec<_> = self
            .sv_sources
            .into_iter()
            .map(|(code, path)| (code.to_owned(), path.to_owned()))
            .collect();
        let waveform = self.vcd_path;
        Worker::build(options, waveform.clone(), move |options, compiler| {
            let mut builder = if let Some(preprocessed) = preprocessed_sv {
                let mut builder = crate::Simulation::from_preprocessed_sv(preprocessed, &top);
                builder.sv_preprocess = sv_preprocess;
                builder
            } else {
                let refs = sources
                    .iter()
                    .map(|(s, p)| (s.as_str(), p.as_path()))
                    .collect();
                let mut builder = crate::Simulation::from_sv_sources(refs, &top);
                builder.sv_preprocess = sv_preprocess;
                builder
            };
            builder.options = options;
            builder.vcd_path = waveform;
            builder.native_file_calls = true;
            builder.value_change_points = false;
            builder.param_overrides = params;
            builder.sv_param_literals = literals;
            let (program, warnings, options, _, _) = builder.lower_program(
                MemoryLayoutMode::ElementStrided,
                None,
                true,
                true,
                Interpretation::Timed,
                Some(Staged::SystemVerilog(compiler)),
            )?;
            Ok((program, warnings, options))
        })
    }

    /// Builds a timed simulation that starts interpreted and adopts compiled
    /// code at a scheduler safe point once background compilation completes.
    pub fn build_tiered(
        mut self,
    ) -> Result<crate::Simulation<crate::backend::TieredBackend>, SimulatorError> {
        self.native_file_calls = true;
        self.value_change_points = false;
        if self.use_direct_jit() {
            self.options.emit_triggers = true;
            self.options.host_edges = false;
            let (backend, runtime, warnings, options, path, components) =
                self.tiered_backend(true)?;
            return Self::start_simulation(backend, runtime, warnings, &options, path, components);
        }
        let layout = crate::backend::tiered::tiered_layout_mode(self.vcd_path.is_some());
        // The interpreter and hotspot tiers walk derived-tick plans, and
        // only a native image runs derived-edge units; it expands deferred
        // ones itself. Expanding every unit here copies the comb settle
        // into each of them, which exhausts memory on large designs.
        let defer_derived_edges = crate::backend::tiered::native_is_default_target();
        // Wide FF commits match the native build where the compiled
        // tier is a native image, which alone compiles them; the
        // units keep their typed shadow commits for the interpreter.
        // A Cranelift tier gets none.
        let native_image = crate::backend::tiered::native_is_default_target();
        self.build_with_shared_backend(
            layout,
            defer_derived_edges,
            native_image,
            |program, options| Ok(crate::backend::TieredBackend::new_shared(program, options)),
        )
    }

    #[cfg(all(test, target_arch = "x86_64", not(feature = "arm64-codegen")))]
    pub(crate) fn build_unpublished_scheduler_test(
        mut self,
    ) -> Result<crate::Simulation<crate::backend::TieredBackend>, SimulatorError> {
        self.native_file_calls = true;
        self.value_change_points = false;
        self.build_with_backend(
            crate::backend::memory_layout::MemoryLayoutMode::ElementStrided,
            false,
            false,
            crate::backend::TieredBackend::for_scheduler_test,
        )
    }

    #[cfg(all(test, target_arch = "x86_64", not(feature = "arm64-codegen")))]
    pub(crate) fn build_scheduler_test(
        self,
    ) -> Result<crate::Simulation<crate::backend::TieredBackend>, SimulatorError> {
        let publish =
            self.options.direct_jit && self.options.scheduler != crate::SchedulerMode::Reference;
        let mut simulation = self.build_unpublished_scheduler_test()?;
        if publish {
            simulation.simulator.backend.publish_scheduler_for_test();
        }
        Ok(simulation)
    }

    /// Check a pure SystemVerilog design through elaboration, including
    /// parameter overrides, all selected roots and the diagnostic policy.
    /// Does not schedule the design, link DPI imports or run initializers.
    pub fn check_sv_elaboration(self) -> Result<Vec<CompilationWarning>, SimulatorError> {
        if !self.sources.is_empty() || !self.has_sv_sources() || self.frontend_artifact.is_some() {
            return Err(crate::CodegenError::message(
                "SystemVerilog elaboration requires pure SystemVerilog sources",
            )
            .into());
        }
        let (resolved_sv, mut warnings) = self.resolve_sv_input()?;
        let sv_input = match &resolved_sv {
            Some(preprocessed) => parser::SvInput::Preprocessed(preprocessed, &[]),
            None => parser::SvInput::Raw(&self.sv_sources),
        };
        let options = &self.options;
        let top = match options.top_level_modules.as_slice() {
            [one] => one.as_str(),
            _ => self.top,
        };
        let (_, lower_warnings) = lower_sv(
            sv_input,
            top,
            &[],
            &[],
            options.four_state,
            &options.trace,
            None,
            self.metadata,
            self.clock_type,
            self.reset_type,
            &self.param_overrides,
            &options.optimize_options,
            &options.diagnostics,
            &options.diagnostic_policy,
            options.sv_timescale,
            options.legacy_empty_reductions,
            crate::backend::memory_layout::MemoryLayoutMode::ElementStrided,
            options.allow_inferred_latches,
            &options.signal_access.force_signals,
            &self.sv_param_literals,
            &options.top_level_modules,
            None,
            None,
        )
        .map_err(|error| {
            error
                .prepend_warnings(std::mem::take(&mut warnings))
                .apply_diagnostic_policy(&options.diagnostic_policy)
        })?;
        warnings.extend(lower_warnings);
        options.diagnostic_policy.apply(&mut warnings)?;
        Ok(warnings)
    }

    /// Compiles the design up to the scheduler plan, as [`Self::build`]
    /// does, but generates no code, and reports the plan: per process
    /// kernel where it comes from, whether the compiled scheduler runs it
    /// (or why not) and the events it writes, the scheduler's events and
    /// clocks, the sizes of the SIR units, and the warnings a build would
    /// return. For inspecting and timing elaboration without code
    /// generation.
    #[cfg(any(
        all(target_arch = "x86_64", not(feature = "arm64-codegen")),
        all(target_arch = "aarch64", not(feature = "x86_64-codegen"))
    ))]
    pub fn build_plan(mut self) -> Result<String, SimulatorError> {
        self.native_file_calls = true;
        self.options.emit_triggers = true;
        self.options.host_edges = false;
        let (laid_out, warnings, ..) = self.into_laid_out_program(
            crate::backend::memory_layout::MemoryLayoutMode::ElementStrided,
            true,
            true,
        )?;
        Ok(plan_report(&laid_out, &warnings))
    }

    pub(super) fn build_with_backend<B: crate::SimBackend>(
        self,
        layout_mode: crate::backend::memory_layout::MemoryLayoutMode,
        defer_derived_edges: bool,
        native_image: bool,
        compile: impl Fn(&crate::ir::LaidOutProgram, &SimulatorOptions) -> Result<B, SimulatorError>,
    ) -> Result<crate::Simulation<B>, SimulatorError> {
        self.build_with_shared_backend(
            layout_mode,
            defer_derived_edges,
            native_image,
            |program, options| compile(program, options),
        )
    }

    /// [`Self::build_with_backend`] for a backend that may keep the program
    /// it is built from, sharing it instead of copying it.
    pub(super) fn build_with_shared_backend<B: crate::SimBackend>(
        mut self,
        layout_mode: crate::backend::memory_layout::MemoryLayoutMode,
        defer_derived_edges: bool,
        native_image: bool,
        compile: impl Fn(
            &std::sync::Arc<crate::ir::LaidOutProgram>,
            &SimulatorOptions,
        ) -> Result<B, SimulatorError>,
    ) -> Result<crate::Simulation<B>, SimulatorError> {
        self.options.emit_triggers = true;
        self.options.host_edges = false;
        let (laid_out, mut warnings, options, vcd_path, injected_components) =
            self.into_laid_out_program(layout_mode, defer_derived_edges, native_image)?;
        let laid_out = std::sync::Arc::new(laid_out);
        let backend_start = options.diagnostics.phase_timing.then(crate::timing::now);
        let backend = compile(&laid_out, &options)
            .map_err(|error| error.with_warnings(std::mem::take(&mut warnings)))?;
        if let Some(start) = backend_start {
            tracing::debug!("[phase-timing] backend_codegen: {:?}", start.elapsed());
        }
        let shadow = Self::start_shadow(
            |shadow_options| compile(&laid_out, shadow_options),
            &laid_out.runtime,
            &options,
            &injected_components,
        )?;
        // A backend that kept the program shares its runtime metadata with
        // the simulator.
        let runtime = match std::sync::Arc::try_unwrap(laid_out) {
            Ok(laid_out) => crate::ir::SharedRuntime::from(laid_out.into_runtime()),
            Err(shared) => crate::ir::SharedRuntime::Shared(shared),
        };
        let start = options.diagnostics.phase_timing.then(crate::timing::now);
        let mut simulation = Self::start_simulation(
            backend,
            runtime,
            warnings,
            &options,
            vcd_path,
            injected_components,
        )?;
        if let Some(start) = start {
            tracing::debug!("[phase-timing] start_simulation: {:?}", start.elapsed());
        }
        if let Some(shadow) = shadow {
            simulation.set_shadow(shadow);
        }
        Ok(simulation)
    }

    /// The reference-loop shadow of a differential simulation of
    /// `program`, with `backend` providing its own copy of the code, or
    /// why it has none. Other scheduler modes have no shadow.
    #[allow(clippy::type_complexity)]
    pub(super) fn start_shadow<B: crate::SimBackend>(
        backend: impl FnOnce(&SimulatorOptions) -> Result<B, SimulatorError>,
        program: &crate::ir::RuntimeProgram,
        options: &SimulatorOptions,
        injected_components: &crate::InjectedComponents,
    ) -> Result<Option<Result<Box<crate::Simulation<B>>, &'static str>>, SimulatorError> {
        if !matches!(
            options.scheduler,
            crate::SchedulerMode::Differential | crate::SchedulerMode::DifferentialRuns
        ) {
            return Ok(None);
        }
        if !injected_components.definitions.is_empty() {
            return Ok(Some(Err("the design has external components")));
        }
        // Cloning the options would share the C globals and suspended
        // workers. Mirroring the SV memory image cannot rewind either.
        if options.dpi.has_prepared_instance() {
            return Ok(Some(Err("the design has a prepared DPI-C runtime")));
        }
        let mut shadow_options = options.clone();
        shadow_options.trace = Default::default();
        shadow_options.scheduler = crate::SchedulerMode::Reference;
        let backend = backend(&shadow_options)?;
        let shadow = Self::start_simulation(
            backend,
            program.clone(),
            Vec::new(),
            &shadow_options,
            None,
            Default::default(),
        )?;
        // Host state outside the memory image, such as open files,
        // cannot be shared with a shadow.
        Ok(Some(match shadow.simulator.check_host_restore_support() {
            Ok(()) => Ok(Box::new(shadow)),
            Err(_) => Err("the design keeps host state outside its memory image"),
        }))
    }

    /// Load `image` into executable memory and start a timed simulation
    /// of `program`, its runtime metadata. A differential simulation
    /// loads a second copy of the image for its shadow.
    #[cfg(any(
        all(target_arch = "x86_64", not(feature = "arm64-codegen")),
        all(target_arch = "aarch64", not(feature = "x86_64-codegen"))
    ))]
    pub(super) fn start_native_image(
        image: crate::backend::native::NativeProgramImage,
        program: crate::ir::RuntimeProgram,
        warnings: Vec<CompilationWarning>,
        options: SimulatorOptions,
        vcd_path: Option<(std::path::PathBuf, crate::WaveformFormat)>,
        injected_components: crate::InjectedComponents,
    ) -> Result<crate::Simulation<crate::backend::native::NativeBackend>, SimulatorError> {
        if let Err(error) = validate_native_vcd_layout(image.layout(), &program, &vcd_path) {
            return Err(error.with_warnings(warnings));
        }
        let load = |image, options: &SimulatorOptions| {
            // Safety: callers either produced the image in this process
            // or loaded it from an explicitly trusted native-image
            // artifact, and `from_image` validates its structure first.
            unsafe {
                crate::backend::native::NativeBackend::from_image_with_dpi(image, &options.dpi)
            }
        };
        let shadow = match Self::start_shadow(
            |shadow_options| load(image.clone(), shadow_options),
            &program,
            &options,
            &injected_components,
        ) {
            Ok(shadow) => shadow,
            Err(error) => return Err(error.with_warnings(warnings)),
        };
        let backend = match load(image, &options) {
            Ok(backend) => backend,
            Err(error) => return Err(error.with_warnings(warnings)),
        };
        let mut simulation = Self::start_simulation(
            backend,
            program,
            warnings,
            &options,
            vcd_path,
            injected_components,
        )?;
        if let Some(shadow) = shadow {
            simulation.set_shadow(shadow);
        }
        Ok(simulation)
    }

    /// A cross-compiling build cannot execute the code of a native image.
    #[cfg(any(
        all(feature = "arm64-codegen", not(target_arch = "aarch64")),
        all(feature = "x86_64-codegen", not(target_arch = "x86_64"))
    ))]
    pub(super) fn start_native_image(
        image: crate::backend::native::NativeProgramImage,
        program: crate::ir::RuntimeProgram,
        warnings: Vec<CompilationWarning>,
        options: SimulatorOptions,
        vcd_path: Option<(std::path::PathBuf, crate::WaveformFormat)>,
        injected_components: crate::InjectedComponents,
    ) -> Result<crate::Simulation<crate::backend::native::NativeBackend>, SimulatorError> {
        let _ = (image, program, options, vcd_path, injected_components);
        Err(SimulatorError::from(crate::RuntimeErrorCode::InternalError).with_warnings(warnings))
    }

    /// Initialize a timed simulation of `program` compiled into
    /// `backend`.
    pub(crate) fn start_simulation<B: crate::SimBackend>(
        backend: B,
        program: impl Into<crate::ir::SharedRuntime>,
        warnings: Vec<CompilationWarning>,
        options: &SimulatorOptions,
        vcd_path: Option<(std::path::PathBuf, crate::WaveformFormat)>,
        injected_components: crate::InjectedComponents,
    ) -> Result<crate::Simulation<B>, SimulatorError> {
        // Initial kernels must keep their time-zero gates until the timed
        // scheduler starts them; ordinary Simulator builders release them.
        let timed = |phase: &str, start: Option<std::time::Instant>| {
            if let Some(start) = start {
                tracing::debug!("[phase-timing] {phase}: {:?}", start.elapsed());
            }
        };
        let start = options.diagnostics.phase_timing.then(crate::timing::now);
        let mut sim =
            Simulator::with_backend_and_program_for_simulation(backend, program, warnings);
        timed("simulator_setup", start);
        sim.components.set_injected(injected_components);
        sim.diagnostics = options.diagnostics.clone();
        sim.trace_max_array = options.trace_max_array;
        sim.dpi = options.dpi.instance.clone();
        sim.set_plusargs(options.plusargs.clone());
        sim.use_file_system(&options.file_system);
        if let Some((path, format)) = vcd_path {
            let descs = sim.build_vcd_descs(options.four_state);
            let vcd_writer = crate::WaveformWriter::new_with_time_precision(
                path,
                format,
                &descs,
                sim.program.design.time_precision,
            )
            .map_err(|_| {
                SimulatorError::from(crate::RuntimeErrorCode::InternalError)
                    .with_warnings(std::mem::take(&mut sim.warnings))
            })?;
            sim.vcd_writer = Some(vcd_writer);
        }
        let start = options.diagnostics.phase_timing.then(crate::timing::now);
        sim.apply_initial_values();
        // Runtime static declarations precede every comb activation.
        if !options.defer_initialization
            && !sim
                .program
                .runtime_schema
                .processes
                .iter()
                .any(|slots| slots.kind == celox_design::ProcessKind::Initializer)
        {
            sim.modify(|_| {}).map_err(|error| {
                SimulatorError::from(error).with_warnings(std::mem::take(&mut sim.warnings))
            })?;
        }
        timed("initial_values", start);
        let start = options.diagnostics.phase_timing.then(crate::timing::now);
        let warnings = std::mem::take(&mut sim.warnings);
        let simulation =
            crate::Simulation::try_new_with_initialization(sim, !options.defer_initialization);
        timed("initialization", start);
        match simulation {
            Ok(mut simulation) => {
                simulation.simulator.warnings = warnings;
                simulation.state.set_scheduler_mode(options.scheduler);
                Ok(simulation)
            }
            Err(error) => Err(SimulatorError::from(error).with_warnings(warnings)),
        }
    }
}
