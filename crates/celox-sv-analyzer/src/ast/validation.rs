//! Unsupported-construct checks and bounded procedural-loop validation.

use super::*;
use crate::source_tree::{Ranges, Starts};
use celox_sv_syntax::ExprId;

/// How an `always` construct is simulated.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum AlwaysKind {
    Comb,
    Ff,
    /// A process that runs its statement forever, suspending at its timing
    /// controls (IEEE 1800-2023 9.2.2.1).
    Process,
}

/// `always_comb` and `always @*` are combinational; `always_ff` and an
/// `always` sensitive to clock edges are sequential, as long as their body
/// has no timing control of its own. Every other `always` is a process, and
/// so is an edge-sensitive `always` whose events are not edges of variables
/// (`ff_process::always_falls_back_to_process`). The frontend runs one whose
/// events are not a one-bit clock and resets as a process too.
/// `always_latch` has the execution and sensitivity rules of `always_comb`.
pub(super) fn always_kind(
    procedure: &celox_sv_syntax::Procedure,
    native: &celox_sv_syntax::Declarations,
) -> Converted<AlwaysKind> {
    use celox_sv_syntax::{
        EventControl, ProcedureKind, StatementKind, TimingControlKind, TimingEdge,
    };
    // Procedural drivers outlive the activation which installed them.
    // Lower their statements in a process so subsequent updates still
    // observe assign/deassign and force/release (10.6).
    if matches!(
        procedure.kind,
        ProcedureKind::AlwaysComb | ProcedureKind::AlwaysLatch | ProcedureKind::AlwaysFf
    ) && procedure.authored_statements.iter().any(|id| {
        matches!(
            native.statement(*id).kind,
            StatementKind::ProceduralAssign(_)
                | StatementKind::ProceduralDeassign(_)
                | StatementKind::ProceduralForce(_)
                | StatementKind::ProceduralRelease(_)
        )
    }) {
        if procedure.kind != ProcedureKind::AlwaysFf {
            return Ok(AlwaysKind::Process);
        }
        if let StatementKind::Timing { control, .. } = native.statement(procedure.body).kind
            && matches!(
                native.timing_control(control).kind,
                TimingControlKind::Event(EventControl::Items(_))
            )
            && !always_ff_body_suspends(procedure, native)
        {
            return Ok(AlwaysKind::Process);
        }
    }
    Ok(match procedure.kind {
        ProcedureKind::AlwaysComb | ProcedureKind::AlwaysLatch => AlwaysKind::Comb,
        // The one event control of an `always_ff` need not name an edge
        // (IEEE 1800-2023 9.2.2.4): `always_ff @(clk)` runs at each change
        // of `clk`, as the same `always` does.
        ProcedureKind::AlwaysFf if level_sensitive(procedure, native) => AlwaysKind::Process,
        ProcedureKind::AlwaysFf => AlwaysKind::Ff,
        ProcedureKind::Always => {
            let StatementKind::Timing { control, body } = native.statement(procedure.body).kind
            else {
                return Ok(AlwaysKind::Process);
            };
            let TimingControlKind::Event(event) = &native.timing_control(control).kind else {
                return Ok(AlwaysKind::Process);
            };
            if has_timing_control(body, native, true) {
                return Ok(AlwaysKind::Process);
            }
            match event {
                EventControl::Wildcard => AlwaysKind::Comb,
                // An `iff` event is judged when it occurs, which only the
                // process path does (IEEE 1800-2023 9.4.2.3).
                EventControl::Items(items) if items.iter().any(|item| item.iff.is_some()) => {
                    AlwaysKind::Process
                }
                EventControl::Items(items)
                    if items.iter().any(|item| item.edge != TimingEdge::Any) =>
                {
                    AlwaysKind::Ff
                }
                _ => AlwaysKind::Process,
            }
        }
        _ => {
            return Err(AnalyzerError::Parse(
                "native always procedure has a different construct class".into(),
            ));
        }
    })
}

/// Whether `procedure` is an event control without an edge or an `iff`
/// qualifier on any of its events, over a body without timing controls.
fn level_sensitive(
    procedure: &celox_sv_syntax::Procedure,
    native: &celox_sv_syntax::Declarations,
) -> bool {
    use celox_sv_syntax::{EventControl, StatementKind, TimingControlKind, TimingEdge};
    let StatementKind::Timing { control, body } = native.statement(procedure.body).kind else {
        return false;
    };
    let TimingControlKind::Event(EventControl::Items(items)) = &native.timing_control(control).kind
    else {
        return false;
    };
    !items.is_empty()
        && items
            .iter()
            .all(|item| item.edge == TimingEdge::Any && item.iff.is_none())
        && !has_timing_control(body, native, true)
}

/// Whether the statement an `always_ff` procedure controls with its event
/// control has a blocking timing control of its own, which the procedure
/// may not have (IEEE 1800-2023 9.2.2.4).
pub(super) fn always_ff_body_suspends(
    procedure: &celox_sv_syntax::Procedure,
    native: &celox_sv_syntax::Declarations,
) -> bool {
    matches!(
        native.statement(procedure.body).kind,
        celox_sv_syntax::StatementKind::Timing { body, .. }
            if has_timing_control(body, native, false)
    )
}

/// Timing controls, including delayed assignments, require process kernels.
/// With `procedural_assigns`, so does a procedural continuous assignment or
/// a force, which starts or ends a driver that outlives the statement (IEEE
/// 1800-2023 10.6.1, 10.6.2). Typed leaf restrictions remain in their semantic binders.
fn has_timing_control(
    root: celox_sv_syntax::StatementId,
    native: &celox_sv_syntax::Declarations,
    procedural_assigns: bool,
) -> bool {
    use celox_sv_syntax::StatementKind;
    let mut pending = vec![root];
    while let Some(id) = pending.pop() {
        let statement = native.statement(id);
        // An intra-assignment delay on a nonblocking assignment schedules
        // the update without suspending the process (IEEE 1800-2023
        // 9.4.5, 10.4.2), so it does not by itself make an edge-triggered
        // `always` a timed process; the fused flip-flop lowering stages
        // such updates for timed publication.
        let intra_assignment_delay = match &statement.kind {
            StatementKind::Assignment {
                nonblocking: true,
                timing_control: Some(control),
                repeat_count: None,
                ..
            } => {
                matches!(
                    native.timing_control(*control).kind,
                    celox_sv_syntax::TimingControlKind::Delay { .. }
                ) && native
                    .timing_control(*control)
                    .cycle_delay(native)
                    .is_none()
            }
            _ => false,
        };
        if intra_assignment_delay {
            if !matches!(
                statement.kind,
                celox_sv_syntax::StatementKind::Unconverted { .. }
            ) {
                pending.extend(statement.kind.children());
            }
            continue;
        }
        let trigger_with_event = matches!(
            statement.kind,
            StatementKind::EventTrigger { control: Some(control), .. }
                if matches!(native.timing_control(control).kind, celox_sv_syntax::TimingControlKind::Event(_))
        );
        // A module-qualified block exit may end a suspended process in
        // another procedure (9.6.2). It needs the process kernel even
        // when the triggering always has a single clock edge.
        let hierarchical_disable = matches!(&statement.kind, StatementKind::Disable(tokens)
            if native.token_slice().range(tokens.range()).any(|token| token.text == "."));
        if trigger_with_event
            || procedural_assigns && hierarchical_disable
            || matches!(
                statement.kind,
                StatementKind::Assignment {
                    timing: Some(_),
                    ..
                } | StatementKind::Timing { .. }
                    | StatementKind::Assertion {
                        header: celox_sv_syntax::AssertionHeader::Concurrent { .. },
                        ..
                    }
                    | StatementKind::Parallel { .. }
                    | StatementKind::Wait { .. }
                    | StatementKind::WaitFork
                    | StatementKind::WaitOrder { .. }
            )
            || procedural_assigns
                && matches!(
                    statement.kind,
                    StatementKind::ProceduralAssign(_)
                        | StatementKind::ProceduralDeassign(_)
                        | StatementKind::ProceduralForce(_)
                        | StatementKind::ProceduralRelease(_)
                )
        {
            return true;
        }
        if !matches!(
            statement.kind,
            celox_sv_syntax::StatementKind::Unconverted { .. }
        ) {
            pending.extend(statement.kind.children());
        }
    }
    false
}

/// The native root a combinational process evaluates, without wildcard timing.
pub(super) fn always_comb_body(
    procedure: &celox_sv_syntax::Procedure,
    native: &celox_sv_syntax::Declarations,
) -> Converted<Option<celox_sv_syntax::StatementId>> {
    use celox_sv_syntax::{EventControl, ProcedureKind, StatementKind, TimingControlKind};
    if always_kind(procedure, native)? != AlwaysKind::Comb {
        return Ok(None);
    }
    if matches!(
        procedure.kind,
        ProcedureKind::AlwaysComb | ProcedureKind::AlwaysLatch
    ) {
        return Ok(Some(procedure.body));
    }
    let StatementKind::Timing { control, body } = native.statement(procedure.body).kind else {
        return Err(timing::disagreement());
    };
    if !matches!(
        native.timing_control(control).kind,
        TimingControlKind::Event(EventControl::Wildcard)
    ) {
        return Err(timing::disagreement());
    }
    Ok((!matches!(native.statement(body).kind, StatementKind::Empty)).then_some(body))
}

/// Check process restrictions on the selected native graph. Inactive generate
/// items never reach this entrypoint, and walking uses an explicit worklist.
fn validate_procedure(
    procedure: &celox_sv_syntax::Procedure,
    native: &celox_sv_syntax::Declarations,
) -> Converted<()> {
    use celox_sv_syntax::{ProcedureKind, StatementKind, TimingControlKind};
    match procedure.kind {
        ProcedureKind::Initial => return Ok(()),
        ProcedureKind::Final => return validate_final(procedure.body, native),
        _ => always_kind(procedure, native)?,
    };
    let mut pending = vec![procedure.body];
    while let Some(id) = pending.pop() {
        let statement = native.statement(id);
        match &statement.kind {
            StatementKind::Timing { control, .. }
            | StatementKind::Assignment {
                timing_control: Some(control),
                ..
            } if (matches!(
                procedure.kind,
                ProcedureKind::AlwaysComb | ProcedureKind::AlwaysLatch
            ) || procedure.kind == ProcedureKind::AlwaysFf && id != procedure.body)
                && matches!(
                    native.timing_control(*control).kind,
                    TimingControlKind::Event(_)
                ) =>
            {
                return Err(AnalyzerError::TimingControlOutsideProcess {
                    construct: "event control",
                    context: "an always_comb or always_ff body",
                }
                .with_location(procedural::source_span_in(statement.tokens, native)));
            }
            _ => {}
        }
        pending.extend(statement.kind.children());
    }
    Ok(())
}

/// Final restrictions are syntactic, so even branches later folded away
/// must obey the function-statement rules (IEEE 1800-2023 9.2.3, 13.4).
fn validate_final(
    root: celox_sv_syntax::StatementId,
    native: &celox_sv_syntax::Declarations,
) -> Converted<()> {
    use celox_sv_syntax::StatementKind;
    let mut pending = vec![root];
    while let Some(id) = pending.pop() {
        let statement = native.statement(id);
        let forbidden = match &statement.kind {
            StatementKind::Assignment {
                timing: Some(_), ..
            }
            | StatementKind::Assignment {
                timing_control: Some(_),
                ..
            }
            | StatementKind::Timing { .. } => Some("timing control"),
            StatementKind::Wait { .. }
            | StatementKind::WaitFork
            | StatementKind::WaitOrder { .. } => Some("wait statement"),
            StatementKind::Parallel { join, .. } if join != "join_none" => Some("fork-join block"),
            // 13.4.4 permits join_none in functions. Its child statements
            // obey task rules rather than the parent's function restrictions.
            StatementKind::Parallel { .. } => continue,
            StatementKind::Assertion { keyword, .. } if keyword == "expect" => {
                Some("expect statement")
            }
            _ => None,
        };
        if let Some(construct) = forbidden {
            return Err(unsupported(format!("{construct} in a final procedure")));
        }
        pending.extend(statement.kind.children());
    }
    Ok(())
}

/// Root module inspection skips control branches. The subsequent active-item
/// inspection visits an opaque checker's complete captured syntax, matching the
/// existing validation contract without implementing checker elaboration.
fn validate_body_items(
    items: &[celox_sv_syntax::BodyItemId],
    native: &celox_sv_syntax::Declarations,
    traverse_controls: bool,
) -> Converted<()> {
    use celox_sv_syntax::BodyItemKind;
    let mut pending = items.iter().rev().copied().collect::<Vec<_>>();
    while let Some(id) = pending.pop() {
        match &native.body_item(id).kind {
            BodyItemKind::Specify(block) => {
                if let Some(reason) = &block.unsupported {
                    return Err(unsupported(reason.as_str()));
                }
            }
            BodyItemKind::Procedure(id) => validate_procedure(native.procedure(*id), native)?,
            BodyItemKind::Assign(id)
                if native
                    .assign_statement(*id)
                    .delay
                    .as_ref()
                    .is_some_and(|delay| !(1..=3).contains(&delay.values.len())) =>
            {
                return Err(unsupported(
                    "invalid number of delayed continuous assignment values",
                ));
            }
            BodyItemKind::Net(id)
                if native
                    .net_declaration(*id)
                    .delay
                    .as_ref()
                    .is_some_and(|delay| !(1..=3).contains(&delay.values.len())) =>
            {
                return Err(unsupported(
                    "invalid number of delayed continuous assignment values",
                ));
            }
            BodyItemKind::Region(items)
            | BodyItemKind::Block { items, .. }
            | BodyItemKind::Unconverted { items, .. } => {
                pending.extend(items.iter().rev().copied());
            }
            BodyItemKind::Unit(id) => {
                pending.extend(native.unit(*id).items.iter().rev().copied());
            }
            BodyItemKind::Conditional {
                then_body,
                otherwise,
                ..
            } if traverse_controls => {
                pending.extend(otherwise);
                pending.push(*then_body);
            }
            BodyItemKind::Case { arms, .. } if traverse_controls => {
                pending.extend(arms.iter().rev().map(|arm| arm.body));
            }
            BodyItemKind::Loop { body, .. } if traverse_controls => pending.push(*body),
            // Ordinary module controls await elaboration. Nested units retain
            // direct declaration checks in the enclosing root's inspection.
            _ => {}
        }
    }
    Ok(())
}

/// Generate constructs in these design elements are validated in the lexical
/// environment of each elaborated item (IEEE 1800-2023 27.3).
fn elaborates_generate_items(tree: &SyntaxTree) -> bool {
    tree.root_unit().is_ok_and(|unit| {
        unit.kind.is_module_like() || unit.kind == celox_sv_syntax::UnitKind::Interface
    })
}

// The root visit excludes generate controls. These leaf items cannot
// contain a control. Opaque items, nested units and parameter declarations
// still get the separate per-item checks in their own lexical context.
fn checked_at_root(tree: &AnalysisContext<'_>, item: &generate::Item) -> bool {
    use celox_sv_syntax::BodyItemKind;
    tree.generate_scope.is_none()
        && item.inherits_module_bindings()
        && matches!(
            tree.declarations().body_item(item.id).kind,
            BodyItemKind::Assign(_)
                | BodyItemKind::Procedure(_)
                | BodyItemKind::Net(_)
                | BodyItemKind::Data(_)
                | BodyItemKind::Instance(_)
        )
}

pub(super) fn reject_silently_ignored_constructs(
    syntax_tree: &AnalysisContext<'_>,
    session: &mut Session,
    const_env: &ConstEnv,
    type_aliases: &TypeAliases,
    parameter_dimensions: &ScopedMap<VariableDimensions>,
    parameter_values: &HashMap<String, Expr>,
) -> Converted<()> {
    if let Ok(unit) = syntax_tree.root_unit() {
        validate_program_structure(unit, syntax_tree.declarations())?;
    }
    let mut dimensions =
        PackedDimensions::new(parameter_dimensions.clone(), const_env, type_aliases);
    dimensions.parameter_values = parameter_values.clone().into();
    let mut array_values: HashMap<String, Expr> = scope::imported(syntax_tree)
        .array_parameter_values()
        .collect();
    for (name, _) in parameter_dimensions.iter() {
        if !array_values.contains_key(name)
            && let Some(text) = parameters::array_parameter_literal(name, const_env)
        {
            array_values.insert(name.clone(), Expr::Literal(text));
        }
    }
    dimensions.array_parameter_values = array_values.into();
    // This index describes the root unit's declarations. Entering a
    // generate block changes bindings and imports, not the authored unit.
    let mut variables = None;
    validate_scope(None, syntax_tree, session, &dimensions, &mut variables)?;
    if elaborates_generate_items(syntax_tree) {
        let active = generate::items(syntax_tree, session, const_env, type_aliases)?;
        let mut views = generate::ScopeViews::new(&dimensions);
        let mut validated = HashSet::default();
        for item in active.iter() {
            item.procedure(syntax_tree.declarations())?;
            item.continuous_assignment(syntax_tree.declarations())?;
            if checked_at_root(syntax_tree, item) || validated.contains(&item.id) {
                continue;
            }
            let syntax_tree = &item.enter(syntax_tree);
            let syntax_tree = &item.scoped(syntax_tree);
            if validate_scope(
                Some(item),
                syntax_tree,
                session,
                views.dimensions(item),
                &mut variables,
            )? {
                validated.insert(item.id);
            }
        }
    }
    Ok(())
}

/// A program is a leaf: it shall not contain `always` procedures or
/// declarations or instances of modules, interfaces or other programs (IEEE
/// 1800-2023 24.3), generate blocks included. The enclosing module
/// instantiates its portless programs in `instances_from_scope`.
fn validate_program_structure(
    unit: &celox_sv_syntax::Unit,
    native: &celox_sv_syntax::Declarations,
) -> Converted<()> {
    use celox_sv_syntax::{BodyItemKind, ProcedureKind, UnitKind};
    let program = unit.kind == UnitKind::Program;
    let illegal = |item: String| {
        Err(AnalyzerError::IllegalProgramItem {
            program: instances::normalize_identifier(&unit.name.spelling),
            item,
        })
    };
    let mut pending = unit.items.iter().rev().copied().collect::<Vec<_>>();
    while let Some(id) = pending.pop() {
        match &native.body_item(id).kind {
            BodyItemKind::Procedure(procedure) if program => {
                let keyword = match native.procedure(*procedure).kind {
                    ProcedureKind::Always => "always",
                    ProcedureKind::AlwaysComb => "always_comb",
                    ProcedureKind::AlwaysLatch => "always_latch",
                    ProcedureKind::AlwaysFf => "always_ff",
                    ProcedureKind::Initial | ProcedureKind::Final => continue,
                };
                return illegal(format!("`{keyword}` procedure"));
            }
            BodyItemKind::Instance(_) if program => return illegal("an instance".into()),
            BodyItemKind::Unit(nested) => {
                let nested = native.unit(*nested);
                if program {
                    let kind = match nested.kind {
                        UnitKind::Module => "module",
                        UnitKind::Interface => "interface",
                        UnitKind::Package => "package",
                        UnitKind::Program => "program",
                    };
                    return illegal(format!(
                        "{kind} declaration `{}`",
                        instances::normalize_identifier(&nested.name.spelling)
                    ));
                }
                if nested.kind == UnitKind::Program
                    && !matches!(unit.kind, UnitKind::Module | UnitKind::Interface)
                {
                    return Err(unsupported("nested program outside a module or interface"));
                }
            }
            BodyItemKind::Region(items) | BodyItemKind::Block { items, .. } => {
                pending.extend(items.iter().rev().copied());
            }
            BodyItemKind::Conditional {
                then_body,
                otherwise,
                ..
            } => {
                pending.extend(otherwise);
                pending.push(*then_body);
            }
            BodyItemKind::Case { arms, .. } => {
                pending.extend(arms.iter().rev().map(|arm| arm.body));
            }
            BodyItemKind::Loop { body, .. } => pending.push(*body),
            _ => {}
        }
    }
    Ok(())
}

fn contains(outer: celox_sv_syntax::TokenRange, inner: celox_sv_syntax::TokenRange) -> bool {
    outer.start <= inner.start && inner.end <= outer.end
}

/// Whether native expression `id` is a replication whose multiplier is the
/// constant zero.
pub(super) fn zero_replication(
    id: celox_sv_syntax::ExprId,
    native: &celox_sv_syntax::Declarations,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dimensions: &PackedDimensions,
) -> bool {
    let celox_sv_syntax::ExprKind::Replication { count, .. } = native
        .expression(expression_binding::ungroup(id, native))
        .kind
    else {
        return false;
    };
    constant_binding::bind(count, tree, session, dimensions)
        .ok()
        .flatten()
        .and_then(|value| eval_ast_const_expr(&tree.functions, &value, &dimensions.const_env))
        == Some(0)
}

/// A zero replication must be a direct operand of a concatenation with
/// a positive-size sibling (11.4.12.1), including in specify expressions.
pub(super) fn validate_zero_replications(
    expressions: &[celox_sv_syntax::ExprId],
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dimensions: &PackedDimensions,
) -> Converted<()> {
    use celox_sv_syntax::ExprKind;
    let native = tree.declarations();
    let zero: HashSet<_> = expressions
        .iter()
        .copied()
        .filter(|&id| {
            matches!(native.expression(id).kind, ExprKind::Replication { .. })
                && zero_replication(id, native, tree, session, dimensions)
        })
        .collect();
    if zero.is_empty() {
        return Ok(());
    }
    let mut allowed = HashSet::default();
    for &id in expressions {
        if let ExprKind::Concatenation(operands)
        | ExprKind::Replication {
            expressions: operands,
            ..
        } = &native.expression(id).kind
        {
            let children = operands
                .iter()
                .map(|&id| expression_binding::ungroup(id, native));
            if children.clone().any(|id| !zero.contains(&id)) {
                allowed.extend(children.filter(|id| zero.contains(id)));
            }
        }
    }
    if !zero.is_subset(&allowed) {
        return Err(AnalyzerError::InvalidReplication(
            "a replication of zero copies requires a positive-size concatenation operand".into(),
        ));
    }
    Ok(())
}

/// Whether native expression `id` is a real operand: a real literal, or a
/// parameter of the design element declared `real`, `shortreal` or
/// `realtime` (IEEE 1800-2023 5.7.2, 6.12).
pub(super) fn real_operand(
    id: celox_sv_syntax::ExprId,
    native: &celox_sv_syntax::Declarations,
    tree: &AnalysisContext<'_>,
) -> bool {
    use celox_sv_syntax::{DataTypeKind, ExprKind, ParameterKind};
    match &native
        .expression(expression_binding::ungroup(id, native))
        .kind
    {
        // A real literal has a decimal point or an exponent, unlike a based
        // or a time literal.
        ExprKind::Literal(text) => {
            text.starts_with(|c: char| c.is_ascii_digit())
                && text
                    .chars()
                    .all(|c| c.is_ascii_digit() || matches!(c, '_' | '.' | 'e' | 'E' | '+' | '-'))
                && text.contains(['.', 'e', 'E'])
        }
        ExprKind::Name(name) => {
            let name = instances::normalize_identifier(&name.spelling);
            tree.root_unit().is_ok_and(|unit| {
                unit.parameters
                    .iter()
                    .flatten()
                    .chain(&unit.body_parameters)
                    .any(|parameter| {
                        instances::normalize_identifier(&parameter.name.spelling) == name
                            && matches!(
                                &parameter.kind,
                                ParameterKind::Value { data_type, dimensions, .. }
                                    if dimensions.is_empty()
                                        && matches!(
                                            &native.data_type(*data_type).kind,
                                            DataTypeKind::Builtin(builtin)
                                                if matches!(
                                                    builtin.as_str(),
                                                    "real" | "shortreal" | "realtime"
                                                )
                                        )
                            )
                    })
            })
        }
        _ => false,
    }
}

/// Whole-file facts the scope validation selects from, built once per file
/// so each scope costs what its own token ranges contain.
#[derive(Debug)]
pub(crate) struct Facts {
    /// Generate controls, whose bodies a module's own validation skips.
    controls: Ranges,
    /// The first token of the body item declaring each nested unit.
    unit_starts: HashMap<celox_sv_syntax::UnitId, usize>,
    /// Unit and port positions of every header port, in arena order.
    ports: Vec<(usize, usize)>,
    port_starts: Starts,
    /// Type and dimension positions of every packed dimension a scope
    /// binds: none of what follows the name of a covergroup.
    packed_dimensions: Vec<(usize, usize)>,
    packed_dimension_starts: Starts,
    /// Dimensions of type arguments naming an alias, with that name.
    override_dimensions: Vec<(String, celox_sv_syntax::Dimension)>,
    override_dimension_starts: Starts,
    /// Value parameter defaults of declarations and unit headers.
    parameter_defaults: Ranges,
    /// Value parameter defaults of parameter declarations.
    declared_defaults: Vec<ExprId>,
    declared_default_ranges: Ranges,
    /// Procedures, subroutines and DPI formal defaults.
    procedural: Ranges,
    /// Subroutines, void casts of discarded calls and indexed widths.
    cast_exclusions: Ranges,
    pub(super) callees: HashSet<ExprId>,
    /// Token spans of the callees of calls.
    pub(super) callee_spans: HashSet<(usize, usize)>,
    /// Expressions that are expression statements.
    pub(super) expression_statements: HashSet<ExprId>,
    /// Expressions that are constant values of a scope, and the roots they
    /// are under: none of what follows the name of a covergroup.
    constant_nodes: HashSet<ExprId>,
    /// Calls that require a constant value only if their enclosing
    /// ranges select something other than queues (7.10.1).
    range_calls: HashMap<ExprId, Vec<ExprId>>,
    /// Evaluated expressions in attribute values (5.12).
    attributes: Ranges,
    attribute_queries: Ranges,
    /// Member access by its receiver, for class parameter references (8.25).
    attribute_members: HashMap<ExprId, ExprId>,
    /// Source ranges of specify blocks.
    specify_blocks: Ranges,
    /// Parameter actuals/defaults and declaration dimensions (6.20.5).
    specparam_defaults: Ranges,
    specparam_forbidden: Ranges,
    specparam_writes: HashSet<ExprId>,
    /// End of each module timing constant declaration, by module and value name.
    module_specparams: HashMap<usize, HashMap<String, usize>>,
    /// A bare assignment-pattern key's value namespace depends on its target (10.9).
    named_pattern_keys: HashSet<ExprId>,
    /// Left operands of package or class scope resolution are namespace qualifiers (26.3, 8.23).
    pub(super) namespace_qualifiers: HashSet<ExprId>,
    /// Callee and first argument of every call with one.
    first_arguments: Vec<(ExprId, ExprId)>,
    first_argument_ranges: Ranges,
}

impl Facts {
    pub(crate) fn new(
        native: &celox_sv_syntax::Declarations,
        covergroups: &crate::source_tree::CovergroupInteriors,
    ) -> Self {
        use celox_sv_syntax::{BodyItemKind, ExprKind, ParameterKind, StatementKind};
        let controls = Ranges::new(native.body_items.iter().filter_map(|item| {
            matches!(
                item.kind,
                BodyItemKind::Conditional { .. }
                    | BodyItemKind::Case { .. }
                    | BodyItemKind::Loop { .. }
            )
            .then_some(item.tokens)
        }));
        let mut unit_starts = HashMap::default();
        for item in &native.body_items {
            if let BodyItemKind::Unit(id) = item.kind {
                unit_starts.entry(id).or_insert(item.tokens.start);
            }
        }
        let units = || native.units.iter().chain(&native.nested_units);
        let ports = units()
            .enumerate()
            .flat_map(|(unit, data)| (0..data.ports.len()).map(move |port| (unit, port)))
            .collect::<Vec<_>>();
        let port_starts = Starts::new(
            units()
                .flat_map(|unit| &unit.ports)
                .map(|port| port.tokens)
                .enumerate(),
        );
        // The dimension of a covergroup formal or of a coverpoint's type may
        // name a formal, which only the covergroup binds (19.3).
        let packed_dimensions = native
            .types
            .iter()
            .enumerate()
            .flat_map(|(ty, data)| {
                (0..data.packed_dimensions.len()).map(move |dimension| (ty, dimension))
            })
            .filter(|(ty, dimension)| {
                !covergroups.contain(native.types[*ty].packed_dimensions[*dimension].tokens)
            })
            .collect::<Vec<_>>();
        let packed_dimension_starts = Starts::new(
            packed_dimensions
                .iter()
                .map(|(ty, dimension)| native.types[*ty].packed_dimensions[*dimension].tokens)
                .enumerate(),
        );
        let override_dimensions = native
            .instantiations
            .iter()
            .flat_map(|instance| instance.parameters.iter().flatten())
            .filter_map(|argument| argument.value)
            .filter_map(|id| type_binding::argument_alias(id, native))
            .flat_map(|(name, dimensions)| {
                dimensions
                    .into_iter()
                    .map(move |dimension| (name.clone(), dimension))
            })
            .collect::<Vec<_>>();
        let override_dimension_starts = Starts::new(
            override_dimensions
                .iter()
                .map(|(_, dimension)| dimension.tokens)
                .enumerate(),
        );
        let declared = || {
            native
                .parameter_declarations
                .iter()
                .flat_map(|declaration| &declaration.parameters)
        };
        let headers = || units().flat_map(|unit| unit.parameters.iter().flatten());
        let parameter_defaults = Ranges::new(
            declared()
                .chain(headers())
                .filter_map(parameters::ownership::default)
                .map(|id| native.expression(id).tokens),
        );
        let declared_defaults = declared()
            .filter_map(parameters::ownership::default)
            .collect::<Vec<_>>();
        let declared_default_ranges = Ranges::new(
            declared_defaults
                .iter()
                .map(|id| native.expression(*id).tokens),
        );
        // A DPI default is bound by its wrapper, with the enum names
        // introduced by the prototype. Module-level checks lack that scope.
        let dpi_defaults = || {
            native
                .dpi_declarations
                .iter()
                .flat_map(|declaration| &declaration.ports)
                .filter_map(|port| port.default)
                .map(|root| native.expression(root).tokens)
        };
        let procedural = Ranges::new(
            native
                .procedures
                .iter()
                .map(|procedure| procedure.tokens)
                .chain(
                    native
                        .subroutines
                        .iter()
                        .map(|subroutine| subroutine.tokens),
                )
                .chain(dpi_defaults()),
        );
        // Discarded calls own a void cast as statement syntax. The statement
        // binder validates this wrapper; it is not an integral value cast.
        let void_casts = native.statements.iter().filter_map(|statement| {
            let StatementKind::Expression(root) = statement.kind else {
                return None;
            };
            let ExprKind::Cast { target, .. } = native.expression(root).kind else {
                return None;
            };
            let ExprKind::Type(id) = native.expression(target).kind else {
                return None;
            };
            matches!(&native.data_type(id).kind, celox_sv_syntax::DataTypeKind::Builtin(name) if name == "void")
                .then_some(native.expression(root).tokens)
        });
        let indexed_widths =
            native
                .expression_nodes()
                .filter_map(|(_, expression)| match &expression.kind {
                    ExprKind::Select { dimension, .. }
                        if matches!(
                            dimension.kind,
                            celox_sv_syntax::DimensionKind::Indexed { .. }
                        ) =>
                    {
                        Some(dimension.tokens)
                    }
                    _ => None,
                });
        let cast_exclusions = Ranges::new(void_casts.chain(indexed_widths));
        let callees: HashSet<ExprId> = native
            .expression_nodes()
            .filter_map(|(_, expression)| match expression.kind {
                ExprKind::Call { expression, .. } => Some(expression),
                _ => None,
            })
            .collect();
        let callee_spans = native
            .expression_nodes()
            .filter_map(|(_, expression)| match expression.kind {
                ExprKind::Call { expression, .. } => {
                    let tokens = native.expression(expression).tokens;
                    Some((tokens.start, tokens.end))
                }
                _ => None,
            })
            .collect();
        let expression_statements = native
            .statements
            .iter()
            .filter_map(|statement| match statement.kind {
                StatementKind::Expression(id) => Some(id),
                _ => None,
            })
            .collect();
        let mut constant_roots = declared()
            .chain(headers())
            .filter_map(|parameter| match parameter.kind {
                ParameterKind::Value { default, .. } => default,
                _ => None,
            })
            .collect::<Vec<_>>();
        for data in &native.types {
            for dimension in &data.packed_dimensions {
                dimension_expressions(dimension, &mut constant_roots);
            }
        }
        // Unpacked declaration bounds and expression forms retain their own
        // constant-value operands, even inside otherwise runtime statements.
        for unit in units() {
            for port in &unit.ports {
                for dimension in &port.dimensions {
                    dimension_expressions(dimension, &mut constant_roots);
                }
            }
        }
        for declaration in &native.data_declarations {
            if let celox_sv_syntax::DataDeclaration::Variables(declaration)
            | celox_sv_syntax::DataDeclaration::Constructed(declaration) = declaration
            {
                for dimension in declaration
                    .variables
                    .iter()
                    .flat_map(|variable| &variable.dimensions)
                {
                    dimension_expressions(dimension, &mut constant_roots);
                }
            }
        }
        for declaration in &native.net_declarations {
            for dimension in declaration
                .variables
                .iter()
                .flat_map(|variable| &variable.dimensions)
            {
                dimension_expressions(dimension, &mut constant_roots);
            }
        }
        let specparam_defaults = Ranges::new(
            native
                .parameter_declarations
                .iter()
                .filter(|declaration| declaration.specparam)
                .flat_map(|declaration| &declaration.parameters)
                .filter_map(parameters::ownership::default)
                .map(|id| native.expression(id).tokens),
        );
        let path_delays = Ranges::new(
            native
                .body_items
                .iter()
                .filter_map(|item| match &item.kind {
                    BodyItemKind::Specify(block) => Some(&block.paths),
                    _ => None,
                })
                .flatten()
                .flat_map(|path| &path.delays)
                .map(|id| native.expression(*id).tokens),
        );
        let mut module_specparams = HashMap::default();
        let mut named_pattern_keys = HashSet::default();
        let mut namespace_qualifiers = HashSet::default();
        if !specparam_defaults.is_empty() {
            for unit in units() {
                for parameter in unit
                    .parameter_declarations
                    .iter()
                    .map(|id| native.parameter_declaration(*id))
                    .filter(|decl| decl.specparam)
                    .flat_map(|decl| &decl.parameters)
                {
                    module_specparams
                        .entry(unit.tokens.start)
                        .or_insert_with(HashMap::default)
                        .insert(parameter.name.value().to_owned(), parameter.tokens.end);
                }
            }
        }
        let attributes = Ranges::new(native.attribute_values().iter().copied());
        if !specparam_defaults.is_empty() || !path_delays.is_empty() || !attributes.is_empty() {
            for (_, expression) in native.expression_nodes() {
                match &expression.kind {
                    ExprKind::Pattern { items, .. } => named_pattern_keys.extend(
                        items
                            .iter()
                            .filter_map(|item| item.key)
                            .filter(|&id| matches!(native.expression(id).kind, ExprKind::Name(_))),
                    ),
                    ExprKind::Member {
                        expression,
                        separator,
                        ..
                    } if separator == "::" => {
                        namespace_qualifiers
                            .insert(expression_binding::ungroup(*expression, native));
                    }
                    _ => {}
                }
            }
        }
        let mut specparam_writes = HashSet::default();
        let specparam_forbidden = if !specparam_defaults.is_empty() {
            let mut targets = native
                .statements
                .iter()
                .filter_map(|s| match s.kind {
                    StatementKind::Assignment { left, .. } => Some(left),
                    _ => None,
                })
                .chain(
                    native
                        .assign_statements
                        .iter()
                        .flat_map(|s| s.assignments.iter().map(|a| a.left)),
                )
                .chain(
                    native
                        .expression_nodes()
                        .filter_map(|(_, expr)| match &expr.kind {
                            ExprKind::Assignment { left, .. } => Some(*left),
                            ExprKind::Unary {
                                operator,
                                expression,
                                ..
                            } if matches!(operator.as_str(), "++" | "--") => Some(*expression),
                            _ => None,
                        }),
                )
                .collect::<Vec<_>>();
            while let Some(id) = targets.pop() {
                match &native.expression(id).kind {
                    ExprKind::Name(_) => {
                        specparam_writes.insert(id);
                    }
                    ExprKind::Group(base)
                    | ExprKind::Select {
                        expression: base, ..
                    }
                    | ExprKind::Member {
                        expression: base, ..
                    } => targets.push(*base),
                    ExprKind::Concatenation(parts) => targets.extend(parts),
                    _ => {}
                }
            }
            let overrides = native
                .instantiations
                .iter()
                .flat_map(|inst| inst.parameters.iter().flatten())
                .filter_map(|arg| arg.value)
                .chain(
                    native
                        .body_items
                        .iter()
                        .filter_map(|item| match &item.kind {
                            BodyItemKind::Defparam(assignments) => Some(assignments),
                            _ => None,
                        })
                        .flatten()
                        .map(|assignment| assignment.value),
                );
            let dimensions = declared()
                .chain(headers())
                .flat_map(|p| match &p.kind {
                    ParameterKind::Value { dimensions, .. } => dimensions.as_slice(),
                    _ => &[],
                })
                .chain(native.subroutines.iter().flat_map(|sub| {
                    sub.ports
                        .iter()
                        .flatten()
                        .chain(sub.port_declarations.iter().flat_map(|decl| &decl.ports))
                        .flat_map(|port| &port.dimensions)
                }));
            Ranges::new(
                constant_roots
                    .iter()
                    .copied()
                    .filter(|id| !specparam_defaults.contains(native.expression(*id).tokens))
                    .chain(overrides)
                    .map(|id| native.expression(id).tokens)
                    .chain(dimensions.map(|dim| dim.tokens))
                    .chain(
                        native
                            .statements
                            .iter()
                            .filter_map(|statement| match &statement.kind {
                                StatementKind::Declaration(
                                    celox_sv_syntax::LocalDeclaration::Variables(decl)
                                    | celox_sv_syntax::LocalDeclaration::Constructed(decl),
                                ) => Some(decl),
                                _ => None,
                            })
                            .flat_map(|decl| &decl.variables)
                            .flat_map(|var| var.dimensions.iter().map(|dim| dim.tokens)),
                    ),
            )
        } else {
            Ranges::default()
        };
        for data in &native.types {
            if let celox_sv_syntax::DataTypeKind::Enum { items, .. } = &data.kind {
                constant_roots.extend(items.iter().filter_map(|item| item.value));
            }
        }
        for item in &native.body_items {
            if let BodyItemKind::ElaborationTask(task) = &item.kind {
                constant_roots.extend(task.arguments.iter().flatten().copied());
            }
        }
        let mut select_ranges = Vec::new();
        let mut attribute_queries = Vec::new();
        let mut attribute_members = HashMap::default();
        for (id, expression) in native.expression_nodes() {
            if attributes.contains(expression.tokens) {
                // Value-independent enum methods and the type operator can
                // inspect a variable without reading it (6.19.5, 6.23).
                match &expression.kind {
                    ExprKind::Member {
                        expression,
                        name,
                        separator,
                    } if separator == "."
                        && matches!(name.value(), "first" | "last" | "num")
                        && callees.contains(&id) =>
                    {
                        attribute_queries.push(native.expression(*expression).tokens);
                    }
                    ExprKind::Member {
                        expression,
                        separator,
                        ..
                    } if separator == "." => {
                        attribute_members
                            .insert(expression_binding::ungroup(*expression, native), id);
                    }
                    ExprKind::Type(ty) => attribute_queries.extend(
                        parameters::skipped::type_operator_operands(*ty, native)
                            .into_iter()
                            .map(|id| native.expression(id).tokens),
                    ),
                    ExprKind::Name(_) | ExprKind::Call { .. } => constant_roots.push(id),
                    _ => {}
                }
            }
            match &expression.kind {
                ExprKind::Replication { count, .. } => constant_roots.push(*count),
                ExprKind::Select { dimension, .. } | ExprKind::StreamSelect { dimension, .. } => {
                    match dimension.kind {
                        celox_sv_syntax::DimensionKind::Indexed { width, .. } => {
                            constant_roots.push(width)
                        }
                        celox_sv_syntax::DimensionKind::Range { left, right } => {
                            if let ExprKind::Select {
                                expression: base, ..
                            } = expression.kind
                            {
                                select_ranges.push((base, dimension.tokens, left, right));
                            } else {
                                constant_roots.extend([left, right]);
                            }
                        }
                        _ => {}
                    }
                }
                _ => {}
            }
        }
        // The constant-function scan still needs every potential bound.
        // Visit required constants first so an enclosing queue range can
        // never exempt a parameter, replication count or indexed width.
        let bounds = Ranges::new(select_ranges.iter().map(|&(_, tokens, ..)| tokens));
        let roots = constant_roots.into_iter().map(|id| (id, false)).chain(
            select_ranges
                .iter()
                .flat_map(|&(_, _, left, right)| [(left, true), (right, true)]),
        );
        let mut range_calls = HashMap::default();
        let mut constant_nodes = HashSet::default();
        let mut pending = Vec::new();
        for (root, range) in roots {
            if covergroups.contain(native.expression(root).tokens) {
                continue;
            }
            pending.push(root);
            while let Some(id) = pending.pop() {
                if !constant_nodes.insert(id) {
                    continue;
                }
                let expr = native.expression(id);
                if range
                    && (matches!(expr.kind, ExprKind::Call { .. })
                        || matches!(&expr.kind, ExprKind::Name(name) if name.spelling.starts_with('$') && name.spelling != "$"))
                {
                    let bases = bounds
                        .containing(expr.tokens)
                        .into_iter()
                        .map(|i| select_ranges[i].0)
                        .collect();
                    range_calls.insert(id, bases);
                }
                pending.extend(parameters::skipped::children(id, native));
            }
        }
        let first_arguments = native
            .expression_nodes()
            .filter_map(|(_, expression)| match &expression.kind {
                ExprKind::Call {
                    expression: callee,
                    arguments,
                } => Some((*callee, arguments.first()?.value?)),
                _ => None,
            })
            .collect::<Vec<_>>();
        let first_argument_ranges = Ranges::new(
            first_arguments
                .iter()
                .map(|(_, id)| native.expression(*id).tokens),
        );
        Self {
            controls,
            unit_starts,
            ports,
            port_starts,
            packed_dimensions,
            packed_dimension_starts,
            override_dimensions,
            override_dimension_starts,
            parameter_defaults,
            declared_defaults,
            declared_default_ranges,
            procedural,
            cast_exclusions,
            callees,
            callee_spans,
            expression_statements,
            specify_blocks: Ranges::new(native.body_items.iter().filter_map(|item| {
                matches!(item.kind, BodyItemKind::Specify(_)).then_some(item.tokens)
            })),
            specparam_defaults,
            specparam_forbidden,
            specparam_writes,
            module_specparams,
            named_pattern_keys,
            namespace_qualifiers,
            constant_nodes,
            range_calls,
            attributes,
            attribute_queries: Ranges::new(attribute_queries),
            attribute_members,
            first_arguments,
            first_argument_ranges,
        }
    }

    pub(super) fn bare_value_name<'a>(
        &self,
        native: &'a celox_sv_syntax::Declarations,
        id: ExprId,
    ) -> Option<&'a str> {
        match &native.expression(id).kind {
            celox_sv_syntax::ExprKind::Name(name) if !self.namespace_qualifiers.contains(&id) => {
                Some(name.value())
            }
            _ => None,
        }
    }

    pub(super) fn specparam_default(
        tree: &SyntaxTree,
        tokens: celox_sv_syntax::TokenRange,
    ) -> bool {
        Self::of(tree).specparam_defaults.contains(tokens)
    }

    pub(super) fn named_pattern_key(tree: &SyntaxTree, id: ExprId) -> bool {
        Self::of(tree).named_pattern_keys.contains(&id)
    }

    pub(super) fn has_specify_blocks(tree: &SyntaxTree) -> bool {
        !Self::of(tree).specify_blocks.is_empty()
    }

    pub(super) fn of(tree: &SyntaxTree) -> &Self {
        &tree.spans().validation
    }

    /// The expressions that are constant values of a scope, and their
    /// operands (see [`Self::constant_roots`]).
    pub(super) fn constant_nodes(&self) -> &HashSet<ExprId> {
        &self.constant_nodes
    }
}

/// Validate authored native owners, excluding generate branches until their
/// elaborated item carries the appropriate lexical environment.
fn validate_scope(
    item: Option<&generate::Item>,
    syntax_tree: &AnalysisContext<'_>,
    session: &mut Session,
    indexed_dimensions: &PackedDimensions,
    variables: &mut Option<HashMap<String, bool>>,
) -> Converted<bool> {
    use celox_sv_syntax::{BodyItemKind, DataTypeKind, DimensionKind, ExprKind};
    let native = syntax_tree.declarations();
    let spans = syntax_tree.spans();
    let facts = Facts::of(syntax_tree);
    let owner = item.map(|item| item.id);
    let defer_generate = owner.is_none() && elaborates_generate_items(syntax_tree);
    let items = owner.map_or_else(|| syntax_tree.body_membership(), |id| Ok(vec![id]))?;
    validate_body_items(&items, native, !defer_generate)?;
    parameters::skipped::validate_scope(
        owner,
        defer_generate,
        syntax_tree,
        session,
        indexed_dimensions,
    )?;
    let const_env = &indexed_dimensions.const_env;
    let type_aliases = &indexed_dimensions.type_aliases;
    let mut ranges = items
        .iter()
        .map(|id| native.body_item(*id).tokens)
        .collect::<Vec<_>>();
    if owner.is_none()
        && let Ok(unit) = syntax_tree.root_unit()
    {
        let start = match syntax_tree.scope_handle() {
            crate::source_tree::ScopeHandle::Compilation => unreachable!(),
            crate::source_tree::ScopeHandle::SourceUnit(id) => {
                native.source_items.iter().find_map(|item| {
                    (item.kind == celox_sv_syntax::SourceItemKind::Unit(id))
                        .then_some(item.tokens.start)
                })
            }
            crate::source_tree::ScopeHandle::Unit(id) => facts.unit_starts.get(&id).copied(),
        }
        .ok_or_else(|| AnalyzerError::Parse("native root authored owner is absent".into()))?;
        ranges.push(celox_sv_syntax::TokenRange {
            start,
            end: unit.header.end,
        });
    }
    let scope = Ranges::new(ranges);
    let ranges = scope.union();
    let no_controls = Ranges::default();
    let excluded = if defer_generate {
        &facts.controls
    } else {
        &no_controls
    };
    for id in &items {
        if let BodyItemKind::Specify(block) = &native.body_item(*id).kind
            && block.paths.is_empty()
        {
            parameters::specify_block_paths(block, syntax_tree, session, indexed_dimensions)?;
        }
    }
    let selected = |tokens| {
        scope.contains(tokens)
            && !excluded.contains(tokens)
            && !facts.specify_blocks.contains(tokens)
    };
    let candidates = spans.expressions.within(&ranges);
    timescales::validate_queries(syntax_tree, &candidates, &scope, excluded)?;
    reject_constant_calls(
        native,
        &selected,
        &candidates,
        syntax_tree,
        session,
        indexed_dimensions,
        item,
    )?;
    // The generic interconnect nets and ports of the scope (6.6.8), whose
    // uses outside port and terminal connections are rejected below.
    let mut interconnect_names: Vec<String> = Vec::new();
    for index in facts.port_starts.within(&ranges) {
        let (unit, port) = facts.ports[index];
        let unit = native
            .units
            .get(unit)
            .unwrap_or_else(|| &native.nested_units[unit - native.units.len()]);
        let port = &unit.ports[port];
        if !selected(port.tokens) {
            continue;
        }
        if port
            .data_type
            .is_some_and(|id| matches!(native.data_type(id).kind, DataTypeKind::Enum { .. }))
        {
            return Err(unsupported("enum port"));
        }
        if let Some(net_type) = &port.net_type {
            if net_type == "trireg" {
                return Err(unsupported("trireg port charge sharing"));
            }
            if net_type == "interconnect"
                && let celox_sv_syntax::PortKind::Named(name) = &port.kind
            {
                interconnect_names.push(instances::normalize_identifier(&name.spelling));
            }
        }
    }
    for index in spans.net_declarations.within(&ranges) {
        let net = &native.net_declarations[index];
        if !selected(net.tokens) {
            continue;
        }
        if net.net_type == "trireg" && net.delay.is_some() {
            return Err(unsupported("trireg net delays and charge decay"));
        }
        if net.net_type == "interconnect" {
            interconnect_names.extend(
                net.variables
                    .iter()
                    .map(|variable| instances::normalize_identifier(&variable.name.spelling)),
            );
        }
        if net
            .variables
            .iter()
            .any(|variable| !variable.dimensions.is_empty() && variable.value.is_some())
        {
            return Err(unsupported("net declaration assignment"));
        }
    }
    for index in spans.body_items.within(&ranges) {
        let item = &native.body_items[index];
        if !selected(item.tokens) {
            continue;
        }
        if let BodyItemKind::Unconverted { category, .. } = &item.kind {
            let diagnostic = match category.as_str() {
                "bind" => Some("bind directive"),
                "interconnect" => Some("interconnect net declaration"),
                "specify" => Some("specify block"),
                "assert" | "assume" | "cover" | "restrict" => {
                    let mut tokens = native
                        .token_slice()
                        .range(item.tokens.range())
                        .filter(|token| !token.is_trivia())
                        .skip_while(|token| token.text != category.as_str());
                    tokens.next();
                    Some(
                        if tokens
                            .next()
                            .is_some_and(|token| matches!(token.text, "#" | "final"))
                        {
                            "module deferred immediate assertion"
                        } else {
                            "concurrent assertion"
                        },
                    )
                }
                "and" | "nand" | "or" | "nor" | "xor" | "xnor" | "buf" | "not" | "bufif0"
                | "bufif1" | "notif0" | "notif1" | "nmos" | "pmos" | "cmos" | "rnmos" | "rpmos"
                | "rcmos" | "tran" | "rtran" | "tranif0" | "tranif1" | "rtranif0" | "rtranif1"
                | "pullup" | "pulldown" => Some("gate primitive instantiation"),
                _ => None,
            };
            if let Some(diagnostic) = diagnostic {
                return Err(unsupported(diagnostic));
            }
        }
    }
    // An interconnect net or port may only express port and terminal
    // connections: it shall not be used in a procedural context, in a
    // continuous or procedural continuous assignment, or in any expression
    // other than a net_lvalue of interconnect nets (6.6.8). Instance items
    // carry the allowed connections; every other authored item that names
    // one is a forbidden use. Generate wrappers are skipped: their inner
    // items are visited on their own. So is a covergroup, whose formals
    // and labels the scope does not bind.
    if !interconnect_names.is_empty() {
        let forbidden_use = |tokens: &celox_sv_syntax::TokenRange| {
            native
                .token_slice()
                .range(tokens.range())
                .filter_map(|token| token.identifier())
                .map(instances::normalize_identifier)
                .find(|name| interconnect_names.contains(name))
        };
        for index in spans.body_items.within(&ranges) {
            let item = &native.body_items[index];
            if !selected(item.tokens) {
                continue;
            }
            // A net declaration is allowed, but its initializer is a
            // continuous assignment, where an interconnect may not be
            // used (6.6.8).
            if let BodyItemKind::Net(id) = item.kind {
                let declaration = native.net_declaration(id);
                for variable in &declaration.variables {
                    if let Some(value) = variable.value
                        && let Some(name) = forbidden_use(&native.expression(value).tokens)
                    {
                        return Err(unsupported(format!(
                            "interconnect net `{name}` used outside a port or terminal connection"
                        )));
                    }
                }
                continue;
            }
            if matches!(
                item.kind,
                BodyItemKind::Instance(_)
                    | BodyItemKind::Region(_)
                    | BodyItemKind::Block { .. }
                    | BodyItemKind::Conditional { .. }
                    | BodyItemKind::Case { .. }
                    | BodyItemKind::Loop { .. }
                    | BodyItemKind::Covergroup(_)
                    | BodyItemKind::Unconverted { .. }
            ) {
                continue;
            }
            if let Some(name) = forbidden_use(&item.tokens) {
                return Err(unsupported(format!(
                    "interconnect net `{name}` used outside a port or terminal connection"
                )));
            }
        }
    }
    for id in spans.types.within(&ranges) {
        let data = native.data_type(id);
        if !selected(data.tokens) {
            continue;
        }
        // A structure of a class may name the typedefs of the class and its
        // bases, which only the class scope resolves; the class binds it.
        if native
            .classes
            .iter()
            .any(|class| contains(class.tokens, data.tokens))
        {
            continue;
        }
        if matches!(data.kind, DataTypeKind::Struct { .. })
            && type_binding::bind(id, syntax_tree, session, indexed_dimensions)?.is_none()
        {
            return Err(unsupported(
                "unpacked struct, union, or unsupported packed struct member",
            ));
        }
    }
    let override_dimensions = facts
        .override_dimension_starts
        .within(&ranges)
        .into_iter()
        .map(|index| &facts.override_dimensions[index])
        .filter(|(name, _)| type_aliases.contains_key(name))
        .map(|(_, dimension)| dimension);
    for dimension in facts
        .packed_dimension_starts
        .within(&ranges)
        .into_iter()
        .map(|index| {
            let (ty, dimension) = facts.packed_dimensions[index];
            &native.types[ty].packed_dimensions[dimension]
        })
        .chain(override_dimensions)
        .filter(|dimension| selected(dimension.tokens))
    {
        let DimensionKind::Range { left, right } = dimension.kind else {
            continue;
        };
        for id in [left, right] {
            let bound = if matches!(native.expression(id).kind, ExprKind::Literal(_)) {
                constant_binding::expression(
                    id,
                    native,
                    syntax_tree,
                    session,
                    const_env,
                    type_aliases,
                )?
            } else {
                // Casts need the original four-state values of parameters,
                // not just the integers in the numeric environment.
                constant_binding::bind_in(id, native, syntax_tree, session, indexed_dimensions)?
            }
            .ok_or_else(|| unsupported("unsupported packed range"))?;
            // Check the resulting value, including four-state parameters
            // kept only as literals. Operations can mask an unknown bit.
            let unknown = match &bound {
                ConstExpr::Literal(text) => constants::literal_has_unknown_bits(text),
                _ => selects::const_index_has_unknown_value(
                    &constant_binding::with_wide_literals(bound, indexed_dimensions),
                    indexed_dimensions,
                ),
            };
            if unknown {
                // This pass has the module or generate item's constants. A
                // nested scope may bind a name in this bound differently.
                let operands = spans.expressions.within(&[native.expression(id).tokens]);
                if operands.into_iter().any(|operand| {
                    facts.bare_value_name(native, operand).is_some_and(|name| {
                        local_constant_shadow(
                            syntax_tree,
                            session,
                            indexed_dimensions,
                            name,
                            operand,
                        )
                    })
                }) {
                    continue;
                }
                return Err(AnalyzerError::Parse(
                    "packed range bound contains X or Z (IEEE 1800-2023 7.4.1)".into(),
                ));
            }
        }
    }
    for &id in &candidates {
        let expression = native.expression(id);
        match &expression.kind {
            ExprKind::Select {
                expression: base,
                dimension,
            } if selected(expression.tokens) => {
                // The bounds of a part-select of a vector shall be constant
                // (11.5.1); only an indexed part-select has a variable
                // position. A slice of a queue may have variable bounds
                // (7.10.1).
                if let DimensionKind::Range { left, right } = dimension.kind
                    && !facts.parameter_defaults.contains(dimension.tokens)
                    && let ExprKind::Name(selected) = &native
                        .expression(expression_binding::ungroup(*base, native))
                        .kind
                    && variables
                        .get_or_insert_with(|| element_variables(syntax_tree))
                        .get(&instances::normalize_identifier(&selected.spelling))
                        == Some(&false)
                {
                    for bound in [left, right] {
                        if let Some(name) = variable_read(
                            bound,
                            native,
                            spans,
                            indexed_dimensions,
                            variables.get_or_insert_with(|| element_variables(syntax_tree)),
                        ) {
                            return Err(AnalyzerError::NonConstantExpression {
                                construct: "a bound of a part-select".into(),
                                name,
                            });
                        }
                    }
                }
                if let DimensionKind::Indexed { width, .. } = dimension.kind {
                    if facts.parameter_defaults.contains(dimension.tokens) {
                        continue;
                    }
                    // IEEE 1800-2023 11.5.1 permits a variable base. Its
                    // expression is bound after variable types are available;
                    // only the width requires constant validation here.
                    // A method of an object gives no width (13.4.3); its class
                    // is not bound yet, but its receiver is no value.
                    if let Some(name) =
                        value_less_method_call(width, native, syntax_tree, indexed_dimensions)
                    {
                        return Err(AnalyzerError::NonConstantMethodCall {
                            construct: "the width of an indexed part-select".into(),
                            name,
                        });
                    }
                    check_indexed_width(width, syntax_tree, session, indexed_dimensions)?;
                }
            }
            // A replication of zero copies has no size; it appears only in a
            // concatenation with an operand of positive size (11.4.12.1).
            ExprKind::Concatenation(operands)
            | ExprKind::Replication {
                expressions: operands,
                ..
            } if !operands.is_empty()
                && selected(expression.tokens)
                && operands.iter().all(|operand| {
                    zero_replication(*operand, native, syntax_tree, session, indexed_dimensions)
                }) =>
            {
                return Err(AnalyzerError::InvalidReplication(
                    "a replication of zero copies is the only operand of a concatenation".into(),
                ));
            }
            ExprKind::Binary {
                left,
                operator,
                right,
            } if matches!(operator.as_str(), "==?" | "!=?")
                && selected(expression.tokens)
                && [*left, *right]
                    .into_iter()
                    .any(|operand| real_operand(operand, native, syntax_tree)) =>
            {
                return Err(AnalyzerError::IllegalOperand {
                    operator: operator.clone(),
                    operand: "real",
                });
            }
            _ => {}
        }
    }
    for id in &candidates {
        let expression = native.expression(*id);
        let celox_sv_syntax::ExprKind::Cast {
            target,
            expression: operand,
        } = expression.kind
        else {
            continue;
        };
        let at = expression.tokens.start;
        if scope.covers(at)
            && !excluded.covers(at)
            // The statement binder checks procedural casts where the
            // block's own typedefs and size parameters are visible.
            && !facts.procedural.covers(at)
            && !facts.cast_exclusions.covers(at)
            && !facts
                .declared_default_ranges
                .covering(at)
                .into_iter()
                .any(|index| {
                    parameters::skipped::needs_selected(
                        syntax_tree,
                        facts.declared_defaults[index],
                        native,
                    )
                })
            // A cast to a type that is not integral packs its operand as a
            // stream does instead (6.24.3).
            && !super::expression_types::cast_type(
                syntax_tree,
                session,
                target,
                native,
                indexed_dimensions,
            )
            .is_some_and(|ty| {
                !matches!(session.types.data(ty), super::semantic_types::TyData::Packed(_))
            })
            && expression_binding::cast_target_class(
                syntax_tree,
                session,
                target,
                native,
                indexed_dimensions,
            )
            .is_none()
        {
            expression_binding::cast_target_native(
                target,
                operand,
                native,
                syntax_tree,
                session,
                indexed_dimensions,
            )?;
        }
    }
    let mut native_bits = candidates.iter().copied().filter(|id| {
        let expression = native.expression(*id);
        let celox_sv_syntax::ExprKind::Call { expression: callee, .. } = expression.kind else { return false; };
        if !matches!(&native.expression(callee).kind, celox_sv_syntax::ExprKind::Name(name) if matches!(name.spelling.as_str(),"$bits"|"$size"|"$dimensions"|"$unpacked_dimensions"|"$left"|"$right"|"$low"|"$high"|"$increment"|"$isunbounded")) { return false; }
        let at = expression.tokens.start;
        selected(expression.tokens) && !facts.procedural.covers(at)
    }).collect::<Vec<_>>();
    native_bits.sort_by_key(|id| native.expression(*id).tokens.start);
    for root in native_bits {
        if let celox_sv_syntax::ExprKind::Call {
            expression: callee, ..
        } = native.expression(root).kind
            && expression_binding::native_name(syntax_tree, callee, native).as_deref()
                == Some("$isunbounded")
        {
            expression_binding::bind(root, syntax_tree, session, indexed_dimensions)?;
        } else {
            dimensions::query_value(root, syntax_tree, session, indexed_dimensions)?
                .ok_or_else(|| unsupported("operand of native type query"))?;
        }
    }

    // An elaborated copy of this same assignment visits exactly the same
    // tokens. Only reuse structural checks: no timing constants, calls,
    // data queries, range bounds, casts or replication counts. Each copy
    // still binds its own lvalue and RHS against its generate environment.
    Ok(
        owner.is_some_and(|id| matches!(native.body_item(id).kind, BodyItemKind::Assign(_)))
            && facts.module_specparams.is_empty()
            && candidates.iter().all(|&id| {
                !facts.constant_nodes.contains(&id)
                    && match &native.expression(id).kind {
                        ExprKind::Name(_) | ExprKind::Literal(_) => true,
                        ExprKind::Select { dimension, .. } => {
                            matches!(dimension.kind, DimensionKind::Index(_))
                        }
                        _ => false,
                    }
            })
            && spans.types.within(&ranges).is_empty()
            && facts.packed_dimension_starts.within(&ranges).is_empty()
            && facts.override_dimension_starts.within(&ranges).is_empty(),
    )
}

fn dimension_expressions(
    dimension: &celox_sv_syntax::Dimension,
    expressions: &mut Vec<celox_sv_syntax::ExprId>,
) {
    use celox_sv_syntax::DimensionKind;
    match dimension.kind {
        DimensionKind::Index(id) => expressions.push(id),
        DimensionKind::Range { left, right } => expressions.extend([left, right]),
        DimensionKind::Indexed { base, width, .. } => expressions.extend([base, width]),
        DimensionKind::Queue(id) => expressions.extend(id),
        _ => {}
    }
}

/// Local declarations and formals can hide a constant, even in a
/// subroutine written before the module declares the constant (6.20.5).
pub(super) fn local_constant_shadow(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dimensions: &PackedDimensions,
    name: &str,
    id: ExprId,
) -> bool {
    use celox_sv_syntax::{LocalDeclaration, StatementKind};
    let native = tree.declarations();
    let tokens = native.expression(id).tokens;
    let within = |scope: celox_sv_syntax::TokenRange| contains(scope, tokens);
    let enumerates = |ty| {
        let ty = native.data_type(ty);
        let celox_sv_syntax::DataTypeKind::Enum { items, .. } = &ty.kind else {
            return false;
        };
        // An initializer can already refer to preceding enumeration members.
        let preceding = if ty.tokens.end <= tokens.start {
            items.len()
        } else {
            items
                .iter()
                .position(|item| {
                    item.value
                        .is_some_and(|id| within(native.expression(id).tokens))
                        || item
                            .dimensions
                            .iter()
                            .any(|dimension| within(dimension.tokens))
                })
                .unwrap_or(0)
        };
        items[..preceding]
            .iter()
            .any(|item| item.name.value() == name)
    };
    let declares = |items: &[celox_sv_syntax::StatementId]| {
        items.iter().any(|id| {
            let statement = native.statement(*id);
            if statement.tokens.start >= tokens.start {
                return false;
            }
            match &statement.kind {
                StatementKind::Declaration(
                    LocalDeclaration::Variables(decl) | LocalDeclaration::Constructed(decl),
                ) => {
                    enumerates(decl.data_type)
                        || decl
                            .variables
                            .iter()
                            .any(|var| var.name.value() == name && var.tokens.start < tokens.start)
                }
                StatementKind::Declaration(LocalDeclaration::PackageBinding(id)) => {
                    scope::imported(tree).block_imports
                        .get(&native.package_binding(*id).tokens.start)
                        .is_some_and(|bindings| bindings.contains_key(name))
                }
                StatementKind::Declaration(LocalDeclaration::TypeAlias(id)) => {
                    let alias = native.type_alias(*id);
                    (alias.name.value() == name && alias.tokens.end <= tokens.start)
                        || matches!(alias.target, celox_sv_syntax::TypeAliasTarget::DataType(ty) if enumerates(ty))
                }
                StatementKind::Declaration(LocalDeclaration::Parameters(id)) => native
                    .parameter_declaration(*id)
                    .parameters
                    .iter()
                    .any(|p| (p.name.value() == name && p.tokens.end <= tokens.start)
                        || matches!(p.kind, celox_sv_syntax::ParameterKind::Value { data_type, .. } if enumerates(data_type))),
                _ => false,
            }
        })
    };
    native.subroutines.iter().any(|sub| {
        within(sub.tokens)
            && (sub
                .ports
                .iter()
                .flatten()
                .chain(sub.port_declarations.iter().flat_map(|decl| &decl.ports))
                .any(|port| {
                    enumerates(port.data_type)
                        || port.name.as_ref().is_some_and(|n| n.value() == name)
                })
                || declares(&sub.items))
    }) || native.statements.iter().any(|statement| {
        within(statement.tokens)
            && match &statement.kind {
                StatementKind::Block { items, .. } | StatementKind::Parallel { items, .. } => {
                    declares(items)
                }
                StatementKind::Loop { kind: celox_sv_syntax::LoopSyntax::For(header), .. } => {
                    matches!(&header.initialization, Some(celox_sv_syntax::ForInitialization::Declarations(decls))
                        if decls.iter().any(|d| enumerates(d.data_type) || d.variables.iter().any(|var|
                            var.name.value() == name && var.tokens.start <= tokens.start)))
                }
                StatementKind::Loop { kind: celox_sv_syntax::LoopSyntax::Foreach(header), .. } =>
                    header.variables.iter().flatten().any(|index| index.value() == name),
                _ => false,
            }
    }) || class_shadows_constant(tree, session, dimensions, name, id, enumerates)
}

/// Whether `name` belongs to a class containing this expression.
fn class_shadows_constant(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dimensions: &PackedDimensions,
    name: &str,
    id: ExprId,
    enumerates: impl Fn(celox_sv_syntax::TypeId) -> bool,
) -> bool {
    let native = tree.declarations();
    if native.classes.is_empty() {
        return false;
    }
    let tokens = native.expression(id).tokens;
    let within = |range| contains(range, tokens);
    // A method body, including an out-of-block definition, sees the
    // members of its class and its bases before the surrounding module.
    let external = native
        .subroutines
        .iter()
        .find_map(|sub| match sub.scope.as_slice() {
            [owner] if within(sub.tokens) => Some(owner.name.value()),
            _ => None,
        });
    for class in classes::scope_declarations(tree)
        .filter(|class| within(class.tokens) || external == Some(class.name.value()))
    {
        let property = class.properties.iter().any(|property| {
            let decl = &property.declaration;
            enumerates(decl.data_type)
                || decl
                    .variables
                    .iter()
                    .any(|var| var.name.value() == name && var.tokens.start < tokens.start)
        });
        let parameter = class
            .parameter_ports
            .into_iter()
            .chain(class.parameters.iter().copied())
            .flat_map(|id| &native.parameter_declaration(id).parameters)
            .any(|p| p.name.value() == name && p.tokens.end <= tokens.start);
        let alias = class.type_aliases.iter().map(|&id| native.type_alias(id)).any(|ty| {
            (ty.name.value() == name && ty.tokens.end <= tokens.start) ||
                matches!(ty.target, celox_sv_syntax::TypeAliasTarget::DataType(t) if enumerates(t))
        });
        // An explicit method call can precede the method declaration (23.8.1).
        let method = class
            .methods
            .iter()
            .map(|m| native.subroutine(m.subroutine))
            .any(|m| {
                m.name.value() == name
                    && (m.tokens.start < tokens.start || Facts::of(tree).callees.contains(&id))
            });
        if property || parameter || alias || method {
            return true;
        }
        if let Some(base) = &class.base
            && let Ok(Some(ty)) =
                type_binding::binding::bind_in(base.data_type, native, tree, session, dimensions)
            && let Some(class_name) = ty.class_in(&session.types)
            && classes::specializations::has_member(tree, session, &class_name, name, dimensions)
        {
            return true;
        }
    }
    false
}

/// Data-query operands are unevaluated even when their enclosing owner is a
/// constant value. Native spans identify those operands without parser nodes.
fn reject_constant_calls(
    native: &celox_sv_syntax::Declarations,
    selected: &impl Fn(celox_sv_syntax::TokenRange) -> bool,
    candidates: &[ExprId],
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dimensions: &PackedDimensions,
    item: Option<&generate::Item>,
) -> Converted<()> {
    let facts = Facts::of(tree);
    if !facts.module_specparams.is_empty()
        && let Ok(unit) = tree.root_unit()
        && let Some(declarations) = facts.module_specparams.get(&unit.tokens.start)
    {
        for &id in candidates {
            let expression = native.expression(id);
            if !selected(expression.tokens) || facts.named_pattern_keys.contains(&id) {
                continue;
            }
            if let Some(name) = facts.bare_value_name(native, id)
                && !item.is_some_and(|item| item.shadows(name))
            {
                validate_specparam_name(tree, session, dimensions, name, id, declarations, facts)?;
            }
        }
    }
    // Queue ranges can use runtime bounds, including calls that read
    // module variables. Resolve the receiver in the active scope before
    // consulting the constant-only lowering of a function.
    let mut runtime = HashSet::default();
    if !facts.range_calls.is_empty() {
        let mut queue = |&base: &ExprId| {
            let ty = dimensions::query_context_for_operand(base, tree, session, dimensions)
                .and_then(|context| {
                    expression_types::type_of(tree, session, base, native, &context)
                });
            ty.is_ok_and(|ty| {
                matches!(
                    session.types.data(ty),
                    semantic_types::TyData::Array {
                        kind: semantic_types::ArrayKind::Queue { .. },
                        ..
                    }
                )
            })
        };
        for &id in candidates {
            if let Some(bases) = facts.range_calls.get(&id)
                && selected(native.expression(id).tokens)
                && !bases.is_empty()
                && bases.iter().all(&mut queue)
            {
                runtime.insert(id);
            }
        }
    }
    validate_constant_calls(tree, session, dimensions, item, candidates, |id| {
        facts.constant_nodes.contains(&id)
            && !runtime.contains(&id)
            && selected(native.expression(id).tokens)
    })
}

/// A structure member key names the member irrespective of a timing
/// constant of the same name. Only an index key reads a value (10.9).
pub(super) fn validate_pattern_index(
    id: ExprId,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dimensions: &PackedDimensions,
) -> Converted<()> {
    if let Some(check) = tree
        .specify_index_checks
        .as_ref()
        .and_then(|keys| keys.get(&id))
    {
        return check.clone();
    }
    let facts = Facts::of(tree);
    if facts.named_pattern_keys.contains(&id)
        && let celox_sv_syntax::ExprKind::Name(name) = &tree.declarations().expression(id).kind
        && !dimensions
            .generate_shadowed
            .as_ref()
            .is_some_and(|names| names.contains(name.value()))
        && let Ok(unit) = tree.root_unit()
        && let Some(declarations) = facts.module_specparams.get(&unit.tokens.start)
    {
        validate_specparam_name(
            tree,
            session,
            dimensions,
            name.value(),
            id,
            declarations,
            facts,
        )?;
    }
    Ok(())
}

fn validate_specparam_name(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dimensions: &PackedDimensions,
    name: &str,
    id: ExprId,
    declarations: &HashMap<String, usize>,
    facts: &Facts,
) -> Converted<()> {
    let Some(&end) = declarations.get(name) else {
        return Ok(());
    };
    let tokens = tree.declarations().expression(id).tokens;
    let reason = if tokens.start < end {
        "referenced before its declaration"
    } else if facts.specparam_writes.contains(&id) {
        "cannot be assigned"
    } else if facts.specparam_forbidden.contains(tokens) {
        if facts.parameter_defaults.contains(tokens) {
            "used in a value parameter initializer"
        } else {
            "used in a parameter actual or declaration range"
        }
    } else {
        return Ok(());
    };
    if local_constant_shadow(tree, session, dimensions, name, id) {
        return Ok(());
    }
    Err(AnalyzerError::InvalidSpecparamUse {
        name: name.into(),
        reason,
    })
}

/// Check calls evaluated for a constant value in its lexical scope.
pub(super) fn validate_constant_calls(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dimensions: &PackedDimensions,
    item: Option<&generate::Item>,
    candidates: &[ExprId],
    selected: impl Fn(celox_sv_syntax::ExprId) -> bool,
) -> Converted<()> {
    use celox_sv_syntax::ExprKind;
    let facts = Facts::of(tree);
    let native = tree.declarations();
    // Operands of data queries, whose callee names may depend on the scope.
    let unevaluated = |tokens| {
        facts
            .first_argument_ranges
            .containing(tokens)
            .into_iter()
            .any(|index| {
                expression_binding::native_name(tree, facts.first_arguments[index].0, native)
                    .is_some_and(|name| {
                        SystemFunction::from_name(&name)
                            .is_some_and(SystemFunction::has_unevaluated_operand)
                    })
            })
    };
    let mut attribute_variables = None;
    for &id in candidates {
        let expression = native.expression(id);
        if !matches!(expression.kind, ExprKind::Call { .. } | ExprKind::Name(_))
            || !selected(id)
            || unevaluated(expression.tokens)
            || facts.attribute_queries.contains(expression.tokens)
        {
            continue;
        }
        // Attribute values must be constant expressions (5.12, 11.2.1).
        // Check the selected scope so a port or variable does not hide a
        // local parameter with the same spelling, or vice versa.
        if facts.attributes.contains(expression.tokens)
            && let Some(name) = facts.bare_value_name(native, id)
            && !facts.named_pattern_keys.contains(&id)
            && !facts.callees.contains(&id)
            && !dimensions.const_env.contains_key(name)
            && !dimensions.parameter_values.contains_key(name)
            && !item.is_some_and(|item| item.shadows(name))
            && attribute_variables
                .get_or_insert_with(|| element_variables(tree))
                .contains_key(name)
            && !local_constant_shadow(tree, session, dimensions, name, id)
        {
            // A class parameter is selected from the handle's declared
            // type without reading the handle's runtime value (8.25).
            if let Some(&member) = facts.attribute_members.get(&id) {
                let context =
                    dimensions::query_context_for_operand(member, tree, session, dimensions)?;
                if expression_binding::objects::class_parameter(
                    tree, session, member, native, &context,
                )?
                .is_some()
                {
                    continue;
                }
            }
            return Err(AnalyzerError::NonConstantExpression {
                construct: "an attribute value".into(),
                name: name.into(),
            });
        }
        let (name, arguments) = match &expression.kind {
            ExprKind::Call {
                expression,
                arguments,
            } => {
                let Some(name) = expression_binding::native_name(tree, *expression, native) else {
                    continue;
                };
                (name, arguments.as_slice())
            }
            ExprKind::Name(name)
                if name.spelling.starts_with('$')
                    && !matches!(name.spelling.as_str(), "$" | "$unit" | "$root")
                    && !facts.callees.contains(&id) =>
            {
                (name.spelling.clone(), &[][..])
            }
            _ => continue,
        };
        // A constant system function (IEEE 1800-2023 11.2.1) that the
        // binders make a string operation of, not a cataloged function.
        if name == "$sformatf" {
            continue;
        }
        if name.starts_with('$') {
            let presence = arguments
                .iter()
                .map(|argument| {
                    if argument.value.is_some() {
                        system_functions::Arg::Given
                    } else {
                        system_functions::Arg::Omitted
                    }
                })
                .collect::<Vec<_>>();
            let function = system_functions::check_function_call(
                &name,
                (!arguments.iter().any(|argument| argument.name.is_some()))
                    .then_some(presence.as_slice()),
            )?;
            if function.reads_simulation_state() {
                return Err(AnalyzerError::InvalidSystemTfCall {
                    name,
                    detail: "not permitted in a constant-value expression".into(),
                });
            }
        } else if !const_functions::is_constant_function(&tree.functions, &name) {
            if let Some(error) = const_functions::conversion_error(&tree.functions, &name) {
                return Err(error);
            }
            let context = dimensions::query_context_for_operand(id, tree, session, dimensions)?;
            // Generate imports can hide an outer constant function with a
            // package DPI function. Resolve that authored name in the active
            // item before consulting the qualified package declarations.
            let bound = item.map_or_else(|| name.clone(), |item| item.name(&name));
            let imported = scope::imported(tree);
            if imported
                .dpi_imports
                .iter()
                .any(|import| import.name() == bound)
                || context.get(&name).is_some()
                || context.const_env.contains_key(&name)
                || context.parameter_values.contains_key(&name)
            {
                return Err(unsupported("user constant function call"));
            }
            match tree.root_unit() {
                Ok(unit) if unit.kind == celox_sv_syntax::UnitKind::Package => {
                    let scope_names = imports::scope_names(tree)?;
                    let package_name = instances::normalize_identifier(&unit.name.spelling);
                    let in_enclosing_class = native.classes.iter().any(|class| {
                        class.tokens.start <= expression.tokens.start
                            && expression.tokens.end <= class.tokens.end
                            && class.methods.iter().any(|method| {
                                instances::normalize_identifier(
                                    &native.subroutine(method.subroutine).name.spelling,
                                ) == name
                            })
                    });
                    let declared = match name.split_once("::") {
                        Some((packages::UNIT, _)) => false,
                        Some((prefix, member)) => {
                            prefix == package_name && scope_names.contains(member)
                                || scope_names.contains(prefix)
                                || imported.aliases.contains_key(prefix)
                                || imported.subroutine_directions.contains_key(&name)
                                || imported.subroutine_params.contains_key(&name)
                                || imported
                                    .dpi_imports
                                    .iter()
                                    .any(|import| import.name() == name)
                        }
                        None => {
                            scope_names.contains(&name)
                                || imported.aliases.contains_key(&name)
                                || imported.subroutine_directions.contains_key(&name)
                                || in_enclosing_class
                        }
                    };
                    if declared {
                        return Err(unsupported("user constant function call"));
                    }
                    // IEEE 1800-2023 26.2: a package shall not refer to items
                    // outside itself and its imports, including `$unit`.
                    return Err(AnalyzerError::UndeclaredIdentifier {
                        name,
                        context: format!("constant function call in package `{package_name}`"),
                    });
                }
                Err(_) => {
                    // Compilation-unit declarations are analyzed completely
                    // before their symbols are exported, including unused
                    // parameter defaults.
                    return Err(unsupported("user constant function call"));
                }
                Ok(_) => {}
            }
        }
    }
    Ok(())
}

/// A variable or net of the scope that native expression `id` reads by its
/// simple name, which makes it no constant expression (IEEE 1800-2023
/// 11.2.1). A name a parameter, a genvar or a constant of the scope also
/// has is not one, nor is a name in a call, such as of `$bits`, which may
/// query a variable, in a member select, or the key of an assignment
/// pattern item, which names a member.
/// The calls in expression `id` of `native`, but those in the operand of a
/// data query (IEEE 1800-2023 20.6) or of a type operator (6.23), which are
/// not evaluated; the dimensions of a type operand are. With
/// `value_independent`, also but those in the receiver of `num`, `first`
/// or `last`, whose value the method does not depend on (6.19.5).
fn evaluated_calls(
    id: celox_sv_syntax::ExprId,
    tree: &AnalysisContext<'_>,
    native: &celox_sv_syntax::Declarations,
    value_independent: bool,
) -> Vec<celox_sv_syntax::ExprId> {
    use celox_sv_syntax::ExprKind;
    let mut calls = Vec::new();
    let mut pending = vec![id];
    while let Some(id) = pending.pop() {
        let mut children = parameters::skipped::children(id, native);
        if let ExprKind::Type(ty) = &native.expression(id).kind {
            let operands = parameters::skipped::type_operator_operands(*ty, native);
            children.retain(|child| !operands.contains(child));
        }
        if let ExprKind::Call {
            expression: callee,
            arguments,
        } = &native.expression(id).kind
        {
            calls.push(id);
            if value_independent
                && let ExprKind::Member {
                    separator, name, ..
                } = &native
                    .expression(expression_binding::ungroup(*callee, native))
                    .kind
                && separator == "."
                && matches!(name.spelling.as_str(), "num" | "first" | "last")
            {
                children.retain(|child| *child != *callee);
            }
            if expression_binding::native_name(tree, *callee, native).is_some_and(|name| {
                SystemFunction::from_name(&name)
                    .is_some_and(SystemFunction::has_unevaluated_operand)
            }) && let Some(first) = arguments.first().and_then(|argument| argument.value)
            {
                children.retain(|child| *child != first);
            }
        }
        pending.extend(children);
    }
    calls
}

/// Fail if constant operand `id`, `construct` of a select, a replication or
/// a stream in code that runs at simulation time, calls a method of a class
/// object (see [`object_method_call`]): the bounds of a part-select of a
/// vector or an array and the width of an indexed one (IEEE 1800-2023
/// 11.5.1), the count of a replication of integral values (11.4.12.1) and
/// the slice size of a stream (11.4.14) are constant expressions.
pub(super) fn reject_object_method_calls(
    id: celox_sv_syntax::ExprId,
    construct: &str,
    native: &celox_sv_syntax::Declarations,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dimensions: &PackedDimensions,
) -> Converted<()> {
    if let Some(name) = object_method_call(id, native, tree, session, dimensions) {
        return Err(AnalyzerError::NonConstantMethodCall {
            construct: construct.into(),
            name,
        });
    }
    if let Some(name) = variable_method_call(id, native, tree, dimensions) {
        return Err(AnalyzerError::NonConstantExpression {
            construct: construct.into(),
            name,
        });
    }
    Ok(())
}

/// The variable whose built-in method expression `id` calls first, where
/// the method's result depends on the variable's value, such as `len` of a
/// string: the call reads the variable. `num`, `first` and `last` of an
/// enum do not (6.19.5). A call in the operand of a data query is not
/// evaluated (20.6).
fn variable_method_call(
    id: celox_sv_syntax::ExprId,
    native: &celox_sv_syntax::Declarations,
    tree: &AnalysisContext<'_>,
    dimensions: &PackedDimensions,
) -> Option<String> {
    use celox_sv_syntax::ExprKind;
    evaluated_calls(id, tree, native, true)
        .into_iter()
        .find_map(|id| {
            let expression = native.expression(id);
            let ExprKind::Call {
                expression: callee, ..
            } = &expression.kind
            else {
                return None;
            };
            let ExprKind::Member {
                expression: receiver,
                separator,
                name,
            } = &native
                .expression(expression_binding::ungroup(*callee, native))
                .kind
            else {
                return None;
            };
            let ExprKind::Name(receiver) = &native
                .expression(expression_binding::ungroup(*receiver, native))
                .kind
            else {
                return None;
            };
            let key = instances::normalize_identifier(&receiver.spelling);
            (separator == "."
                && dimensions.get(&key).is_some()
                && !dimensions.const_env.contains_key(&key)
                && !matches!(name.spelling.as_str(), "num" | "first" | "last"))
            .then(|| receiver.spelling.clone())
        })
}

/// Whether the sources of `tree` declare a variable `name` of the type of a
/// class they declare: a class handle, before the classes of handles are
/// bound.
fn declares_class_handle(tree: &AnalysisContext<'_>, name: &str) -> bool {
    use celox_sv_syntax::{DataDeclaration, DataTypeKind, LocalDeclaration, StatementKind};
    let native = tree.declarations();
    let classes: HashSet<String> = native
        .classes
        .iter()
        .map(|class| instances::normalize_identifier(&class.name.spelling))
        .collect();
    let declarations = native
        .data_declarations
        .iter()
        .filter_map(|declaration| match declaration {
            DataDeclaration::Variables(declaration) | DataDeclaration::Constructed(declaration) => {
                Some(declaration)
            }
            DataDeclaration::Unconverted(_) => None,
        })
        .chain(
            native
                .statements
                .iter()
                .filter_map(|statement| match &statement.kind {
                    StatementKind::Declaration(
                        LocalDeclaration::Variables(declaration)
                        | LocalDeclaration::Constructed(declaration),
                    ) => Some(declaration),
                    _ => None,
                }),
        )
        .chain(
            native
                .classes
                .iter()
                .flat_map(|class| &class.properties)
                .map(|property| &property.declaration),
        );
    declarations.into_iter().any(|declaration| {
        declaration
            .variables
            .iter()
            .any(|variable| instances::normalize_identifier(&variable.name.spelling) == name)
            && matches!(&native.data_type(declaration.data_type).kind,
            DataTypeKind::Named(segments) if segments.last().is_some_and(|segment| {
                classes.contains(&instances::normalize_identifier(&segment.name.spelling))
            }))
    })
}

/// The first call in expression `id` of a method whose receiver is a class
/// handle (see [`declares_class_handle`]), as `receiver.method`: a method of
/// an object (13.4.3). A built-in method of an enum, a string or an array
/// variable, or of a parameter, is not one.
fn value_less_method_call(
    id: celox_sv_syntax::ExprId,
    native: &celox_sv_syntax::Declarations,
    tree: &AnalysisContext<'_>,
    dimensions: &PackedDimensions,
) -> Option<String> {
    use celox_sv_syntax::ExprKind;
    evaluated_calls(id, tree, native, false)
        .into_iter()
        .find_map(|id| {
            let expression = native.expression(id);
            let ExprKind::Call {
                expression: callee, ..
            } = &expression.kind
            else {
                return None;
            };
            let ExprKind::Member {
                expression: receiver,
                separator,
                name,
            } = &native
                .expression(expression_binding::ungroup(*callee, native))
                .kind
            else {
                return None;
            };
            let ExprKind::Name(receiver) = &native
                .expression(expression_binding::ungroup(*receiver, native))
                .kind
            else {
                return None;
            };
            let key = instances::normalize_identifier(&receiver.spelling);
            (separator == "."
                && dimensions.get(&key).is_none()
                && !dimensions.const_env.contains_key(&key)
                && declares_class_handle(tree, &key))
            .then(|| format!("{}.{}", receiver.spelling, name.spelling))
        })
}

/// The first call of a method of a class object in expression `id`, as
/// `receiver.method`: a method of an object is no constant function (IEEE
/// 1800-2023 13.4.3). A built-in method of a value of another type, such as
/// `num` of an enum, may be, and so is not one. Neither is a call in the
/// operand of a data query, which is not evaluated (20.6).
fn object_method_call(
    id: celox_sv_syntax::ExprId,
    native: &celox_sv_syntax::Declarations,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dimensions: &PackedDimensions,
) -> Option<String> {
    use celox_sv_syntax::ExprKind;
    evaluated_calls(id, tree, native, false)
        .into_iter()
        .find_map(|id| {
            let expression = native.expression(id);
            let ExprKind::Call {
                expression: callee, ..
            } = &expression.kind
            else {
                return None;
            };
            let ExprKind::Member {
                expression: receiver,
                separator,
                name,
            } = &native
                .expression(expression_binding::ungroup(*callee, native))
                .kind
            else {
                return None;
            };
            if separator != "." {
                return None;
            }
            expression_binding::object_native_class(tree, session, *receiver, native, dimensions)?;
            let receiver = match &native
                .expression(expression_binding::ungroup(*receiver, native))
                .kind
            {
                ExprKind::Name(receiver) => receiver.spelling.clone(),
                _ => "…".into(),
            };
            Some(format!("{receiver}.{}", name.spelling))
        })
}

pub(super) fn variable_read(
    id: celox_sv_syntax::ExprId,
    native: &celox_sv_syntax::Declarations,
    spans: &crate::source_tree::Spans,
    dimensions: &PackedDimensions,
    variables: &HashMap<String, bool>,
) -> Option<String> {
    use celox_sv_syntax::ExprKind;
    let tokens = native.expression(id).tokens;
    let expressions = spans.expressions.within(&[tokens]);
    let mut opaque = Vec::new();
    for id in &expressions {
        let expression = native.expression(*id);
        match &expression.kind {
            ExprKind::Call { .. } | ExprKind::Member { .. } => opaque.push(expression.tokens),
            // The key of an assignment pattern item names a member or a type.
            ExprKind::Pattern { items, .. } => opaque.extend(
                items
                    .iter()
                    .filter_map(|item| item.key)
                    .map(|key| native.expression(key).tokens),
            ),
            _ => {}
        }
    }
    expressions.into_iter().find_map(|id| {
        let expression = native.expression(id);
        let ExprKind::Name(name) = &expression.kind else {
            return None;
        };
        if opaque
            .iter()
            .any(|outer| contains(*outer, expression.tokens))
        {
            return None;
        }
        let name = instances::normalize_identifier(&name.spelling);
        (variables.contains_key(&name)
            && !dimensions.const_env.contains_key(&name)
            && !dimensions.parameter_values.contains_key(&name))
        .then_some(name)
    })
}

/// The ports and the variables and nets that the design element of `tree`
/// declares in its own scope, by their normalized names, with whether they
/// may be unpacked arrays: they have unpacked dimensions, or a type name,
/// which may name an unpacked array type.
pub(super) fn element_variables(tree: &AnalysisContext<'_>) -> HashMap<String, bool> {
    use celox_sv_syntax::{BodyItemKind, DataDeclaration, DataTypeKind, PortKind};
    let mut names = HashMap::default();
    let Ok(unit) = tree.root_unit() else {
        return names;
    };
    let native = tree.declarations();
    let named = |id: celox_sv_syntax::TypeId| {
        !matches!(
            native.data_type(id).kind,
            DataTypeKind::Builtin(_) | DataTypeKind::Implicit
        )
    };
    for port in &unit.ports {
        if let PortKind::Named(name) | PortKind::Explicit { name, .. } = &port.kind {
            names.insert(
                instances::normalize_identifier(&name.spelling),
                !port.dimensions.is_empty() || port.data_type.is_none_or(named),
            );
        }
    }
    let mut pending = unit.items.clone();
    while let Some(id) = pending.pop() {
        let (data_type, declarators) = match &native.body_item(id).kind {
            BodyItemKind::Region(items) => {
                pending.extend(items);
                continue;
            }
            BodyItemKind::Net(id) => {
                let declaration = native.net_declaration(*id);
                (declaration.data_type, &declaration.variables)
            }
            BodyItemKind::Data(id) => match native.data_declaration(*id) {
                DataDeclaration::Variables(declaration)
                | DataDeclaration::Constructed(declaration) => {
                    (declaration.data_type, &declaration.variables)
                }
                DataDeclaration::Unconverted(_) => continue,
            },
            _ => continue,
        };
        names.extend(declarators.iter().map(|declarator| {
            (
                instances::normalize_identifier(&declarator.name.spelling),
                !declarator.dimensions.is_empty() || named(data_type),
            )
        }));
    }
    names
}

/// Reject an indexed part-select width that is not a positive constant.
fn check_indexed_width(
    native: celox_sv_syntax::ExprId,
    syntax_tree: &AnalysisContext<'_>,
    session: &mut Session,
    dimensions: &PackedDimensions,
) -> Converted<()> {
    // The width may be an element of an array parameter, `Cap[L128]`, a
    // constant the constant binder folds (IEEE 1800-2023 11.2.1).
    if let Ok(Some(width)) = constant_binding::bind_in(
        native,
        syntax_tree.declarations(),
        syntax_tree,
        session,
        dimensions,
    ) && let Some(width) =
        eval_ast_const_expr(&syntax_tree.functions, &width, &dimensions.const_env)
    {
        return if width > 0 {
            Ok(())
        } else {
            Err(unsupported(format!("indexed part-select width {width}")))
        };
    }
    let mut context = dimensions.clone();
    context.constant_indexed_base = true;
    let value = constant_binding::indexed_expression(
        native,
        syntax_tree.declarations(),
        syntax_tree,
        session,
        &context,
    )?;
    let width = selects::indexed_expression_value(syntax_tree, session, value, &context)
        .ok_or_else(|| unsupported("constant index expression"))?;
    match eval_ast_const_expr(&syntax_tree.functions, &width, &dimensions.const_env) {
        Some(width) if width > 0 => Ok(()),
        Some(width) => Err(unsupported(format!("indexed part-select width {width}"))),
        None => Err(unsupported(
            "indexed part-select width that is not a positive constant",
        )),
    }
}

#[cfg(test)]
mod traversal_tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn queue_range_calls_still_check_nested_constant_contexts() {
        for bound in ["v[$time:0]", "v[0+:$time]", "{$time{1'b0}}"] {
            let source = format!(
                "module M; int q[$],r[$]; logic [31:0] v;
                 initial r = q[{bound}:$]; endmodule"
            );
            let error = crate::analyze_source(&source, Path::new("nested-bound.sv")).unwrap_err();
            assert!(
                error
                    .to_string()
                    .contains("not permitted in a constant-value expression"),
                "{bound}: {error}"
            );
        }
    }

    #[test]
    fn packed_range_bounds_require_known_values_even_for_unused_parameters() {
        for (bound, accepted) in [
            ("32'b01x", false),
            ("HI", false),
            ("LO", false),
            ("(HI & 0)", true),
            ("(LO === 32'b01z)", true),
            ("int'(HI)", true),
        ] {
            for range in [format!("[{bound}:0]"), format!("[0:{bound}]")] {
                let source = format!(
                    "module M; localparam integer HI=32'b01x, LO=32'b01z;
                     localparam {range} P=1; endmodule"
                );
                let result = crate::analyze_source(&source, Path::new("packed-range.sv"));
                if accepted {
                    result.unwrap_or_else(|e| panic!("{range}: {e}"));
                } else {
                    let error = result.unwrap_err();
                    assert!(
                        error
                            .to_string()
                            .contains("packed range bound contains X or Z"),
                        "{range}: {error}"
                    );
                }
            }
        }
    }

    #[test]
    fn packed_range_bounds_respect_local_constant_shadowing() {
        for body in [
            "class C #(parameter int W=4); bit [W:0] data; endclass",
            "initial begin : b localparam int W=4; logic [W-1:0] data; data='0; end",
            "if (1) begin : g localparam int W=4; logic [0:W] data; end",
        ] {
            let source = format!("module M; localparam integer W=32'bx; {body} endmodule");
            crate::analyze_source(&source, Path::new("packed-shadow.sv"))
                .unwrap_or_else(|e| panic!("{source}: {e}"));
        }
        let source = "module M; localparam integer W=32'bx;
                      class C #(parameter int W=4); bit [W:0] data; endclass
                      class D; bit [W:0] data; endclass endmodule";
        let error = crate::analyze_source(source, Path::new("packed-shadow.sv")).unwrap_err();
        assert!(
            error
                .to_string()
                .contains("packed range bound contains X or Z"),
            "{error}"
        );
    }

    #[test]
    fn validates_native_owners_without_visiting_inactive_generate_bodies() {
        let session = &mut Session::default();
        for (body, accepted) in [
            (
                "logic visible; if (0) begin : hidden always_latch visible <= 1; end",
                true,
            ),
            ("logic visible; always_latch visible <= 1;", true),
            ("logic visible; always_comb visible <= 1;", true),
            ("logic visible; always_comb @(visible) visible = 1;", false),
            (
                "logic visible; if (1) begin : active always_latch visible <= 1; end",
                true,
            ),
        ] {
            let source = format!("module Top; {body} endmodule");
            let tree = crate::source_tree::parse_scope_fixture(
                &source,
                Path::new("native_validation_scopes.sv"),
            )
            .unwrap();
            let result = reject_silently_ignored_constructs(
                &AnalysisContext::unspecialized(&tree),
                session,
                &ConstEnv::default(),
                &TypeAliases::default(),
                &ScopedMap::default(),
                &HashMap::default(),
            );
            if accepted {
                result.unwrap();
            } else {
                assert!(matches!(
                    result.as_ref().map_err(AnalyzerError::source_error),
                    Err(AnalyzerError::TimingControlOutsideProcess { .. })
                ));
            }
        }
    }
}
