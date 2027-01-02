//! The CLI owns all references and drains the old executor between time
//! slots. Its direct and native state can therefore have different layouts.
use super::*;
use crate::backend::native::NativeBackend;
use crate::{CompilationWarning, HashMap, Simulation, SimulatorBuilder};
use celox_frontend_core::direct::{Lowered, Plan};
use celox_frontend_sv::{ProcedureId, TierBindings, TieredCompilation};
use celox_runtime::{ProcessEntry, ProcessStop};
mod transfer;
pub(crate) mod veryl;
use crate::testbench_compile::staging;
use transfer::{Direct, Transfer};

type Run = Simulation<TieredBackend>;
type Lowering = (
    Lowered<LaidOutProgram>,
    Vec<CompilationWarning>,
    SimulatorOptions,
);

struct Start {
    plan: Box<Plan>,
    procedures: Vec<Option<ProcedureId>>,
    warnings: Vec<CompilationWarning>,
}

struct Compiler {
    initial: mpsc::Sender<Start>,
    request: mpsc::Receiver<Direct>,
    source: Option<(Direct, Instant)>,
    bindings: Option<TierBindings>,
    testbench: staging::Bindings,
}

impl TieredCompilation for Compiler {
    fn start(
        &mut self,
        plan: Box<Plan>,
        procedures: Vec<Option<ProcedureId>>,
        warnings: Vec<celox_frontend_sv::FrontendWarning>,
    ) -> bool {
        self.publish(Start {
            plan,
            procedures,
            warnings: warnings
                .into_iter()
                .map(CompilationWarning::SystemVerilog)
                .collect(),
        })
    }
    fn bind(&mut self, bindings: TierBindings) {
        self.bindings = Some(bindings);
    }
}

impl staging::Compilation for Compiler {
    fn start(
        &mut self,
        plan: Box<Plan>,
        instances: Vec<celox_frontend_veryl::direct::InstanceBindings>,
        warnings: Vec<CompilationWarning>,
    ) -> bool {
        if !self.publish(Start {
            plan,
            procedures: Vec::new(),
            warnings,
        }) {
            return false;
        }
        let (source, _) = self.source.as_mut().unwrap();
        self.testbench.instances = celox_frontend_veryl::direct::InstanceBindings::bind(
            instances,
            source.projection.testbench.drain(..),
        );
        true
    }

    fn bindings(&mut self) -> &mut staging::Bindings {
        &mut self.testbench
    }
}

impl Compiler {
    fn publish(&mut self, start: Start) -> bool {
        if self.initial.send(start).is_err() {
            return false;
        }
        self.source = self
            .request
            .recv()
            .ok()
            .map(|direct| (direct, Instant::now()));
        self.source.is_some()
    }
}

struct Image<T = Transfer> {
    runtime: Arc<crate::ir::RuntimeProgram>,
    profile: DesignProfile,
    code: Arc<SharedNativeCode>,
    transfer: T,
    compile: Duration,
    options: SimulatorOptions,
}

pub(crate) struct Worker<T = Transfer> {
    request: Option<mpsc::Sender<Direct>>,
    compiler: Option<JoinHandle<Result<Option<Image<T>>, SimulatorError>>>,
    cancel: CompileCancel,
    direct: Option<Direct>,
    ready: Option<Image<T>>,
    deferred: bool,
}

impl<T> Drop for Worker<T> {
    fn drop(&mut self) {
        self.cancel.cancel();
        self.request.take();
        if let Some(compiler) = self.compiler.take() {
            let _ = compiler.join();
        }
    }
}

fn failure(message: &str) -> SimulatorError {
    crate::CodegenError::message(message.to_owned()).into()
}

impl Worker {
    pub(crate) fn build(
        options: SimulatorOptions,
        waveform: Option<(std::path::PathBuf, crate::WaveformFormat)>,
        lower: impl FnOnce(
            SimulatorOptions,
            &mut dyn TieredCompilation,
        ) -> Result<Lowering, SimulatorError>
        + Send
        + 'static,
    ) -> Result<Run, SimulatorError> {
        let (mut backend, runtime, warnings, worker) = Self::start(
            &options,
            waveform.is_some(),
            true,
            move |options, compiler| lower(options, compiler),
            |direct, program, compiler| {
                let bindings = compiler
                    .bindings
                    .ok_or_else(|| failure("native compilation did not bind the direct layout"))?;
                Transfer::link(direct, program, bindings)
            },
        )?;
        backend.promotion = Promotion::Staging(worker);
        SimulatorBuilder::<Simulation>::start_simulation(
            backend,
            crate::ir::SharedRuntime::Owned(runtime),
            warnings,
            &options,
            waveform,
            Default::default(),
        )
    }
}

type Published<T> = (
    TieredBackend,
    Arc<crate::ir::RuntimeProgram>,
    Vec<CompilationWarning>,
    Box<Worker<T>>,
);

impl<T: Send + 'static> Worker<T> {
    fn start(
        options: &SimulatorOptions,
        trace: bool,
        sv: bool,
        lower: impl FnOnce(SimulatorOptions, &mut Compiler) -> Result<Lowering, SimulatorError>
        + Send
        + 'static,
        link: fn(Direct, &LaidOutProgram, Compiler) -> Result<T, SimulatorError>,
    ) -> Result<Published<T>, SimulatorError> {
        let (initial, receiver) = mpsc::channel();
        let (request, requested) = mpsc::channel();
        let cancel = CompileCancel::new();
        let stop = cancel.clone();
        let settings = options.clone();
        let compiler = celox_frontend_core::tasks::compiler_thread()
            .name("celox-jit-schedule".into())
            .spawn(move || {
                let mut compiler = Compiler {
                    initial,
                    request: requested,
                    source: None,
                    bindings: None,
                    testbench: Default::default(),
                };
                let (lowered, _, options) = lower(settings, &mut compiler)?;
                let Lowered::Scheduled(program) = lowered else {
                    return Err(failure("staged lowering ended before scheduling"));
                };
                if stop.is_cancelled() {
                    return Ok(None);
                }
                let (direct, started) = compiler
                    .source
                    .take()
                    .ok_or_else(|| failure("missing published runtime"))?;
                let transfer = link(direct, &program, compiler)?;
                let profile = DesignProfile::analyze(&program);
                let (code, runtime) = SharedNativeCode::for_promotion(program, &options, &stop)?;
                let runtime = Arc::new(runtime);
                Ok(Some(Image {
                    runtime,
                    profile,
                    code: Arc::new(code),
                    options,
                    transfer,
                    compile: started.elapsed(),
                }))
            })
            .map_err(|e| failure(&format!("cannot start native compiler: {e}")))?;
        let mut worker = Box::new(Self {
            request: Some(request),
            compiler: Some(compiler),
            cancel,
            direct: None,
            ready: None,
            deferred: options.defer_initialization,
        });
        let Ok(Start {
            plan,
            procedures,
            mut warnings,
        }) = receiver.recv()
        else {
            worker.join()?;
            return Err(failure("compiler exited without publishing a plan"));
        };
        options.diagnostic_policy.apply(&mut warnings)?;
        let mut projection = crate::backend::interp::Projection::default();
        let (interp, mut runtime) =
            InterpBackend::bind_direct(*plan, options, trace, true, Some(&mut projection))
                .map_err(|error| error.with_warnings(std::mem::take(&mut warnings)))?;
        if sv {
            crate::parser::set_sv_reflection_paths(&mut runtime.design);
        }
        let runtime = Arc::new(runtime);
        let layout = interp.shared_layout();
        let backend = TieredBackend::from_interpreter(interp, options, runtime.clone());
        tracing::debug!(target: "celox::interpreter", direct = true, "interpreter plan");
        worker.direct = Some(Direct {
            procedures,
            projection,
            program: runtime.clone(),
            layout,
        });
        Ok((backend, runtime, warnings, worker))
    }

    fn request(&mut self) {
        if let Some(request) = self.request.take() {
            let _ = request.send(self.direct.take().expect("unpublished runtime"));
        }
    }

    fn take_image(&mut self) -> Result<Image<T>, SimulatorError> {
        match self.ready.take() {
            Some(image) => Ok(image),
            None => self
                .join()?
                .ok_or_else(crate::backend::compile_cancel::cancelled_error),
        }
    }

    fn join(&mut self) -> Result<Option<Image<T>>, SimulatorError> {
        self.compiler
            .take()
            .ok_or_else(|| failure("native compiler has already been joined"))?
            .join()
            .map_err(|_| failure("native compiler thread panicked"))?
    }
}

// Only the standalone runner owns all signal handles across this boundary.
// Embedded clients can retain untracked handles for the life of the design.
impl Simulation<TieredBackend> {
    /// The state of the whole-design compiler for a standalone run.
    #[doc(hidden)]
    pub fn native_run_status(&self) -> (crate::TieredPromotionStatus, Option<&SimulatorError>) {
        (
            self.simulator.tiered_execution_stats().promotion,
            self.simulator.promotion_error(),
        )
    }

    /// Slot count before adoption, whole-design compilation time, and
    /// time spent transferring live state between schedulers.
    #[doc(hidden)]
    pub fn native_run_timing(&self) -> Option<(u64, Duration, Duration)> {
        match self.simulator.backend.promotion {
            Promotion::NativeRun {
                after_slots,
                compile,
                transfer,
            } => Some((after_slots, compile, transfer)),
            _ => None,
        }
    }

    /// Complete background compilation without advancing the simulation.
    /// This lets a conformance run exercise a specific slot boundary even
    /// when the simulated program finishes faster than the compiler.
    #[doc(hidden)]
    pub fn prepare_native_run(&mut self) -> Result<(), SimulatorError> {
        let Promotion::Staging(worker) = &mut self.simulator.backend.promotion else {
            return Err(failure("no active scheduler compiler"));
        };
        worker.request();
        if worker.ready.is_none() {
            worker.ready = Some(worker.take_image()?);
        }
        Ok(())
    }

    /// Set up the destination of a native CLI checkpoint. There are no
    /// live processes to relocate. The checkpoint owns the full state.
    #[doc(hidden)]
    pub fn prepare_native_restore(&mut self) -> Result<(), SimulatorError> {
        if !matches!(&self.simulator.backend.promotion, Promotion::Staging(worker) if worker.deferred)
        {
            return Err(failure("native restore requires deferred initialization"));
        }
        self.prepare_native_run()?;
        let Promotion::Staging(worker) = &mut self.simulator.backend.promotion else {
            return Err(failure("no active scheduler compiler"));
        };
        let image = worker.take_image()?;
        let compile = image.compile;
        let (mut next, transfer) = image.instantiate(self)?;
        next.simulator
            .adopt_waveforms(&mut self.simulator, &transfer.variables.bindings)
            .ok_or_else(|| failure("inconsistent waveform layout"))?;
        let next_addrs: Vec<_> = next
            .simulator
            .backend
            .layout()
            .offsets
            .keys()
            .copied()
            .collect();
        let mut signals = std::mem::take(&mut self.simulator.signals);
        signals.rebind_transferred(
            &transfer.variables.addr_bindings,
            next_addrs,
            &next.simulator.backend,
        );
        next.simulator.signals = signals;
        next.simulator.backend.promotion = Promotion::NativeRun {
            after_slots: 0,
            compile,
            transfer: Duration::ZERO,
        };
        std::mem::swap(self.simulator.files_mut(), next.simulator.files_mut());
        next.simulator.coverage_db = std::mem::take(&mut self.simulator.coverage_db);
        next.simulator.warnings = std::mem::take(&mut self.simulator.warnings);
        *self = next;
        Ok(())
    }

    /// Poll between slots with all output drained. Return the number of
    /// slots that may run before checking the asynchronous compiler again.
    /// Retained [`SignalRef`] handles are rebound automatically through the
    /// simulator's [`celox_runtime::SignalTable`].
    #[doc(hidden)]
    pub fn native_run_budget(&mut self, steps: u64) -> Result<u64, &SimulatorError> {
        // A failed compile or transfer is an error of this run. It must
        // never grant an unlimited budget to the direct executor.
        let budget = match self.poll_native_run(steps) {
            Ok(budget) => budget,
            Err(error) => {
                self.simulator.backend.promotion = Promotion::Failed(error);
                0
            }
        };
        match &self.simulator.backend.promotion {
            Promotion::Failed(error) => Err(error),
            _ => Ok(budget),
        }
    }

    fn poll_native_run(&mut self, steps: u64) -> Result<u64, SimulatorError> {
        const WARMUP: u64 = 128;
        const POLL: u64 = 1024;
        let backend = &mut self.simulator.backend;
        let Promotion::Staging(worker) = &mut backend.promotion else {
            return Ok(u64::MAX);
        };
        if worker.request.is_some() && steps < WARMUP {
            return Ok(WARMUP - steps);
        }
        worker.request();
        if worker.compiler.as_ref().is_some_and(|c| !c.is_finished())
            || backend.interpreted_steps < backend.promotion_threshold
        {
            return Ok(POLL);
        }
        let image = worker.take_image()?;
        let started = Instant::now();
        let stops = self
            .state
            .process_stops(backend)
            .ok_or_else(|| failure("inconsistent scheduler state at a completed time slot"))?;
        let compile = image.compile;
        let next = image.enter(self, &stops)?;
        // Releasing the direct runtime is part of the pause between slots.
        *self = next;
        self.simulator.backend.promotion = Promotion::NativeRun {
            after_slots: steps,
            compile,
            transfer: started.elapsed(),
        };
        tracing::debug!(steps, "adopted the native scheduler");
        Ok(u64::MAX)
    }
}

impl<T> Image<T> {
    fn backend(&self, prior: &TieredBackend) -> TieredBackend {
        let native = NativeBackend::from_shared(self.code.clone());
        let events = native
            .id_to_event_slice()
            .iter()
            .map(|event| TieredEventRef {
                addr: event.addr(),
                id: event.id(),
            })
            .collect();
        let mut backend = TieredBackend::direct_phase(
            Phase::Compiled(CompiledTier::Native(Box::new(native))),
            events,
            &self.options,
        );
        backend.derived_edges_live = true;
        backend.design_profile = self.profile;
        backend.interpreted_steps = prior.interpreted_steps;
        backend.promoted_after_interpreted_steps = Some(prior.interpreted_steps);
        backend.safe_point_polls = prior.safe_point_polls;
        backend.promoted_hotspot_stats = prior.hotspot_stats();
        // Restore the heap before constructing the native host. Like a
        // checkpoint, its clone preserves handles and omits the file reader.
        // The native host binds its own load bases. In particular, do not
        // apply time-zero declarations or reload any initial memory files.
        backend.heap_mut().clone_from(prior.heap());
        backend
    }
}

impl Image {
    fn instantiate(self, old: &Run) -> Result<(Run, Transfer), SimulatorError> {
        let backend = self.backend(&old.simulator.backend);
        let mut simulator = crate::Simulator::with_backend_and_program_for_simulation(
            backend,
            crate::ir::SharedRuntime::Owned(self.runtime),
            Vec::new(),
        );
        simulator.diagnostics = old.simulator.diagnostics.clone();
        simulator.dpi = old.simulator.dpi.clone();
        simulator.plusargs = old.simulator.plusargs.clone();
        let mut next = Simulation::try_new_with_initialization(simulator, false)?;
        next.state.set_scheduler_mode(self.options.scheduler);
        Ok((next, self.transfer))
    }

    fn enter(self, old: &mut Run, stops: &[ProcessStop]) -> Result<Run, SimulatorError> {
        let (mut next, transfer) = self.instantiate(old)?;
        let roots = transfer.resume(stops, |id| old.state.activation_kernel(id))?;
        let from = &old.simulator.backend;
        let to = &mut next.simulator.backend;
        transfer.variables.copy(from, to);
        // Intern compile-time string literals into the promoted heap and
        // populate their constant handle slots in the compiled image.
        for init in next.simulator.program.design.initial_state() {
            if let celox_design::InitialStateData::String(bytes) = &init.data {
                let signal = to.resolve_signal(&init.address);
                let handle = to.heap_mut().intern(bytes);
                to.set(signal, u64::from(handle));
            }
        }
        for &(owner, src, dst) in &transfer.captures {
            let (value, mask) = old
                .state
                .activation_value(owner, src)
                .map(|value| value.into_owned())
                .unwrap_or_else(|| from.get_four_state(src));
            to.set_four_state(dst, value, mask);
        }
        next.state.set_time(to, old.time());
        transfer.arm_comb(from, to);
        // All startup processes have already run in `old`, and
        // `resume_processes_with_calls` installs their exact statuses below.
        // Mark them started before the imported settle so `$startup.ready`
        // evaluates to 1 and `after_initials` combinational paths do not
        // revert copied state to declaration defaults.
        for process in &next.simulator.program.runtime_schema.processes {
            if matches!(
                process.kind,
                celox_design::ProcessKind::Initializer | celox_design::ProcessKind::Regular
            ) {
                let status = to.resolve_signal(&process.status);
                to.set(status, celox_design::ProcessStatus::Done.code());
            }
        }
        next.simulator.settle_imported_state()?;
        next.simulator.initialize_copies();
        next.simulator.sample_values();
        // Event baselines start with the settled value. Restore the
        // process-specific history across all prior clocks afterwards.
        Transfer::copy(&transfer.histories, from, &mut next.simulator.backend);
        let stacks = transfer.stacks(
            old,
            &roots,
            &next.simulator.program,
            next.simulator.backend.heap_mut(),
        )?;
        if !next.state.resume_processes_with_calls(
            &mut next.simulator.backend,
            &roots,
            &old.state,
            &transfer.variables.bindings,
            stacks,
        ) {
            return Err(failure("cannot install native waits"));
        }
        next.state.translate_block_calls(|kernel, call, saved| {
            transfer.block_call(kernel, call, saved, &next.simulator.program)
        })?;
        next.simulator
            .adopt_monitors(old.simulator.monitor_state(), &transfer.monitors)
            .ok_or_else(|| failure("invalid monitor registration"))?;
        next.simulator
            .adopt_waveforms(&mut old.simulator, &transfer.variables.bindings)
            .ok_or_else(|| failure("inconsistent waveform layout"))?;
        // All fallible work precedes the ownership transfer.
        let next_addrs: Vec<_> = next
            .simulator
            .backend
            .layout()
            .offsets
            .keys()
            .copied()
            .collect();
        let mut signals = std::mem::take(&mut old.simulator.signals);
        signals.rebind_transferred(
            &transfer.variables.addr_bindings,
            next_addrs,
            &next.simulator.backend,
        );
        next.simulator.signals = signals;
        std::mem::swap(old.simulator.files_mut(), next.simulator.files_mut());
        std::mem::swap(
            &mut old.simulator.stochastic_queues,
            &mut next.simulator.stochastic_queues,
        );
        next.simulator.coverage_db = std::mem::take(&mut old.simulator.coverage_db);
        next.simulator.warnings = std::mem::take(&mut old.simulator.warnings);
        next.simulator.native.service_calls = old.simulator.native.service_calls;
        Ok(next)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    impl TieredBackend {
        pub(crate) fn assert_native_image(&self, expected: &[u8]) {
            let Phase::Compiled(CompiledTier::Native(backend)) = &self.phase else {
                panic!("expected the native backend");
            };
            let code = backend.shared_code();
            assert!(!expected.is_empty());
            assert_eq!(code.code_image().len(), expected.len());
            assert!(
                code.code_image() == expected,
                "different native machine code"
            );
        }
    }

    fn run(source: &str, four: bool) -> Run {
        Simulation::from_sv_sources(vec![(source, Path::new("switch.sv"))], "Top")
            .four_state(four)
            .direct_jit(true)
            .build_tiered_run()
            .unwrap()
    }

    fn compile(sim: &mut Run) {
        sim.prepare_native_run().unwrap();
    }

    fn adopt(sim: &mut Run) {
        let before = (sim.time(), sim.next_event_time());
        sim.native_run_budget(0).unwrap();
        assert!(
            sim.simulator.backend.is_compiled(),
            "promotion error: {:?}, stops: {:?}",
            sim.simulator.backend.promotion_error(),
            sim.state.process_stops(&sim.simulator.backend)
        );
        assert_eq!((sim.time(), sim.next_event_time()), before);
        assert!(matches!(
            sim.simulator.program,
            crate::ir::SharedRuntime::Owned(_)
        ));
    }

    #[test]
    fn an_elided_wire_cannot_overwrite_the_register_it_shares() {
        use celox_design::{InstanceId, StateObjectId};
        let addr = |index| AbsoluteAddr {
            instance_id: InstanceId(1),
            var_id: StateObjectId(index),
        };
        // Model a direct register and its dead copy as separate slots.
        // Both declarations still bind to the same live native signal.
        let source = "module Top(output int count, output int unused);
                          initial begin count = 13762; unused = 0; #20 $finish; end
                      endmodule";
        let mut direct = run(source, false);
        direct.run_until(1).unwrap();
        let count = direct.signal("count");
        let unused = direct.signal("unused");
        let count_slot = direct.signal_layout(count);
        let unused_slot = direct.signal_layout(unused);
        assert_eq!(direct.get(count), 13762u32.into());
        assert_eq!(direct.get(unused), 0u32.into());
        let mut next = run(source, false);
        let home = next.signal("count");
        let home_slot = next.signal_layout(home);
        for (alias, owner) in [(addr(0), addr(1)), (addr(1), addr(0))] {
            let aliases = HashMap::from_iter([(alias, owner)]);
            let mut entries = [(alias, unused_slot), (owner, count_slot)];
            for _ in 0..2 {
                let mut variables = transfer::Variables::default();
                for (address, from) in entries {
                    variables.bind(&aliases, address, &address, (from, home_slot));
                }
                assert_eq!(variables.bindings.len(), 2);
                assert!(variables.bindings.contains(&(unused_slot, home_slot)));
                assert!(variables.bindings.contains(&(count_slot, home_slot)));
                next.simulator.backend.set(home_slot, 0u32);
                variables.copy(&direct.simulator.backend, &mut next.simulator.backend);
                assert_eq!(next.get(home), 13762u32.into());
                entries.reverse();
            }
        }
    }

    #[test]
    fn signal_ref_survives_layout_changing_native_promotion() {
        let source = r#"
            `timescale 1fs/1fs
            module Top(input logic [15:0] ext_in, output logic [15:0] acc);
                bit clk;
                always #1 clk = !clk;
                always @(posedge clk) acc <= acc + ext_in;
                initial begin acc = 16'h0010; end
            endmodule"#;
        for four in [false, true] {
            let mut sim = run(source, four);
            // Resolve SignalRefs BEFORE layout-changing direct -> native promotion.
            let ext_in = sim.signal("ext_in");
            let acc = sim.signal("acc");
            sim.modify(|io| io.set(ext_in, 3u16)).unwrap();
            sim.run_until(3).unwrap();
            let before_val = sim.get(acc);
            assert_eq!(before_val, 0x16u16.into());

            compile(&mut sim);
            adopt(&mut sim);

            // Same SignalRef handles must remain valid for reads and writes after promotion.
            assert_eq!(sim.get(acc), before_val);
            sim.modify(|io| io.set(ext_in, 5u16)).unwrap();
            sim.run_until(5).unwrap();
            assert_eq!(sim.get(acc), 0x1bu16.into());
        }
    }

    #[cfg(lazy_native_functions)]
    #[test]
    fn promoted_callers_compile_native_functions_on_demand() {
        let source = r#"
            `timescale 1fs/1fs
            module Top(output int result);
                function automatic int fact(int n);
                    if (n <= 1) return 1;
                    return n * fact(n - 1);
                endfunction
                initial begin
                    result = 5;
                    #10 result = fact(result);
                    #10 result = fact(result / 20);
                end
            endmodule"#;
        for four in [false, true] {
            let mut sim = run(source, four);
            sim.run_until(5).unwrap();
            compile(&mut sim);
            adopt(&mut sim);
            let Phase::Compiled(CompiledTier::Native(native)) = &sim.simulator.backend.phase else {
                panic!("expected native code");
            };
            let code = native.shared_code();
            let units = code
                .lazy_functions()
                .expect("the recursive function is out of line");
            assert_eq!(units.compiled(), 0);
            sim.run_until(10).unwrap();
            assert_eq!(sim.get(sim.signal("result")), 120u32.into());
            assert!(units.compiled() > 0);
            sim.run_until(20).unwrap();
            assert_eq!(sim.get(sim.signal("result")), 720u32.into());
            assert_eq!(units.interpreted_calls(), 0);
        }
    }

    #[test]
    fn promotion_installs_the_machine_code_of_the_native_compiler() {
        let source = r#"
            `timescale 1fs/1fs
            module Stage(input bit clk, input logic [15:0] d, output logic [15:0] q);
                initial q = 16'h1234;
                always @(posedge clk) q <= {q[10:0], q[15:11]} ^ d;
            endmodule
            module Top(output wire [15:0] digest);
                bit clk, slow;
                wire [15:0] a,b;
                always #1 clk = !clk;
                always #3 slow = !slow;
                // A dead nonblocking assignment must not grow the scheduler
                // or change the storage layout during promotion.
                bit enable;
                always @(clk) case (1'b1)
                    1'b1: enable <= clk;
                    1'b0: enable <= 0;
                endcase
                Stage first(clk, b + 16'd3, a);
                Stage second(slow, a ^ 16'h5a5a, b);
                assign digest = a + b + enable;
            endmodule"#;

        for four in [false, true] {
            let native = Simulation::from_sv_sources(vec![(source, Path::new("switch.sv"))], "Top")
                .four_state(four)
                .compile_native()
                .unwrap();
            let mut sim = run(source, four);
            sim.run_until(7).unwrap();
            compile(&mut sim);
            adopt(&mut sim);

            sim.simulator
                .backend
                .assert_native_image(native.program_image().code_image());
            let mut reference = native.initialize().unwrap();
            let start = sim.time();
            let before = sim.scheduler_stats().compiled_slots;
            for time in [8, 12, 31, 101] {
                reference.run_until(time).unwrap();
                sim.run_until(time).unwrap();
                // The fast clock has an event at every tick. The code
                // image alone cannot prove that the generated scheduler
                // ran any of them.
                assert_eq!(sim.scheduler_stats().compiled_slots - before, time - start);
                assert_eq!(
                    sim.get(sim.signal("digest")),
                    reference.get(reference.signal("digest"))
                );
            }
        }
    }

    #[test]
    fn forced_instance_controls_survive_native_adoption_and_release() {
        let source = r#"
            `timescale 1fs/1fs
            module Leaf(input bit clk, input logic [7:0] d, output logic [7:0] q);
                always_ff @(posedge clk) q <= d;
            endmodule
            module Top(output wire [7:0] a, b);
                bit clk;
                logic [7:0] d = 0;
                Leaf u(clk,d,a), v(clk,d,b);
                always #1 clk = !clk;
                always @(negedge clk) d = d + 1;
                initial begin
                    #2 force u.q[5:2] = 4'b1z01;
                    #2 force v.d[4:3] = 2'b11;
                    #6 release u.q[5:2];
                    #2 release v.d[4:3];
                end
            endmodule"#;
        for four in [false, true] {
            let mut reference =
                Simulation::from_sv_sources(vec![(source, Path::new("switch.sv"))], "Top")
                    .four_state(four)
                    .compile_native()
                    .unwrap()
                    .initialize()
                    .unwrap();
            let expected: Vec<_> = (0..=15)
                .map(|tick| {
                    reference.run_until(tick).unwrap();
                    ["a", "b"].map(|name| reference.get_four_state(reference.signal(name)))
                })
                .collect();
            for boundary in [1, 2, 4, 9, 10, 12] {
                let mut sim = run(source, four);
                sim.run_until(boundary).unwrap();
                compile(&mut sim);
                adopt(&mut sim);
                let before = sim.scheduler_stats().compiled_slots;
                for tick in boundary..=15 {
                    sim.run_until(tick).unwrap();
                    assert_eq!(
                        sim.scheduler_stats().compiled_slots - before,
                        tick - boundary
                    );
                    for (i, name) in ["a", "b"].into_iter().enumerate() {
                        assert_eq!(
                            sim.get_four_state(sim.signal(name)),
                            expected[tick as usize][i],
                            "{name} at {tick}, boundary {boundary}, four={four}",
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn startup_settling_keeps_inner_and_outer_event_controls_distinct() {
        let source = r#"
            `timescale 1fs/1fs
            module Top(output int r);
                bit clk, trigger;
                always #1 clk = !clk;
                initial begin #4 trigger = 1; #6 trigger = 0; end
                always @(trigger) begin
                    @(posedge clk);
                    #2;
                    r++;
                end
            endmodule"#;
        for four in [false, true] {
            // Stop in turn at the inner event, the delay and the outer wait.
            for time in [4, 6, 8] {
                let mut sim = run(source, four);
                sim.run_until(time).unwrap();
                compile(&mut sim);
                adopt(&mut sim);
                sim.run_until(16).unwrap();
                let count = if four { 2u8 } else { 3 };
                assert_eq!(
                    sim.get_four_state(sim.signal("r")),
                    (count.into(), 0u8.into())
                );
            }
        }
    }

    #[test]
    fn clocked_and_combinational_random_streams_continue_in_each_instance() {
        let source = r#"
            `timescale 1fs/1fs
            module Leaf(input bit clk, input bit [7:0] data,
                    output int a, b, c, d, e);
                always_ff @(posedge clk) begin
                    if (data[0]) a <= $urandom_range(1000);
                    b <= $random;
                end
                always @(negedge clk) c <= $urandom;
                always_comb begin
                    if (data[1]) d = $urandom;
                    else d = 99;
                end
                initial forever begin @(data); e = $urandom_range(1000); end
            endmodule
            module Top(output int a,b,c,d,e,f,g,h,i,j);
                bit fast, slow;
                bit [7:0] data;
                always #1 fast = !fast;
                always #3 slow = !slow;
                always @(posedge fast) data <= data + 1;
                Leaf first(fast,data,a,b,c,d,e);
                Leaf second(slow,data >> 1,f,g,h,i,j);
            endmodule"#;
        check_streams(source, &["a", "b", "c", "d", "e", "f", "g", "h", "i", "j"]);
    }

    #[test]
    fn bounded_draws_advance_once_per_activation_across_a_switch() {
        let source = r#"
            `timescale 1fs/1fs
            module Top(output int comb, level, latched, draw, mixed, star);
                bit clk;
                bit [7:0] data;
                always #1 clk = !clk;
                always @(posedge clk) data <= data + 1;
                always_comb comb = data + $urandom_range(1000);
                always @(data) level = data + $urandom_range(1000);
                always_latch if (data[1]) latched = data + $urandom_range(1000);
                always @(data) draw = $urandom_range(1000);
                always_comb mixed = data + $random + $urandom_range(99) + $urandom;
                always @* star = data + $random;
            endmodule"#;
        check_streams(
            source,
            &["comb", "level", "latched", "draw", "mixed", "star"],
        );
    }

    fn check_streams(source: &str, outputs: &[&str]) {
        for four in [false, true] {
            let mut native =
                Simulation::from_sv_sources(vec![(source, Path::new("switch.sv"))], "Top")
                    .four_state(four)
                    .compile_native()
                    .unwrap()
                    .initialize()
                    .unwrap();
            let mut switched = run(source, four);
            // Require every stream to advance on both sides of the switch.
            let mut changed = crate::HashSet::default();
            let mut before = HashMap::default();
            for time in 0..=70 {
                native.run_until(time).unwrap();
                switched.run_until(time).unwrap();
                if time == 35 {
                    compile(&mut switched);
                    adopt(&mut switched);
                }
                for &name in outputs {
                    let first = native.get_four_state(native.signal(name));
                    let second = switched.get_four_state(switched.signal(name));
                    if let Some(last) = before.insert(name, first.clone())
                        && last != first
                    {
                        changed.insert((name, time > 35));
                    }
                    assert_eq!(second, first, "signal {name} at {time}, four={four}");
                }
            }
            for &name in outputs {
                assert!(
                    changed.contains(&(name, false)) && changed.contains(&(name, true)),
                    "unchanged output {name}"
                );
            }
        }
    }

    #[test]
    fn final_procedures_start_their_shared_stream_at_shutdown() {
        let source = r#"
            `timescale 1fs/1fs
            module Top;
                int count;
                always #2 count++;
                initial #7 $finish;
                final $display("count %0d", count);
                final $display("draw %0d", $urandom);
                final $display("next %0d", $urandom);
            endmodule"#;
        for four in [false, true] {
            let mut native =
                Simulation::from_sv_sources(vec![(source, Path::new("switch.sv"))], "Top")
                    .four_state(four)
                    .compile_native()
                    .unwrap()
                    .initialize()
                    .unwrap();
            let mut switched = run(source, four);
            switched.run_until(3).unwrap();
            compile(&mut switched);
            adopt(&mut switched);
            native.run_until(8).unwrap();
            switched.run_until(8).unwrap();
            let events = native.drain_runtime_events();
            assert!(events.len() >= 3);
            assert_eq!(switched.drain_runtime_events(), events);
        }
    }

    #[test]
    fn independent_random_streams_continue_without_activation_frames() {
        let source = r#"
            module Leaf(output int a,b,c);
                timeunit 1ns; timeprecision 1ns;
                initial forever begin #1; a = $random; b = $urandom; end
                initial forever begin #2; c = $urandom_range(100000); end
            endmodule
            module Top(output int a,b,c,x,y,z);
                timeunit 1ns; timeprecision 1ns;
                Leaf u(a,b,c);
                Leaf v(x,y,z);
            endmodule"#;
        check_streams(source, &["a", "b", "c", "x", "y", "z"]);
    }

    #[test]
    fn unwritten_memory_elements_keep_their_implicit_initial_value() {
        let source = r#"
            module Top(output logic [7:0] a,b,c);
                timeunit 1ns; timeprecision 1ns;
                logic [7:0] mem [256];
                initial begin
                    mem[23] = 8'hd3;
                    #5;
                    a = mem[22];
                    b = mem[23];
                    c = mem[24];
                end
            endmodule"#;
        for four in [false, true] {
            let mut sim = run(source, four);
            sim.run_until(1).unwrap();
            compile(&mut sim);
            adopt(&mut sim);
            sim.run_until(5).unwrap();
            let x = if four { 255u8 } else { 0 };
            for name in ["a", "c"] {
                assert_eq!(sim.get_four_state(sim.signal(name)), (x.into(), x.into()));
            }
            assert_eq!(
                sim.get_four_state(sim.signal("b")),
                (0xd3u8.into(), 0u8.into())
            );
        }
    }

    #[test]
    fn vacuous_two_state_assertions_share_the_same_elimination() {
        let source = r#"
            `timescale 1fs/1fs
            module Top(output int r);
                bit clk;
                always #1 clk = !clk;
                always @(posedge clk) r++;
                assert property (@(posedge clk) ^r !== 1'bx);
                assert property (@(posedge clk) ^$past(r) !== 1'bx);
            endmodule"#;
        let mut sim = run(source, false);
        sim.run_until(2).unwrap();
        compile(&mut sim);
        adopt(&mut sim);
        sim.run_until(6).unwrap();
        assert_eq!(
            sim.get_four_state(sim.signal("r")),
            (3u8.into(), 0u8.into())
        );
    }

    #[test]
    fn unreachable_calls_cannot_steal_a_live_continuation() {
        for body in [
            "task automatic f; return; bump(3); endtask initial begin f(); bump(21); end",
            "initial begin begin : done disable done; bump(3); end bump(21); end",
            "initial begin forever begin break; bump(3); end bump(21); end",
            "initial begin repeat(1) begin continue; bump(3); end bump(21); end",
            "initial begin case(2) 0: bump(3); 2: bump(21); default: bump(45); endcase end",
            "initial begin if (1 + 2 == 0) bump(3); bump(21); end",
            "initial begin int i; i=0; if (i) bump(3); bump(21); end",
        ] {
            for four in [false, true] {
                let source = format!(
                    "module Top(output int value); timeunit 1ns; timeprecision 1ns;
                    task automatic bump(input int i); #5; value=i; endtask
                    {body} endmodule"
                );
                let mut sim = run(&source, four);
                sim.run_until(1).unwrap();
                sim.prepare_native_run()
                    .unwrap_or_else(|error| panic!("{body} four={four}: {error}"));
                adopt(&mut sim);
                sim.run_until(5).unwrap();
                assert_eq!(
                    sim.get(sim.signal("value")),
                    21u32.into(),
                    "{body} four={four}"
                );
            }
        }
    }

    #[test]
    fn installing_a_high_level_does_not_retrigger_a_display() {
        let source = r#"
            `timescale 1fs/1fs
            module Child(input logic c,d, output logic q);
                always @(posedge c) q <= d;
                always @(q) $display("changed %b", q);
            endmodule
            module Top(output wire q);
                bit c,d;
                Child child(c,d,q);
                always #1 c=!c;
                always #8 d=!d;
            endmodule"#;
        for timed in [false, true] {
            let source = if timed {
                source.replace(r#""changed %b", q"#, r#""changed %0d %b", $time, q"#)
            } else {
                source.to_owned()
            };
            for four in [false, true] {
                for boundary in [9, 10, 15] {
                    let mut sim = run(&source, four);
                    sim.run_until(boundary).unwrap();
                    assert_eq!(sim.get(sim.signal("q")), 1u8.into());
                    let _ = sim.drain_runtime_events();
                    compile(&mut sim);
                    adopt(&mut sim);
                    sim.run_until(16).unwrap();
                    assert_eq!(sim.get(sim.signal("q")), 1u8.into());
                    assert_eq!(
                        sim.drain_runtime_events(),
                        Vec::new(),
                        "four={four} timed={timed} time={boundary}"
                    );
                    sim.run_until(18).unwrap();
                    assert_eq!(sim.get(sim.signal("q")), 0u8.into());
                    assert_eq!(
                        sim.drain_runtime_events(),
                        [crate::RuntimeEvent::Display {
                            message: if timed {
                                b"changed 17 0".to_vec()
                            } else {
                                b"changed 0".to_vec()
                            }
                        }]
                    );
                }
            }
        }
    }

    #[test]
    fn an_active_monitor_follows_its_statement_across_a_switch() {
        let mut sim = run(
            r#"
            module Top;
                timeunit 1ns; timeprecision 1ns;
                bit [3:0] value;
                initial begin
                    begin : done disable done; $monitor("dead: %0d", value); end
                    $monitor("live: %0d", value);
                    #4; value = 3;
                end
            endmodule"#,
            true,
        );
        sim.run_until(1).unwrap();
        let display = |text: &str| crate::RuntimeEvent::Display {
            message: text.as_bytes().to_vec(),
        };
        assert_eq!(sim.drain_runtime_events(), vec![display("live: 0")]);
        compile(&mut sim);
        adopt(&mut sim);
        sim.run_until(5).unwrap();
        assert_eq!(sim.drain_runtime_events(), vec![display("live: 3")]);
    }

    #[test]
    fn an_unreachable_request_does_not_renumber_a_blocked_one() {
        for (object, request, release) in [
            ("semaphore s = new(0);", "s.get(1);", "s.put(1);"),
            ("mailbox #(int) s = new;", "s.get(tmp);", "s.put(21);"),
        ] {
            let source = format!(
                "module Top(output int result);
                timeunit 1ns; timeprecision 1ns;
                {object} int tmp=21;
                initial begin
                    begin : done disable done; {request} end
                    {request} result = tmp;
                end
                initial begin #5; {release} end
                endmodule"
            );
            let mut sim = run(&source, false);
            sim.run_until(1).unwrap();
            compile(&mut sim);
            adopt(&mut sim);
            sim.run_until(6).unwrap();
            assert_eq!(sim.get(sim.signal("result")), 21u32.into(), "{object}");
        }
    }

    #[test]
    fn compiler_failure_cannot_grant_more_direct_slots() {
        let mut sim = run(
            "module Top; timeunit 1ns; timeprecision 1ns; bit v; always #1 v = !v; endmodule",
            false,
        );
        let Promotion::Staging(worker) = &mut sim.simulator.backend.promotion else {
            panic!("missing compiler");
        };
        worker.cancel.cancel();
        worker.request();
        // Wait for the cancellation as a caller polling at a slot boundary would.
        while !worker.compiler.as_ref().unwrap().is_finished() {
            std::thread::yield_now();
        }
        for _ in 0..2 {
            assert!(sim.native_run_budget(128).is_err());
            assert_eq!(
                sim.native_run_status().0,
                crate::TieredPromotionStatus::Failed
            );
        }
        assert_eq!(sim.time(), 0);
    }

    #[test]
    fn switching_keeps_the_open_waveform_and_its_selection() {
        for four in [false, true] {
            for mode in ["host", "all", "source", "paused", "pending"] {
                let dir = tempfile::tempdir().unwrap();
                let path = dir.path().join("wave.vcd");
                let effects = match mode {
                    "host" => "",
                    "all" => "$dumpvars(0, Top);",
                    "paused" => "$dumpvars(0, Top.value); #1; $dumpoff; #4; $dumpon;",
                    "pending" => "#5; $dumpvars(0, Top.value);",
                    _ => "$dumpvars(0, Top.value);",
                };
                let configure = if mode == "host" {
                    String::new()
                } else {
                    format!(
                        r#"initial begin $dumpfile("{}"); {effects} end"#,
                        path.display()
                    )
                };
                let source = format!(
                    r#"
                    module Top(output int value, output bit other);
                        timeunit 1ns; timeprecision 1ns;
                        {configure}
                        initial repeat (3) @(negedge other);
                        assert property (@(posedge other) 1'b1 |=> value == $past(value) + 2);
                        always #1 begin value++; other = ~other; end
                    endmodule"#
                );
                let make = || {
                    let builder =
                        Simulation::from_sv_sources(vec![(&source, Path::new("trace.sv"))], "Top")
                            .four_state(four)
                            .direct_jit(true);
                    let builder = if mode == "host" {
                        builder.vcd(&path)
                    } else {
                        builder
                    };
                    builder.build_tiered_run().unwrap()
                };
                let mut baseline = make();
                baseline.run_until(8).unwrap();
                baseline.finish_outputs().unwrap();
                drop(baseline);
                let reference = std::fs::read_to_string(&path).unwrap();
                assert!(reference.contains("#8\n"), "{reference}");
                assert!(!reference.contains("$repeat["), "{reference}");
                assert!(!reference.contains(" sampled@"), "{reference}");
                assert!(!reference.contains(" history@"), "{reference}");
                assert_eq!(
                    reference.contains(" other $end"),
                    matches!(mode, "host" | "all")
                );
                std::fs::remove_file(&path).unwrap();
                let mut sim = make();
                sim.run_until(3).unwrap();
                compile(&mut sim);
                adopt(&mut sim);
                sim.run_until(8).unwrap();
                sim.finish_outputs().unwrap();
                let result = std::fs::read_to_string(&path).unwrap();
                // Only the wall-clock date may differ.
                let records = |text: &str| text.find("$version").unwrap();
                assert_eq!(
                    &result[records(&result)..],
                    &reference[records(&reference)..],
                    "mode={mode} four={four}"
                );
            }
        }
    }

    #[test]
    fn equal_delays_in_different_arms_resume_at_their_own_statements() {
        for four in [false, true] {
            for (input, expected) in [(0, 31u32), (1, 41u32)] {
                let source = format!(
                    r#"
                    `timescale 1fs/1fs
                    module Input(output logic choice);
                        initial begin choice = 0; #1 choice = 1'b{input}; end
                    endmodule
                    module Top(output logic [31:0] value);
                        wire choice;
                        Input dut(choice);
                        initial begin
                            value = 1;
                            #2;
                            if (choice) begin #10; value = value + 40; end
                            else begin #10; value = value + 30; end
                            #10;
                            value = value + 100;
                        end
                    endmodule
                "#
                );
                let mut sim = run(&source, four);
                sim.run_until(2).unwrap();
                assert_eq!(sim.next_event_time(), Some(12));
                compile(&mut sim);
                adopt(&mut sim);
                sim.run_until(12).unwrap();
                assert_eq!(sim.get(sim.signal("value")), expected.into());
                sim.run_until(22).unwrap();
                assert_eq!(sim.get(sim.signal("value")), (expected + 100).into());
            }
        }
    }

    #[test]
    fn a_live_case_arm_keeps_its_delay_across_promotion() {
        let source = r#"
            `timescale 1fs/1fs
            module Top(output bit [7:0] value);
                initial begin
                    // The last, unsigned label zero extends the selector.
                    case (2'sb11)
                        4'shf: #2 value = 1;
                        4'sh3: #5 value = 2;
                        8'd3:  #7 value = 3;
                    endcase
                    case (4'b1xz0)
                        4'b1zx0: #1 value = 4;
                        4'b1xz0: #3 value = value + 8;
                    endcase
                end
            endmodule"#;
        for four in [false, true] {
            for boundary in [1, 6] {
                let mut sim = run(source, four);
                sim.run_until(boundary).unwrap();
                compile(&mut sim);
                adopt(&mut sim);
                assert_eq!(
                    sim.next_event_time(),
                    Some(if boundary < 5 { 5 } else { 8 })
                );
                sim.run_until(7).unwrap();
                assert_eq!(sim.get(sim.signal("value")), 2u8.into());
                sim.run_until(8).unwrap();
                assert_eq!(sim.get(sim.signal("value")), 10u8.into());
            }
        }
    }

    #[test]
    fn a_false_level_wait_rechecks_before_running_once() {
        let source = r#"
            `timescale 1fs/1fs
            module Top(output logic [7:0] count);
                logic [2:0] phase;
                initial begin phase = 0; #2 phase = 1; #2 phase = 2; #2 phase = 3; end
                initial begin
                    count = 0;
                    wait (phase >= 2);
                    count = count + 1;
                    #5;
                    count = count + 8;
                end
            endmodule"#;
        for four in [false, true] {
            for boundary in [0, 2, 4] {
                let mut sim = run(source, four);
                sim.run_until(boundary).unwrap();
                compile(&mut sim);
                adopt(&mut sim);
                if boundary < 4 {
                    sim.run_until(3).unwrap();
                    assert_eq!(sim.get(sim.signal("count")), 0u8.into());
                }
                sim.run_until(6).unwrap();
                assert_eq!(sim.get(sim.signal("count")), 1u8.into());
                sim.run_until(9).unwrap();
                assert_eq!(sim.get(sim.signal("count")), 9u8.into());
            }
        }
    }

    #[test]
    fn dynamic_timer_preserves_its_deadline_when_its_operand_changes() {
        let source = r#"
            `timescale 1fs/1fs
            module Top(output logic [7:0] count);
                int ticks;
                initial begin
                    count = 0;
                    ticks = 9;
                    #1;
                    #(ticks);
                    count = 12;
                    #(ticks);
                    count = 24;
                end
                initial begin #3; ticks = 4; end
            endmodule"#;
        for four in [false, true] {
            let mut sim = run(source, four);
            sim.run_until(3).unwrap();
            assert_eq!(sim.next_event_time(), Some(10));
            compile(&mut sim);
            adopt(&mut sim);
            sim.run_until(10).unwrap();
            assert_eq!(sim.get(sim.signal("count")), 12u8.into());
            sim.run_until(14).unwrap();
            assert_eq!(sim.get(sim.signal("count")), 24u8.into());
        }
    }

    #[test]
    fn a_timer_and_two_successive_edges_keep_their_absolute_wakeups() {
        let source = r#"
            `timescale 1fs/1fs
            module Oscillator(output logic clk);
                initial clk = 0;
                always #5 clk = ~clk;
            endmodule
            module Top(output logic [7:0] count);
                wire clk;
                Oscillator dut(clk);
                initial begin
                    count = 0;
                    @(posedge clk) count = 3;
                    @(negedge clk) count = count + 4;
                    @(posedge clk) count = count + 8;
                end
            endmodule"#;
        for four in [false, true] {
            for (time, expected) in [(5, 3u8), (10, 7u8)] {
                let mut sim = run(source, four);
                sim.run_until(time).unwrap();
                assert_eq!(sim.get(sim.signal("count")), expected.into());
                compile(&mut sim);
                adopt(&mut sim);
                sim.run_until(15).unwrap();
                assert_eq!(sim.get(sim.signal("count")), 15u8.into());
            }
        }
    }

    #[test]
    fn a_startup_value_and_live_heap_handle_survive_the_switch() {
        let mut sim = run(
            r#"
            `timescale 1fs/1fs
            module Top(output logic [7:0] value);
                initial begin value = 2; #1 value = 13; #3 value = value + 1; end
            endmodule"#,
            true,
        );
        sim.run_until(1).unwrap();
        let handle = sim
            .simulator
            .backend
            .heap_mut()
            .intern(b"created while running");
        compile(&mut sim);
        assert_eq!(
            sim.native_run_status().0,
            crate::TieredPromotionStatus::Pending
        );
        sim.native_run_budget(13).unwrap();
        assert_eq!(
            sim.native_run_status().0,
            crate::TieredPromotionStatus::Promoted
        );
        assert_eq!(sim.native_run_timing().unwrap().0, 13);
        assert_eq!(
            sim.simulator.backend.heap().string(handle),
            b"created while running"
        );
        sim.run_until(4).unwrap();
        assert_eq!(sim.get(sim.signal("value")), 14u8.into());
    }

    #[test]
    fn a_timed_standalone_scope_can_also_switch() {
        let mut sim = run(
            r#"
            `timescale 1fs/1fs
            module Top(output logic [7:0] value);
                initial begin value = 0; #3 value = 1; #2 value = 42; end
            endmodule"#,
            false,
        );
        sim.run_until(3).unwrap();
        assert_eq!(sim.get(sim.signal("value")), 1u8.into());
        compile(&mut sim);
        adopt(&mut sim);
        sim.run_until(5).unwrap();
        assert_eq!(sim.get(sim.signal("value")), 42u8.into());
    }

    #[test]
    fn every_member_of_a_shared_edge_wait_resumes() {
        let mut source = String::from(
            r#"
            `timescale 1fs/1fs
            module Bank(input logic [3:0] clk, output bit [7:0] a, b, c);
                always @(posedge clk[1]) a <= a + 1;
                always @(posedge clk[1]) b <= b + 2;
                always @(posedge clk[1]) c <= c + 3;
            endmodule
            module Top(output wire [7:0] a, b, c);
                bit [3:0] clk;
                always #2 clk = ~clk;
                Bank bank(clk, a, b, c);
        "#,
        );
        // Exercise the same private-wire optimization as a wide hierarchy.
        for i in 0..64 {
            source.push_str(&format!("wire w{i} = ~clk[0]; "));
        }
        source.push_str("endmodule");
        for four in [false, true] {
            let mut sim =
                Simulation::from_sv_sources(vec![(&source, Path::new("clock.sv"))], "Top")
                    .four_state(four)
                    .dead_store_policy(crate::DeadStorePolicy::PreserveTopPorts)
                    .direct_jit(true)
                    .build_tiered_run()
                    .unwrap();
            let Promotion::Staging(worker) = &sim.simulator.backend.promotion else {
                panic!("expected a staged compiler")
            };
            let direct = worker.direct.as_ref().unwrap();
            assert!(std::ptr::eq(
                direct.layout.as_ref(),
                sim.simulator.backend.layout()
            ));
            let owners = &direct.projection.wait_owner;
            assert_eq!(
                owners
                    .iter()
                    .enumerate()
                    .filter(|&(i, &owner)| i != owner)
                    .count(),
                2,
                "{owners:?}"
            );
            sim.run_until(2).unwrap();
            assert_eq!(sim.get(sim.signal("c")), 3u8.into());
            compile(&mut sim);
            adopt(&mut sim);
            sim.run_until(10).unwrap();
            assert_eq!(sim.get(sim.signal("a")), 3u8.into());
            assert_eq!(sim.get(sim.signal("b")), 6u8.into());
            assert_eq!(sim.get(sim.signal("c")), 9u8.into());
        }
    }

    #[test]
    fn replacing_a_wait_requires_the_matching_driver_and_suspension() {
        let source = r#"
            `timescale 1fs/1fs
            module Tick(output logic clk);
                initial clk = 0;
                always #2 clk = ~clk;
            endmodule
            module Top(output logic [7:0] value);
                wire clk;
                Tick tick(clk);
                always @* if (clk) value = 7; else value = 13;
            endmodule"#;
        for four in [false, true] {
            let mut sim = run(source, four);
            sim.run_until(2).unwrap();
            let stops = sim.state.process_stops(&sim.simulator.backend).unwrap();
            compile(&mut sim);
            let Promotion::Staging(worker) = &mut sim.simulator.backend.promotion else {
                panic!("expected a staged compiler")
            };
            let image = worker.ready.as_mut().unwrap();
            image
                .transfer
                .resume(&stops, |id| sim.state.activation_kernel(id))
                .unwrap();
            let mut corrupt = stops.clone();
            let wait = corrupt
                .iter_mut()
                .find_map(|stop| match stop {
                    ProcessStop::Event { site, .. } => Some(site),
                    _ => None,
                })
                .expect("direct wildcard process");
            *wait += 1;
            assert!(
                image
                    .transfer
                    .resume(&corrupt, |id| sim.state.activation_kernel(id))
                    .is_err()
            );
            adopt(&mut sim);
            assert_eq!(sim.get(sim.signal("value")), 7u8.into());
            sim.run_until(4).unwrap();
            assert_eq!(sim.get(sim.signal("value")), 13u8.into());
        }
    }

    #[test]
    fn detached_children_keep_the_call_that_evaluated_each_argument() {
        let source = r#"
            `timescale 1fs/1fs
            module Top(output int sum, results);
                function automatic int launch(input int x);
                    fork begin #3; sum += x; end join_none
                    return x;
                endfunction
                function automatic int pair(input int a = launch(3), input int b = launch(7));
                    return 10 * a + b;
                endfunction
                initial begin
                    sum = 0;
                    results = pair(1, 2);
                    results += pair();
                    results += pair(launch(5), );
                    results += pair(.b(launch(11)));
                    #6;
                end
            endmodule"#;
        for four in [false, true] {
            let mut sim = run(source, four);
            sim.run_until(1).unwrap();
            assert_eq!(sim.get(sim.signal("results")), 147u32.into());
            assert_eq!(sim.get(sim.signal("sum")), 0u32.into());
            compile(&mut sim);
            adopt(&mut sim);
            sim.run_until(4).unwrap();
            assert_eq!(sim.get(sim.signal("sum")), 36u32.into());
            assert_eq!(sim.get(sim.signal("results")), 147u32.into());
        }
    }

    #[test]
    fn timed_descendants_keep_the_same_frames_for_recursive_and_direct_callers() {
        let source = r#"
            `timescale 1fs/1fs
            module Top(output int a, b);
                event kick;
                task automatic read(input int value, output int result);
                    int held = value;
                    @kick;
                    result = held + 1;
                endtask
                task automatic twice(input int n, output int y);
                    int tmp;
                    read(n, tmp);
                    read(tmp, y);
                endtask
                task automatic descend(input int depth);
                    if (depth > 0) begin
                        descend(depth-1);
                        #1;
                        a++;
                    end else twice(10, a);
                endtask
                int n = 2;
                initial descend(n);
                initial #1 twice(20, b);
                initial begin #4; ->kick; #3; ->kick; end
            endmodule"#;
        for four in [false, true] {
            for boundary in [0, 2, 5, 8] {
                let mut sim = run(source, four);
                sim.run_until(boundary).unwrap();
                assert!(!sim.simulator.backend.is_compiled());
                compile(&mut sim);
                adopt(&mut sim);
                sim.run_until(10).unwrap();
                assert_eq!(sim.get(sim.signal("a")), 14u8.into());
                assert_eq!(sim.get(sim.signal("b")), 22u8.into());
            }
        }
    }

    #[test]
    fn recursive_timers_keep_distinct_callers_and_repeat_counts() {
        let source = r#"
            `timescale 1fs/1fs
            module Top(output int a, b);
                task automatic down(input int n, output int r);
                    int below;
                    int mine = n * 3;
                    if (n == 0) begin
                        repeat (8) #1;
                        r = 1;
                        return;
                    end
                    #(n) down(n - 1, below);
                    #1 r = below * 2 + mine;
                endtask
                int k = 3;
                initial down(k, a);
                initial #2 down(k-1,b);
            endmodule"#;
        for four in [false, true] {
            for boundary in [0, 3, 7, 14, 16] {
                let mut sim = run(source, four);
                sim.run_until(boundary).unwrap();
                assert!(!sim.simulator.backend.is_compiled());
                compile(&mut sim);
                adopt(&mut sim);
                sim.run_until(17).unwrap();
                assert_eq!(sim.get(sim.signal("a")), 41u8.into());
                assert_eq!(sim.get(sim.signal("b")), 16u8.into());
            }
        }
    }

    #[test]
    fn mailbox_selects_keep_the_call_time_index_across_promotion() {
        let source = r#"
            `timescale 1fs/1fs
            module Top(output int first, second, calls);
                mailbox #(int) m = new;
                int i = 1;
                int array[2];
                int words[2][3];
                function automatic int idx();
                    calls++;
                    return i;
                endfunction
                initial begin
                    m.peek(array[idx()]);
                    first = array[1];
                end
                initial begin
                    m.peek(words[i][idx() + 1]);
                    second = words[1][2];
                end
                initial begin
                    #1 i = 0;
                    #2 m.put(int'(42));
                end
            endmodule"#;
        for four in [false, true] {
            let mut sim = run(source, four);
            sim.run_until(1).unwrap();
            compile(&mut sim);
            adopt(&mut sim);
            sim.run_until(3).unwrap();
            for (name, expected) in [("first", 42u8), ("second", 42), ("calls", 2)] {
                assert_eq!(sim.get(sim.signal(name)), expected.into(), "{name}");
            }
        }
    }

    #[test]
    fn mailbox_destinations_keep_owners_and_keys_across_promotion() {
        let source = r#"
            `timescale 1fs/1fs
            module Top(output int got, neighbor, other, nested, calls);
                class Row;
                    int data[2];
                endclass
                Row row, original;
                int values[string][int];
                string key = "live";
                int index = 1;
                mailbox m = new;
                function automatic int position();
                    calls++;
                    return index;
                endfunction
                initial begin
                    row = new;
                    original = row;
                    m.peek(row.data[position()]);
                    got = original.data[1];
                    neighbor = original.data[0];
                    other = row.data[1];
                end
                initial begin
                    values["live"][4] = 0;
                    m.peek(values[key][4]);
                    nested = values["live"][4];
                end
                initial begin
                    #1 original.data[0] = 87;
                    row = new;
                    index = 0;
                    key = "other";
                    #2 m.put(int'(42));
                end
            endmodule"#;
        for four in [false, true] {
            let mut sim = run(source, four);
            sim.run_until(1).unwrap();
            compile(&mut sim);
            adopt(&mut sim);
            sim.run_until(3).unwrap();
            for (name, expected) in [
                ("got", 42u8),
                ("neighbor", 87),
                ("other", 0),
                ("nested", 42),
                ("calls", 1),
            ] {
                assert_eq!(sim.get(sim.signal(name)), expected.into(), "{name}");
            }
        }
    }

    #[test]
    fn mailbox_destination_keeps_the_original_wide_key_across_promotion() {
        let source = r#"
            `timescale 1fs/1fs
            module Top(output int entered, other, calls, old);
                typedef bit [128:0] Index;
                class C;
                    int values[Index];
                endclass
                C obj, original;
                int i = -3;
                mailbox m = new;
                function automatic int index();
                    calls++;
                    return i;
                endfunction
                initial begin
                    obj = new;
                    original = obj;
                    obj.values[Index'(-3)] = 1;
                    obj.values[1] = 23;
                    m.get(obj.values[index()]);
                    entered = original.values[129'h1_ffff_ffff_ffff_ffff_ffff_ffff_ffff_fffd];
                    old = original.values[1];
                    other = obj.values.num();
                end
                initial begin
                    #1 i = 1;
                    obj = new;
                    #1 m.put(int'(42));
                end
            endmodule"#;
        for four in [false, true] {
            let mut sim = run(source, four);
            sim.run_until(1).unwrap();
            compile(&mut sim);
            adopt(&mut sim);
            sim.run_until(3).unwrap();
            for (name, expected) in [("entered", 42u8), ("old", 23), ("calls", 1), ("other", 0)] {
                assert_eq!(sim.get(sim.signal(name)), expected.into(), "{name}");
            }
        }
    }

    #[test]
    fn mailbox_retries_keep_element_references_across_promotion() {
        let source = r#"
            `timescale 1fs/1fs
            module Top(output int first, second, replaced, resized);
                mailbox m = new;
                int q[$], dropped[$], array[];
                initial begin
                    q.push_back(1);
                    q.push_back(2);
                    q.push_back(3);
                    m.peek(q[1]);
                    first = q[0];
                    second = q[1];
                end
                initial begin
                    dropped.push_back(4);
                    m.peek(dropped[0]);
                    replaced = dropped[0];
                end
                initial begin
                    array = new[1];
                    m.peek(array[0]);
                    resized = array[0];
                end
                initial begin
                    #1 void'(q.pop_front());
                    dropped.delete(0);
                    dropped.push_back(5);
                    array = new[2];
                    array[0] = 9;
                    #2 m.put(int'(42));
                end
            endmodule"#;
        for four in [false, true] {
            let mut sim = run(source, four);
            sim.run_until(1).unwrap();
            compile(&mut sim);
            adopt(&mut sim);
            sim.run_until(3).unwrap();
            for (name, expected) in [
                ("first", 42u8),
                ("second", 3),
                ("replaced", 5),
                ("resized", 9),
            ] {
                assert_eq!(sim.get(sim.signal(name)), expected.into(), "{name}");
            }
        }
    }

    #[test]
    fn recursive_mailbox_retry_keeps_the_evaluated_handle() {
        let source = r#"
            `timescale 1fs/1fs
            module Top(output int ans);
                int n=3;
                mailbox #(int) m=new;
                task automatic receive(input int k, output int r);
                    int s;
                    if (k>0) begin
                        receive(k-1,s);
                        r=s+2*k;
                    end else m.get(r);
                endtask
                initial receive(n,ans);
                initial #20 m.put(2);
            endmodule"#;
        for four in [false, true] {
            let mut sim = run(source, four);
            sim.run_until(0).unwrap();
            compile(&mut sim);
            adopt(&mut sim);
            sim.run_until(20).unwrap();
            assert_eq!(sim.get(sim.signal("ans")), 14u8.into());
        }
    }

    #[test]
    fn recursive_forks_share_only_the_captured_cell() {
        for four in [false, true] {
            let bits = if four {
                "13'b10zzx10xx0110"
            } else {
                "13'b1011010010110"
            };
            let source = format!(
                r#"
                `timescale 1fs/1fs
                module Top(output int ans);
                    class Cell;
                        int value = 3;
                    endclass
                    int n = 2;
                    task automatic rec(input int k, output int r);
                        Cell c = new;
                        logic [12:0] v = {bits};
                        if (k > 0) begin
                            int child;
                            rec(k - 1, child);
                            // The caller still owns its original cell.
                            if (v !== {bits} || c.value != 3) $fatal;
                            r = child + 1;
                        end else begin
                            fork
                                begin
                                    #5;
                                    if (v !== {bits}) $fatal;
                                    c.value = 4;
                                    v = 2;
                                end
                                #10 v = v + c.value;
                            join
                            r = v * 2;
                        end
                    endtask
                    initial rec(n, ans);
                endmodule"#
            );
            for boundary in [0, 5] {
                let mut sim = run(&source, four);
                sim.run_until(boundary).unwrap();
                compile(&mut sim);
                adopt(&mut sim);
                sim.run_until(10).unwrap();
                assert_eq!(sim.get(sim.signal("ans")), 14u8.into());
            }
        }
    }

    #[test]
    fn borrowed_locals_follow_suspended_recursion_into_the_native_frame() {
        let source = r#"
            `timescale 1fs/1fs
            module Top(output int ans);
                task automatic update(input int n, ref int result);
                    int child = 99;
                    if (n == 0) begin #10; result = 1; end
                    else begin
                        update(n - 1, child);
                        result = child + 3;
                    end
                endtask
                initial update(3, ans);
            endmodule"#;
        for four in [false, true] {
            for promote in [false, true] {
                let mut sim = run(source, four);
                sim.run_until(5).unwrap();
                if promote {
                    compile(&mut sim);
                    adopt(&mut sim);
                }
                sim.run_until(10).unwrap();
                assert_eq!(sim.get(sim.signal("ans")), 10u8.into());
            }
        }
    }

    #[test]
    fn suspended_references_keep_their_container_cells_and_owners() {
        let source = r#"
            `timescale 1fs/1fs
            module Top(output int moved, neighbor, original, replaced);
                class Data;
                    int a[];
                endclass
                Data d, saved;
                int q[$];
                task automatic update(ref int v, ref int prop);
                    #3 v += 7;
                    prop += 9;
                endtask
                initial begin
                    q.push_back(1);
                    q.push_back(2);
                    q.push_back(3);
                    d = new;
                    saved = d;
                    d.a = new[1];
                    d.a[0] = 5;
                    update(q[1], d.a[0]);
                    moved = q[0];
                    neighbor = q[1];
                    original = saved.a[0];
                    replaced = d.a[0];
                end
                initial begin
                    #1 void'(q.pop_front());
                    d = new;
                    d.a = new[1];
                    d.a[0] = 17;
                end
            endmodule"#;
        for four in [false, true] {
            let mut sim = run(source, four);
            sim.run_until(1).unwrap();
            compile(&mut sim);
            adopt(&mut sim);
            sim.run_until(3).unwrap();
            for (name, expected) in [
                ("moved", 9u8),
                ("neighbor", 3),
                ("original", 14),
                ("replaced", 17),
            ] {
                assert_eq!(sim.get(sim.signal(name)), expected.into(), "{name}");
            }
        }
    }

    #[test]
    fn suspended_references_keep_their_original_objects_and_positions() {
        let cases = [
            (
                r#"
                task automatic add(int depth, ref int x, ref int y);
                    if (!depth) begin #10; x += 2; y += 5; end
                    else add(depth-1, y, x);
                endtask
                task automatic start();
                    int a=1, b=1;
                    add(3, a, b);
                    ans = a*10+b;
                endtask
                initial start();
            "#,
                63,
            ),
            (
                r#"
                task automatic rec(int n, ref int x);
                    int part=0;
                    if (!n) begin #10; x+=5; end
                    else begin
                        fork
                            begin #6; part=12; end
                            rec(n-1, part);
                        join
                        x+=part;
                    end
                endtask
                initial rec(2,ans);
            "#,
                29,
            ),
            (
                r#"
                int a[2], i = 0;
                function automatic int bump(); i++; return 2-i; endfunction
                task automatic update(input int n, ref int x);
                    if (!n) begin #10; x=9; end
                    else begin update(bump(),a[i]); x=7; end
                endtask
                initial begin
                    update(bump(),a[i]);
                    ans=10*a[0]+a[1];
                end
            "#,
                79,
            ),
            (
                r#"
                class Item; int x; endclass
                Item a = new, b = new, old;
                task automatic update(int n, ref int x, ref int y);
                    if (n == 0) begin #10; x = 3; y = 5; end
                    else begin update(n - 1, y, x); x++; end
                endtask
                initial begin
                    old = a;
                    update(3, a.x, b.x);
                    ans = 10 * old.x + b.x;
                end
                initial #4 a = new;
            "#,
                74u8,
            ),
            (
                r#"
                int a[3], i = 0;
                task automatic update(int n, ref int x);
                    if (n == 0) begin #10; x = 12; end
                    else begin update(n - 1, x); x++; end
                endtask
                initial begin update(2, a[i]); ans = a[0]; end
                initial #4 i = 1;
            "#,
                14,
            ),
            (
                r#"
                int a[3];
                task automatic update(int n, ref int x);
                    if (n == 0) begin #10; x = 12; end
                    else begin update(n - 1, a[n - 1]); x++; end
                endtask
                initial begin
                    update(2, a[2]);
                    ans = a[0] + 10 * a[1] + 100 * a[2];
                end
            "#,
                122,
            ),
            (
                r#"
                bit i = 1;
                int a[8];
                task automatic update(int n, ref int x);
                    if (n == 0) begin #10; x = 12; end
                    else begin update(n - 1, a[n + 4]); x++; end
                endtask
                initial begin
                    update(1, a[i]);
                    ans = a[1] + 10 * a[5];
                end
            "#,
                121,
            ),
            (
                r#"
                int a[3], b[3];
                task automatic update(int n, ref int x, ref int y);
                    if (n == 0) begin #10; x = 3; y = 5; end
                    else begin update(.y(x), .n(n - 1), .x(y)); x++; end
                endtask
                initial begin
                    update(3, a[1], b[2]);
                    ans = 10 * a[1] + b[2];
                end
            "#,
                74,
            ),
        ];
        for (body, expected) in cases {
            let source =
                format!("`timescale 1fs/1fs\nmodule Top(output int ans); {body} endmodule");
            for four in [false, true] {
                for promote in [false, true] {
                    let mut sim = run(&source, four);
                    sim.run_until(5).unwrap();
                    if promote {
                        compile(&mut sim);
                        adopt(&mut sim);
                    }
                    sim.run_until(10).unwrap();
                    assert_eq!(
                        sim.get(sim.signal("ans")),
                        expected.into(),
                        "{source}, four={four}, promote={promote}"
                    );
                }
            }
        }
    }

    #[test]
    fn recursive_ref_survives_a_mailbox_a_property_wait_and_a_timer() {
        let source = r#"
            `timescale 1fs/1fs
            module Top(output int ans);
                class Data;
                    int val = 14;
                    bit ready;
                    task wait_ready;
                        @(ready);
                    endtask
                endclass
                class Driver;
                    mailbox #(Data) q = new;
                    bit reset;
                    task read_result(ref Data item);
                        item.wait_ready();
                        #4 ans = item.val;
                    endtask
                    task consumer(int k);
                        Data item;
                        if (k > 0) begin
                            consumer(k - 1);
                            return;
                        end
                        fork
                            begin q.get(item); read_result(item); end
                            @(reset);
                        join_any
                        disable fork;
                    endtask
                endclass
                Driver d = new;
                Data data = new;
                int n = 2;
                initial d.consumer(n);
                initial begin #10 d.q.put(data); #4 data.ready = 1; end
            endmodule"#;
        for four in [false, true] {
            for boundary in [0, 10, 14] {
                let mut sim = run(source, four);
                sim.run_until(boundary).unwrap();
                compile(&mut sim);
                adopt(&mut sim);
                sim.run_until(17).unwrap();
                assert_eq!(sim.get(sim.signal("ans")), 0u8.into());
                sim.run_until(18).unwrap();
                assert_eq!(sim.get(sim.signal("ans")), 14u8.into());
            }
        }
    }

    #[test]
    fn recursive_repeat_keeps_a_counter_per_invocation() {
        let source = r#"
            `timescale 1fs/1fs
            module Top(output int ans);
                int n=3;
                task automatic rec(input int k, output int r);
                    int s;
                    r=0;
                    if (k>0) repeat (2) begin
                        rec(k-1,s);
                        r=r+s+1;
                    end else #1;
                endtask
                initial rec(n,ans);
            endmodule"#;
        for four in [false, true] {
            for boundary in [0, 3, 5, 8] {
                let mut sim = run(source, four);
                sim.run_until(boundary).unwrap();
                if boundary != 8 {
                    compile(&mut sim);
                    adopt(&mut sim);
                    sim.run_until(8).unwrap();
                }
                assert_eq!(sim.get(sim.signal("ans")), 14u8.into());
            }
        }
    }

    #[test]
    fn recursive_event_controls_sample_pulses_before_the_writer_continues() {
        let source = r#"
            `timescale 1fs/1fs
            module Top(output int count);
                bit flag;
                wire [1:0] bus;
                assign bus = {1'b0, flag};
                task automatic watch(input int n);
                    int index = 0;
                    if (n == 0) begin
                        repeat (3) begin
                            @(posedge bus[index]);
                            count++;
                        end
                    end else watch(n - 1);
                endtask
                int depth = 2;
                initial watch(depth);
                initial begin
                    #5; flag = 1; flag = 0;
                    #5; flag <= 1; flag <= 0;
                    #5; flag = 1; flag = 0;
                end
            endmodule"#;
        for four in [false, true] {
            for boundary in [0, 6, 11] {
                let mut sim = run(source, four);
                sim.run_until(boundary).unwrap();
                compile(&mut sim);
                adopt(&mut sim);
                sim.run_until(16).unwrap();
                assert_eq!(sim.get(sim.signal("count")), 3u8.into());
            }
        }
    }

    #[test]
    fn disabled_blocks_do_not_interrupt_another_instance_of_the_same_module() {
        let source = r#"
            `timescale 1fs/1fs
            module Leaf(input bit first, output int done);
                task automatic run();
                    begin : work
                        if (first) begin #6; disable work; end
                        else #15;
                    end
                    done = $time;
                endtask
                // Let the input ports settle before sampling first.
                initial #1 run();
            endmodule
            module Top(output wire [31:0] a, b);
                Leaf left(1'b1, a);
                Leaf right(1'b0, b);
            endmodule"#;
        for four in [false, true] {
            for boundary in [0, 6, 7, 12] {
                let mut sim = run(source, four);
                sim.run_until(boundary).unwrap();
                compile(&mut sim);
                adopt(&mut sim);
                sim.run_until(20).unwrap();
                assert_eq!(
                    sim.get(sim.signal("a")),
                    7u8.into(),
                    "four={four} at {boundary}"
                );
                assert_eq!(
                    sim.get(sim.signal("b")),
                    16u8.into(),
                    "four={four} at {boundary}"
                );
            }
        }
    }

    #[test]
    fn disabled_blocks_skip_nested_calls_after_native_promotion() {
        let source = r#"
            `timescale 1fs/1fs
            module Top(output int late, finished);
                task automatic wait_deep(input int depth);
                    if (depth > 0) wait_deep(depth - 1);
                    else #90;
                    late++;
                endtask
                task automatic outer(input int id);
                    begin : work
                        if (id == 0) wait_deep(3);
                        else #4;
                        disable work;
                    end
                    finished += $time;
                endtask
                task automatic caller(input int depth);
                    if (depth > 0) begin caller(depth-1); #1; end
                    else outer(0);
                endtask
                initial caller(2);
                initial outer(1);
            endmodule"#;
        for four in [false, true] {
            for boundary in [0, 2, 6] {
                let mut sim = run(source, four);
                sim.run_until(boundary).unwrap();
                if boundary == 2 {
                    restore_wait(&mut sim);
                }
                compile(&mut sim);
                adopt(&mut sim);
                if boundary == 2 {
                    restore_wait(&mut sim);
                }
                sim.run_until(5.max(boundary)).unwrap();
                assert_eq!(sim.get(sim.signal("finished")), 8u8.into(), "at {boundary}");
                sim.run_until(100).unwrap();
                assert_eq!(sim.get(sim.signal("late")), 0u8.into(), "at {boundary}");
            }
        }
    }

    #[test]
    fn disabled_blocks_resume_waiting_callers_in_the_same_slot() {
        let source = r#"
            `timescale 1fs/1fs
            module Top(output int a,b,c,d,e,f,g,h);
                event kick;
                class C;
                    bit clk;
                endclass
                C obj = new;
                bit ready;
                task automatic leaf(input int key, output int seen);
                    begin : work
                        case(key)
                          0: #11;
                          1: #17;
                          2: @ready;
                          3: wait(ready);
                          5: @kick;
                          6: @(posedge (obj.clk ^ ready));
                          default: #1;
                        endcase
                        disable work;
                    end
                    seen = $time;
                endtask
                task automatic caller(input int depth);
                    if (depth > 0) begin caller(depth-1); #1; end
                    else leaf(0,a);
                endtask
                task automatic independent();
                    begin : work
                        #17;
                        disable work;
                    end
                    h = $time;
                endtask
                int n=2;
                initial caller(n);
                initial #1 leaf(1,b);
                initial #2 leaf(2,c);
                initial #3 leaf(3,d);
                initial #13 leaf(4,e);
                initial #1 leaf(5,f);
                initial #2 leaf(6,g);
                initial independent();
                initial #20 ready=1;
            endmodule"#;
        for four in [false, true] {
            for boundary in [0, 3, 10, 11] {
                let mut sim = run(source, four);
                sim.run_until(boundary).unwrap();
                if boundary == 10 {
                    restore_wait(&mut sim);
                }
                compile(&mut sim);
                adopt(&mut sim);
                if boundary == 10 {
                    restore_wait(&mut sim);
                }
                sim.run_until(24).unwrap();
                for (name, expected) in [
                    ("a", 11u8),
                    ("b", 11),
                    ("c", 11),
                    ("d", 11),
                    ("e", 14),
                    ("f", 11),
                    ("g", 11),
                    ("h", 17),
                ] {
                    assert_eq!(
                        sim.get(sim.signal(name)),
                        expected.into(),
                        "{name} four={four} at {boundary}"
                    );
                }
            }
        }
    }
    #[test]
    fn disabled_blocks_return_keys_only_to_surviving_waiters() {
        let source = r#"
            `timescale 1fs/1fs
            module Top(output int a,b,c,d,e,granted,available);
                semaphore s = new(0), t = new(0);
                task automatic take(input int key, output int seen);
                    begin : work
                        case (key)
                            0: #11;
                            1: s.get(2);
                            2: s.get(1);
                            3: t.get(2);
                            4: t.get(1);
                        endcase
                        disable work;
                    end
                    seen = $time;
                endtask
                initial take(0,a);
                initial #1 take(1,b);
                initial #2 take(2,c);
                initial #3 take(3,d);
                initial #4 take(4,e);
                initial #5 begin t.get(1); granted = $time; end
                initial begin
                    #6; s.put(1); t.put(1);
                    #6; available = s.try_get(1);
                end
            endmodule"#;
        for four in [false, true] {
            for boundary in [0, 5, 6, 10, 11] {
                let mut sim = run(source, four);
                sim.run_until(boundary).unwrap();
                compile(&mut sim);
                adopt(&mut sim);
                sim.run_until(14).unwrap();
                for (name, expected) in [
                    ("a", 11u8),
                    ("b", 11),
                    ("c", 11),
                    ("d", 11),
                    ("e", 11),
                    ("available", 1),
                    ("granted", 11),
                ] {
                    assert_eq!(
                        sim.get(sim.signal(name)),
                        expected.into(),
                        "{name} four={four} at {boundary}"
                    );
                }
            }
        }
    }

    #[test]
    fn disabled_blocks_cancel_pending_requests_before_retrying_them() {
        let source = r#"
            `timescale 1fs/1fs
            module Top(output int a,b,c,d,available,received);
                mailbox #(int) m = new;
                semaphore s = new(0);
                event first, second;
                task automatic leaf(input int key, output int seen);
                    begin : work
                        case (key)
                            0: #11;
                            1: m.get(received);
                            2: wait_order(first, second) ; else ;
                            3: s.get(1);
                        endcase
                        disable work;
                    end
                    seen = $time;
                endtask
                task automatic caller(input int depth);
                    if (depth > 0) begin caller(depth-1); #1; end
                    else leaf(0,a);
                endtask
                int n = 2;
                initial caller(n);
                initial #1 leaf(1,b);
                initial #2 leaf(2,c);
                initial #3 leaf(3,d);
                initial begin
                    received = 44;
                    #4; -> first;
                    #17; m.put(7); -> second; s.put(1);
                    #1; available = m.num()+s.try_get(1);
                end
            endmodule"#;
        for four in [false, true] {
            for boundary in [0, 4, 10, 11] {
                let mut sim = run(source, four);
                sim.run_until(boundary).unwrap();
                if boundary == 10 {
                    restore_wait(&mut sim);
                }
                compile(&mut sim);
                adopt(&mut sim);
                if boundary == 10 {
                    restore_wait(&mut sim);
                }
                sim.run_until(25).unwrap();
                for (name, expected) in [
                    ("a", 11u8),
                    ("b", 11),
                    ("c", 11),
                    ("d", 11),
                    ("received", 44),
                    ("available", 2),
                ] {
                    assert_eq!(
                        sim.get(sim.signal(name)),
                        expected.into(),
                        "{name} four={four} at {boundary}"
                    );
                }
            }
        }
    }
    #[test]
    fn disabled_blocks_share_a_generation_across_suspended_callers() {
        let source = r#"
            `timescale 1fs/1fs
            module Top(output int a,b,c);
                task automatic leaf(input int key, output int seen);
                    seen = 0;
                    begin : work
                        #11;
                        seen = key;
                        disable work;
                        seen = 99;
                    end
                endtask
                task automatic caller(input int depth);
                    if (depth > 0) begin caller(depth-1); #1; end
                    else leaf(11,a);
                endtask
                int n = 2;
                initial caller(n);
                initial #1 leaf(12,b);
                initial #13 leaf(13,c);
            endmodule"#;
        for four in [false, true] {
            for boundary in [0, 2, 10, 11, 14] {
                let mut sim = run(source, four);
                sim.run_until(boundary).unwrap();
                compile(&mut sim);
                adopt(&mut sim);
                sim.run_until(25).unwrap();
                for (name, expected) in [("a", 11u8), ("b", 0), ("c", 13)] {
                    assert_eq!(
                        sim.get(sim.signal(name)),
                        expected.into(),
                        "{name} four={four} at {boundary}"
                    );
                }
            }
        }
    }

    fn restore_wait(sim: &mut Run) {
        let bytes = sim.checkpoint().unwrap().to_bytes().unwrap();
        // SAFETY: these are the unmodified bytes from this simulation.
        let saved = unsafe { sim.checkpoint_from_bytes(&bytes) }.unwrap();
        sim.restore(&saved).unwrap();
    }

    #[test]
    fn recursive_mixed_waits_keep_handles_and_test_gates_at_the_trigger() {
        let source = r#"
            `timescale 1fs/1fs
            module Top(output int a, b);
                event first, second, original;
                bit gate, clk;
                task automatic leaf(input int key, output int seen);
                    @(first iff (key == 1 && gate) or second iff (key == 2)
                        or posedge (clk ^ (key == 3)));
                    seen = $time;
                endtask
                task automatic watch(input int n, input int key, output int seen);
                    if (n > 0) begin watch(n - 1, key, seen); #1; end
                    else leaf(key, seen);
                endtask
                int depth = 2;
                initial watch(depth, 1, a);
                initial #1 leaf(2, b);
                initial begin
                    #3; original = first; first = null;
                    #2; ->original;
                    #1; gate = 1; ->original; gate = 0;
                    #2; ->second;
                    #3; clk = 1;
                end
            endmodule"#;
        for four in [false, true] {
            for boundary in [0, 2, 4, 5, 7, 9] {
                let mut sim = run(source, four);
                sim.run_until(boundary).unwrap();
                if boundary == 4 {
                    restore_wait(&mut sim);
                }
                compile(&mut sim);
                adopt(&mut sim);
                if boundary == 4 {
                    restore_wait(&mut sim);
                }
                sim.run_until(12).unwrap();
                assert_eq!(
                    sim.get(sim.signal("a")),
                    6u8.into(),
                    "a at {boundary}, four={four}"
                );
                assert_eq!(
                    sim.get(sim.signal("b")),
                    8u8.into(),
                    "b at {boundary}, four={four}"
                );
            }
        }
    }

    #[test]
    fn recursive_waits_with_dynamic_iff_sample_each_occurrence() {
        let source = r#"
            `timescale 1fs/1fs
            module Top(output int a, b);
                bit flag, en;
                wire enabled = en;
                wire [1:0] bus = {1'b0, flag};
                task automatic watch(input int n, input int index, input bit ok);
                    if (n > 0) watch(n - 1, index, ok);
                    else begin
                        @(posedge flag iff (en && ok));
                        a = $time;
                        @(posedge bus[index] iff enabled);
                        b = $time;
                    end
                endtask
                int depth = 2;
                initial watch(depth, 0, 1);
                initial begin
                    #5; flag = 1; en = 1;
                    #1; flag = 0;
                    #4; flag = 1; en = 0;
                    #1; flag = 0;
                    #4; flag <= 1; en <= 1;
                    #1; flag <= 0;
                    #4; flag <= 1; en <= 0;
                end
            endmodule"#;
        for four in [false, true] {
            for boundary in [0, 5, 10, 15, 20] {
                let mut sim = run(source, four);
                sim.run_until(boundary).unwrap();
                compile(&mut sim);
                adopt(&mut sim);
                sim.run_until(21).unwrap();
                assert_eq!(sim.get(sim.signal("a")), 10u8.into());
                assert_eq!(sim.get(sim.signal("b")), 20u8.into());
            }
        }
    }

    #[test]
    fn a_suspended_task_keeps_its_local_value_and_return_point() {
        let source = r#"
            `timescale 1fs/1fs
            module Top(output logic [31:0] count);
                task automatic delayed(input int n);
                    int saved;
                    saved = n * 3;
                    #4;
                    count = count + saved;
                endtask
                initial begin
                    count = 0;
                    delayed(5);
                    delayed(7);
                    #1 count = count + 30;
                end
            endmodule"#;
        for four in [false, true] {
            for boundary in [0, 4] {
                let mut sim = run(source, four);
                sim.run_until(boundary).unwrap();
                compile(&mut sim);
                adopt(&mut sim);
                sim.run_until(9).unwrap();
                assert_eq!(sim.get(sim.signal("count")), 66u8.into());
            }
        }
    }

    #[test]
    fn shared_writers_remain_armed_when_the_scheduler_takes_over() {
        let source = r#"
            `timescale 1fs/1fs
            module Child(input bit clk,d, output logic [2:0] q, output logic w,m);
                logic mem [0:1];
                always @(posedge clk) q[1:0] <= 3;
                always @(negedge clk) q[2:1] <= 0;
                always @* w = d;
                always @(negedge clk) w <= 0;
                always @(posedge clk) mem[0] <= d;
                always @(negedge clk) mem[0] <= !d;
                assign m = mem[0];
            endmodule
            module Top(output logic [2:0] q, output logic w,m);
                bit clk,d;
                Child u(clk,d,q,w,m);
                always #1 clk = !clk;
                initial begin #1 d=1; #5 d=0; end
            endmodule"#;
        for four in [false, true] {
            for boundary in [1, 2] {
                let mut sim = run(source, four);
                sim.run_until(boundary).unwrap();
                compile(&mut sim);
                adopt(&mut sim);
                for (time, bits, value) in [(3, 3u8, 1u8), (4, 1, 0), (5, 3, 1)] {
                    sim.run_until(time).unwrap();
                    assert_eq!(sim.get(sim.signal("q")), bits.into());
                    assert_eq!(sim.get(sim.signal("m")), value.into());
                    assert_eq!(sim.get(sim.signal("w")), 0u8.into());
                }
            }
        }
    }

    #[test]
    fn clocked_calls_with_private_scratch_keep_separate_results() {
        let source = r#"
            `timescale 1fs/1fs
            module Top(output logic [3:0] a,b);
                bit clk;
                function [3:0] plus_one(input [3:0] x);
                    reg [3:0] tmp;
                    begin tmp=x+1; plus_one=tmp; end
                endfunction
                bit start;
                initial #2 start = 1;
                always #1 clk = !clk;
                always @(posedge clk) a <= start ? plus_one(a) : 1;
                always @(posedge clk) b <= start ? plus_one(b) : 9;
            endmodule"#;
        for four in [false, true] {
            let mut sim = run(source, four);
            sim.run_until(3).unwrap();
            assert_eq!(sim.get(sim.signal("a")), 2u8.into());
            assert_eq!(sim.get(sim.signal("b")), 10u8.into());
            compile(&mut sim);
            adopt(&mut sim);
            sim.run_until(9).unwrap();
            assert_eq!(sim.get(sim.signal("a")), 5u8.into());
            assert_eq!(sim.get(sim.signal("b")), 13u8.into());
        }
    }

    #[test]
    fn overlapping_calls_do_not_alias_when_the_kernel_takes_over() {
        let source = r#"
            `timescale 1fs/1fs
            module Top(output logic [31:0] a,b);
                task automatic later(input int x,output int y);
                    int tmp;
                    tmp=100*x;
                    #4;
                    y=tmp+x;
                endtask
                initial later(3,a);
                initial begin #1; later(4,b); end
            endmodule"#;
        for four in [false, true] {
            let mut sim = run(source, four);
            sim.run_until(2).unwrap();
            compile(&mut sim);
            adopt(&mut sim);
            sim.run_until(5).unwrap();
            assert_eq!(sim.get(sim.signal("a")), 303u32.into());
            assert_eq!(sim.get(sim.signal("b")), 404u32.into());
        }
    }

    #[test]
    fn declared_and_procedural_histories_survive_between_opposite_edges() {
        let source = r#"
            `timescale 1fs/1fs
            module Top(output wire pos, neg, output bit [1:0] previous);
                bit clk;
                bit [1:0] data;
                always #2 clk = !clk;
                initial begin #1 data = 2; #2 data = 1; #2 data = 2; end
                assign pos = $changed(data, @(posedge clk));
                assign neg = $changed(data, @(negedge clk));
                always @(posedge clk) previous <= $past(data);
            endmodule"#;
        for four in [false, true] {
            let mut sim = run(source, four);
            sim.run_until(4).unwrap();
            // The positive edge sampled 2 and the negative edge sampled 1.
            // Both differ from the declaration value and from one another.
            compile(&mut sim);
            adopt(&mut sim);
            for (time, pos, neg, previous) in [(5, 1u8, 0u8, 0u8), (6, 0, 1, 2), (8, 0, 1, 2)] {
                sim.run_until(time).unwrap();
                for (name, expected) in [("pos", pos), ("neg", neg), ("previous", previous)] {
                    assert_eq!(
                        sim.get_four_state(sim.signal(name)),
                        (expected.into(), 0u8.into()),
                        "{name} at {time}, four_state={four}"
                    );
                }
            }
        }
    }

    #[test]
    fn sampled_history_keeps_distinct_gates_and_depths_across_a_switch() {
        let source = r#"
            `timescale 1fs/1fs
            module Top(output logic [7:0] a,b,c);
                bit clk;
                logic [7:0] data;
                initial begin data = 1; #2 data = 2; #2 data = 3; #2 data = 4; #2 data = 5; end
                always #1 clk = !clk;
                always @(posedge clk) begin
                    a <= $past(data, 2);
                    b <= $past(data, 1, data[0]);
                end
                always @(posedge clk) c <= $past(data, 1, !data[0]);
            endmodule"#;
        for four in [false, true] {
            let mut sim = run(source, four);
            sim.run_until(6).unwrap();
            compile(&mut sim);
            adopt(&mut sim);
            sim.run_until(7).unwrap();
            for (name, expected) in [("a", 2u8), ("b", 3), ("c", 2)] {
                assert_eq!(
                    sim.get_four_state(sim.signal(name)),
                    (expected.into(), 0u8.into()),
                    "{name}"
                );
            }
            sim.run_until(9).unwrap();
            for (name, expected) in [("a", 3u8), ("b", 3), ("c", 4)] {
                assert_eq!(
                    sim.get_four_state(sim.signal(name)),
                    (expected.into(), 0u8.into()),
                    "{name}"
                );
            }
        }
    }

    #[test]
    fn nested_forks_resume_their_own_parents_at_each_join() {
        let source = r#"
            `timescale 1fs/1fs
            module Top(output int a,b,c,stamp);
                initial begin
                    fork
                        begin #2; a=1; end
                        begin
                            fork
                                begin #4; b=2; end
                                begin #3; c=4; end
                            join
                            #2; c=c+b;
                        end
                    join_any
                    wait fork;
                    stamp=100*$time+a+b+c;
                end
            endmodule"#;
        for four in [false, true] {
            for at in [0, 2, 3, 4] {
                let mut sim = run(source, four);
                sim.run_until(at).unwrap();
                compile(&mut sim);
                adopt(&mut sim);
                sim.run_until(6).unwrap();
                assert_eq!(
                    sim.get(sim.signal("stamp")),
                    609u32.into(),
                    "at={at} four={four}"
                );
            }
        }
    }

    #[test]
    fn pending_native_run_builds_dynamic_processes_only_on_demand() {
        let source = r#"
            `timescale 1fs/1fs
            package P;
                int bias = 3;
                class Box #(type T = int);
                    T value;
                    function new(T v); value = v + bias; endfunction
                endclass
            endpackage
            module Leaf(input int x, output int result);
                function automatic int fact(int n);
                    if (n <= 1) return 1;
                    return n * fact(n - 1);
                endfunction
                task automatic delayed(input int v);
                    P::Box#(int) box;
                    box = new(v);
                    #4 result = fact(box.value);
                endtask
                // Sample the input after the time-zero continuous assignments.
                initial #1 delayed(x);
            endmodule
            module Top(output wire [31:0] total);
                wire [31:0] a, b;
                Leaf first(1, a);
                Leaf second(2, b);
                assign total = a + b;
            endmodule"#;
        for four in [false, true] {
            let mut sim = run(source, four);
            sim.simulator.backend.start_deferred_hotspots();
            let Phase::Interpreting(Some(interp)) = &mut sim.simulator.backend.phase else {
                panic!("expected a direct image");
            };
            assert_eq!(interp.prepared_processes(), 0);
            sim.run_until(2).unwrap();
            compile(&mut sim);
            adopt(&mut sim);
            sim.run_until(5).unwrap();
            assert_eq!(sim.get(sim.signal("total")), 144u32.into());
        }
    }

    #[test]
    fn detached_tasks_share_only_their_own_lexical_cells() {
        let source = r#"
            `timescale 1fs/1fs
            module Top(output int a,b);
                task automatic start(input int x);
                    int saved;
                    saved=x*3;
                    fork
                        begin #4; if (x==1) a=saved; else b=saved; end
                    join_none
                    saved=saved+1;
                endtask
                initial begin start(1); start(5); end
            endmodule"#;
        for four in [false, true] {
            let mut sim = run(source, four);
            sim.run_until(0).unwrap();
            compile(&mut sim);
            adopt(&mut sim);
            sim.run_until(4).unwrap();
            assert_eq!(sim.get(sim.signal("a")), 4u32.into());
            assert_eq!(sim.get(sim.signal("b")), 16u32.into());
        }
    }

    #[test]
    fn delay_cancellation_and_deadlines_follow_the_new_scheduler() {
        let source = r#"
            `timescale 1fs/1fs
            module Top(output wire q);
                logic d;
                assign #5 q = d;
                initial begin d = 0; #8 d = 1; #2 d = 0; #6 d = 1; end
            endmodule"#;
        for four in [false, true] {
            for boundary in [6, 8, 10, 16] {
                let mut sim = run(source, four);
                sim.run_until(boundary).unwrap();
                compile(&mut sim);
                adopt(&mut sim);
                sim.run_until(20).unwrap();
                assert_eq!(
                    sim.get_four_state(sim.signal("q")),
                    (0u8.into(), 0u8.into())
                );
                sim.run_until(21).unwrap();
                assert_eq!(
                    sim.get_four_state(sim.signal("q")),
                    (1u8.into(), 0u8.into())
                );
            }
        }
    }

    #[test]
    fn a_live_repeat_count_is_not_recomputed_or_forgotten() {
        let source = r#"
            `timescale 1fs/1fs
            module Top(output logic [31:0] count);
                int n;
                initial begin
                    n = 5;
                    count = 0;
                    repeat (n) begin
                        #2;
                        count = count + 1;
                        n = 2;
                    end
                    #1;
                    count = count + 30;
                end
            endmodule"#;
        for four in [false, true] {
            let mut sim = run(source, four);
            sim.run_until(4).unwrap();
            assert_eq!(sim.get(sim.signal("count")), 2u8.into());
            compile(&mut sim);
            adopt(&mut sim);
            sim.run_until(11).unwrap();
            assert_eq!(sim.get(sim.signal("count")), 35u8.into());
        }
    }

    #[test]
    fn delayed_publications_survive_installing_the_image() {
        let source = r#"
            `timescale 1fs/1fs
            module Tick(output logic clk);
                initial clk = 0;
                always #2 clk = ~clk;
            endmodule
            module Top(output logic [7:0] value, output wire clk);
                Tick tick(clk);
                initial begin value = 0; #1 value <= #10 7; end
            endmodule"#;
        let mut sim = run(source, false);
        sim.run_until(2).unwrap();
        compile(&mut sim);
        adopt(&mut sim);
        assert_eq!(sim.next_event_time(), Some(4));
        sim.run_until(12).unwrap();
        assert_eq!(sim.get(sim.signal("value")), 7u8.into());
    }
}
