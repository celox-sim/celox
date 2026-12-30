//! Partitioned combinational settle (`RuntimeSchema::settle_partitions`):
//! the flag layout, and the flag stores of the units outside the settle.
//!
//! A partition of the settle runs only when its flag is set. The settle's
//! own partitions set the flags of the readers of what they change; every
//! other writer of state the settle reads or writes sets them here, at each
//! store or commit that changes the state, and host writes set them through
//! [`celox_state_layout::SettleLayout`].
use crate::ir::{
    ExecutionUnit, LaidOutProgram, RegionedAbsoluteAddr, RegisterId, RegisterType, SIRInstruction,
    SIROffset, STABLE_REGION,
};
use celox_design::{EVENT_COUNTER_WIDTH, SPARSE_WORKING_REGION, WORKING_REGION};
use celox_sir::native_memory::NativeMemoryOp;
use celox_sir::{BinaryOp, BlockId, SIRTerminator, SIRValue};
use celox_state_layout::{SettleLayout, SettleObject};
use std::collections::BTreeMap;

#[cfg(feature = "host-runtime")]
mod branchless;
mod cone;
pub(crate) mod predicates;
mod prune;

#[cfg(feature = "host-runtime")]
pub(crate) use branchless::if_convert_flag_marks;
#[cfg(feature = "host-runtime")]
pub(crate) use cone::clock_cone;
#[cfg(feature = "host-runtime")]
pub(crate) use prune::full_settle;
pub(crate) use prune::prune_stale_marks;

/// The flag layout of `program`'s partitioned settle, if it has one.
pub(crate) fn layout(
    program: &crate::ir::OptimizedSir,
    layout: &crate::backend::MemoryLayout,
) -> Option<SettleLayout> {
    runtime_layout(&program.runtime.runtime_schema, layout)
}

/// The value plane and, for logic objects in four-state mode, its adjacent
/// X/Z plane. Both planes are part of one observable update.
fn object_bytes(layout: &crate::backend::MemoryLayout, address: &crate::ir::AbsoluteAddr) -> usize {
    let logic = layout.four_state && layout.is_4states.get(address).copied().unwrap_or(false);
    layout.plane_size(address) * if logic { 2 } else { 1 }
}

pub(crate) fn runtime_layout(
    schema: &celox_design::RuntimeSchema<crate::ir::AbsoluteAddr>,
    layout: &crate::backend::MemoryLayout,
) -> Option<SettleLayout> {
    let settle = schema.settle_partitions.as_ref()?;
    let read_bits: crate::HashMap<_, _> = settle
        .read_bits
        .iter()
        .map(|(address, readers)| (*address, readers))
        .collect();
    let mut objects: Vec<SettleObject> = Vec::new();
    for (address, partitions) in &settle.marks {
        let Some(&start) = layout.offsets.get(address) else {
            continue;
        };
        let end = start + object_bytes(layout, address);
        objects.push(SettleObject {
            start,
            end,
            partitions: partitions.clone(),
            read_bits: read_bits
                .get(address)
                .map(|readers| (*readers).clone())
                .unwrap_or_default(),
        });
    }
    // Aliases share storage: one entry per home, with every reader. A
    // partition reads the bits it reads of any of them; one that is not
    // listed for one of them reads all of the home.
    objects.sort_unstable_by_key(|object| (object.start, object.end));
    let mut merged: Vec<SettleObject> = Vec::new();
    for object in objects {
        match merged.last_mut() {
            Some(last) if last.start == object.start => {
                last.end = last.end.max(object.end);
                let mut bits: crate::HashMap<u32, Option<Vec<(usize, usize)>>> =
                    crate::HashMap::default();
                for part in [&*last, &object] {
                    for &partition in &part.partitions {
                        let read = part
                            .read_bits
                            .binary_search_by_key(&partition, |(reader, _)| *reader)
                            .ok()
                            .map(|index| part.read_bits[index].1.clone());
                        match (bits.entry(partition).or_insert(Some(Vec::new())), read) {
                            (Some(known), Some(read)) => known.extend(read),
                            (entry, _) => *entry = None,
                        }
                    }
                }
                last.partitions.extend(object.partitions);
                last.partitions.sort_unstable();
                last.partitions.dedup();
                let mut read_bits: Vec<_> = bits
                    .into_iter()
                    .filter_map(|(partition, ranges)| {
                        let mut ranges = ranges?;
                        ranges.sort_unstable();
                        ranges.dedup();
                        Some((partition, ranges))
                    })
                    .collect();
                read_bits.sort_unstable();
                last.read_bits = read_bits;
            }
            _ => merged.push(object),
        }
    }
    let mut settle_layout = SettleLayout::new(
        layout.offsets[&settle.flags],
        settle.partitions as usize,
        merged,
    );
    settle_layout.wait_flags = settle.waits as usize;
    settle_layout.profile = settle.profile;
    Some(settle_layout)
}

/// Run a settle through `run` and cross-check it ([`SettleLayout::check`]):
/// run it again from the same state with every partition flagged, and panic
/// at the first stable byte the two runs leave differently. The state
/// continues from the first run, including its trace notifications.
// The backends that cross-check: native and Cranelift.
#[cfg(any(
    feature = "cranelift",
    all(
        feature = "host-runtime",
        any(
            target_arch = "x86_64",
            feature = "arm64-codegen",
            target_arch = "aarch64"
        )
    )
))]
#[cold]
pub(crate) fn run_checked<B, E>(
    backend: &mut B,
    layout: &crate::backend::MemoryLayout,
    memory: impl Fn(&mut B) -> &mut [u8],
    mut run: impl FnMut(&mut B) -> Result<(), E>,
) -> Result<(), E> {
    let settle = layout.settle.as_ref().expect("checked settle");
    let flags = settle.flags();
    let before = memory(backend).to_vec();
    run(backend)?;
    let partial = memory(backend).to_vec();
    let state = memory(backend);
    state.copy_from_slice(&before);
    state[flags.start..flags.start + settle.partitions].fill(1);
    run(backend)?;
    let full = memory(backend);
    if let Some(offset) = layout
        .stable_data_range()
        .find(|offset| full[*offset] != partial[*offset] && !flags.contains(offset))
    {
        let object = settle
            .objects
            .iter()
            .find(|object| (object.start..object.end).contains(&offset));
        let dirty: Vec<usize> = (0..settle.partitions)
            .filter(|&partition| before[flags.start + partition] != 0)
            .collect();
        panic!(
            "partitioned settle: state byte {offset} is {} after the partitions that ran, {} \
             after all ({}; flagged at entry: {dirty:?} of {})",
            partial[offset],
            full[offset],
            object.map_or_else(
                || "not read or written by the settle".to_string(),
                |object| format!(
                    "object {}..{} of partitions {:?}",
                    object.start, object.end, object.partitions
                )
            ),
            settle.partitions
        );
    }
    full.copy_from_slice(&partial);
    Ok(())
}

/// Homes whose kernel writes can use the event/time settle cone. A data
/// input qualifies when all its readers already belong to that cone.
/// Including every individually cheap data input can make their union
/// expensive on every clock edge, even when only the clock changed.
pub(crate) fn cone_source_homes(program: &LaidOutProgram) -> crate::HashSet<usize> {
    let layout = program.layout();
    let schema = &program.runtime.runtime_schema;
    let home = |address: &crate::AbsoluteAddr| layout.offsets.get(address).copied();
    let mut homes: crate::HashSet<usize> = crate::edge_plans::event_addresses(program)
        .iter()
        .chain(
            schema
                .scheduler
                .iter()
                .flat_map(|scheduler| &scheduler.events),
        )
        .chain(&schema.time_slots)
        .filter_map(home)
        .collect();
    let (Some(settle), Some(partitioning)) = (layout.settle.as_ref(), &schema.settle_partitions)
    else {
        return homes;
    };
    let flags = RegionedAbsoluteAddr::from_absolute_addr(STABLE_REGION, partitioning.flags);
    let Some(marks) = cone::publish_marks(
        &program.sir.updates.observe,
        &flags,
        settle.partitions,
        &layout.offsets,
    ) else {
        return homes;
    };
    let seeds = settle
        .objects
        .iter()
        .filter(|object| homes.contains(&object.start))
        .flat_map(|object| object.partitions.iter().map(|&p| p as usize));
    let event_cone = cone::closure(&marks, seeds);
    for object in &settle.objects {
        // The trailing bytes wake waiting processes. They are marked on
        // either path and do not add any combinational work to the cone.
        if object
            .partitions
            .iter()
            .all(|&p| event_cone.get(p as usize).copied().unwrap_or(true))
        {
            homes.insert(object.start);
        }
    }
    homes
}

/// Add the flag stores to every unit outside the settle.
pub(crate) fn instrument(program: &mut LaidOutProgram) {
    instrument_processes_from(program, 0, false);
    instrument_ff_units(program, false);
}

/// Add the flag stores to the processes from index `first` on, and to the
/// other units outside the settle when `all`.
pub(crate) fn instrument_processes_from(program: &mut LaidOutProgram, first: usize, all: bool) {
    instrument_units(program, first, all, false);
}

/// Add the flag stores to the FF units. With `wide_commits`, the units
/// commit runs of registers that are contiguous in both the working and the
/// stable region word by word, comparing a whole word before marking the
/// readers of the registers it holds (see [`Marker::wide_run`]); the words
/// are raw state accesses ([`NativeMemoryOp`]) that only a native backend
/// compiles, and that every analysis takes for an access of any state, so a
/// builder instruments the FF units after its dead-store elimination.
pub(crate) fn instrument_ff_units(program: &mut LaidOutProgram, wide_commits: bool) {
    let predicates = if wide_commits && program.layout().settle.is_some() {
        predicates::homes(program)
    } else {
        Default::default()
    };
    let (sir, layout, runtime) = program.split_mut();
    let Some(mut marker) = Marker::new(layout, runtime) else {
        return;
    };
    marker.predicates = predicates;
    marker.wide = wide_commits;
    if marker.wide {
        marker.collect_homes();
        // The frontend splits the commits of a trigger over many small
        // units: joined, they form the runs the words commit.
        for units in sir
            .updates
            .groups_mut(celox_sir::UpdateEntry::Publish)
            .map(|(_, units)| units)
        {
            merge_straight_units(units);
            merge_guarded_publications(units);
            for block in units.iter_mut().flat_map(|unit| unit.blocks.values_mut()) {
                order_publications(layout, &mut block.instructions);
            }
        }
    }
    let mut stats = WideStats::default();
    for unit in sir
        .updates
        .events
        .values_mut()
        .flat_map(|event| event.units_mut())
    {
        stats.add(&marker.instrument(unit));
    }
    if marker.wide {
        tracing::debug!(
            "[wide-commits] registers {} in {} words, {} group tests; {} registers commit alone",
            stats.registers,
            stats.words,
            stats.tests,
            stats.single
        );
    }
}

fn instrument_units(program: &mut LaidOutProgram, first: usize, all: bool, wide_commits: bool) {
    // The scheduler schema lists its events only once the scheduler is
    // attached, after the kernels are instrumented: take the cone sources
    // from the design, as the scheduler's plan does.
    let cone_homes = match &program.cone_homes {
        Some(homes) => homes.clone(),
        None => {
            let homes = cone_source_homes(program);
            program.cone_homes = Some(homes.clone());
            homes
        }
    };
    let (sir, layout, runtime) = program.split_mut();
    let Some(mut marker) = Marker::new(layout, runtime) else {
        return;
    };
    marker.clock_homes.extend(cone_homes);
    debug_assert!(
        !wide_commits,
        "wide commits are the FF units' (instrument_ff_units)"
    );
    if all {
        for unit in sir
            .updates
            .events
            .values_mut()
            .flat_map(|event| event.units_mut())
        {
            marker.instrument(unit);
        }
    }
    let scheduler = runtime
        .runtime_schema
        .scheduler
        .as_ref()
        .and_then(|scheduler| scheduler.unit);
    for (index, unit) in sir.processes.iter_mut().enumerate().skip(first) {
        // Its inlined units already own their flags. The generator marks only
        // its new glue stores, so marking the whole unit would duplicate them.
        if scheduler != Some(index) {
            marker.instrument(unit);
        }
    }
}

/// The instructions of `unit` in order when it is a chain of blocks
/// without parameters joined by jumps that ends in a return (blocks the
/// chain does not reach are dead), `None` when it branches.
fn straight_instructions(
    unit: &ExecutionUnit<RegionedAbsoluteAddr>,
) -> Option<Vec<SIRInstruction<RegionedAbsoluteAddr>>> {
    let mut instructions = Vec::new();
    let mut block = unit.entry_block_id;
    for _ in 0..unit.blocks.len() {
        let current = unit.blocks.get(&block)?;
        if !current.params.is_empty() {
            return None;
        }
        instructions.extend(current.instructions.iter().cloned());
        match &current.terminator {
            SIRTerminator::Return => return Some(instructions),
            SIRTerminator::Jump(next, args) if args.is_empty() => block = *next,
            _ => return None,
        }
    }
    None
}

/// Join the consecutive straight units of `units` (see
/// [`straight_instructions`]) into one unit each, in order: the units run
/// one after the other wherever they run, and the commits of a trigger,
/// which the frontend splits over many small units, then form the runs
/// the words commit.
fn merge_straight_units(units: &mut Vec<ExecutionUnit<RegionedAbsoluteAddr>>) {
    let straight: Vec<Option<Vec<SIRInstruction<RegionedAbsoluteAddr>>>> =
        units.iter().map(straight_instructions).collect();
    // A single publication can already contain one block per register.
    // Flatten that chain too, so the word planner sees adjacent commits.
    if straight.iter().flatten().take(2).count() < 2
        && !units
            .iter()
            .zip(&straight)
            .any(|(unit, body)| unit.blocks.len() > 1 && body.is_some())
    {
        return;
    }
    let mut merged: Vec<ExecutionUnit<RegionedAbsoluteAddr>> = Vec::new();
    let mut open: Option<ExecutionUnit<RegionedAbsoluteAddr>> = None;
    for (unit, instructions) in units.drain(..).zip(straight) {
        let Some(instructions) = instructions else {
            merged.extend(open.take());
            merged.push(unit);
            continue;
        };
        let joined = open.get_or_insert_with(|| {
            let entry = BlockId(0);
            let mut joined = ExecutionUnit {
                entry_block_id: entry,
                blocks: crate::HashMap::default(),
                register_map: crate::HashMap::default(),
            };
            insert_block(&mut joined, entry, Vec::new(), SIRTerminator::Return);
            joined
        });
        let base = joined
            .register_map
            .keys()
            .map(|register| register.0 + 1)
            .max()
            .unwrap_or(0);
        for (register, ty) in unit.register_map {
            joined
                .register_map
                .insert(RegisterId(register.0 + base), ty);
        }
        let block = joined
            .blocks
            .get_mut(&joined.entry_block_id)
            .expect("the joined unit has its entry block");
        for mut instruction in instructions {
            instruction.for_each_use_mut(|register| register.0 += base);
            if let Some(defined) = instruction.defined_register_mut() {
                defined.0 += base;
            }
            block.instructions.push(instruction);
        }
    }
    merged.extend(open);
    *units = merged;
}

/// Keep a clock's publication in the same native call when some of its
/// register banks have sampled enables. Inlining each small guarded unit
/// separately duplicates their bodies at every scheduler dispatch site.
fn merge_guarded_publications(units: &mut Vec<ExecutionUnit<RegionedAbsoluteAddr>>) {
    let publication = |unit: &ExecutionUnit<RegionedAbsoluteAddr>| {
        unit.blocks.values().all(|b| {
            matches!(
                b.terminator,
                SIRTerminator::Branch { .. } | SIRTerminator::Jump(..) | SIRTerminator::Return
            ) && b.instructions.iter().all(|i| match i {
                SIRInstruction::Commit(..)
                | SIRInstruction::Imm(..)
                | SIRInstruction::Unary(..) => true,
                SIRInstruction::Load(_, addr, SIROffset::Static(0), 1) => {
                    addr.region == WORKING_REGION
                }
                SIRInstruction::Store(addr, SIROffset::Static(0), 1, _, triggers, observers) => {
                    addr.region == WORKING_REGION && triggers.is_empty() && observers.is_empty()
                }
                _ => false,
            })
        })
    };
    if !units
        .iter()
        .any(|unit| unit.blocks.len() > 1 && publication(unit))
    {
        return;
    }
    let mut merged = Vec::new();
    for group in units.chunk_by(|a, b| publication(a) && publication(b)) {
        if group.len() > 1 {
            merged.push(celox_sir::merge_sir_eu_refs(&group.iter().collect::<Vec<_>>()).0);
        } else {
            merged.push(group[0].clone());
        }
    }
    *units = merged;
}

#[cfg(feature = "host-runtime")]
/// Whether `instruction` is a raw state word of a wide commit
/// ([`Marker::emit_wide_run`]): the only raw state access a unit outside
/// the compiled scheduler makes, shadowed by typed commits of the registers
/// it touches.
pub(crate) fn is_wide_commit_access(instruction: &SIRInstruction<RegionedAbsoluteAddr>) -> bool {
    matches!(
        instruction,
        SIRInstruction::ExternCall { func, .. }
            if NativeMemoryOp::decode(*func).is_some_and(NativeMemoryOp::accesses_state)
    )
}

/// `unit` without the typed shadows of its wide commits: the commits that
/// directly follow a raw state write in its block
/// ([`Marker::emit_wide_run`], which lets no other commit follow them
/// there). The words already copied those registers, so a unit that runs as
/// compiled code only needs the shadows for the analyses that plan it.
#[cfg(feature = "host-runtime")]
pub(crate) fn without_shadow_commits(
    unit: &ExecutionUnit<RegionedAbsoluteAddr>,
) -> std::borrow::Cow<'_, ExecutionUnit<RegionedAbsoluteAddr>> {
    let is_write = |instruction: &SIRInstruction<RegionedAbsoluteAddr>| {
        matches!(
            instruction,
            SIRInstruction::ExternCall { func, .. }
                if NativeMemoryOp::decode(*func).and_then(NativeMemoryOp::state_store_bytes).is_some()
        )
    };
    let shadows = |instructions: &[SIRInstruction<RegionedAbsoluteAddr>]| {
        instructions
            .windows(2)
            .any(|pair| is_write(&pair[0]) && matches!(pair[1], SIRInstruction::Commit(..)))
    };
    if !unit
        .blocks
        .values()
        .any(|block| shadows(&block.instructions))
    {
        return std::borrow::Cow::Borrowed(unit);
    }
    let mut stripped = unit.clone();
    for block in stripped.blocks.values_mut() {
        let mut after_write = false;
        block.instructions.retain(|instruction| {
            let shadow = after_write && matches!(instruction, SIRInstruction::Commit(..));
            after_write = shadow || is_write(instruction);
            !shadow
        });
    }
    std::borrow::Cow::Owned(stripped)
}

/// A whole, triggerless scalar copy between the working and stable regions.
/// The word transfer includes the mask plane of a four-state register.
pub(crate) struct CommitRange {
    pub(crate) destination: RegionedAbsoluteAddr,
    pub(crate) stable: usize,
    pub(crate) working: usize,
    pub(crate) width: usize,
}

/// A whole sparse commit drains one array's dirty elements. Its stable
/// storage may use strides, so use the layout's physical extent.
pub(crate) fn sparse_destination(
    layout: &crate::backend::MemoryLayout,
    instruction: &SIRInstruction<RegionedAbsoluteAddr>,
) -> Option<std::ops::Range<usize>> {
    let SIRInstruction::Commit(src, dst, SIROffset::Static(0), width, triggers) = instruction
    else {
        return None;
    };
    let addr = dst.absolute_addr();
    if src.region != celox_design::SPARSE_WORKING_REGION
        || dst.region != STABLE_REGION
        || src.absolute_addr() != addr
        || !triggers.is_empty()
        || !layout.sparse_offsets.contains_key(&addr)
        || layout.widths.get(&addr) != Some(width)
    {
        return None;
    }
    let start = layout.offsets[&addr];
    Some(start..start + object_bytes(layout, &addr))
}

impl CommitRange {
    pub(crate) fn of(
        layout: &crate::backend::MemoryLayout,
        instruction: &SIRInstruction<RegionedAbsoluteAddr>,
    ) -> Option<Self> {
        let SIRInstruction::Commit(source, destination, SIROffset::Static(0), width, triggers) =
            instruction
        else {
            return None;
        };
        let address = destination.absolute_addr();
        if !triggers.is_empty()
            || source.region != WORKING_REGION
            || destination.region != STABLE_REGION
            || source.absolute_addr() != address
            || *width == 0
            || layout.widths.get(&address) != Some(width)
            || layout.unpacked_arrays.contains_key(&address)
            || layout.sparse_offsets.contains_key(&address)
        {
            return None;
        }
        Some(Self {
            destination: *destination,
            stable: *layout.offsets.get(&address)?,
            working: layout.working_base_offset + layout.working_offsets.get(&address)?,
            width: *width,
        })
    }

    // The packed host scheduler handles two-state scalar images only.
    #[cfg(feature = "host-runtime")]
    pub(crate) fn bytes(&self) -> usize {
        celox_state_layout::get_byte_size(self.width)
    }
}

/// An uninterrupted sequence of full, triggerless copies reads the working
/// region and writes the stable region. Reorder only disjoint destinations.
/// Leave sparse arrays together after the dense registers so an array
/// publication cannot break an otherwise contiguous word.
fn order_publications(
    layout: &crate::backend::MemoryLayout,
    instructions: &mut [SIRInstruction<RegionedAbsoluteAddr>],
) {
    let extent = |inst: &SIRInstruction<RegionedAbsoluteAddr>| {
        if let Some(copy) = CommitRange::of(layout, inst) {
            Some((
                false,
                copy.stable..copy.stable + object_bytes(layout, &copy.destination.absolute_addr()),
            ))
        } else {
            sparse_destination(layout, inst).map(|range| (true, range))
        }
    };
    for run in instructions.chunk_by_mut(|a, b| extent(a).is_some() && extent(b).is_some()) {
        if run.len() < 2 {
            continue;
        }
        let mut destinations: Vec<_> = run
            .iter()
            .filter_map(extent)
            .map(|(_, range)| range)
            .collect();
        destinations.sort_unstable_by_key(|r| r.start);
        if destinations.windows(2).all(|p| p[0].end <= p[1].start) {
            run.sort_by_cached_key(|inst| {
                extent(inst).map(|(sparse, range)| (sparse, range.start))
            });
        }
    }
}

/// Marks only stores introduced by the compiled scheduler itself. Inlined
/// kernel/FF units were already instrumented; the settle manages its own
/// flags. Made once for a scheduler and its callees.
#[cfg(feature = "host-runtime")]
pub(crate) struct GlueMarker<'a>(Marker<'a>);

#[cfg(feature = "host-runtime")]
impl<'a> GlueMarker<'a> {
    pub(crate) fn new(program: &'a LaidOutProgram) -> Option<Self> {
        let mut marker = Marker::new(program.layout(), program.runtime())?;
        if let Some(homes) = &program.cone_homes {
            marker.clock_homes.extend(homes);
        }
        Some(Self(marker))
    }

    /// Mark after the generated stores of `blocks` of `unit`.
    pub(crate) fn instrument(
        &self,
        unit: &mut ExecutionUnit<RegionedAbsoluteAddr>,
        blocks: &crate::HashSet<celox_sir::BlockId>,
    ) {
        self.0
            .instrument_blocks(unit, |block| blocks.contains(&block));
    }
}

/// Apply the same process instrumentation after a deferred native kernel is
/// expanded. Its reserved process entry contained no stores to instrument.
#[cfg(feature = "host-runtime")]
pub(crate) fn instrument_unit(
    program: &LaidOutProgram,
    unit: &mut ExecutionUnit<RegionedAbsoluteAddr>,
) {
    if let Some(mut marker) = Marker::new(program.layout(), program.runtime()) {
        // Use the same cone membership as the original process pass. A
        // deferred entry was empty when the rest of the kernels were marked.
        if let Some(homes) = &program.cone_homes {
            marker.clock_homes.extend(homes);
        } else {
            marker.clock_homes.extend(cone_source_homes(program));
        }
        marker.instrument(unit);
    }
}

struct Marker<'a> {
    settle: &'a SettleLayout,
    layout: &'a crate::backend::MemoryLayout,
    flags: RegionedAbsoluteAddr,
    /// Reuse each state-change predicate for the timed scheduler's settle
    /// guard, instead of comparing the instrumented writer a second time.
    scheduler_dirty: Option<RegionedAbsoluteAddr>,
    /// The homes of the cone sources ([`cone_source_homes`]): a write of
    /// one marks the scheduler's settle dirty with 2, "only cone sources
    /// changed", which runs the clock cone instead of the whole settle.
    clock_homes: crate::HashSet<usize>,
    /// Equality predicate shared by all settle readers of a stable home.
    predicates: crate::HashMap<usize, predicates::Predicate>,
    /// Commit contiguous registers word by word ([`Self::wide_run`]).
    wide: bool,
    /// The bytes of every object in the stable and the working region,
    /// `(start, end)` sorted by start, for [`Self::owned`].
    homes: Vec<(usize, usize)>,
}

/// A full-width counter update whose old value and sum are local to the update.
struct CounterIncrement {
    address: RegionedAbsoluteAddr,
    old: RegisterId,
    sum: RegisterId,
    occurred: RegisterId,
    readers: Vec<u32>,
}

/// One register of a run of contiguous whole-object commits.
struct WideObject {
    /// Its commit, kept after the wide commit as the typed shadow of the raw
    /// words ([`without_shadow_commits`]).
    commit: SIRInstruction<RegionedAbsoluteAddr>,
    /// Byte offset of its stable home in the state image.
    stable: usize,
    /// Byte offset of its working home in the state image.
    working: usize,
    bytes: usize,
    /// The partitions reading it.
    readers: Vec<u32>,
}

/// How a write marks the scheduler's dirty byte
/// ([`Marker::mark_unconditionally`]).
#[derive(Clone, Copy)]
enum DirtyMark {
    /// Store 1.
    Data,
    /// OR 2 into the byte, through the registers `old` and `ored`.
    Cone {
        two: RegisterId,
        old: RegisterId,
        ored: RegisterId,
    },
}

/// The open segment of a block being instrumented: the block is split at
/// every compared store.
struct Segment {
    /// The block the next instructions go to.
    current: BlockId,
    /// The byte 1 of the segment chain's marks, once defined.
    one: Option<RegisterId>,
    /// The byte 2 of the chain's clock-only dirty marks, once defined.
    two: Option<RegisterId>,
    instructions: Vec<SIRInstruction<RegionedAbsoluteAddr>>,
}

impl Segment {
    fn one(
        &mut self,
        unit: &mut ExecutionUnit<RegionedAbsoluteAddr>,
        alloc: &mut Allocator,
    ) -> RegisterId {
        *self.one.get_or_insert_with(|| {
            let register = alloc.register(unit, byte_type());
            self.instructions
                .push(SIRInstruction::Imm(register, SIRValue::new(1u64)));
            register
        })
    }

    fn two(
        &mut self,
        unit: &mut ExecutionUnit<RegionedAbsoluteAddr>,
        alloc: &mut Allocator,
    ) -> RegisterId {
        *self.two.get_or_insert_with(|| {
            let register = alloc.register(unit, byte_type());
            self.instructions
                .push(SIRInstruction::Imm(register, SIRValue::new(2u64)));
            register
        })
    }

    /// End the segment with a branch on `cond` to `taken`, and open the
    /// block the other arm continues in, which is returned.
    fn split(
        &mut self,
        unit: &mut ExecutionUnit<RegionedAbsoluteAddr>,
        alloc: &mut Allocator,
        cond: RegisterId,
        taken: BlockId,
    ) -> BlockId {
        let rest = alloc.block();
        let block = unit.blocks.get_mut(&self.current).expect("split block");
        block.instructions = std::mem::take(&mut self.instructions);
        block.terminator = SIRTerminator::Branch {
            cond,
            true_block: (taken, Vec::new()),
            false_block: (rest, Vec::new()),
        };
        insert_block(unit, rest, Vec::new(), SIRTerminator::Return);
        self.current = rest;
        rest
    }

    /// End the segment with a jump to the block the unit continues in.
    fn end_block(&mut self, unit: &mut ExecutionUnit<RegionedAbsoluteAddr>, alloc: &mut Allocator) {
        let rest = alloc.block();
        let block = unit.blocks.get_mut(&self.current).expect("ended block");
        block.instructions = std::mem::take(&mut self.instructions);
        block.terminator = SIRTerminator::Jump(rest, Vec::new());
        insert_block(unit, rest, Vec::new(), SIRTerminator::Return);
        self.current = rest;
    }
}

/// What the wide commits of the instrumented units cover.
#[derive(Default)]
struct WideStats {
    /// Registers committed by words.
    registers: usize,
    words: usize,
    /// Reader-group tests in the mark blocks of the words.
    tests: usize,
    /// Registers committed one by one.
    single: usize,
}

impl WideStats {
    fn add(&mut self, other: &Self) {
        self.registers += other.registers;
        self.words += other.words;
        self.tests += other.tests;
        self.single += other.single;
    }
}

/// Allocates the registers and blocks an instrumented unit grows by.
struct Allocator {
    next_register: usize,
    next_block: usize,
}

impl Allocator {
    fn new(unit: &ExecutionUnit<RegionedAbsoluteAddr>) -> Self {
        Self {
            next_register: unit
                .register_map
                .keys()
                .map(|register| register.0 + 1)
                .max()
                .unwrap_or(0),
            next_block: unit
                .blocks
                .keys()
                .map(|block| block.0 + 1)
                .max()
                .unwrap_or(0),
        }
    }

    fn register(
        &mut self,
        unit: &mut ExecutionUnit<RegionedAbsoluteAddr>,
        ty: RegisterType,
    ) -> RegisterId {
        let register = RegisterId(self.next_register);
        self.next_register += 1;
        unit.register_map.insert(register, ty);
        register
    }

    fn block(&mut self) -> BlockId {
        let block = BlockId(self.next_block);
        self.next_block += 1;
        block
    }
}

fn byte_type() -> RegisterType {
    RegisterType::Bit {
        width: 8,
        signed: false,
    }
}

fn word_type() -> RegisterType {
    RegisterType::Bit {
        width: 64,
        signed: false,
    }
}

fn bit_type() -> RegisterType {
    RegisterType::Bit {
        width: 1,
        signed: false,
    }
}

/// Whether an access covers more than one element of an element-strided
/// array whose elements are padded: a load of it would not gather the
/// elements on every backend, so the store cannot be compared.
pub(crate) fn spans_padded_elements(
    layout: &crate::backend::MemoryLayout,
    address: &RegionedAbsoluteAddr,
    offset: &SIROffset,
    width: usize,
) -> bool {
    let Some(array) = layout.unpacked_arrays.get(&address.absolute_addr()) else {
        return false;
    };
    if array.element_stride * 8 == array.element_width {
        return false;
    }
    match offset.constant_bit_offset() {
        Some(start) => {
            start / array.element_width != (start + width.max(1) - 1) / array.element_width
        }
        None => width > array.element_width,
    }
}

/// Test a native sparse memory's write enable before its commit drains the summary.
pub(crate) fn sparse_written(
    out: &mut Vec<SIRInstruction<RegionedAbsoluteAddr>>,
    sparse: &celox_state_layout::SparseWorkingLayout,
    mut register: impl FnMut(usize) -> RegisterId,
) -> RegisterId {
    let mut written = None;
    for word in 0..sparse.summary_word_count {
        let at = register(64);
        out.push(SIRInstruction::Imm(
            at,
            SIRValue::new((sparse.summary_words_offset + word * 8) as u64),
        ));
        let value = register(64);
        out.push(SIRInstruction::ExternCall {
            dst: Some(value),
            func: NativeMemoryOp::ReadState.function(),
            args: vec![at],
        });
        written = Some(match written {
            None => value,
            Some(before) => {
                let both = register(64);
                out.push(SIRInstruction::Binary(both, before, BinaryOp::Or, value));
                both
            }
        });
    }
    let written = written.expect("a summary word");
    let zero = register(64);
    out.push(SIRInstruction::Imm(zero, SIRValue::new(0u64)));
    let any = register(1);
    out.push(SIRInstruction::Binary(any, written, BinaryOp::Ne, zero));
    any
}

/// The mask of `bytes` bytes from byte `first` of a word.
fn byte_mask(first: usize, bytes: usize) -> u64 {
    let mask = if bytes >= 8 {
        u64::MAX
    } else {
        (1u64 << (bytes * 8)) - 1
    };
    mask << (first * 8)
}

/// A reader needs one notification if any of its bytes in the committed
/// word changed. The outer word test already covers readers of every
/// watched byte. Share tests for identical masks when doing so eliminates
/// a conditional branch and duplicate flag stores.
fn shared_reader_masks(
    groups: &BTreeMap<&[u32], u64>,
    watched: u64,
) -> Option<BTreeMap<u64, Vec<u32>>> {
    if groups.len() < 2 {
        return None;
    }
    let mut masks = BTreeMap::<u32, u64>::new();
    for (&readers, &mask) in groups {
        for &reader in readers {
            *masks.entry(reader).or_default() |= mask;
        }
    }
    if masks.len() == groups.keys().map(|r| r.len()).sum::<usize>() {
        return None;
    }
    let mut by_mask = BTreeMap::<_, Vec<_>>::new();
    for (reader, mask) in masks {
        by_mask.entry(mask).or_default().push(reader);
    }
    let tests = by_mask.len() - usize::from(by_mask.contains_key(&watched));
    (tests < groups.len()).then_some(by_mask)
}

/// Insert a block ending in `terminator` into `unit`.
fn insert_block(
    unit: &mut ExecutionUnit<RegionedAbsoluteAddr>,
    id: BlockId,
    instructions: Vec<SIRInstruction<RegionedAbsoluteAddr>>,
    terminator: SIRTerminator,
) {
    unit.blocks.insert(
        id,
        celox_sir::BasicBlock {
            id,
            params: Vec::new(),
            instructions,
            terminator,
        },
    );
}

impl<'a> Marker<'a> {
    fn new(
        layout: &'a crate::backend::MemoryLayout,
        runtime: &'a crate::ir::RuntimeProgram,
    ) -> Option<Self> {
        let settle = layout.settle.as_ref()?;
        let schema = runtime.runtime_schema.settle_partitions.as_ref()?;
        Some(Self {
            settle,
            layout,
            flags: RegionedAbsoluteAddr::from_absolute_addr(STABLE_REGION, schema.flags),
            scheduler_dirty: runtime.runtime_schema.scheduler.as_ref().map(|scheduler| {
                RegionedAbsoluteAddr::from_absolute_addr(STABLE_REGION, scheduler.slots.dirty)
            }),
            predicates: Default::default(),
            clock_homes: runtime
                .runtime_schema
                .scheduler
                .iter()
                .flat_map(|scheduler| scheduler.events.iter())
                .chain(runtime.runtime_schema.time_slots.iter())
                .filter_map(|address| layout.offsets.get(address).copied())
                .collect(),
            wide: false,
            homes: Vec::new(),
        })
    }

    /// Fill [`Self::homes`], which only the wide commits need.
    fn collect_homes(&mut self) {
        let mut homes: Vec<(usize, usize)> = self
            .layout
            .offsets
            .iter()
            .map(|(address, &start)| (start, start + object_bytes(self.layout, address)))
            .chain(self.layout.working_offsets.iter().map(|(address, &start)| {
                let start = self.layout.working_base_offset + start;
                (start, start + object_bytes(self.layout, address))
            }))
            .filter(|(start, end)| start < end)
            .collect();
        homes.sort_unstable();
        homes.dedup();
        // Overlapping homes (aliases) must not hide each other from the
        // binary search: merge them. Touching homes stay apart.
        let mut merged: Vec<(usize, usize)> = Vec::with_capacity(homes.len());
        for (start, end) in homes {
            match merged.last_mut() {
                Some(last) if start < last.1 => last.1 = last.1.max(end),
                _ => merged.push((start, end)),
            }
        }
        self.homes = merged;
    }

    /// The partitions reading the stable state `address` names.
    fn readers(&self, address: &RegionedAbsoluteAddr) -> Vec<u32> {
        self.object(address)
            .map(|object| object.partitions.clone())
            .unwrap_or_default()
    }

    /// The settle object at the home of `address`, if the settle reads it.
    fn object(&self, address: &RegionedAbsoluteAddr) -> Option<&'a SettleObject> {
        if address.region != STABLE_REGION {
            return None;
        }
        let &start = self.layout.offsets.get(&address.absolute_addr())?;
        let index = self
            .settle
            .objects
            .partition_point(|object| object.start < start);
        self.settle
            .objects
            .get(index)
            .filter(|object| object.start == start)
    }

    /// The partitions to mark for a write of `width` bits at `offset` of
    /// `address`: of a static range, those reading or writing one of those
    /// bits ([`SettleObject::read_bits`]); otherwise every partition of the
    /// object. The offsets of an unpacked array's elements need not be its
    /// value bits.
    fn readers_of(
        &self,
        address: &RegionedAbsoluteAddr,
        offset: &SIROffset,
        width: usize,
    ) -> Vec<u32> {
        let Some(object) = self.object(address) else {
            return Vec::new();
        };
        match offset {
            SIROffset::Static(lsb)
                if width > 0
                    && !self
                        .layout
                        .unpacked_arrays
                        .contains_key(&address.absolute_addr()) =>
            {
                object.readers_of(*lsb, lsb + width - 1)
            }
            _ => object.partitions.clone(),
        }
    }

    /// Mark `readers` with the byte `one`, and the scheduler's settle as
    /// dirty, whatever the write before changed: with 1, or, for a write of
    /// a cone source, with 2 ORed into the byte, so that a pass writing
    /// anything else as well settles the whole design.
    fn mark_unconditionally(
        &self,
        instructions: &mut Vec<SIRInstruction<RegionedAbsoluteAddr>>,
        one: RegisterId,
        dirty_value: DirtyMark,
        readers: Vec<u32>,
    ) {
        if let Some(dirty) = self.scheduler_dirty {
            let value = match dirty_value {
                DirtyMark::Data => one,
                DirtyMark::Cone { two, old, ored } => {
                    instructions.push(SIRInstruction::Load(old, dirty, SIROffset::Static(0), 8));
                    instructions.push(SIRInstruction::Binary(ored, old, BinaryOp::Or, two));
                    ored
                }
            };
            instructions.push(SIRInstruction::Store(
                dirty,
                SIROffset::Static(0),
                8,
                value,
                Vec::new(),
                Vec::new(),
            ));
        }
        self.mark_flags(instructions, one, &readers);
    }

    /// The dirty mark of a write of `address`: of a cone source, with fresh
    /// registers for the OR ([`Self::mark_unconditionally`]).
    fn dirty_mark(
        &self,
        unit: &mut ExecutionUnit<RegionedAbsoluteAddr>,
        alloc: &mut Allocator,
        segment: &mut Segment,
        address: &RegionedAbsoluteAddr,
    ) -> DirtyMark {
        if self.is_clock_home(address) {
            DirtyMark::Cone {
                two: segment.two(unit, alloc),
                old: alloc.register(unit, byte_type()),
                ored: alloc.register(unit, byte_type()),
            }
        } else {
            DirtyMark::Data
        }
    }

    fn instrument(&self, unit: &mut ExecutionUnit<RegionedAbsoluteAddr>) -> WideStats {
        self.instrument_blocks(unit, |_| true)
    }

    fn instrument_blocks(
        &self,
        unit: &mut ExecutionUnit<RegionedAbsoluteAddr>,
        include: impl Fn(celox_sir::BlockId) -> bool,
    ) -> WideStats {
        let mut stats = WideStats::default();
        let mut alloc = Allocator::new(unit);
        let block_ids: Vec<_> = unit
            .blocks
            .keys()
            .copied()
            .filter(|block| include(*block))
            .collect();
        let mut increments = self.counter_increments(unit, &block_ids);
        for block_id in block_ids {
            let block = unit.blocks.get_mut(&block_id).expect("listed block");
            let old_instructions = std::mem::take(&mut block.instructions);
            let terminator = std::mem::replace(&mut block.terminator, SIRTerminator::Return);
            // The block is split after each compared store that marks: the
            // marks run only when the store changed the state.
            let mut segment = Segment {
                current: block_id,
                one: None,
                two: None,
                instructions: Vec::with_capacity(old_instructions.len()),
            };
            let mut index = 0;
            while index < old_instructions.len() {
                if let Some(inc) = increments.remove(&(block_id, index)) {
                    let one = segment.one(unit, &mut alloc);
                    let dirty = self.dirty_mark(unit, &mut alloc, &mut segment, &inc.address);
                    let mark = alloc.block();
                    let rest = segment.split(unit, &mut alloc, inc.occurred, mark);
                    let mut update = vec![
                        old_instructions[index].clone(),
                        SIRInstruction::Binary(inc.sum, inc.old, BinaryOp::Add, one),
                        old_instructions[index + 2].clone(),
                    ];
                    self.mark_unconditionally(&mut update, one, dirty, inc.readers);
                    insert_block(unit, mark, update, SIRTerminator::Jump(rest, Vec::new()));
                    index += 3;
                    continue;
                }
                if self.wide {
                    let run = self.wide_run(&old_instructions[index..]);
                    if run.len() >= 2 {
                        index += run.len();
                        for segment_objects in self.segments(run) {
                            if segment_objects.len() >= 2 {
                                stats.registers += segment_objects.len();
                                let (words, tests) = self.emit_wide_run(
                                    unit,
                                    &mut alloc,
                                    &mut segment,
                                    &segment_objects,
                                );
                                stats.words += words;
                                stats.tests += tests;
                            } else {
                                for object in segment_objects {
                                    stats.single += 1;
                                    self.emit_instruction(
                                        unit,
                                        &mut alloc,
                                        &mut segment,
                                        object.commit,
                                    );
                                }
                            }
                        }
                        continue;
                    }
                }
                if self.wide && matches!(old_instructions[index], SIRInstruction::Commit(..)) {
                    stats.single += 1;
                }
                self.emit_instruction(
                    unit,
                    &mut alloc,
                    &mut segment,
                    old_instructions[index].clone(),
                );
                index += 1;
            }
            let block = unit.blocks.get_mut(&segment.current).expect("last segment");
            block.instructions = segment.instructions;
            block.terminator = terminator;
        }
        stats
    }

    /// Append `instruction` to the open segment with the marks of the
    /// readers of what it writes, splitting the segment at a compared store.
    fn emit_instruction(
        &self,
        unit: &mut ExecutionUnit<RegionedAbsoluteAddr>,
        alloc: &mut Allocator,
        segment: &mut Segment,
        instruction: SIRInstruction<RegionedAbsoluteAddr>,
    ) {
        // A call may write any part of the objects its effects list, and its
        // callee's stores are not instrumented: it marks the readers of all
        // of them whenever it runs, as a store too wide to compare does. The
        // listed writes of a call that reaches a native kernel are
        // incomplete, but a native kernel's own unit is instrumented
        // (`instrument_unit`).
        if let Some(effects) = instruction.call_effects() {
            let mut readers: Vec<u32> = effects
                .writes
                .iter()
                .flat_map(|address| self.readers(address))
                .collect();
            readers.sort_unstable();
            readers.dedup();
            segment.instructions.push(instruction);
            if readers.is_empty() {
                return;
            }
            let one = segment.one(unit, alloc);
            self.mark_unconditionally(&mut segment.instructions, one, DirtyMark::Data, readers);
            return;
        }
        let target = match &instruction {
            SIRInstruction::Store(address, offset, width, ..)
            | SIRInstruction::Commit(_, address, offset, width, _) => {
                Some((*address, offset.clone(), *width))
            }
            _ => None,
        };
        let Some((address, offset, width)) = target else {
            segment.instructions.push(instruction);
            return;
        };
        let readers = self.readers_of(&address, &offset, width);
        if readers.is_empty() {
            segment.instructions.push(instruction);
            return;
        }
        let one = segment.one(unit, alloc);
        let dirty_value = self.dirty_mark(unit, alloc, segment, &address);
        let comparable = width <= MAX_COMPARED_WIDTH
            && !spans_padded_elements(self.layout, &address, &offset, width);
        // A commit of a copy-on-write (sparse) memory publishes only the
        // chunks its writers touched, which its dirty summary words list:
        // when none did, it changes nothing, and the whole memory need not
        // be compared around it. The native backend keeps those words.
        if let SIRInstruction::Commit(source, ..) = &instruction
            && source.region == SPARSE_WORKING_REGION
            && self.wide
            && let Some(sparse) = self.layout.sparse_layouts.get(&source.absolute_addr())
            && sparse.summary_word_count > 0
            && (comparable || sparse.summary_word_count <= 8)
        {
            let any = sparse_written(&mut segment.instructions, sparse, |width| {
                alloc.register(
                    unit,
                    RegisterType::Bit {
                        width,
                        signed: false,
                    },
                )
            });
            if !comparable {
                // The wide value is expensive to compare, but an empty write
                // set cannot have changed any reader. Sample it before the
                // commit consumes the dirty words.
                segment.instructions.push(instruction);
                let mark = alloc.block();
                let rest = segment.split(unit, alloc, any, mark);
                let mut marks = Vec::new();
                self.mark_unconditionally(&mut marks, one, dirty_value, readers);
                insert_block(unit, mark, marks, SIRTerminator::Jump(rest, Vec::new()));
                return;
            }
            let compare = alloc.block();
            segment.split(unit, alloc, any, compare);
            segment.instructions.push(instruction.clone());
            segment.end_block(unit, alloc);
            let join = segment.current;
            // Something was written: compare the memory around its commit.
            let old = alloc.register(unit, RegisterType::Logic { width });
            let new = alloc.register(unit, RegisterType::Logic { width });
            let changed = alloc.register(unit, bit_type());
            let mark = alloc.block();
            insert_block(
                unit,
                compare,
                vec![
                    SIRInstruction::Load(old, address, offset.clone(), width),
                    instruction,
                    SIRInstruction::Load(new, address, offset, width),
                    SIRInstruction::Binary(changed, old, BinaryOp::NeCase, new),
                ],
                SIRTerminator::Branch {
                    cond: changed,
                    true_block: (mark, Vec::new()),
                    false_block: (join, Vec::new()),
                },
            );
            let mut marks = Vec::new();
            self.mark_unconditionally(&mut marks, one, dirty_value, readers);
            insert_block(unit, mark, marks, SIRTerminator::Jump(join, Vec::new()));
            return;
        }
        if !comparable {
            segment.instructions.push(instruction);
            self.mark_unconditionally(&mut segment.instructions, one, dirty_value, readers);
            return;
        }
        // Set the readers' flags only when the store changes the state, both
        // planes compared.
        let predicate = if self.predicates.is_empty() {
            None
        } else {
            CommitRange::of(self.layout, &instruction).and_then(|range| {
                self.predicates
                    .get(&range.stable)
                    .copied()
                    .filter(|p| p.width == range.width)
            })
        };
        let old = alloc.register(unit, RegisterType::Logic { width });
        segment
            .instructions
            .push(SIRInstruction::Load(old, address, offset.clone(), width));
        segment.instructions.push(instruction);
        let new = alloc.register(unit, RegisterType::Logic { width });
        segment
            .instructions
            .push(SIRInstruction::Load(new, address, offset, width));
        let changed = alloc.register(unit, bit_type());
        let (old, new) = if let Some(predicate) = predicate {
            predicates::compare(&mut segment.instructions, predicate, old, new, |width| {
                alloc.register(
                    unit,
                    RegisterType::Bit {
                        width,
                        signed: false,
                    },
                )
            })
        } else {
            (old, new)
        };
        segment
            .instructions
            .push(SIRInstruction::Binary(changed, old, BinaryOp::NeCase, new));
        // Most stores leave the state as it was: branch over the marks rather
        // than OR the predicate into every reader's flag.
        let mark = alloc.block();
        let rest = segment.split(unit, alloc, changed, mark);
        let mut marks = Vec::new();
        self.mark_unconditionally(&mut marks, one, dirty_value, readers);
        insert_block(unit, mark, marks, SIRTerminator::Jump(rest, Vec::new()));
    }

    /// Load/add/store of a private counter can all run only when the unsigned
    /// one-bit addend is set. On that edge the counter changes even on wrap.
    fn counter_increments(
        &self,
        unit: &ExecutionUnit<RegionedAbsoluteAddr>,
        blocks: &[BlockId],
    ) -> crate::HashMap<(BlockId, usize), CounterIncrement> {
        let mut candidates = Vec::new();
        for &block in blocks {
            for (index, triple) in unit.blocks[&block].instructions.windows(3).enumerate() {
                let [
                    SIRInstruction::Load(old, src, SIROffset::Static(0), EVENT_COUNTER_WIDTH),
                    SIRInstruction::Binary(sum, lhs, BinaryOp::Add, occurred),
                    SIRInstruction::Store(
                        dst,
                        SIROffset::Static(0),
                        EVENT_COUNTER_WIDTH,
                        value,
                        triggers,
                        captures,
                    ),
                ] = triple
                else {
                    continue;
                };
                let addr = dst.absolute_addr();
                let word = RegisterType::Bit {
                    width: EVENT_COUNTER_WIDTH,
                    signed: false,
                };
                if src == dst
                    && old == lhs
                    && sum == value
                    && triggers.is_empty()
                    && captures.is_empty()
                    && self.layout.widths.get(&addr) == Some(&EVENT_COUNTER_WIDTH)
                    && !self.layout.unpacked_arrays.contains_key(&addr)
                    && !(self.layout.four_state
                        && self.layout.is_4states.get(&addr).copied().unwrap_or(false))
                    && unit.register_map.get(old) == Some(&word)
                    && unit.register_map.get(sum) == Some(&word)
                    && unit.register_map.get(occurred) == Some(&bit_type())
                {
                    let readers = self.readers(dst);
                    if !readers.is_empty() {
                        candidates.push((
                            (block, index),
                            CounterIncrement {
                                address: *dst,
                                old: *old,
                                sum: *sum,
                                occurred: *occurred,
                                readers,
                            },
                        ));
                    }
                }
            }
        }
        if candidates.is_empty() {
            return crate::HashMap::default();
        }
        // Moving these definitions past a branch must not change a value
        // used by another instruction, block parameter or terminator.
        let uses = celox_sir::analysis::collect_use_sites(unit);
        candidates
            .into_iter()
            .filter(|(_, inc)| uses[&inc.old].len() == 1 && uses[&inc.sum].len() == 1)
            .collect()
    }

    /// Whether a write of `address` is a write of a cone source
    /// ([`cone_source_homes`]).
    fn is_clock_home(&self, address: &RegionedAbsoluteAddr) -> bool {
        address.region == STABLE_REGION
            && self
                .layout
                .offsets
                .get(&address.absolute_addr())
                .is_some_and(|home| self.clock_homes.contains(home))
    }

    /// The run of whole-object commits `instructions` starts with whose
    /// working homes lie at one distance from their stable homes, so that
    /// words of the two regions correspond. A register ends the run at a
    /// commit with triggers, a partial or dynamic one, an array with its own
    /// element layout, a copy-on-write (sparse) target, or a home at another
    /// distance.
    fn wide_run(&self, instructions: &[SIRInstruction<RegionedAbsoluteAddr>]) -> Vec<WideObject> {
        let mut run: Vec<WideObject> = Vec::new();
        for instruction in instructions {
            let Some(range) = CommitRange::of(self.layout, instruction) else {
                break;
            };
            // The word comparison tests every changed bit. Let the typed
            // commit test its readers’ predicate for this register instead.
            if self
                .predicates
                .get(&range.stable)
                .is_some_and(|p| p.width == range.width)
            {
                break;
            }
            let (stable, working) = (range.stable, range.working);
            if let Some(first) = run.first()
                && working.wrapping_sub(stable) != first.working.wrapping_sub(first.stable)
            {
                break;
            }
            run.push(WideObject {
                commit: instruction.clone(),
                stable,
                working,
                bytes: object_bytes(self.layout, &range.destination.absolute_addr()),
                readers: self.readers(&range.destination),
            });
        }
        run
    }

    /// `run` in home order, cut wherever the bytes between two neighbours
    /// belong to another object in either region: the words of a segment
    /// copy the bytes between its registers too, which must be padding.
    fn segments(&self, mut run: Vec<WideObject>) -> Vec<Vec<WideObject>> {
        run.sort_unstable_by_key(|object| object.stable);
        let mut segments: Vec<Vec<WideObject>> = Vec::new();
        for object in run {
            if let Some(segment) = segments.last_mut()
                && let Some(last) = segment.last()
                && !self.owned(last.stable + last.bytes, object.stable)
                && !self.owned(last.working + last.bytes, object.working)
            {
                segment.push(object);
            } else {
                segments.push(vec![object]);
            }
        }
        segments
    }

    /// Whether any object has bytes in `lo..hi` of the state image.
    fn owned(&self, lo: usize, hi: usize) -> bool {
        if lo >= hi {
            return false;
        }
        let index = self.homes.partition_point(|&(_, end)| end <= lo);
        self.homes.get(index).is_some_and(|&(start, _)| start < hi)
    }

    /// Commit `run` word by word: each word of the working homes replaces
    /// the word of the stable homes, and when the two differed in a register
    /// that partitions read, the readers of every such register whose bytes
    /// differ are marked. Registers with the same readers share a test.
    ///
    /// The raw words are opaque to every analysis, so the run's commits
    /// follow the last word as its typed shadow: they name the registers
    /// the words wrote (the scheduler plans with them) and copy what the
    /// words already copied. The compiled scheduler drops them
    /// ([`without_shadow_commits`]): every commit after the last word in
    /// its block, so the block ends with the shadows unless the word's test
    /// follows them.
    fn emit_wide_run(
        &self,
        unit: &mut ExecutionUnit<RegionedAbsoluteAddr>,
        alloc: &mut Allocator,
        segment: &mut Segment,
        run: &[WideObject],
    ) -> (usize, usize) {
        let stable_base = run[0].stable;
        let working_base = run[0].working;
        let last = run.last().expect("a run has registers");
        let total = last.stable + last.bytes - stable_base;
        let mut offset = 0;
        let (mut words, mut tests) = (0, 0);
        while offset < total {
            words += 1;
            let len = (total - offset).min(8);
            let window = byte_mask(0, len);
            // The readers of each register with bytes in the window, with
            // the mask of those bytes.
            let mut groups: BTreeMap<&[u32], u64> = BTreeMap::new();
            for object in run {
                let position = object.stable - stable_base;
                let start = position.max(offset);
                let end = (position + object.bytes).min(offset + len);
                if start >= end || object.readers.is_empty() {
                    continue;
                }
                *groups.entry(object.readers.as_slice()).or_default() |=
                    byte_mask(start - offset, end - start);
            }
            let watched = groups.values().fold(0u64, |all, mask| all | mask);

            let working_address = alloc.register(unit, word_type());
            segment.instructions.push(SIRInstruction::Imm(
                working_address,
                SIRValue::new((working_base + offset) as u64),
            ));
            let working = alloc.register(unit, word_type());
            segment.instructions.push(SIRInstruction::ExternCall {
                dst: Some(working),
                func: NativeMemoryOp::ReadState.function(),
                args: vec![working_address],
            });
            let stable_address = alloc.register(unit, word_type());
            segment.instructions.push(SIRInstruction::Imm(
                stable_address,
                SIRValue::new((stable_base + offset) as u64),
            ));
            let stable = alloc.register(unit, word_type());
            segment.instructions.push(SIRInstruction::ExternCall {
                dst: Some(stable),
                func: NativeMemoryOp::ReadState.function(),
                args: vec![stable_address],
            });
            let mut differing = alloc.register(unit, word_type());
            segment.instructions.push(SIRInstruction::Binary(
                differing,
                working,
                BinaryOp::Xor,
                stable,
            ));
            let direct_store = NativeMemoryOp::state_store(len);
            let new = if direct_store.is_none() {
                // The bytes after the run keep their stable value.
                let mask = alloc.register(unit, word_type());
                segment
                    .instructions
                    .push(SIRInstruction::Imm(mask, SIRValue::new(window)));
                let masked = alloc.register(unit, word_type());
                segment.instructions.push(SIRInstruction::Binary(
                    masked,
                    differing,
                    BinaryOp::And,
                    mask,
                ));
                differing = masked;
                let new = alloc.register(unit, word_type());
                segment.instructions.push(SIRInstruction::Binary(
                    new,
                    stable,
                    BinaryOp::Xor,
                    differing,
                ));
                new
            } else {
                working
            };
            segment.instructions.push(SIRInstruction::ExternCall {
                dst: None,
                func: direct_store
                    .unwrap_or(NativeMemoryOp::WriteState)
                    .function(),
                args: vec![stable_address, new],
            });
            offset += len;
            if offset == total {
                segment
                    .instructions
                    .extend(run.iter().map(|object| object.commit.clone()));
                if groups.is_empty() {
                    // Nothing follows the shadows here: what comes next in
                    // the unit may be a commit of its own.
                    segment.end_block(unit, alloc);
                }
            }
            if groups.is_empty() {
                continue;
            }
            let zero = alloc.register(unit, word_type());
            segment
                .instructions
                .push(SIRInstruction::Imm(zero, SIRValue::new(0u64)));
            let tested = if watched == u64::MAX || (direct_store.is_none() && watched == window) {
                differing
            } else {
                let mask = alloc.register(unit, word_type());
                segment
                    .instructions
                    .push(SIRInstruction::Imm(mask, SIRValue::new(watched)));
                let tested = alloc.register(unit, word_type());
                segment.instructions.push(SIRInstruction::Binary(
                    tested,
                    differing,
                    BinaryOp::And,
                    mask,
                ));
                tested
            };
            let changed = alloc.register(unit, bit_type());
            segment
                .instructions
                .push(SIRInstruction::Binary(changed, tested, BinaryOp::Ne, zero));
            let mark = alloc.block();
            let rest = segment.split(unit, alloc, changed, mark);
            // The mark block: the dirty byte, then each group's flags, the
            // group's bytes tested first unless they are all the tested bytes.
            let mut block = mark;
            let mut body = Vec::new();
            let one = alloc.register(unit, byte_type());
            body.push(SIRInstruction::Imm(one, SIRValue::new(1u64)));
            if let Some(dirty) = self.scheduler_dirty {
                body.push(SIRInstruction::Store(
                    dirty,
                    SIROffset::Static(0),
                    8,
                    one,
                    Vec::new(),
                    Vec::new(),
                ));
            }
            let shared = shared_reader_masks(&groups, watched);
            let groups = match &shared {
                Some(masks) => itertools::Either::Left(
                    masks
                        .iter()
                        .map(|(&mask, readers)| (readers.as_slice(), mask)),
                ),
                None => itertools::Either::Right(groups.into_iter()),
            };
            for (readers, mask) in groups {
                if mask == watched {
                    self.mark_flags(&mut body, one, readers);
                    continue;
                }
                tests += 1;
                let group_mask = alloc.register(unit, word_type());
                body.push(SIRInstruction::Imm(group_mask, SIRValue::new(mask)));
                let group = alloc.register(unit, word_type());
                body.push(SIRInstruction::Binary(
                    group,
                    differing,
                    BinaryOp::And,
                    group_mask,
                ));
                let group_changed = alloc.register(unit, bit_type());
                body.push(SIRInstruction::Binary(
                    group_changed,
                    group,
                    BinaryOp::Ne,
                    zero,
                ));
                let set = alloc.block();
                let next = alloc.block();
                insert_block(
                    unit,
                    block,
                    std::mem::take(&mut body),
                    SIRTerminator::Branch {
                        cond: group_changed,
                        true_block: (set, Vec::new()),
                        false_block: (next, Vec::new()),
                    },
                );
                let mut flags = Vec::new();
                self.mark_flags(&mut flags, one, readers);
                insert_block(unit, set, flags, SIRTerminator::Jump(next, Vec::new()));
                block = next;
            }
            insert_block(unit, block, body, SIRTerminator::Jump(rest, Vec::new()));
        }
        (words, tests)
    }

    /// Set the flags of `readers` to the byte `one`.
    fn mark_flags(
        &self,
        instructions: &mut Vec<SIRInstruction<RegionedAbsoluteAddr>>,
        one: RegisterId,
        readers: &[u32],
    ) {
        for &partition in readers {
            instructions.push(SIRInstruction::Store(
                self.flags,
                SIROffset::Static(partition as usize * 8),
                8,
                one,
                Vec::new(),
                Vec::new(),
            ));
        }
    }
}

/// The widest store compared before it marks the readers; wider ones mark
/// them on every store, like stores across padded array elements.
const MAX_COMPARED_WIDTH: usize = 4096;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ir::{AbsoluteAddr, BasicBlock, BlockId};
    use celox_state_layout::SettleObject;

    #[test]
    fn combine_overlapping_word_notifications_by_reader() {
        let groups = BTreeMap::from([
            (&[1, 2][..], 0xff),
            (&[1, 3][..], 0xff00),
            (&[1, 2, 3][..], 0xff0000),
        ]);
        let masks = shared_reader_masks(&groups, 0xffffff).unwrap();
        assert_eq!(
            masks,
            BTreeMap::from([
                (0xff00ff, vec![2]),
                (0xffff00, vec![3]),
                (0xffffff, vec![1])
            ])
        );
        // All combinations of changes to the three watched bytes and an
        // unwatched neighbour must notify exactly the original readers.
        for pattern in 0u32..16 {
            let diff: u64 = (0..4)
                .filter(|byte| pattern & (1 << byte) != 0)
                .map(|byte| 1u64 << (byte * 8))
                .sum();
            let expected: std::collections::BTreeSet<_> = groups
                .iter()
                .filter(|(_, m)| **m & diff != 0)
                .flat_map(|(&rs, _)| rs.iter().copied())
                .collect();
            let actual: Vec<_> = masks
                .iter()
                .filter(|(m, _)| **m & diff != 0)
                .flat_map(|(_, rs)| rs.iter().copied())
                .collect();
            assert_eq!(actual.len(), expected.len());
            assert_eq!(
                actual
                    .into_iter()
                    .collect::<std::collections::BTreeSet<_>>(),
                expected
            );
        }
        let split = BTreeMap::from([(&[1, 2][..], 0xff), (&[2, 3][..], 0xff00)]);
        assert!(
            shared_reader_masks(&split, 0xffff).is_none(),
            "keep the two original tests"
        );
    }

    fn with_marker(test: impl FnOnce(&Marker<'_>, AbsoluteAddr, AbsoluteAddr)) {
        let source = "module Top (a: input logic<32>, b: input logic<32>, f: input logic<8>, y: output logic<32>) { assign y = a + b + f; }";
        let (program, _) = crate::compile_to_sir(
            &[(source, std::path::Path::new("settle-calls.veryl"))],
            "Top",
            &[],
            &[],
            false,
            &Default::default(),
            None,
            None,
            None,
            None,
            &[],
            &Default::default(),
        )
        .unwrap();
        let [a, b, flags] = ["a", "b", "f"].map(|name| program.get_addr(&[], &[name]).unwrap());
        let program = program.into_laid_out(false);
        let layout = program.layout();
        // Partition 0 reads `a`; nothing reads `b`.
        let start = layout.offsets[&a];
        let settle = SettleLayout::new(
            layout.offsets[&flags],
            1,
            vec![SettleObject {
                start,
                end: start + 4,
                partitions: vec![0],
                read_bits: Vec::new(),
            }],
        );
        let flags = RegionedAbsoluteAddr::from_absolute_addr(STABLE_REGION, flags);
        let marker = Marker {
            settle: &settle,
            layout,
            flags,
            scheduler_dirty: None,
            predicates: Default::default(),
            clock_homes: crate::HashSet::default(),
            wide: false,
            homes: Vec::new(),
        };
        test(&marker, a, b);
    }

    /// A unit outside the partitioned settle marks the partitions that read
    /// what a call of it writes, after the call, and only those.
    #[test]
    fn calls_mark_the_partitions_reading_what_they_write() {
        with_marker(|marker, a, b| {
            let flags = marker.flags;
            let marks = |writes: Vec<AbsoluteAddr>| {
                let call = SIRInstruction::Call {
                    function: celox_sir::FunctionId(0),
                    frame: RegisterId(0),
                    args: Vec::new(),
                    outputs: Vec::new(),
                    dst: None,
                    effects: std::sync::Arc::new(celox_sir::CallEffects {
                        writes: writes
                            .into_iter()
                            .map(|address| {
                                RegionedAbsoluteAddr::from_absolute_addr(STABLE_REGION, address)
                            })
                            .collect(),
                        ..Default::default()
                    }),
                };
                let mut unit = ExecutionUnit {
                    entry_block_id: BlockId(0),
                    blocks: [(
                        BlockId(0),
                        BasicBlock {
                            id: BlockId(0),
                            params: Vec::new(),
                            instructions: vec![
                                SIRInstruction::Imm(RegisterId(0), SIRValue::new(0u8)),
                                call,
                            ],
                            terminator: celox_sir::SIRTerminator::Return,
                        },
                    )]
                    .into_iter()
                    .collect(),
                    register_map: [(
                        RegisterId(0),
                        RegisterType::Bit {
                            width: 32,
                            signed: false,
                        },
                    )]
                    .into_iter()
                    .collect(),
                };
                marker.instrument(&mut unit);
                let instructions = &unit.blocks[&BlockId(0)].instructions;
                let call = instructions
                    .iter()
                    .position(|instruction| instruction.call_effects().is_some())
                    .unwrap();
                instructions[call..]
                .iter()
                .filter(|instruction| {
                    matches!(instruction, SIRInstruction::Store(address, SIROffset::Static(0), 8, ..)
                        if *address == flags)
                })
                .count()
            };
            assert_eq!(marks(vec![a]), 1);
            assert_eq!(marks(vec![b, a]), 1);
            assert_eq!(marks(vec![b]), 0);
            assert_eq!(marks(Vec::new()), 0);
        });
    }

    #[test]
    fn counter_update_and_reader_marks_share_the_event_guard() {
        with_marker(|marker, a, _| {
            let counter = RegionedAbsoluteAddr::from_absolute_addr(STABLE_REGION, a);
            for escape in [None, Some(false), Some(true)] {
                let mut b = celox_sir::SIRBuilder::new();
                let occurred = b.alloc_bit(1, false);
                let old = b.alloc_bit(EVENT_COUNTER_WIDTH, false);
                let sum = b.alloc_bit(EVENT_COUNTER_WIDTH, false);
                b.emit(SIRInstruction::Imm(occurred, SIRValue::new(0u8)));
                b.emit(SIRInstruction::Load(
                    old,
                    counter,
                    SIROffset::Static(0),
                    EVENT_COUNTER_WIDTH,
                ));
                b.emit(SIRInstruction::Binary(sum, old, BinaryOp::Add, occurred));
                b.emit(SIRInstruction::Store(
                    counter,
                    SIROffset::Static(0),
                    EVENT_COUNTER_WIDTH,
                    sum,
                    vec![],
                    vec![],
                ));
                if let Some(use_sum) = escape {
                    // An edge argument must still be defined when no event occurred.
                    let param = b.alloc_bit(EVENT_COUNTER_WIDTH, false);
                    let next = b.new_block_with(vec![param]);
                    b.seal_block(SIRTerminator::Jump(
                        next,
                        vec![if use_sum { sum } else { old }],
                    ));
                    b.switch_to_block(next);
                }
                b.seal_block(SIRTerminator::Return);
                let (blocks, register_map, _) = b.drain();
                let mut unit = ExecutionUnit {
                    entry_block_id: BlockId(0),
                    blocks,
                    register_map,
                };
                marker.instrument(&mut unit);
                let entry = &unit.blocks[&unit.entry_block_id];
                let SIRTerminator::Branch {
                    cond,
                    true_block,
                    false_block,
                } = &entry.terminator
                else {
                    panic!("expected a change guard")
                };
                if escape.is_some() {
                    assert_ne!(*cond, occurred);
                    assert!(entry.instructions.iter().any(
                        |i| matches!(i, SIRInstruction::Binary(r, _, BinaryOp::Add, _) if *r == sum)
                    ));
                } else {
                    assert_eq!(*cond, occurred);
                    assert!(
                        entry
                            .instructions
                            .iter()
                            .all(|i| matches!(i, SIRInstruction::Imm(..)))
                    );
                    let update = &unit.blocks[&true_block.0];
                    assert!(matches!(update.instructions.as_slice(), [
                        SIRInstruction::Load(_, src, ..),
                        SIRInstruction::Binary(_, _, BinaryOp::Add, one),
                        SIRInstruction::Store(dst, ..),
                        SIRInstruction::Store(flag, _, _, mark, ..)
                    ] if *src == counter && *dst == counter && *flag == marker.flags && one == mark));
                    assert_eq!(
                        update.terminator,
                        SIRTerminator::Jump(false_block.0, vec![])
                    );
                    assert!(unit.blocks[&false_block.0].instructions.is_empty());
                }
            }
        });
    }

    /// The bits each partition reads survive a native image's encoding.
    #[test]
    fn settle_read_bits_survive_the_image_encoding() {
        let mut settle = SettleLayout::new(
            64,
            3,
            vec![SettleObject {
                start: 8,
                end: 24,
                partitions: vec![0, 1, 2],
                read_bits: vec![(0, vec![(0, 3), (9, 9)]), (2, vec![(100, 127)])],
            }],
        );
        settle.wait_flags = 2;
        let bytes = postcard::to_allocvec(&settle).unwrap();
        assert_eq!(
            postcard::from_bytes::<SettleLayout>(&bytes).unwrap(),
            settle
        );
    }

    /// A store of some bits of an object marks the partitions that read one
    /// of them and those that read all of it; a store at a dynamic offset
    /// marks every reader.
    #[test]
    fn stores_mark_the_partitions_reading_the_bits_they_write() {
        let source = "module Top (a: input logic<8>, f: input logic<8>, y: output logic<8>) { assign y = a + f; }";
        let (program, _) = crate::compile_to_sir(
            &[(source, std::path::Path::new("settle-bits.veryl"))],
            "Top",
            &[],
            &[],
            false,
            &Default::default(),
            None,
            None,
            None,
            None,
            &[],
            &Default::default(),
        )
        .unwrap();
        let [a, flags] = ["a", "f"].map(|name| program.get_addr(&[], &[name]).unwrap());
        let program = program.into_laid_out(false);
        let layout = program.layout();
        // Partition 0 reads bits 0..=3 of `a`, partition 1 bits 4..=7 and
        // partition 2 all of it.
        let start = layout.offsets[&a];
        let settle = SettleLayout::new(
            layout.offsets[&flags],
            3,
            vec![SettleObject {
                start,
                end: start + 1,
                partitions: vec![0, 1, 2],
                read_bits: vec![(0, vec![(0, 3)]), (1, vec![(4, 7)])],
            }],
        );
        let flags = RegionedAbsoluteAddr::from_absolute_addr(STABLE_REGION, flags);
        let marker = Marker {
            settle: &settle,
            layout,
            flags,
            scheduler_dirty: None,
            predicates: Default::default(),
            clock_homes: crate::HashSet::default(),
            wide: false,
            homes: Vec::new(),
        };
        let a = RegionedAbsoluteAddr::from_absolute_addr(STABLE_REGION, a);
        let marked = |offset: SIROffset, width: usize| {
            let mut unit = ExecutionUnit {
                entry_block_id: BlockId(0),
                blocks: [(
                    BlockId(0),
                    BasicBlock {
                        id: BlockId(0),
                        params: Vec::new(),
                        instructions: vec![
                            SIRInstruction::Imm(RegisterId(0), SIRValue::new(1u8)),
                            SIRInstruction::Imm(RegisterId(1), SIRValue::new(0u8)),
                            SIRInstruction::Store(
                                a,
                                offset,
                                width,
                                RegisterId(0),
                                Vec::new(),
                                Vec::new(),
                            ),
                        ],
                        terminator: celox_sir::SIRTerminator::Return,
                    },
                )]
                .into_iter()
                .collect(),
                register_map: [
                    (
                        RegisterId(0),
                        RegisterType::Bit {
                            width,
                            signed: false,
                        },
                    ),
                    (
                        RegisterId(1),
                        RegisterType::Bit {
                            width: 3,
                            signed: false,
                        },
                    ),
                ]
                .into_iter()
                .collect(),
            };
            marker.instrument(&mut unit);
            let mut partitions: Vec<usize> = unit
                .blocks
                .values()
                .flat_map(|block| &block.instructions)
                .filter_map(|instruction| match instruction {
                    SIRInstruction::Store(address, SIROffset::Static(offset), 8, ..)
                        if *address == flags =>
                    {
                        Some(offset / 8)
                    }
                    _ => None,
                })
                .collect();
            partitions.sort_unstable();
            partitions
        };
        assert_eq!(marked(SIROffset::Static(5), 1), [1, 2]);
        assert_eq!(marked(SIROffset::Static(1), 3), [0, 2]);
        assert_eq!(marked(SIROffset::Static(3), 2), [0, 1, 2]);
        assert_eq!(marked(SIROffset::Dynamic(RegisterId(1)), 1), [0, 1, 2]);
    }

    #[cfg(feature = "host-runtime")]
    fn register_bank() -> (LaidOutProgram, [AbsoluteAddr; 3], AbsoluteAddr) {
        let source = "module Top (clk: input clock, rst: input reset, d: input logic<8>, y: output logic<8>) {
            var a: logic<8>;
            var b: logic<8>;
            var c: logic<8>;
            always_ff {
                if_reset {
                    a = 0;
                    b = 0;
                    c = 0;
                } else {
                    a = d;
                    b = a;
                    c = b;
                }
            }
            assign y = c;
        }";
        let (program, _) = crate::compile_to_sir(
            &[(source, std::path::Path::new("settle-shadows.veryl"))],
            "Top",
            &[],
            &[],
            false,
            &Default::default(),
            None,
            None,
            None,
            None,
            &[],
            &Default::default(),
        )
        .unwrap();
        let registers = ["a", "b", "c"].map(|name| program.get_addr(&[], &[name]).unwrap());
        let flags = program.get_addr(&[], &["d"]).unwrap();
        let program = program.into_laid_out(false);
        (program, registers, flags)
    }

    #[cfg(feature = "host-runtime")]
    fn commit(address: AbsoluteAddr, width: usize) -> SIRInstruction<RegionedAbsoluteAddr> {
        SIRInstruction::Commit(
            RegionedAbsoluteAddr::from_absolute_addr(WORKING_REGION, address),
            RegionedAbsoluteAddr::from_absolute_addr(STABLE_REGION, address),
            SIROffset::Static(0),
            width,
            Vec::new(),
        )
    }

    #[cfg(feature = "host-runtime")]
    #[test]
    fn only_disjoint_whole_publications_reorder() {
        let (program, mut registers, _) = register_bank();
        let layout = program.layout();
        registers.sort_by_key(|addr| layout.offsets[addr]);
        let [a, b, c] = registers;
        let mut independent = [
            commit(b, 8),
            commit(a, 8),
            commit(b, 4),
            commit(c, 8),
            commit(a, 8),
        ];
        order_publications(layout, &mut independent);
        assert_eq!(
            independent,
            [
                commit(a, 8),
                commit(b, 8),
                commit(b, 4),
                commit(a, 8),
                commit(c, 8)
            ]
        );

        let mut overlapping = [commit(b, 8), commit(a, 8), commit(b, 8)];
        let original = overlapping.clone();
        order_publications(layout, &mut overlapping);
        assert_eq!(overlapping, original);
    }

    /// A commit that follows a wide run is not one of the run's shadows:
    /// the compiled scheduler keeps it, also when no partition reads the
    /// run's registers, so that nothing but the shadows separates the two.
    #[cfg(feature = "host-runtime")]
    #[test]
    fn a_commit_after_a_wide_run_is_not_a_shadow() {
        let (program, registers, flags) = register_bank();
        let layout = program.layout();
        // No partition reads anything: the run's words have no test.
        let settle = SettleLayout::new(layout.offsets[&flags], 1, Vec::new());
        let mut marker = Marker {
            settle: &settle,
            layout,
            flags: RegionedAbsoluteAddr::from_absolute_addr(STABLE_REGION, flags),
            scheduler_dirty: None,
            predicates: Default::default(),
            clock_homes: crate::HashSet::default(),
            wide: true,
            homes: Vec::new(),
        };
        marker.collect_homes();
        let is_commit = |instruction: &&SIRInstruction<RegionedAbsoluteAddr>| {
            matches!(instruction, SIRInstruction::Commit(..))
        };
        let mut narrow_runs = 0;
        for [first, second, third] in [[0, 1, 2], [1, 2, 0], [0, 2, 1]] {
            // Two whole registers, then part of a third: the part cannot
            // join the run.
            let part = commit(registers[third], 4);
            let mut unit = ExecutionUnit {
                entry_block_id: BlockId(0),
                blocks: [(
                    BlockId(0),
                    BasicBlock {
                        id: BlockId(0),
                        params: Vec::new(),
                        instructions: vec![
                            commit(registers[first], 8),
                            commit(registers[second], 8),
                            part.clone(),
                        ],
                        terminator: celox_sir::SIRTerminator::Return,
                    },
                )]
                .into_iter()
                .collect(),
                register_map: Default::default(),
            };
            marker.instrument(&mut unit);
            let instructions = || unit.blocks.values().flat_map(|block| &block.instructions);
            if !instructions().any(is_wide_commit_access) {
                // The two are not neighbours in both regions.
                continue;
            }
            if layout.offsets[&registers[first]].abs_diff(layout.offsets[&registers[second]]) == 1 {
                assert!(
                    instructions().any(|i| matches!(i, SIRInstruction::ExternCall { func, .. }
                    if NativeMemoryOp::decode(*func) == Some(NativeMemoryOp::WriteState16)))
                );
                narrow_runs += 1;
            }
            assert_eq!(instructions().filter(is_commit).count(), 3);
            let stripped = without_shadow_commits(&unit);
            let kept: Vec<_> = stripped
                .blocks
                .values()
                .flat_map(|block| &block.instructions)
                .filter(is_commit)
                .collect();
            assert_eq!(kept, [&part]);
        }
        assert_ne!(
            narrow_runs, 0,
            "no adjacent register pair committed together"
        );
    }
}
