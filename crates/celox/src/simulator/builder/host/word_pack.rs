//! Combine a concat of repeated scalar functions into one bit-sliced word.
//! Restrict the proof to pure, two-state integer expressions over at most
//! four independent bits. No memory operation is moved or widened.
use crate::HashMap;
use crate::ir::{OptimizedSir, RegionedAbsoluteAddr as Addr};
use celox_design::{BinaryOp as B, UnaryOp as U};
use celox_sir::{
    BlockId, ExecutionUnit, RegisterId as R, RegisterType, SIRInstruction as I, SIRValue,
    UpdateEntry,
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
                    let key = (x, b);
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
            if step > 1 && (n < 8 || lane.memo.len() < 8) {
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
            let mut g = 1;
            loop {
                let active =
                    (0..p.lanes).fold(0u64, |a, i| a | (1u64 << ((i / g) * g * p.stride + i % g)));
                let m = self.constant(active);
                value = self.op(value, B::And, m);
                if g >= p.lanes {
                    break;
                }
                let dist = self.constant((g * (p.stride - 1)) as u64);
                let shifted = self.op(value, B::Shr, dist);
                value = self.op(value, B::Or, shifted);
                g *= 2;
            }
        }
        self.code.out.push(I::Slice(dst, value, 0, p.lanes));
    }
}
fn rewrite(u: &mut Unit) -> usize {
    let d = defs(u);
    let mut plans = vec![];
    for (pos, i) in instructions(u) {
        if let I::Concat(dst, parts) = i
            && let Some(p) = analyze(u, &d, *dst, parts)
        {
            plans.push((pos, *dst, p));
        }
    }
    if plans.is_empty() {
        return 0;
    }
    let count = plans.len();
    let mut code = Code::new(u);
    // Positions are traversed backwards within each block.
    for ((block, pos), dst, p) in plans.into_iter().rev() {
        tracing::debug!(
            "CELOX_WORD_PACK lanes={} stride={} inputs={}",
            p.lanes,
            p.stride,
            p.inputs.len()
        );
        let width = (p.lanes - 1) * p.stride + 1;
        Builder {
            code: &mut code,
            width,
            memo: HashMap::default(),
        }
        .emit(dst, p);
        code.unit
            .blocks
            .get_mut(&block)
            .unwrap()
            .instructions
            .splice(pos..=pos, code.out.drain(..));
    }
    crate::optimizer::sir::remove_dead_sir_definitions(u);
    count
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
}
