//! Running a timed testbench (a design whose top contains timed
//! processes, such as a SystemVerilog testbench) on the interpreter
//! backend, on both native and wasm32 hosts.
//!
//! The playground's TypeScript runtime only executes combinational and
//! flip-flop kernels, so a testbench that generates its own clock and
//! checks results in `initial` blocks needs this engine: the schedule of
//! [`celox_runtime::SimulationState`] driven by [`celox::TimedInterpExecutor`].

use super::*;
use celox::SimBackend as _;
use celox_runtime::{ResolvedSchedule, SimulationState};

/// Safety caps on captured `$display`/`$write`/severity output so a tight
/// display loop cannot exhaust browser memory.
const MAX_OUTPUT_LINES: usize = 10_000;
const MAX_OUTPUT_BYTES: usize = 512 * 1024;
/// Default safety cap (4 MiB) on in-memory VCD output.
const DEFAULT_MAX_VCD_BYTES: u64 = 4 * 1024 * 1024;

/// Options for [`run_timed_testbench`].
#[derive(Default)]
#[napi(object)]
pub struct NapiTimedTestbenchOptions {
    /// Maximum scheduler steps before aborting with a step-limit error.
    /// Defaults to 1,000,000.
    pub max_steps: Option<u32>,
    /// Enable four-state (`0`/`1`/`X`/`Z`) simulation semantics.
    /// Defaults to `false`.
    pub four_state: Option<bool>,
    /// Automatically record all dumpable design signals into a VCD trace
    /// returned in the JSON `"vcd"` field. Defaults to `false`.
    ///
    /// SystemVerilog `$dumpfile`/`$dumpvars` tasks are always supported even
    /// when this flag is `false`, and take precedence if executed.
    pub vcd: Option<bool>,
    /// Maximum VCD output size in bytes (host safety cap). Defaults to 4 MiB;
    /// pass `0` to disable the host cap.
    pub max_vcd_bytes: Option<u32>,
}

#[derive(Default)]
struct OutputCollector {
    lines: Vec<String>,
    pending: String,
    bytes: usize,
    truncated: bool,
    had_error: bool,
    fatal_error: Option<String>,
    missed_error: Option<String>,
    finished: bool,
    stopped: bool,
}

impl OutputCollector {
    fn push_line(&mut self, line: String) {
        if self.truncated {
            return;
        }
        if self.lines.len() >= MAX_OUTPUT_LINES || self.bytes + line.len() > MAX_OUTPUT_BYTES {
            self.truncated = true;
            self.lines.push("... (output truncated)".to_string());
            return;
        }
        self.bytes += line.len();
        self.lines.push(line);
    }

    fn append_text(&mut self, text: &str, newline: bool) {
        if self.truncated {
            return;
        }
        for (idx, part) in text.split('\n').enumerate() {
            if idx > 0 {
                let line = std::mem::take(&mut self.pending);
                self.push_line(line);
            }
            if !self.truncated {
                let remaining = MAX_OUTPUT_BYTES.saturating_sub(self.bytes + self.pending.len());
                if part.len() <= remaining {
                    self.pending.push_str(part);
                } else {
                    self.truncated = true;
                    let line = std::mem::take(&mut self.pending);
                    if !line.is_empty() {
                        self.lines.push(line);
                    }
                    self.lines.push("... (output truncated)".to_string());
                    return;
                }
            }
        }
        if newline && !self.truncated {
            let line = std::mem::take(&mut self.pending);
            self.push_line(line);
        }
    }

    fn finish_pending(&mut self) {
        if !self.pending.is_empty() {
            let line = std::mem::take(&mut self.pending);
            self.push_line(line);
        }
    }

    fn ingest(&mut self, events: Vec<celox::RuntimeEvent>) {
        for event in events {
            match event {
                celox::RuntimeEvent::Display { message } => {
                    let text = String::from_utf8_lossy(&message);
                    self.append_text(&text, true);
                }
                celox::RuntimeEvent::Write { message } => {
                    let text = String::from_utf8_lossy(&message);
                    self.append_text(&text, false);
                }
                celox::RuntimeEvent::Report(report) => {
                    let rendered = String::from_utf8_lossy(&report.render()).into_owned();
                    match report.severity {
                        celox::Severity::Fatal => {
                            self.had_error = true;
                            if self.fatal_error.is_none() {
                                self.fatal_error = Some(rendered.clone());
                            }
                        }
                        celox::Severity::Error => {
                            self.had_error = true;
                        }
                        celox::Severity::Warning | celox::Severity::Info => {}
                    }
                    self.append_text(&rendered, true);
                }
                celox::RuntimeEvent::Finish => {
                    self.finished = true;
                }
                celox::RuntimeEvent::Stop => {
                    self.stopped = true;
                }
                celox::RuntimeEvent::Missed { count } => {
                    // Lost records could have included an `$error` or `$fatal`,
                    // so fail conservatively instead of reporting a false pass.
                    self.had_error = true;
                    if self.missed_error.is_none() {
                        self.missed_error = Some(format!(
                            "runtime event ring overflowed ({count} event(s) lost); testbench outcome is inconclusive"
                        ));
                    }
                }
            }
        }
    }
}

/// Compile `sources` and run the timed testbench rooted at `top` until it
/// finishes (`$finish`), stops (`$stop`), runs out of work, fails, or reaches
/// `max_steps` scheduler steps. Returns a JSON object:
///
/// `{ "passed": bool, "finished": bool, "time": number,
///    "signals": { "<path>": "<decimal value>", ... },
///    "signalMasks": { "<path>": "<decimal X/Z mask>", ... },
///    "output": [ "<display or report line>", ... ],
///    "error": string | null,
///    "vcd": string | null,
///    "vcdFile": string | null }`
///
/// `passed` means the run finished (`$finish`) without a scheduler, `$fatal`,
/// `$error`, or lost-runtime-event failure; a testbench may additionally
/// report check results through its signals (for example an `errors` counter)
/// or `$display` output.
#[napi]
pub fn run_timed_testbench(
    sources: Vec<NapiSourceFile>,
    top: String,
    options: Option<NapiTimedTestbenchOptions>,
) -> Result<String> {
    let max_steps = u64::from(
        options
            .as_ref()
            .and_then(|o| o.max_steps)
            .unwrap_or(1_000_000),
    );
    let four_state = options.as_ref().and_then(|o| o.four_state).unwrap_or(false);
    let record_vcd = options.as_ref().and_then(|o| o.vcd).unwrap_or(false);
    let max_vcd_bytes = options
        .as_ref()
        .and_then(|o| o.max_vcd_bytes)
        .map_or(DEFAULT_MAX_VCD_BYTES, u64::from);

    let src_pairs: Vec<(String, std::path::PathBuf)> = sources
        .into_iter()
        .map(|s| (s.content, std::path::PathBuf::from(s.path)))
        .collect();
    let (veryl_pairs, sv_pairs) = partition_hdl_sources(&src_pairs);
    let veryl_refs: Vec<(&str, &std::path::Path)> = veryl_pairs
        .iter()
        .map(|(s, p)| (s.as_str(), p.as_path()))
        .collect();
    let sv_refs: Vec<(&str, &std::path::Path)> = sv_pairs
        .iter()
        .map(|(s, p)| (s.as_str(), p.as_path()))
        .collect();

    let trace_opts = celox::TraceOptions::default();
    let policy = celox::DiagnosticPolicy::default();
    let opt = celox::OptimizeOptions::default();
    let (program, _warnings) = match (veryl_refs.is_empty(), sv_refs.is_empty()) {
        (false, true) | (true, true) => celox::compile_to_sir_with_diagnostic_policy(
            &veryl_refs,
            &top,
            &[],
            &[],
            four_state,
            &trace_opts,
            None,
            None,
            None,
            None,
            &[],
            &opt,
            &policy,
        ),
        (true, false) => celox::compile_sv_to_sir_with_diagnostic_policy(
            &sv_refs,
            &top,
            &[],
            &[],
            four_state,
            &trace_opts,
            None,
            None,
            None,
            None,
            &[],
            &opt,
            &policy,
        ),
        (false, false) => celox::compile_mixed_to_sir_with_diagnostic_policy(
            &veryl_refs,
            &sv_refs,
            &top,
            &[],
            &[],
            four_state,
            &trace_opts,
            None,
            None,
            None,
            None,
            &[],
            &opt,
            &policy,
        ),
    }
    .map_err(|e| Error::from_reason(format!("{e}")))?;

    let has_sv_vcd = program
        .runtime_schema
        .host_request_sites
        .iter()
        .any(|site| site.kind == celox_design::HostRequestKind::Vcd);
    let vcd_recording = record_vcd || has_sv_vcd;
    let layout_mode = if vcd_recording {
        celox::MemoryLayoutMode::Packed
    } else {
        celox::MemoryLayoutMode::ElementStrided
    };
    let mut laid_out = program.into_laid_out_with_mode(four_state, layout_mode);
    if vcd_recording {
        laid_out.enable_vcd_tracking();
    }
    let mut executor = celox::TimedInterpExecutor::new(&laid_out, four_state)
        .map_err(|e| Error::from_reason(format!("{e}")))?;
    executor.set_event_cap(MAX_OUTPUT_LINES, MAX_OUTPUT_BYTES);
    if record_vcd {
        executor.enable_vcd(max_vcd_bytes);
    } else {
        executor.set_vcd_max_bytes(max_vcd_bytes);
    }

    let schedule =
        celox_design::schedule::ScheduleModel::derive(&laid_out.design, &laid_out.runtime_schema);
    let mut state = SimulationState::new(
        executor.backend(),
        ResolvedSchedule::resolve(executor.backend(), &schedule),
    );
    state.set_process_names(
        laid_out
            .runtime_schema
            .process_origins
            .iter()
            .map(ToString::to_string)
            .collect(),
    );

    let mut collector = OutputCollector::default();
    let drain_events = |collector: &mut OutputCollector,
                        executor: &mut celox::TimedInterpExecutor<'_>,
                        time: u64| {
        let events = executor.drain_runtime_events(celox::RuntimeFormatContext {
            tb_time: Some(time),
            scope: None,
        });
        if !events.is_empty() {
            collector.ingest(events);
        }
    };

    let mut error: Option<String> = None;
    let mut steps = 0u64;
    loop {
        if steps >= max_steps {
            error = Some(format!("step limit of {max_steps} reached"));
            break;
        }
        match state.step(&mut executor) {
            Ok(Some(_)) => {
                steps += 1;
                drain_events(&mut collector, &mut executor, state.time());
            }
            Ok(None) => {
                drain_events(&mut collector, &mut executor, state.time());
                break;
            }
            Err(e) => {
                drain_events(&mut collector, &mut executor, state.time());
                error = Some(match &e {
                    celox::RuntimeErrorCode::Fatal { message, .. }
                    | celox::RuntimeErrorCode::Runtime { message, .. } => message.clone(),
                    _ => format!("{e:?}"),
                });
                break;
            }
        }
        if state.is_finished()
            || collector.finished
            || executor.ever_finished()
            || collector.stopped
            || executor.ever_stopped()
            || collector.fatal_error.is_some()
        {
            break;
        }
    }
    drain_events(&mut collector, &mut executor, state.time());
    collector.finish_pending();
    if executor.output_truncated() && !collector.truncated {
        collector.truncated = true;
        collector.lines.push("... (output truncated)".to_string());
    }
    if executor.had_error() {
        collector.had_error = true;
    }
    if executor.missed_events() > 0 {
        collector.had_error = true;
        if collector.missed_error.is_none() {
            collector.missed_error = Some(format!(
                "runtime event ring overflowed ({} event(s) lost); testbench outcome is inconclusive",
                executor.missed_events()
            ));
        }
    }

    if let Some(fatal) = collector.fatal_error.take() {
        error = Some(fatal);
    } else if error.is_none() {
        error = collector.missed_error.take();
    }
    let finished = state.is_finished() || collector.finished || executor.ever_finished();
    let time = state.time();

    // Read every named signal of the design for the caller to inspect.
    let mut signals = serde_json::Map::new();
    let mut signal_masks = serde_json::Map::new();
    for addr in laid_out.design.state_objects.keys() {
        let Some(variable) = laid_out.design.variable(addr) else {
            continue;
        };
        let Some(instance) = laid_out.design.instance(addr.instance_id) else {
            continue;
        };
        if !instance.resolves_path_to(&variable.path, *addr) {
            continue;
        }
        let name = laid_out.get_path(addr);
        let slot = executor.backend().resolve_signal(addr);
        if four_state {
            let (value, mask) = executor.backend().get_four_state(slot);
            signals.insert(name.clone(), serde_json::Value::String(value.to_string()));
            if mask.iter_u64_digits().any(|w| w != 0) {
                signal_masks.insert(name, serde_json::Value::String(mask.to_string()));
            }
        } else {
            let value = executor.backend().get(slot);
            signals.insert(name, serde_json::Value::String(value.to_string()));
        }
    }

    let (vcd_file, vcd_text) = match executor.finish_vcd() {
        Ok(Some((filename, text))) => (filename, Some(text)),
        Ok(None) => (None, None),
        Err(err) => {
            if error.is_none() {
                error = Some(format!("{err}"));
            }
            (None, None)
        }
    };

    let output = serde_json::json!({
        "passed": finished && error.is_none() && !collector.had_error,
        "finished": finished,
        "time": time,
        "signals": signals,
        "signalMasks": signal_masks,
        "output": collector.lines,
        "error": error,
        "vcd": vcd_text,
        "vcdFile": vcd_file,
    });
    serde_json::to_string(&output)
        .map_err(|e| Error::from_reason(format!("Failed to serialize result: {e}")))
}
