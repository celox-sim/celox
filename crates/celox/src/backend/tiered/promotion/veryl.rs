//! Install a compiled Veryl testbench at a completed scheduler time slot.
//! Process and resume IDs are part of the published direct program. Link only
//! physical storage, clock indices and the native reset service in the worker.
use super::transfer::{Variables, signal};
use super::*;
use crate::{Simulator, ir::SharedRuntime};
use celox_frontend_core::SourceAddr;
use celox_frontend_veryl::direct::ResumeId;

type Host = Simulator<TieredBackend>;

pub(crate) struct Transfer {
    variables: Variables,
    pub clocks: HashMap<AbsoluteAddr, usize>,
    pub processes: Vec<HashMap<ResumeId, Wait>>,
    pub private: Vec<usize>,
    compile: Duration,
}

pub(crate) struct Wait {
    pub clock: usize,
    pub reset: Option<usize>,
    pub frames: Vec<Frame>,
}

pub(crate) struct Frame {
    pub current: (SignalSlot, SignalSlot),
    pub limit: (SignalSlot, SignalSlot),
    pub singleton: (Option<SignalSlot>, SignalSlot),
    pub remaining: SignalSlot,
}

impl Transfer {
    fn link(
        direct: Direct,
        target: &LaidOutProgram,
        compiler: Compiler,
    ) -> Result<Self, SimulatorError> {
        let bindings = compiler.testbench;
        let source = &direct.program;
        let program = target.runtime();
        let design = &program.design;
        let layout = target.layout();
        let mut variables = Variables::default();
        let mut homes = HashMap::default();
        for instance in design.instances() {
            for var_id in bindings.instances[instance.id.0].declarations() {
                let Some(var) = design.instance_variable(instance.id, var_id) else {
                    continue;
                };
                let address = &var.address;
                if !layout.offsets.contains_key(address) {
                    continue;
                }
                let previous = direct.address(SourceAddr {
                    instance_id: instance.id,
                    var_id,
                })?;
                let from = signal(&direct.layout, &previous)?;
                let to = signal(layout, address)?;
                if from.width != to.width {
                    return Err(failure("incompatible Veryl declaration widths"));
                }
                homes.insert(*address, previous);
                variables.bind(&target.storage_aliases, previous, address, (from, to));
            }
        }
        let before = source
            .testbench
            .as_ref()
            .ok_or_else(|| failure("missing direct testbench"))?;
        let after = program
            .testbench
            .as_ref()
            .ok_or_else(|| failure("missing native testbench"))?;
        let scheduler = after
            .scheduler()
            .filter(|m| m.entry.is_some())
            .ok_or_else(|| failure("missing native testbench scheduler"))?;
        if before.kernels().len() != scheduler.processes.len()
            || bindings.processes.len() != scheduler.processes.len()
        {
            return Err(failure("inconsistent Veryl initial blocks"));
        }
        let home = |addr: &AbsoluteAddr| {
            homes
                .get(addr)
                .copied()
                .ok_or_else(|| failure(&format!("missing Veryl source for {addr:?}")))
        };
        let private_slots = before
            .private_variables()
            .iter()
            .copied()
            .enumerate()
            .map(|(i, a)| (a, i))
            .collect::<HashMap<_, _>>();
        let private = after
            .private_variables()
            .iter()
            .map(|a| {
                let addr = home(a)?;
                private_slots
                    .get(&addr)
                    .copied()
                    .ok_or_else(|| failure("missing private variable"))
            })
            .collect::<Result<_, _>>()?;
        let mut clocks = HashMap::default();
        for (i, clock) in scheduler.events.iter().enumerate() {
            let event = source.design.events.canonical(home(clock)?);
            clocks.insert(event, i);
        }
        let mut processes = Vec::new();
        for waits in bindings.processes {
            let entry = bindings.blocks[processes.len()].entry;
            let src = |var_id| {
                let address = direct.address(SourceAddr {
                    instance_id: entry.owner,
                    var_id,
                })?;
                signal(&direct.layout, &address)
            };
            let mut stops = HashMap::default();
            for (id, wait) in waits {
                let clock = scheduler
                    .events
                    .iter()
                    .position(|a| *a == wait.clock)
                    .ok_or_else(|| failure("missing testbench clock"))?;
                let mut frames = Vec::new();
                for (slots, native) in wait.frames {
                    frames.push(Frame {
                        current: (src(slots.current)?, signal(layout, &native.current)?),
                        limit: (src(slots.limit)?, signal(layout, &native.limit)?),
                        singleton: (
                            slots.singleton.map(src).transpose()?,
                            signal(layout, &native.singleton)?,
                        ),
                        remaining: signal(layout, &native.remaining)?,
                    });
                }
                stops.insert(
                    id,
                    Wait {
                        clock,
                        reset: wait.reset.map(|_| wait.request),
                        frames,
                    },
                );
            }
            processes.push(stops);
        }
        Ok(Self {
            variables,
            clocks,
            processes,
            private,
            compile: Duration::ZERO,
        })
    }
}

pub(crate) fn start(
    options: &SimulatorOptions,
    trace: bool,
    lower: impl FnOnce(
        SimulatorOptions,
        &mut dyn staging::Compilation,
    ) -> Result<Lowering, SimulatorError>
    + Send
    + 'static,
) -> Result<(TieredBackend, SharedRuntime, Vec<CompilationWarning>), SimulatorError> {
    let (mut backend, runtime, warnings, worker) = Worker::start(
        options,
        trace,
        false,
        move |options, compiler| lower(options, compiler),
        Transfer::link,
    )?;
    backend.promotion = Promotion::Testbench(worker);
    Ok((backend, SharedRuntime::Owned(runtime), warnings))
}

impl Host {
    pub(crate) fn has_testbench_compiler(&self) -> bool {
        matches!(self.backend.promotion, Promotion::Testbench(_))
    }

    pub(crate) fn poll_testbench(
        &mut self,
        wait: bool,
    ) -> Result<Option<(Self, Transfer)>, SimulatorError> {
        let Promotion::Testbench(worker) = &mut self.backend.promotion else {
            return Err(failure("missing testbench compiler"));
        };
        worker.request();
        if !wait && worker.compiler.as_ref().is_some_and(|c| !c.is_finished()) {
            return Ok(None);
        }
        let image = worker.take_image()?;
        let backend = image.backend(&self.backend);
        let mut native = Simulator::with_shared_program(
            backend,
            SharedRuntime::Owned(image.runtime),
            Vec::new(),
        );
        native.diagnostics = self.diagnostics.clone();
        native.plusargs = self.plusargs.clone();
        let mut transfer = image.transfer;
        transfer.compile = image.compile;
        transfer.variables.copy(&self.backend, &mut native.backend);
        native.settle_imported_state()?;
        native.initialize_copies();
        Ok(Some((native, transfer)))
    }

    pub(crate) fn install_testbench(
        &mut self,
        mut native: Self,
        transfer: Transfer,
    ) -> Result<(), SimulatorError> {
        native
            .adopt_waveforms(self, &transfer.variables.bindings)
            .ok_or_else(|| failure("inconsistent Veryl waveform layout"))?;
        let next_addrs: Vec<_> = native.backend.layout().offsets.keys().copied().collect();
        let mut signals = std::mem::take(&mut self.signals);
        signals.rebind_transferred(
            &transfer.variables.addr_bindings,
            next_addrs,
            &native.backend,
        );
        native.signals = signals;
        std::mem::swap(self.files_mut(), native.files_mut());
        std::mem::swap(&mut self.stochastic_queues, &mut native.stochastic_queues);
        native.coverage_db = std::mem::take(&mut self.coverage_db);
        native.warnings = std::mem::take(&mut self.warnings);
        native.native.service_calls = self.native.service_calls;
        let backend = &mut native.backend;
        backend.promotion = Promotion::Promoted;
        let scheduler = native
            .program
            .testbench
            .as_ref()
            .unwrap()
            .scheduler()
            .unwrap();
        backend.ticks = Some(backend.resolve_signal(&scheduler.control[celox_testbench::TB_TICKS]));
        backend.execution_timing = self.backend.execution_timing.take();
        let transition = backend.transition();
        if let Some(timing) = &mut backend.execution_timing {
            timing.promotion = transition;
        }
        if let Ok(mut log) = backend.compile_log.lock() {
            log.push(TieredCompileStage {
                kind: TieredCompileKind::Single,
                elapsed: transfer.compile,
                completed: true,
            });
        }
        *self = native;
        Ok(())
    }
}
