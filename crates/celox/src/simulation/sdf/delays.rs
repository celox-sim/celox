//! SDF selection, scaling and transition mapping (IEEE 1800-2023 §32.8–32.9).

use super::parser::IoPath;
use num_bigint::{BigInt, Sign};
use num_traits::{Signed, ToPrimitive, Zero};

pub(super) struct Options {
    source: usize,
    factor: Decimal,
}

impl Options {
    pub(super) fn new(mtm: &str, factors: &str, scale_type: &str) -> Result<Self, String> {
        let selected = match mtm.trim().to_ascii_uppercase().as_str() {
            "MINIMUM" => 0,
            // Celox selects the typical member of min:typ:max expressions.
            "" | "TYPICAL" | "TOOL_CONTROL" => 1,
            "MAXIMUM" => 2,
            _ => return Err(format!("invalid mtm_spec '{mtm}'")),
        };
        let source = match scale_type.trim().to_ascii_uppercase().as_str() {
            "" | "FROM_MTM" => selected,
            "FROM_MINIMUM" => 0,
            "FROM_TYPICAL" => 1,
            "FROM_MAXIMUM" => 2,
            _ => return Err(format!("invalid scale_type '{scale_type}'")),
        };
        // FROM_* picks the base value. The factor still belongs to the selected corner.
        let factors = if factors.is_empty() { "1:1:1" } else { factors };
        let mut entries = factors.split(':');
        let mut factor = None;
        for index in 0..3 {
            let entry = entries
                .next()
                .and_then(|s| Decimal::parse(s.trim()).ok())
                .ok_or_else(|| format!("invalid scale_factors '{factors}'"))?;
            if index == selected {
                factor = Some(entry);
            }
        }
        if entries.next().is_some() {
            return Err(format!("invalid scale_factors '{factors}'"));
        }
        Ok(Self {
            source,
            factor: factor.ok_or("missing SDF scale factor")?,
        })
    }

    pub(super) fn apply(
        &self,
        path: &IoPath,
        timescale_fs: u64,
        precision_fs: u64,
        tick_fs: u64,
        mut current: [u64; 12],
    ) -> Result<[u64; 12], String> {
        if timescale_fs == 0 || precision_fs == 0 || tick_fs == 0 {
            return Err("SDF time units must be positive".into());
        }
        let values = path
            .delays
            .iter()
            .map(|value| {
                value[self.source]
                    .as_ref()
                    .map(|value| value.ticks(&self.factor, timescale_fs, precision_fs, tick_fs))
                    .transpose()
            })
            .collect::<Result<Vec<_>, _>>()?;
        for (delay, value) in current.iter_mut().zip(expand(&values)?) {
            let Some(value) = value else { continue };
            let base = if path.increment { *delay } else { 0 };
            *delay = (value + base)
                .max(BigInt::zero())
                .to_u64()
                .ok_or("SDF delay exceeds scheduler range")?;
        }
        Ok(current)
    }
}

// Table 32-4. Missing data leaves the old transition delay unchanged (§32.3),
// including when either operand of a derived X-transition delay is absent.
fn expand(values: &[Option<BigInt>]) -> Result<[Option<&BigInt>; 12], String> {
    let [t01, t10, t0z, tz1, t1z, tz0] = match values {
        [t] => return Ok([t.as_ref(); 12]),
        [a, b] => [a, b, a, a, b, b],
        [a, b, c] => [a, b, c, a, c, b],
        [a, b, c, d, e, f] => [a, b, c, d, e, f],
        [..] if values.len() == 12 => return Ok(std::array::from_fn(|i| values[i].as_ref())),
        _ => return Err("invalid SDF IOPATH delay count".into()),
    }
    .map(Option::as_ref);
    Ok([
        t01,
        t10,
        t0z,
        tz1,
        t1z,
        tz0,
        t01.zip(t0z).map(|(a, b)| a.min(b)),
        t01.zip(tz1).map(|(a, b)| a.max(b)),
        t10.zip(t1z).map(|(a, b)| a.min(b)),
        t10.zip(tz0).map(|(a, b)| a.max(b)),
        t0z.zip(t1z).map(|(a, b)| a.max(b)),
        tz1.zip(tz0).map(|(a, b)| a.min(b)),
    ])
}

/// Keep decimal precision until rounding to the destination module's time
/// precision. A binary float would round 1.005 ns down at 10 ps precision.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Decimal {
    coefficient: BigInt,
    exponent: i64,
}

impl Decimal {
    pub(super) fn parse(text: &str) -> Result<Self, String> {
        let invalid = || format!("invalid delay '{text}'");
        let (mantissa, power) = match text.split_once(['e', 'E']) {
            Some((value, power)) => (value, power.parse::<i64>().map_err(|_| invalid())?),
            None => (text, 0),
        };
        let (whole, fraction) = mantissa.split_once('.').unwrap_or((mantissa, ""));
        if !whole
            .strip_prefix(['+', '-'])
            .unwrap_or(whole)
            .bytes()
            .chain(fraction.bytes())
            .all(|b| b.is_ascii_digit())
        {
            return Err(invalid());
        }
        let coefficient = format!("{whole}{fraction}")
            .parse()
            .map_err(|_| invalid())?;
        let exponent = power.saturating_sub(fraction.len() as i64);
        Ok(Self {
            coefficient,
            exponent,
        })
    }

    fn ticks(
        &self,
        factor: &Self,
        timescale_fs: u64,
        precision_fs: u64,
        tick_fs: u64,
    ) -> Result<BigInt, String> {
        let product = &self.coefficient * &factor.coefficient * timescale_fs;
        let exponent = self.exponent.saturating_add(factor.exponent);
        // A very small exponent may round to zero without materializing its divisor.
        if product.is_zero() || (exponent < 0 && exponent.unsigned_abs() > product.bits()) {
            return Ok(BigInt::zero());
        }
        // Even after rounding, a magnitude past the scheduler's entire range
        // can only overflow or subtract down to zero. Avoid a huge power of ten.
        let max_fs = (u128::from(u64::MAX) + 1) * u128::from(tick_fs) + u128::from(precision_fs);
        if exponent > i64::from(max_fs.ilog10()) {
            return if product.sign() == Sign::Minus {
                Ok(-BigInt::from(u64::MAX))
            } else {
                Err("SDF delay exceeds scheduler range".into())
            };
        }
        let power = u32::try_from(exponent.unsigned_abs()).map_err(|_| "invalid SDF exponent")?;
        let scale = BigInt::from(10).pow(power);
        let mut numerator = product.abs();
        let mut denominator = BigInt::from(precision_fs);
        if exponent < 0 {
            denominator *= scale;
        } else {
            numerator *= scale;
        }
        let units = (numerator + (&denominator / 2u8)) / denominator;
        let ticks = (units * precision_fs + tick_fs / 2) / tick_fs;
        Ok(if product.sign() == Sign::Minus {
            -ticks
        } else {
            ticks
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::simulation::sdf::parser;

    fn path(delays: &str) -> IoPath {
        let text = format!(
            r#"(DELAYFILE (CELL (CELLTYPE "Buf") (INSTANCE)
            (DELAY (ABSOLUTE (IOPATH A Z {delays})))))"#
        );
        parser::parse(&text)
            .unwrap()
            .cells
            .remove(0)
            .paths
            .remove(0)
    }

    #[test]
    fn expands_sdf_transitions_and_preserves_missing_values() {
        let options = Options::new("", "", "").unwrap();
        let apply = |delays: &str| options.apply(&path(delays), 1, 1, 1, [9; 12]).unwrap();
        assert_eq!(apply("(2)(5)"), [2, 5, 2, 2, 5, 5, 2, 2, 5, 5, 5, 2]);
        assert_eq!(apply("(2)(5)(3)"), [2, 5, 3, 2, 3, 5, 2, 2, 3, 5, 3, 2]);
        assert_eq!(
            apply("(2)(5)(3)(8)(4)(6)"),
            [2, 5, 3, 8, 4, 6, 2, 8, 4, 6, 4, 6]
        );
        assert_eq!(
            apply("(1)(2)(3)(4)(5)(6)(7)(8)(9)(10)(11)(12)"),
            [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12]
        );
        assert_eq!(apply("(1::3)(5)"), [9, 5, 9, 9, 5, 5, 9, 9, 5, 5, 9, 9]);
        assert_eq!(apply("()"), [9; 12]);
    }

    #[test]
    fn scales_selected_corner_before_rounding_to_instance_precision() {
        let options = Options::new("MAXIMUM", "1:2:1.5", "FROM_MINIMUM").unwrap();
        let path = path("(0.67:1:3)");
        assert_eq!(
            options
                .apply(&path, 1_000_000, 10_000, 1_000, [0; 12])
                .unwrap(),
            [1010; 12]
        );
        for (mtm, expected) in [("MINIMUM", 67), ("TOOL_CONTROL", 100), ("MAXIMUM", 300)] {
            let options = Options::new(mtm, "", "").unwrap();
            assert_eq!(
                options.apply(&path, 100, 1, 1, [0; 12]).unwrap(),
                [expected; 12]
            );
        }
        assert!(Options::new("OTHER", "", "").is_err());
        assert!(Options::new("", "1:2", "").is_err());
        assert!(Options::new("", "", "UNKNOWN").is_err());
    }

    #[test]
    fn checks_scheduler_range_and_clamps_negative_delays_after_increment() {
        let options = Options::new("", "", "").unwrap();
        let apply = |path: &IoPath, base| options.apply(path, 1, 1, 1, [base; 12]);
        let mut subtract = path("(-5)");
        assert_eq!(apply(&subtract, 10).unwrap(), [0; 12]);
        subtract.increment = true;
        assert_eq!(apply(&subtract, 10).unwrap(), [5; 12]);
        assert_eq!(apply(&subtract, 4).unwrap(), [0; 12]);
        let mut largest = path(&format!("({})", u64::MAX));
        assert_eq!(apply(&largest, 0).unwrap(), [u64::MAX; 12]);
        largest.increment = true;
        assert!(apply(&largest, 1).is_err());
        assert!(apply(&path("(2e20)"), 0).is_err());
        assert!(apply(&path("(1e999999999)"), 0).is_err());
        assert_eq!(apply(&path("(1e-999999999)"), 0).unwrap(), [0; 12]);
    }
}
