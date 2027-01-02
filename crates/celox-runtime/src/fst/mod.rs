//! FST (Fast Signal Trace) waveform output.
//!
//! Mirrors the [`VcdWriter`](crate::VcdWriter) recording contract — signal
//! descriptions, activity-based change detection, checkpoints, byte limits
//! and restarts — through a pure-Rust, WASI-compatible FST encoder using
//! `miniz_oxide` (zlib initial frames, geometry, and time tables) and
//! `lz4_flex` (LZ4 hierarchy and value-change chains).
//!
//! An FST file header carries the final timestamp and section count, so the
//! writer patches it on every [`FstWriter::flush`] and again when finished
//! (in [`FstWriter::into_inner`], or best-effort on drop like `BufWriter`,
//! where errors cannot be reported). A flushed file is readable mid-run.

mod encoder;

use crate::vcd::{VcdExternalSignalDesc, VcdSignalDesc, VcdStatistics, copy_plane, plane_equal};
use celox_state_layout::TRACE_GROUP_BYTES;
use encoder::{FstEncoder, Geometry, VarType};
use num_bigint::BigUint;
use std::fs::File;
use std::io::{self, Seek, Write};
use std::path::Path;

struct HeaderSignal {
    scope: String,
    name: String,
    width: usize,
}

#[derive(Clone, Copy)]
enum Source {
    String { offset: usize, previous: usize },
    Memory { offset: usize, is_4state: bool },
    External { index: usize },
}

#[derive(Clone, Copy)]
struct SignalState {
    source: Source,
    width: usize,
    previous_offset: usize,
}

pub struct FstWriter<W: Write + Seek = File> {
    /// Destination held until the header starts at the first dump, so
    /// externally supplied signals can still join the hierarchy.
    pending_output: Option<W>,
    body: Option<FstEncoder<W>>,
    block_byte_limit: usize,
    closed: bool,
    headers: Vec<HeaderSignal>,
    signals: Vec<SignalState>,
    /// Last-emitted value plane (and mask plane when 4-state/external) for each signal.
    previous: Vec<u8>,
    ids: Vec<Option<u32>>,
    groups: fxhash::FxHashMap<usize, Vec<usize>>,
    selected: Vec<usize>,
    activity: Vec<usize>,
    rescan_pending: bool,
    descs: Vec<VcdSignalDesc>,
    external_descs: Vec<VcdExternalSignalDesc>,
    external_count: usize,
    memory_required: usize,
    previous_strings: Vec<Vec<u8>>,
    last_timestamp: Option<u64>,
    initial_values_written: bool,
    suspended: bool,
    byte_limit: Option<u64>,
    time_precision: celox_design::TimePrecision,
    stats: VcdStatistics,
}

impl FstWriter<File> {
    pub fn new<P: AsRef<Path>>(path: P, descs: &[VcdSignalDesc]) -> io::Result<Self> {
        Self::new_with_time_precision(path, descs, celox_design::TimePrecision::default())
    }

    pub fn new_with_time_precision<P: AsRef<Path>>(
        path: P,
        descs: &[VcdSignalDesc],
        time_precision: celox_design::TimePrecision,
    ) -> io::Result<Self> {
        Ok(Self::from_writer_with_time_precision(
            File::create(path)?,
            descs,
            time_precision,
        ))
    }

    /// Finish the current file and continue the waveform, with the same
    /// signals, in a new file at `path`. The first dump there records every
    /// value, and its timestamps start over.
    pub fn restart<P: AsRef<Path>>(&mut self, path: P) -> io::Result<()> {
        self.finalize()?;
        let mut next = Self::new_with_time_precision(path, &self.descs, self.time_precision)?;
        next.add_external_signals(&self.external_descs)?;
        next.suspended = self.suspended;
        next.byte_limit = self.byte_limit;
        *self = next;
        Ok(())
    }
}

impl<W: Write + Seek> FstWriter<W> {
    pub(crate) fn relocate(
        &mut self,
        resolve: impl Fn(&VcdSignalDesc) -> Option<usize>,
    ) -> Option<()> {
        let end = crate::waveform::relocate_memory(&mut self.descs, &mut self.groups, resolve)?;
        self.memory_required = end;
        for (signal, desc) in self.signals.iter_mut().zip(&self.descs) {
            match &mut signal.source {
                Source::String { offset, .. } | Source::Memory { offset, .. } => {
                    *offset = desc.offset
                }
                Source::External { .. } => unreachable!("external signals follow memory"),
            }
        }
        self.activity.clear();
        self.rescan();
        Some(())
    }

    pub fn from_writer(writer: W, descs: &[VcdSignalDesc]) -> Self {
        Self::from_writer_with_time_precision(writer, descs, celox_design::TimePrecision::default())
    }

    pub fn from_writer_with_time_precision(
        writer: W,
        descs: &[VcdSignalDesc],
        time_precision: celox_design::TimePrecision,
    ) -> Self {
        let mut headers = Vec::with_capacity(descs.len());
        let mut signals = Vec::with_capacity(descs.len());
        let mut groups: fxhash::FxHashMap<usize, Vec<usize>> = Default::default();
        let mut previous = Vec::new();
        let mut memory_required = 0usize;
        let mut previous_strings = Vec::new();
        for (index, desc) in descs.iter().enumerate() {
            let size = if desc.width == 0 {
                celox_heap::HANDLE_BYTES
            } else {
                desc.width.div_ceil(8)
            };
            let end = size
                .checked_mul(if desc.is_4state { 2 } else { 1 })
                .and_then(|size| desc.offset.checked_add(size))
                .expect("FST signal memory range overflows");
            memory_required = memory_required.max(end);
            groups
                .entry(desc.offset / TRACE_GROUP_BYTES)
                .or_default()
                .push(index);
            headers.push(HeaderSignal {
                scope: desc.scope.clone(),
                name: desc.name.clone(),
                width: desc.width,
            });
            let previous_offset = previous.len();
            if desc.width == 0 {
                let prev_index = previous_strings.len();
                previous_strings.push(Vec::new());
                signals.push(SignalState {
                    source: Source::String {
                        offset: desc.offset,
                        previous: prev_index,
                    },
                    width: 0,
                    previous_offset,
                });
            } else {
                signals.push(SignalState {
                    source: Source::Memory {
                        offset: desc.offset,
                        is_4state: desc.is_4state,
                    },
                    width: desc.width,
                    previous_offset,
                });
                let planes = if desc.is_4state { 2 } else { 1 };
                previous.resize(previous_offset + size * planes, 0);
            }
        }
        Self {
            pending_output: Some(writer),
            body: None,
            block_byte_limit: encoder::BLOCK_BYTE_LIMIT,
            closed: false,
            ids: vec![None; headers.len()],
            headers,
            signals,
            previous,
            groups,
            selected: Vec::new(),
            activity: Vec::new(),
            rescan_pending: false,
            descs: descs.to_vec(),
            external_descs: Vec::new(),
            external_count: 0,
            memory_required,
            previous_strings,
            last_timestamp: None,
            initial_values_written: false,
            suspended: false,
            byte_limit: None,
            time_precision,
            stats: VcdStatistics::default(),
        }
    }

    pub fn statistics(&self) -> VcdStatistics {
        self.stats
    }

    pub fn last_timestamp(&self) -> Option<u64> {
        self.last_timestamp
    }

    /// Make the next [`Self::dump_backend`] compare every signal: memory
    /// changed without marking activity, for example by restoring a
    /// checkpoint.
    pub fn rescan(&mut self) {
        self.rescan_pending = true;
    }

    /// Set the maximum output size requested by `$dumplimit`. Zero removes
    /// the limit. The size is approximated by bytes already written to the
    /// stream, checked at dump boundaries.
    pub fn set_byte_limit(&mut self, limit: u64) {
        if self.limit_reached() {
            self.rescan_pending = true;
            self.initial_values_written = false;
        }
        self.byte_limit = (limit != 0).then_some(limit);
    }

    fn output_size(&self) -> u64 {
        self.body.as_ref().map_or(0, FstEncoder::bytes_written)
    }

    fn limit_reached(&self) -> bool {
        self.byte_limit
            .is_some_and(|limit| self.output_size() >= limit)
    }

    fn ensure_body(&mut self) -> io::Result<()> {
        if self.body.is_some() {
            return Ok(());
        }
        let out = self
            .pending_output
            .take()
            .expect("pending output held until the header starts");
        let mut header = FstEncoder::with_block_byte_limit(
            out,
            i32::from(self.time_precision) as i8,
            self.block_byte_limit,
        );
        // Group signals by scope in first-seen order, as the VCD header does.
        let mut scope_order = Vec::<String>::new();
        let mut scope_groups = Vec::<Vec<usize>>::new();
        let mut scope_idx = fxhash::FxHashMap::<String, usize>::default();
        for (signal_index, signal) in self.headers.iter().enumerate() {
            if let Some(index) = scope_idx.get(&signal.scope).copied() {
                scope_groups[index].push(signal_index);
            } else {
                let index = scope_order.len();
                scope_idx.insert(signal.scope.clone(), index);
                scope_order.push(signal.scope.clone());
                scope_groups.push(vec![signal_index]);
            }
        }
        for (scope, group) in scope_order.iter().zip(scope_groups) {
            header.begin_scope(scope)?;
            for signal_index in group {
                let signal = &self.headers[signal_index];
                let (var_type, geometry) = match self.signals[signal_index].source {
                    Source::String { .. } => (VarType::GenString, Geometry::Variable),
                    _ => {
                        let width = u32::try_from(signal.width.max(1))
                            .ok()
                            .filter(|&w| w < u32::MAX)
                            .ok_or_else(|| {
                                io::Error::new(
                                    io::ErrorKind::InvalidInput,
                                    format!(
                                        "FST signal width {} exceeds the format limit",
                                        signal.width
                                    ),
                                )
                            })?;
                        (VarType::VcdWire, Geometry::Fixed(width))
                    }
                };
                let id = header.add_variable(var_type, &signal.name, geometry)?;
                self.ids[signal_index] = Some(id);
            }
            header.end_scope()?;
        }
        let date = chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string();
        header.write_header("celox", &date)?;
        self.body = Some(header);
        Ok(())
    }

    /// Finalize the file (patching its header) and return the destination.
    /// After this call the writer records nothing further.
    fn finalize(&mut self) -> io::Result<Option<W>> {
        if self.closed {
            return Ok(None);
        }
        self.ensure_body()?;
        self.closed = true;
        let body = self.body.take().expect("body started by ensure_body");
        let inner = body.finish()?;
        Ok(Some(inner))
    }

    /// Publish buffered value changes and patch the file header, making
    /// the file readable before the run ends.
    pub fn flush(&mut self) -> io::Result<()> {
        if let Some(body) = self.body.as_mut() {
            body.flush()?;
        }
        Ok(())
    }

    pub fn into_inner(mut self) -> io::Result<W> {
        self.finalize()?.ok_or_else(|| {
            io::Error::new(io::ErrorKind::InvalidInput, "FST writer already finished")
        })
    }

    /// Adds externally supplied signals before the first dump. FST headers
    /// cannot be extended after value changes have started.
    pub fn add_external_signals(&mut self, descs: &[VcdExternalSignalDesc]) -> io::Result<()> {
        if descs.is_empty() {
            return Ok(());
        }
        if self.external_count != 0 {
            let existing = self.headers[self.headers.len() - self.external_count..]
                .iter()
                .zip(descs)
                .all(|(signal, desc)| {
                    signal.scope == desc.scope
                        && signal.name == desc.name
                        && signal.width == desc.width
                });
            if existing && self.external_count == descs.len() {
                return Ok(());
            }
        }
        if self.body.is_some() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "cannot add external FST signals after the first dump",
            ));
        }
        self.external_descs.extend_from_slice(descs);
        for desc in descs {
            let index = self.external_count;
            self.external_count += 1;
            self.headers.push(HeaderSignal {
                scope: desc.scope.clone(),
                name: desc.name.clone(),
                width: desc.width,
            });
            self.signals.push(SignalState {
                source: Source::External { index },
                width: desc.width,
                previous_offset: self.previous.len(),
            });
            self.previous
                .resize(self.previous.len() + desc.width.div_ceil(8) * 2, 0);
            self.ids.push(None);
        }
        Ok(())
    }

    fn validate_external_count(&self, count: usize) -> io::Result<()> {
        if count != self.external_count {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!(
                    "expected {} external FST values, got {count}",
                    self.external_count
                ),
            ));
        }
        Ok(())
    }

    fn begin_timestamp(&mut self, timestamp: u64) -> io::Result<()> {
        if let Some(last) = self.last_timestamp
            && timestamp < last
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!(
                    "FST timestamp {timestamp} is earlier than the last dumped timestamp {last}; start a new file to record a rewound simulation"
                ),
            ));
        }
        self.ensure_body()?;
        self.last_timestamp = Some(timestamp);
        Ok(())
    }

    fn emit_text(&mut self, index: usize, bytes: &[u8]) -> io::Result<()> {
        let id = self.ids[index].expect("header started");
        let timestamp = self.last_timestamp.expect("timestamp begun");
        self.body
            .as_mut()
            .expect("header started")
            .emit_string(timestamp, id, bytes)?;
        self.stats.changes += 1;
        self.stats.value_bytes += bytes.len() as u64;
        Ok(())
    }

    fn emit_signal(
        &mut self,
        index: usize,
        memory: &[u8],
        external: &[(BigUint, BigUint)],
        force: bool,
        heap: Option<&celox_heap::Heap>,
    ) -> io::Result<()> {
        self.stats.comparisons += 1;
        let state = self.signals[index];
        let size = state.width.div_ceil(8);
        let external_bytes;
        let (value, mask, track_mask): (&[u8], &[u8], bool) = match state.source {
            Source::String { offset, previous } => {
                let value = crate::vcd::waveform_string(heap, memory, offset)?;
                if force || self.previous_strings[previous] != value {
                    self.emit_text(index, value)?;
                    self.previous_strings[previous].clear();
                    self.previous_strings[previous].extend_from_slice(value);
                }
                return Ok(());
            }
            Source::Memory { offset, is_4state } => (
                &memory[offset..offset + size],
                if is_4state {
                    &memory[offset + size..offset + size * 2]
                } else {
                    &[]
                },
                is_4state,
            ),
            Source::External { index } => {
                external_bytes = (
                    external[index].0.to_bytes_le(),
                    external[index].1.to_bytes_le(),
                );
                (&external_bytes.0, &external_bytes.1, true)
            }
        };
        let plane_bytes = size * if track_mask { 2 } else { 1 };
        let old = &mut self.previous[state.previous_offset..state.previous_offset + plane_bytes];
        if !force
            && plane_equal(&old[..size], value, state.width)
            && (!track_mask || plane_equal(&old[size..], mask, state.width))
        {
            return Ok(());
        }
        copy_plane(&mut old[..size], value, state.width);
        if track_mask {
            copy_plane(&mut old[size..], mask, state.width);
        }
        if state.width == 0 {
            return Ok(());
        }
        let id = self.ids[index].expect("header started before emission");
        let timestamp = self
            .last_timestamp
            .expect("timestamp begun before emission");
        let body = self.body.as_mut().expect("header started before emission");
        let val_plane = &old[..size];
        let mask_plane = track_mask.then(|| &old[size..]);
        body.emit_planes(timestamp, id, val_plane, mask_plane)?;
        self.stats.changes += 1;
        self.stats.value_bytes += state.width as u64;
        Ok(())
    }

    fn emit_all(
        &mut self,
        memory: &[u8],
        external: &[(BigUint, BigUint)],
        selected: Option<Vec<usize>>,
        force: bool,
        heap: Option<&celox_heap::Heap>,
    ) -> io::Result<()> {
        match selected {
            Some(selected) => {
                for index in selected {
                    if self.limit_reached() {
                        break;
                    }
                    self.emit_signal(index, memory, external, force, heap)?;
                }
            }
            None => {
                for index in 0..self.signals.len() {
                    if self.limit_reached() {
                        break;
                    }
                    self.emit_signal(index, memory, external, force, heap)?;
                }
            }
        }
        Ok(())
    }

    fn memory_end(&self, state: SignalState) -> usize {
        match state.source {
            Source::String { offset, .. } => offset + celox_heap::HANDLE_BYTES,
            Source::Memory { offset, is_4state } => {
                offset + state.width.div_ceil(8) * if is_4state { 2 } else { 1 }
            }
            Source::External { .. } => 0,
        }
    }

    /// Emit a SystemVerilog checkpoint, mirroring the VCD writer: `dumpoff`
    /// writes unknowns and suspends changes; `dumpon` writes current values
    /// and resumes; `dumpall` writes current values without changing
    /// suspension. FST has no checkpoint markers, only the values.
    pub fn checkpoint(
        &mut self,
        command: &str,
        timestamp: u64,
        memory: &[u8],
        external: &[(BigUint, BigUint)],
    ) -> io::Result<()> {
        self.checkpoint_with_heap(command, timestamp, memory, external, None)
    }

    pub(crate) fn checkpoint_with_heap(
        &mut self,
        command: &str,
        timestamp: u64,
        memory: &[u8],
        external: &[(BigUint, BigUint)],
        heap: Option<&celox_heap::Heap>,
    ) -> io::Result<()> {
        if !matches!(command, "dumpoff" | "dumpon" | "dumpall") {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "invalid FST checkpoint",
            ));
        }
        self.validate_external_count(external.len())?;
        match command {
            "dumpoff" => self.suspended = true,
            "dumpon" => self.suspended = false,
            _ => {}
        }
        if self.limit_reached() {
            return Ok(());
        }
        self.begin_timestamp(timestamp)?;
        if command == "dumpoff" {
            for index in 0..self.signals.len() {
                if self.limit_reached() {
                    break;
                }
                if matches!(self.signals[index].source, Source::String { .. }) {
                    self.emit_text(index, &[])?;
                    continue;
                }
                let width = self.headers[index].width.max(1);
                let id = self.ids[index].expect("header started by begin_timestamp");
                self.body
                    .as_mut()
                    .expect("header started")
                    .emit_all_x(timestamp, id)?;
                self.stats.changes += 1;
                self.stats.value_bytes += width as u64;
            }
            self.body
                .as_mut()
                .expect("header started")
                .emit_dump_active(timestamp, false)?;
        } else {
            self.emit_all(memory, external, None, true, heap)?;
            self.initial_values_written = true;
            if command == "dumpon" {
                self.body
                    .as_mut()
                    .expect("header started")
                    .emit_dump_active(timestamp, true)?;
            }
        }
        self.rescan_pending = true;
        Ok(())
    }

    /// Full-scan reference path, also suitable for uninstrumented/raw memory.
    pub fn dump(&mut self, timestamp: u64, memory: &[u8]) -> io::Result<()> {
        self.dump_with_external(timestamp, memory, &[])
    }

    pub fn dump_with_external(
        &mut self,
        timestamp: u64,
        memory: &[u8],
        external: &[(BigUint, BigUint)],
    ) -> io::Result<()> {
        self.dump_with_activity(timestamp, memory, external, None)
    }

    /// Dump as the backend's sole incremental waveform observer, consuming
    /// its pending activity like [`VcdWriter::dump_backend`](crate::VcdWriter::dump_backend).
    pub fn dump_backend<B: crate::backend::SimBackend>(
        &mut self,
        timestamp: u64,
        backend: &mut B,
        external: &[(BigUint, BigUint)],
    ) -> io::Result<()> {
        self.validate_external_count(external.len())?;
        let mut activity = std::mem::take(&mut self.activity);
        let tracked = if activity.is_empty() {
            backend.take_vcd_activity(&mut activity)
        } else {
            let mut new_activity = Vec::new();
            let tracked = backend.take_vcd_activity(&mut new_activity);
            activity.extend(new_activity);
            activity.sort_unstable();
            activity.dedup();
            tracked
        };
        let (ptr, size) = backend.memory_as_ptr();
        // SAFETY: the backend owns the image and cannot run during this dump.
        let memory = unsafe { std::slice::from_raw_parts(ptr, size) };
        let tracked = tracked && !self.rescan_pending;
        let result = self.dump_activity(
            timestamp,
            memory,
            external,
            tracked.then_some(&activity),
            Some(backend.heap()),
        );
        if result.is_ok() {
            activity.clear();
            self.rescan_pending = false;
        }
        self.activity = activity;
        result
    }

    /// `activity` contains unique physical group IDs consumed from
    /// TraceLayout. None requests a full scan. Initial values and external
    /// signals are always observed.
    pub fn dump_with_activity(
        &mut self,
        timestamp: u64,
        memory: &[u8],
        external: &[(BigUint, BigUint)],
        activity: Option<&[usize]>,
    ) -> io::Result<()> {
        self.dump_activity(timestamp, memory, external, activity, None)
    }

    pub(crate) fn dump_activity(
        &mut self,
        timestamp: u64,
        memory: &[u8],
        external: &[(BigUint, BigUint)],
        activity: Option<&[usize]>,
        heap: Option<&celox_heap::Heap>,
    ) -> io::Result<()> {
        self.validate_external_count(external.len())?;
        if self.suspended || self.limit_reached() {
            return Ok(());
        }
        let first_dump = !self.initial_values_written;
        self.begin_timestamp(timestamp)?;
        self.selected.clear();
        let sparse = activity
            .filter(|activity| !first_dump && activity.len() < self.groups.len().div_ceil(2));
        if let Some(activity) = sparse {
            for &group in activity {
                if let Some(indices) = self.groups.get(&group) {
                    self.selected.extend_from_slice(indices);
                }
            }
            self.selected
                .extend(self.headers.len() - self.external_count..self.headers.len());
            self.selected.sort_unstable();
            self.selected.dedup();
            if self.selected.is_empty() {
                return Ok(());
            }
            for &index in &self.selected {
                assert!(
                    self.memory_end(self.signals[index]) <= memory.len(),
                    "FST memory does not cover a selected signal"
                );
            }
        } else if memory.len() < self.memory_required {
            panic!("FST memory does not cover all signals");
        }
        let selected = sparse.map(|_| std::mem::take(&mut self.selected));
        self.emit_all(memory, external, selected, first_dump, heap)?;
        self.initial_values_written = true;
        Ok(())
    }
}

impl<W: Write + Seek> Drop for FstWriter<W> {
    fn drop(&mut self) {
        // An FST file without its patched header is unreadable, so finish
        // best-effort like `BufWriter` flushes on drop.
        let _ = self.finalize();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    fn desc(
        scope: &str,
        name: &str,
        offset: usize,
        width: usize,
        is_4state: bool,
    ) -> VcdSignalDesc {
        VcdSignalDesc {
            scope: scope.into(),
            name: name.into(),
            offset,
            width,
            is_4state,
        }
    }

    /// Read a finished FST back with an independent parser and return the
    /// `(time, bit string)` changes of one signal.
    fn changes(bytes: Vec<u8>, scope: &str, name: &str) -> Vec<(u64, String)> {
        let mut wave =
            wellen::simple::read_from_reader(Cursor::new(bytes)).expect("wellen reads the FST");
        let hierarchy = wave.hierarchy();
        let var = hierarchy
            .lookup_var(&[scope], name)
            .unwrap_or_else(|| panic!("{scope}.{name} in hierarchy"));
        let signal_ref = hierarchy[var].signal_ref();
        wave.load_signals(&[signal_ref]);
        let times: Vec<u64> = wave.time_table().to_vec();
        wave.get_signal(signal_ref)
            .expect("signal loaded")
            .iter_changes()
            .map(|(index, value)| {
                (
                    times[index as usize],
                    value.to_bit_string().expect("bit vector value"),
                )
            })
            .collect()
    }

    fn count_vc_blocks(bytes: &[u8]) -> (usize, usize) {
        let mut pos = 0usize;
        let mut vc_blocks = 0usize;
        let mut alias2_blocks = 0usize;
        while pos < bytes.len() {
            let btype = bytes[pos];
            let section_len = u64::from_be_bytes(bytes[pos + 1..pos + 9].try_into().unwrap());
            if matches!(btype, 1 | 5 | 8) {
                vc_blocks += 1;
            }
            if btype == 8 {
                alias2_blocks += 1;
            }
            pos += 1 + section_len as usize;
        }
        assert_eq!(pos, bytes.len(), "FST blocks must tile the file exactly");
        (vc_blocks, alias2_blocks)
    }

    fn write_basic() -> Vec<u8> {
        // clk: 1 bit at 0; data: 8 bits at 8 (4-state: value at 8, mask at 9).
        let descs = [
            desc("Top", "clk", 0, 1, false),
            desc("Top", "data", 8, 8, true),
        ];
        let mut writer = FstWriter::from_writer(Cursor::new(Vec::new()), &descs);
        let mut memory = vec![0u8; 16];
        writer.dump(0, &memory).unwrap();
        memory[0] = 1;
        memory[8] = 0b1010_1100;
        writer.dump(10, &memory).unwrap();
        // Unchanged dump records nothing new; a flush in between is deferred
        // to the next timestamp and must not corrupt the section stream.
        writer.flush().unwrap();
        writer.dump(20, &memory).unwrap();
        // data becomes x/z: mask bit with value 1 is x, with value 0 is z.
        memory[8] = 0b0000_0011;
        memory[9] = 0b0000_0101;
        writer.dump(30, &memory).unwrap();
        writer.into_inner().unwrap().into_inner()
    }

    #[test]
    fn round_trips_values_through_wellen() {
        let bytes = write_basic();
        assert_eq!(
            changes(bytes.clone(), "Top", "clk"),
            [(0, "0".to_string()), (10, "1".to_string())]
        );
        assert_eq!(
            changes(bytes, "Top", "data"),
            [
                (0, "00000000".to_string()),
                (10, "10101100".to_string()),
                (30, "00000z1x".to_string()),
            ]
        );
    }

    #[test]
    fn records_the_design_timescale() {
        let descs = [desc("Top", "clk", 0, 1, false)];
        let precision = celox_design::TimePrecision::try_from(-9).unwrap();
        let mut writer =
            FstWriter::from_writer_with_time_precision(Cursor::new(Vec::new()), &descs, precision);
        writer.dump(0, &[0u8; 8]).unwrap();
        let bytes = writer.into_inner().unwrap().into_inner();
        let wave = wellen::simple::read_from_reader(Cursor::new(bytes)).unwrap();
        let timescale = wave.hierarchy().timescale().expect("timescale recorded");
        assert_eq!(timescale.unit.to_exponent(), Some(-9));
        assert_eq!(timescale.factor, 1);
    }

    #[test]
    fn drop_finalizes_the_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("drop.fst");
        let descs = [desc("Top", "clk", 0, 1, false)];
        {
            let mut writer = FstWriter::new(&path, &descs).unwrap();
            writer.dump(0, &[1u8; 8]).unwrap();
        }
        let bytes = std::fs::read(&path).unwrap();
        assert_eq!(changes(bytes, "Top", "clk"), [(0, "1".to_string())]);
    }

    #[test]
    fn checkpoints_write_unknowns_and_resume() {
        let descs = [desc("Top", "value", 0, 4, false)];
        let mut writer = FstWriter::from_writer(Cursor::new(Vec::new()), &descs);
        let memory = [0b0101u8; 8];
        writer.dump(0, &memory).unwrap();
        writer.checkpoint("dumpoff", 10, &memory, &[]).unwrap();
        writer.dump(20, &[0b1111; 8]).unwrap(); // suspended: not recorded
        writer.checkpoint("dumpon", 30, &memory, &[]).unwrap();
        let bytes = writer.into_inner().unwrap().into_inner();
        assert_eq!(
            changes(bytes, "Top", "value"),
            [
                (0, "0101".to_string()),
                (10, "xxxx".to_string()),
                (30, "0101".to_string()),
            ]
        );
    }

    #[test]
    fn rejects_decreasing_timestamps() {
        let descs = [desc("Top", "clk", 0, 1, false)];
        let mut writer = FstWriter::from_writer(Cursor::new(Vec::new()), &descs);
        writer.dump(10, &[0u8; 8]).unwrap();
        let error = writer.dump(5, &[0u8; 8]).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::InvalidInput);
        assert!(error.to_string().contains("earlier"), "{error}");
    }

    #[test]
    fn external_signals_join_the_header_before_the_first_dump() {
        let descs = [desc("Top", "clk", 0, 1, false)];
        let mut writer = FstWriter::from_writer(Cursor::new(Vec::new()), &descs);
        writer
            .add_external_signals(&[VcdExternalSignalDesc {
                scope: "Ext".into(),
                name: "probe".into(),
                width: 4,
            }])
            .unwrap();
        writer
            .dump_with_external(0, &[0u8; 8], &[(BigUint::from(9u8), BigUint::default())])
            .unwrap();
        assert!(
            writer
                .add_external_signals(&[VcdExternalSignalDesc {
                    scope: "Ext".into(),
                    name: "late".into(),
                    width: 1,
                }])
                .is_err(),
            "header is fixed after the first dump"
        );
        let bytes = writer.into_inner().unwrap().into_inner();
        assert_eq!(changes(bytes, "Ext", "probe"), [(0, "1001".to_string())]);
    }

    #[test]
    fn byte_limit_stops_recording() {
        let descs = [desc("Top", "value", 0, 8, false)];
        let mut writer = FstWriter::from_writer(Cursor::new(Vec::new()), &descs);
        writer.dump(0, &[3u8; 16]).unwrap();
        // The header alone exceeds one byte, so later dumps record nothing;
        // crucially the finished file must stay parseable.
        writer.set_byte_limit(1);
        writer.dump(10, &[7u8; 16]).unwrap();
        let bytes = writer.into_inner().unwrap().into_inner();
        assert_eq!(
            changes(bytes, "Top", "value"),
            [(0, "00000011".to_string())]
        );
    }

    #[test]
    fn restart_starts_a_fresh_file() {
        let dir = tempfile::tempdir().unwrap();
        let first = dir.path().join("first.fst");
        let second = dir.path().join("second.fst");
        let descs = [desc("Top", "clk", 0, 1, false)];
        let mut writer = FstWriter::new(&first, &descs).unwrap();
        writer.dump(0, &[0u8; 8]).unwrap();
        writer.dump(10, &[1u8; 8]).unwrap();
        writer.restart(&second).unwrap();
        writer.dump(0, &[1u8; 8]).unwrap();
        drop(writer);
        assert_eq!(
            changes(std::fs::read(&first).unwrap(), "Top", "clk"),
            [(0, "0".to_string()), (10, "1".to_string())]
        );
        assert_eq!(
            changes(std::fs::read(&second).unwrap(), "Top", "clk"),
            [(0, "1".to_string())]
        );
    }

    #[test]
    fn round_trips_diverse_widths_two_and_four_state() {
        let widths = [1usize, 3, 5, 7, 8, 9, 15, 16, 31, 32, 33, 64, 65, 128, 129];
        let mut descs = Vec::new();
        let mut offset = 0usize;
        for &w in &widths {
            let size = w.div_ceil(8);
            descs.push(desc("Top", &format!("u{w}"), offset, w, false));
            offset += size;
            descs.push(desc("Top", &format!("f{w}"), offset, w, true));
            offset += size * 2;
        }
        let mut memory = vec![0u8; offset];
        let mut writer = FstWriter::from_writer(Cursor::new(Vec::new()), &descs);
        writer.dump(0, &memory).unwrap();

        // Populate deterministic patterns at t=10 (2-state + 4-state with x/z).
        for (i, d) in descs.iter().enumerate() {
            let size = d.width.div_ceil(8);
            for b in 0..size {
                memory[d.offset + b] = ((i * 37 + b * 13 + 0x5b) & 0xff) as u8;
            }
            if d.is_4state {
                // Set a few mask bits so both x and z occur alongside 0 and 1.
                memory[d.offset + size] = 0b0000_0101;
            }
        }
        writer.dump(10, &memory).unwrap();
        let bytes = writer.into_inner().unwrap().into_inner();

        for d in &descs {
            let expected_t10: String = (0..d.width)
                .rev()
                .map(|bit| {
                    let v = (memory[d.offset + bit / 8] >> (bit % 8)) & 1;
                    let m = if d.is_4state {
                        (memory[d.offset + d.width.div_ceil(8) + bit / 8] >> (bit % 8)) & 1
                    } else {
                        0
                    };
                    match (m, v) {
                        (0, 0) => '0',
                        (0, _) => '1',
                        (_, 0) => 'z',
                        _ => 'x',
                    }
                })
                .collect();
            let got = changes(bytes.clone(), "Top", &d.name);
            assert_eq!(got.len(), 2, "signal {}", d.name);
            assert_eq!(got[0], (0, "0".repeat(d.width)), "signal {}", d.name);
            assert_eq!(got[1], (10, expected_t10), "signal {}", d.name);
        }
    }

    #[test]
    fn dynamic_aliases_and_multi_block_frame_continuity() {
        // Identical changes on a/b/c trigger VcDataDynAlias2; a small block limit
        // forces multiple value-change blocks to exercise compressed frame continuity.
        let descs = [
            desc("Top", "a", 0, 16, false),
            desc("Top", "b", 2, 16, false),
            desc("Top", "c", 4, 16, false),
            desc("Top", "steady", 6, 33, true),
        ];
        let mut writer = FstWriter::from_writer(Cursor::new(Vec::new()), &descs);
        writer.block_byte_limit = 16;

        let mut memory = vec![0u8; 24];
        // Set steady to a 4-state pattern at t=0 and leave it unchanged across blocks.
        memory[6] = 0b1010_0101;
        memory[10] = 0b0000_0001; // bit 32 = 1
        memory[11] = 0b0000_0011; // mask bits 0..1 -> bit 0 = x, bit 1 = z
        writer.dump(0, &memory).unwrap();

        for step in 1u16..=8 {
            let val = step.wrapping_mul(0x1234).to_le_bytes();
            memory[0..2].copy_from_slice(&val);
            memory[2..4].copy_from_slice(&val);
            memory[4..6].copy_from_slice(&val);
            writer.dump(u64::from(step) * 10, &memory).unwrap();
        }
        let bytes = writer.into_inner().unwrap().into_inner();
        let (vc_blocks, alias2_blocks) = count_vc_blocks(&bytes);
        assert!(
            vc_blocks >= 3,
            "expected multiple VC blocks, got {vc_blocks}"
        );
        assert!(
            alias2_blocks >= 1,
            "expected VcDataDynAlias2 blocks, got {alias2_blocks}"
        );

        let a_changes = changes(bytes.clone(), "Top", "a");
        let b_changes = changes(bytes.clone(), "Top", "b");
        let c_changes = changes(bytes.clone(), "Top", "c");
        assert_eq!(a_changes.len(), 9);
        assert_eq!(a_changes, b_changes);
        assert_eq!(a_changes, c_changes);

        let steady = changes(bytes, "Top", "steady");
        assert_eq!(steady.len(), 1);
        assert_eq!(steady[0].0, 0);
        assert!(steady[0].1.starts_with('1'));
        assert!(steady[0].1.ends_with("101001zx"), "got {}", steady[0].1);
    }

    #[test]
    fn dyn_alias2_round_trips_sparse_block_with_long_empty_runs() {
        // 40 unchanged signals between aliased signals exercise the 32..=63
        // empty-run signed-varint boundary in VcDataDynAlias2.
        let mut descs = vec![desc("Top", "first", 0, 8, false)];
        for i in 0..40usize {
            descs.push(desc("Top", &format!("idle{i}"), i + 1, 8, false));
        }
        descs.push(desc("Top", "alias_tail", 41, 8, false));

        let mut writer = FstWriter::from_writer(Cursor::new(Vec::new()), &descs);
        let mut memory = vec![0u8; 42];
        writer.dump(0, &memory).unwrap();
        writer.flush().unwrap();

        // Block 2: only `first` and `alias_tail` change identically, leaving
        // a run of 40 unchanged handles in the middle of a VcDataDynAlias2 block.
        memory[0] = 0xab;
        memory[41] = 0xab;
        writer.dump(10, &memory).unwrap();
        memory[0] = 0xcd;
        memory[41] = 0xcd;
        writer.dump(20, &memory).unwrap();

        let bytes = writer.into_inner().unwrap().into_inner();
        let (vc_blocks, alias2_blocks) = count_vc_blocks(&bytes);
        assert_eq!(vc_blocks, 2);
        assert!(alias2_blocks >= 1, "expected VcDataDynAlias2 block");

        let expected = vec![
            (0, "00000000".to_string()),
            (10, "10101011".to_string()),
            (20, "11001101".to_string()),
        ];
        assert_eq!(changes(bytes.clone(), "Top", "first"), expected);
        assert_eq!(changes(bytes.clone(), "Top", "alias_tail"), expected);
        assert_eq!(
            changes(bytes, "Top", "idle20"),
            vec![(0, "00000000".to_string())]
        );
    }

    #[test]
    fn large_unpacked_memory_stays_compact_in_single_and_multi_block_modes() {
        // Issue #7911: 524,288 x 32-bit unpacked memory (16,777,216 bits = 2 MiB)
        // with five single-word writes previously exploded to 117,491,258 bytes
        // across 7 value-change blocks.
        let words = 524_288usize;
        let mem_bytes = words * 4;
        let descs = [
            desc("tb", "mem", 0, words * 32, false),
            desc("tb", "i", mem_bytes, 32, false),
        ];

        // 1. Default 16 MiB block budget: all 5 writes fit in 1 compressed block.
        let mut memory = vec![0u8; mem_bytes + 4];
        let mut writer = FstWriter::from_writer(Cursor::new(Vec::new()), &descs);
        writer.dump(0, &memory).unwrap();
        for w in 0u32..5 {
            let off = (w as usize) * 4;
            memory[off..off + 4].copy_from_slice(&(w + 1).to_le_bytes());
            memory[mem_bytes..mem_bytes + 4].copy_from_slice(&w.to_le_bytes());
            writer.dump(u64::from(w) + 1, &memory).unwrap();
        }
        let bytes = writer.into_inner().unwrap().into_inner();
        let (vc_blocks, _) = count_vc_blocks(&bytes);
        assert_eq!(vc_blocks, 1, "5 writes to 2 MiB RAM should fit in 1 block");
        assert!(
            bytes.len() < 128 * 1024,
            "expected < 128 KiB FST, got {} bytes",
            bytes.len()
        );

        // Verify every recorded timestamp and low words of `mem` through wellen.
        let mem_changes = changes(bytes, "tb", "mem");
        assert_eq!(mem_changes.len(), 6);
        for (idx, (time, bits)) in mem_changes.iter().enumerate() {
            assert_eq!(*time, idx as u64);
            assert_eq!(bits.len(), words * 32);
            // Word 0 lives in the rightmost 32 bits of the MSB-first bit string.
            for w in 0..5usize {
                let end = bits.len() - w * 32;
                let word = u32::from_str_radix(&bits[end - 32..end], 2).unwrap();
                let expected = if w < idx { (w + 1) as u32 } else { 0 };
                assert_eq!(word, expected, "time={time} word={w}");
            }
        }

        // 2. Multi-block compression: forcing a flush after every write must still
        //    compress each 16 MiB initial frame down to ~17 KiB.
        let mut memory = vec![0u8; mem_bytes + 4];
        let mut writer = FstWriter::from_writer(Cursor::new(Vec::new()), &descs);
        writer.block_byte_limit = 1024 * 1024; // 1 MiB -> flushes between timestamps
        writer.dump(0, &memory).unwrap();
        for w in 0u32..5 {
            let off = (w as usize) * 4;
            memory[off..off + 4].copy_from_slice(&(w + 1).to_le_bytes());
            memory[mem_bytes..mem_bytes + 4].copy_from_slice(&w.to_le_bytes());
            writer.dump(u64::from(w) + 1, &memory).unwrap();
        }
        let multi = writer.into_inner().unwrap().into_inner();
        let (multi_blocks, _) = count_vc_blocks(&multi);
        assert_eq!(
            multi_blocks, 6,
            "expected one VC block per timestamp (no pre/post double-flush)"
        );
        assert!(
            multi.len() < 256 * 1024,
            "6 blocks with compressed 16 MiB frames must stay < 256 KiB, got {} bytes",
            multi.len()
        );
        let multi_i = changes(multi, "tb", "i");
        assert_eq!(multi_i.len(), 5);
    }
}
