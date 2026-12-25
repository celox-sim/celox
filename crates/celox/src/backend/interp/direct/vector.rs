//! Fold a concatenation of scalar operations into a packed operation.
//! A repeated single bit extends its data and mask independently. Each
//! operator below is lane-local, including logical operators only when
//! both inputs are already single bits. Calls and dynamic selections
//! cannot move across a lane boundary.

use super::*;

pub(super) fn combine(stmt: &mut Stmt, signals: &[SignalSlot]) {
    if let Stmt::Assign(dest, e) = stmt
        && let Op::Concat(parts) = &e.op
        && (4..=64).contains(&parts.len())
        && parts.len() == e.width
        && signals[*dest].width == e.width
        && let Some(packed) = vector(&parts.iter().collect::<Vec<_>>(), signals, 0)
    {
        *e = packed;
    }
}

fn vector(bits: &[&Expr], signals: &[SignalSlot], depth: usize) -> Option<Expr> {
    let w = bits.len();
    if depth > 24 || bits.iter().any(|e| e.width != 1) {
        return None;
    }
    let wrap = |op| {
        Some(Expr {
            width: w,
            signed: false,
            op,
        })
    };
    let repeat = |e: &Expr| {
        Some(Expr {
            width: w,
            signed: true,
            op: Op::Unary(UnaryOp::Ident, Box::new(e.clone())),
        })
    };
    let first = bits.first()?;
    match &first.op {
        Op::Read(id) if signals[*id].width == 1 => {
            if bits.iter().all(|e| matches!(e.op,Op::Read(i) if i==*id)) {
                repeat(first)
            } else {
                None
            }
        }
        Op::Const(..) => {
            let (mut data, mut mask) = (0u64, 0u64);
            for e in bits {
                let Op::Const(v, m) = &e.op else {
                    return None;
                };
                data = (data << 1) | u64::from(v.bit(0));
                mask = (mask << 1) | u64::from(m.bit(0));
            }
            wrap(Op::Const(data.into(), mask.into()))
        }
        Op::Select(src, hi) => {
            let Op::Read(id) = src.op else {
                return None;
            };
            if signals[id].width != src.width || *hi >= src.width {
                return None;
            }
            let mut same = true;
            let mut adjacent = true;
            for (index, e) in bits.iter().enumerate() {
                let Op::Select(s, n) = &e.op else {
                    return None;
                };
                if s.width != src.width || !matches!(s.op,Op::Read(i) if i==id) {
                    return None;
                }
                same &= n == hi;
                adjacent &= hi.checked_sub(index) == Some(*n);
            }
            if same {
                return repeat(first);
            }
            if !adjacent {
                return None;
            }
            if w == src.width {
                return wrap(Op::Read(id));
            }
            wrap(Op::Select(src.clone(), hi + 1 - w))
        }
        Op::Unary(u @ (UnaryOp::LogicNot | UnaryOp::BitNot | UnaryOp::Ident), _) => {
            let mut group = Vec::with_capacity(w);
            for b in bits {
                let Op::Unary(x, a) = &b.op else {
                    return None;
                };
                if x != u {
                    return None;
                }
                group.push(&**a);
            }
            let a = vector(&group, signals, depth + 1)?;
            if *u == UnaryOp::Ident {
                Some(a)
            } else {
                wrap(Op::Unary(UnaryOp::BitNot, Box::new(a)))
            }
        }
        Op::Binary(op, _, _) => {
            let wide = match op {
                BinaryOp::LogicAnd | BinaryOp::And => BinaryOp::And,
                BinaryOp::LogicOr | BinaryOp::Or => BinaryOp::Or,
                BinaryOp::Xor => BinaryOp::Xor,
                _ => return None,
            };
            let mut left = Vec::with_capacity(w);
            let mut right = Vec::with_capacity(w);
            for b in bits {
                let Op::Binary(x, a, c) = &b.op else {
                    return None;
                };
                if x != op {
                    return None;
                }
                left.push(&**a);
                right.push(&**c);
            }
            wrap(Op::Binary(
                wide,
                Box::new(vector(&left, signals, depth + 1)?),
                Box::new(vector(&right, signals, depth + 1)?),
            ))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn require_contiguous_in_range_lanes_or_a_broadcast() {
        let bit = |offset| Expr {
            width: 1,
            signed: false,
            op: Op::Select(
                Box::new(Expr {
                    width: 8,
                    signed: false,
                    op: Op::Read(0),
                }),
                offset,
            ),
        };
        let signal = |width| SignalSlot {
            offset: 0,
            width,
            is_4state: true,
            array_layout: None,
        };
        let combine_bits = |indices: [usize; 4], dest_width| {
            let mut s = Stmt::Assign(
                1,
                Expr {
                    width: 4,
                    signed: false,
                    op: Op::Concat(indices.map(bit).into()),
                },
            );
            combine(&mut s, &[signal(8), signal(dest_width)]);
            let Stmt::Assign(_, e) = s else {
                unreachable!()
            };
            e.op
        };
        assert!(matches!(combine_bits([6, 5, 4, 3], 4), Op::Select(_, 3)));
        assert!(matches!(
            combine_bits([5; 4], 4),
            Op::Unary(UnaryOp::Ident, _)
        ));
        for indices in [[3, 2, 2, 0], [2, 3, 4, 5], [8, 7, 6, 5], [8; 4]] {
            assert!(matches!(combine_bits(indices, 4), Op::Concat(_)));
        }
        assert!(matches!(combine_bits([5; 4], 6), Op::Concat(_)));
    }
}
