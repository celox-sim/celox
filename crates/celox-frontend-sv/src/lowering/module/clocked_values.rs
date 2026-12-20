//! Explicit clocking events on continuous assignment RHSs (IEEE 1800-2023
//! 16.5.1, 16.9.3). The event selects the prior sample only. Compare with
//! the current slot's Preponed sample even between ticks. Also sample the
//! history register so its NBA update cannot change a result in this slot.
use super::*;
use std::borrow::Cow;
use sv::ir::{Callee, ConstExpr, Expr, FfEdge, Stmt, SystemFunction, TypeKind};

pub(in crate::lowering) struct Binding {
    source: String,
    current: String,
    history: String,
    prior: String,
}

impl Binding {
    pub(in crate::lowering) fn bind(
        self,
        variables: &mut HashMap<SourceVarId, SvVariable>,
        names: &VariableNames,
    ) -> Result<[SourceVarId; 4], sv::AnalyzerError> {
        let id = |name: &str| {
            names
                .get(name)
                .copied()
                .ok_or_else(|| procedural::unsupported(format!("sampled value of `{name}`")))
        };
        let source = id(&self.source)?;
        let current = id(&self.current)?;
        let history = id(&self.history)?;
        let prior = id(&self.prior)?;
        variables.get_mut(&current).unwrap().sampled_from = Some(source);
        variables.get_mut(&history).unwrap().history_of = Some(Box::new(staging::HistoryId {
            variable: source,
            site: staging::HistorySite::Declaration(history),
        }));
        variables.get_mut(&prior).unwrap().sampled_from = Some(history);
        for id in [current, history, prior] {
            variables.get_mut(&id).unwrap().hidden = true;
        }
        Ok([source, current, history, prior])
    }
}

#[derive(Default)]
struct Samples {
    current: HashMap<String, String>,
    prior: HashMap<String, String>,
}

fn change(callee: &Callee) -> bool {
    matches!(
        callee,
        Callee::System(
            SystemFunction::Rose
                | SystemFunction::Fell
                | SystemFunction::Changed
                | SystemFunction::Stable
        )
    )
}

// The binder normalized a falling edge to the rising edge of the complement.
fn clock(expr: &Expr) -> Option<(&str, bool)> {
    match expr {
        Expr::Ident(name) => Some((name, true)),
        Expr::Unary {
            op: sv::ir::UnaryOp::BitNot,
            expr,
        } => match &**expr {
            Expr::Ident(name) => Some((name, false)),
            _ => None,
        },
        _ => None,
    }
}

type Clocks = HashMap<(String, bool), Samples>;

// Select positions are stored separately as ConstExpr even for runtime
// indices. Replace only the sampled calls to retain the original select
// structure and the call sites of unrelated functions in the index.
fn rewrite_index(index: &mut ConstExpr, clocks: &Clocks) {
    index.rewrite(&mut |node| {
        if matches!(node, ConstExpr::Function { callee, .. } if change(callee))
            && let Some(call) = expr_from_const_expr_with_calls(node, true)
            && let Some(value) = rewrite(call, clocks).to_const()
        {
            *node = value;
            return true;
        }
        false
    });
}

fn rewrite(mut expr: Expr, clocks: &Clocks) -> Expr {
    if let Expr::Select { msb, lsb, .. } = &mut expr {
        rewrite_index(msb, clocks);
        rewrite_index(lsb, clocks);
    }
    if let Expr::Call {
        callee: callee @ Callee::System(function),
        args,
        ..
    } = &expr
        && change(callee)
        && let [Some(operand), Some(event)] = args.as_slice()
        && let Some((name, rising)) = clock(event)
        && let Some(samples) = clocks.get(&(name.to_owned(), rising))
    {
        return ff::sampled::change_predicate(
            *function,
            ff::rename_idents(operand, &samples.current),
            ff::rename_idents(operand, &samples.prior),
            false,
        );
    }
    ff::references::map_operands(expr, &mut |child| rewrite(child, clocks))
}

pub(in crate::lowering) fn prepare(
    mut module: Cow<'_, sv::ir::Module>,
) -> Result<(Cow<'_, sv::ir::Module>, Vec<Binding>), sv::AnalyzerError> {
    let mut selected = HashSet::default();
    let mut calls = Vec::new();
    for (index, process) in module.comb_processes().iter().enumerate() {
        if process.kind() != sv::ir::CombProcessKind::ContinuousAssign {
            continue;
        }
        for stmt in process.body() {
            if let Stmt::Assign { rhs, .. } | Stmt::AssignConcat { rhs, .. } = stmt
                && procedural::expr_calls(rhs, &mut change)
            {
                procedural::collect_calls(rhs, &mut calls);
                selected.insert(index);
            }
        }
    }
    if selected.is_empty() {
        return Ok((module, Vec::new()));
    }
    let mut clocks = Clocks::default();
    let mut bindings = Vec::new();
    for (callee, args) in calls {
        if !change(&callee) {
            continue;
        }
        let [Some(operand), Some(event)] = args.as_slice() else {
            continue;
        };
        let (name, rising) = clock(event).ok_or_else(|| {
            procedural::unsupported("sampled value clock other than a single signal edge")
        })?;
        if procedural::expr_calls(operand, &mut |_| true) {
            return Err(procedural::unsupported(
                "explicitly clocked sampled value of a function call",
            ));
        }
        let samples = clocks.entry((name.to_owned(), rising)).or_default();
        let mut sources = HashSet::default();
        procedural::expr_idents(operand, &mut sources);
        let mut sources: Vec<_> = sources.into_iter().collect();
        sources.sort_unstable();
        for source in sources {
            if samples.current.contains_key(&source)
                || module
                    .parameters()
                    .iter()
                    .any(|param| param.name() == source)
            {
                continue;
            }
            let ty = module
                .signals()
                .iter()
                .find(|s| s.name() == source)
                .map(|s| s.r#type())
                .or_else(|| {
                    module
                        .ports()
                        .iter()
                        .find(|p| p.name() == source)
                        .map(|p| p.r#type())
                })
                .ok_or_else(|| procedural::unsupported(format!("sampled value of `{source}`")))?;
            if !matches!(
                ty.kind(),
                TypeKind::Bit | TypeKind::Logic | TypeKind::Reg | TypeKind::Implicit
            ) || ty.container().is_some()
                || ty.is_chandle()
            {
                return Err(procedural::unsupported(
                    "non-integral explicitly clocked value change operand",
                ));
            }
            let ty = ty.clone();
            let index = bindings.len();
            let current = format!("sample@current{index}");
            let history = format!("sample@history{index}");
            let prior = format!("sample@prior{index}");
            module.to_mut().add_clocked_history(
                &ty,
                name.to_owned(),
                if rising { FfEdge::Pos } else { FfEdge::Neg },
                current.clone(),
                history.clone(),
                prior.clone(),
            );
            samples.current.insert(source.clone(), current.clone());
            samples.prior.insert(source.clone(), prior.clone());
            bindings.push(Binding {
                source,
                current,
                history,
                prior,
            });
        }
    }
    let module = module.into_owned().map_selected_comb_process_bodies(
        |index| selected.contains(&index),
        |_, mut body, _| {
            for stmt in &mut body {
                if let Stmt::Assign { rhs, .. } | Stmt::AssignConcat { rhs, .. } = stmt {
                    *rhs = rewrite(rhs.clone(), &clocks);
                }
            }
            body
        },
    );
    Ok((Cow::Owned(module), bindings))
}
