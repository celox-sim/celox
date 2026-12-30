//! Experimental bit-sliced SLP for two-state native images.
//! Recognize a complete word of adjacent, independent working-region writes.
//! All analysis uses SIR dataflow, never source names or physical offsets.
use crate::ir::{OptimizedSir, RegionedAbsoluteAddr as Addr, STABLE_REGION, WORKING_REGION};
use crate::{HashMap, HashSet};
use celox_design::{BinaryOp as B, UnaryOp as U};
use celox_sir::{
    BlockId, ExecutionUnit, RegisterId as R, RegisterType, SIRInstruction as I, SIROffset::Static,
    SIRTerminator as T, SIRValue, UpdateEntry,
};

type Unit = ExecutionUnit<Addr>;
type Inst = I<Addr>;
type Pos = (BlockId, usize);
type Defs<'a> = HashMap<R, &'a Inst>;

fn instructions(u: &Unit) -> impl Iterator<Item = (Pos, &Inst)> {
    u.blocks.iter().flat_map(|(&b, block)| {
        block
            .instructions
            .iter()
            .enumerate()
            .map(move |(n, i)| ((b, n), i))
    })
}

fn defs(u: &Unit) -> Defs<'_> {
    instructions(u)
        .filter_map(|(_, i)| i.defined_register().map(|r| (r, i)))
        .collect()
}

enum Expr {
    Broadcast(R),
    Index(R, usize, usize),
    Slice(R, usize),
    Word(Addr, usize),
    Op(B, Box<Self>, Box<Self>),
    Not(Box<Self>),
    Group(Vec<Addr>),
}

fn imm(d: &Defs<'_>, r: R) -> Option<usize> {
    let I::Imm(_, v) = d.get(&r)? else {
        return None;
    };
    if v.mask.bits() != 0 {
        return None;
    }
    usize::try_from(&v.payload).ok()
}

fn zip(u: &Unit, d: &Defs<'_>, xs: &[R]) -> Option<Expr> {
    // Bound both the recursion depth and the size of the tree produced
    // from a shared DAG. Repeated uses can otherwise expand exponentially.
    let mut budget = 128;
    zip_inner(u, d, xs, 0, &mut budget)
}

fn zip_inner(u: &Unit, d: &Defs<'_>, xs: &[R], depth: usize, budget: &mut usize) -> Option<Expr> {
    *budget = budget.checked_sub(1)?;
    let width = |r: &R| u.register_map[r].width();
    if depth > 20 || !xs.iter().all(|r| width(r) == 1) {
        return None;
    }
    let x = xs[0];
    if xs.iter().all(|&r| r == x) {
        return Some(Expr::Broadcast(x));
    }
    let mut child = |args: &[R]| zip_inner(u, d, args, depth + 1, budget);
    match **d.get(&x)? {
        I::Binary(_, _, op, _) => {
            let mut a = Vec::new();
            let mut b = Vec::new();
            for r in xs {
                let I::Binary(_, l, k, h) = **d.get(r)? else {
                    return None;
                };
                if k != op {
                    return None;
                }
                a.push(l);
                b.push(h);
            }
            if matches!(op, B::Eq | B::EqCase) {
                if !a.iter().all(|r| *r == a[0]) {
                    std::mem::swap(&mut a, &mut b);
                }
                let idx = a[0];
                if !a.iter().all(|r| *r == idx) {
                    return None;
                }
                let first = imm(d, b[0])?;
                if !b.iter().enumerate().all(|(n, &r)| {
                    width(&r) == width(&idx)
                        && first.checked_add(n).is_some_and(|i| imm(d, r) == Some(i))
                }) {
                    return None;
                }
                let mut index = idx;
                if let Some(I::Concat(_, parts)) = d.get(&idx)
                    && parts.len() == 2
                    && width(&parts[0]) + width(&parts[1]) == width(&idx)
                    && imm(d, parts[0]) == Some(0)
                {
                    index = parts[1];
                }
                let bits = width(&index);
                if bits == 0 || bits > 6 || first.checked_add(xs.len())? > 1 << bits {
                    return None;
                }
                return Some(Expr::Index(index, first, 1 << bits));
            }
            let op = match op {
                B::And | B::LogicAnd => B::And,
                B::Or | B::LogicOr => B::Or,
                B::Xor => B::Xor,
                _ => return None,
            };
            Some(Expr::Op(op, Box::new(child(&a)?), Box::new(child(&b)?)))
        }
        I::Unary(_, op, _) => {
            let args = xs
                .iter()
                .map(|r| match **d.get(r)? {
                    I::Unary(_, k, x) if k == op => Some(x),
                    _ => None,
                })
                .collect::<Option<Vec<_>>>()?;
            let v = child(&args)?;
            match op {
                U::Ident | U::ToTwoState => Some(v),
                U::BitNot | U::LogicNot => Some(Expr::Not(Box::new(v))),
                _ => None,
            }
        }
        I::Slice(_, src, start, 1) => {
            if start.checked_add(xs.len())? > width(&src) {
                return None;
            }
            for (i, r) in xs.iter().enumerate() {
                if !matches!(**d.get(r)?, I::Slice(_,s,n,1) if s==src && n==start+i) {
                    return None;
                }
            }
            Some(Expr::Slice(src, start))
        }
        I::Load(_, base, Static(start), 1) if base.region == STABLE_REGION => {
            let mut addrs = vec![];
            let mut contiguous = true;
            let mut scalar = true;
            for (i, r) in xs.iter().enumerate() {
                let I::Load(_, a, Static(n), 1) = **d.get(r)? else {
                    return None;
                };
                if a.region != STABLE_REGION {
                    return None;
                }
                contiguous &= base == a && n == start + i;
                scalar &= n == 0;
                addrs.push(a);
            }
            if contiguous {
                Some(Expr::Word(base, start))
            } else if scalar {
                Some(Expr::Group(addrs))
            } else {
                None
            }
        }
        _ => None,
    }
}

struct Code<'a> {
    unit: &'a mut Unit,
    next: usize,
    out: Vec<Inst>,
}
impl<'a> Code<'a> {
    fn new(unit: &'a mut Unit) -> Self {
        let next = unit
            .register_map
            .keys()
            .map(|r| r.0 + 1)
            .max()
            .unwrap_or_default();
        Self {
            unit,
            next,
            out: Vec::new(),
        }
    }
    fn reg(&mut self, w: usize) -> R {
        let r = R(self.next);
        self.next += 1;
        self.unit.register_map.insert(
            r,
            RegisterType::Bit {
                width: w,
                signed: false,
            },
        );
        r
    }
    fn generate(&mut self, e: &Expr, w: usize) -> R {
        let r = self.reg(w);
        let inst = match e {
            Expr::Broadcast(x) => {
                let all = self.reg(w);
                let zero = self.reg(w);
                self.out
                    .push(I::Imm(all, SIRValue::new(u64::MAX >> (64 - w))));
                self.out.push(I::Imm(zero, SIRValue::new(0u32)));
                I::Mux(r, *x, all, zero)
            }
            Expr::Index(x, first, wide) => {
                let one = self.reg(*wide);
                let shifted = self.reg(*wide);
                self.out.push(I::Imm(one, SIRValue::new(1u32)));
                self.out.push(I::Binary(shifted, one, B::Shl, *x));
                I::Slice(r, shifted, *first, w)
            }
            Expr::Slice(x, n) => I::Slice(r, *x, *n, w),
            Expr::Word(a, n) => I::Load(r, *a, Static(*n), w),
            Expr::Not(x) => {
                let x = self.generate(x, w);
                I::Unary(r, U::BitNot, x)
            }
            Expr::Op(op, a, b) => {
                let a = self.generate(a, w);
                let b = self.generate(b, w);
                I::Binary(r, a, *op, b)
            }
            Expr::Group(_) => unreachable!("unresolved producer"),
        };
        self.out.push(inst);
        r
    }
}

struct Producer {
    unit: usize,
    sites: Vec<Pos>,
    expr: Expr,
}
type Writers = HashMap<Addr, Option<(usize, Pos, R)>>;

fn resolve(e: &Expr, obs: &[Unit], writers: &Writers, plan: &mut Vec<Producer>) -> Option<()> {
    match e {
        Expr::Group(list) => {
            if list.iter().collect::<HashSet<_>>().len() != list.len() {
                return None;
            }
            let sources = list
                .iter()
                .map(|a| *writers.get(a)?)
                .collect::<Option<Vec<_>>>()?;
            let (unit, (block, _), _) = sources[0];
            if !sources
                .iter()
                .all(|(u, (b, _), _)| *u == unit && *b == block)
            {
                return None;
            }
            let xs: Vec<_> = sources.iter().map(|x| x.2).collect();
            let u = &obs[unit];
            let expr = zip(u, &defs(u), &xs)?;
            // Producer expressions may refer only to existing SSA values. Re-reading
            // state before a later load could move it across an intervening write.
            if !expr.pure() {
                return None;
            }
            let sites = sources.iter().map(|x| x.1).collect();
            plan.push(Producer { unit, sites, expr });
        }
        Expr::Op(_, a, b) => {
            resolve(a, obs, writers, plan)?;
            resolve(b, obs, writers, plan)?;
        }
        Expr::Not(x) => resolve(x, obs, writers, plan)?,
        _ => (),
    }
    Some(())
}
impl Expr {
    fn pure(&self) -> bool {
        match self {
            Self::Word(..) | Self::Group(_) => false,
            Self::Op(_, a, b) => a.pure() && b.pure(),
            Self::Not(a) => a.pure(),
            _ => true,
        }
    }
    fn link(&mut self, slots: &mut impl Iterator<Item = Addr>) {
        match self {
            Self::Group(_) => *self = Self::Word(slots.next().unwrap(), 0),
            Self::Op(_, a, b) => {
                a.link(slots);
                b.link(slots);
            }
            Self::Not(a) => a.link(slots),
            _ => (),
        }
    }
}

// Walk a single-entry run in increasing bit order. Require all reads we
// move to the end to be in the run, with no writes to stable storage.
fn straight(u: &Unit, sites: &[Pos], target: Addr, local: &mut HashSet<R>) -> bool {
    let mut pred = HashMap::default();
    for b in u.blocks.values() {
        let mut count = |id| *pred.entry(id).or_insert(0usize) += 1;
        match &b.terminator {
            T::Jump(id, _) => count(*id),
            T::Branch {
                true_block,
                false_block,
                ..
            } => {
                count(true_block.0);
                count(false_block.0);
            }
            T::Switch { cases, default, .. } => {
                count(*default);
                for c in cases {
                    count(c.target);
                }
            }
            _ => (),
        }
    }
    let mut block = sites[0].0;
    let mut done = 0;
    let mut seen = HashSet::default();
    while seen.insert(block) {
        let b = &u.blocks[&block];
        for (n, i) in b.instructions.iter().enumerate() {
            if let I::Load(reg, ..) = i {
                local.insert(*reg);
            }
            if sites[done] == (block, n) {
                done += 1;
                if done == sites.len() {
                    return true;
                }
            } else if !matches!(
                i,
                I::Load(..)
                    | I::Imm(..)
                    | I::Binary(..)
                    | I::Unary(..)
                    | I::Mux(..)
                    | I::Slice(..)
                    | I::Concat(..)
            ) || matches!(i,I::Load(_,a,..) if *a==target)
            {
                return false;
            }
        }
        let T::Jump(next, _) = b.terminator else {
            return false;
        };
        if pred[&next] != 1 || next == u.entry_block_id {
            return false;
        }
        block = next;
    }
    false
}

fn producers(p: &OptimizedSir) -> Writers {
    let updates = &p.sir.updates;
    // Without retained-state metadata we cannot prove a single-store
    // combinational scalar is non-latching across settles.
    let Some(retained) = updates.retained.as_ref() else {
        return Writers::default();
    };
    let mut writers = Writers::default();
    for (j, u) in updates.observe.iter().enumerate() {
        for (pos, i) in instructions(u) {
            if let I::Store(a, o, w, x, t, g) = i {
                if a.region != STABLE_REGION {
                    continue;
                }
                let clean = matches!(o, Static(0))
                    && *w == 1
                    && t.is_empty()
                    && g.is_empty()
                    && p.runtime
                        .design
                        .state_objects
                        .get(&a.absolute_addr())
                        .is_some_and(|v| v.width == 1 && v.array_dims.is_empty());
                writers
                    .entry(*a)
                    .and_modify(|v| *v = None)
                    .or_insert(clean.then_some((j, pos, *x)));
            }
        }
    }
    for u in updates
        .events
        .values()
        .flat_map(|e| e.units())
        .chain(&p.sir.processes)
    {
        for (_, i) in instructions(u) {
            if let I::Store(a, ..) | I::Commit(_, a, ..) = i {
                writers.remove(a);
            }
        }
    }
    for f in &p.sir.functions {
        for a in &f.effects.writes {
            writers.remove(a);
        }
    }
    for a in retained {
        writers.remove(a);
    }
    for (a, b) in p.layout_requirements.state_aliases() {
        for k in [a, b] {
            writers.remove(&Addr::from_absolute_addr(STABLE_REGION, *k));
        }
    }
    writers
}

pub(super) fn run(p: &mut OptimizedSir) {
    if p.sir.parallel.is_some() {
        tracing::debug!("CELOX_BIT_PACK skipped parallel");
        return;
    }
    let writers = producers(p);
    let aliased: HashSet<_> = p
        .layout_requirements
        .state_aliases()
        .iter()
        .flat_map(|(&a, &b)| [a, b])
        .collect();
    let mut count = 0;
    let updates = &mut p.sir.updates;

    // Splicing changes instruction positions. Never reuse a producer's
    // original sites in a subsequent plan after its unit has changed.
    let mut seen = HashSet::default();
    let mut mirror = HashMap::default();
    for (_, units) in UpdateEntry::Transition.groups_mut(&mut updates.events) {
        for u in units {
            let mut groups = HashMap::default();
            let mut invalid = HashSet::default();
            for (pos, i) in instructions(u) {
                match i {
                    I::Store(a, Static(n), 1, x, t, g)
                        if a.region == WORKING_REGION && t.is_empty() && g.is_empty() =>
                    {
                        groups
                            .entry(*a)
                            .or_insert_with(Vec::new)
                            .push((*n, pos, *x));
                    }
                    I::Store(a, ..) | I::Load(_, a, ..) => {
                        invalid.insert(*a);
                    }
                    _ => (),
                }
            }
            let mut groups: Vec<_> = groups.into_iter().collect();
            groups.sort_by_key(|(_, v)| v.iter().map(|x| x.1).min());
            let mut changed = false;
            for (target, mut items) in groups {
                let width = items.len();
                if !(4..=64).contains(&width)
                    || invalid.contains(&target)
                    || aliased.contains(&target.absolute_addr())
                    || !p
                        .runtime
                        .design
                        .state_objects
                        .get(&target.absolute_addr())
                        .is_some_and(|v| v.width == width && v.array_dims.is_empty())
                {
                    continue;
                }
                items.sort_by_key(|x| x.0);
                if !items.iter().enumerate().all(|(n, x)| n == x.0) {
                    continue;
                }
                let sites: Vec<_> = items.iter().map(|x| x.1).collect();
                let mut local = HashSet::default();
                if !straight(u, &sites, target, &mut local) {
                    continue;
                }
                let regs: Vec<_> = items.iter().map(|x| x.2).collect();
                let mut allowed = defs(u);
                allowed.retain(|r, i| !matches!(i, I::Load(..)) || local.contains(r));
                let Some(mut expr) = zip(u, &allowed, &regs) else {
                    continue;
                };
                let mut plan = vec![];
                if resolve(&expr, &updates.observe, &writers, &mut plan).is_none() {
                    continue;
                }
                let mut fresh = HashSet::default();
                if plan.iter().any(|q| {
                    seen.contains(&q.unit)
                        || q.sites.iter().any(|&pos| !fresh.insert((q.unit, pos)))
                }) {
                    continue;
                }
                let mut pending = vec![];
                let mut slots = vec![];
                for q in plan {
                    let slot = p.runtime.design.allocate_testbench_slot(width, false);
                    p.runtime.runtime_schema.comb_writes.insert(slot);
                    let a = Addr::from_absolute_addr(STABLE_REGION, slot);
                    slots.push(a);
                    let (b, n) = *q.sites.iter().min().unwrap();
                    let mut c = Code::new(&mut updates.observe[q.unit]);
                    let value = c.generate(&q.expr, width);
                    c.out
                        .push(I::Store(a, Static(0), width, value, vec![], vec![]));
                    // Keep scalar signals observable without computing the scalar DAG twice.
                    // Every SSA operand reused by zip is present in each lane, so dominates
                    // the first scalar store. The original store sites remain in place.
                    for (off, &(_, pos)) in q.sites.iter().enumerate() {
                        let bit = c.reg(1);
                        c.out.push(I::Slice(bit, value, off, 1));
                        let I::Store(original, _, _, x, ..) =
                            &mut c.unit.blocks.get_mut(&b).unwrap().instructions[pos]
                        else {
                            unreachable!()
                        };
                        mirror.insert(*original, (a, off));
                        *x = bit;
                    }
                    pending.push((q.unit, b, n, c.out));
                    seen.insert(q.unit);
                }
                // Multiple groups may be interleaved in a producer block. Rewrite the
                // stores before splicing and insert from high positions to low.
                pending.sort_by_key(|(j, b, n, _)| std::cmp::Reverse((*j, *b, *n)));
                for (j, b, n, code) in pending {
                    updates.observe[j]
                        .blocks
                        .get_mut(&b)
                        .unwrap()
                        .instructions
                        .splice(n..n, code);
                }

                expr.link(&mut slots.iter().copied());
                let mut c = Code::new(u);
                let result = c.generate(&expr, width);
                c.out
                    .push(I::Store(target, Static(0), width, result, vec![], vec![]));
                let (b, n) = *sites.last().unwrap();
                c.unit
                    .blocks
                    .get_mut(&b)
                    .unwrap()
                    .instructions
                    .splice(n..=n, c.out);
                for &(b, n) in sites[..width - 1].iter().rev() {
                    c.unit.blocks.get_mut(&b).unwrap().instructions.remove(n);
                }
                tracing::info!("CELOX_BIT_PACK width={width} producers={}", slots.len());
                changed = true;
                count += 1;
                break;
            }
            if changed {
                crate::optimizer::sir::remove_dead_sir_definitions(u);
            }
        }
    }
    for j in seen {
        crate::optimizer::sir::remove_dead_sir_definitions(&mut updates.observe[j]);
    }
    // Sampling entry points read the same freshly settled state. Leaving
    // their scalar reads behind keeps the original stores live during DSE.
    let mut loads = 0;
    for (_, units) in UpdateEntry::Sample.groups_mut(&mut updates.events) {
        for u in units {
            for i in u.blocks.values_mut().flat_map(|b| &mut b.instructions) {
                if let I::Load(r, a, Static(0), 1) = *i
                    && let Some(&(word, off)) = mirror.get(&a)
                {
                    *i = I::Load(r, word, Static(off), 1);
                    loads += 1;
                }
            }
        }
    }
    if count > 0 {
        tracing::info!("CELOX_BIT_PACK words={count} sample_reads={loads}");
    } else {
        tracing::debug!("CELOX_BIT_PACK words={count} sample_reads={loads}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use celox_design::{InstanceId, StateObjectId};
    use celox_sir::BasicBlock;

    fn unit() -> Unit {
        Unit {
            entry_block_id: BlockId(0),
            blocks: HashMap::default(),
            register_map: HashMap::default(),
        }
    }

    #[test]
    fn native_bit_pack_only_combines_matching_lanes() {
        let mut u = unit();
        let mut c = Code::new(&mut u);
        let source = c.reg(16);
        let enable = c.reg(1);
        let mut bits = vec![];
        for n in 0..8 {
            let lane = c.reg(1);
            let bit = c.reg(1);
            c.out.push(I::Slice(lane, source, n + 3, 1));
            c.out.push(I::Binary(bit, lane, B::Xor, enable));
            bits.push(bit);
        }
        let check = |c: &Code<'_>, bits: &[R]| {
            let d = c
                .out
                .iter()
                .map(|i| (i.defined_register().unwrap(), i))
                .collect();
            zip(c.unit, &d, bits)
        };
        let expr = check(&c, &bits).unwrap();
        bits.swap(2, 3);
        assert!(check(&c, &bits).is_none());
        bits.swap(2, 3);
        if let I::Binary(_, _, op, _) = &mut c.out[1] {
            *op = B::Or;
        }
        assert!(check(&c, &bits).is_none());
        c.out.clear();
        let result = c.generate(&expr, 8);
        assert_eq!(c.unit.register_map[&result].width(), 8);
        assert!(matches!(c.out[0], I::Slice(_, r, 3, 8) if r == source));
        assert!(matches!(c.out.last(), Some(I::Binary(_, _, B::Xor, _))));
    }

    #[test]
    fn native_bit_pack_requires_an_uninterrupted_store_run() {
        let mut u = unit();
        let target = Addr {
            region: WORKING_REGION,
            instance_id: InstanceId(0),
            var_id: StateObjectId(0),
        };
        let id = u.entry_block_id;
        let store = |n| I::Store(target, Static(n), 1, R(n), vec![], vec![]);
        u.blocks.insert(
            id,
            BasicBlock {
                id,
                params: vec![],
                instructions: (0..4).map(store).collect(),
                terminator: T::Return,
            },
        );
        let check = |u: &Unit| {
            let sites: Vec<_> = instructions(u)
                .filter_map(|(pos, inst)| {
                    matches!(inst, I::Store(a, ..) if *a == target).then_some(pos)
                })
                .collect();
            straight(u, &sites, target, &mut HashSet::default())
        };
        assert!(check(&u));
        u.blocks
            .get_mut(&id)
            .unwrap()
            .instructions
            .insert(2, I::Load(R(4), target, Static(0), 1));
        assert!(!check(&u));
        let stable = Addr {
            region: STABLE_REGION,
            ..target
        };
        u.blocks.get_mut(&id).unwrap().instructions[2] =
            I::Store(stable, Static(0), 1, R(1), vec![], vec![]);
        assert!(!check(&u));
        u.blocks.get_mut(&id).unwrap().instructions[2] = I::Load(R(4), stable, Static(0), 1);
        assert!(check(&u));
    }

    #[test]
    fn native_bit_pack_rejects_duplicate_or_missing_producers() {
        let addr = Addr {
            region: STABLE_REGION,
            instance_id: InstanceId(0),
            var_id: StateObjectId(1),
        };
        let mut writers = Writers::default();
        let mut u = unit();
        let id = u.entry_block_id;
        let mut c = Code::new(&mut u);
        let word = c.reg(4);
        let mut addrs = Vec::new();
        for i in 0..4 {
            let a = Addr {
                var_id: StateObjectId(i as u32),
                ..addr
            };
            addrs.push(a);
            let bit = c.reg(1);
            c.out.push(I::Slice(bit, word, i, 1));
            writers.insert(a, Some((0, (id, c.out.len()), bit)));
            c.out.push(I::Store(a, Static(0), 1, bit, vec![], vec![]));
        }
        c.unit.blocks.insert(
            id,
            BasicBlock {
                id,
                params: vec![],
                instructions: c.out,
                terminator: T::Return,
            },
        );
        let obs = [u];
        let check = |group: Vec<Addr>, writers: &Writers| {
            let mut plan = vec![];
            resolve(&Expr::Group(group), &obs, writers, &mut plan)?;
            Some(plan.len())
        };
        assert_eq!(check(addrs.clone(), &writers), Some(1));
        assert!(check(vec![addr; 4], &writers).is_none());
        writers.insert(addr, None);
        assert!(check(addrs.clone(), &writers).is_none());
        writers.remove(&addr);
        assert!(check(addrs, &writers).is_none());
    }

    const PACKABLE_MODULE: &str = r#"
module Top (
    clk: input clock,
    a: input logic<4>,
    b: input logic<4>,
    q: output logic<4>,
) {
    var d0: logic;
    var d1: logic;
    var d2: logic;
    var d3: logic;
    assign d0 = a[0] ^ b[0];
    assign d1 = a[1] ^ b[1];
    assign d2 = a[2] ^ b[2];
    assign d3 = a[3] ^ b[3];
    always_ff (clk) {
        q = {d3, d2, d1, d0};
    }
}
"#;

    #[test]
    fn native_bit_pack_requires_retained_metadata_and_unaliased_target() {
        let (laid_out, _, _, _, _) = crate::Simulator::builder(PACKABLE_MODULE, "Top")
            .four_state(false)
            .into_laid_out_program(crate::MemoryLayoutMode::ElementStrided, false, false)
            .unwrap();
        let a_addr =
            Addr::from_absolute_addr(STABLE_REGION, laid_out.get_addr(&[], &["a"]).unwrap());
        let b_addr =
            Addr::from_absolute_addr(STABLE_REGION, laid_out.get_addr(&[], &["b"]).unwrap());
        let q = laid_out.get_addr(&[], &["q"]).unwrap();
        let q_work = Addr::from_absolute_addr(WORKING_REGION, q);
        let d_addrs: Vec<_> = ["d0", "d1", "d2", "d3"]
            .into_iter()
            .map(|name| {
                Addr::from_absolute_addr(STABLE_REGION, laid_out.get_addr(&[], &[name]).unwrap())
            })
            .collect();

        // Synthesize a clean 4-bit scalar producer in `observe` and 4 adjacent
        // 1-bit WORKING_REGION stores to `q` in `Transition`.
        let mut obs = unit();
        {
            let id = obs.entry_block_id;
            let mut c = Code::new(&mut obs);
            let ra = c.reg(4);
            let rb = c.reg(4);
            c.out.push(I::Load(ra, a_addr, Static(0), 4));
            c.out.push(I::Load(rb, b_addr, Static(0), 4));
            for (i, &d) in d_addrs.iter().enumerate() {
                let sa = c.reg(1);
                let sb = c.reg(1);
                let xr = c.reg(1);
                c.out.push(I::Slice(sa, ra, i, 1));
                c.out.push(I::Slice(sb, rb, i, 1));
                c.out.push(I::Binary(xr, sa, B::Xor, sb));
                c.out.push(I::Store(d, Static(0), 1, xr, vec![], vec![]));
            }
            let instructions = std::mem::take(&mut c.out);
            obs.blocks.insert(
                id,
                BasicBlock {
                    id,
                    params: vec![],
                    instructions,
                    terminator: T::Return,
                },
            );
        }
        let mut ff = unit();
        {
            let id = ff.entry_block_id;
            let mut c = Code::new(&mut ff);
            for (i, &d) in d_addrs.iter().enumerate() {
                let r = c.reg(1);
                c.out.push(I::Load(r, d, Static(0), 1));
                c.out
                    .push(I::Store(q_work, Static(i), 1, r, vec![], vec![]));
            }
            let instructions = std::mem::take(&mut c.out);
            ff.blocks.insert(
                id,
                BasicBlock {
                    id,
                    params: vec![],
                    instructions,
                    terminator: T::Return,
                },
            );
        }

        let mut base = OptimizedSir {
            sir: laid_out.sir,
            runtime: laid_out.runtime,
            layout_requirements: Default::default(),
        };
        base.sir.updates.observe = vec![obs];
        base.sir.updates.retained = Some(vec![]);
        for (_, units) in UpdateEntry::Transition.groups_mut(&mut base.sir.updates.events) {
            *units = vec![ff.clone()];
        }
        let working_q_stores = |p: &OptimizedSir| -> Vec<usize> {
            p.sir
                .updates
                .groups(UpdateEntry::Transition)
                .flat_map(|(_, units)| units)
                .flat_map(instructions)
                .filter_map(|(_, inst)| match inst {
                    I::Store(a, _, width, ..)
                        if a.region == WORKING_REGION && a.absolute_addr() == q =>
                    {
                        Some(*width)
                    }
                    _ => None,
                })
                .collect()
        };

        // Baseline: retained metadata present and target unaliased -> packs into one 4-bit store.
        assert!(!producers(&base).is_empty());
        let mut packed = base.clone();
        run(&mut packed);
        assert_eq!(working_q_stores(&packed), vec![4]);

        // Missing retained metadata -> `producers()` refuses all candidates.
        let mut without_retained = base.clone();
        without_retained.sir.updates.retained = None;
        assert!(producers(&without_retained).is_empty());
        run(&mut without_retained);
        assert_eq!(working_q_stores(&without_retained), vec![1, 1, 1, 1]);

        // Target participates in a state alias -> `run()` refuses to pack it.
        let mut aliased = base;
        let alias = crate::AbsoluteAddr {
            instance_id: q.instance_id,
            var_id: StateObjectId(u32::MAX),
        };
        aliased
            .layout_requirements
            .state_aliases_mut()
            .insert(alias, q);
        run(&mut aliased);
        assert_eq!(working_q_stores(&aliased), vec![1, 1, 1, 1]);
    }
}
