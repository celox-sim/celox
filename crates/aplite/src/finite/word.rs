//! Bounded construction of candidate scalar models before bit blasting.
//! Every rule is a hint. Only replay of the entire validated input can succeed,
//! and a miss leaves the original query and CDCL seed untouched.
use super::*;

type Model = BTreeMap<String, Scalar>;
type Domains<'a> = BTreeMap<String, Domain<'a>>;

// Keep speculation bounded even when the source is a shared DAG or a
// nearly exhausted randc domain. All work still uses the caller's budget.
const MAX_CANDIDATES: usize = 4;
const MAX_DRAWS: usize = 64;
const PROBE_WORK_FACTOR: u64 = 16;

struct Domain<'a> {
    sort: Sort,
    lo: i128,
    hi: i128,
    fixed: u64,
    bits: u64,
    excluded: Vec<u64>,
    different: Vec<&'a str>,
}

impl Domain<'_> {
    fn new(sort: Sort) -> Self {
        let hi = match sort {
            Sort::Bool => 1,
            Sort::Bv(w) => mask(w),
            _ => unreachable!(),
        };
        Self {
            sort,
            lo: 0,
            hi: hi.into(),
            fixed: 0,
            bits: 0,
            excluded: Vec::new(),
            different: Vec::new(),
        }
    }

    // Prefer to derive the less constrained operand of an equality.
    fn choices(&self) -> i128 {
        let width = match self.sort {
            Sort::Bv(w) => w,
            _ => 1,
        };
        let free = (mask(width) & !self.bits).count_ones();
        (self.hi - self.lo + 1).min(1i128 << free) - self.excluded.len() as i128
    }

    fn pin(&mut self, bits: u64, value: u64) {
        if (self.fixed ^ value) & self.bits & bits != 0 {
            self.hi = self.lo - 1;
        }
        self.fixed |= value & bits;
        self.bits |= bits;
    }

    fn bound(&mut self, mut value: i128, lower: bool, strict: bool, signed: bool) {
        let Sort::Bv(w) = self.sort else {
            unreachable!()
        };
        // Use a signed interval for signed comparisons. Mixed interpretations
        // may miss solutions and are always checked by replay.
        if signed && self.lo == 0 && self.hi == i128::from(mask(w)) {
            self.lo = -(1i128 << (w - 1));
            self.hi = -self.lo - 1;
        }
        if lower {
            value += i128::from(strict);
            self.lo = self.lo.max(value);
        } else {
            value -= i128::from(strict);
            self.hi = self.hi.min(value);
        }
    }

    fn draw(
        &self,
        model: &Model,
        rng: &mut u64,
        budget: &mut Budget,
        stop: u64,
    ) -> Res<Option<Scalar>> {
        if self.hi < self.lo {
            return Ok(None);
        }
        let span = (self.hi - self.lo + 1) as u128;
        // The product fits even for the full 2^64-element interval.
        for _ in 0..MAX_DRAWS {
            if budget.work >= stop {
                return Ok(None);
            }
            budget.tick(1 + self.excluded.len() as u64 + self.different.len() as u64)?;
            let offset = (u128::from(splitmix64(rng)) * span) >> 64;
            let raw = (self.lo + offset as i128) as u64;
            let value = (raw & !self.bits) | self.fixed;
            let scalar = match self.sort {
                Sort::Bool => Scalar::Bool(value != 0),
                Sort::Bv(width) => Scalar::Bv {
                    width,
                    value: value & mask(width),
                },
                _ => unreachable!(),
            };
            if !self.excluded.contains(&value)
                && self
                    .different
                    .iter()
                    .all(|name| model.get(*name) != Some(&scalar))
            {
                return Ok(Some(scalar));
            }
        }
        Ok(None)
    }
}

fn variable(t: &Term) -> Option<&str> {
    // The heap widens narrow operands to the width of integer literals.
    match t.0.op.as_str() {
        op if op.starts_with("(_ zero_extend ") || op.starts_with("(_ sign_extend ") => {
            t.0.args[0].0.op.strip_prefix('@')
        }
        op => op.strip_prefix('@'),
    }
}

fn literal(t: &Term) -> Option<u64> {
    if !t.0.args.is_empty() {
        return None;
    }
    match operation(t).ok()? {
        Op::Word(x) => Some(x),
        Op::Bool(x) => Some(x.into()),
        _ => None,
    }
}

// Pick one variable to update for a word equation. A later update can
// invalidate an earlier one, so this never establishes a fact for CDCL.
fn repair(lhs: &Term, rhs: &Term, model: &mut Model, budget: &mut Budget) -> Res<bool> {
    let mut eval = |term| evaluate(term, model, &mut HashMap::new(), budget, 0);
    let (name, value) = if let Some(name) = variable(lhs) {
        (name, eval(rhs)?.word())
    } else {
        let [a, b] = lhs.0.args.as_slice() else {
            return Ok(false);
        };
        let (name, other, reversed) = if let Some(name) = variable(b) {
            (name, a, true)
        } else if let Some(name) = variable(a) {
            (name, b, false)
        } else {
            return Ok(false);
        };
        let target = eval(rhs)?.word();
        let other = eval(other)?.word();
        let value = match lhs.0.op.as_str() {
            "bvadd" => target.wrapping_sub(other),
            "bvsub" if reversed => other.wrapping_sub(target),
            "bvsub" => target.wrapping_add(other),
            "bvxor" => target ^ other,
            "bvmul" if other & 1 == 1 => {
                // Newton iteration doubles the correct low bits of the
                // inverse modulo 2^64 at every step, starting with one.
                let mut inverse = 1u64;
                for _ in 0..6 {
                    inverse = inverse.wrapping_mul(2u64.wrapping_sub(other.wrapping_mul(inverse)));
                }
                target.wrapping_mul(inverse)
            }
            _ => return Ok(false),
        };
        (name, value)
    };
    let Scalar::Bv { width, value: slot } = model.get_mut(name).unwrap() else {
        unreachable!()
    };
    *slot = value & mask(*width);
    Ok(true)
}

fn plan<'a>(
    formula: &'a Term,
    domains: &mut Domains<'a>,
    rng: &mut u64,
    budget: &mut Budget,
) -> Res<Vec<(&'a Term, &'a Term)>> {
    let mut pending = vec![(formula, true)];
    let mut seen = HashSet::new();
    let mut equations = Vec::new();
    while let Some((term, positive)) = pending.pop() {
        budget.tick(1)?;
        if !seen.insert((term, positive)) {
            continue;
        }
        match (term.0.op.as_str(), term.0.args.as_slice()) {
            ("not", [a]) => pending.push((a, !positive)),
            ("and" | "or", [a, b]) => {
                if (term.0.op == "and") == positive {
                    pending.push((b, positive));
                    pending.push((a, positive));
                } else {
                    // Includes the negated conjunctions of disequalities
                    // emitted for enum and randc membership.
                    pending.push((if splitmix64(rng) & 1 == 0 { a } else { b }, positive));
                }
            }
            ("=", [a, b]) => {
                let (a, b) = if literal(a).is_some() { (b, a) } else { (a, b) };
                if let Some(value) = literal(b) {
                    if let [guard, yes, no] = a.0.args.as_slice()
                        && a.0.op == "ite"
                        && literal(yes) == Some(1)
                        && literal(no) == Some(0)
                    {
                        // SV truth(ite(predicate, 1, 0)).
                        pending.push((guard, positive == (value == 1)));
                        continue;
                    }
                    if let Some(name) = variable(a) {
                        let domain = domains.get_mut(name).unwrap();
                        if positive {
                            domain.pin(u64::MAX, value);
                        } else {
                            domain.excluded.push(value);
                        }
                        continue;
                    }
                    if positive
                        && let [x] = a.0.args.as_slice()
                        && let Op::Extract(hi, lo) = operation(a)?
                        && let Some(name) = variable(x)
                    {
                        let bits = mask(hi - lo + 1) << lo;
                        domains.get_mut(name).unwrap().pin(bits, value << lo);
                        continue;
                    }
                    if positive
                        && let [x, m] = a.0.args.as_slice()
                        && a.0.op == "bvand"
                        && let (Some(name), Some(mask)) = (variable(x), literal(m))
                    {
                        domains.get_mut(name).unwrap().pin(mask, value);
                        continue;
                    }
                }
                if !positive {
                    if let (Some(x), Some(y)) = (variable(a), variable(b)) {
                        let (x, y) = if x < y { (x, y) } else { (y, x) };
                        domains.get_mut(y).unwrap().different.push(x);
                    }
                } else if matches!(a.0.sort, Sort::Bv(_)) {
                    equations.push((a, b));
                }
            }
            ("bvult" | "bvule" | "bvslt" | "bvsle", [a, b]) => {
                let (x, k, lower) = if variable(a).is_some() {
                    (a, b, false)
                } else {
                    (b, a, true)
                };
                if let (Some(name), Some(k), Sort::Bv(w)) = (variable(x), literal(k), &x.0.sort) {
                    let signed = term.0.op.starts_with("bvs");
                    let strict = term.0.op.ends_with("lt");
                    let value = if signed && k >> (w - 1) != 0 {
                        i128::from(k) - (1i128 << w)
                    } else {
                        i128::from(k)
                    };
                    domains.get_mut(name).unwrap().bound(
                        value,
                        lower == positive,
                        strict == positive,
                        signed && !x.0.op.starts_with("(_ zero_extend "),
                    );
                }
            }
            _ => {
                if let Some(name) = variable(term) {
                    domains.get_mut(name).unwrap().pin(1, positive.into());
                }
            }
        }
    }

    // Only orient equations after collecting bounds from every conjunct.
    // For size == len with 0 <= len <= 15 we want to draw len first.
    for (lhs, rhs) in &mut equations {
        budget.tick(1)?;
        // For x + y == k, repair derives y. If the sum cannot wrap,
        // restrict x first so that k - x still fits y's interval.
        if lhs.0.op == "bvadd"
            && let Sort::Bv(width) = lhs.0.sort
            && let Some(k) = literal(rhs)
            && let Some(x) = variable(&lhs.0.args[0])
            && let Some(y) = variable(&lhs.0.args[1])
            && domains[x].lo >= 0
            && domains[y].lo >= 0
            && domains[x].hi + domains[y].hi <= i128::from(mask(width))
        {
            let low = i128::from(k) - domains[y].hi;
            let high = i128::from(k) - domains[y].lo;
            let domain = domains.get_mut(x).unwrap();
            domain.lo = domain.lo.max(low);
            domain.hi = domain.hi.min(high);
        }
        if let Some(y) = variable(rhs)
            && variable(lhs).is_none_or(|x| domains[y].choices() > domains[x].choices())
        {
            std::mem::swap(lhs, rhs);
        }
    }
    Ok(equations)
}

pub(super) fn search(
    formula: &Term,
    context: &Env,
    variables: HashMap<String, Sort>,
    mut rng: u64,
    budget: &mut Budget,
) -> Res<Option<(Model, Model)>> {
    // Work proportional to source validation, independent of caller limits.
    // Large shared DAGs must not trigger quadratic repeated repairs.
    let stop = budget.work.saturating_mul(PROBE_WORK_FACTOR);
    let mut domains = BTreeMap::new();
    let mut bits = 1usize; // reserved true literal
    for (name, sort) in variables {
        budget.tick(1)?;
        bits = bits.saturating_add(match sort {
            Sort::Bv(w) => w as usize,
            _ => 1,
        });
        domains.insert(name, Domain::new(sort));
    }
    if bits > budget.limits.max_variables {
        return Ok(None);
    }
    let equations = plan(formula, &mut domains, &mut rng, budget)?;
    for _ in 0..MAX_CANDIDATES {
        let mut model = Model::new();
        for (name, domain) in &domains {
            let Some(value) = domain.draw(&model, &mut rng, budget, stop)? else {
                return Ok(None);
            };
            model.insert(name.clone(), value);
        }
        for &(lhs, rhs) in &equations {
            budget.tick(1)?;
            if budget.work >= stop || !repair(lhs, rhs, &mut model, budget)? {
                return Ok(None);
            }
        }
        if let Some(values) = replay_source(formula, context, &model, budget)? {
            return Ok(Some((model, values)));
        }
        if budget.work >= stop || domains.is_empty() {
            break;
        }
    }
    Ok(None)
}
