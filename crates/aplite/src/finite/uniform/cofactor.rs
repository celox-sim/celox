//! Disjoint cofactor splitting on a small-domain projected bit-vector factor.
//!
//! When a formula contains a variable-by-variable multiplication (`bvmul`) and
//! one operand depends only on a single projected bit-vector variable whose
//! mandatory constraints restrict it to at most a few values, branching on
//! that variable turns the multiplication into constant scaling or shifts in
//! each branch. Because the split variable is projected, distinct values
//! produce strictly disjoint projected tuple sets, so exact model counts add.
use super::*;
use crate::{boolv, bv, node, not};
use std::collections::BTreeSet;

/// Maximum number of cofactor branches explored across one compilation.
pub(super) const MAX_CASES: usize = 16;

struct Case {
    value: u64,
    plan: Plan,
    derived: cache::FrozenDerived,
}

pub(super) struct Cases {
    name: String,
    width: u32,
    cases: Vec<Case>,
    nodes: usize,
    words: usize,
    pub(super) total: BigUint,
}

impl Cases {
    pub(super) fn storage(&self) -> (usize, usize) {
        (self.nodes, self.words)
    }

    pub(super) fn unrank(&self, rank: &BigUint, b: &mut Budget) -> Res<BTreeMap<String, Scalar>> {
        debug_assert!(rank < &self.total);
        let mut remaining = rank.clone();
        for branch in &self.cases {
            let count = branch.plan.count();
            if &remaining < count {
                let mut model = branch.plan.unrank(&remaining, b)?;
                model.insert(
                    self.name.clone(),
                    Scalar::Bv {
                        width: self.width,
                        value: branch.value,
                    },
                );
                for (name, rhs) in branch.derived.thaw() {
                    let value = evaluate(&rhs, &model, &mut HashMap::new(), b, 0)?;
                    model.insert(name, value);
                }
                return Ok(model);
            }
            remaining -= count;
        }
        unreachable!("uniform cofactor rank out of range")
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Deps<'a> {
    Const,
    One(&'a str),
    Many,
}

impl<'a> Deps<'a> {
    fn join(self, other: Self) -> Self {
        match (self, other) {
            (Self::Const, x) | (x, Self::Const) => x,
            (Self::One(a), Self::One(b)) if a == b => Self::One(a),
            _ => Self::Many,
        }
    }
}

struct Domain {
    width: u32,
    lo: u64,
    hi: u64,
    empty: bool,
    values: Option<BTreeSet<u64>>,
    excluded: BTreeSet<u64>,
}

impl Domain {
    fn new(width: u32) -> Self {
        Self {
            width,
            lo: 0,
            hi: mask(width),
            empty: false,
            values: None,
            excluded: BTreeSet::new(),
        }
    }

    fn set_min(&mut self, value: u64) {
        if value > self.hi {
            self.empty = true;
        } else if value > self.lo {
            self.lo = value;
        }
    }

    fn set_max(&mut self, value: u64) {
        if value < self.lo {
            self.empty = true;
        } else if value < self.hi {
            self.hi = value;
        }
    }

    fn intersect_set(&mut self, set: BTreeSet<u64>) {
        if self.empty {
            return;
        }
        match &mut self.values {
            Some(existing) => existing.retain(|v| set.contains(v)),
            None => self.values = Some(set),
        }
        if self.values.as_ref().is_some_and(BTreeSet::is_empty) {
            self.empty = true;
        }
    }

    fn candidates(&self, cap: usize) -> Option<Vec<u64>> {
        if self.empty || self.lo > self.hi {
            return Some(Vec::new());
        }
        if let Some(set) = &self.values {
            let out: Vec<u64> = set
                .iter()
                .copied()
                .filter(|&v| v >= self.lo && v <= self.hi && !self.excluded.contains(&v))
                .collect();
            return (out.len() <= cap).then_some(out);
        }
        let span = u128::from(self.hi) - u128::from(self.lo) + 1;
        if span > cap as u128 + self.excluded.len() as u128 {
            return None;
        }
        let mut out = Vec::new();
        for v in self.lo..=self.hi {
            if !self.excluded.contains(&v) {
                out.push(v);
                if out.len() > cap {
                    return None;
                }
            }
        }
        Some(out)
    }
}

/// Unwrap optional zero/sign extension over a bit-vector variable.
/// Returns `(var_name, var_width, kind)` where `kind` is `0` (none), `1` (zext), `2` (sext).
fn extended_var(t: &Term) -> Option<(&str, u32, u8)> {
    match t.0.op.as_str() {
        op if op.starts_with("(_ zero_extend ") => {
            let child = &t.0.args[0];
            let Sort::Bv(w) = child.0.sort else {
                return None;
            };
            Some((child.0.op.strip_prefix('@')?, w, 1))
        }
        op if op.starts_with("(_ sign_extend ") => {
            let child = &t.0.args[0];
            let Sort::Bv(w) = child.0.sort else {
                return None;
            };
            Some((child.0.op.strip_prefix('@')?, w, 2))
        }
        op => {
            let Sort::Bv(w) = t.0.sort else {
                return None;
            };
            Some((op.strip_prefix('@')?, w, 0))
        }
    }
}

fn sign_extend_value(value: u64, from: u32, to: u32) -> u64 {
    let masked = value & mask(from);
    if from < to && (masked & (1u64 << (from - 1))) != 0 {
        (masked | !mask(from)) & mask(to)
    } else {
        masked
    }
}

/// Match `(= expr const)` or `(= const expr)` on a variable (optionally extended).
/// Returns `Some((name, Some(val)))` if satisfiable for a unique `val`,
/// `Some((name, None))` if the constant cannot be produced by the extension (contradiction),
/// or `None` if not of this shape.
fn var_eq_const(t: &Term) -> Res<Option<(&str, Option<u64>)>> {
    if t.0.op != "=" || t.0.args.len() != 2 {
        return Ok(None);
    }
    let Sort::Bv(out_w) = t.0.args[0].0.sort else {
        return Ok(None);
    };
    let [a, b] = t.0.args.as_slice() else {
        return Ok(None);
    };
    let (expr, k) = match (operation(a)?, operation(b)?) {
        (_, Op::Word(k)) => (a, k),
        (Op::Word(k), _) => (b, k),
        _ => return Ok(None),
    };
    let Some((name, w, ext)) = extended_var(expr) else {
        return Ok(None);
    };
    let matched = match ext {
        0 => Some(k & mask(w)),
        1 => (k <= mask(w)).then_some(k),
        2 => {
            let low = k & mask(w);
            (sign_extend_value(low, w, out_w) == k).then_some(low)
        }
        _ => unreachable!(),
    };
    Ok(Some((name, matched)))
}

/// Apply an unsigned/non-negative comparison bound on `var` or `zext(var)`.
fn record_comparison(t: &Term, domains: &mut HashMap<&str, Domain>) -> Res<()> {
    let [a, b] = t.0.args.as_slice() else {
        return Ok(());
    };
    let Sort::Bv(cmp_w) = a.0.sort else {
        return Ok(());
    };
    let (expr, k, lower) = match (operation(a)?, operation(b)?) {
        (_, Op::Word(k)) => (a, k, false),
        (Op::Word(k), _) => (b, k, true),
        _ => return Ok(()),
    };
    let Some((name, w, ext)) = extended_var(expr) else {
        return Ok(());
    };
    // Only exact variable or zero-extended unsigned variable.
    if ext == 2 {
        return Ok(());
    }
    let Some(dom) = domains.get_mut(name) else {
        return Ok(());
    };
    let (signed, strict) = match t.0.op.as_str() {
        "bvule" => (false, false),
        "bvult" => (false, true),
        "bvsle" => (true, false),
        "bvslt" => (true, true),
        _ => return Ok(()),
    };
    if signed {
        // Only apply signed bounds when `expr` is strictly non-negative
        // (zero-extended from a strictly narrower width).
        if ext != 1 || cmp_w <= w {
            return Ok(());
        }
        let neg = (k & (1u64 << (cmp_w - 1))) != 0;
        if neg {
            if !lower {
                // zext(v) <= negative or < negative is impossible.
                dom.empty = true;
            }
            return Ok(());
        }
    }
    if lower {
        // k <= v  or  k < v
        if strict {
            match k.checked_add(1) {
                Some(lo) if lo <= mask(w) => dom.set_min(lo),
                _ => dom.empty = true,
            }
        } else if k <= mask(w) {
            dom.set_min(k);
        } else {
            dom.empty = true;
        }
    } else {
        // v <= k  or  v < k
        if strict {
            if k == 0 {
                dom.empty = true;
            } else {
                dom.set_max((k - 1).min(mask(w)));
            }
        } else {
            dom.set_max(k.min(mask(w)));
        }
    }
    Ok(())
}

/// Extract a small finite value set from a disjunction of equalities/ranges on one variable.
fn extract_disjunction_domain<'a>(
    t: &'a Term,
    cap: usize,
    b: &mut Budget,
) -> Res<Option<(&'a str, BTreeSet<u64>)>> {
    let mut pending = vec![t];
    let mut seen = HashSet::new();
    let mut target: Option<&'a str> = None;
    let mut values = BTreeSet::new();
    while let Some(node) = pending.pop() {
        b.tick(1)?;
        let node = functional::predicate(node, b)?;
        if !seen.insert(std::rc::Rc::as_ptr(&node.0)) {
            continue;
        }
        match node.0.op.as_str() {
            "false" => continue,
            "or" => {
                pending.extend(node.0.args.iter().rev());
            }
            "=" => {
                let Some((name, val)) = var_eq_const(node)? else {
                    return Ok(None);
                };
                if let Some(prev) = target
                    && prev != name
                {
                    return Ok(None);
                }
                target = Some(name);
                if let Some(v) = val {
                    values.insert(v);
                    if values.len() > cap {
                        return Ok(None);
                    }
                }
            }
            "and" => {
                // Handle SV `inside {[lo:hi], ...}` range disjuncts.
                let mut sub_pending = vec![node];
                let mut sub_seen = HashSet::new();
                let mut range_var: Option<(&'a str, u32)> = None;
                let mut lo = 0u64;
                let mut hi = u64::MAX;
                let mut empty = false;
                while let Some(sub) = sub_pending.pop() {
                    b.tick(1)?;
                    let sub = functional::predicate(sub, b)?;
                    if !sub_seen.insert(std::rc::Rc::as_ptr(&sub.0)) {
                        continue;
                    }
                    if sub.0.op == "and" {
                        sub_pending.extend(sub.0.args.iter().rev());
                        continue;
                    }
                    let [a, c] = sub.0.args.as_slice() else {
                        return Ok(None);
                    };
                    if !matches!(sub.0.op.as_str(), "bvule" | "bvult") {
                        return Ok(None);
                    }
                    let (expr, k, is_lower) = match (operation(a)?, operation(c)?) {
                        (_, Op::Word(k)) => (a, k, false),
                        (Op::Word(k), _) => (c, k, true),
                        _ => return Ok(None),
                    };
                    let Some((name, w, ext)) = extended_var(expr) else {
                        return Ok(None);
                    };
                    if ext == 2 {
                        return Ok(None);
                    }
                    if let Some((prev, _)) = range_var
                        && prev != name
                    {
                        return Ok(None);
                    }
                    if range_var.is_none() {
                        range_var = Some((name, w));
                        hi = mask(w);
                    }
                    let strict = sub.0.op == "bvult";
                    if is_lower {
                        if strict {
                            match k.checked_add(1) {
                                Some(v) if v <= mask(w) => lo = lo.max(v),
                                _ => empty = true,
                            }
                        } else if k <= mask(w) {
                            lo = lo.max(k);
                        } else {
                            empty = true;
                        }
                    } else if strict {
                        if k == 0 {
                            empty = true;
                        } else {
                            hi = hi.min((k - 1).min(mask(w)));
                        }
                    } else {
                        hi = hi.min(k.min(mask(w)));
                    }
                }
                let Some((name, _)) = range_var else {
                    return Ok(None);
                };
                if let Some(prev) = target
                    && prev != name
                {
                    return Ok(None);
                }
                target = Some(name);
                if !empty && lo <= hi {
                    if u128::from(hi) - u128::from(lo) + 1 > cap as u128 {
                        return Ok(None);
                    }
                    for v in lo..=hi {
                        values.insert(v);
                        if values.len() > cap {
                            return Ok(None);
                        }
                    }
                }
            }
            _ => return Ok(None),
        }
    }
    Ok(target.map(|name| (name, values)))
}

/// Extract a small finite value set from a De Morgan disjunction
/// `not(and(not(= v K0), not(= v K1), ...))` (used by SV enum/inside lowerings).
fn extract_demorgan_domain<'a>(
    t: &'a Term,
    cap: usize,
    b: &mut Budget,
) -> Res<Option<(&'a str, BTreeSet<u64>)>> {
    let mut pending = vec![t];
    let mut seen = HashSet::new();
    let mut target: Option<&'a str> = None;
    let mut values = BTreeSet::new();
    while let Some(node) = pending.pop() {
        b.tick(1)?;
        let node = functional::predicate(node, b)?;
        if !seen.insert(std::rc::Rc::as_ptr(&node.0)) {
            continue;
        }
        match node.0.op.as_str() {
            "true" => continue,
            "and" => pending.extend(node.0.args.iter().rev()),
            "not" if node.0.args.len() == 1 => {
                let inner = functional::predicate(&node.0.args[0], b)?;
                let Some((name, val)) = var_eq_const(inner)? else {
                    return Ok(None);
                };
                if let Some(prev) = target
                    && prev != name
                {
                    return Ok(None);
                }
                target = Some(name);
                if let Some(v) = val {
                    values.insert(v);
                    if values.len() > cap {
                        return Ok(None);
                    }
                }
            }
            _ => return Ok(None),
        }
    }
    Ok(target.map(|name| (name, values)))
}

/// Find all variables that are the sole variable of an operand of a non-constant `bvmul`.
fn find_mul_factors<'a>(formula: &'a Term, b: &mut Budget) -> Res<HashSet<&'a str>> {
    let mut deps = HashMap::<*const crate::Node, Deps<'a>>::new();
    let mut factors = HashSet::new();
    let mut stack = vec![(formula, false)];
    while let Some((t, ready)) = stack.pop() {
        b.tick(1)?;
        let ptr = std::rc::Rc::as_ptr(&t.0);
        if deps.contains_key(&ptr) {
            continue;
        }
        if t.0.args.is_empty() {
            let d = match t.0.op.strip_prefix('@') {
                Some(name) => Deps::One(name),
                None => Deps::Const,
            };
            deps.insert(ptr, d);
        } else if ready {
            let mut combined = Deps::Const;
            for arg in &t.0.args {
                combined = combined.join(deps[&std::rc::Rc::as_ptr(&arg.0)]);
            }
            if t.0.op == "bvmul" && t.0.args.len() == 2 {
                let d0 = deps[&std::rc::Rc::as_ptr(&t.0.args[0].0)];
                let d1 = deps[&std::rc::Rc::as_ptr(&t.0.args[1].0)];
                if d0 != Deps::Const && d1 != Deps::Const {
                    if let Deps::One(v) = d0 {
                        factors.insert(v);
                    }
                    if let Deps::One(v) = d1 {
                        factors.insert(v);
                    }
                }
            }
            deps.insert(ptr, combined);
        } else {
            stack.push((t, true));
            for arg in t.0.args.iter().rev() {
                if !deps.contains_key(&std::rc::Rc::as_ptr(&arg.0)) {
                    stack.push((arg, false));
                }
            }
        }
    }
    Ok(factors)
}

fn pick_split<'a>(
    formula: &'a Term,
    variables: &'a HashMap<String, Sort>,
    selected: &HashSet<&str>,
    max_cases: usize,
    b: &mut Budget,
) -> Res<Option<(&'a str, u32, Vec<u64>)>> {
    if max_cases < 2 || variables.is_empty() {
        return Ok(None);
    }
    let mul_factors = find_mul_factors(formula, b)?;
    if mul_factors.is_empty() {
        return Ok(None);
    }
    let mut domains = HashMap::<&str, Domain>::new();
    for (name, sort) in variables {
        if let Sort::Bv(width) = *sort
            && selected.contains(name.as_str())
            && mul_factors.contains(name.as_str())
        {
            domains.insert(name.as_str(), Domain::new(width));
        }
    }
    if domains.is_empty() {
        return Ok(None);
    }

    let mut pending = vec![formula];
    let mut seen = HashSet::new();
    while let Some(t) = pending.pop() {
        b.tick(1)?;
        let t = functional::predicate(t, b)?;
        if !seen.insert(std::rc::Rc::as_ptr(&t.0)) {
            continue;
        }
        match t.0.op.as_str() {
            "and" => pending.extend(t.0.args.iter().rev()),
            "or" => {
                if let Some((name, set)) = extract_disjunction_domain(t, max_cases, b)?
                    && let Some(dom) = domains.get_mut(name)
                {
                    dom.intersect_set(set);
                }
            }
            "=" => {
                if let Some((name, val)) = var_eq_const(t)?
                    && let Some(dom) = domains.get_mut(name)
                {
                    match val {
                        Some(v) => {
                            dom.set_min(v);
                            dom.set_max(v);
                        }
                        None => dom.empty = true,
                    }
                }
            }
            "not" if t.0.args.len() == 1 => {
                let inner = functional::predicate(&t.0.args[0], b)?;
                if let Some((name, Some(v))) = var_eq_const(inner)?
                    && let Some(dom) = domains.get_mut(name)
                {
                    dom.excluded.insert(v);
                } else if inner.0.op == "and"
                    && let Some((name, set)) = extract_demorgan_domain(inner, max_cases, b)?
                    && let Some(dom) = domains.get_mut(name)
                {
                    dom.intersect_set(set);
                }
            }
            "bvule" | "bvult" | "bvsle" | "bvslt" => {
                record_comparison(t, &mut domains)?;
            }
            _ => {}
        }
    }

    let mut best: Option<(&'a str, u32, Vec<u64>)> = None;
    for (&name, dom) in &domains {
        let Some(values) = dom.candidates(max_cases) else {
            continue;
        };
        let Some((key, _)) = variables.get_key_value(name) else {
            continue;
        };
        let replace = match &best {
            None => true,
            Some((prev_name, _, prev_vals)) => {
                (values.len(), key.as_str()) < (prev_vals.len(), *prev_name)
            }
        };
        if replace {
            best = Some((key.as_str(), dom.width, values));
        }
    }
    Ok(best)
}

/// Substitute `target := (_ bv{value} width)` throughout `formula` and fold constants
/// and power-of-two / zero / identity bit-vector and Boolean operations.
fn substitute_and_fold(
    formula: &Term,
    target: &str,
    width: u32,
    value: u64,
    b: &mut Budget,
) -> Res<Term> {
    let replacement = bv(width, value);
    let mut memo = HashMap::<*const crate::Node, Term>::new();
    let mut stack = vec![(formula, false)];
    while let Some((t, ready)) = stack.pop() {
        b.tick(1)?;
        let ptr = std::rc::Rc::as_ptr(&t.0);
        if memo.contains_key(&ptr) {
            continue;
        }
        if memo.len() >= b.limits.max_terms {
            return Err("finite solver term budget exhausted".into());
        }
        let op = operation(t)?;
        if let Op::Variable(ref name) = op {
            let res = if name == target {
                replacement.clone()
            } else {
                t.clone()
            };
            memo.insert(ptr, res);
            continue;
        }
        if t.0.args.is_empty() {
            memo.insert(ptr, t.clone());
            continue;
        }
        if !ready {
            stack.push((t, true));
            for arg in t.0.args.iter().rev() {
                if !memo.contains_key(&std::rc::Rc::as_ptr(&arg.0)) {
                    stack.push((arg, false));
                }
            }
            continue;
        }
        let args: Vec<Term> =
            t.0.args
                .iter()
                .map(|a| memo[&std::rc::Rc::as_ptr(&a.0)].clone())
                .collect();
        let folded = fold_node(t, &op, args, b)?;
        memo.insert(ptr, folded);
    }
    Ok(memo.remove(&std::rc::Rc::as_ptr(&formula.0)).unwrap())
}

fn fold_node(orig: &Term, op: &Op, args: Vec<Term>, b: &mut Budget) -> Res<Term> {
    let as_bool = |x: &Term| match x.0.op.as_str() {
        "true" => Some(true),
        "false" => Some(false),
        _ => None,
    };
    let as_word = |x: &Term| match operation(x) {
        Ok(Op::Word(k)) => Some(k),
        _ => None,
    };
    // Constant-fold whenever every operand is a constant.
    if args
        .iter()
        .all(|x| as_bool(x).is_some() || as_word(x).is_some())
    {
        let rebuilt = node(orig.0.sort.clone(), orig.0.op.clone(), args);
        return Ok(
            match evaluate(&rebuilt, &BTreeMap::new(), &mut HashMap::new(), b, 0)? {
                Scalar::Bool(v) => boolv(v),
                Scalar::Bv { width, value } => bv(width, value),
            },
        );
    }
    let simplified = match op {
        Op::Not => {
            if args[0].0.op == "not" {
                Some(args[0].0.args[0].clone())
            } else {
                None
            }
        }
        Op::And | Op::Or => {
            let identity = matches!(op, Op::And);
            if args.iter().any(|x| as_bool(x) == Some(!identity)) {
                Some(boolv(!identity))
            } else if as_bool(&args[0]) == Some(identity) {
                Some(args[1].clone())
            } else if as_bool(&args[1]) == Some(identity) || args[0] == args[1] {
                Some(args[0].clone())
            } else {
                None
            }
        }
        Op::Implies => {
            if as_bool(&args[0]) == Some(false) || as_bool(&args[1]) == Some(true) {
                Some(boolv(true))
            } else if as_bool(&args[0]) == Some(true) {
                Some(args[1].clone())
            } else if as_bool(&args[1]) == Some(false) {
                Some(not(args[0].clone()))
            } else {
                None
            }
        }
        Op::Ite => {
            if let Some(g) = as_bool(&args[0]) {
                Some(args[if g { 1 } else { 2 }].clone())
            } else if args[1] == args[2] {
                Some(args[1].clone())
            } else {
                None
            }
        }
        Op::Eq if args[0] == args[1] => Some(boolv(true)),
        Op::Add => {
            if as_word(&args[0]) == Some(0) {
                Some(args[1].clone())
            } else if as_word(&args[1]) == Some(0) {
                Some(args[0].clone())
            } else {
                None
            }
        }
        Op::Sub => {
            if as_word(&args[1]) == Some(0) {
                Some(args[0].clone())
            } else if args[0] == args[1] {
                let Sort::Bv(w) = orig.0.sort else {
                    unreachable!()
                };
                Some(bv(w, 0))
            } else {
                None
            }
        }
        Op::BAnd => {
            let Sort::Bv(w) = orig.0.sort else {
                unreachable!()
            };
            let full = mask(w);
            if as_word(&args[0]) == Some(0) || as_word(&args[1]) == Some(0) {
                Some(bv(w, 0))
            } else if as_word(&args[0]) == Some(full) {
                Some(args[1].clone())
            } else if as_word(&args[1]) == Some(full) {
                Some(args[0].clone())
            } else {
                None
            }
        }
        Op::BOr => {
            let Sort::Bv(w) = orig.0.sort else {
                unreachable!()
            };
            let full = mask(w);
            if as_word(&args[0]) == Some(full) || as_word(&args[1]) == Some(full) {
                Some(bv(w, full))
            } else if as_word(&args[0]) == Some(0) {
                Some(args[1].clone())
            } else if as_word(&args[1]) == Some(0) {
                Some(args[0].clone())
            } else {
                None
            }
        }
        Op::BXor => {
            if as_word(&args[0]) == Some(0) {
                Some(args[1].clone())
            } else if as_word(&args[1]) == Some(0) {
                Some(args[0].clone())
            } else {
                None
            }
        }
        Op::Mul => {
            let Sort::Bv(w) = orig.0.sort else {
                unreachable!()
            };
            let (var_arg, k) = match (as_word(&args[0]), as_word(&args[1])) {
                (Some(k), None) => (&args[1], k),
                (None, Some(k)) => (&args[0], k),
                _ => return Ok(node(orig.0.sort.clone(), orig.0.op.clone(), args)),
            };
            if k == 0 {
                Some(bv(w, 0))
            } else if k == 1 {
                Some(var_arg.clone())
            } else if k.is_power_of_two() {
                Some(node(
                    Sort::Bv(w),
                    "bvshl",
                    vec![var_arg.clone(), bv(w, u64::from(k.trailing_zeros()))],
                ))
            } else {
                // Keep constant multiplier on the right so Blast::term loops over constant bits.
                Some(node(Sort::Bv(w), "bvmul", vec![var_arg.clone(), bv(w, k)]))
            }
        }
        Op::UDiv => {
            let Sort::Bv(w) = orig.0.sort else {
                unreachable!()
            };
            as_word(&args[1]).and_then(|k| {
                if k == 0 {
                    Some(bv(w, mask(w)))
                } else if k == 1 {
                    Some(args[0].clone())
                } else if k.is_power_of_two() {
                    Some(node(
                        Sort::Bv(w),
                        "bvlshr",
                        vec![args[0].clone(), bv(w, u64::from(k.trailing_zeros()))],
                    ))
                } else {
                    None
                }
            })
        }
        Op::URem => {
            let Sort::Bv(w) = orig.0.sort else {
                unreachable!()
            };
            as_word(&args[1]).and_then(|k| {
                if k == 0 {
                    Some(args[0].clone())
                } else if k == 1 {
                    Some(bv(w, 0))
                } else if k.is_power_of_two() {
                    Some(node(
                        Sort::Bv(w),
                        "bvand",
                        vec![args[0].clone(), bv(w, k - 1)],
                    ))
                } else {
                    None
                }
            })
        }
        _ => None,
    };
    Ok(simplified.unwrap_or_else(|| node(orig.0.sort.clone(), orig.0.op.clone(), args)))
}

pub(super) fn compile(
    blast: &Blast,
    formula: &Term,
    projection: &Env,
    variables: &HashMap<String, Sort>,
    selected: &HashSet<&str>,
    max_cases: usize,
    b: &mut Budget,
) -> Res<Option<Plan>> {
    let Some((name, width, values)) = pick_split(formula, variables, selected, max_cases, b)?
    else {
        return Ok(None);
    };
    let name = name.to_owned();
    if values.is_empty() {
        return Ok(Some(Plan::Cases(Box::new(Cases {
            name,
            width,
            cases: Vec::new(),
            nodes: 0,
            words: 0,
            total: BigUint::ZERO,
        }))));
    }

    let mut branch_vars = variables.clone();
    branch_vars.remove(&name);
    let mut branch_proj = Env::new();
    for (label, term) in projection {
        if term.0.op.strip_prefix('@') != Some(name.as_str()) {
            branch_proj.insert(label.clone(), term.clone());
        }
    }

    let original = b.limits.clone();
    let mut count_words = original.max_clauses;
    let mut clauses = original.max_clauses;
    let mut total_nodes = 0usize;
    let mut total_words = 0usize;
    let mut total = BigUint::ZERO;
    let mut cases = Vec::new();
    let next_max_cases = max_cases / values.len();

    for value in values {
        let sub_formula = substitute_and_fold(formula, &name, width, value, b)?;
        if sub_formula.0.op == "false" {
            continue;
        }
        if branch_vars.is_empty() {
            let sat = evaluate(&sub_formula, &BTreeMap::new(), &mut HashMap::new(), b, 0)?;
            if sat == Scalar::Bool(true) {
                total += 1u8;
                cases.push(Case {
                    value,
                    plan: Plan::Words(components::Words::unit()),
                    derived: cache::FrozenDerived::empty(),
                });
            }
            continue;
        }
        let mut local = Blast::new();
        local.lookup.source_nodes = blast.lookup.source_nodes;
        b.limits.max_clauses = clauses.min(count_words);
        let mut branch_derived = Vec::new();
        let plan = Plan::compile_with(
            &mut local,
            &sub_formula,
            &branch_proj,
            branch_vars.clone(),
            true,
            next_max_cases,
            &mut branch_derived,
            b,
        )?;
        let Some(frozen) = cache::FrozenDerived::freeze(&branch_derived, 4096) else {
            b.limits = original;
            return Ok(None);
        };
        b.limits.max_variables = b
            .limits
            .max_variables
            .checked_sub(local.vars.saturating_sub(1))
            .ok_or("finite solver variable budget exhausted")?;
        clauses = clauses
            .checked_sub(local.clauses.len().saturating_sub(1))
            .ok_or("finite solver clause budget exhausted")?;
        let (nodes, words) = plan.storage();
        b.limits.max_terms = b
            .limits
            .max_terms
            .checked_sub(nodes)
            .ok_or("uniform decision diagram node limit exceeded")?;
        count_words = count_words
            .checked_sub(words)
            .ok_or("uniform count storage limit exceeded")?;
        total_nodes += nodes;
        total_words += words;
        if plan.count() > &BigUint::ZERO {
            b.tick(1 + total.bits().div_ceil(64) + plan.count().bits().div_ceil(64))?;
            total += plan.count();
            if total.bits().div_ceil(64) as usize > count_words {
                return Err("uniform count storage limit exceeded".into());
            }
            cases.push(Case {
                value,
                plan,
                derived: frozen,
            });
        }
    }
    b.limits = original;
    total_words += total.bits().div_ceil(64) as usize;
    Ok(Some(Plan::Cases(Box::new(Cases {
        name,
        width,
        cases,
        nodes: total_nodes,
        words: total_words,
        total,
    }))))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{and, bv, eq, ite, node, not, var};

    fn sv(p: Term) -> Term {
        not(eq(ite(p, bv(1, 1), bv(1, 0)), bv(1, 0)))
    }

    fn zext(from: u32, to: u32, t: &Term) -> Term {
        node(
            Sort::Bv(to),
            format!("(_ zero_extend {})", to - from),
            vec![t.clone()],
        )
    }

    fn ule(a: Term, b: Term) -> Term {
        node(Sort::Bool, "bvule", vec![a, b])
    }

    fn or_all(terms: impl IntoIterator<Item = Term>) -> Term {
        terms
            .into_iter()
            .reduce(|a, b| node(Sort::Bool, "or", vec![a, b]))
            .unwrap()
    }

    #[test]
    fn small_domain_mul_cofactors_match_exhaustive_ranks_and_cache() {
        let x = var("x".into(), Sort::Bv(4));
        let k = var("k".into(), Sort::Bv(3));
        let y = var("y".into(), Sort::Bv(4));
        // k in {1, 2, 4}, x in 1..=6, x * k <= 12, y == x ^ k
        let k_in = or_all([1u64, 2, 4].map(|v| sv(eq(zext(3, 8, &k), bv(8, v)))));
        let mul = node(Sort::Bv(8), "bvmul", vec![zext(4, 8, &x), zext(3, 8, &k)]);
        let formula = [
            sv(ule(bv(4, 1), x.clone())),
            sv(ule(x.clone(), bv(4, 6))),
            sv(k_in),
            sv(ule(mul, bv(8, 12))),
            sv(eq(
                y.clone(),
                node(Sort::Bv(4), "bvxor", vec![x.clone(), zext(3, 4, &k)]),
            )),
        ]
        .into_iter()
        .reduce(and)
        .unwrap();
        let env = Env::from([("x".into(), x), ("k".into(), k), ("y".into(), y)]);
        let mut expected = HashSet::new();
        for vk in [1u64, 2, 4] {
            for vx in 1..=6u64 {
                if vx * vk <= 12 {
                    expected.insert((vx, vk, vx ^ vk));
                }
            }
        }
        let mut cache = UniformCache::default();
        let first = cache.prepare(&formula, &env, &Limits::default()).unwrap();
        assert!(matches!(first.plan.as_ref(), Plan::Cases(_)));
        let hit = cache.prepare(&formula, &env, &Limits::default()).unwrap();
        assert!(Arc::ptr_eq(&first.plan, &hit.plan));
        assert_eq!(hit.count(), &BigUint::from(expected.len()));
        let mut seen = HashSet::new();
        for rank in 0..expected.len() {
            let m = hit.model_at(&rank.into()).unwrap();
            assert!(m.original_formula_validated);
            let tuple = (
                m.context_values["x"].word(),
                m.context_values["k"].word(),
                m.context_values["y"].word(),
            );
            assert!(expected.contains(&tuple));
            assert!(seen.insert(tuple));
        }
    }

    #[test]
    fn hidden_small_factor_is_not_summed_as_disjoint_cases() {
        // Hidden k in {1, 2}, x in 1..=4, p == x * k.
        // Projected (x, p) has overlap only if same (x, p), actually project ONLY p!
        // With k in {1, 2} and x in {2, 4}: p = 4 is achieved by BOTH (x=4,k=1) and (x=2,k=2).
        let x = var("x".into(), Sort::Bv(4));
        let k = var("k".into(), Sort::Bv(3));
        let p = var("p".into(), Sort::Bv(6));
        let formula = [
            or_all([2u64, 4].map(|v| eq(x.clone(), bv(4, v)))),
            or_all([1u64, 2].map(|v| eq(k.clone(), bv(3, v)))),
            eq(
                p.clone(),
                node(Sort::Bv(6), "bvmul", vec![zext(4, 6, &x), zext(3, 6, &k)]),
            ),
        ]
        .into_iter()
        .reduce(and)
        .unwrap();
        let env = Env::from([("p".into(), p)]);
        let sampler = UniformSampler::new(&formula, &env, Limits::default()).unwrap();
        // Distinct p values are {2, 4, 8} => count must be 3, NOT 4!
        assert!(!matches!(sampler.plan.as_ref(), Plan::Cases(_)));
        assert_eq!(sampler.count(), &BigUint::from(3u8));
    }

    #[test]
    fn axi4_4kb_boundary_with_bvmul_matches_exact_count() {
        let addr_lo = var("addr_lo".into(), Sort::Bv(12));
        let burst_length = var("burst_length".into(), Sort::Bv(9));
        let burst_size = var("burst_size".into(), Sort::Bv(6));
        let bs_in = or_all([1u64, 2, 4, 8, 16, 32].map(|v| eq(burst_size.clone(), bv(6, v))));
        let mask_4k = node(
            Sort::Bv(13),
            "bvsub",
            vec![bv(13, 0x1000), zext(6, 13, &burst_size)],
        );
        let boundary = ule(
            node(
                Sort::Bv(15),
                "bvadd",
                vec![
                    zext(
                        13,
                        15,
                        &node(Sort::Bv(13), "bvand", vec![zext(12, 13, &addr_lo), mask_4k]),
                    ),
                    node(
                        Sort::Bv(15),
                        "bvmul",
                        vec![zext(9, 15, &burst_length), zext(6, 15, &burst_size)],
                    ),
                ],
            ),
            bv(15, 4096),
        );
        let formula = [
            sv(ule(bv(9, 1), burst_length.clone())),
            sv(ule(burst_length.clone(), bv(9, 256))),
            sv(bs_in),
            sv(boundary),
        ]
        .into_iter()
        .reduce(and)
        .unwrap();
        let env = Env::from([
            ("addr_lo".into(), addr_lo),
            ("burst_length".into(), burst_length),
            ("burst_size".into(), burst_size),
        ]);
        let sampler = UniformSampler::new(&formula, &env, Limits::default()).unwrap();
        assert!(matches!(sampler.plan.as_ref(), Plan::Cases(_)));
        assert_eq!(sampler.count(), &BigUint::from(4_495_232u64));
        for rank in [
            BigUint::ZERO,
            BigUint::from(123_456u64),
            sampler.count() - 1u8,
        ] {
            let m = sampler.model_at(&rank).unwrap();
            assert!(m.original_formula_validated);
        }
    }
}
