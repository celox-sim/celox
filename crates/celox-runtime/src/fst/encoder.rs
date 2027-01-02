//! Pure-Rust FST (Fast Signal Trace) binary encoder.
//!
//! Emits standard FST files readable by GTKWave, Surfer, `fst-reader` and
//! `wellen` without any C dependencies (WASI/wasm32-safe):
//! - Header, Geometry (zlib via `miniz_oxide`), Hierarchy (`HierarchyLz4` via
//!   `lz4_flex`), Value-Change blocks (`VcData` / `VcDataDynAlias2` with
//!   streaming zlib initial frames, LZ4 value-change chains, and zlib time
//!   tables), and Blackout records.
//! - Multi-bit 2-state vectors pack directly from little-endian signal storage
//!   into FST's MSB-first packed binary format without materializing full-width
//!   ASCII bit strings.
//! - Initial frames stream-compress in 64 KiB chunks directly from compact
//!   per-signal binary state, avoiding multi-megabyte ASCII frame buffers while
//!   compressing large memories by orders of magnitude.

use crate::vcd::BINARY;
use fxhash::FxHashMap;
use miniz_oxide::DataFormat;
use miniz_oxide::deflate::core::{
    CompressionStrategy, CompressorOxide, TDEFLFlush, TDEFLStatus, compress_to_output,
};
use std::io::{self, Seek, SeekFrom, Write};

/// Target encoded chain payload budget per value-change block (16 MiB).
///
/// Checked at timestamp boundaries so every timestamp stays inside one block
/// and wide signals never trigger back-to-back pre/post flushes.
pub(super) const BLOCK_BYTE_LIMIT: usize = 16 * 1024 * 1024;

/// Safety cap on individual changes buffered in a single value-change block.
const BLOCK_CHANGE_LIMIT: usize = 2_000_000;

/// Emergency same-timestamp ceiling so a single block always stays well under
/// FST's 32-bit chain offset range (`u32::MAX`).
const HARD_BLOCK_BYTE_LIMIT: usize = 256 * 1024 * 1024;

/// Fixed FST header section length (excluding the 1-byte block tag).
const HEADER_SECTION_LEN: u64 = 329;
const VERSION_FIELD_LEN: usize = 128;
const DATE_FIELD_LEN: usize = 119;
const FRAME_CHUNK_BYTES: usize = 64 * 1024;

/// Minimum chain size worth attempting LZ4 compression on.
const MIN_LZ4_CHAIN_LEN: usize = 16;

/// Zlib level for initial frames (greedy `compress_normal` gives ~1000:1 on
/// zero/unknown RAM runs while staying fast on dense frames).
const FRAME_ZLIB_LEVEL: u8 = 2;

/// Zlib level for small metadata tables (geometry and time deltas).
const METADATA_ZLIB_LEVEL: u8 = 4;

#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum BlockType {
    Header = 0,
    VcData = 1,
    Blackout = 2,
    Geometry = 3,
    HierarchyLz4 = 6,
    VcDataDynAlias2 = 8,
}

#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ScopeType {
    VcdModule = 0,
}

#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum VarType {
    VcdWire = 16,
    GenString = 21,
}

#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum VarDir {
    Implicit = 0,
}

const HIER_SCOPE_BEGIN: u8 = 254;
const HIER_SCOPE_END: u8 = 255;
const PACK_MARKER_LZ4: u8 = b'4';
const FILE_TYPE_VERILOG: u8 = 0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Geometry {
    Fixed(u32),
    Variable,
}

impl Geometry {
    fn to_file_format(self) -> u64 {
        match self {
            Self::Fixed(width) => u64::from(width),
            Self::Variable => u64::from(u32::MAX),
        }
    }

    fn frame_bytes(self) -> u64 {
        match self {
            Self::Fixed(width) => u64::from(width),
            Self::Variable => 0,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum BitValue {
    Zero,
    One,
    X,
    Z,
}

impl BitValue {
    #[inline]
    fn from_planes(value: u8, mask: u8) -> Self {
        match (mask & 1, value & 1) {
            (0, 0) => Self::Zero,
            (0, _) => Self::One,
            (_, 0) => Self::Z,
            _ => Self::X,
        }
    }

    #[inline]
    fn to_ascii(self) -> u8 {
        match self {
            Self::Zero => b'0',
            Self::One => b'1',
            Self::X => b'x',
            Self::Z => b'z',
        }
    }

    #[inline]
    fn encode_marker(self, delta: u64) -> u64 {
        match self {
            Self::Zero => delta << 2,
            Self::One => (delta << 2) | 0b10,
            Self::X => (delta << 4) | 0b0001,
            Self::Z => (delta << 4) | 0b0011,
        }
    }
}

/// Compact per-signal value snapshot retained for the next block's initial frame.
#[derive(Clone, Debug, Default)]
enum FrameValue {
    /// Never written yet, or explicitly forced to all-`x` by `$dumpoff`.
    #[default]
    AllX,
    /// Single-bit state.
    Bit(BitValue),
    /// Multi-bit 2-state value in FST MSB-first packed layout (`width.div_ceil(8)` bytes).
    Packed(Vec<u8>),
    /// Multi-bit 4-state value with at least one `x`/`z` bit, stored as little-endian
    /// `(value, mask)` planes (`width.div_ceil(8)` bytes each).
    FourState { value: Vec<u8>, mask: Vec<u8> },
}

#[derive(Default)]
struct PendingChain {
    data: Vec<u8>,
    last_time_index: Option<usize>,
    latest: Option<FrameValue>,
}

struct BlackoutEvent {
    is_on: bool,
    time: u64,
}

#[derive(Clone, Copy)]
enum ChainIndexEntry {
    Empty,
    Data { offset: u64 },
    Alias { target: u32 },
}

/// Pure-Rust FST file writer.
pub(super) struct FstEncoder<W: Write + Seek> {
    output: W,
    header_offset: u64,
    bytes_written: u64,
    header_written: bool,
    timescale_exponent: i8,
    block_byte_limit: usize,

    // Hierarchy & geometry definitions accumulated before `write_header`.
    scope_depth: usize,
    scope_count: u64,
    var_count: u64,
    hierarchy_raw: Vec<u8>,
    geometry: Vec<Geometry>,

    // Value-change block buffering.
    frame_state: Vec<FrameValue>,
    pending_chains: Vec<PendingChain>,
    pending_times: Vec<u64>,
    pending_time_data: Vec<u8>,
    pending_chain_bytes: usize,
    pending_change_count: usize,
    vc_section_count: u64,
    first_change_time: Option<u64>,
    last_change_time: Option<u64>,
    blackouts: Vec<BlackoutEvent>,

    // Reusable streaming compression resources (lazily allocated on first block flush).
    zlib_compressor: Option<Box<CompressorOxide>>,
    frame_chunk: Vec<u8>,
}

impl<W: Write + Seek> FstEncoder<W> {
    pub(super) fn with_block_byte_limit(
        output: W,
        timescale_exponent: i8,
        block_byte_limit: usize,
    ) -> Self {
        Self {
            output,
            header_offset: 0,
            bytes_written: 0,
            header_written: false,
            timescale_exponent,
            block_byte_limit: block_byte_limit.max(1),
            scope_depth: 0,
            scope_count: 0,
            var_count: 0,
            hierarchy_raw: Vec::new(),
            geometry: Vec::new(),
            frame_state: Vec::new(),
            pending_chains: Vec::new(),
            pending_times: Vec::new(),
            pending_time_data: Vec::new(),
            pending_chain_bytes: 0,
            pending_change_count: 0,
            vc_section_count: 0,
            first_change_time: None,
            last_change_time: None,
            blackouts: Vec::new(),
            zlib_compressor: None,
            frame_chunk: Vec::new(),
        }
    }

    pub(super) fn bytes_written(&self) -> u64 {
        self.bytes_written
    }

    fn write_bytes(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.output.write_all(bytes)?;
        self.bytes_written = self.bytes_written.saturating_add(bytes.len() as u64);
        Ok(())
    }

    pub(super) fn begin_scope(&mut self, name: &str) -> io::Result<()> {
        if self.header_written {
            return Err(invalid_input("cannot modify FST hierarchy after header"));
        }
        validate_c_str("scope name", name)?;
        self.hierarchy_raw.push(HIER_SCOPE_BEGIN);
        self.hierarchy_raw.push(ScopeType::VcdModule as u8);
        self.hierarchy_raw.extend_from_slice(name.as_bytes());
        self.hierarchy_raw.push(0);
        self.hierarchy_raw.push(0); // empty component name
        self.scope_depth += 1;
        self.scope_count += 1;
        Ok(())
    }

    pub(super) fn end_scope(&mut self) -> io::Result<()> {
        if self.header_written {
            return Err(invalid_input("cannot modify FST hierarchy after header"));
        }
        if self.scope_depth == 0 {
            return Err(invalid_input("FST scope stack underflow"));
        }
        self.scope_depth -= 1;
        self.hierarchy_raw.push(HIER_SCOPE_END);
        Ok(())
    }

    /// Declares a variable inside the active scope and returns its 1-based handle.
    pub(super) fn add_variable(
        &mut self,
        var_type: VarType,
        name: &str,
        geometry: Geometry,
    ) -> io::Result<u32> {
        if self.header_written {
            return Err(invalid_input("cannot modify FST hierarchy after header"));
        }
        if self.scope_depth == 0 {
            return Err(invalid_input("FST variable requires an active scope"));
        }
        validate_c_str("variable name", name)?;
        let storage_len = match (var_type, geometry) {
            (VarType::GenString, Geometry::Variable) => 0u64,
            (VarType::VcdWire, Geometry::Fixed(width)) if width > 0 && width < u32::MAX => {
                u64::from(width)
            }
            _ => {
                return Err(invalid_input("invalid FST variable type or geometry width"));
            }
        };

        let handle = u32::try_from(self.geometry.len() + 1)
            .map_err(|_| invalid_input("FST handle count exceeds u32 range"))?;
        self.geometry.push(geometry);
        self.var_count += 1;

        self.hierarchy_raw.push(var_type as u8);
        self.hierarchy_raw.push(VarDir::Implicit as u8);
        self.hierarchy_raw.extend_from_slice(name.as_bytes());
        self.hierarchy_raw.push(0);
        encode_varint(storage_len, &mut self.hierarchy_raw);
        encode_varint(0, &mut self.hierarchy_raw); // non-alias

        Ok(handle)
    }

    /// Writes the Header, Geometry, and Hierarchy blocks so value changes can begin.
    pub(super) fn write_header(&mut self, version: &str, date: &str) -> io::Result<()> {
        if self.header_written {
            return Err(invalid_input("FST header already written"));
        }
        if self.scope_depth != 0 {
            return Err(invalid_input("unclosed FST scope before header"));
        }

        self.header_offset = self.output.stream_position()?;

        // 1. Header block (1 + 329 = 330 bytes).
        let mut header_buf = [0u8; 1 + HEADER_SECTION_LEN as usize];
        header_buf[0] = BlockType::Header as u8;
        header_buf[1..9].copy_from_slice(&HEADER_SECTION_LEN.to_be_bytes());
        // start_time [9..17] = 0, end_time [17..25] = 0
        header_buf[25..33].copy_from_slice(&std::f64::consts::E.to_le_bytes());
        // memory_used [33..41] = 0
        header_buf[41..49].copy_from_slice(&self.scope_count.to_be_bytes());
        header_buf[49..57].copy_from_slice(&self.var_count.to_be_bytes());
        let max_handle = self.geometry.len() as u64;
        header_buf[57..65].copy_from_slice(&max_handle.to_be_bytes());
        // vc_section_count [65..73] = 0
        header_buf[73] = self.timescale_exponent as u8;
        write_fixed_c_str(&mut header_buf[74..74 + VERSION_FIELD_LEN], version);
        write_fixed_c_str(
            &mut header_buf[74 + VERSION_FIELD_LEN..74 + VERSION_FIELD_LEN + DATE_FIELD_LEN],
            date,
        );
        header_buf[321] = FILE_TYPE_VERILOG;
        // time_zero [322..330] = 0
        self.write_bytes(&header_buf)?;

        // 2. Geometry block (zlib-compressed when smaller than raw).
        let mut geom_raw = Vec::with_capacity(self.geometry.len().saturating_mul(2));
        for &entry in &self.geometry {
            encode_varint(entry.to_file_format(), &mut geom_raw);
        }
        let geom_uncompressed_len = geom_raw.len() as u64;
        let geom_payload = zlib_compress_if_smaller(&geom_raw, METADATA_ZLIB_LEVEL);
        let geom_section_len = 24u64
            .checked_add(geom_payload.len() as u64)
            .ok_or_else(|| invalid_data("FST geometry section length overflow"))?;
        let mut geom_header = [0u8; 25];
        geom_header[0] = BlockType::Geometry as u8;
        geom_header[1..9].copy_from_slice(&geom_section_len.to_be_bytes());
        geom_header[9..17].copy_from_slice(&geom_uncompressed_len.to_be_bytes());
        geom_header[17..25].copy_from_slice(&max_handle.to_be_bytes());
        self.write_bytes(&geom_header)?;
        self.write_bytes(&geom_payload)?;

        // 3. Hierarchy block (LZ4-compressed).
        let hier_raw = std::mem::take(&mut self.hierarchy_raw);
        let hier_uncompressed_len = hier_raw.len() as u64;
        let hier_compressed = lz4_flex::block::compress(&hier_raw);
        let hier_section_len = 16u64
            .checked_add(hier_compressed.len() as u64)
            .ok_or_else(|| invalid_data("FST hierarchy section length overflow"))?;
        let mut hier_header = [0u8; 17];
        hier_header[0] = BlockType::HierarchyLz4 as u8;
        hier_header[1..9].copy_from_slice(&hier_section_len.to_be_bytes());
        hier_header[9..17].copy_from_slice(&hier_uncompressed_len.to_be_bytes());
        self.write_bytes(&hier_header)?;
        self.write_bytes(&hier_compressed)?;

        // Allocate compact per-handle state & pending chains.
        let handle_count = self.geometry.len();
        self.frame_state = vec![FrameValue::AllX; handle_count];
        self.pending_chains = (0..handle_count).map(|_| PendingChain::default()).collect();
        self.header_written = true;
        Ok(())
    }

    fn prepare_change(&mut self, timestamp: u64, handle: u32) -> io::Result<(usize, usize)> {
        if !self.header_written {
            return Err(invalid_input("cannot emit FST changes before header"));
        }
        if let Some(prev) = self.last_change_time
            && timestamp < prev
        {
            return Err(invalid_input(format!(
                "FST timestamp {timestamp} is earlier than {prev}"
            )));
        }
        let geom_index = handle
            .checked_sub(1)
            .map(|i| i as usize)
            .filter(|&i| i < self.geometry.len())
            .ok_or_else(|| invalid_input(format!("FST handle {handle} out of range")))?;

        // Flush cleanly at timestamp boundaries once the block budget is reached,
        // or immediately if a single timestamp approaches the hard 32-bit offset ceiling.
        let new_timestamp = self.pending_times.last().copied() != Some(timestamp);
        if self.pending_change_count != 0
            && ((new_timestamp
                && (self.pending_chain_bytes >= self.block_byte_limit
                    || self.pending_change_count >= BLOCK_CHANGE_LIMIT))
                || self.pending_chain_bytes >= HARD_BLOCK_BYTE_LIMIT)
        {
            self.flush_value_changes()?;
        }

        let time_index = self.queue_time(timestamp);
        Ok((geom_index, time_index))
    }

    #[inline]
    fn queue_time(&mut self, timestamp: u64) -> usize {
        if self.pending_times.last().copied() == Some(timestamp) {
            return self.pending_times.len() - 1;
        }
        let delta = match self.pending_times.last().copied() {
            Some(prev) => timestamp - prev,
            None => timestamp,
        };
        encode_varint(delta, &mut self.pending_time_data);
        self.pending_times.push(timestamp);
        self.pending_times.len() - 1
    }

    /// Records a bit-vector change directly from little-endian `(value, mask)` planes.
    ///
    /// `value` (and `mask`, when `Some`) must have length `width.div_ceil(8)` with
    /// unused high bits of the final byte cleared.
    pub(super) fn emit_planes(
        &mut self,
        timestamp: u64,
        handle: u32,
        value: &[u8],
        mask: Option<&[u8]>,
    ) -> io::Result<()> {
        let (geom_index, time_index) = self.prepare_change(timestamp, handle)?;
        let Geometry::Fixed(width_u32) = self.geometry[geom_index] else {
            return Err(invalid_input("emit_planes requires fixed-width geometry"));
        };
        let width = width_u32 as usize;
        let byte_len = width.div_ceil(8);
        debug_assert_eq!(value.len(), byte_len);
        if let Some(m) = mask {
            debug_assert_eq!(m.len(), byte_len);
        }

        let chain = &mut self.pending_chains[geom_index];
        let delta = match chain.last_time_index {
            Some(prev) => (time_index - prev) as u64,
            None => time_index as u64,
        };
        let old_len = chain.data.len();

        if width == 1 {
            let bit = BitValue::from_planes(value[0], mask.map_or(0, |m| m[0]));
            encode_varint(bit.encode_marker(delta), &mut chain.data);
            chain.latest = Some(FrameValue::Bit(bit));
        } else if let Some(mask) = mask.filter(|m| m.iter().any(|&b| b != 0)) {
            // 4-state value containing at least one X/Z bit: marker has bit 0 = 1,
            // followed by `width` ASCII bytes MSB-first.
            encode_varint((delta << 1) | 1, &mut chain.data);
            append_four_state_ascii(value, mask, width, &mut chain.data);
            match &mut chain.latest {
                Some(FrameValue::FourState {
                    value: dst_val,
                    mask: dst_mask,
                }) => {
                    dst_val.clear();
                    dst_val.extend_from_slice(value);
                    dst_mask.clear();
                    dst_mask.extend_from_slice(mask);
                }
                slot => {
                    *slot = Some(FrameValue::FourState {
                        value: value.to_vec(),
                        mask: mask.to_vec(),
                    });
                }
            }
        } else {
            // Pure 2-state value: marker has bit 0 = 0, followed by `byte_len`
            // MSB-first packed binary bytes (no ASCII intermediate).
            encode_varint(delta << 1, &mut chain.data);
            let packed_start = chain.data.len();
            pack_le_planes_msb_first(value, width, &mut chain.data);
            let packed_slice = &chain.data[packed_start..packed_start + byte_len];
            match &mut chain.latest {
                Some(FrameValue::Packed(dst)) => {
                    dst.clear();
                    dst.extend_from_slice(packed_slice);
                }
                slot => {
                    *slot = Some(FrameValue::Packed(packed_slice.to_vec()));
                }
            }
        }

        chain.last_time_index = Some(time_index);
        self.pending_chain_bytes = self
            .pending_chain_bytes
            .saturating_add(chain.data.len() - old_len);
        self.pending_change_count = self.pending_change_count.saturating_add(1);
        self.first_change_time.get_or_insert(timestamp);
        self.last_change_time = Some(timestamp);
        Ok(())
    }

    /// Records an all-`x` value change (used by `$dumpoff`) without allocating a
    /// full-width ASCII snapshot in `FrameValue`.
    pub(super) fn emit_all_x(&mut self, timestamp: u64, handle: u32) -> io::Result<()> {
        let (geom_index, time_index) = self.prepare_change(timestamp, handle)?;
        let Geometry::Fixed(width_u32) = self.geometry[geom_index] else {
            return Err(invalid_input("emit_all_x requires fixed-width geometry"));
        };
        let width = width_u32 as usize;
        let chain = &mut self.pending_chains[geom_index];
        let delta = match chain.last_time_index {
            Some(prev) => (time_index - prev) as u64,
            None => time_index as u64,
        };
        let old_len = chain.data.len();

        if width == 1 {
            encode_varint(BitValue::X.encode_marker(delta), &mut chain.data);
            chain.latest = Some(FrameValue::Bit(BitValue::X));
        } else {
            encode_varint((delta << 1) | 1, &mut chain.data);
            let start = chain.data.len();
            chain.data.resize(start + width, b'x');
            chain.latest = Some(FrameValue::AllX);
        }

        chain.last_time_index = Some(time_index);
        self.pending_chain_bytes = self
            .pending_chain_bytes
            .saturating_add(chain.data.len() - old_len);
        self.pending_change_count = self.pending_change_count.saturating_add(1);
        self.first_change_time.get_or_insert(timestamp);
        self.last_change_time = Some(timestamp);
        Ok(())
    }

    /// Records a variable-length string change.
    pub(super) fn emit_string(
        &mut self,
        timestamp: u64,
        handle: u32,
        bytes: &[u8],
    ) -> io::Result<()> {
        let (geom_index, time_index) = self.prepare_change(timestamp, handle)?;
        if self.geometry[geom_index] != Geometry::Variable {
            return Err(invalid_input(
                "emit_string requires variable-length geometry",
            ));
        }
        let chain = &mut self.pending_chains[geom_index];
        let delta = match chain.last_time_index {
            Some(prev) => (time_index - prev) as u64,
            None => time_index as u64,
        };
        let old_len = chain.data.len();

        encode_varint(delta << 1, &mut chain.data);
        encode_varint(bytes.len() as u64, &mut chain.data);
        chain.data.extend_from_slice(bytes);

        chain.last_time_index = Some(time_index);
        self.pending_chain_bytes = self
            .pending_chain_bytes
            .saturating_add(chain.data.len() - old_len);
        self.pending_change_count = self.pending_change_count.saturating_add(1);
        self.first_change_time.get_or_insert(timestamp);
        self.last_change_time = Some(timestamp);
        Ok(())
    }

    /// Records a `$dumpon`/`$dumpoff` transition for the FST blackout block.
    pub(super) fn emit_dump_active(&mut self, timestamp: u64, is_on: bool) -> io::Result<()> {
        if !self.header_written {
            return Err(invalid_input("cannot emit FST blackout before header"));
        }
        if let Some(prev) = self.last_change_time
            && timestamp < prev
        {
            return Err(invalid_input(format!(
                "FST timestamp {timestamp} is earlier than {prev}"
            )));
        }
        self.blackouts.push(BlackoutEvent {
            is_on,
            time: timestamp,
        });
        self.first_change_time.get_or_insert(timestamp);
        self.last_change_time = Some(timestamp);
        Ok(())
    }

    /// Flushes pending value changes, patches the header, and flushes the sink.
    pub(super) fn flush(&mut self) -> io::Result<()> {
        self.flush_value_changes()?;
        self.patch_header()?;
        self.output.flush()
    }

    /// Finalizes the stream (value changes, blackout block, header patch) and
    /// returns the underlying writer.
    pub(super) fn finish(mut self) -> io::Result<W> {
        if !self.header_written {
            return Err(invalid_input("cannot finish FST stream before header"));
        }
        self.flush_value_changes()?;
        self.write_blackout_block()?;
        self.patch_header()?;
        self.output.flush()?;
        Ok(self.output)
    }

    fn flush_value_changes(&mut self) -> io::Result<()> {
        if self.pending_change_count == 0 {
            return Ok(());
        }
        debug_assert!(!self.pending_times.is_empty());
        let max_handle = self.geometry.len() as u64;
        if max_handle == 0 {
            return Err(invalid_data("cannot emit FST block with zero handles"));
        }

        // 1. Stream-compress the initial frame directly from `self.frame_state`.
        let frame_uncompressed_len: u64 = self.geometry.iter().map(|g| g.frame_bytes()).sum();
        let frame_compressed = self.compress_initial_frame(frame_uncompressed_len);
        let frame_compressed_len = frame_compressed
            .as_ref()
            .map_or(frame_uncompressed_len, |buf| buf.len() as u64);

        // 2. Deduplicate and LZ4-compress value-change chains.
        let mut required_memory = 0u64;
        let mut chain_buffer = Vec::with_capacity(self.pending_chain_bytes.min(1024 * 1024));
        let mut index_entries = Vec::with_capacity(self.pending_chains.len());
        let mut canonical_chains: FxHashMap<&[u8], u32> =
            FxHashMap::with_capacity_and_hasher(self.pending_chains.len(), Default::default());
        let mut has_dynamic_aliases = false;

        for (handle_index, chain) in self.pending_chains.iter().enumerate() {
            if chain.data.is_empty() {
                index_entries.push(ChainIndexEntry::Empty);
                continue;
            }
            let raw_len = u64::try_from(chain.data.len())
                .map_err(|_| invalid_data("FST chain payload exceeds u64"))?;
            required_memory = required_memory
                .checked_add(raw_len)
                .ok_or_else(|| invalid_data("FST traversal memory overflow"))?;

            if let Some(&target) = canonical_chains.get(chain.data.as_slice()) {
                index_entries.push(ChainIndexEntry::Alias { target });
                has_dynamic_aliases = true;
                continue;
            }

            let handle = (handle_index + 1) as u32;
            canonical_chains.insert(chain.data.as_slice(), handle);

            let offset = chain_buffer.len() as u64;
            if chain.data.len() >= MIN_LZ4_CHAIN_LEN {
                let compressed = lz4_flex::block::compress(&chain.data);
                if compressed.len() < chain.data.len() {
                    encode_varint(raw_len, &mut chain_buffer);
                    chain_buffer.extend_from_slice(&compressed);
                } else {
                    encode_varint(0, &mut chain_buffer);
                    chain_buffer.extend_from_slice(&chain.data);
                }
            } else {
                encode_varint(0, &mut chain_buffer);
                chain_buffer.extend_from_slice(&chain.data);
            }
            index_entries.push(ChainIndexEntry::Data { offset });
        }

        // Verify the total chain section fits within FST's 32-bit offset table.
        if 1u64.saturating_add(chain_buffer.len() as u64) > u64::from(u32::MAX) {
            return Err(invalid_data("FST chain buffer exceeds 32-bit offset range"));
        }

        // 3. Encode the chain index table.
        let (block_type, index_bytes) = if has_dynamic_aliases {
            (
                BlockType::VcDataDynAlias2,
                encode_chain_index_dyn_alias2(&index_entries)?,
            )
        } else {
            (BlockType::VcData, encode_chain_index(&index_entries)?)
        };
        let index_length = index_bytes.len() as u64;

        // 4. Compress the time delta table with zlib when smaller.
        let time_uncompressed_len = self.pending_time_data.len() as u64;
        let time_payload = zlib_compress_if_smaller(&self.pending_time_data, METADATA_ZLIB_LEVEL);
        let time_compressed_len = time_payload.len() as u64;
        let time_item_count = self.pending_times.len() as u64;

        // 5. Assemble the small block preamble and emit the entire section directly
        //    to `self.output` without cloning `chain_buffer` or `frame_compressed`.
        let begin_time = self.pending_times[0];
        let end_time = *self
            .pending_times
            .last()
            .expect("pending_times is non-empty");

        let mut vc_preamble = Vec::with_capacity(64);
        vc_preamble.extend_from_slice(&begin_time.to_be_bytes());
        vc_preamble.extend_from_slice(&end_time.to_be_bytes());
        vc_preamble.extend_from_slice(&required_memory.to_be_bytes());
        encode_varint(frame_uncompressed_len, &mut vc_preamble);
        encode_varint(frame_compressed_len, &mut vc_preamble);
        encode_varint(max_handle, &mut vc_preamble);

        let mut vc_mid = Vec::with_capacity(16);
        encode_varint(max_handle, &mut vc_mid);
        vc_mid.push(PACK_MARKER_LZ4);

        let section_length = 8u64
            .checked_add(vc_preamble.len() as u64)
            .and_then(|v| v.checked_add(frame_compressed_len))
            .and_then(|v| v.checked_add(vc_mid.len() as u64))
            .and_then(|v| v.checked_add(chain_buffer.len() as u64))
            .and_then(|v| v.checked_add(index_length))
            .and_then(|v| v.checked_add(8))
            .and_then(|v| v.checked_add(time_compressed_len))
            .and_then(|v| v.checked_add(24))
            .ok_or_else(|| invalid_data("FST value-change block length overflow"))?;

        let mut block_header = [0u8; 9];
        block_header[0] = block_type as u8;
        block_header[1..9].copy_from_slice(&section_length.to_be_bytes());
        self.write_bytes(&block_header)?;
        self.write_bytes(&vc_preamble)?;

        if let Some(compressed) = frame_compressed {
            self.write_bytes(&compressed)?;
        } else if frame_uncompressed_len > 0 {
            self.write_raw_initial_frame()?;
        }

        self.write_bytes(&vc_mid)?;
        self.write_bytes(&chain_buffer)?;
        self.write_bytes(&index_bytes)?;

        let mut trailer = Vec::with_capacity(32 + time_payload.len());
        trailer.extend_from_slice(&index_length.to_be_bytes());
        trailer.extend_from_slice(&time_payload);
        trailer.extend_from_slice(&time_uncompressed_len.to_be_bytes());
        trailer.extend_from_slice(&time_compressed_len.to_be_bytes());
        trailer.extend_from_slice(&time_item_count.to_be_bytes());
        self.write_bytes(&trailer)?;

        // 6. Advance `frame_state` to end-of-block values by moving `latest` in O(1),
        //    and reset pending chain buffers.
        for (frame_slot, chain) in self.frame_state.iter_mut().zip(&mut self.pending_chains) {
            if let Some(latest) = chain.latest.take() {
                *frame_slot = latest;
            }
            chain.data.clear();
            chain.last_time_index = None;
        }
        self.pending_times.clear();
        self.pending_time_data.clear();
        self.pending_chain_bytes = 0;
        self.pending_change_count = 0;
        self.vc_section_count = self
            .vc_section_count
            .checked_add(1)
            .ok_or_else(|| invalid_data("FST vc section count overflow"))?;
        Ok(())
    }

    /// Stream-compresses the initial frame using pure-Rust zlib (`miniz_oxide`).
    ///
    /// Returns `Some(compressed)` only when strictly smaller than `uncompressed_len`,
    /// or `None` when raw emission should be used (empty, tiny, or incompressible).
    fn compress_initial_frame(&mut self, uncompressed_len: u64) -> Option<Vec<u8>> {
        if uncompressed_len <= 16 {
            // An RFC 1950 zlib stream adds at least 6 bytes of header/trailer overhead,
            // so tiny frames rarely benefit; still allow compression above 16 bytes.
            return None;
        }
        let max_compressed = usize::try_from(uncompressed_len).ok()?;

        let compressor = self.zlib_compressor.get_or_insert_with(|| {
            Box::new(CompressorOxide::with_params(
                DataFormat::Zlib,
                FRAME_ZLIB_LEVEL,
                CompressionStrategy::Default,
                15,
            ))
        });
        compressor.reset();

        if self.frame_chunk.len() < FRAME_CHUNK_BYTES {
            self.frame_chunk.resize(FRAME_CHUNK_BYTES, 0);
        }

        let mut compressed = Vec::with_capacity(max_compressed.min(64 * 1024));
        let mut aborted = false;
        let mut filled = 0usize;

        for (geom, state) in self.geometry.iter().zip(&self.frame_state) {
            let Geometry::Fixed(width_u32) = *geom else {
                continue;
            };
            let width = width_u32 as usize;
            let ok = stream_frame_value(state, width, &mut self.frame_chunk, &mut filled, |buf| {
                feed_zlib_chunk(compressor, buf, &mut compressed, max_compressed)
            });
            if !ok {
                aborted = true;
                break;
            }
        }

        if !aborted && filled > 0 {
            if !feed_zlib_chunk(
                compressor,
                &self.frame_chunk[..filled],
                &mut compressed,
                max_compressed,
            ) {
                aborted = true;
            }
        }

        if !aborted && finish_zlib_stream(compressor, &mut compressed, max_compressed) {
            Some(compressed)
        } else {
            None
        }
    }

    /// Streams the raw uncompressed initial frame directly to `self.output` in
    /// 64 KiB chunks (used for tiny frames or incompressible fallback).
    fn write_raw_initial_frame(&mut self) -> io::Result<()> {
        if self.frame_chunk.len() < FRAME_CHUNK_BYTES {
            self.frame_chunk.resize(FRAME_CHUNK_BYTES, 0);
        }
        let mut chunk = std::mem::take(&mut self.frame_chunk);
        let mut filled = 0usize;
        let mut io_err: Option<io::Error> = None;

        for (geom, state) in self.geometry.iter().zip(&self.frame_state) {
            let Geometry::Fixed(width_u32) = *geom else {
                continue;
            };
            let width = width_u32 as usize;
            let ok = stream_frame_value(state, width, &mut chunk, &mut filled, |buf| {
                match self.output.write_all(buf) {
                    Ok(()) => {
                        self.bytes_written = self.bytes_written.saturating_add(buf.len() as u64);
                        true
                    }
                    Err(err) => {
                        io_err = Some(err);
                        false
                    }
                }
            });
            if !ok {
                break;
            }
        }

        if io_err.is_none() && filled > 0 {
            if let Err(err) = self.output.write_all(&chunk[..filled]) {
                io_err = Some(err);
            } else {
                self.bytes_written = self.bytes_written.saturating_add(filled as u64);
            }
        }

        self.frame_chunk = chunk;
        match io_err {
            Some(err) => Err(err),
            None => Ok(()),
        }
    }

    fn write_blackout_block(&mut self) -> io::Result<()> {
        if self.blackouts.is_empty() {
            return Ok(());
        }
        let events = std::mem::take(&mut self.blackouts);
        let mut payload = Vec::with_capacity(events.len() * 3 + 4);
        encode_varint(events.len() as u64, &mut payload);
        let mut prev = 0u64;
        for event in events {
            payload.push(u8::from(event.is_on));
            let delta = event
                .time
                .checked_sub(prev)
                .ok_or_else(|| invalid_data("FST blackout timestamps must be non-decreasing"))?;
            encode_varint(delta, &mut payload);
            prev = event.time;
        }
        let section_length = 8u64
            .checked_add(payload.len() as u64)
            .ok_or_else(|| invalid_data("FST blackout block length overflow"))?;
        let mut header = [0u8; 9];
        header[0] = BlockType::Blackout as u8;
        header[1..9].copy_from_slice(&section_length.to_be_bytes());
        self.write_bytes(&header)?;
        self.write_bytes(&payload)?;
        Ok(())
    }

    fn patch_header(&mut self) -> io::Result<()> {
        if !self.header_written {
            return Ok(());
        }
        let end_position = self.output.stream_position()?;
        let start_time = self.first_change_time.unwrap_or(0);
        let end_time = self.last_change_time.unwrap_or(0);
        let max_handle = self.geometry.len() as u64;

        self.output.seek(SeekFrom::Start(self.header_offset + 9))?;
        self.output.write_all(&start_time.to_be_bytes())?;
        self.output.write_all(&end_time.to_be_bytes())?;
        self.output.seek(SeekFrom::Start(self.header_offset + 41))?;
        self.output.write_all(&self.scope_count.to_be_bytes())?;
        self.output.write_all(&self.var_count.to_be_bytes())?;
        self.output.write_all(&max_handle.to_be_bytes())?;
        self.output
            .write_all(&self.vc_section_count.to_be_bytes())?;
        self.output.seek(SeekFrom::Start(end_position))?;
        Ok(())
    }
}

/// Feeds ASCII frame bytes for one fixed-width signal into `chunk`, flushing full
/// `chunk` slices to `sink`. Returns `false` if `sink` aborts early.
fn stream_frame_value(
    value: &FrameValue,
    width: usize,
    chunk: &mut [u8],
    filled: &mut usize,
    mut sink: impl FnMut(&[u8]) -> bool,
) -> bool {
    let flush =
        |chunk: &mut [u8], filled: &mut usize, sink: &mut dyn FnMut(&[u8]) -> bool| -> bool {
            if *filled == 0 {
                return true;
            }
            let ok = sink(&chunk[..*filled]);
            *filled = 0;
            ok
        };

    match value {
        FrameValue::AllX => {
            let mut remaining = width;
            while remaining > 0 {
                let space = chunk.len() - *filled;
                if space == 0 && !flush(chunk, filled, &mut sink) {
                    return false;
                }
                let take = remaining.min(chunk.len() - *filled);
                chunk[*filled..*filled + take].fill(b'x');
                *filled += take;
                remaining -= take;
            }
            true
        }
        FrameValue::Bit(bit) => {
            debug_assert_eq!(width, 1);
            if *filled == chunk.len() && !flush(chunk, filled, &mut sink) {
                return false;
            }
            chunk[*filled] = bit.to_ascii();
            *filled += 1;
            true
        }
        FrameValue::Packed(packed) => {
            let full_bytes = width / 8;
            let rem_bits = width % 8;
            for &byte in &packed[..full_bytes] {
                if chunk.len() - *filled < 8 && !flush(chunk, filled, &mut sink) {
                    return false;
                }
                chunk[*filled..*filled + 8].copy_from_slice(&BINARY[byte as usize]);
                *filled += 8;
            }
            if rem_bits != 0 {
                if chunk.len() - *filled < rem_bits && !flush(chunk, filled, &mut sink) {
                    return false;
                }
                let last = packed[full_bytes];
                chunk[*filled..*filled + rem_bits]
                    .copy_from_slice(&BINARY[last as usize][..rem_bits]);
                *filled += rem_bits;
            }
            true
        }
        FrameValue::FourState {
            value: val_plane,
            mask: mask_plane,
        } => {
            for bit in (0..width).rev() {
                if *filled == chunk.len() && !flush(chunk, filled, &mut sink) {
                    return false;
                }
                let v = (val_plane[bit / 8] >> (bit % 8)) & 1;
                let m = (mask_plane[bit / 8] >> (bit % 8)) & 1;
                chunk[*filled] = match (m, v) {
                    (0, 0) => b'0',
                    (0, _) => b'1',
                    (_, 0) => b'z',
                    _ => b'x',
                };
                *filled += 1;
            }
            true
        }
    }
}

/// Packs little-endian `value` plane (`width.div_ceil(8)` bytes) directly into
/// FST's MSB-first packed binary format (left-aligned within the final byte).
pub(super) fn pack_le_planes_msb_first(value: &[u8], width: usize, out: &mut Vec<u8>) {
    let size = width.div_ceil(8);
    debug_assert_eq!(value.len(), size);
    let rem = width % 8;
    let start = out.len();
    out.resize(start + size, 0);
    let dst = &mut out[start..start + size];
    if rem == 0 {
        for (dst_byte, &src_byte) in dst.iter_mut().zip(value.iter().rev()) {
            *dst_byte = src_byte;
        }
    } else {
        let shift = 8 - rem;
        for (k, dst_byte) in dst.iter_mut().enumerate() {
            let src_idx = size - 1 - k;
            let hi = value[src_idx] << shift;
            let lo = if src_idx > 0 {
                value[src_idx - 1] >> rem
            } else {
                0
            };
            *dst_byte = hi | lo;
        }
    }
}

fn append_four_state_ascii(value: &[u8], mask: &[u8], width: usize, out: &mut Vec<u8>) {
    let start = out.len();
    out.resize(start + width, 0);
    for (dst, bit) in out[start..].iter_mut().zip((0..width).rev()) {
        let v = (value[bit / 8] >> (bit % 8)) & 1;
        let m = (mask[bit / 8] >> (bit % 8)) & 1;
        *dst = match (m, v) {
            (0, 0) => b'0',
            (0, _) => b'1',
            (_, 0) => b'z',
            _ => b'x',
        };
    }
}

fn feed_zlib_chunk(
    compressor: &mut CompressorOxide,
    mut slice: &[u8],
    out: &mut Vec<u8>,
    max_len: usize,
) -> bool {
    while !slice.is_empty() {
        let (status, consumed) = compress_to_output(compressor, slice, TDEFLFlush::None, |chunk| {
            if out.len().saturating_add(chunk.len()) >= max_len {
                return false;
            }
            out.extend_from_slice(chunk);
            true
        });
        if status != TDEFLStatus::Okay {
            return false;
        }
        slice = &slice[consumed..];
    }
    true
}

fn finish_zlib_stream(compressor: &mut CompressorOxide, out: &mut Vec<u8>, max_len: usize) -> bool {
    loop {
        let (status, _) = compress_to_output(compressor, &[], TDEFLFlush::Finish, |chunk| {
            if out.len().saturating_add(chunk.len()) >= max_len {
                return false;
            }
            out.extend_from_slice(chunk);
            true
        });
        match status {
            TDEFLStatus::Done => return out.len() < max_len,
            TDEFLStatus::Okay => continue,
            _ => return false,
        }
    }
}

fn zlib_compress_if_smaller(raw: &[u8], level: u8) -> Vec<u8> {
    if raw.len() <= 16 {
        return raw.to_vec();
    }
    let compressed = miniz_oxide::deflate::compress_to_vec_zlib(raw, level);
    if compressed.len() < raw.len() {
        compressed
    } else {
        raw.to_vec()
    }
}

fn encode_chain_index(entries: &[ChainIndexEntry]) -> io::Result<Vec<u8>> {
    const PACK_MARKER_PREFIX: u64 = 1;

    let mut out = Vec::with_capacity(entries.len());
    let mut empty_run = 0u64;
    let mut last_offset = 0u64;
    let mut seen_data = false;

    for &entry in entries {
        match entry {
            ChainIndexEntry::Empty => empty_run += 1,
            ChainIndexEntry::Data { offset } => {
                if empty_run > 0 {
                    encode_varint(empty_run << 1, &mut out);
                    empty_run = 0;
                }
                let absolute = PACK_MARKER_PREFIX
                    .checked_add(offset)
                    .ok_or_else(|| invalid_data("FST chain offset overflow"))?;
                let delta = if seen_data {
                    absolute
                        .checked_sub(last_offset)
                        .ok_or_else(|| invalid_data("FST chain offsets must be non-decreasing"))?
                } else {
                    absolute
                };
                encode_varint((delta << 1) | 1, &mut out);
                last_offset = absolute;
                seen_data = true;
            }
            ChainIndexEntry::Alias { .. } => {
                return Err(invalid_data(
                    "unexpected alias in non-alias FST chain index",
                ));
            }
        }
    }

    if empty_run > 0 {
        encode_varint(empty_run << 1, &mut out);
    }
    Ok(out)
}

fn encode_chain_index_dyn_alias2(entries: &[ChainIndexEntry]) -> io::Result<Vec<u8>> {
    const PACK_MARKER_PREFIX: u64 = 1;

    let flush_empty = |empty_run: &mut u64, out: &mut Vec<u8>| -> io::Result<()> {
        if *empty_run > 0 {
            let encoded = i64::try_from(*empty_run)
                .ok()
                .and_then(|v| v.checked_mul(2))
                .ok_or_else(|| invalid_data("FST empty-run index overflow"))?;
            // Signed LEB128 for a non-negative even integer decodes identically
            // under both signed (`fstGetSVarint64`) and unsigned (`read_variant_u32`)
            // readers, avoiding sign-extension of values in 32..=63 (0x40..0x7e).
            encode_svarint(encoded, out);
            *empty_run = 0;
        }
        Ok(())
    };

    let mut out = Vec::with_capacity(entries.len());
    let mut empty_run = 0u64;
    let mut last_offset = 0u64;
    let mut last_alias: Option<u32> = None;

    for &entry in entries {
        match entry {
            ChainIndexEntry::Empty => empty_run += 1,
            ChainIndexEntry::Data { offset } => {
                flush_empty(&mut empty_run, &mut out)?;
                let absolute = PACK_MARKER_PREFIX
                    .checked_add(offset)
                    .ok_or_else(|| invalid_data("FST chain offset overflow"))?;
                let delta = absolute
                    .checked_sub(last_offset)
                    .ok_or_else(|| invalid_data("FST chain offsets must be non-decreasing"))?;
                let delta = i64::try_from(delta)
                    .map_err(|_| invalid_data("FST chain index delta exceeds i64"))?;
                let encoded = delta
                    .checked_mul(2)
                    .and_then(|v| v.checked_add(1))
                    .ok_or_else(|| invalid_data("FST chain index delta overflow"))?;
                encode_svarint(encoded, &mut out);
                last_offset = absolute;
                last_alias = None;
            }
            ChainIndexEntry::Alias { target } => {
                debug_assert!(target > 0);
                flush_empty(&mut empty_run, &mut out)?;
                if last_alias == Some(target) {
                    encode_svarint(1, &mut out);
                } else {
                    let signed_target = -i64::from(target);
                    let encoded = signed_target
                        .checked_mul(2)
                        .map(|v| v | 1)
                        .ok_or_else(|| invalid_data("FST alias index overflow"))?;
                    encode_svarint(encoded, &mut out);
                    last_alias = Some(target);
                }
            }
        }
    }

    flush_empty(&mut empty_run, &mut out)?;
    Ok(out)
}

#[inline]
pub(super) fn encode_varint(mut value: u64, out: &mut Vec<u8>) {
    loop {
        let mut byte = (value & 0x7f) as u8;
        value >>= 7;
        if value != 0 {
            byte |= 0x80;
            out.push(byte);
        } else {
            out.push(byte);
            break;
        }
    }
}

#[inline]
pub(super) fn encode_svarint(mut value: i64, out: &mut Vec<u8>) {
    loop {
        let byte = (value & 0x7f) as u8;
        value >>= 7;
        let sign_bit = (byte & 0x40) != 0;
        let done = (value == 0 && !sign_bit) || (value == -1 && sign_bit);
        if done {
            out.push(byte);
            break;
        }
        out.push(byte | 0x80);
    }
}

fn validate_c_str(field: &str, value: &str) -> io::Result<()> {
    if value.as_bytes().contains(&0) {
        return Err(invalid_input(format!(
            "FST {field} contains an embedded NUL byte"
        )));
    }
    Ok(())
}

fn write_fixed_c_str(dst: &mut [u8], value: &str) {
    let bytes = value.as_bytes();
    let len = bytes.len().min(dst.len().saturating_sub(1));
    dst[..len].copy_from_slice(&bytes[..len]);
    dst[len] = 0;
}

fn invalid_input(msg: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, msg.into())
}

fn invalid_data(msg: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, msg.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn decode_svarint(bytes: &[u8]) -> i64 {
        let mut res = 0u64;
        for (i, &b) in bytes.iter().enumerate() {
            let shift = 7 * i as u32;
            res |= u64::from(b & 0x7f) << shift;
            if b & 0x80 == 0 {
                if (b & 0x40) != 0 && shift + 7 < 64 {
                    res |= u64::MAX << (shift + 7);
                }
                return res as i64;
            }
        }
        panic!("unterminated svarint");
    }

    #[test]
    fn svarint_round_trips_edge_values() {
        for value in [
            0,
            1,
            -1,
            2,
            -2,
            -3,
            63,
            -64,
            64,
            -65,
            8191,
            -8192,
            8192,
            -8193,
            i64::from(i32::MAX),
            i64::from(i32::MIN),
            i64::MAX / 2,
            i64::MIN / 2,
        ] {
            let mut buf = Vec::new();
            encode_svarint(value, &mut buf);
            assert_eq!(decode_svarint(&buf), value, "value={value} bytes={buf:x?}");
        }
    }

    #[test]
    fn pack_le_planes_msb_first_matches_bit_extraction_for_all_widths() {
        let mut rng = 0x9e37_79b9_7f4a_7c15u64;
        for width in [
            1usize, 2, 3, 4, 5, 7, 8, 9, 13, 15, 16, 17, 24, 31, 32, 33, 63, 64, 65, 127, 128, 129,
        ] {
            let size = width.div_ceil(8);
            let mut value = vec![0u8; size];
            for byte in &mut value {
                rng ^= rng << 13;
                rng ^= rng >> 7;
                rng ^= rng << 17;
                *byte = rng as u8;
            }
            if width % 8 != 0 {
                value[size - 1] &= (1u8 << (width % 8)) - 1;
            }

            let mut packed = Vec::new();
            pack_le_planes_msb_first(&value, width, &mut packed);
            assert_eq!(packed.len(), size);

            // Unpack exactly as fst-reader's multi_bit_digital_signal_to_chars does.
            let mut decoded = Vec::with_capacity(width);
            for ii in 0..width {
                let bit = (packed[ii / 8] >> (7 - (ii & 7))) & 1;
                decoded.push(bit | b'0');
            }
            let expected: Vec<u8> = (0..width)
                .rev()
                .map(|bit| b'0' + ((value[bit / 8] >> (bit % 8)) & 1))
                .collect();
            assert_eq!(decoded, expected, "width={width}");
        }
    }

    #[test]
    fn dyn_alias2_empty_runs_in_32_to_63_range_decode_as_positive_signed_and_unsigned() {
        for run_len in [1usize, 31, 32, 40, 63, 64, 128] {
            let mut entries = vec![ChainIndexEntry::Data { offset: 0 }];
            entries.extend(std::iter::repeat_n(ChainIndexEntry::Empty, run_len));
            entries.push(ChainIndexEntry::Alias { target: 1 });
            entries.extend(std::iter::repeat_n(ChainIndexEntry::Empty, run_len));
            entries.push(ChainIndexEntry::Data { offset: 10 });
            entries.extend(std::iter::repeat_n(ChainIndexEntry::Empty, run_len));

            let bytes = encode_chain_index_dyn_alias2(&entries).unwrap();
            let mut slice = bytes.as_slice();
            let mut decoded_empty_runs = Vec::new();
            while !slice.is_empty() {
                let is_data_or_alias = (slice[0] & 1) != 0;
                // Consume varint length.
                let len = slice.iter().position(|&b| (b & 0x80) == 0).unwrap() + 1;
                let token = &slice[..len];
                slice = &slice[len..];
                if !is_data_or_alias {
                    let signed = decode_svarint(token);
                    let mut unsigned = 0u64;
                    for (i, &b) in token.iter().enumerate() {
                        unsigned |= u64::from(b & 0x7f) << (7 * i);
                    }
                    assert!(
                        signed > 0,
                        "run_len={run_len}: empty run decoded negative ({signed}) in {token:x?}"
                    );
                    assert_eq!(signed as u64, unsigned, "run_len={run_len}");
                    decoded_empty_runs.push((unsigned >> 1) as usize);
                }
            }
            assert_eq!(decoded_empty_runs, vec![run_len, run_len, run_len]);
        }
    }
}
