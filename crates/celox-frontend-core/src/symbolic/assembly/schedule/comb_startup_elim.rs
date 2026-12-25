//! Eliminate provably redundant four-state `always @*` (`comb_fired`) startup gates.
//!
//! In four-state mode, a pure symbolic `always @*` is lowered with a sticky 1-bit
//! `comb_fired` latch and `Mux(comb_fired, expr, default)` output paths so that it
//! obeys IEEE 1800-2023 9.2.2.2 (wait for its first input event at time 0 rather
//! than executing eagerly like `always_comb`).
//!
//! At global design assembly time, when all port connections, declaration values,
//! and continuous drivers are visible, a symbolic `always @*` gate is provably
//! redundant under either of two exact conditions:
//!
//! 1. **Guaranteed time-0 wakeup**: at least one sensitivity input (after resolving
//!    transparent copies) is driven by a non-transparent continuous assignment that
//!    is guaranteed to differ from the input's declaration-time state at time 0
//!    (for example, a 4-state `wire` starting at `Z` driven by a Z-normalizing
//!    expression or non-Z constant). Because the driver and the gate execute in the
//!    same time-0 settle in topological order, `comb_fired` is guaranteed to flip
//!    to `1` on the very first settle before any output is observed.
//! 2. **Default-preserving at declaration state**: evaluating every output's `expr`
//!    under the exact declaration-time 4-state values of its sensitivity inputs
//!    produces the exact `(value, mask)` of `default`. Then whenever no input has
//!    changed from declaration state, `expr == default`; and once any input changes,
//!    `comb_fired == 1` so both gated and ungated forms evaluate `expr`.

use super::comb::startup_source;
use super::*;
use celox_design::{BinaryOp, BitAccess, InitialStateData, UnaryOp, VarAtomBase};
use celox_slt::{LogicPath, LogicPathTarget, NodeId, SLTNode, SLTNodeArena};
use num_bigint::BigUint;

#[inline]
fn is_zero(v: &BigUint) -> bool {
    v.bits() == 0
}

#[inline]
fn zero() -> BigUint {
    BigUint::default()
}

#[inline]
fn one() -> BigUint {
    BigUint::from(1u8)
}

#[inline]
fn to_usize(v: &BigUint) -> Option<usize> {
    let digits = v.to_u64_digits();
    match digits.as_slice() {
        [] => Some(0),
        [d] => usize::try_from(*d).ok(),
        _ => None,
    }
}

pub(super) fn eliminate_time_zero_wildcard_gates(
    design: &Design,
    logic: &mut StateGraph,
    units: &Units,
    variables: &HashMap<AbsoluteAddr, (usize, bool)>,
    four_state: bool,
) {
    if !four_state {
        return;
    }

    let decl_map = collect_declaration_initials(design);
    let (runtime_init_written, has_opaque_runtime_init) =
        collect_runtime_initializer_written(units);
    if has_opaque_runtime_init {
        return;
    }
    let ordinary_init_written = collect_ordinary_initial_written(design, units);
    let top_ports = collect_top_ports(design);
    let externally_referenced = collect_external_references(logic, units);

    // Map each candidate `comb_fired` latch address to its gate path index and
    // the output Var path indices that read it.
    let mut gate_by_fired: HashMap<AbsoluteAddr, usize> = HashMap::default();
    let mut gate_indices = Vec::new();
    for (idx, path) in logic.comb_blocks.iter().enumerate() {
        let LogicPathTarget::Process {
            startup: Some(startup),
            target,
            after_initials: false,
            sensitivity_counters,
            written_excluded_inputs,
            ..
        } = &path.target
        else {
            continue;
        };
        if !sensitivity_counters.is_empty()
            || !written_excluded_inputs.is_empty()
            || !startup.counters.is_empty()
            || target.access != BitAccess::new(0, 0)
            || externally_referenced.contains(&target.id)
        {
            continue;
        }
        // Only one gate path may drive a given `comb_fired` latch.
        if gate_by_fired.insert(target.id, idx).is_some() {
            gate_by_fired.remove(&target.id);
            continue;
        }
        gate_indices.push((target.id, idx));
    }
    if gate_by_fired.is_empty() {
        return;
    }

    // Collect output paths gated by each candidate `comb_fired` and verify no
    // unexpected uses of `comb_fired` exist anywhere in `comb_blocks`.
    struct GatedOutput {
        path_idx: usize,
        inner_expr: NodeId,
        default_val: BigUint,
        default_mask: BigUint,
        width: usize,
    }
    let mut outputs_by_fired: HashMap<AbsoluteAddr, Vec<GatedOutput>> = HashMap::default();
    let mut disqualified: HashSet<AbsoluteAddr> = HashSet::default();

    for (idx, path) in logic.comb_blocks.iter().enumerate() {
        if let LogicPathTarget::Process { target, .. } = &path.target
            && gate_by_fired.get(&target.id) == Some(&idx)
        {
            continue;
        }
        let mut referenced_fired = Vec::new();
        for atom in path
            .sources
            .iter()
            .chain(&path.previous_sources)
            .chain(&path.address_sources)
        {
            if gate_by_fired.contains_key(&atom.id) {
                referenced_fired.push(atom.id);
            }
        }
        if referenced_fired.is_empty() {
            continue;
        }
        let LogicPathTarget::Var(target) = &path.target else {
            disqualified.extend(referenced_fired);
            continue;
        };
        if referenced_fired.len() != 1
            || !path.previous_sources.is_empty()
            || !path.local_inputs.is_empty()
            || !path.pre_lower_nodes.is_empty()
        {
            disqualified.extend(referenced_fired);
            continue;
        }
        let fired = referenced_fired[0];
        let Some((inner_expr, def_val, def_mask, width)) =
            match_fired_mux(&logic.global_arena, path.expr, fired)
        else {
            disqualified.insert(fired);
            continue;
        };
        if width != target.access.msb - target.access.lsb + 1
            || node_reads_var(&logic.global_arena, inner_expr, fired)
        {
            disqualified.insert(fired);
            continue;
        }
        outputs_by_fired
            .entry(fired)
            .or_default()
            .push(GatedOutput {
                path_idx: idx,
                inner_expr,
                default_val: def_val,
                default_mask: def_mask,
                width,
            });
    }

    // Track per-variable bit intervals that have multiple overlapping continuous
    // drivers or procedural comb writers so Rule 2 skips them.
    let mut driver_ranges: HashMap<AbsoluteAddr, Vec<BitAccess>> = HashMap::default();
    let mut overlapping_vars: HashSet<AbsoluteAddr> = HashSet::default();
    for path in &logic.comb_blocks {
        match &path.target {
            LogicPathTarget::Var(target) => {
                let entry = driver_ranges.entry(target.id).or_default();
                if entry.iter().any(|r| r.overlaps(&target.access)) {
                    overlapping_vars.insert(target.id);
                }
                entry.push(target.access);
            }
            LogicPathTarget::Process { unit, .. } => {
                for block in unit.blocks.values() {
                    for inst in &block.instructions {
                        if matches!(
                            inst,
                            SIRInstruction::Store(..) | SIRInstruction::Call { .. }
                        ) {
                            overlapping_vars
                                .extend(super::super::super::written_objects(inst).copied());
                        }
                    }
                }
            }
            _ => {}
        }
    }

    let copies = transparent_copies(&logic.comb_blocks);
    let mut resolved_inputs_by_fired: HashMap<AbsoluteAddr, Vec<VarAtomBase<AbsoluteAddr>>> =
        HashMap::default();
    for &(fired, gate_idx) in &gate_indices {
        if disqualified.contains(&fired) || !outputs_by_fired.contains_key(&fired) {
            continue;
        }
        let LogicPathTarget::Process {
            startup: Some(startup),
            ..
        } = &logic.comb_blocks[gate_idx].target
        else {
            continue;
        };
        let resolved: Vec<_> = startup
            .inputs
            .iter()
            .map(|&(source, _)| {
                startup_source(source, &copies, &logic.global_arena, variables, four_state)
            })
            .collect();
        resolved_inputs_by_fired.insert(fired, resolved);
    }

    // Rule 2 seed: bits guaranteed to be non-Z and/or differ from their
    // declaration-time state during the very first time-0 settle.
    let gated_path_set: HashSet<usize> = outputs_by_fired
        .values()
        .flatten()
        .map(|o| o.path_idx)
        .collect();
    let mut guaranteed_non_z_vars: HashMap<AbsoluteAddr, BigUint> = HashMap::default();
    let mut guaranteed_changed: HashMap<AbsoluteAddr, BigUint> = HashMap::default();
    let mut const_cache: HashMap<NodeId, Option<(BigUint, BigUint)>> = HashMap::default();

    let is_eligible_driver = |path: &LogicPath<AbsoluteAddr>| -> Option<VarAtomBase<AbsoluteAddr>> {
        let LogicPathTarget::Var(target) = path.target else {
            return None;
        };
        if !path.local_inputs.is_empty()
            || !path.pre_lower_nodes.is_empty()
            || !path.previous_sources.is_empty()
            || overlapping_vars.contains(&target.id)
            || top_ports.contains(&target.id)
            || runtime_init_written.contains(&target.id)
            || ordinary_init_written.contains(&target.id)
        {
            return None;
        }
        let &(var_width, _) = variables.get(&target.id)?;
        if var_width == 0 || target.access.msb >= var_width {
            return None;
        }
        Some(target)
    };

    let record_driver = |path: &LogicPath<AbsoluteAddr>,
                         expr: NodeId,
                         arena: &SLTNodeArena<AbsoluteAddr>,
                         guaranteed_non_z_vars: &mut HashMap<AbsoluteAddr, BigUint>,
                         guaranteed_changed: &mut HashMap<AbsoluteAddr, BigUint>,
                         non_z_cache: &mut HashMap<NodeId, BigUint>,
                         const_cache: &mut HashMap<NodeId, Option<(BigUint, BigUint)>>|
     -> bool {
        let Some(target) = is_eligible_driver(path) else {
            return false;
        };
        let &(_, is_4state) = &variables[&target.id];
        let width = target.access.msb - target.access.lsb + 1;
        let full = mask_bits(width);
        let mut progress = false;

        let non_z = if is_4state {
            guaranteed_non_z_mask(expr, arena, variables, guaranteed_non_z_vars, non_z_cache)
                & &full
        } else {
            full.clone()
        };
        if !is_zero(&non_z) {
            let shifted_nz = &non_z << target.access.lsb;
            let entry = guaranteed_non_z_vars.entry(target.id).or_default();
            let before = entry.clone();
            *entry |= shifted_nz;
            if *entry != before {
                progress = true;
            }
        }

        // Direct equal-type transparent copies inherit their upstream
        // declaration state before wildcard processes arm; they do not
        // themselves generate a time-0 wakeup event.
        if is_direct_transparent_copy(path, expr, arena, variables, four_state) {
            return progress;
        }

        let Some((decl_v, decl_m)) = decl_slice(target, &decl_map, variables, four_state) else {
            return progress;
        };
        let mut changed = zero();
        // Sub-rule 2A: Z -> non-Z transition on 4-state nets.
        if is_4state {
            let z_decl = (&full ^ &decl_v) & &decl_m & &full;
            if !is_zero(&z_decl) {
                changed |= z_decl & non_z;
            }
        }
        // Sub-rule 2B: exact constant != declaration state.
        if let Some((cv, cm)) = eval_const_4state(expr, arena, const_cache) {
            let (cv, cm) = if is_4state {
                (cv & &full, cm & &full)
            } else {
                ((&cv & (&full ^ &cm)) & &full, zero())
            };
            changed |= ((cv ^ decl_v) | (cm ^ decl_m)) & &full;
        }
        if !is_zero(&changed) {
            let shifted = changed << target.access.lsb;
            let entry = guaranteed_changed.entry(target.id).or_default();
            let before = entry.clone();
            *entry |= shifted;
            if *entry != before {
                progress = true;
            }
        }
        progress
    };

    let mut active_drivers: Vec<(usize, NodeId)> = logic
        .comb_blocks
        .iter()
        .enumerate()
        .filter(|(idx, path)| !gated_path_set.contains(idx) && is_eligible_driver(path).is_some())
        .map(|(idx, path)| (idx, path.expr))
        .collect();

    // Fixed-point elimination:
    // - Propagate guaranteed non-Z & guaranteed time-0 changed bits through
    //   continuous/combinational drivers.
    // - Rule 2: any resolved sensitivity input has a guaranteed-changed bit at t=0.
    // - Rule 1: every output evaluates to its exact default at declaration state.
    let mut eliminated_by_wakeup: HashSet<AbsoluteAddr> = HashSet::default();
    let mut eliminated_by_default: HashSet<AbsoluteAddr> = HashSet::default();
    let mut decl_eval_cache: HashMap<NodeId, Option<(BigUint, BigUint)>> = HashMap::default();
    let mut non_z_cache: HashMap<NodeId, BigUint> = HashMap::default();

    for _round in 0..16 {
        let mut progress = false;
        non_z_cache.clear();
        for &(path_idx, expr) in &active_drivers {
            if record_driver(
                &logic.comb_blocks[path_idx],
                expr,
                &logic.global_arena,
                &mut guaranteed_non_z_vars,
                &mut guaranteed_changed,
                &mut non_z_cache,
                &mut const_cache,
            ) {
                progress = true;
            }
        }
        for &(fired, _) in &gate_indices {
            if eliminated_by_wakeup.contains(&fired) || eliminated_by_default.contains(&fired) {
                continue;
            }
            let Some(resolved_inputs) = resolved_inputs_by_fired.get(&fired) else {
                continue;
            };
            let wakes_at_t0 = resolved_inputs.iter().any(|atom| {
                let Some(bits) = guaranteed_changed.get(&atom.id) else {
                    return false;
                };
                let width = atom.access.msb - atom.access.lsb + 1;
                !is_zero(&((bits >> atom.access.lsb) & mask_bits(width)))
            });
            if wakes_at_t0 {
                eliminated_by_wakeup.insert(fired);
                progress = true;
                // Newly unwrapped outputs may themselves be guaranteed non-Z or
                // guaranteed to change from their declaration state, waking
                // downstream `always @*` blocks at time 0.
                if let Some(outputs) = outputs_by_fired.get(&fired) {
                    for out in outputs {
                        if is_eligible_driver(&logic.comb_blocks[out.path_idx]).is_some() {
                            active_drivers.push((out.path_idx, out.inner_expr));
                        }
                    }
                }
            }
        }
        if !progress {
            break;
        }
    }

    // Rule 1 pass on any remaining gates: check if every output's `inner_expr`
    // evaluates to exact `(default_val, default_mask)` at declaration state.
    for &(fired, _) in &gate_indices {
        if eliminated_by_wakeup.contains(&fired) || eliminated_by_default.contains(&fired) {
            continue;
        }
        let Some(resolved_inputs) = resolved_inputs_by_fired.get(&fired) else {
            continue;
        };
        let Some(outputs) = outputs_by_fired.get(&fired) else {
            continue;
        };
        // Defensive check: verify every source read by every output is covered
        // by this gate's resolved startup inputs.
        let covered = |atom: &VarAtomBase<AbsoluteAddr>| {
            let resolved =
                startup_source(*atom, &copies, &logic.global_arena, variables, four_state);
            resolved_inputs.iter().any(|r| {
                r.id == resolved.id
                    && r.access.lsb <= resolved.access.lsb
                    && resolved.access.msb <= r.access.msb
            })
        };
        let all_default = outputs.iter().all(|out| {
            let path = &logic.comb_blocks[out.path_idx];
            if !path.sources.iter().filter(|a| a.id != fired).all(covered)
                || !path.address_sources.iter().all(covered)
            {
                return false;
            }
            let Some((val, mask)) = eval_at_decl_state(
                out.inner_expr,
                &logic.global_arena,
                &copies,
                &decl_map,
                &runtime_init_written,
                variables,
                four_state,
                &mut decl_eval_cache,
            ) else {
                return false;
            };
            let full = mask_bits(out.width);
            (val & &full) == out.default_val && (mask & &full) == out.default_mask
        });
        if all_default {
            eliminated_by_default.insert(fired);
        }
    }

    let total_gates = resolved_inputs_by_fired.len();
    let eliminated: HashSet<AbsoluteAddr> = eliminated_by_wakeup
        .iter()
        .chain(&eliminated_by_default)
        .copied()
        .collect();
    tracing::debug!(
        "[flatten] wildcard_startup_elim: {} gates total, {} eliminated ({} wakeup_t0, {} default_preserving), {} kept",
        total_gates,
        eliminated.len(),
        eliminated_by_wakeup.len(),
        eliminated_by_default.len(),
        total_gates.saturating_sub(eliminated.len()),
    );
    if eliminated.is_empty() {
        return;
    }

    // Unwrap outputs and drop eliminated gate paths.
    let mut drop_gate_indices: HashSet<usize> = HashSet::default();
    for &fired in &eliminated {
        if let Some(&gate_idx) = gate_by_fired.get(&fired) {
            drop_gate_indices.insert(gate_idx);
        }
        if let Some(outputs) = outputs_by_fired.get(&fired) {
            for out in outputs {
                let path = &mut logic.comb_blocks[out.path_idx];
                path.expr = out.inner_expr;
                path.sources.retain(|a| a.id != fired);
            }
        }
    }
    let mut index = 0usize;
    logic.comb_blocks.retain(|_| {
        let keep = !drop_gate_indices.contains(&index);
        index += 1;
        keep
    });
}

fn match_fired_mux(
    arena: &SLTNodeArena<AbsoluteAddr>,
    expr: NodeId,
    fired: AbsoluteAddr,
) -> Option<(NodeId, BigUint, BigUint, usize)> {
    let SLTNode::Mux {
        cond,
        then_expr,
        else_expr,
    } = *arena.get(expr)
    else {
        return None;
    };
    let cond = match *arena.get(cond) {
        SLTNode::Unary(UnaryOp::ToTwoState | UnaryOp::Ident, inner) => inner,
        _ => cond,
    };
    let SLTNode::Input {
        variable,
        access,
        index,
        ..
    } = arena.get(cond)
    else {
        return None;
    };
    if *variable != fired || *access != BitAccess::new(0, 0) || !index.is_empty() {
        return None;
    }
    let SLTNode::Constant(val, mask, width, _) = arena.get(else_expr) else {
        return None;
    };
    let full = mask_bits(*width);
    Some((then_expr, val & &full, mask & &full, *width))
}

fn node_reads_var(arena: &SLTNodeArena<AbsoluteAddr>, root: NodeId, target: AbsoluteAddr) -> bool {
    let mut stack = vec![root];
    let mut seen = HashSet::default();
    while let Some(node) = stack.pop() {
        if !seen.insert(node) {
            continue;
        }
        match arena.get(node) {
            SLTNode::Input {
                variable, index, ..
            } => {
                if *variable == target {
                    return true;
                }
                for dim in index {
                    stack.push(dim.node);
                }
            }
            SLTNode::Unary(_, inner) | SLTNode::Slice { expr: inner, .. } => stack.push(*inner),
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
            SLTNode::Constant(..) => {}
            // Conservatively assume any loop/fold might read it.
            _ => return true,
        }
    }
    false
}

fn collect_declaration_initials<'a>(
    design: &'a Design,
) -> HashMap<AbsoluteAddr, Vec<&'a InitialStateData>> {
    let mut initial_instances = design.instance_modules.iter().collect::<Vec<_>>();
    initial_instances.sort_unstable_by_key(|(instance, module)| {
        (!design.package_instances.contains_key(*module), instance.0)
    });
    let mut by_address: HashMap<AbsoluteAddr, Vec<&'a InitialStateData>> = HashMap::default();
    for &(&instance_id, module_id) in &initial_instances {
        for init in &design.modules[module_id].declaration_initial_memory_values {
            let local = AbsoluteAddr {
                instance_id,
                var_id: init.address,
            };
            if design.bindings.is_bound(&local) {
                continue;
            }
            let addr = design.bindings.locate(instance_id, init.address);
            by_address.entry(addr).or_default().push(&init.data);
        }
    }
    by_address
}

fn is_direct_transparent_copy(
    path: &LogicPath<AbsoluteAddr>,
    expr: NodeId,
    arena: &SLTNodeArena<AbsoluteAddr>,
    variables: &HashMap<AbsoluteAddr, (usize, bool)>,
    four_state: bool,
) -> bool {
    if !path.transparent_copy {
        return false;
    }
    let LogicPathTarget::Var(target) = path.target else {
        return false;
    };
    let SLTNode::Input {
        variable,
        access,
        index,
        ..
    } = arena.get(expr)
    else {
        return false;
    };
    index.is_empty()
        && access.msb - access.lsb == target.access.msb - target.access.lsb
        && (!four_state
            || variables.get(variable).map(|v| v.1) == variables.get(&target.id).map(|v| v.1))
}

fn collect_ordinary_initial_written(design: &Design, units: &Units) -> HashSet<AbsoluteAddr> {
    let mut written = HashSet::default();
    for (&instance_id, module_id) in &design.instance_modules {
        for init in &design.modules[module_id].folded_initial_memory_values {
            written.insert(design.bindings.locate(instance_id, init.address));
        }
    }
    for process in &units.processes {
        if process.slots.kind == celox_design::ProcessKind::Initializer {
            continue;
        }
        for block in process.kernel.blocks.values() {
            for inst in &block.instructions {
                if matches!(
                    inst,
                    SIRInstruction::Store(..) | SIRInstruction::Call { .. }
                ) {
                    written.extend(
                        super::super::super::written_objects(inst).map(|a| a.absolute_addr()),
                    );
                }
            }
        }
    }
    written
}

fn collect_runtime_initializer_written(units: &Units) -> (HashSet<AbsoluteAddr>, bool) {
    let mut written = HashSet::default();
    for process in &units.processes {
        if process.slots.kind != celox_design::ProcessKind::Initializer {
            continue;
        }
        for block in process.kernel.blocks.values() {
            for inst in &block.instructions {
                if matches!(inst, SIRInstruction::Call { .. }) {
                    return (written, true);
                }
                if matches!(inst, SIRInstruction::Store(..)) {
                    written.extend(
                        super::super::super::written_objects(inst).map(|a| a.absolute_addr()),
                    );
                }
            }
        }
    }
    (written, false)
}

fn collect_top_ports(design: &Design) -> HashSet<AbsoluteAddr> {
    let mut ports = HashSet::default();
    for inst_id in design.top_instances() {
        let mod_id = design.instance_modules[&inst_id];
        for (&var_id, info) in &design.modules[&mod_id].variables {
            if info.kind.is_port() {
                ports.insert(design.bindings.locate(inst_id, var_id));
            }
        }
    }
    ports
}

fn collect_external_references(logic: &StateGraph, units: &Units) -> HashSet<AbsoluteAddr> {
    let mut refs = HashSet::default();
    let mut scan_unit = |unit: &ExecutionUnit<RegionedAbsoluteAddr>| {
        for block in unit.blocks.values() {
            for inst in &block.instructions {
                if let Some(read) = inst.memory_read() {
                    refs.insert(read.addr.absolute_addr());
                }
                if let Some(write) = inst.memory_write() {
                    refs.insert(write.addr.absolute_addr());
                }
                if let Some(addrs) = inst.opaque_written_objects() {
                    refs.extend(addrs.map(|a| a.absolute_addr()));
                }
            }
        }
    };
    for unit in units.updates.units() {
        scan_unit(unit);
    }
    for process in &units.processes {
        scan_unit(&process.kernel);
    }
    for function in &units.functions {
        scan_unit(&function.unit);
    }
    for obs in &logic.comb_observers {
        refs.extend(obs.sensitivity.iter().map(|a| a.id));
        refs.extend(obs.observed_inputs.iter().map(|a| a.id));
        refs.extend(obs.position_inputs.iter().map(|a| a.id));
        refs.extend(obs.preceding_writes.iter().map(|a| a.id));
        refs.extend(obs.written_before.iter().map(|a| a.id));
        refs.extend(obs.written_inputs.iter().copied());
    }
    refs
}

fn decl_slice(
    atom: VarAtomBase<AbsoluteAddr>,
    decl_map: &HashMap<AbsoluteAddr, Vec<&InitialStateData>>,
    variables: &HashMap<AbsoluteAddr, (usize, bool)>,
    four_state: bool,
) -> Option<(BigUint, BigUint)> {
    let width = atom.access.msb - atom.access.lsb + 1;
    let all = mask_bits(width);
    let source_four_state = four_state && variables.get(&atom.id)?.1;
    let mut value = zero();
    let mut mask = zero();
    for data in decl_map.get(&atom.id).into_iter().flatten() {
        match data {
            InitialStateData::Packed {
                value: incoming_value,
                mask: incoming_mask,
                written_mask,
            } => {
                let written = (written_mask >> atom.access.lsb) & &all;
                let mut iv = (incoming_value >> atom.access.lsb) & &written;
                let mut im = (incoming_mask >> atom.access.lsb) & &written;
                if !source_four_state {
                    iv &= &all ^ &im;
                    im = zero();
                }
                value = (value & (&all ^ &written)) | iv;
                mask = (mask & (&all ^ &written)) | im;
            }
            InitialStateData::Writes(runs) => {
                for run in runs {
                    let lo = atom.access.lsb.max(run.bit_offset);
                    let hi = (atom.access.msb + 1).min(run.bit_offset + run.bit_width);
                    if lo >= hi {
                        continue;
                    }
                    let bits = mask_bits(hi - lo);
                    let shift = lo - atom.access.lsb;
                    let written = &bits << shift;
                    let mut iv =
                        (BigUint::from_bytes_le(&run.value_bytes) >> (lo - run.bit_offset)) & &bits;
                    let mut im =
                        (BigUint::from_bytes_le(&run.mask_bytes) >> (lo - run.bit_offset)) & &bits;
                    if !source_four_state {
                        iv &= &bits ^ &im;
                        im = zero();
                    }
                    value = (value & (&all ^ &written)) | (iv << shift);
                    mask = (mask & (&all ^ &written)) | (im << shift);
                }
            }
            InitialStateData::MemoryFile(_) | InitialStateData::String(_) => return None,
        }
    }
    Some((value, mask))
}

fn mask_bits(width: usize) -> BigUint {
    if width == 0 {
        zero()
    } else {
        (one() << width) - one()
    }
}

/// Bitmask of bit positions in `node` guaranteed never to evaluate to `Z` (`v=0, m=1`).
fn guaranteed_non_z_mask(
    node: NodeId,
    arena: &SLTNodeArena<AbsoluteAddr>,
    variables: &HashMap<AbsoluteAddr, (usize, bool)>,
    non_z_vars: &HashMap<AbsoluteAddr, BigUint>,
    cache: &mut HashMap<NodeId, BigUint>,
) -> BigUint {
    if let Some(cached) = cache.get(&node) {
        return cached.clone();
    }
    let Some(width) = arena.node_width(node) else {
        return zero();
    };
    let full = mask_bits(width);
    let result = match arena.get(node) {
        SLTNode::Constant(val, mask, _, _) => {
            // A bit is Z iff val==0 && mask==1; non-Z iff val==1 || mask==0.
            let z_bits = (&full ^ (val & &full)) & (mask & &full);
            &full ^ z_bits
        }
        SLTNode::Input {
            variable,
            access,
            index,
            ..
        } => {
            if variables
                .get(variable)
                .is_some_and(|&(_, is_4state)| !is_4state)
            {
                full
            } else if index.is_empty()
                && let Some(bits) = non_z_vars.get(variable)
            {
                (bits >> access.lsb) & &full
            } else {
                zero()
            }
        }
        SLTNode::Unary(UnaryOp::Ident, inner) => {
            let inner_w = arena.node_width(*inner).unwrap_or(0);
            let inner_nz = guaranteed_non_z_mask(*inner, arena, variables, non_z_vars, cache);
            if width > inner_w {
                // Zero-extension fills upper bits with 0 (non-Z).
                let high = &full ^ mask_bits(inner_w);
                (inner_nz & &full) | high
            } else {
                inner_nz & &full
            }
        }
        SLTNode::Unary(
            UnaryOp::ToTwoState
            | UnaryOp::ToPlanes
            | UnaryOp::BitNot
            | UnaryOp::LogicNot
            | UnaryOp::Minus
            | UnaryOp::And
            | UnaryOp::Or
            | UnaryOp::Xor
            | UnaryOp::PopCount
            | UnaryOp::CountLeadingZeros
            | UnaryOp::CountTrailingZeros,
            _,
        ) => full,
        SLTNode::Binary(_, op, _) => {
            if matches!(
                op,
                BinaryOp::Shl | BinaryOp::Shr | BinaryOp::Sar | BinaryOp::Float { .. }
            ) {
                zero()
            } else {
                full
            }
        }
        SLTNode::Slice { expr, access } => {
            let inner_nz = guaranteed_non_z_mask(*expr, arena, variables, non_z_vars, cache);
            (inner_nz >> access.lsb) & &full
        }
        SLTNode::Concat(parts) => {
            let mut acc = zero();
            let mut pos = 0usize;
            for &(part, pw) in parts.iter().rev() {
                let p_nz = guaranteed_non_z_mask(part, arena, variables, non_z_vars, cache)
                    & mask_bits(pw);
                acc |= p_nz << pos;
                pos += pw;
            }
            acc & &full
        }
        SLTNode::Mux {
            then_expr,
            else_expr,
            ..
        } => {
            let t_nz = guaranteed_non_z_mask(*then_expr, arena, variables, non_z_vars, cache);
            let e_nz = guaranteed_non_z_mask(*else_expr, arena, variables, non_z_vars, cache);
            t_nz & e_nz & &full
        }
        _ => zero(),
    };
    cache.insert(node, result.clone());
    result
}

/// Evaluate a pure constant SLT subtree in exact 4-state semantics.
fn eval_const_4state(
    node: NodeId,
    arena: &SLTNodeArena<AbsoluteAddr>,
    cache: &mut HashMap<NodeId, Option<(BigUint, BigUint)>>,
) -> Option<(BigUint, BigUint)> {
    if let Some(cached) = cache.get(&node) {
        return cached.clone();
    }
    let result = eval_4state_with_inputs(node, arena, cache, &mut |_| None);
    cache.insert(node, result.clone());
    result
}

/// Evaluate an SLT subtree at the exact declaration-time state of its inputs.
fn eval_at_decl_state(
    node: NodeId,
    arena: &SLTNodeArena<AbsoluteAddr>,
    copies: &TransparentCopies<'_>,
    decl_map: &HashMap<AbsoluteAddr, Vec<&InitialStateData>>,
    runtime_init_written: &HashSet<AbsoluteAddr>,
    variables: &HashMap<AbsoluteAddr, (usize, bool)>,
    four_state: bool,
    cache: &mut HashMap<NodeId, Option<(BigUint, BigUint)>>,
) -> Option<(BigUint, BigUint)> {
    eval_4state_with_inputs(node, arena, cache, &mut |atom| {
        let resolved = startup_source(atom, copies, arena, variables, four_state);
        if runtime_init_written.contains(&resolved.id) {
            return None;
        }
        decl_slice(resolved, decl_map, variables, four_state)
    })
}

fn eval_4state_with_inputs(
    node: NodeId,
    arena: &SLTNodeArena<AbsoluteAddr>,
    cache: &mut HashMap<NodeId, Option<(BigUint, BigUint)>>,
    eval_input: &mut impl FnMut(VarAtomBase<AbsoluteAddr>) -> Option<(BigUint, BigUint)>,
) -> Option<(BigUint, BigUint)> {
    if let Some(cached) = cache.get(&node) {
        return cached.clone();
    }
    let width = arena.node_width(node)?;
    if width == 0 {
        return None;
    }
    let full = mask_bits(width);
    let result = match arena.get(node) {
        SLTNode::Constant(val, mask, _, _) => Some((val & &full, mask & &full)),
        SLTNode::Input {
            variable,
            access,
            index,
            ..
        } if index.is_empty() => eval_input(VarAtomBase::new(*variable, access.lsb, access.msb)),
        SLTNode::Unary(op, inner) => {
            let iw = arena.node_width(*inner)?;
            let ifull = mask_bits(iw);
            let (iv, im) = eval_4state_with_inputs(*inner, arena, cache, eval_input)?;
            let iv = iv & &ifull;
            let im = im & &ifull;
            match op {
                UnaryOp::Ident => Some((&iv & &full, &im & &full)),
                UnaryOp::ToTwoState => {
                    let known = &ifull ^ &im;
                    Some(((&iv & known) & &full, zero()))
                }
                UnaryOp::BitNot => {
                    let v = ((&full ^ &iv) | &im) & &full;
                    Some((v, &im & &full))
                }
                UnaryOp::Or => {
                    let def_ones = &iv & (&ifull ^ &im);
                    if !is_zero(&def_ones) {
                        Some((one(), zero()))
                    } else if !is_zero(&im) {
                        Some((one(), one()))
                    } else {
                        Some((zero(), zero()))
                    }
                }
                UnaryOp::LogicNot => {
                    let def_ones = &iv & (&ifull ^ &im);
                    if !is_zero(&def_ones) {
                        Some((zero(), zero()))
                    } else if !is_zero(&im) {
                        Some((one(), one()))
                    } else {
                        Some((one(), zero()))
                    }
                }
                UnaryOp::And => {
                    let def_zeros = (&ifull ^ &iv) & (&ifull ^ &im);
                    if !is_zero(&def_zeros) {
                        Some((zero(), zero()))
                    } else if !is_zero(&im) {
                        Some((one(), one()))
                    } else {
                        Some((one(), zero()))
                    }
                }
                UnaryOp::Xor => {
                    if !is_zero(&im) {
                        Some((one(), one()))
                    } else {
                        let parity = iv
                            .to_u64_digits()
                            .into_iter()
                            .map(u64::count_ones)
                            .sum::<u32>()
                            & 1;
                        Some((BigUint::from(parity), zero()))
                    }
                }
                UnaryOp::Minus => {
                    if !is_zero(&im) {
                        Some((full.clone(), full.clone()))
                    } else {
                        let modulus = one() << width;
                        Some(((modulus - (&iv & &full)) & &full, zero()))
                    }
                }
                _ => None,
            }
        }
        SLTNode::Slice { expr, access } => {
            let (v, m) = eval_4state_with_inputs(*expr, arena, cache, eval_input)?;
            Some(((v >> access.lsb) & &full, (m >> access.lsb) & &full))
        }
        SLTNode::Concat(parts) => {
            let mut val = zero();
            let mut mask = zero();
            let mut pos = 0usize;
            for &(part, pw) in parts.iter().rev() {
                let (pv, pm) = eval_4state_with_inputs(part, arena, cache, eval_input)?;
                let pmask = mask_bits(pw);
                val |= (pv & &pmask) << pos;
                mask |= (pm & &pmask) << pos;
                pos += pw;
            }
            Some((val & &full, mask & &full))
        }
        SLTNode::Mux {
            cond,
            then_expr,
            else_expr,
        } => {
            let cw = arena.node_width(*cond)?;
            let cfull = mask_bits(cw);
            let (cv, cm) = eval_4state_with_inputs(*cond, arena, cache, eval_input)?;
            let cv = cv & &cfull;
            let cm = cm & &cfull;
            let def_one = !is_zero(&(&cv & (&cfull ^ &cm)));
            if def_one {
                let (tv, tm) = eval_4state_with_inputs(*then_expr, arena, cache, eval_input)?;
                Some((tv & &full, tm & &full))
            } else if is_zero(&cm) {
                let (ev, em) = eval_4state_with_inputs(*else_expr, arena, cache, eval_input)?;
                Some((ev & &full, em & &full))
            } else {
                let (tv, tm) = eval_4state_with_inputs(*then_expr, arena, cache, eval_input)?;
                let (ev, em) = eval_4state_with_inputs(*else_expr, arena, cache, eval_input)?;
                let tv = tv & &full;
                let tm = tm & &full;
                let ev = ev & &full;
                let em = em & &full;
                let diff = (&tv ^ &ev) | (&tm ^ &em);
                Some(((&tv | &diff) & &full, (&tm | &diff) & &full))
            }
        }
        SLTNode::Binary(lhs, op, rhs) => {
            let lw = arena.node_width(*lhs)?;
            let rw = arena.node_width(*rhs)?;
            let lfull = mask_bits(lw);
            let rfull = mask_bits(rw);
            let (lv, lm) = eval_4state_with_inputs(*lhs, arena, cache, eval_input)?;
            let (rv, rm) = eval_4state_with_inputs(*rhs, arena, cache, eval_input)?;
            let lv = lv & &lfull;
            let lm = lm & &lfull;
            let rv = rv & &rfull;
            let rm = rm & &rfull;
            match op {
                BinaryOp::And => {
                    let res_m = ((&lm & &rm) | (&lm & &rv) | (&rm & &lv)) & &full;
                    let res_v = ((&lv & &rv) | &res_m) & &full;
                    Some((res_v, res_m))
                }
                BinaryOp::Or => {
                    let res_m =
                        ((&lm & &rm) | (&lm & (&full ^ &rv)) | (&rm & (&full ^ &lv))) & &full;
                    let res_v = ((&lv | &rv) | &res_m) & &full;
                    Some((res_v, res_m))
                }
                BinaryOp::Xor => {
                    let res_m = (&lm | &rm) & &full;
                    let res_v = ((&lv ^ &rv) | &res_m) & &full;
                    Some((res_v, res_m))
                }
                BinaryOp::EqCase | BinaryOp::NeCase => {
                    let cw = lw.max(rw);
                    let cm = mask_bits(cw);
                    let eq = (&lv & &cm) == (&rv & &cm) && (&lm & &cm) == (&rm & &cm);
                    let bit = if matches!(op, BinaryOp::EqCase) {
                        eq
                    } else {
                        !eq
                    };
                    Some((BigUint::from(u8::from(bit)), zero()))
                }
                BinaryOp::Eq | BinaryOp::Ne => {
                    let cw = lw.max(rw);
                    let cm = mask_bits(cw);
                    let unknown = (&lm | &rm) & &cm;
                    let known = &cm ^ &unknown;
                    let mismatch = (&lv ^ &rv) & &known;
                    if !is_zero(&mismatch) {
                        let bit = matches!(op, BinaryOp::Ne);
                        Some((BigUint::from(u8::from(bit)), zero()))
                    } else if !is_zero(&unknown) {
                        Some((one(), one()))
                    } else {
                        let bit = matches!(op, BinaryOp::Eq);
                        Some((BigUint::from(u8::from(bit)), zero()))
                    }
                }
                BinaryOp::EqWildcard | BinaryOp::NeWildcard => {
                    let cw = lw.max(rw);
                    let cm = mask_bits(cw);
                    let cmp_mask = &cm ^ (&rm & &cm);
                    let l_def_cmp = &cmp_mask & (&cm ^ (&lm & &cm));
                    let mismatch = (&lv ^ &rv) & &l_def_cmp;
                    if !is_zero(&mismatch) {
                        let bit = matches!(op, BinaryOp::NeWildcard);
                        Some((BigUint::from(u8::from(bit)), zero()))
                    } else if !is_zero(&(&lm & &cmp_mask)) {
                        Some((one(), one()))
                    } else {
                        let bit = matches!(op, BinaryOp::EqWildcard);
                        Some((BigUint::from(u8::from(bit)), zero()))
                    }
                }
                BinaryOp::LogicAnd => {
                    let l_def_false = is_zero(&(&lv | &lm));
                    let r_def_false = is_zero(&(&rv | &rm));
                    if l_def_false || r_def_false {
                        Some((zero(), zero()))
                    } else {
                        let l_def_true = !is_zero(&(&lv & (&lfull ^ &lm)));
                        let r_def_true = !is_zero(&(&rv & (&rfull ^ &rm)));
                        if l_def_true && r_def_true {
                            Some((one(), zero()))
                        } else {
                            Some((one(), one()))
                        }
                    }
                }
                BinaryOp::LogicOr => {
                    let l_def_true = !is_zero(&(&lv & (&lfull ^ &lm)));
                    let r_def_true = !is_zero(&(&rv & (&rfull ^ &rm)));
                    if l_def_true || r_def_true {
                        Some((one(), zero()))
                    } else if is_zero(&(&lv | &lm)) && is_zero(&(&rv | &rm)) {
                        Some((zero(), zero()))
                    } else {
                        Some((one(), one()))
                    }
                }
                BinaryOp::Add | BinaryOp::Sub | BinaryOp::Mul => {
                    if !is_zero(&lm) || !is_zero(&rm) {
                        Some((full.clone(), full.clone()))
                    } else {
                        let res = match op {
                            BinaryOp::Add => (&lv + &rv) & &full,
                            BinaryOp::Sub => ((one() << width) + &lv - &rv) & &full,
                            BinaryOp::Mul => (&lv * &rv) & &full,
                            _ => unreachable!(),
                        };
                        Some((res, zero()))
                    }
                }
                BinaryOp::LtU | BinaryOp::LeU | BinaryOp::GtU | BinaryOp::GeU => {
                    if !is_zero(&lm) || !is_zero(&rm) {
                        Some((one(), one()))
                    } else {
                        let bit = match op {
                            BinaryOp::LtU => lv < rv,
                            BinaryOp::LeU => lv <= rv,
                            BinaryOp::GtU => lv > rv,
                            BinaryOp::GeU => lv >= rv,
                            _ => unreachable!(),
                        };
                        Some((BigUint::from(u8::from(bit)), zero()))
                    }
                }
                BinaryOp::Shl | BinaryOp::Shr => {
                    if !is_zero(&rm) {
                        Some((full.clone(), full.clone()))
                    } else {
                        let shift = to_usize(&rv)?;
                        if matches!(op, BinaryOp::Shl) {
                            if shift >= width {
                                Some((zero(), zero()))
                            } else {
                                Some(((&lv << shift) & &full, (&lm << shift) & &full))
                            }
                        } else {
                            Some(((&lv >> shift) & &full, (&lm >> shift) & &full))
                        }
                    }
                }
                _ => None,
            }
        }
        _ => None,
    };
    cache.insert(node, result.clone());
    result
}
