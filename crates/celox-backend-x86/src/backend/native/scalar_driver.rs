//! Small, straight-line scalar expressions for demand-compiled drivers.
//!
//! Emit directly into the state ABI. A value is a pair of right-justified
//! data and X/Z mask words. Save keeps a left operand across evaluation of
//! its right operand. The innermost pair stays in registers.
//!
//! These entries have no calls, branches out of the expression, or relocations.
pub mod block;
mod encode;
mod known;
mod output;
pub mod schedule;
use super::jit_mem::JitCode;
use iced_x86::{IcedError, code_asm::*};
pub use output::{Counter, Output};

#[derive(Clone, Copy)]
pub enum Operation {
    Constant(u64, u64),
    Read(i32, i32, u8),
    Truncate(u8),
    Shift(u8),
    Sign(u8),
    Save,
    /// Reduction XOR of a right-justified, truncated value.
    Parity,
    /// Select one bit at an unsigned position, or X on a miss.
    BitSelect(u8),
    /// Deposit the low bit in a saved word at a saved unsigned
    /// position. Preserve the whole word if the position misses.
    InsertBit(u8),
    And,
    Or,
    Compare {
        not: bool,
        case: bool,
    },
    /// Equality or inequality ignoring X and Z positions of the RHS.
    Wildcard {
        not: bool,
    },
    // A zero width selects an unsigned comparison.
    Ordered {
        signed_width: u8,
        greater: bool,
        inclusive: bool,
    },
    LogicalShift {
        right: bool,
    },
    Not,
    Invert,
    Concat(u8),
    Select,
    Add,
    Sub,
    Mul,
    Xor,
}

impl Operation {
    fn operands(self) -> usize {
        use Operation::*;
        match self {
            Constant(..) | Read(..) => 0,
            Save | Parity | Truncate(_) | Shift(_) | Sign(_) | Not | Invert => 1,
            Add
            | Sub
            | Mul
            | Xor
            | And
            | Or
            | Compare { .. }
            | Wildcard { .. }
            | Concat(_)
            | Ordered { .. }
            | BitSelect(_)
            | LogicalShift { .. } => 2,
            InsertBit(_) | Select => 3,
        }
    }
}

// Fail closed on incomplete expressions, unmatched saves or a memory
// access outside this image. Count the actual machine loads, including
// any bytes discarded by a following truncate.
fn valid(ops: &[Operation], size: usize) -> bool {
    use Operation::*;
    if ops.len() > 256 || size > i32::MAX as usize {
        return false;
    }
    let mut live = false;
    let mut saved = 0;
    for (i, &op) in ops.iter().enumerate() {
        let n = op.operands();
        if live != (n != 0) || saved < n.saturating_sub(1) {
            return false;
        }
        saved -= n.saturating_sub(1);
        live = !matches!(op, Save);
        match op {
            Save => saved += 1,
            Ordered { signed_width, .. } if signed_width > 64 => return false,
            Truncate(w) | Sign(w) | BitSelect(w) | InsertBit(w) if !(1..=64).contains(&w) => {
                return false;
            }
            Shift(n) | Concat(n) if n >= 64 => return false,
            Read(offset, plane, shift) => {
                if offset < 0 || plane < 0 || shift >= 64 {
                    return false;
                }
                let Some(bytes) = load_size(ops.get(i + 1), shift) else {
                    return false;
                };
                if offset as usize + plane as usize + bytes as usize > size {
                    return false;
                }
            }
            _ => {}
        }
    }
    live && saved == 0
}

fn load_size(next: Option<&Operation>, shift: u8) -> Option<u8> {
    match next {
        Some(Operation::Truncate(w)) if (1..=64 - shift).contains(w) => {
            Some((w + shift).div_ceil(8).next_power_of_two())
        }
        Some(Operation::Truncate(_)) => None,
        _ => Some(8),
    }
}

/// Compile one complete store. The caller of the resulting entry must
/// own an exclusive image at least `size` bytes long.
pub fn compile(ops: &[Operation], to: usize, bytes: usize, size: usize) -> Option<JitCode> {
    if !matches!(bytes, 1 | 2 | 4 | 8) {
        return None;
    }
    compile_to(
        ops,
        Output {
            offset: to,
            width: (bytes * 8) as u8,
            four_state: true,
            changes: None,
            rises: None,
            falls: None,
        },
        size,
    )
}

/// Compile an assignment with the destination's physical representation.
/// Truncate both words to the physical destination before packing.
pub fn compile_to(ops: &[Operation], output: Output, size: usize) -> Option<JitCode> {
    // Scalar reads and writes use signed disp32. A larger state does
    // not change the encodable prefix or the extent of this entry.
    let size = size.min(i32::MAX as usize);
    if !output.within(size) || !valid(ops, size) {
        return None;
    }
    let code = build(ops, output).ok()?;
    let mut mapped = JitCode::new_named_profiled(&code, "celox_scalar_driver", false).ok()?;
    mapped.scalar_extent = Some(size);
    Some(mapped)
}

fn emit_assignment(
    a: &mut CodeAssembler,
    ops: &[Operation],
    output: Output,
) -> Result<(), IcedError> {
    let bytes = output.width.div_ceil(8);
    if !output.four_state && known::emit(a, ops, output.width)? {
        if output.changes.is_none() && output.rises.is_none() && output.falls.is_none() {
            return output::store_bytes(a, output.offset as i32, bytes);
        }
        a.xor(edx, edx)?;
        output.store(a)
    } else if output.four_state
        && matches!(bytes, 1 | 2 | 4)
        && output.rises.is_none()
        && output.falls.is_none()
    {
        emit_packed(a, ops, output, bytes)?;
        output.store_packed(a, bytes)
    } else {
        emit_truncated(a, ops, output.width)?;
        output.store(a)
    }
}

// Keep adjacent planes packed through a copy. The validated read covers
// both planes, and shifting and masking them together discards any bits
// crossing from the high plane into the low plane. As with Output::store,
// leave the exact stored value in rax for the inline scheduler.
fn emit_packed(
    a: &mut CodeAssembler,
    ops: &[Operation],
    out: Output,
    bytes: u8,
) -> Result<(), IcedError> {
    use Operation::*;
    let bits = bytes * 8;
    let mask = (1u64 << out.width) - 1;
    match *ops {
        [Read(at, plane, shift), Truncate(width)]
            if width == out.width && plane == i32::from(bytes) && shift + width <= bits =>
        {
            let source = rdi + at;
            match bytes {
                1 => a.movzx(eax, word_ptr(source))?,
                2 => a.mov(eax, dword_ptr(source))?,
                _ => a.mov(rax, qword_ptr(source))?,
            }
            if shift != 0 {
                a.shr(rax, u32::from(shift))?;
            }
            if width < bits {
                let keep = mask | (mask << bits);
                if bytes == 4 {
                    a.mov(r10, keep)?;
                    a.and(rax, r10)?;
                } else {
                    a.and(eax, keep as u32)?;
                }
            }
        }
        [Read(at, 1, 0), Truncate(1), Not] if out.width == 1 => {
            // Invert the payload, then raise it for either X or Z.
            a.movzx(eax, word_ptr(rdi + at))?;
            a.and(eax, 0x101)?;
            a.xor(eax, 1)?;
            a.mov(edx, eax)?;
            a.shr(edx, 8)?;
            a.or(eax, edx)?;
        }
        _ if out.width == 1 && gate_chain(ops) => emit_gate_chain(a, ops)?,
        [Constant(data, unknown)] => {
            let packed = (data & mask) | ((unknown & mask) << bits);
            if packed == 0 {
                a.xor(eax, eax)?;
            } else if let Ok(value) = u32::try_from(packed) {
                a.mov(eax, value)?;
            } else {
                a.mov(rax, packed)?;
            }
        }
        _ => {
            emit_truncated(a, ops, out.width)?;
            a.shl(rdx, u32::from(bits))?;
            a.or(rax, rdx)?;
        }
    }
    Ok(())
}

// r11 holds the scheduler's pending word, including across inline assignments.
const GATE_REGS: [AsmRegister32; 7] = [eax, ecx, edx, esi, r8d, r9d, r10d];

// valid() has already checked stack balance and the extent of each load.
// A plain read must retain Z. Every tree admitted here applies at least
// one AND or OR, which converts an undetermined result to X.
fn gate_chain(ops: &[Operation]) -> bool {
    use Operation::*;
    let mut depth = 0;
    let mut gate = false;
    for (i, op) in ops.iter().enumerate() {
        match op {
            Read(_, 1, 0..=7) if matches!(ops.get(i + 1), Some(Truncate(1))) => {}
            Truncate(1) => {}
            Invert | Not if i >= 2 && matches!(ops[i - 2], Read(..)) => {}
            Save if depth + 1 < GATE_REGS.len() => depth += 1,
            And | Or if depth != 0 => {
                depth -= 1;
                gate = true;
            }
            _ => return false,
        }
    }
    gate && depth == 0
}

fn emit_gate_chain(a: &mut CodeAssembler, ops: &[Operation]) -> Result<(), IcedError> {
    use Operation::*;
    let mut depth = 0;
    for (i, op) in ops.iter().enumerate() {
        let reg = GATE_REGS[depth];
        match *op {
            Read(offset, _, shift) => {
                a.movzx(reg, word_ptr(rdi + offset))?;
                if shift != 0 {
                    a.shr(reg, u32::from(shift))?;
                }
                a.and(reg, 0x101u32)?;
                if matches!(ops.get(i + 2), Some(Invert | Not)) {
                    a.xor(reg, 1u32)?;
                }
                // Encode definite and possible one in bits 31 and 30.
                // For inputs 0, 1, 0x100, 0x101 the high bytes of the
                // product are 00, ff, 60, 5f. AND/OR propagate both
                // bounds with a single instruction per gate.
                a.imul_3(reg, reg, 0xff60_0000u32 as i32)?;
            }
            Save => depth += 1,
            And | Or => {
                depth -= 1;
                if matches!(op, And) {
                    a.and(GATE_REGS[depth], reg)?;
                } else {
                    a.or(GATE_REGS[depth], reg)?;
                }
            }
            Truncate(_) | Invert | Not => {}
            _ => unreachable!("validated gate expression"),
        }
    }
    // After masking, 00 -> 0, 01 -> 0x101 (X), 11 -> 1.
    a.shr(eax, 30)?;
    a.imul_3(eax, eax, 0x181i32)?;
    a.and(eax, 0x101u32)
}

fn emit_truncated(a: &mut CodeAssembler, ops: &[Operation], width: u8) -> Result<(), IcedError> {
    emit(a, ops)?;
    // Keep high data bits out of the packed X/Z mask and padding
    // out of comparisons against the previous value.
    if width < 64 && !matches!(ops.last(), Some(Operation::Truncate(w)) if *w <= width) {
        emit(a, &[Operation::Truncate(width)])?;
    }
    Ok(())
}

fn build(ops: &[Operation], output: Output) -> Result<Vec<u8>, encode::Error> {
    let mut a = encode::assembler()?;
    emit_assignment(&mut a, ops, output)?;
    a.xor(eax, eax)?;
    a.ret()?;
    encode::local(&a, &mut [])
}

fn emit(a: &mut CodeAssembler, ops: &[Operation]) -> Result<(), IcedError> {
    // rdi points at the state. rdx:rax holds the current mask and
    // payload. rsi:rcx holds the saved operand when it fits.
    // Keep r11 free for the pending word when a scheduling page
    // embeds this body, including previously compiled scalar code.
    let mut saved = false;
    for (at, &op) in ops.iter().enumerate() {
        use Operation::*;
        if op.operands() >= 2 {
            if saved {
                saved = false;
            } else {
                a.pop(rsi)?;
                a.pop(rcx)?;
            }
        }
        match op {
            Constant(value, mask) => {
                if value == 0 {
                    a.xor(eax, eax)?;
                } else {
                    a.mov(rax, value)?;
                }
                if mask == 0 {
                    a.xor(edx, edx)?;
                } else {
                    a.mov(rdx, mask)?;
                }
            }
            Read(offset, plane, shift) => {
                let size = load_size(ops.get(at + 1), shift).expect("validated load");
                let packed = plane == i32::from(size) && size <= 4;
                match if packed { size * 2 } else { size } {
                    1 => a.movzx(eax, byte_ptr(rdi + offset))?,
                    2 => a.movzx(eax, word_ptr(rdi + offset))?,
                    4 => a.mov(eax, dword_ptr(rdi + offset))?,
                    _ => a.mov(rax, qword_ptr(rdi + offset))?,
                }
                if packed {
                    a.mov(rdx, rax)?;
                    a.shr(rdx, u32::from(size) * 8)?;
                } else if plane != 0 {
                    match size {
                        1 => a.movzx(edx, byte_ptr(rdi + offset + plane))?,
                        2 => a.movzx(edx, word_ptr(rdi + offset + plane))?,
                        4 => a.mov(edx, dword_ptr(rdi + offset + plane))?,
                        _ => a.mov(rdx, qword_ptr(rdi + offset + plane))?,
                    }
                } else {
                    a.xor(edx, edx)?;
                }
                if shift > 0 {
                    a.shr(rax, u32::from(shift))?;
                    if plane != 0 {
                        a.shr(rdx, u32::from(shift))?;
                    }
                }
            }
            Save => {
                debug_assert!(!saved);
                saved = ops[at + 1..]
                    .iter()
                    .find(|op| matches!(op, Save) || op.operands() >= 2)
                    .is_some_and(|op| !matches!(op, Save));
                if saved {
                    a.mov(rcx, rax)?;
                    a.mov(rsi, rdx)?;
                } else {
                    a.push(rax)?;
                    a.push(rdx)?;
                }
            }
            Truncate(width) => {
                let m = u64::MAX >> (64 - width);
                if width < 32 {
                    a.and(eax, m as u32)?;
                    a.and(edx, m as u32)?;
                } else if width == 32 {
                    a.mov(eax, eax)?;
                    a.mov(edx, edx)?;
                } else if width != 64 {
                    a.mov(r10, m)?;
                    a.and(rax, r10)?;
                    a.and(rdx, r10)?;
                }
            }
            Ordered {
                signed_width: signed,
                greater,
                inclusive,
            } => {
                a.or(rdx, rsi)?;
                a.setnz(dl)?;
                a.movzx(edx, dl)?;
                // Move both sign bits to bit 63 without changing order.
                if signed != 0 && signed != 64 {
                    let shift = 64 - u32::from(signed);
                    a.shl(rcx, shift)?;
                    a.shl(rax, shift)?;
                }
                if greater {
                    a.cmp(rax, rcx)?;
                } else {
                    a.cmp(rcx, rax)?;
                }
                match (signed != 0, inclusive) {
                    (false, false) => a.setb(al)?,
                    (false, true) => a.setbe(al)?,
                    (true, false) => a.setl(al)?,
                    (true, true) => a.setle(al)?,
                }
                a.movzx(eax, al)?;
                a.or(eax, edx)?;
            }
            Parity => {
                // Fold the high bytes into the low byte. The parity
                // flag from the last XOR covers precisely that byte.
                for n in [32u32, 16, 8] {
                    a.mov(r10, rax)?;
                    a.shr(r10, n)?;
                    a.xor(rax, r10)?;
                }
                a.setnp(al)?;
                a.movzx(eax, al)?;
                a.test(rdx, rdx)?;
                a.setnz(dl)?;
                a.movzx(edx, dl)?;
                a.or(eax, edx)?;
            }
            BitSelect(width) => {
                // Register BT uses the low six position bits. Force X
                // in both planes if the full index is unknown or too big.
                a.cmp(rax, i32::from(width))?;
                a.setae(r10b)?;
                a.test(rdx, rdx)?;
                a.setnz(dl)?;
                a.or(r10b, dl)?;
                a.bt(rsi, rax)?;
                a.setc(dl)?;
                a.bt(rcx, rax)?;
                a.setc(al)?;
                a.or(dl, r10b)?;
                a.or(al, r10b)?;
                a.movzx(edx, dl)?;
                a.movzx(eax, al)?;
            }
            LogicalShift { right } => {
                let mut unknown = a.create_label();
                let mut zero = a.create_label();
                let mut end = a.create_label();
                // A masked count poisons the whole result. Hardware only
                // considers the low six bits, so test for overshift first.
                a.test(rdx, rdx)?;
                a.jnz(unknown)?;
                a.cmp(rax, 64)?;
                a.jae(zero)?;
                a.xchg(rax, rcx)?;
                a.mov(rdx, rsi)?;
                if right {
                    a.shr(rax, cl)?;
                    a.shr(rdx, cl)?;
                } else {
                    a.shl(rax, cl)?;
                    a.shl(rdx, cl)?;
                }
                a.jmp(end)?;
                a.set_label(&mut unknown)?;
                a.mov(rax, -1i64)?;
                a.mov(rdx, rax)?;
                a.jmp(end)?;
                a.set_label(&mut zero)?;
                a.xor(eax, eax)?;
                a.xor(edx, edx)?;
                a.set_label(&mut end)?;
                a.nop()?;
            }
            Add | Sub | Mul => {
                match op {
                    Add => a.add(rax, rcx)?,
                    Sub => {
                        a.sub(rcx, rax)?;
                        a.mov(rax, rcx)?;
                    }
                    _ => a.imul_2(rax, rcx)?,
                }
                a.or(rdx, rsi)?;
                a.neg(rdx)?;
                a.sbb(rdx, rdx)?;
                a.or(rax, rdx)?;
            }
            Xor => {
                a.xor(rax, rcx)?;
                a.or(rdx, rsi)?;
                a.or(rax, rdx)?;
            }
            Sign(n) => {
                if n == 1 {
                    a.neg(rax)?;
                    a.neg(rdx)?;
                } else {
                    let s = 64 - u32::from(n);
                    a.shl(rax, s)?;
                    a.sar(rax, s)?;
                    a.shl(rdx, s)?;
                    a.sar(rdx, s)?;
                }
            }
            Shift(n) => {
                a.shr(rax, u32::from(n))?;
                a.shr(rdx, u32::from(n))?;
            }
            Invert => {
                a.not(rax)?;
                a.or(rax, rdx)?;
            }
            Not => {
                // !0=1, !1=0, !X=!Z=X. The operand here is one bit.
                a.xor(eax, 1)?;
                a.or(eax, edx)?;
            }
            And | Or => {
                // Use the upper and lower bounds of the set of possible values.
                // The payload holds possible ones. The second word holds definite ones.
                // Their difference gives the mask, normalizing X and Z to X.
                a.or(rax, rdx)?;
                a.or(rcx, rsi)?;
                a.xor(rdx, rax)?;
                a.xor(rsi, rcx)?;
                if matches!(op, And) {
                    a.and(rax, rcx)?;
                    a.and(rdx, rsi)?;
                } else {
                    a.or(rax, rcx)?;
                    a.or(rdx, rsi)?;
                }
                a.xor(rdx, rax)?;
            }
            Compare { not, .. } | Wildcard { not } => {
                let case = matches!(op, Compare { case: true, .. });
                a.xor(rax, rcx)?;
                a.xor(r8d, r8d)?;
                if case {
                    a.xor(rdx, rsi)?;
                    a.or(rax, rdx)?;
                } else {
                    if matches!(op, Wildcard { .. }) {
                        // A known mismatch wins over an unknown on the
                        // left. Mask both sets of bits with the same RHS.
                        a.not(rdx)?;
                        a.and(rax, rdx)?;
                        a.and(rdx, rsi)?;
                    } else {
                        a.or(rdx, rsi)?;
                    }
                    a.mov(r9, rdx)?;
                    a.not(r9)?;
                    a.and(rax, r9)?;
                }
                if not {
                    a.setne(r8b)?;
                } else {
                    a.sete(r8b)?;
                }
                if case {
                    a.xor(edx, edx)?;
                } else {
                    a.test(rax, rax)?;
                    a.sete(cl)?;
                    a.test(rdx, rdx)?;
                    a.setne(dl)?;
                    a.and(dl, cl)?;
                    a.movzx(edx, dl)?;
                    a.or(r8d, edx)?;
                }
                a.mov(eax, r8d)?;
            }
            Concat(n) => {
                a.shl(rcx, u32::from(n))?;
                a.shl(rsi, u32::from(n))?;
                a.or(rax, rcx)?;
                a.or(rdx, rsi)?;
            }
            InsertBit(width) => {
                // r9:r8 is the previous value, rsi:rcx the position,
                // and rdx:rax the new bit. Keep Z in either value.
                a.pop(r9)?;
                a.pop(r8)?;
                let mut done = a.create_label();
                a.test(rsi, rsi)?;
                a.jnz(done)?;
                a.cmp(rcx, i32::from(width))?;
                a.jae(done)?;
                a.btr(r8, rcx)?;
                a.btr(r9, rcx)?;
                a.and(eax, 1u32)?;
                a.and(edx, 1u32)?;
                a.shl(rax, cl)?;
                a.shl(rdx, cl)?;
                a.or(r8, rax)?;
                a.or(r9, rdx)?;
                a.set_label(&mut done)?;
                a.mov(rax, r8)?;
                a.mov(rdx, r9)?;
            }
            Select => {
                // Merge under an ambiguous condition (IEEE 1800 Table 11-20).
                a.pop(r9)?;
                a.pop(r8)?;
                let mut next = a.create_label();
                let mut merge = a.create_label();
                a.test(r9, r9)?;
                a.jnz(merge)?;
                a.test(r8, r8)?;
                a.cmovne(rax, rcx)?;
                a.cmovne(rdx, rsi)?;
                a.jmp(next)?;
                a.set_label(&mut merge)?;
                a.xor(rcx, rax)?;
                a.xor(rsi, rdx)?;
                a.or(rcx, rsi)?;
                a.or(rax, rcx)?;
                a.or(rdx, rcx)?;
                // Even matching Z bits become X. A known condition
                // bypasses this block and retains the selected Zs.
                a.or(rax, rdx)?;
                a.set_label(&mut next)?;
            }
        }
    }
    debug_assert!(!saved);
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::{Operation::*, *};

    use celox_sir::{
        BinaryOp as B, SIRValue,
        interp::{alu_binary, eval_mux},
    };
    fn code(ops: &[Operation], bytes: i32) -> JitCode {
        compile(ops, 48, bytes as usize, 64).unwrap()
    }
    fn value(d: u64, m: u64) -> SIRValue {
        SIRValue {
            payload: d.into(),
            mask: m.into(),
        }
    }
    fn run(code: &JitCode, mut words: [u64; 8], bytes: usize) -> SIRValue {
        // SAFETY: all reads are complete lanes before byte 48 and the result at
        // offset 48 occupies at most 16 bytes. The image is only accessed here.
        assert_eq!(unsafe { (code.fn_ptr)(words.as_mut_ptr().cast()) }, 0);
        let data = [words[6].to_le_bytes(), words[7].to_le_bytes()].concat();
        assert!(data[2 * bytes..].iter().all(|b| *b == 0xAA));
        SIRValue {
            payload: num_bigint::BigUint::from_bytes_le(&data[..bytes]),
            mask: num_bigint::BigUint::from_bytes_le(&data[bytes..2 * bytes]),
        }
    }
    #[test]
    fn gate_chains_pack_known_unknown_and_floating_inputs() {
        let out = Output {
            offset: 48,
            width: 1,
            four_state: true,
            changes: None,
            rises: None,
            falls: None,
        };
        for shift in [0, 3, 7] {
            let gate = [
                Read(0, 1, shift),
                Truncate(1),
                Save,
                Read(8, 1, shift),
                Truncate(1),
                Not,
                Save,
                Read(16, 1, shift),
                Truncate(1),
                Or,
                And,
                Save,
                Read(24, 1, shift),
                Truncate(1),
                Invert,
                Truncate(1),
                Or,
            ];
            assert!(gate_chain(&gate));
            let code = compile_to(&gate, out, 64).unwrap();
            for bits in 0..256u64 {
                let lane = |i: usize| ((bits >> (2 * i)) & 1, (bits >> (2 * i + 1)) & 1);
                let mut words = [0xaaaa_aaaa_aaaa_aaaau64; 8];
                for (i, w) in words[..4].iter_mut().enumerate() {
                    let (payload, mask) = lane(i);
                    // No assumptions about padding or adjacent state.
                    *w = !(0x101u64 << shift) | ((payload | (mask << 8)) << shift);
                }
                let read = |i, negate| {
                    let (payload, mask) = lane(i);
                    value(
                        if negate {
                            (payload ^ 1) | mask
                        } else {
                            payload
                        },
                        mask,
                    )
                };
                let op = |binary, left, right| {
                    alu_binary(&binary, &left, &right, 1, 1, 1, false, true).unwrap()
                };
                let pair = op(B::Or, read(1, true), read(2, false));
                let group = op(B::And, read(0, false), pair);
                let expected = op(B::Or, group, read(3, true));
                assert_eq!(run(&code, words, 1), expected, "{bits} shift {shift}");
            }
        }
        assert!(!gate_chain(&[Read(0, 1, 0), Truncate(1)]));
        assert!(!gate_chain(&[
            Read(0, 2, 0),
            Truncate(1),
            Save,
            Read(4, 1, 0),
            Truncate(1),
            And
        ]));
        let mut deep = Vec::new();
        for _ in 0..GATE_REGS.len() {
            deep.extend([Read(0, 1, 0), Truncate(1), Save]);
        }
        deep.extend([Read(8, 1, 0), Truncate(1)]);
        deep.extend([And; GATE_REGS.len()]);
        assert!(!gate_chain(&deep));
        assert!(compile_to(&deep, out, 64).is_some());
    }

    #[test]
    fn packed_copies_keep_padding_and_neighboring_lanes_out_of_both_planes() {
        for width in 1..=32u8 {
            let bytes = width.div_ceil(8);
            if bytes == 3 {
                continue;
            }
            let out = Output {
                offset: 15,
                width,
                four_state: true,
                changes: None,
                rises: None,
                falls: None,
            };
            let check = |ops: &[Operation], data: u64, mask: u64| {
                let size = out.offset + usize::from(bytes) * 2;
                let jit = compile_to(ops, out, size).unwrap();
                let mut image = vec![0x5a; size + 1];
                image[3..11].copy_from_slice(&0xef02_a571_c24b_3d96u64.to_le_bytes());
                let mut expected = image.clone();
                let kept = (1u64 << width) - 1;
                let packed = (data & kept) | ((mask & kept) << (bytes * 8));
                expected[out.offset..size]
                    .copy_from_slice(&packed.to_le_bytes()[..size - out.offset]);
                // SAFETY: The validated code receives an exclusive image of at least size bytes.
                assert_eq!(unsafe { jit.call(&mut image) }, 0);
                assert_eq!(image, expected, "width {width}");
            };
            let input = 0xef02_a571_c24b_3d96u64;
            for shift in 0..=bytes * 8 - width {
                check(
                    &[Read(3, i32::from(bytes), shift), Truncate(width)],
                    input >> shift,
                    input >> (bytes * 8 + shift),
                );
            }
            check(&[Constant(input, !input)], input, !input);
        }
    }

    #[test]
    fn reject_malformed_entries() {
        let one = Constant(1, 0);
        for ops in [
            vec![],
            vec![one, Save],
            vec![one, Save, one],
            vec![one, Save, one, Select],
            vec![one, Add],
            vec![one, Save, Save, one, Add],
            vec![one, one],
            vec![one, Sign(0)],
            vec![one, Truncate(65)],
            vec![one, Shift(64)],
            vec![Read(1, 56, 0)],
            vec![Read(-1, 0, 1)],
            vec![Read(0, -1, 0)],
            vec![Read(0, 1, 1), Truncate(64)],
            vec![Read(0, 0, 64)],
            vec![Read(0, i32::MAX, 0)],
            vec![Read(63, 1, 0), Truncate(1)],
        ] {
            assert!(compile(&ops, 48, 8, 64).is_none());
        }
        for (at, n) in [(49, 8), (63, 1), (usize::MAX, 1), (0, 0), (0, 3)] {
            assert!(compile(&[one], at, n, 64).is_none());
        }
    }

    #[test]
    fn nested_saved_pairs_and_sign_extension() {
        let jit = code(
            &[
                Read(0, 0, 0),
                Truncate(1),
                Save,
                Constant(1, 1),
                Sign(1),
                Save,
                Constant(0x10, 0),
                Save,
                Constant(2, 0),
                Sub,
                Truncate(8),
                Select,
            ],
            8,
        );
        for c in [0, 1] {
            let v = if c == 1 {
                value(u64::MAX, u64::MAX)
            } else {
                value(14, 0)
            };
            assert_eq!(run(&jit, [c, 0, 0, 0, 0, 0, 0, 0], 8), v);
        }
    }

    #[test]
    fn wildcard_comparisons_distinguish_x_z_and_definite_mismatches() {
        // Every pair of two-bit values, with each bit in 0, 1, X or Z.
        for (not, binary) in [(false, B::EqWildcard), (true, B::NeWildcard)] {
            let jit = code(
                &[
                    Read(0, 8, 0),
                    Truncate(2),
                    Save,
                    Read(16, 8, 0),
                    Truncate(2),
                    Wildcard { not },
                ],
                1,
            );
            for n in 0..256u64 {
                let [a, m, b, k] = [0, 2, 4, 6].map(|i| n >> i & 3);
                let expected =
                    alu_binary(&binary, &value(a, m), &value(b, k), 2, 2, 1, false, true).unwrap();
                assert_eq!(
                    run(
                        &jit,
                        [a, m, b, k, 0, 0, 0xAAAAAAAAAAAAAAAA, 0xAAAAAAAAAAAAAAAA],
                        1
                    ),
                    expected,
                    "{n:#x} {binary:?}"
                );
            }
        }
    }

    #[test]
    fn compare_planes() {
        for width in [1u8, 3, 8, 9, 16, 19, 31, 32, 33, 57, 64] {
            let bits = u64::MAX >> (64 - width);
            let bytes = width.div_ceil(8).next_power_of_two() as usize;
            for (op, binary) in [
                (Add, B::Add),
                (Sub, B::Sub),
                (Mul, B::Mul),
                (Xor, B::Xor),
                (And, B::And),
                (Or, B::Or),
                (And, B::LogicAnd),
                (Or, B::LogicOr),
                (
                    Compare {
                        not: false,
                        case: false,
                    },
                    B::Eq,
                ),
                (
                    Compare {
                        not: true,
                        case: false,
                    },
                    B::Ne,
                ),
                (
                    Compare {
                        not: false,
                        case: true,
                    },
                    B::EqCase,
                ),
                (
                    Compare {
                        not: true,
                        case: true,
                    },
                    B::NeCase,
                ),
                (Wildcard { not: false }, B::EqWildcard),
                (Wildcard { not: true }, B::NeWildcard),
            ] {
                if matches!(binary, B::LogicAnd | B::LogicOr) && width != 1 {
                    continue;
                }
                let (out, n) = if matches!(op, Compare { .. } | Wildcard { .. }) {
                    (1, 1)
                } else {
                    (width as usize, bytes)
                };
                let jit = code(
                    &[
                        Read(0, 8, 0),
                        Truncate(width),
                        Save,
                        Read(16, 8, 0),
                        Truncate(width),
                        op,
                        Truncate(out as u8),
                    ],
                    n as i32,
                );
                for a in 0..16u64 {
                    let mut s = a + 1;
                    let mut next = |i| {
                        s = s.wrapping_mul(6364136223846793005).wrapping_add(1);
                        (s & !1) | ((a >> i) & 1u64)
                    };
                    let [x, m, y, k] = [next(0), next(1), next(2), next(3)];
                    let (m, k) = if a % 2 == 0 { (m & 1, k & 1) } else { (m, k) };
                    let input = [x, m, y, k, 0, 0, 0xAAAAAAAAAAAAAAAA, 0xAAAAAAAAAAAAAAAA];
                    let left = value(x & bits, m & bits);
                    let right = value(y & bits, k & bits);
                    let expected = alu_binary(
                        &binary,
                        &left,
                        &right,
                        width as usize,
                        width as usize,
                        out,
                        false,
                        true,
                    )
                    .unwrap();
                    assert_eq!(
                        run(&jit, input, n),
                        expected,
                        "{binary:?} width {width} data {input:?}"
                    );
                }
            }
        }
    }
    #[test]
    fn unary_and_routing() {
        use celox_sir::{UnaryOp as U, interp::alu_unary};
        for (op, unary) in [(Not, U::LogicNot), (Invert, U::BitNot)] {
            let jit = code(&[Read(0, 8, 1), Truncate(1), op, Truncate(1)], 1);
            for i in 0..4u64 {
                let (d, m) = (i & 1, i >> 1);
                let words = [
                    d * 2 + 1,
                    m * 2 + 1,
                    0,
                    0,
                    0,
                    0,
                    0xAAAAAAAAAAAAAAAA,
                    0xAAAAAAAAAAAAAAAA,
                ];
                let expected = alu_unary(&unary, &value(d, m), 1, false, 1).unwrap();
                assert_eq!(run(&jit, words, 1), expected);
            }
        }
        let jit = code(
            &[
                Constant(2, 1),
                Save,
                Read(0, 8, 0),
                Shift(5),
                Truncate(3),
                Concat(3),
            ],
            1,
        );
        let words = [
            0x8f,
            0xfb,
            0,
            0,
            0,
            0,
            0xAAAAAAAAAAAAAAAA,
            0xAAAAAAAAAAAAAAAA,
        ];
        assert_eq!(run(&jit, words, 1), value(20, 15));
    }
    #[test]
    fn adjacent_planes() {
        for n in [1, 2, 4] {
            let width = (n * 8) as u8;
            for shift in 0..=7 {
                let ops = [
                    Read(0, n, shift),
                    Truncate(width - shift),
                    Save,
                    Read(8, n, 0),
                    Truncate(width - shift),
                    And,
                ];
                let jit = code(&ops, n);
                for i in 0..64u64 {
                    let a = i.wrapping_mul(0x91c3fae1997564d3);
                    let b = (!i).wrapping_mul(0xabfe330db77a7821);
                    let mask = (1u64 << width) - 1;
                    let left = value((a & mask) >> shift, ((a >> width) & mask) >> shift);
                    let right = value(b & (mask >> shift), (b >> width) & (mask >> shift));
                    let w = usize::from(width - shift);
                    let expected =
                        alu_binary(&B::And, &left, &right, w, w, w, false, true).unwrap();
                    assert_eq!(
                        run(
                            &jit,
                            [a, b, 0, 0, 0, 0, 0xAAAAAAAAAAAAAAAA, 0xAAAAAAAAAAAAAAAA],
                            n as usize
                        ),
                        expected
                    );
                }
            }
        }
    }

    #[test]
    fn packing_discards_high_payload_bits() {
        for n in [1, 2, 4] {
            let mask = (1u64 << (n * 8)) - 1;
            let add = code(&[Constant(mask, 0), Save, Constant(1, 0), Add], n);
            let invert = code(&[Constant(0, 0), Invert], n);
            let mut image = [0; 8];
            image[6..].fill(0xaaaaaaaaaaaaaaaa);
            assert_eq!(run(&add, image, n as usize), value(0, 0));
            assert_eq!(run(&invert, image, n as usize), value(mask, 0));
        }
    }

    #[test]
    fn parity_and_bit_selection_preserve_four_state_rules() {
        for width in [1, 3, 8, 17, 31, 32, 63, 64] {
            let high = 1u64 << (width - 1);
            let bits = u64::MAX >> (64 - width);
            let parity = code(&[Read(0, 8, 0), Truncate(width), Parity], 8);
            let insert = code(
                &[
                    Read(0, 8, 0),
                    Truncate(width),
                    Save,
                    Read(16, 8, 0),
                    Save,
                    Read(32, 8, 0),
                    InsertBit(width),
                ],
                8,
            );
            let select = code(
                &[
                    Read(0, 8, 0),
                    Truncate(width),
                    Save,
                    Read(16, 8, 0),
                    BitSelect(width),
                ],
                8,
            );
            for data in [0, 0x23456789abcdef10, high, bits, u64::MAX] {
                for mask in [0, high, 1, !bits] {
                    let expected = if mask & bits != 0 {
                        value(1, 1)
                    } else {
                        value(u64::from((data & bits).count_ones() & 1), 0)
                    };
                    assert_eq!(run(&parity, [data, mask, 0, 0, 0, 0, 0, 0], 8), expected);
                    for pos in [0, u64::from(width - 1), u64::from(width), 64, u64::MAX] {
                        for unknown in [0, 1 << 63] {
                            let expected = if unknown != 0 || pos >= u64::from(width) {
                                value(1, 1)
                            } else {
                                value(data >> pos & 1, mask >> pos & 1)
                            };
                            assert_eq!(
                                run(&select, [data, mask, pos, unknown, 0, 0, 0, 0], 8),
                                expected
                            );
                            let update = |old: u64, bit: u64| {
                                if unknown != 0 || pos >= u64::from(width) {
                                    old & bits
                                } else {
                                    (old & bits & !(1 << pos)) | (bit << pos)
                                }
                            };
                            for (v, m) in [(0, 1), (1, 0), (1, 1), (0, 0)] {
                                assert_eq!(
                                    run(&insert, [data, mask, pos, unknown, v, m, 0, 0], 8),
                                    value(update(data, v), update(mask, m))
                                );
                            }
                        }
                    }
                }
            }
        }
        for width in [0, 65] {
            assert!(!valid(
                &[Constant(0, 0), Save, Constant(0, 0), BitSelect(width)],
                8
            ));
        }
    }
    #[test]
    fn ordered_and_logical_shift() {
        for width in [1u8, 5, 8, 13, 31, 32, 33, 57, 64] {
            let bits = u64::MAX >> (64 - width);
            let sign = 1u64 << (width - 1);
            for binary in [
                B::LtS,
                B::GtS,
                B::LeS,
                B::GeS,
                B::LtU,
                B::GtU,
                B::LeU,
                B::GeU,
                B::Shl,
                B::Shr,
            ] {
                let signed = matches!(binary, B::LtS | B::GtS | B::LeS | B::GeS);
                let shift = matches!(binary, B::Shl | B::Shr);
                let op = if shift {
                    LogicalShift {
                        right: binary == B::Shr,
                    }
                } else {
                    Ordered {
                        signed_width: if signed { width } else { 0 },
                        greater: matches!(binary, B::GtS | B::GeS | B::GtU | B::GeU),
                        inclusive: matches!(binary, B::LeS | B::GeS | B::LeU | B::GeU),
                    }
                };
                let rhs = if shift { 64 } else { width };
                let out = if shift { width } else { 1 };
                let jit = code(
                    &[
                        Read(0, 8, 0),
                        Truncate(width),
                        Save,
                        Read(16, 8, 0),
                        Truncate(rhs),
                        op,
                        Truncate(out),
                    ],
                    8,
                );
                for x in [0, 1, sign - 1, sign, bits] {
                    for y in [0, 1, sign - 1, sign, bits, 63, 64, u64::MAX] {
                        let y = if shift { y } else { y & bits };
                        for (m, k) in [(0, 0), (1, 0), (0, 1), (sign, 1)] {
                            let expected = alu_binary(
                                &binary,
                                &value(x, m),
                                &value(y, k),
                                width as usize,
                                rhs as usize,
                                out as usize,
                                signed,
                                true,
                            )
                            .unwrap();
                            assert_eq!(
                                run(&jit, [x, m, y, k, 0, 0, 0, 0], 8),
                                expected,
                                "{binary:?} width {width} {x} {m} {y} {k}"
                            );
                        }
                    }
                }
            }
        }
    }

    fn target(width: u8, four_state: bool) -> Output {
        Output {
            offset: 0,
            width,
            four_state,
            changes: Some(Counter {
                offset: 16,
                four_state: true,
            }),
            rises: None,
            falls: None,
        }
    }
    fn execute(jit: &JitCode, image: &mut [u8; 64]) {
        // SAFETY: each caller compiles against exactly this image size.
        assert_eq!(unsafe { jit.call(image) }, 0);
    }

    #[test]
    fn packed_changes_ignore_old_padding_and_count_both_planes() {
        for width in (1..=16u8).chain(25..=32) {
            let bytes = usize::from(width.div_ceil(8));
            let mask = (1u64 << width) - 1;
            let high = 1u64 << (width - 1);
            let dst = 64 - 2 * bytes;
            let out = Output {
                offset: dst,
                ..target(width, true)
            };
            let read = [Read(3, bytes as i32, 0), Truncate(width)];
            let computed = [read[0], read[1], Save, Constant(0, 0), Xor];
            for ops in [&read[..], &computed[..]] {
                let jit = compile_to(ops, out, 64).unwrap();
                for (data, unknown, delta_data, delta_mask) in [
                    (0, 0, 0, 0),
                    (mask, mask, 0, 0),
                    (high, high, high, 0),
                    (high, high, 0, high),
                ] {
                    let mut image = [0xabu8; 64];
                    let mut put = |at: usize, v: u64| {
                        image[at..at + bytes].copy_from_slice(&v.to_le_bytes()[..bytes])
                    };
                    put(3, data | !mask);
                    put(3 + bytes, unknown | !mask);
                    put(dst, (data ^ delta_data) | !mask);
                    put(dst + bytes, (unknown ^ delta_mask) | !mask);
                    image[16..20].fill(0xff);
                    let mut expected = image;
                    expected[dst..dst + bytes].copy_from_slice(&data.to_le_bytes()[..bytes]);
                    expected[dst + bytes..].copy_from_slice(&unknown.to_le_bytes()[..bytes]);
                    if delta_data | delta_mask != 0 {
                        expected[16..24].fill(0);
                    }
                    execute(&jit, &mut image);
                    assert_eq!(image, expected, "width {width}, {} operations", ops.len());
                }
            }
        }
    }

    #[test]
    fn counted_scalar_changes() {
        let out = Output {
            rises: Some(Counter {
                offset: 24,
                four_state: false,
            }),
            falls: Some(Counter {
                offset: 32,
                four_state: true,
            }),
            ..target(1, true)
        };
        let jit = compile_to(&[Read(48, 1, 0), Truncate(1)], out, 64).unwrap();
        for old in 0..4u8 {
            for new in 0..4u8 {
                let mut image = [0xff; 64];
                image[0] = old & 1;
                image[1] = old >> 1;
                image[48] = new & 1;
                image[49] = new >> 1;
                let mut expected = image;
                expected[0] = new & 1;
                expected[1] = new >> 1;
                if old != new {
                    // Start at u32::MAX to cover wrapping. The four-state
                    // counters also clear the old mask when incremented.
                    expected[16..24].fill(0);
                    if old == 0 || new == 1 {
                        expected[24..28].fill(0);
                    }
                    if old == 1 || new == 0 {
                        expected[32..40].fill(0);
                    }
                }
                execute(&jit, &mut image);
                assert_eq!(image, expected, "{old} -> {new}");
            }
        }
    }

    #[test]
    fn exact_stores_and_two_state_conversion() {
        for width in 1..=64u8 {
            let len = usize::from(width.div_ceil(8));
            let mask = u64::MAX >> (64 - width);
            let data = 0xa97453e72c6d8bf5 & mask;
            let unknown = 0x86bde077eed4416f & mask;
            for four in [false, true] {
                let out = target(width, four);
                let jit = compile_to(&[Constant(data, unknown)], out, 64).unwrap();
                let mut image = [0xab; 64];
                image[0] = !((if four { data } else { data & !unknown }) as u8);
                image[16..20].fill(0);
                let mut expected = image;
                let bits = if four { data } else { data & !unknown };
                expected[..len].copy_from_slice(&bits.to_le_bytes()[..len]);
                if four {
                    expected[len..2 * len].copy_from_slice(&unknown.to_le_bytes()[..len]);
                }
                expected[16..24].copy_from_slice(&1u64.to_le_bytes());
                // Repeated writes of the same value do not increment.
                for _ in 0..2 {
                    execute(&jit, &mut image);
                    assert_eq!(image, expected, "width {width} four-state {four}");
                }
            }
        }
    }
    #[test]
    fn reject_invalid_destinations() {
        let out = target(9, true);
        for bad in [
            Output {
                offset: usize::MAX,
                ..out
            },
            Output { width: 0, ..out },
            Output { width: 65, ..out },
            Output {
                rises: out.changes,
                ..out
            },
            Output {
                changes: Some(Counter {
                    offset: 3,
                    four_state: false,
                }),
                ..out
            },
            Output {
                changes: Some(Counter {
                    offset: 57,
                    four_state: true,
                }),
                ..out
            },
            Output {
                offset: 58,
                width: 24,
                ..out
            },
        ] {
            assert!(compile_to(&[Constant(0, 0)], bad, 64).is_none());
        }
    }

    #[test]
    fn mux_planes() {
        let jit = code(
            &[
                Read(0, 8, 0),
                Save,
                Read(16, 8, 0),
                Save,
                Read(32, 8, 0),
                Select,
            ],
            8,
        );
        for i in 0..64u64 {
            let [d, m, x, k, y, h] = [0, 1, 2, 3, 4, 5].map(|j| (i >> j) & 1u64);
            let mut expected = eval_mux(&value(d, m), &value(x, k), &value(y, h), 1, 64);
            if m != 0 {
                expected.payload |= &expected.mask;
            }
            assert_eq!(run(&jit, [d, m, x, k, y, h, 0, 0], 8), expected);
        }
    }
}
