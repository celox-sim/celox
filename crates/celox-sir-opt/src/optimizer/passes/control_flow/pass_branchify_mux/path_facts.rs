//! Boolean aliases, edge facts, and predicate identity queries.

use super::*;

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
            SIRInstruction::Unary(_, crate::ir::UnaryOp::Ident, source) => {
                register = *source;
            }
            SIRInstruction::Unary(_, crate::ir::UnaryOp::ToTwoState, source)
                if allowed_conditions.is_none_or(|allowed| allowed.contains(source)) =>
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
        reg: (u32, bool),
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
            let (root, inverted) =
                resolve_boolean_alias(eu, def_locations, *cond, allowed_conditions);
            let reg_id = interner.intern(PathFactKey::Register(root));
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
                reg: (reg_id, inverted),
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
                reg: (reg_id, reg_inverted),
                pred,
            },
            Some(truth),
        ) if (truth && *true_target == target) || (!truth && *false_target == target) => {
            let mut out = [(*reg_id, truth ^ *reg_inverted), (0, false)];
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
) -> Option<bool> {
    let (root, inverted) = resolve_boolean_alias(eu, def_locations, condition, allowed_conditions);
    if let Some(id) = interner.lookup(&PathFactKey::Register(root))
        && let Some(value) = lookup_edge_fact(facts, added, id)
    {
        return Some(value ^ inverted);
    }
    if allowed_conditions.is_some() {
        return None;
    }
    let (predicate, predicate_inverted) = predicate_key(eu, def_locations, condition)?;
    let value = known_predicate_truth_compact(interner, facts, added, &predicate)?;
    Some(value ^ predicate_inverted)
}

fn known_predicate_truth_compact(
    interner: &FactInterner,
    facts: &[(u32, bool)],
    added: &[(u32, bool)],
    query: &PredicateKey,
) -> Option<bool> {
    if let Some(id) = interner.lookup(&PathFactKey::Predicate(query.clone()))
        && let Some(value) = lookup_edge_fact(facts, added, id)
    {
        return Some(value);
    }
    for &(id, value) in added.iter().chain(facts.iter()) {
        let PathFactKey::Predicate(fact) = interner.get(id) else {
            continue;
        };
        if fact.lhs != query.lhs {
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

pub(super) fn facts_on_edge_map<'a>(
    eu: &ExecutionUnit<RegionedAbsoluteAddr>,
    def_locations: &HashMap<RegisterId, (BlockId, usize)>,
    predecessor: BlockId,
    target: BlockId,
    edge_truth: Option<bool>,
    result: &'a mut HashMap<PathFactKey, bool>,
    allowed_conditions: Option<&HashSet<RegisterId>>,
) -> Option<&'a HashMap<PathFactKey, bool>> {
    let block = eu.blocks.get(&predecessor)?;
    match (&block.terminator, edge_truth) {
        (SIRTerminator::Jump(destination, _), None) if *destination == target => {}
        (
            SIRTerminator::Branch {
                cond,
                true_block,
                false_block,
            },
            Some(truth),
        ) if (truth && true_block.0 == target) || (!truth && false_block.0 == target) => {
            let (root, inverted) =
                resolve_boolean_alias(eu, def_locations, *cond, allowed_conditions);
            let root_truth = truth ^ inverted;
            let register_key = PathFactKey::Register(root);
            if result
                .get(&register_key)
                .is_some_and(|known| *known != root_truth)
            {
                return None;
            }
            result.insert(register_key, root_truth);
            if allowed_conditions.is_none()
                && let Some((predicate, predicate_inverted)) =
                    predicate_key(eu, def_locations, *cond)
            {
                let predicate_truth = truth ^ predicate_inverted;
                let key = PathFactKey::Predicate(predicate);
                if result
                    .get(&key)
                    .is_some_and(|known| *known != predicate_truth)
                {
                    return None;
                }
                result.insert(key, predicate_truth);
            }
        }
        _ => return None,
    }
    Some(result)
}

pub(super) fn known_condition_truth_map(
    eu: &ExecutionUnit<RegionedAbsoluteAddr>,
    def_locations: &HashMap<RegisterId, (BlockId, usize)>,
    facts: &HashMap<PathFactKey, bool>,
    condition: RegisterId,
    allowed_conditions: Option<&HashSet<RegisterId>>,
) -> Option<bool> {
    let (root, inverted) = resolve_boolean_alias(eu, def_locations, condition, allowed_conditions);
    if let Some(value) = facts.get(&PathFactKey::Register(root)) {
        return Some(*value ^ inverted);
    }
    if allowed_conditions.is_some() {
        return None;
    }
    let (predicate, predicate_inverted) = predicate_key(eu, def_locations, condition)?;
    let value = known_predicate_truth(facts, &predicate)?;
    Some(value ^ predicate_inverted)
}

fn known_predicate_truth(facts: &HashMap<PathFactKey, bool>, query: &PredicateKey) -> Option<bool> {
    if let Some(value) = facts.get(&PathFactKey::Predicate(query.clone())) {
        return Some(*value);
    }
    let same_lhs = |key: &PredicateKey| key.lhs == query.lhs;
    for (fact, &value) in facts {
        let PathFactKey::Predicate(fact) = fact else {
            continue;
        };
        if !same_lhs(fact) {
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
            ) => register = *source,
            SIRInstruction::Binary(_, lhs, op, rhs)
                if matches!(
                    op,
                    crate::ir::BinaryOp::Eq
                        | crate::ir::BinaryOp::EqWildcard
                        | crate::ir::BinaryOp::Ne
                        | crate::ir::BinaryOp::NeWildcard
                ) =>
            {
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
            ) => register = *source,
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
            ) => register = *source,
            _ => return None,
        }
    }
    None
}
