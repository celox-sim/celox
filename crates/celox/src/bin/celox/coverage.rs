//! `celox coverage` subcommands: merge, report, and diff coverage databases.

use std::io::Write;
use std::path::PathBuf;
use std::process::ExitCode;

use celox::{BinReportKind, CoverItemKind, CoverageDatabase, CoverageDbDiff, CoverageReport};
use clap::{Args, Subcommand};

#[derive(Args)]
pub(crate) struct CoverageArgs {
    #[command(subcommand)]
    pub(crate) command: CoverageCommand,
}

#[derive(Subcommand)]
pub(crate) enum CoverageCommand {
    /// Merge one or more coverage database files into a single database.
    Merge(CoverageMergeArgs),
    /// Print a coverage summary or JSON report from one or more coverage databases.
    Report(CoverageReportArgs),
    /// Compare two coverage databases and show coverage deltas and bin changes.
    Diff(CoverageDiffArgs),
}

#[derive(Args)]
pub(crate) struct CoverageMergeArgs {
    /// Coverage database files to merge.
    #[arg(required = true, value_name = "FILE")]
    pub(crate) inputs: Vec<PathBuf>,
    /// Output path for the merged coverage database.
    #[arg(short, long, value_name = "FILE")]
    pub(crate) output: PathBuf,
}

#[derive(Args)]
pub(crate) struct CoverageReportArgs {
    /// Coverage database files to inspect (merged when multiple are provided).
    #[arg(required = true, value_name = "FILE")]
    pub(crate) inputs: Vec<PathBuf>,
    /// Emit `celox::CoverageReport` as pretty-printed JSON instead of text.
    #[arg(long)]
    pub(crate) json: bool,
    /// Write the report to this file instead of standard output.
    #[arg(short, long, value_name = "FILE")]
    pub(crate) output: Option<PathBuf>,
    /// Show individual bins and hit counts in text output.
    #[arg(long)]
    pub(crate) details: bool,
    /// Include only covergroups whose name contains this substring.
    #[arg(long, value_name = "PATTERN")]
    pub(crate) filter: Option<String>,
    /// Exit with a non-zero status if overall coverage is below this percentage.
    #[arg(long, value_name = "PERCENT")]
    pub(crate) min_coverage: Option<f64>,
}

#[derive(Args)]
pub(crate) struct CoverageDiffArgs {
    /// Baseline coverage database file.
    #[arg(value_name = "BASE")]
    pub(crate) base: PathBuf,
    /// Comparison coverage database file.
    #[arg(value_name = "HEAD")]
    pub(crate) head: PathBuf,
    /// Emit the diff as pretty-printed JSON instead of text.
    #[arg(long)]
    pub(crate) json: bool,
    /// Write the diff to this file instead of standard output.
    #[arg(short, long, value_name = "FILE")]
    pub(crate) output: Option<PathBuf>,
}

fn read_db(path: &std::path::Path) -> Result<CoverageDatabase, String> {
    CoverageDatabase::read_file(path)
        .map_err(|err| format!("cannot read coverage database {}: {err}", path.display()))
}

fn merge_files(inputs: &[PathBuf]) -> Result<CoverageDatabase, String> {
    let mut merged = CoverageDatabase::new();
    for path in inputs {
        let db = read_db(path)?;
        merged.merge(&db);
    }
    Ok(merged)
}

fn write_output(path: Option<&std::path::Path>, content: &str) -> Result<(), String> {
    match path {
        Some(path) => std::fs::write(path, content)
            .map_err(|err| format!("cannot write {}: {err}", path.display())),
        None => {
            let mut out = std::io::stdout().lock();
            out.write_all(content.as_bytes())
                .and_then(|()| out.flush())
                .map_err(|err| format!("failed to write output: {err}"))
        }
    }
}

pub(crate) fn format_text_report(report: &CoverageReport, details: bool) -> String {
    use std::fmt::Write as _;
    let mut out = String::new();
    let count = report.covergroups.len();
    let plural = if count == 1 { "" } else { "s" };
    let _ = writeln!(
        out,
        "Overall coverage: {:.2}% ({count} covergroup{plural})",
        report.coverage
    );
    for group in &report.covergroups {
        let _ = writeln!(out);
        let _ = writeln!(
            out,
            "Covergroup {}: {:.2}% ({}/{} bins, weight {}, goal {}%)",
            group.name, group.coverage, group.covered, group.total, group.weight, group.goal
        );
        if !group.comment.is_empty() {
            let _ = writeln!(out, "  comment: {}", group.comment);
        }
        for item in &group.items {
            let kind = match item.kind {
                CoverItemKind::Coverpoint => "coverpoint",
                CoverItemKind::Cross => "cross",
            };
            let cross_suffix = if item.kind == CoverItemKind::Cross && !item.coverpoints.is_empty()
            {
                format!(" ({})", item.coverpoints.join(" x "))
            } else {
                String::new()
            };
            let omitted = if item.omitted_bins > 0 {
                format!(", {} omitted", item.omitted_bins)
            } else {
                String::new()
            };
            let _ = writeln!(
                out,
                "  {kind} {}{cross_suffix}: {:.2}% ({}/{} bins{omitted})",
                item.name, item.coverage, item.covered, item.total
            );
            if details {
                for bin in &item.bins {
                    let tag = match bin.kind {
                        BinReportKind::Bins if bin.covered => "HIT",
                        BinReportKind::Bins => "   ",
                        BinReportKind::Default => "DEF",
                        BinReportKind::Ignore => "IGN",
                        BinReportKind::Illegal => "ILL",
                    };
                    let _ = writeln!(out, "    [{tag}] {}: {}", bin.name, bin.hits);
                }
            }
        }
    }
    out
}

pub(crate) fn format_text_diff(diff: &CoverageDbDiff) -> String {
    use std::fmt::Write as _;
    let mut out = String::new();
    let _ = writeln!(
        out,
        "Overall coverage: {:.2}% -> {:.2}% ({:+.2}%)",
        diff.base_coverage, diff.head_coverage, diff.delta
    );
    for group in &diff.covergroups {
        let base = group
            .base_coverage
            .map_or_else(|| "n/a".into(), |v| format!("{v:.2}%"));
        let head = group
            .head_coverage
            .map_or_else(|| "n/a".into(), |v| format!("{v:.2}%"));
        let _ = writeln!(
            out,
            "\nCovergroup {}: {base} -> {head} ({:+.2}%)",
            group.name, group.delta
        );
        for item in &group.items {
            let ib = item
                .base_coverage
                .map_or_else(|| "n/a".into(), |v| format!("{v:.2}%"));
            let ih = item
                .head_coverage
                .map_or_else(|| "n/a".into(), |v| format!("{v:.2}%"));
            let kind = match item.kind {
                CoverItemKind::Coverpoint => "coverpoint",
                CoverItemKind::Cross => "cross",
            };
            let _ = writeln!(
                out,
                "  {kind} {}: {ib} -> {ih} ({:+.2}%)",
                item.name, item.delta
            );
            for bin in &item.newly_covered {
                let _ = writeln!(out, "    + covered: {bin}");
            }
            for bin in &item.newly_uncovered {
                let _ = writeln!(out, "    - uncovered: {bin}");
            }
        }
    }
    out
}

pub(crate) fn run_coverage(arguments: CoverageArgs) -> Result<ExitCode, String> {
    match arguments.command {
        CoverageCommand::Merge(args) => {
            let merged = merge_files(&args.inputs)?;
            merged.write_file(&args.output).map_err(|err| {
                format!(
                    "cannot write merged coverage database {}: {err}",
                    args.output.display()
                )
            })?;
            Ok(ExitCode::SUCCESS)
        }
        CoverageCommand::Report(args) => {
            let mut db = merge_files(&args.inputs)?;
            if let Some(pattern) = &args.filter {
                db = db.filter_covergroups(pattern);
            }
            let report = db.to_report();
            let text = if args.json {
                let mut json = serde_json::to_string_pretty(&report)
                    .map_err(|err| format!("cannot serialize coverage report: {err}"))?;
                json.push('\n');
                json
            } else {
                format_text_report(&report, args.details)
            };
            write_output(args.output.as_deref(), &text)?;
            if let Some(min) = args.min_coverage
                && report.coverage + 1e-9 < min
            {
                return Ok(ExitCode::from(1));
            }
            Ok(ExitCode::SUCCESS)
        }
        CoverageCommand::Diff(args) => {
            let base = read_db(&args.base)?;
            let head = read_db(&args.head)?;
            let diff = base.diff(&head);
            let text = if args.json {
                let mut json = serde_json::to_string_pretty(&diff)
                    .map_err(|err| format!("cannot serialize coverage diff: {err}"))?;
                json.push('\n');
                json
            } else {
                format_text_diff(&diff)
            };
            write_output(args.output.as_deref(), &text)?;
            Ok(ExitCode::SUCCESS)
        }
    }
}
