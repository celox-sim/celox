//! Bit facts for machine-width SSA arithmetic, including packed array offsets.

use super::*;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct KnownBits {
    zero: u64,
    one: u64,
}

impl KnownBits {
    fn refine(&mut self, computed: Self) -> bool {
        let before = *self;
        self.zero |= computed.zero;
        self.one |= computed.one;
        debug_assert_eq!(self.zero & self.one, 0);
        *self != before
    }

    fn constant(value: u64) -> Self {
        Self {
            zero: !value,
            one: value,
        }
    }

    fn value(self) -> Option<u64> {
        (self.zero | self.one == u64::MAX).then_some(self.one)
    }

    fn power_of_two(self) -> Option<u64> {
        self.value().filter(|n| n.is_power_of_two())
    }

    fn truth(self) -> Option<bool> {
        if self.one != 0 {
            Some(true)
        } else {
            (self.zero == u64::MAX).then_some(false)
        }
    }

    fn compare(self, other: Self, kind: CmpKind) -> Self {
        if let (Some(lhs), Some(rhs)) = (self.value(), other.value()) {
            let value = match kind {
                CmpKind::Eq => lhs == rhs,
                CmpKind::Ne => lhs != rhs,
                CmpKind::LtU => lhs < rhs,
                CmpKind::LeU => lhs <= rhs,
                CmpKind::GtU => lhs > rhs,
                CmpKind::GeU => lhs >= rhs,
                CmpKind::LtS => (lhs as i64) < (rhs as i64),
                CmpKind::LeS => (lhs as i64) <= (rhs as i64),
                CmpKind::GtS => (lhs as i64) > (rhs as i64),
                CmpKind::GeS => (lhs as i64) >= (rhs as i64),
            };
            return Self::constant(u64::from(value));
        }
        if (self.zero & other.one) | (self.one & other.zero) != 0 {
            match kind {
                CmpKind::Eq => return Self::constant(0),
                CmpKind::Ne => return Self::constant(1),
                _ => {}
            }
        }
        let signed = matches!(
            kind,
            CmpKind::LtS | CmpKind::LeS | CmpKind::GtS | CmpKind::GeS
        );
        // Flipping the sign bit converts signed order to unsigned order,
        // including a range whose sign is not known yet.
        let (left, right) = if signed {
            let sign = Self::constant(1 << 63);
            (self.xor(sign), other.xor(sign))
        } else {
            (self, other)
        };
        let (min_left, max_left) = (left.one, !left.zero);
        let (min_right, max_right) = (right.one, !right.zero);
        let value = match kind {
            CmpKind::LtU | CmpKind::LtS if max_left < min_right => Some(true),
            CmpKind::LtU | CmpKind::LtS if min_left >= max_right => Some(false),
            CmpKind::LeU | CmpKind::LeS if max_left <= min_right => Some(true),
            CmpKind::LeU | CmpKind::LeS if min_left > max_right => Some(false),
            CmpKind::GtU | CmpKind::GtS if min_left > max_right => Some(true),
            CmpKind::GtU | CmpKind::GtS if max_left <= min_right => Some(false),
            CmpKind::GeU | CmpKind::GeS if min_left >= max_right => Some(true),
            CmpKind::GeU | CmpKind::GeS if max_left < min_right => Some(false),
            _ => None,
        };
        if let Some(value) = value {
            return Self::constant(u64::from(value));
        }
        Self::default().truncate(1)
    }

    fn truncate(self, mask: u64) -> Self {
        Self {
            zero: self.zero | !mask,
            one: self.one & mask,
        }
    }

    fn join(self, other: Self) -> Self {
        Self {
            zero: self.zero & other.zero,
            one: self.one & other.one,
        }
    }

    fn not(self) -> Self {
        Self {
            zero: self.one,
            one: self.zero,
        }
    }

    fn and(self, other: Self) -> Self {
        Self {
            zero: self.zero | other.zero,
            one: self.one & other.one,
        }
    }

    fn or(self, other: Self) -> Self {
        Self {
            zero: self.zero & other.zero,
            one: self.one | other.one,
        }
    }

    fn xor(self, other: Self) -> Self {
        Self {
            zero: (self.zero & other.zero) | (self.one & other.one),
            one: (self.zero & other.one) | (self.one & other.zero),
        }
    }

    fn add(self, other: Self) -> Self {
        // A carry is monotone in the lower input bits. Evaluate the minimum
        // and maximum inputs to find which carry-in bits are fixed, then XOR
        // those with the fixed operand bits. This also preserves u64 wrapping.
        let min_sum = self.one.wrapping_add(other.one);
        let max_sum = (!self.zero).wrapping_add(!other.zero);
        let min_carry = min_sum ^ self.one ^ other.one;
        let max_carry = max_sum ^ !self.zero ^ !other.zero;
        let known = (self.zero | self.one) & (other.zero | other.one) & !(min_carry ^ max_carry);
        Self {
            zero: !min_sum & known,
            one: min_sum & known,
        }
    }

    fn sub(self, other: Self) -> Self {
        // a - b = !(!a + b) modulo 2^64. Track the borrow in one carry
        // chain. Computing a + !b first loses correlations with the +1,
        // e.g. the high zeros of (2^n - 1) minus an n-bit index.
        self.not().add(other).not()
    }

    fn mul(self, other: Self) -> Self {
        // Split each operand into a fixed low part and an unknown multiple
        // of a power of two. All three terms involving an unknown part are
        // multiples of 2^known_low, even when multiplication wraps.
        let left_unknown = (!(self.zero | self.one)).trailing_zeros();
        let right_unknown = (!(other.zero | other.one)).trailing_zeros();
        let known_low = (left_unknown + other.one.trailing_zeros())
            .min(right_unknown + self.one.trailing_zeros())
            .min(left_unknown + right_unknown)
            .min(64);
        let low_mask = u64::MAX.checked_shr(64 - known_low).unwrap_or(0);
        let product = self.one.wrapping_mul(other.one);
        let mut zero = !product & low_mask;
        if let Some(max) = (!self.zero).checked_mul(!other.zero) {
            zero |= u64::MAX.checked_shl(64 - max.leading_zeros()).unwrap_or(0);
        }
        Self {
            zero,
            one: product & low_mask,
        }
    }

    fn shl(self, shift: u8) -> Self {
        Self {
            zero: !(!self.zero).checked_shl(u32::from(shift)).unwrap_or(0),
            one: self.one.checked_shl(u32::from(shift)).unwrap_or(0),
        }
    }

    fn shr(self, shift: u8) -> Self {
        Self {
            zero: !(!self.zero).checked_shr(u32::from(shift)).unwrap_or(0),
            one: self.one.checked_shr(u32::from(shift)).unwrap_or(0),
        }
    }
}

fn comparison_selection(inst: &MInst, bits: impl Fn(VReg) -> KnownBits) -> Option<VReg> {
    let (condition, true_val, false_val) = match *inst {
        MInst::CmpSelect {
            lhs,
            rhs,
            kind,
            true_val,
            false_val,
            ..
        } => (
            bits(lhs).compare(bits(rhs), kind).truth(),
            true_val,
            false_val,
        ),
        MInst::CmpImmSelect {
            lhs,
            imm,
            kind,
            true_val,
            false_val,
            ..
        } => (
            bits(lhs)
                .compare(KnownBits::constant(imm as u64), kind)
                .truth(),
            true_val,
            false_val,
        ),
        MInst::GuardedCmpSelect {
            guard,
            lhs,
            rhs,
            kind,
            true_val,
            false_val,
            ..
        } => {
            let condition = match (
                bits(guard).truth(),
                bits(lhs).compare(bits(rhs), kind).truth(),
            ) {
                (Some(false), _) | (_, Some(false)) => Some(false),
                (Some(true), Some(true)) => Some(true),
                _ => None,
            };
            (condition, true_val, false_val)
        }
        _ => return None,
    };
    condition.map(|condition| if condition { true_val } else { false_val })
}

fn instruction_bits(
    inst: &MInst,
    facts: &[KnownBits],
    load_known_bits: &HashMap<VReg, (bool, BaseReg, i32, OpSize, u8)>,
) -> KnownBits {
    let bits = |value: VReg| facts[value.0 as usize];
    let low32 = u64::from(u32::MAX);
    match inst {
        MInst::LoadImm { value, .. } => KnownBits::constant(*value),
        MInst::Load {
            dst,
            base,
            offset,
            size,
        } => {
            let mask = load_known_bits
                .get(dst)
                .filter(|&&(indexed, b, off, sz, _)| {
                    !indexed && b == *base && off == *offset && sz == *size
                })
                .map_or_else(
                    || machine_width_mask(*size),
                    |&(_, _, _, _, width)| {
                        if width == 0 {
                            0
                        } else {
                            u64::MAX >> (64 - u32::from(width))
                        }
                    },
                );
            KnownBits::default().truncate(mask)
        }
        MInst::LoadIndexed {
            dst,
            base,
            offset,
            size,
            ..
        } => {
            let mask = load_known_bits
                .get(dst)
                .filter(|&&(indexed, b, off, sz, _)| {
                    indexed && b == *base && off == *offset && sz == *size
                })
                .map_or_else(
                    || machine_width_mask(*size),
                    |&(_, _, _, _, width)| {
                        if width == 0 {
                            0
                        } else {
                            u64::MAX >> (64 - u32::from(width))
                        }
                    },
                );
            KnownBits::default().truncate(mask)
        }
        MInst::LoadPtr { size, .. } | MInst::LoadPtrIndexed { size, .. } => {
            KnownBits::default().truncate(machine_width_mask(*size))
        }
        MInst::Mov { src, .. } => bits(*src),
        MInst::Mov32 { src, .. } => bits(*src).truncate(low32),
        MInst::BitNot { src, .. } => bits(*src).not(),
        MInst::Neg { src, .. } => KnownBits::constant(0).sub(bits(*src)),
        MInst::And { lhs, rhs, .. } => bits(*lhs).and(bits(*rhs)),
        MInst::And32 { lhs, rhs, .. } => bits(*lhs).and(bits(*rhs)).truncate(low32),
        MInst::AndImm { src, imm, .. } => bits(*src).and(KnownBits::constant(*imm)),
        MInst::AndImm32 { src, imm, .. } => bits(*src).and(KnownBits::constant(u64::from(*imm))),
        MInst::Or { lhs, rhs, .. } => bits(*lhs).or(bits(*rhs)),
        MInst::Or32 { lhs, rhs, .. } => bits(*lhs).or(bits(*rhs)).truncate(low32),
        MInst::OrImm { src, imm, .. } => bits(*src).or(KnownBits::constant(*imm)),
        MInst::Xor { lhs, rhs, .. } => bits(*lhs).xor(bits(*rhs)),
        MInst::Xor32 { lhs, rhs, .. } => bits(*lhs).xor(bits(*rhs)).truncate(low32),
        MInst::XorImm { src, imm, .. } => bits(*src).xor(KnownBits::constant(*imm)),
        MInst::XorImm32 { src, imm, .. } => bits(*src)
            .xor(KnownBits::constant(u64::from(*imm)))
            .truncate(low32),
        MInst::Add { lhs, rhs, .. } => bits(*lhs).add(bits(*rhs)),
        MInst::Add32 { lhs, rhs, .. } => bits(*lhs).add(bits(*rhs)).truncate(low32),
        MInst::AddImm { src, imm, .. } => bits(*src).add(KnownBits::constant(*imm as u64)),
        MInst::Sub { lhs, rhs, .. } => bits(*lhs).sub(bits(*rhs)),
        MInst::Sub32 { lhs, rhs, .. } => bits(*lhs).sub(bits(*rhs)).truncate(low32),
        MInst::SubImm { src, imm, .. } => {
            bits(*src).add(KnownBits::constant((*imm as u64).wrapping_neg()))
        }
        MInst::Mul { lhs, rhs, .. } => bits(*lhs).mul(bits(*rhs)),
        MInst::Mul32 { lhs, rhs, .. } => bits(*lhs).mul(bits(*rhs)).truncate(low32),
        MInst::MulImm { src, imm, .. } => bits(*src).mul(KnownBits::constant(*imm as u64)),
        MInst::MulImm32 { src, imm, .. } => bits(*src)
            .mul(KnownBits::constant(*imm as u64))
            .truncate(low32),
        MInst::UDiv { lhs, rhs, .. } => bits(*rhs)
            .power_of_two()
            .map(|d| bits(*lhs).shr(d.trailing_zeros() as u8))
            .unwrap_or_default(),
        MInst::URem { lhs, rhs, .. } => bits(*rhs)
            .power_of_two()
            .map(|d| bits(*lhs).truncate(d - 1))
            .unwrap_or_default(),
        MInst::ShrImm { src, imm, .. } => bits(*src).shr(*imm),
        MInst::ShlImm { src, imm, .. } => bits(*src).shl(*imm),
        MInst::Cmp { lhs, rhs, kind, .. } => bits(*lhs).compare(bits(*rhs), *kind),
        MInst::CmpImm { lhs, imm, kind, .. } => {
            bits(*lhs).compare(KnownBits::constant(*imm as u64), *kind)
        }
        MInst::Shl { lhs, rhs, .. } => {
            if bits(*lhs).value() == Some(0) {
                return KnownBits::constant(0);
            }
            bits(*rhs).value().map_or_else(KnownBits::default, |shift| {
                bits(*lhs).shl(shift.min(64) as u8)
            })
        }
        MInst::Shr { lhs, rhs, .. } => {
            if bits(*lhs).value() == Some(0) {
                return KnownBits::constant(0);
            }
            bits(*rhs).value().map_or_else(KnownBits::default, |shift| {
                bits(*lhs).shr(shift.min(64) as u8)
            })
        }
        MInst::Popcnt { .. } => KnownBits::default().truncate(0x7f),
        MInst::Pext { mask, .. } => {
            let max_bits = (!bits(*mask).zero).count_ones();
            let keep = if max_bits == 0 {
                0
            } else {
                u64::MAX >> (64 - max_bits)
            };
            KnownBits::default().truncate(keep)
        }
        MInst::Pdep { mask, .. } => KnownBits::default().truncate(!bits(*mask).zero),
        MInst::BsrOr { zero_value, .. } => {
            KnownBits::default().truncate(0x3f | u64::from(*zero_value))
        }
        MInst::Select {
            cond,
            true_val,
            false_val,
            ..
        } => match bits(*cond).truth() {
            Some(true) => bits(*true_val),
            Some(false) => bits(*false_val),
            None => bits(*true_val).join(bits(*false_val)),
        },
        MInst::CmpSelect {
            true_val,
            false_val,
            ..
        }
        | MInst::CmpImmSelect {
            true_val,
            false_val,
            ..
        }
        | MInst::GuardedCmpSelect {
            true_val,
            false_val,
            ..
        } => comparison_selection(inst, bits)
            .map_or_else(|| bits(*true_val).join(bits(*false_val)), bits),
        _ => KnownBits::default(),
    }
}

/// Start with unknown bits and refine along SSA uses, revisiting a loop only
/// when one of its inputs improves. Phi joins retain facts shared by every
/// incoming edge; they never assume a constant from just the entry edge.
pub(super) fn known_zeros(func: &MFunction) -> Vec<u64> {
    analyze(func).into_iter().map(|bits| bits.zero).collect()
}

// Evaluate the initial worklist in block order. Only a definition that
// improves after a consumer has already read it can require another visit.
// This includes backedges and blocks stored out of dominance order.
fn propagate_in_order(func: &MFunction, facts: &mut [KnownBits]) -> Vec<VReg> {
    let mut read = vec![false; facts.len()];
    let mut late = Vec::new();
    for block in &func.blocks {
        for phi in &block.phis {
            let bits = phi
                .sources
                .iter()
                .map(|&(_, src)| {
                    read[src.0 as usize] = true;
                    facts[src.0 as usize]
                })
                .reduce(KnownBits::join)
                .unwrap_or_default();
            let index = phi.dst.0 as usize;
            if facts[index].refine(bits) && read[index] {
                late.push(phi.dst);
            }
        }
        for inst in &block.insts {
            let Some(dst) = inst.def() else { continue };
            for src in inst.uses() {
                read[src.0 as usize] = true;
            }
            let index = dst.0 as usize;
            let computed = instruction_bits(inst, facts, &func.load_known_bits);
            if facts[index].refine(computed) && read[index] {
                late.push(dst);
            }
        }
    }
    late
}

fn analyze(func: &MFunction) -> Vec<KnownBits> {
    let value_count = func.vregs.count() as usize;
    let mut facts = vec![KnownBits::default(); value_count];
    for (index, zero) in counted_loop::index_zeros(func) {
        facts[index.0 as usize].zero = zero;
    }
    // As in possible-one propagation, settle short backward dependencies
    // in layout order before building the full def-use graph.
    if propagate_in_order(func, &mut facts).is_empty() {
        return facts;
    }
    let late = propagate_in_order(func, &mut facts);
    if late.is_empty() {
        return facts;
    }
    // Allocate the sparse dependency graph only for a nontrivial fixed
    // point. Facts computed in the first pass are already available.
    let mut definitions = vec![None::<ValueDefinition>; value_count];
    let mut users = vec![Vec::<VReg>::new(); value_count];
    let mut queue = VecDeque::new();
    let mut queued = vec![false; value_count];
    for (block, body) in func.blocks.iter().enumerate() {
        for (phi, row) in body.phis.iter().enumerate() {
            definitions[row.dst.0 as usize] = Some(ValueDefinition::Phi { block, phi });
            for &(_, source) in &row.sources {
                users[source.0 as usize].push(row.dst);
            }
        }
        for (instruction, inst) in body.insts.iter().enumerate() {
            let Some(dst) = inst.def() else { continue };
            definitions[dst.0 as usize] = Some(ValueDefinition::Instruction { block, instruction });
            for source in inst.uses() {
                users[source.0 as usize].push(dst);
            }
        }
    }
    let enqueue_users = |index: usize, queue: &mut VecDeque<VReg>, queued: &mut [bool]| {
        for &user in &users[index] {
            if !queued[user.0 as usize] {
                queued[user.0 as usize] = true;
                queue.push_back(user);
            }
        }
    };
    for dst in late {
        enqueue_users(dst.0 as usize, &mut queue, &mut queued);
    }
    while let Some(value) = queue.pop_front() {
        let index = value.0 as usize;
        queued[index] = false;
        let computed = match definitions[index] {
            Some(ValueDefinition::Phi { block, phi }) => func.blocks[block].phis[phi]
                .sources
                .iter()
                .map(|(_, source)| facts[source.0 as usize])
                .reduce(KnownBits::join)
                .unwrap_or_default(),
            Some(ValueDefinition::Instruction { block, instruction }) => instruction_bits(
                &func.blocks[block].insts[instruction],
                &facts,
                &func.load_known_bits,
            ),
            None => continue,
        };
        if facts[index].refine(computed) {
            enqueue_users(index, &mut queue, &mut queued);
        }
    }
    facts
}

#[test]
fn bit_fold_inserts_helpers_before_their_users_and_reuses_block_storage() {
    for n in 0..=9 {
        let inst = |i: usize| MInst::LoadImm {
            dst: VReg(i as u32),
            value: i as u64,
        };
        for mask in 0..(1usize << n) {
            let mut body = Vec::with_capacity(2 * n);
            let mut expected = Vec::new();
            let mut additions = Vec::new();
            for i in 0..n {
                if mask & (1 << i) != 0 {
                    additions.push((i, inst(n + i)));
                    expected.push(inst(n + i));
                }
                body.push(inst(i));
                expected.push(inst(i));
            }
            let storage = body.as_ptr();
            insert_helpers(&mut body, &mut additions);
            assert_eq!(body, expected);
            assert!(additions.is_empty());
            assert_eq!(body.as_ptr(), storage);
        }
    }
}

/// If `vreg` is `(-b) & mask` where `b` is a boolean (`0` or `1`), return `(b, mask)`.
fn bit_scatter_source(
    vreg: VReg,
    definitions: &HashMap<VReg, MInst>,
    facts: &[KnownBits],
) -> Option<(VReg, u64)> {
    let (inner, mask) = match definitions.get(&vreg)? {
        MInst::AndImm { src, imm, .. } => (*src, *imm),
        MInst::AndImm32 { src, imm, .. } => (*src, u64::from(*imm)),
        _ => return None,
    };
    let MInst::Neg { src: b, .. } = *definitions.get(&inner)? else {
        return None;
    };
    (facts[b.0 as usize].zero & !1 == !1).then_some((b, mask))
}

/// Resolve fixed portions of dynamic bit addresses before allocation. For
/// example, `(index * 288 + 163) & 7` is always 3, so it needs neither an
/// address-dependent mask nor a variable shift in the generated code. Move
/// byte-address arithmetic ahead of a right shift only when the bit facts
/// prove that the original multiply/add/left shift cannot wrap.
pub(super) fn fold(func: &mut MFunction) {
    let facts = analyze(func);
    let mut uses = vec![0usize; facts.len()];
    let mut definitions = HashMap::default();
    for block in &func.blocks {
        for phi in &block.phis {
            for &(_, src) in &phi.sources {
                uses[src.0 as usize] += 1;
            }
        }
        for inst in &block.insts {
            for src in inst.uses() {
                uses[src.0 as usize] += 1;
            }
            if matches!(
                inst,
                MInst::ShlImm { .. }
                    | MInst::ShrImm { .. }
                    | MInst::AddImm { .. }
                    | MInst::Mul { .. }
                    | MInst::MulImm { .. }
                    | MInst::AndImm { .. }
                    | MInst::AndImm32 { .. }
                    | MInst::Neg { .. }
                    | MInst::Or { .. }
                    | MInst::Or32 { .. }
            ) {
                definitions.insert(inst.def().unwrap(), inst.clone());
            }
        }
    }
    let mut additions = Vec::new();
    for block in &mut func.blocks {
        for (index, inst) in block.insts.iter_mut().enumerate() {
            let mut before = |extra| additions.push((index, extra));
            if let Some(dst) = inst.def()
                && let Some(value) = facts[dst.0 as usize].value()
            {
                *inst = MInst::LoadImm { dst, value };
            } else if let MInst::UDiv { dst, lhs, rhs } | MInst::URem { dst, lhs, rhs } = *inst
                && let Some(divisor) = facts[rhs.0 as usize].power_of_two()
            {
                // Normalizing an array offset by its element width often
                // leaves a power-of-two divisor, including one for bit arrays.
                let mask = divisor - 1;
                *inst = if matches!(inst, MInst::UDiv { .. }) {
                    if divisor == 1 {
                        MInst::Mov { dst, src: lhs }
                    } else {
                        MInst::ShrImm {
                            dst,
                            src: lhs,
                            imm: divisor.trailing_zeros() as u8,
                        }
                    }
                } else if mask <= u64::from(u32::MAX) {
                    MInst::AndImm {
                        dst,
                        src: lhs,
                        imm: mask,
                    }
                } else {
                    let Some(rhs) = try_alloc_helper(
                        &mut func.vregs,
                        &mut func.spill_descs,
                        SpillDesc::remat(mask),
                    ) else {
                        continue;
                    };
                    before(MInst::LoadImm {
                        dst: rhs,
                        value: mask,
                    });
                    MInst::And { dst, lhs, rhs }
                };
            } else if let Some(src) = comparison_selection(inst, |value| facts[value.0 as usize]) {
                *inst = MInst::Mov {
                    dst: inst.def().unwrap(),
                    src,
                };
            } else if let MInst::CmpImm {
                dst,
                lhs,
                imm,
                kind,
            } = *inst
                && ((kind == CmpKind::Ne && imm == 0) || (kind == CmpKind::Eq && imm == 1))
                && facts[lhs.0 as usize].zero & !1 == !1
            {
                *inst = MInst::Mov { dst, src: lhs };
            } else if let MInst::Select {
                dst,
                cond,
                true_val,
                false_val,
            } = *inst
            {
                let condition = facts[cond.0 as usize];
                let true_bits = facts[true_val.0 as usize];
                let false_bits = facts[false_val.0 as usize];
                let is_boolean = |bits: KnownBits| bits.zero & !1 == !1;
                if true_val == false_val {
                    *inst = MInst::Mov { dst, src: true_val };
                } else if let Some(condition) = condition.truth() {
                    *inst = MInst::Mov {
                        dst,
                        src: if condition { true_val } else { false_val },
                    };
                } else if true_bits.value() == Some(0) && false_bits.value() == Some(1) {
                    *inst = MInst::CmpImm {
                        dst,
                        lhs: cond,
                        imm: 0,
                        kind: CmpKind::Eq,
                    };
                } else if true_bits.value() == Some(1) && false_bits.value() == Some(0) {
                    *inst = if is_boolean(condition) {
                        MInst::Mov { dst, src: cond }
                    } else {
                        MInst::CmpImm {
                            dst,
                            lhs: cond,
                            imm: 0,
                            kind: CmpKind::Ne,
                        }
                    };
                } else if false_bits.value() == Some(0)
                    && is_boolean(condition)
                    && is_boolean(true_bits)
                {
                    *inst = MInst::And32 {
                        dst,
                        lhs: cond,
                        rhs: true_val,
                    };
                } else if true_bits.value() == Some(1)
                    && is_boolean(condition)
                    && is_boolean(false_bits)
                {
                    *inst = MInst::Or32 {
                        dst,
                        lhs: cond,
                        rhs: false_val,
                    };
                } else if true_bits.value() == Some(0) && is_boolean(false_bits) {
                    let Some(inverted) = try_alloc_helper(
                        &mut func.vregs,
                        &mut func.spill_descs,
                        SpillDesc::transient(),
                    ) else {
                        continue;
                    };
                    if func.target_features.bmi1() && is_boolean(condition) {
                        before(MInst::BitNot {
                            dst: inverted,
                            src: cond,
                        });
                    } else {
                        before(MInst::CmpImm {
                            dst: inverted,
                            lhs: cond,
                            imm: 0,
                            kind: CmpKind::Eq,
                        });
                    }
                    *inst = MInst::And32 {
                        dst,
                        lhs: inverted,
                        rhs: false_val,
                    };
                }
            } else if let MInst::Shr { dst, lhs, rhs } = *inst
                && let Some(MInst::ShlImm {
                    src: shifted_src,
                    imm: k @ 1..=63,
                    ..
                }) = definitions.get(&lhs)
                && (!facts[shifted_src.0 as usize].zero) <= (u64::MAX >> *k)
                && let Some(MInst::AddImm {
                    src: base_shift,
                    imm: add_k,
                    ..
                }) = definitions.get(&rhs)
                && *add_k == i32::from(*k)
                && (!facts[base_shift.0 as usize].zero) < u64::from(64 - *k)
            {
                *inst = MInst::Shr {
                    dst,
                    lhs: *shifted_src,
                    rhs: *base_shift,
                };
            } else if let MInst::Shr { dst, lhs, rhs } = *inst
                && let Some(c) = facts[lhs.0 as usize].value()
                && let Some(MInst::AddImm {
                    src: base_shift,
                    imm: add_k @ 1..=63,
                    ..
                }) = definitions.get(&rhs)
                && c.trailing_zeros() >= *add_k as u32
                && (!facts[base_shift.0 as usize].zero) < u64::from(64 - *add_k as u8)
            {
                let shifted_c = c >> (*add_k as u32);
                let Some(imm_vreg) = try_alloc_helper(
                    &mut func.vregs,
                    &mut func.spill_descs,
                    SpillDesc::remat(shifted_c),
                ) else {
                    continue;
                };
                before(MInst::LoadImm {
                    dst: imm_vreg,
                    value: shifted_c,
                });
                *inst = MInst::Shr {
                    dst,
                    lhs: imm_vreg,
                    rhs: *base_shift,
                };
            } else if let MInst::And { dst, lhs, rhs } = *inst {
                let rhs_and_imm = match definitions.get(&rhs) {
                    Some(MInst::AndImm { src, imm, .. }) => Some((*src, *imm)),
                    Some(MInst::AndImm32 { src, imm, .. }) => Some((*src, u64::from(*imm))),
                    _ => None,
                };
                if let Some((inner, mask)) = rhs_and_imm
                    && (!facts[lhs.0 as usize].zero) & !mask == 0
                {
                    *inst = MInst::And {
                        dst,
                        lhs,
                        rhs: inner,
                    };
                } else if let Some((inner, mask)) = match definitions.get(&lhs) {
                    Some(MInst::AndImm { src, imm, .. }) => Some((*src, *imm)),
                    Some(MInst::AndImm32 { src, imm, .. }) => Some((*src, u64::from(*imm))),
                    _ => None,
                } && (!facts[rhs.0 as usize].zero) & !mask == 0
                {
                    *inst = MInst::And {
                        dst,
                        lhs: inner,
                        rhs,
                    };
                }
            } else if let MInst::And32 { dst, lhs, rhs } = *inst {
                let low32 = u64::from(u32::MAX);
                let rhs_and_imm = match definitions.get(&rhs) {
                    Some(MInst::AndImm { src, imm, .. }) => Some((*src, *imm & low32)),
                    Some(MInst::AndImm32 { src, imm, .. }) => Some((*src, u64::from(*imm))),
                    _ => None,
                };
                if let Some((inner, mask)) = rhs_and_imm
                    && ((!facts[lhs.0 as usize].zero) & low32) & !mask == 0
                {
                    *inst = MInst::And32 {
                        dst,
                        lhs,
                        rhs: inner,
                    };
                } else if let Some((inner, mask)) = match definitions.get(&lhs) {
                    Some(MInst::AndImm { src, imm, .. }) => Some((*src, *imm & low32)),
                    Some(MInst::AndImm32 { src, imm, .. }) => Some((*src, u64::from(*imm))),
                    _ => None,
                } && ((!facts[rhs.0 as usize].zero) & low32) & !mask == 0
                {
                    *inst = MInst::And32 {
                        dst,
                        lhs: inner,
                        rhs,
                    };
                }
            } else if let MInst::AndImm { dst, src, imm } = *inst {
                if imm == 1
                    && let Some(MInst::ShrImm {
                        src: inner,
                        imm: shift,
                        ..
                    }) = definitions.get(&src)
                    && *shift < 64
                    && let Some((b, smask)) = bit_scatter_source(*inner, &definitions, &facts)
                    && (smask >> *shift) & 1 == 1
                {
                    *inst = MInst::Mov { dst, src: b };
                } else if let Some(or_inst @ (MInst::Or { .. } | MInst::Or32 { .. })) =
                    definitions.get(&src)
                {
                    let (lhs, rhs, or_mask) = match *or_inst {
                        MInst::Or { lhs, rhs, .. } => (lhs, rhs, u64::MAX),
                        MInst::Or32 { lhs, rhs, .. } => (lhs, rhs, u64::from(u32::MAX)),
                        _ => unreachable!(),
                    };
                    let eff_mask = imm & or_mask;
                    let lhs_bits = (!facts[lhs.0 as usize].zero) & or_mask;
                    let rhs_bits = (!facts[rhs.0 as usize].zero) & or_mask;
                    if lhs_bits & eff_mask == 0 {
                        *inst = if (!facts[rhs.0 as usize].zero) & !eff_mask == 0 {
                            MInst::Mov { dst, src: rhs }
                        } else if eff_mask <= u64::from(u32::MAX) {
                            MInst::AndImm32 {
                                dst,
                                src: rhs,
                                imm: eff_mask as u32,
                            }
                        } else {
                            MInst::AndImm {
                                dst,
                                src: rhs,
                                imm: eff_mask,
                            }
                        };
                    } else if rhs_bits & eff_mask == 0 {
                        *inst = if (!facts[lhs.0 as usize].zero) & !eff_mask == 0 {
                            MInst::Mov { dst, src: lhs }
                        } else if eff_mask <= u64::from(u32::MAX) {
                            MInst::AndImm32 {
                                dst,
                                src: lhs,
                                imm: eff_mask as u32,
                            }
                        } else {
                            MInst::AndImm {
                                dst,
                                src: lhs,
                                imm: eff_mask,
                            }
                        };
                    }
                }
            } else if let MInst::AndImm32 { dst, src, imm } = *inst {
                let mask = u64::from(imm);
                if mask == 1
                    && let Some(MInst::ShrImm {
                        src: inner,
                        imm: shift,
                        ..
                    }) = definitions.get(&src)
                    && *shift < 64
                    && let Some((b, smask)) = bit_scatter_source(*inner, &definitions, &facts)
                    && (smask >> *shift) & 1 == 1
                {
                    *inst = MInst::Mov { dst, src: b };
                } else if let Some(or_inst @ (MInst::Or { .. } | MInst::Or32 { .. })) =
                    definitions.get(&src)
                {
                    let (lhs, rhs, or_mask) = match *or_inst {
                        MInst::Or { lhs, rhs, .. } => (lhs, rhs, u64::MAX),
                        MInst::Or32 { lhs, rhs, .. } => (lhs, rhs, u64::from(u32::MAX)),
                        _ => unreachable!(),
                    };
                    let eff_mask = mask & or_mask;
                    let lhs_bits = (!facts[lhs.0 as usize].zero) & or_mask;
                    let rhs_bits = (!facts[rhs.0 as usize].zero) & or_mask;
                    if lhs_bits & eff_mask == 0 {
                        *inst = if (!facts[rhs.0 as usize].zero) & !eff_mask == 0 {
                            MInst::Mov { dst, src: rhs }
                        } else {
                            MInst::AndImm32 {
                                dst,
                                src: rhs,
                                imm: eff_mask as u32,
                            }
                        };
                    } else if rhs_bits & eff_mask == 0 {
                        *inst = if (!facts[lhs.0 as usize].zero) & !eff_mask == 0 {
                            MInst::Mov { dst, src: lhs }
                        } else {
                            MInst::AndImm32 {
                                dst,
                                src: lhs,
                                imm: eff_mask as u32,
                            }
                        };
                    }
                }
            } else if let MInst::ShrImm {
                dst,
                src,
                imm: shift @ 1..=63,
            } = *inst
            {
                match definitions.get(&src) {
                    Some(MInst::ShrImm {
                        src: inner,
                        imm: k1,
                        ..
                    }) => {
                        let total = u16::from(*k1) + u16::from(shift);
                        *inst = if total < 64 {
                            MInst::ShrImm {
                                dst,
                                src: *inner,
                                imm: total as u8,
                            }
                        } else {
                            MInst::LoadImm { dst, value: 0 }
                        };
                    }
                    Some(MInst::AndImm { src: inner, .. } | MInst::AndImm32 { src: inner, .. }) => {
                        let mask = match definitions.get(&src) {
                            Some(MInst::AndImm { imm, .. }) => *imm,
                            Some(MInst::AndImm32 { imm, .. }) => u64::from(*imm),
                            _ => unreachable!(),
                        };
                        if let Some((b, smask)) = bit_scatter_source(src, &definitions, &facts)
                            && (smask >> shift) == 1
                        {
                            *inst = MInst::Mov { dst, src: b };
                        } else if let Some(MInst::ShrImm {
                            src: root, imm: k1, ..
                        }) = definitions.get(inner)
                            && let total = u16::from(*k1) + u16::from(shift)
                            && total < 64
                        {
                            let shifted_mask = mask >> shift;
                            if ((!facts[root.0 as usize].zero) >> total) & !shifted_mask == 0 {
                                *inst = MInst::ShrImm {
                                    dst,
                                    src: *root,
                                    imm: total as u8,
                                };
                            } else if uses[src.0 as usize] == 1
                                && shifted_mask <= u64::from(u32::MAX)
                            {
                                let Some(shifted) = try_alloc_helper(
                                    &mut func.vregs,
                                    &mut func.spill_descs,
                                    SpillDesc::transient(),
                                ) else {
                                    continue;
                                };
                                before(MInst::ShrImm {
                                    dst: shifted,
                                    src: *root,
                                    imm: total as u8,
                                });
                                *inst = MInst::AndImm32 {
                                    dst,
                                    src: shifted,
                                    imm: shifted_mask as u32,
                                };
                            }
                        }
                    }
                    Some(MInst::ShlImm { src, imm, .. })
                        if *imm < 64 && !facts[src.0 as usize].zero <= (u64::MAX >> imm) =>
                    {
                        *inst = if *imm >= shift {
                            MInst::ShlImm {
                                dst,
                                src: *src,
                                imm: *imm - shift,
                            }
                        } else {
                            MInst::ShrImm {
                                dst,
                                src: *src,
                                imm: shift - *imm,
                            }
                        };
                    }
                    Some(MInst::AddImm { src, imm, .. })
                        if *imm >= 0
                            && facts[src.0 as usize].zero.trailing_ones() >= u32::from(shift)
                            && (!facts[src.0 as usize].zero)
                                .checked_add(*imm as u64)
                                .is_some() =>
                    {
                        let Some(shifted) = try_alloc_helper(
                            &mut func.vregs,
                            &mut func.spill_descs,
                            SpillDesc::transient(),
                        ) else {
                            continue;
                        };
                        before(MInst::ShrImm {
                            dst: shifted,
                            src: *src,
                            imm: shift,
                        });
                        *inst = MInst::AddImm {
                            dst,
                            src: shifted,
                            imm: ((*imm as u64) >> shift) as i32,
                        };
                    }
                    Some(MInst::MulImm { src, imm, .. })
                        if *imm > 0
                            && (*imm as u64).trailing_zeros() >= u32::from(shift)
                            && (!facts[src.0 as usize].zero)
                                .checked_mul(*imm as u64)
                                .is_some() =>
                    {
                        *inst = MInst::MulImm {
                            dst,
                            src: *src,
                            imm: ((*imm as u64) >> shift) as i32,
                        };
                    }
                    Some(MInst::Mul { lhs, rhs, .. }) => {
                        for (source, factor) in [(*lhs, *rhs), (*rhs, *lhs)] {
                            if let Some(factor) = facts[factor.0 as usize].value()
                                && factor.trailing_zeros() >= u32::from(shift)
                                && (!facts[source.0 as usize].zero)
                                    .checked_mul(factor)
                                    .is_some()
                            {
                                let Some(scale) = try_alloc_helper(
                                    &mut func.vregs,
                                    &mut func.spill_descs,
                                    SpillDesc::remat(factor >> shift),
                                ) else {
                                    break;
                                };
                                before(MInst::LoadImm {
                                    dst: scale,
                                    value: factor >> shift,
                                });
                                *inst = MInst::Mul {
                                    dst,
                                    lhs: source,
                                    rhs: scale,
                                };
                                break;
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
        insert_helpers(&mut block.insts, &mut additions);
    }
}

// Most rewrites are one-for-one. Grow only for helpers, then open
// their gaps back to front so each old instruction moves at most once.
fn insert_helpers(insts: &mut Vec<MInst>, additions: &mut Vec<(usize, MInst)>) {
    if additions.is_empty() {
        return;
    }
    let mut end = insts.len();
    insts.reserve_exact(additions.len());
    insts.resize_with(end + additions.len(), || MInst::Return);
    while let Some((at, extra)) = additions.pop() {
        let gap = additions.len() + 1;
        for i in (at..end).rev() {
            insts.swap(i, i + gap);
        }
        insts[at + gap - 1] = extra;
        end = at;
    }
}

/// Propagate the bits observed by stores and predicates backwards through SSA.
/// Packed struct reconstruction often computes a whole word only to extract
/// one field. Preserve every demanded bit, but allow dead fields to disappear
/// before they acquire registers and spill homes.
fn demand_masks(func: &MFunction, facts: &[KnownBits]) -> Vec<u64> {
    let mut definitions = vec![None; facts.len()];
    let mut demanded = vec![0u64; facts.len()];
    let mut work = VecDeque::new();
    let add = |value: VReg, mask: u64, demanded: &mut [u64], work: &mut VecDeque<VReg>| {
        let old = demanded[value.0 as usize];
        if mask & !old != 0 {
            demanded[value.0 as usize] |= mask;
            work.push_back(value);
        }
    };
    for (block, body) in func.blocks.iter().enumerate() {
        for (phi, row) in body.phis.iter().enumerate() {
            definitions[row.dst.0 as usize] = Some(ValueDefinition::Phi { block, phi });
        }
        for (instruction, inst) in body.insts.iter().enumerate() {
            if let Some(dst) = removable_definition(inst) {
                definitions[dst.0 as usize] =
                    Some(ValueDefinition::Instruction { block, instruction });
            } else {
                for source in inst.uses() {
                    let mask = match inst {
                        MInst::Store { src, size, .. } if source == *src => {
                            machine_width_mask(*size)
                        }
                        _ => u64::MAX,
                    };
                    add(source, mask, &mut demanded, &mut work);
                }
            }
        }
    }
    while let Some(value) = work.pop_front() {
        let mask = demanded[value.0 as usize];
        let mut use_bits = |source, bits| add(source, bits, &mut demanded, &mut work);
        let Some(definition) = definitions[value.0 as usize] else {
            continue;
        };
        let inst = match definition {
            ValueDefinition::Phi { block, phi } => {
                for &(_, source) in &func.blocks[block].phis[phi].sources {
                    use_bits(source, mask);
                }
                continue;
            }
            ValueDefinition::Instruction { block, instruction } => {
                &func.blocks[block].insts[instruction]
            }
        };
        match *inst {
            MInst::Mov { src, .. } | MInst::BitNot { src, .. } => use_bits(src, mask),
            MInst::OrImm { src, imm, .. } => use_bits(src, mask & !imm),
            MInst::XorImm { src, .. } => use_bits(src, mask),
            MInst::XorImm32 { src, .. } => use_bits(src, mask & u64::from(u32::MAX)),
            MInst::Mov32 { src, .. } => use_bits(src, mask & u64::from(u32::MAX)),
            MInst::AndImm { src, imm, .. } => use_bits(src, mask & imm),
            MInst::AndImm32 { src, imm, .. } => use_bits(src, mask & u64::from(imm)),
            MInst::ShlImm { src, imm, .. } => {
                use_bits(src, mask.checked_shr(u32::from(imm)).unwrap_or(0))
            }
            MInst::ShrImm { src, imm, .. } => {
                use_bits(src, mask.checked_shl(u32::from(imm)).unwrap_or(0))
            }
            MInst::And { lhs, rhs, .. }
            | MInst::And32 { lhs, rhs, .. }
            | MInst::Or { lhs, rhs, .. }
            | MInst::Or32 { lhs, rhs, .. }
            | MInst::Xor { lhs, rhs, .. }
            | MInst::Xor32 { lhs, rhs, .. } => {
                let mask = if matches!(
                    inst,
                    MInst::And32 { .. } | MInst::Or32 { .. } | MInst::Xor32 { .. }
                ) {
                    mask & u64::from(u32::MAX)
                } else {
                    mask
                };
                let (left, right) = match inst {
                    MInst::And { .. } | MInst::And32 { .. } => {
                        (facts[lhs.0 as usize].zero, facts[rhs.0 as usize].zero)
                    }
                    MInst::Or { .. } | MInst::Or32 { .. } => {
                        (facts[lhs.0 as usize].one, facts[rhs.0 as usize].one)
                    }
                    _ => (0, 0),
                };
                // A controlling zero (AND) or one (OR) makes the opposite
                // input irrelevant. If both sides control a bit, retain the
                // right side: dropping both would let later rewrites change
                // the originally constant output bit.
                use_bits(lhs, mask & !right);
                use_bits(rhs, mask & (!left | right));
            }
            MInst::MulImm { src, .. } | MInst::MulImm32 { src, .. } => {
                let mask = if matches!(inst, MInst::MulImm32 { .. }) {
                    mask & u64::from(u32::MAX)
                } else {
                    mask
                };
                use_bits(src, u64::MAX.checked_shr(mask.leading_zeros()).unwrap_or(0));
            }
            MInst::Add { lhs, rhs, .. }
            | MInst::Sub { lhs, rhs, .. }
            | MInst::Mul { lhs, rhs, .. }
            | MInst::Add32 { lhs, rhs, .. }
            | MInst::Sub32 { lhs, rhs, .. }
            | MInst::Mul32 { lhs, rhs, .. } => {
                let mask = if matches!(
                    inst,
                    MInst::Add32 { .. } | MInst::Sub32 { .. } | MInst::Mul32 { .. }
                ) {
                    mask & u64::from(u32::MAX)
                } else {
                    mask
                };
                // Every lower bit can contribute a carry, borrow, or product
                // term to the highest observed result bit.
                let inputs = u64::MAX.checked_shr(mask.leading_zeros()).unwrap_or(0);
                use_bits(lhs, inputs);
                use_bits(rhs, inputs);
            }
            MInst::Select {
                cond,
                true_val,
                false_val,
                ..
            } => {
                use_bits(cond, u64::MAX);
                use_bits(true_val, mask);
                use_bits(false_val, mask);
            }
            MInst::CmpSelect {
                lhs,
                rhs,
                true_val,
                false_val,
                ..
            } => {
                use_bits(lhs, u64::MAX);
                use_bits(rhs, u64::MAX);
                use_bits(true_val, mask);
                use_bits(false_val, mask);
            }
            MInst::CmpImmSelect {
                lhs,
                true_val,
                false_val,
                ..
            } => {
                use_bits(lhs, u64::MAX);
                use_bits(true_val, mask);
                use_bits(false_val, mask);
            }
            MInst::GuardedCmpSelect {
                guard,
                lhs,
                rhs,
                true_val,
                false_val,
                ..
            } => {
                use_bits(guard, u64::MAX);
                use_bits(lhs, u64::MAX);
                use_bits(rhs, u64::MAX);
                use_bits(true_val, mask);
                use_bits(false_val, mask);
            }
            _ => {
                for source in inst.uses() {
                    use_bits(source, u64::MAX);
                }
            }
        }
    }
    demanded
}

/// Read a bounded packed bitmap as one word, rather than computing a byte
/// address and a second shift count for every tested bit. Only the observed
/// low bit is equivalent; no wider consumer may see the new high bits.
pub(super) fn fold_packed_bit_loads(func: &mut MFunction) {
    let facts = analyze(func);
    let demanded = demand_masks(func, &facts);
    let mut definitions = vec![None; facts.len()];
    let mut uses = vec![0usize; facts.len()];
    for block in &func.blocks {
        for phi in &block.phis {
            for &(_, source) in &phi.sources {
                uses[source.0 as usize] += 1;
            }
        }
        for inst in &block.insts {
            if let Some(dst) = inst.def() {
                definitions[dst.0 as usize] = Some(inst);
            }
            for source in inst.uses() {
                uses[source.0 as usize] += 1;
            }
        }
    }
    let mut replacements = HashMap::default();
    for block in &func.blocks {
        for inst in &block.insts {
            let MInst::Shr { dst, lhs, rhs } = *inst else {
                continue;
            };
            if demanded[dst.0 as usize] != 1 || uses[lhs.0 as usize] != 1 {
                continue;
            }
            let Some(&MInst::LoadIndexed {
                base,
                offset,
                index,
                scale: 1,
                size: OpSize::S8,
                alias_range: Some(envelope),
                ..
            }) = definitions[lhs.0 as usize]
            else {
                continue;
            };
            let Some(&MInst::ShrImm {
                src: bit, imm: 3, ..
            }) = definitions[index.0 as usize]
            else {
                continue;
            };
            if !matches!(definitions[rhs.0 as usize], Some(MInst::AndImm { src, imm: 7, .. } | MInst::AndImm32 { src, imm: 7, .. }) if *src == bit)
            {
                continue;
            }
            let maximum = !facts[bit.0 as usize].zero;
            let size = match maximum {
                8..=15 => OpSize::S16,
                16..=31 => OpSize::S32,
                32..=63 => OpSize::S64,
                _ => continue,
            };
            if offset != envelope.offset() || size.bytes() as usize > envelope.byte_len() {
                continue;
            }
            replacements.insert(
                lhs,
                MInst::Load {
                    dst: lhs,
                    base,
                    offset,
                    size,
                },
            );
            replacements.insert(dst, MInst::Shr { dst, lhs, rhs: bit });
        }
    }
    for block in &mut func.blocks {
        for inst in &mut block.insts {
            if let Some(replacement) = inst.def().and_then(|dst| replacements.remove(&dst)) {
                if let MInst::Load { dst, .. } = replacement {
                    func.spill_descs[dst.0 as usize] = SpillDesc::transient();
                }
                *inst = replacement;
            }
        }
    }
}

pub(super) fn fold_demanded(func: &mut MFunction) {
    let facts = analyze(func);
    let demanded = demand_masks(func, &facts);
    for block in &mut func.blocks {
        for inst in &mut block.insts {
            let Some(dst) = removable_definition(inst) else {
                continue;
            };
            let mask = demanded[dst.0 as usize];
            let fact = facts[dst.0 as usize];
            if mask != 0 && mask & !(fact.zero | fact.one) == 0 {
                *inst = MInst::LoadImm {
                    dst,
                    value: fact.one & mask,
                };
                continue;
            }
            let copy = match *inst {
                MInst::AndImm { src, imm, .. } if mask & !imm == 0 => Some(src),
                MInst::AndImm32 { src, imm, .. } if mask & !u64::from(imm) == 0 => Some(src),
                MInst::Mov32 { src, .. } if mask & !u64::from(u32::MAX) == 0 => Some(src),
                MInst::OrImm { src, imm, .. } if mask & imm == 0 => Some(src),
                MInst::XorImm { src, imm, .. } if mask & imm == 0 => Some(src),
                MInst::XorImm32 { src, imm, .. }
                    if mask & !u64::from(u32::MAX) == 0 && mask & u64::from(imm) == 0 =>
                {
                    Some(src)
                }
                MInst::Or { lhs, rhs, .. }
                | MInst::Xor { lhs, rhs, .. }
                | MInst::Or32 { lhs, rhs, .. }
                | MInst::Xor32 { lhs, rhs, .. } => {
                    let word_mask = if matches!(inst, MInst::Or32 { .. } | MInst::Xor32 { .. }) {
                        u64::from(u32::MAX)
                    } else {
                        u64::MAX
                    };
                    if mask & !word_mask != 0 {
                        None
                    } else if mask & !facts[lhs.0 as usize].zero == 0 {
                        Some(rhs)
                    } else if mask & !facts[rhs.0 as usize].zero == 0 {
                        Some(lhs)
                    } else {
                        None
                    }
                }
                MInst::And { lhs, rhs, .. } | MInst::And32 { lhs, rhs, .. } => {
                    if matches!(inst, MInst::And32 { .. }) && mask & !u64::from(u32::MAX) != 0 {
                        None
                    } else if mask & !facts[lhs.0 as usize].one == 0 {
                        Some(rhs)
                    } else if mask & !facts[rhs.0 as usize].one == 0 {
                        Some(lhs)
                    } else {
                        None
                    }
                }
                _ => None,
            };
            if let Some(src) = copy {
                *inst = MInst::Mov { dst, src };
            } else if mask & !u64::from(u32::MAX) == 0
                || fact.zero & !u64::from(u32::MAX) == !u64::from(u32::MAX)
            {
                *inst = match *inst {
                    MInst::And { dst, lhs, rhs } => MInst::And32 { dst, lhs, rhs },
                    MInst::Or { dst, lhs, rhs } => MInst::Or32 { dst, lhs, rhs },
                    MInst::Xor { dst, lhs, rhs } => MInst::Xor32 { dst, lhs, rhs },
                    MInst::Add { dst, lhs, rhs } => MInst::Add32 { dst, lhs, rhs },
                    MInst::Sub { dst, lhs, rhs } => MInst::Sub32 { dst, lhs, rhs },
                    MInst::Mul { dst, lhs, rhs } => MInst::Mul32 { dst, lhs, rhs },
                    MInst::MulImm { dst, src, imm } => MInst::MulImm32 { dst, src, imm },
                    MInst::AndImm { dst, src, imm } => MInst::AndImm32 {
                        dst,
                        src,
                        imm: imm as u32,
                    },
                    _ => continue,
                };
            }
        }
    }
}

#[cfg(test)]
mod tests;
