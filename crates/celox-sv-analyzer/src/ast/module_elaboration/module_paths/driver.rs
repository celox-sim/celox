//! Check that the logic between a path source and its output responds in
//! the same time slot. A distributed delay would require comparing the
//! elapsed time with the path delay (IEEE 1800-2023 30.6).
use super::*;
use celox_sv_syntax::TimingEdge;

/// Return whether every input can activate a declared path. If an input
/// has no path we must observe the sources even for equal delays: a change
/// caused by that input alone must still propagate immediately.
pub(super) fn validate(
    rhs: &Expr,
    sources: &HashSet<&str>,
    edges: &[(String, TimingEdge)],
    ports: &[Port],
    subroutines: &[Subroutine],
    initial: &[InitialProcess],
    ff: &[FfProcess],
    processes: &[CombProcess],
    instances: &[Instance],
) -> Converted<bool> {
    let mut covered = true;
    let mut pending = vec![Step::Read(rhs)];
    let mut visiting = HashSet::default();
    let mut checked = HashSet::default();
    let mut writers = None;
    while let Some(step) = pending.pop() {
        let name = match step {
            Step::Read(expr) => {
                let mut call = false;
                lifetimes::visit_calls(expr, &mut |_, _| call = true);
                if call {
                    return Err(unsupported(
                        "module path output driver with a function call",
                    ));
                }
                let start = pending.len();
                procedural_assigns::reads(expr, &mut |name| {
                    pending.push(Step::Signal(name.to_owned()));
                });
                covered &= start != pending.len();
                continue;
            }
            Step::Done(name) => {
                visiting.remove(&name);
                checked.insert(name);
                continue;
            }
            Step::Signal(name) => name,
        };
        if sources.contains(name.as_str()) || checked.contains(&name) {
            continue;
        }
        if let Some(port) = ports.iter().find(|p| p.name() == name) {
            if port.direction == PortDirection::Output {
                return Err(unsupported("module path driver reading a module output"));
            }
            covered = false;
            continue;
        }
        if !visiting.insert(name.clone()) {
            return Err(unsupported(
                "module path driver with combinational feedback",
            ));
        }
        if connected(instances, &name) {
            return Err(unsupported(
                "module path driver through an instance connection",
            ));
        }
        let writers =
            writers.get_or_insert_with(|| Writers::new(processes, initial, ff, subroutines));
        let writer = writers.get(&name, subroutines)?;
        pending.push(Step::Done(name));
        match writer {
            Some(Writer::Comb(process)) => {
                if process.delay.is_some() || process.net_delay || process.delay_initial.is_some() {
                    return Err(unsupported(
                        "module path combined with a distributed driver delay",
                    ));
                }
                let [
                    Stmt::Assign {
                        lhs: LValue::Ident(_),
                        rhs,
                        nonblocking: false,
                    },
                ] = process.body.as_slice()
                else {
                    return Err(unsupported(
                        "module path through a partial or procedural assignment",
                    ));
                };
                if process.kind != CombProcessKind::ContinuousAssign || process.condition.is_some()
                {
                    return Err(unsupported(
                        "module path through a conditional or procedural driver",
                    ));
                }
                pending.push(Step::Read(rhs));
            }
            Some(Writer::Ff(writer)) => edge::validate_writer(writer, edges)?,
            Some(Writer::Initial(process)) => {
                // A sequential UDP updates its state in the slot of an input
                // transition (29.7). Trace the actual input expressions, not
                // the generated reads of its old state and previous inputs.
                if process
                    .site
                    .as_ref()
                    .is_some_and(|s| s.construct == primitives::SEQUENTIAL_PROCESS)
                    && let Some(Stmt::Loop { body, .. }) = process.body.last()
                    && let Some(Stmt::WaitEvent(events)) = body.last()
                {
                    pending.extend(events.iter().map(|event| Step::Read(&event.expr)));
                } else {
                    return Err(unsupported("module path through a procedural driver"));
                }
            }
            // An undriven net may supply a constant Z at startup.
            None => covered = false,
        }
    }
    Ok(covered)
}

enum Step<'a> {
    Read(&'a Expr),
    Signal(String),
    Done(String),
}

#[derive(Clone, Copy)]
enum Writer<'a> {
    Comb(&'a CombProcess),
    Ff(&'a FfProcess),
    Initial(&'a InitialProcess),
}

/// Index direct assignments once, only if the output depends on an
/// intermediate. A subroutine can also write a signal via a ref argument.
struct Writers<'a> {
    direct: HashMap<&'a str, Option<Writer<'a>>>,
    calls: Vec<&'a [Stmt]>,
}

impl<'a> Writers<'a> {
    fn new(
        processes: &'a [CombProcess],
        initial: &'a [InitialProcess],
        ff: &'a [FfProcess],
        subroutines: &[Subroutine],
    ) -> Self {
        let mut direct = HashMap::default();
        let mut calls = Vec::new();
        let mut names = HashSet::default();
        for (body, writer) in processes
            .iter()
            .map(|p| (&p.body, Writer::Comb(p)))
            .chain(initial.iter().map(|p| (&p.body, Writer::Initial(p))))
            .chain(ff.iter().map(|p| (&p.body, Writer::Ff(p))))
        {
            let mut invokes = false;
            let mut task = false;
            for stmt in body {
                stmt.visit(
                    &mut |expr| {
                        if !subroutines.is_empty() {
                            lifetimes::visit_calls(expr, &mut |_, _| invokes = true);
                        }
                    },
                    &mut |lhs| {
                        names.insert(lhs.name());
                    },
                    &mut |_| task = true,
                );
            }
            for name in names.drain() {
                direct
                    .entry(name)
                    .and_modify(|slot| *slot = None)
                    .or_insert(Some(writer));
            }
            if invokes || task {
                calls.push(body.as_slice());
            }
        }
        Self { direct, calls }
    }

    fn get(&self, name: &str, subroutines: &[Subroutine]) -> Converted<Option<Writer<'a>>> {
        if self
            .calls
            .iter()
            .any(|body| procedural_forces::assigns(body, name, subroutines, false))
        {
            return Err(unsupported("module path through a subroutine driver"));
        }
        self.direct
            .get(name)
            .copied()
            .map(|driver| {
                driver.ok_or_else(|| {
                    unsupported("module path through a signal with multiple drivers")
                })
            })
            .transpose()
    }
}

pub(super) fn connected(instances: &[Instance], name_to_find: &str) -> bool {
    instances
        .iter()
        .flat_map(|instance| &instance.port_connections)
        .any(|c| {
            let mut connected = false;
            let mut consider = |expr: &Expr| {
                procedural_assigns::reads(expr, &mut |name| connected |= name == name_to_find);
            };
            if let Some(actual) = c.actual_expr() {
                consider(actual);
            }
            if let Some(pattern) = c.bound_pattern() {
                pattern.expressions(&mut consider);
            }
            connected
        })
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    #[test]
    fn module_paths_check_every_internal_stage() {
        let analyze = |logic: &str| {
            let source = format!(
                "module Chain(input wire a, output wire y);
                    wire n, m;
                    {logic}
                    assign y = n ^ m;
                    specify (a => y) = 3; endspecify
                 endmodule"
            );
            crate::analyze_source(&source, Path::new("chain.sv"))
        };
        analyze("not (n, a); buf (m, n);").unwrap();
        analyze("assign n = 1'b0;").unwrap();
        for (logic, reason) in [
            ("not #2 (n, a); buf (m, n);", "distributed driver delay"),
            ("assign m = ~n; assign n = a & m;", "combinational feedback"),
        ] {
            let err = analyze(logic).unwrap_err();
            assert!(err.to_string().contains(reason), "{logic}: {err}");
        }
    }
}
