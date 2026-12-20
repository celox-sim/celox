//! Runs SystemVerilog suite cases on the Celox backends for the vtest
//! executor (`examples/vtest-exec.rs`).

use celox::{BigUint, RuntimeEvent, SchedulerMode, SimBackend, Simulation, Simulator};
use celox_test_suite::{Backend, CompilationRejected, Design, Result, SignalPath};

struct CeloxBackend<B: SimBackend>(Simulator<B>);

/// Simulation time units in one time unit of a timed case. A case names
/// times in the design's time unit, which is the default 1 ns because timed
/// cases declare no scale, and a `Simulation` counts the global precision,
/// the default 1 ps.
const UNIT: u64 = 1000;

/// How far past the next event each run of `run_to_finish` goes, in
/// simulation time units.
const FINISH_STRETCH: u64 = 1 << 20;

/// A deterministic boundary for testing the asynchronous scheduler.
/// No signal handle is cached by this adapter across a run operation.
struct Promotion<B: SimBackend> {
    after: u64,
    slots: u64,
    apply: fn(&mut Simulation<B>, u64) -> Result<()>,
}

/// A timed case: the design's own processes and clocks run in a
/// [`Simulation`]. A host write is settled at the current time by the next
/// run operation, read, eval or output collection.
struct TimedBackend<B: SimBackend> {
    sim: Simulation<B>,
    promotion: Option<Promotion<B>>,
    /// Runtime events not yet taken as output.
    events: Vec<RuntimeEvent>,
    finished: bool,
}

impl<B: SimBackend> TimedBackend<B> {
    fn new(sim: Simulation<B>) -> Self {
        Self {
            sim,
            promotion: None,
            events: Vec::new(),
            finished: false,
        }
    }

    fn signal(&self, path: &SignalPath) -> celox::SignalRef {
        let instances: Vec<_> = path
            .instances
            .iter()
            .map(|i| (i.name.as_str(), i.index.unwrap_or(0)))
            .collect();
        self.sim.child_signal(&instances, &path.name)
    }

    fn advance(&mut self, time: u64) -> Result<()> {
        // Only count timestamps that have pending work. Settling a host
        // write can schedule a later event, so bound each run by the
        // current timestamp even when the next event is not yet known.
        while self.promotion.is_some()
            && let Some(at) = self.sim.next_event_time().filter(|&at| at <= time)
        {
            self.sim.run_until(at)?;
            self.capture_events()?;
            if self.finished {
                return Ok(());
            }
            let promotion = self.promotion.as_mut().unwrap();
            promotion.slots += 1;
            if promotion.slots == promotion.after {
                let before = (self.sim.time(), self.sim.next_event_time());
                (promotion.apply)(&mut self.sim, promotion.slots)?;
                let after = (self.sim.time(), self.sim.next_event_time());
                if before != after {
                    return Err(format!(
                        "scheduler changed time or next event from {before:?} to {after:?}"
                    )
                    .into());
                }
                self.promotion = None;
            }
            if at == time {
                return Ok(());
            }
        }
        self.sim.run_until(time)?;
        self.capture_events()
    }

    /// Collect the design's runtime events; a failed assertion fails the
    /// case, and a `$finish` outside the run operations is an error.
    fn capture_events(&mut self) -> Result<()> {
        let events = self.sim.drain_runtime_events();
        let error = events.iter().find_map(|event| match event {
            RuntimeEvent::Report(report) if report.severity >= celox::Severity::Error => {
                Some(format!(
                    "{:?}: {}",
                    report.severity,
                    String::from_utf8_lossy(&report.message)
                ))
            }
            RuntimeEvent::Missed { count } => Some(format!("{count} runtime events were missed")),
            _ => None,
        });
        self.finished |= self.sim.is_finished()
            || events
                .iter()
                .any(|event| matches!(event, RuntimeEvent::Finish));
        self.events.extend(events);
        match error {
            Some(error) => Err(error.into()),
            None => Ok(()),
        }
    }

    /// Settle host writes and the work they wake at the current time, as
    /// the reference simulators do before a read, then capture events.
    fn settled(&mut self, operation: &str) -> Result<()> {
        let finished = self.finished;
        if finished {
            self.capture_events()?;
        } else {
            self.advance(self.sim.time())?;
        }
        if !finished && self.finished {
            return Err(format!("the design finished during {operation}").into());
        }
        Ok(())
    }

    /// Capture events after an operation that does not advance time.
    fn checked(&mut self, operation: &str) -> Result<()> {
        let finished = self.finished;
        self.capture_events()?;
        if !finished && self.finished {
            return Err(format!("the design finished during {operation}").into());
        }
        Ok(())
    }
}

#[test]
fn idle_observations_do_not_advance_the_promotion_boundary() {
    let source = "module Top; initial begin #10 $display(1); #10 $finish; end endmodule";
    let sim = Simulation::from_sv_sources(vec![(source, std::path::Path::new("idle.sv"))], "Top")
        .build_interpreter()
        .unwrap();
    let mut timed = TimedBackend::new(sim);
    timed.advance(0).unwrap();
    assert_eq!(timed.sim.next_event_time(), Some(10 * UNIT));
    timed.promotion = Some(Promotion {
        after: 1,
        slots: 0,
        apply: |sim, slots| {
            assert_eq!(slots, 1);
            assert_eq!(sim.time(), 10 * UNIT);
            Ok(())
        },
    });
    timed.advance(0).unwrap();
    timed.advance(4 * UNIT).unwrap();
    timed.advance(4 * UNIT).unwrap();
    assert!(timed.promotion.is_some());
    timed.advance(10 * UNIT).unwrap();
    assert!(timed.promotion.is_none());
}

#[test]
fn a_host_write_cannot_advance_past_the_requested_time() {
    let source = "module Top(input bit a, output wire y); assign #3 y = a; endmodule";
    let sim = Simulation::from_sv_sources(vec![(source, std::path::Path::new("delay.sv"))], "Top")
        .build_interpreter()
        .unwrap();
    let mut timed = TimedBackend::new(sim);
    timed.advance(4 * UNIT).unwrap();
    timed.promotion = Some(Promotion {
        after: 1,
        slots: 0,
        apply: |sim, _| {
            assert_eq!(sim.time(), 4 * UNIT);
            assert_eq!(sim.next_event_time(), Some(7 * UNIT));
            Ok(())
        },
    });
    let a = timed.sim.signal("a");
    timed.sim.modify(|io| io.set_wide(a, 1u8.into())).unwrap();
    timed.advance(6 * UNIT).unwrap();
    assert!(timed.promotion.is_none());
    assert_eq!(timed.sim.time(), 6 * UNIT);
    assert_eq!(timed.sim.get(timed.sim.signal("y")), 0u8.into());
    timed.advance(8 * UNIT).unwrap();
    assert_eq!(timed.sim.get(timed.sim.signal("y")), 1u8.into());
}

/// In differential mode, a case either checked its steps against the shadow
/// or reports why none was checked; it never passes unchecked silently.
impl<B: SimBackend> Drop for TimedBackend<B> {
    #[allow(clippy::disallowed_macros)] // The skip report goes to the test log.
    fn drop(&mut self) {
        if std::thread::panicking()
            || !matches!(
                scheduler_mode(),
                SchedulerMode::Differential | SchedulerMode::DifferentialRuns
            )
        {
            return;
        }
        let stats = self.sim.scheduler_stats();
        match stats.unchecked {
            Some(reason) => eprintln!("differential: unchecked: {reason}"),
            // A design without processes, waits or scheduled events may
            // settle host writes on read and only move time.
            None if stats.checked_steps == 0 => {
                eprintln!("differential: unchecked: the case took no scheduler step")
            }
            None => {}
        }
        eprintln!(
            "differential: compiled slots: {}",
            u8::from(stats.compiled_slots > 0)
        );
    }
}

fn collect_output(events: Vec<RuntimeEvent>) -> Result<Vec<u8>> {
    let mut output = Vec::new();
    for event in events {
        match event {
            RuntimeEvent::Display { message } => {
                output.extend_from_slice(&message);
                output.push(b'\n');
            }
            RuntimeEvent::Write { message } => output.extend_from_slice(&message),
            RuntimeEvent::Missed { count } => {
                return Err(format!("{count} runtime events were missed").into());
            }
            // Simulators print severity messages in their own words.
            _ => {}
        }
    }
    Ok(output)
}

impl<B: SimBackend> Backend for TimedBackend<B> {
    fn write(&mut self, path: &SignalPath, payload: BigUint, mask: BigUint) -> Result<()> {
        let signal = self.signal(path);
        self.sim.modify(|io| {
            if mask == BigUint::default() {
                io.set_wide(signal, payload);
            } else {
                io.set_four_state(signal, payload, mask);
            }
        })?;
        self.checked("a write")
    }

    fn read(&mut self, path: &SignalPath) -> Result<(BigUint, BigUint)> {
        self.settled("a read")?;
        let signal = self.signal(path);
        Ok(self.sim.get_four_state(signal))
    }

    fn eval_comb(&mut self) -> Result<()> {
        self.sim.eval_comb()?;
        self.settled("eval")
    }

    fn tick(&mut self, _event: &str) -> Result<()> {
        Err("tick is not available in a timed case; the design drives its clocks".into())
    }

    fn take_output(&mut self) -> Result<Vec<u8>> {
        self.settled("output collection")?;
        collect_output(std::mem::take(&mut self.events))
    }

    fn run_until(&mut self, time: u64) -> Result<()> {
        let now = self.sim.time() / UNIT;
        if time < now {
            return Err(format!("run_until {time}: the simulation is already at {now}").into());
        }
        self.advance(time * UNIT)?;
        if self.finished {
            return Err(format!(
                "run_until {time}: the design finished the simulation at {}",
                self.sim.time() / UNIT
            )
            .into());
        }
        Ok(())
    }

    fn run_to_finish(&mut self) -> Result<()> {
        if self.finished {
            return Err("run_to_finish: the design had already finished".into());
        }
        // Runs to the next events and a stretch beyond, as a host loop
        // would, so that a compiled scheduler may run up to the finish.
        while !self.finished {
            let Some(next) = self.sim.next_event_time() else {
                break;
            };
            self.advance(next.saturating_add(FINISH_STRETCH))?;
        }
        if !self.finished {
            return Err(
                "run_to_finish: the simulation ran out of events before a process finished it"
                    .into(),
            );
        }
        Ok(())
    }
}

impl<B: SimBackend> CeloxBackend<B> {
    fn signal(&self, path: &SignalPath) -> celox::SignalRef {
        let instances: Vec<_> = path
            .instances
            .iter()
            .map(|i| (i.name.as_str(), i.index.unwrap_or(0)))
            .collect();
        self.0.child_signal(&instances, &path.name)
    }
}

impl<B: SimBackend> Backend for CeloxBackend<B> {
    fn write(&mut self, path: &SignalPath, payload: BigUint, mask: BigUint) -> Result<()> {
        let signal = self.signal(path);
        if mask == BigUint::default() {
            self.0.set_wide(signal, payload);
        } else {
            self.0.set_four_state(signal, payload, mask);
        }
        Ok(())
    }

    fn read(&mut self, path: &SignalPath) -> Result<(BigUint, BigUint)> {
        Ok(self.0.get_four_state(self.signal(path)))
    }

    fn eval_comb(&mut self) -> Result<()> {
        self.0.eval_comb().map_err(Into::into)
    }

    fn tick(&mut self, event: &str) -> Result<()> {
        // The suite pulses the port as the external testbenches do: to its
        // inactive level, to its active level, and back unless it was active.
        let handle = self.0.event(event);
        let signal = self.0.signal(event);
        let active = self.0.event_edges()[celox::EventHandle::id(&handle)].active_edge();
        let (value, mask) = self.0.get_four_state(signal);
        let zero = celox::BigUint::default();
        let was_active = mask == zero && (value != zero) == (active == celox::Edge::Rising);
        self.0.inactive_edge(handle)?;
        self.0.active_edge(handle)?;
        if !was_active {
            self.0.inactive_edge(handle)?;
        }
        Ok(())
    }

    fn take_output(&mut self) -> Result<Vec<u8>> {
        collect_output(self.0.drain_runtime_events())
    }
}

/// The scheduler mode of timed cases: `CELOX_SCHEDULER` set to
/// `reference`, `compiled`, `differential` or `differential-runs`, by
/// default the library's.
#[allow(clippy::disallowed_methods)] // Opt-in test configuration is environment-driven.
fn scheduler_mode() -> SchedulerMode {
    match std::env::var("CELOX_SCHEDULER").as_deref() {
        Ok("reference") => SchedulerMode::Reference,
        Ok("compiled") => SchedulerMode::Compiled,
        Ok("differential") => SchedulerMode::Differential,
        Ok("differential-runs") => SchedulerMode::DifferentialRuns,
        Ok(other) => panic!("unknown CELOX_SCHEDULER mode `{other}`"),
        Err(_) => SchedulerMode::default(),
    }
}

/// The backends [`build`] accepts in this build.
pub fn backends() -> Vec<&'static str> {
    let mut backends = vec!["native", "native-image", "native-parallel", "interpreter"];
    #[cfg(any(
        all(target_arch = "x86_64", not(feature = "arm64-codegen")),
        all(target_arch = "aarch64", not(feature = "x86_64-codegen"))
    ))]
    backends.extend(["hotspot", "tiered"]);
    #[cfg(feature = "cranelift")]
    backends.extend(["cranelift", "cranelift-parallel"]);
    #[cfg(feature = "wasm-runtime")]
    backends.push("wasm");
    backends
}

pub fn build(design: &Design, backend: &str) -> Result<Box<dyn Backend>> {
    build_with_scheduler(design, backend, scheduler_mode())
}

#[cfg(hotspot_jit)]
#[test]
fn tiered_scheduler_checks_run_the_timed_design() {
    let mut design = Design::new(
        r#"module Top; initial begin #2 $display("done"); #1 $finish; end endmodule"#,
        "Top",
    );
    design.timed = true;
    for mode in [
        SchedulerMode::Reference,
        SchedulerMode::Differential,
        SchedulerMode::DifferentialRuns,
    ] {
        let mut sim = build_with_scheduler(&design, "tiered", mode).unwrap();
        sim.run_to_finish().unwrap();
        assert_eq!(sim.take_output().unwrap(), b"done\n", "{mode:?}");
    }
}

fn build_with_scheduler(
    design: &Design,
    backend: &str,
    scheduler: SchedulerMode,
) -> Result<Box<dyn Backend>> {
    celox_test_suite::validate_timed_design(design)?;
    let sources = design
        .sources
        .iter()
        .map(|source| (source.text.as_str(), source.path.as_path()))
        .collect::<Vec<_>>();
    if design.timed {
        let builder = design.parameters.iter().fold(
            Simulation::from_sv_sources(sources, &design.top)
                .scheduler_mode(scheduler)
                .four_state(design.four_state)
                .allow_inferred_latches(design.allow_inferred_latches)
                // The runner is an application boundary for diagnostics
                // such as `CELOX_SV_RECURSION_REPORT`.
                .diagnostics_from_env(),
            |builder, (name, value)| builder.param(name, *value),
        );
        return Ok(match backend {
            #[cfg(any(
                all(target_arch = "x86_64", not(feature = "arm64-codegen")),
                all(target_arch = "aarch64", not(feature = "x86_64-codegen"))
            ))]
            "hotspot" => Box::new(TimedBackend::new(builder.hotspot_jit(true).build_tiered()?)),
            // Preserve reference and differential loops, as well as
            // instrumentation that requires a scheduled program.
            #[cfg(hotspot_jit)]
            "tiered" if scheduler == SchedulerMode::Compiled && builder.stages_native_run() => {
                let mut sim = builder.build_tiered_run()?;
                sim.prepare_native_run()?;
                tracing::debug!(target: "celox::interpreter", "native scheduler prepared");
                let mut timed = TimedBackend::new(sim);
                // This setting is scoped to the test executable.
                #[allow(clippy::disallowed_methods)]
                let after = std::env::var("CELOX_VTEST_NATIVE_AFTER")
                    .ok()
                    .map(|s| s.parse::<std::num::NonZeroU64>())
                    .transpose()?
                    .map_or(1, std::num::NonZeroU64::get);
                timed.promotion = Some(Promotion {
                    after,
                    slots: 0,
                    apply: |sim, slots| {
                        tracing::debug!(target: "celox::interpreter", slots, "native scheduler requested");
                        sim.native_run_budget(slots, &mut [])
                            .map_err(|error| error.to_string())?;
                        if let Some((at, _, _)) = sim.native_run_timing()
                            && at == slots
                        {
                            tracing::debug!(target: "celox::interpreter", slots, "native scheduler installed");
                            return Ok(());
                        }
                        let (status, error) = sim.native_run_status();
                        Err(format!("expected the native scheduler at slot {slots}, got {status:?}: {error:?}").into())
                    },
                });
                Box::new(timed)
            }
            "tiered" => Box::new(TimedBackend::new(builder.build_tiered()?)),
            "interpreter" => Box::new(TimedBackend::new(builder.build_interpreter()?)),
            "native" => Box::new(TimedBackend::new(builder.build_native()?)),
            // The image goes through its container bytes, as an attached
            // image does, and the simulation takes its metadata from it.
            "native-image" => {
                let image = builder.compile_native()?.into_program_image();
                let image =
                    celox::NativeProgramImage::from_container_bytes(&image.to_container_bytes()?)?;
                Box::new(TimedBackend::new(
                    Simulation::from_sv_sources(Vec::new(), &design.top)
                        .scheduler_mode(scheduler)
                        .build_native_from_image(image)?,
                ))
            }
            #[cfg(feature = "cranelift")]
            "cranelift" => Box::new(TimedBackend::new(builder.build_cranelift()?)),
            "native-parallel" => Box::new(TimedBackend::new(
                builder
                    .threads(4)
                    .parallel_partition(celox::ParallelPartition::Always)
                    .build_native()?,
            )),
            #[cfg(feature = "cranelift")]
            "cranelift-parallel" => Box::new(TimedBackend::new(
                builder
                    .threads(4)
                    .parallel_partition(celox::ParallelPartition::Always)
                    .build_cranelift()?,
            )),
            #[cfg(feature = "wasm-runtime")]
            "wasm" => Box::new(TimedBackend::new(builder.build_wasm()?)),
            _ => return Err(format!("unknown backend: {backend}").into()),
        });
    }
    let builder = design.parameters.iter().fold(
        Simulator::from_sv_sources(sources, &design.top)
            .four_state(design.four_state)
            .allow_inferred_latches(design.allow_inferred_latches)
            .diagnostics_from_env(),
        |builder, (name, value)| builder.param(name, *value),
    );
    // Only language errors satisfy a rejection case; an unsupported construct
    // or a code generation failure fails it.
    let rejected = |error: celox::SimulatorError| -> celox_test_suite::Error {
        let language = matches!(
            error.kind(),
            celox::SimulatorErrorKind::Analyzer(_)
                | celox::SimulatorErrorKind::Frontend(_)
                | celox::SimulatorErrorKind::SIRParser(celox::ParserError::IllegalContext { .. })
        );
        if language {
            CompilationRejected(error.to_string()).into()
        } else {
            error.into()
        }
    };
    Ok(match backend {
        #[cfg(any(
            all(target_arch = "x86_64", not(feature = "arm64-codegen")),
            all(target_arch = "aarch64", not(feature = "x86_64-codegen"))
        ))]
        "hotspot" => Box::new(CeloxBackend(
            builder.hotspot_jit(true).build_tiered().map_err(rejected)?,
        )),
        "tiered" => Box::new(CeloxBackend(builder.build_tiered().map_err(rejected)?)),
        "interpreter" => Box::new(CeloxBackend(builder.build_interpreter().map_err(rejected)?)),
        "native" => Box::new(CeloxBackend(builder.build_native().map_err(rejected)?)),
        "native-image" => {
            let image = builder
                .compile_native()
                .map_err(rejected)?
                .into_program_image();
            let image =
                celox::NativeProgramImage::from_container_bytes(&image.to_container_bytes()?)?;
            Box::new(CeloxBackend(
                Simulator::from_sv_sources(Vec::new(), &design.top)
                    .build_native_from_image(image)
                    .map_err(rejected)?,
            ))
        }
        #[cfg(feature = "cranelift")]
        "cranelift" => Box::new(CeloxBackend(builder.build_cranelift().map_err(rejected)?)),
        "native-parallel" => Box::new(CeloxBackend(
            builder
                .threads(4)
                .parallel_partition(celox::ParallelPartition::Always)
                .build_native()
                .map_err(rejected)?,
        )),
        #[cfg(feature = "cranelift")]
        "cranelift-parallel" => Box::new(CeloxBackend(
            builder
                .threads(4)
                .parallel_partition(celox::ParallelPartition::Always)
                .build_cranelift()
                .map_err(rejected)?,
        )),
        #[cfg(feature = "wasm-runtime")]
        "wasm" => Box::new(CeloxBackend(builder.build_wasm().map_err(rejected)?)),
        _ => return Err(format!("unknown backend: {backend}").into()),
    })
}
