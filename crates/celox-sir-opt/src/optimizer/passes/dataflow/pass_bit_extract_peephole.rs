use super::pass_manager::ExecutionUnitPass;
use super::shared::{StateWritePositions, next_register_id, same_load_planes, sir_value_to_u64};
use crate::HashMap;
use crate::PassOptions;
use crate::ir::*;

pub(in crate::optimizer) struct BitExtractPeepholePass;

impl ExecutionUnitPass for BitExtractPeepholePass {
    fn name(&self) -> &'static str {
        "bit_extract_peephole"
    }

    fn handles_calls(&self) -> bool {
        true
    }

    fn run(&self, eu: &mut ExecutionUnit<RegionedAbsoluteAddr>, options: &PassOptions) {
        let known_two_state = if options.four_state && options.known_two_state_objects.is_some() {
            super::sir_analysis::known_two_state_registers_for_options(eu, options)
        } else {
            None
        };
        let block_ids = eu.blocks.keys().copied().collect::<Vec<_>>();
        let global_use_count = collect_global_use_counts(eu);
        for block_id in block_ids {
            if let Some(block) = eu.blocks.get_mut(&block_id) {
                if let Some(known) = known_two_state.as_ref() {
                    optimize_known_two_state_bit_extracts(
                        &mut block.instructions,
                        &mut eu.register_map,
                        &global_use_count,
                        known,
                    );
                } else {
                    optimize_bit_extracts(
                        &mut block.instructions,
                        &mut eu.register_map,
                        &global_use_count,
                        options.four_state,
                    );
                }
            }
        }
    }
}

/// Check if a value is a power-of-two-minus-one mask: (1 << W) - 1.
/// Returns W if so.
fn mask_width(mask_val: u64) -> Option<usize> {
    if mask_val == 0 {
        return None;
    }
    // mask_val must be a contiguous run of 1-bits from bit 0
    // i.e. mask_val + 1 must be a power of 2 (or mask_val == u64::MAX for w=64)
    let w = mask_val.count_ones() as usize;
    let expected = if w >= 64 { u64::MAX } else { (1u64 << w) - 1 };
    if mask_val == expected { Some(w) } else { None }
}

fn optimize_bit_extracts(
    instructions: &mut Vec<SIRInstruction<RegionedAbsoluteAddr>>,
    register_map: &mut HashMap<RegisterId, RegisterType>,
    global_use_count: &HashMap<RegisterId, usize>,
    four_state: bool,
) {
    if instructions.len() < 2 {
        return;
    }

    optimize_slice_loads(instructions, global_use_count, four_state);

    // Shr preserves Z, but the following And normalizes it to X. A raw
    // field load would preserve Z and lose that normalization.
    if four_state {
        return;
    }

    let writes = StateWritePositions::new(instructions);

    // Build def map: register -> instruction index
    let mut def_map: HashMap<RegisterId, usize> = HashMap::default();
    for (idx, inst) in instructions.iter().enumerate() {
        match inst {
            SIRInstruction::Imm(dst, _)
            | SIRInstruction::Binary(dst, _, _, _)
            | SIRInstruction::Unary(dst, _, _)
            | SIRInstruction::Load(dst, _, _, _)
            | SIRInstruction::Concat(dst, _)
            | SIRInstruction::Slice(dst, _, _, _) => {
                def_map.insert(*dst, idx);
            }
            _ => {}
        }
    }

    // Collect replacements: (and_inst_idx) -> replacement Load instruction
    struct Replacement {
        and_idx: usize,
        r_result: RegisterId,
        addr: RegionedAbsoluteAddr,
        bit_offset: usize,
        // Bits read from memory: the mask width, truncated to the And's width.
        load_width: usize,
        // Dead instruction indices to no-op (Shr + Imm(shift) + Imm(mask))
        dead_indices: Vec<usize>,
    }

    let mut replacements: Vec<Replacement> = Vec::new();

    for (idx, inst) in instructions.iter().enumerate() {
        // Pattern: r_result = Binary(_, r_shifted, And, r_mask)
        let SIRInstruction::Binary(r_result, r_shifted, BinaryOp::And, r_mask) = inst else {
            continue;
        };

        // r_mask must be Imm((1<<W)-1)
        let Some(&mask_def_idx) = def_map.get(r_mask) else {
            continue;
        };
        let SIRInstruction::Imm(_, ref mask_val) = instructions[mask_def_idx] else {
            continue;
        };
        let Some(mask_u64) = sir_value_to_u64(mask_val) else {
            continue;
        };
        let Some(w) = mask_width(mask_u64) else {
            continue;
        };

        // r_shifted must be Binary(_, r_src, Shr, r_shift)
        let Some(&shifted_def_idx) = def_map.get(r_shifted) else {
            continue;
        };
        let SIRInstruction::Binary(_, r_src, BinaryOp::Shr, r_shift) =
            &instructions[shifted_def_idx]
        else {
            continue;
        };

        // r_shift must be Imm(K)
        let Some(&shift_def_idx) = def_map.get(r_shift) else {
            continue;
        };
        let SIRInstruction::Imm(_, ref shift_val) = instructions[shift_def_idx] else {
            continue;
        };
        let Some(k) = sir_value_to_u64(shift_val) else {
            continue;
        };
        let Ok(k) = usize::try_from(k) else { continue };

        // r_src must be defined by a Load(_, addr, Static(base), N)
        let Some(&src_def_idx) = def_map.get(r_src) else {
            continue;
        };
        let SIRInstruction::Load(_, ref addr, SIROffset::Static(base), n) =
            instructions[src_def_idx]
        else {
            continue;
        };

        if writes.written_between(*addr, src_def_idx, idx) {
            continue;
        }

        // Bounds check: base + k + w <= base + n (i.e., k + w <= n)
        if k.checked_add(w).is_none_or(|end| end > n) {
            continue;
        }

        // The And keeps its own width: a mask narrower than the result
        // zero-extends the extracted field, and a wider one is truncated.
        let Some(result_width) = register_map.get(r_result).map(RegisterType::width) else {
            continue;
        };

        // The shift may itself truncate the field. Bits above that
        // intermediate width are extension bits, not bits of the load.
        if register_map
            .get(r_shifted)
            .is_none_or(|ty| ty.width() < w.min(result_width))
        {
            continue;
        }

        if base.checked_add(n).is_none() || !same_load_planes(four_state, n, w.min(result_width)) {
            continue;
        }

        let dead = vec![
            shifted_def_idx, // Shr instruction
            shift_def_idx,   // Imm(K)
            mask_def_idx,    // Imm(mask)
        ];

        replacements.push(Replacement {
            and_idx: idx,
            r_result: *r_result,
            addr: *addr,
            bit_offset: base + k,
            load_width: w.min(result_width),
            dead_indices: dead,
        });
    }

    if replacements.is_empty() {
        return;
    }

    // Collect all indices that are dead or replaced
    // But we must be careful: a "dead" instruction may be used by other instructions
    // that we are NOT replacing. Build use counts to check.
    let mut use_count = global_use_count.clone();

    // For each replacement, decrement use counts for the operands we're removing
    // and only mark instructions as dead if their result has no remaining uses.
    let mut dead_set = crate::HashSet::default();
    let mut replaced_set = crate::HashSet::default();

    for repl in &replacements {
        replaced_set.insert(repl.and_idx);

        // The And instruction used r_shifted and r_mask — decrement their use counts
        if let SIRInstruction::Binary(_, r_shifted, _, r_mask) = &instructions[repl.and_idx] {
            *use_count.entry(*r_shifted).or_default() = use_count
                .get(r_shifted)
                .copied()
                .unwrap_or(0)
                .saturating_sub(1);
            *use_count.entry(*r_mask).or_default() = use_count
                .get(r_mask)
                .copied()
                .unwrap_or(0)
                .saturating_sub(1);
        }
    }

    // Now check which "dead" instructions are actually dead (use count == 0)
    for repl in &replacements {
        for &dead_idx in &repl.dead_indices {
            let def_reg = match &instructions[dead_idx] {
                SIRInstruction::Imm(dst, _)
                | SIRInstruction::Binary(dst, _, _, _)
                | SIRInstruction::Load(dst, _, _, _) => *dst,
                _ => continue,
            };
            if use_count.get(&def_reg).copied().unwrap_or(0) == 0 && dead_set.insert(dead_idx) {
                // Multiple replacements may share this definition. Removing
                // it consumes its operands once, not once per replacement.
                if let SIRInstruction::Binary(_, lhs, _, rhs) = &instructions[dead_idx] {
                    *use_count.entry(*lhs).or_default() =
                        use_count.get(lhs).copied().unwrap_or(0).saturating_sub(1);
                    *use_count.entry(*rhs).or_default() =
                        use_count.get(rhs).copied().unwrap_or(0).saturating_sub(1);
                }
            }
        }
    }

    // Build replacement map
    let mut next_register = register_map.keys().map(|reg| reg.0).max().unwrap_or(0);
    let mut fresh_register = |register_map: &mut HashMap<RegisterId, RegisterType>, width| {
        let reg = next_register_id(register_map, &mut next_register);
        register_map.insert(reg, RegisterType::Logic { width });
        reg
    };
    let mut replacement_map: HashMap<usize, Vec<SIRInstruction<RegionedAbsoluteAddr>>> =
        HashMap::default();
    for repl in replacements {
        let load = |dst| {
            SIRInstruction::Load(
                dst,
                repl.addr,
                SIROffset::Static(repl.bit_offset),
                repl.load_width,
            )
        };
        let result_width = register_map[&repl.r_result].width();
        let new_insts = if repl.load_width == result_width {
            vec![load(repl.r_result)]
        } else {
            let field = fresh_register(register_map, repl.load_width);
            let zeros = fresh_register(register_map, result_width - repl.load_width);
            vec![
                load(field),
                SIRInstruction::Imm(zeros, SIRValue::new(0u64)),
                SIRInstruction::Concat(repl.r_result, vec![zeros, field]),
            ]
        };
        replacement_map.insert(repl.and_idx, new_insts);
    }

    // Rebuild instructions
    let mut out = Vec::with_capacity(instructions.len());
    for (i, inst) in instructions.drain(..).enumerate() {
        if dead_set.contains(&i) {
            continue;
        }
        if let Some(new_insts) = replacement_map.remove(&i) {
            out.extend(new_insts);
        } else {
            out.push(inst);
        }
    }

    *instructions = out;
}

/// Mixed four-state variant of [`optimize_bit_extracts`] used when
/// `PassOptions::known_two_state_objects` certifies a subset of loads as
/// strictly two-state (`mask == 0`). Only rewrites extractions whose source
/// load register is in `known_two_state`, preserving `Z -> X` normalization on
/// all remaining four-state loads.
fn optimize_known_two_state_bit_extracts(
    instructions: &mut Vec<SIRInstruction<RegionedAbsoluteAddr>>,
    register_map: &mut HashMap<RegisterId, RegisterType>,
    global_use_count: &HashMap<RegisterId, usize>,
    known_two_state: &crate::HashSet<RegisterId>,
) {
    if instructions.len() < 2 {
        return;
    }

    optimize_slice_loads(instructions, global_use_count, true);

    let writes = StateWritePositions::new(instructions);
    let mut def_map: HashMap<RegisterId, usize> = HashMap::default();
    for (idx, inst) in instructions.iter().enumerate() {
        match inst {
            SIRInstruction::Imm(dst, _)
            | SIRInstruction::Binary(dst, _, _, _)
            | SIRInstruction::Unary(dst, _, _)
            | SIRInstruction::Load(dst, _, _, _)
            | SIRInstruction::Concat(dst, _)
            | SIRInstruction::Slice(dst, _, _, _) => {
                def_map.insert(*dst, idx);
            }
            _ => {}
        }
    }

    struct Replacement {
        and_idx: usize,
        r_result: RegisterId,
        addr: RegionedAbsoluteAddr,
        bit_offset: usize,
        load_width: usize,
        dead_indices: Vec<usize>,
    }

    let mut replacements: Vec<Replacement> = Vec::new();

    for (idx, inst) in instructions.iter().enumerate() {
        let SIRInstruction::Binary(r_result, r_shifted, BinaryOp::And, r_mask) = inst else {
            continue;
        };
        let Some(&mask_def_idx) = def_map.get(r_mask) else {
            continue;
        };
        let SIRInstruction::Imm(_, ref mask_val) = instructions[mask_def_idx] else {
            continue;
        };
        let Some(mask_u64) = sir_value_to_u64(mask_val) else {
            continue;
        };
        let Some(w) = mask_width(mask_u64) else {
            continue;
        };
        let Some(&shifted_def_idx) = def_map.get(r_shifted) else {
            continue;
        };
        let SIRInstruction::Binary(_, r_src, BinaryOp::Shr, r_shift) =
            &instructions[shifted_def_idx]
        else {
            continue;
        };
        let Some(&shift_def_idx) = def_map.get(r_shift) else {
            continue;
        };
        let SIRInstruction::Imm(_, ref shift_val) = instructions[shift_def_idx] else {
            continue;
        };
        let Some(k) = sir_value_to_u64(shift_val) else {
            continue;
        };
        let Ok(k) = usize::try_from(k) else { continue };

        if !known_two_state.contains(r_src) {
            continue;
        }
        let Some(&src_def_idx) = def_map.get(r_src) else {
            continue;
        };
        let SIRInstruction::Load(_, ref addr, SIROffset::Static(base), n) =
            instructions[src_def_idx]
        else {
            continue;
        };
        if writes.written_between(*addr, src_def_idx, idx) {
            continue;
        }
        if k.checked_add(w).is_none_or(|end| end > n) {
            continue;
        }
        let Some(result_width) = register_map.get(r_result).map(RegisterType::width) else {
            continue;
        };
        let needed_width = w.min(result_width);
        if base.checked_add(n).is_none() {
            continue;
        }
        if register_map
            .get(r_shifted)
            .is_none_or(|ty| ty.width() < needed_width)
        {
            continue;
        }
        replacements.push(Replacement {
            and_idx: idx,
            r_result: *r_result,
            addr: *addr,
            bit_offset: base + k,
            load_width: needed_width,
            dead_indices: vec![shifted_def_idx, shift_def_idx, mask_def_idx],
        });
    }

    if replacements.is_empty() {
        return;
    }

    let mut use_count = global_use_count.clone();
    let mut dead_set = crate::HashSet::default();
    for repl in &replacements {
        if let SIRInstruction::Binary(_, r_shifted, _, r_mask) = &instructions[repl.and_idx] {
            *use_count.entry(*r_shifted).or_default() = use_count
                .get(r_shifted)
                .copied()
                .unwrap_or(0)
                .saturating_sub(1);
            *use_count.entry(*r_mask).or_default() = use_count
                .get(r_mask)
                .copied()
                .unwrap_or(0)
                .saturating_sub(1);
        }
    }
    for repl in &replacements {
        for &dead_idx in &repl.dead_indices {
            let def_reg = match &instructions[dead_idx] {
                SIRInstruction::Imm(dst, _)
                | SIRInstruction::Binary(dst, _, _, _)
                | SIRInstruction::Load(dst, _, _, _) => *dst,
                _ => continue,
            };
            if use_count.get(&def_reg).copied().unwrap_or(0) == 0 && dead_set.insert(dead_idx) {
                if let SIRInstruction::Binary(_, lhs, _, rhs) = &instructions[dead_idx] {
                    *use_count.entry(*lhs).or_default() =
                        use_count.get(lhs).copied().unwrap_or(0).saturating_sub(1);
                    *use_count.entry(*rhs).or_default() =
                        use_count.get(rhs).copied().unwrap_or(0).saturating_sub(1);
                }
            }
        }
    }

    let mut next_register = register_map.keys().map(|reg| reg.0).max().unwrap_or(0);
    let mut fresh_bit = |register_map: &mut HashMap<RegisterId, RegisterType>, width| {
        let reg = next_register_id(register_map, &mut next_register);
        register_map.insert(
            reg,
            RegisterType::Bit {
                width,
                signed: false,
            },
        );
        reg
    };
    let mut replacement_map: HashMap<usize, Vec<SIRInstruction<RegionedAbsoluteAddr>>> =
        HashMap::default();
    for repl in replacements {
        let load = |dst| {
            SIRInstruction::Load(
                dst,
                repl.addr,
                SIROffset::Static(repl.bit_offset),
                repl.load_width,
            )
        };
        let result_width = register_map[&repl.r_result].width();
        let new_insts = if repl.load_width == result_width {
            vec![load(repl.r_result)]
        } else {
            let field = fresh_bit(register_map, repl.load_width);
            let zeros = fresh_bit(register_map, result_width - repl.load_width);
            vec![
                load(field),
                SIRInstruction::Imm(zeros, SIRValue::new(0u64)),
                SIRInstruction::Concat(repl.r_result, vec![zeros, field]),
            ]
        };
        replacement_map.insert(repl.and_idx, new_insts);
    }

    let mut out = Vec::with_capacity(instructions.len());
    for (i, inst) in instructions.drain(..).enumerate() {
        if dead_set.contains(&i) {
            continue;
        }
        if let Some(new_insts) = replacement_map.remove(&i) {
            out.extend(new_insts);
        } else {
            out.push(inst);
        }
    }
    *instructions = out;
}

fn optimize_slice_loads(
    instructions: &mut Vec<SIRInstruction<RegionedAbsoluteAddr>>,
    global_use_count: &HashMap<RegisterId, usize>,
    four_state: bool,
) {
    let writes = StateWritePositions::new(instructions);
    let mut def_map: HashMap<RegisterId, usize> = HashMap::default();
    for (idx, inst) in instructions.iter().enumerate() {
        match inst {
            SIRInstruction::Imm(dst, _)
            | SIRInstruction::Binary(dst, _, _, _)
            | SIRInstruction::Unary(dst, _, _)
            | SIRInstruction::Load(dst, _, _, _)
            | SIRInstruction::Concat(dst, _)
            | SIRInstruction::Slice(dst, _, _, _) => {
                def_map.insert(*dst, idx);
            }
            _ => {}
        }
    }

    let mut replacements = Vec::new();
    for (idx, inst) in instructions.iter().enumerate() {
        let SIRInstruction::Slice(dst, src, bit_offset, width) = inst else {
            continue;
        };
        let Some(&load_idx) = def_map.get(src) else {
            continue;
        };
        let SIRInstruction::Load(_, addr, SIROffset::Static(base), load_width) =
            instructions[load_idx]
        else {
            continue;
        };
        if bit_offset
            .checked_add(*width)
            .is_none_or(|end| end > load_width)
            || base.checked_add(load_width).is_none()
            || !same_load_planes(four_state, load_width, *width)
            || writes.written_between(addr, load_idx, idx)
        {
            continue;
        }
        replacements.push((
            idx,
            SIRInstruction::Load(*dst, addr, SIROffset::Static(base + bit_offset), *width),
        ));
    }

    if replacements.is_empty() {
        return;
    }

    for (idx, replacement) in replacements {
        instructions[idx] = replacement;
    }

    remove_dead_loads(instructions, global_use_count);
}

fn remove_dead_loads(
    instructions: &mut Vec<SIRInstruction<RegionedAbsoluteAddr>>,
    global_use_count: &HashMap<RegisterId, usize>,
) {
    instructions.retain(|inst| {
        if let SIRInstruction::Load(dst, _, _, _) = inst {
            global_use_count.get(dst).copied().unwrap_or(0) != 0
        } else {
            true
        }
    });
}

fn collect_global_use_counts(
    eu: &ExecutionUnit<RegionedAbsoluteAddr>,
) -> HashMap<RegisterId, usize> {
    let mut use_count: HashMap<RegisterId, usize> = HashMap::default();
    for block in eu.blocks.values() {
        for inst in &block.instructions {
            record_uses(inst, &mut use_count);
        }
        record_terminator_uses(&block.terminator, &mut use_count);
    }
    use_count
}

fn record_terminator_uses(term: &SIRTerminator, use_count: &mut HashMap<RegisterId, usize>) {
    match term {
        SIRTerminator::Jump(_, args) => {
            for arg in args {
                *use_count.entry(*arg).or_default() += 1;
            }
        }
        SIRTerminator::Branch {
            cond,
            true_block,
            false_block,
        } => {
            *use_count.entry(*cond).or_default() += 1;
            for arg in &true_block.1 {
                *use_count.entry(*arg).or_default() += 1;
            }
            for arg in &false_block.1 {
                *use_count.entry(*arg).or_default() += 1;
            }
        }
        SIRTerminator::Switch { selector, .. } => {
            *use_count.entry(*selector).or_default() += 1;
        }
        SIRTerminator::Return | SIRTerminator::Error(_) => {}
    }
}

fn record_uses(
    inst: &SIRInstruction<RegionedAbsoluteAddr>,
    use_count: &mut HashMap<RegisterId, usize>,
) {
    inst.for_each_use(|register| *use_count.entry(register).or_default() += 1);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ir::{InstanceId, STABLE_REGION};
    use celox_design::StateObjectId as VarId;

    fn test_addr() -> RegionedAbsoluteAddr {
        RegionedAbsoluteAddr {
            region: STABLE_REGION,
            instance_id: InstanceId(0),
            var_id: VarId::default(),
        }
    }

    #[test]
    fn preserves_ssa_when_replacements_share_a_shift() {
        let addr = test_addr();
        let other = RegionedAbsoluteAddr {
            instance_id: InstanceId(1),
            ..addr
        };
        let mut unit = ExecutionUnit {
            entry_block_id: BlockId(0),
            blocks: [(
                BlockId(0),
                BasicBlock {
                    id: BlockId(0),
                    params: vec![],
                    instructions: vec![
                        SIRInstruction::Load(RegisterId(0), addr, SIROffset::Static(0), 8),
                        SIRInstruction::Load(RegisterId(8), other, SIROffset::Static(0), 8),
                        SIRInstruction::Imm(RegisterId(1), SIRValue::new(2u64)),
                        SIRInstruction::Binary(
                            RegisterId(2),
                            RegisterId(0),
                            BinaryOp::Shr,
                            RegisterId(1),
                        ),
                        SIRInstruction::Imm(RegisterId(3), SIRValue::new(3u64)),
                        SIRInstruction::Binary(
                            RegisterId(4),
                            RegisterId(2),
                            BinaryOp::And,
                            RegisterId(3),
                        ),
                        SIRInstruction::Imm(RegisterId(5), SIRValue::new(15u64)),
                        SIRInstruction::Binary(
                            RegisterId(6),
                            RegisterId(2),
                            BinaryOp::And,
                            RegisterId(5),
                        ),
                        SIRInstruction::Binary(
                            RegisterId(7),
                            RegisterId(8),
                            BinaryOp::Shr,
                            RegisterId(1),
                        ),
                        SIRInstruction::RuntimeEvent {
                            site_id: 0,
                            args: vec![RegisterId(4), RegisterId(6), RegisterId(7)],
                        },
                    ],
                    terminator: SIRTerminator::Return,
                },
            )]
            .into_iter()
            .collect(),
            register_map: (0..9)
                .map(|id| (RegisterId(id), RegisterType::Logic { width: 8 }))
                .collect(),
        };
        unit.verify_result().unwrap();
        BitExtractPeepholePass.run(&mut unit, &PassOptions::default());
        unit.verify_result().unwrap();
    }

    #[test]
    fn keeps_shift_result_used_by_runtime_event() {
        let addr = test_addr();
        let mut instructions = vec![
            SIRInstruction::Load(RegisterId(0), addr, SIROffset::Static(0), 8),
            SIRInstruction::Imm(RegisterId(1), SIRValue::new(2u64)),
            SIRInstruction::Binary(RegisterId(2), RegisterId(0), BinaryOp::Shr, RegisterId(1)),
            SIRInstruction::Imm(RegisterId(3), SIRValue::new(3u64)),
            SIRInstruction::Binary(RegisterId(4), RegisterId(2), BinaryOp::And, RegisterId(3)),
            SIRInstruction::RuntimeEvent {
                site_id: 0,
                args: vec![RegisterId(2)],
            },
        ];
        let mut register_map = HashMap::default();
        register_map.insert(RegisterId(2), RegisterType::Logic { width: 8 });
        register_map.insert(RegisterId(4), RegisterType::Logic { width: 2 });
        let mut use_count = HashMap::default();
        for inst in &instructions {
            record_uses(inst, &mut use_count);
        }

        optimize_bit_extracts(&mut instructions, &mut register_map, &use_count, false);

        assert!(instructions.iter().any(|inst| matches!(
            inst,
            SIRInstruction::Binary(RegisterId(2), RegisterId(0), BinaryOp::Shr, RegisterId(1))
        )));
        assert!(instructions.iter().any(|inst| matches!(
            inst,
            SIRInstruction::Load(RegisterId(4), _, SIROffset::Static(2), 2)
        )));
        assert!(instructions.iter().any(|inst| matches!(
            inst,
            SIRInstruction::RuntimeEvent {
                args,
                ..
            } if args == &vec![RegisterId(2)]
        )));
    }

    #[test]
    fn folds_only_known_two_state_loads_in_mixed_four_state_mode() {
        let k_addr = test_addr();
        let x_addr = RegionedAbsoluteAddr {
            var_id: VarId(1),
            ..k_addr
        };
        let make_unit = || ExecutionUnit {
            entry_block_id: BlockId(0),
            blocks: [(
                BlockId(0),
                BasicBlock {
                    id: BlockId(0),
                    params: Vec::new(),
                    instructions: vec![
                        // K object: `(Load(k) >> 2) & 3`
                        SIRInstruction::Load(RegisterId(0), k_addr, SIROffset::Static(0), 8),
                        SIRInstruction::Imm(RegisterId(1), SIRValue::new(2u64)),
                        SIRInstruction::Binary(
                            RegisterId(2),
                            RegisterId(0),
                            BinaryOp::Shr,
                            RegisterId(1),
                        ),
                        SIRInstruction::Imm(RegisterId(3), SIRValue::new(3u64)),
                        SIRInstruction::Binary(
                            RegisterId(4),
                            RegisterId(2),
                            BinaryOp::And,
                            RegisterId(3),
                        ),
                        // Non-K 4-state object: `(Load(x) >> 2) & 3`
                        SIRInstruction::Load(RegisterId(5), x_addr, SIROffset::Static(0), 8),
                        SIRInstruction::Imm(RegisterId(6), SIRValue::new(2u64)),
                        SIRInstruction::Binary(
                            RegisterId(7),
                            RegisterId(5),
                            BinaryOp::Shr,
                            RegisterId(6),
                        ),
                        SIRInstruction::Imm(RegisterId(8), SIRValue::new(3u64)),
                        SIRInstruction::Binary(
                            RegisterId(9),
                            RegisterId(7),
                            BinaryOp::And,
                            RegisterId(8),
                        ),
                        SIRInstruction::RuntimeEvent {
                            site_id: 0,
                            args: vec![RegisterId(4), RegisterId(9)],
                        },
                    ],
                    terminator: SIRTerminator::Return,
                },
            )]
            .into_iter()
            .collect(),
            register_map: [
                (
                    RegisterId(0),
                    RegisterType::Bit {
                        width: 8,
                        signed: false,
                    },
                ),
                (
                    RegisterId(1),
                    RegisterType::Bit {
                        width: 8,
                        signed: false,
                    },
                ),
                (
                    RegisterId(2),
                    RegisterType::Bit {
                        width: 8,
                        signed: false,
                    },
                ),
                (
                    RegisterId(3),
                    RegisterType::Bit {
                        width: 8,
                        signed: false,
                    },
                ),
                (
                    RegisterId(4),
                    RegisterType::Bit {
                        width: 8,
                        signed: false,
                    },
                ),
                (RegisterId(5), RegisterType::Logic { width: 8 }),
                (
                    RegisterId(6),
                    RegisterType::Bit {
                        width: 8,
                        signed: false,
                    },
                ),
                (RegisterId(7), RegisterType::Logic { width: 8 }),
                (
                    RegisterId(8),
                    RegisterType::Bit {
                        width: 8,
                        signed: false,
                    },
                ),
                (RegisterId(9), RegisterType::Logic { width: 8 }),
            ]
            .into_iter()
            .collect(),
        };

        let mut unit = make_unit();
        let mut known = crate::HashSet::default();
        known.insert(k_addr.absolute_addr());
        let opts = PassOptions {
            four_state: true,
            known_two_state_objects: Some(std::sync::Arc::new(known)),
            ..PassOptions::default()
        };
        BitExtractPeepholePass.run(&mut unit, &opts);
        unit.verify_result().unwrap();

        let insts = &unit.blocks[&BlockId(0)].instructions;
        assert!(
            insts.iter().any(|i| matches!(
                i,
                SIRInstruction::Load(_, a, SIROffset::Static(2), 2) if *a == k_addr
            )),
            "K object should fold to a narrow bit-extract load: {insts:?}"
        );
        assert!(
            !insts.iter().any(|i| matches!(
                i,
                SIRInstruction::Load(_, a, SIROffset::Static(2), 2) if *a == x_addr
            )),
            "non-K 4-state object must not fold shift+mask into narrow load: {insts:?}"
        );
    }
}
