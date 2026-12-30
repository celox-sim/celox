//! Pure SystemVerilog formatting (`$sformatf` / IEEE 1800-2023 21.3.3),
//! shared by both the host `Simulator` and the host-runtime-free
//! `TimedInterpExecutor`.

use celox_design::{
    DisplaySizing, FloatPrecision, HostRequestSite, RuntimeEventKind, RuntimeEventSite, ValueKind,
};
use celox_runtime::Halt;
use num_bigint::BigUint;

use crate::backend::SimBackend;
use crate::ir::SignalSlot;
use crate::simulator::runtime_events::{
    RuntimeEventArgValue, RuntimeFormatContext, TimeFormat, render_formatted_message,
    runtime_event_words_to_biguint,
};

/// Execute a `$sformatf` host request (IEEE 1800-2023 21.3.3) against any
/// [`SimBackend`].
pub(crate) fn run_format_request<B: SimBackend>(
    backend: &mut B,
    site: &HostRequestSite<SignalSlot>,
    process_scope: Option<String>,
    timestamp: u64,
) -> Result<(), Halt> {
    let values: Vec<_> = site
        .args
        .iter()
        .map(|arg| {
            if arg.id.is_4state {
                backend.get_four_state(arg.id)
            } else {
                (backend.get(arg.id), BigUint::default())
            }
        })
        .collect();
    let message = format_message(site, &values, process_scope, timestamp, backend.heap());
    let handle = format_result(backend.heap_mut(), site.results[0].value_kind, &message);
    backend.set(site.results[0].id, handle);
    Ok(())
}

/// Keep all rendered bytes when the task writes an integral or byte array.
pub(crate) fn format_result(heap: &mut celox_heap::Heap, kind: ValueKind, message: &[u8]) -> u32 {
    if kind == ValueKind::ObjRef {
        heap.byte_sequence(message)
    } else {
        heap.intern(message)
    }
}

/// Resolve the lexical scope of a formatted input or output call under its instance.
pub(crate) fn hierarchical_scope(
    scope: Option<&celox_design::FormatScope>,
    process_scope: Option<String>,
) -> Option<String> {
    match scope {
        Some(celox_design::FormatScope::Absolute(name)) => Some(name.clone()),
        Some(celox_design::FormatScope::Relative(path)) => Some(match process_scope {
            Some(instance) => format!("{instance}.{path}"),
            None => path.clone(),
        }),
        None => process_scope,
    }
}

/// The text `$sformatf` request `site` makes of the values of its arguments
/// (`values`, value and unknown planes), in a process whose `%m` names
/// `process_scope`, at `timestamp`: what `$write` prints for the same format
/// and arguments (IEEE 1800-2023 21.3.3).
pub(crate) fn format_message(
    site: &HostRequestSite<SignalSlot>,
    values: &[(BigUint, BigUint)],
    process_scope: Option<String>,
    timestamp: u64,
    heap: &celox_heap::Heap,
) -> Vec<u8> {
    let mut args: Vec<_> = site
        .args
        .iter()
        .zip(values)
        .map(|(arg, (value, mask))| {
            let mut value = RuntimeEventArgValue {
                values: value.to_u64_digits(),
                masks: mask.to_u64_digits(),
                width: arg.width,
                signed: arg.signed,
                is_string: false,
                float_precision: arg.float_precision,
                handle: arg.value_kind == ValueKind::StrRef,
            };
            value.resolve_handle(heap);
            value
        })
        .collect();
    // The format of `%t` the design's `$timeformat` calls set when the call
    // ran, its last argument.
    let has_time_format = site
        .strings
        .get(1)
        .is_some_and(|text| text == celox_design::TIME_FORMAT_ARGUMENT);
    let time_format = if has_time_format {
        args.pop()
            .map_or_else(TimeFormat::default, |format| TimeFormat::of(&format))
    } else {
        TimeFormat::default()
    };
    let template = if site.operation == 0 {
        site.strings[0].clone().into_bytes()
    } else {
        // A run-time format is the text of its value: the bytes of a string,
        // or of an integral value without its NUL bytes, unknown bits reading
        // as zero. Bytes that are not UTF-8 stay as they are.
        let format = args.remove(0);
        let bytes = runtime_event_words_to_biguint(&format.values, format.width)
            .to_bytes_be()
            .into_iter()
            .filter(|&byte| byte != 0)
            .collect::<Vec<_>>();
        let ticks_per_unit = site.strings[0].parse::<u64>().unwrap_or(1);
        prepare_runtime_arguments(
            &String::from_utf8_lossy(&bytes),
            &mut args,
            ticks_per_unit,
            &site.strings[1 + usize::from(has_time_format)..],
        );
        bytes
    };
    // A run-time format's `%m` names the scope of the call: a named block,
    // generate block or subroutine under the instance that runs it, or a
    // scope of a package or the compilation unit.
    let scope = hierarchical_scope(site.scope.as_ref(), process_scope);
    let format = RuntimeEventSite {
        kind: RuntimeEventKind::Write,
        template: None,
        sizing: DisplaySizing::Ieee,
        scope,
        location: None,
        assertion: None,
        deferred: None,
        timestamp_arg: false,
        time_format_arg: false,
        arg_widths: Vec::new(),
        arg_signed: Vec::new(),
        arg_is_string: Vec::new(),
        arg_float_precision: Vec::new(),
        arg_is_handle: Vec::new(),
        home: None,
    };
    render_bytes(
        &template,
        format,
        &args,
        RuntimeFormatContext {
            tb_time: Some(timestamp),
            ..Default::default()
        },
        &time_format,
    )
}

/// Conversions that consume an argument, for both preparation and rendering.
const CONVERSIONS: &str = "bBoOhHxXdDiIcCsStTeEfFgGpPvVuUzZ";

/// What `$write` prints for `template` and `args`. Text outside conversions
/// is copied byte for byte, and each conversion, which is ASCII, is rendered
/// as `$display` renders it.
fn render_bytes(
    template: &[u8],
    mut site: RuntimeEventSite,
    args: &[RuntimeEventArgValue],
    ctx: RuntimeFormatContext<'_>,
    time_format: &TimeFormat,
) -> Vec<u8> {
    let mut out = Vec::with_capacity(template.len());
    let mut position = 0;
    let mut index = 0;
    while position < template.len() {
        if template[position] != b'%' {
            let end = template[position..]
                .iter()
                .position(|&byte| byte == b'%')
                .map_or(template.len(), |offset| position + offset);
            out.extend_from_slice(&template[position..end]);
            position = end;
            continue;
        }
        // The flags, width and precision `FieldSpec::parse` reads, then the
        // conversion character.
        let start = position;
        position += 1;
        while template
            .get(position)
            .is_some_and(|byte| b"-+ #0".contains(byte))
        {
            position += 1;
        }
        while template.get(position).is_some_and(u8::is_ascii_digit) {
            position += 1;
        }
        if template.get(position) == Some(&b'.') {
            position += 1;
            while template.get(position).is_some_and(u8::is_ascii_digit) {
                position += 1;
            }
        }
        let spec = template.get(position).copied();
        if spec.is_some_and(|spec| !spec.is_ascii()) {
            // An unknown conversion prints `%` and its character, as
            // `$display` prints one.
            out.push(b'%');
            continue;
        }
        if spec.is_some() {
            position += 1;
        }
        // A conversion without its character converts an argument as `%d`.
        let converts = spec.is_none_or(|spec| CONVERSIONS.as_bytes().contains(&spec));
        site.template = Some(
            String::from_utf8(template[start..position].to_vec()).expect("a conversion is ASCII"),
        );
        out.extend(render_formatted_message(
            &site,
            args.get(index..).unwrap_or_default(),
            ctx,
            time_format,
        ));
        if converts {
            index += 1;
        }
    }
    out
}

/// A run-time template decides which arguments need strength or time
/// conversion. A scalar net has both its ordinary value and its strength
/// range, the latter appended after the visible arguments in argument
/// order. Only `%v` uses the range (IEEE 1800-2023 21.2.1.4).
fn prepare_runtime_arguments(
    template: &str,
    args: &mut Vec<RuntimeEventArgValue>,
    ticks_per_unit: u64,
    strength_indices: &[String],
) {
    if ticks_per_unit == 1 && strength_indices.is_empty() && !template.contains(['v', 'V']) {
        return;
    }
    let visible = args.len().saturating_sub(strength_indices.len());
    let (values, ranges) = args.split_at_mut(visible);
    let mut strengths = strength_indices
        .iter()
        .zip(ranges)
        .filter_map(|(index, range)| Some((index.parse::<usize>().ok()?, range)))
        .peekable();
    let mut chars = template.chars().peekable();
    let mut index = 0;
    while let Some(ch) = chars.next() {
        if ch != '%' {
            continue;
        }
        while chars
            .next_if(|ch| matches!(ch, '-' | '+' | ' ' | '#' | '0'))
            .is_some()
        {}
        while chars.next_if(char::is_ascii_digit).is_some() {}
        if chars.next_if_eq(&'.').is_some() {
            while chars.next_if(char::is_ascii_digit).is_some() {}
        }
        let Some(spec) = chars.next() else {
            break;
        };
        if !CONVERSIONS.contains(spec) {
            continue;
        }
        let Some(arg) = values.get_mut(index) else {
            break;
        };
        let strength = strengths.next_if(|(position, _)| *position == index);
        match (spec, strength) {
            ('v' | 'V', Some((_, range))) => std::mem::swap(arg, range),
            ('v' | 'V', None) if arg.width > 1 => default_strengths(arg),
            ('t' | 'T', _) if ticks_per_unit != 1 => scale_time_argument(arg, ticks_per_unit),
            _ => {}
        }
        index += 1;
    }
    args.truncate(visible);
}

/// A run-time template may select %v for an ordinary packed vector.
/// Do not mistake its unconverted bits for encoded range bytes.
fn default_strengths(arg: &mut RuntimeEventArgValue) {
    let mut ranges = vec![0u64; arg.width.div_ceil(8)];
    for bit in 0..arg.width {
        let set = |words: &[u64]| {
            words
                .get(bit / 64)
                .is_some_and(|w| w & (1 << (bit % 64)) != 0)
        };
        let range = match (set(&arg.masks), set(&arg.values)) {
            (false, false) => 0x11, // St0
            (false, true) => 0xee,  // St1
            (true, false) => 0x87,  // HiZ
            (true, true) => 0xe1,   // StX
        };
        ranges[bit / 8] |= range << ((bit % 8) * 8);
    }
    arg.width *= 8;
    arg.values = ranges;
    arg.masks.clear();
}

/// Scale to simulation time units as the analyzer does for a literal
/// format, by a signed 64-bit factor (IEEE 1800-2023 11.6.1, 20.4.3).
fn scale_time_argument(arg: &mut RuntimeEventArgValue, ticks_per_unit: u64) {
    let bits = runtime_event_words_to_biguint(&arg.values, arg.width);
    match arg.float_precision {
        Some(FloatPrecision::F64) => {
            let value = f64::from_bits(bits.iter_u64_digits().next().unwrap_or(0));
            arg.values = vec![(value * ticks_per_unit as f64).to_bits()];
        }
        Some(FloatPrecision::F32) => {
            let value = f32::from_bits(bits.iter_u32_digits().next().unwrap_or(0));
            arg.values = vec![u64::from((value * ticks_per_unit as f32).to_bits())];
        }
        None => {
            // The product has the larger width of its operands and is signed
            // only if the value is (11.8.1); an unknown bit makes it unknown.
            let width = arg.width.max(64);
            let modulus = BigUint::from(1u8) << width;
            let mask = runtime_event_words_to_biguint(&arg.masks, arg.width);
            if mask.bits() > 0 {
                arg.values = vec![0; width.div_ceil(64)];
                arg.masks = (&modulus - 1u8).to_u64_digits();
            } else {
                let negative = arg.signed && arg.width > 0 && bits.bit(arg.width as u64 - 1);
                let extended = if negative {
                    bits + (&modulus - (BigUint::from(1u8) << arg.width))
                } else {
                    bits
                };
                arg.values = ((extended * ticks_per_unit) % &modulus).to_u64_digits();
                arg.masks = Vec::new();
            }
            arg.width = width;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn runtime_strength_conversions_consume_only_the_named_operands() {
        let arg = |value, width| RuntimeEventArgValue {
            values: vec![value],
            masks: vec![],
            width,
            signed: false,
            is_string: false,
            float_precision: None,
            handle: false,
        };
        let mut args = vec![
            arg(0, 1),
            arg(42, 32),
            arg(1, 1),
            arg(3, 32),
            arg(1, 1),
            arg(0x11, 8),
            arg(0xdd, 8),
            arg(0xe1, 8),
        ];
        prepare_runtime_arguments(
            "%%v %b %0d %m %V %0t %v",
            &mut args,
            10,
            &["0".into(), "2".into(), "4".into()],
        );
        let actual: Vec<_> = args.iter().map(|a| (a.values[0], a.width)).collect();
        assert_eq!(actual, [(0, 1), (42, 32), (0xdd, 8), (30, 64), (0xe1, 8)]);
    }
}
