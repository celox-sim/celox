//! Bounded procedural steps over the scalar driver's four-state image.
//!
//! Each expression finishes with a balanced stack. Branches can only
//! land between steps and must advance, so a single call never needs
//! to poll the loop budget or save temporary registers across a wait.
use super::{JitCode, Operation, Output, emit, encode, valid};
use iced_x86::code_asm::*;

pub enum Step {
    Write(Vec<Operation>, Output),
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
            Step::Write(ops, to) => {
                emit(&mut a, ops)?;
                if to.width < 64
                    && !matches!(ops.last(),Some(Operation::Truncate(w)) if *w<=to.width)
                {
                    emit(&mut a, &[Operation::Truncate(to.width)])?;
                }
                to.store(&mut a)?;
            }
            Step::Unless(ops, to) => {
                emit(&mut a, ops)?;
                a.not(rdx)?;
                a.test(rax, rdx)?;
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
