//! Integral, real, and string formatted input (IEEE 1800-2023 21.3.4.3).
//!
//! Supported conversions are `%d`, `%h`/`%x`, `%o`, `%b`, `%c`, `%s`, and `%e`/`%f`/`%g`, with
//! assignment suppression and maximum field widths. `%c` reads one
//! byte without skipping whitespace. Numeric assignments retain the low bits
//! of the destination; radix X/Z digits retain their four-state representation.
//! Raw `%u` and `%z` fields consume native-endian 32-bit words, least-significant
//! word first. `%v` reads the scalar logic value of a strength triplet.
//! `%m` assigns the lexical scope without reading input. Real conversions
//! accept real and shortreal destinations.
mod time;
use celox_design::FloatPrecision;
use num_bigint::BigUint;
use std::io;
pub use time::TimeConversion;

/// A scanner uses at most one byte of pushback and leaves mismatching input unread.
pub trait Input {
    fn read_byte(&mut self) -> io::Result<Option<u8>>;
    fn unread_byte(&mut self, byte: u8) -> io::Result<()>;
}

/// Storage type of one assigned scan argument.
#[derive(Clone, Copy, Debug)]
pub struct Destination {
    pub width: usize,
    pub float_precision: Option<FloatPrecision>,
}

/// A formatted input assignment can store a packed or real value, or a string
/// whose length is set by the input field.
#[derive(Clone, Copy, Debug)]
pub enum Target {
    Numeric(Destination),
    String,
    /// A fixed unpacked byte array, in declared element order.
    FixedBytes(usize),
    /// A byte array or queue that resizes to the word.
    ByteSequence,
}

pub struct SliceInput<'a> {
    bytes: &'a [u8],
    position: usize,
}
impl<'a> SliceInput<'a> {
    pub fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, position: 0 }
    }
    pub fn position(&self) -> usize {
        self.position
    }
}
impl Input for SliceInput<'_> {
    fn read_byte(&mut self) -> io::Result<Option<u8>> {
        let byte = self.bytes.get(self.position).copied();
        self.position += usize::from(byte.is_some());
        Ok(byte)
    }
    fn unread_byte(&mut self, byte: u8) -> io::Result<()> {
        if self.position == 0 || self.bytes[self.position - 1] != byte {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        self.position -= 1;
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
/// Four-state bits use `(value, mask)`: X is `(1, 1)`, Z is `(0, 1)`.
pub struct Value {
    pub value: BigUint,
    pub mask: BigUint,
}
#[derive(Debug, PartialEq, Eq)]
pub struct Outcome<T = Value> {
    pub count: i32,
    pub values: Vec<Option<T>>,
}
#[derive(Debug)]
enum Directive {
    Space,
    Literal(u8),
    Percent,
    Conversion {
        code: u8,
        width: Option<usize>,
        suppress: bool,
    },
}

fn format_directives(format: &[u8]) -> Result<Vec<Directive>, String> {
    let mut directives = Vec::new();
    let mut position = 0;
    while let Some(&byte) = format.get(position) {
        position += 1;
        if byte.is_ascii_whitespace() {
            directives.push(Directive::Space);
            continue;
        }
        if byte != b'%' {
            directives.push(Directive::Literal(byte));
            continue;
        }
        if format.get(position) == Some(&b'%') {
            position += 1;
            directives.push(Directive::Percent);
            continue;
        }
        let suppress = format.get(position) == Some(&b'*');
        position += usize::from(suppress);
        let start = position;
        let mut maximum = 0usize;
        while let Some(digit) = format.get(position).filter(|byte| byte.is_ascii_digit()) {
            maximum = maximum
                .checked_mul(10)
                .and_then(|v| v.checked_add((digit - b'0') as usize))
                .ok_or("scan field width is too large")?;
            position += 1;
        }
        let width = (position != start).then_some(maximum);
        if width == Some(0) {
            return Err("scan field width must be positive".into());
        }
        let code = format
            .get(position)
            .copied()
            .ok_or("incomplete scan conversion")?
            .to_ascii_lowercase();
        position += 1;
        match code {
            b'd' | b'h' | b'x' | b'o' | b'b' | b'c' | b'e' | b'f' | b'g' | b's' | b'u' | b'z'
            | b'v' | b't' | b'm' => {}
            _ => return Err(format!("unsupported scan conversion %{}", code as char)),
        }
        directives.push(Directive::Conversion {
            code,
            width,
            suppress,
        });
    }
    Ok(directives)
}

/// Validate formats before consuming input. Excess output arguments are ignored.
pub fn validate_format(format: &[u8], destinations: usize) -> Result<(), String> {
    let needed = format_directives(format)?
        .iter()
        .filter(|directive| {
            matches!(
                directive,
                Directive::Conversion {
                    suppress: false,
                    ..
                }
            )
        })
        .count();
    if needed > destinations {
        Err("scan format has more assignments than destination arguments".into())
    } else {
        Ok(())
    }
}
fn whitespace(byte: u8, nul_is_space: bool) -> bool {
    byte.is_ascii_whitespace() || (nul_is_space && byte == 0)
}
fn skip_space(input: &mut impl Input, nul_is_space: bool) -> io::Result<()> {
    while let Some(byte) = input.read_byte()? {
        if !whitespace(byte, nul_is_space) {
            input.unread_byte(byte)?;
            break;
        }
    }
    Ok(())
}
/// A converted field. Character sequences retain their original bytes, including NUL.
#[derive(Debug, PartialEq, Eq)]
pub enum ScannedValue {
    Bits(Value),
    Bytes(Vec<u8>),
}
enum Field {
    Matched(ScannedValue),
    Mismatch,
    Eof,
}
impl Field {
    fn bits(value: Value) -> Self {
        Self::Matched(ScannedValue::Bits(value))
    }
}
/// Read a word, leaving its delimiter in the input. An integral receives
/// its low bits; an assignment-suppressed field retains no bytes.
fn word_field(
    input: &mut impl Input,
    width: Option<usize>,
    target: Option<Target>,
    nul_is_space: bool,
) -> io::Result<Field> {
    skip_space(input, nul_is_space)?;
    let mut bytes = std::collections::VecDeque::new();
    let (packed_bits, fixed_bytes) = match target {
        Some(Target::Numeric(d)) => (Some(d.width), None),
        Some(Target::FixedBytes(len)) => (None, Some(len)),
        Some(Target::String | Target::ByteSequence) => (None, None),
        None => (Some(0), None),
    };
    let capacity = packed_bits.map(|bits| bits.div_ceil(8));
    let mut consumed = 0;
    while consumed < width.unwrap_or(usize::MAX) {
        let Some(byte) = input.read_byte().unwrap_or(None) else {
            break;
        };
        if whitespace(byte, nul_is_space) {
            input.unread_byte(byte)?;
            break;
        }
        if capacity != Some(0) && fixed_bytes.is_none_or(|len| bytes.len() < len) {
            if capacity == Some(bytes.len()) {
                bytes.pop_front();
            }
            bytes.push_back(byte);
        }
        consumed += 1;
    }
    if consumed == 0 {
        return Ok(Field::Eof);
    }
    if matches!(target, Some(Target::String | Target::ByteSequence)) {
        return Ok(Field::Matched(ScannedValue::Bytes(bytes.into())));
    }
    // A fixed unpacked array stores the word from its left bound, which is
    // the least significant byte in the flattened destination (5.9).
    let value = if fixed_bytes.is_some() {
        BigUint::from_bytes_le(bytes.make_contiguous())
    } else {
        packed_text(bytes.make_contiguous(), packed_bits.unwrap_or(0))
    };
    Ok(Field::bits(Value {
        value,
        mask: BigUint::default(),
    }))
}
/// Assign characters to a packed integral, retaining its least significant bits.
fn packed_text(bytes: &[u8], width: usize) -> BigUint {
    let start = bytes.len().saturating_sub(width.div_ceil(8));
    let mut value = BigUint::from_bytes_be(&bytes[start..]);
    if value.bits() > width as u64 {
        value &= (BigUint::from(1u8) << width) - 1u8;
    }
    value
}

/// Decode the strength triplet of a scalar net (21.2.1.4, Tables 21-3
/// through 21-5). A variable stores only the logic value of the net.
fn strength_field(
    input: &mut impl Input,
    width: Option<usize>,
    nul_is_space: bool,
) -> io::Result<Field> {
    const NAMES: [&[u8; 2]; 8] = [b"Su", b"St", b"Pu", b"La", b"We", b"Me", b"Sm", b"Hi"];
    skip_space(input, nul_is_space)?;
    let mut strength = [0; 2];
    let limit = width.unwrap_or(3);
    for index in 0..2 {
        if index == limit {
            return Ok(Field::Mismatch);
        }
        let Some(byte) = input.read_byte()? else {
            return Ok(if index == 0 {
                Field::Eof
            } else {
                Field::Mismatch
            });
        };
        strength[index] = byte;
        let prefix = &strength[..=index];
        if !NAMES.iter().any(|name| name.starts_with(prefix))
            && !prefix.iter().all(|digit| (b'0'..=b'7').contains(digit))
        {
            input.unread_byte(byte)?;
            return Ok(Field::Mismatch);
        }
    }
    if limit < 3 {
        return Ok(Field::Mismatch);
    }
    let Some(logic) = input.read_byte()? else {
        return Ok(Field::Mismatch);
    };
    let numeric = strength[0].is_ascii_digit();
    let driven = &strength != b"Hi";
    let (value, mask) = match logic {
        b'0' | b'1' if driven && (!numeric || strength[0] > strength[1]) => (logic - b'0', 0u8),
        b'X' if driven && (!numeric || strength[0] != strength[1]) => (1, 1),
        b'L' | b'H' if driven && !numeric => (1, 1),
        b'Z' if &strength == b"Hi" => (0, 1),
        _ => {
            input.unread_byte(logic)?;
            return Ok(Field::Mismatch);
        }
    };
    Ok(Field::bits(Value {
        value: value.into(),
        mask: mask.into(),
    }))
}

/// A binary input record consists of native-endian 32-bit words, starting
/// with the least significant. Each %z value word has a following VPI mask
/// word (IEEE 1800-2023 21.3.4.3, 21.2.1.1, Figure 38-8).
fn binary_field(
    input: &mut impl Input,
    four_state: bool,
    field_bits: usize,
    destination_bits: usize,
) -> io::Result<Field> {
    let mut read_word = || -> io::Result<Option<u32>> {
        let mut bytes = [0; 4];
        for byte in &mut bytes {
            let Some(next) = input.read_byte()? else {
                return Ok(None);
            };
            *byte = next;
        }
        Ok(Some(u32::from_ne_bytes(bytes)))
    };
    let kept_bits = field_bits.min(destination_bits);
    let mut values = Vec::new();
    let mut masks = Vec::new();
    for index in 0..field_bits.div_ceil(32) {
        let Some(value) = read_word()? else {
            return Ok(Field::Eof);
        };
        let mask = if four_state {
            let Some(mask) = read_word()? else {
                return Ok(Field::Eof);
            };
            mask
        } else {
            0
        };
        let remaining = kept_bits.saturating_sub(index * 32);
        if remaining > 0 {
            let valid = u32::MAX >> (32 - remaining.min(32));
            values.push(value & valid);
            if four_state {
                masks.push(mask & valid);
            }
        }
    }
    Ok(Field::bits(Value {
        value: BigUint::new(values),
        mask: BigUint::new(masks),
    }))
}

fn field(
    input: &mut impl Input,
    code: u8,
    width: Option<usize>,
    bits: usize,
    nul_is_space: bool,
) -> io::Result<Field> {
    if code != b'c' {
        skip_space(input, nul_is_space)?;
    }
    let Some(first) = input.read_byte().unwrap_or(None) else {
        return Ok(Field::Eof);
    };
    if code == b'c' {
        return Ok(Field::bits(Value {
            value: BigUint::from(first) & ((BigUint::from(1u8) << bits) - BigUint::from(1u8)),
            mask: BigUint::default(),
        }));
    }
    let radix = match code {
        b'b' => 2,
        b'o' => 8,
        b'd' => 10,
        _ => 16,
    };
    let max = width.unwrap_or(usize::MAX);
    let mut used = 1;
    let mut byte = first;
    let mut negative = false;
    if radix == 10 && matches!(byte, b'+' | b'-') {
        negative = byte == b'-';
        if used == max {
            return Ok(Field::Mismatch);
        }
        let Some(next) = input.read_byte().unwrap_or(None) else {
            return Ok(Field::Mismatch);
        };
        byte = next;
        used += 1;
        if matches!(byte, b'x' | b'X' | b'z' | b'Z' | b'?') {
            input.unread_byte(byte)?;
            return Ok(Field::Mismatch);
        }
    }
    let mut digits = Vec::new();
    loop {
        let unknown = matches!(byte, b'x' | b'X' | b'z' | b'Z' | b'?');
        let valid =
            (byte as char).is_digit(radix) || unknown || (byte == b'_' && !digits.is_empty());
        if !valid {
            input.unread_byte(byte)?;
            break;
        }
        digits.push(byte);
        // Decimal X/Z is a single input value, not part of a digit sequence.
        if radix == 10 && unknown {
            break;
        }
        if used == max {
            break;
        }
        let Some(next) = input.read_byte().unwrap_or(None) else {
            break;
        };
        byte = next;
        used += 1;
    }
    if digits.is_empty() {
        return Ok(Field::Mismatch);
    }
    // A decimal X/Z cannot follow ordinary digits (the offending byte is unread).
    if radix == 10
        && digits.len() > 1
        && digits
            .last()
            .is_some_and(|b| matches!(b, b'x' | b'X' | b'z' | b'Z' | b'?'))
    {
        input.unread_byte(digits.pop().unwrap())?;
    }
    let width_mask = (BigUint::from(1u8) << bits) - BigUint::from(1u8);
    let mut value = BigUint::default();
    let mut mask = BigUint::default();
    let compact: Vec<_> = digits.into_iter().filter(|byte| *byte != b'_').collect();
    if radix == 10 {
        if matches!(compact[0], b'x' | b'X' | b'z' | b'Z' | b'?') {
            mask = width_mask.clone();
            if matches!(compact[0], b'x' | b'X') {
                value = width_mask.clone();
            }
        } else {
            value = BigUint::parse_bytes(&compact, 10).unwrap_or_default() & &width_mask;
            if negative && value != BigUint::default() {
                value = (&width_mask + BigUint::from(1u8)) - value;
            }
        }
    } else {
        let shift = match radix {
            2 => 1,
            8 => 3,
            _ => 4,
        };
        for &digit in &compact {
            value <<= shift;
            mask <<= shift;
            let group = BigUint::from((1u8 << shift) - 1);
            match digit {
                b'z' | b'Z' | b'?' => mask |= &group,
                b'x' | b'X' => {
                    value |= &group;
                    mask |= &group;
                }
                _ => value |= BigUint::from((digit as char).to_digit(radix).unwrap()),
            }
        }
        let occupied = compact.len().saturating_mul(shift);
        if occupied < bits && matches!(compact[0], b'x' | b'X' | b'z' | b'Z' | b'?') {
            let extension = &width_mask ^ ((BigUint::from(1u8) << occupied) - BigUint::from(1u8));
            mask |= &extension;
            if matches!(compact[0], b'x' | b'X') {
                value |= extension;
            }
        }
        value &= &width_mask;
        mask &= &width_mask;
    }
    Ok(Field::bits(Value { value, mask }))
}

// A field consumes the longest floating-point prefix, retaining at most one
// mismatching byte. An incomplete exponent/sign is a matching failure, not an
// assignment of its shorter valid prefix (21.3.4.3, Table 21-7).

fn decimal_field(
    input: &mut impl Input,
    width: Option<usize>,
    nul_is_space: bool,
    convert: impl FnOnce(&str) -> Option<Value>,
) -> io::Result<Field> {
    skip_space(input, nul_is_space)?;
    let mut text = Vec::new();
    let mut digits = false;
    let mut point = false;
    let mut exponent = false;
    let mut exponent_digits = false;
    while text.len() < width.unwrap_or(usize::MAX) {
        let Some(byte) = input.read_byte().unwrap_or(None) else {
            break;
        };
        let valid = if byte.is_ascii_digit() {
            if exponent {
                exponent_digits = true;
            } else {
                digits = true;
            }
            true
        } else if matches!(byte, b'+' | b'-') {
            text.is_empty() || text.last().is_some_and(|b| matches!(b, b'e' | b'E'))
        } else if byte == b'.' && !point && !exponent {
            point = true;
            true
        } else if matches!(byte, b'e' | b'E') && digits && !exponent {
            exponent = true;
            true
        } else {
            false
        };
        if !valid {
            input.unread_byte(byte)?;
            break;
        }
        text.push(byte);
    }
    if text.is_empty() {
        // Distinguish a conflicting first character (unread above) from EOF.
        return match input.read_byte().unwrap_or(None) {
            Some(byte) => {
                input.unread_byte(byte)?;
                Ok(Field::Mismatch)
            }
            None => Ok(Field::Eof),
        };
    }
    if !digits || (exponent && !exponent_digits) {
        return Ok(Field::Mismatch);
    }
    let text = std::str::from_utf8(&text).expect("ASCII floating field");
    Ok(convert(text).map_or(Field::Mismatch, Field::bits))
}

fn real_value(text: &str, precision: FloatPrecision) -> Option<Value> {
    let bits = match precision {
        FloatPrecision::F32 => u64::from(text.parse::<f32>().ok()?.to_bits()),
        FloatPrecision::F64 => text.parse::<f64>().ok()?.to_bits(),
    };
    Some(Value {
        value: bits.into(),
        mask: BigUint::default(),
    })
}

fn real_field(
    input: &mut impl Input,
    width: Option<usize>,
    precision: FloatPrecision,
    nul_is_space: bool,
) -> io::Result<Field> {
    decimal_field(input, width, nul_is_space, |text| {
        let bits = match precision {
            FloatPrecision::F32 => u64::from(text.parse::<f32>().ok()?.to_bits()),
            FloatPrecision::F64 => text.parse::<f64>().ok()?.to_bits(),
        };
        Some(Value {
            value: bits.into(),
            mask: BigUint::default(),
        })
    })
}

/// Convert an entire real field for a plusarg (21.6), rejecting a valid
/// numeric prefix followed by an illegal character.
/// Convert an entire real field for a plusarg (21.6), rejecting a valid
/// numeric prefix followed by an illegal character.
pub(crate) fn whole_real_field(bytes: &[u8], precision: FloatPrecision) -> Option<BigUint> {
    if bytes.is_empty() {
        return Some(BigUint::default());
    }
    let mut input = SliceInput::new(bytes);
    let field = real_field(&mut input, None, precision, false).ok()?;
    match field {
        Field::Matched(ScannedValue::Bits(value)) if input.position() == bytes.len() => {
            Some(value.value)
        }
        _ => None,
    }
}

/// Scan integral fields. Real fields require [`scan_typed`] with real destinations.
pub fn scan(
    input: &mut impl Input,
    format: &[u8],
    widths: &[usize],
    nul_is_space: bool,
) -> Result<Outcome, String> {
    let targets: Vec<_> = widths
        .iter()
        .map(|&width| {
            Target::Numeric(Destination {
                width,
                float_precision: None,
            })
        })
        .collect();
    scan_targets(input, format, &targets, nul_is_space)
}

/// Scan typed fields. Suppressed conversions consume input without assigning
/// or incrementing `count`; a conversion mismatch preserves the offending byte.
/// Real values are returned as IEEE payload bits at the destination precision.
pub fn scan_typed(
    input: &mut impl Input,
    format: &[u8],
    destinations: &[Destination],
    nul_is_space: bool,
) -> Result<Outcome, String> {
    let targets: Vec<_> = destinations.iter().copied().map(Target::Numeric).collect();
    scan_targets(input, format, &targets, nul_is_space)
}

/// Scan fields for numeric and string variables. A string field's bytes are
/// returned in big-endian order in its value; SystemVerilog strings drop NUL.
pub fn scan_targets(
    input: &mut impl Input,
    format: &[u8],
    destinations: &[Target],
    nul_is_space: bool,
) -> Result<Outcome, String> {
    let fields = scan_fields(input, format, destinations, nul_is_space)?;
    Ok(pack_outcome(fields))
}

/// Scan fields using the time format in effect at the call site, without
/// packing string or byte-sequence results into integers.
pub fn scan_timed_fields(
    input: &mut impl Input,
    format: &[u8],
    destinations: &[Target],
    nul_is_space: bool,
    time: TimeConversion,
) -> Result<Outcome<ScannedValue>, String> {
    scan_fields_timed(input, format, destinations, nul_is_space, time, None)
}

/// Scan fields using both the time format in effect at the call site and
/// its lexical scope, without packing string or byte-sequence results.
pub fn scan_timed_fields_in_scope(
    input: &mut impl Input,
    format: &[u8],
    destinations: &[Target],
    nul_is_space: bool,
    time: TimeConversion,
    scope: Option<&str>,
) -> Result<Outcome<ScannedValue>, String> {
    scan_fields_timed(input, format, destinations, nul_is_space, time, scope)
}

/// Scan using the time format in effect at the call site.
pub fn scan_timed_targets(
    input: &mut impl Input,
    format: &[u8],
    destinations: &[Target],
    nul_is_space: bool,
    time: TimeConversion,
) -> Result<Outcome, String> {
    let fields = scan_fields_timed(input, format, destinations, nul_is_space, time, None)?;
    Ok(pack_outcome(fields))
}

fn pack_outcome(fields: Outcome<ScannedValue>) -> Outcome {
    Outcome {
        count: fields.count,
        values: fields
            .values
            .into_iter()
            .map(|field| {
                field.map(|value| match value {
                    ScannedValue::Bits(bits) => bits,
                    ScannedValue::Bytes(bytes) => Value {
                        value: BigUint::from_bytes_be(&bytes),
                        mask: BigUint::default(),
                    },
                })
            })
            .collect(),
    }
}

/// Read the fields without packing string or byte-sequence results into integers.
pub fn scan_fields(
    input: &mut impl Input,
    format: &[u8],
    destinations: &[Target],
    nul_is_space: bool,
) -> Result<Outcome<ScannedValue>, String> {
    scan_fields_timed(
        input,
        format,
        destinations,
        nul_is_space,
        TimeConversion::default(),
        None,
    )
}

/// Scan in the lexical scope of the call. A `%m` assignment reads no input.
pub fn scan_fields_in_scope(
    input: &mut impl Input,
    format: &[u8],
    destinations: &[Target],
    nul_is_space: bool,
    scope: Option<&str>,
) -> Result<Outcome<ScannedValue>, String> {
    scan_fields_timed(
        input,
        format,
        destinations,
        nul_is_space,
        TimeConversion::default(),
        scope,
    )
}

/// Read under the active `$timeformat` and lexical scope of the call.
pub fn scan_fields_with_time(
    input: &mut impl Input,
    format: &[u8],
    destinations: &[Target],
    nul_is_space: bool,
    scope: Option<&str>,
    time: TimeConversion,
) -> Result<Outcome<ScannedValue>, String> {
    scan_fields_timed(input, format, destinations, nul_is_space, time, scope)
}

fn scan_fields_timed(
    input: &mut impl Input,
    format: &[u8],
    destinations: &[Target],
    nul_is_space: bool,
    time: TimeConversion,
    scope: Option<&str>,
) -> Result<Outcome<ScannedValue>, String> {
    validate_format(format, destinations.len())?;
    let directives = format_directives(format)?;
    let mut assigned = 0;
    for directive in &directives {
        if let Directive::Conversion {
            code,
            suppress: false,
            ..
        } = directive
        {
            if *code == b'm' && scope.is_none() {
                return Err("scan %m requires the current hierarchical scope".into());
            }
            match (code, destinations[assigned]) {
                (b's', Target::String | Target::FixedBytes(_) | Target::ByteSequence)
                | (b't', Target::Numeric(_)) => {}
                (_, Target::FixedBytes(_) | Target::ByteSequence) => {
                    return Err("scan byte array destination requires %s".into());
                }
                (b'm', Target::String) => {}
                (_, Target::String) => {
                    return Err("scan string destination requires %s or %m".into());
                }
                (code, Target::Numeric(destination)) => {
                    let real = matches!(code, b'e' | b'f' | b'g');
                    if real != destination.float_precision.is_some() {
                        return Err(if real {
                            "scan real conversion requires a real or shortreal destination"
                        } else {
                            "scan integral conversion requires an integral destination"
                        }
                        .into());
                    }
                }
            }
            assigned += 1;
        }
    }
    let mut values: Vec<_> = (0..destinations.len()).map(|_| None).collect();
    let mut count = 0i32;
    let mut converted = false;
    let mut target = 0;
    for directive in directives {
        let status: io::Result<Option<bool>> = match directive {
            Directive::Space => skip_space(input, nul_is_space).map(|()| Some(true)),
            Directive::Percent => match input.read_byte() {
                Ok(Some(b'%')) => {
                    converted = true;
                    Ok(Some(true))
                }
                Ok(Some(actual)) => input.unread_byte(actual).map(|()| Some(false)),
                Ok(None) => Ok(None),
                Err(error) => Err(error),
            },
            Directive::Literal(expected) => match input.read_byte() {
                Ok(Some(actual)) if actual == expected => {
                    converted = true;
                    Ok(Some(true))
                }
                Ok(Some(actual)) => input.unread_byte(actual).map(|()| Some(false)),
                Ok(None) => Ok(None),
                Err(error) => Err(error),
            },
            Directive::Conversion {
                code,
                width,
                suppress,
            } => {
                let destination = if suppress {
                    None
                } else {
                    Some(destinations[target])
                };
                let numeric = match destination {
                    Some(Target::Numeric(d)) => Some(d),
                    _ => None,
                };
                let bits = numeric.map(|d| d.width);
                let result = match code {
                    b's' => word_field(input, width, destination, nul_is_space),
                    b'm' => {
                        let bytes = scope.unwrap_or_default().as_bytes();
                        Ok(match destination {
                            Some(Target::Numeric(d)) => Field::bits(Value {
                                value: packed_text(bytes, d.width),
                                mask: BigUint::default(),
                            }),
                            Some(_) => Field::Matched(ScannedValue::Bytes(bytes.to_vec())),
                            None => Field::Matched(ScannedValue::Bytes(Vec::new())),
                        })
                    }
                    b'v' => strength_field(input, width, nul_is_space),
                    b'u' | b'z' => binary_field(
                        input,
                        code == b'z',
                        width.or(bits).unwrap_or(32),
                        bits.unwrap_or(0),
                    ),
                    b't' => decimal_field(input, width, nul_is_space, |text| match numeric {
                        Some(destination) => time.convert(text, destination),
                        None => Some(Value {
                            value: BigUint::default(),
                            mask: BigUint::default(),
                        }),
                    }),
                    b'e' | b'f' | b'g' => {
                        let precision = numeric
                            .and_then(|d| d.float_precision)
                            .unwrap_or(FloatPrecision::F64);
                        decimal_field(input, width, nul_is_space, |text| {
                            real_value(text, precision)
                        })
                    }
                    _ => field(input, code, width, bits.unwrap_or(1), nul_is_space),
                };
                match result {
                    Ok(Field::Matched(value)) => {
                        converted = true;
                        if !suppress {
                            values[target] = Some(value);
                            target += 1;
                            count += 1;
                        }
                        Ok(Some(true))
                    }
                    Ok(Field::Mismatch) => Ok(Some(false)),
                    Ok(Field::Eof) => Ok(None),
                    Err(error) => Err(error),
                }
            }
        };
        // I/O failures follow the same return-count rules as end of input.
        // The file manager retains the stream's error state where supported.
        match status.unwrap_or(None) {
            Some(true) => {}
            Some(false) => break,
            None => {
                if !converted {
                    count = -1;
                }
                break;
            }
        }
    }
    Ok(Outcome { count, values })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn widths_suppression_literals_and_pushback() {
        let mut input = SliceInput::new(b" 12,99 ffQ");
        let result = scan(&mut input, b"%2d,%*d %h", &[32, 8], true).unwrap();
        assert_eq!(result.count, 2);
        assert_eq!(result.values[0].as_ref().unwrap().value, 12u8.into());
        assert_eq!(result.values[1].as_ref().unwrap().value, 255u8.into());
        assert_eq!(input.read_byte().unwrap(), Some(b'Q'));
    }
    #[test]
    fn failure_eof_and_unknown_values() {
        for (text, format, count) in [
            ("", "%d", -1),
            ("q", "%d", 0),
            ("1", "%d%d", 1),
            ("1", "%*d%d", 0),
            ("-", "%d", 0),
            ("a", "a%d", 0),
            ("%", "%%%d", 0),
        ] {
            let result = scan(
                &mut SliceInput::new(text.as_bytes()),
                format.as_bytes(),
                &[32, 32],
                true,
            )
            .unwrap();
            assert_eq!(result.count, count, "{text}/{format}");
        }
        let result = scan(&mut SliceInput::new(b"x 1z"), b"%d %h", &[65, 8], true).unwrap();
        assert_eq!(
            result.values[0].as_ref().unwrap().mask,
            (BigUint::from(1u8) << 65) - BigUint::from(1u8)
        );
        assert_eq!(
            result.values[0].as_ref().unwrap().value,
            result.values[0].as_ref().unwrap().mask
        );
        assert_eq!(result.values[1].as_ref().unwrap().value, 16u8.into());
        assert_eq!(result.values[1].as_ref().unwrap().mask, 15u8.into());
    }
    #[test]
    fn strength_mismatches_leave_the_next_byte_for_the_file_reader() {
        for (input, format, count, next) in [
            ("St0!", "%v", 1, Some(b'!')),
            ("St1", "%2v", 0, Some(b'1')),
            ("SuZ", "%v", 0, Some(b'Z')),
            ("Hi1", "%v", 0, Some(b'1')),
            ("8aX", "%v", 0, Some(b'8')),
            ("6xX", "%v", 0, Some(b'x')),
            ("S", "%v", 0, None),
            ("   ", "%v", -1, None),
        ] {
            let mut input = SliceInput::new(input.as_bytes());
            let result = scan(&mut input, format.as_bytes(), &[4], false).unwrap();
            assert_eq!(result.count, count);
            assert_eq!(input.read_byte().unwrap(), next);
        }
    }
    #[test]
    fn unformatted_widths_and_suppression_consume_whole_native_words() {
        let mut bytes: Vec<u8> = [0x1234_abcd_u32, 0, u32::MAX, u32::MAX, 0, u32::MAX]
            .into_iter()
            .flat_map(u32::to_ne_bytes)
            .collect();
        bytes.extend_from_slice(b"!");
        let mut input = SliceInput::new(&bytes);
        let result = scan(&mut input, b"%9u%*33z%u%c", &[64, 4, 8], false).unwrap();
        assert_eq!(result.count, 3);
        assert_eq!(result.values[0].as_ref().unwrap().value, 0x1cdu32.into());
        assert_eq!(result.values[1].as_ref().unwrap().value, 15u8.into());
        assert_eq!(result.values[2].as_ref().unwrap().value, b'!'.into());
        assert_eq!(input.position(), bytes.len());
    }

    #[test]
    fn format_validation_and_character_width() {
        for format in [b"%0d".as_slice(), b"%q"] {
            assert!(validate_format(format, 1).is_err());
        }
        let mut input = SliceInput::new(b"ab");
        let result = scan(&mut input, b"%2c%c", &[32, 4], false).unwrap();
        assert_eq!(result.count, 2);
        assert_eq!(result.values[0].as_ref().unwrap().value, 97u8.into());
        assert_eq!(result.values[1].as_ref().unwrap().value, 2u8.into());
    }
    #[test]
    fn input_error_finishes_an_existing_numeric_field() {
        struct ErrorAtEnd<'a>(SliceInput<'a>);
        impl Input for ErrorAtEnd<'_> {
            fn read_byte(&mut self) -> io::Result<Option<u8>> {
                match self.0.read_byte()? {
                    Some(byte) => Ok(Some(byte)),
                    None => Err(io::ErrorKind::UnexpectedEof.into()),
                }
            }
            fn unread_byte(&mut self, byte: u8) -> io::Result<()> {
                self.0.unread_byte(byte)
            }
        }
        let result = scan(
            &mut ErrorAtEnd(SliceInput::new(b"12")),
            b"%d%d",
            &[32, 32],
            false,
        )
        .unwrap();
        assert_eq!(result.count, 1);
        assert_eq!(result.values[0].as_ref().unwrap().value, 12u8.into());
        assert!(result.values[1].is_none());
    }
    fn real_destination(precision: FloatPrecision) -> Destination {
        Destination {
            width: precision.width(),
            float_precision: Some(precision),
        }
    }
    #[test]
    fn real_precision_overflow_and_negative_zero() {
        for (text, precision, expected) in [
            ("-0", FloatPrecision::F64, (-0.0f64).to_bits()),
            ("1.25e2", FloatPrecision::F64, 125.0f64.to_bits()),
            ("+.5", FloatPrecision::F64, 0.5f64.to_bits()),
            ("1.", FloatPrecision::F64, 1.0f64.to_bits()),
            ("1e9999", FloatPrecision::F64, f64::INFINITY.to_bits()),
            (
                "-1e9999",
                FloatPrecision::F32,
                u64::from(f32::NEG_INFINITY.to_bits()),
            ),
            (
                "1.0000000596046447753906250000001",
                FloatPrecision::F32,
                0x3f800001,
            ),
        ] {
            let result = scan_typed(
                &mut SliceInput::new(text.as_bytes()),
                b"%g",
                &[real_destination(precision)],
                false,
            )
            .unwrap();
            assert_eq!(result.count, 1, "{text}");
            assert_eq!(
                result.values[0].as_ref().unwrap().value,
                expected.into(),
                "{text}"
            );
        }
    }
    #[test]
    fn real_width_suppression_mismatch_and_eof() {
        let real = real_destination(FloatPrecision::F64);
        let integer = Destination {
            width: 32,
            float_precision: None,
        };
        let mut input = SliceInput::new(b" 1.25Q");
        let result = scan_typed(&mut input, b"%4f", &[real], false).unwrap();
        assert_eq!(
            result.values[0].as_ref().unwrap().value,
            1.25f64.to_bits().into()
        );
        assert_eq!(input.read_byte().unwrap(), Some(b'Q'));
        let mut input = SliceInput::new(b"1e+2Q");
        let result = scan_typed(&mut input, b"%3e", &[real], false).unwrap();
        assert_eq!(result.count, 0);
        assert!(result.values[0].is_none());
        assert_eq!(input.read_byte().unwrap(), Some(b'2'));
        for (text, expected) in [
            ("", -1),
            (" ", -1),
            ("-", 0),
            (".", 0),
            ("1e", 0),
            ("bad", 0),
        ] {
            let result =
                scan_typed(&mut SliceInput::new(text.as_bytes()), b"%f", &[real], false).unwrap();
            assert_eq!(result.count, expected, "{text}");
            assert!(result.values[0].is_none());
        }
        let result = scan_typed(
            &mut SliceInput::new(b"1.2e+3 7"),
            b"%*e%d",
            &[integer],
            false,
        )
        .unwrap();
        assert_eq!(result.count, 1);
        assert_eq!(result.values[0].as_ref().unwrap().value, 7u8.into());
        let result = scan_typed(
            &mut SliceInput::new(b"7 1.25 bad"),
            b"%d%f%g",
            &[integer, real, real],
            false,
        )
        .unwrap();
        assert_eq!(result.count, 2);
        assert!(result.values[2].is_none());
        assert!(
            scan_typed(&mut SliceInput::new(b"1"), b"%d", &[real], false)
                .unwrap_err()
                .contains("integral destination")
        );
        assert!(
            scan_typed(&mut SliceInput::new(b"1.25"), b"%f", &[integer], false)
                .unwrap_err()
                .contains("real or shortreal")
        );
    }
}
