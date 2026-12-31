//! Procedural force and release of variables and nets (IEEE 1800-2023
//! 10.6.2).
//!
//! `force t = e;` makes `t` take `e` until `release t;`, overriding every
//! procedural assignment, continuous assignment and port driver of `t`.
//! Each forced target `t` has two hidden variables that the frontend reads
//! wherever `t` is written: the enable mask `E`, and the forced value `V`.
//! Every write of `t` stores the bits of `V` where `E` is set instead of its
//! own (see [`crate::ir::ForceControl`]). A force or a release names all
//! bits `r` of `t`, or a constant select or member of it, and the
//! statements become
//!
//! ```text
//! force t[r] = e;  (statement k)   select_r = k or 0; V[r] = e; E[r] = '1; force-store t[r] = V[r];
//! release t[r];                    select_r = 0; E[r] = '0;
//! ```
//!
//! where the force-store puts the value in `t` at once and is no driver of
//! `t`. Only a target that procedures write, or an input port, is
//! force-stored: the writes of a continuous assignment or a port
//! connection depend on `E`, so they store `V` while it is set, and the
//! frontend gives a net that nothing else drives the driver `E ? V : 'z`
//! (see [`crate::ir::ForceControl::stored`]). A released variable keeps its
//! value until its next assignment; a released net, and a continuously
//! assigned variable, take the value of their drivers again. A target that
//! an `always_comb`, `always_latch` or `always @*` procedure assigns keeps
//! the forced value until the procedure executes again (9.2.2.2): the
//! release sets its hold `H |= E`, the writes of the target store `V` while
//! `E | H` is set, and one process for each such procedure waits on what
//! the procedure waits on and clears the holds of its targets. Parts of a
//! target that overlap are forced exactly only by constant expressions: an
//! overlap with a force of a varying expression is rejected. A target that a force
//! with a varying expression has, has a select variable (zero, or the
//! number of the active statement) and one process that keeps `V` and `t`
//! on the expression of the active statement (4.9.2):
//!
//! ```text
//! forever
//!   if (select == k) begin V = e; force-store t = V; @(select or e); end
//!   ...
//!   else @(select);
//! ```
use super::*;
use crate::ir::{ForceControl, ForceRole};
use crate::procedural::{EventEdge, EventItemBase, LoopKind, SourceSpan};

/// The bits of a target that a force or a release names: all of them, or
/// the constant range `(msb, lsb)` of a select or a member.
type Range = Option<(i128, i128)>;

/// The range `lhs` names (see [`Range`]); the binder made its bounds
/// literals (see `BodyBuilder::force_target`).
fn range(lhs: &LValue) -> Range {
    match lhs {
        LValue::Select { msb, lsb, .. } => {
            let bound = |bound: &ConstExpr| match bound {
                ConstExpr::Literal(text) => text.parse::<i128>().ok(),
                _ => None,
            };
            Some((bound(msb)?, bound(lsb)?))
        }
        _ => None,
    }
}

/// `lhs`, which names bits of a target, for the same bits of `name`.
fn renamed(lhs: &LValue, name: &str) -> LValue {
    let mut lhs = lhs.clone();
    match &mut lhs {
        LValue::Ident(target) | LValue::Select { name: target, .. } => *target = name.to_string(),
        LValue::Object { .. } => unreachable!("a force names a variable or a net"),
    }
    lhs
}

/// The same bits of the mask `name`, a two-state vector.
fn mask_part(lhs: &LValue, name: &str) -> LValue {
    match lhs {
        LValue::Select { msb, lsb, .. } => LValue::Select {
            name: name.to_string(),
            msb: msb.clone(),
            lsb: lsb.clone(),
            signed: false,
            array_slice_width: None,
            array_slice_reversed: false,
            window: None,
            is_2state: false,
        },
        _ => LValue::Ident(name.to_string()),
    }
}

/// The value of the same bits of `name`.
fn read_part(lhs: &LValue, name: &str) -> Expr {
    match lhs {
        LValue::Select { msb, lsb, .. } => Expr::Select {
            expr: Box::new(Expr::Ident(name.to_string())),
            msb: msb.clone(),
            lsb: lsb.clone(),
            signed: false,
        },
        _ => Expr::Ident(name.to_string()),
    }
}

/// The force controls of one target.
struct Controls {
    /// The mask of the forced bits.
    enable: String,
    value: String,
    /// For each range with a force of a varying expression, the select
    /// variable and the number of such forces seen so far.
    selects: Vec<(Range, String, usize)>,
    /// Whether a force stores its value into the target.
    stored: bool,
    /// The mask of the held bits of a target that procedures of the
    /// settle assign (see [`ForceRole::Hold`]).
    hold: Option<String>,
}

/// A force of a varying expression.
struct Driver {
    target: String,
    /// The bits it forces.
    lhs: LValue,
    number: usize,
    rhs: Expr,
    /// The process the statement is in, none for a task.
    process: Option<usize>,
}

fn literal(value: &str) -> Expr {
    Expr::Literal(value.to_string())
}

fn assign(name: &str, rhs: Expr) -> Stmt {
    Stmt::Assign {
        lhs: LValue::Ident(name.to_string()),
        rhs,
        nonblocking: false,
    }
}

fn select_literal(number: usize) -> Expr {
    literal(&format!("32'd{number}"))
}

fn select_is(select: &str, number: usize) -> Expr {
    Expr::Binary {
        left: Box::new(Expr::Ident(select.to_string())),
        op: BinaryOp::Eq,
        right: Box::new(select_literal(number)),
    }
}

fn any_change(expr: Expr) -> EventItemBase<Expr> {
    EventItemBase {
        edge: EventEdge::Any,
        expr,
        iff: None,
    }
}

/// The events on which a driver evaluates `expr` again: a change of its
/// value, or, for an expression that draws a random number, which no event
/// expression may call, a change of each variable it reads.
fn operand_changes(expr: Expr) -> Vec<EventItemBase<Expr>> {
    let mut calls = false;
    lifetimes::visit_calls(&expr, &mut |_, _| calls = true);
    if !calls {
        return vec![any_change(expr)];
    }
    let mut names: Vec<String> = Vec::new();
    procedural_assigns::reads(&expr, &mut |name| {
        if !names.iter().any(|known| known == name) {
            names.push(name.to_string());
        }
    });
    names
        .into_iter()
        .map(|name| any_change(Expr::Ident(name)))
        .collect()
}

/// Whether a driver keeps the forced value on `expr`: it reads variables,
/// all of the module (`module`). An expression that reads a static
/// variable of a task, such as its argument, is evaluated when the force
/// executes, as the variable is the task's.
fn varies(expr: &Expr, module: &HashSet<String>) -> bool {
    let mut reads = false;
    let mut outside = false;
    procedural_assigns::reads(expr, &mut |name| {
        reads = true;
        outside |= !module.contains(name);
    });
    reads && !outside
}

struct Lowering<'a> {
    controls: &'a mut HashMap<String, Controls>,
    drivers: Vec<Driver>,
    process: Option<usize>,
    /// The variables and nets of the module (see [`varies`]).
    module: &'a HashSet<String>,
}

impl Lowering<'_> {
    fn block(&mut self, stmts: &mut Vec<Stmt>) {
        let mut lowered = Vec::with_capacity(stmts.len());
        for mut stmt in std::mem::take(stmts) {
            match stmt {
                Stmt::Force { lhs, rhs, .. } => {
                    let target = lhs.name().to_string();
                    let controls = self
                        .controls
                        .get_mut(&target)
                        .expect("every target has controls");
                    let bits = range(&lhs);
                    if let Some((_, select, count)) = controls
                        .selects
                        .iter_mut()
                        .find(|(selected, _, _)| *selected == bits)
                    {
                        let number = if varies(&rhs, self.module) {
                            *count += 1;
                            self.drivers.push(Driver {
                                target: target.clone(),
                                lhs: lhs.clone(),
                                number: *count,
                                rhs: rhs.clone(),
                                process: self.process,
                            });
                            *count
                        } else {
                            0
                        };
                        lowered.push(assign(select, select_literal(number)));
                    }
                    lowered.push(Stmt::Assign {
                        lhs: renamed(&lhs, &controls.value),
                        rhs,
                        nonblocking: false,
                    });
                    lowered.push(Stmt::Assign {
                        lhs: mask_part(&lhs, &controls.enable),
                        rhs: literal("'1"),
                        nonblocking: false,
                    });
                    if controls.stored {
                        lowered.push(Stmt::ForceStore {
                            rhs: read_part(&lhs, &controls.value),
                            lhs,
                        });
                    }
                }
                Stmt::Release { lhs, .. } => {
                    // A target nothing forces is released by nothing.
                    let Some(controls) = self.controls.get(lhs.name()) else {
                        continue;
                    };
                    let bits = range(&lhs);
                    if let Some((_, select, _)) = controls
                        .selects
                        .iter()
                        .find(|(selected, _, _)| *selected == bits)
                    {
                        lowered.push(assign(select, select_literal(0)));
                    }
                    // A released net, and a continuously assigned variable,
                    // take the value of their drivers at once (10.6.2):
                    // the writes of the drivers depend on the enable.
                    // A target a procedure of the settle assigns keeps the
                    // forced value until the procedure executes again.
                    if let Some(hold) = &controls.hold {
                        lowered.push(Stmt::Assign {
                            lhs: mask_part(&lhs, hold),
                            rhs: Expr::Binary {
                                left: Box::new(read_part(&lhs, hold)),
                                op: BinaryOp::BitOr,
                                right: Box::new(read_part(&lhs, &controls.enable)),
                            },
                            nonblocking: false,
                        });
                    }
                    lowered.push(Stmt::Assign {
                        lhs: mask_part(&lhs, &controls.enable),
                        rhs: literal("'0"),
                        nonblocking: false,
                    });
                }
                _ => {
                    self.children(&mut stmt, false);
                    lowered.push(stmt);
                }
            }
        }
        *stmts = lowered;
    }

    /// Rewrite the statements of an `@*`, which describe what the statements
    /// it covers read: a force reads its expression (9.4.2.2).
    fn described(&mut self, stmts: &mut Vec<Stmt>) {
        let mut lowered = Vec::with_capacity(stmts.len());
        for mut stmt in std::mem::take(stmts) {
            match stmt {
                Stmt::Force { lhs, rhs, .. } => lowered.push(Stmt::Assign {
                    lhs,
                    rhs,
                    nonblocking: false,
                }),
                Stmt::Release { .. } => {}
                _ => {
                    self.children(&mut stmt, true);
                    lowered.push(stmt);
                }
            }
        }
        *stmts = lowered;
    }

    fn children(&mut self, stmt: &mut Stmt, described: bool) {
        let body = |lowering: &mut Self, stmts: &mut Vec<Stmt>| {
            if described {
                lowering.described(stmts)
            } else {
                lowering.block(stmts)
            }
        };
        match stmt {
            Stmt::If {
                then_body,
                else_body,
                ..
            } => {
                body(self, then_body);
                body(self, else_body);
            }
            Stmt::Case { items, default, .. } => {
                for item in items {
                    body(self, &mut item.body);
                }
                if let Some(default) = default {
                    body(self, default);
                }
            }
            Stmt::Loop {
                init,
                step,
                body: stmts,
                ..
            } => {
                body(self, init);
                body(self, step);
                body(self, stmts);
            }
            Stmt::Fork { branches, .. } => {
                for branch in branches {
                    body(self, branch);
                }
            }
            Stmt::Block { body: stmts, .. } => body(self, stmts),
            Stmt::WaitImplicit { reads, .. } => self.described(reads),
            _ => {}
        }
    }
}

/// Whether `stmts` assign `name`, also through a concatenation.
fn writes(stmts: &[Stmt], name: &str) -> bool {
    let mut found = false;
    for stmt in stmts {
        stmt.walk(&mut |stmt| match stmt {
            Stmt::Assign { lhs, .. } => found |= lhs.name() == name,
            Stmt::AssignConcat { parts, .. } => {
                found |= parts.iter().any(|part| part.name() == name)
            }
            _ => {}
        });
    }
    found
}

/// Whether `stmts`, or the subroutines they call, assign `name`: by an
/// assignment, also through a concatenation, or through an output, inout
/// or `ref` actual of a call; with `delayed`, by a nonblocking assignment
/// with an intra-assignment delay only.
pub(super) fn assigns(
    stmts: &[Stmt],
    name: &str,
    subroutines: &[Subroutine],
    delayed: bool,
) -> bool {
    let mut pending = vec![stmts];
    let mut visited: HashSet<&str> = HashSet::default();
    let mut found = false;
    while let Some(stmts) = pending.pop() {
        let mut calls: Vec<(&str, &[Option<Expr>])> = Vec::new();
        for stmt in stmts {
            stmt.walk(&mut |stmt| match stmt {
                Stmt::Assign { .. } | Stmt::AssignConcat { .. } if !delayed => {
                    found |= writes(std::slice::from_ref(stmt), name);
                }
                Stmt::DelayedNonblocking { assignment, .. } if delayed => {
                    found |= writes(std::slice::from_ref(&**assignment), name);
                }
                Stmt::Call {
                    name: callee, args, ..
                } => calls.push((callee, args)),
                _ => {}
            });
            stmt.visit(
                &mut |expr| {
                    lifetimes::visit_calls(expr, &mut |callee, args| {
                        if let Callee::Subroutine(callee) = callee {
                            calls.push((callee, args));
                        }
                    })
                },
                &mut |_| {},
                &mut |_| {},
            );
        }
        for (callee, args) in calls {
            let Some(subroutine) = subroutines
                .iter()
                .find(|subroutine| subroutine.name == callee)
            else {
                continue;
            };
            if !delayed {
                for (param, arg) in subroutine.params.iter().zip(args) {
                    if param.direction.is_written()
                        && let Some(arg) = arg
                    {
                        procedural_assigns::reads(arg, &mut |read| found |= read == name);
                    }
                }
            }
            if visited.insert(callee) {
                pending.push(&subroutine.body);
            }
        }
    }
    found
}

/// What the lowering does for a target.
struct Target {
    /// Whether a force stores its value into the target (see
    /// [`crate::ir::ForceControl::stored`]).
    stored: bool,
    /// The `always_comb`, `always_latch` and `always @*` procedures that
    /// assign the target, by position.
    holders: Vec<usize>,
    /// The hierarchical name of a target of another instance: its controls
    /// are those of the target there (see [`crate::ir::force_control_name`]).
    hierarchical: Option<String>,
}

/// Whether `stmts`, or the subroutines they call, read `name`. An actual
/// that is `name` itself, of an `output` formal, is not read; an `inout` one
/// is copied in, a `ref` one is the variable itself, and the selectors of a
/// selected actual are read.
fn reads(stmts: &[Stmt], name: &str, subroutines: &[Subroutine]) -> bool {
    let output = |param: &SubroutineParam, arg: &Option<Expr>| {
        param.direction == crate::procedural::ParamDirection::Output
            && matches!(arg, Some(Expr::Ident(actual)) if actual == name)
    };
    let find = |callee: &str| {
        subroutines
            .iter()
            .find(|subroutine| subroutine.name == callee)
    };
    let mut pending = vec![stmts.to_vec()];
    let mut visited: HashSet<String> = HashSet::default();
    let mut found = false;
    // The defaults of the omitted arguments of a call, which it reads.
    let omitted_defaults = |subroutine: &Subroutine, args: &[Option<Expr>]| {
        subroutine
            .params
            .iter()
            .enumerate()
            .filter(|(index, _)| args.get(*index).is_none_or(Option::is_none))
            .filter_map(|(_, param)| param.default.clone())
            .collect::<Vec<_>>()
    };
    while let Some(mut body) = pending.pop() {
        let mut calls: Vec<String> = Vec::new();
        let mut defaults: Vec<Expr> = Vec::new();
        // The actuals of a call statement that are not read.
        for stmt in &mut body {
            stmt.walk_mut(&mut |stmt| {
                if let Stmt::Call {
                    name: callee, args, ..
                } = stmt
                {
                    calls.push(callee.clone());
                    if let Some(subroutine) = find(callee) {
                        defaults.extend(omitted_defaults(subroutine, args));
                        for (param, arg) in subroutine.params.iter().zip(args.iter_mut()) {
                            if output(param, arg) {
                                *arg = None;
                            }
                        }
                    }
                }
            });
        }
        for stmt in &body {
            stmt.visit(
                &mut |expr| {
                    // And those of the calls in an expression.
                    let mut count = 0usize;
                    procedural_assigns::reads(expr, &mut |read| {
                        count += usize::from(read == name);
                    });
                    let mut exempt = 0usize;
                    lifetimes::visit_calls(expr, &mut |callee, args| {
                        if let Callee::Subroutine(callee) = callee {
                            calls.push(callee.clone());
                            if let Some(subroutine) = find(callee) {
                                defaults.extend(omitted_defaults(subroutine, args));
                                exempt += subroutine
                                    .params
                                    .iter()
                                    .zip(args)
                                    .filter(|(param, arg)| output(param, arg))
                                    .count();
                            }
                        }
                    });
                    found |= count > exempt;
                },
                &mut |_| {},
                &mut |_| {},
            );
        }
        for default in &defaults {
            procedural_assigns::reads(default, &mut |read| found |= read == name);
            lifetimes::visit_calls(default, &mut |callee, _| {
                if let Callee::Subroutine(callee) = callee {
                    calls.push(callee.clone());
                }
            });
        }
        if found {
            return true;
        }
        for callee in calls {
            if let Some(subroutine) = find(&callee)
                && visited.insert(callee)
            {
                pending.push(subroutine.body.clone());
            }
        }
    }
    false
}

/// Reject target `name` of a `force` or `release` that this lowering does
/// not support, and tell what the lowering does for it.
fn check_target(
    name: &str,
    ports: &[Port],
    signals: &[Signal],
    comb: &[CombProcess],
    ff: &[FfProcess],
    initial: &[InitialProcess],
    subroutines: &[Subroutine],
) -> Converted<Target> {
    let port = ports.iter().find(|port| port.name() == name);
    let mut hierarchical = None;
    let net = if let Some(signal) = signals.iter().find(|signal| signal.name() == name) {
        hierarchical = signal.hierarchical().map(str::to_string);
        if signal.package_variable().is_some() {
            return Err(unsupported(format!(
                "force or release of `{name}`, a variable of a package"
            )));
        }
        signal.is_net()
    } else if let Some(port) = port {
        if port.direction() == PortDirection::Ref {
            return Err(unsupported(format!(
                "force or release of ref port `{name}`"
            )));
        }
        port.is_net
    } else {
        return Err(unsupported(format!(
            "force or release of `{name}`, which is not a variable or net of the module"
        )));
    };
    // A target such a procedure writes keeps its forced value after the
    // release until the procedure executes again (9.2.2.2).
    let holders: Vec<usize> = comb
        .iter()
        .enumerate()
        .filter(|(_, process)| {
            process.kind != CombProcessKind::ContinuousAssign
                && (process
                    .assignments
                    .iter()
                    .any(|assignment| assignment.lhs.name() == name)
                    || assigns(&process.body, name, subroutines, false))
        })
        .map(|(index, _)| index)
        .collect();
    // Such a procedure reads what it assigns over its own writes, which
    // follow the controls as the settle evaluates them, not only when the
    // procedure executes.
    if let Some(&holder) = holders
        .iter()
        .find(|&&holder| reads(&comb[holder].body, name, subroutines))
    {
        let procedure = match comb[holder].kind {
            CombProcessKind::AlwaysLatch => "`always_latch`",
            CombProcessKind::AlwaysStar => "`always @*`",
            _ => "`always_comb`",
        };
        return Err(unsupported(format!(
            "force or release of `{name}`, which the {procedure} procedure that assigns it also reads"
        )));
    }
    // A delayed nonblocking assignment lands when its delay ends, which
    // the force does not control, also one of a called task.
    let delayed = |stmts: &[Stmt]| assigns(stmts, name, subroutines, true);
    if ff.iter().any(|process| delayed(&process.body))
        || initial.iter().any(|process| delayed(&process.body))
    {
        return Err(unsupported(format!(
            "force or release of `{name}`, which a nonblocking assignment with an intra-assignment delay writes"
        )));
    }
    let input = port
        .is_some_and(|port| matches!(port.direction, PortDirection::Input | PortDirection::Inout));
    // A procedure of the settle need not write the target when it runs,
    // as a latch that is closed: a force stores into its targets, unless an
    // `always_comb` assigns the whole target each time it runs, as a
    // continuous assignment does (a store into storage the settle defines
    // loses its edges on the native backend, #3755).
    let assigned = comb.iter().any(|process| {
        let whole = |stmts: &[Stmt]| {
            // Also on each path through an `if` with an `else` or a
            // `case` with a `default`.
            fn whole(stmts: &[Stmt], name: &str) -> bool {
                stmts.iter().any(|stmt| match stmt {
                    Stmt::Assign {
                        lhs: LValue::Ident(target),
                        ..
                    } => target == name,
                    Stmt::Block { body, .. } => whole(body, name),
                    Stmt::If {
                        then_body,
                        else_body,
                        ..
                    } => whole(then_body, name) && whole(else_body, name),
                    Stmt::Case {
                        items,
                        default: Some(default),
                        ..
                    } => items.iter().all(|item| whole(&item.body, name)) && whole(default, name),
                    _ => false,
                })
            }
            whole(stmts, name)
        };
        match process.kind {
            CombProcessKind::ContinuousAssign => {
                process
                    .assignments
                    .iter()
                    .any(|assignment| assignment.lhs.name() == name)
                    || writes(&process.body, name)
            }
            CombProcessKind::AlwaysComb => {
                process.assignments.iter().any(
                    |assignment| matches!(&assignment.lhs, LValue::Ident(target) if target == name),
                ) || whole(&process.body)
            }
            _ => false,
        }
    });
    // The object a hierarchical name denotes is forced in its own
    // module, whose writes of it depend on the controls this module shares
    // with it: a variable takes the forced value from this module, a net
    // from its drivers there.
    if let Some(path) = hierarchical {
        return Ok(Target {
            stored: !net,
            holders: Vec::new(),
            hierarchical: Some(path),
        });
    }
    Ok(Target {
        stored: input || (!net && !assigned),
        holders,
        hierarchical: None,
    })
}

/// A name for a hidden variable that no declaration of the module has.
fn fresh(prefix: &str, serial: usize, dimensions: &PackedDimensions, signals: &[Signal]) -> String {
    let mut serial = serial;
    loop {
        let name = format!("{prefix}{serial}");
        if dimensions.get(&name).is_none() && !signals.iter().any(|signal| signal.name() == name) {
            return name;
        }
        serial += 1;
    }
}

/// The type of a mask of the bits of a target of type `target`, whose
/// elements are `element_width` bits wide: a select of the target selects
/// the same bits of it, by the target's own packed ranges, or by offsets
/// for a structure. The mask of an unpacked array is an array of the same
/// shape, of masks of its elements, so that a write of an element at a
/// run-time index takes the mask of the element at that index.
fn mask_type(target: &Type, element_width: usize) -> Type {
    let mut mask = if target.packed_ranges.is_empty() || !target.members.is_empty() {
        bit_type(element_width)
    } else {
        let mut mask = Type::new(TypeKind::Bit);
        mask.packed_ranges = target.packed_ranges.clone();
        mask
    };
    mask.unpacked_ranges = target.unpacked_ranges.clone();
    mask
}

fn bit_type(width: usize) -> Type {
    let mut storage = Type::new(TypeKind::Bit);
    if width > 1 {
        storage.packed_ranges.push(PackedRange::new(
            ConstExpr::Literal((width - 1).to_string()),
            ConstExpr::Literal("0".into()),
        ));
    }
    storage
}

/// Lower the `force` and `release` statements of the module's processes,
/// and return the enable of each forced target.
#[allow(clippy::too_many_arguments)]
pub(super) fn lower(
    tree: &AnalysisContext<'_>,
    dimensions: &PackedDimensions,
    session: &mut Session,
    ports: &[Port],
    signals: &mut Vec<Signal>,
    comb: &[CombProcess],
    ff: &[FfProcess],
    initial: &mut Vec<InitialProcess>,
    subroutines: &mut [Subroutine],
    external: &[String],
) -> Converted<HashMap<String, String>> {
    // Only the process and subroutine bodies can contain force/release
    // statements (see BodyBuilder::force_target). Most modules need no
    // controls, so check before copying the active combinational drivers.
    let bodies = initial
        .iter()
        .map(|process| &process.body)
        .chain(subroutines.iter().map(|subroutine| &subroutine.body));
    if external.is_empty()
        && !bodies.clone().flatten().any(|stmt| {
            let mut found = false;
            stmt.walk(&mut |s| found |= matches!(s, Stmt::Force { .. } | Stmt::Release { .. }));
            found
        })
    {
        return Ok(HashMap::default());
    }
    let functions = &tree.functions;
    let types = &mut session.types;
    // A procedure of a generate block whose condition is false never runs
    // (27.5), and assigns nothing.
    let comb: Vec<CombProcess> = comb
        .iter()
        .filter(|process| {
            process.condition.as_ref().is_none_or(|condition| {
                eval_ast_const_expr(functions, condition, &dimensions.const_env) != Some(0)
            })
        })
        .cloned()
        .collect();
    let comb = &comb[..];
    let module: HashSet<String> = signals
        .iter()
        .map(|signal| signal.name().to_string())
        .chain(ports.iter().map(|port| port.name().to_string()))
        .collect();
    let mut names: Vec<String> = Vec::new();
    // The ranges each statement names, and whether a force of them has a
    // varying expression.
    let mut ranges: Vec<(String, Range, bool)> = Vec::new();
    let mut note = |lhs: &LValue, varying: bool, site: &Option<SourceSpan>| {
        let name = lhs.name();
        if !names.iter().any(|target| target == name) {
            names.push(name.to_string());
        }
        let bits = range(lhs);
        if dimensions
            .get(name)
            .is_some_and(|shape| !shape.unpacked.is_empty())
            || bits.is_some()
                && (signals
                    .iter()
                    .any(|signal| signal.name() == name && !signal.is_net())
                    || ports.iter().any(|port| port.name() == name && !port.is_net))
        {
            warnings::append(
                &mut session.diagnostics,
                [warnings::AnalyzerWarning::NonstandardForceTarget { site: site.clone() }],
            );
        }
        match ranges
            .iter_mut()
            .find(|(target, range, _)| target == name && *range == bits)
        {
            Some((_, _, varies)) => *varies |= varying,
            None => ranges.push((name.to_string(), bits, varying)),
        }
    };
    for body in bodies {
        for stmt in body {
            let mut invalid_call = false;
            stmt.walk(&mut |stmt| match stmt {
                Stmt::Force { lhs, rhs, site } => {
                    // Check the complete callee bodies here, including functions
                    // declared after the force and omitted actual arguments.
                    invalid_call |= inlining::effectful_except(rhs, |callee, args| {
                        if matches!(
                            callee,
                            Callee::System(SystemFunction::Urandom | SystemFunction::UrandomRange)
                        ) {
                            return args.iter().flatten().all(|arg| {
                                let mut reads = false;
                                procedural_assigns::reads(arg, &mut |_| reads = true);
                                !reads
                            });
                        }
                        inlining::driver_call(callee, args, subroutines)
                    });
                    note(lhs, varies(rhs, &module), site);
                }
                Stmt::Release { lhs, site } => note(lhs, false, site),
                _ => {}
            });
            if invalid_call {
                return Err(unsupported(
                    "force of an expression that calls a subroutine or a system function with untracked effects",
                ));
            }
        }
    }
    // A target that other modules force through hierarchical names has its
    // controls here, which their companions denote (see `crate::ir::force_control_name`).
    // A declarations-only analysis that binds the scope's interface
    // instances runs before their members are signals of the scope; the
    // full analysis that follows declares the controls of such a target.
    let declarations_only = scope::imported(tree).declarations_only;
    for name in external {
        if declarations_only && !module.contains(name) {
            continue;
        }
        if !names.contains(name) {
            names.push(name.clone());
        }
    }
    if names.is_empty() {
        return Ok(HashMap::default());
    }
    let mut controls: HashMap<String, Controls> = HashMap::default();
    // The procedures of the settle that assign a target, with the holds of
    // their targets.
    let mut held: Vec<(usize, Vec<String>)> = Vec::new();
    for (serial, name) in names.into_iter().enumerate() {
        let Target {
            stored,
            holders,
            hierarchical,
        } = check_target(&name, ports, signals, comb, ff, initial, subroutines)?;
        // Whole numeric variables include real and shortreal (10.6.2).
        // The extension for unpacked array elements is integral only.
        let supported = dimensions.get(&name).is_some_and(|shape| {
            let Some(mut id) = shape.type_id(types, functions, &dimensions.const_env) else {
                return false;
            };
            if types.data(id).is_numeric() {
                return true;
            }
            while let semantic_types::TyData::Array {
                kind: semantic_types::ArrayKind::Fixed(_),
                element,
            } = types.data(id)
            {
                id = *element;
            }
            types.is_integral(id)
        });
        if !supported {
            return Err(unsupported(format!(
                "force or release of `{name}`, which is not of a numeric type or a fixed-size unpacked array of integral elements"
            )));
        }
        // A control of a target of another instance denotes the control of
        // the target there, as the target denotes the object.
        let control = |name: String, r#type: Type, role: ForceRole, target: &str| {
            let mut signal = Signal::force_control(
                name,
                r#type,
                ForceControl {
                    target: target.to_string(),
                    role,
                    stored,
                },
            );
            signal.hierarchical = hierarchical.clone();
            signal
        };
        let target_type = signals
            .iter()
            .find(|signal| signal.name() == name)
            .map(|signal| signal.r#type().clone())
            .or_else(|| {
                ports
                    .iter()
                    .find(|port| port.name() == name)
                    .map(|port| port.r#type().clone())
            })
            .expect("a checked target is a signal or a port");
        let constant_width = || {
            unsupported(format!(
                "force or release of `{name}`, whose width is not a constant"
            ))
        };
        let shape = dimensions.get(&name).ok_or_else(constant_width)?;
        let width =
            patterns::shape_width(&tree.functions, shape, dimensions).ok_or_else(constant_width)?;
        let element_width = {
            let mut element = shape.clone();
            element.unpacked.clear();
            patterns::shape_width(&tree.functions, &element, dimensions)
                .ok_or_else(constant_width)?
        };
        // The range of all bits, in the indices a select names: the
        // declared ones of a vector of one packed dimension, offsets
        // otherwise (see `selects::lvalue_from_range`).
        let whole = dimensions
            .get(&name)
            .filter(|shape| {
                shape.unpacked.is_empty()
                    && shape.packed.len() == 1
                    && !shape.packed[0].normalize_single
                    && target_type.members.is_empty()
            })
            .and_then(|shape| {
                let bound =
                    |bound| eval_ast_const_expr(&tree.functions, bound, &dimensions.const_env);
                Some((
                    bound(&shape.packed[0].left)?,
                    bound(&shape.packed[0].right)?,
                ))
            })
            .unwrap_or((width as i128 - 1, 0));
        // Two ranges of a target that overlap are forced by the forces of
        // each in turn, which only a constant expression keeps exact.
        let named: Vec<_> = ranges
            .iter()
            .filter(|(target, _, _)| *target == name)
            .map(|&(_, bits, varying)| {
                let (msb, lsb) = bits.unwrap_or(whole);
                (bits, msb.max(lsb), msb.min(lsb), varying)
            })
            .collect();
        for (index, &(_, high, low, varying)) in named.iter().enumerate() {
            for &(_, other_high, other_low, other_varying) in &named[index + 1..] {
                if (varying || other_varying) && low <= other_high && other_low <= high {
                    return Err(unsupported(format!(
                        "force or release of overlapping parts of `{name}`, one of which is forced to a varying expression"
                    )));
                }
            }
        }
        let enable = crate::ir::force_control_name(&ForceRole::Enable, &name);
        signals.push(control(
            enable.clone(),
            mask_type(&target_type, element_width),
            ForceRole::Enable,
            &name,
        ));
        let value = crate::ir::force_control_name(&ForceRole::Value, &name);
        signals.push(control(
            value.clone(),
            target_type.clone(),
            ForceRole::Value,
            &name,
        ));
        let mut selects = Vec::new();
        for &(bits, _, _, varying) in &named {
            if varying {
                let select = fresh("%force_select", serial, dimensions, signals);
                signals.push(Signal::process_control(select.clone(), bit_type(32)));
                selects.push((bits, select, 0));
            }
        }
        // The target of another instance may be held there: the release sets
        // the hold of the target (see `crate::ir::force_control_name`).
        let hold = (!holders.is_empty() || hierarchical.is_some()).then(|| {
            let hold = crate::ir::force_control_name(&ForceRole::Hold, &name);
            signals.push(control(
                hold.clone(),
                mask_type(&target_type, element_width),
                ForceRole::Hold,
                &name,
            ));
            for holder in holders {
                match held.iter_mut().find(|(process, _)| *process == holder) {
                    Some((_, holds)) => holds.push(hold.clone()),
                    None => held.push((holder, vec![hold.clone()])),
                }
            }
            hold
        });
        controls.insert(
            name,
            Controls {
                enable,
                value,
                selects,
                stored,
                hold,
            },
        );
    }
    let mut lowering = Lowering {
        controls: &mut controls,
        drivers: Vec::new(),
        process: None,
        module: &module,
    };
    for subroutine in subroutines.iter_mut() {
        lowering.block(&mut subroutine.body);
    }
    for (index, process) in initial.iter_mut().enumerate() {
        lowering.process = Some(index);
        lowering.block(&mut process.body);
    }
    let drivers = std::mem::take(&mut lowering.drivers);
    // One process for each target with a varying force: it waits for the
    // select, and keeps the value of the active statement.
    let mut by_target: Vec<(String, Range, Vec<Driver>)> = Vec::new();
    for driver in drivers {
        let bits = range(&driver.lhs);
        match by_target
            .iter_mut()
            .find(|(target, range, _)| *target == driver.target && *range == bits)
        {
            Some((_, _, drivers)) => drivers.push(driver),
            None => by_target.push((driver.target.clone(), bits, vec![driver])),
        }
    }
    for (target, bits, drivers) in by_target {
        let controls = &controls[&target];
        let (_, select, _) = controls
            .selects
            .iter()
            .find(|(selected, _, _)| *selected == bits)
            .expect("a varying force has a select");
        let mut body = vec![Stmt::WaitEvent(vec![any_change(Expr::Ident(
            select.clone(),
        ))])];
        let owner = drivers[0].process;
        for driver in drivers.into_iter().rev() {
            body = vec![Stmt::If {
                condition: select_is(select, driver.number),
                then_body: [Stmt::Assign {
                    lhs: renamed(&driver.lhs, &controls.value),
                    rhs: driver.rhs.clone(),
                    nonblocking: false,
                }]
                .into_iter()
                .chain(controls.stored.then(|| Stmt::ForceStore {
                    lhs: driver.lhs.clone(),
                    rhs: read_part(&driver.lhs, &controls.value),
                }))
                .chain([Stmt::WaitEvent(
                    std::iter::once(any_change(Expr::Ident(select.clone())))
                        .chain(operand_changes(driver.rhs))
                        .collect(),
                )])
                .collect(),
                else_body: body,
            }];
        }
        // The driver of a force in a task belongs to no procedure.
        let owner = owner.map(|owner| &initial[owner]);
        let creation_order = owner.map_or(0, |owner| owner.creation_order);
        let site = owner.and_then(|owner| owner.site.clone()).map(|mut site| {
            site.construct = "force";
            site
        });
        let condition = owner.and_then(|owner| owner.condition.clone());
        initial.push(InitialProcess {
            creation_order,
            site,
            condition,
            body: vec![Stmt::Loop {
                kind: LoopKind::Forever,
                init: Vec::new(),
                condition: None,
                step: Vec::new(),
                body,
            }],
            kind: celox_design::ProcessKind::Regular,
            validation_body: Vec::new(),
            synthetic: true,
            repeats: false,
            assertion_clock_uses: AssertionClockUses::default(),
            assertion_actions: false,
            arms_before_initial: false,
            deadline: None,
        });
    }
    // One process for each such procedure: it waits on what the procedure
    // waits on, so it ends the holds when the procedure executes again.
    // A variable nothing writes, X in four-state mode and 0 in two-state
    // mode, which tells the two apart (see the time-zero execution below).
    let two_state = held
        .iter()
        .any(|(holder, _)| comb[*holder].kind == CombProcessKind::AlwaysStar)
        .then(|| {
            let name = fresh("%force_two_state", 0, dimensions, signals);
            signals.push(Signal::new(name.clone(), Type::new(TypeKind::Logic)));
            name
        });
    for (holder, holds) in held {
        let process = &comb[holder];
        let mut body = vec![Stmt::WaitImplicit {
            reads: process
                .body
                .iter()
                .chain(&process.sensitivity_body)
                .cloned()
                .collect(),
            always_comb: process.kind != CombProcessKind::AlwaysStar,
        }];
        body.extend(holds.iter().map(|hold| assign(hold, literal("'0"))));
        // An `always_comb` or `always_latch` executes once at time zero,
        // after the procedures that started then (9.2.2.2.2), which ends the
        // holds of a force and a release at time zero. So does an
        // `always @*` in two-state mode, which runs then too (see the
        // reference).
        let clear = holds
            .iter()
            .map(|hold| assign(hold, literal("'0")))
            .collect::<Vec<_>>();
        let mut start = vec![Stmt::Delay {
            amount: literal("0"),
            ticks_per_unit: 1,
            ticks_per_precision: 1,
            precision_steps_per_tick: 1,
        }];
        if process.kind == CombProcessKind::AlwaysStar {
            let two_state = two_state
                .clone()
                .expect("an `always @*` holder has the flag");
            start.push(Stmt::If {
                condition: Expr::Binary {
                    left: Box::new(Expr::Ident(two_state)),
                    op: BinaryOp::EqCase,
                    right: Box::new(literal("1'b0")),
                },
                then_body: clear,
                else_body: Vec::new(),
            });
        } else {
            start.extend(clear);
        }
        initial.push(InitialProcess {
            creation_order: process.creation_order,
            site: process.process_site.clone().map(|mut site| {
                site.construct = "release";
                site
            }),
            condition: process.condition.clone(),
            body: start
                .into_iter()
                .chain([Stmt::Loop {
                    kind: LoopKind::Forever,
                    init: Vec::new(),
                    condition: None,
                    step: Vec::new(),
                    body,
                }])
                .collect(),
            kind: celox_design::ProcessKind::Regular,
            validation_body: Vec::new(),
            synthetic: true,
            repeats: false,
            assertion_clock_uses: AssertionClockUses::default(),
            assertion_actions: false,
            arms_before_initial: false,
            deadline: None,
        });
    }
    Ok(controls
        .into_iter()
        .map(|(target, controls)| (target, controls.enable))
        .collect())
}
