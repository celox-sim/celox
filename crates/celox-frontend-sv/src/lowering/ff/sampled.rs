//! Sampled value functions (IEEE 1800-2023 16.9.3): `$sampled`, the `$past`
//! histories of a process and the value change functions that read them, and
//! the flush point of a process with deferred assertions (16.4.2).

use super::*;

/// The sampled values and the deferred assertions of a process.
#[derive(Default)]
pub(super) struct Assertions {
    /// The flush-point site of a process with deferred assertions, whose
    /// queue their actions wait in.
    pub(super) flush_site: Option<u32>,
    /// The clock that the sampled value functions of the process infer
    /// (IEEE 1800-2023 16.14.6).
    pub(super) inferred_clock: Option<Clock>,
    /// The `$past` histories of the process.
    pub(super) history: Vec<History>,
}

fn sampled(expr: sv::ir::Expr) -> sv::ir::Expr {
    sv::ir::Expr::Call {
        callee: sv::ir::Callee::System(sv::ir::SystemFunction::Sampled),
        args: vec![Some(expr)],
        arg_order: Vec::new(),
    }
}

impl Clock {
    /// A reset can wake a procedure without advancing its sampled history.
    /// Test the clock edge in both lowering paths (IEEE 1800-2023 16.9.3).
    pub(in crate::lowering) fn guard_history(
        &self,
        updates: Vec<sv::ir::Stmt>,
    ) -> Vec<sv::ir::Stmt> {
        use sv::ir::{Expr, Stmt};
        let Clock::Edge { signal, rising } = self else {
            return updates;
        };
        use sv::ir::BinaryOp::{EqCase, LogicAnd, LogicOr, NeCase};
        let to = Expr::Literal(if *rising { "1'b1" } else { "1'b0" }.into());
        let from = Expr::Literal(if *rising { "1'b0" } else { "1'b1" }.into());
        // Edge events inspect only the least significant bit (9.4.2).
        let signal = Expr::Resize {
            expr: Box::new(Expr::Ident(signal.clone())),
            width: 1,
            signed: false,
        };
        let old = sampled(signal.clone());
        let compare = |left: Expr, op, right: Expr| Expr::Binary {
            left: Box::new(left),
            op,
            right: Box::new(right),
        };
        // Table 9-2: leaving the opposite known level for X/Z is an
        // edge too, as is arriving at the target level from X/Z.
        let condition = compare(
            compare(
                compare(old.clone(), EqCase, from.clone()),
                LogicAnd,
                compare(signal.clone(), NeCase, from),
            ),
            LogicOr,
            compare(
                compare(old, NeCase, to.clone()),
                LogicAnd,
                compare(signal, EqCase, to),
            ),
        );
        vec![Stmt::If {
            condition,
            then_body: updates,
            else_body: Vec::new(),
        }]
    }
}

impl History {
    /// Both reads and shifts use the Preponed image. Another tick after
    /// the NBA region in this time step must see the same history and
    /// must not shift the same sample into a second stage (16.9.3).
    pub(in crate::lowering) fn updates(&self, current: sv::ir::Expr) -> Vec<sv::ir::Stmt> {
        use sv::ir::{Expr, LValue, Stmt};
        let sources = std::iter::once(current).chain(
            self.chain
                .iter()
                .map(|stage| Expr::Ident(stage.prior.clone())),
        );
        self.chain
            .iter()
            .zip(sources)
            .map(|(stage, rhs)| Stmt::Assign {
                lhs: LValue::Ident(stage.register.clone()),
                rhs,
                nonblocking: true,
            })
            .collect()
    }
}

impl Ff<'_, '_> {
    /// The operand of `$sampled` (IEEE 1800-2023 16.9.3) with each static
    /// variable read through its sampled copy. Automatic variables and the
    /// lowering's own temporaries keep their current value (16.5.1). A
    /// combinational process stays sensitive to the variables themselves,
    /// whose changes run it, not to their copies: it is lowered as a gated
    /// unit that keeps the value it last computed.
    pub(super) fn sampled(
        &mut self,
        args: &[Option<sv::ir::Expr>],
    ) -> Result<sv::ir::Expr, sv::AnalyzerError> {
        let [Some(operand)] = args else {
            return Err(unsupported("operand of `$sampled`"));
        };
        // Sampled-value calls resolve their own current/history operands.
        // Sampling their arguments again would bypass that history mapping.
        let operand = self.propagate(operand);
        let mut names = HashSet::default();
        expr_idents(&operand, &mut names);
        let mut renames = HashMap::default();
        for name in names {
            let Some(id) = self.m.id(&name) else {
                continue;
            };
            if self.m.is_hidden(id) || self.m.clocking_sample(id)? {
                continue;
            }
            let copy = self
                .m
                .sampled_copy(id)
                .ok_or_else(|| unsupported("$sampled of a mutable container"))?;
            self.record_element_width(self.m.id(&copy).expect("a sampled copy"));
            renames.insert(name, copy);
        }
        Ok(rename_idents_with_sampling(&operand, &renames, true))
    }

    /// Declare the `$past` histories that the sampled value functions of
    /// `body`, and of the subroutines it calls, read, as nonblocking targets
    /// of the process. A subroutine's calls infer the clock of the process
    /// that calls it.
    pub(super) fn declare_history(
        &mut self,
        process: sv::ir::ProcessId,
        body: &[sv::ir::Stmt],
    ) -> Result<(), sv::AnalyzerError> {
        let history = allocate_history(
            self.m,
            process,
            body,
            self.assertions.inferred_clock.is_some(),
        )?;
        for stage in history.iter().flat_map(|h| &h.chain) {
            let register = &stage.register;
            self.record_element_width(self.m.id(&stage.prior).expect("a new history shadow"));
            // A hidden variable is no target of its own: the
            // history is state the process commits at each tick.
            self.record_target(&sv::ir::LValue::Ident(register.clone()), false);
            let copy = self.m.id(register).expect("a new history register");
            self.record_element_width(copy);
            let width = self.m.var(copy).width;
            self.writes
                .targets
                .push((copy, BitAccess::new(0, width - 1)));
        }
        self.assertions.history = history;
        Ok(())
    }

    /// The operand of `$past` (IEEE 1800-2023 16.9.3) evaluated over the
    /// sampled values of its variables `depth` ticks ago.
    pub(super) fn past(
        &self,
        function: sv::ir::SystemFunction,
        args: &[Option<sv::ir::Expr>],
    ) -> Result<sv::ir::Expr, sv::AnalyzerError> {
        let (depth, gate) = past_depth_and_gate(function, args)?;
        let Some(Some(operand)) = args.first() else {
            return Err(unsupported(format!("operand of `{function}`")));
        };
        let operand = self.propagate(operand);
        let mut names = HashSet::default();
        expr_idents(&operand, &mut names);
        let mut renames = HashMap::default();
        for name in names {
            if self.m.id(&name).is_none_or(|id| self.m.is_hidden(id)) {
                continue;
            }
            // `declare_history` declared the histories of the process body;
            // a call elsewhere, as in a subroutine, has no clock.
            let history = self
                .assertions
                .history
                .iter()
                .find(|history| {
                    history.name == name && history.gate == gate && history.chain.len() >= depth
                })
                .ok_or_else(|| {
                    unsupported(format!(
                        "`{function}` outside a process whose clock it infers"
                    ))
                })?;
            renames.insert(name, history.chain[depth - 1].prior.clone());
        }
        Ok(rename_idents(&operand, &renames))
    }

    /// `$rose`, `$fell`, `$stable` or `$changed` (IEEE 1800-2023 16.9.3): the
    /// sampled value of the operand against its value at the previous tick,
    /// with case equality for integral values and numeric equality for reals.
    /// A change from or to X counts. `$rose` and
    /// `$fell` look at the least significant bit.
    pub(super) fn value_change(
        &mut self,
        function: sv::ir::SystemFunction,
        args: &[Option<sv::ir::Expr>],
    ) -> Result<sv::ir::Expr, sv::AnalyzerError> {
        let current = self.sampled(args)?;
        let past = self.past(function, args)?;
        // Resolve nested $sampled calls before inspecting the operand's type.
        let current = self.hoist(&current)?;
        let past = self.hoist(&past)?;
        let real = floating::precision(&current, self.m.variables, self.m.name_to_id).is_some();
        Ok(change_predicate(function, current, past, real))
    }

    /// The `$past` updates at the end of an evaluation, a tick of the
    /// process's clock: each history moves one tick back and takes the
    /// sampled value, where its gate holds at the tick.
    pub(super) fn update_history(&mut self) -> Result<bool, sv::AnalyzerError> {
        let stmts = self.history_updates();
        self.exec_block(&stmts)
    }

    pub(super) fn history_updates(&self) -> Vec<sv::ir::Stmt> {
        use sv::ir::{Expr, Stmt};
        let mut stmts = Vec::new();
        if self.assertions.history.is_empty() {
            return stmts;
        }
        for history in &self.assertions.history {
            let updates = history.updates(sampled(Expr::Ident(history.name.clone())));
            match &history.gate_value {
                None => stmts.extend(updates),
                Some(gate) => stmts.push(Stmt::If {
                    condition: Expr::Ident(gate.clone()),
                    then_body: updates,
                    else_body: Vec::new(),
                }),
            }
        }
        self.assertions
            .inferred_clock
            .as_ref()
            .expect("histories have a clock")
            .guard_history(stmts)
    }

    /// Evaluate the gate of each `$past` history before the body runs. The
    /// gate is the `iff` of the clocking event, which is evaluated at the
    /// tick (IEEE 1800-2023 9.4.2.3), not after the body's assignments.
    pub(super) fn capture_history_gates(&mut self) -> Result<(), sv::AnalyzerError> {
        use sv::ir::{BinaryOp, Expr};
        for index in 0..self.assertions.history.len() {
            let Some(gate) = self.assertions.history[index].gate.clone() else {
                continue;
            };
            // Its truth, which keeps an unknown gate unknown, as `if` reads it.
            let truth = Expr::Binary {
                left: Box::new(gate),
                op: BinaryOp::Ne,
                right: Box::new(Expr::Literal("1'b0".into())),
            };
            let value = self.eval(&truth, Some((1, false)))?;
            let (temp, name) = self.m.temp("gate", 1, false, true);
            self.store(temp, SIROffset::Static(0), 1, value);
            self.assertions.history[index].gate_value = Some(name);
        }
        Ok(())
    }

    /// Whether `stmts`, or a subroutine they call, including in timing
    /// controls and the defaults of omitted arguments, hold a deferred
    /// assertion.
    pub(super) fn has_deferred_assertions(
        &self,
        stmts: &[sv::ir::Stmt],
        visited: &mut HashSet<String>,
    ) -> bool {
        let mut found = false;
        let mut calls = Vec::new();
        for stmt in stmts {
            stmt.walk(&mut |stmt| {
                if let sv::ir::Stmt::SystemTask {
                    assertion: Some(assertion),
                    ..
                } = stmt
                    && assertion.deferral != celox_design::AssertionDeferral::None
                {
                    found = true;
                }
                stmt_calls(stmt, &mut calls);
            });
        }
        if found {
            return true;
        }
        let mut seen_defaults = super::super::procedural::SeenDefaults::default();
        while let Some((callee, args)) = calls.pop() {
            let sv::ir::Callee::Subroutine(name) = callee else {
                continue;
            };
            let Some(subroutine) = self.m.subroutine(&name).cloned() else {
                continue;
            };
            default_calls(&subroutine, &args, &mut calls, &mut seen_defaults);
            if visited.insert(name) && self.has_deferred_assertions(&subroutine.body, visited) {
                return true;
            }
        }
        false
    }

    /// For a process with deferred assertions, its flush-point site (IEEE
    /// 1800-2023 16.4.2), whose queue their actions wait in.
    pub(super) fn deferred_flush_site(&mut self, body: &[sv::ir::Stmt]) -> Option<u32> {
        if !self.has_deferred_assertions(body, &mut HashSet::default()) {
            return None;
        }
        let site = self
            .m
            .event_site(super::super::procedural::deferred_flush_point());
        self.assertions.flush_site = Some(site);
        Some(site)
    }
}

/// Collect calls in the process, including defaults evaluated at the call
/// site and subroutines that inherit its clock (IEEE 1800-2023 16.14.6).
pub(in crate::lowering) fn history_calls(
    module: &ProcModule<'_>,
    body: &[sv::ir::Stmt],
) -> (Vec<(sv::ir::Callee, Vec<Option<sv::ir::Expr>>)>, usize) {
    let mut calls = Vec::new();
    for stmt in body {
        stmt.walk(&mut |stmt| stmt_calls(stmt, &mut calls));
    }
    // The calls after these are in subroutines the body calls.
    let body_calls = calls.len();
    let mut visited = HashSet::default();
    let mut index = 0;
    let mut seen_defaults = super::super::procedural::SeenDefaults::default();
    while index < calls.len() {
        if let (sv::ir::Callee::Subroutine(name), args) = calls[index].clone()
            && let Some(subroutine) = module.subroutine(&name).cloned()
        {
            // The defaults of omitted arguments run at the call.
            default_calls(&subroutine, &args, &mut calls, &mut seen_defaults);
            if visited.insert(name) {
                for stmt in &subroutine.body {
                    stmt.walk(&mut |stmt| stmt_calls(stmt, &mut calls));
                }
            }
        }
        index += 1;
    }
    (calls, body_calls)
}

/// The depth and the gate of a `$past` call, or of the comparison a
/// value change function makes with the previous tick.
pub(in crate::lowering) fn past_depth_and_gate(
    function: sv::ir::SystemFunction,
    args: &[Option<sv::ir::Expr>],
) -> Result<(usize, Option<sv::ir::Expr>), sv::AnalyzerError> {
    if function != sv::ir::SystemFunction::Past {
        if args.len() != 1 {
            return Err(unsupported(format!(
                "explicit clock of `{function}` outside a continuous assignment"
            )));
        }
        return Ok((1, None));
    }
    let depth = match args.get(1) {
        None | Some(None) => 1,
        Some(Some(depth)) => {
            let mut depth = depth;
            while let sv::ir::Expr::Resize { expr, .. } = depth {
                depth = expr;
            }
            literal_usize(depth)
                .filter(|&depth| depth >= 1)
                .ok_or_else(|| {
                    unsupported("number of ticks of `$past` other than a positive constant")
                })?
        }
    };
    Ok((depth, args.get(2).cloned().flatten()))
}

// Allocate process-local history in source order. Both execution paths
// use the same operand checks and gate/depth sharing rules.
pub(in crate::lowering) fn allocate_history(
    module: &mut ProcModule<'_>,
    process: sv::ir::ProcessId,
    body: &[sv::ir::Stmt],
    clocked: bool,
) -> Result<Vec<History>, sv::AnalyzerError> {
    let mut history: Vec<History> = Vec::new();
    use sv::ir::SystemFunction;
    let (calls, body_calls) = history_calls(module, body);
    for (position, (callee, args)) in calls.into_iter().enumerate() {
        let sv::ir::Callee::System(
            function @ (SystemFunction::Past
            | SystemFunction::Rose
            | SystemFunction::Fell
            | SystemFunction::Stable
            | SystemFunction::Changed),
        ) = callee
        else {
            continue;
        };
        if !clocked {
            return Err(unsupported(format!(
                "`{function}` outside a process whose clock it infers"
            )));
        }
        let (depth, gate) = past_depth_and_gate(function, &args)?;
        let Some(Some(operand)) = args.first() else {
            return Err(unsupported(format!("operand of `{function}`")));
        };
        // The process evaluates the gate before its body runs, outside
        // the subroutine: there the gate can read only module variables,
        // not the subroutine's arguments or locals.
        if position >= body_calls
            && let Some(gate) = &gate
        {
            let mut names = HashSet::default();
            expr_idents(gate, &mut names);
            if names
                .iter()
                .any(|name| module.id(name).is_none_or(|id| module.is_hidden(id)))
            {
                return Err(unsupported(format!(
                    "`{function}` in a subroutine with a gate that reads the subroutine's arguments or locals"
                )));
            }
        }
        // The history of a nested call would need its own chain.
        let mut nested = Vec::new();
        collect_calls(operand, &mut nested);
        if nested.iter().any(|(callee, _)| {
            matches!(
                callee,
                sv::ir::Callee::System(
                    SystemFunction::Past
                        | SystemFunction::Rose
                        | SystemFunction::Fell
                        | SystemFunction::Stable
                        | SystemFunction::Changed
                )
            )
        }) {
            return Err(unsupported(format!(
                "`{function}` of an operand that calls a sampled value function other than `$sampled`"
            )));
        }
        // Histories hold the operand's variables, not its result. A
        // pure DPI function depends only on the supplied values (35.5.2)
        // so it can be evaluated over the earlier sample.
        if nested.iter().any(|(callee, _)| match callee {
            sv::ir::Callee::System(SystemFunction::Sampled) => false,
            // A virtual member read checks the handle for null (25.9).
            // Evaluate that check on the same sample as the selection.
            sv::ir::Callee::Checked {
                check: sv::ir::AccessCheck::VirtualInterface,
                ..
            } => false,
            sv::ir::Callee::Subroutine(name) => !module
                .dpi_imports
                .get(name)
                .is_some_and(|import| import.is_pure()),
            _ => true,
        }) {
            return Err(unsupported(format!(
                "`{function}` of an operand that calls a function"
            )));
        }
        let mut names = HashSet::default();
        expr_idents(operand, &mut names);
        let mut names: Vec<_> = names.into_iter().collect();
        names.sort();
        for name in names {
            let Some(id) = module.id(&name) else {
                continue;
            };
            if module.is_hidden(id) {
                continue;
            }
            // $past keeps the sampled value. $stable and $changed can
            // compare interned strings and class identities directly.
            // A handle's low bit has no meaning for $rose or $fell.
            if !module.can_sample_by_copy(id)
                || (module.var(id).value_kind.is_handle()
                    && matches!(function, SystemFunction::Rose | SystemFunction::Fell))
            {
                return Err(unsupported(format!("`{function}` of a heap value")));
            }
            if !module.var(id).array_dims.is_empty() && module.var(id).float.is_some() {
                return Err(unsupported(format!(
                    "`{function}` history of an unpacked real array"
                )));
            }
            let index = match history
                .iter()
                .position(|history| history.name == name && history.gate == gate)
            {
                Some(index) => index,
                None => {
                    history.push(History {
                        name: name.clone(),
                        gate: gate.clone(),
                        gate_value: None,
                        chain: Vec::new(),
                    });
                    history.len() - 1
                }
            };
            while history[index].chain.len() < depth {
                let (register, prior) = module.history_copy(staging::HistoryId {
                    variable: id,
                    site: staging::HistorySite::Procedure {
                        process,
                        chain: index,
                        depth: history[index].chain.len(),
                    },
                });
                history[index].chain.push(HistoryStage { register, prior });
            }
        }
    }
    Ok(history)
}

pub(in crate::lowering) fn change_predicate(
    function: sv::ir::SystemFunction,
    current: sv::ir::Expr,
    past: sv::ir::Expr,
    real: bool,
) -> sv::ir::Expr {
    use sv::ir::{BinaryOp, Expr, SystemFunction};
    let binary = |left: Expr, op, right: Expr| Expr::Binary {
        left: Box::new(left),
        op,
        right: Box::new(right),
    };
    let bit = |value: Expr| binary(value, BinaryOp::BitAnd, Expr::Literal("1'b1".into()));
    let literal = |text: &str| Expr::Literal(text.into());
    match function {
        SystemFunction::Rose | SystemFunction::Fell => {
            let level = if function == SystemFunction::Rose {
                "1'b1"
            } else {
                "1'b0"
            };
            binary(
                binary(bit(past), BinaryOp::NeCase, literal(level)),
                BinaryOp::LogicAnd,
                binary(bit(current), BinaryOp::EqCase, literal(level)),
            )
        }
        SystemFunction::Stable => binary(
            current,
            if real { BinaryOp::Eq } else { BinaryOp::EqCase },
            past,
        ),
        _ => binary(
            current,
            if real { BinaryOp::Ne } else { BinaryOp::NeCase },
            past,
        ),
    }
}
