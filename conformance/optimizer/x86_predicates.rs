//! Translation validation for small, straight-line windows of actual x86
//! output. Reject any instruction outside the modeled forms, including a
//! change of operand, rather than silently ignoring an unfamiliar effect.
use super::*;
use crate::native::smt::{Bv, Query, State};
use iced_x86::{Decoder, DecoderOptions, Mnemonic as M, Register as R};

type Path = State<(), ()>;

fn check_select(code: &[u8], byte_only: bool) -> Result<(), String> {
    let mut q = Query::default();
    let mut before = Path::new();
    let mut after = before.clone();
    let mut acc = before.load(&mut q, "rax", 0, 64);
    let left = before.load(&mut q, "rcx", 0, 64);
    let right = before.load(&mut q, "rdx", 0, 64);
    let yes = before.load(&mut q, "r9", 0, 64);
    let no = before.load(&mut q, "r8", 0, 64);
    let pred = format!("(bvult {left} {right})");
    let boolean = Bv::select(&pred, &Bv::literal(64, 1), &Bv::literal(64, 0));
    let width = if byte_only { 8 } else { 64 };
    before.store(&mut q, "value", 0, &boolean.extract(0, width));
    before.store(&mut q, "select", 0, &Bv::select(&pred, &yes, &no));

    let mut carry = None;
    let mut nonzero = None;
    let mut selected = no.clone();
    for i in Decoder::new(64, code, DecoderOptions::NONE) {
        match (i.mnemonic(), i.op0_register(), i.op1_register()) {
            (M::And, R::RAX, R::None) if i.op1_kind() != iced_x86::OpKind::Memory => {
                acc = acc.binary("bvand", &Bv::literal(64, i.immediate(1)));
                carry = Some("false".into());
                nonzero = Some(acc.nonzero());
            }
            (M::Cmp, R::RCX, R::RDX) => {
                carry = Some(pred.clone());
                nonzero = Some(format!("(distinct {left} {right})"));
            }
            (M::Setb, R::AL, _) => {
                let byte = Bv::select(
                    carry.as_ref().unwrap(),
                    &Bv::literal(8, 1),
                    &Bv::literal(8, 0),
                );
                acc = acc.extract(8, 56).concat(&byte);
            }
            (M::Movzx, R::EAX, R::AL) => acc = acc.extract(0, 8).resize(64, false),
            (M::Xor, R::ESI, R::ESI) => {
                carry = Some("false".into());
                nonzero = Some("false".into());
            }
            (M::Test, R::AL, R::AL) | (M::Test, R::RAX, R::RAX) => {
                carry = Some("false".into());
                nonzero = Some(if i.op0_register() == R::AL {
                    acc.extract(0, 8).nonzero()
                } else {
                    acc.nonzero()
                });
            }
            (M::Cmovb, R::R8, R::R9) | (M::Cmovne, R::R8, R::R9) => {
                let cond = if i.mnemonic() == M::Cmovb {
                    &carry
                } else {
                    &nonzero
                };
                selected = Bv::select(cond.as_ref().unwrap(), &yes, &selected);
            }
            _ => panic!("unmodeled instruction {i:?}"),
        }
    }
    after.store(&mut q, "value", 0, &acc.extract(0, width));
    after.store(&mut q, "select", 0, &selected);
    q.check(&[before.exit(0)], &[after.exit(0)])
}

#[test]
#[ignore = "requires z3"]
fn formal_x86_predicate_select() {
    let mut assignment = AssignmentMap::default();
    let (cond, yes, no) = (VReg(0), VReg(1), VReg(2));
    assignment.set(cond, PhysReg::RAX);
    assignment.set(yes, PhysReg::R9);
    assignment.set(no, PhysReg::R8);
    for byte_only in [true, false] {
        for clobber in [true, false] {
            for mask in [None, Some(255), Some(-1)] {
                let mut asm = EmitAssembler::new(64).unwrap();
                if let Some(mask) = mask {
                    asm.and(rax, mask).unwrap();
                }
                if byte_only {
                    asm.predicates.byte_only.insert(cond);
                }
                asm.cmp(rcx, rdx).unwrap();
                asm.predicate_value(&assignment, cond, CmpKind::LtU)
                    .unwrap();
                if clobber {
                    asm.xor(esi, esi).unwrap();
                }
                let kind = asm.predicate_flags(&assignment, cond).unwrap();
                asm.select_flags(&assignment, no, yes, no, kind).unwrap();
                check_select(&asm.assemble(0).unwrap(), byte_only).unwrap();
            }
        }
    }

    // The checker must catch the wrong-width fallback on a dirty register.
    let mut bad = EmitAssembler::new(64).unwrap();
    bad.cmp(rcx, rdx).unwrap();
    bad.setb(al).unwrap();
    bad.test(rax, rax).unwrap();
    bad.cmovne(r8, r9).unwrap();
    assert!(check_select(&bad.assemble(0).unwrap(), true).is_err());
}

fn check_zero_selects(code: &[u8]) -> Result<(), String> {
    let mut q = Query::default();
    let mut before = Path::new();
    let mut after = before.clone();
    let x = before.load(&mut q, "rcx", 0, 64);
    let yes = before.load(&mut q, "r9", 0, 64);
    let mut first = before.load(&mut q, "r8", 0, 64);
    let mut second = before.load(&mut q, "rax", 0, 64);
    before.store(&mut q, "first", 0, &Bv::select(&x.nonzero(), &yes, &first));
    before.store(
        &mut q,
        "second",
        0,
        &Bv::select(&x.nonzero(), &yes, &second),
    );

    let mut nz = None;
    for i in Decoder::new(64, code, DecoderOptions::NONE) {
        match (i.mnemonic(), i.op0_register(), i.op1_register()) {
            (M::Test, R::RCX, R::RCX) => nz = Some(x.nonzero()),
            (M::Test, R::ECX, R::ECX) => nz = Some(x.extract(0, 32).nonzero()),
            (M::Cmovne, R::R8, R::R9) => first = Bv::select(nz.as_ref().unwrap(), &yes, &first),
            (M::Cmovne, R::RAX, R::R9) => second = Bv::select(nz.as_ref().unwrap(), &yes, &second),
            _ => panic!("unmodeled instruction {i:?}"),
        }
    }
    after.store(&mut q, "first", 0, &first);
    after.store(&mut q, "second", 0, &second);
    q.check(&[before.exit(0)], &[after.exit(0)])
}

#[test]
#[ignore = "requires z3"]
fn formal_x86_zero_selects() {
    for narrow in [false, true] {
        let mut asm = EmitAssembler::new(64).unwrap();
        if narrow {
            asm.test(ecx, ecx).unwrap();
        } else {
            asm.test(rcx, rcx).unwrap();
        }
        asm.test_zero(PhysReg::RCX).unwrap();
        asm.cmovne(r8, r9).unwrap();
        asm.test_zero(PhysReg::RCX).unwrap();
        asm.cmovne(rax, r9).unwrap();
        check_zero_selects(&asm.assemble(0).unwrap()).unwrap();
    }

    let mut bad = EmitAssembler::new(64).unwrap();
    bad.test(ecx, ecx).unwrap();
    bad.cmovne(r8, r9).unwrap();
    bad.cmovne(rax, r9).unwrap();
    assert!(check_zero_selects(&bad.assemble(0).unwrap()).is_err());
}
