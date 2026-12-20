//! Input dependencies of logic paths and the order of flip-flop writes.

use super::*;

pub(super) fn ranges_cover_access(ranges: &[BitAccess], access: BitAccess) -> bool {
    let mut ranges = ranges.to_vec();
    ranges.sort_unstable_by_key(|range| (range.lsb, range.msb));
    let mut next = access.lsb;
    for range in ranges {
        if range.msb < next {
            continue;
        }
        if range.lsb > next {
            return false;
        }
        if range.msb >= access.msb {
            return true;
        }
        let Some(after) = range.msb.checked_add(1) else {
            return false;
        };
        next = after;
    }
    false
}

/// Conservatively check that every input of `address` reachable from `root`
/// is supplied by the carried ranges. Dynamic inputs retain their complete
/// declared access here; retaining an extra external dependency is safe.
pub(super) fn node_reads_only_covered_ranges<Addr: Clone + Eq + Hash>(
    root: NodeId,
    address: &Addr,
    ranges: &[BitAccess],
    arena: &SLTNodeArena<Addr>,
) -> bool {
    let mut visited = HashSet::default();
    let mut work = vec![root];
    while let Some(node) = work.pop() {
        if !visited.insert(node) {
            continue;
        }
        match arena.get(node) {
            SLTNode::Input {
                variable,
                index,
                access,
                ..
            } => {
                if variable == address && !ranges_cover_access(ranges, *access) {
                    return false;
                }
                work.extend(index.iter().map(|entry| entry.node));
            }
            SLTNode::Constant(..) => {}
            SLTNode::Binary(lhs, _, rhs) => {
                work.push(*lhs);
                work.push(*rhs);
            }
            SLTNode::Unary(_, inner) | SLTNode::Capture { expr: inner, .. } => work.push(*inner),
            SLTNode::Mux {
                cond,
                then_expr,
                else_expr,
            } => {
                work.push(*cond);
                work.push(*then_expr);
                work.push(*else_expr);
            }
            SLTNode::Concat(parts) => work.extend(parts.iter().map(|(part, _)| *part)),
            SLTNode::Slice { expr, .. } => work.push(*expr),
            SLTNode::ForFold {
                start,
                end,
                result,
                initials,
                updates,
                effects,
                continue_cond,
                ..
            } => {
                if let crate::SLTLoopBound::Expr(node)
                | crate::SLTLoopBound::TypedExpr { node, .. } = start
                {
                    work.push(*node);
                }
                if let crate::SLTLoopBound::Expr(node)
                | crate::SLTLoopBound::TypedExpr { node, .. } = end
                {
                    work.push(*node);
                }
                if let crate::SLTForFoldResult::Transient { initial, update } = result {
                    work.push(*initial);
                    work.push(*update);
                }
                work.extend(initials.iter().map(|state| state.expr));
                work.extend(updates.iter().map(|state| state.expr));
                for effect in effects {
                    match effect {
                        crate::SLTForEffect::Event { guard, args, .. } => {
                            work.extend(*guard);
                            work.extend(args.iter().copied());
                        }
                        crate::SLTForEffect::Runner(runner) => work.push(*runner),
                    }
                }
                work.push(*continue_cond);
            }
            SLTNode::ForFoldGroup {
                entry_guard,
                states,
                ..
            } => {
                work.push(*entry_guard);
                for state in states {
                    work.push(state.initial);
                    work.push(state.update);
                }
            }
        }
    }
    true
}

/// The lowering cache holds expressions, but a store invalidates them by
/// input address. Store each expression edge once. Recording the complete
/// input set of each intermediate node (and its inverse) is quadratic for
/// a reduction over many different signals.
pub(super) struct InputDependencies<A> {
    readers: HashMap<A, Vec<NodeId>>,
    users: HashMap<NodeId, Vec<NodeId>>,
    /// A loop binds its induction variable and can carry state between
    /// iterations. Only the fold's external inputs reach its consumers.
    folds: HashMap<NodeId, HashSet<A>>,
}

impl<A> Default for InputDependencies<A> {
    fn default() -> Self {
        Self {
            readers: HashMap::default(),
            users: HashMap::default(),
            folds: HashMap::default(),
        }
    }
}

impl<A: Eq + Hash + Copy> InputDependencies<A> {
    pub(super) fn record_path(&mut self, path: &LogicPath<A>, arena: &SLTNodeArena<A>) {
        self.record(path.expr, arena);
        for &(_, node) in &path.local_inputs {
            self.record(node, arena);
        }
        for &node in &path.pre_lower_nodes {
            self.record(node, arena);
        }
    }

    pub(super) fn record(&mut self, root: NodeId, arena: &SLTNodeArena<A>) {
        if self.users.contains_key(&root) {
            return;
        }
        self.users.insert(root, Vec::new());
        let mut pending = vec![root];
        let mut folds = Vec::new();
        while let Some(node) = pending.pop() {
            let fold = matches!(
                arena.get(node),
                SLTNode::ForFold { .. } | SLTNode::ForFoldGroup { .. }
            );
            if fold {
                folds.push(node);
            } else if let SLTNode::Input { variable, .. } = arena.get(node) {
                self.readers.entry(*variable).or_default().push(node);
            }
            for child in crate::SLTToSIRLowerer::node_children(node, arena) {
                // Insert on discovery so a shared child is expanded only once.
                let users = self.users.entry(child).or_insert_with(|| {
                    pending.push(child);
                    Vec::new()
                });
                if !fold {
                    users.push(node);
                }
            }
        }
        // Arena edges always point to older nodes. Summarize any nested
        // folds before querying their inputs.
        folds.sort_unstable();
        for node in folds {
            let inputs = self.fold_inputs(node, arena);
            for &addr in &inputs {
                self.readers.entry(addr).or_default().push(node);
            }
            self.folds.insert(node, inputs);
        }
    }

    pub(super) fn inputs(
        &self,
        roots: impl IntoIterator<Item = NodeId>,
        arena: &SLTNodeArena<A>,
    ) -> HashSet<A> {
        let mut result = HashSet::default();
        let mut seen = HashSet::default();
        let mut pending: Vec<_> = roots.into_iter().collect();
        while let Some(node) = pending.pop() {
            if !seen.insert(node) {
                continue;
            }
            match arena.get(node) {
                SLTNode::ForFold { .. } | SLTNode::ForFoldGroup { .. } => {
                    result.extend(&self.folds[&node]);
                    continue;
                }
                SLTNode::Input { variable, .. } => {
                    result.insert(*variable);
                }
                _ => {}
            }
            pending.extend(crate::SLTToSIRLowerer::node_children(node, arena));
        }
        result
    }

    fn fold_inputs(&self, node: NodeId, arena: &SLTNodeArena<A>) -> HashSet<A> {
        match arena.get(node) {
            SLTNode::ForFold { loop_var, .. } => {
                let mut inputs =
                    self.inputs(crate::SLTToSIRLowerer::node_children(node, arena), arena);
                inputs.remove(loop_var);
                inputs
            }
            SLTNode::ForFoldGroup {
                loop_var,
                entry_guard,
                states,
                ..
            } => {
                let mut inputs = self.inputs(
                    std::iter::once(*entry_guard).chain(states.iter().map(|s| s.initial)),
                    arena,
                );
                let mut updates = self.inputs(states.iter().map(|s| s.update), arena);
                updates.remove(loop_var);
                let mut ranges: HashMap<A, Vec<BitAccess>> = HashMap::default();
                for state in states {
                    ranges
                        .entry(state.target.id)
                        .or_default()
                        .push(state.target.access);
                }
                for (id, covered) in ranges {
                    if states
                        .iter()
                        .all(|s| node_reads_only_covered_ranges(s.update, &id, &covered, arena))
                    {
                        updates.remove(&id);
                    }
                }
                inputs.extend(updates);
                inputs
            }
            _ => unreachable!("only folds bind inputs"),
        }
    }

    pub(super) fn invalidate(
        &self,
        addr: A,
        keep: &[NodeId],
        cache: &mut HashMap<NodeId, RegisterId>,
    ) {
        let Some(readers) = self.readers.get(&addr) else {
            return;
        };
        let mut pending = readers.clone();
        let mut seen = HashSet::default();
        while let Some(node) = pending.pop() {
            if !seen.insert(node) {
                continue;
            }
            if !keep.contains(&node) {
                cache.remove(&node);
            }
            // A user can be cached even if this node was not materialized
            // or is a pre-lowered snapshot kept for a later assignment.
            pending.extend(&self.users[&node]);
        }
    }
}

pub(super) struct TarjanContext {
    pub(super) index: usize,
    pub(super) stack: Vec<usize>,
    pub(super) on_stack: HashSet<usize>,
    pub(super) indices: Vec<Option<usize>>,
    pub(super) lowlink: Vec<Option<usize>>,
    pub(super) sccs: Vec<Vec<usize>>,
}

pub(super) fn strong_connect(u: usize, adj: &Vec<Vec<usize>>, ctx: &mut TarjanContext) {
    ctx.indices[u] = Some(ctx.index);
    ctx.lowlink[u] = Some(ctx.index);
    ctx.index += 1;
    ctx.stack.push(u);
    ctx.on_stack.insert(u);

    for &v in &adj[u] {
        if ctx.indices[v].is_none() {
            strong_connect(v, adj, ctx);
            ctx.lowlink[u] = Some(ctx.lowlink[u].unwrap().min(ctx.lowlink[v].unwrap()));
        } else if ctx.on_stack.contains(&v) {
            ctx.lowlink[u] = Some(ctx.lowlink[u].unwrap().min(ctx.indices[v].unwrap()));
        }
    }

    if ctx.lowlink[u] == ctx.indices[u] {
        let mut scc = Vec::new();
        while let Some(w) = ctx.stack.pop() {
            ctx.on_stack.remove(&w);
            scc.push(w);
            if w == u {
                break;
            }
        }
        ctx.sccs.push(scc);
    }
}

pub(super) fn component_map(adj: &Vec<Vec<usize>>) -> Vec<usize> {
    let mut ctx = TarjanContext {
        index: 0,
        stack: Vec::new(),
        on_stack: HashSet::default(),
        indices: vec![None; adj.len()],
        lowlink: vec![None; adj.len()],
        sccs: Vec::new(),
    };
    for node in 0..adj.len() {
        if ctx.indices[node].is_none() {
            strong_connect(node, adj, &mut ctx);
        }
    }
    let mut component_by_node = vec![usize::MAX; adj.len()];
    for (component, nodes) in ctx.sccs.iter().enumerate() {
        for &node in nodes {
            component_by_node[node] = component;
        }
    }
    component_by_node
}

/// Add old-state anti-dependencies which make a later FF write eligible for
/// direct publication.  These edges are profitable ordering constraints, not
/// RTL semantic requirements: WORKING staging is always a correct fallback.
///
/// Add all candidates once, identify the SCCs they create, then remove every
/// newly-added edge internal to such an SCC.  Any remaining edge is acyclic in
/// the resulting graph.  This keeps all old-state readers before a directly
/// publishable writer without turning feedback pipelines into comb/FF loops.
pub(super) fn add_acyclic_ff_write_order_edges(
    adj: &mut Vec<Vec<usize>>,
    optional_edges: impl IntoIterator<Item = (usize, usize)>,
) -> HashSet<(usize, usize)> {
    let mut requested = HashSet::default();
    let mut added = vec![Vec::<usize>::new(); adj.len()];
    for (source, target) in optional_edges {
        if source == target || source >= adj.len() || target >= adj.len() {
            continue;
        }
        requested.insert((source, target));
        if !adj[source].contains(&target) {
            adj[source].push(target);
            added[source].push(target);
        }
    }
    if added.iter().all(Vec::is_empty) {
        return requested;
    }

    let component_by_node = component_map(adj);
    for (source, targets) in added.iter_mut().enumerate() {
        targets.retain(|target| component_by_node[source] == component_by_node[*target]);
        targets.sort_unstable();
        if !targets.is_empty() {
            adj[source].retain(|target| targets.binary_search(target).is_err());
        }
    }
    requested.retain(|(source, target)| adj[*source].contains(target));
    requested
}
