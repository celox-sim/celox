//! Count binary matrices with prescribed row and column sums.
use super::*;
use std::collections::BTreeSet;

const SIDE: usize = 8;
type Need = [u8; SIDE];

struct Line<'a> {
    cells: BTreeSet<&'a str>,
    quota: u64,
}

struct Grid<'a> {
    rows: Vec<Line<'a>>,
    columns: Vec<Line<'a>>,
}

fn parse_line<'a>(t: &'a Term, b: &mut Budget) -> Res<Option<Line<'a>>> {
    let Some((x, y)) = functional::equation(t, b)? else {
        return Ok(None);
    };
    let (sum, quota) = match (operation(x)?, operation(y)?) {
        (Op::Add, Op::Word(k)) => (x, k),
        (Op::Word(k), Op::Add) => (y, k),
        _ => return Ok(None),
    };
    let mut pending = vec![sum];
    let mut cells = BTreeSet::new();
    while let Some(t) = pending.pop() {
        b.tick(1)?;
        match operation(t)? {
            Op::Add => pending.extend(&t.0.args),
            Op::Zext => {
                let bit = &t.0.args[0];
                let Some(name) = bit.0.op.strip_prefix('@') else {
                    return Ok(None);
                };
                if bit.0.sort != Sort::Bv(1) || !cells.insert(name) || cells.len() > SIDE {
                    return Ok(None);
                }
            }
            _ => return Ok(None),
        }
    }
    // The reduction must equal an integer sum even when all bits are set.
    if !matches!(sum.0.sort, Sort::Bv(w) if mask(w) >= cells.len() as u64) {
        return Ok(None);
    }
    Ok(Some(Line { cells, quota }))
}

impl<'a> Grid<'a> {
    fn parse(formula: &'a Term, n: usize, b: &mut Budget) -> Res<Option<Self>> {
        if !(4..=SIDE * SIDE).contains(&n) || formula.0.op != "and" {
            return Ok(None);
        }
        let mut pending = vec![formula];
        let mut seen = HashSet::new();
        let mut rows: Vec<Line<'a>> = Vec::new();
        let mut columns = Vec::new();
        while let Some(t) = pending.pop() {
            b.tick(1)?;
            if !seen.insert(t) || t.0.op == "true" {
                continue;
            }
            if t.0.op == "and" {
                pending.extend(&t.0.args);
                continue;
            }
            let Some(line) = parse_line(t, b)? else {
                return Ok(None);
            };
            // Lines intersecting the first row must be columns.
            let group = if rows
                .first()
                .is_some_and(|r| !r.cells.is_disjoint(&line.cells))
            {
                &mut columns
            } else {
                &mut rows
            };
            if group.len() == SIDE || group.iter().any(|r| !r.cells.is_disjoint(&line.cells)) {
                return Ok(None);
            }
            group.push(line);
        }
        // Every variable occurs once on each side, at a unique intersection.
        if rows.len() * columns.len() != n
            || rows.iter().any(|r| r.cells.len() != columns.len())
            || columns.iter().any(|c| c.cells.len() != rows.len())
            || rows
                .iter()
                .any(|r| columns.iter().any(|c| r.cells.is_disjoint(&c.cells)))
        {
            return Ok(None);
        }
        Ok(Some(Self { rows, columns }))
    }

    fn inconsistent(&self) -> bool {
        let sum = |lines: &[Line<'_>]| lines.iter().map(|l| u128::from(l.quota)).sum::<u128>();
        self.rows
            .iter()
            .chain(&self.columns)
            .any(|l| l.quota > l.cells.len() as u64)
            || sum(&self.rows) != sum(&self.columns)
    }
}

pub(in crate::finite) fn inconsistent_quotas(
    formula: &Term,
    variables: &HashMap<String, Sort>,
    b: &mut Budget,
) -> Res<bool> {
    if formula.0.op != "and"
        || !(4..=SIDE * SIDE).contains(&variables.len())
        || variables.values().any(|sort| *sort != Sort::Bv(1))
    {
        return Ok(false);
    }
    Ok(Grid::parse(formula, variables.len(), b)?.is_some_and(|g| g.inconsistent()))
}

struct Row {
    names: Vec<String>,
    masks: Vec<u8>,
    counts: HashMap<Need, u64>,
}

pub(super) struct Quotas {
    rows: Vec<Row>,
    initial: Need,
    nodes: usize,
    pub(super) total: BigUint,
}

fn advance(mut need: Need, mask: u8, left: usize) -> Option<Need> {
    for (i, cell) in need.iter_mut().enumerate() {
        *cell = cell.checked_sub((mask >> i) & 1)?;
        if *cell as usize > left {
            return None;
        }
    }
    Some(need)
}

// Permuting columns preserves suffix counts. Every labeled row still
// contributes separately, even if several lead to the same sorted key.
fn key(mut need: Need) -> Need {
    need.sort_unstable();
    need
}

impl Quotas {
    pub(super) fn new(
        formula: &Term,
        inputs: &[Input],
        selected: &HashSet<&str>,
        b: &mut Budget,
    ) -> Res<Option<Self>> {
        if inputs.iter().any(|x| x.sort != Sort::Bv(1)) {
            return Ok(None);
        }
        let Some(mut grid) = Grid::parse(formula, inputs.len(), b)? else {
            return Ok(None);
        };
        let mut table = Self {
            rows: Vec::new(),
            initial: [0; SIDE],
            nodes: 0,
            total: BigUint::ZERO,
        };
        if grid.inconsistent() {
            return Ok(Some(table));
        }

        let visible = |l: &Line<'_>| l.cells.iter().filter(|&&x| selected.contains(x)).count();
        let complete = |lines: &[Line<'_>]| {
            lines
                .iter()
                .all(|l| visible(l) == 0 || visible(l) == l.cells.len())
        };
        if !complete(&grid.rows) {
            if !complete(&grid.columns) {
                return Ok(None);
            }
            std::mem::swap(&mut grid.rows, &mut grid.columns);
        }
        grid.rows.sort_by_key(|l| visible(l) == 0);
        let shown = selected.len() / grid.columns.len();
        for (i, c) in grid.columns.iter().enumerate() {
            table.initial[i] = c.quota as u8;
        }
        for line in grid.rows {
            let names = grid
                .columns
                .iter()
                .map(|c| (*line.cells.intersection(&c.cells).next().unwrap()).to_owned())
                .collect();
            let end = 1usize << grid.columns.len();
            b.tick(end as u64)?;
            let masks = (0..end)
                .filter(|m| u64::from(m.count_ones()) == line.quota)
                .map(|m| m as u8)
                .collect();
            table.rows.push(Row {
                names,
                masks,
                counts: HashMap::new(),
            });
        }
        let count = table.count(0, table.initial, shown, b)?;
        table.total = count.into();
        Ok(Some(table))
    }

    fn count(&mut self, i: usize, need: Need, shown: usize, b: &mut Budget) -> Res<u64> {
        if i == self.rows.len() {
            return Ok(1);
        }
        let state = key(need);
        if let Some(&n) = self.rows[i].counts.get(&state) {
            return Ok(n);
        }
        self.nodes += 1;
        if self.nodes > b.limits.max_terms || self.nodes + 1 > b.limits.max_clauses {
            return Err("uniform quota table limit exceeded".into());
        }
        let mut total = 0;
        let left = self.rows.len() - i - 1;
        b.tick(1 + self.rows[i].masks.len() as u64 * SIDE as u64)?;
        for j in 0..self.rows[i].masks.len() {
            if let Some(next) = advance(need, self.rows[i].masks[j], left) {
                total += self.count(i + 1, next, shown, b)?;
            }
        }
        // At most binomial(8,4)^8 completions fit in u64. Compute all
        // successors even for hidden rows so any column order can replay.
        if i >= shown {
            total = total.min(1);
        }
        self.rows[i].counts.insert(state, total);
        Ok(total)
    }

    pub(super) fn storage(&self) -> (usize, usize) {
        (
            self.nodes,
            self.nodes + self.total.bits().div_ceil(64) as usize,
        )
    }

    pub(super) fn unrank(&self, rank: &BigUint) -> BTreeMap<String, Scalar> {
        let mut rank = u64::try_from(rank).expect("bounded matrix count");
        let mut need = self.initial;
        let mut model = BTreeMap::new();
        for (i, row) in self.rows.iter().enumerate() {
            let left = self.rows.len() - i - 1;
            let (mask, after) = row
                .masks
                .iter()
                .find_map(|&mask| {
                    let after = advance(need, mask, left)?;
                    let ways = if left == 0 {
                        1
                    } else {
                        self.rows[i + 1].counts[&key(after)]
                    };
                    if rank < ways {
                        return Some((mask, after));
                    }
                    rank -= ways;
                    None
                })
                .expect("valid matrix rank");
            for (j, name) in row.names.iter().enumerate() {
                model.insert(
                    name.clone(),
                    Scalar::Bv {
                        width: 1,
                        value: u64::from((mask >> j) & 1),
                    },
                );
            }
            need = after;
        }
        model
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{and, boolv, bv, eq, node, var};

    fn grid(rows: &[u64], cols: &[u64], width: u32) -> (Term, Vec<Term>) {
        let bits: Vec<_> = (0..rows.len() * cols.len())
            .map(|i| var(format!("b{i:02}"), Sort::Bv(1)))
            .collect();
        let ext: Vec<_> = bits
            .iter()
            .map(|x| {
                node(
                    Sort::Bv(width),
                    format!("(_ zero_extend {})", width - 1),
                    vec![x.clone()],
                )
            })
            .collect();
        let mut formula = boolv(true);
        let mut add = |line: Vec<Term>, quota| {
            let sum = line
                .into_iter()
                .reduce(|x, y| node(Sort::Bv(width), "bvadd", vec![x, y]))
                .unwrap();
            formula = and(formula.clone(), eq(bv(width, quota), sum));
        };
        for (r, &quota) in rows.iter().enumerate() {
            add(ext[r * cols.len()..(r + 1) * cols.len()].to_vec(), quota);
        }
        for (c, &quota) in cols.iter().enumerate() {
            add(
                ext.iter().skip(c).step_by(cols.len()).cloned().collect(),
                quota,
            );
        }
        (formula, bits)
    }

    #[test]
    fn labeled_rows_columns_and_hidden_completions() {
        for (rows, cols) in [
            ([2, 1, 2], [1, 2, 1, 1]),
            ([2, 2, 2], [2, 2, 1, 1]),
            ([0, 4, 1], [1, 2, 1, 1]),
            ([3, 3, 0], [3, 3, 0, 0]),
            ([2, 2, 2], [2, 2, 1, 2]),
        ] {
            let (formula, bits) = grid(&rows, &cols, 4);
            let feasible: Vec<_> = (0..4096u32)
                .filter(|&m| {
                    let pop = |v: u32| u64::from((m & v).count_ones());
                    rows.iter()
                        .enumerate()
                        .all(|(i, &r)| pop(15 << (4 * i)) == r)
                        && cols.iter().enumerate().all(|(i, &c)| pop(0x111 << i) == c)
                })
                .collect();
            for mask in [0, 0xf, 0xf0f, 0x222, 0x999, 0xfff, 1] {
                let projection: Env = bits
                    .iter()
                    .enumerate()
                    .filter(|(i, _)| mask & (1u32 << i) != 0)
                    .map(|(i, x)| (format!("p{i}"), x.clone()))
                    .collect();
                let sampler =
                    UniformSampler::new(&formula, &projection, Limits::default()).unwrap();
                if mask != 1 {
                    assert!(matches!(sampler.plan.as_ref(), Plan::Quotas(_)));
                }
                let mut expected: HashSet<_> = feasible.iter().map(|m| m & mask).collect();
                assert_eq!(sampler.count(), &BigUint::from(expected.len()));
                for i in 0..expected.len() {
                    let model = sampler.model_at(&i.into()).unwrap();
                    assert!(model.original_formula_validated);
                    let m = model
                        .assignments
                        .values()
                        .enumerate()
                        .fold(0u32, |m, (j, b)| m | ((b.word() as u32) << j));
                    assert!(expected.remove(&(m & mask)));
                }
            }
        }
    }

    #[test]
    fn seeded_hybrid_closes_inconsistent_quotas_before_search() {
        let (formula, _) = grid(&[4; 8], &[4, 4, 4, 4, 4, 4, 4, 5], 32);
        let outcome = solve_seeded(&formula, &Env::new(), Limits::default(), 42);
        assert_eq!(outcome.verdict, Verdict::Unsat);
        assert_eq!(outcome.stats.decisions, 0);
        assert_eq!(outcome.stats.base_clauses, 2);

        let (wrapped, _) = grid(&[0, 0, 0], &[1, 1, 1, 1], 2);
        let result = solve_seeded(&wrapped, &Env::new(), Limits::default(), 42);
        assert_eq!(result.verdict, Verdict::Sat);
        assert!(result.original_formula_validated);
    }

    #[test]
    fn wrapping_row_sums_can_disagree_with_column_totals() {
        let (formula, bits) = grid(&[0, 0, 0], &[1, 1, 1, 1], 2);
        let projection: Env = bits
            .into_iter()
            .enumerate()
            .map(|(i, x)| (i.to_string(), x))
            .collect();
        let sampler = UniformSampler::new(&formula, &projection, Limits::default()).unwrap();
        assert!(!matches!(sampler.plan.as_ref(), Plan::Quotas(_)));
        assert_eq!(sampler.count(), &BigUint::from(3u8));
    }
}
