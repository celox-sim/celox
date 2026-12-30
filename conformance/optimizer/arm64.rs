use super::optimize;
use crate::mir::*;
use mir::{Path, word};
use smt::{Bv, Query};
mod mir;
mod smt;

// The optimizer runs before legalize_variable_shift_counts.
const LEGALIZED_SHIFTS: bool = false;

fn function(vregs: VRegAllocator, spills: Vec<SpillDesc>) -> MFunction {
    MFunction::for_isel(vregs, spills)
}

fn target_predicate(_: &Path, predicate: BranchPredicate) -> String {
    panic!("unsupported AArch64 branch predicate {predicate:?}")
}

fn target_inst(_: &mut Query, path: &mut Path, inst: &MInst) -> Option<Bv> {
    let r = &path.regs;
    Some(match *inst {
        MInst::BitExtract {
            src, lsb, width, ..
        } => r[&src].extract(lsb.into(), width.into()).resize(64, false),
        MInst::BitInsert {
            base,
            src,
            lsb,
            width,
            ..
        } => {
            assert!(width > 0 && u16::from(lsb) + u16::from(width) <= 64);
            let mask = (u64::MAX >> (64 - width)) << lsb;
            let bits = r[&src]
                .binary("bvshl", &word(lsb.into()))
                .binary("bvand", &word(mask));
            r[&base].binary("bvand", &word(!mask)).binary("bvor", &bits)
        }
        MInst::OrShifted {
            lhs, rhs, shift, ..
        } => r[&lhs].binary("bvor", &r[&rhs].binary("bvshl", &word(shift.into()))),
        _ => panic!("unsupported AArch64 MIR {inst:?}"),
    })
}

fn prepare(_: &mut MFunction) {}
