use super::*;

#[test]
fn predicate_flags_stop_at_clobbers_and_labels() {
    let mut assign = AssignmentMap::default();
    let cond = VReg(0);
    assign.set(cond, PhysReg::RAX);
    for barrier in 0..10 {
        let mut asm = EmitAssembler::new(64).unwrap();
        asm.predicates.byte_only.insert(cond);
        asm.cmp(rcx, rdx).unwrap();
        asm.predicate_value(&assign, cond, CmpKind::LtU).unwrap();
        assert_eq!(
            asm.instructions().last().unwrap().mnemonic(),
            Mnemonic::Setb
        );
        asm.mov(byte_ptr(rdi), al).unwrap();
        match barrier {
            0 => {
                for _ in 0..16 {
                    asm.mov(r8d, 1).unwrap();
                }
            }
            1 => asm.add(r8d, 1).unwrap(),
            2 => asm.mov(al, 1).unwrap(),
            3 => asm.mov(ah, 1).unwrap(),
            4 => asm.mov(ax, cx).unwrap(),
            5 => asm.mov(eax, ecx).unwrap(),
            6 => asm.mov(rax, rcx).unwrap(),
            7 => asm.call(rdx).unwrap(),
            8 => asm.xchg(rax, rdx).unwrap(),
            _ => {
                let mut label = asm.create_label();
                asm.set_label(&mut label).unwrap();
            }
        }
        let before = asm.instructions().len();
        let kind = asm.predicate_flags(&assign, cond).unwrap();
        if barrier == 0 {
            assert_eq!(kind, CmpKind::LtU);
            assert_eq!(asm.instructions().len(), before);
        } else {
            assert_eq!(kind, CmpKind::Ne);
            assert_eq!(
                asm.instructions().last().unwrap().mnemonic(),
                Mnemonic::Test
            );
        }
    }
}

#[test]
fn predicate_select_preserves_byte_and_full_width_users() {
    // Reuse the comparison input register, deliberately leaving nonzero
    // upper bytes. Cover a folded memory arm and a flag-clobbering ADD.
    for wide in [false, true] {
        for folded in [false, true] {
            for clobber in [false, true] {
                let mut v = VRegAllocator::new();
                let (input, cond, t, f, d) =
                    (v.alloc(), v.alloc(), v.alloc(), v.alloc(), v.alloc());
                let mut func = MFunction::new(v, vec![SpillDesc::transient(); 5]);
                func.target_features = X86Features::for_test(false);
                let mut b = MBlock::new(BlockId(0));
                let base = BaseReg::SimState;
                b.push(MInst::Load {
                    dst: input,
                    base,
                    offset: 0,
                    size: OpSize::S64,
                });
                b.push(MInst::Store {
                    src: input,
                    base,
                    offset: 32,
                    size: OpSize::S64,
                });
                b.push(MInst::LoadImm { dst: f, value: 9 });
                b.push(MInst::CmpImm {
                    dst: cond,
                    lhs: input,
                    imm: 0,
                    kind: CmpKind::LtS,
                });
                b.push(MInst::Store {
                    src: cond,
                    base,
                    offset: 16,
                    size: if wide { OpSize::S64 } else { OpSize::S8 },
                });
                if folded {
                    b.push(MInst::Load {
                        dst: t,
                        base,
                        offset: 8,
                        size: OpSize::S64,
                    });
                } else if clobber {
                    b.push(MInst::AddImm {
                        dst: t,
                        src: f,
                        imm: 8,
                    });
                } else {
                    b.push(MInst::LoadImm { dst: t, value: 17 });
                }
                b.push(MInst::Select {
                    dst: d,
                    cond,
                    true_val: t,
                    false_val: f,
                });
                b.push(MInst::Store {
                    src: d,
                    base,
                    offset: 24,
                    size: OpSize::S64,
                });
                b.push(MInst::Return);
                func.blocks.push(b);
                let mut a = AssignmentMap::default();
                for (x, reg) in [
                    (input, PhysReg::RAX),
                    (cond, PhysReg::RAX),
                    (t, PhysReg::RCX),
                    (f, PhysReg::RDX),
                    (d, PhysReg::RDX),
                ] {
                    a.set(x, reg);
                }
                let emitted = emit(&func, &a, 0).unwrap();
                let jit = JitCode::new(&emitted.code).unwrap();
                for x in [0u64, 0x100, 1 << 62, 1 << 63, u64::MAX] {
                    let mut s = vec![0xff; emitted.required_state_size.max(40) as usize];
                    s[..8].copy_from_slice(&x.to_le_bytes());
                    s[8..16].copy_from_slice(&17u64.to_le_bytes());
                    assert_eq!(unsafe { jit.call(&mut s) }, 0);
                    assert_eq!(s[16], (x >> 63) as u8);
                    assert_eq!(&s[17..24], &[if wide { 0 } else { 255 }; 7]);
                    assert_eq!(
                        u64::from_le_bytes(s[24..32].try_into().unwrap()),
                        if x >> 63 == 1 { 17 } else { 9 }
                    );
                }
            }
        }
    }
}
