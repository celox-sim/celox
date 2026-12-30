//! Cross-instance write-enable banking after `connect_samples`.
//!
//! Frontends that lower flip-flop wrappers (such as `rvdffe`, `rvdffs`,
//! `rvdff_fpga`, `rvdffs_fpga`, `rvdffsc_fpga`) per module cannot see feedback
//! muxes whose `en ? din : dout` selector lives in a parent wrapper module,
//! and cannot group enabled registers instantiated across separate modules
//! that share the same clock-enable or reset wire.
//!
//! After `connect_samples`, this pass recognizes scalar feedback patterns
//! (`Mux(en, din, target)` and reset-wrapped `Mux(rst, rst_val, Mux(en, din, target))`),
//! peeking through single-driver pure combinational wrapper wires when safe,
//! groups registers sharing a canonical enable condition into banks with a
//! private working-region enable slot, and guards both their staged sample
//! writes (`WriteEnable`) and their `UpdateEntry::Publish` commits.

use super::*;
use crate::symbolic::artifact::{EdgeEvaluation, InstanceValue, SymbolicVariable};
use celox_design::{
    BinaryOp, DeadStorePolicy, DomainKind, PortTypeKind, UnaryOp, VariableMetadata, WORKING_REGION,
};
use celox_sir::{
    ExecutionUnit, SIRBuilder, SIRInstruction, SIROffset, SIRTerminator, SIRValue, UpdateEntry,
};
use celox_slt::next_state::WriteEnable;

/// Minimum total register byte width for a bank with fewer than
/// [`MIN_BANK_ROOTS`] registers to pay for guarded sample/publish branches
/// over unguarded 64-bit wide-word commits.
const MIN_BANK_BYTES: usize = 8;

/// Minimum register count for a narrow bank to pay for guarded sample/publish
/// branches even when its total byte width is below [`MIN_BANK_BYTES`].
const MIN_BANK_ROOTS: usize = 4;

/// Maximum mux nesting depth when peeling outer selectors (e.g. reset, clear)
/// around a feedback mux.
const MAX_NESTING_DEPTH: usize = 2;

/// Maximum depth when resolving 1-bit `And`/`LogicAnd` enable wires through
/// `comb_blocks` to expose shared clock-enable conjuncts (`rvdffs_fpga`,
/// `rvdffsc_fpga`) without re-expanding already-materialized parent wires.
const MAX_COND_EXPAND_DEPTH: usize = 2;

struct BankCandidate {
    batch_idx: usize,
    root_idx: usize,
    target: AbsoluteAddr,
    width: usize,
    data: NodeId,
    expanded_value: NodeId,
}

impl StateGraph {
    /// Group cross-instance enabled scalar flip-flops into guarded banks after
    /// `connect_samples` has exposed wrapper feedback muxes.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn bind_connected_enables(
        &mut self,
        design: &mut Design,
        units: &mut Units,
        initial: &[InstanceValue],
        split_commits: &mut SplitCommits,
        shapes: &mut HashMap<AbsoluteAddr, (usize, bool)>,
        active_writes: &HashMap<AbsoluteAddr, HashSet<AbsoluteAddr>>,
        parallel: &ParallelScheduleOptions,
        four_state: bool,
        source_actions: &HashMap<AbsoluteAddr, Vec<EventAction>>,
    ) -> Result<(), ParserError> {
        if four_state || parallel.enabled() || self.evaluations.is_empty() {
            return Ok(());
        }

        // Variables whose combinational drivers must not be expanded across
        // the sampling boundary (active-region writes, non-zero initializers,
        // arrays, testbench variables, preserved ports, procedural writers).
        let blocked = collect_blocked_comb_wires(
            design,
            units,
            initial,
            active_writes,
            &self.comb_blocks,
            &self.evaluations,
            parallel,
        );

        // Single-driver pure whole-object combinational wire drivers and
        // whole-variable wire copy aliases.
        let comb_drivers =
            collect_pure_comb_drivers(&self.comb_blocks, &self.global_arena, shapes, &blocked);
        let copy_aliases = collect_whole_copy_aliases(&comb_drivers, &self.global_arena, shapes);
        let init_zero = compute_initial_zero(&self.global_arena, &blocked);

        // Signals whose publication may acquire edge triggers or wait-site
        // notifications stay outside enable banking.
        let mut globally_excluded: HashSet<AbsoluteAddr> = HashSet::default();
        globally_excluded.extend(design.unpacked_element_widths.keys().copied());
        let event_roots: HashSet<AbsoluteAddr> = units
            .updates
            .events
            .keys()
            .copied()
            .chain(design.sensed_signals.keys().copied())
            .chain(design.sensed_signals.values().copied())
            .collect();
        globally_excluded.extend(event_roots.iter().copied());
        // `design.clock_domains` records every port-connection alias in the
        // design; exclude only aliases belonging to an actual event domain.
        for (&src, &canon) in &design.clock_domains {
            if event_roots.contains(&src) || event_roots.contains(&canon) {
                globally_excluded.insert(src);
                globally_excluded.insert(canon);
            }
        }
        // Exclude targets with blocking/active writes in ANY event, procedural
        // writers in ANY event, process/function/NBA/host writers, or distinct
        // next-state expressions across multiple events so simultaneous edges
        // and repeated deferred evaluations preserve exact staging semantics.
        // Identical next-state expressions on shared triggers (e.g.
        // `always_ff @(posedge clk or negedge rst_l)`) evaluate the exact same
        // condition and data on simultaneous edges and stay eligible.
        for active in active_writes.values() {
            globally_excluded.extend(active.iter().copied());
        }
        let mut target_expr: HashMap<AbsoluteAddr, NodeId> = HashMap::default();
        let mut target_events: HashMap<AbsoluteAddr, HashSet<AbsoluteAddr>> = HashMap::default();
        for (&ev, batches) in &self.evaluations {
            for batch in batches {
                match batch {
                    EdgeEvaluation::Graph(form) => {
                        for root in &form.roots {
                            target_events.entry(root.target).or_default().insert(ev);
                            if let Some(&prev) = target_expr.get(&root.target) {
                                if prev != root.value {
                                    globally_excluded.insert(root.target);
                                }
                            } else {
                                target_expr.insert(root.target, root.value);
                            }
                        }
                        for port in &form.ports {
                            globally_excluded.insert(port.array);
                        }
                    }
                    EdgeEvaluation::Procedure(unit) => {
                        for inst in unit.blocks.values().flat_map(|b| &b.instructions) {
                            if let Some(addrs) = inst.state_writes().objects() {
                                globally_excluded.extend(addrs.map(|a| a.absolute_addr()));
                            } else {
                                return Ok(());
                            }
                        }
                    }
                }
            }
        }
        for path in &self.comb_blocks {
            if let LogicPathTarget::Process { unit, .. } = &path.target {
                for inst in unit.blocks.values().flat_map(|b| &b.instructions) {
                    if let Some(addrs) = inst.state_writes().objects() {
                        globally_excluded.extend(addrs.copied());
                    } else {
                        return Ok(());
                    }
                }
            }
        }
        for unit in units
            .processes
            .iter()
            .map(|p| &p.kernel)
            .chain(units.functions.iter().map(|f| &f.unit))
        {
            for inst in unit.blocks.values().flat_map(|b| &b.instructions) {
                if let Some(addrs) = inst.state_writes().objects() {
                    globally_excluded.extend(addrs.map(|a| a.absolute_addr()));
                } else {
                    return Ok(());
                }
            }
        }
        for site in &units.timing.nba_sites {
            globally_excluded.insert(site.target);
        }
        for site in &units.timing.host_request_sites {
            globally_excluded.extend(site.results.iter().map(|a| a.id));
        }
        for site in &units.timing.wait_sites {
            for &(sig, _) in &site.terms {
                globally_excluded.insert(sig);
            }
            for gate in site.gates.iter().flatten() {
                globally_excluded.extend(gate.reads());
            }
        }

        // Build one canonical interning table over `self.global_arena` so newly
        // constructed boolean enable expressions share canonical `NodeId`s.
        let mut intern: HashMap<SLTNode<AbsoluteAddr>, NodeId> =
            HashMap::with_capacity_and_hasher(self.global_arena.len(), Default::default());
        for (idx, node) in self.global_arena.iter().enumerate() {
            intern.entry(node.clone()).or_insert(NodeId(idx));
        }

        let root_instance = design.expanded[&InstancePath(Vec::new())];
        let mut next_var_id = design.modules[&design.root_id]
            .variables
            .keys()
            .map(|id| id.0 + 1)
            .max()
            .unwrap_or(0);

        let mut events: Vec<AbsoluteAddr> = self.evaluations.keys().copied().collect();
        events.sort_unstable();

        // Phase 1: Plan profitable candidate banks for every event before
        // committing so multi-event targets can be verified across all of
        // their writing events and coordinated with a shared pending slot.
        struct PlannedEvent {
            event: AbsoluteAddr,
            publish_commits: HashMap<AbsoluteAddr, (usize, usize)>,
            banks: Vec<(usize, NodeId, Vec<BankCandidate>)>,
        }
        let mut planned: Vec<PlannedEvent> = Vec::new();

        for event in events {
            let batches_roots: usize = self
                .evaluations
                .get(&event)
                .map(|bs| {
                    bs.iter()
                        .map(|b| match b {
                            EdgeEvaluation::Graph(f) => f.roots.len(),
                            _ => 0,
                        })
                        .sum()
                })
                .unwrap_or(0);
            if source_actions.contains_key(&event) {
                continue;
            }
            let Some(publish_units) = units.updates.at(&event, UpdateEntry::Publish) else {
                continue;
            };
            if publish_units.is_empty() {
                continue;
            }
            let Some(batches) = self.evaluations.get(&event) else {
                continue;
            };
            if batches_roots == 0 {
                continue;
            }

            // Collect per-event exclusions: active blocking writes, duplicate
            // roots, RAM ports, already-enabled roots, and targets written (or
            // read from non-stable working storage) by procedures. Reading a
            // pre-publish `STABLE_REGION` value in a procedure never conflicts
            // with deferred banking into `WORKING_REGION`.
            let mut excluded = globally_excluded.clone();
            if let Some(active) = active_writes.get(&event) {
                excluded.extend(active.iter().copied());
            }
            let mut seen_targets = HashSet::default();
            let mut opaque_procedure = false;
            for batch in batches {
                match batch {
                    EdgeEvaluation::Graph(form) => {
                        for root in &form.roots {
                            if !seen_targets.insert(root.target) || root.enable.is_some() {
                                excluded.insert(root.target);
                            }
                        }
                        for port in &form.ports {
                            excluded.insert(port.array);
                        }
                    }
                    EdgeEvaluation::Procedure(unit) => {
                        for inst in unit.blocks.values().flat_map(|b| &b.instructions) {
                            if let Some(addrs) = inst.state_reads().objects() {
                                excluded.extend(
                                    addrs
                                        .filter(|a| a.region != STABLE_REGION)
                                        .map(|a| a.absolute_addr()),
                                );
                            } else {
                                opaque_procedure = true;
                            }
                            if let Some(addrs) = inst.state_writes().objects() {
                                excluded.extend(addrs.map(|a| a.absolute_addr()));
                            } else {
                                opaque_procedure = true;
                            }
                        }
                    }
                }
            }
            if opaque_procedure {
                continue;
            }

            // Locate every simple unconditional whole-object `Commit(WORKING -> STABLE)`
            // in this event's `Publish` phase.
            let publish_commits =
                index_simple_publish_commits(publish_units, shapes, &mut excluded);
            if publish_commits.is_empty() {
                continue;
            }

            // Extract `(condition, data, expanded_value)` for every eligible
            // root across all graph batches of this event, grouping by
            // `(proc_epoch, canonical condition)`. Incrementing `proc_epoch`
            // only across procedures that may write `STABLE_REGION` preserves
            // condition invariance without shattering banks across pure-NBA
            // procedures (such as SRAM write blocks).
            let mut by_condition: BTreeMap<(usize, usize), (NodeId, Vec<BankCandidate>)> =
                BTreeMap::new();
            let mut cond_errors = None;
            let mut ctx = ExtractCtx {
                arena: &mut self.global_arena,
                intern: &mut intern,
                comb_drivers: &comb_drivers,
                copy_aliases: &copy_aliases,
                blocked: &blocked,
                init_zero: &init_zero,
                cond_cache: HashMap::default(),
            };

            let mut proc_epoch = 0usize;
            let mut has_non_movable = false;
            for (batch_idx, batch) in batches.iter().enumerate() {
                let EdgeEvaluation::Graph(form) = batch else {
                    if let EdgeEvaluation::Procedure(unit) = batch {
                        let splits_graph = has_non_movable
                            || unit
                                .blocks
                                .values()
                                .any(|b| matches!(b.terminator, SIRTerminator::Error(_)))
                            || unit
                                .blocks
                                .values()
                                .flat_map(|b| &b.instructions)
                                .any(|inst| {
                                    relocation::blocks_sample_delay(
                                        inst,
                                        &units.runtime_event_sites,
                                    ) || inst.state_writes().objects().is_none_or(|mut objs| {
                                        objs.any(|a| a.region == STABLE_REGION)
                                    })
                                });
                        if splits_graph {
                            proc_epoch += 1;
                            has_non_movable = false;
                        }
                    } else {
                        proc_epoch += 1;
                        has_non_movable = false;
                    }
                    continue;
                };
                if !has_non_movable {
                    has_non_movable = celox_slt::canon::reachable(ctx.arena, form.nodes())
                        .into_iter()
                        .any(|n| {
                            matches!(
                                ctx.arena.get(n),
                                SLTNode::ForFold { .. }
                                    | SLTNode::ForFoldGroup { .. }
                                    | SLTNode::Capture { .. }
                            )
                        });
                }
                for (root_idx, root) in form.roots.iter().enumerate() {
                    if excluded.contains(&root.target)
                        || !publish_commits.contains_key(&root.target)
                    {
                        continue;
                    }
                    let Some(&(width, _)) = shapes.get(&root.target) else {
                        continue;
                    };
                    if width == 0 || root.access.lsb != 0 || root.access.msb + 1 != width {
                        continue;
                    }
                    let mut visited_wires = Vec::new();
                    match ctx.extract_write_enable(
                        root.value,
                        root.target,
                        root.access,
                        0,
                        &mut visited_wires,
                    ) {
                        Ok(Some((condition, data, expanded_value))) => {
                            by_condition
                                .entry((proc_epoch, condition.0))
                                .or_insert_with(|| (condition, Vec::new()))
                                .1
                                .push(BankCandidate {
                                    batch_idx,
                                    root_idx,
                                    target: root.target,
                                    width,
                                    data,
                                    expanded_value,
                                });
                        }
                        Ok(None) => {}
                        Err(err) => {
                            cond_errors = Some(err);
                            break;
                        }
                    }
                }
                if cond_errors.is_some() {
                    break;
                }
            }
            if let Some(err) = cond_errors {
                return Err(ParserError::illegal_context(
                    "connected write-enable banking",
                    err,
                    None,
                ));
            }

            // Coarsen small/singleton banks whose enable condition is a
            // conjunction (`clken & local_en`, optionally wrapped in an outer
            // reset `rst | (clken & local_en)`) into a shared coarse `clken`
            // bank whenever `clken` covers enough roots/bytes.
            coarsen_small_conjunct_banks(&mut by_condition, &mut self.global_arena, &mut intern)
                .map_err(|err| {
                    ParserError::illegal_context("connected write-enable banking", err, None)
                })?;

            let banks: Vec<(usize, NodeId, Vec<BankCandidate>)> = by_condition
                .into_iter()
                .filter(|(_, (_, bank))| {
                    let bank_bytes: usize = bank.iter().map(|c| c.width.div_ceil(8)).sum();
                    bank.len() >= MIN_BANK_ROOTS || bank_bytes >= MIN_BANK_BYTES
                })
                .map(|((epoch, _), (cond, bank))| (epoch, cond, bank))
                .collect();
            if !banks.is_empty() {
                planned.push(PlannedEvent {
                    event,
                    publish_commits,
                    banks,
                });
            }
        }

        // A target written by `>= 2` events may only be banked if EVERY event
        // writing it banks it; otherwise an unbanked event could stage a write
        // to `WORKING[target]` without setting the coordinated pending flag.
        loop {
            let mut banked_events_by_target: HashMap<AbsoluteAddr, usize> = HashMap::default();
            for pe in &planned {
                for (_, _, bank) in &pe.banks {
                    for cand in bank {
                        *banked_events_by_target.entry(cand.target).or_default() += 1;
                    }
                }
            }
            let mut rejected: HashSet<AbsoluteAddr> = HashSet::default();
            for (&target, &banked_count) in &banked_events_by_target {
                let total_writers = target_events.get(&target).map_or(0, HashSet::len);
                if total_writers >= 2 && banked_count != total_writers {
                    rejected.insert(target);
                }
            }
            if rejected.is_empty() {
                break;
            }
            for pe in &mut planned {
                for (_, _, bank) in &mut pe.banks {
                    bank.retain(|cand| !rejected.contains(&cand.target));
                }
                pe.banks.retain(|(_, _, bank)| {
                    let bank_bytes: usize = bank.iter().map(|c| c.width.div_ceil(8)).sum();
                    bank.len() >= MIN_BANK_ROOTS || bank_bytes >= MIN_BANK_BYTES
                });
            }
            planned.retain(|pe| !pe.banks.is_empty());
        }

        // Build connected components of planned events that share at least one
        // banked target. Give each event in a multi-event component its own
        // 1-bit `event_pending_write` flag and check ONLY the other events'
        // flags in `cross_event_checks`, so multiple graph epochs within the
        // same event never falsely trigger cross-event hold staging.
        let mut target_to_pe: HashMap<AbsoluteAddr, Vec<usize>> = HashMap::default();
        for (pe_idx, pe) in planned.iter().enumerate() {
            for (_, _, bank) in &pe.banks {
                for cand in bank {
                    target_to_pe.entry(cand.target).or_default().push(pe_idx);
                }
            }
        }
        let mut adj: Vec<Vec<usize>> = vec![Vec::new(); planned.len()];
        for indices in target_to_pe.values() {
            if indices.len() >= 2 {
                let first = indices[0];
                for &other in &indices[1..] {
                    adj[first].push(other);
                    adj[other].push(first);
                }
            }
        }
        let mut event_flag_for: Vec<Option<AbsoluteAddr>> = vec![None; planned.len()];
        let mut cross_checks_for: Vec<Vec<AbsoluteAddr>> = vec![Vec::new(); planned.len()];
        let mut visited = vec![false; planned.len()];
        for start in 0..planned.len() {
            if visited[start] || adj[start].is_empty() {
                continue;
            }
            let mut stack = vec![start];
            let mut component = Vec::new();
            visited[start] = true;
            while let Some(u) = stack.pop() {
                component.push(u);
                for &v in &adj[u] {
                    if !visited[v] {
                        visited[v] = true;
                        stack.push(v);
                    }
                }
            }
            if component.len() >= 2 {
                component.sort_unstable();
                let mut flags = Vec::with_capacity(component.len());
                for &idx in &component {
                    let ev_id = SourceVarId(next_var_id);
                    next_var_id += 1;
                    declare_enable_slot(design, ev_id);
                    let ev_slot = AbsoluteAddr {
                        instance_id: root_instance,
                        var_id: ev_id,
                    };
                    shapes.insert(ev_slot, (1, false));
                    event_flag_for[idx] = Some(ev_slot);
                    flags.push((idx, ev_slot));
                }
                for &(idx, _) in &flags {
                    cross_checks_for[idx] = flags
                        .iter()
                        .filter(|&&(other, _)| other != idx)
                        .map(|&(_, slot)| slot)
                        .collect();
                }
            }
        }

        // Phase 2: Commit surviving planned banks.
        let mut total_banks = 0usize;
        let mut total_roots = 0usize;
        let mut total_bytes = 0usize;

        for (pe_idx, pe) in planned.into_iter().enumerate() {
            let event = pe.event;
            let publish_commits = pe.publish_commits;
            let cross_event_checks = std::mem::take(&mut cross_checks_for[pe_idx]);

            let mut assigned: HashMap<(usize, usize), (WriteEnable<AbsoluteAddr>, NodeId)> =
                HashMap::default();
            let mut removed_commits: HashMap<usize, HashSet<usize>> = HashMap::default();
            let mut guarded_banks: Vec<(AbsoluteAddr, Vec<SIRInstruction<RegionedAbsoluteAddr>>)> =
                Vec::new();
            let mut epoch_bank_counts: HashMap<usize, usize> = HashMap::default();
            for &(epoch, _, _) in &pe.banks {
                *epoch_bank_counts.entry(epoch).or_default() += 1;
            }
            let multi_epoch = epoch_bank_counts.len() > 1;
            let multi_bank = pe.banks.len() > 1;
            let mut event_pending_slot = event_flag_for[pe_idx].or_else(|| {
                multi_bank.then(|| {
                    let p_id = SourceVarId(next_var_id);
                    next_var_id += 1;
                    declare_enable_slot(design, p_id);
                    let p_slot = AbsoluteAddr {
                        instance_id: root_instance,
                        var_id: p_id,
                    };
                    shapes.insert(p_slot, (1, false));
                    p_slot
                })
            });
            let mut epoch_pending_slots: HashMap<usize, AbsoluteAddr> = HashMap::default();
            let mut extra_clear_slots: Vec<AbsoluteAddr> = Vec::new();
            if multi_epoch {
                let mut epochs: Vec<usize> = epoch_bank_counts.keys().copied().collect();
                epochs.sort_unstable();
                for epoch in epochs {
                    if epoch_bank_counts[&epoch] > 1 {
                        let ep_id = SourceVarId(next_var_id);
                        next_var_id += 1;
                        declare_enable_slot(design, ep_id);
                        let ep_slot = AbsoluteAddr {
                            instance_id: root_instance,
                            var_id: ep_id,
                        };
                        shapes.insert(ep_slot, (1, false));
                        epoch_pending_slots.insert(epoch, ep_slot);
                        extra_clear_slots.push(ep_slot);
                    }
                }
            }

            for (epoch, condition, bank) in pe.banks {
                let bank_bytes: usize = bank.iter().map(|c| c.width.div_ceil(8)).sum();
                let var_id = SourceVarId(next_var_id);
                next_var_id += 1;
                declare_enable_slot(design, var_id);
                let slot = AbsoluteAddr {
                    instance_id: root_instance,
                    var_id,
                };
                shapes.insert(slot, (1, false));
                let event_pending = *event_pending_slot.get_or_insert(slot);
                let reeval_pending = if multi_epoch {
                    epoch_pending_slots.get(&epoch).copied().unwrap_or(slot)
                } else {
                    event_pending
                };

                let mut commits = Vec::with_capacity(bank.len());
                for cand in bank {
                    assigned.insert(
                        (cand.batch_idx, cand.root_idx),
                        (
                            WriteEnable {
                                slot,
                                condition,
                                data: cand.data,
                                reeval_pending: Some(reeval_pending),
                                event_pending_write: Some(event_pending),
                                cross_event_checks: cross_event_checks.clone(),
                            },
                            cand.expanded_value,
                        ),
                    );
                    let &(unit_idx, inst_idx) = &publish_commits[&cand.target];
                    removed_commits
                        .entry(unit_idx)
                        .or_default()
                        .insert(inst_idx);
                    commits.push(SIRInstruction::Commit(
                        RegionedAbsoluteAddr::from_absolute_addr(WORKING_REGION, cand.target),
                        RegionedAbsoluteAddr::from_absolute_addr(STABLE_REGION, cand.target),
                        SIROffset::Static(0),
                        cand.width,
                        Vec::new(),
                    ));
                }
                total_banks += 1;
                total_roots += commits.len();
                total_bytes += bank_bytes;
                guarded_banks.push((slot, commits));
            }

            // Attach `WriteEnable` and update `root.value` to the expanded
            // feedback expression in `self.evaluations`.
            if let Some(batches) = self.evaluations.get_mut(&event) {
                for (batch_idx, batch) in batches.iter_mut().enumerate() {
                    let EdgeEvaluation::Graph(form) = batch else {
                        continue;
                    };
                    for (root_idx, root) in form.roots.iter_mut().enumerate() {
                        if let Some((enable, expanded_value)) =
                            assigned.remove(&(batch_idx, root_idx))
                        {
                            root.value = expanded_value;
                            root.enable = Some(enable);
                        }
                    }
                }
            }

            // Remove moved commits from the original straight-line `Publish`
            // units and append the guarded publication unit. Keep unit indices
            // aligned with `split_commits[&event]` when blocking splits exist.
            let moved_targets: HashSet<AbsoluteAddr> = guarded_banks
                .iter()
                .flat_map(|(_, commits)| commits.iter())
                .filter_map(|inst| match inst {
                    SIRInstruction::Commit(_, dst, ..) => Some(dst.absolute_addr()),
                    _ => None,
                })
                .collect();
            let event_pending = event_pending_slot.expect("planned event has at least one bank");
            let guarded_unit =
                build_guarded_publish_unit(event_pending, &extra_clear_slots, guarded_banks);
            let has_splits = split_commits.contains_key(&event);

            let publish_mut = units
                .updates
                .events
                .get_mut(&event)
                .and_then(|e| e.entry_mut(UpdateEntry::Publish))
                .expect("event has Publish units");
            let mut new_publish = Vec::with_capacity(publish_mut.len() + 1);
            for (unit_idx, mut unit) in std::mem::take(publish_mut).into_iter().enumerate() {
                if let Some(removed) = removed_commits.get(&unit_idx) {
                    let entry = unit.entry_block_id;
                    let block = unit.blocks.get_mut(&entry).expect("entry block");
                    let mut keep = Vec::with_capacity(block.instructions.len());
                    for (inst_idx, inst) in std::mem::take(&mut block.instructions)
                        .into_iter()
                        .enumerate()
                    {
                        if !removed.contains(&inst_idx) {
                            keep.push(inst);
                        }
                    }
                    if keep.is_empty() && !has_splits {
                        continue;
                    }
                    block.instructions = keep;
                }
                new_publish.push(unit);
            }
            new_publish.push(guarded_unit.clone());
            *publish_mut = new_publish;

            if let Some(splits) = split_commits.get_mut(&event) {
                for (unit_idx, slot) in splits.iter_mut().enumerate() {
                    if removed_commits.contains_key(&unit_idx)
                        && let Some(split) = slot.as_mut()
                    {
                        for block in split.nba.blocks.values_mut() {
                            block.instructions.retain(|inst| match inst {
                                SIRInstruction::Commit(src, dst, SIROffset::Static(0), _, tr)
                                    if src.region == WORKING_REGION
                                        && dst.region == STABLE_REGION
                                        && src.absolute_addr() == dst.absolute_addr()
                                        && tr.is_empty() =>
                                {
                                    !moved_targets.contains(&dst.absolute_addr())
                                }
                                _ => true,
                            });
                        }
                    }
                }
                let mut empty_active = SIRBuilder::new();
                empty_active.seal_block(SIRTerminator::Return);
                let (blocks, register_map, _) = empty_active.drain();
                splits.push(Some(SplitCommit {
                    active: ExecutionUnit {
                        entry_block_id: celox_sir::BlockId(0),
                        blocks,
                        register_map,
                    },
                    nba: guarded_unit,
                }));
            }
        }

        if total_banks > 0 {
            tracing::debug!(
                target: "celox::edge_graph",
                banks = total_banks,
                roots = total_roots,
                bytes = total_bytes,
                "bound connected write-enable banks"
            );
        }
        Ok(())
    }
}

fn collect_blocked_comb_wires(
    design: &Design,
    units: &Units,
    initial: &[InstanceValue],
    active_writes: &HashMap<AbsoluteAddr, HashSet<AbsoluteAddr>>,
    comb_blocks: &[LogicPath<AbsoluteAddr>],
    evaluations: &HashMap<AbsoluteAddr, Vec<EdgeEvaluation<AbsoluteAddr, RegionedAbsoluteAddr>>>,
    parallel: &ParallelScheduleOptions,
) -> HashSet<AbsoluteAddr> {
    let mut blocked: HashSet<AbsoluteAddr> = active_writes.values().flatten().copied().collect();
    let tops = design.top_instances();
    for (&instance, module) in &design.instance_modules {
        let module = &design.modules[module];
        let locate = |id| design.bindings.locate(instance, id);
        blocked.extend(module.testbench_variables.iter().copied().map(locate));
        blocked.extend(
            module
                .initial_memory_values
                .iter()
                .chain(&module.declaration_initial_memory_values)
                .filter(|v| match &v.data {
                    InitialStateData::Packed {
                        value,
                        mask,
                        written_mask,
                    } => {
                        let bits = value & written_mask;
                        (&bits & mask) != bits
                    }
                    _ => true,
                })
                .chain(&module.folded_initial_memory_values)
                .map(|v| locate(v.address)),
        );
        for (&var, info) in &module.variables {
            if info.kind.is_port()
                && (tops.contains(&instance)
                    || parallel.unobserved_nets == DeadStorePolicy::PreserveAllPorts)
                || !info.metadata.array_dims.is_empty()
            {
                blocked.insert(locate(var));
            }
        }
    }
    for value in initial {
        if let Some(&instance) = design.expanded.get(&InstancePath(value.path.clone())) {
            blocked.insert(design.bindings.locate(instance, value.variable));
        }
    }
    for path in comb_blocks {
        if let LogicPathTarget::Process { unit, .. } = &path.target {
            for inst in unit.blocks.values().flat_map(|b| &b.instructions) {
                blocked.extend(crate::symbolic::written_objects(inst).copied());
            }
        }
    }
    for batches in evaluations.values() {
        for batch in batches {
            if let EdgeEvaluation::Procedure(unit) = batch {
                for inst in unit.blocks.values().flat_map(|b| &b.instructions) {
                    blocked
                        .extend(crate::symbolic::written_objects(inst).map(|a| a.absolute_addr()));
                }
            }
        }
    }
    for unit in units
        .processes
        .iter()
        .map(|p| &p.kernel)
        .chain(units.functions.iter().map(|f| &f.unit))
    {
        for inst in unit.blocks.values().flat_map(|b| &b.instructions) {
            blocked.extend(crate::symbolic::written_objects(inst).map(|a| a.absolute_addr()));
        }
    }
    for site in &units.timing.nba_sites {
        blocked.insert(site.target);
    }
    for site in &units.timing.host_request_sites {
        blocked.extend(site.results.iter().map(|a| a.id));
    }
    for &(_, copy) in units
        .timing
        .sample_shadows
        .iter()
        .chain(&units.timing.initial_copies)
    {
        blocked.insert(copy);
    }
    blocked
}

fn collect_pure_comb_drivers(
    comb_blocks: &[LogicPath<AbsoluteAddr>],
    arena: &SLTNodeArena<AbsoluteAddr>,
    shapes: &HashMap<AbsoluteAddr, (usize, bool)>,
    blocked: &HashSet<AbsoluteAddr>,
) -> HashMap<AbsoluteAddr, (BitAccess, NodeId)> {
    // Group pure combinational paths by target variable. A multi-bit port
    // binding is often partitioned into disjoint bit-range paths that all
    // slice the exact same underlying expression `E`; coalesce those back to
    // `(BitAccess::new(0, width - 1), E)`.
    let mut by_target: HashMap<AbsoluteAddr, Vec<Option<(BitAccess, NodeId)>>> = HashMap::default();
    for path in comb_blocks {
        let LogicPathTarget::Var(target) = &path.target else {
            continue;
        };
        let entry = by_target.entry(target.id).or_default();
        if blocked.contains(&target.id)
            || !path.previous_sources.is_empty()
            || !path.local_inputs.is_empty()
            || !path.pre_lower_nodes.is_empty()
            || !path.order_before.is_empty()
            || !path.comb_capture_enable_sites.is_empty()
        {
            entry.push(None);
            continue;
        }
        entry.push(Some((target.access, path.expr)));
    }

    let mut drivers = HashMap::default();
    for (target, parts) in by_target {
        let Some(&(width, _)) = shapes.get(&target) else {
            continue;
        };
        if width == 0 || parts.iter().any(Option::is_none) {
            continue;
        }
        if let [Some((access, expr))] = parts.as_slice() {
            if access.lsb == 0 && access.msb + 1 == width && arena.node_width(*expr) == Some(width)
            {
                drivers.insert(target, (*access, *expr));
            }
            continue;
        }
        // Multiple pure slices: check whether every slice extracts its own
        // exact bit range `[access.lsb..=access.msb]` from one common whole-
        // width expression `base`.
        let mut ranges: Vec<BitAccess> = Vec::with_capacity(parts.len());
        let mut common_base: Option<NodeId> = None;
        let mut ok = true;
        for part in parts {
            let (access, expr) = part.unwrap();
            let expr = strip_ident(arena, expr);
            let SLTNode::Slice {
                expr: base,
                access: slice_access,
            } = *arena.get(expr)
            else {
                ok = false;
                break;
            };
            if slice_access != access {
                ok = false;
                break;
            }
            let base = strip_ident(arena, base);
            if common_base.replace(base).is_some_and(|prev| prev != base) {
                ok = false;
                break;
            }
            ranges.push(access);
        }
        if !ok {
            continue;
        }
        let Some(base) = common_base else {
            continue;
        };
        if arena.node_width(base) != Some(width) {
            continue;
        }
        ranges.sort_unstable_by_key(|r| r.lsb);
        let mut covered = 0usize;
        for r in ranges {
            if r.lsb != covered {
                covered = usize::MAX;
                break;
            }
            covered = r.msb + 1;
        }
        if covered == width {
            drivers.insert(target, (BitAccess::new(0, width - 1), base));
        }
    }
    drivers
}

fn collect_whole_copy_aliases(
    comb_drivers: &HashMap<AbsoluteAddr, (BitAccess, NodeId)>,
    arena: &SLTNodeArena<AbsoluteAddr>,
    shapes: &HashMap<AbsoluteAddr, (usize, bool)>,
) -> HashMap<AbsoluteAddr, AbsoluteAddr> {
    let mut aliases = HashMap::default();
    for (&target, &(target_access, expr)) in comb_drivers {
        let width = target_access.msb + 1;
        let expr = strip_ident(arena, expr);
        if let SLTNode::Input {
            variable,
            access,
            index,
            ..
        } = arena.get(expr)
            && index.is_empty()
            && *access == target_access
            && shapes.get(variable).map(|s| s.0) == Some(width)
            && *variable != target
        {
            aliases.insert(target, *variable);
        }
    }
    aliases
}

/// Evaluate which existing arena nodes are guaranteed to equal `0` at startup
/// (when every unblocked two-state signal holds its initial `0`).
fn compute_initial_zero(
    arena: &SLTNodeArena<AbsoluteAddr>,
    blocked: &HashSet<AbsoluteAddr>,
) -> Vec<bool> {
    let mut values: Vec<Option<u64>> = Vec::with_capacity(arena.len());
    for node in arena.iter() {
        let val = (|| match node {
            SLTNode::Input {
                variable, index, ..
            } if index.is_empty() && !blocked.contains(variable) => Some(0),
            SLTNode::Constant(value, mask, width, _)
                if mask.bits() == 0 && value.bits() <= *width as u64 =>
            {
                u64::try_from(value).ok()
            }
            SLTNode::Unary(UnaryOp::Ident | UnaryOp::ToTwoState, arg) => values[arg.0],
            SLTNode::Unary(UnaryOp::Or, arg) => Some(u64::from(values[arg.0]? != 0)),
            SLTNode::Unary(UnaryOp::LogicNot, arg) => Some(u64::from(values[arg.0]? == 0)),
            SLTNode::Unary(UnaryOp::BitNot, arg) => {
                let width = arena.node_width(*arg)?;
                let value = values[arg.0]?;
                (1..=64)
                    .contains(&width)
                    .then(|| !value & (u64::MAX >> (64 - width)))
            }
            SLTNode::Binary(lhs, op, rhs) => {
                let (l, r) = (values[lhs.0]?, values[rhs.0]?);
                match op {
                    BinaryOp::And => Some(l & r),
                    BinaryOp::Or => Some(l | r),
                    BinaryOp::Xor => Some(l ^ r),
                    BinaryOp::LogicAnd => Some(u64::from(l != 0 && r != 0)),
                    BinaryOp::LogicOr => Some(u64::from(l != 0 || r != 0)),
                    BinaryOp::Eq | BinaryOp::EqCase
                        if arena.node_width(*lhs) == arena.node_width(*rhs) =>
                    {
                        Some(u64::from(l == r))
                    }
                    BinaryOp::Ne | BinaryOp::NeCase
                        if arena.node_width(*lhs) == arena.node_width(*rhs) =>
                    {
                        Some(u64::from(l != r))
                    }
                    _ => None,
                }
            }
            SLTNode::Slice { expr, access } => {
                let width = access.msb - access.lsb + 1;
                if width <= 64 && access.msb < 64 {
                    values[expr.0].map(|v| (v >> access.lsb) & (u64::MAX >> (64 - width)))
                } else {
                    None
                }
            }
            SLTNode::Mux {
                cond,
                then_expr,
                else_expr,
            } => {
                let c = values[cond.0]?;
                if c != 0 {
                    values[then_expr.0]
                } else {
                    values[else_expr.0]
                }
            }
            SLTNode::Concat(parts) => {
                if parts.iter().all(|&(part, _)| values[part.0] == Some(0)) {
                    return Some(0);
                }
                let mut total = 0usize;
                let mut acc = 0u64;
                for &(part, width) in parts {
                    total += width;
                    if total > 64 {
                        return None;
                    }
                    let v = values[part.0]?;
                    acc = if width == 64 { v } else { (acc << width) | v };
                }
                Some(acc)
            }
            _ => None,
        })();
        values.push(val);
    }
    values.into_iter().map(|v| v == Some(0)).collect()
}

fn declare_enable_slot(design: &mut Design, var_id: SourceVarId) {
    let variables = &mut design
        .modules
        .get_mut(&design.root_id)
        .expect("top module")
        .variables;
    variables.insert(
        var_id,
        SymbolicVariable {
            path: vec![format!("$nba_enable_{}", var_id.0)],
            kind: crate::VariableKind::Variable,
            signed: false,
            metadata: VariableMetadata {
                width: 1,
                is_4state: false,
                kind: DomainKind::Other,
                type_kind: PortTypeKind::Bit,
                array_dims: Vec::new(),
                value_kind: Default::default(),
            },
            packed_ranges: Vec::new(),
            packed_dims: vec![1],
            unpacked_ranges: Vec::new(),
            source: None,
            module_affiliated: false,
        },
    );
}

fn build_guarded_publish_unit(
    pending_slot: AbsoluteAddr,
    extra_clear_slots: &[AbsoluteAddr],
    banks: Vec<(AbsoluteAddr, Vec<SIRInstruction<RegionedAbsoluteAddr>>)>,
) -> ExecutionUnit<RegionedAbsoluteAddr> {
    let mut b = SIRBuilder::new();
    let use_outer = banks.len() > 1 || banks[0].0 != pending_slot;
    let outer_done = if use_outer {
        let p_addr = RegionedAbsoluteAddr::from_absolute_addr(WORKING_REGION, pending_slot);
        let p_guard = b.alloc_bit(1, false);
        b.emit(SIRInstruction::Load(
            p_guard,
            p_addr,
            SIROffset::Static(0),
            1,
        ));
        let active_body = b.new_block();
        let done = b.new_block();
        b.seal_block(SIRTerminator::Branch {
            cond: p_guard,
            true_block: (active_body, Vec::new()),
            false_block: (done, Vec::new()),
        });
        b.switch_to_block(active_body);
        Some((p_addr, done))
    } else {
        None
    };
    for (slot, commits) in banks {
        let addr = RegionedAbsoluteAddr::from_absolute_addr(WORKING_REGION, slot);
        let guard = b.alloc_bit(1, false);
        b.emit(SIRInstruction::Load(guard, addr, SIROffset::Static(0), 1));
        let write = b.new_block();
        let next = b.new_block();
        b.seal_block(SIRTerminator::Branch {
            cond: guard,
            true_block: (write, Vec::new()),
            false_block: (next, Vec::new()),
        });
        b.switch_to_block(write);
        for commit in commits {
            b.emit(commit);
        }
        let zero = b.alloc_bit(1, false);
        b.emit(SIRInstruction::Imm(zero, SIRValue::new(0u64)));
        b.emit(SIRInstruction::Store(
            addr,
            SIROffset::Static(0),
            1,
            zero,
            Vec::new(),
            Vec::new(),
        ));
        b.seal_block(SIRTerminator::Jump(next, Vec::new()));
        b.switch_to_block(next);
    }
    if let Some((p_addr, done)) = outer_done {
        let p_zero = b.alloc_bit(1, false);
        b.emit(SIRInstruction::Imm(p_zero, SIRValue::new(0u64)));
        b.emit(SIRInstruction::Store(
            p_addr,
            SIROffset::Static(0),
            1,
            p_zero,
            Vec::new(),
            Vec::new(),
        ));
        for &extra in extra_clear_slots {
            if extra != pending_slot {
                b.emit(SIRInstruction::Store(
                    RegionedAbsoluteAddr::from_absolute_addr(WORKING_REGION, extra),
                    SIROffset::Static(0),
                    1,
                    p_zero,
                    Vec::new(),
                    Vec::new(),
                ));
            }
        }
        b.seal_block(SIRTerminator::Jump(done, Vec::new()));
        b.switch_to_block(done);
    }
    b.seal_block(SIRTerminator::Return);
    let (blocks, register_map, _) = b.drain();
    ExecutionUnit {
        entry_block_id: celox_sir::BlockId(0),
        blocks,
        register_map,
    }
}

fn index_simple_publish_commits(
    publish_units: &[ExecutionUnit<RegionedAbsoluteAddr>],
    shapes: &HashMap<AbsoluteAddr, (usize, bool)>,
    excluded: &mut HashSet<AbsoluteAddr>,
) -> HashMap<AbsoluteAddr, (usize, usize)> {
    let mut commits: HashMap<AbsoluteAddr, (usize, usize)> = HashMap::default();
    let mut unknown = false;

    for (unit_idx, unit) in publish_units.iter().enumerate() {
        let straight = unit.blocks.len() == 1
            && unit.blocks.get(&unit.entry_block_id).is_some_and(|b| {
                b.params.is_empty() && matches!(b.terminator, SIRTerminator::Return)
            });
        for block in unit.blocks.values() {
            for (inst_idx, inst) in block.instructions.iter().enumerate() {
                if straight
                    && let SIRInstruction::Commit(src, dst, SIROffset::Static(0), width, triggers) =
                        inst
                    && src.region == WORKING_REGION
                    && dst.region == STABLE_REGION
                    && src.absolute_addr() == dst.absolute_addr()
                    && triggers.is_empty()
                    && shapes.get(&dst.absolute_addr()).map(|s| s.0) == Some(*width)
                {
                    let target = dst.absolute_addr();
                    if commits.insert(target, (unit_idx, inst_idx)).is_some() {
                        excluded.insert(target);
                    }
                    continue;
                }
                for effect in [inst.state_reads(), inst.state_writes()] {
                    if let Some(addrs) = effect.objects() {
                        excluded.extend(addrs.map(|a| a.absolute_addr()));
                    } else {
                        unknown = true;
                    }
                }
            }
        }
    }
    if unknown {
        return HashMap::default();
    }
    commits.retain(|target, _| !excluded.contains(target));
    commits
}

fn resolve_alias(
    mut addr: AbsoluteAddr,
    aliases: &HashMap<AbsoluteAddr, AbsoluteAddr>,
) -> AbsoluteAddr {
    for _ in 0..16 {
        let Some(&next) = aliases.get(&addr) else {
            break;
        };
        addr = next;
    }
    addr
}

fn is_two_state_tautology(arena: &SLTNodeArena<AbsoluteAddr>, node: NodeId) -> bool {
    let node = strip_ident_basic(arena, node);
    if let SLTNode::Binary(l, BinaryOp::Or | BinaryOp::LogicOr, r) = *arena.get(node) {
        let l = strip_ident_basic(arena, l);
        let r = strip_ident_basic(arena, r);
        let is_not_of = |a: NodeId, b: NodeId| {
            arena.node_width(b) == Some(1)
                && matches!(
                    *arena.get(a),
                    SLTNode::Unary(UnaryOp::LogicNot | UnaryOp::BitNot, inner)
                        if strip_ident_basic(arena, inner) == b
                )
        };
        return is_not_of(l, r) || is_not_of(r, l);
    }
    false
}

fn strip_ident_basic(arena: &SLTNodeArena<AbsoluteAddr>, mut node: NodeId) -> NodeId {
    loop {
        match arena.get(node) {
            SLTNode::Unary(UnaryOp::Ident | UnaryOp::ToTwoState, inner) => node = *inner,
            SLTNode::Slice { expr, access }
                if access.lsb == 0 && arena.node_width(*expr) == Some(access.msb + 1) =>
            {
                node = *expr
            }
            _ => return node,
        }
    }
}

/// Strip identity wrappers, full-width slices, and two-state tautology muxes
/// (`Mux(t | !t, selected, ...)` emitted by `integral_conditional` for 4-state
/// Z->X merging, which is always `selected` in two-state simulation).
fn strip_ident(arena: &SLTNodeArena<AbsoluteAddr>, mut node: NodeId) -> NodeId {
    loop {
        node = strip_ident_basic(arena, node);
        if let SLTNode::Mux {
            cond, then_expr, ..
        } = *arena.get(node)
            && is_two_state_tautology(arena, cond)
        {
            node = then_expr;
            continue;
        }
        return node;
    }
}

struct ExtractCtx<'a> {
    arena: &'a mut SLTNodeArena<AbsoluteAddr>,
    intern: &'a mut HashMap<SLTNode<AbsoluteAddr>, NodeId>,
    comb_drivers: &'a HashMap<AbsoluteAddr, (BitAccess, NodeId)>,
    copy_aliases: &'a HashMap<AbsoluteAddr, AbsoluteAddr>,
    blocked: &'a HashSet<AbsoluteAddr>,
    init_zero: &'a [bool],
    cond_cache: HashMap<(NodeId, usize), NodeId>,
}

impl ExtractCtx<'_> {
    fn intern(&mut self, node: SLTNode<AbsoluteAddr>) -> Result<NodeId, String> {
        if let Some(&id) = self.intern.get(&node) {
            return Ok(id);
        }
        let id = self.arena.alloc(node.clone()).map_err(|e| e.to_string())?;
        self.intern.insert(node, id);
        Ok(id)
    }

    fn is_zero_at_startup(&self, node: NodeId) -> bool {
        let node = strip_ident(self.arena, node);
        if let Some(&z) = self.init_zero.get(node.0) {
            return z;
        }
        match self.arena.get(node) {
            SLTNode::Input {
                variable, index, ..
            } => index.is_empty() && !self.blocked.contains(variable),
            SLTNode::Constant(v, m, ..) => v.bits() == 0 && m.bits() == 0,
            SLTNode::Binary(l, BinaryOp::And | BinaryOp::LogicAnd, r) => {
                self.is_zero_at_startup(*l) || self.is_zero_at_startup(*r)
            }
            SLTNode::Binary(l, BinaryOp::Or | BinaryOp::LogicOr, r) => {
                self.is_zero_at_startup(*l) && self.is_zero_at_startup(*r)
            }
            _ => false,
        }
    }

    /// True if every input variable reachable from `node` is unindexed and
    /// outside `blocked` (and not equal to `forbidden`).
    fn expr_inputs_unblocked(&self, node: NodeId, forbidden: &[AbsoluteAddr]) -> bool {
        let mut stack = vec![node];
        let mut seen = HashSet::default();
        while let Some(cur) = stack.pop() {
            if !seen.insert(cur) {
                continue;
            }
            match self.arena.get(cur) {
                SLTNode::Input {
                    variable, index, ..
                } => {
                    if !index.is_empty()
                        || self.blocked.contains(variable)
                        || forbidden.contains(variable)
                    {
                        return false;
                    }
                }
                SLTNode::Constant(..) => {}
                SLTNode::Unary(_, inner) | SLTNode::Slice { expr: inner, .. } => {
                    stack.push(*inner);
                }
                SLTNode::Binary(l, _, r) => {
                    stack.push(*l);
                    stack.push(*r);
                }
                SLTNode::Mux {
                    cond,
                    then_expr,
                    else_expr,
                } => {
                    stack.push(*cond);
                    stack.push(*then_expr);
                    stack.push(*else_expr);
                }
                SLTNode::Concat(parts) => {
                    for &(p, _) in parts {
                        stack.push(p);
                    }
                }
                SLTNode::ForFold { .. }
                | SLTNode::ForFoldGroup { .. }
                | SLTNode::Capture { .. } => return false,
            }
        }
        true
    }

    fn is_self_read(&self, node: NodeId, target: AbsoluteAddr, access: BitAccess) -> bool {
        let node = strip_ident(self.arena, node);
        matches!(
            self.arena.get(node),
            SLTNode::Input {
                variable,
                access: read_access,
                index,
                ..
            } if index.is_empty()
                && *read_access == access
                && (*variable == target || resolve_alias(*variable, self.copy_aliases) == target)
        )
    }

    /// Resolve a direct whole-wire input alias (`wire_b = wire_a`), walking
    /// through unblocked aliases and stopping before any `blocked` target so
    /// sibling instances reading copies of the same parent wire get identical
    /// `NodeId`s.
    fn canonicalize_input_alias(&mut self, node: NodeId) -> Result<NodeId, String> {
        let node = strip_ident(self.arena, node);
        if let SLTNode::Input {
            variable,
            access,
            ref index,
            signed,
        } = *self.arena.get(node)
            && index.is_empty()
            && !self.blocked.contains(&variable)
        {
            let mut cur = variable;
            for _ in 0..16 {
                let Some(&next) = self.copy_aliases.get(&cur) else {
                    break;
                };
                if self.blocked.contains(&next) {
                    break;
                }
                cur = next;
            }
            if cur != variable {
                return self.intern(SLTNode::Input {
                    variable: cur,
                    access,
                    index: Vec::new(),
                    signed,
                });
            }
        }
        Ok(node)
    }

    fn const_u64(&self, node: NodeId) -> Option<u64> {
        let node = strip_ident(self.arena, node);
        match self.arena.get(node) {
            SLTNode::Constant(v, m, ..) if m.bits() == 0 => u64::try_from(v).ok(),
            _ => None,
        }
    }

    fn extract_zero_extended_bit(&self, node: NodeId) -> Option<NodeId> {
        let node = strip_ident(self.arena, node);
        if self.arena.node_width(node) == Some(1) {
            return Some(node);
        }
        if let SLTNode::Concat(parts) = self.arena.get(node)
            && let Some((&(last, last_w), prefix)) = parts.split_last()
            && last_w == 1
            && prefix.iter().all(|&(p, _)| self.const_u64(p) == Some(0))
        {
            return Some(last);
        }
        None
    }

    fn negate_bool(&mut self, node: NodeId) -> Result<NodeId, String> {
        if let SLTNode::Unary(UnaryOp::LogicNot, inner) = *self.arena.get(node)
            && self.arena.node_width(inner) == Some(1)
        {
            Ok(inner)
        } else {
            self.intern(SLTNode::Unary(UnaryOp::LogicNot, node))
        }
    }

    /// Canonicalize a 1-bit enable condition, normalizing zero-extended bit
    /// comparisons (`{31'b0, rst_l} == 0` -> `!rst_l`), following copy aliases,
    /// and peeking up to `MAX_COND_EXPAND_DEPTH` hops through single-driver
    /// 1-bit `And`/`LogicAnd` wrapper wires (such as `rvdffs_fpga`'s
    /// `clken & en`) so shared clock-enable conjuncts get identical `NodeId`s
    /// across instances.
    fn canonicalize_cond(
        &mut self,
        node: NodeId,
        depth: usize,
        visited: &mut Vec<AbsoluteAddr>,
    ) -> Result<NodeId, String> {
        let node = self.canonicalize_input_alias(node)?;
        // `visited` only affects wire expansion when `depth < MAX_COND_EXPAND_DEPTH`,
        // so `(node, depth)` is exact whenever `visited` is empty or expansion
        // is already capped.
        let cacheable = visited.is_empty() || depth >= MAX_COND_EXPAND_DEPTH;
        if cacheable && let Some(&cached) = self.cond_cache.get(&(node, depth)) {
            return Ok(cached);
        }
        let result = match *self.arena.get(node) {
            SLTNode::Input {
                variable,
                access,
                ref index,
                ..
            } if index.is_empty()
                && access.lsb == 0
                && access.msb == 0
                && depth < MAX_COND_EXPAND_DEPTH
                && !visited.contains(&variable) =>
            {
                let mut expanded = None;
                if let Some(&(drv_access, drv_expr)) = self.comb_drivers.get(&variable)
                    && drv_access == access
                {
                    let drv_s = strip_ident(self.arena, drv_expr);
                    match *self.arena.get(drv_s) {
                        // A 1-bit slice of an unblocked vector (e.g. `.en(vec[i])`).
                        SLTNode::Input {
                            variable: src_var,
                            access: src_access,
                            ref index,
                            ..
                        } if index.is_empty()
                            && src_access.msb == src_access.lsb
                            && !self.blocked.contains(&src_var)
                            && !visited.contains(&src_var) =>
                        {
                            expanded = Some(self.canonicalize_input_alias(drv_s)?);
                        }
                        SLTNode::Slice {
                            expr: slice_base,
                            access: slice_access,
                        } if slice_access.msb == slice_access.lsb
                            && self.expr_inputs_unblocked(drv_s, visited) =>
                        {
                            if let SLTNode::Input {
                                variable: src_var,
                                access: base_access,
                                ref index,
                                ..
                            } = *self.arena.get(strip_ident(self.arena, slice_base))
                                && index.is_empty()
                            {
                                let mut cur = src_var;
                                for _ in 0..16 {
                                    let Some(&next) = self.copy_aliases.get(&cur) else {
                                        break;
                                    };
                                    if self.blocked.contains(&next) {
                                        break;
                                    }
                                    cur = next;
                                }
                                let bit = base_access.lsb + slice_access.lsb;
                                expanded = Some(self.intern(SLTNode::Input {
                                    variable: cur,
                                    access: BitAccess::new(bit, bit),
                                    index: Vec::new(),
                                    signed: false,
                                })?);
                            }
                        }
                        SLTNode::Binary(l, op @ (BinaryOp::And | BinaryOp::LogicAnd), r)
                            if self.arena.node_width(l) == Some(1)
                                && self.arena.node_width(r) == Some(1)
                                && self.expr_inputs_unblocked(drv_s, visited)
                                && self.is_zero_at_startup(drv_s) =>
                        {
                            visited.push(variable);
                            let cl = self.canonicalize_cond(l, depth + 1, visited)?;
                            let cr = self.canonicalize_cond(r, depth + 1, visited)?;
                            visited.pop();
                            let (a, b) = if cl.0 <= cr.0 { (cl, cr) } else { (cr, cl) };
                            expanded = Some(self.intern(SLTNode::Binary(a, op, b))?);
                        }
                        _ => {}
                    }
                }
                expanded.unwrap_or(node)
            }
            SLTNode::Binary(
                l,
                op @ (BinaryOp::Eq | BinaryOp::EqCase | BinaryOp::Ne | BinaryOp::NeCase),
                r,
            ) => {
                let is_eq = matches!(op, BinaryOp::Eq | BinaryOp::EqCase);
                let mut folded = None;
                for (c_node, b_node) in [(l, r), (r, l)] {
                    if let (Some(cval @ (0 | 1)), Some(bit)) = (
                        self.const_u64(c_node),
                        self.extract_zero_extended_bit(b_node),
                    ) {
                        let cb = self.canonicalize_cond(bit, depth, visited)?;
                        let invert = (cval == 0) == is_eq;
                        folded = Some(if invert { self.negate_bool(cb)? } else { cb });
                        break;
                    }
                }
                folded.unwrap_or(node)
            }
            SLTNode::Binary(l, op @ (BinaryOp::And | BinaryOp::LogicAnd), r)
                if self.arena.node_width(l) == Some(1) && self.arena.node_width(r) == Some(1) =>
            {
                let cl = self.canonicalize_cond(l, depth, visited)?;
                let cr = self.canonicalize_cond(r, depth, visited)?;
                let (a, b) = if cl.0 <= cr.0 { (cl, cr) } else { (cr, cl) };
                self.intern(SLTNode::Binary(a, op, b))?
            }
            SLTNode::Unary(UnaryOp::LogicNot, inner) => {
                if self.arena.node_width(inner) == Some(1) {
                    let ci = self.canonicalize_cond(inner, depth, visited)?;
                    self.negate_bool(ci)?
                } else {
                    let ci = self.canonicalize_input_alias(inner)?;
                    self.intern(SLTNode::Unary(UnaryOp::LogicNot, ci))?
                }
            }
            SLTNode::Unary(UnaryOp::BitNot, inner) if self.arena.node_width(inner) == Some(1) => {
                let ci = self.canonicalize_cond(inner, depth, visited)?;
                self.negate_bool(ci)?
            }
            _ => node,
        };
        if cacheable {
            self.cond_cache.insert((node, depth), result);
        }
        Ok(result)
    }

    fn make_bool(&mut self, cond: NodeId, positive: bool) -> Result<NodeId, String> {
        let cond = strip_ident(self.arena, cond);
        if positive {
            if self.arena.node_width(cond) == Some(1) {
                let mut visited = Vec::new();
                self.canonicalize_cond(cond, 0, &mut visited)
            } else {
                let zero = self.intern(SLTNode::Constant(
                    Default::default(),
                    Default::default(),
                    self.arena.node_width(cond).unwrap_or(1),
                    false,
                ))?;
                self.intern(SLTNode::Binary(cond, BinaryOp::Ne, zero))
            }
        } else if self.arena.node_width(cond) == Some(1) {
            let mut visited = Vec::new();
            let c = self.canonicalize_cond(cond, 0, &mut visited)?;
            self.negate_bool(c)
        } else {
            let c = self.canonicalize_input_alias(cond)?;
            self.intern(SLTNode::Unary(UnaryOp::LogicNot, c))
        }
    }

    /// Extract `(enable_condition, active_data, expanded_value)` from a scalar
    /// next-state expression whose inactive arm holds `target` unchanged.
    ///
    /// When a leaf is an `Input(wire)` driven by a single pure combinational
    /// feedback mux in `comb_blocks` (such as `rvdffs`'s `dffs.din = en ? din : dout`),
    /// peeks through `wire` if every input of that mux is unblocked and its
    /// startup value agrees with zero-initialized two-state storage.
    fn extract_write_enable(
        &mut self,
        node: NodeId,
        target: AbsoluteAddr,
        access: BitAccess,
        depth: usize,
        visited_wires: &mut Vec<AbsoluteAddr>,
    ) -> Result<Option<(NodeId, NodeId, NodeId)>, String> {
        let node = strip_ident(self.arena, node);

        // Peek through a single-driver pure combinational wrapper wire (e.g.,
        // `rvdffs` -> `rvdff.din`).
        if let SLTNode::Input {
            variable,
            access: read_access,
            ref index,
            ..
        } = *self.arena.get(node)
            && index.is_empty()
            && read_access == access
            && variable != target
            && !visited_wires.contains(&variable)
            && visited_wires.len() < 4
            && let Some(&(drv_access, drv_expr)) = self.comb_drivers.get(&variable)
            && drv_access == access
        {
            visited_wires.push(variable);
            let res = if self.expr_inputs_unblocked(drv_expr, visited_wires)
                && self.is_zero_at_startup(drv_expr)
            {
                self.extract_write_enable(drv_expr, target, access, depth, visited_wires)?
            } else {
                None
            };
            visited_wires.pop();
            return Ok(res);
        }

        // Recognize synchronous-clear masked feedback (`rvdffsc`):
        // `{W{~clear}} & (en ? din : dout)` -> `enabled = clear | en`,
        // `data = clear ? 0 : din`.
        if depth < MAX_NESTING_DEPTH
            && let SLTNode::Binary(lhs, BinaryOp::And, rhs) = *self.arena.get(node)
        {
            let width = access.msb - access.lsb + 1;
            let find_replicated_bit =
                |arena: &SLTNodeArena<AbsoluteAddr>, id: NodeId| -> Option<NodeId> {
                    let s = strip_ident(arena, id);
                    if width == 1 && arena.node_width(s) == Some(1) {
                        return Some(s);
                    }
                    if let SLTNode::Concat(parts) = arena.get(s)
                        && parts.len() == width
                        && let Some(&(bit, 1)) = parts.first()
                        && arena.node_width(bit) == Some(1)
                        && parts.iter().all(|&p| p == (bit, 1))
                    {
                        return Some(bit);
                    }
                    None
                };
            for (mask_side, value_side) in [(lhs, rhs), (rhs, lhs)] {
                let keep_bit = find_replicated_bit(self.arena, mask_side);
                if let Some(keep_bit) = keep_bit
                    && let Some((inner_en, inner_data, _)) = self.extract_write_enable(
                        value_side,
                        target,
                        access,
                        depth + 1,
                        visited_wires,
                    )?
                {
                    let clear = self.make_bool(keep_bit, false)?;
                    let (a, b) = if clear.0 <= inner_en.0 {
                        (clear, inner_en)
                    } else {
                        (inner_en, clear)
                    };
                    let enabled = self.intern(SLTNode::Binary(a, BinaryOp::LogicOr, b))?;
                    let zero = self.intern(SLTNode::Constant(
                        Default::default(),
                        Default::default(),
                        width,
                        false,
                    ))?;
                    let combined_data = self.intern(SLTNode::Mux {
                        cond: clear,
                        then_expr: zero,
                        else_expr: inner_data,
                    })?;
                    let self_input = self.intern(SLTNode::Input {
                        variable: target,
                        access,
                        index: Vec::new(),
                        signed: false,
                    })?;
                    let expanded = self.intern(SLTNode::Mux {
                        cond: enabled,
                        then_expr: combined_data,
                        else_expr: self_input,
                    })?;
                    return Ok(Some((enabled, combined_data, expanded)));
                }
            }
        }

        let SLTNode::Mux {
            cond,
            then_expr,
            else_expr,
        } = *self.arena.get(node)
        else {
            return Ok(None);
        };
        for (inactive, active, positive) in
            [(else_expr, then_expr, true), (then_expr, else_expr, false)]
        {
            if self.is_self_read(inactive, target, access) {
                let enabled = self.make_bool(cond, positive)?;
                let active_canon = self.canonicalize_input_alias(active)?;
                let self_input = self.intern(SLTNode::Input {
                    variable: target,
                    access,
                    index: Vec::new(),
                    signed: false,
                })?;
                let expanded = self.intern(SLTNode::Mux {
                    cond: enabled,
                    then_expr: active_canon,
                    else_expr: self_input,
                })?;
                return Ok(Some((enabled, active_canon, expanded)));
            }
        }
        if depth < MAX_NESTING_DEPTH {
            for (nested, other, positive) in
                [(else_expr, then_expr, true), (then_expr, else_expr, false)]
            {
                if let Some((inner, data, expanded_nested)) =
                    self.extract_write_enable(nested, target, access, depth + 1, visited_wires)?
                {
                    let direct = self.make_bool(cond, positive)?;
                    let (a, b) = if direct.0 <= inner.0 {
                        (direct, inner)
                    } else {
                        (inner, direct)
                    };
                    let enabled = self.intern(SLTNode::Binary(a, BinaryOp::LogicOr, b))?;
                    let other_canon = self.canonicalize_input_alias(other)?;
                    let combined_data = self.intern(SLTNode::Mux {
                        cond: direct,
                        then_expr: other_canon,
                        else_expr: data,
                    })?;
                    let expanded = self.intern(SLTNode::Mux {
                        cond: direct,
                        then_expr: other_canon,
                        else_expr: expanded_nested,
                    })?;
                    return Ok(Some((enabled, combined_data, expanded)));
                }
            }
        }
        Ok(None)
    }
}

fn intern_global(
    arena: &mut SLTNodeArena<AbsoluteAddr>,
    intern: &mut HashMap<SLTNode<AbsoluteAddr>, NodeId>,
    node: SLTNode<AbsoluteAddr>,
) -> Result<NodeId, String> {
    if let Some(&id) = intern.get(&node) {
        return Ok(id);
    }
    let id = arena.alloc(node.clone()).map_err(|e| e.to_string())?;
    intern.insert(node, id);
    Ok(id)
}

fn split_outer_reset(
    arena: &SLTNodeArena<AbsoluteAddr>,
    condition: NodeId,
    bank: &[BankCandidate],
) -> (Option<NodeId>, NodeId) {
    let cond_s = strip_ident(arena, condition);
    let SLTNode::Binary(lhs, BinaryOp::Or | BinaryOp::LogicOr, rhs) = *arena.get(cond_s) else {
        return (None, cond_s);
    };
    for (direct, inner) in [(lhs, rhs), (rhs, lhs)] {
        let direct_s = strip_ident(arena, direct);
        if bank.iter().all(|c| {
            matches!(
                *arena.get(strip_ident(arena, c.data)),
                SLTNode::Mux { cond: mc, .. } if strip_ident(arena, mc) == direct_s
            )
        }) {
            return (Some(direct_s), strip_ident(arena, inner));
        }
    }
    (None, cond_s)
}

fn collect_1bit_conjuncts(
    arena: &SLTNodeArena<AbsoluteAddr>,
    node: NodeId,
    visited: &mut HashSet<NodeId>,
    out: &mut Vec<NodeId>,
) {
    let node = strip_ident(arena, node);
    if !visited.insert(node) {
        return;
    }
    match *arena.get(node) {
        SLTNode::Binary(lhs, BinaryOp::LogicAnd, rhs) => {
            collect_1bit_conjuncts(arena, lhs, visited, out);
            collect_1bit_conjuncts(arena, rhs, visited, out);
        }
        SLTNode::Binary(lhs, BinaryOp::And, rhs)
            if arena.node_width(lhs) == Some(1) && arena.node_width(rhs) == Some(1) =>
        {
            collect_1bit_conjuncts(arena, lhs, visited, out);
            collect_1bit_conjuncts(arena, rhs, visited, out);
        }
        _ => {
            out.push(node);
        }
    }
}

/// Coarsen small/singleton banks whose condition is a conjunction
/// (`clken & local_en`, optionally reset-wrapped `rst | (clken & local_en)`)
/// into a shared `(rst | clken)` bank within the same procedural epoch
/// whenever `clken` covers enough roots or bytes across small banks (and any
/// existing exact `clken` bank).
fn coarsen_small_conjunct_banks(
    by_condition: &mut BTreeMap<(usize, usize), (NodeId, Vec<BankCandidate>)>,
    arena: &mut SLTNodeArena<AbsoluteAddr>,
    intern: &mut HashMap<SLTNode<AbsoluteAddr>, NodeId>,
) -> Result<(), String> {
    struct SmallEntry {
        key: (usize, usize),
        proc_epoch: usize,
        outer_rst: Option<NodeId>,
        conjuncts: Vec<NodeId>,
        roots: usize,
        bytes: usize,
    }

    let mut small: Vec<SmallEntry> = Vec::new();
    let mut existing_exact: HashMap<(usize, Option<NodeId>, NodeId), (usize, usize)> =
        HashMap::default();

    for (&key, (condition, bank)) in by_condition.iter() {
        let proc_epoch = key.0;
        let bytes: usize = bank.iter().map(|c| c.width.div_ceil(8)).sum();
        let (outer_rst, inner_en) = split_outer_reset(arena, *condition, bank);
        let mut visited = HashSet::default();
        let mut conjuncts = Vec::new();
        collect_1bit_conjuncts(arena, inner_en, &mut visited, &mut conjuncts);
        if bank.len() < MIN_BANK_ROOTS && bytes < MIN_BANK_BYTES {
            small.push(SmallEntry {
                key,
                proc_epoch,
                outer_rst,
                conjuncts,
                roots: bank.len(),
                bytes,
            });
        } else if conjuncts.len() == 1 {
            let e = existing_exact
                .entry((proc_epoch, outer_rst, conjuncts[0]))
                .or_default();
            e.0 += bank.len();
            e.1 += bytes;
        }
    }

    while !small.is_empty() {
        // Vote on `(proc_epoch, outer_rst, shared_conjunct)` across all
        // remaining small banks plus any existing big exact bank in the same
        // procedural epoch.
        let mut scores: HashMap<(usize, Option<NodeId>, NodeId), (usize, usize, bool)> =
            HashMap::default();
        for entry in &small {
            for &c in &entry.conjuncts {
                let s = scores
                    .entry((entry.proc_epoch, entry.outer_rst, c))
                    .or_insert_with(|| {
                        let (er, eb) = existing_exact
                            .get(&(entry.proc_epoch, entry.outer_rst, c))
                            .copied()
                            .unwrap_or((0, 0));
                        (er, eb, er > 0)
                    });
                s.0 += entry.roots;
                s.1 += entry.bytes;
                if entry.conjuncts.len() >= 2 {
                    s.2 = true;
                }
            }
        }
        let best = scores
            .into_iter()
            .filter(|&(_, (roots, bytes, has_coarsened))| {
                has_coarsened && (roots >= MIN_BANK_ROOTS || bytes >= MIN_BANK_BYTES)
            })
            .max_by_key(|&((epoch, rst, c), (roots, bytes, _))| {
                (
                    roots,
                    bytes,
                    std::cmp::Reverse(epoch),
                    std::cmp::Reverse(rst.map_or(usize::MAX, |r| r.0)),
                    std::cmp::Reverse(c.0),
                )
            });
        let Some(((proc_epoch, outer_rst, shared_c), _)) = best else {
            break;
        };

        let (matched, rest): (Vec<_>, Vec<_>) = small.into_iter().partition(|e| {
            e.proc_epoch == proc_epoch
                && e.outer_rst == outer_rst
                && e.conjuncts.contains(&shared_c)
        });
        small = rest;

        let coarse_cond = match outer_rst {
            Some(rst) => {
                let (a, b) = if rst.0 <= shared_c.0 {
                    (rst, shared_c)
                } else {
                    (shared_c, rst)
                };
                intern_global(arena, intern, SLTNode::Binary(a, BinaryOp::LogicOr, b))?
            }
            None => {
                if arena.node_width(shared_c) == Some(1) {
                    shared_c
                } else {
                    intern_global(arena, intern, SLTNode::Unary(UnaryOp::Or, shared_c))?
                }
            }
        };

        let mut absorbed = Vec::new();
        for entry in matched {
            let Some((_, bank)) = by_condition.remove(&entry.key) else {
                continue;
            };
            let rem: Vec<NodeId> = entry
                .conjuncts
                .into_iter()
                .filter(|&c| c != shared_c)
                .collect();
            if rem.is_empty() {
                absorbed.extend(bank);
                continue;
            }
            let mut rem_cond = if rem.len() == 1 && arena.node_width(rem[0]) != Some(1) {
                intern_global(arena, intern, SLTNode::Unary(UnaryOp::Or, rem[0]))?
            } else {
                rem[0]
            };
            for &c in &rem[1..] {
                let (a, b) = if rem_cond.0 <= c.0 {
                    (rem_cond, c)
                } else {
                    (c, rem_cond)
                };
                // Multi-bit operands from `&&` (`LogicAnd`) must preserve
                // logical conjunction rather than bitwise `And` (`2'b01 & 2'b10 == 0`).
                let op = if arena.node_width(a) == Some(1) && arena.node_width(b) == Some(1) {
                    BinaryOp::And
                } else {
                    BinaryOp::LogicAnd
                };
                rem_cond = intern_global(arena, intern, SLTNode::Binary(a, op, b))?;
            }
            for mut cand in bank {
                let self_input = intern_global(
                    arena,
                    intern,
                    SLTNode::Input {
                        variable: cand.target,
                        access: BitAccess::new(0, cand.width - 1),
                        index: Vec::new(),
                        signed: false,
                    },
                )?;
                cand.data = match outer_rst {
                    Some(rst) => {
                        let SLTNode::Mux {
                            then_expr: rst_val,
                            else_expr: active_val,
                            ..
                        } = *arena.get(strip_ident(arena, cand.data))
                        else {
                            return Err("outer reset mux shape mismatch".into());
                        };
                        let guarded = intern_global(
                            arena,
                            intern,
                            SLTNode::Mux {
                                cond: rem_cond,
                                then_expr: active_val,
                                else_expr: self_input,
                            },
                        )?;
                        intern_global(
                            arena,
                            intern,
                            SLTNode::Mux {
                                cond: rst,
                                then_expr: rst_val,
                                else_expr: guarded,
                            },
                        )?
                    }
                    None => intern_global(
                        arena,
                        intern,
                        SLTNode::Mux {
                            cond: rem_cond,
                            then_expr: cand.data,
                            else_expr: self_input,
                        },
                    )?,
                };
                absorbed.push(cand);
            }
        }
        let target_entry = by_condition
            .entry((proc_epoch, coarse_cond.0))
            .or_insert_with(|| (coarse_cond, Vec::new()));
        let added_roots = absorbed.len();
        let added_bytes: usize = absorbed.iter().map(|c| c.width.div_ceil(8)).sum();
        target_entry.1.extend(absorbed);
        let e = existing_exact
            .entry((proc_epoch, outer_rst, shared_c))
            .or_default();
        e.0 += added_roots;
        e.1 += added_bytes;
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn var(id: u32) -> AbsoluteAddr {
        AbsoluteAddr {
            instance_id: celox_design::InstanceId(0),
            var_id: SourceVarId(id),
        }
    }

    #[test]
    fn compute_initial_zero_handles_full_64bit_concat_without_overflow() {
        let mut arena = SLTNodeArena::new();
        let reg = arena
            .alloc(SLTNode::Input {
                variable: var(1),
                access: BitAccess::new(0, 63),
                index: Vec::new(),
                signed: false,
            })
            .unwrap();
        let inv = arena.alloc(SLTNode::Unary(UnaryOp::BitNot, reg)).unwrap();
        let concat = arena.alloc(SLTNode::Concat(vec![(inv, 64)])).unwrap();
        let zero = compute_initial_zero(&arena, &HashSet::default());
        assert!(zero[reg.0]);
        assert!(!zero[inv.0]);
        assert!(!zero[concat.0]);
    }

    #[test]
    fn coarsen_small_conjunct_banks_preserves_multibit_logic_and() {
        let mut arena = SLTNodeArena::new();
        let mut intern = HashMap::default();
        let gate = intern_global(
            &mut arena,
            &mut intern,
            SLTNode::Input {
                variable: var(1),
                access: BitAccess::new(0, 0),
                index: Vec::new(),
                signed: false,
            },
        )
        .unwrap();
        let a = intern_global(
            &mut arena,
            &mut intern,
            SLTNode::Input {
                variable: var(2),
                access: BitAccess::new(0, 1),
                index: Vec::new(),
                signed: false,
            },
        )
        .unwrap();
        let b = intern_global(
            &mut arena,
            &mut intern,
            SLTNode::Input {
                variable: var(3),
                access: BitAccess::new(0, 1),
                index: Vec::new(),
                signed: false,
            },
        )
        .unwrap();
        let ab = intern_global(
            &mut arena,
            &mut intern,
            SLTNode::Binary(a, BinaryOp::LogicAnd, b),
        )
        .unwrap();
        let cond0 = intern_global(
            &mut arena,
            &mut intern,
            SLTNode::Binary(gate, BinaryOp::LogicAnd, ab),
        )
        .unwrap();
        let c = intern_global(
            &mut arena,
            &mut intern,
            SLTNode::Input {
                variable: var(4),
                access: BitAccess::new(0, 0),
                index: Vec::new(),
                signed: false,
            },
        )
        .unwrap();
        let cond1 = intern_global(
            &mut arena,
            &mut intern,
            SLTNode::Binary(gate, BinaryOp::LogicAnd, c),
        )
        .unwrap();
        let din = intern_global(
            &mut arena,
            &mut intern,
            SLTNode::Input {
                variable: var(5),
                access: BitAccess::new(0, 31),
                index: Vec::new(),
                signed: false,
            },
        )
        .unwrap();

        let mut by_condition = BTreeMap::new();
        by_condition.insert(
            (0, cond0.0),
            (
                cond0,
                vec![BankCandidate {
                    batch_idx: 0,
                    root_idx: 0,
                    target: var(10),
                    width: 32,
                    data: din,
                    expanded_value: din,
                }],
            ),
        );
        by_condition.insert(
            (0, cond1.0),
            (
                cond1,
                vec![BankCandidate {
                    batch_idx: 0,
                    root_idx: 1,
                    target: var(11),
                    width: 32,
                    data: din,
                    expanded_value: din,
                }],
            ),
        );

        coarsen_small_conjunct_banks(&mut by_condition, &mut arena, &mut intern).unwrap();
        let (_, bank) = by_condition.get(&(0, gate.0)).expect("coarsened into gate");
        let cand0 = bank.iter().find(|c| c.target == var(10)).unwrap();
        let SLTNode::Mux { cond: rem_cond, .. } = *arena.get(cand0.data) else {
            panic!("expected residual mux");
        };
        assert!(
            matches!(
                *arena.get(rem_cond),
                SLTNode::Binary(_, BinaryOp::LogicAnd, _)
            ),
            "multi-bit residual conjuncts must use LogicAnd, got {:?}",
            arena.get(rem_cond)
        );
    }

    #[test]
    fn coarsen_small_conjunct_banks_does_not_merge_across_proc_epochs() {
        let mut arena = SLTNodeArena::new();
        let mut intern = HashMap::default();
        let gate = intern_global(
            &mut arena,
            &mut intern,
            SLTNode::Input {
                variable: var(1),
                access: BitAccess::new(0, 0),
                index: Vec::new(),
                signed: false,
            },
        )
        .unwrap();
        let en0 = intern_global(
            &mut arena,
            &mut intern,
            SLTNode::Input {
                variable: var(2),
                access: BitAccess::new(0, 0),
                index: Vec::new(),
                signed: false,
            },
        )
        .unwrap();
        let cond0 = intern_global(
            &mut arena,
            &mut intern,
            SLTNode::Binary(gate, BinaryOp::And, en0),
        )
        .unwrap();
        let din = intern_global(
            &mut arena,
            &mut intern,
            SLTNode::Input {
                variable: var(5),
                access: BitAccess::new(0, 31),
                index: Vec::new(),
                signed: false,
            },
        )
        .unwrap();

        let mut by_condition = BTreeMap::new();
        by_condition.insert(
            (0, cond0.0),
            (
                cond0,
                vec![BankCandidate {
                    batch_idx: 0,
                    root_idx: 0,
                    target: var(10),
                    width: 32,
                    data: din,
                    expanded_value: din,
                }],
            ),
        );
        by_condition.insert(
            (1, cond0.0),
            (
                cond0,
                vec![BankCandidate {
                    batch_idx: 2,
                    root_idx: 0,
                    target: var(11),
                    width: 32,
                    data: din,
                    expanded_value: din,
                }],
            ),
        );

        coarsen_small_conjunct_banks(&mut by_condition, &mut arena, &mut intern).unwrap();
        // Neither epoch alone meets MIN_BANK_BYTES (4 < 8), so they must stay separate.
        assert_eq!(by_condition.len(), 2);
        assert!(by_condition.contains_key(&(0, cond0.0)));
        assert!(by_condition.contains_key(&(1, cond0.0)));
    }

    #[test]
    fn shared_conjunction_dag_canonicalization_and_collection_are_linear() {
        let mut arena = SLTNodeArena::new();
        let mut intern = HashMap::default();
        let leaf = intern_global(
            &mut arena,
            &mut intern,
            SLTNode::Input {
                variable: var(1),
                access: BitAccess::new(0, 0),
                index: Vec::new(),
                signed: false,
            },
        )
        .unwrap();
        let mut node = leaf;
        for _ in 0..35 {
            node = intern_global(
                &mut arena,
                &mut intern,
                SLTNode::Binary(node, BinaryOp::LogicAnd, node),
            )
            .unwrap();
        }
        let comb_drivers = HashMap::default();
        let copy_aliases = HashMap::default();
        let blocked = HashSet::default();
        let init_zero = vec![true; arena.len()];
        let mut ctx = ExtractCtx {
            arena: &mut arena,
            intern: &mut intern,
            comb_drivers: &comb_drivers,
            copy_aliases: &copy_aliases,
            blocked: &blocked,
            init_zero: &init_zero,
            cond_cache: HashMap::default(),
        };
        let mut visited_wires = Vec::new();
        let canon = ctx.canonicalize_cond(node, 0, &mut visited_wires).unwrap();
        let mut visited = HashSet::default();
        let mut conjuncts = Vec::new();
        collect_1bit_conjuncts(&arena, canon, &mut visited, &mut conjuncts);
        assert_eq!(conjuncts, vec![leaf]);
    }

    #[test]
    fn extract_write_enable_recognizes_synchronous_clear_masked_feedback() {
        let mut arena = SLTNodeArena::new();
        let mut intern = HashMap::default();
        let access = BitAccess::new(0, 7);
        let clear = intern_global(
            &mut arena,
            &mut intern,
            SLTNode::Input {
                variable: var(1),
                access: BitAccess::new(0, 0),
                index: Vec::new(),
                signed: false,
            },
        )
        .unwrap();
        let en = intern_global(
            &mut arena,
            &mut intern,
            SLTNode::Input {
                variable: var(2),
                access: BitAccess::new(0, 0),
                index: Vec::new(),
                signed: false,
            },
        )
        .unwrap();
        let din = intern_global(
            &mut arena,
            &mut intern,
            SLTNode::Input {
                variable: var(3),
                access,
                index: Vec::new(),
                signed: false,
            },
        )
        .unwrap();
        let dout = intern_global(
            &mut arena,
            &mut intern,
            SLTNode::Input {
                variable: var(4),
                access,
                index: Vec::new(),
                signed: false,
            },
        )
        .unwrap();
        let not_clear = intern_global(
            &mut arena,
            &mut intern,
            SLTNode::Unary(UnaryOp::BitNot, clear),
        )
        .unwrap();
        let mask = intern_global(
            &mut arena,
            &mut intern,
            SLTNode::Concat(vec![(not_clear, 1); 8]),
        )
        .unwrap();
        let inner = intern_global(
            &mut arena,
            &mut intern,
            SLTNode::Mux {
                cond: en,
                then_expr: din,
                else_expr: dout,
            },
        )
        .unwrap();
        let expr = intern_global(
            &mut arena,
            &mut intern,
            SLTNode::Binary(mask, BinaryOp::And, inner),
        )
        .unwrap();
        let comb_drivers = HashMap::default();
        let copy_aliases = HashMap::default();
        let blocked = HashSet::default();
        let init_zero = vec![true; arena.len()];
        let mut ctx = ExtractCtx {
            arena: &mut arena,
            intern: &mut intern,
            comb_drivers: &comb_drivers,
            copy_aliases: &copy_aliases,
            blocked: &blocked,
            init_zero: &init_zero,
            cond_cache: HashMap::default(),
        };
        let mut visited_wires = Vec::new();
        let (cond, data, _) = ctx
            .extract_write_enable(expr, var(4), access, 0, &mut visited_wires)
            .unwrap()
            .expect("rvdffsc pattern must extract write enable");
        // Condition must be `clear || en`.
        assert!(matches!(
            *arena.get(cond),
            SLTNode::Binary(a, BinaryOp::LogicOr, b) if (a == clear && b == en) || (a == en && b == clear)
        ));
        // Data must select 0 on clear, else din.
        assert!(matches!(
            *arena.get(data),
            SLTNode::Mux { cond: c, else_expr, .. } if c == clear && else_expr == din
        ));
    }
}
