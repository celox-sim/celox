//! Count binary matrices with prescribed row and column sums.
use super::*;
use std::collections::BTreeSet;

const SIDE: usize = 8;
type Need = [u8; SIDE];

type Cell<'a> = (&'a str, u32);

struct Line<'a> {
    cells: BTreeSet<Cell<'a>>,
    quota: u64,
}

struct Grid<'a> {
    rows: Vec<Line<'a>>,
    columns: Vec<Line<'a>>,
}

/// Recursively collect distinct 1-bit cells (`@v` of `Bv(1)` or `(_ extract b b) @v`
/// of `Bv(w <= SIDE)`) summed without wraparound through `bvadd` and `zero_extend`
/// trees (covering both flat `sum() with` and `$countones` popcount trees).
fn collect_sum_bits<'a>(
    t: &'a Term,
    cells: &mut BTreeSet<Cell<'a>>,
    b: &mut Budget,
    depth: usize,
) -> Res<Option<usize>> {
    b.tick(1)?;
    if depth > b.limits.max_depth {
        return Ok(None);
    }
    match operation(t)? {
        Op::Zext => collect_sum_bits(&t.0.args[0], cells, b, depth + 1),
        Op::Add => {
            let Some(c1) = collect_sum_bits(&t.0.args[0], cells, b, depth + 1)? else {
                return Ok(None);
            };
            let Some(c2) = collect_sum_bits(&t.0.args[1], cells, b, depth + 1)? else {
                return Ok(None);
            };
            let total = c1 + c2;
            if total > SIDE || !matches!(t.0.sort, Sort::Bv(w) if mask(w) >= total as u64) {
                return Ok(None);
            }
            Ok(Some(total))
        }
        Op::Variable(_) if t.0.sort == Sort::Bv(1) => {
            let Some(name) = t.0.op.strip_prefix('@') else {
                return Ok(None);
            };
            if !cells.insert((name, 0)) || cells.len() > SIDE {
                return Ok(None);
            }
            Ok(Some(1))
        }
        Op::Extract(hi, lo) if hi == lo => {
            let base = &t.0.args[0];
            let Some(name) = base.0.op.strip_prefix('@') else {
                return Ok(None);
            };
            let Sort::Bv(w) = base.0.sort else {
                return Ok(None);
            };
            if w as usize > SIDE || hi >= w || !cells.insert((name, hi)) || cells.len() > SIDE {
                return Ok(None);
            }
            Ok(Some(1))
        }
        _ => Ok(None),
    }
}

fn parse_line<'a>(t: &'a Term, b: &mut Budget) -> Res<Option<Line<'a>>> {
    let Some((x, y)) = functional::equation(t, b)? else {
        return Ok(None);
    };
    let (sum, quota) = match (operation(x)?, operation(y)?) {
        (Op::Add | Op::Zext, Op::Word(k)) => (x, k),
        (Op::Word(k), Op::Add | Op::Zext) => (y, k),
        _ => return Ok(None),
    };
    let mut cells = BTreeSet::new();
    let Some(count) = collect_sum_bits(sum, &mut cells, b, 0)? else {
        return Ok(None);
    };
    if count < 2 || count != cells.len() {
        return Ok(None);
    }
    // The reduction must equal an integer sum even when all bits are set.
    if !matches!(sum.0.sort, Sort::Bv(w) if mask(w) >= cells.len() as u64) {
        return Ok(None);
    }
    Ok(Some(Line { cells, quota }))
}

impl<'a> Grid<'a> {
    fn parse(formula: &'a Term, n: usize, b: &mut Budget) -> Res<Option<Self>> {
        let root = functional::predicate(formula, b)?;
        if !(4..=SIDE * SIDE).contains(&n) || root.0.op != "and" {
            return Ok(None);
        }
        let mut pending = vec![root];
        let mut seen = HashSet::new();
        let mut rows: Vec<Line<'a>> = Vec::new();
        let mut columns = Vec::new();
        while let Some(t) = pending.pop() {
            b.tick(1)?;
            if !seen.insert(t) {
                continue;
            }
            let t = functional::predicate(t, b)?;
            if t.0.op == "true" {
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
        // Every cell occurs once on each side, at a unique intersection.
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
    if variables.len() < 2 {
        return Ok(false);
    }
    let mut total_bits = 0usize;
    for sort in variables.values() {
        let Sort::Bv(w) = *sort else {
            return Ok(false);
        };
        if w as usize > SIDE {
            return Ok(false);
        }
        total_bits = total_bits.saturating_add(w as usize);
    }
    if !(4..=SIDE * SIDE).contains(&total_bits) {
        return Ok(false);
    }
    Ok(Grid::parse(formula, total_bits, b)?.is_some_and(|g| g.inconsistent()))
}

struct Row {
    cells: Vec<(String, u32)>,
    masks: Vec<u8>,
    counts: HashMap<Need, u64>,
}

pub(super) struct Quotas {
    widths: Vec<(String, u32)>,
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
        let mut widths = Vec::with_capacity(inputs.len());
        let mut total_bits = 0usize;
        let mut shown_bits = 0usize;
        for x in inputs {
            let Sort::Bv(w) = x.sort else {
                return Ok(None);
            };
            if w as usize > SIDE {
                return Ok(None);
            }
            widths.push((x.name.clone(), w));
            total_bits = total_bits.saturating_add(w as usize);
            if selected.contains(x.name.as_str()) {
                shown_bits += w as usize;
            }
        }
        let Some(mut grid) = Grid::parse(formula, total_bits, b)? else {
            return Ok(None);
        };
        let mut table = Self {
            widths,
            rows: Vec::new(),
            initial: [0; SIDE],
            nodes: 0,
            total: BigUint::ZERO,
        };
        if grid.inconsistent() {
            return Ok(Some(table));
        }

        let visible = |l: &Line<'_>| {
            l.cells
                .iter()
                .filter(|&&(name, _)| selected.contains(name))
                .count()
        };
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
        let shown = shown_bits / grid.columns.len();
        for (i, c) in grid.columns.iter().enumerate() {
            table.initial[i] = c.quota as u8;
        }
        for line in grid.rows {
            let cells = grid
                .columns
                .iter()
                .map(|c| {
                    let &(name, bit) = line.cells.intersection(&c.cells).next().unwrap();
                    (name.to_owned(), bit)
                })
                .collect();
            let end = 1usize << grid.columns.len();
            b.tick(end as u64)?;
            let masks = (0..end)
                .filter(|m| u64::from(m.count_ones()) == line.quota)
                .map(|m| m as u8)
                .collect();
            table.rows.push(Row {
                cells,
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
        let mut model: BTreeMap<String, Scalar> = self
            .widths
            .iter()
            .map(|(name, width)| {
                (
                    name.clone(),
                    Scalar::Bv {
                        width: *width,
                        value: 0,
                    },
                )
            })
            .collect();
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
            for (j, (name, bit)) in row.cells.iter().enumerate() {
                if (mask >> j) & 1 != 0
                    && let Some(Scalar::Bv { value, .. }) = model.get_mut(name)
                {
                    *value |= 1u64 << bit;
                }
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

    #[test]
    fn packed_row_words_with_extract_columns_hit_quotas() {
        let rows: Vec<_> = (0..4).map(|r| var(format!("g{r}"), Sort::Bv(4))).collect();
        let bit_at = |r: usize, c: u32| {
            let b = node(
                Sort::Bv(1),
                format!("(_ extract {c} {c})"),
                vec![rows[r].clone()],
            );
            node(Sort::Bv(32), "(_ zero_extend 31)", vec![b])
        };
        let add_tree = |mut terms: Vec<Term>| {
            while terms.len() > 1 {
                let mut next = Vec::new();
                let mut it = terms.into_iter();
                while let Some(a) = it.next() {
                    next.push(match it.next() {
                        Some(b) => node(Sort::Bv(32), "bvadd", vec![a, b]),
                        None => a,
                    });
                }
                terms = next;
            }
            terms.pop().unwrap()
        };
        let row_quotas = [2u64, 1, 2, 1];
        let col_quotas = [2u64, 1, 2, 1];
        let mut formula = boolv(true);
        for (r, &q) in row_quotas.iter().enumerate() {
            let sum = add_tree((0..4).map(|c| bit_at(r, c)).collect());
            formula = and(formula, eq(sum, bv(32, q)));
        }
        for (c, &q) in col_quotas.iter().enumerate() {
            let sum = add_tree((0..4).map(|r| bit_at(r, c as u32)).collect());
            formula = and(formula, eq(sum, bv(32, q)));
        }
        let projection: Env = rows
            .iter()
            .enumerate()
            .map(|(i, t)| (format!("r{i}"), t.clone()))
            .collect();
        let sampler = UniformSampler::new(&formula, &projection, Limits::default()).unwrap();
        assert!(matches!(sampler.plan.as_ref(), Plan::Quotas(_)));
        let mut expected = HashSet::new();
        for m in 0..65_536u32 {
            let r_ok =
                (0..4).all(|r| u64::from(((m >> (4 * r)) & 0xf).count_ones()) == row_quotas[r]);
            let c_ok = (0..4).all(|c| {
                u64::from(((0..4).filter(|&r| (m >> (4 * r + c)) & 1 != 0).count()) as u32)
                    == col_quotas[c]
            });
            if r_ok && c_ok {
                expected.insert([
                    u64::from(m & 0xf),
                    u64::from((m >> 4) & 0xf),
                    u64::from((m >> 8) & 0xf),
                    u64::from((m >> 12) & 0xf),
                ]);
            }
        }
        assert_eq!(sampler.count(), &BigUint::from(expected.len()));
        for i in 0..expected.len() {
            let model = sampler.model_at(&i.into()).unwrap();
            assert!(model.original_formula_validated);
            let vals = [
                model.context_values["r0"].word(),
                model.context_values["r1"].word(),
                model.context_values["r2"].word(),
                model.context_values["r3"].word(),
            ];
            assert!(expected.remove(&vals));
        }

        // Also check 8x8 packed-word inconsistent quotas closes with 0 decisions.
        let rows8: Vec<_> = (0..8).map(|r| var(format!("w{r}"), Sort::Bv(8))).collect();
        let bit8 = |r: usize, c: u32| {
            let b = node(
                Sort::Bv(1),
                format!("(_ extract {c} {c})"),
                vec![rows8[r].clone()],
            );
            node(Sort::Bv(32), "(_ zero_extend 31)", vec![b])
        };
        let mut unsat_f = boolv(true);
        for r in 0..8 {
            let sum = add_tree((0..8).map(|c| bit8(r, c)).collect());
            unsat_f = and(unsat_f, eq(sum, bv(32, 4)));
        }
        for c in 0..8 {
            let sum = add_tree((0..8).map(|r| bit8(r, c as u32)).collect());
            unsat_f = and(unsat_f, eq(sum, bv(32, if c == 7 { 5 } else { 4 })));
        }
        let outcome = solve_seeded(&unsat_f, &Env::new(), Limits::default(), 7);
        assert_eq!(outcome.verdict, Verdict::Unsat);
        assert_eq!(outcome.stats.decisions, 0);
    }
}
