//! Bounded procedural steps over the scalar driver's four-state image.
//!
//! Each expression finishes with a balanced stack. Branches can only
//! land between steps and must advance, so a single call never needs
//! to poll the loop budget or save temporary registers across a wait.
use super::{JitCode, Operation, Output, emit, encode, valid};
use iced_x86::code_asm::*;

mod indexed;
pub use indexed::{Direction, Transfer};

pub enum Step {
    /// The position expression returns a bit offset and its unknown mask.
    Indexed(Vec<Operation>, Transfer),
    Write(Vec<Operation>, Output),
    /// Write one lane of a larger four-state value. Each destination
    /// receives exactly ceil(width / 8) bytes, including zero padding.
    WritePlanes {
        ops: Vec<Operation>,
        data: usize,
        mask: usize,
        width: u8,
    },
    /// Publish a whole four-state value, counting a change only once
    /// even when several words in both planes differ.
    Publish {
        sample: usize,
        target: usize,
        words_per_plane: usize,
        changes: Option<super::Counter>,
    },
    /// Jump unless the expression contains at least one known one.
    Unless(Vec<Operation>, usize),
    Jump(usize),
}

// Limit work on the simulation thread, independently of the image budget.
// Each expression has its own (smaller) limit on operands and stack use.
const MAX_OPERATIONS: usize = 65536;

fn checked(steps: &[Step], first_write: usize, image_size: usize) -> bool {
    // Only indexed transfers can materialize full-width state addresses.
    // Check every fixed operand against the directly addressable prefix.
    let size = image_size.min(i32::MAX as usize);
    if steps.is_empty()
        || steps.len() > MAX_OPERATIONS
        || first_write > image_size
        || image_size > isize::MAX as usize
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
            Step::Indexed(ops, transfer) => {
                let Some(cost) = transfer.checked(first_write, image_size) else {
                    return false;
                };
                if cost > remaining {
                    return false;
                }
                remaining -= cost;
                ops
            }
            Step::Publish {
                sample,
                target,
                words_per_plane,
                changes,
            } => {
                if !(1..=64).contains(words_per_plane)
                    || *target < first_write
                    || *target > size
                    || *sample > size
                {
                    return false;
                }
                let bytes = 16 * words_per_plane;
                let overlaps = |a: usize, b: usize| a < b + bytes && b < a + bytes;
                if *sample + bytes > size
                    || *target + bytes > size
                    || overlaps(*sample, *target)
                    || bytes > remaining
                {
                    return false;
                }
                if let Some(c) = changes {
                    if c.offset < first_write || c.offset > size {
                        return false;
                    }
                    let end = c.offset + if c.four_state { 8 } else { 4 };
                    if end > size
                        || [*sample, *target]
                            .iter()
                            .any(|&base| base < end && c.offset < base + bytes)
                    {
                        return false;
                    }
                }
                remaining -= bytes;
                continue;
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

// Follow only the inactive successors of 32 adjacent mask tests.
// If this half of the mask is zero there are no intervening stores.
// After any active test the individual guards still reread live state.
// Validation of the final bit (31 or 63) covers the entire dword load.
fn inactive_half(steps: &[Step], mut i: usize, offset: i32, bit: u8) -> Option<usize> {
    if !matches!(bit, 0 | 32) {
        return None;
    }
    for expected in bit..bit + 32 {
        let Step::Unless(ops, to) = steps.get(i)? else {
            return None;
        };
        if !matches!(ops.as_slice(),
            [Operation::Read(at, 0, b), Operation::Truncate(1)] if *at == offset && *b == expected
        ) {
            return None;
        }
        i = *to;
    }
    Some(i)
}

fn build(steps: &[Step]) -> Result<Vec<u8>, encode::Error> {
    let mut a = encode::assembler()?;
    // A branch can land on a test without running the preceding store.
    let mut targeted = vec![false; steps.len() + 1];
    for step in steps {
        if let Step::Unless(_, target) | Step::Jump(target) = step {
            targeted[*target] = true;
        }
    }
    let mut labels = (0..=steps.len())
        .map(|_| a.create_label())
        .collect::<Vec<_>>();
    // A clock edge often enables just a few of its groups. Keep the
    // single-bit tests together and move their bodies after the return.
    // The labels still name original step indices, including targets
    // inside a body. Only the fallthrough at a moved boundary changes.
    let mut bodies = std::collections::VecDeque::new();
    let mut main = true;
    let mut range = 0..steps.len();
    loop {
        let Some(i) = range.next() else {
            if main {
                a.set_label(&mut labels[steps.len()])?;
                a.xor(eax, eax)?;
                a.ret()?;
                main = false;
            } else if !matches!(steps[range.end - 1], Step::Jump(_)) {
                a.jmp(labels[range.end])?;
            }
            let Some(body) = bodies.pop_front() else {
                break;
            };
            range = body;
            continue;
        };
        a.set_label(&mut labels[i])?;
        match &steps[i] {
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
            Step::Indexed(ops, transfer) => {
                emit(&mut a, ops)?;
                transfer.emit(&mut a)?;
            }
            Step::Publish {
                sample,
                target,
                words_per_plane,
                changes,
            } => {
                if changes.is_some() {
                    a.xor(edx, edx)?;
                }
                for word in 0..2 * words_per_plane {
                    let src = rdi + (*sample + word * 8) as i32;
                    let dst = rdi + (*target + word * 8) as i32;
                    a.mov(rax, qword_ptr(src))?;
                    if changes.is_some() {
                        a.mov(rcx, qword_ptr(dst))?;
                        a.xor(rcx, rax)?;
                        a.or(rdx, rcx)?;
                    }
                    a.mov(qword_ptr(dst), rax)?;
                }
                if let Some(c) = changes {
                    a.test(rdx, rdx)?;
                    a.jz(labels[i + 1])?;
                    a.inc(dword_ptr(rdi + c.offset as i32))?;
                    if c.four_state {
                        a.mov(dword_ptr(rdi + c.offset as i32 + 4), 0i32)?;
                    }
                }
            }
            Step::Unless(ops, to) => {
                if let [Operation::Read(at, 1, 0), Operation::Truncate(1)] = ops.as_slice() {
                    // A single known one is 0x0001 in adjacent byte planes.
                    // A preceding scalar store leaves its zero-padded word
                    // in eax. Arbitrary input can have nonzero padding.
                    let forwarded = !targeted[i]
                        && i > 0
                        && matches!(
                            &steps[i - 1], Step::Write(_, out)
                            if out.four_state && out.width == 1 && out.offset == *at as usize
                        );
                    if !forwarded {
                        a.movzx(eax, word_ptr(rdi + *at))?;
                        a.and(eax, 0x101)?;
                    }
                    a.cmp(eax, 1)?;
                    a.jne(labels[*to])?;
                    continue;
                }
                match ops.as_slice() {
                    // These two-state tests need no value or unknown
                    // registers. The validated load covers the selected byte.
                    [Operation::Read(offset, 0, bit), Operation::Truncate(1)] => {
                        let at = rdi + (*offset + i32::from(*bit / 8));
                        if let Some(skip) = inactive_half(steps, i, *offset, *bit) {
                            a.cmp(dword_ptr(at), 0i32)?;
                            a.jz(labels[skip])?;
                        }
                        a.test(byte_ptr(at), 1u32 << (*bit % 8))?;
                        if main && range.start < *to {
                            a.jnz(labels[range.start])?;
                            bodies.push_back(range.start..*to);
                            range.start = *to;
                            continue;
                        }
                    }
                    [Operation::Read(offset, 0, 0)] => a.cmp(qword_ptr(rdi + *offset), 0i32)?,
                    _ if super::known::emit(&mut a, ops, 64)? => a.test(rax, rax)?,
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
    fn packed_guard_distinguishes_unknowns_and_respects_incoming_jumps() {
        let bit = |offset| Output {
            width: 1,
            ..word(offset)
        };
        let steps = [
            Step::Unless(vec![Read(0, 0, 0), Truncate(1)], 2),
            Step::Write(vec![Read(1, 1, 0), Truncate(1), Not], bit(3)),
            Step::Unless(vec![Read(3, 1, 0), Truncate(1)], 4),
            Step::Write(vec![Constant(1, 0)], bit(5)),
            Step::Write(vec![Read(1, 1, 0), Truncate(1)], bit(7)),
            Step::Unless(vec![Read(7, 1, 0), Truncate(1)], 7),
            Step::Write(vec![Constant(1, 0)], bit(9)),
        ];
        let code = compile(&steps, 3, 11).unwrap();
        for run in 0..=1 {
            for input in 0..4 {
                for old in 0..4 {
                    let data = input & 1;
                    let mask = input >> 1;
                    let mut image = [
                        run,
                        data | 0xfe,
                        mask | 0xfe,
                        (old & 1) | 0xfe,
                        (old >> 1) | 0xfe,
                        0,
                        0,
                        0,
                        0,
                        0,
                        0,
                    ];
                    // SAFETY: The exclusive array covers the complete validated block.
                    assert_eq!(unsafe { code.call(&mut image) }, 0);
                    let inverted = [(data ^ 1) | mask, mask];
                    if run == 1 {
                        assert_eq!(image[3..5], inverted);
                    }
                    let taken = if run == 1 { input == 0 } else { old == 1 };
                    assert_eq!(image[5..7], [u8::from(taken), 0]);
                    assert_eq!(image[7..9], [data, mask]);
                    assert_eq!(image[9..11], [u8::from(input == 1), 0]);
                }
            }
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
    fn sparse_guards_skip_only_complete_inactive_halves() {
        let mut steps = Vec::new();
        for bit in 0..64 {
            steps.push(Step::Unless(
                vec![Read(1, 0, bit), Truncate(1)],
                steps.len() + 2,
            ));
            steps.push(Step::Write(
                vec![Constant(1, 0)],
                word(9 + 2 * usize::from(bit)),
            ));
        }
        assert_eq!(inactive_half(&steps, 0, 1, 0), Some(64));
        assert_eq!(inactive_half(&steps, 64, 1, 32), Some(128));
        assert_eq!(inactive_half(&steps, 2, 1, 1), None);
        assert_eq!(inactive_half(&steps[..62], 0, 1, 0), None);
        let code = compile(&steps, 9, 137).unwrap();
        for bits in [
            0,
            1,
            1 << 31,
            1 << 32,
            1 << 63,
            0xaaaa_5555_0000_ffff,
            u64::MAX,
        ] {
            let mut state = [0; 137];
            state[1..9].copy_from_slice(&bits.to_le_bytes());
            // SAFETY: The complete image is owned by this call.
            assert_eq!(unsafe { code.call(&mut state) }, 0);
            for bit in 0..64 {
                assert_eq!(state[9 + bit * 2], ((bits >> bit) & 1) as u8);
                assert_eq!(state[10 + bit * 2], 0);
            }
        }
        // Validation permits a single low test on a one-byte input.
        // Do not widen a load unless the entire half was checked.
        let low = [Step::Unless(vec![Read(0, 0, 0), Truncate(1)], 1)];
        assert!(checked(&low, 1, 1));
        assert_eq!(inactive_half(&low, 0, 0, 0), None);
        let mut full = Vec::new();
        for bit in 0..32 {
            full.push(Step::Unless(
                vec![Read(0, 0, bit), Truncate(1)],
                full.len() + 1,
            ));
        }
        assert!(!checked(&full, 3, 3));
        assert!(checked(&full, 4, 4));

        // A missing test or a different mask breaks the proof.
        steps[20] = Step::Unless(vec![Read(2, 0, 10), Truncate(1)], 22);
        assert_eq!(inactive_half(&steps, 0, 1, 0), None);
        steps[20] = Step::Jump(22);
        assert_eq!(inactive_half(&steps, 0, 1, 0), None);
    }

    #[test]
    fn sparse_guards_preserve_nested_branches_and_cross_body_targets() {
        // The first body may jump into the second one, bypassing its
        // guard. The nested conditional in the last body can exit the block.
        let guard = |bit, to| Step::Unless(vec![Read(0, 0, bit), Truncate(1)], to);
        let set = |value, offset| Step::Write(vec![Constant(value, 0)], word(offset));
        let steps = [
            guard(0, 3),
            set(1, 8),
            Step::Jump(5),
            guard(1, 6),
            set(2, 8),
            set(2, 10),
            guard(2, 9),
            guard(3, 10),
            set(3, 12),
            set(1, 14),
        ];
        let code = compile(&steps, 8, 16).unwrap();
        for bits in 0u8..16 {
            let mut state = [0; 16];
            state[0] = bits;
            // SAFETY: This is the complete image validated at compilation.
            assert_eq!(unsafe { code.call(&mut state) }, 0);
            let first = if bits & 1 != 0 { 1 } else { bits & 2 };
            let second = if bits & 3 != 0 { 2 } else { 0 };
            let third = if bits & 12 == 12 { 3 } else { 0 };
            let last = u8::from(bits & 12 != 4);
            assert_eq!(
                &state[8..],
                &[first, 0, second, 0, third, 0, last, 0],
                "bits {bits}"
            );
        }
    }

    #[test]
    fn sparse_guards_recheck_masks_updated_by_prior_bodies() {
        // Each active body changes the word the next bit test observes.
        let steps = [
            Step::Unless(vec![Read(0, 0, 0), Truncate(1)], 2),
            Step::Write(vec![Constant(2, 0)], word(0)),
            Step::Unless(vec![Read(0, 0, 1), Truncate(1)], 4),
            Step::Write(vec![Constant(3, 0)], word(8)),
        ];
        let code = compile(&steps, 0, 10).unwrap();
        for bits in 0u8..4 {
            let mut state = [0; 10];
            state[0] = bits;
            // SAFETY: All reads and writes lie inside this exclusive image.
            assert_eq!(unsafe { code.call(&mut state) }, 0);
            assert_eq!(state[8], if bits != 0 { 3 } else { 0 });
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
    fn indexed_transfers_check_positions_and_copy_exact_planes() {
        for width in [1usize, 5, 8, 16, 19, 32, 64, 128, 163] {
            let bytes = width.div_ceil(8);
            let array = Transfer {
                direction: Direction::Load,
                data: 19,
                mask: 120,
                stride: bytes + 2,
                count: 4,
                width,
                slot: 220,
            };
            let compile_one = |direction| {
                compile(
                    &[Step::Indexed(
                        vec![Read(0, 8, 0)],
                        Transfer { direction, ..array },
                    )],
                    16,
                    262,
                )
                .unwrap()
            };
            let load = compile_one(Direction::Load);
            let store = compile_one(Direction::Store);
            let w = width as u64;
            for (index, unknown) in [
                (0, 0),
                (w, 0),
                (3 * w, 0),
                (4 * w, 0),
                (1, 0),
                (w, 1),
                (u64::MAX, 0),
            ] {
                let mut source = [0u8; 262];
                for (i, byte) in source.iter_mut().enumerate() {
                    *byte = (i as u8).wrapping_mul(73).wrapping_add(41);
                }
                source[..8].copy_from_slice(&index.to_le_bytes());
                source[8..16].copy_from_slice(&u64::to_le_bytes(unknown));
                let valid = index < 4 * w && index.is_multiple_of(w) && unknown == 0;
                for (code, reading) in [(&load, true), (&store, false)] {
                    let mut actual = source;
                    let mut expected = source;
                    for (plane, base) in [array.data, array.mask].into_iter().enumerate() {
                        for i in 0..bytes {
                            let slot = array.slot + bytes * plane + i;
                            if valid {
                                let row = base + (index / w) as usize * array.stride + i;
                                let (from, to) = if reading { (row, slot) } else { (slot, row) };
                                expected[to] =
                                    source[from] & (u8::MAX >> (8 * i + 8).saturating_sub(width));
                            } else if reading {
                                expected[slot] = u8::MAX >> (8 * i + 8).saturating_sub(width);
                            }
                        }
                    }
                    // SAFETY: Both entries were compiled against this complete image.
                    assert_eq!(unsafe { code.call(&mut actual) }, 0);
                    assert_eq!(actual, expected, "{width} {index} {unknown} {reading}");
                }
            }
        }
    }

    #[test]
    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    fn indexed_transfers_reach_both_planes_past_signed_and_unsigned_offsets() {
        // Only the touched pages need backing. Put the first plane across
        // the signed boundary and the sample above the 4 GiB boundary.
        let size = (1usize << 32) + 4096;
        let mut state = memmap2::MmapOptions::new()
            .len(size)
            .no_reserve_swap()
            .map_anon()
            .unwrap();
        let array = Transfer {
            direction: Direction::Load,
            data: (1usize << 31) - 2,
            mask: (1usize << 32) + 64,
            stride: 8,
            count: 2,
            width: 33,
            slot: size - 10,
        };
        let emit = |direction, size| {
            compile(
                &[Step::Indexed(
                    vec![Read(0, 8, 0)],
                    Transfer { direction, ..array },
                )],
                16,
                size,
            )
        };
        assert!(emit(Direction::Store, size - 1).is_none());
        let store = emit(Direction::Store, size).unwrap();
        let load = emit(Direction::Load, size).unwrap();
        for i in 0..2 {
            state[0] = 33 * i as u8;
            state[array.slot..].copy_from_slice(&[1, 2, 3, 4, 0xff, 5, 6, 7, 8, 0xfe]);
            assert_eq!(unsafe { store.call(&mut state) }, 0);
            let a = array.data + i * 8;
            let b = array.mask + i * 8;
            assert_eq!(&state[a..a + 6], &[1, 2, 3, 4, 1, 0]);
            assert_eq!(&state[b..b + 6], &[5, 6, 7, 8, 0, 0]);
            state[array.slot..].fill(0);
            assert_eq!(unsafe { load.call(&mut state) }, 0);
            assert_eq!(&state[array.slot..], &[1, 2, 3, 4, 1, 5, 6, 7, 8, 0]);
        }
        state[8] = 1;
        assert_eq!(unsafe { load.call(&mut state) }, 0);
        assert_eq!(
            &state[array.slot..],
            &[255, 255, 255, 255, 1, 255, 255, 255, 255, 1]
        );
        assert_eq!(unsafe { store.call(&mut state) }, 0);
        assert_eq!(state[array.data + 8], 1);
        assert_eq!(state[array.mask + 8], 5);
        // Other instructions still require encodable displacements.
        assert!(
            compile(
                &[Step::Write(vec![Constant(0, 0)], word(array.mask))],
                16,
                size
            )
            .is_none()
        );
        assert!(
            compile(
                &[Step::Write(vec![Read(i32::MAX - 1, 8, 0)], word(16))],
                16,
                size
            )
            .is_none()
        );
        assert!(compile(&[Step::Write(vec![Constant(0, 0)], word(16))], 16, size).is_some());
    }

    #[test]
    fn indexed_transfers_validate_the_last_row_and_protected_prefix() {
        let base = Transfer {
            direction: Direction::Load,
            data: 0,
            mask: 6,
            count: 3,
            stride: 2,
            width: 16,
            slot: 12,
        };
        let checked = |transfer| {
            compile(
                &[Step::Jump(2), Step::Indexed(vec![Constant(0, 0)], transfer)],
                12,
                16,
            )
        };
        assert!(checked(base).is_some());
        for bad in [
            Transfer {
                direction: Direction::Store,
                ..base
            },
            Transfer { count: 0, ..base },
            Transfer {
                count: usize::MAX,
                ..base
            },
            Transfer { width: 0, ..base },
            Transfer {
                width: 4097,
                ..base
            },
            Transfer { slot: 11, ..base },
            Transfer {
                slot: usize::MAX,
                ..base
            },
            Transfer {
                mask: usize::MAX,
                ..base
            },
            Transfer { mask: 5, ..base },
            Transfer { mask: 7, ..base },
            Transfer { stride: 1, ..base },
            Transfer {
                stride: usize::MAX,
                ..base
            },
        ] {
            assert!(checked(bad).is_none());
        }
    }

    #[test]
    fn whole_publication_counts_all_lanes_as_one_change() {
        let publish = |sample, target, words_per_plane, offset| Step::Publish {
            sample,
            target,
            words_per_plane,
            changes: Some(Counter {
                offset,
                four_state: true,
            }),
        };
        for step in [
            publish(0, 7, 2, 64),
            publish(1, 32, 2, 64),
            publish(0, 32, 0, 64),
            publish(0, 32, usize::MAX, 64),
            publish(0, 32, 2, 63),
            publish(0, 32, 2, 65),
            publish(0, 32, 2, 0),
            publish(usize::MAX, 32, 2, 64),
        ] {
            assert!(compile(&[step], 8, 72).is_none());
        }
        let code = compile(&[publish(0, 32, 2, 64)], 8, 72).unwrap();
        let mut image = [0u8; 72];
        for (k, expected) in [(0, 1u32), (1, 1), (2, 2), (3, 3)] {
            match k {
                0 => image[..32].fill(0x98),
                2 => image[31] ^= 1,
                3 => image[0] ^= 1,
                _ => {}
            }
            // SAFETY: the exclusive image matches the validated entry size.
            assert_eq!(unsafe { code.call(&mut image) }, 0);
            assert_eq!(image[..32], image[32..64]);
            assert_eq!(image[64..], u64::from(expected).to_le_bytes());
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
