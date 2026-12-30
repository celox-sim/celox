//! Inlining the units a scheduler runs, or calling them as outlined callees,
//! with the instrumentation of their `$finish` and event records.
use super::*;

impl Generator<'_> {
    /// Inline `unit` as [`Self::inline`] does, and record a change of what
    /// combinational logic reads after it when it may write any.
    pub(super) fn inline_writer(&mut self, unit: &Unit, finish_exit: celox_sir::BlockId) {
        self.inline_writer_with_exit(unit, Some(finish_exit));
    }

    // An execution phase can contain several SIR units. The backend runs
    // all of them before the reference loop observes `$finish`; preserve
    // that boundary, including blocking writes in later units.
    pub(super) fn inline_writers(&mut self, units: &[Unit], finish_exit: celox_sir::BlockId) {
        for unit in units {
            self.inline_writer_with_exit(unit, None);
        }
        if units.iter().any(|unit| self.unit_finishes(unit)) {
            self.check_finish(finish_exit);
        }
    }

    pub(super) fn inline_event_writers(
        &mut self,
        event: &Event,
        units: &[Unit],
        finish_exit: celox_sir::BlockId,
    ) {
        let role = {
            let role = if std::ptr::eq(units, event.eval_apply.as_ref()) {
                "eval_apply"
            } else if event
                .eval_only
                .as_ref()
                .is_some_and(|eval| std::ptr::eq(units, eval.as_ref()))
            {
                "eval_only"
            } else if event
                .apply
                .as_ref()
                .is_some_and(|apply| std::ptr::eq(units, apply.as_ref()))
            {
                "apply"
            } else {
                "fused"
            };
            self.count(ActivationKind::Domain, role, |program| {
                Generator::event_name(program, event)
            });
            role
        };
        let name = format!(
            "domain {} {role}",
            Generator::event_name(self.program, event)
        );
        let previous = std::mem::replace(&mut self.role, name);
        self.inline_domain_writers(event, units, finish_exit);
        self.role = previous;
    }

    fn inline_domain_writers(
        &mut self,
        event: &Event,
        units: &[Unit],
        finish_exit: celox_sir::BlockId,
    ) {
        let Some((index, offset)) = self
            .incremental
            .and_then(|plan| plan.events.as_ref())
            .and_then(|schedule| {
                schedule
                    .writers
                    .get(&event.canonical)
                    .map(|&index| (index, schedule.publication_offset))
            })
        else {
            // When parallel lane kernels exist for this event and callees are
            // outlined, emit a single outlined callee matching the event's
            // Transition units so the native backend can dispatch it through
            // its parallel lane table without recompiling the scheduler.
            if std::ptr::eq(units, event.eval_apply.as_ref())
                && self.outlined.is_some()
                && self.incremental.is_none()
                && self.partitioned_glue.is_none()
                && self
                    .program
                    .sir
                    .parallel
                    .as_ref()
                    .is_some_and(|p| p.events.contains_key(&event.canonical))
                && !units.iter().any(|u| self.unit_finishes(u))
                && (self.event_batch.is_none()
                    || !units.iter().any(|u| {
                        instructions(u).any(|i| {
                            matches!(
                                i,
                                SIRInstruction::RuntimeEvent { .. }
                                    | SIRInstruction::CombCaptureEvent { .. }
                            )
                        })
                    }))
            {
                if units.len() == 1 {
                    self.inline_writer_with_exit(&units[0], None);
                } else if !units.is_empty() {
                    let refs: Vec<_> = units.iter().collect();
                    let (merged, _) = celox_sir::merge_sir_eu_refs(&refs);
                    let merged = crate::settle::without_shadow_commits(&merged);
                    self.call_outlined(&merged);
                    let functions = &self.program.runtime.runtime_schema.extern_functions;
                    if units.iter().any(|u| {
                        instructions(u).any(|inst| {
                            makes_opaque_calls(inst, functions)
                                || written_storage(inst)
                                    .any(|target| self.settle_reads(target.absolute_addr()))
                        })
                    }) {
                        self.mark_dirty();
                    }
                }
                return;
            }
            self.inline_writers(units, finish_exit);
            return;
        };
        let mut published = false;
        let mut coarse = false;
        let layout = self.program.layout();
        // Outlined native bodies support raw state words. Trace and four-state
        // layouts keep their typed writes and per-object observations.
        let pack = self.outlined.is_some() && !layout.four_state && layout.trace.is_none();
        let eligible = |u: &Unit| pack && packed_commits::batchable_commits(layout, u);
        for batch in units.chunk_by(|a, b| eligible(a) && eligible(b)) {
            if eligible(&batch[0])
                && let Some(body) = self.packed_publications(batch)
            {
                published = true;
                self.inline_with_exit(&body, None);
                continue;
            }
            for unit in batch {
                if !instructions(unit).flat_map(written_storage).any(|write| {
                    write.region == STABLE_REGION && self.settle_reads(write.absolute_addr())
                }) {
                    self.inline_with_exit(unit, None);
                } else if let Some(body) = self.clock_publications(unit) {
                    published = true;
                    self.inline_with_exit(&body, None);
                } else {
                    coarse = true;
                    self.inline_with_exit(unit, None);
                }
            }
        }
        if coarse {
            self.mark_publication(Some(index));
        }
        if published {
            let changes = self.load_at(self.slots.settle_events, offset, 64);
            let zero = self.constant(0, 64);
            let any = self.binary(1, changes, BinaryOp::Ne, zero);
            self.if_bit(any, 0, |g| g.mark_publication(None));
        }
        if units.iter().any(|unit| self.unit_finishes(unit)) {
            self.check_finish(finish_exit);
        }
    }

    fn inline_writer_with_exit(&mut self, unit: &Unit, finish_exit: Option<celox_sir::BlockId>) {
        let functions = &self.program.runtime.runtime_schema.extern_functions;
        let has_opaque = self.settle_reads.is_some()
            && instructions(unit).any(|inst| makes_opaque_calls(inst, functions));
        let marked = has_opaque
            .then(|| Self::mark_dirty_after_opaque_calls(unit, functions, self.slots.dirty));
        let body = marked.as_ref().unwrap_or(unit);

        if self.partitioned_glue.is_some() {
            // Partition instrumentation already compares every external
            // write to tracked state and publishes that same predicate to
            // slots.dirty. Opaque host calls mark slots.dirty inline at the
            // call site only when taken. Preserve intermediate changes as well
            // as X/Z-only changes; do not snapshot its notification flags again.
            self.inline_with_exit(body, finish_exit);
            return;
        }
        // Keep small stable write sets precise. Reading a bounded number of
        // words is much cheaper than repeating the whole comb settle when a
        // process merely rewrites the value already present in its outputs.
        let ranges = self.tracked_writer_ranges(unit);
        let before = ranges.as_ref().map(|ranges| {
            ranges
                .iter()
                .map(|&(address, offset, width)| self.load_state(address, offset, width))
                .collect::<Vec<_>>()
        });
        self.inline_with_exit(body, finish_exit);
        if let (Some(ranges), Some(before)) = (ranges, before) {
            if !ranges.is_empty() {
                let clock_only = self.incremental.is_some_and(|cone| {
                    ranges.iter().all(|&(address, _, _)| {
                        cone.sources
                            .contains(&self.shared.get(&address).copied().unwrap_or(address))
                    })
                });
                let mut dirty = self.load(self.slots.dirty, SCHEDULER_FLAG_WIDTH);
                for ((address, offset, width), before) in ranges.into_iter().zip(before) {
                    let after = self.load_state(address, offset, width);
                    // Case inequality compares both planes, including X/Z-only
                    // changes, and always produces a known boolean.
                    let changed = self.binary(1, before, BinaryOp::NeCase, after);
                    let cause = if clock_only {
                        2
                    } else if let Some((offset, mask)) = self.publication(address) {
                        let old = self.load_at(self.slots.settle_events, offset, 64);
                        let readers = self.constant(mask, 64);
                        let zero = self.constant(0, 64);
                        let bits = self.b.alloc_bit(64, false);
                        self.b
                            .emit(SIRInstruction::Mux(bits, changed, readers, zero));
                        let pending = self.binary(64, old, BinaryOp::Or, bits);
                        self.store_at(self.slots.settle_events, offset, 64, pending);
                        PUBLISHED
                    } else {
                        1
                    };
                    let changed = if cause == 1 {
                        changed
                    } else {
                        let bits = self.constant(cause, SCHEDULER_FLAG_WIDTH);
                        let zero = self.constant(0, SCHEDULER_FLAG_WIDTH);
                        let flag = self.b.alloc_bit(SCHEDULER_FLAG_WIDTH, false);
                        self.b.emit(SIRInstruction::Mux(flag, changed, bits, zero));
                        flag
                    };
                    dirty = self.binary(SCHEDULER_FLAG_WIDTH, dirty, BinaryOp::Or, changed);
                }
                self.store(self.slots.dirty, SCHEDULER_FLAG_WIDTH, dirty);
            }
        } else if instructions(unit).any(|inst| {
            (!makes_opaque_calls(inst, functions)
                && matches!(inst.state_writes(), StateAccess::Everything))
                || written_storage(inst).any(|target| self.settle_reads(target.absolute_addr()))
        }) {
            self.mark_dirty();
        }
    }

    /// Precise snapshots are bounded independently of design size. Complex
    /// addressing and large FF domains retain the existing conservative flag.
    fn tracked_writer_ranges(&self, unit: &Unit) -> Option<Vec<(AbsoluteAddr, usize, usize)>> {
        const MAX_BITS: usize = 1024;
        const MAX_RANGES: usize = 32;
        let mut ranges = Vec::new();
        let mut bits = 0;
        for instruction in instructions(unit) {
            // Opaque host calls mark `slots.dirty` inline at the call site
            // when they actually execute, so untaken branches do not force a
            // settle or disable snapshots for explicit stores.
            if makes_opaque_calls(
                instruction,
                &self.program.runtime.runtime_schema.extern_functions,
            ) {
                continue;
            }
            let (target, offset, width) = match instruction.state_writes() {
                StateAccess::Access(access) if self.settle_reads(access.addr.absolute_addr()) => {
                    (access.addr, access.offset, access.width)
                }
                // A call may write any part of these objects, which the
                // bounded snapshots do not cover.
                StateAccess::Objects(objects)
                    if objects
                        .iter()
                        .any(|target| self.settle_reads(target.absolute_addr())) =>
                {
                    return None;
                }
                StateAccess::Everything => return None,
                _ => continue,
            };
            if target.region != STABLE_REGION {
                return None;
            }
            let SIROffset::Static(start) = offset else {
                return None;
            };
            if width > MAX_BITS {
                return None;
            }
            // Partial stores of one scalar share a snapshot. Counting each
            // bit separately can exhaust the range budget on a single word.
            let addr = target.absolute_addr();
            let layout = self.program.layout();
            let (start, width) = match layout.widths.get(&addr) {
                Some(&bits)
                    if bits <= 64
                        && !layout.unpacked_arrays.contains_key(&addr)
                        && start.checked_add(width).is_some_and(|end| end <= bits) =>
                {
                    (0, bits)
                }
                _ => (*start, width),
            };
            let mut offset = 0;
            while offset < width {
                let width = (width - offset).min(64);
                let range = (target.absolute_addr(), start + offset, width);
                if !ranges.contains(&range) {
                    bits += width;
                    if bits > MAX_BITS || ranges.len() == MAX_RANGES {
                        return None;
                    }
                    ranges.push(range);
                }
                offset += width;
            }
        }
        Some(ranges)
    }

    /// Inline a complete process, checking its finish record after it runs.
    pub(super) fn inline(&mut self, unit: &Unit, finish_exit: celox_sir::BlockId) {
        self.inline_with_exit(unit, Some(finish_exit));
    }

    pub(super) fn unit_finishes(&self, unit: &Unit) -> bool {
        !self.finish_sites.is_empty()
            && (emits_finish(unit, self.finish_sites)
                || self.observers.is_some()
                    && instructions(unit).any(|inst| matches!(inst,
                        SIRInstruction::CombCaptureEvent { site_id, .. } if self.finish_sites.contains(site_id))))
    }

    pub(super) fn inline_with_exit(
        &mut self,
        unit: &Unit,
        finish_exit: Option<celox_sir::BlockId>,
    ) {
        // A settle unit instrumented where it is has its records and
        // flags already.
        let instrumented = self.program.settle_instrumented
            && self
                .program
                .sir
                .updates
                .observe
                .iter()
                .any(|settle| std::ptr::eq(settle, unit))
            && !self.unit_finishes(unit)
            && !instructions(unit)
                .any(|inst| matches!(inst, SIRInstruction::CombCaptureEvent { .. }));
        // Compiled code commits wide runs by their raw words alone.
        let unit = &*crate::settle::without_shadow_commits(unit);
        let captures = self.observers.is_some();
        let finishes = self.unit_finishes(unit);
        if instrumented {
            self.inline_body(unit);
            if finishes && let Some(finish_exit) = finish_exit {
                self.check_finish(finish_exit);
            }
            return;
        }
        let counts = self.event_batch.is_some()
            && instructions(unit).any(|inst| {
                matches!(inst, SIRInstruction::RuntimeEvent { .. })
                    || captures && matches!(inst, SIRInstruction::CombCaptureEvent { .. })
            });
        if !finishes && !counts {
            self.inline_body(unit);
            return;
        }
        let instrumented = self.instrument(unit, counts);
        self.inline_body(&instrumented);
        if finishes && let Some(finish_exit) = finish_exit {
            self.check_finish(finish_exit);
        }
    }

    pub(super) fn check_finish(&mut self, finish_exit: celox_sir::BlockId) {
        let finished = self.load(self.slots.finish, SCHEDULER_FLAG_WIDTH);
        let zero = self.constant(0, SCHEDULER_FLAG_WIDTH);
        let set = self.binary(1, finished, BinaryOp::Ne, zero);
        let next = self.b.new_block();
        self.b.seal_block(SIRTerminator::Branch {
            cond: set,
            true_block: (finish_exit, Vec::new()),
            false_block: (next, Vec::new()),
        });
        self.b.switch_to_block(next);
    }

    fn inline_body(&mut self, unit: &Unit) {
        if let Some(outlines) = self.outlined.as_deref_mut()
            && (outlines.cancelled
                || outlines
                    .cancel
                    .as_ref()
                    .is_some_and(|cancel| cancel.is_cancelled()))
        {
            outlines.cancelled = true;
            return;
        }
        let size = instructions(unit).take(OUTLINE_INSTRUCTIONS + 1).count();
        let inlined = self.inlined_instructions;
        let force_parallel_outline = self.outlined.is_some()
            && self.program.sir.parallel.as_ref().is_some_and(|parallel| {
                (!parallel.observe.is_empty()
                    && self.program.sir.updates.observe.len() == 1
                    && (*unit == self.program.sir.updates.observe[0]
                        || *unit
                            == *crate::settle::without_shadow_commits(
                                &self.program.sir.updates.observe[0],
                            )))
                    || parallel.events.keys().any(|event| {
                        self.program
                            .sir
                            .updates
                            .at(event, celox_sir::UpdateEntry::Transition)
                            .is_some_and(|units| {
                                units.len() == 1
                                    && (*unit == units[0]
                                        || *unit
                                            == *crate::settle::without_shadow_commits(&units[0]))
                            })
                    })
            });
        // Only force-outline small (< OUTLINE_MIN_INSTRUCTIONS) RTL units when
        // every RTL unit in the design is small (compact testbenches) so they
        // still get hot-swappable Tier 2 slots. On real cores (`servant`,
        // `e902`, `e906`, etc.), large units are already outlined by `budgeted`
        // while keeping tiny cones/groups inlined avoids indirect-call IPC loss
        // on Tier 1 baseline execution.
        let small_rtl_design = self.program.sir.updates.observe.iter().all(|u| {
            u.blocks
                .values()
                .map(|b| b.instructions.len())
                .sum::<usize>()
                < OUTLINE_MIN_INSTRUCTIONS
        }) && self
            .program
            .sir
            .updates
            .events
            .values()
            .flat_map(|e| e.units())
            .all(|u| {
                u.blocks
                    .values()
                    .map(|b| b.instructions.len())
                    .sum::<usize>()
                    < OUTLINE_MIN_INSTRUCTIONS
            });
        let force_speculative_outline = small_rtl_design
            && self
                .outlined
                .as_ref()
                .is_some_and(|outlines| outlines.speculative_outline)
            && self.program.layout().four_state
            && (self.role == "settle"
                || self.role == "partial cone"
                || self.role.starts_with("settle group ")
                || self.role.starts_with("domain "))
            && unit_is_pure_four_state_rtl(unit, self.program.layout());
        let outline = match self.outlined.as_deref_mut() {
            Some(outlines) => {
                // Native allocation grows faster than the function: past a
                // budget, further kernels compile as callees.
                let budgeted = size >= OUTLINE_MIN_INSTRUCTIONS
                    && outlines
                        .inline_budget
                        .is_some_and(|budget| inlined + size > budget);
                outlines.budgeted |= budgeted && size <= OUTLINE_INSTRUCTIONS;
                (force_parallel_outline
                    || force_speculative_outline
                    || size > OUTLINE_INSTRUCTIONS
                    || budgeted)
                    .then_some(outlines)
            }
            None => None,
        };
        if outline.is_some() {
            self.call_outlined(unit);
        } else {
            self.inlined_instructions += size;
            let start = self.b.next_block_id();
            self.b.inline_execution_unit(unit);
            let end = self.b.next_block_id();
            self.block_roles.push((start, end, self.role.clone()));
        }
    }

    /// Call `unit` as a callee of its own, compiled once however many places
    /// call it. The generator must have callees ([`Self::outlined`]).
    pub(super) fn call_outlined(&mut self, unit: &Unit) {
        let index = self.outlined_index(unit);
        self.call_callee(index);
    }

    /// The index of the callee equal to `unit`, added when there is none.
    pub(super) fn outlined_index(&mut self, unit: &Unit) -> u32 {
        let outlines = self.outlined.as_deref_mut().expect("callees");
        index_callee(
            &mut outlines.callees,
            &mut outlines.roles,
            &self.program.sir.updates,
            unit,
            &self.role,
        )
    }

    /// Add `unit` to the callees, without looking for an equal one, and
    /// return its index. The generator must have callees ([`Self::outlined`]).
    pub(super) fn add_callee(&mut self, unit: Unit) -> u32 {
        let outlines = self.outlined.as_deref_mut().expect("callees");
        outlines.callees.push(Callee::Private(unit));
        outlines.roles.push(self.role.clone());
        (outlines.callees.len() - 1) as u32
    }

    /// Call the callee `index` ([`Self::add_callee`]).
    pub(super) fn call_callee(&mut self, index: u32) {
        self.b.emit(SIRInstruction::ExternCall {
            dst: None,
            func: celox_sir::extern_abi::NATIVE_KERNEL_CALL_TAG | (self.outline_base + index),
            args: Vec::new(),
        });
    }

    /// The callee `index` ([`Self::add_callee`]).
    pub(super) fn callee(&self, index: u32) -> &Unit {
        self.outlined.as_deref().expect("callees").callees[index as usize]
            .get(&self.program.sir.updates)
    }

    /// A copy of `unit` that sets bit 0 of `dirty_slot` immediately after
    /// each opaque host call that executes, so guarded calls that are not
    /// taken do not force a combinational settle.
    fn mark_dirty_after_opaque_calls(
        unit: &Unit,
        functions: &[celox_design::ExternFunction],
        dirty_slot: AbsoluteAddr,
    ) -> Unit {
        let mut unit = unit.clone();
        let mut next = unit
            .register_map
            .keys()
            .map(|register| register.0 + 1)
            .max()
            .unwrap_or(0);
        let mut registers = Vec::new();
        let dirty = stable(dirty_slot);
        for block in unit.blocks.values_mut() {
            let mut instructions = Vec::with_capacity(block.instructions.len());
            for inst in block.instructions.drain(..) {
                let opaque = makes_opaque_calls(&inst, functions);
                instructions.push(inst);
                if opaque {
                    let [previous, one, updated] = std::array::from_fn(|i| RegisterId(next + i));
                    next += 3;
                    registers.extend([previous, one, updated]);
                    instructions.extend([
                        SIRInstruction::Load(
                            previous,
                            dirty,
                            SIROffset::Static(0),
                            SCHEDULER_FLAG_WIDTH,
                        ),
                        SIRInstruction::Imm(one, SIRValue::new(1u8)),
                        SIRInstruction::Binary(updated, previous, BinaryOp::Or, one),
                        SIRInstruction::Store(
                            dirty,
                            SIROffset::Static(0),
                            SCHEDULER_FLAG_WIDTH,
                            updated,
                            Vec::new(),
                            Vec::new(),
                        ),
                    ]);
                }
            }
            block.instructions = instructions;
        }
        for register in registers {
            unit.register_map.insert(
                register,
                crate::ir::RegisterType::Bit {
                    width: SCHEDULER_FLAG_WIDTH,
                    signed: false,
                },
            );
        }
        unit
    }

    /// A copy of `unit` that sets the finish slot after every `$finish`
    /// record, and when `counts`, counts every record in the events slot.
    fn instrument(&self, unit: &Unit, counts: bool) -> Unit {
        Self::instrument_records(
            unit,
            self.finish_sites,
            self.slots,
            counts,
            self.observers.is_some(),
        )
    }

    /// [`Self::instrument`] of `unit`, for a scheduler of `slots` whose
    /// `$finish` records are `finish_sites`.
    pub(super) fn instrument_records(
        unit: &Unit,
        finish_sites: &HashSet<u32>,
        slots: &SchedulerSlots<AbsoluteAddr>,
        counts: bool,
        captures: bool,
    ) -> Unit {
        let mut unit = unit.clone();
        let mut next = unit
            .register_map
            .keys()
            .map(|register| register.0 + 1)
            .max()
            .unwrap_or(0);
        let mut registers = Vec::new();
        let mut wide = Vec::new();
        for block in unit.blocks.values_mut() {
            let mut instructions = Vec::with_capacity(block.instructions.len());
            for inst in block.instructions.drain(..) {
                let capture = match &inst {
                    SIRInstruction::CombCaptureEvent { site_id, .. } if captures => Some(*site_id),
                    _ => None,
                };
                let enabled = capture.map(|site| {
                    use celox_sir::native_memory::NativeMemoryOp as Memory;
                    let [header, pointer, offset, word, shift, shifted, mask, enabled] =
                        std::array::from_fn(|i| RegisterId(next + i));
                    next += 8;
                    wide.extend([header, pointer, offset, word, shift, shifted, mask, enabled]);
                    instructions.extend([
                        SIRInstruction::Imm(
                            header,
                            SIRValue::new(
                                celox_state_layout::STATE_HEADER_COMB_CAPTURE_ENABLED_ADDR_OFFSET
                                    as u64,
                            ),
                        ),
                        SIRInstruction::ExternCall {
                            dst: Some(pointer),
                            func: Memory::ReadState.function(),
                            args: vec![header],
                        },
                        SIRInstruction::Imm(offset, SIRValue::new(u64::from(site / 8) * 8)),
                        SIRInstruction::ExternCall {
                            dst: Some(word),
                            func: Memory::ReadIndirect.function(),
                            args: vec![pointer, offset],
                        },
                        SIRInstruction::Imm(shift, SIRValue::new(u64::from(site % 8) * 8)),
                        SIRInstruction::Binary(shifted, word, BinaryOp::Shr, shift),
                        SIRInstruction::Imm(mask, SIRValue::new(255u64)),
                        SIRInstruction::Binary(enabled, shifted, BinaryOp::And, mask),
                    ]);
                    enabled
                });
                let finish = matches!(&inst, SIRInstruction::RuntimeEvent { site_id, .. }
                    if finish_sites.contains(site_id))
                    || capture.is_some_and(|site| finish_sites.contains(&site));
                let record =
                    matches!(&inst, SIRInstruction::RuntimeEvent { .. }) || capture.is_some();
                instructions.push(inst);
                if counts && record {
                    let [count, one, sum] = std::array::from_fn(|index| RegisterId(next + index));
                    next += 3;
                    wide.extend([count, one, sum]);
                    let events = stable(slots.events);
                    instructions.extend([
                        SIRInstruction::Load(
                            count,
                            events,
                            SIROffset::Static(0),
                            SCHEDULER_TIME_WIDTH,
                        ),
                        SIRInstruction::Imm(one, SIRValue::new(1u64)),
                        SIRInstruction::Binary(sum, count, BinaryOp::Add, enabled.unwrap_or(one)),
                        SIRInstruction::Store(
                            events,
                            SIROffset::Static(0),
                            SCHEDULER_TIME_WIDTH,
                            sum,
                            Vec::new(),
                            Vec::new(),
                        ),
                    ]);
                }
                if finish {
                    let [one, previous, result] = std::array::from_fn(|i| RegisterId(next + i));
                    next += 3;
                    registers.extend([one, previous, result]);
                    instructions.push(match enabled {
                        Some(enabled) => {
                            SIRInstruction::Slice(one, enabled, 0, SCHEDULER_FLAG_WIDTH)
                        }
                        None => SIRInstruction::Imm(one, SIRValue::new(1u8)),
                    });
                    instructions.extend([
                        SIRInstruction::Load(
                            previous,
                            stable(slots.finish),
                            SIROffset::Static(0),
                            SCHEDULER_FLAG_WIDTH,
                        ),
                        SIRInstruction::Binary(result, previous, BinaryOp::Or, one),
                        SIRInstruction::Store(
                            stable(slots.finish),
                            SIROffset::Static(0),
                            SCHEDULER_FLAG_WIDTH,
                            result,
                            Vec::new(),
                            Vec::new(),
                        ),
                    ]);
                }
            }
            block.instructions = instructions;
        }
        for register in registers {
            unit.register_map.insert(
                register,
                crate::ir::RegisterType::Bit {
                    width: SCHEDULER_FLAG_WIDTH,
                    signed: false,
                },
            );
        }
        for register in wide {
            unit.register_map.insert(
                register,
                crate::ir::RegisterType::Bit {
                    width: SCHEDULER_TIME_WIDTH,
                    signed: false,
                },
            );
        }
        unit
    }
}

/// Whether `unit` is a pure RTL body that accesses at least one four-state
/// state object and has no captures or external DPI/function calls. Outlining
/// such units lets `CompiledScheduler` dispatch them through
/// `ExternFunctionTable`, enabling speculative two-state Tier 2 specialization
/// and zero-copy mid-slot deoptimization.
fn unit_is_pure_four_state_rtl(unit: &Unit, layout: &crate::backend::MemoryLayout) -> bool {
    let mut touches_4s = false;
    for block in unit.blocks.values() {
        for inst in &block.instructions {
            match inst {
                SIRInstruction::CombCaptureEvent { .. }
                | SIRInstruction::CombCaptureEnableIfChanged { .. }
                | SIRInstruction::Call { .. } => return false,
                SIRInstruction::ExternCall { func, .. } => {
                    if celox_sir::native_memory::NativeMemoryOp::decode(*func).is_none() {
                        return false;
                    }
                }
                SIRInstruction::Load(_, addr, ..) | SIRInstruction::Store(addr, ..) => {
                    if layout
                        .is_4states
                        .get(&addr.absolute_addr())
                        .copied()
                        .unwrap_or(false)
                    {
                        touches_4s = true;
                    }
                }
                SIRInstruction::Commit(src, dst, ..)
                    if layout
                        .is_4states
                        .get(&src.absolute_addr())
                        .copied()
                        .unwrap_or(false)
                        || layout
                            .is_4states
                            .get(&dst.absolute_addr())
                            .copied()
                            .unwrap_or(false) =>
                {
                    touches_4s = true;
                }
                _ => {}
            }
        }
    }
    touches_4s
}
