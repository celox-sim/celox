//! Exact ranks for two distinct words with a prescribed wrapping product.
use super::*;

pub(super) struct Product {
    x: String,
    y: String,
    width: u32,
    target: u64,
    projected: usize,
    pub(super) total: BigUint,
}

impl Product {
    // Called only on components with exactly two input words.
    pub(super) fn new(
        formula: &Term,
        projected: usize,
        selected: &HashSet<&str>,
        b: &mut Budget,
    ) -> Res<Option<Self>> {
        let Some((left, right)) = functional::equation(formula, b)? else {
            return Ok(None);
        };
        for (mul, constant) in [(left, right), (right, left)] {
            let (Op::Mul, Op::Word(target)) = (operation(mul)?, operation(constant)?) else {
                continue;
            };
            let [first, second] = mul.0.args.as_slice() else {
                unreachable!()
            };
            let (Op::Variable(mut x), Op::Variable(mut y)) =
                (operation(first)?, operation(second)?)
            else {
                continue;
            };
            if x == y {
                return Ok(None);
            }
            if !selected.contains(x.as_str()) {
                std::mem::swap(&mut x, &mut y);
            }
            let Sort::Bv(width) = mul.0.sort else {
                unreachable!()
            };
            let domain = 1u128 << width;
            let zeros = target.trailing_zeros().min(width);
            let count = match projected {
                0 => 1,
                1 if target == 0 => domain,
                // Exactly the multiples of 2^(zeros+1) lack a partner.
                1 => domain - (domain >> (zeros + 1)),
                // Each nonzero class contributes 2^(width-1) pairs. For
                // k=0 there are also 2^width pairs whose first word is zero.
                _ if target == 0 => (width as u128 + 2) * (domain / 2),
                _ => (zeros as u128 + 1) * (domain / 2),
            };
            let total = BigUint::from(count);
            let words = total.bits().div_ceil(64);
            b.tick(words)?;
            if words as usize > b.limits.max_clauses {
                return Err("uniform count storage limit exceeded".into());
            }
            return Ok(Some(Self {
                x,
                y,
                width,
                target,
                projected,
                total,
            }));
        }
        Ok(None)
    }

    fn pair(&self, rank: u128) -> (u64, u64) {
        let w = self.width;
        let (x, high) = match self.projected {
            0 => return (1, self.target),
            1 if self.target == 0 => return (rank as u64, 0),
            1 => {
                let allowed = (1u128 << (self.target.trailing_zeros() + 1)) - 1;
                ((rank + rank / allowed + 1) as u64, 0)
            }
            _ => {
                let class = rank >> (w - 1);
                if class >= w as u128 {
                    return (0, (rank - ((w as u128) << (w - 1))) as u64);
                }
                let v = class as u32;
                // v low rank bits choose the free high bits of y. The
                // rest of the block chooses an odd unit modulo 2^(w-v).
                let unit = ((rank as u64 >> v) << 1 | 1) & mask(w - v);
                (
                    unit << v,
                    (((rank as u64 & mask(v)) as u128) << (w - v)) as u64,
                )
            }
        };
        let v = x.trailing_zeros();
        let low = (self.target >> v).wrapping_mul(inverse_odd(x >> v)) & mask(w - v);
        (x, high | low)
    }

    pub(super) fn unrank(&self, rank: &BigUint) -> BTreeMap<String, Scalar> {
        let (x, y) = self.pair(u128::try_from(rank).expect("product ranks fit in 70 bits"));
        let word = |value| Scalar::Bv {
            width: self.width,
            value,
        };
        BTreeMap::from([(self.x.clone(), word(x)), (self.y.clone(), word(y))])
    }
}
