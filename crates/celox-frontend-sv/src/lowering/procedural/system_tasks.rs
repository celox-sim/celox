//! System task statements: how a task reports, and its message template
//! and arguments.

use super::*;

/// How a system task statement reports.
pub(in crate::lowering) enum SystemTaskKind {
    /// `$display` and `$write`, with the radix of their `b`, `o` and `h`
    /// variants (`d` otherwise).
    Print(RuntimeEventKind, char),
    /// `$finish` and `$stop`, with their event kind.
    Control(RuntimeEventKind),
    /// `$error`, `$warning`, `$info`: a message, then execution continues.
    Message(Severity),
    /// `$fatal`: a message, then the simulation ends with an error.
    Fatal,
    /// Veryl's assertion calls: eagerly evaluate every argument, then report
    /// only if the condition fails. These are not standard SV assertions.
    Assertion(RuntimeEventKind),
}

impl SystemTaskKind {
    pub(in crate::lowering) fn is_fatal(&self) -> bool {
        self.event_kind().is_fatal()
    }

    pub(in crate::lowering) fn event_kind(&self) -> RuntimeEventKind {
        match *self {
            Self::Print(kind, _) | Self::Control(kind) | Self::Assertion(kind) => kind,
            Self::Message(severity) => RuntimeEventKind::Report(severity),
            Self::Fatal => RuntimeEventKind::Report(Severity::Fatal),
        }
    }
}

/// Where a report is written, from the span of its task call.
pub(in crate::lowering) fn report_location(
    site: Option<&sv::ir::SourceSpan>,
) -> Option<ReportLocation> {
    site.map(|site| ReportLocation {
        file: site.logical_path.display().to_string(),
        line: site.line,
    })
}

/// How a task reports, for the tasks that report: `$readmemh`/`$readmemb`
/// load memory instead, the analyzer rewrites `$printtimescale` into a
/// `$display`, and `$exit` outside a program block does nothing.
pub(in crate::lowering) fn system_task_kind(task: sv::ir::SystemTask) -> Option<SystemTaskKind> {
    use sv::ir::SystemTask;
    Some(match task {
        SystemTask::Display(radix) => {
            SystemTaskKind::Print(RuntimeEventKind::Display, radix.letter())
        }
        SystemTask::Write(radix) => SystemTaskKind::Print(RuntimeEventKind::Write, radix.letter()),
        SystemTask::Finish => SystemTaskKind::Control(RuntimeEventKind::Finish),
        SystemTask::Stop => SystemTaskKind::Control(RuntimeEventKind::Stop),
        SystemTask::Severity(severity) => SystemTaskKind::Message(match severity {
            sv::ir::Severity::Error => Severity::Error,
            sv::ir::Severity::Warning => Severity::Warning,
            sv::ir::Severity::Info => Severity::Info,
        }),
        SystemTask::Fatal => SystemTaskKind::Fatal,
        SystemTask::Assert => SystemTaskKind::Assertion(RuntimeEventKind::Report(Severity::Fatal)),
        SystemTask::AssertContinue => {
            SystemTaskKind::Assertion(RuntimeEventKind::Report(Severity::Error))
        }
        SystemTask::Monitor(_)
        | SystemTask::Fmonitor(_)
        | SystemTask::MonitorOn
        | SystemTask::MonitorOff
        | SystemTask::Strobe(_)
        | SystemTask::Fstrobe(_)
        | SystemTask::Readmem(_)
        | SystemTask::Sreadmem(_)
        | SystemTask::Writemem(_)
        | SystemTask::WritememContainer(..)
        | SystemTask::Fclose
        | SystemTask::Fflush
        | SystemTask::Fdisplay(_)
        | SystemTask::Fwrite(_)
        | SystemTask::Pla(_)
        | SystemTask::Printtimescale
        | SystemTask::Queue(_)
        | SystemTask::Timeformat
        | SystemTask::SetCoverageDbName
        | SystemTask::LoadCoverageDb
        | SystemTask::AssertOn
        | SystemTask::AssertOff
        | SystemTask::Exit
        | SystemTask::SdfAnnotate
        | SystemTask::SdfPath
        | SystemTask::Vcd(_) => return None,
    })
}

/// Only the first argument is evaluated. The analyzer has resolved the
/// remaining fields, including any instance name, to their literal values.
pub(in crate::lowering) fn sdf_arguments(
    args: &[sv::ir::SystemTaskArg<sv::ir::Expr>],
) -> Option<(&sv::ir::SystemTaskArg<sv::ir::Expr>, Vec<String>)> {
    use sv::ir::SystemTaskArg;
    let (first, fields) = args.split_first()?;
    let strings = fields
        .iter()
        .map(|arg| match arg {
            SystemTaskArg::Str(text) => Some(text.clone()),
            SystemTaskArg::Empty => Some(String::new()),
            SystemTaskArg::Expr(_) => None,
        })
        .collect::<Option<_>>()?;
    Some((first, strings))
}

/// A module path publishes its delay table as a result slot so relocation
/// points the annotator at each instance's own storage. No call is issued.
pub(in crate::lowering) fn sdf_path_site<A>(
    process: usize,
    id: A,
    width: usize,
    strings: Vec<String>,
) -> celox_design::HostRequestSite<A> {
    celox_design::HostRequestSite {
        process: celox_design::SiteProcess::own(process),
        kind: celox_design::HostRequestKind::Sdf,
        operation: 1,
        args: Vec::new(),
        results: vec![celox_design::HostRequestValue {
            id,
            width,
            signed: false,
            is_string: false,
            value_kind: celox_design::ValueKind::Bits,
            float_precision: None,
        }],
        strings,
        scope: None,
        home: None,
    }
}

/// The conversions of `template` that take an argument, in order
/// (IEEE 1800-2023 21.2.1.2): flags, a width and a precision may precede
/// each.
pub(in crate::lowering) fn format_conversions(template: &str) -> Vec<char> {
    let mut conversions = Vec::new();
    let mut chars = template.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch != '%' {
            continue;
        }
        while chars
            .next_if(|ch| matches!(ch, '-' | '+' | ' ' | '#' | '0'))
            .is_some()
        {}
        while chars.next_if(char::is_ascii_digit).is_some() {}
        if chars.next_if_eq(&'.').is_some() {
            while chars.next_if(char::is_ascii_digit).is_some() {}
        }
        if let Some(spec) = chars.next()
            && "bBoOhHxXdDiIcCsStTeEfFgGpPvVuUzZ".contains(spec)
        {
            conversions.push(spec);
        }
    }
    conversions
}

/// Capture the resolved strength for `%v` and scale `%t` operands. A system task
/// argument is self-determined (IEEE 1800-2023 11.6.1, 21.2.1), so the
/// operand of the analyzer's scaling `value * factor` keeps its own width
/// and signedness. A `string` value has no time value, and Celox would print
/// its storage handle: it is rejected, as Verilator rejects it, while Icarus
/// prints the conversion unformatted.
pub(in crate::lowering) fn prepare_format_operands(
    module: &mut ProcModule<'_>,
    template: Option<&str>,
    values: &mut [sv::ir::SystemTaskArg<sv::ir::Expr>],
    site: Option<&sv::ir::SourceSpan>,
) -> Result<(), sv::AnalyzerError> {
    let Some(template) = template else {
        return Ok(());
    };
    for (index, spec) in format_conversions(template).into_iter().enumerate() {
        if matches!(spec, 'v' | 'V') {
            let Some(sv::ir::SystemTaskArg::Expr(expr)) = values.get_mut(index) else {
                return Err(unsupported("expected a scalar argument for %v (21.2.1.4)"));
            };
            if !matches!(expr, sv::ir::Expr::Ident(_) | sv::ir::Expr::Select { .. }) {
                return Err(unsupported("expected a scalar reference for %v (21.2.1.4)"));
            }
            let width = sv_expr_natural_width(
                &module.typed_calls(expr),
                module.variables,
                module.name_to_id,
                module.constants,
                module.parameter_types,
            );
            if width.is_some_and(|n| n > 1) {
                module.warn(crate::FrontendWarningKind::VectorStrengthFormat, site);
            }
            if let Some(bits) = strength_format::operand(module, expr, false) {
                *expr = bits;
            } else if width != Some(1) {
                return Err(unsupported(
                    "expected a scalar or packed vector reference for %v (21.2.1.4)",
                ));
            }
        }
    }
    prepare_time_operands_with(
        Some(template),
        values,
        |expr| module.expr_is_string(expr),
        |left| {
            if module.expr_float_precision(left).is_some() {
                return None;
            }
            let width = sv_expr_natural_width(
                &module.typed_calls(left),
                module.variables,
                module.name_to_id,
                module.constants,
                module.parameter_types,
            )?;
            Some((width, module.expr_signed(left)))
        },
    )
}

pub(in crate::lowering) fn prepare_time_operands_with(
    template: Option<&str>,
    values: &mut [sv::ir::SystemTaskArg<sv::ir::Expr>],
    is_string: impl Fn(&sv::ir::Expr) -> bool,
    integral_shape: impl Fn(&sv::ir::Expr) -> Option<(usize, bool)>,
) -> Result<(), sv::AnalyzerError> {
    let Some(template) = template else {
        return Ok(());
    };
    for (index, spec) in format_conversions(template).into_iter().enumerate() {
        if matches!(spec, 't' | 'T')
            && let Some(sv::ir::SystemTaskArg::Expr(expr)) = values.get_mut(index)
        {
            if is_string(expr) {
                return Err(unsupported("string operand of a %t conversion"));
            }
            // The analyzer scales a %t value as `value * factor`.
            if let sv::ir::Expr::Binary {
                left,
                op: sv::ir::BinaryOp::Mul,
                ..
            } = expr
            {
                if is_string(left) {
                    return Err(unsupported("string operand of a %t conversion"));
                }
                if let Some((width, signed)) = integral_shape(left) {
                    **left = sv::ir::Expr::Resize {
                        expr: left.clone(),
                        width,
                        signed,
                    };
                }
            }
        }
    }
    Ok(())
}

/// The message template and value arguments of a system task: a leading
/// string literal is the template. `$fatal` first takes a finish number.
/// A `$display` or `$write` argument without a conversion of its own is
/// displayed in the task's radix, directly after the previous one (IEEE
/// 1800-2023 21.2.1.1). A severity task's message has the syntax of
/// `$display` (20.10), so its arguments convert the same way in decimal.
pub(in crate::lowering) fn system_task_template(
    module: &ProcModule<'_>,
    kind: &SystemTaskKind,
    args: &[sv::ir::SystemTaskArg<sv::ir::Expr>],
) -> Result<(Option<String>, Vec<sv::ir::SystemTaskArg<sv::ir::Expr>>), sv::AnalyzerError> {
    task_template(kind, args, |expr| {
        if module.expr_float_precision(expr).is_some() {
            Some("#g")
        } else if module.expr_is_string(expr) {
            Some("s")
        } else {
            None
        }
    })
}

/// A value without an explicit conversion uses the task's radix unless
/// its type calls for another format. The scalar interpreter only accepts
/// integral expressions and needs no procedural type environment.
pub(in crate::lowering) fn task_template(
    kind: &SystemTaskKind,
    args: &[sv::ir::SystemTaskArg<sv::ir::Expr>],
    type_format: impl Fn(&sv::ir::Expr) -> Option<&'static str>,
) -> Result<(Option<String>, Vec<sv::ir::SystemTaskArg<sv::ir::Expr>>), sv::AnalyzerError> {
    let args = match kind {
        SystemTaskKind::Fatal if matches!(args.first(), Some(sv::ir::SystemTaskArg::Expr(_))) => {
            &args[1..]
        }
        SystemTaskKind::Assertion(_) => &args[1..],
        SystemTaskKind::Control(_) => &[][..],
        _ => args,
    };
    let (mut template, values) = match args.first() {
        Some(sv::ir::SystemTaskArg::Str(template)) => {
            let mut values = args[1..].to_vec();
            let template = template_text(&unescape(template)?, &mut values);
            (Some(template), values)
        }
        _ => (None, args.to_vec()),
    };
    if matches!(kind, SystemTaskKind::Assertion(_)) && template.is_none() {
        template = Some("assertion failed".to_string());
    }
    let radix = match kind {
        SystemTaskKind::Print(_, radix) => Some(*radix),
        SystemTaskKind::Message(_) | SystemTaskKind::Fatal => Some('d'),
        SystemTaskKind::Control(_) | SystemTaskKind::Assertion(_) => None,
    };
    if let Some(radix) = radix {
        let converted = template
            .as_deref()
            .map_or(0, |text| format_conversions(text).len());
        let rest = values.len().saturating_sub(converted);
        if rest > 0 {
            let mut text = template.unwrap_or_default();
            for value in &values[converted..] {
                text.push('%');
                let format = match value {
                    sv::ir::SystemTaskArg::Str(_) => Some("s"),
                    sv::ir::SystemTaskArg::Expr(expr) => type_format(expr),
                    sv::ir::SystemTaskArg::Empty => None,
                };
                if let Some(format) = format {
                    text.push_str(format);
                } else {
                    text.push(radix);
                }
            }
            template = Some(text);
        }
    }
    Ok((template, values))
}

/// The bytes of a string literal's text, written as in the source, after
/// its escape sequences (IEEE 1800-2023 5.9.1).
pub(in crate::lowering) fn unescape(text: &str) -> Result<Vec<u8>, sv::AnalyzerError> {
    sv::typecheck::unescape_string_literal(text)
        .ok_or_else(|| unsupported(format!("string literal \"{text}\" with a malformed escape")))
}

/// The format `bytes` of a system task as text: a byte that is not part of
/// UTF-8 text, such as one an escape `\377` writes, becomes a `%c`
/// conversion of an argument inserted into `values` in its place.
fn template_text(bytes: &[u8], values: &mut Vec<sv::ir::SystemTaskArg<sv::ir::Expr>>) -> String {
    let mut text = String::with_capacity(bytes.len());
    for chunk in bytes.utf8_chunks() {
        text.push_str(chunk.valid());
        for byte in chunk.invalid() {
            let index = format_conversions(&text).len().min(values.len());
            values.insert(
                index,
                sv::ir::SystemTaskArg::Expr(sv::ir::Expr::Literal(format!("8'h{byte:02x}"))),
            );
            text.push_str("%c");
        }
    }
    text
}

/// A process owns one report queue, identified by its flush site.
pub(in crate::lowering) fn deferred_flush_point() -> RuntimeEventSite {
    use celox_design::{DeferredSite, DisplaySizing};
    RuntimeEventSite {
        kind: RuntimeEventKind::Write,
        template: None,
        sizing: DisplaySizing::Ieee,
        scope: None,
        location: None,
        assertion: None,
        deferred: Some(DeferredSite::FlushPoint),
        timestamp_arg: false,
        time_format_arg: false,
        arg_widths: Vec::new(),
        arg_signed: Vec::new(),
        arg_is_string: Vec::new(),
        arg_float_precision: Vec::new(),
        arg_is_handle: Vec::new(),
        home: None,
    }
}
