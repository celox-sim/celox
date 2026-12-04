//! Command-line runner shared by the optional independent simulators.

use crate::{
    Backend, BigUint, CompilationRejected, Design, Expectation, Frontend, Result, SignalPath,
    TestCase,
};
use clap::Parser;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fmt::Write;
use std::path::{Path, PathBuf};
#[expect(
    clippy::disallowed_types,
    reason = "cross-thread: the scoped case-runner threads of the verification run push their result rows through it"
)]
use std::sync::Mutex;
#[expect(
    clippy::disallowed_types,
    reason = "cross-thread: case and reuse counters are shared by the scoped case-runner threads of the verification run"
)]
use std::sync::atomic::AtomicUsize;
use std::sync::atomic::Ordering;

mod report;
pub use report::read_report;

#[derive(Parser)]
#[command(about = "Check a suite's assertions against an independent simulator")]
struct Args {
    #[arg(long, default_value = "")]
    filter: String,
    #[arg(long, default_value_t = 4, value_parser = clap::value_parser!(u16).range(1..))]
    jobs: u16,
    /// Build artifacts and complete per-case logs.
    #[arg(long)]
    output: Option<PathBuf>,
    /// Retain a portable index here and group files next to it, without
    /// run-specific metadata (counts, fingerprints, timestamps).
    #[arg(long)]
    report: Option<PathBuf>,
    /// Execute known discrepancies and toolchain limitations too.
    #[arg(long)]
    include_ignored: bool,
    /// Exclude reviewed expectations that go beyond portable SV requirements.
    #[arg(long)]
    exclude_stronger_than_sv: bool,
    /// Print the selected catalogue as JSON without invoking any tools.
    #[arg(long)]
    list: bool,
    /// Reuse unchanged successful cases (the default; retained for compatibility).
    #[arg(long, conflicts_with = "list")]
    incremental: bool,
    /// Execute every selected case afresh, including previously passing cases.
    #[arg(long, conflicts_with_all = ["list", "incremental"])]
    fresh: bool,
    /// Shared result cache across worktrees; defaults to $XDG_CACHE_HOME/celox/
    /// external-verification (or ~/.cache/celox/external-verification).
    #[arg(long)]
    cache: Option<PathBuf>,
    /// Select shard I of N (`I/N`, 1-based) of the case groups (see
    /// [`shard_cases`]), also for `--list`, so that a run split into jobs
    /// covers each case once.
    #[arg(long, value_parser = parse_shard)]
    shard: Option<(usize, usize)>,
}

fn parse_shard(text: &str) -> std::result::Result<(usize, usize), String> {
    let (index, count) = text
        .split_once('/')
        .ok_or_else(|| format!("expected I/N, got {text}"))?;
    let index: usize = index
        .parse()
        .map_err(|_| format!("bad shard index in {text}"))?;
    let count: usize = count
        .parse()
        .map_err(|_| format!("bad shard count in {text}"))?;
    if count == 0 || index == 0 || index > count {
        return Err(format!("shard {text} is not one of 1/N..N/N"));
    }
    Ok((index, count))
}

/// The cases of shard `index` (1-based) of `count`: whole groups (the part
/// of a name before `::`), assigned largest first to the shard with the
/// fewest cases so far, ties to the lower shard and then by group name. The
/// assignment depends only on `cases`, so the shards of one catalogue
/// partition it.
pub fn shard_cases<'a>(cases: &[&'a TestCase], index: usize, count: usize) -> Vec<&'a TestCase> {
    let group = |case: &TestCase| case.name.split("::").next().unwrap_or(case.name);
    let mut sizes = std::collections::BTreeMap::<&str, usize>::new();
    for case in cases {
        *sizes.entry(group(case)).or_default() += 1;
    }
    let mut groups: Vec<(&str, usize)> = sizes.into_iter().collect();
    groups.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(b.0)));
    let mut loads = vec![0usize; count];
    let mut shard_of = std::collections::BTreeMap::new();
    for (name, size) in groups {
        let shard = (0..count)
            .min_by_key(|&shard| (loads[shard], shard))
            .unwrap();
        loads[shard] += size;
        shard_of.insert(name, shard + 1);
    }
    cases
        .iter()
        .copied()
        .filter(|case| shard_of[group(case)] == index)
        .collect()
}

/// A suite to verify: its cases and the reviewed tool exclusions.
pub struct Suite {
    /// A short name for default output directories, such as `veryl`.
    pub name: &'static str,
    pub cases: Vec<&'static TestCase>,
    /// The reviewed exclusion of a case for a tool, as a JSON object with at
    /// least `reason` and `observed_version`.
    pub known_issue: fn(tool: &str, case: &str) -> Option<Value>,
}

/// An independent simulator with an adapter in this crate.
#[derive(Clone, Copy, Debug)]
pub enum Tool {
    Verilator,
    Icarus,
    Xezim,
}

impl Tool {
    pub fn name(self) -> &'static str {
        match self {
            Tool::Verilator => "verilator",
            Tool::Icarus => "icarus",
            Tool::Xezim => "xezim",
        }
    }

    fn version_command(self) -> (&'static str, &'static str) {
        match self {
            Tool::Verilator => ("verilator", "--version"),
            Tool::Icarus => ("iverilog", "-V"),
            Tool::Xezim => ("xezim", "-V"),
        }
    }

    /// Whether the tool can validate four-state expectations.
    fn four_state(self) -> bool {
        matches!(self, Tool::Icarus | Tool::Xezim)
    }
}

fn selected_cases(args: &Args, suite: &Suite) -> Vec<&'static TestCase> {
    let cases = match args.shard {
        Some((index, count)) => shard_cases(&suite.cases, index, count),
        None => suite.cases.clone(),
    };
    cases
        .into_iter()
        .filter(|case| case.name.contains(&args.filter))
        .filter(|case| !args.exclude_stronger_than_sv || !case.has_stronger_than_sv_expectations())
        .collect()
}

/// The catalogue fields of a case, as reported for every result.
pub fn case_metadata(case: &TestCase) -> Value {
    json!({
        "name": case.name,
        "category": format!("{:?}", case.category),
        "expectation": format!("{:?}", case.expectation),
        "stronger_than_sv": case.has_stronger_than_sv_expectations(),
        "tags": case.tags.iter().map(|tag| tag.as_str()).collect::<Vec<_>>(),
        "tag_reasons": case.tags.iter().map(|tag| (tag.as_str().to_owned(), json!(tag.reason()))).collect::<serde_json::Map<_, _>>(),
    })
}

pub fn panic_message(error: &(dyn std::any::Any + Send)) -> String {
    error
        .downcast_ref::<String>()
        .cloned()
        .or_else(|| error.downcast_ref::<&str>().map(|s| (*s).to_owned()))
        .unwrap_or_else(|| "non-string panic".into())
}

#[derive(Debug)]
pub struct EmissionError(pub String);
impl std::fmt::Display for EmissionError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}
impl std::error::Error for EmissionError {}

/// Entry point for simulator-specific binaries. A report never labels an
/// unexecuted assertion as a mismatch or as a pass.
pub fn run(tool: Tool, suite: &Suite, frontend: &'static dyn Frontend) -> Result<()> {
    let tool_kind = tool;
    let (version_command, version_flag) = tool.version_command();
    let four_state = tool.four_state();
    let build_design = move |design: &Design, directory: &Path| -> Result<Box<dyn Backend>> {
        Ok(match tool {
            Tool::Verilator => Box::new(crate::verilator::Verilator::build(
                frontend, design, directory,
            )?),
            Tool::Icarus => Box::new(crate::icarus::Icarus::build(frontend, design, directory)?),
            Tool::Xezim => Box::new(crate::xezim::Xezim::build(frontend, design, directory)?),
        })
    };
    let build_script = move |case: &TestCase, directory: &Path| -> Result<Box<dyn Backend>> {
        Ok(match tool {
            Tool::Verilator => Box::new(crate::verilator::Verilator::build_script(
                frontend, case, directory,
            )?),
            Tool::Icarus => Box::new(crate::icarus::Icarus::build_script(
                frontend, case, directory,
            )?),
            Tool::Xezim => Box::new(crate::xezim::Xezim::build_script(
                frontend, case, directory,
            )?),
        })
    };
    let builders = Builders {
        design: &build_design,
        script: &build_script,
    };
    let tool = tool.name();
    let args = Args::parse();
    let tests = selected_cases(&args, suite);
    if tests.is_empty() {
        return Err("no cases matched the selection".into());
    }
    if args.list {
        println!(
            "{}",
            serde_json::to_string_pretty(&json!({
                "schema_version": 3,
                "suite_version": env!("CARGO_PKG_VERSION"),
                "exclude_stronger_than_sv": args.exclude_stronger_than_sv,
                "cases": tests.iter().map(|case| case_metadata(case)).collect::<Vec<_>>(),
            }))?
        );
        return Ok(());
    }
    let output = args
        .output
        .clone()
        .unwrap_or_else(|| PathBuf::from(format!("target/{}-{tool}", suite.name)));
    std::fs::create_dir_all(&output)?;
    let version = std::process::Command::new(version_command)
        .arg(version_flag)
        .output()?;
    if !version.status.success() {
        return Err(format!("{version_command} {version_flag} failed").into());
    }
    let version = String::from_utf8_lossy(&version.stdout)
        .lines()
        .next()
        .unwrap_or("")
        .to_owned();
    let context = context_fingerprint(tool_kind, suite.name, &version, args.include_ignored);
    let incremental = !args.fresh;
    let cache = context.as_ref().and_then(|context| {
        args.cache
            .clone()
            .or_else(default_cache)
            .map(|root| root.join(context))
    });
    if incremental && context.is_none() {
        println!(
            "incremental reuse unavailable: incomplete verifier/tool fingerprint; verifying selected cases afresh"
        );
    }
    let previous = if incremental {
        read_previous(&output.join("results.json"), context.as_deref())?
    } else {
        BTreeMap::new()
    };
    #[expect(
        clippy::disallowed_types,
        reason = "cross-thread: the scoped case-runner threads claim the next case index from it"
    )]
    let next = AtomicUsize::new(0);
    #[expect(
        clippy::disallowed_types,
        reason = "cross-thread: the scoped case-runner threads count reused cached results in it"
    )]
    let reused = AtomicUsize::new(0);
    #[expect(
        clippy::disallowed_types,
        reason = "cross-thread: the scoped case-runner threads push their result rows into it"
    )]
    let results = Mutex::new(Vec::new());
    // Compiler and assertion panics are captured, with full diagnostics on disk.
    std::panic::set_hook(Box::new(|_| {}));
    std::thread::scope(|scope| {
        for _ in 0..args.jobs {
            scope.spawn(|| {
                while let Some(case) = tests.get(next.fetch_add(1, Ordering::Relaxed)) {
                    let issue = (suite.known_issue)(tool, case.name);
                    let fingerprint =
                        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                            case_fingerprint(case, &issue)
                        }))
                        .ok();
                    let shared = if incremental {
                        cache
                            .as_ref()
                            .zip(fingerprint.as_ref())
                            .and_then(|(cache, key)| {
                                read_cached(
                                    &cache.join(format!("{key}.json")),
                                    context.as_deref(),
                                    case.name,
                                )
                            })
                    } else {
                        None
                    };
                    if let Some(cached) = previous
                        .get(case.name)
                        .filter(|row| fingerprint.as_deref().is_some_and(|key| reusable(row, key)))
                        .or_else(|| {
                            shared.as_ref().filter(|row| {
                                fingerprint.as_deref().is_some_and(|key| reusable(row, key))
                            })
                        })
                    {
                        let mut row = cached.clone();
                        row["reused"] = json!(true);
                        reused.fetch_add(1, Ordering::Relaxed);
                        println!("reused {}: {}", row["status"].as_str().unwrap(), case.name);
                        results.lock().unwrap().push(row);
                        continue;
                    }
                    let skip = if args.include_ignored {
                        None
                    } else {
                        issue.clone()
                    };
                    let mut row = run_case(case, &output, four_state, &builders, skip, issue);
                    row["case_fingerprint"] = json!(fingerprint);
                    row["reused"] = json!(false);
                    row["verified_at_unix"] = json!(
                        std::time::SystemTime::now()
                            .duration_since(std::time::UNIX_EPOCH)
                            .unwrap()
                            .as_secs()
                    );
                    if let Some((cache, key)) = cache.as_ref().zip(fingerprint.as_ref()) {
                        if reusable(&row, key) {
                            if let Err(error) =
                                store_cached(cache, key, context.as_deref().unwrap(), &row)
                            {
                                cache_warning(format!("could not cache {}: {error}", case.name));
                            }
                        }
                    }
                    results.lock().unwrap().push(row);
                }
            });
        }
    });
    let mut results = results.into_inner().unwrap();
    results.sort_by_key(|row| row["name"].as_str().unwrap().to_owned());
    let counts: serde_json::Map<String, Value> = [
        "passed",
        "rejected",
        "unexpected_accept",
        "mismatch",
        "emission_error",
        "compile_error",
        "runtime_error",
        "unsupported",
        "ignored",
    ]
    .into_iter()
    .map(|status| {
        (
            status.to_owned(),
            json!(results.iter().filter(|row| row["status"] == status).count()),
        )
    })
    .collect();
    let failures = results
        .iter()
        .filter(|row| is_failure(row["status"].as_str().unwrap()))
        .count();
    let reused = reused.into_inner();
    let report = json!({"schema_version": 3, "suite": suite.name, "suite_version": env!("CARGO_PKG_VERSION"), "tool": tool, "version": version, "include_ignored": args.include_ignored, "exclude_stronger_than_sv": args.exclude_stronger_than_sv, "context_fingerprint": context, "incremental": incremental, "run_counts": {"fresh": results.len() - reused, "reused": reused}, "counts": counts, "cases": results});
    let contents = serde_json::to_string_pretty(&report)? + "\n";
    std::fs::write(output.join("results.json"), &contents)?;
    if let Some(path) = args.report {
        report::write_report(&path, &retained(&report))?;
    }
    println!(
        "{}; {} fresh, {} reused; report: {}",
        report["counts"],
        report["run_counts"]["fresh"],
        report["run_counts"]["reused"],
        output.join("results.json").display()
    );
    if failures != 0 {
        std::process::exit(1);
    }
    Ok(())
}

/// The report without metadata that changes on every run. Committed reports
/// then differ only where results differ, so branches that add cases merge.
fn retained(report: &Value) -> Value {
    let mut report = report.clone();
    let fields = report.as_object_mut().unwrap();
    for key in ["context_fingerprint", "incremental", "run_counts", "counts"] {
        fields.remove(key);
    }
    for row in fields["cases"].as_array_mut().unwrap() {
        let row = row.as_object_mut().unwrap();
        for key in ["case_fingerprint", "reused", "verified_at_unix"] {
            row.remove(key);
        }
    }
    report
}

fn fingerprint(parts: &[&[u8]]) -> String {
    let mut hash = Sha256::new();
    for part in parts {
        hash.update((part.len() as u64).to_le_bytes());
        hash.update(part);
    }
    let mut digest = String::with_capacity(64);
    for byte in hash.finalize() {
        write!(&mut digest, "{byte:02x}").unwrap();
    }
    digest
}

fn case_fingerprint(case: &TestCase, issue: &Option<Value>) -> String {
    // The AST includes stimulus/assertions and options; design() also resolves
    // stdlib source parts, which may change independently of the .vtest file.
    fingerprint(&[
        case.script_identity().as_bytes(),
        format!("{:?}", case.design()).as_bytes(),
        serde_json::to_string(issue).unwrap().as_bytes(),
    ])
}

#[allow(
    clippy::disallowed_methods,
    reason = "User cache location at the CLI boundary"
)]
fn default_cache() -> Option<PathBuf> {
    std::env::var_os("XDG_CACHE_HOME")
        .filter(|path| !path.is_empty())
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".cache")))
        .map(|root| root.join("celox/external-verification"))
}

fn read_cached(path: &Path, context: Option<&str>, name: &str) -> Option<Value> {
    match read_previous(path, context) {
        Ok(mut rows) => rows.remove(name),
        Err(error) => {
            cache_warning(format!(
                "ignoring invalid shared cache {}: {error}",
                path.display()
            ));
            None
        }
    }
}

fn cache_warning(message: String) {
    use std::io::Write;
    let _ = writeln!(std::io::stderr().lock(), "{message}");
}

fn store_cached(directory: &Path, key: &str, context: &str, row: &Value) -> Result<()> {
    std::fs::create_dir_all(directory)?;
    let report = json!({"schema_version": 3, "context_fingerprint": context, "cases": [row]});
    // Different cases have different keys. Concurrent worktrees publish the
    // same successful case atomically, without sharing build directories.
    let temporary = directory.join(format!("{key}.{}.tmp", std::process::id()));
    std::fs::write(&temporary, serde_json::to_vec(&report)?)?;
    let result = std::fs::rename(&temporary, directory.join(format!("{key}.json")));
    if result.is_err() {
        let _ = std::fs::remove_file(&temporary);
    }
    result?;
    Ok(())
}

// Prefer the dependency graph so changing an embedded case does not invalidate
// unrelated results. A cold scoped Cargo build may lack archives needed by
// workspace-wide offline metadata; the complete verifier binary remains a
// conservative identity of the code that actually performs verification.
fn verifier_build_fingerprint(
    build: &str,
    read_executable: impl FnOnce() -> Option<Vec<u8>>,
) -> Option<String> {
    if build != "unavailable" {
        return Some(build.to_owned());
    }
    Some(fingerprint(&[
        b"celox-verification-executable-v1",
        &read_executable()?,
    ]))
}

#[allow(
    clippy::disallowed_methods,
    reason = "External-tool identity is read at the CLI boundary, not as simulator diagnostics"
)]
fn context_fingerprint(
    tool: Tool,
    suite: &str,
    version: &str,
    include_ignored: bool,
) -> Option<String> {
    let build = verifier_build_fingerprint(env!("CELOX_VERIFICATION_BUILD_HASH"), || {
        std::fs::read(std::env::current_exe().ok()?).ok()
    })?;
    let tools: &[&str] = match tool {
        Tool::Verilator => &["verilator", "verilator_bin", "make", "c++", "timeout"],
        Tool::Icarus => &["iverilog", "vvp", "iverilog-vpi", "c++", "timeout"],
        Tool::Xezim => &["xezim", "timeout"],
    };
    let path = std::env::var_os("PATH")?;
    let mut identities = Vec::new();
    for name in tools {
        let executable = std::env::split_paths(&path)
            .map(|dir| dir.join(name))
            .find(|candidate| candidate.is_file())?;
        let bytes = std::fs::read(executable).ok()?;
        identities.push(fingerprint(&[name.as_bytes(), &bytes]));
    }
    let compiler = std::process::Command::new("c++")
        .arg("--version")
        .output()
        .ok()?;
    if !compiler.status.success() {
        return None;
    }
    let environment: Vec<_> = [
        "CC",
        "CXX",
        "CFLAGS",
        "CPPFLAGS",
        "CXXFLAGS",
        "LDFLAGS",
        "MAKEFLAGS",
        "VERILATOR_ROOT",
        "IVERILOG_ICONFIG",
        "NIX_CFLAGS_COMPILE",
        "NIX_CXXSTDLIB_COMPILE",
        "NIX_LDFLAGS",
        "CPATH",
        "CPLUS_INCLUDE_PATH",
        "LIBRARY_PATH",
    ]
    .iter()
    .map(|name| (name, std::env::var_os(name)))
    .collect();
    Some(fingerprint(&[
        build.as_bytes(),
        suite.as_bytes(),
        tool.name().as_bytes(),
        version.as_bytes(),
        &compiler.stdout,
        &compiler.stderr,
        identities.join("\n").as_bytes(),
        format!("{environment:?}").as_bytes(),
        &[u8::from(include_ignored)],
    ]))
}

fn read_previous(path: &Path, context: Option<&str>) -> Result<BTreeMap<String, Value>> {
    let bytes = match std::fs::read(path) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(BTreeMap::new()),
        Err(error) => return Err(error.into()),
    };
    let report: Value = serde_json::from_slice(&bytes)
        .map_err(|error| format!("invalid incremental report {}: {error}", path.display()))?;
    if report["schema_version"] != 3
        || context.is_none()
        || report["context_fingerprint"].as_str() != context
    {
        println!("incremental baseline is incompatible; verifying selected cases afresh");
        return Ok(BTreeMap::new());
    }
    let rows = report["cases"]
        .as_array()
        .ok_or("incremental report has no cases array")?;
    let mut previous = BTreeMap::new();
    for row in rows {
        let name = row["name"].as_str().ok_or("incremental case has no name")?;
        if previous.insert(name.to_owned(), row.clone()).is_some() {
            return Err(format!("duplicate incremental case: {name}").into());
        }
    }
    Ok(previous)
}

fn reusable(row: &Value, fingerprint: &str) -> bool {
    row["case_fingerprint"].as_str() == Some(fingerprint)
        && matches!(row["status"].as_str(), Some("passed" | "rejected"))
}

/// Whether a result status counts as a failure of the run.
pub fn is_failure(status: &str) -> bool {
    !matches!(status, "passed" | "rejected" | "unsupported" | "ignored")
}

// Test assertions may use arbitrary panic text. Distinguish those from backend
// I/O failures without guessing from Rust's panic-message formatting.
struct ObservedBackend {
    backend: Box<dyn Backend>,
    /// Told of every backend failure, which the runner reads after the
    /// case has unwound and dropped the adapter.
    failures: std::sync::mpsc::Sender<()>,
}
impl ObservedBackend {
    fn report(&self) {
        // The runner keeps the receiver until it has classified the case.
        let _ = self.failures.send(());
    }
}
impl Backend for ObservedBackend {
    fn run_testbench(&mut self) -> Result<()> {
        self.backend.run_testbench().inspect_err(|_| self.report())
    }
    fn write(&mut self, signal: &SignalPath, payload: BigUint, mask: BigUint) -> Result<()> {
        self.backend
            .write(signal, payload, mask)
            .inspect_err(|_| self.report())
    }
    fn read(&mut self, signal: &SignalPath) -> Result<(BigUint, BigUint)> {
        self.backend.read(signal).inspect_err(|_| self.report())
    }
    fn eval_comb(&mut self) -> Result<()> {
        self.backend.eval_comb().inspect_err(|_| self.report())
    }
    fn tick(&mut self, event: &str) -> Result<()> {
        self.backend.tick(event).inspect_err(|_| self.report())
    }
    fn take_output(&mut self) -> Result<Vec<u8>> {
        self.backend.take_output().inspect_err(|_| self.report())
    }
    fn run_until(&mut self, time: u64) -> Result<()> {
        self.backend.run_until(time).inspect_err(|_| self.report())
    }
    fn run_to_finish(&mut self) -> Result<()> {
        self.backend.run_to_finish().inspect_err(|_| self.report())
    }
}

/// How a runner builds a case for a tool: a design for the process
/// adapters, and a script case as a generated testbench.
pub struct Builders<'a> {
    pub design: &'a (dyn Fn(&Design, &Path) -> Result<Box<dyn Backend>> + Sync),
    pub script: &'a (dyn Fn(&TestCase, &Path) -> Result<Box<dyn Backend>> + Sync),
}

/// Run a script case through its generated testbench. Returns the status,
/// phase and detail.
fn run_script(
    case: &TestCase,
    directory: &Path,
    four_state: bool,
    build: &(dyn Fn(&TestCase, &Path) -> Result<Box<dyn Backend>> + Sync),
) -> (&'static str, &'static str, String) {
    if case.script().four_state && !four_state {
        return ("unsupported", "compile", "four-state expectations".into());
    }
    let built = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| build(case, directory)));
    let mut backend = match built {
        Err(panic) => return ("compile_error", "compile", panic_message(panic.as_ref())),
        Ok(Err(error)) => {
            let detail = error.to_string();
            return if error.is::<CompilationRejected>() {
                if case.expectation == Expectation::CompilationError {
                    ("rejected", "compile", detail)
                } else {
                    ("compile_error", "compile", detail)
                }
            } else if error.is::<EmissionError>() {
                ("emission_error", "emission", detail)
            } else if error.is::<crate::script::sv::Unsupported>() {
                ("unsupported", "compile", detail)
            } else {
                ("compile_error", "compile", detail)
            };
        }
        Ok(Ok(backend)) => backend,
    };
    if case.expectation == Expectation::CompilationError {
        return (
            "unexpected_accept",
            "execute",
            format!("invalid design was accepted: {}", case.name),
        );
    }
    match backend.run_testbench() {
        Ok(()) => match crate::script::sv::check_run(directory) {
            Ok(()) => ("passed", "execute", String::new()),
            Err(detail) => ("mismatch", "execute", detail),
        },
        Err(error) => {
            // HDL output can contain arbitrary bytes. Decode only assertion
            // diagnostics so unrelated binary output cannot discard markers.
            let log = std::fs::read(directory.join("protocol.log")).unwrap_or_default();
            let assertions: Vec<_> = log
                .split(|byte| *byte == b'\n')
                .map(|line| line.strip_suffix(b"\r").unwrap_or(line))
                .filter_map(|line| line.trim_ascii_start().strip_prefix(b"@suite assert "))
                .map(String::from_utf8_lossy)
                .collect();
            if assertions.is_empty() {
                ("runtime_error", "execute", error.to_string())
            } else {
                ("mismatch", "execute", assertions.join("\n"))
            }
        }
    }
}

/// Run one case with `tool` and write its result row under `output`. A
/// case with a `skip` issue is reported as ignored without building it; a
/// `known_issue` is attached to the row of a case that does run.
pub fn run_case(
    case: &TestCase,
    output: &Path,
    four_state: bool,
    builders: &Builders<'_>,
    skip: Option<Value>,
    known_issue: Option<Value>,
) -> Value {
    let directory = output.join(case.name.replace("::", "/"));
    std::fs::create_dir_all(&directory).unwrap();
    if let Some(issue) = &skip {
        let mut row = case_metadata(case);
        row["status"] = json!("ignored");
        row["phase"] = json!("skip");
        row["detail"] = issue["reason"].clone();
        row["known_issue"] = issue.clone();
        std::fs::write(
            directory.join("error.log"),
            issue["reason"].as_str().unwrap(),
        )
        .unwrap();
        return write_result(&directory, row);
    }
    let script = case.script();
    if !crate::script::sv::is_native_testbench(script) {
        let (status, phase, detail) = run_script(case, &directory, four_state, builders.script);
        return finish(case, &directory, status, phase, detail, known_issue);
    }
    let (adapter_failures, failures) = std::sync::mpsc::channel();
    let mut phase = "setup";
    let mut unsupported = false;
    let mut design_index = 0;
    let mut build_error = None;
    let mut rejected = false;
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        case.run(&mut |design| {
            phase = "compile";
            if design.four_state && !four_state {
                unsupported = true;
                return Err("four-state expectations cannot be validated by this simulator".into());
            }
            let build_directory = if design_index == 0 {
                directory.clone()
            } else {
                directory.join(format!("design_{design_index}"))
            };
            design_index += 1;
            match (builders.design)(design, &build_directory) {
                Ok(backend) => {
                    phase = "execute";
                    Ok(Box::new(ObservedBackend {
                        backend,
                        failures: adapter_failures.clone(),
                    }) as Box<dyn Backend>)
                }
                Err(error) => {
                    rejected = error.is::<CompilationRejected>();
                    build_error = Some(error.to_string());
                    if error.is::<EmissionError>() {
                        phase = "emission";
                    }
                    Err(error)
                }
            }
        });
    }));
    let (status, detail) = match result {
        _ if unsupported => ("unsupported", "four-state expectations".to_owned()),
        Ok(()) if case.expectation == Expectation::CompilationError => {
            let status = if rejected {
                "rejected"
            } else if phase == "emission" {
                "emission_error"
            } else {
                "compile_error"
            };
            (
                status,
                build_error.unwrap_or_else(|| "missing compilation diagnostic".into()),
            )
        }
        Ok(()) => ("passed", String::new()),
        Err(error) => {
            let detail = panic_message(error.as_ref());
            let status = match phase {
                "emission" => "emission_error",
                "compile" => "compile_error",
                "execute" if case.expectation == Expectation::CompilationError => {
                    "unexpected_accept"
                }
                "execute" if failures.try_recv().is_err() => "mismatch",
                _ => "runtime_error",
            };
            (status, detail)
        }
    };
    finish(case, &directory, status, phase, detail, known_issue)
}

fn finish(
    case: &crate::TestCase,
    directory: &Path,
    status: &str,
    phase: &str,
    detail: String,
    known_issue: Option<Value>,
) -> Value {
    std::fs::write(directory.join("error.log"), &detail).unwrap();
    // Reports do not depend on a developer's absolute checkout/cache path.
    let absolute = std::fs::canonicalize(directory).ok();
    let portable = |text: &str| match &absolute {
        Some(absolute) => portable_text(text, &absolute.to_string_lossy()),
        None => text.to_owned(),
    };
    let mut portable_detail = portable(&detail);
    if status == "compile_error" || status == "rejected" || status == "runtime_error" {
        // Keep actual compiler diagnostics in the retained report.
        if let Ok(log) = std::fs::read_to_string(directory.join(
            if status == "compile_error" || status == "rejected" {
                "build.log"
            } else {
                "runtime.log"
            },
        )) {
            portable_detail.push('\n');
            let log = portable(&log);
            let excerpt = if status == "compile_error" {
                compiler_excerpt(&log)
            } else {
                log.chars().take(6000).collect()
            };
            portable_detail.push_str(&excerpt);
        }
    }
    portable_detail = portable_detail.chars().take(8000).collect();
    let mut row = case_metadata(case);
    row["status"] = json!(status);
    row["phase"] = json!(phase);
    row["detail"] = json!(portable_detail);
    if let Some(issue) = known_issue {
        row["known_issue"] = issue;
    }
    write_result(directory, row)
}

/// Verilator's C++ build can emit thousands of characters of make commands
/// and include traces before the first diagnostic. Keep the compiler errors
/// in the same form for verbose and quiet builds. The complete log stays in
/// the case directory.
fn compiler_excerpt(log: &str) -> String {
    const LIMIT: usize = 6000;
    let errors: Vec<_> = log
        .lines()
        .filter(|line| {
            line.contains(": error: ")
                || line.contains(": fatal error: ")
                || line.contains("internal compiler error:")
        })
        .collect();
    if errors
        .iter()
        .any(|line| line.starts_with("Vdut") && line.contains(".cpp:"))
    {
        errors.join("\n").chars().take(LIMIT).collect()
    } else {
        log.chars().take(LIMIT).collect()
    }
}

/// `text` with the case directory `absolute` written as `<case>`. Verilator
/// aligns continuation lines (`: ... note`) under the end of the source
/// location, so their padding shrinks with the path.
fn portable_text(text: &str, absolute: &str) -> String {
    const CASE: &str = "<case>";
    let shift = absolute.len().saturating_sub(CASE.len());
    text.split('\n')
        .map(|line| {
            let indent = line.len() - line.trim_start_matches(' ').len();
            if text.contains(absolute) && indent >= shift && line[indent..].starts_with(": ") {
                line[shift..].to_owned()
            } else {
                line.replace(absolute, CASE)
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn write_result(directory: &Path, row: Value) -> Value {
    std::fs::write(
        directory.join("result.json"),
        serde_json::to_string_pretty(&row).unwrap(),
    )
    .unwrap();
    let status = row["status"].as_str().unwrap();
    let name = row["name"].as_str().unwrap();
    if status == "ignored" {
        println!("{status}: {name}: {}", row["detail"].as_str().unwrap());
    } else {
        println!("{status}: {name}");
    }
    row
}

#[cfg(test)]
mod script_failure_tests {
    use super::*;

    fn binary_assertion_failure(tool: Tool) {
        let case = crate::load_group(
            "binary_failure.vtest",
            r##"(group binary_failure (category regression))
            (case output_before_assertion
              (source "binary.sv" #"
                module Top(input logic clk, output logic [7:0] value);
                  assign value = 0;
                  always_ff @(posedge clk) $display("%c", 8'hff);
                endmodule
              "#)
              (top Top) (tick clk) (assert_eq value 1))"##,
            crate::no_std_library,
        )[0];
        let directory = std::env::temp_dir().join(format!(
            "celox-binary-assertion-{}-{}",
            tool.name(),
            std::process::id()
        ));
        std::fs::create_dir_all(&directory).unwrap();
        let result = run_script(case, &directory, true, &|case, directory| {
            let frontend = crate::sv::verification::SvFrontend;
            match tool {
                Tool::Icarus => Ok(Box::new(crate::icarus::Icarus::build_script(
                    &frontend, case, directory,
                )?) as Box<dyn Backend>),
                Tool::Verilator => Ok(Box::new(crate::verilator::Verilator::build_script(
                    &frontend, case, directory,
                )?) as Box<dyn Backend>),
                Tool::Xezim => Ok(Box::new(crate::xezim::Xezim::build_script(
                    &frontend, case, directory,
                )?) as Box<dyn Backend>),
            }
        });
        let log = std::fs::read(directory.join("protocol.log")).unwrap();
        std::fs::remove_dir_all(directory).unwrap();
        assert!(log.contains(&0xff), "HDL must emit non-UTF-8 output");
        assert_eq!(result.0, "mismatch", "{result:?}");
        assert_eq!(result.1, "execute");
        assert!(result.2.contains("assert_eq value: expected 0x1, got 0x0"));
    }

    #[test]
    #[ignore = "requires live Icarus, C++ and timeout tools"]
    fn binary_assertion_failure_is_mismatch_on_icarus() {
        binary_assertion_failure(Tool::Icarus);
    }

    #[test]
    #[ignore = "requires live Verilator, C++ and timeout tools"]
    fn binary_assertion_failure_is_mismatch_on_verilator() {
        binary_assertion_failure(Tool::Verilator);
    }

    #[test]
    #[ignore = "requires live xezim and timeout tools"]
    fn binary_assertion_failure_is_mismatch_on_xezim() {
        binary_assertion_failure(Tool::Xezim);
    }
}

#[cfg(test)]
mod adapter_failure_tests {
    use super::*;

    /// A backend whose every call fails, as a broken simulator process does.
    struct Broken;

    impl Backend for Broken {
        fn write(&mut self, _: &SignalPath, _: BigUint, _: BigUint) -> Result<()> {
            Err("broken".into())
        }
        fn read(&mut self, _: &SignalPath) -> Result<(BigUint, BigUint)> {
            Err("broken".into())
        }
        fn eval_comb(&mut self) -> Result<()> {
            Err("broken".into())
        }
        fn tick(&mut self, _: &str) -> Result<()> {
            Err("broken".into())
        }
    }

    #[test]
    fn a_failing_backend_is_a_runtime_error_not_a_mismatch() {
        let case = crate::load_group(
            "adapter_failure.vtest",
            r##"(group adapter_failure (category regression))
            (case native_testbench
              (source "top.sv" #"
                module Top;
                  initial $finish;
                endmodule
              "#)
              (top Top) (run_testbench))"##,
            crate::no_std_library,
        )[0];
        let output =
            std::env::temp_dir().join(format!("celox-adapter-failure-{}", std::process::id()));
        let builders = Builders {
            design: &|_, _| Ok(Box::new(Broken) as Box<dyn Backend>),
            script: &|_, _| unreachable!("the case runs its own testbench"),
        };
        let row = run_case(case, &output, true, &builders, None, None);
        std::fs::remove_dir_all(&output).unwrap();
        assert_eq!(row["status"], "runtime_error", "{row}");
        assert_eq!(row["phase"], "execute", "{row}");
    }
}

#[cfg(test)]
mod incremental_tests {
    use super::*;

    #[test]
    fn cold_build_identity_reuses_only_the_same_complete_verifier() {
        let original = verifier_build_fingerprint("unavailable", || Some(b"verifier one".to_vec()));
        assert!(original.is_some());
        assert_eq!(
            original,
            verifier_build_fingerprint("unavailable", || Some(b"verifier one".to_vec()))
        );
        assert_ne!(
            original,
            verifier_build_fingerprint("unavailable", || Some(b"verifier two".to_vec()))
        );
        let directory = tempfile::tempdir().unwrap();
        let original = original.unwrap();
        let row = json!({"name": "case", "status": "passed", "case_fingerprint": "case-key"});
        store_cached(directory.path(), "case-key", &original, &row).unwrap();
        let path = directory.path().join("case-key.json");
        assert_eq!(read_cached(&path, Some(&original), "case"), Some(row));
        let changed =
            verifier_build_fingerprint("unavailable", || Some(b"verifier two".to_vec())).unwrap();
        assert!(read_cached(&path, Some(&changed), "case").is_none());
        assert!(read_cached(&path, None, "case").is_none());
        assert_eq!(verifier_build_fingerprint("unavailable", || None), None);
    }

    #[test]
    fn dependency_graph_identity_does_not_read_the_embedded_case_binary() {
        assert_eq!(
            verifier_build_fingerprint("complete graph", || panic!(
                "should not read the executable"
            )),
            Some("complete graph".to_string())
        );
    }

    #[test]
    fn local_reuse_is_default_and_ci_can_require_fresh_execution() {
        let args = Args::try_parse_from(["verify"]).unwrap();
        assert!(!args.fresh);
        assert!(!args.incremental);
        assert!(Args::try_parse_from(["verify", "--fresh"]).unwrap().fresh);
        assert!(Args::try_parse_from(["verify", "--fresh", "--incremental"]).is_err());
    }

    #[test]
    fn shared_cache_reuses_successes_without_a_worktree_report() {
        let directory =
            std::env::temp_dir().join(format!("celox-shared-cache-{}", std::process::id()));
        std::fs::create_dir_all(&directory).unwrap();
        let row = json!({"name": "case", "status": "passed", "case_fingerprint": "case-key", "verified_at_unix": 123});
        store_cached(&directory, "case-key", "tool-and-verifier", &row).unwrap();
        let path = directory.join("case-key.json");
        let loaded = read_cached(&path, Some("tool-and-verifier"), "case").unwrap();
        assert!(reusable(&loaded, "case-key"));
        assert_eq!(loaded["verified_at_unix"], 123);
        assert!(!reusable(&loaded, "changed-source"));
        assert!(read_cached(&path, Some("changed-tool"), "case").is_none());
        assert!(read_cached(&path, Some("tool-and-verifier"), "other-case").is_none());
        std::fs::write(&path, "interrupted write").unwrap();
        assert!(read_cached(&path, Some("tool-and-verifier"), "case").is_none());
        assert!(!directory.join("case-key.tmp").exists());
        std::fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn portable_diagnostics_do_not_depend_on_the_case_path() {
        let log = |path: &str| {
            let pad = " ".repeat(format!("%Error: {path}:6:4").len());
            format!("%Error: {path}:6:41: Illegal\n{pad}: ... note: In instance\n    6 | x\n")
        };
        let expected = log("<case>");
        for path in ["/tmp/case", "/tmp/a/much/longer/checkout/path"] {
            assert_eq!(portable_text(&log(path), path), expected);
        }
        assert_eq!(portable_text("  : kept", "/tmp/case"), "  : kept");
    }

    #[test]
    fn generated_cpp_errors_are_identical_for_verbose_and_quiet_builds() {
        let error = "Vdut___024root__0.cpp:14:19: error: missing field";
        let other = "header.hpp:4:10: fatal error: missing file";
        let expected = format!("{error}\n{other}");
        for commands in [
            "make -C obj".to_owned(),
            "g++ -I/a/long/include ".repeat(400),
        ] {
            let log = format!("{commands}\n{error}\n   14 | field\n{other}\nmake: *** Error 1");
            assert_eq!(compiler_excerpt(&log), expected);
        }
        let infrastructure = format!("{}\ntimeout during build", "command ".repeat(850));
        assert_eq!(compiler_excerpt(&infrastructure), infrastructure[..6000]);
        let hdl = "%Error: source.sv:1:2: Unknown identifier";
        assert_eq!(compiler_excerpt(hdl), hdl);
    }

    fn case(text: &str, resolver: crate::StdResolver) -> &'static TestCase {
        crate::load_group("incremental.vtest", text, resolver)[0]
    }

    const SCRIPT: &str = r#"(group incremental (category combinational))
        (case basic (source "t.veryl" (std "fixture")) (top Top)
          (modify (set a 1)) (for i (range 0 2) (do (assert_eq o (+ i 1)))))"#;

    #[test]
    fn fingerprints_ignore_case_positions_but_cover_source_stimulus_assertions_and_exclusions() {
        fn old(_: &str) -> String {
            "module Top {}".into()
        }
        fn new(_: &str) -> String {
            "module Top { var a: logic; }".into()
        }
        let original = case_fingerprint(case(SCRIPT, old), &None);
        let assert_invalidated = |changed: String| {
            assert_ne!(original, changed);
            for status in ["passed", "rejected"] {
                let cached = json!({"status": status, "case_fingerprint": original});
                assert!(reusable(&cached, &original));
                assert!(!reusable(&cached, &changed));
            }
        };
        assert_eq!(
            original,
            case_fingerprint(case(&format!("\n\n; comment\n{SCRIPT}"), old), &None)
        );
        assert_invalidated(case_fingerprint(case(SCRIPT, new), &None));
        for changed in [
            SCRIPT.replace("set a 1", "set a 2"),
            SCRIPT.replace("(+ i 1)", "(+ i 2)"),
            SCRIPT.replace("(top Top)", "(top Other)"),
        ] {
            assert_invalidated(case_fingerprint(case(&changed, old), &None));
        }
        assert_invalidated(case_fingerprint(
            case(SCRIPT, old),
            &Some(json!({"reason": "unsupported"})),
        ));
    }

    #[test]
    fn only_unchanged_successes_are_reusable() {
        for status in [
            "passed",
            "rejected",
            "mismatch",
            "emission_error",
            "compile_error",
            "runtime_error",
            "unexpected_accept",
            "ignored",
            "unsupported",
        ] {
            let row = json!({"status": status, "case_fingerprint": "current"});
            assert_eq!(
                reusable(&row, "current"),
                matches!(status, "passed" | "rejected")
            );
            assert!(!reusable(&row, "changed"));
        }
        assert!(!reusable(&json!({"status": "passed"}), "current"));
    }

    #[test]
    fn baseline_checks_context_duplicates_and_corruption() {
        let directory =
            std::env::temp_dir().join(format!("celox-incremental-baseline-{}", std::process::id()));
        std::fs::create_dir_all(&directory).unwrap();
        let path = directory.join("report.json");
        assert!(read_previous(&path, Some("current")).unwrap().is_empty());
        let row = json!({"name": "case", "status": "passed", "case_fingerprint": "case-key"});
        let mut report =
            json!({"schema_version": 3, "context_fingerprint": "current", "cases": [row]});
        std::fs::write(&path, report.to_string()).unwrap();
        assert_eq!(read_previous(&path, Some("current")).unwrap().len(), 1);
        assert!(
            read_previous(&path, Some("changed-tool-or-verifier"))
                .unwrap()
                .is_empty()
        );
        assert!(read_previous(&path, None).unwrap().is_empty());
        report["cases"] = json!([row, row]);
        std::fs::write(&path, report.to_string()).unwrap();
        assert!(read_previous(&path, Some("current")).is_err());
        std::fs::write(&path, "broken JSON").unwrap();
        assert!(read_previous(&path, Some("current")).is_err());
        std::fs::remove_dir_all(directory).unwrap();
    }
}
