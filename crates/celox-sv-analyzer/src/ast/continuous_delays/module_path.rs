//! Module path transitions, IEEE 1800-2023 Tables 30-2 and 30-3.
use super::*;

/// Rows select the old sample, columns the new, both in 0, 1, Z, X order.
/// Diagonal entries are never scheduled and repeat a neighboring delay.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(in crate::ast) struct PathDelay([[u64; 4]; 4]);

impl PathDelay {
    /// Simultaneously active paths compete separately for every transition.
    /// Compute the X transitions before comparing the tables (30.5.3).
    pub(in crate::ast) fn minimize(&mut self, other: &Self) {
        for (entry, candidate) in self.0.iter_mut().flatten().zip(other.0.iter().flatten()) {
            *entry = (*entry).min(*candidate);
        }
    }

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
}

/// Active delays compete for each transition. The ifnone delay applies only
/// if every condition is false, even if it would be the shorter delay.
#[derive(Default)]
pub(in crate::ast) struct PathChoices {
    pub(in crate::ast) unconditional: Option<PathDelay>,
    pub(in crate::ast) ifnone: Option<PathDelay>,
    pub(in crate::ast) conditions: Vec<(Expr, PathDelay)>,
}

impl PathChoices {
    pub(super) fn uniform(&self) -> Option<u64> {
        if !self.conditions.is_empty() {
            return None;
        }
        let table = &self.unconditional.as_ref().or(self.ifnone.as_ref())?.0;
        let first = table[0][0];
        table.iter().flatten().all(|d| *d == first).then_some(first)
    }

    fn transition(&self, old: usize, new: usize) -> Expr {
        let ticks = |n| Expr::Literal(format!("64'd{n}"));
        let unconditional = self.unconditional.as_ref().map(|d| d.0[old][new]);
        let fallback = unconditional.or_else(|| self.ifnone.as_ref().map(|d| d.0[old][new]));
        let mut choices = self
            .conditions
            .iter()
            .map(|(guard, d)| (d.0[old][new], guard))
            .filter(|(n, _)| unconditional.is_none_or(|base| *n < base))
            .collect::<Vec<_>>();
        choices.sort_unstable_by_key(|(n, _)| std::cmp::Reverse(*n));
        choices
            .into_iter()
            .fold(ticks(fallback.unwrap_or(0)), |rest, (n, guard)| Expr::Mux {
                condition: Box::new(guard.clone()),
                then_expr: Box::new(ticks(n)),
                else_expr: Box::new(rest),
            })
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
            std::array::from_fn(|old| {
                select(sample, std::array::from_fn(|new| self.transition(old, new)))
            }),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn simultaneous_paths_select_each_transition_after_expanding_delays() {
        let mut delay = PathDelay::new(&[2, 8, 7, 9, 3, 1]).unwrap();
        delay.minimize(&PathDelay::new(&[6, 4, 2, 1, 5, 7]).unwrap());
        assert_eq!(delay.0[0][1], 2);
        assert_eq!(delay.0[1][0], 4);
        assert_eq!(delay.0[3][1], 6); // min(max(2,9), max(6,1))
        assert_eq!(delay.0[3][0], 7); // min(max(8,1), max(4,7))
    }
}
