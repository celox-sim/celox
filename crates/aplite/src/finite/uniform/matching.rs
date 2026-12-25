//! Count injective assignments with overlapping domains. A projected
//! control bit can select two disjoint families of assignments.
use super::*;

pub(super) struct Matching {
    width: u32,
    names: Vec<String>,
    visible: usize,
    selector: Option<String>,
    branches: Vec<Branch>,
    pub(super) total: BigUint,
}

struct Branch {
    domains: Vec<u16>,
    // Empty for a branch of independent unary constraints.
    suffix: Vec<u64>,
    total: u128,
}

const UNSEEN: u64 = u64::MAX;

fn bits(mut mask: u16) -> impl Iterator<Item = u16> {
    std::iter::from_fn(move || {
        if mask == 0 {
            return None;
        }
        let bit = mask.isolate_lowest_one();
        mask ^= bit;
        Some(bit)
    })
}

// Visible rows come first. Below the projection boundary, all completions
// of one prefix together contribute either zero or one, never their sum.
fn count(
    domains: &[u16],
    visible: usize,
    used: u16,
    suffix: &mut [u64],
    b: &mut Budget,
) -> Res<u64> {
    let slot = used as usize;
    if suffix[slot] != UNSEEN {
        return Ok(suffix[slot]);
    }
    let i = used.count_ones() as usize;
    let mut ways = 0;
    if i == domains.len() {
        ways = 1;
    } else {
        let available = domains[i] & !used;
        b.tick(1 + u64::from(available.count_ones()))?;
        for bit in bits(available) {
            ways += count(domains, visible, used | bit, suffix, b)?;
            if i >= visible && ways != 0 {
                break;
            }
        }
    }
    // At most 16! injections, strictly below the sentinel.
    suffix[slot] = ways;
    Ok(ways)
}

impl Branch {
    fn parse(
        formula: &Term,
        names: &[String],
        width: u32,
        visible: usize,
        guarded: bool,
        b: &mut Budget,
    ) -> Res<Option<(Self, bool)>> {
        let n = names.len();
        let mut pairs = HashSet::new();
        let mut unary = Vec::new();
        let mut pending = vec![formula];
        let mut seen = HashSet::new();
        while let Some(t) = pending.pop() {
            b.tick(1)?;
            if !seen.insert(t) {
                continue;
            }
            let t = functional::predicate(t, b)?;
            match (t.0.op.as_str(), t.0.args.as_slice()) {
                ("and", [x, y]) => {
                    pending.extend([x, y]);
                    continue;
                }
                ("true", []) => continue,
                ("false", []) => {
                    return Ok(Some((
                        Self {
                            domains: vec![0; n],
                            suffix: Vec::new(),
                            total: 0,
                        },
                        false,
                    )));
                }
                ("not", [eq]) if eq.0.op == "=" => {
                    let [x, y] = eq.0.args.as_slice() else {
                        return Ok(None);
                    };
                    let index = |x: &Term| {
                        names
                            .iter()
                            .position(|name| x.0.op.strip_prefix('@') == Some(name))
                    };
                    if let (Some(i), Some(j)) = (index(x), index(y))
                        && i != j
                    {
                        pairs.insert((i.min(j), i.max(j)));
                        continue;
                    }
                }
                _ => {}
            }
            unary.push(t);
        }
        let independent = pairs.is_empty();
        if pairs.len() != n * (n - 1) / 2 && !(guarded && independent) {
            return Ok(None);
        }
        let mut domains = vec![mask(1 << width) as u16; n];
        for term in unary {
            // Accept an arbitrary predicate on exactly one word. In
            // particular a slice test need not exclude a contiguous range.
            let mut stack = vec![term];
            let mut visited = HashSet::new();
            let mut source = None;
            while let Some(t) = stack.pop() {
                b.tick(1)?;
                if !visited.insert(t) {
                    continue;
                }
                if let Some(name) = t.0.op.strip_prefix('@') {
                    if source.replace(name).is_some_and(|prev| prev != name) {
                        return Ok(None);
                    }
                }
                stack.extend(&t.0.args);
            }
            let Some(i) = names.iter().position(|name| Some(name.as_str()) == source) else {
                return Ok(None);
            };
            for bit in bits(domains[i]) {
                let value = u64::from(bit.trailing_zeros());
                let inputs = BTreeMap::from([(names[i].clone(), Scalar::Bv { width, value })]);
                if !evaluate(term, &inputs, &mut HashMap::new(), b, 0)?.boolean() {
                    domains[i] ^= bit;
                }
            }
        }
        let total = if domains.contains(&0) {
            0
        } else {
            // Even 16 independent 4-bit words fit in u128.
            domains[..visible]
                .iter()
                .map(|d| u128::from(d.count_ones()))
                .product()
        };
        Ok(Some((
            Self {
                domains,
                suffix: Vec::new(),
                total,
            },
            !independent,
        )))
    }
}

// An augmenting path can move an earlier row to a different value.
// Failure proves that even this prefix has no injective assignment.
fn feasible(domains: &[u16], b: &mut Budget) -> Res<bool> {
    fn augment(
        row: usize,
        domains: &[u16],
        owners: &mut [Option<usize>; 16],
        visited: &mut u16,
        b: &mut Budget,
    ) -> Res<bool> {
        b.tick(1 + u64::from(domains[row].count_ones()))?;
        for bit in bits(domains[row]) {
            if *visited & bit != 0 {
                continue;
            }
            *visited |= bit;
            let j = bit.trailing_zeros() as usize;
            if let Some(previous) = owners[j]
                && !augment(previous, domains, owners, visited, b)?
            {
                continue;
            }
            owners[j] = Some(row);
            return Ok(true);
        }
        Ok(false)
    }
    let mut owners = [None; 16];
    for i in 0..domains.len() {
        if !augment(i, domains, &mut owners, &mut 0, b)? {
            return Ok(false);
        }
    }
    Ok(true)
}

pub(in crate::finite) fn infeasible_matching(
    formula: &Term,
    variables: &HashMap<String, Sort>,
    b: &mut Budget,
) -> Res<bool> {
    if !(2..=16).contains(&variables.len()) {
        return Ok(false);
    }
    let Some(&Sort::Bv(width @ 1..=4)) = variables.values().next() else {
        return Ok(false);
    };
    if variables.values().any(|sort| *sort != Sort::Bv(width)) {
        return Ok(false);
    }
    let root = functional::predicate(formula, b)?;
    if root.0.op != "and" {
        return Ok(false);
    }
    let mut names: Vec<_> = variables.keys().cloned().collect();
    names.sort_unstable();
    let Some((branch, true)) = Branch::parse(root, &names, width, 0, false, b)? else {
        return Ok(false);
    };
    Ok(!feasible(&branch.domains, b)?)
}

/// If `term` is a 1-bit predicate equating a selected `Bv(1)` variable `name`
/// to 0 or 1, return `(name, body_applies_when_one)` for a disjunction
/// `or(term, body)` (where `body` holds when `term` is false).
fn selector_guard<'a>(
    term: &'a Term,
    selected: &HashSet<&str>,
    b: &mut Budget,
) -> Res<Option<(&'a str, bool)>> {
    let mut neg = false;
    let mut t = functional::predicate(term, b)?;
    while t.0.op == "not" && t.0.args.len() == 1 {
        neg = !neg;
        t = functional::predicate(&t.0.args[0], b)?;
    }
    let Some((key, val)) = functional::equation(t, b)? else {
        return Ok(None);
    };
    let Some(name) = key.0.op.strip_prefix('@') else {
        return Ok(None);
    };
    let Op::Word(v) = operation(val)? else {
        return Ok(None);
    };
    if key.0.sort != Sort::Bv(1) || !selected.contains(name) {
        return Ok(None);
    }
    Ok(Some((name, (v == 0) ^ neg)))
}

fn mentions_var(term: &Term, target: &str, b: &mut Budget) -> Res<bool> {
    let mut stack = vec![term];
    let mut seen = HashSet::new();
    while let Some(t) = stack.pop() {
        b.tick(1)?;
        if !seen.insert(t) {
            continue;
        }
        if t.0.op.strip_prefix('@') == Some(target) {
            return Ok(true);
        }
        stack.extend(&t.0.args);
    }
    Ok(false)
}

/// If `term` constrains one selected `Bv(1)` variable `name` to a constant
/// Boolean value (`enable == 1`, `(_ zero_extend 31) @enable == 1`, `!enable`,
/// etc.), return `(name, allowed_mask)` where bit 0 allows `0` and bit 1 allows `1`.
fn selector_pin<'a>(
    term: &'a Term,
    selected: &HashSet<&str>,
    b: &mut Budget,
) -> Res<Option<(&'a str, u8)>> {
    let mut neg = false;
    let mut t = functional::predicate(term, b)?;
    while t.0.op == "not" && t.0.args.len() == 1 {
        neg = !neg;
        t = functional::predicate(&t.0.args[0], b)?;
    }
    if t.0.op != "=" {
        return Ok(None);
    }
    let [a, c] = t.0.args.as_slice() else {
        return Ok(None);
    };
    let unwrap_sel = |x: &'a Term| -> Option<&'a str> {
        let inner = if x.0.op.starts_with("(_ zero_extend ") {
            x.0.args.first()?
        } else {
            x
        };
        if inner.0.sort != Sort::Bv(1) {
            return None;
        }
        let name = inner.0.op.strip_prefix('@')?;
        selected.contains(name).then_some(name)
    };
    let (name, val) = if let Some(name) = unwrap_sel(a) {
        let Op::Word(v) = operation(c)? else {
            return Ok(None);
        };
        (name, v)
    } else if let Some(name) = unwrap_sel(c) {
        let Op::Word(v) = operation(a)? else {
            return Ok(None);
        };
        (name, v)
    } else {
        return Ok(None);
    };
    let mut allowed = match val {
        0 => 0b01u8,
        1 => 0b10u8,
        _ => 0b00u8,
    };
    if neg {
        allowed ^= 0b11;
    }
    Ok(Some((name, allowed)))
}

/// Recognize SV `if (sel) { A; } else { B; }` lowered as a conjunction of
/// `or(!sel, A_k)` and `or(sel, B_k)` clauses over one selected `Bv(1)` flag,
/// optionally with unit equalities pinning `sel` (e.g. `enable == 1`).
fn split_guarded_conjunction(
    root: &Term,
    selected: &HashSet<&str>,
    b: &mut Budget,
) -> Res<Option<(String, Vec<Term>)>> {
    if root.0.op != "and" {
        return Ok(None);
    }
    let mut pending = vec![root];
    let mut seen = HashSet::new();
    let mut clauses = Vec::new();
    while let Some(t) = pending.pop() {
        b.tick(1)?;
        if !seen.insert(t) {
            continue;
        }
        let t = functional::predicate(t, b)?;
        match (t.0.op.as_str(), t.0.args.as_slice()) {
            ("and", [x, y]) => pending.extend([x, y]),
            ("true", []) => {}
            _ => clauses.push(t),
        }
    }
    let mut sel_name: Option<&str> = None;
    let mut allowed_mask = 0b11u8;
    let mut branch0 = Vec::new();
    let mut branch1 = Vec::new();
    let mut unguarded = Vec::new();
    for clause in clauses {
        if let ("or", [x, y]) = (clause.0.op.as_str(), clause.0.args.as_slice()) {
            let guard = if let Some(g) = selector_guard(x, selected, b)? {
                Some((g, y))
            } else {
                selector_guard(y, selected, b)?.map(|g| (g, x))
            };
            if let Some(((name, on_one), body)) = guard {
                if sel_name.replace(name).is_some_and(|prev| prev != name) {
                    return Ok(None);
                }
                if on_one {
                    branch1.push(body.clone());
                } else {
                    branch0.push(body.clone());
                }
                continue;
            }
        }
        if let Some((name, allowed)) = selector_pin(clause, selected, b)? {
            if sel_name.replace(name).is_some_and(|prev| prev != name) {
                return Ok(None);
            }
            allowed_mask &= allowed;
            continue;
        }
        unguarded.push(clause.clone());
    }
    let Some(name) = sel_name else {
        return Ok(None);
    };
    for term in unguarded.iter().chain(&branch0).chain(&branch1) {
        if mentions_var(term, name, b)? {
            return Ok(None);
        }
    }
    branch0.extend(unguarded.iter().cloned());
    branch1.extend(unguarded);
    let fold = |items: Vec<Term>, allowed: bool| {
        if !allowed {
            return crate::boolv(false);
        }
        items
            .into_iter()
            .reduce(crate::and)
            .unwrap_or_else(|| crate::boolv(true))
    };
    Ok(Some((
        name.to_owned(),
        vec![
            fold(branch0, allowed_mask & 0b01 != 0),
            fold(branch1, allowed_mask & 0b10 != 0),
        ],
    )))
}

impl Matching {
    pub(super) fn new(
        formula: &Term,
        inputs: &[Input],
        selected: &HashSet<&str>,
        b: &mut Budget,
    ) -> Res<Option<Self>> {
        if !(2..=17).contains(&inputs.len())
            || inputs.iter().any(|x| !matches!(x.sort, Sort::Bv(1..=4)))
        {
            return Ok(None);
        }
        let root = functional::predicate(formula, b)?;
        let (selector, terms) =
            if let ("ite", [guard, yes, no]) = (root.0.op.as_str(), root.0.args.as_slice()) {
                let Some((key, val)) = functional::equation(guard, b)? else {
                    return Ok(None);
                };
                let Some(name) = key.0.op.strip_prefix('@') else {
                    return Ok(None);
                };
                let Op::Word(v) = operation(val)? else {
                    return Ok(None);
                };
                if key.0.sort != Sort::Bv(1) || !selected.contains(name) {
                    return Ok(None);
                }
                // A hidden selector could give the same tuple two ranks.
                (
                    Some(name.to_owned()),
                    if v == 1 {
                        vec![no.clone(), yes.clone()]
                    } else {
                        vec![yes.clone(), no.clone()]
                    },
                )
            } else if let Some((name, branches)) = split_guarded_conjunction(root, selected, b)? {
                (Some(name), branches)
            } else {
                (None, vec![root.clone()])
            };
        let mut rows: Vec<_> = inputs
            .iter()
            .filter(|x| Some(&x.name) != selector.as_ref())
            .collect();
        let Sort::Bv(width) = rows[0].sort else {
            return Ok(None);
        };
        if rows.len() < 2
            || rows.len() > (1 << width)
            || rows.iter().any(|r| r.sort != Sort::Bv(width))
        {
            return Ok(None);
        }
        let slots = 1usize << (1 << width);

        rows.sort_by_key(|r| !selected.contains(r.name.as_str()));
        let visible = selected.len() - usize::from(selector.is_some());
        let names: Vec<_> = rows.into_iter().map(|r| r.name.clone()).collect();
        let mut branches = Vec::new();
        let mut nodes = 0;
        for term in &terms {
            let Some((mut branch, injective)) =
                Branch::parse(term, &names, width, visible, selector.is_some(), b)?
            else {
                return Ok(None);
            };
            if injective {
                nodes += slots;
                if nodes > b.limits.max_terms || nodes + 2 > b.limits.max_clauses {
                    return Ok(None);
                }
                b.tick(slots as u64)?;
                branch.suffix = vec![UNSEEN; slots];
            }
            branches.push(branch);
        }
        if branches.iter().all(|br| br.suffix.is_empty()) {
            return Ok(None);
        }
        let mut total = BigUint::ZERO;
        for branch in &mut branches {
            if !branch.suffix.is_empty() {
                branch.total =
                    u128::from(count(&branch.domains, visible, 0, &mut branch.suffix, b)?);
            }
            total += branch.total;
        }
        Ok(Some(Self {
            width,
            names,
            visible,
            selector,
            branches,
            total,
        }))
    }

    pub(super) fn storage(&self) -> (usize, usize) {
        let nodes = self
            .branches
            .iter()
            .map(|br| br.suffix.len())
            .sum::<usize>();
        (nodes, nodes + self.total.bits().div_ceil(64) as usize)
    }

    pub(super) fn unrank(&self, rank: &BigUint) -> BTreeMap<String, Scalar> {
        let mut rank = u128::try_from(rank).expect("at most 65 bits");
        let mut model = BTreeMap::new();
        let index = usize::from(rank >= self.branches[0].total);
        if index == 1 {
            rank -= self.branches[0].total;
        }
        if let Some(name) = &self.selector {
            model.insert(
                name.clone(),
                Scalar::Bv {
                    width: 1,
                    value: index as u64,
                },
            );
        }
        let branch = &self.branches[index];
        let mut used = 0u16;
        for (i, name) in self.names.iter().enumerate() {
            let domain = branch.domains[i];
            let bit = if branch.suffix.is_empty() {
                let size = u128::from(domain.count_ones());
                let digit = if i < self.visible { rank % size } else { 0 };
                rank /= size;
                bits(domain).nth(digit as usize).unwrap()
            } else {
                // For a hidden row this stops at the same first witness
                // as count(), before any unvisited suffix.
                let bit = bits(domain & !used)
                    .find(|bit| {
                        let ways = branch.suffix[(used | bit) as usize];
                        debug_assert_ne!(ways, UNSEEN);
                        if rank < u128::from(ways) {
                            return true;
                        }
                        rank -= u128::from(ways);
                        false
                    })
                    .expect("valid matching rank");
                used |= bit;
                bit
            };
            model.insert(
                name.clone(),
                Scalar::Bv {
                    width: self.width,
                    value: u64::from(bit.trailing_zeros()),
                },
            );
        }
        model
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{and, boolv, bv, eq, ite, node, not, var};

    #[test]
    fn augmenting_paths_agree_with_every_three_row_graph() {
        let mut budget = Budget {
            limits: Limits::default(),
            start: Instant::now(),
            work: 0,
            time_check_in: 0,
        };
        for graph in 0..4096u16 {
            let [a, b, c] = [graph & 15, (graph >> 4) & 15, graph >> 8];
            let expected = bits(a).any(|x| bits(b & !x).any(|y| c & !(x | y) != 0));
            assert_eq!(feasible(&[a, b, c], &mut budget).unwrap(), expected);
        }
    }

    #[test]
    fn every_projected_rank_matches_brute_force() {
        let vars = ["a", "b", "c"].map(|s| var(s.into(), Sort::Bv(2)));
        let enable = var("switch".into(), Sort::Bv(1));
        let mut active = boolv(true);
        for (i, x) in vars.iter().enumerate() {
            for y in &vars[..i] {
                active = and(active, not(eq(x.clone(), y.clone())));
            }
            active = and(active, not(eq(x.clone(), bv(2, i as u64))));
        }
        let low = node(Sort::Bv(1), "(_ extract 0 0)", vec![vars[1].clone()]);
        active = and(active, eq(low, bv(1, 0)));
        let idle = eq(vars[0].clone(), bv(2, 0));
        let choice = ite(eq(enable.clone(), bv(1, 0)), active.clone(), idle);
        let wrapped = not(eq(ite(choice, bv(1, 1), bv(1, 0)), bv(1, 0)));
        // The switch may be hidden. Then the two sets can overlap, so
        // adding their projected counts would be unsound.
        for (formula, guarded) in [(&active, false), (&wrapped, true)] {
            for mask in 0..if guarded { 16 } else { 8 } {
                let fields = [
                    vars[0].clone(),
                    vars[1].clone(),
                    vars[2].clone(),
                    enable.clone(),
                ];
                let projection: Env = fields
                    .iter()
                    .enumerate()
                    .filter(|(i, _)| mask & (1 << i) != 0)
                    .map(|(i, x)| (format!("out{i}"), x.clone()))
                    .collect();
                let sampler = UniformSampler::new(formula, &projection, Limits::default()).unwrap();
                assert_eq!(
                    matches!(sampler.plan.as_ref(), Plan::Matching(_)),
                    !guarded || mask & 8 != 0
                );
                let mut expected = HashSet::new();
                for code in 0..128u64 {
                    let [a, b, c, s] = [code & 3, (code >> 2) & 3, (code >> 4) & 3, code >> 6];
                    let valid = if guarded && s == 1 {
                        a == 0
                    } else {
                        a != 0 && b % 2 == 0 && c != 2 && a != b && b != c && c != a
                    };
                    if valid {
                        expected.insert(
                            [a, b, c, s]
                                .into_iter()
                                .enumerate()
                                .filter(|(i, _)| mask & (1 << i) != 0)
                                .map(|(_, x)| x)
                                .collect::<Vec<_>>(),
                        );
                    }
                }
                assert_eq!(sampler.count(), &BigUint::from(expected.len()));
                for i in 0..expected.len() {
                    let m = sampler.model_at(&i.into()).unwrap();
                    assert!(m.original_formula_validated);
                    assert!(
                        expected.remove(
                            &m.context_values
                                .values()
                                .map(Scalar::word)
                                .collect::<Vec<_>>()
                        )
                    );
                }
            }
        }
    }

    #[test]
    fn reject_incomplete_graphs_and_respect_table_limit() {
        let [x, y, z] = ["x", "y", "z"].map(|s| var(s.into(), Sort::Bv(3)));
        let vars = Env::from([
            ("a".into(), x.clone()),
            ("b".into(), y.clone()),
            ("c".into(), z.clone()),
        ]);
        let neq = |a: &Term, b: &Term| not(eq(a.clone(), b.clone()));
        let partial = and(neq(&x, &y), neq(&y, &z));
        let full = and(partial.clone(), neq(&x, &z));
        let full = and(full, and(neq(&x, &bv(3, 0)), neq(&y, &bv(3, 1))));
        let cross = and(full.clone(), node(Sort::Bool, "bvult", vec![x, z]));
        for (f, terms) in [(&partial, 1000), (&cross, 1000), (&full, 255), (&full, 256)] {
            let sampler = UniformSampler::new(
                f,
                &vars,
                Limits {
                    max_terms: terms,
                    ..Limits::default()
                },
            )
            .unwrap();
            assert_eq!(
                matches!(sampler.plan.as_ref(), Plan::Matching(_)),
                terms == 256
            );
        }
    }

    #[test]
    fn sv_guarded_conjunction_hits_matching_plan() {
        let vars = ["a", "b", "c"].map(|s| var(s.into(), Sort::Bv(2)));
        let enable = var("enable".into(), Sort::Bv(1));
        let truth = |t: Term| not(eq(t, bv(1, 0)));
        let as_bv1 = |p: Term| ite(p, bv(1, 1), bv(1, 0));
        let implies = |cond: Term, body: Term| {
            node(
                Sort::Bool,
                "or",
                vec![truth(as_bv1(not(truth(cond)))), truth(as_bv1(body))],
            )
        };
        let mut active = boolv(true);
        for (i, x) in vars.iter().enumerate() {
            for y in &vars[..i] {
                active = and(active, not(eq(x.clone(), y.clone())));
            }
            active = and(active, not(eq(x.clone(), bv(2, i as u64))));
        }
        let idle = and(
            eq(vars[0].clone(), bv(2, 0)),
            and(eq(vars[1].clone(), bv(2, 0)), eq(vars[2].clone(), bv(2, 0))),
        );
        // SV `if (enable) { active } else { idle }` lowers to
        // `(!enable || active) && (enable || idle)`.
        let formula = and(
            implies(enable.clone(), active),
            implies(as_bv1(not(truth(enable.clone()))), idle),
        );
        let projection = Env::from([
            ("enable".into(), enable.clone()),
            ("a".into(), vars[0].clone()),
            ("b".into(), vars[1].clone()),
            ("c".into(), vars[2].clone()),
        ]);
        let sampler = UniformSampler::new(&formula, &projection, Limits::default()).unwrap();
        assert!(matches!(sampler.plan.as_ref(), Plan::Matching(_)));
        // active has 11 derangement-like injections of 3 into 4 where a!=0, b!=1, c!=2; idle has 1.
        let mut expected = 1u64;
        for a in 0..4u64 {
            for b in 0..4u64 {
                for c in 0..4u64 {
                    if a != 0 && b != 1 && c != 2 && a != b && b != c && a != c {
                        expected += 1;
                    }
                }
            }
        }
        assert_eq!(sampler.count(), &BigUint::from(expected));
        for i in 0..expected {
            let model = sampler.model_at(&i.into()).unwrap();
            assert!(model.original_formula_validated);
        }

        // Pinning `enable == 1` via 32-bit zero-extension (as SV inline
        // `with { enable == 1; }` lowers) still hits Plan::Matching directly.
        let zext_en = node(Sort::Bv(32), "(_ zero_extend 31)", vec![enable]);
        let pinned = and(formula, eq(zext_en, bv(32, 1)));
        let pinned_sampler = UniformSampler::new(&pinned, &projection, Limits::default()).unwrap();
        assert!(matches!(pinned_sampler.plan.as_ref(), Plan::Matching(_)));
        assert_eq!(pinned_sampler.count(), &BigUint::from(expected - 1));
        for i in 0..(expected - 1) {
            let model = pinned_sampler.model_at(&i.into()).unwrap();
            assert!(model.original_formula_validated);
            assert_eq!(model.context_values["enable"].word(), 1);
        }
    }
}
