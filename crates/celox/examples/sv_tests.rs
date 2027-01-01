//! Single-case compiler driver for the official sv-tests runner.
//!
//! Metadata, timeouts, expected failures and output assertions belong to
//! sv-tests. This process reports only compiler/simulator success or failure.
//!
//! ```text
//! sv_tests --mode preprocessing|parsing|elaboration|plan|simulation --state-mode 2state|4state \
//!     [--single-unit] [--source-encoding utf8|non-utf8-comments] [--top NAME] [--define NAME[=VALUE]] [--include DIR] [--sdf-corner min|typ|max] [--plusarg ARG] [--simvariant ARG] [--dpi-source FILE] -- FILE...
//! ```

#![allow(clippy::disallowed_methods)] // This binary is the process environment boundary.

// The allocator of the `celox` CLI, which this driver stands in for.
#[global_allocator]
static ALLOCATOR: mimalloc::MiMalloc = mimalloc::MiMalloc;

use std::{collections::BTreeSet, env, path::PathBuf, process::ExitCode};

#[path = "../src/bin/celox/sv_files.rs"]
mod sv_files;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    Preprocessing,
    Parsing,
    Elaboration,
    /// Elaboration up to the compiled scheduler's plan, which is printed;
    /// no code is generated (not an sv-tests mode).
    Plan,
    Simulation,
}

#[derive(Debug)]
struct Options {
    mode: Mode,
    four_state: bool,
    single_unit: bool,
    top: Option<String>,
    defines: Vec<(String, Option<String>)>,
    includes: Vec<PathBuf>,
    plusargs: Vec<String>,
    simvariants: Vec<String>,
    sdf_corner: celox::SdfCorner,
    files: Vec<PathBuf>,
    native: Vec<PathBuf>,
    source_encoding: celox_sv_analyzer::syntax::SourceEncoding,
    /// Stop a simulation once its time reaches this (not an sv-tests
    /// option): a window of a long run, for measuring it.
    max_time: Option<u64>,
}

fn parse_options(args: &[String]) -> Result<Options, String> {
    let mut mode = None;
    let mut four_state = None;
    let mut single_unit = false;
    let mut top = None;
    let mut defines = Vec::new();
    let mut includes = Vec::new();
    let mut plusargs = Vec::new();
    let mut simvariants = Vec::new();
    let mut sdf_corner = None;
    let mut files = Vec::new();
    let mut native = Vec::new();
    let mut source_encoding = Default::default();
    let mut max_time = None;
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        if arg == "--" {
            files.extend(args.map(PathBuf::from));
            break;
        }
        if arg == "--single-unit" {
            single_unit = true;
            continue;
        }
        if !arg.starts_with('-') {
            files.push(arg.into());
            continue;
        }
        let value = args
            .next()
            .ok_or_else(|| format!("missing value for {arg}"))?;
        match arg.as_str() {
            "--mode" if mode.is_none() => {
                mode = Some(match value.as_str() {
                    "preprocessing" => Mode::Preprocessing,
                    "parsing" => Mode::Parsing,
                    "elaboration" => Mode::Elaboration,
                    "plan" => Mode::Plan,
                    "simulation" => Mode::Simulation,
                    _ => return Err(format!("unsupported mode: {value}")),
                })
            }
            "--state-mode" if four_state.is_none() => {
                four_state = Some(match value.as_str() {
                    "2state" => false,
                    "4state" => true,
                    _ => return Err(format!("unsupported state mode: {value}")),
                })
            }
            "--top" if top.is_none() && !value.is_empty() => top = Some(value.clone()),
            "--source-encoding" => {
                source_encoding = match value.as_str() {
                    "utf8" => celox_sv_analyzer::syntax::SourceEncoding::Utf8,
                    "non-utf8-comments" => {
                        celox_sv_analyzer::syntax::SourceEncoding::NonUtf8Comments
                    }
                    _ => return Err(format!("unsupported source encoding: {value}")),
                };
            }
            "--define" => {
                let (name, replacement) = value
                    .split_once('=')
                    .map_or((value.as_str(), None), |(name, value)| {
                        (name, Some(value.to_string()))
                    });
                if name.is_empty()
                    || !name.bytes().enumerate().all(|(index, byte)| {
                        byte.is_ascii_alphabetic()
                            || byte == b'_'
                            || index > 0 && (byte.is_ascii_digit() || byte == b'$')
                    })
                {
                    return Err(format!("invalid macro name: {name}"));
                }
                defines.push((name.to_string(), replacement));
            }
            "--dpi-source" => native.push(value.into()),
            "--include" => includes.push(value.into()),
            "--sdf-corner" if sdf_corner.is_none() => {
                sdf_corner = Some(match value.as_str() {
                    "min" => celox::SdfCorner::Minimum,
                    "typ" => celox::SdfCorner::Typical,
                    "max" => celox::SdfCorner::Maximum,
                    _ => return Err(format!("invalid SDF corner: {value}")),
                });
            }
            "--plusarg" => plusargs.push(value.clone()),
            "--simvariant" => simvariants.push(value.clone()),
            "--max-time" if max_time.is_none() => {
                max_time = Some(
                    value
                        .parse()
                        .map_err(|_| format!("invalid simulation time: {value}"))?,
                );
            }
            _ => return Err(format!("unknown, duplicate or invalid option: {arg}")),
        }
    }
    if files.is_empty() {
        return Err("no input files".to_string());
    }
    Ok(Options {
        mode: mode.ok_or("--mode is required")?,
        four_state: four_state.ok_or("--state-mode is required")?,
        top,
        single_unit,
        defines,
        includes,
        plusargs,
        simvariants,
        sdf_corner: sdf_corner.unwrap_or_default(),
        files,
        native,
        source_encoding,
        max_time,
    })
}

/// Select roots from parsed instantiations, including inactive generate
/// branches (IEEE 1800-2023 23.3.1). Every top-level module is simulated, the
/// ones after the first together with it.
fn select_tops(
    parsed: &[celox_sv_analyzer::ParsedSource],
    explicit: Option<&str>,
) -> Result<Vec<String>, String> {
    if let Some(top) = explicit {
        return Ok(vec![top.to_string()]);
    }
    // Declarations and references name a module alike, `\\foo ` as `foo`
    // (IEEE 1800-2023 5.6.1).
    let names: BTreeSet<_> = parsed
        .iter()
        .flat_map(|source| {
            source
                .module_names()
                .iter()
                .filter(|name| source.required_module_parameters(name).next().is_none())
        })
        .map(|name| celox_sv_analyzer::normalize_identifier(name))
        .collect();
    let referenced: BTreeSet<_> = parsed
        .iter()
        .flat_map(|source| source.component_references())
        .collect();
    let roots: Vec<_> = names.difference(&referenced).cloned().collect();
    if roots.is_empty() {
        return Err(
            "elaboration requires a module root; none found in the parsed sources".to_string(),
        );
    }
    Ok(roots)
}

fn run(options: &Options) -> Result<(), String> {
    for include in &options.includes {
        if !include.is_dir() {
            return Err(format!(
                "include directory is unavailable: {}",
                include.display()
            ));
        }
    }
    let includes: Vec<_> = options.includes.iter().map(PathBuf::as_path).collect();
    let unit_size = if options.single_unit {
        options.files.len()
    } else {
        1
    };
    let mut texts = Vec::new();
    let rewrite = options.mode == Mode::Simulation && !options.native.is_empty();
    for paths in options.files.chunks(unit_size) {
        let inputs = sv_files::read_unit(paths, options.source_encoding)?;
        let expanded = if options.single_unit || rewrite {
            let sources: Vec<_> = inputs
                .iter()
                .map(|(text, path)| (text.as_str(), path.as_path()))
                .collect();
            let preprocess = if rewrite {
                celox_sv_analyzer::syntax::preprocess_for_rewrite
            } else {
                celox_sv_analyzer::syntax::preprocess_sources_with_encoding
            };
            preprocess(
                &sources,
                &options.defines,
                &includes,
                options.source_encoding,
            )
        } else {
            let (text, path) = &inputs[0];
            celox_sv_analyzer::syntax::preprocess_source_with_encoding(
                text,
                path,
                &options.defines,
                &includes,
                options.source_encoding,
            )
        }
        .map_err(|error| error.to_string())?;
        report_preprocessor_warnings(&expanded.warnings);
        texts.push((expanded.text, paths[0].clone()));
    }
    if options.mode == Mode::Preprocessing {
        for (text, _) in &texts {
            print!("{text}");
        }
        return Ok(());
    }
    let native = if rewrite {
        celox::DpiSources::prepare_with_options(
            &mut texts,
            &options.native,
            &options.includes,
            &[],
            &celox::DpiSourceOptions {
                tops: options.top.iter().cloned().collect(),
                ..Default::default()
            },
        )
        .map_err(|error| error.to_string())?
    } else {
        celox::DpiSources::default()
    };
    let sources: Vec<_> = texts
        .iter()
        .map(|(text, path)| (text.as_str(), path.as_path()))
        .collect();
    // ParsedSource also builds semantic module metadata. Parsing-only cases
    // must stop at the syntax tree, before that analysis or root selection.
    if options.mode == Mode::Parsing {
        for (code, path) in sources {
            celox_sv_analyzer::syntax::check_syntax(code, path)
                .map_err(|error| error.to_string())?;
        }
        return Ok(());
    }
    let parsed = celox_sv_analyzer::ParsedSource::parse_units(&sources, false)
        .map_err(|error| error.to_string())?;
    // Sources of packages and compilation-unit items alone, such as
    // classes, elaborate those scopes (IEEE 1800-2023 3.12.1).
    if options.mode == Mode::Elaboration
        && options.top.is_none()
        && parsed.iter().all(|source| source.module_names().is_empty())
    {
        let parsed = parsed.iter().collect::<Vec<_>>();
        let packages = celox_sv_analyzer::ParsedSource::analyze_packages(&parsed)
            .map_err(|error| error.to_string())?;
        if let Some(error) = packages.compilation_unit_error() {
            return Err(error.to_string());
        }
        return Ok(());
    }
    let tops = select_tops(&parsed, options.top.as_deref())?;
    match options.mode {
        Mode::Preprocessing | Mode::Parsing => {
            unreachable!("preprocessing and parsing returned before root selection")
        }
        // A Simulator rejects designs with processes, which it does not run.
        // The driver is an application boundary for diagnostics such as
        // `CELOX_SV_RECURSION_REPORT`.
        Mode::Plan => {
            let start = std::time::Instant::now();
            let report = celox::Simulation::from_sv_sources(sources, &tops[0])
                .tops(tops.clone())
                .four_state(options.four_state)
                .diagnostics_from_env()
                .build_plan();
            tracing::debug!("[elaboration] plan: {:?}", start.elapsed());
            print!("{}", report.map_err(|error| error.to_string())?);
            Ok(())
        }
        Mode::Elaboration => {
            let start = std::time::Instant::now();
            // Elaborate all roots without requiring an execution order
            // for the design or a C implementation of its DPI imports.
            celox::Simulation::from_sv_sources(sources, &tops[0])
                .tops(tops.clone())
                .four_state(options.four_state)
                .diagnostics_from_env()
                .check_sv_elaboration()
                .map_err(|error| error.to_string())?;
            tracing::debug!("[elaboration] total: {:?}", start.elapsed());
            Ok(())
        }
        Mode::Simulation => {
            let top = &tops[0];
            // Each upstream simvariant starts a fresh run. Explicit plusargs
            // apply together in every run, including the default one.
            let variants: Vec<Vec<String>> = if options.simvariants.is_empty() {
                vec![options.plusargs.clone()]
            } else {
                options
                    .simvariants
                    .iter()
                    .map(|arg| {
                        let mut args = options.plusargs.clone();
                        args.push(arg.clone());
                        args
                    })
                    .collect()
            };
            if let [plusargs] = variants.as_slice() {
                // SAFETY: the native test sources implement the prepared design.
                let sim = unsafe {
                    celox::Simulation::from_sv_sources(sources, top).dpi_sources(&native)
                }
                .map_err(|error| error.to_string())?
                .tops(tops.clone())
                .four_state(options.four_state)
                .diagnostics_from_env()
                .plusargs(plusargs.clone())
                .build()
                .map_err(|error| error.to_string())?;
                return simulate(sim, options);
            }
            simulate_variants(
                sources,
                &tops,
                options.four_state,
                &variants,
                &native,
                options,
            )
        }
    }
}

/// Run each of `variants` in a fresh simulation of `top`. Plusargs are read
/// at run time (IEEE 1800-2023 21.6), so the design compiles once and each
/// variant starts its own instance of the one compiled program: no variable,
/// heap, random or scheduler state is shared, while the analysis and code
/// generation of a large design such as UVM run once rather than per
/// variant. Only the host's native backend loads the image: a build with a
/// cross-codegen feature compiles for the other architecture, and simulates
/// on Cranelift as `celox::DefaultBackend` does.
#[cfg(any(
    all(target_arch = "x86_64", not(feature = "arm64-codegen")),
    all(target_arch = "aarch64", not(feature = "x86_64-codegen"))
))]
#[cfg_attr(not(test), allow(dead_code))]
const VARIANTS_SHARE_AN_IMAGE: bool = true;
#[cfg(any(
    all(target_arch = "x86_64", not(feature = "arm64-codegen")),
    all(target_arch = "aarch64", not(feature = "x86_64-codegen"))
))]
fn simulate_variants(
    sources: Vec<(&str, &std::path::Path)>,
    tops: &[String],
    four_state: bool,
    variants: &[Vec<String>],
    native: &celox::DpiSources,
    options: &Options,
) -> Result<(), String> {
    // SAFETY: the native test sources implement the prepared design.
    let image =
        unsafe { celox::Simulation::from_sv_sources(sources, &tops[0]).dpi_sources(native) }
            .map_err(|error| error.to_string())?
            .tops(tops.to_vec())
            .four_state(four_state)
            .diagnostics_from_env()
            .compile_native()
            .map_err(|error| error.to_string())?
            .into_program_image();
    for plusargs in variants {
        // SAFETY: the native test sources implement the prepared design.
        let sim = unsafe { celox::Simulation::from_sv_sources(Vec::new(), "").dpi_sources(native) }
            .map_err(|error| error.to_string())?
            .diagnostics_from_env()
            .plusargs(plusargs.clone())
            .build_native_from_image(image.clone())
            .map_err(|error| error.to_string())?;
        simulate(sim, options)?;
    }
    Ok(())
}

/// Run each of `variants` in a simulation of `top` built for it, without a
/// native image the host can load.
#[cfg(not(any(
    all(target_arch = "x86_64", not(feature = "arm64-codegen")),
    all(target_arch = "aarch64", not(feature = "x86_64-codegen"))
)))]
#[cfg_attr(not(test), allow(dead_code))]
const VARIANTS_SHARE_AN_IMAGE: bool = false;
#[cfg(not(any(
    all(target_arch = "x86_64", not(feature = "arm64-codegen")),
    all(target_arch = "aarch64", not(feature = "x86_64-codegen"))
)))]
fn simulate_variants(
    sources: Vec<(&str, &std::path::Path)>,
    tops: &[String],
    four_state: bool,
    variants: &[Vec<String>],
    native: &celox::DpiSources,
    options: &Options,
) -> Result<(), String> {
    for plusargs in variants {
        // SAFETY: the native test sources implement the prepared design.
        let sim = unsafe {
            celox::Simulation::from_sv_sources(sources.clone(), &tops[0]).dpi_sources(native)
        }
        .map_err(|error| error.to_string())?
        .tops(tops.to_vec())
        .four_state(four_state)
        .diagnostics_from_env()
        .plusargs(plusargs.clone())
        .build()
        .map_err(|error| error.to_string())?;
        simulate(sim, options)?;
    }
    Ok(())
}

/// Runs the simulation until `$finish` or until no event is left. A run
/// that issued a run-time error (`$error`, or a failed assertion's default
/// action) still runs to its end, then fails, as a Verilator model does: the
/// exit status of a simulation is tool-specific (IEEE 1800-2023 20.10).
/// With `options.max_time`, the run ends at that time without finishing: no event
/// after it runs, and the errors reported before it still fail the run.
fn simulate(mut sim: celox::Simulation, options: &Options) -> Result<(), String> {
    use std::io::Write as _;
    sim.set_sdf_corner(options.sdf_corner);
    let max_time = options.max_time;
    let mut stdout = std::io::stdout().lock();
    let mut errors = 0usize;
    let mut output = |sim: &mut celox::Simulation| -> Result<(), String> {
        let mut fatal = None;
        for event in sim.drain_runtime_events() {
            if let celox::RuntimeEvent::Report(celox::Report {
                severity: celox::Severity::Error,
                ..
            }) = event
            {
                errors += 1;
            }
            match event {
                celox::RuntimeEvent::Report(celox::Report {
                    severity: celox::Severity::Fatal,
                    message,
                    ..
                }) => {
                    stdout.write_all(&message).unwrap();
                    stdout.write_all(b"\n").unwrap();
                    fatal = Some(format!(
                        "$fatal: {}",
                        std::str::from_utf8(&message)
                            .map(str::to_owned)
                            .unwrap_or_else(|_| message.escape_ascii().to_string())
                    ));
                }
                celox::RuntimeEvent::Display { message }
                | celox::RuntimeEvent::Report(celox::Report { message, .. }) => {
                    stdout.write_all(&message).unwrap();
                    stdout.write_all(b"\n").unwrap();
                }
                celox::RuntimeEvent::Write { message } => stdout.write_all(&message).unwrap(),
                celox::RuntimeEvent::Finish | celox::RuntimeEvent::Stop => {}
                celox::RuntimeEvent::Missed { count } => {
                    return Err(format!("{count} runtime events were lost"));
                }
            }
        }
        fatal.map_or(Ok(()), Err)
    };
    let start = std::time::Instant::now();
    let mut steps = 0u64;
    let mut last_report = start;
    let initial = sim.eval_comb().map_err(|error| error.to_string());
    output(&mut sim)?;
    initial?;
    // Whether the run stopped at the end of the window.
    let mut window = false;
    while !sim.is_finished() {
        if last_report.elapsed() >= std::time::Duration::from_secs(30) {
            report_simulation(&sim, start, steps, "progress");
            last_report = std::time::Instant::now();
        }
        steps += 1;
        // A window runs no event past its end: each step stops there.
        let ended = match max_time {
            Some(max_time) => sim
                .run_until_bounded(max_time, 1)
                .map(|reached| reached || sim.time() >= max_time),
            None => sim.step().map(|step| step.is_none()),
        }
        .map_err(|error| error.to_string());
        output(&mut sim)?;
        // A batch run has no interactive mode to suspend into, so it ends at
        // `$stop`, as `vvp -n` does.
        if sim.is_stopped() {
            break;
        }
        if ended? {
            window = max_time.is_some();
            break;
        }
    }
    if !window && !sim.is_stopped() {
        // Quiescence ends this batch run, but is not itself terminal for the
        // reusable Simulation API (a host can still supply new inputs).
        let finished = sim.finish().map_err(|error| error.to_string());
        output(&mut sim)?;
        finished?;
    }
    report_simulation(&sim, start, steps, if window { "window" } else { "end" });
    match errors {
        0 => Ok(()),
        count => Err(format!("run-time errors reported: {count}")),
    }
}

/// Reports, as a `[simulation]` timing event (see [`PhaseTimingReport`]),
/// how long the simulation ran, how far and what its scheduler did.
fn report_simulation(sim: &celox::Simulation, start: std::time::Instant, steps: u64, at: &str) {
    let stats = sim.scheduler_stats();
    tracing::debug!(
        "[simulation] {at} wall={:?} time={} steps={steps} compiled_slots={} compiled_runs={} reference_steps={} native_service_calls={}",
        start.elapsed(),
        sim.time(),
        stats.compiled_slots,
        stats.compiled_runs,
        stats.reference_steps,
        stats.native_service_calls,
    );
}

/// Prints the compiler's timing events (`[phase-timing]`, `[sv-frontend]`,
/// `[native-timing]` and the like) to stderr, each with the time since the
/// driver started, when `CELOX_PHASE_TIMING` asks for them. The library
/// emits them as `tracing` events and installs no subscriber of its own.
struct PhaseTimingReport {
    start: std::time::Instant,
}

impl tracing::Subscriber for PhaseTimingReport {
    fn enabled(&self, metadata: &tracing::Metadata<'_>) -> bool {
        *metadata.level() <= tracing::Level::DEBUG
    }
    fn new_span(&self, _: &tracing::span::Attributes<'_>) -> tracing::span::Id {
        tracing::span::Id::from_u64(1)
    }
    fn record(&self, _: &tracing::span::Id, _: &tracing::span::Record<'_>) {}
    fn record_follows_from(&self, _: &tracing::span::Id, _: &tracing::span::Id) {}
    #[allow(clippy::disallowed_macros)] // The report goes to the driver's stderr.
    fn event(&self, event: &tracing::Event<'_>) {
        struct Message(String);
        impl tracing::field::Visit for Message {
            fn record_debug(&mut self, field: &tracing::field::Field, value: &dyn std::fmt::Debug) {
                use std::fmt::Write;
                if field.name() == "message" {
                    let _ = write!(self.0, "{value:?}");
                } else {
                    let _ = write!(self.0, " {}={value:?}", field.name());
                }
            }
        }
        let mut message = Message(String::new());
        event.record(&mut message);
        // Phase-level lines only; the compiler's per-unit statistics would
        // dominate the run they measure.
        if ![
            "[phase-timing]",
            "[sv-frontend]",
            "[analysis]",
            "[flatten]",
            "[elaboration]",
            "[simulation]",
        ]
        .iter()
        .any(|prefix| message.0.starts_with(prefix))
        {
            return;
        }
        eprintln!(
            "[{:>10.1} ms] {}",
            self.start.elapsed().as_secs_f64() * 1000.0,
            message.0
        );
    }
    fn enter(&self, _: &tracing::span::Id) {}
    fn exit(&self, _: &tracing::span::Id) {}
}

/// Print what the preprocessor accepted on stderr, as the driver's other
/// compilation warnings are.
#[allow(clippy::disallowed_macros)] // CLI diagnostics intentionally use stderr.
fn report_preprocessor_warnings(warnings: &[celox_sv_analyzer::syntax::SourceWarning]) {
    for warning in celox_frontend_sv::FrontendWarning::preprocessor(warnings) {
        eprintln!(
            "{}",
            celox::render_diagnostic(&celox::CompilationWarning::SystemVerilog(warning))
        );
    }
}

#[allow(clippy::disallowed_macros)] // CLI diagnostics intentionally use stderr.
fn main() -> ExitCode {
    if env::var_os("CELOX_PHASE_TIMING").is_some_and(|value| value != "0") {
        let _ = tracing::subscriber::set_global_default(PhaseTimingReport {
            start: std::time::Instant::now(),
        });
    }
    let args: Vec<String> = env::args().skip(1).collect();
    if args.as_slice() == ["--version"] {
        println!("Celox {}", env!("CARGO_PKG_VERSION"));
        return ExitCode::SUCCESS;
    }
    let options = match parse_options(&args) {
        Ok(options) => options,
        Err(error) => {
            eprintln!(
                "{error}\nusage: sv_tests --mode preprocessing|parsing|elaboration|plan|simulation --state-mode 2state|4state [--single-unit] [--source-encoding utf8|non-utf8-comments] [--top NAME] [--define NAME[=VALUE]] [--include DIR] [--sdf-corner min|typ|max] [--plusarg ARG] [--simvariant ARG] [--dpi-source FILE] -- FILE..."
            );
            return ExitCode::from(2);
        }
    };
    match run(&options) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn variants_share_an_image_only_where_the_default_backend_is_native() {
        // A build with a cross-codegen feature compiles native code for the
        // other architecture, which the host cannot load: its variants are
        // built each on the default backend, Cranelift.
        let native = std::any::type_name::<celox::DefaultBackend>().ends_with("NativeBackend");
        assert_eq!(VARIANTS_SHARE_AN_IMAGE, native);
    }
    use std::path::Path;

    fn options(args: &[&str]) -> Result<Options, String> {
        parse_options(&args.iter().map(|arg| arg.to_string()).collect::<Vec<_>>())
    }

    #[test]
    fn accepts_compiler_inputs_and_rejects_unimplemented_modes() {
        let o = options(&[
            "--mode",
            "simulation",
            "--state-mode",
            "4state",
            "--sdf-corner",
            "max",
            "--top",
            "Top",
            "--define",
            "W=8",
            "--define",
            "FLAG",
            "--include",
            "headers",
            "--",
            "a.sv",
            "b.sv",
        ])
        .unwrap();
        assert_eq!(o.mode, Mode::Simulation);
        assert!(o.four_state);
        assert_eq!(o.sdf_corner, celox::SdfCorner::Maximum);
        assert_eq!(o.top.as_deref(), Some("Top"));
        assert_eq!(
            o.defines,
            [("W".into(), Some("8".into())), ("FLAG".into(), None)]
        );
        assert_eq!(o.includes, [PathBuf::from("headers")]);
        assert_eq!(o.files, [PathBuf::from("a.sv"), PathBuf::from("b.sv")]);
        for args in [
            vec!["--mode", "unknown", "--state-mode", "2state", "a.sv"],
            vec!["--mode", "elaboration", "--state-mode", "both", "a.sv"],
            vec![
                "--mode",
                "elaboration",
                "--state-mode",
                "2state",
                "--define",
                "2bad",
                "a.sv",
            ],
            vec!["--mode", "elaboration", "--state-mode", "2state"],
            vec!["a.sv"],
        ] {
            assert!(options(&args).is_err(), "{args:?}");
        }
    }

    #[test]
    fn detects_roots_from_syntax_instead_of_identifier_mentions() {
        let parse =
            |code| celox_sv_analyzer::ParsedSource::parse(code, Path::new("root.sv")).unwrap();
        let parsed = [parse(
            "module Leaf; endmodule module Parent; Leaf u(); string name = \"Parent\"; endmodule",
        )];
        assert_eq!(select_tops(&parsed, None).unwrap(), ["Parent"]);
        let parsed = [parse("module A; endmodule module top; endmodule")];
        assert_eq!(select_tops(&parsed, None).unwrap(), ["A", "top"]);
        assert_eq!(select_tops(&parsed, Some("A")).unwrap(), ["A"]);
        let parsed = [parse(
            "module Leaf; endmodule module Parent; if (0) begin Leaf u(); end endmodule",
        )];
        assert_eq!(select_tops(&parsed, None).unwrap(), ["Parent"]);
        let parsed = [parse("typedef logic T;")];
        assert!(
            select_tops(&parsed, None)
                .unwrap_err()
                .contains("none found")
        );
    }
    #[test]
    fn required_module_parameters_control_root_selection_and_instance_binding() {
        let dir = tempfile::tempdir().unwrap();
        let header = "module Child #(parameter type T, parameter int N); endmodule";
        let source = |body| {
            fixture(
                dir.path(),
                "design.sv",
                &format!("{header} module Top; {body} endmodule"),
            )
        };
        for (instance, missing) in [("Child c();", "T"), ("Child #(.T(bit)) c();", "N")] {
            let options = fixture_options(vec![source(instance)], Mode::Elaboration);
            let error = run(&options).unwrap_err();
            assert!(error.contains(&format!("parameter `{missing}`")), "{error}");
        }
        for body in ["", "Child #(bit, 3) c();", "if (0) begin Child c(); end"] {
            run(&fixture_options(vec![source(body)], Mode::Elaboration)).unwrap();
        }
        let mut options = fixture_options(vec![source("")], Mode::Elaboration);
        options.top = Some("Child".into());
        assert!(run(&options).unwrap_err().contains("parameter `T`"));
    }

    fn fixture(dir: &Path, name: &str, code: &str) -> PathBuf {
        let path = dir.join(name);
        std::fs::write(&path, code).unwrap();
        path
    }

    fn fixture_options(files: Vec<PathBuf>, mode: Mode) -> Options {
        Options {
            mode,
            four_state: false,
            single_unit: false,
            top: None,
            defines: Vec::new(),
            includes: Vec::new(),
            plusargs: Vec::new(),
            simvariants: Vec::new(),
            sdf_corner: celox::SdfCorner::default(),
            native: Vec::new(),
            files,
            source_encoding: Default::default(),
            max_time: None,
        }
    }

    #[test]
    fn repeated_unit_inputs_keep_the_first_path_and_check_distinct_declarations() {
        let dir = tempfile::tempdir().unwrap();
        let code = "`define VALUE 7\npackage P; localparam int N = `VALUE; endpackage";
        let package = fixture(dir.path(), "z.sv", code);
        let top = fixture(
            dir.path(),
            "a.sv",
            "module Top; initial if (P::N != `VALUE) $fatal; endmodule",
        );
        let mut options = fixture_options(vec![package.clone(), top, package], Mode::Elaboration);
        options.single_unit = true;
        run(&options).unwrap();

        options.files[2] = fixture(dir.path(), "other.sv", code);
        let error = run(&options).unwrap_err();
        assert!(
            error.contains("Duplicate package declaration: P"),
            "{error}"
        );
    }

    #[test]
    fn ordered_compilation_unit_carries_defines_and_unit_declarations() {
        let dir = tempfile::tempdir().unwrap();
        let header = fixture(
            dir.path(),
            "first.sv",
            "`define WIDTH 3\ntypedef logic [2:0] word_t;",
        );
        let design = fixture(
            dir.path(),
            "second.sv",
            "module Top; word_t data; initial if ($bits(data) != `WIDTH) $fatal; endmodule",
        );
        let mut options = fixture_options(vec![header, design], Mode::Simulation);
        assert!(run(&options).unwrap_err().contains("WIDTH"));
        options.single_unit = true;
        run(&options).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn timed_dpi_callbacks_keep_the_calling_scope_and_copy_outputs_on_return() {
        let dir = tempfile::tempdir().unwrap();
        let source = fixture(
            dir.path(),
            "top.sv",
            r#"timeunit 1ns / 1ps;
package other;
timeunit 1ns / 1ps;
task automatic run(input int v, extra, output int sum);
    #3; sum = v + extra;
endtask
export "DPI-C" delayed = task run;
endpackage
package entry;
task automatic run(input int v, extra, output int sum);
    #2; sum = v + extra;
endtask
export "DPI-C" delayed = task run;
import "DPI-C" context task exercise(input int handle, output int request);
endpackage
module top;
    int a,b;
    initial begin
        fork
            entry::exercise(7,a);
            entry::exercise(42,b);
        join
        if (a != 18 || b != 53 || $time != 5) $fatal(1,"got %d %d at %t",a,b,$time);
        $display("timed callbacks completed");
        $finish;
    end
endmodule"#,
        );
        let c_source = fixture(
            dir.path(),
            "stimulus.c",
            r#"#include "sv_dpi.h"
int exercise(int v, int *out) {
    if (delayed(v, 1, out)) return 1;
    if (!svSetScope(svGetScopeFromName("other"))) return 1;
    return delayed(*out, 10, out);
}"#,
        );
        let mut options = fixture_options(vec![source], Mode::Simulation);
        options.native.push(c_source);
        for four_state in [false, true] {
            options.four_state = four_state;
            run(&options).unwrap();
        }
    }

    #[cfg(unix)]
    fn run_dpi(sv: &str, c: &str, four_state: bool) -> Result<(), String> {
        let dir = tempfile::tempdir().unwrap();
        let mut options =
            fixture_options(vec![fixture(dir.path(), "top.sv", sv)], Mode::Simulation);
        options.native.push(fixture(dir.path(), "stimulus.c", c));
        options.four_state = four_state;
        run(&options)
    }

    #[cfg(unix)]
    #[test]
    fn dpi_explicit_top_ignores_unrelated_roots() {
        let dir = tempfile::tempdir().unwrap();
        let sv = r#"module selected;
    import "DPI-C" context function int value();
    initial if (value() != 42) $fatal(1, "wrong value");
endmodule
module unused;
    import "DPI-C" function int value();
endmodule"#;
        let mut options =
            fixture_options(vec![fixture(dir.path(), "top.sv", sv)], Mode::Simulation);
        options.native.push(fixture(
            dir.path(),
            "model.c",
            "int value(void) { return 42; }",
        ));
        options.top = Some("selected".into());
        run(&options).unwrap();
        options.top = None;
        let error = run(&options).unwrap_err();
        assert!(error.contains("incompatible DPI-C signatures"), "{error}");
    }

    #[cfg(unix)]
    #[test]
    fn dpi_generated_imports_are_visible_from_other_instances() {
        let sv = r#"module Device;
    for (genvar i = 0; i < 2; ++i) begin : rows
        import "DPI-C" increment = function int step(input int n = 40 + i);
        import "DPI-C" function int twice(input int n);
    end
    initial if (Device.rows[1].step() != 42) $fatal(1, "self");
endmodule
module top;
    Device a(), b();
    initial begin
        if (a.rows[0].step() != 41 || b.rows[1].step() != 42) $fatal(1, "defaults");
        if (b.rows[0].twice(.n(21)) != 42) $fatal(1, "named");
        $display("PASS");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
int increment(int n) { return n + 1; }
int twice(int n) { return n + n; }"#;
        run_dpi(sv, c, true).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn dpi_imports_keep_their_generate_scope() {
        let sv = r#"module top;
    for (genvar i = 0; i < 2; ++i) begin : rows
        localparam int base = 39 + i;
        import "DPI-C" pure bump = function int add(input int a = base + 1);
        initial if (add(8) != 9) $fatal(1, "local call");
    end
    if (1) begin : other
        import "DPI-C" plus_two = function int add(input int a);
    end
    initial begin
        if (rows[0].add() != 41 || rows[1].add() != 42) $fatal(1, "defaults");
        if (other.add(.a(40)) != 42) $fatal(1, "C name");
        $display("PASS");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
int bump(int a) { return a + 1; }
int plus_two(int a) { return a + 2; }"#;
        run_dpi(sv, c, true).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn dpi_imports_distinguish_an_escaped_index_from_a_generate_iteration() {
        let sv = r#"module top;
    for (genvar i = 0; i < 2; ++i) begin : \row.a
        import "DPI-C" plus = function int adjust(input int x);
    end
    if (1) begin : \row.a[1]
        import "DPI-C" minus = function int adjust(input int x);
    end
    initial begin
        if (\row.a [1].adjust(40) != 42) $fatal(1, "index");
        if (\row.a[1] .adjust(40) != 38) $fatal(1, "identifier");
        if ($root.top.\row.a [1].adjust(40) != 42) $fatal(1, "absolute");
        $display("PASS");
    end
    Reader reader();
endmodule
module Reader;
    initial begin
        if (top.\row.a [1].adjust(40) != 42) $fatal(1, "parent index");
        if (top.\row.a[1] .adjust(40) != 38) $fatal(1, "parent identifier");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
int plus(int x) { return x + 2; }
int minus(int x) { return x - 2; }"#;
        run_dpi(sv, c, true).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn dpi_virtual_members_keep_their_floating_point_precision() {
        let sv = r#"interface Target;
    real value;
    shortreal data[2];
endinterface
module top;
    Target a(), b();
    virtual Target via, other;
    int index;
    import "DPI-C" context task edit(inout real x, inout shortreal y, output shortreal z);
    export "DPI-C" task retarget;
    task automatic retarget();
        #1;
        via = other;
        index = 0;
    endtask
    initial begin
        via = a;
        other = b;
        index = 1;
        a.value = 1.0000000009313226;
        a.data = '{8.125, 1.5};
        b.value = 3.75;
        b.data = '{3.5, 7.25};
        edit(via.value, via.data[index], via.data[0]);
        if (a.value != -2.0000000009313226 || a.data[1] != -2.625 || a.data[0] != 4.75)
            $fatal(1, "copy out %f %f %f", a.value, a.data[1], a.data[0]);
        if (b.value != 3.75 || b.data[0] != 3.5 || b.data[1] != 7.25)
            $fatal(1, "other instance");
        $display("PASS");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
int edit(double *x, float *y, float *z) {
    if (retarget()) return 1;
    *x = -1.0 - *x;
    *y = -1.125f - *y;
    *z = 4.75f;
    return 0;
}"#;
        for four_state in [false, true] {
            run_dpi(sv, c, four_state).unwrap();
        }
    }

    #[cfg(unix)]
    #[test]
    fn dpi_virtual_output_preserves_two_state_fields() {
        let sv = r#"interface Target;
    struct packed { logic [7:0] keep; bit [7:0] flags; } item;
endinterface
module top;
    Target a(), b();
    virtual Target via;
    import "DPI-C" function void edit(output logic [7:0] x);
    initial begin
        via = b;
        a.item = 16'h1234;
        b.item = 16'hx5ff;
        edit(via.item.flags);
        if (b.item !== 16'hx5a0 || a.item !== 16'h1234) $fatal(1, "copy out %h", b.item);
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
void edit(svLogicVecVal *x) {
    x->aval = 0xac;
    x->bval = 0x0f;
}"#;
        run_dpi(sv, c, true).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn dpi_virtual_inout_rechecks_the_selected_tag() {
        let sv = r#"interface Target;
    typedef union tagged packed { void Empty; logic [7:0] Full; } variant_t;
    variant_t item[2];
endinterface
module top;
    Target a(), b();
    virtual Target via, other;
    int idx, calls;
    function automatic int choose();
        calls++;
        return idx;
    endfunction
    import "DPI-C" context task edit(inout logic [7:0] x);
    export "DPI-C" task retarget;
    task automatic retarget();
        #1;
        other.item[1] = tagged Empty;
        via = other;
        idx = 0;
    endtask
    initial begin
        via = a;
        other = b;
        idx = 1;
        a.item[0] = tagged Empty;
        a.item[1] = tagged Full 40;
        b.item[0] = tagged Empty;
        edit(via.item[choose()].Full);
        if (calls != 1) $fatal(1, "index evaluated %0d times", calls);
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
int edit(svLogicVecVal *x) {
    if (retarget()) return 1;
    x->aval += 2;
    x->bval = 0;
    return 0;
}"#;
        run_dpi(sv, c, true).unwrap();
        for invalid in [
            sv.replace("tagged Full 40", "tagged Empty"),
            sv.replace("other.item[1] = tagged Empty", "via.item[1] = tagged Empty"),
        ] {
            let error = run_dpi(&invalid, c, true).unwrap_err();
            assert!(error.contains("tagged union member"), "{error}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn dpi_copy_out_keeps_the_original_virtual_interface_and_index() {
        let sv = r#"interface Target;
    int row[1:0];
endinterface
module top;
    Target a(), b();
    virtual Target via, other;
    int index;
    import "DPI-C" context task edit(inout int x);
    export "DPI-C" task retarget;
    task automatic retarget();
        #1;
        via = other;
        index = 0;
    endtask
    initial begin
        via = a;
        other = b;
        a.row = '{40, 9};
        b.row = '{7, 3};
        index = 1;
        edit(via.row[index]);
        if (via != other || index != 0) $fatal(1, "callback");
        if (a.row[1] != 42 || a.row[0] != 9 || b.row[0] != 3 || b.row[1] != 7)
            $fatal(1, "copy out");
        $display("PASS");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
int edit(int *x) {
    if (retarget()) return 1;
    *x += 2;
    return 0;
}"#;
        run_dpi(sv, c, true).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn dpi_export_can_update_an_interface_instance() {
        let sv = r#"interface Bus;
    int data;
endinterface
module top;
    Bus bus();
    import "DPI-C" context function int advance();
    export "DPI-C" function update;
    function automatic int update(input int x);
        bus.data += x;
        return bus.data;
    endfunction
    initial begin
        bus.data = 40;
        if (advance() != 42 || bus.data != 42) $fatal(1, "callback");
        $display("PASS");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
int advance(void) { return update(2); }"#;
        run_dpi(sv, c, true).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn dpi_exported_task_drives_an_interface_port() {
        let sv = r#"interface Bus;
    int data;
endinterface
module Driver(Bus bus);
    if (1) begin : g
        int Driver;
    end
    class Outer;
        class driver; endclass
    endclass
    module Nested;
        Other driver();
    endmodule
    Nested nested();
    initial for (int i = 0; i < 1; i++) begin : top
        int local_value;
        local_value = i;
    end
    import "DPI-C" context task drive();
    task automatic write_data(input int driver);
        #1;
        bus.data = driver;
    endtask
    task automatic update(input int value);
        Driver.write_data(value);
    endtask
    export "DPI-C" set_value = task update;
    initial drive();
endmodule
module Other;
endmodule
module Neighbor;
    Other driver();
endmodule
module top;
    Bus bus();
    Neighbor neighbor();
    Driver driver(bus);
    initial begin
        #2;
        if (bus.data != 42) $fatal(1, "exported task did not drive bus");
        $display("PASS");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
int drive(void) { return set_value(42); }"#;
        for path in ["Driver", "driver", "top.driver", "$root.top.driver"] {
            let sv = sv.replace("Driver.write_data", &format!("{path}.write_data"));
            run_dpi(&sv, c, true).unwrap();
        }
    }

    #[cfg(unix)]
    #[test]
    fn dpi_virtual_interface_query_in_a_package_does_not_call_c() {
        let sv = r#"interface Bus #(parameter int N = 1);
    import "DPI-C" context function shortint sample(input int x = 7);
    function automatic logic [N+4:5] peek();
        return '0;
    endfunction
    modport reader(import sample, import peek);
endinterface
package pkg;
    class Probe;
        virtual Bus #(17).reader via[2];
        function int width();
            if ($size(via[1].peek()) != 17 || $left(via[1].peek()) != 21 ||
                $right(via[1].peek()) != 5) return 0;
            return $bits(via[1].sample()) + $bits(via[1].sample(.x(42)));
        endfunction
    endclass
endpackage
module top;
    Bus #(17) bus();
    pkg::Probe probe = new;
    initial begin
        if (probe.width() != 32) $fatal(1, "query on null handle");
        probe.via[1] = bus;
        if (probe.width() != 32) $fatal(1, "query on bound handle");
        if (bus.sample(42) != 1) $fatal(1, "unevaluated call");
        $display("PASS");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
static int calls;
short sample(int x) { return ++calls; }"#;
        run_dpi(sv, c, true).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn dpi_typename_keeps_the_declared_result_without_invoking_c() {
        let sv = r#"interface Adapter;
    import "DPI-C" context function shortint unsigned convert(input int arg);
endinterface
package pkg;
    virtual Adapter via;
    function automatic string name();
        return $typename(via.convert(41));
    endfunction
endpackage
module top;
    typedef enum int { Idle = 1, Done = 2 } result_t;
    import "DPI-C" function result_t status(input int arg);
    result_t value;
    Adapter device();
    initial begin
        if ($typename(status(0)) != $typename(value)) $fatal(1, "enum result");
        if (pkg::name() != "shortint unsigned") $fatal(1, "unsigned result");
        if (device.convert(40) != 42) $fatal(1, "unevaluated call");
        $display("PASS");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
static int calls;
int status(int arg) { ++calls; return 1; }
unsigned short convert(int arg) { return arg + 2 + calls++; }"#;
        run_dpi(sv, c, true).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn dpi_import_uses_enum_and_array_typedefs_of_its_interface() {
        let sv = r#"interface Pipe #(parameter int N = 2);
    typedef enum int { WAITING = 17, READY = 25 } state_t;
    typedef int row_t[N:1];
    import "DPI-C" function int advance(input state_t current, inout row_t row);
    function automatic int step();
        row_t data = '{17, 0};
        int old = advance(READY, data);
        return (old == WAITING && data[N] == 17) ? data[1] : 0;
    endfunction
endinterface
module top;
    Pipe p();
    initial begin
        if (p.step() != 42) $fatal(1, "per-instance typedefs");
        $display("PASS");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
int advance(int current, int *row) {
    row[0] = row[1] + current;
    return row[1];
}"#;
        run_dpi(sv, c, true).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn dpi_virtual_interface_follows_array_ports_in_declaration_order() {
        let sv = r#"interface Device;
    import "DPI-C" increment = function int step(input int arg);
endinterface
module Client(Device ports[6:7], Device first);
    virtual Device a, b, x;
    initial begin
        a = ports[6];
        b = ports[7];
        x = first;
        if (a != x || a == b) $fatal(1, "order");
        if (a.step(41) != 42 || b.step(40) != 41) $fatal(1, "call");
        $display("PASS");
    end
endmodule
module top;
    Device devices[3:2]();
    Client c(devices, devices[3]);
endmodule"#;
        let c = r#"#include "sv_dpi.h"
int increment(int arg) { return arg + 1; }"#;
        run_dpi(sv, c, true).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn dpi_virtual_interface_follows_a_port_without_data_members() {
        let sv = r#"interface Arithmetic;
    import "DPI-C" increment = function int step(input int arg);
    modport client(import step);
endinterface
module Child(Arithmetic bus);
    virtual Arithmetic.client handle;
    initial begin
        handle = bus;
        if (handle.step(41) != 42) $fatal(1, "call");
        $display("PASS");
    end
endmodule
module Relay(Arithmetic connected);
    Child inner(connected);
endmodule
module top;
    Arithmetic unit_();
    Relay mid(unit_);
endmodule"#;
        let c = r#"#include "sv_dpi.h"
int increment(int arg) { return arg + 1; }"#;
        run_dpi(sv, c, true).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn dpi_virtual_interface_calls_dispatch_on_the_handle() {
        let sv = r#"interface Registers;
    int base;
    import "DPI-C" plus_two = function int add(input int a = base);
    import "DPI-C" function void edit(inout int row[]);
    import "DPI-C" context function int at_line(input int x, input int expected);
    import "DPI-C" function int measure(input int x, output int result);
    function automatic int total(input int a);
        return add(a) + base;
    endfunction
    modport client(import add, edit, total, at_line, measure);
endinterface
module top;
    Registers a(), b();
    virtual Registers.client via;
    int data[5:4], result;
    bit [1:0] ok = 2'b10;
    initial begin
        a.base = 10;
        b.base = 40;
        via = a;
        if (via.add() != 12 || via.total(30) != 42) $fatal(1, "first");
        if ($bits(via.measure(7, result)) != 32 || result != 0) $fatal(1, "query");
        via = b;
        if (via.add() != 42 || via.add(.a(10)) != 12) $fatal(1, "second");
        `line 115 "site.sv" 0
        if (!via.at_line(.expected(115), .x(40))) $fatal(1, "caller");
        if (!ok[via.at_line(40, 116)]) $fatal(1, "index");
        data = '{17,25};
        via.edit(data);
        if (data[5] != 17 || data[4] != 42) $fatal(1, "copy back");
        $display("PASS");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
#include <string.h>
int plus_two(int a) { return a + 2; }
int measure(int x, int *out) { return *out = x; }
int at_line(int x, int expected) {
    const char *file;
    int line;
    return svGetCallerInfo(&file, &line) && x == 40 && line == expected
        && !strcmp(file, "site.sv");
}
void edit(const svOpenArrayHandle row) {
    int *p = svGetArrayPtr(row);
    if (p && svLeft(row, 1) == 5 && svRight(row, 1) == 4) p[0] += p[1];
}"#;
        run_dpi(sv, c, true).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn dpi_hierarchical_imports_keep_their_declared_prototypes() {
        let sv = r#"module Model #(parameter int W = 8);
    import "DPI-C" sum_rows = function int sum(inout int data[]);
    import "DPI-C" pure bump = function int next_value(input int v);
    import "DPI-C" function void change(inout bit [W-1:0] data);
    initial if (Model.next_value(1) != 2) $fatal(1, "own import");
endmodule
interface Bus;
    import "DPI-C" pure bump = function int next_value(input int v);
    modport reader(import next_value);
endinterface
module Client(Bus.reader bus);
    initial if (bus.next_value(2) != 3) $fatal(1, "interface port");
endmodule
module top;
    Bus bus();
    Client client(bus);
    Model #(.W(40)) u();
    int rows[6:5];
    bit [39:0] word;
    initial begin
        rows = '{17,25};
        word = 40'h123456789a;
        if (bus.next_value(u.next_value(u.sum(rows))) != 44) $fatal(1, "result");
        if (rows[5] != 42 || rows[6] != 17) $fatal(1, "copy-back");
        u.change(word);
        if (word != 40'h223456789a) $fatal(1, "width");
        $display("PASS");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
int sum_rows(const svOpenArrayHandle data) {
    if (svLeft(data, 1) != 6 || svRight(data, 1) != 5) return -1;
    int *low = (int *)svGetArrElemPtr1(data, 5);
    int *high = (int *)svGetArrElemPtr1(data, 6);
    if (!low || !high) return -1;
    *low += *high;
    return *low;
}
int bump(int v) { return v + 1; }
void change(svBitVecVal *data) {
    if (data[0] == 0x3456789a && (data[1] & 255) == 0x12) data[1] = 0x22;
}"#;
        run_dpi(sv, c, true).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn dpi_hierarchical_tasks_share_the_callback_dispatcher() {
        let sv = r#"module Parent;
    import "DPI-C" context task combine(input int x, output int y);
    export "DPI-C" task adjust;
    task automatic adjust(input int x, output int y);
        #1;
        y = x + 2;
    endtask
endmodule
module top;
    Parent a(), b();
    int first, second;
    initial begin
        a.combine(40, first);
        b.combine(20, second);
        if ($time != 2 || first != 42 || second != 22) $fatal(1, "dispatch");
        $display("PASS");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
int combine(int x, int *y) {
    svScope scope = svGetScopeFromName(x == 40 ? "top.a" : "top.b");
    if (!scope || scope != svGetScope()) {
        *y = -1;
        return 0;
    }
    return adjust(x, y);
}"#;
        run_dpi(sv, c, true).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn dpi_caller_info_tracks_each_invocation_across_a_timed_callback() {
        let sv = r#"module top;
    import "DPI-C" context function int site(input int expected = 11);
    import "DPI-C" context task drive();
    export "DPI-C" task pause_here;
    task automatic pause_here();
        #3;
        if (!site(.expected(7))) $fatal(1, "nested import");
    endtask
    initial begin
        drive;
        if (!site()) $fatal(1, "default");
        if ($time != 3) $fatal(1, "callback did not run");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
#include <string.h>
int site(int expected) {
    const char *file;
    int line;
    return svGetCallerInfo(&file, &line) && line == expected && strstr(file, "top.sv");
}
int drive(void) {
    if (!site(10) || pause_here()) return 1;
    return !site(10);
}"#;
        for four_state in [false, true] {
            run_dpi(sv, c, four_state).unwrap();
        }
    }

    #[cfg(unix)]
    #[test]
    fn dpi_hierarchical_context_calls_preserve_caller_and_open_array_bounds() {
        let sv = r#"module Server;
    import "DPI-C" context function int site(input int celox$line);
    import "DPI-C" context task update(inout int rows[], input int expected);
    function automatic int plain(input string celox$file, input int celox$line);
        return celox$line + 1;
    endfunction
endmodule
module top;
    Server dev[1:0]();
    class Packet;
        int words[6:5];
    endclass
    Packet packet;
    int data[6:5];
    initial begin
        data = '{17, 25};
`line 77 "mapped site.sv" 0
        if (!dev[0].site(77)) $fatal(1, "position");
`line 115 "mapped site.sv" 0
        if (!dev[1].site(.celox$line(115))) $fatal(1, "named");
        dev[1].update(.expected(116), .rows(data));
        if (data[5] != 42 || data[6] != 17) $fatal(1, "copy-back");
        packet = new();
        packet.words = '{10,32};
`line 191 "mapped site.sv" 0
        dev[0].update(packet.words, 191);
        if (packet.words[5] != 42 || packet.words[6] != 10) $fatal(1, "class property");
        if (dev[0].plain("arg", 41) != 42) $fatal(1, "ordinary");
        $display("PASS");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
#include <string.h>
int site(int n) {
    const char *file;
    int line;
    return svGetCallerInfo(&file, &line) && line == n && !strcmp(file, "mapped site.sv");
}
int update(svOpenArrayHandle rows, int n) {
    if (!site(n) || svLeft(rows, 1) != 6 || svRight(rows, 1) != 5) return 0;
    int *lo = svGetArrElemPtr1(rows, 5), *hi = svGetArrElemPtr1(rows, 6);
    if (lo && hi) *lo += *hi;
    return 0;
}"#;
        for four_state in [false, true] {
            run_dpi(sv, c, four_state).unwrap();
        }
    }

    #[cfg(unix)]
    #[test]
    fn dpi_unqualified_task_calls_back_in_the_enclosing_instance() {
        let sv = r#"module Consumer(output int result);
    initial request(.answer(result), .value(40));
endmodule
module Service;
    import "DPI-C" context task request(input int value, output int answer);
    export "DPI-C" task respond;
    task automatic respond(input int value, output int answer);
        #1;
        answer = value + 2;
    endtask
    int result;
    Consumer client(result);
endmodule
module top;
    Service service();
    initial begin
        #2;
        if (service.result != 42) $fatal(1, "wrong response");
        $display("PASS");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
#include <stdlib.h>
int request(int value, int *answer) {
    if (!svGetScope() || svGetScope() != svGetScopeFromName("top.service")) abort();
    return respond(value, answer);
}"#;
        run_dpi(sv, c, true).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn dpi_nested_import_drives_a_port_named_like_the_parent_signal() {
        let sv = r#"module top;
    module Child(output int result);
        import "DPI-C" context function int read_value();
        initial result = read_value();
    endmodule
    int result;
    Child child(result);
    initial begin
        #1;
        if (result != 42) $fatal;
        $display("PASS");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
int read_value(void) { return svGetScope() == svGetScopeFromName("top.child") ? 42 : 0; }"#;
        run_dpi(sv, c, true).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn dpi_upward_calls_use_each_enclosing_specialization() {
        let sv = r#"module Consumer(output int result);
    initial request(.answer(result), .value(Service.K));
endmodule
module Middle(output int value);
    Consumer c(value);
endmodule
module Service #(parameter int K = 2);
    import "DPI-C" context task request(input int value, output int answer);
    export "DPI-C" task respond;
    task automatic respond(input int value, output int answer);
        #1;
        answer = value + K;
    endtask
    int result;
    Middle client(result);
endmodule
module top;
    Service service();
    Service #(.K(3)) other();
    initial begin
        #2;
        if (service.result != 4 || other.result != 6) $fatal(1, "wrong response");
        $display("PASS");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
#include <stdlib.h>
int request(int value, int *answer) {
    svScope owner = svGetScopeFromName(value == 2 ? "top.service" : "top.other");
    if (!owner || owner != svGetScope()) abort();
    return respond(value, answer);
}"#;
        run_dpi(sv, c, true).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn dpi_calls_use_the_sibling_in_each_generate_iteration() {
        let sv = r#"module Source #(parameter int BIAS = 0);
    import "DPI-C" context function int request(input int value);
    export "DPI-C" function respond;
    function automatic int respond(input int value);
        return value + BIAS;
    endfunction
endmodule
module Client(output int value);
    initial value = src.request(40);
endmodule
module top;
    Source #(.BIAS(3)) src();
    int selected[2], outer;
    for (genvar i = 0; i < 2; i++) begin : row
        Source #(.BIAS(i + 1)) src();
        Client c(selected[i]);
    end
    Client c(outer);
    initial begin
        #1;
        if (selected[0] != 41 || selected[1] != 42 || outer != 43)
            $fatal(1, "wrong instance");
        $display("PASS");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
int request(int value) {
    int result = respond(value);
    const char *name = result == 41 ? "top.row[0].src" :
                       result == 42 ? "top.row[1].src" : "top.src";
    svScope target = svGetScopeFromName(name);
    return target && target == svGetScope() ? result : -1;
}"#;
        for four_state in [false, true] {
            run_dpi(sv, c, four_state).unwrap();
        }
    }

    #[cfg(unix)]
    #[test]
    fn dpi_generated_calls_keep_each_interface_registration() {
        let sv = r#"interface Leaf;
    initial if (g.f(.v(40)) != 42) $fatal(1, "generated call");
endinterface
interface Host;
    import "DPI-C" context function int outer(input int v);
    initial if (outer(1) != 11) $fatal(1, "interface call");
    if (1) begin : g
        import "DPI-C" context function int f(input int v);
        Leaf child();
    end
endinterface
module top;
    Host h();
    initial begin #1; $display("PASS"); end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
#include <string.h>
int f(int v) {
    const char *p = svGetNameFromScope(svGetScope());
    return p && !strcmp(p, "top.h.g") ? v + 2 : -1;
}
int outer(int v) {
    const char *p = svGetNameFromScope(svGetScope());
    return p && !strcmp(p, "top.h") ? v + 10 : -1;
}"#;
        for four_state in [false, true] {
            run_dpi(sv, c, four_state).unwrap();
        }
    }

    #[cfg(unix)]
    #[test]
    fn dpi_nested_generated_interfaces_reach_an_enclosing_module() {
        let sv = r#"interface Leaf;
    initial begin
        int value;
        d.read_value(value);
        if (top.request(.value(40)) != 42 || top.f() != 7 || g.f() != 21 ||
                d.f() != 23 || value != 25)
            $fatal(1, "enclosing call");
    end
endinterface
interface Host;
    if (1) begin : g
        function automatic int f();
            return 21;
        endfunction
        Leaf child();
    end
endinterface
module top;
    import "DPI-C" context function int request(input int value);
    function automatic int f();
        return 7;
    endfunction
    if (1) begin : d
        function automatic int f();
            return 23;
        endfunction
        task automatic read_value(output int value);
            value = 25;
        endtask
        Host same_block();
    end
    Host flat();
    if (1) begin : wrap
        Host h();
    end
    initial begin #1; $display("PASS"); end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
#include <string.h>
int request(int value) {
    const char *name = svGetNameFromScope(svGetScope());
    return name && !strcmp(name, "top") ? value + 2 : -1;
}"#;
        for four_state in [false, true] {
            run_dpi(sv, c, four_state).unwrap();
        }
    }

    #[cfg(unix)]
    #[test]
    fn dpi_interface_calls_use_the_sibling_of_each_instance() {
        let sv = r#"module Source #(parameter int BIAS = 0);
    import "DPI-C" context function int request(input int value);
    export "DPI-C" function respond;
    function automatic int respond(input int value);
        return value + BIAS;
    endfunction
endmodule
interface Client;
    function automatic int read_value();
        return src.request(40);
    endfunction
endinterface
module Empty;
endmodule
module top;
    if (1) begin : src
        import "DPI-C" context function int request(input int value);
        export "DPI-C" function respond;
        function automatic int respond(input int value);
            return value + 3;
        endfunction
    end
    int selected[2], nested[2], outer;
    for (genvar i = 0; i < 2; i++) begin : row
        Source #(.BIAS(i + 1)) src();
        Client c();
        initial selected[i] = c.read_value();
        if (1) begin : inner
            Empty src();
            Client c();
            initial nested[i] = c.read_value();
        end
    end
    Client c();
    initial outer = c.read_value();
    initial begin
        #1;
        if (selected[0] != 41 || selected[1] != 42 || outer != 43 ||
            nested[0] != 41 || nested[1] != 42)
            $fatal(1, "wrong instance");
        $display("PASS");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
int request(int value) {
    int result = respond(value);
    const char *name = result == 41 ? "top.row[0].src" :
                       result == 42 ? "top.row[1].src" : "top.src";
    svScope target = svGetScopeFromName(name);
    return target && target == svGetScope() ? result : -1;
}"#;
        for four_state in [false, true] {
            run_dpi(sv, c, four_state).unwrap();
        }
    }

    #[cfg(unix)]
    #[test]
    fn dpi_calls_start_in_the_enclosing_generate_block() {
        let sv = r#"module Client(output int result);
    initial result = request(40);
endmodule
module top;
    int values[2];
    for (genvar i = 0; i < 2; ++i) begin : row
        import "DPI-C" context function int request(input int value);
        export "DPI-C" function respond;
        function automatic int respond(input int value);
            return value + i + 1;
        endfunction
        Client c(values[i]);
    end
    initial begin
        #1;
        if (values[0] != 41 || values[1] != 42) $fatal(1, "wrong row");
        $display("PASS");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
#include <stdlib.h>
int request(int value) {
    int result = respond(value);
    svScope row = svGetScopeFromName(result == 41 ? "top.row[0]" : "top.row[1]");
    if (!row || row != svGetScope()) abort();
    return result;
}"#;
        run_dpi(sv, c, true).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn dpi_sibling_calls_the_interface_array_element_by_name() {
        let sv = r#"interface Bus;
    import "DPI-C" context task query(input int n, output int answer);
    export "DPI-C" function add;
    function automatic int add(input int n);
        return n+3;
    endfunction
endinterface
module Driver;
    initial begin
        int result;
        $root.top.channel[1].query(.n(17), .answer(result));
        if (result != 20) $fatal(1, "interface callback");
        $display("PASS");
    end
endmodule
module top;
    Bus channel[1:0]();
    Driver driver();
endmodule"#;
        let c = r#"#include "sv_dpi.h"
int query(int n, int *answer) {
    svScope s = svGetScope();
    if (!s || s != svGetScopeFromName("top.channel[1]")) {
        *answer = -1;
        return 0;
    }
    *answer = add(n);
    return 0;
}"#;
        run_dpi(sv, c, true).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn dpi_port_calls_follow_the_connection_of_each_caller() {
        let sv = r#"interface Data;
    import "DPI-C" context function int check_scope(input string path);
    int private_state;
    modport Access(import check_scope);
endinterface
module Sink(Data view);
endmodule
module Relay(Data.Access channel, input bit second);
    Sink link(channel);
    initial begin
        #1;
        if (!link.view.check_scope(second ? "top.b" : "top.a"))
            $fatal(1, "wrong relay target");
    end
endmodule
module top;
    Data a();
    Data b();
    Relay first(a, 1'b0);
    Relay second(b, 1'b1);
    initial begin
        #2;
        $display("PASS");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
int check_scope(const char *path) {
    svScope s = svGetScope();
    return s && s == svGetScopeFromName(path);
}"#;
        run_dpi(sv, c, true).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn dpi_port_calls_from_an_interface_process_use_the_connected_instance() {
        // Lowering still initializes an unread block local of the bound process.
        let sv = r#"interface Bus;
    import "DPI-C" context read_bus = task read(output int value);
    modport Reader(import read);
endinterface
interface Tap(Bus port);
    initial begin
        int value;
        int unused;
        port.read(value);
        if (value != 42) $fatal(1, "wrong caller");
        $display("PASS");
    end
endinterface
module Relay(Bus.Reader channel);
    Tap relay(channel);
endmodule
module top;
    Bus instance_bus();
    Relay link(instance_bus);
endmodule"#;
        let c = r#"#include "sv_dpi.h"
int read_bus(int *value) {
    svScope s = svGetScope();
    *value = s && s == svGetScopeFromName("top.instance_bus") ? 42 : 0;
    return 0;
}"#;
        run_dpi(sv, c, true).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn dpi_port_calls_through_nested_interfaces_reach_the_array_element() {
        let sv = r#"interface Bus;
    import "DPI-C" context task query(output int value);
    export "DPI-C" function advance;
    int count = 0;
    function automatic int advance();
        return ++count;
    endfunction
endinterface
interface Tap(Bus ports[1:2]);
endinterface
interface Relay(Bus channels[6:5]);
    Tap link(channels);
endinterface
module Reader;
    initial begin
        int result;
        $root.top.relay.link.ports[2].query(result);
        if (result != 1 || top.bank[3].advance() != 2 || top.bank[4].advance() != 1)
            $fatal(1, "wrong callback instance");
        $display("PASS");
    end
endmodule
module top;
    Bus bank[4:3]();
    Relay relay(bank);
    Reader r();
endmodule"#;
        let c = r#"#include "sv_dpi.h"
int query(int *value) {
    svScope s = svGetScope();
    *value = s && s == svGetScopeFromName("top.bank[3]") ? advance() : -1;
    return 0;
}"#;
        run_dpi(sv, c, true).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn dpi_interface_calls_use_enclosing_function_types() {
        let sv = r#"interface Reader;
    int n = 41;
    function automatic longint wrapper(const ref int v);
        return adjust(v);
    endfunction
    initial begin
        if ($bits(adjust(n)) != 64 || wrapper(n) != 42) $fatal(1, "prototype");
        $display("PASS");
    end
endinterface
module top;
    if (1) begin : row
        import "DPI-C" function longint adjust(input int n);
        Reader reader();
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
long long adjust(int n) { return n + 1; }"#;
        for four_state in [false, true] {
            run_dpi(sv, c, four_state).unwrap();
        }
    }

    #[cfg(unix)]
    #[test]
    fn dpi_interface_calls_use_their_enclosing_generate_block() {
        let sv = r#"interface Device(output int result);
    initial begin
        #1;
        result = adjust(.right(2), .left(38));
    end
endinterface
interface Reader(output int result);
    initial begin
        #1;
        result = top.row[1].adjust(.right(2), .left(top.row[0].twice(.n(19))));
    end
endinterface
module top;
    int values[2], sibling;
    Reader reader(sibling);
    for (genvar i = 0; i < 2; ++i) begin : row
        import "DPI-C" pure function int twice(input int n);
        import "DPI-C" context function int adjust(input int left, right);
        export "DPI-C" function finish_value;
        function automatic int finish_value(input int n); return n + i + 2; endfunction
        Device d(values[i]);
    end
    initial begin
        #2;
        if (values[0] != 42 || values[1] != 43 || sibling != 43) $fatal(1, "wrong target");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
#include <string.h>
int twice(int n) { return 2 * n; }
int adjust(int left, int right) {
    const char *file = 0;
    int line = 0;
    if (left != 38 || right != 2 || !svGetCallerInfo(&file, &line) ||
        (line != 4 && line != 10) || !file || !strstr(file, "top.sv")) return -1;
    return finish_value(left + right);
}"#;
        for four_state in [false, true] {
            run_dpi(sv, c, four_state).unwrap();
        }
    }

    #[cfg(unix)]
    #[test]
    fn dpi_interface_calls_reach_each_enclosing_module_specialization() {
        let sv = r#"interface Device(output int result);
    initial begin
        int data[6:5];
        data[6] = 40;
        data[5] = 2;
        result = total(data);
    end
endinterface
module Link(output int result);
    Device d(result);
endmodule
module Host #(parameter int BASE = 0) (output int result);
    import "DPI-C" context function int total(input int data[]);
    export "DPI-C" function add_base;
    function automatic int add_base(input int n); return BASE + n; endfunction
    Link link(result);
endmodule
module top;
    int left, right;
    Host #(1) a(left);
    Host #(7) b(right);
    initial begin
        #1;
        if (left != 43 || right != 49) $fatal(1, "wrong host");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
int total(const svOpenArrayHandle data) {
    const char *file = 0;
    int line = 0;
    if (!svGetCallerInfo(&file, &line) || line != 6 ||
        svLeft(data, 1) != 6 || svRight(data, 1) != 5) return -1;
    return add_base(*(int *)svGetArrElemPtr1(data, 6) + *(int *)svGetArrElemPtr1(data, 5));
}"#;
        for four_state in [false, true] {
            run_dpi(sv, c, four_state).unwrap();
        }
    }

    #[cfg(unix)]
    #[test]
    fn dpi_callback_uses_generate_local_enum_members() {
        let sv = r#"module top;
    if (1) begin : g
        typedef enum int { IDLE = 17, READY = 42 } code_t;
        import "DPI-C" context function code_t step(input code_t c);
        export "DPI-C" function change;
        function automatic code_t change(input code_t c);
            return c == IDLE ? READY : IDLE;
        endfunction
        code_t current;
        initial begin
            current = step(IDLE);
            if (current != READY) $fatal(1, "unexpected callback result");
        end
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
int step(int c) { return change(c); }"#;
        for four_state in [false, true] {
            run_dpi(sv, c, four_state).unwrap();
        }
    }

    #[cfg(unix)]
    #[test]
    fn dpi_binds_type_references_in_callback_signatures() {
        let sv = r#"module top;
    if (1) begin : g
        typedef enum int { IDLE = 17, READY = 42 } state_t;
        state_t current;
        import "DPI-C" context function type(READY) step(input type(current) state);
        export "DPI-C" function update;
        function automatic type(IDLE) update(input type(READY) state);
            return state == IDLE ? READY : IDLE;
        endfunction
        initial begin
            current = step(type(current)'(17));
            if (current != READY) $fatal(1, "enum type reference");
        end
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
int step(int state) { return update(state); }"#;
        for four_state in [false, true] {
            run_dpi(sv, c, four_state).unwrap();
        }
    }

    #[cfg(unix)]
    #[test]
    fn dpi_reads_the_enum_member_of_a_virtual_interface() {
        let sv = r#"interface Bus #(parameter int N = 1);
    typedef enum int { IDLE, READY = N } code_t;
    typedef enum logic [159:0] { START = 0, DONE = 160'h1_00000000_00000000_00000000_00000000 } wide_t;
endinterface
module top;
    import "DPI-C" context function int step(input int value, input string state);
    Bus #(42) bus();
    virtual Bus #(42) view;
    initial begin
        view = bus;
        if (step(view.READY, view.DONE.name()) != 43) $fatal(1, "expected the specialized value");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
#include <string.h>
int step(int value, const char *state) { return strcmp(state, "DONE") ? 0 : value + 1; }"#;
        for four_state in [false, true] {
            run_dpi(sv, c, four_state).unwrap();
        }
    }

    #[cfg(unix)]
    #[test]
    fn dpi_result_enum_members_are_package_items() {
        let sv = r#"package states;
    import "DPI-C" function enum int { Idle = 17, Ready = 42 } current();
endpackage
module top;
    import states::Idle;
    initial begin
        if (states::current() != states::Ready || Idle != 17) $fatal(1, "package enum");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
int current(void) { return 42; }"#;
        run_dpi(sv, c, true).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn dpi_generate_import_publishes_inline_result_members() {
        let sv = r#"module top;
    localparam int Ready = 3;
    if (1) begin : g
        import "DPI-C" function enum int {Idle = 17, Ready = 42} step(input int value);
        initial begin
            if (step(Idle) != Ready || Ready.name() != "Ready") $fatal(1, "result enum");
        end
    end
    initial if (Ready != 3) $fatal(1, "scope");
endmodule"#;
        let c = r#"#include "sv_dpi.h"
int step(int value) { return value + 25; }"#;
        for four_state in [false, true] {
            run_dpi(sv, c, four_state).unwrap();
        }
    }

    #[cfg(unix)]
    #[test]
    fn dpi_calls_select_one_element_of_a_shared_instance_array() {
        let sv = r#"module Counter;
    import "DPI-C" context task advance(input int delta, output int result);
    export "DPI-C" task update;
    int count;
    task automatic update(input int x, output int y);
        #1;
        count += x;
        y = x + 1;
    endtask
    initial begin
        int result;
        top.c[4].advance(41, result);
        if (result != 42 || $time != 1) $fatal(1, "call");
    end
endmodule
module top;
    Counter c[5:3]();
    initial begin
        #2;
        if (c[3].count != 0 || c[4].count != 123 || c[5].count != 0) $fatal(1, "scope");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
int advance(int delta, int *result) {
    if (svGetScope() != svGetScopeFromName("top.c[4]")) {
        *result = -1;
        return 0;
    }
    return update(delta, result);
}"#;
        for four_state in [false, true] {
            run_dpi(sv, c, four_state).unwrap();
        }
    }

    #[cfg(unix)]
    #[test]
    fn dpi_self_calls_keep_the_original_defaults_and_scope() {
        let sv = r#"module Counter;
    import "DPI-C" context task advance(input int delta = 2, output int result);
    export "DPI-C" task update;
    int count;
    task automatic add(input int x, output int y);
        #1;
        count += x;
        y = count;
    endtask
    task automatic update(input int x, output int y);
        top.c.add(x, y);
    endtask
    initial begin
        int result;
        count = 40;
        $root.top.c.advance(, result);
        if (result != 42 || count != 42 || $time != 1) $fatal(1, "self call");
    end
endmodule
module top;
    Counter c();
endmodule"#;
        let c = r#"#include "sv_dpi.h"
int advance(int delta, int *result) {
    if (svGetScope() != svGetScopeFromName("top.c")) {
        *result = -1;
        return 0;
    }
    return update(delta, result);
}"#;
        for four_state in [false, true] {
            run_dpi(sv, c, four_state).unwrap();
        }
    }

    #[cfg(unix)]
    #[test]
    fn dpi_hierarchical_context_call_copies_a_sized_formal_back_to_a_queue() {
        let sv = r#"module Model;
    import "DPI-C" context function void combine(inout int pair[2]);
endmodule
module top;
    Model dev();
    int values[$];
    initial begin
        values = '{17, 25};
        dev.combine(values);
        if (values.size() != 2 || values[0] != 42 || values[1] != 25) $fatal;
        $display("PASS");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
void combine(int *p) { p[0] += p[1]; }"#;
        run_dpi(sv, c, true).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn dpi_hierarchical_context_calls_check_the_declared_prototype() {
        let c = r#"#include "sv_dpi.h"
void inspect(svOpenArrayHandle data) { (void)data; }"#;
        for (call, reason) in [
            ("d.inspect(matrix)", "open array shape mismatch"),
            (r#"d.inspect(row, "forged.sv", 7)"#, "expected at most 1"),
        ] {
            let sv = format!(
                r#"module Model;
    import "DPI-C" context function void inspect(input int data[]);
endmodule
module top;
    Model d();
    int row[2], matrix[2][2];
    initial {call};
endmodule"#
            );
            let error = run_dpi(&sv, c, true).unwrap_err();
            assert!(error.contains(reason), "{call}: {error}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn dpi_caller_info_uses_logical_locations_at_package_call_sites() {
        let sv = r#"package P;
    import "DPI-C" context function int site(input string name, input int n);
endpackage
`line 93 "caller.sv" 0
module top;
    initial begin
        if (!P::site("caller.sv", 95)) $fatal(1, "package");
`line 17 "a second file.svh" 0
        if (!P::site(.n(17), .name("a second file.svh"))) $fatal(1, "remapped");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
#include <string.h>
int site(const char *name, int n) {
    const char *file;
    int line;
    return svGetCallerInfo(&file, &line) && line == n && !strcmp(file, name);
}"#;
        run_dpi(sv, c, false).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn dpi_callback_record_strings_survive_other_helpers() {
        let sv = r#"module top;
    typedef struct {string label; int n;} msg_t;
    import "DPI-C" context function void edit(inout msg_t msg, input string suffix);
    msg_t m;
    initial begin
        m.label = "hello";
        m.n = 3;
        edit(m, "world");
        if (m.label != "world" || m.n != 4) $fatal(1, "record string");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
#include <string.h>
void edit(msg_t *m, const char *s) {
    if (strcmp(m->label, "hello") == 0) ++m->n;
    m->label = s;
}"#;
        run_dpi(sv, c, false).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn dpi_nested_module_owns_the_timed_callback() {
        let sv = r#"module top;
    timeunit 1ns;
    timeprecision 1ps;
    module middle;
        module leaf;
            typedef bit [39:0] word_t;
            import "DPI-C" context task relay(input word_t data, output int seen);
            export "DPI-C" task advance;
            task automatic advance(input word_t data, output int seen);
                #2;
                seen = data == 40'h123456789a;
            endtask
            initial begin
                int got;
                relay(40'h123456789a, got);
                if (got != 1 || $time != 2) $fatal(1, "callback");
                $display("PASS");
            end
        endmodule
        leaf u();
    endmodule
    middle m();
endmodule"#;
        let c = r#"#include "sv_dpi.h"
int relay(const svBitVecVal *data, int *seen) {
    svScope s = svGetScope();
    if (!s || s != svGetScopeFromName("top.m.u")) {
        *seen = -1;
        return 0;
    }
    return advance(data, seen);
}"#;
        run_dpi(sv, c, true).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn dpi_nested_program_owns_the_callback() {
        let sv = r#"module top;
    program automatic agent;
        import "DPI-C" context function int query(input int n);
        export "DPI-C" function inc;
        function automatic int inc(input int n);
            return n+1;
        endfunction
        initial begin
            if (query(41) != 42) $fatal(1, "program");
            $display("PASS");
        end
    endprogram
endmodule"#;
        let c = r#"#include "sv_dpi.h"
int query(int n) {
    svScope s = svGetScope();
    if (!s || s != svGetScopeFromName("top.agent")) return 0;
    return inc(n);
}"#;
        run_dpi(sv, c, true).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn dpi_ported_nested_program_uses_the_connected_instance() {
        let sv = r#"module top;
    wire done;
    program automatic agent(input wire [7:0] value, output bit complete);
        import "DPI-C" context task inspect(input int n, output int result);
        export "DPI-C" function add;
        function automatic int add(input int n);
            return n + value;
        endfunction
        initial begin
            int result;
            inspect(value, result);
            if (result != 42) $fatal(1, "program port");
            complete = 1;
            #1 $display("PASS");
        end
    endprogram
    agent chosen(.value(8'd21), .complete(done));
    final if (done !== 1) $fatal(1, "program did not finish");
endmodule"#;
        let c = r#"#include "sv_dpi.h"
int inspect(int n, int *result) {
    svScope s = svGetScope();
    if (!s || s != svGetScopeFromName("top.chosen") || svGetScopeFromName("top.agent")) {
        *result = -1;
        return 0;
    }
    *result = add(n);
    return 0;
}"#;
        run_dpi(sv, c, true).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn dpi_program_passes_parameters_of_each_nested_interface() {
        let sv = r#"interface Inner #(parameter int N=99);
    localparam int NEXT = N + 1;
endinterface
interface Outer #(parameter int N=3);
    Inner #(.N(N)) inner();
    import "DPI-C" context function int inspect(input int n, input int successor, input int first);
    program automatic worker;
        initial begin
            if (!inspect(inner.N, inner.NEXT, top.left.inner.N))
                $fatal(1, "wrong interface parameter");
            $display("PASS");
        end
    endprogram
endinterface
module top;
    Inner inner();
    Outer #(.N(11)) left();
    Outer #(.N(21)) right();
endmodule"#;
        let c = r#"#include "sv_dpi.h"
int inspect(int n, int successor, int first) {
    svScope owner = svGetScope();
    return owner && first == 11 && successor == n + 1 &&
        ((n == 11 && owner == svGetScopeFromName("top.left")) ||
         (n == 21 && owner == svGetScopeFromName("top.right")));
}"#;
        for four_state in [false, true] {
            run_dpi(sv, c, four_state).unwrap();
        }
    }

    #[cfg(unix)]
    #[test]
    fn dpi_program_qualified_members_follow_the_enclosing_interface() {
        let sv = r#"interface Inner(input wire [7:0] seed);
    wire [7:0] value = seed;
    function automatic int read_value();
        return value;
    endfunction
endinterface
interface Outer(input wire [7:0] seed);
    Inner inner(seed);
    import "DPI-C" context function int verify(input int lhs, input int rhs);
    program automatic worker;
        initial begin
            #1;
            if (!verify(inner.value, inner.read_value())) $fatal(1, "wrong member");
            $display("PASS");
        end
    endprogram
endinterface
module top;
    Inner inner(8'd99);
    Outer left(8'd11);
    Outer right(8'd21);
endmodule"#;
        let c = r#"#include "sv_dpi.h"
int verify(int lhs, int rhs) {
    svScope caller = svGetScope();
    return caller && lhs == rhs &&
        ((lhs == 11 && caller == svGetScopeFromName("top.left")) ||
         (lhs == 21 && caller == svGetScopeFromName("top.right")));
}"#;
        for four_state in [false, true] {
            run_dpi(sv, c, four_state).unwrap();
        }
    }

    #[cfg(unix)]
    #[test]
    fn dpi_program_interface_ports_keep_local_and_forwarded_scopes() {
        let sv = r#"interface Data;
    import "DPI-C" context function int verify(input string expected);
    function automatic string home();
        return $sformatf("%m");
    endfunction
endinterface
program automatic Sample(Data port, Data ports[2:3]);
    initial begin
        if (!port.verify("top.outer.inner")) $fatal(1, "scalar");
        if (!ports[2].verify("top.outer.arr[5]")) $fatal(1, "first");
        if (!ports[3].verify("top.outer.arr[4]")) $fatal(1, "last");
        if (port.home() != "top.outer.inner.home" ||
            ports[2].home() != "top.outer.arr[5].home" ||
            ports[3].home() != "top.outer.arr[4].home") $fatal(1, "wrong port scope");
        $display("PASS");
    end
endprogram
interface Relay(Data passed, Data forwarded[7:8]);
    Sample through(passed, forwarded);
endinterface
interface Outer;
    Data inner();
    Data arr[5:4]();
    Sample direct(inner, arr);
    Relay relay(inner, arr);
endinterface
module top;
    Outer outer();
endmodule"#;
        let c = r#"#include "sv_dpi.h"
int verify(const char *expected) {
    svScope caller = svGetScope();
    return caller && caller == svGetScopeFromName(expected);
}"#;
        for four_state in [false, true] {
            run_dpi(sv, c, four_state).unwrap();
        }
    }

    #[cfg(unix)]
    #[test]
    fn dpi_program_uses_the_members_of_each_enclosing_interface() {
        let sv = r#"interface Bus(input wire [7:0] seed);
    import "DPI-C" context function int query(input int n);
    int result;
    program automatic worker;
        export "DPI-C" function add;
        function automatic int add(input int n);
            return n + seed;
        endfunction
        initial begin
            result = query(seed);
            #1 $display("PASS");
        end
    endprogram
endinterface
module top;
    Bus first(8'd11);
    Bus second(8'd21);
    final if (first.result != 22 || second.result != 42) $fatal(1, "program callback");
endmodule"#;
        let c = r#"#include "sv_dpi.h"
int query(int n) {
    svScope caller = svGetScope();
    if (!caller || caller != svGetScopeFromName(n == 11 ? "top.first" : "top.second"))
        return -1;
    svScope worker = svGetScopeFromName(n == 11 ? "top.first.worker" : "top.second.worker");
    if (!worker || svSetScope(worker) != caller) return -2;
    int value = add(n);
    if (svSetScope(caller) != worker) return -3;
    return value;
}"#;
        run_dpi(sv, c, true).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn dpi_program_uses_the_width_of_the_interface_import() {
        let sv = r#"interface Bus #(parameter int W=5);
    import "DPI-C" context function int inspect(input bit [W-1:0] word);
    program automatic Check;
        initial begin
            bit [W-1:0] data;
            data = '0;
            data[W-1] = 1;
            data[7:0] = 8'h5a;
            if (inspect(data) != 1) $fatal(1, "program argument width");
            $display("PASS");
        end
    endprogram
endinterface
module top;
    Bus #(.W(41)) bus();
endmodule"#;
        let c = r#"#include "sv_dpi.h"
int inspect(const svBitVecVal *word) {
    svScope caller = svGetScope();
    return caller && caller == svGetScopeFromName("top.bus")
        && word[0] == 0x5a && (word[1] & 0x1ff) == 0x100;
}"#;
        run_dpi(sv, c, true).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn dpi_explicit_nested_program_has_no_implicit_sibling() {
        let sv = r#"module top;
    program service;
        function automatic int read(); return 7; endfunction
    endprogram
    service chosen();
    import "DPI-C" context function int check();
    initial begin
        if (!check()) $fatal(1, "program scope");
        $display("PASS");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
int check(void) {
    return svGetScopeFromName("top.chosen") && !svGetScopeFromName("top.service");
}"#;
        run_dpi(sv, c, true).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn dpi_scope_for_a_nested_module_with_only_time_declarations() {
        let sv = r#"module top;
    timeunit 1ns / 1ps;
    module child; timeunit 10ns / 1ns; endmodule
    module empty; endmodule
    import "DPI-C" context function int check();
    initial begin
        if (!check()) $fatal(1, "implicit scope");
        $display("PASS");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
#include <string.h>
int check(void) {
    svScope child = svGetScopeFromName("top.child");
    svScope empty = svGetScopeFromName("top.empty");
    return child && empty && child != empty && !strcmp(svGetNameFromScope(child), "top.child");
}"#;
        run_dpi(sv, c, true).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn dpi_explicit_nested_instances_agree_with_sv_time_queries() {
        let sv = r#"timeunit 1ns / 1ps;
module East;
    module Child;
        timeunit 1us / 1ns;
    endmodule
    Child u();
endmodule
module West;
    module Child;
        timeunit 10ns / 10ps;
    endmodule
    Child u();
endmodule
module top;
    East e();
    West w();
    import "DPI-C" context function int check();
    initial begin
        int ok;
        ok = check();
        if ($timeunit(e.u) != -6 || $timeprecision(e.u) != -9 ||
            $timeunit(w.u) != -8 || $timeprecision(w.u) != -11)
            $fatal(1, "nested time scales");
        if (!ok) $fatal(1, "DPI time scales");
        $display("PASS");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
static int matches(const char *path, int unit, int precision) {
    svScope s = svGetScopeFromName(path);
    int32_t u, p;
    return s && !svGetTimeUnit(s, &u) && !svGetTimePrecision(s, &p)
        && u == unit && p == precision;
}
int check(void) {
    return matches("top.e.u", -6, -9) && matches("top.w.u", -8, -11);
}"#;
        run_dpi(sv, c, true).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn dpi_registration_preserves_nested_time_scopes() {
        let sv = r#"timeunit 1ns / 1ps;
module A;
    module timer;
        timeunit 1us / 1ns;
    endmodule
endmodule
module B;
    module timer;
        timeunit 10ns / 1ns;
    endmodule
endmodule
module top;
    A a();
    B b();
    import "DPI-C" context function int present();
    initial begin
        if (!present() || $timeunit(a.timer) != -6 || $timeunit(b.timer) != -8)
            $fatal(1, "nested time scopes");
        $display("PASS");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
int present(void) { return svGetScope() != 0; }"#;
        run_dpi(sv, c, true).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn dpi_scope_for_implicit_nested_module() {
        let sv = r#"module top;
    module worker;
        import "DPI-C" context function int visit(input int value);
        export "DPI-C" function bump;
        function automatic int bump(input int value);
            return value + 1;
        endfunction
        int count;
        initial count = visit(41);
    endmodule
    initial begin
        #1;
        if (worker.count != 42) $fatal(1, "implicit instance");
        $display("PASS");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
int visit(int value) {
    svScope s = svGetScope();
    if (!s || s != svGetScopeFromName("top.worker")) return 0;
    return bump(value);
}"#;
        run_dpi(sv, c, true).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn dpi_nested_import_uses_the_enclosing_specialization() {
        let sv = r#"module Owner #(parameter int W = 8);
    typedef bit [W-1:0] word_t;
    module Leaf;
        import "DPI-C" function int check_word(input word_t value);
        word_t data;
        initial begin
            if ($bits(data) != 40) $fatal(1, "typedef");
            if (!check_word(40'h123456789a)) $fatal(1, "width");
            $display("PASS");
        end
    endmodule
    Leaf l();
endmodule
module top;
    Owner #(.W(40)) u();
endmodule"#;
        let c = r#"#include "sv_dpi.h"
int check_word(const svBitVecVal *value) {
    return value[0] == 0x3456789a && (value[1] & 255) == 0x12;
}"#;
        run_dpi(sv, c, true).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn dpi_nested_enumerators_keep_their_declared_type() {
        let sv = r#"module top;
    typedef enum bit [39:0] { ONE = 40'h123456789a, TWO = 40'h223456789a } word_t;
    module worker;
        import "DPI-C" function void update(inout word_t data);
        word_t v;
        initial begin
            v = ONE;
            update(v);
            if (v != TWO) $fatal(1, "enum");
            $display("PASS");
        end
    endmodule
endmodule"#;
        let c = r#"#include "sv_dpi.h"
void update(svBitVecVal *v) {
    if (v[0] == 0x3456789a && (v[1] & 255) == 0x12) v[1] = 0x22;
}"#;
        run_dpi(sv, c, true).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn dpi_nested_callback_uses_the_enclosing_specialization() {
        let sv = r#"module Owner #(parameter int W = 8);
    typedef bit [W-1:0] word_t;
    module worker;
        localparam int W = 3;
        import "DPI-C" context task relay(input word_t data, output int seen);
        export "DPI-C" task advance;
        task automatic advance(input word_t data, output int seen);
            #2;
            seen = $bits(data) == 40 && W == 3 && data == 40'h123456789a;
        endtask
        initial begin
            int got;
            relay(40'h123456789a, got);
            if (got != 1 || $time != 2) $fatal(1, "callback");
            $display("PASS");
        end
    endmodule
endmodule
module top;
    Owner #(.W(40)) u();
endmodule"#;
        let c = r#"#include "sv_dpi.h"
int relay(const svBitVecVal *data, int *seen) {
    svScope s = svGetScope();
    if (!s || s != svGetScopeFromName("top.u.worker")) {
        *seen = -1;
        return 0;
    }
    return advance(data, seen);
}"#;
        run_dpi(sv, c, true).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn dpi_nested_modules_bind_their_own_interface_ports() {
        let sv = r#"interface Left; int x; endinterface
interface Right; int y; endinterface
module East;
    module Child(Left bus);
        import "DPI-C" context function int read_value();
        initial bus.x = read_value();
    endmodule
    Left link();
    Child u(link);
    initial #1 if (link.x != 11) $fatal(1, "east");
endmodule
module West;
    module Child(Right bus);
        import "DPI-C" context function int read_value();
        initial bus.y = read_value();
    endmodule
    Right link();
    Child u(link);
    initial #1 if (link.y != 22) $fatal(1, "west");
endmodule
module top;
    East e();
    West w();
    initial #2 $display("PASS");
endmodule"#;
        let c = r#"#include "sv_dpi.h"
int read_value(void) {
    svScope s = svGetScope();
    if (s && s == svGetScopeFromName("top.e.u")) return 11;
    if (s && s == svGetScopeFromName("top.w.u")) return 22;
    return 0;
}"#;
        run_dpi(sv, c, true).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn dpi_nested_program_and_module_share_a_declaration_name() {
        let sv = r#"module West;
    module Worker;
        int value;
    endmodule
    Worker v();
endmodule
module East;
    program Worker;
        import "DPI-C" context function int check();
        initial begin
            if (!check()) $fatal(1, "wrong program instance");
            $display("PASS");
        end
    endprogram
    Worker u();
endmodule
module top;
    East e();
    West w();
endmodule"#;
        let c = r#"#include "sv_dpi.h"
int check(void) {
    svScope east = svGetScopeFromName("top.e.u");
    svScope west = svGetScopeFromName("top.w.v");
    return east && west && east != west && east == svGetScope();
}"#;
        run_dpi(sv, c, true).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn dpi_callbacks_distinguish_same_named_nested_modules() {
        let sv = r#"module East;
    localparam int VALUE = 11;
    module worker;
        import "DPI-C" context function int visit();
        export "DPI-C" function first;
        function automatic int first();
            return VALUE;
        endfunction
        int value;
        initial value = visit();
    endmodule
    worker u();
endmodule
module West;
    localparam int VALUE = 23;
    module worker;
        import "DPI-C" context function int visit();
        export "DPI-C" function second;
        function automatic int second();
            return VALUE;
        endfunction
        int value;
        initial value = visit();
    endmodule
endmodule
module top;
    East e();
    West w();
    initial begin
        #1;
        if (e.u.value != 11 || w.worker.value != 23) $fatal(1, "worker");
        $display("PASS");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
int visit(void) {
    svScope s = svGetScope();
    if (s && s == svGetScopeFromName("top.e.u")) return first();
    if (s && s == svGetScopeFromName("top.w.worker")) return second();
    return 0;
}"#;
        run_dpi(sv, c, true).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn dpi_tagged_union_array_field_keeps_the_selected_tag() {
        let sv = r#"module top;
    typedef union tagged packed { void Empty; logic [38:0] Data; } item_t;
    typedef struct { item_t slots[3:2]; int stamp; } frame_t;
    import "DPI-C" context function int update(inout frame_t packet);
    frame_t frame;
    int i;
    initial begin
        i = 2;
        frame.stamp = 17;
        frame.slots[3] = tagged Data 39'h0102030405;
        frame.slots[i] = tagged Data 39'h123456789a;
        if (!update(frame)) $fatal(1, "layout");
        if (frame.slots[i].Data !== 39'h123456781b) $fatal(1, "copy-back");
        if (frame.slots[3].Data !== 39'h0102030405 || frame.stamp != 17)
            $fatal(1, "neighbor");
        $display("PASS");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
int update(frame_t *p) {
    svLogicVecVal *word = p->slots[0];
    if (p->stamp != 17 || word[0].aval != 0x3456789aU || word[0].bval ||
        (word[1].aval & 255) != 0x92 || (word[1].bval & 255)) return 0;
    word[0].aval = 0x3456781bU;
    return 1;
}"#;
        run_dpi(sv, c, true).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn dpi_context_interface_scope() {
        check_dpi_scope("interface");
    }

    #[cfg(unix)]
    #[test]
    fn dpi_preserves_literal_brackets_in_escaped_actuals() {
        let sv = r#"module Row;
    int value;
    function automatic int get();
        return value;
    endfunction
endmodule
module top;
    if (1) begin : g
        Row \row.id [1:0]();
        Row \row.id[1] ();
    end
    import "DPI-C" context task update(inout int element, inout int literal);
    export "DPI-C" task tick;
    task automatic tick();
        #1;
    endtask
    initial begin
        g.\row.id [1].value = 7;
        g.\row.id[1] .value = 42;
        update(g.\row.id [1].value, g.\row.id[1] .value);
        if ($time != 1 || g.\row.id [1].get() != 8 ||
            g.\row.id[1] .get() != 44 || g.\row.id [0].get() != 0)
            $fatal(1, "escaped actuals");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
int update(int *element, int *literal) {
    if (tick()) return 1;
    *element += 1;
    *literal += 2;
    return 0;
}"#;
        for four_state in [false, true] {
            run_dpi(sv, c, four_state).unwrap();
        }
    }

    #[cfg(unix)]
    #[test]
    fn dpi_selects_negative_instance_indices_by_name() {
        let sv = r#"module Counter;
    int count;
    export "DPI-C" task update;
    task automatic update(input int delta);
        #1;
        count += delta;
    endtask
endmodule
module top;
    Counter c[1:-1]();
    import "DPI-C" context task step();
    initial begin
        step();
        if ($time != 1 || c[-1].count != 42 || c[0].count != 0 || c[1].count != 0)
            $fatal(1, "instance index");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
#include <string.h>
int step(void) {
    svScope target = svGetScopeFromName("top.c[-1]");
    if (!target || strcmp(svGetNameFromScope(target), "top.c[-1]") ||
        target == svGetScopeFromName("top.c[0]")) return 0;
    svScope caller = svSetScope(target);
    int status = update(42);
    svSetScope(caller);
    return status;
}"#;
        for four_state in [false, true] {
            run_dpi(sv, c, four_state).unwrap();
        }
    }

    #[cfg(unix)]
    #[test]
    fn dpi_generated_scope_names_accept_escaped_identifier_terminators() {
        let sv = r#"module Leaf;
    import "DPI-C" context function int check_scope();
    initial if (!check_scope()) $fatal(1, "scope %m");
endmodule
module top;
    if (1) begin : g
        Leaf \d.ev [1:0]();
        Leaf \d.ev[1] ();
        Leaf ch$1 [1:0]();
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
int check_scope(void) {
    svScope self = svGetScope();
    svScope element = svGetScopeFromName("top.g.\\d.ev [1]");
    svScope literal = svGetScopeFromName("top.g.\\d.ev[1]");
    svScope channel = svGetScopeFromName("top.g.ch$1[1]");
    return self && svGetScopeFromName(svGetNameFromScope(self)) == self &&
        channel && channel == svGetScopeFromName("\\top .g.\\ch$1 [1]") &&
        !svGetScopeFromName("top.g.\\ch$1[1]") &&
        element && literal && element != literal &&
        svGetScopeFromName("top.g.\\d.ev\t [1]") == element &&
        svGetScopeFromName("top.g.\\d.ev[1] ") == literal &&
        !svGetScopeFromName("top.g.\\d.ev[0]") &&
        !svGetScopeFromName("top.g.\\d.ev [1]x");
}"#;
        for four_state in [false, true] {
            run_dpi(sv, c, four_state).unwrap();
        }
    }

    #[cfg(unix)]
    #[test]
    fn dpi_reads_and_calls_escaped_interface_array_elements() {
        let sv = r#"interface Bus;
    int value;
    function automatic int get_value();
        return value;
    endfunction
endinterface
module top;
    import "DPI-C" context function int combine(input int a, input int b);
    Bus \b.x [1:0]();
    Bus \b.x[0] ();
    if (1) begin : g
        Bus \b.x [1:0]();
    end
    initial begin
        \b.x [0].value = 40;
        \b.x [1].value = 2;
        \b.x[0] .value = 7;
        g.\b.x [1].value = 3;
        #1;
        if (combine(\b.x [0].value, \b.x [1].get_value()) != 402 || \b.x[0] .value != 7)
            $fatal(1, "indexed interface");
        if (combine(g.\b.x [1].value, g.\b.x [1].get_value()) != 33)
            $fatal(1, "generated interface");
        $display("PASS");
    end
endmodule"#;
        let c = "int combine(int a, int b) { return 10 * a + b; }";
        for four_state in [false, true] {
            run_dpi(sv, c, four_state).unwrap();
        }
    }

    #[cfg(unix)]
    #[test]
    fn dpi_reads_members_of_hierarchical_arrays_with_escaped_names() {
        let sv = r#"module Child;
    struct { int value; } \s.x [2];
    struct packed { int value; } \s.x[0] [2];
    initial begin
        \s.x [0].value = 40;
        \s.x[0] [1].value = 2;
    end
endmodule
module top;
    import "DPI-C" context function int combine(input int a, input int b);
    Child u();
    initial begin
        #1;
        if (combine(u.\s.x [0].value, u.\s.x[0] [1].value) != 402)
            $fatal(1, "indexed member");
        $display("PASS");
    end
endmodule"#;
        let c = "int combine(int a, int b) { return 10 * a + b; }";
        for four_state in [false, true] {
            run_dpi(sv, c, four_state).unwrap();
        }
    }

    #[cfg(unix)]
    #[test]
    fn dpi_scope_distinguishes_escaped_instance_arrays_from_literal_indices() {
        let sv = r#"module Row;
    import "DPI-C" context function int row_scope(input int literal_index);
    initial if (!row_scope(0)) $fatal(1, "array element");
endmodule
module Single;
    import "DPI-C" context function int row_scope(input int literal_index);
    initial if (!row_scope(1)) $fatal(1, "literal index");
endmodule
module top;
    Row \d.ev [1:0]();
    Single \d.ev[1] ();
    initial begin #1; $display("PASS"); end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
#include <string.h>
int row_scope(int literal_index) {
    svScope self = svGetScope();
    svScope zero = svGetScopeFromName("top.\\d.ev [0]");
    svScope one = svGetScopeFromName("top.\\d.ev [1]");
    svScope single = svGetScopeFromName("top.\\d.ev[1]");
    if (!self || !zero || !one || !single || zero == one ||
            single == zero || single == one) return 0;
    if (svGetScopeFromName(svGetNameFromScope(self)) != self) return 0;
    return literal_index ? self == single : self == zero || self == one;
}"#;
        run_dpi(sv, c, true).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn dpi_program_calls_an_import_of_its_parent() {
        let sv = r#"program Client;
    initial if (!check_scope("top")) $fatal(1, "scope");
endprogram
module top;
    import "DPI-C" context function int check_scope(input string name);
    Client agent();
endmodule"#;
        run_dpi(sv, SCOPE_CHECK, false).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn dpi_context_program_scope() {
        check_dpi_scope("program");
    }

    #[cfg(unix)]
    fn check_dpi_scope(kind: &str) {
        let sv = format!(
            r#"{kind} Agent;
    import "DPI-C" context function int check_scope(input string name);
    initial if (!check_scope("top.agent")) $fatal(1, "scope");
end{kind}
module top;
    Agent agent();
endmodule"#
        );
        run_dpi(&sv, SCOPE_CHECK, false).unwrap();
    }

    #[cfg(unix)]
    const SCOPE_CHECK: &str = r#"#include "sv_dpi.h"
#include <string.h>
int check_scope(const char *name) {
    svScope s = svGetScope();
    return s && s == svGetScopeFromName(name) && !strcmp(name, svGetNameFromScope(s));
}"#;

    #[cfg(unix)]
    #[test]
    fn dpi_scope_lookup_finds_generated_ordinary_functions() {
        let sv = r#"module top;
    for (genvar i=0; i<2; ++i) begin : g
        function automatic int local_fn(); return i; endfunction
    end
    if (0) begin : absent
        function automatic int unused(); return 3; endfunction
    end
    if (1) function automatic int lone(); return 2; endfunction
    import "DPI-C" context function int visit();
    initial if (!visit()) $fatal(1, "generated scope lookup");
endmodule"#;
        let c = r#"#include "sv_dpi.h"
#include <string.h>
int visit(void) {
    svScope a = svGetScopeFromName("top.g[0]");
    svScope b = svGetScopeFromName("top.g[1]");
    svScope c = svGetScopeFromName("top.genblk3");
    if (!a || !b || a == b || !c || svGetScopeFromName("top.absent")) return 0;
    svScope saved = svSetScope(b);
    int valid = strcmp(svGetNameFromScope(svGetScope()), "top.g[1]") == 0;
    svSetScope(saved);
    return valid;
}"#;
        run_dpi(sv, c, false).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn dpi_context_generate_scope() {
        let sv = r#"module top;
    for (genvar i=0; i<2; ++i) begin : g
        import "DPI-C" context function int check_scope(input string name);
        initial if (!check_scope($sformatf("top.g[%0d]",i))) $fatal(1, "generate scope");
    end
endmodule"#;
        run_dpi(sv, SCOPE_CHECK, false).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn dpi_strings_in_fixed_array_elements_keep_their_indices() {
        let sv = r#"module top;
    typedef struct { string name; int code; } label_t;
    label_t labels[-4:-2];
    import "DPI-C" context function void edit(inout label_t p[]);
    initial begin
        labels[-4].name = "low";
        labels[-2].code = 41;
        edit(labels);
        if (labels[-4].name != "new" || labels[-2].code != 42) $fatal(1, "record bounds");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
#include <string.h>
void edit(svOpenArrayHandle h) {
    if (svLeft(h, 1) != -4 || svRight(h, 1) != -2) return;
    label_t *p = svGetArrElemPtr1(h, -4);
    label_t *q = svGetArrElemPtr1(h, -2);
    if (p && q && !strcmp(p->name, "low")) { p->name = "new"; ++q->code; }
}"#;
        for four_state in [false, true] {
            run_dpi(sv, c, four_state).unwrap();
        }
    }

    #[cfg(unix)]
    #[test]
    fn dpi_open_record_array_members_keep_enum_packed_and_chandle_layouts() {
        let sv = r#"module top;
    typedef enum int { IDLE, ACTIVE, DONE } state_t;
    typedef struct packed { bit [2:0] tag; bit [8:0] n; } word_t;
    typedef union packed { bit [7:0] bits; byte unsigned n; } octet_t;
    typedef struct {
        state_t state[2];
        word_t words[5:4];
        octet_t bytes[2];
        chandle tokens[2];
        int tail;
    } item_t;
    item_t data[];
    import "DPI-C" context function void edit(inout item_t items[]);
    initial begin
        data = new[2];
        data[1].state[0] = ACTIVE;
        data[1].words[4].n = 41;
        data[1].words[5].tag = 5;
        data[1].bytes[1].n = 99;
        data[1].tokens[0] = null;
        data[1].tail = 13;
        edit(data);
        if (data[1].state[0] != DONE || data[1].words[4].n != 42 ||
            data[1].words[5].tag != 5 || data[1].bytes[1].bits != 100 ||
            data[1].tokens[0] == null || data[1].tokens[1] != null ||
            data[1].tail != 13 || data[0].tokens[0] != null)
            $fatal(1, "packed record members");
        data[1].tokens[1] = data[1].tokens[0];
        if (data[1].tokens[1] != data[1].tokens[0]) $fatal(1, "copy chandle");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
void edit(svOpenArrayHandle h) {
    static int token;
    item_t *p = svGetArrElemPtr1(h, 1);
    if (!p || p->state[0] != 1 || p->words[0][0] != 41 ||
        p->words[1][0] != (5 << 9) || p->bytes[1][0] != 99 ||
        p->tokens[0] || p->tail != 13) return;
    p->state[0] = 2;
    ++p->words[0][0];
    ++p->bytes[1][0];
    p->tokens[0] = &token;
}"#;
        for four_state in [false, true] {
            run_dpi(sv, c, four_state).unwrap();
        }
    }

    #[cfg(unix)]
    #[test]
    fn dpi_open_arrays_keep_typed_fields_in_repeated_records() {
        let sv = r#"module top;
    typedef struct { logic [36:0] flags; real x; shortreal y; chandle p; int n; } item_t;
    typedef struct { byte tag; item_t items[5:4]; int tail; } batch_t;
    batch_t q[$], first, data[];
    import "DPI-C" context function void edit(inout batch_t a[]);
    initial begin
        first.tag = 7;
        first.items[4].x = 1.25;
        first.items[5].y = -2.5;
        first.items[4].flags = {1'bz, 4'b0x01, 32'd9};
        first.items[5].n = 33;
        first.tail = 12;
        q.push_back(first);
        q.push_back(first);
        edit(q);
        if (q[1].items[4].x != 2.5 || q[1].items[5].y != -1.25 ||
            q[1].items[5].n != 42 || q[1].items[4].p == null ||
            q[1].items[4].flags !== {1'bz, 4'b0x01, 32'd10} ||
            q[1].tag != 7 || q[1].tail != 13 || q[0] !== first)
            $fatal(1, "queue of nested records");
        data = new[2];
        data[1] = first;
        edit(data);
        if (data[1] !== q[1] || data[0].items[5].n !== 0 ||
            data[0].items[4].flags !== 'x || data[0].items[4].x != 0.0)
            $fatal(1, "dynamic array of nested records");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
void edit(const svOpenArrayHandle h) {
    static int token;
    batch_t *b = svGetArrElemPtr1(h, 1);
    if (!b || b->tag != 7 || b->tail != 12) return;
    item_t *lo = &b->items[0], *hi = &b->items[1];
    if (lo->flags[1].bval != 0x14 || lo->flags[1].aval != 5 || lo->p) return;
    lo->x *= 2;
    hi->y += 1.25f;
    lo->p = &token;
    hi->n += lo->flags[0].aval++;
    ++b->tail;
}"#;
        run_dpi(sv, c, true).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn dpi_compares_floating_values_in_sequences_of_records() {
        let sv = r#"module top;
    typedef struct { real values[2]; shortreal f; int id; } item_t;
    item_t a[],b[];
    import "DPI-C" context function void update(inout item_t x[], input int mode);
    initial begin
        a = new[2]; b = new[2];
        update(a, 0);
        if ((a == b) !== 1 || a !== b) $fatal(1,"zero");
        update(a, 1);
        if ((a != b) !== 1 || a === b) $fatal(1,"one");
        update(a, 2); b = a;
        if (a == b || a === b) $fatal(1,"nan");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
#include <math.h>
void update(const svOpenArrayHandle x, int mode) {
    item_t *value = (item_t*)svGetArrElemPtr1(x, 1);
    if (mode == 0) value->values[1] = -0.0;
    if (mode == 1) value->values[0] = -1.25;
    if (mode == 2) value->f = NAN;
}"#;
        for four_state in [false, true] {
            run_dpi(sv, c, four_state).unwrap();
        }
    }

    #[cfg(unix)]
    #[test]
    fn dpi_record_comparisons_use_floating_values_after_a_callback() {
        let sv = r#"module top;
    typedef struct { int id; real channel[2]; } sample_t;
    sample_t a, b;
    import "DPI-C" context function void update(inout sample_t x, input int mode);
    initial begin
        a.id = 7;
        a.channel[0] = 0.0;
        a.channel[1] = 1.25;
        b = a;
        update(b, 0);
        if ($realtobits(b.channel[0]) != 64'h8000000000000000 || a != b || a !== b) $fatal(1, "zero");
        update(b, 1);
        if (a == b || a === b) $fatal(1, "value");
        update(a, 2);
        b = a;
        if (a == b || a === b) $fatal(1, "unordered");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
#include <math.h>
void update(sample_t *x, int mode) {
    if (mode == 0) x->channel[0] = -0.0;
    if (mode == 1) x->channel[1] = -1.25;
    if (mode == 2) x->channel[1] = NAN;
}"#;
        for four_state in [false, true] {
            run_dpi(sv, c, four_state).unwrap();
        }
    }

    #[cfg(unix)]
    #[test]
    fn dpi_record_fields_keep_the_precision_of_floating_array_elements() {
        let sv = r#"module top;
    typedef struct {
        int id;
        real gain[5:4];
        shortreal bias[2];
        logic [2:0] flags;
    } item_t;
    item_t values[], original;
    import "DPI-C" context function void edit(inout item_t data[]);
    initial begin
        values = new[2];
        values[1].id = 13;
        values[1].gain[4] = 1.25;
        values[1].gain[5] = -3.75;
        values[1].bias[0] = -0.5;
        values[1].bias[1] = 1.5;
        values[1].flags = 3'bx0z;
        original = values[1];
        edit(values);
        if (values[1].id != 13 || values[1].gain[4] != 2.5 ||
            values[1].gain[5] != -3.75 || values[1].bias[0] != -0.5 ||
            values[1].bias[1] != 2.75 || values[1].flags !== 3'bx0z ||
            original.gain[4] != 1.25 || original.bias[1] != 1.5)
            $fatal(1, "floating array members");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
void edit(svOpenArrayHandle h) {
    item_t *p = svGetArrElemPtr1(h, 1);
    if (!p || p->id != 13 || p->gain[0] != 1.25 || p->gain[1] != -3.75 ||
        p->bias[0] != -0.5f || p->bias[1] != 1.5f || (p->flags[0].bval & 7) != 5)
        return;
    p->gain[0] *= 2.0;
    p->bias[1] += 1.25f;
}"#;
        run_dpi(sv, c, true).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn dpi_fixed_records_keep_mixed_state_real_and_chandle_members() {
        let sv = r#"module top;
    typedef struct {
        int id;
        logic [36:0] state;
        real gain;
        shortreal bias;
        chandle token;
    } item_t;
    item_t items[5:3], saved[5:3];
    import "DPI-C" context function void edit(inout item_t p[]);
    initial begin
        items[4].id = 17;
        items[4].gain = 2.25;
        items[4].bias = -3.5;
        items[4].state = {5'bx1z01, 32'h1234_5678};
        saved = items;
        edit(items);
        if (items[4].id != 42 || items[4].gain != 4.5 || items[4].bias != 1.5 ||
            items[4].token == null || items[4].state !== {5'b0xx01, 32'd44} ||
            saved[4].id != 17 || saved[4].token != null || items[3].state !== 'x)
            $fatal(1, "typed fields");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
void edit(svOpenArrayHandle h) {
    static int token;
    item_t *p = svGetArrElemPtr1(h, 4);
    if (!p || svLeft(h, 1) != 5 || p->id != 17 || p->gain != 2.25 ||
        p->bias != -3.5f || p->token || (p->state[1].bval & 31) != 20) return;
    p->id = 42;
    p->gain *= 2;
    p->bias += 5;
    p->token = &token;
    p->state[0] = (svLogicVecVal){44, 0};
    p->state[1] = (svLogicVecVal){13, 12};
}"#;
        run_dpi(sv, c, true).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn dpi_context_fixed_struct_array() {
        let sv = r#"module top;
    typedef struct { byte tag; int n; } item_t;
    item_t items[2];
    import "DPI-C" context function void edit(inout item_t v[2]);
    initial begin
        items[0].tag = 7;
        items[1].n = -9;
        edit(items);
        if (items[0].tag != 11 || items[1].n != -10) $fatal(1,"static array");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
void edit(item_t *v) {
    if (v[0].tag == 7 && v[1].n == -9) {
        v[0].tag += 4;
        --v[1].n;
    }
}"#;
        run_dpi(sv, c, false).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn dpi_empty_and_singleton_dimensions_distinguish_fixed_and_dynamic_bounds() {
        let sv = r#"module top;
    import "DPI-C" context function int bounds(input int data[], input int n, input int step);
    int a[], q[$], singleton[0:0], descending[0:-1];
    initial begin
        if (!bounds(a,0,-1) || !bounds(q,0,-1)) $fatal(1, "empty");
        a = new[1];
        q.push_back(42);
        if (!bounds(a,1,-1) || !bounds(q,1,-1)) $fatal(1, "singleton");
        if (!bounds(singleton,1,1) || !bounds(descending,2,1)) $fatal(1, "fixed");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
int bounds(const svOpenArrayHandle h, int n, int step) {
    int right = step < 0 ? n - 1 : 1 - n;
    return svLeft(h,1) == 0 && svRight(h,1) == right && svIncrement(h,1) == step &&
        svLow(h,1) == (step < 0 ? 0 : right) && svHigh(h,1) == (step < 0 ? right : 0) &&
        svSize(h,1) == n && svSizeOfArray(h) == 4*n && !!svGetArrayPtr(h) == !!n;
}"#;
        run_dpi(sv, c, false).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn dpi_legacy_direct_uses_opaque_packed_references() {
        let sv = r#"module top;
    import "DPI" function void adjust(input bit [70:0] bits, inout logic [65:0] v);
    initial begin
        logic [65:0] value;
        value = 'z;
        adjust(71'h4_0000_0000_0000_0000, value);
        if (value[65:64] !== 2'bxz || value[63:32] !== 32'h76543210 ||
            value[31:0] !== 'z) $fatal(1, "value %h", value);
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
void adjust(const svBitPackedArrRef bits, svLogicPackedArrRef v) {
    if (!svGetSelectBit(bits, 66) || svGetSelectLogic(v, 65) != sv_z) return;
    svPutSelectLogic(v, 65, sv_x);
    svPutPartSelectLogic(v, (svLogicVec32){0x76543210u, 0}, 32, 32);
}"#;
        run_dpi(sv, c, true).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn dpi_legacy_task_uses_opaque_packed_references() {
        let sv = r#"module top;
    import "DPI" context task apply(input bit [64:0] src, inout logic [64:0] dst);
    export "DPI" task rotate;
    task automatic rotate(input bit [64:0] src, inout logic [64:0] dst);
        #3;
        if (src[64:63] == 2'b11 && dst[32] === 1'bz)
            dst[64:62] = 3'bx1z;
    endtask
    initial begin
        logic [64:0] data;
        data = 'z;
        apply(65'h1_0000_0000_0000_0000, data);
        if ($time != 3 || data[64:61] !== 4'bx1zz ||
            data[33:31] !== 3'bz0z) $fatal(1, "value %h", data);
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
#include "svdpi_src.h"
int apply(const svBitPackedArrRef src, svLogicPackedArrRef dst) {
    SV_BIT_PACKED_ARRAY(65, tmp);
    svBitVec32 copy[SV_CANONICAL_SIZE(65)];
    svGetBitVec32(copy, src, 65);
    svPutBitVec32(&tmp, copy, 65);
    svPutSelectBit(&tmp, 63, 1);
    if (rotate(&tmp, dst)) return 1;
    if (svGetSelectLogic(dst, 64) == sv_x) svPutSelectLogic(dst, 32, sv_0);
    return 0;
}"#;
        run_dpi(sv, c, true).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn dpi_sv31a_packed_accessors() {
        let sv = r#"module top;
    import "DPI-C" function int compatibility();
    initial begin
        int rc;
        rc = compatibility();
        if (rc) $fatal(1, "packed array access %0d", rc);
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
#include "svdpi_src.h"
#include <stdint.h>
#include <string.h>

static int exercise(void) {
    SV_BIT_PACKED_ARRAY(97, bits)[2];
    SV_LOGIC_PACKED_ARRAY(97, four);
    svBitVec32 payload[] = {0x89abcdefu, 0x76543210u, 0x98765432u, 1};
    svLogicVec32 logic[] = {{1, 0}, {2, 3}, {4, 5}, {0, 1}};
    svBitVec32 copy[SV_CANONICAL_SIZE(97)], chunk;
    svLogicVec32 planes[SV_CANONICAL_SIZE(97)], part;
    if (svSizeOfBitPackedArr(97) != (int)sizeof(bits[0]) ||
        svSizeOfLogicPackedArr(97) != (int)sizeof(four) ||
        svSizeOfBitPackedArr(32) != 4 || svSizeOfLogicPackedArr(33) != 16)
        return 1;
    svPutBitVec32(&bits[1], payload, 97);
    bits[0] = bits[1];
    svGetBitVec32(copy, &bits[0], 97);
    if (memcmp(copy, payload, sizeof(copy)) || !svGetSelectBit(&bits[1], 96))
        return 2;
    if (svGet64Bits(&bits[1], 4) != UINT64_C(0x27654321089abcde) ||
        svGet32Bits(&bits[1], 28) != 0x65432108u || svGetBits(&bits[1], 63, 5) != 4)
        return 3;
    svPutSelectBit(&bits[1], 96, 0);
    svPutPartSelectBit(&bits[1], 0xace, 25, 12);
    svGetPartSelectBit(&chunk, &bits[1], 25, 12);
    if (chunk != 0xace || svGetSelectBit(&bits[1], 96) || !svGetSelectBit(&bits[0], 96))
        return 4;
    svPutLogicVec32(&four, logic, 97);
    svGetLogicVec32(planes, &four, 97);
    if (memcmp(planes, logic, sizeof(planes)) ||
        svGetSelectLogic(&four, 32) != sv_z || svGetSelectLogic(&four, 33) != sv_x)
        return 5;
    svPutSelectLogic(&four, 96, sv_x);
    part.c = 0x65;
    part.d = 0xa6;
    svPutPartSelectLogic(&four, part, 61, 8);
    svGetPartSelectLogic(&part, &four, 61, 8);
    if (part.c != 0x65 || part.d != 0xa6 || svGetSelectLogic(&four, 96) != sv_x)
        return 6;
    // The source can alias the destination. Use all the original bits.
    svPutPartSelectLogic(planes, &planes[1], 36, 32);
    svGetPartSelectLogic(&part, planes, 36, 32);
    if (part.c != 2 || part.d != 3) return 7;
    svPutPartSelectLogic(&four, (svLogicVec32){0x81, 0x39}, 29, 8);
    svGetPartSelectLogic(&part, &four, 29, 8);
    if (part.c != 0x81 || part.d != 0x39) return 8;
    return 0;
}
int compatibility(void) { return exercise(); }"#;
        run_dpi(sv, c, true).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn dpi_sv31a_vectors_share_open_array_storage() {
        let sv = r#"module top;
    import "DPI-C" function int change(inout bit [66:0] a[][][], inout logic [66:0] b[][][]);
    bit [66:0] a[3:2][-2:-1][5:4];
    logic [66:0] b[3:2][-2:-1][5:4];
    initial begin
        a[3][-1][4] = 67'h5_12345678_abcdef00;
        b[3][-1][4] = {3'bz1x, 64'h01234567_89abcdef};
        if (change(a, b)) $fatal(1, "read");
        if (a[3][-1][4] != 67'h2_12345678_89abcdef ||
            b[3][-1][4] !== {3'bx0z, 64'h01234567_abcdef00})
            $fatal(1, "write");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
int change(svOpenArrayHandle a, svOpenArrayHandle b) {
    svBitVec32 x[3] = {0};
    svLogicVec32 y[3] = {{0}};
    svGetBitArrElem3Vec32(x, a, 3, -1, 4);
    svGetLogicArrElem3Vec32(y, b, 3, -1, 4);
    if (x[0] != 0xabcdef00u || (x[2] & 7) != 5 ||
        y[0].c != 0x89abcdefu || (y[2].c & 7) != 3 || (y[2].d & 7) != 5)
        return 1;
    svBitVec32 low = x[0];
    x[0] = y[0].c;
    y[0].c = low;
    x[2] = 2;
    y[2].c = 4;
    svPutBitArrElem3Vec32(a, x, 3, -1, 4);
    svPutLogicArrElem3Vec32(b, y, 3, -1, 4);
    return 0;
}"#;
        run_dpi(sv, c, true).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn dpi_ranked_accessors_agree_across_packed_word_boundaries() {
        let sv = r#"module top;
    import "DPI-C" context function int check_access(
        inout bit a1[], inout logic b1[], inout bit [64:0] c1[], inout logic [64:0] d1[],
        inout bit a2[][], inout logic b2[][], inout bit [64:0] c2[][], inout logic [64:0] d2[][],
        inout bit a3[][][], inout logic b3[][][], inout bit [64:0] c3[][][], inout logic [64:0] d3[][][]);
    bit a[2:3];
    logic b[2:3];
    bit [64:0] c[2:3];
    logic [64:0] d[2:3];
    bit e[2:3][0:-1];
    logic f[2:3][0:-1];
    bit [64:0] g[2:3][0:-1];
    logic [64:0] h[2:3][0:-1];
    bit i[2:3][0:-1][6:7];
    logic j[2:3][0:-1][6:7];
    bit [64:0] k[2:3][0:-1][6:7];
    logic [64:0] l[2:3][0:-1][6:7];
    initial begin
        int status;
        status = check_access(a,b,c,d,e,f,g,h,i,j,k,l);
        if (status != 0) $fatal(1, "accessor at C line %0d", status);
        if (!a[3] || b[3] !== 1'bz || c[3][63:32] != 32'h80abcdef || d[3][64] !== 1'bx ||
            !e[3][-1] || f[3][-1] !== 1'bz || g[3][-1][63:32] != 32'h80abcdef || h[3][-1][64] !== 1'bx ||
            !i[3][-1][7] || j[3][-1][7] !== 1'bz || k[3][-1][7][63:32] != 32'h80abcdef ||
            l[3][-1][7][64] !== 1'bx || l[3][-1][7][30] !== 1'bz ||
            i[2][-1][7] || i[3][0][7] || i[3][-1][6]) $fatal(1, "array copy-out");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
#include <string.h>
#define CHECK(expr) do { if (!(expr)) return __LINE__; } while (0)
#define ARRAY(n) svOpenArrayHandle a##n, svOpenArrayHandle b##n, \
                 svOpenArrayHandle c##n, svOpenArrayHandle d##n
#define TEST(n, ...) do { \
    CHECK(svDimensions(a##n) == n && svSize(c##n, 0) == 65); \
    CHECK(svGetArrElemPtr##n(a##n, __VA_ARGS__) == svGetArrElemPtr(a##n, __VA_ARGS__)); \
    svPutBitArrElem(a##n, sv_0, __VA_ARGS__); \
    svPutLogicArrElem(b##n, sv_x, __VA_ARGS__); \
    CHECK(svGetBitArrElem##n(a##n, __VA_ARGS__) == sv_0); \
    CHECK(svGetLogicArrElem##n(b##n, __VA_ARGS__) == sv_x); \
    svPutBitArrElem##n(a##n, sv_1, __VA_ARGS__); \
    svPutLogicArrElem##n(b##n, sv_z, __VA_ARGS__); \
    CHECK(svGetBitArrElem(a##n, __VA_ARGS__) == sv_1); \
    CHECK(svGetLogicArrElem(b##n, __VA_ARGS__) == sv_z); \
    CHECK(svGetBitArrElem##n(a##n, __VA_ARGS__) == sv_1); \
    CHECK(svGetLogicArrElem##n(b##n, __VA_ARGS__) == sv_z); \
    svBitVecVal bits[3] = {0}, out[3] = {0}; \
    svLogicVecVal logic[3] = {0}, result[3] = {0}; \
    svPutPartselBit(bits, 0xabcdef13u, 24, 32); \
    svPutPartselLogic(logic, ((svLogicVecVal){1, 2}), 29, 2); \
    svPutLogicArrElem##n##VecVal(d##n, logic, __VA_ARGS__); \
    svPutBitArrElem##n##VecVal(c##n, bits, __VA_ARGS__); \
    svGetLogicArrElemVecVal(result, d##n, __VA_ARGS__); \
    svGetBitArrElemVecVal(out, c##n, __VA_ARGS__); \
    CHECK(svGetBitselBit(out, 55) == sv_1 && svGetBitselLogic(result, 30) == sv_z); \
    svPutBitselBit(out, 63, sv_1); \
    svPutBitselLogic(result, 64, sv_x); \
    svPutLogicArrElemVecVal(d##n, result, __VA_ARGS__); \
    svPutBitArrElemVecVal(c##n, out, __VA_ARGS__); \
    svGetLogicArrElem##n##VecVal(logic, d##n, __VA_ARGS__); \
    svGetBitArrElem##n##VecVal(bits, c##n, __VA_ARGS__); \
    CHECK(svGetBitselLogic(logic, 64) == sv_x && svGetBitselBit(bits, 63) == sv_1); \
    svLogicVec32 legacy[3] = {0}; \
    svGetLogicArrElem##n##Vec32(legacy, d##n, __VA_ARGS__); \
    svGetBitArrElem##n##Vec32(bits, c##n, __VA_ARGS__); \
    CHECK(legacy[2].d == 1 && legacy[2].c == 1 && bits[1] == out[1]); \
    legacy[0].c = bits[0] = 17; \
    svPutBitArrElemVec32(c##n, bits, __VA_ARGS__); \
    svPutLogicArrElemVec32(d##n, legacy, __VA_ARGS__); \
    legacy[0].c = bits[0] = 0; \
    svGetLogicArrElemVec32(legacy, d##n, __VA_ARGS__); \
    svGetBitArrElemVec32(bits, c##n, __VA_ARGS__); \
    CHECK(legacy[0].c == 17 && bits[0] == 17); \
    legacy[0].c = result[0].aval; \
    svPutLogicArrElem##n##Vec32(d##n, legacy, __VA_ARGS__); \
    svPutBitArrElem##n##Vec32(c##n, out, __VA_ARGS__); \
    svGetLogicArrElemVecVal(logic, d##n, __VA_ARGS__); \
    svGetBitArrElemVecVal(bits, c##n, __VA_ARGS__); \
    CHECK(logic[0].aval == result[0].aval && bits[0] == out[0]); \
} while (0)
int check_access(ARRAY(1), ARRAY(2), ARRAY(3)) {
    CHECK(strcmp(svDpiVersion(), "1800-2005") == 0);
    CHECK(SV_PACKED_DATA_NELEMS(65) == 3 && SV_MASK(32) == 0xffffffffu);
    CHECK(SV_GET_UNSIGNED_BITS(0x1ff, 8) == 255 && SV_GET_SIGNED_BITS(0x1ff, 8) == -1);
    TEST(1, 3);
    TEST(2, 3, -1);
    TEST(3, 3, -1, 7);
    return 0;
}"#;
        run_dpi(sv, c, true).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn dpi_open_arrays_of_records_use_all_three_indices() {
        let sv = r#"module top;
    typedef struct { string label; int data[2]; } item_t;
    import "DPI-C" context function void edit(inout item_t a[][][]);
    item_t x[][5:3][-1:0];
    initial begin
        x = new[2];
        x[0][3][-1].label = "first";
        x[1][5][0].data[1] = 41;
        edit(x);
        if (x[1][5][0].data[1] != 42 || x[1][5][0].label != "first" ||
            x[0][3][-1].label != "edited") $fatal(1, "records");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
#include <string.h>
void edit(const svOpenArrayHandle a) {
    item_t *p = svGetArrElemPtr3(a, 0, 3, -1);
    item_t *q = svGetArrElemPtr(a, 1, 5, 0);
    if (p && q && q == p + 11 && !strcmp(p->label, "first") && q->data[1] == 41) {
        q->label = p->label;
        p->label = "edited";
        q->data[1]++;
    }
}"#;
        for four_state in [false, true] {
            run_dpi(sv, c, four_state).unwrap();
        }
    }

    #[cfg(unix)]
    #[test]
    fn dpi_open_dimensions_in_typedefs_use_the_actual_ranges() {
        let sv = r#"module top;
    typedef int row_t[5:3];
    typedef row_t rows_t[];
    typedef int values_t[];
    import "DPI-C" function int sum(input rows_t rows);
    import "DPI-C" context task edit(inout values_t values);
    row_t data[9:8];
    int words[-2:1];
    initial begin
        data[8][4] = 17;
        data[9][5] = 25;
        if (sum(data) != 42) $fatal(1, "open rows");
        words[-2] = 11;
        words[1] = 29;
        edit(words);
        if (words[-2] != 13 || words[1] != 58) $fatal(1, "open reference");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
int sum(const svOpenArrayHandle rows) {
    if (svDimensions(rows) != 2 || svLeft(rows, 1) != 9 || svRight(rows, 1) != 8 ||
        svLeft(rows, 2) != 5 || svRight(rows, 2) != 3) return -1;
    return *(int *)svGetArrElemPtr2(rows, 8, 4) + *(int *)svGetArrElemPtr2(rows, 9, 5);
}
int edit(const svOpenArrayHandle values) {
    if (svDimensions(values) == 1 && svLeft(values, 1) == -2 && svRight(values, 1) == 1) {
        *(int *)svGetArrElemPtr1(values, -2) += 2;
        *(int *)svGetArrElemPtr1(values, 1) *= 2;
    }
    return 0;
}"#;
        for four_state in [false, true] {
            run_dpi(sv, c, four_state).unwrap();
        }
    }

    #[cfg(unix)]
    #[test]
    fn dpi_open_arrays_keep_fixed_dimensions_from_package_typedefs() {
        let sv = r#"package types;
    typedef int row_t[-1:1];
    typedef row_t tile_t[5:4];
endpackage
module top;
    types::tile_t bank[7:6];
    types::row_t rows[$], temp;
    import "DPI-C" context function int total(input types::tile_t data[]);
    import "DPI-C" context task edit(inout types::row_t data[]);
    initial begin
        bank[7][5][-1] = 14;
        bank[6][4][1] = 28;
        if (total(bank) != 42) $fatal(1, "typedef bounds");
        temp[0] = 11;
        rows.push_back(temp);
        rows.push_back(temp);
        edit(rows);
        if (rows[0][0] != 13 || rows[1][1] != 19 || rows[1][0] != 11)
            $fatal(1, "typedef copy-out");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
int total(const svOpenArrayHandle data) {
    if (svDimensions(data) != 3 || svLeft(data, 1) != 7 || svRight(data, 1) != 6 ||
        svLeft(data, 2) != 5 || svRight(data, 2) != 4 ||
        svLeft(data, 3) != -1 || svRight(data, 3) != 1) return -1;
    return *(int *)svGetArrElemPtr3(data, 7, 5, -1) +
           *(int *)svGetArrElemPtr3(data, 6, 4, 1);
}
int edit(const svOpenArrayHandle data) {
    if (svDimensions(data) == 2 && svSize(data, 1) == 2 &&
        svLeft(data, 2) == -1 && svRight(data, 2) == 1) {
        *(int *)svGetArrElemPtr2(data, 0, 0) += 2;
        *(int *)svGetArrElemPtr2(data, 1, 1) = 19;
    }
    return 0;
}"#;
        for four_state in [false, true] {
            run_dpi(sv, c, four_state).unwrap();
        }
    }

    #[cfg(unix)]
    #[test]
    fn dpi_open_arrays_of_fixed_rows_keep_queue_bounds_and_element_width() {
        let sv = r#"module top;
    import "DPI-C" context function void edit(inout logic [] data[][4:3]);
    logic [36:0] q[$][4:3], row[4:3];
    initial begin
        row[4] = 37'h1_f000_0001;
        row[3] = 37'h0_x000_0002;
        q.push_back(row);
        edit(q);
        if (q[0][4] !== 37'h1_f000_0001 || q[0][3] !== 37'h1_z000_0002 ||
            row[3] !== 37'h0_x000_0002) $fatal(1, "row copy-back");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
void edit(const svOpenArrayHandle a) {
    svLogicVecVal v[2];
    if (svDimensions(a)!=2 || svSize(a,0)!=37 || svSize(a,1)!=1 ||
        svLeft(a,2)!=4 || svRight(a,2)!=3) return;
    svGetLogicArrElem2VecVal(v,a,0,3);
    if (v[0].bval!=0xf0000000 || v[0].aval!=0xf0000002) return;
    v[0].aval = 2;
    v[1].aval = 1;
    svPutLogicArrElem2VecVal(a,v,0,3);
}"#;
        run_dpi(sv, c, true).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn dpi_slices_of_fixed_rows_capture_indices_and_preserve_neighbors() {
        let sv = r#"module top;
    class Holder;
        int data[][5:2];
        int by_name[string][5:2];
    endclass
    Holder h, saved;
    int q[$][5:2], row, owners, visits;
    string key;
    function automatic Holder owner();
        ++owners;
        return h;
    endfunction
    function automatic int idx();
        ++visits;
        return row;
    endfunction
    import "DPI-C" context task edit(inout int a[], inout int b[2], inout int c[]);
    export "DPI-C" task advance;
    task automatic advance();
        #1;
        row = 0;
        h.data[1][5] = 55;
        q[1][2] = 82;
        h.by_name[key][5] = 45;
        key = "other";
        h = new;
    endtask
    initial begin
        h = new;
        saved = h;
        h.data = new[2];
        h.data[0][4] = 4;
        h.data[1][4] = 14;
        h.data[1][3] = 13;
        q.push_back('{5, 4, 3, 2});
        q.push_back('{65, 64, 63, 62});
        key = "slot";
        h.by_name[key] = '{35, 34, 33, 32};
        row = 1;
        edit(owner().data[idx()][4:3], q[idx()][3:4], h.by_name[key][4:3]);
        if (owners != 1 || visits != 2 || $time != 1 ||
            saved.data[1][4] != 24 || saved.data[1][3] != 23 ||
            saved.data[1][5] != 55 || saved.data[0][4] != 4 ||
            q[1][4] != 74 || q[1][3] != 73 || q[1][2] != 82 ||
            q[0][4] != 4 || q.size() != 2 ||
            saved.by_name["slot"][5] != 45 || saved.by_name["slot"][4] != 44 ||
            saved.by_name["slot"][3] != 43 || saved.by_name.exists(key))
            $fatal(1, "fixed row slice copy-out");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
int edit(const svOpenArrayHandle a, int *b, const svOpenArrayHandle c) {
    int *p = svGetArrayPtr(a);
    int *r = svGetArrayPtr(c);
    if (!r || svLeft(c, 1) != 0 || svRight(c, 1) != 1 || r[0] != 34 || r[1] != 33) return 1;
    if (!p || svDimensions(a) != 1 || svLeft(a, 1) != 0 || svRight(a, 1) != 1 ||
        p[0] != 14 || p[1] != 13 || b[0] != 63 || b[1] != 64) return 1;
    if (advance()) return 1;
    p[0] += 10; p[1] += 10;
    b[0] += 10; b[1] += 10;
    r[0] += 10; r[1] += 10;
    return 0;
}"#;
        for four_state in [false, true] {
            run_dpi(sv, c, four_state).unwrap();
        }
    }

    #[cfg(unix)]
    #[test]
    fn dpi_ragged_three_dimensions() {
        let sv = r#"module top;
    import "DPI-C" context function void edit(inout int data[][][]);
    int x[4:2][][];
    initial begin
        x[2] = new[2];
        x[4] = new[1];
        x[2][1] = new[2];
        x[4][0] = new[1];
        x[2][1][1] = 19;
        x[4][0][0] = 20;
        edit(x);
        if (x[2][1][1] != 20 || x[4][0][0] != 22 ||
            x[2][0].size() != 0 || x[3].size() != 0)
            $fatal(1, "ragged");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
void edit(const svOpenArrayHandle a) {
    int *p = svGetArrElemPtr3(a, 2, 1, 1);
    int *q = svGetArrElemPtr(a, 4, 0, 0);
    if (p && q && *p == 19 && *q == 20 && !svGetArrayPtr(a) && !svSizeOfArray(a) &&
        svLeft(a, 1) == 4 && svRight(a, 1) == 2 && !svGetArrElemPtr3(a, 3, 0, 0) &&
        !svGetArrElemPtr3(a, 2, 0, 0) && !svGetArrElemPtr3(a, 4, 0, 1)) {
        ++*p;
        *q += 2;
    }
}"#;
        for four_state in [false, true] {
            run_dpi(sv, c, four_state).unwrap();
        }
    }

    #[cfg(unix)]
    #[test]
    fn dpi_string_array_fields_rebase_only_slice_bounds() {
        let sv = r#"module top;
    typedef struct { string names[5:4]; string code[7:7]; } row_t;
    row_t rows[];
    import "DPI-C" context function int inspect(
        input string names[], input string code[], input bit slice
    );
    initial begin
        rows = new[1];
        rows[0].names[5] = "red";
        rows[0].names[4] = "blue";
        rows[0].code[7] = "A1";
        if (!inspect(rows[0].names, rows[0].code, 0) ||
            !inspect(rows[0].names[5:4], rows[0].code[7:7], 1))
            $fatal(1, "unexpected string array bounds or element value");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
#include <string.h>
int inspect(const svOpenArrayHandle names, const svOpenArrayHandle code, svBit slice) {
    if (svLeft(names, 1) != (slice ? 0 : 5) || svRight(names, 1) != (slice ? 1 : 4) ||
        svLeft(code, 1) != (slice ? 0 : 7) || svRight(code, 1) != (slice ? 0 : 7))
        return 0;
    const char **a = svGetArrElemPtr1(names, slice ? 0 : 5);
    const char **b = svGetArrElemPtr1(names, slice ? 1 : 4);
    const char **c = svGetArrElemPtr1(code, slice ? 0 : 7);
    return a && b && c && !strcmp(*a, "red") && !strcmp(*b, "blue") && !strcmp(*c, "A1");
}"#;
        for four_state in [false, true] {
            run_dpi(sv, c, four_state).unwrap();
        }
    }

    #[cfg(unix)]
    #[test]
    fn dpi_record_strings_survive_timed_callback() {
        let sv = r#"module top;
    typedef struct { int id; string names[7:5]; shortint count; } packet_t;
    packet_t q[$], saved[$], empty;
    import "DPI-C" context task rename_items(inout packet_t values[]);
    export "DPI-C" task replace_input;
    task automatic replace_input();
        q.delete();
        #1;
    endtask
    initial begin
        q.push_back(empty);
        q.push_back(empty);
        q[1].id = 31;
        q[1].names[7] = "highest";
        q[1].names[6] = $sformatf("mid%0d", q[1].id);
        q[1].names[5] = "lowest";
        q[1].count = 17;
        saved = q;
        rename_items(q);
        if ($time != 1 || q.size() != 2 || q[0].names[6] != "highest" ||
            q[1].names[7] != "mid31" || q[1].names[6] != "after" ||
            q[1].names[5] != "lowest" || q[1].count != 18 ||
            q[1].id != 31 || saved[1].names[7] != "highest")
            $fatal(1, "string member copy");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
#include <string.h>
int rename_items(const svOpenArrayHandle values) {
    packet_t *a = svGetArrElemPtr1(values, 0);
    packet_t *b = svGetArrElemPtr1(values, 1);
    if (!a || !b || replace_input()) return 1;
    if (strcmp(b->names[0], "lowest") || strcmp(b->names[1], "mid31") ||
        strcmp(b->names[2], "highest")) return 1;
    a->names[1] = b->names[2];
    b->names[2] = b->names[1];
    b->names[1] = "after";
    ++b->count;
    return 0;
}"#;
        for four_state in [false, true] {
            run_dpi(sv, c, four_state).unwrap();
        }
    }

    #[cfg(unix)]
    #[test]
    fn dpi_ragged_rows_retain_strings_inside_records() {
        let sv = r#"module top;
    typedef struct { int n; string label; byte k; } cell_t;
    typedef struct { byte first; cell_t cells[5:4]; string tail; } packet_t;
    packet_t data[][];
    import "DPI-C" context task edit(inout packet_t p[][]);
    export "DPI-C" task pause_here;
    task automatic pause_here();
        #1;
    endtask
    initial begin
        data = new[3];
        data[0] = new[1];
        data[2] = new[2];
        data[2][1].cells[5].n = 41;
        data[2][1].cells[5].label = "late";
        data[0][0].cells[4].label = "early";
        data[0][0].tail = "tail";
        edit(data);
        if ($time != 1 || data[2][1].cells[5].n != 42 ||
            data[0][0].cells[4].label != "late" ||
            data[2][1].cells[5].label != "early" ||
            data[2][1].cells[4].label != "tail" ||
            data[1].size() != 0 || data[2].size() != 2)
            $fatal(1, "ragged records");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
#include <string.h>
int edit(const svOpenArrayHandle p) {
    packet_t *a = svGetArrElemPtr2(p, 0, 0);
    packet_t *b = svGetArrElemPtr2(p, 2, 1);
    if (!a || !b || svGetArrElemPtr2(p, 1, 0) || pause_here()) return 1;
    if (strcmp(a->cells[0].label, "early") || strcmp(b->cells[1].label, "late")) return 1;
    b->cells[0].label = a->tail;
    const char *first = a->cells[0].label;
    a->cells[0].label = b->cells[1].label;
    b->cells[1].label = first;
    ++b->cells[1].n;
    return 0;
}"#;
        for four_state in [false, true] {
            run_dpi(sv, c, four_state).unwrap();
        }
    }

    #[cfg(unix)]
    #[test]
    fn dpi_ragged_strings_survive_timed_callbacks() {
        let sv = r#"module top;
    string data[][];
    import "DPI-C" context task move_labels(inout string rows[][]);
    export "DPI-C" task wait_one;
    task automatic wait_one();
        #1;
    endtask
    initial begin
        data = new[3];
        data[0] = new[1];
        data[2] = new[2];
        data[0][0] = "from SV";
        data[2][1] = "other";
        move_labels(data);
        if ($time != 1 || data[0][0] != "changed" || data[2][1] != "from SV" ||
            data[1].size() != 0 || data[2].size() != 2) $fatal(1, "string rows");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
#include <string.h>
int move_labels(const svOpenArrayHandle rows) {
    const char **a = svGetArrElemPtr2(rows, 0, 0);
    const char **b = svGetArrElemPtr2(rows, 2, 1);
    if (!a || !b || svGetArrElemPtr2(rows, 1, 0) || wait_one()) return 1;
    if (strcmp(*a, "from SV") || strcmp(*b, "other")) return 1;
    *b = *a;
    *a = "changed";
    return 0;
}"#;
        for four_state in [false, true] {
            run_dpi(sv, c, four_state).unwrap();
        }
    }

    #[cfg(unix)]
    #[test]
    fn dpi_context_dynamic_struct_array() {
        let sv = r#"module top;
    typedef struct { byte tag; int n; } item_t;
    item_t items[];
    import "DPI-C" context function void edit(inout item_t v[]);
    initial begin
        items = new[2];
        items[0].tag = 7;
        items[1].n = -9;
        edit(items);
        if (items[0].tag != 11 || items[1].n != -10) $fatal(1,"dynamic record");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
void edit(const svOpenArrayHandle data) {
    item_t *v = svGetArrayPtr(data);
    if (svSize(data,1) == 2 && v[0].tag == 7 && v[1].n == -9) {
        v[0].tag += 4;
        --v[1].n;
    }
}"#;
        run_dpi(sv, c, false).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn dpi_open_arrays_map_fixed_members_in_flat_and_wide_records() {
        let sv = r#"module top;
    typedef struct { bit [2:0] n[2:1][0:1]; bit valid; } small_t;
    typedef struct { int lanes[2]; byte tag; } large_t;
    small_t a[];
    large_t b[];
    import "DPI-C" context function void edit(inout small_t x[], inout large_t y[]);
    initial begin
        a = new[1];
        b = new[2];
        a[0].n[1][0] = 3;
        a[0].n[2][1] = 4;
        b[0].lanes[0] = 7;
        b[1].lanes[1] = -4;
        b[1].tag = 1;
        edit(a, b);
        if (a[0].n[1][0] != 3 || a[0].n[2][0] != 5 || a[0].n[2][1] != 4 ||
            !a[0].valid) $fatal(1, "flat record");
        if (b[0].lanes[0] != 8 || b[1].lanes[1] != -6 || b[1].tag != 3)
            $fatal(1, "wide record");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
void edit(const svOpenArrayHandle x, const svOpenArrayHandle y) {
    small_t *a = svGetArrElemPtr1(x, 0);
    large_t *b = svGetArrayPtr(y);
    if (a && b && svSize(y, 1) == 2 && a->n[0][0][0] == 3 && a->n[1][1][0] == 4) {
        a->n[1][0][0] = 5;
        a->valid = 1;
        b[0].lanes[0]++;
        b[1].lanes[1] -= 2;
        b[1].tag += 2;
    }
}"#;
        for four_state in [false, true] {
            run_dpi(sv, c, four_state).unwrap();
        }
    }

    #[cfg(unix)]
    #[test]
    fn dpi_open_arrays_preserve_neighboring_bits_and_masks_of_queue_members() {
        let sv = r#"module top;
    typedef struct { byte tag; logic [8:0] words[2:1]; bit [2:0] data[3]; } item_t;
    item_t q[$];
    item_t v;
    import "DPI-C" context function void edit(inout item_t items[]);
    initial begin
        v.words[2] = 9'h1aa;
        v.words[1] = 9'b1_xz01_0z1x;
        v.tag = 42;
        v.data[0] = 3;
        v.data[1] = 4;
        v.data[2] = 1;
        q.push_back(v);
        edit(q);
        if (q[0].words[2] !== 9'h1aa || q[0].words[1] !== 9'bz_1010_0x01 ||
            q[0].data[2] != 5 || q[0].data[1] != 4 || q[0].data[0] != 3 ||
            q[0].tag != 43 || v.words[1] !== 9'b1_xz01_0z1x) $fatal(1, "queue");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
void edit(const svOpenArrayHandle h) {
    item_t *v = svGetArrElemPtr1(h, 0);
    if (v && v->words[0][0].aval == 0x193 && v->words[0][0].bval == 0xc5 &&
        v->words[1][0].aval == 0x1aa && !v->words[1][0].bval && v->data[2][0] == 1) {
        v->words[0][0].aval = 0xa5;
        v->words[0][0].bval = 0x104;
        v->tag++;
        v->data[2][0] = 5;
    }
}"#;
        run_dpi(sv, c, true).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn dpi_open_arrays_copy_floating_record_fields_at_their_declared_precision() {
        let sv = r#"module top;
    typedef struct { real x; shortreal y; int n; } item_t;
    item_t values[];
    item_t queue[$];
    item_t tmp;
    import "DPI-C" context function void edit(inout item_t data[]);
    initial begin
        values = new[2];
        values[0].x = 1.5;
        values[1].y = -2.25;
        values[1].n = 3;
        edit(values);
        if (values[0].x != 2.5 || values[1].y != -1.25 || values[1].n != 6)
            $fatal(1, "dynamic array");
        tmp.x = 1.5;
        tmp.y = -2.25;
        tmp.n = 3;
        queue.push_back(tmp);
        queue.push_back(tmp);
        edit(queue);
        tmp = queue.pop_back();
        if (queue[0].x != 2.5 || tmp.x != 1.5 || tmp.y != -1.25 || tmp.n != 6)
            $fatal(1, "queue");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
void edit(const svOpenArrayHandle h) {
    item_t *v = svGetArrayPtr(h);
    if (v && svSize(h, 1) == 2 && v[0].x == 1.5 && v[1].y == -2.25f && v[1].n == 3) {
        v[0].x += 1.0;
        v[1].y += 1.0f;
        v[1].n *= 2;
    }
}"#;
        for four_state in [false, true] {
            run_dpi(sv, c, four_state).unwrap();
        }
    }

    #[cfg(unix)]
    #[test]
    fn dpi_context_queue_of_mixed_structs() {
        let sv = r#"module top;
    typedef struct { string label; logic [70:0] word; int n; logic flag; } mixed_t;
    mixed_t items[$];
    mixed_t tmp;
    import "DPI-C" context function void edit(inout mixed_t v[]);
    initial begin
        tmp.label = "start";
        tmp.word = 71'h12_x000_0000_0000_0001;
        tmp.n = -9;
        tmp.flag = 1'bz;
        items.push_back(tmp);
        edit(items);
        tmp = items[0];
        if (tmp.label != "done" || tmp.n != 7 || tmp.flag !== 1'bx ||
            tmp.word !== 71'h13_x000_0000_0000_0001) $fatal(1,"queue copyback");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
#include <string.h>
void edit(const svOpenArrayHandle data) {
    mixed_t *v = svGetArrElemPtr1(data,0);
    if (v && !strcmp(v->label,"start") && v->n == -9 && v->flag == sv_z &&
        v->word[1].bval == 0xf0000000 && v->word[2].aval == 0x12) {
        v->label = "done";
        v->n = 7;
        v->word[2].aval++;
        v->flag = sv_x;
    }
}"#;
        run_dpi(sv, c, true).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn dpi_scope_switch_reaches_export_in_each_generate_iteration() {
        let sv = r#"module Lane #(parameter int N=1);
    for (genvar i=0; i<N; ++i) begin : g
        int total = i;
        function automatic int add(input int n);
            total += n;
            return total;
        endfunction
        export "DPI-C" function add;
    end
endmodule
module top;
    Lane a();
    Lane #(.N(2)) b();
    import "DPI-C" context function int visit(input string path, input int n);
    initial begin
        if (visit("top.b.g[1]", 40) != 41) $fatal(1, "genvar");
        if (visit("top.b.g[0]", 7) != 7) $fatal(1, "sibling iteration");
        if (visit("top.a.g[0]", 5) != 5) $fatal(1, "sibling module");
        if (visit("top.b.g[1]", 1) != 42) $fatal(1, "state");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
int visit(const char *path, int n) {
    svScope target = svGetScopeFromName(path);
    if (!target) return -1;
    svScope old = svSetScope(target);
    int result = add(n);
    svSetScope(old);
    return result;
}"#;
        for four_state in [false, true] {
            run_dpi(sv, c, four_state).unwrap();
        }
    }

    #[cfg(unix)]
    #[test]
    fn dpi_scope_switch_reaches_export_in_each_interface_instance() {
        let sv = r#"interface Channel;
    int total;
    task automatic accumulate(input int value, output int sum);
        #2;
        total += value;
        sum = total;
    endtask
    export "DPI-C" task accumulate;
endinterface
module top;
    Channel a(), b();
    import "DPI-C" context task visit(output int result);
    int result;
    initial begin
        visit(result);
        if (result != 42 || a.total != 42 || b.total != 3 || $time != 6)
            $fatal(1, "selected interface");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
int visit(int *result) {
    svScope a = svGetScopeFromName("top.a"), b = svGetScopeFromName("top.b");
    if (!a || !b) return 1;
    svScope saved = svSetScope(a);
    if (accumulate(40, result) || *result != 40) return 1;
    svSetScope(b);
    if (accumulate(3, result) || *result != 3) return 1;
    svSetScope(a);
    if (accumulate(2, result)) return 1;
    svSetScope(saved);
    return 0;
}"#;
        for four_state in [false, true] {
            run_dpi(sv, c, four_state).unwrap();
        }
    }

    #[cfg(unix)]
    #[test]
    fn dpi_scope_switch_selects_a_generated_member_of_a_nested_interface() {
        let sv = r#"interface Channel;
    for (genvar i=0; i<2; ++i) begin : lane
        int total = i;
        function automatic int add(input int n);
            total += n;
            return total;
        endfunction
        export "DPI-C" function add;
    end
endinterface
interface Bus;
    Channel data();
endinterface
module top;
    for (genvar j=0; j<2; ++j) begin : bank
        Bus bus();
    end
    import "DPI-C" context function int exercise();
    initial if (exercise() != 42) $fatal(1, "nested interface scope");
endmodule"#;
        let c = r#"#include "sv_dpi.h"
int exercise(void) {
    svScope a = svGetScopeFromName("top.bank[1].bus.data.lane[0]");
    svScope b = svGetScopeFromName("top.bank[0].bus.data.lane[1]");
    if (!a || !b || a == b) return -1;
    svScope saved = svSetScope(a);
    if (add(40) != 40 || svSetScope(b) != a || add(2) != 3) return -2;
    svSetScope(a);
    int result = add(2);
    svSetScope(saved);
    return result;
}"#;
        run_dpi(sv, c, true).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn dpi_generate_export_scope() {
        let sv = r#"module top;
    // Force the receiver and both lexical helpers to use a fresh prefix.
    int celox$each$invoke1, _celox$each$attach1;
    for (genvar i=0; i<2; ++i) begin : g
        function automatic int add(input int n); return n+i; endfunction
        export "DPI-C" function add;
        import "DPI-C" context function int check_scope();
        initial if (check_scope() != 10+i) $fatal(1, "generate export");
    end
endmodule"#;
        run_dpi(
            sv,
            r#"#include "sv_dpi.h"
int check_scope(void) {return add(10);}"#,
            false,
        )
        .unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn dpi_interface_export_scope() {
        let sv = r#"interface Agent;
    int value = 3;
    function automatic int add(input int n); return n+value; endfunction
    export "DPI-C" function add;
    import "DPI-C" context function int check_scope();
    initial if (check_scope() != 13) $fatal(1, "interface export");
endinterface
module top;
    Agent agent();
endmodule"#;
        run_dpi(
            sv,
            r#"#include "sv_dpi.h"
int check_scope(void) {return add(10);}"#,
            false,
        )
        .unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn dpi_disable_leaves_concurrent_callback_running() {
        let sv = r#"module top;
    task automatic delay(input int n); #n; endtask
    export "DPI-C" task delay;
    import "DPI-C" context task work(input int n);
    import "DPI-C" function int status();
    initial begin
        fork
            begin
                fork work(100); join_none
                #1; disable fork;
            end
            work(3);
        join
        #1;
        if (status() != 3 || $time != 4) $fatal(1,"wrong disable target");
        $finish;
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
static int observed;
int work(int n) {
    int disabled = delay(n);
    if (disabled && svIsDisabledState() && n == 100) observed |= 1;
    if (!disabled && !svIsDisabledState() && n == 3) observed |= 2;
    return disabled;
}
int status(void) {return observed;}"#;
        for four_state in [false, true] {
            run_dpi(sv, c, four_state).unwrap();
        }
    }

    #[cfg(unix)]
    #[test]
    fn dpi_inactive_generate_skips_local_types_and_linkage() {
        let sv = r#"module top;
    if (0) begin
        typedef bit [39:0] word_t;
        import "DPI-C" context function void update(word_t v);
    end else begin
        import "DPI-C" context function int update(input int n);
        initial if (update(4) != 5) $fatal(1, "inactive branch");
    end
endmodule"#;
        run_dpi(
            sv,
            r#"#include "sv_dpi.h"
int update(int n) { return n+1; }"#,
            false,
        )
        .unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn dpi_declarations_in_generated_children_require_a_live_instance() {
        let model = r#"#include "sv_dpi.h"
int sample_value(int x) { return x+1; }"#;
        for decl in [
            r#"import "DPI-C" context function shortint sample_value(input shortint x);"#,
            r#"import "DPI-C" function int sample_value(input int x);"#,
            r#"import "DPI-C" context task sample_value(input int x);"#,
        ] {
            let sv = format!(
                r#"module Leaf;
    {decl}
endmodule
module Wrapper; Leaf sub(); endmodule
module Gate #(parameter bit ENABLE = 1);
    if (ENABLE) begin: g Wrapper w(); end
endmodule
module top;
    Gate #(0) off_gate();
    import "DPI-C" context function int sample_value(input int x);
    initial if (sample_value(41) != 42) $fatal(1, "disabled");
endmodule"#
            );
            run_dpi(&sv, model, false).unwrap();
            let both = sv.replace(
                "Gate #(0) off_gate();",
                "Gate #(0) off_gate(); Gate #(1) on_gate();",
            );
            let error = run_dpi(&both, model, false).unwrap_err();
            assert!(error.contains("incompatible DPI-C signatures"), "{error}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn dpi_bare_generate_bodies_keep_implicit_scopes() {
        let sv = r#"module top;
    for (genvar i=0; i<2; ++i)
        import "DPI-C" context function void update(input bit [i:0] v);
    if (1) import "DPI-C" context function int query();
    case (1)
        1: import "DPI-C" context function int read_value();
    endcase
endmodule"#;
        run_dpi(
            sv,
            r#"#include "sv_dpi.h"
void update(const svBitVecVal *v) {}
int query(void) {return 1;}
int read_value(void) {return 2;}"#,
            false,
        )
        .unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn dpi_generate_checks_the_record_layout_of_each_active_iteration() {
        let sv = r#"module top;
    for (genvar i=0; i<2; ++i) begin : g
        if (i == 0) begin : enabled
            typedef struct { int lanes[i+1]; } payload_t;
            import "DPI-C" context function void edit(inout payload_t data);
            payload_t p;
            initial begin
                p.lanes[0] = 41;
                edit(p);
                if (p.lanes[0] != 42) $fatal(1, "record stride");
            end
        end
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
_Static_assert(sizeof(payload_t) == sizeof(int), "expected one lane");
void edit(payload_t *data) { data->lanes[0]++; }"#;
        run_dpi(sv, c, false).unwrap();
        let mismatch = sv.replace("i == 0", "i >= 0");
        let error = run_dpi(&mismatch, c, false).unwrap_err();
        assert!(
            error.contains("incompatible DPI-C callback layouts"),
            "{error}"
        );
    }

    #[cfg(unix)]
    #[test]
    fn dpi_generate_vector_helpers_follow_each_iteration_width() {
        let sv = r#"module top;
    for (genvar i=0; i<2; ++i) begin : g
        import "DPI-C" context function void edit(inout bit [32*i+7:0] data, input int index);
        bit [32*i+7:0] value;
        initial begin
            value = 1;
            edit(value, i);
            if (value != (i == 0 ? 40'h12 : 40'h12_00000001)) $fatal(1,"generate vector");
        end
    end
endmodule"#;
        run_dpi(
            sv,
            r#"#include "sv_dpi.h"
void edit(svBitVecVal *v, int index) { if (v[0] == 1) v[index] = 0x12; }"#,
            false,
        )
        .unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn dpi_generate_branch_follows_instance_parameters() {
        let sv = r#"module Child #(parameter int WIDTH = 0);
    if (WIDTH > 0) begin : enabled
        typedef bit [WIDTH-1:0] word_t;
        import "DPI-C" context function void update(inout word_t v);
        word_t value;
        initial begin
            value = 1;
            update(value);
            if (value != 40'h12_00000001) $fatal(1, "selected branch");
        end
    end else begin
        import "DPI-C" context function int update(int x);
    end
endmodule
module top;
    localparam int W = 40;
    Child #(.WIDTH(W)) child();
endmodule"#;
        run_dpi(
            sv,
            r#"#include "sv_dpi.h"
void update(svBitVecVal *v) { v[1] = 0x12; }"#,
            false,
        )
        .unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn dpi_generate_branch_follows_forwarded_type_parameters() {
        let sv = r#"module Child #(parameter type T = bit);
    if ($bits(T) > 4) begin : enabled
        import "DPI-C" context function void update(inout T value);
        T data;
        initial begin
            data = 1;
            update(data);
            if (data != 8'h81) $fatal(1, "forwarded type");
        end
    end else if ($bits(T) == 1) begin
        import "DPI-C" context function int update(int value);
    end
endmodule
module Parent #(parameter type U = bit);
    Child #(.T(U)) child();
endmodule
module top;
    Parent #(.U(bit [7:0])) wide();
    Parent #(.U(bit [1:0])) narrow();
endmodule"#;
        run_dpi(
            sv,
            r#"#include "sv_dpi.h"
void update(svBitVecVal *data) { data[0] |= 0x80; }"#,
            false,
        )
        .unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn dpi_generate_branch_follows_forwarded_parameters() {
        let sv = r#"module Child #(parameter int WIDTH = 0);
    if (WIDTH > 0) begin : enabled
        typedef bit [WIDTH-1:0] word_t;
        import "DPI-C" context function void update(inout word_t v);
        word_t value;
        initial begin
            value = 1;
            update(value);
            if (value != 40'h12_00000001) $fatal(1, "forwarded width");
        end
    end else begin
        import "DPI-C" context function int update(int x);
    end
endmodule
module Parent #(parameter int W = 0);
    Child #(.WIDTH(W)) child();
endmodule
package offsets;
    localparam int EXTRA = 1;
endpackage
module Wrapper #(parameter int N = 0);
    import offsets::*;
    if (N > 0) Parent #(N + EXTRA) parent();
endmodule
module top;
    Wrapper #(.N(39)) wrapper();
    Wrapper inactive();
endmodule"#;
        run_dpi(
            sv,
            r#"#include "sv_dpi.h"
void update(svBitVecVal *v) { v[1] = 0x12; }"#,
            false,
        )
        .unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn dpi_generated_local_type() {
        let sv = r#"module top;
    if (1) begin : g
        typedef bit [39:0] local_word;
        import "DPI-C" context function void update(inout local_word v);
        local_word data;
        initial begin
            data = 1;
            update(data);
            if (data != 40'hab_00000001) $fatal(1,"block typedef");
        end
    end
endmodule"#;
        run_dpi(
            sv,
            r#"#include "sv_dpi.h"
void update(svBitVecVal *v) {v[1]=0xab;}"#,
            false,
        )
        .unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn dpi_export_uses_its_declaring_hierarchy_after_scope_switch() {
        let sv = r#"module Data;
    int value;
endmodule
module Leaf;
    Data child();
    function automatic int increment(input int n);
        child.value += n;
        return child.value + top.bias;
    endfunction
    export "DPI-C" function increment;
endmodule
module top;
    int bias = 7;
    Leaf a();
    Leaf b();
    import "DPI-C" context function int visit();
    initial begin
        #1;
        if (visit() != 17 || a.child.value != 3 || b.child.value != 10)
            $fatal(1, "hierarchical callback");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
int visit(void) {
    if (!svGetScopeFromName("top.a.child") || svGetScopeFromName("top.missing")) return -1;
    svScope saved = svSetScope(svGetScopeFromName("top.a"));
    if (increment(3) != 10) return -1;
    svSetScope(svGetScopeFromName("top.b"));
    int result = increment(10);
    svSetScope(saved);
    return result;
}"#;
        for four_state in [false, true] {
            run_dpi(sv, c, four_state).unwrap();
        }
    }

    #[cfg(unix)]
    #[test]
    fn dpi_package_exports_both_a_type_and_an_imported_task() {
        let sv = r#"package bridge;
 typedef int number_t;
 import "DPI-C" context task plus_one(inout number_t x);
endpackage
module top;
 import bridge::*;
 import "DPI-C" context function int get(input number_t x);
 int n=3;
 initial begin
  plus_one(n);
  if (get(n)!=8) $fatal(1,"package task");
 end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
int plus_one(int *x) { ++*x; return 0; }
int get(int x) { return 2*x; }"#;
        for (imports, call) in [
            ("import bridge::*;", "plus_one(n);"),
            (
                "import bridge::number_t; import bridge::plus_one;",
                "plus_one(n);",
            ),
            ("import bridge::number_t;", "bridge::plus_one(n);"),
        ] {
            let sv = sv
                .replace("import bridge::*;", imports)
                .replace("plus_one(n);", call);
            run_dpi(&sv, c, false).unwrap();
        }
    }

    #[cfg(unix)]
    #[test]
    fn dpi_callback_record_uses_instance_size_for_copyback() {
        let sv = r#"module Child #(parameter int N = 2);
    typedef struct { int lanes[N]; } payload_t;
    import "DPI-C" context function void edit(inout payload_t data);
    payload_t p;
    initial begin
        p.lanes[0] = 41;
        edit(p);
        if (p.lanes[0] != 42) $fatal(1, "record stride");
    end
endmodule
module top;
    Child #(.N(1)) first();
    Child #(1) second();
endmodule"#;
        let c = r#"#include "sv_dpi.h"
_Static_assert(sizeof(payload_t) == sizeof(int), "expected one lane");
void edit(payload_t *data) { data->lanes[0]++; }"#;
        run_dpi(sv, c, false).unwrap();
        let mismatch = sv.replace("Child #(1)", "Child #(2)");
        let error = run_dpi(&mismatch, c, false).unwrap_err();
        assert!(
            error.contains("incompatible DPI-C callback layouts"),
            "{error}"
        );
    }

    #[cfg(unix)]
    #[test]
    fn dpi_callback_layout_follows_defparams_through_instance_arrays() {
        let sv = r#"module Leaf #(parameter int N = 1);
    typedef struct { int lanes[N]; } payload_t;
    import "DPI-C" context function void edit(inout payload_t data);
    payload_t p;
    initial begin
        p.lanes[2] = 41;
        edit(p);
        if (p.lanes[2] != 42) $fatal(1, "defparam layout");
    end
endmodule
module Mid;
    Leaf child();
    defparam child.N = 2;
endmodule
module top;
    localparam int SIZE = 3;
    Mid m[1:0]();
    defparam m[0].child.N = SIZE;
    defparam m[1].child.N = SIZE;
endmodule"#;
        let c = r#"#include "sv_dpi.h"
_Static_assert(sizeof(payload_t) == 3*sizeof(int), "expected three lanes");
void edit(payload_t *data) { data->lanes[2]++; }"#;
        run_dpi(sv, c, false).unwrap();
        // The other element retains the local defparam. Do not collapse
        // parents with equal parameters but different descendant overrides.
        let mismatch = sv.replace("defparam m[1].child.N = SIZE;", "");
        let error = run_dpi(&mismatch, c, false).unwrap_err();
        assert!(
            error.contains("incompatible DPI-C callback layouts"),
            "{error}"
        );
    }

    #[cfg(unix)]
    #[test]
    fn dpi_callback_in_a_generate_selected_by_an_imported_array() {
        let sv = r#"package sizes;
    typedef int sizes_t[2:1];
    localparam sizes_t S = '{8,40};
endpackage
module top;
    import sizes::*;
    if (1) begin: g
        localparam sizes_t V = '{S[2], sizes::S[1]};
        if (V[2] == 8) begin: matched
            typedef bit [V[1]-1:0] word_t;
            import "DPI-C" context function int check_word(input word_t value);
            export "DPI-C" function receive_word;
            function automatic int receive_word(input word_t value);
                return value == 40'h123456789a;
            endfunction
            initial begin
                if (!check_word(40'h123456789a)) $fatal(1, "width");
                $display("PASS");
            end
        end else begin: wrong
            initial $fatal(1, "wrong specialization");
        end
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
int check_word(const svBitVecVal *value) {
    return value[0] == 0x3456789a && (value[1] & 255) == 0x12
        && receive_word(value);
}"#;
        run_dpi(sv, c, true).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn dpi_callback_layout_uses_the_shadowing_generated_array() {
        let sv = r#"module top;
    localparam int S[2:1] = '{2,4};
    if (1) begin: g
        localparam int S[2:1] = '{8,40};
        Child #(.S(S)) u();
    end
endmodule
module Child #(parameter int S[2:1]='{1,2});
    typedef struct { int items[S[2]]; bit [S[1]-1:0] word; } item_t;
    import "DPI-C" context task invoke(input item_t v, output item_t result);
    export "DPI-C" task plus;
    task automatic plus(input item_t v, output item_t result);
        #1;
        result = v;
        result.items[7]++;
        result.word++;
    endtask
    item_t a,b;
    initial begin
        a.word = 40'h123456789a;
        a.items[7] = 7;
        invoke(a,b);
        if ($time != 1 || b.items[7] != 8 || b.word != 40'h123456789b) $fatal(1);
        $display("PASS");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
int invoke(const item_t *v, item_t *result) { return plus(v, result); }"#;
        let cast = sv.replace(
            "Child #(.S(S))",
            "typedef int row_t[0:1]; Child #(.S(row_t'(S)))",
        );
        run_dpi(&cast, c, true).unwrap();
        let bits = cast.replace("row_t'(S)", "row_t'({32'd8,32'd40})");
        run_dpi(&bits, c, true).unwrap();
        let narrow = cast.replace("row_t'(S)", "row_t'({4'd8,6'd40})");
        run_dpi(&narrow, c, true).unwrap();
        for value in ["{S}", "{S[2:2], S[1]}", "{row_t'{8,40}}"] {
            let array = cast.replace("row_t'(S)", &format!("row_t'({value})"));
            run_dpi(&array, c, true).unwrap();
        }
        let bytes = cast
            .replace(
                "localparam int S[2:1] = '{8,40}",
                "localparam byte S[2:1] = '{8,40}",
            )
            .replace("row_t'(S)", "row_t'({S})");
        run_dpi(&bytes, c, true).unwrap();
        run_dpi(sv, c, true).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn dpi_callback_widths_follow_array_parameters_through_generated_instances() {
        let sv = r#"module Child #(parameter int W[1:0] = '{2,4});
    import "DPI-C" context function void change(inout bit [W[0]-1:0] data, input int widths[]);
    bit [39:0] data;
    initial begin
        data = 3;
        change(data,W);
        if (data != 40'h56_00000003) $fatal(1,"callback width");
        $display("PASS");
    end
endmodule
module Bridge #(parameter int WIDTHS[5:4] = '{1,2});
    if (WIDTHS[5] == 8) begin: g
        Child #(.W(WIDTHS)) u();
    end
endmodule
package p;
    localparam int values[5:4] = '{8,40};
endpackage
module top;
    Bridge #(.WIDTHS(p::values)) b();
endmodule"#;
        let c = r#"#include "sv_dpi.h"
void change(svBitVecVal *data, const svOpenArrayHandle widths) {
    int *p = svGetArrayPtr(widths);
    if (p && p[0] == 40 && p[1] == 8 && svLeft(widths,1) == 1 && svRight(widths,1) == 0)
        data[1] = 0x56;
}"#;
        run_dpi(sv, c, true).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn dpi_callback_vector_uses_array_parameter_element_width() {
        let sv = r#"module top;
    localparam int WIDTHS[2] = '{8, 40};
    import "DPI-C" context function void edit(inout bit [WIDTHS[1]-1:0] data);
    bit [39:0] data;
    initial begin
        data = 1;
        edit(data);
        if (data != 40'h12_00000001) $fatal(1, "array parameter width");
    end
endmodule"#;
        run_dpi(
            sv,
            r#"#include "sv_dpi.h"
void edit(svBitVecVal *data) { data[1] = 0x12; }"#,
            false,
        )
        .unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn dpi_callback_arrays_use_local_enum_bounds() {
        let sv = r#"module top;
    typedef enum { N = 2 } size_t;
    import "DPI-C" context function int sum(input int data[N]);
    int values[N];
    initial begin
        values[0] = 11;
        values[1] = 31;
        if (sum(values) != 42) $fatal(1, "enum bound");
    end
endmodule"#;
        run_dpi(
            sv,
            r#"#include "sv_dpi.h"
int sum(const int *data) { return data[0] + data[1]; }"#,
            false,
        )
        .unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn dpi_tasks_in_the_compilation_unit_keep_their_declaring_scope() {
        let sv = r#"package numbers;
    typedef int number_t;
endpackage
import numbers::number_t;
import "DPI-C" context task inc(inout number_t n);
module top;
    int n = 40;
    initial begin
        inc(n);
        $unit::inc(n);
        if (n != 42) $fatal(1, "unit task copy-back");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
#include <string.h>
int inc(int *n) {
    svScope scope = svGetScope();
    if (!scope || scope != svGetScopeFromName("$unit") ||
        strcmp(svGetNameFromScope(scope), "$unit")) return 1;
    ++*n;
    return 0;
}"#;
        run_dpi(sv, c, false).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn dpi_registration_is_independent_across_compilation_units() {
        let dir = tempfile::tempdir().unwrap();
        let first = fixture(
            dir.path(),
            "first.sv",
            r#"import "DPI-C" context first_call = task advance(inout int n);
module First(output int result);
    initial begin result = 1; advance(result); end
endmodule"#,
        );
        let second = fixture(
            dir.path(),
            "second.sv",
            r#"import "DPI-C" context second_call = function int advance(input int n);
function automatic int plus_ten(input int n); return n + 10; endfunction
export "DPI-C" function plus_ten;
module Second(output int result);
    initial result = advance(30);
endmodule"#,
        );
        let top = fixture(
            dir.path(),
            "top.sv",
            r#"int other = 11;
module top;
    wire int a, b;
    First one(a);
    Second two(b);
    initial begin
        #1;
        if (a != 2 || b != 40 || $unit::other != 11) $fatal(1, "unit state");
    end
endmodule"#,
        );
        let mut options = fixture_options(vec![first, second, top], Mode::Simulation);
        options.native.push(fixture(
            dir.path(),
            "model.c",
            r#"#include "sv_dpi.h"
static svScope first, second;
static int valid(svScope *out, svScope other) {
    *out = svGetScope();
    return *out && *out != other && svGetScopeFromName(svGetNameFromScope(*out)) == *out;
}
int first_call(int *n) {
    if (!valid(&first, second)) return 1;
    ++*n;
    return 0;
}
int second_call(int n) {
    if (!valid(&second, first)) return -1;
    return plus_ten(n);
}"#,
        ));
        run(&options).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn dpi_export_in_the_compilation_unit_uses_local_constants() {
        let sv = r#"localparam int N = 2;
typedef int pair_t[N];
function automatic int sum(input pair_t data);
    return data[0] + data[1];
endfunction
export "DPI-C" function sum;
import "DPI-C" context function int exercise();
module top;
    initial if (exercise() != 42) $fatal(1, "unit callback");
endmodule"#;
        let c = r#"#include "sv_dpi.h"
int exercise(void) { int pair[2] = {10, 32}; return sum(pair); }"#;
        run_dpi(sv, c, true).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn dpi_callback_types_follow_compilation_unit_imports() {
        let sv = r#"package p;
    typedef int number_t;
endpackage
import p::*;
module top;
    import "DPI-C" context function int increment(input number_t value);
    initial if (increment(41) != 42) $fatal(1, "compilation unit import");
endmodule"#;
        run_dpi(
            sv,
            r#"#include "sv_dpi.h"
int increment(int value) { return value + 1; }"#,
            false,
        )
        .unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn dpi_callback_types_follow_package_imports_across_files() {
        let dir = tempfile::tempdir().unwrap();
        let package = fixture(
            dir.path(),
            "types.sv",
            r#"package types;
    parameter int W = 40;
    typedef logic [W-1:0] word_t;
    typedef int number_t;
endpackage"#,
        );
        let module = fixture(
            dir.path(),
            "top.sv",
            r#"module top;
    import types::*;
    import "DPI-C" context function types::number_t edit(inout types::word_t data);
    function automatic int add(input word_t data);
        return data[7:0] + 5;
    endfunction
    export "DPI-C" function add;
    word_t value;
    initial begin
        value = 40'hax_12345678;
        if (edit(value) != 125 || value !== 40'hax_12345679) $fatal(1, "package type");
    end
endmodule"#,
        );
        let mut options = fixture_options(vec![package, module], Mode::Simulation);
        options.four_state = true;
        options.native.push(fixture(
            dir.path(),
            "model.c",
            r#"#include "sv_dpi.h"
int edit(svLogicVecVal *value) {
    if (value[1].bval != 15) return -1;
    int n = add(value);
    ++value[0].aval;
    return n;
}"#,
        ));
        run(&options).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn dpi_wrappers_match_an_escaped_export_to_its_simple_name() {
        let sv = r#"module top;
    import "DPI-C" context function int invoke();
    export "DPI-C" function \sum ;
    export "DPI-C" function adjust;
    export "DPI-C" task \notify ;
    import "DPI-C" context task visit();
    int result;
    function automatic int sum(int x); return x + 2; endfunction
    function automatic int \adjust (int x); return x - 1; endfunction
    task automatic notify(input int x); result = x; endtask
    initial begin
        if (invoke() != 42) $fatal(1, "function lookup");
        visit();
        if (result != 101) $fatal(1, "task lookup");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
int invoke(void) { return adjust(sum(41)); }
int visit(void) { return notify(101); }"#;
        for four_state in [false, true] {
            run_dpi(sv, c, four_state).unwrap();
        }
    }

    #[cfg(unix)]
    #[test]
    fn dpi_wrappers_detect_duplicate_imports_before_rewriting() {
        let sv = r#"module top;
    import "DPI-C" function int read_value(input int x);
    import "DPI-C" context get = function int \read_value (input int y);
endmodule"#;
        let error = run_dpi(sv, "", false).unwrap_err();
        assert!(error.contains("duplicate DPI-C import"), "{error}");
    }

    #[cfg(unix)]
    #[test]
    fn dpi_wrappers_terminate_escaped_identifiers_before_punctuation() {
        let sv = r#"package \with ;
    import "DPI-C" context function int \begin (input int \handle , \v.2 );
    export "DPI-C" sum = function \end ;
    function automatic int \end (input int \int );
        return \int + 1;
    endfunction
endpackage
module top;
    initial begin
        if (\with ::\begin (40, 1) != 42) $fatal(1, "escaped identifiers");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
int begin(int a, int b) { return sum(a + b); }"#;
        run_dpi(sv, c, false).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn dpi_wrappers_avoid_names_in_user_declarations() {
        let sv = r#"module top;
    import "DPI-C" context c_request = function int \request (input int handle);
    import "DPI-C" context c_handle = function int handle(input int celox$scope);
    import "DPI-C" context c_pair = function int pair(input int, input int celox$arg0);
    export "DPI-C" inc = function celox$invoke;
    function automatic int celox$invoke(input int n); return n + 1; endfunction
    int _celox$scope = 77;
    initial begin
        if (request(40) != 41 || handle(41) != 42 || pair(30, 12) != 42)
            $fatal(1, "wrapper name collision");
        if (_celox$scope != 77) $fatal(1, "scope name collision");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
int c_request(int n) { return inc(n); }
int c_handle(int n) { return svGetScope() == svGetScopeFromName("top") ? inc(n) : -1; }
int c_pair(int a, int b) { return a + b; }"#;
        for four_state in [false, true] {
            run_dpi(sv, c, four_state).unwrap();
        }
    }

    #[cfg(unix)]
    #[test]
    fn dpi_export_adapter_preserves_parameters_in_argument_bounds() {
        let sv = r#"module top;
    localparam int handle = 8, result = 3, a0 = 2;
    import "DPI-C" context function int start();
    export "DPI-C" function sum;
    function automatic int sum(input bit [handle-1:0] v, input int items[a0:result]);
        return v + items[2] + items[3];
    endfunction
    initial if (start() != 42) $fatal(1, "callback bounds");
endmodule"#;
        let c = r#"#include "sv_dpi.h"
int start(void) {
    svBitVecVal v = 30;
    int items[2] = {5, 7};
    return sum(&v, items);
}"#;
        for four_state in [false, true] {
            run_dpi(sv, c, four_state).unwrap();
        }
    }

    #[cfg(unix)]
    #[test]
    fn dpi_private_runtime_avoids_user_linkage_names() {
        let sv = r#"module top;
    import "DPI-C" context celox_dpi_begin = function int start(input bit [7:0] data);
    import "DPI-C" context celox_dpi_set_import_0_0 = function int bump(input int x);
    export "DPI-C" celox_dpi_cleanup = function inc;
    function automatic int inc(input int x); return x + 1; endfunction
    int celox_dpi_0_register = 19;
    initial begin
        if (start(8'd40) != 41 || bump(41) != 42 || celox_dpi_0_register != 19)
            $fatal(1, "private helper collision");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
int celox_dpi_begin(const svBitVecVal *p) {
    return svGetScope() ? celox_dpi_cleanup(*p) : -1;
}
int celox_dpi_set_import_0_0(int x) { return x + 1; }"#;
        for four_state in [false, true] {
            run_dpi(sv, c, four_state).unwrap();
        }
    }

    #[cfg(unix)]
    #[test]
    fn dpi_generated_header_avoids_cpp_keywords_and_field_collisions() {
        let sv = r#"module top;
    typedef struct {
        int template;
        int \item-id ;
        int sv_x;
        int celox_dpi_field_0;
    } double;
    import "DPI-C" context function int sum(input double a, input double b);
    initial begin
        if (sum('{23,7,4,3}, '{5,0,0,0}) != 42) $fatal(1, "C++ fields");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
int sum(const celox_dpi_sum_0_t *a, const celox_dpi_sum_0_t *b) {
    return a->celox_dpi_field_0_ + a->celox_dpi_field_1 + a->celox_dpi_field_2 +
           a->celox_dpi_field_0 + b->celox_dpi_field_0_;
}"#;
        let dir = tempfile::tempdir().unwrap();
        let mut options =
            fixture_options(vec![fixture(dir.path(), "top.sv", sv)], Mode::Simulation);
        options.native.push(fixture(dir.path(), "model.cpp", c));
        run(&options).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn dpi_generated_header_keeps_renamed_nested_types_visible() {
        // The adapter reserves a0 for the first argument. Its fallback
        // typedef outer_child_t must remain visible after the int member.
        let sv = r#"module top;
    typedef struct { int x; } a0;
    typedef struct { int outer_child_t; a0 child; } outer;
    import "DPI-C" context function int sum(input outer a);
    initial begin
        outer arg;
        arg.outer_child_t = 23;
        arg.child.x = 19;
        if (sum(arg) != 42) $fatal(1, "nested typedef");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
int sum(const outer *a) {
    return a->celox_dpi_field_0 + a->child.x;
}"#;
        let dir = tempfile::tempdir().unwrap();
        let mut options =
            fixture_options(vec![fixture(dir.path(), "top.sv", sv)], Mode::Simulation);
        options.native.push(fixture(dir.path(), "model.cpp", c));
        run(&options).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn dpi_generated_header_distinguishes_same_named_package_records() {
        let sv = r#"package alpha;
    typedef struct { int item; } data_t;
    typedef struct { data_t nested; } body_t;
    import "DPI-C" context function void adjust_left(inout body_t a);
endpackage
package beta;
    typedef struct { byte tag; int count; } data_t;
    typedef struct { data_t nested; } body_t;
    import "DPI-C" context function void adjust_right(inout body_t b);
endpackage
module top;
    alpha::body_t a;
    beta::body_t b;
    initial begin
        a.nested.item = 1;
        b.nested.count = 5;
        b.nested.tag = 3;
        alpha::adjust_left(a);
        beta::adjust_right(b);
        if (a.nested.item != 2 || b.nested.count != 8) $fatal(1, "unrelated SV typedefs");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
void adjust_left(celox_dpi_adjust_left_0_t *a) { a->nested.item++; }
void adjust_right(celox_dpi_adjust_right_0_t *b) { b->nested.count += b->nested.tag; }"#;
        run_dpi(sv, c, false).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn dpi_generated_header_reserves_linkage_and_existing_typedefs() {
        let sv = r#"module top;
    typedef struct { int n; } step;
    typedef struct { int v; } celox_dpi_step_0_t;
    import "DPI-C" context step = function int f(input step one, input celox_dpi_step_0_t two);
    initial begin
        if (f('{40}, '{2}) != 42) $fatal(1, "alias");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
int step(const celox_dpi_step_0_t_ *a, const celox_dpi_step_0_t *b) {
    return a->n + b->v;
}"#;
        run_dpi(sv, c, false).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn dpi_public_names_do_not_alias_private_callback_locals() {
        let sv = r#"module top;
    import "DPI-C" context call = function int start(input int n);
    import "DPI-C" context result = function int finish(input int n);
    export "DPI-C" current = function bump;
    function automatic int bump(input int n);
        return finish(n + 3);
    endfunction
    initial begin
        if (start(38) != 42) $fatal(1,"linkage collision");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
int call(int n) { return current(n); }
int result(int n) { return n + 1; }"#;
        run_dpi(sv, c, false).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn dpi_private_names_avoid_nested_typedefs() {
        let sv = r#"module top;
    typedef struct { int n; } celox_dpi_local_dpi_scope;
    typedef struct { celox_dpi_local_dpi_scope inner; } outer_t;
    import "DPI-C" context dpi_scope = function int f(input outer_t v);
    outer_t p;
    initial begin
        p.inner.n = 41;
        if (f(p) != 42) $fatal(1,"collision with nested type");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
int dpi_scope(const outer_t *p) { return p->inner.n + 1; }"#;
        run_dpi(sv, c, false).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn dpi_record_type_can_match_the_array_helper_count() {
        let sv = r#"module top;
    typedef struct { int n; } count;
    import "DPI-C" context function int total(input count left, right);
    initial begin
        if (total('{38},'{4}) != 42) $fatal(1, "count type");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
int total(const count *a, const count *b) {
    return a->n + b->n;
}"#;
        run_dpi(sv, c, false).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn dpi_wrappers_name_escaped_record_types_once() {
        let sv = r#"module top;
    typedef struct { int n; } \strange::type ;
    import "DPI-C" context function int total(input \strange::type left, right);
    initial begin
        if (total('{41}, '{1}) != 42) $fatal(1, "record name");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
int total(const celox_dpi_total_0_t *left, const celox_dpi_total_0_t *right) {
    return left->n + right->n;
}"#;
        run_dpi(sv, c, false).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn dpi_callback_prototypes_distinguish_bare_names_and_visible_types() {
        let sv = r#"package types;
    typedef shortint count_t;
endpackage
module top;
    import types::*;
    import "DPI-C" context function int combine(input int a[2], b, count_t, c);
    import "DPI-C" task update(output int x, y, input flag);
    int words[2];
    initial begin
        int x, y;
        update(.flag(1'b1), .x(x), .y(y));
        words[1] = x;
        if (combine(words, y, 256, -215) != 741) $fatal(1, "implicit formals");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
int combine(const int *a, int b, short n, short c) { return a[1] + b + n + c; }
int update(int *x, int *y, svLogic flag) {
    *x = 300;
    *y = flag == sv_1 ? 400 : 0;
    return 0;
}"#;
        for four_state in [false, true] {
            run_dpi(sv, c, four_state).unwrap();
        }
    }

    #[cfg(unix)]
    #[test]
    fn dpi_context_arguments_inherit_the_same_anonymous_type() {
        let sv = r#"module top;
    import "DPI-C" context function int total(input struct { int n; byte bias; } item, other);
    initial begin
        if (total('{41, 0}, '{2, 1}) != 42) $fatal(1, "shared type");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
int total(const celox_dpi_total_0_t *item, const celox_dpi_total_0_t *other) {
    return item->n + other->bias;
}"#;
        run_dpi(sv, c, false).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn dpi_callbacks_keep_scalar_bit_values_canonical() {
        let sv = r#"module top;
    import "DPI-C" context function int check(input bit first, input bit signed second);
    export "DPI-C" function flip;
    function automatic bit flip(inout bit value);
        value = !value;
        return value;
    endfunction
    initial begin
        if (check(1, 1'b1) != 42) $fatal(1, "DPI scalar bit");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
int check(svBit first, svBit second) {
    svBit flag = 0;
    svBit result = flip(&flag);
    return first == 1 && second == 1 && flag == 1 && result == 1 ? 42 : 0;
}"#;
        for four_state in [false, true] {
            run_dpi(sv, c, four_state).unwrap();
        }
    }

    #[cfg(unix)]
    #[test]
    fn dpi_caller_info_survives_a_line_mapping_inside_an_exported_record() {
        let sv = r#"module top;
    import "DPI-C" context function int launch();
    import "DPI-C" context function int check_call(input int n);
    export "DPI-C" function drive;
    function automatic int drive(input struct {
        int n;
`line 87 "new.svh" 1
        byte bias;
    } item);
        return item.n + item.bias + check_call(89);
    endfunction
    initial begin
        if (launch() != 42) $fatal(1, "location");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
#include <string.h>
int launch(void) {
    celox_dpi_drive_0_t d = {40, 2};
    return drive(&d);
}
int check_call(int n) {
    const char *file = 0;
    int line = 0;
    if (!svGetCallerInfo(&file, &line) || !file) return 1;
    return strcmp(file, "new.svh") || line != n;
}"#;
        for four_state in [false, true] {
            run_dpi(sv, c, four_state).unwrap();
        }
    }

    #[cfg(unix)]
    #[test]
    fn dpi_outputs_preserve_the_condition_that_selected_the_call() {
        let sv = r#"module top;
    import "DPI-C" context function int change(output int target, input int value, input int result);
    int flag, value;
    bit [1:0] bits = 2'b10;
    initial begin
        flag = 2;
        value = flag && change(flag, 0, 1);
        if (value != 1 || flag != 0) $fatal(1, "and");
        value = flag || change(flag, 1, 0);
        if (value != 0 || flag != 1) $fatal(1, "or");
        value = flag ? change(flag, 0, 27) : 45;
        if (value != 27 || flag != 0) $fatal(1, "conditional");
        value = bits[flag ? 0 : change(flag, 1, 1)];
        if (value != 1 || flag != 1) $fatal(1, "conditional index");
        value = bits[flag && change(flag, 0, 1)];
        if (value != 1 || flag != 0) $fatal(1, "logical index");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
int change(int *target, int value, int result) {
    *target = value;
    return result;
}"#;
        for four_state in [false, true] {
            run_dpi(sv, c, four_state).unwrap();
        }
    }

    #[cfg(unix)]
    #[test]
    fn dpi_outputs_preserve_an_unknown_condition() {
        let sv = r#"module top;
    import "DPI-C" context function int choose(output logic target, input int value);
    logic flag;
    logic [3:0] value;
    initial begin
        flag = 1'bx;
        value = flag ? choose(flag, 12) : choose(flag, 15);
        if (value !== 4'b11xx || flag !== 1'b1) $fatal(1, "conditional");
        flag = 1'bx;
        value = flag && choose(flag, 1);
        if (value !== 4'b000x || flag !== 1'b1) $fatal(1, "and");
        flag = 1'bz;
        value = flag || choose(flag, 0);
        if (value !== 4'b000x || flag !== 1'b1) $fatal(1, "or");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
int choose(svLogic *target, int value) {
    *target = sv_1;
    return value;
}"#;
        run_dpi(sv, c, true).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn dpi_uvm_builtins_and_native_callbacks_share_a_scope() {
        let sv = r#"module top;
    import "DPI-C" context function int uvm_hdl_read(input string path, output logic [63:0] value);
    import "DPI-C" context function int other(input int a);
    int visible = 39;
    initial begin
        logic [63:0] value;
        if (!uvm_hdl_read("top.visible", value) || value != 39 || other(visible) != 42)
            $fatal(1, "mixed native and builtin");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
int other(int a) { return a+3; }"#;
        for four_state in [false, true] {
            run_dpi(sv, c, four_state).unwrap();
        }
    }

    #[cfg(unix)]
    #[test]
    fn dpi_uvm_package_exports_custom_functions() {
        let sv = r#"package uvm_pkg;
    import "DPI-C" context function int custom(input int a);
    function automatic int bias(input int a);
        return a + 3;
    endfunction
    export "DPI-C" function bias;
endpackage
module top;
    import uvm_pkg::*;
    initial begin
        if (custom(39) != 42) $fatal(1, "user export");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
int custom(int a) { return bias(a); }"#;
        for four_state in [false, true] {
            run_dpi(sv, c, four_state).unwrap();
        }
    }

    #[cfg(unix)]
    #[test]
    fn dpi_uvm_names_with_unrelated_signatures_use_native_code() {
        let sv = r#"module top;
    import "DPI-C" context function int uvm_hdl_read(input int data);
    import "DPI-C" context function int other(input int a);
    int visible = 39;
    initial begin
        logic [63:0] value;
        if (uvm_hdl_read(39) != 42 || other(visible) != 42)
            $fatal(1, "mixed native and builtin");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
int other(int a) { return a+3; }
int uvm_hdl_read(int data) { return data+3; }"#;
        for four_state in [false, true] {
            run_dpi(sv, c, four_state).unwrap();
        }
    }

    #[cfg(unix)]
    #[test]
    fn dpi_uvm_renamed_builtin_shares_scope_with_an_export() {
        let sv = r#"package uvm_pkg;
    typedef logic [63:0] uvm_hdl_data_t;
    import "DPI-C" context uvm_hdl_read = function int get_path(string path, inout uvm_hdl_data_t value);
    int total;
    export "DPI-C" function m__uvm_report_dpi;
    function void m__uvm_report_dpi(int severity, string id, string message, int verbosity, string filename, int line);
        if (severity==2 && id=="DPI" && message=="abc" && verbosity==2 && filename=="probe.sv") total += line;
    endfunction
endpackage
module top;
    import uvm_pkg::*;
    import "DPI-C" context function int report();
    int visible = 23;
    initial begin
        uvm_hdl_data_t data;
        if (!get_path("top.visible", data) || data != 23) $fatal(1, "read");
        if (report() != 7 || total != 29) $fatal(1, "export");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
int report(void) {
    svScope s=svGetScopeFromName("uvm_pkg");
    if (!s) return -1;
    svScope prev=svSetScope(s);
    m__uvm_report_dpi(2, "DPI", "abc", 2, "probe.sv", 29);
    svSetScope(prev);
    return 7;
}"#;
        for four_state in [false, true] {
            run_dpi(sv, c, four_state).unwrap();
        }
    }

    #[cfg(unix)]
    #[test]
    fn dpi_uvm_names_with_unrelated_types_use_native_code() {
        let sv = r#"module top;
    typedef int uvm_hdl_data_t;
    import "DPI-C" context function int uvm_hdl_read(input string name, output uvm_hdl_data_t data);
    initial begin
        uvm_hdl_data_t result;
        if (uvm_hdl_read("custom", result) != 17 || result != 42)
            $fatal(1, "user type");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
int uvm_hdl_read(const char *path, int *data) {
    *data = 42;
    return svGetScope() && path[0] == 'c' ? 17 : 0;
}"#;
        for four_state in [false, true] {
            run_dpi(sv, c, four_state).unwrap();
        }
    }

    #[cfg(unix)]
    #[test]
    fn dpi_callbacks_share_anonymous_enums() {
        let sv = r#"module top;
    import "DPI-C" context function enum int { FAIL = 7, PASS = 42 } step(input int n);
    localparam int IDLE = 7;
    function automatic int check(input enum int { IDLE = 17, BUSY = 25 } a, b);
        return a == IDLE && b == BUSY ? a + b : 7;
    endfunction
    export "DPI-C" function check;
    export "DPI-C" function again;
    function automatic int again(input enum int { IDLE = 41, BUSY } x);
        return x == BUSY && x.name() == "BUSY" ? x : 0;
    endfunction
    export "DPI-C" function ready;
    function automatic enum int { WAITING, READY = 25 } ready();
        return READY;
    endfunction
    initial if (step(17) != 42 || IDLE != 7) $fatal(1, "enum result");
endmodule"#;
        let c = r#"#include "sv_dpi.h"
int step(int n) { return again(check(n, ready())); }"#;
        for four_state in [false, true] {
            run_dpi(sv, c, four_state).unwrap();
        }
    }

    #[cfg(unix)]
    #[test]
    fn dpi_callback_defaults_use_the_formals_enum_scope() {
        let sv = r#"module top;
    localparam bit [7:0] Ready = 7;
    import "DPI-C" context function int choose(
        input enum int { Idle = 17, Ready = 42 } current = Ready,
        input int fallback = Idle + $bits(Ready) - 32,
        input string label_text = Ready.name()
    );
    initial begin
        if (choose() != 42 || Ready != 7) $fatal(1, "enum defaults");
        if (choose(,25) != 50) $fatal(1, "explicit argument");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
#include <string.h>
int choose(int current, int fallback, const char *label_text) {
    return strcmp(label_text, "Ready") ? 0 : current + fallback - 17;
}"#;
        for four_state in [false, true] {
            run_dpi(sv, c, four_state).unwrap();
        }
    }

    #[cfg(unix)]
    #[test]
    fn dpi_defaults_see_their_formal_enum_members() {
        let sv = r#"module top;
    parameter int P = 40;
    localparam int VALUE = 6;
    typedef int base_t;
    import "DPI-C" context function int sample(input enum base_t { VALUE = P + 2 } x = VALUE);
    import "DPI-C" function int plain(input enum int { VALUE = 17, EXTRA = 25 } x = VALUE, y = EXTRA);
    import "DPI-C" context task read_value(input enum int { VALUE = 41, NEXT } x = NEXT, output int r);
    export "DPI-C" function identity;
    function automatic int identity(input enum int { VALUE = 42 } x = VALUE);
        return x == VALUE ? x : 0;
    endfunction
    initial begin
        int r;
        read_value(.r(r));
        if (r != 42 || sample() != 42 || plain() != 42 || identity() != 42 || VALUE != 6)
            $fatal(1, "formal enum scope");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
int sample(int x) { return x; }
int plain(int x, int y) { return x + y; }
int read_value(int x, int *r) { *r = x; return 0; }"#;
        for four_state in [false, true] {
            run_dpi(sv, c, four_state).unwrap();
        }
    }

    #[cfg(unix)]
    #[test]
    fn dpi_callbacks_share_anonymous_record_formals() {
        let sv = r#"module top;
    import "DPI-C" context function int start(input struct { int x; byte tag; } data);
    function automatic int total(input struct {
        int n;
        byte bias;
    }item, other);
        return item.n + other.bias;
    endfunction
    export "DPI-C" sum = function total;
    initial begin
        if (start('{40, 2}) != 42) $fatal(1, "anonymous records");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
int start(const celox_dpi_start_0_t *data) {
    celox_dpi_sum_0_t left = {data->x, 0};
    celox_dpi_sum_0_t right = {0, data->tag};
    return sum(&left, &right);
}"#;
        for four_state in [false, true] {
            run_dpi(sv, c, four_state).unwrap();
        }
    }

    #[cfg(unix)]
    #[test]
    fn dpi_exported_task_copies_back_an_anonymous_record() {
        let sv = r#"module top;
    import "DPI-C" context task start(output int result);
    export "DPI-C" task add;
    task automatic add(inout struct { int n; byte bias; } item);
        #1;
        item.n += item.bias;
    endtask
    initial begin
        int result;
        start(result);
        if ($time != 1 || result != 42) $fatal(1, "record copyback");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
int start(int *result) {
    celox_dpi_add_0_t item = {41, 1};
    if (add(&item)) return 1;
    *result = item.n;
    return 0;
}"#;
        run_dpi(sv, c, false).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn dpi_input_evaluates_a_checked_receiver_once() {
        let sv = r#"module top;
    typedef union tagged packed { void Empty; logic [7:0] Full; } variant_t;
    typedef struct { variant_t u; logic [78:0] neighbor; } item_t;
    typedef struct { item_t items[2]; } packet_t;
    packet_t q[$], selector[$], blank;
    int calls, rows;
    function automatic int choose();
        calls++;
        return 1;
    endfunction
    function automatic int row();
        return rows++;
    endfunction
    import "DPI-C" context function int read_byte(input logic [7:0] b);
    initial begin
        q.push_back(blank);
        q.push_back(blank);
        q[0].items[0].u = tagged Empty;
        q[0].items[1].u = tagged Full 31;
        q[1].items[1].u = tagged Full 57;
        if (q.size() == 0 && read_byte(q.pop_front().items[0].u.Full))
            $fatal(1, "short-circuited argument evaluated");
        if (read_byte(q[row()].items[choose()].u.Full) != 31 || rows != 1 || calls != 1)
            $fatal(1, "wrong row or index count");
        selector.push_back(blank);
        selector[0].items[0].u = tagged Full 1;
        if (read_byte(q.pop_front().items[selector.pop_front().items[0].u.Full].u.Full) != 31 ||
            q.size() != 1 || selector.size() != 0)
            $fatal(1, "queue consumed more than once");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
int read_byte(const svLogicVecVal *v) { return v->aval & 255; }"#;
        for four_state in [false, true] {
            run_dpi(sv, c, four_state).unwrap();
        }
    }

    #[cfg(unix)]
    #[test]
    fn dpi_record_arrays_keep_c_padding_and_numeric_index_order() {
        let sv = r#"module top;
    typedef struct { byte tag; int value; byte kind; } item_t;
    typedef struct { item_t items[5:4]; byte tail; } batch_t;
    import "DPI-C" context function void edit(inout batch_t b);
    batch_t b;
    initial begin
        b.items[5].tag = 7;
        b.items[4].value = 11;
        b.items[5].kind = 15;
        b.tail = 3;
        edit(b);
        if (b.items[5].tag != 9 || b.items[4].value != 14 ||
            b.items[4].kind != 15 || b.tail != 4)
            $fatal(1, "record stride");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
void edit(batch_t *b) {
    if (b->items[1].tag != 7 || b->items[0].value != 11) return;
    b->items[1].tag += 2;
    b->items[0].value += b->tail;
    b->items[0].kind = b->items[1].kind;
    ++b->tail;
}"#;
        for four_state in [false, true] {
            run_dpi(sv, c, four_state).unwrap();
        }
    }

    #[cfg(unix)]
    #[test]
    fn dpi_record_arrays_preserve_both_logic_planes() {
        let sv = r#"module top;
    typedef struct { logic [4:0] tag; logic [36:0] n; } item_t;
    typedef struct { item_t items[2:1]; logic tail; } batch_t;
    import "DPI-C" context function void edit(inout batch_t b);
    batch_t b;
    initial begin
        b.items[2].tag = 5'b1xz01;
        b.items[2].n = 37'h1_1234_5678;
        b.items[1].n = 'z;
        b.tail = 1'bx;
        edit(b);
        if (b.items[2].tag !== 5'b1xz01 || b.items[2].n !== 37'h1_1234_5678 ||
            b.items[1].n !== {5'b0xx01, 32'd42} || b.tail !== 1'bx)
            $fatal(1, "record planes");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
void edit(batch_t *b) {
    if ((b->items[1].tag[0].bval & 31) != 12 || (b->items[0].n[1].bval & 31) != 31) return;
    b->items[0].n[0] = (svLogicVecVal){42, 0};
    b->items[0].n[1] = (svLogicVecVal){13, 12};
}"#;
        run_dpi(sv, c, true).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn dpi_copies_strings_with_each_enclosing_record_stride() {
        let sv = r#"module top;
    typedef struct { byte n; string s; byte k; } cell_t;
    typedef struct { string who; cell_t col[-1:0]; } row_t;
    typedef struct { real gain; row_t rows[5:4]; int id; } data_t;
    data_t val;
    import "DPI-C" context function void modify(inout data_t p);
    initial begin
        val.gain = 1.25;
        val.rows[5].col[-1].s = "first";
        val.rows[4].col[0].s = "second";
        val.rows[4].who = "who";
        val.rows[5].col[0].n = 11;
        val.rows[4].col[-1].k = 17;
        modify(val);
        if (val.gain != 1.25 || val.rows[5].col[0].n != 11 ||
            val.rows[4].col[-1].k != 17 || val.id != 42 ||
            val.rows[5].col[0].s != "who" || val.rows[4].col[0].s != "done")
            $fatal(1,"nested strings");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
#include <string.h>
void modify(data_t *v) {
    if (!strcmp(v->rows[1].col[0].s, "first") &&
        !strcmp(v->rows[0].col[1].s, "second")) v->id = 42;
    v->rows[1].col[1].s = v->rows[0].who;
    v->rows[0].col[1].s = "done";
}"#;
        for four_state in [false, true] {
            run_dpi(sv, c, four_state).unwrap();
        }
    }

    #[cfg(unix)]
    #[test]
    fn dpi_nested_arrays_use_each_record_and_field_stride() {
        let sv = r#"module top;
    typedef struct { byte mark; int lanes[5:4]; byte flags[2]; } item_t;
    typedef struct { item_t items[2][7:6]; int code; } batch_t;
    import "DPI-C" context function void edit(inout batch_t b);
    batch_t b;
    initial begin
        b.items[1][7].lanes[4] = 40;
        b.items[0][6].flags[1] = 2;
        b.code = 3;
        edit(b);
        if (b.items[1][7].lanes[4] != 42 || b.items[1][7].lanes[5] != 0 ||
            b.items[0][6].flags[1] != 2 || b.code != 5) $fatal(1, "strides");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
void edit(batch_t *b) {
    b->items[1][1].lanes[0] += b->items[0][0].flags[1];
    b->code += 2;
}"#;
        for four_state in [false, true] {
            run_dpi(sv, c, four_state).unwrap();
        }
    }

    #[cfg(unix)]
    #[test]
    fn dpi_selects_a_real_row_through_two_arrays_of_records() {
        let sv = r#"module top;
    typedef struct { shortreal y; real coeff[-1:2][7:5]; byte id; } item_t;
    typedef struct { real sentinel[8]; item_t items[5:4]; int tail; } batch_t;
    batch_t q[$], empty;
    int calls, idx = 4;
    function automatic int pos();
        calls++;
        return idx;
    endfunction
    task automatic scale(inout shortreal y);
        y *= -0.5;
    endtask
    import "DPI-C" context function void adjust(inout real row[]);
    initial begin
        q.push_back(empty);
        q[0].sentinel[0] = 77.5;
        q[0].items[4].id = 7;
        q[0].items[4].y = 3.5;
        q[0].items[4].coeff[2][7] = 1.25;
        q[0].items[4].coeff[2][6] = 0.75;
        q[0].items[4].coeff[2][5] = 0.125;
        q[0].items[5].coeff[2][7] = 42.5;
        scale(q[0].items[idx].y);
        adjust(q[0].items[pos()].coeff[2]);
        idx = 90;
        adjust(q[0].items[pos()].coeff[2]);
        if (calls != 2 || q[0].items[4].coeff[2][7] != 1.5 ||
            q[0].items[4].coeff[2][6] != -0.5 || q[0].items[4].coeff[2][5] != 0.125 ||
            q[0].items[5].coeff[2][7] != 42.5 || q[0].items[4].id != 7 ||
            q[0].sentinel[0] != 77.5 || q[0].items[4].y != -1.75)
            $fatal(1, "nested row or sibling");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
void adjust(const svOpenArrayHandle h) {
    if (svLeft(h, 1) != 7 || svRight(h, 1) != 5) return;
    double *data = svGetArrayPtr(h);
    if (data) {
        data[2] += 0.25;
        data[1] -= 1.25;
    }
}"#;
        for four_state in [false, true] {
            run_dpi(sv, c, four_state).unwrap();
        }
    }

    #[cfg(unix)]
    #[test]
    fn dpi_callbacks_preserve_strings_in_repeated_records() {
        let sv = r#"module top;
    typedef struct { int num; string name; string words[5:4]; byte code; } row_t;
    typedef struct { byte tag; row_t rows[9:8]; int count; } packet_t;
    packet_t q[$], before_copy[$], blank;
    import "DPI-C" context task update(inout packet_t data[], input string end_word);
    export "DPI-C" task pause_here;
    task automatic pause_here();
        q.delete();
        #2;
    endtask
    initial begin
        q.push_back(blank);
        q.push_back(blank);
        q[1].count = 3;
        q[1].rows[9].num = 41;
        q[1].rows[9].name = "right";
        q[1].rows[9].words[4] = "low";
        q[1].rows[8].words[5] = "high";
        q[1].rows[8].code = 19;
        before_copy = q;
        update(q, "edited");
        if ($time != 2 || q.size() != 2 || q[1].count != 4 ||
            q[0].rows[8].words[4] != "right" || q[1].rows[9].num != 42 ||
            q[1].rows[8].code != 19 || q[1].rows[8].words[5] != "edited" ||
            q[1].rows[9].name != "low" || before_copy[1].rows[9].name != "right")
            $fatal(1, "wrong row or field after callback");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
#include <string.h>
int update(const svOpenArrayHandle data, const char *end_word) {
    packet_t *a = svGetArrElemPtr1(data, 0);
    packet_t *b = svGetArrElemPtr1(data, 1);
    if (!a || !b || pause_here()) return 1;
    if (b->rows[1].num != 41 || b->rows[0].code != 19 ||
        strcmp(b->rows[1].name, "right") || strcmp(b->rows[1].words[0], "low") ||
        strcmp(b->rows[0].words[1], "high")) return 1;
    a->rows[0].words[0] = b->rows[1].name;
    b->rows[1].name = b->rows[1].words[0];
    b->rows[0].words[1] = end_word;
    b->rows[1].num++;
    b->count++;
    return 0;
}"#;
        for four_state in [false, true] {
            run_dpi(sv, c, four_state).unwrap();
        }
    }

    #[cfg(unix)]
    #[test]
    fn dpi_timed_record_captures_the_property_owner_and_index() {
        let sv = r#"module top;
    typedef struct { int n; real gain; string label; logic [4:0] bits; } item_t;
    class Holder;
        item_t fields[3:2];
        int adjacent;
    endclass
    Holder a, b, bank[2];
    int which, handles;
    int selected, indices;
    function automatic int slot();
        indices++;
        return selected;
    endfunction
    function automatic int owner();
        handles++;
        return which;
    endfunction
    import "DPI-C" context task edit(inout item_t value);
    export "DPI-C" task change;
    task automatic change();
        #1;
        which = 1;
        selected = 3;
        a.adjacent++;
    endtask
    initial begin
        a = new;
        b = new;
        bank[0] = a;
        bank[1] = b;
        selected = 2;
        a.fields[2].n = 12;
        a.fields[2].gain = 2.75;
        a.fields[2].label = "source";
        a.fields[2].bits = 5'b1xz01;
        b.fields[3].n = 101;
        a.adjacent = 20;
        edit(bank[owner()].fields[slot()]);
        if ($time != 1 || a.adjacent != 21 || handles != 1 || indices != 1 ||
            a.fields[2].n != 19 || b.fields[3].n != 101 ||
            a.fields[2].gain != -3.5 || a.fields[2].label != "written" ||
            a.fields[2].bits !== 5'b0zx11)
            $fatal(1, "record copy or receiver changed during callback");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
#include <string.h>
int edit(item_t *value) {
    if (value->n != 12 || value->gain != 2.75 || !value->label ||
        strcmp(value->label, "source") || value->bits[0].aval != 25 ||
        value->bits[0].bval != 12) return 0;
    if (change()) return 1;
    value->n = 19;
    value->gain = -3.5;
    value->label = "written";
    value->bits[0].aval = 7;
    value->bits[0].bval = 12;
    return 0;
}"#;
        run_dpi(sv, c, true).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn dpi_timed_record_captures_the_property_owner() {
        let sv = r#"module top;
    typedef struct { int n; real gain; string label; logic [4:0] bits; } item_t;
    class Holder;
        item_t item;
        int adjacent;
    endclass
    Holder a, b, bank[2];
    int which, handles;
    function automatic int owner();
        handles++;
        return which;
    endfunction
    import "DPI-C" context task edit(inout item_t value);
    export "DPI-C" task change;
    task automatic change();
        #1;
        which = 1;
        a.adjacent++;
    endtask
    initial begin
        a = new;
        b = new;
        bank[0] = a;
        bank[1] = b;
        a.item.n = 12;
        a.item.gain = 2.75;
        a.item.label = "source";
        a.item.bits = 5'b1xz01;
        b.item.n = 101;
        a.adjacent = 20;
        edit(bank[owner()].item);
        if ($time != 1 || a.adjacent != 21 || handles != 1 ||
            a.item.n != 19 || b.item.n != 101 ||
            a.item.gain != -3.5 || a.item.label != "written" ||
            a.item.bits !== 5'b0zx11)
            $fatal(1, "record copy or receiver changed during callback");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
#include <string.h>
int edit(item_t *value) {
    if (value->n != 12 || value->gain != 2.75 || !value->label ||
        strcmp(value->label, "source") || value->bits[0].aval != 25 ||
        value->bits[0].bval != 12) return 0;
    if (change()) return 1;
    value->n = 19;
    value->gain = -3.5;
    value->label = "written";
    value->bits[0].aval = 7;
    value->bits[0].bval = 12;
    return 0;
}"#;
        run_dpi(sv, c, true).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn dpi_timed_record_array_property_captures_its_owner_once() {
        let sv = r#"module top;
    typedef struct { int n; string text; logic [4:0] flag; } row_t;
    typedef struct { shortint head; row_t rows[5:4]; byte tail; } data_t;
    class Holder;
        data_t item;
    endclass
    Holder banks[2];
    int active;
    int owners;
    function automatic int item_owner();
        owners++;
        return active;
    endfunction
    import "DPI-C" context task edit(inout data_t x);
    export "DPI-C" task pause_here;
    task automatic pause_here(); active = 1; #1; endtask
    initial begin
        banks[0] = new;
        banks[1] = new;
        active = 0;
        banks[0].item.head = 12;
        banks[0].item.rows[5].text = "alpha";
        banks[0].item.rows[5].n = 31;
        banks[0].item.rows[5].flag = 5'b1x0z0;
        banks[0].item.rows[4].text = "beta";
        banks[0].item.rows[4].n = 7;
        banks[0].item.tail = 9;
        banks[1].item.rows[4].text = "other";
        edit(banks[item_owner()].item);
        if (owners != 1 || $time != 1 || banks[0].item.head != 18 || banks[0].item.tail != 9 ||
            banks[0].item.rows[5].n != 32 || banks[0].item.rows[4].n != 7 ||
            banks[0].item.rows[5].flag !== 5'b1x0z0 ||
            banks[0].item.rows[5].text != "beta" || banks[0].item.rows[4].text != "new" ||
            banks[1].item.rows[4].text != "other")
            $fatal(1, "record array copy-out");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
#include <string.h>
int edit(data_t *x) {
    if (pause_here()) return 1;
    if (x->head == 12 && !strcmp(x->rows[0].text, "beta")
        && !strcmp(x->rows[1].text, "alpha")) x->head = 18;
    x->rows[1].text = x->rows[0].text;
    x->rows[0].text = "new";
    x->rows[1].n++;
    return 0;
}"#;
        run_dpi(sv, c, true).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn dpi_timed_string_element_keeps_its_receiver_and_refreshes_neighbors() {
        let sv = r#"module top;
    typedef struct { int tag; string names[5:4]; } record_t;
    class Holder;
        record_t item;
    endclass
    Holder a, b, active;
    int index = 4;
    int calls;
    function automatic int select_name();
        calls++;
        return index;
    endfunction
    import "DPI-C" context task edit(inout string name);
    export "DPI-C" task change;
    task automatic change();
        #1;
        active = b;
        index = 5;
        a.item.names[5] = "changed";
    endtask
    initial begin
        a = new;
        b = new;
        active = a;
        a.item.tag = 42;
        a.item.names[4] = "initial";
        a.item.names[5] = "neighbor";
        b.item.names[5] = "other";
        edit(active.item.names[select_name()]);
        if ($time != 1 || calls != 1 || a.item.tag != 42 ||
            a.item.names[4] != "returned" || a.item.names[5] != "changed" ||
            b.item.names[5] != "other")
            $fatal(1, "wrong receiver, index or member during copy-out");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
#include <string.h>
int edit(const char **name) {
    if (!*name || strcmp(*name, "initial")) return 0;
    if (change()) return 1;
    *name = "returned";
    return 0;
}"#;
        for four_state in [false, true] {
            run_dpi(sv, c, four_state).unwrap();
        }
    }

    #[cfg(unix)]
    #[test]
    fn dpi_record_property_has_a_handle_per_string_array_element() {
        let sv = r#"module top;
    typedef struct {
        byte id;
        string text;
        string names[5:4];
        logic [4:0] code;
    } item_t;
    class Holder;
        item_t item;
    endclass
    Holder h;
    import "DPI-C" context function void edit(inout item_t t);
    initial begin
        h = new;
        h.item.id = 5;
        h.item.text = "word";
        h.item.names[5] = "hi";
        h.item.names[4] = "lo";
        h.item.code = 5'b1xz01;
        edit(h.item);
        if (h.item.id != 6 || h.item.text != "hi" ||
            h.item.names[4] != "word" || h.item.names[5] != "new" ||
            h.item.code !== 5'b1xz01)
            $fatal(1, "overlapping string array elements");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
#include <string.h>
void edit(item_t *t) {
    if (t->names[0] && t->names[1] &&
        !strcmp(t->names[0], "lo") && !strcmp(t->names[1], "hi")) t->id++;
    t->names[0] = t->text;
    t->text = t->names[1];
    t->names[1] = "new";
}"#;
        run_dpi(sv, c, true).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn dpi_class_record_integral_arrays_keep_their_layout() {
        let sv = r#"module top;
    typedef struct { byte first; logic [8:0] flags[-1:0]; int data[5:4]; byte last; } packet_t;
    class Holder;
        packet_t item;
    endclass
    Holder h;
    import "DPI-C" context task edit(inout logic [8:0] flags[], inout int data[5:4]);
    export "DPI-C" task pause_here;
    task automatic pause_here();
        #1;
        h.item.last = 11;
    endtask
    initial begin
        h = new;
        h.item.first = 7;
        h.item.flags[-1] = 9'b1x00z0110;
        h.item.flags[0] = 9'd17;
        h.item.data[5] = -23;
        h.item.data[4] = 31;
        edit(h.item.flags, h.item.data);
        if ($time != 1 || h.item.first != 7 || h.item.last != 11 ||
            h.item.flags[-1] !== 9'b1x00z0110 || h.item.flags[0] !== 9'b1000x01z1 ||
            h.item.data[4] != 32 || h.item.data[5] != -23)
            $fatal(1, "class array fields");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
int edit(const svOpenArrayHandle flags, int *data) {
    svLogicVecVal word;
    if (svLeft(flags, 1) != -1 || svRight(flags, 1) != 0) return 1;
    svGetLogicArrElem1VecVal(&word, flags, -1);
    if (word.aval != 0x186 || word.bval != 0x90 || data[1] != -23) return 1;
    if (pause_here()) return 1;
    word.aval = 0x115;
    word.bval = 0x12;
    svPutLogicArrElem1VecVal(flags, &word, 0);
    data[0]++;
    return 0;
}"#;
        run_dpi(sv, c, true).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn dpi_class_record_slices_capture_the_owner_and_row() {
        let sv = r#"module top;
    typedef struct { int data[2][6:3]; logic [8:0] flags[-2:1]; int tail; } packet_t;
    class Holder;
        packet_t item;
    endclass
    Holder h, saved, other;
    int owner_calls, index_calls, start;
    function automatic Holder owner();
        owner_calls++;
        return h;
    endfunction
    function automatic int pos();
        index_calls++;
        return start;
    endfunction
    import "DPI-C" context task edit(inout int data[5:4], inout logic [8:0] flags[]);
    export "DPI-C" task switch_owner;
    task automatic switch_owner();
        #1;
        h.item.data[1][3] = 17;
        h.item.flags[1] = 9'd23;
        h.item.tail = 41;
        start = 0;
        h = other;
    endtask
    initial begin
        h = new;
        saved = h;
        other = new;
        other.item.data[1][4] = -11;
        start = 1;
        h.item.data[0][4] = 77;
        h.item.data[1][4] = 10;
        h.item.data[1][5] = -3;
        h.item.flags[-1] = 9'b1x00z0110;
        h.item.flags[0] = 9'd25;
        edit(owner().item.data[pos()][5:4], owner().item.flags[-1:0]);
        if ($time != 1 || owner_calls != 2 || index_calls != 1 ||
            saved.item.data[1][4] != 11 || saved.item.data[1][5] != -3 ||
            saved.item.data[1][3] != 17 || saved.item.tail != 41 || saved.item.data[0][4] != 77 ||
            saved.item.flags[-1] !== 9'b1x00z0110 || saved.item.flags[0] !== 9'b1000x01z1 ||
            saved.item.flags[1] !== 9'd23 || h.item.data[1][4] != -11)
            $fatal(1, "copy-out to array slices");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
int edit(int *data, const svOpenArrayHandle flags) {
    svLogicVecVal word;
    if (svLeft(flags, 1) != 0 || svRight(flags, 1) != 1) return 1;
    svGetLogicArrElem1VecVal(&word, flags, 0);
    if (word.aval != 0x186 || word.bval != 0x90 ||
        data[0] != 10 || data[1] != -3) return 1;
    if (switch_owner()) return 1;
    word.aval = 0x115;
    word.bval = 0x12;
    svPutLogicArrElem1VecVal(flags, &word, 1);
    ++data[0];
    return 0;
}"#;
        run_dpi(sv, c, true).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn dpi_timed_callback_updates_typed_fields_in_repeated_records() {
        let sv = r#"module top;
    typedef struct { int n; real x; logic v; shortreal y; } item_t;
    typedef struct { byte tag; item_t items[5:4]; int tail; } batch_t;
    import "DPI-C" context task start(inout batch_t b);
    export "DPI-C" task adjust;
    task automatic adjust(inout batch_t b);
        #3;
        b.items[5].y += 0.25;
        b.items[4].x += b.items[5].y;
        b.items[5].n += b.items[4].n;
        b.items[4].v = b.items[5].v;
    endtask
    batch_t value;
    int bad = 9;
    initial begin
        value.tag = 7;
        value.items[4].n = 40;
        value.items[4].x = 0.125;
        value.items[5].v = 1;
        value.items[5].y = -1.5;
        start(value);
        if (value.items[bad].x != 0.0 || value.items[bad].y != 0.0)
            $fatal(1, "invalid indices must read zero for both precisions");
        if ($time != 3 || value.tag != 7 || value.tail != 6 ||
            value.items[5].n != 42 || value.items[4].v !== 1 ||
            value.items[4].x != -1.0 || value.items[5].y != -1.25)
            $fatal(1, "mixed fields across a timed callback");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
int start(batch_t *b) {
    if (b->items[0].n != 40 || b->items[1].y != -1.5f) return 0;
    b->items[1].n = 2;
    if (adjust(b)) return 1;
    if (b->items[1].n == 42 && b->items[0].v == sv_1) b->tail = 6;
    b->items[0].x += 0.125;
    return 0;
}"#;
        for four_state in [false, true] {
            run_dpi(sv, c, four_state).unwrap();
        }
    }

    #[cfg(unix)]
    #[test]
    fn dpi_argument_width_uses_the_default_member_of_a_static_result() {
        let sv = r#"module top;
    typedef struct { int n = 7; } item_t;
    function item_t get_defaults();
    endfunction
    function automatic int width();
        item_t tmp = get_defaults();
        return tmp.n;
    endfunction
    localparam int N = width();
    import "DPI-C" function int examine(input bit [N-1:0] data);
    bit [N-1:0] word;
    initial begin
        word = '1;
        if (examine(word) != 127) $fatal(1, "default result");
        $display("PASS");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
int examine(const svBitVecVal *data) { return data[0]; }"#;
        run_dpi(sv, c, true).unwrap();
        let direct = sv.replace("N = width();", "N = get_defaults().n;");
        run_dpi(&direct, c, true).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn dpi_open_array_selects_a_returned_record_member() {
        let sv = r#"module top;
    typedef struct { byte tag; int data[5:3]; } item_t;
    typedef item_t list_t[1:2];
    int calls, indices;
    function automatic list_t make();
        calls++;
        make[1].data[5] = 11;
        make[2].data[5] = -19;
        make[2].data[4] = 7;
        make[2].data[3] = 23;
    endfunction
    function automatic int which();
        indices++;
        return 2;
    endfunction
    import "DPI-C" function int check_member(input int data[]);
    initial begin
        calls = 0;
        indices = 0;
        if (!check_member(make()[which()].data)) $fatal(1, "member");
        if (calls != 1 || indices != 1) $fatal(1, "%0d %0d", calls, indices);
        $display("PASS");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
int check_member(const svOpenArrayHandle data) {
    if (svDimensions(data) != 1 || svLeft(data, 1) != 5 || svRight(data, 1) != 3) return 0;
    const int expected[] = {-19, 7, 23};
    for (int i = 0; i < 3; ++i) {
        const int *p = svGetArrElemPtr1(data, 5 - i);
        if (!p || *p != expected[i]) return 0;
    }
    return 1;
}"#;
        run_dpi(sv, c, true).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn dpi_open_array_reads_a_managed_record_method_result() {
        let sv = r#"module top;
    typedef struct { string name; int values[2:1]; } item_t;
    class Source;
        typedef item_t list_t[-2:-1];
        int calls;
        function automatic list_t make();
            list_t items;
            item_t entry;
            calls++;
            entry.name = "first";
            entry.values[2] = -17;
            entry.values[1] = 23;
            items[-2] = entry;
            return items;
        endfunction
    endclass
    import "DPI-C" function int check(input int values[]);
    initial begin
        Source obj;
        int i;
        obj = new();
        i = -2;
        #1;
        if (!check(obj.make()[i].values)) $fatal(1, "values");
        if (obj.calls != 1) $fatal(1, "calls=%0d", obj.calls);
        $display("PASS");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
int check(const svOpenArrayHandle values) {
    if (svDimensions(values) != 1 || svLeft(values, 1) != 2 || svRight(values, 1) != 1) return 0;
    const int *a = svGetArrElemPtr1(values, 2), *b = svGetArrElemPtr1(values, 1);
    return a && b && *a == -17 && *b == 23;
}"#;
        run_dpi(sv, c, true).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn dpi_open_array_reads_a_row_of_a_method_result() {
        let sv = r#"module top;
    typedef bit table_t[0:1];
    class Source;
        typedef int row_t[-2:-3];
        typedef row_t table_t[1:3];
        int calls;
        function automatic table_t make(input int n);
            calls++;
            make[2][-2] = n;
            make[2][-3] = n + 7;
        endfunction
    endclass
    import "DPI-C" function int check_row(input int d[]);
    initial begin
        Source obj;
        int i;
        i = 2;
        obj = new();
        if (!check_row(obj.make(-3)[i])) $fatal(1, "row");
        if (obj.calls != 1) $fatal(1, "calls=%0d", obj.calls);
        $display("PASS");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
int check_row(const svOpenArrayHandle d) {
    if (svDimensions(d) != 1 || svLeft(d, 1) != -2 || svRight(d, 1) != -3) return 0;
    const int *a = svGetArrElemPtr1(d, -2), *b = svGetArrElemPtr1(d, -3);
    return a && b && *a == -3 && *b == 4;
}"#;
        run_dpi(sv, c, true).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn dpi_reads_fixed_arrays_of_records_returned_by_value() {
        let sv = r#"module top;
    typedef struct { byte tag; int id; int values[3:2]; } item_t;
    typedef item_t items_t[5:4];
    import "DPI-C" context function int inspect(input item_t data[]);
    import "DPI-C" context function int inspect_one(input item_t item);
    import "DPI-C" function int inspect_id(input int id);
    int calls;
    function automatic items_t make(input int n);
        calls++;
        make[5].tag = -4;
        make[5].id = n;
        make[5].values[3] = 23;
        make[5].values[2] = 9;
        make[4].id = n + 1;
    endfunction
    class Producer;
        function automatic items_t build(input int n);
            return make(n);
        endfunction
    endclass
    initial begin
        Producer obj = new();
        if (!inspect(make(-17))) $fatal(1, "open array");
        if (!inspect_one(make(-17)[5])) $fatal(1, "element");
        if (!inspect_id(obj.build(-17)[5].id)) $fatal(1, "method");
        if (calls != 3) $fatal(1, "calls=%0d", calls);
        $display("PASS");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
int inspect_id(int id) { return id == -17; }
int inspect_one(const item_t *p) {
    return p && p->tag == -4 && p->id == -17 && p->values[1] == 23 && p->values[0] == 9;
}
int inspect(const svOpenArrayHandle data) {
    if (svDimensions(data) != 1 || svLeft(data, 1) != 5 || svRight(data, 1) != 4) return 0;
    const item_t *first = svGetArrElemPtr1(data, 5), *second = svGetArrElemPtr1(data, 4);
    return inspect_one(first) && second && second->id == -16;
}"#;
        run_dpi(sv, c, true).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn dpi_open_arrays_distinguish_rows_and_slices_of_array_results() {
        let sv = r#"module top;
    typedef int row_t[5:4];
    typedef row_t table_t[1:3];
    import "DPI-C" function int inspect(input int data[], input int left, right);
    typedef real samples_t[-2:1];
    function automatic samples_t samples();
        samples[-1] = -3.75;
    endfunction
    typedef chandle handles_t[2];
    function automatic handles_t handles();
        handles[0] = null;
    endfunction
    int calls;
    function automatic table_t make();
        calls++;
        make[2][5] = -3;
        make[2][4] = 4;
    endfunction
    initial begin
        int i;
        i = 2;
        if (!inspect(make()[i], 5, 4)) $fatal(1, "row");
        if (!inspect(make()[2][5:4], 0, 1)) $fatal(1, "slice");
        if (samples()[i - 3] != -3.75) $fatal(1, "real element");
        if (handles()[0] != null) $fatal(1, "handle element");
        if (calls != 2) $fatal(1, "calls=%0d", calls);
        $display("PASS");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
int inspect(const svOpenArrayHandle data, int left, int right) {
    if (svDimensions(data) != 1 || svLeft(data, 1) != left || svRight(data, 1) != right) return 0;
    const int *a = svGetArrElemPtr1(data, left), *b = svGetArrElemPtr1(data, right);
    return a && b && *a == -3 && *b == 4;
}"#;
        run_dpi(sv, c, true).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn dpi_array_fields_of_function_results_keep_their_bounds() {
        let sv = r#"module top;
    typedef struct { bit [6:0] first; int data[5:4]; byte last; } item_t;
    import "DPI-C" function int inspect(input int data[]);
    import "DPI-C" context function int inspect_item(input item_t v);
    typedef struct { int rows[1:2][5:4]; real values[2]; } table_t;
    int calls;
    function automatic table_t lookup();
        calls++;
        lookup.rows[1][5] = -3;
        lookup.rows[1][4] = 4;
        lookup.values[1] = -3.5;
    endfunction
    function automatic item_t make(input int n);
        calls++;
        make.first = 42;
        make.data[5] = n;
        make.data[4] = n + 7;
        make.last = -1;
    endfunction
    initial begin
        if (!inspect(make(-3).data)) $fatal(1, "open array");
        if (!inspect_item(make(4))) $fatal(1, "record");
        if (!inspect(lookup().rows[1])) $fatal(1, "row");
        if (lookup().values[1] != -3.5) $fatal(1, "real element");
        if (calls != 4) $fatal(1, "calls=%0d", calls);
        $display("PASS");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
int inspect(const svOpenArrayHandle data) {
    if (svDimensions(data) != 1 || svLeft(data, 1) != 5 || svRight(data, 1) != 4) return 0;
    const int *a = svGetArrElemPtr1(data, 5), *b = svGetArrElemPtr1(data, 4);
    return a && b && *a == -3 && *b == 4;
}
int inspect_item(const item_t *v) {
    return v->first[0] == 42 && v->data[1] == 4 && v->data[0] == 11 && v->last == -1;
}"#;
        run_dpi(sv, c, true).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn dpi_logic_vectors_distinguish_automatic_defaults_from_high_impedance() {
        let sv = r#"module top;
    typedef struct { int n; logic [63:0] data; } row_t;
    import "DPI-C" function int examine(input logic [63:0] data);
    function automatic row_t make(input bit drive_z);
        make.n = 1;
        if (drive_z) make.data = 'z;
    endfunction
    initial begin
        if (examine(make(1).data) != 1) $fatal(1, "explicit Z");
        if (examine(make(0).data) != 2) $fatal(1, "implicit X");
        $display("PASS");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
int examine(const svLogicVecVal *data) {
    if (data[0].bval != ~0u || data[1].bval != ~0u) return 0;
    if (data[0].aval == 0 && data[1].aval == 0) return 1;
    return data[0].aval == ~0u && data[1].aval == ~0u ? 2 : 0;
}"#;
        run_dpi(sv, c, true).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn dpi_copy_in_extends_the_actual_before_converting_to_the_formal() {
        let sv = r#"module top;
    import "DPI-C" pure function int scalar(input int a, input int unsigned b);
    import "DPI-C" function int area(input int a, input int unsigned b,
                                     input bit signed [31:0] c, input bit [31:0] d);
    bit [7:0] v;
    bit signed [3:0] s;
    function automatic bit signed [3:0] small_value();
        return s;
    endfunction
    wire [31:0] result = scalar(v[3:0], s);
    initial begin
        v = 8'hba;
        s = -6;
        #1;
        if (result != 1) $fatal(1, "scalar");
        if (!area(v[3:0], small_value(), 4'ha, 4'sha)) $fatal(1, "area");
        $display("PASS");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
int scalar(int a, unsigned int b) { return a == 10 && b == (unsigned int)-6; }
int area(int a, unsigned int b, const svBitVecVal *c, const svBitVecVal *d) {
    return scalar(a, b) && c[0] == 10 && d[0] == (unsigned int)-6;
}"#;
        run_dpi(sv, c, true).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn dpi_actuals_select_members_of_function_results_once() {
        let sv = r#"module top;
    typedef struct packed { bit [15:8] data; bit valid; } header_t;
    typedef struct { byte delta; header_t hdr; } item_t;
    typedef struct { int prefix; item_t item; bit tail; } result_t;
    import "DPI-C" function int examine(input int delta, input bit [3:0] upper);
    int calls;
    function automatic result_t make(input int n);
        calls++;
        make.prefix = -1;
        make.item.delta = n;
        make.item.hdr.data = 8'hbd;
        make.item.hdr.valid = 1;
        make.tail = 0;
    endfunction
    initial begin
        int ok;
        calls = 0;
        ok = examine(make(-7).item.delta, make(0).item.hdr.data[12+:4]);
        if (!ok || calls != 2) $fatal(1, "arguments %d calls %d", ok, calls);
        $display("PASS");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
int examine(int delta, const svBitVecVal *upper) {
    return delta == -7 && (upper[0] & 15) == 11;
}"#;
        run_dpi(sv, c, true).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn dpi_record_defaults_initialize_each_automatic_export_after_copy_in() {
        let sv = r#"module top;
    typedef struct { int n = 7; real weight = 1.25; logic [4:0] flags = 3; } item_t;
    import "DPI-C" context task round_trip(input item_t x, inout item_t y, output int ok);
    export "DPI-C" task produce;
    task automatic produce(output item_t z, input int delta);
        #1;
        z.n += delta;
        z.weight += 2.0;
    endtask
    item_t a,b;
    int ok;
    initial begin
        a = '{11,2.5,13};
        b = '{12,4.5,14};
        round_trip(a,b,ok);
        if (!ok || $time != 2 || b.n != 9 || b.weight != 3.25 || b.flags !== 3)
            $fatal(1,"record copy");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
int round_trip(const item_t *x, item_t *y, int *ok) {
    *ok = x->n == 11 && x->weight == 2.5 && y->n == 12 && y->weight == 4.5;
    if (produce(y, 1)) return 1;
    *ok &= y->n == 8 && y->weight == 3.25 && y->flags[0].aval == 3 && !y->flags[0].bval;
    return produce(y, 2);
}"#;
        for four_state in [false, true] {
            run_dpi(sv, c, four_state).unwrap();
        }
    }

    #[cfg(unix)]
    #[test]
    fn dpi_exported_tasks_keep_string_members_through_return() {
        let sv = r#"module top;
    typedef struct { byte length; string name; string words[2:1]; } item_t;
    typedef struct { shortint id; item_t items[2:1]; byte tail; } packet_t;
    import "DPI-C" context task run(output int result);
    export "DPI-C" task change;
    task automatic change(inout packet_t p);
        #2;
        p.items[2].words[1] = {p.items[1].name, "!"};
        p.items[1].name = p.items[2].words[2];
        p.items[2].length = p.items[2].words[1].len();
        p.tail++;
    endtask
    initial begin
        int result;
        run(result);
        if ($time != 2 || result != 42) $fatal(1, "exported record result %d", result);
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
#include <string.h>
int run(int *result) {
    packet_t p = {0};
    p.items[0].name = "saved";
    p.items[1].words[1] = "new";
    p.tail = 35;
    if (change(&p)) return 1;
    *result = strcmp(p.items[1].words[0], "saved!") || strcmp(p.items[0].name, "new")
        ? 0 : p.items[1].length + p.tail;
    return 0;
}"#;
        for four_state in [false, true] {
            run_dpi(sv, c, four_state).unwrap();
        }
    }

    #[cfg(unix)]
    #[test]
    fn dpi_exported_tasks_update_repeated_records_after_a_delay() {
        let sv = r#"module top;
    typedef struct { byte tag; int n; } item_t;
    typedef struct { item_t items[2:1]; byte tail; } batch_t;
    import "DPI-C" context task start(output int result);
    export "DPI-C" task add;
    task automatic add(inout batch_t b);
        #3;
        b.items[2].n += b.items[1].tag;
        b.tail = 7;
    endtask
    initial begin
        int result;
        start(result);
        if ($time != 3 || result != 42) $fatal(1, "timed callback");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
int start(int *result) {
    batch_t b = {0};
    b.items[0].tag = 2;
    b.items[1].n = 40;
    if (add(&b)) return 1;
    *result = b.tail == 7 ? b.items[1].n : 0;
    return 0;
}"#;
        run_dpi(sv, c, false).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn dpi_callbacks_marshal_nested_records_vectors_and_fixed_fields() {
        let sv = r#"module top;
    typedef struct { int x; byte tag; } nested_t;
    typedef struct { byte kind; nested_t item; bit [39:0] value; int lanes[2]; } payload_t;
    import "DPI-C" context function void edit(inout payload_t data);
    payload_t p;
    initial begin
        p.kind = 1;
        p.item.x = 2;
        p.item.tag = 3;
        p.value = 40'hab_12345678;
        p.lanes[0] = 4;
        p.lanes[1] = 5;
        edit(p);
        if (p.item.x != 12 || p.value != 40'hbb_12345678 || p.lanes[1] != 15)
            $fatal(1, "record copyback");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
void edit(payload_t *p) {
    if (p->kind != 1 || p->item.tag != 3 || p->value[1] != 0xab || p->lanes[0] != 4) return;
    p->item.x += 10;
    p->value[1] = 0xbb;
    p->lanes[1] += 10;
}"#;
        run_dpi(sv, c, false).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn dpi_callback_constant_functions_bind_before_and_after_parameters() {
        let sv = r#"package sizes;
    function automatic int base(); return 36; endfunction
endpackage
module top;
    import sizes::*;
    function automatic int extra(); return 4; endfunction
    localparam int W = base() + extra();
    function automatic int width(); return W; endfunction
    import "DPI-C" context function void update(inout bit [width()-1:0] data);
    bit [39:0] data;
    initial begin
        update(data);
        if (data != 40'hab_00000000) $fatal(1, "constant functions");
    end
endmodule"#;
        run_dpi(
            sv,
            r#"#include "sv_dpi.h"
void update(svBitVecVal *data) { data[1] = 0xab; }"#,
            false,
        )
        .unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn dpi_callback_bounds_use_required_instance_parameters() {
        let sv = r#"module Child #(parameter int W);
    import "DPI-C" context function int check_words(input bit [W-1:0] data);
    initial if (!check_words(40'h12_00000001)) $fatal(1, "required width");
endmodule
module Parent #(parameter int N);
    Child #(.W(N + 1)) child();
endmodule
module top;
    Parent #(39) parent();
endmodule"#;
        run_dpi(
            sv,
            r#"#include "sv_dpi.h"
int check_words(const svBitVecVal *data) {
    return data[0] == 1 && data[1] == 0x12;
}"#,
            false,
        )
        .unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn dpi_callback_linkage_checks_enum_arguments_and_results() {
        let sv = r#"package P;
    typedef enum int { A, B } code_t;
    typedef code_t alias_t;
    typedef enum int { C, D } other_t;
endpackage
module Child;
    import "DPI-C" context step = function int first(input P::code_t x);
    export "DPI-C" read_code = function read_first;
    function automatic P::code_t read_first(); return P::A; endfunction
endmodule
module top;
    Child u();
    import "DPI-C" context step = function int second(input P::alias_t y);
    export "DPI-C" read_code = function read_second;
    typedef P::alias_t result_t;
    function automatic result_t read_second(); return result_t'(1); endfunction
endmodule"#;
        let c = r#"#include "sv_dpi.h"
int step(int x) { return x; }"#;
        run_dpi(sv, c, false).unwrap();
        for (from, to, symbol) in [
            ("P::alias_t y", "P::other_t y", "step"),
            ("P::alias_t result_t", "P::other_t result_t", "read_code"),
        ] {
            let changed = sv.replace(from, to);
            let error = run_dpi(&changed, c, false).unwrap_err();
            assert!(error.contains(symbol) && error.contains("enum"), "{error}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn dpi_callback_linkage_uses_specialized_bounds() {
        let sv = r#"module A #(parameter int W = 8);
    import "DPI-C" context function void sink(input bit [W-1:0] a);
endmodule
module top;
    A #(.W(16)) child();
    import "DPI-C" context function void sink(input bit [15:0] b);
endmodule"#;
        let c = r#"#include "sv_dpi.h"
void sink(const svBitVecVal *data) {}"#;
        run_dpi(sv, c, false).unwrap();
        let mismatch = sv.replace("W = 8", "W = 16").replace(".W(16)", ".W(8)");
        let error = run_dpi(&mismatch, c, false).unwrap_err();
        assert!(
            error.contains("sink") && error.contains("packed bounds"),
            "{error}"
        );
    }

    #[cfg(unix)]
    #[test]
    fn dpi_callback_non_ansi_export_keeps_two_state_variable_type() {
        let sv = r#"module top;
    function automatic int read_byte;
        input [7:0] x;
        bit [8-1:0] x;
        return x;
    endfunction
    export "DPI-C" function read_byte;
    import "DPI-C" context function int probe();
    initial if (probe() != 123) $fatal(1, "non-ANSI formal");
endmodule"#;
        let c = r#"#include "sv_dpi.h"
extern int read_byte(const svBitVecVal *);
int probe(void) { svBitVecVal x = 123; return read_byte(&x); }"#;
        run_dpi(sv, c, false).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn dpi_callback_counts_words_per_typedef_element() {
        let sv = r#"module top;
    typedef bit [39:0] words_t [2];
    import "DPI-C" context function void edit(inout words_t data);
    words_t v;
    initial begin
        v[0] = 40'h33_12345678;
        v[1] = 40'h44_87654321;
        edit(v);
        if (v[0] != 40'h55_12345678 || v[1] != 40'h66_87654321) $fatal(1,"word count");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
void edit(svBitVecVal *v) {
    if (v[1] == 0x33 && v[3] == 0x44) { v[1] = 0x55; v[3] = 0x66; }
}"#;
        run_dpi(sv, c, false).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn dpi_linkage_distinguishes_legacy_and_c_specifiers() {
        let sv = r#"module top;
    import "DPI" context function int legacy(int a);
    import "DPI-C" context legacy = function int modern(int a);
endmodule"#;
        let error = run_dpi(sv, "", false).unwrap_err();
        assert!(error.contains("incompatible DPI-C signatures"), "{error}");
    }

    #[cfg(unix)]
    #[test]
    fn dpi_callback_linkage_checks_array_bounds_even_for_equal_c_prototypes() {
        for second in ["bit [0:7] x", "bit [15:0] x", "bit [7:0] x[2]"] {
            let sv = format!(
                r#"module A;
    import "DPI-C" context function void sink(input bit [7:0] a);
endmodule
module top;
    A child();
    import "DPI-C" context function void sink(input {second});
endmodule"#
            );
            let error = run_dpi(&sv, "", false).unwrap_err();
            assert!(error.contains("incompatible DPI-C signatures"), "{error}");
        }
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn dpi_export_takes_precedence_over_a_host_symbol() {
        let sv = r#"module top;
    export "DPI-C" getppid = function identity;
    function automatic int identity(); return -42; endfunction
    import "DPI-C" context function int get_identity();
    initial if (get_identity() != -42) $fatal(1, "host symbol selected");
endmodule"#;
        // The host's getppid has the same ABI and cannot return -42.
        let c = r#"#include "sv_dpi.h"
int get_identity(void) { return getppid(); }"#;
        run_dpi(sv, c, false).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn dpi_time_preserves_ticks_past_double_precision_across_a_callback() {
        let sv = r#"module top;
    timeunit 1ns / 1ps;
    import "DPI-C" context task check_time(output int ok);
    export "DPI-C" task advance_once;
    task automatic advance_once(); #506ps; endtask
    int ok;
    initial begin
        #9007199254740;
        #993ps;
        check_time(ok);
        if (!ok) $fatal(1, "lost a simulation tick");
    end
endmodule"#;
        // 2^53 + 1 cannot round-trip through a double. The second sample
        // is one tick below the next rounding boundary for the local unit.
        let c = r#"#include "sv_dpi.h"
#include <stddef.h>
#include <stdint.h>
static int at(uint64_t expected) {
    svTimeVal t = { .type = sv_sim_time };
    if (svGetTime(NULL, &t)) return 0;
    uint64_t absolute = ((uint64_t)t.high << 32) | t.low;
    if (svGetTime(svGetScope(), &t)) return 0;
    uint64_t local = ((uint64_t)t.high << 32) | t.low;
    return absolute == expected && local == UINT64_C(9007199254741);
}
int check_time(int *ok) {
    *ok = at(UINT64_C(9007199254740993));
    if (advance_once()) return 1;
    *ok &= at(UINT64_C(9007199254741499));
    return 0;
}"#;
        for four_state in [false, true] {
            run_dpi(sv, c, four_state).unwrap();
        }
    }

    #[cfg(unix)]
    #[test]
    fn context_dpi_functions_have_instance_scopes_time_and_user_data() {
        let sv = r#"timeunit 1ns / 1ps;
module Leaf #(parameter int ID = 0);
    int count;
    import "DPI-C" context function int visit(input string name, input int id);
    function automatic int add(input int x, output int value);
        count += x;
        value = count;
        return count + ID;
    endfunction
    export "DPI-C" c_add = function add;
    initial begin
        count = 0;
        #2.5;
        if (visit($sformatf("%m"), ID) != ID * 2) $fatal(1, "first visit %m");
        if (visit($sformatf("%m"), ID) != ID * 3) $fatal(1, "second visit %m");
        if (count != 2 * ID) $fatal(1, "wrong scope %m");
    end
endmodule
module top;
    Leaf #(3) a();
    Leaf #(7) b();
endmodule"#;
        let c = r#"#include "sv_dpi.h"
#include <string.h>
static int key;
static int counters[8];
int visit(const char *name, int id) {
    svScope scope = svGetScope();
    int32_t unit, precision;
    if (!scope || svGetScopeFromName(name) != scope ||
        strcmp(svGetNameFromScope(scope), name) || svGetScopeFromName("missing")) return -1;
    if (svGetTimeUnit(scope, &unit) || unit != -9 ||
        svGetTimePrecision(scope, &precision) || precision != -12 ||
        svGetTimeUnit(NULL, &unit) || unit != -12) return -2;
    svTimeVal t = { .type = sv_scaled_real_time };
    if (svGetTime(scope, &t) || t.real != 2.5) return -3;
    t.type = sv_sim_time;
    if (svGetTime(NULL, &t) || t.high || t.low != 2500) return -4;
    int *n = svGetUserData(scope, &key);
    if (!n) {
        n = &counters[id];
        if (svPutUserData(scope, &key, n)) return -5;
    }
    if (n != &counters[id] || svIsDisabledState()) return -6;
    int out;
    int result = c_add(id, &out);
    *n += id;
    return out == *n ? result : -7;
}"#;
        for four_state in [false, true] {
            run_dpi(sv, c, four_state).unwrap();
        }
    }

    #[cfg(unix)]
    #[test]
    fn dpi_callbacks_copy_strings_real_and_packed_words_across_nested_calls() {
        let sv = r#"package pkg;
    function automatic string describe(input string label, input real x, inout logic [39:0] v);
        if (x != 2.5 || v !== 40'hax_01234567) $fatal(1, "callback arguments");
        v = ~v;
        return {label, "!"};
    endfunction
    export "DPI-C" function describe;
endpackage
module top;
    import "DPI-C" context function string check(input string label, inout logic [39:0] v);
    logic [39:0] data;
    string result;
    initial begin
        data = 40'hax_01234567;
        result = check("ok", data);
        if (data !== 40'h5x_fedcba98 || result != "ok!") $fatal(1, "callback return");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
const char *check(const char *label, svLogicVecVal *v) {
    svScope saved = svSetScope(svGetScopeFromName("pkg"));
    const char *result = describe(label, 2.5, v);
    svSetScope(saved);
    return result;
}"#;
        run_dpi(sv, c, true).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn dpi_qualified_class_member_type_loads_its_package() {
        let sv = r#"package model;
    class Types;
        typedef bit [35:0] data_t;
    endclass
endpackage
module top;
    import "DPI-C" context function int read_word(input model::Types::data_t data);
    initial if (read_word(36'ha_0000_0005) != 15) $fatal(1, "class member type");
endmodule"#;
        let c = r#"#include "sv_dpi.h"
int read_word(const svBitVecVal *data) {
    return (int)data[0] + (int)(data[1] & 15);
}"#;
        run_dpi(sv, c, false).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn dpi_callbacks_keep_packed_dimensions_on_intermediate_typedefs() {
        let sv = r#"module top;
    typedef bit bit_t;
    typedef bit_t [31:0] word_t;
    typedef logic logic_t;
    typedef logic_t [39:0] data_t;
    import "DPI-C" context function int check(input word_t word, inout data_t data);
    data_t data;
    initial begin
        data = 40'hax_01234567;
        if (check(32'h12345678, data) != 1 || data !== 40'hax_fedcba98)
            $fatal(1, "packed typedef");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
int check(const svBitVecVal *word, svLogicVecVal *data) {
    data[0].aval = ~data[0].aval;
    return *word == 0x12345678 && data[1].bval == 0xf;
}"#;
        run_dpi(sv, c, true).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn dpi_packed_enum_arrays_use_vector_arguments() {
        let sv = r#"module top;
    typedef enum int { A = 1, B = 2 } e_t;
    typedef e_t [1:0] pair_t;
    typedef enum { C = 3, D = 4 } default_t;
    typedef default_t [1:0] default_pair_t;
    typedef enum logic { LOW = 0, HIGH = 1, UNKNOWN = 1'bx } state_t;
    typedef state_t [1:0] states_t;
    import "DPI-C" context function int check(inout pair_t pair, input default_pair_t other, input states_t states);
    pair_t pair;
    default_pair_t other;
    states_t states;
    initial begin
        pair = {A, B};
        other = {C, D};
        states = {UNKNOWN, HIGH};
        if (check(pair, other, states) != 1 || pair !== {B, A}) $fatal(1, "enum vectors");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
int check(svBitVecVal *pair, const svBitVecVal *other, const svLogicVecVal *states) {
    if (pair[0] != 2 || pair[1] != 1 || other[0] != 4 || other[1] != 3) return 0;
    pair[0] = 1;
    pair[1] = 2;
    return (states->aval & 3) == 3 && (states->bval & 3) == 2;
}"#;
        run_dpi(sv, c, true).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn nested_dpi_calls_preserve_outer_arguments_and_defaults() {
        let sv = r#"module top;
    import "DPI-C" context function int outer(input int x, input string name = "outer");
    import "DPI-C" context function int inner(input int x);
    function automatic int incr(input int x);
        return inner(x) + 1;
    endfunction
    export "DPI-C" function incr;
    initial if (outer(10) != 23) $fatal(1, "nested call");
endmodule"#;
        let c = r#"#include "sv_dpi.h"
#include <string.h>
int outer(int x, const char *name) {
    int result = incr(x);
    return strcmp(name, "outer") == 0 ? result + 2 : -1;
}
int inner(int x) { return x * 2; }"#;
        run_dpi(sv, c, false).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn dpi_callbacks_use_the_declared_record_and_enum_layout() {
        let sv = r#"module top;
    typedef struct {byte unsigned tag; int value; real scale;} sample_t;
    typedef struct packed {bit [3:0] hi; bit [3:0] lo;} flags_t;
    typedef enum int {A = 1, B = 2} mode_t;
    import "DPI-C" context function void edit(inout sample_t data, input flags_t f);
    function automatic int adjust(inout sample_t data, input mode_t mode);
        data.value += mode == B ? 9 : 0;
        return data.tag;
    endfunction
    export "DPI-C" function adjust;
    sample_t s;
    flags_t flags;
    initial begin
        s.tag = 5;
        s.value = 4;
        s.scale = 2.5;
        flags.hi = 3;
        flags.lo = 2;
        edit(s, flags);
        if (s.value != 13 || s.scale != 5.0) $fatal(1, "callback record");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
void edit(sample_t *data, const svBitVecVal *flags) {
    if ((*flags & 255) == 0x32 && adjust(data, 2) == 5) data->scale *= 2.0;
}"#;
        run_dpi(sv, c, false).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn dpi_callbacks_keep_string_array_elements_alive() {
        let sv = r#"module top;
    import "DPI-C" context function void edit(inout string values[2], input string tag);
    function automatic void update(inout string values[2]);
        values[1] = {values[0], "-sv"};
    endfunction
    export "DPI-C" function update;
    string labels[2];
    initial begin
        labels[0] = "before";
        labels[1] = "after";
        edit(labels, "tag");
        if (labels[0] != "after" || labels[1] != "before-sv")
            $fatal(1, "DPI string array");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
#include <string.h>
void edit(const char **values, const char *tag) {
    if (strcmp(tag, "tag") || strcmp(values[0], "before")) return;
    const char *last = values[1];
    update(values);
    values[0] = last;
}"#;
        run_dpi(sv, c, false).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn dpi_open_array_wrappers_preserve_fixed_actual_bounds() {
        let sv = r#"module top;
    import "DPI-C" context function int inspect(input int values[][], inout bit [] state);
    import "DPI-C" context task edit(inout int values[][]);
    task automatic pause_one(); #1; endtask
    export "DPI-C" task pause_one;
    int x[4:2][-3:-1];
    bit [40:0] state;
    initial begin
        x[3][-2] = 17;
        state = 0;
        if (inspect(x, state) != 17 || !state[37]) $fatal(1, "open array function");
        edit(x);
        if (x[3][-2] != 42 || $time != 1) $fatal(1, "open array task");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
int inspect(svOpenArrayHandle values, svOpenArrayHandle state) {
    if (svDimensions(values) != 2 || svLeft(values, 1) != 4 || svRight(values, 1) != 2 ||
        svLeft(values, 2) != -3 || svRight(values, 2) != -1 || svSize(state, 0) != 41) return -1;
    svPutBitselBit(svGetArrayPtr(state), 37, 1);
    int *p = svGetArrElemPtr2(values, 3, -2);
    return p ? *p : -2;
}
int edit(svOpenArrayHandle values) {
    int *p = svGetArrElemPtr2(values, 3, -2);
    if (!p || pause_one()) return 1;
    *p += 25;
    return 0;
}"#;
        run_dpi(sv, c, false).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn dpi_packed_typedefs_keep_the_actual_width_across_a_callback() {
        let sv = r#"module top;
    typedef logic sample_t;
    typedef bit flag_t;
    logic [40:0] data[3:2];
    bit [36:0] state;
    import "DPI-C" context task edit(inout sample_t [] a[], inout flag_t [] b);
    export "DPI-C" task pause_one;
    task automatic pause_one();
        #1;
    endtask
    initial begin
        data[3] = 5;
        state = 0;
        edit(data, state);
        if ($time != 1 || data[3] !== 41'h20_0000_0005 || state !== 37'h10_0000_0000)
            $fatal(1, "unsized packed typedef");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
int edit(const svOpenArrayHandle a, const svOpenArrayHandle b) {
    svLogicVecVal *p = svGetArrElemPtr1(a, 3);
    svBitVecVal *q = svGetArrayPtr(b);
    if (!p || !q || svSize(a, 0) != 41 || svSize(b, 0) != 37 ||
        svLeft(a, 1) != 3 || svGetBitselLogic(p, 0) != sv_1) return 1;
    if (pause_one()) return 1;
    svPutBitselLogic(p, 37, sv_1);
    svPutBitselBit(q, 36, sv_1);
    return 0;
}"#;
        for four_state in [false, true] {
            run_dpi(sv, c, four_state).unwrap();
        }
    }

    #[cfg(unix)]
    #[test]
    fn dpi_open_array_patterns_keep_their_declared_ranges() {
        let sv = r#"module top;
    typedef int matrix_t[5:4][-4:-3];
    typedef int row_t[6:4];
    int base, calls;
    function automatic row_t make_row();
        ++calls;
        return '{8,8,6};
    endfunction
    function automatic int sample_word(input int i);
        ++calls;
        return base + i;
    endfunction
    export "DPI-C" task tick;
    task automatic tick();
        #1 base = 100;
    endtask
    import "DPI-C" context task read_matrix(input int a[][9:8]);
    import "DPI-C" function int read_row(input int a[]);
    initial begin
        base = 10;
        read_matrix(matrix_t'{'{sample_word(1), sample_word(2)}, '{21,22}});
        if ($time != 1 || base != 100 || calls != 2) $fatal(1, "capture");
        if (read_row(row_t'{default: 8, 4: 6}) != 22) $fatal(1, "row");
        if (read_row(calls == 2 ? make_row() : row_t'{1,2,3}) != 22 || calls != 3)
            $fatal(1, "conditional row");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
int read_matrix(const svOpenArrayHandle a) {
    if (svDimensions(a) != 2 || svLeft(a, 1) != 5 || svRight(a, 1) != 4 ||
        svLeft(a, 2) != 9 || svRight(a, 2) != 8 || tick()) return 1;
    int *p = svGetArrayPtr(a);
    return !p || p[0] != 22 || p[1] != 21 || p[2] != 12 || p[3] != 11;
}
int read_row(const svOpenArrayHandle a) {
    int *p = svGetArrayPtr(a);
    if (!p || svLeft(a, 1) != 6 || svRight(a, 1) != 4 || p[0] != 6) return -1;
    return p[0] + p[1] + p[2];
}"#;
        for four_state in [false, true] {
            run_dpi(sv, c, four_state).unwrap();
        }
    }

    #[cfg(unix)]
    #[test]
    fn dpi_array_casts_use_the_target_range_once() {
        let sv = r#"module Source;
    localparam int ROW[0:2] = '{11,12,13};
endmodule
module top;
    Source source();
    typedef int source_t[0:2];
    typedef int row_t[5:3];
    source_t data;
    int calls;
    function automatic source_t next_row();
        ++calls;
        return data;
    endfunction
    import "DPI-C" context function int read_row(input int a[]);
    initial begin
        if (read_row(row_t'(source.ROW)) != 111213) $fatal(1, "hierarchical");
        data = '{11,12,13};
        if (read_row(row_t'(data)) != 111213) $fatal(1, "cast");
        if (read_row(row_t'(next_row())) != 111213 || calls != 1) $fatal(1, "call");
        if (read_row(row_t'('{7,8,9})) != 70809) $fatal(1, "pattern");
        if (read_row(row_t'(source_t'(data))) != 111213) $fatal(1, "nested");
        $display("PASS");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
int read_row(const svOpenArrayHandle a) {
    if (svLeft(a, 1) != 5 || svRight(a, 1) != 3) return -1;
    int *p = svGetArrayPtr(a);
    return p ? p[2] * 10000 + p[1] * 100 + p[0] : -1;
}"#;
        for four_state in [false, true] {
            run_dpi(sv, c, four_state).unwrap();
        }

        let bad = r#"module top;
    typedef int row_t[5:3];
    int data[0:2];
    import "DPI-C" context task update(inout int a[]);
    initial begin
        update(row_t'(data));
        $display("PASS");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
int update(const svOpenArrayHandle a) { return a == 0; }"#;
        let error = run_dpi(bad, c, false).unwrap_err();
        assert!(error.contains("non-writable argument"), "{error}");
    }

    #[cfg(unix)]
    #[test]
    fn dpi_record_queue_choices_compare_floating_and_unknown_fields() {
        let sv = r#"module top;
    typedef struct { int tag; real x; logic [3:0] flags; } item_t;
    item_t a[$], b[$];
    logic pick;
    real nan;
    import "DPI-C" context function int check_items(input item_t items[]);
    initial begin
        nan = $bitstoreal(64'h7ff8000000000001);
        a = '{'{11,-0.0,9}, '{12,nan,4}, '{13,1.5,4'b1x01}};
        b = '{'{11, 0.0,9}, '{12,nan,4}, '{13,1.5,4'b1x01}};
        pick = 1'bx;
        if (!check_items(pick ? a : b)) $fatal(1, "record fields");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
int check_items(const svOpenArrayHandle items) {
    const item_t *first = svGetArrElemPtr1(items, 0);
    if (!first || first->tag != 11 || first->x != 0.0 || svSize(items, 1) != 3) return 0;
    for (int i = 1; i < 3; ++i) {
        const item_t *p = svGetArrElemPtr1(items, i);
        if (!p || p->tag || p->x != 0.0 || (p->flags[0].bval & 15) != 15
            || (p->flags[0].aval & 15) != 15) return 0;
    }
    return 1;
}"#;
        run_dpi(sv, c, true).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn dpi_open_array_ports_follow_instance_rows() {
        let source = r#"typedef struct { int x; int y; } record_t;
module Map(input record_t src[4:2], output record_t dst[4:2]);
    import "DPI-C" function void map_records(input record_t a[], output record_t b[]);
    initial #1 map_records(src, dst);
endmodule
module top;
    record_t src[2:3][0:2], dst[8:7][-2:0];
    INSTANCES
    initial begin
        src[2][0].x = 10;
        src[2][2].y = 20;
        src[3][0].x = 30;
        src[3][2].y = 40;
        #2;
        if (dst[8][-2].x != 11 || dst[8][0].y != 21 ||
            dst[7][-2].x != 31 || dst[7][0].y != 41)
            $fatal(1, "record port order");
        $display("PASS");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
typedef struct { int x, y; } row_value;
void map_records(const svOpenArrayHandle a, const svOpenArrayHandle b) {
    if (svLeft(a, 1) != 4 || svRight(a, 1) != 2 ||
        svLeft(b, 1) != 4 || svRight(b, 1) != 2) return;
    for (int i = 2; i <= 4; i++) {
        row_value *src = svGetArrElemPtr1(a, i);
        row_value *dst = svGetArrElemPtr1(b, i);
        if (!src || !dst) return;
        dst->x = src->x + 1;
        dst->y = src->y + 1;
    }
}"#;
        for instances in [
            "Map m[1:0](src, dst);",
            "Map m[0:1](.*);",
            "Map a(src[2], dst[8]), b(src[3], dst[7]);",
        ] {
            let sv = source.replace("INSTANCES", instances);
            for four_state in [false, true] {
                run_dpi(&sv, c, four_state).unwrap();
            }
        }
    }

    #[cfg(unix)]
    #[test]
    fn dpi_open_record_rows_across_timed_instance_callbacks() {
        let source = r#"typedef struct { int n = 7; int m = -3; } item_t;
module Map(input var item_t src[4:2], output item_t dst[0:2]);
    import "DPI-C" context task transform(input item_t a[], output item_t b[]);
    export "DPI-C" task sample;
    task automatic sample(input int seed, output int value);
        #1;
        value = seed + src[4].n;
    endtask
    initial begin
        #1;
        transform(src, dst);
        #2;
        transform(src, dst);
    end
endmodule
module top;
    item_t src[2:3][-2:0], dst[5:4][8:6];
    item_t bank[1:0][2:3][-2:0], result[3:5][5:4][8:6];
    int copied;
    always_comb copied = result[5][4][8].n;
    always_comb result[5][4] = result[5][5];
    always_comb result[5][5] = result[4][4];
    INSTANCES
    Map group[1:0](bank[1], result[3]);
    Map first(bank[0][2], result[4][5]), second(bank[0][3], result[4][4]);
    initial begin
        bank[1][2][-2].n = 41;
        bank[1][3][-2].n = 43;
        bank[0][2][-2].n = 47;
        bank[0][3][-2].n = 53;
        src[2][-2].n = 11;
        src[3][-2].n = 23;
        src[3][0].m = 71;
        #3;
        if (dst[5][8].n != 22 || dst[4][8].n != 46 ||
            dst[5][7].n != 18 || dst[4][7].n != 30 ||
            dst[5][6].m != -3 || dst[4][6].m != 71) $fatal(1, "initial rows");
        if (result[3][5][8].n != 82 || result[3][4][8].n != 86 ||
            result[4][5][8].n != 94 || result[4][4][8].n != 106 || copied != 106)
            $fatal(1, "nested rows");
        src[2][-2].n = 31;
        bank[0][3][-2].n = 59;
        #3;
        if (copied != 118 || result[4][4][8].n != 118 || result[4][5][8].n != 94)
            $fatal(1, "nested row update");
        if (dst[5][8].n != 62 || dst[5][7].n != 38 ||
            dst[4][8].n != 46 || dst[4][6].m != 71) $fatal(1, "updated rows");
        $display("PASS");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
typedef struct { int n, m; } row_value;
int transform(const svOpenArrayHandle a, const svOpenArrayHandle b) {
    if (svLeft(a, 1) != 4 || svRight(a, 1) != 2 ||
        svLeft(b, 1) != 0 || svRight(b, 1) != 2) return 1;
    int value;
    if (sample(0, &value)) return 1;
    for (int i = 0; i < 3; i++) {
        const row_value *src = svGetArrElemPtr1(a, 4 - i);
        row_value *dst = svGetArrElemPtr1(b, i);
        if (!src || !dst) return 1;
        dst->n = src->n + value;
        dst->m = src->m;
    }
    return 0;
}"#;
        for instances in [
            "Map lanes[1:0](.*);",
            "Map lanes[7:8](src, dst);",
            "Map a(src[2], dst[5]), b(src[3], dst[4]);",
        ] {
            let sv = source.replace("INSTANCES", instances);
            for four_state in [false, true] {
                run_dpi(&sv, c, four_state).unwrap();
            }
        }
    }

    #[cfg(unix)]
    #[test]
    fn dpi_output_and_procedural_stores_may_drive_separate_rows() {
        let source = r#"typedef struct { int n = 7; int m = -3; } row_t;
module Child(output row_t a[2:0]);
    initial begin #1; a[2].n = 33; a[0].m = -57; end
endmodule
module top;
    row_t dst[-5:-3][0:2];
    Child u(dst[-4]);
    import "DPI-C" function void set_field(inout row_t a[]);
    WRITER
    initial begin
        #2;
        if (dst[-4][0].n != 33 || dst[-4][2].m != -57) $fatal(1,"copy");
        if (dst[-5][0].n != 41) $fatal(1,"dpi");
        $display("PASS");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
void set_field(const svOpenArrayHandle a) {
    int *p = svGetArrElemPtr1(a, 0);
    if (p) *p = 41;
}"#;
        for writer in ["initial set_field(dst[-5]);", "initial dst[-5][0].n = 41;"] {
            run_dpi(&source.replace("WRITER", writer), c, true).unwrap();
        }
        for writer in [
            "initial set_field(dst[-4]);",
            "initial dst[-4][0].n = 41;",
            "int idx = -5; initial dst[idx][0].n = 41;",
            "Child second(dst[-4]);",
        ] {
            let error = run_dpi(&source.replace("WRITER", writer), c, true).unwrap_err();
            assert!(
                error.contains("multiple variable drivers")
                    || error.contains("procedural initialization"),
                "{writer}: {error}"
            );
        }
    }

    #[cfg(unix)]
    #[test]
    fn dpi_record_array_output_port_keeps_defaults_through_a_timed_callback() {
        let sv = r#"typedef struct { int n = 7; int m = -3; } item_t;
module Producer(output item_t values[4:2]);
    import "DPI-C" context task swap_and_increment(inout item_t items[4:2]);
    export "DPI-C" task increment;
    task automatic increment(inout item_t items[4:2]);
        #2;
        items[4].n++;
    endtask
    initial begin
        #1;
        values[3].n = 11;
        swap_and_increment(values);
    end
endmodule
module top;
    import "DPI-C" function int current(input item_t items[4:2]);
    item_t results[0:2];
    Producer producer(results);
    initial begin
        #4;
        if (results[0].n != 12 || results[1].n != 7 || results[2].n != 7 ||
            results[2].m != -3) $fatal(1, "output port");
        if (producer.values[4].n != 12 || current(producer.values) != 12)
            $fatal(1, "hierarchical array");
        $display("PASS");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
int current(const item_t *items) { return items[2].n; }
int swap_and_increment(item_t *items) {
    item_t tmp = items[2];
    items[2] = items[1];
    items[1] = tmp;
    return increment(items);
}"#;
        run_dpi(sv, c, true).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn dpi_sized_record_property_uses_its_declared_rank() {
        let sv = r#"module top;
    typedef struct { int n = 7; real scale = 1.5; } item_t;
    class Box;
        item_t data[4:2];
    endclass
    Box obj;
    import "DPI-C" context task check_row(inout item_t row[4:2]);
    export "DPI-C" task adjust;
    task automatic adjust(inout item_t row[4:2]);
        #1;
        row[2].n++;
    endtask
    initial begin
        obj = new;
        obj.data[3].n = 11;
        check_row(obj.data);
        if ($time != 1 || obj.data[2].n != 8 || obj.data[3].n != 11 ||
            obj.data[4].n != 7 || obj.data[3].scale != 1.5) $fatal(1);
        $display("PASS");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
int check_row(item_t *row) {
    if (row[0].n != 7 || row[1].n != 11 || row[2].n != 7 || row[0].scale != 1.5)
        return 1;
    return adjust(row);
}"#;
        run_dpi(sv, c, true).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn dpi_defaults_of_nested_record_arrays_in_callback_arguments() {
        let sv = r#"module top;
    typedef struct { int n = 7; real x = 1.25; logic [4:0] v = 3; } item_t;
    typedef struct { byte tag = 5; item_t items[4:2][6:5]; int tail = -3; } batch_t;
    import "DPI-C" context task edit(inout batch_t b, output int ok);
    export "DPI-C" task fresh;
    task automatic fresh(output batch_t b);
        #1;
        b.items[3][6].n += 35;
        b.items[4][5].x += 0.5;
        b.items[2][6].v += 1;
    endtask
    batch_t b;
    int ok;
    initial begin
        #1;
        b.items[3][6].n = 11;
        edit(b, ok);
        if (!ok || $time != 2 || b.tag != 5 || b.tail != -3 ||
            b.items[2][6].v !== 4 || b.items[3][6].n != 42 ||
            b.items[4][5].x != 1.75 || b.items[2][5].n != 7)
            $fatal(1, "defaults after callback");
        $display("PASS");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
int edit(batch_t *b, int *ok) {
    *ok = b->tag == 5 && b->tail == -3;
    for (int i = 0; i < 3; ++i) {
        for (int j = 0; j < 2; ++j) {
            const item_t *item = &b->items[i][j];
            if (item->n != (i == 1 && j == 1 ? 11 : 7) ||
                item->x != 1.25 || item->v[0].aval != 3 || item->v[0].bval)
                *ok = 0;
        }
    }
    return fresh(b);
}"#;
        for four_state in [false, true] {
            run_dpi(sv, c, four_state).unwrap();
        }
    }

    #[cfg(unix)]
    #[test]
    fn dpi_defaults_of_nested_record_arrays_across_missing_rows() {
        let sv = r#"module top;
    typedef struct { int n = 7; real scale = 1.25; } item_t;
    typedef struct { int tag = 31; item_t items[4:2][6:5]; } box_t;
    import "DPI-C" context task edit(inout item_t rows[][], output int ok);
    import "DPI-C" function int visit(inout item_t row[]);
    export "DPI-C" task tick;
    class holder;
        box_t value;
    endclass
    box_t b;
    int calls;
    function automatic int start_row();
        calls++;
        return 5;
    endfunction
    task automatic tick();
        #2;
        b.items[2][6].n = 92;
    endtask
    initial begin
        int ok;
        holder h;
        h = new;
        #1;
        b.items[4][6].n = 10;
        b.items[3][6].n = 11;
        edit(b.items[start_row() -: 3], ok);
        if (!ok || $time != 3 || calls != 1 || b.tag != 31 ||
            b.items[4][6].n != 71 || b.items[3][6].n != 72 ||
            b.items[2][6].n != 92)
            $fatal(1, "record slice defaults");
        if (!visit(h.value.items[3]) || h.value.items[3][6].n != 40 ||
            h.value.items[2][6].n != 7)
            $fatal(1, "stored row defaults");
        if (!visit(b.items[start_row()][6:5]) || calls != 2 ||
            b.items[4][6].n != 71 || b.items[2][6].n != 92)
            $fatal(1, "missing row defaults");
        $display("PASS");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
int edit(const svOpenArrayHandle rows, int *ok) {
    *ok = svLeft(rows, 1) == 0 && svRight(rows, 1) == 2;
    if (tick()) return 1;
    for (int i = 0; i < 3; i++) {
        item_t *v = svGetArrElemPtr2(rows, i, 6);
        if (!v || v->n != (i ? 9 + i : 7) || v->scale != 1.25)
            *ok = 0;
        if (v) v->n = 70 + i;
    }
    return 0;
}
int visit(const svOpenArrayHandle row) {
    for (int i = 0; i < 2; i++) {
        int index = svLeft(row, 1) == 6 ? 6 - i : i;
        item_t *v = svGetArrElemPtr1(row, index);
        if (!v || v->n != 7 || v->scale != 1.25) return 0;
        v->n = 40 + i;
    }
    return 1;
}"#;
        for four_state in [false, true] {
            run_dpi(sv, c, four_state).unwrap();
        }
    }

    #[cfg(unix)]
    #[test]
    fn dpi_defaults_initialize_record_array_elements_across_a_timed_export() {
        let sv = r#"module top;
    typedef struct { int n = 7; real weight = 1.25; logic [4:0] flags = 3; } item_t;
    import "DPI-C" context task check_items(inout item_t a[], input item_t b[],
                                            inout item_t slice[], output int ok);
    export "DPI-C" task make_items;
    task automatic make_items(output item_t c[4:2]);
        #1;
        c[2].n += 2;
        c[3].weight += 1.0;
        c[4].flags = 'z;
    endtask
    item_t fixed_items[4:2], dyn[];
    int ok;
    initial begin
        fixed_items[4].n = 11;
        dyn = new[2];
        dyn[0].n = 13;
        check_items(fixed_items, dyn, dyn[-1 +: 4], ok);
        if (!ok || $time != 1 || fixed_items[2].n != 9 || fixed_items[3].weight != 2.25
            || fixed_items[4].flags !== 5'bzzzzz || dyn.size() != 2
            || dyn[0].n != 14 || dyn[1].n != 8)
            $fatal(1);
        $display("PASS");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"

int check_items(const svOpenArrayHandle a, const svOpenArrayHandle b,
                const svOpenArrayHandle slice, int *ok) {
    item_t *first = svGetArrElemPtr1(a, 4);
    item_t *last = svGetArrElemPtr1(a, 2);
    const item_t *x = svGetArrElemPtr1(b, 0);
    const item_t *y = svGetArrElemPtr1(b, 1);
    *ok = first && last && x && y && first->n == 11 && last->n == 7 && last->weight == 1.25
        && last->flags[0].aval == 3 && !last->flags[0].bval && x->n == 13 && y->n == 7;
    // Both out-of-range indices read the declared defaults (Table 7-1).
    item_t *row = svGetArrayPtr(slice);
    if (!row || svSize(slice, 1) != 4) return 1;
    for (int i = 0; i < 4; ++i) {
        if (row[i].n != (i == 1 ? 13 : 7) || row[i].weight != 1.25 ||
            row[i].flags[0].aval != 3 || row[i].flags[0].bval)
            *ok = 0;
        ++row[i].n;
    }
    item_t data[3] = {0};
    if (make_items(data)) return 1;
    for (int i = 0; i < 3; ++i) {
        item_t *p = svGetArrElemPtr1(a, i + 2);
        if (!p) return 1;
        *p = data[i];
    }
    return 0;
}"#;
        run_dpi(sv, c, true).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn dpi_conditional_records_keep_declared_defaults_across_a_callback() {
        let sv = r#"module top;
    typedef struct {
        int n = 53;
        string name_;
        real score = 4.5;
        shortreal delta = -2.5;
        logic [4:0] flags = 7;
    } item_t;
    import "DPI-C" context task inspect_choices(input item_t a, b, c, output int ok);
    export "DPI-C" task advance_choices;
    item_t left, right;
    int calls, ok;
    function automatic logic [1:0] pick();
        calls++;
        return 2'b0x;
    endfunction
    task automatic advance_choices();
        #1;
        left.n = 99;
        right.name_ = "new";
    endtask
    initial begin
        left = '{21, "red", 2.25, -0.0, 13};
        right = '{21, "red", 2.25, 0.0, 13};
        inspect_choices(pick() ? left : right, left, right, ok);
        if (!ok || $time != 1) $fatal(1);
        inspect_choices(pick() ? left : right, left, right, ok);
        if (!ok || $time != 2 || calls != 2) $fatal(1);
        $display("PASS");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
#include <string.h>

int inspect_choices(const item_t *a, const item_t *b, const item_t *c, int *ok) {
    if (advance_choices()) return 1;
    if (b->n == 21) {
        *ok = a->n == 21 && !strcmp(a->name_, "red") && a->score == 2.25
            && a->delta == 0.0 && !a->flags[0].bval && a->flags[0].aval == 13;
    } else {
        *ok = b->n == 99 && !strcmp(c->name_, "new") && a->n == 53
            && !strcmp(a->name_, "") && a->score == 4.5 && a->delta == -2.5
            && !a->flags[0].bval && a->flags[0].aval == 7;
    }
    return 0;
}"#;
        run_dpi(sv, c, true).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn dpi_conditional_structs_default_as_whole_values_before_a_callback() {
        let sv = r#"module top;
    typedef struct { int tag; byte value; } item_t;
    item_t a[6:5], b[6:5], first, second;
    logic choice;
    int calls;
    function automatic logic pick();
        ++calls;
        return choice;
    endfunction
    export "DPI-C" task advance;
    task automatic advance();
        #1;
        a[6].value = 99;
        choice = 1;
    endtask
    import "DPI-C" context task inspect(input item_t x, input item_t y[], output int ok);
    int ok;
    initial begin
        a = '{'{11,12}, '{13,14}};
        b = '{'{11,12}, '{13,15}};
        first = a[5];
        second = b[5];
        choice = 1'bx;
        inspect(pick() ? first : second, pick() ? a : b, ok);
        if (!ok || calls != 2 || $time != 1 || a[6].value != 99) $fatal(1);
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
int inspect(const item_t *x, const svOpenArrayHandle y, int *ok) {
    if (advance()) return 1;
    const item_t *p = svGetArrElemPtr1(y, 6);
    const item_t *q = svGetArrElemPtr1(y, 5);
    *ok = p && q && x->tag == 0 && x->value == 0 && p->tag == 11 && p->value == 12
        && q->tag == 0 && q->value == 0;
    return 0;
}"#;
        run_dpi(sv, c, true).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn dpi_ambiguous_fixed_array_conditionals_compare_real_values() {
        let sv = r#"module top;
    import "DPI-C" function int check_rows(input real a[][], input shortreal b[]);
    real a[2][2], b[2][2];
    shortreal c[2], d[2];
    logic choose;
    initial begin
        a = '{'{2.0, -0.0}, '{4.5, -7.0}};
        b = '{'{2.0,  0.0}, '{4.5,  6.0}};
        c = '{-2.25, -1.5};
        d = '{-2.25, 4.25};
        choose = 1'bx;
        if (!check_rows(choose ? a : b, choose ? c : d)) $fatal(1);
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
int check_rows(const svOpenArrayHandle a, const svOpenArrayHandle b) {
    double *p = svGetArrElemPtr2(a, 0, 0), *q = svGetArrElemPtr2(a, 0, 1);
    double *r = svGetArrElemPtr2(a, 1, 0), *s = svGetArrElemPtr2(a, 1, 1);
    float *u = svGetArrElemPtr1(b, 0), *v = svGetArrElemPtr1(b, 1);
    return p && q && r && s && u && v && *p == 2.0 && *q == 0.0
        && *r == 0.0 && *s == 0.0 && *u == -2.25f && *v == 0.0f;
}"#;
        run_dpi(sv, c, true).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn dpi_pattern_captures_property_and_element_owners() {
        let sv = r#"module top;
    typedef int row_t[5:2];
    class C;
        int value;
    endclass
    C h, saved;
    int q[$], a[], i, calls;
    function automatic int index();
        ++calls;
        return i;
    endfunction
    export "DPI-C" task tick;
    task automatic tick();
        #1;
        h = new;
        h.value = 70;
        i = 0;
        q[0] = 71;
        q.push_back(72);
        a[0] = 73;
    endtask
    import "DPI-C" context task edit(inout int row[]);
    initial begin
        h = new;
        saved = h;
        h.value = 11;
        q = '{0,12,13};
        a = '{0,14};
        i = 1;
        edit(row_t'{h.value,q[index()],q[2],a[index()]});
        if ($time != 1 || calls != 2 || saved.value != 21 || h.value != 70 ||
            q.size() != 4 || q[0] != 71 || q[1] != 22 || q[2] != 23 ||
            q[3] != 72 || a[0] != 73 || a[1] != 24) $fatal(1, "pattern targets");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
int edit(const svOpenArrayHandle row) {
    int *p = svGetArrayPtr(row);
    if (!p || svLeft(row, 1) != 5 || svRight(row, 1) != 2 ||
        p[0] != 14 || p[1] != 13 || p[2] != 12 || p[3] != 11 || tick()) return 1;
    for (int i = 0; i < 4; ++i) p[i] += 10;
    return 0;
}"#;
        for four_state in [false, true] {
            run_dpi(sv, c, four_state).unwrap();
        }
    }

    #[cfg(unix)]
    #[test]
    fn dpi_array_pattern_copy_out_captures_each_target_once() {
        let sv = r#"module top;
    typedef int row_t[5:3];
    int a[2], j, y, z, calls;
    function automatic int index();
        ++calls;
        return j;
    endfunction
    export "DPI-C" task tick;
    task automatic tick();
        #1;
        j = 1;
        a[1] = 45;
    endtask
    import "DPI-C" context task edit(inout int row[]);
    import "DPI-C" function void fill(output int row[]);
    initial begin
        j = 0;
        a[0] = 11;
        y = 12;
        z = 13;
        edit(row_t'{a[index()],y,z});
        if ($time != 1 || calls != 1 || a[0] != 21 || a[1] != 45 || y != 22 || z != 23)
            $fatal(1, "pattern copy-out");
        fill(row_t'{z,y,a[j]});
        if (a[0] != 21 || a[1] != 31 || y != 32 || z != 33)
            $fatal(1, "pattern output");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
int edit(const svOpenArrayHandle row) {
    int *p = svGetArrayPtr(row);
    if (!p || svLeft(row, 1) != 5 || svRight(row, 1) != 3 ||
        p[0] != 13 || p[1] != 12 || p[2] != 11 || tick()) return 1;
    p[0] = 23;
    p[1] = 22;
    p[2] = 21;
    return 0;
}
void fill(const svOpenArrayHandle row) {
    int *p = svGetArrayPtr(row);
    if (!p || svLeft(row, 1) != 5 || svRight(row, 1) != 3) return;
    p[0] = 31;
    p[1] = 32;
    p[2] = 33;
}"#;
        for four_state in [false, true] {
            run_dpi(sv, c, four_state).unwrap();
        }
    }

    #[cfg(unix)]
    #[test]
    fn dpi_concatenates_fixed_array_expressions_in_declaration_order() {
        let sv = r#"module top;
    typedef bit signed [80:0] pair_t[5:4];
    typedef real real_pair_t[7:6];
    typedef bit [96:0] words_t[];
    typedef bit [96:0] fixed_words_t[0:3];
    import "DPI-C" context function int check_words(input bit [96:0] words[]);
    int calls;
    pair_t values;
    byte bytes[0:3];
    function automatic pair_t read_pair();
        calls++;
        return values;
    endfunction
    initial begin
        calls = 0;
        values[5] = -2;
        values[4] = 81'sd1 << 70;
        bytes[1] = -3;
        bytes[2] = 4;
        if (!check_words(words_t'({read_pair(), bytes[1:2]})))
            $fatal(1, "fixed expression items");
        if (calls != 1) $fatal(1, "calls %d", calls);
        if (!check_words(words_t'({real_pair_t'({-1.5, 1180591620717411303424.0}), bytes[1:2]})))
            $fatal(1, "real array cast");
        if (!check_words(fixed_words_t'({-1.5, 1180591620717411303424.0, bytes[1:2]})))
            $fatal(1, "fixed destination");
        $display("PASS");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
int check_words(const svOpenArrayHandle words) {
    if (svSize(words, 1) != 4 || svLeft(words, 1) != 0 || svRight(words, 1) != 3)
        return 0;
    svBitVecVal x[4][4] = {{0}};
    for (int i = 0; i < 4; ++i)
        svGetBitArrElem1VecVal(x[i], words, i);
    return x[0][0] == ~1u && x[0][2] == ~0u && x[0][3] == 1 &&
        x[1][0] == 0 && x[1][2] == 64 && x[1][3] == 0 &&
        x[2][0] == ~2u && x[2][2] == ~0u && x[2][3] == 1 &&
        x[3][0] == 4 && x[3][2] == 0 && x[3][3] == 0;
}"#;
        run_dpi(sv, c, true).unwrap();
        run_dpi(&sv.replace("context function", "function"), c, false).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn dpi_wide_concatenation_items_preserve_signed_values_and_unknowns() {
        let sv = r#"module top;
    typedef logic [96:0] words_t[];
    import "DPI-C" context function int check_words(input logic [96:0] words[], input int states);
    logic signed [80:0] values[];
    byte smalls[4:4];
    initial begin
        values = new[2];
        values[0] = -2;
        values[1] = {1'bz, 76'b0, 4'bx01z};
        smalls[4] = -3;
        if (!check_words(words_t'({values, smalls}), 4))
            $fatal(1, "wide concatenation");
        $display("PASS");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
int check_words(const svOpenArrayHandle words, int states) {
    if (svSize(words, 0) != 97 || svSize(words, 1) != 3)
        return 0;
    svLogicVecVal a[4] = {{0}}, b[4] = {{0}}, c[4] = {{0}};
    svGetLogicArrElem1VecVal(a, words, 0);
    svGetLogicArrElem1VecVal(b, words, 1);
    svGetLogicArrElem1VecVal(c, words, 2);
    unsigned mask = states == 4 ? ~0u : 0;
    return a[0].aval == ~1u && a[2].aval == ~0u && a[3].aval == 1 &&
        b[0].aval == (2u | (mask & 8u)) && b[0].bval == (mask & 9u) &&
        b[2].aval == 0 && b[2].bval == (mask & 0xffff0000u) &&
        b[3].aval == 0 && b[3].bval == (mask & 1u) &&
        c[0].aval == ~2u && c[2].aval == ~0u && c[3].aval == 1;
}"#;
        run_dpi(sv, c, true).unwrap();
        run_dpi(&sv.replace("smalls}), 4", "smalls}), 2"), c, false).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn dpi_concatenated_arrays_convert_each_numeric_element() {
        let sv = r#"module top;
    typedef int list_t[];
    typedef real samples_t[];
    import "DPI-C" context function int check_list(input int a[]);
    import "DPI-C" function int check_samples(input real a[]);
    real data[5:4], tail[$];
    byte signed neg[];
    shortint unsigned pos[$];
    initial begin
        data[5] = -1.5;
        data[4] = 2.5;
        tail.push_back(4.1);
        if (!check_list(list_t'({data, tail})))
            $fatal(1, "rounding");
        neg = new[1];
        neg[0] = -2;
        pos.push_back(16'hfffe);
        if (!check_samples(samples_t'({neg, pos, 0.5})))
            $fatal(1, "signedness");
        $display("PASS");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
int check_list(const svOpenArrayHandle a) {
    const int *p = svGetArrayPtr(a);
    return p && svSize(a, 1) == 3 && p[0] == -2 && p[1] == 3 && p[2] == 4;
}
int check_samples(const svOpenArrayHandle a) {
    const double *p = svGetArrayPtr(a);
    return p && svSize(a, 1) == 3 && p[0] == -2.0 && p[1] == 65534.0 && p[2] == 0.5;
}"#;
        for four_state in [false, true] {
            run_dpi(sv, c, four_state).unwrap();
        }
    }

    #[cfg(unix)]
    #[test]
    fn dpi_string_casts_keep_the_integral_width_and_check_array_sizes() {
        let sv = r#"module top;
    import "DPI-C" context function int read_bytes(input string s);
    bit bits[];
    bit signed [8:0] n;
    initial begin
        n = -1;
        if (read_bytes(string'(n)) != 511 || read_bytes(string'(-9'sd1)) != 511)
            $fatal(1, "left zero extension");
        if (read_bytes(string'(9'h1ff + 9'h42)) != 65)
            $fatal(1, "operand width");
        bits = new[8];
        foreach (bits[i]) bits[i] = 8'h41 >> (7 - i);
        if (read_bytes(string'(bits)) != 65)
            $fatal(1, "whole byte");
        $display("PASS");
    end
endmodule"#;
        let c = r#"#include <string.h>
int read_bytes(const char *s) {
    const unsigned char *p = (const unsigned char *)s;
    if (!p) return -1;
    if (strlen(s) == 1) return p[0];
    if (strlen(s) == 2) return 256 * p[0] + p[1];
    return -1;
}"#;
        for four_state in [false, true] {
            run_dpi(sv, c, four_state).unwrap();
            let partial = sv.replace("new[8]", "new[7]");
            let error = run_dpi(&partial, c, four_state).unwrap_err();
            assert!(error.contains("differ in size"), "{error}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn dpi_failed_bit_stream_cast_does_not_call_c() {
        let dir = tempfile::tempdir().unwrap();
        let c = r#"#include <stdio.h>
int observe(int value, const char *path) {
    FILE *f = fopen(path, "w");
    if (!f) return 0;
    return fclose(f) == 0 && value == 0;
}"#;
        for width in [32, 31, 33] {
            let marker = dir.path().join(format!("called-{width}"));
            let sv = format!(
                r#"module top;
    import "DPI-C" context function int observe(input int value, input string path);
    bit bits[];
    initial begin
        bits = new[{width}];
        if (!observe(int'(bits), {marker:?})) $fatal(1, "observe");
        $display("PASS");
    end
endmodule"#
            );
            let result = run_dpi(&sv, c, true);
            if width == 32 {
                result.unwrap();
                assert!(marker.exists());
            } else {
                let error = result.unwrap_err();
                assert!(error.contains("stream"), "{error}");
                assert!(!marker.exists(), "called C with {width} bits");
            }
        }
    }

    #[cfg(unix)]
    #[test]
    fn dpi_wide_sequence_casts_preserve_the_value_and_mask() {
        let sv = r#"module top;
    typedef logic [80:0] word_t;
    typedef word_t words_t[];
    typedef word_t queue_t[$];
    import "DPI-C" context function int inspect(input logic [] data[], input int mask);
    logic [161:0] source;
    initial begin
        int mask;
        mask = 15;
        source = {81'h12345_00000100_0000001x, 81'h01ab4_00000020_0000000z};
        if (!inspect(words_t'(source), mask) || !inspect(queue_t'({>>{source}}), mask))
            $fatal(1, "wide stream cast");
        $display("PASS");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
int inspect(const svOpenArrayHandle data, int mask) {
    if (svSize(data, 0) != 81 || svLeft(data, 1) != 0 || svRight(data, 1) != 1)
        return 0;
    svLogicVecVal a[3] = {{0}}, b[3] = {{0}};
    svGetLogicArrElem1VecVal(a, data, 0);
    svGetLogicArrElem1VecVal(b, data, 1);
    return a[2].aval == 0x12345 && a[1].aval == 256 &&
        a[0].aval == (16u | (unsigned)mask) && a[0].bval == (unsigned)mask &&
        b[2].aval == 0x1ab4 && b[1].aval == 32 &&
        b[0].aval == 0 && b[0].bval == (unsigned)mask;
}"#;
        run_dpi(sv, c, true).unwrap();
        run_dpi(&sv.replace("mask = 15;", "mask = 0;"), c, false).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn dpi_array_casts_require_whole_stream_elements() {
        let sv = r#"module top;
    typedef byte bytes_t[];
    import "DPI-C" context function int inspect(input byte data[]);
    bit bits[];
    bytes_t padded;
    initial begin
        bits = new[16];
        bits[0] = 1;
        bits[15] = 1;
        if (inspect(bytes_t'(bits)) != 2)
            $fatal(1, "whole elements");
        padded = {>>{17'h10001}};
        if (inspect(padded) != 3)
            $fatal(1, "stream assignment");
        $display("PASS");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
int inspect(const svOpenArrayHandle data) {
    const unsigned char *bytes = svGetArrayPtr(data);
    int n = svSize(data, 1);
    if (!bytes || n < 2 || bytes[0] != 128) return -1;
    if (n == 2 && bytes[1] == 1) return n;
    if (n == 3 && bytes[1] == 0 && bytes[2] == 128) return n;
    return -1;
}"#;
        for four_state in [false, true] {
            run_dpi(sv, c, four_state).unwrap();

            let dynamic = sv.replace("new[16]", "new[17]");
            let error = run_dpi(&dynamic, c, four_state).unwrap_err();
            assert!(error.contains("differ in size"), "{error}");

            let fixed = sv.replace("bytes_t'(bits)", "bytes_t'(17'h10001)");
            let error = run_dpi(&fixed, c, four_state).unwrap_err();
            assert!(error.contains("whole 8-bit elements"), "{error}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn dpi_cast_sequences_keep_elements_and_zero_based_bounds() {
        let sv = r#"module top;
    typedef int list_t[];
    typedef real samples_t[$];
    typedef bit bits_t[$];
    bit bits[8];
    int copy[2];
    import "DPI-C" context function int check_list(input int a[]);
    import "DPI-C" function int check_samples(input real a[]);
    int a[7:6], b[$];
    real s[3:4];
    int calls;
    function automatic int pick();
        ++calls;
        return 7;
    endfunction
    initial begin
        a[7] = 5;
        a[6] = -3;
        s[3] = 1.25;
        s[4] = 2.5;
        b.push_back(a[6]);
        if (check_list(list_t'(a)) != 47)
            $fatal(1, "converted fixed array");
        copy = list_t'(a);
        bits = bits_t'(8'ha3);
        if (check_list(list_t'(copy)) != 47 ||
            {bits[0], bits[1], bits[2], bits[3], bits[4], bits[5], bits[6], bits[7]} != 8'ha3)
            $fatal(1, "cast assigned to fixed array");
        if (check_list(list_t'({4.5, -2.5})) != 47)
            $fatal(1, "real items");
        if (check_list(list_t'({8'sd5, -8'sd3})) != 47)
            $fatal(1, "separate elements");
        if (check_list(list_t'({a[pick()], b})) != 47 || calls != 1)
            $fatal(1, "concatenation");
        if (check_samples(samples_t'(s)) != 1)
            $fatal(1, "real queue");
        $display("PASS");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
static int pair(const svOpenArrayHandle a) {
    return svSize(a, 1) == 2 && svLeft(a, 1) == 0 && svRight(a, 1) == 1;
}
int check_list(const svOpenArrayHandle a) {
    const int *p = svGetArrayPtr(a);
    return p && pair(a) ? p[0] * 10 + p[1] : -1;
}
int check_samples(const svOpenArrayHandle a) {
    const double *p = svGetArrayPtr(a);
    return p && pair(a) && p[0] == 1.25 && p[1] == 2.5;
}"#;
        for four_state in [false, true] {
            run_dpi(sv, c, four_state).unwrap();
        }
    }

    #[cfg(unix)]
    #[test]
    fn dpi_typed_dynamic_patterns_supply_the_open_array() {
        let sv = r#"module top;
    typedef struct { int n; real scale; } item_t;
    typedef item_t list_t[];
    import "DPI-C" context function int inspect(input item_t data[]);
    import "DPI-C" function int direct(input item_t data[]);
    item_t x;
    int calls;
    function automatic int pick();
        ++calls;
        return 7;
    endfunction
    initial begin
        typedef list_t local_t;
        x = '{5, 3.5};
        if (inspect(local_t'{x, '{pick(), 1.5}}) != 1 || calls != 1)
            $fatal(1, "positional pattern");
        if (direct(list_t'{1:'{7, 1.5}, 0:x}) != 1)
            $fatal(1, "indexed pattern");
        if (inspect(list_t'{}) != 0)
            $fatal(1, "empty pattern");
        $display("PASS");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
int inspect(const svOpenArrayHandle data) {
    if (svDimensions(data) != 1) return -1;
    if (svSize(data, 1) == 0) return 0;
    if (svSize(data, 1) != 2 || svLeft(data, 1) != 0 || svRight(data, 1) != 1)
        return -1;
    const item_t *a = svGetArrElemPtr1(data, 0);
    const item_t *b = svGetArrElemPtr1(data, 1);
    return a && b && a->n == 5 && a->scale == 3.5 &&
        b->n == 7 && b->scale == 1.5;
}
int direct(const svOpenArrayHandle data) { return inspect(data); }"#;
        for four_state in [false, true] {
            run_dpi(sv, c, four_state).unwrap();
        }

        let duplicate = sv.replace("0:x", "1:x");
        let error = run_dpi(&duplicate, c, false).unwrap_err();
        assert!(
            error.contains("duplicate assignment pattern key"),
            "{error}"
        );
    }

    #[cfg(unix)]
    #[test]
    fn dpi_typed_dynamic_patterns_keep_the_packed_width() {
        let sv = r#"module top;
    typedef logic [80:0] word_t;
    typedef word_t words_t[];
    import "DPI-C" context function int inspect(input logic [] data[]);
    words_t absent;
    bit choose_empty;
    initial begin
        choose_empty = 1;
        if (inspect(choose_empty ? absent : words_t'{1}) != 0)
            $fatal(1, "null sequence");
        if (inspect(words_t'{}) != 0)
            $fatal(1, "empty pattern");
        if (inspect(words_t'{{81{1'b1}}}) != 2)
            $fatal(1, "one replicated word");
        if (inspect(words_t'{81'h12345_00000100_0000001f}) != 1)
            $fatal(1, "wide packed element");
        $display("PASS");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
int inspect(const svOpenArrayHandle data) {
    if (svDimensions(data) != 1 || svSize(data, 0) != 81) return -1;
    if (svSize(data, 1) == 0) return 0;
    if (svSize(data, 1) != 1) return -1;
    svLogicVecVal value[3] = {{0}};
    svGetLogicArrElem1VecVal(value, data, 0);
    if (value[0].aval == 0xffffffffu && value[1].aval == 0xffffffffu &&
        value[2].aval == 0x1ffff && !(value[0].bval | value[1].bval | value[2].bval))
        return 2;
    return value[0].aval == 31 && value[1].aval == 256 &&
        value[2].aval == 0x12345 && !value[2].bval;
}"#;
        for four_state in [false, true] {
            run_dpi(sv, c, four_state).unwrap();
        }
    }

    #[cfg(unix)]
    #[test]
    fn dpi_dynamic_record_casts_use_the_result_bounds() {
        let sv = r#"module top;
    typedef struct { int n; real scale; } item_t;
    typedef item_t list_t[];
    import "DPI-C" context function int inspect(input item_t data[]);
    import "DPI-C" function int direct(input item_t data[]);
    item_t a[5:4], tail[];
    int calls;
    function automatic int pick();
        ++calls;
        return 5;
    endfunction
    initial begin
        a[5] = '{2, 1.5};
        a[4] = '{3, 2.5};
        tail = new[1];
        tail[0] = a[4];
        if (inspect(a) != 5 || direct(a) != 5)
            $fatal(1, "fixed bounds");
        if (inspect(list_t'(a)) != 0 || direct(list_t'(a)) != 0)
            $fatal(1, "cast bounds");
        if (inspect(list_t'({a[pick()], tail})) != 0 || calls != 1)
            $fatal(1, "cast elements");
        if (direct(list_t'('{a[5], a[4]})) != 0)
            $fatal(1, "cast pattern");
        if (direct(calls == 1 ? list_t'(a) : list_t'({a[pick()], tail})) != 0 || calls != 1)
            $fatal(1, "conditional cast");
        $display("PASS");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
int inspect(const svOpenArrayHandle data) {
    int l = svLeft(data, 1), r = svRight(data, 1);
    if (svDimensions(data) != 1 || svSize(data, 1) != 2 ||
        !((l == 5 && r == 4) || (l == 0 && r == 1))) return -1;
    const item_t *a = svGetArrElemPtr1(data, l);
    const item_t *b = svGetArrElemPtr1(data, r);
    return a && b && a->n == 2 && a->scale == 1.5 &&
        b->n == 3 && b->scale == 2.5 ? l : -2;
}
int direct(const svOpenArrayHandle data) { return inspect(data); }"#;
        for four_state in [false, true] {
            run_dpi(sv, c, four_state).unwrap();
        }

        let bad = sv
            .replace(
                "item_t a[5:4], tail[];",
                "item_t a[5:4]; typedef struct { int n; real scale; } other_t; other_t tail[];",
            )
            .replace("tail[0] = a[4];", "tail[0] = '{3, 2.5};");
        let error = run_dpi(&bad, c, false).unwrap_err();
        assert!(error.contains("not assignment compatible"), "{error}");
    }

    #[cfg(unix)]
    #[test]
    fn dpi_cast_record_arguments_keep_nominal_types_and_evaluate_once() {
        let sv = r#"module top;
    typedef struct { int n; real scale; } item_t;
    import "DPI-C" context function int read_pair(input item_t a[7:8]);
    item_t items[2];
    int calls;
    function automatic int pick();
        ++calls;
        return 1;
    endfunction
    initial begin
        typedef item_t alias_t;
        items[1] = '{2, 1.5};
        if (read_pair({alias_t'(items[pick()]), item_t'('{3, 2.5})}) != 23 || calls != 1)
            $fatal(1, "record cast");
        $display("PASS");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
int read_pair(const item_t *a) {
    return a[0].scale == 1.5 && a[1].scale == 2.5 ? 10 * a[0].n + a[1].n : -1;
}"#;
        for four_state in [false, true] {
            run_dpi(sv, c, four_state).unwrap();
        }
        // A separate declaration with the same fields is not an alias.
        let other = sv.replace(
            "item_t items[2];",
            "typedef struct { int n; real scale; } other_t; other_t items[2];",
        );
        let error = run_dpi(&other, c, false).unwrap_err();
        assert!(
            error.contains("cast applied to an unpacked structure"),
            "{error}"
        );
    }

    #[cfg(unix)]
    #[test]
    fn dpi_concatenated_records_keep_order_and_dynamic_lengths() {
        let sv = r#"module top;
    typedef struct { int n; real scale; } item_t;
    typedef struct { item_t row[5:4]; } batch_t;
    import "DPI-C" context function int read_pair(input item_t a[7:8]);
    import "DPI-C" function int direct_pair(input item_t a[7:8]);
    batch_t b;
    item_t q[$], tail[1];
    initial begin
        b.row[5] = '{2, 1.5};
        b.row[4] = '{3, 2.5};
        tail[0] = b.row[4];
        q.push_back(b.row[5]);
        if (read_pair({q, tail}) != 23 || direct_pair({b.row}) != 23)
            $fatal(1, "record array order");
        if (direct_pair({b.row[5], tail[0]}) != 23 || read_pair({b.row[5:5], tail}) != 23)
            $fatal(1, "record array elements");
        $display("PASS");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
int read_pair(const item_t *a) {
    return a[0].scale == 1.5 && a[1].scale == 2.5 ? 10 * a[0].n + a[1].n : -1;
}
int direct_pair(const item_t *a) { return read_pair(a); }"#;
        for four_state in [false, true] {
            run_dpi(sv, c, four_state).unwrap();
        }
    }

    #[cfg(unix)]
    #[test]
    fn dpi_concatenated_records_check_the_complete_argument() {
        let sv = r#"module top;
    typedef struct { int n; real scale; } item_t;
    import "DPI-C" function void accept_pair(input item_t a[2]);
    item_t tail[1], q[$];
    initial accept_pair({q, tail});
endmodule"#;
        let c = r#"typedef struct { int n; double scale; } item_t;
void accept_pair(const item_t *a) { (void)a; }"#;
        let error = run_dpi(&sv.replace("{q, tail}", "{tail}"), c, false).unwrap_err();
        assert!(error.contains("concatenation of 1 element"), "{error}");
        let error = run_dpi(
            &sv.replace("input", "output"),
            &c.replace("const ", ""),
            false,
        )
        .unwrap_err();
        assert!(error.contains("writable argument"), "{error}");
    }

    #[cfg(unix)]
    #[test]
    fn dpi_fixed_record_expressions_evaluate_only_the_selected_array() {
        let sv = r#"module top;
    typedef struct { int n; real scale = 1.25; } item_t;
    typedef item_t pair_t[5:4];
    typedef struct { int tag; item_t row[5:4]; } batch_t;
    batch_t batches[2];
    pair_t other;
    item_t ascending[0:1];
    bit choose;
    int indices, calls;
    function automatic int slot();
        ++indices;
        return 1;
    endfunction
    function automatic pair_t fresh();
        ++calls;
        return other;
    endfunction
    import "DPI-C" context function int read_fixed(input item_t a[7:8]);
    import "DPI-C" context function int read_open(input item_t a[]);
    initial begin
        batches[1].row[5].n = 2;
        batches[1].row[4].n = 3;
        other[5].n = 5;
        other[4].n = 7;
        choose = 1;
        if (read_fixed(choose ? batches[slot()].row : fresh()) != 23 ||
            indices != 1 || calls != 0) $fatal(1, "selected field");
        if (read_fixed(pair_t'(batches[slot()].row)) != 23 ||
            indices != 2) $fatal(1, "cast");
        if (read_open(choose ? batches[slot()].row : ascending) != 23 ||
            indices != 3 || calls != 0) $fatal(1, "open member");
        choose = 0;
        ascending[0].n = 5;
        ascending[1].n = 7;
        if (read_open(choose ? batches[slot()].row : ascending) != 57 ||
            indices != 3) $fatal(1, "conditional bounds");
        if (read_open(choose ? fresh() : batches[slot()].row) != 23 ||
            indices != 4 || calls != 0) $fatal(1, "open array");
        if (read_fixed(choose ? batches[slot()].row : fresh()) != 57 ||
            indices != 4 || calls != 1) $fatal(1, "selected function");
        $display("PASS");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
int read_fixed(const item_t *a) {
    return a[0].scale == 1.25 && a[1].scale == 1.25 ? 10 * a[0].n + a[1].n : -1;
}
int read_open(const svOpenArrayHandle a) {
    if (svDimensions(a) != 1 || svLeft(a, 1) != 5 || svRight(a, 1) != 4) return -2;
    const item_t *l = svGetArrElemPtr1(a, 5), *r = svGetArrElemPtr1(a, 4);
    return l && r ? 10 * l->n + r->n : -3;
}"#;
        for four_state in [false, true] {
            run_dpi(sv, c, four_state).unwrap();
        }
    }

    #[cfg(unix)]
    #[test]
    fn dpi_conditional_record_arrays_use_the_declared_element_layout() {
        let sv = r#"module top;
    typedef struct { int tag; real x; } item_t;
    item_t a[6:5], b[6:5], q[$], r[$];
    logic pick;
    import "DPI-C" context function int inspect(input item_t words[], input int left);
    initial begin
        a = '{'{11, 1.25}, '{12, 2.5}};
        b = '{'{11, 1.25}, '{12, 3.5}};
        q = a;
        r = b;
        pick = 1'bx;
        if (!inspect(pick ? a : b, 6)) $fatal(1, "fixed array");
        if (!inspect(pick ? q : r, 0)) $fatal(1, "queue");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
int inspect(const svOpenArrayHandle words, int left) {
    if (svLeft(words, 1) != left || svSize(words, 1) != 2) return 0;
    const item_t *a = svGetArrElemPtr1(words, left);
    const item_t *b = svGetArrElemPtr1(words, left == 6 ? 5 : 1);
    return a && b && a->tag == 11 && a->x == 1.25 && b->tag == 0 && b->x == 0;
}"#;
        run_dpi(sv, c, true).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn dpi_array_parameters_keep_ambiguous_element_masks() {
        let sv = r#"module Consumer #(parameter logic [7:0] DATA[5:3] = '{1,2,3});
    import "DPI-C" context function int inspect(input logic [7:0] values[]);
    initial begin
        if (!inspect(DATA)) $fatal(1, "parameter conditional");
        $display("PASS");
    end
endmodule
module top;
    typedef logic [7:0] row_t[5:3];
    localparam row_t a = '{11,12,13}, b = '{11,14,9};
    Consumer #(.DATA(1'bx ? a : b)) c();
endmodule"#;
        let c = r#"#include "sv_dpi.h"
int inspect(const svOpenArrayHandle a) {
    const svLogicVecVal *p = svGetArrElemPtr1(a, 5);
    const svLogicVecVal *q = svGetArrElemPtr1(a, 4);
    const svLogicVecVal *r = svGetArrElemPtr1(a, 3);
    return p && q && r && p->aval == 11 && !p->bval
        && (q->aval & q->bval & 255) == 255 && (r->aval & r->bval & 255) == 255;
}"#;
        run_dpi(sv, c, true).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn dpi_array_parameters_retain_typedef_bounds_during_initialization() {
        let sv = r#"module top;
    typedef int row_t[5:3];
    localparam row_t a = '{11,12,13}, b = '{21,22,23};
    localparam row_t selected = 1'b0 ? a : b;
    const row_t saved = a;
    import "DPI-C" context function int read_row(input int words[]);
    if (1) begin: g
        localparam row_t outer = a;
        if (1) begin: nested
            localparam row_t copied = outer;
            localparam int value = copied[4];
            initial begin
                if (read_row(copied) != 111213 || value != 12) $fatal(1, "generated");
            end
        end
    end
    initial begin
        if (read_row(selected) != 212223) $fatal(1, "parameter");
        if (read_row(saved) != 111213) $fatal(1, "initializer");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
int read_row(const svOpenArrayHandle a) {
    if (svLeft(a, 1) != 5 || svRight(a, 1) != 3) return -1;
    int *p = svGetArrayPtr(a);
    return p ? p[2] * 10000 + p[1] * 100 + p[0] : -1;
}"#;
        for four_state in [false, true] {
            run_dpi(sv, c, four_state).unwrap();
        }
    }

    #[cfg(unix)]
    #[test]
    fn dpi_conditional_arrays_keep_property_bounds_on_either_arm() {
        let sv = r#"module top;
    typedef int row_t[5:3];
    class C;
        row_t words;
    endclass
    C h;
    int calls;
    row_t other;
    function automatic logic pick(input logic value);
        ++calls;
        return value;
    endfunction
    import "DPI-C" function int read_row(input int row[]);
    initial begin
        h = new;
        h.words = row_t'{5:11, 3:13, default:12};
        other = '{21,22,23};
        if (read_row(pick(1) ? h.words : other) != 111213) $fatal(1, "left");
        if (read_row(pick(0) ? other : h.words) != 111213) $fatal(1, "right");
        if (read_row(pick(1) ? row_t'{21,22,23} : h.words) != 212223)
            $fatal(1, "pattern");
        if (calls != 3) $fatal(1, "predicate calls");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
int read_row(const svOpenArrayHandle a) {
    int *p = svGetArrayPtr(a);
    if (!p || svLeft(a,1) != 5 || svRight(a,1) != 3) return -1;
    return p[2]*10000 + p[1]*100 + p[0];
}"#;
        for four_state in [false, true] {
            run_dpi(sv, c, four_state).unwrap();
        }
    }

    #[cfg(unix)]
    #[test]
    fn dpi_open_array_expressions_preserve_class_and_row_bounds() {
        let sv = r#"module top;
    typedef int row_t[5:3];
    typedef int seq_t[];
    class packet;
        row_t words;
    endclass
    function automatic seq_t make_values();
        seq_t data;
        data = new[2];
        data[1] = 41;
        return data;
    endfunction
    import "DPI-C" context function int read_seq(input int data[]);
    import "DPI-C" context function int edit(inout int data[]);
    int rows[][5:3];
    int calls;
    function automatic int index();
        calls++;
        return 1;
    endfunction
    initial begin
        packet p;
        p = new();
        p.words[4] = 41;
        rows = new[2];
        rows[1][4] = 41;
        if (edit(p.words) != 42 || p.words[4] != 42) $fatal(1, "property");
        if (edit(rows[index()]) != 42 || calls != 1 || rows[1][4] != 42)
            $fatal(1, "selected row");
        if (read_seq(make_values()) != 41) $fatal(1, "function result");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
int read_seq(const svOpenArrayHandle h) {
    int *p = svGetArrElemPtr1(h, 1);
    return p && svLeft(h, 1) == 0 && svRight(h, 1) == 1 ? *p : -1;
}
int edit(svOpenArrayHandle h) {
    int *p = svGetArrElemPtr1(h, 4);
    return p && svLeft(h, 1) == 5 && svRight(h, 1) == 3 ? ++*p : -1;
}"#;
        for four_state in [false, true] {
            run_dpi(sv, c, four_state).unwrap();
        }
    }

    #[cfg(unix)]
    #[test]
    fn dpi_open_packed_arguments_normalize_nonzero_bounds() {
        let sv = r#"module top;
    logic [-4:36] data;
    bit [45:9] flags;
    import "DPI-C" function int edit(inout logic [] a, inout bit [] b);
    initial begin
        data = 41'h15_8765_3210;
        flags = 37'h13_7654_3210;
        if (edit(data, flags) != 0) $fatal(1, "incorrect DPI vector");
        if (data !== 41'h05_8765_3211 || flags !== 37'h03_7654_3211)
            $fatal(1, "copy-out from normalized vectors");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
int edit(const svOpenArrayHandle a, const svOpenArrayHandle b) {
    svLogicVecVal *x = svGetArrayPtr(a);
    svBitVecVal *y = svGetArrayPtr(b);
    if (!x || !y || svDimensions(a) || svDimensions(b) ||
        svLeft(a, 0) != 40 || svRight(a, 0) != 0 ||
        svLeft(b, 0) != 36 || svRight(b, 0) != 0) return 1;
    if (x[0].aval != 0x87653210u || (x[1].aval & 0x1ff) != 0x15 ||
        x[0].bval || (x[1].bval & 0x1ff) ||
        y[0] != 0x76543210u || (y[1] & 0x1f) != 0x13) return 2;
    svPutBitselLogic(x, 36, sv_0);
    svPutBitselLogic(x, 0, sv_1);
    svPutBitselBit(y, 36, sv_0);
    svPutBitselBit(y, 0, sv_1);
    return 0;
}"#;
        for four_state in [false, true] {
            run_dpi(sv, c, four_state).unwrap();
        }
    }

    #[cfg(unix)]
    #[test]
    fn dpi_queue_outputs_keep_indices_relative_to_the_original_end() {
        let sv = r#"module top;
    int q[$];
    import "DPI-C" context task edit(inout int a, output int b);
    export "DPI-C" task tick;
    task automatic tick();
        #1;
        q[0] = 77;
        q.push_back(78);
    endtask
    initial begin
        q = '{20,21,22,23};
        if ($bits(q[(($))]) != 32) $fatal(1, "queue element type");
        edit(q[$-1], q[$-2]);
        if ($time != 1 || q.size() != 5 || q[0] != 77 || q[1] != 41 ||
            q[2] != 40 || q[3] != 23 || q[4] != 78)
            $fatal(1, "indices relative to the end of the queue");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
int edit(int *a, int *b) {
    if (*a != 22 || tick()) return 1;
    *a = 40;
    *b = 41;
    return 0;
}"#;
        for four_state in [false, true] {
            run_dpi(sv, c, four_state).unwrap();
        }
    }

    #[cfg(unix)]
    #[test]
    fn dpi_open_arrays_distinguish_slices_and_part_selects() {
        let sv = r#"module top;
    import "DPI-C" context function int edit(inout bit [] bits);
    import "DPI-C" context function int read_row(input int data[]);
    import "DPI-C" function int bump(inout int data[]);
    import "DPI-C" context function void bump_fixed(inout int data[1:0]);
    bit [79:0] x;
    int bank[2][5:3];
    int calls;
    function automatic int row();
        calls++;
        return 1;
    endfunction
    initial begin
        x = '1;
        bank[1][4] = 41;
        bank[1][3] = 99;
        if (!edit(x[59:20]) || x != {20'hfffff, 40'd17, 20'hfffff})
            $fatal(1, "part-select");
        if (!read_row(bank[1][5:3])) $fatal(1, "full slice");
        if (!bump(bank[1][5:4]) || bank[1][4] != 42 || bank[1][3] != 99)
            $fatal(1, "slice");
        if (!bump(bank[row()][5:4]) || bank[1][4] != 43 || calls != 1)
            $fatal(1, "selected slice");
        bump_fixed(bank[row()][4:3]);
        if (calls != 2 || bank[1][4] != 44 || bank[1][3] != 100 || bank[1][5] != 0)
            $fatal(1, "selected slice with fixed bounds");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
int edit(svOpenArrayHandle h) {
    svBitVecVal *p = svGetArrayPtr(h);
    if (!p || svDimensions(h) || svLeft(h, 0) != 39 || svRight(h, 0) != 0 ||
        p[0] != ~0U || (p[1] & 255) != 255) return 0;
    p[0] = 17;
    p[1] = 0;
    return 1;
}
int bump(svOpenArrayHandle h) {
    int *p = svGetArrElemPtr1(h, 1);
    if (!p || svLeft(h, 1) != 0 || svRight(h, 1) != 1) return 0;
    ++*p;
    return 1;
}
void bump_fixed(int *data) {
    ++data[0];
    ++data[1];
}
int read_row(const svOpenArrayHandle h) {
    int *p = svGetArrElemPtr1(h, 1);
    return p && *p == 41 && svLeft(h, 1) == 0 && svRight(h, 1) == 2;
}"#;
        for four_state in [false, true] {
            run_dpi(sv, c, four_state).unwrap();
        }
    }

    #[cfg(unix)]
    #[test]
    fn dpi_open_array_task_captures_selected_logic_row_before_callback() {
        let sv = r#"module top;
    logic [36:0] rows[2][5:3];
    int sel, calls;
    function automatic int index();
        ++calls;
        return sel;
    endfunction
    import "DPI-C" context task edit(inout logic [] v[]);
    export "DPI-C" task later;
    task automatic later();
        #2;
        sel = 0;
        rows[0][4] = 77;
        rows[1][4] = 88;
    endtask
    initial begin
        sel = 1;
        rows[1][4] = {5'b1x10z, 32'd41};
        edit(rows[index()]);
        if ($time != 2 || sel != 0 || calls != 1 || rows[0][4] !== 77 ||
            rows[1][4] !== {5'bx0z11, 32'd42} || rows[1][5] !== 'x)
            $fatal(1, "late select");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
int edit(svOpenArrayHandle h) {
    svLogicVecVal *p = svGetArrElemPtr1(h, 4);
    if (!p || svLeft(h, 1) != 5 || svRight(h, 1) != 3 || svSize(h, 0) != 37 ||
        p[0].aval != 41 || (p[1].bval & 31) != 9) return 0;
    if (later()) return 1;
    ++p[0].aval;
    p[1] = (svLogicVecVal){19, 20};
    return 0;
}"#;
        run_dpi(sv, c, true).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn dpi_open_chandle_arrays_preserve_rows_across_callbacks() {
        let sv = r#"module top;
    typedef chandle row_t[5:4];
    row_t data[2];
    import "DPI-C" function chandle token(input int id);
    import "DPI-C" function int inspect(input chandle items[]);
    import "DPI-C" context task swap_handles(inout chandle items[]);
    export "DPI-C" task pause_here;
    task automatic pause_here();
        #1;
        data[0][4] = token(3);
    endtask
    initial begin
        data[1][5] = token(2);
        if (!inspect(data[1])) $fatal(1, "input");
        swap_handles(data[1]);
        if ($time != 1 || data[1][5] != null || data[1][4] != token(2) ||
            data[0][4] != token(3)) $fatal(1, "chandle copy-out");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
static char tokens[4];
void *token(int id) { return &tokens[id]; }
int inspect(const svOpenArrayHandle items) {
    void **p = svGetArrElemPtr1(items, 5);
    void **q = svGetArrElemPtr1(items, 4);
    return svLeft(items, 1) == 5 && svRight(items, 1) == 4 &&
           p && q && *p == token(2) && !*q;
}
int swap_handles(const svOpenArrayHandle items) {
    if (!inspect(items) || pause_here()) return 1;
    void **p = svGetArrElemPtr1(items, 5);
    void **q = svGetArrElemPtr1(items, 4);
    *q = *p;
    *p = 0;
    return 0;
}"#;
        for four_state in [false, true] {
            run_dpi(sv, c, four_state).unwrap();
        }
    }

    #[cfg(unix)]
    #[test]
    fn dpi_constant_slices_clip_both_ends_without_crossing_rows() {
        let sv = r#"module top;
    int down[3][4:2], up[3][-2:0];
    int calls;
    function automatic int row();
        calls++;
        return 1;
    endfunction
    import "DPI-C" context task edit(inout int a[], inout int b[3], inout int out_of_range[]);
    export "DPI-C" task tick;
    task automatic tick();
        #1;
        down[1][2] = 93;
        up[1][-2] = 94;
    endtask
    initial begin
        down[0][2] = 35;
        down[2][4] = 37;
        down[1] = '{10, 11, 12};
        up[1] = '{20, 21, 22};
        up[2][-2] = 36;
        edit(down[row()][5:3], up[row()][1:-1], down[2][6:5]);
        if ($time != 1 || calls != 2 || down[0][2] != 35 || up[2][-2] != 36 ||
            down[2][4] != 37 ||
            down[1][4] != 51 || down[1][3] != 52 || down[1][2] != 93 ||
            up[1][0] != 61 || up[1][-1] != 62 || up[1][-2] != 94)
            $fatal(1, "constant range crossed a row");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
int edit(const svOpenArrayHandle h, int *b, const svOpenArrayHandle invalid) {
    int *a = svGetArrayPtr(h);
    int *empty = svGetArrayPtr(invalid);
    if (!empty || svSize(invalid, 1) != 2 || empty[0] || empty[1]) return 1;
    if (!a || svLeft(h, 1) != 0 || svRight(h, 1) != 2 ||
        a[0] != 0 || a[1] != 10 || a[2] != 11 ||
        b[0] != 0 || b[1] != 22 || b[2] != 21) return 1;
    if (tick()) return 1;
    empty[0] = 71;
    empty[1] = 72;
    for (int i = 0; i < 3; i++) {
        a[i] = 50 + i;
        b[i] = 60 + i;
    }
    return 0;
}"#;
        for four_state in [false, true] {
            run_dpi(sv, c, four_state).unwrap();
        }
    }

    #[cfg(unix)]
    #[test]
    fn dpi_indexed_slices_capture_and_clip_each_row_across_a_callback() {
        let sv = r#"module top;
    typedef struct { int data[3][3:0]; int tail; } packet_t;
    class Holder;
        packet_t item;
    endclass
    Holder h, saved;
    int rows[3][3:0];
    int start, row_calls, pos_calls;
    int unsigned col;
    longint unsigned wide;
    import "DPI-C" function void wrap(inout int a[], inout int b[2]);
    function automatic int row();
        row_calls++;
        return 1;
    endfunction
    function automatic int pos();
        pos_calls++;
        return start;
    endfunction
    import "DPI-C" context task edit(inout int a[], inout int b[2]);
    export "DPI-C" task tick;
    task automatic tick();
        #1;
        start = 2;
        rows[1][3] = 77;
        h.item.tail = 19;
        h = new;
    endtask
    initial begin
        h = new;
        saved = h;
        h.item.data[1][0] = 4;
        h.item.data[2][3] = 23;
        rows[1][0] = 6;
        rows[2][3] = 31;
        start = 0;
        edit(h.item.data[row()][pos() -: 2], rows[row()][pos() -: 2]);
        if ($time != 1 || row_calls != 2 || pos_calls != 2 ||
            saved.item.data[1][0] != 41 || saved.item.data[2][3] != 23 ||
            saved.item.tail != 19 || h.item.data[1][0] != 0 ||
            rows[1][0] != 61 || rows[1][3] != 77 || rows[2][3] != 31)
            $fatal(1, "indexed slice crossed a row or repeated a call");
        // An unsigned base of zero overlaps the signed lower limit
        // for +: 2. A large base must not wrap into the row at bit stride 32.
        col = 0;
        saved.item.data[1][col +: 2] = '{71, 72};
        col = 32'h40000000;
        saved.item.data[1][col +: 2] = '{81, 82};
        if (saved.item.data[1][1] != 71 || saved.item.data[1][0] != 72)
            $fatal(1, "unsigned slice bounds");
        // Each addition wraps at the width of the original expression.
        col = 32'hffff_ffff;
        wide = 64'hffff_ffff_ffff_ffff;
        wrap(saved.item.data[1][(col + 1) +: 2], rows[1][(wide + 1) +: 2]);
        if (saved.item.data[1][1] != 73 || rows[1][0] != 63)
            $fatal(1, "index widened before arithmetic");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
void wrap(const svOpenArrayHandle a, int *b) {
    int *data = svGetArrayPtr(a);
    if (data && data[0] == 71 && data[1] == 72 && b[1] == 61) {
        data[0] = 73;
        b[1] = 63;
    }
}
int edit(const svOpenArrayHandle a, int *b) {
    int *data = svGetArrayPtr(a);
    if (!data || svLeft(a, 1) != 0 || svRight(a, 1) != 1 ||
        data[0] != 4 || data[1] != 0 || b[0] != 6 || b[1] != 0) return 1;
    if (tick()) return 1;
    data[0] = 41; data[1] = 42;
    b[0] = 61; b[1] = 62;
    return 0;
}"#;
        for four_state in [false, true] {
            run_dpi(sv, c, four_state).unwrap();
        }
    }

    #[cfg(unix)]
    #[test]
    fn dpi_single_element_float_slices_preserve_the_returned_bits() {
        let sv = r#"module top;
    real values[5:3];
    shortreal weights[2:4];
    int start;
    import "DPI-C" function void edit(inout real src[], output shortreal dst[1]);
    initial begin
        start = 4;
        values[5] = 6.25;
        values[4] = -1.5;
        values[3] = 0.5;
        weights[2] = 2.75;
        weights[3] = -1.0;
        weights[4] = 4.5;
        edit(values[start +: 1], weights[start - 1 -: 1]);
        if (values[5] != 6.25 || values[4] != -3.25 || values[3] != 0.5 ||
            weights[2] != 2.75 || $shortrealtobits(weights[3]) != 32'h8000_0000 ||
            weights[4] != 4.5)
            $fatal(1, "one-element slice %f %h", values[4], $shortrealtobits(weights[3]));
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
void edit(const svOpenArrayHandle src, float *dst) {
    double *p = svGetArrayPtr(src);
    if (!p || svSize(src, 1) != 1 || p[0] != -1.5) return;
    p[0] = -3.25;
    dst[0] = -0.0f;
}"#;
        for four_state in [false, true] {
            run_dpi(sv, c, four_state).unwrap();
        }
    }

    #[cfg(unix)]
    #[test]
    fn dpi_unpacked_slices_at_signed_index_limits() {
        let sv = r#"module top;
    import "DPI-C" function void edit(inout int a[], inout int b[]);
    int high[2147483647:2147483644], low[-2147483648:-2147483645];
    int hi, lo, first[4], second[4];
    longint above, below;
    initial begin
        high = '{1,2,3,4};
        low = '{5,6,7,8};
        hi = 2147483647;
        lo = -2147483648;
        edit(high[hi -: 2], low[lo +: 2]);
        first = high;
        second = low;
        if (first[0] != 11 || first[1] != 12 || first[2] != 3 || first[3] != 4 ||
            second[0] != 15 || second[1] != 16 || second[2] != 7 || second[3] != 8)
            $fatal(1, "slice at signed boundary");
        // Evaluate the int arithmetic before widening for the overlap checks.
        edit(high[(lo - 1) -: 2], low[(hi + 1) +: 2]);
        first = high;
        second = low;
        if (first[0] != 21 || first[1] != 22 || second[0] != 25 || second[1] != 26)
            $fatal(1, "wrapped index");

        // Only the second element of each slice lies in the array.
        above = 64'sd2147483648;
        below = -64'sd2147483649;
        edit(high[above -: 2], low[below +: 2]);
        first = high;
        second = low;
        if (first[0] != 31 || first[1] != 22 || second[0] != 35 || second[1] != 26)
            $fatal(1, "partially overlapping slice");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
void edit(const svOpenArrayHandle a, const svOpenArrayHandle b) {
    int *x = svGetArrayPtr(a);
    int *y = svGetArrayPtr(b);
    if (!x || !y || svSize(a, 1) != 2 || svSize(b, 1) != 2) return;
    for (int i = 0; i < 2; ++i) {
        x[i] += 10;
        y[i] += 10;
    }
}"#;
        for four_state in [false, true] {
            run_dpi(sv, c, four_state).unwrap();
        }
    }

    #[cfg(unix)]
    #[test]
    fn dpi_timed_property_slices_keep_original_storage_and_refresh_neighbors() {
        let sv = r#"module top;
    int first_index, flag_index;
    class Holder;
        int data[2][6:3]; logic [8:0] flags[-2:1]; int tail;
    endclass
    Holder h, saved, other;
    int owner_calls, index_calls, start;
    function automatic Holder owner();
        owner_calls++;
        return h;
    endfunction
    function automatic int pos();
        index_calls++;
        return start;
    endfunction
    import "DPI-C" context task edit(inout int data[5:4], inout logic [8:0] flags[]);
    export "DPI-C" task switch_owner;
    task automatic switch_owner();
        #1;
        h.data[1][3] = 17;
        h.flags[1] = 9'd23;
        h.tail = 41;
        start = 0;
        h = other;
    endtask
    initial begin
        first_index = 5;
        flag_index = -1;
        h = new;
        saved = h;
        other = new;
        other.data[1][4] = -11;
        start = 1;
        h.data[0][4] = 77;
        h.data[1][4] = 10;
        h.data[1][5] = -3;
        h.flags[-1] = 9'b1x00z0110;
        h.flags[0] = 9'd25;
        edit(owner().data[pos()][first_index -: 2], owner().flags[flag_index +: 2]);
        if ($time != 1 || owner_calls != 2 || index_calls != 1 ||
            saved.data[1][4] != 11 || saved.data[1][5] != -3 ||
            saved.data[1][3] != 17 || saved.tail != 41 || saved.data[0][4] != 77 ||
            saved.flags[-1] !== 9'b1x00z0110 || saved.flags[0] !== 9'b1000x01z1 ||
            saved.flags[1] !== 9'd23 || h.data[1][4] != -11)
            $fatal(1, "copy-out to array slices");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
int edit(int *data, const svOpenArrayHandle flags) {
    svLogicVecVal word;
    if (svLeft(flags, 1) != 0 || svRight(flags, 1) != 1) return 1;
    svGetLogicArrElem1VecVal(&word, flags, 0);
    if (word.aval != 0x186 || word.bval != 0x90 ||
        data[0] != 10 || data[1] != -3) return 1;
    if (switch_owner()) return 1;
    word.aval = 0x115;
    word.bval = 0x12;
    svPutLogicArrElem1VecVal(flags, &word, 1);
    ++data[0];
    return 0;
}"#;
        run_dpi(sv, c, true).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn dpi_reversed_slices_preserve_order_across_a_timed_callback() {
        let sv = r#"module top;
    typedef struct { int data[2][5:3]; shortreal scale[5:3]; int tail; } packet_t;
    class Holder;
        packet_t item;
    endclass
    Holder h, saved;
    int rows[2][5:3];
    int row, owners, indices;
    function automatic Holder owner();
        owners++;
        return h;
    endfunction
    function automatic int idx();
        indices++;
        return row;
    endfunction
    import "DPI-C" context task edit(inout int a[], inout int b[4:3], inout shortreal c[]);
    export "DPI-C" task move;
    task automatic move();
        #1;
        row = 0;
        h.item.data[1][5] = 57;
        h.item.scale[5] = 0.5;
        h.item.tail = 7;
        h = new;
    endtask
    initial begin
        h = new;
        saved = h;
        row = 1;
        h.item.data[1][3] = 31;
        h.item.data[1][4] = 41;
        h.item.scale[3] = 1.25;
        h.item.scale[4] = 2.75;
        rows[1][3] = 33;
        rows[1][4] = 43;
        edit(owner().item.data[idx()][3:4], rows[idx()][3:4], h.item.scale[3:4]);
        if ($time != 1 || owners != 1 || indices != 2 ||
            saved.item.data[1][3] != 32 || saved.item.data[1][4] != 42 ||
            saved.item.data[1][5] != 57 || saved.item.tail != 7 ||
            saved.item.scale[3] != 1.5 || saved.item.scale[4] != 3.0 ||
            saved.item.scale[5] != 0.5 || rows[1][3] != 34 || rows[1][4] != 44 ||
            h.item.data[0][3] != 0 || rows[0][4] != 0)
            $fatal(1, "reversed array slice");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
int edit(const svOpenArrayHandle a, int *b, const svOpenArrayHandle c) {
    int *p = svGetArrayPtr(a);
    float *q = svGetArrayPtr(c);
    if (!q || q[0] != 1.25f || q[1] != 2.75f) return 1;
    if (!p || svLeft(a, 1) != 0 || svRight(a, 1) != 1 ||
        p[0] != 31 || p[1] != 41 || b[0] != 43 || b[1] != 33) return 1;
    if (move()) return 1;
    ++p[0]; ++p[1];
    ++b[0]; ++b[1];
    q[0] += 0.25f; q[1] += 0.25f;
    return 0;
}"#;
        for four_state in [false, true] {
            run_dpi(sv, c, four_state).unwrap();
        }
    }

    #[cfg(unix)]
    #[test]
    fn dpi_queue_slices_keep_their_selected_range_across_a_callback() {
        let sv = r#"module top;
    class Holder;
        int data[$:5];
    endclass
    Holder h, saved;
    int q[$];
    int left, right, owners, bounds;
    function automatic Holder owner();
        ++owners;
        return h;
    endfunction
    function automatic int bound(input int n);
        ++bounds;
        return n;
    endfunction
    import "DPI-C" context task edit(inout int a[], inout int b[4:3], inout int c[]);
    export "DPI-C" task advance;
    task automatic advance();
        #1;
        h.data[0] = 81;
        h.data[2] = 82;
        h.data.push_back(85);
        q[2] = 77;
        left = 0;
        right = 0;
        h = new;
    endtask
    initial begin
        h = new;
        saved = h;
        h.data = '{10, 11, 12, 13};
        q = '{20, 21, 22};
        left = 1;
        right = 2;
        edit(owner().data[bound(left):bound(right)], q[-1:1], saved.data[3:1]);
        if ($time != 1 || owners != 1 || bounds != 2 || h.data.size() != 0 ||
            saved.data.size() != 5 || saved.data[0] != 81 || saved.data[1] != 31 ||
            saved.data[2] != 32 || saved.data[3] != 13 || saved.data[4] != 85 ||
            q.size() != 3 || q[0] != 40 || q[1] != 41 || q[2] != 77)
            $fatal(1, "queue slice copy-out");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
int edit(const svOpenArrayHandle a, int *b, const svOpenArrayHandle c) {
    int *p = svGetArrayPtr(a);
    if (!p || svLeft(a, 1) != 0 || svRight(a, 1) != 1 || svSize(c, 1) != 0 ||
        p[0] != 11 || p[1] != 12 || b[0] != 21 || b[1] != 20) return 1;
    if (advance()) return 1;
    p[0] = 31; p[1] = 32;
    b[0] = 41; b[1] = 40;
    return 0;
}"#;
        for four_state in [false, true] {
            run_dpi(sv, c, four_state).unwrap();
        }
    }

    #[cfg(unix)]
    #[test]
    fn dpi_generated_record_rows_survive_a_timed_callback() {
        let source = r#"typedef struct { int n = 7; real m = 1.25; } item_t;
module top;
    for (genvar i = 0; i < 2; i++) begin : g
        item_t a[4:2][6:5];
    end
    if (1) begin : \g.x
        item_t a[4:2][6:5];
    end
    import "DPI-C" context task edit(inout item_t values[][]);
    export "DPI-C" task tick;
    int calls;
    function automatic int base();
        calls++;
        return 4;
    endfunction
    task automatic tick();
        #2;
        g[1].a[4][6].n = 90;
        g[1].a[3][6].n = 91;
        g[1].a[2][6].n = 92;
    endtask
    initial begin
        int row, col;
        #1;
        row = 4;
        col = 6;
        g[1].a[row][col].n = 10;
        g[1].a[3][6].n = 11;
        \g.x .a[4][6].n = 65;
        edit(g[1].a[base() -: 2]);
        if ($time != 3 || calls != 1 ||
            g[1].a[row][col].n != 70 || g[1].a[3][6].n != 71 ||
            g[1].a[2][6].n != 92 || \g.x .a[4][6].n != 65)
            $fatal(1, "generated array writeback");
        $display("PASS");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
int edit(const svOpenArrayHandle h) {
    if (svDimensions(h) != 2 || svLeft(h, 1) != 0 || svRight(h, 1) != 1 ||
        svLeft(h, 2) != 6 || svRight(h, 2) != 5 || tick()) return 1;
    for (int i = 0; i < 2; ++i) {
        item_t *item = svGetArrElemPtr2(h, i, 6);
        if (!item || item->n != 10 + i) return 1;
        item->n = 70 + i;
    }
    return 0;
}"#;
        for fields in [
            "int n; int m;",
            "int n = 7; real m = 1.25;",
            "int n; string m;",
        ] {
            let sv = source.replace("int n = 7; real m = 1.25;", fields);
            for four_state in [false, true] {
                run_dpi(&sv, c, four_state).unwrap();
            }
        }
    }

    #[cfg(unix)]
    #[test]
    fn dpi_fixed_record_slices_keep_order_and_clip_writeback_after_a_callback() {
        let sv = r#"module top;
    typedef struct { int n = 7; real weight = 2.5; } item_t;
    item_t down[4:2][6:5], up[-2:0];
    int calls;
    function automatic int start();
        calls++;
        return 5;
    endfunction
    import "DPI-C" context task edit(inout item_t a[][], inout item_t b[8:7]);
    export "DPI-C" task tick;
    task automatic tick();
        #2;
        down[2][6].n = 92;
        up[-2].n = 90;
    endtask
    initial begin
        down[4][6].n = 10;
        down[3][6].n = 11;
        down[3][5].weight = 9.5;
        up[-1].n = 20;
        up[0].n = 21;
        edit(down[start() -: 3], up[0 -: 2]);
        if (calls != 1 || $time != 2 ||
            down[4][6].n != 51 || down[3][6].n != 52 || down[2][6].n != 92 ||
            down[3][5].weight != 8.5 || down[4][5].weight != 2.5 ||
            up[-2].n != 90 || up[-1].n != 61 || up[0].n != 60)
            $fatal(1, "fixed record slice");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
int edit(const svOpenArrayHandle h, item_t *b) {
    if (svDimensions(h) != 2 || svLeft(h, 1) != 0 || svRight(h, 1) != 2 ||
        svLeft(h, 2) != 6 || svRight(h, 2) != 5 ||
        b[0].n != 21 || b[1].n != 20) return 1;
    if (tick()) return 1;
    const int expected[] = {7, 10, 11};
    for (int i = 0; i < 3; i++) {
        item_t *v = svGetArrElemPtr2(h, i, 6);
        if (!v || v->n != expected[i] || v->weight != 2.5) return 1;
        v->n = 50 + i;
    }
    item_t *last = svGetArrElemPtr2(h, 2, 5);
    if (!last || last->weight != 9.5) return 1;
    last->weight = 8.5;
    b[0].n = 60;
    b[1].n = 61;
    return 0;
}"#;
        for four_state in [false, true] {
            run_dpi(sv, c, four_state).unwrap();
        }
    }

    #[cfg(unix)]
    #[test]
    fn dpi_array_slices_reject_writes_through_const_ref() {
        let sv = r#"module top;
    typedef struct { int n; real scale; } item_t;
    item_t source[4:2];
    import "DPI-C" context task edit(inout item_t row[2:1]);
    task automatic pass(const ref item_t v[4:2], input int i);
        edit(v[i -: 2]);
    endtask
    initial pass(source, 4);
endmodule"#;
        let c = r#"#include "sv_dpi.h"
int edit(item_t *row) { return 0; }"#;
        let error = run_dpi(sv, c, true).unwrap_err();
        assert!(
            error.contains("const ref argument cannot be written"),
            "{error}"
        );
    }

    #[cfg(unix)]
    #[test]
    fn dpi_dynamic_slices_preserve_invalid_indices_and_capture_the_receiver() {
        let sv = r#"module top;
    class Holder;
        int a[];
    endclass
    Holder h, saved;
    int matrix[2][], row = 1;
    int base, calls;
    function automatic int start();
        ++calls;
        return base;
    endfunction
    import "DPI-C" context task edit(inout int left[], output int right[],
                                     inout int pair[3:2]);
    export "DPI-C" task tick;
    task automatic tick();
        #1;
        h.a[2] = 72;
        h.a[5] = 75;
        h = new;
        base = 2;
        matrix[row][0] = 80;
        row = 0;
    endtask
    initial begin
        h = new;
        saved = h;
        h.a = '{10, 11, 12, 13, 14, 15};
        matrix[0] = '{50};
        matrix[1] = '{20, 21, 22};
        base = -1;
        edit(h.a[start() +: 3], h.a[4:3], matrix[row][1 +: 2]);
        if ($time != 1 || calls != 1 || h.a.size() != 0 || saved.a.size() != 6 ||
            saved.a[0] != 31 || saved.a[1] != 32 || saved.a[2] != 72 ||
            saved.a[3] != 33 || saved.a[4] != 34 || saved.a[5] != 75 ||
            matrix[0][0] != 50 || matrix[1][0] != 80 ||
            matrix[1][1] != 41 || matrix[1][2] != 42)
            $fatal(1, "dynamic slice");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
int edit(const svOpenArrayHandle left, const svOpenArrayHandle right, int *pair) {
    int *a = svGetArrayPtr(left);
    int *b = svGetArrayPtr(right);
    if (!pair || pair[0] != 22 || pair[1] != 21) return 1;
    if (!a || !b || svSize(left, 1) != 3 || svSize(right, 1) != 2 ||
        svLeft(left, 1) != 0 || svRight(right, 1) != 1 ||
        a[0] != 0 || a[1] != 10 || a[2] != 11) return 1;
    if (tick()) return 1;
    a[0] = 30;
    a[1] = 31;
    a[2] = 32;
    b[0] = 34;
    b[1] = 33;
    pair[0] = 42;
    pair[1] = 41;
    return 0;
}"#;
        for four_state in [false, true] {
            run_dpi(sv, c, four_state).unwrap();
        }
    }

    #[cfg(unix)]
    #[test]
    fn dpi_indexed_queue_slices_capture_the_base_before_the_callback() {
        let sv = r#"module top;
    int q[$], i;
    import "DPI-C" context task edit(inout int a[], output int b[2]);
    export "DPI-C" task advance;
    task automatic advance();
        #1;
        q[1] = 81;
        q[4] = 84;
        i = 0;
    endtask
    initial begin
        q = {10, 11, 12, 13, 14};
        i = 3;
        edit(q[-2 +: 3], q[i-- -: 2]);
        if ($time != 1 || i != 0 || q.size() != 5 ||
            q[0] != 30 || q[1] != 81 || q[2] != 32 || q[3] != 33 || q[4] != 84)
            $fatal(1, "indexed queue slice");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
int edit(const svOpenArrayHandle a, int *b) {
    int *p = svGetArrayPtr(a);
    if (!p || svSize(a, 1) != 1 || p[0] != 10) return 1;
    if (advance()) return 1;
    p[0] = 30;
    b[0] = 32;
    b[1] = 33;
    return 0;
}"#;
        for four_state in [false, true] {
            run_dpi(sv, c, four_state).unwrap();
        }
    }

    #[cfg(unix)]
    #[test]
    fn dpi_queue_index_operators_use_the_original_queue() {
        let sv = r#"module top;
    typedef int queue_t[$];
    queue_t rows[2];
    int calls;
    function automatic int row();
        ++calls;
        return 0;
    endfunction
    export "DPI-C" task tick;
    task automatic tick();
        #1;
        rows[0].push_back(50);
        rows[0].push_back(51);
        rows[0][0] = 40;
    endtask
    import "DPI-C" context task edit(inout int v);
    initial begin
        rows[0] = '{10,11,12,13,14};
        edit(rows[row()][int'($ / 2)]);
        if ($time != 1 || calls != 1 || rows[0].size() != 7 || rows[0][0] != 40 ||
            rows[0][2] != 32 || rows[0][3] != 13 || rows[0][6] != 51)
            $fatal(1, "index on copy-out");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
int edit(int *v) {
    if (*v != 12 || tick()) return 1;
    *v += 20;
    return 0;
}"#;
        for four_state in [false, true] {
            run_dpi(sv, c, four_state).unwrap();
        }
    }

    #[cfg(unix)]
    #[test]
    fn dpi_queue_element_keeps_its_last_index_across_a_callback() {
        let sv = r#"module top;
    class Bag;
        int q[$];
    endclass
    Bag b, saved;
    int rows[int][$], calls, row, owners;
    function automatic int next_row();
        ++calls;
        return row;
    endfunction
    function automatic Bag owner();
        ++owners;
        return b;
    endfunction
    import "DPI-C" context task edit(inout int last, output int before_last);
    export "DPI-C" task tick;
    task automatic tick();
        #1;
        rows[4][0] = 90;
        rows[next_row()][$] = 94;
        rows[4].push_back(91);
        row = 5;
        b.q[0] = 92;
        b.q.push_back(93);
        b = new;
    endtask
    initial begin
        b = new;
        saved = b;
        b.q = '{10, 11, 12};
        rows[4] = '{20, 21, 22, 23};
        rows[5] = '{30, 31};
        row = 4;
        edit(owner().q[$], rows[next_row()][$-1]);
        if ($time != 1 || owners != 1 || calls != 2 || b.q.size() != 0 ||
            saved.q.size() != 4 || saved.q[0] != 92 || saved.q[1] != 11 ||
            saved.q[2] != 40 || saved.q[3] != 93 ||
            rows[4].size() != 5 || rows[4][0] != 90 || rows[4][1] != 21 ||
            rows[4][2] != 41 || rows[4][3] != 94 || rows[4][4] != 91 ||
            rows[5][0] != 30 || rows[5][1] != 31)
            $fatal(1, "last queue element");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
int edit(int *last, int *before_last) {
    if (*last != 12 || tick()) return 1;
    *last = 40;
    *before_last = 41;
    return 0;
}"#;
        for four_state in [false, true] {
            run_dpi(sv, c, four_state).unwrap();
        }
    }

    #[cfg(unix)]
    #[test]
    fn dpi_queue_slice_last_index_uses_the_captured_receiver() {
        let sv = r#"module top;
    class Holder;
        int q[$];
    endclass
    Holder h, saved;
    int rows[2][$], row, owners, indices;
    function automatic Holder owner();
        ++owners;
        return h;
    endfunction
    function automatic int index();
        ++indices;
        return row;
    endfunction
    import "DPI-C" context task edit(inout int tail[], output int dst[2]);
    export "DPI-C" task tick;
    task automatic tick();
        #1;
        h.q[0] = 70;
        h.q.push_back(71);
        h = new;
        rows[1][0] = 72;
        row = 0;
    endtask
    initial begin
        h = new;
        saved = h;
        h.q = '{10, 11, 12, 13};
        rows[0] = '{14, 15};
        rows[1] = '{16, 17, 18};
        row = 1;
        edit(owner().q[$-1:$], rows[index()][$ -: 2]);
        if ($time != 1 || owners != 1 || indices != 1 || h.q.size() != 0 ||
            saved.q.size() != 5 || saved.q[0] != 70 || saved.q[1] != 11 ||
            saved.q[2] != 30 || saved.q[3] != 31 || saved.q[4] != 71 ||
            rows[1][0] != 72 || rows[1][1] != 32 || rows[1][2] != 33 ||
            rows[0][0] != 14 || rows[0][1] != 15)
            $fatal(1, "queue slice receiver");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
int edit(const svOpenArrayHandle tail, int *dst) {
    int *p = svGetArrayPtr(tail);
    if (!p || svSize(tail, 1) != 2 || p[0] != 12 || p[1] != 13) return 1;
    if (tick()) return 1;
    p[0] = 30;
    p[1] = 31;
    dst[0] = 32;
    dst[1] = 33;
    return 0;
}"#;
        for four_state in [false, true] {
            run_dpi(sv, c, four_state).unwrap();
        }
    }

    #[cfg(unix)]
    #[test]
    fn dpi_queue_slice_rejects_a_sized_output_of_another_length() {
        let sv = r#"module top;
    int q[$:1];
    import "DPI-C" function void fill(output int data[3]);
    initial begin
        q = {10, 11};
        fill(q[0:$]);
        if (q.size() != 2 || q[0] != 10 || q[1] != 11)
            $fatal(1, "changed a slice on size mismatch");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
void fill(int *data) {
    data[0] = 30;
    data[1] = 31;
    data[2] = 32;
}"#;
        let error = run_dpi(sv, c, false).unwrap_err();
        assert!(error.contains("differ in size"), "{error}");
    }

    #[cfg(unix)]
    #[test]
    fn dpi_open_array_wrappers_check_rank_and_element_type() {
        let c = r#"#include "sv_dpi.h"
void inspect(svOpenArrayHandle values) { (void)values; }"#;
        // Both actuals have 32-bit elements. The second differs only in
        // state representation, which must be checked before lowering.
        for declaration in ["int x[2][3]", "logic signed [31:0] x[2]"] {
            let sv = format!(
                r#"module top;
    import "DPI-C" context function void inspect(input int values[]);
    {declaration};
    initial inspect(x);
endmodule"#
            );
            let error = run_dpi(&sv, c, true).unwrap_err();
            assert!(
                error.contains("open array shape mismatch"),
                "{declaration}: {error}"
            );
        }
    }

    #[cfg(unix)]
    #[test]
    fn dpi_timed_inout_keeps_the_original_row_lengths() {
        let sv = r#"module top;
    int data[][];
    import "DPI-C" context task drive(inout int a[][]);
    export "DPI-C" task wait_three;
    task automatic wait_three(); #3; endtask
    initial begin
        data = new[3];
        data[0] = new[2];
        data[1] = new[1];
        data[0][1] = 41;
        drive(data);
        if ($time != 3 || data.size() != 3 || data[0].size() != 2 || data[1].size() != 1 ||
            data[2].size() != 0 || data[0][1] != 42) $fatal(1, "copy-back");
    end
    initial begin
        #1;
        data[0] = new[1];
        data[1] = new[2];
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
int drive(const svOpenArrayHandle a) {
    int *p = svGetArrElemPtr2(a, 0, 1);
    if (!p || wait_three() || *p != 41) return 1;
    ++*p;
    return 0;
}"#;
        for four_state in [false, true] {
            run_dpi(sv, c, four_state).unwrap();
        }
    }

    #[cfg(unix)]
    #[test]
    fn dpi_parallel_tasks_each_preserve_local_array_dimensions() {
        let sv = r#"module top;
    import "DPI-C" context task inc(inout logic [] a[][]);
    export "DPI-C" task wait_one;
    task automatic wait_one(); #1; endtask
    task automatic check(input int value);
        logic [36:0] x[][];
        x = new[1];
        x[0] = new[1];
        x[0][0] = value;
        inc(x);
        if (x[0][0] != value + 1) $fatal(1, "copy");
    endtask
    initial begin
        fork check(1); check(12); join
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
int inc(const svOpenArrayHandle a) {
    svLogicVecVal *p = svGetArrElemPtr2(a, 0, 0);
    if (!p || svSize(a, 0) != 37 || wait_one()) return 1;
    ++p[0].aval;
    return 0;
}"#;
        for four_state in [false, true] {
            run_dpi(sv, c, four_state).unwrap();
        }
    }

    #[cfg(unix)]
    #[test]
    fn dpi_inout_copies_queue_values_while_sv_ref_aliases_the_queue() {
        let sv = r#"module top;
    int data[$];
    import "DPI-C" context task drive(inout int a[]);
    export "DPI-C" task pause_sv;
    task automatic pause_sv(); #3; endtask
    task automatic append(ref int q[$]);
        #1;
        q.push_back(6);
        #1;
        if (data.size() != 3 || data[2] != 6) $fatal(1, "SV ref");
    endtask
    initial begin
        data.push_back(1);
        data.push_back(2);
        fork drive(data); append(data); join
        if (data.size() != 2 || data[0] != 42 || data[1] != 2)
            $fatal(1, "queue copy-back");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
int drive(const svOpenArrayHandle a) {
    int *p = svGetArrElemPtr1(a, 0);
    if (!p || pause_sv() || svSize(a, 1) != 2 || *p != 1) return 1;
    *p = 42;
    return 0;
}"#;
        run_dpi(sv, c, false).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn dpi_array_members_preserve_bounds_and_neighboring_fields() {
        let sv = r#"module top;
    typedef struct { int first; int data[5:4]; int tail; } block_t;
    typedef struct { shortreal factor[2]; logic [8:0] tag; } sample_t;
    block_t bank[2];
    sample_t queue[$], blank;
    import "DPI-C" context function int inspect(input int data[]);
    import "DPI-C" context function int inspect_slice(input int data[]);
    import "DPI-C" function void update(inout int data[]);
    import "DPI-C" context function void scale(inout shortreal factors[2]);
    initial begin
        bank[1].first = 33;
        bank[1].data[5] = 41;
        bank[1].data[4] = -7;
        bank[1].tail = 18;
        if (!inspect(bank[1].data)) $fatal(1, "member bounds");
        if (!inspect_slice(bank[1].data[5:4])) $fatal(1, "full member slice bounds");
        update(bank[1].data);
        if (bank[1].data[5] != 42 || bank[1].data[4] != -7 ||
            bank[1].first != 33 || bank[1].tail != 18)
            $fatal(1, "fixed record array");
        queue.push_back(blank);
        queue[0].factor[0] = -1.5;
        queue[0].factor[1] = 3.25;
        queue[0].tag = 9'b1x1z0z010;
        scale(queue[0].factor);
        if (queue[0].factor[0] != -3.0 || queue[0].factor[1] != 3.25 ||
            queue[0].tag !== 9'b1x1z0z010)
            $fatal(1, "queue member");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
int inspect(const svOpenArrayHandle h) {
    int *p = svGetArrElemPtr1(h, 4);
    return p && svLeft(h, 1) == 5 && svRight(h, 1) == 4 && p[0] == -7 && p[1] == 41;
}
int inspect_slice(const svOpenArrayHandle h) {
    int *p = svGetArrElemPtr1(h, 0);
    return p && svLeft(h, 1) == 0 && svRight(h, 1) == 1 && p[0] == 41 && p[1] == -7;
}
void update(svOpenArrayHandle h) {
    int *p = svGetArrElemPtr1(h, 5);
    if (p) ++*p;
}
void scale(float *p) { p[0] *= 2.0f; }"#;
        run_dpi(sv, c, true).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn dpi_floating_point_rows_and_slices_keep_array_storage() {
        let sv = r#"module top;
    real samples[7:6][5:3];
    shortreal weight[7:6][5:3];
    int calls;
    function automatic int row();
        calls++;
        return 6;
    endfunction
    import "DPI-C" function int adjust(inout real values[]);
    import "DPI-C" context function int shift(inout shortreal values[]);
    initial begin
        samples[7][5] = 3.75;
        samples[6][5] = 1.5;
        samples[6][3] = -0.25;
        weight[6][5] = 0.75;
        weight[6][4] = -1.25;
        weight[6][3] = 2.5;
        if (!adjust(samples[row()]) || !shift(weight[row()][5:4]))
            $fatal(1, "array bounds or storage");
        if (calls != 2 || samples[7][5] != 3.75 || samples[6][5] != 2.5 ||
            samples[6][3] != -0.25 || weight[6][5] != -0.5 ||
            weight[6][4] != -1.25 || weight[6][3] != 2.5)
            $fatal(1, "floating-point array copy-out");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
int adjust(const svOpenArrayHandle h) {
    double *p = svGetArrayPtr(h);
    if (!p || svLeft(h, 1) != 5 || svRight(h, 1) != 3 ||
        p[0] != -0.25 || p[2] != 1.5) return 0;
    p[2] += 1.0;
    return 1;
}
int shift(const svOpenArrayHandle h) {
    float *p = svGetArrayPtr(h);
    if (!p || svLeft(h, 1) != 0 || svRight(h, 1) != 1 ||
        p[0] != 0.75f || p[1] != -1.25f) return 0;
    p[0] += p[1];
    return 1;
}"#;
        for four_state in [false, true] {
            run_dpi(sv, c, four_state).unwrap();
        }
    }

    #[cfg(unix)]
    #[test]
    fn dpi_scalar_outputs_preserve_member_storage_types() {
        let sv = r#"module top;
    typedef struct {
        int head;
        real values[2:1];
        shortreal scale;
        string title;
        string labels[2:1];
        int tail;
    } item_t;
    item_t item, records[$];
    int rows, indices;
    import "DPI-C" function void change(inout shortreal value, inout real scale,
        inout string title, inout string label, inout string plain);
    function automatic int row(); rows++; return 0; endfunction
    function automatic int column(); indices++; return 1; endfunction
    initial begin
        item.head = 11;
        item.values[1] = 1.5;
        item.values[2] = -4.25;
        item.scale = 2.5;
        item.title = "before";
        item.labels[1] = "one";
        item.labels[2] = "two";
        item.tail = 42;
        records.push_back(item);
        change(records[row()].values[column()], records[row()].scale,
            records[row()].title, records[row()].labels[column()], item.labels[column()]);
        if (rows != 4 || indices != 3 || records[0].values[1] != 2.75 ||
            records[0].scale != -3.5 || records[0].title != "after" ||
            records[0].labels[1] != "first" || item.labels[1] != "plain" ||
            records[0].labels[2] != "two" || records[0].values[2] != -4.25 ||
            records[0].head != 11 || records[0].tail != 42 ||
            item.title != "before" || item.labels[2] != "two") $fatal(1,"record contents");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
#include <string.h>
void change(float *value, double *scale, const char **title, const char **label, const char **plain) {
    if (*value != 1.5f || *scale != 2.5 || strcmp(*title, "before") ||
        strcmp(*label, "one") || strcmp(*plain, "one")) return;
    *value = 2.75f;
    *scale = -3.5;
    *title = "after";
    *label = "first";
    *plain = "plain";
}"#;
        for four_state in [false, true] {
            run_dpi(sv, c, four_state).unwrap();
            let wrapped = sv.replace("function void", "context function void");
            run_dpi(&wrapped, c, four_state).unwrap();
        }
    }

    #[cfg(unix)]
    #[test]
    fn dpi_output_rejects_an_explicit_conversion_of_a_selection() {
        let sv = r#"module top;
    bit [63:0] bits;
    import "DPI-C" function void feed(output real value);
    initial feed($bitstoreal(bits[63:0]));
endmodule"#;
        let c = "void feed(double *value) { *value = 2.5; }";
        for source in [
            sv.to_owned(),
            sv.replace("function void", "context function void"),
        ] {
            let error = run_dpi(&source, c, true).unwrap_err();
            assert!(error.contains("non-writable DPI-C argument"), "{error}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn dpi_timed_inout_keeps_the_selected_variant_across_a_callback() {
        let sv = r#"module top;
    typedef union tagged packed { void Empty; logic [7:0] Full; } variant_t;
    typedef struct { variant_t u; logic [78:0] neighbor; } item_t;
    typedef struct { item_t items[2]; } packet_t;
    packet_t q[$], blank, saved;
    int idx, calls, rows;
    function automatic int choose();
        calls++;
        return idx;
    endfunction
    function automatic int row();
        return rows++;
    endfunction
    import "DPI-C" context task update(inout logic [7:0] value);
    export "DPI-C" task change;
    task automatic change();
        #1;
        idx = 0;
        q[0].items[1].neighbor = 42;
        q[0].items[0].u = tagged Full 19;
    endtask
    initial begin
        idx = 1;
        q.push_back(blank);
        q.push_back(blank);
        q[0].items[0].u = tagged Empty;
        q[0].items[1].u = tagged Full 31;
        q[0].items[1].neighbor = 21;
        q[1].items[1].u = tagged Full 57;
        saved = q[0];
        update(q[row()].items[choose()].u.Full);
        if (calls != 1 || rows != 1 || idx != 0 || q[0].items[1].u.Full != 37 ||
            q[0].items[1].neighbor != 42 || q[0].items[0].u.Full != 19 ||
            q[1].items[1].u.Full != 57 || saved.items[1].neighbor != 21 ||
            saved.items[1].u.Full != 31)
            $fatal(1, "copy-out calls %0d rows %0d", calls, rows);
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
int update(svLogicVecVal *v) {
    if ((v->aval & 255) != 31 || (v->bval & 255) || change()) return 1;
    v->aval += 6;
    return 0;
}"#;
        for four_state in [false, true] {
            run_dpi(sv, c, four_state).unwrap();
        }
        // The active variant can also change while the import is waiting.
        let changed = sv.replace(
            "q[0].items[0].u = tagged Full 19;",
            "q[0].items[1].u = tagged Empty;",
        );
        let error = run_dpi(&changed, c, true).unwrap_err();
        assert!(error.contains("tagged union member"), "{error}");
    }

    #[cfg(unix)]
    #[test]
    fn dpi_output_captures_tagged_members_once() {
        let sv = r#"module top;
    typedef union tagged packed { void Empty; logic [7:0] Full; } variant_t;
    typedef struct { variant_t u; byte neighbor; } item_t;
    item_t items[2];
    int calls;
    function automatic int index_of();
        calls++;
        return 1;
    endfunction
    import "DPI-C" function void adjust(inout logic [7:0] v);
    import "DPI-C" function void replace_value(output logic [7:0] v);
    initial begin
        items[0].u = tagged Empty;
        items[1].u = tagged Full 31;
        items[1].neighbor = 9;
        adjust(items[index_of()].u.Full);
        if (calls != 1 || items[1].u.Full != 37) $fatal(1, "inout calls %0d", calls);
        replace_value(items[index_of()].u.Full);
        if (calls != 2 || items[1].u.Full != 39 || items[1].neighbor != 9)
            $fatal(1, "output calls %0d", calls);
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
void adjust(svLogicVecVal *v) { v->aval += 6; }
void replace_value(svLogicVecVal *v) { v->aval = 39; v->bval = 0; }"#;
        for four_state in [false, true] {
            run_dpi(sv, c, four_state).unwrap();
            let wrapped = sv.replace("function void", "context function void");
            run_dpi(&wrapped, c, four_state).unwrap();
        }
    }

    #[cfg(unix)]
    #[test]
    fn dpi_timed_record_member_slice_captures_each_index_once() {
        let sv = r#"module top;
    typedef struct { int tag; int data[7:6][5:3]; int count; } row_t;
    row_t q[$], empty, saved;
    int calls, rows;
    function automatic int row_index();
        rows++;
        return 6;
    endfunction
    function automatic int index();
        return calls++;
    endfunction
    import "DPI-C" context task adjust(inout int items[]);
    export "DPI-C" task update_neighbor;
    task automatic update_neighbor();
        #1;
        q[0].tag = 7;
        q[0].data[7][5] = 23;
        q[0].data[6][3] = -3;
        q[0].count = 31;
        q[1].data[6][5] = 99;
    endtask
    initial begin
        q.push_back(empty);
        q.push_back(empty);
        q[0].tag = 3;
        q[0].data[6][5] = 41;
        q[0].data[6][4] = -11;
        saved = q[0];
        adjust(q[index()].data[row_index()][5:4]);
        if (calls != 1 || rows != 1 || q[0].data[7][5] != 23 ||
            q[0].data[6][3] != -3 || q[0].tag != 7 || q[0].count != 31 ||
            q[0].data[6][5] != 42 || q[0].data[6][4] != -11 ||
            q[1].data[6][5] != 99 || saved.tag != 3 || saved.data[6][5] != 41)
            $fatal(1, "member copy-out");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
int adjust(svOpenArrayHandle h) {
    int *p = svGetArrElemPtr1(h, 0);
    if (!p || svLeft(h, 1) != 0 || svRight(h, 1) != 1 || *p != 41) return 1;
    if (update_neighbor()) return 1;
    ++*p;
    return 0;
}"#;
        for four_state in [false, true] {
            run_dpi(sv, c, four_state).unwrap();
        }
    }

    #[cfg(unix)]
    #[test]
    fn dpi_selected_record_row_preserves_wide_logic_and_declared_bounds() {
        let sv = r#"module top;
    typedef struct { int tag; logic [36:0] data[7:6][5:3]; int extra; } packet_t;
    packet_t q[$], empty;
    int calls, rows;
    function automatic int idx(); return calls++; endfunction
    function automatic int row(); rows++; return 7; endfunction
    import "DPI-C" function int transfer(inout logic [36:0] p[]);
    initial begin
        q.push_back(empty);
        q.push_back(empty);
        q[0].tag = 12;
        q[0].extra = -13;
        q[0].data[7][5] = {1'bz, 4'b00x1, 32'd41};
        q[0].data[7][4] = 7;
        q[0].data[7][3] = 14;
        if (!transfer(q[idx()].data[row()])) $fatal(1, "C layout");
        if (calls != 1 || rows != 1 ||
            q[0].tag != 12 || q[0].extra != -13 ||
            q[0].data[7][5] !== {1'bx, 4'b001z, 32'd42} || q[0].data[7][4] != 8 ||
            q[0].data[7][3] != 14)
            $fatal(1, "member selection");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
int transfer(const svOpenArrayHandle a) {
    if (svDimensions(a) != 1 || svLeft(a, 1) != 5 || svRight(a, 1) != 3) return 0;
    // C starts at index 3. Each 37-bit value takes two words.
    svLogicVecVal *p = svGetArrayPtr(a);
    if (!p || p[4].aval != 41 || p[2].aval != 7 ||
        (p[5].aval & 31) != 3 || (p[5].bval & 31) != 18) return 0;
    ++p[4].aval;
    ++p[2].aval;
    p[5] = (svLogicVecVal){18, 17};
    return 1;
}"#;
        run_dpi(sv, c, true).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn dpi_timed_array_member_replaces_only_the_captured_field() {
        let sv = r#"module top;
    typedef struct { int tag; int data[5:4]; int count; } row_t;
    row_t q[$], empty, saved;
    int calls;
    function automatic int index();
        return calls++;
    endfunction
    import "DPI-C" context task adjust(inout int items[]);
    export "DPI-C" task update_neighbor;
    task automatic update_neighbor();
        #1;
        q[0].tag = 7;
        q[0].count = 31;
        q[1].data[5] = 99;
    endtask
    initial begin
        q.push_back(empty);
        q.push_back(empty);
        q[0].tag = 3;
        q[0].data[5] = 41;
        q[0].data[4] = -11;
        saved = q[0];
        adjust(q[index()].data);
        if (calls != 1 || q[0].tag != 7 || q[0].count != 31 ||
            q[0].data[5] != 42 || q[0].data[4] != -11 ||
            q[1].data[5] != 99 || saved.tag != 3 || saved.data[5] != 41)
            $fatal(1, "member copy-out");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
int adjust(svOpenArrayHandle h) {
    int *p = svGetArrElemPtr1(h, 5);
    if (!p || svLeft(h,1) != 5 || svRight(h,1) != 4 || *p != 41) return 0;
    if (update_neighbor()) return 1;
    ++*p;
    return 0;
}"#;
        for four_state in [false, true] {
            run_dpi(sv, c, four_state).unwrap();
        }
    }

    #[cfg(unix)]
    #[test]
    fn dpi_sized_inout_captures_properties_and_selection_once() {
        let sv = r#"module top;
    typedef int row_t[5:3];
    class packet;
        row_t fixed;
        int data[];
    endclass
    import "DPI-C" context function void edit(inout int dst[3], output int result[3]);
    int bank[2][5:3], calls;
    packet pkt;
    function automatic int index();
        return calls++;
    endfunction
    initial begin
        int sink[3];
        pkt = new();
        bank[0][5] = 41;
        bank[1][5] = 88;
        edit(bank[index()], sink);
        if (calls != 1 || bank[0][5] != 42 || bank[1][5] != 88 || sink[2] != 42)
            $fatal(1, "selection evaluated %0d times", calls);
        pkt.fixed[5] = 41;
        edit(pkt.fixed, pkt.data);
        if (pkt.fixed[5] != 42 || pkt.data.size() != 3 || pkt.data[2] != 42)
            $fatal(1, "property output");
        pkt.data[0] = 41;
        edit(pkt.data, pkt.fixed);
        if (pkt.data[0] != 42 || pkt.fixed[5] != 11 || pkt.fixed[3] != 42)
            $fatal(1, "property inout");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
void edit(int *dst, int *result) {
    result[0] = 11;
    result[1] = 12;
    result[2] = ++dst[0];
}"#;
        for four_state in [false, true] {
            run_dpi(sv, c, four_state).unwrap();
            run_dpi(&sv.replace("context function", "function"), c, four_state).unwrap();
        }
    }

    #[cfg(unix)]
    #[test]
    fn dpi_sized_record_arguments_check_inout_length() {
        let sv = r#"module top;
    typedef struct { int n; real scale; } item_t;
    import "DPI-C" context task edit(inout item_t row[2:1]);
    item_t items[];
    initial begin
        items = new[1];
        edit(items);
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
int edit(item_t *row) { (void)row; return 0; }"#;
        let error = run_dpi(sv, c, false).unwrap_err();
        assert!(error.contains("DPI-C array size"), "{error}");
    }

    #[cfg(unix)]
    #[test]
    fn dpi_sized_record_arguments_keep_the_selected_member() {
        let sv = r#"module top;
    typedef struct { int n = 7; real scale = 1.25; } item_t;
    typedef struct { int tag = 31; item_t rows[5:3][4:3]; } batch_t;
    import "DPI-C" context task edit(
        input item_t source[2:0][1:0],
        inout item_t target[-2:0][6:5],
        output item_t row[7:6],
        output item_t copied[2:0][1:0],
        output int ok
    );
    export "DPI-C" task tick;
    batch_t a, b, dest;
    int calls;
    function automatic int first();
        calls++;
        return 6;
    endfunction
    task automatic tick();
        if (dest.rows[5][4].n != 33) $fatal(1, "premature copy-out");
        #2;
        a.rows[5][3].n = 91;
        b.rows[3][4].n = 92;
    endtask
    initial begin
        int ok;
        #1;
        a.rows[5][4].n = 12;
        a.rows[3][3].n = 13;
        b.rows[5][4].n = 19;
        dest.rows[5][4].n = 33;
        edit(a.rows, b.rows[first() -: 3], a.rows[4], dest.rows, ok);
        if (dest.rows[5][4].n != 12 || dest.rows[3][3].n != 13 ||
            dest.rows[5][3].n != 7 || dest.tag != 31)
            $fatal(1, "fixed array output");
        if (!ok || $time != 3 || calls != 1 || a.tag != 31 || b.tag != 31 ||
            a.rows[5][3].n != 91 || a.rows[4][3].n != 12 ||
            a.rows[4][4].n != 13 || b.rows[3][4].n != 92 ||
            b.rows[5][4].n != 41 || b.rows[4][4].n != 42)
            $fatal(1, "fixed record arrays");
        $display("PASS");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
int edit(const item_t *source, item_t *target, item_t *row,
         item_t *copied, int *ok) {
    if (tick()) return 1;
    *ok = source[5].n == 12 && source[0].n == 13 &&
          target[1].n == 7 && target[1].scale == 1.25 && target[3].n == 19;
    for (int i = 0; i < 6; ++i) copied[i] = source[i];
    row[0] = source[5];
    row[1] = source[0];
    for (int i = 0; i < 3; ++i) target[2 * i + 1].n = 40 + i;
    return 0;
}"#;
        for four_state in [false, true] {
            run_dpi(sv, c, four_state).unwrap();
        }
        let short = sv.replace("edit(a.rows,", "edit(a.rows[5:4],");
        let error = run_dpi(&short, c, true).unwrap_err();
        assert!(error.contains("DPI-C sized array argument"), "{error}");
    }

    #[cfg(unix)]
    #[test]
    fn dpi_sized_imports_keep_array_expression_context() {
        let sv = r#"module top;
    typedef int triple[3:1];
    import "DPI-C" context function int last(input int x[3:1]);
    import "DPI-C" context function void fill(output int x[3:1]);
    function automatic triple make_row();
        make_row = '{8, 9, 10};
    endfunction
    int row[2][3], seq[], calls;
    function automatic int which();
        calls++;
        return 1;
    endfunction
    initial begin
        seq = new[3];
        seq[2] = 41;
        if (last(seq) != 41 || last('{1, 2, 3}) != 3 || last(make_row()) != 10)
            $fatal(1, "array input");
        fill(row[which()]);
        if (calls != 1 || last(row[1]) != 42 || row[0][2] != 0)
            $fatal(1, "row copy-out");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
int last(const int *x) { return x[0]; }
void fill(int *x) { x[0] = 42; }"#;
        for four_state in [false, true] {
            run_dpi(sv, c, four_state).unwrap();
            run_dpi(&sv.replace("context function", "function"), c, four_state).unwrap();
        }
    }

    #[cfg(unix)]
    #[test]
    fn dpi_context_import_writes_back_a_selected_real_row() {
        let sv = r#"module top;
    real samples[2][4:3];
    import "DPI-C" context function void edit(inout real values[]);
    initial begin
        samples[0][4] = 1.5;
        samples[0][3] = -2.25;
        samples[1][4] = 9.5;
        edit(samples[0]);
        if (samples[0][4] != 2.0 || samples[0][3] != -4.5 || samples[1][4] != 9.5)
            $fatal(1, "real row copy-out");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
void edit(const svOpenArrayHandle values) {
    double *p = svGetArrayPtr(values);
    if (p && svLeft(values, 1) == 4 && svRight(values, 1) == 3) {
        p[0] *= 2.0;
        p[1] += 0.5;
    }
}"#;
        for four_state in [false, true] {
            run_dpi(sv, c, four_state).unwrap();
            run_dpi(&sv.replace("context function", "function"), c, four_state).unwrap();
        }
    }

    #[cfg(unix)]
    #[test]
    fn dpi_sized_import_writes_back_a_flat_queue_member() {
        let sv = r#"module top;
    typedef struct { byte lanes[2]; byte tag; } row_t;
    row_t q[$], r;
    import "DPI-C" context function void edit(inout byte values[2]);
    initial begin
        r.lanes[0] = 7;
        r.lanes[1] = -4;
        r.tag = 42;
        q.push_back(r);
        edit(q[0].lanes);
        if (q[0].lanes[0] != 9 || q[0].lanes[1] != -5 ||
            q[0].tag != 42 || r.lanes[0] != 7)
            $fatal(1, "flat queue member copy-out");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
void edit(signed char *values) {
    values[0] += 2;
    values[1] -= 1;
}"#;
        for four_state in [false, true] {
            run_dpi(sv, c, four_state).unwrap();
            run_dpi(&sv.replace("context function", "function"), c, four_state).unwrap();
        }
    }

    #[cfg(unix)]
    #[test]
    fn dpi_sized_real_arrays_keep_each_element_in_a_context_call() {
        let sv = r#"module top;
    import "DPI-C" context function void scale(input real src[4:5], inout shortreal dst[2]);
    real readings[5:4];
    shortreal factors[2];
    initial begin
        readings[5] = 1.25;
        readings[4] = -2.5;
        factors[0] = 1.5;
        factors[1] = -1.25;
        scale(readings, factors);
        if (factors[0] != 1.875 || factors[1] != 3.125)
            $fatal(1, "precision lost during array argument conversion");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
void scale(const double *src, float *dst) {
    dst[0] *= src[0];
    dst[1] *= src[1];
}"#;
        for four_state in [false, true] {
            run_dpi(sv, c, four_state).unwrap();
        }
    }

    #[cfg(unix)]
    #[test]
    fn dpi_sized_logic_rows_preserve_both_planes() {
        let sv = r#"module top;
    import "DPI-C" function void set_word(inout logic [35:0] x[1:0]);
    logic [35:0] m[2][2];
    initial begin
        m[1][1] = 36'hx_1234_5678;
        m[1][0] = 36'h1_0000_0000;
        set_word(m[1]);
        if (m[1][0] !== 36'h1_0000_0001 || m[1][1] !== 36'hz_1234_5678) $fatal(1,"4state");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
void set_word(svLogicVecVal *x) {
    if ((x[1].bval & 15) == 15 && (x[1].aval & 15) == 15 && x[0].aval == 0x12345678) {
        x[1].aval = 0;
        x[2].aval++;
    }
}"#;
        run_dpi(sv, c, true).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn dpi_sized_inputs_check_length_before_context_call() {
        let sv = r#"module top;
    import "DPI-C" context function void consume(input int x[3:1]);
    int x[];
    initial begin
        x = new[2];
        consume(x);
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
void consume(const int *x) { (void)x; }"#;
        let error = run_dpi(sv, c, false).unwrap_err();
        assert!(error.contains("DPI-C array size"), "{error}");
    }

    #[cfg(unix)]
    #[test]
    fn dpi_sized_formals_copy_sequences_and_bound_the_output() {
        let sv = r#"module top;
    import "DPI-C" context function int convert(input int src[3:1],
        inout int row[-1:1], output byte dst[3:1]);
    int x[], q[$];
    byte dst[$:1];
    initial begin
        x = new[3];
        x[0] = 4; x[1] = 8; x[2] = 15;
        q.push_back(11); q.push_back(12); q.push_back(13);
        dst.push_back(0);
        if (convert(x, q, dst) != 42 || x[0] != 4 || q[1] != 20 ||
            dst.size() != 2 || dst[0] != 4 || dst[1] != 8) $fatal(1, "conversion");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
int convert(const int *src, int *row, signed char *dst) {
    if (src[0] != 15 || src[2] != 4 || row[0] != 11) return 0;
    for (int i = 0; i < 3; ++i) dst[i] = src[i];
    row[1] += src[1];
    return 42;
}"#;
        for four_state in [false, true] {
            run_dpi(sv, c, four_state).unwrap();
        }
    }

    #[cfg(unix)]
    #[test]
    fn dpi_sized_formals_copy_string_sequences() {
        let sv = r#"module top;
    import "DPI-C" context function void edit(inout string src[3:2], output string dst[2]);
    string x[], y[$];
    initial begin
        x = new[2]; x[0] = "a"; x[1] = "b";
        edit(x,y);
        if (y.size() != 2 || y[0] != "b" || y[1] != "a" || x[1] != "x") $fatal(1,"strings");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
void edit(const char **src, const char **dst) {
    dst[0] = src[0];
    dst[1] = src[1];
    src[0] = "x";
}"#;
        for four_state in [false, true] {
            run_dpi(sv, c, four_state).unwrap();
        }
    }

    #[cfg(unix)]
    #[test]
    fn dpi_sized_task_outputs_replace_resized_arrays_after_a_callback() {
        let sv = r#"module top;
    int x[], y[];
    import "DPI-C" context task edit(inout int a[2], output int b[2]);
    export "DPI-C" task pause_here;
    task automatic pause_here();
        #5;
        x = new[1]; x[0] = 13;
        y = new[4]; y[0] = 99;
    endtask
    initial begin
        x = new[2]; x[1] = 41;
        edit(x,y);
        if ($time != 5 || x.size()!=2 || y.size()!=2 || x[1] != 42 ||
            x[0] != 0 || y[0] != 42) $fatal(1, "late output");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
int edit(int *x, int *y) {
    x[1]++;
    if (pause_here()) return 1;
    y[0] = x[1];
    return 0;
}"#;
        for four_state in [false, true] {
            run_dpi(sv, c, four_state).unwrap();
        }
    }

    #[cfg(unix)]
    #[test]
    fn dpi_tasks_copy_fixed_and_dynamic_arrays() {
        let sv = r#"module top;
    typedef int word_t;
    import "DPI-C" context task edit(inout word_t values[2:1], inout int seq[]);
    task automatic reverse(inout word_t values[2:1]);
        word_t temp;
        #1;
        temp = values[1];
        values[1] = values[2];
        values[2] = temp;
    endtask
    export "DPI-C" task reverse;
    word_t x[2:1];
    int y[];
    initial begin
        x[2] = 20;
        x[1] = 10;
        y = new[2];
        y[0] = 1;
        y[1] = 2;
        edit(x, y);
        if (x[2] != 10 || x[1] != 20 || y[0] != 21 || y[1] != 12 || $time != 1)
            $fatal(1, "array copyback");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
int edit(int *values, svOpenArrayHandle seq) {
    if (values[0] != 10 || values[1] != 20 || svSize(seq, 1) != 2) return 1;
    if (reverse(values)) return 1;
    int *p = svGetArrayPtr(seq);
    p[0] += values[0];
    p[1] += values[1];
    return 0;
}"#;
        run_dpi(sv, c, false).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn dpi_callbacks_select_each_instances_arrays() {
        let sv = r#"module Leaf #(parameter int WIDTH = 8);
    bit [WIDTH - 1:0] history[$];
    int arrivals[];
    export "DPI-C" task record_value;
    export "DPI-C" function read_value;
    task automatic record_value(input int value);
        #1;
        history.push_back(value);
        arrivals = new[history.size()](arrivals);
        arrivals[history.size() - 1] = $time;
    endtask
    function automatic int read_value(input int index);
        return history[index] + 100 * arrivals[index];
    endfunction
endmodule
module top;
    import "DPI-C" context task exercise();
    Leaf #(4) a();
    Leaf #(8) b();
    Leaf #(8) c();
    initial begin
        exercise();
        if ($time != 4 || a.history.size() != 2 || b.history.size() != 1 ||
            c.history.size() != 1) $fatal(1, "scope");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
int exercise(void) {
    svScope a = svGetScopeFromName("top.a");
    svScope b = svGetScopeFromName("top.b");
    svScope c = svGetScopeFromName("top.c");
    if (!a || !b || !c) return 1;
    svScope saved = svSetScope(a);
    if (record_value(23) || read_value(0) != 107) return 1;
    svSetScope(b);
    if (record_value(23) || read_value(0) != 223) return 1;
    svSetScope(c);
    if (record_value(42) || read_value(0) != 342) return 1;
    svSetScope(a);
    if (record_value(17) || read_value(1) != 401 || read_value(0) != 107) return 1;
    svSetScope(saved);
    return 0;
}"#;
        for four_state in [false, true] {
            run_dpi(sv, c, four_state).unwrap();
        }
    }

    #[cfg(unix)]
    #[test]
    fn dpi_callbacks_access_string_indexed_tables_and_record_queues() {
        let sv = r#"module top;
    typedef struct { string label; int value; } item_t;
    item_t history[$];
    int positions[string];
    import "DPI-C" context task exercise();
    export "DPI-C" task record_value;
    export "DPI-C" function read_value;
    task automatic record_value(input string label, input int value);
        item_t item;
        item.label = label;
        item.value = value;
        positions[label] = history.size();
        history.push_back(item);
    endtask
    function automatic int read_value(input string key);
        return history[positions[key]].value;
    endfunction
    initial begin
        exercise();
        if (history.size() != 2 || positions.num() != 2 || history[0].label != "sample") $fatal(1, "history");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
int exercise(void) {
    return record_value("sample", 42) || record_value("next", 99) ||
        read_value("next") != 99 || read_value("sample") != 42;
}"#;
        for four_state in [false, true] {
            run_dpi(sv, c, four_state).unwrap();
        }
    }

    #[cfg(unix)]
    #[test]
    fn dpi_callbacks_follow_scope_changes_across_module_instances() {
        let sv = r#"module Leaf #(parameter int ID = 0);
    import "DPI-C" context function void switch_and_call();
    int count;
    function automatic int target(int x);
        count += x;
        return count + ID;
    endfunction
    export "DPI-C" function target;
    initial if (ID == 1) switch_and_call();
endmodule
module top;
    Leaf #(1) a();
    Leaf #(2) b();
    Leaf #(2) c();
    initial #1 if (a.count != 7 || b.count != 4 || c.count != 9)
        $fatal(1, "wrong target %d %d %d", a.count, b.count, c.count);
endmodule"#;
        let c = r#"#include "sv_dpi.h"
void switch_and_call(void) {
    svScope saved = svSetScope(svGetScopeFromName("top.b"));
    if (target(4) != 6) return;
    svSetScope(svGetScopeFromName("top.c"));
    if (target(9) != 11) return;
    svSetScope(saved);
    target(7);
}"#;
        for four_state in [false, true] {
            run_dpi(sv, c, four_state).unwrap();
        }
    }

    #[cfg(unix)]
    #[test]
    fn dpi_task_in_package_calls_a_module_export_with_timing_and_state() {
        let sv = r#"package entry;
    import "DPI-C" context task exercise(output int y);
endpackage
module Leaf;
    int count;
    function automatic int add(int x); count += x; return count; endfunction
    task automatic update(input int x, output int y); #2; y = add(x); endtask
    export "DPI-C" task update;
endmodule
module top;
    Leaf a();
    Leaf b();
    int result;
    initial begin
        entry::exercise(result);
        if ($time != 6 || result != 12 || a.count != 12 || b.count != 5)
            $fatal(1, "wrong result %0d %0d %0d", result, a.count, b.count);
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
int exercise(int *y) {
    svSetScope(svGetScopeFromName("top.a"));
    if (update(7, y) || *y != 7) return 1;
    svSetScope(svGetScopeFromName("top.b"));
    if (update(5, y) || *y != 5) return 1;
    svSetScope(svGetScopeFromName("top.a"));
    return update(*y, y);
}"#;
        run_dpi(sv, c, false).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn disable_fork_releases_a_suspended_dpi_task_and_checks_acknowledgement() {
        let sv = r#"module top;
    task automatic delay(); #100; $fatal(1, "callback not disabled"); endtask
    export "DPI-C" task delay;
    import "DPI-C" context task work();
    import "DPI-C" function int status();
    initial begin
        fork work(); join_none
        #1;
        disable fork;
        if (status() != 1) $fatal(1, "worker not notified");
        $finish;
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
static int observed;
int work(void) {
    observed = delay() && svIsDisabledState();
    return observed;
}
int status(void) { return observed; }"#;
        run_dpi(sv, c, false).unwrap();
        let error = run_dpi(sv, &c.replace("return observed;", "return 0;"), false).unwrap_err();
        assert!(error.contains("did not acknowledge disable"), "{error}");
    }

    #[cfg(unix)]
    #[test]
    fn dpi_disabling_an_export_only_unwinds_imports_called_inside_it() {
        let sv = r#"module top;
    import "DPI-C" context task launch(input int id);
    import "DPI-C" context task nested();
    import "DPI-C" function int status();
    import "DPI-C" context task deeper();
    export "DPI-C" task middle;
    task automatic middle();
        deeper();
        $fatal(1, "continued cancelled middle");
    endtask
    export "DPI-C" task outer;
    export "DPI-C" task pause_here;
    task automatic pause_here();
        #90;
        $fatal(1, "returned from wait");
    endtask
    task automatic outer(input int id);
        if (id == 0) begin
            nested();
            $fatal(1, "continued cancelled import");
        end else #2;
        disable outer;
    endtask
    initial begin
        fork launch(0); launch(1); join
        if ($time != 2 || status() != 15) $fatal(1,"status %d", status());
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
static int observed;
int launch(int id) {
    int rc = outer(id);
    if (!rc && !svIsDisabledState()) observed |= 1 << id;
    return rc;
}
int nested(void) {
    int rc = middle();
    if (rc && svIsDisabledState() && (observed & 4)) observed |= 8;
    return rc;
}
int deeper(void) {
    int rc = pause_here();
    if (rc && svIsDisabledState()) observed |= 4;
    return rc;
}
int status(void) { return observed; }"#;
        for four_state in [false, true] {
            run_dpi(sv, c, four_state).unwrap();
        }
        let invalid = c.replace(
            "observed |= 4;\n    return rc;",
            "observed |= 4;\n    return 0;",
        );
        let error = run_dpi(sv, &invalid, true).unwrap_err();
        assert!(error.contains("did not acknowledge disable"), "{error}");
    }

    #[cfg(unix)]
    #[test]
    fn dpi_disabling_the_export_leaves_each_import_active() {
        let sv = r#"module top;
    import "DPI-C" context task launch();
    import "DPI-C" function int status();
    export "DPI-C" task stop;
    export "DPI-C" function resumed;
    int calls, returns;
    function automatic void resumed();
        returns++;
    endfunction
    task automatic delay();
        // Finishing an inner wait must keep the caller interruptible.
        #0;
        if (calls == 0) disable delay;
        #50;
        $fatal(1, "delay was not interrupted");
    endtask
    task automatic stop();
        if (calls++ == 0) begin
            delay();
            $fatal(1, "first task not cancelled");
        end
        disable stop;
        $fatal(1, "returned from self-disable");
    endtask
    initial begin
        fork
            launch();
            begin #1; launch(); end
        join
        if ($time != 1 || calls != 2) $fatal(1, "peer still running");
        if (status() != 2 || returns != 2) $fatal(1,"import disabled with its export");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
static int observed;
int launch(void) {
    int rc = stop();
    if (rc || svIsDisabledState()) return 1;
    resumed();
    ++observed;
    return 0;
}
int status(void) { return observed; }"#;
        for four_state in [false, true] {
            run_dpi(sv, c, four_state).unwrap();
        }
    }

    #[cfg(unix)]
    #[test]
    fn dpi_export_disables_all_active_imports() {
        let sv = r#"module top;
    import "DPI-C" context task work(input int n);
    import "DPI-C" function int status();
    export "DPI-C" task pause_here;
    task automatic pause_here(input int n);
        if (n == 0) begin
            #1;
            disable work;
        end else #50;
        $fatal(1, "active callback");
    endtask
    initial begin
        fork work(0); work(1); join
        if ($time != 1 || status() != 3) $fatal(1, "callers active");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
static int seen;
int work(int n) {
    int rc = pause_here(n);
    if (rc && svIsDisabledState()) seen |= 1 << n;
    return rc;
}
int status(void) { return seen; }"#;
        for four_state in [false, true] {
            run_dpi(sv, c, four_state).unwrap();
            let reversed = sv.replace("work(0); work(1);", "work(1); work(0);");
            run_dpi(&reversed, c, four_state).unwrap();
            let nested = sv.replace("disable work;", "fork begin disable work; end join");
            run_dpi(&nested, c, four_state).unwrap();
            let reversed = nested.replace("work(0); work(1);", "work(1); work(0);");
            run_dpi(&reversed, c, four_state).unwrap();
        }
    }

    #[cfg(unix)]
    #[test]
    fn dpi_disable_of_import_cancels_waits_and_allows_later_calls() {
        let sv = r#"module top;
    import "DPI-C" context task work(input int id);
    import "DPI-C" function int completed();
    export "DPI-C" task pause_here;
    event release_waiters;
    int returned;
    task automatic pause_here(input int id);
        if (id == 0) @release_waiters;
        else if (id == 1) #23;
        else #2;
        if (id < 2) $fatal(1, "cancelled callback resumed");
        returned++;
    endtask
    initial begin
        #1;
        disable work;
        #1;
        ->release_waiters;
    end
    initial begin
        fork work(0); work(1); join
        if ($time != 1 || completed() != 3)
            $fatal(1, "cancelled callers %d at %t", completed(), $time);
        work(2);
        #25;
        if (completed() != 7 || returned != 1)
            $fatal(1, "call status %d returns %d", completed(), returned);
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
static int seen;
int work(int id) {
    int rc = pause_here(id);
    if (id < 2) {
        if (rc != 1 || !svIsDisabledState()) return 0;
    } else if (rc || svIsDisabledState()) return 1;
    seen |= 1 << id;
    return rc;
}
int completed(void) { return seen; }"#;
        for four_state in [false, true] {
            run_dpi(sv, c, four_state).unwrap();
        }
    }

    #[cfg(unix)]
    #[test]
    fn dpi_disable_of_export_allows_its_import_to_continue() {
        let sv = r#"module top;
    import "DPI-C" context task work(input int id);
    import "DPI-C" function int completed();
    export "DPI-C" task pause_here;
    event release_waiters;
    int returned;
    task automatic pause_here(input int id);
        if (id == 0) @release_waiters;
        else if (id == 1) #23;
        else if (id == 2) #2;
        else #1;
        if (id < 2) $fatal(1, "cancelled callback resumed");
        returned++;
    endtask
    initial begin : controller
        bit continued;
        #1;
        begin : pause_here
            disable top.pause_here;
            continued = 1;
        end
        if (!continued) $fatal(1, "disabled a shadowing block");
        #1;
        ->release_waiters;
    end
    initial begin
        fork work(0); work(1); join
        if ($time != 2 || completed() != 3)
            $fatal(1, "cancelled callers %d at %t", completed(), $time);
        work(2);
        #25;
        if (completed() != 7 || returned != 3)
            $fatal(1, "call status %d returns %d", completed(), returned);
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
static int seen;
int work(int id) {
    int rc = pause_here(id);
    if (id < 2) {
        if (rc || svIsDisabledState() || pause_here(3) || svIsDisabledState()) return 1;
    } else if (rc || svIsDisabledState()) return 1;
    seen |= 1 << id;
    return rc;
}
int completed(void) { return seen; }"#;
        for four_state in [false, true] {
            run_dpi(sv, c, four_state).unwrap();
        }
    }

    #[cfg(unix)]
    #[test]
    fn dpi_disable_of_export_only_affects_its_own_instance() {
        let sv = r#"module worker #(parameter int ID=0) (output int called);
    import "DPI-C" context task work(input int id);
    import "DPI-C" function int status();
    export "DPI-C" task pause_here;
    task automatic pause_here(input int id);
        #8;
        if (id != 1 || ID != 1) $fatal(1, "resumed in wrong scope");
        called++;
    endtask
    initial begin
        work(ID);
        if ($time != (ID ? 8 : 1)) $fatal(1, "scope %0d time %t", ID, $time);
        if ((status() & (1 << ID)) == 0) $fatal(1, "bad result %d", status());
        called++;
    end
    initial begin
        #1;
        if (ID == 0) disable pause_here;
    end
endmodule
module top;
    int a, b;
    worker #(.ID(0)) u(a);
    worker #(.ID(1)) v(b);
    initial begin
        #10;
        if (a != 1 || b != 2) $fatal(1, "a %0d b %0d", a, b);
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
static int seen;
int work(int id) {
    int rc = pause_here(id);
    if (!rc && !svIsDisabledState()) seen |= 1 << id;
    return rc;
}
int status(void) { return seen; }"#;
        for four_state in [false, true] {
            run_dpi(sv, c, four_state).unwrap();
        }
    }

    #[cfg(unix)]
    #[test]
    fn dpi_disable_follows_the_scope_selected_by_c() {
        let sv = r#"module worker #(parameter int ID = 0);
    export "DPI-C" task pause_here;
    int called;
    task automatic delay(); #8; endtask
    task automatic pause_here(input int id);
        if (id != ID) $fatal(1, "bad scope %d %d", id, ID);
        if (id == 0 && SELF_DISABLE) begin
            #1;
            disable pause_here;
        end else delay();
        if (id != 1) $fatal(1, "callback resumed in disabled scope");
        called++;
    endtask
    initial begin
        #1;
        if (ID == 0 && !SELF_DISABLE) disable pause_here;
    end
endmodule
module top;
    import "DPI-C" context task work(input int id);
    import "DPI-C" function int status();
    worker #(0) u();
    worker #(1) v();
    initial begin
        fork
            begin
                work(0);
                if ($time != 1) $fatal(1, "u resumed at %t", $time);
            end
            begin
                work(1);
                if ($time != 8) $fatal(1, "v resumed at %t", $time);
            end
        join
        #2;
        if (u.called != 0 || v.called != 1 || status() != 3)
            $fatal(1, "calls %d %d status %d", u.called, v.called, status());
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
static int seen;
int work(int id) {
    svScope saved = svSetScope(svGetScopeFromName(id ? "top.v" : "top.u"));
    int rc = pause_here(id);
    if (!rc && !svIsDisabledState()) seen |= 1 << id;
    svSetScope(saved);
    return rc;
}
int status(void) { return seen; }"#;
        for four_state in [false, true] {
            for self_disable in ["0", "1"] {
                run_dpi(&sv.replace("SELF_DISABLE", self_disable), c, four_state).unwrap();
            }
        }
    }

    #[cfg(unix)]
    #[test]
    fn dpi_disable_tracks_each_activation_of_one_import_call_site() {
        let sv = r#"module top;
    import "DPI-C" context task work(input int id);
    import "DPI-C" function int status();
    export "DPI-C" task pause_here;
    process caller[2];
    task automatic pause_here(input int id);
        if (caller[id] != process::self()) $fatal(1, "different caller");
        #50;
        $fatal(1, "cancelled callback resumed");
    endtask
    task automatic child(input int id);
        caller[id] = process::self();
        work(id);
        if ($time != 1) $fatal(1, "child resumed too late");
    endtask
    initial #1 disable work;
    initial begin
        fork child(0); child(1); join
        if ($time != 1 || status() != 3)
            $fatal(1, "time %t status %d", $time, status());
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
static int seen;
int work(int id) {
    int rc = pause_here(id);
    if (rc && svIsDisabledState()) seen |= 1 << id;
    return rc;
}
int status(void) { return seen; }"#;
        for four_state in [false, true] {
            run_dpi(sv, c, four_state).unwrap();
        }
    }

    #[cfg(unix)]
    #[test]
    fn dpi_disable_unwinds_reentrant_calls_to_the_outermost_target() {
        let sv = r#"module top;
    import "DPI-C" context task work(input int id);
    import "DPI-C" function int status();
    export "DPI-C" task pause_here;
    task automatic pause_here(input int id);
        if (id < 2) work(id + 1);
        else begin
            #1;
            disable TARGET;
        end
        $fatal(1, "resumed disabled activation %d", id);
    endtask
    initial begin
        work(0);
        if ($time != 1 || status() != 321)
            $fatal(1, "time %t, status %d", $time, status());
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
static int order;
int work(int id) {
    int rc = pause_here(id);
    if (rc == (id != 0 || STOP_IMPORT) && svIsDisabledState() == rc)
        order = order * 10 + id + 1;
    return rc;
}
int status(void) { return order; }"#;
        // All three calls of pause_here end in either case. The outer
        // C caller survives a disable of the export itself (35.9).
        for four_state in [false, true] {
            for (target, stop) in [("pause_here", "0"), ("work", "1")] {
                run_dpi(
                    &sv.replace("TARGET", target),
                    &c.replace("STOP_IMPORT", stop),
                    four_state,
                )
                .unwrap();
            }
        }
    }

    #[cfg(unix)]
    #[test]
    fn dpi_disable_unwinds_helpers_and_their_forked_children() {
        let sv = r#"module top;
    import "DPI-C" context task launch();
    import "DPI-C" function int status();
    export "DPI-C" task worker;
    int late;
    task automatic action();
        ACTION
        #10;
        $fatal(1, "disabled helper resumed");
    endtask
    task automatic helper();
        action();
        $fatal(1, "disabled caller resumed");
    endtask
    task automatic worker();
        helper();
        $fatal(1, "disabled export resumed");
    endtask
    initial begin
        launch();
        if ($time != 1 || status() != 1)
            $fatal(1, "time %t status %d", $time, status());
        #20;
        if (late != 0) $fatal(1, "child survived disable");
    end
    CONTROLLER
endmodule"#;
        let c = r#"#include "sv_dpi.h"
static int ok;
int launch(void) {
    int rc = worker();
    ok = rc == 0 && !svIsDisabledState();
    return rc;
}
int status(void) { return ok; }"#;
        for (action, controller) in [
            ("#1; disable worker;", ""),
            (
                "fork #8 late++; join_none",
                "initial #1 disable top.worker;",
            ),
        ] {
            let source = sv
                .replace("ACTION", action)
                .replace("CONTROLLER", controller);
            for four_state in [false, true] {
                run_dpi(&source, c, four_state).unwrap();
            }
        }
    }

    #[cfg(unix)]
    #[test]
    fn dpi_disable_cancels_descendants_and_keeps_earlier_siblings() {
        let sv = r#"module top;
    import "DPI-C" context task work();
    import "DPI-C" function int status();
    export "DPI-C" task pause_here;
    int value;
    event release_waiters;
    task automatic pause_here();
        fork
            begin
                fork
                    begin @release_waiters; value += 10; end
                join_none
                #7;
                value += 100;
            end
            begin
                #1;
                disable TARGET;
                value += 1000;
            end
        join
        $fatal(1, "disabled task resumed");
    endtask
    initial begin
        fork
            begin #6; value++; end
        join_none
        #0;
        work();
        if ($time != 1 || status() != 1)
            $fatal(1, "time %t status %d", $time, status());
        #1;
        ->release_waiters;
        #10;
        if (value != 1) $fatal(1, "children %d", value);
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
static int ok;
int work(void) {
    int rc = pause_here();
    ok = rc == STOP_IMPORT && svIsDisabledState() == rc;
    return rc;
}
int status(void) { return ok; }"#;
        for four_state in [false, true] {
            for (target, stop) in [("pause_here", "0"), ("work", "1")] {
                run_dpi(
                    &sv.replace("TARGET", target),
                    &c.replace("STOP_IMPORT", stop),
                    four_state,
                )
                .unwrap();
            }
        }
    }

    #[cfg(unix)]
    #[test]
    fn dpi_exported_task_disables_its_callers_named_block() {
        let sv = r#"module top;
    import "DPI-C" context task launch();
    import "DPI-C" function int status();
    export "DPI-C" task stop;
    task automatic stop();
        disable top.worker;
        $fatal(1, "returned past disable");
    endtask
    initial begin
        repeat (2) begin : worker
            launch();
            $fatal(1, "not disabled");
        end
        if (status() != 2) $fatal(1,"missing disable acknowledgement");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
static int observed;
int launch(void) {
    int rc = stop();
    observed += rc && svIsDisabledState();
    return rc;
}
int status(void) { return observed; }"#;
        for four_state in [false, true] {
            run_dpi(sv, c, four_state).unwrap();
        }
        let error = run_dpi(sv, &c.replace("return rc;", "return 0;"), false).unwrap_err();
        assert!(error.contains("did not acknowledge disable"), "{error}");
        let error = run_dpi(sv, &c.replace("return rc;", "stop(); return rc;"), false).unwrap_err();
        assert!(error.contains("called an export after disable"), "{error}");
    }

    #[cfg(unix)]
    #[test]
    fn dpi_disable_unwinds_nested_imports_and_checks_function_acknowledgement() {
        let sv = r#"module top;
    import "DPI-C" context task outer();
    import "DPI-C" context function int inner();
    import "DPI-C" function int status();
    export "DPI-C" task bounce;
    export "DPI-C" function stop;
    task automatic bounce();
        #1;
        void'(inner());
        $fatal(1, "returned from inner");
    endtask
    function automatic void stop();
        process p;
        p = process::self();
        p.kill();
        $fatal(1, "returned from kill");
    endfunction
    initial begin
        fork begin
            outer();
            $fatal(1, "returned from outer");
        end join
        if (status() != 12) $fatal(1, "unwind order %0d", status());
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
static int seen;
int outer(void) {
    int rc = bounce();
    svTimeVal t = { .type = sv_sim_time };
    if (rc && svIsDisabledState() && !svGetTime(svGetScope(), &t) && t.low == 1)
        seen = 10 * seen + 2;
    return rc;
}
int inner(void) {
    stop();
    if (svIsDisabledState()) {
        seen = 10 * seen + 1;
        svAckDisabledState();
    }
    return 0;
}
int status(void) { return seen; }"#;
        run_dpi(sv, c, true).unwrap();
        for (invalid, message) in [
            ("", "did not acknowledge disable"),
            (
                "svAckDisabledState(); stop();",
                "called an export after disable",
            ),
        ] {
            let error =
                run_dpi(sv, &c.replace("svAckDisabledState();", invalid), true).unwrap_err();
            assert!(error.contains(message), "{error}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn dpi_exported_task_updates_an_indexed_class_member() {
        let sv = r#"module top;
    class state_t; int data; endclass
    state_t pool[2];
    import "DPI-C" context task drive();
    export "DPI-C" task capture;
    task automatic capture(input int id);
        pool[id].data++;
    endtask
    initial begin
        pool[0] = new; pool[1] = new;
        drive();
        #1;
        if (pool[1].data != 1 || pool[0].data != 0) $fatal(1, "wrong handle");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
int drive(void) { return capture(1); }"#;
        for four_state in [false, true] {
            run_dpi(sv, c, four_state).unwrap();
        }
    }

    #[cfg(unix)]
    #[test]
    fn dpi_exported_task_records_the_calling_process_by_index() {
        let sv = r#"module top;
    import "DPI-C" context task work(input int id);
    import "DPI-C" function int status();
    export "DPI-C" task pause_here;
    process p[2];
    task automatic pause_here(input int id);
        p[id] = process::self();
        #4;
    endtask
    initial begin
        for (int i = 0; i < 2; i++) fork
            automatic int j = i;
            work(j);
        join_none
        #1;
        p[0].kill();
        if (status() != 1) $fatal(1,"immediate %0d", status());
        wait fork;
        if (status() != 3) $fatal(1,"final %0d", status());
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
static int seen;
int work(int id) {
    int rc = pause_here(id);
    if (rc == svIsDisabledState() && rc == (id == 0)) seen |= 1 << id;
    return rc;
}
int status(void) { return seen; }"#;
        for four_state in [false, true] {
            run_dpi(sv, c, four_state).unwrap();
        }
    }

    #[cfg(unix)]
    #[test]
    fn dpi_disable_distinguishes_activations_of_the_same_call_site() {
        let sv = r#"module top;
    import "DPI-C" context task work(input int id);
    import "DPI-C" function int status();
    export "DPI-C" task pause_here;
    process p[2];
    task automatic pause_here(input int id); #4; endtask
    initial begin
        for (int i = 0; i < 2; i++) fork
            automatic int j = i;
            begin
                p[j] = process::self();
                work(j);
            end
        join_none
        #1;
        p[0].kill();
        if (status() != 1) $fatal(1, "wrong worker stopped");
        wait fork;
        if (status() != 3) $fatal(1, "second worker did not finish");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
static int seen;
int work(int id) {
    int rc = pause_here(id);
    if (rc == svIsDisabledState() && rc == (id == 0)) seen |= 1 << id;
    return rc;
}
int status(void) { return seen; }"#;
        run_dpi(sv, c, false).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn dpi_callback_preserves_caller_random_state() {
        let sv = r#"module top;
    import "DPI-C" context task work();
    export "DPI-C" task tick;
    task automatic tick(); #1; endtask
    initial begin
        process p;
        int expected;
        p = process::self();
        p.srandom(1111);
        expected = $urandom;
        p.srandom(1111);
        work();
        if (expected != $urandom) $fatal(1, "random state changed");
    end
endmodule"#;
        let c = r#"#include "sv_dpi.h"
int work(void) { return tick(); }"#;
        run_dpi(sv, c, false).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn dpi_context_function_cannot_call_exported_task() {
        let sv = r#"module top;
    task automatic delay(); #1; endtask
    export "DPI-C" task delay;
    import "DPI-C" context function void illegal();
    initial illegal();
endmodule"#;
        let c = r#"#include "sv_dpi.h"
void illegal(void) { delay(); }"#;
        let error = run_dpi(sv, c, false).unwrap_err();
        assert!(error.contains("DPI-C import illegal failed"), "{error}");
    }

    #[test]
    fn non_utf8_comments_are_allowed_by_default_in_sources_and_nested_headers() {
        use celox_sv_analyzer::syntax::SourceEncoding;
        let dir = tempfile::tempdir().unwrap();
        let top = dir.path().join("top.sv");
        std::fs::write(&top, b"// copyright \xa9\n`include \"outer.svh\"\nmodule Top; initial begin if (`VALUE != 42) $fatal; $finish; end endmodule").unwrap();
        fixture(dir.path(), "outer.svh", "`include \"inner.svh\"\n");
        std::fs::write(
            dir.path().join("inner.svh"),
            b"/* \xff\xfe */\n`define VALUE 42\n",
        )
        .unwrap();
        let mut options = fixture_options(vec![top.clone()], Mode::Simulation);
        run(&options).unwrap();
        options.source_encoding = SourceEncoding::Utf8;
        assert!(run(&options).unwrap_err().contains("utf-8"));
        // A UTF-8 top must still enforce strict encoding in nested includes.
        std::fs::write(&top, "`include \"outer.svh\"\nmodule Top; endmodule").unwrap();
        assert!(run(&options).unwrap_err().contains("cannot read include"));
        options.source_encoding = SourceEncoding::default();
        run(&options).unwrap();
        std::fs::write(&top, b"module Top; initial $display(\"\xff\"); endmodule").unwrap();
        assert!(run(&options).unwrap_err().contains("outside a comment"));
        assert_eq!(
            parse_options(
                &[
                    "--mode",
                    "parsing",
                    "--state-mode",
                    "2state",
                    "--source-encoding",
                    "utf8",
                    "--",
                    "top.sv"
                ]
                .map(str::to_owned)
            )
            .unwrap()
            .source_encoding,
            SourceEncoding::Utf8
        );
    }

    #[test]
    fn missing_include_directory_is_a_driver_error_even_without_an_include_directive() {
        let dir = tempfile::tempdir().unwrap();
        let path = fixture(dir.path(), "valid.sv", "module Top; endmodule");
        let mut opts = fixture_options(vec![path], Mode::Preprocessing);
        opts.includes = vec![dir.path().join("missing")];
        assert!(
            run(&opts)
                .unwrap_err()
                .contains("include directory is unavailable")
        );
    }

    #[test]
    fn elaboration_checks_feedback_and_shared_procedural_variables_without_scheduling() {
        let dir = tempfile::tempdir().unwrap();
        let latch = r#"
            module Latch(input wire s, r, output wire q, qbar);
                nand (q, s, qbar);
                nand (qbar, r, q);
            endmodule
        "#;
        // Plain always procedures may write the same variable (6.5).
        let shared = r#"
            module Shared(input wire [1:0] e, output reg [1:0] state);
                always @(e) state = e;
                always @(e) state = ~e;
            endmodule
        "#;
        for four_state in [false, true] {
            for source in [
                latch.to_owned(),
                shared.to_owned(),
                format!("{latch}{shared}"),
            ] {
                let path = fixture(dir.path(), "valid.sv", &source);
                let mut options = fixture_options(vec![path], Mode::Elaboration);
                options.four_state = four_state;
                run(&options).unwrap_or_else(|error| panic!("{source}: {error}"));
            }
            // The execution planner still checks that it can schedule the design.
            let path = fixture(dir.path(), "feedback.sv", latch);
            let mut options = fixture_options(vec![path], Mode::Plan);
            options.four_state = four_state;
            let error = run(&options).unwrap_err();
            assert!(error.contains("Combinational loop detected"), "{error}");
        }
    }

    #[test]
    fn elaboration_counts_alternative_forms_of_a_comb_process_once() {
        let dir = tempfile::tempdir().unwrap();
        // A watched multi-store process can have symbolic definitions for
        // individual bits and an imperative alternative for the whole vector.
        let source = r#"
            module Top(input wire [3:0] d, output reg [3:0] q);
                integer k;
                always @* begin
                    for (k = 0; k < 4; k = k + 1) q[k] = d[k];
                end
                initial forever @(q);
            endmodule
        "#;
        let path = fixture(dir.path(), "alternatives.sv", source);
        let mut options = fixture_options(vec![path], Mode::Elaboration);
        for four_state in [false, true] {
            options.four_state = four_state;
            run(&options).unwrap();
        }
    }

    #[test]
    fn elaboration_rejects_invalid_writers_and_connections_across_all_roots() {
        let dir = tempfile::tempdir().unwrap();
        for (source, message) in [
            (
                "module M(input bit a, b, output logic y); always_comb y = a; always_comb y = b; endmodule",
                "multiple variable drivers",
            ),
            (
                "module M(input wire clk, a, b, output logic y); always_ff @(posedge clk) y <= a; always_ff @(posedge clk) y <= b; endmodule",
                "multiple variable drivers",
            ),
            (
                "module M(input bit a, b, output logic y); assign y = a; assign y = b; endmodule",
                "multiple variable drivers",
            ),
            (
                "package p; logic y; endpackage
              module Writer(input wire a); assign p::y = a; endmodule
              module M(input wire a, b); Writer u(a); Writer v(b); endmodule",
                "multiple drivers of package variable",
            ),
            (
                "module Child(input wire a); endmodule module M; Child u(.missing()); endmodule",
                "child port connection",
            ),
            (
                "module A; wire q, qb; nand(q, qb, 1'b1); nand(qb, q, 1'b1); endmodule
              module B; Missing child(); endmodule",
                "Missing",
            ),
        ] {
            let path = fixture(dir.path(), "invalid.sv", source);
            let mut options = fixture_options(vec![path], Mode::Elaboration);
            for four_state in [false, true] {
                options.four_state = four_state;
                let error = run(&options).unwrap_err();
                assert!(error.contains(message), "{source}: {error}");
            }
        }
    }

    /// Elaboration builds a design whose import no C function provides, and
    /// runs nothing: a static initializer that calls the import is not run.
    /// A simulation of it fails at that call.
    #[test]
    fn elaboration_runs_no_initializer_of_an_unlinked_import() {
        let dir = tempfile::tempdir().unwrap();
        let path = fixture(
            dir.path(),
            "unlinked.sv",
            r#"module Top;
                import "DPI-C" function int unlinked_sum(input int a, input int b);
                int total = unlinked_sum(1, 2);
            endmodule"#,
        );
        run(&fixture_options(vec![path.clone()], Mode::Elaboration)).unwrap();
        let error = run(&fixture_options(vec![path], Mode::Simulation)).unwrap_err();
        assert!(error.contains("unlinked_sum"), "{error}");
    }

    #[test]
    fn simulation_runs_final_on_quiescence_but_elaboration_does_not() {
        let dir = tempfile::tempdir().unwrap();
        let path = fixture(
            dir.path(),
            "final.sv",
            "module Top; initial #2; final $fatal(1, \"from final\"); endmodule",
        );
        run(&fixture_options(vec![path.clone()], Mode::Elaboration)).unwrap();
        let error = run(&fixture_options(vec![path], Mode::Simulation)).unwrap_err();
        assert!(error.contains("from final"), "{error}");
    }

    #[test]
    fn simulation_that_reports_an_error_runs_to_its_end_then_fails() {
        let dir = tempfile::tempdir().unwrap();
        let path = fixture(
            dir.path(),
            "error.sv",
            "module Top; initial begin $warning(\"w\"); $error(\"e\"); #1 $error(\"late\"); end endmodule",
        );
        let error = run(&fixture_options(vec![path], Mode::Simulation)).unwrap_err();
        assert_eq!(error, "run-time errors reported: 2");
        let path = fixture(
            dir.path(),
            "warning.sv",
            "module Top; initial begin $warning(\"w\"); $info(\"i\"); end endmodule",
        );
        run(&fixture_options(vec![path], Mode::Simulation)).unwrap();
    }

    #[test]
    fn simulation_passes_all_common_plusargs_to_each_run() {
        let dir = tempfile::tempdir().unwrap();
        let path = fixture(
            dir.path(),
            "combined.sv",
            r#"
module Top;
    initial begin
        if (!$test$plusargs("enable") || !$test$plusargs("delay"))
            $fatal(1, "missing option");
        if ($test$plusargs("first") && $test$plusargs("second"))
            $fatal(1, "combined distinct variants");
        $finish;
    end
endmodule
"#,
        );
        let mut opts = options(&[
            "--mode",
            "simulation",
            "--state-mode",
            "4state",
            "--plusarg",
            "+enable",
            "--sdf-corner",
            "max",
            "--plusarg",
            "+delay",
            "--",
            path.to_str().unwrap(),
        ])
        .unwrap();
        assert_eq!(opts.sdf_corner, celox::SdfCorner::Maximum);
        run(&opts).unwrap();
        opts.simvariants = vec!["first".into(), "second".into()];
        run(&opts).unwrap();
        opts.plusargs.pop();
        assert!(run(&opts).is_err());
    }

    #[test]
    fn simulation_variants_use_separate_arguments_and_fresh_state() {
        let dir = tempfile::tempdir().unwrap();
        let path = fixture(
            dir.path(),
            "variants.sv",
            r#"
module Top;
    int value = 0;
    initial begin
        if (!$value$plusargs("value=%d", value)) $fatal(1, "missing variant");
        if (value != 1 && value != 2) $fatal(1, "bad variant");
        if ($test$plusargs("value=1") && $test$plusargs("value=2"))
            $fatal(1, "arguments combined");
        #1;
        value = 99;
        $finish;
    end
endmodule
"#,
        );
        let mut opts = fixture_options(vec![path], Mode::Simulation);
        opts.simvariants = vec!["value=1".into(), "value=2".into()];
        run(&opts).unwrap();
        opts.simvariants = vec!["other=1".into(), "value=1".into()];
        assert!(run(&opts).is_err());
        opts.simvariants = vec!["value=1".into(), "value=3".into()];
        assert!(run(&opts).is_err());
        let opts = options(&[
            "--mode",
            "simulation",
            "--state-mode",
            "2state",
            "--simvariant",
            "value=1",
            "--simvariant",
            "value=2",
            "a.sv",
        ])
        .unwrap();
        assert_eq!(opts.simvariants, ["value=1", "value=2"]);
    }

    #[test]
    fn preprocessing_stops_before_syntax_and_reports_directive_errors() {
        let dir = tempfile::tempdir().unwrap();
        let path = fixture(
            dir.path(),
            "tokens.sv",
            "`define WORD expanded\n`WORD\nmodule unfinished;",
        );
        let mut opts = fixture_options(vec![path], Mode::Preprocessing);
        run(&opts).unwrap();
        opts.mode = Mode::Parsing;
        assert!(run(&opts).is_err());
        let path = fixture(dir.path(), "invalid.sv", "`include \"missing.svh\"\n");
        assert!(run(&fixture_options(vec![path], Mode::Preprocessing)).is_err());
        assert_eq!(
            options(&["--mode", "preprocessing", "--state-mode", "2state", "a.sv"])
                .unwrap()
                .mode,
            Mode::Preprocessing
        );
    }

    #[test]
    fn parsing_checks_all_units_before_let_and_checker_expansion() {
        let dir = tempfile::tempdir().unwrap();
        let package = fixture(dir.path(), "p.sv", "package P; let f(x) = !x; endpackage");
        let top = fixture(
            dir.path(),
            "top.sv",
            "module Top; import P::*; initial if (f(.x(1))) ; endmodule",
        );
        let mut options = fixture_options(vec![package, top], Mode::Parsing);
        run(&options).unwrap();
        for invalid in [
            "package Q; let +; endpackage",
            "checker C(input ,); endchecker",
        ] {
            let bad = fixture(dir.path(), "bad.sv", invalid);
            options.files.push(bad);
            assert!(run(&options).is_err(), "{invalid}");
            options.files.pop();
        }

        let path = fixture(dir.path(), "checker.sv", "checker C(input x); endchecker");
        let mut options = fixture_options(vec![path], Mode::Parsing);
        run(&options).unwrap();
        options.mode = Mode::Elaboration;
        let error = run(&options).unwrap_err();
        assert!(
            error.contains("direction requires a formal type"),
            "{error}"
        );
    }

    #[test]
    fn parsing_stops_before_metadata_roots_elaboration_and_simulation() {
        let dir = tempfile::tempdir().unwrap();
        for (name, code) in [
            ("unit.sv", "typedef logic [7:0] Byte;"),
            ("package.sv", "package P; typedef logic Byte; endpackage"),
            ("roots.sv", "module A; endmodule module B; endmodule"),
            ("unresolved.sv", "module Top; Missing child(); endmodule"),
            ("semantic.sv", "module Top(input MissingType x); endmodule"),
            ("runtime.sv", "module Top; initial $fatal(1); endmodule"),
        ] {
            let path = fixture(dir.path(), name, code);
            let mut options = fixture_options(vec![path], Mode::Parsing);
            // Even an explicit nonexistent top is irrelevant to syntax parsing.
            options.top = Some("Missing".into());
            run(&options).unwrap_or_else(|error| panic!("{name}: {error}"));
        }
        for code in [
            "module Top;",
            "typedef logic [7:0]",
            "`include \"missing.svh\"\n",
        ] {
            let path = fixture(dir.path(), "invalid.sv", code);
            let options = fixture_options(vec![path], Mode::Parsing);
            assert!(
                run(&options)
                    .unwrap_err()
                    .to_lowercase()
                    .contains("parse error")
            );
        }
        assert_eq!(
            options(&["--mode", "parsing", "--state-mode", "2state", "a.sv"])
                .unwrap()
                .mode,
            Mode::Parsing
        );
    }

    #[test]
    fn rejects_sources_without_a_module_root() {
        let dir = tempfile::tempdir().unwrap();
        for (name, code) in [
            (
                "unit.sv",
                "typedef logic [7:0] Byte; function automatic int twice(int x); return x * 2; endfunction",
            ),
            (
                "package.sv",
                "package P; parameter int W=8; typedef logic [W-1:0] Byte; endpackage",
            ),
        ] {
            let path = fixture(dir.path(), name, code);
            let mut options = fixture_options(vec![path], Mode::Elaboration);
            // Elaboration of packages and compilation-unit items alone
            // elaborates those scopes (IEEE 1800-2023 3.12.1); a simulation
            // needs a module root.
            run(&options).unwrap_or_else(|error| panic!("{name}: {error}"));
            options.mode = Mode::Simulation;
            assert!(run(&options).unwrap_err().contains("module root"));
            options.mode = Mode::Elaboration;
            options.top = Some("Missing".into());
            assert!(run(&options).is_err());
        }
        // A class or an interface no module instantiates elaborates as well,
        // and has no module root to simulate.
        for (name, code) in [
            ("class.sv", "class C; int x; endclass"),
            ("interface.sv", "interface Bus; logic x; endinterface"),
        ] {
            let path = fixture(dir.path(), name, code);
            let mut options = fixture_options(vec![path], Mode::Elaboration);
            run(&options).unwrap_or_else(|error| panic!("{name}: {error}"));
            options.mode = Mode::Simulation;
            assert!(run(&options).unwrap_err().contains("module root"), "{name}");
        }
        // Errors of such sources are errors of the elaboration.
        for (name, code, diagnostic) in [
            ("parse.sv", "typedef logic [7:0]", "parse error"),
            (
                "bad_unit.sv",
                "function automatic int f(); #1; return 0; endfunction",
                "delay control in a function",
            ),
            (
                "undeclared_unit.sv",
                "function automatic int f(); return missing; endfunction",
                "`missing` is not declared",
            ),
            (
                "undeclared_interface.sv",
                "interface Bus; logic x; assign x = missing; endinterface",
                "`missing` is not declared",
            ),
        ] {
            let path = fixture(dir.path(), name, code);
            let options = fixture_options(vec![path], Mode::Elaboration);
            let error = run(&options)
                .err()
                .unwrap_or_else(|| panic!("{name} was accepted"));
            assert!(error.to_lowercase().contains(diagnostic), "{name}: {error}");
        }
    }

    #[test]
    fn preprocesses_real_includes_defines_and_preserves_compiler_directives() {
        let dir = tempfile::tempdir().unwrap();
        let headers = dir.path().join("headers");
        std::fs::create_dir(&headers).unwrap();
        fixture(&headers, "width.svh", "`define WIDTH `COMMAND_WIDTH\n");
        let child = fixture(
            dir.path(),
            "child.sv",
            "`timescale 1ns/1ps\nmodule Child(output logic [7:0] y); assign y=8'd42; endmodule",
        );
        let top = fixture(
            dir.path(),
            "top.sv",
            r#"`include "width.svh"
`timescale 1ns/1ps
`default_nettype none
`line 30 "authored.sv" 0
module Top;
    logic [`WIDTH-1:0] y;
    Child c(.y);
    initial begin
        #1;
        if ($bits(y) != 8 || y != 42 || $time != 1 || `FLAG != 1)
            $fatal(1, "preprocessor inputs or time scope changed");
        $finish;
    end
endmodule
"#,
        );
        let mut options = fixture_options(vec![child, top], Mode::Simulation);
        options.defines = vec![
            ("COMMAND_WIDTH".into(), Some("8".into())),
            ("FLAG".into(), None),
        ];
        options.includes = vec![headers];
        run(&options).unwrap();
        let code = std::fs::read_to_string(&options.files[1]).unwrap();
        let includes: Vec<_> = options.includes.iter().map(PathBuf::as_path).collect();
        let expanded = celox_sv_analyzer::syntax::preprocess_source(
            &code,
            &options.files[1],
            &options.defines,
            &includes,
        )
        .unwrap()
        .text;
        for directive in [
            "`timescale 1ns/1ps",
            "`default_nettype none",
            "`line 30 \"authored.sv\" 0",
        ] {
            assert!(expanded.contains(directive), "{expanded}");
        }
        options.includes.clear();
        assert!(run(&options).unwrap_err().contains("parse error"));
        let missing_net = fixture(
            dir.path(),
            "nettype.sv",
            "`default_nettype none\nmodule Top; assign undeclared = 1'b1; endmodule",
        );
        options.files = vec![missing_net];
        options.mode = Mode::Elaboration;
        assert!(run(&options).is_err());
    }
}
