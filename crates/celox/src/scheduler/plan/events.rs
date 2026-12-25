//! The events of a design, what its units write and what observes it, and
//! the events host clocks drive.
use super::*;

impl<'a, 'units> PlanBuilder<'a, 'units> {
    /// The events of the design with the units of their domains, and the
    /// width of a mask of them.
    pub(super) fn events<'p>(
        &mut self,
        sir: &'p crate::ir::SirProgram,
        retain: fn(&'p [Unit]) -> Cow<'units, [Unit]>,
    ) -> Result<(), String> {
        let program = self.program;
        let slots = self.slots;
        let model = self.model;
        let topology = self.topology;
        let native_observers = self.native_observers;
        let shared = self.shared;
        let storage = home(shared);
        let addresses = crate::edge_plans::event_addresses(program);
        let event_bits = addresses.len().next_multiple_of(64).max(MIN_EVENT_BITS);
        // The masks of the edges and levels of a slot live in these slots,
        // which the frontend sized for the events it expected.
        for (name, slot) in [
            ("levels", slots.levels),
            ("settle_events", slots.settle_events),
            ("unknown_levels", slots.unknown_levels),
            ("exit_arg", slots.exit_arg),
        ] {
            if program.layout().widths.get(&slot).copied().unwrap_or(0) < event_bits {
                return Err(format!(
                    "the design has more events than its scheduler's {name} slot holds"
                ));
            }
        }
        let mut events = Vec::with_capacity(addresses.len());
        let mut event_storage: HashMap<AbsoluteAddr, Vec<usize>> = HashMap::default();
        let mut domains = HashMap::<_, Vec<_>>::default();
        for (key, update) in &sir.updates.events {
            domains
                .entry(topology.canonical(*key))
                .or_default()
                .push((key, update));
        }
        for &signal in &addresses {
            let (active, clock) = match model.kinds.get(&signal) {
                Some(DomainKind::ClockPosedge) => (1, true),
                Some(DomainKind::ClockNegedge) => (0, true),
                Some(DomainKind::ResetAsyncHigh) => (1, false),
                Some(DomainKind::ResetAsyncLow) => (0, false),
                Some(DomainKind::Other) | None if native_observers => (1, true),
                _ => return Err("an event is not a clock or reset edge".into()),
            };
            let domain = domains.get(&signal).into_iter().flatten();
            let units = |entry| -> Result<Option<Cow<'units, [Unit]>>, String> {
                if native_observers {
                    // Match NativeBackend::compile_ff_group exactly: aliases
                    // bind the first kernel of their canonical domain. The
                    // frontend may clone that kernel under several aliases;
                    // concatenating those copies would execute it repeatedly.
                    return Ok(domain
                        .clone()
                        .find_map(|(_, update)| update.entry(entry))
                        .map(|v| retain(v)));
                }
                let aliased = domain.clone().any(|(key, update)| {
                    **key != signal && update.entry(entry).is_some_and(|units| !units.is_empty())
                });
                if aliased {
                    return Err("an event domain has no separate units".into());
                }
                Ok(sir.updates.at(&signal, entry).map(|v| retain(v)))
            };
            let eval_only = units(celox_sir::UpdateEntry::Sample)?;
            let apply = units(celox_sir::UpdateEntry::Publish)?;
            // An event no RTL process waits for, such as a TB clock that
            // only paces initial processes, has an empty domain.
            let eval_apply = match units(celox_sir::UpdateEntry::Transition)? {
                Some(units) => units,
                None if eval_only.is_none() && apply.is_none() => Cow::default(),
                None => return Err("an event domain has no separate units".into()),
            };
            // Nothing to evaluate is also nothing to apply.
            let (eval_only, apply) = if eval_apply.is_empty() {
                (
                    Some(eval_only.unwrap_or_default()),
                    Some(apply.unwrap_or_default()),
                )
            } else {
                (eval_only, apply)
            };
            let event = Event {
                canonical: signal,
                signal,
                width: *program
                    .layout()
                    .widths
                    .get(&signal)
                    .ok_or("an event signal has no storage")?,
                active,
                any_settled: matches!(model.kinds.get(&signal), Some(DomainKind::Other) | None),
                clock,
                eval_apply,
                active_commit: model.active_commits.contains(&signal),
                cascaded: topology.cascaded_events.contains(&signal),
                aliases: None,
                eval_only,
                apply,
            };
            let same_signal = event_storage.entry(storage(signal)).or_default();
            if !native_observers && !same_signal.is_empty() {
                return Err("two events share a signal".into());
            }
            same_signal.push(events.len());
            events.push(event);
        }
        self.found.addresses = addresses;
        self.found.event_bits = event_bits;
        self.found.events = events;
        self.found.event_storage = event_storage;
        Ok(())
    }

    /// Redirect pure 1-bit identity event copies (such as the hidden opposite-edge
    /// copy `clk@negedge = clk` emitted by the SystemVerilog frontend) to sense
    /// their source signal directly.
    ///
    /// Leaving such a copy in combinational logic puts its source clock into
    /// `settle_reads` and marks the copy as a combinationally derived/gated clock,
    /// forcing wave scheduling and redundant full settles on every clock edge.
    /// Redirected copies are never read as data by any RTL, process, waiter, or
    /// observer, and their storage is synchronized back on exit and before host
    /// slot observers.
    pub(super) fn identity_event_copies(&mut self) {
        let program = self.program;
        let schema = self.schema;
        let model = self.model;
        let topology = self.topology;
        let sir = self.sir;
        let shared = self.shared;
        let layout = program.layout();
        let storage = home(shared);

        if schema
            .scheduler
            .as_ref()
            .is_some_and(|scheduler| scheduler.update_points)
            || layout
                .widths
                .get(&self.slots.defer_limit_settle)
                .copied()
                .unwrap_or(0)
                < EVENT_COPY_SYNCED_BIT + SCHEDULER_FLAG_WIDTH
        {
            return;
        }
        if sir
            .updates
            .observe
            .iter()
            .any(|unit| opaque_in_settle(unit, &schema.extern_functions))
        {
            return;
        }

        let has_non_isolated_extern = schema
            .extern_functions
            .iter()
            .any(|f| !f.isolated && f.name != crate::simulator::native_io::SYMBOL);

        // Anything read or written outside `updates.observe` cannot be treated
        // as an unread combinational identity copy.
        let mut external_used: HashSet<AbsoluteAddr> = HashSet::default();
        for phase in [
            celox_sir::UpdateEntry::Transition,
            celox_sir::UpdateEntry::Sample,
            celox_sir::UpdateEntry::Publish,
        ] {
            for unit in sir.updates.groups(phase).flat_map(|(_, units)| units) {
                for inst in instructions(unit) {
                    external_used.extend(read_storage(inst).map(|a| storage(a.absolute_addr())));
                    external_used.extend(written_storage(inst).map(|a| storage(a.absolute_addr())));
                }
            }
        }
        for (unit, process) in sir.processes.iter().zip(&schema.processes) {
            if matches!(
                process.kind,
                celox_design::ProcessKind::Initializer | celox_design::ProcessKind::Final
            ) {
                continue;
            }
            for inst in instructions(unit) {
                external_used.extend(read_storage(inst).map(|a| storage(a.absolute_addr())));
                external_used.extend(written_storage(inst).map(|a| storage(a.absolute_addr())));
            }
        }
        let mut nba_written_homes: HashSet<AbsoluteAddr> = HashSet::default();
        for process in &model.processes {
            nba_written_homes.extend(process.nbas.iter().map(|site| storage(site.target)));
        }
        nba_written_homes.extend(schema.nba_sites.iter().map(|site| storage(site.target)));
        external_used.extend(nba_written_homes.iter().copied());
        let sample_written_homes: HashSet<AbsoluteAddr> = sir
            .updates
            .groups(celox_sir::UpdateEntry::Sample)
            .flat_map(|(_, units)| units)
            .flat_map(instructions)
            .flat_map(written_storage)
            .filter(|target| target.region == STABLE_REGION)
            .map(|target| storage(target.absolute_addr()))
            .collect();

        // Count how many non-initializer processes write each home. A signal
        // written by multiple processes in the same pass (or by an NBA) can
        // pulse twice before a combinational settle, which a separate copy
        // only observes after the settle in the reference loop.
        let mut process_writers: HashMap<AbsoluteAddr, usize> = HashMap::default();
        for (unit, process) in sir.processes.iter().zip(&schema.processes) {
            if matches!(
                process.kind,
                celox_design::ProcessKind::Initializer | celox_design::ProcessKind::Final
            ) {
                continue;
            }
            let mut written_here = HashSet::default();
            for inst in instructions(unit) {
                for target in written_storage(inst) {
                    written_here.insert(storage(target.absolute_addr()));
                }
            }
            for home in written_here {
                *process_writers.entry(home).or_default() += 1;
            }
        }
        external_used.extend(
            schema
                .wait_sites
                .iter()
                .flat_map(celox_design::WaitSite::reads)
                .map(storage),
        );
        external_used.extend(model.probes.iter().map(|(source, _)| storage(source.id)));
        external_used.extend(model.counted.iter().flat_map(|counted| {
            std::iter::once(storage(counted.signal))
                .chain(counted.counters().map(|(_, addr)| storage(addr)))
        }));
        for observer in &schema.comb_observers {
            external_used.extend(observer.written_inputs.iter().map(|&a| storage(a)));
            external_used.extend(observer.sensitivity.iter().map(|a| storage(a.id)));
            external_used.extend(observer.occurrence_counters.iter().map(|&a| storage(a)));
        }
        for &(source, copy) in &schema.sample_shadows {
            external_used.insert(storage(source));
            external_used.insert(storage(copy));
        }
        external_used.extend(schema.time_slots.iter().map(|&a| storage(a)));
        if program.runtime.testbench.is_some() {
            external_used.extend(schema.testbench_read_roots.iter().map(|&a| storage(a)));
        }
        external_used.extend(schema.watches.iter().map(|w| storage(w.signal)));
        external_used.extend(
            schema
                .occurrence_probes
                .iter()
                .flat_map(|(source, counter)| [storage(source.id), storage(*counter)]),
        );

        let addresses = &self.found.addresses;
        let internal_trigger = |trigger: &celox_design::TriggerIdWithKind| {
            addresses
                .get(trigger.id)
                .is_some_and(|signal| model.kinds.get(signal) == Some(&trigger.kind))
        };

        // Pre-partition SLT topology already proves unconditional `copy = src`
        // via `GateOp::Source`, even when settle partitioning wraps the store
        // in a partition-flag guard.
        let mut gate_identity: HashMap<AbsoluteAddr, AbsoluteAddr> = HashMap::default();
        for (&source, clocks) in &topology.combinational_derived {
            for clock in clocks {
                if clock.gate.as_deref() == Some(&[celox_design::GateOp::Source]) {
                    gate_identity.insert(topology.canonical(clock.clock), source);
                }
            }
        }

        struct CombWrite {
            unit: usize,
            block: celox_sir::BlockId,
            inst: usize,
            identity: Option<(AbsoluteAddr, usize)>,
            unconditional: bool,
        }

        let mut comb_reads: HashSet<AbsoluteAddr> = HashSet::default();
        let mut comb_writes: HashMap<AbsoluteAddr, Vec<CombWrite>> = HashMap::default();

        for (u_idx, unit) in sir.updates.observe.iter().enumerate() {
            let has_error = unit
                .blocks
                .values()
                .any(|block| matches!(block.terminator, SIRTerminator::Error(_)));
            let unconditional_blocks: HashSet<celox_sir::BlockId> = if has_error {
                HashSet::default()
            } else if unit.blocks.len() == 1 {
                std::iter::once(unit.entry_block_id).collect()
            } else if let Ok(cfg) = celox_sir::cfg::SirCfg::analyze_forward(unit) {
                let returns: Vec<_> = unit
                    .blocks
                    .values()
                    .filter(|block| matches!(block.terminator, SIRTerminator::Return))
                    .map(|block| block.id)
                    .collect();
                if returns.is_empty() {
                    HashSet::default()
                } else {
                    unit.blocks
                        .keys()
                        .copied()
                        .filter(|&block| returns.iter().all(|&ret| cfg.dominates(block, ret)))
                        .collect()
                }
            } else {
                HashSet::default()
            };

            for block in unit.blocks.values() {
                let unconditional = unconditional_blocks.contains(&block.id);
                let mut loads_1bit: HashMap<RegisterId, (AbsoluteAddr, usize)> = HashMap::default();
                for (inst_idx, inst) in block.instructions.iter().enumerate() {
                    comb_reads.extend(read_storage(inst).map(|a| storage(a.absolute_addr())));
                    match inst {
                        SIRInstruction::Load(dst, addr, SIROffset::Static(0), 1)
                            if addr.region == STABLE_REGION =>
                        {
                            let src = addr.absolute_addr();
                            if layout.widths.get(&src) == Some(&1)
                                && !layout.unpacked_arrays.contains_key(&src)
                            {
                                loads_1bit.insert(*dst, (src, inst_idx));
                            }
                        }
                        SIRInstruction::Slice(dst, src, 0, 1) => {
                            if let Some(&info) = loads_1bit.get(src) {
                                loads_1bit.insert(*dst, info);
                            }
                        }
                        SIRInstruction::Store(
                            dst,
                            SIROffset::Static(0),
                            1,
                            val,
                            triggers,
                            capture_sites,
                        ) if dst.region == STABLE_REGION => {
                            let target = storage(dst.absolute_addr());
                            let identity = (capture_sites.is_empty()
                                && triggers.iter().all(internal_trigger))
                            .then(|| loads_1bit.get(val).copied())
                            .flatten();
                            comb_writes.entry(target).or_default().push(CombWrite {
                                unit: u_idx,
                                block: block.id,
                                inst: inst_idx,
                                identity,
                                unconditional,
                            });
                        }
                        SIRInstruction::Commit(src, dst, SIROffset::Static(0), 1, triggers)
                            if src.region == STABLE_REGION && dst.region == STABLE_REGION =>
                        {
                            let target = storage(dst.absolute_addr());
                            let source = src.absolute_addr();
                            let identity = (triggers.iter().all(internal_trigger)
                                && layout.widths.get(&source) == Some(&1)
                                && !layout.unpacked_arrays.contains_key(&source))
                            .then_some((source, inst_idx));
                            comb_writes.entry(target).or_default().push(CombWrite {
                                unit: u_idx,
                                block: block.id,
                                inst: inst_idx,
                                identity,
                                unconditional,
                            });
                        }
                        _ => {
                            for target in written_storage(inst) {
                                comb_writes
                                    .entry(storage(target.absolute_addr()))
                                    .or_default()
                                    .push(CombWrite {
                                        unit: u_idx,
                                        block: block.id,
                                        inst: inst_idx,
                                        identity: None,
                                        unconditional: false,
                                    });
                            }
                        }
                    }
                }
            }
        }

        let same_state_kind = |a: AbsoluteAddr, b: AbsoluteAddr| {
            !layout.four_state
                || layout.is_4states.get(&a).copied().unwrap_or(true)
                    == layout.is_4states.get(&b).copied().unwrap_or(true)
        };
        let partitioned = schema.settle_partitions.is_some();

        let mut direct_source: HashMap<usize, AbsoluteAddr> = HashMap::default();
        let mut copy_store_sites: HashMap<usize, Vec<(usize, celox_sir::BlockId, usize)>> =
            HashMap::default();

        for (index, event) in self.found.events.iter().enumerate() {
            let copy = event.canonical;
            let copy_home = storage(copy);
            let skip_reason = if event.width != 1 {
                Some("width")
            } else if layout.unpacked_arrays.contains_key(&copy) {
                Some("unpacked")
            } else if external_used.contains(&copy_home) {
                Some("external_used")
            } else if comb_reads.contains(&copy_home) {
                Some("comb_reads")
            } else if has_non_isolated_extern && !program.get_path(&copy).contains('@') {
                Some("extern")
            } else {
                None
            };
            if let Some(reason) = skip_reason {
                tracing::trace!(target: "celox::scheduler", event = %program.get_path(&copy), reason, "identity event copy skipped");
                continue;
            }
            let Some(writes) = comb_writes.get(&copy_home) else {
                tracing::trace!(target: "celox::scheduler", event = %program.get_path(&copy), "identity event copy skipped: no comb writes");
                continue;
            };
            if writes.is_empty() {
                continue;
            }
            let mut src_candidate: Option<AbsoluteAddr> = None;
            let mut valid = true;
            let mut any_unconditional = false;
            let mut fail_reason = "";
            for write in writes {
                let Some((src, load_inst)) = write.identity else {
                    valid = false;
                    fail_reason = "not_identity";
                    break;
                };
                let src_home = storage(src);
                if src_home == copy_home
                    || !same_state_kind(copy, src)
                    || nba_written_homes.contains(&src_home)
                    || sample_written_homes.contains(&src_home)
                    || process_writers.get(&src_home).copied().unwrap_or(0) > 1
                {
                    valid = false;
                    fail_reason = "ineligible_src";
                    break;
                }
                if let Some(prev) = src_candidate {
                    if storage(prev) != src_home {
                        valid = false;
                        fail_reason = "multi_src";
                        break;
                    }
                } else {
                    src_candidate = Some(src);
                }
                // Ensure `src` is not overwritten after the load that copied it.
                if let Some(src_writes) = comb_writes.get(&src_home)
                    && !src_writes.iter().all(|w| {
                        w.unit < write.unit
                            || (w.unit == write.unit
                                && w.block == write.block
                                && w.inst < load_inst)
                    })
                {
                    valid = false;
                    fail_reason = "src_written_after";
                    break;
                }
                any_unconditional |= write.unconditional;
            }
            let Some(src) = src_candidate.filter(|_| valid) else {
                tracing::trace!(target: "celox::scheduler", event = %program.get_path(&copy), reason = fail_reason, "identity event copy rejected");
                continue;
            };
            let proven_unconditional = any_unconditional
                || (partitioned
                    && gate_identity
                        .get(&copy)
                        .is_some_and(|&gate_src| storage(gate_src) == storage(src)));
            if !proven_unconditional {
                tracing::trace!(target: "celox::scheduler", event = %program.get_path(&copy), "identity event copy rejected: conditional");
                continue;
            }
            tracing::debug!(target: "celox::scheduler", event = %program.get_path(&copy), source = %program.get_path(&src), "identity event copy matched");
            direct_source.insert(index, src);
            copy_store_sites.insert(
                index,
                writes.iter().map(|w| (w.unit, w.block, w.inst)).collect(),
            );
        }

        if direct_source.is_empty() {
            return;
        }

        // Resolve transitive copy chains, guarding against cycles.
        let copy_by_home: HashMap<AbsoluteAddr, usize> = direct_source
            .keys()
            .map(|&idx| (storage(self.found.events[idx].canonical), idx))
            .collect();
        let mut resolved: Vec<(usize, AbsoluteAddr, AbsoluteAddr)> = Vec::new();
        for (&index, &initial_src) in &direct_source {
            let copy = self.found.events[index].canonical;
            let mut current = initial_src;
            let mut visited = HashSet::default();
            visited.insert(storage(copy));
            let mut cyclic = false;
            while let Some(&next_idx) = copy_by_home.get(&storage(current)) {
                let next_src = direct_source[&next_idx];
                if !visited.insert(storage(current)) {
                    cyclic = true;
                    break;
                }
                current = next_src;
            }
            if !cyclic && storage(current) != storage(copy) {
                resolved.push((index, copy, current));
            }
        }
        resolved.sort_unstable_by_key(|&(index, _, _)| index);

        for (index, copy, src) in resolved {
            let old_home = storage(copy);
            let new_home = storage(src);
            self.found.events[index].signal = src;
            if let Some(entries) = self.found.event_storage.get_mut(&old_home) {
                entries.retain(|&e| e != index);
                if entries.is_empty() {
                    self.found.event_storage.remove(&old_home);
                }
            }
            let target = self.found.event_storage.entry(new_home).or_default();
            if !target.contains(&index) {
                target.push(index);
                target.sort_unstable();
            }
            self.found.event_copy_syncs.push((index, copy, src));
            if gate_identity.contains_key(&copy) {
                self.found.event_copy_level_syncs.push((index, copy));
            }
            self.found.redirected_copies.insert(copy);
            if let Some(sites) = copy_store_sites.remove(&index) {
                self.found.ignored_copy_stores.extend(sites);
            }
        }
    }

    /// What the units write, and what observes a blocking result before the
    /// NBA region: the waits and their combinational inputs, the occurrence
    /// counters, the events and stateful combinational logic. Returns the
    /// slicer of combinational logic when a wait reads anything.
    pub(super) fn observers<'s, F: FnOnce() -> CombSlicer<'a>>(
        &mut self,
        comb_slicer: &'s mut Slicer<'a, F>,
    ) -> Option<&'s CombSlicer<'a>> {
        let schema = self.schema;
        let model = self.model;
        let topology = self.topology;
        let sir = self.sir;
        let shared = self.shared;
        let events = &self.found.events;
        let storage = home(shared);
        let written = written_events(&self.found.event_storage, storage);
        let stores = unit_stores(storage);
        let rtl_units = || rtl_units_of(sir);
        // The events RTL logic drives: clocks derived from the events the
        // scheduler's slots change, and only those (checked below).
        let rtl_written: BTreeSet<usize> = rtl_units().flat_map(written).collect();
        let rtl_stores: HashSet<AbsoluteAddr> = rtl_units().flat_map(stores).collect();
        let opaque_comb = sir
            .updates
            .observe
            .iter()
            .any(|unit| opaque_in_settle(unit, &schema.extern_functions));
        let kernel_stores: Vec<HashSet<AbsoluteAddr>> = sir
            .processes
            .iter()
            .take(schema.processes.len())
            .map(stores)
            .collect();
        let control_slots: HashSet<_> = schema
            .processes
            .iter()
            .flat_map(|process| process.iter())
            .copied()
            .map(storage)
            .collect();
        let wait_reads: Vec<_> = schema
            .wait_sites
            .iter()
            .flat_map(celox_design::WaitSite::reads)
            .collect();
        let waited: HashSet<AbsoluteAddr> = wait_reads.iter().map(|s| storage(*s)).collect();
        // Storage whose changes bump an occurrence counter: the reference
        // counts the nonblocking updates it publishes into it, which the
        // scheduler's publication does not.
        let probed: HashSet<AbsoluteAddr> = model
            .probes
            .iter()
            .map(|(source, _)| storage(source.id))
            .chain(model.counted.iter().map(|counted| storage(counted.signal)))
            .collect();
        // Blocking results need an intermediate Active-region settle when
        // they can wake a process, move a clock, or feed stateful combinational
        // logic before NBA publication.
        // Otherwise the existing evaluate/apply sequence has the same visible
        // ordering: processes run first, blocking results become stable during
        // evaluation, and nonblocking results publish afterward (LRM 4.5).
        let mut active_observers: HashSet<AbsoluteAddr> = waited
            .iter()
            .chain(&probed)
            .copied()
            .chain(events.iter().map(|event| storage(event.signal)))
            .collect();
        let redirected_copies = &self.found.redirected_copies;
        let comb_events: Vec<AbsoluteAddr> = if sir
            .updates
            .retained
            .as_ref()
            .is_none_or(|targets| !targets.is_empty())
        {
            Vec::new()
        } else {
            let comb_written: HashSet<AbsoluteAddr> =
                sir.updates.observe.iter().flat_map(stores).collect();
            rtl_written
                .iter()
                .map(|&index| events[index].signal)
                .filter(|signal| {
                    !redirected_copies.contains(signal) && comb_written.contains(&storage(*signal))
                })
                .collect()
        };
        let slicer = if wait_reads.is_empty() && comb_events.is_empty() {
            None
        } else {
            Some(comb_slicer.get())
        };
        let wait_slicer = if wait_reads.is_empty() { None } else { slicer };
        let observed_inputs = wait_slicer
            .as_ref()
            .map(|slicer| slicer.input_signals(wait_reads.iter().copied()))
            .unwrap_or_default();
        active_observers.extend(observed_inputs.into_iter().map(storage));
        // An external call's state dependencies cannot be recovered from SIR
        // loads. Preserve every blocking publication before NBA when the
        // combinational observer cone contains such a call.
        if opaque_comb {
            active_observers.extend(rtl_stores.iter().copied());
        }
        // A stateful combinational consumer can retain an intermediate
        // blocking result even when no waiter or clock reads it. Include all
        // combinational inputs so indirect cones are covered too. Missing
        // statefulness metadata is conservative for the same reason.
        if sir
            .updates
            .retained
            .as_ref()
            .is_none_or(|targets| !targets.is_empty())
        {
            active_observers.extend(sir.updates.observe.iter().flat_map(loads).map(storage));
        } else if !comb_events.is_empty() {
            // Any event signal computed by combinational logic (including
            // orphan clocks and FF-derived combinational clocks absent from
            // `topology.combinational_derived`) can observe an Active-region
            // blocking write through its combinational cone.
            active_observers.extend(
                slicer
                    .expect("slicer built for comb_events")
                    .input_signals(comb_events)
                    .into_iter()
                    .map(storage),
            );
        }
        let mut unknown_gate = false;
        let redirected_copies = &self.found.redirected_copies;
        for clock in topology.combinational_derived.values().flatten() {
            if redirected_copies.contains(&topology.canonical(clock.clock)) {
                continue;
            }
            match &clock.gate {
                Some(gate) => active_observers.extend(gate.iter().filter_map(|op| match op {
                    celox_design::GateOp::Load { address, .. } => Some(storage(*address)),
                    _ => None,
                })),
                None => match &clock.inputs {
                    Some(inputs) => active_observers.extend(inputs.iter().copied().map(storage)),
                    None => unknown_gate = true,
                },
            }
        }
        let active_commits: HashSet<usize> = events
            .iter()
            .enumerate()
            .filter(|(_, event)| model.active_commits.contains(&event.canonical))
            .filter(|(_, event)| {
                // A container operation of the heap reaches the design only
                // through the handle the unit stores, as the testbench memory
                // `bit [7:0] mem [bit [31:0]]` a negedge process writes does.
                unknown_gate
                    || event.eval_only.as_ref().is_none_or(|units| {
                        units.iter().any(|unit| {
                            let constants = unit_constants(unit);
                            instructions(unit).any(|inst| {
                                (makes_opaque_calls(inst, &schema.extern_functions)
                                    && !container_value_call(inst, &constants))
                                    || written_storage(inst).any(|target| {
                                        target.region == STABLE_REGION
                                            && active_observers
                                                .contains(&storage(target.absolute_addr()))
                                    })
                            })
                        })
                    })
            })
            .map(|(index, _)| index)
            .collect();
        self.found.rtl_written = rtl_written;
        self.found.rtl_stores = rtl_stores;
        self.found.kernel_stores = kernel_stores;
        self.found.control_slots = control_slots;
        self.found.waited = waited;
        self.found.probed = probed;
        self.found.active_observers = active_observers;
        self.found.active_commits = active_commits;
        wait_slicer
    }

    /// The events a host periodic clock may drive in the slots: the clocks,
    /// and the resets of a compiled testbench, that no design code writes.
    /// An input only waiting processes sense is none of them when other
    /// events derive from it.
    pub(super) fn host_clocks(&mut self) -> Result<(), String> {
        let program = self.program;
        let slots = self.slots;
        let schema = self.schema;
        let model = self.model;
        let topology = self.topology;
        let shared = self.shared;
        let events = &self.found.events;
        let rtl_stores = &self.found.rtl_stores;
        let kernel_stores = &self.found.kernel_stores;
        let storage = home(shared);
        let mut nba_targets: HashMap<AbsoluteAddr, usize> = HashMap::default();
        for process in &model.processes {
            for site in &process.nbas {
                *nba_targets.entry(storage(site.target)).or_default() += 1;
            }
        }
        self.found.nba_targets = nba_targets;
        let nba_targets = &self.found.nba_targets;
        // Storage no design code writes: only the host changes it, by
        // writes between runs or by a periodic clock at the start of a slot.
        // Clock slots go to the clock events among it: each costs the unit
        // its domains' code even when no clock runs, and the host drives
        // asynchronous resets by writes.
        let undriven = undriven_storage(schema, rtl_stores, kernel_stores, nba_targets);
        // A slot makes the events that derive from its event combinationally,
        // which a run otherwise holds stable, cost every slot their waves.
        let redirected_copies = &self.found.redirected_copies;
        let source_of_events = |signal: &AbsoluteAddr| {
            topology
                .combinational_derived
                .get(signal)
                .is_some_and(|derived| {
                    derived
                        .iter()
                        .any(|clock| !redirected_copies.contains(&topology.canonical(clock.clock)))
                })
        };
        // The resets a compiled testbench writes: its unit applies those
        // writes as edges of their slots, with its clocks'. A reset other
        // events derive from combinationally keeps its writes in the host.
        let testbench_resets: HashSet<AbsoluteAddr> = program
            .runtime
            .testbench
            .iter()
            .flat_map(|tb| tb.statements())
            .flat_map(testbench_resets)
            .filter(|reset| !source_of_events(reset))
            .map(storage)
            .collect();
        // An event only waiting processes sense is whatever the design
        // waits for, as often a reset or an enable as a clock, and it has
        // no domain a slot would run. With events deriving from it, it too
        // stays in the host: a clock on it runs from the queue, and the
        // events deriving from it stay as stable as they were before a
        // process waited for it.
        let waited: HashSet<AbsoluteAddr> = host_inputs::signals(schema)
            .into_iter()
            .map(|term| topology.canonical(term))
            .collect();
        let waited_source = |event: &Event| {
            event.eval_apply.is_empty()
                && event.eval_only.as_deref().is_none_or(<[_]>::is_empty)
                && event.apply.as_deref().is_none_or(<[_]>::is_empty)
                && waited.contains(&event.signal)
                && source_of_events(&event.signal)
        };
        let mut clocks: Vec<usize> = events
            .iter()
            .enumerate()
            .filter(|(_, event)| {
                ((event.clock && !waited_source(event))
                    || testbench_resets.contains(&storage(event.signal)))
                    && event.width == 1
                    && undriven(storage(event.signal))
            })
            .map(|(index, _)| index)
            .collect();
        // Include any redirected identity copy whose source shares storage
        // with a host clock (e.g. a reset domain sharing a host-clocked signal)
        // so `apply_host_clocks` judges its edges alongside the source.
        if !redirected_copies.is_empty() && !clocks.is_empty() {
            let clock_homes: HashSet<AbsoluteAddr> = clocks
                .iter()
                .map(|&index| storage(events[index].signal))
                .collect();
            for (index, event) in events.iter().enumerate() {
                if redirected_copies.contains(&event.canonical)
                    && clock_homes.contains(&storage(event.signal))
                    && !clocks.contains(&index)
                {
                    clocks.push(index);
                }
            }
            clocks.sort_unstable();
        }
        if clocks.len() > program.layout().widths[&slots.clock_armed]
            || clocks.len() > program.layout().widths[&slots.clock_value]
            || clocks.len() > program.layout().widths[&slots.clock_next] / SCHEDULER_TIME_WIDTH
            || clocks.len() > program.layout().widths[&slots.clock_period] / SCHEDULER_TIME_WIDTH
        {
            return Err("the compiled host clock slots have insufficient storage".into());
        }

        // Only a host clock write in slot_start can inline these aliases.
        // Extraction scans the combinational CFG, so wait until we know
        // which events can be host clocks and skip singleton roots.
        if self.wiring_clocks && !clocks.is_empty() {
            let roots: HashSet<_> = program
                .design
                .events
                .aliases
                .iter()
                .filter_map(|(&alias, &root)| (alias != root).then_some(root))
                .collect();
            for &index in &clocks {
                let event = &mut self.found.events[index];
                if roots.contains(&event.canonical) {
                    event.aliases = crate::clock_aliases::extract(program, event.canonical);
                }
            }
        }
        self.found.clocks = clocks;
        Ok(())
    }
}
