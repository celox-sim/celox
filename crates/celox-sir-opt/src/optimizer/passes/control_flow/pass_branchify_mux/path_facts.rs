//! Boolean aliases, edge facts, and predicate identity queries.

use super::*;

impl PathFactKey {
    pub(super) fn survives(
        &self,
        target: BlockId,
        definitions: &HashMap<RegisterId, BlockId>,
    ) -> bool {
        let stable = |r| definitions.get(r) != Some(&target);
        match self {
            Self::Register(r) => stable(r),
            Self::Predicate(key) => {
                stable(&key.lhs)
                    && match &key.rhs {
                        PredicateRhs::Register(r) => stable(r),
                        PredicateRhs::Constant(..) => true,
                    }
            }
        }
    }
}

pub(super) fn resolve_boolean_alias(
    eu: &ExecutionUnit<RegionedAbsoluteAddr>,
    locations: &HashMap<RegisterId, (BlockId, usize)>,
    mut register: RegisterId,
    allowed_conditions: Option<&HashSet<RegisterId>>,
) -> (RegisterId, bool) {
    let mut inverted = false;
    let mut seen = HashSet::default();
    while seen.insert(register) {
        let Some(&(block_id, idx)) = locations.get(&register) else {
            break;
        };
        match &eu.blocks[&block_id].instructions[idx] {
            SIRInstruction::Unary(_, crate::ir::UnaryOp::Ident, source)
                if same_width(&eu.register_map, register, *source) =>
            {
                register = *source;
            }
            SIRInstruction::Unary(_, crate::ir::UnaryOp::ToTwoState, source)
                if same_width(&eu.register_map, register, *source)
                    && allowed_conditions.is_none_or(|allowed| allowed.contains(source)) =>
            {
                register = *source;
            }
            SIRInstruction::Unary(_, crate::ir::UnaryOp::LogicNot, source)
                if allowed_conditions.is_none_or(|allowed| allowed.contains(source)) =>
            {
                register = *source;
                inverted = !inverted;
            }
            _ => break,
        }
    }
    (register, inverted)
}

pub(super) fn indexed_incoming_edges(
    eu: &ExecutionUnit<RegionedAbsoluteAddr>,
    graph: &SirCfg,
) -> Vec<Vec<(BlockId, Option<bool>)>> {
    let mut incoming = vec![Vec::new(); graph.block_ids.len()];
    for (target, predecessors) in graph.predecessors.iter().enumerate() {
        let target_id = graph.block_ids[target];
        // Entry has an implicit caller edge. Switch edges cannot pass
        // parameters. In either case discard all incoming facts so they
        // cannot leak to a later jump, even through an empty block.
        if target_id == eu.entry_block_id {
            continue;
        }
        for &predecessor in predecessors {
            let predecessor_id = graph.block_ids[predecessor];
            match &eu.blocks[&predecessor_id].terminator {
                SIRTerminator::Jump(destination, _) if *destination == target_id => {
                    incoming[target].push((predecessor_id, None));
                }
                SIRTerminator::Branch {
                    true_block,
                    false_block,
                    ..
                } => {
                    if true_block.0 == target_id {
                        incoming[target].push((predecessor_id, Some(true)));
                    }
                    if false_block.0 == target_id {
                        incoming[target].push((predecessor_id, Some(false)));
                    }
                }
                SIRTerminator::Switch { .. } => {
                    incoming[target].clear();
                    break;
                }
                _ => {}
            }
        }
    }
    incoming
}

#[derive(Default)]
pub(super) struct FactInterner {
    keys: Vec<PathFactKey>,
    ids: HashMap<PathFactKey, u32>,
}

impl FactInterner {
    pub(super) fn intern(&mut self, key: PathFactKey) -> u32 {
        if let Some(&id) = self.ids.get(&key) {
            return id;
        }
        let id = u32::try_from(self.keys.len()).expect("PathFactKey count fits in u32");
        self.keys.push(key.clone());
        self.ids.insert(key, id);
        id
    }

    pub(super) fn get(&self, id: u32) -> &PathFactKey {
        &self.keys[id as usize]
    }

    pub(super) fn lookup(&self, key: &PathFactKey) -> Option<u32> {
        self.ids.get(key).copied()
    }
}

pub(super) enum PrecomputedTerminator {
    Other,
    Jump(BlockId),
    Branch {
        true_target: BlockId,
        false_target: BlockId,
        reg: Option<(u32, bool)>,
        pred: Option<(u32, bool)>,
    },
}

pub(super) fn precompute_terminator(
    eu: &ExecutionUnit<RegionedAbsoluteAddr>,
    def_locations: &HashMap<RegisterId, (BlockId, usize)>,
    block_id: BlockId,
    allowed_conditions: Option<&HashSet<RegisterId>>,
    interner: &mut FactInterner,
) -> PrecomputedTerminator {
    let Some(block) = eu.blocks.get(&block_id) else {
        return PrecomputedTerminator::Other;
    };
    match &block.terminator {
        SIRTerminator::Jump(destination, _) => PrecomputedTerminator::Jump(*destination),
        SIRTerminator::Branch {
            cond,
            true_block,
            false_block,
        } => {
            // A branch on a masked payload adds no boolean fact. Both
            // edges still participate in the incoming intersection.
            let reg = allowed_conditions
                .is_none_or(|allowed| allowed.contains(cond))
                .then(|| {
                    let (root, inverted) =
                        resolve_boolean_alias(eu, def_locations, *cond, allowed_conditions);
                    (interner.intern(PathFactKey::Register(root)), inverted)
                });
            let pred = if allowed_conditions.is_none() {
                predicate_key(eu, def_locations, *cond).map(|(predicate, pred_inverted)| {
                    (
                        interner.intern(PathFactKey::Predicate(predicate)),
                        pred_inverted,
                    )
                })
            } else {
                None
            };
            PrecomputedTerminator::Branch {
                true_target: true_block.0,
                false_target: false_block.0,
                reg,
                pred,
            }
        }
        _ => PrecomputedTerminator::Other,
    }
}

#[inline]
pub(super) fn edge_added_facts(
    terminator: &PrecomputedTerminator,
    target: BlockId,
    edge_truth: Option<bool>,
) -> Option<(usize, [(u32, bool); 2])> {
    match (terminator, edge_truth) {
        (PrecomputedTerminator::Jump(destination), None) if *destination == target => {
            Some((0, [(0, false); 2]))
        }
        (
            PrecomputedTerminator::Branch {
                true_target,
                false_target,
                reg,
                pred,
            },
            Some(truth),
        ) if (truth && *true_target == target) || (!truth && *false_target == target) => {
            let Some((reg_id, reg_inverted)) = *reg else {
                return Some((0, [(0, false); 2]));
            };
            let mut out = [(reg_id, truth ^ reg_inverted), (0, false)];
            let len = if let Some((pred_id, pred_inverted)) = *pred {
                out[1] = (pred_id, truth ^ pred_inverted);
                2
            } else {
                1
            };
            Some((len, out))
        }
        _ => None,
    }
}

#[inline]
pub(super) fn lookup_sorted(facts: &[(u32, bool)], key: u32) -> Option<bool> {
    facts
        .binary_search_by_key(&key, |&(id, _)| id)
        .ok()
        .map(|idx| facts[idx].1)
}

#[inline]
pub(super) fn insert_sorted(facts: &mut Vec<(u32, bool)>, key: u32, value: bool) {
    match facts.binary_search_by_key(&key, |&(id, _)| id) {
        Ok(idx) => facts[idx].1 = value,
        Err(idx) => facts.insert(idx, (key, value)),
    }
}

#[inline]
pub(super) fn edge_has_contradiction(facts: &[(u32, bool)], added: &[(u32, bool)]) -> bool {
    added
        .iter()
        .any(|&(key, value)| lookup_sorted(facts, key).is_some_and(|known| known != value))
}

#[inline]
pub(super) fn lookup_edge_fact(
    facts: &[(u32, bool)],
    added: &[(u32, bool)],
    key: u32,
) -> Option<bool> {
    for &(added_key, added_value) in added {
        if added_key == key {
            return Some(added_value);
        }
    }
    lookup_sorted(facts, key)
}

pub(super) fn known_condition_truth_compact(
    eu: &ExecutionUnit<RegionedAbsoluteAddr>,
    def_locations: &HashMap<RegisterId, (BlockId, usize)>,
    interner: &FactInterner,
    facts: &[(u32, bool)],
    added: &[(u32, bool)],
    condition: RegisterId,
    allowed_conditions: Option<&HashSet<RegisterId>>,
    survives: impl Fn(&PathFactKey) -> bool,
) -> Option<bool> {
    let (root, inverted) = resolve_boolean_alias(eu, def_locations, condition, allowed_conditions);
    if survives(&PathFactKey::Register(root))
        && let Some(id) = interner.lookup(&PathFactKey::Register(root))
        && let Some(value) = lookup_edge_fact(facts, added, id)
    {
        return Some(value ^ inverted);
    }
    if allowed_conditions.is_some() {
        return None;
    }
    let (predicate, predicate_inverted) = predicate_key(eu, def_locations, condition)?;
    let value = known_predicate_truth_compact(interner, facts, added, &predicate, survives)?;
    Some(value ^ predicate_inverted)
}

fn known_predicate_truth_compact(
    interner: &FactInterner,
    facts: &[(u32, bool)],
    added: &[(u32, bool)],
    query: &PredicateKey,
    survives: impl Fn(&PathFactKey) -> bool,
) -> Option<bool> {
    if let Some(id) = interner.lookup(&PathFactKey::Predicate(query.clone()))
        && survives(interner.get(id))
        && let Some(value) = lookup_edge_fact(facts, added, id)
    {
        return Some(value);
    }
    for &(id, value) in added.iter().chain(facts.iter()) {
        let PathFactKey::Predicate(fact) = interner.get(id) else {
            continue;
        };
        if fact.lhs != query.lhs || !survives(interner.get(id)) {
            continue;
        }
        if fact.kind == query.kind
            && fact.kind == PredicateKind::Equal
            && different_constants(&fact.rhs, &query.rhs)
            && value
        {
            return Some(false);
        }
        if fact.rhs == query.rhs && fact.kind != query.kind && value {
            return Some(false);
        }
        if fact.rhs == query.rhs && fact.kind != query.kind && !value {
            return Some(true);
        }
    }
    None
}

fn different_constants(left: &PredicateRhs, right: &PredicateRhs) -> bool {
    match (left, right) {
        (
            PredicateRhs::Constant(left_payload, left_mask),
            PredicateRhs::Constant(right_payload, right_mask),
        ) => {
            left_mask.iter().all(|word| *word == 0)
                && right_mask.iter().all(|word| *word == 0)
                && left_payload != right_payload
        }
        _ => false,
    }
}

pub(super) fn predicate_key(
    eu: &ExecutionUnit<RegionedAbsoluteAddr>,
    locations: &HashMap<RegisterId, (BlockId, usize)>,
    mut register: RegisterId,
) -> Option<(PredicateKey, bool)> {
    let mut inverted = false;
    let mut seen = HashSet::default();
    while seen.insert(register) {
        let &(block, index) = locations.get(&register)?;
        match &eu.blocks[&block].instructions[index] {
            SIRInstruction::Unary(_, crate::ir::UnaryOp::LogicNot, source) => {
                register = *source;
                inverted = !inverted;
            }
            SIRInstruction::Unary(
                _,
                crate::ir::UnaryOp::Ident | crate::ir::UnaryOp::ToTwoState,
                source,
            ) if same_width(&eu.register_map, register, *source) => register = *source,
            SIRInstruction::Binary(_, lhs, op, rhs)
                if matches!(
                    op,
                    crate::ir::BinaryOp::Eq
                        | crate::ir::BinaryOp::EqWildcard
                        | crate::ir::BinaryOp::Ne
                        | crate::ir::BinaryOp::NeWildcard
                ) =>
            {
                // A literal's payload alone does not describe the
                // sign/zero extension of a narrower operand.
                if !same_width(&eu.register_map, *lhs, *rhs) {
                    return None;
                }
                let kind = match op {
                    crate::ir::BinaryOp::Eq | crate::ir::BinaryOp::EqWildcard => {
                        PredicateKind::Equal
                    }
                    crate::ir::BinaryOp::Ne | crate::ir::BinaryOp::NeWildcard => {
                        PredicateKind::NotEqual
                    }
                    _ => unreachable!(),
                };
                let lhs = canonical_identity_register(eu, locations, *lhs);
                let rhs = if let Some(value) = immediate_value(eu, locations, *rhs) {
                    PredicateRhs::Constant(value.0, value.1)
                } else {
                    PredicateRhs::Register(canonical_identity_register(eu, locations, *rhs))
                };
                return Some((PredicateKey { lhs, kind, rhs }, inverted));
            }
            _ => return None,
        }
    }
    None
}

fn canonical_identity_register(
    eu: &ExecutionUnit<RegionedAbsoluteAddr>,
    locations: &HashMap<RegisterId, (BlockId, usize)>,
    mut register: RegisterId,
) -> RegisterId {
    let mut seen = HashSet::default();
    while seen.insert(register) {
        let Some(&(block, index)) = locations.get(&register) else {
            break;
        };
        match &eu.blocks[&block].instructions[index] {
            SIRInstruction::Unary(
                _,
                crate::ir::UnaryOp::Ident | crate::ir::UnaryOp::ToTwoState,
                source,
            ) if same_width(&eu.register_map, register, *source) => register = *source,
            _ => break,
        }
    }
    register
}

fn immediate_value(
    eu: &ExecutionUnit<RegionedAbsoluteAddr>,
    locations: &HashMap<RegisterId, (BlockId, usize)>,
    mut register: RegisterId,
) -> Option<(Vec<u64>, Vec<u64>)> {
    let mut seen = HashSet::default();
    while seen.insert(register) {
        let &(block, index) = locations.get(&register)?;
        match &eu.blocks[&block].instructions[index] {
            SIRInstruction::Imm(_, value) => {
                return Some((value.payload.to_u64_digits(), value.mask.to_u64_digits()));
            }
            SIRInstruction::Unary(
                _,
                crate::ir::UnaryOp::Ident | crate::ir::UnaryOp::ToTwoState,
                source,
            ) if same_width(&eu.register_map, register, *source) => register = *source,
            _ => return None,
        }
    }
    None
}
