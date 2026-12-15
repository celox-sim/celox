//! Bounded procedural steps over the scalar driver's four-state image.
//!
//! Each expression finishes with a balanced stack. Branches can only
//! land between steps and must advance, so a single call never needs
//! to poll the loop budget or save temporary registers across a wait.
use super::{JitCode, Operation, Output, emit, encode, valid};
use iced_x86::code_asm::*;

pub enum Step {
    Write(Vec<Operation>, Output),
    /// Write one lane of a larger four-state value. Each destination
    /// receives exactly ceil(width / 8) bytes, including zero padding.
    WritePlanes {
        ops: Vec<Operation>,
        data: usize,
        mask: usize,
        width: u8,
    },
    /// Jump unless the expression contains at least one known one.
    Unless(Vec<Operation>, usize),
    Jump(usize),
}

// Limit work on the simulation thread, independently of the image budget.
// Each expression has its own (smaller) limit on operands and stack use.
const MAX_OPERATIONS: usize = 65536;

fn checked(steps: &[Step], first_write: usize, size: usize) -> bool {
    if steps.is_empty()
        || steps.len() > MAX_OPERATIONS
        || first_write > size
        || size > i32::MAX as usize
    {
        return false;
    }
    let mut remaining = MAX_OPERATIONS - steps.len();
    for (i, step) in steps.iter().enumerate() {
        let forward = |target: usize| i < target && target <= steps.len();
        let ops = match step {
            Step::Write(ops, to) => {
                if !to.within(size)
                    || to.offset < first_write
                    || [to.changes, to.rises, to.falls]
                        .into_iter()
                        .flatten()
                        .any(|c| c.offset < first_write)
                {
                    return false;
                }
                ops
            }
            Step::WritePlanes {
                ops,
                data,
                mask,
                width,
            } => {
                let bytes = usize::from(width.div_ceil(8));
                if !(1..=64).contains(width)
                    || *data < first_write
                    || data.checked_add(bytes).is_none_or(|end| end > *mask)
                    || mask.checked_add(bytes).is_none_or(|end| end > size)
                {
                    return false;
                }
                ops
            }
            Step::Unless(ops, target) if forward(*target) => ops,
            Step::Jump(target) if forward(*target) => continue,
            _ => return false,
        };
        if ops.len() > remaining || !valid(ops, size) {
            return false;
        }
        remaining -= ops.len();
    }
    true
}

/// Compile a block that can read `size` bytes, with a read-only prefix
/// ending at `first_write`. No branch leaves the mapping. The state image
/// must be exclusively owned and at least `size` bytes at each invocation.
pub fn compile(steps: &[Step], first_write: usize, size: usize) -> Option<JitCode> {
    if !checked(steps, first_write, size) {
        return None;
    }
    let bytes = build(steps).ok()?;
    JitCode::new_named_profiled(&bytes, "celox_scalar_block", false).ok()
}

fn build(steps: &[Step]) -> Result<Vec<u8>, encode::Error> {
    let mut a = encode::assembler()?;
    let mut labels = (0..=steps.len())
        .map(|_| a.create_label())
        .collect::<Vec<_>>();
    for (i, step) in steps.iter().enumerate() {
        a.set_label(&mut labels[i])?;
        match step {
            Step::Write(ops, to) => super::emit_assignment(&mut a, ops, *to)?,
            Step::WritePlanes {
                ops,
                data,
                mask,
                width,
            } => {
                super::emit_truncated(&mut a, ops, *width)?;
                let bytes = width.div_ceil(8);
                super::output::store_bytes(&mut a, *data as i32, bytes)?;
                a.mov(rax, rdx)?;
                super::output::store_bytes(&mut a, *mask as i32, bytes)?;
            }
            Step::Unless(ops, to) => {
                match ops.as_slice() {
                    // These two-state tests need no value or unknown
                    // registers. The validated load covers the selected byte.
                    [Operation::Read(offset, 0, bit), Operation::Truncate(1)] => {
                        a.test(
                            byte_ptr(rdi + (*offset + i32::from(*bit / 8))),
                            1u32 << (*bit % 8),
                        )?;
                    }
                    [Operation::Read(offset, 0, 0)] => a.cmp(qword_ptr(rdi + *offset), 0i32)?,
                    _ => {
                        emit(&mut a, ops)?;
                        a.not(rdx)?;
                        a.test(rax, rdx)?;
                    }
                }
                a.jz(labels[*to])?;
            }
            Step::Jump(to) => a.jmp(labels[*to])?,
        }
    }
    a.set_label(&mut labels[steps.len()])?;
    a.xor(eax, eax)?;
    a.ret()?;
    encode::local(&a, &mut [])
}

#[cfg(test)]
mod tests {
    use super::super::{Counter, Operation::*};
    use super::*;

    fn word(offset: usize) -> Output {
        Output {
            offset,
            width: 2,
            four_state: true,
            changes: None,
            rises: None,
            falls: None,
        }
    }

    #[test]
    fn conditional_uses_all_known_bits_and_preserves_blocking_order() {
        let steps = [
            Step::Unless(vec![Read(0, 1, 0), Truncate(2)], 3),
            Step::Write(vec![Constant(0xfe, 0xfd)], word(4)),
            Step::Jump(4),
            Step::Write(vec![Constant(0, 3)], word(4)),
            Step::Write(vec![Read(4, 1, 0), Truncate(2)], word(6)),
        ];
        let code = compile(&steps, 4, 8).unwrap();
        for data in 0..4 {
            for mask in 0..4 {
                let mut state = [data, mask, 19, 20, 0xee, 0xee, 0xee, 0xee];
                // SAFETY: The entry was compiled for this eight-byte image.
                assert_eq!(unsafe { code.call(&mut state) }, 0);
                let expected = if data & !mask != 0 { [2, 1] } else { [0, 3] };
                assert_eq!(&state[..4], &[data, mask, 19, 20]);
                assert_eq!(state[4..6], expected);
                assert_eq!(state[6..8], expected);
            }
        }
    }

    #[test]
    fn two_state_guards_select_a_word_and_an_individual_bit() {
        for bit in [0, 7, 8, 31, 63] {
            let steps = [
                Step::Unless(vec![Read(1, 0, 0)], 4),
                Step::Write(vec![Constant(1, 0)], word(9)),
                Step::Unless(vec![Read(1, 0, bit), Truncate(1)], 4),
                Step::Write(vec![Constant(2, 0)], word(9)),
            ];
            let code = compile(&steps, 9, 11).unwrap();
            for bits in [0, 1u64 << bit, !(1u64 << bit), u64::MAX] {
                let mut state = [0; 11];
                state[1..9].copy_from_slice(&bits.to_le_bytes());
                // SAFETY: The entry was compiled for this eleven-byte image.
                assert_eq!(unsafe { code.call(&mut state) }, 0);
                let expected = u8::from(bits != 0) + ((bits >> bit) & 1) as u8;
                assert_eq!(state[9..], [expected, 0]);
            }
        }
    }

    #[test]
    fn split_planes_preserve_neighbors_at_every_width() {
        let data = 0xfedc_ba98_7654_3210u64;
        let mask = 0xa5c8_6582_4776_2391u64;
        let write = |data_at, mask_at, width| Step::WritePlanes {
            ops: vec![Constant(data, mask)],
            data: data_at,
            mask: mask_at,
            width,
        };
        for width in 1..=64u8 {
            let code = compile(&[write(3, 17, width)], 3, 25).unwrap();
            let mut image = [0x5a; 25];
            let mut expected = image;
            let valid = u64::MAX >> (64 - width);
            let bytes = usize::from(width.div_ceil(8));
            expected[3..3 + bytes].copy_from_slice(&(data & valid).to_le_bytes()[..bytes]);
            expected[17..17 + bytes].copy_from_slice(&(mask & valid).to_le_bytes()[..bytes]);
            // SAFETY: This is the full, exclusively owned image.
            assert_eq!(unsafe { code.call(&mut image) }, 0);
            assert_eq!(image, expected, "width {width}");
        }
        for step in [
            write(3, 17, 0),
            write(3, 17, 65),
            write(2, 17, 8),
            write(3, 10, 64),
            write(3, 18, 64),
            write(usize::MAX, 17, 8),
            write(3, usize::MAX, 8),
        ] {
            assert!(compile(&[Step::Jump(2), step], 3, 25).is_none());
        }
    }

    #[test]
    fn reject_unsafe_steps_even_behind_an_unconditional_jump() {
        let counted = Output {
            changes: Some(Counter {
                offset: 0,
                four_state: false,
            }),
            ..word(4)
        };
        for step in [
            Step::Write(vec![Constant(1, 0)], word(3)),
            Step::Write(vec![Constant(1, 0)], word(7)),
            Step::Write(vec![Constant(1, 0)], counted),
            Step::Write(vec![Read(3, 1, 0)], word(4)),
            Step::Unless(vec![Constant(0, 0), Save], 2),
            Step::Unless(vec![Constant(1, 0)], 1),
            Step::Jump(0),
            Step::Jump(3),
        ] {
            assert!(compile(&[Step::Jump(2), step], 4, 8).is_none());
        }
        assert!(compile(&[Step::Jump(1)], 4, 8).is_some());
    }
}
