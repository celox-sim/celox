//! Choose a variable elimination order before allocating any count tables.
use super::*;

pub(super) fn plan(graph: &[u128], ternary: bool, b: &mut Budget) -> Res<(Vec<usize>, Vec<u128>)> {
    let mut order = greedy(graph.to_vec(), b)?;
    let mut separators = vec![0; graph.len()];
    let entries = layout(graph, &order, &mut separators, b)?;
    // Skip local search when the greedy tables are small and likely to fit.
    let threshold = (2 * b.limits.max_clauses as u128).min(1 << 20);
    if ternary && entries > threshold {
        improve(graph, &mut order, entries, &mut separators, b)?;
        layout(graph, &order, &mut separators, b)?;
    }
    Ok((order, separators))
}

// Start with minimum fill. Greedy decisions can leave a few extremely
// expensive separators even on graphs with three occurrences per variable.
fn greedy(mut graph: Vec<u128>, b: &mut Budget) -> Res<Vec<usize>> {
    let mut order = Vec::with_capacity(graph.len());
    let mut live = (1u128 << graph.len()) - 1;
    while live != 0 {
        let mut best = (u32::MAX, 0, 0);
        for i in Mask([live]).indices() {
            let adjacent = graph[i] & live;
            b.tick(1 + adjacent.count_ones() as u64)?;
            let fill = Mask([adjacent])
                .indices()
                .map(|j| (adjacent & !graph[j]).count_ones() - 1)
                .sum();
            best = best.min((fill, adjacent.count_ones(), i));
        }
        let i = best.2;
        live &= !(1 << i);
        let separator = graph[i] & live;
        for j in Mask([separator]).indices() {
            graph[j] |= separator & !(1 << j);
        }
        order.push(i);
    }
    Ok(order)
}

// Score the total number of conditional counts, rather than just the
// largest separator. The masks also give the exact bags for the final plan.
fn layout(graph: &[u128], order: &[usize], separators: &mut [u128], b: &mut Budget) -> Res<u128> {
    let mut adj = [0u128; 127];
    adj[..graph.len()].copy_from_slice(graph);
    let mut cost = 0u128;
    let mut work = graph.len() as u64;
    for (&i, sep) in order.iter().zip(separators) {
        *sep = adj[i];
        let width = sep.count_ones();
        cost += 1u128 << width;
        work += width as u64;
        for j in Mask([*sep]).indices() {
            adj[j] = (adj[j] | *sep) & !(1 << i | 1 << j);
        }
    }
    b.tick(work)?;
    Ok(cost)
}

fn improve(
    graph: &[u128],
    order: &mut [usize],
    mut best: u128,
    separators: &mut [u128],
    b: &mut Budget,
) -> Res<()> {
    const STEPS: u64 = 30_000;
    const PASSES: usize = 4;
    // Reserve most of the compiler's remaining work for filling the tables
    // or branching if no feasible order is found.
    let stop = b.work + (b.limits.max_work - b.work) / 6;
    // Reinsert one vertex at a time. Gradually reduce the allowed
    // increase so the search can leave local minima. This deterministic
    // stream never supplies rank entropy or changes which tuples count.
    let mut state = 42u64;
    let mut next = || {
        state = state.wrapping_mul(6364136223846793005).wrapping_add(1);
        (state >> 32) as u32
    };
    let mut trial = order.to_vec();

    for _ in 0..PASSES {
        let mut current = best;
        trial.copy_from_slice(order);
        for step in (1..=STEPS).rev() {
            if b.work >= stop {
                return Ok(());
            }
            let from = next() as usize % order.len();
            let to = next() as usize % order.len();
            let v = trial.remove(from);
            trial.insert(to, v);
            let score = layout(graph, &trial, separators, b)?;
            // Start with a quarter of the current cost per unit of noise,
            // cooling as (step / STEPS)^4. Leading zeroes give a geometric
            // tail, occasionally allowing a larger uphill move.
            let scale = step * step * 1024 / (STEPS * STEPS);
            let noise = 1 + next().leading_zeros() as u128;
            let allowance = (current / 1024)
                .saturating_mul(scale.pow(2) as u128)
                .saturating_mul(noise)
                / 4096;
            if score <= current.saturating_add(allowance) {
                current = score;
                if current < best {
                    best = current;
                    order.copy_from_slice(&trial);
                }
            } else {
                trial.remove(to);
                trial.insert(from, v);
            }
        }
    }
    Ok(())
}
