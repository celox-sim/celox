//! Allocation-free evaluation of small four-state assignment trees.
//! Both words are truncated at every node. Reads of slices can start
//! inside a wider object, provided the entire slice fits a single lane.
use super::*;

mod bound;
pub(super) use bound::{Assignments, ValueRange};

type Word = (u64, u64);
const ZERO: Word = (0, 0);
const ONE: Word = (1, 0);
const X: Word = (1, 1);

fn truth((bits, mask): Word) -> Word {
    if bits & !mask != 0 {
        ONE
    } else if mask != 0 {
        X
    } else {
        ZERO
    }
}

fn unary(
    op: UnaryOp,
    (bits, mask): Word,
    input: usize,
    width: usize,
    signed: bool,
) -> Option<Word> {
    let all = narrow_mask(width);
    Some(match op {
        UnaryOp::BitNot if width == input => ((!bits | mask) & all, mask),
        UnaryOp::LogicNot if width == 1 => match truth((bits, mask)) {
            ZERO => ONE,
            ONE => ZERO,
            _ => X,
        },
        UnaryOp::ToTwoState if width == input => (bits & !mask, 0),
        UnaryOp::Ident => {
            // Direct casts take the extension rule from the result.
            // Extending the two planes independently preserves Z.
            let resize = |word: u64| {
                if signed && width > input && word >> (input - 1) != 0 {
                    word | (all ^ narrow_mask(input))
                } else {
                    word & all
                }
            };
            (resize(bits), resize(mask))
        }
        UnaryOp::And if width == 1 => {
            if bits | mask != narrow_mask(input) {
                ZERO
            } else if mask != 0 {
                X
            } else {
                ONE
            }
        }
        UnaryOp::Or if width == 1 => truth((bits, mask)),
        UnaryOp::Xor if width == 1 => {
            if mask != 0 {
                X
            } else {
                (u64::from(bits.count_ones() & 1), 0)
            }
        }
        _ => return None,
    })
}

#[inline]
fn bitwise_and((a, am): Word, (b, bm): Word) -> Word {
    let possible = (a | am) & (b | bm);
    (possible, possible & (am | bm))
}

#[inline]
fn bitwise_or((a, am): Word, (b, bm): Word) -> Word {
    let ones = (a & !am) | (b & !bm);
    (ones | am | bm, !ones & (am | bm))
}

// Only equal-width inputs reach this helper. Mixed widths require
// operand-specific promotion before interpreting their mask bits.
fn binary(op: BinaryOp, (a, am): Word, (b, bm): Word, input: usize, width: usize) -> Option<Word> {
    let unknown = am | bm;
    Some(match op {
        BinaryOp::And if width == input => bitwise_and((a, am), (b, bm)),
        BinaryOp::Or if width == input => bitwise_or((a, am), (b, bm)),
        BinaryOp::Xor if width == input => ((a ^ b) | unknown, unknown),
        BinaryOp::Shl | BinaryOp::Shr if width == input => {
            // The count has its own width. Test the entire count before
            // shifting, and preserve Z in both directions on retained bits.
            let all = narrow_mask(width);
            if bm != 0 {
                (all, all)
            } else if b >= width as u64 {
                ZERO
            } else if op == BinaryOp::Shl {
                ((a << b) & all, (am << b) & all)
            } else {
                (a >> b, am >> b)
            }
        }
        BinaryOp::Add | BinaryOp::Sub | BinaryOp::Mul if width == input => {
            let all = narrow_mask(width);
            if unknown != 0 {
                (all, all)
            } else {
                let bits = match op {
                    BinaryOp::Add => a.wrapping_add(b),
                    BinaryOp::Sub => a.wrapping_sub(b),
                    _ => a.wrapping_mul(b),
                };
                (bits & all, 0)
            }
        }
        BinaryOp::EqCase | BinaryOp::NeCase if width == 1 => (
            u64::from(((a, am) == (b, bm)) == (op == BinaryOp::EqCase)),
            0,
        ),
        BinaryOp::Eq | BinaryOp::Ne | BinaryOp::EqWildcard | BinaryOp::NeWildcard if width == 1 => {
            let wildcard = matches!(op, BinaryOp::EqWildcard | BinaryOp::NeWildcard);
            let equal = matches!(op, BinaryOp::Eq | BinaryOp::EqWildcard);
            // A disagreement at a known position dominates an X elsewhere.
            // A wildcard on the right removes that position entirely.
            let unresolved = if wildcard { am & !bm } else { unknown };
            if (a ^ b) & !unknown != 0 {
                (u64::from(!equal), 0)
            } else if unresolved != 0 {
                X
            } else {
                (u64::from(equal), 0)
            }
        }
        _ => return None,
    })
}

// An ambiguous integral conditional turns even shared Z bits into X.
fn merged_arms((a, am): Word, (b, bm): Word) -> Word {
    let mask = (a ^ b) | am | bm;
    (a | mask, mask)
}

impl Eval<'_> {
    // A condition is true if it contains any known one, even if another
    // bit is X or Z. A wholly unknown condition takes the false arm.
    pub(super) fn scalar_test(&self, e: &Expr) -> Option<bool> {
        Some(truth(self.scalar(e)?) == ONE)
    }

    // Never execute a call or consume a saved index while probing a
    // tree. The ordinary direct evaluator can still execute it once.
    pub(super) fn scalar(&self, e: &Expr) -> Option<Word> {
        let width = e.width;
        if !(1..=64).contains(&width) {
            return None;
        }
        let all = narrow_mask(width);
        Some(match &e.op {
            Op::Read(i) if self.signals[*i].width == width => self.lane_bits(*i, 0, width)?,
            Op::Const(bits, mask) => (bits.to_u64()? & all, mask.to_u64()? & all),
            Op::Select(base, bit) if bit.checked_add(width)? <= base.width => {
                if let Op::Read(i) = base.op
                    && self.signals[i].width == base.width
                {
                    return self.lane_bits(i, *bit, width);
                }
                let (bits, mask) = self.scalar(base)?;
                (bits >> bit & all, mask >> bit & all)
            }
            Op::Slice(base, pos)
                if let Op::Read(i) = base.op
                    && base.width == self.signals[i].width =>
            {
                let bit = self.position_word(pos)?;
                if pos.signed && bit >> (pos.width - 1) != 0 {
                    return None;
                }
                self.lane_bits(i, usize::try_from(bit).ok()?, width)?
            }
            Op::Unary(op, a) => unary(*op, self.scalar(a)?, a.width, width, e.signed)?,
            Op::Binary(op @ (BinaryOp::LogicAnd | BinaryOp::LogicOr), a, b)
                if width == 1 && a.width == 1 && b.width == 1 =>
            {
                let stop = if *op == BinaryOp::LogicOr { ONE } else { ZERO };
                let left = truth(self.scalar(a)?);
                if left == stop {
                    return Some(stop);
                }
                let right = truth(self.scalar(b)?);
                if right == stop {
                    stop
                } else if left == X {
                    X
                } else {
                    right
                }
            }
            Op::Binary(op, a, b)
                if a.width == b.width || matches!(op, BinaryOp::Shl | BinaryOp::Shr) =>
            {
                binary(*op, self.scalar(a)?, self.scalar(b)?, a.width, width)?
            }
            Op::Mux(test, yes, no) if yes.width == width && no.width == width => {
                match truth(self.scalar(test)?) {
                    ONE => self.scalar(yes)?,
                    ZERO => self.scalar(no)?,
                    _ => merged_arms(self.scalar(yes)?, self.scalar(no)?),
                }
            }
            Op::Concat(parts) => {
                let mut bits = 0u64;
                let mut mask = 0u64;
                let mut total = 0;
                for part in parts {
                    let (value, unknown) = self.scalar(part)?;
                    total += part.width;
                    if total > width {
                        return None;
                    }
                    bits = bits.wrapping_shl(part.width as u32) | value;
                    mask = mask.wrapping_shl(part.width as u32) | unknown;
                }
                if total != width {
                    return None;
                }
                (bits, mask)
            }
            Op::ElementOffset(a, ..) | Op::Window(a, ..) if a.width == width => self.scalar(a)?,
            _ => return None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::interpreter::{alu_binary, alu_unary};

    fn value((bits, mask): Word) -> SIRValue {
        SIRValue::new_four_state(bits, mask)
    }

    #[test]
    fn direct_scalar_matches_arbitrary_width_arithmetic() {
        // All patterns of three four-state bits, including Z, then the
        // same patterns repeated across the sign bit of a full word.
        for width in [3, 64] {
            let pattern = |n: u64| {
                let spread = |v: u64| {
                    if width == 3 {
                        v
                    } else {
                        v.wrapping_mul(u64::MAX / 7 + 1)
                    }
                };
                (spread(n & 7), spread(n >> 3))
            };
            for lhs in (0..64).map(pattern) {
                assert_eq!(
                    truth(lhs) == ONE,
                    crate::interpreter::logic_truth(&value(lhs), width),
                    "guard {lhs:?} at width {width}"
                );
                for op in [
                    UnaryOp::LogicNot,
                    UnaryOp::And,
                    UnaryOp::Or,
                    UnaryOp::Xor,
                    UnaryOp::BitNot,
                    UnaryOp::ToTwoState,
                ] {
                    let out = if matches!(op, UnaryOp::BitNot | UnaryOp::ToTwoState) {
                        width
                    } else {
                        1
                    };
                    let actual = unary(op, lhs, width, out, false).unwrap();
                    let expected = alu_unary(&op, &value(lhs), width, false, out).unwrap();
                    assert_eq!(value(actual), expected, "{op:?} {lhs:?}");
                }
                for rhs in (0..64).map(pattern) {
                    for op in [
                        BinaryOp::Add,
                        BinaryOp::Sub,
                        BinaryOp::Mul,
                        BinaryOp::Shl,
                        BinaryOp::Shr,
                        BinaryOp::And,
                        BinaryOp::Or,
                        BinaryOp::Xor,
                        BinaryOp::Eq,
                        BinaryOp::Ne,
                        BinaryOp::EqCase,
                        BinaryOp::NeCase,
                        BinaryOp::EqWildcard,
                        BinaryOp::NeWildcard,
                    ] {
                        let out = if matches!(
                            op,
                            BinaryOp::And
                                | BinaryOp::Or
                                | BinaryOp::Xor
                                | BinaryOp::Add
                                | BinaryOp::Sub
                                | BinaryOp::Mul
                                | BinaryOp::Shl
                                | BinaryOp::Shr
                        ) {
                            width
                        } else {
                            1
                        };
                        let actual = binary(op, lhs, rhs, width, out).unwrap();
                        let expected = alu_binary(
                            &op,
                            &value(lhs),
                            &value(rhs),
                            width,
                            width,
                            out,
                            false,
                            true,
                        )
                        .unwrap();
                        assert_eq!(value(actual), expected, "{lhs:?} {op:?} {rhs:?}");
                    }
                }
            }
        }
    }
}
