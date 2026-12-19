//! Emit expressions that cannot produce X or Z on a small register stack.
//! The general emitter owns operations such as out-of-range bit selects
//! that can introduce unknowns even when both operands are known.
use super::{GATE_REGS, Operation, load_size};
use iced_x86::{IcedError, code_asm::*};

// Same order as GATE_REGS. Keep r10 for masks and comparisons, r11 for
// the schedule's pending word, and rdi for the state image.
const REGS: [AsmRegister64; 6] = [rax, rcx, rdx, rsi, r8, r9];

// valid() has already checked stack balance, widths and every access.
// Decide before emitting anything, including the first load.
fn fits(ops: &[Operation]) -> bool {
    use Operation::*;
    let mut depth = 0;
    for &op in ops {
        match op {
            Read(_, 0, _) | Constant(_, 0) | Truncate(_) | Shift(_) | Invert | Not | Sign(_) => {}
            Save if depth + 1 < REGS.len() => depth += 1,
            And | Or | Xor | Add | Sub | Mul | Concat(_) | Compare { .. } | Wildcard { .. } => {
                depth -= 1
            }
            Select => depth -= 2,
            _ => return false,
        }
    }
    debug_assert_eq!(depth, 0);
    true
}

fn truncate(a: &mut CodeAssembler, depth: usize, width: u8) -> Result<(), IcedError> {
    let mask = u64::MAX >> (64 - width);
    let low = GATE_REGS[depth];
    match width {
        1..=31 => a.and(low, mask as u32)?,
        32 => a.mov(low, low)?,
        33..=63 => {
            a.mov(r10, mask)?;
            a.and(REGS[depth], r10)?;
        }
        _ => {}
    }
    Ok(())
}

/// On success leave the truncated value in rax. No mask register is live.
pub(super) fn emit(a: &mut CodeAssembler, ops: &[Operation], width: u8) -> Result<bool, IcedError> {
    use Operation::*;
    if !fits(ops) {
        return Ok(false);
    }
    let mut depth = 0;
    for (i, &op) in ops.iter().enumerate() {
        let reg = REGS[depth];
        let low = GATE_REGS[depth];
        match op {
            Constant(0, _) => a.xor(low, low)?,
            Constant(n, _) if u32::try_from(n).is_ok() => a.mov(low, n as u32)?,
            Constant(n, _) => a.mov(reg, n)?,
            Read(at, _, shift) => {
                let address = rdi + at;
                match load_size(ops.get(i + 1), shift).expect("validated load") {
                    1 => a.movzx(low, byte_ptr(address))?,
                    2 => a.movzx(low, word_ptr(address))?,
                    4 => a.mov(low, dword_ptr(address))?,
                    _ => a.mov(reg, qword_ptr(address))?,
                }
                if shift != 0 {
                    a.shr(reg, u32::from(shift))?;
                }
            }
            Save => depth += 1,
            Shift(n) => a.shr(reg, u32::from(n))?,
            Truncate(w) => {
                // An exact-width load already zeroed the upper bits.
                if !(matches!(w, 8 | 16 | 32 | 64) && matches!(ops[i - 1], Read(_, 0, 0))) {
                    truncate(a, depth, w)?;
                }
            }
            Sign(1) => a.neg(reg)?,
            Sign(n) => {
                let shift = 64 - u32::from(n);
                a.shl(reg, shift)?;
                a.sar(reg, shift)?;
            }
            Invert => a.not(reg)?,
            Not => a.xor(low, 1u32)?,
            Select => {
                depth -= 2;
                let out = REGS[depth];
                a.test(out, out)?;
                a.mov(out, reg)?;
                a.cmovne(out, REGS[depth + 1])?;
            }
            _ => {
                depth -= 1;
                let lhs = REGS[depth];
                match op {
                    And => a.and(lhs, reg)?,
                    Or => a.or(lhs, reg)?,
                    Xor => a.xor(lhs, reg)?,
                    Add => a.add(lhs, reg)?,
                    Sub => a.sub(lhs, reg)?,
                    Mul => a.imul_2(lhs, reg)?,
                    Concat(bits) => {
                        a.shl(lhs, u32::from(bits))?;
                        a.or(lhs, reg)?;
                    }
                    Compare { not, .. } | Wildcard { not } => {
                        a.cmp(lhs, reg)?;
                        if not {
                            a.setne(r10b)?;
                        } else {
                            a.sete(r10b)?;
                        }
                        a.movzx(GATE_REGS[depth], r10b)?;
                    }
                    _ => unreachable!("checked by fits"),
                }
            }
        }
    }
    if !matches!(ops.last(), Some(Truncate(w)) if *w <= width) {
        truncate(a, 0, width)?;
    }
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::super::{
        Counter, JitCode, Operation::*, Output, compile_to, emit_truncated, encode, valid,
    };
    use super::*;

    // Compare the complete image against the general two-plane emitter,
    // including padding, neighbouring bytes and all observation counters.
    fn compare(ops: &[Operation], width: u8, counters: bool) {
        let size = 64;
        let counter = |offset| {
            counters.then_some(Counter {
                offset,
                four_state: false,
            })
        };
        let output = Output {
            offset: 51,
            width,
            four_state: false,
            changes: counter(24),
            rises: counter(28).filter(|_| width == 1),
            falls: counter(32).filter(|_| width == 1),
        };
        assert!(valid(ops, size) && fits(ops) && output.within(size));
        let fast = compile_to(ops, output, size).unwrap();
        let mut a = encode::assembler().unwrap();
        emit_truncated(&mut a, ops, width).unwrap();
        output.store(&mut a).unwrap();
        a.xor(eax, eax).unwrap();
        a.ret().unwrap();
        let code = encode::local(&a, &mut []).unwrap();
        let general = JitCode::new_named_profiled(&code, "general", false).unwrap();
        for input in [0, 1, u64::MAX, 1 << 63, 0x87ab_89ef_abcd_ef01] {
            let mut reference = [0xabab_abab_abab_ababu64; 8];
            reference[0] = input;
            reference[1] = input.rotate_right(17);
            let mut actual = reference;
            // SAFETY: The validated operands and output fit in each
            // exclusively owned 64-byte image. Both remain live here.
            unsafe {
                assert_eq!((general.fn_ptr)(reference.as_mut_ptr().cast()), 0);
                assert_eq!((fast.fn_ptr)(actual.as_mut_ptr().cast()), 0);
            }
            assert_eq!(actual, reference, "width {width}, input {input:#x}");
        }
    }

    #[test]
    fn register_stack_matches_the_general_emitter_on_known_words() {
        for width in 1..=64 {
            let shift = (64 - width).min(7);
            compare(
                &[Read(0, 0, shift), Truncate(width), Sign(width), Invert],
                width,
                false,
            );
            compare(&[Read(0, 0, 0), Truncate(width)], width, true);
        }
        let read = Read(0, 0, 0);
        for op in [
            And,
            Or,
            Xor,
            Add,
            Sub,
            Mul,
            Concat(7),
            Compare {
                not: true,
                case: false,
            },
            Compare {
                not: false,
                case: true,
            },
            Wildcard { not: false },
        ] {
            compare(&[read, Save, Read(8, 0, 0), op], 64, false);
        }
        compare(&[read, Truncate(1), Not], 1, true);
        compare(
            &[
                read,
                Shift(63),
                Save,
                Constant(u64::MAX, 0),
                Save,
                Constant(0, 0),
                Select,
            ],
            61,
            false,
        );
        compare(
            &[
                read,
                Save,
                read,
                Save,
                read,
                Save,
                read,
                Save,
                read,
                Save,
                Constant(7, 0),
                Truncate(42),
                Sub,
                Or,
                Xor,
                Add,
                Mul,
            ],
            64,
            false,
        );
    }

    #[test]
    fn registers_exclude_masks_unknown_results_and_overflowing_stacks() {
        let read = Read(0, 0, 0);
        let mut deep = [read, Save].repeat(REGS.len());
        deep.push(read);
        deep.extend([Add; REGS.len()]);
        for ops in [
            vec![Read(0, 8, 0)],
            vec![Constant(1, 1)],
            vec![read, Save, Constant(65, 0), BitSelect(64)],
            deep,
        ] {
            assert!(valid(&ops, 64));
            let mut a = encode::assembler().unwrap();
            assert!(!emit(&mut a, &ops, 64).unwrap());
            assert!(a.instructions().is_empty());
        }
    }
}
