//! Shared physical simulation-state layout contracts.
//!
//! These types and offsets form the ABI between layout construction, generated
//! code, and runtime state access. They contain no frontend or backend IR.

use celox_design::{
    AbsoluteAddrBase, RegionedAbsoluteAddrBase, RuntimeEventSite, SPARSE_WORKING_REGION,
    STABLE_REGION,
};
use fxhash::{FxHashMap as HashMap, FxHashSet as HashSet};
use serde::{Deserialize, Serialize};
use std::hash::Hash;

mod layered;
mod settle;
mod trace;
pub use layered::LayeredMap;
pub use settle::{SettleLayout, SettleObject, SettleProfile};
pub use trace::{TRACE_GROUP_BYTES, TraceLayout};

pub const RUNTIME_EVENT_CAPACITY: usize = 1024;
pub const RUNTIME_EVENT_WRITING: u64 = u64::MAX;
pub const STATE_HEADER_SIZE: usize = 48;
pub const STATE_HEADER_RUNTIME_EVENT_ADDR_OFFSET: usize = 0;
/// Remaining iterations for an in-function native tick loop.
#[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
pub const STATE_HEADER_NATIVE_LOOP_REMAINING_OFFSET: usize = 8;
#[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
pub const STATE_HEADER_NATIVE_LOOP_EVENT_SEQ_OFFSET: usize = 24;
#[cfg_attr(target_arch = "wasm32", allow(dead_code))]
pub const STATE_HEADER_COMB_CAPTURE_ENABLED_ADDR_OFFSET: usize = 16;
/// Address of the table of extern function pointers called by `ExternCall`.
pub const STATE_HEADER_EXTERN_FUNCTIONS_ADDR_OFFSET: usize = 32;
/// Address of the simulator's heap, which the heap helper operates on.
pub const STATE_HEADER_HEAP_ADDR_OFFSET: usize = 40;
/// Runtime-event write sequence observed when a native tick batch starts.
pub const RUNTIME_EVENT_HEADER_SIZE: usize = 8;
pub const RUNTIME_EVENT_SLOT_SEQ_OFFSET: usize = 0;
pub const RUNTIME_EVENT_SLOT_SITE_OFFSET: usize = 8;
pub const RUNTIME_EVENT_SLOT_ARG_COUNT_OFFSET: usize = 16;
pub const RUNTIME_EVENT_SLOT_PAYLOAD_OFFSET: usize = 24;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RuntimeEventArgLayout {
    pub value_word_offset: usize,
    pub mask_word_offset: usize,
    pub word_count: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RuntimeEventSiteLayout {
    pub args: Vec<RuntimeEventArgLayout>,
    pub payload_words: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SparseWorkingLayout {
    pub active_index: usize,
    pub chunk_count: usize,
    pub dirty_words_offset: usize,
    pub dirty_word_count: usize,
    pub summary_words_offset: usize,
    pub summary_word_count: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum MemoryLayoutMode {
    Packed,
    ElementStrided,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct UnpackedArrayLayout {
    pub element_width: usize,
    pub element_count: usize,
    pub element_stride: usize,
    pub plane_size: usize,
}

/// One semantic state object that requires stable storage.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StateObjectLayout<A> {
    pub address: A,
    pub width: usize,
    pub is_4state: bool,
}

/// Semantic constraints produced by optimization and consumed when physical
/// state layout is finalized.
///
/// This deliberately contains no physical offsets.  Alias pairs state that
/// two semantic objects may share one stable-state home; layout construction
/// still validates representation compatibility before applying the pair.
#[derive(Debug, Clone)]
pub struct LayoutRequirements<A> {
    state_aliases: HashMap<A, A>,
    sensed_signals: HashMap<A, A>,
}

impl<A> Default for LayoutRequirements<A> {
    fn default() -> Self {
        Self {
            state_aliases: HashMap::default(),
            sensed_signals: HashMap::default(),
        }
    }
}

impl<A> LayoutRequirements<A> {
    pub fn state_aliases(&self) -> &HashMap<A, A> {
        &self.state_aliases
    }

    pub fn state_aliases_mut(&mut self) -> &mut HashMap<A, A> {
        &mut self.state_aliases
    }

    pub fn sensed_signals(&self) -> &HashMap<A, A> {
        &self.sensed_signals
    }

    pub fn sensed_signals_mut(&mut self) -> &mut HashMap<A, A> {
        &mut self.sensed_signals
    }

    pub fn is_empty(&self) -> bool {
        self.state_aliases.is_empty() && self.sensed_signals.is_empty()
    }

    pub fn clear(&mut self) {
        self.state_aliases.clear();
        self.sensed_signals.clear();
    }
}

/// Common coherence-isolation boundary, including CPUs with 256-byte lines.
/// Smaller-line CPUs use the same layout; objects within a lane segment
/// remain packed rather than each receiving this alignment.
pub const LANE_SEGMENT_ALIGN: usize = 256;
/// The most bytes generated code may access past the last byte of the plane
/// an access names. Native code widens a sub-word read-modify-write by up to
/// eight bytes for a dynamic store plus its trailing byte; Cranelift's
/// multi-word load reads whole 64-bit words from the word holding the first
/// bit and one word past its last chunk, at most `8 * (ceil(width / 64) +
/// 1)` bytes for a plane of `ceil(width / 8)`, so at most 15 bytes past it.
/// Storage that ends where unrelated or no storage follows keeps this many
/// bytes after it.
///
/// The bytes past a plane are masked off; the bits of a plane's last byte
/// past its width are not: they are zero, and generated code may read that
/// byte whole. Every tier keeps them zero: a store writes only the bits of
/// the value, and a plane's storage starts zero and is no other value's. A
/// frame slot's storage (`celox_sir::FrameSlot`), which earlier frames
/// leave other bytes in, is cleared by its stores instead.
pub const MAX_ACCESS_OVERREACH: usize = 16;
/// Minimum gap after a lane segment, which keeps the accesses that reach
/// past an object inside storage owned by the same lane.
pub const LANE_SEGMENT_GUARD: usize = MAX_ACCESS_OVERREACH;

/// Lanes that write each state home in lane-partitioned kernels, as a bit
/// set per object. An absent object is not written by any partitioned unit.
#[derive(Debug, Clone)]
pub struct LaneWriters<A> {
    pub stable: HashMap<A, u64>,
    pub working: HashMap<A, u64>,
    pub sparse: HashMap<A, u64>,
}

impl<A> Default for LaneWriters<A> {
    fn default() -> Self {
        Self {
            stable: HashMap::default(),
            working: HashMap::default(),
            sparse: HashMap::default(),
        }
    }
}

impl<A> LaneWriters<A> {
    pub fn is_empty(&self) -> bool {
        self.stable.is_empty() && self.working.is_empty() && self.sparse.is_empty()
    }
}

/// Complete, backend-independent input to physical layout construction.
///
/// The compiler facade adapts its phase artifacts into this value. Layout
/// construction therefore never needs to inspect frontend IR, optimizer plans,
/// or a mixed compiler `Program`.
#[derive(Debug, Clone)]
pub struct LayoutInput<A> {
    pub state_objects: Vec<StateObjectLayout<A>>,
    pub working_addresses: Vec<A>,
    pub sparse_addresses: Vec<A>,
    pub unpacked_arrays: HashMap<A, UnpackedArrayLayout>,
    pub requirements: LayoutRequirements<A>,
    pub ff_referenced_addresses: HashSet<A>,
    pub num_events: usize,
    pub runtime_event_sites: Vec<RuntimeEventSite>,
    /// Writer lanes of state homes in lane-partitioned kernels. Homes written
    /// by exactly one lane are placed in that lane's segment; homes written by
    /// several lanes are isolated in their own segment.
    pub lane_writers: LaneWriters<A>,
    /// Rank of each state home in the order the per-tick code first accesses
    /// it. Homes are placed in rank order so data used together shares cache
    /// lines and is read in address order; unranked homes go last.
    pub access_rank: HashMap<A, u32>,
    /// The bytes of frames to reserve for function calls, when the program
    /// calls function units; see [`CallStackLayout`].
    pub call_stack: Option<usize>,
}

/// Where the frames of function calls live: inside the state image, so that
/// generated code reaches them from the memory pointer as it does the state.
///
/// The region starts with the current call depth, a `u64` that is zero
/// whenever no call is running; each call increments it before entering the
/// callee and restores it after the callee returns, whatever its status. The
/// frames follow: the frame of a call based `frame` bytes into the stack
/// starts at [`Self::base_offset`]` + frame`. A guard of
/// [`CALL_STACK_GUARD`] bytes after the frames keeps every access of a slot
/// that ends the stack inside the image, the word that generated code reads
/// past an access's last chunk included.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct CallStackLayout {
    /// Offset of the call depth.
    pub depth_offset: usize,
    /// Offset of the first byte of the frames, eight-byte aligned.
    pub base_offset: usize,
    /// The bytes the frames may occupy.
    pub size: usize,
}

/// Bytes kept after the call stack's frames, see [`CallStackLayout`]: the
/// image may end there, after a slot that ends the stack.
pub const CALL_STACK_GUARD: usize = MAX_ACCESS_OVERREACH;

/// Adapter implemented by the phase artifact that precedes physical layout.
pub trait LayoutSource<A> {
    fn layout_input(&self, mode: MemoryLayoutMode) -> LayoutInput<A>;
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(bound(
    serialize = "A: Serialize + Eq + Hash",
    deserialize = "A: Deserialize<'de> + Eq + Hash"
))]
pub struct MemoryLayout<A> {
    /// Present only in builds that record waveforms.
    pub trace: Option<TraceLayout>,
    /// Present when the combinational settle is partitioned.
    #[serde(default)]
    pub settle: Option<SettleLayout>,
    pub four_state: bool,
    pub mode: MemoryLayoutMode,
    /// Stable region offsets. Includes all declared state objects.
    pub offsets: LayeredMap<A, usize>,
    pub widths: LayeredMap<A, usize>,
    /// Whether each state object has a four-state source type.
    pub is_4states: LayeredMap<A, bool>,
    pub unpacked_arrays: HashMap<A, UnpackedArrayLayout>,
    /// Exclusive end of the stable objects, including any prefix.
    pub total_size: usize,

    /// Working region offsets. Includes only actually-used state objects.
    pub working_offsets: HashMap<A, usize>,
    pub working_base_offset: usize,
    /// Copy-on-write next-state data for dynamically addressed FF targets.
    pub sparse_offsets: HashMap<A, usize>,
    pub sparse_base_offset: usize,
    pub sparse_layouts: HashMap<A, SparseWorkingLayout>,
    pub sparse_active_bits_offset: usize,
    pub sparse_active_capacity: usize,
    pub merged_total_size: usize,

    pub triggered_bits_offset: usize,
    pub triggered_bits_total_size: usize,

    pub scratch_base_offset: usize,
    pub scratch_size: usize,

    pub runtime_event_capacity: usize,
    pub runtime_event_slot_size: usize,
    pub runtime_event_buffer_size: usize,
    pub runtime_event_site_layouts: Vec<RuntimeEventSiteLayout>,
    /// Present when the program calls function units.
    #[serde(default)]
    pub call_stack: Option<CallStackLayout>,
}

type PhysicalLayoutObject<A> = (A, usize, bool, usize, usize);

/// Objects larger than this are placed after the smaller objects of their
/// run, so they do not spread the small, frequently accessed homes across
/// more cache lines.
const LARGE_OBJECT_BYTES: usize = 256;

/// How far behind the end of a run a padding hole may still be filled.
/// Filling only nearby holes keeps objects close to their access-order
/// neighbours.
const HOLE_REACH: usize = 128;

fn sort_layout_objects<A: Copy + Ord + Hash>(
    objects: &mut [PhysicalLayoutObject<A>],
    access_rank: &HashMap<A, u32>,
) {
    // Small accessed homes come first in access order, then large accessed
    // homes in access order, then homes the per-tick code never touches.
    // Unranked homes pack by decreasing alignment, which avoids padding.
    // Ties use semantic-address order so randomized input maps cannot
    // perturb every physical offset and the generated machine code that
    // embeds it.
    objects.sort_unstable_by_key(|&(address, _, _, size, alignment)| {
        match access_rank.get(&address) {
            Some(&rank) => (u8::from(size > LARGE_OBJECT_BYTES), rank, 0, address),
            None => (2, 0, usize::MAX - alignment, address),
        }
    });
}

/// Apply compatible identity copies to their final stable homes. The SIR
/// cleanup checks each edge against the resulting offsets. Copying an
/// intermediate offset before it moves could leave two aliases sharing a
/// home that neither of their edges identifies.
fn apply_state_aliases<A: Copy + Eq + Hash>(
    offsets: &mut HashMap<A, usize>,
    aliases: &HashMap<A, A>,
) {
    let mut resolved = HashMap::default();
    let mut path = Vec::new();
    for &alias in aliases.keys() {
        let mut current = alias;
        let home = loop {
            let Some(&next) = aliases.get(&current) else {
                break offsets.get(&current).copied();
            };
            if let Some(&home) = resolved.get(&current) {
                break home;
            }
            // A repeated visit before finding a root sees None. Leave
            // cycles and all paths into them at their original offsets.
            resolved.insert(current, None);
            path.push(current);
            current = next;
        };
        if let Some(offset) = home {
            for &address in &path {
                resolved.insert(address, Some(offset));
                offsets.insert(address, offset);
            }
        }
        path.clear();
    }
}

/// Place sorted objects of one region starting at `start`.
///
/// Objects written by no lane-partitioned unit are packed first. Every lane's
/// objects then follow in their own segment, and every object written by more
/// than one lane gets a segment of its own. A segment starts on a
/// [`LANE_SEGMENT_ALIGN`] boundary at least [`LANE_SEGMENT_GUARD`] bytes after
/// the previous one, and the region ends with the same gap, so no access
/// widened past one lane's object reaches storage written by another lane.
/// Without writer information this is the ordinary packed placement.
///
/// Within a run, objects keep their sorted order. An object that fits in the
/// alignment padding left shortly before the end of the run fills it instead.
fn place_region<A: Copy + Eq + Hash>(
    objects: Vec<PhysicalLayoutObject<A>>,
    writers: &HashMap<A, u64>,
    start: usize,
    mut extent: impl FnMut(&PhysicalLayoutObject<A>) -> usize,
    mut place: impl FnMut(&PhysicalLayoutObject<A>, usize),
) -> usize {
    // The ordered input already holds the common run on a single lane.
    // For partitioned layouts retain that order while diverting writers.
    let mut common = objects;
    let mut lanes: Vec<Vec<PhysicalLayoutObject<A>>> = Vec::new();
    let mut isolated = Vec::new();
    if !writers.is_empty() {
        common.retain(|&object| {
            match writers.get(&object.0).copied().unwrap_or(0) {
                0 => return true,
                mask if mask.is_power_of_two() => {
                    let lane = mask.trailing_zeros() as usize;
                    if lanes.len() <= lane {
                        lanes.resize_with(lane + 1, Vec::new);
                    }
                    lanes[lane].push(object);
                }
                _ => isolated.push(object),
            }
            false
        });
    }
    let mut current = start;
    let mut place_run = |current: &mut usize, run: Vec<PhysicalLayoutObject<A>>| {
        let mut holes: Vec<(usize, usize)> = Vec::new();
        for object in run {
            let size = extent(&object);
            let alignment = object.4;
            let reach = current.saturating_sub(HOLE_REACH);
            holes.retain(|&(_, end)| end > reach);
            let hole = holes
                .iter()
                .position(|&(begin, end)| align_up(begin, alignment) + size <= end);
            let offset = if let Some(index) = hole {
                let (begin, end) = holes.swap_remove(index);
                let offset = align_up(begin, alignment);
                if offset > begin {
                    holes.push((begin, offset));
                }
                if offset + size < end {
                    holes.push((offset + size, end));
                }
                offset
            } else {
                let offset = align_up(*current, alignment);
                if offset > *current {
                    holes.push((*current, offset));
                }
                *current = offset + size;
                offset
            };
            place(&object, offset);
        }
    };
    place_run(&mut current, common);
    let segments = lanes
        .into_iter()
        .filter(|run| !run.is_empty())
        .chain(isolated.into_iter().map(|object| vec![object]))
        .collect::<Vec<_>>();
    if segments.is_empty() {
        return current;
    }
    for run in segments {
        current = align_up(current + LANE_SEGMENT_GUARD, LANE_SEGMENT_ALIGN);
        place_run(&mut current, run);
    }
    align_up(current + LANE_SEGMENT_GUARD, LANE_SEGMENT_ALIGN)
}

impl<A> MemoryLayout<A> {
    /// Whether each settle runs a second time to cross-check its partitions
    /// ([`SettleLayout::check`]).
    #[inline]
    pub fn settle_check(&self) -> bool {
        self.settle.as_ref().is_some_and(|settle| settle.check)
    }
}

impl<A> MemoryLayout<A>
where
    A: Copy + Eq + Hash + Ord,
{
    pub fn build<S>(source: &S, four_state: bool, mode: MemoryLayoutMode) -> Self
    where
        S: LayoutSource<A>,
    {
        Self::build_regions(source.layout_input(mode), mode, four_state, false, |_| None)
    }

    /// Keep the backend's scratch and all fixed-address working regions
    /// close to the header when placing them after the stable objects
    /// would put them out of range. Large indexed RAMs can then extend
    /// beyond the displacement window. Small layouts keep their offsets.
    pub fn build_with_bounded_scratch<S: LayoutSource<A>>(
        source: &S,
        four_state: bool,
        mode: MemoryLayoutMode,
        bytes: usize,
        limit: usize,
        record_waveforms: bool,
    ) -> Self {
        let assemble = |reserve: bool| {
            Self::build_regions(
                source.layout_input(mode),
                mode,
                four_state,
                record_waveforms,
                |stable_bytes| {
                    // Avoid building twice when the stable objects already
                    // exceed the reach of a native memory operand.
                    if bytes == 0 || (!reserve && stable_bytes.saturating_add(bytes) <= limit) {
                        return None;
                    }
                    let start = align_up(STATE_HEADER_SIZE, 16);
                    let end = start.checked_add(bytes).expect("scratch size overflow");
                    assert!(
                        end <= limit,
                        "backend scratch does not fit its address range"
                    );
                    Some(start..end)
                },
            )
        };
        let layout = assemble(false);
        if bytes == 0
            || layout.embedded_scratch().is_some()
            || layout.merged_total_size.saturating_add(bytes) <= limit
        {
            return layout;
        }
        // Alignment, working state, event metadata and waveform activity
        // can cross the boundary even when all stable objects fit.
        drop(layout);
        assemble(true)
    }

    fn build_regions(
        input: LayoutInput<A>,
        mode: MemoryLayoutMode,
        four_state: bool,
        record_waveforms: bool,
        reservation: impl FnOnce(usize) -> Option<std::ops::Range<usize>>,
    ) -> Self {
        let LayoutInput {
            state_objects,
            working_addresses,
            sparse_addresses,
            unpacked_arrays,
            requirements,
            ff_referenced_addresses,
            num_events,
            runtime_event_sites,
            lane_writers,
            access_rank,
            call_stack,
        } = input;

        let object_planes = |is_4state: bool| if four_state && is_4state { 2 } else { 1 };
        let mut stable_bytes = STATE_HEADER_SIZE;
        let working_set: HashSet<A> = working_addresses
            .iter()
            .chain(&sparse_addresses)
            .copied()
            .collect();
        let mut stable_objects = state_objects
            .into_iter()
            .filter(|object| {
                !requirements.sensed_signals.contains_key(&object.address)
                    || working_set.contains(&object.address)
            })
            .map(|object| {
                let size = unpacked_arrays
                    .get(&object.address)
                    .map(|layout| layout.plane_size)
                    .unwrap_or_else(|| get_byte_size(object.width));
                stable_bytes += size * object_planes(object.is_4state);
                let alignment = unpacked_arrays
                    .get(&object.address)
                    .map(|layout| layout.element_stride.min(8))
                    .unwrap_or_else(|| get_alignment(object.width));
                (
                    object.address,
                    object.width,
                    object.is_4state,
                    size,
                    alignment,
                )
            })
            .collect::<Vec<_>>();
        sort_layout_objects(&mut stable_objects, &access_rank);
        let prefix = reservation(stable_bytes);
        if stable_bytes > i32::MAX as usize || prefix.is_some() {
            // A single RAM can otherwise push even one-bit controls out
            // of reach of signed machine displacements. Keep access order
            // among small homes and move the largest planes to the end.
            let mut large = Vec::new();
            stable_objects.retain(|&object| {
                if object.3 > LARGE_OBJECT_BYTES {
                    large.push(object);
                    false
                } else {
                    true
                }
            });
            large.sort_by_key(|object| object.3);
            stable_objects.extend(large);
        }

        let mut offsets = HashMap::default();
        let mut widths = HashMap::default();
        let mut is_4states = HashMap::default();
        offsets.reserve(stable_objects.len());
        widths.reserve(stable_objects.len());
        is_4states.reserve(stable_objects.len());
        let runtime_event_site_layouts = build_runtime_event_site_layouts(&runtime_event_sites);
        let runtime_event_slot_size = RUNTIME_EVENT_SLOT_PAYLOAD_OFFSET
            + runtime_event_site_layouts
                .iter()
                .map(|site| site.payload_words)
                .max()
                .unwrap_or(0)
                * 8;

        let current_offset = place_region(
            stable_objects,
            &lane_writers.stable,
            prefix.as_ref().map_or(STATE_HEADER_SIZE, |r| r.end),
            |object| object.3 * object_planes(object.2),
            |&(address, width, is_4state, _, _), offset| {
                offsets.insert(address, offset);
                widths.insert(address, width);
                is_4states.insert(address, is_4state);
            },
        );

        let mut working_objects = working_addresses
            .iter()
            .map(|address| {
                let width = widths[address];
                let size = unpacked_arrays
                    .get(address)
                    .map(|layout| layout.plane_size)
                    .unwrap_or_else(|| get_byte_size(width));
                let alignment = unpacked_arrays
                    .get(address)
                    .map(|layout| layout.element_stride.min(8))
                    .unwrap_or_else(|| get_alignment(width));
                (*address, width, is_4states[address], size, alignment)
            })
            .collect::<Vec<_>>();
        sort_layout_objects(&mut working_objects, &access_rank);

        let mut working_offsets = HashMap::default();
        working_offsets.reserve(working_objects.len());
        // Working offsets are relative to a base aligned below; a segment
        // boundary relative to that base keeps lane segments line-aligned.
        let working_size = place_region(
            working_objects,
            &lane_writers.working,
            0,
            |object| object.3 * object_planes(object.2),
            |&(address, ..), offset| {
                working_offsets.insert(address, offset);
            },
        );

        let mut sparse_objects = sparse_addresses
            .iter()
            .map(|address| {
                let width = widths[address];
                let size = unpacked_arrays
                    .get(address)
                    .map(|layout| layout.plane_size)
                    .unwrap_or_else(|| get_byte_size(width));
                let alignment = unpacked_arrays
                    .get(address)
                    .map(|layout| layout.element_stride.min(8))
                    .unwrap_or_else(|| get_alignment(width));
                (*address, width, is_4states[address], size, alignment)
            })
            .collect::<Vec<_>>();
        sort_layout_objects(&mut sparse_objects, &access_rank);

        let mut sparse_offsets = HashMap::default();
        sparse_offsets.reserve(sparse_objects.len());
        let sparse_size = place_region(
            sparse_objects,
            &lane_writers.sparse,
            0,
            |&(_, _, is_4state, size, _)| {
                let planes = object_planes(is_4state);
                let final_chunk_size = align_up(size, 8);
                let physical_extent = (planes - 1) * size + final_chunk_size;
                align_up(physical_extent, 8)
            },
            |&(address, ..), offset| {
                sparse_offsets.insert(address, offset);
            },
        );

        // Region bases keep segment alignment when lanes partition them.
        let region_alignment = if lane_writers.is_empty() {
            8
        } else {
            LANE_SEGMENT_ALIGN
        };
        // Ordinarily the stable region precedes the working regions.
        // With a prefix reservation, put the working regions right after
        // scratch. Once their exact sizes are known, shift the stable
        // region as a whole to preserve placement and lane alignment.
        let working_base_offset = align_up(
            prefix.as_ref().map_or(current_offset, |r| r.end),
            region_alignment,
        );
        let sparse_base_offset = align_up(working_base_offset + working_size, region_alignment);
        let mut sparse_metadata_offset = align_up(sparse_base_offset + sparse_size, 8);
        let mut sparse_layouts = HashMap::default();
        let mut sparse_order = sparse_addresses;
        // Group per-object dirty/summary words by writer lane so one lane's
        // metadata words do not share lines with another lane's.
        let sparse_lane = |address: &A| {
            lane_writers
                .sparse
                .get(address)
                .copied()
                .filter(|mask| mask.is_power_of_two())
                .map_or(u32::MAX, u64::trailing_zeros)
        };
        sparse_order.sort_unstable_by_key(|address| (sparse_lane(address), *address));
        let mut previous_sparse_lane = None;
        let sparse_active_capacity = sparse_order.len();
        for (active_index, address) in sparse_order.into_iter().enumerate() {
            let lane = sparse_lane(&address);
            if !lane_writers.is_empty() && previous_sparse_lane != Some(lane) {
                sparse_metadata_offset = align_up(sparse_metadata_offset, LANE_SEGMENT_ALIGN);
                previous_sparse_lane = Some(lane);
            }
            let chunk_count = unpacked_arrays
                .get(&address)
                .map(|layout| layout.plane_size.div_ceil(8))
                .unwrap_or_else(|| widths[&address].div_ceil(64));
            let dirty_word_count = chunk_count.div_ceil(64);
            let summary_word_count = dirty_word_count.div_ceil(64);
            let dirty_words_offset = sparse_metadata_offset;
            sparse_metadata_offset += dirty_word_count * 8;
            let summary_words_offset = sparse_metadata_offset;
            sparse_metadata_offset += summary_word_count * 8;
            sparse_layouts.insert(
                address,
                SparseWorkingLayout {
                    active_index,
                    chunk_count,
                    dirty_words_offset,
                    dirty_word_count,
                    summary_words_offset,
                    summary_word_count,
                },
            );
        }

        let sparse_active_bits_offset = align_up(sparse_metadata_offset, 8);
        sparse_metadata_offset =
            sparse_active_bits_offset + sparse_active_capacity.div_ceil(64) * 8;
        let triggered_bits_offset = align_up(sparse_metadata_offset, 8);
        let triggered_bits_total_size = num_events.div_ceil(8);
        let triggered_bits_end = triggered_bits_offset + triggered_bits_total_size;
        // The call stack follows every region the program's state needs, so a
        // program that calls no function keeps the offsets it had without it.
        let call_stack = call_stack.map(|size| {
            let depth_offset = align_up(triggered_bits_end, 8);
            CallStackLayout {
                depth_offset,
                base_offset: depth_offset + 8,
                size,
            }
        });
        let scratch_base_offset = match call_stack {
            Some(stack) => align_up(stack.base_offset + stack.size + CALL_STACK_GUARD, 8),
            None => align_up(triggered_bits_end, 8),
        };
        let runtime_event_buffer_size =
            RUNTIME_EVENT_HEADER_SIZE + RUNTIME_EVENT_CAPACITY * runtime_event_slot_size;
        let mut stable_end = current_offset;
        let mut merged_total_size = scratch_base_offset;
        if let Some(reserved) = &prefix {
            let metadata_len = scratch_base_offset - reserved.end;
            let mut shift = align_up(metadata_len, region_alignment);
            if record_waveforms {
                // Activity is indexed by physical home. Including the table
                // before the stable region can add groups at its far end.
                loop {
                    let trace_bytes = TraceLayout::size(current_offset + shift);
                    let next = align_up(metadata_len + trace_bytes, region_alignment);
                    if next == shift {
                        break;
                    }
                    shift = next;
                }
            }
            for offset in offsets.values_mut() {
                *offset += shift;
            }
            stable_end += shift;
            merged_total_size = align_up(stable_end, 8);
        }

        let mut address_aliases = requirements.state_aliases;
        address_aliases.retain(|&alias, &mut canonical| {
            let alias_4state = is_4states.get(&alias).copied().unwrap_or(false);
            let canonical_4state = is_4states.get(&canonical).copied().unwrap_or(false);
            let fourstate_ok = !four_state || alias_4state == canonical_4state;
            let alias_fits = widths.get(&alias).zip(widths.get(&canonical)).is_some_and(
                |(&alias_width, &canonical_width)| {
                    if four_state && alias_4state {
                        // Four-state objects store value and mask planes back-to-back,
                        // so sharing a home requires identical plane sizes.
                        alias_width == canonical_width
                            && unpacked_arrays.get(&alias) == unpacked_arrays.get(&canonical)
                    } else {
                        alias_width <= canonical_width
                    }
                },
            );
            fourstate_ok
                && alias_fits
                && !ff_referenced_addresses.contains(&alias)
                && offsets.contains_key(&canonical)
        });
        apply_state_aliases(&mut offsets, &address_aliases);

        let mut sensed_aliases = requirements.sensed_signals.into_iter().collect::<Vec<_>>();
        sensed_aliases.sort_unstable();
        for (handle, target) in sensed_aliases {
            if let Some(&target_offset) = offsets.get(&target) {
                offsets.insert(handle, target_offset);
                if let Some(&width) = widths.get(&target) {
                    widths.insert(handle, width);
                }
                if let Some(&is_4state) = is_4states.get(&target) {
                    is_4states.insert(handle, is_4state);
                }
            }
        }

        let mut layout = Self {
            trace: None,
            settle: None,
            four_state,
            mode,
            offsets: offsets.into(),
            widths: widths.into(),
            is_4states: is_4states.into(),
            unpacked_arrays,
            total_size: stable_end,
            working_offsets,
            working_base_offset,
            sparse_offsets,
            sparse_base_offset,
            sparse_layouts,
            sparse_active_bits_offset,
            sparse_active_capacity,
            merged_total_size,
            triggered_bits_offset,
            triggered_bits_total_size,
            scratch_base_offset: prefix.as_ref().map_or(scratch_base_offset, |r| r.start),
            scratch_size: prefix.map_or(0, |r| r.len()),
            runtime_event_capacity: RUNTIME_EVENT_CAPACITY,
            runtime_event_slot_size,
            runtime_event_buffer_size,
            runtime_event_site_layouts,
            call_stack,
        };
        if record_waveforms {
            layout.install_trace(scratch_base_offset);
        }
        layout
    }

    /// A bounded reservation before stable objects, if requested at layout
    /// time. The ordinary tail scratch follows all state and trace data.
    pub fn embedded_scratch(&self) -> Option<std::ops::Range<usize>> {
        (self.scratch_size != 0 && self.scratch_base_offset < self.total_size)
            .then(|| self.scratch_base_offset..self.scratch_base_offset + self.scratch_size)
    }

    /// Contiguous range containing stable state only. A large image
    /// can have a prefix of private working storage before those objects.
    pub fn stable_data_range(&self) -> std::ops::Range<usize> {
        let start = if self.embedded_scratch().is_some() {
            self.offsets
                .iter()
                .map(|(_, &offset)| offset)
                .min()
                .unwrap_or(self.total_size)
        } else {
            STATE_HEADER_SIZE
        };
        start..self.total_size
    }

    /// Set the backend's scratch budget without moving semantic addresses.
    pub fn with_backend_scratch(mut self, scratch_size: usize) -> Self {
        if let Some(prefix) = self.embedded_scratch() {
            assert!(
                scratch_size <= prefix.len(),
                "backend scratch exceeds reservation"
            );
            return self;
        }
        self.scratch_size = scratch_size;
        self.merged_total_size = align_up(self.scratch_base_offset + scratch_size, 8);
        self
    }

    /// Reserve observer activity after scheduler metadata and before backend
    /// scratch. Stable/working addresses and clock-trigger offsets stay fixed.
    pub fn enable_trace(&mut self) {
        if self.trace.is_some() {
            return;
        }
        let embedded = self.embedded_scratch().is_some();
        assert!(
            embedded || self.scratch_size == 0,
            "trace must be enabled before backend planning"
        );
        self.install_trace(self.merged_total_size);
    }

    fn install_trace(&mut self, start: usize) {
        let homes = self
            .offsets
            .iter()
            .map(|(address, &offset)| {
                let planes = self.plane_count(address);
                (offset, offset + self.plane_size(address) * planes)
            })
            .collect();
        let trace = TraceLayout::new(start, self.total_size, homes);
        self.merged_total_size = self.merged_total_size.max(align_up(trace.end_offset(), 8));
        if self.embedded_scratch().is_none() {
            self.scratch_base_offset = self.merged_total_size;
        }
        self.trace = Some(trace);
    }

    /// Number of physical storage planes allocated for `address` (2 when the
    /// layout is four-state and `address` is a four-state object, else 1).
    #[inline]
    pub fn plane_count(&self, address: &A) -> usize {
        if self.four_state && self.is_4states.get(address).copied().unwrap_or(false) {
            2
        } else {
            1
        }
    }

    pub fn trace_notification_offsets<R: RegionedAddress<A>>(
        &self,
        address: &R,
    ) -> Option<[usize; 2]> {
        if address.region() != STABLE_REGION {
            return None;
        }
        let trace = self.trace.as_ref()?;
        let offset = self.offsets[&address.absolute_address()];
        // Compilation-local addresses may name private frame storage beyond
        // semantic state. They have no observer flags, even though native
        // loads/stores use the stable addressing mode for them.
        (offset < self.total_size).then(|| trace.notification_offsets(offset))
    }

    pub fn plane_size(&self, address: &A) -> usize {
        self.unpacked_arrays
            .get(address)
            .map(|layout| layout.plane_size)
            .unwrap_or_else(|| get_byte_size(self.widths[address]))
    }

    pub fn region_base_offset<R>(&self, address: &R) -> usize
    where
        R: RegionedAddress<A>,
    {
        let absolute = address.absolute_address();
        match address.region() {
            STABLE_REGION => self.offsets[&absolute],
            SPARSE_WORKING_REGION => self.sparse_base_offset + self.sparse_offsets[&absolute],
            _ => self.working_base_offset + self.working_offsets[&absolute],
        }
    }

    pub fn map_static_bit_offset(&self, address: &A, bit_offset: usize) -> (usize, usize) {
        let Some(array) = self.unpacked_arrays.get(address) else {
            return (bit_offset / 8, bit_offset % 8);
        };
        let element = bit_offset / array.element_width;
        let intra_element = bit_offset % array.element_width;
        (
            element * array.element_stride + intra_element / 8,
            intra_element % 8,
        )
    }

    pub fn regioned_static_byte_and_intra<R>(
        &self,
        address: &R,
        bit_offset: usize,
    ) -> Option<(i32, usize)>
    where
        R: RegionedAddress<A>,
    {
        let absolute = address.absolute_address();
        let base = match address.region() {
            STABLE_REGION => *self.offsets.get(&absolute).unwrap_or(&0),
            SPARSE_WORKING_REGION => {
                self.sparse_base_offset + *self.sparse_offsets.get(&absolute).unwrap_or(&0)
            }
            _ => self.working_base_offset + *self.working_offsets.get(&absolute).unwrap_or(&0),
        };
        let (byte, intra) = self.map_static_bit_offset(&absolute, bit_offset);
        Some((i32::try_from(base.checked_add(byte)?).ok()?, intra))
    }
}

pub trait RegionedAddress<A> {
    fn region(&self) -> u32;
    fn absolute_address(&self) -> A;
}

impl<V: Copy> RegionedAddress<AbsoluteAddrBase<V>> for RegionedAbsoluteAddrBase<V> {
    fn region(&self) -> u32 {
        self.region
    }

    fn absolute_address(&self) -> AbsoluteAddrBase<V> {
        self.absolute_addr()
    }
}

fn build_runtime_event_site_layouts(sites: &[RuntimeEventSite]) -> Vec<RuntimeEventSiteLayout> {
    sites
        .iter()
        .map(|site| {
            let mut payload_words = 0;
            let args = site
                .arg_widths
                .iter()
                .map(|width| {
                    let word_count = (*width).div_ceil(64).max(1);
                    let value_word_offset = payload_words;
                    payload_words += word_count;
                    let mask_word_offset = payload_words;
                    payload_words += word_count;
                    RuntimeEventArgLayout {
                        value_word_offset,
                        mask_word_offset,
                        word_count,
                    }
                })
                .collect();
            RuntimeEventSiteLayout {
                args,
                payload_words,
            }
        })
        .collect()
}

const fn align_up(offset: usize, alignment: usize) -> usize {
    (offset + alignment - 1) & !(alignment - 1)
}

fn get_alignment(width: usize) -> usize {
    let size = get_byte_size(width);
    if size == 0 {
        1
    } else if size <= 8 {
        size.next_power_of_two()
    } else {
        8
    }
}

pub const fn get_byte_size(width: usize) -> usize {
    width.div_ceil(8)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn byte_size_rounds_up_partial_bytes() {
        assert_eq!(get_byte_size(0), 0);
        assert_eq!(get_byte_size(1), 1);
        assert_eq!(get_byte_size(8), 1);
        assert_eq!(get_byte_size(9), 2);
    }

    #[test]
    fn layout_order_is_independent_of_input_iteration_order() {
        let high_address = (3u32, 64, false, 8, 8);
        let low_address = (1u32, 64, false, 8, 8);
        let less_aligned = (0u32, 32, false, 4, 4);
        let mut forward = vec![high_address, less_aligned, low_address];
        let mut reverse = forward.iter().copied().rev().collect::<Vec<_>>();

        sort_layout_objects(&mut forward, &HashMap::default());
        sort_layout_objects(&mut reverse, &HashMap::default());

        assert_eq!(forward, reverse);
        assert_eq!(forward, vec![low_address, high_address, less_aligned]);
    }

    #[test]
    fn layout_requirements_own_semantic_aliases_until_layout() {
        let mut requirements = LayoutRequirements::default();
        requirements.state_aliases_mut().insert(2u32, 1u32);

        assert_eq!(requirements.state_aliases().get(&2), Some(&1));
        assert!(!requirements.is_empty());

        requirements.clear();
        assert!(requirements.is_empty());
    }

    fn alias_layout(
        aliases: &[(u32, u32)],
        blocked: &[u32],
        four_state: bool,
    ) -> MemoryLayout<u32> {
        struct AliasLayoutSource<'a> {
            aliases: &'a [(u32, u32)],
            blocked: &'a [u32],
            four_state: bool,
        }

        impl LayoutSource<u32> for AliasLayoutSource<'_> {
            fn layout_input(&self, _mode: MemoryLayoutMode) -> LayoutInput<u32> {
                let mut requirements = LayoutRequirements::default();
                requirements
                    .state_aliases_mut()
                    .extend(self.aliases.iter().copied());
                LayoutInput {
                    state_objects: (1..=4)
                        .map(|address| StateObjectLayout {
                            address,
                            width: 8,
                            is_4state: self.four_state,
                        })
                        .collect(),
                    working_addresses: Vec::new(),
                    sparse_addresses: Vec::new(),
                    unpacked_arrays: HashMap::default(),
                    requirements,
                    ff_referenced_addresses: self.blocked.iter().copied().collect(),
                    num_events: 0,
                    runtime_event_sites: Vec::new(),
                    lane_writers: Default::default(),
                    access_rank: Default::default(),
                    call_stack: None,
                }
            }
        }

        let source = AliasLayoutSource {
            aliases,
            blocked,
            four_state,
        };
        MemoryLayout::build(&source, four_state, MemoryLayoutMode::Packed)
    }

    #[test]
    fn layout_applies_aliases_from_requirements() {
        let layout = alias_layout(&[(2, 1)], &[], false);
        assert_eq!(layout.offsets[&1], layout.offsets[&2]);
    }

    #[test]
    fn alias_chain_uses_the_final_home_for_every_branch() {
        for four_state in [false, true] {
            let layout = alias_layout(&[(1, 3), (2, 3), (3, 4)], &[], four_state);
            for alias in [1, 2, 3] {
                assert_eq!(layout.offsets[&alias], layout.offsets[&4]);
            }
        }
    }

    #[test]
    fn alias_chain_stops_at_a_protected_home() {
        let layout = alias_layout(&[(1, 2), (2, 3), (3, 4)], &[3], false);
        assert_eq!(layout.offsets[&1], layout.offsets[&3]);
        assert_eq!(layout.offsets[&2], layout.offsets[&3]);
        assert_ne!(layout.offsets[&3], layout.offsets[&4]);
    }

    #[test]
    fn alias_chain_with_no_root_keeps_its_own_homes() {
        let layout = alias_layout(&[(1, 2), (2, 3), (3, 2), (4, 4)], &[], false);
        let distinct = (1..=4).map(|i| layout.offsets[&i]).collect::<HashSet<_>>();
        assert_eq!(distinct.len(), 4);
    }

    #[test]
    fn access_rank_orders_homes_and_fills_padding_nearby() {
        struct RankedLayoutSource;

        impl LayoutSource<u32> for RankedLayoutSource {
            fn layout_input(&self, _mode: MemoryLayoutMode) -> LayoutInput<u32> {
                let object = |address, width| StateObjectLayout {
                    address,
                    width,
                    is_4state: false,
                };
                // Access order: 4 (1 byte), 2 (8 bytes), 1 (1 byte), 5 (large),
                // 3 (8 bytes). 6 is never accessed.
                let access_rank = [(4, 0), (2, 1), (1, 2), (5, 3), (3, 4)]
                    .into_iter()
                    .collect();
                LayoutInput {
                    state_objects: vec![
                        object(1, 8),
                        object(2, 64),
                        object(3, 64),
                        object(4, 8),
                        object(5, 8 * (LARGE_OBJECT_BYTES + 8)),
                        object(6, 64),
                    ],
                    working_addresses: Vec::new(),
                    sparse_addresses: Vec::new(),
                    unpacked_arrays: HashMap::default(),
                    requirements: LayoutRequirements::default(),
                    ff_referenced_addresses: HashSet::default(),
                    num_events: 0,
                    runtime_event_sites: Vec::new(),
                    lane_writers: Default::default(),
                    access_rank,
                    call_stack: None,
                }
            }
        }

        let layout = MemoryLayout::build(&RankedLayoutSource, false, MemoryLayoutMode::Packed);
        let offset = |address: u32| layout.offsets[&address];
        // Small homes follow access order; the byte accessed after the
        // eight-byte home fills the padding in front of it.
        assert_eq!(offset(4), STATE_HEADER_SIZE);
        assert_eq!(offset(2), STATE_HEADER_SIZE + 8);
        assert_eq!(offset(1), STATE_HEADER_SIZE + 1);
        assert_eq!(offset(3), STATE_HEADER_SIZE + 16);
        // The large home follows every small one, and the unaccessed home
        // comes last.
        assert!(offset(5) > offset(3));
        assert!(offset(6) > offset(5));
    }

    #[test]
    fn lane_writers_separate_homes_into_guarded_segments() {
        struct LaneLayoutSource;

        impl LayoutSource<u32> for LaneLayoutSource {
            fn layout_input(&self, _mode: MemoryLayoutMode) -> LayoutInput<u32> {
                let mut lane_writers = LaneWriters::default();
                // 1: lane 0, 2: lane 1, 3: lanes 0 and 1, 4: no parallel writer.
                lane_writers.stable.insert(1, 0b01);
                lane_writers.stable.insert(2, 0b10);
                lane_writers.stable.insert(3, 0b11);
                lane_writers.working.insert(5, 0b10);
                let object = |address, width| StateObjectLayout {
                    address,
                    width,
                    is_4state: false,
                };
                LayoutInput {
                    state_objects: vec![
                        object(1, 24),
                        object(2, 24),
                        object(3, 8),
                        object(4, 8),
                        object(5, 40),
                    ],
                    working_addresses: vec![5],
                    sparse_addresses: Vec::new(),
                    unpacked_arrays: HashMap::default(),
                    requirements: LayoutRequirements::default(),
                    ff_referenced_addresses: HashSet::default(),
                    num_events: 0,
                    runtime_event_sites: Vec::new(),
                    lane_writers,
                    access_rank: Default::default(),
                    call_stack: None,
                }
            }
        }

        let layout = MemoryLayout::build(&LaneLayoutSource, false, MemoryLayoutMode::Packed);
        let span = |address: u32| {
            let start = layout.offsets[&address];
            (start, start + layout.plane_size(&address))
        };
        // Unpartitioned objects stay packed after the header.
        assert!(span(4).0 < span(1).0 && span(5).0 < span(1).0);
        for address in [1, 2, 3] {
            assert_eq!(span(address).0 % LANE_SEGMENT_ALIGN, 0);
        }
        // Every pair of segments is separated by at least the guard.
        let mut segments = [span(1), span(2), span(3)];
        segments.sort_unstable();
        for pair in segments.windows(2) {
            assert!(pair[0].1 + LANE_SEGMENT_GUARD <= pair[1].0, "{segments:?}");
        }
        // The next region starts after the trailing guard of the last segment.
        assert!(segments[2].1 + LANE_SEGMENT_GUARD <= layout.working_base_offset);
        assert_eq!(layout.working_base_offset % LANE_SEGMENT_ALIGN, 0);
        assert_eq!(layout.working_offsets[&5] % LANE_SEGMENT_ALIGN, 0);
    }

    #[test]
    fn layout_keeps_common_order_and_padding_when_writers_are_absent_or_zero() {
        let input = [
            (0u32, 8, false, 1, 1),
            (1, 64, true, 8, 8),
            (2, 16, true, 2, 2),
            (3, 32, false, 4, 4),
        ];
        let place = |writers: &HashMap<_, _>| {
            let mut assigned = Vec::new();
            let end = place_region(
                input.to_vec(),
                writers,
                0,
                |o| o.3,
                |o, at| assigned.push((o.0, at)),
            );
            (end, assigned)
        };
        let common = place(&HashMap::default());
        assert_eq!(common, (16, vec![(0, 0), (1, 8), (2, 2), (3, 4)]));
        assert_eq!(place(&HashMap::from_iter([(0, 0), (3, 0), (4, 3)])), common);
        let (end, mixed) = place(&HashMap::from_iter([(1, 2), (3, 1)]));
        assert_eq!(&mixed[..2], &[(0, 0), (2, 2)]);
        assert_eq!(mixed[2].0, 3);
        assert_eq!(mixed[3].0, 1);
        assert!(mixed[2].1 >= 4 + LANE_SEGMENT_GUARD);
        assert!(mixed[3].1 >= mixed[2].1 + 4 + LANE_SEGMENT_GUARD);
        assert!(end >= mixed[3].1 + 8 + LANE_SEGMENT_GUARD);
    }

    #[cfg(target_pointer_width = "64")]
    #[test]
    fn large_stable_images_pack_small_objects_before_ranked_memories() {
        struct Source;
        impl LayoutSource<u32> for Source {
            fn layout_input(&self, _mode: MemoryLayoutMode) -> LayoutInput<u32> {
                LayoutInput {
                    state_objects: [(1, 8usize << 29), (2, 8usize << 29), (3, 32), (4, 8)]
                        .into_iter()
                        .map(|(address, width)| StateObjectLayout {
                            address,
                            width,
                            is_4state: true,
                        })
                        .collect(),
                    working_addresses: Vec::new(),
                    sparse_addresses: Vec::new(),
                    unpacked_arrays: HashMap::default(),
                    requirements: LayoutRequirements::default(),
                    ff_referenced_addresses: HashSet::default(),
                    num_events: 0,
                    runtime_event_sites: Vec::new(),
                    lane_writers: LaneWriters::default(),
                    access_rank: [(2, 0), (4, 1), (1, 2)].into_iter().collect(),
                    call_stack: None,
                }
            }
        }
        let layout = MemoryLayout::build(&Source, true, MemoryLayoutMode::Packed);
        assert_eq!(layout.offsets[&4], STATE_HEADER_SIZE);
        assert!(layout.offsets[&3] < layout.offsets[&2]);
        assert!(layout.offsets[&2] + (1 << 30) <= layout.offsets[&1]);
        assert_eq!(layout.offsets[&1] + (1 << 30), layout.total_size);
        let compact = MemoryLayout::build(&Source, false, MemoryLayoutMode::Packed);
        assert!(compact.offsets[&1] < compact.offsets[&3]);
        let mut near = MemoryLayout::build_with_bounded_scratch(
            &Source,
            true,
            MemoryLayoutMode::Packed,
            1 << 20,
            i32::MAX as usize,
            false,
        );
        let range = near.embedded_scratch().unwrap();
        assert_eq!(range.start % 16, 0);
        assert!(range.start >= STATE_HEADER_SIZE);
        assert_eq!(range.len(), 1 << 20);
        assert!(near.offsets.iter().all(|(_, offset)| *offset >= range.end));
        assert_eq!(near.total_size, layout.total_size + range.len());
        let size = near.merged_total_size;
        near.enable_trace();
        assert!(near.merged_total_size > size);
        assert_eq!(near.embedded_scratch(), Some(range));
        let small = MemoryLayout::build_with_bounded_scratch(
            &Source,
            false,
            MemoryLayoutMode::Packed,
            1 << 20,
            i32::MAX as usize,
            false,
        );
        assert!(small.embedded_scratch().is_none());
        assert_eq!(small.scratch_size, 0);
        assert_eq!(small.total_size, compact.total_size);
    }

    #[cfg(target_pointer_width = "64")]
    #[test]
    fn bounded_scratch_keeps_fixed_regions_before_large_indexed_storage() {
        struct Source;
        impl LayoutSource<u32> for Source {
            fn layout_input(&self, _mode: MemoryLayoutMode) -> LayoutInput<u32> {
                let mut lane_writers = LaneWriters::default();
                lane_writers.working.insert(3, 1);
                lane_writers.sparse.insert(4, 2);
                LayoutInput {
                    state_objects: [(1, 8usize << 29), (2, 8usize << 29), (3, 32), (4, 1024)]
                        .into_iter()
                        .map(|(address, width)| StateObjectLayout {
                            address,
                            width,
                            is_4state: true,
                        })
                        .collect(),
                    working_addresses: vec![3],
                    sparse_addresses: vec![4],
                    unpacked_arrays: HashMap::default(),
                    requirements: LayoutRequirements::default(),
                    ff_referenced_addresses: HashSet::default(),
                    num_events: 77,
                    runtime_event_sites: Vec::new(),
                    lane_writers,
                    access_rank: Default::default(),
                    call_stack: Some(4096),
                }
            }
        }
        for trace in [false, true] {
            let l = MemoryLayout::build_with_bounded_scratch(
                &Source,
                true,
                MemoryLayoutMode::ElementStrided,
                1 << 20,
                i32::MAX as usize,
                trace,
            );
            let stable = l.stable_data_range();
            let scratch = l.embedded_scratch().unwrap();
            let stack = l.call_stack.unwrap();
            let sparse = &l.sparse_layouts[&4];
            assert!(stable.end > i32::MAX as usize && stable.end <= l.merged_total_size);
            assert!(scratch.end <= l.working_base_offset);
            assert_eq!(l.working_base_offset % LANE_SEGMENT_ALIGN, 0);
            assert_eq!(l.sparse_base_offset % LANE_SEGMENT_ALIGN, 0);
            assert!(l.working_base_offset + l.working_offsets[&3] + 8 <= l.sparse_base_offset);
            assert!(l.sparse_base_offset + l.sparse_offsets[&4] + 256 <= sparse.dirty_words_offset);
            assert!(sparse.summary_words_offset + 8 <= l.sparse_active_bits_offset);
            assert!(l.sparse_active_bits_offset + 8 <= l.triggered_bits_offset);
            assert!(l.triggered_bits_offset + l.triggered_bits_total_size <= stack.depth_offset);
            let metadata_end = stack.base_offset + stack.size + CALL_STACK_GUARD;
            assert!(metadata_end <= stable.start);
            assert!(stable.start < i32::MAX as usize);
            assert_eq!(l.trace.is_some(), trace);
            if let Some(activity) = &l.trace {
                assert!(activity.validate(l.total_size, metadata_end, stable.start));
                assert!(activity.end_offset() <= stable.start);
            }
            for (&addr, &home) in l.offsets.iter() {
                let plane = l.plane_size(&addr);
                assert!(stable.contains(&home));
                assert!(home + plane <= i32::MAX as usize);
                assert!(home + 2 * plane <= stable.end);
            }
        }
    }

    #[test]
    fn layout_without_lane_writers_is_unchanged_by_partitioning_support() {
        struct PackedSource;

        impl LayoutSource<u32> for PackedSource {
            fn layout_input(&self, _mode: MemoryLayoutMode) -> LayoutInput<u32> {
                LayoutInput {
                    state_objects: (0..6)
                        .map(|address| StateObjectLayout {
                            address,
                            width: 8 + 7 * address as usize,
                            is_4state: false,
                        })
                        .collect(),
                    working_addresses: vec![1, 3],
                    sparse_addresses: vec![2],
                    unpacked_arrays: HashMap::default(),
                    requirements: LayoutRequirements::default(),
                    ff_referenced_addresses: HashSet::default(),
                    num_events: 9,
                    runtime_event_sites: Vec::new(),
                    lane_writers: LaneWriters::default(),
                    access_rank: Default::default(),
                    call_stack: None,
                }
            }
        }

        let layout = MemoryLayout::build(&PackedSource, false, MemoryLayoutMode::Packed);
        // Objects remain tightly packed: the stable region ends right after
        // the last object instead of after a lane guard.
        let end = layout
            .offsets
            .keys()
            .map(|address| layout.offsets[address] + layout.plane_size(address))
            .max()
            .unwrap();
        assert_eq!(layout.total_size, end);
        assert_eq!(layout.working_base_offset, align_up(end, 8));
    }

    #[test]
    fn four_state_layout_allocates_single_plane_for_two_state_objects() {
        struct MixedSource;

        impl LayoutSource<u32> for MixedSource {
            fn layout_input(&self, _mode: MemoryLayoutMode) -> LayoutInput<u32> {
                let mut requirements = LayoutRequirements::default();
                // Width-subsuming alias between two 2-state objects must still apply
                // in a 4-state layout because both have a single value plane.
                requirements.state_aliases_mut().insert(10, 1);
                LayoutInput {
                    state_objects: vec![
                        StateObjectLayout {
                            address: 1,
                            width: 64,
                            is_4state: false,
                        },
                        StateObjectLayout {
                            address: 2,
                            width: 64,
                            is_4state: true,
                        },
                        StateObjectLayout {
                            address: 3,
                            width: 128,
                            is_4state: false,
                        },
                        StateObjectLayout {
                            address: 4,
                            width: 128,
                            is_4state: true,
                        },
                        StateObjectLayout {
                            address: 10,
                            width: 32,
                            is_4state: false,
                        },
                    ],
                    working_addresses: vec![1, 2],
                    sparse_addresses: vec![3, 4],
                    unpacked_arrays: HashMap::default(),
                    requirements,
                    ff_referenced_addresses: HashSet::default(),
                    num_events: 1,
                    runtime_event_sites: Vec::new(),
                    lane_writers: LaneWriters::default(),
                    access_rank: Default::default(),
                    call_stack: None,
                }
            }
        }

        let mut layout = MemoryLayout::build(&MixedSource, true, MemoryLayoutMode::Packed);
        assert_eq!(layout.plane_count(&1), 1);
        assert_eq!(layout.plane_count(&2), 2);
        assert_eq!(layout.plane_count(&3), 1);
        assert_eq!(layout.plane_count(&4), 2);
        // STABLE: 8 + 16 + 16 + 32 + 4 = 76 bytes (vs 152 if all 2-plane).
        assert_eq!(layout.total_size - STATE_HEADER_SIZE, 76);
        // WORKING: 8 (2-state) + 16 (4-state) = 24 bytes.
        assert_eq!(
            layout.sparse_base_offset - layout.working_base_offset,
            align_up(24, 8)
        );
        // SPARSE: 16 (2-state) + 32 (4-state) = 48 bytes.
        let sparse_end = [3u32, 4]
            .into_iter()
            .map(|a| layout.sparse_offsets[&a] + layout.plane_size(&a) * layout.plane_count(&a))
            .max()
            .unwrap();
        assert_eq!(sparse_end, 48);
        // Alias between 32-bit and 64-bit 2-state objects succeeded in 4-state layout.
        assert_eq!(layout.offsets[&10], layout.offsets[&1]);

        layout.enable_trace();
        assert!(layout.trace.is_some());
    }

    #[test]
    fn backend_scratch_only_extends_the_final_layout_region() {
        struct EmptyLayoutSource;

        impl LayoutSource<u32> for EmptyLayoutSource {
            fn layout_input(&self, _mode: MemoryLayoutMode) -> LayoutInput<u32> {
                LayoutInput {
                    state_objects: Vec::new(),
                    working_addresses: Vec::new(),
                    sparse_addresses: Vec::new(),
                    unpacked_arrays: HashMap::default(),
                    requirements: LayoutRequirements::default(),
                    ff_referenced_addresses: HashSet::default(),
                    num_events: 3,
                    runtime_event_sites: Vec::new(),
                    lane_writers: Default::default(),
                    access_rank: Default::default(),
                    call_stack: None,
                }
            }
        }

        let base = MemoryLayout::build(&EmptyLayoutSource, false, MemoryLayoutMode::Packed);
        // The trigger bits alone can push the tail out of range.
        // A traced image also includes the activity flags and summary.
        let exact = base.merged_total_size + 64;
        let build = |limit, trace| {
            MemoryLayout::build_with_bounded_scratch(
                &EmptyLayoutSource,
                false,
                MemoryLayoutMode::Packed,
                64,
                limit,
                trace,
            )
        };
        assert!(build(exact, false).embedded_scratch().is_none());
        for image in [build(exact - 1, false), build(exact, true)] {
            let range = image.embedded_scratch().unwrap();
            assert_eq!(range.len(), 64);
            assert!(range.end <= image.triggered_bits_offset);
            assert!(image.triggered_bits_offset < image.merged_total_size);
            if let Some(trace) = image.trace {
                assert!(trace.flags_offset > image.triggered_bits_offset);
                assert!(trace.end_offset() <= image.merged_total_size);
            }
        }
        let expanded = base.clone().with_backend_scratch(13);

        assert_eq!(base.scratch_size, 0);
        assert_eq!(expanded.scratch_base_offset, base.scratch_base_offset);
        assert_eq!(expanded.scratch_size, 13);
        assert_eq!(expanded.merged_total_size, base.scratch_base_offset + 16);
        assert_eq!(expanded.offsets, base.offsets);
        assert_eq!(expanded.working_offsets, base.working_offsets);
        assert_eq!(expanded.triggered_bits_offset, base.triggered_bits_offset);
    }

    #[test]
    fn a_call_stack_follows_the_state_and_moves_nothing_else() {
        struct Source(Option<usize>);

        impl LayoutSource<u32> for Source {
            fn layout_input(&self, _mode: MemoryLayoutMode) -> LayoutInput<u32> {
                LayoutInput {
                    state_objects: (0..3)
                        .map(|address| StateObjectLayout {
                            address,
                            width: 13 + 40 * address as usize,
                            is_4state: address == 1,
                        })
                        .collect(),
                    working_addresses: vec![1],
                    sparse_addresses: vec![2],
                    unpacked_arrays: HashMap::default(),
                    requirements: LayoutRequirements::default(),
                    ff_referenced_addresses: HashSet::default(),
                    num_events: 11,
                    runtime_event_sites: Vec::new(),
                    lane_writers: Default::default(),
                    access_rank: Default::default(),
                    call_stack: self.0,
                }
            }
        }

        for four_state in [false, true] {
            let build =
                |stack| MemoryLayout::build(&Source(stack), four_state, MemoryLayoutMode::Packed);
            let plain = build(None);
            // Without a stack, the state ends where it did before stacks
            // existed: scratch directly follows the trigger bits.
            assert_eq!(plain.call_stack, None);
            assert_eq!(
                plain.scratch_base_offset,
                align_up(
                    plain.triggered_bits_offset + plain.triggered_bits_total_size,
                    8
                )
            );
            assert_eq!(plain.merged_total_size, plain.scratch_base_offset);

            let called = build(Some(4096));
            let stack = called.call_stack.expect("a requested stack");
            assert_eq!(stack.size, 4096);
            assert_eq!(stack.depth_offset % 8, 0);
            assert!(
                stack.depth_offset
                    >= called.triggered_bits_offset + called.triggered_bits_total_size
            );
            assert_eq!(stack.base_offset, stack.depth_offset + 8);
            assert!(
                stack.base_offset + stack.size + CALL_STACK_GUARD <= called.scratch_base_offset
            );
            assert_eq!(called.merged_total_size, called.scratch_base_offset);
            // Every other region keeps its place.
            assert_eq!(called.offsets, plain.offsets);
            assert_eq!(called.working_base_offset, plain.working_base_offset);
            assert_eq!(called.working_offsets, plain.working_offsets);
            assert_eq!(called.sparse_base_offset, plain.sparse_base_offset);
            assert_eq!(called.sparse_offsets, plain.sparse_offsets);
            assert_eq!(called.triggered_bits_offset, plain.triggered_bits_offset);
            assert_eq!(called.total_size, plain.total_size);
        }
    }

    #[test]
    #[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
    fn state_header_fields_do_not_overlap() {
        const {
            assert!(
                STATE_HEADER_RUNTIME_EVENT_ADDR_OFFSET + 8
                    <= STATE_HEADER_NATIVE_LOOP_REMAINING_OFFSET
            );
            assert!(
                STATE_HEADER_NATIVE_LOOP_REMAINING_OFFSET + 8
                    <= STATE_HEADER_COMB_CAPTURE_ENABLED_ADDR_OFFSET
            );
            assert!(
                STATE_HEADER_COMB_CAPTURE_ENABLED_ADDR_OFFSET + 8
                    <= STATE_HEADER_NATIVE_LOOP_EVENT_SEQ_OFFSET
            );
            assert!(
                STATE_HEADER_NATIVE_LOOP_EVENT_SEQ_OFFSET + 8
                    <= STATE_HEADER_EXTERN_FUNCTIONS_ADDR_OFFSET
            );
            assert!(STATE_HEADER_EXTERN_FUNCTIONS_ADDR_OFFSET + 8 <= STATE_HEADER_HEAP_ADDR_OFFSET);
            assert!(STATE_HEADER_HEAP_ADDR_OFFSET + 8 <= STATE_HEADER_SIZE);
        }
    }
}
