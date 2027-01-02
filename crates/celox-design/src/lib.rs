//! Source-language-independent design identities and semantic vocabulary.

mod float;
pub use float::{eval_float_binary, eval_float_unary, eval_wide_float_unary};

use fxhash::{FxHashMap as HashMap, FxHashSet as HashSet};
use num_bigint::BigUint;
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt,
};

pub mod edges;
pub mod format;
pub mod schedule;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum DomainKind {
    ClockPosedge,
    ClockNegedge,
    ResetAsyncHigh,
    ResetAsyncLow,
    Other,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct TriggerIdWithKind {
    pub kind: DomainKind,
    pub id: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum PortTypeKind {
    Clock,
    ResetAsyncHigh,
    ResetAsyncLow,
    ResetSyncHigh,
    ResetSyncLow,
    Logic,
    Bit,
    Other,
    Real,
    ShortReal,
    String,
}

/// Source-independent metadata for one elaborated design variable.
///
/// Source IDs, source paths, and declaration syntax belong to the frontend and
/// deliberately are not part of this type.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct VariableMetadata {
    pub width: usize,
    pub is_4state: bool,
    pub kind: DomainKind,
    pub type_kind: PortTypeKind,
    /// Per-dimension sizes for array ports (for example, `[4]` for `logic<32>[4]`).
    /// Empty means scalar.
    pub array_dims: Vec<usize>,
    /// What each element holds. Handle elements are 32-bit two-state slots.
    #[serde(default)]
    pub value_kind: ValueKind,
}

/// Bit width of a handle element in state memory.
pub const HANDLE_WIDTH: usize = 32;

/// What a state element holds.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ValueKind {
    /// Packed bits.
    #[default]
    Bits,
    /// A handle of a string in the simulator's heap.
    StrRef,
    /// A handle of a class object in the simulator's heap, `0` for `null`.
    ObjRef,
}

impl ValueKind {
    pub fn is_handle(self) -> bool {
        self != Self::Bits
    }
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct TriggerSet<A> {
    pub clock: A,
    pub resets: Vec<A>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum RuntimeEventKind {
    Display,
    Write,
    /// A message of a severity task, or of a Veryl assertion
    /// (IEEE 1800-2023 20.10). [`Severity::Fatal`] ends the simulation with
    /// an error.
    Report(Severity),
    /// `$finish` executed by the design (IEEE 1800-2023 20.2).
    Finish,
    /// `$stop` executed by the design (IEEE 1800-2023 20.2).
    Stop,
}

impl RuntimeEventKind {
    /// A report that ends the simulation with an error.
    pub fn is_fatal(self) -> bool {
        self == Self::Report(Severity::Fatal)
    }
}

/// The severity of a report (IEEE 1800-2023 20.10).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Severity {
    /// `$info`: a message of no specific severity.
    Info,
    /// `$warning`.
    Warning,
    /// `$error`, and the default action of a failed `assert` or `assume`.
    Error,
    /// `$fatal`.
    Fatal,
}

/// Where a report is written: the file and line of `__FILE__` and
/// `__LINE__` at the task call (IEEE 1800-2023 20.10).
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ReportLocation {
    pub file: String,
    pub line: usize,
}

/// The assertion whose action block issues a report.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct AssertionSite {
    /// The statement label, which names the assertion within its scope
    /// (IEEE 1800-2023 16.3).
    pub label: Option<String>,
    pub directive: AssertionDirective,
    pub deferral: AssertionDeferral,
    pub outcome: AssertionOutcome,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum AssertionDirective {
    Assert,
    Assume,
    Cover,
}

/// When an assertion reports (IEEE 1800-2023 16.4).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum AssertionDeferral {
    /// A simple immediate assertion: at once.
    None,
    /// `#0`: in the Reactive region.
    Observed,
    /// `final`: in the Postponed region.
    Final,
}

/// How the host defers the events of a site (IEEE 1800-2023 16.4).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum DeferredSite {
    /// A flush point of a process with deferred assertions (16.4.2): the
    /// actions its queue holds are discarded. The events of this site are
    /// not shown.
    FlushPoint,
    /// The action of a deferred assertion: its event waits in the queue of
    /// the flush-point site `queue` of the same instance, numbered like the
    /// sites of its module, until `region` of the time slot.
    Action {
        queue: u32,
        region: AssertionDeferral,
    },
    /// A flush point of whichever process runs it, as a function unit's
    /// wait is, which serves every process: the actions waiting in that
    /// process's queue are discarded. The events of this site are not
    /// shown.
    ProcessFlushPoint,
    /// The action of a deferred assertion of a function unit, which serves
    /// every process: its event waits in the queue of the process the unit
    /// runs in, until `region` of the time slot. Only a process of its own
    /// runs such a unit.
    ProcessAction { region: AssertionDeferral },
}

/// Which action block of an assertion issues a report.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum AssertionOutcome {
    /// The pass action, or the statement of a `cover`.
    Pass,
    /// The fail action.
    Fail,
}

/// How a runtime event site sizes its formatted arguments.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum DisplaySizing {
    /// The formatting of Veryl's simulator: radices at the argument's width,
    /// decimals at their minimum, and C-style field widths that never
    /// truncate.
    #[default]
    Veryl,
    /// Automatic sizing and field widths of IEEE 1800-2023 21.2.1.2.
    Ieee,
}

/// Encode a packed integral as unformatted 32-bit words, least significant
/// word first, in native byte order (IEEE 1800-2023 21.2.1.1). Four-state
/// records interleave VPI aval and bval. Two-state records clear X and Z.
pub fn unformatted_integral_bytes(
    value: &BigUint,
    mask: Option<&BigUint>,
    width: usize,
    four_state: bool,
) -> Vec<u8> {
    let mut values = value.iter_u32_digits();
    let mut masks = mask.into_iter().flat_map(BigUint::iter_u32_digits);
    let mut bytes = Vec::new();
    for offset in (0..width).step_by(32) {
        let valid = u32::MAX >> (32 - (width - offset).min(32));
        let aval = values.next().unwrap_or(0) & valid;
        let bval = masks.next().unwrap_or(0) & valid;
        if four_state {
            bytes.extend(aval.to_ne_bytes());
            bytes.extend(bval.to_ne_bytes());
        } else {
            bytes.extend((aval & !bval).to_ne_bytes());
        }
    }
    bytes
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RuntimeEventSite {
    pub kind: RuntimeEventKind,
    pub template: Option<String>,
    #[serde(default)]
    pub sizing: DisplaySizing,
    /// Fully elaborated module-instance scope that emitted this event.
    pub scope: Option<String>,
    #[serde(default)]
    pub location: Option<ReportLocation>,
    /// The assertion whose action issues this report.
    #[serde(default)]
    pub assertion: Option<AssertionSite>,
    /// How the host defers the events of this site, for the processes of
    /// deferred assertions.
    #[serde(default)]
    pub deferred: Option<DeferredSite>,
    /// The last argument is the simulation time at which the site issued
    /// the event, which a report carries (IEEE 1800-2023 20.10). It is not
    /// formatted.
    #[serde(default)]
    pub timestamp_arg: bool,
    /// The last argument, before the time of a timestamped site, is the
    /// format of `%t` the design's `$timeformat` calls set
    /// ([`time_format`]). It is not formatted.
    #[serde(default)]
    pub time_format_arg: bool,
    pub arg_widths: Vec<usize>,
    pub arg_signed: Vec<bool>,
    pub arg_is_string: Vec<bool>,
    #[serde(default)]
    pub arg_float_precision: Vec<Option<FloatPrecision>>,
    /// Arguments that are heap handles of strings, formatted as their
    /// contents. Missing entries are not handles.
    #[serde(default)]
    pub arg_is_handle: Vec<bool>,
    /// The instance whose scope `%m` names when the site's code is a copy
    /// that runs in another instance's (see [`SiteHome`]). Relocation
    /// resolves it into `scope` and clears it.
    #[serde(default)]
    pub home: Option<SiteHome>,
}

/// A function in the host's C ABI that the design calls, such as a
/// SystemVerilog DPI-C import. `ExternCall` instructions index the design's
/// table of these.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExternFunction {
    /// The C symbol the function is linked by.
    pub name: String,
    /// The prototype every call of `name` must share (IEEE 1800-2023
    /// 35.5.4).
    pub signature: ExternSignature,
    /// Whether a call reads and writes no state of the design but its
    /// arguments and its result: every import of `name` is a noncontext
    /// DPI-C import, whose C code may not call exported subroutines (IEEE
    /// 1800-2023 35.5.3) nor reach the design through VPI (H.10). Its
    /// state of its own, on the C side, is no state of the design.
    #[serde(default)]
    pub isolated: bool,
}

/// The prototype of an [`ExternFunction`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExternSignature {
    /// Whether the function is declared `pure`.
    pub pure: bool,
    /// The result, or `None` for a `void` function.
    pub result: Option<ExternType>,
    pub arguments: Vec<ExternType>,
    /// The direction of each argument; an argument without one is an
    /// `input`.
    #[serde(default)]
    pub directions: Vec<ExternDirection>,
}

/// The direction of an argument of an [`ExternFunction`]. An `input` of a
/// small type is passed by value and any other argument by pointer (IEEE
/// 1800-2023 35.5.6, H.8.8).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum ExternDirection {
    #[default]
    Input,
    Output,
    Inout,
}

/// A type an [`ExternFunction`] passes or returns.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ExternType {
    /// `bit`, passed as `svBit`.
    Bit,
    /// `logic`, passed as `svLogic`.
    Logic,
    /// `byte`, `shortint`, `int` or `longint`, passed as the C integer of
    /// that width.
    Integer { width: usize, signed: bool },
    /// `string`, passed as `const char *`.
    String,
    /// A packed array of `bit`, passed as `svBitVecVal *`.
    BitVector { width: usize },
    /// A packed array of `logic`, passed as `svLogicVecVal *`.
    LogicVector { width: usize },
    /// `real` or `realtime`, passed as C `double`.
    Real,
    /// `shortreal`, passed as C `float`.
    Shortreal,
    /// `chandle`, passed as a C pointer.
    Chandle,
    /// Direct C array pointer, svOpenArrayHandle or unpacked structure pointer.
    /// The layout fingerprint distinguishes element types, member layouts
    /// and bounds without retaining the complete front-end declarations.
    Aggregate {
        open: bool,
        dimensions: usize,
        width: usize,
        structure: bool,
        layout: u64,
    },
}

impl ExternSignature {
    /// The direct SIR ABI passes a bounded number of integer registers.
    /// More arguments and floating-point register types require a C adapter
    /// that unpacks the argument words in the heap's call area.
    pub fn needs_adapter(&self, register_limit: usize) -> bool {
        self.arguments.len() > register_limit
            || self
                .result
                .iter()
                .chain(&self.arguments)
                .any(|ty| matches!(ty, ExternType::Real | ExternType::Shortreal))
    }
}

impl fmt::Display for ExternType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (name, signed) = match *self {
            ExternType::Aggregate {
                open,
                dimensions,
                width,
                structure,
                ..
            } => {
                if structure && dimensions == 0 {
                    return write!(f, "unpacked struct ({width} bits)");
                }
                let kind = if open { "open" } else { "fixed" };
                return write!(
                    f,
                    "{kind} array ({dimensions} dimensions, {width}-bit element)"
                );
            }
            ExternType::Bit => return f.write_str("bit"),
            ExternType::Logic => return f.write_str("logic"),
            ExternType::Chandle => return f.write_str("chandle"),
            ExternType::Real => return f.write_str("real"),
            ExternType::Shortreal => return f.write_str("shortreal"),
            ExternType::String => return f.write_str("string"),
            ExternType::BitVector { width } => return write!(f, "bit [{}:0]", width - 1),
            ExternType::LogicVector { width } => return write!(f, "logic [{}:0]", width - 1),
            ExternType::Integer { width: 8, signed } => ("byte", signed),
            ExternType::Integer { width: 16, signed } => ("shortint", signed),
            ExternType::Integer { width: 32, signed } => ("int", signed),
            ExternType::Integer { width: 64, signed } => ("longint", signed),
            ExternType::Integer { width, signed } => {
                return write!(f, "{}{width}", if signed { "i" } else { "u" });
            }
        };
        f.write_str(name)?;
        if !signed {
            f.write_str(" unsigned")?;
        }
        Ok(())
    }
}

impl fmt::Display for ExternFunction {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let signature = &self.signature;
        if signature.pure {
            f.write_str("pure ")?;
        }
        f.write_str("function ")?;
        match signature.result {
            Some(result) => write!(f, "{result}")?,
            None => f.write_str("void")?,
        }
        write!(f, " {}(", self.name)?;
        for (index, argument) in signature.arguments.iter().enumerate() {
            if index > 0 {
                f.write_str(", ")?;
            }
            let direction = match signature.directions.get(index) {
                None | Some(ExternDirection::Input) => "input",
                Some(ExternDirection::Output) => "output",
                Some(ExternDirection::Inout) => "inout",
            };
            write!(f, "{direction} {argument}")?;
        }
        f.write_str(")")
    }
}

/// Runtime activation recipe for one combinational event site.
///
/// Expression trees used to emit the event have already been lowered into
/// SIR.  The runtime only retains the persistent-state ranges needed to detect
/// whether the corresponding combinational process must be observed again.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RuntimeCombObserver<A> {
    pub site_id: u32,
    pub activation_group: u32,
    pub sensitivity: Vec<VarAtomBase<A>>,
    /// Occurrence counters of the sensitivity: a counter that moved since
    /// the last check activates the observer even when the settled value
    /// equals the last one.
    #[serde(default = "Vec::new")]
    pub occurrence_counters: Vec<A>,
    pub written_inputs: Vec<A>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct InitialStateWriteRun {
    pub bit_offset: usize,
    pub bit_width: usize,
    pub value_bytes: Vec<u8>,
    pub mask_bytes: Vec<u8>,
}

impl InitialStateWriteRun {
    /// The run as two-state storage takes it: a bit that is X or Z, whose
    /// mask bit is set, becomes zero (IEEE 1800-2023 6.11.2).
    pub fn two_state(&self) -> std::borrow::Cow<'_, Self> {
        if self.mask_bytes.iter().all(|byte| *byte == 0) {
            return std::borrow::Cow::Borrowed(self);
        }
        std::borrow::Cow::Owned(Self {
            bit_offset: self.bit_offset,
            bit_width: self.bit_width,
            value_bytes: self
                .value_bytes
                .iter()
                .zip(self.mask_bytes.iter().chain(std::iter::repeat(&0)))
                .map(|(value, mask)| value & !mask)
                .collect(),
            mask_bytes: vec![0; self.mask_bytes.len()],
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum InitialStateData {
    Packed {
        value: BigUint,
        mask: BigUint,
        written_mask: BigUint,
    },
    Writes(Vec<InitialStateWriteRun>),
    /// The words of a memory file, read when a simulator instance starts:
    /// an `initial` `$readmemh` or `$readmemb` that runs at time zero
    /// (IEEE 1800-2023 21.4).
    MemoryFile(MemoryFileLoad),
    /// A constant string literal interned into the simulator's heap at
    /// startup, writing its 32-bit handle into the target slot.
    String(Vec<u8>),
}

/// A four-state member of an enumerated memory element type.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct EnumWord {
    pub value: BigUint,
    pub mask: BigUint,
}

/// The fixed-width chunks of one four-state enum word, least significant
/// first. Each chunk holds 64 value bits and their 64 mask bits.
pub fn enum_word_chunks<'a>(
    value: &'a BigUint,
    mask: &'a BigUint,
    width: usize,
) -> impl Iterator<Item = u128> + 'a {
    let mut values = value.iter_u64_digits();
    let mut masks = mask.iter_u64_digits();
    (0..width.div_ceil(64)).map(move |_| {
        u128::from(values.next().unwrap_or(0)) | (u128::from(masks.next().unwrap_or(0)) << 64)
    })
}

/// A load of a memory file into an unpacked array by `$readmemh` or
/// `$readmemb` (IEEE 1800-2023 21.4), whose file is read when the load runs.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct MemoryFileLoad {
    /// The digits of the file's words: 16 for `$readmemh`, 2 for
    /// `$readmemb`.
    pub radix: u32,
    /// The file name as the call gives it.
    pub file: String,
    /// The directory a relative `file` is looked up in before the working
    /// directory, such as that of the source file of the call.
    pub base: Option<String>,
    /// The key of that directory among the design's
    /// [`ElaboratedDesign::memory_file_bases`], for a load the generated
    /// code makes, which names no path of its own.
    #[serde(default)]
    pub base_key: Option<u64>,
    /// The width of a word of the memory.
    pub element_width: usize,
    pub addressing: MemoryFileAddressing,
    /// The call, for the messages of the load.
    pub location: Option<ReportLocation>,
    /// For an associative array whose index is of an enumerated type, the
    /// bit patterns of its members: the only addresses the file may give
    /// (IEEE 1800-2023 6.19, 21.4.1).
    #[serde(default)]
    pub index_members: Option<Vec<u128>>,
    /// For a memory whose element is of an enumerated type, the
    /// bit patterns of its members: the only words the file may give.
    /// For a word of at most 64 bits or an `EnumRange`, each member occupies `element_width.div_ceil(64)`
    /// consecutive chunks as returned by [`enum_word_chunks`].
    #[serde(default)]
    pub word_members: Option<Vec<u128>>,
}

impl MemoryFileLoad {
    /// The lowest and the highest bit of the destination the load may
    /// write: those of the words of its range.
    pub fn written_bits(&self) -> Option<(usize, usize)> {
        let width = self.element_width;
        let (first, last) = match self.addressing {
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
                let (a, b) = (start.abs_diff(left), finish.abs_diff(left));
                (
                    usize::try_from(a.min(b)).ok()?,
                    usize::try_from(a.max(b)).ok()?,
                )
            }
            MemoryFileAddressing::Offset { start, depth } => (start, depth.checked_sub(1)?),
            // Heap containers are written by stores of their elements.
            MemoryFileAddressing::Associative { .. } | MemoryFileAddressing::Sequence { .. } => {
                return None;
            }
        };
        if width == 0 || first > last {
            return None;
        }
        // A range beyond the bits of any array writes none.
        let lsb = first.checked_mul(width)?;
        let msb = last.checked_add(1)?.checked_mul(width)?.checked_sub(1)?;
        Some((lsb, msb))
    }

    /// The task, for messages.
    pub fn task(&self) -> &'static str {
        if self.radix == 2 {
            "$readmemb"
        } else {
            "$readmemh"
        }
    }
}

/// A directory relative memory file names are looked up in (see
/// [`MemoryFileLoad::base_key`]). The design keeps the path, so that its
/// paths can be remapped, such as when a project moves; the code names it by
/// `key`.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct MemoryFileBase {
    pub key: u64,
    pub path: String,
}

impl MemoryFileBase {
    /// The base directory `path`, by its key: the FNV-1a hash of the path.
    pub fn new(path: String) -> Self {
        let key = path.bytes().fold(0xcbf2_9ce4_8422_2325u64, |hash, byte| {
            (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
        });
        Self { key, path }
    }
}

/// Which words of the memory a [`MemoryFileLoad`] writes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum MemoryFileAddressing {
    /// The addresses of an array declared `[left:right]`, loaded from
    /// `start` toward `finish`; an address in the file is an index of the
    /// array, which must lie between the two.
    Range {
        left: i128,
        right: i128,
        start: i128,
        finish: i128,
    },
    /// The words from position `start` of a `depth`-word array; an address
    /// in the file counts from `start` (Veryl).
    Offset { start: usize, depth: usize },
    /// The elements of an associative array whose index has `address_bits`
    /// bits, signed when `signed` (IEEE 1800-2023 21.4.1): an address of
    /// the file is an index. Loading starts at `start`, or at address 0,
    /// and ends at `finish`, or at the end of the index type; the run-time
    /// addresses of the call replace those given.
    Associative {
        address_bits: u32,
        signed: bool,
        start: Option<i128>,
        finish: Option<i128>,
    },
    /// A sequence stored in a heap container. At execution the reader resolves
    /// its live length into a range. Fixed array properties retain the declared
    /// address of position zero and the direction of subsequent positions.
    Sequence {
        left: i128,
        descending: bool,
        start: Option<i128>,
        finish: Option<i128>,
    },
    /// A fixed range whose enum elements have wide or four-state members.
    EnumRange {
        left: i128,
        right: i128,
        start: i128,
        finish: i128,
    },
}

impl InitialStateData {
    /// The written bits below `width` of `Packed` data as write runs, so a
    /// target such as an unpacked array is written run by run instead of
    /// being read and written back whole. A target without a mask plane
    /// (`four_state` false) receives unknown bits as 0, as a two-state write
    /// of the packed value does.
    pub fn packed_write_runs(
        value: &BigUint,
        mask: &BigUint,
        written_mask: &BigUint,
        width: usize,
        four_state: bool,
    ) -> Vec<InitialStateWriteRun> {
        // Whole-array initialization can cover millions of bits. Keep
        // the packed representation all the way to the storage backend.
        if width != 0 && written_mask.trailing_ones() >= width as u64 {
            let bytes = |bits: &BigUint| {
                let mut data = bits.to_bytes_le();
                data.resize(width.div_ceil(8), 0);
                if !width.is_multiple_of(8) {
                    data[width / 8] &= (1 << (width % 8)) - 1;
                }
                data
            };
            let mut value_bytes = bytes(value);
            let mut mask_bytes = bytes(mask);
            if !four_state {
                for (value, unknown) in value_bytes.iter_mut().zip(&mut mask_bytes) {
                    *value &= !*unknown;
                    *unknown = 0;
                }
            }
            return vec![InitialStateWriteRun {
                bit_offset: 0,
                bit_width: width,
                value_bytes,
                mask_bytes,
            }];
        }
        let (value, mask, written) = (
            value.to_u64_digits(),
            mask.to_u64_digits(),
            written_mask.to_u64_digits(),
        );
        let bit = |digits: &[u64], index: usize| {
            digits
                .get(index / 64)
                .is_some_and(|digit| digit >> (index % 64) & 1 == 1)
        };
        let mut runs = Vec::new();
        let mut index = 0;
        while index < width {
            if written
                .get(index / 64)
                .is_none_or(|&digit| digit >> (index % 64) == 0)
            {
                // No written bit in the rest of this digit.
                index = (index / 64 + 1) * 64;
                continue;
            }
            if !bit(&written, index) {
                index += 1;
                continue;
            }
            let start = index;
            while index < width && bit(&written, index) {
                index += 1;
            }
            let bit_width = index - start;
            let mut value_bytes = vec![0u8; bit_width.div_ceil(8)];
            let mut mask_bytes = vec![0u8; bit_width.div_ceil(8)];
            for offset in 0..bit_width {
                let unknown = bit(&mask, start + offset);
                if bit(&value, start + offset) && (four_state || !unknown) {
                    value_bytes[offset / 8] |= 1 << (offset % 8);
                }
                if four_state && unknown {
                    mask_bytes[offset / 8] |= 1 << (offset % 8);
                }
            }
            runs.push(InitialStateWriteRun {
                bit_offset: start,
                bit_width,
                value_bytes,
                mask_bytes,
            });
        }
        runs
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct InitialStateValue<A> {
    pub address: A,
    pub data: InitialStateData,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RuntimeErrorInfo<A> {
    pub message: String,
    pub signals: Vec<A>,
}

/// When a parent resumes after creating concurrent children (IEEE 1800-2023 9.3.2).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ForkJoin {
    All,
    Any,
    None,
    /// Register an independent event-controlled update before the issuer continues.
    Arm,
}

/// How a process kernel returned control to the runtime, as stored in its
/// [`ProcessSlots::status`] slot.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ProcessStatus {
    /// Resume after the number of time units stored in [`ProcessSlots::delay`].
    /// A zero delay resumes at the same time after the nonblocking
    /// assignments of that time are published.
    Delay,
    /// The process ran to the end of its body.
    Done,
    /// The process requested the end of the simulation.
    Finish,
    /// Like [`Self::Delay`], but a zero delay resumes in the inactive region
    /// of the same time, before nonblocking assignments are published (IEEE
    /// 1800-2023 4.4.2.3).
    InactiveDelay,
    /// The process suspended at an event or level wait. The delay slot holds
    /// the index of its [`WaitSite`]. The runtime resumes the process when a
    /// counter of that site moves; the kernel then checks the wait itself.
    Wait,
    /// The process was resumed at a wait whose condition does not hold. It
    /// ran no statement and waits at the same site.
    Pending,
    /// The process staged one nonblocking assignment. The delay slot holds
    /// the index of its [`NbaSite`]. The runtime queues the staged value for
    /// the site's update time and
    /// resumes the process at once.
    Nba,
    /// The process returned so the runtime can charge its time-slot budget.
    /// It resumes at once.
    Yield,
    /// The process suspended the simulation (`$stop`, IEEE 1800-2023 20.2).
    /// It resumes at the point stored in [`ProcessSlots::resume`] when the
    /// simulation continues.
    Stop,
    /// A synchronous host operation. The delay slot holds its family and
    /// local site index; the same process resumes after the host responds.
    HostRequest,
    /// A program kernel called `$exit` (IEEE 1800-2023 24.7): it and every
    /// other kernel of its program instance ([`ProcessSlots::program`]) end.
    Exit,
    /// Create child activations. The delay slot encodes their entry points
    /// and join mode, and for a fork inside a function unit the stack
    /// address of the unit's resume slot (see [`PROCESS_FORK_RESUME_SHIFT`]).
    Fork,
    /// Allocate a fresh automatic local cell before its declaration initializer.
    Local,
    /// Wait for all live immediate child activations.
    WaitFork,
    /// Terminate all descendants of the calling activation.
    DisableFork,
    /// A side-effect-free event-expression probe completed; no HDL continuation ran.
    EventProbe,
    /// Resume an assertion predicate in Observed after Active/NBA quiescence.
    AssertionObserved,
    /// Resume an assertion action in Reactive after every Observed predicate.
    AssertionReactive,
    /// Continue in the same Active/Reactive region after other runnable work.
    /// This is an implementation scheduling boundary, not an HDL wait (4.7).
    DeferActive,
    /// Create an event-controlled NBA observer with the frame layout of a fork.
    Arm,
    /// A host call has copied its output back to HDL storage. Sample event
    /// expressions before the caller can overwrite the result.
    PublishOutput,
    /// Begin a call. The delay slot gives the return continuation.
    EnterCall,
    /// Resume at the return continuation with the callee's locals in scope.
    ReturnCall,
    /// Restore the caller's automatic bindings after saving the outputs.
    LeaveCall,
}

impl ProcessStatus {
    /// Encoding in the status slot. Zero is never written, so a kernel that
    /// returned without reporting a status is detected.
    pub const fn code(self) -> u8 {
        match self {
            Self::Delay => 1,
            Self::Done => 2,
            Self::Finish => 3,
            Self::InactiveDelay => 4,
            Self::Wait => 5,
            Self::Pending => 6,
            Self::Nba => 7,
            Self::Yield => 8,
            Self::Stop => 9,
            Self::HostRequest => 10,
            Self::Exit => 11,
            Self::Fork => 12,
            Self::Local => 13,
            Self::WaitFork => 14,
            Self::DisableFork => 15,
            Self::EventProbe => 16,
            Self::AssertionObserved => 17,
            Self::AssertionReactive => 18,
            Self::DeferActive => 19,
            Self::Arm => 20,
            Self::PublishOutput => 21,
            Self::EnterCall => 22,
            Self::ReturnCall => 23,
            Self::LeaveCall => 24,
        }
    }

    pub const fn from_code(code: u8) -> Option<Self> {
        match code {
            1 => Some(Self::Delay),
            2 => Some(Self::Done),
            3 => Some(Self::Finish),
            4 => Some(Self::InactiveDelay),
            5 => Some(Self::Wait),
            6 => Some(Self::Pending),
            7 => Some(Self::Nba),
            8 => Some(Self::Yield),
            9 => Some(Self::Stop),
            10 => Some(Self::HostRequest),
            11 => Some(Self::Exit),
            12 => Some(Self::Fork),
            13 => Some(Self::Local),
            14 => Some(Self::WaitFork),
            15 => Some(Self::DisableFork),
            16 => Some(Self::EventProbe),
            17 => Some(Self::AssertionObserved),
            18 => Some(Self::AssertionReactive),
            19 => Some(Self::DeferActive),
            20 => Some(Self::Arm),
            21 => Some(Self::PublishOutput),
            22 => Some(Self::EnterCall),
            23 => Some(Self::ReturnCall),
            24 => Some(Self::LeaveCall),
            _ => None,
        }
    }
}

/// IEEE 1800-2023 20.15 queue management operations.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u32)]
pub enum StochasticQueueOp {
    Initialize,
    Add,
    Remove,
    Full,
    Examine,
}

impl StochasticQueueOp {
    pub fn from_code(code: u32) -> Option<Self> {
        Some(match code {
            0 => Self::Initialize,
            1 => Self::Add,
            2 => Self::Remove,
            3 => Self::Full,
            4 => Self::Examine,
            _ => return None,
        })
    }

    pub const fn name(self) -> &'static str {
        match self {
            Self::Initialize => "$q_initialize",
            Self::Add => "$q_add",
            Self::Remove => "$q_remove",
            Self::Full => "$q_full",
            Self::Examine => "$q_exam",
        }
    }

    pub const fn writes(self, position: usize) -> bool {
        match self {
            Self::Initialize | Self::Add => position == 3,
            Self::Remove => position >= 1,
            Self::Full => position == 1,
            Self::Examine => position == 2 || position == 3,
        }
    }
}

/// Family of a synchronous host operation performed by a process kernel.
/// Each family numbers its request sites independently.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum HostRequestKind {
    Plusargs,
    FileIo,
    Vcd,
    Scan,
    Distribution,
    Process,
    // Append new variants: native images persist Serde variant indices.
    /// Services owned by an explicitly invoked testbench kernel.
    Testbench,
    /// Formatting to a string (`$sformatf`).
    Format,
    /// Host command execution (`$system`).
    System,
    StochasticQueue,
    HdlRead,
    /// SDF annotation calls and the module path tables they update (IEEE 1800-2023 32).
    Sdf,
    /// Coverage database tasks (`$set_coverage_db_name`, `$load_coverage_db`, IEEE 1800-2023 19.9).
    CoverageDb,
}

/// The text after the format of a `$sformatf` or file output request that
/// makes its last argument the format of `%t` ([`time_format`]).
pub const TIME_FORMAT_ARGUMENT: &str = "$timeformat";

/// The format of `%t` that `$timeformat` sets (IEEE 1800-2023 20.4.3), a
/// value of [`WIDTH`](time_format::WIDTH) bits in the design's state, which
/// the sites that convert a time with `%t` capture with their arguments. A
/// value without [`SET`](time_format::SET) is the default format.
pub mod time_format {
    /// Bits of the value.
    pub const WIDTH: usize = SUFFIX_LENGTH + 8;
    /// The bit set by a `$timeformat` call.
    pub const SET: usize = 0;
    /// The 32-bit signed powers of ten from the simulation's time unit to
    /// the reported unit.
    pub const UNITS: usize = 1;
    /// The 32-bit number of decimal places.
    pub const PRECISION: usize = 33;
    /// The 32-bit minimum field width.
    pub const FIELD_WIDTH: usize = 65;
    /// The suffix, as the bytes of a string literal, its last byte lowest,
    /// [`SUFFIX_LENGTH`] bytes of it.
    pub const SUFFIX: usize = 97;
    /// The most bytes of a suffix.
    pub const SUFFIX_BYTES: usize = 32;
    /// The 8-bit number of bytes of the suffix, which may be NUL.
    pub const SUFFIX_LENGTH: usize = SUFFIX + 8 * SUFFIX_BYTES;
    /// The most decimal places Celox prints; `$timeformat` with more is an
    /// error.
    pub const MAX_PRECISION: i32 = 4096;
    /// The widest minimum field width Celox pads to; `$timeformat` with a
    /// wider one is an error.
    pub const MAX_FIELD_WIDTH: i32 = 4096;
}

impl HostRequestKind {
    /// Encode a request in the process's existing 64-bit delay slot.
    pub const fn encode(self, site: u32) -> u64 {
        let family = match self {
            Self::Plusargs => 1u64,
            Self::FileIo => 2,
            Self::Vcd => 3,
            Self::Scan => 4,
            Self::Distribution => 5,
            Self::Process => 6,
            Self::Testbench => 7,
            Self::Format => 8,
            Self::System => 9,
            Self::StochasticQueue => 10,
            Self::HdlRead => 11,
            Self::Sdf => 12,
            Self::CoverageDb => 13,
        };
        (family << 32) | site as u64
    }

    /// Decode a request, rejecting unknown families and reserved bits.
    pub const fn decode(request: u64) -> Option<(Self, u32)> {
        let family = match request >> 32 {
            1 => Self::Plusargs,
            2 => Self::FileIo,
            3 => Self::Vcd,
            4 => Self::Scan,
            5 => Self::Distribution,
            6 => Self::Process,
            7 => Self::Testbench,
            8 => Self::Format,
            9 => Self::System,
            10 => Self::StochasticQueue,
            11 => Self::HdlRead,
            12 => Self::Sdf,
            13 => Self::CoverageDb,
            _ => return None,
        };
        Some((family, request as u32))
    }
}

/// Operations of a [`HostRequestKind::HdlRead`] site. The caller always
/// passes a path and receives an integer. Only a read returns data as well.
pub mod hdl_read {
    pub const READ: u32 = 0;
    pub const CHECK_PATH: u32 = 1;
    pub const SIGNAL_SIZE: u32 = 2;
}

/// Operations on the built-in process class (IEEE 1800-2023 9.7) and the
/// other synchronization objects the scheduler owns.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[repr(u32)]
pub enum ProcessOp {
    SelfHandle,
    Status,
    Kill,
    Await,
    Suspend,
    Resume,
    Srandom,
    GetRandstate,
    SetRandstate,
    /// Begin evaluation of a level-wait predicate; clear its old observations.
    Observe,
    /// `-> e`: unblock the processes waiting for named event `e` (IEEE
    /// 1800-2023 15.5.1).
    Trigger,
    /// `->> e`: trigger `e` in the nonblocking assignment region.
    TriggerNonblocking,
    /// `@ e`, `@(e1 or e2)`: block until one of the events is triggered
    /// (15.5.2).
    WaitEvent,
    /// `e.triggered`: whether `e` was triggered in the current time step
    /// (15.5.3).
    Triggered,
    /// `wait(e.triggered)`: block unless `e` was triggered in the current time
    /// step, until it is.
    WaitTriggered,
    /// `new(keyCount)` of a semaphore: its handle (IEEE 1800-2023 15.3.1).
    SemaphoreNew,
    /// `s.put(keyCount)`: return keys, unblocking the waiting processes they
    /// suffice for in arrival order (15.3.2).
    SemaphorePut,
    /// `s.get(keyCount)`: obtain keys if they are available, or else wait
    /// for them behind the processes already waiting (15.3.3).
    SemaphoreGet,
    /// `s.try_get(keyCount)`: obtain keys if they are available; 1 if so, 0
    /// otherwise (15.3.4).
    SemaphoreTryGet,
    /// `new(bound)` of a mailbox whose messages have the container layout
    /// of the second argument: its handle (15.4.1).
    MailboxNew,
    /// `m.num()`: the number of messages (15.4.2).
    MailboxNum,
    /// `m.put(message)`: 1 when the message was placed; otherwise 0, and the
    /// process waits until there may be room and then calls it again (15.4.3).
    MailboxPut,
    /// `m.try_put(message)`: 1 when the message was placed, 0 when the
    /// mailbox is full (15.4.4).
    MailboxTryPut,
    /// `m.get(message)`: 1 and the first message, removed; otherwise 0, and
    /// the process waits until there may be one and then calls it again
    /// (15.4.5).
    MailboxGet,
    /// `m.try_get(message)`: 1 and the first message, removed, or 0 when the
    /// mailbox is empty (15.4.6).
    MailboxTryGet,
    /// `m.peek(message)`: like `get` without removing the message (15.4.7).
    MailboxPeek,
    /// `m.try_peek(message)`: like `try_get` without removing the message
    /// (15.4.8).
    MailboxTryPeek,
    /// The calling process's handle for a compiler-owned variable, as a
    /// `disable` of a named block records in one: it may control the
    /// process (kill it) but never reaches user code, and the variable
    /// releases it when the block ends, so its activation is reused
    /// once it finishes. With one argument, return that internal handle
    /// if it names the caller or an ancestor and null otherwise.
    SelfHandleInternal,
    /// Suspend until the listed events occur in order or an event occurs out of order (15.5.4).
    WaitOrder = 28,
    /// Read the verdict of this activation's most recent ordered wait.
    WaitOrderSucceeded = 29,
    /// Trigger a target in the NBA region after a count of occurrences of
    /// the listed events. Arguments are the repeat count, target and sources.
    TriggerOnEvent = 30,
    /// Whether a named-event trigger satisfied the latest mixed wait.
    /// With a term index, query that captured handle independently of
    /// the others, without consuming the result.
    NamedWaitMatched,
    /// Record the enclosing task blocks of a timing control or a call.
    /// A leading zero denotes a call that may suspend in another frame.
    /// With no arguments, end the most recent group of watches.
    /// For a bound counter, `strings[i]` is the decimal block ID and
    /// argument i refers to its storage in the declaring instance. An
    /// absent or empty descriptor means the argument holds a literal ID.
    WatchBlock,
    /// Interrupt timing controls of other active calls of this block (9.6.2).
    /// Uses the same block operands as `WatchBlock`.
    DisableBlock,
}
impl ProcessOp {
    /// Whether it is an operation on a mailbox.
    pub fn is_mailbox(self) -> bool {
        matches!(
            self,
            Self::MailboxNew
                | Self::MailboxNum
                | Self::MailboxPut
                | Self::MailboxTryPut
                | Self::MailboxGet
                | Self::MailboxTryGet
                | Self::MailboxPeek
                | Self::MailboxTryPeek
        )
    }

    pub fn from_code(code: u32) -> Option<Self> {
        Some(match code {
            0 => Self::SelfHandle,
            1 => Self::Status,
            2 => Self::Kill,
            3 => Self::Await,
            4 => Self::Suspend,
            5 => Self::Resume,
            6 => Self::Srandom,
            7 => Self::GetRandstate,
            8 => Self::SetRandstate,
            9 => Self::Observe,
            10 => Self::Trigger,
            11 => Self::TriggerNonblocking,
            12 => Self::WaitEvent,
            13 => Self::Triggered,
            14 => Self::WaitTriggered,
            15 => Self::SemaphoreNew,
            16 => Self::SemaphorePut,
            17 => Self::SemaphoreGet,
            18 => Self::SemaphoreTryGet,
            19 => Self::MailboxNew,
            20 => Self::MailboxNum,
            21 => Self::MailboxPut,
            22 => Self::MailboxTryPut,
            23 => Self::MailboxGet,
            24 => Self::MailboxTryGet,
            25 => Self::MailboxPeek,
            26 => Self::MailboxTryPeek,
            27 => Self::SelfHandleInternal,
            28 => Self::WaitOrder,
            29 => Self::WaitOrderSucceeded,
            30 => Self::TriggerOnEvent,
            31 => Self::NamedWaitMatched,
            32 => Self::WatchBlock,
            33 => Self::DisableBlock,
            _ => return None,
        })
    }
}

/// Flag in a wait's control word that distinguishes level waits from events.
/// A resumed suspended level wait must check its predicate immediately.
pub const PROCESS_LEVEL_WAIT: u64 = 1 << 63;

/// The lowest bit of the edge index in a [`SchedulerSlots::baseline`] byte,
/// above the level (`edges::LEVEL_UNKNOWN` and the value bit).
pub const BASELINE_TERM_SHIFT: u32 = 2;

/// A state slot exchanged with a synchronous host operation.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HostRequestValue<A> {
    pub id: A,
    pub width: usize,
    pub signed: bool,
    pub is_string: bool,
    /// The payload representation, independent of display formatting.
    #[serde(default)]
    pub value_kind: ValueKind,
    #[serde(default)]
    pub float_precision: Option<FloatPrecision>,
}

impl<A: Copy> HostRequestValue<A> {
    pub fn map<B>(&self, map: &mut impl FnMut(A) -> B) -> HostRequestValue<B> {
        HostRequestValue {
            value_kind: self.value_kind,
            id: map(self.id),
            width: self.width,
            signed: self.signed,
            is_string: self.is_string,
            float_precision: self.float_precision,
        }
    }
}

/// The process a host request site is listed for, and whether the site is
/// one of the process's own or of a function unit the process may call:
/// the module's function sites are listed for each of its processes after
/// the process's own. Kept as one word, as before function sites.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct SiteProcess(usize);

impl SiteProcess {
    const FUNCTION: usize = 1 << (usize::BITS - 1);

    /// A site of process `index` itself.
    pub const fn own(index: usize) -> Self {
        Self(index)
    }

    /// A site of a function unit, listed for process `index`.
    pub const fn function(index: usize) -> Self {
        Self(index | Self::FUNCTION)
    }

    /// The index of the process the site is listed for.
    pub const fn index(self) -> usize {
        self.0 & !Self::FUNCTION
    }

    /// Whether the site is in a function unit.
    pub const fn is_function_site(self) -> bool {
        self.0 & Self::FUNCTION != 0
    }

    /// The same kind of site, listed for process `index`.
    pub const fn with_index(self, index: usize) -> Self {
        Self(index | (self.0 & Self::FUNCTION))
    }
}

/// Marks, in the site number of an encoded request
/// ([`HostRequestKind::encode`]), a function site: the number counts the
/// function sites of the family instead of the process's own.
pub const FUNCTION_SITE_NUMBER: u32 = 1 << 31;

/// The site of a process's request for site number `site` of family `kind`
/// (see [`FUNCTION_SITE_NUMBER`]), among the process's `sites`.
pub fn host_request_site<'a, A: 'a>(
    sites: impl IntoIterator<Item = &'a HostRequestSite<A>>,
    kind: HostRequestKind,
    site: u32,
) -> Option<&'a HostRequestSite<A>> {
    let function = site & FUNCTION_SITE_NUMBER != 0;
    sites
        .into_iter()
        .filter(|candidate| {
            candidate.kind == kind && candidate.process.is_function_site() == function
        })
        .nth((site & !FUNCTION_SITE_NUMBER) as usize)
}

/// One synchronous host request of a process. Sites are numbered within
/// each process and family in their declaration order; the sites of
/// function units are numbered apart (see [`SiteProcess`]). Argument slots are
/// evaluated by the kernel before it suspends; result slots are written by
/// the host before the kernel resumes. `operation` and `strings` are the
/// operation family's stable, backend-independent descriptor.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HostRequestSite<A> {
    pub process: SiteProcess,
    pub kind: HostRequestKind,
    pub operation: u32,
    pub args: Vec<HostRequestValue<A>>,
    pub results: Vec<HostRequestValue<A>>,
    pub strings: Vec<String>,
    /// The scope that `%m` names in a `Format` request whose format is read
    /// at run time (IEEE 1800-2023 21.2.1.5), or, once relocation resolved
    /// [`Self::home`], in any request; `None` names the instance that runs
    /// the request.
    #[serde(default)]
    pub scope: Option<FormatScope>,
    /// See [`RuntimeEventSite::home`]: relocation resolves it into an
    /// absolute `scope`.
    #[serde(default)]
    pub home: Option<SiteHome>,
}

/// The instance whose scope a site's `%m` names (IEEE 1800-2023 21.2.1.5)
/// when the site's code is a copy of a subroutine of another instance,
/// which runs in the instance that calls it: a hierarchical call's callee,
/// an arm of a call through a virtual interface or of a module-class
/// override, or a subroutine an interface port imports.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SiteHome {
    /// `up` levels above the module instance whose code holds the site (the
    /// top for `None`), then down `down`, module instances as hierarchy
    /// paths spell them (name and element index), and within that module
    /// instance the interface instance `within`, if any, as its parent
    /// spells it: an instance, or an interface port, which denotes the
    /// instance connected to it ([`SiteHomes::ports`]).
    Path {
        up: Option<u32>,
        down: Vec<(String, usize)>,
        within: Option<String>,
    },
    /// The numbered instance `id` of [`SiteHomes::instances`].
    Instance(u32),
}

impl SiteHome {
    /// This home, of a site in a subroutine of the module instance `up`
    /// levels above (the top for `None`) and then `down` from the one
    /// holding a copy of it: the same instance, from the copy.
    pub fn from_copy(self, up: Option<u32>, down: &[(String, usize)]) -> Self {
        match self {
            SiteHome::Path {
                up: Some(inner),
                down: below,
                within,
            } => {
                let inner = inner as usize;
                let (up, kept) = if inner <= down.len() {
                    (up, &down[..down.len() - inner])
                } else {
                    let extra = u32::try_from(inner - down.len()).unwrap_or(u32::MAX);
                    (up.map(|up| up.saturating_add(extra)), &[][..])
                };
                SiteHome::Path {
                    up,
                    down: kept.iter().cloned().chain(below).collect(),
                    within,
                }
            }
            // From the top, or numbered: the same from anywhere.
            home => home,
        }
    }
}

/// What [`SiteHome::Instance`] and the ports [`SiteHome::Path`] names denote.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SiteHomes {
    /// Instance `id` is entry `id - 1`: the module instance that holds it
    /// and its handle there (empty for a module instance itself).
    pub instances: Vec<(Vec<(String, usize)>, String)>,
    /// The interface instance each interface port of each module instance
    /// denotes, by the module instance's path and the port's handle: the
    /// module instance that holds it and its handle there.
    #[allow(clippy::type_complexity)]
    pub ports: Vec<(
        (Vec<(String, usize)>, String),
        (Vec<(String, usize)>, String),
    )>,
}

/// The scope that `%m` names in a format read at run time.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum FormatScope {
    /// A scope of a package or the compilation unit: the name itself.
    Absolute(String),
    /// A named block, generate block or subroutine under the instance that
    /// runs the request: its path from the instance.
    Relative(String),
}

impl<A: Copy> HostRequestSite<A> {
    pub fn map<B>(&self, mut map: impl FnMut(A) -> B) -> HostRequestSite<B> {
        HostRequestSite {
            process: self.process,
            kind: self.kind,
            operation: self.operation,
            args: self.args.iter().map(|value| value.map(&mut map)).collect(),
            results: self
                .results
                .iter()
                .map(|value| value.map(&mut map))
                .collect(),
            strings: self.strings.clone(),
            scope: self.scope.clone(),
            home: self.home.clone(),
        }
    }

    pub fn slots(&self) -> impl Iterator<Item = A> + '_ {
        self.args.iter().chain(&self.results).map(|value| value.id)
    }
}

/// The source procedure a process kernel was lowered from, for diagnostics.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ProcessOrigin {
    /// The construct, such as `initial` or `always`.
    pub construct: String,
    /// `path:line:column` of the construct, when known.
    pub location: Option<String>,
    /// Fully elaborated module-instance scope that owns the process.
    pub scope: Option<String>,
}

impl std::fmt::Display for ProcessOrigin {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "`{}`", self.construct)?;
        if let Some(location) = &self.location {
            write!(f, " at {location}")?;
        }
        if let Some(scope) = &self.scope {
            write!(f, " in `{scope}`")?;
        }
        Ok(())
    }
}

/// When a procedural kernel is invoked by the runtime.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ProcessKind {
    /// Static declarations run before ordinary HDL procedures.
    Initializer,
    #[default]
    Regular,
    /// A final procedure runs only when simulation ends (IEEE 1800-2023 9.2.3).
    Final,
    /// Invoked explicitly by its caller; never enqueued as an initial procedure.
    Callable,
}

/// A pure expression evaluated with the storage of one waiting activation.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProcessEventProbe<A> {
    pub result: A,
    pub resume: u32,
    pub inputs: Vec<A>,
    /// Exclusive probe storage for all lowered stores, including function scratch.
    pub scratch: Vec<A>,
}

/// Local slot indices of a reference passed between automatic frames.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CallReference {
    pub actual: usize,
    pub formal: usize,
}

/// A direct call continuation and its simultaneous reference bindings.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CallReturn {
    pub resume: u32,
    /// One source cell and one destination slot per binding. Lower all
    /// aliases of the same argument to the same live formal slot.
    pub references: Vec<CallReference>,
}

/// Storage switched when several activations execute the same kernel.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProcessFrame<A> {
    /// Number of legal continuation entries in the compiled kernel.
    pub resume_count: usize,
    /// Continuations at which an activation can return from a nested call.
    #[serde(default)]
    pub call_returns: Vec<CallReturn>,
    /// Compiler temporaries and control slots private to each activation.
    pub private: Vec<A>,
    /// Automatic locals shared with children until the declaration is re-entered.
    pub locals: Vec<A>,
    pub random: A,
    pub seed: u32,
    pub starts_with_event_wait: bool,
    pub event_probes: Vec<ProcessEventProbe<A>>,
}
impl<A> ProcessFrame<A> {
    pub fn map<B>(self, mut map: impl FnMut(A) -> B) -> ProcessFrame<B> {
        ProcessFrame {
            resume_count: self.resume_count,
            call_returns: self.call_returns,
            private: self.private.into_iter().map(&mut map).collect(),
            locals: self.locals.into_iter().map(&mut map).collect(),
            random: map(self.random),
            seed: self.seed,
            starts_with_event_wait: self.starts_with_event_wait,
            event_probes: self
                .event_probes
                .into_iter()
                .map(|probe| ProcessEventProbe {
                    result: map(probe.result),
                    resume: probe.resume,
                    inputs: probe.inputs.into_iter().map(&mut map).collect(),
                    scratch: probe.scratch.into_iter().map(&mut map).collect(),
                })
                .collect(),
        }
    }
}

/// State through which one process kernel exchanges control with the runtime.
///
/// A process kernel is a resumable function. On entry it reads `resume` to
/// find where it stopped; before returning it stores the next resume point,
/// a [`ProcessStatus`] code in `status` and, for a delay, the number of time
/// units in `delay`. All three are ordinary two-state state objects, so
/// checkpoints capture a suspended process.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ProcessSlots<A> {
    /// The phase in which the runtime invokes this kernel.
    pub kind: ProcessKind,
    /// This kernel requires Simulation's process scheduler rather than Simulator.
    pub requires_timed_simulation: bool,
    /// Every delay after startup is a constant of at least one time unit.
    /// A compiler-inserted zero-time startup fence is handled by the reference
    /// loop at time zero, before any compiled slot can start.
    pub const_delays: bool,
    /// For an `initial` procedure of a program instance (IEEE 1800-2023
    /// 24.3), the status slot of that instance's first such kernel, which
    /// every kernel of the instance names: the kernel runs in the reactive
    /// region set (24.3.1), and `$exit` and the end of the instance's
    /// kernels act on them together (24.7). `None` for design code.
    pub program: Option<A>,
    /// For a process that runs the actions of a concurrent assertion (IEEE
    /// 1800-2023 16.14), the assertion's own or the final procedure that
    /// fails the pending attempts of a strong until property, `true`: it is
    /// not an initial or always procedure, which a function that forks a
    /// background process needs as its caller (13.4.4), so the runtime
    /// stops the simulation when a function its actions call forks.
    #[serde(default)]
    pub assertion: bool,
    pub resume: A,
    pub status: A,
    pub delay: A,
    /// For a kernel that calls functions which can suspend it, where it
    /// leaves the end of the innermost live frame when it suspends inside
    /// a call (32 bits; zero otherwise). The runtime keeps the stack below
    /// it with the activation until it runs again, and clears the slot.
    pub call_top: Option<A>,
    /// For a kernel whose level waits also end at a time, the variable
    /// holding that time ([`PROCESS_DEADLINE_WIDTH`] bits): an absolute
    /// simulation time in ticks of the global precision in the low 64 bits,
    /// valid when bit [`PROCESS_DEADLINE_ARMED_BIT`] is set, so every time
    /// up to `u64::MAX` is a deadline. When the kernel suspends
    /// at a wait, the scheduler also wakes it at this time; whichever comes
    /// first, the variable change or the time, cancels the other, and the
    /// kernel checks its wait itself. A wait that ends at a time without a
    /// variable change resumes it. A deadline earlier than the time the
    /// kernel suspends at is a time that overflowed (the kernel computes it
    /// as its current time plus a delay, which wraps): the scheduler reports
    /// the delay overflow, as for a delay.
    pub deadline: Option<A>,
}

/// Width of [`ProcessSlots::deadline`].
pub const PROCESS_DEADLINE_WIDTH: usize = 65;

/// The bit of [`ProcessSlots::deadline`] set when the wait ends at the time
/// in the bits below it.
pub const PROCESS_DEADLINE_ARMED_BIT: usize = 64;

/// Width of [`ProcessSlots::call_top`].
pub const PROCESS_CALL_TOP_WIDTH: usize = 32;

/// How a synchronous drive selects its clocking block output (14.16).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ClockingDrive {
    /// A statically named destination, checked when binding the plan.
    Static,
    /// An arm of a virtual interface dispatch. Only the selected
    /// interface receives a drive.
    Virtual,
}

/// Width of a process's or a resumable function unit's resume slot.
pub const PROCESS_RESUME_WIDTH: usize = 16;

/// A kernel fork's child entries form a consecutive range immediately
/// before the parent continuation. The delay word stores its low 16 bits.
/// Reconstruct the full entry for wide kernels without moving the count,
/// join mode or function-unit stack address in the scheduler ABI.
pub fn process_fork_first(word: u64, parent: u64, width: usize) -> Option<u64> {
    let low = word & 0xffff;
    if width <= PROCESS_RESUME_WIDTH || word >> PROCESS_FORK_RESUME_SHIFT != 0 {
        return Some(low);
    }
    let first = parent.checked_sub((word >> 16) & 0xffff)?;
    (first & 0xffff == low).then_some(first)
}

/// Maximum number of live subroutine calls below one process kernel.
pub const MAX_CALL_DEPTH: usize = 4096;

/// The bit of a [`ProcessStatus::Fork`] word where the byte address, in the
/// call stack, of the resume slot of the function unit that forks starts;
/// zero for a fork of the kernel itself. Below it: the first entry (16
/// bits), the number of children (16 bits) and the join mode (2 bits). The
/// entries of a unit's fork are resume points of the unit: each child
/// continues the parent's call, its frames a copy of the parent's with that
/// resume slot set to its entry.
pub const PROCESS_FORK_RESUME_SHIFT: u32 = 34;

/// A call at which a process kernel or a function unit can be suspended
/// inside the callee: the resume point the caller stores there, and the
/// function it calls. A suspended chain of frames is walked through these
/// (see [`FunctionFrame`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct CallResume {
    pub point: u32,
    /// The index of the callee among the program's functions.
    pub function: u32,
}

/// What the runtime needs to read the frame of a function unit that a
/// process is suspended inside: the collector finds the heap handles of a
/// saved call stack through it.
///
/// The first frame of a chain starts at offset zero of the stack and each
/// callee's frame right after its caller's, so the frames are walked from
/// the kernel's resume point down: the [`CallResume`] of that point names
/// the first function, whose `resume` slot names the call it is suspended
/// in, and so on.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct FunctionFrame {
    /// The bytes of the frame.
    pub size: usize,
    /// For a resumable unit, the byte offset and the width in bits of its
    /// resume slot.
    pub resume: Option<(usize, usize)>,
    /// The calls at which it can be suspended inside the callee.
    pub calls: Vec<CallResume>,
    /// The byte offset and kind of each heap handle slot.
    pub handles: Vec<(usize, ValueKind)>,
    /// Bit offsets of string handles inside mixed record slots.
    #[serde(default)]
    pub embedded_strings: Vec<usize>,
}

impl<A> ProcessSlots<A> {
    pub fn map<B>(self, mut map: impl FnMut(A) -> B) -> ProcessSlots<B> {
        ProcessSlots {
            kind: self.kind,
            requires_timed_simulation: self.requires_timed_simulation,
            const_delays: self.const_delays,
            program: self.program.map(&mut map),
            assertion: self.assertion,
            resume: map(self.resume),
            status: map(self.status),
            delay: map(self.delay),
            call_top: self.call_top.map(&mut map),
            deadline: self.deadline.map(&mut map),
        }
    }

    pub fn iter(&self) -> impl Iterator<Item = &A> {
        [&self.resume, &self.status, &self.delay].into_iter()
    }
}

/// Width of [`ProcessSlots::status`].
pub const PROCESS_STATUS_WIDTH: usize = 8;
/// Width of [`ProcessSlots::delay`].
pub const PROCESS_DELAY_WIDTH: usize = 64;

/// Width of every occurrence counter of an [`EventWatch`]. Counters wrap;
/// only their inequality is meaningful.
pub const EVENT_COUNTER_WIDTH: usize = 32;

/// The occurrences an event counter counts on its watched signal (IEEE
/// 1800-2023 9.4.2, Table 9-2).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum CounterKind {
    /// Any change of the value, including the unknown bits.
    Changes,
    /// A positive edge of the least significant bit.
    Rises,
    /// A negative edge of the least significant bit.
    Falls,
}

impl CounterKind {
    pub const ALL: [Self; 3] = [Self::Changes, Self::Rises, Self::Falls];

    /// The counter kind that wakes an event domain of `kind`.
    pub const fn for_domain(kind: DomainKind) -> Self {
        match edges::polarity(kind) {
            Some(true) => Self::Rises,
            Some(false) => Self::Falls,
            None => Self::Changes,
        }
    }
}

/// A counted signal: a signal that an event control or flip-flop domain
/// watches and that one unit may store twice without the runtime checking
/// in between. Its occurrences are counted in two-state counter objects.
///
/// Generated code bumps the counters around each such store (see
/// `celox_frontend_core::watch`) and the host and the scheduler bump them on
/// their writes. Every other watched signal is checked by value. The
/// counters are ordinary state.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct EventWatch<A> {
    pub signal: A,
    pub width: usize,
    pub four_state: bool,
    pub changes: Option<A>,
    pub rises: Option<A>,
    pub falls: Option<A>,
    /// Canonical event domains that the counter of the given kind triggers
    /// instead of edge detection by value.
    pub domains: Vec<(A, CounterKind)>,
}

impl<A: Copy> EventWatch<A> {
    pub fn counter(&self, kind: CounterKind) -> Option<A> {
        match kind {
            CounterKind::Changes => self.changes,
            CounterKind::Rises => self.rises,
            CounterKind::Falls => self.falls,
        }
    }

    /// The present counters and their kinds.
    pub fn counters(&self) -> impl Iterator<Item = (CounterKind, A)> + '_ {
        CounterKind::ALL
            .into_iter()
            .filter_map(|kind| Some((kind, self.counter(kind)?)))
    }

    pub fn map<B>(&self, mut map: impl FnMut(A) -> B) -> EventWatch<B> {
        EventWatch {
            signal: map(self.signal),
            width: self.width,
            four_state: self.four_state,
            changes: self.changes.map(&mut map),
            rises: self.rises.map(&mut map),
            falls: self.falls.map(&mut map),
            domains: self
                .domains
                .iter()
                .map(|&(event, kind)| (map(event), kind))
                .collect(),
        }
    }
}

/// Counter objects a frontend declares for a signal that one of its units
/// may store twice between two runtime checks. Assembly turns them into an
/// [`EventWatch`] only if something watches the signal.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CounterSlots<A> {
    pub signal: A,
    pub changes: A,
    pub rises: A,
    pub falls: A,
}

impl<A: Copy> CounterSlots<A> {
    pub fn counter(&self, kind: CounterKind) -> A {
        match kind {
            CounterKind::Changes => self.changes,
            CounterKind::Rises => self.rises,
            CounterKind::Falls => self.falls,
        }
    }

    pub fn map<B>(self, mut map: impl FnMut(A) -> B) -> CounterSlots<B> {
        CounterSlots {
            signal: map(self.signal),
            changes: map(self.changes),
            rises: map(self.rises),
            falls: map(self.falls),
        }
    }
}

/// An event or level wait of a process kernel. A kernel suspended with
/// [`ProcessStatus::Wait`] stores the index of the site among its process's
/// sites in its delay slot.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WaitSite<A> {
    /// A change of an operand runs a generated comparison in the
    /// suspended frame before another write can hide the occurrence.
    #[serde(default)]
    pub sampled: bool,
    /// Index of the process in [`RuntimeSchema::processes`].
    pub process: usize,
    /// Occurrences that may satisfy the wait. The runtime resumes the
    /// process at the first one after the wait began; a site whose kernel
    /// checks a condition at its resume point decides itself whether it
    /// continues.
    pub terms: Vec<(A, CounterKind)>,
    /// Positions whose signal holds a named-event handle captured on entry.
    /// These terms match triggers of that object (15.5.2).
    #[serde(default)]
    pub named: Vec<usize>,
    /// The `iff` condition of each term, or empty when no term has one. An
    /// occurrence of a term with a gate satisfies the wait only if the gate
    /// is a known 1 when the occurrence happens (IEEE 1800-2023 9.4.2.3).
    #[serde(default = "Vec::new")]
    pub gates: Vec<Option<WaitGate<A>>>,
}

/// The `iff` condition of a wait term: a signal whose least significant bit
/// holds it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct WaitGate<A> {
    pub signal: A,
    /// Both operands are plain variables whose values can be read at an
    /// assignment boundary, including activation-local variables without counters.
    pub at_write: bool,
    /// Counters that the writes of the term's signal bump at the write
    /// itself, judging the gate there. Activation-local variables instead use
    /// runtime assignment boundaries. Expressions and continuous/flip-flop
    /// drivers clear `at_write` and require a settled observation.
    pub counters: Option<GateCounters<A>>,
}

/// The occurrences of a gated term's kind that writes caused: `gated` those
/// while the gate was a known 1, `all` every one. A change of the signal
/// that neither counted, such as a raw host write, is judged with the gate
/// when it is detected.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct GateCounters<A> {
    pub gated: A,
    pub all: A,
}

impl<A: Copy> WaitGate<A> {
    pub fn map<B>(&self, mut map: impl FnMut(A) -> B) -> WaitGate<B> {
        WaitGate {
            signal: map(self.signal),
            at_write: self.at_write,
            counters: self.counters.map(|counters| GateCounters {
                gated: map(counters.gated),
                all: map(counters.all),
            }),
        }
    }

    /// The gate's signal and counters.
    pub fn reads(&self) -> impl Iterator<Item = A> {
        std::iter::once(self.signal).chain(
            self.counters
                .into_iter()
                .flat_map(|counters| [counters.gated, counters.all]),
        )
    }
}

impl<A: Copy> WaitSite<A> {
    pub fn map<B>(&self, mut map: impl FnMut(A) -> B) -> WaitSite<B> {
        WaitSite {
            sampled: self.sampled,
            process: self.process,
            named: self.named.clone(),
            terms: self
                .terms
                .iter()
                .map(|&(signal, kind)| (map(signal), kind))
                .collect(),
            gates: self
                .gates
                .iter()
                .map(|gate| gate.as_ref().map(|gate| gate.map(&mut map)))
                .collect(),
        }
    }

    /// The gate of term `index`.
    pub fn gate(&self, index: usize) -> Option<WaitGate<A>> {
        self.gates.get(index).copied().flatten()
    }

    /// The signals the runtime reads to judge the wait: its terms' signals,
    /// gates and gate counters.
    pub fn reads(&self) -> impl Iterator<Item = A> + '_ {
        self.terms
            .iter()
            .map(|&(signal, _)| signal)
            .chain(self.gates.iter().flatten().flat_map(WaitGate::reads))
    }
}

/// A nonblocking assignment of a process kernel. A kernel that returns
/// [`ProcessStatus::Nba`] stores the index of the site among its process's
/// sites in its delay slot.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NbaSite<A> {
    /// Global precision ticks from evaluation to the NBA update.
    #[serde(default)]
    pub delay: u64,
    /// The 64-bit delay captured at issue time when the delay is variable.
    pub delay_slot: Option<A>,
    /// Character subscript sampled at issue time for a byte update to a string handle.
    pub string_index: Option<A>,
    /// Index of the process in [`RuntimeSchema::processes`].
    pub process: usize,
    /// The assigned object and the static part of the assigned bit range.
    pub target: A,
    pub lsb: usize,
    pub width: usize,
    /// Staging object of `width` bits holding the assigned value, with the
    /// target's state representation.
    pub value: A,
    /// For an assignment whose position is computed at run time, the
    /// staging objects of the position.
    pub position: Option<NbaPosition<A>>,
    /// One-bit flag of a site whose destination has no other writer in the
    /// design (no other nonblocking site, no store of any unit, not a
    /// top-level port) and whose update order nothing observes (no wait,
    /// counter, event domain or combinational observer reads it, directly
    /// or through combinational logic): publication places flagged updates
    /// after the queued ones. Without the flag the assignment goes through
    /// the ordered queue.
    ///
    /// The kernel stages the value and sets the flag without returning;
    /// publication commits flagged sites and clears the flags. A kernel
    /// reaching the site again while the flag is set returns
    /// [`ProcessStatus::Nba`] first, so the runtime queues the staged value.
    pub pending: Option<A>,
    /// The site belongs to a fused flip-flop domain rather than a process
    /// kernel: the domain's commit unit stages the value and sets the
    /// pending flag, and publication queues the update for its due time.
    /// The named process only groups the sites for publication; its kernel
    /// never runs them.
    #[serde(default)]
    pub unit: bool,
    /// The update happens in the Re-NBA region of its time slot rather
    /// than in the NBA region, as a program's does: a synchronous drive of
    /// a clocking block output (IEEE 1800-2023 14.16). Such a site always
    /// takes the queued path.
    #[serde(default)]
    pub re_nba: bool,
}

impl<A: Copy> NbaSite<A> {
    pub fn map<B>(&self, mut map: impl FnMut(A) -> B) -> NbaSite<B> {
        NbaSite {
            delay: self.delay,
            delay_slot: self.delay_slot.map(&mut map),
            string_index: self.string_index.map(&mut map),
            process: self.process,
            target: map(self.target),
            lsb: self.lsb,
            width: self.width,
            value: map(self.value),
            position: self.position.map(|position| position.map(&mut map)),
            pending: self.pending.map(&mut map),
            unit: self.unit,
            re_nba: self.re_nba,
        }
    }
}

/// The run-time position of a nonblocking assignment: two-state staging
/// objects holding a bit offset added to the site's `lsb` and the number of
/// bits written there, the low bits of the value and at most the site's
/// `width`. Zero bits write nothing, as for a position outside the target
/// or one with an unknown bit (IEEE 1800-2023 7.4.6, 11.5.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NbaPosition<A> {
    pub offset: A,
    pub width: A,
}

impl<A: Copy> NbaPosition<A> {
    pub fn map<B>(&self, mut map: impl FnMut(A) -> B) -> NbaPosition<B> {
        NbaPosition {
            offset: map(self.offset),
            width: map(self.width),
        }
    }
}

/// Controls which combinational stores dead store elimination preserves.
///
/// The policy is part of the runtime contract: host-side handles resolve
/// only to state the policy guarantees to keep, so a design that happens to
/// read a signal today cannot make a testbench depend on it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum DeadStorePolicy {
    /// Keep all stores (no dead store elimination). Default for user-facing builds.
    #[default]
    Off,
    /// Eliminate stores except those explicitly marked live via `live_signal()`
    /// and those loaded by execution units.
    PreserveListedSignals,
    /// Eliminate stores except those to top-module ports and those loaded by EUs.
    PreserveTopPorts,
    /// Eliminate stores except those to ports of *all* instances and those loaded by EUs.
    PreserveAllPorts,
}

/// One simulation tick, expressed as a power of ten seconds.
/// Valid SystemVerilog/VCD scales range from 1 fs (-15) to 100 s (2).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "i32", into = "i32")]
pub struct TimePrecision(i32);

impl TimePrecision {
    pub fn exponent(self) -> i32 {
        self.0
    }

    /// The magnitude and physical unit used by a VCD `$timescale` header.
    pub fn vcd_timescale(self) -> (u8, &'static str) {
        let magnitude = 10u8.pow(self.0.rem_euclid(3) as u32);
        let unit = ["s", "ms", "us", "ns", "ps", "fs"][(-self.0.div_euclid(3)) as usize];
        (magnitude, unit)
    }
}

impl Default for TimePrecision {
    /// Scale-free frontends use the same 1ps tick as the SV implementation default.
    fn default() -> Self {
        Self(-12)
    }
}

impl TryFrom<i32> for TimePrecision {
    type Error = &'static str;
    fn try_from(exponent: i32) -> Result<Self, Self::Error> {
        if (-15..=2).contains(&exponent) {
            Ok(Self(exponent))
        } else {
            Err("time precision must be between 1fs and 100s")
        }
    }
}

impl From<TimePrecision> for i32 {
    fn from(precision: TimePrecision) -> Self {
        precision.0
    }
}

/// Timed-only preparation for runtime static declarations. Ordinary folded
/// initial writes remain in the plain simulator's image; a timed simulation
/// resets their targets, executes declarations, then replays these writes.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DeclarationStartup<A> {
    pub reset: Vec<InitialStateValue<A>>,
    pub ordinary: Vec<InitialStateValue<A>>,
    pub snapshots: Vec<(VarAtomBase<A>, A)>,
    pub counter_snapshots: Vec<(A, A)>,
    pub probes: Vec<(VarAtomBase<A>, A)>,
}

impl<A: Copy> DeclarationStartup<A> {
    pub fn map<B>(&self, mut map: impl FnMut(A) -> B) -> DeclarationStartup<B> {
        let mut values = |values: &[InitialStateValue<A>]| {
            values
                .iter()
                .map(|value| InitialStateValue {
                    address: map(value.address),
                    data: value.data.clone(),
                })
                .collect()
        };
        let reset = values(&self.reset);
        let ordinary = values(&self.ordinary);
        DeclarationStartup {
            reset,
            ordinary,
            snapshots: self
                .snapshots
                .iter()
                .map(|(source, saved)| {
                    (
                        VarAtomBase::new(map(source.id), source.access.lsb, source.access.msb),
                        map(*saved),
                    )
                })
                .collect(),
            counter_snapshots: self
                .counter_snapshots
                .iter()
                .map(|(counter, saved)| (map(*counter), map(*saved)))
                .collect(),
            probes: self
                .probes
                .iter()
                .map(|(source, counter)| {
                    (
                        VarAtomBase::new(map(source.id), source.access.lsb, source.access.msb),
                        map(*counter),
                    )
                })
                .collect(),
        }
    }
}

/// Source-independent runtime diagnostics and observable event descriptions.
#[derive(Clone, Debug)]
pub struct RuntimeSchema<A> {
    pub runtime_errors: HashMap<i64, RuntimeErrorInfo<A>>,
    pub runtime_event_sites: Vec<RuntimeEventSite>,
    /// Extern functions called by `ExternCall`, by index.
    pub extern_functions: Vec<ExternFunction>,
    pub comb_observers: Vec<RuntimeCombObserver<A>>,
    /// Persistent state read directly by host-side testbench execution. These
    /// are optimization roots even when no SIR instruction loads them.
    pub testbench_read_roots: HashSet<A>,
    /// Bit ranges written by RTL execution units. External component outputs
    /// may not overlap these ranges because that would create multiple drivers.
    pub rtl_writes: HashSet<VarAtomBase<A>>,
    /// State objects written by combinational logic. Their values are
    /// derived from the other state, so state files recompute rather than
    /// compare them.
    pub comb_writes: HashSet<A>,
    /// Stateful combinational process writes, excluded from derived-value
    /// classification when the optimizer builds `comb_writes`.
    pub persistent_comb_state: HashSet<A>,
    pub declaration_startup: Option<DeclarationStartup<A>>,
    /// Dead store elimination policy the program was compiled with. Together
    /// with `live_signals` and the design it decides which combinationally
    /// written state the host may observe.
    pub dead_store_policy: DeadStorePolicy,
    /// State explicitly declared observable for dead store elimination.
    pub live_signals: HashSet<A>,
    /// Control slots of the process kernels, in kernel order.
    pub processes: Vec<ProcessSlots<A>>,
    /// Source procedures of the process kernels, in kernel order.
    pub process_origins: Vec<ProcessOrigin>,
    pub process_frames: Vec<Option<ProcessFrame<A>>>,
    /// For each kernel, in kernel order, the calls at which it can be
    /// suspended inside the callee (see [`FunctionFrame`]); a missing entry
    /// is none.
    pub process_call_resumes: Vec<Vec<CallResume>>,
    /// The frame of each function unit of the program, by function index.
    pub function_frames: Vec<FunctionFrame>,
    /// Counted signals and their occurrence counters.
    pub watches: Vec<EventWatch<A>>,
    /// Bit ranges whose changes bump an occurrence counter: the sensitivity
    /// of change-gated combinational processes and comb observers. Design
    /// code counts its own writes; the runtime counts the writes it makes,
    /// such as the nonblocking updates it publishes.
    pub occurrence_probes: Vec<(VarAtomBase<A>, A)>,
    /// Wait sites of the process kernels. A process's sites appear in the
    /// order of its local site indices.
    pub wait_sites: Vec<WaitSite<A>>,
    /// Nonblocking assignment sites of the process kernels, ordered like
    /// `wait_sites`.
    pub nba_sites: Vec<NbaSite<A>>,
    /// Synchronous host operations of the process kernels.
    pub host_request_sites: Vec<HostRequestSite<A>>,
    /// Canonical event domains whose evaluation commits the results of
    /// their blocking assignments, in the active region; their apply units
    /// commit only the nonblocking results.
    pub active_commits: Vec<A>,
    /// Canonical event domains whose evaluation may halt the simulation
    /// (`$finish`, `$stop`, `$fatal`, or a runtime error), so single-domain
    /// evaluation splits `eval_only` and `apply` and leaves NBAs unpublished
    /// when evaluation halts.
    pub halt_domains: Vec<A>,
    /// Objects through which design code reads the simulation time, at
    /// most one per module instance. Before each round a timed scheduler
    /// stores the current time into each, as [`TIME_SLOT_WIDTH`] bits.
    pub time_slots: Vec<A>,
    /// Variables of `$sampled` operands and their copies, which hold the
    /// value of the variable in the Preponed region (IEEE 1800-2023
    /// 16.5.1): a host copies each variable into its copy when a time slot
    /// is over, and once before the first.
    pub sample_shadows: Vec<(A, A)>,
    /// Variables and copies that start with the variable's value, such as
    /// the `$past` histories (IEEE 1800-2023 16.9.3): a host copies each
    /// once before the first time slot.
    pub initial_copies: Vec<(A, A)>,
    /// The state a compiled scheduler exchanges with the runtime, and the
    /// scheduler itself once one is generated. Present when the design has
    /// process kernels.
    pub scheduler: Option<SchedulerSchema<A>>,
    /// Generated units that run an edge of an event with every derived
    /// clock domain it reaches, for the events that have them.
    pub derived_edges: Vec<DerivedEdgeUnits<A>>,
    /// The partitions of a partitioned combinational settle, when it is
    /// partitioned.
    pub settle_partitions: Option<SettlePartitions<A>>,
}

/// A combinational settle split into partitions that run only when state
/// they read changed since they last ran.
///
/// Byte `p` of `flags` is partition `p`'s dirty flag. The byte after the
/// last partition's is the untracked byte ([`settle_untracked_flag`]), set
/// once state may change without anyone setting flags (a retained raw
/// view), after which every partition always runs; the wait flags follow
/// it ([`settle_wait_flag`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SettlePartitions<A> {
    pub flags: A,
    pub partitions: u32,
    /// State the settle reads or writes, with the partitions to mark when
    /// something other than the settle writes it. A written object lists
    /// its writers as well, so that, as in a single pass, the settle
    /// recomputes it.
    pub marks: Vec<(A, Vec<u32>)>,
    /// The partitions of `marks` that read and write only some bits of an
    /// object, with those bits (inclusive `lsb`, `msb` ranges of the object's
    /// value), sorted by partition: a write of other bits need not mark
    /// them. A partition of `marks` that is not listed reads or writes all of
    /// the object, or bits no static range names.
    pub read_bits: Vec<(A, Vec<(u32, Vec<(usize, usize)>)>)>,
    /// After the untracked byte, one flag byte per process of
    /// [`RuntimeSchema::processes`]: the compiled scheduler checks a
    /// process's edge wait only when its flag is set, and `marks` list the
    /// flag ([`settle_wait_flag`]) for the signals and counters the wait
    /// watches. Zero when the flags have no such bytes.
    pub waits: u32,
    /// The whole-variable copies of the settle, target then source: the plan
    /// counts a reader of the target as a reader of the source, so an
    /// identity-store alias may merge their homes (nothing else marks the
    /// target's readers once its store is gone).
    pub copies: Vec<(A, A)>,
    /// Whether the flags end with run counters ([`settle_profile_offset`]).
    pub profile: bool,
}

/// The index of the untracked byte among the flags of a partitioned settle
/// of `partitions` partitions: it follows the partitions' bytes.
pub const fn settle_untracked_flag(partitions: usize) -> usize {
    partitions
}

/// The index of the wait flag of `process` among the flags of a partitioned
/// settle of `partitions` partitions: the wait flags follow the untracked
/// byte.
pub const fn settle_wait_flag(partitions: usize, process: usize) -> usize {
    partitions + 1 + process
}

/// The number of flag bytes of a partitioned settle of `partitions`
/// partitions and `waits` wait flags.
pub const fn settle_flag_count(partitions: usize, waits: usize) -> usize {
    partitions + 1 + waits
}

/// The byte offset, among the flags of a partitioned settle, of its run
/// counters when it counts its work: little-endian 64-bit words, first one
/// per partition counting its runs, then one per partition counting the runs
/// in which something it compares changed, then the settles. They follow the
/// flags proper ([`settle_flag_count`]) at an 8-byte boundary.
pub const fn settle_profile_offset(partitions: usize, waits: usize) -> usize {
    settle_flag_count(partitions, waits).div_ceil(8) * 8
}

/// The bytes of the run counters of a settle of `partitions` partitions
/// ([`settle_profile_offset`]).
pub const fn settle_profile_bytes(partitions: usize) -> usize {
    (2 * partitions + 1) * 8
}

/// The process units that run the edges of one event together with its
/// derived clock domains, the signal having already moved. Each reads
/// [`SchedulerSlots::dirty`] to know whether combinational logic must
/// settle before the domains evaluate.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct DerivedEdgeUnits<A> {
    /// The canonical event.
    pub event: A,
    /// Indices among the process units of the rising and the falling edge.
    pub rising: usize,
    pub falling: usize,
}

/// Width of [`SchedulerSlots::limit`], [`SchedulerSlots::now`],
/// [`SchedulerSlots::next`],
/// [`SchedulerSlots::exit_arg`], [`SchedulerSlots::count`],
/// [`SchedulerSlots::current`], [`SchedulerSlots::cont`] and every
/// [`SchedulerSlots::wake`] object, and of each element of
/// [`SchedulerSlots::clock_next`] and [`SchedulerSlots::clock_period`].
pub const SCHEDULER_TIME_WIDTH: usize = 64;
/// The minimum capacity of host periodic clock storage: one element of
/// [`SchedulerSlots::clock_next`] and [`SchedulerSlots::clock_period`], and
/// one bit of the clock masks, per entry of [`SchedulerSchema::clocks`].
pub const SCHEDULER_CLOCKS: usize = 64;
/// [`SchedulerSlots::next`] of a run that returned without judging its next
/// slot. A judged next slot comes after the run's limit, so it is never at
/// time zero.
pub const SCHEDULER_NEXT_UNJUDGED: u64 = 0;
/// Width of [`SchedulerSlots::exit`], [`SchedulerSlots::finish`],
/// [`SchedulerSlots::dirty`] and every [`SchedulerSlots::waiting`] object.
/// Wait baselines use at least this width; masks scale with the design.
pub const SCHEDULER_FLAG_WIDTH: usize = 8;
/// Width of the private control word at [`SchedulerSlots::defer_limit_settle`].
/// Its low byte is the defer flag; the other fields are internal to a run.
pub const SCHEDULER_CONTROL_WIDTH: usize = 128;
/// Bit position of the private Active-wave continuation byte in that word.
pub const SCHEDULER_ACTIVE_RESUME_BIT: usize = 8;
/// Compiled region: 0 Active, 1 Observed, 2 Reactive.
pub const SCHEDULER_ASSERTION_PHASE_BIT: usize = 16;
/// Bit position of the borrowed synchronous host-services pointer in that word.
pub const SCHEDULER_HOST_CONTEXT_BIT: usize = 64;

/// Hidden state objects through which a compiled scheduler and the runtime
/// exchange a run of time slots. Between the runs of one run loop of the
/// runtime they may keep the state of the scheduler's kernels and clocks;
/// outside it they hold no state: the runtime's scheduling state is the
/// source of truth, so state files leave them out.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct SchedulerSlots<A> {
    /// The last time the run may reach.
    pub limit: A,
    /// The time of the last slot the run reached.
    pub now: A,
    /// After a [`SchedulerExit::Limit`] exit, the time of the next slot of
    /// the scheduler's own work, `u64::MAX` for none, or
    /// [`SCHEDULER_NEXT_UNJUDGED`] when the run returned at its budget or
    /// event batch without judging it, or when that slot is at `u64::MAX`.
    pub next: A,
    /// Why the run returned, a [`SchedulerExit`] code.
    pub exit: A,
    /// The process an exit concerns.
    pub exit_arg: A,
    /// Set when a `$finish` record was emitted in the unit just run.
    pub finish: A,
    /// Where a shared combinational settle continues.
    pub cont: A,
    /// Set when state combinational logic reads may have changed since its
    /// last settle. The caller initializes this before every scheduler run;
    /// timed runs set it even after a checkpoint restore or partial-slot exit.
    pub dirty: A,
    /// Register publication events pending since the last compiled settle.
    pub settle_events: A,
    /// Set by a caller that observes the design itself (the compiled
    /// testbench) while it runs the scheduler: a run that reaches its limit
    /// then leaves a deferred settle pending instead of settling for the
    /// host.
    /// Its low byte is the flag. The rest of this private control word holds
    /// an Active-wave continuation and a borrowed host-services context.
    pub defer_limit_settle: A,
    /// The number of time slots the run ran.
    pub count: A,
    /// The most time slots the run may run: it returns at the end of the
    /// slot that reaches this count, as at its limit.
    pub budget: A,
    /// The runtime events the run recorded. It returns at the end of the
    /// slot in which they reach an eighth of the ring buffer, so that the
    /// host can drain it before it overflows.
    pub events: A,
    /// The kernel running when the run returned, `u64::MAX` for none.
    pub current: A,
    /// The levels of the event signals at the start of the last slot, one
    /// bit per event in event order. Above the level plane (whose capacity
    /// is `unknown_levels`' width), three 32-bit occurrence-counter baselines
    /// per counted signal preserve short pulses across native runs.
    pub levels: A,
    /// Which of [`Self::levels`] are unknown (x or z) in a four-state
    /// design, one bit per event as there; the level's bit then tells x
    /// from z.
    pub unknown_levels: A,
    /// The kernels ready to run in the current slot, one bit per kernel in
    /// kernel order.
    pub ready: A,
    /// The kernels waiting for their wake time, one bit per kernel in kernel
    /// order: those whose [`Self::waiting`] is set with a delay status. The
    /// scheduler recomputes it when it enters and keeps it up to date as
    /// kernels suspend, so a slot scans only the kernels that can be due.
    /// The next mask of the same width holds this slot's pending Inactive
    /// continuations, transferred to ready together before NBA publication.
    pub timed: A,
    /// The time each process kernel resumes at, in kernel order, valid
    /// where [`Self::waiting`] is set and the kernel's status is a delay.
    pub wake: Vec<A>,
    /// Whether each process kernel waits for its wake time or event; a
    /// kernel that does both waits for the one its status names.
    pub waiting: Vec<A>,
    /// The level a kernel waiting for an event last saw its signal at, in
    /// the bits below [`BASELINE_TERM_SHIFT`], and above them the edge it
    /// waits for, as an index into
    /// [`schedule::ProcessModel::wait_terms`].
    pub baseline: Vec<A>,
    /// The time of each host clock's next edge, one element per entry of
    /// [`SchedulerSchema::clocks`], valid where [`Self::clock_armed`] is set.
    pub clock_next: A,
    /// The period of each host clock, one element per clock.
    pub clock_period: A,
    /// The level each host clock's next edge sets, one bit per clock.
    pub clock_value: A,
    /// Whether each host clock has a next edge, one bit per clock.
    pub clock_armed: A,
}

impl<A> SchedulerSlots<A> {
    /// Reserve the same scheduler ABI for a direct image and a scheduled image.
    pub fn declare(
        process_count: usize,
        expected_events: usize,
        nba_sites: usize,
        can_delay_inactive: bool,
        mut declare: impl FnMut(String, usize) -> A,
    ) -> Self {
        use crate::{
            SCHEDULER_CLOCKS as CLOCKS, SCHEDULER_FLAG_WIDTH as FLAG, SCHEDULER_TIME_WIDTH as TIME,
        };
        let events = expected_events.next_multiple_of(TIME).max(TIME);
        let clocks = events.max(CLOCKS);
        let process_bits = process_count.next_multiple_of(TIME).max(TIME);
        SchedulerSlots {
            limit: declare("limit".into(), TIME),
            now: declare("now".into(), TIME),
            next: declare("next".into(), TIME),
            exit: declare("exit".into(), FLAG),
            exit_arg: declare("exit_arg".into(), events * 2),
            finish: declare("finish".into(), FLAG),
            cont: declare("cont".into(), TIME),
            dirty: declare("dirty".into(), FLAG),
            settle_events: declare(
                "settle_events".into(),
                (events + nba_sites).next_multiple_of(TIME) + TIME,
            ),
            defer_limit_settle: declare(
                "defer_limit_settle".into(),
                crate::SCHEDULER_CONTROL_WIDTH,
            ),
            count: declare("count".into(), TIME),
            budget: declare("budget".into(), TIME),
            events: declare("events".into(), TIME),
            current: declare("current".into(), TIME),
            levels: declare("levels".into(), events),
            unknown_levels: declare("unknown_levels".into(), events),
            ready: declare("ready".into(), process_bits),
            timed: declare(
                "timed".into(),
                if can_delay_inactive {
                    2 * process_bits
                } else {
                    process_bits
                },
            ),
            wake: (0..process_count)
                .map(|index| declare(format!("wake[{index}]"), TIME))
                .collect(),
            waiting: (0..process_count)
                .map(|index| declare(format!("waiting[{index}]"), FLAG))
                .collect(),
            baseline: (0..process_count)
                .map(|index| declare(format!("baseline[{index}]"), FLAG))
                .collect(),
            clock_next: declare("clock_next".into(), TIME * clocks),
            clock_period: declare("clock_period".into(), TIME * clocks),
            clock_value: declare("clock_value".into(), clocks),
            clock_armed: declare("clock_armed".into(), clocks),
        }
    }
}

impl<A> SchedulerSlots<A> {
    pub fn map<B>(self, mut map: impl FnMut(A) -> B) -> SchedulerSlots<B> {
        SchedulerSlots {
            limit: map(self.limit),
            now: map(self.now),
            next: map(self.next),
            exit: map(self.exit),
            exit_arg: map(self.exit_arg),
            finish: map(self.finish),
            cont: map(self.cont),
            dirty: map(self.dirty),
            settle_events: map(self.settle_events),
            defer_limit_settle: map(self.defer_limit_settle),
            count: map(self.count),
            budget: map(self.budget),
            events: map(self.events),
            current: map(self.current),
            levels: map(self.levels),
            unknown_levels: map(self.unknown_levels),
            ready: map(self.ready),
            timed: map(self.timed),
            wake: self.wake.into_iter().map(&mut map).collect(),
            waiting: self.waiting.into_iter().map(&mut map).collect(),
            baseline: self.baseline.into_iter().map(&mut map).collect(),
            clock_next: map(self.clock_next),
            clock_period: map(self.clock_period),
            clock_value: map(self.clock_value),
            clock_armed: map(self.clock_armed),
        }
    }

    /// Every slot.
    pub fn iter(&self) -> impl Iterator<Item = &A> {
        [
            &self.limit,
            &self.now,
            &self.next,
            &self.exit,
            &self.exit_arg,
            &self.finish,
            &self.cont,
            &self.dirty,
            &self.settle_events,
            &self.defer_limit_settle,
            &self.count,
            &self.budget,
            &self.events,
            &self.current,
            &self.levels,
            &self.unknown_levels,
            &self.ready,
            &self.timed,
            &self.clock_next,
            &self.clock_period,
            &self.clock_value,
            &self.clock_armed,
        ]
        .into_iter()
        .chain(&self.wake)
        .chain(&self.waiting)
        .chain(&self.baseline)
    }
}

/// Why a run of the compiled scheduler returned.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[repr(u8)]
pub enum SchedulerExit {
    /// The next time slot is after the limit.
    Limit = 0,
    /// A process or a `$finish` record finished the simulation.
    Finish = 1,
    /// The delay of process [`SchedulerSlots::exit_arg`] overflows the
    /// simulation time.
    DelayOverflow = 2,
    /// A process suspended in a way the scheduler does not compile.
    Internal = 3,
    /// The next edge of host clock [`SchedulerSlots::exit_arg`] overflows
    /// the simulation time.
    ClockOverflow = 4,
}

impl SchedulerExit {
    pub const fn from_code(code: u8) -> Option<Self> {
        match code {
            0 => Some(Self::Limit),
            1 => Some(Self::Finish),
            2 => Some(Self::DelayOverflow),
            3 => Some(Self::Internal),
            4 => Some(Self::ClockOverflow),
            _ => None,
        }
    }
}

/// A design's compiled scheduler: the process unit that runs time slots of
/// the kernels it compiles, and its slots.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct SchedulerSchema<A> {
    pub slots: SchedulerSlots<A>,
    /// The index of the scheduler unit among the process units, after the
    /// kernels; `None` when no scheduler was generated.
    pub unit: Option<usize>,
    /// Per process kernel, why the scheduler does not run it, or `None` when
    /// it does.
    pub fallback: Vec<Option<String>>,
    /// The event signals the scheduler's kernels write or its host clocks
    /// may drive, in the order of the bits of [`SchedulerSlots::levels`].
    pub events: Vec<A>,
    /// The event signals a host periodic clock may drive inside the
    /// scheduler's slots, in the order of its clock slots.
    pub clocks: Vec<A>,
    /// Per process kernel, the event signals it writes, as indices into
    /// [`Self::events`]; empty for a kernel the scheduler does not run.
    pub kernel_events: Vec<Vec<usize>>,
    /// Per process kernel, whether a domain may change what one of its
    /// waits waits for: a combinational or sequential unit or a
    /// nonblocking assignment may write its signal, or a gate or probe is
    /// judged only after settling. The reference loop resumes such a kernel
    /// a round after the wave, which a host observing data sees in between.
    pub domain_waits: Vec<bool>,
    /// The scheduler shows a host that watches every update of a slot
    /// each of them: after each kernel run, after the host clocks of a slot
    /// apply, and before and after each settle.
    pub update_points: bool,
    /// The process kernels with value change points: they show the host
    /// each blocking update of a watched object as they make it, through
    /// the host context slot, so the host runs them with that context.
    pub value_change_kernels: Vec<usize>,
    /// The generated scheduler refreshes the sampled-value shadows at
    /// every slot it starts, so a compiled run may span many timestamps
    /// without the runtime refreshing them between slots.
    #[serde(default)]
    pub refreshes_sample_shadows: bool,
}

impl<A> SchedulerSchema<A> {
    pub fn map<B>(self, map: impl FnMut(A) -> B) -> SchedulerSchema<B> {
        let mut map = map;
        SchedulerSchema {
            slots: self.slots.map(&mut map),
            unit: self.unit,
            fallback: self.fallback,
            events: self.events.into_iter().map(&mut map).collect(),
            clocks: self.clocks.into_iter().map(map).collect(),
            kernel_events: self.kernel_events,
            domain_waits: self.domain_waits,
            update_points: self.update_points,
            value_change_kernels: self.value_change_kernels,
            refreshes_sample_shadows: self.refreshes_sample_shadows,
        }
    }
}

/// Width of every [`RuntimeSchema::time_slots`] object.
pub const TIME_SLOT_WIDTH: usize = 64;

impl<A> Default for RuntimeSchema<A> {
    fn default() -> Self {
        Self {
            runtime_errors: HashMap::default(),
            runtime_event_sites: Vec::new(),
            extern_functions: Vec::new(),
            comb_observers: Vec::new(),
            testbench_read_roots: HashSet::default(),
            rtl_writes: HashSet::default(),
            comb_writes: HashSet::default(),
            persistent_comb_state: HashSet::default(),
            declaration_startup: None,
            dead_store_policy: DeadStorePolicy::Off,
            live_signals: HashSet::default(),
            processes: Vec::new(),
            process_origins: Vec::new(),
            process_frames: Vec::new(),
            process_call_resumes: Vec::new(),
            function_frames: Vec::new(),
            watches: Vec::new(),
            occurrence_probes: Vec::new(),
            wait_sites: Vec::new(),
            nba_sites: Vec::new(),
            host_request_sites: Vec::new(),
            active_commits: Vec::new(),
            halt_domains: Vec::new(),
            time_slots: Vec::new(),
            sample_shadows: Vec::new(),
            initial_copies: Vec::new(),
            scheduler: None,
            derived_edges: Vec::new(),
            settle_partitions: None,
        }
    }
}

/// Source-independent event-domain topology after elaboration.
///
/// Addresses are already flattened. Source paths and frontend IDs used only
/// for diagnostics or lookup deliberately live outside this structure.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(bound(
    serialize = "A: Serialize + Eq + std::hash::Hash + Ord",
    deserialize = "A: Deserialize<'de> + Eq + std::hash::Hash + Ord"
))]
pub struct EventTopology<A> {
    /// Alias event address to the canonical event-domain address.
    pub aliases: HashMap<A, A>,
    /// Virtual event domain handles to the underlying physical signal whose
    /// storage they sense (e.g., `clk@negedge -> clk` when one signal is
    /// sensed at both edges or as both clock and reset). These handles have
    /// no independent state bytes and no combinational copy assignment; their
    /// `MemoryLayout` offset aliases their sensed signal directly.
    #[serde(default)]
    pub sensed_signals: HashMap<A, A>,
    /// Canonical event domains in evaluation order.
    pub ordered_events: Vec<A>,
    /// Canonical clocks whose value may be changed by another event domain.
    pub cascaded_events: BTreeSet<A>,
    /// Canonical asynchronous/synchronous reset to its canonical clock.
    pub reset_clocks: HashMap<A, A>,
    /// Canonical event to the state-derived event domains an occurrence of
    /// it can trigger after its domain commits, in
    /// [`Self::ordered_events`] order: domains whose clock is computed from
    /// state written by the event's domain, or by a domain it triggers in
    /// turn, such as a register bit or a divider. Clocks listed in
    /// [`Self::combinational_derived`] for the same event are excluded.
    /// Events that trigger nothing are absent.
    #[serde(default)]
    pub derived_events: BTreeMap<A, Vec<A>>,
    /// Canonical event to the clocks computed combinationally from its own
    /// signal, such as `clk & enable` or `~clk`, in
    /// [`Self::ordered_events`] order. Their edges coincide with a change of
    /// the event's signal: they are judged from the state before that edge
    /// and their domains evaluate together with the event's own. A change the
    /// commit then causes is a further edge in the cascade rounds.
    #[serde(default)]
    pub combinational_derived: BTreeMap<A, Vec<CombDerivedClock<A>>>,
    /// Canonical events whose [`Self::combinational_derived`] domains can
    /// run one after another, those first and the event's own last, with the
    /// result of evaluating them together: no domain reads or writes state
    /// an earlier one writes, and none has side effects.
    #[serde(default)]
    pub independent_derived: BTreeSet<A>,
    /// Canonical events whose signal combinational logic reads. Moving such
    /// a signal needs a settle before its domains evaluate.
    #[serde(default)]
    pub combinationally_read: BTreeSet<A>,
    /// Canonical events whose own domain reads no level of their signal: its
    /// flip-flops do not sample the signal as data. With
    /// [`Self::combinationally_read`] it says whether a run of the domain
    /// observes the signal's level. Absent means it may.
    #[serde(default)]
    pub level_unread_by_domain: BTreeSet<A>,
}

/// A clock computed combinationally from an event's signal.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(bound(deserialize = "A: Deserialize<'de>"))]
pub struct CombDerivedClock<A> {
    /// The canonical derived clock.
    pub clock: A,
    /// The clock's value as a function of the event's signal and of state
    /// variables, when its combinational cone is small enough. It lets an
    /// event-based tick judge the edge without settling the design.
    pub gate: Option<Vec<GateOp<A>>>,
    /// All storage in the transitive combinational cone, including its
    /// output. Unlike `gate`, this also covers procedural definitions and
    /// large expressions. Absent metadata cannot prove that a state update
    /// leaves the clock unchanged. These compiler hints are not needed to
    /// execute an image and do not change its serialized representation.
    #[serde(skip)]
    pub inputs: Option<Vec<A>>,
}

/// One step of a postfix program computing a derived clock from its source
/// event's signal and from state variables. Values are at most 64 bits wide.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum GateOp<A> {
    /// Push the level of the source event's signal, 0 or 1.
    Source,
    /// Push `width` bits of a state variable starting at bit `lsb`.
    Load {
        address: A,
        lsb: u32,
        width: u32,
    },
    Const(u64),
    /// Bitwise complement within `width` bits.
    Not {
        width: u32,
    },
    LogicNot,
    ReduceAnd {
        width: u32,
    },
    ReduceOr,
    ReduceXor,
    And,
    Or,
    Xor,
    Eq,
    Ne,
    LogicAnd,
    LogicOr,
    /// Keep `width` bits starting at bit `lsb`.
    Slice {
        lsb: u32,
        width: u32,
    },
    /// Pop the else value, the then value and the condition.
    Mux,
}

impl<A> GateOp<A> {
    pub fn map_addr<B>(self, f: impl FnOnce(A) -> B) -> GateOp<B> {
        match self {
            GateOp::Source => GateOp::Source,
            GateOp::Load {
                address,
                lsb,
                width,
            } => GateOp::Load {
                address: f(address),
                lsb,
                width,
            },
            GateOp::Const(value) => GateOp::Const(value),
            GateOp::Not { width } => GateOp::Not { width },
            GateOp::LogicNot => GateOp::LogicNot,
            GateOp::ReduceAnd { width } => GateOp::ReduceAnd { width },
            GateOp::ReduceOr => GateOp::ReduceOr,
            GateOp::ReduceXor => GateOp::ReduceXor,
            GateOp::And => GateOp::And,
            GateOp::Or => GateOp::Or,
            GateOp::Xor => GateOp::Xor,
            GateOp::Eq => GateOp::Eq,
            GateOp::Ne => GateOp::Ne,
            GateOp::LogicAnd => GateOp::LogicAnd,
            GateOp::LogicOr => GateOp::LogicOr,
            GateOp::Slice { lsb, width } => GateOp::Slice { lsb, width },
            GateOp::Mux => GateOp::Mux,
        }
    }
}

impl<A> Default for EventTopology<A> {
    fn default() -> Self {
        Self {
            aliases: HashMap::default(),
            sensed_signals: HashMap::default(),
            ordered_events: Vec::new(),
            cascaded_events: BTreeSet::new(),
            reset_clocks: HashMap::default(),
            derived_events: BTreeMap::new(),
            combinational_derived: BTreeMap::new(),
            independent_derived: BTreeSet::new(),
            combinationally_read: BTreeSet::new(),
            level_unread_by_domain: BTreeSet::new(),
        }
    }
}

impl<A: Copy + Eq + std::hash::Hash> EventTopology<A> {
    pub fn canonical(&self, address: A) -> A {
        self.aliases.get(&address).copied().unwrap_or(address)
    }

    /// The underlying physical signal whose storage `address` senses
    /// (following [`Self::sensed_signals`], or returning `address` itself).
    pub fn sensed_signal(&self, address: A) -> A {
        self.sensed_signals
            .get(&address)
            .copied()
            .unwrap_or(address)
    }

    /// Canonical event domains (other than `domain` itself) that sense the
    /// same underlying physical signal as `domain`, in [`Self::ordered_events`]
    /// order.
    pub fn same_signal_siblings(&self, domain: A) -> impl Iterator<Item = A> + '_ {
        let canonical = self.canonical(domain);
        let signal = self.sensed_signal(canonical);
        self.ordered_events
            .iter()
            .copied()
            .filter(move |&other| other != canonical && self.sensed_signal(other) == signal)
    }

    /// Number declared events in semantic order, then any additional kernel
    /// domains in address order. Every alias uses its canonical domain's ID.
    pub fn execution_order(&self, domains: impl IntoIterator<Item = A>) -> Vec<A>
    where
        A: Ord,
    {
        let mut result = self.ordered_events.clone();
        let mut seen: HashSet<_> = result.iter().copied().collect();
        let mut extra: Vec<_> = domains
            .into_iter()
            .map(|addr| self.canonical(addr))
            .filter(|addr| seen.insert(*addr))
            .collect();
        extra.sort_unstable();
        result.extend(extra);
        result
    }

    pub fn len(&self) -> usize {
        self.ordered_events.len()
    }

    pub fn is_empty(&self) -> bool {
        self.ordered_events.is_empty()
    }
}

/// Time unit and rounding precision of one source scope, in powers of ten seconds.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TimeScale {
    pub unit: TimePrecision,
    pub precision: TimePrecision,
}

/// One module port in declaration order for extended VCD (IEEE 1800-2023 21.7.4).
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct EvcdPort<A> {
    pub address: A,
    pub name: String,
    pub range: Option<(i128, i128)>,
    pub output: bool,
    /// Single driver's zero and one strengths if its contribution is known.
    pub strengths: Option<(u8, u8)>,
}

/// Backend-neutral semantic design data after hierarchy flattening.
///
/// This is intentionally not a frontend lookup table: every state object is
/// keyed by its flattened semantic address, and no source-language AST or path
/// type is retained.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(bound(
    serialize = "A: Serialize + Eq + std::hash::Hash + Ord",
    deserialize = "A: Deserialize<'de> + Eq + std::hash::Hash + Ord"
))]
pub struct ElaboratedDesign<A> {
    /// Physical duration of one global simulation tick.
    #[serde(default)]
    pub time_precision: TimePrecision,
    /// Local time units and precisions retained for reflected instance queries.
    pub instance_time_scales: HashMap<InstanceId, TimeScale>,
    pub state_objects: HashMap<A, VariableMetadata>,
    pub events: EventTopology<A>,
    pub initial_state: Vec<InitialStateValue<A>>,
    /// The root instance is the module a frontend generated to instantiate
    /// several top-level modules (IEEE 1800-2023 23.3.1). It stands for
    /// `$root`: no name, `%m` path, waveform or reflection scope includes it.
    #[serde(default)]
    pub hidden_root: bool,
    /// The directories the memory file loads of the generated code look
    /// relative names up in, by key.
    #[serde(default)]
    pub memory_file_bases: Vec<MemoryFileBase>,
    #[serde(default)]
    pub evcd_ports: HashMap<InstanceId, Vec<EvcdPort<A>>>,
    /// Bit offsets of string handles within otherwise integral state objects.
    /// Entries are present only for objects with such fields.
    #[serde(default)]
    pub embedded_strings: HashMap<A, Vec<usize>>,
}

impl<A> Default for ElaboratedDesign<A> {
    fn default() -> Self {
        Self {
            time_precision: TimePrecision::default(),
            instance_time_scales: HashMap::default(),
            state_objects: HashMap::default(),
            events: EventTopology::default(),
            initial_state: Vec::new(),
            hidden_root: false,
            memory_file_bases: Vec::new(),
            evcd_ports: HashMap::default(),
            embedded_strings: HashMap::default(),
        }
    }
}

impl<A: Copy + Eq + std::hash::Hash> ElaboratedDesign<A> {
    /// Effective kinds of canonical event domains. Infer only unambiguous
    /// one-bit alias edges by polarity; declaration metadata and signal types stay intact.
    /// Opposite edges on one net require separate dispatch domains and retain
    /// their existing canonical kind here.
    pub fn event_kinds(&self) -> HashMap<A, DomainKind> {
        let mut inferred: HashMap<A, Option<DomainKind>> = HashMap::default();
        for (address, metadata) in &self.state_objects {
            if metadata.width != 1
                || !matches!(
                    metadata.kind,
                    DomainKind::ClockPosedge
                        | DomainKind::ClockNegedge
                        | DomainKind::ResetAsyncHigh
                        | DomainKind::ResetAsyncLow
                )
            {
                continue;
            }
            let canonical = self.events.canonical(*address);
            let kind = inferred.entry(canonical).or_insert(Some(metadata.kind));
            if let Some(previous) = *kind {
                if edges::polarity(previous) != edges::polarity(metadata.kind) {
                    *kind = None;
                } else if previous != metadata.kind {
                    // A clock and asynchronous reset can share one edge. Use
                    // the clock spelling for the mixed role, independent of
                    // state-object iteration order.
                    *kind = Some(if edges::polarity(previous) == Some(true) {
                        DomainKind::ClockPosedge
                    } else {
                        DomainKind::ClockNegedge
                    });
                }
            }
        }
        self.events
            .ordered_events
            .iter()
            .filter_map(|address| {
                let metadata = self.state_objects.get(address)?;
                let kind = if metadata.kind == DomainKind::Other && metadata.width == 1 {
                    inferred
                        .get(address)
                        .copied()
                        .flatten()
                        .unwrap_or(metadata.kind)
                } else {
                    metadata.kind
                };
                Some((*address, kind))
            })
            .collect()
    }
}

/// Layout of an element-wise conditional (IEEE 1800-2023 11.4.11).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ConditionalLayout {
    /// Width of the entire result in bits.
    pub width: usize,
    /// Width of the outer array element, or the entire non-array value.
    pub element_width: usize,
    pub element: ConditionalElement,
}

impl ConditionalLayout {
    /// Merge the (value, mask) planes of an ambiguous conditional (11.4.11).
    /// Keep an element only when its values are logically equal. Unknown
    /// bits prevent equality even when the two masks are identical.
    /// Return None for an invalid element width or floating-point range.
    pub fn merge_elements(
        &self,
        (left, left_mask): (BigUint, BigUint),
        (right, right_mask): (BigUint, BigUint),
    ) -> Option<(BigUint, BigUint)> {
        if self.width == 0
            || self.element_width == 0
            || !self.width.is_multiple_of(self.element_width)
        {
            return None;
        }
        if let ConditionalElement::Real(precision) = self.element
            && !self.element_width.is_multiple_of(precision.width())
        {
            return None;
        }
        if let ConditionalElement::Record(record) = &self.element
            && record.floats.iter().any(|(offset, precision)| {
                offset
                    .checked_add(precision.width())
                    .is_none_or(|end| end > self.element_width)
            })
        {
            return None;
        }
        let mut different = left_mask | right_mask;
        if let ConditionalElement::Real(precision) = self.element {
            // A subarray may contain several reals. Numeric equality handles
            // signed zeros and NaN, including NaNs with identical bit patterns.
            let mut a = left.iter_u64_digits();
            let mut b = right.iter_u64_digits();
            for base in (0..self.width).step_by(64) {
                let a = a.next().unwrap_or_default();
                let b = b.next().unwrap_or_default();
                for shift in (0..64).step_by(precision.width()) {
                    if eval_float_binary(FloatBinaryOp::Eq, precision, a >> shift, b >> shift) == 0
                    {
                        different.set_bit((base + shift) as u64, true);
                    }
                }
            }
        } else {
            let mut bits = &left ^ &right;
            if let ConditionalElement::Record(record) = &self.element {
                // Replace each real field's bitwise difference with the
                // numerical comparison, including unaligned fields.
                for base in (0..self.width).step_by(self.element_width) {
                    for &(offset, precision) in &record.floats {
                        let start = base + offset;
                        let value = |payload: &BigUint| {
                            // Read at most two digits without shifting a copy
                            // of the entire structure for each member.
                            let mut words = payload.iter_u64_digits();
                            let low = words.nth(start / 64).unwrap_or_default();
                            let shift = start % 64;
                            if shift == 0 {
                                low
                            } else {
                                (low >> shift) | (words.next().unwrap_or_default() << (64 - shift))
                            }
                        };
                        let equal = eval_float_binary(
                            FloatBinaryOp::Eq,
                            precision,
                            value(&left),
                            value(&right),
                        );
                        for bit in start..start + precision.width() {
                            bits.set_bit(bit as u64, false);
                        }
                        bits.set_bit(start as u64, equal == 0);
                    }
                }
            }
            different |= bits;
        }
        let mut value_bits = left;
        let mut mask_bits = BigUint::default();
        for lsb in (0..self.width).step_by(self.element_width) {
            let bits = lsb as u64..(lsb + self.element_width) as u64;
            if bits.clone().any(|bit| different.bit(bit)) {
                for bit in bits {
                    let (value, mask) = match &self.element {
                        ConditionalElement::Record(record) => {
                            let index = bit - lsb as u64;
                            (
                                record.default_value.bit(index),
                                record.default_mask.bit(index),
                            )
                        }
                        ConditionalElement::Logic => (true, true),
                        _ => (false, false),
                    };
                    value_bits.set_bit(bit, value);
                    if mask {
                        mask_bits.set_bit(bit, true);
                    }
                }
            }
        }
        if value_bits.bits() > self.width as u64 {
            value_bits &= (BigUint::from(1u8) << self.width) - 1u8;
        }
        Some((value_bits, mask_bits))
    }
}

/// Leaf type used to compare and default complete elements of an
/// unpacked conditional expression (IEEE 1800-2023 11.4.11).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum ConditionalElement {
    /// Two-state integral values and opaque handles default to zero.
    Bits,
    /// Four-state integral values default to all X.
    Logic,
    /// Compare the floating-point values numerically and default to 0.0.
    Real(FloatPrecision),
    /// Compare a flat unpacked structure by member and default it as a whole.
    Record(std::sync::Arc<ConditionalRecord>),
}

/// Representation of one element, including any fixed subarrays.
/// The two default planes include explicit member initializers (Table 7-1).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ConditionalRecord {
    pub default_value: BigUint,
    pub default_mask: BigUint,
    /// A selected arm can contain unknown bits even if its default is known.
    pub four_state: bool,
    /// Floating-point members in ascending bit order, measured from the LSB.
    pub floats: Vec<(usize, FloatPrecision)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum FloatPrecision {
    F32,
    F64,
}
impl FloatPrecision {
    pub fn width(self) -> usize {
        match self {
            Self::F32 => 32,
            Self::F64 => 64,
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum FloatBinaryOp {
    Add,
    Sub,
    Mul,
    Div,
    Rem,
    Pow,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    Atan2,
    Hypot,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum FloatUnaryOp {
    Neg,
    ToBool,
    FromSigned { width: usize },
    FromUnsigned { width: usize },
    ToSigned { width: usize, round: bool },
    ToUnsigned { width: usize, round: bool },
    Convert { to: FloatPrecision },
    Ln,
    Log10,
    Exp,
    Sqrt,
    Floor,
    Ceil,
    Sin,
    Cos,
    Tan,
    Asin,
    Acos,
    Atan,
    Sinh,
    Cosh,
    Tanh,
    Asinh,
    Acosh,
    Atanh,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum BinaryOp {
    Add,
    Sub,
    Mul,
    DivU,
    DivS,
    RemU,
    RemS,
    And,
    Or,
    Xor,
    Shl, // Logical Shift Left (<<)
    Shr, // Logical Shift Right (>>)
    Sar, // Arithmetic Shift Right (>>>)
    Eq,
    Ne,
    EqCase,
    NeCase,
    LtU,
    LtS, // Less Than (Unsigned / Signed)
    LeU,
    LeS, // Less Equal
    GtU,
    GtS, // Greater Than
    GeU,
    GeS, // Greater Equal
    LogicAnd,
    LogicOr,
    EqWildcard,
    NeWildcard,
    Float {
        op: FloatBinaryOp,
        precision: FloatPrecision,
    },
}

impl BinaryOp {
    /// Whether the operation is commutative (a op b == b op a).
    pub fn is_commutative(&self) -> bool {
        matches!(
            self,
            BinaryOp::Add
                | BinaryOp::Mul
                | BinaryOp::And
                | BinaryOp::Or
                | BinaryOp::Xor
                | BinaryOp::Eq
                | BinaryOp::Ne
                | BinaryOp::EqCase
                | BinaryOp::NeCase
                | BinaryOp::LogicAnd
                | BinaryOp::LogicOr
        )
    }
}

impl fmt::Display for BinaryOp {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let op_str = match self {
            BinaryOp::Float { op, precision } => return write!(f, "Float{precision:?}{op:?}"),
            BinaryOp::Add => "Add",
            BinaryOp::Sub => "Sub",
            BinaryOp::Mul => "Mul",
            BinaryOp::DivU => "DivU",
            BinaryOp::DivS => "DivS",
            BinaryOp::RemU => "RemU",
            BinaryOp::RemS => "RemS",
            BinaryOp::And => "And",
            BinaryOp::Or => "Or",
            BinaryOp::Xor => "Xor",
            BinaryOp::Shl => "Shl",
            BinaryOp::Shr => "Shr",
            BinaryOp::Sar => "Sar",
            BinaryOp::Eq => "Eq",
            BinaryOp::Ne => "Ne",
            BinaryOp::EqCase => "EqCase",
            BinaryOp::NeCase => "NeCase",
            BinaryOp::LtU => "LtU",
            BinaryOp::LtS => "LtS",
            BinaryOp::LeU => "LeU",
            BinaryOp::LeS => "LeS",
            BinaryOp::GtU => "GtU",
            BinaryOp::GtS => "GtS",
            BinaryOp::GeU => "GeU",
            BinaryOp::GeS => "GeS",
            BinaryOp::LogicAnd => "LogicAnd",
            BinaryOp::LogicOr => "LogicOr",
            BinaryOp::EqWildcard => "EqWildcard",
            BinaryOp::NeWildcard => "NeWildcard",
        };
        write!(f, "{}", op_str)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum UnaryOp {
    Ident,
    /// Convert a four-state value to two-state form. Unknown bits become zero:
    /// `(value, mask) -> (value & !mask, 0)`.
    ToTwoState,
    /// The planes of a four-state value as a two-state value of twice its
    /// width: `(value, mask) -> mask << width | value`. A two-state operand
    /// has a zero mask plane. The bits move unchanged, in whole 64-bit
    /// words: the operand width is a nonzero multiple of 64.
    ToPlanes,
    /// The four-state value whose planes `ToPlanes` gives: the low half of
    /// the operand is the value plane and the high half the mask plane.
    FromPlanes,
    Minus,
    BitNot,
    LogicNot,
    And,
    Or,
    Xor,
    PopCount,
    CountLeadingZeros,
    CountTrailingZeros,
    Float {
        op: FloatUnaryOp,
        precision: FloatPrecision,
    },
}

impl UnaryOp {
    /// Return the canonical result width for an operand of `operand_width` bits.
    ///
    /// Bit-count operations return a value in `0..=operand_width`, which needs
    /// `ceil(log2(operand_width + 1))` bits.  Computing that as the bit length
    /// of `operand_width` avoids overflowing when the operand width is
    /// `usize::MAX`.
    pub fn result_width(self, operand_width: usize) -> usize {
        match self {
            UnaryOp::Float { op, precision } => match op {
                FloatUnaryOp::ToBool => 1,
                FloatUnaryOp::ToSigned { width, .. } | FloatUnaryOp::ToUnsigned { width, .. } => {
                    width
                }
                FloatUnaryOp::Convert { to } => to.width(),
                _ => precision.width(),
            },
            UnaryOp::LogicNot | UnaryOp::And | UnaryOp::Or | UnaryOp::Xor => 1,
            UnaryOp::Ident | UnaryOp::ToTwoState | UnaryOp::Minus | UnaryOp::BitNot => {
                operand_width
            }
            UnaryOp::ToPlanes => operand_width * 2,
            UnaryOp::FromPlanes => operand_width / 2,
            UnaryOp::PopCount | UnaryOp::CountLeadingZeros | UnaryOp::CountTrailingZeros => {
                usize::BITS as usize - operand_width.leading_zeros() as usize
            }
        }
    }
}

impl fmt::Display for UnaryOp {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let op_str = match self {
            UnaryOp::Float { op, precision } => return write!(f, "Float{precision:?}{op:?}"),
            UnaryOp::Ident => "Ident",
            UnaryOp::ToTwoState => "ToTwoState",
            UnaryOp::ToPlanes => "ToPlanes",
            UnaryOp::FromPlanes => "FromPlanes",
            UnaryOp::Minus => "Minus",
            UnaryOp::BitNot => "BitNot",
            UnaryOp::LogicNot => "LogicNot",
            UnaryOp::And => "And",
            UnaryOp::Or => "Or",
            UnaryOp::Xor => "Xor",
            UnaryOp::PopCount => "PopCount",
            UnaryOp::CountLeadingZeros => "CountLeadingZeros",
            UnaryOp::CountTrailingZeros => "CountTrailingZeros",
        };
        write!(f, "{}", op_str)
    }
}

#[derive(Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Clone, Copy, Serialize, Deserialize)]
pub struct BitAccess {
    pub lsb: usize,
    pub msb: usize,
}
impl BitAccess {
    pub fn new(lsb: usize, msb: usize) -> Self {
        debug_assert!(lsb <= msb, "lsb must be less than or equal to msb");
        Self { lsb, msb }
    }
    pub fn overlaps(&self, other: &Self) -> bool {
        !(self.msb < other.lsb || other.msb < self.lsb)
    }

    /// Calculates the atomic bit ranges for a given access range and a set of boundaries.
    pub fn calculate_atoms(&self, bounds: &BTreeSet<usize>) -> Vec<Self> {
        use std::ops::Bound::*;
        let mut atoms = Vec::new();
        let mut current_lsb = self.lsb;

        // Iterate through the boundaries that are within the access range
        // Excluded(lsb) to Included(msb) handles lsb == msb case naturally (returns empty iterator)
        for &bound in bounds.range((Excluded(self.lsb), Included(self.msb))) {
            atoms.push(Self::new(current_lsb, bound - 1));
            current_lsb = bound;
        }

        // Add the last atom
        if current_lsb <= self.msb {
            atoms.push(Self::new(current_lsb, self.msb));
        }

        atoms
    }
}
#[derive(Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Clone, Copy, Serialize, Deserialize)]
pub struct VarAtomBase<A> {
    pub id: A,
    pub access: BitAccess,
}
impl<A> VarAtomBase<A> {
    pub fn new(id: A, lsb: usize, msb: usize) -> Self {
        Self {
            id,
            access: BitAccess { lsb, msb },
        }
    }
}
impl fmt::Display for BitAccess {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.lsb == self.msb {
            write!(f, "[{}]", self.lsb)
        } else {
            write!(f, "[{}:{}]", self.msb, self.lsb)
        }
    }
}

impl<A> fmt::Display for VarAtomBase<A>
where
    A: fmt::Display + std::hash::Hash + Eq,
{
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}{}", self.id, self.access)
    }
}

#[derive(Debug, Clone, Copy, Hash, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct ModuleId(pub usize);

impl fmt::Display for ModuleId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "mod{}", self.0)
    }
}

#[derive(Debug, Clone, Copy, Hash, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct InstanceId(pub usize);

impl fmt::Display for InstanceId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "inst{}", self.0)
    }
}

/// Dense source-independent identity of one flattened state object.
///
/// Frontends assign this identity during design projection. Source variable
/// IDs must not cross into SIR optimization, layout, or backend code.
#[derive(
    Debug, Clone, Copy, Default, Hash, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize,
)]
pub struct StateObjectId(pub u32);

impl StateObjectId {
    pub const fn from_raw(value: u32) -> Self {
        Self(value)
    }
}

impl fmt::Display for StateObjectId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "state{}", self.0)
    }
}

#[derive(Debug, Clone, Copy, Hash, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct AbsoluteAddrBase<V> {
    pub instance_id: InstanceId,
    pub var_id: V,
}

impl<V: fmt::Display> fmt::Display for AbsoluteAddrBase<V> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "AbsoluteAddr({}, {})", self.instance_id, self.var_id)
    }
}

pub const STABLE_REGION: u32 = 0;
pub const WORKING_REGION: u32 = 1;
pub const SPARSE_WORKING_REGION: u32 = 2;
/// The slots of the frame of the running function unit (see
/// `celox_sir::FrameLayout`). They are not simulation state: each activation
/// has its own, on the stack.
pub const FRAME_REGION: u32 = 3;

#[derive(Debug, Clone, Copy, Hash, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct RegionedVarAddrBase<V> {
    pub region: u32,
    pub var_id: V,
}

impl<V: fmt::Display> fmt::Display for RegionedVarAddrBase<V> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "RegionedVarAddr(region={}, {})",
            self.region, self.var_id
        )
    }
}

#[derive(Debug, Clone, Copy, Hash, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct RegionedAbsoluteAddrBase<V> {
    pub region: u32,
    pub instance_id: InstanceId,
    pub var_id: V,
}

pub type StateAddr = AbsoluteAddrBase<StateObjectId>;
pub type RegionedStateAddr = RegionedAbsoluteAddrBase<StateObjectId>;

impl<V: Copy> RegionedAbsoluteAddrBase<V> {
    pub fn from_absolute_addr(region: u32, addr: AbsoluteAddrBase<V>) -> Self {
        Self {
            region,
            instance_id: addr.instance_id,
            var_id: addr.var_id,
        }
    }

    pub fn absolute_addr(&self) -> AbsoluteAddrBase<V> {
        AbsoluteAddrBase {
            instance_id: self.instance_id,
            var_id: self.var_id,
        }
    }
}

impl<V: fmt::Display> fmt::Display for RegionedAbsoluteAddrBase<V> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "RegionedAbsoluteAddr(region={}, {}, {})",
            self.region, self.instance_id, self.var_id
        )
    }
}

#[cfg(test)]
mod tests;
