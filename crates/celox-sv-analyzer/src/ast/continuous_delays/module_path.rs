//! Module path transitions, IEEE 1800-2023 Tables 30-2 and 30-3.
use super::*;

/// Rows select the old sample, columns the new, both in 0, 1, Z, X order.
/// Diagonal entries are never scheduled and repeat a neighboring delay.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(in crate::ast) struct PathDelay([[u64; 4]; 4]);

impl PathDelay {
    pub(in crate::ast) fn new(values: &[u64]) -> Converted<Self> {
        let [t01, t10, t0z, tz1, t1z, tz0] = match *values {
            [t] => return Ok(Self([[t; 4]; 4])),
            [rise, fall] => [rise, fall, rise, rise, fall, fall],
            [rise, fall, off] => [rise, fall, off, rise, off, fall],
            [a, b, c, d, e, f, ..] if matches!(values.len(), 6 | 12) => [a, b, c, d, e, f],
            _ => {
                return Err(AnalyzerError::Parse(
                    "invalid module path delay count".into(),
                ));
            }
        };
        let [t0x, tx1, t1x, tx0, txz, tzx] = if let Some(&[a, b, c, d, e, f]) = values.get(6..) {
            [a, b, c, d, e, f]
        } else {
            [
                t01.min(t0z),
                t01.max(tz1),
                t10.min(t1z),
                t10.max(tz0),
                t0z.max(t1z),
                tz1.min(tz0),
            ]
        };
        Ok(Self([
            [t01, t01, t0z, t0x],
            [t10, t10, t1z, t1x],
            [tz0, tz1, tz0, tzx],
            [tx0, tx1, txz, tx0],
        ]))
    }

    pub(super) fn uniform(&self) -> Option<u64> {
        let first = self.0[0][0];
        self.0
            .iter()
            .flatten()
            .all(|d| *d == first)
            .then_some(first)
    }

    pub(super) fn amount(&self, previous: &str, sample: &str) -> Expr {
        let select = |name: &str, [zero, one, z, x]: [Expr; 4]| {
            [("z", z), ("1", one), ("0", zero)]
                .into_iter()
                .fold(x, |rest, (state, value)| {
                    if value == rest {
                        return rest;
                    }
                    Expr::Mux {
                        condition: Box::new(Expr::Binary {
                            left: Box::new(Expr::Ident(name.into())),
                            op: BinaryOp::EqCase,
                            right: Box::new(Expr::Literal(format!("1'b{state}"))),
                        }),
                        then_expr: Box::new(value),
                        else_expr: Box::new(rest),
                    }
                })
        };
        select(
            previous,
            self.0.map(|row| {
                select(
                    sample,
                    row.map(|ticks| Expr::Literal(format!("64'd{ticks}"))),
                )
            }),
        )
    }
}
