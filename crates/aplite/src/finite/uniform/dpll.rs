//! Compile Boolean clauses to a counted decision DAG. Only projected
//! decisions add counts. An entirely hidden component needs one witness.
use super::*;

#[derive(Clone, Copy, Default, Hash, PartialEq, Eq)]
struct Clause {
    pos: u128,
    neg: u128,
}

impl Clause {
    fn vars(self) -> u128 {
        self.pos | self.neg
    }
}

// Accept only conjunctions of disjunctions of Boolean literals. Do not
// distribute arbitrary formulas or expand shared subexpressions into trees.
fn clauses(formula: &Term, inputs: &[Input], b: &mut Budget) -> Res<Option<Vec<Clause>>> {
    let ids: HashMap<_, _> = inputs
        .iter()
        .enumerate()
        .map(|(i, v)| (v.name.as_str(), 1u128 << i))
        .collect();
    let mut pending = vec![formula];
    let mut seen = HashSet::new();
    let mut result = Vec::new();
    while let Some(t) = pending.pop() {
        b.tick(1)?;
        if !seen.insert(t) || t.0.op == "true" {
            continue;
        }
        if t.0.op == "and" {
            pending.extend(&t.0.args);
            continue;
        }
        let mut c = Clause::default();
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
            let (v, bits) = if literal.0.op == "not" {
                (&literal.0.args[0], &mut c.neg)
            } else {
                (literal, &mut c.pos)
            };
            let Some(id) = v.0.op.strip_prefix('@').and_then(|name| ids.get(name)) else {
                return Ok(None);
            };
            *bits |= id;
        }
        if c.pos & c.neg == 0 {
            result.push(c);
        }
    }
    Ok(Some(result))
}

enum Kind {
    Terminal,
    // Free projected bits and true literals fixed by propagation or a branch.
    Assign {
        child: usize,
        ones: u128,
        free: u128,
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
    nodes: Vec<Node>,
    root: usize,
    words: usize,
}

struct Compiler<'a> {
    b: &'a mut Budget,
    projected: u128,
    nodes: Vec<Node>,
    words: usize,
    cache: HashMap<Vec<Clause>, usize>,
    cache_left: usize,
}

impl Compiler<'_> {
    fn push(&mut self, count: BigUint, kind: Kind) -> Res<usize> {
        self.b.tick(1)?;
        self.words += count.bits().div_ceil(64) as usize;
        if self.nodes.len() >= self.b.limits.max_terms || self.words > self.b.limits.max_clauses {
            return Err("uniform counting storage limit exceeded".into());
        }
        self.nodes.push(Node { count, kind });
        Ok(self.nodes.len() - 1)
    }

    fn solve(
        &mut self,
        mut rows: Vec<Clause>,
        scope: u128,
        mut fixed: u128,
        mut ones: u128,
        depth: usize,
    ) -> Res<usize> {
        if depth > self.b.limits.max_depth {
            return Err("uniform counting depth limit exceeded".into());
        }
        loop {
            self.b.tick(1 + rows.len() as u64)?;
            let before = fixed;
            let mut keep = 0;
            for i in 0..rows.len() {
                let mut c = rows[i];
                if c.pos & ones != 0 || c.neg & fixed & !ones != 0 {
                    continue;
                }
                c.pos &= !fixed;
                c.neg &= !fixed;
                if c.vars() == 0 {
                    return Ok(DEAD);
                }
                if c.vars().is_power_of_two() {
                    fixed |= c.vars();
                    ones |= c.pos;
                } else {
                    rows[keep] = c;
                    keep += 1;
                }
            }
            rows.truncate(keep);
            if fixed == before {
                break;
            }
        }
        let active = rows.iter().fold(0, |set, c| set | c.vars());
        // Cache only the live clauses. The path's fixed values and variables
        // freed by satisfied clauses are attached outside the shared node.
        let child = if rows.is_empty() {
            UNIT
        } else if let Some(&id) = self.cache.get(&rows) {
            id
        } else {
            let id = self.branch(&rows, active, depth)?;
            if rows.len() <= self.cache_left {
                self.cache_left -= rows.len();
                self.cache.insert(rows, id);
            }
            id
        };
        let free = self.projected & scope & !(active | fixed);
        if child == DEAD || (ones == 0 && free == 0) {
            return Ok(child);
        }
        let count = &self.nodes[child].count << free.count_ones();
        self.push(count, Kind::Assign { child, ones, free })
    }

    fn branch(&mut self, rows: &[Clause], active: u128, depth: usize) -> Res<usize> {
        let visible = active & self.projected;
        let (part, bit) = split(rows, if visible == 0 { active } else { visible }, self.b)?;
        if part != active {
            // Propagation can disconnect clauses that were initially linked.
            let (left, right) = rows.iter().copied().partition(|c| c.vars() & part != 0);
            let a = self.solve(left, part, 0, 0, depth + 1)?;
            if a == DEAD {
                return Ok(DEAD);
            }
            let b = self.solve(right, active ^ part, 0, 0, depth + 1)?;
            if b == DEAD {
                return Ok(DEAD);
            }
            let count = &self.nodes[a].count * &self.nodes[b].count;
            return self.push(count, Kind::Product(a, b));
        }

        let low = self.solve(rows.to_vec(), active, bit, 0, depth + 1)?;
        if visible == 0 && low != DEAD {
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
fn split(rows: &[Clause], candidates: u128, b: &mut Budget) -> Res<(u128, u128)> {
    let mut groups = Vec::<u128>::new();
    let mut scores = [0u64; 128];
    for c in rows {
        let mut group = c.vars();
        let mut bits = group & candidates;
        b.tick(1 + groups.len() as u64 + bits.count_ones() as u64)?;
        let weight = 1 << 8u32.saturating_sub(group.count_ones());
        while bits != 0 {
            scores[bits.trailing_zeros() as usize] += weight;
            bits &= bits - 1;
        }
        groups.retain(|&g| {
            if group & g == 0 {
                true
            } else {
                group |= g;
                false
            }
        });
        groups.push(group);
    }
    let pivot = scores
        .iter()
        .enumerate()
        .max_by_key(|(_, score)| *score)
        .unwrap()
        .0;
    Ok((groups[0], 1u128 << pivot))
}

impl Dpll {
    pub(super) fn new(
        formula: &Term,
        inputs: &[Input],
        selected: &HashSet<&str>,
        b: &mut Budget,
    ) -> Res<Option<Self>> {
        if !matches!(formula.0.op.as_str(), "and" | "or")
            || inputs.is_empty()
            || inputs.len() > 128
            || inputs.iter().any(|x| x.sort != Sort::Bool)
        {
            return Ok(None);
        }
        // Some small diagrams require exponential branching. Reserve work
        // for the diagram path, charging this attempt even on a miss.
        let mut trial = Budget {
            limits: Limits {
                max_work: (b.limits.max_work - b.work) / 4,
                ..b.limits.clone()
            },
            start: b.start,
            work: 0,
            time_check_in: 0,
        };
        let result = Self::compile(formula, inputs, selected, &mut trial);
        b.tick(trial.work)?;
        b.check_time()?;
        // All failures here are local resource limits. A partial DAG never
        // supplies a count or a sample.
        Ok(result.unwrap_or(None))
    }

    fn compile(
        formula: &Term,
        inputs: &[Input],
        selected: &HashSet<&str>,
        b: &mut Budget,
    ) -> Res<Option<Self>> {
        let Some(rows) = clauses(formula, inputs, b)? else {
            return Ok(None);
        };
        let projected = inputs.iter().enumerate().fold(0, |mask, (i, x)| {
            mask | (u128::from(selected.contains(x.name.as_str())) << i)
        });
        let mut compiler = Compiler {
            cache_left: b.limits.max_clauses,
            b,
            projected,
            nodes: Vec::new(),
            words: 0,
            cache: HashMap::new(),
        };
        compiler.push(BigUint::ZERO, Kind::Terminal)?;
        compiler.push(BigUint::from(1u8), Kind::Terminal)?;
        let root = compiler.solve(rows, projected, 0, 0, 0)?;
        Ok(Some(Self {
            replay: replay::Replay::new(formula, compiler.b)?,
            names: inputs.iter().map(|x| x.name.clone()).collect(),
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
        let mut bits = 0u128;
        let mut stack = vec![(self.root, rank.clone())];
        while let Some((id, mut r)) = stack.pop() {
            match self.nodes[id].kind {
                Kind::Terminal => debug_assert_eq!(id, UNIT),
                Kind::Assign {
                    child,
                    ones,
                    mut free,
                } => {
                    bits |= ones;
                    while free != 0 {
                        if r.bit(0) {
                            bits |= free.isolate_lowest_one();
                        }
                        free &= free - 1;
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
        self.names
            .iter()
            .enumerate()
            .map(|(i, n)| (n.clone(), Scalar::Bool(bits & (1u128 << i) != 0)))
            .collect()
    }
}
