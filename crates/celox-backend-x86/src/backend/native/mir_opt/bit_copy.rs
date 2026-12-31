//! Bit partition reconstruction and relocated bit-copy groups.

use super::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct SelectTerm {
    cond: VReg,
    true_val: VReg,
    false_val: VReg,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct LinearBitCopy {
    /// Value at the root of this one OR term before tracing through its
    /// shift/mask chain.
    expression: VReg,
    source: VReg,
    /// `output_bit = source_bit + shift`.
    shift: i16,
    /// Output bits which still copy the corresponding source bit.
    output_mask: u64,
}

const MAX_RECONSTRUCTION_TERMS: usize = 64;
const MAX_RECONSTRUCTION_DEPTH: usize = 64;

/// Collapse an OR tree which partitions one value into bit fields and deposits
/// every field back at its original position.
///
/// SIR struct projection followed by reconstruction commonly lowers to:
///
/// ```text
/// ((src >> 0) & m0) << 0 |
/// ((src >> n) & mn) << n | ...
/// ```
///
/// Ordinary GVN cannot see that the complete tree is just `src & union(mask)`,
/// because every field has a different SSA definition.  Track the affine bit
/// position through only the operations which copy bits (`mov`, logical shifts,
/// and immediate masks).  A rewrite is made only when every nonzero OR term
/// copies bits from one source with `output_bit == source_bit`; relocated bits,
/// constants, and mixed sources are rejected.
pub(super) fn fold_reconstructed_bit_partitions(func: &mut MFunction) {
    for block in &mut func.blocks {
        let definitions = block
            .insts
            .iter()
            .enumerate()
            .filter_map(|(index, instruction)| instruction.def().map(|dst| (dst, index)))
            .collect::<HashMap<_, _>>();
        let mut replacements = Vec::new();

        for (index, instruction) in block.insts.iter().enumerate() {
            let dst = match instruction {
                MInst::Or { dst, .. } | MInst::Or32 { dst, .. } => *dst,
                _ => continue,
            };
            let mut terms = Vec::new();
            // A binary tree with N leaves has N - 1 splits. Charge the
            // split even if both children later turn out to be zero.
            let mut splits_left = MAX_RECONSTRUCTION_TERMS - 1;
            if !collect_reconstructed_terms(
                dst,
                u64::MAX,
                &block.insts,
                &definitions,
                &mut terms,
                &mut splits_left,
                0,
            ) || terms.len() < 2
            {
                continue;
            }

            let source = terms[0].source;
            if terms
                .iter()
                .any(|term| term.source != source || term.shift != 0)
            {
                continue;
            }
            let mask = terms
                .iter()
                .fold(0u64, |mask, term| mask | term.output_mask);
            let replacement = if mask == u64::MAX {
                MInst::Mov { dst, src: source }
            } else if mask == u64::from(u32::MAX) {
                MInst::Mov32 { dst, src: source }
            } else if let Ok(imm) = u32::try_from(mask) {
                MInst::AndImm32 {
                    dst,
                    src: source,
                    imm,
                }
            } else if and_imm_ok(mask) {
                MInst::AndImm {
                    dst,
                    src: source,
                    imm: mask,
                }
            } else {
                continue;
            };
            replacements.push((index, replacement));
        }

        for (index, replacement) in replacements {
            block.insts[index] = replacement;
        }
    }
}

#[derive(Clone, Copy)]
enum RelocatedBitGroup {
    Existing(VReg),
    Discarded,
    Rebuild {
        source: VReg,
        shift: i16,
        output_mask: u64,
        terms: usize,
        first_expression: VReg,
    },
    Scatter {
        source: VReg,
        output_mask: u64,
    },
}

#[derive(Clone)]
struct RelocatedBitPlan {
    instruction: usize,
    destination: VReg,
    word32: bool,
    groups: Vec<RelocatedBitGroup>,
}

/// Coalesce same-source bit-copy terms inside a mixed reconstruction.
///
/// A complete reconstruction can contain fields from several sources:
///
/// ```text
/// opaque
///   | (((source >> 42) & 1) << 1)
///   | (((source >> 43) & 1) << 2)
///   | ...
/// ```
///
/// The complete-tree fold above must reject this because the result is not
/// simply `source & mask`.  The repeated terms nevertheless have one exact
/// affine relation, `output_bit = source_bit + shift`, and can be replaced by
/// one shift and mask.  Only maximal OR roots are rebuilt.  A traced term is
/// grouped only when every bypassed definition is single-use, so shared field
/// projections remain available without duplicating their computation.
pub(super) fn fold_relocated_bit_copy_groups(func: &mut MFunction) {
    // A bypassed projection must be private to the reconstructed root across
    // the whole function.  In particular, phi sources are edge uses and must
    // not disappear merely because this pass scans one block at a time.
    let mut use_counts = HashMap::<VReg, usize>::default();
    let mut constants = HashMap::<VReg, u64>::default();
    for block in &func.blocks {
        for phi in &block.phis {
            for &(_, source) in &phi.sources {
                *use_counts.entry(source).or_default() += 1;
            }
        }
        for instruction in &block.insts {
            if let MInst::LoadImm { dst, value } = *instruction {
                constants.insert(dst, value);
            }
            for source in instruction.uses() {
                *use_counts.entry(source).or_default() += 1;
            }
        }
    }
    let possible_ones = global_possible_one_bits(func, &constants);

    for block_index in 0..func.blocks.len() {
        let plans = {
            let block = &func.blocks[block_index];
            let definitions = block
                .insts
                .iter()
                .enumerate()
                .filter_map(|(index, instruction)| instruction.def().map(|dst| (dst, index)))
                .collect::<HashMap<_, _>>();
            let mut nested_or_inputs = HashSet::<VReg>::default();
            for instruction in &block.insts {
                match *instruction {
                    MInst::Or { lhs, rhs, .. } => {
                        for child in [lhs, rhs] {
                            if use_counts.get(&child).copied() == Some(1)
                                && definitions
                                    .get(&child)
                                    .is_some_and(|&i| matches!(block.insts[i], MInst::Or { .. }))
                            {
                                nested_or_inputs.insert(child);
                            }
                        }
                    }
                    MInst::Or32 { lhs, rhs, .. } => {
                        for child in [lhs, rhs] {
                            if use_counts.get(&child).copied() == Some(1)
                                && definitions.get(&child).is_some_and(|&i| {
                                    matches!(block.insts[i], MInst::Or { .. } | MInst::Or32 { .. })
                                })
                            {
                                nested_or_inputs.insert(child);
                            }
                        }
                    }
                    _ => {}
                }
            }

            let mut plans = Vec::new();
            for (instruction, root) in block.insts.iter().enumerate() {
                let (dst, word32) = match root {
                    MInst::Or { dst, .. } => (*dst, false),
                    MInst::Or32 { dst, .. } => (*dst, true),
                    _ => continue,
                };
                if nested_or_inputs.contains(&dst) {
                    continue;
                }

                let root_mask = if word32 {
                    u64::from(u32::MAX)
                } else {
                    u64::MAX
                };
                let mut terms = Vec::new();
                if !collect_relocated_terms(
                    dst,
                    dst,
                    word32,
                    root_mask,
                    &block.insts,
                    &definitions,
                    &use_counts,
                    &mut terms,
                    0,
                ) || terms.len() < 2
                {
                    continue;
                }

                let mut groups = Vec::<RelocatedBitGroup>::new();
                let mut grouped = HashMap::<(VReg, i16), usize>::default();
                let mut shared_terms = Vec::<(usize, (VReg, i16), u64)>::new();
                for term in terms {
                    // A nonzero copied mask normally proves that the affine
                    // displacement remains representable by one machine
                    // shift.  Keep the original expression instead of making
                    // that fact an unchecked release-build precondition.
                    if term.shift.unsigned_abs() >= 64 {
                        groups.push(RelocatedBitGroup::Existing(term.expression));
                        continue;
                    }
                    if !linear_bit_copy_path_is_exclusive(
                        term.expression,
                        term.source,
                        &block.insts,
                        &definitions,
                        &use_counts,
                    ) {
                        shared_terms.push((
                            groups.len(),
                            (term.source, term.shift),
                            term.output_mask,
                        ));
                        groups.push(RelocatedBitGroup::Existing(term.expression));
                        continue;
                    }
                    let key = (term.source, term.shift);
                    if let Some(&group) = grouped.get(&key) {
                        let RelocatedBitGroup::Rebuild {
                            output_mask, terms, ..
                        } = &mut groups[group]
                        else {
                            unreachable!("grouped bit-copy entries are rebuild candidates");
                        };
                        *output_mask |= term.output_mask;
                        *terms += 1;
                    } else {
                        grouped.insert(key, groups.len());
                        groups.push(RelocatedBitGroup::Rebuild {
                            source: term.source,
                            shift: term.shift,
                            output_mask: term.output_mask,
                            terms: 1,
                            first_expression: term.expression,
                        });
                    }
                }

                // Once at least two private terms already pay for a rebuilt
                // shift/mask, including a shared term with the same affine
                // mapping is free.  Its original expression remains for the
                // other use, while this OR root no longer needs the final
                // projection and one extra OR.
                for (existing, key, output_mask) in shared_terms {
                    let Some(&group) = grouped.get(&key) else {
                        continue;
                    };
                    let RelocatedBitGroup::Rebuild {
                        output_mask: grouped_mask,
                        terms,
                        ..
                    } = &mut groups[group]
                    else {
                        unreachable!("grouped bit-copy entries are rebuild candidates");
                    };
                    if *terms >= 2 {
                        *grouped_mask |= output_mask;
                        groups[existing] = RelocatedBitGroup::Discarded;
                    }
                }

                let mut changed = false;
                for group in &mut groups {
                    if let RelocatedBitGroup::Rebuild {
                        terms,
                        first_expression,
                        ..
                    } = *group
                        && terms == 1
                    {
                        *group = RelocatedBitGroup::Existing(first_expression);
                    } else if matches!(
                        group,
                        RelocatedBitGroup::Rebuild { terms, .. } if *terms >= 2
                    ) {
                        changed = true;
                    }
                }

                // Fold 1-bit constant-mask bit-scatters:
                //   `(b << k0) | (b << k1) | ...` -> `(-b) & MASK`
                // where `b` is provably in `{0, 1}`.  Only fold when the
                // eliminated ORs and private shifts strictly exceed the emitted
                // `Neg + And` cost.
                let mut scatter_buckets: HashMap<VReg, Vec<(usize, u8, bool)>> = HashMap::default();
                let mut scatter_order: Vec<VReg> = Vec::new();
                for (group_index, group) in groups.iter().enumerate() {
                    let RelocatedBitGroup::Existing(expr) = *group else {
                        continue;
                    };
                    if let Some((source, shift, private_shifted)) = trace_one_bit_scatter(
                        expr,
                        root_mask,
                        &block.insts,
                        &definitions,
                        &use_counts,
                        &possible_ones,
                        &constants,
                    ) {
                        let entry = scatter_buckets.entry(source).or_insert_with(|| {
                            scatter_order.push(source);
                            Vec::new()
                        });
                        entry.push((group_index, shift, private_shifted));
                    }
                }
                for source in scatter_order {
                    let entries = &scatter_buckets[&source];
                    if entries.len() < 2 {
                        continue;
                    }
                    let mut mask = 0u64;
                    let mut private_shifted_count = 0usize;
                    for &(_, shift, private_shifted) in entries {
                        mask |= 1u64 << shift;
                        if private_shifted {
                            private_shifted_count += 1;
                        }
                    }
                    if mask.count_ones() < 2 {
                        continue;
                    }
                    let emit_cost = if u32::try_from(mask).is_ok() || and_imm_ok(mask) {
                        2
                    } else {
                        3
                    };
                    let saved = (entries.len() - 1) + private_shifted_count;
                    if saved <= emit_cost {
                        continue;
                    }
                    let first_slot = entries[0].0;
                    groups[first_slot] = RelocatedBitGroup::Scatter {
                        source,
                        output_mask: mask,
                    };
                    for &(slot, _, _) in &entries[1..] {
                        groups[slot] = RelocatedBitGroup::Discarded;
                    }
                    changed = true;
                }

                if changed {
                    plans.push(RelocatedBitPlan {
                        instruction,
                        destination: dst,
                        word32,
                        groups,
                    });
                }
            }
            plans
        };

        for plan in plans.into_iter().rev() {
            let Some(replacement) = materialize_relocated_bit_plan(func, &plan) else {
                continue;
            };
            func.blocks[block_index]
                .insts
                .splice(plan.instruction..=plan.instruction, replacement);
        }
    }
}

fn collect_relocated_terms(
    root: VReg,
    value: VReg,
    root_word32: bool,
    output_mask: u64,
    instructions: &[MInst],
    definitions: &HashMap<VReg, usize>,
    use_counts: &HashMap<VReg, usize>,
    terms: &mut Vec<LinearBitCopy>,
    depth: usize,
) -> bool {
    if depth >= MAX_RECONSTRUCTION_DEPTH || terms.len() >= MAX_RECONSTRUCTION_TERMS {
        return false;
    }
    let Some(&definition) = definitions.get(&value) else {
        terms.push(LinearBitCopy {
            expression: value,
            source: value,
            shift: 0,
            output_mask,
        });
        return true;
    };

    // Flatten private 64-bit OR nodes, and also flatten private 32-bit OR
    // nodes when the root itself is `Or32` (since the rebuilt root already
    // truncates bits 32..63).  Under a 64-bit OR root, a nested `Or32` remains
    // a truncation boundary and stays an opaque term.
    let flatten_or = match instructions[definition] {
        MInst::Or { lhs, rhs, .. }
            if value == root || use_counts.get(&value).copied() == Some(1) =>
        {
            Some((lhs, rhs, output_mask))
        }
        MInst::Or32 { lhs, rhs, .. }
            if value == root || (root_word32 && use_counts.get(&value).copied() == Some(1)) =>
        {
            Some((lhs, rhs, output_mask & u64::from(u32::MAX)))
        }
        _ => None,
    };
    if let Some((lhs, rhs, next_mask)) = flatten_or {
        return collect_relocated_terms(
            root,
            lhs,
            root_word32,
            next_mask,
            instructions,
            definitions,
            use_counts,
            terms,
            depth + 1,
        ) && collect_relocated_terms(
            root,
            rhs,
            root_word32,
            next_mask,
            instructions,
            definitions,
            use_counts,
            terms,
            depth + 1,
        );
    }

    let Some(mut term) = trace_linear_bit_copy(value, instructions, definitions, depth + 1) else {
        return false;
    };
    term.expression = value;
    term.output_mask &= output_mask;
    if term.output_mask != 0 {
        terms.push(term);
    }
    true
}

/// If `value` places bit 0 of a provably 1-bit (`0`/`1`) VReg `source` into
/// bit `shift` (with all other bits zero under `root_mask`), return
/// `(source, shift, path_is_exclusive_and_shifted)`.
fn trace_one_bit_scatter(
    value: VReg,
    root_mask: u64,
    instructions: &[MInst],
    definitions: &HashMap<VReg, usize>,
    use_counts: &HashMap<VReg, usize>,
    possible_ones: &[u64],
    constants: &HashMap<VReg, u64>,
) -> Option<(VReg, u8, bool)> {
    let mut current = value;
    let mut total_shift: u32 = 0;
    let mut mask = root_mask;
    let mut exclusive = true;

    for _ in 0..MAX_RECONSTRUCTION_DEPTH {
        let bits = possible_bits(current, possible_ones, constants);
        if bits <= 1 {
            if total_shift >= 64 || (mask & 1) == 0 {
                return None;
            }
            return Some((current, total_shift as u8, exclusive && total_shift > 0));
        }

        let &def_idx = definitions.get(&current)?;
        if use_counts.get(&current).copied() != Some(1) {
            exclusive = false;
        }
        match instructions[def_idx] {
            MInst::Mov { src, .. } => {
                current = src;
            }
            MInst::Mov32 { src, .. } => {
                mask &= u64::from(u32::MAX);
                current = src;
            }
            MInst::AndImm { src, imm, .. } => {
                mask &= imm;
                current = src;
            }
            MInst::AndImm32 { src, imm, .. } => {
                mask &= u64::from(imm);
                current = src;
            }
            MInst::ShlImm { src, imm, .. } => {
                let s = u32::from(imm);
                if s >= 64 || total_shift + s >= 64 {
                    return None;
                }
                mask >>= s;
                total_shift += s;
                current = src;
            }
            _ => return None,
        }
    }
    None
}

fn linear_bit_copy_path_is_exclusive(
    mut value: VReg,
    source: VReg,
    instructions: &[MInst],
    definitions: &HashMap<VReg, usize>,
    use_counts: &HashMap<VReg, usize>,
) -> bool {
    while value != source {
        if use_counts.get(&value).copied() != Some(1) {
            return false;
        }
        let Some(&definition) = definitions.get(&value) else {
            return false;
        };
        value = match instructions[definition] {
            MInst::Mov { src, .. }
            | MInst::Mov32 { src, .. }
            | MInst::AndImm { src, .. }
            | MInst::AndImm32 { src, .. }
            | MInst::ShrImm { src, .. }
            | MInst::ShlImm { src, .. } => src,
            _ => return false,
        };
    }
    true
}

fn materialize_relocated_bit_plan(
    func: &mut MFunction,
    plan: &RelocatedBitPlan,
) -> Option<Vec<MInst>> {
    // The last OR can still run out of IDs after several groups succeeded.
    // Keep the allocator and all new descriptors private until it fits.
    let mut vregs = func.vregs.clone();
    let mut descs = Vec::new();
    let mut fresh = |desc| {
        let value = vregs.try_alloc().ok()?;
        descs.push(desc);
        Some(value)
    };
    let mut instructions = Vec::new();
    let mut values = Vec::with_capacity(plan.groups.len());
    for group in &plan.groups {
        let value = match *group {
            RelocatedBitGroup::Existing(value) => value,
            RelocatedBitGroup::Discarded => continue,
            RelocatedBitGroup::Rebuild {
                source,
                shift,
                output_mask,
                ..
            } => materialize_relocated_bit_group(
                &mut fresh,
                &mut instructions,
                source,
                shift,
                output_mask,
            )?,
            RelocatedBitGroup::Scatter {
                source,
                output_mask,
            } => {
                let neg = fresh(SpillDesc::transient())?;
                instructions.push(MInst::Neg {
                    dst: neg,
                    src: source,
                });
                materialize_output_mask(&mut fresh, &mut instructions, neg, output_mask)?
            }
        };
        values.push(value);
    }

    let dst = plan.destination;
    let destination = match values.as_slice() {
        [] => return None,
        [value] if plan.word32 => MInst::Mov32 { dst, src: *value },
        [value] => MInst::Mov { dst, src: *value },
        [first, middle @ .., last] => {
            let mut lhs = *first;
            for &rhs in middle {
                let next = fresh(SpillDesc::transient())?;
                instructions.push(MInst::Or {
                    dst: next,
                    lhs,
                    rhs,
                });
                lhs = next;
            }
            let rhs = *last;
            if plan.word32 {
                MInst::Or32 { dst, lhs, rhs }
            } else {
                MInst::Or { dst, lhs, rhs }
            }
        }
    };
    instructions.push(destination);
    func.vregs = vregs;
    func.spill_descs.extend(descs);
    Some(instructions)
}

fn materialize_relocated_bit_group(
    fresh: &mut impl FnMut(SpillDesc) -> Option<VReg>,
    instructions: &mut Vec<MInst>,
    source: VReg,
    shift: i16,
    output_mask: u64,
) -> Option<VReg> {
    debug_assert!(output_mask != 0);
    let magnitude = shift.unsigned_abs();
    debug_assert!(magnitude < 64);
    let shifted_full_mask = match shift.cmp(&0) {
        std::cmp::Ordering::Less => u64::MAX >> magnitude,
        std::cmp::Ordering::Equal => u64::MAX,
        std::cmp::Ordering::Greater => u64::MAX << magnitude,
    };
    let shifted = if shift == 0 {
        source
    } else {
        let dst = fresh(SpillDesc::transient())?;
        instructions.push(if shift < 0 {
            MInst::ShrImm {
                dst,
                src: source,
                imm: magnitude as u8,
            }
        } else {
            MInst::ShlImm {
                dst,
                src: source,
                imm: magnitude as u8,
            }
        });
        dst
    };
    if output_mask == shifted_full_mask {
        return Some(shifted);
    }
    materialize_output_mask(fresh, instructions, shifted, output_mask)
}

fn materialize_output_mask(
    fresh: &mut impl FnMut(SpillDesc) -> Option<VReg>,
    instructions: &mut Vec<MInst>,
    src: VReg,
    output_mask: u64,
) -> Option<VReg> {
    let dst = fresh(SpillDesc::transient())?;
    if let Ok(imm) = u32::try_from(output_mask) {
        instructions.push(MInst::AndImm32 { dst, src, imm });
    } else if and_imm_ok(output_mask) {
        instructions.push(MInst::AndImm {
            dst,
            src,
            imm: output_mask,
        });
    } else {
        let mask = fresh(SpillDesc::remat(output_mask))?;
        instructions.push(MInst::LoadImm {
            dst: mask,
            value: output_mask,
        });
        instructions.push(MInst::And {
            dst,
            lhs: src,
            rhs: mask,
        });
    }
    Some(dst)
}

fn collect_reconstructed_terms(
    value: VReg,
    output_mask: u64,
    instructions: &[MInst],
    definitions: &HashMap<VReg, usize>,
    terms: &mut Vec<LinearBitCopy>,
    splits_left: &mut usize,
    depth: usize,
) -> bool {
    if depth >= MAX_RECONSTRUCTION_DEPTH {
        return false;
    }
    let Some(&definition) = definitions.get(&value) else {
        terms.push(LinearBitCopy {
            expression: value,
            source: value,
            shift: 0,
            output_mask,
        });
        return true;
    };

    let instruction = &instructions[definition];
    match instruction {
        MInst::Or { lhs, rhs, .. } | MInst::Or32 { lhs, rhs, .. } => {
            if *splits_left == 0 {
                return false;
            }
            *splits_left -= 1;
            let output_mask = if matches!(instruction, MInst::Or32 { .. }) {
                output_mask & u64::from(u32::MAX)
            } else {
                output_mask
            };
            collect_reconstructed_terms(
                *lhs,
                output_mask,
                instructions,
                definitions,
                terms,
                splits_left,
                depth + 1,
            ) && collect_reconstructed_terms(
                *rhs,
                output_mask,
                instructions,
                definitions,
                terms,
                splits_left,
                depth + 1,
            )
        }
        MInst::LoadImm { value: 0, .. } => true,
        _ => {
            let Some(mut term) = trace_linear_bit_copy(value, instructions, definitions, depth + 1)
            else {
                return false;
            };
            term.expression = value;
            term.output_mask &= output_mask;
            if term.output_mask != 0 {
                terms.push(term);
            }
            true
        }
    }
}

fn trace_linear_bit_copy(
    value: VReg,
    instructions: &[MInst],
    definitions: &HashMap<VReg, usize>,
    depth: usize,
) -> Option<LinearBitCopy> {
    if depth >= MAX_RECONSTRUCTION_DEPTH {
        return None;
    }
    let Some(&definition) = definitions.get(&value) else {
        return Some(LinearBitCopy {
            expression: value,
            source: value,
            shift: 0,
            output_mask: u64::MAX,
        });
    };

    let instruction = &instructions[definition];
    let (source, operation) = match instruction {
        MInst::Mov { src, .. } => (*src, LinearCopyOp::Mask(u64::MAX)),
        MInst::Mov32 { src, .. } => (*src, LinearCopyOp::Mask(u64::from(u32::MAX))),
        MInst::AndImm { src, imm, .. } => (*src, LinearCopyOp::Mask(*imm)),
        MInst::AndImm32 { src, imm, .. } => (*src, LinearCopyOp::Mask(u64::from(*imm))),
        MInst::ShrImm { src, imm, .. } => (*src, LinearCopyOp::ShiftRight(*imm)),
        MInst::ShlImm { src, imm, .. } => (*src, LinearCopyOp::ShiftLeft(*imm)),
        MInst::LoadImm { value: 0, .. } => {
            return Some(LinearBitCopy {
                expression: value,
                source: value,
                shift: 0,
                output_mask: 0,
            });
        }
        // An OR below a field extraction is deliberately treated as one
        // opaque source. This lets a reconstructed value fold back to the
        // already-available packed value instead of duplicating its inputs.
        _ => {
            return Some(LinearBitCopy {
                expression: value,
                source: value,
                shift: 0,
                output_mask: u64::MAX,
            });
        }
    };

    let mut copy = trace_linear_bit_copy(source, instructions, definitions, depth + 1)?;
    match operation {
        LinearCopyOp::Mask(mask) => copy.output_mask &= mask,
        LinearCopyOp::ShiftRight(shift) => {
            copy.output_mask >>= shift;
            copy.shift -= i16::from(shift);
        }
        LinearCopyOp::ShiftLeft(shift) => {
            copy.output_mask <<= shift;
            copy.shift += i16::from(shift);
        }
    }
    Some(copy)
}

#[derive(Clone, Copy)]
enum LinearCopyOp {
    Mask(u64),
    ShiftRight(u8),
    ShiftLeft(u8),
}

pub(super) fn eliminate_redundant_or_terms(func: &mut MFunction) {
    for block in &mut func.blocks {
        let mut mov_aliases: HashMap<VReg, VReg> = HashMap::default();
        let mut rewrite_aliases: HashMap<VReg, VReg> = HashMap::default();
        let mut select_terms: HashMap<VReg, SelectTerm> = HashMap::default();
        let mut or_terms: HashMap<VReg, HashSet<SelectTerm>> = HashMap::default();

        for inst in &mut block.insts {
            if !rewrite_aliases.is_empty() {
                rewrite_uses(inst, &rewrite_aliases);
            }

            match inst {
                MInst::Mov { dst, src } => {
                    let canonical = resolve_alias(*src, &mov_aliases);
                    mov_aliases.insert(*dst, canonical);
                    if let Some(term) = select_terms.get(&canonical).copied() {
                        select_terms.insert(*dst, term);
                    }
                    if let Some(terms) = or_terms.get(&canonical).cloned() {
                        or_terms.insert(*dst, terms);
                    }
                }
                MInst::Select {
                    dst,
                    cond,
                    true_val,
                    false_val,
                } => {
                    let term = SelectTerm {
                        cond: resolve_alias(*cond, &mov_aliases),
                        true_val: resolve_alias(*true_val, &mov_aliases),
                        false_val: resolve_alias(*false_val, &mov_aliases),
                    };
                    select_terms.insert(*dst, term);
                    mov_aliases.remove(dst);
                    or_terms.remove(dst);
                }
                MInst::Or { dst, lhs, rhs } => {
                    let lhs = resolve_alias(*lhs, &rewrite_aliases);
                    let rhs = resolve_alias(*rhs, &rewrite_aliases);
                    let lhs_terms = or_terms.get(&lhs).cloned();
                    let rhs_terms = or_terms.get(&rhs).cloned();
                    let lhs_term = select_terms.get(&lhs).copied();
                    let rhs_term = select_terms.get(&rhs).copied();

                    let replacement = lhs_terms
                        .as_ref()
                        .and_then(|terms| rhs_term.filter(|term| terms.contains(term)).map(|_| lhs))
                        .or_else(|| {
                            rhs_terms.as_ref().and_then(|terms| {
                                lhs_term.filter(|term| terms.contains(term)).map(|_| rhs)
                            })
                        });

                    if let Some(src) = replacement {
                        let dst_vreg = *dst;
                        *inst = MInst::Mov { dst: dst_vreg, src };
                        rewrite_aliases.insert(dst_vreg, src);
                        mov_aliases.insert(dst_vreg, src);
                        if let Some(terms) = or_terms.get(&src).cloned() {
                            or_terms.insert(dst_vreg, terms);
                        }
                        continue;
                    }

                    let mut terms = lhs_terms.unwrap_or_default();
                    if let Some(rhs_terms) = rhs_terms {
                        terms.extend(rhs_terms);
                    }
                    if let Some(term) = lhs_term {
                        terms.insert(term);
                    }
                    if let Some(term) = rhs_term {
                        terms.insert(term);
                    }
                    if terms.is_empty() {
                        or_terms.remove(dst);
                    } else {
                        or_terms.insert(*dst, terms);
                    }
                    mov_aliases.remove(dst);
                    select_terms.remove(dst);
                }
                _ => {
                    if let Some(dst) = inst.def() {
                        mov_aliases.remove(&dst);
                        select_terms.remove(&dst);
                        or_terms.remove(&dst);
                    }
                }
            }
        }
    }
}

#[test]
fn relocated_plan_publishes_helpers_only_when_the_whole_plan_fits() {
    const SHIFTED: u64 = 0x1000_0000_0000_0002;
    const SCATTER: u64 = 0x8000_0000_0000_0005;
    let plan = RelocatedBitPlan {
        instruction: 0,
        destination: VReg(3),
        word32: false,
        groups: vec![
            RelocatedBitGroup::Rebuild {
                source: VReg(0),
                shift: 1,
                output_mask: SHIFTED,
                terms: 2,
                first_expression: VReg(0),
            },
            RelocatedBitGroup::Scatter {
                source: VReg(1),
                output_mask: SCATTER,
            },
            RelocatedBitGroup::Discarded,
            RelocatedBitGroup::Existing(VReg(2)),
        ],
    };
    let mut regs = VRegAllocator::new();
    regs.set_next_for_test(4);
    let mut func = MFunction::new(regs, vec![SpillDesc::transient(); 4]);
    // Three helpers per mask group plus one for the first OR.
    for available in 0..7 {
        let next = u32::MAX - available;
        func.vregs.set_next_for_test(next);
        assert!(materialize_relocated_bit_plan(&mut func, &plan).is_none());
        assert_eq!(func.vregs.count(), next);
        assert_eq!(func.spill_descs.len(), 4);
    }
    func.vregs.set_next_for_test(4);
    let emitted = materialize_relocated_bit_plan(&mut func, &plan).unwrap();
    assert_eq!(func.vregs.count(), 11);
    assert_eq!(func.spill_descs.len(), 11);
    assert_eq!(emitted.len(), 8);
    assert_eq!(emitted.last().unwrap().def(), Some(plan.destination));
    for inst in &emitted[..7] {
        let dst = inst.def().unwrap();
        match inst {
            MInst::LoadImm { value, .. } => assert!(matches!(
                func.spill_descs[dst.0 as usize].kind,
                SpillKind::Remat { value: mask } if mask == *value
            )),
            _ => assert!(matches!(
                func.spill_descs[dst.0 as usize].kind,
                SpillKind::Stack
            )),
        }
    }
}
