use super::super::mir::*;
use super::optimize;
use mir::{Path, offset, word};
use smt::{Bv, Query};
mod mir;
use crate::native::smt;

// The optimizer sees the raw machine shift and an explicit overshift guard.
const LEGALIZED_SHIFTS: bool = true;

fn function(vregs: VRegAllocator, spills: Vec<SpillDesc>) -> MFunction {
    MFunction::new(vregs, spills)
}

fn target_predicate(path: &Path, predicate: BranchPredicate) -> String {
    match predicate {
        BranchPredicate::BitTest { lhs, bit, non_zero } => {
            let extracted = path.regs[&lhs].extract(usize::from(bit), 1);
            let op = if non_zero { "distinct" } else { "=" };
            format!("({op} {extracted} {})", Bv::literal(1, 0))
        }
        BranchPredicate::TestImm { lhs, imm, non_zero } => {
            let masked = path.regs[&lhs].binary("bvand", &word(u64::from(imm)));
            let op = if non_zero { "distinct" } else { "=" };
            format!("({op} {masked} {})", word(0))
        }
        other => panic!("unsupported x86 branch predicate {other:?}"),
    }
}

fn target_inst(q: &mut Query, path: &mut Path, inst: &MInst) -> Option<Bv> {
    use MInst::*;
    match *inst {
        MulImm { src, imm, .. } => Some(path.regs[&src].binary("bvmul", &word(imm as u64))),
        MulImm32 { src, imm, .. } => Some(
            path.regs[&src]
                .binary("bvmul", &word(imm as u64))
                .resize(32, false)
                .resize(64, false),
        ),
        XorImm { src, imm, .. } => Some(path.regs[&src].binary("bvxor", &word(imm))),
        XorImm32 { src, imm, .. } => Some(
            path.regs[&src]
                .binary("bvxor", &word(imm.into()))
                .resize(32, false)
                .resize(64, false),
        ),
        StoreImm {
            base: BaseReg::SimState,
            offset: at,
            size,
            imm,
        }
        | AndStoreImm {
            base: BaseReg::SimState,
            offset: at,
            size,
            imm,
        }
        | OrStoreImm {
            base: BaseReg::SimState,
            offset: at,
            size,
            imm,
        } => {
            let width = size.bytes() as usize * 8;
            let val = word(imm).resize(width, false);
            let result = match inst {
                StoreImm { .. } => val,
                _ => path.load(q, "mem", offset(at), width).binary(
                    if matches!(inst, AndStoreImm { .. }) {
                        "bvand"
                    } else {
                        "bvor"
                    },
                    &val,
                ),
            };
            path.store(q, "mem", offset(at), &result);
            None
        }
        _ => panic!("unsupported x86 MIR {inst:?}"),
    }
}

fn prepare(f: &mut MFunction) {
    super::super::mir_legalize::legalize(f);
    f.verify_result().unwrap();
}
