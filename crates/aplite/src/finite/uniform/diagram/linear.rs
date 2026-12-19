//! Compile one linear bit-vector comparison directly into a diagram.
//! Equal partial carries share a suffix even if the arithmetic circuit
//! that produced them would have had many different intermediate gates.
use super::*;

#[derive(Default)]
struct Weight {
    ordinary: u64,
    top: u64,
}

struct Step {
    bit: u32,
    weight: u64,
}

struct Comparison {
    width: u32,
    target: u64,
    equality: bool,
    steps: Vec<Step>,
    cache: HashMap<(usize, u64, bool), usize>,
}

impl Comparison {
    // Low bits first. Within a column the accumulator contains the
    // incoming carry and all weights selected so far. At the column
    // boundary discard one bit. A new unequal bit overrides the order
    // of all less significant bits. Equality can reject immediately.
    fn build(
        &mut self,
        level: usize,
        acc: u64,
        accepted: bool,
        builder: &mut Builder,
        b: &mut Budget,
    ) -> Res<usize> {
        b.tick(1)?;
        let key = (level, acc, accepted);
        if let Some(&id) = self.cache.get(&key) {
            return Ok(id);
        }
        let Step { bit, weight } = self.steps[level];
        let last = level + 1 == self.steps.len();
        let boundary = last || self.steps[level + 1].bit != bit;
        let target = self.target >> bit;
        let mut children = [NO; 2];
        for (child, add) in children.iter_mut().zip([0, weight]) {
            let value = acc.wrapping_add(add) & mask(self.width - bit);
            let mut accept = accepted;
            if last {
                // No more input bits. Compare all remaining bits including
                // the carry above the widest input.
                *child = usize::from(if value == target {
                    accept
                } else {
                    !self.equality && value < target
                });
                continue;
            }
            if boundary && (value ^ target) & 1 != 0 {
                if self.equality {
                    continue;
                }
                accept = value & 1 == 0;
            }
            *child = self.build(level + 1, value >> u32::from(boundary), accept, builder, b)?;
        }
        let id = builder.branch(level, children[0], children[1], b)?;
        if self.cache.len() >= b.limits.max_clauses {
            return Err(CACHE_LIMIT.into());
        }
        self.cache.insert(key, id);
        Ok(id)
    }
}

pub(super) fn compile(
    formula: &Term,
    inputs: &mut [Input],
    selected: &HashSet<&str>,
    b: &mut Budget,
) -> Res<Option<Diagram>> {
    let bits: usize = inputs.iter().map(|x| x.levels.len()).sum();
    if inputs.len() < 2 || bits > 128 || inputs.iter().any(|x| !matches!(x.sort, Sort::Bv(_))) {
        return Ok(None);
    }
    let test = functional::predicate(formula, b)?;
    let [lhs, rhs] = test.0.args.as_slice() else {
        return Ok(None);
    };
    let Sort::Bv(width) = lhs.0.sort else {
        return Ok(None);
    };
    let op = operation(test)?;
    let equality = matches!(op, Op::Eq);
    let inclusive = matches!(op, Op::Ule | Op::Sle);
    if !equality && !inclusive && !matches!(op, Op::Ult | Op::Slt) {
        return Ok(None);
    }
    // Adding the sign bit modulo 2^width flips it on both sides, mapping
    // the signed order to the unsigned order.
    let bias = if matches!(op, Op::Sle | Op::Slt) {
        1u64 << (width - 1)
    } else {
        0
    };
    let mut constant = bias;
    let mut pending = vec![(lhs, 1u64)];
    let target = match operation(rhs)? {
        Op::Word(k) => k ^ bias,
        _ if equality => {
            pending.push((rhs, u64::MAX));
            0
        }
        _ => return Ok(None),
    };
    // Every operation above the leaves has the comparison width.
    // Repeated subterms add their coefficients each time. Limit the
    // expansion of an addition DAG before trying the circuit path.
    let mut weights = HashMap::<&str, Weight>::new();
    let mut visits = 0;
    let mut arithmetic = false;
    while let Some((t, factor)) = pending.pop() {
        b.tick(1)?;
        visits += 1;
        if visits > 1024 {
            return Ok(None);
        }
        let a = &t.0.args;
        match operation(t)? {
            Op::Add | Op::Sub => {
                arithmetic = true;
                pending.push((&a[0], factor));
                pending.push((
                    &a[1],
                    if t.0.op == "bvsub" {
                        factor.wrapping_neg()
                    } else {
                        factor
                    },
                ));
            }
            Op::Mul => {
                let (x, k) = match (operation(&a[0])?, operation(&a[1])?) {
                    (Op::Word(k), _) => (&a[1], k),
                    (_, Op::Word(k)) => (&a[0], k),
                    _ => return Ok(None),
                };
                arithmetic = true;
                pending.push((x, factor.wrapping_mul(k)));
            }
            Op::Word(v) => constant = constant.wrapping_add(v.wrapping_mul(factor)),
            op @ (Op::Variable(_) | Op::Zext | Op::Sext) => {
                let x = if matches!(op, Op::Variable(_)) {
                    t
                } else {
                    &a[0]
                };
                let Some(name) = x.0.op.strip_prefix('@') else {
                    return Ok(None);
                };
                let w = weights.entry(name).or_default();
                w.ordinary = w.ordinary.wrapping_add(factor);
                let top = if matches!(op, Op::Sext) {
                    factor.wrapping_neg()
                } else {
                    factor
                };
                w.top = w.top.wrapping_add(top);
            }
            _ => return Ok(None),
        }
    }
    if !arithmetic {
        return Ok(None);
    }
    // Keep the carry state small. Negative coefficients are represented
    // by their modular residues, so use the shorter signed magnitude.
    let magnitude = |x: u64| (x & mask(width)).min(x.wrapping_neg() & mask(width));
    let cost: u128 = weights
        .values()
        .map(|w| u128::from(magnitude(w.ordinary).max(magnitude(w.top))))
        .sum();
    if cost > 256 {
        return Ok(None);
    }
    let projected = inputs
        .iter()
        .filter(|x| selected.contains(x.name.as_str()))
        .map(|x| x.levels.len())
        .sum();
    let mut next = [0, projected];
    let mut slots = Vec::with_capacity(bits);
    let mut steps = Vec::with_capacity(bits);
    for bit in 0..width {
        for input in inputs.iter_mut() {
            let len = input.levels.len();
            if bit as usize >= len {
                continue;
            }
            let slot = &mut next[usize::from(!selected.contains(input.name.as_str()))];
            input.levels[bit as usize] = *slot;
            slots.push(*slot);
            *slot += 1;
            let weight = weights.get(input.name.as_str()).map_or(0, |w| {
                if bit as usize + 1 == len {
                    w.top
                } else {
                    w.ordinary
                }
            });
            steps.push(Step { bit, weight });
        }
    }
    // Unconstrained projection variables can be wider than the expression.
    if steps.len() != bits {
        return Ok(None);
    }
    let mut builder = Builder::new(bits);
    let mut comparison = Comparison {
        width,
        target,
        equality,
        steps,
        cache: HashMap::new(),
    };
    let root = comparison.build(
        0,
        constant & mask(width),
        inclusive || equality,
        &mut builder,
        b,
    )?;
    drop(comparison);
    Diagram::from_root(builder, root, &slots, projected, b).map(Some)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{bv, eq, node, var};

    fn op(name: &str, x: Term, y: Term) -> Term {
        let sort = x.0.sort.clone();
        node(sort, name, vec![x, y])
    }

    #[test]
    fn signed_wrapping_products_match_all_projected_ranks() {
        let x = var("x".into(), Sort::Bv(3));
        let y = var("y".into(), Sort::Bv(2));
        let sx = node(Sort::Bv(4), "(_ sign_extend 1)", vec![x.clone()]);
        let zy = node(Sort::Bv(4), "(_ zero_extend 2)", vec![y.clone()]);
        let diff = op("bvsub", sx, zy.clone());
        let expr = op(
            "bvadd",
            op("bvmul", bv(4, 3), diff),
            op("bvadd", zy, bv(4, 7)),
        );
        for cmp in ["=", "bvult", "bvule", "bvslt", "bvsle"] {
            for k in 0..16u64 {
                let f = node(Sort::Bool, cmp, vec![expr.clone(), bv(4, k)]);
                for projection in 0..4 {
                    let mut env = Env::new();
                    if projection & 1 != 0 {
                        env.insert("x".into(), x.clone());
                    }
                    if projection & 2 != 0 {
                        env.insert("y".into(), y.clone());
                    }
                    let sampler = UniformSampler::new(&f, &env, Limits::default()).unwrap();
                    let mut expected = HashSet::new();
                    for i in 0..8i64 {
                        for j in 0..4i64 {
                            let signed = if i >= 4 { i - 8 } else { i };
                            let v = ((3 * (signed - j) + j + 7) & 15) as u64;
                            let legal = match cmp {
                                "=" => v == k,
                                "bvult" => v < k,
                                "bvule" => v <= k,
                                "bvslt" => (v ^ 8) < (k ^ 8),
                                _ => (v ^ 8) <= (k ^ 8),
                            };
                            if legal {
                                expected.insert((
                                    if projection & 1 != 0 { i as u64 } else { 0 },
                                    if projection & 2 != 0 { j as u64 } else { 0 },
                                ));
                            }
                        }
                    }
                    assert_eq!(sampler.count(), &BigUint::from(expected.len()));
                    for rank in 0..expected.len() {
                        let m = sampler.model_at(&rank.into()).unwrap();
                        assert!(m.original_formula_validated);
                        let v = |s: &str| m.context_values.get(s).map_or(0, Scalar::word);
                        assert!(expected.remove(&(v("x"), v("y"))));
                    }
                }
            }
        }
    }

    #[test]
    fn high_bit_and_shared_products_survive_modular_carry() {
        let [x, y] = ["x", "y"].map(|s| var(s.into(), Sort::Bv(64)));
        let product = op("bvmul", x.clone(), bv(64, 3));
        let expr = op("bvadd", product.clone(), product);
        let f = eq(expr, op("bvadd", y.clone(), bv(64, 1)));
        let env = Env::from([("y".into(), y)]);
        let sampler = UniformSampler::new(&f, &env, Limits::default()).unwrap();
        assert_eq!(sampler.count(), &(BigUint::from(1u8) << 63usize));
        for rank in [0u64, 1, (1 << 63) - 1] {
            let m = sampler.model_at(&rank.into()).unwrap();
            let v = m.assignments["x"].word().wrapping_mul(6).wrapping_sub(1);
            assert_eq!(v, m.context_values["y"].word());
            assert_eq!(v % 2, 1);
        }
    }

    #[test]
    fn no_residue_for_tripled_queue_costs() {
        let xs: Vec<_> = (0..8).map(|i| var(format!("q{i}"), Sort::Bv(12))).collect();
        let terms = xs.iter().enumerate().map(|(i, x)| {
            let z = node(Sort::Bv(32), "(_ zero_extend 20)", vec![x.clone()]);
            op("bvmul", z, bv(32, i as u64 + 1))
        });
        let sum = terms.reduce(|x, y| op("bvadd", x, y)).unwrap();
        let env = xs
            .into_iter()
            .enumerate()
            .map(|(i, x)| (format!("q{i}"), x))
            .collect();
        for (lhs, k, count) in [
            (sum.clone(), 65000, 1609901758989434017155774u128),
            (op("bvmul", sum, bv(32, 3)), 195001, 0),
        ] {
            let f = eq(lhs, bv(32, k));
            let limits = Limits {
                max_terms: 20000,
                ..Limits::default()
            };
            assert_eq!(
                UniformSampler::new(&f, &env, limits).unwrap().count(),
                &count.into()
            );
        }
    }
}
