//! Share the zero test across a conjunction of zero comparisons.

use super::*;

#[derive(Clone, Copy)]
enum User {
    Unused,
    One(Option<VReg>),
    Multiple,
}
impl User {
    fn record(&mut self, user: Option<VReg>) {
        *self = match *self {
            Self::Unused => Self::One(user),
            Self::One(_) | Self::Multiple => Self::Multiple,
        };
    }
}

// Boolean folds read the original definition of every operand. Stage
// just the sites that change so definitions can borrow the instructions
// and unaffected blocks keep their storage.
#[derive(Default)]
struct Rewrites {
    // Block, instruction, start of the replacement, in traversal order.
    sites: Vec<(usize, usize, usize)>,
    instructions: Vec<MInst>,
}

// Stage allocator state alongside the instruction edits. A failed helper
// request must discard the whole plan, including prior sites in other blocks.
struct Helpers {
    vregs: VRegAllocator,
    descs: Vec<SpillDesc>,
}

impl Helpers {
    fn alloc(&mut self, desc: SpillDesc) -> Result<VReg, VRegAllocError> {
        let value = self.vregs.try_alloc()?;
        self.descs.push(desc);
        Ok(value)
    }
}

impl Rewrites {
    fn stage(
        func: &mut MFunction,
        build: impl FnOnce(&MFunction, &mut Self, &mut Helpers) -> Result<(), VRegAllocError>,
    ) {
        let mut edits = Self::default();
        let mut helpers = Helpers {
            vregs: func.vregs.clone(),
            descs: Vec::new(),
        };
        if build(func, &mut edits, &mut helpers).is_err() {
            return;
        }
        func.vregs = helpers.vregs;
        func.spill_descs.extend(helpers.descs);
        edits.apply(&mut func.blocks);
    }

    fn at(&mut self, block: usize, instruction: usize) -> &mut Vec<MInst> {
        self.sites
            .push((block, instruction, self.instructions.len()));
        &mut self.instructions
    }

    fn apply(self, blocks: &mut [MBlock]) {
        let mut sites = self.sites.into_iter().peekable();
        let count = self.instructions.len();
        let mut code = self.instructions.into_iter();
        for (index, block) in blocks.iter_mut().enumerate() {
            let Some(&(next, _, _)) = sites.peek() else {
                break;
            };
            if index != next {
                continue;
            }
            let original = std::mem::take(&mut block.insts);
            block.insts.reserve(original.len());
            for (pc, inst) in original.into_iter().enumerate() {
                if let Some(&(b, pos, start)) = sites.peek()
                    && (b, pos) == (index, pc)
                {
                    sites.next();
                    let end = sites.peek().map_or(count, |site| site.2);
                    block.insts.extend(code.by_ref().take(end - start));
                } else {
                    block.push(inst);
                }
            }
        }
        debug_assert!(sites.next().is_none() && code.next().is_none());
    }
}

/// An OR tree observed only by zero tests needs a nonzero witness for each
/// inequality. Carry each differing bit to the branch instead of normalizing
/// every leaf separately with SETNE and MOVZX.
pub(super) fn fold_branch_differences(func: &mut MFunction) {
    let count = func.vregs.count() as usize;
    let mut exact = vec![false; count];
    let mut or_inputs = vec![None; count];
    let mut feeds_or = vec![false; count];
    let mut pending = Vec::new();
    for block in &func.blocks {
        for phi in &block.phis {
            pending.extend(phi.sources.iter().map(|&(_, src)| src));
        }
        for inst in &block.insts {
            match *inst {
                MInst::Or { dst, lhs, rhs } | MInst::Or32 { dst, lhs, rhs } => {
                    or_inputs[dst.0 as usize] = Some([lhs, rhs]);
                    feeds_or[lhs.0 as usize] = true;
                    feeds_or[rhs.0 as usize] = true;
                }
                MInst::Branch { .. } => {}
                _ => pending.extend(inst.uses()),
            }
        }
    }
    while let Some(value) = pending.pop() {
        if !std::mem::replace(&mut exact[value.0 as usize], true)
            && let Some(inputs) = or_inputs[value.0 as usize]
        {
            pending.extend(inputs);
        }
    }
    let eligible = |r: VReg| feeds_or[r.0 as usize] && !exact[r.0 as usize];
    let eligible_comparison = |inst: &MInst| match *inst {
        MInst::Cmp {
            dst,
            kind: CmpKind::Ne,
            ..
        }
        | MInst::CmpImm {
            dst,
            kind: CmpKind::Ne,
            imm: 0,
            ..
        } => eligible(dst),
        _ => false,
    };
    if !func
        .blocks
        .iter()
        .flat_map(|b| &b.insts)
        .any(eligible_comparison)
    {
        return;
    }
    let zeros = known_bits::known_zeros(func);
    let fits_word = |r: VReg| !zeros[r.0 as usize] <= u64::from(u32::MAX);
    for block in &mut func.blocks {
        for inst in &mut block.insts {
            // A differing bit must survive even an OR32 in the use tree.
            match *inst {
                MInst::Cmp {
                    dst,
                    lhs,
                    rhs,
                    kind: CmpKind::Ne,
                } if eligible(dst) && fits_word(lhs) && fits_word(rhs) => {
                    *inst = MInst::Xor32 { dst, lhs, rhs };
                }
                MInst::CmpImm {
                    dst,
                    lhs,
                    imm: 0,
                    kind: CmpKind::Ne,
                } if eligible(dst) && fits_word(lhs) => {
                    *inst = MInst::Mov { dst, src: lhs };
                }
                _ => {}
            }
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct TreeOp {
    and: bool,
    word32: bool,
}

fn schedule_bitwise_tree(
    op: TreeOp,
    dst: VReg,
    positive: &[(VReg, usize)],
    negative: &[(VReg, usize)],
    vregs: &mut VRegAllocator,
    descs: &mut Vec<SpillDesc>,
    scheduled: &mut Vec<(usize, MInst)>,
) -> Option<MInst> {
    fn instruction(op: TreeOp, dst: VReg, lhs: VReg, rhs: VReg) -> MInst {
        match (op.and, op.word32) {
            (true, false) => MInst::And { dst, lhs, rhs },
            (true, true) => MInst::And32 { dst, lhs, rhs },
            (false, false) => MInst::Or { dst, lhs, rhs },
            (false, true) => MInst::Or32 { dst, lhs, rhs },
        }
    }
    fn tree(
        op: TreeOp,
        values: &[(VReg, usize)],
        vregs: &mut VRegAllocator,
        scheduled: &mut Vec<(usize, MInst)>,
    ) -> Option<(VReg, usize)> {
        if values.len() == 1 {
            return Some(values[0]);
        }
        let middle = values.len() / 2;
        let (lhs, lhs_ready) = tree(op, &values[..middle], vregs, scheduled)?;
        let (rhs, rhs_ready) = tree(op, &values[middle..], vregs, scheduled)?;
        let dst = vregs.try_alloc().ok()?;
        let ready = lhs_ready.max(rhs_ready);
        scheduled.push((ready, instruction(op, dst, lhs, rhs)));
        Some((dst, ready))
    }

    // Several roots may already have scheduled instructions in this block.
    // On exhaustion rewind just the current root, including both subtrees.
    let checkpoint = scheduled.len();
    let mut next = vregs.clone();
    let root = (|| {
        let positive = if positive.is_empty() {
            None
        } else {
            Some(tree(op, positive, &mut next, scheduled)?.0)
        };
        let result = if negative.is_empty() {
            positive?
        } else {
            let (negative, position) = tree(
                TreeOp { and: !op.and, ..op },
                negative,
                &mut next,
                scheduled,
            )?;
            let inverted = next.try_alloc().ok()?;
            scheduled.push((
                position,
                MInst::BitNot {
                    dst: inverted,
                    src: negative,
                },
            ));
            if let Some(positive) = positive {
                return Some(instruction(op, dst, inverted, positive));
            }
            inverted
        };
        Some(if op.word32 {
            MInst::Mov32 { dst, src: result }
        } else {
            MInst::Mov { dst, src: result }
        })
    })();
    if root.is_some() {
        descs.resize_with(next.count() as usize, SpillDesc::transient);
        *vregs = next;
    } else {
        scheduled.truncate(checkpoint);
    }
    root
}

/// Shorten private chains without duplicating any shared subexpression. Fold
/// complemented leaves with De Morgan's law so an ANDN chain becomes an OR
/// tree followed by one ANDN, instead of losing the target's NOT/AND fusion.
pub(super) fn balance_private_bitwise_trees(func: &mut MFunction) {
    #[derive(Clone, Copy)]
    enum Definition {
        Binary(TreeOp, VReg, VReg),
        Not(VReg),
    }
    fn operands(inst: &MInst) -> Option<(TreeOp, VReg, VReg)> {
        let (and, word32, lhs, rhs) = match *inst {
            MInst::And { lhs, rhs, .. } => (true, false, lhs, rhs),
            MInst::And32 { lhs, rhs, .. } => (true, true, lhs, rhs),
            MInst::Or { lhs, rhs, .. } => (false, false, lhs, rhs),
            MInst::Or32 { lhs, rhs, .. } => (false, true, lhs, rhs),
            _ => return None,
        };
        Some((TreeOp { and, word32 }, lhs, rhs))
    }
    let mut definitions = vec![None; func.vregs.count() as usize];
    let mut available = vec![None; definitions.len()];
    let mut users = vec![User::Unused; definitions.len()];
    for (bi, block) in func.blocks.iter().enumerate() {
        for phi in &block.phis {
            for &(_, source) in &phi.sources {
                users[source.0 as usize].record(None);
            }
        }
        for (index, inst) in block.insts.iter().enumerate() {
            if let Some(dst) = inst.def() {
                available[dst.0 as usize] = Some((bi, index + 1));
                // Only these facts participate in tree matching. Retaining
                // every full instruction (and every user list) is unnecessary.
                let definition = if let Some((op, lhs, rhs)) = operands(inst) {
                    Some(Definition::Binary(op, lhs, rhs))
                } else if let MInst::BitNot { src, .. } = inst {
                    Some(Definition::Not(*src))
                } else {
                    None
                };
                definitions[dst.0 as usize] = definition.map(|definition| (bi, definition));
            }
            for source in inst.uses() {
                users[source.0 as usize].record(inst.def());
            }
        }
    }
    for (bi, block) in func.blocks.iter_mut().enumerate() {
        let original = std::mem::take(&mut block.insts);
        let mut scheduled = Vec::new();
        let ready = |value: VReg| {
            let position = available[value.0 as usize]
                .filter(|&(owner, _)| owner == bi)
                .map_or(0, |(_, position)| position);
            (value, position)
        };
        for inst in original {
            let Some((op, lhs, rhs)) = operands(&inst) else {
                block.push(inst);
                continue;
            };
            let dst = inst.def().unwrap();
            if let User::One(Some(user)) = users[dst.0 as usize]
                && let Some((owner, parent)) = &definitions[user.0 as usize]
                && *owner == bi
                && matches!(parent, Definition::Binary(parent_op, _, _) if *parent_op == op)
            {
                block.push(inst);
                continue;
            }
            let mut stack = vec![(rhs, 1usize), (lhs, 1usize)];
            let mut positive = Vec::new();
            let mut negative = Vec::new();
            let mut depth = 0;
            while let Some((value, level)) = stack.pop() {
                depth = depth.max(level);
                if matches!(users[value.0 as usize], User::One(_))
                    && let Some((owner, definition)) = &definitions[value.0 as usize]
                    && *owner == bi
                {
                    if let Definition::Binary(child_op, a, b) = *definition
                        && child_op == op
                    {
                        stack.extend([(b, level + 1), (a, level + 1)]);
                        continue;
                    }
                    if let Definition::Not(src) = *definition {
                        negative.push(ready(src));
                        continue;
                    }
                }
                positive.push(ready(value));
            }
            let count = positive.len() + negative.len();
            if count < 6
                || (negative.len() < 2 && depth <= count.next_power_of_two().ilog2() as usize)
            {
                block.push(inst);
                continue;
            }
            let root = schedule_bitwise_tree(
                op,
                dst,
                &positive,
                &negative,
                &mut func.vregs,
                &mut func.spill_descs,
                &mut scheduled,
            );
            block.push(root.unwrap_or(inst));
        }
        if !scheduled.is_empty() {
            // Rebuilding at the root would keep every leaf live until then.
            // Reduce each subtree as soon as its captured SSA operands exist;
            // only pure arithmetic moves, never loads or observable effects.
            // Stable order also keeps same-position children before parents.
            scheduled.sort_by_key(|&(position, _)| position);
            let mut scheduled = scheduled.into_iter().peekable();
            let rewritten = std::mem::take(&mut block.insts);
            for (position, inst) in rewritten.into_iter().enumerate() {
                while scheduled.peek().is_some_and(|&(at, _)| at == position) {
                    block.push(scheduled.next().unwrap().1);
                }
                block.push(inst);
            }
            debug_assert!(scheduled.next().is_none());
        }
    }
}

/// With normalized booleans, `other & (condition == 0)` is an ANDN. Keep
/// comparisons which have other users, or whose inputs are wider truth values.
pub(super) fn fold_inverted_conjunctions(func: &mut MFunction) {
    if !func.target_features.bmi1() {
        return;
    }
    Rewrites::stage(func, plan_inverted_conjunctions);
}

fn plan_inverted_conjunctions(
    func: &MFunction,
    edits: &mut Rewrites,
    helpers: &mut Helpers,
) -> Result<(), VRegAllocError> {
    let zeros = known_bits::known_zeros(func);
    let mut definitions = vec![None; func.vregs.count() as usize];
    let mut uses = vec![0usize; definitions.len()];
    for block in &func.blocks {
        for phi in &block.phis {
            for &(_, source) in &phi.sources {
                uses[source.0 as usize] += 1;
            }
        }
        for inst in &block.insts {
            if let Some(dst) = inst.def() {
                definitions[dst.0 as usize] = Some(inst);
            }
            for source in inst.uses() {
                uses[source.0 as usize] += 1;
            }
        }
    }
    let is_boolean = |value: VReg| zeros[value.0 as usize] & !1 == !1;
    for (index, block) in func.blocks.iter().enumerate() {
        for (pc, inst) in block.insts.iter().enumerate() {
            if let MInst::And { dst, lhs, rhs } | MInst::And32 { dst, lhs, rhs } = *inst {
                for (comparison, other) in [(lhs, rhs), (rhs, lhs)] {
                    if uses[comparison.0 as usize] != 1 || !is_boolean(other) {
                        continue;
                    }
                    if let Some(MInst::CmpImm {
                        lhs: condition,
                        imm: 0,
                        kind: CmpKind::Eq,
                        ..
                    }) = definitions[comparison.0 as usize]
                        && is_boolean(*condition)
                    {
                        let inverted = helpers.alloc(SpillDesc::transient())?;
                        let block = edits.at(index, pc);
                        block.push(MInst::BitNot {
                            dst: inverted,
                            src: *condition,
                        });
                        block.push(MInst::And32 {
                            dst,
                            lhs: inverted,
                            rhs: other,
                        });
                        break;
                    }
                }
            }
        }
    }
    Ok(())
}

/// Recover a scalar choice from `b ^ ((a ^ b) & -condition)`. The mask may
/// truncate a packed field only when the arms cannot differ outside that field.
pub(super) fn fold_masked_selects(func: &mut MFunction) {
    Rewrites::stage(func, plan_masked_selects);
}

fn plan_masked_selects(
    func: &MFunction,
    edits: &mut Rewrites,
    helpers: &mut Helpers,
) -> Result<(), VRegAllocError> {
    let zeros = known_bits::known_zeros(func);
    let mut definitions = vec![None; func.vregs.count() as usize];
    for block in &func.blocks {
        for inst in &block.insts {
            if let Some(dst) = inst.def() {
                definitions[dst.0 as usize] = Some(inst);
            }
        }
    }
    let definition = |value: VReg| definitions[value.0 as usize];
    let constant = |value: VReg| match definition(value) {
        Some(MInst::LoadImm { value, .. }) => Some(*value),
        _ => None,
    };
    for (index, block) in func.blocks.iter().enumerate() {
        for (pc, inst) in block.insts.iter().enumerate() {
            let (dst, lhs, rhs, word32) = match *inst {
                MInst::Xor { dst, lhs, rhs } => (dst, lhs, rhs, false),
                MInst::Xor32 { dst, lhs, rhs } => (dst, lhs, rhs, true),
                _ => {
                    continue;
                }
            };
            let mut replacement = None;
            for (false_val, masked) in [(lhs, rhs), (rhs, lhs)] {
                let (first, second, and_mask) = match definition(masked) {
                    Some(MInst::And { lhs, rhs, .. }) => (*lhs, *rhs, u64::MAX),
                    Some(MInst::And32 { lhs, rhs, .. }) => (*lhs, *rhs, u64::from(u32::MAX)),
                    _ => continue,
                };
                for (difference, mut mask_value) in [(first, second), (second, first)] {
                    let (a, b, xor_mask) = match definition(difference) {
                        Some(MInst::Xor { lhs, rhs, .. }) => (*lhs, *rhs, u64::MAX),
                        Some(MInst::Xor32 { lhs, rhs, .. }) => (*lhs, *rhs, u64::from(u32::MAX)),
                        _ => continue,
                    };
                    let true_val = if a == false_val {
                        b
                    } else if b == false_val {
                        a
                    } else {
                        continue;
                    };
                    let mut mask = and_mask & xor_mask;
                    let condition = loop {
                        match definition(mask_value) {
                            Some(MInst::AndImm { src, imm, .. }) => {
                                mask &= imm;
                                mask_value = *src;
                            }
                            Some(MInst::AndImm32 { src, imm, .. }) => {
                                mask &= u64::from(*imm);
                                mask_value = *src;
                            }
                            Some(MInst::And { lhs, rhs, .. } | MInst::And32 { lhs, rhs, .. }) => {
                                if matches!(definition(mask_value), Some(MInst::And32 { .. })) {
                                    mask &= u64::from(u32::MAX);
                                }
                                if let Some(value) = constant(*lhs) {
                                    mask &= value;
                                    mask_value = *rhs;
                                } else if let Some(value) = constant(*rhs) {
                                    mask &= value;
                                    mask_value = *lhs;
                                } else {
                                    break None;
                                }
                            }
                            Some(MInst::Neg { src, .. }) => break Some(*src),
                            Some(MInst::Sub { lhs, rhs, .. } | MInst::Sub32 { lhs, rhs, .. })
                                if constant(*lhs) == Some(0) =>
                            {
                                if matches!(definition(mask_value), Some(MInst::Sub32 { .. })) {
                                    mask &= u64::from(u32::MAX);
                                }
                                break Some(*rhs);
                            }
                            _ => break None,
                        }
                    };
                    let Some(cond) = condition else {
                        continue;
                    };
                    let demanded = if word32 {
                        u64::from(u32::MAX)
                    } else {
                        u64::MAX
                    };
                    if zeros[cond.0 as usize] & !1 == !1
                        && demanded & !mask & !(zeros[a.0 as usize] & zeros[b.0 as usize]) == 0
                    {
                        replacement = Some((cond, true_val, false_val));
                        break;
                    }
                }
                if replacement.is_some() {
                    break;
                }
            }
            if let Some((cond, true_val, false_val)) = replacement {
                let block = edits.at(index, pc);
                let result = if word32 {
                    helpers.alloc(SpillDesc::transient())?
                } else {
                    dst
                };
                block.push(MInst::Select {
                    dst: result,
                    cond,
                    true_val,
                    false_val,
                });
                if word32 {
                    block.push(MInst::Mov32 { dst, src: result });
                }
            }
        }
    }
    Ok(())
}

fn tested_bits(mut value: VReg, definitions: &[Option<&MInst>]) -> (VReg, u64) {
    let mut mask = u64::MAX;
    loop {
        match &definitions[value.0 as usize] {
            Some(MInst::AndImm { src, imm, .. }) => {
                mask &= imm;
                value = *src;
            }
            Some(MInst::AndImm32 { src, imm, .. }) => {
                mask &= u64::from(*imm);
                value = *src;
            }
            Some(MInst::And { lhs, rhs, .. } | MInst::And32 { lhs, rhs, .. }) => {
                let pair =
                    [(*lhs, *rhs), (*rhs, *lhs)]
                        .into_iter()
                        .find_map(|(source, constant)| {
                            if let Some(MInst::LoadImm { value, .. }) =
                                definitions[constant.0 as usize]
                            {
                                Some((source, *value))
                            } else {
                                None
                            }
                        });
                let Some((source, constant)) = pair else {
                    return (value, mask);
                };
                if matches!(definitions[value.0 as usize], Some(MInst::And32 { .. })) {
                    mask &= u64::from(u32::MAX);
                }
                mask &= constant;
                value = source;
            }
            Some(MInst::ShrImm { src, imm, .. }) => {
                mask = mask.checked_shl(u32::from(*imm)).unwrap_or(0);
                value = *src;
            }
            Some(MInst::ShlImm { src, imm, .. }) => {
                mask = mask.checked_shr(u32::from(*imm)).unwrap_or(0);
                value = *src;
            }
            Some(MInst::Mov { src, .. }) => value = *src,
            Some(MInst::Mov32 { src, .. }) => {
                mask &= u64::from(u32::MAX);
                value = *src;
            }
            _ => return (value, mask),
        }
    }
}

pub(super) fn fold_zero_conjunctions(func: &mut MFunction) {
    Rewrites::stage(func, plan_zero_conjunctions);
}

fn plan_zero_conjunctions(
    func: &MFunction,
    edits: &mut Rewrites,
    helpers: &mut Helpers,
) -> Result<(), VRegAllocError> {
    let mut definitions = vec![None; func.vregs.count() as usize];
    let mut users = vec![User::Unused; func.vregs.count() as usize];
    for block in &func.blocks {
        for phi in &block.phis {
            for &(_, value) in &phi.sources {
                users[value.0 as usize].record(None);
            }
        }
        for inst in &block.insts {
            if let Some(dst) = inst.def() {
                definitions[dst.0 as usize] = Some(inst);
            }
            for value in inst.uses() {
                users[value.0 as usize].record(inst.def());
            }
        }
    }
    let and_operands = |value: VReg| match &definitions[value.0 as usize] {
        Some(MInst::And { lhs, rhs, .. } | MInst::And32 { lhs, rhs, .. }) => Some((*lhs, *rhs)),
        _ => None,
    };
    for (index, block) in func.blocks.iter().enumerate() {
        for (pc, inst) in block.insts.iter().enumerate() {
            let Some(dst) = inst.def() else {
                continue;
            };
            let Some((lhs, rhs)) = and_operands(dst) else {
                continue;
            };
            // Visit only roots of private AND trees. Shared subtrees remain
            // leaves, bounding the total walk by the original instruction count.
            if let User::One(Some(user)) = users[dst.0 as usize]
                && and_operands(user).is_some()
            {
                continue;
            }
            let mut stack = vec![rhs, lhs];
            let mut tested = Vec::new();
            let mut other = Vec::new();
            while let Some(value) = stack.pop() {
                if matches!(users[value.0 as usize], User::One(_)) {
                    if let Some((lhs, rhs)) = and_operands(value) {
                        stack.extend([rhs, lhs]);
                        continue;
                    }
                    if let Some(MInst::CmpImm {
                        lhs,
                        imm: 0,
                        kind: CmpKind::Eq,
                        ..
                    }) = definitions[value.0 as usize]
                    {
                        tested.push(*lhs);
                        continue;
                    }
                }
                other.push(value);
            }
            if tested.len() < 2 {
                continue;
            }
            let block = edits.at(index, pc);
            let mut groups = Vec::<(VReg, u64)>::new();
            let mut group_indices = HashMap::<VReg, usize>::default();
            for value in tested {
                let (source, mask) = tested_bits(value, &definitions);
                if let Some(&index) = group_indices.get(&source) {
                    groups[index].1 |= mask;
                } else {
                    group_indices.insert(source, groups.len());
                    groups.push((source, mask));
                }
            }
            let mut tested = Vec::new();
            for (source, mask) in groups {
                let value = if mask == u64::MAX {
                    source
                } else {
                    let value = helpers.alloc(SpillDesc::transient())?;
                    if i32::try_from(mask as i64).is_ok() {
                        block.push(MInst::AndImm {
                            dst: value,
                            src: source,
                            imm: mask,
                        });
                    } else if let Ok(mask) = u32::try_from(mask) {
                        block.push(MInst::AndImm32 {
                            dst: value,
                            src: source,
                            imm: mask,
                        });
                    } else {
                        let constant = helpers.alloc(SpillDesc::remat(mask))?;
                        block.push(MInst::LoadImm {
                            dst: constant,
                            value: mask,
                        });
                        block.push(MInst::And {
                            dst: value,
                            lhs: source,
                            rhs: constant,
                        });
                    }
                    value
                };
                tested.push(value);
            }
            let mut combined = tested[0];
            for value in tested.into_iter().skip(1) {
                let next = helpers.alloc(SpillDesc::transient())?;
                block.push(MInst::Or {
                    dst: next,
                    lhs: combined,
                    rhs: value,
                });
                combined = next;
            }
            let comparison = if other.is_empty() {
                dst
            } else {
                helpers.alloc(SpillDesc::transient())?
            };
            block.push(MInst::CmpImm {
                dst: comparison,
                lhs: combined,
                imm: 0,
                kind: CmpKind::Eq,
            });
            let mut combined = comparison;
            let count = other.len();
            for (position, value) in other.into_iter().enumerate() {
                let next = if position + 1 == count {
                    dst
                } else {
                    helpers.alloc(SpillDesc::transient())?
                };
                // One conjunct is a normalized comparison, so only bit zero
                // of every other conjunct can influence the result.
                block.push(MInst::And32 {
                    dst: next,
                    lhs: combined,
                    rhs: value,
                });
                combined = next;
            }
        }
    }
    Ok(())
}

/// Fold remaining narrow bitwise and 1-bit boolean idioms after BMI1 `andn`
/// and De Morgan tree balancing have already run:
///
/// - `(~x) & mask` -> `x ^ mask` (`XorImm32`) when `x` has no possible one-bits
///   outside `mask` (`possible_ones[x] & !mask == 0`).
/// - `(-x) & 1` -> `x` when `possible_ones[x] <= 1`, else `x & 1`.
/// - `(x != 0)` / `(x == 1)` -> `x` when `possible_ones[x] <= 1`.
/// - `(x == 0)` / `(x != 1)` -> `x ^ 1` (`XorImm32`) when `possible_ones[x] <= 1`
///   and the comparison is not exclusively consumed by a `Branch`/`Select`
///   condition that can reuse flags directly.
/// - `XorImm` / `XorImm32` zero-identity and adjacent chain collapsing.
pub(super) fn fold_one_bit_idioms(func: &mut MFunction) {
    let value_count = func.vregs.count() as usize;
    let mut constants: HashMap<VReg, u64> = HashMap::default();
    let mut bit_nots: HashMap<VReg, VReg> = HashMap::default();
    let mut negs: HashMap<VReg, VReg> = HashMap::default();
    let mut xor_imms: HashMap<VReg, (VReg, u64)> = HashMap::default();
    let mut xor_imms32: HashMap<VReg, (VReg, u32)> = HashMap::default();
    let mut use_counts = vec![0usize; value_count];
    let mut cond_only_uses = vec![0usize; value_count];

    for block in &func.blocks {
        for phi in &block.phis {
            for &(_, src) in &phi.sources {
                use_counts[src.0 as usize] += 1;
            }
        }
        for inst in &block.insts {
            for src in inst.uses() {
                use_counts[src.0 as usize] += 1;
            }
            match *inst {
                MInst::Branch { cond, .. } => {
                    cond_only_uses[cond.0 as usize] += 1;
                }
                MInst::Select {
                    cond,
                    true_val,
                    false_val,
                    ..
                } if cond != true_val && cond != false_val => {
                    cond_only_uses[cond.0 as usize] += 1;
                }
                MInst::LoadImm { dst, value } => {
                    constants.insert(dst, value);
                }
                MInst::BitNot { dst, src } => {
                    bit_nots.insert(dst, src);
                }
                MInst::Neg { dst, src } => {
                    negs.insert(dst, src);
                }
                MInst::XorImm { dst, src, imm } => {
                    xor_imms.insert(dst, (src, imm));
                }
                MInst::XorImm32 { dst, src, imm } => {
                    xor_imms32.insert(dst, (src, imm));
                }
                _ => {}
            }
        }
    }

    let possible_ones = global_possible_one_bits(func, &constants);
    let bits = |v: VReg| possible_bits(v, &possible_ones, &constants);
    let is_single_cond =
        |v: VReg| use_counts[v.0 as usize] == 1 && cond_only_uses[v.0 as usize] == 1;

    for block in &mut func.blocks {
        for inst in &mut block.insts {
            match *inst {
                MInst::AndImm32 { dst, src, imm } => {
                    if let Some(&orig) = bit_nots.get(&src)
                        && (bits(orig) & !u64::from(imm)) == 0
                    {
                        *inst = if imm == 0 {
                            MInst::LoadImm { dst, value: 0 }
                        } else {
                            MInst::XorImm32 {
                                dst,
                                src: orig,
                                imm,
                            }
                        };
                    } else if imm == 1
                        && let Some(&orig) = negs.get(&src)
                    {
                        *inst = if bits(orig) <= 1 {
                            MInst::Mov { dst, src: orig }
                        } else {
                            MInst::AndImm32 {
                                dst,
                                src: orig,
                                imm: 1,
                            }
                        };
                    }
                }
                MInst::AndImm { dst, src, imm } => {
                    if let Some(&orig) = bit_nots.get(&src)
                        && imm <= u64::from(u32::MAX)
                        && (bits(orig) & !imm) == 0
                    {
                        *inst = if imm == 0 {
                            MInst::LoadImm { dst, value: 0 }
                        } else {
                            MInst::XorImm32 {
                                dst,
                                src: orig,
                                imm: imm as u32,
                            }
                        };
                    } else if imm == 1
                        && let Some(&orig) = negs.get(&src)
                    {
                        *inst = if bits(orig) <= 1 {
                            MInst::Mov { dst, src: orig }
                        } else {
                            MInst::AndImm32 {
                                dst,
                                src: orig,
                                imm: 1,
                            }
                        };
                    }
                }
                MInst::CmpImm {
                    dst,
                    lhs,
                    imm: 0,
                    kind: CmpKind::Ne,
                }
                | MInst::CmpImm {
                    dst,
                    lhs,
                    imm: 1,
                    kind: CmpKind::Eq,
                } if bits(lhs) <= 1 => {
                    *inst = MInst::Mov { dst, src: lhs };
                }
                MInst::CmpImm {
                    dst,
                    lhs,
                    imm: 0,
                    kind: CmpKind::Eq,
                }
                | MInst::CmpImm {
                    dst,
                    lhs,
                    imm: 1,
                    kind: CmpKind::Ne,
                } if bits(lhs) <= 1 && !is_single_cond(dst) => {
                    *inst = MInst::XorImm32 {
                        dst,
                        src: lhs,
                        imm: 1,
                    };
                }
                MInst::XorImm { dst, src, imm } => {
                    if imm == 0 {
                        *inst = MInst::Mov { dst, src };
                    } else if let Some(&(orig, prev)) = xor_imms.get(&src) {
                        let combined = prev ^ imm;
                        if combined == 0 {
                            *inst = MInst::Mov { dst, src: orig };
                        } else if sign_extended_i32(combined).is_some() {
                            *inst = MInst::XorImm {
                                dst,
                                src: orig,
                                imm: combined,
                            };
                        }
                    }
                }
                MInst::XorImm32 { dst, src, imm } => {
                    if imm == 0 {
                        *inst = MInst::Mov32 { dst, src };
                    } else if let Some(&(orig, prev)) = xor_imms32.get(&src) {
                        let combined = prev ^ imm;
                        *inst = if combined == 0 {
                            MInst::Mov32 { dst, src: orig }
                        } else {
                            MInst::XorImm32 {
                                dst,
                                src: orig,
                                imm: combined,
                            }
                        };
                    } else if let Some(&(orig, prev)) = xor_imms.get(&src) {
                        let combined = (prev as u32) ^ imm;
                        *inst = if combined == 0 {
                            MInst::Mov32 { dst, src: orig }
                        } else {
                            MInst::XorImm32 {
                                dst,
                                src: orig,
                                imm: combined,
                            }
                        };
                    }
                }
                _ => {}
            }
        }
    }
}

/// Move single-use `BitNot` instructions immediately before their same-block
/// `And` / `And32` consumer so x86 emission can fuse them into BMI1 `andn`,
/// even when intervening loads were scheduled between them.
pub(super) fn pair_bitnot_with_and(func: &mut MFunction) {
    if !func.target_features.bmi1() {
        return;
    }
    let value_count = func.vregs.count() as usize;
    let mut use_counts = vec![0usize; value_count];
    for block in &func.blocks {
        for phi in &block.phis {
            for &(_, src) in &phi.sources {
                use_counts[src.0 as usize] += 1;
            }
        }
        for inst in &block.insts {
            for src in inst.uses() {
                use_counts[src.0 as usize] += 1;
            }
        }
    }

    for block in &mut func.blocks {
        let len = block.insts.len();
        if len < 3 {
            continue;
        }
        let mut single_use_not: HashMap<VReg, usize> = HashMap::default();
        let mut deferred = vec![false; len];
        let mut attach_before: Vec<Option<usize>> = vec![None; len];
        let mut any_moved = false;

        for (idx, inst) in block.insts.iter().enumerate() {
            match *inst {
                MInst::BitNot { dst, .. } if use_counts[dst.0 as usize] == 1 => {
                    single_use_not.insert(dst, idx);
                }
                MInst::And { lhs, rhs, .. } | MInst::And32 { lhs, rhs, .. } => {
                    let chosen = single_use_not
                        .get(&rhs)
                        .copied()
                        .or_else(|| single_use_not.get(&lhs).copied());
                    if let Some(not_idx) = chosen
                        && not_idx + 1 < idx
                    {
                        deferred[not_idx] = true;
                        attach_before[idx] = Some(not_idx);
                        any_moved = true;
                    }
                }
                _ => {}
            }
        }

        if !any_moved {
            continue;
        }
        let orig = std::mem::take(&mut block.insts);
        let mut rewritten = Vec::with_capacity(len);
        for (idx, inst) in orig.iter().enumerate() {
            if deferred[idx] {
                continue;
            }
            if let Some(not_idx) = attach_before[idx] {
                rewritten.push(orig[not_idx].clone());
            }
            rewritten.push(inst.clone());
        }
        block.insts = rewritten;
    }
}

#[cfg(test)]
mod tests;
