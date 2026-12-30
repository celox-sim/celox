//! Variable lifetimes (IEEE 1800-2023 6.21).
//!
//! A variable declared in a static task, function or block has a static
//! lifetime: it is initialized once, before simulation starts, and keeps its
//! value from one call or entry to the next. A procedural local is lowered as
//! a variable of the module that its declaration (re)initializes on every
//! entry, which is the automatic lifetime. A static local whose value on
//! entry is never read gives the same results that way. Any other static
//! local of a procedural block keeps its value instead: its declaration no
//! longer initializes it, and its initializer runs once at time zero. Static
//! locals of subroutines use the same storage.

use super::*;
mod bit_result;

/// The argument directions of each subroutine, by the names calls use.
pub(super) type Directions = HashMap<String, Vec<crate::procedural::ParamDirection>>;

/// How a static local behaves when its declaration reinitializes it.
#[derive(Debug, PartialEq, Eq)]
enum Entry {
    /// No statement reads the value it holds on entry.
    Unobserved,
    /// A statement may read the value of an earlier call or entry.
    Observed,
}

/// Give the static locals `statics` of the procedural blocks `bodies` a
/// static lifetime. Returns the locals that keep their value, and their
/// time-zero initializations.
/// `directions` gives the argument directions of the subroutines a body
/// may call.
/// `explicit` gives the statics declared with the `static` keyword, or
/// every static of a subroutine, and each body tells whether its process
/// runs once; see [`initialized_at_time_zero`]. A static of `explicit`
/// that is not in `statics` is kept too when such an initializer reads it. `formals` are the formals of a subroutine,
/// which an initializer that runs at time zero cannot read either.
/// With `concurrent`, the bodies may run in overlapping activations, and
/// every static local keeps its value.
#[allow(clippy::too_many_arguments)]
pub(super) fn keep_static_locals<'b, T>(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    statics: &HashMap<String, T>,
    directions: &Directions,
    bodies: impl IntoIterator<Item = (&'b mut Vec<Stmt>, bool)>,
    explicit: &HashSet<String>,
    formals: &[String],
    concurrent: bool,
) -> Result<(Vec<String>, Vec<Stmt>), AnalyzerError> {
    let mut kept = Vec::new();
    let mut initializers = Vec::new();
    if statics.is_empty() {
        return Ok((kept, initializers));
    }
    let mut bodies = bodies.into_iter().collect::<Vec<_>>();
    let initialized = initialized_at_time_zero(tree, session, statics, explicit, formals, &bodies);
    for (body, _) in &mut bodies {
        let mut concurrent = concurrent;
        for stmt in body.iter() {
            stmt.walk(&mut |stmt| concurrent |= matches!(stmt, Stmt::Fork { .. }));
        }
        keep_in(
            tree,
            session,
            body,
            statics,
            &initialized,
            directions,
            &mut kept,
            &mut initializers,
            concurrent,
        )?;
    }
    Ok((kept, initializers))
}

/// The static locals of `bodies` whose initializer is not constant but
/// reads no automatic variable or formal, with the static locals they read. The
/// initializer of a static variable may be any run-time expression, and
/// runs once before any procedure starts (IEEE 1800-2023 6.8, 6.21); these
/// locals keep their value so that the time-zero initialization does that.
///
/// 6.21 requires the `static` keyword on an initialized static variable of
/// a procedural block, to show that the initializer runs only once. Without
/// it, a non-constant initializer is accepted only in a process that runs
/// once, such as an `initial` procedure, where running it at time zero
/// rather than on entry cannot repeat; in an `always` procedure it remains
/// rejected, like one that reads an automatic variable.
fn initialized_at_time_zero<T>(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    statics: &HashMap<String, T>,
    explicit: &HashSet<String>,
    formals: &[String],
    bodies: &[(&mut Vec<Stmt>, bool)],
) -> HashSet<String> {
    let mut initializers = HashMap::default();
    let mut automatic = formals.iter().map(String::as_str).collect::<Vec<_>>();
    for (body, once) in bodies {
        for stmt in body.iter() {
            stmt.walk(&mut |stmt| {
                if let Stmt::Local { name, init } = stmt {
                    if statics.contains_key(name) || explicit.contains(name) {
                        let allowed = *once || explicit.contains(name);
                        initializers.insert(name.as_str(), (init.as_ref(), allowed));
                    } else {
                        automatic.push(name.as_str());
                    }
                }
            });
        }
    }
    let runtime = |session: &mut Session, init: &Expr| {
        !expr_is_constant(tree, session, init)
            && !automatic.iter().any(|name| expr_reads(init, name))
    };
    let mut pending = initializers
        .iter()
        .filter(|(_, (init, allowed))| *allowed && init.is_some_and(|init| runtime(session, init)))
        .map(|(name, _)| *name)
        .collect::<Vec<_>>();
    let mut initialized = HashSet::default();
    while let Some(name) = pending.pop() {
        let (init, allowed) = initializers.get(name).copied().unwrap_or_default();
        if init.is_some_and(|init| {
            !expr_is_constant(tree, session, init) && !(allowed && runtime(session, init))
        }) || !initialized.insert(name.to_string())
        {
            continue;
        }
        if let Some(init) = init {
            pending.extend(
                initializers
                    .keys()
                    .filter(|other| expr_reads(init, other))
                    .copied(),
            );
        }
    }
    initialized
}

#[allow(clippy::too_many_arguments)]
fn keep_in<T>(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    stmts: &mut Vec<Stmt>,
    statics: &HashMap<String, T>,
    initialized: &HashSet<String>,
    directions: &Directions,
    kept: &mut Vec<String>,
    initializers: &mut Vec<Stmt>,
    concurrent: bool,
) -> Result<(), AnalyzerError> {
    let mut index = 0;
    while index < stmts.len() {
        // In overlapping activations every static keeps its value, and an
        // initializer that is not constant must run at time zero.
        if let Stmt::Local {
            name,
            init: Some(init),
        } = &stmts[index]
            && concurrent
            && statics.contains_key(name)
            && !initialized.contains(name)
        {
            constant_initializer(tree, session, name, init)?;
        }
        // A sampled value of a static local is its value from an earlier
        // time slot (IEEE 1800-2023 16.5.1), which the local keeps.
        if let Stmt::Local { name, init } = &stmts[index]
            && (statics.contains_key(name) || initialized.contains(name))
            && (initialized.contains(name)
                || concurrent
                || sampled_reads(&stmts[index + 1..], name)
                || entry(
                    tree,
                    session,
                    name,
                    init.as_ref(),
                    &stmts[index + 1..],
                    directions,
                    &HashMap::default(),
                )? == Entry::Observed)
        {
            let Stmt::Local { name, init } = stmts.remove(index) else {
                unreachable!("the statement is a local declaration");
            };
            kept.push(name.clone());
            if let Some(init) = init {
                initializers.push(Stmt::Assign {
                    lhs: LValue::Ident(name),
                    rhs: init,
                    nonblocking: false,
                });
            }
            continue;
        }
        match &mut stmts[index] {
            Stmt::If {
                then_body,
                else_body,
                ..
            } => {
                keep_in(
                    tree,
                    session,
                    then_body,
                    statics,
                    initialized,
                    directions,
                    kept,
                    initializers,
                    concurrent,
                )?;
                keep_in(
                    tree,
                    session,
                    else_body,
                    statics,
                    initialized,
                    directions,
                    kept,
                    initializers,
                    concurrent,
                )?;
            }
            Stmt::Case { items, default, .. } => {
                for item in items {
                    keep_in(
                        tree,
                        session,
                        &mut item.body,
                        statics,
                        initialized,
                        directions,
                        kept,
                        initializers,
                        concurrent,
                    )?;
                }
                if let Some(default) = default {
                    keep_in(
                        tree,
                        session,
                        default,
                        statics,
                        initialized,
                        directions,
                        kept,
                        initializers,
                        concurrent,
                    )?;
                }
            }
            Stmt::Loop {
                init, step, body, ..
            } => {
                keep_in(
                    tree,
                    session,
                    init,
                    statics,
                    initialized,
                    directions,
                    kept,
                    initializers,
                    concurrent,
                )?;
                keep_in(
                    tree,
                    session,
                    step,
                    statics,
                    initialized,
                    directions,
                    kept,
                    initializers,
                    concurrent,
                )?;
                keep_in(
                    tree,
                    session,
                    body,
                    statics,
                    initialized,
                    directions,
                    kept,
                    initializers,
                    concurrent,
                )?;
            }
            Stmt::Fork { branches, .. } => {
                for branch in branches {
                    keep_in(
                        tree,
                        session,
                        branch,
                        statics,
                        initialized,
                        directions,
                        kept,
                        initializers,
                        true,
                    )?;
                }
            }
            Stmt::Block { body, .. } | Stmt::Postponed(body) => {
                keep_in(
                    tree,
                    session,
                    body,
                    statics,
                    initialized,
                    directions,
                    kept,
                    initializers,
                    concurrent,
                )?;
            }
            _ => {}
        }
        index += 1;
    }
    Ok(())
}

/// Reject a static local of `subroutine` that keeps its value between calls.
pub(super) fn check_subroutine_statics(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    subroutine: &Subroutine,
    constants: &ConstEnv,
    locals: &[LocalVariable],
    statics: &HashSet<String>,
    directions: &Directions,
) -> Result<(), AnalyzerError> {
    if statics.is_empty() {
        return Ok(());
    }
    let widths = argument_widths(subroutine);
    let mut result = Ok(());
    let mut check = |stmts: &[Stmt]| {
        for (index, stmt) in stmts.iter().enumerate() {
            if let Stmt::Local { name, init } = stmt
                && statics.contains(name)
                && result.is_ok()
            {
                result = entry(
                    tree,
                    session,
                    name,
                    init.as_ref(),
                    &stmts[index + 1..],
                    directions,
                    &widths,
                )
                .and_then(|entry| match entry {
                    Entry::Unobserved => Ok(()),
                    Entry::Observed
                        if init.is_none()
                            && bit_result::proves_local(
                                tree,
                                session,
                                name,
                                &stmts[index + 1..],
                                constants,
                                locals,
                            ) =>
                    {
                        Ok(())
                    }
                    Entry::Observed => Err(AnalyzerError::Unsupported(format!(
                        "static variable `{}` of subroutine `{}` that keeps its value \
                             between calls (declare it `automatic`)",
                        source_name(name),
                        subroutine.name
                    ))),
                });
            }
        }
    };
    check(&subroutine.body);
    for stmt in &subroutine.body {
        stmt.walk(&mut |stmt| match stmt {
            Stmt::If {
                then_body,
                else_body,
                ..
            } => {
                check(then_body);
                check(else_body);
            }
            Stmt::Case { items, default, .. } => {
                for item in items {
                    check(&item.body);
                }
                if let Some(default) = default {
                    check(default);
                }
            }
            Stmt::Loop {
                init, step, body, ..
            } => {
                check(init);
                check(step);
                check(body);
            }
            Stmt::Block { body, .. } => check(body),
            _ => {}
        });
    }
    result
}

/// Detect a static function whose result keeps its value between calls: in
/// a static function the variable named after it is static too, so a call
/// that does not assign it returns the result of an earlier call.
pub(super) fn check_static_result(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    constants: &ConstEnv,
    locals: &[LocalVariable],
    subroutine: &Subroutine,
    directions: &Directions,
) -> Result<(), AnalyzerError> {
    let Some(result) = &subroutine.return_var else {
        return Ok(());
    };
    let widths = argument_widths(subroutine);
    let flow = Flow {
        name: result,
        directions,
        two_state_widths: &widths,
        read_on_return: false,
    };
    // `return value;` assigns the result as it leaves.
    match flow.block(&subroutine.body, false) {
        Ok(exits) if exits.next != Some(false) => Ok(()),
        _ if bit_result::proves(tree, session, subroutine, constants, locals) => Ok(()),
        _ => Err(AnalyzerError::Unsupported(format!(
            "static function `{}` whose result keeps its value between calls (assign it on \
             every path, or declare the function `automatic`)",
            subroutine.name
        ))),
    }
}

/// An output-only static formal also preserves its value before copy-out.
pub(super) fn output_retains_value(
    subroutine: &Subroutine,
    name: &str,
    directions: &Directions,
) -> bool {
    let widths = argument_widths(subroutine);
    let flow = Flow {
        name,
        directions,
        two_state_widths: &widths,
        read_on_return: true,
    };
    !matches!(flow.block(&subroutine.body, false), Ok(exits) if exits.next != Some(false))
}

/// The widths of the two-state arguments of `subroutine`.
fn argument_widths(subroutine: &Subroutine) -> HashMap<String, usize> {
    subroutine
        .params
        .iter()
        .filter(|param| param.r#type.kind() == crate::ir::TypeKind::Bit)
        .filter_map(|param| Some((param.name.clone(), param.r#type.resolved_width()?)))
        .collect()
}

/// The name a unique local name `x@N`, or `x%<owner>@N` of a static
/// variable (see `BodyBuilder::declare_static`), was declared with.
fn source_name(name: &str) -> &str {
    let source = name.rsplit_once('@').map_or(name, |(source, _)| source);
    source.rsplit_once('%').map_or(source, |(source, _)| source)
}

fn constant_initializer(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    name: &str,
    init: &Expr,
) -> Result<(), AnalyzerError> {
    if expr_is_constant(tree, session, init) {
        return Ok(());
    }
    Err(AnalyzerError::Unsupported(format!(
        "static variable `{}` with an initializer that is not constant (declare it \
         `automatic`)",
        source_name(name)
    )))
}

/// Whether the statements after the declaration of the static local `name`
/// read the value it holds on entry.
fn entry(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    name: &str,
    init: Option<&Expr>,
    after: &[Stmt],
    directions: &Directions,
    widths: &HashMap<String, usize>,
) -> Result<Entry, AnalyzerError> {
    // A static initializer runs once, before simulation starts; one that is
    // not constant could only run on every entry instead.
    if let Some(init) = init {
        constant_initializer(tree, session, name, init)?;
    }
    let flow = Flow {
        name,
        directions,
        two_state_widths: widths,
        read_on_return: false,
    };
    // Even a function that is legal in a constant expression can retain
    // different state when called at runtime (13.4.3). Its initializer must
    // execute once, including when the initialized local is read-only.
    let mut calls_function = false;
    if let Some(init) = init {
        visit_calls(init, &mut |callee, _| {
            calls_function |= callee.subroutine().is_some();
        });
    }
    if calls_function {
        return Ok(Entry::Observed);
    }
    let observed = flow.block(after, false).is_err();
    Ok(match init {
        // Initialized once or on every entry, a local that is never written
        // holds its constant initial value either way.
        Some(_) if !observed || !flow.writes(after) => Entry::Unobserved,
        _ if observed => Entry::Observed,
        _ => Entry::Unobserved,
    })
}

/// A statement that may read the value a local holds on entry.
struct Observed;

/// Follows whether one local is written on every path, from its declaration
/// on.
struct Flow<'n> {
    read_on_return: bool,
    name: &'n str,
    directions: &'n Directions,
    /// The widths of the two-state variables a `case` may select on, to
    /// tell when its items cover every value.
    two_state_widths: &'n HashMap<String, usize>,
}

/// Whether the local is written on every path that leaves some statements
/// in each way, or `None` when no path does.
#[derive(Default)]
struct Exits {
    /// After the statements.
    next: Option<bool>,
    /// At a `break`.
    breaks: Option<bool>,
    /// At a `continue`.
    continues: Option<bool>,
}

impl Exits {
    fn next(written: bool) -> Self {
        Self {
            next: Some(written),
            ..Self::default()
        }
    }

    /// The paths of `self` and of `other`.
    fn merge(self, other: Self) -> Self {
        Self {
            next: merge(self.next, other.next),
            breaks: merge(self.breaks, other.breaks),
            continues: merge(self.continues, other.continues),
        }
    }
}

/// Whether the local is written on every path of two sets of paths.
fn merge(left: Option<bool>, right: Option<bool>) -> Option<bool> {
    match (left, right) {
        (Some(left), Some(right)) => Some(left && right),
        (one, None) | (None, one) => one,
    }
}

impl Flow<'_> {
    /// How the paths through `stmts` leave them, from `written` on entry.
    fn block(&self, stmts: &[Stmt], written: bool) -> Result<Exits, Observed> {
        let mut exits = Exits::next(written);
        for stmt in stmts {
            let Some(written) = exits.next else {
                break;
            };
            let after = self.stmt(stmt, written)?;
            exits = Exits {
                next: after.next,
                breaks: merge(exits.breaks, after.breaks),
                continues: merge(exits.continues, after.continues),
            };
        }
        Ok(exits)
    }

    fn read(&self, expr: &Expr, written: bool) -> Result<(), Observed> {
        if written || !expr_reads(expr, self.name) {
            Ok(())
        } else {
            Err(Observed)
        }
    }

    /// The local after a write of `lhs`, whose operands are read first.
    fn write(&self, lhs: &LValue, nonblocking: bool, written: bool) -> Result<bool, Observed> {
        if let LValue::Select {
            msb,
            lsb,
            array_slice_width,
            ..
        } = lhs
            && !written
            && [Some(msb), Some(lsb), array_slice_width.as_ref()]
                .into_iter()
                .flatten()
                .any(|bound| const_expr_reads(bound, self.name))
        {
            return Err(Observed);
        }
        if lhs.name() != self.name {
            return Ok(written);
        }
        // A nonblocking assignment updates the local after the block, so a
        // later entry reads it.
        if nonblocking {
            return Err(Observed);
        }
        Ok(written || matches!(lhs, LValue::Ident(_)))
    }

    /// Whether argument `index` of a call of `name` is an output, which the
    /// call writes without reading.
    fn is_output(&self, name: &str, index: usize) -> bool {
        self.directions
            .get(name)
            .and_then(|directions| directions.get(index))
            .is_some_and(|direction| *direction == crate::procedural::ParamDirection::Output)
    }

    fn stmt(&self, stmt: &Stmt, written: bool) -> Result<Exits, Observed> {
        match stmt {
            Stmt::DelayedNonblocking {
                control,
                assignment,
                ..
            } => {
                self.stmt(control, written)?;
                self.stmt(assignment, written)
            }
            Stmt::Assign {
                lhs,
                rhs,
                nonblocking,
            } => {
                self.read(rhs, written)?;
                self.write(lhs, *nonblocking, written).map(Exits::next)
            }
            // Neither names a local (see `BodyBuilder::procedural_assign`).
            Stmt::ProceduralAssign { rhs, .. } | Stmt::Force { rhs, .. } => {
                self.read(rhs, written)?;
                Ok(Exits::next(written))
            }
            Stmt::Deassign { .. } | Stmt::Release { .. } => Ok(Exits::next(written)),
            // The target is a variable or net of the module, and the value
            // a force control (see `procedural_forces`).
            Stmt::ForceStore { rhs, .. } => {
                self.read(rhs, written)?;
                Ok(Exits::next(written))
            }
            Stmt::AssignConcat {
                parts,
                rhs,
                nonblocking,
            } => {
                self.read(rhs, written)?;
                // Every part is selected before any is written.
                let mut now = written;
                for part in parts {
                    now |= self.write(part, *nonblocking, written)?;
                }
                Ok(Exits::next(now))
            }
            Stmt::If {
                condition,
                then_body,
                else_body,
            } => {
                self.read(condition, written)?;
                Ok(self
                    .block(then_body, written)?
                    .merge(self.block(else_body, written)?))
            }
            Stmt::Case {
                kind,
                selector,
                items,
                default,
            } => {
                self.read(selector, written)?;
                let mut exits = match default {
                    Some(default) => self.block(default, written)?,
                    // Items that cover every value of the selector leave no
                    // path past them.
                    None if self.covers_every_value(*kind, selector, items) => Exits::default(),
                    None => Exits::next(written),
                };
                for item in items {
                    for label in &item.labels {
                        match label {
                            crate::procedural::CaseLabel::Value(value) => {
                                self.read(value, written)?
                            }
                            crate::procedural::CaseLabel::Range { low, high } => {
                                self.read(low, written)?;
                                self.read(high, written)?;
                            }
                        }
                    }
                    exits = exits.merge(self.block(&item.body, written)?);
                }
                Ok(exits)
            }
            Stmt::Loop {
                kind,
                init,
                condition,
                step,
                body,
            } => {
                let Some(written) = self.block(init, written)?.next else {
                    return Ok(Exits::default());
                };
                if let crate::procedural::LoopKind::Repeat(count) = kind {
                    self.read(count, written)?;
                }
                // A `do`-`while` body, and that of a `repeat` with a positive
                // constant count, runs at least once.
                let runs_once = match kind {
                    crate::procedural::LoopKind::DoWhile => true,
                    crate::procedural::LoopKind::Repeat(Expr::Literal(count)) => {
                        crate::typecheck::parse_integral_literal(count).is_some_and(|count| {
                            count.mask == num_bigint::BigUint::default()
                                && count.value > num_bigint::BigUint::default()
                                && !(count.signed
                                    && count.value.bit(count.width.saturating_sub(1) as u64))
                        })
                    }
                    _ => false,
                };
                let do_while = matches!(kind, crate::procedural::LoopKind::DoWhile);
                if !do_while && let Some(condition) = condition {
                    self.read(condition, written)?;
                }
                // Later iterations only add writes, so the first one decides
                // what the loop reads of the entry value.
                let body = self.block(body, written)?;
                let stepped = merge(body.next, body.continues);
                if let Some(stepped) = stepped {
                    self.block(step, stepped)?;
                }
                if runs_once {
                    // The loop ends at its condition or at a `break`.
                    if do_while && let (Some(condition), Some(stepped)) = (condition, stepped) {
                        self.read(condition, stepped)?;
                    }
                    Ok(Exits {
                        next: merge(stepped, body.breaks),
                        ..Exits::default()
                    })
                } else {
                    // The body may not run at all.
                    Ok(Exits::next(written))
                }
            }
            Stmt::Fork { branches, .. } => {
                for branch in branches {
                    self.block(branch, written)?;
                }
                // A sibling's write need not precede another sibling's read.
                Ok(Exits::next(written))
            }
            Stmt::Block { id, body } => {
                let exits = self.block(body, written)?;
                // A `disable` of this block also reaches what follows it,
                // with the local possibly unwritten (9.6.2).
                let mut targeted = false;
                for stmt in body {
                    stmt.walk(&mut |stmt| {
                        targeted |= matches!(stmt, Stmt::DisableBlock(disabled) if disabled == id)
                    });
                }
                Ok(Exits {
                    next: if targeted {
                        merge(exits.next, Some(false))
                    } else {
                        exits.next
                    },
                    breaks: exits.breaks,
                    continues: exits.continues,
                })
            }
            Stmt::Postponed(body) => {
                self.block(body, written)?;
                Ok(Exits::next(written))
            }
            // Leaving an enclosing block ends this path, like a return.
            Stmt::DisableBlock(_) => Ok(Exits::default()),
            Stmt::Break => Ok(Exits {
                breaks: Some(written),
                ..Exits::default()
            }),
            Stmt::Continue => Ok(Exits {
                continues: Some(written),
                ..Exits::default()
            }),
            Stmt::Return(value) => {
                if self.read_on_return && !written {
                    return Err(Observed);
                }
                if let Some(value) = value {
                    self.read(value, written)?;
                }
                Ok(Exits::default())
            }
            Stmt::Call { name, args, .. } => {
                let mut outputs = false;
                for (index, arg) in args.iter().enumerate() {
                    let Some(arg) = arg else {
                        continue;
                    };
                    if self.is_output(name, index)
                        && matches!(arg, Expr::Ident(ident) if ident == self.name)
                    {
                        outputs = true;
                    } else {
                        self.read(arg, written)?;
                    }
                }
                Ok(Exits::next(written || outputs))
            }
            Stmt::Eval(expr) => {
                self.read(expr, written)?;
                Ok(Exits::next(written))
            }
            Stmt::SystemTask { args, .. } => {
                for arg in args {
                    if let crate::procedural::SystemTaskArg::Expr(expr) = arg {
                        self.read(expr, written)?;
                    }
                }
                Ok(Exits::next(written))
            }
            Stmt::Local { init, .. } => {
                if let Some(init) = init {
                    self.read(init, written)?;
                }
                Ok(Exits::next(written))
            }
            Stmt::Delay { amount: expr, .. } | Stmt::Wait(expr) => {
                self.read(expr, written)?;
                Ok(Exits::next(written))
            }
            Stmt::DeferActive
            | Stmt::AssertionRegion { .. }
            | Stmt::WaitFork
            | Stmt::DisableFork => Ok(Exits::next(written)),
            Stmt::WaitEvent(items) => {
                for item in items {
                    self.read(&item.expr, written)?;
                    if let Some(iff) = &item.iff {
                        self.read(iff, written)?;
                    }
                }
                Ok(Exits::next(written))
            }
            // An `@*` samples what its statements read; they do not run.
            Stmt::WaitImplicit { reads, .. } => {
                let mut exprs = Vec::new();
                for stmt in reads {
                    stmt.walk(&mut |stmt| exprs.extend(stmt_exprs(stmt)));
                }
                for expr in exprs {
                    self.read(expr, written)?;
                }
                Ok(Exits::next(written))
            }
        }
    }

    /// Whether the labels of a `case` on `selector` are distinct known
    /// values that cover every value of its width.
    fn covers_every_value(
        &self,
        kind: crate::procedural::CaseKind,
        selector: &Expr,
        items: &[crate::procedural::CaseItemBase<Expr, LValue>],
    ) -> bool {
        let Expr::Ident(selector) = selector else {
            return false;
        };
        // An X or Z bit of a four-state selector matches no item.
        let Some(&width) = self.two_state_widths.get(selector) else {
            return false;
        };
        if kind != crate::procedural::CaseKind::Exact || width > 16 {
            return false;
        }
        let mut values = HashSet::default();
        for label in items.iter().flat_map(|item| &item.labels) {
            let crate::procedural::CaseLabel::Value(Expr::Literal(text)) = label else {
                return false;
            };
            let Some(literal) = crate::typecheck::parse_integral_literal(text) else {
                return false;
            };
            if literal.mask != num_bigint::BigUint::default() {
                return false;
            }
            if literal.value < (num_bigint::BigUint::from(1u8) << width) {
                values.insert(literal.value);
            }
        }
        values.len() == 1 << width
    }

    /// Whether any statement of `stmts` writes the local.
    fn writes(&self, stmts: &[Stmt]) -> bool {
        let mut writes = false;
        for stmt in stmts {
            stmt.walk(&mut |stmt| match stmt {
                Stmt::Assign { lhs, .. } => writes |= lhs.name() == self.name,
                Stmt::AssignConcat { parts, .. } => {
                    writes |= parts.iter().any(|part| part.name() == self.name)
                }
                // A task may write an output, inout, or ref argument; one of a
                // subroutine whose directions are unknown may be either.
                Stmt::Call { name, args, .. } => {
                    let directions = self.directions.get(name);
                    writes |= args.iter().enumerate().any(|(index, arg)| {
                        arg.as_ref().is_some_and(|arg| expr_reads(arg, self.name))
                            && directions
                                .and_then(|directions| directions.get(index))
                                .is_none_or(|direction| direction.is_written())
                    })
                }
                _ => {}
            });
            // A function called in an expression may write an output,
            // inout, or ref argument too.
            stmt.walk(&mut |stmt| {
                for expr in stmt_exprs(stmt) {
                    writes |= self.call_writes(expr);
                }
            });
        }
        writes
    }

    /// Whether a function called in `expr` writes the local through an
    /// output, inout, or ref argument.
    fn call_writes(&self, expr: &Expr) -> bool {
        let mut writes = false;
        visit_calls(expr, &mut |callee, args| {
            let Callee::Subroutine(name) = callee else {
                return;
            };
            let directions = self.directions.get(name);
            writes |= args.iter().enumerate().any(|(index, arg)| {
                arg.as_ref().is_some_and(|arg| expr_reads(arg, self.name))
                    && directions
                        .and_then(|directions| directions.get(index))
                        .is_some_and(|direction| direction.is_written())
            });
        });
        writes
    }
}

/// The expressions of `stmt` itself, not of the statements it contains.
pub(super) fn stmt_exprs(stmt: &Stmt) -> Vec<&Expr> {
    match stmt {
        Stmt::Assign { rhs, .. }
        | Stmt::AssignConcat { rhs, .. }
        | Stmt::ProceduralAssign { rhs, .. }
        | Stmt::Force { rhs, .. }
        | Stmt::ForceStore { rhs, .. } => vec![rhs],
        Stmt::If { condition, .. } => vec![condition],
        Stmt::Case {
            selector, items, ..
        } => {
            let mut exprs = vec![selector];
            for label in items.iter().flat_map(|item| &item.labels) {
                match label {
                    crate::procedural::CaseLabel::Value(value) => exprs.push(value),
                    crate::procedural::CaseLabel::Range { low, high } => {
                        exprs.push(low);
                        exprs.push(high);
                    }
                }
            }
            exprs
        }
        Stmt::Loop {
            kind, condition, ..
        } => {
            let mut exprs: Vec<&Expr> = condition.iter().collect();
            if let crate::procedural::LoopKind::Repeat(count) = kind {
                exprs.push(count);
            }
            exprs
        }
        Stmt::Return(value) => value.iter().collect(),
        Stmt::Call { args, .. } => args.iter().flatten().collect(),
        Stmt::Eval(expr) => vec![expr],
        Stmt::SystemTask { args, .. } => args
            .iter()
            .filter_map(|arg| match arg {
                crate::procedural::SystemTaskArg::Expr(expr) => Some(expr),
                _ => None,
            })
            .collect(),
        Stmt::Local { init, .. } => init.iter().collect(),
        Stmt::Delay { amount: expr, .. } | Stmt::Wait(expr) => vec![expr],
        Stmt::WaitEvent(items) => items
            .iter()
            .flat_map(|item| std::iter::once(&item.expr).chain(&item.iff))
            .collect(),
        // The statements of an `@*` describe its reads and do not run.
        Stmt::DelayedNonblocking { .. }
        | Stmt::Fork { .. }
        | Stmt::DeferActive
        | Stmt::AssertionRegion { .. }
        | Stmt::WaitFork
        | Stmt::DisableFork
        | Stmt::WaitImplicit { .. }
        | Stmt::Break
        | Stmt::Continue
        | Stmt::Block { .. }
        | Stmt::Postponed(_)
        | Stmt::Deassign { .. }
        | Stmt::Release { .. }
        | Stmt::DisableBlock(_) => Vec::new(),
    }
}

/// Whether a sampled value function in `stmts` reads `name`.
fn sampled_reads(stmts: &[Stmt], name: &str) -> bool {
    let mut found = false;
    for stmt in stmts {
        stmt.walk(&mut |stmt| {
            for expr in stmt_exprs(stmt) {
                visit_calls(expr, &mut |callee, args| {
                    if let Callee::System(function) = callee
                        && function.reads_sampled_values()
                    {
                        found |= args.iter().flatten().any(|arg| expr_reads(arg, name));
                    }
                });
            }
        });
    }
    found
}

/// Call `f` with the callee and arguments of every call in `expr`.
pub(super) fn visit_calls<'e>(expr: &'e Expr, f: &mut impl FnMut(&'e Callee, &'e [Option<Expr>])) {
    match expr {
        Expr::Ident(_) | Expr::Literal(_) => {}
        Expr::Call { callee, args, .. } => {
            f(callee, args);
            for arg in args.iter().flatten() {
                visit_calls(arg, f);
            }
        }
        Expr::Select { expr, .. } | Expr::Resize { expr, .. } | Expr::Unary { expr, .. } => {
            visit_calls(expr, f)
        }
        Expr::Concat(parts) | Expr::RepeatConcat { parts, .. } => {
            for part in parts {
                visit_calls(part, f);
            }
        }
        Expr::Binary { left, right, .. } => {
            visit_calls(left, f);
            visit_calls(right, f);
        }
        Expr::Mux {
            condition,
            then_expr,
            else_expr,
        } => {
            visit_calls(condition, f);
            visit_calls(then_expr, f);
            visit_calls(else_expr, f);
        }
        Expr::Inside { expr, items } => {
            visit_calls(expr, f);
            for item in items {
                match item {
                    InsideItem::Value(value) => visit_calls(value, f),
                    InsideItem::Range { low, high } => {
                        visit_calls(low, f);
                        visit_calls(high, f);
                    }
                }
            }
        }
    }
}

pub(super) fn expr_reads(expr: &Expr, name: &str) -> bool {
    match expr {
        Expr::Ident(ident) => ident == name,
        Expr::Literal(_) => false,
        Expr::Select { expr, msb, lsb, .. } => {
            expr_reads(expr, name) || const_expr_reads(msb, name) || const_expr_reads(lsb, name)
        }
        Expr::Concat(parts) => parts.iter().any(|part| expr_reads(part, name)),
        Expr::RepeatConcat { count, parts } => {
            const_expr_reads(count, name) || parts.iter().any(|part| expr_reads(part, name))
        }
        Expr::Resize { expr, .. } | Expr::Unary { expr, .. } => expr_reads(expr, name),
        Expr::Binary { left, right, .. } => expr_reads(left, name) || expr_reads(right, name),
        Expr::Mux {
            condition,
            then_expr,
            else_expr,
        } => {
            expr_reads(condition, name)
                || expr_reads(then_expr, name)
                || expr_reads(else_expr, name)
        }
        Expr::Call { args, .. } => args.iter().flatten().any(|arg| expr_reads(arg, name)),
        Expr::Inside { expr, items } => {
            expr_reads(expr, name)
                || items.iter().any(|item| match item {
                    InsideItem::Value(value) => expr_reads(value, name),
                    InsideItem::Range { low, high } => {
                        expr_reads(low, name) || expr_reads(high, name)
                    }
                })
        }
    }
}

/// Whether any statement of `stmts` reads `name`, including through the
/// indices of an assignment target.
pub(super) fn stmts_read(stmts: &[Stmt], name: &str) -> bool {
    let lvalue_reads = |lvalue: &LValue| match lvalue {
        LValue::Object { .. } => lowered_object(),
        LValue::Ident(_) => false,
        LValue::Select {
            msb,
            lsb,
            array_slice_width,
            ..
        } => {
            const_expr_reads(msb, name)
                || const_expr_reads(lsb, name)
                || array_slice_width
                    .as_ref()
                    .is_some_and(|width| const_expr_reads(width, name))
        }
    };
    let mut found = false;
    for stmt in stmts {
        stmt.walk(&mut |stmt| {
            found |= stmt_exprs(stmt)
                .into_iter()
                .any(|expr| expr_reads(expr, name))
                || match stmt {
                    Stmt::Assign { lhs, .. } => lvalue_reads(lhs),
                    Stmt::AssignConcat { parts, .. } => parts.iter().any(&lvalue_reads),
                    _ => false,
                };
        });
    }
    found
}

fn const_expr_reads(expr: &ConstExpr, name: &str) -> bool {
    match expr {
        ConstExpr::Ident(ident) => ident == name,
        ConstExpr::Literal(_) => false,
        ConstExpr::SelectRange { expr, msb, lsb, .. } => {
            const_expr_reads(expr, name)
                || const_expr_reads(msb, name)
                || const_expr_reads(lsb, name)
        }
        ConstExpr::Select { expr, bit } => {
            const_expr_reads(expr, name) || const_expr_reads(bit, name)
        }
        ConstExpr::Function { args, .. } => args.iter().any(|arg| const_expr_reads(arg, name)),
        ConstExpr::Resize { expr, .. } | ConstExpr::Unary { expr, .. } => {
            const_expr_reads(expr, name)
        }
        ConstExpr::Binary { left, right, .. } => {
            const_expr_reads(left, name) || const_expr_reads(right, name)
        }
        ConstExpr::Mux {
            condition,
            then_expr,
            else_expr,
        } => {
            const_expr_reads(condition, name)
                || const_expr_reads(then_expr, name)
                || const_expr_reads(else_expr, name)
        }
    }
}

/// Whether `expr` has the same value wherever it is evaluated: it reads no
/// variable and calls nothing that is not constant.
fn expr_is_constant(tree: &AnalysisContext<'_>, session: &mut Session, expr: &Expr) -> bool {
    fn constant(expr: &ConstExpr) -> bool {
        match expr {
            ConstExpr::Ident(_) | ConstExpr::Function { .. } => false,
            ConstExpr::Literal(_) => true,
            ConstExpr::SelectRange { expr, msb, lsb, .. } => {
                constant(expr) && constant(msb) && constant(lsb)
            }
            ConstExpr::Select { expr, bit } => constant(expr) && constant(bit),
            ConstExpr::Resize { expr, .. } | ConstExpr::Unary { expr, .. } => constant(expr),
            ConstExpr::Binary { left, right, .. } => constant(left) && constant(right),
            ConstExpr::Mux {
                condition,
                then_expr,
                else_expr,
            } => constant(condition) && constant(then_expr) && constant(else_expr),
        }
    }
    match expr {
        Expr::Ident(_) => false,
        // A call is constant when it folds, as a pure system function or a
        // constant function of constant arguments does.
        Expr::Call { args, .. } => {
            args.iter()
                .flatten()
                .all(|expr| expr_is_constant(tree, session, expr))
                && expr_to_const(session, expr.clone())
                    .and_then(|call| {
                        eval_ast_const_expr(&tree.functions, &call, &ConstEnv::default())
                    })
                    .is_some()
        }
        Expr::Literal(_) => true,
        Expr::Select { expr, msb, lsb, .. } => {
            expr_is_constant(tree, session, expr) && constant(msb) && constant(lsb)
        }
        Expr::Concat(parts) => parts
            .iter()
            .all(|expr| expr_is_constant(tree, session, expr)),
        Expr::RepeatConcat { count, parts } => {
            constant(count)
                && parts
                    .iter()
                    .all(|expr| expr_is_constant(tree, session, expr))
        }
        Expr::Resize { expr, .. } | Expr::Unary { expr, .. } => {
            expr_is_constant(tree, session, expr)
        }
        Expr::Binary { left, right, .. } => {
            expr_is_constant(tree, session, left) && expr_is_constant(tree, session, right)
        }
        Expr::Mux {
            condition,
            then_expr,
            else_expr,
        } => {
            expr_is_constant(tree, session, condition)
                && expr_is_constant(tree, session, then_expr)
                && expr_is_constant(tree, session, else_expr)
        }
        Expr::Inside { expr, items } => {
            expr_is_constant(tree, session, expr)
                && items.iter().all(|item| match item {
                    InsideItem::Value(value) => expr_is_constant(tree, session, value),
                    InsideItem::Range { low, high } => {
                        expr_is_constant(tree, session, low)
                            && expr_is_constant(tree, session, high)
                    }
                })
        }
    }
}

/// Whether the selected native unit declares automatic lifetime by default.
pub(super) fn automatic_by_default(tree: &SyntaxTree) -> bool {
    tree.root_unit()
        .is_ok_and(|unit| unit.lifetime.as_deref() == Some("automatic"))
}
