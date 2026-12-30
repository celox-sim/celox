//! Combine a concat of repeated scalar functions into one bit-sliced word.
//! Restrict the proof to pure, two-state integer expressions over at most
//! four independent bits. No memory operation is moved or widened.
use crate::ir::{OptimizedSir, RegionedAbsoluteAddr as Addr};
use crate::{HashMap, HashSet};
use celox_design::{BinaryOp as B, UnaryOp as U};
use celox_sir::{
    BlockId, ExecutionUnit, RegisterId as R, RegisterType, SIRInstruction as I, SIRValue,
    UpdateEntry, cfg::SirCfg,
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
}

const INPUTS: usize = 4;
const ROWS: usize = 1 << INPUTS;
type Values = [u64; ROWS];
type Input = (R, usize);

fn mask(w: usize) -> u64 {
    u64::MAX >> (64 - w)
}

// Evaluate all input combinations at once, in first-use order. A slice
// names an SSA value, never an address (a reload may see another value).
#[derive(Default)]
struct Lane {
    inputs: Vec<Input>,
    memo: HashMap<R, Values>,
}
impl Lane {
    fn eval(&mut self, u: &Unit, d: &Defs<'_>, r: R, depth: usize) -> Option<Values> {
        if let Some(v) = self.memo.get(&r) {
            return Some(*v);
        }
        if depth > 32 || self.memo.len() >= 96 {
            return None;
        }
        let width = |x: R| {
            u.register_map
                .get(&x)
                .map(RegisterType::width)
                .filter(|w| (1..=64).contains(w))
        };
        let w = width(r)?;
        let mut child = |x| self.eval(u, d, x, depth + 1);
        let mut v = match **d.get(&r)? {
            I::Imm(_, ref a) if a.mask.bits() == 0 => [u64::try_from(&a.payload).ok()?; ROWS],
            I::Slice(_, x, b, 1) if w == 1 && b < width(x)? => {
                // Descend through dynamic lookups, stopping at ordinary bit extractions.
                if matches!(d.get(&x), Some(I::Binary(_, _, B::Shr | B::Shl, _))) || width(x)? == 1
                {
                    child(x)?.map(|a| a >> b)
                } else {
                    let (mut root, mut bit) = (x, b);
                    for _ in 0..8 {
                        if let Some(I::Slice(_, parent, base, sub_w)) = d.get(&root)
                            && bit < *sub_w
                            && let Some(pw) = width(*parent)
                            && base + bit < pw
                        {
                            root = *parent;
                            bit += *base;
                        } else {
                            break;
                        }
                    }
                    let key = (root, bit);
                    let index = self
                        .inputs
                        .iter()
                        .position(|&k| k == key)
                        .unwrap_or(self.inputs.len());
                    if index >= INPUTS {
                        return None;
                    }
                    if index == self.inputs.len() {
                        self.inputs.push(key);
                    }
                    std::array::from_fn(|row| ((row >> index) & 1) as u64)
                }
            }
            I::Unary(_, op, a) => {
                let arg = child(a)?;
                match op {
                    U::Ident | U::ToTwoState if width(a)? == w => arg,
                    U::BitNot if width(a)? == w => arg.map(|x| !x),
                    U::LogicNot if w == 1 => arg.map(|x| u64::from(x == 0)),
                    U::Or if w == 1 => arg.map(|x| u64::from(x != 0)),
                    U::And if w == 1 => {
                        let full = mask(width(a)?);
                        arg.map(|x| u64::from(x == full))
                    }
                    U::Xor if w == 1 => arg.map(|x| u64::from(x.count_ones() & 1)),
                    _ => return None,
                }
            }
            I::Concat(_, ref xs) if !xs.is_empty() && xs.len() <= 64 => {
                let mut acc = [0u64; ROWS];
                let mut bits = 0;
                for &x in xs {
                    let n = width(x)?;
                    bits += n;
                    if bits > w {
                        return None;
                    }
                    let a = child(x)?;
                    for (val, b) in acc.iter_mut().zip(a) {
                        *val = val.wrapping_shl(n as u32) | b;
                    }
                }
                if bits != w {
                    return None;
                }
                acc
            }
            I::Mux(_, c, a, b) if width(c)? == 1 && width(a)? == w && width(b)? == w => {
                let (cond, t, f) = (child(c)?, child(a)?, child(b)?);
                std::array::from_fn(|i| if cond[i] != 0 { t[i] } else { f[i] })
            }
            I::Binary(_, a, op, b) => {
                let (wa, wb) = (width(a)?, width(b)?);
                let (left, right) = (child(a)?, child(b)?);
                let mut out = [0; ROWS];
                for ((value, x), y) in out.iter_mut().zip(left).zip(right) {
                    *value = match op {
                        B::And if wa == w && wb == w => x & y,
                        B::Or if wa == w && wb == w => x | y,
                        B::Xor if wa == w && wb == w => x ^ y,
                        B::LogicAnd if w == 1 => u64::from(x != 0 && y != 0),
                        B::LogicOr if w == 1 => u64::from(x != 0 || y != 0),
                        B::Eq | B::EqCase if wa == wb && w == 1 => u64::from(x == y),
                        B::Ne | B::NeCase if wa == wb && w == 1 => u64::from(x != y),
                        // Bounds checks and index adjustment for dynamic bit selects.
                        B::LtU if wa == wb && w == 1 => u64::from(x < y),
                        B::GtU if wa == wb && w == 1 => u64::from(x > y),
                        B::GeU if wa == wb && w == 1 => u64::from(x >= y),
                        B::LeU if wa == wb && w == 1 => u64::from(x <= y),
                        B::LtS if wa == wb && w == 1 => {
                            let sign = 1u64 << (wa - 1);
                            u64::from((x ^ sign) < (y ^ sign))
                        }
                        B::Add if wa == w && wb == w => x.wrapping_add(y),
                        B::Sub if wa == w && wb == w => x.wrapping_sub(y),
                        B::Shl if wa == w && y < w as u64 => x << y,
                        B::Shr if wa == w && y < w as u64 => x >> y,
                        _ => return None,
                    }
                }
                out
            }
            _ => return None,
        };
        for x in &mut v {
            *x &= mask(w);
        }
        self.memo.insert(r, v);
        Some(v)
    }
}
struct Plan {
    inputs: Vec<Input>,
    truth: u16,
    stride: usize,
    lanes: usize,
}

fn analyze(u: &Unit, d: &Defs<'_>, dst: R, parts: &[R]) -> Option<Plan> {
    let n = parts.len();
    if !(4..=64).contains(&n) || u.register_map[&dst].width() != n {
        return None;
    }
    let mut plan = Plan {
        inputs: vec![],
        truth: 0,
        stride: 0,
        lanes: n,
    };
    for (i, &r) in parts.iter().rev().enumerate() {
        if u.register_map[&r].width() != 1 {
            return None;
        }
        let mut lane = Lane::default();
        let values = lane.eval(u, d, r, 0)?;
        let truth = values
            .iter()
            .enumerate()
            .fold(0u16, |v, (b, x)| v | ((*x as u16) << b));
        if lane.inputs.is_empty() {
            return None;
        }
        if i == 0 {
            plan.inputs = lane.inputs;
            plan.truth = truth;
            continue;
        }
        if i == 1 {
            let step = lane.inputs[0].1.checked_sub(plan.inputs[0].1)?;
            if step == 0 || step * (n - 1) >= 64 {
                return None;
            }
            // Avoid expensive shuffles for short, cheap strided copies.
            if step > 1 && (n < 8 || lane.memo.len() < 3) {
                return None;
            }
            plan.stride = step;
        }
        if truth != plan.truth
            || lane.inputs.len() != plan.inputs.len()
            || !lane
                .inputs
                .iter()
                .zip(&plan.inputs)
                .all(|(&(x, b), &(src, start))| x == src && b == start + i * plan.stride)
        {
            return None;
        }
    }
    Some(plan)
}

// Shannon expansion. All operations act on independent bits, so the
// padding between result bits can be discarded once at the end.
struct Builder<'a, 'b> {
    code: &'a mut Code<'b>,
    width: usize,
    memo: HashMap<(usize, u16), R>,
}
impl Builder<'_, '_> {
    fn constant(&mut self, x: u64) -> R {
        let r = self.code.reg(self.width);
        self.code.out.push(I::Imm(r, SIRValue::new(x)));
        r
    }
    fn op(&mut self, x: R, op: B, y: R) -> R {
        let r = self.code.reg(self.width);
        self.code.out.push(I::Binary(r, x, op, y));
        r
    }
    fn invert(&mut self, x: R) -> R {
        let r = self.code.reg(self.width);
        self.code.out.push(I::Unary(r, U::BitNot, x));
        r
    }
    fn synth(&mut self, xs: &[R], table: u16) -> R {
        let key = (xs.len(), table);
        if let Some(r) = self.memo.get(&key) {
            return *r;
        }
        let full = mask(1 << xs.len()) as u16;
        let r = if table == 0 || table == full {
            self.constant(if table == 0 { 0 } else { mask(self.width) })
        } else {
            let (&x, rest) = xs.split_last().expect("non-constant table has inputs");
            let half = 1 << rest.len();
            let all = mask(half) as u16;
            let (lo, hi) = (table & all, table >> half);
            if lo == hi {
                self.synth(rest, lo)
            } else if lo == 0 && hi == all {
                x
            } else if lo == all && hi == 0 {
                self.invert(x)
            } else if lo == 0 || lo == all {
                let h = self.synth(rest, hi);
                if lo == 0 {
                    self.op(x, B::And, h)
                } else {
                    let nx = self.invert(x);
                    self.op(nx, B::Or, h)
                }
            } else if hi == 0 || hi == all {
                let l = self.synth(rest, lo);
                if hi == all {
                    self.op(x, B::Or, l)
                } else {
                    let nx = self.invert(x);
                    self.op(nx, B::And, l)
                }
            } else {
                let l = self.synth(rest, lo);
                if lo ^ hi == all {
                    self.op(x, B::Xor, l)
                } else {
                    let delta = self.synth(rest, lo ^ hi);
                    let gated = self.op(x, B::And, delta);
                    self.op(l, B::Xor, gated)
                }
            }
        };
        self.memo.insert(key, r);
        r
    }
    fn emit(&mut self, dst: R, p: Plan) {
        let w = self.width;
        let mut xs = vec![];
        for (src, b) in p.inputs {
            let r = self.code.reg(w);
            self.code.out.push(I::Slice(r, src, b, w));
            xs.push(r);
        }
        let table = p.truth & mask(1 << xs.len()) as u16;
        let mut value = self.synth(&xs, table);
        if p.stride > 1 {
            // At stage g, groups of g bits start at multiples of stride*g.
            // Stop once g >= p.lanes: lanes 0..p.lanes are already packed in
            // the low bits, and the final Slice discards everything above.
            let mut g = 1;
            while g < p.lanes {
                let active =
                    (0..p.lanes).fold(0u64, |a, i| a | (1u64 << ((i / g) * g * p.stride + i % g)));
                let m = self.constant(active);
                value = self.op(value, B::And, m);
                let dist = self.constant((g * (p.stride - 1)) as u64);
                let shifted = self.op(value, B::Shr, dist);
                value = self.op(value, B::Or, shifted);
                g *= 2;
            }
        }
        self.code.out.push(I::Slice(dst, value, 0, p.lanes));
    }
}

struct MatchedPlan {
    block: BlockId,
    pos: usize,
    dst: R,
    plan: Plan,
    parts: Vec<R>,
}

struct BitRewrite {
    block: BlockId,
    insert_at: usize,
    pos: usize,
    replacement: R,
}

fn rewrite_once(u: &mut Unit) -> usize {
    let plans = {
        let d = defs(u);
        let mut plans = vec![];
        for (pos, i) in instructions(u) {
            if let I::Concat(dst, parts) = i
                && let Some(plan) = analyze(u, &d, *dst, parts)
            {
                plans.push(MatchedPlan {
                    block: pos.0,
                    pos: pos.1,
                    dst: *dst,
                    plan,
                    parts: parts.clone(),
                });
            }
        }
        plans
    };
    if plans.is_empty() {
        return 0;
    }

    let cfg = SirCfg::analyze(u).ok();
    let mut def_pos: HashMap<R, (BlockId, Option<usize>)> = HashMap::default();
    let mut use_counts: HashMap<R, usize> = HashMap::default();
    for (&b, block) in &u.blocks {
        for &p in &block.params {
            def_pos.insert(p, (b, None));
        }
        for (idx, inst) in block.instructions.iter().enumerate() {
            if let Some(r) = inst.defined_register() {
                def_pos.insert(r, (b, Some(idx)));
            }
            inst.for_each_use(|r| *use_counts.entry(r).or_default() += 1);
        }
        block
            .terminator
            .for_each_use(|r| *use_counts.entry(r).or_default() += 1);
    }

    let all_plan_inputs: HashSet<R> = plans
        .iter()
        .flat_map(|m| m.plan.inputs.iter().map(|&(src, _)| src))
        .collect();

    let count = plans.len();
    let mut code = Code::new(u);
    let mut insertions: HashMap<BlockId, Vec<(usize, usize, Vec<Inst>)>> = HashMap::default();
    let mut deleted: HashMap<BlockId, HashSet<usize>> = HashMap::default();
    let mut rewrites: HashMap<R, BitRewrite> = HashMap::default();

    for m in plans {
        tracing::debug!(
            "CELOX_WORD_PACK lanes={} stride={} inputs={}",
            m.plan.lanes,
            m.plan.stride,
            m.plan.inputs.len()
        );
        let mut concat_counts: HashMap<R, usize> = HashMap::default();
        for &part in &m.parts {
            *concat_counts.entry(part).or_default() += 1;
        }
        let mut external_lanes: Vec<(R, usize)> = Vec::new();
        for (lane, &part) in m.parts.iter().rev().enumerate() {
            if use_counts.get(&part).copied().unwrap_or(0) > concat_counts[&part]
                && !all_plan_inputs.contains(&part)
                && !rewrites.contains_key(&part)
                && !external_lanes.iter().any(|&(r, _)| r == part)
            {
                external_lanes.push((part, lane));
            }
        }

        // Hoist pure packed synthesis as early in `m.block` as its inputs
        // allow when scalar lane bits have other uses in the block or
        // dominated blocks, so those uses can reuse slices of `m.dst`.
        let insert_at = if external_lanes.is_empty() {
            m.pos
        } else {
            let mut at = 0usize;
            for &(src, _) in &m.plan.inputs {
                if let Some(&(def_b, Some(def_i))) = def_pos.get(&src)
                    && def_b == m.block
                {
                    at = at.max(def_i + 1);
                }
            }
            at.min(m.pos)
        };

        let width = (m.plan.lanes - 1) * m.plan.stride + 1;
        Builder {
            code: &mut code,
            width,
            memo: HashMap::default(),
        }
        .emit(m.dst, m.plan);

        for (part, lane) in external_lanes {
            let bit = code.reg(1);
            code.out.push(I::Slice(bit, m.dst, lane, 1));
            rewrites.insert(
                part,
                BitRewrite {
                    block: m.block,
                    insert_at,
                    pos: m.pos,
                    replacement: bit,
                },
            );
        }

        insertions.entry(m.block).or_default().push((
            insert_at,
            m.pos,
            std::mem::take(&mut code.out),
        ));
        deleted.entry(m.block).or_default().insert(m.pos);
    }

    if !rewrites.is_empty() {
        for (&b, block) in &mut u.blocks {
            let del = deleted.get(&b);
            for (idx, inst) in block.instructions.iter_mut().enumerate() {
                if del.is_some_and(|set| set.contains(&idx)) {
                    continue;
                }
                inst.for_each_use_mut(|r| {
                    if let Some(rw) = rewrites.get(r) {
                        let dominated = if b == rw.block {
                            idx >= rw.insert_at && idx != rw.pos
                        } else {
                            cfg.as_ref().is_some_and(|c| c.dominates(rw.block, b))
                        };
                        if dominated {
                            *r = rw.replacement;
                        }
                    }
                });
            }
            block.terminator.for_each_use_mut(|r| {
                if let Some(rw) = rewrites.get(r) {
                    let dominated =
                        b == rw.block || cfg.as_ref().is_some_and(|c| c.dominates(rw.block, b));
                    if dominated {
                        *r = rw.replacement;
                    }
                }
            });
        }
    }

    for (block_id, mut block_ins) in insertions {
        block_ins.sort_by_key(|&(insert_at, pos, _)| (insert_at, pos));
        let del = deleted.remove(&block_id).unwrap_or_default();
        let extra: usize = block_ins.iter().map(|(_, _, code)| code.len()).sum();
        let block = u.blocks.get_mut(&block_id).unwrap();
        let old = std::mem::take(&mut block.instructions);
        let mut new_insts = Vec::with_capacity(old.len() + extra);
        let mut ins_iter = block_ins.into_iter().peekable();
        for (idx, inst) in old.into_iter().enumerate() {
            while let Some(&(at, _, _)) = ins_iter.peek() {
                if at == idx {
                    let (_, _, seq) = ins_iter.next().unwrap();
                    new_insts.extend(seq);
                } else {
                    break;
                }
            }
            if !del.contains(&idx) {
                new_insts.push(inst);
            }
        }
        for (_, _, seq) in ins_iter {
            new_insts.extend(seq);
        }
        block.instructions = new_insts;
    }

    crate::optimizer::sir::remove_dead_sir_definitions(u);
    count
}

fn rewrite(u: &mut Unit) -> usize {
    let mut total = 0;
    for _ in 0..4 {
        let count = rewrite_once(u);
        if count == 0 {
            break;
        }
        total += count;
    }
    total
}

pub(super) fn run(p: &mut OptimizedSir) {
    if p.sir.parallel.is_some() {
        return;
    }
    let us = &mut p.sir.updates;
    let mut count = us.observe.iter_mut().map(rewrite).sum::<usize>();
    for (_, units) in UpdateEntry::Transition.groups_mut(&mut us.events) {
        count += units.iter_mut().map(rewrite).sum::<usize>();
    }
    if count > 0 {
        tracing::info!("CELOX_WORD_PACK groups={count}");
    } else {
        tracing::debug!("CELOX_WORD_PACK groups={count}");
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn empty() -> Unit {
        Unit {
            entry_block_id: BlockId(0),
            blocks: HashMap::default(),
            register_map: HashMap::default(),
        }
    }

    #[test]
    fn native_word_matches_only_uniform_lanes() {
        let mut u = empty();
        let mut code = Code::new(&mut u);
        let a = code.reg(32);
        let b = code.reg(32);
        let mut parts = vec![];
        for i in (0..8).rev() {
            let x = code.reg(1);
            let y = code.reg(1);
            let v = code.reg(1);
            code.out.push(I::Slice(x, a, i, 1));
            code.out.push(I::Slice(y, b, i + 2, 1));
            code.out.push(I::Binary(v, x, B::Xor, y));
            parts.push(v);
        }
        let out = code.reg(8);
        let check = |code: &Code<'_>| {
            let d = code
                .out
                .iter()
                .map(|i| (i.defined_register().unwrap(), i))
                .collect();
            analyze(code.unit, &d, out, &parts)
        };
        let plan = check(&code).unwrap();
        assert_eq!(plan.inputs, [(a, 0), (b, 2)]);
        assert_eq!(plan.truth, 0x6666);
        if let I::Binary(_, _, ref mut op, _) = code.out[8] {
            *op = B::Or;
        }
        assert!(check(&code).is_none());
        if let I::Binary(_, _, ref mut op, _) = code.out[8] {
            *op = B::Xor;
        }
        if let I::Slice(_, _, ref mut offset, _) = code.out[7] {
            *offset += 1;
        }
        assert!(check(&code).is_none());
    }

    #[test]
    fn native_word_checks_guarded_dynamic_lookups() {
        // Only indices 1 and 2 select a set bit. Indices 0 and 3 would
        // also select set bits without the two bounds checks. Each lane
        // uses two adjacent bits of the same source.
        let mut u = empty();
        let mut c = Code::new(&mut u);
        let src = c.reg(16);
        let mut imm = |width, n: u64| {
            let r = c.reg(width);
            c.out.push(I::Imm(r, SIRValue::new(n)));
            r
        };
        let table = imm(5, 0b1_1110);
        let zero = imm(1, 0);
        let lower = imm(3, 1);
        let upper = imm(3, 2);
        let fallback = imm(3, 0);
        let addend = c.reg(3);
        let mut parts = Vec::new();
        for i in (0..8).rev() {
            let hi = c.reg(1);
            let lo = c.reg(1);
            let index = c.reg(3);
            let below = c.reg(1);
            let above = c.reg(1);
            let bad = c.reg(1);
            let offset = c.reg(3);
            let guarded = c.reg(3);
            let shifted = c.reg(5);
            let bit = c.reg(1);
            c.out.extend([
                I::Slice(hi, src, 2 * i + 1, 1),
                I::Slice(lo, src, 2 * i, 1),
                I::Concat(index, vec![zero, hi, lo]),
                I::Binary(below, index, B::LtU, lower),
                I::Binary(above, index, B::GtU, upper),
                I::Binary(bad, below, B::Or, above),
                I::Binary(offset, index, B::Add, addend),
                I::Mux(guarded, bad, fallback, offset),
                I::Binary(shifted, table, B::Shr, guarded),
                I::Slice(bit, shifted, 0, 1),
            ]);
            parts.push(bit);
        }
        let dst = c.reg(8);
        let check = |offset: u64| {
            let imm = I::Imm(addend, SIRValue::new(offset));
            let mut defs: Defs<'_> = c
                .out
                .iter()
                .map(|i| (i.defined_register().unwrap(), i))
                .collect();
            defs.insert(addend, &imm);
            analyze(c.unit, &defs, dst, &parts)
        };
        let plan = check(1).unwrap();
        assert_eq!(plan.inputs, [(src, 1), (src, 0)]);
        assert_eq!(plan.stride, 2);
        assert_eq!(plan.truth, 0x6666);

        // Three-bit addition wraps: indices 1 and 2 become 0 and 1.
        assert_eq!(check(7).unwrap().truth, 0x2222);
        // Index 2 plus 3 reaches the table width, so decline the rewrite.
        assert!(check(3).is_none());
    }

    #[test]
    fn native_word_synthesizes_every_four_input_function() {
        // Row i of the truth table is tested in bit i of a 16-bit word.
        let mut unit = empty();
        let mut c = Code::new(&mut unit);
        let xs = [c.reg(16), c.reg(16), c.reg(16), c.reg(16)];
        for t in 0..=u16::MAX {
            c.next = 4;
            c.out.clear();
            let result = Builder {
                code: &mut c,
                width: 16,
                memo: HashMap::default(),
            }
            .synth(&xs, t);
            let mut data = vec![0xaaaau16, 0xcccc, 0xf0f0, 0xff00];
            for inst in &c.out {
                assert_eq!(inst.defined_register().unwrap().0, data.len());
                data.push(match inst {
                    I::Imm(_, v) => u16::try_from(&v.payload).unwrap(),
                    I::Unary(_, U::BitNot, x) => !data[x.0],
                    I::Binary(_, x, B::And, y) => data[x.0] & data[y.0],
                    I::Binary(_, x, B::Or, y) => data[x.0] | data[y.0],
                    I::Binary(_, x, B::Xor, y) => data[x.0] ^ data[y.0],
                    _ => panic!("unexpected synthesis instruction"),
                });
            }
            assert_eq!(data[result.0], t);
        }
    }

    #[test]
    fn native_word_reuses_packed_bits_and_collapses_multi_stage_tree() {
        use celox_sir::{BasicBlock, SIRTerminator as T};

        let mut u = empty();
        let entry = u.entry_block_id;
        let mut c = Code::new(&mut u);
        let a = c.reg(16);
        let b = c.reg(16);
        // Split `a` and `b` into 8-bit sub-slices to exercise nested Slice canonicalization.
        let a_lo = c.reg(8);
        let a_hi = c.reg(8);
        let b_lo = c.reg(8);
        let b_hi = c.reg(8);
        c.out.extend([
            I::Slice(a_lo, a, 0, 8),
            I::Slice(a_hi, a, 8, 8),
            I::Slice(b_lo, b, 0, 8),
            I::Slice(b_hi, b, 8, 8),
        ]);

        // Stage 1: 16 scalar 1-bit XNOR lanes (`eq1[i] = !(a[i] ^ b[i])`),
        // with stage 2 (`eq2[j] = eq1[2j] & eq1[2j+1]`) consuming those bits
        // BEFORE the stage-1 Concat appears!
        let mut eq1_bits = Vec::new();
        for i in 0..16 {
            let (asrc, bsrc, off) = if i < 8 {
                (a_lo, b_lo, i)
            } else {
                (a_hi, b_hi, i - 8)
            };
            let sa = c.reg(1);
            let sb = c.reg(1);
            let xr = c.reg(1);
            let eq = c.reg(1);
            c.out.extend([
                I::Slice(sa, asrc, off, 1),
                I::Slice(sb, bsrc, off, 1),
                I::Binary(xr, sa, B::Xor, sb),
                I::Unary(eq, U::BitNot, xr),
            ]);
            eq1_bits.push(eq);
        }

        // Stage 2 uses `eq1_bits` BEFORE `eq1_word` is concatenated!
        let mut eq2_bits = Vec::new();
        for j in 0..8 {
            let and = c.reg(1);
            c.out
                .push(I::Binary(and, eq1_bits[2 * j], B::And, eq1_bits[2 * j + 1]));
            eq2_bits.push(and);
        }
        let eq1_word = c.reg(16);
        c.out.push(I::Concat(
            eq1_word,
            eq1_bits.iter().copied().rev().collect(),
        ));
        let eq2_word = c.reg(8);
        c.out.push(I::Concat(
            eq2_word,
            eq2_bits.iter().copied().rev().collect(),
        ));

        // Keep both words live via a Store.
        let sink = Addr {
            region: celox_design::STABLE_REGION,
            instance_id: celox_design::InstanceId(0),
            var_id: celox_design::StateObjectId(0),
        };
        let lo8 = c.reg(8);
        let live = c.reg(8);
        c.out.push(I::Slice(lo8, eq1_word, 0, 8));
        c.out.push(I::Binary(live, lo8, B::Xor, eq2_word));
        c.out.push(I::Store(
            sink,
            celox_sir::SIROffset::Static(0),
            8,
            live,
            vec![],
            vec![],
        ));

        let insts = std::mem::take(&mut c.out);
        u.blocks.insert(
            entry,
            BasicBlock {
                id: entry,
                params: vec![a, b],
                instructions: insts,
                terminator: T::Return,
            },
        );
        u.verify();

        let count = rewrite(&mut u);
        u.verify();
        // Both stage 1 (16-bit eq1) and stage 2 (8-bit stride-2 eq2) should pack!
        assert_eq!(
            count, 2,
            "expected both stage-1 and stage-2 concats to pack"
        );
        let remaining_concats = u.blocks[&entry]
            .instructions
            .iter()
            .filter(|i| matches!(i, I::Concat(..)))
            .count();
        assert_eq!(remaining_concats, 0);
        // All 16 scalar 1-bit BitNot instructions should be eliminated.
        let bitnots_1 = u.blocks[&entry]
            .instructions
            .iter()
            .filter(|i| matches!(i, I::Unary(d, U::BitNot, _) if u.register_map[d].width() == 1))
            .count();
        assert_eq!(bitnots_1, 0);
    }

    #[test]
    fn native_word_respects_dominance_when_reusing_bits() {
        use celox_sir::{BasicBlock, SIRTerminator as T};

        let mut u = empty();
        let b0 = BlockId(0);
        let b_pack = BlockId(1);
        let b_dom = BlockId(2);
        let b_sib = BlockId(3);
        let mut c = Code::new(&mut u);
        let cond = c.reg(1);
        let a = c.reg(8);
        let b = c.reg(8);
        let mut bits = Vec::new();
        for i in 0..8 {
            let sa = c.reg(1);
            let sb = c.reg(1);
            let xr = c.reg(1);
            c.out.extend([
                I::Slice(sa, a, i, 1),
                I::Slice(sb, b, i, 1),
                I::Binary(xr, sa, B::Xor, sb),
            ]);
            bits.push(xr);
        }
        let b0_insts = std::mem::take(&mut c.out);

        let sink = Addr {
            region: celox_design::STABLE_REGION,
            instance_id: celox_design::InstanceId(0),
            var_id: celox_design::StateObjectId(1),
        };
        let word = c.reg(8);
        let b_pack_insts = vec![
            I::Concat(word, bits.iter().copied().rev().collect()),
            I::Store(
                sink,
                celox_sir::SIROffset::Static(0),
                8,
                word,
                vec![],
                vec![],
            ),
        ];

        let dom_use = c.reg(1);
        let b_dom_insts = vec![
            I::Unary(dom_use, U::BitNot, bits[3]),
            I::Store(
                sink,
                celox_sir::SIROffset::Static(0),
                1,
                dom_use,
                vec![],
                vec![],
            ),
        ];

        let sib_use = c.reg(1);
        let b_sib_insts = vec![
            I::Unary(sib_use, U::BitNot, bits[3]),
            I::Store(
                sink,
                celox_sir::SIROffset::Static(0),
                1,
                sib_use,
                vec![],
                vec![],
            ),
        ];

        u.blocks.insert(
            b0,
            BasicBlock {
                id: b0,
                params: vec![cond, a, b],
                instructions: b0_insts,
                terminator: T::Branch {
                    cond,
                    true_block: (b_pack, vec![]),
                    false_block: (b_sib, vec![]),
                },
            },
        );
        u.blocks.insert(
            b_pack,
            BasicBlock {
                id: b_pack,
                params: vec![],
                instructions: b_pack_insts,
                terminator: T::Jump(b_dom, vec![]),
            },
        );
        u.blocks.insert(
            b_dom,
            BasicBlock {
                id: b_dom,
                params: vec![],
                instructions: b_dom_insts,
                terminator: T::Return,
            },
        );
        u.blocks.insert(
            b_sib,
            BasicBlock {
                id: b_sib,
                params: vec![],
                instructions: b_sib_insts,
                terminator: T::Return,
            },
        );
        u.verify();

        assert_eq!(rewrite(&mut u), 1);
        u.verify();
        // Dominated successor `b_dom` reuses the sliced bit from `word`, while
        // non-dominated sibling `b_sib` keeps using the original `bits[3]`.
        let I::Unary(_, U::BitNot, dom_arg) = u.blocks[&b_dom].instructions[0] else {
            panic!("expected BitNot in b_dom");
        };
        let I::Unary(_, U::BitNot, sib_arg) = u.blocks[&b_sib].instructions[0] else {
            panic!("expected BitNot in b_sib");
        };
        assert_ne!(dom_arg, bits[3], "dominated block should reuse packed bit");
        assert_eq!(
            sib_arg, bits[3],
            "sibling block must keep original scalar bit"
        );
    }

    #[test]
    fn native_word_strided_compaction_matches_exact_lanes() {
        for (lanes, stride) in [(8usize, 2usize), (6, 2), (5, 3), (16, 2)] {
            let width = (lanes - 1) * stride + 1;
            let mut u = empty();
            let mut c = Code::new(&mut u);
            let src = c.reg(width);
            let dst = c.reg(lanes);
            let plan = Plan {
                inputs: vec![(src, 0)],
                truth: 0b1010_1010_1010_1010, // identity on input 0
                stride,
                lanes,
            };
            Builder {
                code: &mut c,
                width,
                memo: HashMap::default(),
            }
            .emit(dst, plan);

            // Evaluate emitted code on representative bit patterns.
            for sample in [
                0u64,
                u64::MAX,
                0x5555_5555,
                0xaaaa_aaaa,
                0x1234_5678,
                0x9b6d_3e17,
            ] {
                let in_val = sample & mask(width);
                let mut regs: HashMap<R, u64> = HashMap::default();
                regs.insert(src, in_val);
                for inst in &c.out {
                    match inst {
                        I::Imm(r, v) => {
                            let w = c.unit.register_map[r].width();
                            regs.insert(*r, u64::try_from(&v.payload).unwrap() & mask(w));
                        }
                        I::Slice(r, s, off, w) => {
                            regs.insert(*r, (regs[s] >> off) & mask(*w));
                        }
                        I::Binary(r, x, op, y) => {
                            let w = c.unit.register_map[r].width();
                            let v = match op {
                                B::And => regs[x] & regs[y],
                                B::Or => regs[x] | regs[y],
                                B::Xor => regs[x] ^ regs[y],
                                B::Shr => regs[x] >> regs[y],
                                _ => panic!("unexpected op {op:?}"),
                            };
                            regs.insert(*r, v & mask(w));
                        }
                        _ => panic!("unexpected inst {inst:?}"),
                    }
                }
                let expected =
                    (0..lanes).fold(0u64, |acc, i| acc | (((in_val >> (i * stride)) & 1) << i));
                assert_eq!(
                    regs[&dst], expected,
                    "lanes={lanes} stride={stride} in={in_val:#x}"
                );
            }
        }
    }
}
