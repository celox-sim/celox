//! Sequential user-defined primitives (IEEE 1800-2023 29.6–29.7).
//!
//! An instance of a sequential UDP keeps its state in a variable of the
//! scope, which a continuous assignment of the instance's delay drives its
//! output with (see `comb_process`), and the previous value of each input
//! in another, so that a change of an input is an edge of that input. A
//! process snapshots the normalized initial values of its inputs and, each
//! time an input changes, takes each input that changed, in the order of the
//! inputs, and sets the state to the next state of
//! the first level-sensitive table entry that matches, else of the first
//! edge-sensitive entry whose edge is that change, else to x (29.6.3,
//! 29.7). The state starts with the initial value of the UDP, or x (29.5).
use super::*;
use crate::procedural::{EventEdge, EventItemBase, LoopKind};
use celox_sv_syntax::{LogicGate, LogicGateInstance, Primitive};

/// Process site for each sequential UDP instance.
pub(super) const SEQUENTIAL_PROCESS: &str = "user-defined primitive";

/// The UDP that the gate kind `kind` names, if any.
pub(super) fn primitive<'a>(
    native: &'a celox_sv_syntax::Declarations,
    kind: &str,
) -> Option<&'a Primitive> {
    native
        .primitives
        .iter()
        .find(|primitive| primitive.name.value() == kind)
}

/// The name of the instance, or of an unnamed one by where it is.
pub(super) fn base(gate: &LogicGate, instance: &LogicGateInstance, index: usize) -> String {
    // `%` starts no identifier of the source (see `continuous_delays`).
    let name = match &instance.name {
        Some(name) => format!("%{}", instances::normalize_identifier(&name.spelling)),
        None => format!("%{}${}", gate.kind, instance.tokens.start),
    };
    format!("{name}${index}")
}

/// The variable that holds the state of `instance`.
pub(super) fn state_name(base: &str) -> String {
    format!("{base}$state")
}

pub(super) fn delayed_name(base: &str) -> String {
    format!("{base}$delayed")
}

fn previous_name(base: &str, input: usize) -> String {
    format!("{base}$input{input}")
}

pub(super) fn signals(
    base: &str,
    primitive: &Primitive,
    delayed: bool,
    selected: Option<&str>,
    signals: &mut Vec<Signal>,
) {
    let mut add = |name| {
        if selected.is_none_or(|selected| selected == name) {
            signals.push(Signal::new(name, Type::new(TypeKind::Logic)));
        }
    };
    if primitive.sequential {
        add(state_name(base));
        for input in 0..primitive.ports.len().saturating_sub(1) {
            add(previous_name(base, input));
        }
    }
    if delayed {
        add(delayed_name(base));
    }
}

/// Scalar ports of each UDP, ordered from the right-hand instance index
/// (IEEE 1800-2023 29.8 and 28.3.6).
pub(super) fn inputs(
    gate: &LogicGate,
    instance: &LogicGateInstance,
    count: usize,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dimensions: &PackedDimensions,
) -> Converted<Vec<Vec<Expr>>> {
    let mut lanes = Vec::new();
    instances::reserve_instances(&mut lanes, count)?;
    lanes.resize_with(count, Vec::new);
    for &id in instance.terminals.iter().skip(1) {
        let value = expression_binding::value(id, tree.declarations(), tree, session, dimensions)?;
        let width = expr_static_width(tree, &value, dimensions);
        match width {
            Some(1) => {
                for lane in &mut lanes {
                    lane.push(value.clone());
                }
            }
            Some(width) if width == count => {
                // Normalize a terminal with an ascending or offset range before selecting its bit.
                let vector = Expr::Resize {
                    expr: Box::new(value),
                    width,
                    signed: false,
                };
                for (index, lane) in lanes.iter_mut().enumerate() {
                    let bit = ConstExpr::Literal(index.to_string());
                    lane.push(Expr::Select {
                        expr: Box::new(vector.clone()),
                        msb: bit.clone(),
                        lsb: bit,
                        signed: false,
                    });
                }
            }
            _ => return Err(comb_process::gate_width_error(gate, count, width)),
        }
    }
    Ok(lanes)
}

fn is(value: &Expr, bit: &str) -> Expr {
    Expr::Binary {
        left: Box::new(value.clone()),
        op: BinaryOp::EqCase,
        right: Box::new(Expr::Literal(bit.into())),
    }
}

fn or(left: Expr, right: Expr) -> Expr {
    Expr::Binary {
        left: Box::new(left),
        op: BinaryOp::LogicOr,
        right: Box::new(right),
    }
}

fn and(left: Expr, right: Expr) -> Expr {
    Expr::Binary {
        left: Box::new(left),
        op: BinaryOp::LogicAnd,
        right: Box::new(right),
    }
}

/// Whether `value` is neither 0 nor 1: x, or z, which a UDP takes as x
/// (29.3.5).
fn unknown(value: &Expr) -> Expr {
    Expr::Unary {
        op: UnaryOp::LogicNot,
        expr: Box::new(or(is(value, "1'b0"), is(value, "1'b1"))),
    }
}

/// Whether `value` matches level symbol `symbol` (Table 29-1); `None` for
/// `?`, which matches any value.
pub(super) fn level(symbol: &str, value: &Expr) -> Option<Expr> {
    match symbol {
        "0" => Some(is(value, "1'b0")),
        "1" => Some(is(value, "1'b1")),
        "b" => Some(or(is(value, "1'b0"), is(value, "1'b1"))),
        "x" => Some(unknown(value)),
        _ => None,
    }
}

/// Whether the change of an input from `previous` to `current` is the edge
/// `symbol` (Table 29-1).
fn edge(symbol: &str, previous: &Expr, current: &Expr) -> Expr {
    let changed = Expr::Binary {
        left: Box::new(previous.clone()),
        op: BinaryOp::NeCase,
        right: Box::new(current.clone()),
    };
    let levels = |from: &str, to: &str| {
        [
            level(from, previous),
            level(to, current),
            Some(changed.clone()),
        ]
        .into_iter()
        .flatten()
        .reduce(and)
        .expect("a change is a condition")
    };
    match symbol {
        "r" => levels("0", "1"),
        "f" => levels("1", "0"),
        "p" => or(or(levels("0", "1"), levels("0", "x")), levels("x", "1")),
        "n" => or(or(levels("1", "0"), levels("1", "x")), levels("x", "0")),
        "*" => changed,
        _ => {
            let symbols: Vec<char> = symbol
                .trim_start_matches('(')
                .trim_end_matches(')')
                .chars()
                .collect();
            levels(&symbols[0].to_string(), &symbols[1].to_string())
        }
    }
}

/// `value` as 0, 1 or x.
fn normalized(value: &Expr) -> Expr {
    Expr::Mux {
        condition: Box::new(is(value, "1'b0")),
        then_expr: Box::new(Expr::Literal("1'b0".into())),
        else_expr: Box::new(Expr::Mux {
            condition: Box::new(is(value, "1'b1")),
            then_expr: Box::new(Expr::Literal("1'b1".into())),
            else_expr: Box::new(Expr::Literal("1'bx".into())),
        }),
    }
}

fn is_level(symbol: &str) -> bool {
    matches!(symbol, "0" | "1" | "x" | "?" | "b")
}

/// The statements of the process of instance `instance` of sequential UDP
/// `primitive`, whose inputs are `inputs`.
pub(super) fn process(
    primitive: &Primitive,
    base: &str,
    inputs: Vec<Expr>,
    initial: Expr,
) -> Vec<Stmt> {
    let state = Expr::Ident(state_name(base));
    let previous: Vec<Expr> = (0..inputs.len())
        .map(|input| Expr::Ident(previous_name(base, input)))
        .collect();
    let assign = |name: String, rhs: Expr| Stmt::Assign {
        lhs: LValue::Ident(name),
        rhs,
        nonblocking: false,
    };
    let wait = Stmt::WaitEvent(
        inputs
            .iter()
            .map(|input| EventItemBase {
                edge: EventEdge::Any,
                expr: input.clone(),
                iff: None,
            })
            .collect(),
    );
    // A UDP takes z as x (29.3.5): the process compares and keeps inputs
    // as 0, 1 or x, so a change between z and x is none.
    let inputs: Vec<Expr> = inputs.iter().map(normalized).collect();
    let mut body = Vec::new();
    for (changed, input) in inputs.iter().enumerate() {
        // The inputs before this one have their new values, the ones after
        // it their old values: the changes take effect one at a time.
        let values: Vec<&Expr> = (0..inputs.len())
            .map(|other| {
                if other <= changed {
                    &inputs[other]
                } else {
                    &previous[other]
                }
            })
            .collect();
        let entries = primitive
            .rows
            .iter()
            .filter(|row| row.inputs.iter().all(|symbol| is_level(symbol)))
            .chain(
                primitive
                    .rows
                    .iter()
                    .filter(|row| !is_level(&row.inputs[changed])),
            );
        let mut next = Expr::Literal("1'bx".into());
        let entries: Vec<_> = entries.collect();
        for row in entries.into_iter().rev() {
            let condition = row
                .inputs
                .iter()
                .enumerate()
                .filter_map(|(position, symbol)| {
                    if is_level(symbol) {
                        level(symbol, values[position])
                    } else {
                        Some(edge(symbol, &previous[changed], input))
                    }
                })
                .chain(
                    row.state
                        .as_deref()
                        .and_then(|symbol| level(symbol, &state)),
                )
                .reduce(and);
            let value = match row.output.as_str() {
                "0" => Expr::Literal("1'b0".into()),
                "1" => Expr::Literal("1'b1".into()),
                "-" => state.clone(),
                _ => Expr::Literal("1'bx".into()),
            };
            next = match condition {
                Some(condition) => Expr::Mux {
                    condition: Box::new(condition),
                    then_expr: Box::new(value),
                    else_expr: Box::new(next),
                },
                None => value,
            };
        }
        body.push(Stmt::If {
            condition: Expr::Binary {
                left: Box::new(input.clone()),
                op: BinaryOp::NeCase,
                right: Box::new(previous[changed].clone()),
            },
            then_body: vec![
                assign(state_name(base), next),
                assign(previous_name(base, changed), input.clone()),
            ],
            else_body: Vec::new(),
        });
    }
    // Snapshot the normalized initial input values before entering the loop so
    // constant and declaration-initialized inputs do not synthesize fake
    // transitions at time 0 (IEEE 1800-2023 29.5, 29.6.3, 6.8). Keep `wait`
    // at the end of the loop body so module-path driver analysis can inspect
    // the UDP's input event list; on the initial iteration every `input !==
    // previous` guard is false and control suspends directly at `wait`.
    body.push(wait);
    let mut stmts = vec![assign(state_name(base), initial)];
    stmts.extend(
        inputs
            .iter()
            .enumerate()
            .map(|(index, input)| assign(previous_name(base, index), input.clone())),
    );
    stmts.push(Stmt::Loop {
        kind: LoopKind::Forever,
        init: Vec::new(),
        condition: None,
        step: Vec::new(),
        body,
    });
    stmts
}
