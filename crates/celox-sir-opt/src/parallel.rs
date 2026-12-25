//! Concurrency plans for lane-partitioned kernels.
//!
//! A partitioned kernel is a list of execution units in a valid sequential
//! order, each placed in a lane. This module derives the happens-before
//! relation from the units' final memory effects on the physical state layout
//! and cuts every lane's units into tasks with minimal cross-lane waits.
//!
//! Accesses are exact physical bit ranges, so aliased objects and
//! overlapping fields are compared by their storage rather than by name.
//! Generated code may widen a partial store into a read-modify-write of
//! neighbouring bits and bytes. Such a widened store writes back the unchanged
//! bits it read, which is invisible to a concurrent reader, but it would lose
//! a concurrent write. Every write therefore also claims the bytes its code
//! generator may store (its *envelope*, see [`CodegenFootprint`]), and writes
//! with overlapping envelopes are ordered, while reads of untouched bits
//! stay independent. Runtime buffers shared by every lane (the event ring,
//! comb-capture flags, and trigger bytes) are serialized as whole resources.
//! Waveform notification bytes need no ordering: generated code only ever
//! sets them to one with plain byte stores.

use celox_analysis::dependence::MemoryDependencyTracker;
use celox_analysis::lanes::{
    LaneAssignmentInput, LaneAssignmentOptions, LaneError, TaskFormationOptions,
    form_lane_tasks_separated, form_lane_tasks_with_options, list_schedule_lanes,
    verify_lane_tasks,
};
use celox_analysis::memory::{MemoryEffect, MemoryLocation, effects_may_alias};
use celox_state_layout::MemoryLayout;

pub use celox_analysis::lanes::{LaneTask, LaneWait};

use crate::ir::{
    AbsoluteAddr, ExecutionUnit, LaneUnit, RegionedAbsoluteAddr, RegisterId, RegisterType,
    SIRInstruction, SIROffset, SIRTerminator, SPARSE_WORKING_REGION, STABLE_REGION,
};

/// Storage domains compared by the dependency analysis.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Storage {
    /// The simulation state image, addressed by physical bit offset.
    ///
    /// Generated code never changes bits outside an access, even when it
    /// stores a wider envelope, so reads and writes are compared by bit.
    /// Location lengths in this storage count bits.
    StateBits,
    /// Read-modify-write envelopes of writes, by physical byte offset.
    WriteEnvelope,
    /// The runtime-event ring, which has a single-producer append protocol.
    RuntimeEvents,
    /// Per-site comb-capture enable bytes.
    CaptureFlags,
    /// Packed event trigger bytes, updated with byte read-modify-writes.
    Triggers,
    /// External functions, which need not be thread-safe and are called in
    /// program order.
    ExternCalls,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ParallelPlanError {
    #[error("lane-partitioned kernel has an invalid lane or dependency: {0:?}")]
    Lanes(LaneError),
    #[error("lane-partitioned kernel violates dependency {predecessor} -> {unit}")]
    Unordered { predecessor: usize, unit: usize },
}

/// Code generator whose widened writes a concurrency plan must respect.
///
/// Both generators write a static field with read-modify-write accesses
/// that start at the field's first byte and may end past its last byte. A
/// dynamically addressed write stays within its object plus a few bytes,
/// and is planned as a write of its whole home with a 16-byte overhang.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CodegenFootprint {
    /// x86-64 and AArch64 native code. A static field of `n` bytes is
    /// written in parts of at most eight bytes; the last part is rounded up
    /// to 1, 2, 4, or 8 bytes. Element-strided arrays with padding are
    /// written per element, and a part may run past the end of its element
    /// slot; arrays without padding are written like any other field.
    Native,
    /// Cranelift code. A static field written from a register of at most 64
    /// bits within one 64-bit word is rounded up to 1, 2, 4, or 8 bytes;
    /// any other static write is a sequence of 8-byte words. Commits choose
    /// the same way by the width of the committed object. Cranelift only
    /// compiles packed layouts.
    Cranelift,
}

/// The kind of a write, as far as it selects generated code.
#[derive(Debug, Clone, Copy)]
enum WriteKind {
    /// A store from a register of the given width.
    Store { source_width: usize },
    /// A copy between two homes of an object of the given width.
    Commit { object_width: usize },
}

impl CodegenFootprint {
    /// Bytes, relative to the field's first byte, that a static write of
    /// `width` bits at bit `shift` of its first byte may store.
    fn static_write_span(self, shift: usize, width: usize, kind: WriteKind) -> usize {
        let width = width.max(1);
        let bytes = (shift + width).div_ceil(8);
        let words = (shift + width).div_ceil(64) * 8;
        match self {
            Self::Native => {
                let tail = (bytes - 1) % 8 + 1;
                bytes + tail.next_power_of_two() - tail
            }
            Self::Cranelift => match kind {
                WriteKind::Store { source_width } if source_width <= 64 && shift + width <= 64 => {
                    bytes.next_power_of_two()
                }
                WriteKind::Commit { object_width } if object_width <= 64 => {
                    bytes.next_power_of_two()
                }
                WriteKind::Commit { .. } if shift == 0 && width.is_multiple_of(8) => bytes,
                _ => words,
            },
        }
    }
}

/// One physical part of a static access: its first byte relative to the
/// plane base, the bit shift within that byte, and its width.
#[derive(Debug, Clone, Copy)]
struct StaticPart {
    byte: usize,
    shift: usize,
    width: usize,
}

/// Parts beyond which a static access to a strided array is treated as an
/// access to the whole home.
const MAX_STRIDED_PARTS: usize = 64;

struct UnitEffects<'a> {
    layout: &'a MemoryLayout<AbsoluteAddr>,
    footprint: CodegenFootprint,
    reads: Vec<MemoryEffect<Storage>>,
    writes: Vec<MemoryEffect<Storage>>,
}

const fn align_up(value: usize, alignment: usize) -> usize {
    value.div_ceil(alignment) * alignment
}

/// Bytes past an object that a dynamically addressed write may touch.
const DYNAMIC_WRITE_OVERHANG: usize = 16;

impl<'a> UnitEffects<'a> {
    fn new(layout: &'a MemoryLayout<AbsoluteAddr>, footprint: CodegenFootprint) -> Self {
        Self {
            layout,
            footprint,
            reads: Vec::new(),
            writes: Vec::new(),
        }
    }

    fn planes(&self, object: &AbsoluteAddr) -> usize {
        self.layout.plane_count(object)
    }

    fn region_base(&self, address: &RegionedAbsoluteAddr) -> Option<usize> {
        let object = address.absolute_addr();
        match address.region {
            STABLE_REGION => self.layout.offsets.get(&object).copied(),
            SPARSE_WORKING_REGION => self
                .layout
                .sparse_offsets
                .get(&object)
                .map(|offset| self.layout.sparse_base_offset + offset),
            _ => self
                .layout
                .working_offsets
                .get(&object)
                .map(|offset| self.layout.working_base_offset + offset),
        }
    }

    /// State bytes `[offset, offset + byte_len)`.
    fn range(offset: usize, byte_len: usize) -> MemoryEffect<Storage> {
        Self::bit_range(offset * 8, byte_len * 8)
    }

    /// State bits `[offset, offset + bit_len)`.
    fn bit_range(offset: usize, bit_len: usize) -> MemoryEffect<Storage> {
        MemoryEffect::Exact(MemoryLocation {
            object: Storage::StateBits,
            offset: offset as i64,
            byte_len: bit_len,
        })
    }

    fn envelope_range(offset: usize, byte_len: usize) -> MemoryEffect<Storage> {
        MemoryEffect::Exact(MemoryLocation {
            object: Storage::WriteEnvelope,
            offset: offset as i64,
            byte_len,
        })
    }

    /// Physical parts of a static access, relative to the plane base, or
    /// `None` when the access is treated as covering its whole home.
    fn static_parts(
        &self,
        address: &RegionedAbsoluteAddr,
        offset: &SIROffset,
        width: usize,
    ) -> Option<Vec<StaticPart>> {
        if address.region == SPARSE_WORKING_REGION {
            return None;
        }
        let bit_offset = offset.constant_bit_offset()?;
        let width = width.max(1);
        // Without padding the elements are contiguous, and code generators
        // write the access as one field, rounding only its last part.
        let Some(array) = self
            .layout
            .unpacked_arrays
            .get(&address.absolute_addr())
            .filter(|array| array.element_stride * 8 != array.element_width)
        else {
            return Some(vec![StaticPart {
                byte: bit_offset / 8,
                shift: bit_offset % 8,
                width,
            }]);
        };
        // Element-strided storage: each element starts its own slot.
        let element_width = array.element_width.max(1);
        let first = bit_offset / element_width;
        let last = (bit_offset + width - 1) / element_width;
        if last >= array.element_count || last - first >= MAX_STRIDED_PARTS {
            return None;
        }
        Some(
            (first..=last)
                .map(|element| {
                    let element_start = element * element_width;
                    let low = bit_offset.max(element_start) - element_start;
                    let high =
                        (bit_offset + width).min(element_start + element_width) - element_start;
                    StaticPart {
                        byte: element * array.element_stride + low / 8,
                        shift: low % 8,
                        width: high - low,
                    }
                })
                .collect(),
        )
    }

    /// The bytes one write may store, including bytes a read-modify-write
    /// stores back unchanged.
    fn envelope(
        &self,
        address: &RegionedAbsoluteAddr,
        offset: &SIROffset,
        width: usize,
        kind: WriteKind,
        effects: &mut Vec<MemoryEffect<Storage>>,
    ) {
        let object = address.absolute_addr();
        let Some(base) = self
            .region_base(address)
            .filter(|_| self.layout.widths.contains_key(&object))
        else {
            effects.push(MemoryEffect::UnknownObject(Storage::WriteEnvelope));
            return;
        };
        let Some(parts) = self.static_parts(address, offset, width) else {
            self.whole_envelope(address, base, effects);
            return;
        };
        let plane = self.layout.plane_size(&object);
        let planes = self.planes(&object);
        for part in parts {
            let span = self
                .footprint
                .static_write_span(part.shift, part.width, kind);
            for plane_index in 0..planes {
                effects.push(Self::envelope_range(
                    base + plane_index * plane + part.byte,
                    span,
                ));
            }
        }
    }

    /// Envelope of an access to anywhere in a home.
    fn whole_envelope(
        &self,
        address: &RegionedAbsoluteAddr,
        base: usize,
        effects: &mut Vec<MemoryEffect<Storage>>,
    ) {
        let object = address.absolute_addr();
        let plane = self.layout.plane_size(&object);
        let planes = self.planes(&object);
        let extent = if address.region == SPARSE_WORKING_REGION {
            (planes - 1) * plane + align_up(plane, 8)
        } else {
            plane * planes
        };
        effects.push(Self::envelope_range(base, extent + DYNAMIC_WRITE_OVERHANG));
        if address.region == SPARSE_WORKING_REGION
            && let Some(sparse) = self.layout.sparse_layouts.get(&object)
        {
            effects.push(Self::envelope_range(
                sparse.dirty_words_offset,
                sparse.dirty_word_count.max(1) * 8,
            ));
            effects.push(Self::envelope_range(
                sparse.summary_words_offset,
                sparse.summary_word_count.max(1) * 8,
            ));
        }
    }

    /// Every byte owned by one home, including sparse write metadata.
    fn home(&self, address: &RegionedAbsoluteAddr, effects: &mut Vec<MemoryEffect<Storage>>) {
        let object = address.absolute_addr();
        let Some(base) = self
            .region_base(address)
            .filter(|_| self.layout.widths.contains_key(&object))
        else {
            effects.push(MemoryEffect::UnknownObject(Storage::StateBits));
            return;
        };
        let plane = self.layout.plane_size(&object);
        let planes = self.planes(&object);
        if address.region == SPARSE_WORKING_REGION {
            let extent = (planes - 1) * plane + align_up(plane, 8);
            effects.push(Self::range(base, extent.max(1)));
            if let Some(sparse) = self.layout.sparse_layouts.get(&object) {
                effects.push(Self::range(
                    sparse.dirty_words_offset,
                    sparse.dirty_word_count.max(1) * 8,
                ));
                effects.push(Self::range(
                    sparse.summary_words_offset,
                    sparse.summary_word_count.max(1) * 8,
                ));
            }
            return;
        }
        effects.push(Self::range(base, (plane * planes).max(1)));
    }

    /// The bits holding one logical bit range of an object.
    fn bits(
        &self,
        address: &RegionedAbsoluteAddr,
        offset: &SIROffset,
        width: usize,
        effects: &mut Vec<MemoryEffect<Storage>>,
    ) {
        let object = address.absolute_addr();
        let base = self
            .region_base(address)
            .filter(|_| self.layout.widths.contains_key(&object));
        let (Some(parts), Some(base)) = (self.static_parts(address, offset, width), base) else {
            self.home(address, effects);
            return;
        };
        let plane = self.layout.plane_size(&object) * 8;
        let planes = self.planes(&object);
        for part in parts {
            let first = (part.byte * 8 + part.shift).min(plane);
            let end =
                (part.byte * 8 + part.shift + part.width).clamp(first + 1, plane.max(first + 1));
            for plane_index in 0..planes {
                effects.push(Self::bit_range(
                    base * 8 + plane_index * plane + first,
                    end - first,
                ));
            }
        }
    }

    fn read(&mut self, address: &RegionedAbsoluteAddr, offset: &SIROffset, width: usize) {
        let mut effects = std::mem::take(&mut self.reads);
        self.bits(address, offset, width, &mut effects);
        self.reads = effects;
    }

    fn write(
        &mut self,
        address: &RegionedAbsoluteAddr,
        offset: &SIROffset,
        width: usize,
        kind: WriteKind,
    ) {
        let mut effects = std::mem::take(&mut self.writes);
        self.bits(address, offset, width, &mut effects);
        self.envelope(address, offset, width, kind, &mut effects);
        self.writes = effects;
    }

    fn write_home(&mut self, address: &RegionedAbsoluteAddr) {
        let mut effects = std::mem::take(&mut self.writes);
        self.home(address, &mut effects);
        match self.region_base(address) {
            Some(base) if self.layout.widths.contains_key(&address.absolute_addr()) => {
                self.whole_envelope(address, base, &mut effects);
            }
            _ => effects.push(MemoryEffect::UnknownObject(Storage::WriteEnvelope)),
        }
        self.writes = effects;
    }

    fn resource(&mut self, storage: Storage) {
        self.writes.push(MemoryEffect::UnknownObject(storage));
    }

    /// A call reads and writes the whole objects its effects list, and its
    /// frames on the one call stack, which every other call uses too.
    fn call(&mut self, effects: &celox_sir::CallEffects<RegionedAbsoluteAddr>) {
        if effects.kernel {
            // A native kernel inside can read and write anything.
            for storage in [
                Storage::StateBits,
                Storage::WriteEnvelope,
                Storage::RuntimeEvents,
                Storage::CaptureFlags,
                Storage::Triggers,
                Storage::ExternCalls,
            ] {
                self.reads.push(MemoryEffect::UnknownObject(storage));
                self.resource(storage);
            }
            return;
        }
        let mut reads = std::mem::take(&mut self.reads);
        for object in &effects.reads {
            self.home(object, &mut reads);
        }
        self.reads = reads;
        for object in &effects.writes {
            self.write_home(object);
        }
        match self.layout.call_stack {
            Some(stack) => {
                // The depth word is followed by the frames.
                let bytes = stack.base_offset + stack.size - stack.depth_offset;
                self.reads.push(Self::range(stack.depth_offset, bytes));
                self.writes.push(Self::range(stack.depth_offset, bytes));
                self.writes
                    .push(Self::envelope_range(stack.depth_offset, bytes));
            }
            None => {
                self.reads
                    .push(MemoryEffect::UnknownObject(Storage::StateBits));
                self.resource(Storage::StateBits);
            }
        }
        // Its host resources are its instruction's `host_effects`, as any
        // instruction's are (see `collect`).
    }

    /// The resources outside the state that `host` names.
    fn host(&mut self, host: celox_sir::HostEffects) {
        for (used, storage) in [
            (host.triggers, Storage::Triggers),
            (host.capture_flags, Storage::CaptureFlags),
            (host.runtime_events, Storage::RuntimeEvents),
            (host.extern_calls, Storage::ExternCalls),
        ] {
            if used {
                self.resource(storage);
            }
        }
    }

    fn collect(&mut self, unit: &ExecutionUnit<RegionedAbsoluteAddr>) {
        for block in unit.blocks.values() {
            for instruction in &block.instructions {
                match instruction {
                    SIRInstruction::Load(_, address, offset, width) => {
                        self.read(address, offset, *width);
                    }
                    SIRInstruction::Store(address, offset, width, source, _, _) => {
                        if address.region == SPARSE_WORKING_REGION {
                            // A sparse store also updates its dirty metadata.
                            self.write_home(address);
                        } else {
                            let source_width = unit
                                .register_map
                                .get(source)
                                .map_or(usize::MAX, |register| register.width());
                            self.write(address, offset, *width, WriteKind::Store { source_width });
                        }
                    }
                    SIRInstruction::Commit(source, destination, offset, width, _) => {
                        self.read(source, offset, *width);
                        if source.region == SPARSE_WORKING_REGION {
                            // A sparse commit consumes and clears dirty bits,
                            // and copies only the chunks they select.
                            self.write_home(source);
                            self.write_home(destination);
                        } else {
                            let object_width = self
                                .layout
                                .widths
                                .get(&destination.absolute_addr())
                                .copied()
                                .unwrap_or(usize::MAX);
                            self.write(
                                destination,
                                offset,
                                *width,
                                WriteKind::Commit { object_width },
                            );
                        }
                    }
                    SIRInstruction::Call { effects, .. } => self.call(effects),
                    SIRInstruction::RuntimeEvent { .. }
                    | SIRInstruction::CombCaptureEvent { .. }
                    | SIRInstruction::CombCaptureEnableIfChanged { .. }
                    | SIRInstruction::ExternCall { .. }
                    | SIRInstruction::Imm(..)
                    | SIRInstruction::Binary(..)
                    | SIRInstruction::Unary(..)
                    | SIRInstruction::Concat(..)
                    | SIRInstruction::Slice(..)
                    | SIRInstruction::Mux(..) => {}
                }
                // What it does outside the state, from the one query that
                // call summaries are built from too.
                self.host(instruction.host_effects());
            }
        }
    }
}

/// Memory effects of one unit or compiled task on a physical layout.
#[derive(Debug, Clone)]
pub struct Footprint {
    reads: Vec<MemoryEffect<Storage>>,
    writes: Vec<MemoryEffect<Storage>>,
}

impl Footprint {
    /// A task without memory effects.
    pub fn empty() -> Self {
        Self {
            reads: Vec::new(),
            writes: Vec::new(),
        }
    }

    /// Effects of `unit` when compiled by `codegen` for `layout`.
    pub fn of_unit(
        unit: &ExecutionUnit<RegionedAbsoluteAddr>,
        layout: &MemoryLayout<AbsoluteAddr>,
        codegen: CodegenFootprint,
    ) -> Self {
        let mut effects = UnitEffects::new(layout, codegen);
        effects.collect(unit);
        Self {
            reads: effects.reads,
            writes: effects.writes,
        }
    }
}

/// Dependencies of every footprint on earlier footprints of one kernel.
fn footprint_dependencies(footprints: impl IntoIterator<Item = Footprint>) -> Vec<Vec<usize>> {
    let diagnostic = tracing::enabled!(target: "celox::parallel", tracing::Level::TRACE);
    let mut history: Vec<Footprint> = Vec::new();
    let mut tracker = MemoryDependencyTracker::<Storage, usize>::default();
    let mut predecessors = Vec::new();
    let mut dependencies = std::collections::BTreeSet::new();
    for (index, footprint) in footprints.into_iter().enumerate() {
        tracing::trace!(target: "celox::parallel", event = "footprint", unit = index,
            reads = ?footprint.reads, writes = ?footprint.writes);
        dependencies.clear();
        if diagnostic {
            history.push(footprint.clone());
        }
        tracker.add_event(index, footprint.reads, footprint.writes, &mut dependencies);
        if diagnostic {
            for &predecessor in &dependencies {
                let before = &history[predecessor];
                let after = &history[index];
                for (hazard, left, right) in [
                    ("RAW", &before.writes, &after.reads),
                    ("WAR", &before.reads, &after.writes),
                    ("WAW", &before.writes, &after.writes),
                ] {
                    // One exact conflicting pair explains each hazard edge.
                    // Exhaustively expanding the Cartesian product is quadratic
                    // for large fused kernels and obscures the scheduler decision.
                    if let Some((producer, consumer)) = left.iter().find_map(|&producer| {
                        right
                            .iter()
                            .copied()
                            .find(|&consumer| {
                                celox_analysis::memory::effects_may_alias(producer, consumer)
                            })
                            .map(|consumer| (producer, consumer))
                    }) {
                        tracing::trace!(target: "celox::parallel", event = "hazard", predecessor,
                            unit = index, hazard, representative = true, producer = ?producer, consumer = ?consumer);
                    }
                }
            }
        }
        predecessors.push(dependencies.iter().copied().collect());
        tracing::trace!(target: "celox::parallel", event = "physical_dependencies", unit = index,
            predecessors = ?predecessors[index]);
    }
    predecessors
}

/// Dependencies of every unit on earlier units of the same kernel.
pub fn unit_dependencies(
    units: &[&LaneUnit<RegionedAbsoluteAddr>],
    layout: &MemoryLayout<AbsoluteAddr>,
    codegen: CodegenFootprint,
) -> Vec<Vec<usize>> {
    footprint_dependencies(
        units
            .iter()
            .map(|unit| Footprint::of_unit(&unit.unit, layout, codegen)),
    )
}

/// Sparse staging class of a unit: 1 when it stores sparse next-state data,
/// 2 when it commits sparse data. Native code generation commits every
/// active sparse object when one function contains both, so such units never
/// share a task. Only such a function marks and scans the shared sparse
/// "active" bitmap, so keeping the classes apart also keeps that bitmap out
/// of every lane task's footprint.
fn sparse_class(unit: &ExecutionUnit<RegionedAbsoluteAddr>) -> u8 {
    let mut class = 0;
    for instruction in unit.blocks.values().flat_map(|block| &block.instructions) {
        match instruction {
            SIRInstruction::Store(address, ..) if address.region == SPARSE_WORKING_REGION => {
                class |= 1;
            }
            SIRInstruction::Commit(source, ..) if source.region == SPARSE_WORKING_REGION => {
                class |= 2;
            }
            _ => {}
        }
    }
    class
}

/// Cut a partitioned kernel into lane tasks whose waits honour every memory
/// dependency between its units.
///
/// The tasks are returned in a valid sequential order. Each task's `items`
/// are indices into `units`.
pub fn plan_parallel_kernel(
    units: &[&LaneUnit<RegionedAbsoluteAddr>],
    layout: &MemoryLayout<AbsoluteAddr>,
    lanes: u32,
    codegen: CodegenFootprint,
) -> Result<Vec<LaneTask>, ParallelPlanError> {
    let predecessors = unit_dependencies(units, layout, codegen);
    let unit_lanes = units.iter().map(|unit| unit.lane).collect::<Vec<_>>();
    let classes = units
        .iter()
        .map(|unit| sparse_class(&unit.unit))
        .collect::<Vec<_>>();
    let publish_after = publication_boundaries(&unit_lanes, &predecessors);
    let tasks = form_lane_tasks_with_options(
        lanes,
        &unit_lanes,
        &predecessors,
        &classes,
        TaskFormationOptions {
            publish_after: &publish_after,
            ..TaskFormationOptions::default()
        },
    )
    .map_err(ParallelPlanError::Lanes)?;
    verify_lane_tasks(lanes, &tasks, &predecessors)
        .map_err(|(predecessor, unit)| ParallelPlanError::Unordered { predecessor, unit })?;
    Ok(tasks)
}

// A consumer cannot start before the latest producer on each other lane.
// Earlier publications only help when another consumer needs them sooner.
fn publication_boundaries(unit_lanes: &[u32], predecessors: &[Vec<usize>]) -> Vec<bool> {
    let mut publish = vec![false; unit_lanes.len()];
    let mut latest = std::collections::BTreeMap::<u32, usize>::new();
    for (consumer, dependencies) in predecessors.iter().enumerate() {
        latest.clear();
        for &producer in dependencies {
            let lane = unit_lanes[producer];
            if lane != unit_lanes[consumer] {
                latest
                    .entry(lane)
                    .and_modify(|old| *old = (*old).max(producer))
                    .or_insert(producer);
            }
        }
        for &producer in latest.values() {
            publish[producer] = true;
        }
    }
    publish
}

/// Waits of tasks whose code is final.
///
/// Code generation may rewrite a task's merged SIR (for example by
/// coalescing stores or redirecting staged writes), which can change the
/// bytes it writes. Given the footprint of every compiled task in task
/// order, this recomputes the waits so every task stays one task and every
/// dependency between the final effects is honoured.
pub fn plan_fixed_tasks(
    lanes: u32,
    task_lanes: &[u32],
    footprints: Vec<Footprint>,
) -> Result<Vec<LaneTask>, ParallelPlanError> {
    let predecessors = footprint_dependencies(footprints);
    // Class 3 never shares a task.
    let classes = vec![3; task_lanes.len()];
    let tasks = form_lane_tasks_separated(lanes, task_lanes, &predecessors, &classes)
        .map_err(ParallelPlanError::Lanes)?;
    verify_lane_tasks(lanes, &tasks, &predecessors)
        .map_err(|(predecessor, unit)| ParallelPlanError::Unordered { predecessor, unit })?;
    debug_assert_eq!(tasks.len(), task_lanes.len());
    Ok(tasks)
}

/// Default RepCut-style instruction replication budget as a percentage of a
/// kernel's total instruction count.
pub const DEFAULT_REPCUT_BUDGET_PERCENT: u64 = 15;

/// Maximum non-store instructions in a pure single-block producer eligible for
/// cross-lane replication.
const MAX_REPCUT_PRODUCER_INSTS: usize = 64;

/// Estimated cost (in SIR instructions) of one cross-lane synchronization wait
/// used by the post-opt SIR list scheduler.
const SIR_PARTITION_SYNC_COST: u64 = 64;

/// Locality slack (in SIR instructions) used by the post-opt SIR list scheduler.
const SIR_PARTITION_LOCALITY_SLACK: u64 = 8;

/// Summary of a pure single-block producer eligible for RepCut-style
/// cross-lane SSA replication.
struct PureProducerInfo {
    /// Non-store instructions forming the producer's computation.
    non_store_insts: usize,
    /// Map from canonical physical byte offset (`layout.offsets[addr]`) to
    /// `(source_register, object_bit_width, source_register_type)`.
    stored_homes: crate::HashMap<usize, (RegisterId, usize, RegisterType)>,
}

fn effects_conflict(left: &[MemoryEffect<Storage>], right: &[MemoryEffect<Storage>]) -> bool {
    left.iter()
        .any(|&a| right.iter().any(|&b| effects_may_alias(a, b)))
}

fn footprints_have_hazard(producer: &Footprint, consumer: &Footprint) -> bool {
    effects_conflict(&producer.writes, &consumer.reads)
        || effects_conflict(&producer.reads, &consumer.writes)
        || effects_conflict(&producer.writes, &consumer.writes)
}

/// Analyze whether `unit` is a pure single-block producer whose computation can
/// be replicated into cross-lane consumers without duplicating its stores.
fn analyze_pure_producer(
    unit: &ExecutionUnit<RegionedAbsoluteAddr>,
    layout: &MemoryLayout<AbsoluteAddr>,
) -> Option<PureProducerInfo> {
    if unit.blocks.len() != 1 {
        return None;
    }
    let block = unit.blocks.get(&unit.entry_block_id)?;
    if !block.params.is_empty() || !matches!(block.terminator, SIRTerminator::Return) {
        return None;
    }
    let mut stored_homes = crate::HashMap::default();
    let mut loaded_homes = crate::HashSet::default();
    let mut non_store_insts = 0usize;

    for inst in &block.instructions {
        if inst.host_effects() != celox_sir::HostEffects::default() {
            return None;
        }
        match inst {
            SIRInstruction::Imm(..)
            | SIRInstruction::Binary(..)
            | SIRInstruction::Unary(..)
            | SIRInstruction::Concat(..)
            | SIRInstruction::Slice(..)
            | SIRInstruction::Mux(..) => {
                non_store_insts += 1;
            }
            SIRInstruction::Load(_, addr, offset, _) => {
                if addr.region != STABLE_REGION || offset.constant_bit_offset().is_none() {
                    return None;
                }
                let home = *layout.offsets.get(&addr.absolute_addr())?;
                loaded_homes.insert(home);
                non_store_insts += 1;
            }
            SIRInstruction::Store(addr, offset, width, src, triggers, _) => {
                if addr.region != STABLE_REGION || !triggers.is_empty() {
                    return None;
                }
                if offset.constant_bit_offset() != Some(0) {
                    return None;
                }
                let object = addr.absolute_addr();
                if layout.unpacked_arrays.contains_key(&object) {
                    return None;
                }
                let obj_width = *layout.widths.get(&object)?;
                if *width != obj_width || obj_width == 0 {
                    return None;
                }
                let home = *layout.offsets.get(&object)?;
                let src_ty = unit.register_map.get(src)?.clone();
                if stored_homes
                    .insert(home, (*src, obj_width, src_ty))
                    .is_some()
                {
                    return None;
                }
            }
            SIRInstruction::Commit(..)
            | SIRInstruction::Call { .. }
            | SIRInstruction::RuntimeEvent { .. }
            | SIRInstruction::CombCaptureEvent { .. }
            | SIRInstruction::CombCaptureEnableIfChanged { .. }
            | SIRInstruction::ExternCall { .. } => return None,
        }
    }
    if stored_homes.is_empty()
        || non_store_insts == 0
        || non_store_insts > MAX_REPCUT_PRODUCER_INSTS
    {
        return None;
    }
    // Reject self-referential producers that read any home they also write.
    if stored_homes.keys().any(|home| loaded_homes.contains(home)) {
        return None;
    }
    Some(PureProducerInfo {
        non_store_insts,
        stored_homes,
    })
}

/// True if no terminator in `unit` branches or jumps back to `entry_block_id`.
fn entry_has_no_predecessors(unit: &ExecutionUnit<RegionedAbsoluteAddr>) -> bool {
    let entry = unit.entry_block_id;
    !unit.blocks.values().any(|block| match &block.terminator {
        SIRTerminator::Jump(target, _) => *target == entry,
        SIRTerminator::Branch {
            true_block,
            false_block,
            ..
        } => true_block.0 == entry || false_block.0 == entry,
        SIRTerminator::Switch { cases, default, .. } => {
            *default == entry || cases.iter().any(|case| case.target == entry)
        }
        SIRTerminator::Return | SIRTerminator::Error(_) => false,
    })
}

fn next_fresh_register_id(unit: &ExecutionUnit<RegionedAbsoluteAddr>) -> usize {
    let mut next = unit
        .register_map
        .keys()
        .map(|reg| reg.0 + 1)
        .max()
        .unwrap_or(0);
    for block in unit.blocks.values() {
        for &param in &block.params {
            next = next.max(param.0 + 1);
        }
        for inst in &block.instructions {
            if let Some(def) = inst.defined_register() {
                next = next.max(def.0 + 1);
            }
            inst.for_each_use(|r| next = next.max(r.0 + 1));
        }
        block.terminator.for_each_use(|r| next = next.max(r.0 + 1));
    }
    next
}

/// Inline pure single-block `producer` at the start of `consumer`'s entry block
/// (dropping all `Store`s from the replicated copy) and rewrite every matching
/// `Load` of `producer`'s outputs in `consumer` to read the replicated SSA
/// registers directly.
fn replicate_producer_into_consumer(
    producer: &ExecutionUnit<RegionedAbsoluteAddr>,
    info: &PureProducerInfo,
    consumer: &mut ExecutionUnit<RegionedAbsoluteAddr>,
    layout: &MemoryLayout<AbsoluteAddr>,
) -> bool {
    let Some(prod_block) = producer.blocks.get(&producer.entry_block_id) else {
        return false;
    };
    let mut next_reg = next_fresh_register_id(consumer);
    let mut reg_remap: crate::HashMap<RegisterId, RegisterId> = crate::HashMap::default();
    let mut prefix: Vec<SIRInstruction<RegionedAbsoluteAddr>> =
        Vec::with_capacity(info.non_store_insts);

    for inst in &prod_block.instructions {
        if matches!(inst, SIRInstruction::Store(..)) {
            continue;
        }
        let mut cloned = inst.clone();
        let mut remap = |reg: &mut RegisterId| {
            let mapped = *reg_remap.entry(*reg).or_insert_with(|| {
                let id = RegisterId(next_reg);
                next_reg += 1;
                if let Some(ty) = producer.register_map.get(reg) {
                    consumer.register_map.insert(id, ty.clone());
                }
                id
            });
            *reg = mapped;
        };
        cloned.for_each_use_mut(&mut remap);
        if let Some(def) = cloned.defined_register_mut() {
            remap(def);
        }
        prefix.push(cloned);
    }

    // Resolve remapped SSA registers for every stored home of `producer`.
    let mut home_values: crate::HashMap<usize, (RegisterId, usize, RegisterType)> =
        crate::HashMap::default();
    for (&home, &(orig_src, width, ref ty)) in &info.stored_homes {
        let Some(&mapped_src) = reg_remap.get(&orig_src) else {
            return false;
        };
        home_values.insert(home, (mapped_src, width, ty.clone()));
    }

    let mut replacements: crate::HashMap<RegisterId, RegisterId> = crate::HashMap::default();
    let mut replaced_any = false;
    for block in consumer.blocks.values_mut() {
        let mut new_insts = Vec::with_capacity(block.instructions.len());
        for inst in std::mem::take(&mut block.instructions) {
            if let SIRInstruction::Load(dst, addr, ref offset, width) = inst
                && addr.region == STABLE_REGION
                && let Some(bit_off) = offset.constant_bit_offset()
                && !layout.unpacked_arrays.contains_key(&addr.absolute_addr())
                && let Some(&home) = layout.offsets.get(&addr.absolute_addr())
                && let Some(&(src_reg, obj_width, ref src_ty)) = home_values.get(&home)
                && let Some(dst_ty) = consumer.register_map.get(&dst)
            {
                if bit_off == 0 && width == obj_width && dst_ty == src_ty {
                    replacements.insert(dst, src_reg);
                    replaced_any = true;
                    continue;
                }
                let same_state_kind = matches!(
                    (src_ty, dst_ty),
                    (
                        RegisterType::Bit { signed: false, .. },
                        RegisterType::Bit { signed: false, .. }
                    ) | (RegisterType::Logic { .. }, RegisterType::Logic { .. })
                );
                if same_state_kind && width > 0 && bit_off.saturating_add(width) <= obj_width {
                    new_insts.push(SIRInstruction::Slice(dst, src_reg, bit_off, width));
                    replaced_any = true;
                    continue;
                }
            }
            new_insts.push(inst);
        }
        block.instructions = new_insts;
    }

    if !replaced_any {
        return false;
    }

    if !replacements.is_empty() {
        for block in consumer.blocks.values_mut() {
            for inst in &mut block.instructions {
                inst.for_each_use_mut(|reg| {
                    while let Some(&next) = replacements.get(reg) {
                        *reg = next;
                    }
                });
            }
            block.terminator.for_each_use_mut(|reg| {
                while let Some(&next) = replacements.get(reg) {
                    *reg = next;
                }
            });
        }
    }

    if let Some(entry) = consumer.blocks.get_mut(&consumer.entry_block_id) {
        prefix.append(&mut entry.instructions);
        entry.instructions = prefix;
        true
    } else {
        false
    }
}

/// Eliminate cross-lane RAW waits by replicating small, pure single-block
/// producers into cross-lane consumers without duplicating their stores
/// (RepCut-style replication).
///
/// Replicated copies compute into local SSA registers and drop every `Store`,
/// preventing any concurrent WAW hazard while the original producer continues
/// updating architectural state on its owning lane. The final concurrency plan
/// is always verified against exact physical bit/envelope footprints by
/// [`plan_parallel_kernel`], and the original units/plan are kept unchanged
/// unless total cross-lane waits strictly decrease.
pub fn apply_repcut_replication(
    units: &mut [LaneUnit<RegionedAbsoluteAddr>],
    layout: &MemoryLayout<AbsoluteAddr>,
    lanes: u32,
    codegen: CodegenFootprint,
    replication_budget_percent: u64,
) -> Result<Vec<LaneTask>, ParallelPlanError> {
    let refs: Vec<&LaneUnit<RegionedAbsoluteAddr>> = units.iter().collect();
    let baseline_tasks = plan_parallel_kernel(&refs, layout, lanes, codegen)?;
    let baseline_waits: usize = baseline_tasks.iter().map(|t| t.waits.len()).sum();
    if baseline_waits == 0 || replication_budget_percent == 0 || units.len() < 2 {
        return Ok(baseline_tasks);
    }

    let footprints: Vec<Footprint> = units
        .iter()
        .map(|u| Footprint::of_unit(&u.unit, layout, codegen))
        .collect();
    let predecessors = footprint_dependencies(footprints.iter().cloned());
    let pure_info: Vec<Option<PureProducerInfo>> = units
        .iter()
        .enumerate()
        .map(|(idx, u)| {
            predecessors[idx]
                .is_empty()
                .then(|| analyze_pure_producer(&u.unit, layout))
                .flatten()
        })
        .collect();

    let total_insts: usize = units
        .iter()
        .map(|u| {
            u.unit
                .blocks
                .values()
                .map(|b| b.instructions.len())
                .sum::<usize>()
        })
        .sum();
    let max_replicated =
        ((total_insts as u128 * u128::from(replication_budget_percent)) / 100).max(1) as usize;

    let mut candidate_units: Vec<LaneUnit<RegionedAbsoluteAddr>> = units.to_vec();
    let mut replicated_insts = 0usize;
    let mut modified_any = false;

    for v in 0..units.len() {
        if replicated_insts >= max_replicated
            || !entry_has_no_predecessors(&candidate_units[v].unit)
        {
            continue;
        }
        let consumer_lane = units[v].lane;
        // Group cross-lane predecessors of `v` by their owning lane so we can
        // eliminate an entire remote-lane wait edge in one step.
        let mut by_remote_lane: std::collections::BTreeMap<u32, Vec<usize>> =
            std::collections::BTreeMap::new();
        for &u in &predecessors[v] {
            if units[u].lane != consumer_lane {
                by_remote_lane.entry(units[u].lane).or_default().push(u);
            }
        }
        for producers in by_remote_lane.values() {
            let group_cost: usize = producers
                .iter()
                .filter_map(|&u| pure_info[u].as_ref().map(|info| info.non_store_insts))
                .sum();
            let all_eligible = producers.iter().all(|&u| {
                let Some(info) = pure_info[u].as_ref() else {
                    return false;
                };
                if info.non_store_insts == 0 {
                    return false;
                }
                // No WAR or WAW conflict between `u` and `v`.
                if effects_conflict(&footprints[u].reads, &footprints[v].writes)
                    || effects_conflict(&footprints[u].writes, &footprints[v].writes)
                {
                    return false;
                }
                // No earlier unit `k < v` may write anything read by `u`, and no
                // intervening unit `u < k < v` may overwrite `u`'s outputs.
                for (k, fp) in footprints.iter().enumerate().take(v) {
                    if k != u && effects_conflict(&fp.writes, &footprints[u].reads) {
                        return false;
                    }
                    if k > u && effects_conflict(&fp.writes, &footprints[u].writes) {
                        return false;
                    }
                }
                true
            });
            if !all_eligible || replicated_insts + group_cost > max_replicated {
                continue;
            }
            let mut trial_consumer = candidate_units[v].unit.clone();
            let mut ok = true;
            for &u in producers {
                let info = pure_info[u].as_ref().expect("checked pure producer");
                if !replicate_producer_into_consumer(
                    &units[u].unit,
                    info,
                    &mut trial_consumer,
                    layout,
                ) {
                    ok = false;
                    break;
                }
            }
            if !ok {
                continue;
            }
            let trial_fp = Footprint::of_unit(&trial_consumer, layout, codegen);
            if producers
                .iter()
                .any(|&u| footprints_have_hazard(&footprints[u], &trial_fp))
            {
                continue;
            }
            candidate_units[v].unit = trial_consumer;
            replicated_insts += group_cost;
            modified_any = true;
        }
    }

    if !modified_any {
        return Ok(baseline_tasks);
    }

    let candidate_refs: Vec<&LaneUnit<RegionedAbsoluteAddr>> = candidate_units.iter().collect();
    let candidate_tasks = plan_parallel_kernel(&candidate_refs, layout, lanes, codegen)?;
    let candidate_waits: usize = candidate_tasks.iter().map(|t| t.waits.len()).sum();
    let candidate_used_lanes: std::collections::BTreeSet<u32> =
        candidate_tasks.iter().map(|t| t.lane).collect();
    if candidate_waits < baseline_waits && candidate_used_lanes.len() > 1 {
        tracing::debug!(
            "[parallel-repcut] waits {} -> {} replicated_insts={}/{}",
            baseline_waits,
            candidate_waits,
            replicated_insts,
            total_insts
        );
        units.clone_from_slice(&candidate_units);
        Ok(candidate_tasks)
    } else {
        Ok(baseline_tasks)
    }
}

struct UnionFind {
    parent: Vec<usize>,
}

impl UnionFind {
    fn new(n: usize) -> Self {
        Self {
            parent: (0..n).collect(),
        }
    }

    fn find(&mut self, mut x: usize) -> usize {
        while self.parent[x] != x {
            let p = self.parent[x];
            self.parent[x] = self.parent[p];
            x = p;
        }
        x
    }

    fn union(&mut self, a: usize, b: usize) {
        let ra = self.find(a);
        let rb = self.find(b);
        if ra != rb {
            self.parent[rb] = ra;
        }
    }
}

/// Partition already-optimized sequential SIR execution units across `lanes`
/// using exact physical footprints, aliasing write ownership groups, optional
/// Online PGO activity weights, critical-path list scheduling, and
/// RepCut-style producer replication.
///
/// Returns `Ok(None)` when dependencies, write ownership, or lane count leave
/// all work in a single lane.
pub fn partition_sir_units(
    units: &[&ExecutionUnit<RegionedAbsoluteAddr>],
    layout: &MemoryLayout<AbsoluteAddr>,
    lanes: u32,
    pgo_weights: Option<&[u64]>,
    codegen: CodegenFootprint,
) -> Result<Option<(Vec<LaneUnit<RegionedAbsoluteAddr>>, Vec<LaneTask>)>, ParallelPlanError> {
    if lanes < 2 || units.len() < 2 {
        return Ok(None);
    }

    let footprints: Vec<Footprint> = units
        .iter()
        .map(|unit| Footprint::of_unit(unit, layout, codegen))
        .collect();
    let predecessors = footprint_dependencies(footprints.iter().cloned());

    // Union units that write overlapping physical state bits or write
    // envelopes into the same ownership group so every state word has a single
    // writer lane, preventing false sharing and WAW ping-pong.
    let mut uf = UnionFind::new(units.len());
    let mut state_intervals: Vec<(i64, i64, usize)> = Vec::new();
    let mut env_intervals: Vec<(i64, i64, usize)> = Vec::new();
    let mut pin_lane0 = vec![false; units.len()];

    for (idx, (unit, fp)) in units.iter().zip(&footprints).enumerate() {
        let has_serial_op = unit.blocks.values().flat_map(|b| &b.instructions).any(|i| {
            i.host_effects() != celox_sir::HostEffects::default()
                || matches!(
                    i,
                    SIRInstruction::Call { .. }
                        | SIRInstruction::ExternCall { .. }
                        | SIRInstruction::RuntimeEvent { .. }
                        | SIRInstruction::CombCaptureEvent { .. }
                        | SIRInstruction::CombCaptureEnableIfChanged { .. }
                )
        });
        if has_serial_op {
            pin_lane0[idx] = true;
        }
        for effect in &fp.writes {
            match *effect {
                MemoryEffect::Exact(MemoryLocation {
                    object: Storage::StateBits,
                    offset,
                    byte_len,
                }) => {
                    let end =
                        offset.saturating_add(i64::try_from(byte_len.max(1)).unwrap_or(i64::MAX));
                    state_intervals.push((offset, end, idx));
                }
                MemoryEffect::Exact(MemoryLocation {
                    object: Storage::WriteEnvelope,
                    offset,
                    byte_len,
                }) => {
                    let end =
                        offset.saturating_add(i64::try_from(byte_len.max(1)).unwrap_or(i64::MAX));
                    env_intervals.push((offset, end, idx));
                }
                MemoryEffect::Exact(_)
                | MemoryEffect::UnknownObject(_)
                | MemoryEffect::UnknownAll => {
                    pin_lane0[idx] = true;
                }
            }
        }
    }

    let union_overlapping = |intervals: &mut Vec<(i64, i64, usize)>, uf: &mut UnionFind| {
        intervals.sort_unstable_by_key(|&(start, end, _)| (start, end));
        let mut active_end = i64::MIN;
        let mut active_unit = 0usize;
        for &(start, end, idx) in intervals.iter() {
            if start < active_end {
                uf.union(active_unit, idx);
                if end > active_end {
                    active_end = end;
                    active_unit = idx;
                }
            } else {
                active_end = end;
                active_unit = idx;
            }
        }
    };
    union_overlapping(&mut state_intervals, &mut uf);
    union_overlapping(&mut env_intervals, &mut uf);

    let mut root_to_group = crate::HashMap::default();
    let mut groups = Vec::with_capacity(units.len());
    let mut group_lanes: Vec<Option<u32>> = Vec::new();
    for (idx, &pinned) in pin_lane0.iter().enumerate() {
        let root = uf.find(idx);
        let group = *root_to_group.entry(root).or_insert_with(|| {
            let id = group_lanes.len();
            group_lanes.push(None);
            id
        });
        if pinned {
            group_lanes[group] = Some(0);
        }
        groups.push(group);
    }

    // Weight each unit by its post-optimization SIR instruction count, scaled
    // by Online PGO activity counts when available so active cones balance
    // across lanes instead of letting idle logic skew placement.
    let max_weight = pgo_weights
        .filter(|w| w.len() == units.len())
        .and_then(|w| w.iter().copied().max())
        .unwrap_or(0);
    let costs: Vec<u64> = units
        .iter()
        .enumerate()
        .map(|(idx, unit)| {
            let base = unit
                .blocks
                .values()
                .map(|b| b.instructions.len() as u64)
                .sum::<u64>()
                .max(1);
            if max_weight > 0
                && let Some(weights) = pgo_weights
            {
                let scale = 1u64.saturating_add(weights[idx].saturating_mul(16) / max_weight);
                base.saturating_mul(scale)
            } else {
                base
            }
        })
        .collect();

    let schedule = list_schedule_lanes(
        LaneAssignmentInput {
            costs: &costs,
            predecessors: &predecessors,
            groups: &groups,
            group_lanes: &group_lanes,
        },
        LaneAssignmentOptions {
            lanes,
            synchronization_cost: SIR_PARTITION_SYNC_COST,
            locality_slack: SIR_PARTITION_LOCALITY_SLACK,
        },
    )
    .map_err(ParallelPlanError::Lanes)?;

    let used_initial: std::collections::BTreeSet<u32> =
        schedule.item_lanes.iter().copied().collect();
    if used_initial.len() <= 1 {
        return Ok(None);
    }

    let mut lane_units: Vec<LaneUnit<RegionedAbsoluteAddr>> = schedule
        .order
        .into_iter()
        .map(|idx| LaneUnit::new(schedule.item_lanes[idx], units[idx].clone()))
        .collect();

    let tasks = apply_repcut_replication(
        &mut lane_units,
        layout,
        lanes,
        codegen,
        DEFAULT_REPCUT_BUDGET_PERCENT,
    )?;
    let used_lanes: std::collections::BTreeSet<u32> = tasks.iter().map(|t| t.lane).collect();
    if used_lanes.len() <= 1 {
        return Ok(None);
    }
    Ok(Some((lane_units, tasks)))
}

#[cfg(test)]
mod tests;
