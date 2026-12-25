//! Building the [`Plan`] of a design: which kernels and events the compiled
//! scheduler runs, and how its slots settle and order their domains.
mod events;
mod kernels;
mod ordering;
mod settles;
#[cfg(test)]
mod tests;

use super::*;

/// The combinational slicer of a plan, built when a phase first needs it.
struct Slicer<'a, F> {
    make: Option<F>,
    built: Option<CombSlicer<'a>>,
}

impl<'a, F: FnOnce() -> CombSlicer<'a>> Slicer<'a, F> {
    fn new(make: F) -> Self {
        Self {
            make: Some(make),
            built: None,
        }
    }

    /// The slicer, built on the first call.
    fn get(&mut self) -> &CombSlicer<'a> {
        let make = &mut self.make;
        self.built
            .get_or_insert_with(|| make.take().expect("the slicer is built once")())
    }
}

/// The state [`Plan::new`] builds a plan in: the design, and what the phases
/// found of it so far. The phases run in the order `Plan::new` calls them.
struct PlanBuilder<'a, 'units> {
    program: &'a LaidOutProgram,
    slots: &'a SchedulerSlots<AbsoluteAddr>,
    wiring_clocks: bool,
    schema: &'a celox_design::RuntimeSchema<AbsoluteAddr>,
    model: &'a ScheduleModel<AbsoluteAddr>,
    topology: &'a celox_design::EventTopology<AbsoluteAddr>,
    sir: &'a crate::ir::SirProgram,
    /// Whether the unit can observe combinational processes natively.
    native_observers: bool,
    /// See `LaidOutProgram::shared_storage`.
    shared: &'a HashMap<AbsoluteAddr, AbsoluteAddr>,
    found: Found<'units>,
}

/// What the phases of a [`PlanBuilder`] found; each field is empty until its
/// phase ran.
#[derive(Default)]
struct Found<'units> {
    /// The event signals, in event order.
    addresses: Vec<AbsoluteAddr>,
    /// See [`Plan::event_bits`].
    event_bits: usize,
    /// See [`Plan::events`].
    events: Vec<Event<'units>>,
    /// The events of each home an event signal has.
    event_storage: HashMap<AbsoluteAddr, Vec<usize>>,
    /// Pure identity event copies redirected to sense their source directly:
    /// `(event_index, copy, source)` triples synced back on scheduler exits
    /// and host observers.
    event_copy_syncs: Vec<(usize, AbsoluteAddr, AbsoluteAddr)>,
    /// `(event_index, source)` pairs for redirected identity copies that
    /// originate from `topology.combinational_derived`.
    event_copy_level_syncs: Vec<(usize, AbsoluteAddr)>,
    /// Canonical addresses of redirected identity event copies.
    redirected_copies: HashSet<AbsoluteAddr>,
    /// Combinational `(unit_index, block_id, inst_index)` stores that only
    /// materialize redirected identity event copies.
    ignored_copy_stores: HashSet<(usize, celox_sir::BlockId, usize)>,
    /// The events RTL logic drives.
    rtl_written: BTreeSet<usize>,
    /// The storage RTL logic writes.
    rtl_stores: HashSet<AbsoluteAddr>,
    /// The storage each process kernel writes.
    kernel_stores: Vec<HashSet<AbsoluteAddr>>,
    /// The control slots of the process kernels.
    control_slots: HashSet<AbsoluteAddr>,
    /// The storage the wait sites read.
    waited: HashSet<AbsoluteAddr>,
    /// Storage whose changes bump an occurrence counter.
    probed: HashSet<AbsoluteAddr>,
    /// Storage a blocking result must reach before NBA publication: what can
    /// wake a process, move a clock or feed stateful combinational logic.
    active_observers: HashSet<AbsoluteAddr>,
    /// The events whose domains commit such results in the Active region.
    active_commits: HashSet<usize>,
    /// How many nonblocking sites target each storage.
    nba_targets: HashMap<AbsoluteAddr, usize>,
    /// See [`Plan::clocks`].
    clocks: Vec<usize>,
    /// See [`Plan::service_function`].
    service_function: Option<u32>,
    /// Whether the unit can run ordered waves through the native services.
    ordered_available: bool,
    /// See [`Plan::nba_processes`].
    nba_processes: HashSet<usize>,
    /// The kernels that return at loop checkpoints.
    yielding: HashSet<usize>,
    /// See [`Plan::service_processes`].
    service_processes: HashSet<usize>,
    /// See [`Plan::kernels`].
    kernels: Vec<Option<Kernel>>,
    /// See [`Plan::fallback`].
    fallback: Vec<Option<String>>,
    /// How many kernels that only delay write each storage.
    delay_writers: HashMap<AbsoluteAddr, usize>,
    /// Storage the other kernels write, waiting ones included.
    other_stores: HashSet<AbsoluteAddr>,
    /// Whether RTL logic or a kernel the scheduler may run makes host calls.
    opaque_dependencies: bool,
    /// Whether a waiting or host-service kernel writes an event signal.
    event_writing_waits: bool,
    /// See [`Plan::inactive`].
    inactive: Vec<(usize, AbsoluteAddr)>,
    /// See [`Plan::cyclic`].
    cyclic: bool,
    /// See [`Plan::finish_sites`].
    finish_sites: HashSet<u32>,
    /// Whether combinational logic has effects of its own.
    effects: bool,
    /// See [`Plan::settle_reads`].
    settle_reads: Option<HashSet<AbsoluteAddr>>,
    /// The storage combinational logic writes.
    comb_stores: HashSet<AbsoluteAddr>,
    /// The sensitivity signals and occurrence counters among it, which stay eager.
    watched_comb: HashSet<AbsoluteAddr>,
    /// The storage a settle reads from the one before (see [`retained_storage`]).
    retained: HashSet<AbsoluteAddr>,
    /// The size of the eager part of the settle that was considered.
    eager_candidate_instructions: Option<usize>,
    /// See [`Plan::lazy`].
    lazy: Option<Lazy>,
    /// Why deferred settles (`lazy`) were not enabled, if inactive.
    lazy_disabled_reason: Option<&'static str>,
    /// See [`Plan::edged`].
    edged: Vec<usize>,
    /// The event of each event signal.
    index_of: HashMap<AbsoluteAddr, usize>,
    /// See [`Plan::derived`].
    derived: BTreeSet<usize>,
    /// Whether the slots need ordered waves (see [`Plan::ordered`]).
    needs_ordered: bool,
    /// Structured reasons why ordered waves were selected, if any.
    ordered_reasons: Vec<String>,
    /// The storage the domains, the kernels and nonblocking sites write.
    scheduled_stores: HashSet<AbsoluteAddr>,
    /// The events RTL logic drives that cannot change in a compiled run.
    stable_host_events: BTreeSet<usize>,
    /// The events RTL logic drives from constants alone (zero external inputs).
    constant_events: BTreeSet<usize>,
    /// The events RTL logic drives that no clock derivation covers.
    unhandled_rtl_events: Vec<usize>,
}

/// The units of RTL logic: combinational logic and the domains of the events.
fn rtl_units_of(sir: &crate::ir::SirProgram) -> impl Iterator<Item = &Unit> {
    sir.updates
        .observe
        .iter()
        .chain(
            sir.updates
                .groups(celox_sir::UpdateEntry::Transition)
                .flat_map(|(_, units)| units),
        )
        .chain(
            sir.updates
                .groups(celox_sir::UpdateEntry::Sample)
                .flat_map(|(_, units)| units),
        )
        .chain(
            sir.updates
                .groups(celox_sir::UpdateEntry::Publish)
                .flat_map(|(_, units)| units),
        )
}

/// The home of an address: the representative of the storage it shares
/// (`LaidOutProgram::shared_storage`).
fn home(
    shared: &HashMap<AbsoluteAddr, AbsoluteAddr>,
) -> impl Fn(AbsoluteAddr) -> AbsoluteAddr + Copy + '_ {
    move |address: AbsoluteAddr| shared.get(&address).copied().unwrap_or(address)
}

/// The events whose signal a unit writes.
fn written_events<'a>(
    event_storage: &'a HashMap<AbsoluteAddr, Vec<usize>>,
    storage: impl Fn(AbsoluteAddr) -> AbsoluteAddr + Copy + 'a,
) -> impl Fn(&Unit) -> Vec<usize> + Copy + 'a {
    // Event signals change only where the scheduler sees them change.
    move |unit: &Unit| -> Vec<usize> {
        let mut written: Vec<usize> = instructions(unit)
            .flat_map(written_storage)
            .filter_map(|target| event_storage.get(&storage(target.absolute_addr())))
            .flatten()
            .copied()
            .collect();
        written.sort_unstable();
        written.dedup();
        written
    }
}

/// The storage each unit writes.
fn unit_stores<'a>(
    storage: impl Fn(AbsoluteAddr) -> AbsoluteAddr + Copy + 'a,
) -> impl Fn(&Unit) -> HashSet<AbsoluteAddr> + Copy + 'a {
    move |unit: &Unit| -> HashSet<AbsoluteAddr> {
        instructions(unit)
            .flat_map(written_storage)
            .map(|target| storage(target.absolute_addr()))
            .collect()
    }
}

/// Whether a unit makes host calls, whose effects on the state are unknown.
fn opaque(unit: &Unit, functions: &[celox_design::ExternFunction]) -> bool {
    instructions(unit).any(|inst| makes_opaque_calls(inst, functions))
}

/// Whether a unit of combinational logic makes host calls. A coverage
/// helper call counts here, unlike in [`opaque`]: the plan of a design that
/// makes one in its settle is the plan of the design with a heap call there
/// (see [`makes_opaque_calls_in_settle`]).
fn opaque_in_settle(unit: &Unit, functions: &[celox_design::ExternFunction]) -> bool {
    instructions(unit).any(|inst| makes_opaque_calls_in_settle(inst, functions))
}

/// Whether no design code writes a storage: neither RTL logic, a kernel
/// the design starts, nor a nonblocking site.
fn undriven_storage<'a>(
    schema: &'a celox_design::RuntimeSchema<AbsoluteAddr>,
    rtl_stores: &'a HashSet<AbsoluteAddr>,
    kernel_stores: &'a [HashSet<AbsoluteAddr>],
    nba_targets: &'a HashMap<AbsoluteAddr, usize>,
) -> impl Fn(AbsoluteAddr) -> bool + Copy + 'a {
    move |signal: AbsoluteAddr| {
        !rtl_stores.contains(&signal)
            && !kernel_stores
                .iter()
                .zip(&schema.processes)
                .any(|(stores, process)| {
                    process.kind != celox_design::ProcessKind::Callable && stores.contains(&signal)
                })
            && !nba_targets.contains_key(&signal)
    }
}

/// The events derived from an event of `plan`: the clocks registers and
/// combinational logic compute from it.
fn derived_events<'a>(
    plan: &'a Plan<'_>,
    topology: &'a celox_design::EventTopology<AbsoluteAddr>,
    index_of: &'a HashMap<AbsoluteAddr, usize>,
    redirected_copies: &'a HashSet<AbsoluteAddr>,
) -> impl Fn(usize) -> Vec<usize> + 'a {
    move |event: usize| -> Vec<usize> {
        let canonical = plan.events[event].canonical;
        topology
            .derived_events
            .get(&canonical)
            .into_iter()
            .flatten()
            .copied()
            .chain(
                topology
                    .combinational_derived
                    .get(&canonical)
                    .into_iter()
                    .flatten()
                    .map(|clock| clock.clock)
                    .filter(|clock| !redirected_copies.contains(&topology.canonical(*clock))),
            )
            .filter_map(|address| index_of.get(&topology.canonical(address)).copied())
            .collect()
    }
}

impl<'units> Plan<'units> {
    // A retained plan can outlive its input program or instrument it in
    // place. The hotspot worker consumes its plan before dropping the
    // immutable program, so all three phases can use their original units.
    pub(super) fn new(
        program: &LaidOutProgram,
        slots: &SchedulerSlots<AbsoluteAddr>,
        wiring_clocks: bool,
    ) -> Result<Self, String> {
        Self::build(program, slots, wiring_clocks, |units| {
            Cow::Owned(units.to_vec())
        })
    }

    #[cfg(hotspot_jit)]
    pub(super) fn for_hotspot(
        program: &'units LaidOutProgram,
        slots: &SchedulerSlots<AbsoluteAddr>,
        wiring_clocks: bool,
    ) -> Result<Self, String> {
        Self::build(program, slots, wiring_clocks, Cow::Borrowed)
    }

    fn build<'p>(
        program: &'p LaidOutProgram,
        slots: &SchedulerSlots<AbsoluteAddr>,
        wiring_clocks: bool,
        retain: fn(&'p [Unit]) -> Cow<'units, [Unit]>,
    ) -> Result<Self, String> {
        let schema = &program.runtime.runtime_schema;
        let model = ScheduleModel::derive(&program.design, schema);
        let topology = &model.events;
        let native_observers = cfg!(all(target_arch = "x86_64", not(feature = "arm64-codegen")))
            && schema
                .extern_functions
                .iter()
                .any(|function| function.name == crate::simulator::native_io::SYMBOL);
        if !native_observers && !schema.comb_observers.is_empty() {
            return Err("the design observes combinational processes".into());
        }
        if slots.wake.len() != schema.processes.len() {
            return Err("the scheduler slots do not match the kernels".into());
        }
        let sir = &program.sir;
        let comb_fatal = sir
            .updates
            .observe
            .iter()
            .any(|unit| instructions(unit).any(crate::ir::may_raise_fatal_capture));
        if comb_fatal && !native_observers {
            return Err("combinational logic has fatal assertions".into());
        }
        let rtl_units = || rtl_units_of(sir);
        let planned = || {
            rtl_units()
                .chain(
                    sir.updates
                        .groups(celox_sir::UpdateEntry::FromInputs)
                        .flat_map(|(_, units)| units),
                )
                .chain(
                    sir.processes
                        .iter()
                        .take(schema.processes.len())
                        .enumerate()
                        .filter(|(index, _)| !program.runtime_processes.contains(index))
                        .map(|(_, unit)| unit),
                )
                .flat_map(instructions)
        };
        // A native kernel may read and write any state, which none of the
        // storage sets below can name (see `read_storage`). The raw words of
        // a wide commit are shadowed by typed commits of the same registers.
        if planned().any(|instruction| {
            instruction.accesses_unknown_state()
                && !crate::settle::is_wide_commit_access(instruction)
        }) {
            return Err("a unit may access any state".into());
        }

        let shared = program.shared_storage();
        // All dependency and settle slices inspect the same immutable units.
        // Index their definitions and control dependencies only once per plan,
        // and only if one of these consumers actually needs a slice.
        let mut comb_slicer = Slicer::new(|| CombSlicer::new(&sir.updates.observe, shared.clone()));
        let service_function = schema
            .extern_functions
            .iter()
            .position(|function| function.name == crate::simulator::native_io::SYMBOL)
            .and_then(|index| u32::try_from(index).ok());
        let ordered_available = cfg!(hotspot_jit) && service_function.is_some();
        let mut builder = PlanBuilder {
            program,
            slots,
            wiring_clocks,
            schema,
            model: &model,
            topology,
            sir,
            native_observers,
            shared: &shared,
            found: Found {
                service_function,
                ordered_available,
                ..Found::default()
            },
        };
        builder.events(sir, retain)?;
        builder.identity_event_copies();
        let wait_slicer = builder.observers(&mut comb_slicer);
        builder.host_clocks()?;
        builder.services();
        builder.delaying_kernels();
        builder.waiting_kernels();
        builder.wait_feedback(wait_slicer)?;
        builder.settle_inputs();
        builder.deferred_settles(&mut comb_slicer);
        let mut plan = builder.plan()?;
        builder.derived_clocks(&plan);
        builder.active_ordering(&plan)?;
        builder.stable_events(&plan, &mut comb_slicer);
        builder.orphan_clocks(&mut plan, &mut comb_slicer);
        builder.ordered_waves(&mut plan);
        builder.finish(&mut plan, &mut comb_slicer)?;
        Ok(plan)
    }

    /// Whether the slot loop uses domain waves (`batch`, `batch_active`, or
    /// `batch_ordered`) instead of `simple_domains`.
    pub(super) fn uses_waves(&self) -> bool {
        !self.active.is_empty()
            || self.ordered.is_some()
            || !self.derived.is_empty()
            || !self.counted.is_empty()
            || self.events.iter().any(|event| event.any_settled)
    }

    /// The events whose levels the slots record and compare: those that
    /// can have edges in them and the clocks derived from those, in event
    /// order: the bits of [`SchedulerSlots::levels`].
    pub(super) fn tracked(&self) -> Vec<usize> {
        let mut tracked = self.edged();
        tracked.extend(&self.derived);
        tracked.sort_unstable();
        tracked
    }

    /// The events the scheduler's kernels write, in event order: the only
    /// ones that can have edges in its slots.
    pub(super) fn written(&self) -> Vec<usize> {
        let mut written: Vec<usize> = self
            .kernels
            .iter()
            .flatten()
            .flat_map(|kernel| kernel.writes.iter().copied())
            .collect();
        written.sort_unstable();
        written.dedup();
        written
    }

    /// The events that can have edges in the scheduler's slots, in event
    /// order: those its kernels write and those its host clocks may drive.
    pub(super) fn edged(&self) -> Vec<usize> {
        let mut edged = self.written();
        edged.extend(&self.clocks);
        edged.extend(&self.host_edges);
        edged.sort_unstable();
        edged.dedup();
        edged
    }
}
