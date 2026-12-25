use super::*;
use celox_design::HostRequestSite;
use celox_runtime::{Halt, SimulatorErrorCode};

/// A multichannel descriptor is a selection mask (21.3.1). Closing a
/// mask with stale bits still closes the open channels in the selection.
pub(super) fn close_selected(
    files: &mut celox_runtime::file_io::FileIo,
    descriptor: u32,
) -> std::io::Result<Option<RuntimeEventSite>> {
    let inactive = files.close_selected(descriptor)?;
    Ok((inactive != 0).then(|| RuntimeEventSite {
        kind: RuntimeEventKind::Report(Severity::Warning),
        template: Some(format!("$fclose: inactive MCD channels 0x{inactive:08x}")),
        sizing: DisplaySizing::Ieee,
        scope: None,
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
    }))
}

/// Render the captured request values identically for a host round trip and
/// a synchronous native call. Neither path rereads the HDL expressions. A
/// string variable's value is a handle into `heap`, which prints as the
/// string's text (IEEE 1800-2023 21.2.1.7).
pub(super) fn formatted_file_write(
    site: &HostRequestSite<SignalSlot>,
    values: &[(BigUint, BigUint)],
    format: &RuntimeEventSite,
    timestamp: u64,
    heap: &celox_heap::Heap,
) -> (Vec<RuntimeEventArgValue>, Vec<u8>) {
    let args: Vec<_> = site
        .args
        .iter()
        .zip(values)
        .skip(1)
        .map(|(arg, (value, mask))| {
            let mut value = RuntimeEventArgValue {
                values: value.to_u64_digits(),
                masks: mask.to_u64_digits(),
                width: arg.width,
                signed: arg.signed,
                is_string: arg.is_string,
                float_precision: arg.float_precision,
                handle: arg.value_kind == celox_design::ValueKind::StrRef,
            };
            value.resolve_handle(heap);
            value
        })
        .collect();
    let mut message = render_runtime_event_message(
        format,
        &args,
        RuntimeFormatContext {
            tb_time: Some(timestamp),
            ..Default::default()
        },
    );
    if site.operation == 3 {
        message.push(b'\n');
    }
    (args, message)
}

// Read a fixed array at its logical bit offset. The input might be a
// packed frame slot or a strided memory with a separately padded mask
// plane. Keep the parent plane distance when narrowing the latter.
fn memory_word<'a>(
    value: &impl Fn(SignalSlot) -> Result<(BigUint, BigUint), RuntimeErrorCode>,
    packed: &impl Fn(SignalSlot) -> Option<&'a [u8]>,
    mut signal: SignalSlot,
    bit: usize,
    width: usize,
    mask: &BigUint,
) -> Option<(BigUint, BigUint)> {
    let end = bit.checked_add(width)?;
    if width == 0 || end > signal.width {
        return None;
    }
    if let Some(mut array) = signal.array_layout {
        let first = bit.checked_div(array.element_width)?;
        let last = end.div_ceil(array.element_width);
        if last > array.element_count {
            return None;
        }
        array.element_count = last - first;
        signal.offset += first * array.element_stride;
        signal.width = array.element_count * array.element_width;
        signal.array_layout = Some(array);
        let (data, unknown) = value(signal).ok()?;
        let shift = bit % array.element_width;
        if shift == 0 && signal.width == width {
            return Some((data, unknown));
        }
        return Some(((data >> shift) & mask, (unknown >> shift) & mask));
    }
    let planes = packed(signal)?;
    let (data, unknown) = planes.split_at(signal.width.div_ceil(8));
    let lane = |plane: &[u8]| {
        if plane.is_empty() {
            return BigUint::default();
        }
        (BigUint::from_bytes_le(&plane[bit / 8..end.div_ceil(8)]) >> (bit % 8)) & mask
    };
    Some((lane(data), lane(unknown)))
}

/// Snapshot just the requested range while execution is paused. File I/O
/// starts only after the last state and heap borrow has ended.
pub(super) struct MemoryDump {
    width: usize,
    binary: bool,
    words: Vec<(Option<u64>, BigUint, BigUint)>,
}

fn dump_error(message: String) -> RuntimeErrorCode {
    RuntimeErrorCode::Runtime {
        message,
        signals: Vec::new(),
    }
}

impl MemoryDump {
    pub(super) fn read<'a>(
        site: &HostRequestSite<SignalSlot>,
        heap: &celox_heap::Heap,
        value: impl Fn(SignalSlot) -> Result<(BigUint, BigUint), RuntimeErrorCode>,
        packed: impl Fn(SignalSlot) -> Option<&'a [u8]>,
    ) -> Result<Self, RuntimeErrorCode> {
        let address = |index: usize| -> Result<i128, RuntimeErrorCode> {
            let arg = &site.args[index];
            let (value, mask) = value(arg.id)?;
            if mask != BigUint::default() {
                return Err(dump_error("$writemem address contains X or Z".into()));
            }
            let mut value = num_bigint::BigInt::from(value);
            if arg.signed && arg.width > 0 && value.bit(arg.width as u64 - 1) {
                value -= num_bigint::BigInt::from(1u8) << arg.width;
            }
            value
                .try_into()
                .map_err(|_| dump_error("$writemem address exceeds supported range".into()))
        };
        let given_start = (site.args.len() > 2).then(|| address(2)).transpose()?;
        let given_finish = (site.args.len() > 3).then(|| address(3)).transpose()?;
        let metadata = || dump_error("invalid memory metadata".into());
        let handle = || {
            Ok::<_, RuntimeErrorCode>(
                value(site.args[1].id)?
                    .0
                    .iter_u64_digits()
                    .next()
                    .unwrap_or(0) as celox_heap::Handle,
            )
        };
        let (left, right, word_width, sequence, key_mask) = match site.strings.as_slice() {
            [kind, width] if kind == "sequence" => (
                0,
                heap.sequence_len(handle()?) as i128 - 1,
                width,
                true,
                None,
            ),
            [kind, left, right, width] if kind == "fixed" => (
                left.parse().map_err(|_| metadata())?,
                right.parse().map_err(|_| metadata())?,
                width,
                true,
                None,
            ),
            [kind, key_width, signed, width] if kind == "associative" => {
                let bits: u32 = key_width.parse().map_err(|_| metadata())?;
                if !(1..=64).contains(&bits) {
                    return Err(metadata());
                }
                let count = 1i128 << bits;
                let low = if signed.parse().map_err(|_| metadata())? {
                    -count / 2
                } else {
                    0
                };
                (low, low + count - 1, width, false, Some((count - 1) as u64))
            }
            [left, right, width] => (
                left.parse().map_err(|_| metadata())?,
                right.parse().map_err(|_| metadata())?,
                width,
                false,
                None,
            ),
            _ => return Err(metadata()),
        };
        let width = word_width.parse().map_err(|_| metadata())?;
        let empty = site.strings[0] == "sequence" && right < 0;
        let low = left.min(right);
        let high = left.max(right);
        let start = given_start.unwrap_or(low);
        let finish = given_finish.unwrap_or(high);
        if empty && (given_start.is_some() || given_finish.is_some())
            || !(low..=high).contains(&start)
            || !(low..=high).contains(&finish)
        {
            return Err(dump_error("$writemem address outside array bounds".into()));
        }
        let words: Vec<_> = if empty {
            Vec::new()
        } else if sequence || key_mask.is_some() {
            // Fixed array properties use their declared left bound at storage offset zero.
            let (start, finish) = if sequence {
                (start.abs_diff(left) as i128, finish.abs_diff(left) as i128)
            } else {
                (start, finish)
            };
            let mut words: Vec<_> = heap
                .memory_words(handle()?, start.min(finish)..=start.max(finish))
                .map(|(index, value, mask)| {
                    (
                        key_mask.map(|bits| index & bits),
                        BigUint::from(value),
                        BigUint::from(mask),
                    )
                })
                .collect();
            if start > finish {
                words.reverse();
            }
            words
        } else {
            let mask = (BigUint::from(1u8) << width) - BigUint::from(1u8);
            (0..=start.abs_diff(finish))
                .map(|offset| {
                    let index = if start <= finish {
                        start + offset as i128
                    } else {
                        start - offset as i128
                    };
                    let element = usize::try_from(index.abs_diff(left)).map_err(|_| metadata())?;
                    let bit = element.checked_mul(width).ok_or_else(metadata)?;
                    let (data, unknown) =
                        memory_word(&value, &packed, site.args[1].id, bit, width, &mask)
                            .ok_or_else(metadata)?;
                    Ok((None, data, unknown))
                })
                .collect::<Result<_, RuntimeErrorCode>>()?
        };
        Ok(Self {
            width,
            binary: site.operation == 5,
            words,
        })
    }

    pub(super) fn write(
        self,
        files: &mut celox_runtime::file_io::FileIo,
        path: String,
    ) -> Result<(), RuntimeErrorCode> {
        files
            .write_memory_entries(
                path,
                self.binary,
                self.words.iter().map(|(index, value, mask)| {
                    (
                        *index,
                        DisplayFormatArg {
                            value,
                            mask: Some(mask),
                            width: self.width,
                            signed: false,
                            is_string: false,
                            float_precision: None,
                        },
                    )
                }),
            )
            .map_err(|err| dump_error(format!("$writemem: {err}")))
    }
}

impl<B: SimBackend> Simulator<B> {
    /// The hierarchical name of the instance that runs `process`, which a
    /// `%m` of its host requests prints.
    pub(super) fn process_scope(&self, process: usize) -> Option<String> {
        let process = &self.program.runtime_schema.processes[process];
        self.instance_scope(process.status.instance_id)
    }

    /// The hierarchical name of instance `instance`, as `%m` prints it.
    pub(super) fn instance_scope(&self, instance: celox_design::InstanceId) -> Option<String> {
        self.program.design.instance(instance).map(|instance| {
            let top = self
                .program
                .design
                .root_instance()
                .map(|root| root.module_name.as_str())
                // The root of several tops is not part of a name.
                .filter(|_| !self.program.design.hidden_root)
                .unwrap_or("");
            std::iter::once(top)
                .chain(instance.display_path.iter().map(String::as_str))
                .filter(|part| !part.is_empty())
                .collect::<Vec<_>>()
                .join(".")
        })
    }

    /// Read bytes through the descriptor manager so EOF and pushback retain
    /// their usual meaning. A no-data/error return does not copy out a value.
    fn run_fgets_request(&mut self, site: &HostRequestSite<SignalSlot>) -> Result<(), Halt> {
        let (descriptor, mask) = self.backend.get_four_state(site.args[0].id);
        if mask != BigUint::default() {
            return Err(Halt::Error(SimulatorErrorCode::Runtime {
                message: "$fgets descriptor contains X or Z".into(),
                signals: Vec::new(),
            }));
        }
        let descriptor = descriptor.to_u32_digits().first().copied().unwrap_or(0);
        let output = &site.results[1];
        let string = output.value_kind == celox_design::ValueKind::StrRef;
        // A partial most significant byte does not contribute to capacity (21.3.4.2).
        let capacity = if string { usize::MAX } else { output.width / 8 };
        let mut line = Vec::new();
        let success = loop {
            if line.len() == capacity {
                break true;
            }
            match self.files_mut().read_byte(descriptor) {
                Ok(Some(byte)) => {
                    line.push(byte);
                    if byte == b'\n' {
                        break true;
                    }
                }
                Ok(None) => break true,
                Err(_) => break false,
            }
        };
        let count = if success { line.len() as u32 } else { 0 };
        if count != 0 {
            let value = if string {
                // NUL counts toward the return value, but a string cannot hold it (6.16).
                line.retain(|&byte| byte != 0);
                BigUint::from(self.backend.heap_mut().intern(&line))
            } else {
                BigUint::from_bytes_be(&line)
            };
            self.backend.set_wide(output.id, value);
        }
        self.backend.set(site.results[0].id, count);
        self.dirty = true;
        Ok(())
    }

    pub(crate) fn run_file_io_request(
        &mut self,
        site: &HostRequestSite<SignalSlot>,
        timestamp: u64,
    ) -> Result<(), Halt> {
        if (17..=20).contains(&site.operation) {
            return self.monitor_request(site);
        }
        if site.operation == 16 {
            return self.queue_strobe(site);
        }
        if site.operation == 13 {
            return self.run_fread_request(site);
        }
        if site.operation == 15 {
            let (descriptor, mask) = self.backend.get_four_state(site.args[0].id);
            if mask != BigUint::default() {
                return Err(Halt::Error(SimulatorErrorCode::Runtime {
                    message: "$ferror descriptor contains X or Z".into(),
                    signals: Vec::new(),
                }));
            }
            let descriptor = descriptor.to_u32_digits().first().copied().unwrap_or(0);
            let (code, message) = self.files_mut().error(descriptor);
            let bytes: Vec<_> = message.bytes().filter(|byte| *byte != 0).collect();
            let result = if site.results[1].value_kind == celox_design::ValueKind::StrRef {
                BigUint::from(self.backend.heap_mut().intern(&bytes))
            } else {
                BigUint::from_bytes_be(&bytes)
            };
            self.backend.set_wide(site.results[1].id, result);
            self.backend.set(site.results[0].id, code);
            self.dirty = true;
            return Ok(());
        }
        if site.operation == 14 {
            return self.run_fgets_request(site);
        }
        let error = |message: String| {
            Halt::Error(SimulatorErrorCode::Runtime {
                message,
                signals: Vec::new(),
            })
        };
        // For $writemem only the path is a scalar argument here. Read
        // the bounds before visiting the requested part of the array.
        let args = if matches!(site.operation, 4 | 5) {
            &site.args[..1]
        } else {
            &site.args
        };
        let values: Vec<_> = args
            .iter()
            .map(|arg| {
                if arg.id.is_4state {
                    self.backend.get_four_state(arg.id)
                } else {
                    (self.backend.get(arg.id), BigUint::default())
                }
            })
            .collect();
        let number = |index: usize| -> Result<u32, Halt> {
            let (value, mask) = &values[index];
            if *mask != BigUint::default() {
                return Err(error("file I/O descriptor/address contains X or Z".into()));
            }
            Ok(value.to_u32_digits().first().copied().unwrap_or(0))
        };
        let heap = self.backend.heap();
        let string = |index: usize| -> Result<String, Halt> {
            let (value, mask) = &values[index];
            if *mask != BigUint::default() {
                return Err(error("file I/O string contains X or Z".into()));
            }
            // A string variable's value is its handle.
            let bytes = if site.args[index].value_kind == celox_design::ValueKind::StrRef {
                let handle = value.to_u64_digits().first().copied().unwrap_or(0);
                heap.string(handle as celox_heap::Handle).to_vec()
            } else {
                value.to_bytes_be()
            };
            let bytes = bytes
                .into_iter()
                .skip_while(|byte| *byte == 0)
                .collect::<Vec<_>>();
            String::from_utf8(bytes).map_err(|_| error("file I/O path or mode is not UTF-8".into()))
        };
        match site.operation {
            0 => {
                let path = string(0)?;
                let mode = if site.args.len() > 1 {
                    Some(string(1)?)
                } else {
                    None
                };
                let descriptor = self.files_mut().open(path, mode.as_deref());
                self.backend.set(site.results[0].id, descriptor);
            }
            1 => {
                let descriptor = number(0)?;
                if let Some(warning) = close_selected(self.files_mut(), descriptor)
                    .map_err(|err| error(format!("$fclose: {err}")))?
                {
                    self.queue_host_runtime_event(warning, Vec::new());
                }
                self.cancel_file_strobes(descriptor);
            }
            2 | 3 => {
                // A copied subroutine's request names the instance it
                // belongs to (`SiteHome`), resolved at relocation.
                let scope = match &site.scope {
                    Some(celox_design::FormatScope::Absolute(name)) => Some(name.clone()),
                    _ => self.process_scope(site.process.index()),
                };
                let format = RuntimeEventSite {
                    kind: RuntimeEventKind::Write,
                    template: site.strings.first().cloned(),
                    sizing: DisplaySizing::Ieee,
                    scope,
                    location: None,
                    assertion: None,
                    deferred: None,
                    timestamp_arg: false,
                    // The last value is the format of `%t` when the call
                    // ran.
                    time_format_arg: site
                        .strings
                        .get(1)
                        .is_some_and(|text| text == celox_design::TIME_FORMAT_ARGUMENT),
                    arg_widths: Vec::new(),
                    arg_signed: Vec::new(),
                    arg_is_string: Vec::new(),
                    arg_float_precision: Vec::new(),
                    arg_is_handle: Vec::new(),
                    home: None,
                };
                let (args, message) =
                    formatted_file_write(site, &values, &format, timestamp, self.backend.heap());
                let (stdout, write_result) =
                    self.files_mut().write_with_stdout(number(0)?, &message);
                if stdout {
                    let mut format = format;
                    format.kind = if site.operation == 3 {
                        RuntimeEventKind::Display
                    } else {
                        RuntimeEventKind::Write
                    };
                    self.queue_host_runtime_event(format, args);
                }
                write_result.map_err(|err| error(format!("file output: {err}")))?;
            }
            6 => {
                let descriptor = if site.args.is_empty() {
                    None
                } else {
                    Some(number(0)?)
                };
                self.files_mut()
                    .flush(descriptor)
                    .map_err(|err| error(format!("$fflush: {err}")))?;
            }
            7..=12 => {
                let descriptor = number(usize::from(site.operation == 11))?;
                let code: i32 = match site.operation {
                    7 => self
                        .files_mut()
                        .tell(descriptor)
                        .ok()
                        .and_then(|position| i32::try_from(position).ok())
                        .unwrap_or(-1),
                    8 => {
                        let offset = number(1)? as i32;
                        let operation = number(2)? as i32;
                        if self
                            .files_mut()
                            .seek(descriptor, i64::from(offset), operation)
                            .is_ok()
                        {
                            0
                        } else {
                            -1
                        }
                    }
                    9 => {
                        if self.files_mut().rewind(descriptor).is_ok() {
                            0
                        } else {
                            -1
                        }
                    }
                    10 => self
                        .files_mut()
                        .read_byte(descriptor)
                        .ok()
                        .flatten()
                        .map_or(-1, i32::from),
                    11 => {
                        let character = number(0)?;
                        if character != u32::MAX
                            && self
                                .files_mut()
                                .unread_byte(descriptor, character as u8)
                                .is_ok()
                        {
                            0
                        } else {
                            -1
                        }
                    }
                    12 => i32::from(self.files_mut().eof(descriptor).unwrap_or(false)),
                    _ => unreachable!(),
                };
                self.backend.set(site.results[0].id, code);
            }
            4 | 5 => {
                let path = string(0)?;
                let dump = MemoryDump::read(
                    site,
                    heap,
                    |signal| Ok(self.backend.get_four_state(signal)),
                    |signal| celox_runtime::timing::planes(&self.backend, signal),
                )?;
                dump.write(self.files_mut(), path)?;
            }
            _ => return Err(error("unknown file I/O request".into())),
        }
        Ok(())
    }
}

#[cfg(all(test, any(target_arch = "x86_64", target_arch = "aarch64")))]
mod tests {
    #[test]
    fn detached_drain_includes_host_messages_in_order_without_replaying_records() {
        let source = r#"module Top;
          initial begin
            $display("before");
            $fwrite(1, "host");
            $display("after");
          end
        endmodule"#;
        let mut simulation = crate::Simulation::from_sv_sources(
            vec![(source, std::path::Path::new("drain.sv"))],
            "Top",
        )
        .build_native()
        .unwrap();
        let mut drain = simulation.simulator.runtime_event_drain().unwrap();
        simulation.step().unwrap();
        assert_eq!(
            drain.drain(),
            vec![
                crate::RuntimeEvent::Display {
                    message: b"before".to_vec()
                },
                crate::RuntimeEvent::Write {
                    message: b"host".to_vec()
                },
                crate::RuntimeEvent::Display {
                    message: b"after".to_vec()
                },
            ]
        );
        drop(drain);
        assert!(simulation.drain_runtime_events().is_empty());
    }
}

#[cfg(test)]
mod queue_tests {
    use super::*;
    use std::path::Path;

    const CONTEXT_SOURCE: &str = r#"module Top;
      timeunit 1ps; timeprecision 1ps;
      initial begin
        #7;
        $display("%m:%0t", $time);
        $fwrite(1, "host:%0t,", $time);
        $display("%m:%0t", $time);
      end
    endmodule"#;

    fn late_context<B: SimBackend>(build: impl Fn(&str) -> crate::Simulation<B>) {
        for veryl_context in [false, true] {
            for owned in [false, true] {
                let mut simulation = build(CONTEXT_SOURCE);
                if veryl_context {
                    // The legacy formatter consumes time from the drain context;
                    // IEEE %t instead consumes the captured expression operand.
                    for site in &mut simulation
                        .simulator
                        .program
                        .to_mut()
                        .runtime_schema
                        .runtime_event_sites
                    {
                        site.sizing = DisplaySizing::Veryl;
                        site.template = Some("%m:%t".into());
                    }
                }
                let mut drain = if owned {
                    simulation.simulator.runtime_event_drain()
                } else {
                    None
                };
                if owned && drain.is_none() {
                    continue;
                }
                simulation.run_until(7).unwrap();
                let context = RuntimeFormatContext {
                    scope: Some("caller"),
                    tb_time: Some(999),
                };
                let events = if let Some(drain) = &mut drain {
                    drain.drain_with_context(context)
                } else {
                    simulation
                        .simulator
                        .drain_runtime_events_with_context(context)
                };
                let ordinary = if veryl_context {
                    b"caller:999".to_vec()
                } else {
                    b"caller:7".to_vec()
                };
                assert_eq!(
                    events,
                    vec![
                        RuntimeEvent::Display {
                            message: ordinary.clone()
                        },
                        RuntimeEvent::Write {
                            message: b"host:7,".to_vec()
                        },
                        RuntimeEvent::Display { message: ordinary },
                    ]
                );
                drop(drain);
                assert!(simulation.drain_runtime_events().is_empty());
            }
        }
    }

    fn bounded_output<B: SimBackend>(build: impl Fn(&str) -> crate::Simulation<B>) {
        let capacity = celox_state_layout::RUNTIME_EVENT_CAPACITY;
        for owned in [false, true] {
            for scenario in 0..3 {
                let count = if scenario == 1 {
                    capacity / 2 + 7
                } else {
                    capacity + 7
                };
                let body = match scenario {
                    0 => "$fwrite(1, \"%0d,\", i);",
                    1 => "$display(\"%0d\", i * 2); $fwrite(1, \"%0d,\", i * 2 + 1);",
                    _ => "$display(\"%0d\", i);",
                };
                let prefix = if scenario == 2 {
                    "$fwrite(1, \"old\");"
                } else {
                    ""
                };
                let source = format!(
                    "module Top; initial begin {prefix} for (int i = 0; i < {count}; i++) begin {body} end end endmodule"
                );
                let mut simulation = build(&source);
                let mut drain = if owned {
                    simulation.simulator.runtime_event_drain()
                } else {
                    None
                };
                if owned && drain.is_none() {
                    continue;
                }
                simulation.run_until(0).unwrap();
                let events = if let Some(drain) = &mut drain {
                    drain.drain()
                } else {
                    simulation.drain_runtime_events()
                };
                let total = if scenario == 1 {
                    count * 2
                } else {
                    count + usize::from(scenario == 2)
                };
                let missed = total - capacity;
                assert_eq!(
                    events.first(),
                    Some(&RuntimeEvent::Missed {
                        count: missed as u64
                    })
                );
                assert_eq!(events.len(), capacity + 1);
                for (offset, event) in events.iter().skip(1).enumerate() {
                    let index = missed + offset;
                    let expected = match scenario {
                        0 => RuntimeEvent::Write {
                            message: format!("{index},").into_bytes(),
                        },
                        1 if index % 2 == 1 => RuntimeEvent::Write {
                            message: format!("{index},").into_bytes(),
                        },
                        1 => RuntimeEvent::Display {
                            message: index.to_string().into_bytes(),
                        },
                        _ => RuntimeEvent::Display {
                            message: (index - 1).to_string().into_bytes(),
                        },
                    };
                    assert_eq!(event, &expected, "scenario {scenario}, record {index}");
                }
                drop(drain);
                assert!(simulation.drain_runtime_events().is_empty());
            }
        }
    }

    macro_rules! regressions {
        ($name:ident, $backend:ident) => {
            mod $name {
                use super::*;
                #[test]
                fn context_is_applied_at_the_eventual_drain() {
                    late_context(|source| {
                        crate::Simulation::from_sv_sources(
                            vec![(source, Path::new("queue_context.sv"))],
                            "Top",
                        )
                        .$backend()
                        .unwrap()
                    });
                }
                #[test]
                fn writemem_snapshots_only_the_selected_words_of_fixed_arrays() {
                    let dir = tempfile::tempdir().unwrap();
                    let asc = dir.path().join("asc.bin");
                    let desc = dir.path().join("desc.bin");
                    let small = dir.path().join("small.bin");
                    let source = format!(
                        r#"module Top;
                timeunit 1ps; timeprecision 1ps;
                logic [12:0] up[-3:8192];
                logic [68:0] down[8191:1];
                logic [2:0] packed_words[4:0];
                initial begin
                    #1;
                    up[8189]=13'b10101010101zx;
                    up[8190]=13'b1111111111111;
                    down[2]=69'bz;
                    down[3]=69'h1;
                    packed_words[2]=3'b1zx;
                    packed_words[1]=3'b001;
                    $writememb("{}", up, 8190,8189);
                    $writememb("{}", down, 2,3);
                    $writememb("{}", packed_words, 2,1);
                    up[8189]='0;
                end
            endmodule"#,
                        asc.display(),
                        desc.display(),
                        small.display()
                    );

                    let mut sim = crate::Simulation::from_sv_sources(
                        vec![(&source, Path::new("dump.sv"))],
                        "Top",
                    )
                    .four_state(true)
                    .$backend()
                    .unwrap();
                    sim.run_until(1).unwrap();
                    assert_eq!(
                        std::fs::read_to_string(&asc).unwrap(),
                        "1111111111111\n10101010101zx\n"
                    );
                    assert_eq!(
                        std::fs::read_to_string(&desc).unwrap(),
                        format!("{}\n{}1\n", "z".repeat(69), "0".repeat(68))
                    );
                    assert_eq!(std::fs::read_to_string(&small).unwrap(), "1zx\n001\n");
                }
                #[test]
                fn stdout_and_normal_events_share_overwrite_capacity() {
                    bounded_output(|source| {
                        crate::Simulation::from_sv_sources(
                            vec![(source, Path::new("queue_capacity.sv"))],
                            "Top",
                        )
                        .$backend()
                        .unwrap()
                    });
                }
            }
        };
    }
    regressions!(interpreter, build_interpreter);
    #[cfg(feature = "cranelift")]
    regressions!(cranelift, build_cranelift);
    #[cfg(feature = "wasm-runtime")]
    regressions!(wasm, build_wasm);
    #[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
    regressions!(native, build_native);
}
