//! Propagate suspension through bound task calls before selecting process kernels.
use super::*;

/// Classify the processes of a scope whose subroutines are its `own` and
/// the `imported` ones, of the packages it uses: the facts of the bodies of
/// the imported ones, which every scope that uses the same packages shares,
/// come from `facts`.
#[allow(clippy::too_many_arguments)]
pub(in crate::ast) fn classify(
    own: &[Subroutine],
    imported: &[std::sync::Arc<Subroutine>],
    facts: &mut BodyFactsCache,
    comb: &mut Vec<CombProcess>,
    ff: &mut Vec<FfProcess>,
    processes: &mut Vec<InitialProcess>,
    assertion_callees: &[String],
    dpi_imports: &HashSet<&str>,
) -> Result<(), AnalyzerError> {
    facts.release_unshared();
    let subroutines: Vec<&Subroutine> = own
        .iter()
        .chain(imported.iter().map(|subroutine| &**subroutine))
        .collect();
    let body_facts: Vec<std::sync::Arc<BodyFacts>> = own
        .iter()
        .map(|subroutine| std::sync::Arc::new(BodyFacts::of(subroutine)))
        .chain(imported.iter().map(|subroutine| facts.of(subroutine)))
        .collect();
    super::final_procedures::validate(&subroutines, processes)?;
    let definitions: HashMap<_, _> = subroutines
        .iter()
        .map(|sub| (sub.name.as_str(), *sub))
        .collect();
    let known = subroutine_effects(
        &subroutines,
        &body_facts,
        &definitions,
        FunctionForks::Kernel,
    );
    let timed: HashSet<String> = known
        .iter()
        .filter(|(_, effects)| effects.suspends)
        .map(|(name, _)| name.clone())
        .collect();
    // A wait condition only registers the events it reads `triggered` of
    // itself; one read in a called function would miss its wakeup.
    let triggered_readers = triggered_readers(&subroutines, &body_facts);
    concurrent_actions(&subroutines, &body_facts, &definitions, comb, ff, processes)?;
    assertion_functions(assertion_callees, &definitions, dpi_imports)?;
    if !triggered_readers.is_empty() {
        for body in bodies(&subroutines, comb, ff, processes) {
            let mut found = false;
            for statement in body {
                statement.walk(&mut |statement| {
                    if let Stmt::Wait(condition) = statement {
                        const_functions::visit_expr_calls(condition, &mut |callee, _| {
                            found |= matches!(callee, Callee::Subroutine(name) if triggered_readers.contains(name));
                        });
                    }
                });
            }
            if found {
                return Err(unsupported(
                    "`triggered` read by a function called in a wait condition",
                ));
            }
        }
    }
    for (subroutine, facts) in subroutines.iter().zip(&body_facts) {
        // A task suspends through what it calls too; a function never
        // suspends, and only a fork of its own body outlives the call with
        // its formals: a fork that one of its callees spawns reads none of
        // them, as UVM 1.2's `uvm_create_random_seed` reaches the fork of
        // `uvm_component::m_set_cl_verb`.
        let is_timed = if subroutine.is_task {
            timed.contains(&subroutine.name)
        } else {
            facts
                .own_effects(&definitions, FunctionForks::Kernel)
                .0
                .suspends
        };
        if !subroutine.is_task {
            let (blocking, _, calls, _) =
                super::final_procedures::expand(&facts.full_calls, &definitions);
            if blocking
                || calls.iter().any(|name| {
                    definitions
                        .get(name.as_str())
                        .is_some_and(|sub| sub.is_task)
                })
            {
                return Err(unsupported(
                    "timed task call or blocking statement in a function",
                ));
            }
        }
        let automatic_nba = facts.automatic_nba;
        // IEEE 1800-2023 13.3.2 forbids NBAs to automatic task storage,
        // including untimed callees whose caller owns a suspended activation.
        if subroutine.is_task && automatic_nba {
            return Err(unsupported(
                "nonblocking assignment to an automatic task variable",
            ));
        }
        // The static formals of a package or `$unit` task are variables of
        // that scope when the task suspends (see `lower_subroutine`); others
        // would be allocated per consuming module.
        if is_timed
            && subroutine.name.contains("::")
            && subroutine.params.iter().any(|param| {
                !subroutine.automatic_locals.contains(&param.name)
                    && !subroutine.persistent_locals.contains(&param.name)
            })
        {
            return Err(unsupported(
                "static arguments in a package or compilation-unit timed task (declare the task automatic)",
            ));
        }
    }
    // A declaration initializer may call a function that forks a
    // background process on some path only, as UVM 1.2's factory
    // registration reaches `uvm_component::m_set_cl_verb`, whose fork its
    // condition never lets an initializer run. 13.4.4 lets the error be
    // issued at run time: an initializer that forks or suspends stops the
    // simulation then (see `celox_runtime`).
    let initial_count = processes.len();
    let mut retained = Vec::new();
    for process in std::mem::take(comb) {
        let effects = body_effects(&process.body, &known, &definitions);
        // A delay on an NBA defers the update, not the next activation
        // of the procedure (9.2.2.2, 9.4.5).
        let blocks =
            effects.suspends && !delayed_nonblocking_only(&process.body, &timed, &definitions);
        // A named event trigger (15.5.1) or formatting request needs the
        // scheduler but does not block the caller (9.2.2.2.2). Use the same
        // implicit sensitivity as for a queued nonblocking assignment.
        if !blocks
            && !effects.controls
            && !effects.reads_process
            && process.kind != CombProcessKind::ContinuousAssign
        {
            let always_star = process.kind == CombProcessKind::AlwaysStar;
            let nonblocking = assigns_nonblocking(&process.body);
            if effects.triggers || effects.scheduled_format || nonblocking {
                let wait = timing::implicit_event_kind(
                    &process.body,
                    &process.sensitivity_body,
                    !always_star,
                );
                let mut iteration = process.body;
                let mut body = Vec::new();
                if always_star {
                    iteration.insert(0, wait);
                } else {
                    // All initial and always procedures start before the
                    // first activation (9.2.2.2, 9.2.2.3), still in Active.
                    body.push(Stmt::DeferActive);
                    iteration.push(wait);
                }
                body.push(Stmt::Loop {
                    kind: LoopKind::Forever,
                    init: Vec::new(),
                    condition: None,
                    step: Vec::new(),
                    body: iteration,
                });
                processes.push(InitialProcess {
                    creation_order: process.creation_order,
                    site: process.process_site,
                    condition: process.condition,
                    body,
                    kind: celox_design::ProcessKind::Regular,
                    validation_body: Vec::new(),
                    synthetic: false,
                    repeats: true,
                    assertion_actions: false,
                    deadline: None,
                });
                continue;
            }
        }
        if !blocks && !effects.uses_kernel() {
            retained.push(process);
            continue;
        }
        // An `always @*` is an ordinary `always` procedure (IEEE 1800-2023
        // 9.2.2.2.2): calling a timed task makes it a process that waits on
        // its implicit event list before each run of its statement.
        // `always_comb` and `always_latch` may not suspend (9.2.2.2).
        let context = match process.kind {
            CombProcessKind::AlwaysStar => None,
            CombProcessKind::AlwaysLatch => Some("an always_latch body"),
            CombProcessKind::AlwaysComb | CombProcessKind::ContinuousAssign => {
                Some("an always_comb body")
            }
        };
        if context.is_some() && effects.starts_sampler {
            return Err(constructed_in(match process.kind {
                CombProcessKind::AlwaysLatch => {
                    "an always_latch procedure (IEEE 1800-2023 9.2.2.3, 19.3)"
                }
                CombProcessKind::ContinuousAssign => {
                    "a continuous assignment (IEEE 1800-2023 10.3, 19.3)"
                }
                _ => "an always_comb procedure (IEEE 1800-2023 9.2.2.2, 19.3)",
            }));
        }
        if let Some(context) = context {
            if !blocks {
                return Err(unsupported(format!(
                    "event trigger or process method in {context}"
                )));
            }
            return Err(AnalyzerError::TimingControlOutsideProcess {
                construct: "timed task call",
                context,
            });
        }
        // The frontend reads the wait's statements as it reads those of a
        // combinational `always @*`, folded branches and the defaults of
        // omitted arguments included.
        let mut body = vec![timing::implicit_event(
            &process.body,
            &process.sensitivity_body,
        )];
        body.extend(process.body);
        processes.push(InitialProcess {
            creation_order: process.creation_order,
            site: process.process_site,
            condition: process.condition,
            body: vec![Stmt::Loop {
                kind: LoopKind::Forever,
                init: Vec::new(),
                condition: None,
                step: Vec::new(),
                body,
            }],
            kind: celox_design::ProcessKind::Regular,
            validation_body: Vec::new(),
            synthetic: false,
            repeats: true,
            assertion_actions: false,
            deadline: None,
        });
    }
    *comb = retained;
    // Implicit waits appended by lowering are not timing controls
    // written by the user. Check all statements preceding that wait.
    for process in &processes[..initial_count] {
        let context = match process.site.as_ref().map(|s| s.construct) {
            Some("always_comb") => "an always_comb body",
            Some("always_latch") => "an always_latch body",
            _ => continue,
        };
        for stmt in &process.body {
            if let Stmt::Loop { body, .. } = stmt
                && let [controlled @ .., Stmt::WaitImplicit { .. }] = body.as_slice()
            {
                let effects = body_effects(controlled, &known, &definitions);
                if effects.starts_sampler
                    || (effects.suspends
                        && !delayed_nonblocking_only(controlled, &timed, &definitions))
                {
                    return Err(AnalyzerError::TimingControlOutsideProcess {
                        construct: "timing control or timed task",
                        context,
                    });
                }
            }
        }
    }
    // An `always_ff` whose event control names no edge runs as a process
    // already. Like every `always_ff` it has that one event control and no
    // blocking timing control (IEEE 1800-2023 9.2.2.4), also none of a
    // task it calls.
    for process in processes.iter().filter(|process| {
        process.repeats
            && process
                .site
                .as_ref()
                .is_some_and(|site| site.construct == "always_ff")
    }) {
        for statement in &process.body {
            let Stmt::Loop { body, .. } = statement else {
                continue;
            };
            // The event control is a leading wait, the event block a
            // virtual-interface event control lowers to (25.9), or the
            // process wait on a named event (15.5); none is a blocking
            // timing control of the body.
            let controlled = match body.split_first() {
                Some((Stmt::WaitEvent(_), controlled)) => controlled,
                Some((
                    Stmt::Loop {
                        kind: LoopKind::EventBlock,
                        ..
                    },
                    controlled,
                )) => controlled,
                Some((
                    Stmt::Eval(Expr::Call {
                        callee:
                            Callee::System(SystemFunction::Process(celox_design::ProcessOp::WaitEvent)),
                        ..
                    }),
                    controlled,
                )) => controlled,
                _ => body.as_slice(),
            };
            // An intra-assignment delay of a nonblocking assignment
            // schedules its update without suspending the procedure
            // (9.4.5, 10.4.2), as in the `always_ff` processes below.
            let effects = body_effects(controlled, &known, &definitions);
            if effects.suspends && !delayed_nonblocking_only(controlled, &timed, &definitions) {
                if effects.starts_sampler {
                    return Err(constructed_in(ALWAYS_FF));
                }
                return Err(unsupported("timed task call in always_ff"));
            }
        }
    }
    let mut retained = Vec::new();
    for process in std::mem::take(ff) {
        let effects = body_effects(&process.body, &known, &definitions);
        // An intra-assignment delay schedules its update without suspending
        // the caller (IEEE 1800-2023 9.4.5, 10.4.2), so a process whose
        // only timing controls are such delays keeps its fused form, an
        // `always_ff` as well as a plain `always`; the lowering stages the
        // delayed updates for timed publication.
        let blocks =
            effects.suspends && !delayed_nonblocking_only(&process.body, &timed, &definitions);
        if !blocks && !effects.uses_kernel() {
            retained.push(process);
            continue;
        }
        // An `always_ff` that triggers an event runs in a process kernel too;
        // it only may not suspend.
        if blocks && !process.suspendable {
            if effects.starts_sampler {
                return Err(constructed_in(ALWAYS_FF));
            }
            return Err(unsupported("timed task call in always_ff"));
        }
        let mut body = vec![Stmt::WaitEvent(
            process
                .events
                .iter()
                .map(|event| EventItemBase {
                    edge: match event.edge {
                        FfEdge::Pos => EventEdge::Pos,
                        FfEdge::Neg => EventEdge::Neg,
                    },
                    expr: Expr::Ident(event.signal.clone()),
                    iff: None,
                })
                .collect(),
        )];
        body.extend(process.body);
        processes.push(InitialProcess {
            creation_order: process.creation_order,
            site: process.site.clone(),
            condition: None,
            body: vec![Stmt::Loop {
                kind: LoopKind::Forever,
                init: Vec::new(),
                condition: None,
                step: Vec::new(),
                body,
            }],
            kind: celox_design::ProcessKind::Regular,
            validation_body: Vec::new(),
            synthetic: false,
            repeats: true,
            assertion_actions: false,
            deadline: None,
        });
    }
    *ff = retained;
    if processes.len() != initial_count {
        processes.sort_by_key(|process| (!process.is_initializer(), process.creation_order));
    }
    Ok(())
}

/// Whether nothing in `body` suspends its caller except the delay controls
/// of delayed nonblocking assignments, which schedule an update at a future
/// time instead of suspending (IEEE 1800-2023 9.4.5). A delayed assignment
/// with an event control, any other timing statement, and a call of a timed
/// subroutine all suspend.
fn delayed_nonblocking_only(
    body: &[Stmt],
    timed: &HashSet<String>,
    definitions: &HashMap<&str, &Subroutine>,
) -> bool {
    let mut exempt: HashSet<*const Stmt> = HashSet::default();
    for stmt in body {
        stmt.walk(&mut |stmt| {
            if let Stmt::DelayedNonblocking { control, .. } = stmt
                && matches!(&**control, Stmt::Delay { .. })
            {
                exempt.insert(std::ptr::from_ref(&**control));
            }
        });
    }
    let mut suspends = false;
    for stmt in body {
        stmt.walk(&mut |stmt| {
            match stmt {
                Stmt::Delay { .. } => {
                    if !exempt.contains(&std::ptr::from_ref(stmt)) {
                        suspends = true;
                    }
                }
                Stmt::WaitEvent(_)
                | Stmt::WaitImplicit { .. }
                | Stmt::Wait(_)
                | Stmt::WaitFork
                | Stmt::Fork { .. }
                | Stmt::DeferActive
                | Stmt::AssertionRegion { .. } => suspends = true,
                Stmt::Call { name, .. } if timed.contains(name) => suspends = true,
                Stmt::Call { name, .. }
                    if definitions.get(name.as_str()).is_some_and(|subroutine| {
                        subroutine_contains_delayed(
                            subroutine,
                            definitions,
                            &mut HashSet::default(),
                        )
                    }) =>
                {
                    suspends = true
                }
                _ => {}
            }
            for expr in lifetimes::stmt_exprs(stmt) {
                suspends |= expression_effects(expr).suspends;
                // A call in an expression suspends as a call statement
                // does when the callee is timed or contains a delayed
                // nonblocking assignment in its own units.
                const_functions::visit_expr_calls(expr, &mut |callee, _| {
                    if let Callee::Subroutine(name) = callee
                        && (timed.contains(name)
                            || definitions.get(name.as_str()).is_some_and(|subroutine| {
                                subroutine_contains_delayed(
                                    subroutine,
                                    definitions,
                                    &mut HashSet::default(),
                                )
                            }))
                    {
                        suspends = true;
                    }
                });
            }
        });
    }
    !suspends
}

/// Whether a subroutine body contains a delayed nonblocking assignment,
/// directly or through the subroutines it calls: those run in their own
/// units, which cannot stage a flip-flop's delayed update.
fn subroutine_contains_delayed(
    subroutine: &Subroutine,
    definitions: &HashMap<&str, &Subroutine>,
    visited: &mut HashSet<String>,
) -> bool {
    let mut found = false;
    for stmt in subroutine.body.iter().chain(&subroutine.sensitivity_body) {
        stmt.walk(&mut |stmt| match stmt {
            Stmt::DelayedNonblocking { .. } => found = true,
            Stmt::Call { name, .. } => {
                if visited.insert(name.clone())
                    && let Some(callee) = definitions.get(name.as_str())
                {
                    found |= subroutine_contains_delayed(callee, definitions, visited);
                }
            }
            _ => {}
        });
    }
    found
}

/// Every body of statements: those of subroutines and of processes.
fn bodies<'a>(
    subroutines: &'a [&'a Subroutine],
    comb: &'a [CombProcess],
    ff: &'a [FfProcess],
    processes: &'a [InitialProcess],
) -> impl Iterator<Item = &'a Vec<Stmt>> {
    subroutines
        .iter()
        .map(|subroutine| &subroutine.body)
        .chain(comb.iter().map(|process| &process.body))
        .chain(ff.iter().map(|process| &process.body))
        .chain(processes.iter().map(|process| &process.body))
}

/// What statements do to the scheduler, directly or through the subroutines
/// they call.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Effects {
    /// They may suspend the calling process, or need its process kernel as
    /// if they did: a delay, an event control, a wait, a fork.
    suspends: bool,
    /// They trigger a named event (15.5.1).
    triggers: bool,
    /// They otherwise control processes, e.g. `disable fork`, `kill`,
    /// or keys returned to a semaphore.
    controls: bool,
    /// They read or update the state of a process or synchronization
    /// object, such as `e.triggered` or `process::self()`, which only a
    /// process kernel can run.
    reads_process: bool,
    nonblocking: bool,
    /// `$timeformat` changes the design-wide format of `%t` and `$sformatf`
    /// requests a string from the host. Both need a scheduled process
    /// without introducing a SystemVerilog timing control.
    scheduled_format: bool,
    /// They construct a covergroup instance whose sampler is a process the
    /// construction starts (an unseeded fork, see `Stmt::Fork`): one
    /// embedded in a class or of a type of a package or the compilation
    /// unit (IEEE 1800-2023 19.3).
    starts_sampler: bool,
}

impl Effects {
    fn union(self, other: Self) -> Self {
        Self {
            suspends: self.suspends || other.suspends,
            triggers: self.triggers || other.triggers,
            controls: self.controls || other.controls,
            reads_process: self.reads_process || other.reads_process,
            nonblocking: self.nonblocking || other.nonblocking,
            scheduled_format: self.scheduled_format || other.scheduled_format,
            starts_sampler: self.starts_sampler || other.starts_sampler,
        }
    }

    fn schedules(&self) -> bool {
        self.triggers || self.controls
    }

    /// Whether only a process kernel can run them without suspending.
    fn uses_kernel(self) -> bool {
        self.schedules() || self.reads_process
    }
}

/// Where [`constructed_in`] names an `always_ff` procedure.
const ALWAYS_FF: &str = "an always_ff procedure (IEEE 1800-2023 9.2.2.4, 19.3)";

/// The rejection of a covergroup instance whose sampler is a process its
/// construction starts (`Effects::starts_sampler`), constructed in
/// `place`, which may not start one; the instances of a type of a module
/// or a program join a list instead and are accepted there.
fn constructed_in(place: &str) -> AnalyzerError {
    unsupported(format!(
        "covergroup sampling event of an instance constructed in {place}"
    ))
}

/// The effects of `statement` itself, without its child statements and
/// the subroutines it calls.
fn statement_effects(statement: &Stmt) -> Effects {
    let mut effects = Effects::default();
    match statement {
        Stmt::Assign { nonblocking, .. } | Stmt::AssignConcat { nonblocking, .. } => {
            effects.nonblocking = *nonblocking;
        }
        // Its delay control is a child statement.
        Stmt::DelayedNonblocking { .. } => effects.nonblocking = true,
        // A fork needs a process kernel even when it does not wait.
        Stmt::Delay { .. }
        | Stmt::WaitEvent(_)
        | Stmt::WaitImplicit { .. }
        | Stmt::Wait(_)
        | Stmt::WaitFork
        | Stmt::Fork { .. }
        | Stmt::DeferActive
        | Stmt::AssertionRegion { .. } => effects.suspends = true,
        Stmt::DisableFork => effects.controls = true,
        Stmt::Block { .. } | Stmt::DisableBlock(_) => {}
        Stmt::ProceduralAssign { .. }
        | Stmt::Deassign { .. }
        | Stmt::Force { .. }
        | Stmt::Release { .. }
        | Stmt::ForceStore { .. } => {}
        Stmt::If { .. }
        | Stmt::Case { .. }
        | Stmt::Loop { .. }
        | Stmt::Break
        | Stmt::Continue
        | Stmt::Return(_)
        | Stmt::Call { .. }
        | Stmt::Eval(_)
        | Stmt::SystemTask { .. }
        | Stmt::Local { .. } => {}
    }
    if let Stmt::SystemTask {
        task: SystemTask::Timeformat,
        ..
    } = statement
    {
        effects.scheduled_format = true;
    }
    if let Stmt::Fork { unseeded: true, .. } = statement {
        effects.starts_sampler = true;
    }
    for expr in lifetimes::stmt_exprs(statement) {
        effects = effects.union(expression_effects(expr));
    }
    effects
}

/// The effects of operations in `expr` on process scheduling.
fn expression_effects(expr: &Expr) -> Effects {
    let mut effects = Effects::default();
    const_functions::visit_expr_calls(expr, &mut |callee, _| {
        if let Callee::String(StringOp::Format { .. }) = callee {
            effects.scheduled_format = true;
        } else if let Callee::System(SystemFunction::Process(op)) = callee {
            match events::process_effect(*op) {
                events::ProcessEffect::Blocks => effects.suspends = true,
                events::ProcessEffect::Triggers => effects.triggers = true,
                events::ProcessEffect::Schedules => effects.controls = true,
                events::ProcessEffect::Reads => effects.reads_process = true,
            }
        }
    });
    effects
}

/// How the `fork … join_none` of a function's body counts among the
/// function's effects.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FunctionForks {
    /// As a fork, which needs the calling process's kernel.
    Kernel,
    /// As the background processes it spawns, which the calling process
    /// does not wait for (IEEE 1800-2023 13.4.4): neither the fork nor the
    /// statements of its children suspend or schedule from the caller. The
    /// fork that starts the sampler of a covergroup instance (19.3) still
    /// counts as a fork.
    Detached,
}

/// The effects of `body` itself, with the defaults of the omitted arguments
/// its calls evaluate, and the subroutines it calls. `detached` leaves out
/// its `fork … join_none` statements with their children (see
/// [`FunctionForks::Detached`]), whose calls are not the body's either.
fn own_effects(
    body: &[Stmt],
    definitions: &HashMap<&str, &Subroutine>,
    forks: FunctionForks,
) -> (Effects, HashSet<String>) {
    #[cfg(test)]
    OWN_EFFECT_WALKS.with(|count| count.set(count.get() + 1));
    let effects = statement_effects_of(body, forks);
    // A call evaluates the defaults of its omitted arguments.
    let (_, _, calls, defaults) = super::final_procedures::effects(body.iter(), definitions);
    let effects = defaults.into_iter().fold(effects, |effects, default| {
        effects.union(expression_effects(default))
    });
    (effects, calls)
}

/// The effects of the statements of `body` themselves, without those of
/// what they call (see [`own_effects`]).
fn statement_effects_of(body: &[Stmt], forks: FunctionForks) -> Effects {
    let mut effects = Effects::default();
    for statement in body {
        match forks {
            FunctionForks::Kernel => statement.walk(&mut |statement| {
                effects = effects.union(statement_effects(statement));
            }),
            FunctionForks::Detached => statement.walk_without_detached_children(&mut |statement| {
                if !matches!(
                    statement,
                    Stmt::Fork {
                        join: celox_design::ForkJoin::None,
                        unseeded: false,
                        ..
                    }
                ) {
                    effects = effects.union(statement_effects(statement));
                }
            }),
        }
    }
    effects
}

/// What [`classify`] reads of the body of a subroutine that depends on the
/// body alone: the effects of its statements, its calls with the arguments
/// they give, whether it reads `triggered`, the subroutines it calls, and
/// whether it assigns an automatic variable nonblocking. No fact resolves
/// a name: what the calls name is resolved by the scope, through the
/// definitions it passes, after the facts are taken.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::ast) struct BodyFacts {
    kernel: Effects,
    detached: Effects,
    /// The calls of the body ([`super::final_procedures::walk_calls`]).
    calls: super::final_procedures::WalkedCalls,
    /// Those of the body and its sensitivity body.
    full_calls: super::final_procedures::WalkedCalls,
    reads_triggered: bool,
    /// The names its statements and expressions call.
    called: HashSet<String>,
    automatic_nba: bool,
}

impl BodyFacts {
    fn of(subroutine: &Subroutine) -> Self {
        #[cfg(test)]
        OWN_EFFECT_WALKS.with(|count| count.set(count.get() + 1));
        let mut reads_triggered = false;
        let mut called = HashSet::default();
        for statement in &subroutine.body {
            statement.walk(&mut |statement| {
                if let Stmt::Call { name, .. } = statement {
                    called.insert(name.clone());
                }
                for expr in lifetimes::stmt_exprs(statement) {
                    reads_triggered |= events::reads_triggered(expr);
                    const_functions::visit_expr_calls(expr, &mut |callee, _| {
                        if let Callee::Subroutine(name) = callee {
                            called.insert(name.clone());
                        }
                    });
                }
            });
        }
        let mut automatic_nba = false;
        for statement in subroutine.body.iter().chain(&subroutine.sensitivity_body) {
            statement.walk(&mut |statement| match statement {
                Stmt::Assign {
                    lhs,
                    nonblocking: true,
                    ..
                } => {
                    automatic_nba |= subroutine
                        .automatic_locals
                        .iter()
                        .any(|name| name == lhs.name());
                }
                Stmt::AssignConcat {
                    parts,
                    nonblocking: true,
                    ..
                } => {
                    automatic_nba |= parts.iter().any(|part| {
                        subroutine
                            .automatic_locals
                            .iter()
                            .any(|name| name == part.name())
                    });
                }
                _ => {}
            });
        }
        Self {
            kernel: statement_effects_of(&subroutine.body, FunctionForks::Kernel),
            detached: statement_effects_of(&subroutine.body, FunctionForks::Detached),
            calls: super::final_procedures::walk_calls(subroutine.body.iter()),
            full_calls: super::final_procedures::walk_calls(
                subroutine.body.iter().chain(&subroutine.sensitivity_body),
            ),
            reads_triggered,
            called,
            automatic_nba,
        }
    }

    /// [`own_effects`] of the body, with `definitions` for the defaults of
    /// the arguments its calls omit.
    fn own_effects(
        &self,
        definitions: &HashMap<&str, &Subroutine>,
        forks: FunctionForks,
    ) -> (Effects, HashSet<String>) {
        let effects = match forks {
            FunctionForks::Kernel => self.kernel,
            FunctionForks::Detached => self.detached,
        };
        let (_, _, calls, defaults) = super::final_procedures::expand(&self.calls, definitions);
        let effects = defaults.into_iter().fold(effects, |effects, default| {
            effects.union(expression_effects(default))
        });
        (effects, calls)
    }
}

/// The [`BodyFacts`] of the subroutines that scopes import, each taken
/// once: every scope that uses the same packages imports the same
/// subroutines. An entry keeps its subroutine, so no other one can take its
/// address while the entry lasts.
#[derive(Clone, Debug, Default)]
pub(in crate::ast) struct BodyFactsCache {
    entries: HashMap<usize, (std::sync::Arc<Subroutine>, std::sync::Arc<BodyFacts>)>,
}

impl BodyFactsCache {
    /// The facts of `subroutine`.
    fn of(&mut self, subroutine: &std::sync::Arc<Subroutine>) -> std::sync::Arc<BodyFacts> {
        let key = std::sync::Arc::as_ptr(subroutine) as usize;
        let (_, facts) = self.entries.entry(key).or_insert_with(|| {
            (
                std::sync::Arc::clone(subroutine),
                std::sync::Arc::new(BodyFacts::of(subroutine)),
            )
        });
        // The facts depend on the body alone: they are those of taking
        // them again.
        debug_assert!(
            **facts == BodyFacts::of(subroutine),
            "the kept facts of `{}` differ from its body's",
            subroutine.name
        );
        std::sync::Arc::clone(facts)
    }

    /// Forget the subroutines that only the cache still holds: no scope
    /// imports them any more, as when a package is analyzed again.
    fn release_unshared(&mut self) {
        self.entries
            .retain(|_, (subroutine, _)| std::sync::Arc::strong_count(subroutine) > 1);
    }
}

/// The subroutines that read `triggered`, themselves or through the
/// subroutines they call.
fn triggered_readers(
    subroutines: &[&Subroutine],
    facts: &[std::sync::Arc<BodyFacts>],
) -> HashSet<String> {
    let mut found = HashSet::default();
    loop {
        let previous = found.len();
        for (subroutine, facts) in subroutines.iter().zip(facts) {
            if !found.contains(&subroutine.name)
                && (facts.reads_triggered || facts.called.iter().any(|name| found.contains(name)))
            {
                found.insert(subroutine.name.clone());
            }
        }
        if previous == found.len() {
            return found;
        }
    }
}

/// `effects` with those `known` of the subroutines `calls` names.
fn with_callees(
    effects: Effects,
    calls: &HashSet<String>,
    known: &HashMap<String, Effects>,
) -> Effects {
    calls
        .iter()
        .filter_map(|name| known.get(name))
        .fold(effects, |effects, callee| effects.union(*callee))
}

/// The effects of `body`, with those `known` of the subroutines it calls.
fn body_effects(
    body: &[Stmt],
    known: &HashMap<String, Effects>,
    definitions: &HashMap<&str, &Subroutine>,
) -> Effects {
    let (effects, calls) = own_effects(body, definitions, FunctionForks::Kernel);
    with_callees(effects, &calls, known)
}

/// The effects of every subroutine, through the subroutines it calls, with
/// the forks of functions counted as `forks` says. Each body is walked
/// once; the effects then propagate through the calls until they settle,
/// one pass per step of the longest call chain.
fn subroutine_effects(
    subroutines: &[&Subroutine],
    facts: &[std::sync::Arc<BodyFacts>],
    definitions: &HashMap<&str, &Subroutine>,
    forks: FunctionForks,
) -> HashMap<String, Effects> {
    let own = subroutines
        .iter()
        .zip(facts)
        .map(|(subroutine, facts)| {
            let forks = if subroutine.is_task {
                FunctionForks::Kernel
            } else {
                forks
            };
            facts.own_effects(definitions, forks)
        })
        .collect::<Vec<_>>();
    // Effects only grow, so the least fixpoint is reached by revisiting the
    // callers of a subroutine whose effects grew, each at most once per
    // effect, instead of every subroutine on every pass.
    let mut indices = HashMap::<&str, Vec<usize>>::default();
    for (index, subroutine) in subroutines.iter().enumerate() {
        indices
            .entry(subroutine.name.as_str())
            .or_default()
            .push(index);
    }
    let callees = own
        .iter()
        .map(|(_, calls)| {
            calls
                .iter()
                .filter_map(|name| indices.get(name.as_str()))
                .flatten()
                .copied()
                .collect::<Vec<_>>()
        })
        .collect::<Vec<_>>();
    let mut callers = vec![Vec::new(); subroutines.len()];
    for (caller, callees) in callees.iter().enumerate() {
        for &callee in callees {
            callers[callee].push(caller);
        }
    }
    let mut effects = own.iter().map(|(effects, _)| *effects).collect::<Vec<_>>();
    let mut pending = (0..subroutines.len()).rev().collect::<Vec<_>>();
    let mut queued = vec![true; subroutines.len()];
    while let Some(index) = pending.pop() {
        queued[index] = false;
        #[cfg(test)]
        CALLEE_FOLDS.with(|count| count.set(count.get() + 1));
        let grown = callees[index]
            .iter()
            .fold(effects[index], |grown, &callee| {
                grown.union(effects[callee])
            });
        if grown != effects[index] {
            effects[index] = grown;
            for &caller in &callers[index] {
                if !queued[caller] {
                    queued[caller] = true;
                    pending.push(caller);
                }
            }
        }
    }
    // Subroutines of one name share their effects, as calls by name reach
    // any of them.
    let mut known = HashMap::<String, Effects>::default();
    for (subroutine, effects) in subroutines.iter().zip(effects) {
        let entry = known.entry(subroutine.name.clone()).or_default();
        *entry = entry.union(effects);
    }
    known
}

/// A concurrent assertion action runs in the Reactive region of the
/// assertion's process (IEEE 1800-2023 16.14.1), which must not suspend
/// before the next clocking event or schedule work after the action: no
/// nonblocking assignment, process, event trigger or other process control.
/// The action, with the subroutines it calls, is judged by the effects that
/// select process kernels; reading process or event state is allowed.
///
/// A function the action calls may fork a background process on some path
/// (13.4.4), as UVM 1.2's reporting reaches the fork of
/// `uvm_component::m_set_cl_verb` when it first builds `uvm_root`: the
/// fork does not suspend the action, whose process does not wait for its
/// children. Neither the assertion's process nor the final procedure that
/// fails the pending attempts of a strong until property is one of the
/// initial or always procedures such a call needs, and 13.4.4 lets the
/// error be issued at run time: a fork that runs stops the simulation then
/// (see `celox_runtime`).
fn concurrent_actions(
    subroutines: &[&Subroutine],
    facts: &[std::sync::Arc<BodyFacts>],
    definitions: &HashMap<&str, &Subroutine>,
    comb: &[CombProcess],
    ff: &[FfProcess],
    processes: &[InitialProcess],
) -> Result<(), AnalyzerError> {
    let mut actions = Vec::new();
    for body in bodies(subroutines, comb, ff, processes) {
        for statement in body {
            statement.walk(&mut |statement| match statement {
                Stmt::If {
                    then_body,
                    else_body,
                    ..
                } => {
                    for branch in [then_body, else_body] {
                        if let [Stmt::AssertionRegion { reactive: true }, action @ ..] =
                            branch.as_slice()
                        {
                            actions.push(action);
                        }
                    }
                }
                // The action of each attempt that passed or failed, which
                // the monitor runs in a loop (see `assertions::ACTION_LOOP`).
                Stmt::Loop { init, body, .. }
                    if matches!(init.first(), Some(Stmt::Local { name, .. })
                        if name.starts_with(super::assertions::ACTION_LOOP)) =>
                {
                    actions.push(body);
                }
                _ => {}
            });
        }
    }
    if actions.is_empty() {
        return Ok(());
    }
    let known = subroutine_effects(subroutines, facts, definitions, FunctionForks::Detached);
    for action in actions {
        let effects = body_effects(action, &known, definitions);
        let (_, _, calls, _) = super::final_procedures::effects(action.iter(), definitions);
        let callee = |has: fn(&Effects) -> bool| {
            calls
                .iter()
                .filter(|name| known.get(*name).is_some_and(has))
                .min()
                .map_or(String::new(), |name| format!(" (through `{name}`)"))
        };
        if effects.suspends {
            return Err(unsupported(format!(
                "concurrent assertion action that may suspend{}",
                callee(|effects| effects.suspends)
            )));
        }
        if effects.schedules() {
            return Err(unsupported(format!(
                "concurrent assertion action that triggers an event or controls a process{}",
                callee(Effects::schedules)
            )));
        }
        if effects.nonblocking {
            return Err(unsupported(format!(
                "concurrent assertion action that performs a nonblocking assignment{}",
                callee(|effects| effects.nonblocking)
            )));
        }
    }
    Ok(())
}

/// The functions called in concurrent assertion operands, `callees`, with
/// the functions they call: each is automatic or keeps no state, and has
/// no side effects (IEEE 1800-2023 16.6). Called on the operand's sampled
/// values, a function reads current values in its body (16.5.1): it may
/// read any variable, through a hierarchical name too, but write only its
/// own formals, result and locals, and run no system task, timing control
/// or effectful call. A DPI import is not known to be free of effects. A
/// problem in a called function names that function, `(through `g`)`.
fn assertion_functions(
    callees: &[String],
    definitions: &HashMap<&str, &Subroutine>,
    dpi_imports: &HashSet<&str>,
) -> Result<(), AnalyzerError> {
    let mut visited = HashSet::<&str>::default();
    // Each function to check, with the operand's function that calls it.
    let mut pending: Vec<(&str, &str)> = callees
        .iter()
        .rev()
        .map(|name| (name.as_str(), name.as_str()))
        .collect();
    while let Some((name, root)) = pending.pop() {
        if !visited.insert(name) {
            continue;
        }
        let through = (name != root).then(|| format!("through `{name}`"));
        let Some(subroutine) = definitions.get(name) else {
            // A function's body reports the calls it makes; only an
            // operand's own call reaches here.
            return Err(unsupported(if dpi_imports.contains(name) {
                format!("call of DPI import `{name}` in a concurrent assertion operand")
            } else {
                format!("call `{name}` in concurrent assertion operand")
            }));
        };
        if subroutine.is_task {
            return Err(unsupported(format!(
                "call of task `{name}` in a concurrent assertion operand"
            )));
        }
        if name == root
            && subroutine
                .params
                .iter()
                .any(|param| param.direction != crate::procedural::ParamDirection::Input)
        {
            return Err(unsupported(format!(
                "call `{name}` with an output, inout or ref argument in a concurrent assertion operand"
            )));
        }
        if !const_functions::persistent_state_is_unobservable(subroutine)
            || !result_set_by_every_call(subroutine)
        {
            return Err(unsupported(format!(
                "function `{root}` in a concurrent assertion operand keeps state between calls ({})",
                through.as_deref().unwrap_or("16.6")
            )));
        }
        let side_effect = |detail: String| {
            unsupported(format!(
                "function `{root}` in a concurrent assertion operand has a side effect ({})",
                through.clone().unwrap_or(detail)
            ))
        };
        // The names the function owns: its formals, result and locals.
        let mut owned: HashSet<&str> = subroutine
            .params
            .iter()
            .map(|param| param.name.as_str())
            .chain(subroutine.return_var.as_deref())
            .collect();
        for statement in &subroutine.body {
            statement.walk(&mut |statement| {
                if let Stmt::Local { name, .. } = statement {
                    owned.insert(name);
                }
            });
        }
        let mut error = None;
        // The subroutines the function calls, with their arguments.
        let mut calls: Vec<(&str, &[Option<Expr>])> = Vec::new();
        // The subroutines it calls in constant select bounds, whose actuals
        // are not visited as variables.
        let mut bound_calls: Vec<&str> = Vec::new();
        let mut expression = |expr, error: &mut Option<AnalyzerError>| {
            const_functions::visit_expr_calls(expr, &mut |callee, args| match (callee, args) {
                (Callee::Subroutine(callee), const_functions::CallArguments::Expressions(args)) => {
                    calls.push((callee, args));
                }
                // A call in a constant select bound: its actuals are not
                // visited as variables, so it may not write any.
                (Callee::Subroutine(callee), const_functions::CallArguments::Constants(_)) => {
                    calls.push((callee, &[]));
                    bound_calls.push(callee);
                }
                (Callee::System(SystemFunction::TestPlusargs) | Callee::String(_), _) => {}
                (
                    Callee::System(SystemFunction::ValuePlusargs),
                    const_functions::CallArguments::Expressions(args),
                ) => {
                    if let Some(Some(dest)) = args.get(1) {
                        let written = target_names(dest);
                        if written.is_empty() {
                            if error.is_none() {
                                *error = Some(side_effect("`$value$plusargs`".into()));
                            }
                        } else if let Some(outside) =
                            written.into_iter().find(|name| !owned.contains(name))
                            && error.is_none()
                        {
                            *error = Some(side_effect(format!("writes `{outside}`")));
                        }
                    } else if error.is_none() {
                        *error = Some(side_effect("`$value$plusargs`".into()));
                    }
                }
                (callee, _) if callee.is_effectful() && error.is_none() => {
                    *error = Some(side_effect(format!("`{callee}`")));
                }
                _ => {}
            });
        };
        // The defaults of omitted arguments are evaluated by the call.
        for default in subroutine
            .params
            .iter()
            .filter_map(|param| param.default.as_ref())
        {
            expression(default, &mut error);
        }
        for statement in &subroutine.body {
            statement.walk(&mut |statement| {
                for expr in lifetimes::stmt_exprs(statement) {
                    expression(expr, &mut error);
                }
                if error.is_some() {
                    return;
                }
                error = match statement {
                    Stmt::Assign {
                        lhs, nonblocking, ..
                    } if *nonblocking || !owned.contains(lhs.name()) => {
                        Some(side_effect(format!("writes `{}`", lhs.name())))
                    }
                    Stmt::AssignConcat {
                        parts, nonblocking, ..
                    } => parts
                        .iter()
                        .find(|lhs| *nonblocking || !owned.contains(lhs.name()))
                        .map(|lhs| side_effect(format!("writes `{}`", lhs.name()))),
                    Stmt::ProceduralAssign { lhs, .. } | Stmt::Deassign { lhs } => {
                        Some(side_effect(format!("writes `{}`", lhs.name())))
                    }
                    Stmt::SystemTask { task, .. } => Some(side_effect(format!("`{task}`"))),
                    Stmt::DelayedNonblocking { .. }
                    | Stmt::Delay { .. }
                    | Stmt::WaitEvent(_)
                    | Stmt::WaitImplicit { .. }
                    | Stmt::Wait(_)
                    | Stmt::Fork { .. }
                    | Stmt::WaitFork
                    | Stmt::DisableFork
                    | Stmt::DeferActive
                    | Stmt::AssertionRegion { .. } => Some(side_effect("timing control".into())),
                    _ => None,
                };
            });
        }
        // Calls in the select bounds of the targets it assigns, which
        // `stmt_exprs` does not visit: as in other bounds, their actuals
        // are not visited as variables.
        let mut target_calls: Vec<&str> = Vec::new();
        for statement in &subroutine.body {
            statement.walk(&mut |statement| {
                if let Stmt::Call { name, args, .. } = statement {
                    calls.push((name, args));
                }
                let targets = match statement {
                    Stmt::Assign { lhs, .. } => std::slice::from_ref(lhs),
                    Stmt::AssignConcat { parts, .. } => parts.as_slice(),
                    _ => &[],
                };
                for bound in targets.iter().flat_map(lvalue_bounds) {
                    const_functions::visit_const_calls(bound, &mut |callee, _| match callee {
                        Callee::Subroutine(callee) => target_calls.push(callee),
                        Callee::System(SystemFunction::TestPlusargs) | Callee::String(_) => {}
                        callee if callee.is_effectful() && error.is_none() => {
                            error = Some(side_effect(format!("`{callee}`")));
                        }
                        _ => {}
                    });
                }
            });
        }
        for callee in target_calls {
            calls.push((callee, &[]));
            bound_calls.push(callee);
        }
        if let Some(error) = error {
            return Err(error);
        }
        // A called subroutine of the scope may write only the names the
        // function owns, through its arguments, and its body is checked next.
        for (callee, args) in calls {
            let Some(definition) = definitions.get(callee) else {
                return Err(unsupported(if dpi_imports.contains(callee) {
                    format!(
                        "call of DPI import `{callee}` in a concurrent assertion operand (through `{name}`)"
                    )
                } else {
                    format!("call `{callee}` in concurrent assertion operand (through `{name}`)")
                }));
            };
            if definition.is_task {
                return Err(side_effect(format!("calls task `{callee}`")));
            }
            if bound_calls.contains(&callee)
                && definition
                    .params
                    .iter()
                    .any(|param| param.direction.is_written())
            {
                return Err(side_effect(format!(
                    "calls `{callee}` with an output, inout or ref argument in a select bound"
                )));
            }
            for (param, arg) in definition.params.iter().zip(args) {
                if let (true, Some(arg)) = (param.direction.is_written(), arg)
                    && let Some(written) = target_names(arg)
                        .into_iter()
                        .find(|written| !owned.contains(written))
                {
                    return Err(side_effect(format!("writes `{written}`")));
                }
            }
            pending.push((definition.name.as_str(), root));
        }
    }
    Ok(())
}

/// The select bounds of an assignment target.
fn lvalue_bounds(lhs: &LValue) -> Vec<&ConstExpr> {
    match lhs {
        LValue::Ident(_) => Vec::new(),
        LValue::Select {
            msb,
            lsb,
            array_slice_width,
            ..
        } => [msb, lsb].into_iter().chain(array_slice_width).collect(),
        LValue::Object { select, .. } => lvalue_bounds(select),
    }
}

/// Whether every call of `subroutine` sets its result before it returns,
/// so a static function's result, which keeps its value between calls,
/// returns nothing of an earlier call: an automatic function, a function
/// without a result, one whose first statement assigns the result, or one
/// whose every `return` gives a value and that ends with one.
fn result_set_by_every_call(subroutine: &Subroutine) -> bool {
    let Some(result) = subroutine.return_var.as_deref() else {
        return true;
    };
    if subroutine.automatic {
        return true;
    }
    let mut statements = subroutine
        .body
        .iter()
        .filter(|statement| !matches!(statement, Stmt::Local { .. }));
    let first = statements.clone().next();
    if matches!(first, Some(Stmt::Assign { lhs: LValue::Ident(name), .. }) if name == result) {
        return true;
    }
    let mut bare_return = false;
    for statement in &subroutine.body {
        statement.walk(&mut |statement| {
            bare_return |= matches!(statement, Stmt::Return(None));
        });
    }
    !bare_return && matches!(statements.next_back(), Some(Stmt::Return(Some(_))))
}

/// The variables an argument passed to an output, inout or ref formal
/// names, which the call may write.
fn target_names(expr: &Expr) -> Vec<&str> {
    match expr {
        Expr::Ident(name) => vec![name.as_str()],
        Expr::Select { expr, .. } | Expr::Resize { expr, .. } => target_names(expr),
        Expr::Concat(parts) => parts.iter().flat_map(target_names).collect(),
        _ => Vec::new(),
    }
}

fn assigns_nonblocking(body: &[Stmt]) -> bool {
    let mut result = false;
    for statement in body {
        statement.walk(&mut |statement| {
            result |= matches!(
                statement,
                Stmt::Assign {
                    nonblocking: true,
                    ..
                } | Stmt::AssignConcat {
                    nonblocking: true,
                    ..
                } | Stmt::DelayedNonblocking { .. }
            );
        });
    }
    result
}

#[cfg(test)]
thread_local! {
    /// Walks of a body for its own effects.
    static OWN_EFFECT_WALKS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    /// Folds of a subroutine's callees' effects into its own.
    static CALLEE_FOLDS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[cfg(test)]
mod tests {
    #[test]
    fn subroutine_effects_walk_each_body_once() {
        // Each task of a chain calls the next, and the last one waits: the
        // suspension takes a pass per call to reach the first task, which
        // walks each body once, not once per pass.
        let walks = |chain: usize| {
            let tasks = (0..chain)
                .map(|i| {
                    if i + 1 < chain {
                        format!("task automatic t{i}(); t{}(); endtask\n", i + 1)
                    } else {
                        format!("task automatic t{i}(); #1; endtask\n")
                    }
                })
                .collect::<String>();
            let source = format!("module Top;\n{tasks}initial t0();\nendmodule\n");
            super::OWN_EFFECT_WALKS.with(|count| count.set(0));
            crate::analyze_source(&source, std::path::Path::new("effect-walks.sv"))
                .expect("the module analyzes");
            super::OWN_EFFECT_WALKS.with(|count| count.get())
        };
        let step = walks(3) - walks(2);
        assert_eq!(walks(18) - walks(2), 16 * step);
    }

    #[test]
    fn subroutine_effects_fold_callees_linearly_in_call_depth() {
        // The suspension of the last task of a chain reaches the first one
        // through the callers of each task, not through a pass over every
        // task per call.
        let folds = |chain: usize| {
            let tasks = (0..chain)
                .map(|i| {
                    if i + 1 < chain {
                        format!("task automatic t{i}(); t{}(); endtask\n", i + 1)
                    } else {
                        format!("task automatic t{i}(); #1; endtask\n")
                    }
                })
                .collect::<String>();
            let source = format!("module Top;\n{tasks}initial t0();\nendmodule\n");
            super::CALLEE_FOLDS.with(|count| count.set(0));
            crate::analyze_source(&source, std::path::Path::new("effect-folds.sv"))
                .expect("the module analyzes");
            super::CALLEE_FOLDS.with(|count| count.get())
        };
        let step = folds(3) - folds(2);
        assert_eq!(folds(18) - folds(2), 16 * step);
    }
}
