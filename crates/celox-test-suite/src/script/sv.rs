//! Translate a script case into a self-checking SystemVerilog testbench.
//!
//! The testbench instantiates the case's top module as `dut`, drives its
//! input ports from testbench variables and reads every signal through a
//! hierarchical reference. Script values become `logic signed` variables wide
//! enough that no computation in the case overflows, so the unbounded script
//! arithmetic carries over unchanged. A failed assertion prints a line that
//! starts with `@suite assert` and ends the run with `$fatal`; success reaches
//! `$finish` (after `$celox_suite_finish` under Icarus).
//!
//! The timing of an untimed case follows the process adapters: a write takes
//! effect at the next settle, which advances time by one step; a tick drives
//! the event port to its inactive and then its active level, settling after
//! each, and restores a level that was neither.
//!
//! A timed case settles without advancing time: Icarus resumes from a
//! read/write synchronization callback, Verilator from a clocking event in
//! the observed region, and xezim once a program has run in the reactive
//! region. Its script begins with `run_until` or
//! `run_to_finish`, so the design's time-zero processes have run before the
//! testbench touches it. `run_until` drains its target timestamp before the
//! next script operation. The checks after `run_to_finish` run in a `final`
//! block, only when the script reached that operation and the design ended the
//! run with `$finish`; a design still running at `RUN_UNTIL_LIMIT` fails.

use super::ast::{Actual, Expr, Op, RUN_UNTIL_LIMIT, ScriptCase, Sequence, Stmt, StmtKind, Value};
use super::sexpr::Pos;
use crate::SignalPath;
use num_traits::{Signed, ToPrimitive};
use std::collections::BTreeMap;
use std::fmt::Write;

/// A top-level input port of the design under test.
#[derive(Clone, Debug)]
pub struct Port {
    pub name: String,
    /// The width of the port, or of one element of an array port.
    pub width: usize,
    /// The declared bounds of a one-dimensional unpacked array port.
    pub array: Option<Bounds>,
}

/// The declared `[left:right]` bounds of an unpacked array.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Bounds {
    pub left: i64,
    pub right: i64,
}

impl Bounds {
    /// `[0:count-1]`, as Veryl declares an array of `count` elements.
    pub fn ascending(count: usize) -> Self {
        Self {
            left: 0,
            right: count as i64 - 1,
        }
    }

    /// The indices from left to right. A script value holds the leftmost
    /// element in its least significant bits.
    pub fn indices(self) -> Vec<i64> {
        if self.left <= self.right {
            (self.left..=self.right).collect()
        } else {
            (self.right..=self.left).rev().collect()
        }
    }

    pub fn count(self) -> usize {
        self.left.abs_diff(self.right) as usize + 1
    }
}

/// What the generator needs to know about the compiled design.
#[derive(Clone, Debug)]
pub struct DesignInfo {
    pub top: String,
    pub inputs: Vec<Port>,
    /// Output ports, left unconnected.
    pub outputs: Vec<String>,
    /// Event ports and whether they are active on a rising edge.
    pub edges: BTreeMap<String, bool>,
    /// The widest signal anywhere in the design.
    pub max_width: usize,
    /// Values of the top module's parameters, set on the instance.
    pub parameters: Vec<(String, u64)>,
    /// Top-level unpacked arrays: element width and bounds. A script reads
    /// one as a packed value with element 0 in the least significant bits.
    pub arrays: BTreeMap<String, (usize, Bounds)>,
}

/// The name of the generated testbench module.
pub const TESTBENCH_TOP: &str = "celox_suite_tb";

/// Starts the line a generated testbench prints for `expect_output`, after a
/// newline of its own: the hex-encoded expected text, then its location.
const OUTPUT_MARKER: &str = "@suite output ";
/// Checked against the complete log, after all design final procedures run.
const FINAL_OUTPUT_MARKER: &str = "@suite final_output ";

/// The line a generated testbench prints, after a newline of its own, once
/// the whole script has run.
const END_MARKER: &str = "@suite end";

/// The line a generated timed testbench prints, after a newline of its own,
/// when the script reaches `run_to_finish`: from there the design may end
/// the run.
const FINISHING_MARKER: &str = "@suite finishing";

fn hex_encode(text: &[u8]) -> String {
    text.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// Whether a line is a simulator's own notice of a `$finish` call, which is
/// not output of the design: Verilator prints `- FILE:LINE: Verilog $finish`
/// and Icarus Verilog `FILE:LINE: $finish called at TIME (UNIT)`.
fn is_finish_notice(line: &str) -> bool {
    // `FILE:LINE`
    let located = |text: &str| {
        text.rsplit_once(':')
            .is_some_and(|(file, line)| !file.is_empty() && line.parse::<usize>().is_ok())
    };
    if let Some(location) = line
        .strip_prefix("- ")
        .and_then(|rest| rest.strip_suffix(": Verilog $finish"))
    {
        return located(location);
    }
    if let Some((location, rest)) = icarus_finish_notice(line) {
        return located(location) && rest.ends_with(')');
    }
    false
}

fn icarus_finish_notice(line: &str) -> Option<(&str, &str)> {
    let (location, rest) = line.split_once(": $finish")?;
    let rest = if let Some(rest) = rest.strip_prefix('(') {
        let (argument, rest) = rest.split_once(')')?;
        if argument.parse::<u8>().ok()? > 2 {
            return None;
        }
        rest
    } else {
        rest
    };
    Some((location, rest.strip_prefix(" called at ")?))
}

/// Whether `line` is a simulator's notice of a `$finish` in one of the
/// simulation's source files `sources` (canonical paths): a design may print a
/// line of the same shape, which is its output.
fn is_source_finish_notice(line: &str, sources: &[String]) -> bool {
    is_finish_notice(line)
        && notice_file(line).is_some_and(|file| sources.iter().any(|source| source == file))
}

/// The file a `$finish` notice names.
fn notice_file(line: &str) -> Option<&str> {
    let location = match line.strip_prefix("- ") {
        Some(rest) => rest.strip_suffix(": Verilog $finish")?,
        None => icarus_finish_notice(line)?.0,
    };
    Some(location.rsplit_once(':')?.0)
}

/// Check the log of a generated testbench that ran in `directory` with
/// [`check_output`]. The simulators' `$finish` notices name the sources
/// staged there.
pub fn check_run(directory: &std::path::Path) -> Result<(), String> {
    let log = std::fs::read(directory.join("protocol.log")).unwrap_or_default();
    let sources: Vec<String> = std::fs::read_dir(directory)
        .map(|entries| {
            entries
                .filter_map(|entry| entry.ok())
                .map(|entry| {
                    entry
                        .path()
                        .canonicalize()
                        .unwrap_or_else(|_| entry.path())
                        .to_string_lossy()
                        .into_owned()
                })
                .filter(|name| name.ends_with(".sv") || name.ends_with(".v"))
                .collect()
        })
        .unwrap_or_default();
    check_output(&log, &sources)
}

/// Locate a simulator notice even when a partial `$write` precedes it.
fn source_finish_notice_start(line: &[u8], sources: &[String]) -> Option<usize> {
    sources
        .iter()
        .flat_map(|source| [source.clone(), format!("- {source}")])
        .filter(|prefix| !prefix.is_empty())
        .filter_map(|prefix| {
            line.windows(prefix.len())
                .enumerate()
                .filter(|(_, window)| *window == prefix.as_bytes())
                .map(|(at, _)| at)
                .find(|&at| {
                    std::str::from_utf8(&line[at..])
                        .ok()
                        .is_some_and(|suffix| is_source_finish_notice(suffix, sources))
                })
        })
        .min()
}

/// `text` without the simulators' `$finish` notices for `sources`.
fn design_output(text: &[u8], sources: &[String]) -> Vec<u8> {
    let mut output = Vec::new();
    for chunk in text.split_inclusive(|byte| *byte == b'\n') {
        let line = chunk.strip_suffix(b"\n").unwrap_or(chunk);
        if let Some(at) = source_finish_notice_start(line, sources) {
            output.extend_from_slice(&line[..at]);
        } else {
            output.extend_from_slice(chunk);
        }
    }
    output
}

/// Check a generated testbench's stdout. The script must have run to its
/// end: a design's `$finish` can end some simulators' runs early without a
/// failure. Before that, the text before each `expect_output` marker, since
/// the previous one, must equal the text the marker encodes. A simulator
/// may complete the time slot of a design's `$finish`, so the script can
/// still reach its end: a `$finish` notice for one of `sources` before the
/// script reached `run_to_finish` fails the run.
pub fn check_output(log: &[u8], sources: &[String]) -> Result<(), String> {
    fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
        haystack
            .windows(needle.len())
            .position(|window| window == needle)
    }
    // Final procedures have no defined order (9.2.3). Defer final output
    // expectations until the subprocess has returned, independent of where
    // its generated final block printed the expectation and end markers.
    let final_separator = format!("\n{FINAL_OUTPUT_MARKER}");
    let mut complete = log.to_vec();
    let mut final_markers = Vec::new();
    while let Some(at) = find(&complete, final_separator.as_bytes()) {
        let start = at + final_separator.len();
        let end = complete[start..]
            .iter()
            .position(|&b| b == b'\n')
            .map(|offset| start + offset)
            .ok_or("unterminated final output marker")?;
        final_markers.push(complete[start..end].to_vec());
        complete.drain(at..=end);
    }
    if !final_markers.is_empty() {
        let end_marker = format!("\n{END_MARKER}\n");
        let end = find(&complete, end_marker.as_bytes())
            .ok_or("the simulation ended before the script did")?;
        complete.drain(end..end + end_marker.len());
        for marker in final_markers {
            complete.extend_from_slice(format!("\n{OUTPUT_MARKER}").as_bytes());
            complete.extend_from_slice(&marker);
            complete.push(b'\n');
        }
        complete.extend_from_slice(end_marker.as_bytes());
    }
    let log = complete.as_slice();
    let finishing = format!("\n{FINISHING_MARKER}\n");
    let (log, finishing_at) = match find(log, finishing.as_bytes()) {
        // The simulator's notice follows the marker on a line of its own;
        // drop it before splicing, or it would join a partial last line.
        Some(at) => (
            [
                &log[..at],
                &design_output(&log[at + finishing.len()..], sources)[..],
            ]
            .concat(),
            at,
        ),
        None => (log.to_vec(), log.len()),
    };
    let log = log.as_slice();
    let Some(end) = find(log, format!("\n{END_MARKER}\n").as_bytes()) else {
        return Err("the simulation ended before the script did".into());
    };
    let early_finish = log[..finishing_at.min(end)]
        .split(|byte| *byte == b'\n')
        .any(|line| source_finish_notice_start(line, sources).is_some());
    if early_finish {
        return Err("the design called $finish before the script reached run_to_finish".into());
    }
    let separator = format!("\n{OUTPUT_MARKER}");
    let mut rest = &log[..end];
    while let Some(at) = find(rest, separator.as_bytes()) {
        let output = &rest[..at];
        let marker = &rest[at + separator.len()..];
        let end = marker
            .iter()
            .position(|byte| *byte == b'\n')
            .ok_or("unterminated output marker")?;
        let marker_text =
            std::str::from_utf8(&marker[..end]).map_err(|_| "non-ASCII output marker")?;
        let (hex, location) = marker_text
            .split_once(' ')
            .ok_or("output marker without a location")?;
        let expected = (0..hex.len())
            .step_by(2)
            .map(|i| {
                hex.get(i..i + 2)
                    .and_then(|d| u8::from_str_radix(d, 16).ok())
            })
            .collect::<Option<Vec<_>>>()
            .ok_or("malformed output marker")?;
        let output = design_output(output, sources);
        if output != expected {
            return Err(format!(
                "{location}: expect_output: expected {expected:?}, got {output:?}"
            ));
        }
        rest = &marker[end + 1..];
    }
    Ok(())
}

/// Why a case has no generated testbench.
#[derive(Debug)]
pub struct Unsupported(pub String);

impl std::fmt::Display for Unsupported {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Unsupported {}

/// Whether the case only runs the design's own native testbench, which needs
/// no generated one.
pub fn is_native_testbench(case: &ScriptCase) -> bool {
    matches!(case.body.as_slice(), [stmt] if stmt.kind == StmtKind::RunTestbench)
}

struct Generator<'a> {
    case: &'a ScriptCase,
    design: &'a DesignInfo,
    width: usize,
    out: String,
    indent: usize,
    temps: usize,
    /// Whether the case is timed: the design runs its own processes, and
    /// settling synchronizes with the scheduler without advancing time.
    timed: bool,
    /// Generating the checks after `run_to_finish`, which run in a `final`
    /// block: time cannot advance there, and the state is final.
    in_final: bool,
    /// The script's top-level bindings, declared at module scope so the
    /// checks after `run_to_finish`, in their own block, still see them.
    declarations: Vec<String>,
}

fn path_text(path: &SignalPath) -> String {
    let mut text = String::from("dut");
    for instance in &path.instances {
        text.push('.');
        text.push_str(&instance.name);
        if let Some(index) = instance.index {
            let _ = write!(text, "[{index}]");
        }
    }
    let _ = write!(text, ".{}", path.name);
    text
}

fn path_label(path: &SignalPath) -> String {
    path_text(path)["dut.".len()..].to_string()
}

/// Escape text for use inside a `$display` format string.
fn literal_text(text: &str) -> String {
    text.replace('%', "%%")
}

fn sv_string(text: &str) -> String {
    let mut quoted = String::from("\"");
    for c in text.chars() {
        match c {
            '"' => quoted.push_str("\\\""),
            '\\' => quoted.push_str("\\\\"),
            '\n' => quoted.push_str("\\n"),
            c => quoted.push(c),
        }
    }
    quoted.push('"');
    quoted
}

fn walk_expr(expr: &Expr, visit: &mut impl FnMut(&Expr)) {
    visit(expr);
    if let Expr::Op(_, operands) = expr {
        for operand in operands {
            walk_expr(operand, visit);
        }
    }
}

fn walk_stmt(stmt: &Stmt, visit: &mut impl FnMut(&Expr)) {
    match &stmt.kind {
        StmtKind::Set(_, e) | StmtKind::Let(_, e) | StmtKind::Update(_, e) => walk_expr(e, visit),
        StmtKind::Tick(_, e) | StmtKind::Assert(e, _) => walk_expr(e, visit),
        StmtKind::AssertEq(actual, e, _) => {
            if let Actual::Expr(actual) = actual {
                walk_expr(actual, visit);
            }
            walk_expr(e, visit);
        }
        StmtKind::Modify(body) | StmtKind::Block(body) => {
            body.iter().for_each(|s| walk_stmt(s, visit))
        }
        StmtKind::For(_, sequence, body) => {
            match sequence {
                Sequence::Range(a, b, c) => {
                    walk_expr(a, visit);
                    walk_expr(b, visit);
                    if let Some(c) = c {
                        walk_expr(c, visit);
                    }
                }
                Sequence::List(items) => items.iter().flatten().for_each(|e| walk_expr(e, visit)),
            }
            body.iter().for_each(|s| walk_stmt(s, visit));
        }
        StmtKind::If(c, then, otherwise) => {
            walk_expr(c, visit);
            walk_stmt(then, visit);
            if let Some(otherwise) = otherwise {
                walk_stmt(otherwise, visit);
            }
        }
        StmtKind::RunUntil(e) => walk_expr(e, visit),
        StmtKind::Eval
        | StmtKind::RunTestbench
        | StmtKind::RunToFinish
        | StmtKind::ExpectOutput(_) => {}
    }
}

fn reads(exprs: &[&Expr]) -> bool {
    let mut found = false;
    for expr in exprs {
        walk_expr(expr, &mut |e| found |= matches!(e, Expr::Get(_)));
    }
    found
}

/// Signal checks execute in the adapter's final block, whose order relative to
/// design finals is unspecified (9.2.3). Only a small, demonstrably read-only
/// subset of design finals is safe alongside them. Output expectations instead
/// run against the complete subprocess log and need no such restriction.
#[cfg(feature = "external")]
pub(crate) fn validate_final_signal_reads(
    case: &ScriptCase,
    sources: &[String],
) -> Result<(), Unsupported> {
    let Some(after) = case.split_at_finish().1 else {
        return Ok(());
    };
    let signal_checks = after.iter().any(|stmt| {
        let mut reads = matches!(stmt.kind, StmtKind::AssertEq(Actual::Signal(_), ..));
        walk_stmt(stmt, &mut |expr| reads |= matches!(expr, Expr::Get(_)));
        reads
    });
    if !signal_checks {
        return Ok(());
    }
    let unsafe_final = || {
        Unsupported(format!(
            "{}: signal reads after run_to_finish require design finals to only print \
             literals or simulation time; final ordering is unspecified (IEEE 1800-2023 9.2.3). \
             Use expect_output to check results after all finals complete",
            case.name
        ))
    };
    // Inspect the emitted SV, including macros shared across source files. This
    // also covers finals in sources translated from another frontend.
    let mut pp = celox_sv_syntax::Preprocessor::new(celox_sv_syntax::Options {
        includes: celox_sv_syntax::IncludePolicy::Ignore,
        ..Default::default()
    });
    let mut tokens = Vec::new();
    for (index, source) in sources.iter().enumerate() {
        tokens.extend(
            pp.preprocess(source, format!("source_{index}.sv"))
                .map_err(|_| unsafe_final())?
                .tokens,
        );
    }
    if !tokens
        .iter()
        .any(|token| token.kind == celox_sv_syntax::TokenKind::Identifier && token.text == "final")
    {
        return Ok(());
    }
    let syntax = celox_sv_syntax::Declarations::from_tokens(pp.sources, tokens)
        .map_err(|_| unsafe_final())?;
    use celox_sv_syntax::{ExprKind, ProcedureKind, StatementKind};
    let literal_or_time = |id| {
        let mut expr = syntax.expression(id);
        while let ExprKind::Group(inner) = expr.kind {
            expr = syntax.expression(inner);
        }
        match &expr.kind {
            ExprKind::Literal(_) => true,
            // Bare function names may call functions without parentheses, so
            // even an ordinary identifier is not proven read-only here.
            ExprKind::Name(name) => {
                matches!(name.spelling.as_str(), "$time" | "$stime" | "$realtime")
            }
            ExprKind::Call {
                expression,
                arguments,
            } if arguments.is_empty() => {
                matches!(&syntax.expression(*expression).kind, ExprKind::Name(name)
                    if matches!(name.spelling.as_str(), "$time" | "$stime" | "$realtime"))
            }
            _ => false,
        }
    };
    let mut pending: Vec<_> = syntax
        .procedures
        .iter()
        .filter(|procedure| procedure.kind == ProcedureKind::Final)
        .map(|procedure| procedure.body)
        .collect();
    while let Some(id) = pending.pop() {
        match &syntax.statement(id).kind {
            StatementKind::Empty => {}
            StatementKind::Block { items, .. } => pending.extend(items),
            StatementKind::Expression(id) => {
                let ExprKind::Call {
                    expression,
                    arguments,
                } = &syntax.expression(*id).kind
                else {
                    return Err(unsafe_final());
                };
                let ExprKind::Name(name) = &syntax.expression(*expression).kind else {
                    return Err(unsafe_final());
                };
                if !matches!(name.spelling.as_str(), "$display" | "$write")
                    || !arguments
                        .iter()
                        .all(|arg| arg.value.is_some_and(literal_or_time))
                {
                    return Err(unsafe_final());
                }
            }
            _ => return Err(unsafe_final()),
        }
    }
    Ok(())
}

/// The widest testbench value: Verilator multiplies signed values of at
/// most 4096 bits (`VL_MULS_MAX_WORDS`).
const MAX_VALUE_WIDTH: usize = 4096;

/// The width reserved for values built by shifts of run-time amounts, so
/// that twice it (plus a margin) stays within `MAX_VALUE_WIDTH`.
const DYNAMIC_SHIFT_WIDTH: usize = (MAX_VALUE_WIDTH - 64) / 2;

/// A width that holds every value the case computes: twice the widest
/// signal or literal (so a product of two fits), plus constant shifts.
fn value_width(case: &ScriptCase, design: &DesignInfo) -> Result<usize, Unsupported> {
    let literal = |e: &Expr| match e {
        Expr::Literal(value) => value.payload.to_usize().map(|v| v.min(1 << 14)),
        _ => None,
    };
    let mut widest = design.max_width.max(64);
    let mut multiplies = false;
    for stmt in &case.body {
        walk_stmt(stmt, &mut |e| match e {
            Expr::Op(Op::Mul | Op::Pow, _) => multiplies = true,
            Expr::Literal(value) => {
                widest = widest.max(value.payload.bits() as usize + 1);
                widest = widest.max(value.mask.bits() as usize + 1);
            }
            // Constant shifts, concatenations and replications widen the
            // widest value by their own amount.
            Expr::Op(Op::Shl, operands) => match literal(&operands[1]) {
                Some(amount) => widest = widest.max(design.max_width.max(64) + amount),
                // A shift by a run-time amount can build a value much wider
                // than any signal (a case may pack a sequence into one value).
                None => widest = widest.max(DYNAMIC_SHIFT_WIDTH),
            },
            // An unpacked array read whole is one wide value.
            Expr::Get(path) if path.instances.is_empty() => {
                if let Some((width, bounds)) = design.arrays.get(&path.name) {
                    widest = widest.max(width * bounds.count());
                }
            }
            Expr::Op(Op::Cat, operands) => {
                let total: usize = operands
                    .chunks(2)
                    .filter_map(|pair| literal(&pair[0]))
                    .sum();
                widest = widest.max(total);
            }
            Expr::Op(Op::Rep, operands) => {
                if let (Some(count), Some(width)) = (literal(&operands[0]), literal(&operands[1])) {
                    widest = widest.max(count * width);
                }
            }
            _ => {}
        });
    }
    // Twice the widest value when the case multiplies, so that a product
    // of two still fits.
    let factor = if multiplies { 2 } else { 1 };
    let width = (factor * widest + 64).div_ceil(64) * 64;
    if width > MAX_VALUE_WIDTH {
        return Err(Unsupported(format!(
            "{} needs {width}-bit testbench values; the limit is {MAX_VALUE_WIDTH}",
            case.name
        )));
    }
    Ok(width)
}

impl Generator<'_> {
    fn line(&mut self, text: impl AsRef<str>) {
        for _ in 0..self.indent {
            self.out.push_str("  ");
        }
        self.out.push_str(text.as_ref());
        self.out.push('\n');
    }

    fn temp(&mut self) -> String {
        self.temps += 1;
        format!("t{}", self.temps)
    }

    fn where_(&self, pos: Pos) -> String {
        format!("{} at {pos}", self.case.name)
    }

    fn literal(&self, value: &Value) -> String {
        let n = self.width;
        if value.is_known() {
            let magnitude = value.payload.magnitude();
            if value.payload.is_negative() {
                format!("(-{n}'sh{magnitude:x})")
            } else {
                format!("{n}'sh{magnitude:x}")
            }
        } else {
            let bits = value.payload.bits().max(value.mask.bits()).max(1);
            // A leading 0: a leftmost x or z digit would extend to the width.
            let mut text = format!("{n}'sb0");
            for bit in (0..bits).rev() {
                text.push(match (value.payload.bit(bit), value.mask.bit(bit)) {
                    (false, false) => '0',
                    (true, false) => '1',
                    (true, true) => 'x',
                    (false, true) => 'z',
                });
            }
            text
        }
    }

    fn boolean(&self, condition: String) -> String {
        format!("$signed({}'({condition}))", self.width)
    }

    fn mask(&self, width: &str) -> String {
        format!("(({}'sd1 <<< ({width})) - {}'sd1)", self.width, self.width)
    }

    fn expr(&mut self, expr: &Expr) -> String {
        let n = self.width;
        match expr {
            Expr::Literal(value) => self.literal(value),
            Expr::Var(name) => format!("v_{name}"),
            Expr::Get(path) => {
                let value = match self.design.arrays.get(&path.name) {
                    // Element 0 in the least significant bits.
                    Some((_, bounds)) if path.instances.is_empty() => {
                        let base = path_text(path);
                        let elements: Vec<String> = bounds
                            .indices()
                            .into_iter()
                            .rev()
                            .map(|i| format!("{base}[{i}]"))
                            .collect();
                        format!("$signed({n}'({{{}}}))", elements.join(", "))
                    }
                    _ => format!("$signed({n}'({{{}}}))", path_text(path)),
                };
                if self.case.four_state {
                    value
                } else {
                    let what = format!("{} reads {}", self.case.name, path_label(path));
                    format!("suite_read({value}, {})", sv_string(&what))
                }
            }
            Expr::Op(op, operands) => {
                let args: Vec<String> = operands.iter().map(|e| self.expr(e)).collect();
                let fold = |symbol: &str| format!("({})", args.join(&format!(" {symbol} ")));
                match op {
                    Op::Add => fold("+"),
                    Op::Sub if args.len() == 1 => format!("(-{})", args[0]),
                    Op::Sub => fold("-"),
                    Op::Mul => fold("*"),
                    Op::Div => fold("/"),
                    Op::Rem => fold("%"),
                    Op::Pow => fold("**"),
                    Op::And => fold("&"),
                    Op::Or => fold("|"),
                    Op::Xor => fold("^"),
                    Op::Not => format!("(~{})", args[0]),
                    Op::Shl => format!("({} <<< {})", args[0], args[1]),
                    Op::Shr => format!("({} >>> {})", args[0], args[1]),
                    Op::Eq => self.boolean(format!("{} === {}", args[0], args[1])),
                    Op::Ne => self.boolean(format!("{} !== {}", args[0], args[1])),
                    Op::Lt => self.boolean(format!("{} < {}", args[0], args[1])),
                    Op::Le => self.boolean(format!("{} <= {}", args[0], args[1])),
                    Op::Gt => self.boolean(format!("{} > {}", args[0], args[1])),
                    Op::Ge => self.boolean(format!("{} >= {}", args[0], args[1])),
                    Op::LogicNot => self.boolean(format!("{} == 0", args[0])),
                    Op::LogicAnd | Op::LogicOr => {
                        let symbol = if *op == Op::LogicAnd { "&&" } else { "||" };
                        let terms: Vec<String> =
                            args.iter().map(|a| format!("({a} != 0)")).collect();
                        self.boolean(terms.join(&format!(" {symbol} ")))
                    }
                    Op::Cond => format!("(({} != 0) ? {} : {})", args[0], args[1], args[2]),
                    Op::Min | Op::Max => {
                        let symbol = if *op == Op::Min { "<" } else { ">" };
                        args[1..].iter().fold(args[0].clone(), |acc, a| {
                            format!("(({acc} {symbol} {a}) ? {acc} : {a})")
                        })
                    }
                    Op::Trunc => format!("({} & {})", args[1], self.mask(&args[0])),
                    Op::Sext => {
                        let sign = format!("({n}'sd1 <<< (({}) - 1))", args[0]);
                        format!(
                            "((({} & {}) ^ {sign}) - {sign})",
                            args[1],
                            self.mask(&args[0])
                        )
                    }
                    Op::Slice => format!(
                        "(({} >>> {}) & {})",
                        args[0],
                        args[2],
                        self.mask(&format!("({}) - ({}) + 1", args[1], args[2]))
                    ),
                    Op::Bit => format!("(({} >>> {}) & {n}'sd1)", args[0], args[1]),
                    Op::Cat => {
                        let mut result = format!("{n}'sd0");
                        for pair in args.chunks(2) {
                            result = format!(
                                "(({result} <<< ({})) | ({} & {}))",
                                pair[0],
                                pair[1],
                                self.mask(&pair[0])
                            );
                        }
                        result
                    }
                    Op::Rep => format!("rep({}, {}, {})", args[0], args[1], args[2]),
                    Op::FourState => format!("fourstate({}, {})", args[0], args[1]),
                    Op::Payload => format!("payload({})", args[0]),
                    Op::XMask => format!("xmask({})", args[0]),
                    Op::Known => self.boolean(format!("!$isunknown({})", args[0])),
                    Op::Popcount => format!("$signed({n}'($countones({})))", args[0]),
                    Op::Bitlen => format!("bitlen({})", args[0]),
                }
            }
        }
    }

    fn fail(&mut self, pos: Pos, format: &str, args: &[String]) {
        let message = format!(
            "@suite assert {}: {format}",
            literal_text(&self.where_(pos))
        );
        let mut call = sv_string(&message);
        for arg in args {
            call.push_str(", ");
            call.push_str(arg);
        }
        self.line(format!("$display({call});"));
        self.line(format!(
            "$fatal(1, {});",
            sv_string(&literal_text(&self.where_(pos)))
        ));
    }

    fn require_known(&mut self, value: &str, pos: Pos, what: &str) {
        self.line(format!("if ($isunknown({value})) begin"));
        self.indent += 1;
        self.fail(pos, &literal_text(&format!("{what} has unknown bits")), &[]);
        self.indent -= 1;
        self.line("end");
    }

    fn settle_for(&mut self, exprs: &[&Expr]) {
        if reads(exprs) && !self.in_final {
            self.line("settle();");
        }
    }

    fn block(&mut self, stmts: &[Stmt]) -> Result<(), Unsupported> {
        self.block_at(stmts, false)
    }

    /// `stmts` as a block. The bindings of the script's top level
    /// (`top_level`) are module-scope variables; a nested block's are local
    /// to it.
    fn block_at(&mut self, stmts: &[Stmt], top_level: bool) -> Result<(), Unsupported> {
        self.line("begin");
        self.indent += 1;
        let mut opened = 0;
        for stmt in stmts {
            if let StmtKind::Let(name, value) = &stmt.kind {
                // The value is computed before the new variable is in
                // scope: `(let v (+ v 1))` reads the outer `v`.
                self.settle_for(&[value]);
                let value = self.expr(value);
                let temp = self.temp();
                let w = self.width - 1;
                self.line("begin");
                self.indent += 1;
                self.line(format!("logic signed [{w}:0] {temp};"));
                self.line(format!("{temp} = {value};"));
                if top_level {
                    let declaration = format!("logic signed [{w}:0] v_{name};");
                    if !self.declarations.contains(&declaration) {
                        self.declarations.push(declaration);
                    }
                    self.line(format!("v_{name} = {temp};"));
                    self.indent -= 1;
                    self.line("end");
                } else {
                    self.line("begin");
                    self.indent += 1;
                    opened += 2;
                    self.line(format!("logic signed [{w}:0] v_{name};"));
                    self.line(format!("v_{name} = {temp};"));
                }
            } else {
                self.stmt(stmt)?;
            }
        }
        for _ in 0..opened {
            self.indent -= 1;
            self.line("end");
        }
        self.indent -= 1;
        self.line("end");
        Ok(())
    }

    fn write(&mut self, path: &SignalPath, value: &Expr, pos: Pos) -> Result<(), Unsupported> {
        self.settle_for(&[value]);
        let value = self.expr(value);
        let input = self
            .design
            .inputs
            .iter()
            .find(|port| path.instances.is_empty() && port.name == path.name)
            .cloned();
        let array = path.instances.is_empty() && self.design.arrays.contains_key(&path.name);
        if array && input.as_ref().is_none_or(|port| port.array.is_none()) {
            return Err(Unsupported(format!(
                "{}: writes to the unpacked array {}",
                self.where_(pos),
                path.name
            )));
        }
        let target = if input.is_some() {
            format!("i_{}", path.name)
        } else {
            path_text(path)
        };
        let temp = self.temp();
        self.line("begin");
        self.indent += 1;
        self.line(format!("logic signed [{}:0] {temp};", self.width - 1));
        self.line(format!("{temp} = {value};"));
        self.line(format!("if ({temp} < 0) begin"));
        self.indent += 1;
        self.fail(
            pos,
            &literal_text(&format!(
                "cannot write a negative value to {}",
                path_label(path)
            )),
            &[],
        );
        self.indent -= 1;
        self.line("end");
        match input.and_then(|port| port.array.map(|bounds| (port.width, bounds))) {
            Some((width, bounds)) => {
                for (position, index) in bounds.indices().into_iter().enumerate() {
                    self.line(format!(
                        "{target}[{index}] = {temp}[{}:{}];",
                        (position + 1) * width - 1,
                        position * width
                    ));
                }
            }
            None => self.line(format!("{target} = {temp};")),
        }
        self.line("settled = 0;");
        self.indent -= 1;
        self.line("end");
        Ok(())
    }

    fn stmt(&mut self, stmt: &Stmt) -> Result<(), Unsupported> {
        let pos = stmt.pos;
        match &stmt.kind {
            StmtKind::Set(path, value) => self.write(path, value, pos)?,
            StmtKind::Eval => self.line("settle_now();"),
            StmtKind::Modify(body) => {
                self.block(body)?;
                self.line("settle_now();");
            }
            StmtKind::Tick(event, count) => {
                let Some(rising) = self.design.edges.get(event) else {
                    return Err(Unsupported(format!(
                        "{}: no event port `{event}`",
                        self.where_(pos)
                    )));
                };
                let rising = u8::from(*rising);
                self.settle_for(&[count]);
                let count = self.expr(count);
                self.require_known(&count, pos, "tick count");
                self.line(format!("repeat ({count}) begin"));
                self.indent += 1;
                self.line("settle();");
                self.line(format!("original = i_{event};"));
                self.line(format!("i_{event} = 1'b{};", 1 - rising));
                self.line("#1;");
                self.line(format!("i_{event} = 1'b{rising};"));
                self.line("#1;");
                self.line(format!("if (original !== 1'b{rising}) begin"));
                self.indent += 1;
                self.line(format!("i_{event} = original;"));
                self.line("#1;");
                self.indent -= 1;
                self.line("end");
                self.indent -= 1;
                self.line("end");
            }
            StmtKind::AssertEq(actual, expected, message) => {
                let actual_expr;
                let (label, actual) = match actual {
                    Actual::Signal(path) => {
                        actual_expr = Expr::Get(path.clone());
                        (path_label(path), &actual_expr)
                    }
                    Actual::Expr(expr) => ("expression".to_string(), expr),
                };
                self.settle_for(&[actual, expected]);
                let (actual, expected) = (self.expr(actual), self.expr(expected));
                let note = message
                    .as_deref()
                    .map(|m| format!(" ({})", literal_text(m)))
                    .unwrap_or_default();
                let label = literal_text(&label);
                self.line(format!("expected = {expected};"));
                self.line(format!("actual = {actual};"));
                self.line("if (expected < 0) begin");
                self.indent += 1;
                self.fail(pos, "expected value is negative; use (trunc WIDTH v)", &[]);
                self.indent -= 1;
                self.line("end");
                self.line("if (actual !== expected) begin");
                self.indent += 1;
                self.fail(
                    pos,
                    &format!("assert_eq {label}: expected 0x%0h, got 0x%0h{note}"),
                    &["expected".into(), "actual".into()],
                );
                self.indent -= 1;
                self.line("end");
            }
            StmtKind::Assert(Expr::Op(Op::Eq, operands), message) => {
                self.settle_for(&[&operands[0], &operands[1]]);
                let (left, right) = (self.expr(&operands[0]), self.expr(&operands[1]));
                self.line(format!("expected = {right};"));
                self.line(format!("actual = {left};"));
                self.line("if (actual !== expected) begin");
                self.indent += 1;
                let message = literal_text(message.as_deref().unwrap_or("assertion failed"));
                self.fail(
                    pos,
                    &format!("{message}: 0x%0h != 0x%0h"),
                    &["actual".into(), "expected".into()],
                );
                self.indent -= 1;
                self.line("end");
            }
            StmtKind::Assert(condition, message) => {
                self.settle_for(&[condition]);
                let condition = self.expr(condition);
                self.require_known(&condition, pos, "assertion");
                self.line(format!("if ({condition} == 0) begin"));
                self.indent += 1;
                self.fail(
                    pos,
                    &literal_text(message.as_deref().unwrap_or("assertion failed")),
                    &[],
                );
                self.indent -= 1;
                self.line("end");
            }
            StmtKind::Let(..) => unreachable!("handled by block"),
            StmtKind::Update(name, value) => {
                self.settle_for(&[value]);
                let value = self.expr(value);
                self.line(format!("v_{name} = {value};"));
            }
            StmtKind::For(names, Sequence::Range(start, end, step), body) => {
                let name = &names[0];
                let w = self.width - 1;
                let step = step.clone().unwrap_or(Expr::Literal(Value::known(1)));
                self.settle_for(&[start, end, &step]);
                let (start, end, step) = (self.expr(start), self.expr(end), self.expr(&step));
                let (start_var, end_var, step_var) = (self.temp(), self.temp(), self.temp());
                // The bounds are computed before the loop variable is in scope.
                self.line("begin");
                self.indent += 1;
                self.line(format!(
                    "logic signed [{w}:0] {start_var}, {end_var}, {step_var};"
                ));
                self.line(format!("{start_var} = {start};"));
                self.line(format!("{end_var} = {end};"));
                self.line(format!("{step_var} = {step};"));
                self.require_known(
                    &format!("{{{start_var}, {end_var}, {step_var}}}"),
                    pos,
                    "range",
                );
                self.line(format!("if ({step_var} == 0) begin"));
                self.indent += 1;
                self.fail(pos, "range step is zero", &[]);
                self.indent -= 1;
                self.line("end");
                self.line("begin");
                self.indent += 1;
                self.line(format!("logic signed [{w}:0] v_{name};"));
                self.line(format!(
                    "for (v_{name} = {start_var}; ({step_var} > 0) ? (v_{name} < {end_var}) : (v_{name} > {end_var}); v_{name} = v_{name} + {step_var})"
                ));
                self.block(body)?;
                self.indent -= 1;
                self.line("end");
                self.indent -= 1;
                self.line("end");
            }
            StmtKind::For(names, Sequence::List(items), body) => {
                // Every item is evaluated before the first iteration.
                let w = self.width - 1;
                self.line("begin");
                self.indent += 1;
                let mut temps = Vec::new();
                for tuple in items {
                    let mut row = Vec::new();
                    for _ in tuple {
                        let temp = self.temp();
                        self.line(format!("logic signed [{w}:0] {temp};"));
                        row.push(temp);
                    }
                    temps.push(row);
                }
                for (tuple, row) in items.iter().zip(&temps) {
                    let refs: Vec<&Expr> = tuple.iter().collect();
                    self.settle_for(&refs);
                    for (item, temp) in tuple.iter().zip(row) {
                        let value = self.expr(item);
                        self.line(format!("{temp} = {value};"));
                    }
                }
                for row in &temps {
                    self.line("begin");
                    self.indent += 1;
                    for (name, temp) in names.iter().zip(row) {
                        self.line(format!("logic signed [{w}:0] v_{name};"));
                        let _ = temp;
                    }
                    for (name, temp) in names.iter().zip(row) {
                        self.line(format!("v_{name} = {temp};"));
                    }
                    self.block(body)?;
                    self.indent -= 1;
                    self.line("end");
                }
                self.indent -= 1;
                self.line("end");
            }
            StmtKind::If(condition, then, otherwise) => {
                self.settle_for(&[condition]);
                let condition = self.expr(condition);
                self.require_known(&condition, pos, "condition");
                self.line(format!("if ({condition} != 0)"));
                self.block(std::slice::from_ref(then))?;
                if let Some(otherwise) = otherwise {
                    self.line("else");
                    self.block(std::slice::from_ref(otherwise))?;
                }
            }
            StmtKind::Block(body) => self.block(body)?,
            StmtKind::RunTestbench => {
                return Err(Unsupported(format!(
                    "{}: run_testbench inside a scripted case",
                    self.where_(pos)
                )));
            }
            StmtKind::RunUntil(time) => {
                if self.in_final {
                    return Err(Unsupported(format!(
                        "{}: run_until after run_to_finish",
                        self.where_(pos)
                    )));
                }
                self.settle_for(&[time]);
                let time = self.expr(time);
                self.require_known(&time, pos, "time");
                self.line("settle_now();");
                // The time is scaled to picoseconds in a 64-bit time.
                self.line(format!(
                    "if ({time} < 0 || {time} > {}'sd{RUN_UNTIL_LIMIT}) begin",
                    self.width
                ));
                self.indent += 1;
                self.fail(pos, "time %0d is out of range", std::slice::from_ref(&time));
                self.indent -= 1;
                self.line("end");
                let temp = self.temp();
                self.line("begin");
                self.indent += 1;
                self.line(format!("time {temp};"));
                self.line(format!("{temp} = time'({time}) * 1000;"));
                // The settle steps stay inside the current time unit.
                self.line(format!("if ({temp} / 1000 < $time / 1000) begin"));
                self.indent += 1;
                self.fail(
                    pos,
                    "run_until %0d: the simulation is already at %0d",
                    &[format!("{temp} / 1000"), "$time / 1000".into()],
                );
                self.indent -= 1;
                self.line("end");
                self.line(format!("if ({temp} > $time) #({temp} - $time);"));
                self.line("settle_now();");
                self.indent -= 1;
                self.line("end");
            }
            StmtKind::RunToFinish => {
                return Err(Unsupported(format!(
                    "{}: run_to_finish inside a block",
                    self.where_(pos)
                )));
            }
            StmtKind::ExpectOutput(text) => {
                // HDL cannot read back its own output, so the harness checks
                // it: the marker closes the output so far, which must equal
                // the hex-encoded text (see `check_output`). The marker
                // follows everything the design printed at this time.
                if self.timed && !self.in_final {
                    self.line("settle();");
                }
                let marker = if self.in_final {
                    FINAL_OUTPUT_MARKER
                } else {
                    OUTPUT_MARKER
                };
                self.line(format!(
                    "$write(\"\\n{marker}{} {}\\n\");",
                    hex_encode(text),
                    sv_string(&literal_text(&self.where_(pos))).trim_matches('"')
                ));
            }
        }
        Ok(())
    }
}

/// The program that settles a timed testbench under xezim. Program code runs
/// in the reactive region set, which the scheduler reaches only once the
/// active region set is empty, NBA updates and the events they cause included
/// (IEEE 1800-2023 4.5, 24.3.1). The testbench's request is a design event,
/// so the acknowledgement follows the design's whole reaction to the stimulus
/// before it; a bare `#0` would resume in the reactive set before the design
/// reacts. A level-sensitive wait (9.4.3) also handles a request issued
/// before the program starts. In xezim 0.12.0, an explicit `@(request)`
/// here can miss the next request in the same time slot.
const XEZIM_SETTLER: &str = r#"`ifdef CELOX_SUITE_XEZIM
program celox_suite_settler (input int request, output int ack);
  initial forever begin
    wait (request != ack);
    ack = request;
  end
endprogram
`endif
"#;

/// Generate the testbench for `case`. Every event the script ticks must be an
/// input port listed in `design.edges`.
pub fn testbench(case: &ScriptCase, design: &DesignInfo) -> Result<String, Unsupported> {
    if is_native_testbench(case) {
        return Err(Unsupported(format!(
            "{} runs the design's own testbench",
            case.name
        )));
    }
    let width = value_width(case, design)?;
    let mut generator = Generator {
        case,
        design,
        width,
        out: String::new(),
        indent: 2,
        temps: 0,
        timed: case.is_timed(),
        in_final: false,
        declarations: Vec::new(),
    };
    let mut needs_settler = generator.timed;
    let (body, final_checks) = if generator.timed {
        let (before_finish, after_finish) = case.split_at_finish();
        generator.block_at(before_finish, true)?;
        needs_settler = after_finish.is_none() || !before_finish.is_empty();
        if after_finish.is_some() {
            // Only the design's `$finish` may end the run from here; the
            // delay keeps an idle design from ending it by running out of
            // events, which would also run the final checks.
            generator.line(format!("$write(\"\\n{FINISHING_MARKER}\\n\");"));
            generator.line("suite_reached_finish = 1;");
            if needs_settler {
                generator.line("settle_now();");
            }
            // One picosecond past the limit, so a `$finish` due exactly at
            // the limit runs first rather than in the same time slot.
            generator.line(format!("#(64'd{});", RUN_UNTIL_LIMIT * 1000 + 1));
            generator.line("suite_timed_out = 1;");
            generator
                .line("$display(\"@suite assert the design did not finish after run_to_finish\");");
            generator.line("$fatal(1, \"the design did not finish\");");
        }
        let body = std::mem::take(&mut generator.out);
        let final_checks = match after_finish {
            Some(after) => {
                generator.in_final = true;
                generator.block_at(after, true)?;
                Some(std::mem::take(&mut generator.out))
            }
            None => None,
        };
        (body, final_checks)
    } else {
        generator.block(&case.body)?;
        (std::mem::take(&mut generator.out), None)
    };
    let timed = generator.timed;
    let declarations = std::mem::take(&mut generator.declarations);
    let w = width - 1;
    let mut out = String::new();
    let _ = writeln!(out, "// Generated from {} by celox-test-suite.", case.name);
    // Script values are deliberately wider than the signals they meet.
    let _ = writeln!(out, "/* verilator lint_off WIDTH */");
    if needs_settler {
        out.push_str(XEZIM_SETTLER);
    }
    let _ = writeln!(out, "module {TESTBENCH_TOP};");
    if timed {
        let _ = writeln!(out, "  timeunit 1ps;");
        let _ = writeln!(out, "  timeprecision 1ps;");
    }
    // A two-state run starts every input at zero. The Icarus harness zeroes
    // storage and Verilator starts it at zero; xezim does neither for these.
    for port in &design.inputs {
        let range = port
            .array
            .map(|bounds| format!(" [{}:{}]", bounds.left, bounds.right))
            .unwrap_or_default();
        let zero = match (case.four_state, port.array) {
            (true, _) => "",
            (false, None) => "\n`ifdef CELOX_SUITE_XEZIM\n    = '0\n`endif\n   ",
            (false, Some(_)) => "\n`ifdef CELOX_SUITE_XEZIM\n    = '{default: '0}\n`endif\n   ",
        };
        let _ = writeln!(
            out,
            "  logic [{}:0] i_{}{range}{zero};",
            port.width.max(1) - 1,
            port.name
        );
    }
    let connections: Vec<String> = design
        .inputs
        .iter()
        .map(|port| format!(".{0}(i_{0})", port.name))
        .chain(design.outputs.iter().map(|name| format!(".{name}()")))
        .collect();
    let parameters = if design.parameters.is_empty() {
        String::new()
    } else {
        let values: Vec<String> = design
            .parameters
            .iter()
            .map(|(name, value)| format!(".{name}({value})"))
            .collect();
        format!(" #({})", values.join(", "))
    };
    let _ = writeln!(
        out,
        "  {}{parameters} dut ({});",
        design.top,
        connections.join(", ")
    );
    for declaration in &declarations {
        let _ = writeln!(out, "  {declaration}");
    }
    if final_checks.is_some() {
        // The final checks run only when the script reached the finish
        // operation and the design, not the deadline, ended the run.
        let _ = writeln!(out, "  bit suite_reached_finish = 0;");
        let _ = writeln!(out, "  bit suite_timed_out = 0;");
    }
    // Two-state runs zero every variable at start-up, so "settled" must
    // mean 1: zero and X both ask for a settle before the first read.
    let _ = writeln!(out, "  logic settled;");
    let _ = writeln!(out, "  logic original;");
    let _ = writeln!(out, "  logic signed [{w}:0] expected, actual;");
    let _ = writeln!(
        out,
        r#"
  task automatic settle_now;
    #1;
    settled = 1;
  endtask

  task automatic settle;
    if (settled !== 1'b1) settle_now();
  endtask

  function automatic logic signed [{w}:0] fourstate(input logic signed [{w}:0] p, input logic signed [{w}:0] m);
    // In xezim 0.11.7 an indexed write to the function result turns Z into X.
    // Assemble the packed value from whole-vector assignments to preserve both states.
    fourstate = '0;
    for (int i = 0; i < {width}; i++)
      fourstate = {{m[i] ? (p[i] ? 1'bx : 1'bz) : p[i], fourstate[{w}:1]}};
  endfunction

  function automatic logic signed [{w}:0] payload(input logic signed [{w}:0] v);
    for (int i = 0; i < {width}; i++) payload[i] = (v[i] === 1'bz) ? 1'b0 : ((v[i] === 1'bx) ? 1'b1 : v[i]);
  endfunction

  function automatic logic signed [{w}:0] xmask(input logic signed [{w}:0] v);
    for (int i = 0; i < {width}; i++) xmask[i] = (v[i] === 1'bx) || (v[i] === 1'bz);
  endfunction

  // A two-state read. Icarus and Verilator hold no unknown bits in a
  // two-state run, but xezim starts some variables at X: reading one fails
  // the run rather than letting comparisons and conditions decide on X.
  function automatic logic signed [{w}:0] suite_read(input logic signed [{w}:0] v, input string what);
`ifdef CELOX_SUITE_XEZIM
    if ($isunknown(v)) begin
      $display("@suite assert %s with unknown bits in a two-state run", what);
      $fatal(1, "%s with unknown bits", what);
    end
`endif
    return v;
  endfunction

  function automatic logic signed [{w}:0] bitlen(input logic signed [{w}:0] v);
    bitlen = 0;
    for (int i = 0; i < {width}; i++) if (v[i]) bitlen = i + 1;
  endfunction

  function automatic logic signed [{w}:0] rep(input logic signed [{w}:0] n, input logic signed [{w}:0] w, input logic signed [{w}:0] v);
    rep = 0;
    for (int i = 0; i < n; i++) rep = (rep <<< w) | (v & (({width}'sd1 <<< w) - 1));
  endfunction

  initial begin"#
    );
    if !timed && !case.four_state {
        // Let Xezim deliver the declared zero inputs before the first host
        // write, without advancing the simulated time or creating a clock edge.
        out.push_str("\n`ifdef CELOX_SUITE_XEZIM\n    #0;\n`endif\n");
    }
    out.push_str(&body);
    let end = format!(
        "    $write(\"\\n{END_MARKER}\\n\");\n`ifdef CELOX_SUITE_ICARUS\n    $celox_suite_finish;\n`endif\n"
    );
    match final_checks {
        Some(checks) => {
            // The design ends the simulation; the checks run in its wake.
            out.push_str("  end\n\n  final begin\n");
            out.push_str("    if (!suite_reached_finish || suite_timed_out) begin\n");
            out.push_str("      $display(\"@suite assert run_to_finish was not reached or the design did not finish\");\n    end else begin\n");
            out.push_str(&checks);
            out.push_str(&end);
            out.push_str("    end\n  end\nendmodule\n");
        }
        None => {
            out.push_str(&end);
            out.push_str("    $finish;\n  end\nendmodule\n");
        }
    }
    if timed {
        // Settling waits until the scheduler has run everything due at the
        // current time, without advancing it: Icarus resumes from a
        // read/write synchronization callback, Verilator from a clocking
        // event sampled in the observed region, and xezim from the
        // acknowledgement of `XEZIM_SETTLER`.
        out = out.replace(
            "  task automatic settle_now;\n    #1;\n    settled = 1;\n  endtask",
            r#"`ifdef CELOX_SUITE_XEZIM
  int suite_request = 0;
  int suite_ack;
  celox_suite_settler suite_settler (suite_request, suite_ack);
`else
  bit suite_progress = 0;
`ifndef CELOX_SUITE_ICARUS
  clocking suite_settled @(suite_progress);
    input #0 progress = suite_progress;
  endclocking
`endif
`endif
  task automatic settle_now;
`ifdef CELOX_SUITE_XEZIM
    suite_request++;
    while (suite_ack != suite_request) @(suite_ack);
`elsif CELOX_SUITE_ICARUS
    suite_progress = 0;
    $celox_suite_settle(suite_progress);
    wait (suite_progress);
`else
    suite_progress <= ~suite_progress;
    @(suite_settled);
`endif
    settled = 1;
  endtask"#,
        );
    }
    if !needs_settler {
        // A script that only waits for finish drives no stimulus. Do not
        // introduce a live auxiliary program: it would prevent implicit
        // completion of the design's program initial procedures (24.3).
        out = out.replace(
            "  celox_suite_settler suite_settler (suite_request, suite_ack);\n",
            "",
        );
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finish_notices_are_not_design_output() {
        let sources = vec!["/stage/source_0.sv".to_string()];
        for log in [
            b"done\n/stage/source_0.sv:3: $finish called at 5 (1ns)\n".as_slice(),
            b"done\n- /stage/source_0.sv:3: Verilog $finish\n",
        ] {
            assert_eq!(design_output(log, &sources), b"done\n");
        }
        for printed in [
            b"\x80\xffsource_0.sv:3: $finish called at 5 (1ns)\n".as_slice(),
            b"source_0.sv:3: $finish called at 5 (1ns)\n",
            b"/elsewhere/source_0.sv:3: $finish called at 5 (1ns)\n",
        ] {
            assert_eq!(design_output(printed, &sources), printed);
        }
    }

    #[test]
    fn a_design_finish_before_run_to_finish_fails_the_run() {
        let sources = vec!["/stage/source_0.sv".to_string()];
        let notice = "/stage/source_0.sv:3: $finish called at 5 (1ns)\n";
        let early = format!("{notice}\n@suite end\n");
        assert!(check_output(early.as_bytes(), &sources).is_err());
        let finishing =
            format!("\n@suite finishing\n{notice}a\n@suite output 61 here\n\n@suite end\n");
        assert_eq!(check_output(finishing.as_bytes(), &sources), Ok(()));
        let late = format!("\n@suite finishing\n{notice}a\n@suite output 62 here\n\n@suite end\n");
        assert!(check_output(late.as_bytes(), &sources).is_err());
    }

    #[test]
    fn a_partial_line_before_run_to_finish_keeps_the_notice_apart() {
        let sources = vec!["/stage/source_0.sv".to_string()];
        let notice = "/stage/source_0.sv:3: $finish called at 5 (1ns)\n";
        let log = format!(
            "partial\n@suite finishing\n{notice}\n@suite output 7061727469616c here\n\n@suite end\n"
        );
        assert_eq!(check_output(log.as_bytes(), &sources), Ok(()));
    }

    #[test]
    fn final_output_is_checked_after_all_final_procedures() {
        for (prefix, middle, suffix) in [
            ("before:", "final", ""),
            ("before:", "", "final"),
            ("before:", "fi", "nal"),
        ] {
            let log = format!(
                "{prefix}\n@suite finishing\n{middle}\n@suite final_output 6265666f72653a66696e616c here\n\n@suite end\n{suffix}"
            );
            assert_eq!(check_output(log.as_bytes(), &[]), Ok(()), "{log}");
            let wrong = log.replace("6265666f72653a66696e616c", "77726f6e67");
            assert!(check_output(wrong.as_bytes(), &[]).is_err());
        }
        for notice in [
            "- /stage/source.sv:3: Verilog $finish\n",
            "/stage/source.sv:3: $finish called at 5 (1ns)\n",
        ] {
            let log = format!(
                "\n@suite finishing\nbefore:{notice}\n@suite final_output 6265666f72653a66696e616c here\n\n@suite end\nfinal"
            );
            assert_eq!(
                check_output(log.as_bytes(), &["/stage/source.sv".into()]),
                Ok(())
            );
        }
        let log = b"\n@suite finishing\n\n@suite final_output 66696e616c here\nfinal";
        assert!(check_output(log, &[]).is_err());
        let text = testbench(
            &case("(run_to_finish) (expect_output \"final\")"),
            &design(),
        )
        .unwrap();
        assert!(text.contains("@suite final_output 66696e616c "));
        assert!(!text.contains("program celox_suite_settler"));
        assert!(!text.contains("celox_suite_settler suite_settler"));
    }

    #[test]
    fn top_level_bindings_are_module_variables_for_the_final_checks() {
        let text = testbench(
            &case("(run_until 0) (let expected 5) (run_to_finish) (assert_eq o expected)"),
            &design(),
        )
        .unwrap();
        assert!(text.contains("  logic signed [127:0] v_expected;\n"));
        assert!(text.contains("    v_expected = t"));
        assert!(
            text.contains("final begin\n    if (!suite_reached_finish || suite_timed_out) begin\n")
        );
        assert!(text.contains("suite_reached_finish = 1;"));
        assert!(text.contains("run_to_finish was not reached or the design did not finish"));
        assert!(!text.contains("forever #"));
    }

    #[test]
    fn run_until_rejects_times_outside_the_shared_range() {
        let text = testbench(&case("(run_until 5)"), &design()).unwrap();
        assert!(text.contains(&format!("> 128'sd{RUN_UNTIL_LIMIT}) begin")));
        assert!(text.contains("time %0d is out of range"));
    }

    fn case(text: &str) -> ScriptCase {
        let source = format!(
            "(group g (category operators)) (case t (source \"test.veryl\" \"\") (top Top) {text})"
        );
        super::super::ast::group(&source).unwrap().1.remove(0)
    }

    fn design() -> DesignInfo {
        DesignInfo {
            top: "Top".into(),
            inputs: vec![
                Port {
                    name: "clk".into(),
                    width: 1,
                    array: None,
                },
                Port {
                    name: "a".into(),
                    width: 8,
                    array: None,
                },
            ],
            outputs: vec!["o".into()],
            edges: BTreeMap::from([("clk".into(), true)]),
            max_width: 8,
            parameters: Vec::new(),
            arrays: BTreeMap::new(),
        }
    }

    #[test]
    fn drives_inputs_ticks_events_and_checks_values() {
        let text = testbench(
            &case("(modify (set a 5)) (tick clk 2) (assert_eq o (+ 5 1))"),
            &design(),
        )
        .unwrap();
        assert!(text.contains("Top dut (.clk(i_clk), .a(i_a), .o());"));
        assert!(text.contains("i_a = t1;"));
        assert!(text.contains("repeat (128'sh2) begin"));
        assert!(text.contains("actual = suite_read($signed(128'({dut.o})), \"g::t reads o\");"));
        assert!(text.contains("@suite assert g::t at"));
        assert!(text.contains("$finish;"));
    }

    #[test]
    fn sets_the_top_parameters_on_the_instance() {
        let mut info = design();
        info.parameters = vec![("N".into(), 4), ("P".into(), 205)];
        let text = testbench(&case("(eval)"), &info).unwrap();
        assert!(text.contains("Top #(.N(4), .P(205)) dut ("));
    }

    #[test]
    fn checks_the_output_before_each_marker() {
        let text = testbench(&case(r#"(tick clk) (expect_output "a\nb")"#), &design()).unwrap();
        assert!(text.contains(r#"$write("\n@suite output 610a62 g::t at"#));
        assert!(text.contains(r#"$write("\n@suite end\n");"#));
        let log = "a\nb\n@suite output 610a62 here\n\n@suite output  there\n\n@suite end\nfinish\n";
        assert_eq!(check_output(log.as_bytes(), &[]), Ok(()));
        assert_eq!(
            check_output(b"a\n@suite output 610a62 here\n\n@suite end\n", &[]),
            Err("here: expect_output: expected [97, 10, 98], got [97]".into())
        );
        // A design's $finish ended the run before the script did.
        assert_eq!(
            check_output(b"a\nb\n@suite output 610a62 here\n", &[]),
            Err("the simulation ended before the script did".into())
        );
    }

    #[test]
    fn checks_non_utf8_output_without_replacement() {
        assert_eq!(
            check_output(
                b"\x80\xff\0\n@suite output 80ff00 here\n\n@suite end\n",
                &[]
            ),
            Ok(())
        );
        assert!(
            check_output(
                b"\xef\xbf\xbd\xff\0\n@suite output 80ff00 here\n\n@suite end\n",
                &[]
            )
            .is_err()
        );
        let text = testbench(
            &case("(tick clk) (expect_output (bytes 128 255 0))"),
            &design(),
        )
        .unwrap();
        assert!(text.contains("@suite output 80ff00"));
    }

    #[test]
    fn xezim_starts_two_state_inputs_at_zero_and_settles_timed_cases_in_a_program() {
        let untimed = testbench(&case("(tick clk)"), &design()).unwrap();
        assert!(
            untimed
                .contains("  logic [7:0] i_a\n`ifdef CELOX_SUITE_XEZIM\n    = '0\n`endif\n   ;\n")
        );
        assert!(!untimed.contains("program celox_suite_settler"));
        let four_state = testbench(&case("(four_state) (tick clk)"), &design()).unwrap();
        assert!(four_state.contains("  logic [7:0] i_a;\n"));
        // Only a two-state read rejects unknown bits, and only under xezim.
        let read = testbench(&case("(assert_eq o 1)"), &design()).unwrap();
        assert!(read.contains("suite_read($signed(128'({dut.o})), \"g::t reads o\")"));
        assert!(read.contains(
            "`ifdef CELOX_SUITE_XEZIM\n    if ($isunknown(v)) begin\n      $display(\"@suite assert %s with unknown bits in a two-state run\", what);"
        ));
        let read = testbench(&case("(four_state) (assert_eq o 1)"), &design()).unwrap();
        assert!(read.contains("actual = $signed(128'({dut.o}));"));
        let timed = testbench(&case("(run_until 0) (assert_eq o 1)"), &design()).unwrap();
        assert!(timed.contains("program celox_suite_settler (input int request, output int ack);"));
        assert!(timed.contains("celox_suite_settler suite_settler (suite_request, suite_ack);"));
        assert!(timed.contains(
            "    while (suite_ack != suite_request) @(suite_ack);\n`elsif CELOX_SUITE_ICARUS"
        ));
    }

    #[test]
    fn rejects_unknown_events() {
        assert!(testbench(&case("(tick rst)"), &design()).is_err());
    }
}
