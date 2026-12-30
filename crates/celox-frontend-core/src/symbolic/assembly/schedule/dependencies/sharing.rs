//! Placement of calculations shared by observations and clocked updates.
use super::*;
use celox_design::UnaryOp;
use celox_slt::SLTNode;

impl StateDependencies {
    /// Schedule backwards from observations and clock samples. A calculation
    /// with consumers in different schedules belongs to the shared settle.
    /// Its inputs then serve just that settle, avoiding extra stores deeper
    /// in the shared cone. Wiring forwards its consumers to its producer.
    pub(in super::super) fn sample_placement(
        &self,
        arena: &SLTNodeArena<AbsoluteAddr>,
        event_nets: HashSet<AbsoluteAddr>,
        samples: &EventEvaluations,
    ) -> SamplePlacement {
        #[derive(Clone, Copy, PartialEq, Eq)]
        enum Consumer {
            Observation,
            Clock(AbsoluteAddr),
            Shared,
        }
        let mut owners = HashMap::default();
        let demand = |owners: &mut HashMap<_, _>, net, consumer| {
            owners
                .entry(net)
                .and_modify(|old| {
                    if *old != consumer {
                        *old = Consumer::Shared;
                    }
                })
                .or_insert(consumer);
        };
        // Visit a definition after all its users. Multiple writers and cycles
        // keep their existing schedules.
        let mut definitions = HashMap::default();
        let mut users = HashMap::<_, usize>::default();
        for (&addr, writers) in &self.writers {
            let [id] = writers.as_slice() else { continue };
            let writer = &self.producers[*id];
            if let Update::Expression { root, access, .. } = writer.update {
                definitions.insert(addr.absolute_addr(), (root, access, writer));
                for input in &writer.inputs {
                    *users.entry(input.absolute_addr()).or_default() += 1;
                }
            }
        }

        // An input change can run a settle even while every clocked mux is
        // inactive. Its selector is always sampled. Data and RAM port payloads
        // can share an already observed result without making their producer
        // run on every settle just because two clocks might sample it.
        //
        // When every consumer of a combinational net sits behind the *same*
        // canonical write-enable guard on one clock (e.g. a bank of enabled
        // registers such as multiplier pipeline latches), moving that cone
        // into the clocked evaluation lets enable-banking evaluate it solely
        // when the enable fires. Nets shared across distinct enables or
        // non-feedback muxes stay in the dirty-flagged settle schedule.
        #[derive(Clone, Copy, PartialEq, Eq)]
        enum LazyGuard {
            Single(AbsoluteAddr, NodeId, bool),
            Multiple,
        }
        let mut conditional_reads: HashMap<AbsoluteAddr, LazyGuard> = HashMap::default();
        let mark_lazy = |map: &mut HashMap<AbsoluteAddr, LazyGuard>, net, guard: LazyGuard| {
            map.entry(net)
                .and_modify(|old| {
                    if *old != guard {
                        *old = LazyGuard::Multiple;
                    }
                })
                .or_insert(guard);
        };
        for (&event, batches) in samples {
            let mut eager_roots = HashSet::default();
            for batch in batches {
                let EdgeEvaluation::Graph(form) = batch else {
                    continue;
                };
                for r in &form.roots {
                    eager_roots.insert(eager_sample_root(arena, r.value));
                    if let Some((cond, data_arm, inverted)) =
                        feedback_mux_arm(arena, r.target, r.access, r.value)
                    {
                        let canon = canonical_guard(cond, arena, &definitions);
                        let mut arm_inputs = HashSet::default();
                        crate::flattening::collect_inputs(data_arm, arena, &mut arm_inputs);
                        for input in arm_inputs {
                            mark_lazy(
                                &mut conditional_reads,
                                input.id,
                                LazyGuard::Single(event, canon, inverted),
                            );
                        }
                    } else {
                        let mut val_inputs = HashSet::default();
                        crate::flattening::collect_inputs(r.value, arena, &mut val_inputs);
                        for input in val_inputs {
                            mark_lazy(&mut conditional_reads, input.id, LazyGuard::Multiple);
                        }
                    }
                }
                for p in &form.ports {
                    eager_roots.insert(p.guard);
                    let canon = canonical_guard(p.guard, arena, &definitions);
                    let mut port_inputs = HashSet::default();
                    crate::flattening::collect_inputs(p.index, arena, &mut port_inputs);
                    crate::flattening::collect_inputs(p.value, arena, &mut port_inputs);
                    for input in port_inputs {
                        mark_lazy(
                            &mut conditional_reads,
                            input.id,
                            LazyGuard::Single(event, canon, false),
                        );
                    }
                }
            }
            let mut inputs = HashSet::default();
            for root in eager_roots {
                crate::flattening::collect_inputs(root, arena, &mut inputs);
            }
            for input in inputs {
                demand(&mut owners, input.id, Consumer::Clock(event));
            }
        }
        for p in &self.producers {
            let consumer = match p.update {
                Update::Sample(_) => {
                    for addr in &p.inputs {
                        conditional_reads
                            .entry(addr.absolute_addr())
                            .or_insert(LazyGuard::Multiple);
                    }
                    continue;
                }
                Update::Procedure(Some(event)) => Consumer::Clock(event),
                Update::Procedure(None) => Consumer::Observation,
                _ => continue,
            };
            for addr in &p.inputs {
                if addr.region == STABLE_REGION {
                    demand(&mut owners, addr.absolute_addr(), consumer);
                }
            }
        }
        for net in event_nets {
            demand(&mut owners, net, Consumer::Observation);
        }

        let mut ready: Vec<_> = definitions
            .keys()
            .copied()
            .filter(|net| !users.contains_key(net))
            .collect();
        let mut placement = SamplePlacement::default();
        while let Some(net) = ready.pop() {
            let (root, _, writer) = definitions[&net];
            let mut owner = owners.get(&net).copied();
            let mut lazy_guard = conditional_reads.get(&net).copied();
            if owner.is_none()
                && (matches!(lazy_guard, Some(LazyGuard::Single(..)))
                    || (lazy_guard.is_some() && matches!(arena.get(root), SLTNode::Concat(_))))
            {
                placement.conditional_packs.insert(net);
            }
            if (owner == Some(Consumer::Shared)
                || (owner == Some(Consumer::Observation) && lazy_guard.is_some()))
                && is_calculation(arena, root)
            {
                placement.shared.insert(net);
                owner = Some(Consumer::Observation);
                lazy_guard = None;
            }
            for addr in &writer.inputs {
                let input = addr.absolute_addr();
                if let Some(guard) = lazy_guard {
                    mark_lazy(&mut conditional_reads, input, guard);
                }
                if let Some(owner) = owner {
                    demand(&mut owners, input, owner);
                }
                let remaining = users.get_mut(&input).expect("indexed user");
                *remaining -= 1;
                if *remaining == 0 && definitions.contains_key(&input) {
                    ready.push(input);
                }
            }
        }
        placement
    }
}

fn peel_ident(arena: &SLTNodeArena<AbsoluteAddr>, mut node: NodeId) -> NodeId {
    loop {
        match arena.get(node) {
            SLTNode::Unary(UnaryOp::Ident | UnaryOp::ToTwoState, arg) => node = *arg,
            _ => return node,
        }
    }
}

fn is_self_feedback(
    arena: &SLTNodeArena<AbsoluteAddr>,
    node: NodeId,
    target: AbsoluteAddr,
    access: BitAccess,
) -> bool {
    matches!(
        arena.get(peel_ident(arena, node)),
        SLTNode::Input {
            variable,
            access: node_access,
            index,
            ..
        } if *variable == target && *node_access == access && index.is_empty()
    )
}

/// If `node` (peeling identity wrappers) is a write-enable feedback mux
/// `Mux(cond, data, target)` or `Mux(cond, target, data)`, return
/// `(cond, data, inverted)`.
fn feedback_mux_arm(
    arena: &SLTNodeArena<AbsoluteAddr>,
    target: AbsoluteAddr,
    access: BitAccess,
    node: NodeId,
) -> Option<(NodeId, NodeId, bool)> {
    let SLTNode::Mux {
        cond,
        then_expr,
        else_expr,
    } = *arena.get(peel_ident(arena, node))
    else {
        return None;
    };
    if is_self_feedback(arena, else_expr, target, access) {
        Some((cond, then_expr, false))
    } else if is_self_feedback(arena, then_expr, target, access) {
        Some((cond, else_expr, true))
    } else {
        None
    }
}

/// Follow simple single-driver wire copies (such as `lmdffe.en = ea_mlinstvld`)
/// so registers wired to the same enable share one canonical guard identity.
fn canonical_guard(
    cond: NodeId,
    arena: &SLTNodeArena<AbsoluteAddr>,
    definitions: &HashMap<AbsoluteAddr, (NodeId, BitAccess, &Producer)>,
) -> NodeId {
    let mut node = peel_ident(arena, cond);
    let mut seen = HashSet::default();
    for _ in 0..16 {
        let SLTNode::Input {
            variable,
            access,
            index,
            ..
        } = arena.get(node)
        else {
            break;
        };
        let (variable, access) = (*variable, *access);
        if !index.is_empty() || !seen.insert(variable) {
            break;
        }
        let Some(&(root, writer_access, _)) = definitions.get(&variable) else {
            break;
        };
        if writer_access != access {
            break;
        }
        let next = peel_ident(arena, root);
        if arena.node_width(next) != Some(access.msb - access.lsb + 1) {
            break;
        }
        node = next;
    }
    node
}

// A scalar root can have a conditional data arm, possibly under an identity
// cast. RAM write ports represent their predicate separately.
fn eager_sample_root(arena: &SLTNodeArena<AbsoluteAddr>, mut node: NodeId) -> NodeId {
    loop {
        match arena.get(node) {
            SLTNode::Unary(UnaryOp::Ident | UnaryOp::ToTwoState, arg) => node = *arg,
            SLTNode::Mux { cond, .. } => return *cond,
            _ => return node,
        }
    }
}

// Copies carry demand to the value being copied. A slice or a type wrapper
// can also wrap an entire expression from the same continuous assignment.
fn is_calculation(arena: &SLTNodeArena<AbsoluteAddr>, mut node: NodeId) -> bool {
    loop {
        match arena.get(node) {
            SLTNode::Input { index, .. } => return !index.is_empty(),
            SLTNode::Constant(..) => return false,
            SLTNode::Slice { expr, .. }
            | SLTNode::Unary(UnaryOp::Ident | UnaryOp::ToTwoState, expr) => node = *expr,
            _ => return true,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::symbolic::artifact::EdgeEvaluation;
    use celox_design::BinaryOp;
    use celox_slt::next_state::{NextStateForm, ValueRoot};

    fn addr(id: u32) -> AbsoluteAddr {
        AbsoluteAddr {
            instance_id: celox_design::InstanceId(0),
            var_id: SourceVarId(id),
        }
    }

    fn input(arena: &mut SLTNodeArena<AbsoluteAddr>, id: u32, msb: usize) -> NodeId {
        arena
            .alloc(SLTNode::Input {
                variable: addr(id),
                access: BitAccess::new(0, msb),
                index: Vec::new(),
                signed: false,
            })
            .unwrap()
    }

    #[test]
    fn single_canonical_feedback_enable_places_exclusive_cone_but_multi_enable_and_unconditional_mux_do_not()
     {
        let mut arena = SLTNodeArena::new();
        let clk = addr(100);
        let en = input(&mut arena, 1, 0);
        let en_a = input(&mut arena, 2, 0);
        let en_b = input(&mut arena, 3, 0);
        let other_en = input(&mut arena, 4, 0);
        let sel = input(&mut arena, 5, 0);
        let src = input(&mut arena, 6, 31);

        // Shared cone `calc_single = src * src` feeds two FFs whose enable
        // ports (`en_a`, `en_b`) both copy the same canonical wire `en`.
        let calc_single_expr = arena
            .alloc(SLTNode::Binary(src, BinaryOp::Mul, src))
            .unwrap();
        let calc_single = input(&mut arena, 10, 31);
        let q1 = input(&mut arena, 11, 31);
        let q2 = input(&mut arena, 12, 31);
        let mux1 = arena
            .alloc(SLTNode::Mux {
                cond: en_a,
                then_expr: calc_single,
                else_expr: q1,
            })
            .unwrap();
        let mux2 = arena
            .alloc(SLTNode::Mux {
                cond: en_b,
                then_expr: calc_single,
                else_expr: q2,
            })
            .unwrap();

        // `calc_multi` feeds two FFs with distinct enables (`en_a` vs `other_en`).
        let calc_multi_expr = arena
            .alloc(SLTNode::Binary(src, BinaryOp::Add, src))
            .unwrap();
        let calc_multi = input(&mut arena, 20, 31);
        let q3 = input(&mut arena, 21, 31);
        let q4 = input(&mut arena, 22, 31);
        let mux3 = arena
            .alloc(SLTNode::Mux {
                cond: en_a,
                then_expr: calc_multi,
                else_expr: q3,
            })
            .unwrap();
        let mux4 = arena
            .alloc(SLTNode::Mux {
                cond: other_en,
                then_expr: calc_multi,
                else_expr: q4,
            })
            .unwrap();

        // `calc_uncond` feeds an unconditional mux FF `q5 <= sel ? calc_uncond : src`.
        let calc_uncond_expr = arena
            .alloc(SLTNode::Binary(src, BinaryOp::Sub, src))
            .unwrap();
        let calc_uncond = input(&mut arena, 30, 31);
        let mux5 = arena
            .alloc(SLTNode::Mux {
                cond: sel,
                then_expr: calc_uncond,
                else_expr: src,
            })
            .unwrap();

        // Partial writer `partial_en[1:1] = en` must not alias `partial_en[0:0]`.
        let partial_en_bit0 = input(&mut arena, 40, 0);
        let calc_partial_expr = arena
            .alloc(SLTNode::Binary(src, BinaryOp::Xor, src))
            .unwrap();
        let calc_partial = input(&mut arena, 41, 31);
        let q6 = input(&mut arena, 42, 31);
        let q7 = input(&mut arena, 43, 31);
        let mux6 = arena
            .alloc(SLTNode::Mux {
                cond: en,
                then_expr: calc_partial,
                else_expr: q6,
            })
            .unwrap();
        let mux7 = arena
            .alloc(SLTNode::Mux {
                cond: partial_en_bit0,
                then_expr: calc_partial,
                else_expr: q7,
            })
            .unwrap();

        let mut deps = StateDependencies::default();
        let bit0 = BitAccess::new(0, 0);
        let word = BitAccess::new(0, 31);
        deps.insert(
            Update::Expression {
                root: en,
                access: bit0,
                continuous: true,
            },
            [stable(addr(1))],
            [stable(addr(2))],
        );
        deps.insert(
            Update::Expression {
                root: en,
                access: bit0,
                continuous: true,
            },
            [stable(addr(1))],
            [stable(addr(3))],
        );
        deps.insert(
            Update::Expression {
                root: en,
                access: BitAccess::new(1, 1),
                continuous: true,
            },
            [stable(addr(1))],
            [stable(addr(40))],
        );
        deps.insert(
            Update::Expression {
                root: calc_single_expr,
                access: word,
                continuous: true,
            },
            [stable(addr(6))],
            [stable(addr(10))],
        );
        deps.insert(
            Update::Expression {
                root: calc_multi_expr,
                access: word,
                continuous: true,
            },
            [stable(addr(6))],
            [stable(addr(20))],
        );
        deps.insert(
            Update::Expression {
                root: calc_uncond_expr,
                access: word,
                continuous: true,
            },
            [stable(addr(6))],
            [stable(addr(30))],
        );
        deps.insert(
            Update::Expression {
                root: calc_partial_expr,
                access: word,
                continuous: true,
            },
            [stable(addr(6))],
            [stable(addr(41))],
        );

        let root = |id: u32, value: NodeId| ValueRoot {
            target: addr(id),
            access: word,
            value,
            enable: None,
        };
        let mut samples = EventEvaluations::default();
        samples.insert(
            clk,
            vec![EdgeEvaluation::Graph(NextStateForm {
                roots: vec![
                    root(11, mux1),
                    root(12, mux2),
                    root(21, mux3),
                    root(22, mux4),
                    root(31, mux5),
                    root(42, mux6),
                    root(43, mux7),
                ],
                ports: Vec::new(),
            })],
        );

        let placement = deps.sample_placement(&arena, HashSet::default(), &samples);
        assert!(placement.conditional_packs.contains(&addr(10)));
        assert!(!placement.conditional_packs.contains(&addr(20)));
        assert!(!placement.conditional_packs.contains(&addr(30)));
        assert!(!placement.conditional_packs.contains(&addr(41)));
    }
}
