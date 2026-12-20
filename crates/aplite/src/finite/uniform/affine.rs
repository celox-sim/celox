//! Exact elimination of slice equalities and XORs before bit blasting.
use super::*;

// A bit is the XOR of the selected columns and a constant.
#[derive(Clone, Copy)]
struct Row(u128, bool);

impl Row {
    fn xor(self, other: Self) -> Self {
        Self(self.0 ^ other.0, self.1 ^ other.1)
    }
}

struct Matrix<'a> {
    offsets: HashMap<&'a str, u32>,
    bits: HashMap<(Term, u32), Row>,
    sliced: bool,
}

impl Matrix<'_> {
    fn bit(&mut self, t: &Term, i: u32, b: &mut Budget, depth: u32) -> Res<Option<Row>> {
        b.tick(1)?;
        let key = (t.clone(), i);
        if let Some(row) = self.bits.get(&key) {
            return Ok(Some(*row));
        }
        if depth > 128 {
            return Ok(None);
        }
        let a = &t.0.args;
        let row = match operation(t)? {
            Op::Variable(name) => Row(1u128 << (self.offsets[name.as_str()] + i), false),
            Op::Word(v) => Row(0, (v >> i) & 1 != 0),
            Op::Extract(_, lo) => {
                self.sliced = true;
                let Some(r) = self.bit(&a[0], i + lo, b, depth + 1)? else {
                    return Ok(None);
                };
                r
            }
            Op::BNot => {
                let Some(r) = self.bit(&a[0], i, b, depth + 1)? else {
                    return Ok(None);
                };
                Row(r.0, !r.1)
            }
            Op::BXor => {
                let Some(x) = self.bit(&a[0], i, b, depth + 1)? else {
                    return Ok(None);
                };
                let Some(y) = self.bit(&a[1], i, b, depth + 1)? else {
                    return Ok(None);
                };
                x.xor(y)
            }
            _ => return Ok(None),
        };
        if self.bits.len() >= b.limits.max_terms {
            return Ok(None);
        }
        self.bits.insert(key, row);
        Ok(Some(row))
    }
}

pub(super) struct Affine {
    fields: Vec<(String, u32)>,
    free: Vec<usize>,
    pivots: Vec<Option<Row>>,
    pub(super) total: BigUint,
}

impl Affine {
    pub(super) fn new(
        formula: &Term,
        vars: &HashMap<String, Sort>,
        selected: Option<&HashSet<&str>>,
        n: usize,
        b: &mut Budget,
    ) -> Res<Option<Self>> {
        if n > 128 || n > b.limits.max_terms || 3 * n + 3 > b.limits.max_clauses {
            return Ok(None);
        }
        let visible = |name: &str| selected.is_none_or(|s| s.contains(name));
        let mut fields = Vec::new();
        for (name, sort) in vars {
            let Sort::Bv(w) = sort else { return Ok(None) };
            fields.push((name.clone(), *w));
        }
        // Low columns pivot first. Eliminate all hidden bits before any
        // projected bit, so free hidden choices cannot affect the tuple.
        fields.sort_by(|(x, _), (y, _)| (visible(x), x).cmp(&(visible(y), y)));
        let mut matrix = Matrix {
            offsets: HashMap::new(),
            bits: HashMap::new(),
            sliced: false,
        };
        let mut offset = 0;
        let mut hidden = 0;
        for (name, w) in &fields {
            matrix.offsets.insert(name.as_str(), offset);
            offset += w;
            if !visible(name) {
                hidden += *w as usize;
            }
        }
        let mut pivots = vec![None; n];
        let mut pending = vec![formula];
        let mut seen = HashSet::new();
        let mut consistent = true;
        while let Some(t) = pending.pop() {
            b.tick(1)?;
            if !seen.insert(t) {
                continue;
            }
            let t = functional::predicate(t, b)?;
            if t.0.op == "and" {
                pending.extend(&t.0.args);
                continue;
            }
            if t.0.op == "true" {
                continue;
            }
            let inverted = t.0.op == "not";
            let test = if inverted { &t.0.args[0] } else { t };
            let ("=", [x, y]) = (test.0.op.as_str(), test.0.args.as_slice()) else {
                return Ok(None);
            };
            let Sort::Bv(width) = x.0.sort else {
                return Ok(None);
            };
            // A multi-bit disequality is a disjunction, not a linear row.
            if inverted && width != 1 {
                return Ok(None);
            }
            for i in 0..width {
                let Some(lhs) = matrix.bit(x, i, b, 0)? else {
                    return Ok(None);
                };
                let Some(rhs) = matrix.bit(y, i, b, 0)? else {
                    return Ok(None);
                };
                let mut row = lhs.xor(rhs);
                row.1 ^= inverted;
                while row.0 != 0 {
                    b.tick(1)?;
                    let j = row.0.trailing_zeros() as usize;
                    if let Some(pivot) = pivots[j] {
                        row = row.xor(pivot);
                    } else {
                        pivots[j] = Some(row);
                        break;
                    }
                }
                if row.0 == 0 && row.1 {
                    consistent = false;
                }
            }
        }
        if !matrix.sliced {
            return Ok(None);
        }
        let free: Vec<_> = (hidden..n).filter(|&i| pivots[i].is_none()).collect();
        let total = if consistent {
            BigUint::from(1u8) << free.len()
        } else {
            BigUint::ZERO
        };
        Ok(Some(Self {
            fields,
            free,
            pivots,
            total,
        }))
    }

    pub(super) fn storage(&self) -> (usize, usize) {
        (
            self.pivots.len(),
            3 * self.pivots.len() + self.total.bits().div_ceil(64) as usize,
        )
    }

    pub(super) fn unrank(&self, rank: &BigUint) -> BTreeMap<String, Scalar> {
        let mut bits = 0u128;
        for (k, &i) in self.free.iter().enumerate() {
            if rank.bit(k as u64) {
                bits |= 1 << i;
            }
        }
        for row in self.pivots.iter().rev().flatten() {
            if ((bits & row.0).count_ones() % 2 == 1) ^ row.1 {
                bits |= row.0.isolate_lowest_one();
            }
        }
        let mut model = BTreeMap::new();
        for (name, width) in &self.fields {
            let width = *width;
            model.insert(
                name.clone(),
                Scalar::Bv {
                    width,
                    value: bits as u64 & mask(width),
                },
            );
            bits >>= width;
        }
        model
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{and, bv, eq, node, not, var};

    fn slice(x: &Term, lo: u32, width: u32) -> Term {
        node(
            Sort::Bv(width),
            format!("(_ extract {} {lo})", lo + width - 1),
            vec![x.clone()],
        )
    }

    #[test]
    fn affine_ranks_match_exhaustive_projections() {
        let [x, y] = ["x", "y"].map(|s| var(s.into(), Sort::Bv(3)));
        let lanes = eq(slice(&x, 0, 2), slice(&y, 1, 2));
        let xor = node(Sort::Bv(1), "bvxor", vec![slice(&x, 2, 1), slice(&y, 0, 1)]);
        let formula = and(lanes.clone(), not(eq(xor, slice(&y, 2, 1))));
        for selected in 0..4 {
            let mut env = Env::new();
            if selected & 1 != 0 {
                env.insert("a".into(), x.clone());
            }
            if selected & 2 != 0 {
                env.insert("b".into(), y.clone());
            }
            let sampler = UniformSampler::new(&formula, &env, Limits::default()).unwrap();
            assert!(matches!(sampler.plan.as_ref(), Plan::Affine(_)));
            let mut expected = HashSet::new();
            for a in 0..8u64 {
                for b in 0..8u64 {
                    if a & 3 == b >> 1 && (a >> 2) ^ (b & 1) != b >> 2 {
                        expected.insert((
                            if selected & 1 != 0 { a } else { 0 },
                            if selected & 2 != 0 { b } else { 0 },
                        ));
                    }
                }
            }
            assert_eq!(sampler.count(), &BigUint::from(expected.len()));
            for i in 0..expected.len() {
                let model = sampler.model_at(&i.into()).unwrap();
                assert!(model.original_formula_validated);
                let value = |s: &str| model.context_values.get(s).map_or(0, Scalar::word);
                assert!(expected.remove(&(value("a"), value("b"))));
            }
        }
        let neq = and(lanes, not(eq(slice(&x, 0, 2), bv(2, 0))));
        let sampler = UniformSampler::new(
            &neq,
            &Env::from([("x".into(), x), ("y".into(), y)]),
            Limits::default(),
        )
        .unwrap();
        assert!(!matches!(sampler.plan.as_ref(), Plan::Affine(_)));
        assert_eq!(sampler.count(), &12u8.into());
    }

    #[test]
    fn reversed_lanes_preserve_parity_at_the_top_column() {
        let [x, y] = ["x", "y"].map(|s| var(s.into(), Sort::Bv(64)));
        let formula = (0..8)
            .map(|i| eq(slice(&x, 8 * i, 8), slice(&y, 56 - 8 * i, 8)))
            .reduce(and)
            .unwrap();
        let env = Env::from([("x".into(), x.clone()), ("y".into(), y.clone())]);
        let sampler = UniformSampler::new(&formula, &env, Limits::default()).unwrap();
        assert_eq!(sampler.count(), &(BigUint::from(1u8) << 64usize));
        for r in [0, 1, 1u64 << 63, u64::MAX] {
            let m = sampler.model_at(&r.into()).unwrap();
            assert_eq!(
                m.assignments["x"].word().swap_bytes(),
                m.assignments["y"].word()
            );
        }
        let parity = |x: &Term| {
            (0..64)
                .map(|i| slice(x, i, 1))
                .reduce(|a, b| node(Sort::Bv(1), "bvxor", vec![a, b]))
                .unwrap()
        };
        let bad = and(formula, not(eq(parity(&x), parity(&y))));
        assert_eq!(
            UniformSampler::new(&bad, &env, Limits::default())
                .unwrap()
                .count(),
            &BigUint::ZERO
        );
        assert_eq!(
            solve_seeded(&bad, &env, Limits::default(), 1).verdict,
            Verdict::Unsat
        );
    }
}
