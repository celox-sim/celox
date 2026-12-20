//! Bind sampled expressions and clock-local histories before sizing.
use super::*;
use sv::ir::{Callee, Expr, LValue, Stmt, SystemFunction};

#[derive(Default)]
pub(in crate::lowering) struct Sampling {
    pending: HashMap<(bool, usize), Vec<ff::History>>,
    active: Vec<ff::History>,
    pub enabled: bool,
}

fn sampled(callee: &Callee) -> bool {
    matches!(callee, Callee::System(function) if function.reads_sampled_values())
}

fn uses_sampling(body: &[Stmt]) -> bool {
    body.iter().any(|stmt| {
        let mut found = false;
        stmt.visit(
            &mut |e| found |= procedural::expr_calls(e, &mut sampled),
            &mut |_| {},
            &mut |_| {},
        );
        found
    })
}

impl Sampling {
    pub(super) fn declare(
        module: &sv::ir::Module,
        pm: &mut procedural::ProcModule<'_>,
        copies: &mut Vec<(usize, usize)>,
        names: &mut HashSet<String>,
    ) -> Option<Self> {
        let mut result = Self::default();
        // Combinational processes can read the current preponed value.
        // They do not own a clock-local history.
        for process in module.comb_processes() {
            if uses_sampling(process.body()) {
                for (callee, args) in ff::sampled::history_calls(pm, process.body()).0 {
                    if matches!(callee, Callee::System(SystemFunction::Sampled)) {
                        result.enabled = true;
                        procedural::expr_idents(args.first()?.as_ref()?, names);
                    }
                }
            }
        }
        let sources = module
            .initial_processes()
            .iter()
            .enumerate()
            .map(|(i, p)| ((false, i), p.body()))
            .chain(
                module
                    .ff_processes()
                    .iter()
                    .enumerate()
                    .map(|(i, p)| ((true, i), p.body())),
            );
        for (key, body) in sources {
            if module.subroutines().is_empty() && !uses_sampling(body) {
                continue;
            }
            let (calls, _) = ff::sampled::history_calls(pm, body);
            let mut history = false;
            for (callee, args) in calls {
                if sampled(&callee) {
                    result.enabled = true;
                    history |= !matches!(callee, Callee::System(SystemFunction::Sampled));
                    procedural::expr_idents(args.first()?.as_ref()?, names);
                }
            }
            if !history {
                continue;
            }
            if key.0 {
                ff_processes::inferred_clock(pm, &module.ff_processes()[key.1])?;
            } else if ff::monitors::concurrent_monitor_clock(body).is_none() {
                // Plain edge procedures can also be represented by a single
                // event wait when the body contains blocking stores.
                let [Stmt::Loop { body: repeated, .. }] = body else {
                    return None;
                };
                let Some(Stmt::WaitEvent(items)) = repeated.first() else {
                    return None;
                };
                let [event] = items.as_slice() else {
                    return None;
                };
                if !module.initial_processes()[key.1].repeats()
                    || repeated[1..]
                        .iter()
                        .any(|s| crate::lowering::drivers::stmt_may_suspend(module, s))
                    || event.iff.is_some()
                    || event.edge == sv::ir::EventEdge::Any
                {
                    return None;
                }
            }
            let process = if key.0 {
                module.ff_processes()[key.1].process_id()
            } else {
                module.initial_processes()[key.1].process_id()
            };
            let (mut chains, _) = ff::sampled::allocate_history(pm, process, body, true).ok()?;
            for chain in &mut chains {
                let src = pm.id(&chain.name)?.0 as usize;
                for register in &chain.chain {
                    copies.push((src, pm.id(register)?.0 as usize));
                }
                if !key.0 && chain.gate.is_some() {
                    chain.gate_value = Some(pm.temp("history_gate", 1, false, true).1);
                }
            }
            result.pending.insert(key, chains);
        }
        Some(result)
    }

    pub fn select(&mut self, ff: bool, index: usize) {
        if self.enabled {
            self.active = self.pending.remove(&(ff, index)).unwrap_or_default();
        }
    }

    pub fn has_history(&self) -> bool {
        !self.active.is_empty()
    }

    pub fn gates(&self) -> Vec<Stmt> {
        self.active
            .iter()
            .filter_map(|h| {
                Some(Stmt::Assign {
                    lhs: LValue::Ident(h.gate_value.clone()?),
                    rhs: Expr::Binary {
                        left: Box::new(h.gate.clone()?),
                        op: sv::ir::BinaryOp::Ne,
                        right: Box::new(Expr::Literal("1'b0".into())),
                    },
                    nonblocking: false,
                })
            })
            .collect()
    }

    pub fn updates(&self, sampled: &HashMap<String, String>) -> Option<Vec<Stmt>> {
        let mut result = Vec::new();
        for history in &self.active {
            let mut updates = Vec::new();
            let mut source = sampled.get(&history.name)?;
            for destination in &history.chain {
                updates.push(Stmt::Assign {
                    lhs: LValue::Ident(destination.clone()),
                    rhs: Expr::Ident(source.clone()),
                    nonblocking: true,
                });
                source = destination;
            }
            if let Some(condition) = history
                .gate_value
                .clone()
                .map(Expr::Ident)
                .or_else(|| history.gate.clone())
            {
                result.push(Stmt::If {
                    condition,
                    then_body: updates,
                    else_body: Vec::new(),
                });
            } else {
                result.extend(updates);
            }
        }
        Some(result)
    }
}

impl Context<'_> {
    pub(super) fn historical(
        &self,
        function: SystemFunction,
        args: &[Option<Expr>],
    ) -> Option<Expr> {
        let (depth, gate) = ff::sampled::past_depth_and_gate(function, args).ok()?;
        let operand = args.first()?.as_ref()?;
        let mut names = HashSet::default();
        procedural::expr_idents(operand, &mut names);
        let mut renames = HashMap::default();
        for name in names {
            if self
                .names
                .get(&name)
                .is_none_or(|id| self.variables[id].hidden)
            {
                continue;
            }
            let h = self
                .sampling
                .active
                .iter()
                .find(|h| h.name == name && h.gate == gate)?;
            renames.insert(name, h.chain.get(depth - 1)?.clone());
        }
        let past = ff::rename_idents(operand, &renames);
        if function == SystemFunction::Past {
            return Some(past);
        }
        let current = ff::rename_idents(operand, &self.sampled);
        Some(ff::sampled::change_predicate(
            function,
            current,
            past,
            self.precision(operand).is_some(),
        ))
    }

    pub(super) fn sampled_index(
        &self,
        bound: &mut sv::ir::ConstExpr,
        active: &mut Vec<String>,
    ) -> Option<()> {
        if self.sampling.enabled && procedural::const_calls(bound, &mut sampled) {
            let mut value = expr_from_const_expr_with_calls(bound, true)?;
            self.inline(&mut value, active)?;
            *bound = value.to_const()?;
        }
        Some(())
    }
}

pub(super) fn required(module: &sv::ir::Module) -> bool {
    module.subroutines().iter().any(|s| {
        uses_sampling(&s.body)
            || s.params.iter().any(|p| {
                p.default
                    .as_ref()
                    .is_some_and(|e| procedural::expr_calls(e, &mut sampled))
            })
    }) || module
        .comb_processes()
        .iter()
        .any(|p| uses_sampling(p.body()))
        || module
            .initial_processes()
            .iter()
            .any(|p| uses_sampling(p.body()))
        || module
            .ff_processes()
            .iter()
            .any(|p| uses_sampling(p.body()))
}
