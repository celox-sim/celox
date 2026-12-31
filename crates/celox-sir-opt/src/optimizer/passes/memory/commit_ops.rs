use crate::HashMap;
use crate::ir::*;

fn reg_width(map: &HashMap<RegisterId, RegisterType>, reg: RegisterId) -> Option<usize> {
    map.get(&reg).map(|ty| match ty {
        RegisterType::Logic { width } => *width,
        RegisterType::Bit { width, .. } => *width,
    })
}

fn extract_subreg_from_concat(
    args_msb_to_lsb: &[RegisterId],
    map: &HashMap<RegisterId, RegisterType>,
    rel_off: usize,
    width: usize,
) -> Option<RegisterId> {
    let mut lsb = 0usize;
    for arg in args_msb_to_lsb.iter().rev() {
        let w = reg_width(map, *arg)?;
        let msb = lsb + w;
        if rel_off >= lsb && rel_off + width <= msb {
            if rel_off == lsb && width == w {
                return Some(*arg);
            }
            return None;
        }
        lsb = msb;
    }
    None
}

fn resolve_forward_src_from_pred(
    pred_block: &BasicBlock<RegionedAbsoluteAddr>,
    map: &HashMap<RegisterId, RegisterType>,
    commit_src: RegionedAbsoluteAddr,
    commit_off: usize,
    commit_bits: usize,
) -> Option<RegisterId> {
    let commit_end = commit_off.checked_add(commit_bits)?;

    for (idx, inst) in pred_block.instructions.iter().enumerate().rev() {
        let (store_addr, store_off, store_bits, store_src) = match inst {
            SIRInstruction::Store(addr, SIROffset::Static(off), bits, src, _, _) => {
                (*addr, *off, *bits, *src)
            }
            // A dynamic store, another commit or a call may have
            // overwritten the value since the last static store.
            _ if inst
                .state_writes()
                .overlaps(&commit_src, commit_off, commit_bits) =>
            {
                return None;
            }
            _ => continue,
        };

        if store_addr != commit_src {
            continue;
        }

        let store_end = store_off.checked_add(store_bits)?;
        let overlaps = commit_off < store_end && store_off < commit_end;
        if !overlaps {
            continue;
        }

        if commit_off < store_off {
            return None;
        }

        let rel_off = commit_off - store_off;
        if commit_end > store_end {
            return None;
        }

        if rel_off == 0 && commit_bits == store_bits {
            return Some(store_src);
        }

        for prior in pred_block.instructions[..=idx].iter().rev() {
            if let SIRInstruction::Concat(dst, args) = prior
                && *dst == store_src
            {
                return extract_subreg_from_concat(args, map, rel_off, commit_bits);
            }
        }

        return None;
    }

    None
}

/// Mark every pending-write segment of `addr` in `bits`, for an access of
/// the whole object.
fn update_object_segments(
    segments: &PendingSegments,
    bits: &mut [u64],
    addr: AbsoluteAddr,
    set: bool,
) {
    if let Some((base, endpoints)) = segments.by_addr.get(&addr) {
        update_segments(bits, *base..(*base + endpoints.len() - 1), set);
    }
}

#[derive(Default)]
struct CommitMergePredecessors {
    jump: Vec<BlockId>,
    has_non_jump: bool,
}

fn commit_merge_predecessors(
    eu: &ExecutionUnit<RegionedAbsoluteAddr>,
) -> HashMap<BlockId, CommitMergePredecessors> {
    let mut result: HashMap<BlockId, CommitMergePredecessors> = HashMap::default();
    // The first visit to the entry has no incoming edge to execute a
    // relocated store. A self edge would execute it on the wrong visit.
    result.entry(eu.entry_block_id).or_default().has_non_jump = true;
    for (&predecessor, block) in &eu.blocks {
        match &block.terminator {
            SIRTerminator::Jump(target, _) if *target != predecessor => {
                result.entry(*target).or_default().jump.push(predecessor);
            }
            SIRTerminator::Jump(target, _) => {
                result.entry(*target).or_default().has_non_jump = true;
            }
            SIRTerminator::Branch {
                true_block,
                false_block,
                ..
            } => {
                for target in [true_block.0, false_block.0] {
                    result.entry(target).or_default().has_non_jump = true;
                }
            }
            SIRTerminator::Switch { cases, default, .. } => {
                for target in cases
                    .iter()
                    .map(|case| case.target)
                    .chain(std::iter::once(*default))
                {
                    result.entry(target).or_default().has_non_jump = true;
                }
            }
            SIRTerminator::Return | SIRTerminator::Error(_) => {}
        }
    }
    for predecessors in result.values_mut() {
        predecessors.jump.sort_unstable();
        predecessors.jump.dedup();
    }
    result
}

#[derive(Clone, Default, PartialEq, Eq)]
pub(crate) struct DirectStableStoreHazards {
    ranges: HashMap<AbsoluteAddr, Vec<(usize, usize)>>,
    exclusive_reads: crate::HashSet<(AbsoluteAddr, usize, usize)>,
}

/// A redirected Store stops writing WORKING. Its Commit must therefore be
/// the only instruction that can read the range in the entire event, even
/// after publication. Keep disjoint fields independently forwardable.
fn exclusive_working_reads(
    eu: &ExecutionUnit<RegionedAbsoluteAddr>,
) -> crate::HashSet<(AbsoluteAddr, usize, usize)> {
    let mut reads: HashMap<AbsoluteAddr, Vec<(usize, usize)>> = HashMap::default();
    for inst in eu.blocks.values().flat_map(|block| &block.instructions) {
        match inst.state_reads() {
            StateAccess::Access(access) if access.addr.region == WORKING_REGION => {
                let range = instruction_range(&eu.register_map, access.offset, access.width);
                reads
                    .entry(access.addr.absolute_addr())
                    .or_default()
                    .push(range);
            }
            StateAccess::Objects(objects) => {
                for object in objects.iter().filter(|a| a.region == WORKING_REGION) {
                    reads
                        .entry(object.absolute_addr())
                        .or_default()
                        .push((0, usize::MAX));
                }
            }
            StateAccess::Everything => return crate::HashSet::default(),
            _ => {}
        }
    }
    let mut exclusive = crate::HashSet::default();
    for (addr, mut ranges) in reads {
        ranges.sort_unstable();
        let mut prior_end = 0;
        for (i, &(start, end)) in ranges.iter().enumerate() {
            if prior_end <= start && ranges.get(i + 1).is_none_or(|&(next, _)| end <= next) {
                exclusive.insert((addr, start, end));
            }
            prior_end = prior_end.max(end);
        }
    }
    exclusive
}

impl DirectStableStoreHazards {
    #[cfg(test)]
    fn is_empty(&self) -> bool {
        self.ranges.is_empty()
    }

    fn insert(&mut self, addr: AbsoluteAddr, start: usize, end: usize) {
        if start >= end {
            return;
        }
        let ranges = self.ranges.entry(addr).or_default();
        ranges.push((start, end));
        ranges.sort_unstable_by_key(|range| range.0);
        let mut merged: Vec<(usize, usize)> = Vec::with_capacity(ranges.len());
        for &(start, end) in ranges.iter() {
            if let Some(last) = merged.last_mut()
                && start <= last.1
            {
                last.1 = last.1.max(end);
            } else {
                merged.push((start, end));
            }
        }
        *ranges = merged;
    }

    pub(crate) fn overlaps(&self, addr: AbsoluteAddr, start: usize, bits: usize) -> bool {
        let end = start.saturating_add(bits);
        self.ranges.get(&addr).is_some_and(|ranges| {
            ranges
                .iter()
                .any(|&(hazard_start, hazard_end)| start < hazard_end && hazard_start < end)
        })
    }

    pub(crate) fn contains_addr(&self, addr: AbsoluteAddr) -> bool {
        self.ranges
            .get(&addr)
            .is_some_and(|ranges| !ranges.is_empty())
    }
}

fn register_value_count(
    register_map: &HashMap<RegisterId, RegisterType>,
    register: RegisterId,
) -> Option<usize> {
    let width = reg_width(register_map, register)?;
    if width >= usize::BITS as usize {
        return None;
    }
    1usize.checked_shl(width as u32)
}

fn instruction_range(
    register_map: &HashMap<RegisterId, RegisterType>,
    offset: &SIROffset,
    bits: usize,
) -> (usize, usize) {
    match offset {
        SIROffset::Static(start)
        | SIROffset::PackedElements {
            bit_offset: start, ..
        } => (*start, start.saturating_add(bits)),
        SIROffset::Dynamic(register) => {
            let Some(value_count) = register_value_count(register_map, *register) else {
                return (0, usize::MAX);
            };
            (0, value_count.saturating_sub(1).saturating_add(bits))
        }
        SIROffset::Element {
            index,
            element_width,
            bit_offset,
            dynamic_bit_offset: None,
        } => {
            let Some(element_count) = register_value_count(register_map, *index) else {
                return (0, usize::MAX);
            };
            let end = element_count
                .saturating_sub(1)
                .saturating_mul(*element_width)
                .saturating_add(*bit_offset)
                .saturating_add(bits);
            (*bit_offset, end)
        }
        SIROffset::Element {
            dynamic_bit_offset: Some(_),
            ..
        } => (0, usize::MAX),
        SIROffset::ElementRun {
            index,
            element_width,
        } => {
            let Some(element_count) = register_value_count(register_map, *index) else {
                return (0, usize::MAX);
            };
            let end = element_count
                .saturating_sub(1)
                .saturating_mul(*element_width)
                .saturating_add(bits);
            (0, end)
        }
    }
}

struct PendingSegments {
    by_addr: HashMap<AbsoluteAddr, (usize, Vec<usize>)>,
    count: usize,
}

impl PendingSegments {
    fn build(eu: &ExecutionUnit<RegionedAbsoluteAddr>) -> Self {
        Self::build_with_working_inputs(eu, false)
    }

    fn build_with_working_inputs(eu: &ExecutionUnit<RegionedAbsoluteAddr>, inputs: bool) -> Self {
        let mut endpoints: HashMap<AbsoluteAddr, Vec<usize>> = HashMap::default();
        for block in eu.blocks.values() {
            for instruction in &block.instructions {
                match instruction {
                    SIRInstruction::Load(_, addr, offset, bits)
                        if inputs && addr.region == WORKING_REGION =>
                    {
                        let (start, end) = instruction_range(&eu.register_map, offset, *bits);
                        endpoints
                            .entry(addr.absolute_addr())
                            .or_default()
                            .extend([start, end]);
                    }
                    SIRInstruction::Commit(src, dst, offset, bits, _)
                        if inputs
                            && src.region == STABLE_REGION
                            && dst.region == WORKING_REGION
                            && src.absolute_addr() == dst.absolute_addr() =>
                    {
                        let (start, end) = instruction_range(&eu.register_map, offset, *bits);
                        endpoints
                            .entry(dst.absolute_addr())
                            .or_default()
                            .extend([start, end]);
                    }
                    SIRInstruction::Store(addr, offset, bits, _, _, _)
                        if addr.region == WORKING_REGION
                            || addr.region == SPARSE_WORKING_REGION =>
                    {
                        let (start, end) = instruction_range(&eu.register_map, offset, *bits);
                        if start < end {
                            endpoints
                                .entry(addr.absolute_addr())
                                .or_default()
                                .extend([start, end]);
                        }
                    }
                    SIRInstruction::Commit(src, dst, offset, bits, _)
                        if dst.region == STABLE_REGION
                            && (src.region == WORKING_REGION
                                || src.region == SPARSE_WORKING_REGION)
                            && src.absolute_addr() == dst.absolute_addr() =>
                    {
                        let (start, end) = instruction_range(&eu.register_map, offset, *bits);
                        if start < end {
                            endpoints
                                .entry(src.absolute_addr())
                                .or_default()
                                .extend([start, end]);
                        }
                    }
                    _ => {}
                }
            }
        }

        let mut addresses = endpoints.into_iter().collect::<Vec<_>>();
        addresses.sort_unstable_by_key(|(address, _)| *address);
        let mut by_addr = HashMap::default();
        let mut count = 0usize;
        for (address, mut points) in addresses {
            points.sort_unstable();
            points.dedup();
            if points.len() < 2 {
                continue;
            }
            let base = count;
            count += points.len() - 1;
            by_addr.insert(address, (base, points));
        }
        Self { by_addr, count }
    }

    fn segment_range(
        &self,
        address: AbsoluteAddr,
        start: usize,
        end: usize,
    ) -> Option<std::ops::Range<usize>> {
        if start >= end {
            return None;
        }
        let (base, endpoints) = self.by_addr.get(&address)?;
        let first = endpoints.binary_search(&start).ok()?;
        let limit = endpoints.binary_search(&end).ok()?;
        Some((base + first)..(base + limit))
    }

    fn record_observation(
        &self,
        hazards: &mut DirectStableStoreHazards,
        written: &[u64],
        address: AbsoluteAddr,
        start: usize,
        end: usize,
    ) {
        let Some((base, endpoints)) = self.by_addr.get(&address) else {
            return;
        };
        for index in 0..endpoints.len() - 1 {
            let segment_start = endpoints[index];
            let segment_end = endpoints[index + 1];
            if start >= segment_end || end <= segment_start {
                continue;
            }
            let bit = base + index;
            if written[bit / 64] & (1u64 << (bit % 64)) != 0 {
                hazards.insert(address, start.max(segment_start), end.min(segment_end));
            }
        }
    }

    fn record_pending(&self, hazards: &mut DirectStableStoreHazards, written: &[u64]) {
        for (&address, &(base, ref endpoints)) in &self.by_addr {
            for index in 0..endpoints.len() - 1 {
                let bit = base + index;
                if written[bit / 64] & (1u64 << (bit % 64)) != 0 {
                    hazards.insert(address, endpoints[index], endpoints[index + 1]);
                }
            }
        }
    }
}

fn update_segments(bits: &mut [u64], range: std::ops::Range<usize>, set: bool) {
    for bit in range {
        let mask = 1u64 << (bit % 64);
        if set {
            bits[bit / 64] |= mask;
        } else {
            bits[bit / 64] &= !mask;
        }
    }
}

/// Untouched fragments can come from a different initial WORKING value,
/// including a producer outside a partial event. Keep their publications.
/// Track possibly uninitialized access fragments, rather than bits of the
/// declared object, so large arrays with sparse accesses remain sparse.
pub(crate) fn uninitialized_working_observations(
    eu: &ExecutionUnit<RegionedAbsoluteAddr>,
) -> DirectStableStoreHazards {
    use std::collections::VecDeque;
    let segments = PendingSegments::build_with_working_inputs(eu, true);
    let mut hazards = DirectStableStoreHazards::default();
    if segments.count == 0 {
        return hazards;
    }
    let words = segments.count.div_ceil(64);
    let mut incoming = HashMap::default();
    incoming.insert(eu.entry_block_id, vec![u64::MAX; words]);
    let mut queue = VecDeque::from([eu.entry_block_id]);
    while let Some(id) = queue.pop_front() {
        let block = &eu.blocks[&id];
        let mut undefined = incoming[&id].clone();
        for instruction in &block.instructions {
            match instruction.state_reads() {
                StateAccess::Access(access) if access.addr.region == WORKING_REGION => {
                    let (start, end) =
                        instruction_range(&eu.register_map, access.offset, access.width);
                    segments.record_observation(
                        &mut hazards,
                        &undefined,
                        access.addr.absolute_addr(),
                        start,
                        end,
                    );
                }
                // Calls and change detection may observe the previous value.
                StateAccess::Objects(objects) => {
                    for object in objects.iter().filter(|a| a.region == WORKING_REGION) {
                        segments.record_observation(
                            &mut hazards,
                            &undefined,
                            object.absolute_addr(),
                            0,
                            usize::MAX,
                        );
                    }
                }
                StateAccess::Everything => segments.record_pending(&mut hazards, &undefined),
                _ => {}
            }
            let defined = match instruction {
                SIRInstruction::Store(address, offset, width, ..)
                    if address.region == WORKING_REGION =>
                {
                    Some((*address, offset, *width))
                }
                SIRInstruction::Commit(source, destination, offset, width, _)
                    if source.region == STABLE_REGION
                        && destination.region == WORKING_REGION
                        && source.absolute_addr() == destination.absolute_addr() =>
                {
                    Some((*destination, offset, *width))
                }
                _ => None,
            };
            if let Some((address, offset, width)) = defined
                && let Some(start) = offset.constant_bit_offset()
                && let Some(end) = start.checked_add(width)
                && let Some(range) = segments.segment_range(address.absolute_addr(), start, end)
            {
                update_segments(&mut undefined, range, false);
            }
        }
        for successor in crate::ir::cfg::terminator_successors(&block.terminator) {
            let is_new = !incoming.contains_key(&successor);
            let entry = incoming.entry(successor).or_insert_with(|| vec![0; words]);
            let mut changed = is_new;
            for (destination, source) in entry.iter_mut().zip(&undefined) {
                let merged = *destination | *source;
                changed |= merged != *destination;
                *destination = merged;
            }
            if changed {
                queue.push_back(successor);
            }
        }
    }
    hazards
}

/// Place pending writes after the last static read of the object's old value
/// in a straight-line sequence. The complete-event hazard analysis can then
/// forward the write to its stable slot if no other observer needs the old
/// value. Working reads, dynamic accesses and observable effects are barriers.
pub(crate) fn schedule_pending_writes(units: &mut [ExecutionUnit<RegionedAbsoluteAddr>]) {
    // A forwarded store no longer updates its working slot. Its only readers
    // across the whole event must be plain publications of that same object.
    let mut observed = crate::HashSet::default();
    for inst in units
        .iter()
        .flat_map(|u| u.blocks.values())
        .flat_map(|b| &b.instructions)
    {
        if plain_publication(inst).is_some() {
            continue;
        }
        let Some(reads) = inst.state_reads().objects() else {
            return;
        };
        observed.extend(
            reads
                .filter(|a| a.region == WORKING_REGION)
                .map(|a| a.absolute_addr()),
        );
    }
    for block in units.iter_mut().flat_map(|u| u.blocks.values_mut()) {
        let mut publications = crate::HashSet::default();
        let mut last_read = HashMap::default();
        let mut moved = HashMap::default();
        for (index, inst) in block.instructions.iter().enumerate().rev() {
            if let Some((_, dst, _, _)) = plain_publication(inst) {
                let target = dst.absolute_addr();
                if !observed.contains(&target) {
                    publications.insert(target);
                }
                last_read.remove(&target);
                continue;
            }
            match inst {
                SIRInstruction::Load(_, addr, SIROffset::Static(_), _)
                    if addr.region == STABLE_REGION =>
                {
                    let target = addr.absolute_addr();
                    if publications.contains(&target) {
                        last_read.entry(target).or_insert(index);
                    }
                }
                SIRInstruction::Store(addr, SIROffset::Static(_), _, _, triggers, sites)
                    if addr.region == WORKING_REGION && triggers.is_empty() && sites.is_empty() =>
                {
                    if let Some(&last) = last_read.get(&addr.absolute_addr()) {
                        moved.insert(index, last);
                    }
                }
                _ if inst.is_pure() => {}
                _ => {
                    last_read.clear();
                    publications.clear();
                }
            }
        }
        if !moved.is_empty() {
            let mut ordered: Vec<_> = std::mem::take(&mut block.instructions)
                .into_iter()
                .enumerate()
                .collect();
            // Stable sorting preserves overlapping pending writes' source order.
            ordered.sort_by_key(|(index, _)| match moved.get(index) {
                Some(&last) => (last, true),
                None => (*index, false),
            });
            block.instructions = ordered.into_iter().map(|(_, inst)| inst).collect();
        }
    }
}

/// Only a contiguous, unobserved publication may be split or replaced by
/// direct stores. The interpreter notifies triggers once, after the whole
/// range is committed. A sparse commit publishes its entire dirty object.
fn plain_publication(
    inst: &SIRInstruction<RegionedAbsoluteAddr>,
) -> Option<(RegionedAbsoluteAddr, RegionedAbsoluteAddr, usize, usize)> {
    let SIRInstruction::Commit(src, dst, SIROffset::Static(off), bits, triggers) = inst else {
        return None;
    };
    if src.region != WORKING_REGION
        || dst.region != STABLE_REGION
        || src.absolute_addr() != dst.absolute_addr()
        || !triggers.is_empty()
    {
        return None;
    }
    off.checked_add(*bits)?;
    Some((*src, *dst, *off, *bits))
}

/// Each part starts exactly at the end of its predecessor. Counting down
/// the remaining width also rejects overlapping ranges whose sum overflows.
fn covers_commit(
    mut next: usize,
    mut remaining: usize,
    parts: impl Iterator<Item = (usize, usize)>,
) -> bool {
    for (offset, width) in parts {
        // A trigger-only store has no bits to publish, and zero is
        // not a legal Commit width.
        if offset != next || width == 0 || width > remaining {
            return false;
        }
        let Some(end) = next.checked_add(width) else {
            return false;
        };
        next = end;
        remaining -= width;
    }
    remaining == 0
}

/// Bit ranges for which replacing a WORKING/SPARSE write with an immediate
/// STABLE write could change an observation in this complete event CFG.
///
/// `written` is the may-set of state writes which have not reached their
/// publishing Commit yet.  A STABLE read observes an old value in the source
/// program, while a competing STABLE write can change which value the later
/// Commit publishes.  The publishing Commit closes the interval; reads after
/// it observe the same value in either program and are not hazards.
pub(crate) fn direct_stable_store_hazards(
    eu: &ExecutionUnit<RegionedAbsoluteAddr>,
) -> DirectStableStoreHazards {
    use std::collections::VecDeque;

    let mut hazards = DirectStableStoreHazards::default();
    let segments = PendingSegments::build(eu);
    if segments.count == 0 {
        return hazards;
    }
    hazards.exclusive_reads = exclusive_working_reads(eu);
    let word_count = segments.count.div_ceil(64);
    let mut in_written: HashMap<BlockId, Vec<u64>> = HashMap::default();
    let mut worklist = VecDeque::new();
    in_written.insert(eu.entry_block_id, vec![0; word_count]);
    worklist.push_back(eu.entry_block_id);

    while let Some(bid) = worklist.pop_front() {
        let Some(block) = eu.blocks.get(&bid) else {
            continue;
        };
        let mut written = in_written
            .get(&bid)
            .cloned()
            .unwrap_or_else(|| vec![0; word_count]);
        for inst in &block.instructions {
            // A failing call may leave the event before publication.
            if inst.may_fail() {
                segments.record_pending(&mut hazards, &written);
            }
            // Record old-state reads before updating the pending-write state
            // for this instruction.
            match inst {
                SIRInstruction::Store(addr, _, 0, _, _, _)
                    if addr.region == STABLE_REGION && !inst.state_reads().is_none() =>
                {
                    // A trigger-only Store observes the alias despite the empty write.
                    segments.record_observation(
                        &mut hazards,
                        &written,
                        addr.absolute_addr(),
                        0,
                        usize::MAX,
                    );
                }
                SIRInstruction::Load(_, addr, offset, bits) if addr.region == STABLE_REGION => {
                    let (start, end) = instruction_range(&eu.register_map, offset, *bits);
                    segments.record_observation(
                        &mut hazards,
                        &written,
                        addr.absolute_addr(),
                        start,
                        end,
                    );
                }
                SIRInstruction::Commit(src, _, offset, bits, _) if src.region == STABLE_REGION => {
                    let (start, end) = instruction_range(&eu.register_map, offset, *bits);
                    segments.record_observation(
                        &mut hazards,
                        &written,
                        src.absolute_addr(),
                        start,
                        end,
                    );
                }
                _ => {}
            }

            match inst {
                SIRInstruction::Store(addr, offset, bits, _, _, _)
                    if addr.region == WORKING_REGION || addr.region == SPARSE_WORKING_REGION =>
                {
                    let (start, end) = instruction_range(&eu.register_map, offset, *bits);
                    if let Some(range) = segments.segment_range(addr.absolute_addr(), start, end) {
                        update_segments(&mut written, range, true);
                    }
                }
                SIRInstruction::Store(addr, offset, bits, _, _, _)
                    if addr.region == STABLE_REGION =>
                {
                    let (start, end) = instruction_range(&eu.register_map, offset, *bits);
                    segments.record_observation(
                        &mut hazards,
                        &written,
                        addr.absolute_addr(),
                        start,
                        end,
                    );
                }
                SIRInstruction::Commit(src, dst, offset, bits, _)
                    if dst.region == STABLE_REGION
                        && (src.region == WORKING_REGION
                            || src.region == SPARSE_WORKING_REGION)
                        && src.absolute_addr() == dst.absolute_addr() =>
                {
                    let addr = src.absolute_addr();
                    if src.region == SPARSE_WORKING_REGION && matches!(offset, SIROffset::Static(0))
                    {
                        // The SIR region contract defines this as a full-range
                        // sparse publication, even when the preceding indexed
                        // Store had no statically bounded bit range.
                        if let Some((base, endpoints)) = segments.by_addr.get(&addr) {
                            update_segments(
                                &mut written,
                                *base..(*base + endpoints.len() - 1),
                                false,
                            );
                        }
                    } else {
                        let (start, end) = instruction_range(&eu.register_map, offset, *bits);
                        if let Some(range) = segments.segment_range(addr, start, end) {
                            update_segments(&mut written, range, false);
                        }
                    }
                }
                SIRInstruction::Commit(_, dst, offset, bits, _) if dst.region == STABLE_REGION => {
                    let (start, end) = instruction_range(&eu.register_map, offset, *bits);
                    segments.record_observation(
                        &mut hazards,
                        &written,
                        dst.absolute_addr(),
                        start,
                        end,
                    );
                }
                _ if inst.has_opaque_state_access() => {
                    // A call reads or writes any part of the objects its
                    // effects list: a STABLE one is an observation, and a
                    // staged one it writes stays pending until published.
                    match (inst.state_reads(), inst.state_writes()) {
                        (StateAccess::Objects(reads), StateAccess::Objects(writes)) => {
                            for object in reads.iter().chain(writes) {
                                if object.region == STABLE_REGION {
                                    segments.record_observation(
                                        &mut hazards,
                                        &written,
                                        object.absolute_addr(),
                                        0,
                                        usize::MAX,
                                    );
                                }
                            }
                            for object in writes {
                                if matches!(object.region, WORKING_REGION | SPARSE_WORKING_REGION) {
                                    update_object_segments(
                                        &segments,
                                        &mut written,
                                        object.absolute_addr(),
                                        true,
                                    );
                                }
                            }
                        }
                        // Any state: every pending write is observed, and
                        // none can be published early.
                        _ => {
                            segments.record_pending(&mut hazards, &written);
                            written.fill(u64::MAX);
                        }
                    }
                }
                _ => {}
            }
        }

        let mut propagate = |succ: BlockId| {
            let is_new = !in_written.contains_key(&succ);
            let entry = in_written
                .entry(succ)
                .or_insert_with(|| vec![0; word_count]);
            let mut changed = is_new;
            for (destination, source) in entry.iter_mut().zip(&written) {
                let merged = *destination | *source;
                changed |= merged != *destination;
                *destination = merged;
            }
            if changed {
                worklist.push_back(succ);
            }
        };
        match &block.terminator {
            SIRTerminator::Jump(dst, _) => propagate(*dst),
            SIRTerminator::Branch {
                true_block,
                false_block,
                ..
            } => {
                propagate(true_block.0);
                propagate(false_block.0);
            }
            SIRTerminator::Switch { cases, default, .. } => {
                for case in cases {
                    propagate(case.target);
                }
                propagate(*default);
            }
            SIRTerminator::Return | SIRTerminator::Error(_) => {
                // Publishing a redirected state Store on a path where the
                // source program never reaches its Commit changes the final
                // state (and can expose state before an Error is reported).
                segments.record_pending(&mut hazards, &written);
            }
        }
    }
    hazards
}

pub(crate) fn inline_commit_forwarding_with_hazards(
    eu: &mut ExecutionUnit<RegionedAbsoluteAddr>,
    hazards: &DirectStableStoreHazards,
) {
    let block_ids: Vec<_> = eu.blocks.keys().copied().collect();

    for bid in block_ids {
        let Some(block) = eu.blocks.get(&bid) else {
            continue;
        };
        let mut commit_replacements: Vec<(usize, Vec<(usize, RegionedAbsoluteAddr)>)> = Vec::new();

        for (ci, inst) in block.instructions.iter().enumerate() {
            let Some((src_addr, dst_addr, off, bits)) = plain_publication(inst) else {
                continue;
            };
            if hazards.overlaps(dst_addr.absolute_addr(), off, bits)
                || !hazards
                    .exclusive_reads
                    .contains(&(src_addr.absolute_addr(), off, off + bits))
            {
                continue;
            }

            let mut found_stores = Vec::new();
            let mut safe = true;
            for si in (0..ci).rev() {
                match &block.instructions[si] {
                    SIRInstruction::Store(
                        addr,
                        SIROffset::Static(store_off),
                        store_bits,
                        _,
                        triggers,
                        sites,
                    ) if *addr == src_addr
                        && triggers.is_empty()
                        && sites.is_empty()
                        && *store_off >= off
                        && store_off
                            .checked_add(*store_bits)
                            .is_some_and(|end| end <= off + bits) =>
                    {
                        found_stores.push((si, *store_off, *store_bits));
                    }
                    // A competing write can change the value published,
                    // and a failing call can bypass the publication.
                    other
                        if other.may_fail()
                            || other.state_writes().overlaps(&src_addr, off, bits) =>
                    {
                        safe = false;
                        break;
                    }
                    _ => {}
                }
            }
            if !safe {
                continue;
            }
            found_stores.sort_by_key(|(_, offset, _)| *offset);
            if !covers_commit(
                off,
                bits,
                found_stores.iter().map(|&(_, start, n)| (start, n)),
            ) {
                continue;
            }
            commit_replacements.push((
                ci,
                found_stores
                    .iter()
                    .map(|(index, _, _)| (*index, dst_addr))
                    .collect(),
            ));
        }

        let Some(block) = eu.blocks.get_mut(&bid) else {
            continue;
        };
        let mut remove_indices = Vec::new();
        for (ci, store_updates) in &commit_replacements {
            remove_indices.push(*ci);
            for (si, new_dst) in store_updates {
                if let SIRInstruction::Store(addr, _, _, _, _, _) = &mut block.instructions[*si] {
                    *addr = *new_dst;
                }
            }
        }
        remove_indices.sort_unstable();
        remove_indices.dedup();
        for index in remove_indices.into_iter().rev() {
            block.instructions.remove(index);
        }
    }
}

pub(in crate::optimizer) fn split_wide_commits(eu: &mut ExecutionUnit<RegionedAbsoluteAddr>) {
    let block_ids: Vec<_> = eu.blocks.keys().copied().collect();
    let predecessors = commit_merge_predecessors(eu);

    for merge_id in block_ids {
        let Some(merge_block) = eu.blocks.get(&merge_id) else {
            continue;
        };
        let Some(predecessors) = predecessors.get(&merge_id) else {
            continue;
        };
        if predecessors.has_non_jump || predecessors.jump.is_empty() {
            continue;
        }
        let jump_preds = &predecessors.jump;

        let mut replacements: Vec<(usize, Vec<SIRInstruction<RegionedAbsoluteAddr>>)> = Vec::new();

        for (idx, inst) in merge_block.instructions.iter().enumerate() {
            let Some((src_addr, dst_addr, off, bits)) = plain_publication(inst) else {
                continue;
            };

            let already_sinkable = jump_preds.iter().all(|pred_id| {
                eu.blocks.get(pred_id).is_some_and(|pb| {
                    resolve_forward_src_from_pred(pb, &eu.register_map, src_addr, off, bits)
                        .is_some()
                })
            });
            if already_sinkable {
                continue;
            }

            let Some(first_block) = eu.blocks.get(&jump_preds[0]) else {
                continue;
            };
            let mut sub_ranges: Vec<(usize, usize)> = Vec::new();
            for pred_inst in &first_block.instructions {
                if let SIRInstruction::Store(
                    addr,
                    SIROffset::Static(store_off),
                    store_bits,
                    _,
                    _,
                    _,
                ) = pred_inst
                    && *addr == src_addr
                    && *store_off >= off
                    && store_off
                        .checked_add(*store_bits)
                        .is_some_and(|end| end <= off + bits)
                {
                    sub_ranges.push((*store_off, *store_bits));
                }
            }
            sub_ranges.sort_by_key(|(o, _)| *o);
            sub_ranges.dedup();

            if !covers_commit(off, bits, sub_ranges.iter().copied()) {
                continue;
            }

            let mut all_ok = true;
            for pred_id in &jump_preds[1..] {
                let Some(pred_block) = eu.blocks.get(pred_id) else {
                    all_ok = false;
                    break;
                };
                for (sub_off, sub_bits) in &sub_ranges {
                    let has_match = pred_block.instructions.iter().any(|pi| {
                        matches!(
                            pi,
                            SIRInstruction::Store(addr, SIROffset::Static(so), sb, _, _, _)
                            if *addr == src_addr && *so == *sub_off && *sb == *sub_bits
                        )
                    });
                    if !has_match {
                        all_ok = false;
                        break;
                    }
                }
                if !all_ok {
                    break;
                }
            }
            if !all_ok {
                continue;
            }

            let new_commits: Vec<SIRInstruction<RegionedAbsoluteAddr>> = sub_ranges
                .iter()
                .map(|(sub_off, sub_bits)| {
                    SIRInstruction::Commit(
                        src_addr,
                        dst_addr,
                        SIROffset::Static(*sub_off),
                        *sub_bits,
                        Default::default(),
                    )
                })
                .collect();
            replacements.push((idx, new_commits));
        }

        if replacements.is_empty() {
            continue;
        }

        if let Some(merge_block) = eu.blocks.get_mut(&merge_id) {
            for (idx, new_insts) in replacements.into_iter().rev() {
                merge_block.instructions.remove(idx);
                for (j, inst) in new_insts.into_iter().enumerate() {
                    merge_block.instructions.insert(idx + j, inst);
                }
            }
        }
    }
}

pub(crate) fn optimize_commit_sinking_with_hazards(
    eu: &mut ExecutionUnit<RegionedAbsoluteAddr>,
    hazards: &DirectStableStoreHazards,
) {
    let block_ids: Vec<_> = eu.blocks.keys().copied().collect();
    let predecessors = commit_merge_predecessors(eu);

    for merge_id in block_ids {
        let Some(merge_block) = eu.blocks.get(&merge_id) else {
            continue;
        };
        let Some(predecessors) = predecessors.get(&merge_id) else {
            continue;
        };
        if predecessors.has_non_jump || predecessors.jump.is_empty() {
            continue;
        }
        let jump_preds = &predecessors.jump;

        let mut sinkable = Vec::new();

        for (idx, inst) in merge_block.instructions.iter().enumerate() {
            let Some((src_addr, dst_addr, off, bits)) = plain_publication(inst) else {
                continue;
            };
            if hazards.overlaps(dst_addr.absolute_addr(), off, bits)
                // Publish the last value written, including any writes
                // between entering the merge block and this commit.
                || merge_block.instructions[..idx]
                    .iter()
                    .any(|prior| prior.may_fail()
                        || prior.state_writes().overlaps(&src_addr, off, bits)
                        || prior.state_reads().overlaps(&dst_addr, off, bits)
                        || prior.state_writes().overlaps(&dst_addr, off, bits))
            {
                continue;
            }

            let mut pred_sources = Vec::new();
            let mut ok = true;

            for pred_id in jump_preds {
                let Some(pred_block) = eu.blocks.get(pred_id) else {
                    ok = false;
                    break;
                };
                let Some(src_reg) = resolve_forward_src_from_pred(
                    pred_block,
                    &eu.register_map,
                    src_addr,
                    off,
                    bits,
                ) else {
                    ok = false;
                    break;
                };
                pred_sources.push((*pred_id, src_reg));
            }

            if ok {
                sinkable.push((idx, dst_addr, SIROffset::Static(off), bits, pred_sources));
            }
        }

        if sinkable.is_empty() {
            continue;
        }

        for (_, dst_addr, off, bits, pred_sources) in &sinkable {
            for (pred_id, src_reg) in pred_sources {
                if let Some(pred_block) = eu.blocks.get_mut(pred_id) {
                    pred_block.instructions.push(SIRInstruction::Store(
                        *dst_addr,
                        off.clone(),
                        *bits,
                        *src_reg,
                        Default::default(),
                        Vec::new(),
                    ));
                }
            }
        }

        if let Some(merge_block) = eu.blocks.get_mut(&merge_id) {
            for (idx, _, _, _, _) in sinkable.into_iter().rev() {
                merge_block.instructions.remove(idx);
            }
        }
    }
}

pub(crate) fn optimize_commit_sinking(eu: &mut ExecutionUnit<RegionedAbsoluteAddr>) {
    let hazards = direct_stable_store_hazards(eu);
    optimize_commit_sinking_with_hazards(eu, &hazards);
}

#[cfg(test)]
mod tests;
