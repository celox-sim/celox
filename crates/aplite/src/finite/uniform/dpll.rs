//! Compile Boolean clauses to a counted decision DAG. Only projected
//! decisions add counts. An entirely hidden component needs one witness.
use super::*;

mod blocked;
mod enumerate;
pub(super) use enumerate::prefer_search;
mod local;
mod parity;
mod reduce;
mod separate;
mod words;

// Specialize small components to one pair of 128-bit masks. Larger
// components share the same compiler with additional words per mask.
#[derive(Clone, Copy, Hash, PartialEq, Eq)]
struct Mask<const N: usize>([u128; N]);

impl<const N: usize> Mask<N> {
    const EMPTY: Self = Self([0; N]);

    fn bit(i: usize) -> Self {
        let mut mask = Self::EMPTY;
        mask.0[i / 128] = 1 << (i % 128);
        mask
    }

    fn union(self, other: Self) -> Self {
        Self(std::array::from_fn(|i| self.0[i] | other.0[i]))
    }

    fn intersect(self, other: Self) -> Self {
        Self(std::array::from_fn(|i| self.0[i] & other.0[i]))
    }

    fn without(self, other: Self) -> Self {
        Self(std::array::from_fn(|i| self.0[i] & !other.0[i]))
    }

    fn overlaps(self, other: Self) -> bool {
        self.intersect(other) != Self::EMPTY
    }

    fn len(self) -> u32 {
        self.0.iter().map(|w| w.count_ones()).sum()
    }

    fn indices(self) -> impl Iterator<Item = usize> {
        self.0.into_iter().enumerate().flat_map(|(i, mut word)| {
            std::iter::from_fn(move || {
                if word == 0 {
                    return None;
                }
                let index = i * 128 + word.trailing_zeros() as usize;
                word &= word - 1;
                Some(index)
            })
        })
    }
}

#[derive(Clone, Copy, Hash, PartialEq, Eq)]
struct Clause<const N: usize> {
    pos: Mask<N>,
    neg: Mask<N>,
}

impl<const N: usize> Clause<N> {
    fn vars(self) -> Mask<N> {
        self.pos.union(self.neg)
    }
}

// Accept only conjunctions of disjunctions of Boolean literals. Do not
// distribute arbitrary formulas or expand shared subexpressions into trees.
pub(super) type Literals = Vec<(usize, bool)>;
pub(super) fn factors(
    formula: &Term,
    inputs: &[&str],
    b: &mut Budget,
) -> Res<Option<Vec<Literals>>> {
    let ids: HashMap<_, _> = inputs.iter().enumerate().map(|(i, v)| (*v, i)).collect();
    let mut pending = vec![formula];
    let mut seen = HashSet::new();
    let mut result = Vec::new();
    let mut space = b.limits.max_clauses;
    while let Some(t) = pending.pop() {
        b.tick(1)?;
        if !seen.insert(t) || t.0.op == "true" {
            continue;
        }
        if t.0.op == "and" {
            pending.extend(&t.0.args);
            continue;
        }
        let mut row = Vec::new();
        let mut todo = vec![t];
        let mut visited = HashSet::new();
        while let Some(literal) = todo.pop() {
            b.tick(1)?;
            if !visited.insert(literal) {
                continue;
            }
            if literal.0.op == "or" {
                todo.extend(&literal.0.args);
                continue;
            }
            let pos = literal.0.op != "not";
            let v = if pos { literal } else { &literal.0.args[0] };
            let Some(&id) = v.0.op.strip_prefix('@').and_then(|name| ids.get(name)) else {
                return Ok(None);
            };
            row.push((id, pos));
        }
        b.tick(1 + row.len() as u64)?;
        row.sort_unstable();
        row.dedup();
        // Opposite signs of one variable make the whole clause true.
        if !row.windows(2).any(|w| w[0].0 == w[1].0) {
            // A shared disjunction may occur in many different rows.
            let Some(left) = space.checked_sub(row.len().max(1)) else {
                return Ok(None);
            };
            space = left;
            result.push(row);
        }
    }
    Ok(Some(result))
}

enum Kind {
    Blocked(Box<blocked::Blocked>),
    Models(Vec<Box<[u64]>>),
    Local(Box<local::Tree>),
    Separate(Box<separate::Tables>),
    Words(Box<words::Words>),
    Parity(Box<parity::Parity>),
    Terminal,
    // Free projected bits and true literals fixed by propagation or a branch.
    Assign {
        child: usize,
        ones: Box<[u16]>,
        free: Box<[u16]>,
    },
    Choice(usize, usize),
    Product(usize, usize),
}

struct Node {
    count: BigUint,
    kind: Kind,
}

const DEAD: usize = 0;
const UNIT: usize = 1;

pub(super) struct Dpll {
    pub(super) replay: replay::Replay,
    names: Vec<String>,
    definitions: Vec<reduce::Definition>,
    nodes: Vec<Node>,
    root: usize,
    words: usize,
}

struct Compiler<'a, const N: usize> {
    b: &'a mut Budget,
    projected: Mask<N>,
    nodes: Vec<Node>,
    words: usize,
    cache: HashMap<Vec<Clause<N>>, usize>,
    cache_left: usize,
    live_left: usize,
}

impl<const N: usize> Compiler<'_, N> {
    fn push(&mut self, count: BigUint, kind: Kind) -> Res<usize> {
        self.b.tick(1)?;
        self.words += count.bits().div_ceil(64) as usize;
        if self.nodes.len() >= self.b.limits.max_terms || self.words > self.b.limits.max_clauses {
            return Err("uniform counting storage limit exceeded".into());
        }
        self.nodes.push(Node { count, kind });
        Ok(self.nodes.len() - 1)
    }

    fn propagate(
        &mut self,
        rows: &mut Vec<Clause<N>>,
        fixed: &mut Mask<N>,
        ones: &mut Mask<N>,
    ) -> Res<bool> {
        loop {
            self.b.tick(1 + rows.len() as u64)?;
            let before = *fixed;
            let mut keep = 0;
            for i in 0..rows.len() {
                let mut c = rows[i];
                if c.pos.overlaps(*ones) || c.neg.overlaps(fixed.without(*ones)) {
                    continue;
                }
                c.pos = c.pos.without(*fixed);
                c.neg = c.neg.without(*fixed);
                if c.vars() == Mask::EMPTY {
                    return Ok(false);
                }
                if c.vars().len() == 1 {
                    *fixed = fixed.union(c.vars());
                    *ones = ones.union(c.pos);
                } else {
                    rows[keep] = c;
                    keep += 1;
                }
            }
            rows.truncate(keep);
            if *fixed == before {
                break;
            }
        }
        Ok(true)
    }

    fn solve(
        &mut self,
        mut rows: Vec<Clause<N>>,
        scope: Mask<N>,
        mut fixed: Mask<N>,
        mut ones: Mask<N>,
        depth: usize,
    ) -> Res<usize> {
        // Bound both the recursive stack and the total capacity of clause
        // vectors retained down this path, including propagated-away rows.
        if depth > self.b.limits.max_depth.min(128) {
            return Err("uniform counting depth limit exceeded".into());
        }
        if !self.propagate(&mut rows, &mut fixed, &mut ones)? {
            return Ok(DEAD);
        }
        let active = loop {
            let mut pos = Mask::EMPTY;
            let mut neg = Mask::EMPTY;
            for c in &rows {
                pos = pos.union(c.pos);
                neg = neg.union(c.neg);
            }
            let active = pos.union(neg);
            // A pure hidden literal can always be satisfied, independently
            // of the projected tuple. Remove its clauses before splitting.
            let pure = active.without(self.projected.union(pos.intersect(neg)));
            if pure == Mask::EMPTY {
                break active;
            }
            self.b.tick(1 + rows.len() as u64)?;
            fixed = fixed.union(pure);
            ones = ones.union(pure.intersect(pos));
            rows.retain(|c| !c.vars().overlaps(pure));
        };
        // Cache only the live clauses. The path's fixed values and variables
        // freed by satisfied clauses are attached outside the shared node.
        let child = if rows.is_empty() {
            UNIT
        } else if let Some(&id) = self.cache.get(&rows) {
            id
        } else {
            let capacity = rows.capacity();
            self.live_left = self
                .live_left
                .checked_sub(capacity)
                .ok_or("uniform live clause storage limit exceeded")?;
            let id = self.branch(&rows, active, depth)?;
            self.live_left += capacity;
            if capacity <= self.cache_left {
                self.cache_left -= capacity;
                self.cache.insert(rows, id);
            }
            id
        };
        let free = self.projected.intersect(scope).without(active.union(fixed));
        if child == DEAD || (ones == Mask::EMPTY && free == Mask::EMPTY) {
            return Ok(child);
        }
        let count = &self.nodes[child].count << free.len();
        // Store only the assigned indices so a wide query does not enlarge
        // every decision node. Charge the lists to the count-word budget.
        self.words += ones.len().div_ceil(4) as usize + free.len().div_ceil(4) as usize;
        let indices = |m: Mask<N>| m.indices().map(|i| i as u16).collect();
        let (ones, free) = (indices(ones), indices(free));
        self.push(count, Kind::Assign { child, ones, free })
    }

    fn branch(&mut self, rows: &[Clause<N>], active: Mask<N>, depth: usize) -> Res<usize> {
        let visible = active.intersect(self.projected);
        if depth > 0
            && visible == active
            && let Some(id) = self.words(rows, active)?
        {
            return Ok(id);
        }
        let (part, bit) = split(
            rows,
            if visible == Mask::EMPTY {
                active
            } else {
                visible
            },
            visible != active,
            self.b,
        )?;
        if part != active {
            // Propagation can disconnect clauses that were initially linked.
            let (left, right) = rows.iter().copied().partition(|c| c.vars().overlaps(part));
            let a = self.solve(left, part, Mask::EMPTY, Mask::EMPTY, depth + 1)?;
            if a == DEAD {
                return Ok(DEAD);
            }
            let b = self.solve(
                right,
                active.without(part),
                Mask::EMPTY,
                Mask::EMPTY,
                depth + 1,
            )?;
            if b == DEAD {
                return Ok(DEAD);
            }
            let count = &self.nodes[a].count * &self.nodes[b].count;
            return self.push(count, Kind::Product(a, b));
        }

        if depth == 0
            && visible == active
            && let Some(id) = self.separate(rows, active)?
        {
            return Ok(id);
        }
        let low = self.solve(rows.to_vec(), active, bit, Mask::EMPTY, depth + 1)?;
        if visible == Mask::EMPTY && low != DEAD {
            return Ok(low);
        }
        let high = self.solve(rows.to_vec(), active, bit, bit, depth + 1)?;
        if low == DEAD {
            return Ok(high);
        }
        if high == DEAD {
            return Ok(low);
        }
        let count = &self.nodes[low].count + &self.nodes[high].count;
        self.push(count, Kind::Choice(low, high))
    }
}

// Merge intersecting supports. Also score occurrences in short clauses,
// breaking ties by input order to make the rank map reproducible.
fn split<const N: usize>(
    rows: &[Clause<N>],
    candidates: Mask<N>,
    projected_only: bool,
    b: &mut Budget,
) -> Res<(Mask<N>, Mask<N>)> {
    let mut groups = Vec::<Mask<N>>::new();
    let mut scores = [[0u64; 128]; N];
    for c in rows {
        let mut group = c.vars();
        let bits = group.intersect(candidates);
        b.tick(1 + groups.len() as u64 + bits.len() as u64)?;
        // A frequent projected bit can release many hidden literals
        // at once, even if it mostly occurs in long clauses.
        let weight = if projected_only {
            1
        } else {
            1 << 8u32.saturating_sub(group.len())
        };
        for i in bits.indices() {
            scores[i / 128][i % 128] += weight;
        }
        groups.retain(|&g| {
            if !group.overlaps(g) {
                true
            } else {
                group = group.union(g);
                false
            }
        });
        groups.push(group);
    }
    let pivot = scores
        .as_flattened()
        .iter()
        .enumerate()
        .max_by_key(|(_, score)| *score)
        .unwrap()
        .0;
    Ok((groups[0], Mask::bit(pivot)))
}

impl Dpll {
    pub(super) fn new(
        formula: &Term,
        variables: &HashMap<String, Sort>,
        selected: &HashSet<&str>,
        b: &mut Budget,
    ) -> Res<Option<Self>> {
        if !matches!(formula.0.op.as_str(), "and" | "or")
            || variables.is_empty()
            || variables.len() > (Lit::MAX - 1) as usize
            || variables.values().any(|s| *s != Sort::Bool)
        {
            return Ok(None);
        }
        // Some small diagrams require exponential branching. Reserve work
        // for the diagram path, charging this attempt even on a miss.
        // Beyond the dense masks only enumeration is available here.
        // Reserve an eighth for the general diagram in that case.
        let remaining = b.limits.max_work - b.work;
        let mut trial = Budget {
            limits: Limits {
                max_work: if variables.len() > 2048 {
                    remaining - remaining / 8
                } else {
                    remaining / 4
                },
                ..b.limits.clone()
            },
            start: b.start,
            work: 0,
            time_check_in: 0,
        };
        let mut inputs = variables.keys().map(String::as_str).collect::<Vec<_>>();
        inputs.sort_unstable();
        let compile = match inputs.len() {
            0..=128 => Self::compile::<1>,
            129..=256 => Self::compile::<2>,
            257..=1024 => Self::compile::<8>,
            1025..=2048 => Self::compile::<16>,
            _ => Self::sparse,
        };
        let result = if selected.len() >= 64 && selected.len() < inputs.len() {
            Self::blocked(formula, &inputs, selected, &mut trial).and_then(|tree| match tree {
                Some(_) => Ok(tree),
                None => compile(formula, &inputs, selected, &mut trial),
            })
        } else {
            compile(formula, &inputs, selected, &mut trial)
        };
        b.tick(trial.work)?;
        b.check_time()?;
        // All failures here are local resource limits. A partial DAG never
        // supplies a count or a sample.
        Ok(result.unwrap_or(None))
    }

    fn compile<const N: usize>(
        formula: &Term,
        inputs: &[&str],
        selected: &HashSet<&str>,
        b: &mut Budget,
    ) -> Res<Option<Self>> {
        let Some(factors) = factors(formula, inputs, b)? else {
            return Ok(None);
        };
        let rows = factors
            .iter()
            .map(|row| {
                let mut c = Clause {
                    pos: Mask::<N>::EMPTY,
                    neg: Mask::EMPTY,
                };
                for &(i, pos) in row {
                    let bits = if pos { &mut c.pos } else { &mut c.neg };
                    *bits = bits.union(Mask::bit(i));
                }
                c
            })
            .collect::<Vec<_>>();
        let projected = inputs
            .iter()
            .enumerate()
            .filter(|(_, x)| selected.contains(**x))
            .fold(Mask::EMPTY, |mask, (i, _)| mask.union(Mask::bit(i)));
        let mut compiler = Compiler {
            cache_left: b.limits.max_clauses / N,
            live_left: b.limits.max_clauses / N,
            b,
            projected,
            nodes: Vec::new(),
            words: 0,
            cache: HashMap::new(),
        };
        compiler.push(BigUint::ZERO, Kind::Terminal)?;
        compiler.push(BigUint::from(1u8), Kind::Terminal)?;
        let mut definitions = Vec::new();
        let root = match compiler.parity(&rows, inputs.len())? {
            Some(root) => root,
            None if let Some(root) = compiler.local(&rows, inputs.len())? => root,
            None if enumerate::can_enumerate(inputs.len(), projected.len() as usize)
                && let Some(tree) = Self::enumerate(
                    formula,
                    inputs,
                    factors,
                    projected.indices().collect(),
                    compiler.b,
                )? =>
            {
                return Ok(Some(tree));
            }
            None if inputs.len() > 1024 => return Ok(None),
            None if projected.len() as usize != inputs.len()
                || rows.iter().any(|c| c.vars().len() <= 2) =>
            {
                compiler.reduced_root(rows, inputs.len(), &mut definitions)?
            }
            None => compiler.solve(rows, projected, Mask::EMPTY, Mask::EMPTY, 0)?,
        };
        Ok(Some(Self {
            replay: replay::Replay::new(formula, compiler.b)?,
            names: inputs.iter().map(|x| x.to_string()).collect(),
            definitions,
            nodes: compiler.nodes,
            root,
            words: compiler.words,
        }))
    }

    pub(super) fn count(&self) -> &BigUint {
        &self.nodes[self.root].count
    }

    pub(super) fn storage(&self) -> (usize, usize) {
        (self.nodes.len(), self.words)
    }

    pub(super) fn unrank(&self, rank: &BigUint) -> BTreeMap<String, Scalar> {
        let mut bits = vec![false; self.names.len()];
        let mut stack = vec![(self.root, rank.clone())];
        while let Some((id, mut r)) = stack.pop() {
            match self.nodes[id].kind {
                Kind::Models(ref models) => {
                    let model = &models[usize::try_from(r).unwrap()];
                    for (i, bit) in bits.iter_mut().enumerate() {
                        *bit = model[i / 64] & (1 << (i % 64)) != 0;
                    }
                }
                Kind::Blocked(ref plan) => plan.unrank(&r, &mut bits),
                Kind::Local(ref plan) => plan.unrank(&r, &mut bits),
                Kind::Words(ref table) => table.unrank(&r, &mut bits),
                Kind::Separate(ref plan) => plan.unrank(&r, &mut bits),
                Kind::Parity(ref plan) => plan.unrank(&r, &mut bits),
                Kind::Terminal => debug_assert_eq!(id, UNIT),
                Kind::Assign {
                    child,
                    ref ones,
                    ref free,
                } => {
                    for &i in ones {
                        bits[i as usize] = true;
                    }
                    for &i in free {
                        bits[i as usize] = r.bit(0);
                        r >>= 1usize;
                    }
                    stack.push((child, r));
                }
                Kind::Choice(a, b) => {
                    let left = &self.nodes[a].count;
                    stack.push(if &r < left { (a, r) } else { (b, r - left) });
                }
                Kind::Product(a, b) => {
                    let radix = &self.nodes[a].count;
                    stack.push((a, &r % radix));
                    stack.push((b, r / radix));
                }
            }
        }
        for def in self.definitions.iter().rev() {
            def.restore(&mut bits);
        }
        self.names
            .iter()
            .enumerate()
            .map(|(i, n)| (n.clone(), Scalar::Bool(bits[i])))
            .collect()
    }
}
