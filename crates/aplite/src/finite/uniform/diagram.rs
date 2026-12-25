//! Reduced ordered binary decision diagram over the original input bits.
//! The bit blaster allocates each gate after its operands. Reconstruct its
//! Boolean circuit in allocation order, without counting Tseitin variables.
use super::*;

mod buckets;
mod linear;
mod sift;
pub(super) use buckets::Buckets;

const NODE_LIMIT: &str = "uniform decision diagram node limit exceeded";
const CACHE_LIMIT: &str = "uniform decision diagram cache limit exceeded";
const NO: usize = 0;
const YES: usize = 1;

#[derive(Clone, Copy, Hash, PartialEq, Eq)]
struct Branch {
    level: usize,
    low: usize,
    high: usize,
}

type Ite = [usize; 3];

#[derive(Clone, Copy)]
pub(super) struct Wire {
    pub(super) lit: Lit,
    pub(super) input: usize,
    pub(super) bit: usize,
    pub(super) hidden: bool,
}

pub(super) struct Circuit {
    gates: Vec<Option<[Lit; 3]>>,
    fixed: Vec<i8>,
}

impl Circuit {
    pub(super) fn new(formula: &Term, blast: &mut Blast, root: Lit, b: &mut Budget) -> Res<Self> {
        b.tick(blast.vars as u64)?;
        let mut gates = vec![None; blast.vars + 1];
        for (&(op, x, y), &z) in &blast.gates {
            b.tick(1)?;
            gates[z as usize] = Some(match op {
                0 => [x, y, FALSE], // x AND y
                1 => [x, -y, y],    // x XOR y
                _ => return Err("unsupported uniform gate".into()),
            });
        }
        for (&(g, x, y), &z) in &blast.muxes {
            b.tick(1)?;
            gates[z as usize] = Some([g, x, y]);
        }
        let fixed = probe::fixed_inputs(formula, blast, root, b)?;
        Ok(Self { gates, fixed })
    }

    // Interleaving independent operands multiplies the states needed to
    // track their partial values. Group words that share a conjunct, with
    // narrow selectors first so e.g. multiple strobes can share one size
    // without interleaving the bits of every strobe.
    pub(super) fn groups(
        &self,
        blast: &Blast,
        root: Lit,
        b: &mut Budget,
    ) -> Res<Vec<(usize, usize)>> {
        let mut conjunct = vec![false; self.gates.len()];
        if root > 0 {
            conjunct[root as usize] = true;
        }
        for (id, gate) in self.gates.iter().enumerate().rev() {
            b.tick(1)?;
            if conjunct[id]
                && let Some([x, y, FALSE]) = *gate
            {
                for child in [x, y] {
                    if child > 0 {
                        conjunct[child as usize] = true;
                    }
                }
            }
        }
        // Keep each selector close to its own operands. Putting *all*
        // selectors before every component causes a similar blow-up.
        let components = self.components(blast, &conjunct, 0, b)?;
        let operands = self.components(blast, &conjunct, 4, b)?;
        Ok(components.into_iter().zip(operands).collect())
    }

    fn components(
        &self,
        blast: &Blast,
        conjunct: &[bool],
        skip_width: usize,
        b: &mut Budget,
    ) -> Res<Vec<usize>> {
        // This union-find supplies ordering hints only. No logical
        // substitutions are made, including for aliases in the formula.
        let mut groups = Groups::default();
        let mut supports = vec![None; self.gates.len()];
        let mut representatives = Vec::new();
        for bits in blast.inputs.values() {
            b.tick(1 + bits.bits.len() as u64)?;
            let group = (bits.bits.len() > skip_width).then(|| groups.push());
            for &lit in &bits.bits {
                supports[lit as usize] = group;
            }
            representatives.push(group);
        }
        for (id, gate) in self.gates.iter().enumerate() {
            let Some(args) = gate else {
                continue;
            };
            b.tick(1)?;
            if conjunct[id] && args[2] == FALSE {
                continue;
            }
            for &arg in args {
                if let Some(group) = supports[arg.unsigned_abs() as usize] {
                    if let Some(prev) = supports[id]
                        && prev != group
                    {
                        groups.join(prev, group, b)?;
                    }
                    supports[id] = Some(group);
                }
            }
        }
        representatives
            .into_iter()
            .map(|group| match group {
                None => Ok(0),
                Some(id) => Ok(groups.root(id, b)? + 1),
            })
            .collect()
    }
}

struct Builder {
    nodes: Vec<Branch>,
    // Each index duplicates millions of node IDs on large circuits.
    // Only branch() issues new IDs, checking both indices before packing.
    unique: HashMap<[u32; 3], u32>,
    memo: HashMap<[u32; 3], u32>,
}

impl Builder {
    fn new(size: usize) -> Self {
        let terminal = Branch {
            level: size,
            low: NO,
            high: YES,
        };
        Self {
            nodes: vec![terminal; 2],
            unique: HashMap::new(),
            memo: HashMap::new(),
        }
    }

    fn branch(&mut self, level: usize, low: usize, high: usize, b: &mut Budget) -> Res<usize> {
        b.tick(1)?;
        if low == high {
            return Ok(low);
        }
        let level_id = u32::try_from(level).map_err(|_| "uniform diagram level overflow")?;
        let key = [level_id, low as u32, high as u32];
        let full = self.unique.len() >= b.limits.max_terms;
        let entry = match self.unique.entry(key) {
            std::collections::hash_map::Entry::Occupied(e) => return Ok(*e.get() as usize),
            std::collections::hash_map::Entry::Vacant(e) => e,
        };
        if full {
            return Err(NODE_LIMIT.into());
        }
        let id = self.nodes.len();
        entry.insert(u32::try_from(id).map_err(|_| "uniform diagram ID overflow")?);
        self.nodes.push(Branch { level, low, high });
        Ok(id)
    }

    fn lookup(&self, test: Ite) -> Option<usize> {
        match test {
            [NO, _, y] => Some(y),
            [YES, x, _] => Some(x),
            [g, YES, NO] => Some(g),
            [_, x, y] if x == y => Some(x),
            _ => self.memo.get(&test.map(|x| x as u32)).map(|&x| x as usize),
        }
    }

    // Iterative Shannon expansion. The number of input bits can far exceed
    // the source expression depth, even for a shallow conjunction.
    fn ite(&mut self, test: Ite, b: &mut Budget) -> Res<usize> {
        // A suspended operation owns the unvisited high cofactor or the
        // completed low result. Resume it directly, without recomputing
        // either cofactor or looking up the parent and child again.
        enum Pending {
            High(Ite),
            Join(usize),
        }
        let mut stack = Vec::new();
        let mut args = test;
        loop {
            b.tick(1)?;
            if let Some(mut value) = self.lookup(args) {
                loop {
                    let Some((parent, level, pending)) = stack.pop() else {
                        return Ok(value);
                    };
                    match pending {
                        Pending::High(high) => {
                            stack.push((parent, level, Pending::Join(value)));
                            args = high;
                            break;
                        }
                        Pending::Join(low) => {
                            if self.memo.len() >= b.limits.max_clauses {
                                return Err(CACHE_LIMIT.into());
                            }
                            value = self.branch(level, low, value, b)?;
                            self.memo.insert(parent, value as u32);
                        }
                    }
                }
                continue;
            }
            let level = args
                .map(|id| self.nodes[id].level)
                .into_iter()
                .min()
                .unwrap();
            let cofactor = |positive| {
                args.map(|id| {
                    let n = self.nodes[id];
                    if n.level != level {
                        id
                    } else if positive {
                        n.high
                    } else {
                        n.low
                    }
                })
            };
            stack.push((args.map(|x| x as u32), level, Pending::High(cofactor(true))));
            args = cofactor(false);
        }
    }

    fn circuit(
        &mut self,
        circuit: &Circuit,
        root: Lit,
        order: &mut [Wire],
        sift: bool,
        b: &mut Budget,
    ) -> Res<usize> {
        let gates = &circuit.gates;
        // The last user of a gate releases its root. Count references
        // backwards so that gates simplified out of the final formula
        // (and their operands) never get built.
        b.tick(gates.len() as u64)?;
        let mut uses = vec![0usize; gates.len()];
        uses[root.unsigned_abs() as usize] = 1;
        for (i, gate) in gates.iter().enumerate().rev() {
            if uses[i] > 0
                && let Some(args) = gate
            {
                for &arg in args {
                    uses[arg.unsigned_abs() as usize] += 1;
                }
            }
        }
        let mut ids = vec![None; gates.len()];
        ids[TRUE as usize] = Some(YES);
        for (level, &Wire { lit, .. }) in order.iter().enumerate() {
            if uses[lit as usize] > 0 {
                ids[lit as usize] = Some(match circuit.fixed.get(lit as usize) {
                    Some(1) => YES,
                    Some(-1) => NO,
                    _ => self.branch(level, NO, YES, b)?,
                });
            }
        }
        let limit = b.limits.max_terms;
        // Collect before deciding to sift. Dead partial results are a poor
        // proxy for the cost of the live order. Bound both sweep size and
        // frequency, leaving space for temporary nodes during each swap.
        let mut sift_at = if sift { 1024 } else { usize::MAX };
        let mut collect_at = (limit / 2).min(sift_at.saturating_mul(2));
        for (i, gate) in gates.iter().copied().enumerate() {
            let Some(gate) = gate else { continue };
            if uses[i] == 0 {
                continue;
            }
            let mut args = [NO; 3];
            for (arg, lit) in args.iter_mut().zip(gate) {
                *arg = self.literal(&ids, lit, b)?;
                let id = lit.unsigned_abs() as usize;
                uses[id] -= 1;
                if uses[id] == 0 {
                    ids[id] = None;
                }
            }
            ids[i] = Some(self.ite(args, b)?);
            if self.unique.len() >= collect_at {
                self.collect(&mut ids, b)?;
                let live = self.unique.len();
                if live >= sift_at && live <= limit / 4 {
                    sift::reorder(self, &mut ids, order, b)?;
                    // After a productive sweep a fresh group can still
                    // grow under the old ordering of its unused operands.
                    sift_at = 2 * self.unique.len().max(512);
                }
                collect_at = (limit / 2)
                    .max(self.unique.len() + limit / 4)
                    .min(self.unique.len().saturating_add(sift_at));
            }
        }
        let root = self.literal(&ids, root, b)?;
        if circuit.fixed.is_empty() {
            return Ok(root);
        }
        // Reassert the substituted literals in the final variable order.
        // Both counted inputs and hidden witnesses must keep these values.
        let mut units = YES;
        for (level, wire) in order.iter().enumerate().rev() {
            b.tick(1)?;
            units = match circuit.fixed[wire.lit as usize] {
                1 => self.branch(level, NO, units, b)?,
                -1 => self.branch(level, units, NO, b)?,
                _ => units,
            };
        }
        self.ite([root, units, NO], b)
    }

    // Reclaim intermediate functions, e.g. the partial sums used in
    // popcounts. Renumber canonical nodes only between gate evaluations,
    // when the remaining circuit roots are the only external references.
    fn collect(&mut self, ids: &mut [Option<usize>], b: &mut Budget) -> Res<()> {
        b.tick(ids.len() as u64)?;
        let mut live = vec![false; self.nodes.len()];
        for &id in ids.iter().flatten() {
            live[id] = true;
        }
        let (nodes, remap) = compact(&self.nodes, live, b)?;
        self.nodes = nodes;
        for id in ids.iter_mut().flatten() {
            *id = remap[*id];
        }
        self.memo.clear();
        self.unique.clear();
        for (id, &node) in self.nodes.iter().enumerate().skip(2) {
            // Compaction preserves levels and can only decrease IDs.
            self.unique.insert(
                [node.level as u32, node.low as u32, node.high as u32],
                id as u32,
            );
        }
        Ok(())
    }

    fn literal(&mut self, ids: &[Option<usize>], lit: Lit, b: &mut Budget) -> Res<usize> {
        let id = ids[lit.unsigned_abs() as usize].ok_or("missing uniform circuit input")?;
        if lit < 0 {
            self.ite([id, NO, YES], b)
        } else {
            Ok(id)
        }
    }
}

// Mark the transitive closure of the live roots, then renumber in
// child-before-parent order. Terminal IDs are always preserved.
fn compact(
    source: &[Branch],
    mut live: Vec<bool>,
    b: &mut Budget,
) -> Res<(Vec<Branch>, Vec<usize>)> {
    for id in (2..live.len()).rev() {
        b.tick(1)?;
        if live[id] {
            live[source[id].low] = true;
            live[source[id].high] = true;
        }
    }
    let mut nodes = source[..2].to_vec();
    let mut remap = vec![NO, YES];
    for (id, &needed) in live.iter().enumerate().skip(2) {
        b.tick(1)?;
        remap.push(nodes.len());
        if needed {
            let n = source[id];
            nodes.push(Branch {
                level: n.level,
                low: remap[n.low],
                high: remap[n.high],
            });
        }
    }
    Ok((nodes, remap))
}

// Only retain the nodes reachable from a root, in child-before-parent
// order. Level numbers in these compact tables are output slots.
struct Graph {
    nodes: Vec<Branch>,
    root: usize,
}

impl Graph {
    fn compact(source: &[Branch], root: usize, slots: &[usize], b: &mut Budget) -> Res<Self> {
        let mut live = vec![false; root + 1];
        live[root] = true;
        let (mut nodes, remap) = compact(source, live, b)?;
        for node in &mut nodes[2..] {
            node.level = slots[node.level];
        }
        Ok(Self {
            nodes,
            root: remap[root],
        })
    }

    // Existentially quantify each hidden decision by union, not addition.
    // Reuse the same canonical nodes and preparation budgets for the unions.
    fn project(
        &self,
        builder: &mut Builder,
        levels: &[usize],
        projected: usize,
        b: &mut Budget,
    ) -> Res<usize> {
        let mut roots = vec![NO, YES];
        for n in &self.nodes[2..] {
            let (low, high) = (roots[n.low], roots[n.high]);
            let id = if n.level < projected {
                builder.branch(levels[n.level], low, high, b)?
            } else {
                builder.ite([low, YES, high], b)?
            };
            roots.push(id);
        }
        Ok(roots[self.root])
    }

    // Restrict the original relation to the selected tuple. A single
    // bottom-up pass determines which hidden choices can complete it.
    fn complete(&self, bits: &mut [bool], projected: usize) {
        let mut possible = vec![false, true];
        for n in &self.nodes[2..] {
            let value = if n.level >= projected {
                possible[n.low] || possible[n.high]
            } else {
                possible[if bits[n.level] { n.high } else { n.low }]
            };
            possible.push(value);
        }
        let mut id = self.root;
        while id > YES {
            let n = self.nodes[id];
            if n.level >= projected {
                bits[n.level] = !possible[n.low];
            }
            id = if bits[n.level] { n.high } else { n.low };
        }
        debug_assert_eq!(id, YES);
    }
}

pub(super) struct Diagram {
    graph: Graph,
    witness: Option<Graph>,
    counts: Vec<BigUint>,
    projected: usize,
    pub(super) total: BigUint,
}

impl Diagram {
    pub(super) fn storage(&self) -> (usize, usize) {
        let nodes =
            self.graph.nodes.len() - 2 + self.witness.as_ref().map_or(0, |g| g.nodes.len() - 2);
        let words = self
            .counts
            .iter()
            .skip(2)
            .chain([&self.total])
            .map(|c| c.bits().div_ceil(64) as usize)
            .sum();
        (nodes, words)
    }

    pub(super) fn new(
        circuit: Circuit,
        root: Lit,
        order: &mut [Wire],
        inputs: &mut [Input],
        b: &mut Budget,
    ) -> Res<Self> {
        // Keep a successful static order. Sifting a partial sum can
        // separate bits that need to be adjacent in a later operation.
        // Release the failed diagram before retrying under the same
        // work budget and deadline.
        match Self::attempt(&circuit, root, order, inputs, false, b) {
            Err(e)
                if matches!(e.as_str(), NODE_LIMIT | CACHE_LIMIT)
                    && (16..=256).contains(&order.len())
                    && b.limits.max_terms >= 8192 =>
            {
                Self::attempt(&circuit, root, order, inputs, true, b)
            }
            result => result,
        }
    }

    pub(super) fn linear(
        formula: &Term,
        inputs: &mut [Input],
        selected: &HashSet<&str>,
        b: &mut Budget,
    ) -> Res<Option<Self>> {
        // A direct carry table may exceed a storage limit when the
        // bit-blaster can simplify the same expression further.
        match linear::compile(formula, inputs, selected, b) {
            Err(e) if matches!(e.as_str(), NODE_LIMIT | CACHE_LIMIT) => Ok(None),
            result => result,
        }
    }

    fn attempt(
        circuit: &Circuit,
        root: Lit,
        order: &mut [Wire],
        inputs: &mut [Input],
        sift: bool,
        b: &mut Budget,
    ) -> Res<Self> {
        let mut builder = Builder::new(order.len());
        let root = builder.circuit(circuit, root, order, sift, b)?;
        // Assign output slots only after the last sweep. Counting needs
        // monotone visible slots, witness recovery needs both kinds.
        let projected = order.iter().filter(|wire| !wire.hidden).count();
        let mut next = [0, projected];
        let mut slots = Vec::with_capacity(order.len());
        for w in order {
            b.tick(1)?;
            let slot = &mut next[usize::from(w.hidden)];
            inputs[w.input].levels[w.bit] = *slot;
            slots.push(*slot);
            *slot += 1;
        }
        Self::from_root(builder, root, &slots, projected, b)
    }

    fn from_root(
        mut builder: Builder,
        root: usize,
        slots: &[usize],
        projected: usize,
        b: &mut Budget,
    ) -> Res<Self> {
        let mut graph = Graph::compact(&builder.nodes, root, slots, b)?;
        let mut witness = None;
        if projected < slots.len() {
            let mut levels = vec![0; slots.len()];
            for (level, &slot) in slots.iter().enumerate() {
                levels[slot] = level;
            }
            let root = graph.project(&mut builder, &levels, projected, b)?;
            witness = Some(graph);
            graph = Graph::compact(&builder.nodes, root, slots, b)?;
        }

        Self::counted(graph, witness, projected, b)
    }

    fn counted(
        graph: Graph,
        witness: Option<Graph>,
        projected: usize,
        b: &mut Budget,
    ) -> Res<Self> {
        let mut diagram = Self {
            counts: vec![BigUint::ZERO, 1u8.into()],
            graph,
            witness,
            projected,
            total: BigUint::ZERO,
        };
        // Include the final count even for a constant root with free inputs.
        let total_words = 1 + projected / 64;
        b.tick(total_words as u64)?;
        let mut words = b
            .limits
            .max_clauses
            .checked_sub(total_words)
            .ok_or("uniform count storage limit exceeded")?;
        for n in &diagram.graph.nodes[2..] {
            let size = 1 + (projected - n.level) / 64;
            b.tick(size as u64)?;
            words = words
                .checked_sub(size)
                .ok_or("uniform count storage limit exceeded")?;
            let count =
                diagram.completions(n.low, n.level + 1) + diagram.completions(n.high, n.level + 1);
            diagram.counts.push(count);
        }
        diagram.total = diagram.completions(diagram.graph.root, 0);
        Ok(diagram)
    }

    // A skipped projected bit is unconstrained and doubles the count.
    fn completions(&self, id: usize, start: usize) -> BigUint {
        &self.counts[id] << (self.graph.nodes[id].level.min(self.projected) - start)
    }

    pub(super) fn unrank(&self, mut rank: BigUint) -> Vec<bool> {
        let mut bits = vec![false; self.graph.nodes[YES].level];
        let mut id = self.graph.root;
        let mut start = 0;
        loop {
            let n = self.graph.nodes[id];
            let skipped = n.level.min(self.projected) - start;
            for (i, bit) in bits[start..start + skipped].iter_mut().enumerate() {
                *bit = rank.bit(i as u64);
            }
            rank >>= skipped;
            if id == YES {
                break;
            }
            debug_assert_ne!(id, NO);
            // Remaining ranks form consecutive, disjoint low/high blocks.
            start = n.level + 1;
            let low = self.completions(n.low, start);
            if rank < low {
                id = n.low;
            } else {
                rank -= low;
                bits[n.level] = true;
                id = n.high;
            }
        }
        if let Some(graph) = &self.witness {
            graph.complete(&mut bits, self.projected);
        }
        bits
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{and, eq, node, var};

    #[test]
    fn masked_reversal_keeps_visible_slots_and_hidden_witnesses_after_sifting() {
        let [data, mask, y] = ["data", "mask", "y"].map(|s| var(s.into(), Sort::Bv(32)));
        let bit =
            |x: &Term, i: u32| node(Sort::Bv(1), format!("(_ extract {i} {i})"), vec![x.clone()]);
        let f = (0..32)
            .map(|i| {
                eq(
                    bit(&y, i),
                    node(
                        Sort::Bv(1),
                        "bvand",
                        vec![bit(&data, 31 - i), bit(&mask, i)],
                    ),
                )
            })
            .reduce(and)
            .unwrap();
        for (env, bits) in [
            (Env::from([("output".into(), y.clone())]), 32usize),
            (
                Env::from([
                    ("output".into(), y.clone()),
                    ("mask".into(), mask.clone()),
                    ("input".into(), data.clone()),
                ]),
                64,
            ),
        ] {
            let sampler = UniformSampler::new(&f, &env, Limits::default()).unwrap();
            let Plan::Bits { diagram, .. } = sampler.plan.as_ref() else {
                panic!("expected circuit")
            };
            assert!(diagram.storage().0 < 4096);
            assert_eq!(sampler.count(), &(BigUint::from(1u8) << bits));
            let mut outputs = HashSet::new();
            for rank in [
                BigUint::ZERO,
                1u8.into(),
                (sampler.count() >> 1usize),
                sampler.count() - 1u8,
            ] {
                let m = sampler.model_at(&rank).unwrap();
                assert!(m.original_formula_validated);
                let x = m.assignments["data"].word() as u32;
                let mask = m.assignments["mask"].word() as u32;
                let y = m.context_values["output"].word() as u32;
                assert_eq!(y, x.reverse_bits() & mask);
                assert!(outputs.insert((y, if bits == 32 { (0, 0) } else { (x, mask) })));
            }
        }
    }
}
