//! What a body or an expression does besides computing its writes: host
//! requests, reads of the simulation state, task calls and suspension.

use super::*;

impl ProcModule<'_> {
    /// A host request or publication of an observed write suspends the
    /// process and invalidates live registers in the caller. Include
    /// omitted arguments and calls in their defaults.
    pub fn argument_may_suspend(&mut self, expr: &sv::ir::Expr) -> bool {
        let mut calls = Vec::new();
        collect_calls(expr, &mut calls);
        let mut seen_defaults = SeenDefaults::default();
        while let Some((callee, args)) = calls.pop() {
            match callee {
                sv::ir::Callee::System(function) if function.is_host_request() => return true,
                sv::ir::Callee::String(sv::ir::StringOp::Format { .. }) => return true,
                sv::ir::Callee::Subroutine(name) => {
                    if self
                        .dpi_imports
                        .get(&name)
                        .and_then(|import| import.builtin())
                        == Some(sv::ir::DpiBuiltin::HdlRead)
                    {
                        return true;
                    }
                    let Some(subroutine) = self.subroutine(&name) else {
                        continue;
                    };
                    // An omitted argument evaluates its default at the call.
                    default_calls(subroutine, &args, &mut calls, &mut seen_defaults);
                    if self.subroutine_may_suspend(&name) {
                        return true;
                    }
                }
                _ => {}
            }
        }
        false
    }

    /// Include nested calls and the defaults of omitted arguments.
    fn subroutine_may_suspend(&mut self, name: &str) -> bool {
        if let Some(&known) = self.suspending_subroutines.get(name) {
            return known;
        }
        let mut pending = vec![name.to_string()];
        let mut visited = HashSet::default();
        let mut found = false;
        while let Some(name) = pending.pop() {
            if found {
                break;
            }
            if self
                .dpi_imports
                .get(&name)
                .and_then(|import| import.builtin())
                == Some(sv::ir::DpiBuiltin::HdlRead)
            {
                found = true;
                break;
            }
            if !visited.insert(name.clone()) {
                continue;
            }
            if self
                .written_names
                .directly_writes_any(&name, &self.armed_inputs)
            {
                found = true;
                break;
            }
            let Some(subroutine) = self.subroutine(&name) else {
                continue;
            };
            let mut calls = Vec::new();
            for stmt in &subroutine.body {
                stmt.walk(&mut |stmt| {
                    if let sv::ir::Stmt::SystemTask { task, .. } = stmt {
                        found |= task.is_host_request();
                    }
                    stmt_calls(stmt, &mut calls);
                });
            }
            let mut seen_defaults = SeenDefaults::default();
            while let Some((callee, args)) = calls.pop() {
                match callee {
                    sv::ir::Callee::System(function) => found |= function.is_host_request(),
                    sv::ir::Callee::String(op) => {
                        found |= matches!(op, sv::ir::StringOp::Format { .. })
                    }
                    sv::ir::Callee::Subroutine(callee) => {
                        if let Some(subroutine) = self.subroutine(&callee) {
                            default_calls(subroutine, &args, &mut calls, &mut seen_defaults);
                        }
                        pending.push(callee);
                    }
                    sv::ir::Callee::Object(_)
                    | sv::ir::Callee::Checked { .. }
                    | sv::ir::Callee::ChandleConditional { .. }
                    | sv::ir::Callee::Lookup { .. }
                    | sv::ir::Callee::Stream(_) => {}
                }
            }
        }
        self.suspending_subroutines.insert(name.to_string(), found);
        found
    }

    /// Whether `body`, or a subroutine it calls, runs `$readmemh` or
    /// `$readmemb`, which reads its file when it executes (IEEE 1800-2023
    /// 21.4): imperative code runs it.
    pub fn loads_memory_file(&self, body: &[sv::ir::Stmt]) -> bool {
        let mut pending: Vec<&[sv::ir::Stmt]> = vec![body];
        let mut visited = HashSet::default();
        while let Some(statements) = pending.pop() {
            let mut loads = false;
            let mut calls = Vec::new();
            for stmt in statements {
                stmt.walk(&mut |stmt| {
                    loads |= matches!(
                        stmt,
                        sv::ir::Stmt::SystemTask {
                            task: sv::ir::SystemTask::Readmem(_) | sv::ir::SystemTask::Sreadmem(_),
                            ..
                        }
                    );
                    stmt_calls(stmt, &mut calls);
                });
            }
            if loads {
                return true;
            }
            for (callee, _) in calls {
                if let sv::ir::Callee::Subroutine(name) = callee
                    && let Some(subroutine) = self.subroutine(&name)
                    && visited.insert(name)
                {
                    pending.push(&subroutine.body);
                }
            }
        }
        false
    }

    /// Whether a process reads simulation state or calls a DPI function,
    /// including through user subroutines and omitted argument defaults.
    pub fn reads_simulation_state(&mut self, body: &[sv::ir::Stmt]) -> bool {
        let mut calls = Vec::new();
        for stmt in body {
            stmt.walk(&mut |stmt| stmt_calls(stmt, &mut calls));
        }
        let mut visited = HashSet::default();
        let mut seen_defaults = SeenDefaults::default();
        while let Some((callee, args)) = calls.pop() {
            let name = match callee {
                sv::ir::Callee::System(function) => {
                    if function.reads_simulation_state() {
                        return true;
                    }
                    continue;
                }
                // A lookup or a stream is a value of its operands.
                sv::ir::Callee::ChandleConditional { .. }
                | sv::ir::Callee::Lookup { .. }
                | sv::ir::Callee::Stream(_) => continue,
                // String operations use the simulator's heap.
                sv::ir::Callee::String(_)
                | sv::ir::Callee::Object(_)
                | sv::ir::Callee::Checked { .. } => return true,
                sv::ir::Callee::Subroutine(name) => name,
            };
            // DPI functions, including pure imports, execute through ExternCall.
            // Use the guarded process so only an evaluated operand calls C,
            // once per activation of the implicit sensitivity list.
            if self.dpi_imports.contains_key(&name) {
                return true;
            }
            // A call lowered as its constant value runs nothing.
            if args.is_empty() && self.constant_functions.value(&name).is_some() {
                continue;
            }
            if let Some(subroutine) = self.subroutine(&name) {
                if !subroutine.persistent_locals.is_empty() {
                    return true;
                }
                default_calls(subroutine, &args, &mut calls, &mut seen_defaults);
                if visited.insert(name) {
                    for stmt in &subroutine.body {
                        stmt.walk(&mut |stmt| stmt_calls(stmt, &mut calls));
                    }
                }
            }
        }
        false
    }

    /// Task bodies do not contribute to an implicit always_comb/latch
    /// sensitivity list. Preserve their procedural activation instead of
    /// turning their body reads into symbolic combinational dependencies.
    pub fn calls_task(&self, body: &[sv::ir::Stmt]) -> bool {
        let mut calls = Vec::new();
        for stmt in body {
            stmt.walk(&mut |stmt| stmt_calls(stmt, &mut calls));
        }
        let mut visited = HashSet::default();
        let mut seen_defaults = SeenDefaults::default();
        while let Some((callee, args)) = calls.pop() {
            let sv::ir::Callee::Subroutine(name) = callee else {
                continue;
            };
            if let Some(subroutine) = self.subroutine(&name) {
                if subroutine.is_task {
                    return true;
                }
                default_calls(subroutine, &args, &mut calls, &mut seen_defaults);
                if visited.insert(name) {
                    for stmt in &subroutine.body {
                        stmt.walk(&mut |stmt| stmt_calls(stmt, &mut calls));
                    }
                }
            }
        }
        false
    }

    /// Whether the statement tree computes blocking assignments from
    /// its inputs without timing controls or other observable effects.
    pub(in crate::lowering) fn is_pure(body: &[sv::ir::Stmt]) -> bool {
        let mut pure = true;
        let mut calls = Vec::new();
        for stmt in body {
            stmt.walk(&mut |stmt| {
                use sv::ir::Stmt;
                pure &= matches!(
                    stmt,
                    Stmt::Assign {
                        nonblocking: false,
                        ..
                    } | Stmt::AssignConcat {
                        nonblocking: false,
                        ..
                    } | Stmt::Local { .. }
                        | Stmt::If { .. }
                        | Stmt::Case { .. }
                );
                stmt_calls(stmt, &mut calls);
            });
        }
        pure && calls.iter().all(|(callee, _)| {
            matches!(callee, sv::ir::Callee::System(function) if !function.reads_simulation_state())
        })
    }

    pub(super) fn suspends_or_defers(&self, body: &[sv::ir::Stmt]) -> bool {
        let mut found = false;
        let mut calls = Vec::new();
        let mut visit = |stmt: &sv::ir::Stmt, calls: &mut Vec<_>| {
            found |= matches!(
                stmt,
                sv::ir::Stmt::Delay { .. }
                    | sv::ir::Stmt::WaitEvent(_)
                    | sv::ir::Stmt::WaitImplicit { .. }
                    | sv::ir::Stmt::Wait(_)
                    | sv::ir::Stmt::Assign {
                        nonblocking: true,
                        ..
                    }
                    | sv::ir::Stmt::AssignConcat {
                        nonblocking: true,
                        ..
                    }
            );
            stmt_calls(stmt, calls);
        };
        for stmt in body {
            stmt.walk(&mut |stmt| visit(stmt, &mut calls));
        }
        let mut visited = HashSet::default();
        let mut seen_defaults = SeenDefaults::default();
        while let Some((callee, args)) = calls.pop() {
            let sv::ir::Callee::Subroutine(name) = callee else {
                continue;
            };
            if let Some(subroutine) = self.subroutine(&name) {
                default_calls(subroutine, &args, &mut calls, &mut seen_defaults);
                if visited.insert(name) {
                    for stmt in &subroutine.body {
                        stmt.walk(&mut |stmt| visit(stmt, &mut calls));
                    }
                }
            }
        }
        found
    }
}
