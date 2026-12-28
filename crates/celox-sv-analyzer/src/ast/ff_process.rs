//! Sequential process collection and event-control parsing.

use super::*;

pub(super) fn ff_processes_from_scope(
    syntax_tree: &AnalysisContext<'_>,
    session: &mut Session,
    const_env: &ConstEnv,
    parameter_literals: &HashMap<String, Expr>,
    packed_dimensions: &PackedDimensions,
    state: &mut procedural::BodyState<'_>,
) -> Result<Vec<FfProcess>, AnalyzerError> {
    let mut processes = Vec::new();
    let active = generate::items(
        syntax_tree,
        session,
        const_env,
        &packed_dimensions.type_aliases,
    )?;
    let mut views = generate::ScopeViews::with_literals(packed_dimensions, parameter_literals);
    let mut clock_selections = procedural::ClockSelections::default();
    for (creation_order, item) in active.iter().enumerate() {
        let syntax_tree = &item.scoped(syntax_tree);
        let Some(procedure) = item.procedure(syntax_tree.declarations())? else {
            continue;
        };
        let syntax_tree = &item.enter(syntax_tree);
        let start = processes.len();
        let (dimensions, literals) = views.get(item);
        if let Some(process) = ff_process_from_procedure(
            procedure,
            syntax_tree,
            session,
            item,
            literals,
            dimensions,
            state,
        )? {
            processes.push(process);
        }
        for process in &mut processes[start..] {
            process.creation_order = creation_order;
            // The events are in source order, before qualification and
            // port binding can rename a clock or a reset.
            let (uses, _) = procedural::assertion_clock_uses(
                procedure,
                syntax_tree,
                item,
                dimensions,
                session,
                &mut clock_selections,
            );
            for (event, allowed) in process.events.iter_mut().zip(uses) {
                event.only_in_assertions = allowed;
            }
            process.site = procedural::process_site(
                if process.always_ff {
                    "always_ff"
                } else {
                    "always"
                },
                syntax_tree.declarations().body_item(item.id).tokens,
                syntax_tree,
            );
            for event in &mut process.events {
                event.signal = item.name(&event.signal);
            }
            for stmt in &mut process.body {
                procedural::qualify_stmt(item, stmt);
            }
        }
    }
    Ok(processes)
}

fn ff_process_from_procedure(
    procedure: &celox_sv_syntax::Procedure,
    syntax_tree: &AnalysisContext<'_>,
    session: &mut Session,
    item: &generate::Item,
    parameter_literals: &HashMap<String, Expr>,
    packed_dimensions: &PackedDimensions,
    state: &mut procedural::BodyState<'_>,
) -> Result<Option<FfProcess>, AnalyzerError> {
    if matches!(
        procedure.kind,
        celox_sv_syntax::ProcedureKind::Initial | celox_sv_syntax::ProcedureKind::Final
    ) {
        return Ok(None);
    }
    if always_kind(procedure, syntax_tree.declarations())? != AlwaysKind::Ff {
        return Ok(None);
    }
    // The procedure runs as a process (see `always_falls_back_to_process`).
    let Some((events, body)) =
        ff_event_control_and_body(procedure.body, syntax_tree, session, packed_dimensions)?
    else {
        return Ok(None);
    };
    let mut local_dimensions = packed_dimensions.clone();
    local_dimensions.const_env = item.env.clone();
    let mut builder = procedural::BodyBuilder::new(
        syntax_tree,
        session,
        &local_dimensions,
        state,
        system_functions::Body::Always,
    );
    builder.clock_assertion_calls = Some(Vec::new());
    let mut body = builder.process_body(body, procedure, item, parameter_literals)?;
    for stmt in &mut body {
        procedural::substitute_stmt_constants(
            syntax_tree,
            builder.session,
            stmt,
            &item.env,
            parameter_literals,
        );
    }
    Ok((!events.is_empty()).then(|| {
        let mut process = FfProcess::new(events, body);
        process.assertion_calls = builder.take_assertion_calls(item);
        process.always_ff = procedure.kind == celox_sv_syntax::ProcedureKind::AlwaysFf;
        process.suspendable = procedure.kind == celox_sv_syntax::ProcedureKind::Always;
        process
    }))
}

/// An `always` or `always_ff` sensitive to edges runs as a process when its
/// events are not all `posedge` or `negedge` of a variable, such as
/// `@(posedge v[0])`, `@(posedge s.clk)`, `@(edge a)` or `@(posedge clk or
/// a)`. An `always_ff` still has its one event control and no blocking timing
/// control (IEEE 1800-2023 9.2.2.4).
pub(super) fn always_falls_back_to_process(
    procedure: &celox_sv_syntax::Procedure,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dimensions: &PackedDimensions,
) -> Result<bool, AnalyzerError> {
    let always_ff = procedure.kind == celox_sv_syntax::ProcedureKind::AlwaysFf;
    if !(always_ff || procedure.kind == celox_sv_syntax::ProcedureKind::Always)
        || always_kind(procedure, tree.declarations())? != AlwaysKind::Ff
        || ff_event_control_and_body(procedure.body, tree, session, dimensions)?.is_some()
    {
        return Ok(false);
    }
    if always_ff && validation::always_ff_body_suspends(procedure, tree.declarations()) {
        return Err(AnalyzerError::TimingControlOutsideProcess {
            construct: "timing control",
            context: "an always_comb or always_ff body",
        }
        .with_location(procedural::source_span_in(
            procedure.tokens,
            tree.declarations(),
        )));
    }
    Ok(true)
}

/// The events of a flip-flop shaped event control and the body it controls,
/// or `None` when an event is not an edge of a variable, such as a member
/// read through a virtual interface.
fn ff_event_control_and_body(
    root: celox_sv_syntax::StatementId,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dimensions: &PackedDimensions,
) -> Result<Option<(Vec<FfEvent>, celox_sv_syntax::StatementId)>, AnalyzerError> {
    use celox_sv_syntax::{EventControl, StatementKind, TimingControlKind, TimingEdge};
    let native = tree.declarations();
    let StatementKind::Timing { control, body } = native.statement(root).kind else {
        return Err(timing::disagreement());
    };
    let TimingControlKind::Event(EventControl::Items(items)) = &native.timing_control(control).kind
    else {
        return Err(timing::disagreement());
    };
    let mut events = Vec::with_capacity(items.len());
    for item in items {
        if item.iff.is_some() {
            // A guard samples at the event, before the procedure runs (9.4.2.3).
            return Ok(None);
        }
        let edge = match item.edge {
            TimingEdge::Pos => FfEdge::Pos,
            TimingEdge::Neg => FfEdge::Neg,
            _ => return Ok(None),
        };
        if virtual_interfaces::native_member(tree, session, item.expression, native, dimensions)
            .is_some()
        {
            return Ok(None);
        }
        // Member clocks need the scope's types to distinguish a structure
        // leaf (9.4.2) from a hierarchical reference into another instance.
        expression_binding::check_chandle_array_operand(
            item.expression,
            native,
            tree,
            session,
            dimensions,
        )?;
        expression_binding::check_chandle_read(item.expression, tree, native, dimensions, session)?;
        let expression =
            expression_binding::value(item.expression, native, tree, session, dimensions)?;
        let Some(signal) = expr_ident_name(&expression) else {
            return Ok(None);
        };
        events.push(FfEvent::new(edge, signal));
    }
    Ok(Some((events, body)))
}
