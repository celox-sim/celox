//! Constant and exhaustive exact matches in combinational procedures.
use super::*;

// Concatenations have no ConstExpr representation. Use the bound bit
// offsets and widths so that selections preserve both planes.
fn packed_literal(value: &Expr) -> Option<(BigUint, BigUint)> {
    match &value.op {
        Op::Const(bits, mask) => Some((bits.clone(), mask.clone())),
        Op::Concat(parts) => {
            let mut bits = BigUint::default();
            let mut mask = BigUint::default();
            for part in parts {
                let (b, m) = packed_literal(part)?;
                bits = (bits << part.width) | b;
                mask = (mask << part.width) | m;
            }
            Some((bits, mask))
        }
        Op::Select(base, low) => {
            let (bits, mask) = packed_literal(base)?;
            let width = (BigUint::from(1u8) << value.width) - 1u8;
            Some(((bits >> *low) & &width, (mask >> *low) & width))
        }
        _ => None,
    }
}

impl Context<'_> {
    // All labels contribute to the comparison type before constant folding.
    pub(super) fn fold_case_operand(
        &mut self,
        expr: &SourceExpr,
        width: usize,
        signed: bool,
    ) -> Option<Expr> {
        if !matches!(expr, SourceExpr::Literal(_))
            && !expr.reads_any(&|_| true)
            && !procedural::expr_calls(expr, &mut |_| true)
            && let Some(value) = expr
                .to_const()
                .and_then(|c| sv::typecheck::eval_integral_in_context(&c, width, signed))
        {
            return Some(Expr {
                width,
                signed,
                op: Op::Const(value.value, value.mask),
            });
        }
        let mut value = self.sized(expr, width, signed)?;
        if matches!(value.op, Op::Concat(_) | Op::Select(..))
            && let Some((bits, mask)) = packed_literal(&value)
        {
            value.op = Op::Const(bits, mask);
        }
        Some(value)
    }
}

// The possible levels of each selector bit, in little-endian order.
// Repeated occurrences of one variable are treated independently. This
// can overestimate the number of labels needed, but cannot hide a latch.
#[derive(Clone, Copy)]
enum Bit {
    Fixed(bool, bool),
    Two,
    Four,
}

impl Context<'_> {
    fn selector_bits(&self, value: &Expr, previous: Option<&Stmt>) -> Option<Vec<Bit>> {
        if value.width > 64 {
            return None;
        }
        let width = value.width;
        match &value.op {
            Op::Const(bits, mask) => Some(
                (0..width as u64)
                    .map(|i| Bit::Fixed(bits.bit(i), mask.bit(i)))
                    .collect(),
            ),
            Op::Read(i) => {
                let var = self.variables.get(&SourceVarId(*i as u32))?;
                if !var.is_4state {
                    return Some(vec![Bit::Two; width]);
                }
                // A preceding whole blocking assignment can supply fixed
                // bits. Do not follow the same assignment through itself.
                if let Some(Stmt::Assign(slot, rhs)) = previous
                    && i == slot
                    && rhs.width == width
                {
                    return self.selector_bits(rhs, None);
                }
                Some(vec![Bit::Four; width])
            }
            Op::Unary(UnaryOp::PopCount | UnaryOp::ToTwoState, _) => Some(vec![Bit::Two; width]),
            Op::Binary(BinaryOp::Eq | BinaryOp::Ne, a, b)
                if [a, b].into_iter().all(|v| {
                    self.selector_bits(v, previous).is_some_and(|bits| {
                        bits.iter()
                            .all(|bit| matches!(bit, Bit::Two | Bit::Fixed(_, false)))
                    })
                }) =>
            {
                Some(vec![Bit::Two; width])
            }
            Op::Concat(parts) => {
                let mut bits = Vec::with_capacity(width);
                for part in parts.iter().rev() {
                    bits.extend(self.selector_bits(part, previous)?);
                }
                Some(bits)
            }
            Op::Select(base, offset) => Some(
                self.selector_bits(base, previous)?
                    .get(*offset..offset.checked_add(width)?)?
                    .to_vec(),
            ),
            Op::Unary(UnaryOp::Ident, inner) => {
                let mut bits = self.selector_bits(inner, previous)?;
                let high = if value.signed {
                    *bits.last()?
                } else {
                    Bit::Fixed(false, false)
                };
                bits.resize(width, high);
                Some(bits)
            }
            _ => None,
        }
    }

    pub(in crate::lowering) fn guaranteed_match(
        &self,
        conditions: &[Expr],
        captured: Option<&Expr>,
        previous: Option<&Stmt>,
    ) -> Option<usize> {
        let Op::Binary(BinaryOp::EqCase, selector, _) = &conditions.first()?.op else {
            return None;
        };
        // A timed case captures its selector before testing labels. The
        // source expression still describes its possible levels.
        let selector = captured.unwrap_or(selector);
        if let Op::Const(value, mask) = &selector.op {
            return conditions.iter().position(|condition| {
                matches!(&condition.op, Op::Binary(BinaryOp::EqCase, _, right)
                    if matches!(&right.op, Op::Const(v,m) if v == value && m == mask))
            });
        }
        let domain = self.selector_bits(selector, previous)?;
        let count = domain.iter().try_fold(1usize, |count, bit| {
            count.checked_mul(match bit {
                Bit::Fixed(..) => 1,
                Bit::Two => 2,
                Bit::Four => 4,
            })
        })?;
        if count > conditions.len() {
            return None;
        }
        let mut labels = HashSet::default();
        for (index, condition) in conditions.iter().enumerate() {
            // A label call could change a signal before the next read.
            let Op::Binary(BinaryOp::EqCase, _, right) = &condition.op else {
                return None;
            };
            let Op::Const(bits, mask) = &right.op else {
                return None;
            };
            if domain.iter().enumerate().all(|(i, bit)| match *bit {
                Bit::Fixed(v, m) => bits.bit(i as u64) == v && mask.bit(i as u64) == m,
                Bit::Two => !mask.bit(i as u64),
                Bit::Four => true,
            }) {
                labels.insert((bits, mask));
                if labels.len() == count {
                    return Some(index);
                }
            }
        }
        None
    }

    // Adjacent single-arm tests of a two-state bit and its complement
    // form one branch. A procedure cannot write its input ports.
    pub(super) fn append_branch(&self, body: &mut Vec<Stmt>, mut stmt: Stmt, driver: Driver) {
        if driver == Driver::Comb
            && let Some(Stmt::If(first, _, no)) = body.last_mut()
            && no.is_empty()
            && let Stmt::If(second, alternative, other) = &mut stmt
            && other.is_empty()
            && let Some((slot, negated)) = guard(first)
            && guard(second) == Some((slot, !negated))
            && self
                .variables
                .get(&SourceVarId(slot as u32))
                .is_some_and(|var| var.kind == VariableKind::Input && !var.is_4state)
        {
            *no = std::mem::take(alternative);
            return;
        }
        body.push(stmt);
    }
}

fn guard(expr: &Expr) -> Option<(usize, bool)> {
    if expr.width != 1 {
        return None;
    }
    match &expr.op {
        Op::Read(i) => Some((*i, false)),
        Op::Unary(UnaryOp::BitNot | UnaryOp::LogicNot, value) if value.width == 1 => {
            let Op::Read(i) = value.op else { return None };
            Some((i, true))
        }
        _ => None,
    }
}
