//! Clocking blocks (IEEE 1800-2023 clause 14).
//!
//! A clocking block `cb` declares in its scope:
//! - `cb`, an event that the block's process triggers in the Observed region
//!   of each time slot in which its clocking event occurs: the clocking
//!   block event that `@(cb)` waits for (14.10);
//! - [`marker`], one more than the time of the latest clocking event, 0
//!   before the first; it also tells that `cb` names a clocking block;
//! - [`edge_marker`] for each distinct output skew edge, toggled
//!   on every occurrence, including later edges in the same time slot.
//! - [`input_edge_stamp`] for each distinct input skew edge,
//!   indicating the time slot in which to capture its value.
//! - [`edge_sample`] for each input with an edge skew, holding
//!   the value at the last such edge for the next clocking event.
//! - A private variable for each output of a net, driving it
//!   continuously and initially contributing high impedance (14.16);
//! - [`sampled`] for each input or inout clockvar: the value the block
//!   sampled at its latest clocking event (14.13);
//! - [`skewed`] for each input of a delay skew: the signal delayed by the
//!   skew, which a process of its own assigns with nonblocking assignments
//!   of that delay at each change of the signal, so that in the Observed
//!   region of a slot it holds the signal's final value of the slot the skew
//!   earlier;
//! - [`drives_issued`] and [`drives_matured`], the counts of the
//!   synchronous drives executed between clocking events and of those of
//!   them that matured, which keep their order (14.16.2).
//!
//! The process of the block waits for the clocking event, records its time,
//! publishes its inputs together once all samples are available, and
//! triggers `cb` in the Observed region (14.10, 14.13). A block with only
//! `#1step` inputs already has all its samples at the clocking event.
//!
//! An unnamed default block supplies the event for cycle delays (14.11).
//! An unnamed global block identifies the clock for sampled-value functions
//! (16.9.4).
use super::*;
use crate::procedural::{EventEdge, EventItemBase, LoopKind};
use celox_sv_syntax::{
    ClockingDeclaration, ClockingDirection, ClockingId, ClockingItem, ClockingKind, ClockingSkew,
    SkewDelay,
};

/// When an input clockvar samples its signal (14.4, 14.13).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum InputSkew {
    /// `#1step`: the value at the end of the previous time slot.
    Step,
    /// `#0`: the value in the Observed region of the clocking event's slot.
    Zero,
    /// A delay, in the time unit of the clocking block's scope: the value at
    /// the end of the time slot the delay before the clocking event.
    Delay(celox_sv_syntax::ExprId),
    /// Sample at a designated edge preceding the clocking event,
    /// optionally skewed even earlier by a delay.
    Edge {
        edge: EventEdge,
        delay: Option<SkewDelay>,
    },
}

impl InputSkew {
    pub(super) fn delay(self) -> Option<celox_sv_syntax::ExprId> {
        match self {
            Self::Delay(value)
            | Self::Edge {
                delay: Some(SkewDelay::Value(value)),
                ..
            } => Some(value),
            _ => None,
        }
    }
}

/// The edge, if any, and the delay after it that specify the output
/// time of a clockvar (14.3, 14.4, 14.16). An omitted skew is #0.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(super) struct OutputSkew {
    edge: Option<EventEdge>,
    pub(super) delay: Option<SkewDelay>,
}

/// A skew evaluated in the scope of the clocking declaration, before
/// a port or a virtual interface imports it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct OutputTiming {
    pub(super) edge: Option<EventEdge>,
    pub(super) ticks: u64,
}

/// A clockvar of a clocking block.
#[derive(Clone, Debug)]
pub(super) struct Clockvar {
    pub(super) name: String,
    /// The signal connected to this clockvar, which can have a different
    /// name in the block (IEEE 1800-2023 14.5).
    pub(super) signal: String,
    /// Output operands in order from the least significant end (14.5).
    leaves: Vec<OutputLeaf>,
    pub(super) expression: Option<celox_sv_syntax::ExprId>,
    pub(super) input: Option<InputSkew>,
    pub(super) output: Option<OutputSkew>,
}

/// A net receives a continuous assignment from a private variable (14.16).
/// Its type and range match the net, so the same selects apply to both.
#[derive(Clone, Debug)]
pub(super) struct OutputLeaf {
    expression: Option<celox_sv_syntax::ExprId>,
    signal: String,
    driver: Option<String>,
}

impl OutputLeaf {
    pub(super) fn target(&self) -> &str {
        self.driver.as_deref().unwrap_or(&self.signal)
    }

    /// Restrict the continuous driver to the connected bits too. Bits
    /// outside a slice must have no driver, even on an unresolved net.
    pub(super) fn net_assignment(
        &self,
        tree: &AnalysisContext<'_>,
        session: &mut Session,
        dims: &PackedDimensions,
    ) -> Converted<Assignment> {
        let lhs = match self.expression {
            Some(id) => {
                expression_binding::net_lvalue(id, tree.declarations(), tree, session, dims)?
            }
            None => LValue::Ident(self.signal.clone()),
        };
        let driver = Expr::Ident(self.target().to_owned());
        let rhs = statements::expr_from_selection(tree, &session.types, driver, &lhs, dims);
        Ok(Assignment::new(lhs, rhs))
    }
}

impl Clockvar {
    pub(super) fn driven_signal(&self) -> &str {
        match self.leaves.as_slice() {
            [leaf] if self.expression.is_none() => leaf.target(),
            // A select or concatenation has its own type. Distribute
            // the drive to the actual targets only after sizing it.
            _ => &self.signal,
        }
    }

    pub(super) fn drivers(&self) -> impl Iterator<Item = &OutputLeaf> {
        self.leaves.iter().filter(|leaf| leaf.driver.is_some())
    }

    pub(super) fn output_members(&self) -> impl Iterator<Item = String> {
        self.leaves.iter().map(|leaf| leaf.target().to_owned())
    }
}

/// Find the nets of the scope before binding the clocking declaration.
/// Both the module and its interface signature need the driver's name.
fn output_nets(native: &celox_sv_syntax::Declarations, id: ClockingId) -> HashSet<String> {
    use celox_sv_syntax::{BodyItemKind, PortKind};
    let mut nets = HashSet::default();
    let Some(unit) = native.all_units().find(|unit| {
        crate::source_tree::unit_items(unit, native).any(|item| {
            matches!(native.body_item(item).kind, BodyItemKind::Clocking(block) if block == id)
        })
    }) else {
        return nets;
    };
    let mut direction = PortDirection::Unspecified;
    let mut variable = false;
    for port in &unit.ports {
        if let Some(dir) = port.direction {
            direction = type_binding::port_direction(dir);
        }
        variable = declarations::port_variable(native, port, direction, variable);
        if !variable && let PortKind::Named(name) = &port.kind {
            nets.insert(instances::normalize_identifier(&name.spelling));
        }
    }
    for item in crate::source_tree::unit_items(unit, native) {
        if let BodyItemKind::Net(net) = native.body_item(item).kind {
            nets.extend(
                native
                    .net_declaration(net)
                    .variables
                    .iter()
                    .map(|var| instances::normalize_identifier(&var.name.spelling)),
            );
        }
    }
    nets
}

/// A clocking block, as far as Celox supports one.
#[derive(Clone, Debug)]
pub(super) struct Block<'a> {
    pub(super) name: String,
    pub(super) declaration: &'a ClockingDeclaration,
    pub(super) vars: Vec<Clockvar>,
}

pub(super) fn net_driver(block: &str, var: &str, index: usize) -> String {
    format!("%netdrive${}${}${index}", component(block), component(var))
}

impl Block<'_> {
    /// A hierarchical target's net kind becomes known when its path
    /// binds, after lexical discovery of the clocking block. Recover the
    /// private drivers declared at that point for all subsequent uses.
    pub(super) fn bind_drivers(&mut self, declared: impl Fn(&str) -> bool) {
        for var in &mut self.vars {
            for (index, leaf) in var.leaves.iter_mut().enumerate() {
                if leaf.expression.is_some() && leaf.driver.is_none() {
                    let name = net_driver(&self.name, &var.name, index);
                    if declared(&name) {
                        leaf.driver = Some(name);
                    }
                }
            }
        }
    }
}

/// The sampling process publishes these variables and the event together.
/// Port views must see them in the same scheduler region (14.13).
pub(super) fn is_sample_or_marker(name: &str) -> bool {
    name.starts_with("%clocking$")
}

/// Each port that issues synchronous drives takes its turn from the
/// same writable pair of counters in the interface instance (14.16.2).
pub(super) fn is_drive_counter(name: &str) -> bool {
    name.starts_with("%drives_issued$") || name.starts_with("%drives_matured$")
}

/// Keep identifier boundaries in private names. A simple identifier
/// can contain `$` and an escaped one can also contain `%` (5.6.1).
/// Keep the common case unchanged, including in waveform dumps.
fn component(name: &str) -> std::borrow::Cow<'_, str> {
    if name.contains(['$', '%']) {
        std::borrow::Cow::Owned(name.replace('%', "%25").replace('$', "%24"))
    } else {
        std::borrow::Cow::Borrowed(name)
    }
}

/// The variable that holds one more than the time of the latest clocking
/// event of clocking block `block`.
pub(super) fn marker(block: &str) -> String {
    // `%` starts no identifier of the source (see `continuous_delays`).
    format!("%clocking${}", component(block))
}

/// The count of the synchronous drives through clocking block `block` that
/// were executed between its clocking events, each of which takes the count
/// before it as its turn (see `procedural::synchronous_drives`).
pub(super) fn drives_issued(block: &str) -> String {
    format!("%drives_issued${block}")
}

/// The count of those drives that have matured: the turn of the next one.
pub(super) fn drives_matured(block: &str) -> String {
    format!("%drives_matured${block}")
}

/// The variable that holds the sampled value of input clockvar `var` of
/// clocking block `block`.
pub(super) fn sampled(block: &str, var: &str) -> String {
    format!("%clocking${}${}", component(block), component(var))
}

/// The variable that holds the signal of input clockvar `var` of clocking
/// block `block` delayed by its input skew.
pub(super) fn skewed(block: &str, var: &str) -> String {
    format!("%clocking${}${}$skew", component(block), component(var))
}

fn invalid(text: impl Into<String>) -> AnalyzerError {
    AnalyzerError::InvalidClocking(text.into())
}

/// The skew `skew` as an input skew.
fn input_skew(skew: &ClockingSkew, native: &celox_sv_syntax::Declarations) -> Converted<InputSkew> {
    if let Some(edge) = skew_edge(skew)? {
        return Ok(InputSkew::Edge {
            edge,
            delay: skew
                .delay
                .filter(|delay| !matches!(delay, SkewDelay::Value(value) if zero(*value, native))),
        });
    }
    match skew.delay {
        Some(SkewDelay::Step) => Ok(InputSkew::Step),
        Some(SkewDelay::Value(value)) if zero(value, native) => Ok(InputSkew::Zero),
        Some(SkewDelay::Value(value)) => Ok(InputSkew::Delay(value)),
        None => Err(unsupported("clocking input skew without a delay or edge")),
    }
}

fn skew_edge(skew: &ClockingSkew) -> Converted<Option<EventEdge>> {
    use celox_sv_syntax::TimingEdge;
    Ok(match skew.edge {
        Some(TimingEdge::Pos) => Some(EventEdge::Pos),
        Some(TimingEdge::Neg) => Some(EventEdge::Neg),
        Some(TimingEdge::Both) => Some(EventEdge::Both),
        Some(TimingEdge::Any) => return Err(unsupported("clocking skew without an edge")),
        None => None,
    })
}

/// The skew `skew` as an output skew.
fn output_skew(
    skew: &ClockingSkew,
    native: &celox_sv_syntax::Declarations,
) -> Converted<OutputSkew> {
    let edge = skew_edge(skew)?;
    let delay = match skew.delay {
        Some(SkewDelay::Value(value)) if zero(value, native) => None,
        other => other,
    };
    Ok(OutputSkew { edge, delay })
}

/// Whether expression `value` is the literal 0.
fn zero(value: celox_sv_syntax::ExprId, native: &celox_sv_syntax::Declarations) -> bool {
    let value = expression_binding::ungroup(value, native);
    matches!(&native.expression(value).kind, celox_sv_syntax::ExprKind::Literal(text)
        if text.chars().all(|c| c == '0' || c == '_'))
}

/// The default clocking block needs an event even without a source name.
fn block_name(declaration: &ClockingDeclaration) -> Option<String> {
    if let Some(name) = &declaration.name {
        return Some(instances::normalize_identifier(&name.spelling));
    }
    (declaration.kind == ClockingKind::Block { default: true })
        .then(|| "%default_clocking".to_owned())
}

/// The default clocking event declared directly in `unit`, if any.
fn unit_default_event(
    unit: &celox_sv_syntax::Unit,
    native: &celox_sv_syntax::Declarations,
) -> Option<String> {
    for item in crate::source_tree::unit_items(unit, native) {
        if let celox_sv_syntax::BodyItemKind::Clocking(id) = native.body_item(item).kind {
            let declaration = native.clocking(id);
            if matches!(
                declaration.kind,
                ClockingKind::Block { default: true } | ClockingKind::DefaultReference
            ) && let Some(name) = block_name(declaration)
            {
                return Some(name);
            }
        }
    }
    None
}

/// The immediately enclosing module, interface, program or package containing `unit`.
fn enclosing_unit<'a>(
    native: &'a celox_sv_syntax::Declarations,
    unit: &'a celox_sv_syntax::Unit,
) -> Option<&'a celox_sv_syntax::Unit> {
    native
        .all_units()
        .filter(|candidate| {
            !std::ptr::eq(*candidate, unit)
                && candidate.tokens.start <= unit.tokens.start
                && unit.tokens.end <= candidate.tokens.end
        })
        .min_by_key(|candidate| candidate.tokens.end - candidate.tokens.start)
}

/// The default is lexical. A reference and a default declaration select
/// the same event, and nested modules/interfaces/programs inherit their
/// enclosing scope's default clocking declaration (14.12).
pub(super) fn default_event(tree: &AnalysisContext<'_>) -> Converted<String> {
    let native = tree.declarations();
    let root = tree.root_unit()?;
    if let Some(name) = unit_default_event(root, native) {
        return Ok(name);
    }
    let mut current = root;
    while let Some(parent) = enclosing_unit(native, current) {
        if matches!(
            parent.kind,
            celox_sv_syntax::UnitKind::Module
                | celox_sv_syntax::UnitKind::Interface
                | celox_sv_syntax::UnitKind::Program
        ) && let Some(event) = unit_default_event(parent, native)
        {
            let owner = instances::normalize_identifier(&parent.name.spelling);
            let path = format!("{owner}.{event}");
            if let Some(bound) = scope::imported(tree).interface_members.get(&path) {
                return Ok(bound.clone());
            }
            return Err(AnalyzerError::HierarchicalReference {
                path,
                components: vec![owner, event],
                interface: None,
            });
        }
        current = parent;
    }
    Err(invalid(
        "a cycle delay requires a default clocking block (IEEE 1800-2023 14.11)",
    ))
}

/// The clocking block that clocking declaration `id` declares, checked
/// against the rules of clause 14 and the subset Celox supports; `None` for
/// a declaration that declares nothing a design can refer to (see the
/// module documentation).
pub(super) fn block(
    native: &celox_sv_syntax::Declarations,
    id: ClockingId,
) -> Converted<Option<Block<'_>>> {
    let declaration = native.clocking(id);
    // A generate construct makes a scope of each of its blocks (27.5).
    let tokens = declaration.tokens;
    if native.body_items.iter().any(|item| {
        matches!(
            item.kind,
            celox_sv_syntax::BodyItemKind::Block { .. }
                | celox_sv_syntax::BodyItemKind::Conditional { .. }
                | celox_sv_syntax::BodyItemKind::Case { .. }
                | celox_sv_syntax::BodyItemKind::Loop { .. }
        ) && item.tokens.start <= tokens.start
            && tokens.end <= item.tokens.end
    }) {
        return Err(unsupported("clocking block in a generate block"));
    }
    if declaration.kind == ClockingKind::DefaultReference {
        return Ok(None);
    }
    let Some(name) = block_name(declaration) else {
        return match declaration.kind {
            ClockingKind::Block { default: false } => Err(invalid(
                "only a default clocking block may be unnamed (IEEE 1800-2023 14.3)",
            )),
            _ => Ok(None),
        };
    };
    // Unless specified, inputs sample at #1step and outputs drive at #0
    // (14.3).
    let mut default_input = InputSkew::Step;
    let mut default_output = OutputSkew::default();
    for item in &declaration.items {
        if let ClockingItem::DefaultSkew { input, output, .. } = item {
            if let Some(input) = input {
                default_input = input_skew(input, native)?;
            }
            if let Some(output) = output {
                default_output = output_skew(output, native)?;
            }
        }
    }
    let mut vars: Vec<Clockvar> = Vec::new();
    let mut nets = None;
    let mut is_net = |name: &str| {
        nets.get_or_insert_with(|| output_nets(native, id))
            .contains(name)
    };
    for item in &declaration.items {
        let (direction, signals) = match item {
            ClockingItem::DefaultSkew { .. } => continue,
            ClockingItem::Assertion { .. } => {
                return Err(unsupported(
                    "property, sequence or let declaration in a clocking block",
                ));
            }
            ClockingItem::Signals {
                direction, signals, ..
            } => (direction, signals),
        };
        let input = |skew: &Option<ClockingSkew>| match skew {
            Some(skew) => input_skew(skew, native),
            None => Ok(default_input),
        };
        let output = |skew: &Option<ClockingSkew>| match skew {
            Some(skew) => output_skew(skew, native),
            None => Ok(default_output),
        };
        let (input, output) = match direction {
            ClockingDirection::Input(skew) => (Some(input(skew)?), None),
            ClockingDirection::Output(skew) => (None, Some(output(skew)?)),
            ClockingDirection::InputOutput(input_skew, output_skew) => {
                (Some(input(input_skew)?), Some(output(output_skew)?))
            }
            ClockingDirection::Inout => (Some(default_input), Some(default_output)),
        };
        for signal in signals {
            let var = instances::normalize_identifier(&signal.name.spelling);
            let mut expression = None;
            let target = if let Some(expr) = signal.expression {
                let root = expression_binding::ungroup(expr, native);
                if let celox_sv_syntax::ExprKind::Name(id) = &native.expression(root).kind {
                    instances::normalize_identifier(&id.spelling)
                } else {
                    // The connection gives the clockvar its type. An input
                    // samples the live expression. An output distributes its
                    // saved drive across the corresponding leaves (14.5).
                    expression = Some(expr);
                    format!("%clockexpr${}${}", component(&name), component(&var))
                }
            } else {
                var.clone()
            };
            if vars.iter().any(|known| known.name == var) {
                return Err(invalid(format!(
                    "clockvar `{var}` declared twice in clocking block `{name}`"
                )));
            }
            let mut leaves = Vec::new();
            if output.is_some() {
                leaves = output_leaves(&var, &target, expression, native)?;
                for (index, leaf) in leaves.iter_mut().enumerate() {
                    if is_net(&leaf.signal) {
                        // Keep even repeated occurrences of the same net
                        // independent, including overlapping slices.
                        leaf.driver = Some(net_driver(&name, &var, index));
                    }
                }
            }
            let clockvar = Clockvar {
                leaves,
                name: var,
                signal: target,
                expression,
                input,
                output,
            };
            vars.push(clockvar);
        }
    }
    Ok(Some(Block {
        name,
        declaration,
        vars,
    }))
}

/// Whether an assertion uses the event of its scope's global clock (16.9.4).
pub(super) fn is_global_event(
    tree: &AnalysisContext<'_>,
    event: celox_sv_syntax::TimingControlId,
    dimensions: &PackedDimensions,
) -> Converted<bool> {
    let native = tree.declarations();
    if native.clockings.is_empty() {
        return Ok(false);
    }
    let unit = tree.root_unit()?;
    let words = |event| {
        native
            .token_slice()
            .range(native.timing_control(event).tokens.range())
            .filter(|token| !token.is_trivia())
            .map(|token| token.identifier().unwrap_or(token.text))
    };
    // An identically spelled event in a generate scope can refer to a
    // different variable than the clock in the module declaration.
    if dimensions
        .generate_shadowed
        .as_ref()
        .is_some_and(|names| words(event).any(|word| names.contains(word)))
    {
        return Ok(false);
    }
    Ok(crate::source_tree::unit_items(unit, native).any(|item| {
        let celox_sv_syntax::BodyItemKind::Clocking(id) = native.body_item(item).kind else {
            return false;
        };
        let declaration = native.clocking(id);
        declaration.kind == ClockingKind::Global
            && declaration
                .event
                .is_some_and(|global| words(global).eq(words(event)))
    }))
}

/// Check clocking declaration `id` against the other clocking declarations
/// of the scope being analyzed: one default clocking (14.12) and one global
/// clocking (14.14) at most, and a default clocking specification names a
/// clocking block of the scope.
pub(super) fn check_scope(tree: &AnalysisContext<'_>, id: ClockingId) -> Converted<()> {
    let native = tree.declarations();
    let declarations: Vec<&ClockingDeclaration> =
        crate::source_tree::unit_items(tree.root_unit()?, native)
            .filter_map(|item| match native.body_item(item).kind {
                celox_sv_syntax::BodyItemKind::Clocking(id) => Some(native.clocking(id)),
                _ => None,
            })
            .collect();
    let count = |default: bool| {
        declarations
            .iter()
            .filter(|declaration| match declaration.kind {
                ClockingKind::Block { default: true } | ClockingKind::DefaultReference => default,
                ClockingKind::Global => !default,
                ClockingKind::Block { default: false } => false,
            })
            .count()
    };
    if count(true) > 1 {
        return Err(invalid(
            "more than one default clocking in a scope (IEEE 1800-2023 14.12)",
        ));
    }
    if count(false) > 1 {
        return Err(invalid(
            "more than one global clocking declaration in a scope (IEEE 1800-2023 14.14)",
        ));
    }
    let declaration = native.clocking(id);
    if declaration.kind == ClockingKind::DefaultReference
        && let Some(name) = &declaration.name
    {
        let name = instances::normalize_identifier(&name.spelling);
        if !declarations.iter().any(|other| {
            other.kind == (ClockingKind::Block { default: false })
                && other
                    .name
                    .as_ref()
                    .is_some_and(|other| instances::normalize_identifier(&other.spelling) == name)
        }) {
            return Err(invalid(format!(
                "default clocking `{name}` names no clocking block of the scope (IEEE 1800-2023 14.12)"
            )));
        }
    }
    Ok(())
}

/// An unpacked structure has one storage location per leaf (7.2).
/// Keep the member path on every stage of the input skew, including
/// the private captures. The block still publishes one event (14.13).
pub(super) struct InputSignal {
    pub(super) skew: InputSkew,
    source: String,
    target: String,
    delayed: String,
    captured: String,
}

pub(super) fn input_signals(
    block: &Block<'_>,
    dimensions: &PackedDimensions,
    table: &semantic_types::TyTable,
) -> Vec<InputSignal> {
    let mut inputs = Vec::new();
    for var in &block.vars {
        let Some(skew) = var.input else { continue };
        let target = sampled(&block.name, &var.name);
        let delayed = skewed(&block.name, &var.name);
        let captured = edge_sample(&block.name, &var.name);
        if let Some(record) = dimensions
            .get(&target)
            .and_then(|ty| ty.unpacked_struct_in(table))
        {
            for leaf in record.leaves() {
                inputs.push(InputSignal {
                    skew,
                    source: leaf.name(&var.signal),
                    target: leaf.name(&target),
                    delayed: leaf.name(&delayed),
                    captured: leaf.name(&captured),
                });
            }
        } else {
            inputs.push(InputSignal {
                skew,
                source: var.signal.clone(),
                target,
                delayed,
                captured,
            });
        }
    }
    inputs
}

/// The type of the variable that holds the sampled values of a clockvar
/// whose signal has type `ty`.
fn sample_type(ty: &Type) -> Type {
    let mut ty = ty.clone();
    if ty.kind() == TypeKind::Implicit {
        ty.kind = TypeKind::Logic;
    }
    ty
}

/// One toggle per distinct output edge, shared by all the block's
/// ports. The client need not have access to the raw clock signal.
pub(super) fn edge_marker(block: &str, edge: EventEdge) -> String {
    format!("%clocking${}%edge{edge:?}", component(block))
}

fn output_edges(block: &Block<'_>) -> impl Iterator<Item = EventEdge> {
    [EventEdge::Pos, EventEdge::Neg, EventEdge::Both]
        .into_iter()
        .filter(|&edge| {
            block
                .vars
                .iter()
                .any(|var| var.output.and_then(|s| s.edge) == Some(edge))
        })
}

/// Input sampling needs the whole time slot of an edge (14.13).
/// An output waiting on that same edge uses the toggle above.
fn input_edge_stamp(block: &str, edge: EventEdge) -> String {
    format!("%clocking${}%inputEdge{edge:?}", component(block))
}

/// Capture kept independently of the block's published inputs.
fn edge_sample(block: &str, var: &str) -> String {
    format!("%clocking${}%input${}", component(block), component(var))
}

fn input_edges(block: &Block<'_>) -> impl Iterator<Item = EventEdge> {
    [EventEdge::Pos, EventEdge::Neg, EventEdge::Both]
        .into_iter()
        .filter(|&edge| {
            block
                .vars
                .iter()
                .any(|var| matches!(var.input, Some(InputSkew::Edge { edge: e, .. }) if e == edge))
        })
}

fn edge_process(events: Vec<EventItemBase<Expr>>, action: Stmt) -> Stmt {
    Stmt::Loop {
        kind: LoopKind::Forever,
        init: Vec::new(),
        condition: None,
        step: Vec::new(),
        body: vec![Stmt::WaitEvent(events), action],
    }
}

/// An edge skew may differ from the clocking event that publishes
/// samples and counts cycles.
pub(super) fn edge_processes(
    block: &Block<'_>,
    wait: &Stmt,
    inputs: &[InputSignal],
) -> Converted<Vec<Stmt>> {
    let mut processes = Vec::new();
    let event = |edge| {
        let unsupported_clock =
            || unsupported("edge skew requires a simple clock signal (IEEE 1800-2023 14.3)");
        let Stmt::WaitEvent(items) = wait else {
            return Err(unsupported_clock());
        };
        let [item] = items.as_slice() else {
            return Err(unsupported_clock());
        };
        if !matches!(item.expr, Expr::Ident(_)) || item.iff.is_some() {
            return Err(unsupported_clock());
        }
        Ok(vec![EventItemBase {
            edge,
            expr: item.expr.clone(),
            iff: None,
        }])
    };
    for edge in output_edges(block) {
        let marker = edge_marker(&block.name, edge);
        processes.push(edge_process(
            event(edge)?,
            assign(
                marker.clone(),
                Expr::Unary {
                    op: UnaryOp::LogicNot,
                    expr: Box::new(Expr::Ident(marker)),
                },
            ),
        ));
    }
    for edge in input_edges(block) {
        let stamp = input_edge_stamp(&block.name, edge);
        processes.push(edge_process(
            event(edge)?,
            assign(stamp.clone(), timestamp()),
        ));
        // The preceding edge's Postponed value includes changes
        // later in its time slot, even Re-NBA drives (14.13). A change
        // outside that slot leaves this capture undisturbed.
        let changed = |name| EventItemBase {
            edge: EventEdge::Any,
            expr: Expr::Ident(name),
            iff: None,
        };
        let mut events = vec![changed(stamp.clone())];
        let mut samples = Vec::new();
        let mut watched = HashSet::default();
        for var in inputs {
            if let InputSkew::Edge {
                edge: selected,
                delay,
            } = var.skew
                && selected == edge
            {
                let value = match delay {
                    Some(SkewDelay::Step) => prior_sample(var.source.clone()),
                    Some(SkewDelay::Value(_)) => Expr::Ident(var.delayed.clone()),
                    None => Expr::Ident(var.source.clone()),
                };
                if let Expr::Ident(name) = &value
                    && watched.insert(name.clone())
                {
                    events.push(changed(name.clone()));
                }
                samples.push(assign(var.captured.clone(), value));
            }
        }
        if !samples.is_empty() {
            processes.push(edge_process(
                events,
                Stmt::If {
                    condition: occurred(stamp),
                    then_body: samples,
                    else_body: Vec::new(),
                },
            ));
        }
    }
    Ok(processes)
}

pub(super) fn timestamp_type() -> Type {
    let mut time = Type::new(TypeKind::Bit);
    time.packed_ranges.push(PackedRange::new(
        ConstExpr::Literal("64".into()),
        ConstExpr::Literal("0".into()),
    ));
    time
}

/// The variables of clocking declaration `block` (see the module
/// documentation), or the one `selected` names. Each clockvar names a port
/// of the scope, in `ports`, or a variable declared before the clocking
/// block, in `declared`.
pub(super) fn signals(
    block: &Block<'_>,
    selected: Option<&str>,
    ports: &[Port],
    declared: &[Signal],
    expressions: &HashMap<String, Type>,
    table: &mut semantic_types::TyTable,
) -> Converted<Vec<Signal>> {
    let event = classes::handle(table, events::CLASS);
    let mut signals = Vec::new();
    let mut push = |signal: Signal| {
        if selected.is_none_or(|selected| selected == signal.name) {
            signals.push(signal);
        }
    };
    push(Signal::new(block.name.clone(), event));
    push(Signal::new(marker(&block.name), timestamp_type()));
    for edge in output_edges(block) {
        push(Signal::new(
            edge_marker(&block.name, edge),
            Type::new(TypeKind::Bit),
        ));
    }
    for edge in input_edges(block) {
        push(Signal::new(
            input_edge_stamp(&block.name, edge),
            timestamp_type(),
        ));
    }
    let mut count = Type::new(TypeKind::Bit);
    count.packed_ranges.push(PackedRange::new(
        ConstExpr::Literal("63".into()),
        ConstExpr::Literal("0".into()),
    ));
    push(Signal::new(drives_issued(&block.name), count.clone()));
    push(Signal::new(drives_matured(&block.name), count));
    for var in &block.vars {
        for leaf in var.drivers() {
            let ty = expressions
                .get(leaf.target())
                .or_else(|| signal_type(&leaf.signal, ports, declared))
                .ok_or_else(|| unsupported("clocking output net declaration"))?;
            push(Signal::new(leaf.target().to_owned(), sample_type(ty)));
        }
        if var.expression.is_some() {
            // The declarations-only pass discovers the child instances
            // needed to resolve a hierarchical input. Only its private
            // sampling variables depend on that input's type.
            let Some(ty) = expressions.get(&var.signal) else {
                continue;
            };
            push(Signal::new(var.signal.clone(), ty.clone()));
        }
        let Some(input) = var.input else {
            continue;
        };
        let name = sampled(&block.name, &var.name);
        let skew = skewed(&block.name, &var.name);
        let delayed = input.delay().is_some();
        let captured = edge_sample(&block.name, &var.name);
        let edge = matches!(input, InputSkew::Edge { .. });
        if selected.is_some_and(|selected| {
            selected != name && (!delayed || selected != skew) && (!edge || selected != captured)
        }) {
            continue;
        }
        let ty = expressions.get(&var.signal).or_else(|| signal_type(&var.signal, ports, declared)).ok_or_else(|| {
            unsupported(format!(
                "clockvar `{}` of clocking block `{}` whose signal is not a port or a variable declared before the block",
                var.name, block.name
            ))
        })?;
        let record = ty.unpacked_struct_in(table);
        if let Some(record) = &record
            && (var.expression.is_some()
                || var.output.is_some()
                || !ty.unpacked_ranges().is_empty()
                || record.holds_container())
        {
            return Err(unsupported(format!(
                "clockvar `{}.{}` requires a directly connected unpacked structure input without containers",
                block.name, var.name
            )));
        }
        // A fixed array of integral elements already has contiguous
        // storage. Keep its unpacked dimensions on the snapshot so a
        // select uses the bounds of the original declaration (7.4, 14.13).
        if ty.container().is_some()
            || (!ty.unpacked_ranges().is_empty()
                && (ty.is_unpacked_union()
                    || !matches!(
                        ty.kind(),
                        TypeKind::Bit | TypeKind::Logic | TypeKind::Reg | TypeKind::Implicit
                    )))
        {
            return Err(unsupported(format!(
                "clockvar `{}.{}` of an unpacked array of non-integral elements or a container",
                block.name, var.name
            )));
        }
        let mut declare = |name: String, clocking_input| {
            let mut add = |mut signal: Signal| {
                signal.clocking_input = clocking_input;
                push(signal);
            };
            if let Some(record) = &record {
                for (base, ty) in unpacked_structs::aggregates(&name, ty) {
                    add(Signal::new(base, ty));
                }
                for leaf in record.leaves() {
                    add(Signal::new(leaf.name(&name), leaf.r#type));
                }
            } else {
                add(Signal::new(name, sample_type(ty)));
            }
        };
        if delayed {
            declare(skew, None);
        }
        if edge {
            declare(captured, None);
        }
        // Only the published input is already a clocking sample.
        declare(
            name,
            Some(match input {
                InputSkew::Step => crate::ir::ClockingInputSkew::OneStep,
                _ => crate::ir::ClockingInputSkew::Other,
            }),
        );
    }
    Ok(signals)
}

/// The type of signal `name`, a port in `ports` or a variable in `declared`.
pub(super) fn signal_type<'a>(
    name: &str,
    ports: &'a [Port],
    declared: &'a [Signal],
) -> Option<&'a Type> {
    ports
        .iter()
        .find(|port| port.name() == name)
        .map(Port::r#type)
        .or_else(|| {
            declared
                .iter()
                .find(|signal| signal.name() == name)
                .map(Signal::r#type)
        })
}

/// The simulation time in ticks of the global time precision.
pub(super) fn now() -> Expr {
    Expr::Call {
        callee: system_functions::Callee::System(system_functions::SystemFunction::Time),
        // In ticks of the global precision, which only compare here.
        args: vec![Some(Expr::Literal("64'd1".into()))],
        arg_order: Vec::new(),
    }
}

/// Use one more than the tick number so time zero also has a
/// distinct value from a clock or an edge that has never occurred.
pub(super) fn timestamp() -> Expr {
    Expr::Binary {
        left: Box::new(now()),
        op: BinaryOp::Add,
        right: Box::new(Expr::Literal("65'd1".into())),
    }
}

/// Whether the latest clocking event recorded by `marker` occurred in
/// the current time slot.
pub(super) fn occurred(marker: String) -> Expr {
    Expr::Binary {
        left: Box::new(Expr::Ident(marker)),
        op: BinaryOp::Eq,
        right: Box::new(timestamp()),
    }
}

fn assign(name: String, rhs: Expr) -> Stmt {
    Stmt::Assign {
        lhs: LValue::Ident(name),
        rhs,
        nonblocking: false,
    }
}

fn prior_sample(signal: String) -> Expr {
    Expr::Call {
        callee: system_functions::Callee::System(system_functions::SystemFunction::Sampled),
        args: vec![Some(Expr::Ident(signal))],
        arg_order: Vec::new(),
    }
}

/// The body of the process of clocking block `block`, which `wait` waits
/// for the clocking event of (see the module documentation): one round,
/// which the process repeats.
pub(super) fn process(block: &Block<'_>, wait: Stmt, inputs: &[InputSignal]) -> Vec<Stmt> {
    let mut body = vec![wait, assign(marker(&block.name), timestamp())];
    // A #1step sample is the previous slot's final value (14.4, 4.4.2.1).
    // Publish it at the clocking event so a process woken by its change
    // can wait for the block event in Observed (14.10, 14.13). If any
    // input needs a #0 sample or a delayed NBA, wait for those too before
    // publishing the block's inputs together.
    let wait_for_samples = inputs
        .iter()
        .any(|var| matches!(var.skew, InputSkew::Zero | InputSkew::Delay(_)));
    if wait_for_samples {
        body.push(Stmt::AssertionRegion { reactive: false });
    }
    for var in inputs {
        let value = match var.skew {
            InputSkew::Step => prior_sample(var.source.clone()),
            // Publish the preceding capture even when the selected edge
            // and clocking event coincide (14.3).
            InputSkew::Edge { .. } => prior_sample(var.captured.clone()),
            InputSkew::Zero => Expr::Ident(var.source.clone()),
            InputSkew::Delay(_) => Expr::Ident(var.delayed.clone()),
        };
        body.push(assign(var.target.clone(), value));
    }
    if !wait_for_samples {
        body.push(Stmt::AssertionRegion { reactive: false });
    }
    body.push(Stmt::Eval(events::call(
        celox_design::ProcessOp::Trigger,
        vec![Expr::Ident(block.name.clone())],
    )));
    body
}

/// Whether `name` names a clocking block of the scope, not a declaration
/// that hides it.
pub(super) fn is_block(
    name: &str,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dimensions: &PackedDimensions,
) -> bool {
    dimensions.get(&marker(name)).is_some()
        && dimensions.get(name).is_some_and(|shape| {
            expression_binding::objects::shape_class(shape, tree, session, dimensions).as_deref()
                == Some(events::CLASS)
        })
}

pub(super) struct ClockvarPath {
    pub(super) block: String,
    pub(super) var: String,
    pub(super) members: Vec<String>,
    pub(super) interface: Option<String>,
}

impl ClockvarPath {
    /// A clockvar has two views (14.16.1). A read uses the sampled signal
    /// and a synchronous drive targets the original signal in the same scope.
    fn signal(&self, tree: &AnalysisContext<'_>, drive: bool) -> Converted<String> {
        let name = if drive {
            match &self.interface {
                Some(handle) => {
                    let imported = scope::imported(tree);
                    let event = interface_signal(&imported, handle, self.block.clone())?;
                    imported
                        .clocking_outputs
                        .get(&event)
                        .and_then(|outputs| outputs.get(&self.var))
                        .map(|output| output.signal.clone())
                }
                None => declared(tree, &self.block)?
                    .and_then(|block| {
                        block
                            .vars
                            .into_iter()
                            .find(|var| var.name == self.var && var.output.is_some())
                    })
                    .map(|var| var.driven_signal().to_owned()),
            }
            .ok_or_else(|| no_output(&self.block, &self.var))?
        } else {
            sampled(&self.block, &self.var)
        };
        match &self.interface {
            Some(handle) => interface_signal(&scope::imported(tree), handle, name),
            None => Ok(name),
        }
    }

    /// Resolve the output in the scope of the declaration, even when
    /// the procedure has a local with the same name as the signal.
    pub(super) fn target(
        &self,
        tree: &AnalysisContext<'_>,
        dimensions: &PackedDimensions,
    ) -> Converted<String> {
        let name = self.signal(tree, true)?;
        let qualified = format!("{}{name}", scope::QUALIFIED_MODULE_SIGNAL);
        if self.interface.is_none() && dimensions.get(&qualified).is_some() {
            Ok(qualified)
        } else {
            Ok(name)
        }
    }

    /// A fixed-size data query only uses the declared type (20.6, 20.7).
    /// An output has no sample and its value cannot be read (14.3).
    pub(super) fn type_signal(
        &self,
        tree: &AnalysisContext<'_>,
        dimensions: &PackedDimensions,
    ) -> Converted<String> {
        self.read(tree, dimensions)
            .or_else(|_| self.target(tree, dimensions))
    }

    pub(super) fn read(
        &self,
        tree: &AnalysisContext<'_>,
        dimensions: &PackedDimensions,
    ) -> Converted<String> {
        let name = self
            .signal(tree, false)
            .map_err(|_| no_input(&self.block, &self.var))?;
        if dimensions.get(&name).is_none() {
            return Err(no_input(&self.block, &self.var));
        }
        Ok(name)
    }
}

pub(super) fn interface_signal(
    scope: &scope::ScopeSymbols,
    handle: &str,
    name: String,
) -> Converted<String> {
    scope
        .interface_members
        .get(&format!("{handle}.{name}"))
        .cloned()
        .ok_or_else(|| unsupported(format!("clocking signal `{handle}.{name}`")))
}

/// The statically bound interface instance or port owning `handle.cb`.
fn interface_block(
    id: celox_sv_syntax::ExprId,
    native: &celox_sv_syntax::Declarations,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dimensions: &PackedDimensions,
) -> Option<(String, String)> {
    use celox_sv_syntax::ExprKind;
    let imported = &tree.imported;
    if imported.clocking_outputs.is_empty() || !std::ptr::eq(native, tree.declarations()) {
        return None;
    }
    let ExprKind::Member {
        expression,
        separator,
        name,
    } = &native.expression(id).kind
    else {
        return None;
    };
    if separator != "." || !interface_binding::is_handle_path(*expression, native) {
        return None;
    }
    let handle = interface_binding::actual_handle_key(
        *expression,
        tree,
        session,
        &dimensions.const_env,
        &dimensions.type_aliases,
    )
    .ok()?;
    if dimensions.get(&handle).is_some() {
        return None;
    }
    let block = instances::normalize_identifier(&name.spelling);
    let event = imported
        .interface_members
        .get(&format!("{handle}.{block}"))?;
    imported
        .clocking_outputs
        .contains_key(event)
        .then_some((handle, block))
}

/// The clocking block and clockvar that native expression `id` names
/// through a member, `cb.x`, and the members after it, outermost last.
pub(super) fn clockvar_path(
    id: celox_sv_syntax::ExprId,
    native: &celox_sv_syntax::Declarations,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dimensions: &PackedDimensions,
) -> Option<ClockvarPath> {
    use celox_sv_syntax::ExprKind;
    let mut members = Vec::new();
    let mut root = expression_binding::ungroup(id, native);
    loop {
        match &native.expression(root).kind {
            ExprKind::Member {
                expression,
                separator,
                name,
            } if separator == "." => {
                if !members.is_empty()
                    && let Some((handle, block)) =
                        interface_block(root, native, tree, session, dimensions)
                {
                    let var = members.pop()?;
                    members.reverse();
                    return Some(ClockvarPath {
                        block,
                        var,
                        members,
                        interface: Some(handle),
                    });
                }
                members.push(instances::normalize_identifier(&name.spelling));
                root = expression_binding::ungroup(*expression, native);
            }
            ExprKind::Name(name) => {
                let block = instances::normalize_identifier(&name.spelling);
                let var = members.pop()?;
                members.reverse();
                return is_block(&block, tree, session, dimensions).then_some(ClockvarPath {
                    block,
                    var,
                    members,
                    interface: None,
                });
            }
            _ => return None,
        }
    }
}

pub(super) fn no_input(block: &str, var: &str) -> AnalyzerError {
    invalid(format!(
        "`{block}.{var}` is no input clockvar of clocking block `{block}`, which it would have to be to be read (IEEE 1800-2023 14.3)"
    ))
}

pub(super) fn no_output(block: &str, var: &str) -> AnalyzerError {
    invalid(format!(
        "`{block}.{var}` is no output clockvar of clocking block `{block}`, which a synchronous drive writes (IEEE 1800-2023 14.3)"
    ))
}

/// Reject a write to a clockvar other than a synchronous drive (14.16).
pub(super) fn reject_write(
    id: celox_sv_syntax::ExprId,
    native: &celox_sv_syntax::Declarations,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dimensions: &PackedDimensions,
) -> Converted<()> {
    use celox_sv_syntax::ExprKind;
    let mut root = expression_binding::ungroup(id, native);
    while let ExprKind::Select { expression, .. } = native.expression(root).kind {
        root = expression_binding::ungroup(expression, native);
    }
    reject_block_use(root, native, tree, session, dimensions)?;
    if session.clockvar_drive == Some(root) {
        return Ok(());
    }
    // A field can follow an index into a packed array of structures.
    // Check the clockvar that owns the selected field as well (14.16).
    loop {
        let clockvar = if let Some(path) = clockvar_path(root, native, tree, session, dimensions) {
            Some((path.block, path.var))
        } else {
            virtual_clockvar(root, native, tree, session, dimensions)
                .transpose()?
                .map(|c| (c.block, c.var))
        };
        if let Some((block, var)) = clockvar {
            return Err(invalid(format!(
                "write to clockvar `{block}.{var}` other than by a synchronous drive (IEEE 1800-2023 14.16)"
            )));
        }
        root = match &native.expression(root).kind {
            ExprKind::Member {
                expression,
                separator,
                ..
            } if separator == "." => expression_binding::ungroup(*expression, native),
            ExprKind::Select { expression, .. } => expression_binding::ungroup(*expression, native),
            _ => return Ok(()),
        };
    }
}

/// The clocking block `name` that the scope being analyzed declares.
pub(super) fn declared<'a>(
    tree: &'a AnalysisContext<'_>,
    name: &str,
) -> Converted<Option<Block<'a>>> {
    let native = tree.declarations();
    let unit = tree.root_unit()?.body;
    for item in &native.body_items {
        if let celox_sv_syntax::BodyItemKind::Clocking(id) = item.kind
            && unit.start <= item.tokens.start
            && item.tokens.end <= unit.end
            && native
                .clocking(id)
                .name
                .as_ref()
                .is_some_and(|declared| instances::normalize_identifier(&declared.spelling) == name)
        {
            return block(native, id);
        }
    }
    Ok(None)
}

/// Every clocking block of an interface, with the output skew in global
/// precision ticks of each output and inout clockvar (14.4, 25.9.1).
pub(super) type InterfaceOutputs = HashMap<String, HashMap<String, InterfaceOutput>>;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct InterfaceOutput {
    pub(super) signal: String,
    pub(super) timing: OutputTiming,
    pub(super) parts: Vec<OutputPart>,
}

/// An interface can have drives from another scope. Bind the skew
/// where the clocking block is declared, with this specialization's constants
/// and time unit, before the interface signature renames its parameters.
pub(super) fn interface_outputs(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    env: &ConstEnv,
    aliases: &TypeAliases,
    signals: &[Signal],
    ports: &[Port],
    mut parameter_values: impl FnMut(&mut Session) -> HashMap<String, Expr>,
) -> Converted<InterfaceOutputs> {
    let mut outputs = InterfaceOutputs::default();
    let native = tree.declarations();
    let mut dimensions = None;
    for item in crate::source_tree::unit_items(tree.root_unit()?, native) {
        let celox_sv_syntax::BodyItemKind::Clocking(id) = native.body_item(item).kind else {
            continue;
        };
        let Some(mut block) = block(native, id)? else {
            continue;
        };
        let dims = dimensions.get_or_insert_with(|| {
            let mut dims =
                declarations::clocking_scope(tree, session, env, aliases, signals, ports);
            // Real values and four-state literals do not fit in ConstEnv.
            dims.parameter_values = parameter_values(session).into();
            dims
        });
        block.bind_drivers(|name| dims.get(name).is_some());
        let vars = outputs.entry(block.name).or_default();
        for var in block.vars {
            if let Some(output) = var.output {
                let signal = var.driven_signal().to_owned();
                let parts = output_parts(&var, tree, session, dims)?;
                vars.insert(
                    var.name,
                    InterfaceOutput {
                        signal,
                        timing: output_timing(output, tree, session, dims)?,
                        parts,
                    },
                );
            }
        }
    }
    Ok(outputs)
}

pub(super) struct VirtualClockvar {
    pub(super) handle: celox_sv_syntax::ExprId,
    pub(super) interface: Arc<virtual_interfaces::VirtualInterface>,
    pub(super) block: String,
    pub(super) var: String,
    pub(super) output: Option<InterfaceOutput>,
}

/// The clockvar in `vif.cb.x`, where `vif` is a virtual interface handle.
/// A clocking block is an event for a wait, but a scope in this path.
pub(super) fn virtual_clockvar(
    id: celox_sv_syntax::ExprId,
    native: &celox_sv_syntax::Declarations,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dimensions: &PackedDimensions,
) -> Option<Converted<VirtualClockvar>> {
    use celox_sv_syntax::ExprKind;
    let declarations = virtual_interfaces::declarations(session)?;
    let ExprKind::Member {
        expression,
        separator,
        name,
    } = &native
        .expression(expression_binding::ungroup(id, native))
        .kind
    else {
        return None;
    };
    let ExprKind::Member {
        expression: handle,
        separator: inner,
        name: block,
    } = &native
        .expression(expression_binding::ungroup(*expression, native))
        .kind
    else {
        return None;
    };
    if separator != "." || inner != "." {
        return None;
    }
    let block = instances::normalize_identifier(&block.spelling);
    if !declarations
        .interfaces
        .values()
        .any(|decl| decl.clocking_outputs.contains_key(&block))
    {
        return None;
    }
    let mut interface =
        virtual_interfaces::native_type(tree, session, *handle, native, dimensions)?;
    let declaration = virtual_interfaces::declarations(session)?
        .interfaces
        .get(&interface.key())?;
    let outputs = declaration.clocking_outputs.get(&block)?;
    if let Some(modport) = &interface.modport {
        // A modport lists the block itself (IEEE 1800-2023 25.5.5).
        // Resolve only this clockvar's sample and drive in the interface
        // scope. Ordinary accesses through the handle retain the modport.
        if !declaration
            .modports
            .get(modport)?
            .iter()
            .any(|(name, kind)| name == &block && kind == "clocking")
        {
            return Some(Err(unsupported(format!(
                "clocking block `{block}` outside modport `{}.{modport}`",
                interface.interface
            ))));
        }
        Arc::make_mut(&mut interface).modport = None;
    }
    let var = instances::normalize_identifier(&name.spelling);
    let output = outputs.get(&var).cloned();
    Some(Ok(VirtualClockvar {
        handle: *handle,
        interface,
        block,
        var,
        output,
    }))
}

/// Resolve the delay component of an output skew to global precision ticks.
pub(super) fn output_timing(
    skew: OutputSkew,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dimensions: &PackedDimensions,
) -> Converted<OutputTiming> {
    let ticks = match skew.delay {
        None => 0,
        Some(SkewDelay::Step) => 1,
        Some(SkewDelay::Value(value)) => delay_ticks(value, tree, session, dimensions)?,
    };
    Ok(OutputTiming {
        edge: skew.edge,
        ticks,
    })
}

/// The global precision ticks of skew delay `value` (14.4).
pub(super) fn delay_ticks(
    value: celox_sv_syntax::ExprId,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dimensions: &PackedDimensions,
) -> Converted<u64> {
    timescales::constant_delay(value, tree, session, dimensions, || {
        invalid("a clocking skew shall be a constant, non-negative delay (IEEE 1800-2023 14.4)")
    })
}

/// The names of the variables clocking block `block` declares (see the
/// module documentation), its own name first.
pub(super) fn variables(block: &Block<'_>) -> Vec<String> {
    let mut names = vec![
        block.name.clone(),
        marker(&block.name),
        drives_issued(&block.name),
        drives_matured(&block.name),
    ];
    names.extend(output_edges(block).map(|edge| edge_marker(&block.name, edge)));
    names.extend(input_edges(block).map(|edge| input_edge_stamp(&block.name, edge)));
    for var in &block.vars {
        if var.expression.is_some() {
            names.push(var.signal.clone());
        }
        names.extend(var.drivers().map(|leaf| leaf.target().to_owned()));
        if var.input.is_some() {
            names.push(sampled(&block.name, &var.name));
        }
        if matches!(var.input, Some(InputSkew::Edge { .. })) {
            names.push(edge_sample(&block.name, &var.name));
        }
        if var.input.and_then(InputSkew::delay).is_some() {
            names.push(skewed(&block.name, &var.name));
        }
    }
    names
}

/// Reject a use of a clocking block's name as an event variable, which it
/// is only to Celox: a trigger or an assignment of the clocking block event
/// (14.10).
pub(super) fn reject_block_use(
    id: celox_sv_syntax::ExprId,
    native: &celox_sv_syntax::Declarations,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dimensions: &PackedDimensions,
) -> Converted<()> {
    let id = expression_binding::ungroup(id, native);
    let block = match &native.expression(id).kind {
        celox_sv_syntax::ExprKind::Name(name) => {
            let name = instances::normalize_identifier(&name.spelling);
            is_block(&name, tree, session, dimensions).then_some(name)
        }
        celox_sv_syntax::ExprKind::Member { .. } => {
            virtual_interfaces::native_member(tree, session, id, native, dimensions)
                .transpose()?
                .and_then(|(_, ty, member)| {
                    let declaration = virtual_interfaces::declarations(session)?
                        .interfaces
                        .get(&ty.key())?;
                    declaration
                        .clocking_outputs
                        .contains_key(&member)
                        .then_some(member)
                })
                .or_else(|| {
                    interface_block(id, native, tree, session, dimensions).map(|(_, block)| block)
                })
        }
        _ => None,
    };
    if let Some(name) = block {
        return Err(invalid(format!(
            "clocking block `{name}` is no event variable: it can only be waited for (IEEE 1800-2023 14.10)"
        )));
    }
    Ok(())
}

/// The body of the process that delays input signal `var`
/// by its skew of `ticks` global precision ticks
/// (see the module documentation): its first statement, which assigns the
/// signal's value at the start, and one round, which the process repeats.
pub(super) fn skew_process(var: &InputSignal, ticks: u64) -> (Stmt, Vec<Stmt>) {
    let delayed = || Stmt::DelayedNonblocking {
        control: Box::new(Stmt::Delay {
            amount: Expr::Literal(format!("64'd{ticks}")),
            ticks_per_unit: 1,
            ticks_per_precision: 1,
            precision_steps_per_tick: 1,
        }),
        assignment: Box::new(Stmt::Assign {
            lhs: LValue::Ident(var.delayed.clone()),
            rhs: Expr::Ident(var.source.clone()),
            nonblocking: true,
        }),
        drive: None,
    };
    let change = Stmt::WaitEvent(vec![crate::procedural::EventItemBase {
        edge: crate::procedural::EventEdge::Any,
        expr: Expr::Ident(var.source.clone()),
        iff: None,
    }]);
    (delayed(), vec![change, delayed()])
}

/// A part of a packed connection in the clocking declaration (14.5).
/// Keep the coordinates of the underlying lvalue. The rightmost
/// member of a concatenation comes first.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct OutputPart {
    pub(super) name: String,
    pub(super) right: i128,
    pub(super) ascending: bool,
    /// Position of the first writable bit in the clockvar's payload.
    pub(super) offset: i128,
    /// Physical bits inside the selected element (11.5.1). Even a
    /// wholly out-of-range operand consumes its full payload width.
    pub(super) window: Option<SelectWindow>,
    pub(super) is_2state: bool,
}

/// Select coordinates for either side of a clocking connection. As in
/// selects::flatten_select_range, a single packed range retains its
/// declared bounds. Other shapes already use flat bit positions.
pub(super) fn select_origin(
    shape: &VariableDimensions,
    tree: &AnalysisContext<'_>,
    dims: &PackedDimensions,
) -> Converted<(i128, bool)> {
    if let [dim] = shape.packed.as_slice()
        && shape.unpacked.is_empty()
        && !dim.normalize_single
    {
        let bound = |expr| {
            eval_ast_const_expr(&tree.functions, expr, &dims.const_env)
                .ok_or_else(|| unsupported("clocking output range"))
        };
        let right = bound(&dim.right)?;
        return Ok((right, bound(&dim.left)? < right));
    }
    Ok((0, false))
}

/// Resolve an output connection in the declaration's scope. An
/// imported modport sees these same bits even with different local
/// parameters, array ranges or names.
pub(super) fn output_parts(
    var: &Clockvar,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dims: &PackedDimensions,
) -> Converted<Vec<OutputPart>> {
    let native = tree.declarations();
    let mut parts = Vec::new();
    let mut offset = 0i128;
    for leaf in &var.leaves {
        let Some(id) = leaf.expression else { continue };
        let lhs = expression_binding::variable_lvalue(id, native, tree, session, dims, false)?;
        let unsupported_part =
            || unsupported("nonconstant or reversed clocking output connection (14.5)");
        let name = lhs.name().to_owned();
        let shape = dims.get(&name).ok_or_else(unsupported_part)?;
        let value = |expr: &ConstExpr| {
            eval_ast_const_expr(&tree.functions, expr, &dims.const_env).ok_or_else(unsupported_part)
        };
        let (origin, ascending) = select_origin(shape, tree, dims)?;
        let (right, is_2state, window) = match &lhs {
            LValue::Ident(_) if shape.unpacked.is_empty() => (origin, false, None),
            // For an unpacked slice in declaration order the first
            // element occupies the lowest bits on both sides. The
            // flattened offset also covers the entire element stride.
            LValue::Select {
                lsb,
                array_slice_reversed: false,
                is_2state,
                window,
                ..
            } => (value(lsb)?, *is_2state, window.as_ref()),
            _ => return Err(unsupported_part()),
        };
        let width = lvalue_expr_type(&tree.functions, &lhs, dims)
            .ok_or_else(unsupported_part)?
            .width;
        let full = lvalue_expr_type(&tree.functions, &LValue::Ident(name.clone()), dims)
            .ok_or_else(unsupported_part)?
            .width;
        let bottom = if ascending {
            origin.checked_sub(right)
        } else {
            right.checked_sub(origin)
        }
        .ok_or_else(unsupported_part)?;
        let top = bottom
            .checked_add(width as i128 - 1)
            .ok_or_else(unsupported_part)?;
        let mut low = bottom.max(0);
        let mut high = top.min(full as i128 - 1);
        // A range may cross the boundary of its element even when
        // both ends are inside the packed variable (11.5.1).
        if let Some(window) = window {
            let at = window.at.as_deref().map(value).transpose()?.unwrap_or(0);
            low = low.max(
                at.checked_add(window.lsb.into())
                    .ok_or_else(unsupported_part)?,
            );
            high = high.min(
                at.checked_add(window.msb.into())
                    .ok_or_else(unsupported_part)?,
            );
        }
        let window = if low <= high {
            Some(SelectWindow::bits(
                u32::try_from(low).map_err(|_| unsupported_part())?,
                u32::try_from(high).map_err(|_| unsupported_part())?,
            ))
        } else {
            None
        };
        // Advance both coordinate systems past any clipped low bits.
        // The next operand still starts after the entire original range.
        let skip = if window.is_some() { low - bottom } else { 0 };
        let right = if ascending {
            right.checked_sub(skip)
        } else {
            right.checked_add(skip)
        }
        .ok_or_else(unsupported_part)?;
        parts.push(OutputPart {
            name: leaf.driver.clone().unwrap_or(name),
            right,
            ascending,
            offset: offset + skip,
            window,
            is_2state: is_2state || shape.is_2state,
        });
        offset += width as i128;
    }
    Ok(parts)
}

/// Find each connection's base signal before the interface signature
/// is built. Retain the original select for binding in the declaring scope.
fn output_leaves(
    var: &str,
    signal: &str,
    expression: Option<celox_sv_syntax::ExprId>,
    native: &celox_sv_syntax::Declarations,
) -> Converted<Vec<OutputLeaf>> {
    use celox_sv_syntax::ExprKind;
    let Some(expr) = expression else {
        return Ok(vec![OutputLeaf {
            expression: None,
            signal: signal.to_owned(),
            driver: None,
        }]);
    };
    let mut leaves = Vec::new();
    let mut pending = vec![expr];
    while let Some(id) = pending.pop() {
        let id = expression_binding::ungroup(id, native);
        if let ExprKind::Concatenation(parts) = &native.expression(id).kind {
            pending.extend(parts.iter().copied());
            continue;
        }
        let mut base = id;
        let signal = loop {
            match &native
                .expression(expression_binding::ungroup(base, native))
                .kind
            {
                ExprKind::Select { expression, .. } => base = *expression,
                ExprKind::Member {
                    expression,
                    separator,
                    ..
                } if separator == "." => base = *expression,
                ExprKind::Name(name) => break instances::normalize_identifier(&name.spelling),
                _ => {
                    return Err(invalid(format!(
                        "clocking output `{var}` requires a writable signal, select or concatenation (IEEE 1800-2023 14.5)"
                    )));
                }
            }
        };
        leaves.push(OutputLeaf {
            expression: Some(id),
            signal,
            driver: None,
        });
    }
    Ok(leaves)
}
