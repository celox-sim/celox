#![allow(clippy::disallowed_methods)] // This binary is the process environment boundary.

#[cfg(not(any(target_arch = "x86_64", target_arch = "aarch64")))]
compile_error!("the celox command currently supports only x86-64 and AArch64");

// Frontend trees and background JIT passes allocate many short-lived objects.
// Keep this choice at the CLI boundary so library/VPI hosts own their allocator.
#[global_allocator]
static ALLOCATOR: mimalloc::MiMalloc = mimalloc::MiMalloc;

use std::{
    env,
    ffi::OsStr,
    io::Write,
    path::{Path, PathBuf},
    process::{Command, ExitCode},
};

use celox::{
    NativeProgramImage, StateDifference, StateFile, StateObject, StateRole, format_state_value,
};
use clap::{Args, CommandFactory, FromArgMatches, Parser, Subcommand};

#[path = "celox/build_cache.rs"]
mod build_cache;
#[path = "celox/cdsp.rs"]
mod cdsp;
#[path = "celox/checkpoint_fs.rs"]
mod checkpoint_fs;
#[path = "celox/counters.rs"]
mod counters;
#[path = "celox/coverage.rs"]
mod coverage;
#[path = "celox/project.rs"]
mod project;
#[path = "celox/runner.rs"]
mod runner;
#[path = "celox/state_signal.rs"]
mod state_signal;
#[path = "celox/system_checkpoint.rs"]
mod system_checkpoint;

use project::{Design, DesignArgs};

#[derive(Parser)]
#[command(
    name = "celox",
    version = env!("CARGO_PKG_VERSION"),
    about = "Compile and run Veryl and SystemVerilog designs with Celox"
)]
struct Cli {
    #[command(subcommand)]
    command: CliCommand,
}

#[derive(Subcommand)]
// Parsed once per process; boxing would only complicate the matches.
#[allow(clippy::large_enum_variant)]
#[command(defer = true)]
enum CliCommand {
    /// Run a SystemVerilog or Veryl native testbench.
    Run(RunArgs),
    /// Build native executables for VPI testbenches.
    Vpi(VpiArgs),
    /// Inspect saved simulation state files.
    State(StateArgs),
    /// Merge, report, and compare covergroup coverage databases.
    Coverage(coverage::CoverageArgs),
}

#[derive(Args)]
struct RunArgs {
    #[command(flatten)]
    design: DesignArgs,

    #[command(flatten)]
    execution: runner::ExecutionArgs,

    /// Listen on loopback TCP for one Surfer client (SystemVerilog).
    #[arg(long, value_name = "PORT", conflicts_with_all = [
        "compile_only", "save_state_on", "save_state_at_time", "save_state_dir", "restore_checkpoint"
    ])]
    cdsp: Option<u16>,

    /// Maximum SV scheduler steps or Veryl ticks (default: project setting or 1000000).
    /// Does not bound compilation or work within a single step/tick.
    #[arg(long, value_parser = clap::value_parser!(u64).range(1..))]
    max_steps: Option<u64>,

    /// Compile a C or C++ source that provides DPI imports (repeatable).
    #[arg(long = "dpi-source", value_name = "FILE")]
    dpi_sources: Vec<PathBuf>,

    /// ABI of the second argument of svPutPartSelectLogic (default: pointer).
    #[arg(long, value_enum, value_name = "ABI")]
    dpi_logic_part_select: Option<celox::DpiLogicPartSelectAbi>,

    #[command(flatten)]
    save_state: SaveStateArgs,

    /// Write the coverage of the design's covergroups to this file as JSON
    /// when the run ends, also when it fails (SystemVerilog).
    #[arg(long, value_name = "FILE", conflicts_with = "compile_only")]
    coverage_report: Option<PathBuf>,

    /// Write a mergeable coverage database (`celox::CoverageDatabase` JSON) to
    /// this file when the run ends, also when it fails (SystemVerilog).
    #[arg(long, value_name = "FILE", conflicts_with = "compile_only")]
    coverage_db: Option<PathBuf>,

    /// Load an existing coverage database before starting the run (repeatable, SystemVerilog).
    #[arg(
        long = "load-coverage-db",
        value_name = "FILE",
        conflicts_with = "compile_only"
    )]
    load_coverage_dbs: Vec<PathBuf>,

    /// Pass a testbench argument such as `+iterations=9` (repeatable).
    /// Positional arguments starting with `+` also reach Veryl's
    /// `$tb::runtime_args` and SystemVerilog's plusarg queries in order.
    #[arg(
        long = "plusarg",
        visible_alias = "runtime-arg",
        value_name = "+ARG",
        allow_hyphen_values = true
    )]
    plusarg: Vec<String>,
    #[arg(skip)]
    plusargs: Vec<String>,
}

/// When `celox run` saves state files for `celox state dump/diff`.
#[derive(Args, Clone, Default)]
struct SaveStateArgs {
    /// Count the cycles of this signal for --save-state-at, such as
    /// `tb.clk`: a cycle is a change of the signal to 1.
    #[arg(long, value_name = "SIGNAL", requires = "save_state_at")]
    save_state_on: Option<String>,
    /// Save the state after these cycles of --save-state-on, counted from 1.
    #[arg(
        long,
        value_name = "N",
        value_delimiter = ',',
        requires = "save_state_on",
        value_parser = clap::value_parser!(u64).range(1..)
    )]
    save_state_at: Vec<u64>,
    /// Save the state at these simulation times (SystemVerilog), in units of
    /// the design's global time precision.
    #[arg(long, value_name = "T", value_delimiter = ',')]
    save_state_at_time: Vec<u64>,
    /// Disable the default SIGUSR1 checkpoint handler (Unix, SystemVerilog).
    #[arg(long)]
    no_checkpoint_on_signal: bool,
    /// Resume a trusted CLI checkpoint with the same design and options.
    #[arg(long, value_name = "FILE")]
    restore_checkpoint: Option<PathBuf>,
    /// The directory of the saved files, `<signal>-<N>.state` and
    /// `time-<T>.state` or `signal-<PID>-<N>.checkpoint` (default: the current directory).
    #[arg(long, value_name = "DIR")]
    save_state_dir: Option<PathBuf>,
}

impl SaveStateArgs {
    fn is_empty(&self) -> bool {
        self.save_state_on.is_none()
            && self.save_state_at_time.is_empty()
            && self.restore_checkpoint.is_none()
    }
}

struct RunConfig {
    dpi_sources: Vec<PathBuf>,
    dpi_logic_part_select: Option<celox::DpiLogicPartSelectAbi>,
    cdsp: Option<u16>,
    execution: runner::ExecutionArgs,
    design: Design,
    opt_level: celox::OptLevel,
    max_steps: u64,
    save_state: SaveStateArgs,
    coverage_report: Option<PathBuf>,
    coverage_db: Option<PathBuf>,
    load_coverage_dbs: Vec<PathBuf>,
    plusargs: Vec<String>,
}

fn resolve_design(arguments: DesignArgs) -> Design {
    arguments.resolve().unwrap_or_else(|message| {
        Cli::command()
            .error(clap::error::ErrorKind::InvalidValue, message)
            .exit()
    })
}

fn cli_from_matches(mut matches: clap::ArgMatches) -> Result<Cli, clap::Error> {
    // Consuming the matches avoids cloning every parsed value and default.
    // Only the relative positions of interleaved inputs are needed later.
    let run = matches.subcommand_matches("run");
    let design = run.or_else(|| {
        matches
            .subcommand_matches("vpi")?
            .subcommand_matches("build")
    });
    let indices = |m: Option<&clap::ArgMatches>, id: &str| {
        m.and_then(|m| m.indices_of(id))
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
    };
    let mut sources = indices(design, "sources");
    let filelists = indices(design, "filelists");
    let explicit = indices(run, "plusarg");
    let mut cli = Cli::from_arg_matches_mut(&mut matches)?;
    let design = match &mut cli.command {
        CliCommand::Run(arguments) => {
            let mut plusargs = arguments.design.take_plusargs(&mut sources);
            plusargs.extend(
                explicit
                    .into_iter()
                    .zip(std::mem::take(&mut arguments.plusarg)),
            );
            plusargs.sort_by_key(|&(position, _)| position);
            arguments.plusargs = plusargs.into_iter().map(|(_, plusarg)| plusarg).collect();
            &mut arguments.design
        }
        CliCommand::Vpi(VpiArgs {
            command: VpiCommand::Build(arguments),
        }) => &mut arguments.design,
        CliCommand::State(_) | CliCommand::Coverage(_) => return Ok(cli),
    };
    design.capture_input_order(sources, filelists);
    Ok(cli)
}

fn parse_opt_level(value: &str) -> Result<celox::OptLevel, String> {
    celox::OptLevel::parse(value).ok_or_else(|| "expected O0, O1, or O2".to_string())
}

fn resolve_run_config(arguments: RunArgs) -> RunConfig {
    let design = arguments
        .design
        .resolve_for_run(arguments.execution.native_image_input.is_some())
        .unwrap_or_else(|message| {
            Cli::command()
                .error(clap::error::ErrorKind::InvalidValue, message)
                .exit()
        });
    RunConfig {
        dpi_sources: arguments.dpi_sources,
        dpi_logic_part_select: arguments.dpi_logic_part_select,
        cdsp: arguments.cdsp,
        execution: arguments.execution,
        opt_level: design.opt_level.unwrap_or(celox::OptLevel::O2),
        max_steps: arguments
            .max_steps
            .or(design.max_steps)
            .unwrap_or(1_000_000),
        design,
        save_state: arguments.save_state,
        coverage_report: arguments.coverage_report,
        coverage_db: arguments.coverage_db,
        load_coverage_dbs: arguments.load_coverage_dbs,
        plusargs: arguments.plusargs,
    }
}

fn run_testbench(arguments: RunArgs) -> Result<(), String> {
    #[cfg(target_os = "linux")]
    {
        unsafe extern "C" {
            fn celox_interpreter_allocator_defaults();
            fn celox_tiered_allocator_defaults();
        }
        // SAFETY: the CLI owns its allocator and has not started workers yet.
        unsafe {
            match arguments.execution.backend() {
                runner::Backend::Interpreter => celox_interpreter_allocator_defaults(),
                runner::Backend::Tiered => celox_tiered_allocator_defaults(),
                _ => {}
            }
        }
    }
    let mut arguments = resolve_run_config(arguments);
    arguments.design.opt_level = Some(arguments.opt_level);
    if arguments.design.has_sv() {
        return run_sv(arguments, None);
    }
    if let Some(image_path) = arguments.execution.native_image_input.clone()
        && arguments.design.sources.is_empty()
    {
        let root = arguments
            .design
            .project_root
            .clone()
            .unwrap_or_else(|| env::current_dir().unwrap_or_else(|_| PathBuf::from(".")));
        let image = build_cache::load_standalone_image(&image_path, &root)
            .map_err(|error| error.to_string())?;
        if !image.has_veryl_testbench() {
            if arguments.design.top.trim().is_empty()
                && let Some(top) = image.top_name()
            {
                arguments.design.top = top.to_owned();
            }
            return run_sv(arguments, Some(image));
        }
    }
    if arguments.dpi_logic_part_select.is_some() {
        return Err("--dpi-logic-part-select requires a SystemVerilog design".into());
    }
    if !arguments.dpi_sources.is_empty() {
        return Err("--dpi-source requires a SystemVerilog design".into());
    }
    if arguments.cdsp.is_some() {
        return Err("--cdsp requires a SystemVerilog testbench".into());
    }
    if arguments.coverage_report.is_some() {
        return Err("--coverage-report requires a SystemVerilog testbench".into());
    }
    if arguments.coverage_db.is_some() || !arguments.load_coverage_dbs.is_empty() {
        return Err(
            "--coverage-db and --load-coverage-db require a SystemVerilog testbench".into(),
        );
    }
    if arguments.execution.native_image_input.is_none()
        && !arguments.design.sources.iter().all(|path| {
            path.extension()
                .is_some_and(|extension| extension == "veryl")
        })
    {
        return Err("pass .sv/.v sources, or Veryl project sources".into());
    }
    if !arguments.save_state.is_empty() {
        return Err(
            "--save-state-on, --save-state-at-time and --restore-checkpoint currently require a SystemVerilog testbench"
                .into(),
        );
    }
    runner::run(
        arguments.execution,
        arguments.design,
        arguments.max_steps,
        arguments.plusargs,
    )
    .map_err(|error| {
        if matches!(
            &error,
            runner::RunError::InvalidConfiguration { .. }
                | runner::RunError::InvalidConfigurationOwned { .. }
        ) {
            clap::Error::raw(clap::error::ErrorKind::ArgumentConflict, error.to_string()).exit();
        }
        error.to_string()
    })
}

fn run_sv(
    mut arguments: RunConfig,
    preloaded_image: Option<NativeProgramImage>,
) -> Result<(), String> {
    arguments.execution.validate_sv().unwrap_or_else(|message| {
        clap::Error::raw(clap::error::ErrorKind::ArgumentConflict, message).exit()
    });
    let target_cpu = arguments
        .execution
        .resolved_target_cpu()
        .unwrap_or_else(|message| {
            clap::Error::raw(clap::error::ErrorKind::InvalidValue, message).exit()
        });
    let build_cache_max_size = arguments
        .execution
        .resolved_build_cache_max_size()
        .unwrap_or_else(|message| {
            clap::Error::raw(clap::error::ErrorKind::InvalidValue, message).exit()
        });
    if let Some(path) = &arguments.coverage_report {
        check_coverage_output("--coverage-report", path, &arguments)?;
    }
    if let Some(path) = &arguments.coverage_db {
        check_coverage_output("--coverage-db", path, &arguments)?;
        if let Some(report_path) = &arguments.coverage_report
            && file_identity(path).is_some()
            && file_identity(path) == file_identity(report_path)
        {
            return Err(format!(
                "--coverage-db {} names the same file as --coverage-report {}",
                path.display(),
                report_path.display()
            ));
        }
    }
    let preloaded_coverage_dbs: Vec<celox::CoverageDatabase> = arguments
        .load_coverage_dbs
        .iter()
        .map(|path| {
            celox::CoverageDatabase::read_file(path)
                .map_err(|err| format!("cannot read --load-coverage-db {}: {err}", path.display()))
        })
        .collect::<Result<_, _>>()?;
    // Install before compiling so requests received during compilation are
    // deferred until the first safe simulation boundary.
    let signal =
        (cfg!(unix) && arguments.cdsp.is_none() && !arguments.save_state.no_checkpoint_on_signal)
            .then(state_signal::StateSignal::install)
            .transpose()?;
    let force_signals = !arguments.design.signal_access.force_signals.is_empty();
    let hotspot = arguments
        .execution
        .use_hotspot(force_signals)
        .unwrap_or_else(|message| {
            clap::Error::raw(clap::error::ErrorKind::ArgumentConflict, message).exit()
        });
    arguments.execution.report_jit(force_signals, hotspot);
    let backend = arguments.execution.backend();
    let native_memory_width = arguments.execution.resolved_native_memory_width();
    let x86_slp = arguments.execution.resolved_x86_slp();
    let settle_check = std::env::var_os("CELOX_SETTLE_CHECK").is_some();
    let trace_native = std::env::var_os("CELOX_TRACE_NATIVE").is_some();
    let has_waveform = arguments.execution.vcd.is_some() || arguments.execution.fst.is_some();
    let settle_profile = arguments.execution.settle_profile.is_some()
        || arguments.execution.activation_profile.is_some();
    let activation_profile = arguments.execution.activation_profile.is_some();
    let native_pgo = if arguments.execution.pgo_profile_generate.is_some() {
        celox::NativePgoMode::Generate
    } else if !arguments.execution.pgo_profile_use.is_empty() {
        let profile =
            celox::NativePgoProfile::read_and_merge_paths(&arguments.execution.pgo_profile_use)
                .map_err(|error| format!("failed to load --pgo-profile-use: {error}"))?;
        celox::NativePgoMode::Use(std::sync::Arc::new(profile))
    } else {
        celox::NativePgoMode::Auto
    };
    let pgo_mode_key = build_cache::pgo_cache_key(&native_pgo);

    let mut native_image = if let Some(image) = preloaded_image {
        Some(image)
    } else if let Some(image_path) = &arguments.execution.native_image_input {
        let root = arguments
            .design
            .project_root
            .clone()
            .unwrap_or_else(|| env::current_dir().unwrap_or_else(|_| PathBuf::from(".")));
        let image = build_cache::load_standalone_image(image_path, &root)
            .map_err(|error| error.to_string())?;
        if arguments.design.top.trim().is_empty()
            && let Some(top) = image.top_name()
        {
            arguments.design.top = top.to_owned();
        }
        Some(image)
    } else {
        None
    };

    let is_mixed = arguments.design.is_mixed();
    let veryl_sources = if native_image.is_none() && is_mixed {
        arguments.design.veryl_sources()?
    } else {
        Vec::new()
    };
    let veryl_metadata = if native_image.is_none() && is_mixed {
        arguments.design.veryl_metadata()?
    } else {
        None
    };

    let has_dpi = !arguments.dpi_sources.is_empty() || !arguments.design.dpi_libraries.is_empty();
    if arguments.dpi_logic_part_select.is_some() && !has_dpi {
        return Err("--dpi-logic-part-select requires --dpi-source or a DPI library".into());
    }
    let mut raw_sources = Vec::new();
    let mut sv_design_sources: Option<project::SvDesignSources> = None;
    let native = if has_dpi {
        if native_image.is_none() {
            raw_sources = arguments.design.sv_sources()?;
        }
        let mut options = celox::DpiSourceOptions {
            logic_part_select: arguments.dpi_logic_part_select.unwrap_or_default(),
            ..Default::default()
        };
        if !is_mixed {
            let design = &arguments.design;
            options.tops = if design.tops.is_empty() {
                vec![design.top.clone()]
            } else {
                design.tops.clone()
            };
            options.parameters.clone_from(design.sv_parameters());
            options.parameters.extend(
                design
                    .parameters
                    .iter()
                    .map(|(name, value)| (name.clone(), value.to_string())),
            );
        }
        Some(
            celox::DpiSources::prepare_with_options(
                &mut raw_sources,
                &arguments.dpi_sources,
                &arguments.design.include_dirs,
                &arguments.design.dpi_libraries,
                &options,
            )
            .map_err(|error| error.to_string())?,
        )
    } else {
        None
    };

    let mut design_root = arguments
        .design
        .project_root
        .clone()
        .unwrap_or_else(|| env::current_dir().unwrap_or_else(|_| PathBuf::from(".")));
    let mut sv_build_cache: Option<build_cache::BuildCache> = None;
    let mut cached_image_loaded = false;

    if native_image.is_none() {
        if !has_dpi {
            sv_design_sources = Some(arguments.design.sv_design_sources()?);
        }
        let path_refs: Vec<&Path> = if has_dpi {
            raw_sources.iter().map(|(_, p)| p.as_path()).collect()
        } else {
            match sv_design_sources.as_ref().expect("loaded above") {
                project::SvDesignSources::Raw(sources) => {
                    sources.iter().map(|(_, p)| p.as_path()).collect()
                }
                project::SvDesignSources::Preprocessed(preprocessed) => preprocessed
                    .observed_files()
                    .iter()
                    .map(|file| file.path.as_path())
                    .collect(),
            }
        };
        design_root =
            build_cache::sv_design_root(arguments.design.project_root.as_deref(), &path_refs)
                .map_err(|error| error.to_string())?;

        let (cache_dir, _) = arguments.execution.effective_build_cache_dir();
        if !is_mixed
            && matches!(backend, runner::Backend::Native)
            && arguments.execution.dump_settle_plan.is_none()
            && let Some(cache_dir) = cache_dir
        {
            let cache_sources = if has_dpi {
                build_cache::SvCacheSources::Raw(&raw_sources)
            } else {
                build_cache::SvCacheSources::from_design_sources(
                    sv_design_sources.as_ref().expect("loaded above"),
                )
            };
            let key = build_cache::SvBuildCacheKey {
                mode: "run",
                design: &arguments.design,
                root: &design_root,
                sources: cache_sources,
                opt_level: arguments.opt_level,
                four_state: arguments.design.four_state.unwrap_or(false),
                target_cpu,
                threads: arguments.execution.threads,
                always_partition: arguments.execution.always_partition,
                native_memory_width,
                x86_slp,
                pass_overrides: arguments.execution.pass_overrides(),
                has_waveform,
                cdsp: arguments.cdsp.is_some(),
                settle_check,
                settle_profile,
                activation_profile,
                trace_native,
                has_dpi,
                pgo_mode_key: pgo_mode_key.clone(),
            };
            sv_build_cache =
                match build_cache::BuildCache::for_sv(&cache_dir, build_cache_max_size, &key) {
                    Ok(cache) => Some(cache),
                    Err(error) => {
                        let _ = writeln!(std::io::stderr().lock(), "build cache disabled: {error}");
                        if arguments.execution.report {
                            println!(
                                "CELOX_BUILD_CACHE test={} status=bypass",
                                arguments.design.top
                            );
                        }
                        None
                    }
                };
            if let Some(cache) = &sv_build_cache {
                if let Some(image) = cache.load() {
                    if let Some(project::SvDesignSources::Preprocessed(preprocessed)) =
                        sv_design_sources.as_ref()
                    {
                        arguments
                            .design
                            .report_preprocessed_warnings(preprocessed.warnings())?;
                    }
                    native_image = Some(image);
                    cached_image_loaded = true;
                }
                if arguments.execution.report {
                    println!(
                        "CELOX_BUILD_CACHE test={} status={} path={}",
                        arguments.design.top,
                        if cached_image_loaded { "hit" } else { "miss" },
                        cache.path().display()
                    );
                }
            }
        }
    }

    let optimize_options = {
        let mut opt = celox::OptimizeOptions::new(arguments.opt_level)
            .with_max_native_memory_width(native_memory_width);
        if arguments.execution.always_partition {
            opt = opt.with_parallel_partition(celox::ParallelPartition::Always);
        }
        opt
    };

    let veryl_refs: Vec<(&str, &Path)> = veryl_sources
        .iter()
        .map(|(text, path)| (text.as_str(), path.as_path()))
        .collect();
    let builder = if native_image.is_some() {
        celox::Simulation::from_sv_sources(Vec::new(), &arguments.design.top)
    } else if has_dpi {
        let source_refs = raw_sources
            .iter()
            .map(|(text, path)| (text.as_str(), path.as_path()))
            .collect();
        if veryl_refs.is_empty() {
            celox::Simulation::from_sv_sources(source_refs, &arguments.design.top)
        } else {
            celox::Simulation::from_mixed_sources(veryl_refs, source_refs, &arguments.design.top)
        }
    } else {
        match sv_design_sources.take().expect("loaded above") {
            project::SvDesignSources::Raw(sources) => {
                raw_sources = sources;
                let source_refs = raw_sources
                    .iter()
                    .map(|(text, path)| (text.as_str(), path.as_path()))
                    .collect();
                if veryl_refs.is_empty() {
                    celox::Simulation::from_sv_sources(source_refs, &arguments.design.top)
                } else {
                    celox::Simulation::from_mixed_sources(
                        veryl_refs,
                        source_refs,
                        &arguments.design.top,
                    )
                }
            }
            project::SvDesignSources::Preprocessed(preprocessed) => {
                if veryl_refs.is_empty() {
                    celox::Simulation::from_preprocessed_sv(preprocessed, &arguments.design.top)
                } else {
                    celox::Simulation::from_mixed_preprocessed(
                        veryl_refs,
                        preprocessed,
                        &arguments.design.top,
                    )
                }
            }
        }
    };
    let builder = match veryl_metadata {
        Some(metadata) => builder.with_metadata(metadata),
        None => builder,
    }
    .tops(arguments.design.tops.clone())
    .diagnostics_from_env()
    .four_state(
        native_image
            .as_ref()
            .map_or(arguments.design.four_state.unwrap_or(false), |img| {
                img.four_state()
            }),
    )
    .direct_jit(hotspot && arguments.execution.direct_jit())
    .threads(arguments.execution.threads as usize)
    .opt_level(arguments.opt_level)
    .optimize_options(optimize_options)
    .x86_slp(x86_slp)
    .target_cpu(target_cpu)
    .diagnostic_policy(arguments.design.diagnostics.clone())
    .legacy_empty_reductions(arguments.design.legacy_empty_reductions)
    .sv_timescale(arguments.design.timescale)
    .signal_access(arguments.design.signal_access.clone())
    .plusargs(arguments.plusargs.iter().cloned())
    .defer_initialization(arguments.save_state.restore_checkpoint.is_some());
    let builder = match arguments.execution.compile_threads {
        Some(threads) => builder.compile_threads(threads as usize),
        None => builder,
    };
    // Live waveform reads need every signal store, including unused internal nets.
    let builder = if arguments.cdsp.is_some() {
        builder.dead_store_policy(celox::DeadStorePolicy::Off)
    } else {
        builder
    };
    let builder = if let Some(native) = &native {
        // SAFETY: the user supplies trusted C implementations of the
        // prepared design's imports.
        unsafe { builder.dpi_sources(native) }.map_err(|error| error.to_string())?
    } else {
        builder
    };
    let builder =
        arguments
            .execution
            .pass_overrides()
            .iter()
            .fold(builder, |builder, &(enable, pass)| {
                if enable {
                    builder.enable_pass(pass)
                } else {
                    builder.disable_pass(pass)
                }
            });
    let builder = if trace_native {
        builder.trace_native().trace_on_build()
    } else {
        builder
    };
    // Cross-check every partitioned settle against a full one (slow).
    let builder = builder.settle_check(settle_check);
    let builder = match &arguments.execution.dump_settle_plan {
        Some(path) => builder.settle_plan_output(path),
        None => builder,
    };
    let builder = builder
        .settle_profile(settle_profile)
        .activation_profile(activation_profile)
        .native_pgo_mode(native_pgo);
    let builder = if let Some(path) = &arguments.execution.vcd {
        builder.vcd(path)
    } else if let Some(path) = &arguments.execution.fst {
        builder.fst(path)
    } else {
        builder
    }
    .trace_max_array(arguments.execution.trace_max_array);
    let builder = if signal.is_some() || arguments.save_state.restore_checkpoint.is_some() {
        builder.file_system(|| Box::<checkpoint_fs::CheckpointFs>::default())
    } else {
        builder
    };
    let builder = arguments.design.apply_parameters(builder);

    if arguments.execution.compile_only {
        let compile_start = std::time::Instant::now();
        match backend {
            runner::Backend::Native => {
                let image = if let Some(image) = native_image.take() {
                    image
                } else {
                    let compiled = builder
                        .compile_native()
                        .map_err(|error| format!("compilation failed:\n{error}"))?;
                    report_warnings(compiled.warnings())?;
                    if let Some(cache) = &sv_build_cache
                        && !has_elaboration_diagnostics(compiled.warnings())
                    {
                        cache.store(compiled.program_image());
                    }
                    compiled.into_program_image()
                };
                if let Some(output_path) = &arguments.execution.native_image_output {
                    if let Some(parent) = output_path
                        .parent()
                        .filter(|path| !path.as_os_str().is_empty())
                    {
                        std::fs::create_dir_all(parent).map_err(|error| {
                            format!(
                                "failed to create output directory {}: {error}",
                                parent.display()
                            )
                        })?;
                    }
                    build_cache::write_relative_image(&image, &design_root, output_path)
                        .map_err(|error| error.to_string())?;
                    if arguments.execution.report {
                        println!(
                            "CELOX_NATIVE_IMAGE test={} mode=generated path={}",
                            arguments.design.top,
                            output_path.display()
                        );
                    }
                }
            }
            #[cfg(feature = "cranelift")]
            runner::Backend::Cranelift => {
                let sim = builder
                    .build_cranelift()
                    .map_err(|error| format!("compilation failed:\n{error}"))?;
                report_warnings(sim.warnings())?;
            }
            #[cfg(feature = "wasm-runtime")]
            runner::Backend::Wasm => {
                let sim = builder
                    .build_wasm()
                    .map_err(|error| format!("compilation failed:\n{error}"))?;
                report_warnings(sim.warnings())?;
            }
            runner::Backend::Interpreter | runner::Backend::Tiered => {
                unreachable!("non-compiled backends were rejected above")
            }
        }
        let compile_elapsed = compile_start.elapsed();
        if arguments.execution.report {
            writeln!(
                std::io::stdout(),
                "CELOX_TEST_TIMING test={} compile_ns={} execute_ns=0 jit_execute_ns=NA",
                arguments.design.top,
                compile_elapsed.as_nanos(),
            )
            .ok();
        }
        return Ok(());
    }

    let max_steps = if arguments.execution.unlimited {
        u64::MAX
    } else {
        arguments.max_steps
    };
    // `CELOX_PHASE_TIMING` (see `celox::diagnostics`).
    let phase_timing = std::env::var_os("CELOX_PHASE_TIMING").is_some_and(|value| value != "0");
    let checkpoint = arguments
        .save_state
        .restore_checkpoint
        .as_deref()
        .map(system_checkpoint::read)
        .transpose()?;
    macro_rules! execute_with {
        ($make_sim:expr => $budget:expr $(, $report_hotspots:ident)? $(; $identify:path, $prepare:path)?) => {{
            let compile_start = std::time::Instant::now();
            let mut simulation = ($make_sim)
                .map_err(|error| format!("compilation failed:\n{error}"))?;
            $(
                if let Some(saved) = checkpoint.as_ref() {
                    $prepare(&mut simulation, saved)?;
                }
            )?
            let compile_elapsed = compile_start.elapsed();
            report_warnings(simulation.warnings())?;
            let mut execute_counts = None;
            let (result, execute_elapsed) = if let Some(port) = arguments.cdsp {
                for db in preloaded_coverage_dbs {
                    simulation.load_coverage_database(db);
                }
                // A port that cannot be opened ends the command before the run.
                let listener = cdsp::listen(port)?;
                let start = std::time::Instant::now();
                let result =
                    cdsp::serve(&mut simulation, max_steps, listener, &mut std::io::stdout());
                (result, start.elapsed())
            } else {
                let progress = checkpoint
                    .map(|saved| system_checkpoint::install(&mut simulation, saved))
                    .transpose()?;
                for db in preloaded_coverage_dbs {
                    simulation.load_coverage_database(db);
                }
                let mut saves = StateSaves::new(
                    &simulation,
                    arguments.design.signal_root(),
                    &arguments.save_state,
                    signal,
                )?;
                $(saves.identify = Some($identify);)?
                if let Some(progress) = progress {
                    saves.restore_progress(&simulation, arguments.design.signal_root(), progress)?;
                }
                let counters = arguments
                    .execution
                    .report
                    .then(counters::ExecuteCounters::start)
                    .flatten();
                let start = std::time::Instant::now();
                let result = simulate_sv_with_budget(
                    &mut simulation,
                    max_steps,
                    saves,
                    &mut std::io::stdout(),
                    arguments.execution.report,
                    backend,
                    $budget,
                );
                let elapsed = start.elapsed();
                if phase_timing {
                    tracing::debug!("[phase-timing] simulation: {elapsed:?}");
                }
                execute_counts = counters.and_then(counters::ExecuteCounters::stop);
                (result, elapsed)
            };
            // After the run, its output drained, whether or not it failed.
            let result = match &arguments.coverage_report {
                Some(path) => {
                    let written = write_coverage_report(path, &simulation.coverage());
                    match (result, written) {
                        (Err(run), Err(write)) => Err(format!("{run}\ncelox: {write}")),
                        (result, written) => result.and(written),
                    }
                }
                None => result,
            };
            let result = match &arguments.coverage_db {
                Some(path) => {
                    let written = simulation.save_coverage_db(path).map_err(|error| {
                        format!("cannot write the coverage database {}: {error}", path.display())
                    });
                    match (result, written) {
                        (Err(run), Err(write)) => Err(format!("{run}\ncelox: {write}")),
                        (result, written) => result.and(written),
                    }
                }
                None => result,
            };
            if arguments.execution.report {
                writeln!(
                    std::io::stdout(),
                    "CELOX_TEST_TIMING test={} compile_ns={} execute_ns={} jit_execute_ns=NA",
                    arguments.design.top,
                    compile_elapsed.as_nanos(),
                    execute_elapsed.as_nanos()
                )
                .ok();
                // The execute phase's own work, for comparisons that must
                // leave out compilation (`perf stat` counts the process).
                if let Some(counted) = &execute_counts {
                    writeln!(
                        std::io::stdout(),
                        "CELOX_TEST_COUNTERS test={} instructions={} cycles={}",
                        arguments.design.top,
                        counted.instructions,
                        counted.cycles
                    )
                    .ok();
                }
            }
            $(if arguments.execution.report { $report_hotspots(&simulation, &arguments.design.top); })?
            runner::write_settle_profile(
                arguments.execution.settle_profile.as_deref(),
                simulation.layout(),
                simulation.settle_profile(),
            )
            .map_err(|error| format!("cannot write the settle profile: {error}"))?;
            runner::write_activation_profile(
                arguments.execution.activation_profile.as_deref(),
                simulation.activation_profile(),
                simulation.settle_profile(),
                Some(&simulation.scheduler_stats()),
            )
            .map_err(|error| format!("cannot write the activation profile: {error}"))?;
            runner::write_pgo_profile(
                arguments.execution.pgo_profile_generate.as_deref(),
                simulation.pgo_profile(),
            )?;
            // What dropping the simulation does outside its memory, then
            // leave its memory to the end of the process: freeing the program
            // of a large design takes seconds (see `Simulation::finish_outputs`).
            let start = std::time::Instant::now();
            if let Err(error) = simulation.finish_outputs() {
                writeln!(
                    std::io::stderr(),
                    "celox: warning: cannot finish the waveform: {error}"
                )
                .ok();
            }
            std::mem::forget(simulation);
            if phase_timing {
                tracing::debug!("[phase-timing] teardown: {:?}", start.elapsed());
            }
            result
        }};
    }
    macro_rules! execute {
        ($build:ident $(, $report_hotspots:ident)?) => {
            execute_with!(builder.$build() => |_, _| Ok(u64::MAX) $(, $report_hotspots)?)
        };
        ($build:ident => $budget:expr $(, $report_hotspots:ident)? $(; $identify:path, $prepare:path)?) => {
            execute_with!(builder.$build() => $budget $(, $report_hotspots)? $(; $identify, $prepare)?)
        };
    }
    match backend {
        runner::Backend::Native => {
            if let Some(image) = native_image.take() {
                if let Some(image_path) = &arguments.execution.native_image_input
                    && arguments.execution.report
                {
                    println!(
                        "CELOX_NATIVE_IMAGE test={} mode=loaded path={}",
                        arguments.design.top,
                        image_path.display()
                    );
                }
                execute_with!(builder.build_native_from_image(image) => |_, _| Ok(u64::MAX))
            } else if let Some(cache) = &sv_build_cache {
                execute_with!(
                    builder.compile_native().and_then(|compiled| {
                        if !has_elaboration_diagnostics(compiled.warnings()) {
                            cache.store(compiled.program_image());
                        }
                        compiled.initialize()
                    }) => |_, _| Ok(u64::MAX)
                )
            } else {
                execute!(build)
            }
        }
        #[cfg(feature = "cranelift")]
        runner::Backend::Cranelift => execute!(build_cranelift),
        runner::Backend::Interpreter => execute!(build_interpreter),
        #[cfg(feature = "wasm-runtime")]
        runner::Backend::Wasm => execute!(build_wasm),
        #[cfg(hotspot_jit)]
        runner::Backend::Tiered
            if arguments.execution.automatic_jit()
                && hotspot
                && checkpoint.as_ref().is_none_or(|s| s.layout.is_some())
                && arguments.cdsp.is_none() =>
        {
            execute!(build_tiered_run => celox::Simulation::native_run_budget, report_sv_hotspots;
                system_checkpoint::identify, system_checkpoint::prepare)
        }
        runner::Backend::Tiered => execute!(build_tiered, report_sv_hotspots),
    }
}

/// Check that a coverage output (`--coverage-report` or `--coverage-db`) `path`
/// is none of the files the run reads or writes, which writing it would overwrite.
fn check_coverage_output(flag: &str, path: &Path, arguments: &RunConfig) -> Result<(), String> {
    let execution = &arguments.execution;
    let save_state = &arguments.save_state;
    let mut others: Vec<(&str, &Path)> = Vec::new();
    for (option, paths) in [
        ("a source", &arguments.design.sources),
        ("the project or a file list", &arguments.design.read_files),
        ("--dpi-lib", &arguments.design.dpi_libraries),
        ("--dpi-source", &arguments.dpi_sources),
    ] {
        others.extend(paths.iter().map(|path| (option, path.as_path())));
    }
    for (option, path) in [
        ("--restore-checkpoint", &save_state.restore_checkpoint),
        ("--save-state-dir", &save_state.save_state_dir),
        ("--vcd", &execution.vcd),
        ("--fst", &execution.fst),
        ("--settle-profile", &execution.settle_profile),
        ("--activation-profile", &execution.activation_profile),
        ("--pgo-profile-generate", &execution.pgo_profile_generate),
        ("--dump-settle-plan", &execution.dump_settle_plan),
    ] {
        others.extend(path.as_deref().map(|path| (option, path)));
    }
    others.extend(
        execution
            .pgo_profile_use
            .iter()
            .map(|path| ("--pgo-profile-use", path.as_path())),
    );
    let report = file_identity(path);
    for (option, other) in others {
        if report.is_some() && file_identity(other) == report {
            return Err(format!(
                "{flag} {} names the same file as {option} {}",
                path.display(),
                other.display()
            ));
        }
    }
    Ok(())
}

/// What tells whether two paths name one file: the canonical path where
/// the file or its directory exists, otherwise the absolute path.
fn file_identity(path: &Path) -> Option<PathBuf> {
    if let Ok(path) = path.canonicalize() {
        return Some(path);
    }
    let directory = match path.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent,
        _ => Path::new("."),
    };
    match (directory.canonicalize(), path.file_name()) {
        (Ok(directory), Some(name)) => Some(directory.join(name)),
        _ => std::path::absolute(path).ok(),
    }
}

/// Write `report` to `path` as pretty JSON (the camelCase serde form of
/// [`celox::CoverageReport`]), ending in a newline.
fn write_coverage_report(path: &Path, report: &celox::CoverageReport) -> Result<(), String> {
    let error = |error: &dyn std::fmt::Display| {
        format!(
            "cannot write the coverage report {}: {error}",
            path.display()
        )
    };
    let mut file = std::io::BufWriter::new(std::fs::File::create(path).map_err(|e| error(&e))?);
    serde_json::to_writer_pretty(&mut file, report).map_err(|e| error(&e))?;
    file.write_all(b"\n")
        .and_then(|()| file.flush())
        .map_err(|e| error(&e))
}

#[cfg(test)]
fn simulate_sv<B: celox::SimBackend>(
    simulation: &mut celox::Simulation<B>,
    max_steps: u64,
    saves: StateSaves<B>,
    output: &mut (impl Write + Send),
    report: bool,
    backend: runner::Backend,
) -> Result<(), String> {
    simulate_sv_with_budget(
        simulation,
        max_steps,
        saves,
        output,
        report,
        backend,
        |_, _| Ok(u64::MAX),
    )
}

type RunBudget<B> =
    for<'a> fn(&'a mut celox::Simulation<B>, u64) -> Result<u64, &'a celox::SimulatorError>;

fn simulate_sv_with_budget<B: celox::SimBackend>(
    simulation: &mut celox::Simulation<B>,
    max_steps: u64,
    mut saves: StateSaves<B>,
    output: &mut (impl Write + Send),
    report: bool,
    backend: runner::Backend,
    budget: RunBudget<B>,
) -> Result<(), String> {
    let result = simulate_sv_inner(
        simulation, max_steps, &mut saves, output, report, backend, budget,
    );
    simulation
        .flush_vcd()
        .map_err(|error| format!("VCD flush failed: {error}"))?;
    result
}

fn simulate_sv_inner<B: celox::SimBackend>(
    simulation: &mut celox::Simulation<B>,
    max_steps: u64,
    saves: &mut StateSaves<B>,
    output: &mut (impl Write + Send),
    report: bool,
    backend: runner::Backend,
    budget: RunBudget<B>,
) -> Result<(), String> {
    let initial = simulation.eval_comb();
    drain_sv_output(simulation, output, &mut saves.failed)?;
    initial.map_err(|error| error.to_string())?;
    if report {
        report_sv_scheduler(simulation, "initial", 0, output)?;
    }
    saves.start(simulation);
    saves.service_signal(simulation);
    // Both interpreted execution and the initial tier return to the host
    // every slot. Drain short runs here to avoid cloning the layout and
    // starting a writer before the simulation has warmed up.
    let starts_on_host = matches!(
        backend,
        runner::Backend::Interpreter | runner::Backend::Tiered
    );
    let mut steps = 0;
    while !simulation.is_finished()
        && let Some(next) = simulation.next_event_time()
    {
        if steps == max_steps {
            return Err(format!("simulation exceeded --max-steps {}", max_steps));
        }
        // A scheduled checkpoint may require single-stepping through a
        // clock edge. It must not prevent the scheduler from taking over.
        let remaining = (max_steps - steps)
            .min(budget(simulation, steps).map_err(|error| format!("native scheduler: {error}"))?);
        if (!starts_on_host || steps >= 8) && !saves.saves_at_steps() {
            // A process reporting every clock otherwise parks and wakes a
            // writer at every clock. Start the concurrent drain when the
            // scheduler can actually run across slot boundaries.
            if starts_on_host
                && let Some(run) = simulation.run_slots_until_output(remaining, || {
                    saves.signal.as_ref().is_some_and(|s| s.pending())
                })
            {
                drain_sv_output(simulation, output, &mut saves.failed)?;
                steps += run.map_err(|error| error.to_string())?;
                saves.service_signal(simulation);
                continue;
            }
            if let Some(run) = run_sv_slots(simulation, remaining, saves, output)? {
                steps += run;
                continue;
            }
        }
        saves.before(simulation, next)?;
        let step = simulation.step();
        drain_sv_output(simulation, output, &mut saves.failed)?;
        if step.map_err(|error| error.to_string())?.is_none() {
            break;
        }
        saves.after_step(simulation)?;
        steps += 1;
    }
    let finished = simulation.finish();
    drain_sv_output(simulation, output, &mut saves.failed)?;
    finished.map_err(|error| error.to_string())?;
    saves.finish(simulation)?;
    if report {
        report_sv_scheduler(simulation, "finished", steps, output)?;
    }
    if saves.failed {
        return Err("SystemVerilog testbench reported an assertion failure or $error".to_string());
    }
    Ok(())
}

/// Report actual compiled-slot execution as well as static eligibility.
fn report_sv_scheduler<B: celox::SimBackend>(
    simulation: &celox::Simulation<B>,
    phase: &str,
    total_slots: u64,
    output: &mut impl Write,
) -> Result<(), String> {
    let stats = simulation.scheduler_stats();
    let compiled = stats
        .kernels
        .iter()
        .filter(|kernel| matches!(kernel, celox::KernelSchedule::Compiled))
        .count();
    let fallback: std::collections::BTreeSet<_> = stats
        .kernels
        .iter()
        .filter_map(|kernel| match kernel {
            celox::KernelSchedule::Reference(reason) => Some(reason.as_str()),
            celox::KernelSchedule::Compiled => None,
        })
        .collect();
    writeln!(output, "CELOX_SCHEDULER phase={phase} mode={:?} total_slots={total_slots} compiled_slots={} compiled_runs={} reference_steps={} native_service_calls={} kernel_compiled={} kernel_reference={} call_stack_saves={} call_stack_saved_bytes={} call_stack_restored_bytes={} reasons_json={}",
        stats.mode, stats.compiled_slots, stats.compiled_runs, stats.reference_steps, stats.native_service_calls, compiled, stats.kernels.len()-compiled,
        stats.call_stack_saves, stats.call_stack_saved_bytes, stats.call_stack_restored_bytes,
        serde_json::to_string(&fallback).expect("scheduler reasons are serializable"))
        .map_err(|error| format!("failed to write scheduler report: {error}"))
}

/// The state files a SystemVerilog run saves (`--save-state-*`).
///
/// A cycle of the counted signal is a time step at whose end the signal is
/// 1 while it was not at the end of the previous one (or after the initial
/// settle). Its file is saved right after that time step, with every region
/// of the time done. A file for time `T` holds the state after everything
/// due at times up to `T`, saved before the run advances past `T`.
struct StateSaves<B: celox::SimBackend> {
    /// Query the live layout at capture time, even if it changed since
    /// the last signal. Fixed-layout runs need no additional metadata.
    identify: Option<system_checkpoint::LayoutQuery<B>>,
    counted: Option<(String, celox::SignalRef)>,
    /// The cycles still to save, in descending order.
    cycles: Vec<u64>,
    count: u64,
    high: bool,
    /// The times still to save, in descending order.
    times: Vec<u64>,
    directory: PathBuf,
    signal: Option<state_signal::StateSignal>,
    signal_sequence: u64,
    failed: bool,
    started: bool,
}

/// Persistent CLI bookkeeping; signal registration and output directory are local.
#[derive(Default, serde::Serialize, serde::Deserialize)]
struct SavedStateSaves {
    counted: Option<String>,
    cycles: Vec<u64>,
    count: u64,
    high: bool,
    times: Vec<u64>,
    signal_sequence: u64,
    failed: bool,
    started: bool,
}

impl<B: celox::SimBackend> Default for StateSaves<B> {
    fn default() -> Self {
        Self {
            identify: None,
            counted: None,
            cycles: Vec::new(),
            count: 0,
            high: false,
            times: Vec::new(),
            directory: PathBuf::new(),
            signal: None,
            signal_sequence: 0,
            failed: false,
            started: false,
        }
    }
}

impl<B: celox::SimBackend> StateSaves<B> {
    fn progress(&self) -> SavedStateSaves {
        SavedStateSaves {
            counted: self.counted.as_ref().map(|(name, _)| name.clone()),
            cycles: self.cycles.clone(),
            count: self.count,
            high: self.high,
            times: self.times.clone(),
            signal_sequence: self.signal_sequence,
            failed: self.failed,
            started: self.started,
        }
    }

    fn restore_progress(
        &mut self,
        simulation: &celox::Simulation<B>,
        top: &str,
        saved: SavedStateSaves,
    ) -> Result<(), String> {
        self.counted = saved
            .counted
            .map(|name| resolve_signal_path(simulation, top, &name).map(|signal| (name, signal)))
            .transpose()?;
        self.cycles = saved.cycles;
        self.count = saved.count;
        self.high = saved.high;
        self.times = saved.times;
        self.signal_sequence = saved.signal_sequence;
        self.failed = saved.failed;
        self.started = saved.started;
        Ok(())
    }

    fn new(
        simulation: &celox::Simulation<B>,
        top: &str,
        arguments: &SaveStateArgs,
        signal: Option<state_signal::StateSignal>,
    ) -> Result<Self, String> {
        let counted = match &arguments.save_state_on {
            Some(path) => Some((path.clone(), resolve_signal_path(simulation, top, path)?)),
            None => None,
        };
        let descending = |values: &[u64]| {
            let mut values = values.to_vec();
            values.sort_unstable_by(|a, b| b.cmp(a));
            values.dedup();
            values
        };
        let directory = arguments
            .save_state_dir
            .clone()
            .unwrap_or_else(|| PathBuf::from("."));
        if !arguments.is_empty() || signal.is_some() {
            std::fs::create_dir_all(&directory)
                .map_err(|error| format!("cannot create {}: {error}", directory.display()))?;
        }
        if signal.is_some() {
            let _ = writeln!(
                std::io::stderr().lock(),
                "SIGUSR1 checkpoint ready (pid {}): {}",
                std::process::id(),
                directory.display()
            );
        }
        Ok(Self {
            signal,
            counted,
            cycles: descending(&arguments.save_state_at),
            times: descending(&arguments.save_state_at_time),
            directory,
            ..Default::default()
        })
    }

    /// Whether a state file is still to be saved at a time or a cycle,
    /// which takes a step at a time.
    fn saves_at_steps(&self) -> bool {
        !self.times.is_empty() || !self.cycles.is_empty()
    }

    fn level(simulation: &mut celox::Simulation<B>, signal: celox::SignalRef) -> bool {
        let (value, mask) = simulation.get_four_state(signal);
        value == 1u8.into() && mask == 0u8.into()
    }

    fn start(&mut self, simulation: &mut celox::Simulation<B>) {
        if !self.started {
            if let Some((_, signal)) = self.counted {
                self.high = Self::level(simulation, signal);
            }
            self.started = true;
        }
    }

    /// Save the times before `next`, the time the next step runs.
    fn before(&mut self, simulation: &mut celox::Simulation<B>, next: u64) -> Result<(), String> {
        self.service_signal(simulation);
        while let Some(&time) = self.times.last()
            && time < next
        {
            self.times.pop();
            self.save(simulation, format!("time-{time}.state"))?;
        }
        Ok(())
    }

    fn after_step(&mut self, simulation: &mut celox::Simulation<B>) -> Result<(), String> {
        let Some((name, signal)) = &self.counted else {
            self.service_signal(simulation);
            return Ok(());
        };
        let (name, signal) = (name.clone(), *signal);
        let high = Self::level(simulation, signal);
        let rose = high && !self.high;
        self.high = high;
        if rose {
            self.count += 1;
            if self.cycles.last() == Some(&self.count) {
                self.cycles.pop();
                self.save(simulation, format!("{name}-{}.state", self.count))?;
            }
        }
        self.service_signal(simulation);
        Ok(())
    }

    /// After the run: nothing changes any more, so the state at a later
    /// time is the final one; a cycle not reached is an error.
    fn finish(&mut self, simulation: &mut celox::Simulation<B>) -> Result<(), String> {
        self.before(simulation, u64::MAX)?;
        if let Some(cycle) = self.cycles.last() {
            let (name, _) = self.counted.as_ref().expect("cycles count a signal");
            return Err(format!(
                "the run ended after {} cycles of {name}, before cycle {cycle} of --save-state-at",
                self.count
            ));
        }
        Ok(())
    }

    /// A signal request must never turn a diagnostic failure into loss of the
    /// ongoing run. Keep requests pending across `$stop` suspensions.
    fn service_signal(&mut self, simulation: &mut celox::Simulation<B>) {
        if simulation.is_stopped()
            || !self
                .signal
                .as_ref()
                .is_some_and(|signal| signal.take_request())
        {
            return;
        }
        let Some(sequence) = self.signal_sequence.checked_add(1) else {
            let _ = writeln!(
                std::io::stderr().lock(),
                "cannot save SIGUSR1 checkpoint: request sequence exhausted"
            );
            return;
        };
        self.signal_sequence = sequence;
        let path = self.directory.join(format!(
            "signal-{}-{sequence}.checkpoint",
            std::process::id()
        ));
        let result = (|| -> Result<(), String> {
            let state = system_checkpoint::capture(simulation, self)?;
            // Publish only complete files, without overwriting earlier captures.
            let mut temporary = tempfile::NamedTempFile::new_in(&self.directory)
                .map_err(|error| error.to_string())?;
            temporary
                .as_file_mut()
                .write_all(&state)
                .map_err(|error| error.to_string())?;
            temporary
                .as_file_mut()
                .sync_all()
                .map_err(|error| error.to_string())?;
            temporary
                .persist_noclobber(&path)
                .map_err(|error| error.to_string())?;
            Ok(())
        })();
        let _ = match result {
            Ok(()) => writeln!(
                std::io::stderr().lock(),
                "saved SIGUSR1 checkpoint: {} (time {})",
                path.display(),
                simulation.time()
            ),
            Err(error) => writeln!(
                std::io::stderr().lock(),
                "cannot save SIGUSR1 checkpoint {}: {error}; continuing simulation",
                path.display()
            ),
        };
    }

    fn save(&self, simulation: &mut celox::Simulation<B>, name: String) -> Result<(), String> {
        let path = self.directory.join(name);
        let state = simulation
            .save_state()
            .map_err(|error| format!("cannot save {}: {error}", path.display()))?;
        let mut bytes = Vec::new();
        state
            .write_to(&mut bytes)
            .and_then(|()| std::fs::write(&path, bytes))
            .map_err(|error| format!("cannot write {}: {error}", path.display()))
    }
}

/// Resolve `path`, a hierarchical signal name such as `tb.cpu.clk` or
/// `cpu[1].clk`, which may start with the top module's name.
fn resolve_signal_path<B: celox::SimBackend>(
    simulation: &celox::Simulation<B>,
    top: &str,
    path: &str,
) -> Result<celox::SignalRef, String> {
    let mut segments: Vec<&str> = path.split('.').collect();
    if segments.len() > 1 && segments[0] == top {
        segments.remove(0);
    }
    let var = segments.pop().unwrap_or_default();
    let instances = segments
        .iter()
        .map(
            |segment| match segment.strip_suffix(']').and_then(|s| s.split_once('[')) {
                Some((name, index)) => index
                    .parse()
                    .map(|index| (name, index))
                    .map_err(|_| format!("invalid instance index in `{path}`")),
                None => Ok((*segment, 0)),
            },
        )
        .collect::<Result<Vec<_>, _>>()?;
    simulation
        .try_child_signal(&instances, var)
        .map_err(|error| format!("--save-state-on {path}: {error}"))
}

fn drain_sv_output<B: celox::SimBackend>(
    simulation: &mut celox::Simulation<B>,
    output: &mut impl Write,
    failed: &mut bool,
) -> Result<(), String> {
    let mut drained = SvOutput::default();
    drained.write(simulation.drain_runtime_events(), output)?;
    *failed |= drained.failed;
    drained.check(simulation)
}

/// What the runtime events written so far reported.
#[derive(Default)]
struct SvOutput {
    failed: bool,
    fatal: bool,
    stopped: bool,
    missed: u64,
}

impl SvOutput {
    /// Write the messages of `events` to `output`.
    fn write(
        &mut self,
        events: Vec<celox::RuntimeEvent>,
        output: &mut impl Write,
    ) -> Result<(), String> {
        for event in events {
            let (message, newline) = match event {
                celox::RuntimeEvent::Display { message } => (message, true),
                celox::RuntimeEvent::Write { message } => (message, false),
                // Only errors fail the run (IEEE 1800-2023 20.10).
                celox::RuntimeEvent::Report(report) => {
                    match report.severity {
                        celox::Severity::Fatal => self.fatal = true,
                        celox::Severity::Error => self.failed = true,
                        celox::Severity::Warning | celox::Severity::Info => {}
                    }
                    (report.render(), true)
                }
                celox::RuntimeEvent::Finish => continue,
                celox::RuntimeEvent::Stop => {
                    self.stopped = true;
                    continue;
                }
                celox::RuntimeEvent::Missed { count } => {
                    self.missed += count;
                    continue;
                }
            };
            output
                .write_all(&message)
                .and_then(|()| {
                    if newline {
                        output.write_all(b"\n")
                    } else {
                        Ok(())
                    }
                })
                .map_err(|error| format!("failed to write simulation output: {error}"))?;
        }
        output
            .flush()
            .map_err(|error| format!("failed to flush simulation output: {error}"))
    }

    /// The run's error for what the events reported, if any.
    fn check_errors(&self) -> Result<(), String> {
        if self.missed != 0 {
            return Err(format!("{} runtime events were lost", self.missed));
        }
        if self.fatal {
            return Err("SystemVerilog testbench reported $fatal".to_string());
        }
        Ok(())
    }

    fn check<B: celox::SimBackend>(&self, simulation: &celox::Simulation<B>) -> Result<(), String> {
        self.check_errors()?;
        if self.stopped || simulation.is_stopped() {
            return Err(
                "SystemVerilog testbench requested $stop; interactive simulation is unavailable"
                    .to_string(),
            );
        }
        Ok(())
    }
}

/// Run up to `max_steps` steps of `simulation` with its runtime events
/// written to `output` by another thread as they are recorded, until it
/// finishes, nothing is due or a SIGUSR1 request needs a step boundary.
/// Returns the steps run, or `None` when the backend has no ring buffer to
/// drain concurrently.
fn run_sv_slots<B: celox::SimBackend>(
    simulation: &mut celox::Simulation<B>,
    max_steps: u64,
    saves: &mut StateSaves<B>,
    output: &mut (impl Write + Send),
) -> Result<Option<u64>, String> {
    let Some(mut drain) = simulation.runtime_event_drain() else {
        return Ok(None);
    };
    // The simulation waits for this thread instead of overwriting events
    // it has not taken.
    drain.set_backpressure(true);
    #[expect(
        clippy::disallowed_types,
        reason = "cross-thread: the simulation thread sets it when the run ends and the scoped output writer thread polls it"
    )]
    let done = std::sync::atomic::AtomicBool::new(false);
    // A failed write ends the run at the next step boundary.
    #[expect(
        clippy::disallowed_types,
        reason = "cross-thread: the scoped output writer thread sets it on a failed write and the simulation thread polls it to stop"
    )]
    let broken = std::sync::atomic::AtomicBool::new(false);
    let signal = saves.signal.as_ref();
    let (run, drained) = std::thread::scope(|scope| {
        let writer = scope.spawn(|| {
            let mut drained = SvOutput::default();
            let mut written = Ok(());
            loop {
                let finished = done.load(std::sync::atomic::Ordering::Acquire);
                let events = drain.drain();
                let idle = events.is_empty();
                if written.is_ok() {
                    written = drained.write(events, output);
                    if written.is_err() {
                        broken.store(true, std::sync::atomic::Ordering::Release);
                    }
                }
                if finished {
                    break;
                }
                // Sleep until the simulation waits for room, and look for
                // events of long runs now and then.
                if idle {
                    drain.wait(std::time::Duration::from_millis(10));
                }
            }
            drop(drain);
            written.map(|()| drained)
        });
        // A thread that cannot write keeps draining, so that the
        // simulation it paces reaches the interrupt.
        let run = simulation.run_slots(max_steps, || {
            broken.load(std::sync::atomic::Ordering::Acquire)
                || signal.is_some_and(|signal| signal.pending())
        });
        done.store(true, std::sync::atomic::Ordering::Release);
        writer.thread().unpark();
        (run, writer.join())
    });
    let drained = drained.map_err(|_| "the simulation output thread panicked".to_string())??;
    saves.failed |= drained.failed;
    // The events of the end of the run, after those the thread wrote.
    drain_sv_output(simulation, output, &mut saves.failed)?;
    let steps = run.map_err(|error| error.to_string())?;
    drained.check(simulation)?;
    saves.service_signal(simulation);
    Ok(Some(steps))
}

#[derive(Args)]
struct StateArgs {
    #[command(subcommand)]
    command: StateCommand,
}

#[derive(Subcommand)]
enum StateCommand {
    /// Print the saved values of a state file.
    Dump(StateDumpArgs),
    /// Print the objects whose saved values differ between two state files.
    /// Exits with status 1 when they differ.
    Diff(StateDiffArgs),
}

#[derive(Args)]
struct StateDumpArgs {
    file: PathBuf,

    /// Also print combinational objects, which are recomputed on load.
    #[arg(long)]
    comb: bool,
}

#[derive(Args)]
struct StateDiffArgs {
    left: PathBuf,
    right: PathBuf,

    /// Also compare combinational objects. Optimizations may leave their
    /// saved values stale.
    #[arg(long)]
    comb: bool,
}

#[derive(Args)]
struct VpiArgs {
    #[command(subcommand)]
    command: VpiCommand,
}

#[derive(Subcommand)]
enum VpiCommand {
    /// Compile a Veryl or SystemVerilog design into a native simulation executable.
    Build(BuildArgs),
}

#[derive(Args)]
struct BuildArgs {
    #[command(flatten)]
    design: DesignArgs,

    /// Native simulation executable to create.
    #[arg(short, long, default_value = "celox.out")]
    output: PathBuf,

    /// Reuse native compilation artifacts from this trusted local directory
    /// (defaults to `CELOX_BUILD_CACHE_DIR` when set).
    #[arg(long, value_name = "DIR")]
    build_cache_dir: Option<PathBuf>,

    /// Disable the build cache even when `CELOX_BUILD_CACHE_DIR` is set.
    #[arg(long, conflicts_with = "build_cache_dir")]
    no_build_cache: bool,

    /// Maximum total size of `*.cache` files retained in the build cache
    /// directory (e.g. `512M`, `2G`, `0` for unlimited; defaults to
    /// `CELOX_BUILD_CACHE_MAX_SIZE`).
    #[arg(long, value_name = "SIZE", value_parser = runner::parse_build_cache_max_size)]
    build_cache_max_size: Option<u64>,

    /// Target CPU ISA profile for native codegen (`native`, `portable`, or
    /// `x86-64-v3`; defaults to `CELOX_TARGET_CPU` or `native`).
    #[arg(long, value_name = "CPU", value_parser = runner::parse_target_cpu)]
    target_cpu: Option<celox::NativeTargetCpu>,

    /// Apply one or more offline AOT PGO profiles (`--pgo-profile-generate`)
    /// directly during native compilation (repeatable; multiple files are merged).
    #[arg(long, value_name = "FILE")]
    pgo_profile_use: Vec<PathBuf>,

    /// Emit machine-readable `CELOX_BUILD_CACHE` status records.
    #[arg(long)]
    report: bool,
}

#[derive(Parser)]
#[command(
    name = "celox simulation",
    about = "Run an attached Celox design with cocotb"
)]
struct SimulationArgs {
    /// Python module containing cocotb tests (comma-separated for multiple modules).
    #[arg(long, value_name = "MODULE")]
    test_module: Option<String>,

    /// Run only the named cocotb test case.
    #[arg(long, conflicts_with = "test_filter")]
    testcase: Option<String>,

    /// Run cocotb tests whose fully qualified names match this regular expression.
    #[arg(long, conflicts_with = "testcase")]
    test_filter: Option<String>,

    /// Python interpreter whose cocotb installation should be used.
    #[arg(long, value_name = "PATH")]
    python: Option<PathBuf>,

    /// Explicit path to cocotb's Icarus VPI adapter.
    #[arg(long, value_name = "PATH")]
    vpi: Option<PathBuf>,

    /// cocotb xUnit result file.
    #[arg(long, value_name = "PATH")]
    results_file: Option<PathBuf>,
}

struct VpiBuildOptions {
    build_cache_dir: Option<PathBuf>,
    build_cache_max_size: Option<u64>,
    target_cpu: celox::NativeTargetCpu,
    native_pgo: celox::NativePgoMode,
    report: bool,
}

fn build(arguments: BuildArgs) -> Result<(), String> {
    let target_cpu =
        build_cache::effective_target_cpu(arguments.target_cpu).unwrap_or_else(|message| {
            Cli::command()
                .error(clap::error::ErrorKind::InvalidValue, message)
                .exit()
        });
    let build_cache_max_size = build_cache::effective_build_cache_max_size(
        arguments.build_cache_max_size,
    )
    .unwrap_or_else(|message| {
        Cli::command()
            .error(clap::error::ErrorKind::InvalidValue, message)
            .exit()
    });
    let (build_cache_dir, _) = build_cache::effective_build_cache_dir(
        arguments.build_cache_dir.as_deref(),
        arguments.no_build_cache,
    );
    let native_pgo = if !arguments.pgo_profile_use.is_empty() {
        let profile = celox::NativePgoProfile::read_and_merge_paths(&arguments.pgo_profile_use)
            .map_err(|error| format!("failed to load --pgo-profile-use: {error}"))?;
        celox::NativePgoMode::Use(std::sync::Arc::new(profile))
    } else {
        celox::NativePgoMode::Auto
    };
    let vpi_opts = VpiBuildOptions {
        build_cache_dir,
        build_cache_max_size,
        target_cpu,
        native_pgo,
        report: arguments.report,
    };
    let design = resolve_design(arguments.design);
    // An image is loaded without the command line that names the libraries.
    if !design.dpi_libraries.is_empty() {
        Cli::command()
            .error(
                clap::error::ErrorKind::ArgumentConflict,
                "DPI-C libraries are linked by `celox run` only",
            )
            .exit()
    }
    let runtime = env::current_exe()
        .map_err(|error| format!("failed to locate the celox executable: {error}"))?;
    if arguments.output.exists()
        && arguments
            .output
            .canonicalize()
            .is_ok_and(|output| output == runtime)
    {
        return Err("the output path cannot overwrite the running celox executable".to_string());
    }
    if let Some(parent) = arguments
        .output
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
    {
        std::fs::create_dir_all(parent).map_err(|error| {
            format!(
                "failed to create output directory {}: {error}",
                parent.display()
            )
        })?;
    }

    compile_native_design(&design, &vpi_opts)?
        .write_attached_runtime(runtime, &arguments.output)
        .map_err(|error| format!("failed to write {}: {error}", arguments.output.display()))?;
    println!("Created {}", arguments.output.display());
    Ok(())
}

/// The SystemVerilog compilation options of `design`.
fn configure_sv<'a, T>(
    design: &'a Design,
    builder: celox::SimulatorBuilder<'a, T>,
    target_cpu: celox::NativeTargetCpu,
) -> celox::SimulatorBuilder<'a, T> {
    let builder = builder
        .four_state(design.four_state.unwrap_or(false))
        .diagnostic_policy(design.diagnostics.clone())
        .legacy_empty_reductions(design.legacy_empty_reductions)
        .sv_timescale(design.timescale)
        .signal_access(design.signal_access.clone())
        .opt_level(design.opt_level.unwrap_or(celox::OptLevel::O1))
        .target_cpu(target_cpu);
    design.apply_parameters(builder)
}

fn compile_native_design(
    design: &Design,
    vpi_opts: &VpiBuildOptions,
) -> Result<NativeProgramImage, String> {
    if design.has_sv() {
        let is_mixed = design.is_mixed();
        let veryl_sources = if is_mixed {
            design.veryl_sources()?
        } else {
            Vec::new()
        };
        let veryl_metadata = if is_mixed {
            design.veryl_metadata()?
        } else {
            None
        };
        let sv_sources = design.sv_design_sources()?;
        let opt_level = design.opt_level.unwrap_or(celox::OptLevel::O1);
        let cache = if !is_mixed && let Some(cache_dir) = &vpi_opts.build_cache_dir {
            let path_refs: Vec<&Path> = match &sv_sources {
                project::SvDesignSources::Raw(sources) => {
                    sources.iter().map(|(_, p)| p.as_path()).collect()
                }
                project::SvDesignSources::Preprocessed(preprocessed) => preprocessed
                    .observed_files()
                    .iter()
                    .map(|file| file.path.as_path())
                    .collect(),
            };
            let root = build_cache::sv_design_root(design.project_root.as_deref(), &path_refs)
                .map_err(|error| error.to_string())?;
            let key = build_cache::SvBuildCacheKey {
                mode: "vpi-build",
                design,
                root: &root,
                sources: build_cache::SvCacheSources::from_design_sources(&sv_sources),
                opt_level,
                four_state: design.four_state.unwrap_or(false),
                target_cpu: vpi_opts.target_cpu,
                threads: 1,
                always_partition: false,
                native_memory_width: if cfg!(any(
                    feature = "x86_64-codegen",
                    all(target_arch = "x86_64", not(feature = "arm64-codegen"))
                )) {
                    128
                } else {
                    64
                },
                x86_slp: cfg!(any(
                    feature = "x86_64-codegen",
                    all(target_arch = "x86_64", not(feature = "arm64-codegen"))
                )),
                pass_overrides: &[],
                has_waveform: false,
                cdsp: false,
                settle_check: false,
                settle_profile: false,
                activation_profile: false,
                trace_native: false,
                has_dpi: false,
                pgo_mode_key: build_cache::pgo_cache_key(&vpi_opts.native_pgo),
            };
            match build_cache::BuildCache::for_sv(cache_dir, vpi_opts.build_cache_max_size, &key) {
                Ok(cache) => Some(cache),
                Err(error) => {
                    let _ = writeln!(std::io::stderr().lock(), "build cache disabled: {error}");
                    if vpi_opts.report {
                        println!("CELOX_BUILD_CACHE test={} status=bypass", design.top);
                    }
                    None
                }
            }
        } else {
            None
        };
        if let Some(cache) = &cache {
            if let Some(image) = cache.load() {
                if let project::SvDesignSources::Preprocessed(preprocessed) = &sv_sources {
                    design.report_preprocessed_warnings(preprocessed.warnings())?;
                }
                if vpi_opts.report {
                    println!(
                        "CELOX_BUILD_CACHE test={} status=hit path={}",
                        design.top,
                        cache.path().display()
                    );
                }
                return Ok(image);
            }
            if vpi_opts.report {
                println!(
                    "CELOX_BUILD_CACHE test={} status=miss path={}",
                    design.top,
                    cache.path().display()
                );
            }
        }
        let raw_sources;
        let veryl_refs: Vec<(&str, &Path)> = veryl_sources
            .iter()
            .map(|(text, path)| (text.as_str(), path.as_path()))
            .collect();
        let builder = match sv_sources {
            project::SvDesignSources::Raw(sources) => {
                raw_sources = sources;
                let refs: Vec<_> = raw_sources
                    .iter()
                    .map(|(text, path)| (text.as_str(), path.as_path()))
                    .collect();
                if veryl_refs.is_empty() {
                    celox::Simulation::from_sv_sources(refs, &design.top)
                } else {
                    celox::Simulation::from_mixed_sources(veryl_refs, refs, &design.top)
                }
            }
            project::SvDesignSources::Preprocessed(preprocessed) => {
                if veryl_refs.is_empty() {
                    celox::Simulation::from_preprocessed_sv(preprocessed, &design.top)
                } else {
                    celox::Simulation::from_mixed_preprocessed(
                        veryl_refs,
                        preprocessed,
                        &design.top,
                    )
                }
            }
        }
        .tops(design.tops.clone());
        let builder = match veryl_metadata {
            Some(metadata) => builder.with_metadata(metadata),
            None => builder,
        };
        // VPI advances time and dispatches callbacks even for a process-free
        // DUT. Compile its process-capable image directly, rather than first
        // compiling an untimed image and repeating analysis and optimization
        // when that builder discovers a process.
        let simulation = configure_sv(design, builder, vpi_opts.target_cpu)
            .native_pgo_mode(vpi_opts.native_pgo.clone())
            .compile_native()
            .map_err(|error| format!("compilation failed:\n{error}"))?;
        report_warnings(simulation.warnings())?;
        let image = simulation.into_program_image();
        if let Some(cache) = &cache {
            cache.store(&image);
        }
        return Ok(image);
    }
    if design.sources.len() != 1
        || !design.sources[0]
            .extension()
            .is_some_and(|extension| extension == "veryl")
    {
        return Err("pass .sv/.v sources, or one .veryl project entry file".to_string());
    }
    let opt_level = design.opt_level.unwrap_or(celox::OptLevel::O1);
    let pgo_mode_key = build_cache::pgo_cache_key(&vpi_opts.native_pgo);
    let cache = if let Some(cache_dir) = &vpi_opts.build_cache_dir {
        match build_cache::BuildCache::for_veryl_vpi(
            cache_dir,
            vpi_opts.build_cache_max_size,
            &design.sources[0],
            design,
            opt_level,
            vpi_opts.target_cpu,
            &pgo_mode_key,
        ) {
            Ok(cache) => Some(cache),
            Err(error) => {
                let _ = writeln!(std::io::stderr().lock(), "build cache disabled: {error}");
                if vpi_opts.report {
                    println!("CELOX_BUILD_CACHE test={} status=bypass", design.top);
                }
                None
            }
        }
    } else {
        None
    };
    if let Some(cache) = &cache {
        if let Some(image) = cache.load() {
            if vpi_opts.report {
                println!(
                    "CELOX_BUILD_CACHE test={} status=hit path={}",
                    design.top,
                    cache.path().display()
                );
            }
            return Ok(image);
        }
        if vpi_opts.report {
            println!(
                "CELOX_BUILD_CACHE test={} status=miss path={}",
                design.top,
                cache.path().display()
            );
        }
    }
    let (image, warnings) = celox::vpi::driver::compile_native_image_with_pgo(
        &design.sources[0],
        &design.top,
        design.diagnostics.clone(),
        design.legacy_empty_reductions,
        opt_level,
        design.signal_access.clone(),
        &design.parameters,
        design.four_state.unwrap_or(false),
        vpi_opts.target_cpu,
        vpi_opts.native_pgo.clone(),
    )?;
    report_warnings(&warnings)?;
    if let Some(cache) = &cache {
        cache.store(&image);
    }
    Ok(image)
}

fn has_elaboration_diagnostics(warnings: &[celox::CompilationWarning]) -> bool {
    use miette::Diagnostic as _;
    warnings.iter().any(|warning| {
        warning.code().is_some_and(|code| {
            matches!(
                code.to_string().as_str(),
                "elaboration_warning" | "elaboration_info"
            )
        })
    })
}

fn report_warnings(warnings: &[celox::CompilationWarning]) -> Result<(), String> {
    let mut output = std::io::stderr().lock();
    for warning in warnings {
        writeln!(output, "{}", celox::render_diagnostic(warning))
            .map_err(|error| format!("failed to write diagnostics: {error}"))?;
    }
    Ok(())
}

fn environment_path(name: &str) -> Option<PathBuf> {
    env::var_os(name).map(PathBuf::from)
}

fn python_output(python: &Path, arguments: &[&OsStr], purpose: &str) -> Result<String, String> {
    let output = Command::new(python)
        .args(arguments)
        .output()
        .map_err(|error| {
            format!(
                "failed to run Python interpreter `{}` while discovering {purpose}: {error}",
                python.display()
            )
        })?;
    if !output.status.success() {
        let diagnostics = if output.stderr.is_empty() {
            &output.stdout
        } else {
            &output.stderr
        };
        return Err(format!(
            "Python could not discover {purpose}: {}",
            String::from_utf8_lossy(diagnostics).trim()
        ));
    }
    let value = String::from_utf8(output.stdout)
        .map_err(|_| format!("Python returned non-UTF-8 output for {purpose}"))?;
    let value = value.trim();
    if value.is_empty() {
        return Err(format!("Python returned an empty path for {purpose}"));
    }
    Ok(value.to_string())
}

#[derive(Clone, Copy)]
struct PythonDiscovery {
    vpi: bool,
    libpython: bool,
    pygpi_entry_point: bool,
}

#[derive(serde::Deserialize)]
struct PythonConfiguration {
    python: PathBuf,
    vpi: Option<PathBuf>,
    libpython: Option<PathBuf>,
    pygpi_entry_point: Option<String>,
}

fn discover_python_configuration(
    python: &Path,
    request: PythonDiscovery,
) -> Result<PythonConfiguration, String> {
    let flag = |enabled| OsStr::new(if enabled { "1" } else { "0" });
    let output = python_output(
        python,
        &[
            OsStr::new("-c"),
            OsStr::new(include_str!("../vpi/cocotb_config.py")),
            flag(request.vpi),
            flag(request.libpython),
            flag(request.pygpi_entry_point),
        ],
        "cocotb runtime configuration",
    )?;
    let configuration: PythonConfiguration = serde_json::from_str(&output)
        .map_err(|error| format!("Python returned invalid cocotb configuration: {error}"))?;
    if configuration.python.as_os_str().is_empty() {
        return Err("Python returned an empty interpreter path".into());
    }
    Ok(configuration)
}

fn discovered_path(value: Option<PathBuf>, purpose: &str) -> Result<PathBuf, String> {
    value
        .filter(|path| !path.as_os_str().is_empty())
        .ok_or_else(|| format!("Python returned an empty path for {purpose}"))
}

fn gpi_users_value(libpython: &Path, pygpi_entry_point: &str) -> String {
    format!("{};{pygpi_entry_point}", libpython.display())
}

fn loadable_vpi(configured: PathBuf) -> Result<PathBuf, String> {
    if configured.is_file() {
        return Ok(configured);
    }

    // cocotb 2.0 reports Icarus' loadable module without its `.vpl`
    // extension, while later releases report the complete shared-library path.
    for extension in ["vpl", "so", "dylib", "dll"] {
        let candidate = configured.with_extension(extension);
        if candidate.is_file() {
            return Ok(candidate);
        }
    }
    Err(format!(
        "cocotb reported VPI adapter `{}`, but no loadable library exists there",
        configured.display()
    ))
}

fn check_results(python: &Path, results_file: &Path) -> Result<(), String> {
    let output = Command::new(python)
        .args(["-c", r#"
import sys
from xml.etree import ElementTree

cases = list(ElementTree.parse(sys.argv[1]).getroot().iter("testcase"))
executed = [case for case in cases if case.find("skipped") is None]
failed = [case for case in executed if case.find("failure") is not None or case.find("error") is not None]
if not executed:
    sys.exit("no cocotb tests were executed (check the test filter and skip settings)")
if failed:
    names = ", ".join(case.get("name", "<unnamed>") for case in failed[:8])
    sys.exit(f"{len(failed)} cocotb test(s) failed: {names}")
"#])
        .arg(results_file)
        .output()
        .map_err(|error| format!("failed to check cocotb results: {error}"))?;
    if output.status.success() {
        return Ok(());
    }
    let diagnostics = if output.stderr.is_empty() {
        &output.stdout
    } else {
        &output.stderr
    };
    Err(format!(
        "cocotb reported a test failure: {}",
        String::from_utf8_lossy(diagnostics).trim()
    ))
}

fn set_environment(name: &str, value: impl AsRef<OsStr>) {
    // Safety: an attached image takes this single-threaded path before loading
    // cocotb or invoking any foreign runtime code.
    unsafe { env::set_var(name, value) };
}

fn remove_environment(name: &str) {
    // Safety: an attached image takes this single-threaded path before loading
    // cocotb or invoking any foreign runtime code.
    unsafe { env::remove_var(name) };
}

fn remove_stale_results(results_file: &Path) -> Result<(), String> {
    match std::fs::remove_file(results_file) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(format!(
            "failed to remove stale cocotb results {}: {error}",
            results_file.display()
        )),
    }
}

fn run_simulation(image: NativeProgramImage, arguments: SimulationArgs) -> Result<(), String> {
    let test_module = arguments
        .test_module
        .or_else(|| env::var_os("COCOTB_TEST_MODULES").map(|value| value.to_string_lossy().into()))
        .ok_or_else(|| {
            "pass --test-module MODULE or set COCOTB_TEST_MODULES to select a cocotb test"
                .to_string()
        })?;
    let python_command = arguments
        .python
        .or_else(|| environment_path("PYGPI_PYTHON_BIN"))
        .unwrap_or_else(|| PathBuf::from("python3"));
    let configured_vpi = arguments
        .vpi
        .or_else(|| environment_path("CELOX_COCOTB_VPI"));
    let configured_libpython = environment_path("LIBPYTHON_LOC");
    let request = PythonDiscovery {
        vpi: configured_vpi.is_none(),
        libpython: configured_libpython.is_none(),
        pygpi_entry_point: env::var_os("GPI_USERS").is_none(),
    };
    let configuration = discover_python_configuration(&python_command, request)?;
    let python = configuration.python;
    let vpi = match configured_vpi {
        Some(path) => path,
        None => loadable_vpi(discovered_path(configuration.vpi, "cocotb's VPI adapter")?)?,
    };
    let libpython = match configured_libpython {
        Some(path) => path,
        None => discovered_path(configuration.libpython, "libpython")?,
    };
    // Preserve an explicitly configured user chain. Otherwise, match cocotb
    // 2.1's runner and load libpython before the PyGPI entry point.
    let gpi_users = if request.pygpi_entry_point {
        match configuration.pygpi_entry_point {
            Some(entry) if entry.is_empty() => {
                return Err("Python returned an empty PyGPI entry point".into());
            }
            entry => entry.map(|entry| gpi_users_value(&libpython, &entry)),
        }
    } else {
        None
    };
    let results_file = arguments
        .results_file
        .or_else(|| environment_path("COCOTB_RESULTS_FILE"))
        .unwrap_or_else(|| PathBuf::from("results.xml"));
    let top = image
        .reflection()
        .scopes()
        .iter()
        .find(|scope| scope.parent.is_none())
        .map(|scope| scope.full_name.clone())
        .ok_or_else(|| "attached design has no top-level scope".to_string())?;

    // A VPI startup failure can return control without producing a new xUnit
    // file. Invalidate an earlier run so it cannot make this run look successful.
    remove_stale_results(&results_file)?;

    set_environment("PYGPI_PYTHON_BIN", &python);
    set_environment("LIBPYTHON_LOC", libpython);
    if let Some(gpi_users) = gpi_users {
        set_environment("GPI_USERS", gpi_users);
    }
    // Zero-delay inertial deposits are applied after the current callback/
    // domain round. Let cocotb bypass its Python write scheduler and use its
    // C++ clock by default, while retaining an explicit user opt-out.
    if env::var_os("COCOTB_TRUST_INERTIAL_WRITES").is_none() {
        set_environment("COCOTB_TRUST_INERTIAL_WRITES", "1");
    }
    set_environment("COCOTB_TOPLEVEL", top);
    set_environment("COCOTB_TEST_MODULES", test_module);
    set_environment("TOPLEVEL_LANG", "verilog");
    if let Some(testcase) = arguments.testcase {
        remove_environment("COCOTB_TEST_FILTER");
        set_environment("COCOTB_TESTCASE", testcase);
    }
    if let Some(test_filter) = arguments.test_filter {
        remove_environment("COCOTB_TESTCASE");
        set_environment("COCOTB_TEST_FILTER", test_filter);
    }
    set_environment("COCOTB_RESULTS_FILE", &results_file);

    celox::vpi::driver::run_cocotb_image(image, &vpi)?;
    check_results(&python, &results_file)
}

fn read_state_file(path: &Path) -> Result<StateFile, String> {
    let file = std::fs::File::open(path)
        .map_err(|error| format!("failed to open {}: {error}", path.display()))?;
    StateFile::read_from(std::io::BufReader::new(file))
        .map_err(|error| format!("failed to read {}: {error}", path.display()))
}

fn format_object(object: &StateObject) -> String {
    format_state_value(&object.value, object.mask.as_deref(), object.width)
}

fn dump_state(file: &StateFile, comb: bool, out: &mut impl Write) -> std::io::Result<()> {
    writeln!(
        out,
        "four-state: {}",
        if file.four_state { "yes" } else { "no" }
    )?;
    if let Some(schedule) = &file.schedule {
        writeln!(out, "time: {}", schedule.time)?;
        for (event, period) in &schedule.clocks {
            writeln!(out, "clock {event} period {period}")?;
        }
        let mut events: Vec<_> = schedule.events.iter().collect();
        events.sort_by(|a, b| (a.time, &a.event).cmp(&(b.time, &b.event)));
        for event in events {
            writeln!(
                out,
                "event at {}: {} <= {} ({})",
                event.time, event.signal, event.value, event.event
            )?;
        }
    }
    for object in &file.objects {
        if object.role == StateRole::Comb && !comb {
            continue;
        }
        let role = match object.role {
            StateRole::State => "state",
            StateRole::Comb => "comb ",
        };
        writeln!(
            out,
            "{role} {}[{}] = {}",
            object.path,
            object.width,
            format_object(object)
        )?;
    }
    Ok(())
}

/// Print the differences and report whether there were any.
fn diff_state(
    left: &StateFile,
    right: &StateFile,
    comb: bool,
    out: &mut impl Write,
) -> std::io::Result<bool> {
    let differences = left.diff(right, comb);
    for difference in &differences {
        match difference {
            StateDifference::Changed { path, left, right } => writeln!(
                out,
                "~ {path}: {} -> {}",
                format_object(left),
                format_object(right)
            )?,
            StateDifference::OnlyLeft(object) => {
                writeln!(out, "- {} = {}", object.path, format_object(object))?
            }
            StateDifference::OnlyRight(object) => {
                writeln!(out, "+ {} = {}", object.path, format_object(object))?
            }
        }
    }
    Ok(!differences.is_empty())
}

fn run_state(arguments: StateArgs) -> Result<ExitCode, String> {
    let mut out = std::io::stdout().lock();
    let io_error = |error: std::io::Error| format!("failed to write output: {error}");
    match arguments.command {
        StateCommand::Dump(arguments) => {
            let file = read_state_file(&arguments.file)?;
            dump_state(&file, arguments.comb, &mut out).map_err(io_error)?;
            Ok(ExitCode::SUCCESS)
        }
        StateCommand::Diff(arguments) => {
            let left = read_state_file(&arguments.left)?;
            let right = read_state_file(&arguments.right)?;
            let differ = diff_state(&left, &right, arguments.comb, &mut out).map_err(io_error)?;
            Ok(if differ {
                ExitCode::from(1)
            } else {
                ExitCode::SUCCESS
            })
        }
    }
}

fn run() -> Result<ExitCode, String> {
    match NativeProgramImage::discover_in_current_executable()
        .map_err(|error| format!("failed to inspect the celox executable: {error}"))?
    {
        Some(attached) => {
            run_simulation(attached.image, SimulationArgs::parse()).map(|()| ExitCode::SUCCESS)
        }
        None => match cli_from_matches(Cli::command().get_matches())
            .unwrap_or_else(|error| error.exit())
            .command
        {
            CliCommand::Run(arguments) => run_testbench(arguments).map(|()| ExitCode::SUCCESS),
            CliCommand::Vpi(arguments) => match arguments.command {
                VpiCommand::Build(arguments) => build(arguments).map(|()| ExitCode::SUCCESS),
            },
            CliCommand::State(arguments) => run_state(arguments),
            CliCommand::Coverage(arguments) => coverage::run_coverage(arguments),
        },
    }
}

fn main() -> ExitCode {
    if let Ok(filter) = tracing_subscriber::EnvFilter::try_from_default_env() {
        tracing_subscriber::fmt()
            .with_env_filter(filter)
            .with_writer(std::io::stderr)
            .with_ansi(false)
            .init();
    }
    match run() {
        Ok(code) => code,
        Err(error) => {
            let _ = writeln!(std::io::stderr(), "celox: {error}");
            ExitCode::FAILURE
        }
    }
}

fn report_sv_hotspots(_simulation: &celox::Simulation<celox::TieredBackend>, _test: &str) {
    #[cfg(any(
        all(target_arch = "x86_64", not(feature = "arm64-codegen")),
        all(target_arch = "aarch64", not(feature = "x86_64-codegen"))
    ))]
    if let Some(stats) = _simulation.hotspot_stats() {
        runner::print_hotspot_stats(_test, &stats);
    }
    #[cfg(hotspot_jit)]
    {
        let (status, error) = _simulation.native_run_status();
        let (after, compile, transfer) = _simulation.native_run_timing().unwrap_or_default();
        println!(
            "CELOX_SCHEDULER_JIT test={} status={status:?} after_slots={after} compile_ns={} transfer_ns={} reason_json={}",
            _test,
            compile.as_nanos(),
            transfer.as_nanos(),
            serde_json::to_string(&error.map(ToString::to_string)).expect("serializable reason"),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn run_defaults_to_o2_for_both_languages_and_allows_overrides() {
        let temporary = tempfile::tempdir().unwrap();
        for project_level in [None, Some("O0"), Some("O1"), Some("O2")] {
            let project = temporary.path().join("celox.toml");
            if let Some(level) = project_level {
                std::fs::write(&project, format!("opt_level = '{level}'\n")).unwrap();
            }
            for source in ["top.sv", "top.v", "top.veryl"] {
                for extra in [
                    vec![],
                    vec!["-O", "O0"],
                    vec!["-O", "O1"],
                    vec!["--opt-level", "O2"],
                ] {
                    let mut argv = vec!["celox", "run", source, "--top", "Top"];
                    if project_level.is_some() {
                        argv.extend(["--project", project.to_str().unwrap()]);
                    }
                    argv.extend(extra.iter().copied());
                    let cli = Cli::try_parse_from(argv).unwrap();
                    let CliCommand::Run(arguments) = cli.command else {
                        panic!("expected the run command");
                    };
                    let expected =
                        parse_opt_level(extra.last().copied().or(project_level).unwrap_or("O2"))
                            .unwrap();
                    assert_eq!(
                        resolve_run_config(arguments).opt_level,
                        expected,
                        "{source}: {project_level:?} {extra:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn interleaved_plusargs_preserve_both_input_orders() {
        let temporary = tempfile::tempdir().unwrap();
        let list = temporary.path().join("sources.f");
        std::fs::write(&list, "middle.sv\n").unwrap();
        let matches = Cli::command()
            .try_get_matches_from([
                "celox",
                "run",
                "+first",
                "first.sv",
                "--plusarg",
                "+second",
                "-f",
                list.to_str().unwrap(),
                "+third",
                "last.sv",
                "--top",
                "Top",
            ])
            .unwrap();
        let CliCommand::Run(args) = cli_from_matches(matches).unwrap().command else {
            panic!("expected run");
        };
        assert_eq!(args.plusargs, ["+first", "+second", "+third"]);
        assert_eq!(
            args.design.resolve().unwrap().sources,
            [
                PathBuf::from("first.sv"),
                temporary.path().join("middle.sv"),
                PathBuf::from("last.sv")
            ]
        );
    }

    #[test]
    fn source_and_filelist_arguments_keep_their_command_line_order() {
        let temporary = tempfile::tempdir().unwrap();
        let list = temporary.path().join("sources.f");
        std::fs::write(&list, "middle.sv\n").unwrap();
        for command in [vec!["celox", "run"], vec!["celox", "vpi", "build"]] {
            let matches = Cli::command()
                .try_get_matches_from(command.into_iter().chain([
                    "first.sv",
                    "-f",
                    list.to_str().unwrap(),
                    "last.sv",
                    "--top",
                    "Top",
                ]))
                .unwrap();
            let cli = cli_from_matches(matches).unwrap();
            let design = match cli.command {
                CliCommand::Run(args) => args.design.resolve().unwrap(),
                CliCommand::Vpi(VpiArgs {
                    command: VpiCommand::Build(args),
                }) => args.design.resolve().unwrap(),
                _ => panic!("expected a compilation command"),
            };
            assert_eq!(
                design.sources,
                [
                    PathBuf::from("first.sv"),
                    temporary.path().join("middle.sv"),
                    PathBuf::from("last.sv")
                ]
            );
        }
    }

    #[test]
    fn short_runs_preserve_output_when_the_background_writer_starts() {
        let source = r#"`timescale 1ns/1ns
            module Top;
                int i = 0;
                initial begin
                    repeat (20) begin
                        #1; i = i + 1; $display("%0d", i);
                    end
                    $finish;
                end
            endmodule"#;
        let make =
            || celox::Simulation::from_sv_sources(vec![(source, Path::new("top.sv"))], "Top");
        fn check<B: celox::SimBackend>(
            mut simulation: celox::Simulation<B>,
            backend: runner::Backend,
        ) {
            let mut output = Vec::new();
            simulate_sv(
                &mut simulation,
                24,
                StateSaves::default(),
                &mut output,
                false,
                backend,
            )
            .unwrap();
            let expected: Vec<_> = (1..=20).map(|i| i.to_string()).collect();
            assert_eq!(
                String::from_utf8(output).unwrap(),
                expected.join("\n") + "\n"
            );
        }
        check(
            make().build_interpreter().unwrap(),
            runner::Backend::Interpreter,
        );
        check(make().build_tiered().unwrap(), runner::Backend::Tiered);
    }

    #[test]
    fn sv_scheduler_limit_fails_and_preserves_scheduled_output() {
        let source = "module Top(input bit clk); always @(posedge clk) $display(\"tick\"); final $display(\"finalized\"); endmodule";
        let mut simulation =
            celox::Simulation::from_sv_sources(vec![(source, Path::new("top.sv"))], "Top")
                .build()
                .unwrap();
        simulation.add_clock("clk", 2, 1);
        let mut output = Vec::new();
        let error = simulate_sv(
            &mut simulation,
            3,
            StateSaves::default(),
            &mut output,
            false,
            runner::Backend::Native,
        )
        .unwrap_err();
        assert!(error.contains("exceeded --max-steps 3"));
        let output = String::from_utf8(output).unwrap();
        assert!(output.contains("tick"));
        assert!(!output.contains("finalized"));
    }

    #[test]
    fn sv_batch_runs_final_output_on_quiescence_and_finish() {
        for ending in ["", "$finish;"] {
            let source = format!(
                "module Top; int value; initial begin value=42; {ending} end final $display(\"final=%0d\", value); endmodule"
            );
            let mut simulation = celox::Simulation::from_sv_sources(
                vec![(source.as_str(), Path::new("top.sv"))],
                "Top",
            )
            .build()
            .unwrap();
            let mut output = Vec::new();
            simulate_sv(
                &mut simulation,
                10,
                StateSaves::default(),
                &mut output,
                false,
                runner::Backend::Native,
            )
            .unwrap();
            assert_eq!(String::from_utf8(output).unwrap(), "final=42\n");
        }
    }

    /// Output that fails to write ends a run that would go on forever.
    #[test]
    fn sv_runs_end_when_output_fails() {
        struct Closed;
        impl Write for Closed {
            fn write(&mut self, _: &[u8]) -> std::io::Result<usize> {
                Err(std::io::ErrorKind::BrokenPipe.into())
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }
        let source = "`timescale 1ns/1ns\nmodule Top; bit clk; always #1 clk = ~clk; initial forever @(posedge clk) $display(\"tick\"); endmodule";
        let mut simulation =
            celox::Simulation::from_sv_sources(vec![(source, Path::new("top.sv"))], "Top")
                .build()
                .unwrap();
        let error = simulate_sv(
            &mut simulation,
            u64::MAX,
            StateSaves::default(),
            &mut Closed,
            false,
            runner::Backend::Native,
        )
        .unwrap_err();
        assert!(
            error.contains("failed to write simulation output"),
            "{error}"
        );
    }

    /// Only `$error` and `$fatal` fail a run; every report is printed with
    /// its severity and location (IEEE 1800-2023 20.10).
    #[test]
    fn sv_reports_fail_the_run_only_from_errors() {
        let run = |task: &str| {
            let source = format!("module Top; initial {task}(\"note\"); endmodule");
            let mut simulation = celox::Simulation::from_sv_sources(
                vec![(source.as_str(), Path::new("top.sv"))],
                "Top",
            )
            .build()
            .unwrap();
            let mut output = Vec::new();
            let result = simulate_sv(
                &mut simulation,
                10,
                StateSaves::default(),
                &mut output,
                false,
                runner::Backend::Native,
            );
            (result, String::from_utf8(output).unwrap())
        };
        let (result, output) = run("$info");
        assert!(result.is_ok());
        assert!(output.starts_with("Info: top.sv:1: note"), "{output}");
        let (result, output) = run("$warning");
        assert!(result.is_ok());
        assert!(output.starts_with("Warning: top.sv:1: note"), "{output}");
        let (result, output) = run("$error");
        assert!(result.is_err());
        assert!(output.starts_with("Error: top.sv:1: note"), "{output}");
    }

    fn state_file(count: u8, stale: u8) -> StateFile {
        let object = |path: &str, role, value: u8, mask: u8| StateObject {
            path: path.into(),
            width: 8,
            role,
            is_4state: true,
            value: vec![value],
            mask: Some(vec![mask]),
        };
        StateFile {
            four_state: true,
            objects: vec![
                object("count", StateRole::State, count, 0),
                object("flags", StateRole::State, 0x30, 0x0f),
                object("next", StateRole::Comb, stale, 0),
            ],
            schedule: None,
            strings: Vec::new(),
            next_object: None,
        }
    }

    #[test]
    fn state_dump_hides_combinational_objects_by_default() {
        let mut out = Vec::new();
        dump_state(&state_file(5, 6), false, &mut out).unwrap();
        assert_eq!(
            String::from_utf8(out).unwrap(),
            "four-state: yes\nstate count[8] = 05\nstate flags[8] = 3x\n"
        );
        let mut out = Vec::new();
        dump_state(&state_file(5, 6), true, &mut out).unwrap();
        assert!(
            String::from_utf8(out)
                .unwrap()
                .ends_with("comb  next[8] = 06\n")
        );
    }

    #[test]
    fn state_diff_reports_changed_state() {
        let mut out = Vec::new();
        assert!(!diff_state(&state_file(5, 6), &state_file(5, 9), false, &mut out).unwrap());
        assert!(out.is_empty());
        assert!(diff_state(&state_file(5, 6), &state_file(7, 6), false, &mut out).unwrap());
        assert_eq!(String::from_utf8(out).unwrap(), "~ count: 05 -> 07\n");
    }

    #[test]
    fn state_subcommands_parse() {
        let cli = Cli::try_parse_from(["celox", "state", "diff", "a.state", "b.state", "--comb"])
            .expect("valid state diff command");
        let CliCommand::State(StateArgs {
            command: StateCommand::Diff(arguments),
        }) = cli.command
        else {
            panic!("expected the state diff command");
        };
        assert!(arguments.comb);
        assert_eq!(arguments.right, Path::new("b.state"));
    }

    #[test]
    fn vpi_build_arguments_have_a_default_output() {
        let cli = Cli::try_parse_from(["celox", "vpi", "build", "top.veryl", "--top", "Top"])
            .expect("valid VPI build command");
        let CliCommand::Vpi(arguments) = cli.command else {
            panic!("expected the vpi command");
        };
        let VpiCommand::Build(arguments) = arguments.command;
        assert_eq!(arguments.output, Path::new("celox.out"));
    }

    #[test]
    fn simulation_arguments_accept_the_cocotb_entry_points() {
        let arguments = SimulationArgs::try_parse_from([
            "sim",
            "--test-module",
            "test_counter",
            "--python",
            "/usr/bin/python3",
            "--results-file",
            "build/results.xml",
        ])
        .expect("valid simulation command");
        assert_eq!(arguments.test_module.as_deref(), Some("test_counter"));
        assert_eq!(
            arguments.python.as_deref(),
            Some(Path::new("/usr/bin/python3"))
        );
        assert_eq!(
            arguments.results_file.as_deref(),
            Some(Path::new("build/results.xml"))
        );
    }

    #[test]
    fn stale_results_are_removed_before_a_run() {
        let temporary = tempfile::tempdir().unwrap();
        let results = temporary.path().join("results.xml");
        std::fs::write(&results, "stale passing results").unwrap();

        remove_stale_results(&results).unwrap();
        assert!(!results.exists());
        remove_stale_results(&results).unwrap();
    }

    #[test]
    fn gpi_users_loads_libpython_before_pygpi() {
        let value = gpi_users_value(
            Path::new("/opt/python/lib/libpython3.14.so"),
            "/opt/python/lib/python3.14/site-packages/cocotb/libs/libpygpi.so:pygpi_entry_point",
        );

        assert_eq!(
            value,
            "/opt/python/lib/libpython3.14.so;/opt/python/lib/python3.14/site-packages/cocotb/libs/libpygpi.so:pygpi_entry_point"
        );
    }
}
