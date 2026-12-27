//! Process-based `disable` of a named block or task (IEEE 1800-2023 9.6.2).
//!
//! A `disable` names a block that runs in another process, or in the same
//! process outside the statement: the block's activity ends and its process
//! continues after the block. A named block that some `disable` of the scope
//! names runs as the one branch of a `fork`-`join`, which records the branch
//! process in a variable of the scope while it runs:
//!
//! ```text
//! begin : b ... end   fork begin handle = self(); armed = 1; ...; armed = 0; end join
//! disable b;          if (armed) begin kill(handle); armed = 0; end
//! ```
//!
//! Killing the branch completes the join, so the process of the block
//! continues after it.
use super::*;

/// The named blocks of a scope that a `disable` reaches from outside them.
#[derive(Default)]
pub(in crate::ast) struct ExternalDisables {
    /// The block IDs marking `disable` statements that name a module task.
    /// Once all the callers are known, these stop every active call (9.6.2).
    task_stops: HashMap<u64, String>,
    /// An exported task can have callers in C outside the SV call graph.
    /// Track its activations inside the task (IEEE 1800-2023 35.9).
    exported_tasks: HashMap<String, u64>,
    /// A context import can be reentered by a callback or from multiple
    /// activations of the same call site. Watch each call in its caller.
    imported_tasks: HashMap<String, u64>,
    /// One generation per task or named block per declaring instance.
    /// A hierarchical copy of the task must still reference that signal.
    pub(super) epochs: std::collections::BTreeSet<u64>,
    /// Tasks whose forks disable an enclosing named block. Each such
    /// block has one process handle, so its task must not be reentrant.
    block_tasks: HashSet<String>,
    /// The simple names that a `disable` of the scope names from outside
    /// every block of that name, found once.
    outside: Option<HashSet<String>>,
    /// The blocks that run as a branch, by name.
    pub(in crate::ast) blocks: HashSet<String>,
    /// The names of more than one such block, which no `disable` from
    /// outside may name.
    pub(in crate::ast) ambiguous: HashSet<String>,
    /// The names that a `disable` outside its block names.
    pub(in crate::ast) targets: Vec<String>,
    /// The labels whose block may run in more than one process at once:
    /// it sits in a fork that a loop, an enclosing fork or a repeating
    /// process can start again while an earlier branch still runs. One
    /// process variable cannot record every activation (9.6.2).
    concurrent: HashSet<String>,
    /// The labels whose block sits in a fork; a repeating process starts
    /// such a fork again, which `concurrent` cannot see in the tokens.
    in_fork: HashSet<String>,
    /// A block in a loop may leave children from several iterations alive.
    in_loop: HashSet<String>,
    /// The handles kept after a `join_any` so that even a later `disable`
    /// reaches surviving children through their completed parent.
    retained: HashSet<String>,
    /// The subroutines each block that runs as a branch calls, by label,
    /// which the scope checks once every subroutine is known.
    pub(in crate::ast) calls: HashMap<String, Vec<String>>,
}

/// Keep registrations in terms of the declaring module's storage before
/// a task is copied into a hierarchical caller (23.8, 35.9). The copies
/// of a task then share a counter with calls in the original instance.
pub(in crate::ast) fn bind_epochs<'a>(
    disables: &ExternalDisables,
    bodies: impl Iterator<Item = &'a mut Vec<Stmt>>,
    signals: &mut Vec<Signal>,
) {
    use celox_design::ProcessOp;
    if disables.epochs.is_empty() {
        return;
    }
    let names: HashMap<_, _> = disables
        .epochs
        .iter()
        .map(|id| {
            let name = format!("disable%{id}%epoch");
            signals.push(Signal::process_control(
                name.clone(),
                control::unsigned_type(64),
            ));
            (format!("64'd{id}"), name)
        })
        .collect();
    for body in bodies {
        for stmt in body {
            stmt.walk_mut(&mut |s| {
                if let Stmt::Eval(Expr::Call {
                    callee:
                        Callee::System(SystemFunction::Process(
                            ProcessOp::WatchBlock | ProcessOp::DisableBlock,
                        )),
                    args,
                    ..
                }) = s
                {
                    for arg in args.iter_mut().flatten() {
                        if let Expr::Literal(id) = arg
                            && let Some(name) = names.get(id)
                        {
                            *arg = Expr::Ident(name.clone());
                        }
                    }
                }
            });
        }
    }
}

/// The variables of the branch of block `label`: its process and whether it
/// runs.
pub(in crate::ast) fn variables(label: &str) -> (String, String) {
    (
        format!("disable%{label}%process"),
        format!("disable%{label}%armed"),
    )
}

/// The variables of the scope that the branch of block `label` keeps.
pub(in crate::ast) fn signals(label: &str, types: &mut semantic_types::TyTable) -> [Signal; 2] {
    let (process, armed) = variables(label);
    [
        Signal::process_control(process, classes::handle(types, processes::CLASS)),
        Signal::process_control(armed, control::unsigned_type(1)),
    ]
}

impl BodyBuilder<'_, '_, '_> {
    /// Whether a `disable` of the scope names block `label` from outside
    /// every block of that name: one inside such a block names that block
    /// or one within it (9.6.2, 23.8).
    fn disabled_from_outside(&mut self, label: &str) -> bool {
        if self.state.disables.outside.is_none() {
            let native = self.tree.declarations();
            let scope = match self.syntax().scope_handle().unit(native) {
                Some(unit) => unit.tokens,
                None => celox_sv_syntax::TokenRange {
                    start: 0,
                    end: native.token_slice().len(),
                },
            };
            let within = |tokens: celox_sv_syntax::TokenRange| {
                scope.start <= tokens.start && tokens.end <= scope.end
            };
            let mut blocks: HashMap<String, Vec<celox_sv_syntax::TokenRange>> = HashMap::default();
            let mut disables = Vec::new();
            let scoped: Vec<_> = native
                .statements
                .iter()
                .filter(|s| within(s.tokens))
                .collect();
            // A block in a fork that a loop or an enclosing fork around the
            // fork can start again may run in two processes at once.
            for statement in &scoped {
                let Some(label) = statement.block_name() else {
                    continue;
                };
                let label = instances::normalize_identifier(&label.spelling);
                let range = statement.tokens;
                blocks.entry(label.clone()).or_default().push(range);
                let contains = |outer: celox_sv_syntax::TokenRange| {
                    outer.start <= range.start && range.end <= outer.end && outer != range
                };
                let ancestors: Vec<_> = scoped
                    .iter()
                    .filter(|other| contains(other.tokens))
                    .collect();
                if ancestors
                    .iter()
                    .any(|other| matches!(other.kind, celox_sv_syntax::StatementKind::Loop { .. }))
                {
                    self.state.disables.in_loop.insert(label.clone());
                }
                let Some(fork) = ancestors
                    .iter()
                    .filter(|other| {
                        matches!(other.kind, celox_sv_syntax::StatementKind::Parallel { .. })
                    })
                    .min_by_key(|other| other.tokens.end - other.tokens.start)
                else {
                    continue;
                };
                self.state.disables.in_fork.insert(label.clone());
                let restarted = ancestors.iter().any(|other| {
                    other.tokens.start <= fork.tokens.start
                        && fork.tokens.end <= other.tokens.end
                        && other.tokens != fork.tokens
                        && matches!(
                            other.kind,
                            celox_sv_syntax::StatementKind::Parallel { .. }
                                | celox_sv_syntax::StatementKind::Loop { .. }
                        )
                });
                if restarted {
                    self.state.disables.concurrent.insert(label);
                }
            }
            for statement in scoped {
                if let celox_sv_syntax::StatementKind::Disable(tokens) = &statement.kind
                    && let Ok(disable_target::Target::Name(name)) =
                        disable_target::resolve(native, *tokens)
                    && name != "fork"
                {
                    disables.push((instances::normalize_identifier(name), tokens.start));
                }
            }
            let outside = disables
                .into_iter()
                .filter(|(name, at)| {
                    !blocks.get(name).is_some_and(|ranges| {
                        ranges
                            .iter()
                            .any(|range| range.start <= *at && *at < range.end)
                    })
                })
                .map(|(name, _)| name)
                .collect();
            self.state.disables.outside = Some(outside);
        }
        self.state
            .disables
            .outside
            .as_ref()
            .is_some_and(|names| names.contains(label))
    }

    /// A block can be disabled from outside it or, when it contains a
    /// fork, by a branch stopping its own enclosing block. In the latter
    /// case `exit` identifies the lexical exits that must stop the process
    /// and all its children, including the issuing branch (9.6.2).
    pub(super) fn external_disable_block(
        &mut self,
        label: String,
        mut body: Vec<Stmt>,
        exit: Option<u64>,
    ) -> Converted<Vec<Stmt>> {
        // A block with no local exits may stay unwrapped. Any external
        // reference to it is then rejected when the module is complete.
        let unwrapped = |body| {
            if exit.is_some() {
                Err(unsupported(
                    "disable of an enclosing block with untracked fork processes",
                ))
            } else {
                Ok(body)
            }
        };
        if self.allow_timing("disable of a named block").is_err()
            || (self.owner.is_some() && exit.is_none())
        {
            return unwrapped(body);
        }
        let outside = self.disabled_from_outside(&label);
        if let Some(task) = &self.owner {
            if !self.task_timing || outside || !self.module_task(task, true)? {
                return unwrapped(body);
            }
            // Reuse the call-site tracking and process-identity checks
            // for an externally disabled task. The lexical stop below
            // still targets the block, so the rest of the task resumes.
            self.state.disables.block_tasks.insert(task.clone());
        }
        if !outside && exit.is_none() {
            return Ok(body);
        }
        // The branch is a process of its own. A statement that would see
        // the difference keeps the block in its process, and a `disable`
        // from outside it unsupported: one that leaves the block other than
        // through its own loops, or ends a block around it; one that asks
        // for the current process; and `wait fork` or `disable fork`, which
        // concern the children of the process that runs them (9.6.1, 9.6.3).
        // One process variable records one activation: a block that a
        // restarted fork may run twice at once stays in its processes.
        // A repeating process is such a restart, though its tokens hold
        // no loop around the fork.
        if self.state.disables.concurrent.contains(&label)
            || (self.repeating && self.state.disables.in_fork.contains(&label))
        {
            return unwrapped(body);
        }
        let mut asks_for_process = false;
        let mut defined = HashSet::default();
        let mut outward = false;
        let mut children = false;
        let mut retain = false;
        let mut calls = Vec::new();
        for stmt in &body {
            let mut target_asks = false;
            let mut target_calls = Vec::new();
            stmt.visit(
                &mut |expr| expr_effects(expr, &mut asks_for_process, &mut calls),
                &mut |lvalue| lvalue_effects(lvalue, &mut target_asks, &mut target_calls),
                &mut |_| {},
            );
            asks_for_process |= target_asks;
            calls.extend(target_calls);
            stmt.walk(&mut |stmt| match stmt {
                Stmt::Block { id, .. } => {
                    defined.insert(*id);
                }
                Stmt::WaitFork | Stmt::DisableFork => children = true,
                Stmt::Fork {
                    join: celox_design::ForkJoin::Any,
                    ..
                } => retain = true,
                Stmt::Fork { join, .. } if *join != celox_design::ForkJoin::All => children = true,
                Stmt::Call { name, .. } => calls.push(name.clone()),
                _ => {}
            });
        }
        for stmt in &body {
            stmt.walk(&mut |stmt| {
                if let Stmt::DisableBlock(id) = stmt {
                    outward |= Some(*id) != exit && !defined.contains(id);
                }
            });
        }
        // The retained handle belongs to one activation. Another iteration
        // must not overwrite it while previous children can still run.
        if leaves_block(&body, false)
            || asks_for_process
            || outward
            || children
            || (retain && (self.repeating || self.state.disables.in_loop.contains(&label)))
        {
            return unwrapped(body);
        }
        // A purely lexical target has the identity of its declaration,
        // even if other scopes contain unrelated blocks of the same name.
        let label = match exit {
            Some(id) if !outside => format!("block%{id}"),
            _ => label,
        };
        if !self.state.disables.blocks.insert(label.clone()) {
            self.state.disables.ambiguous.insert(label);
            return unwrapped(body);
        }
        if let Some(id) = exit {
            for statement in &mut body {
                statement.walk_mut(&mut |stmt| {
                    if matches!(stmt, Stmt::DisableBlock(target) if *target == id) {
                        *stmt = stop(&label);
                    }
                });
            }
            self.state.disables.targets.push(label.clone());
        }
        if retain {
            self.state.disables.retained.insert(label.clone());
        }
        self.state.disables.calls.insert(label.clone(), calls);
        // The branches of blocks inside this one: killing this branch
        // cancels theirs without their disarming statements, so the
        // process that continues after the block disarms them itself
        // before another process can name one of them.
        let mut nested = Vec::new();
        for stmt in &body {
            stmt.walk(&mut |stmt| {
                if let Some(inner) = branch_label(stmt, &self.state.disables)
                    && inner != label
                    && !self.state.disables.retained.contains(&inner)
                    && !nested.contains(&inner)
                {
                    nested.push(inner);
                }
            });
        }
        let mut output = vec![guarded_branch(&label, body, retain)];
        if exit.is_some() && !retain {
            // Killing one's own branch also skips stop()'s cleanup.
            nested.push(label);
        }
        for inner in nested {
            let (process, armed) = variables(&inner);
            output.push(assign(&armed, Expr::Literal("1'b0".into())));
            output.push(assign(&process, Expr::Literal("32'b0".into())));
        }
        Ok(output)
    }

    /// `disable label` of a block outside the statement.
    pub(super) fn external_disable(
        &mut self,
        label: String,
        site: usize,
        module_task: bool,
    ) -> Result<Vec<Stmt>, AnalyzerError> {
        // An external disable needs a process (9.6.2). A function or
        // task runs in the caller's process, including an exported
        // subroutine invoked from a DPI context import (35.9).
        if !matches!(
            self.body,
            system_functions::Body::Initial
                | system_functions::Body::Process
                | system_functions::Body::Subroutine
        ) {
            return Err(unsupported(
                "disable of a named block from outside it in a combinational procedure",
            ));
        }
        if module_task || self.module_task(&label, false)? {
            if let Some(id) = self.context_import(&label) {
                self.state.disables.epochs.insert(id);
                self.state.disables.imported_tasks.insert(label, id);
                return Ok(disable_calls(id));
            }
            if let Some(id) = self.exported_task(&label) {
                self.state.disables.epochs.insert(id);
                self.state.disables.exported_tasks.insert(label, id);
                // Disabling the export itself must resume its C caller
                // normally. Notify all blocked activations and advance
                // the same generation as a disable inside the task.
                return Ok(disable_calls(id));
            }
            let id = self.block_id(site);
            self.state.disables.task_stops.insert(id, label);
            return Ok(vec![Stmt::Block {
                id,
                body: Vec::new(),
            }]);
        }
        let statement = stop(&label);
        self.state.disables.targets.push(label);
        Ok(vec![statement])
    }

    fn context_import(&self, label: &str) -> Option<u64> {
        use celox_sv_syntax::BodyItemKind;
        let syntax = self.syntax().declarations();
        let unit = self.syntax().scope_handle().unit(syntax)?;
        unit.items.iter().find_map(|item| {
            let BodyItemKind::Subroutine(id) = syntax.body_item(*item).kind else {
                return None;
            };
            let task = syntax.subroutine(id);
            (task.name.value() == label
                && task
                    .ports
                    .as_ref()?
                    .iter()
                    .any(|p| crate::ast::dpi::marked(p, syntax, "celox_dpi_caller")))
            .then(|| super::subroutine_block_id(label, task.tokens.start))
        })
    }

    fn exported_task(&self, label: &str) -> Option<u64> {
        use celox_sv_syntax::BodyItemKind;
        let syntax = self.syntax().declarations();
        let unit = self.syntax().scope_handle().unit(syntax)?;
        if !unit.items.iter().any(|item| {
            let BodyItemKind::Dpi(id) = syntax.body_item(*item).kind else {
                return false;
            };
            let declaration = syntax.dpi_declaration(id);
            !declaration.import && declaration.name.value() == label
        }) {
            return None;
        }
        unit.items.iter().find_map(|item| {
            let BodyItemKind::Subroutine(id) = syntax.body_item(*item).kind else {
                return None;
            };
            let task = syntax.subroutine(id);
            (task.name.value() == label
                && task.kind == celox_sv_syntax::SubroutineKind::Task
                && task.scope.is_empty()
                && !task.prototype)
                .then(|| super::subroutine_block_id(label, task.tokens.start))
        })
    }

    /// Bind only a task declared directly in this module. Keep other scopes,
    /// shadowing declarations and indirect calls out of the set of
    /// calls whose activations we can account for.
    fn module_task(&self, label: &str, is_owner: bool) -> Converted<bool> {
        use celox_sv_syntax::{BodyItemKind, SubroutineKind, UnitKind};
        let native = self.syntax().declarations();
        let Some(unit) = self.syntax().scope_handle().unit(native) else {
            return Ok(false);
        };
        if unit.kind != UnitKind::Module
            || !unit.items.iter().any(|id| {
                let BodyItemKind::Subroutine(id) = native.body_item(*id).kind else {
                    return false;
                };
                let task = native.subroutine(id);
                task.kind == SubroutineKind::Task
                    && task.scope.is_empty()
                    && !task.prototype
                    && task.name.value() == label
            })
        {
            return Ok(false);
        }
        let within = |range: celox_sv_syntax::TokenRange| {
            unit.body.start <= range.start && range.end <= unit.body.end
        };
        // A module subroutine can stop a task called from an initial
        // process. Class and generated methods can have another receiver.
        let indirect = self.owner.as_ref().is_some_and(|caller| {
            !unit.items.iter().any(|item| {
                let BodyItemKind::Subroutine(id) = native.body_item(*item).kind else {
                    return false;
                };
                let sub = native.subroutine(id);
                sub.scope.is_empty() && !sub.prototype && sub.name.value() == caller
            })
        });
        if !is_owner
            && (indirect
                || self.owner.is_none() && self.dims.scope_name.is_some()
                || self.names.binds(label)
                || self.dims.get(label).is_some())
            || native
                .subroutines
                .iter()
                .filter(|s| within(s.tokens) && s.name.value() == label)
                .count()
                != 1
            || native.statements.iter().any(|s| {
                within(s.tokens) && s.block_name().is_some_and(|name| name.value() == label)
            })
            || (self.exported_task(label).is_none()
                && native
                    .dpi_declarations
                    .iter()
                    .any(|dpi| within(dpi.tokens) && !dpi.import && dpi.name.value() == label))
        {
            return Err(unsupported(format!(
                "disable statement targeting task `{label}`"
            )));
        }
        Ok(true)
    }
}

fn assign(name: &str, rhs: Expr) -> Stmt {
    Stmt::Assign {
        lhs: LValue::Ident(name.to_string()),
        rhs,
        nonblocking: false,
    }
}

fn guarded_branch(label: &str, body: Vec<Stmt>, retain: bool) -> Stmt {
    let (process, armed) = variables(label);
    let mut branch = vec![
        assign(
            &process,
            events::call(celox_design::ProcessOp::SelfHandleInternal, Vec::new()),
        ),
        assign(&armed, Expr::Literal("1'b1".into())),
    ];
    branch.extend(body);
    // A later disable can still reach children of a completed process
    // through its handle. Otherwise release it so the heap can collect it.
    if !retain {
        branch.push(assign(&armed, Expr::Literal("1'b0".into())));
        branch.push(assign(&process, Expr::Literal("32'b0".into())));
    }
    Stmt::Fork {
        join: celox_design::ForkJoin::All,
        unseeded: false,
        branches: vec![branch],
    }
}

/// A lexical disable in a task can reach other active calls of that
/// declaration (9.6.2). Register the ID only around the timing control.
/// A jump out of a loop or an early return cannot leave it armed. Do not
/// move user code to a child process: self(), random state and fork scope
/// still belong to the caller.
pub(super) fn timing_controls(
    id: u64,
    body: &mut Vec<Stmt>,
    epochs: &mut std::collections::BTreeSet<u64>,
) {
    let mut timed = false;
    for stmt in body.iter() {
        stmt.walk(&mut |s| timed |= is_control(s));
    }
    if timed {
        epochs.insert(id);
        interruptible(id, body, false);
    }
}

fn is_control(stmt: &Stmt) -> bool {
    // A task call can suspend on a control in the callee. Register the
    // enclosing activation for that interval too, or a disable will
    // only take effect when the callee's timer expires.
    matches!(
        stmt,
        Stmt::Delay { .. }
            | Stmt::WaitEvent(_)
            | Stmt::Wait(_)
            | Stmt::WaitFork
            | Stmt::Call { .. }
            | Stmt::Fork {
                unseeded: false,
                ..
            }
    ) || events::blocks(stmt)
}

fn interruptible(id: u64, body: &mut Vec<Stmt>, branch: bool) {
    use celox_design::ProcessOp;
    let notify = |op| Stmt::Eval(events::call(op, vec![Expr::Literal(format!("64'd{id}"))]));
    for mut stmt in std::mem::take(body) {
        if let Stmt::Fork {
            branches,
            unseeded: false,
            ..
        } = &mut stmt
        {
            for child in branches {
                interruptible(id, child, true);
            }
        }
        match &mut stmt {
            control if !branch && is_control(control) => {
                // Lexically nested blocks can enclose the same control.
                // Register their IDs together so leaving that control
                // does not also end a watch in its caller.
                if let Some(Stmt::Eval(Expr::Call {
                    callee: Callee::System(SystemFunction::Process(ProcessOp::WatchBlock)),
                    args,
                    ..
                })) = body.last_mut()
                    && !args.is_empty()
                {
                    args.push(Some(Expr::Literal(format!("64'd{id}"))));
                    body.push(stmt);
                    continue;
                }
                if matches!(control, Stmt::Call { .. }) {
                    body.push(Stmt::Eval(events::call(
                        ProcessOp::WatchBlock,
                        vec![
                            Expr::Literal("64'd0".into()),
                            Expr::Literal(format!("64'd{id}")),
                        ],
                    )));
                } else {
                    body.push(notify(ProcessOp::WatchBlock));
                }
                body.push(stmt);
                body.push(Stmt::Eval(events::call(ProcessOp::WatchBlock, Vec::new())));
                continue;
            }
            Stmt::DisableBlock(target) if *target == id => {
                if branch {
                    // A child cannot jump to its parent. The scheduler
                    // advances the generation and ends this child.
                    body.push(notify(ProcessOp::DisableBlock));
                    continue;
                }
                body.push(notify(ProcessOp::DisableBlock))
            }
            Stmt::If {
                then_body,
                else_body,
                ..
            } => {
                interruptible(id, then_body, branch);
                interruptible(id, else_body, branch);
            }
            Stmt::Case { items, default, .. } => {
                for item in items {
                    interruptible(id, &mut item.body, branch);
                }
                if let Some(default) = default {
                    interruptible(id, default, branch);
                }
            }
            Stmt::Loop {
                init, step, body, ..
            } => {
                interruptible(id, init, branch);
                interruptible(id, step, branch);
                interruptible(id, body, branch);
            }
            Stmt::Block { body, .. } => interruptible(id, body, branch),
            _ => {}
        }
        body.push(stmt);
    }
}

fn stop(label: &str) -> Stmt {
    let (process, armed) = variables(label);
    Stmt::If {
        condition: Expr::Ident(armed.clone()),
        then_body: vec![
            Stmt::Eval(events::call(
                celox_design::ProcessOp::Kill,
                vec![Expr::Ident(process.clone())],
            )),
            Stmt::Assign {
                lhs: LValue::Ident(armed),
                rhs: Expr::Literal("1'b0".into()),
                nonblocking: false,
            },
            Stmt::Assign {
                lhs: LValue::Ident(process),
                rhs: Expr::Literal("32'b0".into()),
                nonblocking: false,
            },
        ],
        else_body: Vec::new(),
    }
}

/// Each call site has at most one active call: a regular process runs
/// sequentially even when it loops, and waits for every branch of a
/// `fork`-`join` before returning to that site. Detached forks and calls
/// inside subroutines can re-enter a site, so leave these unsupported.
/// Independent sites, including parallel callers of the same task, get
/// distinct branches. A `disable` stops *all* of them (9.6.2).
pub(in crate::ast) fn task_calls<'a>(
    disables: &mut ExternalDisables,
    local: &mut [Subroutine],
    imported: &[std::sync::Arc<Subroutine>],
    dpi_imports: impl Iterator<Item = &'a str>,
    other_bodies: impl Iterator<Item = &'a [Stmt]>,
    processes: &mut [InitialProcess],
    counter: &mut usize,
) -> Converted<()> {
    if !disables.imported_tasks.is_empty() {
        for body in processes
            .iter_mut()
            .map(|p| &mut p.body)
            .chain(local.iter_mut().map(|s| &mut s.body))
        {
            watch_imports(&disables.imported_tasks, body, counter);
        }
    }
    for (name, &id) in &disables.exported_tasks {
        let Some(task) = local
            .iter_mut()
            .find(|s| s.is_task && !s.class_member && s.name == *name)
        else {
            return Err(unsupported("disable of an unresolved exported task"));
        };
        let mut targeted = false;
        for stmt in &task.body {
            stmt.walk(&mut |s| {
                targeted |= matches!(s, Stmt::Block { id: owner, .. } if *owner == id);
            });
        }
        if !targeted {
            let mut body = std::mem::take(&mut task.body);
            timing_controls(id, &mut body, &mut disables.epochs);
            task.body.push(Stmt::Block { id, body });
        }
    }
    if disables.task_stops.is_empty() && disables.block_tasks.is_empty() {
        return Ok(());
    }
    let dpi_imports: HashSet<_> = dpi_imports.collect();
    let mut found = HashSet::default();
    let mut sites: HashMap<String, Vec<String>> = disables
        .block_tasks
        .iter()
        .map(|name| (name.clone(), Vec::new()))
        .collect();
    for body in processes
        .iter()
        .map(|p| &p.body)
        .chain(local.iter().map(|s| &s.body))
    {
        for stmt in body {
            stmt.walk(&mut |stmt| {
                if let Stmt::Block { id, .. } = stmt
                    && let Some(name) = disables.task_stops.get(id)
                {
                    found.insert(*id);
                    sites.entry(name.clone()).or_default();
                }
            });
        }
    }
    let unsupported_call =
        || unsupported("disable statement targeting a task with untracked calls");
    if found.len() != disables.task_stops.len() {
        return Err(unsupported_call());
    }
    let mut untracked = Vec::new();
    let mut known = HashMap::default();
    for subroutine in local.iter().chain(imported.iter().map(|s| &**s)) {
        module_elaboration::subroutine_calls(subroutine, &mut untracked);
        known.insert(subroutine.name.as_str(), subroutine);
    }
    for body in other_bodies {
        module_elaboration::stmt_calls(body, &mut untracked);
    }
    if untracked.iter().any(|name| sites.contains_key(*name))
        || sites.keys().any(|name| {
            !known
                .get(name.as_str())
                .is_some_and(|task| task.is_task && !task.class_member)
        })
    {
        return Err(unsupported_call());
    }
    let mut branches: HashMap<u64, Stmt> = HashMap::default();
    for process in processes.iter_mut() {
        let mut calls = Vec::new();
        module_elaboration::stmt_calls(&process.body, &mut calls);
        let count = calls
            .iter()
            .filter(|name| sites.contains_key(**name))
            .count();
        if count == 0 {
            continue;
        }
        // The process checks below need the whole call graph, including
        // the caller's other calls. A hierarchical signature, for example,
        // does not yet have its body at this stage.
        let mut seen = HashSet::default();
        while let Some(name) = calls.pop() {
            if seen.insert(name) {
                let Some(subroutine) = known.get(name) else {
                    // A direct import runs to completion in C. Context
                    // imports and tasks have a wrapper whose SV callees
                    // are included in the ordinary walk (35.9).
                    if dpi_imports.contains(name) {
                        continue;
                    }
                    return Err(unsupported_call());
                };
                module_elaboration::subroutine_calls(subroutine, &mut calls);
            }
        }
        // An enclosing named branch would have to disarm this new child
        // when killed. Its cleanup has already been emitted at this stage.
        let mut detached = false;
        for stmt in &process.body {
            stmt.walk(&mut |stmt| {
                detached |= matches!(stmt, Stmt::Fork { join, .. } if *join != celox_design::ForkJoin::All)
                    || branch_label(stmt, disables).is_some();
            });
        }
        if process.kind != celox_design::ProcessKind::Regular
            || process.synthetic
            || process.assertion_actions
            || detached
        {
            return Err(unsupported_call());
        }
        // Mark the call sites first. Installing the branches during the
        // walk would revisit the calls in the branches themselves.
        let first = branches.len();
        for stmt in &mut process.body {
            stmt.walk_mut(&mut |stmt| {
                let Stmt::Call { name, .. } = stmt else {
                    return;
                };
                let Some(labels) = sites.get_mut(name) else {
                    return;
                };
                let label = task_site(name, labels.len());
                labels.push(label.clone());
                disables.calls.insert(label.clone(), vec![name.clone()]);
                disables.targets.push(label.clone());
                if !disables.blocks.insert(label.clone()) {
                    disables.ambiguous.insert(label.clone());
                }
                let id = *counter as u64;
                *counter += 1;
                let call = std::mem::replace(
                    stmt,
                    Stmt::Block {
                        id,
                        body: Vec::new(),
                    },
                );
                branches.insert(id, guarded_branch(&label, vec![call], false));
            });
        }
        if branches.len() - first != count {
            return Err(unsupported_call());
        }
    }
    // A lexical disable in a task must terminate the named block in
    // every concurrent activation (9.6.2). Do not share a single handle
    // between independent callers, even for an automatic task.
    if sites.iter().any(|(name, labels)| {
        labels.is_empty() || labels.len() > 1 && disables.block_tasks.contains(name)
    }) {
        return Err(unsupported_call());
    }
    for body in processes
        .iter_mut()
        .map(|p| &mut p.body)
        .chain(local.iter_mut().map(|s| &mut s.body))
    {
        for stmt in body {
            stmt.walk_mut(&mut |stmt| {
                let Stmt::Block { id, body } = stmt else {
                    return;
                };
                if let Some(branch) = branches.remove(id) {
                    *stmt = branch;
                } else if let Some(name) = disables.task_stops.get(id) {
                    // A disable issued by an SV subroutine can be
                    // executing in a branch it must stop or a descendant.
                    // Kill all other active callers before that branch:
                    // terminating the current process also ends this walk.
                    let labels = &sites[name];
                    if labels.len() > 1 {
                        for label in labels {
                            let (handle, _) = variables(label);
                            body.push(Stmt::If {
                                condition: Expr::Binary {
                                    left: Box::new(Expr::Ident(handle.clone())),
                                    op: BinaryOp::Ne,
                                    right: Box::new(events::call(
                                        celox_design::ProcessOp::SelfHandleInternal,
                                        vec![Expr::Ident(handle)],
                                    )),
                                },
                                then_body: vec![stop(label)],
                                else_body: Vec::new(),
                            });
                        }
                    }
                    body.extend(labels.iter().map(|label| stop(label)));
                }
            });
        }
    }
    if !branches.is_empty() {
        return Err(unsupported_call());
    }
    Ok(())
}

/// Notify the scheduler and take a local exit in the same generation
/// as the task's own disable. A callback can itself be inside the call.
fn disable_calls(id: u64) -> Vec<Stmt> {
    let notify = events::call(
        celox_design::ProcessOp::DisableBlock,
        vec![Expr::Literal(format!("64'd{id}"))],
    );
    vec![Stmt::Block {
        id,
        body: vec![Stmt::Eval(notify), Stmt::DisableBlock(id)],
    }]
}

/// A context import participates in the caller's process. Register its
/// watch before entering C to retain the outer host call, if any. Collect
/// calls before replacing them so the walk never visits its own output.
fn watch_imports(targets: &HashMap<String, u64>, body: &mut [Stmt], counter: &mut usize) {
    let mut calls = HashMap::default();
    for stmt in &mut *body {
        stmt.walk_mut(&mut |s| {
            if let Stmt::Call { name, .. } = s
                && let Some(&id) = targets.get(name)
            {
                let key = *counter as u64;
                *counter += 1;
                let call = std::mem::replace(
                    s,
                    Stmt::Block {
                        id: key,
                        body: Vec::new(),
                    },
                );
                let mut watched = vec![call];
                interruptible(id, &mut watched, false);
                calls.insert(key, Stmt::Block { id, body: watched });
            }
        });
    }
    for stmt in body {
        stmt.walk_mut(&mut |s| {
            if let Stmt::Block { id, .. } = s
                && let Some(call) = calls.remove(id)
            {
                *s = call;
            }
        });
    }
}

fn task_site(task: &str, index: usize) -> String {
    format!("task%{task}%{index}")
}

impl crate::ir::Module {
    /// Whether `task` has local callers tracked by `disable`. Importing
    /// this task into another module would bypass those call sites.
    pub fn tracks_task_calls(&self, task: &str) -> bool {
        let (first, _) = variables(&task_site(task, 0));
        self.signals().iter().any(|signal| signal.name() == first)
    }
}

/// Whether `stmts` leave the block they are in other than through a loop
/// among them: a `return`, or a `break` or `continue` outside such a loop.
fn leaves_block(stmts: &[Stmt], in_loop: bool) -> bool {
    stmts.iter().any(|stmt| match stmt {
        Stmt::Return(_) => true,
        Stmt::Break | Stmt::Continue => !in_loop,
        Stmt::If {
            then_body,
            else_body,
            ..
        } => leaves_block(then_body, in_loop) || leaves_block(else_body, in_loop),
        Stmt::Case { items, default, .. } => {
            items.iter().any(|item| leaves_block(&item.body, in_loop))
                || default
                    .as_deref()
                    .is_some_and(|body| leaves_block(body, in_loop))
        }
        Stmt::Loop {
            init, step, body, ..
        } => leaves_block(init, in_loop) || leaves_block(step, in_loop) || leaves_block(body, true),
        Stmt::Block { body, .. } => leaves_block(body, in_loop),
        Stmt::Fork { branches, .. } => branches.iter().any(|branch| leaves_block(branch, false)),
        _ => false,
    })
}

/// What an expression does to the process that evaluates it: whether it
/// asks for that process, and the subroutines it calls.
fn expr_effects(expr: &Expr, asks: &mut bool, calls: &mut Vec<String>) {
    *asks |= calls_self_handle(expr);
    const_functions::visit_expr_calls(expr, &mut |callee, _| {
        if let Callee::Subroutine(name) = callee {
            calls.push(name.clone());
        }
    });
}

/// The same for a constant expression, which holds the calls of an
/// assignment target's runtime selectors.
fn const_effects(expr: &ConstExpr, asks: &mut bool, calls: &mut Vec<String>) {
    const_functions::visit_const_calls(expr, &mut |callee, _| match callee {
        Callee::System(SystemFunction::Process(celox_design::ProcessOp::SelfHandle)) => {
            *asks = true
        }
        Callee::Subroutine(name) => calls.push(name.clone()),
        _ => {}
    });
}

/// Whether a call draws on or observes the calling process's random
/// stream (18.13, 20.14, 9.7): a branch of a synthetic fork has a stream
/// of its own, seeded from its parent, so such a call in the branch or
/// in the process around it does not continue the original stream.
fn uses_random(callee: &Callee) -> bool {
    match callee {
        Callee::System(SystemFunction::Process(op)) => matches!(
            op,
            celox_design::ProcessOp::Srandom
                | celox_design::ProcessOp::GetRandstate
                | celox_design::ProcessOp::SetRandstate
        ),
        Callee::System(function) => matches!(
            function,
            SystemFunction::Random
                | SystemFunction::DistUniform
                | SystemFunction::DistNormal
                | SystemFunction::DistExponential
                | SystemFunction::DistPoisson
                | SystemFunction::DistChiSquare
                | SystemFunction::DistT
                | SystemFunction::DistErlang
                | SystemFunction::Urandom
                | SystemFunction::UrandomRange
                | SystemFunction::ScopeRandomize
                | SystemFunction::ScopeRandomizeEnum
        ),
        // Construction seeds the object from the process's stream
        // (18.14.3), as a constrained scope randomization does the
        // object it solves in, and `shuffle` draws on it: the same
        // operations the out-of-line classifier counts as random.
        Callee::Object(op) => matches!(
            &**op,
            ObjectOp::New { .. }
                | ObjectOp::ScopeRandomize(_)
                | ObjectOp::Container {
                    op: ContainerOp::Shuffle,
                    ..
                }
        ),
        _ => false,
    }
}

/// Whether an expression or an assignment target uses the process's
/// random stream, through any of its calls.
fn expr_randomizes(expr: &Expr) -> bool {
    let mut found = false;
    const_functions::visit_expr_calls(expr, &mut |callee, _| found |= uses_random(callee));
    found
}

fn const_randomizes(expr: &ConstExpr) -> bool {
    let mut found = false;
    const_functions::visit_const_calls(expr, &mut |callee, _| found |= uses_random(callee));
    found
}

fn lvalue_randomizes(lvalue: &LValue) -> bool {
    match lvalue {
        LValue::Ident(_) => false,
        LValue::Select {
            msb,
            lsb,
            array_slice_width,
            ..
        } => {
            const_randomizes(msb)
                || const_randomizes(lsb)
                || array_slice_width.as_ref().is_some_and(const_randomizes)
        }
        LValue::Object {
            place,
            select,
            guards,
            ..
        } => {
            guards.iter().any(expr_randomizes)
                || place_randomizes(place)
                || lvalue_randomizes(select)
        }
    }
}

fn place_randomizes(place: &ObjectPlace) -> bool {
    match place {
        ObjectPlace::Property { handle, .. } => expr_randomizes(handle),
        ObjectPlace::Element {
            container, index, ..
        } => expr_randomizes(container) || expr_randomizes(index),
        ObjectPlace::Member { outer, .. } => place_randomizes(outer),
    }
}

/// Whether some process that runs a block as a branch uses its random
/// stream, in the branch or around it, directly or through a subroutine
/// it calls: the branch would continue a different stream (9.6.2).
pub(in crate::ast) fn random_state_may_change<'a>(
    disables: &ExternalDisables,
    bodies: impl Iterator<Item = &'a [Stmt]>,
    randomizes: &HashSet<String>,
) -> bool {
    bodies.into_iter().any(|body| {
        let mut present = false;
        let mut random = false;
        for stmt in body {
            stmt.walk(&mut |stmt| {
                present |= branch_label(stmt, disables)
                    .is_some_and(|label| disables.targets.contains(&label));
            });
            let mut named = Vec::new();
            let mut called = Vec::new();
            let mut target_calls = Vec::new();
            let mut target_random = false;
            stmt.visit(
                &mut |expr| {
                    random |= expr_randomizes(expr);
                    const_functions::visit_expr_calls(expr, &mut |callee, _| {
                        if let Callee::Subroutine(name) = callee {
                            named.push(name.clone());
                        }
                    });
                },
                &mut |lvalue| {
                    target_random |= lvalue_randomizes(lvalue);
                    // A selector may call the randomizing subroutine:
                    // its calls are the target's, not the expression's.
                    let mut asks = false;
                    lvalue_effects(lvalue, &mut asks, &mut target_calls);
                },
                &mut |name| called.push(name.to_string()),
            );
            named.extend(called);
            named.extend(target_calls);
            random |= target_random || named.iter().any(|name| randomizes.contains(name));
        }
        present && random
    })
}

/// Whether some process that runs a block as a branch names its own
/// process, in or around the branch, directly or through a subroutine:
/// another process can then suspend, resume or await that handle, which
/// names the process around the branch, not the branch itself, so the
/// block would keep running (9.6.2, 9.7).
pub(in crate::ast) fn own_process_may_be_named<'a>(
    disables: &ExternalDisables,
    bodies: impl Iterator<Item = &'a [Stmt]>,
    needs: &HashSet<String>,
) -> bool {
    bodies.into_iter().any(|body| {
        let mut present = false;
        let mut named = false;
        let mut retained = false;
        let mut waits = false;
        for stmt in body {
            stmt.walk(&mut |stmt| {
                if let Some(label) = branch_label(stmt, disables)
                    && disables.targets.contains(&label)
                {
                    present = true;
                    retained |= disables.retained.contains(&label);
                }
                // The waiting process must see the original direct children,
                // not the synthetic process that ran their join_any (9.6.1).
                waits |= matches!(stmt, Stmt::WaitFork);
            });
            let mut target_asks = false;
            let mut called = Vec::new();
            let mut expr_calls = Vec::new();
            let mut named_calls = Vec::new();
            stmt.visit(
                &mut |expr| {
                    named |= calls_self_handle(expr);
                    // A function in an expression may capture the
                    // process for its caller, as a statement call may.
                    const_functions::visit_expr_calls(expr, &mut |callee, _| {
                        if let Callee::Subroutine(name) = callee {
                            expr_calls.push(name.clone());
                        }
                    });
                },
                &mut |lvalue| {
                    let mut calls = Vec::new();
                    lvalue_effects(lvalue, &mut target_asks, &mut calls);
                    called.extend(calls);
                },
                &mut |name| named_calls.push(name.to_string()),
            );
            called.extend(expr_calls);
            called.extend(named_calls);
            named |= target_asks || called.iter().any(|name| needs.contains(name));
        }
        (present && named) || (retained && waits)
    })
}

/// The calls in an assignment target: its selectors and, for a class or
/// container place, the expressions that name the place. `Stmt::visit`
/// passes a target to its lvalue callback, not its expression one.
fn lvalue_effects(lvalue: &LValue, asks: &mut bool, calls: &mut Vec<String>) {
    match lvalue {
        LValue::Ident(_) => {}
        LValue::Select {
            msb,
            lsb,
            array_slice_width,
            ..
        } => {
            const_effects(msb, asks, calls);
            const_effects(lsb, asks, calls);
            if let Some(width) = array_slice_width {
                const_effects(width, asks, calls);
            }
        }
        LValue::Object {
            place,
            select,
            guards,
            ..
        } => {
            for guard in guards {
                expr_effects(guard, asks, calls);
            }
            place_effects(place, asks, calls);
            lvalue_effects(select, asks, calls);
        }
    }
}

/// The expressions that name a class or container place.
fn place_effects(place: &ObjectPlace, asks: &mut bool, calls: &mut Vec<String>) {
    match place {
        ObjectPlace::Property { handle, .. } => expr_effects(handle, asks, calls),
        ObjectPlace::Element {
            container, index, ..
        } => {
            expr_effects(container, asks, calls);
            expr_effects(index, asks, calls);
        }
        ObjectPlace::Member { outer, .. } => place_effects(outer, asks, calls),
    }
}

/// The subroutines that would see a different process as a branch of a
/// `fork`, and those that leave detached children with the caller: one
/// whose body, or a subroutine it calls, asks for the current process,
/// waits for or disables the caller's forked children, or starts a
/// `fork` its children outlive (9.6.1, 9.6.2, 9.6.3). Their callers
/// cannot tell from the call alone, so a block that calls one stays in
/// its process (see `BodyBuilder::external_disable_block`).
pub(in crate::ast) fn subroutine_process_effects<'a>(
    subroutines: impl Iterator<Item = &'a Subroutine>,
) -> (HashSet<String>, HashSet<String>, HashSet<String>) {
    let mut scanned = Vec::new();
    for subroutine in subroutines {
        let mut needs = false;
        let mut spawns = false;
        let mut randomizes = false;
        let mut callees = Vec::new();
        // A call may leave a default actual for later expansion. Check
        // it before moving the call into a branch of its own (13.5.3).
        for default in subroutine.params.iter().filter_map(|p| p.default.as_ref()) {
            expr_effects(default, &mut needs, &mut callees);
            randomizes |= expr_randomizes(default);
        }
        for stmt in subroutine.body.iter().chain(&subroutine.sensitivity_body) {
            let mut target_asks = false;
            let mut target_calls = Vec::new();
            let mut target_randomizes = false;
            stmt.visit(
                &mut |expr| {
                    expr_effects(expr, &mut needs, &mut callees);
                    randomizes |= expr_randomizes(expr);
                },
                &mut |lvalue| {
                    lvalue_effects(lvalue, &mut target_asks, &mut target_calls);
                    target_randomizes |= lvalue_randomizes(lvalue);
                },
                &mut |_| {},
            );
            needs |= target_asks;
            randomizes |= target_randomizes;
            callees.extend(target_calls);
            stmt.walk(&mut |stmt| match stmt {
                Stmt::WaitFork | Stmt::DisableFork => needs = true,
                Stmt::Fork { join, .. } if *join != celox_design::ForkJoin::All => {
                    needs = true;
                    spawns = true;
                }
                Stmt::Call { name, .. } => callees.push(name.clone()),
                _ => {}
            });
        }
        scanned.push((subroutine.name.clone(), needs, spawns, randomizes, callees));
    }
    let (mut needs, mut spawns, mut randomizes) =
        (HashSet::default(), HashSet::default(), HashSet::default());
    loop {
        let previous = (needs.len(), spawns.len(), randomizes.len());
        for (name, direct_needs, direct_spawns, direct_randomizes, callees) in &scanned {
            if (*direct_needs || callees.iter().any(|callee| needs.contains(callee)))
                && !needs.contains(name)
            {
                needs.insert(name.clone());
            }
            if (*direct_spawns || callees.iter().any(|callee| spawns.contains(callee)))
                && !spawns.contains(name)
            {
                spawns.insert(name.clone());
            }
            if (*direct_randomizes || callees.iter().any(|callee| randomizes.contains(callee)))
                && !randomizes.contains(name)
            {
                randomizes.insert(name.clone());
            }
        }
        if (needs.len(), spawns.len(), randomizes.len()) == previous {
            return (needs, spawns, randomizes);
        }
    }
}

/// Whether some process that runs a block as a branch may hold forked
/// children the branch would start early: the synthetic `fork`-`join`
/// suspends its process, which starts the children pending since its
/// last suspension, where the block itself suspends nowhere (9.6.2).
/// A detached fork of the process, or a call of a subroutine that
/// starts one, outside the branch counts; the fork the branch sits in
/// does not, as its process holds no children when it starts.
pub(in crate::ast) fn pending_children_may_precede<'a>(
    disables: &ExternalDisables,
    bodies: impl Iterator<Item = &'a [Stmt]>,
    spawns: &HashSet<String>,
) -> bool {
    bodies.into_iter().any(|body| {
        let mut found = false;
        scan_pending(body, disables, spawns, &mut found);
        found
    })
}

/// Scan one process for a branch it runs that its detached children may
/// precede, and record it in `found`.
fn scan_pending(
    stmts: &[Stmt],
    disables: &ExternalDisables,
    spawns: &HashSet<String>,
    found: &mut bool,
) {
    let mut present = HashSet::default();
    let mut pending = false;
    scan_context(stmts, disables, spawns, &mut present, &mut pending, found);
    *found |= pending && present.iter().any(|label| disables.targets.contains(label));
}

/// Scan `stmts` of one process for the branches of `disables` and for
/// detached children it may hold, without entering a branch itself. A
/// fork's branches are processes of their own, which hold no children
/// when they start; the fork itself leaves its children with this
/// process when it does not join them all.
fn scan_context(
    stmts: &[Stmt],
    disables: &ExternalDisables,
    spawns: &HashSet<String>,
    present: &mut HashSet<String>,
    pending: &mut bool,
    found: &mut bool,
) {
    for stmt in stmts {
        if let Some(label) = branch_label(stmt, disables) {
            present.insert(label);
            continue;
        }
        match stmt {
            Stmt::Fork { join, branches, .. } => {
                for branch in branches {
                    scan_pending(branch, disables, spawns, found);
                }
                *pending |= *join != celox_design::ForkJoin::All;
            }
            Stmt::If {
                condition,
                then_body,
                else_body,
            } => {
                *pending |= expr_spawns(condition, spawns);
                scan_context(then_body, disables, spawns, present, pending, found);
                scan_context(else_body, disables, spawns, present, pending, found);
            }
            Stmt::Case {
                selector,
                items,
                default,
                ..
            } => {
                *pending |= expr_spawns(selector, spawns);
                for item in items {
                    for label in &item.labels {
                        match label {
                            crate::procedural::CaseLabel::Value(value) => {
                                *pending |= expr_spawns(value, spawns)
                            }
                            crate::procedural::CaseLabel::Range { low, high } => {
                                *pending |= expr_spawns(low, spawns) || expr_spawns(high, spawns)
                            }
                        }
                    }
                    scan_context(&item.body, disables, spawns, present, pending, found);
                }
                if let Some(default) = default {
                    scan_context(default, disables, spawns, present, pending, found);
                }
            }
            Stmt::Loop {
                kind,
                init,
                condition,
                step,
                body,
            } => {
                if let crate::procedural::LoopKind::Repeat(count) = kind {
                    *pending |= expr_spawns(count, spawns);
                }
                if let Some(condition) = condition {
                    *pending |= expr_spawns(condition, spawns);
                }
                scan_context(init, disables, spawns, present, pending, found);
                scan_context(step, disables, spawns, present, pending, found);
                scan_context(body, disables, spawns, present, pending, found);
            }
            Stmt::Block { body, .. } => {
                scan_context(body, disables, spawns, present, pending, found)
            }
            Stmt::DelayedNonblocking {
                control,
                assignment,
                ..
            } => {
                scan_context(
                    std::slice::from_ref(&**control),
                    disables,
                    spawns,
                    present,
                    pending,
                    found,
                );
                scan_context(
                    std::slice::from_ref(&**assignment),
                    disables,
                    spawns,
                    present,
                    pending,
                    found,
                );
            }
            _ => {
                let mut calls = Vec::new();
                let mut named = Vec::new();
                let mut asks = false;
                stmt.visit(
                    &mut |expr| expr_effects(expr, &mut asks, &mut calls),
                    &mut |_| {},
                    &mut |name| named.push(name.to_string()),
                );
                calls.extend(named);
                *pending |= calls.iter().any(|name| spawns.contains(name));
            }
        }
    }
}

/// Take the branch off every block no elaborated `disable` names from
/// outside it: token discovery also sees `disable` statements of
/// unselected generate branches, which elaborate to nothing, and a
/// wrapper without a target only adds a suspension (9.6.2). The
/// branch's first two statements record its process, so the rest of
/// the branch is the block again.
pub(in crate::ast) fn unwrap_without_elaborated_target<'a>(
    disables: &mut ExternalDisables,
    bodies: impl Iterator<Item = &'a mut Vec<Stmt>>,
) {
    let targets: HashSet<&str> = disables.targets.iter().map(String::as_str).collect();
    let unwanted: HashSet<String> = disables
        .blocks
        .iter()
        .filter(|label| !targets.contains(label.as_str()))
        .cloned()
        .collect();
    if unwanted.is_empty() {
        return;
    }
    for body in bodies {
        *body = unwrap_stmts(std::mem::take(body), &unwanted, disables);
    }
    disables.blocks.retain(|label| !unwanted.contains(label));
    disables.calls.retain(|label, _| !unwanted.contains(label));
}

/// `stmts` with the branches of the blocks in `unwanted` replaced by
/// their bodies.
fn unwrap_stmts(
    stmts: Vec<Stmt>,
    unwanted: &HashSet<String>,
    disables: &ExternalDisables,
) -> Vec<Stmt> {
    // The variables of an unwrapped block, which no statement may keep
    // assigning: the branch ends with one that disarms it.
    let compiler: HashSet<String> = unwanted
        .iter()
        .flat_map(|label| {
            let (process, armed) = variables(label);
            [process, armed]
        })
        .collect();
    let mut output = Vec::new();
    for stmt in stmts {
        if let Stmt::Assign {
            lhs: LValue::Ident(name),
            ..
        } = &stmt
            && compiler.contains(name)
        {
            continue;
        }
        if let Some(label) = branch_label(&stmt, disables)
            && unwanted.contains(&label)
        {
            let Stmt::Fork { branches, .. } = stmt else {
                unreachable!("a branch is a fork");
            };
            let mut branch = branches.into_iter().next().unwrap_or_default();
            let body = if branch.len() > 2 {
                branch.split_off(2)
            } else {
                Vec::new()
            };
            output.extend(unwrap_stmts(body, unwanted, disables));
            continue;
        }
        output.push(match stmt {
            Stmt::If {
                condition,
                then_body,
                else_body,
            } => Stmt::If {
                condition,
                then_body: unwrap_stmts(then_body, unwanted, disables),
                else_body: unwrap_stmts(else_body, unwanted, disables),
            },
            Stmt::Case {
                kind,
                selector,
                items,
                default,
            } => Stmt::Case {
                kind,
                selector,
                items: items
                    .into_iter()
                    .map(|item| crate::procedural::CaseItemBase {
                        labels: item.labels,
                        body: unwrap_stmts(item.body, unwanted, disables),
                    })
                    .collect(),
                default: default.map(|body| unwrap_stmts(body, unwanted, disables)),
            },
            Stmt::Loop {
                kind,
                init,
                condition,
                step,
                body,
            } => Stmt::Loop {
                kind,
                init: unwrap_stmts(init, unwanted, disables),
                condition,
                step: unwrap_stmts(step, unwanted, disables),
                body: unwrap_stmts(body, unwanted, disables),
            },
            Stmt::Fork {
                join,
                unseeded,
                branches,
            } => Stmt::Fork {
                join,
                unseeded,
                branches: branches
                    .into_iter()
                    .map(|branch| unwrap_stmts(branch, unwanted, disables))
                    .collect(),
            },
            Stmt::Block { id, body } => Stmt::Block {
                id,
                body: unwrap_stmts(body, unwanted, disables),
            },
            Stmt::DelayedNonblocking {
                control,
                assignment,
                drive,
            } => Stmt::DelayedNonblocking {
                drive,
                control: Box::new(
                    unwrap_stmts(vec![*control], unwanted, disables)
                        .into_iter()
                        .next()
                        .unwrap(),
                ),
                assignment: Box::new(
                    unwrap_stmts(vec![*assignment], unwanted, disables)
                        .into_iter()
                        .next()
                        .unwrap(),
                ),
            },
            stmt => stmt,
        });
    }
    output
}

/// Whether `expr` calls a subroutine in `spawns`.
fn expr_spawns(expr: &Expr, spawns: &HashSet<String>) -> bool {
    let mut calls = Vec::new();
    let mut asks = false;
    expr_effects(expr, &mut asks, &mut calls);
    calls.iter().any(|name| spawns.contains(name))
}

/// The label whose branch `stmt` is, if it is one: the `fork`-`join`
/// that records the process of a block a `disable` ends from outside.
fn branch_label(stmt: &Stmt, disables: &ExternalDisables) -> Option<String> {
    let Stmt::Fork {
        join: celox_design::ForkJoin::All,
        branches,
        ..
    } = stmt
    else {
        return None;
    };
    let [branch] = branches.as_slice() else {
        return None;
    };
    let Some(Stmt::Assign {
        lhs: LValue::Ident(name),
        ..
    }) = branch.first()
    else {
        return None;
    };
    disables
        .blocks
        .iter()
        .find(|label| variables(label).0 == *name)
        .cloned()
}

/// Whether a block that runs as a branch calls a subroutine that needs
/// its caller's process, which the scope knows only once every
/// subroutine of it is lowered.
pub(in crate::ast) fn calls_subroutine_that_needs_its_process(
    disables: &ExternalDisables,
    needs: &HashSet<String>,
) -> bool {
    disables.targets.iter().any(|target| {
        disables
            .calls
            .get(target)
            .is_some_and(|calls| calls.iter().any(|name| needs.contains(name)))
    })
}

/// Whether `expr` asks for the process that evaluates it
/// (`process::self()`), wherever in its subtrees it occurs: in a bit or
/// part selector, an `inside` set item, a concatenation count and the
/// like, which the call visitor already walks.
fn calls_self_handle(expr: &Expr) -> bool {
    let mut found = false;
    const_functions::visit_expr_calls(expr, &mut |callee, _| {
        found |= matches!(
            callee,
            Callee::System(SystemFunction::Process(celox_design::ProcessOp::SelfHandle))
        );
    });
    found
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    fn analyze(source: &str) -> Result<crate::ir::Ir, crate::AnalyzerError> {
        crate::analyze_source(source, Path::new("external_disable.sv"))
    }

    #[test]
    fn task_disable_rejects_untracked_calls_and_changes_to_the_calling_process() {
        for (task, other) in [
            ("#5;", "task caller; worker(); endtask initial caller();"),
            ("#5;", "initial repeat (2) fork worker(); join_none"),
            ("#5;", "initial repeat (2) fork worker(); #1; join_any"),
            ("#5; worker();", ""),
            ("if (process::self() != null) #5;", ""),
            ("fork #5; join_none", ""),
            ("fork #5; join_any", ""),
            ("wait fork;", ""),
            ("disable fork;", ""),
            ("if ($urandom()) #5;", ""),
        ] {
            let source = format!(
                "module Top; task worker; {task} endtask {other}
                initial worker(); initial #1 disable worker; endmodule"
            );
            let error = analyze(&source).unwrap_err();
            assert!(error.to_string().contains("disable"), "{source}: {error}");
        }
    }

    #[test]
    fn task_disable_tracks_forked_children_inside_the_task() {
        for (body, export) in [
            ("fork #5; join disable worker;", ""),
            ("fork #5; join", r#"export "DPI-C" task worker;"#),
        ] {
            let source = format!(
                "module Top; task worker; {body} endtask {export}
                 initial worker(); initial #1 disable worker; endmodule"
            );
            analyze(&source).unwrap();
        }
    }

    #[test]
    fn disabling_a_task_preserves_context_sensitive_default_arguments() {
        for default in ["$urandom()", "process::self() != null"] {
            let source = format!(
                "module Top; task worker(input int x = {default}); #5; endtask
                 initial worker(); initial #1 disable worker; endmodule"
            );
            let error = analyze(&source).unwrap_err();
            assert!(error.to_string().contains("disable"), "{source}: {error}");
        }
    }

    #[test]
    fn disabling_a_task_checks_defaults_on_direct_imports() {
        let source = |default: &str| {
            format!(
                r#"module Top;
                   import "DPI-C" function int f(input int x = {default});
                   int value;
                   task worker; value = f(); #5; endtask
                   initial worker();
                   initial #1 disable worker;
                 endmodule"#
            )
        };
        analyze(&source("42")).unwrap();
        for default in ["$urandom()", "process::self() != null"] {
            let error = analyze(&source(default)).unwrap_err();
            assert!(error.to_string().contains("disable"), "{default}: {error}");
        }
    }

    #[test]
    fn a_disabled_task_block_cannot_share_its_handle_across_calls() {
        for callers in [
            "initial worker(); initial #1 worker();",
            "initial repeat (2) fork worker(); join_none",
            "task indirect; worker(); endtask initial indirect();",
        ] {
            let source = format!(
                "module Top; task automatic worker; begin : work
                    fork #2 disable work; #3; join
                 end endtask {callers} endmodule"
            );
            let error = analyze(&source).unwrap_err();
            assert!(
                error.to_string().contains("untracked calls"),
                "{source}: {error}"
            );
        }
    }

    #[test]
    fn a_disable_inside_a_block_of_the_same_name_keeps_others_flat() {
        // The `disable worker` names the first block only; the second runs
        // in its process, as before.
        let ir = analyze(
            "module Top; initial begin : a begin : worker #1; disable worker; end end \
             initial begin : b begin : worker #1; end end endmodule",
        )
        .unwrap();
        let module = &ir.modules()[0];
        assert!(
            !module
                .signals()
                .iter()
                .any(|signal| signal.name().starts_with("disable%")),
            "no block runs as a branch"
        );
    }

    #[test]
    fn combinational_procedures_cannot_disable_blocks_of_other_processes() {
        let error = analyze(
            "module Top(input bit a); initial begin : work #5; end \
             always_comb if (a) disable work; endmodule",
        )
        .unwrap_err();
        assert!(
            error.to_string().contains("combinational procedure"),
            "{error}"
        );
    }

    #[test]
    fn blocks_that_need_their_own_process_stay_unsupported_targets() {
        for body in [
            // A condition that asks for the process.
            "begin : work if (process::self() != null) #5; end",
            // The children of the process that runs the block.
            "begin fork #1; join_none begin : work wait fork; end end",
            // A block around it.
            "begin : outer begin : work #5; disable outer; end end",
        ] {
            let source = format!("module Top; initial {body} initial #1 disable work; endmodule");
            let error = analyze(&source).unwrap_err();
            assert!(
                error.to_string().contains("disable statement"),
                "{body}: {error}"
            );
        }
    }

    #[test]
    fn blocks_whose_subroutines_need_their_process_stay_unsupported_targets() {
        for helper in [
            // The process, asked for in a condition of the callee.
            "task helper; if (process::self() != null) #1; endtask",
            // The children of the process that runs the callee.
            "task helper; wait fork; endtask",
            "task helper; disable fork; endtask",
            // Through another subroutine.
            "task inner; if (process::self() != null) #1; endtask \
             task helper; inner(); endtask",
            // A function the block evaluates.
            "function int helper; return process::self() != null; endfunction",
            // Children the callee leaves with the calling process.
            "task helper; fork begin #3; end join_none endtask",
            "task helper; fork begin #3; end join_any endtask",
            // Through another subroutine.
            "task inner; fork begin #3; end join_none endtask \
             task helper; inner(); endtask",
        ] {
            let call = if helper.contains("function int helper") {
                "if (helper()) #5;"
            } else {
                "helper(); #5;"
            };
            let source = format!(
                "module Top; {helper} initial begin : work {call} end \
                 initial #1 disable work; endmodule"
            );
            let error = analyze(&source).unwrap_err();
            assert!(
                error.to_string().contains("disable statement"),
                "{helper}: {error}"
            );
        }
    }

    #[test]
    fn calls_in_assignment_target_selectors_keep_blocks_in_their_process() {
        for source in [
            // A selector of the block's own assignment.
            "module Top; bit [3:0] bits; \
             function int idx; return process::self() != null; endfunction \
             initial begin : work bits[idx()] = 1'b1; #5; end \
             initial #1 disable work; endmodule",
            // A selector in an assignment of a subroutine the block calls.
            "module Top; bit [3:0] bits; \
             function int idx; return process::self() != null; endfunction \
             task helper; bits[idx()] = 1'b1; endtask \
             initial begin : work helper(); #5; end \
             initial #1 disable work; endmodule",
            // The process itself in a selector.
            "module Top; bit [3:0] bits; \
             initial begin : work bits[process::self() != null] = 1'b1; #5; end \
             initial #1 disable work; endmodule",
        ] {
            let error = analyze(source).unwrap_err();
            assert!(
                error.to_string().contains("disable statement"),
                "{source}: {error}"
            );
        }
    }

    #[test]
    fn pending_children_keep_blocks_in_their_process() {
        for body in [
            // A detached child the process started before the block.
            "initial begin fork begin #3; end join_none \
             begin : work #5; end wait fork; end",
            // Through a subroutine the process called before the block.
            "task spawn; fork begin #3; end join_none endtask \
             initial begin spawn(); begin : work #5; end end",
        ] {
            let source = format!("module Top; {body} initial #1 disable work; endmodule");
            let error = analyze(&source).unwrap_err();
            assert!(
                error.to_string().contains("disable statement"),
                "{body}: {error}"
            );
        }
    }

    #[test]
    fn blocks_with_detached_forks_or_self_queries_stay_unsupported_targets() {
        for source in [
            // A fork its children outlive, inside the block itself.
            "module Top; bit done; initial begin : work \
             fork #5 done = 1; join_none #1; end \
             initial #10 disable work; endmodule",
            // Surviving children from two activations need distinct handles.
            "module Top; bit done; initial repeat (2) begin : work \
             fork #5 done = 1; #1; join_any #1; end \
             initial #2 disable work; endmodule",
            // Moving surviving children would change a subsequent wait fork.
            "module Top; initial begin fork : work #5; #1; join_any \
             wait fork; end initial #2 disable work; endmodule",
            // The process, asked for in a bit selector of the block.
            "module Top; process p; bit [3:0] bits; int q; \
             initial begin p = process::self(); \
             begin : work q = bits[process::self() == p]; #5; end end \
             initial #1 disable work; endmodule",
            // The process, in an `inside` set item of the block.
            "module Top; process p; bit q; \
             initial begin p = process::self(); \
             begin : work q = p inside {process::self()}; #5; end end \
             initial #1 disable work; endmodule",
        ] {
            let error = analyze(source).unwrap_err();
            assert!(
                error.to_string().contains("disable statement"),
                "{source}: {error}"
            );
        }
    }

    #[test]
    fn a_disable_in_an_unselected_generate_branch_wraps_nothing() {
        let ir = analyze(
            "module Top; initial begin : work #5; end \
             if (0) begin initial disable work; end endmodule",
        )
        .unwrap();
        let module = &ir.modules()[0];
        assert!(
            !module
                .signals()
                .iter()
                .any(|signal| signal.name().starts_with("disable%")),
            "no block runs as a branch"
        );
        assert!(
            !format!("{:?}", ir.modules()[0]).contains("disable%"),
            "no statement keeps the branch's variables"
        );
    }

    #[test]
    fn a_process_that_names_itself_keeps_its_blocks() {
        for source in [
            // Another process could suspend the saved handle while the
            // block runs; as a branch it would keep running.
            "module Top; process p; bit done; \
             initial begin p = process::self(); \
             begin : work #5; done = 1; end end \
             initial #1 disable work; endmodule",
            // Through a function in an expression around the block.
            "module Top; process p; int q; \
             function automatic int capture; p = process::self(); return 1; endfunction \
             initial begin q = capture(); begin : work #5; end end \
             initial #1 disable work; endmodule",
        ] {
            let error = analyze(source).unwrap_err();
            assert!(
                error.to_string().contains("disable statement"),
                "{source}: {error}"
            );
        }
    }

    #[test]
    fn random_state_use_keeps_blocks_in_their_process() {
        for source in [
            // The process around the block observes its random state.
            "module Top; process p; string s; \
             initial begin p = process::self(); s = p.get_randstate(); \
             begin : work #5; end end \
             initial #1 disable work; endmodule",
            // The block itself draws on the process's stream.
            "module Top; int q; initial begin : work q = $urandom; #5; end \
             initial #1 disable work; endmodule",
            // Through a subroutine the process calls around the block.
            "module Top; int q; task draw; q = $urandom; endtask \
             initial begin draw(); begin : work #5; end end \
             initial #1 disable work; endmodule",
            // Through a selector of an assignment around the block.
            "module Top; bit [3:0] bits; \
             function int idx; return $urandom; endfunction \
             initial begin begin : work #5; end bits[idx()] = 1'b1; end \
             initial #1 disable work; endmodule",
            // Constructing an object in the block seeds it from the
            // process's stream.
            "module Top; class C; rand int v; endclass C c; \
             initial begin : work c = new; #5; end \
             initial #1 disable work; endmodule",
            // A container shuffle in the block draws on the stream.
            "module Top; int q[$]; \
             initial begin : work q.push_back(1); q.shuffle(); #5; end \
             initial #1 disable work; endmodule",
        ] {
            let error = analyze(source).unwrap_err();
            assert!(
                error.to_string().contains("disable statement"),
                "{source}: {error}"
            );
        }
    }

    #[test]
    fn blocks_may_call_subroutines_that_do_not_need_their_process() {
        let ir = analyze(
            "module Top; task helper; #1; endtask \
             initial begin : work helper(); #5; end \
             initial #2 disable work; endmodule",
        )
        .unwrap();
        let module = &ir.modules()[0];
        assert!(
            module
                .signals()
                .iter()
                .any(|signal| signal.name().starts_with("disable%")),
            "the block runs as a branch"
        );
    }

    #[test]
    fn blocks_a_restarted_fork_may_run_twice_stay_unsupported_targets() {
        for body in [
            // A loop starts the fork again while its branch still runs.
            "initial begin for (int i = 0; i < 2; i++) \
             fork begin : work #5; end join_none end",
            // A repeating process starts the fork again.
            "always begin fork begin : work #5; end join_none #1; end",
        ] {
            let source = format!("module Top; {body} initial #1 disable work; endmodule");
            let error = analyze(&source).unwrap_err();
            assert!(
                error.to_string().contains("disable statement"),
                "{body}: {error}"
            );
        }
    }

    #[test]
    fn a_single_forked_activation_still_runs_as_a_branch() {
        let ir = analyze(
            "module Top; initial fork begin : work #5; end join_none \
             initial #1 disable work; endmodule",
        )
        .unwrap();
        let module = &ir.modules()[0];
        assert!(
            module
                .signals()
                .iter()
                .any(|signal| signal.name().starts_with("disable%")),
            "the block runs as a branch"
        );
    }

    #[test]
    fn blocks_that_ask_for_their_process_stay_unsupported_targets() {
        let error = analyze(
            "module Top; process p; initial begin : work p = process::self(); #5; end \
             initial #1 disable work; endmodule",
        )
        .unwrap_err();
        assert!(error.to_string().contains("disable statement"), "{error}");
    }
}
