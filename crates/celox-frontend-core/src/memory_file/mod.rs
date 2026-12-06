//! Memory files read by `$readmemh` and `$readmemb` (IEEE 1800-2023 21.4).

use celox_design::{InitialStateWriteRun, MemoryFileAddressing, MemoryFileLoad};
use std::path::{Path, PathBuf};

pub mod lowering;
use num_bigint::BigUint;

/// An error in a memory file.
#[derive(Debug, Clone)]
pub struct MemoryFileError {
    pub message: String,
    /// Whether the error concerns the destination (an address out of its
    /// range) rather than the file's syntax.
    pub at_destination: bool,
}

impl MemoryFileError {
    fn syntax(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            at_destination: false,
        }
    }

    fn destination(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            at_destination: true,
        }
    }
}

/// The writes a memory file performs.
pub struct ParsedMemoryWrites {
    pub runs: Vec<InitialStateWriteRun>,
    pub words: usize,
}

/// Writes for an explicit SystemVerilog address range. Offsets are relative
/// to its lowest address; callers map them to the destination's layout.
pub struct RangedMemoryWrites {
    pub writes: ParsedMemoryWrites,
    pub warning: Option<String>,
}

/// Load in either direction, interpreting `@` directives as absolute indices
/// (IEEE 1800-2023 21.4). A data-count mismatch without directives is a warning.
pub fn parse_memory_range(
    content: &str,
    radix: u32,
    width: usize,
    start: i128,
    finish: i128,
) -> Result<RangedMemoryWrites, MemoryFileError> {
    let (writes, warning, error) =
        scan_memory_range(content, radix, width, Some((start, finish)), None);
    match error {
        Some(error) => Err(error),
        None => Ok(RangedMemoryWrites { writes, warning }),
    }
}

/// [`parse_memory_range`], which ends at the first error and returns the
/// writes before it with the error: a load that finds an error is
/// terminated (IEEE 1800-2023 21.4), keeping the words it already loaded.
fn scan_memory_range(
    content: &str,
    radix: u32,
    width: usize,
    range: Option<(i128, i128)>,
    element_type: Option<&MemoryFileLoad>,
) -> (ParsedMemoryWrites, Option<String>, Option<MemoryFileError>) {
    let (start, finish) = range.unwrap_or((0, -1));
    let (low, high) = range.map_or((0, -1), |(a, b)| (a.min(b), a.max(b)));
    let step = if start <= finish { 1 } else { -1 };
    let destination = || {
        range.map_or_else(
            || "empty destination".to_owned(),
            |(a, b)| format!("requested range [{a}:{b}]"),
        )
    };
    let mut address = Some(start);
    let mut runs = Vec::new();
    let mut words = 0usize;
    let mut directives = false;
    let mut error = None;
    for token in memory_tokens(content) {
        if let Some(text) = token.strip_prefix('@') {
            directives = true;
            let index = match i128::from_str_radix(text, 16) {
                Ok(index) => index,
                Err(parse) => {
                    error = Some(MemoryFileError::syntax(format!(
                        "invalid address directive {token}: {parse}"
                    )));
                    break;
                }
            };
            if index < low || index > high {
                error = Some(MemoryFileError::destination(format!(
                    "address {index} is outside {}",
                    destination()
                )));
                break;
            }
            address = Some(index);
            continue;
        }
        let (value, mask) = match parse_memory_word(&token, radix, width) {
            Ok(word) => word,
            Err(word_error) => {
                error = Some(word_error);
                break;
            }
        };
        words += 1;
        if let Some(index) = address.filter(|index| *index >= low && *index <= high) {
            if element_type.is_some_and(|load| !valid_enum_word(load, &value, &mask)) {
                error = Some(MemoryFileError::destination(format!(
                    "value {value} is not a member of the enum element type"
                )));
                break;
            }
            let Some(offset) = usize::try_from(index.abs_diff(low))
                .ok()
                .and_then(|index| index.checked_mul(width))
            else {
                error = Some(MemoryFileError::destination(
                    "memory address offset overflows",
                ));
                break;
            };
            runs.push(InitialStateWriteRun {
                bit_offset: offset,
                bit_width: width,
                value_bytes: biguint_to_fixed_le_bytes(&value, width),
                mask_bytes: biguint_to_fixed_le_bytes(&mask, width),
            });
            address = index.checked_add(step);
        }
    }
    let expected = range.map_or(Some(0), |(a, b)| a.abs_diff(b).checked_add(1));
    let warning = (error.is_none() && !directives && expected != Some(words as u128)).then(|| format!(
        "file contains {words} words for {} ({} words); excess words are ignored and missing words leave memory unchanged",
        destination(),
        expected.map_or_else(|| "too many".to_string(), |count| count.to_string()),
    ));
    (ParsedMemoryWrites { runs, words }, warning, error)
}

fn valid_enum_word(load: &MemoryFileLoad, value: &BigUint, mask: &BigUint) -> bool {
    let Some(members) = &load.word_members else {
        return true;
    };
    let width = load.element_width;
    if width <= 64 {
        return celox_design::enum_word_chunks(value, mask, width)
            .next()
            .is_some_and(|word| members.contains(&word));
    }
    if matches!(load.addressing, MemoryFileAddressing::EnumRange { .. }) {
        let pattern: Vec<_> = celox_design::enum_word_chunks(value, mask, width).collect();
        return members
            .chunks_exact(pattern.len())
            .any(|entry| entry == pattern);
    }
    mask.bits() == 0 && u128::try_from(value).is_ok_and(|v| members.contains(&v))
}

/// Parse a memory file of `radix` (2 or 16) into writes of `width`-bit
/// words to a destination of `depth` words, starting at word `start_addr`.
pub fn parse_memory_write_runs(
    content: &str,
    radix: u32,
    width: usize,
    start_addr: usize,
    depth: usize,
) -> Result<ParsedMemoryWrites, MemoryFileError> {
    let (writes, error) = scan_memory_write_runs(content, radix, width, start_addr, depth);
    match error {
        Some(error) => Err(error),
        None => Ok(writes),
    }
}

/// [`parse_memory_write_runs`], which ends at the first error and returns
/// the writes before it with the error.
fn scan_memory_write_runs(
    content: &str,
    radix: u32,
    width: usize,
    start_addr: usize,
    depth: usize,
) -> (ParsedMemoryWrites, Option<MemoryFileError>) {
    let mut runs: Vec<InitialStateWriteRun> = Vec::new();
    let mut addr = 0usize;
    let mut words = 0usize;
    let mut error = None;
    for word_token in memory_tokens(content) {
        if let Some(address) = word_token.strip_prefix('@') {
            match usize::from_str_radix(address, 16) {
                Ok(address) => addr = address,
                Err(parse) => {
                    error = Some(MemoryFileError::syntax(format!(
                        "invalid address directive {word_token}: {parse}"
                    )));
                    break;
                }
            }
            continue;
        }
        let (value, mask) = match parse_memory_word(&word_token, radix, width) {
            Ok(word) => word,
            Err(word_error) => {
                error = Some(word_error);
                break;
            }
        };
        let Some(dst_addr) = start_addr.checked_add(addr) else {
            error = Some(MemoryFileError::destination(
                "address exceeds destination depth",
            ));
            break;
        };
        if dst_addr >= depth {
            error = Some(MemoryFileError::destination(format!(
                "address {dst_addr} exceeds destination depth {depth}"
            )));
            break;
        }

        let bit_offset = dst_addr * width;
        let value_bytes = biguint_to_fixed_le_bytes(&value, width);
        let mask_bytes = biguint_to_fixed_le_bytes(&mask, width);

        if let Some(last) = runs.last_mut()
            && last.bit_offset + last.bit_width == bit_offset
            && last.bit_offset % 8 == 0
            && last.bit_width % 8 == 0
            && width.is_multiple_of(8)
        {
            last.bit_width += width;
            last.value_bytes.extend(value_bytes);
            last.mask_bytes.extend(mask_bytes);
        } else {
            runs.push(InitialStateWriteRun {
                bit_offset,
                bit_width: width,
                value_bytes,
                mask_bytes,
            });
        }

        words += 1;
        let Some(next) = addr.checked_add(1) else {
            error = Some(MemoryFileError::destination(
                "address exceeds destination depth",
            ));
            break;
        };
        addr = next;
    }
    (ParsedMemoryWrites { runs, words }, error)
}

/// A word a memory file loads into an associative array: its address,
/// the index of the element it creates or replaces (IEEE 1800-2023 21.4.1).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MemoryFileWord {
    /// The index's bit pattern: a negative signed index is its two's
    /// complement.
    pub address: u64,
    pub value: BigUint,
    /// The bits of the word that are x or z.
    pub mask: BigUint,
}

/// The words a memory file of `radix` (2 or 16) loads into an associative
/// array whose index has `address_bits` bits (at most 64), signed when
/// `signed`, in file order, with the word-count warning and the error that
/// ended the load (IEEE 1800-2023 21.4.1). Loading starts at `start`, or at
/// address 0, and proceeds towards `finish`, or towards the end of the index
/// type; an `@` directive gives the address of the next word, the bit
/// pattern of an index, so `@fffffffe` is the `int` index -2, as Verilator
/// reads it. Given addresses bound the directives; without them a
/// directive may name any index. An address the index type cannot
/// represent is an error of the destination.
fn scan_memory_words(
    content: &str,
    radix: u32,
    width: usize,
    address_bits: u32,
    signed: bool,
    start: Option<i128>,
    finish: Option<i128>,
) -> (Vec<MemoryFileWord>, Option<String>, Option<MemoryFileError>) {
    let address_bits = address_bits.min(64);
    let (index_low, index_high): (i128, i128) = match (signed, address_bits) {
        (_, 0) => (0, 0),
        (true, bits) => (-(1i128 << (bits - 1)), (1i128 << (bits - 1)) - 1),
        (false, bits) => (0, (1i128 << bits) - 1),
    };
    // A finish address bounds the range, which starts at address 0 when no
    // start address is given; without one the words run to the end of the
    // index type.
    let open_ended = finish.is_none();
    let first = start.unwrap_or(0);
    let last = finish.unwrap_or(index_high);
    let mut words = Vec::new();
    if first < index_low || first > index_high || last < index_low || last > index_high {
        let error = MemoryFileError::destination(format!(
            "address range [{first}:{last}] is outside the index range [{index_low}:{index_high}]"
        ));
        return (words, None, Some(error));
    }
    let (low, high) = if start.is_some() || finish.is_some() {
        (first.min(last), first.max(last))
    } else {
        (index_low, index_high)
    };
    let step = if first <= last { 1 } else { -1 };
    let mut address = Some(first);
    let mut directives = false;
    let mut data_words = 0usize;
    let mut error = None;
    for token in memory_tokens(content) {
        if let Some(text) = token.strip_prefix('@') {
            directives = true;
            let Ok(pattern) = u128::from_str_radix(text, 16) else {
                error = Some(MemoryFileError::syntax(format!(
                    "invalid address directive {token}"
                )));
                break;
            };
            if pattern >> address_bits != 0 {
                error = Some(MemoryFileError::destination(format!(
                    "address directive {token} is wider than the {address_bits}-bit index"
                )));
                break;
            }
            let index = if signed && address_bits > 0 && pattern >> (address_bits - 1) & 1 == 1 {
                pattern as i128 - (1i128 << address_bits)
            } else {
                pattern as i128
            };
            if index < low || index > high {
                error = Some(MemoryFileError::destination(format!(
                    "address {index} is outside the range [{low}:{high}]"
                )));
                break;
            }
            address = Some(index);
            continue;
        }
        let (value, mask) = match parse_memory_word(&token, radix, width) {
            Ok(word) => word,
            Err(word_error) => {
                error = Some(word_error);
                break;
            }
        };
        data_words += 1;
        // Without a finish address the words run to the end of the index
        // type: an address past it is no index of the destination.
        if open_ended
            && let Some(index) = address
            && (index < index_low || index > index_high)
        {
            error = Some(MemoryFileError::destination(format!(
                "address {index} is outside the index range [{index_low}:{index_high}]"
            )));
            break;
        }
        // Words past the end of the range are not loaded.
        if let Some(index) = address.filter(|index| (low..=high).contains(index)) {
            // The index's bit pattern, of its width.
            let pattern = (index as u64) & (u64::MAX >> (64 - address_bits.max(1)));
            words.push(MemoryFileWord {
                address: pattern,
                value,
                mask,
            });
            address = index.checked_add(step);
        }
    }
    // With a finish address and no directives, the file gives one word per
    // address of the range; a different count is a warning, as for a
    // ranged load.
    let expected = first.abs_diff(last) + 1;
    let warning = (error.is_none()
        && !open_ended
        && !directives
        && expected != data_words as u128)
        .then(|| {
            format!(
                "file contains {data_words} words for requested range [{first}:{last}] ({expected} words); excess words are ignored and missing words leave memory unchanged"
            )
        });
    (words, warning, error)
}

/// The constant parameters of `load` as compiled code passes them to the
/// heap's memory-file reader (see [`lowering`]).
///
/// The call's location stays out of the code, whose report sites carry it.
pub fn encode_descriptor(load: &MemoryFileLoad) -> Vec<u8> {
    let load = MemoryFileLoad {
        location: None,
        ..load.clone()
    };
    serde_json::to_vec(&load).expect("a memory file load serializes")
}

/// The load [`encode_descriptor`] encoded, reading `file` instead of the
/// file it names, from `range.0` toward `range.1` when given.
pub fn decode_descriptor(
    descriptor: &[u8],
    file: &[u8],
    range: Option<(i64, i64)>,
) -> Option<MemoryFileLoad> {
    let mut load: MemoryFileLoad = serde_json::from_slice(descriptor).ok()?;
    load.file = String::from_utf8_lossy(file).into_owned();
    // The run-time addresses of an associative load replace those the call
    // gives; an unsigned 64-bit index holds addresses an `i64` holds as
    // negative ones.
    if let (
        Some((start, finish)),
        MemoryFileAddressing::Associative {
            address_bits,
            signed,
            start: s,
            finish: f,
        },
    ) = (range, &mut load.addressing)
    {
        let address = |value: i64| {
            if !*signed && *address_bits >= 64 {
                i128::from(value as u64)
            } else {
                i128::from(value)
            }
        };
        if s.is_some() {
            *s = Some(address(start));
        }
        if f.is_some() {
            *f = Some(address(finish));
        }
    }
    if let (
        Some((start, finish)),
        MemoryFileAddressing::Range {
            start: s,
            finish: f,
            ..
        }
        | MemoryFileAddressing::EnumRange {
            start: s,
            finish: f,
            ..
        },
    ) = (range, &mut load.addressing)
    {
        (*s, *f) = (start.into(), finish.into());
    }
    if let (
        Some((start, finish)),
        MemoryFileAddressing::Sequence {
            start: s,
            finish: f,
            ..
        },
    ) = (range, &mut load.addressing)
    {
        if s.is_some() {
            *s = Some(start.into());
        }
        if f.is_some() {
            *f = Some(finish.into());
        }
    }
    Some(load)
}

/// What a [`MemoryFileLoad`] does when it runs: the words it writes, at
/// their bits in the destination, and its messages.
#[derive(Debug, Default)]
pub struct MemoryLoad {
    pub runs: Vec<InitialStateWriteRun>,
    /// A file without address directives whose number of words differs from
    /// the range (IEEE 1800-2023 21.4).
    pub warning: Option<String>,
    /// The error that terminated the load; `runs` holds the words loaded
    /// before it (IEEE 1800-2023 21.4).
    pub error: Option<String>,
    /// The words of a load into an associative array, by address, in file
    /// order: such a load has no `runs`.
    pub keyed: Vec<MemoryFileWord>,
}

/// The paths `load` looks for its file at, in order: a relative name in
/// its base directory, then in the working directory.
pub fn memory_file_candidates(load: &MemoryFileLoad) -> Vec<PathBuf> {
    let file = Path::new(&load.file);
    let mut candidates = Vec::new();
    if !file.is_absolute()
        && let Some(base) = &load.base
    {
        candidates.push(Path::new(base).join(file));
    }
    candidates.push(file.to_path_buf());
    candidates
}

/// Run `load`, reading its file through `read`.
pub fn load_memory_file(
    load: &MemoryFileLoad,
    mut read: impl FnMut(&Path) -> std::io::Result<String>,
) -> MemoryLoad {
    let task = load.task();
    if let Some(error) = invalid_memory_range(load, task) {
        return error;
    }
    // The first candidate that exists; a failure names the first one.
    let candidates = memory_file_candidates(load);
    let mut first_error = None;
    let mut found = None;
    for candidate in &candidates {
        match read(candidate) {
            Ok(content) => {
                found = Some((candidate, content));
                break;
            }
            Err(error) => {
                let missing = error.kind() == std::io::ErrorKind::NotFound;
                first_error.get_or_insert((candidate, error));
                if !missing {
                    break;
                }
            }
        }
    }
    let Some((path, content)) = found else {
        let (path, error) = first_error.expect("a memory file has a candidate path");
        return MemoryLoad {
            error: Some(format!(
                "{task}: failed to read {}: {error}",
                path.display()
            )),
            ..MemoryLoad::default()
        };
    };
    parse_memory_content(load, task, &path.display().to_string(), &content)
}

/// Load literal memory words into the specified address range (Annex D.14).
pub fn load_memory_text(load: &MemoryFileLoad, task: &str, text: &str) -> MemoryLoad {
    if let Some(error) = invalid_memory_range(load, task) {
        return error;
    }
    parse_memory_content(load, task, "string literal data", text)
}

fn invalid_memory_range(load: &MemoryFileLoad, task: &str) -> Option<MemoryLoad> {
    if let MemoryFileAddressing::Sequence { start, finish, .. } = load.addressing
        && (start.is_some() || finish.is_some())
    {
        return Some(MemoryLoad {
            error: Some(format!("{task}: address is outside the empty destination")),
            ..Default::default()
        });
    }
    // The addresses the range of the call names must be the array's.
    if let MemoryFileAddressing::Range {
        left,
        right,
        start,
        finish,
    }
    | MemoryFileAddressing::EnumRange {
        left,
        right,
        start,
        finish,
        ..
    } = load.addressing
    {
        let (low, high) = (left.min(right), left.max(right));
        if start < low || start > high || finish < low || finish > high {
            return Some(MemoryLoad {
                error: Some(format!(
                    "{task}: address range [{start}:{finish}] is outside the destination range [{low}:{high}]"
                )),
                ..MemoryLoad::default()
            });
        }
    }
    None
}

fn parse_memory_content(
    load: &MemoryFileLoad,
    task: &str,
    source: &str,
    content: &str,
) -> MemoryLoad {
    let width = load.element_width;
    let (runs, warning, error) = match load.addressing {
        MemoryFileAddressing::Range {
            left,
            start,
            finish,
            ..
        }
        | MemoryFileAddressing::EnumRange {
            left,
            start,
            finish,
            ..
        } => {
            let (writes, warning, error) = scan_memory_range(
                content,
                load.radix,
                width,
                Some((start, finish)),
                Some(load),
            );
            // Offsets count from the lowest address read; the destination
            // places a word by its distance from the left bound.
            let low = start.min(finish);
            let mut runs = Vec::with_capacity(writes.runs.len());
            for mut run in writes.runs {
                let index = low + (run.bit_offset / width.max(1)) as i128;
                run.bit_offset =
                    usize::try_from(index.abs_diff(left)).unwrap_or(usize::MAX) * width;
                runs.push(run);
            }
            (runs, warning, error)
        }
        MemoryFileAddressing::Sequence { .. } => {
            // Nonempty sequences have already resolved to a Range at execution.
            let (writes, warning, error) =
                scan_memory_range(content, load.radix, width, None, None);
            (writes.runs, warning, error)
        }
        MemoryFileAddressing::Offset { start, depth } => {
            let (writes, error) = scan_memory_write_runs(content, load.radix, width, start, depth);
            (writes.runs, None, error)
        }
        MemoryFileAddressing::Associative {
            address_bits,
            signed,
            start,
            finish,
        } => {
            let (mut words, warning, mut error) = scan_memory_words(
                content,
                load.radix,
                width,
                address_bits,
                signed,
                start,
                finish,
            );
            // An address that is not a member of the enumerated index type
            // names no element, and a word that is not a member of the
            // enumerated element type is no value of one (6.19): the load
            // ends before it.
            let foreign = words.iter().position(|word| {
                load.index_members
                    .as_ref()
                    .is_some_and(|members| !members.contains(&u128::from(word.address)))
                    || !valid_enum_word(load, &word.value, &word.mask)
            });
            if let Some(position) = foreign {
                let word = &words[position];
                let index_foreign = load
                    .index_members
                    .as_ref()
                    .is_some_and(|members| !members.contains(&u128::from(word.address)));
                error = Some(MemoryFileError::destination(if index_foreign {
                    format!(
                        "address {} is not a member of the enum index type",
                        word.address
                    )
                } else {
                    format!(
                        "value {} is not a member of the enum element type",
                        word.value
                    )
                }));
                words.truncate(position);
            }
            return MemoryLoad {
                warning: warning.map(|detail| format!("{task} reading {source}: {detail}")),
                error: error.map(|error| format!("{task} reading {source}: {}", error.message)),
                keyed: words,
                ..MemoryLoad::default()
            };
        }
    };
    MemoryLoad {
        keyed: Vec::new(),
        runs,
        warning: warning.map(|detail| format!("{task} reading {source}: {detail}")),
        error: error.map(|error| format!("{task} reading {source}: {}", error.message)),
    }
}

pub fn biguint_to_fixed_le_bytes(value: &BigUint, width: usize) -> Vec<u8> {
    let byte_len = width.div_ceil(8);
    let mut out = vec![0; byte_len];
    let src = value.to_bytes_le();
    let copy_len = src.len().min(byte_len);
    out[..copy_len].copy_from_slice(&src[..copy_len]);
    if !width.is_multiple_of(8) && !out.is_empty() {
        let keep = (1u8 << (width % 8)) - 1;
        *out.last_mut().unwrap() &= keep;
    }
    out
}

fn memory_tokens(content: &str) -> Vec<String> {
    let mut out = String::with_capacity(content.len());
    let bytes = content.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'/' && i + 1 < bytes.len() {
            match bytes[i + 1] {
                b'/' => {
                    i += 2;
                    while i < bytes.len() && bytes[i] != b'\n' {
                        i += 1;
                    }
                    out.push(' ');
                    continue;
                }
                b'*' => {
                    i += 2;
                    while i + 1 < bytes.len() && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                        i += 1;
                    }
                    i = (i + 2).min(bytes.len());
                    out.push(' ');
                    continue;
                }
                _ => {}
            }
        }
        out.push(bytes[i] as char);
        i += 1;
    }
    out.split_whitespace()
        .map(|token| token.replace('_', ""))
        .filter(|token| !token.is_empty())
        .collect()
}

fn parse_memory_word(
    token: &str,
    radix: u32,
    width: usize,
) -> Result<(BigUint, BigUint), MemoryFileError> {
    let bits_per_digit = match radix {
        2 => 1,
        16 => 4,
        _ => {
            return Err(MemoryFileError::syntax(format!(
                "unsupported memory file radix {radix}"
            )));
        }
    };
    let mut value = BigUint::default();
    let mut mask = BigUint::default();
    for ch in token.chars() {
        value <<= bits_per_digit;
        mask <<= bits_per_digit;
        match ch {
            '0'..='9' | 'a'..='f' | 'A'..='F' => {
                let Some(digit) = ch.to_digit(radix) else {
                    return Err(invalid_memory_word(token));
                };
                value |= BigUint::from(digit);
            }
            // Four-state bits are `(value, mask)`: X is `(1, 1)` and Z is
            // `(0, 1)`. `?` is another way of writing Z (IEEE 1800-2023
            // 5.7.1).
            'x' | 'X' => {
                let unknown = (BigUint::from(1u8) << bits_per_digit) - BigUint::from(1u8);
                value |= &unknown;
                mask |= unknown;
            }
            'z' | 'Z' | '?' => {
                mask |= (BigUint::from(1u8) << bits_per_digit) - BigUint::from(1u8);
            }
            _ => return Err(invalid_memory_word(token)),
        }
    }

    if width == 0 {
        return Ok((BigUint::default(), BigUint::default()));
    }
    let keep = (BigUint::from(1u8) << width) - BigUint::from(1u8);
    Ok((value & &keep, mask & keep))
}

fn invalid_memory_word(token: &str) -> MemoryFileError {
    MemoryFileError::syntax(format!("invalid data token {token}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ranged_loads_follow_direction_and_absolute_directives() {
        for (start, finish, content, expected) in [
            (3, 1, "a b c", vec![(16, 10), (8, 11), (0, 12)]),
            (1, 3, "a @2 b c", vec![(0, 10), (8, 11), (16, 12)]),
            (3, 1, "@2 b c", vec![(8, 11), (0, 12)]),
            (-2, 0, "a b c", vec![(0, 10), (8, 11), (16, 12)]),
        ] {
            let parsed = parse_memory_range(content, 16, 8, start, finish).unwrap();
            assert!(parsed.warning.is_none());
            let actual = parsed
                .writes
                .runs
                .iter()
                .map(|run| (run.bit_offset, run.value_bytes[0]))
                .collect::<Vec<_>>();
            assert_eq!(actual, expected);
        }
    }

    /// A relative name is looked up in the base directory first, then in
    /// the working directory; a failure names the first place.
    #[test]
    fn loads_look_up_relative_names_in_the_base_directory_first() {
        let load = |base: Option<&str>| MemoryFileLoad {
            radix: 16,
            file: "test/boot.hex".to_string(),
            base: base.map(str::to_string),
            base_key: None,
            element_width: 8,
            addressing: MemoryFileAddressing::Offset { start: 0, depth: 2 },
            location: None,
            index_members: None,
            word_members: None,
        };
        let files = |present: &'static [(&'static str, &'static str)]| {
            move |path: &Path| {
                present
                    .iter()
                    .find(|(name, _)| Path::new(name) == path)
                    .map(|(_, content)| content.to_string())
                    .ok_or_else(|| std::io::Error::from(std::io::ErrorKind::NotFound))
            }
        };
        let first = |loaded: MemoryLoad| loaded.runs.first().map(|run| run.value_bytes[0]);
        let both = &[("tb/test/boot.hex", "11"), ("test/boot.hex", "22")];
        assert_eq!(
            first(load_memory_file(&load(Some("tb")), files(both))),
            Some(0x11)
        );
        let root = &[("test/boot.hex", "22")];
        assert_eq!(
            first(load_memory_file(&load(Some("tb")), files(root))),
            Some(0x22)
        );
        assert_eq!(
            first(load_memory_file(&load(None), files(both))),
            Some(0x22)
        );
        let missing = load_memory_file(&load(Some("tb")), files(&[]));
        let error = missing.error.unwrap();
        assert!(error.contains("failed to read tb/test/boot.hex"), "{error}");
    }

    /// An associative load reads a file address as the index's bit pattern,
    /// bounds the directives by the addresses the call gives, and ends at
    /// the first error, keeping the words before it.
    #[test]
    fn associative_loads_read_addresses_as_index_patterns() {
        let addresses = |content: &str, signed, start, finish| {
            let (words, warning, error) =
                scan_memory_words(content, 16, 8, 16, signed, start, finish);
            (
                words.iter().map(|word| word.address).collect::<Vec<_>>(),
                warning.is_some(),
                error.map(|error| error.message),
            )
        };
        assert_eq!(
            addresses("1 @fffe 2 3", true, None, None),
            (vec![0, 0xfffe, 0xffff], false, None)
        );
        let (words, _, error) = addresses("@7fff 1 2", true, None, None);
        assert_eq!(words, [0x7fff]);
        assert!(error.unwrap().contains("outside the index range"));
        let (words, _, error) = addresses("1 @fffe 2", true, Some(0), Some(3));
        assert_eq!(words, [0]);
        assert!(error.unwrap().contains("outside the range [0:3]"));
        let (_, _, error) = addresses("@10000 1", false, None, None);
        assert!(error.unwrap().contains("wider than the 16-bit index"));
        // A finish address alone bounds the range from 0.
        assert_eq!(
            addresses("1 2", false, None, Some(3)),
            (vec![0, 1], true, None)
        );
        assert_eq!(
            addresses("1 2", false, Some(3), None),
            (vec![3, 4], false, None)
        );
        assert_eq!(
            addresses("1 2 3", false, Some(5), Some(4)),
            (vec![5, 4], true, None)
        );
    }

    /// An error terminates a load and keeps the words before it.
    #[test]
    fn errors_keep_the_words_loaded_before_them() {
        let load = MemoryFileLoad {
            radix: 16,
            file: "m.hex".to_string(),
            base: None,
            base_key: None,
            element_width: 8,
            addressing: MemoryFileAddressing::Range {
                left: 0,
                right: 3,
                start: 0,
                finish: 3,
            },
            location: None,
            index_members: None,
            word_members: None,
        };
        let loaded = load_memory_file(&load, |_| Ok("aa bb g cc".to_string()));
        let words: Vec<_> = loaded
            .runs
            .iter()
            .map(|run| (run.bit_offset, run.value_bytes[0]))
            .collect();
        assert_eq!(words, [(0, 0xaa), (8, 0xbb)]);
        assert!(loaded.error.unwrap().contains("invalid data token g"));
        assert!(loaded.warning.is_none());
    }

    #[test]
    fn mismatched_counts_warn_and_preserve_only_available_range_words() {
        for (content, loaded) in [("a", 1), ("a b c d", 2)] {
            let parsed = parse_memory_range(content, 16, 8, 3, 2).unwrap();
            assert!(
                parsed
                    .warning
                    .as_deref()
                    .unwrap()
                    .contains("requested range [3:2]")
            );
            assert_eq!(parsed.writes.runs.len(), loaded);
        }
        // Address directives are checked even if no following word exists.
        for content in ["@4", "@1 a", "a b @4"] {
            let error = parse_memory_range(content, 16, 8, 3, 2).err().unwrap();
            assert!(error.at_destination);
            assert!(error.message.contains("requested range [3:2]"));
            assert!(!error.message.contains("depth"));
        }
        assert!(parse_memory_range("g", 16, 8, 3, 2).is_err());
        assert!(parse_memory_range("2", 2, 8, 3, 2).is_err());
    }
}
