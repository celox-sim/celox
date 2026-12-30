//! Clocked destinations share a next-state DAG for their trigger. Blocking
//! writes update the symbolic store at their source position, and nonblocking
//! writes retain the value sampled there until the NBA region.
mod destinations;
mod enables;

use super::*;
use celox_frontend_core::symbolic::artifact::{EdgeEvaluation, NextStateForms};
use celox_slt::canon::Reinterner;
use celox_slt::next_state::Publication;
use comb::NextState;

#[derive(Default)]
pub(super) struct FfGraph {
    pub forms: NextStateForms,
    pub arena: SLTNodeArena<SourceVarId>,
    pub schedule: EdgeSchedule,
    active_targets: HashMap<TriggerSet<SourceVarId>, HashSet<SourceVarId>>,
    pub pending: HashMap<TriggerSet<SourceVarId>, NextState>,
    pending_enables: HashMap<TriggerSet<SourceVarId>, Vec<(SourceVarId, NodeId, NodeId)>>,
    pending_blocks: HashMap<TriggerSet<SourceVarId>, Vec<(usize, usize)>>,
}

impl FfGraph {
    pub fn try_add(
        &mut self,
        pm: &mut procedural::ProcModule<'_>,
        trigger: &TriggerSet<SourceVarId>,
        body: &[sv::ir::Stmt],
        excluded: &HashSet<String>,
        active: &HashSet<SourceVarId>,
    ) -> Option<()> {
        if !register_updates(pm, body, excluded, &mut HashSet::default()) {
            return None;
        }
        let mut blocking = HashSet::default();
        let mut nba = HashSet::default();
        for stmt in body {
            stmt.walk(&mut |s| {
                if let sv::ir::Stmt::Assign {
                    lhs, nonblocking, ..
                } = s
                {
                    let id = pm.id(lhs.name()).expect("validated target");
                    if *nonblocking {
                        nba.insert(id);
                    } else {
                        blocking.insert(id);
                    }
                }
            });
        }
        if !blocking.is_disjoint(&nba) {
            return None;
        }
        // The symbolic store uses scratch variables for next values. Only
        // the expressions of original signals may escape this lowering.
        let checkpoint = pm.checkpoint();
        let first_temp = pm.next_id;
        let mut raw = SLTNodeArena::new();
        let mut enables = Vec::new();
        let form =
            comb::Comb::new(pm, &mut raw).lower_next_state(body, &blocking, Some(&mut enables));
        pm.rollback(checkpoint);
        let form = form.ok()?;
        let nodes = form.nodes().chain(
            enables
                .iter()
                .flat_map(|(_, condition, data)| [*condition, *data]),
        );
        let unavailable_input = celox_slt::canon::reachable(&raw, nodes).into_iter().any(|node| {
            matches!(raw.get(node), SLTNode::Input { variable, .. } if variable.0 >= first_temp.0 || active.contains(variable))
        });
        // Constant-index writes can appear as wide packed roots. Use the sparse
        // protocol only for element-addressed memory writes, and never mix
        // dense `WORKING_REGION` roots with sparse `SPARSE_WORKING_REGION`
        // ports on the same variable within a clock batch.
        let pending = self.pending.get(trigger);
        let has_mixed_root_and_port = form.roots.iter().any(|root| {
            form.ports.iter().any(|port| port.array == root.target)
                || pending
                    .is_some_and(|batch| batch.ports.iter().any(|port| port.array == root.target))
        }) || form.ports.iter().any(|port| {
            pending.is_some_and(|batch| batch.roots.iter().any(|root| root.target == port.array))
        });
        if (form.ports.is_empty() && form.roots.is_empty())
            || unavailable_input
            || has_mixed_root_and_port
            || form
                .roots
                .iter()
                .any(|root| !pm.var(root.target).array_dims.is_empty())
        {
            return None;
        }
        let mut copier = Reinterner::new(&raw);
        let form = form
            .map(|id| *id, |node| copier.copy(&mut self.arena, node))
            .ok()?;
        let mut copied_enables = Vec::with_capacity(enables.len());
        for (target, cond, data) in enables {
            let cond = copier.copy(&mut self.arena, cond).ok()?;
            let data = copier.copy(&mut self.arena, data).ok()?;
            copied_enables.push((target, cond, data));
        }
        self.active_targets
            .entry(trigger.clone())
            .or_default()
            .extend(blocking);
        let batch = self.pending.entry(trigger.clone()).or_default();
        self.pending_blocks
            .entry(trigger.clone())
            .or_default()
            .push((form.roots.len(), form.ports.len()));
        batch.roots.extend(form.roots.iter().cloned());
        batch.ports.extend(form.ports.iter().cloned());
        self.pending_enables
            .entry(trigger.clone())
            .or_default()
            .extend(copied_enables);
        Some(())
    }

    pub fn flush(
        &mut self,
        pm: &mut procedural::ProcModule<'_>,
        trigger: &TriggerSet<SourceVarId>,
        bodies: &mut ff_processes::EventBodies,
        active: &mut HashMap<TriggerSet<SourceVarId>, ExecutionUnit<RegionedVarAddr>>,
        nba: &mut HashMap<TriggerSet<SourceVarId>, ExecutionUnit<RegionedVarAddr>>,
    ) {
        let pending_enables = self.pending_enables.remove(trigger).unwrap_or_default();
        let pending_blocks = self.pending_blocks.remove(trigger).unwrap_or_default();
        if let Some(mut form) = self.pending.remove(trigger) {
            let blocking = self.active_targets.remove(trigger).unwrap_or_default();
            if !pending_enables.is_empty() {
                let mut counts: HashMap<SourceVarId, usize> = HashMap::default();
                for root in &form.roots {
                    *counts.entry(root.target).or_default() += 1;
                }
                let filtered: Vec<_> = pending_enables
                    .into_iter()
                    .filter(|(target, _, _)| {
                        counts.get(target).copied() == Some(1) && !blocking.contains(target)
                    })
                    .collect();
                enables::bind_in_arena(&mut form, filtered, pm);
            }
            let segments = self.schedule.batches.entry(trigger.clone()).or_default();
            if let Some(unit) = bodies.get_mut(trigger).and_then(|body| body.sample.take()) {
                segments.push(EdgeBatch::Procedure(unit));
            }
            let mut targets: Vec<_> = form
                .roots
                .iter()
                .map(|root| VarAtomBase {
                    id: root.target,
                    access: root.access,
                })
                .collect();
            let memories = form.ports.iter().map(|port| port.array).collect();
            targets.extend(
                form.ports
                    .iter()
                    .map(|port| VarAtomBase::new(port.array, 0, pm.var(port.array).width - 1)),
            );
            let enables: HashMap<_, _> = form
                .roots
                .iter()
                .filter_map(|r| r.enable.as_ref().map(|e| (r.target, e.slot)))
                .collect();
            let publish =
                |targets: &[VarAtomBase<_>]| enables::publication(targets, &enables, &memories, pm);
            let commit = publish(&targets);
            // Keep per-`always_ff` granularity in `self.forms.forms` so direct
            // `eval_apply` transitions retain per-block `if (en)` fast paths
            // while still exposing every bound enable node to `dataflow::optimize`.
            let mut r_off = 0;
            let mut p_off = 0;
            for (r_len, p_len) in pending_blocks {
                self.forms.forms.push((
                    trigger.clone(),
                    NextState {
                        roots: form.roots[r_off..r_off + r_len].to_vec(),
                        ports: form.ports[p_off..p_off + p_len].to_vec(),
                    },
                ));
                r_off += r_len;
                p_off += p_len;
            }
            debug_assert_eq!(r_off, form.roots.len());
            debug_assert_eq!(p_off, form.ports.len());
            segments.push(EdgeBatch::Graph(form));
            ff_processes::append_event_body(bodies, trigger, None, commit.clone());
            if blocking.is_empty() {
                active
                    .entry(trigger.clone())
                    .or_insert_with(|| seal_builder(SIRBuilder::new()));
                ff_processes::insert_or_merge_ff_unit(nba, trigger.clone(), commit);
            } else {
                let (early, late): (Vec<_>, Vec<_>) =
                    targets.into_iter().partition(|t| blocking.contains(&t.id));
                for (phase, targets) in [(active, early), (nba, late)] {
                    ff_processes::insert_or_merge_ff_unit(
                        phase,
                        trigger.clone(),
                        publish(&targets),
                    );
                }
            }
        }
    }
}

#[derive(Clone, Default)]
pub(super) struct EdgeSchedule {
    batches: HashMap<TriggerSet<SourceVarId>, Vec<EdgeBatch>>,
}

type EdgeBatch = EdgeEvaluation<SourceVarId, RegionedVarAddr>;

impl EdgeSchedule {
    pub fn has_trigger(&self, trigger: &TriggerSet<SourceVarId>) -> bool {
        self.batches.contains_key(trigger)
    }

    /// Keep symbolic batches and procedural barriers together until all of
    /// their instance inputs have producers in the design graph.
    pub fn finish(
        &self,
        module: &mut SimModule,
        wires: &HashSet<SourceVarId>,
        four_state: bool,
    ) -> Result<(), String> {
        if self.batches.is_empty() {
            return Ok(());
        }
        let values = super::dataflow::optimize(module, wires, four_state)?;
        for (trigger, batches) in &self.batches {
            let mut plan = Vec::with_capacity(batches.len() + 1);
            for batch in batches {
                plan.push(match batch {
                    EdgeBatch::Graph(form) => {
                        EdgeBatch::Graph(form.map(|id| *id, |node| Ok::<_, String>(values[&node]))?)
                    }
                    EdgeBatch::Procedure(unit) => EdgeBatch::Procedure(unit.clone()),
                });
            }
            plan.extend(
                module
                    .event_bodies
                    .get_mut(trigger)
                    .and_then(|body| body.sample.take())
                    .map(EdgeBatch::Procedure),
            );
            module.next_state.evaluations.insert(trigger.clone(), plan);
        }
        Ok(())
    }
}

/// Each register has at most one write along an executed path. A second
/// NBA could produce an observable intermediate update even if the final
/// value equals the old value.
fn register_updates(
    pm: &procedural::ProcModule<'_>,
    body: &[sv::ir::Stmt],
    excluded: &HashSet<String>,
    written: &mut HashSet<SourceVarId>,
) -> bool {
    let calls = |expr| procedural::expr_calls(expr, &mut |_| true);
    body.iter().all(|stmt| match stmt {
        sv::ir::Stmt::Block { body, .. } => register_updates(pm, body, excluded, written),
        sv::ir::Stmt::If {
            condition,
            then_body,
            else_body,
        } => {
            let mut alternate = written.clone();
            if calls(condition)
                || !register_updates(pm, then_body, excluded, written)
                || !register_updates(pm, else_body, excluded, &mut alternate)
            {
                return false;
            }
            written.extend(alternate);
            true
        }
        sv::ir::Stmt::Case {
            selector,
            items,
            default,
            ..
        } => {
            if calls(selector)
                || items
                    .iter()
                    .flat_map(|item| &item.labels)
                    .any(|label| match label {
                        sv::ir::CaseLabel::Value(value) => calls(value),
                        sv::ir::CaseLabel::Range { low, high } => calls(low) || calls(high),
                    })
            {
                return false;
            }
            let before = written.clone();
            for branch in items
                .iter()
                .map(|item| item.body.as_slice())
                .chain(default.as_deref())
            {
                let mut writes = before.clone();
                if !register_updates(pm, branch, excluded, &mut writes) {
                    return false;
                }
                written.extend(writes);
            }
            true
        }
        sv::ir::Stmt::Assign {
            lhs,
            rhs,
            nonblocking,
        } => {
            let name = lhs.name();
            let Some(id) = pm.id(name) else { return false };
            let var = pm.var(id);
            let supported_target = match lhs {
                sv::ir::LValue::Ident(_) => var.array_dims.is_empty(),
                sv::ir::LValue::Select { .. } if !var.array_dims.is_empty() => {
                    var.array_dims.len() == 1 && !procedural::lvalue_calls(lhs, &mut |_| true)
                }
                sv::ir::LValue::Select { msb, lsb, .. } => [msb, lsb].into_iter().all(|bound| {
                    sv::typecheck::eval_const_expr_with_types(
                        bound,
                        pm.constants,
                        pm.parameter_types,
                    )
                    .is_some()
                }),
            };
            supported_target
                && (*nonblocking
                    || (var.array_dims.is_empty()
                        && pm.force_controls(id).is_none()
                        && !pm.force_holds.contains_key(&id)
                        && !pm.procedurally_forced.contains(&id)))
                && !var.hidden
                && var.float.is_none()
                && var.value_kind == celox_design::ValueKind::Bits
                && !excluded.contains(name)
                && !calls(rhs)
                && written.insert(id)
        }
        _ => false,
    })
}

/// `form`, lowered in `raw`, copied into the canonical DAG `dag`.
pub(super) fn canonical_copy(
    raw: &SLTNodeArena<SourceVarId>,
    dag: &mut SLTNodeArena<SourceVarId>,
    form: &NextState,
) -> Result<NextState, celox_slt::canon::ReinternError> {
    let mut copier = Reinterner::new(raw);
    form.map(|id| *id, |node| copier.copy(dag, node))
}

/// The SIR of `form`: every root and port computed from the state before
/// the edge, then the roots stored, then the ports in source order.
pub(super) fn next_state_unit(
    pm: &procedural::ProcModule<'_>,
    dag: &SLTNodeArena<SourceVarId>,
    form: &NextState,
    publication: Publication,
) -> Result<ExecutionUnit<RegionedVarAddr>, String> {
    let element_widths = pm
        .variables
        .iter()
        .filter_map(|(&id, v)| Some((id, unpacked_element_width(v)?)))
        .collect();
    celox_slt::next_state::lower_transition(
        dag,
        form,
        publication,
        pm.four_state,
        |var_id, region| RegionedVarAddrBase { region, var_id },
        &element_widths,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use celox_design::{DeadStorePolicy, RegionedStateAddr, SPARSE_WORKING_REGION, StateAddr};

    fn schedule(
        source: &str,
        graph: bool,
        policy: DeadStorePolicy,
    ) -> celox_sir::SirProgram<StateAddr, RegionedStateAddr> {
        schedule_sources_with_options(
            &[(source, std::path::Path::new("ff.sv"))],
            "Top",
            &[],
            &[],
            &[],
            false,
            &celox_frontend_core::ParallelScheduleOptions {
                unobserved_nets: policy,
                ..Default::default()
            },
            &Default::default(),
            None,
            &mut Vec::new(),
            sv::AnalysisOptions {
                ff_next_state: graph,
                ..Default::default()
            },
        )
        .unwrap()
        .scheduled
        .sir
    }

    #[test]
    fn ram_banks_share_the_sampled_address_at_any_depth() {
        let source = r#"
            module Bank(input wire clk, en, d, input wire [AW-1:0] addr, output reg q);
                parameter AW = 3;
                reg words[0:(1<<AW)-1];
                always @(posedge clk) begin
                    if (en) words[addr] <= d;
                    q <= en ? d : words[addr];
                end
            endmodule
            module Top(input wire clk, select_addr, input wire [AW-1:0] a,b,
                       input wire [3:0] en,d, output wire [3:0] q, observed);
                parameter AW = 3;
                wire [AW-1:0] addr = select_addr ? a : b;
                assign observed = q * d;
                for (genvar i=0; i<4; i++) begin : bank
                    Bank #(.AW(AW)) mem(clk,en[i],d[i],addr,q[i]);
                end
            endmodule
        "#;
        let instructions = |width| {
            let source = source.replace("AW = 3", &format!("AW = {width}"));
            let sir = schedule(&source, true, DeadStorePolicy::Off);
            let units: Vec<_> = sir
                .updates
                .groups(celox_sir::UpdateEntry::FromInputs)
                .flat_map(|(_, units)| units)
                .collect();
            assert_eq!(units.len(), 1);
            let ops: Vec<_> = units[0]
                .blocks
                .values()
                .flat_map(|b| &b.instructions)
                .collect();
            // The output still settles after publication, using the new q.
            let multiply = |op: &SIRInstruction<_>| {
                matches!(op, SIRInstruction::Binary(_, _, BinaryOp::Mul, _))
            };
            assert!(
                sir.updates
                    .observe
                    .iter()
                    .flat_map(|u| u.blocks.values())
                    .flat_map(|b| &b.instructions)
                    .any(multiply)
            );
            assert!(!ops.iter().any(|op| multiply(op)));
            let writes: Vec<_> = ops
                .iter()
                .filter_map(|op| match op {
                    SIRInstruction::Store(target, SIROffset::Element { index, .. }, ..) => {
                        Some((target, index))
                    }
                    _ => None,
                })
                .collect();
            assert_eq!(writes.len(), 4);
            assert_eq!(
                writes
                    .iter()
                    .map(|(target, _)| target)
                    .collect::<HashSet<_>>()
                    .len(),
                4
            );
            assert!(writes.iter().all(|(_, index)| *index == writes[0].1));
            assert!(
                !ops.iter()
                    .any(|op| matches!(op, SIRInstruction::Commit(..)))
            );
            ops.len()
        };
        assert_eq!(instructions(3), instructions(9));
    }

    #[test]
    fn independent_samples_cross_a_procedure_on_the_same_clock() {
        let source = r#"
            module Top(input bit clk, other, input bit [7:0] a,b,
                       output bit [7:0] q0,q1,q2,q3,temp,p,watch,copy);
                always @(posedge clk) begin
                    copy = a+b;
                    q0 <= copy;
                    temp = a*b;
                    p <= temp;
                    temp = p;
                    q1 <= b+a;
                end
                always @(posedge clk) q2 <= a+b;
                always @(posedge clk) q3 <= b+a;
                always @(posedge other) watch <= p;
            endmodule
        "#;
        let sir = schedule(source, true, DeadStorePolicy::Off);
        let units = sir
            .updates
            .groups(celox_sir::UpdateEntry::Sample)
            .map(|(_, units)| units)
            .find(|units| units.len() == 2)
            .unwrap();
        let operations = |unit: &ExecutionUnit<_>, op| {
            unit.blocks
                .values()
                .flat_map(|b| &b.instructions)
                .filter(|i| matches!(i, SIRInstruction::Binary(_,_,actual,_) if *actual == op))
                .count()
        };
        assert_eq!(operations(&units[0], BinaryOp::Mul), 1);
        assert_eq!(operations(&units[1], BinaryOp::Add), 1);
    }

    #[test]
    fn blocking_and_nonblocking_destinations_share_a_value_and_publish_in_their_regions() {
        let source = r#"
            module Top(input bit clk, en, input bit [7:0] d,
                       output bit [7:0] t,q,old,alt);
                always @(posedge clk) begin
                    old <= t;
                    t = d * d;
                    case (en)
                        1'b1: q <= t;
                        default: alt <= t;
                    endcase
                end
            endmodule
        "#;
        let mut trace = FrontendTrace::default();
        let out = schedule_sources_with_options(
            &[(source, std::path::Path::new("destinations.sv"))],
            "Top",
            &[],
            &[],
            &[],
            false,
            &Default::default(),
            &FrontendTraceOptions {
                sim_modules: true,
                ..Default::default()
            },
            Some(&mut trace),
            &mut Vec::new(),
            sv::AnalysisOptions {
                ff_next_state: true,
                ..Default::default()
            },
        )
        .unwrap();
        let modules = trace.sim_modules.unwrap();
        let top = modules.values().find(|m| m.name == "Top").unwrap();
        let (trigger, plan) = top.next_state.evaluations.iter().next().unwrap();
        let [EdgeEvaluation::Graph(form)] = &plan[..] else {
            panic!("expected a symbolic edge: {plan:?}")
        };
        let name = |id| top.variables[&id].path.join(".");
        let names: std::collections::BTreeSet<_> =
            form.roots.iter().map(|r| name(r.target)).collect();
        assert_eq!(
            names.into_iter().collect::<Vec<_>>(),
            ["alt", "old", "q", "t"]
        );
        let writes = |unit: &ExecutionUnit<RegionedVarAddr>| {
            unit.blocks
                .values()
                .flat_map(|b| &b.instructions)
                .filter_map(|i| match i {
                    SIRInstruction::Commit(_, dst, ..) if dst.region == STABLE_REGION => {
                        Some(name(dst.var_id))
                    }
                    _ => None,
                })
                .collect::<std::collections::BTreeSet<_>>()
                .into_iter()
                .collect::<Vec<_>>()
        };
        let split = &top.split_commit_ff_blocks[trigger];
        assert_eq!(writes(&split.active), ["t"]);
        assert_eq!(writes(&split.nba), ["alt", "old", "q"]);
        let operations = |sir: &celox_sir::SirProgram<StateAddr, RegionedStateAddr>| {
            let mut staging_copies = 0;
            let mut multiplies = 0;
            for op in sir
                .updates
                .groups(celox_sir::UpdateEntry::Transition)
                .flat_map(|(_, units)| units)
                .flat_map(|u| u.blocks.values())
                .flat_map(|b| &b.instructions)
            {
                match op {
                    SIRInstruction::Commit(..) => staging_copies += 1,
                    SIRInstruction::Binary(_, _, BinaryOp::Mul, _) => multiplies += 1,
                    _ => {}
                }
            }
            (multiplies, staging_copies)
        };
        assert!(operations(&schedule(source, false, DeadStorePolicy::Off)).1 > 0);
        assert_eq!(operations(&out.scheduled.sir), (1, 0));
    }

    #[test]
    fn mixed_clock_publishes_a_sampled_memory_port_at_its_commit() {
        let source = r#"
            module Top(input bit clk, en, other, input bit [3:0] addr, input bit [7:0] d,
                       output bit [7:0] old, tmp, p, seen);
                always @(posedge other) seen <= old;
                bit [7:0] words[0:8];
                always @(posedge clk) begin
                    tmp = d*d;
                    p <= tmp;
                end
                always @(posedge clk) begin
                    if (en) words[addr] <= d;
                    old <= words[addr];
                end
            endmodule
        "#;
        let sir = schedule(source, true, DeadStorePolicy::Off);
        let stores = |units: &[ExecutionUnit<RegionedStateAddr>]| {
            units
                .iter()
                .flat_map(|u| u.blocks.values())
                .flat_map(|b| &b.instructions)
                .filter_map(|inst| match inst {
                    SIRInstruction::Store(addr, SIROffset::Element { .. }, ..) => Some(addr.region),
                    _ => None,
                })
                .collect::<Vec<_>>()
        };
        assert_eq!(
            sir.updates
                .groups(celox_sir::UpdateEntry::Transition)
                .map(|(_, units)| units)
                .flat_map(|u| stores(u))
                .collect::<Vec<_>>(),
            [STABLE_REGION]
        );
        assert_eq!(
            sir.updates
                .groups(celox_sir::UpdateEntry::Sample)
                .map(|(_, units)| units)
                .flat_map(|u| stores(u))
                .collect::<Vec<_>>(),
            [SPARSE_WORKING_REGION]
        );
        assert!(sir.updates.groups(celox_sir::UpdateEntry::Transition).flat_map(|(_, units)|units).flat_map(|u| u.blocks.values())
            .flat_map(|b| &b.instructions).all(|i| !matches!(i, SIRInstruction::Commit(src,..) if src.region == SPARSE_WORKING_REGION)));
    }

    #[test]
    fn shared_enable_preserves_the_disabled_registers() {
        let source =
            "module Top(input bit clk, en, input bit [31:0] data, output bit [31:0] a,b,c,d);
            always_ff @(posedge clk) if (en) a <= data;
            always_ff @(posedge clk) if (en) b <= a;
            always_ff @(posedge clk) if (en) c <= b;
            always_ff @(posedge clk) if (en) d <= c;
            endmodule";
        let sir = schedule(source, true, DeadStorePolicy::Off);
        let units = sir
            .updates
            .groups(celox_sir::UpdateEntry::Transition)
            .flat_map(|(_, units)| units)
            .collect::<Vec<_>>();
        let blocks: Vec<_> = units.iter().flat_map(|unit| unit.blocks.values()).collect();
        assert_eq!(
            blocks
                .iter()
                .filter(|b| matches!(b.terminator, SIRTerminator::Branch { .. }))
                .count(),
            1
        );
        assert_eq!(
            blocks
                .iter()
                .flat_map(|b| &b.instructions)
                .filter(|inst| matches!(inst, SIRInstruction::Store(..)))
                .count(),
            4
        );
        assert!(
            !blocks
                .iter()
                .flat_map(|b| &b.instructions)
                .any(|inst| matches!(inst, SIRInstruction::Commit(..) | SIRInstruction::Mux(..)))
        );
    }

    #[test]
    fn split_publication_uses_the_sampled_bank_enable() {
        let source = "module Top(input bit clk, clk2, rst, en, input bit [31:0] data,
                                 output bit [31:0] a,b, output bit seen);
            always_ff @(posedge clk or posedge rst)
                if (rst) begin a <= 0; b <= 0; end
                else if (en) begin a <= data; b <= a; end
            always_ff @(posedge clk2) seen <= ^b;
            endmodule";
        let sir = schedule(source, true, DeadStorePolicy::Off);
        let mut banks = 0;
        for (event, units) in sir.updates.groups(celox_sir::UpdateEntry::Publish) {
            for unit in units {
                for block in unit.blocks.values() {
                    let SIRTerminator::Branch {
                        cond,
                        true_block: (write, _),
                        ..
                    } = &block.terminator
                    else {
                        continue;
                    };
                    let Some(slot) = block.instructions.iter().find_map(|i| match i {
                        SIRInstruction::Load(r, addr, SIROffset::Static(0), 1)
                            if r == cond && addr.region == WORKING_REGION =>
                        {
                            Some(addr)
                        }
                        _ => None,
                    }) else {
                        continue;
                    };
                    let writes = &unit.blocks[write].instructions;
                    assert_eq!(
                        writes
                            .iter()
                            .filter(|i| matches!(i, SIRInstruction::Commit(_, _, _, 32, _)))
                            .count(),
                        2
                    );
                    let samples = sir
                        .updates
                        .at(event, celox_sir::UpdateEntry::Sample)
                        .unwrap();
                    assert!(samples.iter().flat_map(|s| s.blocks.values()).any(|b| {
                        b.instructions.iter().any(
                            |i| matches!(i, SIRInstruction::Store(addr, _, 1, ..) if addr == slot),
                        )
                    }));
                    assert!(!samples.iter().flat_map(|s| s.blocks.values()).flat_map(|b| &b.instructions).any(|i|
                        matches!(i, SIRInstruction::Commit(src, dst, _, 32, _) if src.region == STABLE_REGION && dst.region == WORKING_REGION)));
                    banks += 1;
                }
            }
        }
        assert!(banks >= 1, "the bank must use guarded publication");
    }

    #[test]
    fn split_clock_branches_once_for_a_bank_alongside_an_unconditional_write() {
        let source =
            "module Top(input bit clk, clk2, en, input bit [31:0] data, output bit observed,
                         output bit [31:0] a,b,c, other);
            always_ff @(posedge clk) if (en) a <= data;
            always_ff @(posedge clk) if (en) b <= a;
            always_ff @(posedge clk) if (en) c <= b;
            always_ff @(posedge clk) other <= c;
            always_ff @(posedge clk2) observed <= ^other;
            endmodule";
        let sir = schedule(source, true, DeadStorePolicy::Off);
        let blocks = sir
            .updates
            .groups(celox_sir::UpdateEntry::Sample)
            .flat_map(|(_, units)| units)
            .flat_map(|unit| unit.blocks.values())
            .collect::<Vec<_>>();
        assert_eq!(
            blocks
                .iter()
                .filter(|b| matches!(b.terminator, SIRTerminator::Branch { .. }))
                .count(),
            1
        );
        assert!(
            !blocks
                .iter()
                .flat_map(|b| &b.instructions)
                .any(|op| matches!(op, SIRInstruction::Mux(..)))
        );
    }

    #[test]
    fn comb_driver_reaches_a_clocked_sink_in_a_testbench() {
        let source = r#"
            module Top(input bit clk, input bit [3:0] data, output bit [3:0] q);
                wire [7:0] padded = {data, 4'b0};
                always_ff @(posedge clk) q <= padded[3:0];
                initial begin #10; $display("%h", q); end
            endmodule
        "#;
        let loads = |graph| {
            let sir = schedule(source, graph, DeadStorePolicy::PreserveTopPorts);
            if !graph {
                assert!(
                    sir.updates
                        .groups(celox_sir::UpdateEntry::FromInputs)
                        .next()
                        .is_none()
                );
            }
            sir.updates
                .groups(celox_sir::UpdateEntry::Transition)
                .flat_map(|(_, units)| units)
                .flat_map(|unit| unit.blocks.values())
                .flat_map(|block| &block.instructions)
                .filter(|inst| matches!(inst, SIRInstruction::Load(..)))
                .count()
        };
        assert!(loads(false) > 0);
        assert_eq!(loads(true), 0);
    }

    #[test]
    fn an_edge_reuses_an_existing_comb_sum_in_a_testbench() {
        let source = r#"
            module Top(input bit clk, input bit [7:0] a,b, output bit [7:0] q, y);
                wire [7:0] left = a ^ 8'h25;
                wire [7:0] right = b ^ 8'h87;
                wire [7:0] sum = left + right;
                assign y = sum;
                always_ff @(posedge clk) q <= right + left;
                initial begin #10; $display("%h", q); end
            endmodule
        "#;
        let edge_adds = |graph, policy| {
            let sir = schedule(source, graph, policy);
            if !graph {
                assert!(
                    sir.updates
                        .groups(celox_sir::UpdateEntry::FromInputs)
                        .next()
                        .is_none()
                );
            }
            sir.updates
                .groups(celox_sir::UpdateEntry::Transition)
                .flat_map(|(_, units)| units)
                .flat_map(|unit| unit.blocks.values())
                .flat_map(|block| &block.instructions)
                .filter(|inst| matches!(inst, SIRInstruction::Binary(_, _, BinaryOp::Add, _)))
                .count()
        };
        assert_eq!(edge_adds(false, DeadStorePolicy::PreserveTopPorts), 1);
        assert_eq!(edge_adds(true, DeadStorePolicy::PreserveTopPorts), 0);
        assert_eq!(edge_adds(true, DeadStorePolicy::Off), 1);
    }

    #[test]
    fn shared_next_value_is_computed_once_before_publication() {
        let source = r#"
            module Top(input bit clk, input bit [7:0] a, b,
                       output bit [7:0] q, r, sum, delayed);
                assign sum = a + b;
                always_ff @(posedge clk) delayed <= sum;
                always_ff @(posedge clk) q <= a + b;
                always_ff @(posedge clk) r <= b + a;
            endmodule
        "#;
        let additions = |graph| {
            let sir = schedule(source, graph, DeadStorePolicy::Off);
            assert_eq!(
                sir.updates
                    .groups(celox_sir::UpdateEntry::FromInputs)
                    .next()
                    .is_some(),
                graph
            );
            let ticks = if graph {
                celox_sir::UpdateEntry::FromInputs
            } else {
                celox_sir::UpdateEntry::Transition
            };
            sir.updates
                .groups(ticks)
                .flat_map(|(_, units)| units)
                .flat_map(|unit| unit.blocks.values())
                .flat_map(|block| &block.instructions)
                .filter(|inst| matches!(inst, SIRInstruction::Binary(_, _, BinaryOp::Add, _)))
                .count()
        };
        assert_eq!(additions(false), 2);
        assert_eq!(additions(true), 1);
    }

    #[test]
    fn conditional_clock_reads_reuse_an_independently_observed_value() {
        use celox_design::BinaryOp;
        use celox_sir::SIRInstruction;

        let source = r#"
module Top(input bit src, a, b, ena, enb, input bit [7:0] d,
           output bit [7:0] qa, qb, output int changes);
    bit [7:0] x;
    always_ff @(posedge src) x <= d;
    wire [7:0] product = x * x;
    always_ff @(posedge a) qa <= ena ? product : 8'd0;
    always_ff @(posedge b) qb <= enb ? product : 8'd0;
    OBSERVER
endmodule"#;
        for observed in [false, true] {
            let watch = if observed {
                "initial forever begin @(product); changes++; end"
            } else {
                ""
            };
            let source = source.replace("OBSERVER", watch);
            let sir = schedule(&source, true, DeadStorePolicy::PreserveTopPorts);
            let products = sir
                .updates
                .groups(celox_sir::UpdateEntry::Transition)
                .flat_map(|(_, units)| units)
                .flat_map(|unit| unit.blocks.values())
                .flat_map(|block| &block.instructions)
                .filter(|inst| matches!(inst, SIRInstruction::Binary(_, _, BinaryOp::Mul, _)))
                .count();
            assert_eq!(
                products,
                if observed { 0 } else { 2 },
                "observed={observed}"
            );
        }
    }

    #[test]
    fn cross_instance_fpga_wrapper_flops_bank_and_factor_reset_and_clken() {
        let source = r#"
module rvdff #(parameter WIDTH = 1) (
    input logic [WIDTH-1:0] din,
    input logic clk,
    input logic rst_l,
    output logic [WIDTH-1:0] dout
);
    always_ff @(posedge clk or negedge rst_l) begin
        if (rst_l == 0)
            dout[WIDTH-1:0] <= 0;
        else
            dout[WIDTH-1:0] <= din[WIDTH-1:0];
    end
endmodule

module rvdffs #(parameter WIDTH = 1) (
    input logic [WIDTH-1:0] din,
    input logic en,
    input logic clk,
    input logic rst_l,
    output logic [WIDTH-1:0] dout
);
    rvdff #(WIDTH) dffs (.din((en) ? din[WIDTH-1:0] : dout[WIDTH-1:0]), .*);
endmodule

module rvdff_fpga #(parameter WIDTH = 1) (
    input logic [WIDTH-1:0] din,
    input logic clk,
    input logic clken,
    input logic rawclk,
    input logic rst_l,
    output logic [WIDTH-1:0] dout
);
    rvdffs #(WIDTH) dffs (.clk(rawclk), .en(clken), .*);
endmodule

module rvdffs_fpga #(parameter WIDTH = 1) (
    input logic [WIDTH-1:0] din,
    input logic en,
    input logic clk,
    input logic clken,
    input logic rawclk,
    input logic rst_l,
    output logic [WIDTH-1:0] dout
);
    rvdffs #(WIDTH) dffs (.clk(rawclk), .en(clken & en), .*);
endmodule

module Sub(
    input logic clk, rst_l, clken, en1, en2,
    input logic [31:0] d0, d1, d2, d3,
    output logic [31:0] q0, q1, q2, q3
);
    rvdff_fpga  #(32) f0 (.din(d0), .dout(q0), .clken(clken), .rawclk(clk), .*);
    rvdff_fpga  #(32) f1 (.din(d1), .dout(q1), .clken(clken), .rawclk(clk), .*);
    rvdffs_fpga #(32) f2 (.din(d2), .dout(q2), .en(en1), .clken(clken), .rawclk(clk), .*);
    rvdffs_fpga #(32) f3 (.din(d3), .dout(q3), .en(en2), .clken(clken), .rawclk(clk), .*);
endmodule

module Top(
    input bit clk, clk2, rst_l, in_clken, in_en1, in_en2,
    input bit [31:0] in_d,
    output bit [31:0] q0, q1, q2, q3,
    output bit seen
);
    logic clken, en1, en2;
    logic [31:0] d0, d1, d2, d3;
    always_ff @(posedge clk) begin
        clken <= in_clken;
        en1 <= in_en1;
        en2 <= in_en2;
        d0 <= in_d + 32'd1;
        d1 <= in_d + 32'd2;
        d2 <= in_d + 32'd3;
        d3 <= in_d + 32'd4;
    end
    logic sub_clken, sub_en1, sub_en2;
    assign sub_clken = clken & en2;
    assign sub_en1 = en1;
    assign sub_en2 = en2;
    Sub u(.clk(clk), .rst_l(rst_l), .clken(sub_clken), .en1(sub_en1), .en2(sub_en2),
          .d0(d0), .d1(d1), .d2(d2), .d3(d3), .q0(q0), .q1(q1), .q2(q2), .q3(q3));
    always_ff @(posedge clk2) seen <= ^q0 ^ ^q1 ^ ^q2 ^ ^q3;
endmodule
"#;
        let sir = schedule(source, true, DeadStorePolicy::PreserveTopPorts);
        let mut guarded_commits = 0usize;
        for (_, units) in sir.updates.groups(celox_sir::UpdateEntry::Publish) {
            for unit in units {
                for block in unit.blocks.values() {
                    if let SIRTerminator::Branch {
                        true_block: (write, _),
                        ..
                    } = &block.terminator
                    {
                        guarded_commits += unit.blocks[write]
                            .instructions
                            .iter()
                            .filter(|i| matches!(i, SIRInstruction::Commit(_, _, _, 32, _)))
                            .count();
                    }
                }
            }
        }
        // All 4 wrapper flops (both `rvdff_fpga` sharing `sub_clken` and both
        // singleton `rvdffs_fpga` with distinct `en1`/`en2` coarsened into
        // `sub_clken`) must be banked on both `clk` and `rst_l` (8 guarded commits).
        assert_eq!(
            guarded_commits, 8,
            "expected all 4 wrapper flops banked on clk + rst_l, got {guarded_commits}"
        );
    }
}
