//! Keep the value produced by the edge-triggered logic separate from the
//! delayed output. The data source in a path declaration describes the
//! connection; the procedure itself determines the new value (30.4.3).
use super::*;
use celox_sv_syntax::TimingEdge;

pub(super) fn prepare(
    destination: &str,
    events: &[(String, TimingEdge)],
    ports: &[Port],
    subroutines: &[Subroutine],
    initial: &[InitialProcess],
    dimensions: &mut PackedDimensions,
    signals: &mut Vec<Signal>,
    ff: &mut [FfProcess],
    processes: &mut Vec<CombProcess>,
) -> Converted<()> {
    let port = ports
        .iter()
        .find(|port| port.name() == destination && !port.is_net())
        .ok_or_else(|| unsupported("edge-sensitive module path requires an output variable"))?;

    // Redirecting the writes alone would make internal readers observe
    // the delayed output, including feedback into the next clock cycle.
    let reads = |body: &[Stmt]| lifetimes::stmts_read(body, destination);
    if ff
        .iter()
        .any(|p| p.events.iter().any(|e| e.signal == destination) || reads(&p.body))
        || initial.iter().any(|p| reads(&p.body))
        || processes
            .iter()
            .any(|p| reads(&p.body) || reads(&p.sensitivity_body))
        || subroutines.iter().any(|sub| {
            reads(&sub.body)
                || reads(&sub.sensitivity_body)
                || sub
                    .params
                    .iter()
                    .filter_map(|p| p.default.as_ref())
                    .any(|e| lifetimes::expr_reads(e, destination))
        })
    {
        return Err(unsupported(
            "internal read of an edge-sensitive module path output",
        ));
    }

    let mut writers = ff
        .iter_mut()
        .filter(|p| procedural_forces::assigns(&p.body, destination, subroutines, false));
    let Some(writer) = writers.next() else {
        return Err(unsupported(
            "edge-sensitive module path without an edge-triggered driver",
        ));
    };
    if writers.next().is_some() {
        return Err(unsupported(
            "edge-sensitive module path with multiple procedural drivers",
        ));
    }
    validate_writer(writer, events)?;

    let mut raw = format!("%module_path_raw:{destination}");
    while dimensions.get(&raw).is_some() || signals.iter().any(|signal| signal.name() == raw) {
        raw.push('_');
    }
    // Keep the NBA in its original process and region. A delayed assignment
    // would need to account for elapsed time since the triggering input.
    for stmt in &mut writer.body {
        stmt.walk_mut(&mut |stmt| {
            if let Stmt::Assign {
                lhs: LValue::Ident(name),
                ..
            } = stmt
                && name == destination
            {
                name.clone_from(&raw);
            }
        });
    }
    let shape = dimensions
        .get(destination)
        .cloned()
        .ok_or_else(|| unsupported("edge-sensitive module path output shape"))?;
    dimensions.insert(raw.clone(), shape);
    signals.push(Signal::new(raw.clone(), port.r#type().clone()));
    let mut driver = CombProcess::new(
        CombProcessKind::ContinuousAssign,
        None,
        vec![Assignment::new(
            LValue::Ident(destination.into()),
            Expr::Ident(raw),
        )],
    );
    driver.creation_order = writer.creation_order;
    driver.process_site = writer.site.clone();
    processes.push(driver);
    Ok(())
}

/// An intermediate register and a directly driven output follow the same
/// timing rules. Only the latter needs its writes redirected.
pub(super) fn validate_writer(
    writer: &FfProcess,
    events: &[(String, TimingEdge)],
) -> Converted<()> {
    if !writer.events.iter().all(|event| {
        events.iter().any(|(source, edge)| {
            source == &event.signal
                && match edge {
                    TimingEdge::Any | TimingEdge::Both => true,
                    TimingEdge::Pos => event.edge == FfEdge::Pos,
                    TimingEdge::Neg => event.edge == FfEdge::Neg,
                }
        })
    }) {
        return Err(unsupported(
            "edge-triggered driver with events outside its declared module paths",
        ));
    }

    let mut invalid = false;
    for stmt in &writer.body {
        stmt.walk(&mut |stmt| {
            for expr in lifetimes::stmt_exprs(stmt) {
                lifetimes::visit_calls(expr, &mut |_, _| invalid = true);
            }
            if !matches!(
                stmt,
                Stmt::If { .. }
                    | Stmt::Case { .. }
                    | Stmt::Block { .. }
                    | Stmt::Assign {
                        lhs: LValue::Ident(_),
                        nonblocking: true,
                        ..
                    }
            ) {
                invalid = true;
            }
        });
    }
    if invalid {
        return Err(unsupported(
            "edge-sensitive module path requires simple nonblocking assignments",
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    #[test]
    fn edge_paths_require_a_single_immediate_driver_and_no_feedback() {
        let analyze = |body: &str| {
            let code = format!(
                "module cell_ff(input wire d, c, rst, output reg q);
                   {body}
                   specify
                     if (rst) (posedge c => (q +: d)) = 2;
                     (negedge rst => (q +: 1'b0)) = 3;
                   endspecify
                 endmodule"
            );
            crate::analyze_source(&code, Path::new("edge-paths.sv"))
        };
        analyze("always @(posedge c or negedge rst) if (!rst) q <= 0; else q <= d;").unwrap();
        for body in [
            "always @(negedge c) q <= d;",
            "always @(posedge c) q <= #1 d;",
            "always @(posedge c) q <= ~q;",
            "always @(posedge c) q <= d; always @(negedge rst) q <= 0;",
            "always @(posedge c) q <= d; initial q = 0;",
            "always @(posedge c) q <= d; wire feedback = q;",
        ] {
            assert!(analyze(body).is_err(), "{body}");
        }
    }
}
