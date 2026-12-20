//! Distribution of one SystemVerilog solve. Search may decide feasibility,
//! but its witnesses never supply a random field.
use super::*;
use aplite::{Outcome, UniformSampler};
use num_bigint::BigUint;
use std::collections::{BTreeMap, BTreeSet};

#[cfg(test)]
mod size_tests;

pub(super) type Distribution = Vec<(Term, BigUint)>;

// A cycle with only unary predicates and unconstrained copies is independent
// of every remaining choice. Project the component out instead of embedding
// a different selected value in the formula on every draw.
pub(super) fn free_copies(
    name: &str,
    variable: &Term,
    active: &[(usize, Handle, &Field)],
    constrained: &[(&Term, BTreeSet<String>)],
) -> Option<Vec<String>> {
    let mut copies = Vec::new();
    for &(predicate, ref names) in constrained {
        if names.len() <= 1 || !names.contains(name) {
            continue;
        }
        if names.len() != 2 {
            return None;
        }
        let other = names.iter().find(|n| *n != name)?;
        let index = other.parse::<usize>().ok()?;
        let (_, _, field) = active.iter().find(|(i, ..)| *i == index)?;
        if field.cyclic
            || !field.domain.is_empty()
            || variable.0.sort != Sort::Bv(field.width)
            || constrained
                .iter()
                .filter(|(_, ns)| ns.contains(other))
                .count()
                != 1
        {
            return None;
        }
        let copy = var(other.clone(), Sort::Bv(field.width));
        let equal = |a: &Term, b: &Term| truth(boolean(eq(a.clone(), b.clone())));
        if *predicate != equal(variable, &copy) && *predicate != equal(&copy, variable) {
            return None;
        }
        copies.push(other.clone());
    }
    Some(copies)
}

fn feasible(formula: &Term, limits: &Limits) -> Result<bool, String> {
    let result = solve_seeded(formula, &Env::new(), limits.clone(), 0);
    match result.verdict {
        Verdict::Sat => Ok(true),
        Verdict::Unsat => Ok(false),
        Verdict::Unknown => Err(result
            .reason
            .unwrap_or_else(|| "undecided constraint".into())),
    }
}

fn fix(formula: &mut Term, projection: &Env, outcome: &Outcome) {
    for (name, term) in projection {
        let Scalar::Bv { value, width } = outcome.context_values[name] else {
            unreachable!("SV solver variables are bit vectors")
        };
        *formula = and(formula.clone(), eq(term.clone(), bv(width, value)));
    }
}

// Weight applies to the entire item even if only part of a range remains
// feasible (IEEE 1800-2023 18.5.3). Overlapping items retain their weights.
// Remove infeasible items before drawing, so their probability is redistributed
// among the others in proportion to their weights.
fn choose_item(
    formula: &Term,
    items: &Distribution,
    limits: &Limits,
    next: &mut impl FnMut() -> u64,
) -> Result<Option<Term>, String> {
    let mut eligible = Vec::new();
    let mut total = BigUint::ZERO;
    for (predicate, weight) in items {
        if *weight != BigUint::ZERO && feasible(&and(formula.clone(), predicate.clone()), limits)? {
            total += weight;
            eligible.push((predicate, weight));
        }
    }
    if eligible.is_empty() {
        return Ok(None); // Membership itself decides UNSAT or an inactive guard.
    }
    if eligible.len() == 1 {
        return Ok(Some(eligible[0].0.clone()));
    }
    let bits = (&total - 1u8).bits() as usize;
    for _ in 0..128 {
        let mut point = BigUint::ZERO;
        for offset in (0..bits).step_by(64) {
            let mask = u64::MAX >> (64 - (bits - offset).min(64));
            point += BigUint::from(next() & mask) << offset;
        }
        for &(predicate, weight) in &eligible {
            if point < *weight {
                return Ok(Some(predicate.clone()));
            }
            point -= weight;
        }
    }
    Err("distribution rank draw exhausted".into())
}

// A constraint foreach contributes a conjunction carried through a one-bit
// value. Split it at the same boundaries as a list of separate constraints.
fn conjuncts(formula: &Term) -> Vec<Term> {
    let mut pending = vec![formula];
    let mut seen = fxhash::FxHashSet::default();
    let mut result = Vec::new();
    while let Some(term) = pending.pop() {
        if !seen.insert(std::rc::Rc::as_ptr(&term.0)) {
            continue;
        }
        if term.0.op == "and" {
            pending.extend(&term.0.args);
        } else if term.0.op == "not"
            && let [test] = term.0.args.as_slice()
            && test.0.op == "="
            && let [value, zero] = test.0.args.as_slice()
            && value.0.op == "ite"
            && let [condition, yes, no] = value.0.args.as_slice()
            && zero == no
            && *yes == bv(1, 1)
            && *no == bv(1, 0)
        {
            pending.push(condition);
        } else {
            result.push(term.clone());
        }
    }
    result
}

// Connect constraints and distributions by every variable they read,
// including guards and hidden variables. The index of each distribution
// identifies the component to update after selecting an item.
fn components(formula: &Term, items: &[Distribution]) -> (Vec<Term>, Vec<usize>) {
    let clauses = conjuncts(formula);
    // A selector fixed by an earlier solve-before stage or by a hard
    // equality is a constant for these checks. Keep its pin in every
    // component using it, without joining all the guarded elements.
    let mut pinned = BTreeMap::new();
    for clause in &clauses {
        if clause.0.op == "="
            && let [left, right] = clause.0.args.as_slice()
        {
            for (variable, value) in [(left, right), (right, left)] {
                if let Some(name) = variable.0.op.strip_prefix('@')
                    && value.0.args.is_empty()
                    && !value.0.op.starts_with('@')
                {
                    pinned.insert(name, clause);
                }
            }
        }
    }
    let support: Vec<_> = items
        .iter()
        .map(|dist| {
            dist.iter()
                .flat_map(|(item, _)| term_variables(item))
                .collect()
        })
        .chain(clauses.iter().map(term_variables))
        .collect();
    let mut owners = BTreeMap::<_, Vec<_>>::new();
    for (index, names) in support.iter().enumerate() {
        for name in names {
            if !pinned.contains_key(name.as_str()) {
                owners.entry(name).or_default().push(index);
            }
        }
    }
    let mut components = Vec::new();
    let mut part = vec![None; support.len()];
    for root in 0..support.len() {
        if part[root].is_some() {
            continue;
        }
        let mut terms = Vec::new();
        let mut pins = BTreeSet::new();
        let mut pending = vec![root];
        while let Some(index) = pending.pop() {
            if part[index].is_some() {
                continue;
            }
            part[index] = Some(components.len());
            if index >= items.len() {
                terms.push(clauses[index - items.len()].clone());
            }
            for name in &support[index] {
                if let Some(&pin) = pinned.get(name.as_str()) {
                    if pins.insert(name) {
                        terms.push(pin.clone());
                    }
                } else if let Some(others) = owners.remove(name) {
                    pending.extend(others);
                }
            }
        }
        components.push(conjunction(&terms));
    }
    let indices = part
        .into_iter()
        .take(items.len())
        .map(|index| index.expect("every distribution has a component"))
        .collect();
    (components, indices)
}

// A soft constraint probe needs only a verdict. No output variables need
// to be projected, and each independent component must admit a solution.
pub(super) fn jointly_feasible(formula: &Term, limits: &Limits) -> Result<bool, String> {
    let mut result = Ok(true);
    for part in components(formula, &[]).0 {
        match feasible(&part, limits) {
            // A contradiction decides the conjunction even if the solver
            // could not decide a different component.
            Ok(false) => return Ok(false),
            Ok(true) => {}
            Err(reason) => result = Err(reason),
        }
    }
    result
}

// Check each component before drawing, then keep choices in source order
// and replay their joint constraints in the ordinary uniform sampler.
fn choose_items(
    formula: &mut Term,
    items: &[Distribution],
    limits: &Limits,
    next: &mut impl FnMut() -> u64,
) -> Result<(), String> {
    if items.is_empty() {
        return Ok(());
    }
    let (mut components, part) = components(formula, items);
    if components.len() > 1 {
        for component in &components {
            if !feasible(component, limits)? {
                return Ok(()); // The full formula is unsatisfiable.
            }
        }
    }
    let mut selected = Vec::new();
    for (dist, component) in items.iter().zip(part) {
        let local = &mut components[component];
        if let Some(item) = choose_item(local, dist, limits, next)? {
            *local = and(local.clone(), item.clone());
            selected.push(item);
        }
    }
    if !selected.is_empty() {
        *formula = and(formula.clone(), conjunction(&selected));
    }
    Ok(())
}

/// Each operand of solve...before can denote a select. Give a select its own
/// projected variable, so ordering a[0] does not order all the other bits.
#[derive(Default)]
pub(super) struct Ordering {
    edges: BTreeMap<Term, BTreeSet<Term>>,
    selections: BTreeMap<Term, (String, u64)>,
    predecessors: BTreeSet<Term>,
}

impl Ordering {
    pub(super) fn is_empty(&self) -> bool {
        self.edges.is_empty()
    }

    /// The analyzer lowers packed selects to truncations and constant
    /// right shifts. Remember which bits an operand reads so a dependency
    /// on x also precedes an ordered x[0], but not a disjoint select.
    pub(super) fn operand(&mut self, source: &Expr, term: Term) -> Term {
        let mut bits = u64::MAX;
        let mut expr = source;
        loop {
            match expr {
                Expr::Resize { value, width, .. } => {
                    bits &= u64::MAX >> (64 - width);
                    expr = value;
                }
                Expr::Binary {
                    op, left, right, ..
                } if op == ">>" => {
                    let Expr::Literal(_, shift) = **right else {
                        break;
                    };
                    bits = bits.checked_shl(shift as u32).unwrap_or(0);
                    expr = left;
                }
                _ => break,
            }
        }
        if let Some(name) = term_variables(&term).into_iter().next() {
            self.selections.insert(term.clone(), (name, bits));
        }
        term
    }

    pub(super) fn add(&mut self, before: Vec<Term>, after: Vec<Term>) {
        for term in before {
            self.edges
                .entry(term)
                .or_default()
                .extend(after.iter().cloned());
        }
    }

    pub(super) fn resolve_overlaps(&mut self) {
        if self.selections.is_empty() {
            return;
        }
        let mut parents = BTreeMap::<_, Vec<_>>::new();
        for term in self.edges.keys() {
            if let Some((name, mask)) = self.selections.get(term) {
                parents.entry(name).or_default().push((term.clone(), *mask));
            }
        }
        for children in self.edges.values_mut() {
            let mut extra = Vec::new();
            for child in children.iter() {
                if let Some((name, mask)) = self.selections.get(child)
                    && let Some(others) = parents.get(name)
                {
                    for (parent, bits) in others {
                        if mask & bits != 0 {
                            extra.push(parent.clone());
                        }
                    }
                }
            }
            children.extend(extra);
        }
    }

    // Only keep the orders leading to a size. The other orders will be
    // applied when the elements are available. Do not project unrelated
    // bits of a predecessor onto the size draw.
    pub(super) fn before_sizes(&mut self, sizes: &Env) -> &BTreeSet<Term> {
        let mut needed = sizes.values().cloned().collect::<BTreeSet<_>>();
        loop {
            let len = needed.len();
            for (parent, children) in &self.edges {
                if !children.is_disjoint(&needed) && self.selections.contains_key(parent) {
                    needed.insert(parent.clone());
                }
            }
            if needed.len() == len {
                break;
            }
        }
        self.edges.retain(|parent, children| {
            children.retain(|child| needed.contains(child));
            needed.contains(parent) && !children.is_empty()
        });
        self.predecessors = self.edges.keys().cloned().collect();
        &self.predecessors
    }

    // Strip sinks in parallel. Depth from the last stage assigns every
    // variable to the latest legal stage (IEEE 1800-2023 18.5.9).
    fn stages(
        mut self,
        formula: &mut Term,
        projection: &Env,
        limits: &Limits,
    ) -> Result<Vec<Env>, String> {
        let active = |term: &Term| {
            self.predecessors.contains(term)
                || term_variables(term)
                    .iter()
                    .any(|n| projection.contains_key(n))
        };
        self.edges.retain(|term, children| {
            children.retain(&active);
            active(term) && !children.is_empty()
        });
        let mut stages = Vec::new();
        let mut serial = 0;
        while !self.edges.is_empty() {
            let layer = self
                .edges
                .iter()
                .filter(|(_, children)| {
                    children.iter().all(|child| !self.edges.contains_key(child))
                })
                .map(|(key, _)| key.clone())
                .collect::<Vec<_>>();
            if layer.is_empty() {
                // Opposing inline and class orders can name a variable
                // fixed by this call's constraints. It has no choice to order.
                let mut pinned = BTreeSet::new();
                for term in self.edges.keys() {
                    let key = format!("order{serial}");
                    let v = var(key.clone(), term.0.sort.clone());
                    let bound = and(formula.clone(), eq(v.clone(), term.clone()));
                    let sampler =
                        UniformSampler::new(&bound, &Env::from([(key, v)]), limits.clone())?;
                    if sampler.count() <= &BigUint::from(1u8) {
                        pinned.insert(term.clone());
                    }
                }
                if pinned.is_empty() {
                    return Err("circular solve before ordering".into());
                }
                self.edges.retain(|parent, children| {
                    children.retain(|child| !pinned.contains(child));
                    !pinned.contains(parent) && !children.is_empty()
                });
                continue;
            }
            let mut group = Env::new();
            for term in layer {
                self.edges.remove(&term);
                if let Some(name) = term.0.op.strip_prefix('@') {
                    group.insert(name.to_owned(), term);
                } else {
                    let key = format!("order{serial}");
                    serial += 1;
                    group.insert(key, term);
                }
            }
            stages.push(group);
        }
        stages.reverse();
        Ok(stages)
    }
}

// Stop at ordered selects. Looking through them to the underlying word
// would defer their dist until after the selected bits were fixed.
fn weight_stage(items: &Distribution, stages: &[Env], projection: &Env) -> Option<usize> {
    let mut pending = items.iter().map(|(item, _)| item).collect::<Vec<_>>();
    let mut seen = fxhash::FxHashSet::default();
    let mut stage = None;
    while let Some(term) = pending.pop() {
        if !seen.insert(std::rc::Rc::as_ptr(&term.0)) {
            continue;
        }
        if let Some(index) = stages
            .iter()
            .position(|group| group.values().any(|v| v == term))
        {
            stage = stage.max(Some(index));
        } else if let Some(name) = term.0.op.strip_prefix('@') {
            if projection.contains_key(name) {
                return Some(stages.len());
            }
        } else {
            pending.extend(&term.0.args);
        }
    }
    stage
}

pub(super) fn draw(
    cache: &mut aplite::UniformCache,
    mut formula: Term,
    projection: &Env,
    ordering: Ordering,
    distributions: Vec<Distribution>,
    limits: &Limits,
    mut next: impl FnMut() -> u64,
) -> Result<Outcome, String> {
    let mut groups = ordering.stages(&mut formula, projection, limits)?;
    let mut weighted = vec![Vec::new(); groups.len() + 1];
    for items in distributions {
        // Apply weights once all the variables of an item are up for
        // selection. Later items cannot bias an earlier projected tuple.
        let Some(stage) = weight_stage(&items, &groups, projection) else {
            // A check or an item depending only on state has no choice to
            // influence. Membership still applies without advancing the RNG.
            continue;
        };
        weighted[stage].push(items);
    }
    for group in &mut groups {
        for (name, term) in group {
            if !term.0.op.starts_with('@') {
                let selected = var(name.clone(), term.0.sort.clone());
                formula = and(formula, eq(selected.clone(), term.clone()));
                *term = selected;
            }
        }
    }
    for (index, (group, items)) in groups.iter().chain([projection]).zip(weighted).enumerate() {
        choose_items(&mut formula, &items, limits, &mut next)?;
        let sampler = cache.prepare(&formula, group, limits)?;
        let outcome = sampler.sample_with(&mut next);
        if outcome.verdict != Verdict::Sat || index == groups.len() {
            return Ok(outcome);
        }
        fix(&mut formula, group, &outcome);
    }
    unreachable!("the final stage projects the requested tuple")
}

impl Heap {
    /// Draw a legal randc tuple first, ignoring how many rand completions
    /// it has. A cycle restarts only when its remaining entries admit no
    /// solution. Writeback commits the restart after the full solve succeeds.
    pub(super) fn choose_cycles(
        &mut self,
        handle: Handle,
        formula: &mut Term,
        cyclic: &[(Handle, &Field, Term)],
        limits: &Limits,
    ) -> Result<Vec<bool>, String> {
        if cyclic.is_empty() {
            return Ok(Vec::new());
        }
        let mut restarted = vec![false; cyclic.len()];
        // Independent uniform proposals over the product of remaining
        // entries are cheap even near the end of a wide cycle. Accept a
        // tuple solely on feasibility. Missing every proposal leaves the
        // same target distribution for the exact projected draw below.
        for _ in 0..8 {
            let mut attempt = formula.clone();
            for &(object, field, ref term) in cyclic {
                let size = cycle_size(field);
                let left = self.cycle_left(object, field.offset, size);
                let pos = self.random_below(object, left as u64) as usize;
                let entry = self.cycle_entry(object, field.offset, size, pos);
                attempt = and(
                    attempt,
                    eq(term.clone(), bv(field.width, cycle_value(field, entry))),
                );
            }
            if feasible(&attempt, limits)? {
                *formula = attempt;
                return Ok(restarted);
            }
        }

        let projection = cyclic
            .iter()
            .map(|(_, _, term)| (term.0.op[1..].to_owned(), term.clone()))
            .collect::<Env>();
        // Remaining sets can each be feasible alone but conflict together.
        // Keep later fields first to preserve the established tie break:
        // restart the first conflicting cycle. Adding further restrictions
        // cannot make a rejected set feasible again.
        let mut relation = formula.clone();
        for (&(object, field, ref term), restart) in cyclic.iter().zip(&mut restarted).rev() {
            let size = cycle_size(field);
            let left = self.cycle_left(object, field.offset, size);
            if left == size as usize {
                continue;
            }
            let include = left <= size as usize - left;
            let values = self
                .cycle_entries(object, field.offset, size, include)
                .into_iter()
                .map(|entry| cycle_value(field, entry));
            let listed = member(term, field.width, values);
            let allowed = if include { listed } else { not(listed) };
            let candidate = and(relation.clone(), allowed);
            if feasible(&candidate, limits)? {
                relation = candidate;
            } else {
                *restart = true;
            }
        }
        let sampler = UniformSampler::new(&relation, &projection, limits.clone())?;
        let outcome = sampler.sample_with(|| self.random_object(handle));
        match outcome.verdict {
            Verdict::Sat => fix(formula, &projection, &outcome),
            Verdict::Unsat => *formula = boolv(false),
            Verdict::Unknown => {
                return Err(outcome.reason.unwrap_or_else(|| "undecided randc".into()));
            }
        }
        Ok(restarted)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn field(offset: u32, width: u32) -> Field {
        Field {
            offset,
            width,
            random: true,
            domain: Vec::new(),
            cyclic: false,
            four_state: false,
        }
    }

    // The projection is larger than the SAT variable budget, but every
    // independent masked field fits. A soft preference on the flag need
    // not bit-blast the payload or change which payloads may be drawn.
    #[test]
    fn soft_feasibility_separates_independent_payload_words() {
        let mut heap = Heap::new();
        let object = heap.new_object(1, 65);
        let mut program = Program::default();
        let binary = |op: &str, left, right| Expr::Binary {
            op: op.into(),
            left: Box::new(left),
            right: Box::new(right),
            signed: false,
        };
        for i in 0..16 {
            program.fields.push(field(4 * i, 32));
            program.constraints.push(binary(
                "==",
                binary("&", Expr::Field(i as usize), Expr::Literal(32, 255)),
                Expr::Literal(32, i.into()),
            ));
        }
        program.fields.push(field(64, 1));
        for value in [0, 1] {
            program.constraints.push(Expr::Soft {
                priority: value,
                value: Box::new(binary("==", Expr::Field(16), Expr::Literal(1, value))),
            });
        }
        assert!(
            heap.randomize_object_with_limits(
                object,
                &program,
                false,
                &[],
                Limits {
                    max_variables: 256,
                    ..Limits::default()
                },
            ),
            "{:?}",
            heap.take_fault()
        );
        for i in 0..16 {
            assert_eq!(heap.load(object, 4 * i, 4) & 255, i as u64);
        }
        assert_eq!(heap.load(object, 64, 1), 1);
    }

    #[test]
    fn unsatisfiable_component_decides_an_otherwise_incomplete_probe() {
        let limits = Limits {
            max_variables: 8,
            ..Limits::default()
        };
        let x = var("x".into(), Sort::Bv(1));
        let conflict = and(eq(x.clone(), bv(1, 0)), eq(x, bv(1, 1)));
        let wide = not(eq(var("wide".into(), Sort::Bv(64)), bv(64, 0)));
        assert!(jointly_feasible(&wide, &limits).is_err());
        for formula in [and(conflict.clone(), wide.clone()), and(wide, conflict)] {
            assert_eq!(jointly_feasible(&formula, &limits), Ok(false));
        }
    }

    fn gate() -> Program {
        Program {
            fields: vec![field(0, 1), field(1, 2)],
            constraints: vec![Expr::Binary {
                op: "||".into(),
                left: Box::new(Expr::Unary {
                    op: "!".into(),
                    value: Box::new(Expr::Field(0)),
                }),
                right: Box::new(Expr::Unary {
                    op: "!".into(),
                    value: Box::new(Expr::Field(1)),
                }),
                signed: false,
            }],
            ..Program::default()
        }
    }

    // The actual SV entry point must sample the five legal tuples by rank.
    // Compare with every consumed word, including rejections. Frequencies
    // over a finite seed set would not establish the distribution.
    #[test]
    fn default_draw_has_one_rank_per_legal_joint_value() {
        let mut heap = Heap::new();
        let object = heap.new_object(1, 2);
        let mut stream = heap.clone();
        let mut tuples = [None; 5];
        let program = gate();
        for _ in 0..64 {
            let rank = loop {
                let rank = (stream.random_object(object) & 7) as usize;
                if rank < 5 {
                    break rank;
                }
            };
            assert!(heap.randomize_object_with_inputs(object, &program, false, &[]));
            let pair = (heap.load(object, 0, 1), heap.load(object, 1, 1));
            assert_eq!(*tuples[rank].get_or_insert(pair), pair);
        }
        tuples.sort_unstable();
        assert_eq!(
            tuples,
            [
                Some((0, 0)),
                Some((0, 1)),
                Some((0, 2)),
                Some((0, 3)),
                Some((1, 0))
            ]
        );
        assert_eq!(heap.random_object(object), stream.random_object(object));
    }

    #[test]
    fn explicit_order_samples_gate_before_data_in_the_default_path() {
        let mut heap = Heap::new();
        let object = heap.new_object(1, 2);
        let mut stream = heap.clone();
        let mut program = gate();
        program.constraints.push(Expr::SolveBefore {
            before: vec![Expr::Field(0)],
            after: vec![Expr::Field(1)],
        });
        for _ in 0..32 {
            let gate = stream.random_object(object) & 1;
            let data = if gate == 1 {
                0
            } else {
                stream.random_object(object) & 3
            };
            assert!(heap.randomize_object(object, &program, false));
            assert_eq!(heap.load(object, 0, 1), gate);
            assert_eq!(heap.load(object, 1, 1), data);
        }
        assert_eq!(heap.random_object(object), stream.random_object(object));
        program.constraints.push(Expr::SolveBefore {
            before: vec![Expr::Field(1)],
            after: vec![Expr::Field(0)],
        });
        assert!(!heap.randomize_object(object, &program, false));
        assert!(
            matches!(heap.take_fault(), Some(Fault::ConstraintRandomization(reason)) if reason.contains("circular"))
        );
    }

    #[test]
    fn partial_order_defers_unrelated_and_partially_ordered_variables() {
        let v = |name: &str| var(name.into(), Sort::Bv(2));
        let mut order = Ordering::default();
        order.add(vec![v("a")], vec![v("b")]);
        order.add(vec![v("b"), v("c")], vec![v("d")]);
        let env = ["a", "b", "c", "d", "e"]
            .map(|name| (name.to_owned(), v(name)))
            .into();
        let groups = order
            .stages(&mut boolv(true), &env, &Limits::default())
            .unwrap();
        assert_eq!(groups.len(), 2);
        assert_eq!(groups[0], Env::from([("a".into(), v("a"))]));
        assert_eq!(
            groups[1],
            Env::from([("b".into(), v("b")), ("c".into(), v("c"))])
        );
    }

    #[test]
    fn a_copy_with_its_own_domain_or_predicate_restricts_the_cycle() {
        let mut heap = Heap::new();
        let object = heap.new_object(1, 2);
        let mut cycle = field(0, 2);
        cycle.cyclic = true;
        let mut program = Program {
            fields: vec![cycle, field(1, 2)],
            constraints: vec![Expr::Binary {
                op: "==".into(),
                left: Box::new(Expr::Field(1)),
                right: Box::new(Expr::Field(0)),
                signed: false,
            }],
            ..Program::default()
        };
        program.fields[1].domain.push(2);
        for expected in [2, 3] {
            for _ in 0..4 {
                assert!(heap.randomize_object(object, &program, false));
                assert_eq!(heap.load(object, 0, 1), expected);
                assert_eq!(heap.load(object, 1, 1), expected);
            }
            program.fields[1].domain.clear();
            program.constraints.push(Expr::Binary {
                op: "==".into(),
                left: Box::new(Expr::Field(1)),
                right: Box::new(Expr::Literal(2, 3)),
                signed: false,
            });
        }
    }

    #[test]
    fn ordered_select_receives_its_weights_before_the_rest_of_the_word() {
        let word = var("x".into(), Sort::Bv(2));
        let bit = node(Sort::Bv(1), "(_ extract 0 0)", vec![word.clone()]);
        let after = var("y".into(), Sort::Bv(1));
        let projection = Env::from([("x".into(), word), ("y".into(), after.clone())]);
        for point in 0..10u64 {
            let mut order = Ordering::default();
            order.add(vec![bit.clone()], vec![after.clone()]);
            let items = vec![
                (eq(bit.clone(), bv(1, 0)), 1u8.into()),
                (eq(bit.clone(), bv(1, 1)), 9u8.into()),
            ];
            let mut words = [point, 0].into_iter();
            let outcome = draw(
                &mut aplite::UniformCache::default(),
                boolv(true),
                &projection,
                order,
                vec![items],
                &Limits::default(),
                || words.next().unwrap(),
            )
            .unwrap();
            let Scalar::Bv { value, .. } = outcome.context_values["x"] else {
                unreachable!()
            };
            assert_eq!(value & 1, u64::from(point != 0));
            assert_eq!(words.len(), 0);
        }
    }

    #[test]
    fn whole_word_order_also_precedes_a_select_of_the_word() {
        let mut order = Ordering::default();
        let x = var("x".into(), Sort::Bv(2));
        let s = var("s".into(), Sort::Bv(1));
        let y = var("y".into(), Sort::Bv(1));
        let bit = Expr::Resize {
            value: Box::new(Expr::Field(0)),
            width: 1,
            signed: false,
        };
        let selected = bit.term(std::slice::from_ref(&x), 0, &[], &[]).unwrap();
        order.operand(&bit, selected.clone());
        order.operand(&Expr::Field(0), x.clone());
        order.add(vec![s.clone()], vec![x.clone()]);
        order.add(vec![selected.clone()], vec![y.clone()]);
        order.resolve_overlaps();
        let projection = Env::from([("s".into(), s.clone()), ("x".into(), x), ("y".into(), y)]);
        let groups = order
            .stages(&mut boolv(true), &projection, &Limits::default())
            .unwrap();
        assert_eq!(groups.len(), 2);
        assert_eq!(groups[0], Env::from([("s".into(), s)]));
        assert_eq!(groups[1].values().next(), Some(&selected));
    }

    #[test]
    fn weighted_elements_probe_their_own_domains() {
        let access = var("access".into(), Sort::Bv(1));
        let mut formula = eq(access.clone(), bv(1, 1));
        let mut projection = Env::new();
        let mut items = Vec::new();
        for index in 0..16 {
            let name = format!("delay{index}");
            let value = var(name.clone(), Sort::Bv(32));
            let member = |n| and(truth(access.clone()), eq(value.clone(), bv(32, n)));
            let valid = node(Sort::Bool, "or", vec![member(0), member(1)]);
            // A foreach contributes a tree of conjunctions wrapped as SV bits.
            formula = truth(boolean(and(formula, valid)));
            items.push(vec![(member(0), 1u8.into()), (member(1), 1u8.into())]);
            projection.insert(name, value);
        }
        let mut words = (0..16u32).map(|i| u64::from(i & 1));
        choose_items(
            &mut formula,
            &items,
            &Limits {
                max_variables: 256,
                ..Limits::default()
            },
            &mut || words.next().unwrap(),
        )
        .unwrap();
        assert_eq!(words.len(), 0);
        let sampler = UniformSampler::new(&formula, &projection, Limits::default()).unwrap();
        assert_eq!(sampler.count(), &BigUint::from(1u8));
        let outcome = sampler.model_at(&BigUint::ZERO).unwrap();
        for index in 0..16 {
            assert_eq!(
                outcome.context_values[&format!("delay{index}")],
                Scalar::Bv {
                    width: 32,
                    value: index & 1
                }
            );
        }
    }

    #[test]
    fn weighted_draws_respect_hidden_dependencies_and_unrelated_conflicts() {
        let [x, y, z, hidden] = ["x", "y", "z", "hidden"].map(|name| var(name.into(), Sort::Bv(2)));
        let linked = and(eq(x.clone(), hidden.clone()), eq(y.clone(), hidden));
        let fixed = eq(z.clone(), bv(2, 1));
        let items = [x, z.clone(), y].map(|v| {
            vec![
                (eq(v.clone(), bv(2, 0)), 1u8.into()),
                (eq(v, bv(2, 1)), 1u8.into()),
            ]
        });
        let mut formula = and(linked, fixed);
        let mut impossible = and(formula.clone(), eq(z, bv(2, 0)));
        choose_items(&mut impossible, &items, &Limits::default(), &mut || {
            panic!("unsatisfiable")
        })
        .unwrap();
        let mut words = [1u64].into_iter();
        choose_items(&mut formula, &items, &Limits::default(), &mut || {
            words.next().unwrap()
        })
        .unwrap();
        assert_eq!(words.len(), 0);
        let result = solve_seeded(&formula, &Env::new(), Limits::default(), 0);
        assert_eq!(result.verdict, Verdict::Sat);
        for name in ["x", "y", "z", "hidden"] {
            assert_eq!(result.assignments[name], Scalar::Bv { width: 2, value: 1 });
        }
    }

    #[test]
    fn weighted_draw_redistributes_impossible_items_and_rejects_excess_ranks() {
        let x = var("x".into(), Sort::Bv(2));
        let matches = |n| eq(x.clone(), bv(2, n));
        let items = vec![
            (matches(0), 8u8.into()),
            (matches(1), 1u8.into()),
            (matches(2), 2u8.into()),
        ];
        for rank in 0..3u64 {
            let mut words = [3, rank].into_iter();
            let result = draw(
                &mut aplite::UniformCache::default(),
                not(matches(0)),
                &Env::from([("x".into(), x.clone())]),
                Ordering::default(),
                vec![items.clone()],
                &Limits::default(),
                || words.next().unwrap(),
            )
            .unwrap();
            assert_eq!(
                result.context_values["x"],
                Scalar::Bv {
                    width: 2,
                    value: if rank == 0 { 1 } else { 2 }
                }
            );
            assert_eq!(words.len(), 0);
        }
    }

    #[test]
    fn checking_an_overlapping_distribution_consumes_no_randomness() {
        let mut heap = Heap::new();
        let object = heap.new_object(1, 1);
        let mut stream = heap.clone();
        let choice = DistChoice {
            predicate: Expr::Literal(1, 1),
            weight: 1u8.into(),
            state: None,
        };
        let program = Program {
            fields: vec![field(0, 1)],
            constraints: vec![Expr::Dist {
                membership: Box::new(Expr::Literal(1, 1)),
                choices: vec![choice.clone(), choice],
            }],
            ..Program::default()
        };
        assert!(heap.randomize_object(object, &program, true));
        assert_eq!(heap.random_object(object), stream.random_object(object));
    }

    #[test]
    fn large_weights_use_the_high_word() {
        let x = var("x".into(), Sort::Bv(1));
        let items = vec![
            (eq(x.clone(), bv(1, 0)), BigUint::from(1u8) << 64usize),
            (eq(x.clone(), bv(1, 1)), 1u8.into()),
        ];
        let mut words = [0, 1].into_iter();
        let result = draw(
            &mut aplite::UniformCache::default(),
            boolv(true),
            &Env::from([("x".into(), x)]),
            Ordering::default(),
            vec![items],
            &Limits::default(),
            || words.next().unwrap(),
        )
        .unwrap();
        assert_eq!(
            result.context_values["x"],
            Scalar::Bv { width: 1, value: 1 }
        );
        assert_eq!(words.len(), 0);
    }
}

#[cfg(test)]
mod cycle_tests {
    use super::*;

    #[test]
    fn conflicting_remaining_values_preserve_unrelated_cycles() {
        // randc bit a, b, c; rand bit r; constraint { a == r; !(b && c); }
        let binary = |op: &str, left, right| Expr::Binary {
            op: op.into(),
            left: Box::new(Expr::Field(left)),
            right: Box::new(Expr::Field(right)),
            signed: false,
        };
        let program = Program {
            fields: (0..4)
                .map(|offset| Field {
                    offset,
                    width: 1,
                    random: true,
                    domain: Vec::new(),
                    cyclic: offset < 3,
                    four_state: false,
                })
                .collect(),
            constraints: vec![
                binary("==", 0, 3),
                Expr::Unary {
                    op: "!".into(),
                    value: Box::new(binary("&&", 1, 2)),
                },
            ],
            ..Program::default()
        };
        let mut heap = Heap::new();
        let object = heap.new_object(1, 4);
        for offset in 0..3 {
            heap.take_cycle_entry(object, offset, 2, 0);
        }
        // Only (1, 1, 1) remains. Of the two conflicting cycles b and c,
        // restart b first. The unrelated a must still take its last entry.
        assert!(heap.randomize_object(object, &program, false));
        let tuple = [0, 1, 2, 3].map(|offset| heap.load(object, offset, 1));
        assert_eq!(tuple, [1, 0, 1, 1]);
    }
}
