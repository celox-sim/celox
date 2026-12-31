//! Native statement-identity driven control, declarations and value lowering.
use super::*;
use celox_sv_syntax::{LoopSyntax, StatementId, StatementKind};

/// A fork creates child processes, which disabling their enclosing
/// block must also end (9.6.2). `wait fork` and `disable fork` only
/// operate on the issuing process's existing children.
fn contains_parallel(items: &[StatementId], native: &celox_sv_syntax::Declarations) -> bool {
    let mut pending = items.to_vec();
    while let Some(id) = pending.pop() {
        let kind = &native.statement(id).kind;
        if matches!(kind, StatementKind::Parallel { .. }) {
            return true;
        }
        pending.extend(kind.children());
    }
    false
}

fn disagreement() -> AnalyzerError {
    AnalyzerError::Parse("native body control disagrees with validated source_tree coverage".into())
}

/// Validate membership before any pass follows children in a procedure.
pub(super) fn validate_body(
    native: &celox_sv_syntax::Declarations,
    ids: &[StatementId],
    authored: &[StatementId],
) -> Result<(), AnalyzerError> {
    let mut members = HashSet::default();
    for id in authored {
        if !members.insert(*id) {
            return Err(disagreement());
        }
    }
    let mut pending = ids.to_vec();
    while let Some(id) = pending.pop() {
        if !members.remove(&id) {
            return Err(disagreement());
        }
        let kind = &native.statement(id).kind;
        if !matches!(kind, StatementKind::Unconverted { .. }) {
            pending.extend(kind.children());
        }
    }
    Ok(())
}
/// Decision qualifier on an `if` or `case`/`casex`/`casez` statement
/// (IEEE 1800-2023 12.4.2, 12.5.3).
#[derive(Clone, Copy, PartialEq, Eq)]
enum DecisionQualifier {
    Unique,
    Unique0,
    Priority,
}

impl DecisionQualifier {
    fn from_statement(statement: &celox_sv_syntax::Statement) -> Option<Self> {
        match statement.qualifier.as_deref()? {
            "unique" => Some(Self::Unique),
            "unique0" => Some(Self::Unique0),
            "priority" => Some(Self::Priority),
            _ => None,
        }
    }

    fn as_str(self) -> &'static str {
        match self {
            Self::Unique => "unique",
            Self::Unique0 => "unique0",
            Self::Priority => "priority",
        }
    }

    fn checks_overlap(self) -> bool {
        matches!(self, Self::Unique | Self::Unique0)
    }

    fn checks_no_match(self) -> bool {
        matches!(self, Self::Unique | Self::Priority)
    }
}

/// Common comparison shape across the selector and all labels of a
/// `unique`/`unique0` case statement, so per-item overlap checks preserve
/// IEEE 1800-2023 12.5 comparison sizing, signedness, and real conversion.
#[derive(Clone, Copy)]
enum CaseOverlapType {
    Integral {
        width: usize,
        signed: bool,
        four_state: bool,
        selector_matches: bool,
    },
    Real,
    Shortreal,
}

struct IfBranch {
    effects: Vec<Stmt>,
    condition: Expr,
    body: Vec<Stmt>,
}

struct IfState {
    id: StatementId,
    index: usize,
    qualifier: Option<DecisionQualifier>,
    branches: Vec<IfBranch>,
}
struct ContainerCase {
    selector: array_reductions::SetOperand,
    arrays: HashMap<celox_sv_syntax::ExprId, Arc<ContainerType>>,
}

struct CaseState {
    id: StatementId,
    index: usize,
    kind: CaseKind,
    qualifier: Option<DecisionQualifier>,
    selector_expr: celox_sv_syntax::ExprId,
    selector: Expr,
    /// Whether the statement compares chandles (6.14).
    chandles: bool,
    /// Whether it compares strings (see [`BodyState::case_header`]).
    strings: bool,
    fill_width: Option<usize>,
    inside_context: Option<ExprType>,
    overlap_type: Option<CaseOverlapType>,
    containers: Option<Box<ContainerCase>>,
    items: Vec<CaseItemBase<Expr, LValue>>,
    default: Option<Vec<Stmt>>,
}
struct RandcaseState {
    id: StatementId,
    index: usize,
    /// The hidden variables holding the evaluated weights, and the width
    /// they and the pick share (18.16).
    weights: Vec<String>,
    width: usize,
    items: Vec<Vec<Stmt>>,
}

/// One arm of a pattern-matching construct, lowered (12.6): statements
/// that run when the arm is reached, before its condition (saving the
/// scrutinee, and the bindings a later clause reads), its condition, the
/// bindings that run when it holds, an optional filter condition that
/// runs after them, and its body.
struct PatternArm {
    setup: Vec<Stmt>,
    condition: Option<Expr>,
    bindings: Vec<Stmt>,
    filter_setup: Vec<Stmt>,
    filter: Option<Expr>,
    body: Vec<Stmt>,
}

struct PatternState {
    id: StatementId,
    index: usize,
    kind: CaseKind,
    arms: Vec<PatternArm>,
    default: Option<Vec<Stmt>>,
    default_done: bool,
    /// The saved scrutinee value and its layout (`case ... matches`), or
    /// none for an if statement, whose clauses save their own scrutinees.
    scrutinee: Option<(Expr, pattern_match::MatchLayout)>,
}

// Every statement pushes a continuation, including simple statements.
// Keep large assertion and pattern payloads off the common stack.
struct AssertionState {
    call_start: usize,
    procedural: bool,
    concurrent: Option<Option<Expr>>,
    condition: Expr,
    stages: Option<assertions::SequenceMonitor>,
    expect: Option<ExpectAttempt>,
    assertion: celox_design::AssertionSite,
    prelude: Vec<Stmt>,
}

enum Job {
    Enter(StatementId),
    EndScope,
    /// Leave a named block or fork: `%m` names the scope around it again.
    EndScopeName(Option<std::sync::Arc<expression_binding::ScopeName>>),
    /// Wrap the statements built since `start` as the named block `id`
    /// when a `disable` in them named it; they stay flattened otherwise.
    BlockEnd {
        id: u64,
        start: usize,
        parallel: bool,
    },
    ForkNext {
        items: Vec<StatementId>,
        index: usize,
        join: celox_design::ForkJoin,
        branches: Vec<Vec<Stmt>>,
        /// Per item, whether it registered a named branch block in
        /// `self.fork_blocks` that a sibling `disable` can kill (9.6.2).
        handles: Vec<bool>,
    },
    ForkBranch {
        items: Vec<StatementId>,
        index: usize,
        join: celox_design::ForkJoin,
        branches: Vec<Vec<Stmt>>,
        handles: Vec<bool>,
        start: usize,
        sensitivity: usize,
        parent_body: system_functions::Body,
    },
    WaitOrderPass {
        id: StatementId,
        start: usize,
    },
    IfNext(IfState),
    IfBranch {
        state: IfState,
        effects: Vec<Stmt>,
        condition: Expr,
        start: usize,
    },
    IfFinish {
        branches: Vec<(Expr, Vec<Stmt>)>,
        start: usize,
    },
    UniqueIfFinish {
        id: StatementId,
        qualifier: DecisionQualifier,
        has_otherwise: bool,
        branches: Vec<IfBranch>,
        start: usize,
    },
    CaseNext(CaseState),
    CaseBranch {
        state: CaseState,
        labels: Option<Vec<CaseLabel<Expr>>>,
        start: usize,
    },
    PatternNext(Box<PatternState>),
    PatternBranch {
        state: Box<PatternState>,
        setup: Vec<Stmt>,
        condition: Option<Expr>,
        bindings: Vec<Stmt>,
        filter_setup: Vec<Stmt>,
        filter: Option<Expr>,
        start: usize,
    },
    PatternDefault {
        state: Box<PatternState>,
        start: usize,
    },
    RandcaseNext(RandcaseState),
    RandcaseBranch {
        state: RandcaseState,
        start: usize,
    },
    Loop {
        kind: LoopKind<Expr>,
        init: Vec<Stmt>,
        condition: Option<Expr>,
        /// Statements that start each iteration (see
        /// [`BodyBuilder::loop_condition`]).
        prologue: Vec<Stmt>,
        step: Vec<Stmt>,
        scope: bool,
        start: usize,
    },
    DoWhile {
        native: celox_sv_syntax::ExprId,
        start: usize,
    },
    Foreach {
        loops: Vec<ForeachLoop>,
        start: usize,
    },
    /// The end of the statement an `@*` controls, which starts at `start`
    /// of the output; `sensitivity` is where its constant-folded branches
    /// start in the builder's sensitivity body.
    ImplicitEvent {
        start: usize,
        sensitivity: usize,
    },
    AssertionThen {
        state: Box<AssertionState>,
        keyword: String,
        span: Option<crate::procedural::SourceSpan>,
        failure: Option<StatementId>,
        start: usize,
    },
    AssertionFinish {
        state: Box<AssertionState>,
        then_body: Vec<Stmt>,
        default_failure: Option<(String, Option<crate::procedural::SourceSpan>)>,
        start: usize,
    },
}
/// The one evaluation attempt of an `expect` statement (IEEE 1800-2023
/// 16.17), which the executing process makes itself: from the next tick of
/// `clock`, each step at its offset in ticks, until a step misses or the
/// last one matches.
struct ExpectAttempt {
    clock: Stmt,
    negated: bool,
    /// The steps by offset: whether each matches at its tick, sampled, and
    /// whether it is an antecedent step, whose miss succeeds vacuously.
    steps: Vec<(u32, Expr, bool)>,
}

impl BodyBuilder<'_, '_, '_> {
    /// The queue type holding active process handles for a named fork branch
    /// that a sibling `disable` can kill (IEEE 1800-2023 9.6.2).
    pub(super) fn fork_handle_queue_type(&mut self) -> Converted<Type> {
        let handle = classes::handle(&mut self.session.types, processes::CLASS);
        containers::queue_of(handle, &self.tree, self.session, &self.dims)
    }

    fn decision_violation(&self, id: StatementId, message: String) -> Stmt {
        let statement = self.syntax().declarations().statement(id);
        Stmt::SystemTask {
            task: SystemTask::Severity(system_functions::Severity::Warning),
            args: vec![SystemTaskArg::Str(message)],
            site: super::source_span(statement.tokens, &self.tree),
            assertion: None,
            home: None,
        }
    }

    fn integral_type(width: usize, signed: bool, four_state: bool) -> Type {
        let mut ty = Type::new(if four_state {
            TypeKind::Logic
        } else {
            TypeKind::Bit
        });
        ty.is_signed = signed;
        if width > 1 {
            ty.packed_ranges = vec![PackedRange::new(
                ConstExpr::Literal((width - 1).to_string()),
                ConstExpr::Literal("0".into()),
            )];
        }
        ty
    }

    fn case_label_impure(label: &CaseLabel<Expr>) -> bool {
        match label {
            CaseLabel::Value(expr) => inlining::effectful(expr) || inlining::calls_subroutine(expr),
            CaseLabel::Range { low, high } => {
                inlining::effectful(low)
                    || inlining::calls_subroutine(low)
                    || inlining::effectful(high)
                    || inlining::calls_subroutine(high)
            }
        }
    }

    /// Lower a `unique if` or `unique0 if` with at least two branches
    /// (IEEE 1800-2023 12.4.2): evaluate all remaining conditions before
    /// executing the first matching body, warning on overlap and (for
    /// `unique` without `else`) on no match.
    fn finish_unique_if(
        &mut self,
        id: StatementId,
        qualifier: DecisionQualifier,
        has_otherwise: bool,
        branches: Vec<IfBranch>,
        otherwise: Vec<Stmt>,
    ) -> Vec<Stmt> {
        enum BranchEval {
            AlwaysTrue(Vec<Stmt>),
            Dynamic(IfBranch),
        }
        let mut active = Vec::with_capacity(branches.len());
        let mut static_trues = 0usize;
        for branch in branches {
            let constant =
                if !branch.effects.is_empty() || inlining::calls_subroutine(&branch.condition) {
                    None
                } else {
                    expr_to_const(self.session, branch.condition.clone()).and_then(|condition| {
                        eval_ast_const_expr(&self.tree.functions, &condition, &self.dims.const_env)
                    })
                };
            match constant {
                Some(0) => {
                    self.sensitivity_body.push(Stmt::Eval(branch.condition));
                    self.sensitivity_body.extend(branch.body);
                }
                Some(_) => {
                    self.sensitivity_body.push(Stmt::Eval(branch.condition));
                    static_trues += 1;
                    active.push(BranchEval::AlwaysTrue(branch.body));
                }
                None => active.push(BranchEval::Dynamic(branch)),
            }
        }

        if active.is_empty() {
            return if has_otherwise {
                otherwise
            } else if qualifier.checks_no_match() {
                vec![self.decision_violation(
                    id,
                    format!("{} if violation: no condition matched", qualifier.as_str()),
                )]
            } else {
                Vec::new()
            };
        }

        let mut stmts = Vec::new();
        if static_trues >= 1 {
            self.sensitivity_body.extend(otherwise);
            let mut first_true_body: Option<Vec<Stmt>> = None;
            let mut before_first_true: Vec<IfBranch> = Vec::new();
            let mut after_first_true: Vec<IfBranch> = Vec::new();
            for entry in active {
                match entry {
                    BranchEval::AlwaysTrue(body) => {
                        if first_true_body.is_none() {
                            first_true_body = Some(body);
                        } else {
                            self.sensitivity_body.extend(body);
                        }
                    }
                    BranchEval::Dynamic(branch) => {
                        if first_true_body.is_none() {
                            before_first_true.push(branch);
                        } else {
                            self.sensitivity_body.extend(branch.body);
                            after_first_true.push(IfBranch {
                                effects: branch.effects,
                                condition: branch.condition,
                                body: Vec::new(),
                            });
                        }
                    }
                }
            }
            let first_true_body = first_true_body.unwrap_or_default();
            let overlap_violation = self.decision_violation(
                id,
                format!(
                    "{} if violation: multiple conditions matched",
                    qualifier.as_str()
                ),
            );
            if before_first_true.is_empty() && after_first_true.is_empty() {
                if static_trues >= 2 {
                    stmts.push(overlap_violation);
                }
                stmts.extend(first_true_body);
                return stmts;
            }
            let overlap = (static_trues < 2).then(|| {
                let name = self.hidden(Type::new(TypeKind::Bit)).1;
                stmts.push(Stmt::Local {
                    name: name.clone(),
                    init: Some(Expr::Literal("1'b0".into())),
                });
                name
            });
            let mut flags = Vec::with_capacity(before_first_true.len());
            let mut bodies = Vec::with_capacity(before_first_true.len());
            for branch in before_first_true {
                let flag = self.hidden(Type::new(TypeKind::Bit)).1;
                stmts.push(Stmt::Local {
                    name: flag.clone(),
                    init: Some(Expr::Literal("1'b0".into())),
                });
                stmts.extend(branch.effects);
                let mut then_body = vec![Stmt::Assign {
                    lhs: LValue::Ident(flag.clone()),
                    rhs: Expr::Literal("1'b1".into()),
                    nonblocking: false,
                }];
                if let Some(overlap) = &overlap {
                    then_body.push(Stmt::Assign {
                        lhs: LValue::Ident(overlap.clone()),
                        rhs: Expr::Literal("1'b1".into()),
                        nonblocking: false,
                    });
                }
                stmts.push(Stmt::If {
                    condition: branch.condition,
                    then_body,
                    else_body: Vec::new(),
                });
                flags.push(Expr::Ident(flag));
                bodies.push(branch.body);
            }
            for branch in after_first_true {
                stmts.extend(branch.effects);
                if let Some(overlap) = &overlap {
                    stmts.push(Stmt::If {
                        condition: branch.condition,
                        then_body: vec![Stmt::Assign {
                            lhs: LValue::Ident(overlap.clone()),
                            rhs: Expr::Literal("1'b1".into()),
                            nonblocking: false,
                        }],
                        else_body: Vec::new(),
                    });
                } else if inlining::effectful(&branch.condition)
                    || inlining::calls_subroutine(&branch.condition)
                {
                    stmts.push(Stmt::Eval(branch.condition));
                } else {
                    self.sensitivity_body.push(Stmt::Eval(branch.condition));
                }
            }
            match overlap {
                Some(overlap) => stmts.push(Stmt::If {
                    condition: Expr::Ident(overlap),
                    then_body: vec![overlap_violation],
                    else_body: Vec::new(),
                }),
                None => stmts.push(overlap_violation),
            }
            let dispatch: Vec<(Expr, Vec<Stmt>)> = flags.into_iter().zip(bodies).collect();
            stmts.extend(self.fold_conditional(dispatch, first_true_body));
            return stmts;
        }

        let dynamic: Vec<IfBranch> = active
            .into_iter()
            .map(|entry| match entry {
                BranchEval::Dynamic(branch) => branch,
                BranchEval::AlwaysTrue(_) => unreachable!(),
            })
            .collect();
        let else_body = if has_otherwise {
            otherwise
        } else if qualifier.checks_no_match() {
            vec![self.decision_violation(
                id,
                format!("{} if violation: no condition matched", qualifier.as_str()),
            )]
        } else {
            Vec::new()
        };
        if dynamic.len() == 1 {
            let branch = dynamic.into_iter().next().unwrap();
            stmts.extend(branch.effects);
            stmts.extend(self.fold_conditional(vec![(branch.condition, branch.body)], else_body));
            return stmts;
        }

        let matched = self.hidden(Type::new(TypeKind::Bit)).1;
        let overlap = self.hidden(Type::new(TypeKind::Bit)).1;
        stmts.push(Stmt::Local {
            name: matched.clone(),
            init: Some(Expr::Literal("1'b0".into())),
        });
        stmts.push(Stmt::Local {
            name: overlap.clone(),
            init: Some(Expr::Literal("1'b0".into())),
        });
        let mut flags = Vec::with_capacity(dynamic.len());
        let mut bodies = Vec::with_capacity(dynamic.len());
        for branch in dynamic {
            let flag = self.hidden(Type::new(TypeKind::Bit)).1;
            stmts.push(Stmt::Local {
                name: flag.clone(),
                init: Some(Expr::Literal("1'b0".into())),
            });
            stmts.extend(branch.effects);
            stmts.push(Stmt::If {
                condition: branch.condition,
                then_body: vec![
                    Stmt::Assign {
                        lhs: LValue::Ident(flag.clone()),
                        rhs: Expr::Literal("1'b1".into()),
                        nonblocking: false,
                    },
                    Stmt::If {
                        condition: Expr::Ident(matched.clone()),
                        then_body: vec![Stmt::Assign {
                            lhs: LValue::Ident(overlap.clone()),
                            rhs: Expr::Literal("1'b1".into()),
                            nonblocking: false,
                        }],
                        else_body: vec![Stmt::Assign {
                            lhs: LValue::Ident(matched.clone()),
                            rhs: Expr::Literal("1'b1".into()),
                            nonblocking: false,
                        }],
                    },
                ],
                else_body: Vec::new(),
            });
            flags.push(Expr::Ident(flag));
            bodies.push(branch.body);
        }
        stmts.push(Stmt::If {
            condition: Expr::Ident(overlap),
            then_body: vec![self.decision_violation(
                id,
                format!(
                    "{} if violation: multiple conditions matched",
                    qualifier.as_str()
                ),
            )],
            else_body: Vec::new(),
        });
        let dispatch: Vec<(Expr, Vec<Stmt>)> = flags.into_iter().zip(bodies).collect();
        stmts.extend(self.fold_conditional(dispatch, else_body));
        stmts
    }

    /// Lower a completed `case`/`casex`/`casez` statement, emitting runtime
    /// overlap and no-match warnings for `unique`/`unique0`/`priority`
    /// qualifiers (IEEE 1800-2023 12.5.3).
    fn finish_case(&mut self, state: CaseState, keyword: &str) -> Converted<Vec<Stmt>> {
        let kind = if state.containers.is_some() {
            CaseKind::Exact
        } else {
            state.kind
        };
        let Some(qualifier) = state.qualifier else {
            return Ok(vec![Stmt::Case {
                kind,
                selector: state.selector,
                items: state.items,
                default: state.default,
            }]);
        };
        let id = state.id;
        let no_match_default = |builder: &Self, default: Option<Vec<Stmt>>| match default {
            Some(body) => Some(body),
            None if qualifier.checks_no_match() => Some(vec![builder.decision_violation(
                id,
                format!(
                    "{} {keyword} violation: no item matched",
                    qualifier.as_str()
                ),
            )]),
            None => None,
        };
        if !qualifier.checks_overlap() || state.items.len() <= 1 {
            return Ok(vec![Stmt::Case {
                kind,
                selector: state.selector,
                items: state.items,
                default: no_match_default(self, state.default),
            }]);
        }

        let labels_impure = state
            .items
            .iter()
            .any(|item| item.labels.iter().any(Self::case_label_impure));
        let selector_impure =
            inlining::effectful(&state.selector) || inlining::calls_subroutine(&state.selector);
        let force_real_cast = matches!(
            state.overlap_type,
            Some(CaseOverlapType::Real | CaseOverlapType::Shortreal)
        );
        let need_save = state.containers.is_none()
            && (force_real_cast
                || ((selector_impure || labels_impure)
                    && !matches!(state.selector, Expr::Literal(_))));

        let mut stmts = Vec::new();
        let (check_selector, dispatch_selector) = if need_save {
            let (saved, init_expr) = if state.chandles {
                let ty = type_binding::builtin_type("chandle", None).expect("a builtin type");
                (self.hidden(ty).1, state.selector)
            } else if state.strings {
                let ty = type_binding::builtin_type("string", None).expect("a builtin type");
                (self.hidden(ty).1, state.selector)
            } else if let Some(overlap_type) = state.overlap_type {
                match overlap_type {
                    CaseOverlapType::Real => {
                        let ty = type_binding::builtin_type("real", None).expect("a builtin type");
                        (self.hidden(ty).1, state.selector)
                    }
                    CaseOverlapType::Shortreal => {
                        let ty =
                            type_binding::builtin_type("shortreal", None).expect("a builtin type");
                        (self.hidden(ty).1, state.selector)
                    }
                    CaseOverlapType::Integral {
                        width,
                        signed,
                        four_state,
                        selector_matches,
                    } => {
                        let mut sel = state.selector;
                        if !selector_matches {
                            expression_binding::size_inside_fill(&mut sel, width);
                            sel = expression_binding::inside_selector(
                                sel,
                                Some(ExprType { width, signed }),
                            );
                        }
                        let ty = Self::integral_type(width, signed, four_state);
                        (self.hidden(ty).1, sel)
                    }
                }
            } else if let Some(ctx) = state.inside_context {
                let ty = Self::integral_type(ctx.width, ctx.signed, true);
                (self.hidden(ty).1, state.selector)
            } else {
                (self.hidden_of(state.selector_expr)?.1, state.selector)
            };
            stmts.push(Stmt::Local {
                name: saved.clone(),
                init: None,
            });
            stmts.push(Stmt::Assign {
                lhs: LValue::Ident(saved.clone()),
                rhs: init_expr,
                nonblocking: false,
            });
            let ident = Expr::Ident(saved);
            (ident.clone(), ident)
        } else {
            let mut check = state.selector.clone();
            if let Some(CaseOverlapType::Integral {
                width,
                signed,
                selector_matches: false,
                ..
            }) = state.overlap_type
            {
                expression_binding::size_inside_fill(&mut check, width);
                check =
                    expression_binding::inside_selector(check, Some(ExprType { width, signed }));
            }
            (check, state.selector)
        };

        let matched = self.hidden(Type::new(TypeKind::Bit)).1;
        let overlap = self.hidden(Type::new(TypeKind::Bit)).1;
        stmts.push(Stmt::Local {
            name: matched.clone(),
            init: Some(Expr::Literal("1'b0".into())),
        });
        stmts.push(Stmt::Local {
            name: overlap.clone(),
            init: Some(Expr::Literal("1'b0".into())),
        });

        let overlap_stmt = Stmt::If {
            condition: Expr::Ident(matched.clone()),
            then_body: vec![Stmt::Assign {
                lhs: LValue::Ident(overlap.clone()),
                rhs: Expr::Literal("1'b1".into()),
                nonblocking: false,
            }],
            else_body: vec![Stmt::Assign {
                lhs: LValue::Ident(matched),
                rhs: Expr::Literal("1'b1".into()),
                nonblocking: false,
            }],
        };

        if labels_impure {
            let mut flags = Vec::with_capacity(state.items.len());
            let mut bodies = Vec::with_capacity(state.items.len());
            for item in state.items {
                let flag = self.hidden(Type::new(TypeKind::Bit)).1;
                stmts.push(Stmt::Local {
                    name: flag.clone(),
                    init: Some(Expr::Literal("1'b0".into())),
                });
                stmts.push(Stmt::Case {
                    kind,
                    selector: check_selector.clone(),
                    items: vec![CaseItemBase {
                        labels: item.labels,
                        body: vec![
                            Stmt::Assign {
                                lhs: LValue::Ident(flag.clone()),
                                rhs: Expr::Literal("1'b1".into()),
                                nonblocking: false,
                            },
                            overlap_stmt.clone(),
                        ],
                    }],
                    default: None,
                });
                flags.push(Expr::Ident(flag));
                bodies.push(item.body);
            }
            stmts.push(Stmt::If {
                condition: Expr::Ident(overlap),
                then_body: vec![self.decision_violation(
                    id,
                    format!(
                        "{} {keyword} violation: multiple items matched",
                        qualifier.as_str()
                    ),
                )],
                else_body: Vec::new(),
            });
            let else_body = no_match_default(self, state.default).unwrap_or_default();
            let branches: Vec<(Expr, Vec<Stmt>)> = flags.into_iter().zip(bodies).collect();
            stmts.extend(self.fold_conditional(branches, else_body));
        } else {
            for item in &state.items {
                stmts.push(Stmt::Case {
                    kind,
                    selector: check_selector.clone(),
                    items: vec![CaseItemBase {
                        labels: item.labels.clone(),
                        body: vec![overlap_stmt.clone()],
                    }],
                    default: None,
                });
            }
            stmts.push(Stmt::If {
                condition: Expr::Ident(overlap),
                then_body: vec![self.decision_violation(
                    id,
                    format!(
                        "{} {keyword} violation: multiple items matched",
                        qualifier.as_str()
                    ),
                )],
                else_body: Vec::new(),
            });
            stmts.push(Stmt::Case {
                kind,
                selector: dispatch_selector,
                items: state.items,
                default: no_match_default(self, state.default),
            });
        }
        Ok(stmts)
    }

    /// Fold arms around a single continuation. A filtered arm stores
    /// whether both the pattern and filter succeeded before branching.
    fn fold_pattern_arms(
        &mut self,
        id: StatementId,
        qualifier: Option<DecisionQualifier>,
        construct: &str,
        has_default: bool,
        arms: Vec<PatternArm>,
        default: Vec<Stmt>,
    ) -> Vec<Stmt> {
        let item_word = if construct == "if" {
            "condition"
        } else {
            "item"
        };
        let mut rest = if has_default {
            default
        } else if let Some(qualifier) = qualifier
            && qualifier.checks_no_match()
        {
            vec![self.decision_violation(
                id,
                format!(
                    "{} {construct} violation: no {item_word} matched",
                    qualifier.as_str()
                ),
            )]
        } else {
            default
        };
        if let Some(qualifier) = qualifier
            && qualifier.checks_overlap()
            && arms.len() >= 2
        {
            let matched = self.hidden(Type::new(TypeKind::Bit)).1;
            let overlap = self.hidden(Type::new(TypeKind::Bit)).1;
            let mut stmts = vec![
                Stmt::Local {
                    name: matched.clone(),
                    init: Some(Expr::Literal("1'b0".into())),
                },
                Stmt::Local {
                    name: overlap.clone(),
                    init: Some(Expr::Literal("1'b0".into())),
                },
            ];
            let mut flags = Vec::with_capacity(arms.len());
            let mut bodies = Vec::with_capacity(arms.len());
            for arm in arms {
                let flag = self.hidden(Type::new(TypeKind::Bit)).1;
                stmts.push(Stmt::Local {
                    name: flag.clone(),
                    init: Some(Expr::Literal("1'b0".into())),
                });
                stmts.extend(arm.setup);
                let mark_match = vec![
                    Stmt::Assign {
                        lhs: LValue::Ident(flag.clone()),
                        rhs: Expr::Literal("1'b1".into()),
                        nonblocking: false,
                    },
                    Stmt::If {
                        condition: Expr::Ident(matched.clone()),
                        then_body: vec![Stmt::Assign {
                            lhs: LValue::Ident(overlap.clone()),
                            rhs: Expr::Literal("1'b1".into()),
                            nonblocking: false,
                        }],
                        else_body: vec![Stmt::Assign {
                            lhs: LValue::Ident(matched.clone()),
                            rhs: Expr::Literal("1'b1".into()),
                            nonblocking: false,
                        }],
                    },
                ];
                let mut inner = arm.bindings;
                inner.extend(arm.filter_setup);
                if let Some(filter) = arm.filter {
                    inner.push(Stmt::If {
                        condition: filter,
                        then_body: mark_match,
                        else_body: Vec::new(),
                    });
                } else {
                    inner.extend(mark_match);
                }
                if let Some(condition) = arm.condition {
                    stmts.push(Stmt::If {
                        condition,
                        then_body: inner,
                        else_body: Vec::new(),
                    });
                } else {
                    stmts.extend(inner);
                }
                flags.push(Expr::Ident(flag));
                bodies.push(arm.body);
            }
            stmts.push(Stmt::If {
                condition: Expr::Ident(overlap),
                then_body: vec![self.decision_violation(
                    id,
                    format!(
                        "{} {construct} violation: multiple {item_word}s matched",
                        qualifier.as_str()
                    ),
                )],
                else_body: Vec::new(),
            });
            let dispatch: Vec<(Expr, Vec<Stmt>)> = flags.into_iter().zip(bodies).collect();
            stmts.extend(self.fold_conditional(dispatch, rest));
            return stmts;
        }
        let mut enabled = None;
        for arm in arms.into_iter().rev() {
            let mut setup = arm.setup;
            let mut bindings = arm.bindings;
            bindings.extend(arm.filter_setup);
            let (condition, body) = match (arm.condition, arm.filter) {
                (Some(pattern), Some(filter)) => {
                    let enabled = enabled
                        .get_or_insert_with(|| self.hidden(Type::new(TypeKind::Bit)).1)
                        .clone();
                    let assign = |rhs| Stmt::Assign {
                        lhs: LValue::Ident(enabled.clone()),
                        rhs,
                        nonblocking: false,
                    };
                    setup.push(assign(Expr::Literal("1'b0".into())));
                    bindings.push(Stmt::If {
                        condition: filter,
                        then_body: vec![assign(Expr::Literal("1'b1".into()))],
                        else_body: Vec::new(),
                    });
                    setup.push(Stmt::If {
                        condition: pattern,
                        then_body: bindings,
                        else_body: Vec::new(),
                    });
                    (Expr::Ident(enabled), arm.body)
                }
                (None, Some(filter)) => {
                    setup.extend(bindings);
                    (filter, arm.body)
                }
                (condition, None) => {
                    bindings.extend(arm.body);
                    (
                        condition.unwrap_or_else(|| Expr::Literal("1'b1".into())),
                        bindings,
                    )
                }
            };
            setup.push(Stmt::If {
                condition,
                then_body: body,
                else_body: rest,
            });
            rest = setup;
        }
        rest
    }

    pub(in crate::ast) fn native_body(
        &mut self,
        ids: &[StatementId],
        authored: &[StatementId],
    ) -> Result<Vec<Stmt>, AnalyzerError> {
        validate_body(self.syntax().declarations(), ids, authored)?;
        let depth = self.names.scopes.len();
        let result = self
            .native_body_machine(ids)
            .and_then(|stmts| reject_escaped_places(&stmts).map(|()| stmts));
        // The imports a task or function body declares bind until the body
        // ends (IEEE 1800-2023 A.2.8).
        while let Some((at, _)) = self.outer_contexts.last()
            && *at >= depth
        {
            let (_, outer) = self.outer_contexts.pop().expect("an outer context");
            self.tree = outer;
        }
        // Restore lexical bindings on every diagnostic path, just as the old
        // recursive block/for wrappers did; no native failure is retried.
        while self.names.scopes.len() > depth {
            self.pop_scope();
        }
        result
    }
    pub(super) fn native_body_machine(
        &mut self,
        ids: &[StatementId],
    ) -> Result<Vec<Stmt>, AnalyzerError> {
        let mut last_statement = None;
        self.native_body_machine_inner(ids, &mut last_statement)
            .map_err(|error| {
                let span = last_statement.and_then(|id| {
                    let native = self.syntax().declarations();
                    source_span_in(native.statement(id).tokens, native)
                });
                error.with_location(span)
            })
    }

    fn native_body_machine_inner(
        &mut self,
        ids: &[StatementId],
        last_statement: &mut Option<StatementId>,
    ) -> Result<Vec<Stmt>, AnalyzerError> {
        let native = self.syntax().declarations();
        let mut jobs = Vec::new();
        jobs.extend(ids.iter().rev().map(|id| Job::Enter(*id)));
        // Authored block sequences append directly. Only semantic control
        // branches split off a body, so nested blocks/timing prefixes never
        // repeatedly copy a growing flattened statement vector.
        let mut output = Vec::new();
        while let Some(job) = jobs.pop() {
            match job {
                Job::ForkNext {
                    items,
                    index,
                    join,
                    mut branches,
                    handles,
                } => {
                    if let Some(&id) = items.get(index) {
                        if let StatementKind::Declaration(declaration) = &native.statement(id).kind
                        {
                            output.extend(self.block_item_declaration(declaration)?);
                            jobs.push(Job::ForkNext {
                                items,
                                index: index + 1,
                                join,
                                branches,
                                handles,
                            });
                        } else {
                            jobs.push(Job::ForkBranch {
                                items,
                                index,
                                join,
                                branches,
                                handles,
                                start: output.len(),
                                sensitivity: self.sensitivity_body.len(),
                                parent_body: self.body,
                            });
                            // Detached children obey task rules, independently
                            // of the function/final procedure spawning them.
                            if join == celox_design::ForkJoin::None {
                                self.body = system_functions::Body::Initial;
                            }
                            jobs.push(Job::Enter(id));
                        }
                    } else {
                        // The branches' names leave scope with the fork.
                        let registered = handles.iter().filter(|&&has_block| has_block).count();
                        let named = self
                            .fork_blocks
                            .split_off(self.fork_blocks.len() - registered);
                        // A branch a sibling `disable` names registers its
                        // process as its first act (9.6.2). Other named
                        // branches take no handle: an exposed process keeps
                        // its record for as long as the simulation runs.
                        let mut branch = 0;
                        let mut named = named.into_iter();
                        for (item, &has_block) in items.iter().zip(&handles) {
                            if matches!(native.statement(*item).kind, StatementKind::Declaration(_))
                            {
                                continue;
                            }
                            if has_block && let Some((_, handles_var, _, true)) = named.next() {
                                let queue_ty = self.fork_handle_queue_type()?;
                                let layout = queue_ty
                                    .container()
                                    .expect("a queue of process handles")
                                    .layout
                                    .clone();
                                let process_ty =
                                    classes::handle(&mut self.session.types, processes::CLASS);
                                let self_handle = self.hidden(process_ty).1;
                                let index = self.hidden(int_type()).1;
                                branches[branch].splice(
                                    0..0,
                                    [
                                        Stmt::Local {
                                            name: self_handle.clone(),
                                            init: Some(events::call(
                                                celox_design::ProcessOp::SelfHandleInternal,
                                                Vec::new(),
                                            )),
                                        },
                                        Stmt::Eval(containers::call(
                                            ContainerOp::PushBack,
                                            layout.clone(),
                                            vec![
                                                Expr::Ident(handles_var.clone()),
                                                Expr::Ident(self_handle.clone()),
                                            ],
                                        )),
                                    ],
                                );
                                // A branch that runs to its end removes its
                                // own handle from the active queue so a later
                                // `disable` does not see it and GC can reclaim
                                // the completed activation.
                                branches[branch].push(Stmt::Loop {
                                    kind: LoopKind::For,
                                    init: vec![Stmt::Local {
                                        name: index.clone(),
                                        init: Some(Expr::Literal("0".into())),
                                    }],
                                    condition: Some(Expr::Binary {
                                        left: Box::new(Expr::Ident(index.clone())),
                                        op: BinaryOp::Lt,
                                        right: Box::new(containers::call(
                                            ContainerOp::Size,
                                            layout.clone(),
                                            vec![Expr::Ident(handles_var.clone())],
                                        )),
                                    }),
                                    step: vec![Stmt::Assign {
                                        lhs: LValue::Ident(index.clone()),
                                        rhs: Expr::Binary {
                                            left: Box::new(Expr::Ident(index.clone())),
                                            op: BinaryOp::Add,
                                            right: Box::new(Expr::Literal("1".into())),
                                        },
                                        nonblocking: false,
                                    }],
                                    body: vec![Stmt::If {
                                        condition: Expr::Binary {
                                            left: Box::new(containers::call(
                                                ContainerOp::Get,
                                                layout.clone(),
                                                vec![
                                                    Expr::Ident(handles_var.clone()),
                                                    Expr::Ident(index.clone()),
                                                ],
                                            )),
                                            op: BinaryOp::Eq,
                                            right: Box::new(Expr::Ident(self_handle.clone())),
                                        },
                                        then_body: vec![
                                            Stmt::Eval(containers::call(
                                                ContainerOp::Delete,
                                                layout,
                                                vec![Expr::Ident(handles_var), Expr::Ident(index)],
                                            )),
                                            Stmt::Break,
                                        ],
                                        else_body: Vec::new(),
                                    }],
                                });
                                branches[branch].push(Stmt::Assign {
                                    lhs: LValue::Ident(self_handle),
                                    rhs: Expr::Literal("32'b0".into()),
                                    nonblocking: false,
                                });
                            }
                            branch += 1;
                        }
                        self.pop_scope();
                        output.push(Stmt::Fork {
                            join,
                            unseeded: false,
                            branches,
                        });
                    }
                }
                Job::ForkBranch {
                    items,
                    index,
                    join,
                    mut branches,
                    handles,
                    start,
                    sensitivity,
                    parent_body,
                } => {
                    self.body = parent_body;
                    let branch = output.split_off(start);
                    // Folded-away statements still carry syntactic effects,
                    // but belong to the child, not its function/final parent.
                    // Preserve that boundary just as for executable branches.
                    let discarded = self.sensitivity_body.split_off(sensitivity);
                    if !discarded.is_empty() {
                        self.sensitivity_body.push(Stmt::Fork {
                            join,
                            unseeded: false,
                            branches: vec![discarded],
                        });
                    }
                    let mut returns = false;
                    for stmt in &branch {
                        stmt.walk(&mut |s| returns |= matches!(s, Stmt::Return(_)));
                    }
                    if returns {
                        return Err(unsupported("return from a fork-join block"));
                    }
                    branches.push(branch);
                    jobs.push(Job::ForkNext {
                        items,
                        index: index + 1,
                        join,
                        branches,
                        handles,
                    });
                }
                Job::Enter(id) => {
                    *last_statement = Some(id);
                    match &native.statement(id).kind {
                        StatementKind::Empty => {}
                        StatementKind::Declaration(declaration) => {
                            output.extend(self.block_item_declaration(declaration)?)
                        }
                        StatementKind::Parallel { items, join, .. } => {
                            if join != "join_none"
                                || matches!(self.body, system_functions::Body::Always)
                            {
                                self.allow_timing("fork-join block")?;
                            }
                            self.push_scope();
                            if let Some(label) = native.statement(id).block_name() {
                                jobs.push(self.enter_scope_name(label));
                                jobs.push(self.named_block(
                                    label,
                                    native.statement(id).tokens.start,
                                    output.len(),
                                    true,
                                ));
                            }
                            let join = match join.as_str() {
                                "join" => celox_design::ForkJoin::All,
                                "join_any" => celox_design::ForkJoin::Any,
                                "join_none" => celox_design::ForkJoin::None,
                                _ => return Err(disagreement()),
                            };
                            // A branch that is a named block can be disabled
                            // by name from a sibling branch (9.6.2): record
                            // each such branch so a sibling `disable` can
                            // allocate a shared active-handle queue for it.
                            let mut handles = Vec::new();
                            for item in items.iter() {
                                let stmt = native.statement(*item);
                                let named = if matches!(stmt.kind, StatementKind::Block { .. }) {
                                    stmt.block_name().map(|label| {
                                        instances::normalize_identifier(&label.spelling)
                                    })
                                } else {
                                    None
                                };
                                handles.push(named.is_some());
                                if let Some(label) = named {
                                    self.fork_blocks.push((
                                        label,
                                        String::new(),
                                        String::new(),
                                        false,
                                    ));
                                }
                            }
                            jobs.push(Job::ForkNext {
                                items: items.clone(),
                                index: 0,
                                join,
                                branches: Vec::new(),
                                handles,
                            });
                        }
                        StatementKind::Block { items, .. } => {
                            self.push_scope();
                            if let Some(label) = native.statement(id).block_name() {
                                jobs.push(self.enter_scope_name(label));
                                jobs.push(self.named_block(
                                    label,
                                    native.statement(id).tokens.start,
                                    output.len(),
                                    contains_parallel(items, native),
                                ));
                            }
                            jobs.push(Job::EndScope);
                            jobs.extend(items.iter().rev().map(|id| Job::Enter(*id)));
                        }
                        StatementKind::Conditional { branches, .. } => {
                            // A predicate with pattern clauses lowers as
                            // pattern matching instead (IEEE 1800-2023 12.6.2).
                            let patterned = branches.iter().any(|branch| {
                                branch.predicate.items.iter().any(|item| {
                                    item.pattern.is_some()
                                        || self.predicate_is_patterned(item.expression)
                                })
                            });
                            if patterned {
                                jobs.push(Job::PatternNext(Box::new(PatternState {
                                    id,
                                    index: 0,
                                    kind: CaseKind::Exact,
                                    arms: Vec::new(),
                                    default: None,
                                    default_done: false,
                                    scrutinee: None,
                                })));
                            } else {
                                jobs.push(Job::IfNext(IfState {
                                    id,
                                    index: 0,
                                    qualifier: DecisionQualifier::from_statement(
                                        native.statement(id),
                                    ),
                                    branches: Vec::new(),
                                }));
                            }
                        }
                        StatementKind::Loop { kind, body } => {
                            if let Some(label) = scope::statement_label(native.statement(id)) {
                                jobs.push(self.enter_scope_name(label));
                            }
                            let mut prologue = Vec::new();
                            let (kind, condition, scope) = match kind {
                                LoopSyntax::While(value) => match self.loop_condition(*value)? {
                                    Some(stmts) => {
                                        prologue = stmts;
                                        (LoopKind::For, None, false)
                                    }
                                    None => (
                                        LoopKind::While,
                                        Some(self.native_condition(*value)?),
                                        false,
                                    ),
                                },
                                LoopSyntax::Repeat(value) => {
                                    expression_binding::check_chandle_array_operand(
                                        *value,
                                        native,
                                        &self.tree,
                                        self.session,
                                        &self.dims,
                                    )?;
                                    virtual_interfaces::check_operator(
                                        &self.tree,
                                        self.session,
                                        *value,
                                        native,
                                        &self.dims,
                                        "repeat",
                                    )?;
                                    // The count is evaluated once (12.7.2).
                                    output.extend(self.effects(&[*value])?);
                                    let mut count = self.native_value(*value)?;
                                    // A pattern predicate in the count runs
                                    // now, before the loop reads it (12.6.3).
                                    output.append(&mut self.pattern_prelude);
                                    // The count is evaluated once (IEEE 1800-2023
                                    // 12.7.2): one that calls a subroutine or has
                                    // an effect is saved before the loop, which may
                                    // read it more than once.
                                    if inlining::effectful(&count)
                                        || inlining::calls_subroutine(&count)
                                    {
                                        let saved = self.hidden_of(*value)?.1;
                                        output.push(Stmt::Assign {
                                            lhs: LValue::Ident(saved.clone()),
                                            rhs: count,
                                            nonblocking: false,
                                        });
                                        count = Expr::Ident(saved);
                                    }
                                    (LoopKind::Repeat(count), None, false)
                                }
                                LoopSyntax::Forever => (LoopKind::Forever, None, false),
                                LoopSyntax::DoWhile(value) => {
                                    jobs.push(Job::DoWhile {
                                        native: *value,
                                        start: output.len(),
                                    });
                                    jobs.push(Job::Enter(*body));
                                    continue;
                                }
                                LoopSyntax::For(header) => {
                                    self.push_scope();
                                    let header = self.for_header(header)?;
                                    jobs.push(Job::Loop {
                                        kind: LoopKind::For,
                                        init: header.init,
                                        condition: header.condition,
                                        prologue: header.prologue,
                                        step: header.steps,
                                        scope: true,
                                        start: output.len(),
                                    });
                                    jobs.push(Job::Enter(*body));
                                    continue;
                                }
                                LoopSyntax::Foreach(header) => {
                                    self.push_scope();
                                    let loops = self.native_foreach_indices(header)?;
                                    jobs.push(Job::Foreach {
                                        loops,
                                        start: output.len(),
                                    });
                                    jobs.push(Job::Enter(*body));
                                    continue;
                                }
                            };
                            jobs.push(Job::Loop {
                                kind,
                                init: Vec::new(),
                                condition,
                                prologue,
                                step: Vec::new(),
                                scope,
                                start: output.len(),
                            });
                            jobs.push(Job::Enter(*body));
                        }
                        // A randcase evaluates each weight once, as an
                        // unsigned value at the widest weight's precision,
                        // then picks a branch by a random number below their
                        // sum (IEEE 1800-2023 18.16).
                        StatementKind::Case {
                            keyword,
                            expression: None,
                            arms,
                            ..
                        } if keyword == "randcase" => {
                            let mut weight_ids = Vec::new();
                            for arm in arms {
                                match (arm.default, arm.matches.as_slice()) {
                                    (false, [celox_sv_syntax::CaseMatch::Expression(weight)]) => {
                                        weight_ids.push(*weight);
                                    }
                                    _ => return Err(unsupported("randcase item")),
                                }
                            }
                            if weight_ids.is_empty() {
                                return Err(unsupported("randcase without items"));
                            }
                            let weight_ids = weight_ids.into_iter().map(Some).collect::<Vec<_>>();
                            let (prelude, weights, width) =
                                self.randcase_weights(&weight_ids, 1, 0, "randcase")?;
                            output.extend(prelude);
                            jobs.push(Job::RandcaseNext(RandcaseState {
                                id,
                                index: 0,
                                weights,
                                width,
                                items: Vec::new(),
                            }));
                        }
                        // A case statement on a type reference selects its arm
                        // at elaboration: the first whose type matches, else the
                        // default one (IEEE 1800-2023 6.23).
                        StatementKind::Case {
                            keyword,
                            mode: None,
                            expression: Some(value),
                            arms,
                            ..
                        } if keyword == "case"
                            && expression_binding::type_references::reference(*value, native)
                                .is_some() =>
                        {
                            let qualifier = DecisionQualifier::from_statement(native.statement(id));
                            let (selected, overlap, handled) = self.type_case_arm(
                                *value,
                                arms,
                                qualifier.is_some_and(DecisionQualifier::checks_overlap),
                            )?;
                            if let Some(qualifier) = qualifier {
                                if qualifier.checks_overlap() && overlap {
                                    output.push(self.decision_violation(
                                        id,
                                        format!(
                                            "{} {keyword} violation: multiple items matched",
                                            qualifier.as_str()
                                        ),
                                    ));
                                }
                                if qualifier.checks_no_match() && !handled {
                                    output.push(self.decision_violation(
                                        id,
                                        format!(
                                            "{} {keyword} violation: no item matched",
                                            qualifier.as_str()
                                        ),
                                    ));
                                }
                            }
                            if let Some(body) = selected {
                                jobs.push(Job::Enter(body));
                            }
                        }
                        // A pattern-matching case statement (12.6.1): the
                        // selector is saved once, and each item is compiled
                        // against it by the pattern jobs.
                        StatementKind::Case {
                            keyword,
                            mode,
                            expression: Some(value),
                            ..
                        } if keyword != "randcase" && mode.as_deref() == Some("matches") => {
                            let (setup, saved, layout) = self.pattern_scrutinee(*value)?;
                            output.extend(setup);
                            let kind = match keyword.as_str() {
                                "casez" => CaseKind::Z,
                                "casex" => CaseKind::X,
                                _ => CaseKind::Exact,
                            };
                            jobs.push(Job::PatternNext(Box::new(PatternState {
                                id,
                                index: 0,
                                kind,
                                arms: Vec::new(),
                                default: None,
                                default_done: false,
                                scrutinee: Some((saved, layout)),
                            })));
                        }
                        StatementKind::Case {
                            keyword,
                            mode,
                            expression: Some(value),
                            arms,
                            ..
                        } if keyword != "randcase" => {
                            let qualifier = DecisionQualifier::from_statement(native.statement(id));
                            let labels = arms
                                .iter()
                                .flat_map(|arm| &arm.matches)
                                .filter_map(|case_match| match case_match {
                                    celox_sv_syntax::CaseMatch::Expression(label) => Some(*label),
                                    _ => None,
                                })
                                .collect::<Vec<_>>();
                            let bounds = arms
                                .iter()
                                .flat_map(|arm| &arm.matches)
                                .filter_map(|case_match| match case_match {
                                    celox_sv_syntax::CaseMatch::Range { left, right } => {
                                        Some([*left, *right])
                                    }
                                    _ => None,
                                })
                                .flatten()
                                .collect::<Vec<_>>();
                            let (effects, kind, mut selector, chandles, strings) = self
                                .case_header(keyword, mode.as_deref(), *value, &labels, &bounds)?;
                            // 12.5 sizes the selector and all labels together, across arms.
                            let context = if kind == CaseKind::Inside && !strings {
                                let bounded = bounds.iter().filter(|id| {
                                    !expression_binding::unbounded_endpoint(
                                        **id, native, &self.dims,
                                    )
                                });
                                let ids = std::iter::once(value)
                                    .chain(&labels)
                                    .chain(bounded)
                                    .map(|&id| {
                                        expression_binding::inside_element_type(
                                            &self.tree,
                                            self.session,
                                            id,
                                            native,
                                            &self.dims,
                                        )
                                    })
                                    .collect::<Vec<_>>();
                                expression_binding::inside_context(
                                    ids.iter()
                                        .map(|id| id.map(|ty| self.session.types.data(ty))),
                                )
                            } else {
                                None
                            };
                            let overlap_type = if qualifier
                                .is_some_and(DecisionQualifier::checks_overlap)
                                && kind != CaseKind::Inside
                                && !chandles
                                && !strings
                            {
                                let mut has_real = false;
                                let mut has_shortreal = false;
                                let mut ty_ids = Vec::with_capacity(1 + labels.len());
                                for &expr_id in std::iter::once(value).chain(&labels) {
                                    let ty = expression_types::type_of(
                                        &self.tree,
                                        self.session,
                                        expr_id,
                                        native,
                                        &self.dims,
                                    )
                                    .ok();
                                    if let Some(ty_id) = ty {
                                        match self.session.types.data(ty_id) {
                                            semantic_types::TyData::Real => has_real = true,
                                            semantic_types::TyData::Shortreal => {
                                                has_shortreal = true
                                            }
                                            _ => {}
                                        }
                                    }
                                    ty_ids.push(ty);
                                }
                                if has_real {
                                    Some(CaseOverlapType::Real)
                                } else if has_shortreal {
                                    Some(CaseOverlapType::Shortreal)
                                } else {
                                    let case_context = expression_binding::inside_context(
                                        ty_ids
                                            .iter()
                                            .map(|id| id.map(|ty| self.session.types.data(ty))),
                                    );
                                    case_context.map(|ctx| {
                                        let (four_state, selector_matches) =
                                            match ty_ids[0].map(|ty| self.session.types.data(ty)) {
                                                Some(semantic_types::TyData::Packed(packed)) => (
                                                    packed.four_state,
                                                    usize::try_from(packed.bits()).ok()
                                                        == Some(ctx.width)
                                                        && packed.signed == ctx.signed,
                                                ),
                                                _ => (true, false),
                                            };
                                        CaseOverlapType::Integral {
                                            width: ctx.width,
                                            signed: ctx.signed,
                                            four_state,
                                            selector_matches,
                                        }
                                    })
                                }
                            } else {
                                None
                            };
                            let fill_width = context.map(|ty| ty.width);
                            if let Some(width) = fill_width {
                                expression_binding::size_inside_fill(&mut selector, width);
                                selector = expression_binding::inside_selector(selector, context);
                            }
                            output.extend(effects);
                            let mut arrays = HashMap::default();
                            if kind == CaseKind::Inside {
                                for label in labels {
                                    if let Some(container) = containers::native_type(
                                        label,
                                        native,
                                        &self.tree,
                                        self.session,
                                        &self.dims,
                                    )? {
                                        arrays.insert(label, container);
                                    }
                                }
                            }
                            let capture = kind == CaseKind::Inside
                                && !strings
                                && inlining::effectful(&selector);
                            let containers = if arrays.is_empty() && !capture {
                                None
                            } else {
                                // Compare each label against one saved selector (12.5.4).
                                // Only a definite true may select a branch. In particular
                                // an unknown match is not a wildcard on the right of a case.
                                let mut saved = array_reductions::set_operand(
                                    *value,
                                    selector,
                                    strings,
                                    context,
                                    &self.tree,
                                    self.session,
                                    &self.dims,
                                )?;
                                let name = self.hidden(saved.ty.clone()).1;
                                output.push(Stmt::Assign {
                                    lhs: LValue::Ident(name.clone()),
                                    rhs: saved.value,
                                    nonblocking: false,
                                });
                                saved.value = Expr::Ident(name);
                                selector = Expr::Literal("1'b1".into());
                                Some(Box::new(ContainerCase {
                                    selector: saved,
                                    arrays,
                                }))
                            };
                            jobs.push(Job::CaseNext(CaseState {
                                id,
                                index: 0,
                                kind,
                                qualifier,
                                selector_expr: *value,
                                selector,
                                chandles,
                                strings,
                                fill_width,
                                inside_context: context,
                                overlap_type,
                                containers,
                                items: Vec::new(),
                                default: None,
                            }));
                        }
                        StatementKind::WaitOrder {
                            events: names,
                            success,
                            ..
                        } => {
                            self.allow_timing("wait order statement")?;
                            let mut handles = Vec::with_capacity(names.len());
                            for &name in names {
                                let event = self.native_value(name)?;
                                if !events::is_handle(
                                    &self.tree,
                                    self.session,
                                    name,
                                    native,
                                    &self.dims,
                                ) {
                                    return Err(unsupported(
                                        "wait_order operand must name an event",
                                    ));
                                }
                                handles.push(event);
                            }
                            output.push(Stmt::Eval(events::call(
                                celox_design::ProcessOp::WaitOrder,
                                handles,
                            )));
                            jobs.push(Job::WaitOrderPass {
                                id,
                                start: output.len(),
                            });
                            if let Some(success) = success {
                                jobs.push(Job::Enter(*success));
                            }
                        }
                        StatementKind::Wait { condition, body } => {
                            self.allow_timing("wait statement")?;
                            // `wait(e.triggered)` (IEEE 1800-2023 15.5.3).
                            if let Some(event) = events::triggered(
                                &self.tree,
                                self.session,
                                *condition,
                                self.syntax().declarations(),
                                &self.dims,
                            )? {
                                let event = self.native_value(event)?;
                                // A level wait also checks the condition again when
                                // a variable of the design names another event.
                                // A property store can change the prefix as well.
                                if self.watched_handle(&event) || self.watched_property(&event) {
                                    output.extend(self.wait_statements(events::call(
                                        celox_design::ProcessOp::Triggered,
                                        vec![event],
                                    ))?);
                                } else {
                                    output.push(Stmt::Eval(events::call(
                                        celox_design::ProcessOp::WaitTriggered,
                                        vec![event],
                                    )));
                                }
                            } else if let Some(statements) = self.pattern_wait(*condition)? {
                                output.extend(statements);
                            } else {
                                let (setup, condition) = if self.predicate_is_patterned(*condition)
                                {
                                    if super::effects::has_updates(native, &[*condition]) {
                                        return Err(unsupported(
                                            "increment or decrement expression in this context",
                                        ));
                                    }
                                    let mut clauses = Vec::new();
                                    self.predicate_clauses(*condition, &mut clauses);
                                    let (setup, verdict) = self.eval_predicate_clauses(&clauses)?;
                                    (
                                        setup,
                                        verdict.unwrap_or_else(|| Expr::Literal("1'b1".into())),
                                    )
                                } else {
                                    let value = self.native_scalar_value(*condition)?;
                                    (std::mem::take(&mut self.pattern_prelude), value)
                                };
                                if setup.is_empty() {
                                    output.extend(self.wait_statements(condition)?);
                                } else {
                                    // Pattern setup waits on signal changes. A
                                    // trigger alone would never run it again.
                                    let mut reads_triggered = events::reads_triggered(&condition);
                                    for stmt in &setup {
                                        stmt.walk(&mut |stmt| match stmt {
                                            Stmt::Assign { rhs, .. }
                                            | Stmt::Local {
                                                init: Some(rhs), ..
                                            } => {
                                                reads_triggered |= events::reads_triggered(rhs);
                                            }
                                            Stmt::If { condition, .. } => {
                                                reads_triggered |=
                                                    events::reads_triggered(condition);
                                            }
                                            _ => {}
                                        });
                                    }
                                    if reads_triggered {
                                        return Err(unsupported(
                                            "`triggered` in a wait condition with pattern setup",
                                        ));
                                    }
                                    // A pattern predicate in a wait
                                    // condition is recomputed whenever what
                                    // it reads changes, until it holds
                                    // (9.4.3, 12.6.3).
                                    let reads =
                                        pattern_match::pattern_read_names(&setup, &condition);
                                    output.extend(setup.clone());
                                    if reads.is_empty() {
                                        // Nothing can change the result:
                                        // the wait stands as it is.
                                        output.extend(self.wait_statements(condition)?);
                                    } else {
                                        let items = reads
                                            .into_iter()
                                            .map(|name| EventItemBase {
                                                edge: EventEdge::Any,
                                                expr: Expr::Ident(name),
                                                iff: None,
                                            })
                                            .collect();
                                        let mut body = vec![Stmt::WaitEvent(items)];
                                        body.extend(setup);
                                        output.push(Stmt::Loop {
                                            kind: LoopKind::While,
                                            init: Vec::new(),
                                            condition: Some(Expr::Unary {
                                                op: UnaryOp::LogicNot,
                                                expr: Box::new(procedural_truth_condition(
                                                    condition,
                                                )),
                                            }),
                                            step: Vec::new(),
                                            body,
                                        });
                                    }
                                }
                            }
                            jobs.push(Job::Enter(*body));
                        }
                        StatementKind::Timing { control, body } => {
                            if self.implicit_event_control(*control)? {
                                jobs.push(Job::ImplicitEvent {
                                    start: output.len(),
                                    sensitivity: self.sensitivity_body.len(),
                                });
                            } else {
                                output.extend(self.timing_control_statements(*control)?);
                            }
                            jobs.push(Job::Enter(*body));
                        }
                        // Explicit typed assignments/calls/assertions/unsupported
                        // forms retain their established binders and diagnostics.
                        StatementKind::Assertion {
                            keyword,
                            header:
                                header @ (celox_sv_syntax::AssertionHeader::Immediate { .. }
                                | celox_sv_syntax::AssertionHeader::Concurrent { .. }),
                            success,
                            failure,
                        } => {
                            let mut stages = None;
                            let mut expect = None;
                            let mut prelude = Vec::new();
                            let mut procedural = false;
                            let (condition, deferred, concurrent) = match header {
                                celox_sv_syntax::AssertionHeader::Immediate {
                                    deferred,
                                    condition,
                                    ..
                                } => {
                                    // The expression is evaluated as the
                                    // condition of an `if` is, when the
                                    // statement runs, a deferred one's too
                                    // (IEEE 1800-2023 16.3, 16.4): its
                                    // assignments and `$cast`s run first, and
                                    // not at all while assertions are off,
                                    // which start no attempt (20.11).
                                    prelude = self.effects(&[*condition])?;
                                    (
                                        self.native_assertion_condition(keyword, header)?,
                                        deferred,
                                        None,
                                    )
                                }
                                celox_sv_syntax::AssertionHeader::Concurrent {
                                    property, ..
                                } if keyword == "expect" => {
                                    expect = Some(self.expect_attempt(property)?);
                                    (Expr::Literal("1'b1".into()), &None, None)
                                }
                                celox_sv_syntax::AssertionHeader::Concurrent {
                                    property:
                                        celox_sv_syntax::PropertySpec {
                                            clock,
                                            disable,
                                            negations,
                                            antecedent,
                                            condition,
                                            equivalent,
                                            sequence,
                                            until,
                                        },
                                    module_item,
                                    ..
                                } => {
                                    let clock = if *module_item {
                                        self.concurrent_assertion = true;
                                        // The module assertion has its resolved leading clock (16.16).
                                        clock.ok_or_else(|| {
                                            unsupported(
                                                "concurrent assertion without a clocking event",
                                            )
                                        })?
                                    } else {
                                        procedural = true;
                                        self.embedded.as_ref().ok_or_else(|| unsupported(
                                        "procedural concurrent assertion outside a single-tick, same-clock always procedure",
                                    ))?.clock
                                    };
                                    self.dims.sampling_global_clock =
                                        clocking::is_global_event(&self.tree, clock, &self.dims)?;
                                    if !matches!(keyword.as_str(), "assert" | "assume" | "cover") {
                                        return Err(unsupported("concurrent assertion directive"));
                                    }
                                    let sequence =
                                        sequence.map(|id| self.bind_sequence(id)).transpose()?;
                                    let sequence = sequence.as_ref();
                                    let negated = !negations.is_multiple_of(2);
                                    if negated
                                        && (until.is_some()
                                            || antecedent.is_some()
                                            || sequence.is_some_and(|s| s.antecedent.is_some()))
                                    {
                                        return Err(unsupported(
                                            "negation of an implication or until property",
                                        ));
                                    }
                                    // A bare sequence is weak under assert/assume, strong
                                    // under cover (16.12.2). Negation reverses the verdict
                                    // of incomplete attempts at the end of a finite trace.
                                    let pending = negated.then_some(if keyword == "cover" {
                                        celox_design::AssertionOutcome::Pass
                                    } else {
                                        celox_design::AssertionOutcome::Fail
                                    });
                                    let monitor = if let Some(until) = until {
                                        Some(self.until_monitor(
                                            *antecedent,
                                            sequence.and_then(|seq| seq.antecedent.as_ref()),
                                            *condition,
                                            *until,
                                            *disable,
                                        )?)
                                    } else if let Some(sequence) = sequence {
                                        self.bounded_monitor(sequence, *disable, pending)?
                                    } else {
                                        None
                                    };
                                    if let Some(monitor) = monitor {
                                        stages = Some(assertions::SequenceMonitor {
                                            stages: Vec::new(),
                                            ticks: None,
                                            updates: Vec::new(),
                                            start: Vec::new(),
                                            disabled: None,
                                            multiclock: Some(monitor.decisions),
                                            unresolved: monitor.unresolved,
                                        });
                                        (Expr::Literal("1'b1".into()), &None, Some(None))
                                    } else if negated && sequence.is_some() {
                                        return Err(unsupported(
                                            "negation of this sequence property",
                                        ));
                                    } else if let Some(sequence) = sequence
                                        && multiclock::clocked(&sequence.consequent)
                                    {
                                        // A multiclocked sequence (16.13): its
                                        // own decisions over each of its clocks.
                                        if disable.is_some() {
                                            return Err(unsupported(
                                                "disable iff of a multiclocked sequence",
                                            ));
                                        }
                                        let multiclock =
                                            self.multiclock_monitor(clock, sequence)?;
                                        stages = Some(assertions::SequenceMonitor {
                                            stages: Vec::new(),
                                            ticks: None,
                                            updates: Vec::new(),
                                            start: Vec::new(),
                                            disabled: None,
                                            multiclock: Some(multiclock),
                                            unresolved: None,
                                        });
                                        (Expr::Literal("1'b1".into()), &None, Some(None))
                                    } else if let Some(sequence) = sequence {
                                        let mut monitor = self.sequence_stages(sequence)?;
                                        let disable = disable
                                            .map(|id| {
                                                self.native_scalar_value(id)
                                                    .map(procedural_truth_condition)
                                            })
                                            .transpose()?;
                                        if let Some(disable) = &disable {
                                            self.concurrent_operand(disable)?;
                                            assertions::concurrent_disable(disable)?;
                                            // An attempt of one tick is disabled at that tick;
                                            // a longer one whenever the condition is true
                                            // until it ends.
                                            if let Some((_, length)) = &monitor.ticks {
                                                monitor.disabled =
                                                    Some(self.disable_history(disable, *length));
                                            }
                                        }
                                        stages = Some(monitor);
                                        (Expr::Literal("1'b1".into()), &None, Some(disable))
                                    } else {
                                        let saved = self.dims.effect_values.clone();
                                        let roots = [Some(*condition), *antecedent, *equivalent];
                                        let future = self.prepare_future_operands(roots)?;
                                        let mut operand = self.native_scalar_value(*condition)?;
                                        self.concurrent_operand(&operand)?;
                                        // `p iff q` holds when both are true or
                                        // both false; X/Z is false (16.12.8).
                                        if let Some(equivalent) = equivalent {
                                            let equivalent =
                                                self.native_scalar_value(*equivalent)?;
                                            self.concurrent_operand(&equivalent)?;
                                            operand = Expr::Binary {
                                                left: Box::new(procedural_truth_condition(operand)),
                                                op: BinaryOp::Eq,
                                                right: Box::new(procedural_truth_condition(
                                                    equivalent,
                                                )),
                                            };
                                        }
                                        if negated {
                                            // Negate the Boolean result, not the four-state
                                            // expression: an X or Z did not match (16.6).
                                            operand = Expr::Unary {
                                                op: UnaryOp::LogicNot,
                                                expr: Box::new(procedural_truth_condition(operand)),
                                            };
                                        }
                                        if let Some(antecedent) = antecedent {
                                            let antecedent =
                                                self.native_scalar_value(*antecedent)?;
                                            self.concurrent_operand(&antecedent)?;
                                            // A Boolean sequence matches only when true.
                                            // X/Z antecedents have no match (16.12.7).
                                            let matched = procedural_truth_condition(antecedent);
                                            operand = Expr::Binary {
                                                left: Box::new(Expr::Unary {
                                                    op: UnaryOp::LogicNot,
                                                    expr: Box::new(matched),
                                                }),
                                                op: BinaryOp::LogicOr,
                                                right: Box::new(operand),
                                            };
                                        }
                                        let condition = procedural_truth_condition(Expr::Call {
                                            callee: Callee::System(SystemFunction::Sampled),
                                            args: vec![Some(operand)],
                                            arg_order: Vec::new(),
                                        });
                                        self.dims.effect_values = saved;
                                        let disable = disable
                                            .map(|id| {
                                                self.native_scalar_value(id)
                                                    .map(procedural_truth_condition)
                                            })
                                            .transpose()?;
                                        if let Some(disable) = &disable {
                                            self.concurrent_operand(disable)?;
                                            assertions::concurrent_disable(disable)?;
                                        }
                                        if let Some(captures) = future {
                                            let mut monitor =
                                                self.future_decision(condition, disable);
                                            monitor.start.extend(captures);
                                            stages = Some(monitor);
                                            (Expr::Literal("1'b1".into()), &None, Some(None))
                                        } else {
                                            (condition, &None, Some(disable))
                                        }
                                    }
                                }
                                _ => unreachable!(),
                            };
                            self.dims.sampling_global_clock = false;
                            if procedural && stages.is_some() {
                                return Err(unsupported(
                                    "procedural concurrent assertion over multiple ticks",
                                ));
                            }
                            let statement = native.statement(id);
                            // The action of a deferred assertion is one
                            // subroutine call (IEEE 1800-2023 16.4), not a block.
                            if deferred.is_some()
                                && success.iter().chain(failure).any(|&action| {
                                    !matches!(
                                        native.statement(action).kind,
                                        StatementKind::Empty | StatementKind::Expression(_)
                                    )
                                })
                            {
                                return Err(unsupported(
                                    "deferred assertion action other than one display or severity task call",
                                ));
                            }
                            // A labeled assertion is a labeled statement, which
                            // `%m` in its actions names (IEEE 1800-2023 21.2.1.5),
                            // until the assertion ends.
                            if let Some(label) = statement.label.clone() {
                                jobs.push(self.enter_scope_name(&label));
                            }
                            jobs.push(Job::AssertionThen {
                                state: Box::new(AssertionState {
                                    call_start: self
                                        .clock_assertion_calls
                                        .as_ref()
                                        .map_or(0, Vec::len),
                                    procedural,
                                    concurrent,
                                    condition,
                                    stages,
                                    expect,
                                    assertion: celox_design::AssertionSite {
                                        label: statement
                                            .label
                                            .as_ref()
                                            .map(|label| label.value().to_owned()),
                                        directive: match keyword.as_str() {
                                            "assume" => celox_design::AssertionDirective::Assume,
                                            "cover" => celox_design::AssertionDirective::Cover,
                                            _ => celox_design::AssertionDirective::Assert,
                                        },
                                        deferral: match deferred {
                                            None => celox_design::AssertionDeferral::None,
                                            Some(celox_sv_syntax::AssertionDeferral::Zero) => {
                                                celox_design::AssertionDeferral::Observed
                                            }
                                            Some(celox_sv_syntax::AssertionDeferral::Final) => {
                                                celox_design::AssertionDeferral::Final
                                            }
                                        },
                                        outcome: celox_design::AssertionOutcome::Fail,
                                    },
                                    prelude,
                                }),
                                keyword: keyword.clone(),
                                span: super::source_span(statement.tokens, &self.tree),
                                failure: *failure,
                                start: output.len(),
                            });
                            if let Some(success) = success {
                                jobs.push(Job::Enter(*success));
                            }
                        }
                        // In a randsequence code block, `break` outside a loop
                        // and `return` leave the statement or a production
                        // (IEEE 1800-2023 18.17.6).
                        StatementKind::Break | StatementKind::Return(_)
                            if let Some(exit) = self.randsequence_exits.get(&id).cloned() =>
                        {
                            let value = match &native.statement(id).kind {
                                StatementKind::Return(value) => *value,
                                _ => None,
                            };
                            output.extend(self.randsequence_exit(value, exit)?);
                        }
                        StatementKind::Break => output.push(Stmt::Break),
                        StatementKind::Continue => output.push(Stmt::Continue),
                        StatementKind::Return(value) => {
                            if let Some(id) = value {
                                output.extend(self.effects(&[*id])?);
                                let constructed = self
                                    .return_shape
                                    .as_ref()
                                    .filter(|shape| shape.unpacked.is_empty())
                                    .and_then(|shape| {
                                        expression_binding::objects::shape_class(
                                            shape,
                                            &self.tree,
                                            self.session,
                                            &self.dims,
                                        )
                                    })
                                    .map(|class| {
                                        expression_binding::objects::constructor(
                                            &self.tree,
                                            self.session,
                                            *id,
                                            native,
                                            &self.dims,
                                            &class,
                                        )
                                    })
                                    .transpose()?
                                    .flatten();
                                if let Some(mut value) = constructed {
                                    self.rename_expr(&mut value);
                                    output.push(Stmt::Return(Some(value)));
                                } else {
                                    // A pattern predicate in the value runs
                                    // before the return reads it (12.6.3).
                                    self.prepare_pattern_values(*id)?;
                                    output.append(&mut self.pattern_prelude);
                                    // A result of an unpacked array type is assigned
                                    // like any array (IEEE 1800-2023 7.6, 13.4.1).
                                    if let Some(target) = self
                                        .return_shape
                                        .as_ref()
                                        .filter(|shape| !shape.unpacked.is_empty())
                                    {
                                        array_compatibility::check_native_unpacked_assignment(
                                            &self.tree,
                                            self.session,
                                            *id,
                                            target,
                                            || "return value".into(),
                                            &self.dims,
                                        )?;
                                    }
                                    // A class handle result takes a handle its class
                                    // takes (8.16, 13.4.1).
                                    if let Some(class) = self
                                        .return_shape
                                        .as_ref()
                                        .filter(|shape| shape.unpacked.is_empty())
                                        .and_then(|shape| {
                                            expression_binding::objects::shape_class(
                                                shape,
                                                &self.tree,
                                                self.session,
                                                &self.dims,
                                            )
                                        })
                                    {
                                        expression_binding::check_handle_assignment(
                                            &self.tree,
                                            self.session,
                                            *id,
                                            native,
                                            &self.dims,
                                            &class,
                                            || "return value".into(),
                                        )?;
                                    }
                                    if let Some(chandle) = self.return_chandle {
                                        expression_binding::check_chandle_assignment(
                                            chandle,
                                            *id,
                                            &self.tree,
                                            native,
                                            &self.dims,
                                            self.session,
                                        )?;
                                    }
                                    let bind = if self.return_chandle == Some(true) {
                                        expression_binding::bind_chandle_value
                                    } else {
                                        expression_binding::bind_value
                                    };
                                    let mut value = bind(
                                        *id,
                                        native,
                                        &self.tree,
                                        self.session,
                                        &self.dims,
                                        self.return_shape.as_ref(),
                                    )?;
                                    self.rename_expr(&mut value);
                                    output.push(Stmt::Return(Some(value)));
                                }
                            } else {
                                output.push(Stmt::Return(None));
                            }
                        }
                        StatementKind::Unconverted { category, .. }
                            if category == "randsequence" =>
                        {
                            output.extend(self.randsequence(id)?)
                        }
                        _ => output.extend(self.native_statement_leaf(&native.statement(id).kind)?),
                    }
                }
                Job::EndScope => self.pop_scope(),
                Job::EndScopeName(previous) => self.dims.scope_name = previous,
                Job::BlockEnd {
                    id,
                    start,
                    parallel,
                } => {
                    let Some((label, registered, targeted)) = self.named_blocks.pop() else {
                        return Err(disagreement());
                    };
                    debug_assert_eq!(registered, id);
                    // A block no `disable` names is ordinary sequential
                    // code: keeping it flat leaves every analysis of the
                    // enclosing statement list as it is without the label.
                    let mut body = output.split_off(start);
                    if targeted && !parallel {
                        if self.owner.is_some() {
                            external_disables::timing_controls(
                                id,
                                &mut body,
                                &mut self.state.disables.epochs,
                            );
                        }
                        body = vec![Stmt::Block { id, body }];
                    }
                    // A lexical jump cannot end other branches. Bind those
                    // exits to the same process as an outside disable (9.6.2).
                    let exit = (targeted && parallel).then_some(id);
                    output.extend(self.external_disable_block(label, body, exit)?);
                }
                Job::ImplicitEvent { start, sensitivity } => {
                    let wait = timing::implicit_event(
                        &output[start..],
                        &self.sensitivity_body[sensitivity..],
                    );
                    output.insert(start, wait);
                }
                Job::AssertionThen {
                    state,
                    keyword,
                    span,
                    failure,
                    start,
                } => {
                    let then_body = output.split_off(start);
                    jobs.push(Job::AssertionFinish {
                        state,
                        then_body,
                        default_failure: if failure.is_none() && keyword != "cover" {
                            Some((keyword, span))
                        } else {
                            None
                        },
                        start: output.len(),
                    });
                    if let Some(failure) = failure {
                        jobs.push(Job::Enter(failure));
                    }
                }
                Job::AssertionFinish {
                    state,
                    mut then_body,
                    default_failure,
                    start,
                } => {
                    let AssertionState {
                        call_start,
                        procedural,
                        concurrent,
                        condition,
                        mut stages,
                        expect,
                        assertion,
                        prelude,
                    } = *state;
                    let mut else_body = output.split_off(start);
                    if let Some((keyword, span)) = default_failure {
                        else_body = assertion_failure(&keyword, span);
                    }
                    if assertion.deferral != celox_design::AssertionDeferral::None {
                        deferred_action(&then_body)?;
                        deferred_action(&else_body)?;
                    }
                    attribute_reports(
                        &mut then_body,
                        &assertion,
                        celox_design::AssertionOutcome::Pass,
                    );
                    attribute_reports(
                        &mut else_body,
                        &assertion,
                        celox_design::AssertionOutcome::Fail,
                    );
                    // An `expect` statement is not an assertion the tasks
                    // control (20.11).
                    if let Some(attempt) = expect {
                        output.extend(self.expect_statements(attempt, then_body, else_body));
                        continue;
                    }
                    let controlled = self.controls_assertions();
                    if concurrent.is_some() {
                        // `timed_tasks::classify` checks the actions once
                        // every subroutine is known.
                        // Evaluate every predicate in Observed; neither action can run
                        // until all the monitors have made that decision.
                        then_body.insert(0, Stmt::AssertionRegion { reactive: true });
                        else_body.insert(0, Stmt::AssertionRegion { reactive: true });
                        if !procedural {
                            output.push(Stmt::AssertionRegion { reactive: false });
                        }
                    }
                    // A sequence over cycles decides each step that an
                    // attempt reaches at this tick, the oldest attempt first.
                    if let Some(multiclock) = stages
                        .as_mut()
                        .and_then(|monitor| monitor.multiclock.take())
                    {
                        let action_index_type = || match &multiclock.outcomes {
                            multiclock::Outcomes::Counts { .. }
                            | multiclock::Outcomes::Implication { .. } => {
                                assertions::attempt_count_type()
                            }
                            multiclock::Outcomes::Ordered { .. } => int_type(),
                        };
                        // A strong until or a negated sequence can have
                        // attempts decided only when the simulation ends.
                        if let Some(unresolved) = stages
                            .as_mut()
                            .and_then(|monitor| monitor.unresolved.take())
                        {
                            let index = self.declare(assertions::ACTION_LOOP, action_index_type());
                            let count = unresolved.count;
                            let action = match unresolved.outcome {
                                celox_design::AssertionOutcome::Pass => &then_body,
                                celox_design::AssertionOutcome::Fail => &else_body,
                            };
                            let finish = Stmt::Loop {
                                kind: LoopKind::For,
                                init: vec![Stmt::Local {
                                    name: index.clone(),
                                    init: Some(Expr::Literal("0".into())),
                                }],
                                condition: Some(Expr::Binary {
                                    left: Box::new(Expr::Ident(index.clone())),
                                    op: BinaryOp::Lt,
                                    right: Box::new(count),
                                }),
                                step: vec![Stmt::Assign {
                                    lhs: LValue::Ident(index.clone()),
                                    rhs: Expr::Binary {
                                        left: Box::new(Expr::Ident(index)),
                                        op: BinaryOp::Add,
                                        right: Box::new(Expr::Literal("1".into())),
                                    },
                                    nonblocking: false,
                                }],
                                body: action.iter().skip(1).cloned().collect(),
                            };
                            // Those that are disabled neither pass nor fail.
                            self.assertion_finals.push(vec![match unresolved.disabled {
                                Some(disabled) => Stmt::If {
                                    condition: disabled,
                                    then_body: Vec::new(),
                                    else_body: vec![finish],
                                },
                                None => finish,
                            }]);
                        }
                        // The wait for a tick of a clock, then in the
                        // Observed region the decisions, then the actions of
                        // the attempts that passed and failed, each once an
                        // attempt. The process repeats them.
                        debug_assert!(matches!(
                            output.last(),
                            Some(Stmt::AssertionRegion { reactive: false })
                        ));
                        let region = output.len() - 1;
                        output.splice(region..region, multiclock.wake);
                        output.extend(multiclock.observed);
                        output.push(Stmt::AssertionRegion { reactive: true });
                        let index = self.declare(assertions::ACTION_LOOP, action_index_type());
                        for (count, body) in multiclock
                            .outcomes
                            .action_loops(&index, then_body, else_body)
                        {
                            output.push(Stmt::Loop {
                                kind: LoopKind::For,
                                init: vec![Stmt::Local {
                                    name: index.clone(),
                                    init: Some(Expr::Literal("0".into())),
                                }],
                                condition: Some(Expr::Binary {
                                    left: Box::new(Expr::Ident(index.clone())),
                                    op: BinaryOp::Lt,
                                    right: Box::new(count),
                                }),
                                step: vec![Stmt::Assign {
                                    lhs: LValue::Ident(index.clone()),
                                    rhs: Expr::Binary {
                                        left: Box::new(Expr::Ident(index.clone())),
                                        op: BinaryOp::Add,
                                        right: Box::new(Expr::Literal("1".into())),
                                    },
                                    nonblocking: false,
                                }],
                                body,
                            });
                        }
                        continue;
                    }
                    if let Some(monitor) = stages {
                        // Whether assertions are on for the attempt that
                        // starts at this tick, read in the Observed region
                        // before any action (4.4.2.5, 20.11; see
                        // `sequence_stages`).
                        output.extend(monitor.start);
                        let mut decisions = Vec::new();
                        // Older attempts first; steps at one offset in their
                        // order, a `##0` sequence's calls before its action.
                        let mut ordered = monitor.stages;
                        ordered.sort_by_key(|stage| std::cmp::Reverse(stage.offset));
                        for stage in ordered {
                            // Match-item calls and the pass action share one
                            // Reactive region.
                            let mut on_match = Vec::new();
                            if !stage.calls.is_empty() || stage.last {
                                on_match.push(Stmt::AssertionRegion { reactive: true });
                            }
                            on_match.extend(stage.calls);
                            if stage.last {
                                on_match.extend(then_body.iter().skip(1).cloned());
                            }
                            // A missed antecedent step succeeds vacuously.
                            let on_miss = if stage.antecedent {
                                then_body.clone()
                            } else {
                                else_body.clone()
                            };
                            let decision = Stmt::If {
                                condition: stage.matched,
                                then_body: on_match,
                                else_body: on_miss,
                            };
                            let decision = match stage.alive {
                                Some(alive) => Stmt::If {
                                    condition: alive,
                                    then_body: vec![decision],
                                    else_body: Vec::new(),
                                },
                                None => decision,
                            };
                            // A disabled attempt neither passes nor fails.
                            decisions.push(match &monitor.disabled {
                                Some(history) => Stmt::If {
                                    condition: history.of_age(stage.offset),
                                    then_body: Vec::new(),
                                    else_body: vec![decision],
                                },
                                None => decision,
                            });
                        }
                        match (&concurrent, &monitor.disabled, &monitor.ticks) {
                            (Some(Some(disable)), Some(history), Some((_, length))) => {
                                output.extend(history.tick(disable, *length));
                                output.extend(decisions);
                            }
                            (Some(Some(disable)), _, _) => output.push(Stmt::If {
                                condition: disable.clone(),
                                then_body: Vec::new(),
                                else_body: decisions,
                            }),
                            _ => output.extend(decisions),
                        }
                        // The values later ticks read, once this tick
                        // decided its steps.
                        output.extend(monitor.updates);
                        if let Some((ticks, length)) = monitor.ticks {
                            let count = Expr::Ident(ticks.clone());
                            output.push(Stmt::If {
                                condition: Expr::Binary {
                                    left: Box::new(count.clone()),
                                    op: BinaryOp::Lt,
                                    right: Box::new(Expr::Literal(length.to_string())),
                                },
                                then_body: vec![Stmt::Assign {
                                    lhs: LValue::Ident(ticks),
                                    rhs: Expr::Binary {
                                        left: Box::new(count),
                                        op: BinaryOp::Add,
                                        right: Box::new(Expr::Literal("1".into())),
                                    },
                                    nonblocking: false,
                                }],
                                else_body: Vec::new(),
                            });
                        }
                        continue;
                    }
                    let decision = Stmt::If {
                        condition,
                        then_body,
                        else_body,
                    };
                    let decision = if let Some(Some(disable)) = concurrent {
                        Stmt::If {
                            condition: disable,
                            then_body: Vec::new(),
                            else_body: vec![decision],
                        }
                    } else {
                        decision
                    };
                    let mut attempt = prelude;
                    attempt.push(decision);
                    if controlled {
                        attempt = vec![assertion_control::checked(attempt)];
                    }
                    if procedural {
                        let pending = self.declare("pending@assertion", Type::new(TypeKind::Bit));
                        let embedded = self.embedded.as_mut().ok_or_else(disagreement)?;
                        output.push(embedded.enqueue(pending, attempt));
                    } else {
                        if let Some(calls) = &mut self.clock_assertion_calls {
                            // The complete attempt includes nested assertions.
                            calls.truncate(call_start);
                            calls.extend(final_procedures::walk_calls(attempt.iter()).calls);
                        }
                        output.extend(attempt);
                    }
                }
                Job::WaitOrderPass { id, start } => {
                    let statement = native.statement(id);
                    let StatementKind::WaitOrder { failure, .. } = &statement.kind else {
                        return Err(disagreement());
                    };
                    let passed =
                        events::call(celox_design::ProcessOp::WaitOrderSucceeded, Vec::new());
                    let body = output.split_off(start);
                    jobs.push(Job::IfFinish {
                        branches: vec![(passed, body)],
                        start,
                    });
                    if let Some(failure) = failure {
                        jobs.push(Job::Enter(*failure));
                    } else {
                        output.extend(assertion_failure(
                            "wait_order",
                            super::source_span(statement.tokens, &self.tree),
                        ));
                    }
                }
                Job::IfNext(state) => {
                    let StatementKind::Conditional {
                        branches,
                        otherwise,
                    } = &native.statement(state.id).kind
                    else {
                        return Err(disagreement());
                    };
                    let check_overlap = state
                        .qualifier
                        .is_some_and(DecisionQualifier::checks_overlap)
                        && branches.len() >= 2;
                    if state.index == branches.len() {
                        if check_overlap {
                            jobs.push(Job::UniqueIfFinish {
                                id: state.id,
                                qualifier: state.qualifier.unwrap(),
                                has_otherwise: otherwise.is_some(),
                                branches: state.branches,
                                start: output.len(),
                            });
                            if let Some(id) = otherwise {
                                jobs.push(Job::Enter(*id));
                            }
                        } else {
                            let plain_branches = state
                                .branches
                                .into_iter()
                                .map(|branch| (branch.condition, branch.body))
                                .collect();
                            let start = output.len();
                            jobs.push(Job::IfFinish {
                                branches: plain_branches,
                                start,
                            });
                            if let Some(id) = otherwise {
                                jobs.push(Job::Enter(*id));
                            } else if let Some(qualifier) = state.qualifier
                                && qualifier.checks_no_match()
                            {
                                output.push(self.decision_violation(
                                    state.id,
                                    format!(
                                        "{} if violation: no condition matched",
                                        qualifier.as_str()
                                    ),
                                ));
                            }
                        }
                    } else {
                        let branch = &branches[state.index];
                        let mut effects = match branch.predicate.items.as_slice() {
                            [item] if item.pattern.is_none() => self.effects(&[item.expression])?,
                            _ => Vec::new(),
                        };
                        let condition = self.cond_predicate(&branch.predicate)?;
                        effects.append(&mut self.pattern_prelude);
                        if check_overlap {
                            jobs.push(Job::IfBranch {
                                state,
                                effects,
                                condition,
                                start: output.len(),
                            });
                        } else {
                            // The condition of an `else if` is evaluated only
                            // when the previous ones fail: the rest of the chain
                            // becomes the else branch.
                            let state = if effects.is_empty() || state.index == 0 {
                                state
                            } else {
                                let plain_branches = state
                                    .branches
                                    .into_iter()
                                    .map(|branch| (branch.condition, branch.body))
                                    .collect();
                                jobs.push(Job::IfFinish {
                                    branches: plain_branches,
                                    start: output.len(),
                                });
                                IfState {
                                    id: state.id,
                                    index: state.index,
                                    qualifier: state.qualifier,
                                    branches: Vec::new(),
                                }
                            };
                            output.extend(effects);
                            jobs.push(Job::IfBranch {
                                state,
                                effects: Vec::new(),
                                condition,
                                start: output.len(),
                            });
                        }
                        jobs.push(Job::Enter(branch.body));
                    }
                }
                Job::IfBranch {
                    mut state,
                    effects,
                    condition,
                    start,
                } => {
                    state.branches.push(IfBranch {
                        effects,
                        condition,
                        body: output.split_off(start),
                    });
                    state.index += 1;
                    jobs.push(Job::IfNext(state));
                }
                Job::IfFinish { branches, start } => {
                    let otherwise = output.split_off(start);
                    output.extend(self.fold_conditional(branches, otherwise));
                }
                Job::UniqueIfFinish {
                    id,
                    qualifier,
                    has_otherwise,
                    branches,
                    start,
                } => {
                    let otherwise = output.split_off(start);
                    output.extend(self.finish_unique_if(
                        id,
                        qualifier,
                        has_otherwise,
                        branches,
                        otherwise,
                    ));
                }
                Job::CaseNext(state) => {
                    let StatementKind::Case { keyword, arms, .. } =
                        &native.statement(state.id).kind
                    else {
                        return Err(disagreement());
                    };
                    if state.index == arms.len() {
                        output.extend(self.finish_case(state, keyword.as_str())?);
                    } else {
                        let arm = &arms[state.index];
                        let labels = if arm.default {
                            None
                        } else if let Some(case) = &state.containers {
                            Some(self.container_case_labels(
                                case,
                                &arm.matches,
                                state.strings,
                                state.fill_width,
                            )?)
                        } else {
                            let mut labels = self.native_case_labels(
                                &arm.matches,
                                state.kind == CaseKind::Inside,
                                state.chandles,
                                state.strings,
                            )?;
                            if let Some(width) = state.fill_width {
                                for label in &mut labels {
                                    match label {
                                        CaseLabel::Value(value) => {
                                            expression_binding::size_inside_fill(value, width)
                                        }
                                        CaseLabel::Range { low, high } => {
                                            expression_binding::size_inside_fill(low, width);
                                            expression_binding::size_inside_fill(high, width);
                                        }
                                    }
                                }
                            }
                            Some(labels)
                        };
                        jobs.push(Job::CaseBranch {
                            state,
                            labels,
                            start: output.len(),
                        });
                        jobs.push(Job::Enter(arm.body));
                    }
                }
                Job::CaseBranch {
                    mut state,
                    labels,
                    start,
                } => {
                    let body = output.split_off(start);
                    if let Some(labels) = labels {
                        state.items.push(CaseItemBase { labels, body });
                    } else {
                        state.default = Some(body);
                    }
                    state.index += 1;
                    jobs.push(Job::CaseNext(state));
                }
                Job::PatternNext(state) => {
                    if let Some((saved, layout)) = &state.scrutinee {
                        let (saved, layout) = (saved.clone(), layout.clone());
                        let statement = native.statement(state.id);
                        let StatementKind::Case { keyword, arms, .. } = &statement.kind else {
                            return Err(disagreement());
                        };
                        if state.index == arms.len() {
                            let qualifier = DecisionQualifier::from_statement(statement);
                            let has_default = state.default.is_some();
                            output.extend(self.fold_pattern_arms(
                                state.id,
                                qualifier,
                                keyword.as_str(),
                                has_default,
                                state.arms,
                                state.default.unwrap_or_default(),
                            ));
                        } else {
                            let arm = &arms[state.index];
                            if arm.default {
                                let mut state = state;
                                state.index += 1;
                                state.default_done = true;
                                let body = arm.body;
                                jobs.push(Job::PatternDefault {
                                    state,
                                    start: output.len(),
                                });
                                jobs.push(Job::Enter(body));
                            } else {
                                // An item may hold several patterns: it
                                // is selected when any of them matches,
                                // with that pattern's bindings (12.6.1).
                                let mut patterns = Vec::new();
                                for case_match in &arm.matches {
                                    let celox_sv_syntax::CaseMatch::Pattern(pattern) = case_match
                                    else {
                                        return Err(unsupported("pattern-matching case item"));
                                    };
                                    patterns.push(pattern.clone());
                                }
                                if patterns.is_empty() {
                                    return Err(unsupported("pattern-matching case item"));
                                }
                                let filter_id = arm.filter;
                                let body = arm.body;
                                self.push_scope();
                                let mut condition = None;
                                let mut unconditional = false;
                                let mut bindings = Vec::new();
                                for pattern in &patterns {
                                    let compiled =
                                        self.compile_pattern(pattern, &layout, &saved, state.kind)?;
                                    let arm_bindings =
                                        self.declare_pattern_bindings(&compiled.bindings)?;
                                    if patterns.len() > 1 && !arm_bindings.is_empty() {
                                        // Only the matching alternative
                                        // binds its variables.
                                        bindings.push(Stmt::If {
                                            condition: compiled
                                                .condition
                                                .clone()
                                                .unwrap_or_else(|| Expr::Literal("1'b1".into())),
                                            then_body: arm_bindings,
                                            else_body: Vec::new(),
                                        });
                                    } else {
                                        bindings.extend(arm_bindings);
                                    }
                                    // An alternative that always matches
                                    // selects the item.
                                    match compiled.condition {
                                        None => unconditional = true,
                                        Some(right) => {
                                            condition = Some(match condition {
                                                None => right,
                                                Some(left) => Expr::Binary {
                                                    left: Box::new(left),
                                                    op: BinaryOp::LogicOr,
                                                    right: Box::new(right),
                                                },
                                            });
                                        }
                                    }
                                }
                                if unconditional {
                                    condition = None;
                                }
                                let mut filter_setup = Vec::new();
                                let filter = match filter_id {
                                    Some(filter_id) => {
                                        filter_setup.extend(self.effects(&[filter_id])?);
                                        let filter = self.native_value(filter_id)?;
                                        // A pattern predicate in the
                                        // filter runs under this arm, not
                                        // before the case.
                                        filter_setup.append(&mut self.pattern_prelude);
                                        Some(filter)
                                    }
                                    None => None,
                                };
                                jobs.push(Job::PatternBranch {
                                    state,
                                    setup: Vec::new(),
                                    condition,
                                    bindings,
                                    filter_setup,
                                    filter,
                                    start: output.len(),
                                });
                                jobs.push(Job::Enter(body));
                            }
                        }
                    } else {
                        let statement = native.statement(state.id);
                        let StatementKind::Conditional {
                            branches,
                            otherwise,
                        } = &statement.kind
                        else {
                            return Err(disagreement());
                        };
                        if state.index == branches.len() {
                            if let Some(otherwise) = otherwise
                                && !state.default_done
                            {
                                let mut state = state;
                                state.default_done = true;
                                jobs.push(Job::PatternDefault {
                                    state,
                                    start: output.len(),
                                });
                                jobs.push(Job::Enter(*otherwise));
                            } else {
                                let qualifier = DecisionQualifier::from_statement(statement);
                                let has_default = otherwise.is_some();
                                output.extend(self.fold_pattern_arms(
                                    state.id,
                                    qualifier,
                                    "if",
                                    has_default,
                                    state.arms,
                                    state.default.unwrap_or_default(),
                                ));
                            }
                        } else {
                            let branch = &branches[state.index];
                            let mut clauses = Vec::new();
                            for item in &branch.predicate.items {
                                if let Some(pattern) = &item.pattern {
                                    clauses.push(pattern_match::PredicateClause::Match(
                                        item.expression,
                                        pattern.clone(),
                                    ));
                                } else {
                                    self.predicate_clauses(item.expression, &mut clauses);
                                }
                            }
                            let body = branch.body;
                            self.push_scope();
                            let (setup, condition) = self.eval_predicate_clauses(&clauses)?;
                            jobs.push(Job::PatternBranch {
                                state,
                                setup,
                                condition,
                                bindings: Vec::new(),
                                filter_setup: Vec::new(),
                                filter: None,
                                start: output.len(),
                            });
                            jobs.push(Job::Enter(body));
                        }
                    }
                }
                Job::PatternBranch {
                    mut state,
                    setup,
                    condition,
                    bindings,
                    filter_setup,
                    filter,
                    start,
                } => {
                    let body = output.split_off(start);
                    self.pop_scope();
                    state.arms.push(PatternArm {
                        setup,
                        condition,
                        bindings,
                        filter_setup,
                        filter,
                        body,
                    });
                    state.index += 1;
                    jobs.push(Job::PatternNext(state));
                }
                Job::PatternDefault { mut state, start } => {
                    state.default = Some(output.split_off(start));
                    jobs.push(Job::PatternNext(state));
                }
                Job::RandcaseNext(state) => {
                    let StatementKind::Case { arms, .. } = &native.statement(state.id).kind else {
                        return Err(disagreement());
                    };
                    if state.index == arms.len() {
                        output.extend(self.randcase_finish(state));
                    } else {
                        let body = arms[state.index].body;
                        jobs.push(Job::RandcaseBranch {
                            state,
                            start: output.len(),
                        });
                        jobs.push(Job::Enter(body));
                    }
                }
                Job::RandcaseBranch { mut state, start } => {
                    state.items.push(output.split_off(start));
                    state.index += 1;
                    jobs.push(Job::RandcaseNext(state));
                }
                Job::Loop {
                    kind,
                    init,
                    condition,
                    mut prologue,
                    step,
                    scope,
                    start,
                } => {
                    prologue.extend(output.split_off(start));
                    let body = prologue;
                    if scope {
                        self.pop_scope();
                    }
                    output.push(Stmt::Loop {
                        kind,
                        init,
                        condition,
                        step,
                        body,
                    });
                }
                Job::DoWhile { native, start } => {
                    let mut body = output.split_off(start);
                    if let Some(prologue) = self.loop_condition(native)? {
                        // `continue` evaluates the condition too (12.8): it
                        // starts every iteration but the first.
                        let first = self.hidden(Type::new(TypeKind::Logic)).1;
                        output.push(Stmt::Assign {
                            lhs: LValue::Ident(first.clone()),
                            rhs: Expr::Literal("1'b1".into()),
                            nonblocking: false,
                        });
                        body.insert(
                            0,
                            Stmt::If {
                                condition: Expr::Ident(first.clone()),
                                then_body: vec![Stmt::Assign {
                                    lhs: LValue::Ident(first),
                                    rhs: Expr::Literal("1'b0".into()),
                                    nonblocking: false,
                                }],
                                else_body: prologue,
                            },
                        );
                        output.push(Stmt::Loop {
                            kind: LoopKind::For,
                            init: Vec::new(),
                            condition: None,
                            step: Vec::new(),
                            body,
                        });
                        continue;
                    }
                    let condition = self.native_condition(native)?;
                    output.push(Stmt::Loop {
                        kind: LoopKind::DoWhile,
                        init: Vec::new(),
                        condition: Some(condition),
                        step: Vec::new(),
                        body,
                    });
                }
                Job::Foreach { loops, start } => {
                    let body = output.split_off(start);
                    // A `break` leaves the whole foreach, not only the loop
                    // of its innermost dimension (IEEE 1800-2023 12.8).
                    let stop = (loops.len() > 1 && breaks(&body))
                        .then(|| self.declare("$celox_foreach_break", int_type()));
                    self.pop_scope();
                    output.extend(Self::fold_foreach(loops, body, stop));
                }
            }
            // A pattern predicate in a value context of the statement
            // just lowered generated statements that run before it
            // (12.6.3); leaf statements already placed their own.
            if !self.pattern_prelude.is_empty() {
                output.append(&mut self.pattern_prelude);
            }
        }
        Ok(output)
    }
    /// The header of case statement `keyword` (`case`, `casez` or `casex`)
    /// in mode `mode` (`inside` or none) on selector `value`, its label
    /// expressions `labels`: the statements evaluating the selector's
    /// effects, the kind, the selector, and whether the statement compares
    /// chandles (IEEE 1800-2023 12.5, 6.14).
    pub(super) fn case_header(
        &mut self,
        keyword: &str,
        mode: Option<&str>,
        value: celox_sv_syntax::ExprId,
        labels: &[celox_sv_syntax::ExprId],
        bounds: &[celox_sv_syntax::ExprId],
    ) -> Converted<(Vec<Stmt>, CaseKind, Expr, bool, bool)> {
        let native = self.syntax().declarations();
        for operand in std::iter::once(&value).chain(bounds) {
            expression_binding::check_chandle_array_operand(
                *operand,
                native,
                &self.tree,
                self.session,
                &self.dims,
            )?;
        }
        // A case statement compares with `===` (IEEE 1800-2023 12.5).
        let operator = match (mode, keyword) {
            (Some("inside"), _) => "inside",
            (_, "case") => "===",
            (_, keyword) => keyword,
        };
        // A set of discrete values uses equality for nonintegral
        // elements. A range or case equality cannot compare virtual
        // interfaces (11.4.13, 12.5, 25.9).
        if operator != "inside" || !bounds.is_empty() {
            for &id in std::iter::once(&value).chain(bounds) {
                virtual_interfaces::check_operator(
                    &self.tree,
                    self.session,
                    id,
                    native,
                    &self.dims,
                    operator,
                )?;
            }
        }
        // Only `case` compares chandles, with chandle or `null` items
        // (6.14); the binder rejects them elsewhere. A selector is a
        // chandle also when only a default arm compares nothing with it.
        let mut chandles = operator == "==="
            && expression_binding::native_chandle(
                &self.tree,
                value,
                native,
                &self.dims,
                self.session,
            );
        for label in labels {
            if operator == "inside" {
                virtual_interfaces::check_inside_item(
                    &self.tree,
                    self.session,
                    value,
                    *label,
                    native,
                    &self.dims,
                )?;
            } else {
                virtual_interfaces::check_operator(
                    &self.tree,
                    self.session,
                    *label,
                    native,
                    &self.dims,
                    operator,
                )?;
            }
            chandles |= expression_binding::check_chandle_equality(
                operator,
                value,
                *label,
                &self.tree,
                native,
                &self.dims,
                self.session,
            )?;
        }
        let kind = if mode == Some("inside") {
            CaseKind::Inside
        } else {
            match keyword {
                "case" => CaseKind::Exact,
                "casez" => CaseKind::Z,
                "casex" => CaseKind::X,
                _ => return Err(disagreement()),
            }
        };
        let effects = self.effects(&[value])?;
        let selector = if chandles {
            self.native_chandle_value(value)?
        } else {
            self.native_value(value)?
        };
        // When the selector or an item, a value or a bound of a range, is a
        // string, each compares as a string, an integral one with its bytes
        // (IEEE 1800-2023 12.5, 11.4.5), as `==` compares them: equal
        // strings have equal handles.
        let selector_string = !chandles && self.string_typed(value);
        let mut strings = selector_string;
        for &item in labels.iter().chain(bounds) {
            strings |= !chandles
                && if kind == CaseKind::Inside {
                    expression_binding::inside_string(
                        &self.tree,
                        self.session,
                        item,
                        native,
                        &self.dims,
                    )
                } else {
                    self.string_typed(item)
                };
        }
        let selector = if strings && !selector_string {
            expression_binding::string_call(StringOp::FromBits, vec![selector])
        } else {
            selector
        };
        Ok((effects, kind, selector, chandles, strings))
    }

    /// Whether native expression `id` has type `string`.
    fn string_typed(&mut self, id: celox_sv_syntax::ExprId) -> bool {
        let native = self.syntax().declarations();
        expression_binding::typed_string(&self.tree, self.session, id, native, &self.dims)
    }

    /// Whether native expression `id` is an unpacked array.
    fn unpacked_array_typed(&mut self, id: celox_sv_syntax::ExprId) -> bool {
        let native = self.syntax().declarations();
        expression_binding::unpacked_array(&self.tree, self.session, id, native, &self.dims)
    }

    /// Test dynamic collections by element, preserving the evaluation
    /// order of labels and arms, including scalar and range labels.
    fn container_case_labels(
        &mut self,
        case: &ContainerCase,
        labels: &[celox_sv_syntax::CaseMatch],
        strings: bool,
        fill_width: Option<usize>,
    ) -> Converted<Vec<CaseLabel<Expr>>> {
        let mut result = Vec::new();
        for label in labels {
            if let celox_sv_syntax::CaseMatch::Expression(id) = label
                && let Some(container) = case.arrays.get(id)
            {
                let array = array_reductions::SetArray {
                    container: container.clone(),
                    receiver: self.native_value(*id)?,
                    to_string: strings
                        && !expression_binding::inside_string(
                            &self.tree,
                            self.session,
                            *id,
                            self.tree.declarations(),
                            &self.dims,
                        ),
                };
                let matches = array_reductions::membership(
                    *id,
                    case.selector.clone(),
                    Vec::new(),
                    vec![array],
                    &self.tree,
                    self.session,
                    &self.dims,
                )?;
                result.push(CaseLabel::Value(matches));
                continue;
            }
            let sized = |mut value| {
                if let Some(width) = fill_width {
                    expression_binding::size_inside_fill(&mut value, width);
                }
                value
            };
            for label in
                self.native_case_labels(std::slice::from_ref(label), true, false, strings)?
            {
                let item = match label {
                    CaseLabel::Value(v) => InsideItem::Value(sized(v)),
                    CaseLabel::Range { low, high } => InsideItem::Range {
                        low: sized(low),
                        high: sized(high),
                    },
                };
                result.push(CaseLabel::Value(case.selector.compare_item(item)));
            }
        }
        Ok(result)
    }

    pub(super) fn native_case_labels(
        &mut self,
        labels: &[celox_sv_syntax::CaseMatch],
        inside: bool,
        chandles: bool,
        strings: bool,
    ) -> Result<Vec<CaseLabel<Expr>>, AnalyzerError> {
        if labels.is_empty() {
            return Err(AnalyzerError::Parse("native case arm has no labels".into()));
        }
        let mut result = Vec::new();
        for label in labels {
            let label = match label {
                celox_sv_syntax::CaseMatch::Expression(id) if self.unpacked_array_typed(*id) => {
                    if !inside {
                        return Err(unsupported("an unpacked array as a case item"));
                    }
                    let layout = expression_binding::InsideArray::of(
                        *id,
                        &self.tree,
                        self.session,
                        &self.dims,
                    )?;
                    let array = self.native_value(*id)?;
                    let convert = strings
                        && !expression_binding::inside_string(
                            &self.tree,
                            self.session,
                            *id,
                            self.tree.declarations(),
                            &self.dims,
                        );
                    result.extend(layout.elements(array)?.map(|element| {
                        CaseLabel::Value(if convert {
                            expression_binding::string_call(StringOp::FromBits, vec![element])
                        } else {
                            element
                        })
                    }));
                    continue;
                }
                celox_sv_syntax::CaseMatch::Expression(id) if chandles => {
                    self.native_chandle_value(*id).map(CaseLabel::Value)
                }
                celox_sv_syntax::CaseMatch::Expression(id) => {
                    let value = self.native_value(*id)?;
                    Ok(CaseLabel::Value(if strings && !self.string_typed(*id) {
                        expression_binding::string_call(StringOp::FromBits, vec![value])
                    } else {
                        value
                    }))
                }
                celox_sv_syntax::CaseMatch::Range { left, right } if inside => {
                    let mut bound = |id| -> Converted<Expr> {
                        if expression_binding::unbounded_endpoint(
                            id,
                            self.tree.declarations(),
                            &self.dims,
                        ) {
                            return Ok(Expr::Literal("$".into()));
                        }
                        let value = self.native_value(id)?;
                        Ok(if strings {
                            expression_binding::string_range_bound(value, !self.string_typed(id))
                        } else {
                            value
                        })
                    };
                    Ok(CaseLabel::Range {
                        low: bound(*left)?,
                        high: bound(*right)?,
                    })
                }
                _ => Err(unsupported("pattern-matching case label")),
            }?;
            result.push(label);
        }
        Ok(result)
    }
}

/// Whether `body` has a `break` of the loop that holds it, outside nested
/// loops and fork branches.
fn breaks(body: &[Stmt]) -> bool {
    body.iter().any(|stmt| match stmt {
        Stmt::Break => true,
        Stmt::If {
            then_body,
            else_body,
            ..
        } => breaks(then_body) || breaks(else_body),
        Stmt::Case { items, default, .. } => {
            items.iter().any(|item| breaks(&item.body)) || default.as_deref().is_some_and(breaks)
        }
        Stmt::WaitImplicit { reads, .. } => breaks(reads),
        // A named block is no loop: a `break` in it leaves this one.
        Stmt::Block { body, .. } => breaks(body),
        _ => false,
    })
}

/// `body` with each `break` of the loop that holds it, outside nested loops
/// and fork branches, first setting `stop`.
pub(super) fn mark_breaks(body: Vec<Stmt>, stop: &str) -> Vec<Stmt> {
    let mut marked = Vec::with_capacity(body.len());
    for stmt in body {
        match stmt {
            Stmt::Break => {
                marked.push(Stmt::Assign {
                    lhs: LValue::Ident(stop.to_owned()),
                    rhs: Expr::Literal("1".into()),
                    nonblocking: false,
                });
                marked.push(Stmt::Break);
            }
            Stmt::If {
                condition,
                then_body,
                else_body,
            } => marked.push(Stmt::If {
                condition,
                then_body: mark_breaks(then_body, stop),
                else_body: mark_breaks(else_body, stop),
            }),
            Stmt::Case {
                kind,
                selector,
                items,
                default,
            } => marked.push(Stmt::Case {
                kind,
                selector,
                items: items
                    .into_iter()
                    .map(|mut item| {
                        item.body = mark_breaks(item.body, stop);
                        item
                    })
                    .collect(),
                default: default.map(|body| mark_breaks(body, stop)),
            }),
            Stmt::WaitImplicit { reads, always_comb } => marked.push(Stmt::WaitImplicit {
                reads: mark_breaks(reads, stop),
                always_comb,
            }),
            Stmt::Block { id, body } => marked.push(Stmt::Block {
                id,
                body: mark_breaks(body, stop),
            }),
            stmt => marked.push(stmt),
        }
    }
    marked
}

/// An unsigned packed type of `width` bits, for hidden randcase values.
pub(super) fn unsigned_type(width: usize) -> Type {
    let mut ty = super::int_type();
    ty.is_signed = false;
    ty.packed_ranges = vec![PackedRange::new(
        ConstExpr::Literal((width - 1).to_string()),
        ConstExpr::Literal("0".to_string()),
    )];
    ty
}

impl BodyBuilder<'_, '_, '_> {
    /// The statements that pick a randcase branch: when the weights sum
    /// to a nonzero total, draw a number below it with the thread RNG
    /// and take the first branch whose cumulative weight exceeds it; a
    /// zero total takes no branch (IEEE 1800-2023 18.16).
    /// Evaluate weights `weight_ids` once, in order, into hidden unsigned
    /// variables at the widest weight's precision (IEEE 1800-2023 18.16,
    /// 18.17.1), `headroom` bits wider: the statements that do, the
    /// variables, and the width, at which they are summed. A weight `None`
    /// is 1. The widest weight is taken at least `minimum` wide. `what`
    /// names the construct in diagnostics.
    pub(super) fn randcase_weights(
        &mut self,
        weight_ids: &[Option<celox_sv_syntax::ExprId>],
        minimum: usize,
        headroom: usize,
        what: &str,
    ) -> Converted<(Vec<Stmt>, Vec<String>, usize)> {
        let native = self.syntax().declarations();
        let mut width = minimum;
        for weight in weight_ids.iter().flatten() {
            let ty =
                expression_types::type_of(&self.tree, self.session, *weight, native, &self.dims)?;
            let semantic_types::TyData::Packed(packed) = self.session.types.data(ty).clone() else {
                return Err(unsupported(format!("non-integral {what} weight")));
            };
            width = width.max(
                usize::try_from(packed.bits())
                    .map_err(|_| unsupported(format!("{what} weight width")))?,
            );
        }
        if width > 64 {
            return Err(unsupported(format!("{what} weights wider than 64 bits")));
        }
        let width = width + headroom;
        if width > 64 {
            return Err(unsupported(format!("{what} weight sum wider than 64 bits")));
        }
        let present = weight_ids.iter().flatten().copied().collect::<Vec<_>>();
        let mut output = self.effects(&present)?;
        let mut weights = Vec::new();
        for weight in weight_ids {
            let value = match weight {
                Some(weight) => self.native_value(*weight)?,
                None => Expr::Literal(format!("{width}'d1")),
            };
            let hidden = self.hidden(unsigned_type(width)).1;
            output.push(Stmt::Assign {
                lhs: LValue::Ident(hidden.clone()),
                rhs: Expr::Resize {
                    expr: Box::new(value),
                    width,
                    signed: false,
                },
                nonblocking: false,
            });
            weights.push(hidden);
        }
        Ok((output, weights, width))
    }

    fn randcase_finish(&mut self, state: RandcaseState) -> Vec<Stmt> {
        self.weighted_choice(state.weights, state.width, state.items)
    }

    /// One of `items` picked at random with weights `weights` of width
    /// `width` (see [`Self::randcase_weights`]), from the thread's random
    /// number generator (IEEE 1800-2023 18.14.2, 18.16): none when the
    /// weights sum to 0.
    pub(super) fn weighted_choice(
        &mut self,
        weights: Vec<String>,
        width: usize,
        items: Vec<Vec<Stmt>>,
    ) -> Vec<Stmt> {
        struct Choice {
            weights: Vec<String>,
            width: usize,
            items: Vec<Vec<Stmt>>,
        }
        let state = Choice {
            weights,
            width,
            items,
        };
        let width = state.width;
        let ty = unsigned_type(width);
        let literal = |value: u32| Expr::Literal(format!("{width}'d{value}"));
        let sum = |names: &[String]| {
            names
                .iter()
                .map(|name| Expr::Ident(name.clone()))
                .reduce(|left, right| Expr::Binary {
                    left: Box::new(left),
                    op: BinaryOp::Add,
                    right: Box::new(right),
                })
                .expect("a randcase has weights")
        };
        let total = self.hidden(ty.clone()).1;
        let pick = self.hidden(ty).1;
        let urandom = || Expr::Call {
            callee: Callee::System(SystemFunction::Urandom),
            args: Vec::new(),
            arg_order: Vec::new(),
        };
        let draw = if width <= 32 {
            Expr::Call {
                callee: Callee::System(SystemFunction::UrandomRange),
                args: vec![
                    Some(Expr::Binary {
                        left: Box::new(Expr::Ident(total.clone())),
                        op: BinaryOp::Sub,
                        right: Box::new(literal(1)),
                    }),
                    Some(literal(0)),
                ],
                arg_order: Vec::new(),
            }
        } else {
            // Two 32-bit draws make a 64-bit one; the high half of its
            // product with the total is uniform below the total, the
            // scaling `$urandom_range` itself uses.
            let widen = |expr: Expr| Expr::Resize {
                expr: Box::new(expr),
                width: 128,
                signed: false,
            };
            Expr::Resize {
                expr: Box::new(Expr::Binary {
                    left: Box::new(Expr::Binary {
                        left: Box::new(widen(Expr::Concat(vec![urandom(), urandom()]))),
                        op: BinaryOp::Mul,
                        right: Box::new(widen(Expr::Ident(total.clone()))),
                    }),
                    op: BinaryOp::Shr,
                    right: Box::new(Expr::Literal("128'd64".into())),
                }),
                width,
                signed: false,
            }
        };
        let mut chain: Vec<Stmt> = Vec::new();
        for (index, body) in state.items.into_iter().enumerate().rev() {
            chain = vec![Stmt::If {
                condition: Expr::Binary {
                    left: Box::new(Expr::Ident(pick.clone())),
                    op: BinaryOp::Lt,
                    right: Box::new(sum(&state.weights[..=index])),
                },
                then_body: body,
                else_body: chain,
            }];
        }
        let mut guarded = vec![Stmt::Assign {
            lhs: LValue::Ident(pick),
            rhs: draw,
            nonblocking: false,
        }];
        guarded.extend(chain);
        vec![
            Stmt::Assign {
                lhs: LValue::Ident(total.clone()),
                rhs: sum(&state.weights),
                nonblocking: false,
            },
            Stmt::If {
                condition: Expr::Binary {
                    left: Box::new(Expr::Ident(total)),
                    op: BinaryOp::Ne,
                    right: Box::new(literal(0)),
                },
                then_body: guarded,
                else_body: Vec::new(),
            },
        ]
    }

    /// The body of the arm that a case statement on type reference `value`
    /// selects: the first whose type matches, else the default one, along with
    /// whether multiple non-default arms matched and whether any arm (or
    /// default) handled the type (IEEE 1800-2023 6.23, 12.5.3).
    fn type_case_arm(
        &mut self,
        value: celox_sv_syntax::ExprId,
        arms: &[celox_sv_syntax::CaseArm],
        check_overlap: bool,
    ) -> Converted<(Option<StatementId>, bool, bool)> {
        let native = self.syntax().declarations();
        let mut first = None;
        let mut overlap = false;
        for arm in arms {
            if arm.default {
                continue;
            }
            let mut arm_matched = false;
            for case_match in &arm.matches {
                let celox_sv_syntax::CaseMatch::Expression(label) = case_match else {
                    return Err(unsupported("range item of a case on a type"));
                };
                if expression_binding::type_references::matching(
                    &self.tree,
                    self.session,
                    value,
                    *label,
                    native,
                    &self.dims,
                )? {
                    arm_matched = true;
                    break;
                }
            }
            if arm_matched {
                if first.is_none() {
                    first = Some(arm.body);
                    if !check_overlap {
                        break;
                    }
                } else {
                    overlap = true;
                    break;
                }
            }
        }
        let default = arms.iter().find(|arm| arm.default).map(|arm| arm.body);
        let handled = first.is_some() || default.is_some();
        Ok((first.or(default), overlap, handled))
    }

    /// The steps of `sequence` as each tick of the assertion clock decides
    /// them, in the order of their offsets (IEEE 1800-2023 16.7, 16.10,
    /// 16.12.7). Each tick starts an attempt; with fixed delays, the attempt
    /// that started `k` ticks ago reaches the step at offset `k` if every
    /// earlier step matched at its own offset. Every value is evaluated
    /// over the sampled values of the tick that decides it (16.6); a later
    /// tick reads it from a register of the monitor.
    pub(super) fn sequence_stages(
        &mut self,
        sequence: &celox_sv_syntax::Sequence,
    ) -> Converted<assertions::SequenceMonitor> {
        // Local variables bind as locals of the monitor; their reads become
        // the values their assignments sampled.
        self.push_scope();
        let mut locals = assertions::SequenceLocals::default();
        let mut local_types = HashMap::default();
        let mut registers = Vec::new();
        for local in &sequence.locals {
            let ty = type_binding::bind(local.data_type, &self.tree, self.session, &self.dims)?
                .filter(|ty| {
                    // An integral variable, which a register can keep.
                    semantic_types::of_type(
                        &mut self.session.types,
                        &self.tree.functions,
                        ty,
                        &self.dims.const_env,
                    )
                    .is_some_and(|ty| self.session.types.is_integral(ty))
                })
                .ok_or_else(|| unsupported("type of a local variable of a sequence"))?;
            for name in &local.names {
                let unique = self.declare(&normalize_identifier(&name.spelling), ty.clone());
                locals.insert(unique.clone(), Vec::new());
                local_types.insert(unique, ty.clone());
            }
        }
        // The ways the sequence matches; one is decided step by step, with
        // its local variables and match items.
        let antecedent = sequence
            .antecedent
            .as_ref()
            .map(|expr| {
                assertions::single_path(
                    expr,
                    "implication whose antecedent sequence has more than one way to match",
                )
            })
            .transpose()?
            .unwrap_or_default();
        let mut consequent = if sequence.locals.is_empty() {
            assertions::sequence_paths(&sequence.consequent)?
        } else {
            vec![assertions::single_path(
                &sequence.consequent,
                "local variable of a sequence with more than one way to match",
            )?]
        };
        if consequent.len() > 1 {
            let monitor = self.sequence_alternatives(consequent, antecedent);
            self.pop_scope();
            return monitor;
        }
        let consequent = consequent.pop().expect("a sequence has a way to match");
        let mut steps = Vec::new();
        let mut offset = 0u32;
        let mut order = 0usize;
        let parts = [(true, antecedent), (false, consequent)];
        for (antecedent, part) in parts {
            for step in part {
                offset = offset
                    .checked_add(step.delay)
                    .ok_or_else(|| unsupported("sequence longer than 2^32 ticks"))?;
                let point = assertions::SequencePoint {
                    at: offset,
                    before: order,
                };
                let condition = self.native_scalar_value(step.expression)?;
                self.concurrent_operand(&condition)?;
                let condition = self.sequence_value(&condition, point, &locals, &mut registers)?;
                let mut calls = Vec::new();
                for item in &step.items {
                    match item {
                        celox_sv_syntax::SequenceMatchItem::Assign {
                            target,
                            operator,
                            value,
                        } => {
                            let native = self.syntax().declarations();
                            let celox_sv_syntax::ExprKind::Name(name) = &native
                                .expression(expression_binding::ungroup(*target, native))
                                .kind
                            else {
                                return Err(unsupported(
                                    "match item assigning a select of a local variable",
                                ));
                            };
                            let source = normalize_identifier(&name.spelling);
                            let lvalue = LValue::Ident(source.clone());
                            let rhs = match value {
                                Some(value) => expression_binding::value(
                                    *value,
                                    native,
                                    &self.tree,
                                    self.session,
                                    &self.dims,
                                )?,
                                None => Expr::Literal("1".into()),
                            };
                            // An operator assignment, increment or decrement
                            // reads the local's previous value.
                            let value = match operator.as_str() {
                                "=" => rhs,
                                "++" | "--" => statements::assignment_op_expr(
                                    &self.tree,
                                    self.session,
                                    &lvalue,
                                    if operator == "++" { "+=" } else { "-=" },
                                    rhs,
                                    &self.dims,
                                )?,
                                _ => statements::assignment_op_expr(
                                    &self.tree,
                                    self.session,
                                    &lvalue,
                                    operator,
                                    rhs,
                                    &self.dims,
                                )?,
                            };
                            // The value converts to the local's type as an
                            // assignment's does (10.7).
                            let mut value = coerce_procedural_assignment_rhs(
                                &self.tree, value, &lvalue, &self.dims,
                            );
                            self.rename_expr(&mut value);
                            self.concurrent_operand(&value)?;
                            let mut target = Expr::Ident(source);
                            self.rename_expr(&mut target);
                            let Expr::Ident(unique) = target else {
                                return Err(unsupported("match item target"));
                            };
                            if !locals.contains_key(&unique) {
                                return Err(unsupported(
                                    "match item assigning a variable that is no local variable of the sequence",
                                ));
                            }
                            // The value is that of the tick of its step, over
                            // its sampled values (16.10).
                            let here = assertions::SequencePoint {
                                at: offset,
                                before: order,
                            };
                            let value =
                                self.sequence_value(&value, here, &locals, &mut registers)?;
                            registers.push(assertions::SequenceRegister {
                                now: assertions::sampled(value.clone()),
                                ty: local_types[&unique].clone(),
                                chain: Default::default(),
                            });
                            let register = registers.len() - 1;
                            locals.get_mut(&unique).expect("a local variable").push(
                                assertions::SequenceAssignment {
                                    order,
                                    offset,
                                    value,
                                    register,
                                },
                            );
                            order += 1;
                        }
                        celox_sv_syntax::SequenceMatchItem::Call(call) => {
                            // An argument passed by value takes the sampled
                            // value, and one reading a local variable the
                            // value its assignment sampled (16.11).
                            let here = assertions::SequencePoint {
                                at: offset,
                                before: order,
                            };
                            for mut statement in self.subroutine_call_statement(*call, true)? {
                                // The handle of a covergroup would be
                                // sampled as the arguments are, which a
                                // handle cannot be (19.8.1).
                                if matches!(&statement, Stmt::Call { name, .. }
                                    if covergroups::is_sampler(name))
                                {
                                    return Err(unsupported(
                                        "covergroup sample call in a sequence match item (IEEE 1800-2023 19.8.1)",
                                    ));
                                }
                                self.sample_call_arguments(
                                    &mut statement,
                                    here,
                                    &locals,
                                    &mut registers,
                                )?;
                                calls.push(statement);
                            }
                        }
                    }
                }
                steps.push((antecedent, point, condition, calls));
            }
        }
        let length = offset;
        let ticks = (length > 0).then(|| {
            self.declare(
                "ticks@sequence",
                classes::unsigned_type(length.ilog2() as usize + 1),
            )
        });
        // Each step's match at this tick, kept for the later steps of the
        // attempt.
        let mut bit = Type::new(TypeKind::Bit);
        bit.is_signed = false;
        let mut matches = Vec::with_capacity(steps.len());
        for (_, _, condition, _) in &steps {
            let matched = procedural_truth_condition(assertions::sampled(condition.clone()));
            registers.push(assertions::SequenceRegister {
                now: matched.clone(),
                ty: bit.clone(),
                chain: Default::default(),
            });
            matches.push((matched, registers.len() - 1));
        }
        // Whether assertions were on at the tick an attempt started, read
        // once in the Observed region before any action of the tick runs
        // (4.4.2.5): no new attempt starts while they are off, and one that
        // started before `$assertoff` goes on with its pass or fail action
        // (20.11), even when an action of this tick calls `$assertoff`.
        let mut start = Vec::new();
        let started = if self.controls_assertions() {
            let on = self.declare("on@sequence", bit.clone());
            start.push(Stmt::Assign {
                lhs: LValue::Ident(on.clone()),
                rhs: assertion_control::on(),
                nonblocking: false,
            });
            registers.push(assertions::SequenceRegister {
                now: Expr::Ident(on),
                ty: bit.clone(),
                chain: Default::default(),
            });
            Some(registers.len() - 1)
        } else {
            None
        };
        let count = steps.len();
        let mut stages = Vec::with_capacity(count);
        for (index, (antecedent, point, _, calls)) in steps.iter().enumerate() {
            // The attempt that started `point.at` ticks ago exists.
            let mut alive = ticks
                .as_ref()
                .filter(|_| point.at > 0)
                .map(|ticks| Expr::Binary {
                    left: Box::new(Expr::Ident(ticks.clone())),
                    op: BinaryOp::Ge,
                    right: Box::new(Expr::Literal(point.at.to_string())),
                });
            for (earlier, (matched, register)) in steps[..index].iter().zip(&matches) {
                let ago = point.at - earlier.1.at;
                let matched = if ago == 0 {
                    matched.clone()
                } else {
                    Expr::Ident(self.sequence_register(&mut registers, *register, ago))
                };
                alive = Some(match alive {
                    None => matched,
                    Some(previous) => Expr::Binary {
                        left: Box::new(previous),
                        op: BinaryOp::LogicAnd,
                        right: Box::new(matched),
                    },
                });
            }
            if let Some(started) = started {
                let on = if point.at == 0 {
                    registers[started].now.clone()
                } else {
                    Expr::Ident(self.sequence_register(&mut registers, started, point.at))
                };
                alive = Some(match alive {
                    None => on,
                    Some(previous) => Expr::Binary {
                        left: Box::new(previous),
                        op: BinaryOp::LogicAnd,
                        right: Box::new(on),
                    },
                });
            }
            stages.push(assertions::SequenceStage {
                alive,
                matched: matches[index].0.clone(),
                antecedent: *antecedent,
                last: index + 1 == count,
                calls: calls.clone(),
                offset: point.at,
            });
        }
        let updates = self.register_updates(registers)?;
        self.pop_scope();
        Ok(assertions::SequenceMonitor {
            stages,
            ticks: ticks.map(|ticks| (ticks, length)),
            updates,
            start,
            disabled: None,
            multiclock: None,
            unresolved: None,
        })
    }

    /// The record of disable condition `disable` of a concurrent assertion
    /// over a sequence `length` ticks long (see
    /// [`assertions::DisableHistory`]), and the process that records the
    /// condition between the ticks: it wakes on each change of the
    /// condition, current values rather than sampled ones (16.12).
    pub(super) fn disable_history(
        &mut self,
        disable: &Expr,
        length: u32,
    ) -> assertions::DisableHistory {
        let max_count = u64::from(length) + 1;
        let mut ty = vector_type(max_count.ilog2() as usize + 1, false);
        ty.kind = TypeKind::Bit;
        let enabled_ticks = self.declare("enabled_ticks@sequence", ty);
        let seen = self.declare("seen@sequence", Type::new(TypeKind::Bit));
        // A disable condition that calls `$test$plusargs` or a helper function
        // (which may query plusargs) cannot be lowered as a combinational
        // `$event[k]` expression when it also depends on module variables.
        // Watch the variables it reads instead and re-evaluate in the watcher
        // process.
        let mut has_call = false;
        const_functions::visit_expr_calls(disable, &mut |callee, _| {
            has_call |= matches!(
                callee,
                Callee::Subroutine(_) | Callee::System(SystemFunction::TestPlusargs)
            );
        });
        let wait = if has_call {
            Stmt::WaitImplicit {
                reads: vec![Stmt::Eval(disable.clone())],
                always_comb: true,
            }
        } else {
            Stmt::WaitEvent(vec![crate::procedural::EventItemBase {
                edge: crate::procedural::EventEdge::Any,
                expr: disable.clone(),
                iff: None,
            }])
        };
        self.disable_watchers.push(vec![Stmt::Loop {
            kind: crate::procedural::LoopKind::Forever,
            init: Vec::new(),
            condition: None,
            step: Vec::new(),
            body: vec![
                Stmt::If {
                    condition: disable.clone(),
                    then_body: vec![Stmt::Assign {
                        lhs: LValue::Ident(seen.clone()),
                        rhs: Expr::Literal("1'b1".into()),
                        nonblocking: false,
                    }],
                    else_body: Vec::new(),
                },
                wait,
            ],
        }]);
        assertions::DisableHistory {
            enabled_ticks,
            seen,
        }
    }

    /// Rewrite the arguments of match-item call `statement` at `here`. An
    /// argument passed by value, to an `input` formal or a system task
    /// argument the task does not write, is evaluated over sampled values;
    /// any argument reading a local variable takes the value its assignment
    /// sampled (16.11).
    fn sample_call_arguments(
        &mut self,
        statement: &mut Stmt,
        here: assertions::SequencePoint,
        locals: &assertions::SequenceLocals,
        registers: &mut [assertions::SequenceRegister],
    ) -> Converted<()> {
        let all_directions = self.state.subroutine_directions;
        let mut sampled = |expr: &mut Expr, argument: Argument| -> Converted<()> {
            // A written or referenced argument needs the storage of what it
            // names, which a local's kept value is not.
            if argument == Argument::Storage
                && locals.keys().any(|local| {
                    let mut reads = false;
                    rename_expr_idents(&mut expr.clone(), &mut |name| {
                        reads |= name == local;
                        None
                    });
                    reads
                })
            {
                return Err(unsupported(
                    "local variable of a sequence passed to an output, inout or ref argument",
                ));
            }
            let by_value = argument == Argument::Value;
            let value = self.sequence_value(expr, here, locals, registers)?;
            *expr = if by_value {
                // A value read over sampled values, as an operand is, with
                // the same restrictions on the functions it calls (16.6).
                self.concurrent_operand(&value)?;
                assertions::sampled(value)
            } else {
                value
            };
            Ok(())
        };
        match statement {
            Stmt::SystemTask { task, args, .. } => {
                let task = *task;
                for (position, arg) in args.iter_mut().enumerate() {
                    if let crate::procedural::SystemTaskArg::Expr(expr) = arg {
                        // A task's destination, as `$readmemh`'s memory, is
                        // written, not read (21.4).
                        sampled(
                            expr,
                            if task.writes_argument(position) {
                                Argument::Storage
                            } else {
                                Argument::Value
                            },
                        )?;
                    }
                }
            }
            Stmt::Call { name, args, .. } => {
                let directions = all_directions.get(name.as_str());
                for (index, arg) in args.iter_mut().enumerate() {
                    if let Some(expr) = arg {
                        let argument = match directions.and_then(|directions| directions.get(index))
                        {
                            Some(crate::procedural::ParamDirection::Input) => Argument::Value,
                            Some(direction)
                                if direction.is_written() || direction.is_reference() =>
                            {
                                Argument::Storage
                            }
                            _ => Argument::Other,
                        };
                        sampled(expr, argument)?;
                    }
                }
            }
            _ => {
                let mut error = None;
                statement.visit_mut(
                    &mut |expr| {
                        if let Err(failure) = sampled(expr, Argument::Other) {
                            error = error.take().or(Some(failure));
                        }
                    },
                    &mut |_| {},
                    &mut |_| {},
                );
                if let Some(error) = error {
                    return Err(error);
                }
            }
        }
        Ok(())
    }
}

impl BodyBuilder<'_, '_, '_> {
    /// The attempt of `expect (property)` (IEEE 1800-2023 16.17): a
    /// Boolean property, an implication or a sequence of steps a fixed
    /// number of ticks apart, with an explicit clock, without `disable iff`,
    /// local variables or match items.
    fn expect_attempt(
        &mut self,
        property: &celox_sv_syntax::PropertySpec,
    ) -> Converted<ExpectAttempt> {
        if property.until.is_some() {
            return Err(unsupported("until property in an expect statement"));
        }
        // A named sequence or property of the module stands for its body
        // (16.8, 16.12), unless the expect's scope declares the name too.
        let named = |this: &Self, id: Option<celox_sv_syntax::ExprId>| {
            id.and_then(|id| {
                this.assertion_declaration(id)
                    .map(|declaration| declaration.body)
            })
        };
        let resolved;
        let mut declared = false;
        let mut body_clock = false;
        let property = match named(self, Some(property.condition)) {
            Some(body)
                if property.sequence.is_none()
                    && property.antecedent.is_none()
                    && property.equivalent.is_none() =>
            {
                if [body.antecedent, Some(body.condition), body.equivalent]
                    .into_iter()
                    .any(|id| named(self, id).is_some())
                    || property.disable.is_some() && body.disable.is_some()
                {
                    return Err(unsupported(
                        "instance in the body of a named sequence or property in an expect statement",
                    ));
                }
                declared = true;
                body_clock = body.clock.is_some();
                resolved = celox_sv_syntax::PropertySpec {
                    clock: body.clock.or(property.clock),
                    disable: body.disable.or(property.disable),
                    negations: body.negations + property.negations,
                    ..body
                };
                &resolved
            }
            Some(_) => {
                return Err(unsupported(
                    "named sequence or property as an operand in an expect statement",
                ));
            }
            None => {
                if [property.antecedent, property.equivalent]
                    .into_iter()
                    .any(|id| named(self, id).is_some())
                {
                    return Err(unsupported(
                        "named sequence or property as an operand in an expect statement",
                    ));
                }
                property
            }
        };
        if property.until.is_some() {
            return Err(unsupported("until property in an expect statement"));
        }
        let clock = property
            .clock
            .ok_or_else(|| unsupported("expect statement without a clocking event"))?;
        if property.disable.is_some() {
            return Err(unsupported("disable iff in an expect statement"));
        }
        // The body of a named sequence or property binds in its
        // declaration's scope, the expect's own clock in the expect's.
        let steps = if declared {
            self.in_declaration_scope(|this| this.expect_steps(property))?
        } else {
            self.expect_steps(property)?
        };
        let clock = if declared && body_clock {
            self.in_declaration_scope(|this| this.native_timing_control(clock))?
        } else {
            self.native_timing_control(clock)?
        };
        Ok(ExpectAttempt {
            clock,
            steps,
            negated: !property.negations.is_multiple_of(2),
        })
    }

    /// The steps of `property` by offset, each with whether it matches,
    /// sampled, and whether it is an antecedent step (see
    /// [`ExpectAttempt::steps`]).
    pub(super) fn expect_steps(
        &mut self,
        property: &celox_sv_syntax::PropertySpec,
    ) -> Converted<Vec<(u32, Expr, bool)>> {
        let mut steps = Vec::new();
        let mut step = |this: &mut Self, offset: u32, id, antecedent| -> Converted<()> {
            let value = this.native_scalar_value(id)?;
            this.concurrent_operand(&value)?;
            steps.push((
                offset,
                procedural_truth_condition(assertions::sampled(value)),
                antecedent,
            ));
            Ok(())
        };
        match property.sequence {
            None => {
                if let Some(antecedent) = property.antecedent {
                    step(self, 0, antecedent, true)?;
                }
                match property.equivalent {
                    // `p iff q` holds when both are true or both false
                    // (16.12.8).
                    Some(equivalent) => {
                        let left = self.native_scalar_value(property.condition)?;
                        self.concurrent_operand(&left)?;
                        let right = self.native_scalar_value(equivalent)?;
                        self.concurrent_operand(&right)?;
                        steps.push((
                            0,
                            Expr::Binary {
                                left: Box::new(procedural_truth_condition(assertions::sampled(
                                    left,
                                ))),
                                op: BinaryOp::Eq,
                                right: Box::new(procedural_truth_condition(assertions::sampled(
                                    right,
                                ))),
                            },
                            false,
                        ));
                    }
                    None => step(self, 0, property.condition, false)?,
                }
            }
            Some(id) => {
                let sequence = self.bind_sequence(id)?;
                if !sequence.locals.is_empty() {
                    return Err(unsupported(
                        "local variable of a sequence in an expect statement",
                    ));
                }
                // One way to match, decided step by step.
                let single = |expr: &celox_sv_syntax::SequenceExpr| {
                    assertions::single_path(
                        expr,
                        "sequence with more than one way to match in an expect statement",
                    )
                };
                let antecedent = sequence.antecedent.as_ref().map(single).transpose()?;
                let consequent = single(&sequence.consequent)?;
                let mut offset = 0u32;
                let parts = [(true, antecedent.unwrap_or_default()), (false, consequent)];
                for (antecedent, part) in parts {
                    for native in part {
                        if !native.items.is_empty() {
                            return Err(unsupported("match item in an expect statement"));
                        }
                        offset = offset.checked_add(native.delay).ok_or_else(|| {
                            unsupported("sequence delay overflows its representation")
                        })?;
                        step(self, offset, native.expression, antecedent)?;
                    }
                }
            }
        }
        Ok(steps)
    }

    /// The body of the named sequence or property of the module that
    /// expression `id`, a bare name, instantiates, if no local or formal of
    /// the current scope has the name.
    pub(super) fn assertion_declaration(
        &self,
        id: celox_sv_syntax::ExprId,
    ) -> Option<&celox_sv_syntax::AssertionDeclaration> {
        let native = self.syntax().declarations();
        let id = expression_binding::ungroup(id, native);
        let celox_sv_syntax::ExprKind::Name(name) = &native.expression(id).kind else {
            return None;
        };
        let name = name.value();
        let shadowed = self
            .names
            .scopes
            .iter()
            .any(|scope| scope.entries.iter().any(|entry| entry.source == name));
        if shadowed {
            return None;
        }
        let unit = self.tree.root_unit().ok()?.tokens;
        native.assertion_declarations.iter().find(|declaration| {
            declaration.name.value() == name
                && unit.start <= declaration.tokens.start
                && declaration.tokens.end <= unit.end
        })
    }

    /// The statements of an `expect`: the process waits for each tick of
    /// the attempt in turn and decides that tick's steps on their sampled
    /// values in the Observed region, until one misses or the last matches.
    /// It then runs `then_body` or `else_body` in the Reactive region and
    /// goes on (IEEE 1800-2023 16.17).
    fn expect_statements(
        &mut self,
        attempt: ExpectAttempt,
        mut then_body: Vec<Stmt>,
        mut else_body: Vec<Stmt>,
    ) -> Vec<Stmt> {
        if attempt.negated {
            std::mem::swap(&mut then_body, &mut else_body);
        }
        let alive = self.declare("$expect_alive", super::int_type());
        let passed = self.declare("$expect_passed", super::int_type());
        let assign = |name: &str, value: &str| Stmt::Assign {
            lhs: LValue::Ident(name.to_owned()),
            rhs: Expr::Literal(value.into()),
            nonblocking: false,
        };
        let is_alive = || Expr::Ident(alive.clone());
        let mut output = vec![assign(&alive, "1"), assign(&passed, "1")];
        let mut steps = attempt.steps.into_iter().peekable();
        let mut previous = None;
        while let Some(&(tick, ..)) = steps.peek() {
            // Await the intervening edges with one runtime loop. Evaluate each
            // group of Boolean steps in Observed on its own edge.
            let gap = previous.map_or(u64::from(tick) + 1, |last: u32| u64::from(tick - last));
            previous = Some(tick);
            let wait = if gap == 1 {
                attempt.clock.clone()
            } else {
                Stmt::Loop {
                    kind: LoopKind::Repeat(Expr::Literal(format!("{}'d{gap}", gap.ilog2() + 1))),
                    init: vec![],
                    condition: None,
                    step: vec![],
                    body: vec![attempt.clock.clone()],
                }
            };
            let mut body = vec![wait, Stmt::AssertionRegion { reactive: false }];
            while let Some((_, matched, antecedent)) = steps.next_if(|(offset, ..)| *offset == tick)
            {
                // A missed antecedent step succeeds vacuously (16.12.7).
                body.push(Stmt::If {
                    condition: is_alive(),
                    then_body: vec![Stmt::If {
                        condition: matched,
                        then_body: Vec::new(),
                        else_body: vec![
                            assign(&alive, "0"),
                            assign(&passed, if antecedent { "1" } else { "0" }),
                        ],
                    }],
                    else_body: Vec::new(),
                });
            }
            output.push(Stmt::If {
                condition: is_alive(),
                then_body: body,
                else_body: Vec::new(),
            });
        }
        output.push(Stmt::AssertionRegion { reactive: true });
        output.push(Stmt::If {
            condition: Expr::Ident(passed),
            then_body,
            else_body,
        });
        output
    }
}

/// How a match-item call passes an argument (16.11).
#[derive(Clone, Copy, PartialEq, Eq)]
enum Argument {
    /// By value: evaluated over sampled values.
    Value,
    /// To a formal or task argument that writes or refers to it.
    Storage,
    Other,
}

impl BodyBuilder<'_, '_, '_> {
    fn named_block(
        &mut self,
        label: &celox_sv_syntax::Name,
        declaration: usize,
        start: usize,
        parallel: bool,
    ) -> Job {
        let id = self.block_id(declaration);
        self.named_blocks
            .push((instances::normalize_identifier(&label.spelling), id, false));
        Job::BlockEnd {
            id,
            start,
            parallel,
        }
    }

    /// Enter the named block or fork `label`, which `%m` in it names
    /// (IEEE 1800-2023 21.2.1.5), and the job that leaves it.
    fn enter_scope_name(&mut self, label: &celox_sv_syntax::Name) -> Job {
        let previous = self.dims.scope_name.clone();
        self.dims.scope_name = Some(std::sync::Arc::new(expression_binding::ScopeName::nested(
            previous.as_deref(),
            &generate::scope_component(&instances::normalize_identifier(&label.spelling)),
        )));
        Job::EndScopeName(previous)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn procedural_jobs_fit_in_one_statement() {
        let bytes = size_of::<Job>();
        assert!(
            bytes <= size_of::<Stmt>(),
            "continuation job occupies {bytes} bytes"
        );
    }

    #[test]
    fn native_scope_jobs_restore_bindings_after_a_typed_leaf_error() {
        let session = &mut Session::default();
        let tree=crate::source_tree::parse_source("module M;initial begin automatic int outer_value=1;begin automatic int inner_value=2;disable target.inner;end end endmodule",std::path::Path::new("scope-error.sv")).unwrap();
        let tree = AnalysisContext::unspecialized(&tree);
        let mut locals = Vec::new();
        let mut counter = 0;
        let params = HashMap::default();
        let directions = HashMap::default();
        let mut state = BodyState {
            locals: &mut locals,
            counter: &mut counter,
            subroutine_params: &params,
            subroutine_directions: &directions,
            automatic: false,
            statics: Vec::new(),
            const_locals: Vec::new(),
            explicit_statics: HashSet::default(),
            subroutine_statics: HashMap::default(),
            static_initializers: Vec::new(),
            constant_evaluation: false,
            assertion_callees: Vec::new(),
            disables: Default::default(),
        };
        let mut builder = BodyBuilder::new(
            &tree,
            session,
            &PackedDimensions::default(),
            &mut state,
            system_functions::Body::Initial,
        );
        let id = tree.declarations().procedures[0].body;
        let error = builder
            .native_body(
                &[id],
                &tree.declarations().procedures[0].authored_statements,
            )
            .unwrap_err();
        assert!(error.to_string().contains("disable statement"), "{error}");
        assert_eq!(builder.names.scopes.len(), 1);
        for name in ["outer_value", "inner_value"] {
            assert!(builder.names.lookup(name).is_none());
            assert!(builder.dims.get(name).is_none());
            assert!(!builder.names.local_constants.contains_key(name));
        }
    }
}
