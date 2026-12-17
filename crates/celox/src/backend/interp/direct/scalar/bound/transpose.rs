//! Bind a complete transpose of a rectangular bit array. Generated
//! interrupt selectors often give each output bit its own assignment.

use super::{BitOp, Step, memory_bytes};

#[derive(Clone, Copy)]
struct Rows {
    base: u32,
    plane: u32,
    stride: i64,
    count: usize,
}

impl Rows {
    // The binder accepts at most u16::MAX steps with u32 byte offsets.
    // Either unpacked dimension may be stored in descending order.
    fn byte(self, row: usize, column: usize) -> i64 {
        i64::from(self.base) + row as i64 * self.stride + (column / 8) as i64
    }

    fn extent(self, columns: usize) -> Option<std::ops::Range<i64>> {
        let size = (columns / 8) as i64;
        let a = i64::from(self.base);
        let b = self.byte(self.count - 1, 0);
        let plane = i64::from(self.plane);
        // Keep both planes and all rows disjoint. A zero plane denotes
        // a two-state access, which can require a mask conversion.
        if self.stride.abs() < size || (a - b).abs() + size > plane {
            return None;
        }
        Some(a.min(b)..a.max(b) + size + plane)
    }
}

pub(super) struct Transpose {
    input: Rows,
    output: Rows,
}

impl Transpose {
    pub(super) fn bind(steps: &[Step]) -> Option<Self> {
        let (pairs, []) = steps.as_chunks::<2>() else {
            return None;
        };
        let [
            [
                Step::Bit(src, sp, 0, BitOp::Read),
                Step::Store(dst, dp, 0, 1),
            ],
            [_, Step::Store(next, _, 0, 1)],
            ..,
        ] = *pairs
        else {
            return None;
        };
        // Rows of input bits go to successive output elements. The
        // second input row starts at bit one of the first output.
        let cols = pairs
            .iter()
            .position(|pair| matches!(pair[1], Step::Store(_, _, 1, 1)))?;
        if cols < 8 || !cols.is_multiple_of(8) || !pairs.len().is_multiple_of(cols * 8) {
            return None;
        }
        let rows = pairs.len() / cols;
        let Step::Bit(second, _, 0, BitOp::Read) = pairs[cols][0] else {
            return None;
        };
        let input = Rows {
            base: src,
            plane: sp,
            stride: i64::from(second) - i64::from(src),
            count: rows,
        };
        let output = Rows {
            base: dst,
            plane: dp,
            stride: i64::from(next) - i64::from(dst),
            count: cols,
        };
        let source = input.extent(cols)?;
        let target = output.extent(rows)?;
        if source.start < target.end && target.start < source.end {
            return None;
        }
        // Validate every read and store before changing their order.
        // This also proves all tile byte addresses are in the image.
        for (r, row) in pairs.chunks_exact(cols).enumerate() {
            for (c, pair) in row.iter().enumerate() {
                let [Step::Bit(a, p, x, BitOp::Read), Step::Store(b, q, y, 1)] = *pair else {
                    return None;
                };
                if p != sp
                    || q != dp
                    || usize::from(x) != c % 8
                    || usize::from(y) != r % 8
                    || i64::from(a) != input.byte(r, c)
                    || i64::from(b) != output.byte(c, r)
                {
                    return None;
                }
            }
        }
        Some(Self { input, output })
    }

    pub(super) fn run(&self, image: &mut [u64]) {
        let bytes = memory_bytes(image);
        let Self { input, output } = *self;
        for (src, dst) in [(0, 0), (input.plane, output.plane)] {
            for r in (0..input.count).step_by(8) {
                for c in (0..output.count).step_by(8) {
                    let tile = std::array::from_fn(|i| {
                        bytes[input.byte(r + i, c) as usize + src as usize]
                    });
                    for (i, byte) in transpose(tile).into_iter().enumerate() {
                        bytes[output.byte(c + i, r) as usize + dst as usize] = byte;
                    }
                }
            }
        }
    }
}

// Within the tile, bit 8*r + c moves to 8*c + r. Exchange the
// corresponding row and column index bits, one pair at a time.
fn transpose(tile: [u8; 8]) -> [u8; 8] {
    let mut bits = u64::from_le_bytes(tile);
    for (shift, mask) in [
        (7, 0x00aa_00aa_00aa_00aa),
        (14, 0x0000_cccc_0000_cccc),
        (28, 0x0000_0000_f0f0_f0f0),
    ] {
        let swap = (bits ^ (bits >> shift)) & mask;
        bits ^= swap ^ (swap << shift);
    }
    bits.to_le_bytes()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn steps(rows: usize, cols: usize, reverse_input: bool, reverse_output: bool) -> Vec<Step> {
        let mut steps = Vec::new();
        let input_stride = cols.div_ceil(8) + 1;
        let output_stride = rows.div_ceil(8) + 2;
        let sp = rows * input_stride;
        let dp = cols * output_stride;
        for r in 0..rows {
            for c in 0..cols {
                let i = if reverse_input { rows - 1 - r } else { r };
                let j = if reverse_output { cols - 1 - c } else { c };
                let a = 5 + i * input_stride + c / 8;
                let b = 7 + sp * 2 + j * output_stride + r / 8;
                steps.push(Step::Bit(a as u32, sp as u32, (c % 8) as u8, BitOp::Read));
                steps.push(Step::Store(b as u32, dp as u32, (r % 8) as u8, 1));
            }
        }
        steps
    }

    #[test]
    fn bound_transpose_matches_all_scalar_writes_including_padding() {
        for (rows, cols) in [(8, 8), (16, 24), (144, 32)] {
            for (a, b) in [(false, false), (true, false), (false, true), (true, true)] {
                let code = steps(rows, cols, a, b);
                let mut expected = std::array::from_fn::<_, 512, _>(|i| {
                    (i as u64 + 3).wrapping_mul(0x879b_c4f3_65ac_54a3)
                });
                let mut actual = expected;
                assert_eq!(
                    super::super::evaluate(&code, &mut expected, &mut [(0, 0)]),
                    None
                );
                Transpose::bind(&code).unwrap().run(&mut actual);
                assert_eq!(expected, actual);
            }
        }
    }

    #[test]
    fn bound_transpose_checks_every_bit_both_planes_and_aliases() {
        assert!(Transpose::bind(&steps(10, 16, false, false)).is_none());
        assert!(Transpose::bind(&steps(16, 12, false, false)).is_none());
        let code = steps(8, 8, false, false);
        assert!(Transpose::bind(&code[1..]).is_none());
        // A divergent read or store in the last row, even if all other
        // entries agree, must retain the scalar program.
        for op in [
            Step::Bit(19, 16, 7, BitOp::Not),
            Step::Bit(19, 17, 7, BitOp::Read),
            Step::Bit(20, 16, 7, BitOp::Read),
        ] {
            let mut bad = code.clone();
            bad[code.len() - 2] = op;
            assert!(Transpose::bind(&bad).is_none());
        }
        for i in 0..code.len() {
            let mut bad = code.clone();
            match &mut bad[i] {
                Step::Bit(_, _, bit, _) | Step::Store(_, _, bit, _) => *bit ^= 1,
                _ => unreachable!(),
            }
            assert!(Transpose::bind(&bad).is_none());
        }
        for (base, plane) in [(5, 24), (21, 24), (39, 0), (39, 20)] {
            let mut bad = code.clone();
            for step in &mut bad {
                if let Step::Store(dst, dp, _, _) = step {
                    *dst = *dst - 39 + base;
                    *dp = plane;
                }
            }
            assert!(Transpose::bind(&bad).is_none());
        }
    }
}
