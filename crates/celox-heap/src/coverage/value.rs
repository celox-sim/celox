//! Sampled values as keys, and the matchers that find the bins of one.
//!
//! The key of a value of a coverpoint is its bits with the sign bit of a
//! signed type inverted, so that keys order as the values do whatever the
//! signedness. A coverpoint of at most 64 bits has `u64` keys and never
//! allocates when it is sampled; a wider one has [`BigUint`] keys.

use std::collections::{BTreeMap, BTreeSet};

use num_bigint::{BigInt, BigUint};
use serde::{Deserialize, Serialize};

use super::descriptor::RealKind;

/// A key of a coverpoint value.
pub(crate) trait Key: Clone + Ord + std::fmt::Debug {
    /// The key of bits `bits`, which fit the key type.
    fn from_bits(bits: &BigUint) -> Self;
    /// The key divided by `per`, which is not zero.
    fn quotient(&self, per: &Self) -> u64;
    /// The bits of the key that `care` has set.
    fn masked(&self, care: &Self) -> Self;
    /// The bits of the key.
    fn bits(&self) -> BigUint;
}

impl Key for u64 {
    fn from_bits(bits: &BigUint) -> Self {
        bits.iter_u64_digits().next().unwrap_or(0)
    }

    fn quotient(&self, per: &Self) -> u64 {
        self / per
    }

    fn masked(&self, care: &Self) -> Self {
        self & care
    }

    fn bits(&self) -> BigUint {
        BigUint::from(*self)
    }
}

impl Key for BigUint {
    fn from_bits(bits: &BigUint) -> Self {
        bits.clone()
    }

    fn quotient(&self, per: &Self) -> u64 {
        u64::try_from(self / per).unwrap_or(u64::MAX)
    }

    fn masked(&self, care: &Self) -> Self {
        self & care
    }

    fn bits(&self) -> BigUint {
        self.clone()
    }
}

/// The low `width` bits set.
pub(crate) fn ones(width: u32) -> BigUint {
    (BigUint::from(1u8) << width) - 1u8
}

/// The low `width` bits of a word set, for a width of at most 64.
pub(crate) fn low_ones(width: u32) -> u64 {
    if width >= 64 {
        u64::MAX
    } else {
        (1 << width) - 1
    }
}

/// What a key of a type of `width` bits differs from the bits of its value
/// by: the sign bit of a signed type.
pub(crate) fn bias(width: u32, signed: bool) -> BigUint {
    if signed && width != 0 {
        BigUint::from(1u8) << (width - 1)
    } else {
        BigUint::ZERO
    }
}

/// The value that the low `width` bits of `bits` are in a type of that
/// width and signedness.
pub(crate) fn numeric(bits: &BigUint, width: u32, signed: bool) -> BigInt {
    let bits = bits & ones(width);
    if signed && width != 0 && bits.bit(u64::from(width) - 1) {
        BigInt::from(bits) - (BigInt::from(1) << width)
    } else {
        BigInt::from(bits)
    }
}

/// The value of key `key` of a type of `width` bits.
pub(crate) fn value_of_key(key: &BigUint, width: u32, signed: bool) -> BigInt {
    BigInt::from(key.clone()) - BigInt::from(bias(width, signed))
}

/// Order-preserving bijection from non-NaN IEEE-754 `f64` (with `-0.0`
/// canonicalized to `+0.0`) onto contiguous `u64` keys with no gap between
/// negative and non-negative values (`key(-min_subnormal) + 1 == key(+0.0)`).
pub(crate) fn real_key(v: f64) -> Option<u64> {
    if v.is_nan() {
        return None;
    }
    let v = if v == 0.0 { 0.0 } else { v };
    let bits = v.to_bits();
    Some(if bits >> 63 == 0 {
        bits | (1u64 << 63)
    } else {
        bits.wrapping_neg()
    })
}

/// Inverse of [`real_key`].
pub(crate) fn real_of_key(key: u64) -> f64 {
    if key >= (1u64 << 63) {
        f64::from_bits(key & !(1u64 << 63))
    } else {
        f64::from_bits(key.wrapping_neg())
    }
}

/// Order-preserving bijection from non-NaN IEEE-754 `f32` (with `-0.0`
/// canonicalized to `+0.0`) onto contiguous `u32` keys.
pub(crate) fn shortreal_key(v: f32) -> Option<u32> {
    if v.is_nan() {
        return None;
    }
    let v = if v == 0.0 { 0.0 } else { v };
    let bits = v.to_bits();
    Some(if bits >> 31 == 0 {
        bits | (1u32 << 31)
    } else {
        bits.wrapping_neg()
    })
}

/// Inverse of [`shortreal_key`].
pub(crate) fn shortreal_of_key(key: u32) -> f32 {
    if key >= (1u32 << 31) {
        f32::from_bits(key & !(1u32 << 31))
    } else {
        f32::from_bits(key.wrapping_neg())
    }
}

/// Order-preserving key of `v` in real precision `kind`, or `None` for `NaN`.
pub(crate) fn float_key(kind: RealKind, v: f64) -> Option<u64> {
    match kind {
        RealKind::Real => real_key(v),
        RealKind::Shortreal => shortreal_key(v as f32).map(u64::from),
    }
}

/// Value of order-preserving key `key` in real precision `kind`.
pub(crate) fn float_of_key(kind: RealKind, key: u64) -> f64 {
    match kind {
        RealKind::Real => real_of_key(key),
        RealKind::Shortreal => f64::from(shortreal_of_key(key as u32)),
    }
}

/// Convert an order-preserving real key (`ResolvedItem::RealRange`) back into
/// raw IEEE-754 payload bits (64-bit for `Real`, zero-extended 32-bit for
/// `Shortreal`).
pub fn real_key_to_bits(kind: RealKind, key: u64) -> u64 {
    encode_real_bits(kind, float_of_key(kind, key))
}

/// Decode raw IEEE-754 payload bits for `kind` into `f64`.
pub(crate) fn decode_real_bits(kind: RealKind, bits: u64) -> f64 {
    match kind {
        RealKind::Real => f64::from_bits(bits),
        RealKind::Shortreal => f64::from(f32::from_bits(bits as u32)),
    }
}

/// Encode `v` into raw IEEE-754 payload bits for `kind` (zero-extended in `u64`).
pub(crate) fn encode_real_bits(kind: RealKind, v: f64) -> u64 {
    match kind {
        RealKind::Real => {
            let v = if v == 0.0 { 0.0 } else { v };
            v.to_bits()
        }
        RealKind::Shortreal => {
            let f = v as f32;
            let f = if f == 0.0 { 0.0 } else { f };
            u64::from(f.to_bits())
        }
    }
}

/// Format a real value concisely for bin names and diagnostic messages.
pub(crate) fn format_real(v: f64) -> String {
    if v.is_nan() {
        return "nan".to_string();
    }
    if v == 0.0 {
        return "0".to_string();
    }
    if v.is_infinite() {
        return if v.is_sign_negative() {
            "-inf".to_string()
        } else {
            "inf".to_string()
        };
    }
    format!("{v}")
}

/// Convert an arbitrary-width `BigInt` to its nearest IEEE-754 `f64`.
pub(crate) fn bigint_to_f64(value: &BigInt) -> f64 {
    if let Ok(n) = i64::try_from(value) {
        return n as f64;
    }
    if let Ok(n) = u64::try_from(value) {
        return n as f64;
    }
    value
        .to_string()
        .parse::<f64>()
        .unwrap_or(if value.sign() == num_bigint::Sign::Minus {
            f64::NEG_INFINITY
        } else {
            f64::INFINITY
        })
}

/// Convert the truncated integer part of a finite `f64` to its exact `BigInt`.
pub(crate) fn f64_trunc_to_bigint(v: f64) -> Option<BigInt> {
    if !v.is_finite() {
        return None;
    }
    let v = v.trunc();
    if v == 0.0 {
        return Some(BigInt::ZERO);
    }
    let bits = v.to_bits();
    let neg = bits >> 63 != 0;
    let exp = ((bits >> 52) & 0x7FF) as i32 - 1023;
    let mantissa = (bits & ((1u64 << 52) - 1)) | (1u64 << 52);
    let mag = if exp >= 52 {
        BigUint::from(mantissa) << (exp - 52) as usize
    } else if exp >= 0 {
        BigUint::from(mantissa >> (52 - exp))
    } else {
        BigUint::ZERO
    };
    let signed = BigInt::from(mag);
    Some(if neg { -signed } else { signed })
}

/// A key as a bin identity holds it: one word where it fits one. The order
/// is that of the keys.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub(crate) enum KeyValue {
    Narrow(u64),
    Wide(BigUint),
}

impl KeyValue {
    pub(crate) fn new(key: &BigUint) -> Self {
        match u64::try_from(key) {
            Ok(word) => Self::Narrow(word),
            Err(_) => Self::Wide(key.clone()),
        }
    }

    pub(crate) fn key(&self) -> BigUint {
        match self {
            Self::Narrow(word) => BigUint::from(*word),
            Self::Wide(key) => key.clone(),
        }
    }
}

/// The values `low..=high`, as keys, of bin `bin`.
pub(crate) struct Interval {
    pub low: BigUint,
    pub high: BigUint,
    pub bin: u32,
}

/// A value with x or z bits, as the bits of its two planes, of bin `bin`.
pub(crate) struct Exact {
    pub value: BigUint,
    pub mask: BigUint,
    pub bin: u32,
}

/// The values whose bits are those of `value` where `care` has a bit set,
/// of bin `bin`: a wildcard value (19.5.4) of more ranges of values than a
/// bin lists.
pub(crate) struct Wild {
    pub value: BigUint,
    pub care: BigUint,
    pub bin: u32,
}

/// The equal partition of all the keys of a coverpoint into its automatic
/// bins (19.5.3): `bins` bins from bin index `first`, each of `per` keys
/// but the last, which takes the rest.
pub(crate) struct Partition {
    pub per: BigUint,
    pub bins: u32,
    pub first: u32,
}

/// The values of the bins of a coverpoint.
#[derive(Default)]
pub(crate) struct Values {
    pub intervals: Vec<Interval>,
    pub exact: Vec<Exact>,
    pub wild: Vec<Wild>,
    pub partition: Option<Partition>,
}

/// The most pairs of overlapping bins that a matcher lists.
const MAX_OVERLAPS: usize = 64;

/// The pairs of bins that share a value.
#[derive(Default)]
pub(crate) struct Overlaps {
    pub pairs: BTreeSet<(u32, u32)>,
    /// Whether there are more pairs than these.
    pub more: bool,
}

impl Overlaps {
    /// Note that each two of `bins`, which are in order, share a value.
    pub(crate) fn add(&mut self, bins: &[u32]) {
        for (index, &first) in bins.iter().enumerate() {
            for &second in &bins[index + 1..] {
                let pair = if first <= second {
                    (first, second)
                } else {
                    (second, first)
                };
                if self.pairs.len() < MAX_OVERLAPS {
                    self.pairs.insert(pair);
                } else if !self.pairs.contains(&pair) {
                    self.more = true;
                    return;
                }
            }
        }
    }

    /// Merge another overlap set into `self`, honoring [`MAX_OVERLAPS`].
    pub(crate) fn merge(&mut self, other: Self) {
        self.more |= other.more;
        for pair in other.pairs {
            if self.pairs.len() < MAX_OVERLAPS {
                self.pairs.insert(pair);
            } else if !self.pairs.contains(&pair) {
                self.more = true;
                break;
            }
        }
    }
}

/// The matcher of a coverpoint with what making it found.
pub(crate) struct Matched {
    pub matcher: Matcher,
    /// By bin, whether the bin holds a value: a value of an ignore or
    /// illegal bin is one of no other bin (19.5.5, 19.5.6).
    pub holds: Vec<bool>,
    pub overlaps: Overlaps,
}

/// The matcher of a coverpoint, by the type of its keys.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) enum Matcher {
    Narrow(MatcherOf<u64>),
    Wide(MatcherOf<BigUint>),
}

impl Matcher {
    /// The matcher of a coverpoint of `width` bits and signedness `signed`
    /// with `bins` bins of the values `values`, where `removes` holds of the
    /// ignore and illegal bins, and with `overlaps` the pairs of bins that
    /// share a value. The values of a wildcard value that is kept as a
    /// pattern are not known here: they are removed from no bin, no bin
    /// removes them, and they overlap nothing.
    pub(crate) fn build(
        width: u32,
        signed: bool,
        bins: usize,
        values: Values,
        removes: &dyn Fn(u32) -> bool,
        overlaps: bool,
    ) -> Matched {
        let Values {
            intervals,
            mut exact,
            wild,
            partition,
        } = values;
        let mut holds = vec![false; bins];
        let mut found = Overlaps::default();
        let segments = segments(
            intervals,
            removes,
            &mut holds,
            overlaps.then_some(&mut found),
        );
        // A value that a bin lists twice is one value of the bin, as a
        // 2-state value is in one segment: a sample hits a bin once.
        exact.sort_unstable_by(|first, second| {
            (&first.value, &first.mask, first.bin).cmp(&(&second.value, &second.mask, second.bin))
        });
        exact.dedup_by(|second, first| {
            first.bin == second.bin && first.value == second.value && first.mask == second.mask
        });
        let mut kept = Vec::with_capacity(exact.len());
        let mut group: Vec<u32> = Vec::new();
        let mut at = 0;
        while at < exact.len() {
            let same = exact[at..]
                .iter()
                .take_while(|other| other.value == exact[at].value && other.mask == exact[at].mask)
                .count();
            group.clear();
            group.extend(exact[at..at + same].iter().map(|exact| exact.bin));
            if group.iter().any(|&bin| removes(bin)) {
                group.retain(|&bin| removes(bin));
            }
            if overlaps {
                found.add(&group);
            }
            for &bin in &group {
                holds[bin as usize] = true;
                kept.push(Exact {
                    value: exact[at].value.clone(),
                    mask: exact[at].mask.clone(),
                    bin,
                });
            }
            at += same;
        }
        for wild in &wild {
            holds[wild.bin as usize] = true;
        }
        if let Some(partition) = &partition {
            automatic_holds(width, partition, &segments, &mut holds);
        }
        let mut wild: Vec<(Wild, bool)> = wild
            .into_iter()
            .map(|wild| {
                // The pattern of the key: the sign bit of a key is
                // inverted.
                let removes = removes(wild.bin);
                let value = (&wild.value ^ bias(width, signed)) & &wild.care;
                (Wild { value, ..wild }, removes)
            })
            .collect();
        // The patterns of a bin follow each other, which is how a sample
        // that several of them match is found to hit the bin once, and a
        // pattern that a bin lists twice is one pattern of the bin.
        wild.sort_unstable_by(|(first, _), (second, _)| {
            (first.bin, &first.value, &first.care).cmp(&(second.bin, &second.value, &second.care))
        });
        wild.dedup_by(|(second, _), (first, _)| {
            first.bin == second.bin && first.value == second.value && first.care == second.care
        });
        let matcher = if width <= 64 {
            Self::Narrow(MatcherOf::new(segments, kept, wild, partition))
        } else {
            Self::Wide(MatcherOf::new(segments, kept, wild, partition))
        };
        Matched {
            matcher,
            holds,
            overlaps: found,
        }
    }

    /// Call `mark` with each bin that holds a value of the keys
    /// `low..=high` of a coverpoint of `width` bits, as often as it is found
    /// to. A value of an ignore or illegal bin is one of no other bin; what
    /// such a bin takes as a wildcard pattern is not known here and stays a
    /// value of the bins that hold it: whether an ignore or illegal bin
    /// takes a value of the keys so is what this returns.
    pub(crate) fn holding(
        &self,
        width: u32,
        low: &BigUint,
        high: &BigUint,
        mark: &mut dyn FnMut(u32),
    ) -> bool {
        match self {
            Self::Narrow(matcher) => matcher.holding(width, low, high, mark),
            Self::Wide(matcher) => matcher.holding(width, low, high, mark),
        }
    }

    /// The lists of bins that a value of a coverpoint of `width` bits is
    /// in, each once and ascending, with the empty list where a value is in
    /// no bin; `four_state` is whether the type has values with x or z
    /// bits. A wildcard pattern stands for a value of its bin alone: which
    /// other bins have the values it stands for is not known here.
    pub(crate) fn classes(&self, width: u32, four_state: bool) -> Vec<Vec<u32>> {
        match self {
            Self::Narrow(matcher) => matcher.classes(width, four_state),
            Self::Wide(matcher) => matcher.classes(width, four_state),
        }
    }

    /// Call `mark` with each bin that holds the value of bits `value` with
    /// the x and z bits `mask`, of which there are some.
    pub(crate) fn holding_exact(&self, value: &BigUint, mask: &BigUint, mark: &mut dyn FnMut(u32)) {
        match self {
            Self::Narrow(matcher) => {
                matcher.exact_hits(&u64::from_bits(value), &u64::from_bits(mask), mark)
            }
            Self::Wide(matcher) => matcher.exact_hits(value, mask, mark),
        }
    }

    /// Concrete values held by each bin in `0..bin_count` for which `wanted[bin]`
    /// is true. Returns `Err(())` if any wanted bin or any removing wildcard uses
    /// an unexpanded wildcard pattern.
    pub(crate) fn bin_values(
        &self,
        width: u32,
        bin_count: usize,
        wanted: &[bool],
    ) -> Result<Vec<BinKeyValues>, ()> {
        match self {
            Self::Narrow(matcher) => matcher.bin_values(width, bin_count, wanted),
            Self::Wide(matcher) => matcher.bin_values(width, bin_count, wanted),
        }
    }
}

/// Concrete values held by one coverpoint bin: sorted disjoint key ranges (2-state)
/// and unique `(value, mask)` patterns (4-state with x/z bits).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct BinKeyValues {
    pub ranges: Vec<(BigUint, BigUint)>,
    pub exact: Vec<(BigUint, BigUint)>,
}

impl BinKeyValues {
    /// Total number of distinct values held by this bin.
    pub(crate) fn count(&self) -> BigUint {
        let range_count: BigUint = self.ranges.iter().map(|(low, high)| high - low + 1u8).sum();
        range_count + BigUint::from(self.exact.len())
    }

    /// The `(value, mask)` planes of the value at `index` (`0 <= index < count()`).
    pub(crate) fn planes(
        &self,
        mut index: BigUint,
        ty: super::descriptor::ValueType,
    ) -> (BigUint, BigUint) {
        for (low, high) in &self.ranges {
            let len = high - low + 1u8;
            if index < len {
                let key = low + index;
                if let Some(kind) = ty.real {
                    let k = u64::from_bits(&key);
                    let bits = encode_real_bits(kind, float_of_key(kind, k));
                    return (BigUint::from(bits), BigUint::ZERO);
                }
                return (key ^ bias(ty.width, ty.signed), BigUint::ZERO);
            }
            index -= len;
        }
        let pos = usize::try_from(&index).expect("exact value index fits usize");
        self.exact[pos].clone()
    }

    /// Push a sorted key interval, coalescing adjacent ranges.
    fn push_range(&mut self, low: BigUint, high: BigUint) {
        if low > high {
            return;
        }
        if let Some((_, last_high)) = self.ranges.last_mut()
            && &*last_high + 1u8 == low
        {
            *last_high = high;
        } else {
            self.ranges.push((low, high));
        }
    }
}

/// The lowest key from `low` on, of a type of `width` bits, whose bits are
/// those of `value` where `care` has a bit set.
fn lowest_match(low: &BigUint, value: &BigUint, care: &BigUint, width: u32) -> Option<BigUint> {
    if &(low & care) == value {
        return Some(low.clone());
    }
    // A higher key has a 1 where `low` has a 0, the bits of `low` above
    // that bit and the lowest bits there are below it. The lowest such bit
    // gives the lowest key: the others have a 1 above it where it has the 0
    // of `low`.
    for bit in 0..u64::from(width) {
        if low.bit(bit) || (care.bit(bit) && !value.bit(bit)) {
            continue;
        }
        let above = |bits: &BigUint| (bits >> (bit + 1)) << (bit + 1);
        if above(&(low & care)) != above(value) {
            continue;
        }
        let below = value & ones(bit as u32);
        return Some(above(low) | (BigUint::from(1u8) << bit) | below);
    }
    None
}

/// A run of keys that the same bins hold.
struct Run {
    low: BigUint,
    high: BigUint,
    bins: Vec<u32>,
    /// Whether an ignore or illegal bin holds the keys: `bins` are those
    /// then.
    removed: bool,
}

/// The disjoint runs of keys that the same bins hold, in key order. In
/// `holds` the bins that hold a key are noted, and in `overlaps` the pairs
/// of bins that share one.
fn segments(
    intervals: Vec<Interval>,
    removes: &dyn Fn(u32) -> bool,
    holds: &mut [bool],
    mut overlaps: Option<&mut Overlaps>,
) -> Vec<Run> {
    // Where a bin starts or stops holding keys: stops sort first.
    let mut events: Vec<(BigUint, bool, u32)> = Vec::with_capacity(intervals.len() * 2);
    for interval in intervals {
        if interval.low > interval.high {
            continue;
        }
        events.push((interval.high + 1u8, false, interval.bin));
        events.push((interval.low, true, interval.bin));
    }
    events.sort_unstable();
    let mut segments: Vec<Run> = Vec::new();
    // The bins that hold the keys from `from` on, with how many of their
    // ranges do, and how many of them are ignore and illegal bins.
    let mut active: BTreeMap<u32, u32> = BTreeMap::new();
    let mut removing = 0usize;
    let mut from = BigUint::ZERO;
    for (at, start, bin) in events {
        if at != from {
            if !active.is_empty() {
                let removed = removing != 0;
                let bins: Vec<u32> = active
                    .keys()
                    .copied()
                    .filter(|&bin| !removed || removes(bin))
                    .collect();
                // Two runs that the same bins hold and that touch are one.
                match segments.last_mut() {
                    Some(last) if last.bins == bins && &last.high + 1u8 == from => {
                        last.high = &at - 1u8;
                    }
                    _ => {
                        for &bin in &bins {
                            holds[bin as usize] = true;
                        }
                        if let Some(overlaps) = overlaps.as_deref_mut() {
                            overlaps.add(&bins);
                        }
                        segments.push(Run {
                            low: from,
                            high: &at - 1u8,
                            bins,
                            removed,
                        });
                    }
                }
            }
            from = at;
        }
        if start {
            let count = active.entry(bin).or_default();
            if *count == 0 && removes(bin) {
                removing += 1;
            }
            *count += 1;
        } else if let Some(count) = active.get_mut(&bin) {
            *count -= 1;
            if *count == 0 {
                active.remove(&bin);
                if removes(bin) {
                    removing -= 1;
                }
            }
        }
    }
    segments
}

/// Note in `holds` the automatic bins of `partition` that hold a key of a
/// coverpoint of `width` bits once the keys of the removed runs of
/// `segments` are none of theirs.
fn automatic_holds(width: u32, partition: &Partition, segments: &[Run], holds: &mut [bool]) {
    let last = partition.bins - 1;
    let top = ones(width);
    let bin_of = |key: &BigUint| {
        u32::try_from(key / &partition.per)
            .unwrap_or(u32::MAX)
            .min(last)
    };
    let low_of = |bin: u32| &partition.per * bin;
    let high_of = |bin: u32| {
        if bin == last {
            top.clone()
        } else {
            &partition.per * (bin + 1) - 1u8
        }
    };
    for bin in 0..partition.bins {
        holds[(partition.first + bin) as usize] = true;
    }
    // The keys removed from the bin being looked at: runs are in key
    // order, so those of a bin follow each other.
    let mut current: Option<(u32, BigUint)> = None;
    let finish = |current: Option<(u32, BigUint)>, holds: &mut [bool]| {
        if let Some((bin, removed)) = current
            && removed == high_of(bin) - low_of(bin) + 1u8
        {
            holds[(partition.first + bin) as usize] = false;
        }
    };
    for run in segments.iter().filter(|run| run.removed) {
        for bin in bin_of(&run.low)..=bin_of(&run.high) {
            let low = low_of(bin).max(run.low.clone());
            let high = high_of(bin).min(run.high.clone());
            let count = high - low + 1u8;
            match &mut current {
                Some((at, removed)) if *at == bin => *removed += count,
                _ => {
                    finish(current.take(), holds);
                    current = Some((bin, count));
                }
            }
        }
    }
    finish(current, holds);
}

/// The keys `low..=high`, which the bins `hits[first..first + count]` hold.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Segment<K> {
    low: K,
    high: K,
    first: u32,
    count: u32,
    /// Whether the keys are those of an ignore or illegal bin, and so of no
    /// other bin.
    removed: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Pattern<K> {
    value: K,
    mask: K,
    bin: u32,
}

/// The keys that are `value` in the bits of `care`, of bin `bin`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct WildPattern<K> {
    value: K,
    care: K,
    bin: u32,
    /// Whether the bin is an ignore or illegal bin.
    removes: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Auto<K> {
    per: K,
    bins: u32,
    first: u32,
}

/// The bins of the values of a coverpoint with keys of type `K`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct MatcherOf<K> {
    /// Sorted and disjoint.
    segments: Vec<Segment<K>>,
    /// The bins of the segments: those of one segment are in ascending
    /// order, each once.
    hits: Vec<u32>,
    /// The values with x or z bits, which only an equal value matches
    /// (19.5.4). No two are equal in one bin, and where an ignore or
    /// illegal bin has a value no other bin has it.
    patterns: Vec<Pattern<K>>,
    /// The wildcard values that are no ranges, in the order of their bins.
    wild: Vec<WildPattern<K>>,
    auto: Option<Auto<K>>,
}

impl<K: Key> MatcherOf<K> {
    fn new(
        segments: Vec<Run>,
        exact: Vec<Exact>,
        wild: Vec<(Wild, bool)>,
        partition: Option<Partition>,
    ) -> Self {
        let mut hits = Vec::new();
        let segments = segments
            .into_iter()
            .map(|run| {
                let first = hits.len() as u32;
                hits.extend_from_slice(&run.bins);
                Segment {
                    low: K::from_bits(&run.low),
                    high: K::from_bits(&run.high),
                    first,
                    count: run.bins.len() as u32,
                    removed: run.removed,
                }
            })
            .collect();
        Self {
            segments,
            hits,
            patterns: exact
                .into_iter()
                .map(|exact| Pattern {
                    value: K::from_bits(&exact.value),
                    mask: K::from_bits(&exact.mask),
                    bin: exact.bin,
                })
                .collect(),
            wild: wild
                .into_iter()
                .map(|(wild, removes)| WildPattern {
                    value: K::from_bits(&wild.value),
                    care: K::from_bits(&wild.care),
                    bin: wild.bin,
                    removes,
                })
                .collect(),
            // One bin takes every key, and the number of keys of a 64-bit
            // type does not fit a key.
            auto: partition.map(|partition| Auto {
                per: if partition.bins == 1 {
                    K::from_bits(&BigUint::from(1u8))
                } else {
                    K::from_bits(&partition.per)
                },
                bins: partition.bins,
                first: partition.first,
            }),
        }
    }

    /// Call `hit` with each bin that holds the value of key `key`, which
    /// has no x or z bit, and with whether the value is one of an ignore or
    /// illegal bin: it is a value of no other bin then, though a wildcard
    /// value may name one that had it. A bin is named once, however many
    /// of its values the value is (19.5).
    pub(crate) fn hits(&self, key: &K, mut hit: impl FnMut(u32, bool)) {
        let at = self.segments.partition_point(|segment| segment.high < *key);
        let segment = self.segments.get(at).filter(|segment| segment.low <= *key);
        let matches = |wild: &WildPattern<K>| key.masked(&wild.care) == wild.value;
        let removed = segment.is_some_and(|segment| segment.removed)
            || self.wild.iter().any(|wild| wild.removes && matches(wild));
        if !removed && let Some(auto) = &self.auto {
            let index = if auto.bins == 1 {
                0
            } else {
                key.quotient(&auto.per).min(u64::from(auto.bins - 1)) as u32
            };
            hit(auto.first + index, removed);
        }
        let listed = segment.map_or(&[][..], |segment| {
            let first = segment.first as usize;
            &self.hits[first..first + segment.count as usize]
        });
        for &bin in listed {
            hit(bin, removed);
        }
        // A bin that a pattern names may be one of the segment, or the bin
        // of the pattern before.
        let mut last = None;
        for wild in &self.wild {
            if last != Some(wild.bin) && matches(wild) {
                last = Some(wild.bin);
                if listed.binary_search(&wild.bin).is_err() {
                    hit(wild.bin, removed);
                }
            }
        }
    }

    /// See [`Matcher::holding`].
    fn holding(
        &self,
        width: u32,
        low: &BigUint,
        high: &BigUint,
        mark: &mut dyn FnMut(u32),
    ) -> bool {
        if low > high {
            return false;
        }
        let (first, last) = (K::from_bits(low), K::from_bits(high));
        let start = self
            .segments
            .partition_point(|segment| segment.high < first);
        let meeting = self.segments[start..]
            .iter()
            .take_while(|segment| segment.low <= last);
        // The runs of the keys that no ignore or illegal bin holds.
        let mut kept: Vec<(BigUint, BigUint)> = Vec::new();
        let mut from = Some(low.clone());
        for segment in meeting {
            if !segment.removed {
                let first = segment.first as usize;
                for &bin in &self.hits[first..first + segment.count as usize] {
                    mark(bin);
                }
                continue;
            }
            let Some(start) = from.take() else {
                break;
            };
            let (removed_low, removed_high) = (segment.low.bits(), segment.high.bits());
            if removed_low > start {
                kept.push((start, removed_low - 1u8));
            }
            if removed_high < *high {
                from = Some(removed_high + 1u8);
            }
        }
        if let Some(start) = from {
            kept.push((start, high.clone()));
        }
        if let Some(auto) = &self.auto {
            let index = |key: &BigUint| {
                if auto.bins == 1 {
                    0
                } else {
                    K::from_bits(key)
                        .quotient(&auto.per)
                        .min(u64::from(auto.bins - 1)) as u32
                }
            };
            // The bins of the runs are in order, and one bin may be that of
            // the end of a run and of the start of the next.
            let mut next = 0;
            for (low, high) in &kept {
                for bin in index(low).max(next)..=index(high) {
                    mark(auto.first + bin);
                }
                next = index(high) + 1;
            }
        }
        let mut last_bin = None;
        let mut removed = false;
        for wild in &self.wild {
            if wild.removes && removed || !wild.removes && last_bin == Some(wild.bin) {
                continue;
            }
            let (value, care) = (wild.value.bits(), wild.care.bits());
            if kept.iter().any(|(low, high)| {
                lowest_match(low, &value, &care, width).is_some_and(|key| key <= *high)
            }) {
                if wild.removes {
                    removed = true;
                } else {
                    last_bin = Some(wild.bin);
                    mark(wild.bin);
                }
            }
        }
        removed
    }

    /// See [`Matcher::classes`].
    fn classes(&self, width: u32, four_state: bool) -> Vec<Vec<u32>> {
        let mut classes: BTreeSet<Vec<u32>> = BTreeSet::new();
        let mut covered = BigUint::ZERO;
        for segment in &self.segments {
            let first = segment.first as usize;
            classes.insert(self.hits[first..first + segment.count as usize].to_vec());
            covered += segment.high.bits() - segment.low.bits() + 1u8;
        }
        // The patterns of one value follow each other.
        let mut at = 0;
        while at < self.patterns.len() {
            let pattern = &self.patterns[at];
            let same: Vec<u32> = self.patterns[at..]
                .iter()
                .take_while(|other| other.value == pattern.value && other.mask == pattern.mask)
                .map(|other| other.bin)
                .collect();
            at += same.len();
            let mut bins = same;
            bins.sort_unstable();
            bins.dedup();
            classes.insert(bins);
        }
        for wild in &self.wild {
            classes.insert(vec![wild.bin]);
        }
        // A 4-state type has 4^width - 2^width values with x or z bits, of
        // which the patterns list some, each once; a type of more than 31
        // bits has more than any list holds.
        let unlisted_unknown = four_state && {
            let listed: BTreeSet<(BigUint, BigUint)> = self
                .patterns
                .iter()
                .map(|pattern| (pattern.value.bits(), pattern.mask.bits()))
                .filter(|(_, mask)| *mask != BigUint::ZERO)
                .collect();
            width > 31 || (listed.len() as u64) < (1u64 << (2 * width)) - (1u64 << width)
        };
        if covered < BigUint::from(1u8) << width || unlisted_unknown {
            classes.insert(Vec::new());
        }
        classes.into_iter().collect()
    }

    /// Call `hit` with each bin that holds the value of bits `value` with
    /// the x and z bits `mask`, of which there are some: once for a bin,
    /// as its patterns differ.
    pub(crate) fn exact_hits(&self, value: &K, mask: &K, mut hit: impl FnMut(u32)) {
        for pattern in &self.patterns {
            if pattern.value == *value && pattern.mask == *mask {
                hit(pattern.bin);
            }
        }
    }

    /// See [`Matcher::bin_values`].
    fn bin_values(
        &self,
        width: u32,
        bin_count: usize,
        wanted: &[bool],
    ) -> Result<Vec<BinKeyValues>, ()> {
        if self
            .wild
            .iter()
            .any(|wild| wild.removes || wanted.get(wild.bin as usize).copied().unwrap_or(false))
        {
            return Err(());
        }
        let mut out = vec![BinKeyValues::default(); bin_count];
        for segment in &self.segments {
            if segment.removed {
                continue;
            }
            let (low, high) = (segment.low.bits(), segment.high.bits());
            let first = segment.first as usize;
            for &bin in &self.hits[first..first + segment.count as usize] {
                if wanted.get(bin as usize).copied().unwrap_or(false) {
                    out[bin as usize].push_range(low.clone(), high.clone());
                }
            }
        }
        if let Some(auto) = &self.auto {
            let last = auto.bins - 1;
            let top = ones(width);
            let per = auto.per.bits();
            for i in 0..auto.bins {
                let bin = (auto.first + i) as usize;
                if !wanted.get(bin).copied().unwrap_or(false) {
                    continue;
                }
                let low = if auto.bins == 1 {
                    BigUint::ZERO
                } else {
                    &per * i
                };
                let high = if i == last {
                    top.clone()
                } else {
                    &per * (i + 1) - 1u8
                };
                let (low_k, high_k) = (K::from_bits(&low), K::from_bits(&high));
                let start = self
                    .segments
                    .partition_point(|segment| segment.high < low_k);
                let mut from = Some(low);
                for segment in self.segments[start..]
                    .iter()
                    .take_while(|segment| segment.low <= high_k)
                {
                    if !segment.removed {
                        continue;
                    }
                    let Some(cur) = from.take() else {
                        break;
                    };
                    let (rem_low, rem_high) = (segment.low.bits(), segment.high.bits());
                    if rem_low > cur {
                        out[bin].push_range(cur, rem_low - 1u8);
                    }
                    if rem_high < high {
                        from = Some(rem_high + 1u8);
                    }
                }
                if let Some(cur) = from {
                    out[bin].push_range(cur, high);
                }
            }
        }
        for pattern in &self.patterns {
            if wanted.get(pattern.bin as usize).copied().unwrap_or(false) {
                out[pattern.bin as usize]
                    .exact
                    .push((pattern.value.bits(), pattern.mask.bits()));
            }
        }
        Ok(out)
    }
}
