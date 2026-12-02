//! Decimal rounding and scaling of %t input (IEEE 1800-2023 21.3.4.3).
use super::{Destination, FloatPrecision, Value};
use num_bigint::BigUint;

/// Current format precision and the difference between the format unit and
/// the calling scope's time unit, both in decimal powers.
#[derive(Clone, Copy, Debug, Default)]
pub struct TimeConversion {
    pub unit_power: i32,
    pub precision: u32,
}

impl TimeConversion {
    /// The scanner has already checked the signed decimal field and exponent.
    pub(super) fn convert(self, text: &str, destination: Destination) -> Option<Value> {
        let negative = text.starts_with('-');
        let unsigned = text.trim_start_matches(['+', '-']);
        let (mantissa, exponent) = unsigned.split_once(['e', 'E']).unwrap_or((unsigned, "0"));
        let exponent = exponent.parse::<i64>().unwrap_or_else(|_| {
            if exponent.starts_with('-') {
                i64::MIN
            } else {
                i64::MAX
            }
        });
        let fraction = mantissa.split_once('.').map_or(0, |(_, part)| part.len());
        let mut digits: Vec<_> = mantissa.bytes().filter(|byte| *byte != b'.').collect();
        let mut power = exponent.saturating_sub(fraction as i64);
        // The first rounding is in the units selected by $timeformat.
        round_decimal(&mut digits, &mut power, -i64::from(self.precision));
        power = power.saturating_add(i64::from(self.unit_power));
        let value = if let Some(precision) = destination.float_precision {
            let sign = if negative { "-" } else { "" };
            let digits = std::str::from_utf8(&digits).expect("ASCII decimal digits");
            let scaled = format!("{sign}{digits}e{power}");
            let bits = match precision {
                FloatPrecision::F32 => u64::from(scaled.parse::<f32>().ok()?.to_bits()),
                FloatPrecision::F64 => scaled.parse::<f64>().ok()?.to_bits(),
            };
            BigUint::from(bits)
        } else {
            // Apply real-to-integer assignment rounding in the caller's units (6.12.1).
            round_decimal(&mut digits, &mut power, 0);
            if power as u64 >= destination.width as u64 {
                BigUint::default()
            } else {
                let modulus = BigUint::from(1u8) << destination.width;
                let coefficient = BigUint::parse_bytes(&digits, 10)?;
                let scale = BigUint::from(10u8).modpow(&BigUint::from(power as u64), &modulus);
                let magnitude = (coefficient * scale) % &modulus;
                if negative && magnitude != BigUint::default() {
                    modulus - magnitude
                } else {
                    magnitude
                }
            }
        };
        Some(Value {
            value,
            mask: BigUint::default(),
        })
    }
}

/// Round the unsigned coefficient times 10^power to a multiple of 10^place.
/// Work on the input digits so extreme exponents do not allocate padding.
fn round_decimal(digits: &mut Vec<u8>, power: &mut i64, place: i64) {
    if *power >= place {
        return;
    }
    let discard = usize::try_from(place.saturating_sub(*power)).unwrap_or(usize::MAX);
    *power = place;
    let keep = digits.len().saturating_sub(discard);
    let round_up = discard <= digits.len() && digits[keep] >= b'5';
    digits.truncate(keep);
    if round_up {
        for digit in digits.iter_mut().rev() {
            if *digit != b'9' {
                *digit += 1;
                return;
            }
            *digit = b'0';
        }
        digits.insert(0, b'1');
    } else if digits.is_empty() {
        digits.push(b'0');
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decimal_rounding_precedes_scaling_and_destination_rounding() {
        let integer = Destination {
            width: 96,
            float_precision: None,
        };
        let conversion = TimeConversion {
            precision: 2,
            unit_power: 1,
        };
        for (text, expected) in [("0.145", 2), ("0.14499", 1), ("0.995", 10)] {
            assert_eq!(
                conversion.convert(text, integer).unwrap().value,
                BigUint::from(expected as u8)
            );
        }
        let negative = conversion.convert("-0.145", integer).unwrap();
        assert_eq!(negative.value, (BigUint::from(1u8) << 96) - 2u8);
        let plain = TimeConversion::default();
        assert_eq!(
            plain
                .convert("1208925819614629174706177", integer)
                .unwrap()
                .value,
            (BigUint::from(1u8) << 80) + 1u8
        );
        for input in ["5e9999999999999999999999", "-5e-9999999999999999999999"] {
            assert_eq!(
                plain.convert(input, integer).unwrap().value,
                BigUint::default()
            );
        }
        let real = Destination {
            width: 32,
            float_precision: Some(FloatPrecision::F32),
        };
        assert_eq!(
            plain.convert("-0.04", real).unwrap().value,
            BigUint::from((-0.0f32).to_bits())
        );
    }
}
