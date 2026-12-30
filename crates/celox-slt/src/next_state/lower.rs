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
    let empty = HashSet::default();
    Ok(lower_edge(
        dag,
        form,
        publication,
        four_state,
        address,
        element_widths,
        (&empty, &empty, &empty),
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
    let empty = HashSet::default();
    let (unit, samples, _) = lower_edge(
        dag,
        form,
        Publication::Deferred,
        false,
        address,
        element_widths,
        (captured, unchanged, &empty),
    )?;
    Ok((unit, samples))
}

/// Like [`sample_enabled_transition`], additionally allowing eligible
/// `direct_candidates` (subset of `unchanged` not read by `apply`) to be
/// written directly to `STABLE_REGION` in levelized reverse-topological order
/// after all non-direct reads complete. Returns the emitted direct targets so
/// the caller can drop their now-redundant `Publish` commits.
pub fn sample_direct_transition<
    A: Copy + Eq + Hash + Debug + Display,
    B: Copy + Eq + Hash + Debug + Display,
>(
    dag: &SLTNodeArena<A>,
    form: &NextStateForm<A>,
    address: impl Fn(A, u32) -> B,
    element_widths: &HashMap<A, usize>,
    captured: &HashSet<A>,
    unchanged: &HashSet<A>,
    direct_candidates: &HashSet<A>,
) -> Result<(ExecutionUnit<B>, Vec<SampledStore<B>>, HashSet<A>), String> {
    lower_edge(
        dag,
        form,
        Publication::Deferred,
        false,
        address,
        element_widths,
        (captured, unchanged, direct_candidates),
    )
}

fn lower_edge<A: Copy + Eq + Hash + Debug + Display, B: Copy + Eq + Hash + Debug + Display>(
    dag: &SLTNodeArena<A>,
    form: &NextStateForm<A>,
    publication: Publication,
    four_state: bool,
    address: impl Fn(A, u32) -> B,
    element_widths: &HashMap<A, usize>,
    (captured, unchanged, direct_candidates): (&HashSet<A>, &HashSet<A>, &HashSet<A>),
) -> Result<(ExecutionUnit<B>, Vec<SampledStore<B>>, HashSet<A>), String> {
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
    let has_fold = mapped
        .iter()
        .any(|node| matches!(node, SLTNode::ForFold { .. } | SLTNode::ForFoldGroup { .. }));
    let has_capture = mapped
        .iter()
        .any(|node| matches!(node, SLTNode::Capture { .. }));
    let stream = publication == Publication::Deferred && !has_fold;

    // Two-state `Publication::Direct` without folds or captures can stream
    // acyclic unique scalar roots straight to `STABLE_REGION` in levelized
    // reverse-topological order (with outer reset splitting and
    // conjunct-factored enable guards) after evaluating cyclic roots and RAM
    // port operands, avoiding full-clock SSA register spills and unconditional
    // stores on disabled registers.
    if publication == Publication::Direct
        && !four_state
        && join.is_none()
        && !has_fold
        && !has_capture
        && form.roots.len() >= 2
    {
        let (root_nodes, rest) = mapped_nodes.split_at(form.roots.len());
        let port_nodes = &rest[..form.ports.len() * 3];
        let mut target_counts: HashMap<A, usize> = HashMap::default();
        for root in &form.roots {
            *target_counts.entry(root.target).or_default() += 1;
        }
        let port_arrays: HashSet<A> = form.ports.iter().map(|p| p.array).collect();
        let eligible: Vec<usize> = (0..form.roots.len())
            .filter(|&i| {
                let t = form.roots[i].target;
                target_counts[&t] == 1 && !port_arrays.contains(&t)
            })
            .collect();
        let (levels, is_direct) = plan_direct_levels(form, root_nodes, &mapped, &stable, &eligible);
        if !levels.is_empty() {
            // Phase 1: evaluate cyclic/duplicate roots and RAM port operands
            // against pre-edge STABLE state before any STABLE store occurs.
            let mut buffered_roots = Vec::new();
            for (i, &node) in root_nodes.iter().enumerate() {
                if !is_direct[i] {
                    let val = lowerer.lower(&mut b, node, &mapped, &mut lowered);
                    buffered_roots.push((i, val));
                }
            }
            let mut buffered_ports = Vec::with_capacity(form.ports.len());
            for (i, &[index_n, value_n, guard_n]) in
                port_nodes.as_chunks::<3>().0.iter().enumerate()
            {
                let index = lowerer.lower(&mut b, index_n, &mapped, &mut lowered);
                let value = lowerer.lower(&mut b, value_n, &mapped, &mut lowered);
                let guard = lowerer.lower(&mut b, guard_n, &mapped, &mut lowered);
                buffered_ports.push((i, index, value, guard));
            }
            // Phase 2: emit acyclic unique roots directly to STABLE in
            // levelized reverse-topological order.
            emit_direct_stable_levels(
                &levels,
                form,
                dag,
                root_nodes,
                &mapped,
                &mut lowerer,
                &mut b,
                &mut lowered,
                &address,
            )?;
            // Phase 3: store buffered cyclic/duplicate roots and RAM ports in
            // original order.
            for (i, value) in buffered_roots {
                let root = &form.roots[i];
                let store = root_store(&b, root, address(root.target, STABLE_REGION), value)?;
                b.emit(store);
            }
            for (i, index, value, guard) in buffered_ports {
                let port = &form.ports[i];
                let store = SIRInstruction::Store(
                    address(port.array, STABLE_REGION),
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
                );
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
            b.seal_block(SIRTerminator::Return);
            let (blocks, register_map, _) = b.drain();
            return Ok((
                ExecutionUnit {
                    entry_block_id: BlockId(0),
                    blocks,
                    register_map,
                },
                Vec::new(),
                HashSet::default(),
            ));
        }
    }

    if !stream {
        let mut ordered = mapped_nodes[..form.roots.len() + 3 * form.ports.len()].to_vec();
        ordered.sort_unstable_by_key(|node| node.0);
        ordered.dedup();
        for node in ordered {
            lowerer.lower(&mut b, node, &mapped, &mut lowered);
        }
    }
    let (root_nodes, port_nodes) = mapped_nodes.split_at(form.roots.len());
    let (direct_levels, is_direct_root) =
        if stream && !four_state && join.is_none() && !has_capture && !direct_candidates.is_empty()
        {
            let port_arrays: HashSet<A> = form.ports.iter().map(|p| p.array).collect();
            let eligible: Vec<usize> = (0..form.roots.len())
                .filter(|&i| {
                    let r = &form.roots[i];
                    !deferred_bank(r)
                        && direct_candidates.contains(&r.target)
                        && !port_arrays.contains(&r.target)
                })
                .collect();
            plan_direct_levels(form, root_nodes, &mapped, &stable, &eligible)
        } else {
            (Vec::new(), vec![false; form.roots.len()])
        };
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
        .filter(|(index, _)| !deferred_bank(&form.roots[*index]) && !is_direct_root[*index])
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
                    event_pending_write: enable.event_pending_write,
                    cross_event_checks: enable.cross_event_checks.clone(),
                    roots: Vec::new(),
                });
                banks.len() - 1
            });
            debug_assert_eq!(banks[index].reeval_pending, enable.reeval_pending);
            debug_assert_eq!(banks[index].event_pending_write, enable.event_pending_write);
            debug_assert_eq!(banks[index].cross_event_checks, enable.cross_event_checks);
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
    let mut emitted_direct = HashSet::default();
    if !direct_levels.is_empty() {
        emit_direct_stable_levels(
            &direct_levels,
            form,
            dag,
            root_nodes,
            &mapped,
            &mut lowerer,
            &mut b,
            &mut lowered,
            &address,
        )?;
        for level in &direct_levels {
            for &idx in level {
                emitted_direct.insert(form.roots[idx].target);
            }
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
        emitted_direct,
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
    event_pending_write: Option<A>,
    cross_event_checks: Vec<A>,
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
    event_pending_write: Option<A>,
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
    if let Some(ev_flag) = event_pending_write
        && ev_flag != slot
        && Some(ev_flag) != reeval_pending
    {
        b.emit(SIRInstruction::Store(
            address(ev_flag, WORKING_REGION),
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

    // Re-evaluation guard: when another event in a shared-target component OR
    // this graph epoch itself already staged an unpublished write (e.g. via a
    // `#0` loop), stage current stable values into working storage before
    // re-evaluating so any hold edge (`en == 0`) publishes its sampled hold
    // value over the earlier staged write. Combining the epoch flag and other
    // events' flags into one cold branch keeps the hot path to a single check
    // while avoiding false triggers across distinct epochs of the same event.
    #[allow(clippy::type_complexity)]
    let mut guard_groups: Vec<(Vec<A>, Vec<&ValueRoot<A>>)> = Vec::new();
    let mut guard_indices: HashMap<Vec<A>, usize> = HashMap::default();
    for bank in &banks {
        let mut checks = bank.cross_event_checks.clone();
        if let Some(local) = bank.reeval_pending
            && !checks.contains(&local)
        {
            checks.push(local);
        }
        if !checks.is_empty() {
            let idx = *guard_indices.entry(checks.clone()).or_insert_with(|| {
                guard_groups.push((checks, Vec::new()));
                guard_groups.len() - 1
            });
            guard_groups[idx]
                .1
                .extend(bank.roots.iter().map(|&(root, _)| root));
        }
    }
    for (checks, roots) in guard_groups {
        let mut any_pending = None;
        for flag in checks {
            let f_addr = address(flag, WORKING_REGION);
            let f_val = b.alloc_bit(1, false);
            b.emit(SIRInstruction::Load(f_val, f_addr, SIROffset::Static(0), 1));
            any_pending = Some(match any_pending {
                None => f_val,
                Some(prev) => {
                    let combined = b.alloc_bit(1, false);
                    b.emit(SIRInstruction::Binary(
                        combined,
                        prev,
                        celox_design::BinaryOp::Or,
                        f_val,
                    ));
                    combined
                }
            });
        }
        if let Some(cond) = any_pending {
            let reeval_bb = b.new_block();
            let fast_bb = b.new_block();
            b.seal_block(SIRTerminator::Branch {
                cond,
                true_block: (reeval_bb, vec![]),
                false_block: (fast_bb, vec![]),
            });
            b.switch_to_block(reeval_bb);
            for root in roots {
                b.emit(SIRInstruction::Commit(
                    address(root.target, STABLE_REGION),
                    address(root.target, WORKING_REGION),
                    SIROffset::Static(root.access.lsb),
                    root.access.msb - root.access.lsb + 1,
                    Vec::new(),
                ));
            }
            b.seal_block(SIRTerminator::Jump(fast_bb, vec![]));
            b.switch_to_block(fast_bb);
        }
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
                bank.event_pending_write,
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
                    bank.event_pending_write,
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

/// Partition `eligible` roots into independent reverse-topological levels so
/// each level can write directly to `STABLE_REGION` before any earlier level
/// (or non-direct Phase 1 evaluation) is overwritten.
fn plan_direct_levels<A: Copy + Eq + Hash, B: Copy + Eq + Hash>(
    form: &NextStateForm<A>,
    root_nodes: &[NodeId],
    mapped: &SLTNodeArena<B>,
    stable: &impl Fn(&A) -> B,
    eligible: &[usize],
) -> (Vec<Vec<usize>>, Vec<bool>) {
    let n = eligible.len();
    let mut is_direct = vec![false; form.roots.len()];
    if n == 0 {
        return (Vec::new(), is_direct);
    }
    let mut target_to_pos: HashMap<B, usize> =
        HashMap::with_capacity_and_hasher(n, Default::default());
    for (pos, &root_idx) in eligible.iter().enumerate() {
        target_to_pos.insert(stable(&form.roots[root_idx].target), pos);
    }
    let mut reads: Vec<Vec<usize>> = vec![Vec::new(); n];
    let mut in_deg: Vec<usize> = vec![0; n];
    let mut seen_nodes: HashSet<NodeId> = HashSet::default();
    let mut stack: Vec<NodeId> = Vec::new();
    for (u, &root_idx) in eligible.iter().enumerate() {
        seen_nodes.clear();
        stack.clear();
        stack.push(root_nodes[root_idx]);
        let mut deps = Vec::new();
        while let Some(cur) = stack.pop() {
            if !seen_nodes.insert(cur) {
                continue;
            }
            match mapped.get(cur) {
                SLTNode::Input {
                    variable, index, ..
                } => {
                    if let Some(&v) = target_to_pos.get(variable)
                        && v != u
                    {
                        deps.push(v);
                    }
                    for entry in index {
                        stack.push(entry.node);
                    }
                }
                SLTNode::Constant(..) => {}
                SLTNode::Binary(l, _, r) => {
                    stack.push(*l);
                    stack.push(*r);
                }
                SLTNode::Unary(_, inner)
                | SLTNode::Slice { expr: inner, .. }
                | SLTNode::Capture { expr: inner, .. } => stack.push(*inner),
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
                SLTNode::ForFold { .. } | SLTNode::ForFoldGroup { .. } => {}
            }
        }
        if !deps.is_empty() {
            deps.sort_unstable();
            deps.dedup();
            for &v in &deps {
                in_deg[v] += 1;
            }
            reads[u] = deps;
        }
    }

    let mut ready: Vec<usize> = (0..n).filter(|&p| in_deg[p] == 0).collect();
    let mut levels: Vec<Vec<usize>> = Vec::new();
    while !ready.is_empty() {
        let level_pos = std::mem::take(&mut ready);
        let mut level_roots = Vec::with_capacity(level_pos.len());
        for &u in &level_pos {
            let root_idx = eligible[u];
            is_direct[root_idx] = true;
            level_roots.push(root_idx);
            for &v in &reads[u] {
                in_deg[v] -= 1;
                if in_deg[v] == 0 {
                    ready.push(v);
                }
            }
        }
        levels.push(level_roots);
    }
    (levels, is_direct)
}

fn strip_two_state_wrappers<B: Hash + Eq + Clone>(
    arena: &SLTNodeArena<B>,
    mut node: NodeId,
) -> NodeId {
    loop {
        match *arena.get(node) {
            SLTNode::Unary(celox_design::UnaryOp::Ident | celox_design::UnaryOp::ToTwoState, n) => {
                node = n;
            }
            SLTNode::Slice { expr, access }
                if access.lsb == 0 && arena.node_width(expr) == Some(access.msb + 1) =>
            {
                node = expr;
            }
            SLTNode::Mux {
                cond, then_expr, ..
            } if is_two_state_tautology_cond(arena, cond) => {
                node = then_expr;
            }
            _ => return node,
        }
    }
}

fn is_two_state_tautology_cond<B: Hash + Eq + Clone>(
    arena: &SLTNodeArena<B>,
    node: NodeId,
) -> bool {
    let mut cur = node;
    while let SLTNode::Unary(celox_design::UnaryOp::Ident | celox_design::UnaryOp::ToTwoState, n) =
        *arena.get(cur)
    {
        cur = n;
    }
    if let SLTNode::Binary(l, celox_design::BinaryOp::Or | celox_design::BinaryOp::LogicOr, r) =
        *arena.get(cur)
    {
        let strip = |mut x: NodeId| {
            while let SLTNode::Unary(
                celox_design::UnaryOp::Ident | celox_design::UnaryOp::ToTwoState,
                n,
            ) = *arena.get(x)
            {
                x = n;
            }
            x
        };
        let (l, r) = (strip(l), strip(r));
        let is_not = |a: NodeId, b: NodeId| {
            arena.node_width(b) == Some(1)
                && matches!(
                    *arena.get(a),
                    SLTNode::Unary(
                        celox_design::UnaryOp::LogicNot | celox_design::UnaryOp::BitNot,
                        inner
                    ) if strip(inner) == b
                )
        };
        return is_not(l, r) || is_not(r, l);
    }
    false
}

fn const_u64_two_state<B: Hash + Eq + Clone>(arena: &SLTNodeArena<B>, node: NodeId) -> Option<u64> {
    let node = strip_two_state_wrappers(arena, node);
    match arena.get(node) {
        SLTNode::Constant(v, m, ..) if m.bits() == 0 => u64::try_from(v).ok(),
        _ => None,
    }
}

fn zero_ext_bit<B: Hash + Eq + Clone>(arena: &SLTNodeArena<B>, node: NodeId) -> Option<NodeId> {
    let node = strip_two_state_wrappers(arena, node);
    if arena.node_width(node) == Some(1) {
        return Some(node);
    }
    if let SLTNode::Concat(parts) = arena.get(node)
        && let Some((&(last, last_w), prefix)) = parts.split_last()
        && last_w == 1
        && arena.node_width(last) == Some(1)
        && prefix
            .iter()
            .all(|&(p, _)| const_u64_two_state(arena, p) == Some(0))
    {
        return Some(last);
    }
    None
}

/// Normalize a two-state boolean condition to `(base, polarity)` so equivalent
/// reset checks (`!rst_l`, `rst_l == 0`, `{31'b0, rst_l} == 0`) unify.
fn canonical_bool_cond<B: Hash + Eq + Clone>(
    arena: &SLTNodeArena<B>,
    mut node: NodeId,
    mut polarity: bool,
) -> (NodeId, bool) {
    for _ in 0..8 {
        node = strip_two_state_wrappers(arena, node);
        match *arena.get(node) {
            SLTNode::Unary(
                celox_design::UnaryOp::LogicNot | celox_design::UnaryOp::BitNot,
                inner,
            ) if arena.node_width(inner) == Some(1) => {
                node = inner;
                polarity = !polarity;
            }
            SLTNode::Binary(
                l,
                op @ (celox_design::BinaryOp::Eq
                | celox_design::BinaryOp::EqCase
                | celox_design::BinaryOp::Ne
                | celox_design::BinaryOp::NeCase),
                r,
            ) => {
                let is_eq = matches!(
                    op,
                    celox_design::BinaryOp::Eq | celox_design::BinaryOp::EqCase
                );
                let signed_ext_mismatch = arena.node_width(l) != arena.node_width(r)
                    && crate::lower::bound_signed(l, arena)
                    && crate::lower::bound_signed(r, arena);
                let mut matched = false;
                if !signed_ext_mismatch {
                    for (c_node, b_node) in [(l, r), (r, l)] {
                        if let (Some(cval @ (0 | 1)), Some(bit)) = (
                            const_u64_two_state(arena, c_node),
                            zero_ext_bit(arena, b_node),
                        ) {
                            if (cval == 0) == is_eq {
                                polarity = !polarity;
                            }
                            node = bit;
                            matched = true;
                            break;
                        }
                    }
                }
                if !matched {
                    break;
                }
            }
            _ => break,
        }
    }
    (node, polarity)
}

fn collect_direct_conjuncts<B: Hash + Eq + Clone>(
    arena: &SLTNodeArena<B>,
    node: NodeId,
    polarity: bool,
    visited: &mut HashSet<(NodeId, bool)>,
    out: &mut Vec<(NodeId, bool)>,
) {
    let (base, pol) = canonical_bool_cond(arena, node, polarity);
    if !visited.insert((base, pol)) {
        return;
    }
    if pol {
        match *arena.get(base) {
            SLTNode::Binary(l, celox_design::BinaryOp::LogicAnd, r) => {
                collect_direct_conjuncts(arena, l, true, visited, out);
                collect_direct_conjuncts(arena, r, true, visited, out);
                return;
            }
            SLTNode::Binary(l, celox_design::BinaryOp::And, r)
                if arena.node_width(l) == Some(1) && arena.node_width(r) == Some(1) =>
            {
                collect_direct_conjuncts(arena, l, true, visited, out);
                collect_direct_conjuncts(arena, r, true, visited, out);
                return;
            }
            _ => {}
        }
    }
    out.push((base, pol));
}

fn direct_feedback_arm<B: Clone + Eq + Hash>(
    arena: &SLTNodeArena<B>,
    node: NodeId,
    target: B,
    range: celox_design::BitAccess,
) -> Option<(NodeId, bool, NodeId)> {
    let node = strip_two_state_wrappers(arena, node);
    let SLTNode::Mux {
        cond,
        then_expr,
        else_expr,
    } = *arena.get(node)
    else {
        return None;
    };
    let holds = |n: NodeId| {
        matches!(
            arena.get(strip_two_state_wrappers(arena, n)),
            SLTNode::Input {
                variable,
                access,
                index,
                ..
            } if *variable == target && *access == range && index.is_empty()
        )
    };
    if holds(else_expr) {
        Some((cond, true, then_expr))
    } else if holds(then_expr) {
        Some((cond, false, else_expr))
    } else {
        None
    }
}

fn is_trivial_direct_value<B: Hash + Eq + Clone>(arena: &SLTNodeArena<B>, node: NodeId) -> bool {
    matches!(
        arena.get(strip_two_state_wrappers(arena, node)),
        SLTNode::Input { index, .. } if index.is_empty()
    ) || matches!(
        arena.get(strip_two_state_wrappers(arena, node)),
        SLTNode::Constant(..)
    )
}

#[allow(clippy::too_many_arguments)]
fn emit_direct_conjunct_banks<A: Copy + Eq + Hash, B: Copy + Eq + Hash + Debug + Display>(
    banks: Vec<(Vec<(NodeId, bool)>, Vec<(usize, NodeId)>)>,
    form: &NextStateForm<A>,
    dag: &SLTNodeArena<A>,
    mapped: &SLTNodeArena<B>,
    lowerer: &mut SLTToSIRLowerer,
    b: &mut SIRBuilder<B>,
    lowered: &mut HashMap<NodeId, RegisterId>,
    address: &impl Fn(A, u32) -> B,
    outer_local: &mut Vec<NodeId>,
) -> Result<(), String> {
    let mut remaining = banks;
    while !remaining.is_empty() {
        let mut counts: HashMap<(NodeId, bool), usize> = HashMap::default();
        for (conds, _) in &remaining {
            for &c in conds {
                *counts.entry(c).or_default() += 1;
            }
        }
        let best = counts
            .into_iter()
            .filter(|&(_, count)| count >= 2)
            .max_by_key(|&((c, pol), count)| (count, std::cmp::Reverse(c.0), pol));
        let Some((shared, _)) = best else {
            break;
        };
        let (mut grouped, rest): (Vec<_>, Vec<_>) = remaining
            .into_iter()
            .partition(|(conds, _)| conds.contains(&shared));
        remaining = rest;

        let cond_val = lowerer.lower(b, shared.0, mapped, lowered);
        outer_local.extend(lowerer.take_scheduled_region_insertions());
        let cond_bit = b.normalize_branch_condition(cond_val);
        let active = b.new_block();
        let done = b.new_block();
        let (true_bb, false_bb) = if shared.1 {
            (active, done)
        } else {
            (done, active)
        };
        b.seal_block(SIRTerminator::Branch {
            cond: cond_bit,
            true_block: (true_bb, vec![]),
            false_block: (false_bb, vec![]),
        });
        b.switch_to_block(active);
        let mut arm_local = Vec::new();
        let mut nested = Vec::new();
        for (mut conds, roots) in grouped.drain(..) {
            conds.retain(|&c| c != shared);
            if conds.is_empty() {
                for (root_idx, data) in roots {
                    let root = &form.roots[root_idx];
                    let value = lowerer.lower(b, data, mapped, lowered);
                    let value = lowerer.cast_reg_width(b, value, crate::get_width(root.value, dag));
                    b.emit(root_store(
                        b,
                        root,
                        address(root.target, STABLE_REGION),
                        value,
                    )?);
                    arm_local.extend(lowerer.take_scheduled_region_insertions());
                }
            } else {
                nested.push((conds, roots));
            }
        }
        if !nested.is_empty() {
            emit_direct_conjunct_banks(
                nested,
                form,
                dag,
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

    for (conds, roots) in remaining {
        if let [(base, pol)] = conds.as_slice() {
            let cond_val = lowerer.lower(b, *base, mapped, lowered);
            outer_local.extend(lowerer.take_scheduled_region_insertions());
            let cond_bit = b.normalize_branch_condition(cond_val);
            let write = b.new_block();
            let next = b.new_block();
            let (true_bb, false_bb) = if *pol { (write, next) } else { (next, write) };
            b.seal_block(SIRTerminator::Branch {
                cond: cond_bit,
                true_block: (true_bb, vec![]),
                false_block: (false_bb, vec![]),
            });
            b.switch_to_block(write);
            let mut arm_local = Vec::new();
            for (root_idx, data) in roots {
                let root = &form.roots[root_idx];
                let value = lowerer.lower(b, data, mapped, lowered);
                let value = lowerer.cast_reg_width(b, value, crate::get_width(root.value, dag));
                b.emit(root_store(
                    b,
                    root,
                    address(root.target, STABLE_REGION),
                    value,
                )?);
                arm_local.extend(lowerer.take_scheduled_region_insertions());
            }
            for node in arm_local {
                lowered.remove(&node);
            }
            b.seal_block(SIRTerminator::Jump(next, vec![]));
            b.switch_to_block(next);
            continue;
        }
        let mut guard = None;
        for (base, pol) in conds {
            let v = lowerer.lower(b, base, mapped, lowered);
            outer_local.extend(lowerer.take_scheduled_region_insertions());
            let mut bit = b.normalize_branch_condition(v);
            if !pol {
                let inv = b.alloc_bit(1, false);
                b.emit(SIRInstruction::Unary(
                    inv,
                    celox_sir::UnaryOp::LogicNot,
                    bit,
                ));
                bit = inv;
            }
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
            for (root_idx, data) in roots {
                let root = &form.roots[root_idx];
                let value = lowerer.lower(b, data, mapped, lowered);
                let value = lowerer.cast_reg_width(b, value, crate::get_width(root.value, dag));
                b.emit(root_store(
                    b,
                    root,
                    address(root.target, STABLE_REGION),
                    value,
                )?);
                arm_local.extend(lowerer.take_scheduled_region_insertions());
            }
            for node in arm_local {
                lowered.remove(&node);
            }
            b.seal_block(SIRTerminator::Jump(next, vec![]));
            b.switch_to_block(next);
        } else {
            for (root_idx, data) in roots {
                let root = &form.roots[root_idx];
                let value = lowerer.lower(b, data, mapped, lowered);
                let value = lowerer.cast_reg_width(b, value, crate::get_width(root.value, dag));
                b.emit(root_store(
                    b,
                    root,
                    address(root.target, STABLE_REGION),
                    value,
                )?);
                outer_local.extend(lowerer.take_scheduled_region_insertions());
            }
        }
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn emit_direct_level<A: Copy + Eq + Hash, B: Copy + Eq + Hash + Debug + Display>(
    level: &[usize],
    form: &NextStateForm<A>,
    dag: &SLTNodeArena<A>,
    root_nodes: &[NodeId],
    mapped: &SLTNodeArena<B>,
    lowerer: &mut SLTToSIRLowerer,
    b: &mut SIRBuilder<B>,
    lowered: &mut HashMap<NodeId, RegisterId>,
    address: &impl Fn(A, u32) -> B,
    specialized: Option<(NodeId, bool)>,
    level_local: &mut Vec<NodeId>,
) -> Result<(), String> {
    let mut unconditional: Vec<(usize, NodeId)> = Vec::new();
    let mut grouped: Vec<(Vec<(NodeId, bool)>, Vec<(usize, NodeId)>)> = Vec::new();
    let mut group_idx: HashMap<Vec<(NodeId, bool)>, usize> = HashMap::default();
    let mut raw_expr_by_root: HashMap<usize, NodeId> = HashMap::default();

    for &root_idx in level {
        let root = &form.roots[root_idx];
        let mut expr = root_nodes[root_idx];
        if let Some((split_base, take_true)) = specialized
            && let SLTNode::Mux {
                cond,
                then_expr,
                else_expr,
            } = *mapped.get(strip_two_state_wrappers(mapped, expr))
        {
            let (base, pol) = canonical_bool_cond(mapped, cond, true);
            if base == split_base {
                expr = if take_true == pol {
                    then_expr
                } else {
                    else_expr
                };
            }
        }
        if let Some((cond, polarity, data)) = direct_feedback_arm(
            mapped,
            expr,
            address(root.target, STABLE_REGION),
            root.access,
        ) {
            let mut visited = HashSet::default();
            let mut conds = Vec::new();
            collect_direct_conjuncts(mapped, cond, polarity, &mut visited, &mut conds);
            conds.sort_unstable_by_key(|&(c, p)| (c.0, p));
            conds.dedup();
            raw_expr_by_root.insert(root_idx, expr);
            let idx = *group_idx.entry(conds.clone()).or_insert_with(|| {
                grouped.push((conds, Vec::new()));
                grouped.len() - 1
            });
            grouped[idx].1.push((root_idx, data));
        } else {
            unconditional.push((root_idx, expr));
        }
    }

    // Count shared conjuncts across candidate groups so small banks sharing a
    // clock-enable conjunct stay guarded under the factored outer branch.
    let mut conjunct_counts: HashMap<(NodeId, bool), usize> = HashMap::default();
    for (conds, _) in &grouped {
        for &c in conds {
            *conjunct_counts.entry(c).or_default() += 1;
        }
    }

    let mut guarded_banks = Vec::new();
    for (conds, roots) in grouped {
        let total_bytes: usize = roots
            .iter()
            .map(|&(idx, _)| {
                let r = &form.roots[idx];
                (r.access.msb - r.access.lsb + 1).div_ceil(8)
            })
            .sum();
        let shares_conjunct = conds.iter().any(|c| conjunct_counts[c] >= 2);
        let nontrivial_data = roots
            .iter()
            .any(|&(_, data)| !is_trivial_direct_value(mapped, data));
        if roots.len() >= 2 || total_bytes >= 4 || shares_conjunct || nontrivial_data {
            guarded_banks.push((conds, roots));
        } else {
            for (root_idx, _) in roots {
                unconditional.push((root_idx, raw_expr_by_root[&root_idx]));
            }
        }
    }

    unconditional.sort_unstable_by_key(|&(_, expr)| expr.0);
    for (root_idx, expr) in unconditional {
        let root = &form.roots[root_idx];
        let value = lowerer.lower(b, expr, mapped, lowered);
        level_local.extend(lowerer.take_scheduled_region_insertions());
        let value = lowerer.cast_reg_width(b, value, crate::get_width(root.value, dag));
        b.emit(root_store(
            b,
            root,
            address(root.target, STABLE_REGION),
            value,
        )?);
    }

    if !guarded_banks.is_empty() {
        emit_direct_conjunct_banks(
            guarded_banks,
            form,
            dag,
            mapped,
            lowerer,
            b,
            lowered,
            address,
            level_local,
        )?;
    }

    Ok(())
}

/// Emit levelized direct `STABLE_REGION` writes, optionally splitting once on
/// a dominant outer selector (e.g. `rst_l == 0`) shared by `>= 8` direct roots.
#[allow(clippy::too_many_arguments)]
fn emit_direct_stable_levels<A: Copy + Eq + Hash, B: Copy + Eq + Hash + Debug + Display>(
    levels: &[Vec<usize>],
    form: &NextStateForm<A>,
    dag: &SLTNodeArena<A>,
    root_nodes: &[NodeId],
    mapped: &SLTNodeArena<B>,
    lowerer: &mut SLTToSIRLowerer,
    b: &mut SIRBuilder<B>,
    lowered: &mut HashMap<NodeId, RegisterId>,
    address: &impl Fn(A, u32) -> B,
) -> Result<(), String> {
    let mut outer_counts: HashMap<NodeId, usize> = HashMap::default();
    for level in levels {
        for &root_idx in level {
            let expr = strip_two_state_wrappers(mapped, root_nodes[root_idx]);
            if let SLTNode::Mux { cond, .. } = *mapped.get(expr) {
                let (base, _) = canonical_bool_cond(mapped, cond, true);
                *outer_counts.entry(base).or_default() += 1;
            }
        }
    }
    let split = outer_counts
        .into_iter()
        .filter(|&(_, count)| count >= 8)
        .max_by_key(|&(base, count)| (count, std::cmp::Reverse(base.0)))
        .map(|(base, _)| base);

    let _ = lowerer.take_scheduled_region_insertions();

    // Hoist non-trivial subexpressions (e.g. shared arithmetic like `d * d`)
    // used by `>= 2` direct roots whose inputs are not written by any direct
    // root, so guarding feedback banks or splitting levels never duplicates
    // shared pre-edge computations.
    let direct_targets: HashSet<B> = levels
        .iter()
        .flatten()
        .map(|&idx| address(form.roots[idx].target, STABLE_REGION))
        .collect();
    let mut node_root_uses: HashMap<NodeId, usize> = HashMap::default();
    let mut seen_in_root: HashSet<NodeId> = HashSet::default();
    let mut work: Vec<NodeId> = Vec::new();
    for &root_idx in levels.iter().flatten() {
        seen_in_root.clear();
        work.clear();
        work.push(root_nodes[root_idx]);
        while let Some(cur) = work.pop() {
            if !seen_in_root.insert(cur) {
                continue;
            }
            *node_root_uses.entry(cur).or_default() += 1;
            match mapped.get(cur) {
                SLTNode::Binary(l, _, r) => work.extend([*l, *r]),
                SLTNode::Unary(_, inner)
                | SLTNode::Slice { expr: inner, .. }
                | SLTNode::Capture { expr: inner, .. } => work.push(*inner),
                SLTNode::Mux {
                    cond,
                    then_expr,
                    else_expr,
                } => work.extend([*cond, *then_expr, *else_expr]),
                SLTNode::Concat(parts) => work.extend(parts.iter().map(|&(p, _)| p)),
                SLTNode::Input { index, .. } => work.extend(index.iter().map(|e| e.node)),
                SLTNode::Constant(..) | SLTNode::ForFold { .. } | SLTNode::ForFoldGroup { .. } => {}
            }
        }
    }
    // Memoize whether each DAG node transitively depends on a direct target or
    // an impure/div/rem/fold/capture node in O(N) total across all candidates.
    let mut disallowed = vec![0u8; mapped.len()];
    let mut has_disallowed = |root: NodeId| -> bool {
        if disallowed[root.0] != 0 {
            return disallowed[root.0] == 2;
        }
        let mut stack = vec![(root, false)];
        while let Some((n, expanded)) = stack.pop() {
            if disallowed[n.0] != 0 {
                continue;
            }
            if !expanded {
                let self_bad = matches!(
                    mapped.get(n),
                    SLTNode::Input { variable, .. } if direct_targets.contains(variable)
                ) || matches!(
                    mapped.get(n),
                    SLTNode::ForFold { .. }
                        | SLTNode::ForFoldGroup { .. }
                        | SLTNode::Capture { .. }
                        | SLTNode::Binary(
                            _,
                            celox_design::BinaryOp::DivU
                                | celox_design::BinaryOp::DivS
                                | celox_design::BinaryOp::RemU
                                | celox_design::BinaryOp::RemS,
                            _
                        )
                );
                if self_bad {
                    disallowed[n.0] = 2;
                    continue;
                }
                stack.push((n, true));
                for child in crate::canon::operands(mapped.get(n)) {
                    if disallowed[child.0] == 0 {
                        stack.push((child, false));
                    }
                }
            } else {
                let child_bad = crate::canon::operands(mapped.get(n))
                    .into_iter()
                    .any(|c| disallowed[c.0] == 2);
                disallowed[n.0] = if child_bad { 2 } else { 1 };
            }
        }
        disallowed[root.0] == 2
    };

    let mut shared_pure: Vec<NodeId> = node_root_uses
        .into_iter()
        .filter_map(|(node, uses)| {
            if uses < 2 || lowered.contains_key(&node) {
                return None;
            }
            // Only hoist non-trivial value expressions (not plain inputs,
            // constants, slices, or top-level control muxes).
            match mapped.get(node) {
                SLTNode::Binary(
                    _,
                    celox_design::BinaryOp::Add
                    | celox_design::BinaryOp::Sub
                    | celox_design::BinaryOp::Mul
                    | celox_design::BinaryOp::Shl
                    | celox_design::BinaryOp::Shr
                    | celox_design::BinaryOp::Sar,
                    _,
                ) => {}
                _ => return None,
            }
            (!has_disallowed(node)).then_some(node)
        })
        .collect();
    shared_pure.sort_unstable_by_key(|n| n.0);
    for node in shared_pure {
        lowerer.lower(b, node, mapped, lowered);
        let _ = lowerer.take_scheduled_region_insertions();
    }

    if let Some(split_base) = split {
        let cond_val = lowerer.lower(b, split_base, mapped, lowered);
        let _ = lowerer.take_scheduled_region_insertions();
        let cond_bit = b.normalize_branch_condition(cond_val);

        let true_bb = b.new_block();
        let false_bb = b.new_block();
        let join_bb = b.new_block();
        b.seal_block(SIRTerminator::Branch {
            cond: cond_bit,
            true_block: (true_bb, vec![]),
            false_block: (false_bb, vec![]),
        });

        b.switch_to_block(true_bb);
        let mut true_local = Vec::new();
        for level in levels {
            emit_direct_level(
                level,
                form,
                dag,
                root_nodes,
                mapped,
                lowerer,
                b,
                lowered,
                address,
                Some((split_base, true)),
                &mut true_local,
            )?;
        }
        for node in true_local {
            lowered.remove(&node);
        }
        b.seal_block(SIRTerminator::Jump(join_bb, vec![]));

        b.switch_to_block(false_bb);
        let mut false_local = Vec::new();
        for level in levels {
            emit_direct_level(
                level,
                form,
                dag,
                root_nodes,
                mapped,
                lowerer,
                b,
                lowered,
                address,
                Some((split_base, false)),
                &mut false_local,
            )?;
        }
        for node in false_local {
            lowered.remove(&node);
        }
        b.seal_block(SIRTerminator::Jump(join_bb, vec![]));
        b.switch_to_block(join_bb);
    } else {
        let mut top_local = Vec::new();
        for level in levels {
            emit_direct_level(
                level,
                form,
                dag,
                root_nodes,
                mapped,
                lowerer,
                b,
                lowered,
                address,
                None,
                &mut top_local,
            )?;
        }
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
                        event_pending_write: None,
                        cross_event_checks: Vec::new(),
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
                        event_pending_write: None,
                        cross_event_checks: Vec::new(),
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
                    event_pending_write: None,
                    cross_event_checks: Vec::new(),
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

    #[test]
    fn direct_transition_orders_pipeline_levels_and_preserves_swap_cycle() {
        let mut dag = SLTNodeArena::new();
        let din = input(&mut dag, 1, 32);
        let stage1 = input(&mut dag, 10, 32);
        let stage2 = input(&mut dag, 11, 32);
        let swap_a = input(&mut dag, 20, 32);
        let swap_b = input(&mut dag, 21, 32);
        let _ = stage2;
        let root = |target, value| ValueRoot {
            target,
            access: BitAccess::new(0, 31),
            value,
            enable: None,
        };
        // Pipeline stage1 <= din, stage2 <= stage1 (must store stage2 BEFORE stage1)
        // plus cycle swap_a <= swap_b, swap_b <= swap_a (must buffer both before storing).
        let form = NextStateForm {
            roots: vec![
                root(10, din),
                root(11, stage1),
                root(20, swap_b),
                root(21, swap_a),
            ],
            ports: Vec::new(),
        };
        let address = |id, region| region * 1000 + id;
        let unit = lower_transition(
            &dag,
            &form,
            Publication::Direct,
            false,
            address,
            &HashMap::default(),
        )
        .unwrap();
        unit.verify();
        let entry = &unit.blocks[&unit.entry_block_id];
        let store_pos = |id: u32| {
            entry
                .instructions
                .iter()
                .position(|i| matches!(i, SIRInstruction::Store(a, ..) if *a == address(id, STABLE_REGION)))
                .unwrap()
        };
        let load_pos = |id: u32| {
            entry
                .instructions
                .iter()
                .position(|i| matches!(i, SIRInstruction::Load(_, a, ..) if *a == address(id, STABLE_REGION)))
                .unwrap()
        };
        // stage2 must read & store before stage1 is overwritten.
        assert!(store_pos(11) < store_pos(10));
        // Both swap inputs must be loaded before either swap register is stored.
        assert!(load_pos(20) < store_pos(20) && load_pos(20) < store_pos(21));
        assert!(load_pos(21) < store_pos(20) && load_pos(21) < store_pos(21));
    }

    #[test]
    fn direct_transition_splits_shared_reset_and_guards_feedback_banks() {
        let mut dag = SLTNodeArena::new();
        let rst_l = input(&mut dag, 0, 1);
        let en = input(&mut dag, 1, 1);
        let din = input(&mut dag, 2, 32);
        let zero1 = dag
            .alloc(SLTNode::Constant(0u8.into(), 0u8.into(), 1, false))
            .unwrap();
        let zero32 = dag
            .alloc(SLTNode::Constant(0u8.into(), 0u8.into(), 32, false))
            .unwrap();
        let rst_eq0 = dag
            .alloc(SLTNode::Binary(rst_l, celox_design::BinaryOp::Eq, zero1))
            .unwrap();
        let mut form = NextStateForm::default();
        for target in 10..18u32 {
            let old = input(&mut dag, target, 32);
            let active = dag
                .alloc(SLTNode::Mux {
                    cond: en,
                    then_expr: din,
                    else_expr: old,
                })
                .unwrap();
            let value = dag
                .alloc(SLTNode::Mux {
                    cond: rst_eq0,
                    then_expr: zero32,
                    else_expr: active,
                })
                .unwrap();
            form.roots.push(ValueRoot {
                target,
                access: BitAccess::new(0, 31),
                value,
                enable: None,
            });
        }
        let address = |id, region| region * 1000 + id;
        let unit = lower_transition(
            &dag,
            &form,
            Publication::Direct,
            false,
            address,
            &HashMap::default(),
        )
        .unwrap();
        unit.verify();
        // Reset muxes and feedback muxes must both turn into control flow, with
        // `rst_l` and `en` each loaded at most once.
        let load_count = |id: u32| {
            unit.blocks
                .values()
                .flat_map(|b| &b.instructions)
                .filter(|i| matches!(i, SIRInstruction::Load(_, a, ..) if *a == address(id, STABLE_REGION)))
                .count()
        };
        assert_eq!(load_count(0), 1, "shared rst_l should load once");
        assert_eq!(load_count(1), 1, "shared en should load once");
        assert!(unit.blocks.values().all(|b| {
            !b.instructions
                .iter()
                .any(|i| matches!(i, SIRInstruction::Mux(..)))
        }));
    }

    #[test]
    fn zero_ext_bit_rejects_truncated_wide_concat_part() {
        let mut dag = SLTNodeArena::new();
        let bit1 = input(&mut dag, 0, 1);
        let wide8 = input(&mut dag, 1, 8);
        let zero31 = dag
            .alloc(SLTNode::Constant(0u8.into(), 0u8.into(), 31, false))
            .unwrap();
        let ext_bit = dag
            .alloc(SLTNode::Concat(vec![(zero31, 31), (bit1, 1)]))
            .unwrap();
        let trunc_wide = dag
            .alloc(SLTNode::Concat(vec![(zero31, 31), (wide8, 1)]))
            .unwrap();
        assert_eq!(zero_ext_bit(&dag, ext_bit), Some(bit1));
        assert_eq!(zero_ext_bit(&dag, trunc_wide), None);
    }

    #[test]
    fn canonical_bool_cond_preserves_signed_mixed_width_comparison() {
        let mut dag = SLTNodeArena::new();
        let signed_bit = dag
            .alloc(SLTNode::Input {
                variable: 0u32,
                signed: true,
                index: Vec::new(),
                access: BitAccess::new(0, 0),
            })
            .unwrap();
        let signed_one32 = dag
            .alloc(SLTNode::Constant(1u8.into(), 0u8.into(), 32, true))
            .unwrap();
        let unsigned_one32 = dag
            .alloc(SLTNode::Constant(1u8.into(), 0u8.into(), 32, false))
            .unwrap();
        let signed_cmp = dag
            .alloc(SLTNode::Binary(
                signed_bit,
                celox_design::BinaryOp::Eq,
                signed_one32,
            ))
            .unwrap();
        let unsigned_cmp = dag
            .alloc(SLTNode::Binary(
                signed_bit,
                celox_design::BinaryOp::Eq,
                unsigned_one32,
            ))
            .unwrap();
        // `1'sb1 == 32'sd1` sign-extends `1'sb1` to -1 != 1, so it must NOT
        // normalize to `(signed_bit, true)`.
        assert_eq!(
            canonical_bool_cond(&dag, signed_cmp, true),
            (signed_cmp, true)
        );
        // Mixed signed/unsigned compares zero-extend `signed_bit`, so `== 1`
        // safely normalizes to `(signed_bit, true)`.
        assert_eq!(
            canonical_bool_cond(&dag, unsigned_cmp, true),
            (signed_bit, true)
        );
    }
}
