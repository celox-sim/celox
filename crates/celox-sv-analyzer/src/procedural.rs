//! Procedural statements shared by the analyzer AST and IR.
//!
//! `always`, `initial`, and subroutine bodies keep their statement structure
//! (IEEE 1800-2023 clause 12) instead of being flattened into guarded
//! assignments, so loops, jumps, subroutine calls, and system tasks reach the
//! simulator lowering with their sequential semantics intact. The types are
//! generic over the expression and lvalue representation so the AST and the IR
//! share one definition.

use crate::system_functions::SystemTask;

/// Where a construct is written: its file and byte range in the source text
/// before preprocessing.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct SourceSpan {
    pub path: std::path::PathBuf,
    pub start: usize,
    pub end: usize,
    /// The file and one-based line of the start as `__FILE__` and
    /// `__LINE__` give them, after `` `line `` directives (IEEE 1800-2023
    /// 22.12, 22.13).
    pub logical_path: std::path::PathBuf,
    pub line: usize,
}

/// Where a process is written, for diagnostics about the process as a
/// whole.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ProcessSite {
    /// The construct the process comes from: `initial`, `always`,
    /// `always_ff`, `declaration initializer`, or another a process of the
    /// analysis is made for, such as `covergroup sampling`.
    pub construct: &'static str,
    pub path: std::path::PathBuf,
    /// One-based physical line.
    pub line: usize,
    /// One-based byte column.
    pub column: usize,
}

impl std::fmt::Display for ProcessSite {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}:{}:{}", self.path.display(), self.line, self.column)
    }
}

/// One procedural statement.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StmtBase<E, L> {
    /// `lhs = rhs` (`nonblocking == false`) or `lhs <= rhs`.
    Assign {
        lhs: L,
        rhs: E,
        nonblocking: bool,
    },
    /// An assignment to a concatenation, `{a, b} = rhs`. The parts are listed
    /// from the most significant to the least significant.
    AssignConcat {
        parts: Vec<L>,
        rhs: E,
        nonblocking: bool,
    },
    /// `assign lhs = rhs;` in a procedure: the procedural continuous
    /// assignment of a variable (IEEE 1800-2023 10.6.1). The analyzer lowers
    /// it with the module's other writes of the variable
    /// (`ast::procedural_assigns`), so it does not reach the IR.
    ProceduralAssign {
        lhs: L,
        rhs: E,
    },
    /// `deassign lhs;` (10.6.1), lowered with [`StmtBase::ProceduralAssign`].
    Deassign {
        lhs: L,
    },
    /// `force lhs = rhs;` in a procedure (IEEE 1800-2023 10.6.2). The
    /// analyzer lowers it to writes of the target's force controls and a
    /// [`StmtBase::ForceStore`] (`ast::procedural_forces`), so it does not
    /// reach the IR.
    Force {
        lhs: L,
        rhs: E,
        site: Option<SourceSpan>,
    },
    /// `release lhs;` (10.6.2), lowered with [`StmtBase::Force`].
    Release {
        lhs: L,
        site: Option<SourceSpan>,
    },
    /// The store of a forced value into the target of a `force`: the
    /// target takes the value at once (10.6.2), and the store is no
    /// procedural assignment or driver of the target.
    ForceStore {
        lhs: L,
        rhs: E,
    },
    /// A nonblocking assignment scheduled by an intra-assignment delay.
    /// The control describes the delay; it does not suspend the caller.
    /// A synchronous drive updates a clocking block output in the Re-NBA
    /// region of its time slot (IEEE 1800-2023 14.16).
    DelayedNonblocking {
        control: Box<StmtBase<E, L>>,
        assignment: Box<StmtBase<E, L>>,
        drive: Option<celox_design::ClockingDrive>,
    },
    If {
        condition: E,
        then_body: Vec<StmtBase<E, L>>,
        else_body: Vec<StmtBase<E, L>>,
    },
    Case {
        kind: CaseKind,
        selector: E,
        items: Vec<CaseItemBase<E, L>>,
        default: Option<Vec<StmtBase<E, L>>>,
    },
    /// Every loop form. `for` keeps its initialization and step statements;
    /// `while`, `do`-`while`, `repeat`, and `forever` have empty ones.
    Loop {
        kind: LoopKind<E>,
        init: Vec<StmtBase<E, L>>,
        condition: Option<E>,
        step: Vec<StmtBase<E, L>>,
        body: Vec<StmtBase<E, L>>,
    },
    /// Concurrent child processes (IEEE 1800-2023 9.3.2).
    Fork {
        join: celox_design::ForkJoin,
        /// A `join_none` fork the analysis makes, whose child is a process
        /// of the analysis rather than of the source: it draws no seed from
        /// the random number generator of the forking process, which keeps
        /// the random values of that process those of the source (18.14.1),
        /// and it is no child of that process, which `wait fork`, `disable
        /// fork` and `kill()` of it do not see (9.6.1, 9.6.3, 9.7). Only
        /// the sampler of a covergroup instance that a procedure constructs
        /// is one (19.3). Always false for a fork of the source.
        unseeded: bool,
        branches: Vec<Vec<StmtBase<E, L>>>,
    },
    Break,
    Continue,
    Return(Option<E>),
    /// A user subroutine call statement. A function's result is discarded.
    /// Arguments are positional; `None` is an omitted argument.
    Call {
        name: String,
        args: Vec<Option<E>>,
        arg_order: Vec<usize>,
    },
    /// A system function called as a statement, such as `$countones(a);`:
    /// the expression is evaluated like any other operand and its value is
    /// discarded.
    Eval(E),
    /// A system task call statement such as `$display`. `site` is the call,
    /// unless the analyzer created the statement.
    SystemTask {
        task: SystemTask,
        args: Vec<SystemTaskArg<E>>,
        site: Option<SourceSpan>,
        /// For a severity task in an action block of an assertion, that
        /// assertion (IEEE 1800-2023 16.3, 20.10).
        assertion: Option<celox_design::AssertionSite>,
        /// The instance whose scope `%m` names, when the statement is in a
        /// copy of a subroutine of another instance (see
        /// [`celox_design::SiteHome`]).
        home: Option<celox_design::SiteHome>,
    },
    /// The declaration point of a local variable: it is (re)initialized here,
    /// to `init` or to the default value of its type.
    Local {
        name: String,
        init: Option<E>,
    },
    /// `#amount`: suspend the process for `amount` time units (IEEE
    /// 1800-2023 9.4.1).
    Delay {
        amount: E,
        /// Global-precision ticks in one time unit of the declaring scope.
        ticks_per_unit: u64,
        /// Global-precision ticks in one time precision step of the
        /// declaring scope, to which a real amount is rounded (3.14.1).
        ticks_per_precision: u64,
        /// Precision steps of the declaring scope in one global-precision
        /// tick: more than one for a scope whose precision is finer than the
        /// global precision, whose rounded amount is rounded again to whole
        /// ticks.
        precision_steps_per_tick: u64,
    },
    /// `@(items)`: suspend the process until one of the events occurs
    /// (9.4.2).
    WaitEvent(Vec<EventItemBase<E>>),
    /// `@*` (9.4.2.2): suspend the process until a variable that the
    /// statements read changes. They are the statements the control covers,
    /// branches that constant folding removed included, and only describe
    /// the reads: they do not execute here, and [`StmtBase::walk`] does not
    /// visit them.
    WaitImplicit {
        reads: Vec<StmtBase<E, L>>,
        /// Apply the function-body and written-expression rules of 9.2.2.2.1.
        always_comb: bool,
    },
    WaitFork,
    DisableFork,
    /// A named block that a `disable` in its body can leave (IEEE
    /// 1800-2023 9.6.2). Only blocks a `disable` names are kept; other
    /// blocks are flattened into their enclosing statement list. `id`
    /// names the declaration among those of every scope a module lowers
    /// (see `BodyBuilder::block_id`).
    Block {
        id: u64,
        body: Vec<StmtBase<E, L>>,
    },
    /// `disable block`: leave the enclosing named block `id`, ending its
    /// execution in this process (9.6.2).
    DisableBlock(u64),
    /// An internal scheduling boundary in the current Active region (4.7).
    DeferActive,
    /// Internal region boundary of a concurrent assertion monitor.
    AssertionRegion {
        reactive: bool,
    },
    /// `wait (condition)`: suspend the process until the condition is true
    /// (9.4.3).
    Wait(E),
    /// Statements scheduled to execute in the Postponed region of the current
    /// time slot (IEEE 1800-2023 4.4, 19.7.1 `type_option.strobe`).
    Postponed(Vec<StmtBase<E, L>>),
}

/// One item of an event control, `[edge] expr [iff condition]`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EventItemBase<E> {
    pub edge: EventEdge,
    pub expr: E,
    /// The `iff` condition: an occurrence of `expr` is an event only if it
    /// holds when the occurrence happens (9.4.2.3).
    pub iff: Option<E>,
}

/// Which transitions of an event expression are events (IEEE 1800-2023
/// 9.4.2, Table 9-2).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EventEdge {
    /// Any change of the value.
    Any,
    /// `posedge`: the least significant bit rises.
    Pos,
    /// `negedge`: the least significant bit falls.
    Neg,
    /// `edge`: the least significant bit rises or falls.
    Both,
}

/// How a case statement compares its selector with the item labels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CaseKind {
    /// `case`: case equality (`===`).
    Exact,
    /// `casez`: `z` and `?` bits are wildcards.
    Z,
    /// `casex`: `x`, `z`, and `?` bits are wildcards.
    X,
    /// `case ... inside`: the `inside` operator.
    Inside,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CaseItemBase<E, L> {
    pub labels: Vec<CaseLabel<E>>,
    pub body: Vec<StmtBase<E, L>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CaseLabel<E> {
    Value(E),
    /// An inclusive `[low:high]` range of a `case ... inside` item.
    Range {
        low: E,
        high: E,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LoopKind<E> {
    For,
    While,
    DoWhile,
    Repeat(E),
    Forever,
    /// A `forever` loop that holds an event control through virtual
    /// interfaces, run once (its body ends in a break): the reads of an
    /// enclosing `@*` leave its reads out, which are its timing (IEEE
    /// 1800-2023 9.4.2.2). It runs as `Forever`.
    EventBlock,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SystemTaskArg<E> {
    Expr(E),
    /// A string literal, without its quotes and with escapes left as written.
    Str(String),
    /// An omitted argument, as in `$display(a,,b)`.
    Empty,
}

/// How a subroutine argument is passed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ParamDirection {
    Input,
    Output,
    Inout,
    /// `ref`: the formal names the actual itself (IEEE 1800-2023 13.5.2).
    Ref,
    /// `const ref`: a reference the subroutine only reads.
    ConstRef,
}

impl ParamDirection {
    /// The direction a formal declares with `direction`, `const` (only
    /// meaningful with `ref`) and `static` (`ref static`).
    pub fn declared(direction: celox_sv_syntax::Direction, constant: bool) -> Self {
        match direction {
            celox_sv_syntax::Direction::Input => ParamDirection::Input,
            celox_sv_syntax::Direction::Output => ParamDirection::Output,
            celox_sv_syntax::Direction::Inout => ParamDirection::Inout,
            celox_sv_syntax::Direction::Ref if constant => ParamDirection::ConstRef,
            celox_sv_syntax::Direction::Ref => ParamDirection::Ref,
        }
    }

    /// Whether the callee may read the actual: the call copies it in, or
    /// the formal refers to it.
    pub fn is_read(self) -> bool {
        !matches!(self, ParamDirection::Output)
    }

    /// Whether the callee may change the actual: the call copies the formal
    /// back, or the formal refers to it.
    pub fn is_written(self) -> bool {
        !matches!(self, ParamDirection::Input | ParamDirection::ConstRef)
    }

    /// Whether the formal refers to the actual instead of holding a copy.
    pub fn is_reference(self) -> bool {
        matches!(self, ParamDirection::Ref | ParamDirection::ConstRef)
    }
}

impl<E, L> StmtBase<E, L> {
    /// Convert the expressions and lvalues of this statement tree.
    pub fn map<E2, L2>(
        self,
        fe: &mut impl FnMut(E) -> E2,
        fl: &mut impl FnMut(L) -> L2,
    ) -> StmtBase<E2, L2> {
        fn body<E, L, E2, L2>(
            stmts: Vec<StmtBase<E, L>>,
            fe: &mut impl FnMut(E) -> E2,
            fl: &mut impl FnMut(L) -> L2,
        ) -> Vec<StmtBase<E2, L2>> {
            stmts.into_iter().map(|stmt| stmt.map(fe, fl)).collect()
        }
        match self {
            StmtBase::DelayedNonblocking {
                control,
                assignment,
                drive,
            } => StmtBase::DelayedNonblocking {
                control: Box::new(control.map(fe, fl)),
                assignment: Box::new(assignment.map(fe, fl)),
                drive,
            },
            StmtBase::Assign {
                lhs,
                rhs,
                nonblocking,
            } => StmtBase::Assign {
                lhs: fl(lhs),
                rhs: fe(rhs),
                nonblocking,
            },
            StmtBase::AssignConcat {
                parts,
                rhs,
                nonblocking,
            } => StmtBase::AssignConcat {
                parts: parts.into_iter().map(&mut *fl).collect(),
                rhs: fe(rhs),
                nonblocking,
            },
            StmtBase::ProceduralAssign { lhs, rhs } => StmtBase::ProceduralAssign {
                lhs: fl(lhs),
                rhs: fe(rhs),
            },
            StmtBase::Deassign { lhs } => StmtBase::Deassign { lhs: fl(lhs) },
            StmtBase::Force { lhs, rhs, site } => StmtBase::Force {
                lhs: fl(lhs),
                rhs: fe(rhs),
                site,
            },
            StmtBase::Release { lhs, site } => StmtBase::Release { lhs: fl(lhs), site },
            StmtBase::ForceStore { lhs, rhs } => StmtBase::ForceStore {
                lhs: fl(lhs),
                rhs: fe(rhs),
            },
            StmtBase::If {
                condition,
                then_body,
                else_body,
            } => StmtBase::If {
                condition: fe(condition),
                then_body: body(then_body, fe, fl),
                else_body: body(else_body, fe, fl),
            },
            StmtBase::Case {
                kind,
                selector,
                items,
                default,
            } => StmtBase::Case {
                kind,
                selector: fe(selector),
                items: items
                    .into_iter()
                    .map(|item| CaseItemBase {
                        labels: item
                            .labels
                            .into_iter()
                            .map(|label| match label {
                                CaseLabel::Value(value) => CaseLabel::Value(fe(value)),
                                CaseLabel::Range { low, high } => CaseLabel::Range {
                                    low: fe(low),
                                    high: fe(high),
                                },
                            })
                            .collect(),
                        body: body(item.body, fe, fl),
                    })
                    .collect(),
                default: default.map(|stmts| body(stmts, fe, fl)),
            },
            StmtBase::Loop {
                kind,
                init,
                condition,
                step,
                body: loop_body,
            } => StmtBase::Loop {
                kind: match kind {
                    LoopKind::For => LoopKind::For,
                    LoopKind::While => LoopKind::While,
                    LoopKind::DoWhile => LoopKind::DoWhile,
                    LoopKind::Repeat(count) => LoopKind::Repeat(fe(count)),
                    LoopKind::Forever => LoopKind::Forever,
                    LoopKind::EventBlock => LoopKind::EventBlock,
                },
                init: body(init, fe, fl),
                condition: condition.map(&mut *fe),
                step: body(step, fe, fl),
                body: body(loop_body, fe, fl),
            },
            StmtBase::Fork {
                join,
                unseeded,
                branches,
            } => StmtBase::Fork {
                join,
                unseeded,
                branches: branches.into_iter().map(|b| body(b, fe, fl)).collect(),
            },
            StmtBase::Break => StmtBase::Break,
            StmtBase::Continue => StmtBase::Continue,
            StmtBase::Return(value) => StmtBase::Return(value.map(fe)),
            StmtBase::Call {
                name,
                args,
                arg_order,
            } => StmtBase::Call {
                arg_order: arg_order.clone(),
                name,
                args: args.into_iter().map(|arg| arg.map(&mut *fe)).collect(),
            },
            StmtBase::Eval(expr) => StmtBase::Eval(fe(expr)),
            StmtBase::SystemTask {
                task,
                args,
                site,
                assertion,
                home,
            } => StmtBase::SystemTask {
                task,
                site,
                assertion,
                home,
                args: args
                    .into_iter()
                    .map(|arg| match arg {
                        SystemTaskArg::Expr(expr) => SystemTaskArg::Expr(fe(expr)),
                        SystemTaskArg::Str(text) => SystemTaskArg::Str(text),
                        SystemTaskArg::Empty => SystemTaskArg::Empty,
                    })
                    .collect(),
            },
            StmtBase::Local { name, init } => StmtBase::Local {
                name,
                init: init.map(fe),
            },
            StmtBase::Delay {
                amount,
                ticks_per_unit,
                ticks_per_precision,
                precision_steps_per_tick,
            } => StmtBase::Delay {
                amount: fe(amount),
                ticks_per_unit,
                ticks_per_precision,
                precision_steps_per_tick,
            },
            StmtBase::WaitEvent(items) => StmtBase::WaitEvent(
                items
                    .into_iter()
                    .map(|item| EventItemBase {
                        edge: item.edge,
                        expr: fe(item.expr),
                        iff: item.iff.map(&mut *fe),
                    })
                    .collect(),
            ),
            StmtBase::AssertionRegion { reactive } => StmtBase::AssertionRegion { reactive },
            StmtBase::DeferActive => StmtBase::DeferActive,
            StmtBase::WaitFork => StmtBase::WaitFork,
            StmtBase::DisableFork => StmtBase::DisableFork,
            StmtBase::Block { id, body: stmts } => StmtBase::Block {
                id,
                body: body(stmts, fe, fl),
            },
            StmtBase::DisableBlock(id) => StmtBase::DisableBlock(id),
            StmtBase::Wait(condition) => StmtBase::Wait(fe(condition)),
            StmtBase::WaitImplicit { reads, always_comb } => StmtBase::WaitImplicit {
                reads: body(reads, fe, fl),
                always_comb,
            },
            StmtBase::Postponed(stmts) => StmtBase::Postponed(body(stmts, fe, fl)),
        }
    }

    /// Visit every expression and lvalue of this statement tree, the reads
    /// of an `@*` included. The names of the subroutines a call statement
    /// calls are passed to `fcall`.
    pub fn visit<'a>(
        &'a self,
        fe: &mut impl FnMut(&'a E),
        fl: &mut impl FnMut(&'a L),
        fcall: &mut impl FnMut(&'a str),
    ) {
        fn body<'a, E, L>(
            stmts: &'a [StmtBase<E, L>],
            fe: &mut impl FnMut(&'a E),
            fl: &mut impl FnMut(&'a L),
            fcall: &mut impl FnMut(&'a str),
        ) {
            for stmt in stmts {
                stmt.visit(fe, fl, fcall);
            }
        }
        match self {
            StmtBase::DelayedNonblocking {
                control,
                assignment,
                ..
            } => {
                control.visit(fe, fl, fcall);
                assignment.visit(fe, fl, fcall);
            }
            StmtBase::Assign { lhs, rhs, .. }
            | StmtBase::ProceduralAssign { lhs, rhs }
            | StmtBase::Force { lhs, rhs, .. }
            | StmtBase::ForceStore { lhs, rhs } => {
                fl(lhs);
                fe(rhs);
            }
            StmtBase::Deassign { lhs } | StmtBase::Release { lhs, .. } => fl(lhs),
            StmtBase::AssignConcat { parts, rhs, .. } => {
                parts.iter().for_each(&mut *fl);
                fe(rhs);
            }
            StmtBase::If {
                condition,
                then_body,
                else_body,
            } => {
                fe(condition);
                body(then_body, fe, fl, fcall);
                body(else_body, fe, fl, fcall);
            }
            StmtBase::Case {
                selector,
                items,
                default,
                ..
            } => {
                fe(selector);
                for item in items {
                    for label in &item.labels {
                        match label {
                            CaseLabel::Value(value) => fe(value),
                            CaseLabel::Range { low, high } => {
                                fe(low);
                                fe(high);
                            }
                        }
                    }
                    body(&item.body, fe, fl, fcall);
                }
                if let Some(default) = default {
                    body(default, fe, fl, fcall);
                }
            }
            StmtBase::Loop {
                kind,
                init,
                condition,
                step,
                body: loop_body,
            } => {
                if let LoopKind::Repeat(count) = kind {
                    fe(count);
                }
                body(init, fe, fl, fcall);
                if let Some(condition) = condition {
                    fe(condition);
                }
                body(step, fe, fl, fcall);
                body(loop_body, fe, fl, fcall);
            }
            StmtBase::Fork { branches, .. } => {
                for branch in branches {
                    body(branch, fe, fl, fcall);
                }
            }
            StmtBase::Break | StmtBase::Continue => {}
            StmtBase::Return(value) => {
                if let Some(value) = value {
                    fe(value);
                }
            }
            StmtBase::Call { name, args, .. } => {
                fcall(name);
                for arg in args.iter().flatten() {
                    fe(arg);
                }
            }
            StmtBase::Eval(expr) => fe(expr),
            StmtBase::SystemTask { args, .. } => {
                for arg in args {
                    if let SystemTaskArg::Expr(expr) = arg {
                        fe(expr);
                    }
                }
            }
            StmtBase::Local { init, .. } => {
                if let Some(init) = init {
                    fe(init);
                }
            }
            StmtBase::Delay { amount, .. } => fe(amount),
            StmtBase::WaitEvent(items) => {
                for item in items {
                    fe(&item.expr);
                    if let Some(iff) = &item.iff {
                        fe(iff);
                    }
                }
            }
            StmtBase::Block { body: stmts, .. } => body(stmts, fe, fl, fcall),
            StmtBase::DeferActive
            | StmtBase::WaitFork
            | StmtBase::DisableFork
            | StmtBase::DisableBlock(_)
            | StmtBase::AssertionRegion { .. } => {}
            StmtBase::Wait(condition) => fe(condition),
            StmtBase::WaitImplicit { reads, .. } | StmtBase::Postponed(reads) => {
                body(reads, fe, fl, fcall)
            }
        }
    }

    /// Visit every expression and lvalue of this statement tree in place.
    /// Local declaration and call names are passed to `fname`.
    pub fn visit_mut(
        &mut self,
        fe: &mut impl FnMut(&mut E),
        fl: &mut impl FnMut(&mut L),
        fname: &mut impl FnMut(&mut String),
    ) {
        fn body<E, L>(
            stmts: &mut [StmtBase<E, L>],
            fe: &mut impl FnMut(&mut E),
            fl: &mut impl FnMut(&mut L),
            fname: &mut impl FnMut(&mut String),
        ) {
            for stmt in stmts {
                stmt.visit_mut(fe, fl, fname);
            }
        }
        match self {
            StmtBase::DelayedNonblocking {
                control,
                assignment,
                ..
            } => {
                control.visit_mut(fe, fl, fname);
                assignment.visit_mut(fe, fl, fname);
            }
            StmtBase::Assign { lhs, rhs, .. }
            | StmtBase::ProceduralAssign { lhs, rhs }
            | StmtBase::Force { lhs, rhs, .. }
            | StmtBase::ForceStore { lhs, rhs } => {
                fl(lhs);
                fe(rhs);
            }
            StmtBase::Deassign { lhs } | StmtBase::Release { lhs, .. } => fl(lhs),
            StmtBase::AssignConcat { parts, rhs, .. } => {
                parts.iter_mut().for_each(&mut *fl);
                fe(rhs);
            }
            StmtBase::If {
                condition,
                then_body,
                else_body,
            } => {
                fe(condition);
                body(then_body, fe, fl, fname);
                body(else_body, fe, fl, fname);
            }
            StmtBase::Case {
                selector,
                items,
                default,
                ..
            } => {
                fe(selector);
                for item in items {
                    for label in &mut item.labels {
                        match label {
                            CaseLabel::Value(value) => fe(value),
                            CaseLabel::Range { low, high } => {
                                fe(low);
                                fe(high);
                            }
                        }
                    }
                    body(&mut item.body, fe, fl, fname);
                }
                if let Some(default) = default {
                    body(default, fe, fl, fname);
                }
            }
            StmtBase::Loop {
                kind,
                init,
                condition,
                step,
                body: loop_body,
            } => {
                if let LoopKind::Repeat(count) = kind {
                    fe(count);
                }
                body(init, fe, fl, fname);
                if let Some(condition) = condition {
                    fe(condition);
                }
                body(step, fe, fl, fname);
                body(loop_body, fe, fl, fname);
            }
            StmtBase::Fork { branches, .. } => {
                for branch in branches {
                    body(branch, fe, fl, fname);
                }
            }
            StmtBase::Break | StmtBase::Continue => {}
            StmtBase::Return(value) => {
                if let Some(value) = value {
                    fe(value);
                }
            }
            StmtBase::Call { name, args, .. } => {
                fname(name);
                for arg in args.iter_mut().flatten() {
                    fe(arg);
                }
            }
            StmtBase::Eval(expr) => fe(expr),
            StmtBase::SystemTask { args, .. } => {
                for arg in args {
                    if let SystemTaskArg::Expr(expr) = arg {
                        fe(expr);
                    }
                }
            }
            StmtBase::Local { name, init } => {
                fname(name);
                if let Some(init) = init {
                    fe(init);
                }
            }
            StmtBase::Delay { amount, .. } => fe(amount),
            StmtBase::WaitEvent(items) => {
                for item in items {
                    fe(&mut item.expr);
                    if let Some(iff) = &mut item.iff {
                        fe(iff);
                    }
                }
            }
            StmtBase::Block { body: stmts, .. } => body(stmts, fe, fl, fname),
            StmtBase::DeferActive
            | StmtBase::WaitFork
            | StmtBase::DisableFork
            | StmtBase::DisableBlock(_)
            | StmtBase::AssertionRegion { .. } => {}
            StmtBase::Wait(condition) => fe(condition),
            StmtBase::WaitImplicit { reads, .. } | StmtBase::Postponed(reads) => {
                body(reads, fe, fl, fname)
            }
        }
    }

    /// Visit every statement of this tree in place, outermost first.
    pub fn walk_mut(&mut self, f: &mut impl FnMut(&mut StmtBase<E, L>)) {
        f(self);
        let mut visit = |stmts: &mut [StmtBase<E, L>]| {
            for stmt in stmts {
                stmt.walk_mut(f);
            }
        };
        match self {
            StmtBase::DelayedNonblocking {
                control,
                assignment,
                ..
            } => {
                control.walk_mut(f);
                assignment.walk_mut(f);
            }
            StmtBase::If {
                then_body,
                else_body,
                ..
            } => {
                visit(then_body);
                visit(else_body);
            }
            StmtBase::Case { items, default, .. } => {
                for item in items {
                    visit(&mut item.body);
                }
                if let Some(default) = default {
                    visit(default);
                }
            }
            StmtBase::Loop {
                init, step, body, ..
            } => {
                visit(init);
                visit(step);
                visit(body);
            }
            StmtBase::Fork { branches, .. } => {
                for branch in branches {
                    visit(branch);
                }
            }
            StmtBase::Block { body, .. } | StmtBase::Postponed(body) => visit(body),
            _ => {}
        }
    }

    /// Visit every statement of this tree, outermost first.
    pub fn walk<'a>(&'a self, f: &mut impl FnMut(&'a StmtBase<E, L>)) {
        self.walk_scoped(f, true);
    }

    /// Visit statements of the caller, excluding detached fork children
    /// and synthesized timing controls of synchronous drives.
    pub(crate) fn walk_without_detached_children<'a>(
        &'a self,
        f: &mut impl FnMut(&'a StmtBase<E, L>),
    ) {
        self.walk_scoped(f, false);
    }

    fn walk_scoped<'a>(&'a self, f: &mut impl FnMut(&'a StmtBase<E, L>), detached: bool) {
        f(self);
        let mut visit = |stmts: &'a [StmtBase<E, L>]| {
            for stmt in stmts {
                stmt.walk_scoped(f, detached);
            }
        };
        match self {
            StmtBase::DelayedNonblocking {
                control,
                assignment,
                drive,
            } => {
                // A synchronous drive schedules its update without blocking
                // (14.16). Its output skew is not a time control in the
                // caller's source, even inside a function (13.4).
                if detached || drive.is_none() {
                    control.walk_scoped(f, detached);
                }
                assignment.walk_scoped(f, detached);
            }
            StmtBase::If {
                then_body,
                else_body,
                ..
            } => {
                visit(then_body);
                visit(else_body);
            }
            StmtBase::Case { items, default, .. } => {
                for item in items {
                    visit(&item.body);
                }
                if let Some(default) = default {
                    visit(default);
                }
            }
            StmtBase::Loop {
                init, step, body, ..
            } => {
                visit(init);
                visit(step);
                visit(body);
            }
            StmtBase::Fork {
                join: celox_design::ForkJoin::None | celox_design::ForkJoin::Arm,
                ..
            } if !detached => {}
            StmtBase::Fork { branches, .. } => {
                for branch in branches {
                    visit(branch);
                }
            }
            StmtBase::Block { body, .. } | StmtBase::Postponed(body) => visit(body),
            _ => {}
        }
    }
}

/// A variable declared inside a procedural block or a subroutine. Its `name`
/// is unique within the module; `source_name` is the name as written.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalVariableBase<T> {
    pub name: String,
    pub source_name: String,
    pub r#type: T,
    /// Whether its subroutine and declaration name it, so that every
    /// analysis lowering the subroutine names it the same; otherwise the
    /// count of one analysis named it. Escaped identifiers may hold any
    /// character, so the name itself cannot tell.
    pub owned: bool,
}

/// An expression whose formatted input and output calls can be visited in place.
pub trait VisitFormats {
    /// Visit the options of every formatted I/O call in this expression in
    /// place, the calls in its operands included.
    fn visit_formats_mut(
        &mut self,
        f: &mut impl FnMut(&mut crate::system_functions::FormatOptions),
    );
}

/// The home that marks the body of a per-instance arm of a dispatcher, a
/// copy of a subroutine of the instance the arm selects: expanding the arms
/// for each instance (`ir::virtual_instances::expand_stmts`) gives each its
/// [`celox_design::SiteHome::Instance`]. Instance ids start at 1, so no
/// instance has this one.
pub fn arm_home() -> celox_design::SiteHome {
    celox_design::SiteHome::Instance(0)
}

/// Mark `stmts`, a copy of a subroutine of another instance, with `home`:
/// every site they make names it in `%m` (see [`celox_design::SiteHome`]).
/// A site already marked keeps its home, that of a copy inside the copy.
pub fn set_site_home<E: VisitFormats, L>(
    stmts: &mut [StmtBase<E, L>],
    home: &celox_design::SiteHome,
) {
    visit_site_homes(stmts, &mut |site| {
        if site.is_none() {
            *site = Some(home.clone());
        }
    });
}

/// Visit the home of every site of `stmts` (see [`set_site_home`]) in place.
pub fn visit_site_homes<E: VisitFormats, L>(
    stmts: &mut [StmtBase<E, L>],
    f: &mut impl FnMut(&mut Option<celox_design::SiteHome>),
) {
    for stmt in stmts {
        stmt.walk_mut(&mut |stmt| {
            if let StmtBase::SystemTask { home, .. } = stmt {
                f(home);
            }
        });
        stmt.visit_mut(
            &mut |expr: &mut E| expr.visit_formats_mut(&mut |options| f(&mut options.home)),
            &mut |_| {},
            &mut |_| {},
        );
    }
}

/// A function or task; tasks may suspend their calling process.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SubroutineBase<E, L, T> {
    pub name: String,
    pub is_task: bool,
    /// Whether the subroutine is automatic (IEEE 1800-2023 13.4.2): its
    /// formals, result and locals not declared `static` belong to each
    /// call. A static subroutine's belong to the subroutine, shared by
    /// every call, recursive ones included.
    pub automatic: bool,
    /// Automatic storage that needs a private activation when a task suspends.
    pub automatic_locals: Vec<String>,
    /// Observable static storage shared by every call of this function.
    pub persistent_locals: Vec<String>,
    /// `None` for a task or a `void` function.
    pub return_type: Option<T>,
    pub params: Vec<SubroutineParamBase<E, T>>,
    /// The local that holds a function's result: the function name used as
    /// a variable inside its body. `None` for a task or a `void` function.
    pub return_var: Option<String>,
    /// The local names of the members of a result of unpacked structure
    /// type, in the order of its flat value, which a body assigning the
    /// result through the function's name works on and assembles the
    /// result from (IEEE 1800-2023 13.4.1); empty for other results.
    pub result_leaves: Vec<String>,
    pub body: Vec<StmtBase<E, L>>,
    /// Non-executable source retained for syntactic implicit sensitivity.
    pub sensitivity_body: Vec<StmtBase<E, L>>,
    /// Whether it belongs to a class: a method, static or not, a
    /// constructor, or a subroutine the analysis makes for one, such as a
    /// dispatcher of a virtual method, a `$cast` helper or `randomize`.
    pub class_member: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SubroutineParamBase<E, T> {
    /// The module-unique local name of the formal argument.
    pub name: String,
    pub source_name: String,
    pub direction: ParamDirection,
    pub r#type: T,
    pub default: Option<E>,
    /// The local names of the members of a formal of unpacked structure
    /// type, in the order of its flat value; empty for other formals and, in
    /// the body that dispatches a virtual method, for formals passed by
    /// value. A reference formal binds each to the matching member of its
    /// actual.
    pub leaves: Vec<String>,
}

impl<E, L, T> SubroutineBase<E, L, T> {
    pub fn map<E2, L2, T2>(
        self,
        fe: &mut impl FnMut(E) -> E2,
        fl: &mut impl FnMut(L) -> L2,
        ft: &mut impl FnMut(T) -> T2,
    ) -> SubroutineBase<E2, L2, T2> {
        SubroutineBase {
            name: self.name,
            is_task: self.is_task,
            automatic: self.automatic,
            automatic_locals: self.automatic_locals,
            persistent_locals: self.persistent_locals,
            return_type: self.return_type.map(&mut *ft),
            params: self
                .params
                .into_iter()
                .map(|param| SubroutineParamBase {
                    name: param.name,
                    source_name: param.source_name,
                    direction: param.direction,
                    r#type: ft(param.r#type),
                    default: param.default.map(&mut *fe),
                    leaves: param.leaves,
                })
                .collect(),
            return_var: self.return_var,
            result_leaves: self.result_leaves,
            body: self.body.into_iter().map(|stmt| stmt.map(fe, fl)).collect(),
            sensitivity_body: self
                .sensitivity_body
                .into_iter()
                .map(|stmt| stmt.map(fe, fl))
                .collect(),
            class_member: self.class_member,
        }
    }
}
