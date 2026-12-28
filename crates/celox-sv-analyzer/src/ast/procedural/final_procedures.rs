//! Function-statement restrictions across calls from final procedures (9.2.3).
use super::*;
use const_functions::CallArguments;

pub(super) fn validate(subroutines: &[&Subroutine], processes: &[InitialProcess]) -> Converted<()> {
    if !processes.iter().any(InitialProcess::is_final) {
        return Ok(());
    }
    let definitions = subroutines
        .iter()
        .map(|subroutine| (subroutine.name.as_str(), *subroutine))
        .collect();
    let mut forbidden = HashSet::default();
    let mut calls = Vec::new();
    let mut schedules = HashSet::default();
    // The subroutines that start the sampler of a covergroup instance (an
    // unseeded fork, see `Stmt::Fork`), themselves or through those they
    // call.
    let mut samplers = HashSet::default();
    let mut runtime_calls = Vec::new();
    for subroutine in subroutines {
        let (invalid, _, callees, _) = effects(
            subroutine.body.iter().chain(&subroutine.sensitivity_body),
            &definitions,
        );
        // Functions cannot enable even an untimed task (13.4 b).
        if subroutine.is_task || invalid {
            forbidden.insert(subroutine.name.clone());
        }
        calls.push((&subroutine.name, callees));
        // Unlike the function-statement restrictions, 13.4.4 concerns an
        // executed event scheduling operation. A folded-away NBA is harmless.
        let (_, schedules_events, callees, _) = effects(subroutine.body.iter(), &definitions);
        if schedules_events {
            schedules.insert(subroutine.name.clone());
        }
        let mut starts = false;
        for stmt in &subroutine.body {
            stmt.walk(&mut |stmt| starts |= matches!(stmt, Stmt::Fork { unseeded: true, .. }));
        }
        if starts {
            samplers.insert(subroutine.name.clone());
        }
        runtime_calls.push((&subroutine.name, callees));
    }
    loop {
        let previous = (forbidden.len(), schedules.len(), samplers.len());
        for (name, callees) in &calls {
            if callees.iter().any(|callee| forbidden.contains(callee)) {
                forbidden.insert((*name).clone());
            }
        }
        for (name, callees) in &runtime_calls {
            if callees.iter().any(|callee| schedules.contains(callee)) {
                schedules.insert((*name).clone());
            }
            if callees.iter().any(|callee| samplers.contains(callee)) {
                samplers.insert((*name).clone());
            }
        }
        if previous == (forbidden.len(), schedules.len(), samplers.len()) {
            break;
        }
    }
    // A final procedure that the lowering of a concurrent assertion makes
    // runs an assertion action, which `timed_tasks::concurrent_actions`
    // keeps from suspending: the restrictions on the function statements of
    // an authored final procedure (9.2.3) are not its.
    for process in processes
        .iter()
        .filter(|process| process.is_final() && !process.synthetic)
    {
        let (invalid, _, callees, _) = effects(
            process.body.iter().chain(&process.validation_body),
            &definitions,
        );
        if invalid {
            return Err(unsupported("timing control in a final procedure"));
        }
        if let Some(callee) = callees
            .iter()
            .filter(|callee| forbidden.contains(*callee))
            .min()
        {
            return Err(unsupported(format!(
                "call to `{callee}` in a final procedure does not obey function-statement restrictions"
            )));
        }
        let (_, _, callees, _) = effects(process.body.iter(), &definitions);
        // The sampler of a covergroup instance embedded in a class, or of
        // a type of a package or the compilation unit, is a process its
        // construction starts (19.3), which a final procedure may not
        // start; no event occurs after it anyway. An instance of a type of
        // a module or a program joins a list of the type, which needs no
        // process.
        if callees.iter().any(|callee| samplers.contains(callee)) {
            return Err(unsupported(
                "covergroup sampling event of an instance constructed in a final procedure (IEEE 1800-2023 9.2.3, 19.3)",
            ));
        }
        if let Some(callee) = callees
            .iter()
            .filter(|callee| schedules.contains(*callee))
            .min()
        {
            return Err(unsupported(format!(
                "call to `{callee}` from a final procedure schedules an event after the function returns; IEEE 1800-2023 13.4.4 requires an initial/always process"
            )));
        }
    }
    Ok(())
}

/// Include discarded branches, expression calls and lvalue selectors: legality
/// is a property of the authored procedure, not just the path executed now.
/// The calls include those in the defaults of omitted arguments, which are
/// evaluated at the call (IEEE 1800-2023 13.5.3); those defaults are
/// returned too.
pub(super) fn effects<'a, 'd>(
    body: impl Iterator<Item = &'a Stmt>,
    definitions: &HashMap<&'d str, &'d Subroutine>,
) -> (bool, bool, HashSet<String>, Vec<&'d Expr>) {
    expand(&walk_calls(body), definitions)
}

/// What [`effects`] finds of statements that does not depend on the
/// subroutines their calls name: whether they may suspend, whether they
/// schedule events, and each call with the arguments it gives, in the order
/// of the walk.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct WalkedCalls {
    invalid: bool,
    schedules_events: bool,
    /// Each call, and for each argument position whether it gives one.
    pub(super) calls: Vec<(String, Vec<bool>)>,
}

/// [`effects`] of the calls `walked` found, with `definitions`: the calls
/// in the defaults of the arguments they omit join them.
pub(super) fn expand<'d>(
    walked: &WalkedCalls,
    definitions: &HashMap<&'d str, &'d Subroutine>,
) -> (bool, bool, HashSet<String>, Vec<&'d Expr>) {
    let mut calls = Calls {
        definitions,
        names: HashSet::default(),
        defaults: Vec::new(),
        expanded: HashSet::default(),
        evaluated: Vec::new(),
    };
    for (name, present) in &walked.calls {
        calls.record_present(name, |index| present.get(index).copied().unwrap_or(false));
    }
    calls.expand_defaults();
    (
        walked.invalid,
        walked.schedules_events,
        calls.names,
        calls.evaluated,
    )
}

/// The part of [`effects`] of `body` that does not depend on the
/// subroutines it calls.
pub(super) fn walk_calls<'a>(body: impl Iterator<Item = &'a Stmt>) -> WalkedCalls {
    let mut invalid = false;
    let mut schedules_events = false;
    let mut calls = Vec::new();
    for statement in body {
        statement.walk_without_detached_children(&mut |statement| {
            invalid |= events::blocks(statement)
                || matches!(
                    statement,
                    Stmt::Delay { .. }
                        | Stmt::WaitEvent(_)
                        | Stmt::WaitImplicit { .. }
                        | Stmt::Wait(_)
                        | Stmt::AssertionRegion { .. }
                        | Stmt::WaitFork
                        | Stmt::Fork {
                            join: celox_design::ForkJoin::All | celox_design::ForkJoin::Any,
                            ..
                        }
                );
            schedules_events |= matches!(
                statement,
                Stmt::Fork {
                    join: celox_design::ForkJoin::None,
                    ..
                } | Stmt::Assign {
                    nonblocking: true,
                    ..
                } | Stmt::AssignConcat {
                    nonblocking: true,
                    ..
                }
            );
            if let Stmt::Call { name, args, .. } = statement {
                calls.push((name.clone(), presence(CallArguments::Expressions(args))));
            }
            let mut call = |callee: &Callee, args: CallArguments<'_>| {
                if let Callee::Subroutine(name) = callee {
                    calls.push((name.clone(), presence(args)));
                }
            };
            for expr in lifetimes::stmt_exprs(statement) {
                const_functions::visit_expr_calls(expr, &mut call);
            }
            let targets = match statement {
                Stmt::Assign { lhs, .. } => std::slice::from_ref(lhs),
                Stmt::AssignConcat { parts, .. } => parts.as_slice(),
                _ => &[],
            };
            for target in targets {
                if let LValue::Select {
                    msb,
                    lsb,
                    array_slice_width,
                    ..
                } = target
                {
                    for index in [Some(msb), Some(lsb), array_slice_width.as_ref()]
                        .into_iter()
                        .flatten()
                    {
                        const_functions::visit_const_calls(index, &mut call);
                    }
                }
            }
        });
    }
    WalkedCalls {
        invalid,
        schedules_events,
        calls,
    }
}

/// For each argument position of a call, whether it gives an argument.
fn presence(args: CallArguments<'_>) -> Vec<bool> {
    let len = match args {
        CallArguments::Expressions(args) => args.len(),
        CallArguments::Constants(args) => args.len(),
    };
    (0..len).map(|index| args.is_present(index)).collect()
}

struct Calls<'map, 'definition> {
    definitions: &'map HashMap<&'definition str, &'definition Subroutine>,
    names: HashSet<String>,
    defaults: Vec<&'definition Expr>,
    expanded: HashSet<(String, usize)>,
    /// The defaults of omitted arguments, once each.
    evaluated: Vec<&'definition Expr>,
}

impl Calls<'_, '_> {
    fn record(&mut self, name: &str, args: CallArguments<'_>) {
        self.record_present(name, |index| args.is_present(index));
    }

    /// [`Self::record`] of a call that gives the arguments `present` is
    /// true of.
    fn record_present(&mut self, name: &str, present: impl Fn(usize) -> bool) {
        self.names.insert(name.to_owned());
        let Some(&subroutine) = self.definitions.get(name) else {
            return;
        };
        for (index, parameter) in subroutine.params.iter().enumerate() {
            if !present(index)
                && let Some(default) = &parameter.default
                && self.expanded.insert((name.to_owned(), index))
            {
                self.defaults.push(default);
            }
        }
    }

    fn expand_defaults(&mut self) {
        while let Some(default) = self.defaults.pop() {
            self.evaluated.push(default);
            const_functions::visit_expr_calls(default, &mut |callee, args| {
                if let Callee::Subroutine(name) = callee {
                    self.record(name, args);
                }
            });
        }
    }
}
