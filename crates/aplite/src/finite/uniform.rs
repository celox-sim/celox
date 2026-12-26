//! Exact uniform sampling over a projection of a scalar query.
use super::*;
use num_bigint::BigUint;
use std::sync::Arc;

mod affine;
mod cache;
pub use cache::UniformCache;
mod cofactor;
mod components;
mod diagram;
mod distinct;
mod dpll;
mod functional;
mod matching;
pub(super) use matching::infeasible_matching;
mod modular;
mod offset;
mod order;
mod pairs;
mod probe;
mod quotas;
pub(super) use quotas::inconsistent_quotas;
mod replay;
mod sum;
use diagram::Diagram;

struct Input {
    name: String,
    sort: Sort,
    levels: Vec<usize>,
}

enum Plan {
    Words(components::Words),
    Pairs(Box<pairs::Pairs>),
    Affine(Box<affine::Affine>),
    Bits {
        diagram: Diagram,
        inputs: Vec<Input>,
    },
    Distinct(distinct::Distinct),
    Dpll(dpll::Dpll),
    Buckets(Box<diagram::Buckets>),
    Matching(Box<matching::Matching>),
    Modular(modular::Product),
    Order(Box<order::Order>),
    Sum(sum::Sum),
    Quotas(Box<quotas::Quotas>),
    Cases(Box<cofactor::Cases>),
    Product {
        plans: Vec<Plan>,
        total: BigUint,
    },
}

/// An immutable, exactly counted distribution over distinct projected tuples.
///
/// Preparation selects word-level ranking, counted Boolean clauses or
/// a reduced ordered binary decision diagram. Its size can be exponential.
/// If it exceeds the supplied limits, preparation fails before consuming
/// randomness. No approximate or partial result is used.
/// A draw decodes a projected rank, recovers a witness for hidden
/// variables if needed, and replays the original scalar query.
pub struct UniformSampler {
    formula: Term,
    projection: Env,
    plan: Arc<Plan>,
    derived: Vec<(String, Term)>,
    addresses: Vec<offset::Address>,
    limits: Limits,
    preparation_work: u64,
}

fn projection_names<'a>(projection: &'a Env, budget: &mut Budget) -> Res<HashSet<&'a str>> {
    let mut selected = HashSet::new();
    for term in projection.values() {
        budget.tick(1)?;
        let name = term
            .0
            .op
            .strip_prefix('@')
            .ok_or("uniform projection requires variables")?;
        if !selected.insert(name) {
            return Err("duplicate uniform projection variable".into());
        }
    }
    Ok(selected)
}

impl UniformSampler {
    /// Compile a fixed formula and distinct Boolean or bit-vector variables.
    /// Projection keys label the returned context. Other variables are hidden.
    /// The limits bound preparation, including resident decision nodes
    /// (`max_terms`), cached operations and count words (each `max_clauses`).
    pub fn new(formula: &Term, projection: &Env, limits: Limits) -> Res<Self> {
        let mut budget = Budget {
            limits,
            start: Instant::now(),
            work: 0,
            time_check_in: 0,
        };
        let mut blast = Blast::new();
        let variables = validate_scalar(&mut blast, formula, projection, &mut budget, true)?;
        let mut derived = Vec::new();
        let mut addresses = Vec::new();
        let plan = if let Some(rebased) =
            offset::reduce(formula, &variables, projection, &mut budget)?
        {
            let variables = validate_scalar(
                &mut blast,
                &rebased.formula,
                &rebased.projection,
                &mut budget,
                true,
            )?;
            addresses = rebased.addresses;
            Plan::compile(
                &mut blast,
                &rebased.formula,
                &rebased.projection,
                variables,
                true,
                &mut derived,
                &mut budget,
            )?
        } else if let Some(tree) =
            dpll::Dpll::try_total_circuit(formula, &variables, projection, &mut budget)?
        {
            Plan::Dpll(tree)
        } else if let Some(reduced) = probe::reduce(formula, &variables, projection, &mut budget)? {
            let mut plan = Plan::compile(
                &mut blast,
                &reduced.formula,
                &reduced.projection,
                reduced.variables,
                true,
                &mut derived,
                &mut budget,
            )?;
            derived.extend(reduced.restore);
            // Always validate the reconstructed assignment against the original DAG.
            match &mut plan {
                Plan::Dpll(tree) => tree.replay = replay::Replay::new(formula, &mut budget)?,
                Plan::Buckets(tree) => tree.replay = replay::Replay::new(formula, &mut budget)?,
                _ => {}
            }
            plan
        } else {
            Plan::compile(
                &mut blast,
                formula,
                projection,
                variables,
                true,
                &mut derived,
                &mut budget,
            )?
        };
        budget.check_time()?;
        Ok(Self {
            formula: formula.clone(),
            projection: projection.clone(),
            plan: Arc::new(plan),
            derived,
            addresses,
            limits: budget.limits,
            preparation_work: budget.work,
        })
    }

    pub fn preparation_work(&self) -> u64 {
        self.preparation_work
    }

    /// Exact number of projected assignments. Zero means unsatisfiable.
    pub fn count(&self) -> &BigUint {
        self.plan.count()
    }

    fn outcome(verdict: Verdict, reason: Option<String>) -> Outcome {
        Outcome {
            search_hint: SearchHint::Sat,
            search_strategy: SearchStrategy::UniformSampling,
            verdict,
            reason,
            assignments: BTreeMap::new(),
            context_values: BTreeMap::new(),
            array_assignments: BTreeMap::new(),
            array_context_values: BTreeMap::new(),
            original_formula_validated: false,
            stats: Stats::default(),
        }
    }

    /// Return the unique projected tuple at a zero-based rank, together
    /// with one deterministic full witness. The ordering is version-specific.
    pub fn model_at(&self, rank: &BigUint) -> Res<Outcome> {
        if rank >= self.count() {
            return Err("uniform model rank out of range".into());
        }
        let mut result = Self::outcome(Verdict::Sat, None);
        // Preparation bounds this fixed replay. A deadline after the rank
        // draw could preferentially discard tuples taking longer to decode.
        let mut replay = Budget {
            limits: Limits {
                timeout_ms: u64::MAX,
                ..self.limits.clone()
            },
            start: Instant::now(),
            work: 0,
            time_check_in: 0,
        };
        result.assignments = self.plan.unrank(rank, &mut replay)?;
        for (name, rhs) in &self.derived {
            let value = evaluate(
                rhs,
                &result.assignments,
                &mut HashMap::new(),
                &mut replay,
                0,
            )?;
            result.assignments.insert(name.clone(), value);
        }
        // Definitions may still refer to a relative coordinate.
        for addr in &self.addresses {
            addr.restore(&mut result.assignments)?;
        }
        result.context_values = match self.plan.as_ref() {
            Plan::Buckets(tree) => {
                tree.replay
                    .run(&self.projection, &result.assignments, &mut replay)
            }
            Plan::Dpll(tree) => tree
                .replay
                .run(&self.projection, &result.assignments, &mut replay),
            _ => replay_source(
                &self.formula,
                &self.projection,
                &result.assignments,
                &mut replay,
            ),
        }?
        .ok_or("uniform model failed original-formula validation")?;
        result.original_formula_validated = true;
        result.stats.work = replay.work;
        Ok(result)
    }

    /// Sample with replacement. Given independent uniform 64-bit words,
    /// every projected tuple has probability 1/count conditional on success.
    /// Hidden witnesses have no effect on the mass of a tuple. Rank draws
    /// use the low bits first, least significant word first. After 128 rejected
    /// ranks, return Unknown without a model, even for a broken source.
    pub fn sample_with(&self, mut next: impl FnMut() -> u64) -> Outcome {
        let count = self.count();
        if *count == BigUint::ZERO {
            return Self::outcome(Verdict::Unsat, None);
        }
        match draw_rank(count, &mut next) {
            Some(rank) => self
                .model_at(&rank)
                .unwrap_or_else(|reason| Self::outcome(Verdict::Unknown, Some(reason))),
            None => Self::outcome(Verdict::Unknown, Some("uniform rank draw exhausted".into())),
        }
    }
}

// Used only after proving a positive count.
fn draw_rank(count: &BigUint, mut next: impl FnMut() -> u64) -> Option<BigUint> {
    let width = (count - 1u8).bits() as usize;
    let mut bytes = Vec::with_capacity(width.div_ceil(64) * 8);
    for _ in 0..128 {
        bytes.clear();
        for offset in (0..width).step_by(64) {
            let word = next() & mask((width - offset).min(64) as u32);
            bytes.extend_from_slice(&word.to_le_bytes());
        }
        let rank = BigUint::from_bytes_le(&bytes);
        if rank < *count {
            return Some(rank);
        }
    }
    None
}

pub(super) enum WordProbe {
    Miss,
    Conflict,
    Model(BTreeMap<String, Scalar>),
}

pub(super) fn probe_words(
    formula: &Term,
    vars: &HashMap<String, Sort>,
    mut seed: u64,
    b: &mut Budget,
) -> Res<WordProbe> {
    let Some((plan, _)) = Plan::direct(formula, vars, None, b)? else {
        return Ok(WordProbe::Miss);
    };
    if plan.count() == &BigUint::ZERO {
        return Ok(WordProbe::Conflict);
    }
    let Some(rank) = draw_rank(plan.count(), || splitmix64(&mut seed)) else {
        return Ok(WordProbe::Miss);
    };
    Ok(WordProbe::Model(plan.unrank(&rank, b)?))
}

impl Plan {
    fn direct(
        formula: &Term,
        vars: &HashMap<String, Sort>,
        selected: Option<&HashSet<&str>>,
        b: &mut Budget,
    ) -> Res<Option<(Self, usize)>> {
        let root = components::predicate(formula);
        if root.0.op != "and" || vars.is_empty() || vars.len() > 256 {
            return Ok(None);
        }
        let mut n = 0usize;
        for sort in vars.values() {
            let Sort::Bv(width) = sort else {
                return Ok(None);
            };
            n += *width as usize;
        }
        if n >= b.limits.max_variables {
            return Ok(None);
        }
        if let Some(plan) = affine::Affine::new(root, vars, selected, n, b)? {
            return Ok(Some((Self::Affine(Box::new(plan)), n)));
        }
        if let Some(plan) = pairs::Pairs::new(root, vars, selected, b)? {
            return Ok(Some((Self::Pairs(Box::new(plan)), n)));
        }
        Ok(None)
    }

    fn count(&self) -> &BigUint {
        match self {
            Self::Words(words) => &words.total,
            Self::Affine(a) => &a.total,
            Self::Pairs(p) => &p.total,
            Self::Bits { diagram, .. } => &diagram.total,
            Self::Distinct(distinct) => &distinct.total,
            Self::Matching(m) => &m.total,
            Self::Modular(product) => &product.total,
            Self::Order(order) => &order.total,
            Self::Sum(sum) => &sum.total,
            Self::Quotas(table) => &table.total,
            Self::Cases(cases) => &cases.total,
            Self::Dpll(tree) => tree.count(),
            Self::Buckets(tree) => tree.count(),
            Self::Product { total, .. } => total,
        }
    }

    fn storage(&self) -> (usize, usize) {
        match self {
            Self::Bits { diagram, .. } => diagram.storage(),
            Self::Affine(a) => a.storage(),
            Self::Pairs(p) => p.storage(),
            Self::Sum(sum) => sum.storage(),
            Self::Quotas(table) => table.storage(),
            Self::Matching(m) => m.storage(),
            Self::Order(order) => order.storage(),
            Self::Dpll(tree) => tree.storage(),
            Self::Buckets(tree) => tree.storage(),
            Self::Cases(cases) => cases.storage(),
            Self::Distinct(_) | Self::Modular(_) | Self::Words(_) => {
                (0, self.count().bits().div_ceil(64) as usize)
            }
            Self::Product { plans, total } => {
                let (mut nodes, mut words) = (0usize, total.bits().div_ceil(64) as usize);
                for part in plans {
                    let (n, w) = part.storage();
                    nodes += n;
                    words += w;
                }
                (nodes, words)
            }
        }
    }

    fn compile(
        blast: &mut Blast,
        formula: &Term,
        projection: &Env,
        variables: HashMap<String, Sort>,
        split: bool,
        derived: &mut Vec<(String, Term)>,
        budget: &mut Budget,
    ) -> Res<Self> {
        Self::compile_with(
            blast,
            formula,
            projection,
            variables,
            split,
            cofactor::MAX_CASES,
            derived,
            budget,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn compile_with(
        blast: &mut Blast,
        formula: &Term,
        projection: &Env,
        variables: HashMap<String, Sort>,
        split: bool,
        max_cases: usize,
        derived: &mut Vec<(String, Term)>,
        budget: &mut Budget,
    ) -> Res<Self> {
        let selected = &projection_names(projection, budget)?;
        // Dense CNFs with small projections often have very few tuples.
        // Try a bounded search before building a component index. A miss
        // still pays for the attempt and retains the diagram fallback.
        let fits = blast.vars + variables.len() <= budget.limits.max_variables;
        let search_first = fits
            && dpll::prefer_search(formula, variables.len(), projection.len(), selected, budget)?;
        if search_first
            && let Some(tree) = dpll::Dpll::try_enumerate(formula, &variables, selected, budget)?
        {
            blast.vars += variables.len();
            return Ok(Self::Dpll(tree));
        }
        if split
            && let Some(plan) = components::compile(
                blast, formula, &variables, selected, max_cases, derived, budget,
            )?
        {
            return Ok(plan);
        }
        if let Some((plan, bits)) = Self::direct(formula, &variables, Some(selected), budget)? {
            blast.vars += bits;
            return Ok(plan);
        }
        if fits {
            if let Some(tree) = diagram::Buckets::new(formula, &variables, selected, budget)? {
                blast.vars += variables.len();
                return Ok(Self::Buckets(Box::new(tree)));
            }
            if let Some(tree) = dpll::Dpll::new(formula, &variables, selected, budget)? {
                blast.vars += variables.len();
                return Ok(Self::Dpll(tree));
            }
        }
        if let Some(plan) = cofactor::compile(
            blast, formula, projection, &variables, selected, max_cases, budget,
        )? {
            return Ok(plan);
        }
        // Raw CNF plans already reconstruct every hidden input. Only
        // recover aliases for components that actually need bit blasting.
        derived.extend(functional::eliminate(formula, selected, blast, budget)?);
        let mut inputs = Vec::new();
        let mut order = Vec::new();
        for (name, sort) in BTreeMap::from_iter(variables) {
            if blast.aliases.definitions.contains_key(&name) {
                continue;
            }
            let term = crate::var(name.clone(), sort.clone());
            let bits = blast.term(&term, budget, 0)?.bits;
            let hidden = !selected.contains(name.as_str());
            for (bit, lit) in bits.iter().enumerate() {
                budget.tick(1)?;
                order.push(diagram::Wire {
                    hidden,
                    bit,
                    input: inputs.len(),
                    lit: *lit,
                });
            }
            inputs.push(Input {
                name,
                sort,
                levels: vec![0; bits.len()],
            });
        }
        if blast.aliases.definitions.is_empty() {
            if let Some(distinct) = distinct::Distinct::new(formula, projection, budget)? {
                return Ok(Self::Distinct(distinct));
            }
            if let Some(m) = matching::Matching::new(formula, &inputs, selected, budget)? {
                return Ok(Self::Matching(Box::new(m)));
            }
            if let Some(order) = order::Order::new(formula, &inputs, selected, budget)? {
                return Ok(Self::Order(Box::new(order)));
            }
            if inputs.len() == 2
                && let Some(product) =
                    modular::Product::new(formula, projection.len(), selected, budget)?
            {
                return Ok(Self::Modular(product));
            }
            if let Some(table) = quotas::Quotas::new(formula, &inputs, selected, budget)? {
                return Ok(Self::Quotas(Box::new(table)));
            }
            if let Some(sum) = sum::Sum::new(formula, &inputs, selected, budget)? {
                return Ok(Self::Sum(sum));
            }
            if let Some(diagram) = Diagram::linear(formula, &mut inputs, selected, budget)? {
                return Ok(Self::Bits { diagram, inputs });
            }
        }
        let root = blast.term(formula, budget, 0)?.bits[0];
        // Blast also records substituted words for SAT replay. Their bits
        // can be signed gate literals, not independent diagram inputs.
        blast
            .inputs
            .retain(|name, _| !blast.aliases.definitions.contains_key(name));
        debug_assert_eq!(inputs.len(), blast.inputs.len());
        let circuit = diagram::Circuit::new(formula, blast, root, budget)?;
        let keys = circuit.groups(formula, blast, root, &inputs, budget)?;
        // Interleave equal-significance bits even across the projection
        // boundary. Grouping hidden bits last can make x == hidden_y
        // exponential. Only the output slots put projected bits first.
        order.sort_unstable_by_key(|w| (keys[w.input].group, w.bit, keys[w.input].within));
        let diagram = Diagram::new(circuit, root, &mut order, &mut inputs, budget)?;
        Ok(Self::Bits { diagram, inputs })
    }

    fn unrank(&self, rank: &BigUint, b: &mut Budget) -> Res<BTreeMap<String, Scalar>> {
        let (diagram, inputs) = match self {
            Self::Product { plans, .. } => {
                // The mixed-radix digits select one rank per component.
                let mut rest = rank.clone();
                let mut model = BTreeMap::new();
                for part in plans {
                    model.extend(part.unrank(&(&rest % part.count()), b)?);
                    rest /= part.count();
                }
                return Ok(model);
            }
            Self::Words(words) => return Ok(words.unrank(rank)),
            Self::Affine(a) => return Ok(a.unrank(rank)),
            Self::Pairs(p) => return Ok(p.unrank(rank)),
            Self::Distinct(distinct) => return Ok(distinct.unrank(rank)),
            Self::Matching(m) => return Ok(m.unrank(rank)),
            Self::Modular(product) => return Ok(product.unrank(rank)),
            Self::Order(order) => return Ok(order.unrank(rank)),
            Self::Sum(sum) => return Ok(sum.unrank(rank)),
            Self::Quotas(table) => return Ok(table.unrank(rank)),
            Self::Cases(cases) => return cases.unrank(rank, b),
            Self::Dpll(tree) => return Ok(tree.unrank(rank)),
            Self::Buckets(tree) => return Ok(tree.unrank(rank)),
            Self::Bits { diagram, inputs } => (diagram, inputs),
        };
        let bits = diagram.unrank(rank.clone());
        let mut assignments = BTreeMap::new();
        for input in inputs {
            let value = match input.sort {
                Sort::Bool => Scalar::Bool(bits[input.levels[0]]),
                Sort::Bv(width) => Scalar::Bv {
                    width,
                    value: input
                        .levels
                        .iter()
                        .enumerate()
                        .fold(0, |v, (i, &level)| v | (u64::from(bits[level]) << i)),
                },
                _ => unreachable!(),
            };
            assignments.insert(input.name.clone(), value);
        }
        Ok(assignments)
    }
}
