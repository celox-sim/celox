//! Exact sampling for an interval of sums of independently bounded words.
use super::*;

struct Slot {
    name: String,
    start: u64,
    span: u64,
}

#[derive(Default)]
pub(super) struct Sum {
    width: u32,
    // The allowed residues start at first and run through first + span.
    first: u64,
    span: u64,
    reverse: bool,
    target: usize,
    visible: Vec<Slot>,
    hidden: Vec<Slot>,
    // For each visible slot, cumulative counts of the remaining suffix.
    suffix: Vec<Vec<BigUint>>,
    words: usize,
    pub(super) total: BigUint,
}

// Require each component input exactly once. In particular, repeated terms
// in a shared addition DAG are coefficients, not independent choices.
fn sums_each_input_once(sum: &Term, n: usize, b: &mut Budget) -> Res<bool> {
    let mut pending = vec![sum];
    let mut seen = HashSet::new();
    let mut leaves = 0;
    while let Some(t) = pending.pop() {
        b.tick(1)?;
        if !seen.insert(t) {
            return Ok(false);
        }
        match t.0.op.as_str() {
            "bvadd" => pending.extend(&t.0.args),
            v if v.starts_with('@') => leaves += 1,
            _ => return Ok(false),
        }
    }
    Ok(leaves == n)
}

impl Sum {
    pub(super) fn new(
        formula: &Term,
        inputs: &[Input],
        selected: &HashSet<&str>,
        b: &mut Budget,
    ) -> Res<Option<Self>> {
        let root = components::predicate(formula);
        if root.0.op != "and" || !(2..=256).contains(&inputs.len()) {
            return Ok(None);
        }
        let Sort::Bv(width) = inputs[0].sort else {
            return Ok(None);
        };
        if inputs.iter().any(|x| x.sort != Sort::Bv(width)) {
            return Ok(None);
        }
        let mut bounds = HashMap::new();

        let mut pending = vec![root];
        let mut seen = HashSet::new();
        while let Some(t) = pending.pop() {
            b.tick(1)?;
            if !seen.insert(t) {
                continue;
            }
            let pred = functional::predicate(t, b)?;
            if pred.0.op == "true" {
                continue;
            }
            if pred.0.op == "and" {
                pending.extend(&pred.0.args);
                continue;
            }
            let [x, y] = pred.0.args.as_slice() else {
                return Ok(None);
            };
            let (expr, k, lower) = match (operation(x)?, operation(y)?) {
                (Op::Word(k), _) => (y, k, true),
                (_, Op::Word(k)) => (x, k, false),
                _ => return Ok(None),
            };
            let op = pred.0.op.as_str();
            let sign = match op {
                "=" | "bvule" | "bvult" => 0,
                "bvsle" | "bvslt" => 1u64 << (width - 1),
                _ => return Ok(None),
            };
            // None keys the aggregate. Every accepted addition has the same
            // modular value even if its arguments appear in another order.
            let key = expr.0.op.strip_prefix('@');
            if key.is_none() && !sums_each_input_once(expr, inputs.len(), b)? {
                return Ok(None);
            }
            // Flipping the sign bit maps signed order to unsigned order.
            let (order, lo, hi) = bounds.entry(key).or_insert((sign, 0, mask(width)));
            if *order != sign {
                return Ok(None);
            }
            let k = k ^ sign;
            let strict = u64::from(op.ends_with("lt"));
            if op == "=" {
                *lo = (*lo).max(k);
                *hi = (*hi).min(k);
            } else if lower {
                let Some(v) = k.checked_add(strict) else {
                    return Ok(None);
                };
                *lo = (*lo).max(v);
            } else {
                let Some(v) = k.checked_sub(strict) else {
                    return Ok(None);
                };
                *hi = (*hi).min(v);
            }
        }
        let Some((sign, lo, hi)) = bounds.remove(&None) else {
            return Ok(None);
        };
        let mut plan = Self {
            width,
            ..Self::default()
        };
        let Some(span) = hi.checked_sub(lo) else {
            return Ok(Some(plan));
        };
        plan.first = lo ^ sign;
        plan.span = span;
        for input in inputs {
            b.tick(1)?;
            let (sign, lo, hi) =
                bounds
                    .remove(&Some(input.name.as_str()))
                    .unwrap_or((0, 0, mask(width)));
            let Some(span) = hi.checked_sub(lo) else {
                return Ok(Some(plan));
            };
            let start = lo ^ sign;
            plan.first = plan.first.wrapping_sub(start) & mask(width);
            let slots = if selected.contains(input.name.as_str()) {
                &mut plan.visible
            } else {
                &mut plan.hidden
            };
            slots.push(Slot {
                name: input.name.clone(),
                start,
                span,
            });
        }
        let visible: u128 = plan.visible.iter().map(|s| u128::from(s.span)).sum();
        let slack: u128 = plan.hidden.iter().map(|s| u128::from(s.span)).sum();
        let Some(mut remaining) = plan.last_prefix(visible, slack) else {
            return Ok(Some(plan));
        };
        // Counting down from the maxima gives the reflected residue window.
        // Choose the smaller table, e.g. for a lower bound near capacity.
        let reflected = ((visible + slack) as u64)
            .wrapping_sub(plan.first)
            .wrapping_sub(plan.span)
            & mask(width);
        let first = plan.first;
        plan.first = reflected;
        let backwards = plan.last_prefix(visible, slack).unwrap();
        if backwards < remaining {
            plan.reverse = true;
            remaining = backwards;
        } else {
            plan.first = first;
        }
        let Ok(target) = usize::try_from(remaining) else {
            return Ok(None);
        };
        plan.target = target;
        if !plan.prepare(slack, b)? {
            return Ok(None);
        }
        Ok(Some(plan))
    }

    // A hidden sum can be any integer from zero through slack. Either
    // the visible total is already accepted or the first reachable
    // residue is the start of the next window.
    fn required(&self, visible: u64) -> u64 {
        let m = mask(self.width);
        if visible.wrapping_sub(self.first) & m <= self.span {
            0
        } else {
            self.first.wrapping_sub(visible) & m
        }
    }

    fn last_prefix(&self, capacity: u128, slack: u128) -> Option<u128> {
        if u128::from(self.required(capacity as u64)) <= slack {
            return Some(capacity);
        }
        // The next window is out of reach. Move to the preceding end.
        let offset = (capacity as u64).wrapping_sub(self.first) & mask(self.width);
        capacity.checked_sub(u128::from(offset - self.span))
    }

    fn prepare(&mut self, slack: u128, b: &mut Budget) -> Res<bool> {
        // Check table size before allocating, including on 32-bit hosts.
        // A suffix has at most (target+1)^n choices including hidden slack.
        let n = self.visible.len();
        let Some(cells) = self
            .target
            .checked_add(1)
            .and_then(|cols| cols.checked_mul(n))
        else {
            return Ok(false);
        };
        let bits = usize::BITS - self.target.leading_zeros();
        let max_words = (1 + bits as usize * n).div_ceil(64);
        if cells > b.limits.max_terms || cells >= b.limits.max_clauses / max_words {
            return Ok(false);
        }
        if n == 0 {
            self.total = BigUint::from(1u8);
            self.words = 1;
            return Ok(true);
        }
        // The empty visible suffix has exactly one tuple per achievable
        // hidden sum, however many hidden witnesses that sum admits.
        for i in (0..n).rev() {
            let mut row = Vec::with_capacity((self.target + 1).min(100_000));
            let mut cumulative = BigUint::ZERO;
            for t in 0..=self.target {
                b.tick(1 + 2 * max_words as u64)?;
                if let Some(next) = self.suffix.last() {
                    cumulative += ways(next, t, self.visible[i + 1].span);
                } else if u128::from(self.required((self.target - t) as u64)) <= slack {
                    cumulative += 1u8;
                }
                self.words += cumulative.bits().div_ceil(64) as usize;
                row.push(cumulative.clone());
            }
            self.suffix.push(row);
        }
        self.suffix.reverse();
        self.total = ways(&self.suffix[0], self.target, self.visible[0].span);
        self.words += self.total.bits().div_ceil(64) as usize;
        Ok(true)
    }

    pub(super) fn storage(&self) -> (usize, usize) {
        (self.suffix.len() * (self.target + 1), self.words)
    }

    pub(super) fn unrank(&self, rank: &BigUint) -> BTreeMap<String, Scalar> {
        let mut remaining = self.target;
        let mut rank = rank.clone();
        let mut model = BTreeMap::new();
        let mut assign = |s: &Slot, offset: u64| {
            let offset = if self.reverse {
                s.span - offset
            } else {
                offset
            };
            let value = s.start.wrapping_add(offset) & mask(self.width);
            model.insert(
                s.name.clone(),
                Scalar::Bv {
                    width: self.width,
                    value,
                },
            );
        };
        for (slot, row) in self.visible.iter().zip(&self.suffix) {
            // Order by increasing residual sum. Skip blocks requiring an
            // offset above this slot's cap, then locate the chosen block.
            if remaining as u64 > slot.span {
                rank += &row[remaining - slot.span as usize - 1];
            }
            let next = row[..=remaining].partition_point(|v| v <= &rank);
            if next > 0 {
                rank -= &row[next - 1];
            }
            assign(slot, (remaining - next) as u64);
            remaining = next;
        }
        let mut remaining = self.required((self.target - remaining) as u64);
        for slot in &self.hidden {
            let offset = slot.span.min(remaining);
            assign(slot, offset);
            remaining -= offset;
        }
        debug_assert_eq!(remaining, 0);
        model
    }
}

// Each value of the current slot selects one distinct residual sum.
fn ways(row: &[BigUint], t: usize, span: u64) -> BigUint {
    if t as u64 > span {
        &row[t] - &row[t - span as usize - 1]
    } else {
        row[t].clone()
    }
}
