use super::*;

#[test]
fn zero_tests_reuse_only_full_register_results_in_the_same_block() {
    use iced_x86::Mnemonic;

    let mut asm = EmitAssembler::new(64).unwrap();
    asm.and(eax, 7).unwrap();
    asm.test_zero(PhysReg::RAX).unwrap();
    assert_eq!(asm.instructions().last().unwrap().mnemonic(), Mnemonic::And);
    asm.neg(rax).unwrap();
    asm.test_zero(PhysReg::RAX).unwrap();
    assert_eq!(asm.instructions().last().unwrap().mnemonic(), Mnemonic::Neg);

    asm.test_zero(PhysReg::RCX).unwrap();
    assert_eq!(
        asm.instructions().last().unwrap().mnemonic(),
        Mnemonic::Test
    );
    asm.neg(ax).unwrap();
    asm.test_zero(PhysReg::RAX).unwrap();
    assert_eq!(
        asm.instructions().last().unwrap().mnemonic(),
        Mnemonic::Test
    );
    // A zero shift count preserves the old flags.
    asm.shl(rax, cl).unwrap();
    asm.test_zero(PhysReg::RAX).unwrap();
    assert_eq!(
        asm.instructions().last().unwrap().mnemonic(),
        Mnemonic::Test
    );

    asm.neg(rax).unwrap();
    let mut label = asm.create_label();
    asm.set_label(&mut label).unwrap();
    asm.test_zero(PhysReg::RAX).unwrap();
    assert_eq!(
        asm.instructions().last().unwrap().mnemonic(),
        Mnemonic::Test
    );
}

#[test]
fn zero_flag_survives_independent_moves_and_selects() {
    let mut asm = EmitAssembler::new(64).unwrap();
    asm.and(eax, 7).unwrap();
    asm.mov(qword_ptr(rdi), rax).unwrap();
    asm.movzx(ecx, al).unwrap();
    asm.cmovne(rdx, rcx).unwrap();
    asm.sete(cl).unwrap();
    let before = asm.instructions().len();
    asm.test_zero(PhysReg::RAX).unwrap();
    assert_eq!(asm.instructions().len(), before);

    asm.test(r8, r8).unwrap();
    asm.cmove(rcx, rax).unwrap();
    let before = asm.instructions().len();
    asm.test_zero(PhysReg::R8).unwrap();
    assert_eq!(asm.instructions().len(), before);
}

#[test]
fn zero_flag_reuse_requires_the_same_value_and_a_full_width_test() {
    fn check(barrier: impl FnOnce(&mut EmitAssembler)) {
        let mut asm = EmitAssembler::new(64).unwrap();
        asm.test(rax, rax).unwrap();
        barrier(&mut asm);
        let before = asm.instructions().len();
        asm.test_zero(PhysReg::RAX).unwrap();
        assert_eq!(asm.instructions().len(), before + 1);
        let test = asm.instructions().last().unwrap();
        assert_eq!(test.mnemonic(), Mnemonic::Test);
        assert_eq!(test.op0_register(), Register::RAX);
        assert_eq!(test.op1_register(), Register::RAX);
    }
    check(|a| a.test(eax, eax).unwrap());
    check(|a| a.test(rax, rcx).unwrap());
    check(|a| a.test(rax, 1).unwrap());
    check(|a| a.cmp(rcx, rdx).unwrap());
    check(|a| a.add(rcx, 1).unwrap());
    check(|a| a.mov(eax, 1).unwrap());
    check(|a| a.mov(ax, cx).unwrap());
    check(|a| a.setne(al).unwrap());
    check(|a| a.mov(ah, 0).unwrap());
    check(|a| a.cmovne(rax, rdx).unwrap());
    check(|a| a.call(rdx).unwrap());
}

#[test]
fn zero_flag_select_checks_the_high_half_after_a_narrow_test() {
    for value in [0u64, 1, 1 << 32] {
        for narrow in [false, true] {
            let mut asm = EmitAssembler::new(64).unwrap();
            asm.mov(rcx, value).unwrap();
            if narrow {
                asm.test(ecx, ecx).unwrap();
            } else {
                asm.test(rcx, rcx).unwrap();
            }
            asm.mov(eax, 0).unwrap();
            asm.mov(edx, 1).unwrap();
            let before = asm.instructions().len();
            asm.test_zero(PhysReg::RCX).unwrap();
            assert_eq!(asm.instructions().len(), before + usize::from(narrow));
            asm.cmovne(rax, rdx).unwrap();
            asm.ret().unwrap();
            let jit = JitCode::new(&asm.assemble(0).unwrap()).unwrap();
            // SAFETY: the leaf uses only caller-saved registers and returns in RAX.
            assert_eq!(unsafe { jit.call(&mut [0; 8]) }, i64::from(value != 0));
        }
    }
}

#[test]
fn error_returns_preserve_the_full_signed_status() {
    for code in [
        1,
        2000,
        -1,
        -3,
        -4294967296,
        i64::MIN,
        i64::from(u32::MAX) + 1,
    ] {
        let mut func = MFunction::new(VRegAllocator::new(), Vec::new());
        let mut entry = MBlock::new(BlockId(0));
        entry.push(MInst::ReturnError { code });
        func.blocks.push(entry);
        let emitted = emit(&func, &AssignmentMap::default(), 0).unwrap();
        let jit = JitCode::new(&emitted.code).unwrap();
        assert_eq!(unsafe { jit.call(&mut [0u8; 8]) }, code);
    }
}

#[test]
fn traced_disassembly_labels_exact_basic_block_offsets() {
    let text =
        disassemble_with_block_offsets(&[0x90, 0xc3], 0x1000, &[(BlockId(9), 1), (BlockId(3), 0)]);

    assert_eq!(text, "bb3:\n  0x00001000  nop\nbb9:\n  0x00001001  ret\n");
    assert_eq!(
        disassemble(&[0x90, 0xc3], 0x1000),
        "  0x00001000  nop\n  0x00001001  ret\n"
    );
}

#[test]
fn array_read_layout_keeps_the_write_edge_with_its_spill_block() {
    for write_first in [false, true] {
        let mut regs = VRegAllocator::new();
        let cond = regs.alloc();
        let index = regs.alloc();
        let value = regs.alloc();
        let data = regs.alloc();
        let mut func = MFunction::new(regs, vec![SpillDesc::transient(); 4]);
        let mut entry = MBlock::new(BlockId(0));
        entry.push(MInst::Load {
            dst: cond,
            base: BaseReg::SimState,
            offset: 0,
            size: OpSize::S8,
        });
        entry.push(MInst::Load {
            dst: index,
            base: BaseReg::SimState,
            offset: 1,
            size: OpSize::S8,
        });
        entry.push(MInst::Branch {
            cond,
            true_bb: BlockId(2),
            false_bb: BlockId(1),
        });
        let mut read = MBlock::new(BlockId(1));
        read.push(MInst::LoadIndexed {
            dst: value,
            base: BaseReg::SimState,
            offset: 8,
            index,
            scale: 1,
            size: OpSize::S8,
            alias_range: None,
        });
        read.push(MInst::Store {
            src: value,
            base: BaseReg::SimState,
            offset: 2,
            size: OpSize::S8,
        });
        read.push(MInst::Jump { target: BlockId(4) });
        let mut edge = MBlock::new(BlockId(2));
        edge.push(MInst::LoadImm {
            dst: data,
            value: 42,
        });
        edge.push(MInst::Jump { target: BlockId(3) });
        let mut write = MBlock::new(BlockId(3));
        write.push(MInst::StoreIndexed {
            base: BaseReg::SimState,
            offset: 8,
            index,
            src: data,
            size: OpSize::S8,
            alias_range: None,
        });
        write.push(MInst::Jump { target: BlockId(4) });
        let mut done = MBlock::new(BlockId(4));
        done.push(MInst::Return);
        func.blocks = if write_first {
            vec![entry, edge, write, read, done]
        } else {
            vec![entry, read, edge, write, done]
        };
        let ids = emission_block_order(&func)
            .into_iter()
            .map(|i| func.blocks[i].id.0)
            .collect::<Vec<_>>();
        assert_eq!(ids, [0, 1, 4, 2, 3]);
        let allocation = crate::native::regalloc::run_regalloc(&mut func).unwrap();
        let code = emit(&func, &allocation.assignment, allocation.spill_frame_size).unwrap();
        let jit = JitCode::new(&code.code).unwrap();
        for enable in [0, 1] {
            let mut state = vec![0u8; (code.required_state_size as usize).max(16)];
            state[0] = enable;
            state[1] = 3;
            state[11] = 17;
            assert_eq!(unsafe { jit.call(&mut state) }, 0);
            assert_eq!(state[2], if enable == 0 { 17 } else { 0 });
            assert_eq!(state[11], if enable == 0 { 17 } else { 42 });
        }
    }
}

#[test]
fn emission_layout_pulls_a_backedge_chain_next_to_its_latch() {
    let mut vregs = VRegAllocator::new();
    let outer_condition = vregs.alloc();
    let loop_condition = vregs.alloc();
    let edge_value = vregs.alloc();
    let mut func = MFunction::new(vregs, vec![SpillDesc::transient(); 3]);

    let mut entry = MBlock::new(BlockId(0));
    entry.push(MInst::Jump { target: BlockId(1) });
    let mut header = MBlock::new(BlockId(1));
    header.push(MInst::Branch {
        cond: outer_condition,
        true_bb: BlockId(2),
        false_bb: BlockId(3),
    });
    let mut latch = MBlock::new(BlockId(2));
    latch.push(MInst::Branch {
        cond: loop_condition,
        true_bb: BlockId(4),
        false_bb: BlockId(3),
    });
    let mut exit = MBlock::new(BlockId(3));
    exit.push(MInst::Return);
    let mut first_edge = MBlock::new(BlockId(4));
    first_edge.push(MInst::Jump { target: BlockId(5) });
    let mut second_edge = MBlock::new(BlockId(5));
    second_edge.push(MInst::Mov {
        dst: edge_value,
        src: outer_condition,
    });
    second_edge.push(MInst::Jump { target: BlockId(1) });
    func.blocks = vec![entry, header, latch, exit, first_edge, second_edge];

    let order = emission_block_order(&func)
        .into_iter()
        .map(|index| func.blocks[index].id)
        .collect::<Vec<_>>();

    assert_eq!(
        order,
        vec![
            BlockId(0),
            BlockId(1),
            BlockId(2),
            BlockId(4),
            BlockId(5),
            BlockId(3),
        ]
    );
}

#[test]
fn branch_inverts_when_true_successor_is_the_physical_fallthrough() {
    let mut vregs = VRegAllocator::new();
    let condition = vregs.alloc();
    let mut func = MFunction::new(vregs, vec![SpillDesc::transient()]);
    let mut entry = MBlock::new(BlockId(0));
    entry.push(MInst::LoadImm {
        dst: condition,
        value: 1,
    });
    entry.push(MInst::Branch {
        cond: condition,
        true_bb: BlockId(1),
        false_bb: BlockId(2),
    });
    let mut true_block = MBlock::new(BlockId(1));
    true_block.push(MInst::Return);
    let mut false_block = MBlock::new(BlockId(2));
    false_block.push(MInst::Return);
    func.blocks = vec![entry, true_block, false_block];

    let mut assignment = AssignmentMap::default();
    assignment.set(condition, PhysReg::RAX);
    let emitted = emit(&func, &assignment, 0).unwrap();
    let mut decoder = Decoder::new(64, &emitted.code, DecoderOptions::NONE);
    let mut conditional_branches = Vec::new();
    while decoder.can_decode() {
        let instruction = decoder.decode();
        if matches!(instruction.mnemonic(), Mnemonic::Je | Mnemonic::Jne) {
            conditional_branches.push(instruction.mnemonic());
        }
    }

    assert_eq!(conditional_branches, vec![Mnemonic::Je]);
}

#[test]
fn dense_jump_table_executes_every_masked_index() {
    let mut vregs = VRegAllocator::new();
    let loaded = vregs.alloc();
    let index = vregs.alloc();
    let table_base = vregs.alloc();
    let target = vregs.alloc();
    let mut func = MFunction::new(vregs, vec![SpillDesc::transient(); 4]);

    let mut entry = MBlock::new(BlockId(0));
    entry.push(MInst::Load {
        dst: loaded,
        base: BaseReg::SimState,
        offset: 0,
        size: OpSize::S8,
    });
    entry.push(MInst::AndImm32 {
        dst: index,
        src: loaded,
        imm: 3,
    });
    entry.push(MInst::Scratch { dst: table_base });
    entry.push(MInst::Scratch { dst: target });
    entry.push(MInst::JumpTable {
        index,
        table_base,
        target,
        targets: (1..=4).map(BlockId).collect(),
    });
    func.blocks.push(entry);
    for code in 1..=4 {
        let mut arm = MBlock::new(BlockId(code));
        arm.push(MInst::ReturnError {
            code: i64::from(code),
        });
        func.blocks.push(arm);
    }
    func.verify();

    let mut assignment = AssignmentMap::default();
    assignment.set(loaded, PhysReg::RAX);
    assignment.set(index, PhysReg::RCX);
    assignment.set(table_base, PhysReg::RDX);
    assignment.set(target, PhysReg::RBX);
    let emitted = emit(&func, &assignment, 0).unwrap();
    let jit = JitCode::new(&emitted.code).unwrap();
    for index in 0..4u8 {
        let mut state = [0xfcu8 | index];
        assert_eq!(unsafe { jit.call(&mut state) }, i64::from(index) + 1);
    }
}

#[test]
fn memory_branch_predicate_compares_in_place_for_every_width() {
    for size in [OpSize::S8, OpSize::S16, OpSize::S32, OpSize::S64] {
        let mut func = MFunction::new(VRegAllocator::new(), Vec::new());
        let mut entry = MBlock::new(BlockId(0));
        entry.push(MInst::BranchPred {
            predicate: BranchPredicate::MemoryNonZero {
                base: BaseReg::SimState,
                offset: 8,
                size,
            },
            true_bb: BlockId(1),
            false_bb: BlockId(2),
        });
        let mut true_block = MBlock::new(BlockId(1));
        true_block.push(MInst::ReturnError { code: 7 });
        let mut false_block = MBlock::new(BlockId(2));
        false_block.push(MInst::ReturnError { code: 9 });
        func.blocks = vec![entry, true_block, false_block];
        func.verify();

        let emitted = emit(&func, &AssignmentMap::default(), 0).unwrap();
        let mut decoder = Decoder::new(64, &emitted.code, DecoderOptions::NONE);
        let mut mnemonics = Vec::new();
        while decoder.can_decode() {
            mnemonics.push(decoder.decode().mnemonic());
        }
        assert!(
            mnemonics.contains(&Mnemonic::Cmp),
            "{size:?}: {mnemonics:?}"
        );
        assert!(
            !mnemonics.contains(&Mnemonic::Movzx),
            "{size:?}: {mnemonics:?}"
        );

        let jit = JitCode::new(&emitted.code).unwrap();
        let mut state = [0u8; 16];
        assert_eq!(unsafe { jit.call(&mut state) }, 9);
        state[8] = 1;
        assert_eq!(unsafe { jit.call(&mut state) }, 7);
    }
}

#[test]
fn materialized_compare_branch_preserves_condition_used_after_the_branch() {
    let mut vregs = VRegAllocator::new();
    let zero = vregs.alloc();
    let alternative = vregs.alloc();
    let condition = vregs.alloc();
    let merged = vregs.alloc();
    let mut func = MFunction::new(vregs, vec![SpillDesc::transient(); 4]);

    let mut entry = MBlock::new(BlockId(0));
    entry.push(MInst::LoadImm {
        dst: zero,
        value: 0,
    });
    entry.push(MInst::LoadImm {
        dst: alternative,
        value: 7,
    });
    entry.push(MInst::CmpImm {
        dst: condition,
        lhs: zero,
        imm: 0,
        kind: CmpKind::Eq,
    });
    entry.push(MInst::Branch {
        cond: condition,
        true_bb: BlockId(1),
        false_bb: BlockId(2),
    });

    let mut true_block = MBlock::new(BlockId(1));
    true_block.push(MInst::Jump { target: BlockId(3) });
    let mut false_block = MBlock::new(BlockId(2));
    false_block.push(MInst::Jump { target: BlockId(3) });

    let mut join = MBlock::new(BlockId(3));
    join.phis.push(PhiNode {
        dst: merged,
        sources: vec![(BlockId(1), condition), (BlockId(2), alternative)],
    });
    join.push(MInst::Store {
        base: BaseReg::SimState,
        offset: 0,
        src: merged,
        size: OpSize::S64,
    });
    join.push(MInst::Return);
    func.blocks = vec![entry, true_block, false_block, join];
    func.verify();

    let allocation = regalloc::run_regalloc(&mut func).unwrap();
    let emitted = emit(&func, &allocation.assignment, allocation.spill_frame_size).unwrap();
    let jit = JitCode::new(&emitted.code).unwrap();
    let mut state = [0u8; 8];

    assert_eq!(unsafe { jit.call(&mut state) }, 0);
    assert_eq!(u64::from_le_bytes(state), 1);
}

#[test]
fn settle_guard_layout_clusters_clean_paths_and_preserves_dirty_paths() {
    // The same diamond shape appears when skipping a clean partition and
    // when skipping publication by an unchanged writer.
    for publication in [false, true] {
        let mut vregs = VRegAllocator::new();
        let a = vregs.alloc();
        let b = vregs.alloc();
        let value = vregs.alloc();
        let mut func = MFunction::new(vregs, vec![SpillDesc::transient(); 3]);
        func.settle_flags = Some(if publication { 8..24 } else { 0..2 });
        let mut first = MBlock::new(BlockId(0));
        first.push(MInst::Load {
            dst: a,
            base: BaseReg::SimState,
            offset: 0,
            size: OpSize::S8,
        });
        first.push(MInst::LoadImm {
            dst: value,
            value: 42,
        });
        first.push(MInst::Branch {
            cond: a,
            true_bb: BlockId(2),
            false_bb: BlockId(1),
        });
        let mut first_work = MBlock::new(BlockId(2));
        first_work.push(MInst::Store {
            base: BaseReg::SimState,
            offset: 8,
            src: value,
            size: OpSize::S64,
        });
        first_work.push(MInst::Jump { target: BlockId(1) });
        let mut second = MBlock::new(BlockId(1));
        second.push(MInst::Load {
            dst: b,
            base: BaseReg::SimState,
            offset: 1,
            size: OpSize::S8,
        });
        second.push(MInst::Branch {
            cond: b,
            true_bb: BlockId(3),
            false_bb: BlockId(4),
        });
        let mut second_work = MBlock::new(BlockId(3));
        second_work.push(MInst::Store {
            base: BaseReg::SimState,
            offset: 16,
            src: value,
            size: OpSize::S64,
        });
        second_work.push(MInst::Jump { target: BlockId(4) });
        let mut done = MBlock::new(BlockId(4));
        done.push(MInst::Return);
        func.blocks = vec![first, first_work, second, second_work, done];
        assert_eq!(
            emission_block_order(&func)
                .into_iter()
                .map(|i| func.blocks[i].id)
                .collect::<Vec<_>>(),
            vec![BlockId(0), BlockId(1), BlockId(4), BlockId(2), BlockId(3)]
        );
        let allocation = crate::native::regalloc::run_regalloc(&mut func).unwrap();
        let code = emit(&func, &allocation.assignment, allocation.spill_frame_size).unwrap();
        let jit = JitCode::new(&code.code).unwrap();
        for flags in 0..4 {
            let mut state = vec![0u8; (code.required_state_size as usize).max(24)];
            state[0] = flags & 1;
            state[1] = flags >> 1;
            assert_eq!(unsafe { jit.call(&mut state) }, 0);
            assert_eq!(
                u64::from_le_bytes(state[8..16].try_into().unwrap()),
                if flags & 1 != 0 { 42 } else { 0 }
            );
            assert_eq!(
                u64::from_le_bytes(state[16..24].try_into().unwrap()),
                if flags & 2 != 0 { 42 } else { 0 }
            );
        }
    }
}

#[test]
fn unchanged_outputs_fall_through_past_the_reader_publication_chain() {
    let mut regs = VRegAllocator::new();
    let [a, b, changed] = std::array::from_fn(|_| regs.alloc());
    let mut func = MFunction::new(regs, vec![SpillDesc::transient(); 3]);
    func.settle_flags = Some(8..10);
    let mut entry = MBlock::new(BlockId(0));
    for (dst, offset) in [(a, 0), (b, 1)] {
        entry.push(MInst::Load {
            dst,
            base: BaseReg::SimState,
            offset,
            size: OpSize::S8,
        });
    }
    entry.push(MInst::Or32 {
        dst: changed,
        lhs: a,
        rhs: b,
    });
    let exit = BlockId(5);
    entry.push(MInst::Branch {
        cond: changed,
        true_bb: BlockId(1),
        false_bb: exit,
    });
    func.blocks.push(entry);
    for (first, cond, offset, next) in [(1, a, 8, BlockId(3)), (3, b, 9, exit)] {
        let mut guard = MBlock::new(BlockId(first));
        let mut mark = MBlock::new(BlockId(first + 1));
        guard.push(MInst::Branch {
            cond,
            true_bb: mark.id,
            false_bb: next,
        });
        mark.push(MInst::StoreImm {
            base: BaseReg::SimState,
            offset,
            size: OpSize::S8,
            imm: 1,
        });
        mark.push(MInst::Jump { target: next });
        func.blocks.extend([guard, mark]);
    }
    let mut done = MBlock::new(exit);
    done.push(MInst::Return);
    func.blocks.push(done);

    let order = emission_block_order(&func);
    assert_eq!(func.blocks[order[0]].id, BlockId(0));
    assert_eq!(func.blocks[order[1]].id, exit);
    // Skipping just the first notification does not identify a whole
    // publication chain. Leave the ordinary block order as the tie-breaker.
    let mut single = func.clone();
    let Some(MInst::Branch { false_bb, .. }) = single.blocks[0].insts.last_mut() else {
        unreachable!();
    };
    *false_bb = BlockId(3);
    let natural = (0..single.blocks.len()).collect();
    let single_order = crate::native::emit::settle_layout::cluster_clean_guards(&single, natural);
    assert_eq!(single.blocks[single_order[1]].id, BlockId(1));

    let allocation = regalloc::run_regalloc(&mut func).unwrap();
    let code = emit(&func, &allocation.assignment, allocation.spill_frame_size).unwrap();
    let jit = JitCode::new(&code.code).unwrap();
    for bits in 0..16 {
        let mut state = vec![0u8; (code.required_state_size as usize).max(10)];
        let (a, b) = (bits & 1, (bits >> 1) & 1);
        let (pending_a, pending_b) = ((bits >> 2) & 1, (bits >> 3) & 1);
        state[..2].copy_from_slice(&[a, b]);
        state[8..10].copy_from_slice(&[pending_a, pending_b]);
        assert_eq!(unsafe { jit.call(&mut state) }, 0);
        assert_eq!(state[8..10], [a | pending_a, b | pending_b]);
    }
}

#[test]
fn emission_layout_pushes_cold_return_error_blocks_to_end() {
    let mut vregs = VRegAllocator::new();
    let flag = vregs.alloc();
    let mut func = MFunction::new(vregs, vec![SpillDesc::transient()]);

    let mut entry = MBlock::new(BlockId(0));
    entry.push(MInst::Load {
        dst: flag,
        base: BaseReg::SimState,
        offset: 0,
        size: OpSize::S8,
    });
    entry.push(MInst::Branch {
        cond: flag,
        true_bb: BlockId(1),
        false_bb: BlockId(2),
    });

    let mut cold_deopt = MBlock::new(BlockId(1));
    cold_deopt.push(MInst::ReturnError { code: -100 });

    let mut cont = MBlock::new(BlockId(2));
    cont.push(MInst::StoreImm {
        base: BaseReg::SimState,
        offset: 1,
        size: OpSize::S8,
        imm: 0x5a,
    });
    cont.push(MInst::Return);

    func.blocks = vec![entry, cold_deopt, cont];
    func.verify();

    let order = emission_block_order(&func);
    let ordered_ids: Vec<BlockId> = order.iter().map(|&idx| func.blocks[idx].id).collect();
    assert_eq!(ordered_ids, vec![BlockId(0), BlockId(2), BlockId(1)]);

    let allocation = regalloc::run_regalloc(&mut func).unwrap();
    let code = emit(&func, &allocation.assignment, allocation.spill_frame_size).unwrap();
    let jit = JitCode::new(&code.code).unwrap();

    let mut clean = vec![0u8; (code.required_state_size as usize).max(8)];
    assert_eq!(unsafe { jit.call(&mut clean) }, 0);
    assert_eq!(clean[1], 0x5a);

    let mut trapped = vec![0u8; (code.required_state_size as usize).max(8)];
    trapped[0] = 1;
    assert_eq!(unsafe { jit.call(&mut trapped) }, -100);
    assert_eq!(trapped[1], 0);
}

#[test]
fn bit_test_and_test_imm_branch_predicates_fold_and_execute() {
    use crate::native::mir_opt::fold_register_branch_predicates;

    for (bit, non_zero) in [
        (0u8, true),
        (0, false),
        (7, true),
        (8, true),
        (8, false),
        (31, true),
        (48, true),
        (56, false),
        (63, true),
        (63, false),
    ] {
        let mut regs = VRegAllocator::new();
        let [word, mask, masked, cond] = std::array::from_fn(|_| regs.alloc());
        let mut func = MFunction::new(regs, vec![SpillDesc::transient(); 4]);
        let mut entry = MBlock::new(BlockId(0));
        entry.push(MInst::Load {
            dst: word,
            base: BaseReg::SimState,
            offset: 0,
            size: OpSize::S64,
        });
        entry.push(MInst::LoadImm {
            dst: mask,
            value: 1u64 << bit,
        });
        entry.push(MInst::And {
            dst: masked,
            lhs: word,
            rhs: mask,
        });
        entry.push(MInst::CmpImm {
            dst: cond,
            lhs: masked,
            imm: 0,
            kind: if non_zero { CmpKind::Ne } else { CmpKind::Eq },
        });
        entry.push(MInst::Branch {
            cond,
            true_bb: BlockId(1),
            false_bb: BlockId(2),
        });
        let mut yes = MBlock::new(BlockId(1));
        yes.push(MInst::StoreImm {
            base: BaseReg::SimState,
            offset: 8,
            size: OpSize::S8,
            imm: 1,
        });
        yes.push(MInst::Return);
        let mut no = MBlock::new(BlockId(2));
        no.push(MInst::StoreImm {
            base: BaseReg::SimState,
            offset: 8,
            size: OpSize::S8,
            imm: 2,
        });
        no.push(MInst::Return);
        func.blocks = vec![entry, yes, no];

        assert_eq!(fold_register_branch_predicates(&mut func), 1);
        assert!(matches!(
            func.blocks[0].terminator(),
            Some(MInst::BranchPred {
                predicate: BranchPredicate::BitTest {
                    bit: b,
                    non_zero: nz,
                    ..
                },
                ..
            }) if *b == bit && *nz == non_zero
        ));
        func.verify();

        let alloc = regalloc::run_regalloc(&mut func).unwrap();
        let code = emit(&func, &alloc.assignment, alloc.spill_frame_size).unwrap();
        let jit = JitCode::new(&code.code).unwrap();
        for sample in [0u64, 1u64 << bit, !(1u64 << bit), u64::MAX] {
            let mut state = vec![0u8; (code.required_state_size as usize).max(16)];
            state[..8].copy_from_slice(&sample.to_le_bytes());
            assert_eq!(unsafe { jit.call(&mut state) }, 0);
            let bit_set = ((sample >> bit) & 1) != 0;
            let expected = if bit_set == non_zero { 1u8 } else { 2u8 };
            assert_eq!(
                state[8], expected,
                "BitTest(bit={bit}, non_zero={non_zero}) failed for {sample:#x}"
            );
        }
    }

    // TestImm: 8-bit mask (0x30) and 32-bit high-bit mask (0xff00_0000).
    for (imm, non_zero) in [
        (0x30u32, true),
        (0x30, false),
        (0xff00_0000, true),
        (0xff00_0000, false),
    ] {
        let mut regs = VRegAllocator::new();
        let [word, masked, cond] = std::array::from_fn(|_| regs.alloc());
        let mut func = MFunction::new(regs, vec![SpillDesc::transient(); 3]);
        let mut entry = MBlock::new(BlockId(0));
        entry.push(MInst::Load {
            dst: word,
            base: BaseReg::SimState,
            offset: 0,
            size: OpSize::S64,
        });
        entry.push(MInst::AndImm32 {
            dst: masked,
            src: word,
            imm,
        });
        entry.push(MInst::CmpImm {
            dst: cond,
            lhs: masked,
            imm: 0,
            kind: if non_zero { CmpKind::Ne } else { CmpKind::Eq },
        });
        entry.push(MInst::Branch {
            cond,
            true_bb: BlockId(1),
            false_bb: BlockId(2),
        });
        let mut yes = MBlock::new(BlockId(1));
        yes.push(MInst::StoreImm {
            base: BaseReg::SimState,
            offset: 8,
            size: OpSize::S8,
            imm: 1,
        });
        yes.push(MInst::Return);
        let mut no = MBlock::new(BlockId(2));
        no.push(MInst::StoreImm {
            base: BaseReg::SimState,
            offset: 8,
            size: OpSize::S8,
            imm: 2,
        });
        no.push(MInst::Return);
        func.blocks = vec![entry, yes, no];

        assert_eq!(fold_register_branch_predicates(&mut func), 1);
        assert!(matches!(
            func.blocks[0].terminator(),
            Some(MInst::BranchPred {
                predicate: BranchPredicate::TestImm {
                    imm: m,
                    non_zero: nz,
                    ..
                },
                ..
            }) if *m == imm && *nz == non_zero
        ));
        func.verify();

        let alloc = regalloc::run_regalloc(&mut func).unwrap();
        let code = emit(&func, &alloc.assignment, alloc.spill_frame_size).unwrap();
        let jit = JitCode::new(&code.code).unwrap();
        for sample in [0u64, u64::from(imm), !u64::from(imm), 1u64 << 40, u64::MAX] {
            let mut state = vec![0u8; (code.required_state_size as usize).max(16)];
            state[..8].copy_from_slice(&sample.to_le_bytes());
            assert_eq!(unsafe { jit.call(&mut state) }, 0);
            let nz = (sample & u64::from(imm)) != 0;
            let expected = if nz == non_zero { 1u8 } else { 2u8 };
            assert_eq!(
                state[8], expected,
                "TestImm(imm={imm:#x}, non_zero={non_zero}) failed for {sample:#x}"
            );
        }
    }

    // ShrImm + AndImm32(1) -> BitTest.
    let mut regs = VRegAllocator::new();
    let [word, shifted, masked] = std::array::from_fn(|_| regs.alloc());
    let mut func = MFunction::new(regs, vec![SpillDesc::transient(); 3]);
    let mut entry = MBlock::new(BlockId(0));
    entry.push(MInst::Load {
        dst: word,
        base: BaseReg::SimState,
        offset: 0,
        size: OpSize::S64,
    });
    entry.push(MInst::ShrImm {
        dst: shifted,
        src: word,
        imm: 40,
    });
    entry.push(MInst::AndImm32 {
        dst: masked,
        src: shifted,
        imm: 1,
    });
    entry.push(MInst::Branch {
        cond: masked,
        true_bb: BlockId(1),
        false_bb: BlockId(2),
    });
    let mut yes = MBlock::new(BlockId(1));
    yes.push(MInst::Return);
    let mut no = MBlock::new(BlockId(2));
    no.push(MInst::Return);
    func.blocks = vec![entry, yes, no];
    assert_eq!(fold_register_branch_predicates(&mut func), 1);
    assert!(matches!(
        func.blocks[0].terminator(),
        Some(MInst::BranchPred {
            predicate: BranchPredicate::BitTest {
                bit: 40,
                non_zero: true,
                ..
            },
            ..
        })
    ));
    func.verify();

    // BitNot + AndImm32(1) and XorImm32(1) + AndImm32(1) -> inverted BitTest(bit=0).
    for use_xor in [false, true] {
        let mut regs = VRegAllocator::new();
        let [word, inv, masked] = std::array::from_fn(|_| regs.alloc());
        let mut func = MFunction::new(regs, vec![SpillDesc::transient(); 3]);
        let mut entry = MBlock::new(BlockId(0));
        entry.push(MInst::Load {
            dst: word,
            base: BaseReg::SimState,
            offset: 0,
            size: OpSize::S8,
        });
        if use_xor {
            entry.push(MInst::XorImm32 {
                dst: inv,
                src: word,
                imm: 1,
            });
        } else {
            entry.push(MInst::BitNot {
                dst: inv,
                src: word,
            });
        }
        entry.push(MInst::AndImm32 {
            dst: masked,
            src: inv,
            imm: 1,
        });
        entry.push(MInst::Branch {
            cond: masked,
            true_bb: BlockId(1),
            false_bb: BlockId(2),
        });
        let mut yes = MBlock::new(BlockId(1));
        yes.push(MInst::StoreImm {
            base: BaseReg::SimState,
            offset: 8,
            size: OpSize::S8,
            imm: 1,
        });
        yes.push(MInst::Return);
        let mut no = MBlock::new(BlockId(2));
        no.push(MInst::StoreImm {
            base: BaseReg::SimState,
            offset: 8,
            size: OpSize::S8,
            imm: 2,
        });
        no.push(MInst::Return);
        func.blocks = vec![entry, yes, no];

        assert_eq!(fold_register_branch_predicates(&mut func), 1);
        assert!(matches!(
            func.blocks[0].terminator(),
            Some(MInst::BranchPred {
                predicate: BranchPredicate::BitTest {
                    bit: 0,
                    non_zero: false,
                    ..
                },
                ..
            })
        ));
        func.verify();

        let alloc = regalloc::run_regalloc(&mut func).unwrap();
        let code = emit(&func, &alloc.assignment, alloc.spill_frame_size).unwrap();
        let jit = JitCode::new(&code.code).unwrap();
        for sample in [0u8, 1, 2, 3, 0xfe, 0xff] {
            let mut state = vec![0u8; (code.required_state_size as usize).max(16)];
            state[0] = sample;
            assert_eq!(unsafe { jit.call(&mut state) }, 0);
            let expected = if (sample & 1) == 0 { 1u8 } else { 2u8 };
            assert_eq!(state[8], expected);
        }
    }
}

#[test]
fn compact_immediate_encodings_s32_load_folds_and_shift_mask_folds_execute() {
    use iced_x86::{Code, Decoder, DecoderOptions};

    // 1. Shortened negative i32 LoadImm (Mov_rm64_imm32, 7B) + EAX/RAX imm8 ALU.
    let mut regs = VRegAllocator::new();
    let [c_neg, v_in, v_and, v_or, v_xor, v_sum, v_mix] = std::array::from_fn(|_| regs.alloc());
    let mut func = MFunction::new(regs, vec![SpillDesc::transient(); 7]);
    let mut entry = MBlock::new(BlockId(0));
    entry.push(MInst::LoadImm {
        dst: c_neg,
        value: 0xffff_ffff_ffff_ff00,
    });
    entry.push(MInst::Load {
        dst: v_in,
        base: BaseReg::SimState,
        offset: 0,
        size: OpSize::S32,
    });
    entry.push(MInst::AndImm32 {
        dst: v_and,
        src: v_in,
        imm: 7,
    });
    entry.push(MInst::OrImm {
        dst: v_or,
        src: v_and,
        imm: 0x10,
    });
    entry.push(MInst::XorImm32 {
        dst: v_xor,
        src: v_or,
        imm: 1,
    });
    entry.push(MInst::AddImm {
        dst: v_sum,
        src: v_xor,
        imm: 5,
    });
    entry.push(MInst::Xor {
        dst: v_mix,
        lhs: v_sum,
        rhs: c_neg,
    });
    entry.push(MInst::Store {
        base: BaseReg::SimState,
        offset: 16,
        src: v_mix,
        size: OpSize::S64,
    });
    entry.push(MInst::Store {
        base: BaseReg::SimState,
        offset: 24,
        src: v_sum,
        size: OpSize::S64,
    });
    entry.push(MInst::Return);
    func.blocks = vec![entry];
    func.verify();

    let alloc = regalloc::run_regalloc(&mut func).unwrap();
    let code = emit(&func, &alloc.assignment, alloc.spill_frame_size).unwrap();
    let mut decoder = Decoder::new(64, &code.code, DecoderOptions::NONE);
    let mut saw_mov_rm64_imm32 = false;
    while decoder.can_decode() {
        let ins = decoder.decode();
        assert_ne!(
            ins.code(),
            Code::Mov_r64_imm64,
            "negative i32 LoadImm must shorten to Mov_rm64_imm32"
        );
        if ins.code() == Code::Mov_rm64_imm32 && ins.op0_kind() == iced_x86::OpKind::Register {
            saw_mov_rm64_imm32 = true;
            assert_eq!(ins.len(), 7);
        }
        assert!(
            !matches!(
                ins.code(),
                Code::Add_EAX_imm32
                    | Code::Sub_EAX_imm32
                    | Code::And_EAX_imm32
                    | Code::Or_EAX_imm32
                    | Code::Xor_EAX_imm32
                    | Code::Cmp_EAX_imm32
                    | Code::Add_RAX_imm32
                    | Code::Sub_RAX_imm32
                    | Code::And_RAX_imm32
                    | Code::Or_RAX_imm32
                    | Code::Xor_RAX_imm32
                    | Code::Cmp_RAX_imm32
            ),
            "small i8 immediate on EAX/RAX must shorten to imm8 form: {ins}"
        );
    }
    assert!(saw_mov_rm64_imm32);

    let jit = JitCode::new(&code.code).unwrap();
    let mut state = vec![0u8; (code.required_state_size as usize).max(32)];
    state[0..4].copy_from_slice(&0x1234_567au32.to_le_bytes());
    state[4..8].copy_from_slice(&0xffff_ffffu32.to_le_bytes());
    assert_eq!(unsafe { jit.call(&mut state) }, 0);
    let expected_sum = (((0x1234_567au64 & 7) | 0x10) ^ 1) + 5;
    assert_eq!(
        u64::from_le_bytes(state[16..24].try_into().unwrap()),
        expected_sum ^ 0xffff_ffff_ffff_ff00
    );
    assert_eq!(
        u64::from_le_bytes(state[24..32].try_into().unwrap()),
        expected_sum
    );

    // 2. OpSize::S32 load folding into Add32 preserves zero-extension to 64 bits.
    let mut regs = VRegAllocator::new();
    let [a, b, sum] = std::array::from_fn(|_| regs.alloc());
    let mut func = MFunction::new(regs, vec![SpillDesc::transient(); 3]);
    let mut entry = MBlock::new(BlockId(0));
    entry.push(MInst::Load {
        dst: a,
        base: BaseReg::SimState,
        offset: 0,
        size: OpSize::S64,
    });
    entry.push(MInst::Load {
        dst: b,
        base: BaseReg::SimState,
        offset: 8,
        size: OpSize::S32,
    });
    entry.push(MInst::Add32 {
        dst: sum,
        lhs: a,
        rhs: b,
    });
    entry.push(MInst::Store {
        base: BaseReg::SimState,
        offset: 16,
        src: sum,
        size: OpSize::S64,
    });
    entry.push(MInst::Return);
    func.blocks = vec![entry];
    let alloc = regalloc::run_regalloc(&mut func).unwrap();
    let code = emit(&func, &alloc.assignment, alloc.spill_frame_size).unwrap();
    let jit = JitCode::new(&code.code).unwrap();
    let mut state = vec![0u8; (code.required_state_size as usize).max(32)];
    state[0..8].copy_from_slice(&0xffff_ffff_ffff_fff0u64.to_le_bytes());
    state[8..12].copy_from_slice(&0x20u32.to_le_bytes());
    state[12..16].copy_from_slice(&0xdead_beefu32.to_le_bytes());
    assert_eq!(unsafe { jit.call(&mut state) }, 0);
    assert_eq!(
        u64::from_le_bytes(state[16..24].try_into().unwrap()),
        0x10u64
    );

    // 3. Shift-mask-shift and `(x & m1) | (x & m2)` fold in mir_opt::optimize.
    let mut regs = VRegAllocator::new();
    let [x, s1, m1, r1, a1, a2, o1] = std::array::from_fn(|_| regs.alloc());
    let mut func = MFunction::new(regs, vec![SpillDesc::transient(); 7]);
    let mut entry = MBlock::new(BlockId(0));
    entry.push(MInst::Load {
        dst: x,
        base: BaseReg::SimState,
        offset: 0,
        size: OpSize::S64,
    });
    entry.push(MInst::ShrImm {
        dst: s1,
        src: x,
        imm: 4,
    });
    entry.push(MInst::AndImm32 {
        dst: m1,
        src: s1,
        imm: 0xff,
    });
    entry.push(MInst::ShlImm {
        dst: r1,
        src: m1,
        imm: 4,
    });
    entry.push(MInst::AndImm32 {
        dst: a1,
        src: x,
        imm: 0x0f,
    });
    entry.push(MInst::AndImm32 {
        dst: a2,
        src: x,
        imm: 0xf0,
    });
    entry.push(MInst::Or {
        dst: o1,
        lhs: a1,
        rhs: a2,
    });
    entry.push(MInst::Store {
        base: BaseReg::SimState,
        offset: 8,
        src: r1,
        size: OpSize::S64,
    });
    entry.push(MInst::Store {
        base: BaseReg::SimState,
        offset: 16,
        src: o1,
        size: OpSize::S64,
    });
    entry.push(MInst::Return);
    func.blocks = vec![entry];
    crate::mir_opt::optimize(&mut func);
    func.verify();
    assert!(
        !func.blocks[0].insts.iter().any(|i| matches!(
            i,
            MInst::ShrImm { .. } | MInst::ShlImm { .. } | MInst::Or { .. }
        )),
        "shift-mask-shift and same-source masked OR should fold: {:?}",
        func.blocks[0].insts
    );
    let alloc = regalloc::run_regalloc(&mut func).unwrap();
    let code = emit(&func, &alloc.assignment, alloc.spill_frame_size).unwrap();
    let jit = JitCode::new(&code.code).unwrap();
    let mut state = vec![0u8; (code.required_state_size as usize).max(32)];
    state[0..8].copy_from_slice(&0x1234_5678_9abc_def5u64.to_le_bytes());
    assert_eq!(unsafe { jit.call(&mut state) }, 0);
    assert_eq!(
        u64::from_le_bytes(state[8..16].try_into().unwrap()),
        0x0ef0u64
    );
    assert_eq!(
        u64::from_le_bytes(state[16..24].try_into().unwrap()),
        0x00f5u64
    );
}
