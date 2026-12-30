//! Pure, host-runtime-free SystemVerilog host requests (`$test$plusargs`,
//! `$value$plusargs`, `$dist_*`, and `$sscanf`), shared by both the host
//! `Simulator` and `TimedInterpExecutor`.

use celox_design::{HostRequestSite, ValueKind};
use celox_runtime::distribution::Distribution;
use celox_runtime::plusargs::Plusargs;
use celox_runtime::scan::{Destination, Outcome, ScannedValue, SliceInput, Target, TimeConversion};
use celox_runtime::{Halt, SimulatorErrorCode};
use num_bigint::BigUint;
use num_traits::{ToPrimitive, Zero};

use crate::backend::SimBackend;
use crate::ir::SignalSlot;
use crate::simulator::format::hierarchical_scope;
use crate::simulator::runtime_events::TimeFormat;

pub(crate) fn run_plusargs_request<B: SimBackend>(
    backend: &mut B,
    plusargs: &Plusargs,
    site: &HostRequestSite<SignalSlot>,
) -> Result<(), Halt> {
    let query_signal = site.args[0].id;
    let (query_value, query_mask) = backend.get_four_state(query_signal);
    if query_mask != BigUint::default() {
        return Err(Halt::Error(SimulatorErrorCode::Runtime {
            message: "plusargs query contains X or Z bits".into(),
            signals: Vec::new(),
        }));
    }
    let packed;
    let query = if site.args[0].value_kind == ValueKind::StrRef {
        let handle = query_value.to_u32_digits().first().copied().unwrap_or(0);
        backend.heap().string(handle)
    } else {
        packed = query_value.to_bytes_be();
        &packed
    };
    // A query variable ignores leading nulls (IEEE 1800-2023 21.6).
    let query = query
        .iter()
        .position(|byte| *byte != 0)
        .map_or(&[][..], |start| &query[start..]);
    let matched = if site.operation == 0 {
        plusargs.test(query)
    } else if site.results[1].value_kind == ValueKind::StrRef {
        let text = plusargs.text(query).map_err(|message| {
            Halt::Error(SimulatorErrorCode::Runtime {
                message,
                signals: Vec::new(),
            })
        })?;
        match text {
            Some(text) => {
                let text = text.to_vec();
                let handle = backend.heap_mut().intern(&text);
                backend.set(site.results[1].id, handle);
                true
            }
            None => false,
        }
    } else {
        let target = site.results[1].id;
        match plusargs
            .numeric_value(query, target.width, site.results[1].float_precision)
            .map_err(|message| {
                Halt::Error(SimulatorErrorCode::Runtime {
                    message,
                    signals: Vec::new(),
                })
            })? {
            Some((value, mask)) => {
                if backend.layout().four_state && target.is_4state {
                    backend.set_four_state(target, value, mask);
                } else {
                    let width_mask = (BigUint::from(1u8) << target.width) - BigUint::from(1u8);
                    backend.set_wide(target, value & (&width_mask ^ (mask & &width_mask)));
                }
                true
            }
            None => false,
        }
    };
    backend.set_wide(site.results[0].id, BigUint::from(u8::from(matched)));
    Ok(())
}

pub(crate) fn run_distribution_request<B: SimBackend>(
    backend: &mut B,
    site: &HostRequestSite<SignalSlot>,
) -> Result<(), Halt> {
    let error = |message| {
        Halt::Error(SimulatorErrorCode::Runtime {
            message,
            signals: Vec::new(),
        })
    };
    let distribution = Distribution::from_code(site.operation)
        .ok_or_else(|| error("invalid distribution operation".into()))?;
    let values: Vec<i32> = site
        .args
        .iter()
        .map(|arg| {
            let (value, mask) = backend.get_four_state(arg.id);
            // The reference integer arithmetic has no X/Z representation;
            // coerce each unknown bit to zero, as for integral random seeds.
            let known = value & (BigUint::from(u32::MAX) ^ mask);
            known.to_u32_digits().first().copied().unwrap_or(0) as i32
        })
        .collect();
    let mut seed = values[0];
    let value = distribution
        .sample(&mut seed, &values[1..])
        .map_err(error)?;
    backend.set_wide(site.results[0].id, BigUint::from(value as u32));
    backend.set_wide(site.results[1].id, BigUint::from(seed as u32));
    Ok(())
}

fn packed_bytes(value: BigUint, width: usize) -> Vec<u8> {
    let bytes = value.to_bytes_be();
    let size = width.div_ceil(8);
    let mut result = vec![0; size.saturating_sub(bytes.len())];
    result.extend(bytes);
    result
}

fn trim_packed_padding(bytes: &[u8]) -> &[u8] {
    bytes
        .iter()
        .position(|byte| *byte != 0)
        .map_or(&[], |index| &bytes[index..])
}

/// Execute `$sscanf` (`site.operation == 0`) or delegate `$fscanf`
/// (`site.operation != 0`) to `scan_file`.
pub(crate) fn run_scan_request<B: SimBackend>(
    backend: &mut B,
    site: &HostRequestSite<SignalSlot>,
    process_scope: impl FnOnce() -> Option<String>,
    scan_file: impl FnOnce(
        &mut B,
        u32,
        &[u8],
        &[Target],
        Option<&str>,
        TimeConversion,
    ) -> Result<Outcome<ScannedValue>, String>,
) -> Result<(), Halt> {
    let error = |message| {
        Halt::Error(SimulatorErrorCode::Runtime {
            message,
            signals: Vec::new(),
        })
    };
    let (source, source_mask) = backend.get_four_state(site.args[0].id);
    let (format, format_mask) = backend.get_four_state(site.args[1].id);
    let mut count = -1i32;
    if source_mask.is_zero() && format_mask.is_zero() {
        // IEEE 1800-2023 21.3.4.3 permits both packed and string
        // source/format expressions. String values are heap handles.
        let format = if site.args[1].value_kind == ValueKind::StrRef {
            backend
                .heap()
                .string(format.to_u32().unwrap_or_default())
                .to_vec()
        } else {
            packed_bytes(format, site.args[1].width)
        };
        let format = if site.args[1].value_kind == ValueKind::StrRef {
            format.as_slice()
        } else {
            trim_packed_padding(&format)
        };
        let destinations = site.results[1..]
            .iter()
            .map(|value| {
                if value.value_kind == ValueKind::StrRef {
                    Target::String
                } else if value.value_kind == ValueKind::ObjRef {
                    Target::ByteSequence
                } else if value.is_string {
                    Target::FixedBytes(value.width / 8)
                } else {
                    Target::Numeric(Destination {
                        width: value.width,
                        float_precision: value.float_precision,
                    })
                }
            })
            .collect::<Vec<_>>();
        let time_format = site
            .args
            .get(2)
            .map(|arg| {
                let (bits, _) = backend.get_four_state(arg.id);
                TimeFormat::from_bits(&bits)
            })
            .unwrap_or_default();
        // Older scan sites had neither a lexical scale nor a format operand.
        let unit_power = match site.strings.first() {
            Some(power) => power
                .parse::<i32>()
                .ok()
                .filter(|power| (-17..=17).contains(power))
                .ok_or_else(|| error("invalid scan time unit".into()))?,
            None => 0,
        };
        let time = TimeConversion {
            unit_power: time_format.units - unit_power,
            precision: time_format.precision,
        };
        // Only formats that can contain a scope conversion need the instance path.
        let scope = if format.iter().any(|ch| ch.eq_ignore_ascii_case(&b'm')) {
            hierarchical_scope(site.scope.as_ref(), process_scope())
        } else {
            None
        };
        let scope = scope.as_deref();
        let outcome = if site.operation == 0 {
            // Packed strings are right-aligned; leading zero padding is
            // outside their textual contents, including for %c.
            let source = match site.args[0].value_kind {
                ValueKind::ObjRef => backend
                    .heap()
                    .sequence_bytes(source.to_u32().unwrap_or_default()),
                ValueKind::StrRef => backend
                    .heap()
                    .string(source.to_u32().unwrap_or_default())
                    .to_vec(),
                ValueKind::Bits => source.to_bytes_be(),
            };
            let source = if site.args[0].value_kind == ValueKind::Bits {
                trim_packed_padding(&source)
            } else {
                source.as_slice()
            };
            celox_runtime::scan::scan_fields_with_time(
                &mut SliceInput::new(source),
                format,
                &destinations,
                true,
                scope,
                time,
            )
        } else {
            let descriptor = source.to_u32().unwrap_or_default();
            scan_file(backend, descriptor, format, &destinations, scope, time)
        }
        .map_err(error)?;
        count = outcome.count;
        for (target, value) in site.results[1..].iter().zip(outcome.values) {
            match value {
                Some(ScannedValue::Bytes(bytes)) => {
                    let handle = if target.value_kind == ValueKind::ObjRef {
                        backend.heap_mut().byte_sequence(&bytes)
                    } else {
                        backend.heap_mut().intern(&bytes)
                    };
                    backend.set(target.id, handle);
                }
                Some(ScannedValue::Bits(value))
                    if backend.layout().four_state && target.id.is_4state =>
                {
                    backend.set_four_state(target.id, value.value, value.mask);
                }
                Some(ScannedValue::Bits(value)) => {
                    let mask = (BigUint::from(1u8) << target.width) - BigUint::from(1u8);
                    backend.set_wide(target.id, value.value & (&mask ^ (value.mask & &mask)));
                }
                None => {}
            }
        }
    }
    backend.set_wide(site.results[0].id, BigUint::from(count as u32));
    Ok(())
}
