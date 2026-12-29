//! Schedule cyclic components of a timed design independently. A dependency
//! through a packed bus or through mutually exclusive grants need not be an
//! oscillation. Keep acyclic users outside the component so they never observe
//! intermediate values.
use super::*;

#[derive(Clone, Debug)]
pub struct Feedback {
    pub range: std::ops::Range<usize>,
    pub signals: Vec<usize>,
}

impl Plan {
    pub(super) fn order_feedback(
        &mut self,
        users: &[Vec<usize>],
        degree: &[usize],
        order: &mut Vec<usize>,
    ) {
        // Iterative Kosaraju. Generated wiring chains can be much deeper than
        // the host stack. The first DFS ignores the already ordered prefix.
        let n = users.len();
        let mut parents = vec![Vec::new(); n];
        let mut seen = vec![false; n];
        let mut finished = Vec::new();
        for root in 0..n {
            if degree[root] == 0 || seen[root] {
                continue;
            }
            seen[root] = true;
            let mut stack = vec![(root, 0)];
            while let Some((node, next)) = stack.last_mut() {
                if let Some(&child) = users[*node].get(*next) {
                    *next += 1;
                    parents[child].push(*node);
                    if !std::mem::replace(&mut seen[child], true) {
                        stack.push((child, 0));
                    }
                } else {
                    finished.push(*node);
                    stack.pop();
                }
            }
        }
        let mut index = vec![usize::MAX; n];
        for root in finished.into_iter().rev() {
            if !seen[root] {
                continue;
            }
            let start = order.len();
            let mut stack = vec![root];
            seen[root] = false;
            while let Some(node) = stack.pop() {
                index[node] = order.len();
                order.push(node);
                for &parent in &parents[node] {
                    if std::mem::take(&mut seen[parent]) {
                        stack.push(parent);
                    }
                }
            }
            if order.len() == start + 1 && !users[root].contains(&root) {
                continue;
            }
            // Only values consumed before their definition can require
            // another iteration. Compare both value and X/Z planes.
            let mut signals = Vec::new();
            let mut rows = Vec::new();
            for &node in &order[start..] {
                if users[node].iter().any(|&user| index[user] <= index[node]) {
                    self.comb[node].walk_accesses(
                        &mut |_| {},
                        &mut |i, _| signals.push(i),
                        &mut |expr| rows.extend(expr.row_destination()),
                    );
                }
            }
            signals.extend(rows);
            signals.sort_unstable();
            signals.dedup();
            self.feedback.push(Feedback {
                range: start..order.len(),
                signals,
            });
        }
    }
}
