//! Register publications observed only through a small set of constant
//! comparisons (`==`, `!=`, `<`, `<=`, `>`, `>=`).
use super::*;

/// Maximum distinct constant comparison predicates tracked for one register
/// home before falling back to whole-value change detection.
const MAX_PREDICATES: usize = 4;

/// Canonical comparison operator against a constant threshold.
///
/// Complementary operators (`Eq`/`Ne`, `LtU`/`GeU`, `LeU`/`GtU`, `LtS`/`GeS`,
/// `LeS`/`GtS`) share the same truth-change boundary (`p(old) != p(new)`), so
/// they normalize to a single canonical operator.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum PredicateOp {
    Eq,
    LtU,
    LeU,
    LtS,
    LeS,
}

impl PredicateOp {
    fn binary_op(self) -> BinaryOp {
        match self {
            Self::Eq => BinaryOp::Eq,
            Self::LtU => BinaryOp::LtU,
            Self::LeU => BinaryOp::LeU,
            Self::LtS => BinaryOp::LtS,
            Self::LeS => BinaryOp::LeS,
        }
    }

    fn is_signed(self) -> bool {
        matches!(self, Self::LtS | Self::LeS)
    }

    /// Normalize `(reg op const)` when `reg_on_left == true` or
    /// `(const op reg)` when `reg_on_left == false` into a canonical operator
    /// with `reg` on the left.
    fn from_binary(op: BinaryOp, reg_on_left: bool) -> Option<Self> {
        match (op, reg_on_left) {
            (BinaryOp::Eq | BinaryOp::Ne | BinaryOp::EqCase | BinaryOp::NeCase, _) => {
                Some(Self::Eq)
            }
            (BinaryOp::LtU | BinaryOp::GeU, true) | (BinaryOp::GtU | BinaryOp::LeU, false) => {
                Some(Self::LtU)
            }
            (BinaryOp::LeU | BinaryOp::GtU, true) | (BinaryOp::GeU | BinaryOp::LtU, false) => {
                Some(Self::LeU)
            }
            (BinaryOp::LtS | BinaryOp::GeS, true) | (BinaryOp::GtS | BinaryOp::LeS, false) => {
                Some(Self::LtS)
            }
            (BinaryOp::LeS | BinaryOp::GtS, true) | (BinaryOp::GeS | BinaryOp::LtS, false) => {
                Some(Self::LeS)
            }
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Predicate {
    pub(crate) width: usize,
    pub(crate) tests: Vec<(PredicateOp, u64)>,
}

fn fits_unsigned_width(value: u64, width: usize) -> bool {
    width >= 64 || (value >> width) == 0
}

fn merge_tests(dst: &mut Vec<(PredicateOp, u64)>, extra: &[(PredicateOp, u64)]) -> bool {
    for &test in extra {
        if !dst.contains(&test) {
            if dst.len() >= MAX_PREDICATES {
                return false;
            }
            dst.push(test);
        }
    }
    dst.sort_unstable();
    true
}

pub(crate) fn homes(program: &LaidOutProgram) -> crate::HashMap<usize, Predicate> {
    let layout = program.layout();
    let schema = &program.runtime.runtime_schema;
    if layout.four_state {
        return Default::default();
    }
    let mut excluded = crate::HashSet::default();
    let mut candidates: crate::HashMap<usize, Predicate> = crate::HashMap::default();
    // A wait flag or an edge observes transitions of the register itself.
    if let Some(settle) = &layout.settle {
        for object in &settle.objects {
            if object
                .partitions
                .iter()
                .any(|&p| p as usize >= settle.partitions)
            {
                excluded.insert(object.start);
            }
        }
    }
    let mut exclude = |addr: &crate::AbsoluteAddr| {
        if let Some(&home) = layout.offsets.get(addr) {
            excluded.insert(home);
        }
    };
    // Copies to distinct homes can forward a change without a load in the
    // consuming partition. Keep those sources sensitive to the whole value.
    for (target, source) in schema
        .settle_partitions
        .iter()
        .flat_map(|plan| &plan.copies)
    {
        if layout.offsets.get(target) != layout.offsets.get(source) {
            exclude(source);
        }
    }
    for addr in crate::edge_plans::event_addresses(program) {
        exclude(&addr);
    }
    for watch in &schema.watches {
        exclude(&watch.signal);
    }
    for observer in &schema.comb_observers {
        for input in &observer.sensitivity {
            exclude(&input.id);
        }
    }
    for (input, _) in &schema.occurrence_probes {
        exclude(&input.id);
    }
    for site in &schema.wait_sites {
        for (signal, _) in &site.terms {
            exclude(signal);
        }
        for gate in site.gates.iter().flatten() {
            for addr in gate.reads() {
                exclude(&addr);
            }
        }
    }
    for unit in &program.sir.updates.observe {
        let operands = compared_operands(unit);
        for inst in unit.blocks.values().flat_map(|b| &b.instructions) {
            if let SIRInstruction::Load(r, a, SIROffset::Static(0), width) = inst
                && a.region == STABLE_REGION
                && let Some(Some(tests)) = operands.get(r)
                && !tests.is_empty()
                && unit
                    .register_map
                    .get(r)
                    .is_some_and(|ty| ty.width() == *width)
                && (2..=64).contains(width)
                && layout.widths.get(&a.absolute_addr()) == Some(width)
                && !layout.unpacked_arrays.contains_key(&a.absolute_addr())
                && let Some(&home) = layout.offsets.get(&a.absolute_addr())
            {
                match candidates.entry(home) {
                    std::collections::hash_map::Entry::Vacant(entry) => {
                        entry.insert(Predicate {
                            width: *width,
                            tests: tests.clone(),
                        });
                    }
                    std::collections::hash_map::Entry::Occupied(mut entry) => {
                        let existing = entry.get_mut();
                        if existing.width != *width || !merge_tests(&mut existing.tests, tests) {
                            excluded.insert(home);
                        }
                    }
                }
                continue;
            }
            for effect in [inst.state_reads(), inst.state_writes()] {
                let Some(addresses) = effect.objects() else {
                    return Default::default();
                };
                excluded.extend(
                    addresses
                        .filter(|a| a.region == STABLE_REGION)
                        .filter_map(|a| layout.offsets.get(&a.absolute_addr())),
                );
            }
        }
    }
    candidates.retain(|home, pred| {
        !excluded.contains(home)
            && (pred.width >= 16 || (pred.tests.len() == 1 && pred.tests[0].0 == PredicateOp::Eq))
    });
    candidates
}

/// A load can be projected only when every use is a constant comparison (up to
/// [`MAX_PREDICATES`] distinct tests), including uses in other blocks. Block
/// arguments and conflicting definitions do not identify a constant.
fn compared_operands(
    unit: &ExecutionUnit<RegionedAbsoluteAddr>,
) -> crate::HashMap<RegisterId, Option<Vec<(PredicateOp, u64)>>> {
    let mut constants = crate::HashMap::default();
    let mut aliases = crate::HashMap::default();
    for block in unit.blocks.values() {
        for &param in &block.params {
            constants.insert(param, None);
        }
        for inst in &block.instructions {
            let Some(reg) = inst.defined_register() else {
                continue;
            };
            let value = match inst {
                SIRInstruction::Imm(_, value)
                    if value.mask.bits() == 0
                        && unit
                            .register_map
                            .get(&reg)
                            .is_some_and(|ty| value.payload.bits() <= ty.width() as u64) =>
                {
                    u64::try_from(&value.payload).ok()
                }
                _ => None,
            };
            constants
                .entry(reg)
                .and_modify(|v| *v = None)
                .or_insert(value);
            if let SIRInstruction::Unary(
                dst,
                celox_sir::UnaryOp::Ident | celox_sir::UnaryOp::ToTwoState,
                src,
            ) = inst
                && unit.register_map.get(dst).map(|ty| ty.width())
                    == unit.register_map.get(src).map(|ty| ty.width())
            {
                aliases.insert(*dst, *src);
            }
        }
    }
    let mut resolved: crate::HashMap<RegisterId, RegisterId> = crate::HashMap::default();
    for &start in aliases.keys() {
        if resolved.contains_key(&start) {
            continue;
        }
        let mut path = Vec::new();
        let mut cur = start;
        let mut visited = crate::HashSet::default();
        while let Some(&src) = aliases.get(&cur) {
            if !visited.insert(cur) {
                break;
            }
            path.push(cur);
            if let Some(&root) = resolved.get(&src) {
                cur = root;
                break;
            }
            cur = src;
        }
        for node in path {
            resolved.insert(node, cur);
        }
    }
    let resolve = |reg: RegisterId| resolved.get(&reg).copied().unwrap_or(reg);
    let mut uses: crate::HashMap<RegisterId, Option<Vec<(PredicateOp, u64)>>> =
        crate::HashMap::default();
    let mut observe = |reg: RegisterId, test: Option<(PredicateOp, u64)>| {
        let reg = resolve(reg);
        match uses.entry(reg) {
            std::collections::hash_map::Entry::Vacant(entry) => {
                entry.insert(test.map(|t| vec![t]));
            }
            std::collections::hash_map::Entry::Occupied(mut entry) => {
                let slot = entry.get_mut();
                match (slot.as_mut(), test) {
                    (Some(list), Some(t)) => {
                        if !merge_tests(list, &[t]) {
                            *slot = None;
                        }
                    }
                    _ => *slot = None,
                }
            }
        }
    };
    for block in unit.blocks.values() {
        for inst in &block.instructions {
            if let SIRInstruction::Unary(
                dst,
                celox_sir::UnaryOp::Ident | celox_sir::UnaryOp::ToTwoState,
                _,
            ) = inst
                && aliases.contains_key(dst)
            {
                continue;
            }
            if let SIRInstruction::Binary(_, a, op, b) = inst
                && PredicateOp::from_binary(*op, true).is_some()
            {
                for (reg, other, reg_on_left) in [(*a, *b, true), (*b, *a, false)] {
                    let test = PredicateOp::from_binary(*op, reg_on_left).and_then(|pred_op| {
                        let reg_width = unit.register_map.get(&reg)?.width();
                        let other_width = unit.register_map.get(&other)?.width();
                        let value = constants.get(&other).copied().flatten()?;
                        let widths_ok = if pred_op.is_signed() {
                            reg_width == other_width
                        } else {
                            reg_width == other_width || fits_unsigned_width(value, reg_width)
                        };
                        widths_ok.then_some((pred_op, value))
                    });
                    observe(reg, test);
                }
            } else {
                inst.for_each_use(|reg| observe(reg, None));
            }
        }
        block.terminator.for_each_use(|reg| observe(reg, None));
    }
    uses
}

/// Compute the truth values seen by the readers on either side of a whole
/// two-state register commit. The commit itself still copies every bit.
pub(super) fn compare(
    instructions: &mut Vec<SIRInstruction<RegionedAbsoluteAddr>>,
    predicate: &Predicate,
    before: RegisterId,
    after: RegisterId,
    mut bit_register: impl FnMut(usize) -> RegisterId,
) -> (RegisterId, RegisterId) {
    if let &[(op, value)] = predicate.tests.as_slice() {
        let constant = bit_register(predicate.width);
        instructions.push(SIRInstruction::Imm(constant, SIRValue::new(value)));
        let b = bit_register(1);
        instructions.push(SIRInstruction::Binary(b, before, op.binary_op(), constant));
        let a = bit_register(1);
        instructions.push(SIRInstruction::Binary(a, after, op.binary_op(), constant));
        return (b, a);
    }
    let mut any_diff: Option<RegisterId> = None;
    for &(op, value) in &predicate.tests {
        let constant = bit_register(predicate.width);
        instructions.push(SIRInstruction::Imm(constant, SIRValue::new(value)));
        let b = bit_register(1);
        instructions.push(SIRInstruction::Binary(b, before, op.binary_op(), constant));
        let a = bit_register(1);
        instructions.push(SIRInstruction::Binary(a, after, op.binary_op(), constant));
        let diff = bit_register(1);
        instructions.push(SIRInstruction::Binary(diff, b, BinaryOp::Xor, a));
        any_diff = Some(match any_diff {
            None => diff,
            Some(prev) => {
                let merged = bit_register(1);
                instructions.push(SIRInstruction::Binary(merged, prev, BinaryOp::Or, diff));
                merged
            }
        });
    }
    let zero = bit_register(1);
    instructions.push(SIRInstruction::Imm(zero, SIRValue::new(0u64)));
    (any_diff.expect("non-empty predicate tests"), zero)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::AbsoluteAddr;
    use crate::ir::RegisterType;
    use celox_sir::{BasicBlock, BlockId, SIRTerminator};

    #[test]
    fn long_alias_chain_preserves_non_comparison_use() {
        let mut block = BasicBlock {
            id: BlockId(0),
            params: Vec::new(),
            instructions: Vec::new(),
            terminator: SIRTerminator::Return,
        };
        let mut register_map = crate::HashMap::default();
        let u32_ty = RegisterType::Bit {
            width: 32,
            signed: false,
        };
        let b1_ty = RegisterType::Bit {
            width: 1,
            signed: false,
        };
        let src_addr = RegionedAbsoluteAddr::from_absolute_addr(
            STABLE_REGION,
            AbsoluteAddr {
                instance_id: celox_design::InstanceId(0),
                var_id: celox_design::StateObjectId(0),
            },
        );
        let dst_addr = RegionedAbsoluteAddr::from_absolute_addr(
            STABLE_REGION,
            AbsoluteAddr {
                instance_id: celox_design::InstanceId(0),
                var_id: celox_design::StateObjectId(1),
            },
        );

        let load_reg = RegisterId(0);
        register_map.insert(load_reg, u32_ty.clone());
        block.instructions.push(SIRInstruction::Load(
            load_reg,
            src_addr,
            SIROffset::Static(0),
            32,
        ));
        let zero = RegisterId(1);
        register_map.insert(zero, u32_ty.clone());
        block
            .instructions
            .push(SIRInstruction::Imm(zero, SIRValue::new(0u64)));
        let cmp = RegisterId(2);
        register_map.insert(cmp, b1_ty);
        block
            .instructions
            .push(SIRInstruction::Binary(cmp, load_reg, BinaryOp::Eq, zero));

        // 12-hop identity alias chain ending in a non-comparison Store.
        let mut prev = load_reg;
        for i in 0..12 {
            let next = RegisterId(3 + i);
            register_map.insert(next, u32_ty.clone());
            block
                .instructions
                .push(SIRInstruction::Unary(next, celox_sir::UnaryOp::Ident, prev));
            prev = next;
        }
        block.instructions.push(SIRInstruction::Store(
            dst_addr,
            SIROffset::Static(0),
            32,
            prev,
            Vec::new(),
            Vec::new(),
        ));

        let unit = ExecutionUnit {
            entry_block_id: BlockId(0),
            blocks: [(BlockId(0), block)].into_iter().collect(),
            register_map,
        };
        let uses = compared_operands(&unit);
        assert_eq!(uses.get(&load_reg), Some(&None));
    }
}
