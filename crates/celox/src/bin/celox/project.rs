//! Project and file-list resolution shared by `run` and `vpi build`.

use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
};

use clap::Args;
use serde::Deserialize;

#[path = "sv_files.rs"]
mod sv_files;

#[derive(Args, Default)]
pub(super) struct DesignArgs {
    /// Ordered SV sources, or one Veryl project entry file. For `run`, an
    /// argument starting with `+` is a plusarg instead.
    pub sources: Vec<PathBuf>,
    /// Select a Veryl source relative to --project (repeatable).
    #[arg(long = "source-file")]
    source_files: Vec<PathBuf>,
    /// Override a compilation diagnostic: CODE=allow|warn|error (repeatable).
    #[arg(long = "diagnostic", value_name = "CODE=LEVEL")]
    diagnostics: Vec<String>,
    /// Default SV UNIT/PRECISION and global scheduler resolution, e.g. 1ns/1fs.
    #[arg(long, value_name = "UNIT/PRECISION")]
    timescale: Option<String>,
    /// Use two-state simulation, resolving X/Z to zero.
    #[arg(long, conflicts_with = "four_state")]
    two_state: bool,
    /// Use four-state simulation, overriding the project (default: two-state).
    #[arg(long)]
    four_state: bool,
    /// Optimization level: O0, O1, O2 (default: project setting or O2 for run, O1 for vpi build).
    #[arg(short = 'O', long, value_parser = super::parse_opt_level)]
    opt_level: Option<celox::OptLevel>,
    /// Preserve a hierarchical signal for observation (repeatable; replaces project list).
    #[arg(
        long = "live-signal",
        value_name = "PATH",
        conflicts_with = "no_live_signals"
    )]
    live_signals: Vec<String>,
    /// Permit force/release on a packed SV signal (repeatable; replaces project list).
    #[arg(
        long = "force-signal",
        value_name = "PATH",
        conflicts_with = "no_force_signals"
    )]
    force_signals: Vec<String>,
    /// Clear the project's live_signals list.
    #[arg(long)]
    no_live_signals: bool,
    /// Clear the project's force_signals list.
    #[arg(long)]
    no_force_signals: bool,
    /// celox.toml manifest, Veryl.toml, or Veryl project directory.
    #[arg(long, value_name = "FILE")]
    project: Option<PathBuf>,
    /// Named target in celox.toml.
    #[arg(long, value_name = "NAME")]
    target: Option<String>,
    /// Ordered SV file list; relative entries resolve from the list's directory.
    #[arg(short = 'f', long = "filelist", value_name = "FILE")]
    filelists: Vec<PathBuf>,
    /// Treat ordered SV files as one compilation unit (default; overrides project).
    #[arg(long, conflicts_with = "separate_units")]
    single_unit: bool,
    /// Require UTF-8 even in SV comments (legacy comment bytes are accepted by default).
    #[arg(long)]
    strict_source_encoding: bool,
    /// Promote recoverable diagnostics (inferred latches and other
    /// compatibility fallbacks) from warnings to errors.
    #[arg(long)]
    strict: bool,
    /// Compatibility: return zero for all empty SV array reductions
    /// instead of each operator's identity.
    #[arg(long)]
    legacy_empty_reductions: bool,
    /// Compatibility: treat a variable written by several `always @*`
    /// blocks as a temporary of each block.
    #[arg(long)]
    shared_always_temporary: bool,
    /// Treat each SV file as a separate compilation unit, isolating source macros.
    #[arg(long)]
    separate_units: bool,
    /// SystemVerilog include search directory (repeatable).
    #[arg(short = 'I', long = "include-dir", value_name = "DIR")]
    include_dirs: Vec<PathBuf>,
    /// SystemVerilog macro, NAME or NAME=VALUE (repeatable; last value wins).
    #[arg(short = 'D', long = "define", value_name = "NAME[=VALUE]")]
    defines: Vec<String>,
    /// Shared library that provides the C functions of DPI-C imports
    /// (repeatable; searched in order, after the project's `dpi_libs`).
    #[arg(long = "dpi-lib", value_name = "PATH")]
    dpi_libs: Vec<PathBuf>,
    /// Override a top parameter with an integer or SV literal (repeatable; last value wins).
    #[arg(
        short = 'G',
        long = "parameter",
        visible_alias = "param",
        value_name = "NAME=VALUE"
    )]
    parameters: Vec<String>,
    /// Top-level module or SystemVerilog configuration (e.g. Run:config),
    /// overriding the selected project's top. When omitted, Celox infers the
    /// sole uninstantiated top-level module if unambiguous.
    /// Repeat for several top-level modules, each an instance of its own name
    /// (IEEE 1800-2023 23.3.1, 33.5.4).
    #[arg(long)]
    top: Vec<String>,
    #[arg(skip)]
    input_order: Vec<Input>,
}

enum Input {
    Source(usize),
    Filelist(usize),
}

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Manifest {
    // Existing NAPI project settings can share this manifest. Their consumers
    // remain in celox-napi; keep these types aligned with CeloxConfig there.
    #[serde(rename = "exclude")]
    _exclude: Vec<String>,
    #[serde(rename = "test")]
    _test: VerylTestConfig,
    #[serde(rename = "simulation")]
    _simulation: VerylSimulationConfig,
    diagnostics: celox::DiagnosticPolicy,
    #[serde(default)]
    compatibility: Compatibility,
    sources: Vec<PathBuf>,
    filelists: Vec<PathBuf>,
    include_dirs: Vec<PathBuf>,
    defines: BTreeMap<String, String>,
    dpi_libs: Vec<PathBuf>,
    single_unit: Option<bool>,
    strict_source_encoding: Option<bool>,
    strict: Option<bool>,
    parameters: BTreeMap<String, ParameterValue>,
    top: Option<String>,
    opt_level: Option<String>,
    four_state: Option<bool>,
    timescale: Option<String>,
    live_signals: Option<Vec<String>>,
    force_signals: Option<Vec<String>>,
    max_steps: Option<u64>,
    default_target: Option<String>,
    targets: BTreeMap<String, Target>,
}

/// Behavior-changing compatibility opt-ins of a celox.toml.
/// An unset field inherits the enclosing scope's value.
#[derive(Default, Deserialize, Clone, Copy)]
#[serde(default, deny_unknown_fields)]
struct Compatibility {
    legacy_empty_reductions: Option<bool>,
    shared_always_temporary: Option<bool>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct VerylTestConfig {
    #[serde(rename = "sources")]
    _sources: Vec<String>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct VerylSimulationConfig {
    #[serde(rename = "max_steps")]
    _max_steps: Option<u32>,
}

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Target {
    diagnostics: celox::DiagnosticPolicy,
    #[serde(default)]
    compatibility: Compatibility,
    sources: Vec<PathBuf>,
    filelists: Vec<PathBuf>,
    include_dirs: Vec<PathBuf>,
    defines: BTreeMap<String, String>,
    dpi_libs: Vec<PathBuf>,
    single_unit: Option<bool>,
    strict_source_encoding: Option<bool>,
    strict: Option<bool>,
    parameters: BTreeMap<String, ParameterValue>,
    top: Option<String>,
    opt_level: Option<String>,
    four_state: Option<bool>,
    timescale: Option<String>,
    live_signals: Option<Vec<String>>,
    force_signals: Option<Vec<String>>,
    max_steps: Option<u64>,
}

#[derive(Default)]
pub(super) struct Design {
    pub project_root: Option<PathBuf>,
    pub manifest_dir: Option<PathBuf>,
    pub diagnostics: celox::DiagnosticPolicy,
    /// Compatibility: zero results for empty SV array reductions.
    pub legacy_empty_reductions: bool,
    /// Compatibility: shared `always @*` variables as per-block temporaries.
    pub shared_always_temporary: bool,
    pub sources: Vec<PathBuf>,
    /// The project manifest and the file lists that resolving the design
    /// read, given or discovered, nested ones included.
    pub read_files: Vec<PathBuf>,
    pub include_dirs: Vec<PathBuf>,
    pub defines: BTreeMap<String, String>,
    /// The shared libraries of DPI-C imports, in search order.
    pub dpi_libraries: Vec<PathBuf>,
    single_unit: Option<bool>,
    strict_source_encoding: Option<bool>,
    pub parameters: BTreeMap<String, u64>,
    sv_parameters: BTreeMap<String, String>,
    pub top: String,
    /// Every top-level module when `--top` names several; empty otherwise.
    pub tops: Vec<String>,
    pub opt_level: Option<celox::OptLevel>,
    pub four_state: Option<bool>,
    pub timescale: Option<celox::SvTimescale>,
    pub signal_access: celox::SignalAccessOptions,
    pub max_steps: Option<u64>,
}

impl Design {
    /// The top that hierarchical signal names may start with, which they
    /// leave out; none when several tops each begin their names.
    pub fn signal_root(&self) -> &str {
        if self.tops.is_empty() { &self.top } else { "" }
    }
}

impl DesignArgs {
    /// Take the positional arguments starting with `+` out of the sources,
    /// with their command-line positions.
    pub fn take_plusargs(&mut self, positions: &mut Vec<usize>) -> Vec<(usize, String)> {
        let mut plusargs = Vec::new();
        let mut kept = 0;
        let mut index = 0;
        self.sources.retain(|source| {
            let position = positions[index];
            index += 1;
            if let Some(argument) = source.to_str().filter(|arg| arg.starts_with('+')) {
                plusargs.push((position, argument.to_owned()));
                false
            } else {
                positions[kept] = position;
                kept += 1;
                true
            }
        });
        positions.truncate(kept);
        plusargs
    }

    pub fn capture_input_order(&mut self, sources: Vec<usize>, filelists: Vec<usize>) {
        if filelists.is_empty() || sources.is_empty() {
            return;
        }
        let sources = sources
            .into_iter()
            .enumerate()
            .map(|(i, pos)| (pos, Input::Source(i)));
        let filelists = filelists
            .into_iter()
            .enumerate()
            .map(|(i, pos)| (pos, Input::Filelist(i)));
        let mut inputs: Vec<_> = sources.chain(filelists).collect();
        inputs.sort_by_key(|(position, _)| *position);
        self.input_order = inputs.into_iter().map(|(_, input)| input).collect();
    }

    pub fn resolve(self) -> Result<Design, String> {
        self.resolve_with_mode(false, false)
    }

    pub fn resolve_for_run(self, image_input: bool) -> Result<Design, String> {
        self.resolve_with_mode(true, image_input)
    }

    fn resolve_with_mode(self, is_run: bool, image_input: bool) -> Result<Design, String> {
        let manifest_path = match self.project {
            Some(path) => Some(path),
            None if self.target.is_some()
                || (self.sources.is_empty()
                    && self.source_files.is_empty()
                    && self.filelists.is_empty()) =>
            {
                let cwd = std::env::current_dir()
                    .map_err(|error| format!("failed to locate current directory: {error}"))?;
                cwd.ancestors()
                    .map(|path| path.join("celox.toml"))
                    .find(|path| path.is_file())
            }
            None => None,
        };
        if self.target.is_some() && manifest_path.is_none() {
            return Err(
                "--target requires --project FILE or a discoverable celox.toml".to_string(),
            );
        }
        let mut design = Design::default();
        let mut manifest_source_root = None;
        if let Some(path) = manifest_path {
            if path.is_dir()
                || path.file_name().is_some_and(|name| name == "Veryl.toml")
                || (image_input && !path.exists())
            {
                if self.target.is_some() {
                    return Err("--target requires a celox.toml manifest".into());
                }
                let root = if path.file_name().is_some_and(|name| name == "Veryl.toml") {
                    path.parent().unwrap_or(Path::new(".")).to_path_buf()
                } else {
                    path.clone()
                };
                design.project_root = Some(root.clone());
                if !image_input && self.source_files.is_empty() && self.sources.is_empty() {
                    let manifest =
                        veryl_metadata::Metadata::search_from(&path).map_err(|e| e.to_string())?;
                    design.read_files.push(manifest.clone());
                    let mut metadata =
                        veryl_metadata::Metadata::load(&manifest).map_err(|e| e.to_string())?;
                    design.sources = metadata
                        .paths::<&Path>(&[], false, false)
                        .map_err(|e| e.to_string())?
                        .into_iter()
                        .filter(|path| !path.example)
                        .map(|path| path.src)
                        .collect();
                }
            } else {
                let path = path.canonicalize().map_err(|error| {
                    format!("failed to open project {}: {error}", path.display())
                })?;
                let text = std::fs::read_to_string(&path).map_err(|error| {
                    format!("failed to read project {}: {error}", path.display())
                })?;
                design.read_files.push(path.clone());
                let config: Manifest = toml::from_str(&text)
                    .map_err(|error| format!("invalid project {}: {error}", path.display()))?;
                let base = path.parent().expect("canonical project has a parent");
                manifest_source_root = Some(base.to_path_buf());
                design.manifest_dir = Some(base.to_path_buf());
                let target_name = self.target.as_ref().or(config.default_target.as_ref());
                let selected = match target_name {
                    Some(name) => Some(config.targets.get(name).ok_or_else(|| {
                        format!(
                            "unknown target `{name}` in {}; available targets: {}",
                            path.display(),
                            config
                                .targets
                                .keys()
                                .cloned()
                                .collect::<Vec<_>>()
                                .join(", ")
                        )
                    })?),
                    None if config.top.is_some() || config.targets.is_empty() => None,
                    None if config.targets.len() == 1 => config.targets.values().next(),
                    None => {
                        return Err(format!(
                            "select --target NAME; available targets: {}",
                            config
                                .targets
                                .keys()
                                .cloned()
                                .collect::<Vec<_>>()
                                .join(", ")
                        ));
                    }
                };
                design.extend(
                    base,
                    &config.sources,
                    &config.filelists,
                    &config.include_dirs,
                    &config.defines,
                )?;
                design.extend_dpi_libraries(base, &config.dpi_libs);
                design.extend_parameters(&config.parameters)?;
                design.diagnostics = config.diagnostics.clone();
                if let Some(strict) = config.strict {
                    design.diagnostics.strict = strict;
                }
                design.legacy_empty_reductions = config
                    .compatibility
                    .legacy_empty_reductions
                    .unwrap_or(false);
                design.shared_always_temporary = config
                    .compatibility
                    .shared_always_temporary
                    .unwrap_or(false);
                design.top = config.top.clone().unwrap_or_default();
                let mut opt_level = config.opt_level.as_deref();
                let mut timescale = config.timescale.as_deref();
                design.signal_access.live_signals = config.live_signals.clone().unwrap_or_default();
                design.signal_access.force_signals =
                    config.force_signals.clone().unwrap_or_default();
                design.max_steps = config.max_steps;
                design.four_state = config.four_state;
                design.single_unit = config.single_unit;
                design.strict_source_encoding = config.strict_source_encoding;
                if let Some(target) = selected {
                    design.extend_parameters(&target.parameters)?;
                    design.diagnostics.merge(&target.diagnostics);
                    if let Some(strict) = target.strict {
                        design.diagnostics.strict = strict;
                    }
                    if let Some(value) = target.compatibility.legacy_empty_reductions {
                        design.legacy_empty_reductions = value;
                    }
                    if let Some(value) = target.compatibility.shared_always_temporary {
                        design.shared_always_temporary = value;
                    }
                    design.extend(
                        base,
                        &target.sources,
                        &target.filelists,
                        &target.include_dirs,
                        &target.defines,
                    )?;
                    design.extend_dpi_libraries(base, &target.dpi_libs);
                    if let Some(top) = &target.top {
                        design.top.clone_from(top);
                    }
                    opt_level = target.opt_level.as_deref().or(opt_level);
                    timescale = target.timescale.as_deref().or(timescale);
                    if let Some(paths) = &target.live_signals {
                        design.signal_access.live_signals.clone_from(paths);
                    }
                    if let Some(paths) = &target.force_signals {
                        design.signal_access.force_signals.clone_from(paths);
                    }
                    design.max_steps = target.max_steps.or(design.max_steps);
                    design.four_state = target.four_state.or(design.four_state);
                    design.single_unit = target.single_unit.or(design.single_unit);
                    design.strict_source_encoding = target
                        .strict_source_encoding
                        .or(design.strict_source_encoding);
                }
                design.timescale = timescale.map(str::parse).transpose()?;
                design.opt_level = opt_level
                    .map(|value| {
                        celox::OptLevel::parse(value).ok_or_else(|| {
                            format!("invalid opt_level `{value}`: expected O0, O1, or O2")
                        })
                    })
                    .transpose()?;
                if design.max_steps == Some(0) {
                    return Err("max_steps must be positive".to_string());
                }
            }
        }
        design.sources.extend(self.source_files.iter().map(|path| {
            if path.is_absolute() {
                path.clone()
            } else {
                design
                    .project_root
                    .as_deref()
                    .or(manifest_source_root.as_deref())
                    .unwrap_or(Path::new("."))
                    .join(path)
            }
        }));
        design.opt_level = self.opt_level.or(design.opt_level);
        if let Some(timescale) = self.timescale {
            design.timescale = Some(timescale.parse()?);
        }
        if self.strict_source_encoding {
            design.strict_source_encoding = Some(true);
        }
        if self.strict {
            design.diagnostics.strict = true;
        }
        if self.legacy_empty_reductions {
            design.legacy_empty_reductions = true;
        }
        if self.shared_always_temporary {
            design.shared_always_temporary = true;
        }
        if self.single_unit {
            design.single_unit = Some(true);
        }
        if self.separate_units {
            design.single_unit = Some(false);
        }
        if self.two_state {
            design.four_state = Some(false);
        }
        if self.four_state {
            design.four_state = Some(true);
        }
        if self.no_live_signals {
            design.signal_access.live_signals.clear();
        } else if !self.live_signals.is_empty() {
            design.signal_access.live_signals = self.live_signals;
        }
        if self.no_force_signals {
            design.signal_access.force_signals.clear();
        } else if !self.force_signals.is_empty() {
            design.signal_access.force_signals = self.force_signals;
        }
        let inputs = if self.input_order.is_empty() {
            (0..self.sources.len())
                .map(Input::Source)
                .chain((0..self.filelists.len()).map(Input::Filelist))
                .collect()
        } else {
            self.input_order
        };
        for input in inputs {
            match input {
                Input::Source(index) => design.sources.push(self.sources[index].clone()),
                Input::Filelist(index) => {
                    design.read_filelist(&self.filelists[index], &mut Vec::new())?
                }
            }
        }
        for diagnostic in &self.diagnostics {
            design.diagnostics.set_override(diagnostic)?;
        }
        if design.shared_always_temporary {
            design.diagnostics =
                std::mem::take(&mut design.diagnostics).with_shared_always_temporary(true);
        }
        design.include_dirs.extend(self.include_dirs);
        if !self.dpi_libs.is_empty() {
            let cwd = std::env::current_dir()
                .map_err(|error| format!("failed to locate current directory: {error}"))?;
            design.extend_dpi_libraries(&cwd, &self.dpi_libs);
        }
        for define in &self.defines {
            design.define(define)?;
        }
        for parameter in self.parameters {
            let (name, value) = parameter
                .split_once('=')
                .ok_or_else(|| format!("invalid parameter `{parameter}`: expected NAME=VALUE"))?;
            design.set_parameter_text(name, value, false)?;
        }
        if let Some(top) = self.top.first() {
            design.top.clone_from(top);
        }
        if self.top.len() > 1 {
            design.tops = self.top;
        }
        if design.sources.is_empty() && !image_input {
            return Err(
                "provide sources, -f FILE, or a celox.toml project with sources".to_string(),
            );
        }
        if !design.has_sv() && design.single_unit.is_some() {
            return Err("compilation-unit options require SystemVerilog sources".into());
        }
        if !design.has_sv() && design.strict_source_encoding.is_some() {
            return Err("source encoding options require SystemVerilog sources".into());
        }
        if !design.has_sv() && design.timescale.is_some() {
            return Err("timescale requires SystemVerilog sources".into());
        }
        if !design.has_sv() && !design.sv_parameters.is_empty() {
            return Err("SV parameter literals require .sv/.v sources".to_string());
        }
        if !design.has_sv() && !image_input && !design.dpi_libraries.is_empty() {
            return Err("DPI-C libraries require SystemVerilog sources".into());
        }
        if !design.has_sv() && (!design.include_dirs.is_empty() || !design.defines.is_empty()) {
            return Err(
                "include directories and defines require SystemVerilog sources".to_string(),
            );
        }
        if design.top.trim().is_empty() && !image_input {
            design.infer_top(is_run)?;
        }
        Ok(design)
    }
}

/// Preserve ordinary integer settings while admitting signed SV literals and
/// textual parameters without losing their width or signedness.
#[derive(Deserialize)]
#[serde(untagged)]
enum ParameterValue {
    Integer(u64),
    Signed(i64),
    String(String),
}

fn parse_parameter_value(value: &str) -> Result<u64, String> {
    let (radix, digits) = if let Some(digits) = value.strip_prefix("0x") {
        (16, digits)
    } else if let Some(digits) = value.strip_prefix("0b") {
        (2, digits)
    } else if let Some(digits) = value.strip_prefix("0o") {
        (8, digits)
    } else {
        (10, value)
    };
    let invalid = || {
        format!(
            "invalid parameter value `{value}`: expected an unsigned 64-bit integer (decimal, 0x, 0o, or 0b)"
        )
    };
    if digits.is_empty()
        || digits.starts_with('_')
        || digits.ends_with('_')
        || digits.contains("__")
        || digits.starts_with('+')
    {
        return Err(invalid());
    }
    u64::from_str_radix(&digits.replace('_', ""), radix).map_err(|_| invalid())
}

impl Design {
    pub fn apply_parameters<'a, T>(
        &self,
        mut builder: celox::SimulatorBuilder<'a, T>,
    ) -> celox::SimulatorBuilder<'a, T> {
        for (name, value) in &self.parameters {
            builder = builder.param(name, *value);
        }
        for (name, literal) in &self.sv_parameters {
            builder = builder.param_literal(name, literal);
        }
        builder
    }

    fn extend_parameters(
        &mut self,
        parameters: &BTreeMap<String, ParameterValue>,
    ) -> Result<(), String> {
        for (name, value) in parameters {
            match value {
                ParameterValue::Integer(value) => self.set_parameter(name, *value)?,
                ParameterValue::Signed(value) => {
                    self.set_parameter_text(name, &value.to_string(), false)?
                }
                ParameterValue::String(value) => self.set_parameter_text(name, value, true)?,
            }
        }
        Ok(())
    }

    fn set_parameter(&mut self, name: &str, value: u64) -> Result<(), String> {
        Self::validate_parameter_name(name)?;
        self.sv_parameters.remove(name);
        self.parameters.insert(name.to_string(), value);
        Ok(())
    }

    fn validate_parameter_name(name: &str) -> Result<(), String> {
        if name.is_empty()
            || !name.bytes().enumerate().all(|(index, byte)| {
                byte == b'_'
                    || byte.is_ascii_alphabetic()
                    || (index != 0 && (byte.is_ascii_digit() || byte == b'$'))
            })
        {
            return Err(format!("invalid top parameter name `{name}`"));
        }
        Ok(())
    }

    fn set_parameter_text(
        &mut self,
        name: &str,
        text: &str,
        bare_string: bool,
    ) -> Result<(), String> {
        if let Ok(value) = parse_parameter_value(text) {
            return self.set_parameter(name, value);
        }
        let literal = if celox_sv_analyzer::typecheck::parse_parameter_literal(text).is_some() {
            text.to_string()
        } else if bare_string {
            // TOML strings are ordinary string values unless they spell a
            // numeric literal. Encode bytes using SV's escape rules.
            let mut quoted = String::from("\"");
            for byte in text.bytes() {
                match byte {
                    b'"' => quoted.push_str("\\\""),
                    b'\\' => quoted.push_str("\\\\"),
                    b'\n' => quoted.push_str("\\n"),
                    b'\t' => quoted.push_str("\\t"),
                    32..=126 => quoted.push(char::from(byte)),
                    0..=127 => quoted.push_str(&format!("\\{byte:03o}")),
                    _ => return Err(format!("non-ASCII string parameter `{name}`")),
                }
            }
            quoted.push('"');
            quoted
        } else {
            return Err(format!(
                "invalid parameter value `{text}`: expected an unsigned 64-bit integer or SV literal"
            ));
        };
        // Reuse the name validation and remove whichever representation a
        // lower-precedence project or target setting used.
        Self::validate_parameter_name(name)?;
        self.parameters.remove(name);
        self.sv_parameters.insert(name.to_string(), literal);
        Ok(())
    }

    fn is_veryl_path(path: &Path) -> bool {
        path.extension()
            .is_some_and(|extension| extension == "veryl")
    }

    pub fn has_sv(&self) -> bool {
        self.sources.iter().any(|path| {
            path.extension()
                .is_some_and(|extension| extension == "sv" || extension == "v")
        })
    }

    pub fn has_veryl(&self) -> bool {
        self.sources.iter().any(|path| Self::is_veryl_path(path))
    }

    pub fn is_mixed(&self) -> bool {
        self.has_sv() && self.has_veryl()
    }

    pub fn sv_source_paths(&self) -> Vec<PathBuf> {
        self.sources
            .iter()
            .filter(|path| !Self::is_veryl_path(path))
            .cloned()
            .collect()
    }

    pub fn veryl_sources(&self) -> Result<Vec<(String, PathBuf)>, String> {
        self.sources
            .iter()
            .filter(|path| Self::is_veryl_path(path))
            .map(|path| {
                let text = std::fs::read_to_string(path)
                    .map_err(|error| format!("failed to read {}: {error}", path.display()))?;
                Ok((text, path.clone()))
            })
            .collect()
    }

    pub fn veryl_metadata(&self) -> Result<Option<veryl_metadata::Metadata>, String> {
        if !self.has_veryl() {
            return Ok(None);
        }
        let Some(root) = self
            .project_root
            .as_deref()
            .or(self.manifest_dir.as_deref())
        else {
            return Ok(None);
        };
        let manifest = root.join("Veryl.toml");
        if !manifest.is_file() {
            return Ok(None);
        }
        veryl_metadata::Metadata::load(&manifest)
            .map(Some)
            .map_err(|error| format!("failed to load {}: {error}", manifest.display()))
    }

    fn extend(
        &mut self,
        base: &Path,
        sources: &[PathBuf],
        lists: &[PathBuf],
        includes: &[PathBuf],
        defines: &BTreeMap<String, String>,
    ) -> Result<(), String> {
        self.sources
            .extend(sources.iter().map(|path| base.join(path)));
        self.include_dirs
            .extend(includes.iter().map(|path| base.join(path)));
        for (name, value) in defines {
            self.define(&format!("{name}={value}"))?;
        }
        for list in lists {
            self.read_filelist(&base.join(list), &mut Vec::new())?;
        }
        Ok(())
    }

    /// Add `libraries`, each resolved from `base`. The loader gets a path
    /// with a directory, so it never searches the system library path.
    fn extend_dpi_libraries(&mut self, base: &Path, libraries: &[PathBuf]) {
        self.dpi_libraries
            .extend(libraries.iter().map(|path| base.join(path)));
    }

    fn define(&mut self, definition: &str) -> Result<(), String> {
        let (name, value) = definition.split_once('=').unwrap_or((definition, "1"));
        if name.is_empty()
            || !name.bytes().enumerate().all(|(index, byte)| {
                byte == b'_'
                    || byte.is_ascii_alphabetic()
                    || (index != 0 && (byte.is_ascii_digit() || byte == b'$'))
            })
            || value.contains(['\n', '\r'])
        {
            return Err(format!("invalid macro definition `{definition}`"));
        }
        self.defines.insert(name.to_string(), value.to_string());
        Ok(())
    }

    fn read_filelist(&mut self, path: &Path, active: &mut Vec<PathBuf>) -> Result<(), String> {
        let path = path
            .canonicalize()
            .map_err(|error| format!("failed to open file list {}: {error}", path.display()))?;
        if active.contains(&path) {
            return Err(format!("recursive file list: {}", path.display()));
        }
        if active.len() >= 64 {
            return Err("file-list nesting exceeds 64 levels".to_string());
        }
        let text = std::fs::read_to_string(&path)
            .map_err(|error| format!("failed to read file list {}: {error}", path.display()))?;
        let tokens = tokenize(&text).map_err(|error| format!("{}: {error}", path.display()))?;
        let base = path.parent().expect("canonical file list has a parent");
        self.read_files.push(path.clone());
        active.push(path.clone());
        let mut tokens = tokens.iter();
        while let Some(token) = tokens.next() {
            match token.as_str() {
                "-f" | "-I" | "-D" => {
                    let value = tokens
                        .next()
                        .ok_or_else(|| format!("{}: {token} requires a value", path.display()))?;
                    match token.as_str() {
                        "-f" => self.read_filelist(&base.join(value), active)?,
                        "-I" => self.include_dirs.push(base.join(value)),
                        _ => self.define(value)?,
                    }
                }
                _ if token.starts_with("+incdir+") => {
                    for value in token[8..].split('+') {
                        if value.is_empty() {
                            return Err(format!("{}: empty +incdir+ path", path.display()));
                        }
                        self.include_dirs.push(base.join(value));
                    }
                }
                _ if token.starts_with("+define+") => {
                    for value in token[8..].split('+') {
                        self.define(value)?;
                    }
                }
                _ if token.starts_with("-I") && token.len() > 2 => {
                    self.include_dirs.push(base.join(&token[2..]))
                }
                _ if token.starts_with("-D") && token.len() > 2 => self.define(&token[2..])?,
                _ if token.starts_with('-') || token.starts_with('+') => {
                    return Err(format!(
                        "{}: unsupported file-list option `{token}`",
                        path.display()
                    ));
                }
                _ => self.sources.push(base.join(token)),
            }
        }
        active.pop();
        Ok(())
    }

    pub fn sv_parameters(&self) -> &BTreeMap<String, String> {
        &self.sv_parameters
    }

    pub fn report_preprocessed_warnings(
        &self,
        warnings: &[celox::SvFrontendWarning],
    ) -> Result<(), String> {
        let mut warnings: Vec<_> = warnings
            .iter()
            .cloned()
            .map(celox::CompilationWarning::SystemVerilog)
            .collect();
        self.diagnostics
            .apply(&mut warnings)
            .map_err(|error| format!("preprocessing failed:\n{error}"))?;
        super::report_warnings(&warnings)
    }

    /// Report what the preprocessor accepted as compilation diagnostics,
    /// at the levels of the design's diagnostic policy.
    fn report_preprocessor_warnings(
        &self,
        warnings: &[celox_sv_analyzer::syntax::SourceWarning],
    ) -> Result<(), String> {
        let mut warnings: Vec<_> = celox_frontend_sv::FrontendWarning::preprocessor(warnings)
            .into_iter()
            .map(celox::CompilationWarning::SystemVerilog)
            .collect();
        self.diagnostics
            .apply(&mut warnings)
            .map_err(|error| format!("preprocessing failed:\n{error}"))?;
        super::report_warnings(&warnings)
    }

    /// Load SystemVerilog sources, preprocessing once into token-bearing units
    /// whenever macros, includes, or multiple files are involved.
    pub fn sv_design_sources(&self) -> Result<SvDesignSources, String> {
        let encoding = if self.strict_source_encoding.unwrap_or(false) {
            celox::SvSourceEncoding::Utf8
        } else {
            celox::SvSourceEncoding::default()
        };
        let sv_paths = self.sv_source_paths();
        let single_unit = self.single_unit.unwrap_or(true);
        let sources = if single_unit {
            sv_files::read_unit(&sv_paths, encoding)?
                .into_iter()
                .map(|(text, path)| (text, path.clone()))
                .collect()
        } else {
            sv_paths
                .iter()
                .map(|path| {
                    let text = encoding
                        .read(path)
                        .map_err(|error| format!("failed to read {}: {error}", path.display()))?;
                    Ok((text, path.clone()))
                })
                .collect::<Result<Vec<_>, String>>()?
        };
        // With a single file and no substitutions, keep the raw source path so
        // execution-only parsing can use its compact indexed representation.
        if single_unit
            && self.defines.is_empty()
            && let [(text, _)] = sources.as_slice()
            && text.split('`').skip(1).all(|s| s.starts_with("timescale "))
        {
            return Ok(SvDesignSources::Raw(sources));
        }
        let mut options = celox::SvPreprocessOptions::new()
            .include_dirs(self.include_dirs.iter().cloned())
            .source_encoding(encoding)
            .single_unit(single_unit);
        for (name, value) in &self.defines {
            options = options.define(name, Some(value));
        }
        let borrowed: Vec<_> = sources
            .iter()
            .map(|(text, path)| (text.as_str(), path.as_path()))
            .collect();
        let preprocessed =
            celox_frontend_sv::preprocess_sv_sources(&borrowed, &options).map_err(|error| {
                if single_unit {
                    format!("preprocessing compilation unit failed: {error}")
                } else {
                    format!("preprocessing failed: {error}")
                }
            })?;
        Ok(SvDesignSources::Preprocessed(preprocessed))
    }

    pub fn sv_sources(&self) -> Result<Vec<(String, PathBuf)>, String> {
        let encoding = if self.strict_source_encoding.unwrap_or(false) {
            celox_sv_analyzer::syntax::SourceEncoding::Utf8
        } else {
            celox_sv_analyzer::syntax::SourceEncoding::default()
        };
        let macros = self
            .defines
            .iter()
            .map(|(name, value)| (name.clone(), Some(value.clone())))
            .collect::<Vec<_>>();
        let includes = self
            .include_dirs
            .iter()
            .map(PathBuf::as_path)
            .collect::<Vec<_>>();
        let sv_paths = self.sv_source_paths();
        if self.single_unit.unwrap_or(true) {
            let sources = sv_files::read_unit(&sv_paths, encoding)?;
            // The analyzer preprocesses its input. With a single file and
            // no substitutions, it can read the original source and path
            // directly, including a retained timescale directive.
            if macros.is_empty()
                && let [(text, _)] = sources.as_slice()
                && text.split('`').skip(1).all(|s| s.starts_with("timescale "))
            {
                return Ok(sources
                    .into_iter()
                    .map(|(text, path)| (text, path.clone()))
                    .collect());
            }
            let borrowed = sources
                .iter()
                .map(|(text, path)| (text.as_str(), path.as_path()))
                .collect::<Vec<_>>();
            let expanded = celox_sv_analyzer::syntax::preprocess_for_rewrite(
                &borrowed, &macros, &includes, encoding,
            )
            .map_err(|error| format!("preprocessing compilation unit failed: {error}"))?;
            self.report_preprocessor_warnings(&expanded.warnings)?;
            return Ok(vec![(
                expanded.text,
                sv_paths.first().cloned().unwrap_or_default(),
            )]);
        }
        sv_paths
            .iter()
            .map(|path| {
                let text = encoding
                    .read(path)
                    .map_err(|error| format!("failed to read {}: {error}", path.display()))?;
                let expanded = celox_sv_analyzer::syntax::preprocess_for_rewrite(
                    &[(&text, path)],
                    &macros,
                    &includes,
                    encoding,
                )
                .map_err(|error| format!("preprocessing {} failed: {error}", path.display()))?;
                self.report_preprocessor_warnings(&expanded.warnings)?;
                Ok((expanded.text, path.clone()))
            })
            .collect()
    }

    fn infer_top(&mut self, is_run: bool) -> Result<(), String> {
        if self.has_sv() && !self.has_veryl() {
            self.infer_sv_top()
        } else if self.has_veryl() && !self.has_sv() {
            self.infer_veryl_top(is_run)
        } else {
            Err("provide --top MODULE or set top in celox.toml".to_string())
        }
    }

    fn infer_sv_top(&mut self) -> Result<(), String> {
        let sv_paths = self.sv_source_paths();
        if self.manifest_dir.is_some() && !sv_paths.iter().all(|path| path.is_file()) {
            return Err("provide --top MODULE or set top in celox.toml".to_string());
        }
        let first_modules = match self.diagnostics.overrides().get("duplicate_module") {
            Some(&level) => level != celox::DiagnosticLevel::Error,
            None => !self.diagnostics.strict,
        };
        let tops = match self.sv_design_sources()? {
            SvDesignSources::Raw(sources) => {
                let borrowed: Vec<_> = sources
                    .iter()
                    .map(|(text, path)| (text.as_str(), path.as_path()))
                    .collect();
                celox_frontend_sv::top_level_modules(&borrowed, first_modules)
            }
            SvDesignSources::Preprocessed(preprocessed) => {
                celox_frontend_sv::top_level_modules_preprocessed(&preprocessed, first_modules)
            }
        }
        .map_err(|error| format!("failed to infer top-level module: {error}"))?;
        match tops.as_slice() {
            [only] => {
                self.top.clone_from(only);
                Ok(())
            }
            [] => Err(
                "no top-level SystemVerilog module found; provide --top MODULE or set top in celox.toml"
                    .to_string(),
            ),
            many => Err(format!(
                "multiple top-level SystemVerilog modules found ({}); provide --top MODULE or set top in celox.toml",
                many.join(", ")
            )),
        }
    }

    fn infer_veryl_top(&mut self, is_run: bool) -> Result<(), String> {
        use veryl_parser::veryl_grammar_trait::{ComponentInstantiation, ModuleDeclaration};
        use veryl_parser::veryl_walker::VerylWalker;

        if self.manifest_dir.is_some() && !self.sources.iter().all(|path| path.is_file()) {
            return Err("provide --top MODULE or set top in celox.toml".to_string());
        }

        // Resolve the same Veryl project source set and per-file namespaces used
        // by compilation (`runner::load_sources` / `vpi::driver` / `analyze.rs`).
        let entry = self
            .project_root
            .as_deref()
            .or_else(|| self.sources.first().map(PathBuf::as_path))
            .unwrap_or(Path::new("."));
        let metadata = veryl_metadata::Metadata::search_from(entry)
            .ok()
            .map(|path| {
                veryl_metadata::Metadata::load(&path)
                    .map_err(|error| format!("failed to load {}: {error}", path.display()))
            })
            .transpose()?;
        let root_project = metadata
            .as_ref()
            .map(|meta| meta.project.name.clone())
            .unwrap_or_else(|| "prj".to_string());

        let mut source_projects: BTreeMap<PathBuf, String> = BTreeMap::new();
        let mut paths: Vec<PathBuf> = self
            .sources
            .iter()
            .filter(|path| Self::is_veryl_path(path))
            .cloned()
            .collect();

        if let Some(mut meta) = metadata {
            if is_run {
                let discovered = meta
                    .paths::<&Path>(&[], false, true)
                    .map_err(|error| format!("failed to discover project sources: {error}"))?;
                for path_set in &discovered {
                    source_projects.insert(path_set.src.clone(), path_set.prj.clone());
                    if let Ok(canon) = path_set.src.canonicalize() {
                        source_projects.insert(canon, path_set.prj.clone());
                    }
                }
                if self.project_root.is_none() {
                    for path_set in discovered {
                        if !paths
                            .iter()
                            .any(|p| p.canonicalize().ok().as_ref() == Some(&path_set.src))
                        {
                            paths.push(path_set.src);
                        }
                    }
                }
            } else if paths.len() == 1 {
                let discovered = meta
                    .paths(&[paths[0].as_path()], false, true)
                    .map_err(|error| format!("failed to discover project sources: {error}"))?;
                paths.clear();
                for path_set in discovered {
                    source_projects.insert(path_set.src.clone(), path_set.prj.clone());
                    if let Ok(canon) = path_set.src.canonicalize() {
                        source_projects.insert(canon, path_set.prj.clone());
                    }
                    paths.push(path_set.src);
                }
            }
        }

        struct ModuleGraph {
            current_project: String,
            declared: BTreeSet<(String, String)>,
            instantiated: BTreeSet<(String, String)>,
        }

        impl VerylWalker for ModuleGraph {
            fn module_declaration(&mut self, arg: &ModuleDeclaration) {
                self.declared.insert((
                    self.current_project.clone(),
                    arg.identifier.identifier_token.token.to_string(),
                ));
                for item in &arg.module_declaration_list {
                    self.module_group(&item.module_group);
                }
            }

            fn component_instantiation(&mut self, arg: &ComponentInstantiation) {
                let path: veryl_analyzer::symbol_path::GenericSymbolPath =
                    arg.scoped_identifier.as_ref().into();
                let segments = path.generic_path();
                let slice = segments.as_slice();
                if slice
                    .first()
                    .is_some_and(|first| first.to_string().starts_with('$'))
                {
                    return;
                }
                match slice {
                    [name] => {
                        self.instantiated
                            .insert((self.current_project.clone(), name.to_string()));
                    }
                    [project, name] => {
                        self.instantiated
                            .insert((project.to_string(), name.to_string()));
                    }
                    _ => {}
                }
            }
        }

        let mut graph = ModuleGraph {
            current_project: root_project.clone(),
            declared: BTreeSet::new(),
            instantiated: BTreeSet::new(),
        };
        for path in &paths {
            let text = std::fs::read_to_string(path)
                .map_err(|error| format!("failed to read {}: {error}", path.display()))?;
            let parsed = veryl_parser::Parser::parse(&text, path).map_err(|error| {
                format!(
                    "failed to infer top-level module in {}: {error}",
                    path.display()
                )
            })?;
            let project = path
                .canonicalize()
                .ok()
                .and_then(|canon| source_projects.get(&canon))
                .or_else(|| source_projects.get(path))
                .unwrap_or(&root_project);
            graph.current_project.clone_from(project);
            graph.veryl(&parsed.veryl);
        }

        let has_root_modules = graph.declared.iter().any(|(prj, _)| prj == &root_project);
        let tops: Vec<String> = graph
            .declared
            .difference(&graph.instantiated)
            .filter(|(prj, _)| !has_root_modules || prj == &root_project)
            .map(|(_, name)| name.clone())
            .collect();
        match tops.as_slice() {
            [only] => {
                self.top.clone_from(only);
                Ok(())
            }
            [] => Err(
                "no top-level Veryl module found; provide --top MODULE or set top in celox.toml"
                    .to_string(),
            ),
            many => Err(format!(
                "multiple top-level Veryl modules found ({}); provide --top MODULE or set top in celox.toml",
                many.join(", ")
            )),
        }
    }
}

pub enum SvDesignSources {
    Raw(Vec<(String, PathBuf)>),
    Preprocessed(celox::PreprocessedSv),
}

/// Whitespace-separated paths/options, quoted paths, backslash escapes and
/// #, // and /* */ comments. No shell expansion or execution is performed.
fn tokenize(text: &str) -> Result<Vec<String>, String> {
    let mut chars = text.chars().peekable();
    let mut tokens = Vec::new();
    let mut token = String::new();
    let mut quote = None;
    while let Some(c) = chars.next() {
        if let Some(delimiter) = quote {
            if c == delimiter {
                quote = None;
            } else if c == '\\' && delimiter == '"' {
                token.push(chars.next().ok_or("trailing escape in quoted path")?);
            } else {
                token.push(c);
            }
        } else if c == '"' || c == '\'' {
            quote = Some(c);
        } else if c == '\\' {
            token.push(chars.next().ok_or("trailing escape in file list")?);
        } else if (c == '#' && token.is_empty())
            || (c == '/' && chars.peek() == Some(&'/') && token.is_empty())
        {
            for c in chars.by_ref() {
                if c == '\n' {
                    break;
                }
            }
        } else if c == '/' && chars.peek() == Some(&'*') {
            chars.next();
            let mut closed = false;
            while let Some(c) = chars.next() {
                if c == '*' && chars.peek() == Some(&'/') {
                    chars.next();
                    closed = true;
                    break;
                }
            }
            if !closed {
                return Err("unterminated file-list comment".to_string());
            }
            if !token.is_empty() {
                tokens.push(std::mem::take(&mut token));
            }
        } else if c.is_whitespace() {
            if !token.is_empty() {
                tokens.push(std::mem::take(&mut token));
            }
        } else {
            token.push(c);
        }
    }
    if quote.is_some() {
        return Err("unterminated quoted path in file list".to_string());
    }
    if !token.is_empty() {
        tokens.push(token);
    }
    Ok(tokens)
}
