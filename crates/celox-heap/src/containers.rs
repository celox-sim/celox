//! Value containers. Published entries are immutable; updates allocate a new
//! handle so ordinary state stores detect changes and array assignment copies
//! values. Persistent trees share unchanged nodes between versions, so retaining
//! intermediate updates until a heap safepoint does not retain a full copy per
//! update. Class handles inside elements retain reference semantics.
//!
//! A store into a container nothing else shares changes it in place: the
//! result takes the container under a new handle, and the handle it was
//! made from keeps its contents as a record of the element the store
//! replaced, which reading it rebuilds. A store of an element of a large
//! array then copies no path of its tree.

mod conversion;

use imbl::Vector;
use std::borrow::Cow;
use std::sync::Arc;

mod assoc;
pub(crate) use assoc::{AssocMap, LastSet, LookupSlot, UnfinishedSet};

use crate::{Fault, Handle, Heap, Root};

/// Whether heap call `code` is a container operation: it reads containers
/// and makes new ones, and changes no container a handle already names, so
/// a change of a container reaches the design only through the handle it
/// stores (the module documentation). `SET_MASK` completes the container
/// the `SET` before it made.
pub fn is_container_value_op(code: u64) -> bool {
    let op = code & 0xff;
    // Reordering a dynamic array can also update live reference cells.
    if reorders_dynamic_array(op, Layout(code >> 8)) {
        return false;
    }
    matches!(
        op,
        NEW..=RSORT
            | PATTERN
            | HANDLE_PATTERN
            | CONCAT
            | CONVERT_ELEMENTS
            | SLICE
            | INDEXED_SLICE
            | REVERSED_SLICE
            | SET_KNOWN
            | WITH_DEFAULT
            | SHUFFLE
            | BOUND
            | MERGE
            | SIZED
            | BIT_SIZE
            | FILLED
            | REF_VALUE
            | SWAP_NEXT
            | FILL_NULL
    )
}

fn reorders_dynamic_array(op: u64, layout: Layout) -> bool {
    layout.kind() == 0 && matches!(op, REVERSE | SORT | RSORT | SHUFFLE | SWAP_NEXT)
}

pub const NEW: u64 = 80;
pub const LEN: u64 = 81;
pub const GET: u64 = 82;
pub const GET_MASK: u64 = 83;
pub const SET: u64 = 84;
/// Complete a newly created, unpublished SET/INSERT result with its X/Z mask.
pub const SET_MASK: u64 = 85;
pub const INSERT: u64 = 86;
pub const DELETE: u64 = 87;
pub const CLEAR: u64 = 88;
pub const EXISTS: u64 = 89;
pub const FIRST: u64 = 90;
pub const LAST: u64 = 91;
pub const NEXT: u64 = 92;
pub const PREV: u64 = 93;
pub const ITER_VALID: u64 = 94;
/// `equal(a, b, c)`: the logical equality of containers `a` and `b`, 1 if
/// they are equal, 0 if they differ and 3 if X or Z bits leave it unknown
/// (IEEE 1800-2023 11.4.5). Elements that are records compare by their
/// handles unless `c` identifies [`four_state_records`] or a list of
/// [`ComparisonField`]s for numeric or four-state comparisons.
pub const EQUAL: u64 = 95;
/// `case_equal(a, b, c)` compares X and Z bits as values (11.4.5).
/// The same field list as [`EQUAL`] enables numeric comparison of reals.
pub const CASE_EQUAL: u64 = 96;
/// Reverse sequence a, preserving element values and X/Z masks.
pub const REVERSE: u64 = 97;
/// Sort sequence a ascending; b selects signed integral comparison.
pub const SORT: u64 = 98;
/// Sort sequence a descending; b selects signed integral comparison.
pub const RSORT: u64 = 99;

/// `pattern(a)`: a buffer with container `a` printed as an assignment pattern
/// (IEEE 1800-2023 21.2.1.6): `'{e0, e1}` for a sequence, `'{k0:e0}` for an
/// associative array. The parameter is the container's [`parameter`], with
/// [`SIGNED_ELEMENTS`] for signed integral elements.
pub const PATTERN: u64 = 100;
/// A [`PATTERN`] parameter bit: integral elements print as signed values.
pub const SIGNED_ELEMENTS: u64 = 1 << 47;
/// A parameter bit of a string-keyed associative array whose keys are
/// integral indices wider than 64 bits or wildcard indices: each key is the [`crate::ops::KEY`]
/// of the index in big-endian bytes, extended to whole bytes, with the top
/// bit flipped when the index type is signed, so the keys order numerically
/// (IEEE 1800-2023 7.8.4). [`PATTERN`] prints them in decimal.
pub const WIDE_KEY: u64 = 1 << 51;
/// Elements store floating-point encodings, compared at their declared precision.
pub const REAL_ELEMENTS: u64 = 1 << 52;
/// `handle_pattern(a)`: a buffer with class handle `a` as [`PATTERN`] prints
/// an element: `null`, or `@` and the handle.
pub const HANDLE_PATTERN: u64 = 101;
/// `concat(a, b)`: a new sequence with the elements of sequence `a` and then
/// those of sequence `b`, kept to the capacity of the layout (IEEE 1800-2023
/// 10.10). Either may be empty (0).
pub const CONCAT: u64 = 102;

/// Assign each element of the first argument to the destination layout.
/// The low bit of the second argument denotes signed source elements.
/// Its remaining bits and the third argument are [`crate::streams::wide_destination`]
/// for the source and destination respectively, or zero for a word element.
pub const CONVERT_ELEMENTS: u64 = 167;
/// `slice(a, b, c)`: a new queue with the inclusive, signed bounds b..c,
/// clipped to the source queue (IEEE 1800-2023 7.10.1).
pub const SLICE: u64 = 103;
/// An empty container with default payload b and X/Z mask c: an
/// associative array's default element, or, of a sequence, the element
/// [`NEW`] fills past the ones it copies from it.
pub const WITH_DEFAULT: u64 = 104;
/// Shuffle sequence a with seed b, moving complete payload/mask pairs.
pub const SHUFFLE: u64 = 105;
/// `bound(a, b)`: container `a` with each container at nesting depth `b`
/// (1: its elements) assigned to the layout of the parameter, a queue kept to
/// its capacity (IEEE 1800-2023 7.10.5), as converting a container to one
/// whose elements are bounded queues assigns each element.
pub const BOUND: u64 = 106;
/// `merge(a, b, c)`: the result of a conditional operator whose condition is
/// ambiguous, of containers `a` and `b` (IEEE 1800-2023 11.4.11): `a` if the
/// two are logically equal (11.4.5); for sequences of as many elements, their
/// elements combined, an element that is not equal in both taking the
/// default of the layout (Table 7-1); otherwise an empty container.
/// The optional record descriptor `c` has the same meaning as for [`EQUAL`].
pub const MERGE: u64 = 107;
/// `filled(a, b)`: container `a`, which holds a fixed-size unpacked array of
/// `b` elements (IEEE 1800-2023 7.4), or, when `a` is null, a new one of
/// `b` default elements of the layout (Table 7-1).
pub const FILLED: u64 = 108;
/// `fill_null(a, b)`: container `a` with each null element replaced by `b`,
/// the default of its fixed-size unpacked array elements (see [`FILLED`]).
pub const FILL_NULL: u64 = 109;
/// `sized(a, b)`: container `a`, which a fixed-size unpacked array of `b`
/// elements is assigned: a run-time error ([`Fault::ArraySize`]) unless `a`
/// has `b` elements (IEEE 1800-2023 7.6). An empty container may be null.
pub const SIZED: u64 = 140;
/// Bit-stream size of container a. Descend b levels, then count c bits per
/// element, or the current bits in each string for [`STRING_BITS`].
pub const BIT_SIZE: u64 = 177;
/// Capture the element at index b in a live reference cell, returning its handle.
pub const REF_CELL: u64 = 180;
/// Attach reference cell c to index b of container a.
pub const REF_ATTACH: u64 = 181;
/// The position of cell b in sequence a, or all ones for a detached reference.
pub const REF_INDEX: u64 = 182;
/// Copy the updated element at b to its live cell, if any.
pub const REF_REFRESH: u64 = 183;
/// Project a sequence with reference bookkeeping onto its ordinary value.
pub const REF_VALUE: u64 = 184;
/// Exchange the elements at index b and b + 1, carrying references in queues.
pub const SWAP_NEXT: u64 = 185;
/// Write through cell b if its element is still in associative array a.
pub const REF_COMMIT: u64 = 188;
/// Copy sequence `b[31:0]` to existing elements of `a` starting at signed
/// position `c`. The original slice in `b[63:32]` supplies its required size.
/// The parameter is the offset from the base down to the first position
/// for a descending indexed slice. Refresh live references as on SET.
pub const WRITE_SLICE: u64 = 189;
/// A sequence slice starting at base b with signed span c, positive for
/// `+:` or negative for `-:`. In either case return elements in order.
pub const INDEXED_SLICE: u64 = 190;
/// A dynamic array range written in decreasing order, e.g. `a[3:1]`.
/// Unlike `a[3 -: 3]`, its first result element is `a[3]`.
pub const REVERSED_SLICE: u64 = 191;
/// Store a known (zero X/Z mask) element and immediately publish the resulting
/// container in a single call (equivalent to [`SET`] followed by
/// [`SET_MASK`] with mask 0).
pub const SET_KNOWN: u64 = 192;
/// In a WRITE_SLICE parameter, the low 32 bits are the distance from
/// the base down to the lowest index. This bit reverses the value order.
pub const REVERSE_SLICE_ORDER: u64 = 1 << 32;
pub(crate) const MAX_SEQUENCE_LENGTH: u64 = 1 << 24;
pub const STRING_BITS: u64 = u64::MAX;

/// The [`EQUAL`] argument of containers whose elements, or those of their
/// inner containers `depth` levels down, are records of one 4-state field
/// of `width` bits (wider than a container word), which compare by its
/// value and X and Z bits rather than by their handles.
pub const fn four_state_records(width: u32, depth: u32) -> u64 {
    width as u64 | (depth as u64) << 32
}

/// The value representation used to compare a field of a stored record.
#[derive(Clone, Copy)]
pub enum ComparisonKind {
    Bits,
    Logic,
    Real,
    Shortreal,
}

/// The byte offset includes alignment. Arrays of reals occupy a single
/// field, with each element compared at the declared precision.
#[derive(Clone, Copy)]
pub struct ComparisonField {
    pub offset: u32,
    pub width: u32,
    pub kind: ComparisonKind,
}

impl ComparisonField {
    const FIELD_LIST: u32 = 1 << 31;
    // One tag followed by the hexadecimal byte offset and bit width.
    const ENCODED_LEN: usize = 1 + 8 + 8;

    /// The low word is a frozen string handle. The high word distinguishes
    /// the field list from a single wide logic value and gives its depth.
    pub const fn header(depth: u32) -> u32 {
        Self::FIELD_LIST | depth
    }

    /// Encode fixed-size fields without NUL bytes for the string literal
    /// pool. Both lowerings can use an ordinary string handle.
    pub fn encode(fields: impl Iterator<Item = Self>) -> String {
        use std::fmt::Write;
        let mut data = String::new();
        for field in fields {
            let tag = match field.kind {
                ComparisonKind::Bits => 'b',
                ComparisonKind::Logic => 'l',
                ComparisonKind::Real => 'd',
                ComparisonKind::Shortreal => 'f',
            };
            write!(data, "{tag}{:08x}{:08x}", field.offset, field.width).unwrap();
        }
        data
    }

    fn decode(data: &[u8]) -> Option<Vec<Self>> {
        let word = |bytes: &[u8]| u32::from_str_radix(std::str::from_utf8(bytes).ok()?, 16).ok();
        let (fields, rest) = data.as_chunks::<{ Self::ENCODED_LEN }>();
        if fields.is_empty() || !rest.is_empty() {
            return None;
        }
        fields
            .iter()
            .map(|chunk| {
                let offset = word(&chunk[1..9])?;
                let width = word(&chunk[9..])?;
                let kind = match chunk[0] {
                    b'b' => ComparisonKind::Bits,
                    b'l' => ComparisonKind::Logic,
                    b'd' if width.is_multiple_of(64) => ComparisonKind::Real,
                    b'f' if width.is_multiple_of(32) => ComparisonKind::Shortreal,
                    _ => return None,
                };
                Some(Self {
                    offset,
                    width,
                    kind,
                })
            })
            .collect()
    }
}

#[derive(Clone, Copy)]
struct Records<'a> {
    fields: &'a [ComparisonField],
    depth: u32,
}

impl Records<'_> {
    fn inner(self) -> Self {
        Self {
            depth: self.depth - 1,
            ..self
        }
    }
}

/// The operation parameter encodes the element width (bits 0..6), whether
/// it is two-state (7), its handle kind (8..9: none/string/object), container
/// kind (10..11: dynamic/queue/associative), queue capacity (12..43, 0 means
/// unbounded), associative key ordering (44 signed, 45 string), and whether
/// associative keys are object handles that the collector traces (46). An
/// array with [`WIDE_KEY`] also has string keys.
#[allow(clippy::too_many_arguments)]
pub const fn parameter(
    width: u32,
    two_state: bool,
    handle: u64,
    kind: u64,
    capacity: u32,
    signed_key: bool,
    string_key: bool,
    object_key: bool,
) -> u64 {
    width as u64
        | (two_state as u64) << 7
        | handle << 8
        | kind << 10
        | (capacity as u64) << 12
        | (signed_key as u64) << 44
        | (string_key as u64) << 45
        | (object_key as u64) << 46
}

/// Flag for a two-state value in [`parameter`].
pub const TWO_STATE: u64 = 1 << 7;

/// Whether an encoded container parameter describes an associative array.
pub fn associative(parameter: u64) -> bool {
    Layout(parameter).kind() == 2
}

#[derive(Clone, Copy)]
pub(crate) struct Layout(pub(crate) u64);
impl Layout {
    #[inline]
    pub(crate) fn width(self) -> u32 {
        (self.0 & 127) as u32
    }
    #[inline]
    pub(crate) fn two_state(self) -> bool {
        self.0 & TWO_STATE != 0
    }
    /// Whether the elements are string handles.
    #[inline]
    pub(crate) fn string_elements(self) -> bool {
        (self.0 >> 8) & 3 == 1
    }
    /// Whether the elements are object handles, also of containers.
    #[inline]
    fn object_elements(self) -> bool {
        (self.0 >> 8) & 3 == 2
    }
    /// Whether the elements are handles of strings or objects.
    #[inline]
    fn handle_elements(self) -> bool {
        (self.0 >> 8) & 3 != 0
    }
    fn real_value(self, bits: u64) -> f64 {
        if self.width() == 32 {
            f64::from(f32::from_bits(bits as u32))
        } else {
            f64::from_bits(bits)
        }
    }
    #[inline]
    fn bits(self) -> u64 {
        u64::MAX >> (64 - (self.0 & 127))
    }
    fn convert_element(self, src: Self, signed: bool, element: Element) -> Element {
        use celox_design::{FloatPrecision as P, FloatUnaryOp as Op, eval_float_unary};

        let precision = |layout: Self| if layout.width() == 32 { P::F32 } else { P::F64 };
        if src.0 & REAL_ELEMENTS != 0 {
            let op = if self.0 & REAL_ELEMENTS != 0 {
                Op::Convert {
                    to: precision(self),
                }
            } else {
                Op::ToUnsigned {
                    width: self.width() as usize,
                    round: true,
                }
            };
            return Element {
                value: eval_float_unary(op, precision(src), element.value),
                mask: 0,
            };
        }
        if self.0 & REAL_ELEMENTS != 0 {
            let width = src.width() as usize;
            let op = if signed {
                Op::FromSigned { width }
            } else {
                Op::FromUnsigned { width }
            };
            let bits = element.value & !element.mask;
            return Element {
                value: eval_float_unary(op, precision(self), bits),
                mask: 0,
            };
        }
        // Sign extension replicates the sign bit in both planes (including Z).
        let extend = |v: u64| {
            let shift = 64 - src.width();
            let v = if signed {
                (((v << shift) as i64) >> shift) as u64
            } else {
                v & src.bits()
            };
            v & self.bits()
        };
        let value = extend(element.value);
        let mask = extend(element.mask);
        if self.two_state() {
            Element {
                value: value & !mask,
                mask: 0,
            }
        } else {
            Element { value, mask }
        }
    }

    // Object fields store complemented planes so zero-filled memory represents X.
    fn cell_planes(self, mut element: Element) -> Element {
        if !self.two_state() {
            element.value ^= self.bits();
            element.mask ^= self.bits();
        }
        element
    }
    #[inline]
    pub(crate) fn default(self) -> Element {
        Element {
            value: if self.0 & 128 == 0 { self.bits() } else { 0 },
            mask: if self.0 & 128 == 0 { self.bits() } else { 0 },
        }
    }
    #[inline]
    fn kind(self) -> u64 {
        (self.0 >> 10) & 3
    }
    #[inline]
    pub(crate) fn capacity(self) -> usize {
        let n = ((self.0 >> 12) & 0xffff_ffff) as usize;
        if n == 0 { usize::MAX } else { n }
    }
    #[inline]
    fn key(self, heap: &Heap, value: u64) -> Key {
        if self.0 & (1 << 45) != 0 {
            Key::String(Arc::from(heap.string(value as Handle)))
        } else {
            Key::Integer(value ^ if self.0 & (1 << 44) != 0 { 1 << 63 } else { 0 })
        }
    }
}

/// The text of [`HANDLE_PATTERN`].
pub(crate) fn handle_pattern(handle: u64) -> Vec<u8> {
    if handle == 0 {
        b"null".to_vec()
    } else {
        format!("@{handle}").into_bytes()
    }
}

/// `text` in double quotes, as `%p` prints a string.
fn quoted(out: &mut Vec<u8>, text: &[u8]) {
    out.push(b'"');
    out.extend_from_slice(text);
    out.push(b'"');
}

/// The [`crate::ops::KEY`] string of `bytes`.
pub(crate) fn key_string(bytes: &[u8]) -> Vec<u8> {
    let bits = bytes.len() * 8;
    let groups = bits.div_ceil(7);
    let bit = |i: usize| bytes[i / 8] >> (7 - i % 8) & 1;
    (0..groups)
        .map(|group| {
            (0..7).fold(0x80, |byte, k| {
                // The groups pad the bytes with zeros on the left.
                let position = (group * 7 + k).checked_sub(groups * 7 - bits);
                byte | position.map_or(0, bit) << (6 - k)
            })
        })
        .collect()
}

// Fixed-width key digits all have their high bit set. A wildcard key starts
// with this tag, followed by five base-128 digits of significant bit count.
// Comparing the count before the digits gives unsigned numerical order even
// when the keys have different widths (IEEE 1800-2023 7.8.1).
const WILDCARD_TAG: u8 = 1;
const WIDTH_DIGITS: usize = 5;

pub(crate) fn wildcard_key_string(bytes: &[u8]) -> Vec<u8> {
    let first = bytes
        .iter()
        .position(|&byte| byte != 0)
        .unwrap_or(bytes.len());
    let bytes = &bytes[first..];
    let bits = bytes
        .first()
        .map_or(0, |byte| bytes.len() * 8 - byte.leading_zeros() as usize);
    let mut key = vec![WILDCARD_TAG];
    for digit in (0..WIDTH_DIGITS).rev() {
        key.push(0x80 | ((bits as u64 >> (7 * digit)) & 0x7f) as u8);
    }
    key.extend(key_string(bytes));
    key
}

fn wildcard_key_width(key: &[u8]) -> Option<u64> {
    let width = key.strip_prefix(&[WILDCARD_TAG])?.get(..WIDTH_DIGITS)?;
    Some(
        width
            .iter()
            .fold(0, |bits, digit| bits << 7 | u64::from(digit & 0x7f)),
    )
}

/// The bytes that the [`crate::ops::KEY`] string `key` holds.
pub(crate) fn key_bytes(key: &[u8]) -> Vec<u8> {
    let key = if key.first() == Some(&WILDCARD_TAG) {
        key.get(1 + WIDTH_DIGITS..).unwrap_or_default()
    } else {
        key
    };
    let bits = key.len() * 7;
    let bytes = bits / 8;
    let bit = |i: usize| key[i / 7] >> (6 - i % 7) & 1;
    (0..bytes)
        .map(|byte| {
            (0..8).fold(0, |value, k| {
                value << 1 | bit(bits - bytes * 8 + byte * 8 + k)
            })
        })
        .collect()
}

/// The [`WIDE_KEY`] key `bytes` in decimal.
pub(crate) fn wide_decimal(bytes: &[u8], signed: bool) -> String {
    let mut magnitude = bytes.to_vec();
    let negative = signed && magnitude.first().is_some_and(|top| top & 0x80 == 0);
    if let Some(top) = magnitude.first_mut().filter(|_| signed) {
        *top ^= 0x80;
    }
    if negative {
        // The two's complement: invert and add one.
        let mut carry = true;
        for byte in magnitude.iter_mut().rev() {
            let (sum, overflow) = (!*byte).overflowing_add(u8::from(carry));
            *byte = sum;
            carry = overflow;
        }
    }
    let mut digits = Vec::new();
    while magnitude.iter().any(|&byte| byte != 0) || digits.is_empty() {
        let mut remainder = 0u32;
        for byte in magnitude.iter_mut() {
            let value = remainder << 8 | u32::from(*byte);
            *byte = (value / 10) as u8;
            remainder = value % 10;
        }
        digits.push(b'0' + remainder as u8);
    }
    if negative {
        digits.push(b'-');
    }
    digits.reverse();
    String::from_utf8(digits).unwrap()
}

/// The `width`-bit `value` in decimal, as `%0d` prints it: an element with
/// unknown bits (`mask`) prints one character for them (IEEE 1800-2023
/// 21.2.1.3), where X stands for unknown and Z for high-impedance bits.
fn decimal(value: u64, mask: u64, width: u32, signed: bool) -> String {
    let bits = u64::MAX >> (64 - width.clamp(1, 64));
    let value = value & bits;
    if mask != 0 {
        let x = mask & value;
        let z = mask & !value;
        return match () {
            _ if x == bits => "x",
            _ if z == bits => "z",
            _ if x == 0 => "Z",
            _ => "X",
        }
        .into();
    }
    if signed && width < 64 && value >> (width - 1) & 1 != 0 {
        return ((value | !bits) as i64).to_string();
    }
    if signed && width >= 64 {
        return (value as i64).to_string();
    }
    value.to_string()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub(crate) struct Element {
    pub(crate) value: u64,
    pub(crate) mask: u64,
}
#[derive(
    Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, serde::Serialize, serde::Deserialize,
)]
pub(crate) enum Key {
    Integer(u64),
    String(Arc<[u8]>),
}
#[derive(Clone, Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub(crate) enum Contents {
    Sequence(Vector<Element>),
    Associative(AssocMap),
}
#[derive(Clone, Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub(crate) struct Container {
    layout: u64,
    #[serde(default)]
    default: Option<Element>,
    pub(crate) contents: Contents,
    /// Live elements indexed by their sequence position or the raw associative
    /// key. Interned key handles are kept live along with the attached cells.
    #[serde(default)]
    references: Option<Arc<std::collections::BTreeMap<u64, Handle>>>,
}
/// The contents of a container that a store changed in place (see
/// [`Heap::store_in_place`]): those of container `newer`, the store's
/// result, with the element the store replaced as it was. The container
/// keeps its handle, its digest and its place in the container lookup. A
/// collection that keeps it stores it rebuilt, so that it no longer needs
/// the results of the stores after it.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) struct Superseded {
    pub(crate) newer: Handle,
    /// The layout of the container, which stores do not change.
    layout: u64,
    undo: Undo,
}

/// The element a store replaced, as it was before the store.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
enum Undo {
    /// Entry `key` of an associative array, which it did not have when
    /// there is no element.
    Entry(Key, Option<Element>),
    /// Element `index` of a sequence.
    Element(usize, Element),
}
impl Undo {
    /// Put the element back into `container`, the contents of the store's
    /// result.
    fn apply(&self, container: &mut Container) {
        match (self, &mut container.contents) {
            (Undo::Entry(key, Some(element)), Contents::Associative(v)) => {
                v.insert(key.clone(), *element);
            }
            (Undo::Entry(key, None), Contents::Associative(v)) => {
                v.remove(key);
            }
            (Undo::Element(index, element), Contents::Sequence(v)) => {
                v.set(*index, *element);
            }
            _ => unreachable!("a store's undo record of another kind of container"),
        }
    }
}

/// SplitMix64's finalizer, which spreads the bits of `word`.
#[inline]
const fn mix(word: u64) -> u64 {
    let word = (word ^ (word >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
    let word = (word ^ (word >> 27)).wrapping_mul(0x94d049bb133111eb);
    word ^ (word >> 31)
}
#[inline]
fn element_hash(element: Element) -> u64 {
    mix(element.value ^ mix(element.mask ^ 0x243f6a8885a308d3))
}
#[inline]
fn int_entry_hash(key: u64, element: Element) -> u64 {
    let key = mix(key ^ 0x13198a2e03707344);
    mix(key.wrapping_add(element_hash(element).rotate_left(29)))
}
#[inline]
fn entry_hash(key: &Key, element: Element) -> u64 {
    match key {
        Key::Integer(key) => int_entry_hash(*key, element),
        Key::String(key) => {
            let key = mix(fxhash::hash64(&**key) ^ 0xa4093822299f31d0);
            mix(key.wrapping_add(element_hash(element).rotate_left(29)))
        }
    }
}
/// The base of the polynomial digest of a sequence, odd so that it has an
/// inverse modulo 2^64, [`BASE_INVERSE`].
const BASE: u64 = 0x9e3779b97f4a7c15;
const BASE_INVERSE: u64 = {
    // Newton's iteration doubles the correct low bits each step.
    let mut inverse = BASE;
    let mut step = 0;
    while step < 6 {
        inverse = inverse.wrapping_mul(2u64.wrapping_sub(BASE.wrapping_mul(inverse)));
        step += 1;
    }
    inverse
};
/// `BASE` to the power `index`, the weight of element `index` of a sequence.
fn weight(index: usize) -> u64 {
    let (mut result, mut base, mut exponent) = (1u64, BASE, index as u64);
    while exponent != 0 {
        if exponent & 1 != 0 {
            result = result.wrapping_mul(base);
        }
        base = base.wrapping_mul(base);
        exponent >>= 1;
    }
    result
}
/// The digest of `contents` that a store updates without visiting the
/// other elements: of a sequence, the sum of the hash of each element
/// times [`weight`] of its index; of an associative array, the sum of the
/// hashes of its entries.
pub(crate) fn contents_digest(contents: &Contents) -> u64 {
    match contents {
        Contents::Sequence(v) => v.iter().rev().fold(0u64, |digest, &element| {
            digest
                .wrapping_mul(BASE)
                .wrapping_add(element_hash(element))
        }),
        Contents::Associative(v) => v.iter().fold(0u64, |digest, (key, &element)| {
            digest.wrapping_add(entry_hash(&key, element))
        }),
    }
}
/// The change of the digest of a sequence whose element `index` changes
/// from `before` to `after`.
fn sequence_change(index: usize, before: Element, after: Element) -> u64 {
    element_hash(after)
        .wrapping_sub(element_hash(before))
        .wrapping_mul(weight(index))
}

fn swap_references(
    references: &mut Option<Arc<std::collections::BTreeMap<u64, Handle>>>,
    i: usize,
    j: usize,
) {
    if i != j
        && let Some(refs) = references
    {
        let refs = Arc::make_mut(refs);
        let (i, j) = (i as u64, j as u64);
        let left = refs.remove(&i);
        if let Some(right) = refs.remove(&j) {
            refs.insert(i, right);
        }
        if let Some(left) = left {
            refs.insert(j, left);
        }
    }
}

fn remap_references(
    references: &mut Option<Arc<std::collections::BTreeMap<u64, Handle>>>,
    mut destination: impl FnMut(usize) -> Option<usize>,
) {
    if let Some(previous) = references.take() {
        let mapped: std::collections::BTreeMap<_, _> = previous
            .iter()
            .filter_map(|(&i, &cell)| destination(i as usize).map(|i| (i as u64, cell)))
            .collect();
        if !mapped.is_empty() {
            *references = Some(Arc::new(mapped));
        }
    }
}

impl Container {
    pub(crate) fn layout(&self) -> Layout {
        Layout(self.layout)
    }
    /// The hash of the lookup key of the container with contents digest
    /// `digest`.
    #[inline]
    fn key_digest(&self, digest: u64) -> u64 {
        let default = self.default.map_or(0x452821e638d01377, |default| {
            mix(element_hash(default) ^ 0xbe5466cf34e90c6c)
        });
        let cells = self.references.as_deref().map_or(0, fxhash::hash64);
        mix(digest ^ cells ^ mix(self.layout ^ mix(default ^ self.len() as u64)))
    }
    pub(crate) fn empty(layout: Layout) -> Self {
        Self {
            layout: layout.0,
            references: None,
            default: None,
            contents: if layout.kind() == 2 {
                Contents::Associative(AssocMap::new(layout.0 & (1 << 45) != 0))
            } else {
                Contents::Sequence(Vector::new())
            },
        }
    }
    fn len(&self) -> usize {
        match &self.contents {
            Contents::Sequence(v) => v.len(),
            Contents::Associative(v) => v.len(),
        }
    }
    pub(crate) fn size(&self) -> usize {
        (self.len() + usize::from(self.default.is_some())) * std::mem::size_of::<Element>()
            + self.references.as_ref().map_or(0, |cells| {
                cells.len() * std::mem::size_of::<(u64, Handle)>()
            })
            + match &self.contents {
                Contents::Associative(v) => v
                    .keys()
                    .map(|k| match k {
                        Key::String(s) => s.len(),
                        _ => 8,
                    })
                    .sum(),
                _ => 0,
            }
    }
}

impl Heap {
    /// Store bytes in a two-state dynamic byte array, retaining every NUL.
    pub fn byte_sequence(&mut self, bytes: &[u8]) -> Handle {
        let layout = Layout(parameter(8, true, 0, 0, 0, false, false, false));
        let mut result = Container::empty(layout);
        result.contents = Contents::Sequence(
            bytes
                .iter()
                .map(|&byte| Element {
                    value: u64::from(byte),
                    mask: 0,
                })
                .collect(),
        );
        self.publish_container(result, true)
    }

    /// Copy the bytes of a byte array or queue in element order, including NUL.
    pub fn sequence_bytes(&self, handle: Handle) -> Vec<u8> {
        match self
            .container(handle)
            .as_deref()
            .map(|container| &container.contents)
        {
            Some(Contents::Sequence(elements)) => {
                elements.iter().map(|element| element.value as u8).collect()
            }
            _ => Vec::new(),
        }
    }

    /// The number of elements of sequence `handle`; 0 for the empty one.
    pub fn sequence_len(&self, handle: Handle) -> usize {
        match self
            .container(handle)
            .as_deref()
            .map(|container| &container.contents)
        {
            Some(Contents::Sequence(elements)) => elements.len(),
            _ => 0,
        }
    }

    /// Packed words in an inclusive range in ascending address order.
    /// Associative addresses are bit patterns; absent entries are skipped.
    pub fn memory_words(
        &self,
        handle: Handle,
        range: std::ops::RangeInclusive<i128>,
    ) -> Box<dyn Iterator<Item = (u64, u64, u64)> + '_> {
        let Some(container) = self.containers.get(&handle) else {
            return Box::new(std::iter::empty());
        };
        match &container.contents {
            Contents::Sequence(elements) => {
                let low = (*range.start()).max(0);
                let high = (*range.end()).min(elements.len() as i128 - 1);
                Box::new((low..=high).map(|index| {
                    let word = &elements[index as usize];
                    (index as u64, word.value, word.mask)
                }))
            }
            Contents::Associative(elements) => {
                let layout = Layout(container.layout);
                let sign_bit = if layout.0 & (1 << 44) != 0 {
                    1 << 63
                } else {
                    0
                };
                let (Key::Integer(lo), Key::Integer(hi)) = (
                    layout.key(self, *range.start() as u64),
                    layout.key(self, *range.end() as u64),
                ) else {
                    return Box::new(std::iter::empty());
                };
                Box::new(
                    elements
                        .range_integers(lo, hi)
                        .into_iter()
                        .map(move |(key, word)| (key ^ sign_bit, word.value, word.mask)),
                )
            }
        }
    }

    /// The value of element `index` of sequence `handle`.
    pub(crate) fn sequence_element(&self, handle: Handle, index: usize) -> Option<u64> {
        self.sequence_planes(handle, index).map(|(value, _)| value)
    }

    /// Both planes of a stored element, for four-state constraint operands.
    pub(crate) fn sequence_planes(&self, handle: Handle, index: usize) -> Option<(u64, u64)> {
        match self
            .container(handle)
            .as_deref()
            .map(|container| &container.contents)
        {
            Some(Contents::Sequence(elements)) => elements
                .get(index)
                .map(|element| (element.value, element.mask)),
            _ => None,
        }
    }

    /// A sequence with the two-state `elements`, of the layout of sequence
    /// `handle`, or of `layout` when it is empty.
    pub(crate) fn random_sequence(
        &mut self,
        handle: Handle,
        layout: u64,
        elements: Vec<u64>,
    ) -> Handle {
        let layout = Layout(
            self.stored_container(handle)
                .map_or(layout, |container| container.layout),
        );
        let mut container = Container::empty(layout);
        container.contents = Contents::Sequence(
            elements
                .into_iter()
                .map(|value| Element { value, mask: 0 })
                .collect(),
        );
        self.publish_container(container, true)
    }

    pub(crate) fn publish_container(&mut self, container: Container, complete: bool) -> Handle {
        self.publish_container_with_digest(container, complete, None)
    }
    /// [`Heap::publish_container`] of a container whose
    /// [`contents_digest`] is `digest`, when it is known.
    fn publish_container_with_digest(
        &mut self,
        container: Container,
        complete: bool,
        digest: Option<u64>,
    ) -> Handle {
        if container.len() == 0 && container.default.is_none() {
            return 0;
        }
        let handle = self.next_object;
        self.next_object = handle
            .checked_add(1)
            .expect("heap container handle space exhausted");
        self.containers.insert(handle, Arc::new(container));
        if let Some(digest) = digest {
            self.container_digests.insert(handle, digest);
        }
        self.record_creation();
        if complete {
            self.finish_container(handle)
        } else {
            self.unfinished_containers.mark(handle);
            handle
        }
    }
    /// The [`contents_digest`] of container `handle`, 0 for none (the
    /// digest of no elements).
    fn container_digest(&mut self, handle: Handle) -> u64 {
        if let Some(&digest) = self.container_digests.get(&handle) {
            return digest;
        }
        let Some(container) = self.container(handle) else {
            return 0;
        };
        let digest = contents_digest(&container.contents);
        self.container_digests.insert(handle, digest);
        digest
    }
    /// The handle of container `handle`: of the published container with
    /// the same contents, if there is one (the container is then dropped).
    fn finish_container(&mut self, handle: Handle) -> Handle {
        self.finish_container_from(handle, None)
    }
    /// [`Self::finish_container`] of `handle`, which a store in place made
    /// from container `source` when there is one.
    fn finish_container_from(&mut self, handle: Handle, source: Option<Handle>) -> Handle {
        self.finish_container_from_with_key(handle, source, None)
    }
    fn finish_container_from_with_key(
        &mut self,
        handle: Handle,
        source: Option<Handle>,
        known_key: Option<u64>,
    ) -> Handle {
        self.unfinished_containers.finish(handle);
        self.build_container_lookup();
        let key = match known_key {
            Some(key) => {
                #[cfg(test)]
                assert_eq!(
                    Some(key),
                    self.lookup_key(handle),
                    "cached lookup key must match container contents"
                );
                key
            }
            None => {
                let Some(key) = self.lookup_key(handle) else {
                    return handle;
                };
                key
            }
        };
        #[cfg(test)]
        if let Some(container) = self.containers.get(&handle) {
            assert_eq!(
                self.container_digests.get(&handle).copied(),
                Some(contents_digest(&container.contents)),
                "the digest a store kept is that of the contents"
            );
        }
        enum LookupMatch {
            Inserted,
            One(Handle),
            Many,
        }
        let lookup = match self.container_lookup.entry(key) {
            std::collections::hash_map::Entry::Vacant(slot) => {
                slot.insert(LookupSlot::One(handle));
                LookupMatch::Inserted
            }
            std::collections::hash_map::Entry::Occupied(slot) => match slot.get() {
                LookupSlot::One(other) => LookupMatch::One(*other),
                LookupSlot::Many(_) => LookupMatch::Many,
            },
        };
        let canonical = match lookup {
            LookupMatch::Inserted => return handle,
            LookupMatch::One(other) => {
                (other != handle && self.same_container(other, handle)).then_some(other)
            }
            LookupMatch::Many => self.container_lookup.get(&key).and_then(|handles| {
                handles
                    .as_slice()
                    .iter()
                    .copied()
                    .find(|&other| other != handle && self.same_container(other, handle))
            }),
        };
        match canonical {
            Some(canonical) => {
                self.replace_container(handle, canonical, source);
                canonical
            }
            None => {
                self.container_lookup
                    .entry(key)
                    .and_modify(|slot| slot.push(handle))
                    .or_insert(LookupSlot::One(handle));
                handle
            }
        }
    }
    /// The hash of the lookup key of container `handle` (see
    /// [`Container::key_digest`]).
    fn lookup_key(&mut self, handle: Handle) -> Option<u64> {
        let digest = self.container_digest(handle);
        Some(self.container(handle)?.key_digest(digest))
    }
    /// Whether containers `a` and `b` have the same layout, default and
    /// contents.
    fn same_container(&self, a: Handle, b: Handle) -> bool {
        if a == b {
            return true;
        }
        if let Some(equal) = self.same_container_superseded(a, b) {
            return equal;
        }
        if let Some(equal) = self.same_container_superseded(b, a) {
            return equal;
        }
        match (self.container(a), self.container(b)) {
            (Some(a), Some(b)) => *a == *b,
            _ => false,
        }
    }
    /// Compare a superseded handle `ancestor` against a materialized `target`
    /// without cloning `target` when `ancestor`'s undo chain reaches `target`.
    ///
    /// Rebuilding `ancestor` from `target` applies the undo chain in reverse,
    /// leaving `layout`, `default`, `references`, and every untouched key/index
    /// identical to `target`. For every key/index touched along the chain, the
    /// final reconstructed value is the earliest (closest to `ancestor`) undo
    /// record for that key/index; `ancestor == target` iff every such earliest
    /// record matches `target`.
    fn same_container_superseded(&self, ancestor: Handle, target: Handle) -> Option<bool> {
        let target_container = self.containers.get(&target)?;
        let first = self.superseded.get(&ancestor)?;
        let undo_matches = |undo: &Undo| match (undo, &target_container.contents) {
            (Undo::Entry(key, expected), Contents::Associative(map)) => {
                map.get(key).copied() == *expected
            }
            (Undo::Element(index, expected), Contents::Sequence(seq)) => {
                seq.get(*index).copied() == Some(*expected)
            }
            _ => false,
        };
        if first.newer == target {
            return Some(undo_matches(&first.undo));
        }
        const INLINE_CHAIN: usize = 16;
        let mut inline: [Option<&Undo>; INLINE_CHAIN] = [None; INLINE_CHAIN];
        let mut inline_len = 1usize;
        inline[0] = Some(&first.undo);
        let mut overflow: Vec<&Undo> = Vec::new();
        let mut at = first.newer;
        while at != target {
            let superseded = self.superseded.get(&at)?;
            if overflow.is_empty() && inline_len < INLINE_CHAIN {
                inline[inline_len] = Some(&superseded.undo);
                inline_len += 1;
            } else {
                if overflow.is_empty() {
                    overflow.reserve(INLINE_CHAIN * 2);
                    overflow.extend(inline[..inline_len].iter().map(|u| u.unwrap()));
                }
                overflow.push(&superseded.undo);
            }
            at = superseded.newer;
        }
        let same_target = |left: &Undo, right: &Undo| match (left, right) {
            (Undo::Entry(k1, _), Undo::Entry(k2, _)) => k1 == k2,
            (Undo::Element(i1, _), Undo::Element(i2, _)) => i1 == i2,
            _ => false,
        };
        if overflow.is_empty() {
            for i in 0..inline_len {
                let undo = inline[i].unwrap();
                if (0..i).any(|j| same_target(inline[j].unwrap(), undo)) {
                    continue;
                }
                if !undo_matches(undo) {
                    return Some(false);
                }
            }
            return Some(true);
        }
        #[derive(PartialEq, Eq, Hash)]
        enum UndoKey<'a> {
            Entry(&'a Key),
            Element(usize),
        }
        let mut seen = crate::HashSet::default();
        seen.reserve(overflow.len());
        for undo in overflow {
            let key = match undo {
                Undo::Entry(k, _) => UndoKey::Entry(k),
                Undo::Element(i, _) => UndoKey::Element(*i),
            };
            if !seen.insert(key) {
                continue;
            }
            if !undo_matches(undo) {
                return Some(false);
            }
        }
        Some(true)
    }
    /// Look up `key` in a short-superseded integer-keyed associative array
    /// without materializing (cloning) the container.
    #[cold]
    fn read_superseded_int(
        &self,
        handle: Handle,
        key: u64,
    ) -> Option<(Option<Element>, Option<Element>)> {
        const MAX_SUPERSEDED_READ_HOPS: usize = 32;
        let mut at = handle;
        let mut found: Option<Option<Element>> = None;
        for _ in 0..MAX_SUPERSEDED_READ_HOPS {
            let Some(superseded) = self.superseded.get(&at) else {
                break;
            };
            if found.is_none() {
                match &superseded.undo {
                    Undo::Entry(Key::Integer(k), before) if *k == key => {
                        found = Some(*before);
                    }
                    Undo::Entry(Key::Integer(_), _) => {}
                    _ => return None,
                }
            }
            at = superseded.newer;
        }
        let root = self.containers.get(&at)?;
        let Contents::Associative(AssocMap::Int(map)) = &root.contents else {
            return None;
        };
        let element = match found {
            Some(elem) => elem,
            None => map.get_int(key).copied(),
        };
        Some((element, root.default))
    }
    /// Fill the container lookup, which a deserialized heap does not have,
    /// from the containers.
    fn build_container_lookup(&mut self) {
        if self.container_lookup_built {
            return;
        }
        self.container_lookup_built = true;
        let mut handles: Vec<Handle> = self
            .containers
            .keys()
            .chain(self.superseded.keys())
            .copied()
            .collect();
        handles.sort_unstable();
        for handle in handles {
            if let Some(key) = self.lookup_key(handle) {
                self.container_lookup
                    .entry(key)
                    .and_modify(|slot| slot.push(handle))
                    .or_insert(LookupSlot::One(handle));
            }
        }
    }
    /// Drop container `handle` for `canonical`, which has its contents. A
    /// `source` that a store in place made `handle` from has the contents
    /// of `canonical` with its element as it was; a `canonical` that a
    /// store changed in place since takes the container back.
    fn replace_container(&mut self, handle: Handle, canonical: Handle, source: Option<Handle>) {
        let container = self.containers.remove(&handle);
        self.container_digests.remove(&handle);
        let Some(source) = source.filter(|source| {
            self.superseded
                .get(source)
                .is_some_and(|superseded| superseded.newer == handle)
        }) else {
            return;
        };
        if self.superseded.remove(&canonical).is_some() {
            self.containers.insert(
                canonical,
                container.expect("the result of a store in place has its container"),
            );
        }
        if let Some(superseded) = self.superseded.get_mut(&source) {
            superseded.newer = canonical;
        }
    }
    /// Container `handle`: the one stored, or, of a container that a store
    /// changed in place since, the one it was, rebuilt from the store's
    /// result.
    pub(crate) fn container(&self, handle: Handle) -> Option<Cow<'_, Container>> {
        if let Some(container) = self.containers.get(&handle) {
            return Some(Cow::Borrowed(&**container));
        }
        let mut undo = Vec::new();
        let mut at = handle;
        while let Some(superseded) = self.superseded.get(&at) {
            undo.push(&superseded.undo);
            at = superseded.newer;
        }
        if undo.is_empty() {
            return None;
        }
        let mut container = Container::clone(self.containers.get(&at)?);
        for undo in undo.iter().rev() {
            undo.apply(&mut container);
        }
        Some(Cow::Owned(container))
    }
    /// Store container `handle` rebuilt if a store changed it in place
    /// since, so that the operations that read it find it as it is.
    pub(crate) fn materialize(&mut self, handle: Handle) {
        if self.containers.contains_key(&handle) || !self.superseded.contains_key(&handle) {
            return;
        }
        let container = self.container(handle).map(Cow::into_owned);
        if let Some(container) = container {
            self.superseded.remove(&handle);
            self.containers.insert(handle, Arc::new(container));
        }
    }
    /// The container whose contents those of `handle` are made from: itself,
    /// or the last of the results of the stores in place made from it.
    fn stored_container(&self, mut handle: Handle) -> Option<&Container> {
        while let Some(superseded) = self.superseded.get(&handle) {
            handle = superseded.newer;
        }
        self.containers.get(&handle).map(|container| &**container)
    }
    /// The result of SET into container `a` of element `index` or `key`,
    /// `value`, made by changing `a` in place when nothing else shares it:
    /// `a` keeps its contents as a [`Superseded`] record. A store a
    /// sequence's SET makes a new element at does not change it in place.
    fn store_in_place(
        &mut self,
        a: Handle,
        index: u64,
        key: &Key,
        value: Element,
    ) -> Option<Handle> {
        self.store_in_place_inner(
            a,
            index,
            key,
            value,
            !self.unfinished_containers.contains(a),
        )
    }
    /// Mutate container `a` in place without taking the no-op shortcut (caller
    /// requires a fresh unpublished handle, e.g. for a four-state mask write).
    fn store_in_place_unchecked(
        &mut self,
        a: Handle,
        index: u64,
        key: &Key,
        value: Element,
    ) -> Option<Handle> {
        self.store_in_place_inner(a, index, key, value, false)
    }
    fn store_in_place_inner(
        &mut self,
        a: Handle,
        index: u64,
        key: &Key,
        value: Element,
        allow_noop: bool,
    ) -> Option<Handle> {
        let mut entry = self.containers.remove(&a)?;
        let Some(container) = Arc::get_mut(&mut entry) else {
            if allow_noop {
                let unchanged = match &entry.contents {
                    Contents::Associative(v) => v.get(key) == Some(&value),
                    Contents::Sequence(v) => {
                        usize::try_from(index).ok().and_then(|i| v.get(i)) == Some(&value)
                    }
                };
                if unchanged {
                    let len = entry.len();
                    self.containers.insert(a, entry);
                    self.last_set = Some(LastSet {
                        handle: a,
                        source: a,
                        index,
                        written: value,
                        len,
                        key_digest: None,
                    });
                    return Some(a);
                }
            }
            self.containers.insert(a, entry);
            return None;
        };
        let digest = self.container_digests.get(&a).copied().unwrap_or_else(|| {
            let digest = contents_digest(&container.contents);
            self.container_digests.insert(a, digest);
            digest
        });
        let layout = container.layout;
        let (undo, digest) = match &mut container.contents {
            Contents::Associative(AssocMap::Int(map)) if matches!(key, Key::Integer(_)) => {
                let Key::Integer(int_key) = *key else {
                    unreachable!()
                };
                let before = if allow_noop {
                    match map.insert_int_if_changed(int_key, value) {
                        Ok(before) => before,
                        Err(()) => {
                            let len = container.len();
                            self.containers.insert(a, entry);
                            self.last_set = Some(LastSet {
                                handle: a,
                                source: a,
                                index,
                                written: value,
                                len,
                                key_digest: None,
                            });
                            return Some(a);
                        }
                    }
                } else {
                    map.insert_int(int_key, value)
                };
                let digest = digest
                    .wrapping_add(int_entry_hash(int_key, value))
                    .wrapping_sub(before.map_or(0, |before| int_entry_hash(int_key, before)));
                (Undo::Entry(Key::Integer(int_key), before), digest)
            }
            Contents::Associative(v) => {
                if allow_noop && v.get(key) == Some(&value) {
                    let len = container.len();
                    self.containers.insert(a, entry);
                    self.last_set = Some(LastSet {
                        handle: a,
                        source: a,
                        index,
                        written: value,
                        len,
                        key_digest: None,
                    });
                    return Some(a);
                }
                let before = v.insert(key.clone(), value);
                let digest = digest
                    .wrapping_add(entry_hash(key, value))
                    .wrapping_sub(before.map_or(0, |before| entry_hash(key, before)));
                (Undo::Entry(key.clone(), before), digest)
            }
            Contents::Sequence(v) => {
                let Some(idx) = usize::try_from(index).ok().filter(|&idx| idx < v.len()) else {
                    self.container_digests.insert(a, digest);
                    self.containers.insert(a, entry);
                    return None;
                };
                if allow_noop && v[idx] == value {
                    let len = container.len();
                    self.containers.insert(a, entry);
                    self.last_set = Some(LastSet {
                        handle: a,
                        source: a,
                        index,
                        written: value,
                        len,
                        key_digest: None,
                    });
                    return Some(a);
                }
                let before = v.set(idx, value);
                (
                    Undo::Element(idx, before),
                    digest.wrapping_add(sequence_change(idx, before, value)),
                )
            }
        };
        let len = container.len();
        let key_digest = Some(container.key_digest(digest));
        let handle = self.next_object;
        self.next_object = handle
            .checked_add(1)
            .expect("heap container handle space exhausted");
        self.containers.insert(handle, entry);
        self.container_digests.insert(handle, digest);
        self.superseded.insert(
            a,
            Superseded {
                newer: handle,
                layout,
                undo,
            },
        );
        self.unfinished_containers.mark(handle);
        self.record_creation();
        self.last_set = Some(LastSet {
            handle,
            source: a,
            index,
            written: value,
            len,
            key_digest,
        });
        Some(handle)
    }
    pub(crate) fn container_roots(&self, handle: Handle) -> Vec<Root> {
        // A container that a store changed in place keeps the store's result
        // and the elements of its own that the store replaced.
        if let Some(superseded) = self.superseded.get(&handle) {
            let mut roots = vec![Root {
                kind: crate::HandleKind::Object,
                handle: superseded.newer,
            }];
            {
                let layout = superseded.layout;
                let (key, element) = match &superseded.undo {
                    Undo::Entry(key, element) => (Some(key), *element),
                    Undo::Element(_, element) => (None, Some(*element)),
                };
                if layout & (1 << 46) != 0
                    && let Some(Key::Integer(handle)) = key
                {
                    roots.push(Root {
                        kind: crate::HandleKind::Object,
                        handle: *handle as Handle,
                    });
                }
                let kind = match (layout >> 8) & 3 {
                    1 => Some(crate::HandleKind::String),
                    2 => Some(crate::HandleKind::Object),
                    _ => None,
                };
                if let (Some(kind), Some(element)) = (kind, element) {
                    roots.push(Root {
                        kind,
                        handle: element.value as Handle,
                    });
                }
            }
            return roots;
        }
        let Some(container) = self.containers.get(&handle) else {
            return Vec::new();
        };
        let mut roots: Vec<_> = container
            .references
            .iter()
            .flat_map(|refs| refs.values().copied().map(Root::object))
            .collect();
        // Associative entries store string bytes, but a reference also
        // needs the interned key when it writes back through the cell.
        if container.layout & (1 << 45) != 0
            && let Some(cells) = &container.references
        {
            roots.extend(cells.keys().map(|key| Root::string(*key as Handle)));
        }
        // Object keys of an associative array keep their objects alive.
        if container.layout & (1 << 46) != 0
            && let Contents::Associative(v) = &container.contents
        {
            roots.extend(v.keys().filter_map(|key| match key {
                Key::Integer(handle) => Some(Root {
                    kind: crate::HandleKind::Object,
                    handle: handle as Handle,
                }),
                Key::String(_) => None,
            }));
        }
        let kind = match (container.layout >> 8) & 3 {
            1 => crate::HandleKind::String,
            2 => crate::HandleKind::Object,
            _ => return roots,
        };
        let root = |element: &Element| Root {
            kind,
            handle: element.value as Handle,
        };
        roots.extend(container.default.iter().map(root));
        match &container.contents {
            Contents::Sequence(v) => roots.extend(v.iter().map(root)),
            Contents::Associative(v) => roots.extend(v.values().map(root)),
        }
        roots
    }
    /// The text of [`PATTERN`]. Integral elements print in decimal, as
    /// `%0d` does, strings in quotes, and class handles as `null` or `@`
    /// and their handle.
    pub(crate) fn container_pattern(&self, handle: Handle, parameter: u64) -> Vec<u8> {
        let layout = Layout(parameter);
        let width = (parameter & 127) as u32;
        let signed = parameter & SIGNED_ELEMENTS != 0;
        let element = |out: &mut Vec<u8>, element: &Element| match (parameter >> 8) & 3 {
            1 => quoted(out, self.string(element.value as Handle)),
            2 => out.extend_from_slice(&handle_pattern(element.value)),
            _ => out.extend_from_slice(
                decimal(element.value, element.mask & layout.bits(), width, signed).as_bytes(),
            ),
        };
        let mut out = b"'{".to_vec();
        match self
            .container(handle)
            .as_deref()
            .map(|container| &container.contents)
        {
            None => {}
            Some(Contents::Sequence(elements)) => {
                for (index, value) in elements.iter().enumerate() {
                    if index > 0 {
                        out.extend_from_slice(b", ");
                    }
                    element(&mut out, value);
                }
            }
            Some(Contents::Associative(entries)) => {
                for (index, (key, value)) in entries.iter().enumerate() {
                    if index > 0 {
                        out.extend_from_slice(b", ");
                    }
                    match &key {
                        Key::String(key) if parameter & WIDE_KEY != 0 => out.extend_from_slice(
                            wide_decimal(&key_bytes(key), parameter & (1 << 44) != 0).as_bytes(),
                        ),
                        Key::String(text) => quoted(&mut out, text),
                        Key::Integer(key) if parameter & (1 << 44) != 0 => {
                            out.extend_from_slice(((key ^ 1 << 63) as i64).to_string().as_bytes())
                        }
                        Key::Integer(key) => out.extend_from_slice(key.to_string().as_bytes()),
                    }
                    out.push(b':');
                    element(&mut out, value);
                }
            }
        }
        out.push(b'}');
        out
    }

    /// The equality of elements `x` and `y` of `layout`: 0 if they differ,
    /// 1 if they are equal and 2 if X or Z bits leave it unknown; with
    /// `case`, X and Z bits compare as values (IEEE 1800-2023 11.4.5).
    /// Elements that are containers compare by their elements
    /// (7.6), not by their handles; a null handle is an empty container.
    /// Elements that are the `records` compare by their values.
    fn element_equality(
        &self,
        x: Element,
        y: Element,
        case: bool,
        layout: Layout,
        records: Option<Records<'_>>,
    ) -> u8 {
        if let Some(records) = records
            && records.depth == 0
        {
            return self.record_equality(
                x.value as Handle,
                y.value as Handle,
                records.fields,
                case,
            );
        }
        // Also one handle on both sides, whose elements may be unknown.
        let nested = layout.object_elements() && x.mask == 0 && y.mask == 0;
        if nested
            && let Some(inner) = [x.value, y.value]
                .into_iter()
                .find_map(|handle| self.stored_container(handle as Handle))
        {
            return self.equality(
                x.value as Handle,
                y.value as Handle,
                case,
                Layout(inner.layout),
                records.map(Records::inner),
            );
        }
        if layout.0 & REAL_ELEMENTS != 0 {
            return u8::from(layout.real_value(x.value) == layout.real_value(y.value));
        }
        if case {
            u8::from(x == y)
        } else if (x.value ^ y.value) & !(x.mask | y.mask) != 0 {
            0
        } else if x.mask | y.mask != 0 {
            2
        } else {
            1
        }
    }

    /// Fields of a null record have zero stored bytes. The complemented
    /// planes of a logic field therefore read as X (Table 7-1). An unequal
    /// field determines the result even when others contain unknown bits.
    fn record_equality(&self, x: Handle, y: Handle, fields: &[ComparisonField], case: bool) -> u8 {
        let x = self.object_bytes(x).unwrap_or_default();
        let y = self.object_bytes(y).unwrap_or_default();
        let mut unknown = false;
        for field in fields {
            let bytes = field.width.div_ceil(8) as usize;
            let offset = field.offset as usize;
            let byte = |data: &[u8], i: usize| data.get(offset + i).copied().unwrap_or(0);
            match field.kind {
                ComparisonKind::Real | ComparisonKind::Shortreal => {
                    let stride = if matches!(field.kind, ComparisonKind::Real) {
                        8
                    } else {
                        4
                    };
                    for i in (0..bytes).step_by(stride) {
                        let value = |data: &[u8]| {
                            if stride == 8 {
                                f64::from_le_bytes(std::array::from_fn(|j| byte(data, i + j)))
                            } else {
                                f64::from(f32::from_le_bytes(std::array::from_fn(|j| {
                                    byte(data, i + j)
                                })))
                            }
                        };
                        if value(x) != value(y) {
                            return 0;
                        }
                    }
                }
                ComparisonKind::Logic | ComparisonKind::Bits => {
                    for i in 0..bytes {
                        let bits = if i + 1 == bytes && !field.width.is_multiple_of(8) {
                            (1u8 << (field.width % 8)) - 1
                        } else {
                            u8::MAX
                        };
                        let diff = (byte(x, i) ^ byte(y, i)) & bits;
                        if matches!(field.kind, ComparisonKind::Bits) {
                            if diff != 0 {
                                return 0;
                            }
                            continue;
                        }
                        let (a, b) = (byte(x, bytes + i), byte(y, bytes + i));
                        if case {
                            if diff != 0 || (a ^ b) & bits != 0 {
                                return 0;
                            }
                        } else {
                            // A set bit in the stored mask denotes a known bit.
                            let known = a & b & bits;
                            if diff & known != 0 {
                                return 0;
                            }
                            unknown |= known != bits;
                        }
                    }
                }
            }
        }
        if unknown { 2 } else { 1 }
    }

    /// The equality of containers `a` and `b` of `layout`, as
    /// [`Self::element_equality`] gives it: two containers are equal if they
    /// have the same keys or as many elements, each pair of them equal.
    fn equality(
        &self,
        a: Handle,
        b: Handle,
        case: bool,
        layout: Layout,
        records: Option<Records<'_>>,
    ) -> u8 {
        let empty = Container::empty(layout);
        let (left, right) = (self.container(a), self.container(b));
        let left = left.as_deref().unwrap_or(&empty);
        let right = right.as_deref().unwrap_or(&empty);
        let mut unknown = false;
        let mut compare =
            |x: Element, y: Element| match self.element_equality(x, y, case, layout, records) {
                0 => false,
                1 => true,
                _ => {
                    unknown = true;
                    true
                }
            };
        let equal = match (&left.contents, &right.contents) {
            (Contents::Sequence(x), Contents::Sequence(y)) => {
                x.len() == y.len() && x.iter().zip(y).all(|(&x, &y)| compare(x, y))
            }
            (Contents::Associative(x), Contents::Associative(y)) => {
                x.len() == y.len()
                    && x.iter()
                        .zip(y.iter())
                        .all(|((xk, &x), (yk, &y))| xk == yk && compare(x, y))
            }
            _ => false,
        };
        if !equal {
            0
        } else if unknown {
            2
        } else {
            1
        }
    }

    /// The [`MERGE`] of containers `a` and `b`.
    fn merge(
        &mut self,
        a: Handle,
        b: Handle,
        layout: Layout,
        records: Option<Records<'_>>,
    ) -> Handle {
        let [left, right] = [a, b].map(|handle| {
            self.container(handle)
                .map(Cow::into_owned)
                .unwrap_or_else(|| Container::empty(layout))
        });
        // Logically equivalent operands give the first (11.4.11); an
        // associative array also has its default.
        if self.equality(a, b, false, layout, records) == 1 && left.default == right.default {
            return a;
        }
        match (&left.contents, &right.contents) {
            (Contents::Sequence(x), Contents::Sequence(y)) if x.len() == y.len() => {
                // A handle's default is null: an empty container, or no
                // object or string (Table 7-1).
                let default = if layout.handle_elements() {
                    Element { value: 0, mask: 0 }
                } else {
                    layout.default()
                };
                let elements = x
                    .iter()
                    .zip(y)
                    .map(|(&x, &y)| {
                        if self.element_equality(x, y, false, layout, records) == 1 {
                            x
                        } else {
                            default
                        }
                    })
                    .collect();
                let mut result = left.clone();
                result.contents = Contents::Sequence(elements);
                self.publish_container(result, true)
            }
            _ => 0,
        }
    }

    /// Project an immutable container onto its SV value. Element references
    /// belong to the variable that supplied the actual argument, including
    /// when that variable holds nested containers. Class handles and keys
    /// retain identity. Shared children are projected once per copy.
    fn container_value(
        &mut self,
        handle: Handle,
        visited: &mut crate::HashMap<Handle, Handle>,
    ) -> Handle {
        if let Some(&value) = visited.get(&handle) {
            return value;
        }
        self.materialize(handle);
        let Some(container) = self.containers.get(&handle).cloned() else {
            return handle;
        };
        let mut value = (*container).clone();
        let refs = value.references.take();
        let result = if self.project_child_values(&mut value, visited) {
            self.publish_container(value, true)
        } else if refs.is_some() {
            let digest = self.container_digest(handle);
            self.publish_container_with_digest(value, true, Some(digest))
        } else {
            handle
        };
        visited.insert(handle, result);
        result
    }

    fn project_child_values(
        &mut self,
        container: &mut Container,
        visited: &mut crate::HashMap<Handle, Handle>,
    ) -> bool {
        if !Layout(container.layout).object_elements() {
            return false;
        }
        let mut changed = false;
        let mut project = |element: Element| {
            let value = u64::from(self.container_value(element.value as Handle, visited));
            changed |= value != element.value;
            (value != element.value).then_some(Element { value, ..element })
        };
        if let Some(default) = container.default.and_then(&mut project) {
            container.default = Some(default);
        }
        match &mut container.contents {
            Contents::Sequence(values) => {
                for (index, &element) in values.clone().iter().enumerate() {
                    if let Some(value) = project(element) {
                        values.set(index, value);
                    }
                }
            }
            Contents::Associative(values) => {
                let entries: Vec<(Key, Element)> = values.iter().map(|(k, &e)| (k, e)).collect();
                for (key, element) in entries {
                    if let Some(value) = project(element) {
                        values.insert(key, value);
                    }
                }
            }
        }
        changed
    }

    /// NEW, SLICE and CONCAT already create an independent outer container.
    fn publish_value_copy(&mut self, mut container: Container) -> Handle {
        if self.has_queue_references {
            self.project_child_values(&mut container, &mut Default::default());
        }
        self.publish_container(container, true)
    }

    /// The [`BOUND`] of container `handle` at nesting depth `depth`.
    fn bound(&mut self, handle: Handle, depth: u64, layout: Layout) -> Handle {
        self.materialize(handle);
        let Some(container) = self.containers.get(&handle).cloned() else {
            return handle;
        };
        let mut result = (*container).clone();
        if depth == 0 {
            result.layout = layout.0;
            if let Contents::Sequence(v) = &mut result.contents {
                v.truncate(layout.capacity());
            }
        } else {
            let rebound = |heap: &mut Self, element: Element| Element {
                value: heap.bound(element.value as Handle, depth - 1, layout) as u64,
                mask: element.mask,
            };
            // An associative array's default is a value of its elements.
            if let Some(default) = result.default {
                result.default = Some(rebound(self, default));
            }
            match &mut result.contents {
                Contents::Sequence(v) => {
                    let elements = v.iter().copied().collect::<Vec<_>>();
                    *v = elements.into_iter().map(|e| rebound(self, e)).collect();
                }
                Contents::Associative(v) => {
                    *v = v.map_elements(|_, e| rebound(self, e));
                }
            }
        }
        if result == *container {
            return handle;
        }
        self.publish_container(result, true)
    }

    fn container_bits(&self, handle: Handle, depth: u64, width: u64) -> u32 {
        let Some(container) = self.containers.get(&handle) else {
            return 0;
        };
        if depth == 0 && width != STRING_BITS {
            return (container.len() as u32).wrapping_mul(width as u32);
        }
        let add = |sum: u32, element: &Element| {
            let handle = element.value as Handle;
            let bits = if depth == 0 {
                (self.string(handle).len() as u32).wrapping_mul(8)
            } else {
                self.container_bits(handle, depth - 1, width)
            };
            sum.wrapping_add(bits)
        };
        match &container.contents {
            Contents::Sequence(values) => values.iter().fold(0, add),
            Contents::Associative(values) => values.values().fold(0, add),
        }
    }

    /// Update the live cell of an element after a write or reordering.
    fn refresh_reference(&mut self, layout: Layout, cell: Handle, element: Element) {
        let element = layout.cell_planes(element);
        let bytes = layout.width().div_ceil(8) as usize;
        let mut planes = [0; 16];
        planes[..bytes].copy_from_slice(&element.value.to_le_bytes()[..bytes]);
        planes[bytes..2 * bytes].copy_from_slice(&element.mask.to_le_bytes()[..bytes]);
        self.write(cell, 0, &planes[..2 * bytes]);
    }

    /// A callback can change the length of the original sequence. A
    /// queue slice is clipped on entry (7.10.1). A dynamic array slice
    /// keeps slots for invalid indices, which cannot be written (7.4.5).
    fn write_slice(
        &mut self,
        sequence: Handle,
        values: Handle,
        first: i64,
        reverse: bool,
    ) -> Handle {
        let (Some(current), Some(source)) =
            (self.containers.get(&sequence), self.containers.get(&values))
        else {
            return sequence;
        };
        let mut updated = (**current).clone();
        let (Contents::Sequence(dst), Contents::Sequence(src)) =
            (&mut updated.contents, &source.contents)
        else {
            return sequence;
        };
        // Clip 64-bit bounds before narrowing to a host index (e.g. wasm32).
        let start = first.clamp(0, dst.len() as i64) as usize;
        let skip = if Layout(updated.layout).kind() == 0 && first < 0 {
            first.unsigned_abs().min(src.len() as u64) as usize
        } else {
            0
        };
        let count = (src.len() - skip).min(dst.len().saturating_sub(start));
        if count == 0 {
            return sequence;
        }
        for offset in 0..count {
            let index = skip + offset;
            dst[start + offset] = src[if reverse {
                src.len() - 1 - index
            } else {
                index
            }];
        }
        if let Some(cells) = &updated.references {
            let layout = Layout(updated.layout);
            for (&i, &cell) in cells.range(start as u64..(start + count) as u64) {
                self.refresh_reference(layout, cell, dst[i as usize]);
            }
        }
        self.publish_container(updated, true)
    }

    /// Update the element still attached to the cell. All 64-bit keys
    /// (including all ones) are valid, so REF_INDEX's sentinel cannot
    /// distinguish a detached cell here. String and wide keys are already
    /// encoded, and the object field contains the converted element.
    fn commit_associative_cell(&mut self, source: Handle, cell: Handle) -> Handle {
        let Some(entry) = self.containers.get(&source) else {
            return source;
        };
        let layout = Layout(entry.layout);
        if layout.kind() != 2 || !(1..=64).contains(&layout.width()) {
            return source;
        }
        let Some((&key, _)) = entry
            .references
            .as_ref()
            .and_then(|cells| cells.iter().find(|(_, handle)| **handle == cell))
        else {
            return source;
        };
        let bytes = layout.width().div_ceil(8) as usize;
        let element = layout.cell_planes(Element {
            value: self.load(cell, 0, bytes),
            mask: if layout.two_state() {
                0
            } else {
                self.load(cell, bytes, bytes)
            },
        });
        let value = self.container_call(SET, layout.0, source.into(), key, element.value);
        self.container_call(SET_MASK, layout.0, value, key, element.mask) as Handle
    }

    /// Execute a container helper. Indices have already undergone language
    /// conversion; invalid four-state indices use an out-of-range sentinel.
    pub(crate) fn container_call(
        &mut self,
        op: u64,
        parameter: u64,
        a: u64,
        b: u64,
        c: u64,
    ) -> u64 {
        // Fast path for the overwhelmingly common point GET on an integer-keyed
        // associative array, with a cold fallback for short superseded chains.
        if op == GET && c == 0 && (parameter & (1 << 45)) == 0 {
            let key = b ^ if (parameter & (1 << 44)) != 0 {
                1 << 63
            } else {
                0
            };
            if let Some(entry) = self.containers.get(&(a as Handle))
                && let Contents::Associative(AssocMap::Int(map)) = &entry.contents
            {
                return match map.get_int(key) {
                    Some(element) => element.value,
                    None => {
                        entry
                            .default
                            .unwrap_or_else(|| Layout(parameter).default())
                            .value
                    }
                };
            }
            if let Some((element, default)) = self.read_superseded_int(a as Handle, key) {
                return element
                    .unwrap_or_else(|| default.unwrap_or_else(|| Layout(parameter).default()))
                    .value;
            }
        }
        if matches!(op, GET_MASK | EXISTS)
            && (parameter & (1 << 45)) == 0
            && (op == EXISTS || c == 0)
        {
            let key = b ^ if (parameter & (1 << 44)) != 0 {
                1 << 63
            } else {
                0
            };
            if let Some(entry) = self.containers.get(&(a as Handle))
                && let Contents::Associative(AssocMap::Int(map)) = &entry.contents
            {
                return if op == EXISTS {
                    u64::from(map.contains_int(key))
                } else {
                    match map.get_int(key) {
                        Some(element) => element.mask,
                        None => {
                            entry
                                .default
                                .unwrap_or_else(|| Layout(parameter).default())
                                .mask
                        }
                    }
                };
            }
            if let Some((element, default)) = self.read_superseded_int(a as Handle, key) {
                return if op == EXISTS {
                    u64::from(element.is_some())
                } else {
                    element
                        .unwrap_or_else(|| default.unwrap_or_else(|| Layout(parameter).default()))
                        .mask
                };
            }
        }
        if op == SET_KNOWN {
            self.last_set = None;
            let source = a as Handle;
            let layout = Layout(parameter);
            if (parameter & (1 << 45)) == 0
                && layout.kind() == 2
                && !self.unfinished_containers.contains(source)
            {
                let int_key = b ^ if (parameter & (1 << 44)) != 0 {
                    1 << 63
                } else {
                    0
                };
                let value = Element {
                    value: c & layout.bits(),
                    mask: 0,
                };
                self.build_container_lookup();
                if let Some(mut entry) = self.containers.remove(&source) {
                    if let Some(container) = Arc::get_mut(&mut entry)
                        && let Contents::Associative(AssocMap::Int(map)) = &mut container.contents
                    {
                        match map.insert_int_if_changed(int_key, value) {
                            Err(()) => {
                                self.containers.insert(source, entry);
                                return source as u64;
                            }
                            Ok(before) => {
                                let new_h = int_entry_hash(int_key, value);
                                let old_h = before.map_or(0, |prev| int_entry_hash(int_key, prev));
                                let digest = match self.container_digests.get(&source).copied() {
                                    Some(prev_digest) => {
                                        prev_digest.wrapping_add(new_h).wrapping_sub(old_h)
                                    }
                                    None => {
                                        let new_digest = contents_digest(&container.contents);
                                        let prev_digest =
                                            new_digest.wrapping_sub(new_h).wrapping_add(old_h);
                                        self.container_digests.insert(source, prev_digest);
                                        new_digest
                                    }
                                };
                                let container_layout = container.layout;
                                let key_digest = container.key_digest(digest);
                                let handle = self.next_object;
                                self.next_object = handle
                                    .checked_add(1)
                                    .expect("heap container handle space exhausted");
                                self.containers.insert(handle, entry);
                                self.container_digests.insert(handle, digest);
                                self.superseded.insert(
                                    source,
                                    Superseded {
                                        newer: handle,
                                        layout: container_layout,
                                        undo: Undo::Entry(Key::Integer(int_key), before),
                                    },
                                );
                                self.record_creation();
                                let store = (source, layout.0, Key::Integer(int_key), value);
                                match self.container_lookup.entry(key_digest) {
                                    std::collections::hash_map::Entry::Vacant(slot) => {
                                        slot.insert(LookupSlot::One(handle));
                                        self.store_results.insert(store, handle);
                                        return handle as u64;
                                    }
                                    std::collections::hash_map::Entry::Occupied(_) => {
                                        if let Some(&earlier) = self.store_results.get(&store)
                                            && earlier != handle
                                            && (self.containers.contains_key(&earlier)
                                                || self.superseded.contains_key(&earlier))
                                        {
                                            self.replace_container(handle, earlier, Some(source));
                                            return earlier as u64;
                                        }
                                        let result = self.finish_container_from_with_key(
                                            handle,
                                            Some(source),
                                            Some(key_digest),
                                        );
                                        self.store_results.insert(store, result);
                                        return result as u64;
                                    }
                                }
                            }
                        }
                    }
                    self.containers.insert(source, entry);
                } else {
                    let store = (source, layout.0, Key::Integer(int_key), value);
                    if let Some(&earlier) = self.store_results.get(&store)
                        && (self.containers.contains_key(&earlier)
                            || self.superseded.contains_key(&earlier))
                    {
                        return earlier as u64;
                    }
                }
            }
            let set = self.container_call(SET, parameter, a, b, c);
            return self.container_call(SET_MASK, parameter, set, b, 0);
        }
        if op == SET_MASK {
            let handle = a as Handle;
            let layout = Layout(parameter);
            let mask = c & layout.bits();
            if mask == 0
                && self
                    .last_set
                    .as_ref()
                    .is_some_and(|last| last.handle == handle && last.index == b)
            {
                let last = self.last_set.take().unwrap();
                if last.source == handle {
                    return handle as u64;
                }
                if !self.unfinished_containers.contains(last.source) {
                    let key = layout.key(self, b);
                    let store = (last.source, layout.0, key, last.written);
                    if let Some(&earlier) = self.store_results.get(&store)
                        && earlier != handle
                        && (self.containers.contains_key(&earlier)
                            || self.superseded.contains_key(&earlier))
                    {
                        self.unfinished_containers.finish(handle);
                        self.replace_container(handle, earlier, Some(last.source));
                        return earlier as u64;
                    }
                    let result = self.finish_container_from_with_key(
                        handle,
                        Some(last.source),
                        last.key_digest,
                    );
                    self.store_results.insert(store, result);
                    return result as u64;
                }
                self.last_set = Some(last);
            }
        }
        // Projection uses the stored layouts at every level. An object handle
        // can also name a class instance, whose identity is its value.
        if op == REF_VALUE {
            return if self.has_queue_references {
                self.container_value(a as Handle, &mut Default::default())
                    .into()
            } else {
                a
            };
        }
        // Ordinary stores do not need to materialize the container or
        // decode a string key again when no cell has been attached.
        if op == REF_REFRESH && !self.has_queue_references {
            return a;
        }
        // The operations below read the containers they are given as they
        // are stored. Only arguments that are containers are rebuilt: a key,
        // index or count can equal the handle of one.
        if !matches!(op, NEW | WITH_DEFAULT | HANDLE_PATTERN) {
            self.materialize(a as Handle);
        }
        if matches!(op, EQUAL | CASE_EQUAL | CONCAT | NEW | MERGE | WRITE_SLICE) {
            self.materialize(b as Handle);
        }
        if op == WRITE_SLICE {
            if self.sequence_len((b >> 32) as Handle) != self.sequence_len(b as Handle) {
                self.record_fault(Fault::ArraySize);
                return a;
            }
            let first = (c as i64).saturating_sub(i64::from(parameter as u32));
            let reverse = parameter & REVERSE_SLICE_ORDER != 0;
            return self
                .write_slice(a as Handle, b as Handle, first, reverse)
                .into();
        }
        if op == BIT_SIZE {
            return self.container_bits(a as Handle, b, c).into();
        }
        if op == BOUND {
            return self.bound(a as Handle, b, Layout(parameter)) as u64;
        }
        if op == FILLED {
            if self.containers.contains_key(&(a as Handle)) {
                return a;
            }
            let mut container = Container::empty(Layout(parameter));
            container.contents = Contents::Sequence(
                std::iter::repeat_n(Layout(parameter).default(), b as usize).collect(),
            );
            return self.publish_container(container, true).into();
        }
        if op == FILL_NULL {
            let Some(source) = self.containers.get(&(a as Handle)) else {
                return a;
            };
            let null = Element { value: 0, mask: 0 };
            let fill = Element { value: b, mask: 0 };
            let filled = |element: &Element| if *element == null { fill } else { *element };
            let contents = match &source.contents {
                Contents::Sequence(elements) if elements.iter().any(|e| *e == null) => {
                    Contents::Sequence(elements.iter().map(filled).collect())
                }
                Contents::Associative(elements) if elements.values().any(|e| *e == null) => {
                    Contents::Associative(elements.map_elements(|_, element| filled(&element)))
                }
                _ => return a,
            };
            let mut container = (**source).clone();
            container.contents = contents;
            return self.publish_container(container, true).into();
        }
        if op == SIZED {
            let size = self
                .containers
                .get(&(a as Handle))
                .map_or(0, |container| container.len());
            if size as u64 != b {
                self.record_fault(Fault::ArraySize);
            }
            return a;
        }
        if op == REF_COMMIT {
            return self
                .commit_associative_cell(a as Handle, b as Handle)
                .into();
        }
        let layout = Layout(parameter);
        let key = layout.key(self, b);
        if op == SET {
            let value = Element {
                value: c & layout.bits(),
                mask: 0,
            };
            if let Some(handle) = self.store_in_place(a as Handle, b, &key, value) {
                return handle as u64;
            }
        }
        // Both handle zero and the interned empty string denote the empty key.
        let raw_key = if matches!(&key, Key::String(bytes) if bytes.is_empty()) {
            0
        } else {
            b
        };
        let existing = self.containers.get(&(a as Handle));
        let default = existing
            .and_then(|entry| entry.default)
            .unwrap_or_else(|| layout.default());
        let get = || {
            existing
                .and_then(|entry| match &entry.contents {
                    Contents::Sequence(v) => usize::try_from(b).ok().and_then(|i| v.get(i)),
                    Contents::Associative(v) => v.get(&key),
                })
                .copied()
                .unwrap_or(default)
        };
        match op {
            REF_CELL => {
                if c == 0
                    && let Some(cell) = existing
                        .and_then(|q| q.references.as_ref())
                        .and_then(|refs| refs.get(&raw_key))
                {
                    return u64::from(*cell);
                }
                let element = layout.cell_planes(if c == 0 { get() } else { default });
                let bytes = layout.width().div_ceil(8) as usize;
                let mut planes = [0; 16];
                planes[..bytes].copy_from_slice(&element.value.to_le_bytes()[..bytes]);
                planes[bytes..2 * bytes].copy_from_slice(&element.mask.to_le_bytes()[..bytes]);
                let kind = match (layout.0 >> 8) & 3 {
                    1 => Some(crate::HandleKind::String),
                    2 => Some(crate::HandleKind::Object),
                    _ => None,
                };
                return self.new_box(&planes[..2 * bytes], kind).into();
            }
            REF_ATTACH => {
                if existing
                    .and_then(|q| q.references.as_ref())
                    .is_some_and(|refs| refs.contains_key(&raw_key))
                {
                    return a;
                }
                let mut container = existing
                    .map(|entry| (**entry).clone())
                    .unwrap_or_else(|| Container::empty(layout));
                let mut digest = self.container_digest(a as Handle);
                match &mut container.contents {
                    Contents::Sequence(sequence) if b >= sequence.len() as u64 => return a,
                    Contents::Associative(entries) if !entries.contains_key(&key) => {
                        // Binding a valid absent associative element by
                        // reference allocates it immediately (7.8.7).
                        digest = digest.wrapping_add(entry_hash(&key, default));
                        entries.insert(key, default);
                    }
                    _ => {}
                }
                self.has_queue_references = true;
                Arc::make_mut(container.references.get_or_insert_with(Default::default))
                    .insert(raw_key, c as Handle);
                return self
                    .publish_container_with_digest(container, true, Some(digest))
                    .into();
            }
            REF_INDEX => {
                return existing
                    .and_then(|q| q.references.as_ref())
                    .and_then(|refs| refs.iter().find(|(_, cell)| u64::from(**cell) == b))
                    .map_or(u64::MAX, |(index, _)| *index);
            }
            REF_REFRESH => {
                if let Some(cell) = existing
                    .and_then(|q| q.references.as_ref())
                    .and_then(|refs| refs.get(&raw_key))
                    .copied()
                {
                    self.refresh_reference(layout, cell, get());
                }
                return a;
            }
            EQUAL | CASE_EQUAL | MERGE => {
                // Decode the layout once for the entire comparison. A
                // single wide vector still needs no string or allocation.
                let wide;
                let fields;
                let header = (c >> 32) as u32;
                let records = if c == 0 {
                    None
                } else if header & ComparisonField::FIELD_LIST == 0 {
                    wide = [ComparisonField {
                        offset: 0,
                        width: c as u32,
                        kind: ComparisonKind::Logic,
                    }];
                    Some(Records {
                        depth: header,
                        fields: &wide,
                    })
                } else {
                    let Some(layout) = ComparisonField::decode(self.string(c as Handle)) else {
                        return 0;
                    };
                    fields = layout;
                    Some(Records {
                        depth: header & !ComparisonField::FIELD_LIST,
                        fields: &fields,
                    })
                };
                if op == MERGE {
                    return self.merge(a as Handle, b as Handle, layout, records).into();
                }
                return match self.equality(
                    a as Handle,
                    b as Handle,
                    op == CASE_EQUAL,
                    layout,
                    records,
                ) {
                    0 => 0,
                    1 => 1,
                    _ => 3,
                };
            }
            LEN => return existing.map_or(0, |v| v.len() as u64),
            GET => {
                return if c == 0 { get().value } else { default.value };
            }
            GET_MASK => {
                return if c == 0 { get().mask } else { default.mask };
            }
            EXISTS => {
                return existing.is_some_and(|entry| match &entry.contents {
                    Contents::Associative(v) => v.contains_key(&key),
                    _ => false,
                }) as u64;
            }
            WITH_DEFAULT => {
                let mut result = Container::empty(layout);
                result.default = Some(Element {
                    value: b & layout.bits(),
                    mask: c & layout.bits(),
                });
                return self.publish_container(result, true) as u64;
            }
            CLEAR => {
                let mut result = Container::empty(layout);
                result.default = existing.and_then(|entry| entry.default);
                return self.publish_container(result, true) as u64;
            }
            FIRST | LAST | NEXT | PREV | ITER_VALID => {
                let traversal = if op == ITER_VALID { c & 0xff } else { op };
                let found = existing.and_then(|entry| {
                    let Contents::Associative(v) = &entry.contents else {
                        return None;
                    };
                    match traversal {
                        FIRST => v.first_key(),
                        LAST => v.last_key(),
                        NEXT => v.next_key(&key),
                        _ => v.prev_key(&key),
                    }
                });
                if op == ITER_VALID {
                    if let Some(Key::String(key)) = &found
                        && c >> 8 != 0
                        && wildcard_key_width(key).is_some_and(|bits| bits > c >> 8)
                    {
                        return u64::MAX;
                    }
                    return found.is_some() as u64;
                }
                return match found {
                    Some(Key::Integer(k)) => {
                        k ^ if layout.0 & (1 << 44) != 0 {
                            1 << 63
                        } else {
                            0
                        }
                    }
                    Some(Key::String(k)) => self.intern(&k) as u64,
                    None => 0,
                };
            }
            SET_MASK => {
                let handle = a as Handle;
                let mask = c & layout.bits();
                let last = self
                    .last_set
                    .take()
                    .filter(|last| last.handle == handle && last.index == b);
                // A finished handle (including one returned directly by a no-op
                // SET, even if another SET subsequently overwrote `last_set`)
                // is already published and must never be mutated in place.
                if !self.unfinished_containers.contains(handle) {
                    let current =
                        self.containers
                            .get(&handle)
                            .and_then(|entry| match &entry.contents {
                                Contents::Sequence(v) => v.get(b as usize).copied(),
                                Contents::Associative(v) => v.get(&key).copied(),
                            });
                    let Some(before) = current else {
                        return handle as u64;
                    };
                    if before.mask == mask {
                        return handle as u64;
                    }
                    let after = Element {
                        value: before.value,
                        mask,
                    };
                    let fresh = match self.store_in_place_unchecked(handle, b, &key, after) {
                        Some(fresh) => {
                            self.last_set = None;
                            fresh
                        }
                        None => {
                            let mut result = self
                                .containers
                                .get(&handle)
                                .map(|entry| (**entry).clone())
                                .unwrap_or_else(|| Container::empty(layout));
                            let mut digest = self.container_digest(handle);
                            match &mut result.contents {
                                Contents::Sequence(v) => {
                                    if let Some(slot) = v.get_mut(b as usize) {
                                        let before = *slot;
                                        *slot = after;
                                        digest = digest.wrapping_add(sequence_change(
                                            b as usize, before, after,
                                        ));
                                    }
                                }
                                Contents::Associative(v) => {
                                    let before = v.insert(key.clone(), after);
                                    digest =
                                        digest.wrapping_add(entry_hash(&key, after)).wrapping_sub(
                                            before.map_or(0, |before| entry_hash(&key, before)),
                                        );
                                }
                            }
                            self.publish_container_with_digest(result, false, Some(digest))
                        }
                    };
                    let store = (handle, layout.0, key, after);
                    if let Some(&earlier) = self.store_results.get(&store)
                        && earlier != fresh
                        && (self.containers.contains_key(&earlier)
                            || self.superseded.contains_key(&earlier))
                    {
                        self.unfinished_containers.finish(fresh);
                        self.replace_container(fresh, earlier, Some(handle));
                        return earlier as u64;
                    }
                    let result = self.finish_container_from(fresh, Some(handle));
                    self.store_results.insert(store, result);
                    return result as u64;
                }
                let source = last.map(|last| last.source);
                // When SET just wrote `mask = 0` and SET_MASK also supplies
                // `mask = 0` (always true in two-state mode and for known
                // four-state values), skip re-traversing the container and
                // recomputing its digest.
                let stored = if mask == 0
                    && let Some(last) = last
                {
                    Some((last.written, last.len))
                } else {
                    let digest = self.container_digest(handle);
                    let mut stored = None;
                    if let Some(entry) = self.containers.get_mut(&handle) {
                        let entry = Arc::make_mut(entry);
                        let element = match &mut entry.contents {
                            Contents::Sequence(v) => v.get_mut(b as usize),
                            Contents::Associative(v) => v.get_mut(&key),
                        };
                        if let Some(element) = element {
                            let before = *element;
                            element.mask = mask;
                            let after = *element;
                            let change = match &entry.contents {
                                Contents::Sequence(_) => sequence_change(b as usize, before, after),
                                Contents::Associative(_) => {
                                    entry_hash(&key, after).wrapping_sub(entry_hash(&key, before))
                                }
                            };
                            self.container_digests
                                .insert(handle, digest.wrapping_add(change));
                            stored = Some((after, entry.len()));
                        }
                    }
                    stored
                };
                // A store that leaves its element as it was leaves the
                // container it was made from: the rest of its contents,
                // layout and default are that container's. One made in
                // place gives the container back.
                if let (Some(source), Some((after, _))) = (source, stored)
                    && let Some(superseded) = self.superseded.get(&source)
                    && superseded.newer == handle
                    && match &superseded.undo {
                        Undo::Entry(_, before) => *before == Some(after),
                        Undo::Element(_, before) => *before == after,
                    }
                {
                    self.unfinished_containers.finish(handle);
                    self.superseded.remove(&source);
                    self.container_digests.remove(&handle);
                    if let Some(container) = self.containers.remove(&handle) {
                        self.containers.insert(source, container);
                    }
                    return self.finish_container(source) as u64;
                }
                if let (Some(source), Some((after, len))) = (source, stored)
                    && let Some(original) = self.containers.get(&source)
                    && original.len() == len
                    && match &original.contents {
                        Contents::Sequence(v) => v.get(b as usize),
                        Contents::Associative(v) => v.get(&key),
                    } == Some(&after)
                {
                    self.unfinished_containers.finish(handle);
                    self.containers.remove(&handle);
                    self.container_digests.remove(&handle);
                    return self.finish_container(source) as u64;
                }
                // The same store into the same container gave this result
                // before: a container that another array made the same
                // stores into, as two memories loaded from one file are,
                // is that one, which no comparison of contents needs to find.
                if let (Some(source), Some((after, _))) = (source, stored) {
                    let store = (source, layout.0, key, after);
                    if let Some(&earlier) = self.store_results.get(&store)
                        && earlier != handle
                        && (self.containers.contains_key(&earlier)
                            || self.superseded.contains_key(&earlier))
                    {
                        self.unfinished_containers.finish(handle);
                        self.replace_container(handle, earlier, Some(source));
                        return earlier as u64;
                    }
                    let result = self.finish_container_from(handle, Some(source));
                    self.store_results.insert(store, result);
                    return result as u64;
                }
                return self.finish_container_from(handle, source) as u64;
            }
            // A dynamic array slice has constant size, even when the
            // source is unallocated. Fill invalid indices with the
            // default element for this type (7.4.5, Table 7-1).
            INDEXED_SLICE | REVERSED_SLICE if layout.kind() == 0 => {
                let span = c as i64;
                let length = span.unsigned_abs();
                if length > MAX_SEQUENCE_LENGTH {
                    self.record_fault(Fault::ContainerAllocationLimit);
                    return 0;
                }
                let mut result = Container::empty(layout);
                let Contents::Sequence(dst) = &mut result.contents else {
                    return 0;
                };
                let source = existing.and_then(|container| match &container.contents {
                    Contents::Sequence(values) => Some(values),
                    _ => None,
                });
                let first = (b as i64).saturating_add((span + 1).min(0));
                for slot in 0..length {
                    let offset = if op == REVERSED_SLICE {
                        length - 1 - slot
                    } else {
                        slot
                    };
                    let index = first.saturating_add(offset as i64);
                    let element = source.and_then(|src| src.get(usize::try_from(index).ok()?));
                    dst.push_back(element.copied().unwrap_or_else(|| layout.default()));
                }
                return self.publish_value_copy(result) as u64;
            }
            SLICE | INDEXED_SLICE => {
                let mut result = Container::empty(layout);
                if let Contents::Sequence(dst) = &mut result.contents
                    && let Some(Container {
                        contents: Contents::Sequence(src),
                        ..
                    }) = existing.map(AsRef::as_ref)
                {
                    let (base, span) = (b as i64, c as i64);
                    let (lo, hi) = if op == SLICE {
                        (base, span)
                    } else if span < 0 {
                        (base.saturating_add(span + 1), base)
                    } else {
                        (base, base.saturating_add(span - 1))
                    };
                    let lo = lo.clamp(0, src.len() as i64) as usize;
                    let hi = hi.min(src.len() as i64 - 1);
                    if hi >= 0 && lo <= hi as usize {
                        dst.extend(
                            src.iter()
                                .skip(lo)
                                .take(hi as usize - lo + 1)
                                .copied()
                                .take(layout.capacity()),
                        );
                    }
                }
                return self.publish_value_copy(result) as u64;
            }
            CONVERT_ELEMENTS => {
                let Some(source) = existing else { return 0 };
                let Contents::Sequence(values) = &source.contents else {
                    return 0;
                };
                let src = Layout(source.layout);
                let mut result = Container::empty(layout);
                if let Contents::Sequence(out) = &mut result.contents {
                    let signed = b & 1 != 0;
                    if b >> 1 == 0 && c == 0 {
                        out.extend(
                            values
                                .iter()
                                .take(layout.capacity())
                                .map(|&v| layout.convert_element(src, signed, v)),
                        );
                    } else {
                        let from = conversion::Numeric::new(src, b >> 1);
                        let to = conversion::Numeric::new(layout, c);
                        // Clone the persistent vector so that creating records
                        // can mutate the heap without borrowing the source.
                        let items = values.clone();
                        out.extend(
                            items
                                .iter()
                                .take(layout.capacity())
                                .map(|&v| from.assign(self, v, signed, &to)),
                        );
                    }
                }
                return self.publish_container(result, true).into();
            }
            CONCAT => {
                let mut result = Container::empty(layout);
                let Contents::Sequence(v) = &mut result.contents else {
                    return 0;
                };
                for source in [a, b] {
                    if let Some(Container {
                        contents: Contents::Sequence(source),
                        ..
                    }) = self.containers.get(&(source as Handle)).map(AsRef::as_ref)
                    {
                        if v.len() + source.len() > 1 << 24 {
                            self.record_fault(Fault::ContainerAllocationLimit);
                            return 0;
                        }
                        v.extend(source.iter().copied());
                    }
                }
                v.truncate(layout.capacity());
                return self.publish_value_copy(result) as u64;
            }
            NEW => {
                // Bound allocation before converting to usize or reserving.
                if (a as i64) < 0 {
                    self.record_fault(Fault::NegativeArraySize);
                    return 0;
                }
                if a > MAX_SEQUENCE_LENGTH {
                    self.record_fault(Fault::ContainerAllocationLimit);
                    return 0;
                }
                let mut result = Container::empty(layout);
                let Contents::Sequence(v) = &mut result.contents else {
                    return 0;
                };
                let source = match self.containers.get(&(b as Handle)).map(AsRef::as_ref) {
                    Some(Container {
                        contents: Contents::Sequence(source),
                        default,
                        ..
                    }) => Some((source, *default)),
                    _ => None,
                };
                // The elements past the source take its default element: a
                // sequence [`WITH_DEFAULT`] makes `new[n]('{default: v}`)
                // (IEEE 1800-2023 7.5.1, 10.9.1); other elements take the
                // default of their type (Table 7-1).
                let fill = source
                    .and_then(|(_, default)| default)
                    .unwrap_or_else(|| layout.default());
                v.extend(std::iter::repeat_n(
                    fill,
                    (a as usize).min(layout.capacity()),
                ));
                if let Some((source, _)) = source {
                    for (dst, src) in v.iter_mut().zip(source) {
                        *dst = *src;
                    }
                }
                return self.publish_value_copy(result) as u64;
            }
            _ => {}
        }
        let mut result = existing
            .map(|entry| (**entry).clone())
            .unwrap_or_else(|| Container::empty(layout));
        let value = Element {
            value: c & layout.bits(),
            mask: 0,
        };
        // A store keeps the digest of the contents up to date from the
        // source's; the other operations visit every element anyway, and
        // the digest is computed when the result is finished.
        let mut digest = matches!(op, SET | INSERT | DELETE | SWAP_NEXT)
            .then(|| self.container_digest(a as Handle));
        let mut update = |change: &dyn Fn(u64) -> Option<u64>| {
            digest = digest.and_then(change);
        };
        match &mut result.contents {
            Contents::Sequence(v) => {
                let Ok(index) = usize::try_from(b) else {
                    return a;
                };
                // Ordering methods do not resize the array (IEEE 1800-2023
                // 7.5.1, 7.12.2, 13.5.2). Keep references to dynamic array
                // positions out of the remapping of queue elements (7.10.3).
                let positions = if reorders_dynamic_array(op, layout) {
                    result.references.take()
                } else {
                    None
                };
                match op {
                    SWAP_NEXT => {
                        if index >= v.len().saturating_sub(1) {
                            return a;
                        }
                        let (left, right) = (v[index], v[index + 1]);
                        update(&|d| {
                            Some(
                                d.wrapping_add(sequence_change(index, left, right))
                                    .wrapping_add(sequence_change(index + 1, right, left)),
                            )
                        });
                        v.swap(index, index + 1);
                        swap_references(&mut result.references, index, index + 1);
                    }
                    REVERSE => {
                        remap_references(&mut result.references, |i| Some(v.len() - 1 - i));
                        *v = v.iter().rev().copied().collect();
                    }
                    SHUFFLE => {
                        // Fisher-Yates with unbiased bounded draws from SplitMix64.
                        let mut state = b;
                        let mut next = || {
                            state = state.wrapping_add(0x9e3779b97f4a7c15);
                            let mut word = state;
                            word = (word ^ (word >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
                            word = (word ^ (word >> 27)).wrapping_mul(0x94d049bb133111eb);
                            word ^ (word >> 31)
                        };
                        let mut values: Vec<_> = v.iter().copied().collect();
                        for i in (1..values.len()).rev() {
                            let bound = (i + 1) as u64;
                            let threshold = bound.wrapping_neg() % bound;
                            let j = loop {
                                let word = next();
                                if word >= threshold {
                                    break (word % bound) as usize;
                                }
                            };
                            values.swap(i, j);
                            swap_references(&mut result.references, i, j);
                        }
                        *v = values.into_iter().collect();
                    }
                    SORT | RSORT => {
                        let strings = (layout.0 >> 8) & 3 == 1;
                        let sign = if b != 0 && !strings {
                            1 << ((layout.0 & 127) - 1)
                        } else {
                            0
                        };
                        let compare = |left: &Element, right: &Element| {
                            let order = if layout.0 & REAL_ELEMENTS != 0 {
                                layout
                                    .real_value(left.value)
                                    .partial_cmp(&layout.real_value(right.value))
                                    .expect("only ordered real values are sorted")
                            } else if strings {
                                self.string(left.value as Handle)
                                    .cmp(self.string(right.value as Handle))
                            } else {
                                (left.value ^ sign).cmp(&(right.value ^ sign))
                            };
                            if op == RSORT { order.reverse() } else { order }
                        };
                        let mut values: Vec<_> = v.iter().copied().collect();
                        // X/Z comparisons yield X (11.4.4). Preserve those
                        // elements and sort the fully known runs between them;
                        // Rust's sort requires a total comparison within a run.
                        for known in values.split_mut(|value| {
                            value.mask != 0
                                || layout.0 & REAL_ELEMENTS != 0
                                    && layout.real_value(value.value).is_nan()
                        }) {
                            known.sort_by(&compare);
                        }
                        if result.references.is_some() {
                            // The sort is stable, including elements whose keys compare equal.
                            let mut positions = fxhash::FxHashMap::<
                                Element,
                                std::collections::VecDeque<usize>,
                            >::default();
                            for (i, &element) in values.iter().enumerate() {
                                positions.entry(element).or_default().push_back(i);
                            }
                            let destinations: Vec<_> = v
                                .iter()
                                .map(|e| positions.get_mut(e).unwrap().pop_front().unwrap())
                                .collect();
                            remap_references(&mut result.references, |i| Some(destinations[i]));
                        }
                        *v = values.into_iter().collect();
                    }
                    SET if index < v.len() => {
                        let before = std::mem::replace(&mut v[index], value);
                        update(&|d| Some(d.wrapping_add(sequence_change(index, before, value))));
                    }
                    SET if layout.kind() == 1 && index == v.len() && index < layout.capacity() => {
                        v.push_back(value);
                        update(&|d| {
                            Some(d.wrapping_add(element_hash(value).wrapping_mul(weight(index))))
                        });
                    }
                    INSERT if index <= v.len() && index < layout.capacity() => {
                        let len = v.len();
                        remap_references(&mut result.references, |i| {
                            let position = if i >= index { i + 1 } else { i };
                            (position < layout.capacity()).then_some(position)
                        });
                        v.insert(index, value);
                        // At the end the others keep their indices; at the
                        // front each moves one up. Elsewhere the digest is
                        // computed again.
                        if index == len {
                            update(&|d| {
                                Some(
                                    d.wrapping_add(element_hash(value).wrapping_mul(weight(index))),
                                )
                            });
                        } else if index == 0 {
                            update(&|d| {
                                Some(d.wrapping_mul(BASE).wrapping_add(element_hash(value)))
                            });
                        } else {
                            update(&|_| None);
                        }
                        if v.len() > layout.capacity() {
                            let last = v.len() - 1;
                            if let Some(dropped) = v.pop_back() {
                                update(&|d| {
                                    Some(d.wrapping_sub(
                                        element_hash(dropped).wrapping_mul(weight(last)),
                                    ))
                                });
                            }
                        }
                    }
                    DELETE if index < v.len() => {
                        let last = v.len() - 1;
                        remap_references(&mut result.references, |i| match i.cmp(&index) {
                            std::cmp::Ordering::Equal => None,
                            std::cmp::Ordering::Less => Some(i),
                            std::cmp::Ordering::Greater => Some(i - 1),
                        });
                        let removed = v.remove(index);
                        if index == last {
                            update(&|d| {
                                Some(d.wrapping_sub(
                                    element_hash(removed).wrapping_mul(weight(index)),
                                ))
                            });
                        } else if index == 0 {
                            update(&|d| {
                                Some(
                                    d.wrapping_sub(element_hash(removed))
                                        .wrapping_mul(BASE_INVERSE),
                                )
                            });
                        } else {
                            update(&|_| None);
                        }
                    }
                    _ => return a,
                }
                if let Some(cells) = positions {
                    // A projected sort issues one swap at a time.
                    let changed = if op == SWAP_NEXT {
                        index..index + 2
                    } else {
                        0..v.len()
                    };
                    for (&i, &cell) in cells.range(changed.start as u64..changed.end as u64) {
                        self.refresh_reference(layout, cell, v[i as usize]);
                    }
                    result.references = Some(cells);
                }
            }
            Contents::Associative(v) => match op {
                SET => {
                    let added = entry_hash(&key, value);
                    let replaced = v
                        .insert(key.clone(), value)
                        .map(|before| entry_hash(&key, before));
                    update(&|d| Some(d.wrapping_add(added).wrapping_sub(replaced.unwrap_or(0))));
                }
                DELETE => {
                    let Some(removed) = v.remove(&key) else {
                        return a;
                    };
                    if let Some(cells) = &mut result.references {
                        Arc::make_mut(cells).remove(&raw_key);
                        if cells.is_empty() {
                            result.references = None;
                        }
                    }
                    let removed = entry_hash(&key, removed);
                    update(&|d| Some(d.wrapping_sub(removed)));
                }
                _ => return a,
            },
        }
        let complete = !matches!(op, SET | INSERT);
        let len = result.len();
        let key_digest = (op == SET)
            .then(|| digest.map(|d| result.key_digest(d)))
            .flatten();
        let handle = self.publish_container_with_digest(result, complete, digest);
        if op == SET && handle != 0 {
            self.last_set = Some(LastSet {
                handle,
                source: a as Handle,
                index: b,
                written: value,
                len,
                key_digest,
            });
        }
        handle as u64
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ops::encode;
    fn call(heap: &mut Heap, op: u64, p: u64, a: u64, b: u64, c: u64) -> u64 {
        heap.call(encode(op, p), a, b, c)
    }

    #[test]
    fn associative_references_allocate_and_detach_even_at_an_all_ones_key() {
        let mut heap = Heap::new();
        let p = parameter(8, false, 0, 2, 0, false, false, false);
        let key = u64::MAX;
        let initial = call(&mut heap, WITH_DEFAULT, p, 0, 0x11, 0x80);
        let cell = call(&mut heap, REF_CELL, p, initial, key, 0);
        let array = call(&mut heap, REF_ATTACH, p, initial, key, cell);
        assert_eq!(call(&mut heap, LEN, p, array, 0, 0), 1);
        assert_eq!(call(&mut heap, GET, p, array, key, 0), 0x11);
        assert_eq!(call(&mut heap, GET_MASK, p, array, key, 0), 0x80);
        assert_eq!(call(&mut heap, REF_CELL, p, array, key, 0), cell);
        let copy = call(&mut heap, REF_VALUE, 0, array, 0, 0);
        assert_eq!(call(&mut heap, REF_COMMIT, p, copy, cell, 0), copy);
        heap.store(cell as Handle, 0, 2, 0xeecb);
        let written = call(&mut heap, REF_COMMIT, p, array, cell, 0);
        assert_eq!(call(&mut heap, GET, p, written, key, 0), 0x34);
        assert_eq!(call(&mut heap, GET_MASK, p, written, key, 0), 0x11);
        let removed = call(&mut heap, DELETE, p, written, key, 0);
        let added = call(&mut heap, SET, p, removed, key, 12);
        let added = call(&mut heap, SET_MASK, p, added, key, 0);
        assert_eq!(call(&mut heap, REF_COMMIT, p, added, cell, 0), added);
        assert_eq!(call(&mut heap, GET, p, added, key, 0), 12);
    }

    #[test]
    fn associative_reference_keeps_its_string_key_and_cell_across_collection() {
        let mut heap = Heap::new();
        let p = parameter(32, true, 0, 2, 0, false, true, false);
        let key = u64::from(heap.intern(b"key"));
        let cell = call(&mut heap, REF_CELL, p, 0, key, 0);
        let array = call(&mut heap, REF_ATTACH, p, 0, key, cell);
        heap.collect([Root::object(array as Handle)]);
        assert_eq!(heap.string(key as Handle), b"key");
        heap.store(cell as Handle, 0, 4, 42);
        let written = call(&mut heap, REF_COMMIT, p, array, cell, 0);
        assert_eq!(call(&mut heap, GET, p, written, key, 0), 42);
        assert_eq!(call(&mut heap, LEN, p, written, 0, 0), 1);
        let empty = u64::from(heap.intern(b""));
        let cell = call(&mut heap, REF_CELL, p, written, empty, 0);
        let array = call(&mut heap, REF_ATTACH, p, written, empty, cell);
        assert_eq!(call(&mut heap, REF_CELL, p, array, 0, 0), cell);
        let removed = call(&mut heap, DELETE, p, array, 0, 0);
        assert_eq!(call(&mut heap, REF_COMMIT, p, removed, cell, 0), removed);
    }

    #[test]
    fn dynamic_array_reordering_refreshes_both_planes_at_the_captured_index() {
        let mut heap = Heap::new();
        let p = parameter(8, false, 0, 0, 0, false, false, false);
        let queue = parameter(8, false, 0, 1, 0, false, false, false);
        for op in [REVERSE, SORT, RSORT, SHUFFLE, SWAP_NEXT] {
            assert!(!is_container_value_op(encode(op, p)));
            assert!(is_container_value_op(encode(op, queue)));
        }
        let array = call(&mut heap, NEW, p, 2, 0, 0);
        let array = call(&mut heap, SET, p, array, 1, 0xaa);
        let array = call(&mut heap, SET_MASK, p, array, 1, 0xc3);
        let cell = call(&mut heap, REF_CELL, p, array, 0, 0);
        let array = call(&mut heap, REF_ATTACH, p, array, 0, cell);
        let reversed = call(&mut heap, REVERSE, p, array, 0, 0);
        assert_eq!(call(&mut heap, REF_INDEX, p, reversed, cell, 0), 0);
        // Four-state fields hold the complements of the value and mask.
        assert_eq!(heap.load(cell as Handle, 0, 2), 0x3c55);
    }

    #[test]
    fn captured_cells_follow_sort_shuffle_and_bounded_queue_operations() {
        let mut heap = Heap::new();
        let p = parameter(8, true, 0, 1, 3, false, false, false);
        let mut queue = call(&mut heap, NEW, p, 3, 0, 0);
        for (i, value) in [5, 9, 3].into_iter().enumerate() {
            queue = call(&mut heap, SET, p, queue, i as u64, value);
            queue = call(&mut heap, SET_MASK, p, queue, i as u64, 0);
        }
        let cell = call(&mut heap, REF_CELL, p, queue, 1, 0);
        let captured = call(&mut heap, REF_ATTACH, p, queue, 1, cell);
        assert_eq!(call(&mut heap, REF_VALUE, 0, captured, 0, 0), queue);
        assert_eq!(call(&mut heap, REF_CELL, p, captured, 1, 0), cell);
        let shuffled = call(&mut heap, SHUFFLE, p, captured, 321, 0);
        let index = call(&mut heap, REF_INDEX, p, shuffled, cell, 0);
        assert_eq!(call(&mut heap, GET, p, shuffled, index, 0), 9);
        let sorted = call(&mut heap, SORT, p, shuffled, 0, 0);
        assert_eq!(call(&mut heap, REF_INDEX, p, sorted, cell, 0), 2);
        let shifted = call(&mut heap, INSERT, p, sorted, 0, 12);
        assert_eq!(call(&mut heap, REF_INDEX, p, shifted, cell, 0), u64::MAX);
    }
    #[test]
    fn projecting_associative_values_preserves_keys_and_copies_the_default() {
        let mut heap = Heap::new();
        let queue = parameter(32, true, 0, 1, 0, false, false, false);
        let associative = parameter(32, true, 2, 2, 0, false, false, true);
        let row = call(&mut heap, NEW, queue, 1, 0, 0);
        let cell = call(&mut heap, REF_CELL, queue, row, 0, 0);
        let captured = call(&mut heap, REF_ATTACH, queue, row, 0, cell);
        let mut map = call(&mut heap, WITH_DEFAULT, associative, 0, captured, 0);
        map = call(&mut heap, SET, associative, map, cell, captured);
        map = call(&mut heap, SET_MASK, associative, map, cell, 0);
        let copy = call(&mut heap, REF_VALUE, 0, map, 0, 0);
        assert_eq!(call(&mut heap, EXISTS, associative, copy, cell, 0), 1);
        assert_eq!(call(&mut heap, GET, associative, copy, cell, 0), row);
        assert_eq!(call(&mut heap, GET, associative, copy, 0, 0), row);
        assert_eq!(call(&mut heap, GET, associative, map, cell, 0), captured);
    }

    #[test]
    fn bound_keeps_nested_queues_to_the_capacity_of_the_layout() {
        let mut heap = Heap::new();
        let inner = parameter(8, true, 0, 1, 0, false, false, false);
        let bounded = parameter(8, true, 0, 1, 2, false, false, false);
        let outer = parameter(32, true, 2, 1, 0, false, false, false);
        let queue = |heap: &mut Heap, values: &[u64]| {
            let mut handle = call(heap, NEW, inner, values.len() as u64, 0, 0);
            for (index, value) in values.iter().enumerate() {
                handle = call(heap, SET, inner, handle, index as u64, *value);
            }
            handle
        };
        let long = queue(&mut heap, &[1, 2, 3]);
        let short = queue(&mut heap, &[4]);
        let mut source = call(&mut heap, NEW, outer, 2, 0, 0);
        source = call(&mut heap, SET, outer, source, 0, long);
        source = call(&mut heap, SET, outer, source, 1, short);
        let result = call(&mut heap, BOUND, bounded, source, 1, 0);
        let first = call(&mut heap, GET, outer, result, 0, 0);
        assert_eq!(call(&mut heap, LEN, bounded, first, 0, 0), 2);
        assert_eq!(call(&mut heap, GET, bounded, first, 1, 0), 2);
        let second = call(&mut heap, GET, outer, result, 1, 0);
        assert_eq!(call(&mut heap, LEN, bounded, second, 0, 0), 1);
        // The source keeps its elements; a bound that changes nothing keeps
        // the container.
        assert_eq!(call(&mut heap, LEN, inner, long, 0, 0), 3);
        assert_eq!(call(&mut heap, BOUND, bounded, result, 1, 0), result);
        // An associative array's default is a value of its elements.
        let map = parameter(32, true, 2, 2, 0, false, false, false);
        let with_default = call(&mut heap, WITH_DEFAULT, map, 0, long, 0);
        let rebound = call(&mut heap, BOUND, bounded, with_default, 1, 0);
        let default = call(&mut heap, GET, map, rebound, 7, 0);
        assert_eq!(call(&mut heap, LEN, bounded, default, 0, 0), 2);
    }

    #[test]
    fn new_fills_the_elements_past_a_sequence_source_with_its_default() {
        let mut heap = Heap::new();
        let dynamic = parameter(8, false, 0, 0, 0, false, false, false);
        let filler = call(&mut heap, WITH_DEFAULT, dynamic, 0, 0x5a, 0b0011);
        let filled = call(&mut heap, NEW, dynamic, 3, filler, 0);
        assert_eq!(call(&mut heap, LEN, dynamic, filled, 0, 0), 3);
        for index in 0..3 {
            assert_eq!(call(&mut heap, GET, dynamic, filled, index, 0), 0x5a);
            assert_eq!(call(&mut heap, GET_MASK, dynamic, filled, index, 0), 0b0011);
        }
        // A source without a default fills with the type's default.
        let plain = call(&mut heap, NEW, dynamic, 1, 0, 0);
        let plain = call(&mut heap, SET, dynamic, plain, 0, 7);
        let grown = call(&mut heap, NEW, dynamic, 2, plain, 0);
        assert_eq!(call(&mut heap, GET, dynamic, grown, 0, 0), 7);
        let fresh = call(&mut heap, NEW, dynamic, 1, 0, 0);
        for op in [GET, GET_MASK] {
            assert_eq!(
                call(&mut heap, op, dynamic, grown, 1, 0),
                call(&mut heap, op, dynamic, fresh, 0, 0)
            );
        }
        let empty = call(&mut heap, NEW, dynamic, 0, filler, 0);
        assert_eq!(call(&mut heap, LEN, dynamic, empty, 0, 0), 0);
    }

    #[test]
    fn merge_takes_equal_operands_and_combines_sequences_of_one_size() {
        let mut heap = Heap::new();
        let four = parameter(4, false, 0, 1, 0, false, false, false);
        let queue = |heap: &mut Heap, values: &[u64]| {
            let mut handle = call(heap, NEW, four, values.len() as u64, 0, 0);
            for (index, value) in values.iter().enumerate() {
                handle = call(heap, SET, four, handle, index as u64, *value);
                handle = call(heap, SET_MASK, four, handle, index as u64, 0);
            }
            handle
        };
        let a = queue(&mut heap, &[1, 2]);
        let b = queue(&mut heap, &[1, 3]);
        assert_eq!(call(&mut heap, MERGE, four, a, a, 0), a);
        let merged = call(&mut heap, MERGE, four, a, b, 0);
        assert_eq!(call(&mut heap, GET, four, merged, 0, 0), 1);
        assert_eq!(call(&mut heap, GET_MASK, four, merged, 0, 0), 0);
        // A four-state element that differs takes X (Table 7-1).
        assert_eq!(call(&mut heap, GET_MASK, four, merged, 1, 0), 0b1111);
        let short = queue(&mut heap, &[1]);
        assert_eq!(call(&mut heap, MERGE, four, a, short, 0), 0);
    }

    #[test]
    fn record_comparisons_use_declared_bits_and_numeric_values() {
        let mut heap = Heap::new();
        let layout = parameter(32, true, 2, 1, 0, false, false, false);
        let fields = [
            ComparisonField {
                offset: 0,
                width: 3,
                kind: ComparisonKind::Logic,
            },
            ComparisonField {
                offset: 4,
                width: 32,
                kind: ComparisonKind::Shortreal,
            },
            ComparisonField {
                offset: 8,
                width: 128,
                kind: ComparisonKind::Real,
            },
        ];
        let descriptor = ComparisonField::encode(fields.into_iter());
        let handle = heap.intern(descriptor.as_bytes());
        let records = u64::from(ComparisonField::header(0)) << 32 | u64::from(handle);
        let array = |heap: &mut Heap, record: Handle| {
            let arr = call(heap, NEW, layout, 1, 0, 0);
            call(heap, SET, layout, arr, 0, u64::from(record))
        };
        // A missing record reads as X and positive zeroes. Only padding
        // and the sign bits of the zeroes differ in the explicit record.
        let a = array(&mut heap, 0);
        let mut bytes = [0; 24];
        bytes[1] = 0xf8;
        bytes[3] = 0xff;
        bytes[4..8].copy_from_slice(&(-0.0_f32).to_le_bytes());
        bytes[16..].copy_from_slice(&(-0.0_f64).to_le_bytes());
        let value = heap.new_box(&bytes, None);
        let b = array(&mut heap, value);
        assert_eq!(call(&mut heap, EQUAL, layout, a, b, records), 3);
        assert_eq!(call(&mut heap, CASE_EQUAL, layout, a, b, records), 1);
        // The second double decides both comparisons even for the same
        // container handle and an unknown first field.
        bytes[16..].copy_from_slice(&f64::NAN.to_le_bytes());
        let value = heap.new_box(&bytes, None);
        let c = array(&mut heap, value);
        assert_eq!(call(&mut heap, EQUAL, layout, c, c, records), 0);
        assert_eq!(call(&mut heap, CASE_EQUAL, layout, c, c, records), 0);
        // Neither an unknown comparison nor a NaN keeps the element,
        // even when both branches refer to exactly the same box.
        for both in [b, c] {
            let merged = call(&mut heap, MERGE, layout, both, both, records);
            assert_eq!(call(&mut heap, GET, layout, merged, 0, 0), 0);
        }
    }

    #[test]
    fn nested_containers_compare_and_merge_by_their_elements() {
        let mut heap = Heap::new();
        let inner = parameter(4, false, 0, 1, 0, false, false, false);
        let outer = parameter(32, true, 2, 1, 0, false, false, false);
        let queue = |heap: &mut Heap, layout: u64, values: &[(u64, u64)]| {
            let mut handle = call(heap, NEW, layout, values.len() as u64, 0, 0);
            for (index, &(value, mask)) in values.iter().enumerate() {
                handle = call(heap, SET, layout, handle, index as u64, value);
                handle = call(heap, SET_MASK, layout, handle, index as u64, mask);
            }
            handle
        };
        // 4'b1x00 in one inner queue, which both outer queues hold.
        let unknown = queue(&mut heap, inner, &[(0b1000, 0b0100)]);
        let a = queue(&mut heap, outer, &[(unknown, 0)]);
        let b = queue(&mut heap, outer, &[(unknown, 0)]);
        assert_eq!(call(&mut heap, EQUAL, outer, a, b, 0), 3);
        assert_eq!(call(&mut heap, CASE_EQUAL, outer, a, b, 0), 1);
        // The inner queues are not logically equal: the merged element is
        // the default of a queue, an empty one (11.4.11, Table 7-1).
        let merged = call(&mut heap, MERGE, outer, a, b, 0);
        assert_ne!(merged, a);
        assert_eq!(call(&mut heap, LEN, outer, merged, 0, 0), 1);
        assert_eq!(call(&mut heap, GET, outer, merged, 0, 0), 0);
        // Known inner queues compare by value, not by handle.
        let one = queue(&mut heap, inner, &[(1, 0)]);
        let other = queue(&mut heap, inner, &[(1, 0), (2, 0)]);
        let c = queue(&mut heap, outer, &[(one, 0)]);
        let d = queue(&mut heap, outer, &[(other, 0)]);
        assert_eq!(call(&mut heap, EQUAL, outer, c, c, 0), 1);
        assert_eq!(call(&mut heap, EQUAL, outer, c, d, 0), 0);
        assert_eq!(call(&mut heap, MERGE, outer, c, c, 0), c);
        let empty = queue(&mut heap, outer, &[(0, 0)]);
        assert_eq!(call(&mut heap, EQUAL, outer, empty, c, 0), 0);
    }

    #[test]
    fn associative_defaults_survive_updates_and_clear_without_creating_entries() {
        let mut heap = Heap::new();
        let p = parameter(4, false, 0, 2, 0, false, false, false);
        let original = call(&mut heap, WITH_DEFAULT, p, 0, 0b1001, 0b0011);
        assert_ne!(original, 0);
        assert_eq!(
            call(&mut heap, WITH_DEFAULT, p, 0, 0b1001, 0b0011),
            original
        );
        assert_eq!(call(&mut heap, LEN, p, original, 0, 0), 0);
        assert_eq!(call(&mut heap, EXISTS, p, original, 7, 0), 0);
        assert_eq!(call(&mut heap, ITER_VALID, p, original, 0, FIRST), 0);
        assert_eq!(call(&mut heap, GET, p, original, 7, 0), 0b1001);
        assert_eq!(call(&mut heap, GET_MASK, p, original, 7, 1), 0b0011);
        let changed = call(&mut heap, SET, p, original, 7, 5);
        let changed = call(&mut heap, SET_MASK, p, changed, 7, 0);
        assert_eq!(call(&mut heap, GET, p, changed, 7, 0), 5);
        assert_eq!(call(&mut heap, GET, p, changed, 8, 0), 0b1001);
        assert_eq!(call(&mut heap, DELETE, p, changed, 7, 0), original);
        assert_eq!(call(&mut heap, CLEAR, p, changed, 0, 0), original);
        assert_eq!(call(&mut heap, GET, p, original, 7, 0), 0b1001);
        let container = heap.container(original as Handle).unwrap();
        let data = serde_json::to_string(container.as_ref()).unwrap();
        let restored: Container = serde_json::from_str(&data).unwrap();
        assert_eq!(restored, *container);
        // Existing serialized containers have no explicit default field.
        let mut data: serde_json::Value = serde_json::from_str(&data).unwrap();
        data.as_object_mut().unwrap().remove("default");
        let restored: Container = serde_json::from_value(data).unwrap();
        assert!(restored.default.is_none());
    }

    #[test]
    fn empty_associative_defaults_keep_string_and_nested_container_roots_alive() {
        let mut heap = Heap::new();
        let text = heap.intern(b"captured default");
        let strings = parameter(32, true, 1, 2, 0, false, false, false);
        let inner = call(&mut heap, WITH_DEFAULT, strings, 0, text as u64, 0);
        let objects = parameter(32, true, 2, 2, 0, false, false, false);
        let outer = call(&mut heap, WITH_DEFAULT, objects, 0, inner, 0);
        heap.collect([Root::object(outer as Handle)]);
        assert_eq!(call(&mut heap, GET, objects, outer, 7, 0), inner);
        let read = call(&mut heap, GET, strings, inner, 8, 0);
        assert_eq!(heap.string(read as Handle), b"captured default");
        assert_eq!(heap.containers.len(), 2);
        heap.collect([]);
        assert!(heap.containers.is_empty());
    }

    #[test]
    fn shuffle_preserves_payload_mask_pairs_and_is_seeded_without_changing_the_source() {
        let mut heap = Heap::new();
        let p = parameter(8, false, 0, 1, 0, false, false, false);
        let mut source = call(&mut heap, NEW, p, 8, 0, 0);
        let mut expected = Vec::new();
        for i in 0..8 {
            source = call(&mut heap, SET, p, source, i, i);
            source = call(&mut heap, SET_MASK, p, source, i, i % 3);
            expected.push((i, i % 3));
        }
        let mut permutations = fxhash::FxHashSet::default();
        for seed in 0..32 {
            let shuffled = call(&mut heap, SHUFFLE, p, source, seed, 0);
            assert_eq!(call(&mut heap, SHUFFLE, p, source, seed, 0), shuffled);
            assert_eq!(call(&mut heap, LEN, p, shuffled, 0, 0), 8);
            let mut values = (0..8)
                .map(|i| {
                    (
                        call(&mut heap, GET, p, shuffled, i, 0),
                        call(&mut heap, GET_MASK, p, shuffled, i, 0),
                    )
                })
                .collect::<Vec<_>>();
            permutations.insert(values.clone());
            values.sort_unstable();
            assert_eq!(values, expected);
        }
        assert!(permutations.len() > 1);
        for &(value, mask) in &expected {
            assert_eq!(call(&mut heap, GET, p, source, value, 0), value);
            assert_eq!(call(&mut heap, GET_MASK, p, source, value, 0), mask);
        }
        assert_eq!(call(&mut heap, SHUFFLE, p, 0, 17, 0), 0);
    }

    #[test]
    fn retained_updates_share_storage_and_preserve_snapshots() {
        // No collection: model all the intermediate handles of one time slot.
        // Count distinct element addresses, not logical lengths (which count
        // shared nodes repeatedly). A full copy per update exceeds this bound.
        for kind in [1, 2] {
            let mut heap = Heap::new();
            let p = parameter(32, false, 0, kind, 0, false, false, false);
            let mut handle = 0;
            let mut snapshots = Vec::new();
            for i in 0..1024 {
                handle = call(
                    &mut heap,
                    if kind == 1 { INSERT } else { SET },
                    p,
                    handle,
                    i,
                    i,
                );
                handle = call(&mut heap, SET_MASK, p, handle, i, i & 1);
                snapshots.push(handle);
            }
            let mut addresses = fxhash::FxHashSet::default();
            for (i, &handle) in snapshots.iter().enumerate() {
                assert_eq!(call(&mut heap, LEN, p, handle, 0, 0), i as u64 + 1);
                assert_eq!(call(&mut heap, GET, p, handle, i as u64, 0), i as u64);
                assert_eq!(
                    call(&mut heap, GET_MASK, p, handle, i as u64, 0),
                    i as u64 & 1
                );
                match &heap.containers[&(handle as Handle)].contents {
                    Contents::Sequence(v) => {
                        addresses.extend(v.iter().map(|e| e as *const Element))
                    }
                    Contents::Associative(v) => {
                        addresses.extend(v.values().map(|e| e as *const Element))
                    }
                }
            }
            assert!(
                addresses.len() < 1024 * 256,
                "{} distinct elements",
                addresses.len()
            );
            let original = heap.containers[&(handle as Handle)].clone();
            if kind == 1 {
                let json = serde_json::to_string(original.as_ref()).unwrap();
                let restored: Container = serde_json::from_str(&json).unwrap();
                assert_eq!(*original, restored);
            }
            heap.collect([Root::object(handle as Handle)]);
            assert_eq!(heap.containers.len(), 1);
        }
    }

    /// Stores, inserts and deletes keep the digest of the contents up to
    /// date (each finish checks it against the contents), and equal
    /// contents still have one handle: two results have the same handle
    /// exactly when their elements are the same.
    #[test]
    fn stores_keep_digests_and_equal_contents_one_handle() {
        use fxhash::FxHashMap as HashMap;
        use std::collections::BTreeMap;
        let mut heap = Heap::new();
        let mut seed = 0x2545f4914f6cdd1du64;
        let mut next = move |bound: u64| {
            seed = seed
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (seed >> 33) % bound
        };
        // Two results with the same model have one handle, and different
        // models different handles.
        fn check<M: Eq + std::hash::Hash + Clone>(
            seen: &mut HashMap<M, u64>,
            handles: &mut HashMap<u64, M>,
            model: &M,
            handle: u64,
        ) {
            if let Some(&earlier) = seen.get(model) {
                assert_eq!(handle, earlier, "equal contents have one handle");
            }
            if let Some(earlier) = handles.get(&handle) {
                assert!(earlier == model, "one handle has one contents");
            }
            seen.insert(model.clone(), handle);
            handles.insert(handle, model.clone());
        }
        let store = |heap: &mut Heap, p: u64, handle: u64, index: u64, value: u64, mask: u64| {
            let set = call(heap, SET, p, handle, index, value);
            call(heap, SET_MASK, p, set, index, mask)
        };

        for string_key in [false, true] {
            let p = parameter(8, false, 0, 2, 0, false, string_key, false);
            let keys: Vec<u64> = (0..64)
                .map(|k| {
                    if string_key {
                        heap.intern(format!("key{k}").as_bytes()) as u64
                    } else {
                        k * 977
                    }
                })
                .collect();
            let mut model: BTreeMap<u64, (u64, u64)> = BTreeMap::new();
            let (mut seen, mut handles) = (HashMap::default(), HashMap::default());
            let mut handle = 0;
            for _ in 0..3000 {
                let key = keys[next(keys.len() as u64) as usize];
                if next(5) == 0 {
                    handle = call(&mut heap, DELETE, p, handle, key, 0);
                    model.remove(&key);
                } else {
                    // Few values, so that stores often leave an element as
                    // it was and contents recur.
                    let value = next(3);
                    let mask = if next(4) == 0 { 1 } else { 0 };
                    handle = store(&mut heap, p, handle, key, value, mask);
                    model.insert(key, (value, mask));
                }
                let entries: Vec<_> = model.iter().map(|(k, v)| (*k, *v)).collect();
                check(&mut seen, &mut handles, &entries, handle);
                assert_eq!(call(&mut heap, LEN, p, handle, 0, 0), model.len() as u64);
            }
            for (&key, &(value, mask)) in &model {
                assert_eq!(call(&mut heap, GET, p, handle, key, 0), value);
                assert_eq!(call(&mut heap, GET_MASK, p, handle, key, 0), mask);
            }
            // The same entries stored in another order have the handle.
            let mut rebuilt = 0;
            for (&key, &(value, mask)) in model.iter().rev() {
                rebuilt = store(&mut heap, p, rebuilt, key, value, mask);
            }
            assert_eq!(rebuilt, handle);
        }

        // Queues, one of them bounded, and a dynamic array.
        for (kind, capacity) in [(1, 0), (1, 5), (0, 0)] {
            let p = parameter(8, false, 0, kind, capacity, false, false, false);
            let bound = if capacity == 0 {
                usize::MAX
            } else {
                capacity as usize
            };
            let mut model: Vec<(u64, u64)> = vec![(0, 0); 4];
            let mut handle = call(&mut heap, NEW, p, 4, 0, 0);
            for index in 0..4 {
                handle = store(&mut heap, p, handle, index, 0, 0);
            }
            let (mut seen, mut handles) = (HashMap::default(), HashMap::default());
            for _ in 0..3000 {
                let value = next(3);
                let mask = if next(4) == 0 { 1 } else { 0 };
                let len = model.len() as u64;
                match next(if kind == 1 { 6 } else { 1 }) {
                    // An element, or past the end of a queue.
                    0 => {
                        let index = next(len + 1);
                        let set = call(&mut heap, SET, p, handle, index, value);
                        handle = call(&mut heap, SET_MASK, p, set, index, mask);
                        if (index as usize) < model.len() {
                            model[index as usize] = (value, mask);
                        } else if kind == 1 && model.len() < bound {
                            model.push((value, mask));
                        }
                    }
                    // Insertion at the front, the end, or within.
                    1..=3 => {
                        let index = match next(3) {
                            0 => 0,
                            1 => len,
                            _ => next(len + 1),
                        };
                        if (index as usize) < bound {
                            let inserted = call(&mut heap, INSERT, p, handle, index, value);
                            handle = call(&mut heap, SET_MASK, p, inserted, index, mask);
                            model.insert(index as usize, (value, mask));
                            model.truncate(bound);
                        }
                    }
                    _ if len > 0 => {
                        let index = match next(3) {
                            0 => 0,
                            1 => len - 1,
                            _ => next(len),
                        };
                        handle = call(&mut heap, DELETE, p, handle, index, 0);
                        model.remove(index as usize);
                    }
                    _ => {}
                }
                if model.len() > 40 {
                    handle = call(&mut heap, DELETE, p, handle, model.len() as u64 - 1, 0);
                    model.pop();
                }
                check(&mut seen, &mut handles, &model, handle);
                assert_eq!(call(&mut heap, LEN, p, handle, 0, 0), model.len() as u64);
                for (index, &(value, mask)) in model.iter().enumerate() {
                    assert_eq!(call(&mut heap, GET, p, handle, index as u64, 0), value);
                    assert_eq!(call(&mut heap, GET_MASK, p, handle, index as u64, 0), mask);
                }
            }
        }
    }

    /// A store of many elements of an associative array, as `$readmemh`
    /// loads one, takes each element without visiting the others: the
    /// heap's digest of the contents is the one of all of them.
    #[test]
    fn many_stores_into_an_associative_array_keep_its_digest() {
        let mut heap = Heap::new();
        let p = parameter(8, true, 0, 2, 0, false, false, false);
        let mut handle = 0;
        for key in 0..2000u64 {
            let set = call(&mut heap, SET, p, handle, key, key & 0xff);
            handle = call(&mut heap, SET_MASK, p, set, key, 0);
        }
        assert_eq!(call(&mut heap, LEN, p, handle, 0, 0), 2000);
        for key in [0, 1, 999, 1999] {
            assert_eq!(call(&mut heap, GET, p, handle, key, 0), key & 0xff);
        }
        let digest = heap.container_digests[&(handle as Handle)];
        assert_eq!(
            digest,
            contents_digest(&heap.containers[&(handle as Handle)].contents)
        );
        // Storing an element's value again keeps the array.
        let set = call(&mut heap, SET, p, handle, 7, 7);
        assert_eq!(call(&mut heap, SET_MASK, p, set, 7, 0), handle);
    }

    /// SET and its SET_MASK, as a store of element `key` compiles.
    fn store(heap: &mut Heap, p: u64, handle: u64, key: u64, value: u64) -> u64 {
        let set = call(heap, SET, p, handle, key, value);
        call(heap, SET_MASK, p, set, key, 0)
    }

    /// An associative array of `n` elements, element `k` holding `k`.
    fn counting(heap: &mut Heap, p: u64, n: u64) -> u64 {
        (0..n).fold(0, |handle, key| store(heap, p, handle, key, key))
    }

    /// A store into a container nothing else shares changes it in place;
    /// the handle it was made from keeps its contents, however many stores
    /// follow, and a store into that one makes a container of its own.
    #[test]
    fn stores_in_place_keep_the_contents_of_the_handles_they_were_made_from() {
        let mut heap = Heap::new();
        let p = parameter(8, true, 0, 2, 0, false, false, false);
        let before = counting(&mut heap, p, 100);
        let after = store(&mut heap, p, before, 5, 99);
        assert_ne!(after, before);
        assert!(heap.superseded.contains_key(&(before as Handle)));
        assert_eq!(call(&mut heap, GET, p, before, 5, 0), 5);
        assert_eq!(call(&mut heap, GET, p, after, 5, 0), 99);
        let mut latest = after;
        for key in 0..50 {
            latest = store(&mut heap, p, latest, key, 200);
        }
        let added = store(&mut heap, p, latest, 1000, 1);
        for (handle, key, value) in [(before, 3, 3), (after, 3, 3), (latest, 3, 200)] {
            assert_eq!(call(&mut heap, GET, p, handle, key, 0), value);
        }
        assert_eq!(call(&mut heap, EXISTS, p, latest, 1000, 0), 0);
        assert_eq!(call(&mut heap, EXISTS, p, added, 1000, 0), 1);
        assert_eq!(call(&mut heap, LEN, p, latest, 0, 0), 100);
        assert_eq!(call(&mut heap, LEN, p, added, 0, 0), 101);
        let fork = store(&mut heap, p, before, 1, 77);
        assert_eq!(call(&mut heap, GET, p, fork, 1, 0), 77);
        assert_eq!(call(&mut heap, GET, p, before, 1, 0), 1);
        assert_eq!(call(&mut heap, GET, p, added, 1, 0), 200);
        let copy = counting_copy(&mut heap, p);
        assert_eq!(copy, before, "equal contents have one handle");
        assert_eq!(call(&mut heap, GET, p, fork, 1, 0), 77);
        assert_eq!(call(&mut heap, GET, p, added, 1, 0), 200);
        assert_eq!(call(&mut heap, EQUAL, p, before, after, 0), 0);
        assert_eq!(
            heap.container_pattern(after as Handle, p).len(),
            heap.container_pattern(before as Handle, p).len() + 1
        );
    }

    /// A store whose key is the handle of a container a store changed in
    /// place leaves that container as it is: a key is no container.
    #[test]
    fn keys_that_equal_handles_rebuild_no_container() {
        let mut heap = Heap::new();
        let p = parameter(8, true, 0, 2, 0, false, false, false);
        let mut handle = counting(&mut heap, p, 10);
        let superseded = handle;
        handle = store(&mut heap, p, handle, 0, 1);
        for _ in 0..100 {
            handle = store(&mut heap, p, handle, superseded, 5);
            handle = store(&mut heap, p, handle, superseded, 6);
            assert!(heap.superseded.contains_key(&(superseded as Handle)));
        }
        assert_eq!(call(&mut heap, GET, p, superseded, 0, 0), 0);
        assert_eq!(call(&mut heap, GET, p, handle, superseded, 0), 6);
    }

    /// Two arrays loaded alike, as two memories from one file, have the
    /// same handles for the same contents, without comparing the contents
    /// of the versions of the first that the second makes again.
    #[test]
    fn arrays_loaded_alike_store_in_place() {
        let mut heap = Heap::new();
        let p = parameter(8, true, 0, 2, 0, false, false, false);
        let first = counting(&mut heap, p, 3000);
        assert!(heap.superseded.len() >= 2990, "{}", heap.superseded.len());
        assert_eq!(counting(&mut heap, p, 3000), first);
        let near = counting(&mut heap, p, 2950);
        assert_eq!(call(&mut heap, LEN, p, near, 0, 0), 2950);
        assert_eq!(call(&mut heap, LEN, p, first, 0, 0), 3000);
        assert_eq!(call(&mut heap, GET, p, first, 2999, 0), 2999 & 0xff);
    }

    /// The first stores into two arrays of different elements, an int and a
    /// string, of one key and one element value have no container to store
    /// into and give two containers: the string array's keeps its string.
    #[test]
    fn first_stores_of_arrays_of_other_elements_give_their_own_containers() {
        let mut heap = Heap::new();
        let ints = parameter(32, true, 0, 2, 0, false, false, false);
        let strings = parameter(32, true, 1, 2, 0, false, false, false);
        let text = heap.intern(b"kept");
        let int_array = store(&mut heap, ints, 0, 3, text as u64);
        let string_array = store(&mut heap, strings, 0, 3, text as u64);
        assert_ne!(int_array, string_array);
        heap.collect([Root::object(string_array as Handle)]);
        assert!(heap.contains(text));
        assert_eq!(
            call(&mut heap, GET, strings, string_array, 3, 0),
            text as u64
        );
    }

    /// A copy taken once of an array that stores then change many times
    /// keeps its contents, and after each collection only the stores since
    /// it remain recorded: the copy does not keep every store's result.
    #[test]
    fn collections_bound_the_stores_a_copy_keeps() {
        let mut heap = Heap::new();
        let p = parameter(8, true, 0, 2, 0, false, false, false);
        let copy = counting(&mut heap, p, 100);
        let mut array = copy;
        for round in 0..20u64 {
            for key in 0..100 {
                array = store(&mut heap, p, array, key, (key + round + 1) & 0xff);
            }
            heap.collect([Root::object(copy as Handle), Root::object(array as Handle)]);
            assert!(heap.superseded.is_empty(), "{}", heap.superseded.len());
            assert!(heap.containers.len() <= 2, "{}", heap.containers.len());
        }
        for key in [0, 50, 99] {
            assert_eq!(call(&mut heap, GET, p, copy, key, 0), key);
            assert_eq!(call(&mut heap, GET, p, array, key, 0), (key + 20) & 0xff);
        }
    }

    /// The array [`counting`] makes, made again from no array.
    fn counting_copy(heap: &mut Heap, p: u64) -> u64 {
        let mut handle = 0;
        for key in (0..100).rev() {
            let set = call(heap, SET, p, handle, key, key);
            handle = call(heap, SET_MASK, p, set, key, 0);
        }
        handle
    }

    /// Equal contents have one handle, also of a container a store changed
    /// in place since: a store back to an earlier value gives the earlier
    /// handle, as stores that copy did.
    #[test]
    fn stores_back_to_earlier_contents_give_their_handles() {
        let mut heap = Heap::new();
        let p = parameter(8, true, 0, 2, 0, false, false, false);
        let x = counting(&mut heap, p, 20);
        let y = store(&mut heap, p, x, 5, 42);
        assert_eq!(store(&mut heap, p, y, 5, 42), y);
        assert_eq!(store(&mut heap, p, y, 5, 5), x);
        assert_eq!(store(&mut heap, p, x, 5, 42), y);
        assert_eq!(store(&mut heap, p, y, 5, 5), x);
        assert_eq!(call(&mut heap, GET, p, y, 5, 0), 42);
        assert_eq!(call(&mut heap, GET, p, x, 5, 0), 5);
        // A store of a new key and its deletion.
        let z = store(&mut heap, p, x, 500, 1);
        assert_eq!(call(&mut heap, DELETE, p, z, 500, 0), x);
        // A sequence's element.
        let q = parameter(8, true, 0, 1, 0, false, false, false);
        let mut queue = 0;
        for index in 0..10 {
            queue = store(&mut heap, q, queue, index, index);
        }
        let pushed = queue;
        let changed = store(&mut heap, q, pushed, 3, 30);
        assert!(heap.superseded.contains_key(&(pushed as Handle)));
        assert_eq!(call(&mut heap, GET, q, pushed, 3, 0), 3);
        assert_eq!(call(&mut heap, GET, q, changed, 3, 0), 30);
        assert_eq!(store(&mut heap, q, changed, 3, 3), pushed);
        let longer = store(&mut heap, q, pushed, 10, 10);
        assert_eq!(call(&mut heap, LEN, q, longer, 0, 0), 11);
        assert_eq!(call(&mut heap, LEN, q, pushed, 0, 0), 10);
    }

    /// A copy of the heap, such as a checkpoint holds, keeps its containers
    /// as they were: they are shared, so stores into the heap copy them.
    #[test]
    fn stores_leave_copies_of_the_heap_as_they_were() {
        let mut heap = Heap::new();
        let p = parameter(8, true, 0, 2, 0, false, false, false);
        let a = counting(&mut heap, p, 30);
        let mut snapshot = heap.clone();
        let b = store(&mut heap, p, a, 1, 9);
        assert!(!heap.superseded.contains_key(&(a as Handle)));
        assert_eq!(call(&mut snapshot, GET, p, a, 1, 0), 1);
        assert_eq!(call(&mut heap, GET, p, b, 1, 0), 9);
        // The copy's own stores change only the copy.
        let c = store(&mut snapshot, p, a, 2, 8);
        assert_eq!(call(&mut heap, GET, p, a, 2, 0), 2);
        assert_eq!(call(&mut snapshot, GET, p, c, 2, 0), 8);
        // Heaps compare by contents, however stores changed them.
        let mut in_place = Heap::new();
        let x = counting(&mut in_place, p, 30);
        let y = store(&mut in_place, p, x, 1, 9);
        assert!(in_place.superseded.contains_key(&(x as Handle)));
        let mut copying = Heap::new();
        assert_eq!(counting(&mut copying, p, 30), x);
        let _snapshot = copying.clone();
        assert_eq!(store(&mut copying, p, x, 1, 9), y);
        assert!(!copying.superseded.contains_key(&(x as Handle)));
        assert!(in_place.same_contents(&copying));
    }

    /// A collection keeps a container a store changed in place, rebuilt,
    /// with the strings of its elements, and not the stores after it.
    #[test]
    fn collections_keep_containers_stores_changed_in_place() {
        let mut heap = Heap::new();
        let p = parameter(32, true, 1, 2, 0, false, false, false);
        let old = heap.intern(b"old");
        let new = heap.intern(b"new");
        let mut handle = 0;
        for key in 0..10 {
            handle = store(&mut heap, p, handle, key, old as u64);
        }
        let before = handle;
        let after = store(&mut heap, p, before, 4, new as u64);
        let later = store(&mut heap, p, after, 6, new as u64);
        heap.collect([Root::object(before as Handle)]);
        assert!(heap.contains(old));
        assert!(
            !heap.contains(new),
            "the collection kept the container rebuilt"
        );
        assert!(heap.superseded.is_empty());
        for key in 0..10 {
            assert_eq!(call(&mut heap, GET, p, before, key, 0), old as u64);
        }
        assert_eq!(call(&mut heap, LEN, p, before, 0, 0), 10);
        let _ = later;
        heap.collect([]);
        assert!(heap.superseded.is_empty() && heap.containers.is_empty());
        assert!(!heap.contains(old));
    }

    /// A serialized heap keeps the containers stores changed in place, and
    /// fills its lookup again: a store back to earlier contents gives the
    /// earlier handle.
    #[test]
    fn serialized_heaps_keep_containers_stores_changed_in_place() {
        let mut heap = Heap::new();
        let p = parameter(8, true, 0, 2, 0, false, false, false);
        let x = counting(&mut heap, p, 20);
        let y = store(&mut heap, p, x, 5, 42);
        // As a checkpoint file encodes it.
        let data = postcard::to_allocvec(&heap).unwrap();
        let mut restored: Heap = postcard::from_bytes(&data).unwrap();
        assert!(restored.same_contents(&heap));
        assert_eq!(call(&mut restored, GET, p, x, 5, 0), 5);
        assert_eq!(store(&mut restored, p, y, 5, 5), x);
    }

    #[test]
    fn completed_updates_intern_values_and_collection_releases_lookup_entries() {
        let mut heap = Heap::new();
        let p = parameter(8, true, 0, 0, 0, false, false, false);
        let a = call(&mut heap, NEW, p, 2, 0, 0);
        let b = call(&mut heap, SET, p, a, 0, 7);
        let b = call(&mut heap, SET_MASK, p, b, 0, 0);
        let same = call(&mut heap, SET, p, b, 0, 7);
        assert_eq!(call(&mut heap, SET_MASK, p, same, 0, 0), b);
        assert_eq!(call(&mut heap, NEW, p, 2, b, 0), b);
        heap.collect([Root::object(b as Handle)]);
        assert_eq!(
            heap.container_lookup
                .values()
                .map(|slot| slot.as_slice().len())
                .sum::<usize>(),
            1
        );
        let old = b;
        heap.collect([]);
        assert!(heap.container_lookup.is_empty());
        let new = call(&mut heap, NEW, p, 2, 0, 0);
        assert_ne!(old, new);
    }

    #[test]
    fn patterns_print_elements_keys_and_handles() {
        let mut heap = Heap::new();
        let pattern = |heap: &mut Heap, p: u64, a: u64| {
            let buffer = call(heap, PATTERN, p, a, 0, 0);
            heap.take_buffer(buffer)
        };
        // Four-state 4-bit elements: X, Z and both unknown digits.
        let p = parameter(4, false, 0, 0, 0, false, false, false);
        let a = call(&mut heap, NEW, p, 4, 0, 0);
        let a = call(&mut heap, SET, p, a, 1, 0xf);
        let a = call(&mut heap, SET_MASK, p, a, 1, 0);
        let a = call(&mut heap, SET, p, a, 2, 0);
        let a = call(&mut heap, SET_MASK, p, a, 2, 0xf);
        let a = call(&mut heap, SET, p, a, 3, 0b0001);
        let a = call(&mut heap, SET_MASK, p, a, 3, 0b0011);
        assert_eq!(pattern(&mut heap, p, a), b"'{x, 15, z, X}");
        assert_eq!(
            pattern(&mut heap, p | SIGNED_ELEMENTS, a),
            b"'{x, -1, z, X}"
        );
        assert_eq!(pattern(&mut heap, p, 0), b"'{}");
        // Signed integral keys print in key order.
        let p = parameter(8, true, 0, 2, 0, true, false, false);
        let a = call(&mut heap, SET, p, 0, 7, 1);
        let a = call(&mut heap, SET_MASK, p, a, 7, 0);
        let a = call(&mut heap, SET, p, a, -2i64 as u64, 2);
        let a = call(&mut heap, SET_MASK, p, a, -2i64 as u64, 0);
        assert_eq!(pattern(&mut heap, p, a), b"'{-2:2, 7:1}");
        let buffer = call(&mut heap, HANDLE_PATTERN, 0, 0, 0, 0);
        assert_eq!(heap.take_buffer(buffer), b"null");
        let buffer = call(&mut heap, HANDLE_PATTERN, 0, 3, 0, 0);
        assert_eq!(heap.take_buffer(buffer), b"@3");
    }

    #[test]
    fn resize_copy_delete_and_four_state_defaults() {
        let mut heap = Heap::new();
        let p = parameter(32, false, 0, 0, 0, false, false, false);
        let a = call(&mut heap, NEW, p, 2, 0, 0);
        assert_eq!(call(&mut heap, GET_MASK, p, a, 0, 0), u32::MAX as u64);
        let b = call(&mut heap, SET, p, a, 0, 42);
        assert_eq!(call(&mut heap, GET, p, a, 0, 0), u32::MAX as u64);
        let c = call(&mut heap, NEW, p, 4, b, 0);
        assert_eq!(call(&mut heap, GET, p, c, 0, 0), 42);
        assert_eq!(call(&mut heap, GET_MASK, p, c, 3, 0), u32::MAX as u64);
        assert_eq!(call(&mut heap, SET, p, c, u64::MAX, 3), c);
        assert_eq!(call(&mut heap, CLEAR, p, c, 0, 0), 0);
        call(&mut heap, NEW, p, u64::MAX, 0, 0);
        assert_eq!(heap.take_fault(), Some(Fault::NegativeArraySize));
    }
    #[test]
    fn fixed_size_array_elements_default_to_arrays_of_defaults() {
        let mut heap = Heap::new();
        // A 4-state byte array, and a queue of its handles.
        let inner = parameter(8, false, 0, 0, 0, false, false, false);
        let outer = parameter(32, true, 2, 1, 0, false, false, false);
        let default = call(&mut heap, FILLED, inner, 0, 2, 0);
        assert_eq!(call(&mut heap, LEN, inner, default, 0, 0), 2);
        assert_eq!(call(&mut heap, GET, inner, default, 1, 0), 0xff);
        assert_eq!(call(&mut heap, GET_MASK, inner, default, 1, 0), 0xff);
        // A container that holds the array is kept, and so is the default.
        assert_eq!(call(&mut heap, FILLED, inner, default, 2, 0), default);
        assert_eq!(call(&mut heap, FILLED, inner, 0, 2, 0), default);
        let queue = call(&mut heap, NEW, outer, 3, 0, 0);
        let queue = call(&mut heap, SET, outer, queue, 1, 77);
        let filled = call(&mut heap, FILL_NULL, outer, queue, default, 0);
        let elements: Vec<_> = (0..3)
            .map(|index| call(&mut heap, GET, outer, filled, index, 0))
            .collect();
        assert_eq!(elements, [default, 77, default]);
        assert_eq!(
            call(&mut heap, FILL_NULL, outer, filled, default, 0),
            filled
        );
        assert_eq!(call(&mut heap, FILL_NULL, outer, 0, default, 0), 0);
    }
    #[test]
    fn sized_containers_pass_through_and_others_fault() {
        let mut heap = Heap::new();
        let p = parameter(8, false, 0, 1, 0, false, false, false);
        let a = call(&mut heap, INSERT, p, 0, 0, 17);
        let a = call(&mut heap, INSERT, p, a, 1, 18);
        assert_eq!(call(&mut heap, SIZED, p, a, 2, 0), a);
        assert_eq!(heap.take_fault(), None);
        assert_eq!(call(&mut heap, SIZED, p, a, 3, 0), a);
        assert_eq!(heap.take_fault(), Some(Fault::ArraySize));
        assert_eq!(call(&mut heap, SIZED, p, 0, 0, 0), 0);
        assert_eq!(heap.take_fault(), None);
        assert_eq!(call(&mut heap, SIZED, p, 0, 1, 0), 0);
        assert_eq!(heap.take_fault(), Some(Fault::ArraySize));
    }
    #[test]
    fn queue_slice_clips_and_copies_elements_and_masks() {
        let mut heap = Heap::new();
        let p = parameter(8, false, 0, 1, 0, false, false, false);
        let a = call(&mut heap, INSERT, p, 0, 0, 17);
        let a = call(&mut heap, INSERT, p, a, 1, 255);
        let a = call(&mut heap, SET_MASK, p, a, 1, 255);
        let b = call(&mut heap, SLICE, p, a, 1, u64::MAX >> 1);
        assert_eq!(call(&mut heap, LEN, p, b, 0, 0), 1);
        assert_eq!(call(&mut heap, GET, p, b, 0, 0), 255);
        assert_eq!(call(&mut heap, GET_MASK, p, b, 0, 0), 255);
        let c = call(&mut heap, SET, p, b, 0, 42);
        assert_eq!(call(&mut heap, GET, p, c, 0, 0), 42);
        assert_eq!(call(&mut heap, GET, p, a, 1, 0), 255);
        let all = call(&mut heap, SLICE, p, a, u64::MAX, 9);
        assert_eq!(call(&mut heap, LEN, p, all, 0, 0), 2);
        for (lo, hi) in [(2, 1), (9, 10), (0, u64::MAX)] {
            assert_eq!(call(&mut heap, SLICE, p, a, lo, hi), 0);
        }
        assert_eq!(call(&mut heap, SLICE, p, 0, 0, 0), 0);
    }

    #[test]
    fn dynamic_slices_keep_invalid_slots_and_reverse_whole_elements() {
        let mut heap = Heap::new();
        let p = parameter(8, false, 0, 0, 0, false, false, false);
        let a = call(&mut heap, NEW, p, 3, 0, 0);
        let a = call(&mut heap, SET, p, a, 0, 11);
        let a = call(&mut heap, SET, p, a, 1, 12);
        let a = call(&mut heap, SET, p, a, 2, 13);
        let left = call(&mut heap, INDEXED_SLICE, p, a, (-2i64) as u64, 4);
        assert_eq!(call(&mut heap, LEN, p, left, 0, 0), 4);
        assert_eq!(call(&mut heap, GET_MASK, p, left, 1, 0), 255);
        assert_eq!(call(&mut heap, GET, p, left, 2, 0), 11);
        let right = call(&mut heap, REVERSED_SLICE, p, a, 3, (-4i64) as u64);
        assert_eq!(call(&mut heap, GET_MASK, p, right, 0, 0), 255);
        assert_eq!(call(&mut heap, GET, p, right, 1, 0), 13);
        let pair = (left << 32) | right;
        let edited = call(&mut heap, WRITE_SLICE, 0, a, pair, (-2i64) as u64);
        assert_eq!(call(&mut heap, GET, p, edited, 0, 0), 12);
        assert_eq!(call(&mut heap, GET, p, edited, 1, 0), 11);
        assert_eq!(call(&mut heap, GET, p, edited, 2, 0), 13);
        let reversed = call(&mut heap, WRITE_SLICE, REVERSE_SLICE_ORDER | 3, a, pair, 3);
        assert_eq!(call(&mut heap, GET, p, reversed, 0, 0), 11);
        assert_eq!(call(&mut heap, GET, p, reversed, 2, 0), 13);
        let null = call(&mut heap, INDEXED_SLICE, p, 0, 1, 2);
        assert_eq!(call(&mut heap, LEN, p, null, 0, 0), 2);
        assert_eq!(call(&mut heap, GET_MASK, p, null, 1, 0), 255);
        assert_eq!(
            call(&mut heap, INDEXED_SLICE, p, a, 0, MAX_SEQUENCE_LENGTH + 1),
            0
        );
        assert_eq!(heap.take_fault(), Some(Fault::ContainerAllocationLimit));
    }

    #[test]
    fn queue_slice_bounds_do_not_wrap_on_32_bit_hosts() {
        let mut heap = Heap::new();
        let p = parameter(8, false, 0, 1, 0, false, false, false);
        let queue = call(&mut heap, INSERT, p, 0, 0, 3);
        let value = call(&mut heap, INSERT, p, 0, 0, 9);
        let first = 1_u64 << 32;
        let range = call(&mut heap, SLICE, p, queue, first, first);
        let indexed = call(&mut heap, INDEXED_SLICE, p, queue, first, 1);
        let pair = (queue << 32) | value;
        let written = call(&mut heap, WRITE_SLICE, 0, queue, pair, first);
        assert_eq!((range, indexed, written), (0, 0, queue));
    }

    #[test]
    fn indexed_queue_slices_preserve_the_base_and_clip_before_copying() {
        let mut heap = Heap::new();
        let p = parameter(8, false, 0, 1, 0, false, false, false);
        let q = call(&mut heap, INSERT, p, 0, 0, 3);
        let q = call(&mut heap, INSERT, p, q, 1, 4);
        let q = call(&mut heap, INSERT, p, q, 2, 5);
        let up = call(&mut heap, INDEXED_SLICE, p, q, (-2i64) as u64, 4);
        let down = call(&mut heap, INDEXED_SLICE, p, q, 3, (-3i64) as u64);
        assert_eq!(call(&mut heap, LEN, p, up, 0, 0), 2);
        assert_eq!(call(&mut heap, GET, p, up, 1, 0), 4);
        assert_eq!(call(&mut heap, LEN, p, down, 0, 0), 2);
        assert_eq!(call(&mut heap, GET, p, down, 0, 0), 4);
        let result = call(&mut heap, WRITE_SLICE, 2, q, (down << 32) | up, 3);
        assert_eq!(call(&mut heap, GET, p, result, 2, 0), 4);
        for (base, span) in [(i64::MIN, -4i64), (i64::MAX, 4)] {
            assert_eq!(
                call(&mut heap, INDEXED_SLICE, p, q, base as u64, span as u64),
                0
            );
        }
    }

    #[test]
    fn slice_write_keeps_queue_neighbors_and_live_cells() {
        let mut heap = Heap::new();
        let p = parameter(8, false, 0, 1, 3, false, false, false);
        let a = call(&mut heap, INSERT, p, 0, 0, 17);
        let a = call(&mut heap, INSERT, p, a, 1, 23);
        let a = call(&mut heap, INSERT, p, a, 2, 42);
        let cell = call(&mut heap, REF_CELL, p, a, 1, 0);
        let bound = call(&mut heap, REF_ATTACH, p, a, 1, cell);
        let b = call(&mut heap, INSERT, p, 0, 0, 255);
        let b = call(&mut heap, SET_MASK, p, b, 0, 7);
        let pair = (b << 32) | b;
        let edited = call(&mut heap, WRITE_SLICE, 0, bound, pair, 1);
        assert_eq!(call(&mut heap, GET, p, edited, 0, 0), 17);
        assert_eq!(call(&mut heap, GET, p, edited, 1, 0), 255);
        assert_eq!(call(&mut heap, GET_MASK, p, edited, 1, 0), 7);
        assert_eq!(call(&mut heap, GET, p, edited, 2, 0), 42);
        assert_eq!(call(&mut heap, GET, p, a, 1, 0), 23);
        assert_eq!(call(&mut heap, REF_INDEX, p, edited, cell, 0), 1);
        // Reference cells store both planes complemented.
        assert_eq!(heap.load(cell as Handle, 0, 2), 0xf800);
        assert!(!is_container_value_op(encode(WRITE_SLICE, 0)));
        assert_eq!(heap.take_fault(), None);
        assert_eq!(
            call(&mut heap, WRITE_SLICE, 0, edited, (a << 32) | b, 0),
            edited
        );
        assert_eq!(heap.take_fault(), Some(Fault::ArraySize));
        assert_eq!(call(&mut heap, WRITE_SLICE, 0, edited, pair, 3), edited);
        assert_eq!(call(&mut heap, WRITE_SLICE, 0, edited, 0, 0), edited);
        let clipped = call(&mut heap, WRITE_SLICE, 0, a, (edited << 32) | edited, 2);
        assert_eq!(call(&mut heap, LEN, p, clipped, 0, 0), 3);
        assert_eq!(call(&mut heap, GET, p, clipped, 2, 0), 17);
    }

    #[test]
    fn a_numeric_array_item_extends_both_planes_and_converts_before_concatenation() {
        let mut heap = Heap::new();
        let src = parameter(4, false, 0, 1, 0, false, false, false);
        let dst = parameter(9, false, 0, 0, 0, false, false, false);
        let a = call(&mut heap, INSERT, src, 0, 0, 0b1011);
        let a = call(&mut heap, SET_MASK, src, a, 0, 0b1010);
        let signed = 1;
        let b = call(&mut heap, CONVERT_ELEMENTS, dst, a, signed, 0);
        assert_eq!(call(&mut heap, GET, dst, b, 0, 0), 0x1fb);
        assert_eq!(call(&mut heap, GET_MASK, dst, b, 0, 0), 0x1fa);
        let c = call(&mut heap, CONVERT_ELEMENTS, dst | TWO_STATE, a, signed, 0);
        assert_eq!(call(&mut heap, GET, dst | TWO_STATE, c, 0, 0), 1);
        assert_eq!(call(&mut heap, GET_MASK, dst | TWO_STATE, c, 0, 0), 0);
        let d = call(&mut heap, CONVERT_ELEMENTS, dst, a, 0, 0);
        assert_eq!(call(&mut heap, GET_MASK, dst, d, 0, 0), 10);
        assert_eq!(call(&mut heap, GET_MASK, src, a, 0, 0), 10);
        assert_eq!(call(&mut heap, CONVERT_ELEMENTS, dst, 0, signed, 0), 0);
        assert!(is_container_value_op(encode(CONVERT_ELEMENTS, dst)));
    }

    #[test]
    fn concatenation_copies_both_sequences_once_within_capacity() {
        let mut heap = Heap::new();
        let p = parameter(32, true, 0, 1, 0, false, false, false);
        let a = call(&mut heap, INSERT, p, 0, 0, 1);
        let a = call(&mut heap, INSERT, p, a, 1, 2);
        let b = call(&mut heap, INSERT, p, 0, 0, 3);
        let c = call(&mut heap, CONCAT, p, a, b, 0);
        assert_eq!(call(&mut heap, LEN, p, c, 0, 0), 3);
        assert_eq!(
            (0..3)
                .map(|i| call(&mut heap, GET, p, c, i, 0))
                .collect::<Vec<_>>(),
            [1, 2, 3]
        );
        // The operands are unchanged, and empty operands contribute nothing.
        assert_eq!(call(&mut heap, LEN, p, a, 0, 0), 2);
        assert_eq!(call(&mut heap, CONCAT, p, 0, 0, 0), 0);
        let d = call(&mut heap, CONCAT, p, 0, b, 0);
        assert_ne!(d, b);
        assert_eq!(call(&mut heap, GET, p, d, 0, 0), 3);
        // A bounded queue keeps its first elements.
        let bounded = parameter(32, true, 0, 1, 2, false, false, false);
        let e = call(&mut heap, CONCAT, bounded, a, b, 0);
        assert_eq!(call(&mut heap, LEN, bounded, e, 0, 0), 2);
    }

    #[test]
    fn bounded_queue_insert_and_value_copies() {
        let mut heap = Heap::new();
        let p = parameter(8, true, 0, 1, 2, false, false, false);
        let a = call(&mut heap, INSERT, p, 0, 0, 10);
        let b = call(&mut heap, INSERT, p, a, 0, 20);
        let c = call(&mut heap, INSERT, p, b, 0, 30);
        assert_eq!(call(&mut heap, LEN, p, c, 0, 0), 2);
        assert_eq!(call(&mut heap, GET, p, c, 0, 0), 30);
        assert_eq!(call(&mut heap, GET, p, c, 1, 0), 20);
        assert_eq!(call(&mut heap, GET, p, b, 1, 0), 10);
        assert_eq!(call(&mut heap, INSERT, p, c, 2, 40), c);
    }

    #[test]
    fn ordering_interns_unchanged_values_and_retains_nested_string_roots() {
        let mut heap = Heap::new();
        let p = parameter(32, true, 1, 1, 0, false, false, false);
        let z = heap.intern(b"z") as u64;
        let a = heap.intern(b"a") as u64;
        let first = call(&mut heap, INSERT, p, 0, 0, z);
        let first = call(&mut heap, SET_MASK, p, first, 0, 0);
        let source = call(&mut heap, INSERT, p, first, 1, a);
        let source = call(&mut heap, SET_MASK, p, source, 1, 0);
        let sorted = call(&mut heap, SORT, p, source, 0, 0);
        assert_ne!(source, sorted);
        assert_eq!(call(&mut heap, GET, p, source, 0, 0), z);
        assert_eq!(call(&mut heap, GET, p, sorted, 0, 0), a);
        assert_eq!(call(&mut heap, SORT, p, sorted, 0, 0), sorted);
        assert_eq!(call(&mut heap, RSORT, p, sorted, 0, 0), source);
        assert_eq!(call(&mut heap, REVERSE, p, sorted, 0, 0), source);
        heap.collect([Root::object(sorted as Handle)]);
        assert!(heap.contains(z as Handle));
        assert!(heap.contains(a as Handle));
        assert!(!heap.containers.contains_key(&(source as Handle)));
        heap.collect([]);
        assert!(!heap.contains(z as Handle));
        assert!(!heap.contains(a as Handle));
    }
    #[test]
    fn wildcard_keys_canonicalize_leading_zeros_and_order_by_significant_bits() {
        let cases: &[(&[u8], u64)] = &[
            (&[], 0),
            (&[1], 1),
            (&[127], 7),
            (&[128], 8),
            (&[255], 8),
            (&[1, 0], 9),
            (&[0xff; 8], 64),
            (&[1, 0, 0, 0, 0, 0, 0, 0, 0], 65),
            (&[0xff; 9], 72),
            (&[0x80; 16], 128),
            (&[1; 17], 129),
        ];
        let mut prev = None;
        for &(bytes, width) in cases {
            let key = wildcard_key_string(bytes);
            assert_eq!(wildcard_key_width(&key), Some(width));
            assert_eq!(key_bytes(&key), bytes);
            assert_eq!(wildcard_key_string(&[&[0; 17][..], bytes].concat()), key);
            assert!(prev.as_ref().is_none_or(|previous| previous < &key));
            prev = Some(key);
        }
    }

    #[test]
    fn wide_keys_order_numerically_and_print_in_decimal() {
        let mut heap = Heap::new();
        // 72-bit signed keys: nine bytes, the top bit flipped.
        let p = parameter(8, true, 0, 2, 0, true, true, false) | WIDE_KEY;
        let key = |heap: &mut Heap, bytes: [u8; 9]| {
            let buffer = heap.new_buffer(bytes.to_vec());
            heap.call(crate::ops::KEY, buffer, 0, 0)
        };
        let minus_one = key(
            &mut heap,
            [0x7f, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff],
        );
        let two_pow_64 = key(&mut heap, [0x81, 0, 0, 0, 0, 0, 0, 0, 0]);
        let zero = key(&mut heap, [0x80, 0, 0, 0, 0, 0, 0, 0, 0]);
        let mut a = 0;
        for (k, v) in [(two_pow_64, 3), (minus_one, 1), (zero, 2)] {
            a = call(&mut heap, SET, p, a, k, v);
            a = call(&mut heap, SET_MASK, p, a, k, 0);
        }
        assert_eq!(call(&mut heap, FIRST, p, a, 0, 0), minus_one);
        assert_eq!(call(&mut heap, NEXT, p, a, minus_one, 0), zero);
        assert_eq!(call(&mut heap, LAST, p, a, 0, 0), two_pow_64);
        let buffer = call(&mut heap, PATTERN, p, a, 0, 0);
        assert_eq!(
            heap.take_buffer(buffer),
            b"'{-1:1, 0:2, 18446744073709551616:3}"
        );
        let buffer = call(&mut heap, PATTERN, p & !(1 << 44), a, 0, 0);
        assert_eq!(
            heap.take_buffer(buffer),
            b"'{2361183241434822606847:1, 2361183241434822606848:2, 2379629985508532158464:3}"
        );
        let bytes_of = crate::ops::KEY_BYTES;
        assert_eq!(heap.call(bytes_of, two_pow_64, 0, 2), 0x8100);
        assert_eq!(heap.call(bytes_of, two_pow_64, 1, 8), 0);
        assert_eq!(heap.call(bytes_of, minus_one, 8, 8), 0xff00_0000_0000_0000);
        for bytes in [&[][..], &[0], &[0x80, 1], &[0xff; 20]] {
            assert_eq!(key_bytes(&key_string(bytes)), bytes);
            assert!(!key_string(bytes).contains(&0));
        }
    }

    #[test]
    fn associative_order_and_gc_follow_element_handles() {
        let mut heap = Heap::new();
        let p = parameter(32, true, 1, 2, 0, true, false, false);
        let string = heap.intern(b"live");
        let a = call(&mut heap, SET, p, 0, 3, string as u64);
        let b = call(&mut heap, SET, p, a, (-2i64) as u64, string as u64);
        assert_eq!(call(&mut heap, FIRST, p, b, 0, 0), (-2i64) as u64);
        assert_eq!(call(&mut heap, NEXT, p, b, (-2i64) as u64, 0), 3);
        let before = heap.clone();
        heap.collect([Root::object(b as Handle)]);
        assert!(!heap.same_contents(&before));
        assert!(heap.contains(string));
        assert!(!heap.containers.contains_key(&(a as Handle)));
        heap.collect([]);
        assert!(!heap.contains(string));
    }

    #[test]
    fn noop_set_skips_allocation_and_preserves_four_state_mask_writes() {
        // Two-state integer associative array: overwriting with the same value
        // allocates no handle, creates no superseded entry, and does not count
        // toward GC creation threshold.
        let mut heap = Heap::new();
        let p = parameter(8, true, 0, 2, 0, false, false, false);
        let a = counting(&mut heap, p, 32);
        let next_before = heap.next_object;
        let created_before = heap.created;
        let superseded_before = heap.superseded.len();
        assert_eq!(store(&mut heap, p, a, 5, 5), a);
        assert_eq!(heap.next_object, next_before);
        assert_eq!(heap.created, created_before);
        assert_eq!(heap.superseded.len(), superseded_before);

        // Shared snapshot heaps take the exact same no-op path, keeping
        // `same_contents` (including `next_object`) identical.
        let mut copied = heap.clone();
        assert_eq!(store(&mut heap, p, a, 5, 5), a);
        assert_eq!(store(&mut copied, p, a, 5, 5), a);
        assert!(heap.same_contents(&copied));

        // Four-state associative array: a no-op SET followed by a non-zero
        // SET_MASK must NOT mutate the original published container in place.
        let p4 = parameter(8, false, 0, 2, 0, false, false, false);
        let known = store(&mut heap, p4, 0, 7, 0x5a);
        let set_same = call(&mut heap, SET, p4, known, 7, 0x5a);
        assert_eq!(set_same, known);
        let unknown = call(&mut heap, SET_MASK, p4, set_same, 7, 0x0f);
        assert_ne!(unknown, known);
        assert_eq!(call(&mut heap, GET, p4, known, 7, 0), 0x5a);
        assert_eq!(call(&mut heap, GET_MASK, p4, known, 7, 0), 0);
        assert_eq!(call(&mut heap, GET, p4, unknown, 7, 0), 0x5a);
        assert_eq!(call(&mut heap, GET_MASK, p4, unknown, 7, 0), 0x0f);

        // Interleaved SET on another container overwrites `last_set`; a
        // subsequent non-zero SET_MASK on the no-op result must still allocate
        // a fresh handle instead of mutating the published container in place.
        let other = store(&mut heap, p4, 0, 1, 0x11);
        let set_same_interleaved = call(&mut heap, SET, p4, known, 7, 0x5a);
        assert_eq!(set_same_interleaved, known);
        let other_pending = call(&mut heap, SET, p4, other, 1, 0x22);
        let unknown_interleaved = call(&mut heap, SET_MASK, p4, set_same_interleaved, 7, 0x3c);
        let _other_done = call(&mut heap, SET_MASK, p4, other_pending, 1, 0);
        assert_ne!(unknown_interleaved, known);
        assert_eq!(call(&mut heap, GET, p4, known, 7, 0), 0x5a);
        assert_eq!(call(&mut heap, GET_MASK, p4, known, 7, 0), 0);
        assert_eq!(call(&mut heap, GET, p4, unknown_interleaved, 7, 0), 0x5a);
        assert_eq!(
            call(&mut heap, GET_MASK, p4, unknown_interleaved, 7, 0),
            0x3c
        );
        // Lookup entry for `known` remains valid after the interleaved update.
        assert_eq!(store(&mut heap, p4, 0, 7, 0x5a), known);

        // Same four-state mask write when the source container is shared
        // across a heap clone.
        let snapshot = heap.clone();
        let known2 = store(&mut heap, p4, 0, 9, 0x33);
        let snap2 = heap.clone();
        let set_same2 = call(&mut heap, SET, p4, known2, 9, 0x33);
        assert_eq!(set_same2, known2);
        let unknown2 = call(&mut heap, SET_MASK, p4, set_same2, 9, 0xf0);
        assert_ne!(unknown2, known2);
        assert_eq!(call(&mut heap, GET_MASK, p4, known2, 9, 0), 0);
        assert_eq!(call(&mut heap, GET_MASK, p4, unknown2, 9, 0), 0xf0);
        assert_eq!(call(&mut snap2.clone(), GET_MASK, p4, known2, 9, 0), 0);
        let _ = snapshot;

        // Four-state sequence: same non-zero mask update after no-op SET.
        let q4 = parameter(8, false, 0, 0, 0, false, false, false);
        let seq = call(&mut heap, NEW, q4, 2, 0, 0);
        let seq = store(&mut heap, q4, seq, 0, 0x12);
        let s_same = call(&mut heap, SET, q4, seq, 0, 0x12);
        assert_eq!(s_same, seq);
        let s_mask = call(&mut heap, SET_MASK, q4, s_same, 0, 0x03);
        assert_ne!(s_mask, seq);
        assert_eq!(call(&mut heap, GET_MASK, q4, seq, 0, 0), 0);
        assert_eq!(call(&mut heap, GET_MASK, q4, s_mask, 0, 0), 0x03);
    }

    #[test]
    fn superseded_reads_and_equality_avoid_materializing_short_chains() {
        let mut heap = Heap::new();
        let p = parameter(8, false, 0, 2, 0, false, false, false);
        let base = call(&mut heap, WITH_DEFAULT, p, 0, 0xaa, 0x55);
        let mut h = base;
        for k in 0..20u64 {
            h = store(&mut heap, p, h, k, k);
        }
        let snap = h;
        // Overwrite key 3 twice, insert new key 100, and leave key 7 untouched.
        let h1 = store(&mut heap, p, snap, 3, 0xee);
        let h2 = store(&mut heap, p, h1, 3, 0xdd);
        let h3 = store(&mut heap, p, h2, 100, 0x99);
        assert!(heap.superseded.contains_key(&(snap as Handle)));
        // Short-chain queries resolve without materializing `snap`.
        assert_eq!(call(&mut heap, GET, p, snap, 3, 0), 3);
        assert_eq!(call(&mut heap, GET_MASK, p, snap, 3, 0), 0);
        assert_eq!(call(&mut heap, EXISTS, p, snap, 100, 0), 0);
        assert_eq!(call(&mut heap, GET, p, snap, 100, 0), 0xaa);
        assert_eq!(call(&mut heap, GET_MASK, p, snap, 100, 0), 0x55);
        assert_eq!(call(&mut heap, GET, p, snap, 7, 0), 7);
        assert_eq!(call(&mut heap, EXISTS, p, snap, 7, 0), 1);
        assert!(heap.superseded.contains_key(&(snap as Handle)));

        // Returning to earlier contents over > 16 hops exercises both the
        // inline and overflow superseded-chain equality paths without cloning.
        let mut cur = h3;
        for step in 0..20u64 {
            cur = store(&mut heap, p, cur, 3, 0x10 + step);
        }
        cur = store(&mut heap, p, cur, 3, 0xdd);
        assert_eq!(cur, h3);
        assert!(heap.same_container(h3 as Handle, cur as Handle));
        assert!(!heap.same_container(snap as Handle, cur as Handle));
        assert!(!heap.same_container(h1 as Handle, cur as Handle));

        // Reading a chain longer than MAX_SUPERSEDED_READ_HOPS falls back to
        // materialization cleanly and returns exact results.
        let mut deep = snap;
        let mut cur = h3;
        for step in 0..40u64 {
            cur = store(&mut heap, p, cur, 200 + step, step);
        }
        assert_eq!(call(&mut heap, GET, p, deep, 3, 0), 3);
        assert_eq!(call(&mut heap, EXISTS, p, deep, 239, 0), 0);
        assert_eq!(call(&mut heap, GET, p, cur, 239, 0), 39);
        deep = cur;
        let _ = deep;
    }

    #[test]
    fn set_known_matches_set_plus_zero_set_mask_across_all_paths() {
        let mut heap = Heap::new();
        let p = parameter(8, true, 0, 2, 0, false, false, false);
        assert!(is_container_value_op(encode(SET_KNOWN, p)));

        // First store into empty handle (0) falls back cleanly and populates store_results.
        let h1 = call(&mut heap, SET_KNOWN, p, 0, 10, 0xaa);
        assert_eq!(call(&mut heap, GET, p, h1, 10, 0), 0xaa);
        assert_eq!(call(&mut heap, GET_MASK, p, h1, 10, 0), 0);

        // No-op store returns the same handle without allocating.
        assert_eq!(call(&mut heap, SET_KNOWN, p, h1, 10, 0xaa), h1);

        // Mutating unique live handle in place supersedes h1 and updates digest.
        let h2 = call(&mut heap, SET_KNOWN, p, h1, 20, 0xbb);
        assert_ne!(h2, h1);
        assert!(heap.superseded.contains_key(&(h1 as Handle)));
        assert_eq!(call(&mut heap, GET, p, h1, 20, 0), 0);
        assert_eq!(call(&mut heap, EXISTS, p, h1, 20, 0), 0);
        assert_eq!(call(&mut heap, GET, p, h2, 20, 0), 0xbb);
        assert_eq!(call(&mut heap, EXISTS, p, h2, 20, 0), 1);

        // Canonical deduplication: reverting key 20 or repeating identical store from h1.
        let h3 = call(&mut heap, SET_KNOWN, p, h2, 10, 0xcc);
        assert_eq!(call(&mut heap, SET_KNOWN, p, h3, 10, 0xaa), h2);
        assert_eq!(call(&mut heap, SET_KNOWN, p, h1, 20, 0xbb), h2);

        // Shared Arc (via heap clone) must not mutate the snapshot's contents.
        let snap = heap.clone();
        let h4 = call(&mut heap, SET_KNOWN, p, h2, 30, 0xdd);
        assert_eq!(call(&mut heap, GET, p, h4, 30, 0), 0xdd);
        assert_eq!(call(&mut snap.clone(), EXISTS, p, h2, 30, 0), 0);

        // Post-deserialization (unbuilt lookup table) rebuilds lookup before mutating.
        heap.container_lookup.clear();
        heap.container_lookup_built = false;
        let h5 = call(&mut heap, SET_KNOWN, p, h4, 30, 0xee);
        assert_eq!(call(&mut heap, SET_KNOWN, p, h5, 30, 0xdd), h4);

        // Non-int containers (sequence and string-keyed associative) fall back cleanly.
        let seq_p = parameter(8, true, 0, 0, 0, false, false, false);
        let seq = call(&mut heap, NEW, seq_p, 2, 0, 0);
        let seq = call(&mut heap, SET_KNOWN, seq_p, seq, 1, 0x77);
        assert_eq!(call(&mut heap, GET, seq_p, seq, 1, 0), 0x77);

        let str_p = parameter(8, true, 0, 2, 0, false, true, false);
        let k = heap.intern(b"alpha") as u64;
        let smap = call(&mut heap, SET_KNOWN, str_p, 0, k, 0x42);
        assert_eq!(call(&mut heap, GET, str_p, smap, k, 0), 0x42);
    }
}
