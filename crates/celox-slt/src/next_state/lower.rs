//! Lower the sampled roots and indexed writes of one state transition together.
mod readback;

use super::{NextStateForm, ValueRoot};
use crate::condition_groups::{self, Merge, Write};
use crate::{HashMap, HashSet, NodeId, SLTNode, SLTNodeArena, SLTToSIRLowerer};
use celox_design::{SPARSE_WORKING_REGION, STABLE_REGION, WORKING_REGION};
use celox_sir::{
    BlockId, ExecutionUnit, RegisterId, SIRBuilder, SIRInstruction, SIROffset, SIRTerminator,
};
use std::{
    fmt::{Debug, Display},
    hash::Hash,
};

/// Where sampled writes go when lowering an edge.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Publication {
    /// Publish after sampling every input of the transition.
    Direct,
    /// Stage writes for an NBA phase shared with other transitions.
    Deferred,
}

impl Publication {
    fn region(self) -> u32 {
        match self {
            Self::Direct => STABLE_REGION,
            Self::Deferred => WORKING_REGION,
        }
    }
}

/// Sample every right-hand side, index and guard before publishing any write.
/// A split evaluation records indexed writes in sparse working storage for the
/// NBA phase. A direct evaluation can write the sampled values immediately.
pub fn lower_transition<
    A: Copy + Eq + Hash + Debug + Display,
    B: Copy + Eq + Hash + Debug + Display,
>(
    dag: &SLTNodeArena<A>,
    form: &NextStateForm<A>,
    publication: Publication,
    four_state: bool,
    address: impl Fn(A, u32) -> B,
    element_widths: &HashMap<A, usize>,
) -> Result<ExecutionUnit<B>, String> {
    Ok(lower_edge(
        dag,
        form,
        publication,
        four_state,
        address,
        element_widths,
        (&HashSet::default(), &HashSet::default()),
    )?
    .0)
}

/// A sampled store and its optional write enable, in the evaluation's register
/// namespace. A combined clock function can emit it at the original NBA site.
pub struct SampledStore<B> {
    pub store: SIRInstruction<B>,
    pub guard: Option<RegisterId>,
}

/// Sample a two-state graph, keeping selected destinations in SSA registers
/// until publication. Other destinations use ordinary deferred storage.
pub fn sample_transition<
    A: Copy + Eq + Hash + Debug + Display,
    B: Copy + Eq + Hash + Debug + Display,
>(
    dag: &SLTNodeArena<A>,
    form: &NextStateForm<A>,
    address: impl Fn(A, u32) -> B,
    element_widths: &HashMap<A, usize>,
    captured: &HashSet<A>,
) -> Result<(ExecutionUnit<B>, Vec<SampledStore<B>>), String> {
    sample_enabled_transition(
        dag,
        form,
        address,
        element_widths,
        captured,
        &HashSet::default(),
    )
}

/// A captured scalar in `unchanged` still holds its sampled old value at
/// publication. Its explicit feedback arm can leave that destination alone.
pub fn sample_enabled_transition<
    A: Copy + Eq + Hash + Debug + Display,
    B: Copy + Eq + Hash + Debug + Display,
>(
    dag: &SLTNodeArena<A>,
    form: &NextStateForm<A>,
    address: impl Fn(A, u32) -> B,
    element_widths: &HashMap<A, usize>,
    captured: &HashSet<A>,
    unchanged: &HashSet<A>,
) -> Result<(ExecutionUnit<B>, Vec<SampledStore<B>>), String> {
    lower_edge(
        dag,
        form,
        Publication::Deferred,
        false,
        address,
        element_widths,
        (captured, unchanged),
    )
}

fn lower_edge<A: Copy + Eq + Hash + Debug + Display, B: Copy + Eq + Hash + Debug + Display>(
    dag: &SLTNodeArena<A>,
    form: &NextStateForm<A>,
    publication: Publication,
    four_state: bool,
    address: impl Fn(A, u32) -> B,
    element_widths: &HashMap<A, usize>,
    (captured, unchanged): (&HashSet<A>, &HashSet<A>),
) -> Result<(ExecutionUnit<B>, Vec<SampledStore<B>>), String> {
    let mut samples = Vec::new();
    let mut mapped = SLTNodeArena::<B>::new();
    let mut cache = HashMap::default();
    let stable = |id: &A| address(*id, STABLE_REGION);
    let mut mapped_nodes = form
        .nodes()
        .map(|node| {
            dag.get(node)
                .map_addr(node, dag, &mut mapped, &mut cache, &stable)
                .map_err(|error| error.to_string())
        })
        .collect::<Result<Vec<_>, _>>()?;
    if !four_state {
        crate::decode::reduce_two_state_decodes(&mut mapped, &mut mapped_nodes)
            .map_err(|error| error.to_string())?;
    }
    let element_widths = element_widths
        .iter()
        .map(|(id, w)| (stable(id), *w))
        .collect();
    let mut lowerer =
        SLTToSIRLowerer::new(four_state).with_unpacked_input_types(&mapped, &element_widths);
    let mut b = SIRBuilder::<B>::new();
    let mut lowered = HashMap::default();
    // A common enable is one decision for the entire bank. Sample active
    // data only on the enabled edge. A split evaluation must still leave
    // the old values in its working slots for the later commit.
    let deferred_bank =
        |root: &ValueRoot<A>| publication == Publication::Deferred && root.enable.is_some();
    let enabled =
        (form.ports.is_empty() && captured.is_empty() && !form.roots.iter().any(deferred_bank))
            .then(|| {
                let mut enable = None;
                let mut active = Vec::with_capacity(mapped_nodes.len());
                for (root, node) in form.roots.iter().zip(&mapped_nodes) {
                    let (cond, polarity, data) = feedback_arm(
                        &mapped,
                        *node,
                        stable(&root.target),
                        root.access,
                        four_state,
                    )?;
                    if enable
                        .replace((cond, polarity))
                        .is_some_and(|old| old != (cond, polarity))
                    {
                        return None;
                    }
                    active.push(data);
                }
                Some((enable?, active))
            })
            .flatten();
    let mut join = None;
    if let Some(((condition, polarity), active)) = enabled {
        let cond = lowerer.lower(&mut b, condition, &mapped, &mut lowered);
        let done = open_enabled_bank(
            &mut b,
            cond,
            polarity,
            form.roots.iter(),
            &address,
            publication,
        );
        mapped_nodes = active;
        join = Some(done);
    }
    // Deferred stores target a separate region. Consume each value as soon
    // as it is ready instead of keeping the whole clock's sampled state live.
    // Direct publication still needs every old-state read before any write.
    // A fold can run effects or exit with an error. Preserve the original
    // sampling order and finish evaluation before staging those transitions.
    let stream = publication == Publication::Deferred
        && !mapped
            .iter()
            .any(|node| matches!(node, SLTNode::ForFold { .. } | SLTNode::ForFoldGroup { .. }));
    if !stream {
        let mut ordered = mapped_nodes[..form.roots.len() + 3 * form.ports.len()].to_vec();
        ordered.sort_unstable_by_key(|node| node.0);
        ordered.dedup();
        for node in ordered {
            lowerer.lower(&mut b, node, &mapped, &mut lowered);
        }
    }
    let (root_nodes, port_nodes) = mapped_nodes.split_at(form.roots.len());
    // Deferred destinations cannot change any graph input. Keep a common
    // selector as control flow, even when the clock also owns unrelated
    // registers or RAM ports. Captured SSA values must dominate publication.
    let target = |i: usize| form.roots[i].target;
    let selector = |w: &Write| match *mapped.get(w.value) {
        SLTNode::Mux { cond, .. }
            if !four_state || crate::is_known_two_state_node(cond, &mapped) =>
        {
            Some(cond)
        }
        _ => None,
    };
    let group = stream;
    let (port_nodes, guard_nodes) = port_nodes.split_at(form.ports.len() * 3);
    let mut order: Vec<_> = root_nodes
        .iter()
        .enumerate()
        .filter(|(index, _)| !deferred_bank(&form.roots[*index]))
        .map(|(index, &value)| Write { index, value })
        .collect();
    let readbacks = if group && !four_state && !form.ports.is_empty() {
        readback::schedule(
            form,
            &mut order,
            port_nodes.as_chunks::<3>().0,
            &mapped,
            &address,
            captured,
        )
    } else {
        HashMap::default()
    };
    if group {
        group_staged_roots(
            &mut order,
            |i| address(target(i), WORKING_REGION),
            |i| captured.contains(&target(i)),
            selector,
        );
    }
    let mut enables = HashMap::default();
    for bank in order.chunk_by(|a, b| {
        group
            && !captured.contains(&target(a.index))
            && !captured.contains(&target(b.index))
            && selector(a).is_some_and(|cond| selector(b) == Some(cond))
    }) {
        if let [write] = bank {
            let i = write.index;
            let root = &form.roots[i];
            let capture = captured.contains(&root.target);
            let feedback = (capture && group && unchanged.contains(&root.target))
                .then(|| {
                    feedback_arm(
                        &mapped,
                        root_nodes[i],
                        stable(&root.target),
                        root.access,
                        four_state,
                    )
                })
                .flatten();
            let mut guard = None;
            let node = if let Some((cond, polarity, data)) = feedback {
                guard = Some(*enables.entry((cond, polarity)).or_insert_with(|| {
                    let value = lowerer.lower(&mut b, cond, &mapped, &mut lowered);
                    let truth = b.normalize_branch_condition(value);
                    if polarity {
                        return truth;
                    }
                    let inverse = b.alloc_bit(1, false);
                    b.emit(SIRInstruction::Unary(
                        inverse,
                        celox_sir::UnaryOp::LogicNot,
                        truth,
                    ));
                    inverse
                }));
                data
            } else {
                root_nodes[i]
            };
            let value = lowerer.lower(&mut b, node, &mapped, &mut lowered);
            let value = if join.is_some() || feedback.is_some() {
                lowerer.cast_reg_width(&mut b, value, crate::get_width(root.value, dag))
            } else {
                value
            };
            let region = if capture {
                STABLE_REGION
            } else {
                publication.region()
            };
            let store = root_store(&b, root, address(root.target, region), value)?;
            if capture {
                samples.push(SampledStore { store, guard });
            } else {
                b.emit(store);
            }
            continue;
        }
        let condition = selector(&bank[0]).expect("a bank of muxes");
        condition_groups::emit(
            bank.to_vec(),
            condition,
            &mapped,
            four_state,
            &mut lowerer,
            &mut b,
            &mut lowered,
            |writes, selector| {
                group_staged_roots(
                    writes,
                    |i| address(target(i), WORKING_REGION),
                    |_| false,
                    selector,
                );
            },
            |cond, group| {
                let feedback = |w: &Write| {
                    let root = &form.roots[w.index];
                    feedback_arm(
                        &mapped,
                        w.value,
                        stable(&root.target),
                        root.access,
                        four_state,
                    )
                    .is_some()
                };
                if group.iter().all(feedback) {
                    Merge::Branch
                } else if !condition_groups::profitable(
                    &mapped,
                    cond,
                    group.iter().map(|w| w.value),
                ) {
                    Merge::Separate
                } else if group.iter().any(feedback) {
                    Merge::Branch
                } else {
                    Merge::BranchWithIndependentWrites
                }
            },
            |w, prepared, lowerer, b, cache, local| {
                let root = &form.roots[w.index];
                let working = address(root.target, WORKING_REGION);
                if matches!(mapped.get(w.value),SLTNode::Input {variable,access,index,..}
                    if *variable == stable(&root.target) && *access == root.access && index.is_empty())
                {
                    b.emit(SIRInstruction::Commit(
                        stable(&root.target),
                        working,
                        SIROffset::Static(root.access.lsb),
                        root.access.msb - root.access.lsb + 1,
                        Vec::new(),
                    ));
                } else {
                    let value = prepared.unwrap_or_else(|| {
                        let value = lowerer.lower(b, w.value, &mapped, cache);
                        local.extend(lowerer.take_scheduled_region_insertions());
                        value
                    });
                    let value = lowerer.cast_reg_width(b, value, crate::get_width(root.value, dag));
                    b.emit(root_store(b, root, working, value)?);
                }
                Ok::<_, String>(())
            },
        )?;
    }
    if publication == Publication::Deferred {
        let mut banks = Vec::new();
        let mut indices = HashMap::default();
        for (root, &[condition, data]) in form
            .roots
            .iter()
            .filter(|r| r.enable.is_some())
            .zip(guard_nodes.as_chunks::<2>().0)
        {
            let enable = root.enable.as_ref().unwrap();
            let slot = enable.slot;
            let index = *indices.entry(slot).or_insert_with(|| {
                banks.push(DeferredBank {
                    slot,
                    condition,
                    reeval_pending: enable.reeval_pending,
                    cross_event_pending: enable.cross_event_pending,
                    roots: Vec::new(),
                });
                banks.len() - 1
            });
            debug_assert_eq!(banks[index].reeval_pending, enable.reeval_pending);
            debug_assert_eq!(banks[index].cross_event_pending, enable.cross_event_pending);
            banks[index].roots.push((root, data));
        }
        emit_deferred_banks(banks, &mapped, &mut lowerer, &mut b, &mut lowered, &address)?;
    }
    for (i, (port, &[index, value, guard])) in form
        .ports
        .iter()
        .zip(port_nodes.as_chunks::<3>().0)
        .enumerate()
    {
        let index = lowerer.lower(&mut b, index, &mapped, &mut lowered);
        let capture = captured.contains(&port.array);
        let region = if !capture && publication == Publication::Deferred {
            SPARSE_WORKING_REGION
        } else {
            STABLE_REGION
        };
        let store = |value| {
            SIRInstruction::Store(
                address(port.array, region),
                SIROffset::Element {
                    index,
                    element_width: port.element_width,
                    bit_offset: port.access.lsb,
                    dynamic_bit_offset: None,
                },
                port.access.msb - port.access.lsb + 1,
                value,
                Vec::new(),
                Vec::new(),
            )
        };
        if let Some(readback) = readbacks.get(&i) {
            let root = &form.roots[readback.root];
            readback.emit(
                &mut b,
                &mapped,
                &mut lowerer,
                &mut lowered,
                root,
                address(root.target, WORKING_REGION),
                value,
                store,
            )?;
            continue;
        }
        let store = store(lowerer.lower(&mut b, value, &mapped, &mut lowered));
        let guard = lowerer.lower(&mut b, guard, &mapped, &mut lowered);
        if capture {
            samples.push(SampledStore {
                store,
                guard: Some(b.normalize_branch_condition(guard)),
            });
        } else {
            let write = b.new_block();
            let next = b.new_block();
            b.seal_block(SIRTerminator::Branch {
                cond: guard,
                true_block: (write, Vec::new()),
                false_block: (next, Vec::new()),
            });
            b.switch_to_block(write);
            b.emit(store);
            b.seal_block(SIRTerminator::Jump(next, Vec::new()));
            b.switch_to_block(next);
        }
    }
    if let Some(done) = join {
        b.seal_block(SIRTerminator::Jump(done, Vec::new()));
        b.switch_to_block(done);
    }
    b.seal_block(SIRTerminator::Return);
    let (blocks, register_map, _) = b.drain();
    Ok((
        ExecutionUnit {
            entry_block_id: BlockId(0),
            blocks,
            register_map,
        },
        samples,
    ))
}

/// Enter the active branch and return its join. A split NBA commit needs
/// valid working values even on the hold edge. A direct write can skip it.
fn open_enabled_bank<'a, A: Copy + 'a, B>(
    b: &mut SIRBuilder<B>,
    cond: RegisterId,
    active_high: bool,
    roots: impl Iterator<Item = &'a ValueRoot<A>>,
    address: &impl Fn(A, u32) -> B,
    publication: Publication,
) -> BlockId {
    let cond = b.normalize_branch_condition(cond);
    let active = b.new_block();
    let done = b.new_block();
    let hold = if publication == Publication::Deferred {
        b.new_block()
    } else {
        done
    };
    let (yes, no) = if active_high {
        (active, hold)
    } else {
        (hold, active)
    };
    b.seal_block(SIRTerminator::Branch {
        cond,
        true_block: (yes, Vec::new()),
        false_block: (no, Vec::new()),
    });
    if hold != done {
        b.switch_to_block(hold);
        for root in roots {
            b.emit(SIRInstruction::Commit(
                address(root.target, STABLE_REGION),
                address(root.target, WORKING_REGION),
                SIROffset::Static(root.access.lsb),
                root.access.msb - root.access.lsb + 1,
                Vec::new(),
            ));
        }
        b.seal_block(SIRTerminator::Jump(done, Vec::new()));
    }
    b.switch_to_block(active);
    done
}

/// A root mux whose inactive arm reads exactly the destination it writes.
fn feedback_arm<A: Clone + Eq + Hash>(
    arena: &SLTNodeArena<A>,
    node: NodeId,
    target: A,
    range: celox_design::BitAccess,
    four_state: bool,
) -> Option<(NodeId, bool, NodeId)> {
    let SLTNode::Mux {
        cond,
        then_expr,
        else_expr,
    } = *arena.get(node)
    else {
        return None;
    };
    if four_state && !crate::is_known_two_state_node(cond, arena) {
        return None;
    }
    let holds = |node| {
        matches!(arena.get(node), SLTNode::Input {variable, access, index, ..}
        if *variable == target && *access == range && index.is_empty())
    };
    if holds(else_expr) {
        Some((cond, true, then_expr))
    } else if holds(then_expr) {
        Some((cond, false, else_expr))
    } else {
        None
    }
}

/// Reads in a pure staged transition see only stable state. Gather independent
/// writes at the first use of their selector. Keep captured values in place,
/// and preserve source order for multiple writes to the same staging slot.
fn group_staged_roots<B: Copy + Eq + Hash>(
    order: &mut [Write],
    target: impl Fn(usize) -> B,
    barrier: impl Fn(usize) -> bool,
    selector: impl Fn(&Write) -> Option<NodeId>,
) {
    let mut seen = HashSet::default();
    let repeated: HashSet<_> = order
        .iter()
        .map(|w| target(w.index))
        .filter(|&addr| !seen.insert(addr))
        .collect();
    for run in order.split_mut(|item| barrier(item.index) || repeated.contains(&target(item.index)))
    {
        let mut first = HashMap::default();
        for i in run.iter() {
            if let Some(cond) = selector(i) {
                first.entry(cond).or_insert(i.index);
            }
        }
        run.sort_by_cached_key(|i| selector(i).map_or(i.index, |cond| first[&cond]));
    }
}

fn root_store<A, B: Copy + Eq + Hash + Debug + Display>(
    b: &SIRBuilder<B>,
    root: &ValueRoot<A>,
    address: B,
    value: RegisterId,
) -> Result<SIRInstruction<B>, String> {
    let width = root.access.msb - root.access.lsb + 1;
    if b.register(&value).width() != width {
        return Err(format!("root of {width} bits has a value of another width"));
    }
    Ok(SIRInstruction::Store(
        address,
        SIROffset::Static(root.access.lsb),
        width,
        value,
        Vec::new(),
        Vec::new(),
    ))
}

struct DeferredBank<'a, A> {
    slot: A,
    condition: NodeId,
    reeval_pending: Option<A>,
    cross_event_pending: Option<A>,
    roots: Vec<(&'a ValueRoot<A>, NodeId)>,
}

fn strip_ident_node<B: Hash + Eq + Clone>(arena: &SLTNodeArena<B>, mut node: NodeId) -> NodeId {
    loop {
        match arena.get(node) {
            SLTNode::Unary(celox_design::UnaryOp::Ident | celox_design::UnaryOp::ToTwoState, n) => {
                node = *n
            }
            _ => return node,
        }
    }
}

/// If `bank.condition` is `rst | inner` (in either operand order) and every
/// root's `data` is `Mux(rst, rst_val, active_val)` (or inverted), return
/// `(rst_cond, inner_en, rst_roots, active_roots)`.
#[allow(clippy::type_complexity)]
fn match_outer_reset<'a, A, B: Hash + Eq + Clone>(
    arena: &SLTNodeArena<B>,
    bank: &DeferredBank<'a, A>,
) -> Option<(
    NodeId,
    NodeId,
    Vec<(&'a ValueRoot<A>, NodeId)>,
    Vec<(&'a ValueRoot<A>, NodeId)>,
)> {
    let cond = strip_ident_node(arena, bank.condition);
    let SLTNode::Binary(lhs, celox_design::BinaryOp::Or | celox_design::BinaryOp::LogicOr, rhs) =
        *arena.get(cond)
    else {
        return None;
    };
    for (direct, inner) in [(lhs, rhs), (rhs, lhs)] {
        let direct_s = strip_ident_node(arena, direct);
        let negated_inner = match *arena.get(direct_s) {
            SLTNode::Unary(celox_design::UnaryOp::LogicNot, inner_c) => {
                Some(strip_ident_node(arena, inner_c))
            }
            _ => None,
        };
        let mut rst_roots = Vec::with_capacity(bank.roots.len());
        let mut active_roots = Vec::with_capacity(bank.roots.len());
        let mut all_match = true;
        for &(root, data) in &bank.roots {
            let data_s = strip_ident_node(arena, data);
            if let SLTNode::Mux {
                cond: mcond,
                then_expr,
                else_expr,
            } = *arena.get(data_s)
            {
                let mcond_s = strip_ident_node(arena, mcond);
                if mcond_s == direct_s {
                    rst_roots.push((root, then_expr));
                    active_roots.push((root, else_expr));
                } else if negated_inner == Some(mcond_s) {
                    rst_roots.push((root, else_expr));
                    active_roots.push((root, then_expr));
                } else {
                    all_match = false;
                    break;
                }
            } else {
                all_match = false;
                break;
            }
        }
        if all_match {
            return Some((
                direct_s,
                strip_ident_node(arena, inner),
                rst_roots,
                active_roots,
            ));
        }
    }
    None
}

fn collect_conjuncts<B: Hash + Eq + Clone>(
    arena: &SLTNodeArena<B>,
    node: NodeId,
    visited: &mut HashSet<NodeId>,
    out: &mut Vec<NodeId>,
) {
    let node = strip_ident_node(arena, node);
    if !visited.insert(node) {
        return;
    }
    match *arena.get(node) {
        SLTNode::Binary(lhs, celox_design::BinaryOp::LogicAnd, rhs) => {
            collect_conjuncts(arena, lhs, visited, out);
            collect_conjuncts(arena, rhs, visited, out);
        }
        SLTNode::Binary(lhs, celox_design::BinaryOp::And, rhs)
            if arena.node_width(lhs) == Some(1) && arena.node_width(rhs) == Some(1) =>
        {
            collect_conjuncts(arena, lhs, visited, out);
            collect_conjuncts(arena, rhs, visited, out);
        }
        _ => {
            out.push(node);
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn emit_bank_stores<A: Copy + PartialEq, B: Copy + Eq + Hash + Debug + Display>(
    slot: A,
    reeval_pending: Option<A>,
    cross_event_pending: Option<A>,
    slot_val: RegisterId,
    roots: &[(&ValueRoot<A>, NodeId)],
    mapped: &SLTNodeArena<B>,
    lowerer: &mut SLTToSIRLowerer,
    b: &mut SIRBuilder<B>,
    lowered: &mut HashMap<NodeId, RegisterId>,
    address: &impl Fn(A, u32) -> B,
    local: &mut Vec<NodeId>,
) -> Result<(), String> {
    b.emit(SIRInstruction::Store(
        address(slot, WORKING_REGION),
        SIROffset::Static(0),
        1,
        slot_val,
        vec![],
        vec![],
    ));
    if let Some(pending) = reeval_pending
        && pending != slot
    {
        b.emit(SIRInstruction::Store(
            address(pending, WORKING_REGION),
            SIROffset::Static(0),
            1,
            slot_val,
            vec![],
            vec![],
        ));
    }
    if let Some(shared) = cross_event_pending
        && shared != slot
        && Some(shared) != reeval_pending
    {
        b.emit(SIRInstruction::Store(
            address(shared, WORKING_REGION),
            SIROffset::Static(0),
            1,
            slot_val,
            vec![],
            vec![],
        ));
    }
    for &(root, data) in roots {
        let value = lowerer.lower(b, data, mapped, lowered);
        let value = lowerer.cast_reg_width(b, value, root.access.msb - root.access.lsb + 1);
        b.emit(root_store(
            b,
            root,
            address(root.target, WORKING_REGION),
            value,
        )?);
        local.extend(lowerer.take_scheduled_region_insertions());
    }
    Ok(())
}

/// Lower a list of deferred banks while factoring out shared clock-enable
/// conjuncts (`clken & local_en`) so an inactive clock gate skips every
/// bank under it with one branch.
#[allow(clippy::type_complexity)]
fn emit_conjunct_factored_banks<A: Copy + PartialEq, B: Copy + Eq + Hash + Debug + Display>(
    banks: Vec<(
        A,
        Option<A>,
        Option<A>,
        Vec<NodeId>,
        Vec<(&ValueRoot<A>, NodeId)>,
    )>,
    mapped: &SLTNodeArena<B>,
    lowerer: &mut SLTToSIRLowerer,
    b: &mut SIRBuilder<B>,
    lowered: &mut HashMap<NodeId, RegisterId>,
    address: &impl Fn(A, u32) -> B,
    outer_local: &mut Vec<NodeId>,
) -> Result<(), String> {
    let mut remaining = banks;
    while !remaining.is_empty() {
        // Count how many remaining banks share each conjunct.
        let mut counts: HashMap<NodeId, usize> = HashMap::default();
        for (_, _, _, conds, _) in &remaining {
            for &c in conds {
                *counts.entry(c).or_default() += 1;
            }
        }
        let best = counts
            .into_iter()
            .filter(|&(_, count)| count >= 2)
            .max_by_key(|&(c, count)| (count, std::cmp::Reverse(c.0)));
        let Some((shared_cond, _)) = best else {
            break;
        };
        let (mut grouped, rest): (Vec<_>, Vec<_>) = remaining
            .into_iter()
            .partition(|(_, _, _, conds, _)| conds.contains(&shared_cond));
        remaining = rest;

        let guard = lowerer.lower(b, shared_cond, mapped, lowered);
        outer_local.extend(lowerer.take_scheduled_region_insertions());
        let guard = b.normalize_branch_condition(guard);
        let active = b.new_block();
        let done = b.new_block();
        b.seal_block(SIRTerminator::Branch {
            cond: guard,
            true_block: (active, vec![]),
            false_block: (done, vec![]),
        });
        b.switch_to_block(active);
        let mut arm_local = Vec::new();
        let mut nested = Vec::new();
        for (slot, pending, cross_pending, mut conds, roots) in grouped.drain(..) {
            conds.retain(|&c| c != shared_cond);
            if conds.is_empty() {
                emit_bank_stores(
                    slot,
                    pending,
                    cross_pending,
                    guard,
                    &roots,
                    mapped,
                    lowerer,
                    b,
                    lowered,
                    address,
                    &mut arm_local,
                )?;
            } else {
                nested.push((slot, pending, cross_pending, conds, roots));
            }
        }
        if !nested.is_empty() {
            emit_conjunct_factored_banks(
                nested,
                mapped,
                lowerer,
                b,
                lowered,
                address,
                &mut arm_local,
            )?;
        }
        for node in arm_local {
            lowered.remove(&node);
        }
        b.seal_block(SIRTerminator::Jump(done, vec![]));
        b.switch_to_block(done);
    }

    for (slot, pending, cross_pending, conds, roots) in remaining {
        let mut guard = None;
        for c in conds {
            let v = lowerer.lower(b, c, mapped, lowered);
            outer_local.extend(lowerer.take_scheduled_region_insertions());
            let bit = b.normalize_branch_condition(v);
            guard = Some(match guard {
                None => bit,
                Some(prev) => {
                    let combined = b.alloc_bit(1, false);
                    b.emit(SIRInstruction::Binary(
                        combined,
                        prev,
                        celox_design::BinaryOp::And,
                        bit,
                    ));
                    combined
                }
            });
        }
        if let Some(guard) = guard {
            let write = b.new_block();
            let next = b.new_block();
            b.seal_block(SIRTerminator::Branch {
                cond: guard,
                true_block: (write, vec![]),
                false_block: (next, vec![]),
            });
            b.switch_to_block(write);
            let mut arm_local = Vec::new();
            emit_bank_stores(
                slot,
                pending,
                cross_pending,
                guard,
                &roots,
                mapped,
                lowerer,
                b,
                lowered,
                address,
                &mut arm_local,
            )?;
            for node in arm_local {
                lowered.remove(&node);
            }
            b.seal_block(SIRTerminator::Jump(next, vec![]));
            b.switch_to_block(next);
        } else {
            let one = b.alloc_bit(1, false);
            b.emit(SIRInstruction::Imm(one, celox_sir::SIRValue::new(1u64)));
            emit_bank_stores(
                slot,
                pending,
                cross_pending,
                one,
                &roots,
                mapped,
                lowerer,
                b,
                lowered,
                address,
                outer_local,
            )?;
        }
    }
    Ok(())
}

/// Lower deferred write-enable banks, factoring shared outer reset conditions
/// (`rst | en` with `Mux(rst, rst_val, active_val)`) and shared clock-enable
/// conjuncts (`clken & en`).
fn emit_deferred_banks<A: Copy + Eq + Hash, B: Copy + Eq + Hash + Debug + Display>(
    banks: Vec<DeferredBank<'_, A>>,
    mapped: &SLTNodeArena<B>,
    lowerer: &mut SLTToSIRLowerer,
    b: &mut SIRBuilder<B>,
    lowered: &mut HashMap<NodeId, RegisterId>,
    address: &impl Fn(A, u32) -> B,
) -> Result<(), String> {
    if banks.is_empty() {
        return Ok(());
    }
    // Discard any prior insertion log so arm-local rollbacks stay scoped.
    let _ = lowerer.take_scheduled_region_insertions();

    // When a domain with explicit-feedback banks evaluates more than once
    // before NBA publication (or when another event in a shared-target
    // component already staged a write before NBA publication), stage current
    // stable values into working storage before re-evaluating so a subsequent
    // hold edge (`en == 0`) still publishes its sampled hold value instead of
    // leaving the earlier evaluation's working value intact.
    #[allow(clippy::type_complexity)]
    let mut pending_groups: Vec<(A, bool, Vec<(A, Vec<&ValueRoot<A>>)>)> = Vec::new();
    let mut pending_indices: HashMap<(A, bool), usize> = HashMap::default();
    for bank in &banks {
        let guard = match (bank.cross_event_pending, bank.reeval_pending) {
            (Some(shared), _) => Some((shared, true)),
            (None, Some(local)) => Some((local, false)),
            (None, None) => None,
        };
        if let Some((pending, stage_unconditionally)) = guard {
            let idx = *pending_indices
                .entry((pending, stage_unconditionally))
                .or_insert_with(|| {
                    pending_groups.push((pending, stage_unconditionally, Vec::new()));
                    pending_groups.len() - 1
                });
            pending_groups[idx].2.push((
                bank.slot,
                bank.roots.iter().map(|&(root, _)| root).collect(),
            ));
        }
    }
    for (pending_slot, stage_unconditionally, group) in pending_groups {
        let p_addr = address(pending_slot, WORKING_REGION);
        let p_val = b.alloc_bit(1, false);
        b.emit(SIRInstruction::Load(p_val, p_addr, SIROffset::Static(0), 1));
        let reeval_bb = b.new_block();
        let fast_bb = b.new_block();
        b.seal_block(SIRTerminator::Branch {
            cond: p_val,
            true_block: (reeval_bb, vec![]),
            false_block: (fast_bb, vec![]),
        });
        b.switch_to_block(reeval_bb);
        for (slot, roots) in group {
            if stage_unconditionally {
                for root in roots {
                    b.emit(SIRInstruction::Commit(
                        address(root.target, STABLE_REGION),
                        address(root.target, WORKING_REGION),
                        SIROffset::Static(root.access.lsb),
                        root.access.msb - root.access.lsb + 1,
                        Vec::new(),
                    ));
                }
            } else {
                let s_addr = address(slot, WORKING_REGION);
                let s_val = b.alloc_bit(1, false);
                b.emit(SIRInstruction::Load(s_val, s_addr, SIROffset::Static(0), 1));
                let hold_bb = b.new_block();
                let next_bb = b.new_block();
                b.seal_block(SIRTerminator::Branch {
                    cond: s_val,
                    true_block: (hold_bb, vec![]),
                    false_block: (next_bb, vec![]),
                });
                b.switch_to_block(hold_bb);
                for root in roots {
                    b.emit(SIRInstruction::Commit(
                        address(root.target, STABLE_REGION),
                        address(root.target, WORKING_REGION),
                        SIROffset::Static(root.access.lsb),
                        root.access.msb - root.access.lsb + 1,
                        Vec::new(),
                    ));
                }
                b.seal_block(SIRTerminator::Jump(next_bb, vec![]));
                b.switch_to_block(next_bb);
            }
        }
        b.seal_block(SIRTerminator::Jump(fast_bb, vec![]));
        b.switch_to_block(fast_bb);
    }

    let mut parsed = Vec::with_capacity(banks.len());
    let mut reset_counts: HashMap<NodeId, usize> = HashMap::default();
    for bank in banks {
        let matched = match_outer_reset(mapped, &bank);
        if let Some((rst, ..)) = &matched {
            *reset_counts.entry(*rst).or_default() += 1;
        }
        parsed.push((bank, matched));
    }

    // Group banks sharing an outer reset disjunct (`>= 2` banks) in
    // descending group-size order.
    let mut shared_resets: Vec<(NodeId, usize)> = reset_counts
        .into_iter()
        .filter(|&(_, count)| count >= 2)
        .collect();
    shared_resets.sort_by_key(|&(rst, count)| (std::cmp::Reverse(count), rst.0));

    let mut ungrouped = Vec::new();
    let mut by_reset: HashMap<NodeId, Vec<_>> = HashMap::default();
    for (bank, matched) in parsed {
        if let Some((rst, inner_en, rst_roots, active_roots)) = matched
            && shared_resets.iter().any(|&(r, _)| r == rst)
        {
            by_reset.entry(rst).or_default().push((
                bank.slot,
                bank.reeval_pending,
                bank.cross_event_pending,
                inner_en,
                rst_roots,
                active_roots,
            ));
        } else {
            ungrouped.push(bank);
        }
    }

    for (rst_cond, _) in shared_resets {
        let Some(group) = by_reset.remove(&rst_cond) else {
            continue;
        };
        let rst_guard = lowerer.lower(b, rst_cond, mapped, lowered);
        let _ = lowerer.take_scheduled_region_insertions();
        let rst_guard = b.normalize_branch_condition(rst_guard);
        let reset_bb = b.new_block();
        let active_bb = b.new_block();
        let done_bb = b.new_block();
        b.seal_block(SIRTerminator::Branch {
            cond: rst_guard,
            true_block: (reset_bb, vec![]),
            false_block: (active_bb, vec![]),
        });

        // Reset arm: every bank in the group writes its reset value.
        b.switch_to_block(reset_bb);
        let mut rst_local = Vec::new();
        for (slot, pending, cross_pending, _, rst_roots, _) in &group {
            emit_bank_stores(
                *slot,
                *pending,
                *cross_pending,
                rst_guard,
                rst_roots,
                mapped,
                lowerer,
                b,
                lowered,
                address,
                &mut rst_local,
            )?;
        }
        for node in rst_local {
            lowered.remove(&node);
        }
        b.seal_block(SIRTerminator::Jump(done_bb, vec![]));

        // Active arm (`rst_cond == 0`): test only each bank's inner enable,
        // factoring shared clock-enable conjuncts.
        b.switch_to_block(active_bb);
        let mut active_local = Vec::new();
        let active_banks: Vec<_> = group
            .into_iter()
            .map(
                |(slot, pending, cross_pending, inner_en, _, active_roots)| {
                    let mut visited = HashSet::default();
                    let mut conds = Vec::new();
                    collect_conjuncts(mapped, inner_en, &mut visited, &mut conds);
                    (slot, pending, cross_pending, conds, active_roots)
                },
            )
            .collect();
        emit_conjunct_factored_banks(
            active_banks,
            mapped,
            lowerer,
            b,
            lowered,
            address,
            &mut active_local,
        )?;
        for node in active_local {
            lowered.remove(&node);
        }
        b.seal_block(SIRTerminator::Jump(done_bb, vec![]));
        b.switch_to_block(done_bb);
    }

    if !ungrouped.is_empty() {
        let mut top_local = Vec::new();
        let other_banks: Vec<_> = ungrouped
            .into_iter()
            .map(|bank| {
                let mut visited = HashSet::default();
                let mut conds = Vec::new();
                collect_conjuncts(mapped, bank.condition, &mut visited, &mut conds);
                (
                    bank.slot,
                    bank.reeval_pending,
                    bank.cross_event_pending,
                    conds,
                    bank.roots,
                )
            })
            .collect();
        emit_conjunct_factored_banks(
            other_banks,
            mapped,
            lowerer,
            b,
            lowered,
            address,
            &mut top_local,
        )?;
        // Top-level insertions remain valid for subsequent ports in the same block.
        let _ = top_local;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use celox_design::BitAccess;

    fn input(arena: &mut SLTNodeArena<u32>, variable: u32, width: usize) -> NodeId {
        arena
            .alloc(SLTNode::Input {
                variable,
                access: BitAccess::new(0, width - 1),
                index: Vec::new(),
                signed: false,
            })
            .unwrap()
    }

    #[test]
    fn interleaved_registers_share_a_selector_in_a_mixed_sample() {
        let mut arena = SLTNodeArena::new();
        let cond = input(&mut arena, 0, 1);
        let [a, b, c] = [1, 2, 3].map(|id| input(&mut arena, id, 8));
        let narrow = input(&mut arena, 4, 3);
        let mut mux = |then_expr, else_expr| {
            arena
                .alloc(SLTNode::Mux {
                    cond,
                    then_expr,
                    else_expr,
                })
                .unwrap()
        };
        let root = |target, value| ValueRoot {
            enable: None,
            target,
            value,
            access: BitAccess::new(0, 7),
        };
        let form = NextStateForm {
            roots: vec![
                root(10, mux(narrow, b)),
                root(11, c),
                root(12, mux(b, narrow)),
                root(13, a),
            ],
            ports: Vec::new(),
        };
        let address = |id, region| region * 100 + id;
        let (unit, captures) = sample_transition(
            &arena,
            &form,
            address,
            &HashMap::default(),
            &HashSet::from_iter([13]),
        )
        .unwrap();
        unit.verify();
        assert_eq!(captures.len(), 1);
        let writes: Vec<_> = unit
            .blocks
            .values()
            .map(|block| {
                block
                    .instructions
                    .iter()
                    .filter_map(|ins| match ins {
                        SIRInstruction::Store(addr, ..) => Some(*addr),
                        _ => None,
                    })
                    .collect::<Vec<_>>()
            })
            .collect();
        let bank = [address(10, WORKING_REGION), address(12, WORKING_REGION)];
        assert_eq!(
            writes
                .iter()
                .filter(|block| block.as_slice() == bank)
                .count(),
            2
        );
    }

    #[test]
    fn split_reset_bank_stages_held_values_under_its_inner_enable() {
        let mut dag = SLTNodeArena::new();
        let reset = input(&mut dag, 0, 1);
        let disable = input(&mut dag, 1, 1);
        let data = input(&mut dag, 2, 3);
        let cleared = input(&mut dag, 3, 8);
        let mut form = NextStateForm::default();
        for target in [4, 5] {
            let old = input(&mut dag, target, 8);
            let next = dag
                .alloc(SLTNode::Mux {
                    cond: disable,
                    then_expr: old,
                    else_expr: data,
                })
                .unwrap();
            let value = dag
                .alloc(SLTNode::Mux {
                    cond: reset,
                    then_expr: cleared,
                    else_expr: next,
                })
                .unwrap();
            form.roots.push(ValueRoot {
                enable: None,
                target,
                access: BitAccess::new(0, 7),
                value,
            });
        }
        let address = |id, region| region * 100 + id;
        let unit = lower_transition(
            &dag,
            &form,
            Publication::Deferred,
            false,
            address,
            &HashMap::default(),
        )
        .unwrap();
        unit.verify();
        assert!(unit.blocks.values().all(|b| {
            !b.instructions
                .iter()
                .any(|i| matches!(i, SIRInstruction::Mux(..)))
        }));
        let staged: Vec<_> = unit
            .blocks
            .values()
            .filter_map(|b| {
                let copies: Vec<_> = b
                    .instructions
                    .iter()
                    .filter_map(|i| match i {
                        SIRInstruction::Commit(src, dst, SIROffset::Static(0), 8, _) => {
                            Some((*src, *dst))
                        }
                        _ => None,
                    })
                    .collect();
                (!copies.is_empty()).then_some(copies)
            })
            .collect();
        assert_eq!(
            staged,
            [vec![
                (4, address(4, WORKING_REGION)),
                (5, address(5, WORKING_REGION))
            ]]
        );
    }

    #[test]
    fn shared_enable_widens_the_active_value_before_storing() {
        let mut arena = SLTNodeArena::new();
        let cond = input(&mut arena, 0, 1);
        let data = input(&mut arena, 1, 32);
        let hold = input(&mut arena, 2, 64);
        let mux = arena
            .alloc(SLTNode::Mux {
                cond,
                then_expr: data,
                else_expr: hold,
            })
            .unwrap();
        let form = NextStateForm {
            roots: vec![ValueRoot {
                enable: None,
                target: 2,
                access: BitAccess::new(0, 63),
                value: mux,
            }],
            ports: Vec::new(),
        };
        for publication in [Publication::Direct, Publication::Deferred] {
            let unit = lower_transition(
                &arena,
                &form,
                publication,
                false,
                |id, region| region * 100 + id,
                &HashMap::default(),
            )
            .unwrap();
            unit.verify();
        }
    }

    #[test]
    fn overlapping_writes_and_captured_values_keep_their_positions() {
        let mut order = std::array::from_fn::<_, 8, _>(|index| Write {
            index,
            value: NodeId(index),
        });
        let slots = [0, 1, 2, 3, 3, 5, 6, 7];
        let guards = [0, 1, 0, 0, 1, 0, 1, 0];
        group_staged_roots(
            &mut order,
            |i| slots[i],
            |i| i == 6,
            |w| Some(NodeId(guards[w.index])),
        );
        assert_eq!(order.map(|w| w.index), [0, 2, 1, 3, 4, 5, 6, 7]);
    }

    #[test]
    fn deferred_banks_factor_shared_reset_and_clock_enable() {
        use super::super::WriteEnable;
        use celox_design::BinaryOp;

        let mut dag = SLTNodeArena::new();
        let rst = input(&mut dag, 0, 1);
        let clken = input(&mut dag, 1, 1);
        let en_a = input(&mut dag, 2, 1);
        let en_b = input(&mut dag, 3, 1);
        let din_a = input(&mut dag, 4, 32);
        let din_b = input(&mut dag, 5, 32);
        let zero = dag
            .alloc(SLTNode::Constant(
                Default::default(),
                Default::default(),
                32,
                false,
            ))
            .unwrap();

        let clken_a = dag
            .alloc(SLTNode::Binary(clken, BinaryOp::And, en_a))
            .unwrap();
        let clken_b = dag
            .alloc(SLTNode::Binary(clken, BinaryOp::And, en_b))
            .unwrap();
        let cond_a = dag
            .alloc(SLTNode::Binary(rst, BinaryOp::LogicOr, clken_a))
            .unwrap();
        let cond_b = dag
            .alloc(SLTNode::Binary(rst, BinaryOp::LogicOr, clken_b))
            .unwrap();
        let data_a = dag
            .alloc(SLTNode::Mux {
                cond: rst,
                then_expr: zero,
                else_expr: din_a,
            })
            .unwrap();
        let data_b = dag
            .alloc(SLTNode::Mux {
                cond: rst,
                then_expr: zero,
                else_expr: din_b,
            })
            .unwrap();

        let form = NextStateForm {
            roots: vec![
                ValueRoot {
                    target: 10,
                    access: BitAccess::new(0, 31),
                    value: data_a,
                    enable: Some(WriteEnable {
                        slot: 100,
                        condition: cond_a,
                        data: data_a,
                        reeval_pending: None,
                        cross_event_pending: None,
                    }),
                },
                ValueRoot {
                    target: 11,
                    access: BitAccess::new(0, 31),
                    value: data_b,
                    enable: Some(WriteEnable {
                        slot: 101,
                        condition: cond_b,
                        data: data_b,
                        reeval_pending: None,
                        cross_event_pending: None,
                    }),
                },
            ],
            ports: Vec::new(),
        };
        let address = |id, region| region * 1000 + id;
        let unit = lower_transition(
            &dag,
            &form,
            Publication::Deferred,
            false,
            address,
            &HashMap::default(),
        )
        .unwrap();
        unit.verify();
        // Reset muxes must be eliminated by the shared outer reset branch, and
        // `rst` and `clken` must each be loaded only once across both banks.
        assert!(unit.blocks.values().all(|b| {
            !b.instructions
                .iter()
                .any(|i| matches!(i, SIRInstruction::Mux(..)))
        }));
        let load_count = |var: u32| {
            unit.blocks
                .values()
                .flat_map(|b| &b.instructions)
                .filter(|i| matches!(i, SIRInstruction::Load(_, addr, ..) if *addr == address(var, STABLE_REGION)))
                .count()
        };
        assert_eq!(load_count(0), 1, "shared reset must load once");
        assert_eq!(load_count(1), 1, "shared clken must load once");
    }

    #[test]
    fn deferred_banks_reeval_pending_stages_hold_values_and_dedups_dag_conjuncts() {
        use super::super::WriteEnable;
        use celox_design::BinaryOp;

        let mut dag = SLTNodeArena::new();
        let mut cond = input(&mut dag, 0, 1);
        // Build a 35-level shared `t = t && t` DAG (2^35 tree paths, 36 nodes).
        for _ in 0..35 {
            cond = dag
                .alloc(SLTNode::Binary(cond, BinaryOp::LogicAnd, cond))
                .unwrap();
        }
        let din = input(&mut dag, 1, 64);
        let form = NextStateForm {
            roots: vec![ValueRoot {
                target: 10,
                access: BitAccess::new(0, 63),
                value: din,
                enable: Some(WriteEnable {
                    slot: 100,
                    condition: cond,
                    data: din,
                    reeval_pending: Some(200),
                    cross_event_pending: None,
                }),
            }],
            ports: Vec::new(),
        };
        let address = |id, region| region * 1000 + id;
        let unit = lower_transition(
            &dag,
            &form,
            Publication::Deferred,
            false,
            address,
            &HashMap::default(),
        )
        .unwrap();
        unit.verify();
        // Must load the shared pending flag and emit a STABLE -> WORKING commit
        // for the re-evaluation hold path, plus store 1 into pending on write.
        let has_pending_load = unit.blocks.values().flat_map(|b| &b.instructions).any(|i| {
            matches!(i, SIRInstruction::Load(_, addr, ..) if *addr == address(200, WORKING_REGION))
        });
        let has_pending_store = unit.blocks.values().flat_map(|b| &b.instructions).any(|i| {
            matches!(i, SIRInstruction::Store(addr, ..) if *addr == address(200, WORKING_REGION))
        });
        let has_hold_commit = unit.blocks.values().flat_map(|b| &b.instructions).any(|i| {
            matches!(
                i,
                SIRInstruction::Commit(src, dst, SIROffset::Static(0), 64, _)
                    if *src == address(10, STABLE_REGION) && *dst == address(10, WORKING_REGION)
            )
        });
        assert!(has_pending_load);
        assert!(has_pending_store);
        assert!(has_hold_commit);
    }
}
